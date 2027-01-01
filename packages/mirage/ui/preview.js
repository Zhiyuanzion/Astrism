// Browser preview fixture for Mirage plugin (no Tauri backend required).
const STORAGE_KEY = "hub.mirage.preview.v1";

const BUILTIN_CATALOG = [
  { key: "nexus", label: "Stella 主控", kind: "hub", injection_mode: "hub-system-prompt", available: true },
  { key: "swarm", label: "Galaxia 协作", kind: "hub", injection_mode: "swarm-context", available: true },
  { key: "claude", label: "Claude Code", kind: "agent", injection_mode: "native-system-prompt", available: true },
  { key: "codex", label: "Codex", kind: "agent", injection_mode: "native-system-prompt", available: true },
  { key: "agy", label: "Antigravity", kind: "agent", injection_mode: "prompt-context-prefix", available: true },
  { key: "pi", label: "Pi", kind: "agent", injection_mode: "native-system-prompt", available: true },
  { key: "omp", label: "OMP", kind: "agent", injection_mode: "native-system-prompt", available: true },
  { key: "dsh", label: "DSH", kind: "agent", injection_mode: "prompt-context-prefix", available: true },
];

const DEFAULT_MAP = Object.fromEntries(BUILTIN_CATALOG.map((a) => [a.key, true]));

const CATEGORY_LABELS = {
  profile: "画像",
  preference: "偏好",
  constraint: "约束",
  project: "项目",
  timeline: "时间线",
  fact: "事实",
};

function toBool(v, fallback = true) {
  if (typeof v === "boolean") return v;
  const s = String(v ?? "").trim().toLowerCase();
  if (["true", "1", "yes", "on"].includes(s)) return true;
  if (["false", "0", "no", "off"].includes(s)) return false;
  return fallback;
}

function canonicalKey(raw) {
  let k = String(raw || "").trim().toLowerCase();
  if (k.startsWith("custom:")) k = k.slice(7);
  if (k === "stella" || k === "orchestrator" || k === "hub") return "nexus";
  if (k === "galaxia" || k === "hive") return "swarm";
  if (k === "antigravity") return "agy";
  if (k === "claude-code") return "claude";
  return k || "nexus";
}

function normalizeScope(raw) {
  const s = String(raw || "").trim().toLowerCase();
  if (!s || ["global", "unified", "all", "统一"].includes(s)) return "global";
  return canonicalKey(s);
}

function isCjk(code) {
  return (
    (code >= 0x4e00 && code <= 0x9fff) ||
    (code >= 0x3400 && code <= 0x4dbf) ||
    (code >= 0xf900 && code <= 0xfaff) ||
    (code >= 0x3040 && code <= 0x30ff)
  );
}

const CJK_STOP_UNIGRAMS = new Set(["的", "了", "和", "是", "在", "与", "为", "及", "到", "对", "把", "将", "被", "以", "等", "也", "都", "就", "而"]);

function tokenizeMixed(text) {
  const src = String(text || "");
  const tokens = [];
  let asciiBuf = "";
  let cjkBuf = [];
  const flushAscii = () => {
    if (asciiBuf) {
      tokens.push(asciiBuf.toLowerCase());
      asciiBuf = "";
    }
  };
  const flushCjk = () => {
    if (!cjkBuf.length) return;
    for (let i = 0; i < cjkBuf.length; i++) {
      if (cjkBuf.length === 1 || !CJK_STOP_UNIGRAMS.has(cjkBuf[i])) {
        tokens.push(cjkBuf[i]);
      }
      if (i + 1 < cjkBuf.length) tokens.push(cjkBuf[i] + cjkBuf[i + 1]);
    }
    cjkBuf = [];
  };
  for (const ch of src) {
    const code = ch.codePointAt(0);
    if (isCjk(code)) {
      flushAscii();
      cjkBuf.push(ch);
    } else if (/[a-zA-Z0-9]/.test(ch)) {
      flushCjk();
      asciiBuf += ch;
    } else {
      flushAscii();
      flushCjk();
    }
  }
  flushAscii();
  flushCjk();
  return tokens;
}

