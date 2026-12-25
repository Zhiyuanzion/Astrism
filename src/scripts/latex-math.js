// Zero-dependency offline LaTeX-to-MathML renderer for WebView2 / Chromium.
// Supports $$...$$, \[...\], $...$, \(...\) without external CDNs or fonts.

function escXml(s) {
  return String(s ?? "")
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");
}

const GREEK = {
  alpha: "α", beta: "β", gamma: "γ", delta: "δ", epsilon: "ϵ", varepsilon: "ε",
  zeta: "ζ", eta: "η", theta: "θ", vartheta: "ϑ", iota: "ι", kappa: "κ",
  lambda: "λ", mu: "μ", nu: "ν", xi: "ξ", omicron: "ο", pi: "π", varpi: "ϖ",
  rho: "ρ", varrho: "ϱ", sigma: "σ", varsigma: "ς", tau: "τ", upsilon: "υ",
  phi: "ϕ", varphi: "φ", chi: "χ", psi: "ψ", omega: "ω",
  Gamma: "Γ", Delta: "Δ", Theta: "Θ", Lambda: "Λ", Xi: "Ξ", Pi: "Π",
  Sigma: "Σ", Upsilon: "Υ", Phi: "Φ", Psi: "Ψ", Omega: "Ω",
};

const SYMBOLS = {
  // Binary operators & arithmetic
  times: "×", cdot: "⋅", div: "÷", pm: "±", mp: "∓", ast: "∗", star: "⋆",
  circ: "∘", bullet: "•", oplus: "⊕", ominus: "⊖", otimes: "⊗", odot: "⊙",
  dagger: "†", ddagger: "‡", setminus: "∖", smallsetminus: "∖",
  // Relations
  le: "≤", leq: "≤", leqslant: "⩽", ge: "≥", geq: "≥", geqslant: "⩾",
  ne: "≠", neq: "≠", approx: "≈", equiv: "≡", sim: "∼", simeq: "≃",
  cong: "≅", propto: "∝", ll: "≪", gg: "≫", prec: "≺", succ: "≻",
  preceq: "⪯", succeq: "⪰", mid: "∣", nmid: "∤", parallel: "∥", perp: "⊥",
  models: "⊨", vdash: "⊢", dashv: "⊣", bowtie: "⋈",
  // Arrows
  to: "→", rightarrow: "→", gets: "←", leftarrow: "←", leftrightarrow: "↔",
  Rightarrow: "⇒", Leftarrow: "⇐", Leftrightarrow: "⇔", implies: "⟹", iff: "⟺",
  longrightarrow: "⟶", longleftarrow: "⟵", longleftrightarrow: "⟷",
  Longrightarrow: "⟹", Longleftarrow: "⟸", Longleftrightarrow: "⟺",
  mapsto: "↦", longmapsto: "⟼", uparrow: "↑", downarrow: "↓", updownarrow: "↕",
  nearrow: "↗", searrow: "↘", swarrow: "↙", nwarrow: "↖",
  // Set & logic
  in: "∈", notin: "∉", ni: "∋", subset: "⊂", subseteq: "⊆", supset: "⊃",
  supseteq: "⊇", nsubset: "⊄", cup: "∪", cap: "∩", sqcup: "⊔", sqcap: "⊓",
  emptyset: "∅", varnothing: "∅", forall: "∀", exists: "∃", nexists: "∄",
  neg: "¬", lnot: "¬", land: "∧", wedge: "∧", lor: "∨", vee: "∨",
  top: "⊤", bot: "⊥", therefore: "∴", because: "∵",
  // Dots & misc
  ldots: "…", dots: "…", cdots: "⋯", vdots: "⋮", ddots: "⋱",
  infty: "∞", partial: "∂", nabla: "∇", ell: "ℓ", hbar: "ℏ",
  Re: "ℜ", Im: "ℑ", aleph: "ℵ", wp: "℘", angle: "∠", triangle: "△",
  square: "□", diamond: "◇", flat: "♭", natural: "♮", sharp: "♯",
  checkmark: "✓", degree: "°", prime: "′", backslash: "\\",
  // Delimiters
  langle: "⟨", rangle: "⟩", lfloor: "⌊", rfloor: "⌋", lceil: "⌈", rceil: "⌉",
  vert: "|", Vert: "‖", lvert: "|", rvert: "|", lVert: "‖", rVert: "‖",
  "{": "{", "}": "}", "%": "%", "#": "#", "&": "&", _: "_", $: "$",
};

