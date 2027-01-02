import { initRemoteSettings } from "./views/remote-settings.js";
import { agentAvatarUrl } from "../plugins/agents/shared.js";
import { installHeadPortraits } from "./views/gijinka-card.js";
import { initBridge } from "./views/bridge.js";
import { initTrace } from "./views/trace.js";
import { initChatDisplay } from "./chat-display.js";
import { api, isTauriEnv } from "./api.js";
import {
  DEFAULT_CONFIG,
  escapeHtml,
  savePartialConfig,
  store,
  subscribeStore,
  writeLocalConfig,
} from "./store.js";
import { FONT_MIN, FONT_MAX, applyUiPrefsToDocument, isProMode, readUiPrefs, updateUiPrefs } from "./ui-prefs.js";
import { copyWithButtonFeedback, renderHighlightedMatch } from "./ui-utils.js";
import { initModelGateway, mountModelGatewayPage } from "./views/model-gateway.js";
import { initAppUpdater } from "./views/updater.js";
import { createPluginHost } from "./plugins/host.js";
import { initHerdrView, isShellSession } from "./views/herdr.js";
import { messageIcon } from "./views/herdr-messages.js";
import { initPluginPanel, pluginSettingsItems, mountPluginSettings } from "./views/plugins.js";
import { hasCompletedOnboarding, openOnboardingWizard } from "./views/onboarding.js";

const THEME_ORDER = ["auto", "light", "dark"];
const THEME_META = {
  auto: {
    label: "主题：跟随系统",
    svg: `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9"><rect x="3" y="4" width="18" height="12" rx="2"/><line x1="8" y1="20" x2="16" y2="20"/><line x1="12" y1="16" x2="12" y2="20"/></svg>`,
  },
  light: {
    label: "主题：明亮",
    svg: `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9"><circle cx="12" cy="12" r="4.5"/><path d="M12 2v2M12 20v2M4.93 4.93l1.41 1.41M17.66 17.66l1.41 1.41M2 12h2M20 12h2M6.34 17.66l-1.41 1.41M19.07 4.93l-1.41 1.41"/></svg>`,
  },
  dark: {
    label: "主题：暗夜",
    svg: `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9"><path d="M21 12.79A9 9 0 1 1 11.21 3 7 7 0 0 0 21 12.79z"/></svg>`,
  },
};

applyUiPrefsToDocument();
if (isProMode()) document.documentElement.dataset.theme = readUiPrefs().proTheme;

// Suppress the WebView's native context menu; right-click is handled by
// the app's own menus. Editable fields keep the native copy/paste menu.
document.addEventListener(
  "contextmenu",
  (e) => {
    if (e.target instanceof Element && e.target.closest("input, textarea, [contenteditable]")) return;
    e.preventDefault();
  },
  true
);

// Fallback handler so rendered Markdown code-block copy buttons work in every view.
document.addEventListener("click", async (e) => {
  if (e.__astrismCodeCopied || !(e.target instanceof Element)) return;
  const codeBtn = e.target.closest("[data-copy-code]");
  if (!codeBtn) return;
  e.__astrismCodeCopied = true;
  const code = codeBtn.closest(".md-code-block")?.querySelector("pre code")?.textContent ?? "";
  await copyWithButtonFeedback(codeBtn, code, messageIcon);
});

