import { api } from "../api.js";
import { escapeHtml as esc } from "../store.js";

const tools = {
  galaxia_list_agents: "查询可用 Agent（Galaxia）",
  galaxia_disperse: "色散委派子任务（Dispersion）",
  galaxia_handoff: "专长移交（Galaxia）",
  lumen_get_state: "读取项目/会话状态（Lumen）",
  lumen_update_state: "更新项目/会话状态（Lumen）",
  mirage_search: "检索长期记忆（Mirage）",
  iris_render: "渲染可视化组件（Iris）",
  iris_edit_intent: "上报改文件意图与原因（Trail）",
};
const HOOK_EVENTS = [
  ["SessionStart", "创建会话"],
  ["TurnStart", "开始一轮"],
  ["ToolCall", "调用工具"],
  ["TurnEnd", "结束一轮"],
  ["SessionEnd", "关闭会话"],
];
const time = ms => new Date(ms).toLocaleTimeString("zh-CN", {hour12:false});
const error = e => String(e?.message || e);

function normalizeRuleList(raw) {
  if (Array.isArray(raw)) {
    return raw.map(r => ({
      enabled: Boolean(r?.enabled),
      program: String(r?.program || ""),
      args: Array.isArray(r?.args) ? r.args.map(String) : [],
      matcher: r?.matcher ? String(r.matcher) : "",
    }));
  }
  if (raw && typeof raw === "object") {
    return [{
      enabled: Boolean(raw.enabled),
      program: String(raw.program || ""),
      args: Array.isArray(raw.args) ? raw.args.map(String) : [],
      matcher: raw.matcher ? String(raw.matcher) : "",
    }];
  }
  return [];
}

function normalizeRulesMap(rawRules) {
  const out = {};
  for (const [key] of HOOK_EVENTS) {
    out[key] = normalizeRuleList(rawRules?.[key]);
  }
  return out;
}

function ruleRowHtml(key, label, rule, idx) {
  const matcherHint = key === "ToolCall"
    ? "正则 matcher（匹配工具名，如 ^Bash$|^edit_file，留空匹配全部）"
    : key === "TurnEnd"
      ? "正则 matcher（匹配结果/Agent，留空匹配全部）"
      : "正则 matcher（匹配 Agent，留空匹配全部）";
  const argsText = typeof rule.argsText === "string" ? rule.argsText : JSON.stringify(rule.args || []);
  return `<div class="br-rule-row" data-rule-row data-event="${key}" data-index="${idx}" style="margin:10px 0;padding:10px 12px;border:1px solid var(--line);border-radius:10px;background:var(--surface-subtle)">
    <div style="display:flex;align-items:center;justify-content:space-between;gap:10px;flex-wrap:wrap">
      <label style="font-weight:500"><input type="checkbox" data-field="enabled" ${rule.enabled ? "checked" : ""}> 启用规则 #${idx + 1}</label>
      <button class="btn btn-sm" type="button" data-remove-rule="${key}:${idx}" aria-label="移除 ${label} 规则 #${idx + 1}">移除</button>
    </div>
    <div class="br-line" style="margin-bottom:6px">
      <input class="input" data-field="matcher" value="${esc(rule.matcher || "")}" placeholder="${matcherHint}">
      <input class="input" data-field="program" value="${esc(rule.program || "")}" placeholder="可执行程序绝对路径（如 pwsh.exe / python.exe / node.exe）">
    </div>
    <div class="br-line" style="margin:0">
      <input class="input" data-field="args" value="${esc(argsText)}" placeholder='参数数组，如 ["-File","D:\\\\hooks\\\\notify.ps1"]'>
    </div>
  </div>`;
}