const BIG_OPS = {
  sum: "∑", prod: "∏", coprod: "∐",
  int: "∫", iint: "∬", iiint: "∭", oint: "∮",
  bigcup: "⋃", bigcap: "⋂", bigoplus: "⨁", bigotimes: "⨂",
  bigvee: "⋁", bigwedge: "⋀", bigsqcup: "⨆",
};

const LIMIT_FUNCS = new Set([
  "lim", "limsup", "liminf", "sup", "inf", "max", "min", "argmax", "argmin", "Pr", "det", "gcd",
]);

const NAMED_FUNCS = new Set([
  "sin", "cos", "tan", "cot", "sec", "csc",
  "arcsin", "arccos", "arctan", "sinh", "cosh", "tanh", "coth",
  "exp", "ln", "log", "lg", "arg", "deg", "dim", "hom", "ker", "mod", "rank", "tr", "Var", "Cov", "E",
]);

const BLACKBOARD = {
  A: "𝔸", B: "𝔹", C: "ℂ", D: "𝔻", E: "𝔼", F: "𝔽", G: "𝔾", H: "ℍ", I: "𝕀",
  J: "𝕁", K: "𝕂", L: "𝕃", M: "𝕄", N: "ℕ", O: "𝕆", P: "ℙ", Q: "ℚ", R: "ℝ",
  S: "𝕊", T: "𝕋", U: "𝕌", V: "𝕍", W: "𝕎", X: "𝕏", Y: "𝕐", Z: "ℤ",
  "0": "𝟘", "1": "𝟙", "2": "𝟚",
};

const CALLIGRAPHIC = {
  A: "𝒜", B: "ℬ", C: "𝒞", D: "𝒟", E: "ℰ", F: "ℱ", G: "𝒢", H: "ℋ", I: "ℐ",
  J: "𝒥", K: "𝒦", L: "ℒ", M: "ℳ", N: "𝒩", O: "𝒪", P: "𝒫", Q: "𝒬", R: "ℛ",
  S: "𝒮", T: "𝒯", U: "𝒰", V: "𝒱", W: "𝒲", X: "𝒳", Y: "𝒴", Z: "𝒵",
};

const ACCENTS = {
  hat: "^", widehat: "^", bar: "¯", overline: "¯", vec: "→",
  tilde: "~", widetilde: "~", dot: "˙", ddot: "¨", check: "ˇ", breve: "˘", acute: "´", grave: "`",
};

const SPACES = {
  ",": "0.17em", ":": "0.22em", ";": "0.28em", "!": "-0.17em",
  " ": "0.25em", quad: "1em", qquad: "2em", enspace: "0.5em", thinspace: "0.17em",
};

const ENV_DELIMS = {
  matrix: ["", ""],
  smallmatrix: ["", ""],
  pmatrix: ["(", ")"],
  bmatrix: ["[", "]"],
  Bmatrix: ["{", "}"],
  vmatrix: ["|", "|"],
  Vmatrix: ["‖", "‖"],
  cases: ["{", ""],
};

function tokenize(tex) {
  const tokens = [];
  let i = 0;
  const len = tex.length;
  while (i < len) {
    const ch = tex[i];
    if (/\s/.test(ch)) {
      i++;
      continue;
    }
    if (ch === "\\") {
      if (i + 1 >= len) {
        i++;
        break;
      }
      const next = tex[i + 1];
      if (/[a-zA-Z]/.test(next)) {
        let j = i + 1;
        while (j < len && /[a-zA-Z]/.test(tex[j])) j++;
        // Include optional trailing * (e.g. \operatorname* or \sin*)
        if (j < len && tex[j] === "*") j++;
        tokens.push({ type: "cmd", value: tex.slice(i + 1, j) });
        i = j;
      } else {
        tokens.push({ type: "cmd", value: next });
        i += 2;
      }
      continue;
    }
    if (ch === "{" || ch === "}" || ch === "^" || ch === "_" || ch === "&") {
      tokens.push({ type: ch, value: ch });
      i++;
      continue;
    }
    if (/[0-9]/.test(ch)) {
      let j = i;
      while (j < len && /[0-9.]/.test(tex[j])) j++;
      tokens.push({ type: "num", value: tex.slice(i, j) });
      i = j;
      continue;
    }
    if (/[a-zA-Z]/.test(ch)) {
      tokens.push({ type: "ident", value: ch });
      i++;
      continue;
    }
    tokens.push({ type: "op", value: ch });
    i++;
  }
  return tokens;
}

