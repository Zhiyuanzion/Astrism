import { api } from "../api.js";
import { escapeHtml as esc, notifyStore, subscribeStore } from "../store.js";
import { getService, provideService } from "../plugins/services.js";

const fmt = n => Number(n || 0).toLocaleString();
const count = (n, reports, requests) => !reports ? "—" : fmt(n) + (reports < requests ? ` (${reports}/${requests})` : "");

export function initModelGateway(open) {
  let models = [], usage = [], settings = { providers: [], magpieEnabled: false };
  let pending, latest, revision = 0, error = "", usageError = "";
  const listeners = new Set();
  function changed() {
    for (const fn of listeners) fn();
    notifyStore("plugin:modelGateway");
  }
  function loadModels() {
    if (pending) return pending;
    const version = revision;
    latest = pending = api.modelGateway("catalog").then(report => {
      if (version !== revision) return latest;
      models = report.models; error = report.errors.join("\n"); changed();
      return models;
    }, e => {
      if (version !== revision) return latest;
      error = String(e.message || e); models = []; changed();
      throw e;
    }).finally(() => { if (version === revision) pending = null; });
    return pending;
  }
  async function refresh() {
    const version = revision;
    await Promise.allSettled([
      api.modelGateway("settings").then(next => { if (version === revision) { settings = next; changed(); } }),
      loadModels(),
      api.modelGateway("usage").then(rows => { usage = rows; usageError = ""; changed(); })
        .catch(e => { usageError = String(e.message || e); changed(); }),
    ]);
  }
  function invalidate() {
    revision++; pending = null; models = []; error = "";
    changed();
  }
  async function update(action, params) {
    settings = await api.modelGateway(action, params);
    invalidate();
    void refresh();
  }
  const service = {
    name: "模型网关", open, refresh, loadModels,
    get online() { return models.length > 0; },
    get models() { return models; },
    get settings() { return settings; },
    get usage() { return usage; },
    get error() { return error; },
    get usageError() { return usageError; },
    summary() {
      const n = usage.reduce((sum, row) => sum + (row.usage?.requests || 0), 0);
      return n ? `本机 ${fmt(n)} 次请求` : "暂无本机用量";
    },
    update, subscribe(fn) { listeners.add(fn); return () => listeners.delete(fn); },
  };
  provideService({ id: "core-gateway", phase: "active" }, "modelGateway", service);
  subscribeStore(topic => {
    if (topic !== "gateway-mode") return;
    invalidate();
    void refresh();
  });
  void refresh();
  return service;
}