function hooksView(data, draftRules) {
  const builtinHtml = `<section style="margin-bottom:14px"><h3>内置生命周期 Hooks <small>自动随插件生效</small></h3>
    <div class="br-row"><div><b>Trail 实时跟随与 Iris 上下文注入</b><code>TurnStart · ToolCall</code></div><span class="br-ok">已接入</span></div>
    <div class="br-row"><div><b>Lumen 状态同步与自动填充</b><code>SessionStart · ToolCall · TurnEnd · SessionEnd</code></div><span class="br-ok">已接入</span></div>
    <div class="br-row"><div><b>Mirage 按问检索记忆注入</b><code>TurnStart</code></div><span class="br-ok">已接入</span></div>
  </section>`;

  const dirFiles = Array.isArray(data.dir_files) ? data.dir_files : [];
  const dirRulesMap = normalizeRulesMap(data.dir_rules);
  const dirRuleItems = HOOK_EVENTS.flatMap(([key, label]) =>
    (dirRulesMap[key] || []).map(r => `<div class="br-row">
      <div><b>${label}</b> <code>${key}</code>${r.matcher ? ` <small>matcher:</small> <code>${esc(r.matcher)}</code>` : ""}
      <code>${esc(r.program || "（未配置程序）")}</code></div>
      <span class="${r.enabled ? "br-ok" : ""}">${r.enabled ? "已启用" : "已禁用"}</span>
    </div>`)
  );
  const hotReloadHtml = `<section style="margin-bottom:14px">
    <h3>目录热重载 <small>${dirFiles.length ? `已加载 ${dirFiles.length} 个文件` : "暂无附加规则文件"}</small></h3>
    <div class="br-server" style="border-radius:12px;padding:14px 16px;gap:14px">
      <div>
        <small>热重载目录（自动监听 <code>*.json</code> 增删改并按文件名排序合并）</small>
        <code>${esc(data.hooks_dir || "agent-hooks.d/")}</code>
        ${dirFiles.length ? `<small>已加载：${dirFiles.map(f => `<code>${esc(f)}</code>`).join(" · ")}</small>` : '<small>将符合格式（单条对象或规则数组）的 .json 放入该目录即可自动生效。</small>'}
      </div>
      ${data.hooks_dir ? '<button class="btn btn-sm" type="button" data-copy-hooks-dir>复制目录路径</button>' : ""}
    </div>
    ${data.reload_error ? `<p class="br-bad" style="margin:8px 0 0">目录热重载警告：${esc(data.reload_error)}</p>` : ""}
    ${dirRuleItems.length ? `<details style="margin-top:8px"><summary>查看目录规则（只读，${dirRuleItems.length} 条）</summary>${dirRuleItems.join("")}</details>` : ""}
  </section>`;

  const rulesHtml = HOOK_EVENTS.map(([key, label]) => {
    const list = draftRules[key] || [];
    const rowsHtml = list.length
      ? list.map((rule, idx) => ruleRowHtml(key, label, rule, idx)).join("")
      : '<p style="margin:6px 0 4px;color:var(--ink-muted);font-size:12px">暂无规则，点击右侧「+ 添加规则」新增。</p>';
    return `<fieldset data-event-group="${key}">
      <div style="display:flex;align-items:center;justify-content:space-between;gap:10px;flex-wrap:wrap">
        <label>${label} <code>${key}</code> <small>${list.length} 条</small></label>
        <button class="btn btn-sm" type="button" data-add-rule="${key}">+ 添加规则</button>
      </div>
      ${rowsHtml}
    </fieldset>`;
  }).join("");

  const recentList = Array.isArray(data.recent) ? data.recent : [];
  const droppedHtml = data.dropped ? `<p class="br-bad" style="margin:0 0 8px">异步队列已满，跳过 ${esc(data.dropped)} 次通知。</p>` : "";
  const recentHtml = recentList.length
    ? recentList.map(r => {
      const ok = r.status === "成功";
      const blocked = Boolean(r.blocked || r.status === "已阻止");
      const meta = [
        r.target ? `目标 ${esc(r.target)}` : "",
        r.matcher ? `matcher ${esc(r.matcher)}` : "",
        r.source ? `来源 ${esc(r.source)}` : "",
      ].filter(Boolean).join(" · ");
      const reasonLine = r.reason
        ? `<div style="font-size:12px;color:${blocked ? "var(--danger)" : "var(--ink-muted)"};margin-top:3px">原因：${esc(r.reason)}</div>`
        : "";
      return `<div class="br-row">
        <small>${time(r.time)}</small>
        <div>
          <code>${esc(r.event)}</code>
          ${meta ? `<small>${meta}</small>` : ""}
          ${reasonLine}
        </div>
        <span class="${ok ? "br-ok" : "br-bad"}">${esc(r.status)}</span>
      </div>`;
    }).join("")
    : '<p class="br-empty">暂无自定义 Hook 执行记录</p>';

  return `${builtinHtml}
  ${hotReloadHtml}
  <section><h3>自定义本地 Hooks <small>agent-hooks.json</small></h3>
    <p style="margin:0 0 10px;color:var(--ink-muted);font-size:12px">触发时通过环境变量 <code>ASTRISM_HOOK_EVENT</code> 传入 JSON（仅含 event / session_id / agent / cwd / tool / result，绝不传递 prompt 或工具参数）。stdout 返回 <code>{"block": true, "reason": "..."}</code> 可在 <code>ToolCall</code> / <code>TurnStart</code> 阻止后续执行。单次超时 10s。</p>
    <form data-hook-form>${rulesHtml}<div style="margin-top:14px"><button class="btn btn-sm btn-primary" type="submit">保存自定义 Hooks</button></div></form>
  </section>
  <section style="margin-top:14px"><h3>最近执行</h3>${droppedHtml}${recentHtml}</section>`;
}

