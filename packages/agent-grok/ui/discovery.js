export const discovery = {
  card: `<span class="grok-card-space" aria-hidden="true"><svg viewBox="0 0 88 74" fill="none">
    <!-- Planetary horizon arc -->
    <path d="M22 68A54 54 0 0 1 86 24" stroke="currentColor" stroke-opacity="0.14" stroke-width="1.2"/>
    <path d="M32 72A48 48 0 0 1 88 34" stroke="currentColor" stroke-opacity="0.08" stroke-width="1"/>
    <!-- SpaceX-inspired sweeping ascent trajectory -->
    <path d="M8 58C26 42 48 24 79 9" stroke="currentColor" stroke-opacity="0.32" stroke-width="1.45" stroke-linecap="round"/>
    <path d="M16 62C34 46 54 30 82 15" stroke="currentColor" stroke-opacity="0.13" stroke-width="1" stroke-dasharray="2.5 3"/>
    <!-- Minimalist Starship / launch vehicle silhouette along trajectory -->
    <g transform="translate(62 17) rotate(56)">
      <path d="M0 -8C2.4 -4.6 3.1 -1 3.1 4.2L0 2.5L-3.1 4.2C-3.1 -1 -2.4 -4.6 0 -8Z" fill="currentColor" fill-opacity="0.44"/>
      <path d="M-3.1 1.6L-5.2 4.8L-2.8 4.2M3.1 1.6L5.2 4.8L2.8 4.2" fill="currentColor" fill-opacity="0.30"/>
      <path d="M0 4.4V9.2" stroke="currentColor" stroke-opacity="0.34" stroke-width="1.2" stroke-linecap="round"/>
    </g>
    <!-- Deep-space stars & telemetry ticks -->
    <circle cx="28" cy="18" r="1.15" fill="currentColor" fill-opacity="0.34"/>
    <circle cx="44" cy="12" r="0.9" fill="currentColor" fill-opacity="0.28"/>
    <circle cx="74" cy="40" r="1.1" fill="currentColor" fill-opacity="0.26"/>
    <path d="M38 30h4M40 28v4" stroke="currentColor" stroke-opacity="0.24" stroke-width="0.9" stroke-linecap="round"/>
  </svg></span>`,
  backdrop: `<div class="grok-hero-space" aria-hidden="true">
    <svg viewBox="0 0 420 132" preserveAspectRatio="xMaxYMid slice" fill="none">
      <defs>
        <radialGradient id="grok-space-glow" cx="84%" cy="22%" r="54%">
          <stop offset="0%" stop-color="currentColor" stop-opacity="0.16"/>
          <stop offset="100%" stop-color="currentColor" stop-opacity="0"/>
        </radialGradient>
        <linearGradient id="grok-plume" x1="0%" y1="100%" x2="100%" y2="0%">
          <stop offset="0%" stop-color="currentColor" stop-opacity="0"/>
          <stop offset="65%" stop-color="currentColor" stop-opacity="0.26"/>
          <stop offset="100%" stop-color="currentColor" stop-opacity="0.52"/>
        </linearGradient>
      </defs>
      <rect width="420" height="132" fill="url(#grok-space-glow)"/>
      <!-- Planetary limb / Mars-to-Earth curvature -->
      <path d="M196 146A152 152 0 0 1 436 42" stroke="currentColor" stroke-opacity="0.22" stroke-width="1.5"/>
      <path d="M214 148A142 142 0 0 1 440 56" stroke="currentColor" stroke-opacity="0.10" stroke-width="1"/>
      <!-- Orbital transfer ellipses -->
      <ellipse cx="348" cy="110" rx="124" ry="52" transform="rotate(-18 348 110)" stroke="currentColor" stroke-opacity="0.12" stroke-width="1" stroke-dasharray="3 5"/>
      <ellipse cx="358" cy="118" rx="92" ry="38" transform="rotate(-18 358 118)" stroke="currentColor" stroke-opacity="0.10" stroke-width="1"/>
      <!-- SpaceX-style sweeping parabolic launch arc -->
      <path d="M132 118C208 92 288 54 388 18" stroke="url(#grok-plume)" stroke-width="2" stroke-linecap="round"/>
      <path d="M156 124C230 98 308 62 406 28" stroke="currentColor" stroke-opacity="0.11" stroke-width="1"/>
      <!-- Starship silhouette at apex -->
      <g transform="translate(362 28) rotate(68)">
        <path d="M0 -13C3.6 -7.6 4.6 -1.5 4.6 6.8L0 4.2L-4.6 6.8C-4.6 -1.5 -3.6 -7.6 0 -13Z" fill="currentColor" fill-opacity="0.46"/>
        <path d="M-4.6 2.5L-8 7.8L-4.2 6.8M4.6 2.5L8 7.8L4.2 6.8" fill="currentColor" fill-opacity="0.30"/>
        <circle cx="0" cy="-2.2" r="1.2" fill="var(--surface-paper, #ffffff)" fill-opacity="0.72"/>
      </g>
      <!-- Telemetry reticles & starfield -->
      <g stroke="currentColor" stroke-opacity="0.24" stroke-width="0.95" stroke-linecap="round">
        <path d="M244 40h6M247 37v6"/>
        <path d="M312 84h5M314.5 81.5v5"/>
      </g>
      <circle cx="212" cy="28" r="1.4" fill="currentColor" fill-opacity="0.36"/>
      <circle cx="282" cy="22" r="1.1" fill="currentColor" fill-opacity="0.30"/>
      <circle cx="332" cy="18" r="1.5" fill="currentColor" fill-opacity="0.40"/>
      <circle cx="262" cy="64" r="1" fill="currentColor" fill-opacity="0.24"/>
      <circle cx="394" cy="76" r="1.3" fill="currentColor" fill-opacity="0.32"/>
      <circle cx="348" cy="100" r="3.4" stroke="currentColor" stroke-opacity="0.28" stroke-width="1.1" fill="currentColor" fill-opacity="0.10"/>
    </svg>
  </div>`,
  pills: `<div class="grok-space-pills">
    <span class="grok-space-pill is-orbit">✦ 轨道探索</span>
    <span class="grok-space-pill">原生 ACP</span>
    <span class="grok-space-pill">Grok Build CLI</span>
  </div>`,
  heroClass: "is-grok-space",
  style: new URL("./discovery.css", import.meta.url).href,
};
