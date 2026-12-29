// First-run Onboarding Wizard for Astrism
import { api } from "../api.js";
import { DEFAULT_CHIEF_AVATAR, escapeHtml as esc, store } from "../store.js";
import { agentSvg, agentDisplayName } from "./herdr-agents.js";

const DONE_KEY = "astrism.onboardingDone";

const FEATURE_MODULES = [
  {
    id: "lumen",
    name: "Lumen 状态与轨迹",
    desc: "项目/会话双层状态、需求账本防覆盖、Git Commit / 对话总结时间线与 Active work 锚点。",
  },
  {
    id: "mirage",
    name: "Mirage 长期记忆",
    desc: "跨会话记忆检索、事件/保存时间锚点与三层睡眠整理（干跑预览、溯源与零丢失校验）。",
  },
  {
    id: "galaxia",
    name: "Galaxia 星图与分光",
    desc: "三级星图可视化、并行色散委派（Dispersion）、失速监控与项目绑定统筹群聊。",
  },
  {
    id: "iris",
    name: "Iris 实时可视化",
    desc: "交互式组件沙箱与项目功能调用图。",
  },
  {
    id: "spark",
    name: "Spark 输入预测",
    desc: "基于 Lumen 与精简上下文的下一句轻量补全预测。",
  },
];

export function hasCompletedOnboarding() {
  try {
    return localStorage.getItem(DONE_KEY) === "1";
  } catch {
    return false;
  }
}

export function markOnboardingDone() {
  try {
    localStorage.setItem(DONE_KEY, "1");
  } catch {
    /* ignore storage errors */
  }
}