function overview(s) {
  const min = Math.max(0, Math.floor((Date.now() - s.started_ms) / 60000));
  const state = s.preview ? "浏览器预览" : s.running ? "运行中" : "未运行";
  const meta = s.running ? `启动于 ${time(s.started_ms)} · 已运行 ${Math.floor(min/60)} 小时 ${min%60} 分钟`
    : s.preview ? "请在桌面端查看本机数据" : "本机监听器不可用，请检查启动日志";
  return `<div class="br-server">
    <div><div class="br-name"><i class="br-light ${s.running?"on":""}"></i>${state}</div>
    <code>${esc(s.url || "本地回环服务")}</code><small>${meta}</small></div>
    <div><small>服务</small><b>${esc(s.server_name || "astrism")} ${esc(s.server_version || "")}</b>
    <small>协议版本</small><code>${esc(s.protocol_version || "—")}</code></div>
    ${s.running?'<button class="btn btn-sm" data-copy>复制地址</button>':""}
  </div>
  <div class="br-metrics">${[["已验证请求",s.requests],["工具调用",s.calls],["进行中",s.active],["调用失败",s.failed],["拒绝访问",s.rejected]].map(([label,n])=>`<div><small>${label}</small><strong>${n??"—"}</strong></div>`).join("")}</div>
  <div class="br-columns"><section><h3>内置工具 <small>${s.tools.length}</small></h3>
    ${s.tools.map(name=>`<div class="br-row"><div><b>${esc(tools[name]||name)}</b><code>${esc(name)}</code></div></div>`).join("")}
  </section>
  <section><h3>最近调用 <small>最多 32 条</small></h3>
    ${s.recent.length?s.recent.map(r=>`<div class="br-row"><small>${time(r.time)}</small><code>${esc(r.name)}</code><span class="${r.ok?"br-ok":"br-bad"}">${r.ok?"成功":"失败"}</span><small>${r.ms} ms</small></div>`).join(""):'<p class="br-empty">暂无工具调用</p>'}
  </section></div>
  <p>仅监听本机。统计自启动起累计，每 3 秒刷新，记录不包含令牌、请求参数或返回内容。</p>`;
}