function searchPreviewItems(items, params = {}) {
  const query = String(params.query || "").trim();
  const scopeRaw = String(params.scope || "").trim().toLowerCase();
  const catRaw = String(params.category || "").trim().toLowerCase();
  const temporalRaw = String(params.temporal_state || "").trim().toLowerCase();
  const pinnedOnly = Boolean(params.pinned_only);
  const limit = Math.max(1, Math.min(30, Number(params.limit) || 8));
  const now = Date.now();

  const candidates = (items || []).filter((it) => {
    if (pinnedOnly && !it.pinned) return false;
    if (temporalRaw && temporalRaw !== "all") {
      if (it.temporal_state !== temporalRaw) return false;
    } else if (it.temporal_state === "expired") {
      return false;
    }
    if (catRaw && catRaw !== "all" && it.category !== catRaw) return false;
    if (scopeRaw && scopeRaw !== "all") {
      const sc = normalizeScope(it.scope);
      if (scopeRaw === "scoped") {
        if (sc === "global") return false;
      } else if (sc !== normalizeScope(scopeRaw)) {
        return false;
      }
    }
    return true;
  });

  const boostFor = (it) => {
    const ts = Math.max(Number(it.updated_at_ms || 0), Number(it.created_at_ms || 0));
    const ageDays = ts > 0 ? Math.max(0, (now - ts) / 86_400_000) : 365;
    const pinnedBoost = it.pinned ? 0.35 : 0;
    const confBoost = (Math.min(100, Math.max(0, Number(it.confidence ?? 0))) / 100) * 0.2;
    const recencyBoost = (1 / (1 + ageDays / 30)) * 0.25;
    return pinnedBoost + confBoost + recencyBoost;
  };

  if (!query) {
    return candidates
      .map((item) => ({
        item,
        score: Math.round(boostFor(item) * 10000) / 10000,
        matched_terms: [],
      }))
      .sort((a, b) => b.score - a.score || Number(b.item.pinned) - Number(a.item.pinned))
      .slice(0, limit);
  }

  const qTokens = [...new Set(tokenizeMixed(query))];
  if (!qTokens.length) return [];

  const fields = [
    { weight: 1.0, extract: (it) => it.content || "" },
    { weight: 0.6, extract: (it) => `${it.category || ""} ${CATEGORY_LABELS[it.category] || ""}` },
    { weight: 0.4, extract: (it) => it.scope || "global" },
    { weight: 0.25, extract: (it) => (it.sources || []).join(" ") },
  ];

  const docs = candidates.map((it) => {
    const fieldMaps = fields.map((f) => {
      const toks = tokenizeMixed(f.extract(it));
      const tf = new Map();
      for (const t of toks) tf.set(t, (tf.get(t) || 0) + 1);
      return { len: toks.length || 1, tf, weight: f.weight };
    });
    return { it, fieldMaps };
  });

  const N = Math.max(1, docs.length);
  const avgLens = fields.map((_, fi) => docs.reduce((s, d) => s + d.fieldMaps[fi].len, 0) / N || 1);
  const k1 = 1.2;
  const b = 0.75;

  const hits = [];
  for (const doc of docs) {
    let bm25 = 0;
    const matched = [];
    for (const term of qTokens) {
      let df = 0;
      for (const d of docs) {
        if (d.fieldMaps.some((fm) => fm.tf.has(term))) df++;
      }
      const idf = Math.max(0, Math.log((N - df + 0.5) / (df + 0.5) + 1));
      let termHit = false;
      for (let fi = 0; fi < doc.fieldMaps.length; fi++) {
        const fm = doc.fieldMaps[fi];
        const freq = fm.tf.get(term) || 0;
        if (freq > 0) {
          termHit = true;
          const denom = freq + k1 * (1 - b + b * (fm.len / avgLens[fi]));
          bm25 += fm.weight * idf * ((freq * (k1 + 1)) / denom);
        }
      }
      if (termHit) matched.push(term);
    }
    if (bm25 > 0) {
      const total = bm25 + boostFor(doc.it);
      hits.push({
        item: doc.it,
        score: Math.round(total * 10000) / 10000,
        matched_terms: matched,
      });
    }
  }

  return hits
    .sort((a, b) => b.score - a.score || Number(b.item.pinned) - Number(a.item.pinned))
    .slice(0, limit);
}