function initSettingsView(container, onSaved, onThemePick, onVibrancyChange, onOpenOnboarding, pluginHost) {
  container.innerHTML = `
    <div class="dsh-settings-modal" role="dialog" aria-modal="true" aria-label="设置">
      <div class="view-header dsh-settings-head">
        <div class="view-title-group">
          <span class="view-title">设置</span>
        </div>
        <div style="display:flex;gap:8px;align-items:center;">
          <span id="settings-save-tip" style="font-size:12px;color:var(--success);"></span>
          <button class="btn btn-sm" id="settings-reset-btn">恢复默认端口</button>
          <button class="btn btn-sm btn-primary" id="settings-save-btn">保存并刷新</button>
          <button type="button" class="dsh-modal-close" id="settings-close-btn" title="关闭设置 (Esc)" aria-label="关闭设置">×</button>
        </div>
      </div>

      <div class="dsh-settings-shell">
      <aside class="dsh-settings-nav" id="settings-nav" role="tablist" aria-label="设置分类">
        <button type="button" class="dsh-nav-btn is-active" data-stab="general" role="tab" aria-selected="true">
          <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9"><circle cx="12" cy="12" r="3"/><path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9c.26.6.85 1 1.51 1H21a2 2 0 1 1 0 4h-.09c-.66 0-1.25.4-1.51 1z"/></svg>
          <span>通用设置</span>
        </button>
        <button type="button" class="dsh-nav-btn" data-stab="modules" role="tab" aria-selected="false">
          <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9"><rect x="3" y="3" width="7" height="7" rx="1.5"/><rect x="14" y="3" width="7" height="7" rx="1.5"/><rect x="3" y="14" width="7" height="7" rx="1.5"/><rect x="14" y="14" width="7" height="7" rx="1.5"/></svg>
          <span>界面模块</span>
        </button>
        <button type="button" class="dsh-nav-btn" data-stab="chat" role="tab" aria-selected="false">
          <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9"><path d="M21 15a2 2 0 0 1-2 2H7l-4 4V5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2z"/></svg>
          <span>聊天与权限</span>
        </button>
        <button type="button" class="dsh-nav-btn" data-stab="core" role="tab" aria-selected="false">
          <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9"><rect x="2" y="3" width="20" height="14" rx="2"/><line x1="8" y1="21" x2="16" y2="21"/><line x1="12" y1="17" x2="12" y2="21"/></svg>
          <span>桌面与核心</span>
        </button>
        <button type="button" class="dsh-nav-btn" data-stab="plugins" role="tab" aria-selected="false">
          <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9"><path d="M12 2v4m0 12v4M2 12h4m12 0h4"/><rect x="6" y="6" width="12" height="12" rx="2"/><rect x="9.5" y="9.5" width="5" height="5" rx="1"/></svg>
          <span>插件设置</span>
        </button>
        <div class="dsh-nav-sep"></div>
        <button type="button" class="dsh-nav-btn" data-manage-plugins>
          <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9"><path d="M12 2v6m0 8v6M2 12h6m8 0h6"/></svg>
          <span>插件管理</span>
        </button>
      </aside>

      <div class="dsh-settings-body">
        <div class="dsh-settings-pane" data-spane="general">
          <div class="dsh-row">
            <div class="dsh-row-meta">
              <div class="dsh-row-title" title="Pro 额外显示 Git、终端、功能地图和调试工具">界面模式</div>
            </div>
            <div class="theme-segmented" data-uipref-group="interfaceMode" role="group" aria-label="界面模式">
              <button type="button" class="theme-seg-btn" data-uipref-val="core">Core</button>
              <button type="button" class="theme-seg-btn" data-uipref-val="pro">Pro</button>
            </div>
          </div>

          <div class="dsh-row dsh-row-block">
            <div class="dsh-row-meta">
              <div class="dsh-row-title">外观</div>
            </div>
            <div class="dsh-appearance-grid" id="settings-theme-seg" role="group" aria-label="外观主题">
              <button type="button" class="dsh-appearance-card" data-theme-opt="light">
                <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8"><circle cx="12" cy="12" r="4.5"/><path d="M12 2v2M12 20v2M4.93 4.93l1.41 1.41M17.66 17.66l1.41 1.41M2 12h2M20 12h2M6.34 17.66l-1.41 1.41M19.07 4.93l-1.41 1.41"/></svg>
                <span>明亮</span>
              </button>
              <button type="button" class="dsh-appearance-card" data-theme-opt="dark">
                <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8"><path d="M21 12.79A9 9 0 1 1 11.21 3 7 7 0 0 0 21 12.79z"/></svg>
                <span>暗夜</span>
              </button>
              <button type="button" class="dsh-appearance-card" data-theme-opt="auto">
                <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8"><rect x="3" y="4" width="18" height="12" rx="2"/><line x1="8" y1="20" x2="16" y2="20"/><line x1="12" y1="16" x2="12" y2="20"/></svg>
                <span>跟随系统</span>
              </button>
            </div>
          </div>

          <div class="dsh-row">
            <div class="dsh-row-meta">
              <div class="dsh-row-title">应用图标</div>
            </div>
            <div class="theme-segmented" data-uipref-group="iconTheme" role="group" aria-label="应用图标">
              <button type="button" class="theme-seg-btn" data-uipref-val="dark">深色</button>
              <button type="button" class="theme-seg-btn" data-uipref-val="light">浅色</button>
              <button type="button" class="theme-seg-btn" data-uipref-val="auto">随主题</button>
            </div>
          </div>

          <div class="dsh-row">
            <div class="dsh-row-meta">
              <div class="dsh-row-title" title="关闭可减少 GPU 合成开销">窗口毛玻璃</div>
            </div>
            <button type="button" class="dsh-switch" data-uipref-switch="vibrancyToggle" role="switch" aria-checked="true" aria-label="窗口毛玻璃"><span class="dsh-switch-thumb"></span></button>
          </div>

          <div class="dsh-row" id="settings-vibrancy-detail-row">
            <div class="dsh-row-meta">
              <div class="dsh-row-title">毛玻璃透度与材质</div>
            </div>
            <div class="theme-segmented" data-uipref-group="vibrancyMode" role="group" aria-label="毛玻璃材质">
              <button type="button" class="theme-seg-btn" data-uipref-val="acrylic-light">轻透</button>
              <button type="button" class="theme-seg-btn" data-uipref-val="acrylic">标准</button>
              <button type="button" class="theme-seg-btn" data-uipref-val="acrylic-strong">浓雾</button>
              <button type="button" class="theme-seg-btn" data-uipref-val="mica">Mica</button>
            </div>
          </div>

          ${[["chatFontSize", "对话正文"], ["composerFontSize", "输入框"]].map(([key, label]) => `
            <div class="dsh-row">
              <div class="dsh-row-meta">
                <div class="dsh-row-title">${label}字号</div>
              </div>
              <div class="theme-segmented" data-font-pref="${key}" role="group" aria-label="${label}字号">
                <button type="button" class="theme-seg-btn" data-step="-1" aria-label="减小${label}字号">−</button>
                <output aria-live="polite"></output>
                <button type="button" class="theme-seg-btn" data-step="1" aria-label="增大${label}字号">＋</button>
              </div>
            </div>`).join("")}

          <div class="dsh-row">
            <div class="dsh-row-meta">
              <div class="dsh-row-title">界面紧凑度</div>
            </div>
            <div class="theme-segmented" data-uipref-group="density" role="group" aria-label="界面紧凑度">
              <button type="button" class="theme-seg-btn" data-uipref-val="comfortable">舒适</button>
              <button type="button" class="theme-seg-btn" data-uipref-val="compact">紧凑</button>
            </div>
          </div>

          <div class="dsh-row">
            <div class="dsh-row-meta">
              <div class="dsh-row-title">首次启动引导</div>
            </div>
            <button type="button" class="btn btn-sm" id="settings-reopen-onboarding">打开引导向导</button>
          </div>
        </div>

        <div class="dsh-settings-pane is-hidden" data-spane="modules">
          <div class="dsh-row">
            <div class="dsh-row-meta">
              <div class="dsh-row-title">侧栏「Stella」个人搭档</div>
            </div>
            <button type="button" class="dsh-switch" data-uipref-switch="showChief" role="switch" aria-checked="false" aria-label="侧栏 Stella"><span class="dsh-switch-thumb"></span></button>
          </div>

          <div class="dsh-row">
            <div class="dsh-row-meta">
              <div class="dsh-row-title">侧栏「群聊」区块</div>
            </div>
            <button type="button" class="dsh-switch" data-uipref-switch="showGalaxiaSidebar" role="switch" aria-checked="true" aria-label="侧栏群聊"><span class="dsh-switch-thumb"></span></button>
          </div>

          <div class="dsh-row">
            <div class="dsh-row-meta">
              <div class="dsh-row-title" title="右键自定义样式">左下角额度栏</div>
            </div>
            <button type="button" class="dsh-switch" data-uipref-switch="showQuotaDock" role="switch" aria-checked="true" aria-label="左下角额度栏"><span class="dsh-switch-thumb"></span></button>
          </div>

          <div class="dsh-row">
            <div class="dsh-row-meta">
              <div class="dsh-row-title">顶栏状态指标</div>
            </div>
            <button type="button" class="dsh-switch" data-uipref-switch="showTopbarMetrics" role="switch" aria-checked="true" aria-label="顶栏状态指标"><span class="dsh-switch-thumb"></span></button>
          </div>
        </div>

        <div class="dsh-settings-pane is-hidden" data-spane="chat">
          <section id="settings-chat-display" class="dsh-chat-display-wrap"></section>
        </div>

        <div class="dsh-settings-pane is-hidden" data-spane="core">
          <form id="settings-form" class="dsh-core-form">
            <div class="dsh-row dsh-row-block">
              <div class="dsh-row-meta">
                <div class="dsh-row-title">Herdr Core 本地引擎</div>
                <div class="dsh-row-desc">留空自动探测 hc.exe</div>
              </div>
              <input class="input input-mono" id="cfg-herdr-hc-path" name="herdr_hc_path" type="text" placeholder="例如 C:\\Users\\you\\AppData\\Local\\Programs\\herdr-core\\hc.exe" />
            </div>
          </form>
          <div class="dsh-row dsh-row-block" id="settings-updater-host"></div>
          <div class="dsh-row dsh-row-block" id="settings-remote-host"></div>
          <div class="dsh-row about-card">
            <div class="about-brand">
              <svg width="24" height="24" viewBox="0 0 24 24" fill="none" aria-hidden="true">
                <circle cx="12" cy="12" r="9.4" stroke="currentColor" stroke-opacity="0.16" stroke-width="1.15" stroke-dasharray="18 6 4 6" />
                <path d="M12 2.4L14.35 9.65L21.6 12L14.35 14.35L12 21.6L9.65 14.35L2.4 12L9.65 9.65L12 2.4Z" fill="var(--gold, #c99c47)" />
                <circle cx="12" cy="12" r="1.85" fill="var(--surface-paper, #fff)" fill-opacity="0.94" />
              </svg>
              <div>
                <div class="about-title-row">
                  <strong>Astrism</strong>
                  <span class="tag" id="settings-about-version">v0.1.0</span>
                </div>
                <div class="about-meta" id="settings-about-meta">Local AI Agent &amp; Galaxia Workspace</div>
              </div>
            </div>
            <button type="button" class="btn btn-sm" id="settings-copy-about">复制环境信息</button>
          </div>
        </div>

        <div class="dsh-settings-pane is-hidden" data-spane="plugins">
          <div class="dsh-row">
            <div class="dsh-row-meta">
              <div class="dsh-row-title">选择插件</div>
            </div>
            <select class="input" id="settings-plugin-select" aria-label="选择插件" style="min-width:220px;max-width:100%;"></select>
          </div>
          <div id="settings-plugin-form-host" style="margin-top:12px;"></div>
        </div>
      </div>
    </div>
    </div>
  `;

  initChatDisplay(container.querySelector("#settings-chat-display"));
  const refreshRemote = initRemoteSettings(container.querySelector("#settings-remote-host"));
  const form = container.querySelector("#settings-form");
  const saveBtn = container.querySelector("#settings-save-btn");
  const resetBtn = container.querySelector("#settings-reset-btn");
  const tipEl = container.querySelector("#settings-save-tip");
  const themeSeg = container.querySelector("#settings-theme-seg");
  const agentsListEl = container.querySelector("#settings-agents-list");
  const navEl = container.querySelector("#settings-nav");
  let lastEnabledVibrancy = readUiPrefs().vibrancy !== "off" ? readUiPrefs().vibrancy : "acrylic";

  const pluginSelectEl = container.querySelector("#settings-plugin-select");
  const pluginFormHostEl = container.querySelector("#settings-plugin-form-host");
  let selectedPluginId = null;
  let mountedPluginId = null;
  let mountedPluginPhase = "";
  let disposeEmbedded = null;
  try { selectedPluginId = localStorage.getItem("settings:last-plugin-id") || null; } catch {}

  const disposePluginPane = () => {
    disposeEmbedded?.();
    disposeEmbedded = null;
    mountedPluginId = null;
    mountedPluginPhase = "";
  };

  function renderPluginSettingsPane(force = false) {
    if (!pluginSelectEl || !pluginFormHostEl || !pluginHost) return;
    const items = pluginSettingsItems(pluginHost);
    if (!items.length) {
      pluginSelectEl.innerHTML = '<option value="">暂无带设置的插件</option>';
      disposePluginPane();
      pluginFormHostEl.innerHTML = '<p class="plugin-message">已安装的插件暂未声明设置项。</p>';
      return;
    }
    if (!items.some((it) => it.id === selectedPluginId)) selectedPluginId = items[0].id;
    const optsHtml = items.map((it) =>
      `<option value="${escapeHtml(it.id)}">${escapeHtml(it.manifest.name)}</option>`
    ).join("");
    if (pluginSelectEl.innerHTML !== optsHtml) pluginSelectEl.innerHTML = optsHtml;
    if (pluginSelectEl.value !== selectedPluginId) pluginSelectEl.value = selectedPluginId;

    const current = items.find((it) => it.id === selectedPluginId);
    if (!force && disposeEmbedded && mountedPluginId === current.id && mountedPluginPhase === current.phase) return;
    disposePluginPane();
    mountedPluginId = current.id;
    mountedPluginPhase = current.phase;
    disposeEmbedded = mountPluginSettings(pluginFormHostEl, current, pluginHost);
  }

  pluginSelectEl?.addEventListener("change", () => {
    selectedPluginId = pluginSelectEl.value;
    try { localStorage.setItem("settings:last-plugin-id", selectedPluginId); } catch {}
    renderPluginSettingsPane(true);
  });

  pluginHost?.subscribe?.(() => {
    const pane = container.querySelector('[data-spane="plugins"]');
    if (pane && !pane.classList.contains("is-hidden")) renderPluginSettingsPane(false);
  });

  new MutationObserver(() => {
    if (container.classList.contains("is-hidden")) disposePluginPane();
  }).observe(container, { attributes: true, attributeFilter: ["class"] });

  function selectSettingsTab(target) {
    for (const btn of navEl.querySelectorAll("[data-stab]")) {
      const active = btn.dataset.stab === target;
      btn.classList.toggle("is-active", active);
      btn.setAttribute("aria-selected", String(active));
    }
    for (const pane of container.querySelectorAll("[data-spane]")) {
      pane.classList.toggle("is-hidden", pane.dataset.spane !== target);
    }
    saveBtn.style.display = target === "core" ? "" : "none";
    resetBtn.style.display = target === "core" ? "" : "none";
    tipEl.textContent = "";
    if (target === "plugins") renderPluginSettingsPane(false);
    else disposePluginPane();
    if (target === "agents") loadAgents();
    if (target === "core") refreshRemote();
  }

  navEl?.addEventListener("click", (e) => {
    const tabBtn = e.target.closest("[data-stab]");
    if (!tabBtn) return;
    selectSettingsTab(tabBtn.dataset.stab);
  });

  const modeToggle = document.getElementById("interface-mode-toggle");
  modeToggle.addEventListener("click", () => {
    updateUiPrefs({ interfaceMode: isProMode() ? "core" : "pro" });
  });

  function syncUiPrefControls(prefs = readUiPrefs()) {
    const pro = prefs.interfaceMode === "pro";
    modeToggle.textContent = pro ? "Pro" : "Core";
    modeToggle.title = pro ? "切换到 Core" : "切换到 Pro";
    modeToggle.setAttribute("aria-checked", String(pro));
    const isVibOn = prefs.vibrancy !== "off";
    if (isVibOn) lastEnabledVibrancy = prefs.vibrancy;
    const detailRow = container.querySelector("#settings-vibrancy-detail-row");
    if (detailRow) detailRow.hidden = !isVibOn;

    const switchMap = {
      vibrancyToggle: isVibOn,
      showChief: prefs.showChief,
      showGalaxiaSidebar: prefs.showGalaxiaSidebar,
      showQuotaDock: prefs.showQuotaDock,
      showTopbarMetrics: prefs.showTopbarMetrics,
    };
    for (const [key, checked] of Object.entries(switchMap)) {
      const sw = container.querySelector(`[data-uipref-switch="${key}"]`);
      if (!sw) continue;
      sw.classList.toggle("is-on", Boolean(checked));
      sw.setAttribute("aria-checked", String(Boolean(checked)));
    }

    for (const host of container.querySelectorAll("[data-font-pref]")) {
      const size = prefs[host.dataset.fontPref];
      host.querySelector("output").textContent = size + " px";
      host.querySelector('[data-step="-1"]').disabled = size <= FONT_MIN;
      host.querySelector('[data-step="1"]').disabled = size >= FONT_MAX;
    }
    const segMap = {
      vibrancyMode: isVibOn ? prefs.vibrancy : lastEnabledVibrancy,
      iconTheme: prefs.iconTheme || "auto",
      interfaceMode: prefs.interfaceMode,
      density: prefs.density,
    };
    for (const [group, activeVal] of Object.entries(segMap)) {
      const host = container.querySelector(`[data-uipref-group="${group}"]`);
      if (!host) continue;
      for (const btn of host.querySelectorAll("[data-uipref-val]")) {
        const active = btn.dataset.uiprefVal === activeVal;
        btn.classList.toggle("is-active", active);
        btn.setAttribute("aria-pressed", String(active));
      }
    }
  }

  for (const sw of container.querySelectorAll("[data-uipref-switch]")) {
    sw.addEventListener("click", () => {
      const key = sw.dataset.uiprefSwitch;
      const cur = readUiPrefs();
      let next;
      if (key === "vibrancyToggle") {
        const turningOn = cur.vibrancy === "off";
        next = updateUiPrefs({ vibrancy: turningOn ? lastEnabledVibrancy : "off" });
        onVibrancyChange?.(next.vibrancy);
      } else {
        next = updateUiPrefs({ [key]: !cur[key] });
      }
    });
  }

  for (const host of container.querySelectorAll("[data-font-pref]")) {
    host.addEventListener("click", (event) => {
      const button = event.target.closest("[data-step]");
      if (!button || button.disabled) return;
      const key = host.dataset.fontPref;
      updateUiPrefs({ [key]: readUiPrefs()[key] + Number(button.dataset.step) });
    });
  }

  for (const host of container.querySelectorAll("[data-uipref-group]")) {
    host.addEventListener("click", (e) => {
      const btn = e.target.closest("[data-uipref-val]");
      if (!btn) return;
      const group = host.dataset.uiprefGroup;
      const val = btn.dataset.uiprefVal;
      let next;
      if (group === "vibrancyMode") {
        lastEnabledVibrancy = val;
        next = updateUiPrefs({ vibrancy: val });
        onVibrancyChange?.(next.vibrancy);
      } else if (group === "iconTheme") {
        next = updateUiPrefs({ iconTheme: val });
        onVibrancyChange?.(next.vibrancy);
      } else {
        next = updateUiPrefs({ [group]: val });
      }
    });
  }
  window.addEventListener("astrism:ui-prefs", event => syncUiPrefControls(event.detail));
  syncUiPrefControls();

  container.querySelector("#settings-reopen-onboarding")?.addEventListener("click", () => {
    container.querySelector("#settings-close-btn")?.click();
    onOpenOnboarding?.();
  });

  async function loadAgents() {
    if (!agentsListEl) return;
    let rows = [];
    try {
      rows = (await api.listAgents()).filter(row => row.installed !== false);
    } catch (err) {
      agentsListEl.innerHTML = `<div class="account-note">读取 Agent 列表失败：${escapeHtml(String(err?.message || err))}</div>`;
      return;
    }
    if (!Array.isArray(rows) || !rows.length) {
      agentsListEl.innerHTML = `<div class="account-note">没有可管理的 Agent</div>`;
      return;
    }
    agentsListEl.innerHTML = rows
      .map((row) => {
        const id = String(row.agent_type || "");
        const name = row.name || id;
        const enabled = row.enabled !== false;
        const available = row.available !== false;
        const modelText = row.configured_model
          ? `配置模型 ${row.configured_model}${row.configured_thinking ? ` · ${row.configured_thinking}` : ""}`
          : "未读取到配置模型";
        const exec = row.executable || "未检测到可执行文件";
        const custom = row.custom === true;
        const iconUrl = agentAvatarUrl(id);
        return `
          <div class="agent-manage-row" data-agent-row="${escapeHtml(id)}">
            <div class="agent-manage-main">
              <div class="agent-manage-title">
                ${iconUrl ? `<img class="agent-avatar-img agent-manage-icon" src="${escapeHtml(iconUrl)}" alt="" />` : ""}
                <strong>${escapeHtml(name)}</strong>
                <span class="tag">${escapeHtml(id)}</span>
                ${custom ? `<span class="tag">自定义</span>` : ""}
                ${available ? "" : `<span class="tag btn-danger">未安装</span>`}
              </div>
              <div class="agent-manage-meta" title="${escapeHtml(`${exec} · ${modelText}`)}">${escapeHtml(exec)} · ${escapeHtml(modelText)}</div>
            </div>
            <div class="agent-manage-actions">
              <label class="agent-manage-toggle">
                <input type="checkbox" data-agent-toggle="${escapeHtml(id)}" ${enabled ? "checked" : ""} />
                <span>${enabled ? "已启用" : "已停用"}</span>
              </label>
              ${custom ? `<button class="btn btn-sm btn-danger" type="button" data-agent-remove="${escapeHtml(id)}">删除</button>` : ""}
            </div>
          </div>`;
      })
      .join("");
  }

  agentsListEl?.addEventListener("click", async (e) => {
    const delBtn = e.target.closest("[data-agent-remove]");
    if (!delBtn) return;
    const agentId = delBtn.dataset.agentRemove;
    delBtn.disabled = true;
    try {
      await api.removeCustomAgent(agentId);
      try { store.config = await api.loadConfig(); } catch {}
      await loadAgents();
      await onSaved?.();
    } catch (err) {
      if (tipEl) {
        tipEl.style.color = "var(--danger)";
        tipEl.textContent = `删除失败: ${String(err?.message || err)}`;
      }
      delBtn.disabled = false;
    }
  });

  const agentNameEl = container.querySelector("#settings-agent-name");
  const agentCmdEl = container.querySelector("#settings-agent-cmd");
  const agentAddBtn = container.querySelector("#settings-agent-add");
  agentAddBtn?.addEventListener("click", async () => {
    const name = String(agentNameEl?.value || "").trim();
    const command = String(agentCmdEl?.value || "").trim();
    if (!name || !command) {
      if (tipEl) {
        tipEl.style.color = "var(--danger)";
        tipEl.textContent = "请填写名称和命令";
      }
      return;
    }
    agentAddBtn.disabled = true;
    try {
      await api.addCustomAgent(name, command);
      if (agentNameEl) agentNameEl.value = "";
      if (agentCmdEl) agentCmdEl.value = "";
      try { store.config = await api.loadConfig(); } catch {}
      await loadAgents();
      await onSaved?.();
    } catch (err) {
      if (tipEl) {
        tipEl.style.color = "var(--danger)";
        tipEl.textContent = `添加失败: ${String(err?.message || err)}`;
      }
    } finally {
      agentAddBtn.disabled = false;
    }
  });

  agentsListEl?.addEventListener("change", async (e) => {
    const input = e.target.closest("[data-agent-toggle]");
    if (!input) return;
    const agentId = input.dataset.agentToggle;
    const enabled = Boolean(input.checked);
    input.disabled = true;
    try {
      const owner = pluginHost?.list().find(item => item.installed && (item.def.agentSpec?.key === agentId || item.def.agent?.id === agentId));
      if (owner) await pluginHost.configure(owner.id, { enabled });
      else await api.setAgentEnabled(agentId, enabled);
      const disabled = new Set(Array.isArray(store.config.agent_disabled) ? store.config.agent_disabled : []);
      if (enabled) disabled.delete(agentId);
      else disabled.add(agentId);
      store.config.agent_disabled = Array.from(disabled);
      try { store.config = await api.loadConfig(); } catch {}
      await onSaved?.();
    } catch (err) {
      input.checked = !enabled;
      if (tipEl) {
        tipEl.style.color = "var(--danger)";
        tipEl.textContent = `切换失败: ${String(err?.message || err)}`;
      }
    } finally {
      input.disabled = false;
      await loadAgents();
    }
  });

  function syncThemeSeg(mode) {
    const cur = THEME_ORDER.includes(mode) ? mode : "auto";
    for (const btn of themeSeg.querySelectorAll("[data-theme-opt]")) {
      btn.classList.toggle("is-active", btn.dataset.themeOpt === cur);
    }
  }

  themeSeg.addEventListener("click", (e) => {
    const btn = e.target.closest("[data-theme-opt]");
    if (!btn) return;
    onThemePick?.(btn.dataset.themeOpt);
  });

  function syncForm(cfg) {
    form.herdr_hc_path.value = cfg.herdr_hc_path || "";
  }

  async function save() {
    const next = { herdr_hc_path: form.herdr_hc_path.value.trim() };
    saveBtn.disabled = true;
    tipEl.textContent = "";
    try {
      await savePartialConfig(api, next);
      tipEl.style.color = "var(--success)";
      tipEl.textContent = "配置已持久化";
      await onSaved();
    } catch (err) {
      tipEl.style.color = "var(--danger)";
      tipEl.innerHTML = escapeHtml(String(err?.message || err));
    } finally {
      saveBtn.disabled = false;
    }
  }

  saveBtn.style.display = "none";
  resetBtn.style.display = "none";
  saveBtn.addEventListener("click", save);
  resetBtn.addEventListener("click", () => {
    syncForm(DEFAULT_CONFIG);
    tipEl.style.color = "var(--text-secondary)";
    tipEl.textContent = "已填入默认值，请点击保存";
  });

  return {
    syncForm,
    syncThemeSeg,
    loadAgents,
    openPluginSettings(id) {
      if (id) {
        const items = pluginSettingsItems(pluginHost);
        if (items.some((it) => it.id === id)) {
          selectedPluginId = id;
          try { localStorage.setItem("settings:last-plugin-id", id); } catch {}
        }
      }
      selectSettingsTab("plugins");
    },
  };
}

