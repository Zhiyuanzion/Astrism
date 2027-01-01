export const discovery = {
  card: `<span class="agy-card-chem" aria-hidden="true"><svg viewBox="0 0 84 72" fill="none">
    <path d="M10 56C28 48 52 34 78 12" stroke="currentColor" stroke-opacity="0.14" stroke-width="1"/>
    <path d="M18 62C36 54 60 40 84 18" stroke="currentColor" stroke-opacity="0.09" stroke-width="1"/>
    <polygon points="56,14 67,20.4 67,33.2 56,39.6 45,33.2 45,20.4" stroke="currentColor" stroke-opacity="0.30" stroke-width="1.35" fill="currentColor" fill-opacity="0.07"/>
    <path d="M56 18.2 63.4 22.4M63.4 31.2 56 35.4M48.6 31.2 48.6 22.4" stroke="currentColor" stroke-opacity="0.26" stroke-width="1.15" stroke-linecap="round"/>
    <path d="M45 33.2 35.5 38.8M67 20.4 75 15.8M56 39.6 56 49" stroke="currentColor" stroke-opacity="0.24" stroke-width="1.2" stroke-linecap="round"/>
    <circle cx="56" cy="14" r="2.1" fill="currentColor" fill-opacity="0.40"/>
    <circle cx="67" cy="20.4" r="1.9" fill="currentColor" fill-opacity="0.34"/>
    <circle cx="45" cy="33.2" r="2.1" fill="currentColor" fill-opacity="0.38"/>
    <circle cx="35.5" cy="38.8" r="2.3" fill="currentColor" fill-opacity="0.28"/>
    <rect x="22" y="13" width="14" height="14" rx="3.2" stroke="currentColor" stroke-opacity="0.26" stroke-width="1.1" fill="currentColor" fill-opacity="0.08"/>
    <text x="29" y="21.5" text-anchor="middle" dominant-baseline="central" font-family="system-ui,-apple-system,Segoe UI,sans-serif" font-size="6.8" font-weight="700" fill="currentColor" fill-opacity="0.42">Ne</text>
  </svg></span>`,
  backdrop: `<div class="agy-hero-chem" aria-hidden="true">
    <svg viewBox="0 0 420 132" preserveAspectRatio="xMaxYMid slice" fill="none">
      <defs>
        <radialGradient id="agy-chem-glow" cx="78%" cy="32%" r="48%">
          <stop offset="0%" stop-color="currentColor" stop-opacity="0.18"/>
          <stop offset="100%" stop-color="currentColor" stop-opacity="0"/>
        </radialGradient>
      </defs>
      <rect width="420" height="132" fill="url(#agy-chem-glow)"/>
      <path d="M136 112C206 102 296 72 420 20" stroke="currentColor" stroke-opacity="0.14" stroke-width="1.1"/>
      <path d="M150 122C220 112 310 82 430 30" stroke="currentColor" stroke-opacity="0.09" stroke-width="1"/>
      <!-- Conjugated molecular rings -->
      <polygon points="322,30 344,42.5 344,68 322,80.5 300,68 300,42.5" stroke="currentColor" stroke-opacity="0.26" stroke-width="1.45" fill="currentColor" fill-opacity="0.06"/>
      <path d="M322 36.5 338 45.8M338 64.5 322 73.8M306 64.5 306 45.8" stroke="currentColor" stroke-opacity="0.22" stroke-width="1.2" stroke-linecap="round"/>
      <polygon points="366,55 388,67.5 388,93 366,105.5 344,93 344,68" stroke="currentColor" stroke-opacity="0.20" stroke-width="1.3" fill="currentColor" fill-opacity="0.04"/>
      <path d="M300 42.5 278 30M300 68 276 81M322 30 322 12M388 67.5 408 56" stroke="currentColor" stroke-opacity="0.20" stroke-width="1.25" stroke-linecap="round"/>
      <circle cx="322" cy="30" r="3" fill="currentColor" fill-opacity="0.34"/>
      <circle cx="344" cy="42.5" r="2.6" fill="currentColor" fill-opacity="0.28"/>
      <circle cx="300" cy="68" r="2.8" fill="currentColor" fill-opacity="0.30"/>
      <circle cx="344" cy="68" r="3.2" fill="currentColor" fill-opacity="0.34"/>
      <circle cx="388" cy="67.5" r="2.6" fill="currentColor" fill-opacity="0.26"/>
      <circle cx="278" cy="30" r="2.5" fill="currentColor" fill-opacity="0.24"/>
      <!-- Periodic element floating tiles -->
      <g opacity="0.72">
        <rect x="228" y="22" width="24" height="24" rx="5" stroke="currentColor" stroke-opacity="0.28" stroke-width="1.15" fill="currentColor" fill-opacity="0.07"/>
        <text x="232" y="29" font-family="system-ui,-apple-system,Segoe UI,sans-serif" font-size="5.5" font-weight="600" fill="currentColor" fill-opacity="0.48">1</text>
        <text x="240" y="37" text-anchor="middle" dominant-baseline="central" font-family="system-ui,-apple-system,Segoe UI,sans-serif" font-size="10" font-weight="700" fill="currentColor" fill-opacity="0.44">H</text>
        <rect x="256" y="48" width="24" height="24" rx="5" stroke="currentColor" stroke-opacity="0.24" stroke-width="1.15" fill="currentColor" fill-opacity="0.06"/>
        <text x="260" y="55" font-family="system-ui,-apple-system,Segoe UI,sans-serif" font-size="5.5" font-weight="600" fill="currentColor" fill-opacity="0.44">6</text>
        <text x="268" y="63" text-anchor="middle" dominant-baseline="central" font-family="system-ui,-apple-system,Segoe UI,sans-serif" font-size="10" font-weight="700" fill="currentColor" fill-opacity="0.40">C</text>
        <rect x="358" y="16" width="26" height="26" rx="5.5" stroke="currentColor" stroke-opacity="0.30" stroke-width="1.2" fill="currentColor" fill-opacity="0.09"/>
        <text x="362" y="23.5" font-family="system-ui,-apple-system,Segoe UI,sans-serif" font-size="5.5" font-weight="600" fill="currentColor" fill-opacity="0.52">10</text>
        <text x="371" y="32" text-anchor="middle" dominant-baseline="central" font-family="system-ui,-apple-system,Segoe UI,sans-serif" font-size="10.5" font-weight="700" fill="currentColor" fill-opacity="0.48">Ne</text>
      </g>
      <!-- Subtle Bohr atom watermark -->
      <g transform="translate(226 92)" opacity="0.55">
        <ellipse cx="0" cy="0" rx="18" ry="7.2" stroke="currentColor" stroke-opacity="0.26" stroke-width="1.1"/>
        <ellipse cx="0" cy="0" rx="18" ry="7.2" transform="rotate(60)" stroke="currentColor" stroke-opacity="0.26" stroke-width="1.1"/>
        <ellipse cx="0" cy="0" rx="18" ry="7.2" transform="rotate(120)" stroke="currentColor" stroke-opacity="0.26" stroke-width="1.1"/>
        <circle cx="0" cy="0" r="2.6" fill="currentColor" fill-opacity="0.36"/>
      </g>
    </svg>
  </div>`,
  pills: `<div class="agy-chem-pills">
    <span class="agy-chem-pill is-spectrum">⚗ 元素周期表</span>
    <span class="agy-chem-pill">原生 ACP</span>
    <span class="agy-chem-pill">Orchestrator 双轨</span>
  </div>`,
  heroClass: "is-agy-chem",
  style: new URL("./discovery.css", import.meta.url).href,
};