// Core settings, not a plugin view. Provider forms are maintained separately
// from the refreshed catalog to keep unsaved credentials and edits intact.
export function mountModelGateway(root) {
  const gw = getService("modelGateway");
  root.innerHTML = `
    <div class="dsh-row dsh-row-block">
      <div class="dsh-row-meta"><div class="dsh-row-title">提供方</div></div>
      <div data-gw-native>
        <div data-gw-providers></div>
        <button type="button" class="btn btn-sm btn-primary" data-gw-add>+ 添加提供方</button>
      </div>
      <div data-gw-magpie class="dsh-row-desc"></div>
    </div>
    <div class="dsh-row dsh-row-block">
      <div class="dsh-row-meta"><div class="dsh-row-title">模型目录</div></div>
      <button class="btn btn-sm" data-gw-refresh>刷新目录与用量</button>
      <div data-gw-models></div>
    </div>
    <div class="dsh-row dsh-row-block">
      <div class="dsh-row-meta"><div class="dsh-row-title" title="仅统计 Astrism 已完成的网关请求，Token 为服务端报告值。">本机用量</div></div>
      <div data-gw-usage></div>
    </div>`;
  const providers = root.querySelector("[data-gw-providers]");
  let snapshot = "";
  let editing = false;
  function form(provider = {id: crypto.randomUUID(), name: "", url: "", models: "", hasToken: false}, fresh = true) {
    const card = document.createElement("div");
    card.className = "card";
    card.style.cssText = "margin:8px 0;padding:12px;display:grid;gap:8px";
    card.dataset.provider = provider.id;
    card.innerHTML = `
      <label class="dsh-row-desc">名称 <input class="input" data-name value="${esc(provider.name)}" placeholder="例如：本地模型"></label>
      <label class="dsh-row-desc">API Base URL <input class="input" data-url value="${esc(provider.url)}" placeholder="https://api.example.com/v1"></label>
      <label class="dsh-row-desc">API Key <input class="input" type="password" data-token autocomplete="off" placeholder="${provider.hasToken ? "已配置，留空保留" : "可选，本地服务可留空"}"></label>
      ${provider.hasToken ? '<label><input type="checkbox" data-clear> 清除已保存的 API Key</label>' : ""}
      <label class="dsh-row-desc">补充模型 ID <textarea class="input" rows="2" data-models placeholder="逗号或换行分隔">${esc(provider.models)}</textarea></label>
      <div style="display:flex;gap:8px;flex-wrap:wrap"><button type="button" class="btn btn-sm" data-test>测试连接</button>
      <button type="button" class="btn btn-sm btn-primary" data-save>保存提供方</button>
      <button type="button" class="btn btn-sm" data-remove>${fresh ? "取消" : "删除"}</button></div>
      <div class="dsh-row-desc" role="status" data-status></div>`;
    for (const field of card.querySelectorAll("input:not([type=checkbox]),textarea")) field.style.cssText = "display:block;width:100%;margin-top:4px";
    const q = sel => card.querySelector(sel);
    const value = () => {
      const p = { id: provider.id, name: q("[data-name]").value.trim(), url: q("[data-url]").value.trim(), models: q("[data-models]").value };
      if (q("[data-clear]")?.checked) p.token = "";
      else if (q("[data-token]").value) p.token = q("[data-token]").value;
      return p;
    };
    async function run(action) {
      const status = q("[data-status]");
      for (const button of card.querySelectorAll("button")) button.disabled = true;
      try {
        if (action === "test") {
          const rows = await api.modelGateway("test", value());
          status.textContent = `连接成功，返回 ${rows.length} 个模型。`;
        } else {
          editing = true;
          await gw.update(action, action === "remove" ? { id: provider.id } : value());
          q("[data-token]").value = "";
          snapshot = JSON.stringify(gw.settings.providers);
          const updated = gw.settings.providers.find(p => p.id === provider.id);
          if (updated) { const replacement = form(updated, false); card.replaceWith(replacement); replacement.querySelector("[data-status]").textContent = "已保存"; }
          else card.remove();
        }
      } catch (e) { status.textContent = String(e.message || e); }
      finally { editing = false; for (const button of card.querySelectorAll("button")) button.disabled = false; }
    }
    q("[data-test]").onclick = () => run("test");
    q("[data-save]").onclick = () => run("save");
    q("[data-remove]").onclick = () => fresh ? card.remove() : run("remove");
    providers.append(card);
    return card;
  }
  function renderProviders(force = false) {
    const next = JSON.stringify(gw.settings.providers);
    if (editing || (!force && snapshot === next)) return;
    snapshot = next;
    providers.replaceChildren();
    for (const p of gw.settings.providers) form(p, false);
  }
  function render() {
    renderProviders();
    root.querySelector("[data-gw-native]").hidden = gw.settings.magpieEnabled;
    root.querySelector("[data-gw-magpie]").textContent = gw.settings.magpieEnabled ? "Magpie · 接管中" : "";
    root.querySelector("[data-gw-models]").innerHTML = (gw.error ? `<p role="alert">${esc(gw.error)}</p>` : "") + (gw.models.length ? gw.models.map(m => `<div style="padding:6px 0"><strong>${esc(m.display_name || m.id)}</strong> <small>${esc(m.owned_by || "")}${m.context_length ? " · " + fmt(m.context_length) + " ctx" : ""}</small></div>`).join("")
      : "<p>暂无可用模型</p>");
    root.querySelector("[data-gw-usage]").innerHTML = gw.usageError
      ? `<p role="alert">${esc(gw.usageError)}</p>`
      : gw.usage.length ? gw.usage.map(({ route, model, usage: u }) => `<div style="padding:8px 0;border-bottom:1px solid var(--border)"><strong>${esc(model)}</strong> · ${esc(route)}<div>${fmt(u.requests)} 次 · 输入 ${count(u.input,u.input_reports,u.requests)} · 输出 ${count(u.output,u.output_reports,u.requests)} · 缓存 ${count(u.cached,u.cache_reports,u.requests)}</div></div>`).join("") : "<p>暂无用量。</p>";
  }
  root.querySelector("[data-gw-refresh]").onclick = () => gw.refresh();
  root.querySelector("[data-gw-add]").onclick = () => form();
  gw.subscribe(render);
  render();
  return { refresh: () => gw.refresh() };
}