function initQuickSearch({ switchView, openHerdrSession, openChief, openGalaxiaRoom, quickEntries, pluginEntries, isGatewayHidden, openUpdater }) {
  const backdrop = document.createElement("div");
  backdrop.className = "hub-search-backdrop is-hidden";
  backdrop.innerHTML = `
    <div class="hub-search-modal" role="dialog" aria-modal="true" aria-label="快速搜索">
      <div class="hub-search-head">
        <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
          <circle cx="11" cy="11" r="7" />
          <line x1="21" y1="21" x2="16.65" y2="16.65" />
        </svg>
        <input class="hub-search-input" id="hub-search-input" type="text" placeholder="搜索对话、文件夹、终端、账号或下载，输入 > 查找命令" aria-label="快速搜索" />
        <span class="hub-search-kbd">Esc</span>
      </div>
      <div class="hub-search-list" id="hub-search-list"></div>
    </div>
  `;
  document.body.appendChild(backdrop);

  const input = backdrop.querySelector("#hub-search-input");
  const listEl = backdrop.querySelector("#hub-search-list");
  let activeIndex = 0;
  let currentEntries = [];
  let prevFocus = null;

  function collectEntries(query) {
    const q = query.trim().toLowerCase();
    const out = quickEntries(query.trim()).map(item => ({...item,run:() => {switchView("herdr"); item.run();}}));
    if (!isGatewayHidden?.() && (!q || q === ">" || "模型网关 gateway providers usage".includes(q.replace(/^>\s*/, "")))) {
      out.push({
        kind: "视图",
        title: "模型网关",
        sub: "提供商配置、模型目录与请求用量统计",
        run: () => switchView("gateway"),
      });
    }
    if (!q || q === ">" || "检查更新 update release ci".includes(q.replace(/^>\s*/, ""))) {
      out.push({
        kind: "系统",
        title: "检查应用更新 (Release / CI)",
        sub: "查看 GitHub Releases 与 CI 构建更新并一键安装",
        run: () => openUpdater?.(),
      });
    }
    if (q.startsWith(">")) return [...out,...pluginEntries(q)];
    const searchBody = q && out.pop();
    out.push(...pluginEntries(q));

    for (const s of store.herdr.sessions) {
      const hay = `${s.title} ${s.agent} ${s.project || ""} ${s.model || ""}`.toLowerCase();
      if (!q || hay.includes(q)) {
        out.push({
          kind: "Herdr 终端",
          title: s.title,
          sub: `${s.agent}${s.project ? ` · ${s.project}` : ""}`,
          run: () => {
            switchView("herdr");
            openHerdrSession(s.id);
          },
        });
      }
    }

    for (const room of store.stella.swarm_rooms || []) {
      if (room.hive?.origin) continue;
      const hay = `${room.title} ${(room.members || []).map((m) => m.display_name).join(" ")}`.toLowerCase();
      if (!q || hay.includes(q)) {
        out.push({
          kind: room.hive ? "旧版协作记录" : "群聊",
          title: room.title,
          sub: `${(room.members || []).length} 位成员 · ${(room.messages || []).length} 条消息`,
          run: () => {
            switchView("herdr");
            openGalaxiaRoom?.(room.id);
          },
        });
      }
    }

    for (const mis of store.stella.missions) {
      const hay = `${mis.goal} ${mis.status}`.toLowerCase();
      if (!q || hay.includes(q)) {
        out.push({
          kind: `${store.stella.chief_name || "Stella"} 调度`,
          title: mis.goal,
          sub: `${mis.status} · ${(mis.steps || []).length} 步`,
          run: () => {
            switchView("herdr");
            openChief?.();
          },
        });
      }
    }

    for (const mem of store.stella.memories) {
      const hay = `${mem.tag} ${mem.content}`.toLowerCase();
      if (!q || hay.includes(q)) {
        out.push({
          kind: "长期记忆",
          title: `[${mem.tag}] ${mem.content.slice(0, 42)}`,
          sub: mem.pinned ? "已置顶" : "长期记忆",
          run: () => {
            switchView("herdr");
            openChief?.();
          },
        });
      }
    }

    if (searchBody) out.splice(Math.min(6,out.length),0,searchBody);
    return out.slice(0, 64);
  }

  function renderList() {
    const q = input.value;
    currentEntries = collectEntries(q);
    if (activeIndex >= currentEntries.length) activeIndex = Math.max(0, currentEntries.length - 1);

    if (!currentEntries.length) {
      listEl.innerHTML = `<div class="empty-state" style="margin:6px;">无匹配结果</div>`;
      return;
    }

    listEl.innerHTML = currentEntries
      .map(
        (entry, idx) => `
      <button type="button" class="hub-search-row ${idx === activeIndex ? "is-active" : ""}" data-search-idx="${idx}">
        <span class="hub-search-row-main">
          <span class="hub-search-title">${renderHighlightedMatch(entry.title, q)}</span>
          <span class="hub-search-sub">${renderHighlightedMatch(entry.sub, q)}</span>
        </span>
        <span class="tag">${escapeHtml(entry.kind)}</span>
      </button>`
      )
      .join("");
    listEl.querySelector(".is-active")?.scrollIntoView({block:"nearest"});
  }

  function open(commands = false) {
    input.value = commands ? ">" : "";
    prevFocus = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    activeIndex = 0;
    backdrop.classList.remove("is-hidden");
    renderList();
    requestAnimationFrame(() => {
      input.focus();
      if (commands) input.setSelectionRange(1,1);
      else input.select();
    });
  }

  function close() {
    if (backdrop.classList.contains("is-hidden")) return;
    backdrop.classList.add("is-hidden");
    if (prevFocus && document.contains(prevFocus)) prevFocus.focus({ preventScroll: true });
    prevFocus = null;
  }

  function runSelected() {
    const item = currentEntries[activeIndex];
    if (!item) return;
    close();
    item.run();
  }

  input.addEventListener("input", () => {
    activeIndex = 0;
    renderList();
  });

  input.addEventListener("keydown", (e) => {
    if (e.isComposing || e.keyCode === 229) return;
    if (e.key === "ArrowDown") {
      e.preventDefault();
      if (currentEntries.length) {
        activeIndex = (activeIndex + 1) % currentEntries.length;
        renderList();
      }
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      if (currentEntries.length) {
        activeIndex = (activeIndex - 1 + currentEntries.length) % currentEntries.length;
        renderList();
      }
    } else if (e.key === "Enter") {
      e.preventDefault();
      runSelected();
    } else if (e.key === "Escape") {
      e.preventDefault();
      close();
    }
  });

  listEl.addEventListener("click", (e) => {
    const btn = e.target.closest("[data-search-idx]");
    if (!btn) return;
    activeIndex = Number(btn.dataset.searchIdx);
    runSelected();
  });

  backdrop.addEventListener("click", (e) => {
    if (e.target === backdrop) close();
  });

  window.addEventListener("keydown", (e) => {
    if (e.defaultPrevented || e.isComposing || e.altKey || document.querySelector('dialog[open],.hub-modal-backdrop:not(.is-hidden)')) return;
    const commandMenu = e.shiftKey && e.key.toLowerCase() === "p";
    if ((e.ctrlKey || e.metaKey) && (e.key.toLowerCase() === "k" || commandMenu)) {
      e.preventDefault();
      if (backdrop.classList.contains("is-hidden")) open(commandMenu);
      else close();
    }
  });

  return { open, close };
}

