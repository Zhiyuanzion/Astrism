// Purely illustrative. The hook does not receive prompt text or request data.
const star = "M0 -10 Q1 -1 9 0 Q1 1 0 10 Q-1 1 -9 0 Q-1 -1 0 -10";
const marks = "M400 -23h35m9 0h9M366 -2h22m10 0h13m59 0h27M421 19h18m10 0h37";

function polarizerSvg(uid) {
  return `<g class="tr-polarizer" opacity="0">
  <rect x="-31" y="-59" width="62" height="148" rx="7" fill="url(#${uid}-glass)" stroke="#d7fdff" stroke-width="1.8"/>
  <rect x="-29" y="-57" width="58" height="144" rx="6" fill="url(#${uid}-grating)" stroke="#3869a4" stroke-width=".8"/>
  <path d="M0-58V88" stroke="#00ebff" stroke-width="4" opacity=".5"/>
  <path d="M0-58V88" stroke="white" stroke-width="1.4"/>
  <path d="M-7-58H7L0-50ZM-7 88H7L0 80Z" fill="#f2ffff"/>
  <path transform="translate(0 -58) scale(.7)" fill="white" d="${star}"/>
</g>`;
}

export const mail = {
  label: " · 脱敏流程",
  duration: 1850,
  defs: uid => `<clipPath id="${uid}-reveal"><rect class="tr-reveal-rect" x="332" y="-46" width="0" height="90"/></clipPath>
        <pattern id="${uid}-grating" width="5" height="5" patternUnits="userSpaceOnUse" patternTransform="rotate(27)">
          <path d="M0 0V5" stroke="#175b94" stroke-width="1.7" opacity=".58"/>
          <path d="M2 0V5" stroke="white" opacity=".45"/>
        </pattern>
        <linearGradient id="${uid}-glass" class="tr-grad-glass" x2=".85" y2=".45"><stop stop-color="#8a75f9" stop-opacity=".7"/><stop offset=".46" stop-color="#69e6ff" stop-opacity=".27"/><stop offset=".54" stop-color="#fff" stop-opacity=".56"/><stop offset="1" stop-color="#00bcd4" stop-opacity=".52"/></linearGradient>`,
  sheet: uid => `<path clip-path="url(#${uid}-reveal)" d="${marks}" stroke="#00b8c8" stroke-width="8.4" stroke-linecap="round"/>`,
  overlay: polarizerSvg,
  animate({ loop, x, pack }) {
    loop(".tr-reveal-rect", [[260, { width: "0px" }], [pack, { width: "208px" }]]);
    loop(".tr-polarizer", [
      [170, { ...x(332), opacity: 0 }],
      [260, { ...x(332), opacity: 1 }],
      [pack - 120, { ...x(516), opacity: 1 }],
      [pack, { ...x(540), opacity: 0 }],
    ]);
  },
};
