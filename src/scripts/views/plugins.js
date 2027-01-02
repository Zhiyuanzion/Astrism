import { openLspSetup } from "./project-lsp.js";
import { openAcpMarket, loginAgent } from "./acp-market.js";
import { api, isTauriEnv } from "../api.js";
import { escapeHtml as esc, store, notifyStore, subscribeStore } from "../store.js";
import { getService } from "../plugins/services.js";
import { mountPopoverSelect } from "../popover-select.js";
import {
  API_VERSION,
  glyph,
  permissions,
  parsePackage,
  targets,
} from "../plugins/packages.js";

const canBrowseAcp = isTauriEnv() && /^Win/i.test(navigator.platform);
const msg = (e) => String(e?.message || e);
const time = (stamp) => (stamp ? new Date(stamp).toLocaleTimeString("zh-CN", { hour12: false }) : "尚未刷新");
const badge = (m) => {
  if (typeof m.logo === "string" && m.logo) {
    return `<span class="plugin-logo is-image" data-icon="${esc(m.icon || "blocks")}" data-accent="${esc(m.accent || "blue")}"><img src="${esc(m.logo)}" alt="${esc(m.name || "")}" /></span>`;
  }
  return `<span class="plugin-logo" data-accent="${esc(m.accent || "blue")}">${glyph(m.icon, 24)}</span>`;
};
const phase = (item) =>
  item.busy
    ? "应用中"
    : !item.installed ? "未安装" : { disabled: "已停用", starting: "启动中", active: "已启用", failed: "加载失败" }[item.phase];
const categoryOf = ({ manifest: m }) =>
  m.category === "本地代理" || m.category?.startsWith("Agent") ? "Agent" : m.category || "其他";
const sourceOf = (item) =>
  item.builtIn ? "内置" : item.def.agent?.adapter?.registry ? "ACP Registry" : item.def.agent ? "本地 Agent" : item.downloadable ? "插件市场" : item.def.local ? "本地导入" : item.connection?.adapter?.registry ? "ACP Registry" : item.downloadable ? "Astrism 适配器" : "内置";
const versionOf = item => item.packageVersion || item.def.agent?.adapter?.registry?.version || item.manifest.version;

function marketCard(item) {
  const m = item.manifest;
  const status = item.incompatible ? "不兼容" : phase(item);
  const details = `data-market-detail="${esc(item.id)}"`;
  return `<article class="plugin-market-card" data-plugin-id="${esc(item.id)}">
    ${item.def.catalog?.discovery?.card || ""}
    <button type="button" class="plugin-market-title" ${details}>
      ${badge(m)}
      <span><strong>${esc(m.name)}</strong><small>v${esc(versionOf(item))}</small></span>
    </button>
    <p title="${esc(m.description)}">${esc(m.description)}</p>
    <div class="plugin-market-foot">
      <small class="plugin-market-status" data-level="${esc(item.phase)}">${esc(status)}</small>
      ${!item.installed && item.downloadable && !item.incompatible
        ? `<button type="button" class="btn btn-sm btn-primary" data-market-install="${esc(item.id)}" ${item.busy ? "disabled" : ""} title="下载此插件包">${item.busy ? "下载中" : "下载"}</button>`
        : item.updateAvailable
          ? `<button type="button" class="btn btn-sm btn-primary" data-market-update="${esc(item.id)}" ${item.busy ? "disabled" : ""}>更新 v${esc(item.marketVersion)}</button>`
          : item.enabled || item.incompatible
          ? `<button type="button" class="btn btn-sm" ${details}>管理</button>`
          : `<button type="button" class="btn btn-sm btn-primary" data-market-enable="${esc(item.id)}" ${item.busy ? "disabled" : ""}>启用</button>`}
    </div>
  </article>`;
}

const tags = (values) => values.map((s) => `<span>${esc(s)}</span>`).join("");
const sample = {
  id: "work-notes",
  apiVersion: API_VERSION,
  name: "工作便签",
  version: "1.0.0",
  author: "本地",
  description: "记录项目线索，快速打开 Galaxia 群聊和新对话。",
  icon: "note",
  notes: true,
  actions: [
    { type: "open", target: "galaxia", label: "查看 Galaxia 群聊" },
    { type: "open", target: "newChat", label: "新建对话" },
    { type: "copy", label: "复制复核模板", text: "请逐项核对结论、证据和未完成的部分。" },
  ],
};

function gatewayModelOptions(currentValue = "", field = {}) {
  const gw = getService("modelGateway");
  const models = Array.isArray(gw?.models) ? gw.models : [];
  const brainModel = String(store.stella?.brain_model || "").trim();
  const opts = [
    {
      value: "",
      label: field.pickerEmptyLabel || "跟随 Stella 模型",
      sub: field.pickerEmptyLabel ? "" : brainModel || "默认",
    },
  ];
  for (const m of models) {
    const id = String(m?.id || "").trim();
    if (!id || opts.some((o) => o.value === id)) continue;
    opts.push({
      value: id,
      label: String(m.display_name || id),
      sub: String(m.owned_by || gw?.name || ""),
    });
  }
  const cur = String(currentValue || "").trim();
  if (cur && !opts.some((o) => o.value === cur)) {
    opts.splice(1, 0, { value: cur, label: cur, sub: "当前已保存" });
  }
  return opts;
}

const hasSettings = (item) => Boolean(item?.manifest.fields?.length || item?.manifest.settingsPanel);