function createParser(tokens, displayMode) {
  let pos = 0;

  const peek = (offset = 0) => tokens[pos + offset];
  const next = () => tokens[pos++];

  function readRawGroupText() {
    const tok = peek();
    if (!tok) return "";
    if (tok.type === "{") {
      next();
      let depth = 1;
      const parts = [];
      while (pos < tokens.length && depth > 0) {
        const t = next();
        if (t.type === "{") {
          depth++;
          parts.push("{");
        } else if (t.type === "}") {
          depth--;
          if (depth > 0) parts.push("}");
        } else if (t.type === "cmd") {
          if (Object.hasOwn(SYMBOLS, t.value)) parts.push(SYMBOLS[t.value]);
          else if (Object.hasOwn(GREEK, t.value)) parts.push(GREEK[t.value]);
          else if (t.value === " ") parts.push(" ");
          else parts.push(t.value);
        } else {
          parts.push(t.value);
        }
      }
      return parts.join("");
    }
    const single = next();
    return single.value || "";
  }

  function readOptionalBracket() {
    if (peek()?.type === "op" && peek().value === "[") {
      next();
      const parts = [];
      while (pos < tokens.length) {
        const t = peek();
        if (t.type === "op" && t.value === "]") {
          next();
          break;
        }
        parts.push(parseItem());
      }
      return parts.length === 1 ? parts[0] : `<mrow>${parts.join("")}</mrow>`;
    }
    return null;
  }

  function readDelimiterChar() {
    const t = next();
    if (!t) return "";
    if (t.type === "op" && t.value === ".") return "";
    if (t.type === "cmd") {
      if (t.value === ".") return "";
      if (Object.hasOwn(SYMBOLS, t.value)) return SYMBOLS[t.value];
      return t.value;
    }
    return t.value || "";
  }

  function parseGroup(stopAt = null) {
    const nodes = [];
    while (pos < tokens.length) {
      const t = peek();
      if (t.type === "}") {
        if (!stopAt) next();
        break;
      }
      if (stopAt && stopAt(t)) break;
      const item = parseItem();
      if (item) nodes.push(item);
    }
    if (!nodes.length) return "<mrow></mrow>";
    return nodes.length === 1 ? nodes[0] : `<mrow>${nodes.join("")}</mrow>`;
  }

  function parseArg() {
    const t = peek();
    if (!t) return "<mrow></mrow>";
    if (t.type === "{") {
      next();
      return parseGroup();
    }
    return parseAtom();
  }

  function parseEnvironment(envName) {
    // Skip optional column alignment spec for \begin{array}{ccc}
    if (envName === "array" && peek()?.type === "{") {
      readRawGroupText();
    }
    const rows = [];
    let currentRow = [];
    let currentCell = [];

    const flushCell = () => {
      const cellHtml = !currentCell.length
        ? "<mrow></mrow>"
        : currentCell.length === 1
          ? currentCell[0]
          : `<mrow>${currentCell.join("")}</mrow>`;
      currentRow.push(`<mtd>${cellHtml}</mtd>`);
      currentCell = [];
    };
    const flushRow = () => {
      flushCell();
      rows.push(`<mtr>${currentRow.join("")}</mtr>`);
      currentRow = [];
    };

    while (pos < tokens.length) {
      const t = peek();
      if (t.type === "cmd" && t.value === "end") {
        next();
        readRawGroupText();
        break;
      }
      if (t.type === "&") {
        next();
        flushCell();
        continue;
      }
      if (t.type === "cmd" && t.value === "\\") {
        next();
        readOptionalBracket(); // skip optional \\[4pt]
        flushRow();
        continue;
      }
      const item = parseItem();
      if (item) currentCell.push(item);
    }
    if (currentCell.length || currentRow.length) {
      flushRow();
    }

    const table = `<mtable>${rows.join("")}</mtable>`;
    const delims = ENV_DELIMS[envName];
    if (delims) {
      const [l, r] = delims;
      return `<mrow>${l ? `<mo stretchy="true">${escXml(l)}</mo>` : ""}${table}${r ? `<mo stretchy="true">${escXml(r)}</mo>` : ""}</mrow>`;
    }
    return table;
  }

  function parseAtom() {
    const t = next();
    if (!t) return "";

    if (t.type === "{") {
      return parseGroup();
    }
    if (t.type === "num") {
      return `<mn>${escXml(t.value)}</mn>`;
    }
    if (t.type === "ident") {
      return `<mi>${escXml(t.value)}</mi>`;
    }
    if (t.type === "op") {
      const ch = t.value === "-" ? "−" : t.value;
      return `<mo>${escXml(ch)}</mo>`;
    }
    if (t.type === "cmd") {
      const c = t.value;

      if (c === "frac" || c === "dfrac" || c === "tfrac") {
        const num = parseArg();
        const den = parseArg();
        return `<mfrac>${num}${den}</mfrac>`;
      }
      if (c === "binom" || c === "dbinom" || c === "tbinom") {
        const num = parseArg();
        const den = parseArg();
        return `<mrow><mo stretchy="true">(</mo><mfrac linethickness="0">${num}${den}</mfrac><mo stretchy="true">)</mo></mrow>`;
      }
      if (c === "sqrt") {
        const idx = readOptionalBracket();
        const body = parseArg();
        return idx ? `<mroot>${body}${idx}</mroot>` : `<msqrt>${body}</msqrt>`;
      }
      if (c === "left") {
        const leftDelim = readDelimiterChar();
        const inner = parseGroup((tok) => tok.type === "cmd" && tok.value === "right");
        let rightDelim = "";
        if (peek()?.type === "cmd" && peek().value === "right") {
          next();
          rightDelim = readDelimiterChar();
        }
        return `<mrow>${leftDelim ? `<mo stretchy="true">${escXml(leftDelim)}</mo>` : ""}${inner}${rightDelim ? `<mo stretchy="true">${escXml(rightDelim)}</mo>` : ""}</mrow>`;
      }
      if (c === "right") {
        readDelimiterChar();
        return "";
      }
      if (c === "big" || c === "Big" || c === "bigg" || c === "Bigg" || c === "bigl" || c === "bigr" || c === "Bigl" || c === "Bigr") {
        const d = readDelimiterChar();
        return d ? `<mo stretchy="true">${escXml(d)}</mo>` : "";
      }
      if (c === "begin") {
        const envName = readRawGroupText().trim();
        return parseEnvironment(envName);
      }
      if (c === "text" || c === "textrm" || c === "mbox" || c === "hbox") {
        return `<mtext>${escXml(readRawGroupText())}</mtext>`;
      }
      if (c === "textbf") {
        return `<mtext mathvariant="bold">${escXml(readRawGroupText())}</mtext>`;
      }
      if (c === "textit") {
        return `<mtext mathvariant="italic">${escXml(readRawGroupText())}</mtext>`;
      }
      if (c === "operatorname" || c === "operatorname*") {
        return `<mi mathvariant="normal">${escXml(readRawGroupText())}</mi>`;
      }
      if (c === "mathbb") {
        const raw = readRawGroupText();
        const mapped = [...raw].map((ch) => BLACKBOARD[ch] || ch).join("");
        return `<mi mathvariant="normal">${escXml(mapped)}</mi>`;
      }
      if (c === "mathcal" || c === "mathscr") {
        const raw = readRawGroupText();
        const mapped = [...raw].map((ch) => CALLIGRAPHIC[ch] || ch).join("");
        return `<mi mathvariant="normal">${escXml(mapped)}</mi>`;
      }
      if (c === "mathbf" || c === "boldsymbol" || c === "bm") {
        return `<mstyle mathvariant="bold">${parseArg()}</mstyle>`;
      }
      if (c === "mathrm") {
        return `<mstyle mathvariant="normal">${parseArg()}</mstyle>`;
      }
      if (c === "mathit") {
        return `<mstyle mathvariant="italic">${parseArg()}</mstyle>`;
      }
      if (c === "mathsf") {
        return `<mstyle mathvariant="sans-serif">${parseArg()}</mstyle>`;
      }
      if (c === "mathtt") {
        return `<mstyle mathvariant="monospace">${parseArg()}</mstyle>`;
      }
      if (c === "underline") {
        return `<munder>${parseArg()}<mo stretchy="true">_</mo></munder>`;
      }
      if (c === "overbrace") {
        return `<mover>${parseArg()}<mo stretchy="true">⏞</mo></mover>`;
      }
      if (c === "underbrace") {
        return `<munder>${parseArg()}<mo stretchy="true">⏟</mo></munder>`;
      }
      if (c === "overset") {
        const over = parseArg();
        const base = parseArg();
        return `<mover>${base}${over}</mover>`;
      }
      if (c === "underset") {
        const under = parseArg();
        const base = parseArg();
        return `<munder>${base}${under}</munder>`;
      }
      if (c === "color" || c === "textcolor") {
        const col = readRawGroupText();
        if (c === "textcolor") {
          const body = parseArg();
          return `<mstyle mathcolor="${escXml(col)}">${body}</mstyle>`;
        }
        return "";
      }
      if (Object.hasOwn(ACCENTS, c)) {
        const body = parseArg();
        return `<mover accent="true">${body}<mo>${escXml(ACCENTS[c])}</mo></mover>`;
      }
      if (Object.hasOwn(SPACES, c)) {
        return `<mspace width="${SPACES[c]}"/>`;
      }
      if (c === "displaystyle" || c === "textstyle" || c === "limits" || c === "nolimits" || c === "notag" || c === "nonumber") {
        return "";
      }
      if (Object.hasOwn(BIG_OPS, c)) {
        return `<mo largeop="true" movablelimits="true" data-bigop="1">${BIG_OPS[c]}</mo>`;
      }
      if (LIMIT_FUNCS.has(c)) {
        return `<mo movablelimits="true" data-bigop="1">${escXml(c)}</mo>`;
      }
      if (NAMED_FUNCS.has(c)) {
        return `<mi mathvariant="normal">${escXml(c)}</mi>`;
      }
      if (c === "pmod") {
        return `<mrow><mspace width="0.4em"/><mo>(</mo><mi mathvariant="normal">mod</mi><mspace width="0.25em"/>${parseArg()}<mo>)</mo></mrow>`;
      }
      if (Object.hasOwn(GREEK, c)) {
        return `<mi>${GREEK[c]}</mi>`;
      }
      if (Object.hasOwn(SYMBOLS, c)) {
        return `<mo>${escXml(SYMBOLS[c])}</mo>`;
      }
      if (c === "\\") {
        return "<mspace linebreak=\"newline\"/>";
      }
      // Fallback for unknown command: render cleanly as upright identifier
      return `<mi mathvariant="normal">${escXml(c)}</mi>`;
    }

    return "";
  }

  function parseItem() {
    let base = parseAtom();
    if (!base) return "";

    let sub = null;
    let sup = null;
    while (peek()?.type === "_" || peek()?.type === "^") {
      const op = next().type;
      if (op === "_") sub = parseArg();
      else sup = parseArg();
    }

    if (sub === null && sup === null) return base;

    const isBigOp = displayMode && base.includes('data-bigop="1"');
    if (sub !== null && sup !== null) {
      return isBigOp ? `<munderover>${base}${sub}${sup}</munderover>` : `<msubsup>${base}${sub}${sup}</msubsup>`;
    }
    if (sub !== null) {
      return isBigOp ? `<munder>${base}${sub}</munder>` : `<msub>${base}${sub}</msub>`;
    }
    return isBigOp ? `<mover>${base}${sup}</mover>` : `<msup>${base}${sup}</msup>`;
  }

  return parseGroup;
}

