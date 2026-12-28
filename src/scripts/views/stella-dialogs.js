import { api } from "../api.js";
import { mountPopoverSelect } from "../popover-select.js";
import { DEFAULT_CHIEF_AVATAR, escapeHtml, store } from "../store.js";
import {
  getPluginGalaxiaAgents, PRESET_AVATARS, renderMemberAvatarHtml, openAvatarPickerModal,
  getGalaxiaMemberModelOptions, applyStellaStateSnapshot,
} from "./stella-shared.js";

export function openProfileModal({ onSaved } = {}) {
  const existing = document.getElementById("hub-profile-modal");
  if (existing) existing.remove();

  let selectedAvatar = store.stella.chief_avatar || DEFAULT_CHIEF_AVATAR;
  const backdrop = document.createElement("div");
  backdrop.id = "hub-profile-modal";
  backdrop.className = "hub-modal-backdrop";
  backdrop.innerHTML = `
    <div class="hub-modal" style="width:min(460px, 92vw);">
      <div class="hub-modal-head">
        <h4>自定义 Stella 主 Bot 形象与昵称</h4>
        <button class="icon-mini-btn" type="button" id="prof-close">✕</button>
      </div>
      <div class="inline-field">
        <label for="prof-name-input">主 Bot 称呼</label>
        <input class="input" id="prof-name-input" type="text" value="${escapeHtml(store.stella.chief_name || "Stella")}" placeholder="如：Stella / 主 Bot / Assistant" />
      </div>
      <div class="inline-field">
        <label>选择头像</label>
        <div class="chief-avatar-grid" id="prof-avatar-grid">
          ${PRESET_AVATARS.map(
            (a) => `
            <button type="button" class="chief-avatar-opt ${selectedAvatar === a.id ? "is-active" : ""}" data-avatar-path="${escapeHtml(a.id)}" title="${escapeHtml(a.label)}">
              <img src="${escapeHtml(a.id)}" alt="${escapeHtml(a.label)}" />
            </button>
          `
          ).join("")}
          <label class="chief-avatar-opt is-upload" title="从本地上传图片作为头像">
            <span>+ 本地</span>
            <input type="file" id="prof-avatar-upload" accept="image/*" style="display:none;" />
          </label>
        </div>
      </div>
      <div class="hub-modal-foot">
        <button class="btn btn-sm" type="button" id="prof-cancel">取消</button>
        <button class="btn btn-sm btn-primary" type="button" id="prof-save">保存档案</button>
      </div>
    </div>
  `;
  document.body.appendChild(backdrop);

  const grid = backdrop.querySelector("#prof-avatar-grid");
  const nameInput = backdrop.querySelector("#prof-name-input");
  const uploadInput = backdrop.querySelector("#prof-avatar-upload");

  grid.addEventListener("click", (e) => {
    const btn = e.target.closest("[data-avatar-path]");
    if (!btn) return;
    selectedAvatar = btn.dataset.avatarPath;
    for (const el of grid.querySelectorAll(".chief-avatar-opt")) {
      el.classList.toggle("is-active", el === btn);
    }
  });

  uploadInput.addEventListener("change", () => {
    const file = uploadInput.files?.[0];
    if (!file) return;
    const reader = new FileReader();
    reader.onload = () => {
      if (typeof reader.result === "string") {
        selectedAvatar = reader.result;
        for (const el of grid.querySelectorAll(".chief-avatar-opt")) el.classList.remove("is-active");
      }
    };
    reader.readAsDataURL(file);
  });

  const close = () => backdrop.remove();
  backdrop.querySelector("#prof-close").addEventListener("click", close);
  backdrop.querySelector("#prof-cancel").addEventListener("click", close);

  backdrop.querySelector("#prof-save").addEventListener("click", async () => {
    const nextName = nameInput.value.trim() || "Stella";
    const nextState = await api.stellaUpdateProfile(nextName, selectedAvatar);
    applyStellaStateSnapshot(nextState);
    onSaved?.(nextState);
    close();
  });
}

