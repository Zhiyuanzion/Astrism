import { api } from "astrism/scripts/api.js";
import { getService } from "astrism/scripts/plugins/services.js";
import { escapeHtml as esc } from "astrism/scripts/store.js";
import {
  agentShortName, agentToneFor, canonicalAgentKey, resolveAgentDef,
} from "astrism/plugins/agents/shared.js";

export const LABELS = {
  group: "群聊",
  subagent: "子代理",
  plan: "规划",
  delegate: "委派",
  handoff: "移交",
  complete: "最终汇总",
  execute: "主执行",
  verify: "独立复核",
  proposal: "独立提案",
  summary: "核对汇总",
  question: "定向答复",
};

const POST_KIND_META = {
  progress: { label: "进度", fg: "var(--blue)", bg: "var(--blue-soft)" },
  decision: { label: "决策", fg: "var(--ink-soft)", bg: "var(--surface-hover)" },
  result: { label: "结果", fg: "var(--success)", bg: "var(--success-soft)" },
  stall: { label: "失速", fg: "var(--gold)", bg: "var(--gold-soft)" },
  nudge: { label: "催促", fg: "var(--blue)", bg: "var(--blue-soft)" },
  review: { label: "审查", fg: "var(--ink-soft)", bg: "var(--surface-hover)" },
  handoff: { label: "移交", fg: "var(--gold)", bg: "var(--gold-soft)" },
  error: { label: "异常", fg: "var(--danger)", bg: "var(--danger-soft)" },
};

export function postSeqLabel(message, fallbackIndex = null) {
  if (message && Number.isInteger(message.seq) && message.seq > 0) {
    return `#${message.seq}`;
  }
  return fallbackIndex != null ? `#${fallbackIndex}` : "";
}

export function postKindBadgeHtml(kind) {
  const key = String(kind || "").trim().toLowerCase();
  if (!key || key === "message") return "";
  const meta = POST_KIND_META[key] || { label: key, fg: "var(--ink-soft)", bg: "var(--surface-hover)" };
  return `<span class="galaxia-kind-pill" data-post-kind="${esc(key)}" style="color:${meta.fg};background:${meta.bg};border-color:color-mix(in srgb, ${meta.fg} 26%, var(--line));">${esc(meta.label)}</span>`;
}

export function postRefsChipsHtml(refs) {
  if (!Array.isArray(refs) || !refs.length) return "";
  const chips = refs
    .map((r) => String(r || "").trim())
    .filter(Boolean)
    .map(
      (r) =>
        `<span class="galaxia-ref-chip" title="引用 ${esc(r)}" style="display:inline-flex;align-items:center;padding:0 5px;font-size:10.5px;font-family:var(--font-mono);color:var(--ink-muted);background:var(--surface-hover);border:1px solid var(--line);border-radius:999px;line-height:1.5;">↩ ${esc(r)}</span>`,
    )
    .join("");
  return chips ? `<span class="galaxia-refs-list" style="display:inline-flex;align-items:center;gap:4px;flex-wrap:wrap;">${chips}</span>` : "";
}

export const STATUS = {
  recorded: "有记录",
  idle: "空闲",
  planning: "规划中",
  running: "执行中",
  working: "执行中",
  awaiting_confirm: "待确认",
  paused: "已暂停",
  completed: "已完成",
  done: "已完成",
  cancelled: "已取消",
  pending: "等待中",
  skipped: "已跳过",
  failed: "失败",
  error: "失败",
  interrupted: "已中断",
};

const DONE_STATES = new Set(["done", "completed", "skipped"]);
const ACTIVE_STATES = new Set(["planning", "working", "running"]);
const WAIT_STATES = new Set(["pending", "paused", "idle", "recorded", "awaiting_confirm"]);
const FAIL_STATES = new Set(["failed", "error", "interrupted", "cancelled"]);

export const roomUi = new Map();
export const isStepActive = (step) => ["pending", "planning", "working", "running"].includes(step?.status);
export const isDone = (s) => DONE_STATES.has(typeof s === "string" ? s : s?.status);
export const isWorking = (s) => ACTIVE_STATES.has(typeof s === "string" ? s : s?.status);
const isWaiting = (s) => WAIT_STATES.has(typeof s === "string" ? s : s?.status);
export const isFailed = (s) => FAIL_STATES.has(typeof s === "string" ? s : s?.status);