function settingsHtml(item) {
  if (item.manifest.settingsPanel) return item.phase === "active"
    ? '<div data-custom-settings></div>'
    : '<p class="plugin-message">启用插件后可配置</p>';
  const fields = item.manifest.fields || [];
  if (!fields.length) return '<p class="plugin-message">无设置项</p>';
  return `<form class="plugin-form" data-plugin-settings="${esc(item.id)}" autocomplete="off">
    ${fields
      .map((f) => {
        const secret = f.type === "password",
          configured = secret && item.settings[f.presence];
        const value = secret ? "" : (item.settings[f.key] ?? f.default ?? "");
        const hintTitle = f.hint ? ` title="${esc(f.hint)}"` : "";
        if (f.type === "checkbox") {
          const checked = value === true || String(value).trim().toLowerCase() === "true";
          return `<label class="plugin-bool-field" for="plugin-setting-${esc(f.key)}"${hintTitle}>
            <span class="plugin-bool-text">
              <strong>${esc(f.label)}</strong>
            </span>
            <input id="plugin-setting-${esc(f.key)}" type="checkbox" name="${esc(f.key)}" ${checked ? "checked" : ""} />
          </label>`;
        }
        if (f.type === "select" && Array.isArray(f.options)) {
          return `<div class="plugin-field">
            <label for="plugin-setting-${esc(f.key)}"${hintTitle}>${esc(f.label)}</label>
            <input id="plugin-setting-${esc(f.key)}" type="hidden" name="${esc(f.key)}" value="${esc(String(value))}" />
            <div class="plugin-select-picker-host" data-select-picker-for="${esc(f.key)}"></div>
          </div>`;
        }
        if (f.picker === "agent-model") {
          return `<div class="plugin-field">
            <label for="plugin-setting-${esc(f.key)}"${hintTitle}>${esc(f.label)}</label>
            <input id="plugin-setting-${esc(f.key)}" class="input" name="${esc(f.key)}" value="${esc(String(value))}" placeholder="CLI 默认模型" />
            <div class="plugin-model-picker-host" data-agent-model-picker-for="${esc(f.key)}"></div>
          </div>`;
        }
        if (f.picker === "gateway-model") {
          return `<div class="plugin-field">
            <label for="plugin-setting-${esc(f.key)}"${hintTitle}>${esc(f.label)}</label>
            <input id="plugin-setting-${esc(f.key)}" type="hidden" name="${esc(f.key)}" value="${esc(String(value))}" />
            <div class="plugin-model-picker-host" data-model-picker-for="${esc(f.key)}"></div>
          </div>`;
        }
        return `<div class="plugin-field">
        <label for="plugin-setting-${esc(f.key)}">${esc(f.label)}${secret ? `<small>${configured ? "已配置" : "未配置"}</small>` : ""}</label>
        <input id="plugin-setting-${esc(f.key)}" class="input" type="${esc(f.type)}" name="${esc(f.key)}" value="${esc(String(value))}"
          placeholder="${esc(configured ? "留空保留已保存的值" : f.placeholder || "")}"
          ${f.type === "url" ? "required" : ""} ${secret ? 'autocomplete="new-password"' : ""}
          ${f.type === "number" ? `required min="${f.min}" max="${f.max}" step="1"` : ""} />
        ${configured ? `<label class="plugin-clear"><input type="checkbox" data-clear="${esc(f.key)}"> 清除已保存的密钥</label>` : ""}
      </div>`;
      })
      .join("")}
    ${fields.some((f) => f.type === "password") ? `<p class="plugin-hint">${isTauriEnv() ? "更换服务地址时请重新输入密钥（本机保存）。" : "浏览器预览不保存密钥。"} </p>` : ""}
    <div class="plugin-actions"><button type="submit" class="btn btn-sm btn-primary">保存设置</button>
    ${item.manifest.commands?.includes("test") ? `<button type="button" class="btn btn-sm" data-action="test" ${item.phase === "active" ? "" : "disabled"}>测试连接</button>` : ""}
    <button type="button" class="btn btn-sm" data-action="defaults">填入默认值</button></div>
  </form>`;
}

function mountPluginSettingsControls(rootEl, item, host, feedback = () => {}) {
  const cleanups = [];
    const customSettings = rootEl.querySelector("[data-custom-settings]");
    if (customSettings) {
    const ret = item.instance?.control?.mountSettings?.(customSettings);
    if (typeof ret === "function") cleanups.push(ret);
  }
    const lsp = rootEl.querySelector("#plugin-setting-lsp_servers");
    if (item.id === "agent-native" && lsp && !lsp.dataset.lspSetupBound) {
    lsp.dataset.lspSetupBound = "1";
      const setup = document.createElement("button");
      setup.type = "button";
      setup.className = "btn btn-sm";
      setup.textContent = "一键配置 LSP…";
      setup.onclick = async () => {
        if (lsp.value !== (item.settings.lsp_servers || "")) return feedback("请先保存已编辑的 LSP 配置。", true);
        try {
          const cwd = await api.pickFolder(null);
          if (cwd) await openLspSetup(cwd, host, value => { lsp.value = value; });
        } catch (error) { feedback(msg(error), true); }
      };
      lsp.after(setup);
    }
    const selectHosts = rootEl.querySelectorAll("[data-select-picker-for]");
    if (selectHosts.length) {
      const fieldsByKey = new Map((item.manifest.fields || []).map((f) => [f.key, f]));
      for (const hostEl of selectHosts) {
        const fieldKey = hostEl.dataset.selectPickerFor;
        const fieldDef = fieldsByKey.get(fieldKey);
        const hiddenInput = rootEl.querySelector(`#plugin-setting-${fieldKey}`);
        if (!hiddenInput || !Array.isArray(fieldDef?.options)) continue;
        const opts = fieldDef.options.map((opt) =>
          typeof opt === "object"
            ? { value: String(opt.value), label: String(opt.label ?? opt.value), sub: opt.sub ? String(opt.sub) : "" }
            : { value: String(opt), label: String(opt) },
        );
        if (fieldKey === "acp_adapter_path") {
          if (item.connection) opts[0].label = "官方 ACP 连接（Herdr 保活）";
          const mountServers = () => {
            if (!hostEl.isConnected) return;
            const paths = hiddenInput.value ? [hiddenInput.value] : [];
            hostEl._popoverCtrl?.close();
            hostEl._popoverCtrl = mountPopoverSelect(hostEl, {
              value: hiddenInput.value,
              options: [...opts, ...paths.map(path => ({ value: path, label: path.split(/[\\/]/).pop(), sub: path }))],
              searchable: paths.length > 5,
              onChange: value => { hiddenInput.value = value; },
            });
          };
          if (canBrowseAcp) {
            const browse = document.createElement("button");
            browse.type = "button";
            browse.className = "btn btn-sm";
            browse.textContent = "浏览本机 ACP 服务";
            browse.onclick = async () => {
              try {
                const path = await api.pickAgentAdapter();
                if (path && hostEl.isConnected) {
                  hiddenInput.value = path;
                  mountServers();
                }
              } catch (e) { feedback(msg(e)); }
            };
            hostEl.after(browse);
          }
          mountServers();
          continue;
        }
        hostEl._popoverCtrl = mountPopoverSelect(hostEl, {
          value: hiddenInput.value,
          options: opts,
          placeholder: fieldDef.placeholder || "请选择",
          searchable: opts.length > 6,
          dropDirection: "down",
          onChange: (val) => {
            hiddenInput.value = val;
          },
        });
      }
    }
    const agentModelHosts = rootEl.querySelectorAll("[data-agent-model-picker-for]");
    const providerInput = rootEl.querySelector("#plugin-setting-synthesis_provider");
    if (agentModelHosts.length && providerInput) {
      const refreshAgentModels = async () => {
        const agent = providerInput.value.trim();
        if (!agent || agent === "magpie") return;
        const catalog = await import("./herdr-models.js");
        await catalog.loadAgentCatalog(agent).catch(() => {});
        if (!providerInput.isConnected || providerInput.value.trim() !== agent) return;
        for (const hostEl of agentModelHosts) {
          const field = rootEl.querySelector(`#plugin-setting-${hostEl.dataset.agentModelPickerFor}`);
          if (!field) continue;
          const options = catalog.catalogModelOptions(agent);
          hostEl._popoverCtrl?.close();
          hostEl._popoverCtrl = mountPopoverSelect(hostEl, {
            value: field.value, options: [{ value: "", label: "CLI 默认模型" }, ...options],
            placeholder: "选择已发现模型", searchable: true,
            onChange: value => { field.value = value; }
          });
        }
      };
      providerInput.addEventListener("change", () => { void refreshAgentModels(); });
      void refreshAgentModels();
    }
    const modelHosts = rootEl.querySelectorAll("[data-model-picker-for]");
    if (modelHosts.length) {
      const mountAll = () => {
        for (const hostEl of rootEl.querySelectorAll("[data-model-picker-for]")) {
          const fieldKey = hostEl.dataset.modelPickerFor;
          const hiddenInput = rootEl.querySelector(`#plugin-setting-${fieldKey}`);
          if (!hiddenInput) continue;
          const field = (item.manifest.fields || []).find(f => f.key === fieldKey) || {};
          mountPopoverSelect(hostEl, {
            value: hiddenInput.value,
            options: gatewayModelOptions(hiddenInput.value, field),
            placeholder: field.pickerEmptyLabel || "跟随 Stella 模型",
            searchable: true,
            dropDirection: "down",
            onChange: (val) => {
              hiddenInput.value = val;
            },
          });
        }
      };
      mountAll();
      const gw = getService("modelGateway");
      const onModelsChanged = () => {
        if (rootEl.isConnected) mountAll();
      };
      const unsubGw = gw?.subscribe?.(onModelsChanged);
      if (unsubGw) cleanups.push(unsubGw);
      cleanups.push(subscribeStore((topic) => {
        if (topic === "plugin:modelGateway") onModelsChanged();
      }));
      if (gw && (!gw.models || !gw.models.length) && typeof gw.loadModels === "function") {
        void gw.loadModels().catch(() => {});
      }
    }

  return () => {
    for (const fn of cleanups.splice(0)) {
      try { fn?.(); } catch {}
    }
  };
}