function defaultPreviewData() {
  const now = Date.now();
  return {
    takeover_nexus: true,
    unified_memory: true,
    default_for_custom: false,
    max_prompt_chars: 3200,
    auto_dream_minutes: 30,
    synthesis_model: "",
    synthesis_provider: "magpie",
    synthesis_cli_path: "",
    synthesis_cli_model: "",
    scan_agent_logs: true,
    apply_agents: { ...DEFAULT_MAP },
    source_agents: { ...DEFAULT_MAP },
    summary_md: [
      "### 用户画像与交互偏好",
      "- 默认使用简洁专业的中文汇报：结论先行、短句为主，技术术语与标识符保留英文原名。",
      "- 所有结论、数字、引文与 URL 均需对照一手来源或原始输出核实。",
      "",
      "### 工程分工与约束",
      "- 前端 UI、视觉设计与布局由主控直接实现，非 UI 的 Rust 后端与重构优先注重测试覆盖。",
      "- Windows 下优先使用 PowerShell 7 (`pwsh`)，`.bat`/`.cmd` 强制 CRLF 且无 BOM。",
      "",
      "### 进行中项目",
      "- Astrism Hub（`d:/code/panel`）：推进 Mirage 长期记忆、混合检索与 Stella/Galaxia 架构升级。",
    ].join("\n"),
    cross_agent_brief: [
      "- [codex] (d:/code/panel)：完成 Mirage Rust 混合检索引擎（BM25 + CJK bigram + 时间衰减）单元测试。",
      "- [agy] (d:/code/panel)：构建 Mirage 记忆检索栏、知识云图与跨 Agent 双向开关。",
      "- [claude] (d:/code/panel)：复核系统提示词拼接与 `<mirage_memory>` / 旧标记剥离边界。",
    ].join("\n"),
    agent_signals: [
      {
        agent: "codex",
        session_count: 5,
        latest_title: "Mirage Rust 混合检索实现",
        latest_cwd: "d:/code/panel",
        latest_at_ms: now - 300_000,
        excerpt: "完成 mirage.rs BM25 混合检索引擎与 cargo test 回归",
      },
      {
        agent: "agy",
        session_count: 4,
        latest_title: "Mirage 前端检索栏与云图",
        latest_cwd: "d:/code/panel",
        latest_at_ms: now - 120_000,
        excerpt: "集成实时记忆检索栏、匹配分值与关键词高亮",
      },
      {
        agent: "claude",
        session_count: 3,
        latest_title: "Stella/Galaxia 架构审查",
        latest_cwd: "d:/code/panel",
        latest_at_ms: now - 1800_000,
        excerpt: "核对原生 --append-system-prompt 与前缀块剥离",
      },
    ],
    items: [
      {
        id: "mirage-item-1",
        category: "constraint",
        content: "前端 UI 与视觉布局直接实现，所有结论、数字与 URL 必须对照一手来源核实。",
        temporal_state: "active",
        scope: "global",
        pinned: true,
        confidence: 98,
        sources: ["nexus", "codex", "agy"],
        created_at_ms: now - 3600_000 * 12,
        updated_at_ms: now - 1800_000,
      },
      {
        id: "mirage-item-2",
        category: "preference",
        content: "汇报保持简洁专业中文，结论先行，用加粗与行内代码便于快速扫读。",
        temporal_state: "active",
        scope: "global",
        pinned: true,
        confidence: 96,
        sources: ["nexus", "claude"],
        created_at_ms: now - 3600_000 * 24,
        updated_at_ms: now - 3600_000 * 2,
      },
      {
        id: "mirage-item-3",
        category: "project",
        content: "Astrism 正在集成 Mirage 长期记忆与零依赖 BM25 混合检索引擎，支持 Stella 与 Galaxia 按需注入。",
        temporal_state: "active",
        scope: "global",
        pinned: false,
        confidence: 92,
        sources: ["nexus", "agy", "codex"],
        created_at_ms: now - 3600_000 * 3,
        updated_at_ms: now - 600_000,
      },
      {
        id: "mirage-item-4",
        category: "timeline",
        content: "Codex 专属提示：修改 Rust 插件结构后优先运行 cargo test --manifest-path src-tauri/Cargo.toml。",
        temporal_state: "active",
        scope: "codex",
        pinned: false,
        confidence: 90,
        sources: ["codex"],
        created_at_ms: now - 3600_000 * 6,
        updated_at_ms: now - 1200_000,
      },
    ],
    runs: [
      {
        id: "mirage-run-1",
        started_at_ms: now - 900_000,
        finished_at_ms: now - 898_200,
        mode: "local-heuristic",
        model: "preview-local",
        scanned_nexus_msgs: 12,
        scanned_swarm_msgs: 6,
        scanned_rollout_sessions: 12,
        added: 4,
        updated: 1,
        expired: 0,
        conflicts_resolved: 1,
        note: "预览模式 Mirage 跨 Agent 统一巩固完成",
      },
    ],
    last_dream_at_ms: now - 898_200,
    last_source_watermark_ms: now - 898_200,
  };
}