export function openOnboardingWizard({
  getTheme = () => store.config?.theme || "auto",
  setTheme = () => {},
  getVibrancy = () => "acrylic",
  setVibrancy = () => {},
  plugins = null,
  onAddProject = null,
  onFinish = null,
} = {}) {
  const existing = document.querySelector(".onb-backdrop");
  if (existing) return;

  let step = 0;
  const totalSteps = 4;
  let scanning = true;
  let agents = [];
  let scanError = "";
  let pickedFolder = "";
  let folderError = "";

  const backdrop = document.createElement("div");
  backdrop.className = "onb-backdrop";
  backdrop.innerHTML = `
    <div class="onb-modal" role="dialog" aria-modal="true" aria-labelledby="onb-title">
      <header class="onb-head">
        <div class="onb-brand">
          <img class="onb-brand-avatar" src="${esc(store.stella?.chief_avatar || DEFAULT_CHIEF_AVATAR)}" alt="" />
          <div>
            <h2 id="onb-title">欢迎来到 Astrism</h2>
            <p class="onb-subtitle">本地优先的多 Agent 桌面工作区 · 1 分钟完成初始化</p>
          </div>
        </div>
        <button type="button" class="onb-close" data-onb-skip aria-label="跳过引导" title="跳过引导 (Esc)">×</button>
      </header>
      <div class="onb-stepper" data-onb-stepper></div>
      <div class="onb-body" data-onb-body></div>
      <footer class="onb-foot">
        <button type="button" class="btn btn-sm" data-onb-skip>跳过引导</button>
        <div class="onb-foot-right">
          <button type="button" class="btn btn-sm" data-onb-prev hidden>上一步</button>
          <button type="button" class="btn btn-sm btn-primary" data-onb-next>下一步</button>
        </div>
      </footer>
    </div>
  `;

  const stepperEl = backdrop.querySelector("[data-onb-stepper]");
  const bodyEl = backdrop.querySelector("[data-onb-body]");
  const prevBtn = backdrop.querySelector("[data-onb-prev]");
  const nextBtn = backdrop.querySelector("[data-onb-next]");

  function close(completed = true) {
    if (completed) markOnboardingDone();
    document.removeEventListener("keydown", onKeyDown, true);
    backdrop.remove();
    if (completed) onFinish?.(pickedFolder);
  }

  function onKeyDown(e) {
    if (e.key === "Escape") {
      e.preventDefault();
      close(true);
    }
  }

  function isPluginEnabled(id) {
    if (plugins && typeof plugins.isEnabled === "function") {
      return Boolean(plugins.isEnabled(id));
    }
    const disabled = store.config?.plugins?.disabled_plugins || [];
    return !disabled.includes(id);
  }

  async function togglePlugin(id) {
    const next = !isPluginEnabled(id);
    if (plugins && typeof plugins.setEnabled === "function") {
      await plugins.setEnabled(id, next).catch(() => {});
    }
    render();
  }

  async function scanAgents() {
    scanning = true;
    scanError = "";
    render();
    try {
      const res = await api.listAgents();
      agents = Array.isArray(res) ? res : Array.isArray(res?.agents) ? res.agents : [];
    } catch (err) {
      scanError = String(err?.message || err || "检测本地代理失败");
      agents = [];
    } finally {
      scanning = false;
      if (backdrop.isConnected) render();
    }
  }

  function renderStepper() {
    const titles = ["检测代理", "外观材质", "核心插件", "首个项目"];
    stepperEl.innerHTML = titles
      .map(
        (label, idx) => `
        <button type="button" class="onb-step${idx === step ? " is-active" : idx < step ? " is-done" : ""}" data-onb-goto="${idx}">
          <span class="onb-step-num">${idx < step ? "✓" : idx + 1}</span>
          <span class="onb-step-label">${esc(label)}</span>
        </button>`
      )
      .join("");
  }

  function renderStep0() {
    const readyCount = agents.filter((a) => a.installed || a.available || a.path).length;
    const cardsHtml = scanning
      ? `<div class="onb-loading">正在扫描本机已安装的 Agent CLI（自动读取最新 Windows PATH）…</div>`
      : agents.length
        ? `<div class="onb-agent-grid">${agents
            .slice(0, 8)
            .map((a) => {
              const key = a.agent_type || a.key || a.id || "agent";
              const name = a.name || agentDisplayName(key);
              const ok = Boolean(a.installed || a.available || a.path);
              return `<div class="onb-agent-card${ok ? " is-ready" : ""}">
                <span class="onb-agent-icon">${agentSvg(key)}</span>
                <div class="onb-agent-info">
                  <strong>${esc(name)}</strong>
                  <small>${esc(ok ? (a.version || "已检测到本地 CLI") : "未检测到（可稍后安装）")}</small>
                </div>
                <span class="onb-pill ${ok ? "is-ok" : ""}">${ok ? "就绪" : "未安装"}</span>
              </div>`;
            })
            .join("")}</div>`
        : `<div class="onb-empty">${esc(scanError || "暂未检测到本地 Agent CLI，安装后点击重新扫描即可自动识别。")}</div>`;

    return `
      <div class="onb-section-head">
        <div>
          <h3>1. 本地 Agent 环境自检</h3>
          <p>Astrism 会自动对接本机已安装的 CLI 代理（Claude、Codex、Antigravity、Pi、OMP 等）。${!scanning && agents.length ? `已检测到 <strong>${readyCount}</strong> 个可用代理。` : ""}</p>
        </div>
        <button type="button" class="btn btn-sm" data-onb-rescan ${scanning ? "disabled" : ""}>${scanning ? "扫描中…" : "重新扫描"}</button>
      </div>
      ${cardsHtml}
    `;
  }

  function renderStep1() {
    const theme = getTheme();
    const vib = getVibrancy();
    const themes = [
      { id: "light", title: "浅色", desc: "清透日光与白金星图" },
      { id: "dark", title: "深色", desc: "夜空星图与低眩光表面" },
      { id: "auto", title: "跟随系统", desc: "自动同步 Windows 主题" },
    ];
    const vibes = [
      { id: "acrylic-light", label: "轻透" },
      { id: "acrylic", label: "标准" },
      { id: "acrylic-strong", label: "浓雾" },
      { id: "mica", label: "Mica" },
      { id: "off", label: "纯色" },
    ];
    return `
      <div class="onb-section-head">
        <div>
          <h3>2. 外观主题与窗口材质</h3>
          <p>选择你喜欢的明暗主题与 Windows 11 毛玻璃材质，切换会实时生效。</p>
        </div>
      </div>
      <div class="onb-theme-grid">
        ${themes
          .map(
            (t) => `<button type="button" class="onb-choice-card${theme === t.id ? " is-selected" : ""}" data-onb-theme="${t.id}">
              <strong>${esc(t.title)}</strong>
              <small>${esc(t.desc)}</small>
            </button>`
          )
          .join("")}
      </div>
      <div class="onb-subrow">
        <div>
          <strong>窗口材质</strong>
          <small>支持 Acrylic 亚克力与原生 Mica 云母效果</small>
        </div>
        <div class="theme-segmented" role="group" aria-label="窗口材质">
          ${vibes
            .map(
              (v) =>
                `<button type="button" class="theme-seg-btn${vib === v.id ? " is-active" : ""}" aria-pressed="${vib === v.id}" data-onb-vib="${v.id}">${esc(v.label)}</button>`
            )
            .join("")}
        </div>
      </div>
    `;
  }

  function renderStep2() {
    return `
      <div class="onb-section-head">
        <div>
          <h3>3. 启用核心智能模块</h3>
          <p>按需开关内置插件，后续随时可在左下角「插件」抽屉中调整详细参数与模型。</p>
        </div>
      </div>
      <div class="onb-module-list">
        ${FEATURE_MODULES.map((m) => {
          const on = isPluginEnabled(m.id);
          return `<div class="onb-module-row">
            <div class="onb-module-meta">
              <strong>${esc(m.name)}</strong>
              <small>${esc(m.desc)}</small>
            </div>
            <button type="button" class="dsh-switch${on ? " is-on" : ""}" role="switch" aria-checked="${on}" data-onb-plugin="${m.id}" aria-label="${esc(m.name)}">
              <span class="dsh-switch-thumb"></span>
            </button>
          </div>`;
        }).join("")}
      </div>
    `;
  }

  function renderStep3() {
    return `
      <div class="onb-section-head">
        <div>
          <h3>4. 添加首个项目文件夹</h3>
          <p>绑定一个本地代码仓库或工作目录，立刻开启 Project Hub（星图 + Lumen<span data-pro-only> + Worktree</span> + 项目统筹群聊）。</p>
        </div>
      </div>
      <div class="onb-folder-box">
        <div class="onb-folder-status">
          ${
            pickedFolder
              ? `<span class="onb-pill is-ok">已选择</span><code class="onb-folder-path" title="${esc(pickedFolder)}">${esc(pickedFolder)}</code>`
              : `<span class="onb-folder-placeholder">尚未选择项目文件夹（也可以先跳过，随时点击侧栏「+」添加）</span>`
          }
        </div>
        <div class="onb-folder-actions">
          <button type="button" class="btn btn-sm btn-primary" data-onb-pick-folder>${pickedFolder ? "重新选择文件夹" : "选择项目文件夹…"}</button>
          ${pickedFolder ? `<button type="button" class="btn btn-sm" data-onb-clear-folder>清除</button>` : ""}
        </div>
        ${folderError ? `<div class="onb-error">${esc(folderError)}</div>` : ""}
      </div>
      <div class="onb-tips">
        <span>快捷键提示：<code>Ctrl + K</code> 打开全局命令面板 · <code>Esc</code> 快速关闭右侧停靠抽屉</span>
      </div>
    `;
  }

  function render() {
    renderStepper();
    bodyEl.innerHTML =
      step === 0 ? renderStep0() : step === 1 ? renderStep1() : step === 2 ? renderStep2() : renderStep3();
    prevBtn.hidden = step === 0;
    nextBtn.textContent = step === totalSteps - 1 ? "开始使用 Astrism" : "下一步";
  }

  backdrop.addEventListener("click", async (e) => {
    if (e.target === backdrop) {
      close(true);
      return;
    }
    if (e.target.closest("[data-onb-skip]")) {
      close(true);
      return;
    }
    const goto = e.target.closest("[data-onb-goto]");
    if (goto) {
      step = Number(goto.dataset.onbGoto) || 0;
      render();
      return;
    }
    if (e.target.closest("[data-onb-prev]")) {
      if (step > 0) {
        step -= 1;
        render();
      }
      return;
    }
    if (e.target.closest("[data-onb-next]")) {
      if (step < totalSteps - 1) {
        step += 1;
        render();
      } else {
        if (pickedFolder) onAddProject?.(pickedFolder);
        close(true);
      }
      return;
    }
    if (e.target.closest("[data-onb-rescan]")) {
      void scanAgents();
      return;
    }
    const themeBtn = e.target.closest("[data-onb-theme]");
    if (themeBtn) {
      await setTheme(themeBtn.dataset.onbTheme);
      render();
      return;
    }
    const vibBtn = e.target.closest("[data-onb-vib]");
    if (vibBtn) {
      setVibrancy(vibBtn.dataset.onbVib);
      render();
      return;
    }
    const pluginBtn = e.target.closest("[data-onb-plugin]");
    if (pluginBtn) {
      await togglePlugin(pluginBtn.dataset.onbPlugin);
      return;
    }
    if (e.target.closest("[data-onb-pick-folder]")) {
      folderError = "";
      try {
        const picked = await api.pickFolder(pickedFolder || null);
        if (picked) pickedFolder = String(picked).trim();
      } catch (err) {
        folderError = String(err?.message || err || "选择文件夹失败");
      }
      render();
      return;
    }
    if (e.target.closest("[data-onb-clear-folder]")) {
      pickedFolder = "";
      folderError = "";
      render();
    }
  });

  document.addEventListener("keydown", onKeyDown, true);
  document.body.appendChild(backdrop);
  render();
  void scanAgents();
}
