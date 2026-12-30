// Shared discrete orbit; provider capabilities, not the artwork, determine
// which exact wire values can be selected.
const STEPS = [
  {
    name: "小行星",
    value: "low",
    shape:
      '<path d="M5.5 9.2 8.8 4.6a2 2 0 0 1 1.8-.8l5 .5a2 2 0 0 1 1.6 1l2.1 3.9a2 2 0 0 1 .1 1.9l-1.8 4.6a2 2 0 0 1-1.4 1.2l-5 1.2a2 2 0 0 1-1.9-.5L5.8 14.8a2 2 0 0 1-.6-1.7l.3-3.9Z" fill="currentColor" fill-opacity=".14"/>' +
      '<circle cx="9.8" cy="10.2" r="2.1" fill="currentColor" fill-opacity=".22" stroke-width="1.35"/>' +
      '<circle cx="14.9" cy="14" r="1.4" fill="currentColor" fill-opacity=".16" stroke-width="1.25"/>' +
      '<circle cx="14.4" cy="8.2" r=".8" fill="currentColor" stroke="none"/>',
  },
  {
    name: "月亮",
    value: "medium",
    shape:
      '<path d="M19.2 14.5A7.5 7.5 0 0 1 9.5 4.8a7.8 7.8 0 1 0 9.7 9.7Z" fill="currentColor" fill-opacity=".2"/>' +
      '<path d="M16.9 5.1Q17.3 6.6 18.8 7Q17.3 7.4 16.9 8.9Q16.5 7.4 15 7Q16.5 6.6 16.9 5.1Z" fill="currentColor" stroke="none"/>',
  },
  {
    name: "地球",
    value: "high",
    shape:
      '<circle cx="12" cy="12" r="8.8" fill="currentColor" fill-opacity=".14" stroke-width="1.35"/>' +
      '<path d="M5.6 8.6c1.2-.8 2.6-.7 3.4.3.7.8.2 1.9-.3 2.7-.5.8-.2 1.6.5 2.2.8.7.6 2-.3 2.8-.6.6-1.5.7-2.2.2-1.7-1.4-2.5-3.6-2.3-5.8.1-.9.5-1.8 1.2-2.4Z" fill="currentColor" fill-opacity=".76" stroke="none"/>' +
      '<path d="M13.2 4.3c1.8.3 3.5 1.2 4.7 2.6.8.9.7 2.2-.2 2.9-.8.7-2 .7-2.8 1.4-.6.5-.5 1.4-.9 2-.5.8-1.6 1-2.2.3-.7-.7-.4-1.8-.3-2.7.1-.9-.7-1.6-.6-2.5.1-1.3.9-2.8 1.6-3.7.2-.2.4-.3.7-.3Z" fill="currentColor" fill-opacity=".76" stroke="none"/>' +
      '<path d="M15.4 14.5c1.1-.4 2.4.1 2.8 1.2.4 1.1-.2 2.3-1.2 2.9-.8.5-1.9.3-2.3-.5-.4-.9-.3-2.3.2-3.1.1-.2.3-.4.5-.5Z" fill="currentColor" fill-opacity=".72" stroke="none"/>',
  },
  {
    name: "太阳",
    value: "xhigh",
    shape:
      '<circle cx="12" cy="12" r="4.4" fill="currentColor" fill-opacity=".24"/>' +
      '<path d="M12 2.2v2.8M12 19v2.8M2.2 12H5M19 12h2.8"/>' +
      '<path d="m5.2 5.2 2 2m9.6 9.6 2 2m0-13.6-2 2m-9.6 9.6-2 2" stroke-width="1.4"/>',
  },
  {
    name: "银河",
    value: "max",
    shape:
      '<g transform="rotate(-24 12 12)">' +
      '<path d="M12 12c-3.1-1.5-2.6-5.2 1.2-6.3 3.4-1 6.7.6 7.8 3.6" stroke-width="1.5"/>' +
      '<path d="M12 12c3.1 1.5 2.6 5.2-1.2 6.3-3.4 1-6.7-.6-7.8-3.6" stroke-width="1.5"/>' +
      '<path d="M4.2 10.6c.8-3.8 4.4-6.4 9-6.4m6.6 9.2c-.8 3.8-4.4 6.4-9 6.4" stroke-width="1.1" opacity=".52"/>' +
      "</g>" +
      '<path d="M12 8.4Q12.6 11.4 15.6 12Q12.6 12.6 12 15.6Q11.4 12.6 8.4 12Q11.4 11.4 12 8.4Z" fill="currentColor" stroke="none"/>' +
      '<circle cx="4.7" cy="5.5" r=".9" fill="currentColor" stroke="none" opacity=".8"/>' +
      '<circle cx="19.3" cy="18.5" r=".8" fill="currentColor" stroke="none" opacity=".7"/>',
  },
  {
    name: "超频",
    value: "ultra",
    shape:
      '<path fill="currentColor" stroke="none" d="M22.282 9.821a5.985 5.985 0 0 0-.516-4.91 6.046 6.046 0 0 0-6.51-2.9A6.065 6.065 0 0 0 4.981 4.18a5.985 5.985 0 0 0-3.998 2.9 6.046 6.046 0 0 0 .743 7.097 5.98 5.98 0 0 0 .51 4.911 6.051 6.051 0 0 0 6.515 2.9A5.985 5.985 0 0 0 13.26 24a6.056 6.056 0 0 0 5.772-4.206 5.99 5.99 0 0 0 3.997-2.9 6.056 6.056 0 0 0-.747-7.073zM13.26 22.43a4.476 4.476 0 0 1-2.876-1.04l.141-.081 4.779-2.758a.795.795 0 0 0 .392-.681v-6.737l2.02 1.168a.071.071 0 0 1 .038.052v5.583a4.504 4.504 0 0 1-4.494 4.494zM3.6 18.304a4.47 4.47 0 0 1-.535-3.014l.142.085 4.783 2.759a.771.771 0 0 0 .78 0l5.843-3.369v2.332a.08.08 0 0 1-.033.062L9.74 19.95a4.5 4.5 0 0 1-6.14-1.646zM2.34 7.896a4.485 4.485 0 0 1 2.366-1.973V11.6a.766.766 0 0 0 .388.676l5.815 3.355-2.02 1.168a.076.076 0 0 1-.071 0l-4.83-2.786A4.504 4.504 0 0 1 2.34 7.872zm16.597 3.855l-5.833-3.387L15.119 7.2a.076.076 0 0 1 .071 0l4.83 2.791a4.494 4.494 0 0 1-.676 8.105v-5.678a.79.79 0 0 0-.407-.667zm2.01-3.023l-.141-.085-4.774-2.782a.776.776 0 0 0-.785 0L9.409 9.23V6.897a.066.066 0 0 1 .028-.061l4.83-2.787a4.5 4.5 0 0 1 6.68 4.66zm-12.64 4.135l-2.02-1.164a.08.08 0 0 1-.038-.057V6.075a4.5 4.5 0 0 1 7.375-3.453l-.142.08L8.704 5.46a.795.795 0 0 0-.393.681zm1.097-2.365l2.602-1.5 2.607 1.5v2.999l-2.597 1.5-2.607-1.5z"/>',
  },
];
const CANONICAL = new Set(STEPS.map(step => step.value));
const DEDICATED_MODES = new Set(["persistent"]);
const extraLevels = levels => levels.filter(value => !CANONICAL.has(value) && !DEDICATED_MODES.has(value) && !["off", "none"].includes(value.toLowerCase()));
const LABELS = { minimal: "Minimal", low: "Low", medium: "Medium", high: "High", xhigh: "XHigh", max: "Max", none: "关闭", off: "关闭", ultra: "Ultra", persistent: "持续" };
const svg = (body, box = "0 0 24 24") => `<svg viewBox="${box}" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round">${body}</svg>`;

