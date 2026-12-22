import {
  escapeHtml,
  formatBytes,
  formatSpeed,
} from "../../scripts/store.js";

export const createState = ()=>({
    online: false,
    error: "",
    stat: {
      download_speed: 0,
      upload_speed: 0,
      num_active: 0,
      num_waiting: 0,
      num_stopped: 0,
    },
    active: [],
    waiting: [],
    stopped: [],
    filter: "all",
  });

export function initAria2View(ctx,state) {
  const container=ctx.root;
  const urlDefault=ctx.manifest.fields.find(f=>f.key==="url").default;
  container.innerHTML = `
    <div class="view-header">
      <div class="view-title-group">
        <span class="view-title">aria2 本地下载控制</span>
        <span class="status-badge" id="aria2-status-badge"><span class="status-dot"></span>等待连接</span>
      </div>
      <div style="display:flex;gap:8px;align-items:center;font-family:var(--font-mono);font-size:12px;">
        <span id="aria2-global-stat">↓ 0 B/s · ↑ 0 B/s</span>
        <button class="btn btn-sm" id="aria2-cfg-toggle-btn">连接与下载设置</button>
        <button class="btn btn-sm" id="aria2-pause-all-btn">全部暂停</button>
      </div>
    </div>

    <form class="inline-config-bar inline-config-bar-wide is-hidden" id="aria2-inline-cfg">
      <div class="inline-field">
        <label for="aria2-inline-url">aria2 RPC 地址</label>
        <input class="input input-mono" id="aria2-inline-url" type="url" placeholder="http://127.0.0.1:6800/jsonrpc" />
      </div>
      <div class="inline-field">
        <label for="aria2-inline-secret">rpc-secret (Key)</label>
        <div class="secret-input-wrap">
          <input class="input input-mono" id="aria2-inline-secret" type="password" placeholder="留空表示未启用 secret" />
          <button class="btn btn-sm" type="button" id="aria2-secret-toggle">显示</button>
        </div>
      </div>
      <div class="inline-field">
        <label for="aria2-inline-dir">默认下载文件夹 (dir)</label>
        <input class="input input-mono" id="aria2-inline-dir" type="text" placeholder="留空使用 aria2 默认目录" />
      </div>
      <div class="inline-field">
        <label for="aria2-inline-split">默认线程数 (split)</label>
        <input class="input input-mono" id="aria2-inline-split" type="number" min="1" max="64" value="16" />
      </div>
      <div class="inline-config-actions">
        <button class="btn btn-sm" type="button" id="aria2-inline-test">测试连接</button>
        <button class="btn btn-sm btn-primary" type="submit" id="aria2-inline-save">保存并应用</button>
        <button class="btn btn-sm" type="button" id="aria2-inline-close">收起</button>
      </div>
      <div class="inline-test-status is-hidden" id="aria2-inline-test-status"></div>
    </form>

    <div class="offline-banner is-hidden" id="aria2-offline-banner">
      <span id="aria2-offline-msg"></span>
      <div style="display:flex;gap:6px;">
        <button class="btn btn-sm" id="aria2-offline-cfg-btn">配置 Key / 地址</button>
        <button class="btn btn-sm" id="aria2-retry-btn">重试</button>
      </div>
    </div>

    <div class="aria2-toolbar">
      <div class="aria2-add-row">
        <input class="input input-mono" id="aria2-uri-input" type="text" placeholder="粘贴 HTTP / HTTPS / Magnet 下载链接并回车添加..." />
        <button class="btn btn-primary" id="aria2-add-btn">添加任务</button>
      </div>
      <div class="aria2-tabs-row">
        <div class="tab-group" id="aria2-filter-tabs">
          <button class="tab-btn is-active" data-filter="all">全部 (<span id="cnt-all">0</span>)</button>
          <button class="tab-btn" data-filter="active">活跃 (<span id="cnt-active">0</span>)</button>
          <button class="tab-btn" data-filter="waiting">等待 (<span id="cnt-waiting">0</span>)</button>
          <button class="tab-btn" data-filter="complete">已完成 (<span id="cnt-complete">0</span>)</button>
          <button class="tab-btn" data-filter="error">出错 (<span id="cnt-error">0</span>)</button>
        </div>
        <div style="display:flex;align-items:center;gap:8px;">
          <label class="toggle-check" title="开启后将在拦截到新下载任务时自动暂停并弹出全局确认窗">
            <input type="checkbox" id="aria2-confirm-intercept" />
            <span>新下载确认弹窗</span>
          </label>
          <button class="btn btn-sm" id="aria2-refresh-btn">立即刷新</button>
        </div>
      </div>
    </div>

    <div class="view-scroll">
      <div class="task-list" id="aria2-task-list"></div>
    </div>

    <!-- Download Confirmation Modal -->
    <div class="hub-modal-backdrop is-hidden" id="aria2-confirm-modal">
      <div class="hub-modal">
        <div class="hub-modal-head">
          <h4 id="aria2-modal-title">确认下载任务</h4>
          <button class="icon-mini-btn" type="button" id="aria2-modal-x">✕</button>
        </div>
        <div class="inline-field">
          <label>任务链接 / 文件名</label>
          <div class="input input-mono" id="aria2-modal-target" style="word-break:break-all;background:rgba(22,34,56,0.04);"></div>
        </div>
        <div class="subpanel-form-grid" id="aria2-modal-opts-row">
          <div class="inline-field">
            <label for="aria2-modal-dir">保存到文件夹</label>
            <input class="input input-mono" id="aria2-modal-dir" type="text" placeholder="使用默认目录" />
          </div>
          <div class="inline-field">
            <label for="aria2-modal-split">线程数 (split)</label>
            <input class="input input-mono" id="aria2-modal-split" type="number" min="1" max="64" value="16" />
          </div>
        </div>
        <div class="hub-modal-foot">
          <button class="btn btn-sm btn-danger" type="button" id="aria2-modal-cancel">取消下载</button>
          <button class="btn btn-sm btn-primary" type="button" id="aria2-modal-confirm">确认开始</button>
        </div>
      </div>
    </div>
  `;

  const statusBadge = container.querySelector("#aria2-status-badge");
  const globalStatEl = container.querySelector("#aria2-global-stat");
  const offlineBanner = container.querySelector("#aria2-offline-banner");
  const offlineMsg = container.querySelector("#aria2-offline-msg");
  const uriInput = container.querySelector("#aria2-uri-input");
  const addBtn = container.querySelector("#aria2-add-btn");
  const pauseAllBtn = container.querySelector("#aria2-pause-all-btn");
  const refreshBtn = container.querySelector("#aria2-refresh-btn");
  const retryBtn = container.querySelector("#aria2-retry-btn");
  const filterTabsEl = container.querySelector("#aria2-filter-tabs");
  const taskListEl = container.querySelector("#aria2-task-list");
  const confirmInterceptEl = container.querySelector("#aria2-confirm-intercept");

  const cfgToggleBtn = container.querySelector("#aria2-cfg-toggle-btn");
  const inlineCfgForm = container.querySelector("#aria2-inline-cfg");
  const inlineUrlInput = container.querySelector("#aria2-inline-url");
  const inlineSecretInput = container.querySelector("#aria2-inline-secret");
  const inlineDirInput = container.querySelector("#aria2-inline-dir");
  const inlineSplitInput = container.querySelector("#aria2-inline-split");
  const secretToggleBtn = container.querySelector("#aria2-secret-toggle");
  const inlineTestBtn = container.querySelector("#aria2-inline-test");
  const inlineTestStatus = container.querySelector("#aria2-inline-test-status");
  const inlineSaveBtn = container.querySelector("#aria2-inline-save");
  const inlineCloseBtn = container.querySelector("#aria2-inline-close");
  const offlineCfgBtn = container.querySelector("#aria2-offline-cfg-btn");

  const modalEl = container.querySelector("#aria2-confirm-modal");
  if (modalEl && modalEl.parentElement !== document.body) {
    document.body.appendChild(modalEl);
    ctx.onDispose(()=>modalEl.remove());
  }
  const modalTitleEl = modalEl.querySelector("#aria2-modal-title");
  const modalTargetEl = modalEl.querySelector("#aria2-modal-target");
  const modalOptsRowEl = modalEl.querySelector("#aria2-modal-opts-row");
  const modalDirInput = modalEl.querySelector("#aria2-modal-dir");
  const modalSplitInput = modalEl.querySelector("#aria2-modal-split");
  const modalCancelBtn = modalEl.querySelector("#aria2-modal-cancel");
  const modalConfirmBtn = modalEl.querySelector("#aria2-modal-confirm");
  const modalXBtn = modalEl.querySelector("#aria2-modal-x");

  confirmInterceptEl.checked = ctx.storage.get("intercept",localStorage.getItem("hub_aria2_confirm_intercept")==="1");
  confirmInterceptEl.addEventListener("change", () => {
    ctx.storage.set("intercept",confirmInterceptEl.checked);
  });

  const cntAll = container.querySelector("#cnt-all");
  const cntActive = container.querySelector("#cnt-active");
  const cntWaiting = container.querySelector("#cnt-waiting");
  const cntComplete = container.querySelector("#cnt-complete");
  const cntError = container.querySelector("#cnt-error");

  let baselineInitialized = false;
  const knownGids = new Set();
  const panelSubmittedGids = new Set();
  const pendingQueue = [];
  let activeModalItem = null;
  let refreshing = false;
  let pendingRefresh = false;

  function syncInlineInputs() {
    inlineUrlInput.value = ctx.settings.get().url || urlDefault;
    inlineSecretInput.value = "";
    inlineSecretInput.placeholder=ctx.settings.get().hasSecret ? "已配置，留空保留" : "未配置";
    inlineDirInput.value = ctx.settings.get().dir || "";
    inlineSplitInput.value = String(ctx.settings.get().split || 16);
  }

  function openInlineConfig() {
    syncInlineInputs();
    inlineTestStatus.classList.add("is-hidden");
    inlineCfgForm.classList.remove("is-hidden");
    inlineSecretInput.focus();
  }

  secretToggleBtn.addEventListener("click", () => {
    const isPwd = inlineSecretInput.type === "password";
    inlineSecretInput.type = isPwd ? "text" : "password";
    secretToggleBtn.textContent = isPwd ? "隐藏" : "显示";
  });

  inlineTestBtn.addEventListener("click", async () => {
    const url = inlineUrlInput.value.trim() || urlDefault;
    const secret = inlineSecretInput.value.trim();
    inlineTestBtn.disabled = true;
    inlineTestStatus.className = "inline-test-status";
    inlineTestStatus.textContent = "正在测试连接...";
    try {
      const ov = await ctx.call("test",{url,...(secret ? {secret} : {})});
      inlineTestStatus.className = "inline-test-status is-ok";
      inlineTestStatus.textContent = `连接成功：活跃 ${ov.stat.num_active} / 等待 ${ov.stat.num_waiting} / 已停 ${ov.stat.num_stopped}`;
    } catch (err) {
      inlineTestStatus.className = "inline-test-status is-err";
      inlineTestStatus.textContent = String(err?.message || err);
    } finally {
      inlineTestBtn.disabled = false;
    }
  });

  cfgToggleBtn.addEventListener("click", () => {
    const hidden = inlineCfgForm.classList.toggle("is-hidden");
    if (!hidden) {
      syncInlineInputs();
      inlineUrlInput.focus();
    }
  });
  inlineCloseBtn.addEventListener("click", () => inlineCfgForm.classList.add("is-hidden"));
  offlineCfgBtn.addEventListener("click", openInlineConfig);

  inlineCfgForm.addEventListener("submit", async (e) => {
    e.preventDefault();
    inlineSaveBtn.disabled = true;
    const nextUrl = inlineUrlInput.value.trim() || urlDefault;
    const nextSecret = inlineSecretInput.value.trim();
    const nextDir = inlineDirInput.value.trim();
    const nextSplit = Math.max(1, Math.min(64, Number(inlineSplitInput.value) || 16));
    try {
      await ctx.settings.update({url:nextUrl,...(nextSecret ? {secret:nextSecret} : {}),dir:nextDir,split:nextSplit});
      await ctx.call("options");
      inlineCfgForm.classList.add("is-hidden");
    } catch (err) {
      state.error = String(err?.message || err);
      render();
    } finally {
      inlineSaveBtn.disabled = false;
    }
  });

  syncInlineInputs();
  ctx.settings.onChange(syncInlineInputs);

  function showNextModal() {
    if (ctx.signal.aborted || activeModalItem || !pendingQueue.length) return;
    activeModalItem = pendingQueue.shift();
    if (activeModalItem.mode === "add") {
      modalTitleEl.textContent = "确认添加下载";
      modalTargetEl.textContent = activeModalItem.uri;
      modalOptsRowEl.style.display = "grid";
      modalDirInput.value = ctx.settings.get().dir || "";
      modalSplitInput.value = String(ctx.settings.get().split || 16);
      modalCancelBtn.textContent = "取消";
      modalConfirmBtn.textContent = "确认开始";
    } else {
      modalTitleEl.textContent = "拦截到新下载任务（已自动暂停）";
      modalTargetEl.textContent = `${activeModalItem.task.name}${activeModalItem.task.dir ? `  [${activeModalItem.task.dir}]` : ""}`;
      modalOptsRowEl.style.display = "none";
      modalCancelBtn.textContent = "取消并删除";
      modalConfirmBtn.textContent = "确认继续下载";
      ctx.workspace.focus();
    }
    modalEl.classList.remove("is-hidden");
  }

  function closeModal() {
    activeModalItem = null;
    modalEl.classList.add("is-hidden");
    showNextModal();
  }

  modalXBtn.addEventListener("click", () => modalCancelBtn.click());
  modalCancelBtn.addEventListener("click", async () => {
    const item = activeModalItem;
    closeModal();
    if (!item || item.mode !== "intercept") return;
    try {
      await ctx.call("control",{action:"remove",gid:item.task.gid});
      await refresh();
    } catch (err) {
      state.error = String(err?.message || err);
      render();
    }
  });

  modalConfirmBtn.addEventListener("click", async () => {
    const item = activeModalItem;
    closeModal();
    if (!item) return;
    try {
      if (item.mode === "add") {
        const dir = modalDirInput.value.trim() || null;
        const split = Math.max(1, Math.min(64, Number(modalSplitInput.value) || 16));
        const gid = await ctx.call("addUri",{uri:item.uri,dir,split});
        if (gid) {
          knownGids.add(gid);
          panelSubmittedGids.add(gid);
        }
        uriInput.value = "";
      } else {
        await ctx.call("control",{action:"unpause",gid:item.task.gid});
      }
      await refresh();
    } catch (err) {
      state.error = String(err?.message || err);
      render();
    }
  });

  function splitStopped() {
    const stopped = state.stopped || [];
    const complete = stopped.filter((t) => t.status === "complete");
    const error = stopped.filter((t) => t.status !== "complete");
    return { complete, error };
  }

  function getFilteredTasks() {
    const { active, waiting, filter } = state;
    const { complete, error } = splitStopped();
    if (filter === "active") return active;
    if (filter === "waiting") return waiting;
    if (filter === "complete") return complete;
    if (filter === "error") return error;
    return [...active, ...waiting, ...complete, ...error];
  }

  function render() {
    const { online, error, stat, active, waiting } = state;
    const { complete, error: errorTasks } = splitStopped();

    statusBadge.className = `status-badge ${online ? "is-online" : error ? "is-offline" : ""}`;
    statusBadge.innerHTML = `<span class="status-dot"></span>${online ? "在线" : error ? "离线" : "待机"}`;

    globalStatEl.textContent = `↓ ${formatSpeed(stat.download_speed)} · ↑ ${formatSpeed(stat.upload_speed)}`;

    if (error) {
      offlineBanner.classList.remove("is-hidden");
      offlineMsg.textContent = `aria2 离线: ${error}`;
    } else {
      offlineBanner.classList.add("is-hidden");
    }

    cntActive.textContent = String(active.length);
    cntWaiting.textContent = String(waiting.length);
    cntComplete.textContent = String(complete.length);
    cntError.textContent = String(errorTasks.length);
    cntAll.textContent = String(active.length + waiting.length + complete.length + errorTasks.length);

    const tasks = getFilteredTasks();
    if (!tasks.length) {
      taskListEl.innerHTML = `<div class="empty-state">当前分类暂无下载任务</div>`;
      return;
    }

    taskListEl.innerHTML = tasks
      .map((t) => {
        const isComplete = t.status === "complete";
        const isErr = t.status === "error" || t.status === "removed";
        const isPausedOrWaiting = t.status === "paused" || t.status === "waiting";
        const pct = Number(t.progress_pct || 0).toFixed(1);
        const fillCls = isErr ? "is-danger" : isPausedOrWaiting ? "is-warn" : "";
        const targetPath = t.file_path || t.dir || "";

        let actionBtns = "";
        if (isComplete) {
          actionBtns = `
            ${targetPath ? `<button class="btn btn-sm btn-primary" data-open-file="${escapeHtml(targetPath)}">打开</button>` : ""}
            ${targetPath ? `<button class="btn btn-sm" data-reveal-file="${escapeHtml(targetPath)}">在文件夹显示</button>` : ""}
            <button class="btn btn-sm btn-danger" data-action="removeDownloadResult" data-gid="${escapeHtml(t.gid)}">清理</button>
          `;
        } else if (isErr) {
          actionBtns = `
            <button class="btn btn-sm btn-danger" data-action="removeDownloadResult" data-gid="${escapeHtml(t.gid)}">清理</button>
          `;
        } else {
          actionBtns = `
            ${
              t.status === "active"
                ? `<button class="btn btn-sm" data-action="pause" data-gid="${escapeHtml(t.gid)}">暂停</button>`
                : `<button class="btn btn-sm btn-primary" data-action="unpause" data-gid="${escapeHtml(t.gid)}">继续</button>`
            }
            <button class="btn btn-sm btn-danger" data-action="remove" data-gid="${escapeHtml(t.gid)}">删除</button>
          `;
        }

        return `
          <div class="task-row">
            <div class="task-main">
              <div class="task-title-line">
                <span class="tag ${isErr ? "btn-danger" : ""}">${escapeHtml(t.status)}</span>
                <span class="task-name" title="${escapeHtml(t.name)}">${escapeHtml(t.name)}</span>
              </div>
              <div class="progress-track">
                <div class="progress-fill ${fillCls}" style="width:${Math.max(0, Math.min(100, Number(pct)))}%"></div>
              </div>
              <div class="task-stats">
                <span>${pct}%</span>
                <span>${formatBytes(t.completed_length)} / ${formatBytes(t.total_length)}</span>
                <span>↓ ${formatSpeed(t.download_speed)}</span>
                <span>连接 ${t.connections}</span>
                ${t.dir ? `<span>${escapeHtml(t.dir)}</span>` : ""}
                ${t.error_message ? `<span style="color:var(--danger);">${escapeHtml(t.error_message)}</span>` : ""}
              </div>
            </div>
            <div class="task-actions">${actionBtns}</div>
          </div>
        `;
      })
      .join("");
  }

  async function refresh() {
    if (ctx.signal.aborted) return;
    if (refreshing) {
      pendingRefresh = true;
      return;
    }
    refreshing = true;
    try {
      const overview = await ctx.call("overview");
      state.online = true;
      state.error = "";
      state.stat = overview.stat;
      state.active = overview.active || [];
      state.waiting = overview.waiting || [];
      state.stopped = overview.stopped || [];

      const liveList = [...state.active, ...state.waiting];
      if (!baselineInitialized) {
        for (const t of [...liveList, ...state.stopped]) {
          knownGids.add(t.gid);
        }
        baselineInitialized = true;
      } else if (confirmInterceptEl.checked) {
        for (const t of liveList) {
          if (!knownGids.has(t.gid) && !panelSubmittedGids.has(t.gid)) {
            knownGids.add(t.gid);
            if (t.status === "active" || t.status === "waiting") {
              await ctx.call("control",{action:"pause",gid:t.gid})
                .catch(() => {});
              pendingQueue.push({ mode: "intercept", task: t });
            }
          }
        }
        showNextModal();
      } else {
        for (const t of liveList) knownGids.add(t.gid);
      }
    } catch (err) {
      state.online = false;
      state.error = String(err?.message || err);
    } finally {
      refreshing = false;
    }
    render();
    if (ctx.signal.aborted) return;
    ctx.metric("aria2 ↓",state.online ? formatSpeed(state.stat.download_speed) : "离线");
    ctx.status(state.online ? "online" : "offline",state.online ? `${state.stat.num_active} 个下载中 · ${state.stat.num_waiting} 个等待中` : state.error);
    ctx.changed();
    if (pendingRefresh) {
      pendingRefresh = false;
      await refresh();
    }
  }

  function handleAddUri() {
    const uri = uriInput.value.trim();
    if (!uri) return;
    if (confirmInterceptEl.checked) {
      pendingQueue.push({ mode: "add", uri });
      showNextModal();
      return;
    }
    addBtn.disabled = true;
    ctx.call("addUri",{uri})
      .then((gid) => {
        if (gid) {
          knownGids.add(gid);
          panelSubmittedGids.add(gid);
        }
        uriInput.value = "";
        return refresh();
      })
      .catch((err) => {
        state.error = String(err?.message || err);
        render();
      })
      .finally(() => {
        addBtn.disabled = false;
      });
  }

  addBtn.addEventListener("click", handleAddUri);
  uriInput.addEventListener("keydown", (e) => {
    if (e.key === "Enter") {
      e.preventDefault();
      handleAddUri();
    }
  });

  filterTabsEl.addEventListener("click", (e) => {
    const btn = e.target.closest(".tab-btn");
    if (!btn) return;
    state.filter = btn.dataset.filter;
    for (const el of filterTabsEl.querySelectorAll(".tab-btn")) {
      el.classList.toggle("is-active", el === btn);
    }
    render();
  });

  taskListEl.addEventListener("click", async (e) => {
    const openBtn = e.target.closest("button[data-open-file]");
    if (openBtn) {
      try {
        await ctx.call("open",{path:openBtn.dataset.openFile});
      } catch (err) {
        state.error = String(err?.message || err);
        render();
      }
      return;
    }
    const revealBtn = e.target.closest("button[data-reveal-file]");
    if (revealBtn) {
      try {
        await ctx.call("reveal",{path:revealBtn.dataset.revealFile});
      } catch (err) {
        state.error = String(err?.message || err);
        render();
      }
      return;
    }
    const btn = e.target.closest("button[data-action]");
    if (!btn) return;
    btn.disabled = true;
    try {
      await ctx.call("control",{action:btn.dataset.action,gid:btn.dataset.gid});
      await refresh();
    } catch (err) {
      state.error = String(err?.message || err);
      render();
    }
  });

  pauseAllBtn.addEventListener("click", async () => {
    try {
      await ctx.call("pauseAll");
      await refresh();
    } catch (err) {
      state.error = String(err?.message || err);
      render();
    }
  });

  refreshBtn.addEventListener("click", refresh);
  retryBtn.addEventListener("click", refresh);
  ctx.onNative("aria2-event",()=>refresh()).catch(e=>ctx.status("error",e.message));

  return {refresh,focus:()=>uriInput.focus()};
}