function updateTopBar() {
  const topAgentEl = document.getElementById("top-agent-count");
  const termAgents = (store.herdr.sessions || []).filter((s) => !isShellSession(s));
  const chatAgents = (store.herdr.agentSessions || []).filter((s) => s && s.agent && !isShellSession(s));
  const galaxiaWorking = (store.stella?.swarm_rooms || []).reduce(
    (sum, r) => sum + (r.members || []).filter((m) => m.status === "working").length,
    0
  );
  const activeTerm = termAgents.filter(
    (s) =>
      s.is_live ||
      ["running", "active", "working", "busy", "prompting", "connected"].includes(String(s.status).toLowerCase())
  ).length;
  const activeChat = chatAgents.filter((s) =>
    ["running", "active", "working", "busy", "prompting"].includes(String(s.status).toLowerCase())
  ).length;
  const totalCount = termAgents.length + chatAgents.length;
  const activeTotal = activeTerm + activeChat + galaxiaWorking;
  if (store.herdr.error && totalCount === 0) {
    topAgentEl.textContent = "离线";
  } else if (store.herdr.failedChecks && totalCount === 0) {
    topAgentEl.textContent = "重连中";
  } else if (store.herdr.online || totalCount > 0 || activeTotal > 0) {
    topAgentEl.textContent = store.herdr.terminalError && totalCount === 0 ? "待更新" : `${activeTotal}/${Math.max(totalCount, activeTotal)}`;
  } else {
    topAgentEl.textContent = "连接中";
  }

}

