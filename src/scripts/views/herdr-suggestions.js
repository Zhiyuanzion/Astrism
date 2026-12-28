import { bundled as BUNDLED_PLUGINS } from "../../plugins/registry.js";
import { BUILTIN_AGENT_KEYS } from "../../plugins/agents/shared.js";
import { agentServiceKey } from "../chat-display.js";
import { api } from "../api.js";
import { openProjectFiles } from "./project-files.js";
import { changeRelativePath } from "./herdr-changes.js";
import { escapeHtml, store } from "../store.js";
import { agentDisplayName } from "./herdr-agents.js";
import { catalogKey } from "./herdr-models.js";

export function installComposerSuggestions({
  container, subpanelPaneEl, promptInput, selectedLocalProject,
  detailsBySessionId, chatHistoryDetailBySessionId, activeStreams, queues,
  controls, setDraft, library, sessionFor, canSteer, steer, handleSendPrompt,
  openCurrentFolderChat, launchHive, handleGoalCommand, handlePlanCommand,
  state,
}) {
  const slashMenuEl = container.querySelector("#herdr-slash-menu");
  const mentionMenuEl = container.querySelector("#herdr-mention-menu");
  let slashInput, slashItems = [], slashActive = 0, slashRenderedSig = "", slashDismissed = false;
  let mentionInput, mentionItems = [], mentionActive = 0, mentionToken = null, mentionRenderedSig = "", mentionDismissed = false;
  const agentSlashCache = new Map();
  const agentSlashPending = new Set();
  const agentMentionCache = new Map();
  const agentMentionPending = new Set();
  const hubPluginEnabledCache = { at: 0, ids: null };

  const SLASH_SOURCE_LABELS = {
    panel: "面板",
    skill: "技能",
    command: "命令",
    builtin: "内置",
  };

  const MENTION_KIND_META = {
    plugin: { group: "插件", label: "插件", order: 0 },
    mcp: { group: "MCP 服务", label: "MCP", order: 1 },
    extension: { group: "扩展", label: "扩展", order: 2 },
    skill: { group: "技能", label: "技能", order: 3 },
    agent: { group: "代理", label: "代理", order: 4 },
    file: { group: "项目文件", label: "文件", order: 5 },
  };

  function closeSlashMenu(dismiss = false) {
    slashItems = [];
    slashRenderedSig = "";
    if (dismiss) slashDismissed = true;
    slashMenuEl.classList.add("is-hidden");
  }

  function closeMentionMenu(dismiss = false) {
    mentionItems = [];
    mentionToken = null;
    mentionRenderedSig = "";
    if (dismiss) mentionDismissed = true;
    mentionMenuEl.classList.add("is-hidden");
  }

  function composerAgentContext(input) {
    const fresh = input !== promptInput;
    const sid = state.composerSid;
    if (fresh) {
      return {
        fresh: true,
        sid: null,
        terminal: null,
        agent: state.selectedNewChatAgent || "",
        cwd: selectedLocalProject() || "",
      };
    }
    const terminal = store.herdr.sessions.find((s) => s.id === sid && s.is_live) || null;
    const sess = sessionFor(sid);
    return {
      fresh: false,
      sid,
      terminal,
      agent: terminal?.agent || sess?.agent || "",
      cwd: terminal?.project || sess?.cwd || selectedLocalProject() || "",
    };
  }

  function ensureAgentSlashCommands(agent, cwd, input, sid) {
    const key = catalogKey(agent) || String(agent || "").trim().toLowerCase();
    if (!key) return [];
    const cacheKey = `${key}\0${cwd || ""}`;
    if (agentSlashCache.has(cacheKey)) return agentSlashCache.get(cacheKey);
    if (!agentSlashPending.has(cacheKey)) {
      agentSlashPending.add(cacheKey);
      api.herdrAgentSlashCommands(key, cwd || null)
        .then((rows) => {
          const clean = (Array.isArray(rows) ? rows : [])
            .filter((row) => row && row.cmd && !row.panel)
            .map((row) => ({
              cmd: String(row.cmd).replace(/^\/+/, "").trim(),
              desc: String(row.desc || "").trim(),
              source: row.source === "skill" || row.source === "command" || row.source === "builtin" ? row.source : "builtin",
              usage: row.usage || "",
            }))
            .filter((row) => row.cmd);
          agentSlashCache.set(cacheKey, clean);
          if (slashInput === input && !slashDismissed && (input !== promptInput || state.composerSid === sid) && /^\/[\w-]*$/.test(input.value)) {
            maybeShowSlashMenu(input);
          }
        })
        .catch(() => {
          agentSlashCache.set(cacheKey, []);
        })
        .finally(() => {
          agentSlashPending.delete(cacheKey);
        });
    }
    return [];
  }

  function slashCommands(input) {
    const ctx = composerAgentContext(input);
    const { fresh, sid, terminal, agent, cwd } = ctx;
    const list = [
      ["help", "显示可用命令", () => fillSlash(input, "/"), false, "panel"],
      ["search", "搜索会话 · Ctrl+Shift+F", () => controls.openSearch(), false, "panel"],
      ["shortcuts", "键盘快捷键 · Ctrl+/", library.help, false, "panel"],
      ["archived", "查看已归档的对话", library.showArchive, false, "panel"],
    ];
    if (!terminal) {
      const picker = input.closest(".harness-composer-card")?.querySelector(".model-picker-wrap");
      const choose = (thinking) => {
        const trigger = picker?.querySelector("[data-mtp-trigger]");
        if (trigger?.getAttribute("aria-expanded") !== "true") trigger?.click();
        if (thinking) picker?.querySelector("[data-orbit-index][aria-checked='true'], [data-orbit-index]:not(:disabled), [data-mtp-think-val].is-active, [data-mtp-think-val]")?.focus();
      };
      list.push(
        ["model", "选择模型", () => choose(false), false, "panel"],
        ["thinking", "选择思考强度", () => choose(true), false, "panel"],
      );
    }
    const dir = cwd || selectedLocalProject();
    if (dir && !terminal) list.push(["files", "浏览当前文件夹", () => openProjectFiles(dir), false, "panel"]);
    if (!terminal) {
      list.push(
        ["goal", "设置或清空置顶目标（/goal 内容 或 /goal clear）", (arg) => handleGoalCommand?.(arg, input, fresh ? null : sid), false, "panel"],
        ["plan", "进入或切换规划对齐模式（可附带目标）", (arg) => handlePlanCommand?.(arg, input, fresh ? null : sid), false, "panel"],
        ["galaxia", "发起 Galaxia / Dispersion 多 Agent 协作", (goal) => launchHive(goal, input, fresh ? null : sid), false, "panel"],
        ["swarm", "（兼容）同 /galaxia 多 Agent 协作", (goal) => launchHive(goal, input, fresh ? null : sid), false, "panel"],
      );
    }
    if (!fresh) {
      list.push(
        ["new", "在当前文件夹新建对话", openCurrentFolderChat, false, "panel"],
        ["find", "查找对话内容 · Ctrl+F", controls.openFind, false, "panel"],
        ["status", "查看会话信息", controls.openInfo, false, "panel"],
      );
      if (!terminal && sessionFor(sid)) {
        list.push(
          ["pin", "置顶或取消置顶", library.pin, false, "panel"],
          ["rename", "重命名对话", library.rename, false, "panel"],
          ["archive", "归档当前对话", library.archive, false, "panel"],
        );
      }
      if (controls.run(sid) || activeStreams.get(sid)?.staging || terminal) {
        list.push(["stop", "停止当前轮次", controls.stop, false, "panel"]);
      }
      if (canSteer(sid)) list.push(["steer", "直接插话 · Alt+Enter", () => fillSlash(input, "/steer "), false, "panel"]);
      if (controls.active(sid) || queues.has(sid)) list.push(["queue", "加入消息队列", () => fillSlash(input, "/queue "), false, "panel"]);
    }

    const seen = new Set(list.map((row) => row[0].toLowerCase()));
    const remoteRows = ensureAgentSlashCommands(agent, cwd, input, sid);
    for (const row of remoteRows) {
      const lower = row.cmd.toLowerCase();
      if (seen.has(lower)) continue;
      seen.add(lower);
      list.push([row.cmd, row.desc || row.usage || "Agent 命令", null, true, row.source || "builtin"]);
    }
    return list;
  }

  function fillSlash(input, value) {
    input.value = value;
    input.dispatchEvent(new Event("input", { bubbles: true }));
    input.focus();
  }

  function sendRawSlashCommand(input, rawCmd) {
    closeSlashMenu();
    closeMentionMenu();
    const cmdText = rawCmd.startsWith("/") ? rawCmd : `/${rawCmd}`;
    if (input === promptInput) {
      promptInput.value = cmdText;
      setDraft(state.composerSid, cmdText);
      controls.paint();
      handleSendPrompt(true);
    } else {
      const form = input.closest("form");
      input.value = cmdText;
      state.newChatDraft = cmdText;
      if (form) {
        form.dataset.bypassSlash = "1";
        form.requestSubmit();
      }
    }
  }

  function renderSlashMenu() {
    if (!slashItems.length) return closeSlashMenu();
    const card = slashInput?.closest(".harness-composer-card");
    if (card && slashMenuEl.parentElement !== card) card.append(slashMenuEl);
    const sig = JSON.stringify([slashActive, slashItems.map((it) => [it[0], it[1], it[4]])]);
    if (sig !== slashRenderedSig) {
      slashRenderedSig = sig;
      slashMenuEl.innerHTML = slashItems
        .map(([cmd, desc, , agentCmd, source], i) => {
          const srcKey = source || (agentCmd ? "builtin" : "panel");
          const badge = SLASH_SOURCE_LABELS[srcKey] || "命令";
          return `<button type="button" class="slash-item ${i === slashActive ? "is-active" : ""}" role="option" aria-selected="${i === slashActive}" data-slash-idx="${i}">
            <span class="slash-cmd">/${escapeHtml(cmd)}</span>
            <span class="slash-badge slash-badge--${escapeHtml(srcKey)}">${escapeHtml(badge)}</span>
            <span class="slash-desc">${escapeHtml(desc)}</span>
          </button>`;
        })
        .join("");
    }
    slashMenuEl.classList.remove("is-hidden");
    slashMenuEl.querySelector(".is-active")?.scrollIntoView({ block: "nearest" });
  }

  function maybeShowSlashMenu(input) {
    slashInput = input;
    slashDismissed = false;
    if (!/^\/[\w-]*$/.test(input.value)) return closeSlashMenu();
    closeMentionMenu();
    const query = input.value.slice(1).toLowerCase();
    const all = slashCommands(input);
    slashItems = all.filter(([cmd, desc]) => cmd.toLowerCase().includes(query) || String(desc || "").toLowerCase().includes(query));
    slashItems.sort((a, b) => {
      const as = a[0].toLowerCase().startsWith(query) ? 0 : 1;
      const bs = b[0].toLowerCase().startsWith(query) ? 0 : 1;
      return as - bs;
    });
    if (slashActive >= slashItems.length) slashActive = 0;
    renderSlashMenu();
  }

  function executeSlash(input, picked, { tabComplete = false } = {}) {
    if (!picked && input.value.trim() === "/") {
      maybeShowSlashMenu(input);
      return true;
    }
    const match = /^\/([\w-]+)(?:\s+([\s\S]*))?$/.exec(input.value.trim());
    if (!match && !picked) return false;
    if (picked && slashInput !== input) return true;
    const command = picked || slashCommands(input).find(([cmd]) => cmd.toLowerCase() === match[1].toLowerCase());
    const args = picked ? "" : match?.[2]?.trim();

    if (tabComplete && picked) {
      closeSlashMenu();
      fillSlash(input, `/${picked[0]} `);
      return true;
    }

    // Non-panel Agent command (e.g. /compact, /review, /workflow-authoring):
    // send directly through the normal pipeline.
    if (command?.[3]) {
      if (picked) {
        sendRawSlashCommand(input, `/${command[0]}`);
        return true;
      }
      closeSlashMenu();
      return false;
    }
    if (command?.[0] === "swarm" || command?.[0] === "galaxia" || command?.[0] === "goal" || command?.[0] === "plan") {
      closeSlashMenu();
      fillSlash(input, "");
      command[2](args || "");
      return true;
    }
    if (!command) {
      closeSlashMenu();
      return false;
    }
    closeSlashMenu();
    if (args && command[0] === "steer") {
      steer(null, args);
      return true;
    }
    if (args && command[0] === "queue") {
      fillSlash(input, args);
      handleSendPrompt(true);
      return true;
    }
    if (args) {
      if (input === promptInput) controls.setNotice(state.composerSid, "此命令不接受参数");
      else {
        const msgEl = subpanelPaneEl.querySelector("#new-chat-msg");
        if (msgEl) msgEl.textContent = "此命令不接受参数";
      }
      return true;
    }
    fillSlash(input, "");
    command[2]();
    return true;
  }

  function slashKey(input, e) {
    if (slashInput !== input || !slashItems.length || e.shiftKey) return false;
    if (!["ArrowDown", "ArrowUp", "Enter", "Tab", "Escape"].includes(e.key)) return false;
    e.preventDefault();
    e.stopPropagation();
    if (e.key === "Escape") closeSlashMenu(true);
    else if (e.key === "Enter") executeSlash(input, slashItems[slashActive]);
    else if (e.key === "Tab") executeSlash(input, slashItems[slashActive], { tabComplete: true });
    else {
      slashActive = (slashActive + (e.key === "ArrowDown" ? 1 : -1) + slashItems.length) % slashItems.length;
      renderSlashMenu();
    }
    return true;
  }

  // ===== @ Mention Menu (Real Agent plugins / MCP / extensions / skills + Hub plugins + agents + cached files) =====
  function ensureHubPluginsList() {
    if (hubPluginEnabledCache.ids && Date.now() - hubPluginEnabledCache.at < 30000) return;
    hubPluginEnabledCache.at = Date.now();
    api.pluginList?.()
      .then((rows) => {
        if (!Array.isArray(rows)) return;
        hubPluginEnabledCache.ids = new Set(rows.filter((r) => r && r.enabled !== false).map((r) => r.id));
        if (mentionInput && !mentionMenuEl.classList.contains("is-hidden")) maybeShowMentionMenu(mentionInput);
      })
      .catch(() => {});
  }

  function ensureAgentMentions(agent, cwd, input, sid) {
    const key = catalogKey(agent) || String(agent || "").trim().toLowerCase();
    if (!key) return [];
    const cacheKey = `${key}\0${cwd || ""}`;
    if (agentMentionCache.has(cacheKey)) return agentMentionCache.get(cacheKey);
    if (!agentMentionPending.has(cacheKey)) {
      agentMentionPending.add(cacheKey);
      api.herdrAgentMentions?.(key, cwd || null)
        .then((res) => {
          const rawItems = Array.isArray(res?.items) ? res.items : Array.isArray(res) ? res : [];
          const clean = rawItems
            .filter((it) => it && it.id)
            .map((it) => ({
              id: String(it.id).trim(),
              label: String(it.label || it.id).trim(),
              kind: MENTION_KIND_META[it.kind] ? it.kind : "plugin",
              desc: String(it.desc || "").trim(),
              source: String(it.source || "").trim(),
            }))
            .filter((it) => it.id);
          agentMentionCache.set(cacheKey, clean);
          if (mentionInput === input && !mentionDismissed && (input !== promptInput || state.composerSid === sid) && detectMentionToken(input)) {
            maybeShowMentionMenu(input);
          }
        })
        .catch(() => {
          agentMentionCache.set(cacheKey, []);
        })
        .finally(() => {
          agentMentionPending.delete(cacheKey);
        });
    }
    return [];
  }

  function cachedProjectFileMentions(cwd) {
    const files = new Set();
    const sid = state.composerSid;
    const addPath = (raw) => {
      if (typeof raw !== "string" || !raw.trim()) return;
      const rel = cwd ? changeRelativePath(cwd, raw) : raw.replace(/\\/g, "/");
      if (rel && rel.length <= 160 && !rel.includes("..")) files.add(rel);
    };
    if (sid) {
      const logs = store.herdr.logsBySession.get(sid) || [];
      for (const entry of logs) {
        if (Array.isArray(entry.tools)) {
          for (const t of entry.tools) {
            const args = t?.args || t?.input;
            if (args?.path) addPath(args.path);
            if (args?.file_path) addPath(args.file_path);
            if (Array.isArray(args?.files)) for (const f of args.files) if (f?.path) addPath(f.path);
          }
        }
        if (Array.isArray(entry.files)) for (const f of entry.files) if (f?.name) addPath(f.name);
      }
      const detail = (sid.startsWith("past:") ? detailsBySessionId : chatHistoryDetailBySessionId).get(sid);
      for (const turn of detail?.turns || []) {
        for (const b of turn.blocks || []) {
          if (b.block_type === "tool_use" && b.input_preview) {
            try {
              const obj = JSON.parse(b.input_preview);
              if (obj?.path) addPath(obj.path);
              if (obj?.file_path) addPath(obj.file_path);
              if (obj?.Path) addPath(obj.Path);
            } catch {
              // Ignore non-JSON previews.
            }
          }
        }
      }
    }
    return [...files].slice(0, 30).map((rel) => ({
      id: rel,
      label: rel,
      kind: "file",
      desc: "项目文件",
      source: "workspace",
    }));
  }

  function mentionCandidates(input) {
    const ctx = composerAgentContext(input);
    ensureHubPluginsList();
    const out = [];
    const seen = new Set();
    const push = (item) => {
      const k = `${item.kind}:${item.id.toLowerCase()}`;
      if (seen.has(k)) return;
      seen.add(k);
      out.push(item);
    };

    // 1. Real Agent plugins / MCP / extensions / skills first
    for (const item of ensureAgentMentions(ctx.agent, ctx.cwd, input, ctx.sid)) {
      push(item);
    }

    // 2. Enabled Astrism non-agent plugins (e.g. iris, magpie, aria2)
    for (const p of BUNDLED_PLUGINS || []) {
      const m = p?.manifest;
      if (!m || m.id.startsWith("agent-")) continue;
      if (hubPluginEnabledCache.ids && !hubPluginEnabledCache.ids.has(m.id)) continue;
      push({
        id: m.id,
        label: m.name || m.id,
        kind: "plugin",
        desc: m.description || "Hub 插件",
        source: "panel",
      });
    }

    // 3. Enabled Agents
    const enabledAgents = (state.agentsCatalog || []).filter((a) => a.enabled !== false);
    if (enabledAgents.length) {
      for (const a of enabledAgents) {
        const raw = String(a.agent_type || "").trim();
        const shortId = agentServiceKey(raw);
        if (!shortId) continue;
        push({
          id: shortId,
          label: agentDisplayName(raw, state.agentsCatalog),
          kind: "agent",
          desc: a.configured_model || "已启用代理",
          source: "agent",
        });
      }
    } else {
      for (const key of BUILTIN_AGENT_KEYS) {
        push({ id: key, label: agentDisplayName(key, state.agentsCatalog), kind: "agent", desc: "内置代理", source: "agent" });
      }
    }

    // 4. Cached project files
    for (const f of cachedProjectFileMentions(ctx.cwd)) {
      push(f);
    }

    return out;
  }

  function detectMentionToken(input) {
    const pos = typeof input.selectionStart === "number" ? input.selectionStart : input.value.length;
    const before = input.value.slice(0, pos);
    const m = /(^|\s)@([^\s@]*)$/.exec(before);
    if (!m) return null;
    const start = before.length - m[2].length - 1;
    return { start, end: pos, query: m[2] };
  }

  function renderMentionMenu() {
    if (!mentionItems.length || !mentionToken) return closeMentionMenu();
    const card = mentionInput?.closest(".harness-composer-card");
    if (card && mentionMenuEl.parentElement !== card) card.append(mentionMenuEl);
    const sig = JSON.stringify([mentionActive, mentionItems.map((it) => [it.kind, it.id, it.label, it.desc])]);
    if (sig !== mentionRenderedSig) {
      mentionRenderedSig = sig;
      let lastKind = "";
      const parts = [];
      mentionItems.forEach((item, i) => {
        const meta = MENTION_KIND_META[item.kind] || MENTION_KIND_META.plugin;
        if (item.kind !== lastKind) {
          lastKind = item.kind;
          parts.push(`<div class="mention-group-label">${escapeHtml(meta.group)}</div>`);
        }
        parts.push(
          `<button type="button" class="slash-item mention-item ${i === mentionActive ? "is-active" : ""}" role="option" aria-selected="${i === mentionActive}" data-mention-idx="${i}">
            <span class="slash-cmd">@${escapeHtml(item.id)}</span>
            <span class="slash-badge mention-badge--${escapeHtml(item.kind)}">${escapeHtml(meta.label)}</span>
            <span class="slash-desc">${escapeHtml(item.desc || item.source || item.label)}</span>
          </button>`,
        );
      });
      mentionMenuEl.innerHTML = parts.join("");
    }
    mentionMenuEl.classList.remove("is-hidden");
    mentionMenuEl.querySelector(".is-active")?.scrollIntoView({ block: "nearest" });
  }

  function maybeShowMentionMenu(input) {
    mentionInput = input;
    mentionDismissed = false;
    const token = detectMentionToken(input);
    if (!token) return closeMentionMenu();
    closeSlashMenu();
    mentionToken = token;
    const q = token.query.toLowerCase();
    mentionItems = mentionCandidates(input)
      .filter((it) => !q || it.id.toLowerCase().includes(q) || it.label.toLowerCase().includes(q) || it.desc.toLowerCase().includes(q))
      .sort((a, b) => {
        const ao = (MENTION_KIND_META[a.kind]?.order ?? 9) - (MENTION_KIND_META[b.kind]?.order ?? 9);
        if (ao !== 0) return ao;
        const ap = q ? (a.id.toLowerCase().startsWith(q) ? 0 : 1) - (b.id.toLowerCase().startsWith(q) ? 0 : 1) : 0;
        return ap;
      });
    if (mentionActive >= mentionItems.length) mentionActive = 0;
    renderMentionMenu();
  }

  function applyMention(input, item) {
    if (!input || !item) return;
    const token = mentionToken || detectMentionToken(input);
    if (!token) return closeMentionMenu();
    const insertion = `@${item.id} `;
    const before = input.value.slice(0, token.start);
    const after = input.value.slice(token.end);
    input.value = before + insertion + after;
    const caret = before.length + insertion.length;
    closeMentionMenu();
    input.focus();
    try {
      input.setSelectionRange(caret, caret);
    } catch {
      // Ignore if element cannot set selection.
    }
    if (input === promptInput) {
      setDraft(state.composerSid, input.value);
      controls.paint();
    } else {
      state.newChatDraft = input.value;
    }
  }

  function mentionKey(input, e) {
    if (mentionInput !== input || !mentionItems.length || e.shiftKey) return false;
    if (!["ArrowDown", "ArrowUp", "Enter", "Tab", "Escape"].includes(e.key)) return false;
    e.preventDefault();
    e.stopPropagation();
    if (e.key === "Escape") closeMentionMenu(true);
    else if (e.key === "Enter" || e.key === "Tab") applyMention(input, mentionItems[mentionActive]);
    else {
      mentionActive = (mentionActive + (e.key === "ArrowDown" ? 1 : -1) + mentionItems.length) % mentionItems.length;
      renderMentionMenu();
    }
    return true;
  }

  slashMenuEl.addEventListener("mousedown", (e) => e.preventDefault());
  slashMenuEl.addEventListener("click", (e) => {
    e.stopPropagation();
    const item = e.target.closest("[data-slash-idx]");
    if (item) executeSlash(slashInput, slashItems[Number(item.dataset.slashIdx)]);
  });
  mentionMenuEl.addEventListener("mousedown", (e) => e.preventDefault());
  mentionMenuEl.addEventListener("click", (e) => {
    e.stopPropagation();
    const item = e.target.closest("[data-mention-idx]");
    if (item) applyMention(mentionInput, mentionItems[Number(item.dataset.mentionIdx)]);
  });

  function dismissOutside(target) {
    if (!slashMenuEl.contains(target) && target !== slashInput) closeSlashMenu();
    if (!mentionMenuEl.contains(target) && target !== mentionInput) closeMentionMenu();
  }

  function refreshSuggestions() {
    agentSlashCache.clear();
    agentMentionCache.clear();
    if (slashInput && !slashInput.isConnected) closeSlashMenu();
    if (mentionInput && !mentionInput.isConnected) closeMentionMenu();
  }

  return { closeSlashMenu, closeMentionMenu, fillSlash, maybeShowSlashMenu, executeSlash, slashKey, maybeShowMentionMenu, mentionKey, dismissOutside, refreshSuggestions };
}