export function statusTone(st) {
  if (isDone(st)) return "done";
  if (isWorking(st)) return "running";
  if (isFailed(st)) return "failed";
  if (st === "paused") return "paused";
  if (isWaiting(st)) return "waiting";
  return "waiting";
}

export function agentTone(key) {
  const raw = String(key || "").trim().toLowerCase();
  if (raw.startsWith("ext-")) return "custom";
  return agentToneFor(key);
}

export function shortAgentLabel(key) {
  const k = canonicalAgentKey(key, { fuzzy: true });
  if (!k) return "lead";
  if (k.startsWith("ext-")) return "自定义代理";
  if (k.length <= 10) return k;
  return k.slice(0, 9) + "…";
}

const GENERIC_MEMBER_NAMES = new Set(["工作流", "子代理", "subagent", "workflow", "agent", "worker", "assistant"]);

function isGenericMemberName(name, agentType) {
  const n = String(name || "").trim().toLowerCase();
  if (!n) return true;
  if (GENERIC_MEMBER_NAMES.has(n)) return true;
  const a = String(agentType || "").trim().toLowerCase().replace(/^custom:/, "");
  if (a && n === a) return true;
  const def = resolveAgentDef(agentType);
  if (def && (n === def.key || n === def.name?.toLowerCase() || n === def.shortName?.toLowerCase())) return true;
  return false;
}

export function memberDisplayMeta(m) {
  const rawName = String(m?.display_name || "").trim();
  const role = String(m?.role || "").trim();
  const agentType = m?.agent_type || "";
  const generic = isGenericMemberName(rawName, agentType);
  if (generic && role) {
    return {
      isTaskTitle: true,
      title: role,
      handle: role,
      badge: rawName || shortAgentLabel(agentType),
      subtitle: "",
    };
  }
  const fallbackName = rawName || (resolveAgentDef(agentType) ? agentShortName(agentType) : "") || shortAgentLabel(agentType);
  return {
    isTaskTitle: false,
    title: fallbackName,
    handle: shortHandle(fallbackName),
    badge: shortAgentLabel(agentType),
    subtitle: role && role !== fallbackName ? role : "",
  };
}

export function cleanMessagePreview(text) {
  return String(text || "")
    .replace(/```[\s\S]*?```/g, " [代码] ")
    .replace(/`([^`]*)`/g, "$1")
    .replace(/\*\*([^*]*)\*\*/g, "$1")
    .replace(/^\s*#{1,6}\s*/gm, "")
    .replace(/\s+/g, " ")
    .trim();
}

export function memberLastMessage(m) {
  const rec = m?.record;
  const raw = rec?.last_message || rec?.summary || rec?.result || "";
  return cleanMessagePreview(raw);
}

export function clampUnits(text, maxUnits = 24) {
  const s = String(text || "").replace(/\s+/g, " ").trim();
  let used = 0;
  let out = "";
  for (const ch of s) {
    const u = /[\u2e80-\u9fff\uff00-\uffef]/.test(ch) ? 1.85 : /[A-ZMW]/.test(ch) ? 1.25 : 1.0;
    if (used + u > maxUnits) return out.trimEnd() + "…";
    used += u;
    out += ch;
  }
  return out;
}

export function clampText(text, max = 38) {
  const s = String(text || "")
    .replace(/`([^`]*)`/g, "$1")
    .replace(/\*\*([^*]*)\*\*/g, "$1")
    .replace(/\s+/g, " ")
    .trim();
  return s.length > max ? s.slice(0, max - 1) + "…" : s;
}

export function shortHandle(name) {
  const raw = String(name || "member").trim();
  return raw.startsWith("@") ? raw : `@${raw}`;
}

export function shortClock(ts) {
  if (!ts) return "";
  try {
    const d = new Date(ts);
    if (Number.isNaN(d.getTime())) return "";
    return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
  } catch {
    return "";
  }
}

export function glyphCheck(size = 13) {
  return `<svg width="${size}" height="${size}" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M3.2 8.4 6.5 11.7 12.8 4.8"/></svg>`;
}