export function renderLatexToMathML(rawTex, displayMode = false) {
  const tex = String(rawTex ?? "").trim();
  if (!tex) return "";
  try {
    const tokens = tokenize(tex);
    const parse = createParser(tokens, displayMode);
    const body = parse();
    const displayAttr = displayMode ? ' display="block"' : ' display="inline"';
    const wrapTag = displayMode ? "div" : "span";
    const wrapCls = displayMode ? "md-math-block" : "md-math-inline";
    return `<${wrapTag} class="${wrapCls}"><math xmlns="http://www.w3.org/1998/Math/MathML"${displayAttr}>${body}</math></${wrapTag}>`;
  } catch {
    return `<code class="md-math-fallback">${escXml(tex)}</code>`;
  }
}

/**
 * Extract display math ($$...$$ and \[...\]) from raw (unescaped) markdown text
 * while keeping fenced code blocks intact. Returns { text, blocks }.
 */
export function extractDisplayMath(rawText) {
  const blocks = [];
  // First protect fenced code blocks so math inside ```...``` is never touched.
  const fenced = [];
  let text = String(rawText ?? "").replace(/```[^\n]*\n[\s\S]*?```/g, (m) => {
    const idx = fenced.length;
    fenced.push(m);
    return `\u0002FENCE_${idx}\u0002`;
  });

  // Match $$...$$ (multi-line or single-line)
  text = text.replace(/\$\$([\s\S]+?)\$\$/g, (_, expr) => {
    const idx = blocks.length;
    blocks.push(renderLatexToMathML(expr, true));
    return `\n\u0000MATHBLK_${idx}\u0000\n`;
  });

  // Match \[...\] (multi-line or single-line)
  text = text.replace(/\\\[([\s\S]+?)\\\]/g, (_, expr) => {
    const idx = blocks.length;
    blocks.push(renderLatexToMathML(expr, true));
    return `\n\u0000MATHBLK_${idx}\u0000\n`;
  });

  // Restore fenced code blocks
  text = text.replace(/\u0002FENCE_(\d+)\u0002/g, (_, idx) => fenced[Number(idx)] || "");
  return { text, blocks };
}

