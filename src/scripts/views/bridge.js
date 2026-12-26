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
  iris_edit_intent: "上报改文件意图与原因（Iris）",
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

function hooksView(data) {
  const builtinHtml = `<section style="margin-bottom:14px"><h3>内置生命周期 Hooks <small>自动随插件生效</small></h3>
    <div class="br-row"><div><b>Iris 实时跟随与上下文注入</b><code>TurnStart · ToolCall</code></div><span class="br-ok">已接入</span></div>
    <div class="br-row"><div><b>Lumen 状态同步与自动填充</b><code>SessionStart · ToolCall · TurnEnd · SessionEnd</code></div><span class="br-ok">已接入</span></div>
    <div class="br-row"><div><b>Mirage 按问检索记忆注入</b><code>TurnStart</code></div><span class="br-ok">已接入</span></div>
  </section>`;
  const rulesHtml = HOOK_EVENTS.map(([key, label]) => {
    const rule = data.rules?.[key] || {};
    return `<fieldset><label><input type="checkbox" name="${key}" ${rule.enabled ? "checked" : ""}> ${label} <code>${key}</code></label>
      <div class="br-line"><input class="input" name="${key}Program" value="${esc(rule.program || "")}" placeholder="可执行程序绝对路径（如 pwsh.exe / python.exe / node.exe）">
      <input class="input" name="${key}Args" value="${esc(JSON.stringify(rule.args || []))}" placeholder='参数数组，如 ["-File","D:\\\\hooks\\\\notify.ps1"]'></div></fieldset>`;
  }).join("");
  const recentHtml = (data.recent || []).length
    ? data.recent.map(r => `<div class="br-row"><small>${time(r.time)}</small><code>${esc(r.event)}</code><span class="${r.status === "成功" ? "br-ok" : "br-bad"}">${esc(r.status)}</span></div>`).join("")
    : '<p class="br-empty">暂无自定义 Hook 执行记录</p>';
  return `${builtinHtml}
  <section><h3>自定义本地 Hooks</h3>
    <p style="margin:0 0 10px;opacity:.78;font-size:12px">触发时通过环境变量 <code>ASTRISM_HOOK_EVENT</code> 传入 JSON（含 event / session_id / agent / cwd / tool / result），异步执行、单次超时 10s，不阻塞对话。</p>
    <form data-hook-form>${rulesHtml}<button class="btn btn-sm btn-primary" type="submit">保存自定义 Hooks</button></form>
  </section>
  <section style="margin-top:14px"><h3>最近执行</h3>${recentHtml}</section>`;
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
  let tab = "status", timer, version = 0, url, lastStatus, hooksLoaded = false;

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
        if (force || !hooksLoaded) {
          hooksPane.innerHTML = hooksView(data);
          hooksLoaded = true;
        }
        if (data.error) message.textContent = data.error;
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
    if (e.target.closest("[data-copy]")) {
      try { await api.copyText(url); message.textContent = "已复制服务地址"; }
      catch (err) { message.textContent = error(err); }
    }
  };
  root.onsubmit = async e => {
    const form = e.target.closest("[data-hook-form]");
    if (!form) return;
    e.preventDefault();
    const config = {};
    const submitBtn = form.querySelector('button[type="submit"]');
    try {
      for (const [key, label] of HOOK_EVENTS) {
        let args;
        try { args = JSON.parse(form.elements[key + "Args"].value.trim() || "[]"); } catch {}
        if (!Array.isArray(args) || args.some(a => typeof a !== "string")) {
          throw new Error(`${label} 参数需要 JSON 字符串数组`);
        }
        config[key] = {
          enabled: form.elements[key].checked,
          program: form.elements[key + "Program"].value.trim(),
          args,
        };
      }
      if (submitBtn) submitBtn.disabled = true;
      await api.agentHooks(config);
      message.textContent = "自定义 Hooks 已保存并生效";
      hooksLoaded = false;
      await show(true);
    } catch (err) {
      message.textContent = error(err);
    } finally {
      if (submitBtn) submitBtn.disabled = false;
    }
  };
  return {show: () => show(true), hide(){ clearTimeout(timer); version++; }};
}
