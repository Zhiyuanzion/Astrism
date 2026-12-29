import { escapeHtml, subscribeStore } from "../../scripts/store.js";

export function activate(ctx) {
  let models = [], usage = [], pending, online = false, catalogError = "", usageError = "";
  const root = ctx.root;
  root.innerHTML = `
    <div class="view-header">
      <div class="view-title-group"><span class="view-title">模型网关</span></div>
      <div>
        <button class="btn btn-sm" data-gateway-settings>API 设置</button>
        <button class="btn btn-sm btn-primary" data-gateway-refresh>刷新</button>
      </div>
    </div>
    <div class="view-content" style="overflow:auto;padding:16px">
      <div class="card">
        <h3>模型目录</h3>
        <p>直连 OpenAI 兼容 API。开启 Magpie 后也可选择其模型，未开启时不会访问它的服务。</p>
        <div data-gateway-models></div>
      </div>
      <div class="card" style="margin-top:12px">
        <h3>本机累计用量</h3>
        <p>仅统计 Astrism 发出并完成的网关请求。Token 为服务端实际返回值，不含外部 CLI 或服务商的账户总额度。</p>
        <div data-gateway-usage></div>
      </div>
    </div>`;
  root.querySelector("[data-gateway-settings]").onclick = ctx.settings.open;
  root.querySelector("[data-gateway-refresh]").onclick = ctx.refresh;
  const fmt = (v) => Number(v || 0).toLocaleString();
  function count(n, reports, requests) {
    if (!reports) return "—";
    return `${fmt(n)}${reports < requests ? `（${reports}/${requests} 有数据）` : ""}`;
  }
  function summary() {
    const n = usage.reduce((sum, row) => sum + (row.usage?.requests || 0), 0);
    return n ? `本机 ${fmt(n)} 次请求` : "暂无本机用量";
  }
  function render() {
    root.querySelector("[data-gateway-models]").innerHTML = catalogError
      ? `<p role="alert">${escapeHtml(catalogError)}</p>`
      : models.length ? models.map(m => `<div style="padding:6px 0"><strong>${escapeHtml(m.display_name || m.id)}</strong>
        <span style="opacity:.65"> · ${escapeHtml(m.id.startsWith("direct/") ? "直连" : "Magpie")}${m.context_length ? " · " + fmt(m.context_length) + " ctx" : ""}</span></div>`).join("")
        : "<p>请先配置 API 地址，或启用 Magpie。</p>";
    root.querySelector("[data-gateway-usage]").innerHTML = usageError
      ? `<p role="alert">${escapeHtml(usageError)}</p>`
      : usage.length ? usage.map(({ route, model, usage: u }) => `<div style="padding:8px 0;border-bottom:1px solid var(--border)">
        <strong>${escapeHtml(model)}</strong> <span style="opacity:.65">· ${escapeHtml(route)}</span>
        <div>${fmt(u.requests)} 次完成请求 · 输入 ${count(u.input,u.input_reports,u.requests)} · 输出 ${count(u.output,u.output_reports,u.requests)} · 缓存命中 ${count(u.cached,u.cache_reports,u.requests)}</div></div>`).join("")
        : "<p>暂无统计。服务商未返回 Token 时显示 “—”。</p>";
  }
  function loadModels() {
    if (!pending) pending = ctx.call("models").then(rows => {
      if (!Array.isArray(rows)) throw Error("模型目录无效");
      models = rows; online = rows.length > 0; catalogError = "";
      render(); ctx.changed();
      return rows;
    }).catch(e => { catalogError = String(e.message || e); online = false; models = []; render(); ctx.changed(); throw e; })
      .finally(() => { pending = null; });
    return pending;
  }
  async function refresh() {
    await Promise.allSettled([loadModels(), ctx.call("usage").then(rows => {
      usage = Array.isArray(rows) ? rows : [];
      usageError = "";
    }).catch(e => { usageError = String(e.message || e); })]);
    if (ctx.signal.aborted) return;
    render(); ctx.metric("模型用量", summary()); ctx.changed();
  }
  ctx.commands.register("settings", "配置模型网关", ctx.settings.open);
  ctx.commands.register("refresh", "刷新模型与用量", ctx.refresh);
  ctx.services.provide("modelGateway", {
    name: ctx.manifest.name, open: ctx.open, refresh: ctx.refresh, loadModels,
    get online() { return online; }, get models() { return models; }, summary,
  });
  // Magpie activation/settings can change the optional portion of the shared
  // directory without changing the native endpoint itself.
  let telemetry = ctx.services.get("agentTelemetry");
  ctx.onDispose(subscribeStore(topic => {
    if (topic !== "plugins") return;
    const next = ctx.services.get("agentTelemetry");
    if (next !== telemetry) {
      telemetry = next;
      void ctx.refresh();
    }
  }));
  render();
  return { refresh };
}
