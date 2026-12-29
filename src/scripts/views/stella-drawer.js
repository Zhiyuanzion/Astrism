import { downloads, mirageService, STEP_STATUS_MAP, formatAge, applyStellaStateSnapshot, docsSnapshotGate } from "./stella-shared.js";
import { api } from "../api.js";
import { renderMemoryCloudSvg } from "../memory-cloud.js";
import { mountPopoverSelect } from "../popover-select.js";
import { escapeHtml, store } from "../store.js";

// Document edits are session-local and keyed by filename. Only an explicit
// save writes to disk; redraws and switching tabs must not discard drafts.
const DOC_KEYS = {
  "SOUL.md": "soul_md",
  "AGENTS.md": "agents_md",
  "USER.md": "user_md",
  "MEMORY.md": "memory_md",
};

function getDocumentEditor(uiState) {
  return uiState.documentEditor ??= {
    drafts: new Map(),
    pending: new Set(),
    tips: new Map(),
  };
}

function savedDocumentText(name) {
  return String((store.stella.docs || {})[DOC_KEYS[name]] ?? "");
}

function documentText(uiState, name) {
  const editor = getDocumentEditor(uiState);
  return editor.drafts.has(name)
    ? editor.drafts.get(name)
    : savedDocumentText(name);
}

function documentStatus(uiState, name) {
  const editor = getDocumentEditor(uiState);
  if (editor.pending.has(name)) return `正在保存 ${name}…`;
  return editor.tips.get(name) || (editor.drafts.has(name) ? "有未保存的修改" : "自动注入总控与群聊提示词");
}

const DREAMING_CATEGORY_LABELS = {
  profile: "画像",
  preference: "偏好",
  constraint: "约束",
  project: "项目",
  timeline: "时间线",
  fact: "事实",
};

function getDreamingTakeoverContext() {
  const svc = mirageService();
  const takingOver = Boolean(svc && svc.isTakingOverStella?.());
  if (!takingOver) {
    return {
      takingOver: false,
      svc: null,
      snap: null,
      memories: store.stella.memories || [],
    };
  }
  const snap = svc.getSnapshot?.() || null;
  const items = Array.isArray(snap?.items) ? snap.items : [];
  const memories = items
    .filter((it) => it.temporal_state !== "expired")
    .map((it) => ({
      id: it.id,
      tag: DREAMING_CATEGORY_LABELS[it.category] || it.category || "事实",
      content: it.content,
      pinned: Boolean(it.pinned),
      created_at_ms: it.updated_at_ms || it.created_at_ms || 0,
      scope: it.scope || "global",
      fromDreaming: true,
    }));
  return { takingOver: true, svc, snap, memories };
}

function openMemoryCloudModal() {
  const existing = document.getElementById("hub-cloud-modal");
  if (existing) existing.remove();
  const backdrop = document.createElement("div");
  backdrop.id = "hub-cloud-modal";
  backdrop.className = "hub-modal-backdrop";
  backdrop.innerHTML = `
    <div class="hub-modal" style="width:min(760px, 92vw);max-width:92vw;">
      <div class="hub-modal-head">
        <h4>长期记忆关联云图</h4>
        <button class="icon-mini-btn" type="button" id="cloud-modal-close">✕</button>
      </div>
      <div class="mem-cloud-modal-stage" id="cloud-modal-stage"></div>
      <div class="account-note" id="cloud-modal-preview">点击任意标签节点或记忆圆点查看详情</div>
    </div>
  `;
  document.body.appendChild(backdrop);

  const stage = backdrop.querySelector("#cloud-modal-stage");
  const preview = backdrop.querySelector("#cloud-modal-preview");
  let selTag = "";
  let selId = "";

  function paint() {
    const { memories } = getDreamingTakeoverContext();
    stage.innerHTML = renderMemoryCloudSvg(memories, {
      selectedTag: selTag,
      selectedId: selId,
      width: 680,
      height: 360,
    });
  }
  paint();

  stage.addEventListener("click", (e) => {
    const tagNode = e.target.closest("[data-cloud-tag]");
    if (tagNode) {
      selTag = selTag === tagNode.dataset.cloudTag ? "" : tagNode.dataset.cloudTag;
      selId = "";
      preview.textContent = selTag ? `已聚焦标签：${selTag}` : "显示全部记忆节点";
      paint();
      return;
    }
    const memNode = e.target.closest("[data-cloud-mem]");
    if (memNode) {
      const { memories } = getDreamingTakeoverContext();
      const m = memories.find((x) => x.id === memNode.dataset.cloudMem);
      selId = m?.id || "";
      if (m) {
        preview.textContent = `[${m.tag}] ${m.pinned ? "(置顶) " : ""}${m.content}`;
      }
      paint();
    }
  });

  backdrop.querySelector("#cloud-modal-close").addEventListener("click", () => backdrop.remove());
}