export function glyphFolder(size = 13) {
  return `<svg width="${size}" height="${size}" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M2 4.5a1.5 1.5 0 0 1 1.5-1.5h3l1.3 1.5H12.5A1.5 1.5 0 0 1 14 6v5.5a1.5 1.5 0 0 1-1.5 1.5h-9A1.5 1.5 0 0 1 2 11.5z"/></svg>`;
}

export function glyphSearch(size = 14) {
  return `<svg width="${size}" height="${size}" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="7" cy="7" r="4.5"/><path d="m10.5 10.5 3.2 3.2"/></svg>`;
}

export function glyphChevron(size = 13) {
  return `<svg class="galaxia-chevron" width="${size}" height="${size}" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="m4.5 6.2 3.5 3.6 3.5-3.6"/></svg>`;
}

export function statusIcon(status) {
  const tone = statusTone(status);
  if (tone === "done") return `<span class="galaxia-st-ico is-done" aria-hidden="true">${glyphCheck(10)}</span>`;
  if (tone === "running") return `<span class="galaxia-st-ico is-running" aria-hidden="true"></span>`;
  if (tone === "failed") return `<span class="galaxia-st-ico is-failed" aria-hidden="true">!</span>`;
  if (tone === "paused") return `<span class="galaxia-st-ico is-paused" aria-hidden="true">‖</span>`;
  return `<span class="galaxia-st-ico is-waiting" aria-hidden="true"></span>`;
}

export function agentPill(agentType, label) {
  const tone = agentTone(agentType);
  const text = label || shortAgentLabel(agentType);
  return `<span class="galaxia-agent-pill" data-agent-tone="${esc(tone)}">${esc(text)}</span>`;
}

export function badgeAvatar(avatarFn, agentType, name, cell = null) {
  const tone = agentTone(agentType);
  const inner = avatarFn ? avatarFn(agentType, cell) : esc(String(name || agentType || "?").slice(0, 1).toUpperCase());
  return `<span class="galaxia-avatar-badge" data-agent-tone="${esc(tone)}">${inner}</span>`;
}

export function agentName(room, key) {
  if (!key) return "主代理";
  const member = room?.members?.find((m) => (m.key || m.agent_type) === key);
  if (member?.display_name) return member.display_name;
  return resolveAgentDef(key) ? agentShortName(key) : key;
}

export function isAutonomousHive(room) {
  const h = room?.hive;
  if (!h) return false;
  if (h.mode === "native" || h.mode === "group") return false;
  return (
    h.mode === "auto" ||
    h.mode === "autonomous" ||
    h.autonomous === true ||
    h.active_agent != null ||
    h.lead_agent != null ||
    h.max_turns != null ||
    (h.steps || []).some((s) => ["plan", "delegate", "handoff", "complete"].includes(s.kind))
  );
}

export function hiveStatus(room) {
  const h = room?.hive;
  if (!h) return "idle";
  if (h.status && STATUS[h.status]) return h.status;
  const steps = h.steps || [];
  if (steps.some((s) => s.status === "paused")) return "paused";
  if (steps.some(isStepActive)) {
    const activeNonPlan = steps.some((s) => s.kind !== "plan" && ["working", "running"].includes(s.status));
    const hasCompletedNonPlan = steps.some((s) => s.kind !== "plan" && ["done", "completed"].includes(s.status));
    return activeNonPlan || hasCompletedNonPlan ? "running" : isAutonomousHive(room) ? "planning" : "running";
  }
  if (steps.some((s) => s.status === "cancelled")) return "cancelled";
  if (steps.some((s) => s.status === "failed" || s.status === "error")) return "failed";
  if (steps.some((s) => s.status === "interrupted")) return "interrupted";
  if (steps.length > 0) return "completed";
  return isAutonomousHive(room) ? "planning" : "idle";
}

export function hiveBusy(room) {
  if (!room?.hive) return false;
  const st = hiveStatus(room);
  return st === "awaiting_confirm" || st === "planning" || st === "running" || Boolean(room.hive.steps?.some(isStepActive) && st !== "paused" && st !== "cancelled" && st !== "failed" && st !== "interrupted");
}