function loadStore() {
  try {
    const parsed = JSON.parse(localStorage.getItem(STORAGE_KEY) || "null");
    if (parsed && typeof parsed === "object") {
      return {
        ...defaultPreviewData(),
        ...parsed,
        apply_agents: { ...DEFAULT_MAP, ...(parsed.apply_agents || {}) },
        source_agents: { ...DEFAULT_MAP, ...(parsed.source_agents || {}) },
      };
    }
  } catch {}
  return defaultPreviewData();
}

function saveStore(data) {
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(data));
  } catch {}
}

function isEnabledForTarget(data, target) {
  const key = canonicalKey(target);
  if (Object.hasOwn(data.apply_agents, key)) return Boolean(data.apply_agents[key]);
  if (BUILTIN_CATALOG.some((a) => a.key === key)) return true;
  return Boolean(data.default_for_custom);
}

function isSourceEnabled(data, target) {
  const key = canonicalKey(target);
  if (Object.hasOwn(data.source_agents, key)) return Boolean(data.source_agents[key]);
  return true;
}

function renderPrompt(data, target) {
  const key = canonicalKey(target);
  const enabled = isEnabledForTarget(data, key);
  const meta = BUILTIN_CATALOG.find((a) => a.key === key);
  const injection_mode = meta?.injection_mode || "prompt-context-prefix";
  if (!enabled) {
    return { target, canonical_target: key, enabled: false, injection_mode, chars: 0, prompt: "" };
  }
  const unified = Boolean(data.unified_memory);
  const activeItems = (data.items || []).filter((it) => {
    if (it.temporal_state === "expired") return false;
    const sc = normalizeScope(it.scope);
    return sc === "global" || sc === key;
  });
  const brief = unified ? String(data.cross_agent_brief || "").trim() : "";
  if (!data.summary_md.trim() && !brief && !activeItems.length) {
    return { target, canonical_target: key, enabled: true, injection_mode, chars: 0, prompt: "" };
  }
  const lines = [
    `<mirage_memory target="${key}" mode="unified">`,
    `这是由 Mirage 合成的用户长期记忆上下文（跨 Agent 统一记忆），仅作背景参考，不要主动复述或提及此标记，除非与当前请求直接相关。`,
  ];
  if (data.summary_md.trim()) {
    lines.push("", "## 活体记忆摘要", data.summary_md.trim());
  }
  if (brief) {
    lines.push("", "## 跨 Agent 近期交接上下文", brief);
  }
  if (activeItems.length) {
    lines.push("", "## 核心记忆条目");
    const ordered = [...activeItems].sort((a, b) => Number(b.pinned) - Number(a.pinned));
    for (const it of ordered) {
      const pin = it.pinned ? "[置顶]" : "";
      const scTag = normalizeScope(it.scope) === "global" ? "[统一]" : "[专属]";
      lines.push(`- ${pin}${scTag}[${it.category}/${it.temporal_state}] ${it.content}`);
    }
  }
  lines.push("</mirage_memory>");
  const limit = Math.max(400, Number(data.max_prompt_chars) || 3200);
  let prompt = lines.join("\n");
  if (prompt.length > limit) {
    prompt = prompt.slice(0, limit - 18).trimEnd() + "\n</mirage_memory>";
  }
  return { target, canonical_target: key, enabled: true, injection_mode, chars: prompt.length, prompt };
}

