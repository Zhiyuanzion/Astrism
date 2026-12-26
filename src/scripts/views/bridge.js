import { api } from "../api.js";
import { escapeHtml as esc } from "../store.js";

const tools = { hub_ui_render:"呈现交互界面", hub_list_agents:"查询可用 Agent", hub_delegate_agent:"委派任务", hub_handoff_agent:"移交任务" };
const time = ms => new Date(ms).toLocaleTimeString("zh-CN", {hour12:false});
const error = e => String(e?.message || e);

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
    <header><h2>MCP Bridge</h2><button class="btn btn-sm" data-refresh>刷新</button></header>
    <div role="status" class="br-message"></div>
    <div data-pane="status"></div>
  </div></div>`;
  const content = root.querySelector("[data-pane]");
  const message = root.querySelector(".br-message");
  let timer, version = 0, url, lastStatus;
  async function show() {
    clearTimeout(timer);
    const id = ++version;
    try {
      const data = await api.bridgeStatus();
      if (id !== version) return;
      url = data.url;
      const html = overview(data);
      if (lastStatus !== html) content.innerHTML = lastStatus = html;
      message.textContent = "";
    } catch (e) {
      if (id === version) message.textContent = error(e);
    } finally {
      if (id === version) timer = setTimeout(show, 3000);
    }
  }
  root.onclick = async e => {
    if (e.target.closest("[data-refresh]")) return show();
    if (e.target.closest("[data-copy]")) {
      try { await api.copyText(url); message.textContent = "已复制服务地址"; }
      catch (err) { message.textContent = error(err); }
    }
  };
  return {show, hide(){ clearTimeout(timer); version++; }};
}