function emitFormFeedback(rootEl, text, error = false) {
  let note = rootEl.querySelector("[data-feedback]");
  if (!note) {
    note = document.createElement("div");
    note.dataset.feedback = "";
    note.setAttribute("role", "status");
    rootEl.appendChild(note);
  }
  note.textContent = text || "";
  note.dataset.error = String(Boolean(error));
}

export function pluginSettingsItems(host) {
  if (!host) return [];
  return host.list().filter((item) => item.installed && !item.def?.offer && hasSettings(item));
}

function readPluginFields(form, item) {
  if (!form.reportValidity()) return null;
  const patch = {};
  for (const f of item.manifest.fields || []) {
    const input = form.elements.namedItem(f.key);
    if (!input) continue;
    if (f.type === "password") {
      if (form.querySelector(`[data-clear="${f.key}"]`)?.checked) patch[f.key] = "";
      else if (input.value) patch[f.key] = input.value;
    } else if (f.type === "checkbox") {
      patch[f.key] = Boolean(input.checked);
    } else patch[f.key] = f.type === "number" ? Number(input.value) : String(input.value).trim();
  }
  return patch;
}

function applyPluginDefaults(form, item) {
  for (const f of item.manifest.fields || []) {
    const input = form.elements.namedItem(f.key);
    if (!input) continue;
    if (f.type === "checkbox") {
      input.checked = f.default === true || String(f.default ?? "").toLowerCase() === "true";
    } else {
      input.value = f.default ?? "";
    }
    input.disabled = false;
  }
  for (const check of form.querySelectorAll("[data-clear]")) check.checked = false;
}

export function mountPluginSettings(rootEl, item, host, { onSaved } = {}) {
  rootEl.innerHTML = `<div class="plugin-settings-embedded" data-plugin-id="${esc(item.id)}">
    ${settingsHtml(item)}
    <div data-feedback role="status"></div>
  </div>`;
  const wrapper = rootEl.firstElementChild;
  const feedback = (text, error = false) => emitFormFeedback(rootEl, text, error);
  let disposeControls = mountPluginSettingsControls(rootEl, item, host, feedback);

  const doSave = async (form, test = false) => {
    const values = readPluginFields(form, item);
    if (!values || item.busy || form.dataset.pending) return;
    form.dataset.pending = "1";
    for (const b of form.elements) b.disabled = true;
    feedback(test ? "正在测试连接…" : "正在保存…");
    try {
      if (test) await host.test(item.id, values);
      else await host.configure(item.id, { settings: values });
      feedback(test ? "连接成功，未修改已保存的设置" : "设置已保存");
      if (!test) onSaved?.();
    } catch (e) {
      if (form.isConnected) feedback(msg(e), true);
    } finally {
      delete form.dataset.pending;
      for (const b of form.elements) b.disabled = false;
      for (const check of form.querySelectorAll("[data-clear]")) {
        if (check.checked) form.elements.namedItem(check.dataset.clear).disabled = true;
      }
      const testBtn = form.querySelector("[data-action=test]");
      if (testBtn) testBtn.disabled = item.phase !== "active";
    }
  };

  wrapper.onsubmit = (e) => {
    if (!e.target.matches("[data-plugin-settings]")) return;
    e.preventDefault();
    void doSave(e.target, false);
  };
  wrapper.onchange = (e) => {
    const key = e.target.dataset?.clear;
    if (!key) return;
    const field = wrapper.querySelector("#plugin-setting-" + key);
    if (field) {
      field.value = "";
      field.disabled = e.target.checked;
    }
  };
  wrapper.onclick = async (e) => {
    const b = e.target.closest("button");
    if (!b || b.disabled || !wrapper.contains(b)) return;
    if (b.dataset.action === "test" && b.form) await doSave(b.form, true);
    else if (b.dataset.action === "defaults" && b.form) {
      applyPluginDefaults(b.form, item);
      disposeControls();
      disposeControls = mountPluginSettingsControls(rootEl, item, host, feedback);
      feedback("已填入默认值，点击保存后生效。");
    }
  };

  return () => {
    disposeControls();
    wrapper.onsubmit = null;
    wrapper.onchange = null;
    wrapper.onclick = null;
    rootEl.innerHTML = "";
  };
}

// Install commands are package metadata, not host-owned Agent-specific logic.
// Render as copy-only text, including marketplace offers and inactive plugins.
export function cliInstallHtml(install) {
  if (!install || typeof install !== "object") return "";
  const commands = Array.isArray(install.commands)
    ? install.commands.filter(c => typeof c?.label === "string" && typeof c?.command === "string" && c.command.trim())
    : [];
  const docs = typeof install.documentation === "string" ? install.documentation : "";
  if (!commands.length && !docs) return "";
  const rows = commands.map(c => `<div class="plugin-cli-command">
    <small>${esc(c.label)}</small>
    <pre>${esc(c.command)}</pre>
    <button type="button" class="btn btn-sm" data-cli-copy="${esc(c.command)}">复制命令</button>
  </div>`).join("");
  return `<details class="agent-adapter-details plugin-cli-install"><summary>CLI 安装</summary>
    ${rows}
    ${docs ? `<div class="plugin-actions"><button type="button" class="btn btn-sm" data-cli-copy="${esc(docs)}" title="${esc(docs)}">复制官方文档链接</button></div>` : ""}
  </details>`;
}