export function renderDrawerBodyHtml(tab, uiState) {
  if (tab === "missions") {
    if (!store.stella.missions.length) {
      return `<div class="empty-state" style="margin:6px 0;">暂无已派发任务。确认调度草案后将在此追踪各步骤状态。</div>`;
    }
    return store.stella.missions
      .map(
        (mis) => `
        <div class="stella-drawer-card">
          <div class="stella-drawer-card-head">
            <strong>${escapeHtml(mis.goal || "调度任务")}</strong>
            <span class="account-note">${escapeHtml(formatAge(mis.created_at_ms))}</span>
          </div>
          <div class="stella-mission-steps">
            ${(mis.steps || [])
              .map((st) => {
                const badge = STEP_STATUS_MAP[st.status] || STEP_STATUS_MAP.pending;
                return `
                  <div class="stella-mission-step-row">
                    <span class="stella-mission-step-name" title="${escapeHtml(st.title)}">${escapeHtml(st.title)}</span>
                    <div style="display:flex;align-items:center;gap:4px;flex-shrink:0;">
                      <span class="stella-pill-state ${badge.cls}">${escapeHtml(badge.text)}</span>
                      ${
                        st.kind === "agent" && st.ref_id
                          ? `<button class="icon-mini-btn" type="button" data-orch-jump-session="${escapeHtml(st.ref_id)}" title="打开会话">↗</button>`
                          : ""
                      }
                    </div>
                  </div>
                `;
              })
              .join("")}
          </div>
        </div>
      `
      )
      .join("");
  }

  if (tab === "cloud") {
    const { takingOver, snap, memories } = getDreamingTakeoverContext();
    const dreamApplied =
      snap?.stats?.applied_agent_count ?? (snap?.agents_catalog || []).filter((a) => a.enabled).length;
    const dreamTotal = snap?.stats?.total_agent_count ?? (snap?.agents_catalog || []).length;
    const filtered = uiState.cloudTag
      ? memories.filter((m) => (m.tag || "未分类") === uiState.cloudTag)
      : memories;
    const selectedMem = uiState.cloudMemId
      ? memories.find((m) => m.id === uiState.cloudMemId)
      : null;

    return `
      ${
        takingOver
          ? `<div class="mrg-orch-notice" data-orch-dreaming-banner>
              <span class="mrg-orch-notice-text">已由 <strong>Mirage</strong> 接管 · ${dreamApplied}/${dreamTotal} 目标</span>
              <span class="mrg-orch-notice-actions">
                <button class="btn btn-sm" type="button" data-orch-dream-now>整理</button>
                <button class="btn btn-sm" type="button" data-orch-dream-open>工作台 ↗</button>
              </span>
            </div>`
          : ""
      }
      <div class="mem-cloud-wrap">
        <div class="mem-cloud-head">
          <span>知识关联云图</span>
          <div style="display:flex;gap:5px;align-items:center;">
            ${
              uiState.cloudTag
                ? `<button class="btn btn-sm" type="button" data-orch-cloud-clear-tag>全部</button>`
                : ""
            }
            <button class="btn btn-sm" type="button" data-orch-cloud-expand>放大云图</button>
            ${
              memories.length
                ? `<button class="btn btn-sm btn-danger" type="button" data-orch-mem-clear-all title="清空全部长期记忆并同步 MEMORY.md">清空记忆</button>`
                : ""
            }
          </div>
        </div>
        <div class="mem-cloud-canvas" data-orch-cloud-stage>
          ${renderMemoryCloudSvg(memories, {
            selectedTag: uiState.cloudTag,
            selectedId: uiState.cloudMemId,
            width: 300,
            height: 196,
          })}
        </div>
        ${
          selectedMem
            ? `<div class="mem-cloud-selected"><strong>[${escapeHtml(selectedMem.tag)}]</strong> ${escapeHtml(selectedMem.content)}</div>`
            : ""
        }
      </div>

      <form class="stella-mini-form" data-orch-form="memory">
        <div style="display:flex;gap:6px;">
          <input class="input" name="tag" placeholder="${takingOver ? "分类：偏好 / 约束 / 项目 / 事实" : "标签，如：架构 / 偏好"}" required />
          <label class="toggle-check" style="flex-shrink:0;">
            <input type="checkbox" name="pinned" checked />
            <span>置顶</span>
          </label>
        </div>
        <textarea class="input" name="content" rows="2" placeholder="${takingOver ? "直接写入 Mirage 跨 Agent 记忆..." : "写入长期记忆..."}" required></textarea>
        <button class="btn btn-sm btn-primary" type="submit">写入记忆节点</button>
      </form>

      <div class="stella-drawer-list">
        ${
          filtered.length
            ? filtered
                .map(
                  (m) => `
                <div class="stella-drawer-card ${m.pinned ? "is-pinned" : ""}">
                  <div class="stella-drawer-card-head">
                    <div style="display:flex;align-items:center;gap:4px;">
                      <span class="tag">${escapeHtml(m.tag || "记忆")}</span>
                      ${
                        m.fromDreaming
                          ? `<span class="tag">${m.scope === "global" ? "统一" : escapeHtml(m.scope)}</span>`
                          : ""
                      }
                    </div>
                    <span class="account-note">${escapeHtml(formatAge(m.created_at_ms))}</span>
                  </div>
                  <div class="stella-mem-text">${escapeHtml(m.content)}</div>
                  <div style="display:flex;gap:6px;margin-top:6px;">
                    <button class="btn btn-sm ${m.pinned ? "btn-primary" : ""}" type="button" data-orch-mem-pin="${escapeHtml(m.id)}">${
                    m.pinned ? "已置顶" : "置顶"
                  }</button>
                    <button class="btn btn-sm btn-danger" type="button" data-orch-mem-del="${escapeHtml(m.id)}">删除</button>
                  </div>
                </div>
              `
                )
                .join("")
            : `<div class="empty-state">暂无匹配记忆</div>`
        }
      </div>
    `;
  }

  if (tab === "docs") {
    const docs = store.stella.docs || {};
    const activeDoc = uiState.activeDoc || "SOUL.md";
    const editor = getDocumentEditor(uiState);
    const docContent = documentText(uiState, activeDoc);
    return `
      <div class="doc-editor-wrap">
        <div class="doc-editor-tabs">
          ${Object.keys(DOC_KEYS)
            .map(
              (name) =>
                `<button class="tab-btn ${activeDoc === name ? "is-active" : ""}" type="button" data-orch-doc-tab="${name}">${name}</button>`
            )
            .join("")}
        </div>
        <div class="account-note" style="font-family:var(--font-mono);word-break:break-all;">${escapeHtml(
          docs.docs_dir || "本地 Markdown 身份与规则档案"
        )}</div>
        ${activeDoc !== "MEMORY.md" && docs.default_profile_revision ? `<div class="account-note">${(docs.differing_defaults || []).includes(activeDoc) ? `当前档案与内置默认 v${escapeHtml(String(docs.default_profile_revision))} 不同；保留原内容，不自动覆盖。` : `内置默认 v${escapeHtml(String(docs.default_profile_revision))}`}</div>` : ""}
        <textarea class="input input-mono doc-textarea" id="orch-doc-textarea" data-orch-doc-name="${activeDoc}" rows="13">
${escapeHtml(docContent)}</textarea>
        <div style="display:flex;align-items:center;justify-content:space-between;gap:8px;">
          <span class="account-note" id="orch-doc-tip">${escapeHtml(documentStatus(uiState, activeDoc))}</span>
          <button class="btn btn-sm btn-primary" type="button" data-orch-doc-save="${activeDoc}"${editor.pending.has(activeDoc) ? " disabled" : ""}>保存 ${activeDoc}</button>
        </div>
      </div>
    `;
  }

  if (tab === "schedules") {
    return `
      <form class="stella-mini-form" data-orch-form="schedule">
        <input class="input" name="name" placeholder="任务名称，如：每日额度巡检" required />
        <div style="display:grid;grid-template-columns:1fr 1fr;gap:6px;align-items:center;">
          <div id="orch-sched-kind-host"></div>
          <input class="input input-mono" name="interval" type="number" min="1" value="60" placeholder="间隔(分钟)" />
        </div>
        <input class="input input-mono" name="target" value="antigravity" placeholder="目标 Agent 或下载 URL" required />
        <textarea class="input" name="payload" rows="2" placeholder="定时执行的指令或下载备注..." required></textarea>
        <button class="btn btn-sm btn-primary" type="submit">添加定时任务</button>
      </form>
      <div class="stella-drawer-list">
        ${
          store.stella.schedules.length
            ? store.stella.schedules
                .map(
                  (s) => `
                <div class="stella-drawer-card">
                  <div class="stella-drawer-card-head">
                    <strong>${escapeHtml(s.name)}</strong>
                    <span class="tag">${s.interval_minutes}m</span>
                  </div>
                  <div class="account-note">${escapeHtml(s.target)} · ${escapeHtml(s.last_status || (s.enabled ? "运行中" : "已停用"))}</div>
                  <div class="stella-step-readonly" style="margin-top:4px;">${escapeHtml(s.payload)}</div>
                  <div style="display:flex;gap:6px;margin-top:8px;">
                    <button class="btn btn-sm ${s.enabled ? "btn-primary" : ""}" type="button" data-orch-sched-toggle="${escapeHtml(s.id)}" data-on="${
                    s.enabled ? "1" : "0"
                  }">${s.enabled ? "已开启" : "已暂停"}</button>
                    <button class="btn btn-sm" type="button" data-orch-sched-run="${escapeHtml(s.id)}" ${s.kind==="aria2" && !downloads() ? "disabled" : ""}>${s.kind==="aria2" && !downloads() ? "下载插件已停用" : "立即跑"}</button>
                    <button class="btn btn-sm btn-danger" type="button" data-orch-sched-del="${escapeHtml(s.id)}">删除</button>
                  </div>
                </div>
              `
                )
                .join("")
            : `<div class="empty-state">暂无定时任务</div>`
        }
      </div>
    `;
  }

  return "";
}