let starUid = 0;
function starFour() {
  const id = `aster-sf-${++starUid}`;
  return svg(
    `<defs><linearGradient id="${id}" x1="15%" y1="10%" x2="85%" y2="90%"><stop offset="0%" stop-color="var(--star-dormant-hi)"/><stop offset="100%" stop-color="var(--star-dormant-lo)"/></linearGradient></defs>` +
    `<path d="M12 2.4Q13.4 10.6 21.6 12Q13.4 13.4 12 21.6Q10.6 13.4 2.4 12Q10.6 10.6 12 2.4Z" fill="url(#${id})" stroke="none"/>`
  );
}
function starEight() {
  const id = `aster-se-${++starUid}`;
  return svg(
    `<defs><radialGradient id="${id}" cx="50%" cy="50%" r="52%"><stop offset="0%" stop-color="var(--star-hi)"/><stop offset="32%" stop-color="var(--star-mid)"/><stop offset="100%" stop-color="var(--star-lo)"/></radialGradient></defs>` +
    `<path d="M18 15.5 29.2 6.8 20.5 18 29.2 29.2 18 20.5 6.8 29.2 15.5 18 6.8 6.8Z" fill="url(#${id})" fill-opacity=".92" stroke="none"/>` +
    `<path d="M18 1.5Q19.7 16.3 34.5 18Q19.7 19.7 18 34.5Q16.3 19.7 1.5 18Q16.3 16.3 18 1.5Z" fill="url(#${id})" stroke="none"/>` +
    `<path d="M18 11.4Q18.8 17.2 24.6 18Q18.8 18.8 18 24.6Q17.2 18.8 11.4 18Q17.2 17.2 18 11.4Z" fill="#ffffff" fill-opacity=".92" stroke="none"/>`,
    "0 0 36 36"
  );
}
const INFINITY_PATH = "M6 16c5 0 7-8 12-8a4 4 0 0 1 0 8c-5 0-7-8-12-8a4 4 0 1 0 0 8";
function persistDormant() {
  const id = `aster-pd-${++starUid}`;
  return svg(
    `<defs><linearGradient id="${id}" x1="14%" y1="10%" x2="86%" y2="90%"><stop offset="0%" stop-color="var(--star-dormant-hi)"/><stop offset="100%" stop-color="var(--star-dormant-lo)"/></linearGradient></defs>` +
    `<circle cx="18" cy="18" r="13.5" fill="url(#${id})" fill-opacity=".1" stroke="url(#${id})" stroke-width="1.7"/>` +
    `<g transform="translate(7.8 7.8) scale(0.85)"><path d="${INFINITY_PATH}" stroke="url(#${id})" stroke-width="2.35" stroke-linecap="round" stroke-linejoin="round" fill="none"/></g>`,
    "0 0 36 36"
  );
}
function persistActive() {
  const bgId = `aster-pa-bg-${++starUid}`;
  const rimId = `aster-pa-rim-${++starUid}`;
  return svg(
    `<defs>` +
    `<radialGradient id="${bgId}" cx="36%" cy="30%" r="72%"><stop offset="0%" stop-color="#1e2942"/><stop offset="48%" stop-color="#0a0f1d"/><stop offset="100%" stop-color="#02040a"/></radialGradient>` +
    `<linearGradient id="${rimId}" x1="0%" y1="0%" x2="100%" y2="100%"><stop offset="0%" stop-color="#e2e8f0" stop-opacity=".95"/><stop offset="50%" stop-color="#64748b" stop-opacity=".75"/><stop offset="100%" stop-color="#cbd5e1" stop-opacity=".92"/></linearGradient>` +
    `</defs>` +
    `<circle cx="22" cy="22" r="18.5" fill="url(#${bgId})" stroke="url(#${rimId})" stroke-width="1.8"/>` +
    `<circle cx="11.5" cy="12" r="1.1" fill="#ffffff" fill-opacity=".92" stroke="none"/>` +
    `<circle cx="31.5" cy="11.5" r=".85" fill="#bae6fd" fill-opacity=".85" stroke="none"/>` +
    `<circle cx="14.5" cy="31.5" r=".8" fill="#e2e8f0" fill-opacity=".78" stroke="none"/>` +
    `<circle cx="32" cy="30.5" r="1.15" fill="#ffffff" fill-opacity=".88" stroke="none"/>` +
    `<circle cx="23.5" cy="8.2" r=".7" fill="#cbd5e1" fill-opacity=".72" stroke="none"/>` +
    `<circle cx="20.5" cy="35.2" r=".75" fill="#bae6fd" fill-opacity=".7" stroke="none"/>` +
    `<g transform="translate(8.8 8.8) scale(1.1)"><path d="${INFINITY_PATH}" stroke="#ffffff" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" fill="none"/></g>`,
    "0 0 44 44"
  );
}