export function initBridge(root) {
  root.innerHTML=`<div class="br-scroll"><div class="br-wrap">
    <header>
      <div style="display:flex;align-items:center;gap:8px">
        <h2>MCP Bridge & Hooks</h2>
        <button class="btn btn-sm btn-primary" data-tab="status">MCP 状态</button>
        <button class="btn btn-sm" data-tab="hooks">自定义 Hooks</button>
      </div>
      <button class="btn btn-sm" data-refresh>刷新</button>
    </header>
    <div role="status" class="br-message"></div>
    <div data-pane="status"></div>
    <div data-pane="hooks" hidden></div>
  </div></div>`;
  const statusPane = root.querySelector('[data-pane="status"]');
  const hooksPane = root.querySelector('[data-pane="hooks"]');
  const message = root.querySelector(".br-message");
  let tab = "status", timer, version = 0, url, lastStatus, hooksLoaded = false, hooksData = null, draftRules = null;

  function syncDraftFromForm() {
    const form = hooksPane.querySelector("[data-hook-form]");
    if (!form || !draftRules) return;
    for (const [key] of HOOK_EVENTS) {
      const group = form.querySelector(`[data-event-group="${key}"]`);
      if (!group) continue;
      draftRules[key] = Array.from(group.querySelectorAll("[data-rule-row]")).map(row => ({
        enabled: row.querySelector('[data-field="enabled"]').checked,
        matcher: row.querySelector('[data-field="matcher"]').value,
        program: row.querySelector('[data-field="program"]').value,
        argsText: row.querySelector('[data-field="args"]').value,
      }));
    }
  }

  function renderHooks() {
    if (!hooksData) return;
    if (!draftRules) draftRules = normalizeRulesMap(hooksData.rules);
    hooksPane.innerHTML = hooksView(hooksData, draftRules);
    hooksLoaded = true;
  }

  function setTab(next) {
    tab = next;
    statusPane.hidden = tab !== "status";
    hooksPane.hidden = tab !== "hooks";
    for (const btn of root.querySelectorAll("[data-tab]")) {
      btn.classList.toggle("btn-primary", btn.dataset.tab === tab);
    }
    message.textContent = "";
    void show(true);
  }

  async function show(force = false) {
    clearTimeout(timer);
    const id = ++version;
    try {
      if (tab === "hooks") {
        const data = await api.agentHooks();
        if (id !== version) return;
        hooksData = data;
        if (force || !hooksLoaded) {
          draftRules = normalizeRulesMap(data.rules);
          renderHooks();
        }
        if (data.error) message.textContent = data.error;
        else if (data.reload_error) message.textContent = `目录热重载警告：${data.reload_error}`;
        return;
      }
      const data = await api.bridgeStatus();
      if (id !== version) return;
      url = data.url;
      const html = overview(data);
      if (lastStatus !== html) statusPane.innerHTML = lastStatus = html;
      message.textContent = "";
    } catch (e) {
      if (id === version) message.textContent = error(e);
    } finally {
      if (id === version && tab === "status") timer = setTimeout(() => show(false), 3000);
    }
  }
  root.onclick = async e => {
    const tabBtn = e.target.closest("[data-tab]");
    if (tabBtn) return setTab(tabBtn.dataset.tab);
    if (e.target.closest("[data-refresh]")) return show(true);
    const addBtn = e.target.closest("[data-add-rule]");
    if (addBtn) {
      syncDraftFromForm();
      const key = addBtn.dataset.addRule;
      if (!draftRules) draftRules = normalizeRulesMap(hooksData?.rules);
      draftRules[key] = [...(draftRules[key] || []), { enabled: true, matcher: "", program: "", argsText: "[]" }];
      renderHooks();
      return;
    }
    const rmBtn = e.target.closest("[data-remove-rule]");
    if (rmBtn) {
      syncDraftFromForm();
      const [key, idxStr] = rmBtn.dataset.removeRule.split(":");
      const idx = Number(idxStr);
      if (draftRules?.[key] && Number.isInteger(idx)) {
        draftRules[key].splice(idx, 1);
        renderHooks();
      }
      return;
    }
    if (e.target.closest("[data-copy-hooks-dir]")) {
      try {
        await api.copyText(hooksData?.hooks_dir || "");
        message.textContent = "已复制热重载目录路径";
      } catch (err) {
        message.textContent = error(err);
      }
      return;
    }
    if (e.target.closest("[data-copy]")) {
      try { await api.copyText(url); message.textContent = "已复制服务地址"; }
      catch (err) { message.textContent = error(err); }
    }
  };
  root.onsubmit = async e => {
    const form = e.target.closest("[data-hook-form]");
    if (!form) return;
    e.preventDefault();
    syncDraftFromForm();
    const config = {};
    const submitBtn = form.querySelector('button[type="submit"]');
    try {
      for (const [key, label] of HOOK_EVENTS) {
        const list = draftRules?.[key] || [];
        config[key] = list.map((rule, idx) => {
          let args;
          const rawArgs = String(rule.argsText ?? JSON.stringify(rule.args || [])).trim() || "[]";
          try { args = JSON.parse(rawArgs); } catch {}
          if (!Array.isArray(args) || args.some(a => typeof a !== "string")) {
            throw new Error(`${label} 规则 #${idx + 1} 参数需要 JSON 字符串数组`);
          }
          const matcher = String(rule.matcher || "").trim();
          const entry = {
            enabled: Boolean(rule.enabled),
            program: String(rule.program || "").trim(),
            args,
          };
          if (matcher) entry.matcher = matcher;
          return entry;
        });
      }
      if (submitBtn) submitBtn.disabled = true;
      await api.agentHooks(config);
      message.textContent = "自定义 Hooks 已保存并生效";
      hooksLoaded = false;
      draftRules = null;
      await show(true);
    } catch (err) {
      message.textContent = error(err);
    } finally {
      if (submitBtn) submitBtn.disabled = false;
    }
  };
  return {show: () => show(true), hide(){ clearTimeout(timer); version++; }};
}