export function wireDrawerInteractions(drawerBodyEl, uiState, rerenderDrawer, { openHerdrSession }) {
  const schedKindHost = drawerBodyEl.querySelector("#orch-sched-kind-host");
  if (schedKindHost) {
    uiState.schedKindValue = downloads() && uiState.schedKindValue || "agent";
    mountPopoverSelect(schedKindHost, {
      value: uiState.schedKindValue,
      dropDirection: "down",
      compact: true,
      options: [
        { value: "agent", label: "派给 Agent" },
        ...(downloads() ? [{value:"aria2",label:downloads().name+" 下载"}] : []),
      ],
      onChange: (val) => {
        uiState.schedKindValue = val;
      },
    });
  }

  const textarea = drawerBodyEl.querySelector("#orch-doc-textarea");
  if (textarea) {
    const name = textarea.dataset.orchDocName;
    // Setting value explicitly preserves leading newlines and exact Unicode
    // text independently of HTML textarea parsing.
    textarea.value = documentText(uiState, name);
    textarea.addEventListener("input", () => {
      const editor = getDocumentEditor(uiState);
      // While a write is pending, the old saved text may no longer be the
      // eventual saved version. Preserve the user's latest intent until it settles.
      if (!editor.pending.has(name) && textarea.value === savedDocumentText(name)) {
        editor.drafts.delete(name);
      } else {
        editor.drafts.set(name, textarea.value);
      }
      editor.tips.delete(name);
      const tip = drawerBodyEl.querySelector("#orch-doc-tip");
      if (tip) tip.textContent = documentStatus(uiState, name);
    });
  }

  drawerBodyEl.onclick = async (e) => {
    if (e.target.closest("[data-orch-dream-now]")) {
      await mirageService()?.dreamNow?.({ force: true, prefer_llm: true });
      await docsSnapshotGate.read().catch(() => {});
      rerenderDrawer();
      return;
    }
    if (e.target.closest("[data-orch-dream-agents]")) {
      mirageService()?.openAgents?.();
      return;
    }
    if (e.target.closest("[data-orch-dream-open]")) {
      mirageService()?.open?.();
      return;
    }
    const cloudExpand = e.target.closest("[data-orch-cloud-expand]");
    if (cloudExpand) {
      openMemoryCloudModal();
      return;
    }
    const cloudClear = e.target.closest("[data-orch-cloud-clear-tag]");
    if (cloudClear) {
      uiState.cloudTag = "";
      uiState.cloudMemId = "";
      rerenderDrawer();
      return;
    }
    const cloudTagEl = e.target.closest("[data-cloud-tag]");
    if (cloudTagEl) {
      uiState.cloudTag = uiState.cloudTag === cloudTagEl.dataset.cloudTag ? "" : cloudTagEl.dataset.cloudTag;
      uiState.cloudMemId = "";
      rerenderDrawer();
      return;
    }
    const cloudMemEl = e.target.closest("[data-cloud-mem]");
    if (cloudMemEl) {
      uiState.cloudMemId = uiState.cloudMemId === cloudMemEl.dataset.cloudMem ? "" : cloudMemEl.dataset.cloudMem;
      rerenderDrawer();
      return;
    }

    const docTab = e.target.closest("[data-orch-doc-tab]");
    if (docTab) {
      const nextDoc = docTab.dataset.orchDocTab;
      if (!Object.hasOwn(DOC_KEYS, nextDoc) || nextDoc === (uiState.activeDoc || "SOUL.md")) return;
      uiState.activeDoc = nextDoc;
      rerenderDrawer();
      return;
    }

    const docSave = e.target.closest("[data-orch-doc-save]");
    if (docSave) {
      const docName = docSave.dataset.orchDocSave;
      const field = drawerBodyEl.querySelector("#orch-doc-textarea");
      const editor = getDocumentEditor(uiState);
      if (!Object.hasOwn(DOC_KEYS, docName) || editor.pending.has(docName) ||
          field?.dataset.orchDocName !== docName) return;
      const content = field.value;
      editor.drafts.set(docName, content);
      editor.pending.add(docName);
      editor.tips.delete(docName);
      docSave.disabled = true;
      const initialTip = drawerBodyEl.querySelector("#orch-doc-tip");
      if (initialTip) initialTip.textContent = documentStatus(uiState, docName);
      try {
        const { accepted } = await docsSnapshotGate.write(docName, content);
        if (!accepted) throw new Error("Document save not accepted");
        if (editor.drafts.get(docName) === content ||
            editor.drafts.get(docName) === savedDocumentText(docName)) {
          editor.drafts.delete(docName);
          editor.tips.set(docName, `已保存 ${docName}`);
        } else {
          editor.tips.set(docName, "已保存之前的版本，仍有未保存的修改");
        }
      } catch (err) {
        // A failed write leaves the saved version unchanged. If the user
        // reverted to that version while waiting, it is no longer a draft.
        if (editor.drafts.get(docName) === savedDocumentText(docName)) {
          editor.drafts.delete(docName);
        }
        editor.tips.set(docName, `保存失败: ${String(err?.message || err)}`);
      } finally {
        editor.pending.delete(docName);
        // The user may have switched tabs or continued typing during await.
        // Refresh the live field only if its draft is resolved. This also
        // reflects a normalized backend return without erasing a newer edit.
        const current = drawerBodyEl.querySelector("#orch-doc-textarea");
        if (current?.dataset.orchDocName === docName) {
          if (!editor.drafts.has(docName) && current.value !== savedDocumentText(docName)) {
            current.value = savedDocumentText(docName);
          }
          const tip = drawerBodyEl.querySelector("#orch-doc-tip");
          if (tip) tip.textContent = documentStatus(uiState, docName);
          const button = drawerBodyEl.querySelector("[data-orch-doc-save]");
          if (button) button.disabled = false;
        }
        // A background read may have been suppressed during this write.
        // Refresh after the final queued write; dirty drafts survive redraw.
        if (!docsSnapshotGate.pendingWrites) {
          const refreshed = await docsSnapshotGate.read().catch(() => null);
          if (refreshed?.accepted) rerenderDrawer();
        }
      }
      return;
    }

    const jumpSess = e.target.closest("[data-orch-jump-session]");
    if (jumpSess) {
      openHerdrSession?.(jumpSess.dataset.orchJumpSession);
      return;
    }

    const memPin = e.target.closest("[data-orch-mem-pin]");
    if (memPin) {
      const { takingOver, svc } = getDreamingTakeoverContext();
      if (takingOver && svc?.togglePin) {
        await svc.togglePin(memPin.dataset.orchMemPin);
      } else {
        const next = await api.stellaToggleMemoryPin(memPin.dataset.orchMemPin);
        applyStellaStateSnapshot(next);
      }
      await docsSnapshotGate.read().catch(() => {});
      rerenderDrawer();
      return;
    }

    const memClearAll = e.target.closest("[data-orch-mem-clear-all]");
    if (memClearAll) {
      const { takingOver, svc } = getDreamingTakeoverContext();
      const msg = takingOver
        ? "确认清空全部长期记忆（含 Mirage 记忆与 MEMORY.md）？此操作不可撤销。"
        : "确认清空 Stella 的全部长期记忆与 MEMORY.md？此操作不可撤销。";
      if (!window.confirm(msg)) return;
      const next = await api.stellaClearMemories();
      applyStellaStateSnapshot(next);
      if (takingOver && svc?.refresh) {
        await svc.refresh().catch(() => {});
      }
      uiState.cloudTag = "";
      uiState.cloudMemId = "";
      await docsSnapshotGate.read().catch(() => {});
      rerenderDrawer();
      return;
    }

    const memDel = e.target.closest("[data-orch-mem-del]");
    if (memDel) {
      const { takingOver, svc } = getDreamingTakeoverContext();
      if (takingOver && svc?.deleteItem) {
        await svc.deleteItem(memDel.dataset.orchMemDel);
      } else {
        const next = await api.stellaDeleteMemory(memDel.dataset.orchMemDel);
        applyStellaStateSnapshot(next);
      }
      await docsSnapshotGate.read().catch(() => {});
      rerenderDrawer();
      return;
    }

    const schedToggle = e.target.closest("[data-orch-sched-toggle]");
    if (schedToggle) {
      applyStellaStateSnapshot(
        await api.stellaToggleSchedule(schedToggle.dataset.orchSchedToggle, schedToggle.dataset.on !== "1")
      );
      rerenderDrawer();
      return;
    }

    const schedRun = e.target.closest("[data-orch-sched-run]");
    if (schedRun) {
      applyStellaStateSnapshot(await api.stellaRunScheduleNow(schedRun.dataset.orchSchedRun));
      rerenderDrawer();
      return;
    }

    const schedDel = e.target.closest("[data-orch-sched-del]");
    if (schedDel) {
      applyStellaStateSnapshot(await api.stellaDeleteSchedule(schedDel.dataset.orchSchedDel));
      rerenderDrawer();
    }
  };

  drawerBodyEl.onsubmit = async (e) => {
    e.preventDefault();
    const formType = e.target.dataset.orchForm;
    if (formType === "memory") {
      const fd = new FormData(e.target);
      const tag = String(fd.get("tag") || "").trim() || "笔记";
      const content = String(fd.get("content") || "").trim();
      const pinned = Boolean(fd.get("pinned"));
      if (!content) return;
      const { takingOver, svc } = getDreamingTakeoverContext();
      if (takingOver && svc?.upsertItem) {
        await svc.upsertItem({
          category: tag,
          content,
          pinned,
          scope: "global",
          temporal_state: "active",
          sources: ["nexus"],
        });
      } else {
        applyStellaStateSnapshot(await api.stellaAddMemory(tag, content, pinned));
      }
      await docsSnapshotGate.read().catch(() => {});
      rerenderDrawer();
    } else if (formType === "schedule") {
      const fd = new FormData(e.target);
      const name = String(fd.get("name") || "").trim();
      const target = String(fd.get("target") || "").trim();
      const payload = String(fd.get("payload") || "").trim();
      const intervalMinutes = Math.max(1, Number(fd.get("interval")) || 60);
      if (!name || !target || !payload) return;
      applyStellaStateSnapshot(
        await api.stellaUpsertSchedule({
          name,
          kind: uiState.schedKindValue || "agent",
          target,
          payload,
          intervalMinutes,
          enabled: true,
        })
      );
      rerenderDrawer();
    }
  };
}