/**
 * Render inline math (\(...\) and $...$) inside a line that has already had
 * inline `code` spans replaced by placeholders and HTML-escaped.
 * Unescapes HTML entities inside the math expression before compiling to MathML.
 */
function unescapeBasicHtml(s) {
  return String(s)
    .replace(/&lt;/g, "<")
    .replace(/&gt;/g, ">")
    .replace(/&quot;/g, '"')
    .replace(/&#39;/g, "'")
    .replace(/&amp;/g, "&");
}

export function renderInlineMath(escapedLine, pushPlaceholder) {
  let s = String(escapedLine ?? "");

  // 1. \( ... \) inline math
  s = s.replace(/\\\((.+?)\\\)/g, (_, expr) => {
    return pushPlaceholder(renderLatexToMathML(unescapeBasicHtml(expr), false));
  });

  // 2. $ ... $ inline math (avoid currency like "$10 to $20" or escaped \$)
  // Rules: not preceded by \, opening $ not followed by whitespace, closing $ not preceded by whitespace or \,
  // closing $ not immediately followed by a digit (avoids "$5 $10" false positives).
  s = s.replace(/(^|[^\\$])\$(?!\s)((?:\\\$|[^$\n])+?)(?<!\s|\\)\$(?!\d)/g, (full, prefix, expr) => {
    // Reject pure currency range like "19.99 to " or "100 "
    const rawExpr = unescapeBasicHtml(expr).trim();
    if (!rawExpr) return full;
    if (/^\d[\d,.\s]*(?:to|-|–|—)\s*$/i.test(rawExpr)) return full;
    return `${prefix}${pushPlaceholder(renderLatexToMathML(rawExpr, false))}`;
  });

  // 3. Unescape literal \$ -> $
  s = s.replace(/\\\$/g, "$");

  return s;
}
