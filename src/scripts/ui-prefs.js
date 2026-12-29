const STORAGE_KEY = "astrism.uiPrefs";

export const DEFAULT_UI_PREFS = {
  interfaceMode: "core",
  proTheme: "dark",
  vibrancy: "acrylic", // off | acrylic-light | acrylic | acrylic-strong | mica
  iconTheme: "light",  // light | dark | auto
  showChief: false,    // 默认关闭侧栏「Stella」入口
  showGalaxiaSidebar: true,
  showQuotaDock: true,
  showTopbarMetrics: true,
  density: "comfortable", // comfortable | compact
  chatFontSize: 14,
  composerFontSize: 14,
};

const VALID_VIBRANCY = new Set(["off", "acrylic-light", "acrylic", "acrylic-strong", "mica"]);
const VALID_ICON_THEME = new Set(["auto", "dark", "light"]);
const VALID_DENSITY = new Set(["comfortable", "compact"]);
export const FONT_MIN = 12;
export const FONT_MAX = 24;
function fontSize(value, fallback) {
  const px = Number(value);
  return Number.isInteger(px) && px >= FONT_MIN && px <= FONT_MAX ? px : fallback;
}

export function readUiPrefs() {
  try {
    const raw = localStorage.getItem(STORAGE_KEY);
    if (raw) {
      const p = JSON.parse(raw);
      return {
        interfaceMode: p?.interfaceMode === "pro" ? "pro" : "core",
        proTheme: ["light", "dark", "auto"].includes(p?.proTheme) ? p.proTheme : DEFAULT_UI_PREFS.proTheme,
        vibrancy: VALID_VIBRANCY.has(p?.vibrancy) ? p.vibrancy : DEFAULT_UI_PREFS.vibrancy,
        iconTheme: VALID_ICON_THEME.has(p?.iconTheme) ? p.iconTheme : DEFAULT_UI_PREFS.iconTheme,
        showChief: typeof p?.showChief === "boolean" ? p.showChief : DEFAULT_UI_PREFS.showChief,
        showGalaxiaSidebar: typeof p?.showGalaxiaSidebar === "boolean" ? p.showGalaxiaSidebar : DEFAULT_UI_PREFS.showGalaxiaSidebar,
        showQuotaDock: typeof p?.showQuotaDock === "boolean" ? p.showQuotaDock : DEFAULT_UI_PREFS.showQuotaDock,
        showTopbarMetrics: typeof p?.showTopbarMetrics === "boolean" ? p.showTopbarMetrics : DEFAULT_UI_PREFS.showTopbarMetrics,
        density: VALID_DENSITY.has(p?.density) ? p.density : DEFAULT_UI_PREFS.density,
        chatFontSize: fontSize(p?.chatFontSize, DEFAULT_UI_PREFS.chatFontSize),
        composerFontSize: fontSize(p?.composerFontSize, DEFAULT_UI_PREFS.composerFontSize),
      };
    }
  } catch {}
  return { ...DEFAULT_UI_PREFS };
}

export function isProMode() {
  return document.documentElement.dataset.interfaceMode === "pro";
}

export function applyUiPrefsToDocument(prefs = readUiPrefs()) {
  const root = document.documentElement;
  root.dataset.interfaceMode = prefs.interfaceMode;
  root.dataset.vibrancy = prefs.vibrancy;
  root.dataset.iconTheme = prefs.iconTheme;
  root.dataset.density = prefs.density;
  root.dataset.hideTopbarMetrics = prefs.showTopbarMetrics ? "false" : "true";
  root.dataset.hideChief = prefs.showChief ? "false" : "true";
  root.dataset.hideGalaxiaSidebar = prefs.showGalaxiaSidebar ? "false" : "true";
  root.dataset.hideQuotaDock = prefs.showQuotaDock ? "false" : "true";
  root.style.setProperty("--composer-font-size", `${prefs.composerFontSize || 14}px`);
  root.style.setProperty("--chat-font-size", `${prefs.chatFontSize || 14}px`);
}

export function updateUiPrefs(patch) {
  const next = { ...readUiPrefs(), ...patch };
  if (next.interfaceMode !== "pro") next.interfaceMode = "core";
  if (!VALID_VIBRANCY.has(next.vibrancy)) next.vibrancy = DEFAULT_UI_PREFS.vibrancy;
  if (!VALID_ICON_THEME.has(next.iconTheme)) next.iconTheme = DEFAULT_UI_PREFS.iconTheme;
  if (!VALID_DENSITY.has(next.density)) next.density = DEFAULT_UI_PREFS.density;
  for (const key of ["chatFontSize", "composerFontSize"]) {
    next[key] = fontSize(next[key], DEFAULT_UI_PREFS[key]);
  }
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(next));
  } catch {}
  applyUiPrefsToDocument(next);
  window.dispatchEvent(new CustomEvent("astrism:ui-prefs", { detail: next }));
  return next;
}