export function hiveProgress(room) {
  const h = room?.hive;
  if (!h) return "";
  const steps = h.steps || [];
  if (isAutonomousHive(room)) {
    const st = hiveStatus(room);
    const labelText = STATUS[st] || st;
    if (h.max_turns) {
      return `${labelText} · ${h.turn ?? 0}/${h.max_turns}`;
    }
    return labelText;
  }
  return hiveBusy(room)
    ? `${steps.filter((x) => ["done", "completed"].includes(x.status)).length}/${steps.length}`
    : steps.some((s) => !["done", "completed"].includes(s.status))
      ? "待核对"
      : "已回报";
}

export function handoffChain(room) {
  const h = room?.hive;
  if (!h) return [];
  if (Array.isArray(h.handoff_chain) && h.handoff_chain.length) {
    return h.handoff_chain.filter(Boolean);
  }
  const chain = [];
  const push = (id) => {
    if (id && chain.at(-1) !== id) chain.push(id);
  };
  if (h.lead_agent) push(h.lead_agent);
  for (const s of h.steps || []) {
    if (s.kind === "plan" && s.agent && !chain.length) push(s.agent);
    if (s.kind === "handoff") {
      if (s.from_agent) push(s.from_agent);
      const target = s.to_agent || s.target_agent || (s.from_agent ? s.agent : null);
      if (target) push(target);
    }
  }
  if (h.active_agent) push(h.active_agent);
  return chain;
}

export async function startAutonomousHive({
  goal,
  cwd,
  leadAgent,
  leadModel,
  leadThinking,
  dispersionMode,
  maxTurns,
  maxConcurrency,
  sourceSession,
  sourceTitle,
}) {
  const cleanGoal = String(goal || "").trim();
  const cleanCwd = String(cwd || "").trim();
  if (!cleanGoal) throw new Error("请输入任务目标。");
  if (!cleanCwd) throw new Error("请先选择项目目录。");
  const payload = {
    goal: cleanGoal,
    cwd: cleanCwd,
  };
  if (leadAgent) payload.lead_agent = leadAgent;
  if (leadModel) payload.lead_model = leadModel;
  if (leadThinking) payload.lead_thinking = leadThinking;
  const fallbackMode = getService("galaxia")?.defaultDispersionMode?.();
  const resolvedMode = dispersionMode || fallbackMode;
  if (resolvedMode) payload.dispersionMode = resolvedMode;
  if (maxTurns != null) payload.max_turns = maxTurns;
  if (maxConcurrency != null) payload.max_concurrency = maxConcurrency;
  if (sourceSession) payload.source_session = sourceSession;
  if (sourceTitle) payload.source_title = sourceTitle;
  // Never pass `members` in autonomous mode so backend auto-discovers enabled plugins.
  return api.hiveStart(payload);
}

// Compatibility entry point: no manual launch modal or quick-launch form exists.
export async function openHive({ initial = "", directory = "", leadAgent = "", resolveOrigin, onCreated }) {
  const cleanGoal = String(initial || "").trim();
  if (!cleanGoal) throw new Error("请输入任务目标。");
  if (!directory) throw new Error("请先选择项目目录。");
  const origin = resolveOrigin ? await resolveOrigin(directory, cleanGoal) : undefined;
  const room = await startAutonomousHive({
    goal: cleanGoal,
    cwd: directory,
    leadAgent: leadAgent || undefined,
    sourceSession: origin,
    sourceTitle: cleanGoal.slice(0, 48),
  });
  if (!room?.hive) throw new Error("未确认自主协作结果，请刷新当前对话。");
  onCreated?.(room);
  return room;
}

export function galaxiaCalls(rooms, origin) {
  return (rooms || []).filter((room) => room.hive?.origin === origin);
}

export function stateTag(status) {
  const st = typeof status === "string" ? status : status?.status || "pending";
  return `<span class="hive-state" data-state="${esc(st)}">${esc(STATUS[st] || st)}</span>`;
}

export function stepText(room, step) {
  const reply = step.reply_id ? (room.messages || []).find((m) => m.id === step.reply_id) : null;
  return step.result || step.summary || step.content || reply?.content || "";
}

