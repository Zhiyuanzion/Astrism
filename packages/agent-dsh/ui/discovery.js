const HERO_IMG = new URL("./assets/gijinka/deepseek.webp", import.meta.url).href;

export const discovery = {
  card: `<span class="dsh-card-whale" aria-hidden="true"><img src="${HERO_IMG}" alt="" draggable="false"/></span>`,
  backdrop: `<div class="dsh-hero-deep" aria-hidden="true">
    <svg viewBox="0 0 420 132" preserveAspectRatio="xMaxYMid slice" fill="none">
      <path d="M96 122C176 106 268 70 424 12" stroke="currentColor" stroke-opacity="0.14" stroke-width="1.1"/>
      <path d="M112 130C192 114 284 78 432 20" stroke="currentColor" stroke-opacity="0.10" stroke-width="1"/>
      <path d="M62 132C142 118 228 88 392 46" stroke="currentColor" stroke-opacity="0.08" stroke-width="1" stroke-dasharray="3 5"/>
      <circle cx="330" cy="42" r="46" stroke="currentColor" stroke-opacity="0.10" stroke-dasharray="2 5"/>
      <circle cx="352" cy="28" r="2" fill="currentColor" fill-opacity="0.28"/>
      <circle cx="288" cy="58" r="1.4" fill="currentColor" fill-opacity="0.24"/>
      <circle cx="398" cy="86" r="1.5" fill="currentColor" fill-opacity="0.22"/>
      <path d="M253 40v-15l10-2.7v15" stroke="currentColor" stroke-opacity="0.26" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/>
      <ellipse cx="250.5" cy="40.5" rx="2.8" ry="2.1" transform="rotate(-18 250.5 40.5)" fill="currentColor" fill-opacity="0.30"/>
    </svg>
    <img src="${HERO_IMG}" alt="" draggable="false"/>
  </div>`,
  pills: `<div class="dsh-pills">
    <span class="dsh-pill is-accent">原生 ACP</span>
    <span class="dsh-pill">动态模型目录</span>
    <span class="dsh-pill">动态推理强度</span>
  </div>`,
  heroClass: "is-dsh-hero",
  style: new URL("./discovery.css", import.meta.url).href,
};
