const HERO_BG_URL = new URL("./assets/effort/effort-max.jpg", import.meta.url).href;

export const discovery = {
  card: `<span class="doubao-card-bg" aria-hidden="true"><img src="${HERO_BG_URL}" alt="" draggable="false"/></span>`,
  backdrop: `<div class="doubao-hero-bg" aria-hidden="true"><img src="${HERO_BG_URL}" alt="" draggable="false"/></div>`,
  pills: `<div class="doubao-pills">
    <span class="doubao-pill is-accent">原生 ACP</span>
    <span class="doubao-pill">动态模型</span>
    <span class="doubao-pill">动态推理</span>
  </div>`,
  heroClass: "is-doubao-hero",
  style: new URL("./discovery.css", import.meta.url).href,
};