export function taskWorktreeHtml(step) {
  const tree = step?.worktree;
  if (!tree) return "";
  const phase = ({
    planned: "拟创建", preparing: "准备中", ready: "执行中，已锁定",
    retained: "已保留，可从工作树页审阅或归档", check_lock: "请核对分支和锁",
    setup_failed: "准备未完成，请检查目录",
  })[step.worktree_state] || "待核对";
  const label = step.status === "interrupted" ? "已中断，请核对目录和锁" : phase;
  return `<div class="galaxia-task-tree account-note" data-task-worktree>
    <strong>独立工作树 · ${esc(label)}</strong>
    <code>${esc(tree.base?.branch)} @ ${esc(tree.base?.head?.slice(0, 12))} → ${esc(tree.branch)}</code>
    <code>${esc(tree.path)}</code>
  </div>`;
}

export function stepTask(step) {
  return step.task || step.brief || step.goal || step.title || "";
}

export function handoffRoute(room, step) {
  const from = step.from_agent || (step.to_agent || step.target_agent ? step.agent : null) || room.hive?.lead_agent || "";
  const to = step.to_agent || step.target_agent || step.agent || "";
  return { from, to, fromName: from ? agentName(room, from) : "主代理", toName: to ? agentName(room, to) : "主代理" };
}

export function extractPrefix(text) {
  const s = String(text || "").trim();
  if (!s) return "";
  const m = s.match(/^([a-zA-Z][\w-]{1,14}|[\u4e00-\u9fa5]{2,6})\s*[:：/]\s*/);
  if (m) return m[1];
  const d = s.match(/^([a-zA-Z]{2,12})[-_][a-zA-Z0-9]/);
  if (d) return d[1];
  return "";
}

function summarizeGroupStatus(items) {
  if (items.some(isFailed)) return "failed";
  if (items.some(isWorking)) return "running";
  if (items.some((i) => i.status === "paused")) return "paused";
  if (items.length && items.every((i) => isDone(i.status))) return "done";
  if (items.some((i) => isDone(i.status))) return "running";
  return "waiting";
}