const KIMI_SHAPES = {
  low: {
    name: "单音",
    tier: "low",
    shape:
      '<path d="M14.2 16.5V4.8l3.6 1.4" stroke-width="1.85"/>' +
      '<ellipse cx="10.6" cy="17.1" rx="3.6" ry="2.6" transform="rotate(-18 10.6 17.1)" fill="currentColor" stroke-width="1.1"/>',
  },
  medium: {
    name: "连音",
    tier: "high",
    shape:
      '<path d="M9.4 16.8V7.2l9.2-2.2v9.4" stroke-width="1.8"/>' +
      '<ellipse cx="6.8" cy="17.2" rx="2.8" ry="2" transform="rotate(-18 6.8 17.2)" fill="currentColor" stroke-width="1.1"/>' +
      '<ellipse cx="16" cy="14.9" rx="2.8" ry="2" transform="rotate(-18 16 14.9)" fill="currentColor" stroke-width="1.1"/>',
  },
  high: {
    name: "连音",
    tier: "high",
    shape:
      '<path d="M9.2 17V6.6l9.6-2.2v9.8" stroke-width="1.85"/>' +
      '<path d="M9.2 9.9l9.6-2.2" stroke-width="1.45"/>' +
      '<ellipse cx="6.6" cy="17.4" rx="2.8" ry="2.05" transform="rotate(-18 6.6 17.4)" fill="currentColor" stroke-width="1.1"/>' +
      '<ellipse cx="16.2" cy="14.9" rx="2.8" ry="2.05" transform="rotate(-18 16.2 14.9)" fill="currentColor" stroke-width="1.1"/>',
  },
  max: {
    name: "G 谱号",
    tier: "max",
    // Official Wikimedia GClef.svg path (15.186 x 40.768), boldened to match UI note weight
    shape:
      '<g transform="translate(7.6 1.1) scale(0.535)"><path fill="currentColor" stroke="currentColor" stroke-width="1.35" stroke-linejoin="round" stroke-linecap="round" d="m12.049 3.5296c0.305 3.1263-2.019 5.6563-4.0772 7.7014-0.9349 0.897-0.155 0.148-0.6437 0.594-0.1022-0.479-0.2986-1.731-0.2802-2.11 0.1304-2.6939 2.3198-6.5875 4.2381-8.0236 0.309 0.5767 0.563 0.6231 0.763 1.8382zm0.651 16.142c-1.232-0.906-2.85-1.144-4.3336-0.885-0.1913-1.255-0.3827-2.51-0.574-3.764 2.3506-2.329 4.9066-5.0322 5.0406-8.5394 0.059-2.232-0.276-4.6714-1.678-6.4836-1.7004 0.12823-2.8995 2.156-3.8019 3.4165-1.4889 2.6705-1.1414 5.9169-0.57 8.7965-0.8094 0.952-1.9296 1.743-2.7274 2.734-2.3561 2.308-4.4085 5.43-4.0046 8.878 0.18332 3.334 2.5894 6.434 5.8702 7.227 1.2457 0.315 2.5639 0.346 3.8241 0.099 0.2199 2.25 1.0266 4.629 0.0925 6.813-0.7007 1.598-2.7875 3.004-4.3325 2.192-0.5994-0.316-0.1137-0.051-0.478-0.252 1.0698-0.257 1.9996-1.036 2.26-1.565 0.8378-1.464-0.3998-3.639-2.1554-3.358-2.262 0.046-3.1904 3.14-1.7356 4.685 1.3468 1.52 3.833 1.312 5.4301 0.318 1.8125-1.18 2.0395-3.544 1.8325-5.562-0.07-0.678-0.403-2.67-0.444-3.387 0.697-0.249 0.209-0.059 1.193-0.449 2.66-1.053 4.357-4.259 3.594-7.122-0.318-1.469-1.044-2.914-2.302-3.792zm0.561 5.757c0.214 1.991-1.053 4.321-3.079 4.96-0.136-0.795-0.172-1.011-0.2626-1.475-0.4822-2.46-0.744-4.987-1.116-7.481 1.6246-0.168 3.4576 0.543 4.0226 2.184 0.244 0.577 0.343 1.197 0.435 1.812zm-5.1486 5.196c-2.5441 0.141-4.9995-1.595-5.6343-4.081-0.749-2.153-0.5283-4.63 0.8207-6.504 1.1151-1.702 2.6065-3.105 4.0286-4.543 0.183 1.127 0.366 2.254 0.549 3.382-2.9906 0.782-5.0046 4.725-3.215 7.451 0.5324 0.764 1.9765 2.223 2.7655 1.634-1.102-0.683-2.0033-1.859-1.8095-3.227-0.0821-1.282 1.3699-2.911 2.6513-3.198 0.4384 2.869 0.9413 6.073 1.3797 8.943-0.5054 0.1-1.0211 0.143-1.536 0.143z"/></g>',
  },
};