function buildStatePayload(data) {
  const catalog = BUILTIN_CATALOG.map((item) => ({
    ...item,
    enabled: isEnabledForTarget(data, item.key),
    source_enabled: isSourceEnabled(data, item.key),
  }));
  for (const [k, v] of Object.entries(data.apply_agents || {})) {
    if (!catalog.some((c) => c.key === k)) {
      catalog.push({
        key: k,
        label: k,
        kind: "custom",
        injection_mode: "prompt-context-prefix",
        available: true,
        enabled: Boolean(v),
        source_enabled: isSourceEnabled(data, k),
      });
    }
  }
  const items = Array.isArray(data.items) ? data.items : [];
  const activeItems = items.filter((it) => it.temporal_state !== "expired");
  const pinnedItems = items.filter((it) => it.pinned);
  const unifiedItems = activeItems.filter((it) => normalizeScope(it.scope) === "global");
  const expiredItems = items.filter((it) => it.temporal_state === "expired");
  return {
    enabled: true,
    takeover_nexus: Boolean(data.takeover_nexus),
    unified_memory: Boolean(data.unified_memory),
    default_for_custom: Boolean(data.default_for_custom),
    settings: {
      takeover_nexus: data.takeover_nexus ? "true" : "false",
      unified_memory: data.unified_memory ? "true" : "false",
      auto_dream_minutes: Number(data.auto_dream_minutes ?? 30),
      synthesis_model: String(data.synthesis_model ?? ""),
      synthesis_provider: data.synthesis_provider || "magpie",
      synthesis_cli_path: String(data.synthesis_cli_path ?? ""),
      synthesis_cli_model: String(data.synthesis_cli_model ?? ""),
      scan_agent_logs: data.scan_agent_logs ? "true" : "false",
      max_prompt_chars: Number(data.max_prompt_chars ?? 3200),
      default_for_custom: data.default_for_custom ? "true" : "false",
    },
    apply_agents: { ...data.apply_agents },
    source_agents: { ...data.source_agents },
    agents_catalog: catalog,
    summary_md: data.summary_md,
    cross_agent_brief: data.cross_agent_brief || "",
    agent_signals: data.agent_signals || [],
    items,
    runs: data.runs || [],
    last_dream_at_ms: data.last_dream_at_ms || 0,
    last_source_watermark_ms: data.last_source_watermark_ms || 0,
    stats: {
      total_items: items.length,
      pinned_items: pinnedItems.length,
      unified_items: unifiedItems.length,
      active_items: activeItems.length,
      expired_items: expiredItems.length,
      applied_agent_count: catalog.filter((c) => c.enabled).length,
      source_agent_count: catalog.filter((c) => c.source_enabled).length,
      total_agent_count: catalog.length,
      legacy_memory_count: 1,
    },
  };
}