function overview(item) {
  const m = item.manifest;
  const connectionOff = item.connection && store.config.agent_disabled?.includes(item.connection.id);
  return `<div class="plugin-health">
    <div><span class="plugin-kicker">运行状态</span><strong class="plugin-connection" data-health></strong></div>
    <div><span class="plugin-kicker">最近刷新</span><strong data-last></strong></div>
    <div><span class="plugin-kicker">来源</span><strong>${esc(sourceOf(item))}${item.packageVersion ? " · " + esc(item.packageVersion) : ""}</strong></div>
    <div><span class="plugin-kicker">插件接口</span><strong>API v${m.apiVersion}</strong></div>
  </div>
  <p class="plugin-message" data-service></p>
  ${cliInstallHtml(item.cliInstall ?? m.cliInstall)}
  ${item.registryId ? `<div class="plugin-section-title"><h3>Herdr 保活 · ACP 连接</h3><small>${esc(item.connection?.adapter.registry.version || "未安装（CLI 兜底）")}</small></div>
    <div class="plugin-actions">
      ${item.native && connectionOff ? '<button type="button" class="btn btn-sm" data-action="enable-connection">启用连接</button>' : ""}
      ${item.connection && !connectionOff ? `<button type="button" class="btn btn-sm" data-action="acp-login" ${item.enabled ? "" : "disabled"}>登录</button>` : ""}
      <button type="button" class="btn btn-sm" data-action="acp-market">${item.connection ? "检查更新" : "添加 ACP 连接"}</button>
      ${item.native && item.connection ? '<button type="button" class="btn btn-sm" data-action="remove-connection">移除连接</button>' : ""}
    </div>
    ${item.native && item.connection ? `<p class="plugin-hint">${connectionOff ? "连接已停用 · CLI" : item.settings.acp_adapter_path ? "本地 ACP · Herdr 保活" : "ACP · Herdr 保活，移除后使用 CLI"}</p>` : ""}` : ""}
  ${item.connection ? `<details class="agent-adapter-details"><summary>查看启动配置</summary>
    <pre>${esc([item.connection.command, ...item.connection.adapter.args].join("\n"))}</pre>
    </details>` : ""}
  <div class="plugin-section-title"><h3>快捷操作</h3><small>Ctrl + K</small></div>
  <div class="plugin-command-list">
  ${
    [...item.commands]
      .map(
        ([key, c]) => `<button class="plugin-command" data-command="${esc(key)}" type="button">
    <span>${esc(c.title)}</span><span aria-hidden="true">↗</span></button>`,
      )
      .join("") ||
    `<p class="plugin-message">${item.enabled ? "暂无快捷操作" : "插件未启用"}</p>`
  }
  </div>
  ${item.def.local ? `<h3>本地操作</h3>${item.def.actions.map((a) => `<p class="plugin-message">${esc(a.label)} · ${a.type === "open" ? "打开 " + targets[a.target] : "复制文本"}</p>`).join("")}` : ""}
  ${
    item.log.length
      ? `<h3>最近错误</h3>${item.log
          .slice(0, 3)
          .map((l) => `<div class="plugin-message">${time(l.time)}　${esc(l.text)}</div>`)
          .join("")}`
      : ""
  }`;
}
function capabilities(item) {
  const m = item.manifest;
  const groups = [
    ["声明权限", m.permissions.map((p) => permissions[p])],
    ["共享服务", m.services],
    ["本机命令", m.commands],
    ["本机事件", m.events],
    ["插件命令", [...item.commands.keys()].map((c) => item.id + "." + c)],
  ];
  return `<div class="plugin-capabilities">
    <p class="plugin-message">${item.def.agent ? "聊天时会以当前用户身份启动本机程序。仅对可信程序使用。" : item.def.runtime ? "插件代码由已安装的包提供。" : "此工具按清单执行操作。"} </p>
    ${groups
      .filter(([, values]) => values?.length)
      .map(([title, values]) => `<h3>${title}</h3><div class="plugin-tags">${tags(values)}</div>`)
      .join("")}
    <h3>插件标识</h3><code>${esc(m.id)}</code> · API v${m.apiVersion}
    </div>`;
}