export function openNewGalaxiaModal({
  agentSvgFn,
  projectFolders = [],
  getAgentModelOptions = null,
  ensureAgentCatalog = null,
  isAgentCatalogLoaded = null,
  onCreated,
} = {}) {
  const existing = document.getElementById("hub-galaxia-modal");
  if (existing) existing.remove();

  const agents = getPluginGalaxiaAgents();
  let chosenDir = projectFolders[0]?.path || "";
  let draftSeq = 1;
  const makeDraft = (agentId, overrides = {}) => {
    const ag = agents.find((a) => a.id === agentId) || agents[0] || { id: agentId || "antigravity", label: agentId || "Agent" };
    return {
      uid: `d-${draftSeq++}`,
      agent_type: ag.id,
      display_name: overrides.display_name ?? ag.label,
      role: overrides.role ?? "",
      avatar: overrides.avatar ?? "",
      model: overrides.model ?? "",
    };
  };
  const preferred = ["claude", "codex", "antigravity"];
  const initAgents = preferred.filter((id) => agents.some((a) => a.id === id)).slice(0, 2);
  for (const a of agents) {
    if (initAgents.length >= 2) break;
    if (!initAgents.includes(a.id)) initAgents.push(a.id);
  }
  const draftMembers = initAgents.map((id) => makeDraft(id));

  const folderOptions = [
    ...(projectFolders.length
      ? projectFolders.map((f) => ({
          value: f.path || "",
          label: f.alias || f.name || f.path,
          sub: f.git_branch || f.path,
        }))
      : [{ value: "", label: "默认工作区", sub: "未检测到项目文件夹" }]),
  ];

  const backdrop = document.createElement("div");
  backdrop.id = "hub-galaxia-modal";
  backdrop.className = "hub-modal-backdrop";
  backdrop.innerHTML = `
    <div class="hub-modal galaxia-create-modal" style="width:min(660px, 95vw);">
      <div class="hub-modal-head">
        <h4>新建多 Agent 群聊</h4>
        <button class="icon-mini-btn" type="button" id="swm-close">✕</button>
      </div>
      <div class="galaxia-create-grid">
        <div class="inline-field">
          <label for="swm-title-input">群聊名称</label>
          <input class="input" id="swm-title-input" type="text" placeholder="如：前后端联调群 / 漏洞排查群" value="协同工作群" />
        </div>
        <div class="inline-field">
          <label>共用项目文件夹</label>
          <div id="swm-folder-host"></div>
        </div>
      </div>
      <div class="inline-field">
        <label for="swm-goal-input">群聊总目标 <span class="account-note">（可选）</span></label>
        <input class="input" id="swm-goal-input" type="text" placeholder="描述本次群聊协作要达成的目标..." />
      </div>
      <div class="inline-field">
        <div class="galaxia-builder-head">
          <label>群聊成员编排 <span class="account-note">（支持添加复数个同类型 Agent，自定义名称、职责与头像）</span></label>
          <button class="btn btn-sm" type="button" id="swm-add-row" ${agents.length ? "" : "disabled"}>+ 添加成员</button>
        </div>
        <div class="galaxia-builder-list" id="swm-members"></div>
      </div>
      <div class="hub-modal-foot">
        <button class="btn btn-sm" type="button" id="swm-cancel">取消</button>
        <button class="btn btn-sm btn-primary" type="button" id="swm-create" ${agents.length ? "" : "disabled"}>创建并进群</button>
      </div>
    </div>
  `;
  document.body.appendChild(backdrop);

  mountPopoverSelect(backdrop.querySelector("#swm-folder-host"), {
    value: chosenDir,
    options: folderOptions,
    searchable: folderOptions.length > 5,
    dropDirection: "down",
    onChange: (val) => {
      chosenDir = val;
    },
  });

  const membersHost = backdrop.querySelector("#swm-members");
  const createBtn = backdrop.querySelector("#swm-create");

  function renderBuilderRows() {
    if (!agents.length) {
      membersHost.innerHTML = `<div class="account-note" style="padding:8px 0;">当前未启用任何 Agent 插件，请先在「插件」页启用本地代理插件。</div>`;
      createBtn.disabled = true;
      return;
    }
    createBtn.disabled = draftMembers.length === 0;
    if (!draftMembers.length) {
      membersHost.innerHTML = `<div class="empty-state" style="padding:12px;">暂无成员，请点击右上角「+ 添加成员」。</div>`;
      return;
    }
    membersHost.innerHTML = draftMembers
      .map(
        (row, idx) => `
      <div class="galaxia-builder-row" data-row-uid="${escapeHtml(row.uid)}">
        <button type="button" class="galaxia-avatar-btn" data-row-avatar="${escapeHtml(row.uid)}" title="点击自定义头像">
          ${renderMemberAvatarHtml(row, agentSvgFn, "is-md")}
        </button>
        <div class="galaxia-builder-fields">
          <div class="galaxia-builder-top">
            <div class="galaxia-builder-agent" data-row-agent="${escapeHtml(row.uid)}" data-row-idx="${idx}"></div>
            <input class="input input-sm galaxia-builder-name" type="text" data-row-name="${escapeHtml(row.uid)}" value="${escapeHtml(row.display_name)}" placeholder="成员名称（如：后端架构师）" />
            <div class="galaxia-builder-model" data-row-model="${escapeHtml(row.uid)}" data-row-idx="${idx}"></div>
          </div>
          <input class="input input-sm galaxia-builder-role" type="text" data-row-role="${escapeHtml(row.uid)}" value="${escapeHtml(row.role)}" placeholder="成员职责（可选，留空不指定分工）" />
        </div>
        <div class="galaxia-builder-acts">
          <button type="button" class="icon-mini-btn" data-row-dup="${escapeHtml(row.uid)}" title="复制该成员">⧉</button>
          <button type="button" class="icon-mini-btn" data-row-del="${escapeHtml(row.uid)}" title="移除成员">✕</button>
        </div>
      </div>
    `
      )
      .join("");

    const total = draftMembers.length;
    for (const row of draftMembers) {
      const idx = draftMembers.indexOf(row);
      const dropDir = total > 2 && idx >= total - 1 ? "up" : "down";
      const agentHost = membersHost.querySelector(`[data-row-agent="${row.uid}"]`);
      const modelHost = membersHost.querySelector(`[data-row-model="${row.uid}"]`);
      const mountRowModel = (ensured = false) => {
        if (!modelHost || !modelHost.isConnected) return;
        mountPopoverSelect(modelHost, {
          value: row.model || "",
          placeholder: "默认模型",
          compact: true,
          searchable: true,
          dropDirection: dropDir,
          options: getGalaxiaMemberModelOptions(row.agent_type, getAgentModelOptions),
          onChange: (val) => {
            row.model = val || "";
          },
        });
        const loaded =
          typeof isAgentCatalogLoaded === "function"
            ? isAgentCatalogLoaded(row.agent_type)
            : (getAgentModelOptions?.(row.agent_type) || []).length > 0;
        if (!ensured && !loaded && typeof ensureAgentCatalog === "function") {
          ensureAgentCatalog(row.agent_type).then(() => mountRowModel(true));
        }
      };
      if (agentHost) {
        mountPopoverSelect(agentHost, {
          value: row.agent_type,
          compact: true,
          dropDirection: dropDir,
          options: agents.map((a) => ({
            value: a.id,
            label: a.label,
            iconHtml: agentSvgFn ? agentSvgFn(a.id) : "",
          })),
          onChange: (nextAgent) => {
            const prevLabel = agents.find((a) => a.id === row.agent_type)?.label || row.agent_type;
            const nextLabel = agents.find((a) => a.id === nextAgent)?.label || nextAgent;
            row.agent_type = nextAgent;
            row.model = "";
            if (!row.display_name.trim() || row.display_name.trim() === prevLabel) {
              row.display_name = nextLabel;
              const nameEl = membersHost.querySelector(`[data-row-name="${row.uid}"]`);
              if (nameEl) nameEl.value = nextLabel;
            }
            if (!row.avatar) {
              const avBtn = membersHost.querySelector(`[data-row-avatar="${row.uid}"]`);
              if (avBtn) avBtn.innerHTML = renderMemberAvatarHtml(row, agentSvgFn, "is-md");
            }
            mountRowModel();
          },
        });
      }
      mountRowModel();
    }
  }

  renderBuilderRows();

  backdrop.querySelector("#swm-add-row")?.addEventListener("click", () => {
    if (!agents.length) return;
    const nextAgent = agents[draftMembers.length % agents.length];
    const countSame = draftMembers.filter((r) => r.agent_type === nextAgent.id).length;
    draftMembers.push(
      makeDraft(nextAgent.id, {
        display_name: countSame ? `${nextAgent.label} ${countSame + 1}` : nextAgent.label,
      })
    );
    renderBuilderRows();
  });

  membersHost.addEventListener("input", (e) => {
    const nameEl = e.target.closest("[data-row-name]");
    if (nameEl) {
      const row = draftMembers.find((r) => r.uid === nameEl.dataset.rowName);
      if (row) row.display_name = nameEl.value;
      return;
    }
    const roleEl = e.target.closest("[data-row-role]");
    if (roleEl) {
      const row = draftMembers.find((r) => r.uid === roleEl.dataset.rowRole);
      if (row) row.role = roleEl.value;
    }
  });

  membersHost.addEventListener("click", (e) => {
    const avBtn = e.target.closest("[data-row-avatar]");
    if (avBtn) {
      const row = draftMembers.find((r) => r.uid === avBtn.dataset.rowAvatar);
      if (!row) return;
      openAvatarPickerModal({
        currentAvatar: row.avatar,
        agentType: row.agent_type,
        agentSvg: agentSvgFn,
        onSelect: (nextAvatar) => {
          row.avatar = nextAvatar || "";
          avBtn.innerHTML = renderMemberAvatarHtml(row, agentSvgFn, "is-md");
        },
      });
      return;
    }
    const dupBtn = e.target.closest("[data-row-dup]");
    if (dupBtn) {
      const row = draftMembers.find((r) => r.uid === dupBtn.dataset.rowDup);
      if (!row) return;
      const idx = draftMembers.indexOf(row);
      const countSame = draftMembers.filter((r) => r.agent_type === row.agent_type).length;
      const baseLabel = agents.find((a) => a.id === row.agent_type)?.label || row.agent_type;
      draftMembers.splice(
        idx + 1,
        0,
        makeDraft(row.agent_type, {
          display_name: `${baseLabel} ${countSame + 1}`,
          role: row.role,
          avatar: row.avatar,
          model: row.model,
        })
      );
      renderBuilderRows();
      return;
    }
    const delBtn = e.target.closest("[data-row-del]");
    if (delBtn) {
      const idx = draftMembers.findIndex((r) => r.uid === delBtn.dataset.rowDel);
      if (idx >= 0) {
        draftMembers.splice(idx, 1);
        renderBuilderRows();
      }
    }
  });

  const close = () => backdrop.remove();
  backdrop.querySelector("#swm-close").addEventListener("click", close);
  backdrop.querySelector("#swm-cancel").addEventListener("click", close);

  createBtn.addEventListener("click", async () => {
    const title = backdrop.querySelector("#swm-title-input").value.trim() || "协同工作群";
    const goal = backdrop.querySelector("#swm-goal-input").value.trim();
    if (!draftMembers.length) return;
    const memberSpecs = draftMembers.map((r) => ({
      agent_type: r.agent_type,
      display_name: r.display_name.trim() || null,
      role: r.role.trim() || null,
      avatar: r.avatar.trim() || null,
      model: r.model.trim() || null,
    }));
    if(createBtn.disabled)return;
    createBtn.disabled=true;
    try {
    const nextState = await api.galaxiaCreateRoom(
      title,
      memberSpecs.map((s) => s.agent_type),
      null,
      chosenDir || null,
      memberSpecs,
      goal || null
    );
    applyStellaStateSnapshot(nextState);
    const createdRoom = nextState.swarm_rooms?.[0];
    close();
    if (createdRoom) await onCreated?.(createdRoom.id);
    } catch(err) {const field=backdrop.querySelector("#swm-title-input");field.setCustomValidity(String(err?.message||err));field.reportValidity();field.addEventListener("input",()=>field.setCustomValidity(""),{once:true});}
    finally {createBtn.disabled=false;}
  });
}