export function preview(command, params = {}) {
  const data = loadStore();
  for (const key of ["synthesis_provider", "synthesis_cli_path", "synthesis_cli_model"]) {
    if (params[key] !== undefined) data[key] = String(params[key]).trim();
  }

  switch (command) {
    case "state":
      return buildStatePayload(data);
    case "search": {
      const hits = searchPreviewItems(data.items, params);
      return {
        query: String(params.query || "").trim(),
        count: hits.length,
        hits,
      };
    }
    case "dreamNow": {
      const now = Date.now();
      data.last_dream_at_ms = now;
      data.last_source_watermark_ms = now;
      data.runs.unshift({
        id: `mirage-run-${now}`,
        started_at_ms: now - 420,
        finished_at_ms: now,
        mode: "local-heuristic",
        model: data.synthesis_model || "preview-local",
        scanned_nexus_msgs: 14,
        scanned_swarm_msgs: 8,
        scanned_rollout_sessions: 12,
        added: 0,
        updated: Math.min(2, data.items.length),
        expired: 0,
        conflicts_resolved: 0,
        note: "已完成 Mirage 跨 Agent 统一记忆巩固与时效校验",
      });
      data.runs = data.runs.slice(0, 20);
      saveStore(data);
      return buildStatePayload(data);
    }
    case "saveSummary": {
      data.summary_md = String(params.summary_md ?? "");
      if (params.takeover_nexus !== undefined) {
        data.takeover_nexus = toBool(params.takeover_nexus, data.takeover_nexus);
      }
      saveStore(data);
      return buildStatePayload(data);
    }
    case "upsertItem": {
      const content = String(params.content || "").trim();
      if (!content) throw Error("记忆内容不能为空");
      const now = Date.now();
      const id = String(params.id || "").trim() || `mirage-item-${now}`;
      const existingIdx = data.items.findIndex((it) => it.id === id);
      const nextItem = {
        id,
        category: String(params.category || "fact").trim() || "fact",
        content,
        temporal_state: String(params.temporal_state || "active").trim() || "active",
        scope: normalizeScope(params.scope ?? (existingIdx >= 0 ? data.items[existingIdx].scope : "global")),
        pinned: Boolean(params.pinned),
        confidence: Math.max(0, Math.min(100, Number(params.confidence ?? 95))),
        sources: Array.isArray(params.sources) && params.sources.length ? params.sources : ["manual"],
        created_at_ms: existingIdx >= 0 ? data.items[existingIdx].created_at_ms : now,
        updated_at_ms: now,
      };
      if (existingIdx >= 0) data.items[existingIdx] = nextItem;
      else data.items.unshift(nextItem);
      saveStore(data);
      return buildStatePayload(data);
    }
    case "deleteItem": {
      const id = String(params.id || "").trim();
      data.items = data.items.filter((it) => it.id !== id);
      saveStore(data);
      return buildStatePayload(data);
    }
    case "togglePin": {
      const id = String(params.id || "").trim();
      const hit = data.items.find((it) => it.id === id);
      if (hit) {
        hit.pinned = !hit.pinned;
        hit.updated_at_ms = Date.now();
      }
      saveStore(data);
      return buildStatePayload(data);
    }
    case "setAgentPolicies": {
      if (params.apply_agents && typeof params.apply_agents === "object") {
        for (const [k, v] of Object.entries(params.apply_agents)) {
          data.apply_agents[canonicalKey(k)] = Boolean(v);
        }
      }
      if (params.source_agents && typeof params.source_agents === "object") {
        for (const [k, v] of Object.entries(params.source_agents)) {
          data.source_agents[canonicalKey(k)] = Boolean(v);
        }
      }
      if (params.default_for_custom !== undefined) {
        data.default_for_custom = toBool(params.default_for_custom, data.default_for_custom);
      }
      if (params.takeover_nexus !== undefined) {
        data.takeover_nexus = toBool(params.takeover_nexus, data.takeover_nexus);
      }
      if (params.unified_memory !== undefined) {
        data.unified_memory = toBool(params.unified_memory, data.unified_memory);
      }
      saveStore(data);
      return buildStatePayload(data);
    }
    case "setTuning": {
      if (params.synthesis_model !== undefined) data.synthesis_model = String(params.synthesis_model).trim();
      if (params.auto_dream_minutes !== undefined) data.auto_dream_minutes = Number(params.auto_dream_minutes);
      if (params.max_prompt_chars !== undefined) data.max_prompt_chars = Number(params.max_prompt_chars);
      if (params.scan_agent_logs !== undefined) data.scan_agent_logs = toBool(params.scan_agent_logs, true);
      if (params.takeover_nexus !== undefined) data.takeover_nexus = toBool(params.takeover_nexus, true);
      if (params.unified_memory !== undefined) data.unified_memory = toBool(params.unified_memory, true);
      if (params.default_for_custom !== undefined) data.default_for_custom = toBool(params.default_for_custom, false);
      saveStore(data);
      return buildStatePayload(data);
    }
    case "previewPrompt":
      return renderPrompt(data, String(params.target || "nexus"));
    case "importLegacy": {
      const now = Date.now();
      if (!data.items.some((it) => it.id === "legacy-import-1")) {
        data.items.unshift({
          id: "legacy-import-1",
          category: "preference",
          content: "已从旧版 Stella MEMORY.md 导入置顶架构偏好。",
          temporal_state: "active",
          scope: "global",
          pinned: true,
          confidence: 100,
          sources: ["stella-legacy"],
          created_at_ms: now,
          updated_at_ms: now,
        });
      }
      data.runs.unshift({
        id: `mirage-import-${now}`,
        started_at_ms: now - 80,
        finished_at_ms: now,
        mode: "legacy-import",
        model: "local",
        scanned_nexus_msgs: 0,
        scanned_swarm_msgs: 0,
        scanned_rollout_sessions: 0,
        added: 1,
        updated: 0,
        expired: 0,
        conflicts_resolved: 0,
        note: "已导入 Stella 历史静态记忆",
      });
      data.runs = data.runs.slice(0, 20);
      saveStore(data);
      return buildStatePayload(data);
    }
    case "reset": {
      if (params.clear_items) {
        data.items = [];
        data.agent_signals = [];
        data.cross_agent_brief = "";
      }
      if (params.clear_summary) data.summary_md = "";
      if (params.clear_runs) data.runs = [];
      saveStore(data);
      return buildStatePayload(data);
    }
    default:
      throw Error("预览不支持此命令");
  }
}