export function initPluginPanel(container, host) {
  container.addEventListener("error", event => {
    const image = event.target;
    if (!image.matches?.(".plugin-logo img")) return;
    const badge = image.parentElement;
    badge.classList.remove("is-image");
    badge.innerHTML = glyph(badge.dataset.icon || "blocks", 24);
  }, true);
  function loadDiscoveryStyle(items) {
    for (const item of items) {
      const href = item.def.catalog?.discovery?.style;
      if (!href || [...document.querySelectorAll("link[data-plugin-discovery]")].some(link => link.href === href)) continue;
      const link = document.createElement("link");
      link.rel = "stylesheet";
      link.href = href;
      link.dataset.pluginDiscovery = item.id;
      document.head.append(link);
    }
  }
  container.innerHTML = `<div class="view-header">
    <div class="view-title-group"><span class="view-title">插件市场</span><small data-total></small></div>
    <div class="plugin-actions">
      <button type="button" class="btn btn-sm" data-action="refresh-catalog" title="刷新市场并检查插件更新">检查更新</button>
      <button type="button" class="btn btn-sm" data-action="add-agent">ACP 官方目录</button>
      <button type="button" class="btn btn-sm" data-action="download-package">从网址安装</button>
      <button type="button" class="btn btn-sm btn-primary" data-action="import">＋ 导入插件</button>
      <input type="file" accept=".json,.zip,application/json,application/zip" hidden data-import-file>
    </div></div>
    <div class="plugin-layout">
      <aside class="plugin-catalog" aria-label="插件分类与管理">
        <div class="plugin-market-nav" role="group" aria-label="插件市场">
          <button type="button" data-market-page="discover" aria-pressed="true">发现</button>
          <button type="button" data-market-page="manage" aria-pressed="false">已安装</button>
        </div>
        <div class="plugin-search"><input class="input" type="search" placeholder="搜索插件" aria-label="搜索插件">
        <div class="plugin-filters" hidden>${[
          ["all", "全部"],
          ["on", "已启用"],
          ["off", "已停用"],
        ]
          .map(([value, label]) => `<button type="button" data-filter="${value}">${label}</button>`)
          .join("")}</div></div>
        <div class="plugin-market-categories" aria-label="插件分类"></div>
        <div class="plugin-list" hidden></div>
        <button type="button" class="plugin-api" data-action="guide">${glyph("blocks", 16)} Hub Plugin API v${API_VERSION} <span>↗</span></button>
      </aside>
      <section class="plugin-detail" aria-label="插件市场内容"></section>
    </div>
    <dialog class="hub-modal plugin-dialog"></dialog>`;
  const q = (sel) => container.querySelector(sel);
  const detail = q(".plugin-detail"),
    list = q(".plugin-list"),
    search = q("input[type=search]"),
    file = q("[data-import-file]"),
    dialog = q("dialog");
  let selected = "",
    page = "discover",
    category = "",
    filter = "all",
    tab = "overview",
    signature = "",
    currentKey = "",
    dialogAction = null;
  const item = () => host.get(selected);
  function paintHealth() {
    const active = item();
    if (!active) return;
    const toggle = q("[data-action=toggle]");
    if (toggle) {
      toggle.disabled = active.busy || !!active.incompatible;
      toggle.querySelector("span").textContent = phase(active);
    }
    const state = q("[data-health]");
    if (state) {
      const level = active.phase === "active" ? active.status?.level || "active" : active.phase;
      state.dataset.level = level;
      state.textContent =
        { online: "服务在线", offline: "服务离线", error: "连接异常", active: "运行中" }[level] ||
        phase(active);
      q("[data-last]").textContent = active.instance?.control?.refresh
        ? time(active.lastRefresh)
        : "无需刷新";
      const service = q("[data-service]");
      service.textContent = active.status?.text || "";
      service.hidden = !service.textContent;
    }
    const error = q("[data-error]");
    if (error) {
      error.textContent = active.error;
      error.hidden = !active.error;
    }
  }
  function render(force = false) {
    q('[data-action="refresh-catalog"]').hidden = !isTauriEnv();
    q('[data-action="refresh-catalog"]').disabled = host.loading;
    q('[data-action="add-agent"]').disabled = host.loading;
    q('[data-action="import"]').disabled = host.loading;
    q('[data-action="download-package"]').hidden = !isTauriEnv();
    q('[data-action="download-package"]').disabled = host.loading;
    if (host.loading) {
      q("[data-total]").textContent = "正在读取插件列表…";
      return;
    }
    loadDiscoveryStyle(host.list());
    const all = host.list(),
      query = search.value.trim().toLowerCase();
    const installed = all.filter(p => p.installed);
    const count = installed.filter(p => p.enabled).length;
    q("[data-total]").textContent = `已安装 ${installed.length} · 已启用 ${count}`;
    const categories = [...new Set(all.filter(p => !p.builtIn).map(categoryOf))];
    if (category && !categories.includes(category)) category = "";
    const categoryBar = q(".plugin-market-categories");
    const isDiscover = page === "discover";
    for (const b of container.querySelectorAll("[data-market-page]"))
      b.setAttribute("aria-pressed", String(b.dataset.marketPage === page));
    categoryBar.hidden = !isDiscover;
    q(".plugin-filters").hidden = isDiscover;
    const counts = { all: installed.length, on: count, off: installed.length - count };
    const labels = { all: "全部", on: "已启用", off: "已停用" };
    for (const b of container.querySelectorAll("[data-filter]"))
      b.textContent = `${labels[b.dataset.filter]} ${counts[b.dataset.filter]}`;
    list.hidden = isDiscover;
    const matches = all.filter(
      p => [p.id, p.manifest.name, p.manifest.description, p.manifest.author,
        p.manifest.category, categoryOf(p), sourceOf(p)]
          .join(" ")
          .toLowerCase()
          .includes(query),
    );
    if (isDiscover) {
      const discoverable = matches.filter(p => !p.builtIn);
      const next = JSON.stringify([
        page, category, query,
        discoverable.map(p => [p.id, p.phase, p.installed, p.enabled, p.busy, p.incompatible, p.manifest.logo, versionOf(p), p.marketVersion, sourceOf(p)]),
        categories,
      ]);
      if (next !== signature || force) {
        signature = next;
        categoryBar.innerHTML = ["", ...categories].map(c =>
          `<button type="button" data-market-category="${esc(c)}" aria-pressed="${category === c}">
            <span>${esc(c || "全部分类")}</span><small>${c ? discoverable.filter(p => categoryOf(p) === c).length : discoverable.length}</small>
          </button>`).join("");
        const visible = discoverable.filter(p => !category || categoryOf(p) === category);
        detail.innerHTML = `<div class="plugin-market-body">
          <div class="plugin-market-summary"><h2>${esc(category || "发现插件")}</h2><small>${visible.length} 个插件</small></div>
          <div data-feedback role="status"></div>
          ${visible.length ? `<div class="plugin-market-grid">${visible.map(marketCard).join("")}</div>` : `<div class="plugin-blank">${glyph("blocks", 35)}<h3>没有匹配的插件</h3>
            <div class="plugin-actions">
              <button type="button" data-action="reset" class="btn btn-sm">显示全部插件</button>
              <button type="button" data-action="add-agent" class="btn btn-sm">搜索 ACP 官方目录</button>
            </div></div>`}
        </div>`;
      }
      currentKey = "";
      return;
    }
    const visible = matches.filter(p => p.installed && (filter === "all" || p.enabled === (filter === "on")));
    if (!visible.some((p) => p.id === selected)) {
      selected = visible[0]?.id || "";
      tab = "overview";
    }
    const next = JSON.stringify([
      page,
      selected,
      filter,
      visible.map((p) => [p.id, p.phase, p.status?.level, p.busy, p.enabled, p.manifest.logo, versionOf(p), p.marketVersion, p.connection?.adapter?.registry?.version]),
    ]);
    if (next !== signature || force) {
      signature = next;
      for (const b of container.querySelectorAll("[data-filter]"))
        b.setAttribute("aria-pressed", String(b.dataset.filter === filter));
      list.innerHTML =
        visible
          .map(
            (
              p,
            ) => `<button class="plugin-row" type="button" data-select="${p.id}" aria-pressed="${p.id === selected}">
        ${badge(p.manifest)}<span class="plugin-row-name"><strong>${esc(p.manifest.name)}</strong><small>${esc(p.manifest.category)} · v${esc(versionOf(p))}${p.updateAvailable ? ` · ↑ ${esc(p.marketVersion)}` : ""}</small></span>
        <i data-level="${esc(p.phase === "active" ? p.status?.level || "active" : p.phase)}" title="${esc(phase(p))}"></i></button>`,
          )
          .join("") || '<p class="plugin-message">没有匹配的插件</p>';
    }
    const active = item();
    const key = JSON.stringify([selected, tab, active?.phase, active?.enabled, active?.busy, active?.packageVersion, active?.manifest.logo, active?.marketVersion, active?.connection?.adapter?.registry?.version, active?.cliInstall]);
    if (!force && key === currentKey) {
      paintHealth();
      return;
    }
    currentKey = key;
    if (!active) {
      detail.innerHTML = `<div class="plugin-blank">${glyph("blocks", 35)}<h3>${query ? "没有匹配的插件" : "此分类中没有插件"}</h3>
        <button type="button" data-action="reset" class="btn btn-sm">显示全部插件</button></div>`;
      return;
    }
    const m = active.manifest;
    const tabs = [
      ["overview", "概览"],
      ...(hasSettings(active) ? [["settings", "设置"]] : []),
      ["api", "接口与权限"],
    ];
    detail.innerHTML = `<div class="plugin-body" data-plugin-id="${esc(active.id)}">
      <div class="plugin-hero${active.def.catalog?.discovery?.heroClass ? " " + esc(active.def.catalog.discovery.heroClass) : ""}">${active.def.catalog?.discovery?.backdrop || ""}${badge(m)}<div class="plugin-heading">
        <h2>${esc(m.name)}<small>v${esc(versionOf(active))}</small></h2>
        <span>${esc(m.author)} · ${esc(m.category)}</span>${active.def.catalog?.discovery?.pills || ""}</div>
        <div class="plugin-actions">
          ${active.phase === "active" && m.permissions.includes("view") ? '<button type="button" class="btn btn-sm" data-action="open">打开插件 ↗</button>' : ""}
          ${active.updateAvailable ? `<button type="button" class="btn btn-sm btn-primary" data-market-update="${esc(active.id)}" ${active.busy ? "disabled" : ""}>更新 v${esc(active.marketVersion)}</button>` : ""}
          ${active.phase === "failed" && !active.incompatible ? '<button type="button" class="btn btn-sm" data-action="retry">重试</button>' : ""}
          <button type="button" role="switch" class="plugin-toggle" data-action="toggle" aria-label="启用 ${esc(m.name)}" aria-checked="${active.enabled}" ${active.busy || active.incompatible ? "disabled" : ""}>
            <span>${phase(active)}</span><i></i></button>
        </div></div>
      <p class="plugin-description">${esc(m.description)}</p>
      <div class="plugin-tabs">${tabs.map(([id, name]) => `<button type="button" data-tab="${id}" aria-pressed="${tab === id}">${name}</button>`).join("")}</div>
      <p role="alert" hidden data-error></p>
      ${tab === "overview" ? overview(active) : tab === "api" ? capabilities(active) : settingsHtml(active)}
      <div data-feedback role="status"></div>
      ${!active.builtIn && (active.def.local || active.def.agent || active.downloadable) ? '<div class="plugin-actions plugin-remove"><button class="btn btn-sm btn-danger" type="button" data-action="remove">卸载插件</button></div>' : ""}
      </div>`;
    detail.scrollTop = 0;
    detail._settingsCleanup?.();
    detail._settingsCleanup = mountPluginSettingsControls(detail, active, host, feedback);
    paintHealth();
  }

  function feedback(text, error = false) {
    const note = q("[data-feedback]");
    if (note) {
      note.textContent = text;
      note.dataset.error = String(error);
    }
  }
  let refreshWhenReady = false;
  function show(id, initialTab = "settings") {
    if (host.loading) refreshWhenReady = true;
    else void host.refreshCatalog().catch(console.warn);
    if (id && host.get(id) && !host.get(id).installed) {
      page = "discover";
      category = "";
      search.value = id;
      render(true);
      return;
    }
    if (id && host.get(id)) {
      page = "manage";
      filter = "all";
      category = "";
      search.value = "";
      selected = id;
      tab = initialTab;
    }
    if (!hasSettings(item()) && tab === "settings") tab = "overview";
    render();
  }
  function prompt(title, body, button, action) {
    dialog.innerHTML = `<div class="hub-modal-head"><h4>${esc(title)}</h4>
      <button type="button" class="btn btn-sm" data-dialog-close aria-label="关闭">×</button></div>
      <div class="plugin-dialog-body">${body}<p role="alert"></p></div>
      <div class="plugin-actions"><button type="button" class="btn btn-sm" data-dialog-close>关闭</button>
      ${button ? `<button class="btn btn-sm btn-primary" type="button" data-dialog-ok>${esc(button)}</button>` : ""}</div>`;
    dialogAction = action;
    if (!dialog.open) dialog.showModal();
  }
  function reviewAgent(manifest) {
    if (!manifest || typeof manifest.name !== "string" || typeof manifest.command !== "string"
      || !["cli", "acp"].includes(manifest.transport) || !Array.isArray(manifest.args ?? []))
      throw Error("插件清单不完整，请让目标 Agent 检查 agent.json。");
    const acp = manifest.transport === "acp";
    prompt("安装 Agent 插件", `
      <div class="agent-adapter-details">
        <h3>${esc(manifest.name)} · ${acp ? "Herdr 保活 · ACP" : "CLI"}</h3>
        <p>${esc(manifest.description)}</p>
        <p>此插件会以当前用户身份运行以下程序。${acp ? "安装时将通过 Herdr 验证 ACP 握手，对话期间由 Herdr 后台保活。" : "首次对话时启动，消息通过命令行参数传递。"}</p>
        <pre>${esc([manifest.command, ...(manifest.args ?? [])].join("\n"))}</pre>
        <div role="status"></div>
      </div>`, acp ? "验证并安装" : "安装插件", async () => {
      const status = dialog.querySelector("[role=status]");
      status.textContent = acp ? "正在验证 ACP 连接…" : "正在安装…";
      try {
        await host.generateAdapter(manifest);
        if (status.isConnected && dialog.open) {
          dialog.close();
          render(true);
          feedback("已安装，可在新建对话时选择。");
        }
      } finally { status.textContent = ""; }
    });
  }

  function addAgent(registryId = "") {
    openAcpMarket({ prompt, dialog, host, registryId, custom: connectAgent,
      show(id) { show(id, "overview"); },
    });
  }
  async function connectAgent() {
    const guide = await api.agentAdapterGuide();
    prompt("添加 Agent", `
      <div class="theme-segmented" role="group" aria-label="接入方式">
        <button type="button" class="theme-seg-btn" data-action="add-agent" aria-pressed="false">ACP 官方目录</button>
        <button type="button" class="theme-seg-btn is-active" aria-pressed="true">自定义插件</button>
      </div>
      <div class="agent-adapter-form">
        <p>复制任务给 Agent，完成后刷新并安装。</p>
        <div class="plugin-actions">
          <button type="button" class="btn btn-sm btn-primary" data-copy-guide>复制开发任务</button>
          <button type="button" class="btn btn-sm" data-refresh>刷新</button>
          <button type="button" class="btn btn-sm" data-import-agent>导入已有插件</button>
        </div>
        <div role="status" aria-live="polite"></div>
        <div data-candidates></div>
        <details class="agent-adapter-details"><summary>查看给 Agent 的开发任务</summary><pre>${esc(guide)}</pre></details>
      </div>`);
    const form = dialog.querySelector(".agent-adapter-form");
    const refresh = form.querySelector("[data-refresh]");
    const status = form.querySelector("[role=status]");
    const list = form.querySelector("[data-candidates]");
    form.querySelector("[data-import-agent]").onclick = () => file.click();
    form.querySelector("[data-copy-guide]").onclick = async e => {
      const button = e.currentTarget;
      try { await api.copyText(guide); button.textContent = "已复制，发给目标 Agent"; }
      catch (e) { status.textContent = msg(e); }
    };
    refresh.onclick = async () => {
      refresh.disabled = true;
      status.textContent = "正在读取自定义插件…";
      list.replaceChildren();
      try {
        const { plugins, errors } = await api.agentAdapterCandidates();
        if (!form.isConnected) return;
        status.textContent = errors.join("\n");
        const group = (title, entries, empty) => {
          const heading = document.createElement("h4");
          heading.textContent = title;
          list.append(heading);
          if (!entries.length) {
            const hint = document.createElement("p");
            hint.className = "plugin-hint";
            hint.textContent = empty;
            list.append(hint);
          }
          for (const m of entries) {
            const button = document.createElement("button");
            button.type = "button";
            button.className = "btn agent-adapter-choice";
            button.innerHTML = `<strong>${esc(m.name)}</strong><small>${esc(m.command)}</small>`;
            button.onclick = () => {
              try { reviewAgent(m); } catch (e) { status.textContent = msg(e); }
            };
            list.append(button);
          }
        };
        group("Agent 编写的插件", plugins, "暂未发现插件。目标 Agent 写好后，点击刷新。");
      } catch (e) { status.textContent = msg(e); }
      finally { refresh.disabled = false; }
    };
    await refresh.onclick();
  }

  function review(def, install = () => host.install(def)) {
    const m = def.manifest;
    const prior = host.get(m.id);
    if (prior?.installed && !prior.def.local) throw Error("该 ID 已被其他插件使用。");
    prompt(
      prior ? "更新插件" : "安装插件",
      `<div class="plugin-hero">${badge(m)}<div><strong>${esc(m.name)} · v${esc(m.version)}</strong>
      <p>${esc(m.author)} · ${esc(m.id)}</p></div></div>
      <p>${esc(m.description)}</p>
      <h3>请求权限</h3><div class="plugin-tags">${tags(m.permissions.map((p) => permissions[p]))}</div>
      ${def.runtime ? `<p><code>${esc(def.entry)}</code> · ${Object.keys(def.files).length} 个文件</p><p>代码插件会在应用内运行，请仅安装信任的来源。</p>` : `<h3>操作清单</h3>${def.actions.map((a) => `<p>${esc(a.label)} · ${a.type === "open" ? "打开 " + targets[a.target] : "复制文本"}</p>`).join("")}`}
      <p class="plugin-hint">安装后可停用或卸载。</p>`,
      prior ? "更新" : "安装并启用",
      async () => {
        await install();
        dialog.close();
        render(true);
      },
    );
  }
  function guide() {
    prompt(
      "开发插件 · API v" + API_VERSION,
      `<h3>导入本地工具</h3>
      <p>保存下面的内容为 <code>work-notes.hub.json</code>，点击「导入插件」选择文件。也可以直接试装示例。</p>
      <pre>${esc(JSON.stringify(sample, null, 2))}</pre>
      <button type="button" class="btn btn-sm" data-action="copy-sample">复制示例</button>
      <h3>开发代码插件</h3>
      <p>将 <code>entry</code>、<code>files</code> 或 <code>code</code> 写入 API v2 JSON 包，导出 <code>activate(ctx)</code>。保存或发布 JSON 后直接导入，无需修改主程序。</p>
      <p>完整接口、权限和后端接入方法见仓库中的 <code>sdk/README.md</code>。</p>`,
      host.get(sample.id) ? "查看示例" : "试装示例",
      () => {
        if (host.get(sample.id)) {
          dialog.close();
          show(sample.id, "overview");
        } else review(parsePackage(JSON.stringify(sample)));
      },
    );
  }
  async function save(form, test = false) {
    const active = item(),
      values = readPluginFields(form, active);
    if (!values || active.busy || form.dataset.pending) return;
    form.dataset.pending = "1";
    for (const b of form.elements) b.disabled = true;
    feedback(test ? "正在测试连接…" : "正在保存…");
    try {
      if (test) await host.test(active.id, values);
      else await host.configure(active.id, { settings: values });
      if (selected !== active.id || tab !== "settings" || (test && !form.isConnected)) return;
      if (!test) render(true);
      feedback(
        test
          ? isTauriEnv()
            ? "连接成功，未修改已保存的设置"
            : "预览模拟通过，未连接真实服务"
          : "设置已保存",
      );
    } catch (e) {
      if (form.isConnected) feedback(msg(e), true);
    } finally {
      delete form.dataset.pending;
      for (const b of form.elements) b.disabled = false;
      for (const check of form.querySelectorAll("[data-clear]:checked")) {
        form.elements.namedItem(check.dataset.clear).disabled = true;
      }
      const testBtn = form.querySelector("[data-action=test]");
      if (testBtn) testBtn.disabled = active.phase !== "active";
    }
  }
  const readBundleData = file => new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result).split(",")[1]);
    reader.onerror = reject;
    reader.readAsDataURL(file);
  });
  file.onchange = async () => {
    const f = file.files[0];
    file.value = "";
    if (!f) return;
    try {
      if (/\.zip$/i.test(f.name)) {
        const input = { data: await readBundleData(f) };
        const def = parsePackage(await api.pluginPackageBundleManifest(input));
        review(def, () => host.installBundle(input, def));
        return;
      }
      const source = await f.text();
      const data = JSON.parse(source);
      if (data?.transport && data?.command) reviewAgent(data);
      else review(parsePackage(source));
    } catch (e) {
      prompt("无法导入", `<p>${esc(msg(e))}</p>`);
    }
  };
  async function togglePlugin(active) {
    if (!active || active.busy || active.incompatible) return;
    if (!active.enabled && active.manifest.enableWarning) {
      const w = active.manifest.enableWarning;
      const paragraphs = (Array.isArray(w.body) ? w.body : [w.body])
        .filter(Boolean)
        .map(line => `<p>${esc(line)}</p>`)
        .join("");
      prompt(
        w.title || `开启 ${active.manifest.name}`,
        `<div class="plugin-risk-banner"><strong>实验性功能 · Token 消耗风险提示</strong>${paragraphs}</div>`,
        w.confirmLabel || "确认开启",
        async () => {
          await host.configure(active.id, { enabled: true });
          dialog.close();
          render(true);
        },
      );
    } else {
      await host.configure(active.id, { enabled: !active.enabled });
    }
  }
  search.oninput = () => render();
  container.onsubmit = (e) => {
    if (!e.target.matches("[data-plugin-settings]")) return;
    e.preventDefault();
    void save(e.target);
  };
  container.onchange = (e) => {
    const key = e.target.dataset.clear;
    if (!key) return;
    const field = q("#plugin-setting-" + key);
    field.value = "";
    field.disabled = e.target.checked;
  };
  container.addEventListener("click", async (e) => {
    const b = e.target.closest("button");
    if (!b || b.disabled) return;
    const active = item(),
      { action } = b.dataset;
    try {
      if (b.hasAttribute("data-cli-copy")) {
        await api.copyText(b.dataset.cliCopy);
        const label = b.textContent;
        b.textContent = "已复制";
        setTimeout(() => { if (b.isConnected) b.textContent = label; }, 1200);
        return;
      }
      if (b.hasAttribute("data-dialog-close")) return dialog.close();
      if (b.hasAttribute("data-dialog-ok")) {
        b.disabled = true;
        try {
          await dialogAction?.();
        } finally {
          b.disabled = false;
        }
        return;
      }
      if (b.dataset.marketPage) {
        if (page !== b.dataset.marketPage) {
          page = b.dataset.marketPage;
          detail.scrollTop = 0;
          render(true);
        }
        return;
      }
      if (b.hasAttribute("data-market-category")) {
        category = b.dataset.marketCategory;
        detail.scrollTop = 0;
        render();
        return;
      }
      if (b.dataset.marketUpdate) {
        const next = await host.updateManaged(b.dataset.marketUpdate);
        render(true);
        feedback(`已更新至 v${versionOf(next)}`);
        return;
      }
      if (b.dataset.marketInstall) {
        await host.installManaged(b.dataset.marketInstall);
        render(true);
        return;
      }
      if (b.dataset.marketDetail) {
        const candidate = host.get(b.dataset.marketDetail);
        if (!candidate?.installed) {
          if (!candidate || candidate.incompatible) return;
          prompt(candidate.manifest.name, `<p>${esc(candidate.manifest.description)}</p>
            <p class="plugin-hint">v${esc(candidate.manifest.version)} · ${esc(sourceOf(candidate))} · ${esc(candidate.manifest.author)}</p>
            ${cliInstallHtml(candidate.cliInstall ?? candidate.manifest.cliInstall)}`, "下载插件", async () => {
              await host.installManaged(candidate.id);
              dialog.close();
              render(true);
            });
          return;
        }
        page = "manage";
        filter = "all";
        selected = b.dataset.marketDetail;
        tab = "overview";
        render(true);
        return;
      }
      if (b.dataset.marketEnable) {
        const candidate = host.get(b.dataset.marketEnable);
        if (candidate && !candidate.enabled) await togglePlugin(candidate);
        return;
      }
      if (b.dataset.filter) {
        filter = b.dataset.filter;
        render();
        return;
      }
      if (b.dataset.select) {
        if (selected !== b.dataset.select) {
          selected = b.dataset.select;
          tab = "overview";
          render();
        }
        return;
      }
      if (b.dataset.tab) {
        tab = b.dataset.tab;
        render();
        return;
      }
      if (b.dataset.command) {
        b.disabled = true;
        try {
          await host.execute(active.id, b.dataset.command);
        } finally {
          b.disabled = false;
        }
        return;
      }
      switch (action) {
        case "refresh-catalog":
          b.disabled = true;
          try {
            await host.refreshCatalog(); render(true);
            const count = host.list().filter(p => p.updateAvailable).length;
            feedback(count ? `${count} 个插件有更新` : "插件已是最新版本");
          } finally { b.disabled = false; }
          break;
        case "add-agent":
          addAgent(search.value.trim());
          break;
        case "acp-market":
          addAgent(active.registryId);
          break;
        case "acp-login":
          await loginAgent(prompt, dialog, active.connection);
          break;
        case "enable-connection": {
          const id = active.connection.id;
          await api.setAgentEnabled(id, true);
          store.config.agent_disabled = store.config.agent_disabled.filter(key => key !== id);
          notifyStore("agent-catalog");
          render(true);
          break;
        }
        case "remove-connection":
          prompt("移除 ACP 连接", `<p>保留 ${esc(active.manifest.name)} 插件和原连接。已绑定这项 ACP 服务的会话需重新安装连接才能继续。</p>`, "移除连接", async () => {
            await host.removeAdapter(active);
            dialog.close();
            render(true);
          });
          break;
        case "guide":
          guide();
          break;
        case "copy-sample":
          await api.copyText(JSON.stringify(sample, null, 2));
          b.textContent = "已复制";
          break;
        case "reset":
          filter = "all";
          category = "";
          search.value = "";
          render(true);
          break;
        case "import":
          file.click();
          break;
        case "download-package":
          prompt("从网址安装", '<input type="url" class="input" data-package-url placeholder="https://…/plugin.zip" aria-label="插件包网址">', "读取插件", async () => {
            const input = dialog.querySelector("[data-package-url]");
            if (!input.value.trim() || !input.reportValidity()) return;
            const url = input.value.trim();
            if (/\.zip$/i.test(new URL(url).pathname)) {
              const bundle = { url };
              const def = parsePackage(await api.pluginPackageBundleManifest(bundle));
              review(def, () => host.installBundle(bundle, def));
              return;
            }
            const source = await api.pluginPackageFetch(url);
            const data = JSON.parse(source);
            if (data?.transport && data?.command) reviewAgent(data);
            else review(parsePackage(source));
          });
          break;
        case "toggle":
          await togglePlugin(active);
          break;
        case "open":
          host.open(active.id);
          break;
        case "retry":
          await host.retry(active.id);
          break;
        case "test":
          await save(b.form, true);
          break;
        case "defaults":
          for (const f of active.manifest.fields) {
            const input = b.form.elements.namedItem(f.key);
            if (f.type === "checkbox") {
              input.checked = f.default === true || String(f.default ?? "").toLowerCase() === "true";
            } else {
              input.value = f.default ?? "";
            }
            input.disabled = false;
            const selectHostEl = b.form.querySelector(`[data-select-picker-for="${f.key}"]`);
            if (f.key === "acp_adapter_path" && selectHostEl?._popoverCtrl) {
              selectHostEl._popoverCtrl.setValue(input.value);
              continue;
            }
            if (selectHostEl && Array.isArray(f.options)) {
              const opts = f.options.map((opt) =>
                typeof opt === "object"
                  ? { value: String(opt.value), label: String(opt.label ?? opt.value), sub: opt.sub ? String(opt.sub) : "" }
                  : { value: String(opt), label: String(opt) },
              );
              mountPopoverSelect(selectHostEl, {
                value: input.value,
                options: opts,
                placeholder: f.placeholder || "请选择",
                searchable: opts.length > 6,
                dropDirection: "down",
                onChange: (val) => {
                  input.value = val;
                },
              });
            }
            const hostEl = b.form.querySelector(`[data-model-picker-for="${f.key}"]`);
            if (hostEl) {
              mountPopoverSelect(hostEl, {
                value: input.value,
                options: gatewayModelOptions(input.value, f),
                placeholder: f.pickerEmptyLabel || "跟随 Stella 模型",
                searchable: true,
                dropDirection: "down",
                onChange: (val) => {
                  input.value = val;
                },
              });
            }
          }
          for (const check of b.form.querySelectorAll("[data-clear]")) check.checked = false;
          feedback("已填入默认值，点击保存后生效。");
          break;
        case "remove":
          prompt(
            "卸载 " + active.manifest.name,
            active.downloadable ? "<p>移除已安装的插件包。</p>"
              : active.def.agent?.adapter?.registry ? "<p>移除 ACP 安装记录和托管文件，保留项目、登录信息和包管理器缓存。</p>"
              : active.def.agent ? "<p>将移除 Agent 接入配置，保留外部程序及项目文件。</p>"
              : "<p>将移除本机的插件清单、设置和便签。此操作无法撤销。</p>",
            "卸载",
            async () => {
              if (active.downloadable) await host.uninstallManaged(active.id);
              else if (active.def.agent) await host.removeAdapter(active);
              else await host.uninstall(active.id);
              dialog.close();
              render(true);
            },
          );
      }
    } catch (e) {
      if (dialog.open) dialog.querySelector("[role=alert]").textContent = msg(e);
      else feedback(msg(e), true);
    }
  });
  host.subscribe(() => {
    if (!container.classList.contains("is-hidden")) {
      render();
      if (refreshWhenReady && !host.loading) {
        refreshWhenReady = false;
        void host.refreshCatalog().catch(console.warn);
      }
    }
  });
  return { show };
}