function mountKimiStaffEffort(host, { onEffort }) {
  const steps = STEPS.map(step => (KIMI_SHAPES[step.value] ? { ...step, ...KIMI_SHAPES[step.value] } : { ...step, tier: "high" }));
  host.classList.add("aureole-effort", "is-kimi-staff");
  host.innerHTML = `
    <div class="aureole-effort-head"><span>思考强度</span><span data-orbit-label></span></div>
    <div class="kimi-staff" role="radiogroup" aria-label="Kimi 五线谱思考强度">
      <svg class="kimi-staff-lines" viewBox="0 0 260 44" preserveAspectRatio="none" aria-hidden="true">
        <line x1="2" y1="6" x2="258" y2="6"/>
        <line x1="2" y1="14" x2="258" y2="14"/>
        <line x1="2" y1="22" x2="258" y2="22"/>
        <line x1="2" y1="30" x2="258" y2="30"/>
        <line x1="2" y1="38" x2="258" y2="38"/>
        <line class="kimi-staff-bar" x1="2" y1="6" x2="2" y2="38"/>
        <line class="kimi-staff-bar" x1="254" y1="6" x2="254" y2="38"/>
        <line class="kimi-staff-bar is-end" x1="258" y1="6" x2="258" y2="38"/>
      </svg>
      <div class="kimi-staff-progress" aria-hidden="true">
        <i>
          <svg class="kimi-staff-melody" viewBox="0 0 420 44" preserveAspectRatio="xMinYMid slice">
            <g fill="currentColor" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round">
              <g class="kimi-melody-g a">
                <ellipse cx="18" cy="30" rx="2.9" ry="2" transform="rotate(-18 18 30)" stroke="none"/>
                <path d="M20.5 29.5V15" fill="none" stroke-width="1.35"/>
                <ellipse cx="164" cy="25" rx="2.9" ry="2" transform="rotate(-18 164 25)" stroke="none"/>
                <path d="M166.5 24.5V11" fill="none" stroke-width="1.35"/>
                <ellipse cx="312" cy="28" rx="2.9" ry="2" transform="rotate(-18 312 28)" stroke="none"/>
                <path d="M314.5 27.5V13.5l4.2 1.5" fill="none" stroke-width="1.35"/>
              </g>
              <g class="kimi-melody-g b">
                <ellipse cx="44" cy="26" rx="2.8" ry="1.95" transform="rotate(-18 44 26)" stroke="none"/>
                <ellipse cx="60" cy="22" rx="2.8" ry="1.95" transform="rotate(-18 60 22)" stroke="none"/>
                <path d="M46.4 25.5V12.5l16-3.2v12.2" fill="none" stroke-width="1.35"/>
                <ellipse cx="192" cy="21" rx="2.8" ry="1.95" transform="rotate(-18 192 21)" stroke="none"/>
                <ellipse cx="208" cy="17" rx="2.8" ry="1.95" transform="rotate(-18 208 17)" stroke="none"/>
                <path d="M194.4 20.5V8l16-3.2v11.8" fill="none" stroke-width="1.35"/>
                <ellipse cx="340" cy="23" rx="2.8" ry="1.95" transform="rotate(-18 340 23)" stroke="none"/>
                <ellipse cx="356" cy="19" rx="2.8" ry="1.95" transform="rotate(-18 356 19)" stroke="none"/>
                <path d="M342.4 22.5V10l16-3.2v11.8" fill="none" stroke-width="1.35"/>
              </g>
              <g class="kimi-melody-g c">
                <ellipse cx="88" cy="28" rx="2.9" ry="2" transform="rotate(-18 88 28)" stroke="none"/>
                <path d="M90.5 27.5V13.5l4.2 1.6" fill="none" stroke-width="1.35"/>
                <ellipse cx="236" cy="24" rx="2.9" ry="2" transform="rotate(-18 236 24)" stroke="none"/>
                <path d="M238.5 23.5V10l4.3 1.5" fill="none" stroke-width="1.35"/>
                <ellipse cx="384" cy="20" rx="2.9" ry="2" transform="rotate(-18 384 20)" stroke="none"/>
                <path d="M386.5 19.5V7" fill="none" stroke-width="1.35"/>
              </g>
              <g class="kimi-melody-g d">
                <ellipse cx="118" cy="23" rx="2.8" ry="1.95" transform="rotate(-18 118 23)" stroke="none"/>
                <ellipse cx="134" cy="19" rx="2.8" ry="1.95" transform="rotate(-18 134 19)" stroke="none"/>
                <path d="M120.4 22.5V10l16-3.2v11.8" fill="none" stroke-width="1.35"/>
                <path d="M120.4 13l16-3.2" fill="none" stroke-width="1.1" opacity=".7"/>
                <ellipse cx="266" cy="26" rx="2.8" ry="1.95" transform="rotate(-18 266 26)" stroke="none"/>
                <ellipse cx="282" cy="22" rx="2.8" ry="1.95" transform="rotate(-18 282 22)" stroke="none"/>
                <path d="M268.4 25.5V12.5l16-3.2v12.2" fill="none" stroke-width="1.35"/>
                <path d="M268.4 15.5l16-3.2" fill="none" stroke-width="1.1" opacity=".7"/>
              </g>
            </g>
          </svg>
        </i>
      </div>
      <div class="kimi-staff-stops">
        ${steps.map((step, idx) => `<button type="button" role="radio" aria-checked="false" data-orbit-index="${idx}" data-staff-tier="${step.tier}" class="kimi-staff-note"><i class="kimi-staff-dot"></i><span class="kimi-note-glyph">${svg(step.shape)}</span></button>`).join("")}
      </div>
    </div>
    <div class="aureole-effort-detail">
      <span data-orbit-hint></span>
      <button type="button" data-orbit-default class="btn btn-sm" hidden>跟随模型</button>
    </div>`;

  const staff = host.querySelector(".kimi-staff");
  const buttons = [...host.querySelectorAll("[data-orbit-index]")];
  const label = host.querySelector("[data-orbit-label]");
  const hint = host.querySelector("[data-orbit-hint]");
  const defaultBtn = host.querySelector("[data-orbit-default]");
  let state = { levels: [], effort: null, showDefault: false };

  const visibleIndices = (levels) => steps.map((s, i) => (levels.includes(s.value) ? i : -1)).filter(i => i >= 0);
  const progressFor = (idx, visible) => {
    const pos = visible.indexOf(idx);
    if (pos < 0 || !visible.length) return "0%";
    if (visible.length === 1) return "100%";
    const pct = (pos / (visible.length - 1)) * 100;
    return `${pct.toFixed(1)}%`;
  };
  const centerForPos = (pos, count, width) => {
    if (count <= 1) return width / 2;
    return 15 + (pos / (count - 1)) * (width - 30);
  };

  const renderState = (previewIdx = null, dragX = null, trackW = 0) => {
    const { levels, effort } = state;
    const visible = visibleIndices(levels);
    const saved = steps.findIndex(s => s.value === effort && levels.includes(effort));
    const selected = previewIdx !== null ? previewIdx : saved;
    const selectedPos = visible.indexOf(selected);
    const displayEffort = previewIdx !== null ? steps[previewIdx].value : effort;
    host.classList.toggle("is-max", displayEffort === "max");
    staff.hidden = !visible.length;
    staff.style.setProperty("--staff-progress", progressFor(saved, visible));
    buttons.forEach((btn, idx) => {
      const supported = levels.includes(steps[idx].value);
      const active = selected === idx;
      const checked = saved === idx;
      const pos = visible.indexOf(idx);
      let passed = false;
      if (supported) {
        if (dragX !== null && trackW > 0) {
          passed = centerForPos(pos, visible.length, trackW) < dragX - 8;
        } else {
          passed = selectedPos >= 0 && pos >= 0 && pos < selectedPos;
        }
      }
      btn.hidden = !supported;
      btn.disabled = !supported;
      btn.setAttribute("aria-checked", String(checked));
      btn.classList.toggle("is-selected", active);
      btn.classList.toggle("is-passed", passed);
      if (active && dragX !== null && trackW > 0) {
        const selCx = centerForPos(pos, visible.length, trackW);
        btn.style.setProperty("--thumb-shift", `${(dragX - selCx).toFixed(2)}px`);
      } else {
        btn.style.removeProperty("--thumb-shift");
      }
      const desc = `${steps[idx].name} · ${LABELS[steps[idx].value] || steps[idx].value}`;
      btn.setAttribute("aria-label", desc);
      btn.title = desc;
      btn.tabIndex = !btn.disabled && (checked || (saved < 0 && visible[0] === idx)) ? 0 : -1;
    });
    if (defaultBtn) {
      defaultBtn.hidden = !state.showDefault;
      defaultBtn.setAttribute("aria-pressed", String(!effort));
    }
    label.textContent = LABELS[displayEffort] || displayEffort || "模型默认";
    hint.textContent = !levels.length ? "模型未声明可选档位" : "点击或拖动五线谱音符切换思考强度";
  };

  const choose = (idx) => {
    if (buttons[idx]?.disabled) return;
    const value = steps[idx].value;
    if (state.levels.includes(value) && value !== state.effort) onEffort(value);
  };

  let drag = null;
  const resolvePointer = (clientX, rect = null) => {
    const visible = visibleIndices(state.levels);
    const r = rect || staff.getBoundingClientRect();
    const w = Math.max(30, r.width);
    const x = Math.max(15, Math.min(w - 15, clientX - r.left));
    let best = visible[0] ?? -1, dist = Infinity;
    visible.forEach((stepIdx, pos) => {
      const d = Math.abs(x - centerForPos(pos, visible.length, w));
      if (d < dist) { best = stepIdx; dist = d; }
    });
    const pct = ((x - 15) / Math.max(1, w - 30)) * 100;
    return { idx: best, x, w, pct, visible };
  };
  staff.addEventListener("pointerdown", e => {
    if (!e.isPrimary || e.button !== 0 || !visibleIndices(state.levels).length) return;
    const start = e.target.closest("[data-orbit-index]");
    const rect = staff.getBoundingClientRect();
    const hit = resolvePointer(e.clientX, rect);
    if (hit.idx < 0) return;
    drag = { id: e.pointerId, startX: e.clientX, initial: start ? Number(start.dataset.orbitIndex) : hit.idx, moved: false, rect, lastIdx: -1 };
    staff.setPointerCapture(e.pointerId);
  });
  staff.addEventListener("pointermove", e => {
    if (drag?.id !== e.pointerId) return;
    if (!drag.moved && Math.abs(e.clientX - drag.startX) < 3) return;
    drag.moved = true;
    staff.classList.add("is-scrubbing");
    const hit = resolvePointer(e.clientX, drag.rect);
    if (hit.idx < 0) return;
    staff.style.setProperty("--staff-preview", `${hit.pct.toFixed(2)}%`);
    if (drag.lastIdx !== hit.idx) {
      drag.lastIdx = hit.idx;
      renderState(hit.idx, hit.x, hit.w);
    } else {
      const pos = hit.visible.indexOf(hit.idx);
      const selCx = centerForPos(pos, hit.visible.length, hit.w);
      buttons[hit.idx]?.style.setProperty("--thumb-shift", `${(hit.x - selCx).toFixed(2)}px`);
      hit.visible.forEach((stepIdx, p) => {
        buttons[stepIdx]?.classList.toggle("is-passed", centerForPos(p, hit.visible.length, hit.w) < hit.x - 8);
      });
    }
  });
  const finish = () => {
    const cur = drag;
    drag = null;
    staff.classList.remove("is-scrubbing");
    staff.style.removeProperty("--staff-preview");
    buttons.forEach(b => b.style.removeProperty("--thumb-shift"));
    if (cur && staff.hasPointerCapture(cur.id)) staff.releasePointerCapture(cur.id);
  };
  staff.addEventListener("pointerup", e => {
    if (drag?.id !== e.pointerId) return;
    const next = drag.moved ? resolvePointer(e.clientX).idx : drag.initial;
    finish();
    renderState();
    if (next >= 0) choose(next);
  });
  staff.addEventListener("pointercancel", e => { if (drag?.id === e.pointerId) { finish(); renderState(); } });
  staff.addEventListener("lostpointercapture", e => { if (drag?.id === e.pointerId) { finish(); renderState(); } });
  staff.addEventListener("click", e => {
    if (e.detail !== 0) return;
    const btn = e.target.closest("[data-orbit-index]");
    if (btn) choose(Number(btn.dataset.orbitIndex));
  });
  staff.addEventListener("keydown", e => {
    if (!["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown", "Home", "End"].includes(e.key)) return;
    e.preventDefault(); e.stopPropagation();
    const available = buttons.map((b, i) => (b.disabled || b.hidden ? -1 : i)).filter(i => i >= 0);
    if (!available.length) return;
    const at = available.indexOf(Number(e.target.closest("[data-orbit-index]")?.dataset.orbitIndex));
    const next = e.key === "Home" ? available[0] : e.key === "End" ? available.at(-1) :
      available[(at + (["ArrowRight", "ArrowDown"].includes(e.key) ? 1 : available.length - 1)) % available.length];
    choose(next);
    buttons[next]?.focus({ preventScroll: true });
  });
  defaultBtn?.addEventListener("click", () => { if (state.showDefault && state.effort) onEffort(null); });
  return {
    paint(next) {
      state = { ...state, ...next };
      renderState();
    },
  };
}

