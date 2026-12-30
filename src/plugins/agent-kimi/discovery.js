export const discovery = {
  card: `<span class="kimi-card-lunar" aria-hidden="true"><svg viewBox="0 0 72 72" fill="none"><path d="M12 46C26 42 48 30 66 14" stroke="currentColor" stroke-opacity="0.16" stroke-width="1"/><path d="M16 52C30 48 52 36 70 20" stroke="currentColor" stroke-opacity="0.11" stroke-width="1"/><path fill="currentColor" fill-opacity="0.22" d="M51 10a10.5 10.5 0 1 0 6.2 17.6 8.7 8.7 0 0 1-9.6-13.7c1-1.5 2.1-2.8 3.4-3.9Z"/><path d="M35 31v-9.5l6.5-1.8v8" stroke="currentColor" stroke-opacity="0.34" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"/><circle cx="33.2" cy="31.5" r="2" fill="currentColor" fill-opacity="0.36"/><circle cx="39.7" cy="28.3" r="1.8" fill="currentColor" fill-opacity="0.32"/></svg></span>`,
  backdrop: `<div class="kimi-hero-sky" aria-hidden="true">
          <svg viewBox="0 0 420 132" preserveAspectRatio="xMaxYMid slice" fill="none">
            <path d="M120 106C192 98 286 68 418 18" stroke="currentColor" stroke-opacity="0.16" stroke-width="1.1"/>
            <path d="M132 114C204 106 298 76 426 26" stroke="currentColor" stroke-opacity="0.12" stroke-width="1"/>
            <path d="M144 122C216 114 310 84 434 34" stroke="currentColor" stroke-opacity="0.09" stroke-width="1"/>
            <circle cx="348" cy="66" r="46" stroke="currentColor" stroke-opacity="0.10" stroke-dasharray="2 5"/>
            <path fill="currentColor" fill-opacity="0.24" d="M358 18a25 25 0 1 0 14.6 41.8 20.6 20.6 0 0 1-22.8-32.5c2.3-3.6 5.1-6.8 8.2-9.3Z"/>
            <path d="M266 76V52l16-4.5v20.5" stroke="currentColor" stroke-opacity="0.34" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/>
            <ellipse cx="263" cy="76.5" rx="3.4" ry="2.5" transform="rotate(-18 263 76.5)" fill="currentColor" fill-opacity="0.36"/>
            <ellipse cx="279" cy="68.5" rx="3.2" ry="2.3" transform="rotate(-18 279 68.5)" fill="currentColor" fill-opacity="0.32"/>
            <path d="M308 42v-14l9-2.4" stroke="currentColor" stroke-opacity="0.28" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/>
            <ellipse cx="305.5" cy="42.4" rx="2.7" ry="2" transform="rotate(-18 305.5 42.4)" fill="currentColor" fill-opacity="0.30"/>
            <circle cx="232" cy="40" r="1.4" fill="currentColor" fill-opacity="0.38"/>
            <circle cx="392" cy="96" r="1.5" fill="currentColor" fill-opacity="0.34"/>
          </svg>
        </div>`,
  pills: `<div class="kimi-lunar-pills">
          <span class="kimi-lunar-pill is-phase"><span class="kimi-phase-light">☽ 月之亮面</span><span class="kimi-phase-dark">☾ 月之暗面</span></span>
          <span class="kimi-lunar-pill">原生 ACP</span>
          <span class="kimi-lunar-pill">KAP 协作</span>
        </div>`,
  heroClass: "is-kimi-lunar",
  style: new URL("./discovery.css", import.meta.url).href,
};