async function bootstrap() {
  if (!isTauriEnv()) {
    const mockBadge = document.getElementById("mock-badge");
    mockBadge.classList.remove("is-hidden");
    mockBadge.style.display = "inline-flex";
  }

  try {
    store.config = await api.loadConfig();
    writeLocalConfig(store.config);
  } catch {
    // Keep defaults if config load fails
  }

  const views = {
    trace: document.getElementById("view-trace"),
    bridge: document.getElementById("view-bridge"),
    herdr: document.getElementById("view-herdr"),
    gateway: document.getElementById("view-gateway"),
    plugins: document.getElementById("view-plugins"),
    settings: document.getElementById("view-settings"),
  };
  const gatewayService = initModelGateway(() =>
    switchView(gatewayService.settings?.magpieEnabled ? (Object.hasOwn(views, "magpie") ? "magpie" : "plugins") : "gateway")
  );
  let gatewayPage, trace, bridge;
  installHeadPortraits();
  let plugins;
  const herdrCtrl = initHerdrView(views.herdr, {
    pluginHost: () => plugins,
    openPlugins: id=>switchView("plugins",id),
    openSettings: () => switchView("settings"),
  });
  function showGalaxia() {
    switchView("herdr");
    herdrCtrl.openGalaxiaPanel();
  }
  plugins=createPluginHost({
    views,switchView,galaxia:showGalaxia,
    stella:()=>{switchView("herdr");herdrCtrl.openChief();},
    swarmRooms:()=>{switchView("herdr");herdrCtrl.openNewGalaxiaRoom?.();},
    focusWindow:()=>api.focusWindow(),
    newChat:agent=>{switchView("herdr");herdrCtrl.switchToNewChat(agent);},
  });
  const pluginPanel=initPluginPanel(views.plugins,plugins);
  // An optional extension can load slowly or fail. Start the rest of the
  // workspace immediately, and let plugins publish their services when ready.
  void plugins.start().catch((error) => console.warn("插件加载失败", error));

  const themeBtn = document.getElementById("btn-theme-toggle");
  const systemDarkQuery =
    typeof matchMedia === "function" ? matchMedia("(prefers-color-scheme: dark)") : null;

  function currentTheme() {
    return isProMode() ? readUiPrefs().proTheme : store.config.theme || "auto";
  }

  function applyTheme(mode) {
    const resolved = THEME_ORDER.includes(mode) ? mode : "auto";
    document.documentElement.dataset.theme = resolved;
    const isDark = resolved === "dark" || (resolved === "auto" && Boolean(systemDarkQuery?.matches));
    const prefs = readUiPrefs();
    const iconDark =
      prefs.iconTheme === "dark" ? true : prefs.iconTheme === "light" ? false : isDark;
    api.setNativeTheme(isDark, prefs.vibrancy, iconDark);
    plugins.emit("theme",{mode:resolved,dark:isDark});
    const meta = THEME_META[resolved] || THEME_META.auto;
    themeBtn.innerHTML = meta.svg;
    themeBtn.title = meta.label;
    themeBtn.setAttribute("aria-label", meta.label);
    settingsCtrl?.syncThemeSeg?.(resolved);
  }

  async function setThemePreference(mode) {
    const next = THEME_ORDER.includes(mode) ? mode : "auto";
    if (isProMode()) {
      updateUiPrefs({ proTheme: next });
      return;
    }
    applyTheme(next);
    await savePartialConfig(api, { theme: next }).catch(() => {});
  }

  function launchOnboarding() {
    openOnboardingWizard({
      getTheme: currentTheme,
      setTheme: (mode) => setThemePreference(mode),
      getVibrancy: () => readUiPrefs().vibrancy || "acrylic",
      setVibrancy: (vib) => {
        const next = updateUiPrefs({ vibrancy: vib });
        applyTheme(currentTheme());
        return next;
      },
      plugins,
      onAddProject: (dir) => {
        if (dir) {
          switchView("herdr");
          herdrCtrl.openProject?.(dir);
        }
      },
      onFinish: () => {
        void refreshAll();
      },
    });
  }

  const settingsCtrl = initSettingsView(
    views.settings,
    refreshAll,
    setThemePreference,
    () => applyTheme(currentTheme()),
    launchOnboarding,
    plugins
  );
  const appUpdater = initAppUpdater({
    topbarBtn: document.getElementById("btn-app-update"),
    settingsHost: views.settings.querySelector("#settings-updater-host"),
  });
  window.addEventListener("astrism:open-settings-plugin", (e) => {
    if (views.settings.classList.contains("is-hidden")) switchView("settings");
    settingsCtrl.openPluginSettings?.(e.detail?.id);
  });
  settingsCtrl.syncForm(store.config);
  applyTheme(currentTheme());
  window.addEventListener("astrism:ui-prefs", () => {
    const theme = currentTheme();
    if (document.documentElement.dataset.theme !== theme) applyTheme(theme);
  });

  systemDarkQuery?.addEventListener("change", () => {
    if (currentTheme() === "auto") {
      applyTheme("auto");
    }
  });

  themeBtn.addEventListener("click", () => {
    const cur = currentTheme();
    const next = THEME_ORDER[(THEME_ORDER.indexOf(cur) + 1) % THEME_ORDER.length];
    setThemePreference(next);
  });

  subscribeStore((topic) => {
    if (topic === "config") {
      settingsCtrl.syncForm(store.config);
      applyTheme(currentTheme());
    }
    updateTopBar();
  });

  views.settings.querySelector("[data-manage-plugins]").onclick = () => {
    closeSettingsModal();
    switchView("plugins");
  };

  let lastMainView = "herdr";
  const proViews = new Set(Array.from(document.querySelectorAll(".rail-btn[data-pro-only]"), btn => btn.dataset.view));
  const gatewayRailBtn = document.querySelector('.rail-btn[data-view="gateway"]');
  function syncGatewayVisibility() {
    const hidden = Boolean(gatewayService.settings?.magpieEnabled);
    if (gatewayRailBtn) {
      gatewayRailBtn.hidden = hidden;
      gatewayRailBtn.classList.toggle("is-hidden", hidden);
    }
    if (hidden) {
      const fallback = Object.hasOwn(views, "magpie") ? "magpie" : "herdr";
      if (lastMainView === "gateway") lastMainView = fallback;
      if (store.activeView === "gateway") switchView(fallback);
    }
  }
  gatewayService.subscribe(syncGatewayVisibility);
  syncGatewayVisibility();
  window.addEventListener("astrism:ui-prefs", () => {
    if (!isProMode() && proViews.has(store.activeView)) switchView("herdr");
  });
  function closeSettingsModal() {
    if (views.settings.classList.contains("is-hidden")) return;
    views.settings.classList.add("is-hidden");
    if (!isProMode() && proViews.has(lastMainView)) return switchView("herdr");
    store.activeView = lastMainView;
    for (const btn of document.querySelectorAll(".rail-btn[data-view]")) {
      btn.classList.toggle("is-active", btn.dataset.view === lastMainView);
    }
  }

  views.settings.addEventListener("click", (e) => {
    if (e.target === views.settings || e.target.closest("#settings-close-btn")) {
      closeSettingsModal();
    }
  });
  document.addEventListener("keydown", (e) => {
    if (e.key === "Escape" && !views.settings.classList.contains("is-hidden")) {
      closeSettingsModal();
    }
  });

  function switchView(name,id) {
    if (name === "gateway" && gatewayService.settings?.magpieEnabled) {
      name = Object.hasOwn(views, "magpie") ? "magpie" : "herdr";
    }
    if (!isProMode() && proViews.has(name)) name = "herdr";
    if (!Object.hasOwn(views,name)) name="plugins";
    if (name === "settings") {
      if (!views.settings.classList.contains("is-hidden")) {
        closeSettingsModal();
        return;
      }
      views.settings.classList.remove("is-hidden");
      store.activeView = "settings";
      plugins.emit("view", "settings");
      for (const btn of document.querySelectorAll(".rail-btn[data-view]")) {
        btn.classList.toggle("is-active", btn.dataset.view === "settings");
      }
      settingsCtrl?.loadAgents?.();
      return;
    }
    lastMainView = name;
    views.settings.classList.add("is-hidden");
    store.activeView = name;
    plugins.emit("view",name);
    if (name==="plugins") pluginPanel.show(id);
    if (name === "gateway") {
      gatewayPage ??= mountModelGatewayPage(views.gateway, { openMagpie: () => switchView("magpie") });
      gatewayPage.refresh();
    }
    if (name === "trace") (trace ??= initTrace(views.trace)).show(); else trace?.hide();
    if (name === "bridge") (bridge ??= initBridge(views.bridge)).show(); else bridge?.hide();
    for (const [key, el] of Object.entries(views)) {
      if (key === "settings") continue;
      el.classList.toggle("is-hidden", key !== name);
    }
    for (const btn of document.querySelectorAll(".rail-btn[data-view]")) {
      btn.classList.toggle("is-active", btn.dataset.view === name);
    }
    if (name === "herdr") herdrCtrl.renderConversation();
  }

  const quickSearch = initQuickSearch({
    switchView,
    openHerdrSession: (sid) => herdrCtrl.selectSession(sid),
    quickEntries: herdrCtrl.quickEntries,
    pluginEntries: plugins.search,
    openChief: () => herdrCtrl.openChief(),
    openGalaxiaRoom: (rid) => herdrCtrl.openGalaxiaRoom(rid),
    isGatewayHidden: () => Boolean(gatewayService.settings?.magpieEnabled),
    openUpdater: () => {
      appUpdater.openModal();
      void appUpdater.check({ openModalOnUpdate: true });
    },
  });
  document.addEventListener("click", (e) => {
    if (e.target.closest("[data-quick-search]")) quickSearch.open();
  });

  const maxBtn = document.getElementById("btn-win-max");
  const topbarActions = document.querySelector(".topbar-actions");
  function applyWindowState(ws) {
    if (!ws) return;
    store.ui.maximized = Boolean(ws.maximized);
    store.ui.focused = ws.focused !== false;
    maxBtn.dataset.maximized = store.ui.maximized ? "true" : "false";
    topbarActions.dataset.focused = store.ui.focused ? "true" : "false";
  }
  api.getWindowState().then(applyWindowState);
  void api.listen("hub-window-state", ({ payload }) => applyWindowState(payload)).catch(console.warn);

  let currentAppInfo = { name: "Astrism", version: "0.1.0", os: "windows", arch: "x86_64", debug: false };
  api.getAppInfo().then((info) => {
    if (!info) return;
    currentAppInfo = info;
    const ver = `v${info.version || "0.1.0"}`;
    const envSummary = `${info.name || "Astrism"} ${ver} · ${info.os || "unknown"}/${info.arch || "unknown"}${info.debug ? " (dev)" : ""}`;
    const topBadge = document.getElementById("app-version-badge");
    if (topBadge) topBadge.textContent = ver;
    const brandMark = document.getElementById("brand-mark");
    if (brandMark) brandMark.title = envSummary;
    const aboutVer = document.getElementById("settings-about-version");
    if (aboutVer) aboutVer.textContent = ver;
    const aboutMeta = document.getElementById("settings-about-meta");
    if (aboutMeta) aboutMeta.textContent = `${info.os || "unknown"}/${info.arch || "unknown"}${info.debug ? " · dev build" : " · release"}`;
  });
  document.getElementById("settings-copy-about")?.addEventListener("click", async (e) => {
    const btn = e.currentTarget;
    const text = `${currentAppInfo.name} v${currentAppInfo.version} (${currentAppInfo.os}/${currentAppInfo.arch}${currentAppInfo.debug ? ", dev" : ""})`;
    try {
      await api.copyText(text);
      const prev = btn.textContent;
      btn.textContent = "已复制";
      setTimeout(() => { btn.textContent = prev; }, 1400);
    } catch {
      // ignore clipboard errors
    }
  });

  document.querySelector(".rail").addEventListener("click", (e) => {
    if (e.target.closest("[data-open-galaxia]")) {
      showGalaxia();
      return;
    }
    const btn = e.target.closest(".rail-btn[data-view]");
    if (!btn) return;
    switchView(btn.dataset.view);
  });

  const refreshBtn = document.getElementById("btn-refresh-all");
  let refreshCount = 0;
  async function refreshAll() {
    refreshCount += 1;
    refreshBtn.classList.add("is-spinning");
    try {
      await Promise.allSettled([
        () => herdrCtrl.refresh(),
        () => gatewayService.refresh(),
        () => plugins.refreshAll(),
      ].map(run => Promise.resolve().then(run)));
    } finally {
      if (--refreshCount === 0) refreshBtn.classList.remove("is-spinning");
    }
  }

  refreshBtn.addEventListener("click", refreshAll);
  document.getElementById("btn-win-min").addEventListener("click", () => api.windowMinimize());
  document.getElementById("btn-win-max").addEventListener("click", () => api.windowToggleMaximize());
  document.getElementById("btn-win-close").addEventListener("click", () => api.windowCloseToTray());

  // Each service schedules its next poll only after the previous one settles.
  // A generation invalidates callbacks from before the window was hidden.
  const pollJobs = [
    { delay: () => 5000, run: () => herdrCtrl.refresh({ automatic: true }) },
  ];
  const pollTimers = new Map();
  const runningPolls = new Set();
  let pollingVisible = null;
  let pollGeneration = 0;

  function schedulePoll(job, generation) {
    if (!pollingVisible || generation !== pollGeneration) return;
    const timer = setTimeout(async () => {
      if (!pollingVisible || generation !== pollGeneration) return;
      pollTimers.delete(job);
      if (!runningPolls.has(job)) {
        runningPolls.add(job);
        try {
          await job.run();
        } catch (error) {
          console.warn("Panel background refresh failed", error);
        } finally {
          runningPolls.delete(job);
        }
      }
      schedulePoll(job, generation);
    }, job.delay());
    pollTimers.set(job, timer);
  }

  async function syncPollers() {
    const visible = store.windowVisible && !document.hidden;
    if (visible === pollingVisible) return;
    pollingVisible = visible;
    plugins.setVisible(visible);
    const generation = ++pollGeneration;
    for (const timer of pollTimers.values()) clearTimeout(timer);
    pollTimers.clear();
    if (!visible) return;
    await refreshAll();
    for (const job of pollJobs) schedulePoll(job, generation);
  }

  await api.listen("hub-window-visibility", ({ payload }) => {
    store.windowVisible = Boolean(payload);
    void syncPollers();
  });
  document.addEventListener("visibilitychange", () => void syncPollers());
  void syncPollers();
  if (!hasCompletedOnboarding()) {
    launchOnboarding();
  }
}

bootstrap();