export function mountAureoleEffort(host, { onEffort, onHypernova, onSettings, ordinary = false, codex = false, kimi = false }) {
  if (kimi) return mountKimiStaffEffort(host, { onEffort });
  const steps = STEPS;
  const extraFor = levels => ordinary
    ? levels.filter(value => !CANONICAL.has(value) && !DEDICATED_MODES.has(value))
    : extraLevels(levels);
  host.classList.add("aureole-effort");
  host.classList.toggle("is-kimi-notes", kimi);
  host.innerHTML = `
    <div class="aureole-effort-head"><span>思考强度</span><span data-orbit-label></span></div>
    <div class="aureole-orbit-row">
      <div class="aureole-orbit" role="radiogroup" aria-label="${ordinary ? "思考强度" : "Aureole 思考强度"}">
        <div class="aureole-orbit-track" aria-hidden="true"><i></i></div>
        ${steps.map((step, idx) => `<button type="button" role="radio" aria-checked="false" data-orbit-index="${idx}" class="aureole-orbit-stop"><i></i>${svg(step.shape)}</button>`).join("")}
      </div>
      ${ordinary
        ? `<button type="button" role="switch" aria-checked="false" data-persistent-toggle class="aureole-persistent-toggle" aria-label="持续思考 (Persistent)" hidden><span class="aureole-persist-dormant">${persistDormant()}</span><span class="aureole-persist-active">${persistActive()}</span></button>`
        : `<button type="button" role="switch" aria-checked="false" data-persistent-toggle class="aureole-persistent-toggle" aria-label="持续思考 (Persistent)" hidden><span class="aureole-persist-dormant">${persistDormant()}</span><span class="aureole-persist-active">${persistActive()}</span></button><button type="button" role="switch" aria-checked="false" data-hypernova-toggle class="aureole-hypernova-toggle" aria-label="Hypernova"><span class="aureole-nova-four">${starFour()}</span><span class="aureole-nova-eight">${starEight()}</span></button>`}
    </div>
    <div class="aureole-effort-detail">
      <div class="aureole-extra-wrap" data-extra-label hidden>
        <span class="aureole-extra-title">模型专属档位</span>
        <div class="aureole-extra-select" data-extra-effort>
          <button type="button" class="aureole-extra-trigger" data-extra-trigger aria-haspopup="listbox" aria-expanded="false" aria-label="模型专属思考强度">
            <span data-extra-text>选择档位</span>
            <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true"><polyline points="6 9 12 15 18 9"/></svg>
          </button>
          <div class="aureole-extra-menu is-hidden" data-extra-menu role="listbox" aria-label="模型专属思考强度"></div>
        </div>
      </div>
      <span data-orbit-hint></span>
      ${ordinary ? `<button type="button" data-orbit-default class="btn btn-sm" hidden>跟随模型</button>` : `<button type="button" data-hypernova-settings class="btn btn-sm" hidden>路由设置</button>`}
    </div>`;
  const orbit = host.querySelector(".aureole-orbit");
  const track = host.querySelector(".aureole-orbit-track");
  const buttons = [...host.querySelectorAll("[data-orbit-index]")];
  const toggle = host.querySelector("[data-hypernova-toggle]");
  const persistToggle = host.querySelector("[data-persistent-toggle]");
  const extraWrap = host.querySelector("[data-extra-label]");
  const extraTrigger = host.querySelector("[data-extra-trigger]");
  const extraText = host.querySelector("[data-extra-text]");
  const extraMenu = host.querySelector("[data-extra-menu]");
  const hint = host.querySelector("[data-orbit-hint]");
  const settings = host.querySelector("[data-hypernova-settings]");
  const label = host.querySelector("[data-orbit-label]");
  const defaultBtn = host.querySelector("[data-orbit-default]");
  const closeExtraMenu = () => {
    extraMenu.classList.add("is-hidden");
    extraTrigger.setAttribute("aria-expanded", "false");
  };
  let state = { levels: [], effort: null, hypernova: false, toggleDisabled: false };
  let lastLevels = "";
  let lastRegularEffort = null;
  let prevHypernova = null;
  let prevPersistent = null;
  let novaAnimTimer = 0;
  let persistAnimTimer = 0;

  const visibleIndices = (levels) => STEPS.map((step, idx) => levels.includes(step.value) ? idx : -1).filter(idx => idx >= 0);
  const progressFor = (idx, visible) => {
    if (idx < 0 || !visible.length) return "0%";
    const pos = visible.indexOf(idx);
    if (pos < 0) return "0%";
    if (visible.length === 1) return "100%";
    if (pos === 0) return "20px";
    const r = pos / (visible.length - 1);
    return `calc(20px + ${r} * (100% - 20px))`;
  };
  const centerForPos = (pos, count, trackWidth) => {
    if (count <= 1) return trackWidth / 2;
    return 10 + (pos / (count - 1)) * (trackWidth - 20);
  };

  const triggerNovaTransition = (entering) => {
    clearTimeout(novaAnimTimer);
    host.classList.remove("is-hypernova-entering", "is-hypernova-exiting");
    void host.offsetWidth;
    host.classList.add(entering ? "is-hypernova-entering" : "is-hypernova-exiting");
    novaAnimTimer = setTimeout(() => {
      host.classList.remove("is-hypernova-entering", "is-hypernova-exiting");
    }, entering ? 680 : 480);
  };

  const triggerPersistTransition = (entering) => {
    clearTimeout(persistAnimTimer);
    host.classList.remove("is-persistent-entering", "is-persistent-exiting");
    void host.offsetWidth;
    host.classList.add(entering ? "is-persistent-entering" : "is-persistent-exiting");
    persistAnimTimer = setTimeout(() => {
      host.classList.remove("is-persistent-entering", "is-persistent-exiting");
    }, entering ? 680 : 480);
  };

  const renderState = (previewIdx = null, dragX = null, trackW = 0) => {
    const { levels, effort, hypernova, toggleDisabled } = state;
    const supportsPersistent = levels.includes("persistent");
    const persistent = !hypernova && supportsPersistent && effort === "persistent";
    const modeLocked = hypernova || persistent;
    if (effort && effort !== "persistent" && levels.includes(effort)) {
      lastRegularEffort = effort;
    }
    const visible = visibleIndices(levels);
    const savedSelected = STEPS.findIndex(step => step.value === effort && levels.includes(effort));
    const selected = previewIdx !== null ? previewIdx : savedSelected;
    const selectedPos = visible.indexOf(selected);
    const displayEffort = previewIdx !== null ? STEPS[previewIdx].value : effort;
    if (prevHypernova !== null && prevHypernova !== hypernova) {
      triggerNovaTransition(hypernova);
    }
    prevHypernova = hypernova;
    if (prevPersistent !== null && prevPersistent !== persistent) {
      triggerPersistTransition(persistent);
    }
    prevPersistent = persistent;
    const isPeak = !modeLocked && (
      codex
        ? displayEffort === "ultra"
        : (visible.length > 1 && selected >= 0 && selected === visible[visible.length - 1])
    );
    host.classList.toggle("is-hypernova", hypernova);
    host.classList.toggle("is-persistent", persistent);
    host.classList.toggle("is-max", displayEffort === "max" && !modeLocked);
    host.classList.toggle("is-ultra", displayEffort === "ultra" && !modeLocked);
    host.classList.toggle("is-peak", isPeak);
    orbit.classList.toggle("is-single", visible.length === 1);
    if (ordinary) orbit.parentElement.hidden = !visible.length && !supportsPersistent;
    orbit.style.setProperty("--orbit-progress", modeLocked ? "100%" : progressFor(savedSelected, visible));
    buttons.forEach((button, idx) => {
      const supported = levels.includes(STEPS[idx].value);
      // The moving thumb is a visual preview only. The radio semantics
      // and tab stop describe the committed provider effort until pointerup.
      const active = selected === idx && !modeLocked;
      const checked = savedSelected === idx && !modeLocked;
      const pos = visible.indexOf(idx);
      let passed = false;
      if (!modeLocked && supported) {
        if (dragX !== null && trackW > 0) {
          passed = centerForPos(pos, visible.length, trackW) < dragX - 6;
        } else {
          passed = selectedPos >= 0 && pos >= 0 && pos < selectedPos;
        }
      }
      button.hidden = !supported;
      button.disabled = modeLocked || !supported;
      button.setAttribute("aria-checked", String(checked));
      button.classList.toggle("is-selected", active);
      button.classList.toggle("is-passed", passed);
      if (active && dragX !== null && trackW > 0) {
        const selCx = centerForPos(pos, visible.length, trackW);
        button.style.setProperty("--thumb-shift", `${(dragX - selCx).toFixed(2)}px`);
      } else {
        button.style.removeProperty("--thumb-shift");
      }
      const desc = steps[idx].name + " · " + (supported ? LABELS[steps[idx].value] : LABELS[steps[idx].value] + "（当前模型不支持）");
      button.setAttribute("aria-label", desc);
      button.title = desc;
      button.tabIndex = !button.disabled && (checked || (savedSelected < 0 && visible[0] === idx)) ? 0 : -1;
    });
    const additional = extraFor(levels);
    const selectedExtra = additional.includes(effort) ? effort : "";
    const exactSig = JSON.stringify([additional, selectedExtra]);
    if (exactSig !== lastLevels) {
      lastLevels = exactSig;
      extraMenu.innerHTML = additional.map(value => {
        const active = value === selectedExtra;
        const text = LABELS[value] || value;
        return `<button type="button" role="option" aria-selected="${active}" class="aureole-extra-option${active ? " is-active" : ""}" data-extra-value="${value.replace(/"/g, "&quot;")}"><span>${text}</span>${active ? '<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" aria-hidden="true"><polyline points="20 6 9 17 4 12"/></svg>' : ""}</button>`;
      }).join("");
    }
    extraWrap.hidden = !additional.length || modeLocked;
    extraTrigger.disabled = modeLocked || !additional.length;
    extraText.textContent = selectedExtra ? (LABELS[selectedExtra] || selectedExtra) : "选择档位";
    extraTrigger.classList.toggle("has-value", Boolean(selectedExtra));
    if (extraWrap.hidden) closeExtraMenu();
    if (persistToggle) {
      persistToggle.hidden = !supportsPersistent || hypernova;
      persistToggle.disabled = hypernova;
      persistToggle.setAttribute("aria-checked", String(persistent));
      persistToggle.title = persistent ? "关闭持续思考，恢复普通思考强度" : "开启持续思考 (Persistent)";
    }
    if (toggle) {
      toggle.disabled = toggleDisabled;
      toggle.setAttribute("aria-checked", String(hypernova));
      toggle.title = state.disabledReason || (hypernova ? "关闭 Hypernova，恢复普通思考强度" : "开启 Hypernova 对齐计划与路由");
    }
    if (settings) settings.hidden = !hypernova || !onSettings;
    if (defaultBtn) {
      defaultBtn.hidden = !state.showDefault;
      defaultBtn.setAttribute("aria-pressed", String(!effort));
    }
    label.textContent = hypernova ? "Hypernova" : persistent ? "持续" : (LABELS[displayEffort] || displayEffort || "模型默认");
    hint.textContent = hypernova
      ? "使用任务路由"
      : persistent
        ? "持续深度思考 · 再次点击无限按钮退出"
        : effort && !levels.includes(effort)
          ? "原档位未在当前模型声明；请选择可用档位"
          : !levels.length
            ? "模型未声明可选档位"
            : ordinary && !visible.length && !supportsPersistent
              ? "选择模型支持的档位"
              : "点击或拖动轨道切换思考强度";
  };

  const paint = (next) => {
    const nextState = { ...state, ...next, ...(ordinary ? { hypernova: false } : {}) };
    // Never commit a drag against a changed capability set or newer mode.
    if (drag && (nextState.effort !== state.effort ||
        nextState.hypernova !== state.hypernova ||
        JSON.stringify(nextState.levels) !== JSON.stringify(state.levels))) {
      finishDrag();
    }
    state = nextState;
    if (drag?.moved && drag.hit) renderState(drag.hit.idx, drag.hit.x, drag.hit.w);
    else renderState();
  };

  const choose = (idx) => {
    if (buttons[idx]?.disabled) return;
    const value = STEPS[idx].value;
    if (!state.levels.includes(value)) return;
    if (value !== state.effort) onEffort(value);
  };

  // Continuous pointer capture dragging: thumb and fill glide with the pointer
  // and soften into the nearest supported stop on release.
  let drag = null;
  const resolvePointer = (clientX) => {
    const visible = visibleIndices(state.levels);
    const r = track.getBoundingClientRect();
    const w = Math.max(20, r.width);
    const x = Math.max(10, Math.min(w - 10, clientX - r.left));
    let best = visible[0] ?? -1, dist = Infinity;
    visible.forEach((stepIdx, pos) => {
      const d = Math.abs(x - centerForPos(pos, visible.length, w));
      if (d < dist) { best = stepIdx; dist = d; }
    });
    return { x, w, idx: best };
  };
  const finishDrag = () => {
    const current = drag;
    drag = null;
    orbit.classList.remove("is-scrubbing");
    orbit.style.removeProperty("--orbit-preview");
    buttons.forEach(b => b.style.removeProperty("--thumb-shift"));
    if (current && orbit.hasPointerCapture(current.id)) orbit.releasePointerCapture(current.id);
    return current;
  };
  orbit.addEventListener("pointerdown", e => {
    if (!e.isPrimary || e.button !== 0 || state.hypernova || state.effort === "persistent" || !visibleIndices(state.levels).length) return;
    const start = e.target.closest("[data-orbit-index]");
    if (start?.disabled || start?.hidden) return;
    const hit = resolvePointer(e.clientX);
    if (hit.idx < 0) return;
    drag = { id: e.pointerId, startX: e.clientX, initial: start ? Number(start.dataset.orbitIndex) : hit.idx, moved: false };
    orbit.setPointerCapture(e.pointerId);
  });
  orbit.addEventListener("pointermove", e => {
    if (drag?.id !== e.pointerId) return;
    if (!drag.moved && Math.abs(e.clientX - drag.startX) < 3) return;
    if (!drag.moved) {
      drag.moved = true;
      orbit.classList.add("is-scrubbing");
    }
    const hit = resolvePointer(e.clientX);
    if (hit.idx < 0) return;
    drag.hit = hit;
    orbit.style.setProperty("--orbit-preview", `${(hit.x + 10).toFixed(2)}px`);
    renderState(hit.idx, hit.x, hit.w);
  });
  orbit.addEventListener("pointerup", e => {
    if (drag?.id !== e.pointerId) return;
    const next = drag.moved ? resolvePointer(e.clientX).idx : drag.initial;
    finishDrag();
    renderState();
    if (next >= 0 && !state.hypernova && state.effort !== "persistent") choose(next);
  });
  orbit.addEventListener("pointercancel", e => { if (drag?.id === e.pointerId) { finishDrag(); renderState(); } });
  orbit.addEventListener("lostpointercapture", e => { if (drag?.id === e.pointerId) { finishDrag(); renderState(); } });
  orbit.addEventListener("click", e => {
    // Captured pointerup handles physical clicks, while keyboard/AT-generated
    // clicks still need the ordinary radio activation path.
    if (e.detail !== 0) return;
    const button = e.target.closest("[data-orbit-index]");
    if (button) choose(Number(button.dataset.orbitIndex));
  });
  orbit.addEventListener("keydown", e => {
    if (!["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown", "Home", "End"].includes(e.key)) return;
    e.preventDefault(); e.stopPropagation();
    const available = buttons.map((b, i) => b.disabled || b.hidden ? -1 : i).filter(i => i >= 0);
    if (!available.length) return;
    const at = available.indexOf(Number(e.target.closest("[data-orbit-index]")?.dataset.orbitIndex));
    const next = e.key === "Home" ? available[0] : e.key === "End" ? available.at(-1) :
      available[(at + (["ArrowRight", "ArrowDown"].includes(e.key) ? 1 : available.length - 1)) % available.length];
    choose(next);
    buttons[next]?.focus({ preventScroll: true });
  });
  const onDocPointerDown = (e) => {
    if (!host.isConnected) { document.removeEventListener("pointerdown", onDocPointerDown); return; }
    if (!extraWrap.contains(e.target)) closeExtraMenu();
  };
  document.addEventListener("pointerdown", onDocPointerDown);
  extraTrigger.addEventListener("click", (e) => {
    e.stopPropagation();
    if (extraTrigger.disabled) return;
    const opening = extraMenu.classList.contains("is-hidden");
    extraMenu.classList.toggle("is-hidden", !opening);
    extraTrigger.setAttribute("aria-expanded", String(opening));
    if (opening) {
      (extraMenu.querySelector(".is-active") || extraMenu.querySelector("[data-extra-value]"))?.focus({ preventScroll: true });
    }
  });
  extraMenu.addEventListener("click", (e) => {
    e.stopPropagation();
    const opt = e.target.closest("[data-extra-value]");
    if (!opt) return;
    const value = opt.dataset.extraValue;
    closeExtraMenu();
    extraTrigger.focus({ preventScroll: true });
    if (!state.hypernova && state.effort !== "persistent" && extraFor(state.levels).includes(value)) onEffort(value);
  });
  extraWrap.addEventListener("keydown", (e) => {
    if (e.key === "Escape" && !extraMenu.classList.contains("is-hidden")) {
      e.preventDefault(); e.stopPropagation();
      closeExtraMenu();
      extraTrigger.focus({ preventScroll: true });
      return;
    }
    if (!["ArrowUp", "ArrowDown"].includes(e.key)) return;
    e.stopPropagation();
    if (extraMenu.classList.contains("is-hidden")) return;
    e.preventDefault();
    const opts = [...extraMenu.querySelectorAll("[data-extra-value]")];
    if (!opts.length) return;
    const idx = opts.indexOf(document.activeElement);
    const next = e.key === "ArrowDown" ? (idx + 1) % opts.length : (idx - 1 + opts.length) % opts.length;
    opts[next]?.focus({ preventScroll: true });
  });
  persistToggle?.addEventListener("click", () => {
    if (state.hypernova || !state.levels.includes("persistent")) return;
    if (state.effort === "persistent") {
      const visible = visibleIndices(state.levels);
      const fallback = (lastRegularEffort && lastRegularEffort !== "persistent" && state.levels.includes(lastRegularEffort))
        ? lastRegularEffort
        : ["ultra", "max", "xhigh", "high", "medium", "low"].find(v => state.levels.includes(v))
          ?? (visible.length ? STEPS[visible.at(-1)].value : null);
      onEffort(fallback);
    } else {
      onEffort("persistent");
    }
  });
  toggle?.addEventListener("click", () => onHypernova?.(!state.hypernova));
  settings?.addEventListener("click", () => onSettings?.());
  defaultBtn?.addEventListener("click", () => { if (state.showDefault && state.effort) onEffort(null); });
  return { paint };
}