export function buildWorkThreads(room) {
  const native = room.hive?.mode === "native";
  const isGroup = room.hive?.mode === "group";
  const auto = isAutonomousHive(room);
  const steps = room.hive?.steps || [];
  const members = room.members || [];

  if (native) {
    if (!members.length) return [];
    const prefixCounts = new Map();
    for (const m of members) {
      const p = extractPrefix(m.role) || extractPrefix(m.display_name);
      if (p) prefixCounts.set(p, (prefixCounts.get(p) || 0) + 1);
    }
    const usePrefix = [...prefixCounts.values()].some((n) => n >= 2);
    const groups = new Map();
    const push = (name, item) => {
      if (!groups.has(name)) groups.set(name, []);
      groups.get(name).push(item);
    };

    if (usePrefix) {
      for (const m of members) {
        const meta = memberDisplayMeta(m);
        const p = extractPrefix(m.role) || extractPrefix(m.display_name);
        const label = p && prefixCounts.get(p) >= 2 ? p : "核心任务";
        push(label, {
          id: m.key,
          recordKey: m.key,
          depth: m.depth || 0,
          label: meta.title,
          sublabel: meta.isTaskTitle ? meta.badge : m.display_name,
          agentType: m.agent_type,
          agentLabel: m.agent_name || "",
          status: m.status || "recorded",
          parent: m.parent || null,
        });
      }
    } else {
      const rootCount = members.filter((m) => !m.parent).length;
      const hasChildren = members.some((m) => m.parent);
      if (rootCount >= 1 && hasChildren) {
        const byKey = new Map(members.map((m) => [m.key, m]));
        const topAncestor = (m) => {
          let cur = m;
          let guard = 0;
          while (cur?.parent && byKey.has(cur.parent) && guard++ < 10) cur = byKey.get(cur.parent);
          return cur;
        };
        for (const m of members) {
          const meta = memberDisplayMeta(m);
          const root = topAncestor(m);
          const rootMeta = root ? memberDisplayMeta(root) : null;
          const groupLabel = rootMeta && members.length > 1 ? clampText(rootMeta.title || "核心任务", 18) : "核心任务";
          push(groupLabel, {
            id: m.key,
            recordKey: m.key,
            depth: m.depth || 0,
            label: meta.title,
            sublabel: meta.isTaskTitle ? meta.badge : m.display_name,
            agentType: m.agent_type,
            agentLabel: m.agent_name || "",
            status: m.status || "recorded",
            parent: m.parent || null,
          });
        }
      } else {
        for (const m of members) {
          const meta = memberDisplayMeta(m);
          push("核心任务", {
            id: m.key,
            recordKey: m.key,
            depth: m.depth || 0,
            label: meta.title,
            sublabel: meta.isTaskTitle ? meta.badge : m.display_name,
            agentType: m.agent_type,
            agentLabel: m.agent_name || "",
            status: m.status || "recorded",
            parent: m.parent || null,
          });
        }
      }
    }
    return [...groups.entries()].map(([name, items]) => ({
      id: `thread-${name}`,
      name,
      items,
      doneCount: items.filter((i) => isDone(i.status)).length,
      totalCount: items.length,
      status: summarizeGroupStatus(items),
    }));
  }

  if (isGroup) {
    return members.length
      ? [
          {
            id: "thread-group",
            name: "协作群成员",
            items: members.map((m) => ({
              id: m.agent_type,
              switchTab: "members",
              label: m.role || m.display_name,
              sublabel: m.display_name,
              agentType: m.agent_type,
              status: m.status === "working" ? "working" : "recorded",
            })),
            doneCount: members.filter((m) => isDone(m.status)).length,
            totalCount: members.length,
            status: members.some((m) => isWorking(m.status))
              ? "running"
              : members.length && members.every((m) => isDone(m.status))
                ? "done"
                : "pending",
          },
        ]
      : [];
  }

  if (steps.length) {
    const groups = new Map();
    const push = (name, item) => {
      if (!groups.has(name)) groups.set(name, []);
      groups.get(name).push(item);
    };
    steps.forEach((s, idx) => {
      const taskText = stepTask(s) || s.reason || stepText(room, s);
      const prefix = extractPrefix(taskText) || extractPrefix(s.role);
      let groupName = "核心任务";
      if (prefix) groupName = prefix;
      else if (auto && s.kind === "delegate") groupName = s.turn != null ? `第 ${s.turn} 轮 · 并发委派` : "并发委派";
      else if (s.kind === "plan") groupName = "规划与拆解";
      else if (s.kind === "handoff") groupName = "控制权移交";
      else if (s.kind === "complete" || s.kind === "summary") groupName = "复核与汇总";
      else if (s.kind === "verify") groupName = "独立复核";
      else if (s.kind === "execute" || s.kind === "proposal") groupName = "核心任务";

      const route = s.kind === "handoff" ? handoffRoute(room, s) : null;
      const agentType = route ? route.to : s.agent || room.hive?.active_agent || room.hive?.lead_agent;
      const rowLabel = route
        ? `${route.fromName} → ${route.toName}${s.reason ? ` · ${clampText(s.reason, 28)}` : ""}`
        : clampText(taskText || s.role || LABELS[s.kind] || s.kind, 46);
      push(groupName, {
        id: `step-${idx}`,
        stepIdx: idx,
        replyId: s.reply_id || "",
        kind: s.kind,
        label: rowLabel,
        sublabel: agentName(room, agentType),
        agentType,
        status: s.status || "pending",
      });
    });
    return [...groups.entries()].map(([name, items]) => ({
      id: `thread-${name}`,
      name,
      items,
      doneCount: items.filter((i) => isDone(i.status)).length,
      totalCount: items.length,
      status: summarizeGroupStatus(items),
    }));
  }

  return [];
}

export function resolveAllMembers(room) {
  const native = room.hive?.mode === "native";
  const members = [...(room.members || [])];
  if (native) return members;
  const seen = new Set(members.map((m) => m.agent_type));
  for (const s of room.hive?.steps || []) {
    for (const k of [s.agent, s.from_agent, s.to_agent, s.target_agent]) {
      if (k && !seen.has(k)) {
        seen.add(k);
        members.push({ agent_type: k, display_name: agentName(room, k), role: s.role || "", model: null, status: s.status });
      }
    }
  }
  return members;
}

export function countMetrics(room) {
  const native = room.hive?.mode === "native";
  const members = resolveAllMembers(room);
  const steps = room.hive?.steps || [];
  if (native) {
    const done = members.filter((m) => isDone(m.status)).length;
    return {
      totalTasks: members.length,
      doneTasks: done,
      boardCount: members.length,
      memberCount: members.length,
    };
  }
  const doneSteps = steps.filter((s) => isDone(s.status)).length;
  const usedReplies = new Set(steps.map((s) => s.reply_id).filter(Boolean));
  const extraMsgs = (room.messages || []).filter((m) => !usedReplies.has(m.id)).length;
  return {
    totalTasks: steps.length || members.length,
    doneTasks: steps.length ? doneSteps : members.filter((m) => isDone(m.status)).length,
    boardCount: steps.length + extraMsgs || (room.messages || []).length,
    memberCount: members.length,
  };
}

export function galaxiaResult(room, markdown) {
  const messages = room.messages || [];
  const auto = isAutonomousHive(room);
  const st = hiveStatus(room);
  const chain = handoffChain(room);
  const chainText = chain.length > 1 ? chain.map((k) => agentName(room, k)).join(" → ") : "";
  const activeAgent = room.hive?.active_agent || room.hive?.lead_agent || chain.at(-1);
  const steps = room.hive?.steps || [];
  const completeStep = [...steps].reverse().find((s) => s.kind === "complete");
  const completeText = completeStep ? stepText(room, completeStep) : "";
  const outputs = messages.filter((m) => m.sender_type !== "system" && m.sender_type !== "user");
  const final = !completeText ? outputs.at(-1) : null;

  const stepSummary = steps
    .map((step) => {
      if (step.kind === "handoff") {
        const route = handoffRoute(room, step);
        const reason = step.reason || stepText(room, step);
        return `<details class="galaxia-call-step"><summary>${esc(LABELS.handoff)} · ${esc(route.fromName)} → ${esc(route.toName)} · ${esc(STATUS[step.status] || step.status)}</summary>${reason ? `<div>${markdown(reason)}</div>` : ""}</details>`;
      }
      const body = stepText(room, step);
      const role = step.role ? `（${esc(step.role)}）` : "";
      return `<details class="galaxia-call-step"><summary>${esc(agentName(room, step.agent))}${role} · ${esc(LABELS[step.kind] || step.kind)} · ${esc(STATUS[step.status] || step.status)}</summary>${step.error ? `<div class="hive-warning">${esc(step.error)}</div>` : body && body !== final?.content ? markdown(body) : stepTask(step) ? `<p>${esc(stepTask(step))}</p>` : ""}</details>`;
    })
    .join("");

  const metaBits = [
    stateTag(st),
    activeAgent ? `<span>掌舵：<strong>${esc(agentName(room, activeAgent))}</strong></span>` : "",
    chainText ? `<span class="hive-lead-chain">${esc(chainText)}</span>` : "",
    room.hive?.max_turns ? `<span class="hive-turn-pill">${esc(String(room.hive.turn ?? 0))}/${esc(String(room.hive.max_turns))} 轮</span>` : "",
  ]
    .filter(Boolean)
    .join("");

  return `<section class="galaxia-call" data-galaxia-call="${esc(room.id)}">
    <header><strong>/galaxia · ${esc(room.goal)}</strong>
      <button type="button" class="btn btn-sm" data-open-galaxia-call="${esc(room.id)}">打开 Galaxia 看板</button></header>
    <div class="galaxia-call-meta">${metaBits}</div>
    <details><summary>${auto ? `${steps.length} 步` : `${(room.members || []).length} 位成员`} · ${esc(hiveProgress(room))}</summary>
      <div>${esc(room.project_dir || "")}</div>${stepSummary}</details>
    ${completeText ? `<div class="md-body"><b>${esc(agentName(room, completeStep.agent || activeAgent))}</b>${markdown(completeText)}</div>` : final ? `<div class="md-body"><b>${esc(final.sender_name)}</b>${markdown(final.content)}</div>` : ""}
  </section>`;
}
