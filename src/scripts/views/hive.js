import { api } from "../api.js";
import { escapeHtml as esc, formatTime } from "../store.js";
import {
  agentShortName,
  agentToneFor,
  canonicalAgentKey,
  resolveAgentDef,
} from "../../plugins/agents/shared.js";

const LABELS = {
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

const STATUS = {
  recorded: "有记录",
  idle: "空闲",
  planning: "规划中",
  running: "执行中",
  working: "执行中",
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

const DONE_STATES = new Set(["done", "completed", "recorded", "skipped"]);
const ACTIVE_STATES = new Set(["planning", "working", "running"]);
const WAIT_STATES = new Set(["pending", "paused", "idle"]);
const FAIL_STATES = new Set(["failed", "error", "interrupted", "cancelled"]);

const roomUi = new Map();
const isStepActive = (step) => ["pending", "planning", "working", "running"].includes(step?.status);
const isDone = (s) => DONE_STATES.has(typeof s === "string" ? s : s?.status);
const isWorking = (s) => ACTIVE_STATES.has(typeof s === "string" ? s : s?.status);
const isWaiting = (s) => WAIT_STATES.has(typeof s === "string" ? s : s?.status);
const isFailed = (s) => FAIL_STATES.has(typeof s === "string" ? s : s?.status);

function statusTone(st) {
  if (isDone(st)) return "done";
  if (isWorking(st)) return "running";
  if (isFailed(st)) return "failed";
  if (st === "paused") return "paused";
  if (isWaiting(st)) return "waiting";
  return "waiting";
}

function agentTone(key) {
  return agentToneFor(key);
}

function shortAgentLabel(key) {
  const k = canonicalAgentKey(key, { fuzzy: true });
  if (!k) return "lead";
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

function cleanMessagePreview(text) {
  return String(text || "")
    .replace(/```[\s\S]*?```/g, " [代码] ")
    .replace(/`([^`]*)`/g, "$1")
    .replace(/\*\*([^*]*)\*\*/g, "$1")
    .replace(/^\s*#{1,6}\s*/gm, "")
    .replace(/\s+/g, " ")
    .trim();
}

function memberLastMessage(m) {
  const rec = m?.record;
  const raw = rec?.last_message || rec?.summary || rec?.result || "";
  return cleanMessagePreview(raw);
}

function clampUnits(text, maxUnits = 24) {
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

function clampText(text, max = 38) {
  const s = String(text || "")
    .replace(/`([^`]*)`/g, "$1")
    .replace(/\*\*([^*]*)\*\*/g, "$1")
    .replace(/\s+/g, " ")
    .trim();
  return s.length > max ? s.slice(0, max - 1) + "…" : s;
}

function shortHandle(name) {
  const raw = String(name || "member").trim();
  return raw.startsWith("@") ? raw : `@${raw}`;
}

function shortClock(ts) {
  if (!ts) return "";
  try {
    const d = new Date(ts);
    if (Number.isNaN(d.getTime())) return "";
    return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
  } catch {
    return "";
  }
}

function glyphCheck(size = 13) {
  return `<svg width="${size}" height="${size}" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M3.2 8.4 6.5 11.7 12.8 4.8"/></svg>`;
}

function glyphFolder(size = 13) {
  return `<svg width="${size}" height="${size}" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M2 4.5a1.5 1.5 0 0 1 1.5-1.5h3l1.3 1.5H12.5A1.5 1.5 0 0 1 14 6v5.5a1.5 1.5 0 0 1-1.5 1.5h-9A1.5 1.5 0 0 1 2 11.5z"/></svg>`;
}

function glyphSearch(size = 14) {
  return `<svg width="${size}" height="${size}" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="7" cy="7" r="4.5"/><path d="m10.5 10.5 3.2 3.2"/></svg>`;
}

function glyphChevron(size = 13) {
  return `<svg class="swarm-chevron" width="${size}" height="${size}" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="m4.5 6.2 3.5 3.6 3.5-3.6"/></svg>`;
}

function statusIcon(status) {
  const tone = statusTone(status);
  if (tone === "done") return `<span class="swarm-st-ico is-done" aria-hidden="true">${glyphCheck(10)}</span>`;
  if (tone === "running") return `<span class="swarm-st-ico is-running" aria-hidden="true"></span>`;
  if (tone === "failed") return `<span class="swarm-st-ico is-failed" aria-hidden="true">!</span>`;
  if (tone === "paused") return `<span class="swarm-st-ico is-paused" aria-hidden="true">‖</span>`;
  return `<span class="swarm-st-ico is-waiting" aria-hidden="true"></span>`;
}

function agentPill(agentType, label) {
  const tone = agentTone(agentType);
  const text = label || shortAgentLabel(agentType);
  return `<span class="swarm-agent-pill" data-agent-tone="${esc(tone)}">${esc(text)}</span>`;
}

function badgeAvatar(avatarFn, agentType, name, cell = null) {
  const tone = agentTone(agentType);
  const inner = avatarFn ? avatarFn(agentType, cell) : esc(String(name || agentType || "?").slice(0, 1).toUpperCase());
  return `<span class="swarm-avatar-badge" data-agent-tone="${esc(tone)}">${inner}</span>`;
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
  return st === "planning" || st === "running" || Boolean(room.hive.steps?.some(isStepActive) && st !== "paused" && st !== "cancelled" && st !== "failed" && st !== "interrupted");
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

export function swarmCalls(rooms, origin) {
  return (rooms || []).filter((room) => room.hive?.origin === origin);
}

function stateTag(status) {
  const st = typeof status === "string" ? status : status?.status || "pending";
  return `<span class="hive-state" data-state="${esc(st)}">${esc(STATUS[st] || st)}</span>`;
}

function stepText(room, step) {
  const reply = step.reply_id ? (room.messages || []).find((m) => m.id === step.reply_id) : null;
  return step.result || step.summary || step.content || reply?.content || "";
}

function stepTask(step) {
  return step.task || step.brief || step.goal || step.title || "";
}

function handoffRoute(room, step) {
  const from = step.from_agent || (step.to_agent || step.target_agent ? step.agent : null) || room.hive?.lead_agent || "";
  const to = step.to_agent || step.target_agent || step.agent || "";
  return { from, to, fromName: from ? agentName(room, from) : "主代理", toName: to ? agentName(room, to) : "主代理" };
}

function extractPrefix(text) {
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

function buildWorkThreads(room) {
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
            doneCount: members.filter((m) => m.status !== "working").length,
            totalCount: members.length,
            status: members.some((m) => m.status === "working") ? "running" : "done",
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

function resolveAllMembers(room) {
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

function countMetrics(room) {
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

export function swarmResult(room, markdown) {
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
        return `<details class="swarm-call-step"><summary>${esc(LABELS.handoff)} · ${esc(route.fromName)} → ${esc(route.toName)} · ${esc(STATUS[step.status] || step.status)}</summary>${reason ? `<div>${markdown(reason)}</div>` : ""}</details>`;
      }
      const body = stepText(room, step);
      const role = step.role ? `（${esc(step.role)}）` : "";
      return `<details class="swarm-call-step"><summary>${esc(agentName(room, step.agent))}${role} · ${esc(LABELS[step.kind] || step.kind)} · ${esc(STATUS[step.status] || step.status)}</summary>${step.error ? `<div class="hive-warning">${esc(step.error)}</div>` : body && body !== final?.content ? markdown(body) : stepTask(step) ? `<p>${esc(stepTask(step))}</p>` : ""}</details>`;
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

  return `<section class="swarm-call" data-swarm-call="${esc(room.id)}">
    <header><strong>/swarm · ${esc(room.goal)}</strong>
      <button type="button" class="btn btn-sm" data-open-swarm-call="${esc(room.id)}">打开 Swarm</button></header>
    <div class="swarm-call-meta">${metaBits}</div>
    <details><summary>${auto ? `${steps.length} 步` : `${(room.members || []).length} 位成员`} · ${esc(hiveProgress(room))}</summary>
      <div>${esc(room.project_dir || "")}</div>${stepSummary}</details>
    ${completeText ? `<div class="md-body"><b>${esc(agentName(room, completeStep.agent || activeAgent))}</b>${markdown(completeText)}</div>` : final ? `<div class="md-body"><b>${esc(final.sender_name)}</b>${markdown(final.content)}</div>` : ""}
  </section>`;
}

function clampableMarkdown(html, rawText, key, expandedSet) {
  const plainLen = String(rawText || "").length;
  const lineCount = String(rawText || "").split(/\r?\n/).length;
  const long = plainLen > 280 || lineCount > 7;
  if (!long) return `<div class="md-body">${html}</div>`;
  const isOpen = expandedSet.has(key);
  return `<div class="swarm-msg-clamp${isOpen ? " is-expanded" : ""}" data-clamp-key="${esc(key)}">
    <div class="md-body">${html}</div>
    <button type="button" class="swarm-expand-btn" data-toggle-expand="${esc(key)}">${isOpen ? "收起内容" : "展开全文"}</button>
  </div>`;
}

function overviewHtml(room, avatar, stamp) {
  const native = room.hive?.mode === "native";
  const st = hiveStatus(room);
  const goalTitle = room.goal || room.title || "协作任务";
  const projectDir = room.project_dir || "";
  const metrics = countMetrics(room);
  const threads = buildWorkThreads(room);
  const members = resolveAllMembers(room);
  const activeKey = room.hive?.active_agent || room.hive?.lead_agent || members[0]?.agent_type;
  const leadMember = members.find((m) => (m.key || m.agent_type) === activeKey) || members.find((m) => !m.parent) || members[0];
  const progressPct = metrics.totalTasks ? Math.round((metrics.doneTasks / metrics.totalTasks) * 100) : 0;

  const progressTone = native
    ? "recorded"
    : statusTone(st);
  const progressLabel = native
    ? `共 ${metrics.memberCount} 位子代理 · ${threads.length} 个分组`
    : metrics.totalTasks
      ? `已完成 ${metrics.doneTasks} / ${metrics.totalTasks} 项任务`
      : STATUS[st] || "规划中";

  const modeLabel = native
    ? "子代理记录"
    : room.hive?.mode === "group"
      ? "群聊协作"
      : isAutonomousHive(room)
        ? "自主协作"
        : room.hive?.mode === "review"
          ? "执行复核"
          : "独立提案";

  const goalCard = `<section class="swarm-goal-card">
    <div class="swarm-goal-kicker">
      <span class="swarm-kicker-label">GOAL</span>
      <span class="swarm-goal-meta">${esc(modeLabel)}</span>
    </div>
    <h3 class="swarm-goal-title">${esc(goalTitle)}</h3>
    ${projectDir ? `<div class="swarm-goal-sub" title="${esc(projectDir)}">${glyphFolder(13)}<span>${esc(projectDir)}</span></div>` : ""}
  </section>`;

  const progressBar = `<div class="swarm-progress-bar" data-tone="${esc(progressTone)}">
    <span class="swarm-progress-icon" data-tone="${esc(progressTone)}">${
      progressTone === "done" || progressTone === "recorded"
        ? glyphCheck(12)
        : progressTone === "failed"
          ? "!"
          : progressTone === "paused"
            ? "‖"
            : '<i class="swarm-pulse-dot"></i>'
    }</span>
    <span class="swarm-progress-text">${esc(progressLabel)}</span>
    ${metrics.totalTasks ? `<span class="swarm-progress-track" aria-hidden="true"><i style="width:${progressPct}%"></i></span><span class="swarm-progress-pct">${progressPct}%</span>` : ""}
  </div>`;

  const threadsHtml = threads.length
    ? `<div class="swarm-threads">${threads
        .map((t) => {
          const pct = t.totalCount ? Math.round((t.doneCount / t.totalCount) * 100) : 0;
          const rows = t.items
            .map((item) => {
              const attrs = item.recordKey
                ? `data-open-record="${esc(item.recordKey)}" data-depth="${item.depth || 0}"`
                : item.stepIdx != null
                  ? `data-jump-step="${item.stepIdx}"`
                  : item.switchTab
                    ? `data-switch-tab="${esc(item.switchTab)}"`
                    : "";
              const tip = [item.sublabel, item.label, STATUS[item.status] || item.status].filter(Boolean).join(" · ");
              return `<button type="button" class="swarm-thread-row" ${attrs} title="${esc(tip)}">
                ${statusIcon(item.status)}
                <span class="swarm-thread-body">
                  <span class="swarm-thread-task">${esc(item.label)}</span>
                  ${native && item.sublabel && item.sublabel !== item.label ? `<span class="swarm-thread-member">${esc(item.sublabel)}</span>` : ""}
                </span>
                ${agentPill(item.agentType, shortAgentLabel(item.agentType))}
              </button>`;
            })
            .join("");
          return `<section class="swarm-thread-card" data-tone="${esc(statusTone(t.status))}">
            <header class="swarm-thread-head">
              <i class="swarm-dot" data-tone="${esc(statusTone(t.status))}"></i>
              <strong class="swarm-thread-name">${esc(t.name)}</strong>
              <span class="swarm-thread-meter">
                <span class="swarm-mini-bar" aria-hidden="true"><i style="width:${pct}%"></i></span>
                <small>${t.doneCount}/${t.totalCount}</small>
              </span>
            </header>
            <div class="swarm-thread-list">${rows}</div>
          </section>`;
        })
        .join("")}</div>`
    : `<p class="hive-caption">${st === "planning" ? "主代理正在分析目标并拆解工作分组…" : "暂无可展示的工作分组"}</p>`;

  const leadMeta = leadMember ? memberDisplayMeta(leadMember) : null;
  const leadName = leadMeta ? leadMeta.title : agentName(room, activeKey);
  const leadRole = leadMember ? memberLastMessage(leadMember) || leadMeta.subtitle || (native ? "子代理任务树" : "主代理 / Lead") : "主代理 / Lead";
  const leadStamp = native && leadMember?.record?.updated_at ? stamp(leadMember.record.updated_at) : "";
  const extraCount = Math.max(0, members.length - 1);
  const teamHtml = `<section class="swarm-team-section">
    <div class="swarm-section-head">
      <span>THE TEAM · 团队</span>
      <button type="button" class="swarm-link-btn" data-switch-tab="members">查看全部 (${members.length})</button>
    </div>
    <div class="swarm-team-card">
      <div class="swarm-team-lead">
        ${badgeAvatar(avatar, leadMember?.agent_type || activeKey, leadName)}
        <div class="swarm-team-info">
          <div class="swarm-team-name">
            <strong>${esc(leadMeta?.isTaskTitle ? leadName : shortHandle(leadName))}</strong>
            <span class="swarm-role-chip">${esc(leadMeta?.isTaskTitle ? leadMeta.badge : native ? "root" : "Lead")}</span>
            ${leadStamp ? `<time>${esc(leadStamp)}</time>` : ""}
          </div>
          <p class="swarm-team-preview">${esc(clampText(leadRole, 60))}</p>
        </div>
        ${stateTag(native ? leadMember?.status || "recorded" : st)}
      </div>
      ${
        extraCount
          ? `<div class="swarm-team-roster">
              <div class="swarm-avatar-stack">${members
                .slice(0, 6)
                .map((m) => badgeAvatar(avatar, m.agent_type, m.display_name))
                .join("")}</div>
              <small>另有 ${extraCount} 位协作成员参与本次任务</small>
            </div>`
          : ""
      }
    </div>
  </section>`;

  return `<div class="swarm-overview">${goalCard}${progressBar}${threadsHtml}${teamHtml}</div>`;
}

function nativeBoardHtml(room, avatar, stamp, query) {
  const q = String(query || "").trim().toLowerCase();
  const rows = [...(room.members || [])].sort((a, b) => (b.record?.updated_at || 0) - (a.record?.updated_at || 0));
  const filtered = q
    ? rows.filter((m) => {
        const meta = memberDisplayMeta(m);
        return [m.key, meta.title, meta.badge, m.display_name, m.agent_type, m.role, m.model, m.parentName, memberLastMessage(m)].some((v) =>
          String(v || "").toLowerCase().includes(q)
        );
      })
    : rows;
  if (!filtered.length) return `<p class="hive-caption">${q ? "未找到匹配的动态记录" : "暂无子代理动态"}</p>`;
  return `<div class="swarm-feed-list">${filtered
    .map((m, idx) => {
      const seq = filtered.length - idx;
      const meta = memberDisplayMeta(m);
      const lastMsg = memberLastMessage(m);
      const bodyText = lastMsg || (!meta.isTaskTitle && m.role ? m.role : "");
      const clock = shortClock(m.record?.updated_at) || stamp(m.record?.updated_at);
      const target = m.parentName ? shortHandle(m.parentName) : "";
      return `<button type="button" class="swarm-msg-card is-clickable" data-open-record="${esc(m.key)}" data-depth="${m.depth || 0}">
        ${badgeAvatar(avatar, m.agent_type, meta.title)}
        <div class="swarm-msg-main">
          <div class="swarm-msg-head">
            <strong>${esc(meta.handle)}</strong>
            ${meta.isTaskTitle ? `<span class="swarm-kind-pill">${esc(meta.badge)}</span>` : ""}
            ${target ? `<span class="swarm-msg-arrow">←</span><span class="swarm-msg-to">${esc(target)}</span>` : ""}
            <span class="swarm-msg-meta">#${seq}${clock ? ` · ${esc(clock)}` : ""}</span>
          </div>
          ${bodyText ? `<p class="swarm-msg-text is-clamped-3">${esc(bodyText)}</p>` : `<p class="swarm-msg-text is-muted">暂无回复</p>`}
          <div class="swarm-msg-foot">${agentPill(m.agent_type, shortAgentLabel(m.agent_type))}${m.model ? `<small>${esc(m.model)}</small>` : ""}${stateTag(m)}</div>
        </div>
      </button>`;
    })
    .join("")}</div>`;
}

function renderStepCard(room, step, index, avatar, md, expandedSet) {
  const text = stepText(room, step);
  const task = stepTask(step);
  const seq = `#${index + 1}`;
  const clock = shortClock(step.updated_at_ms || step.timestamp_ms || room.updated_at_ms);
  const turnTag = step.turn != null ? `<span class="hive-step-role">第 ${esc(String(step.turn))} 轮</span>` : "";

  if (step.kind === "handoff") {
    const route = handoffRoute(room, step);
    const reason = step.reason || text;
    return `<article class="hive-step-card hive-step-handoff swarm-msg-card" data-step-idx="${index}" data-step-kind="handoff">
      ${badgeAvatar(avatar, route.from, route.fromName)}
      <div class="swarm-msg-main">
        <div class="hive-step-head">
          <span class="hive-step-kind">${esc(LABELS.handoff)}</span>
          <span class="hive-handoff-route"><strong>${esc(shortHandle(route.fromName))}</strong><span class="hive-handoff-arrow">→</span><strong>${esc(shortHandle(route.toName))}</strong></span>
          ${turnTag}
          <span class="swarm-msg-meta">${seq}${clock ? ` · ${esc(clock)}` : ""}</span>
          ${stateTag(step.status)}
        </div>
        ${reason ? `<div class="hive-step-body">${esc(reason)}</div>` : ""}
        ${step.error ? `<div class="hive-warning">${esc(step.error)}</div>` : ""}
      </div>
    </article>`;
  }

  if (step.kind === "delegate") {
    const hasResult = Boolean(text);
    const shouldOpen = hasResult && ["failed", "error", "interrupted"].includes(step.status);
    const fromName = room.hive?.lead_agent ? shortHandle(agentName(room, room.hive.lead_agent)) : "@Lead";
    const toName = shortHandle(agentName(room, step.agent));
    return `<article class="hive-step-card hive-step-delegate swarm-msg-card" data-step-idx="${index}" data-step-kind="delegate">
      ${badgeAvatar(avatar, step.agent, agentName(room, step.agent))}
      <div class="swarm-msg-main">
        <div class="hive-step-head">
          <span class="hive-step-kind">${esc(LABELS.delegate)}</span>
          <strong>${esc(fromName)}</strong><span class="swarm-msg-arrow">→</span><strong>${esc(toName)}</strong>
          ${step.role ? `<span class="hive-step-role">${esc(step.role)}</span>` : ""}
          ${turnTag}
          <span class="swarm-msg-meta">${seq}${clock ? ` · ${esc(clock)}` : ""}</span>
          ${stateTag(step.status)}
        </div>
        ${task ? `<p class="hive-step-body">${esc(task)}</p>` : ""}
        ${step.error ? `<div class="hive-warning">${esc(step.error)}</div>` : ""}
        ${hasResult ? `<details class="hive-step-detail" ${shouldOpen ? "open" : ""}><summary>查看结果</summary><div class="md-body">${md(text)}</div></details>` : ""}
      </div>
    </article>`;
  }

  if (step.kind === "complete") {
    const actor = step.agent || room.hive?.active_agent || room.hive?.lead_agent;
    return `<article class="hive-step-card hive-step-complete swarm-msg-card" data-step-idx="${index}" data-step-kind="complete">
      ${badgeAvatar(avatar, actor, agentName(room, actor))}
      <div class="swarm-msg-main">
        <div class="hive-step-head">
          <span class="hive-step-kind">${esc(LABELS.complete)}</span>
          <strong>${esc(shortHandle(agentName(room, actor)))}</strong>
          ${turnTag}
          <span class="swarm-msg-meta">${seq}${clock ? ` · ${esc(clock)}` : ""}</span>
          ${stateTag(step.status)}
        </div>
        ${text ? clampableMarkdown(md(text), text, `step-${index}`, expandedSet) : ""}
        ${step.error ? `<div class="hive-warning">${esc(step.error)}</div>` : ""}
      </div>
    </article>`;
  }

  return `<article class="hive-step-card hive-step-plan swarm-msg-card" data-step-idx="${index}" data-step-kind="${esc(step.kind)}">
    ${badgeAvatar(avatar, step.agent, agentName(room, step.agent))}
    <div class="swarm-msg-main">
      <div class="hive-step-head">
        <span class="hive-step-kind">${esc(LABELS[step.kind] || step.kind)}</span>
        <strong>${esc(shortHandle(agentName(room, step.agent)))}</strong>
        ${step.role ? `<span class="hive-step-role">${esc(step.role)}</span>` : ""}
        ${turnTag}
        <span class="swarm-msg-meta">${seq}${clock ? ` · ${esc(clock)}` : ""}</span>
        ${stateTag(step.status)}
      </div>
      ${task ? `<p class="hive-step-body">${esc(task)}</p>` : ""}
      ${text ? clampableMarkdown(md(text), text, `step-${index}`, expandedSet) : ""}
      ${step.error ? `<div class="hive-warning">${esc(step.error)}</div>` : ""}
    </div>
  </article>`;
}

function autonomousBoardHtml(room, avatar, md, query, expandedSet) {
  const q = String(query || "").trim().toLowerCase();
  const steps = room.hive?.steps || [];
  const usedReplies = new Set(steps.map((s) => s.reply_id).filter(Boolean));
  const matchStep = (s) => {
    if (!q) return true;
    return [
      agentName(room, s.agent),
      agentName(room, s.from_agent),
      agentName(room, s.to_agent),
      LABELS[s.kind],
      s.role,
      stepTask(s),
      s.reason,
      stepText(room, s),
      s.error,
    ].some((v) => String(v || "").toLowerCase().includes(q));
  };

  const blocks = [];
  for (let i = 0; i < steps.length; ) {
    if (steps[i].kind === "delegate") {
      const batch = [];
      const wave = steps[i].group ?? steps[i].turn;
      while (i < steps.length && steps[i].kind === "delegate" && (steps[i].group ?? steps[i].turn) === wave) {
        if (matchStep(steps[i])) batch.push(renderStepCard(room, steps[i], i, avatar, md, expandedSet));
        i++;
      }
      if (batch.length) blocks.push(`<div class="hive-delegate-grid">${batch.join("")}</div>`);
    } else {
      if (matchStep(steps[i])) blocks.push(renderStepCard(room, steps[i], i, avatar, md, expandedSet));
      i++;
    }
  }

  const allMessages = (room.messages || []).filter((m) => !usedReplies.has(m.id));
  const messages = q
    ? allMessages.filter((m) => [m.sender_name, m.content, ...(m.mentions || [])].some((v) => String(v || "").toLowerCase().includes(q)))
    : allMessages;
  const messagesHtml = messages.length
    ? `<div class="hive-section-label">消息与人工干预记录</div><div class="swarm-feed-list">` +
      messages
        .map((m, idx) => {
          const to = m.sender_type === "system" ? "" : (m.mentions || []).map((k) => shortHandle(agentName(room, k))).join("、");
          const actionTag = m.action === "steer" ? "引导" : m.action === "note" ? "笔记" : m.action === "pause" ? "暂停" : m.action === "resume" ? "继续" : m.action === "cancel" ? "中止" : "";
          const clock = shortClock(m.timestamp_ms) || formatTime(m.timestamp_ms);
          if (m.sender_type === "system") {
            return `<article class="hive-event" data-id="${esc(m.id)}" data-type="system">
              <p>${esc(m.content)}</p>
              <header><time>#${steps.length + idx + 1}${clock ? ` · ${esc(clock)}` : ""}</time></header>
            </article>`;
          }
          return `<article class="hive-event swarm-msg-card" data-id="${esc(m.id)}" data-type="${esc(m.sender_type)}">
            ${badgeAvatar(avatar, m.sender_type === "agent" ? m.sender_name : "user", m.sender_name || "你")}
            <div class="swarm-msg-main">
              <div class="swarm-msg-head">
                <strong>${esc(shortHandle(m.sender_name || "你"))}</strong>
                ${to ? `<span class="swarm-msg-arrow">→</span><span class="swarm-msg-to">${esc(to)}</span>` : ""}
                ${actionTag ? `<span class="tag">${esc(actionTag)}</span>` : ""}
                <span class="swarm-msg-meta">#${steps.length + idx + 1}${clock ? ` · ${esc(clock)}` : ""}</span>
              </div>
              ${m.sender_type === "agent" ? clampableMarkdown(md(m.content), m.content, `msg-${m.id}`, expandedSet) : `<p class="swarm-msg-text">${esc(m.content)}</p>`}
            </div>
          </article>`;
        })
        .join("") +
      `</div>`
    : "";

  const emptyHtml =
    !blocks.length && !messages.length
      ? `<p class="hive-caption">${q ? "未找到匹配的消息或步骤" : hiveStatus(room) === "planning" ? "主代理正在分析目标并自主规划步骤…" : "还没有协作记录"}</p>`
      : "";

  return `<div class="hive-timeline">${blocks.join("")}${emptyHtml}</div>${messagesHtml}`;
}

function legacyBoardHtml(room, avatar, md, query, expandedSet) {
  const q = String(query || "").trim().toLowerCase();
  const raw = room.messages || [];
  const filtered = q
    ? raw.filter((m) => [m.sender_name, m.content, ...(m.mentions || [])].some((v) => String(v || "").toLowerCase().includes(q)))
    : raw;
  const messages = filtered
    .map((m, idx) => {
      const step = (room.hive.steps || []).find((s) => s.reply_id === m.id);
      const to = m.sender_type === "system" ? "" : (m.mentions || []).map((k) => shortHandle(agentName(room, k))).join("、");
      const clock = shortClock(m.timestamp_ms) || formatTime(m.timestamp_ms);
      if (m.sender_type === "system") {
        return `<article class="hive-event" data-id="${esc(m.id)}" data-type="system">
          <p>${esc(m.content)}</p><header><time>#${idx + 1}${clock ? ` · ${esc(clock)}` : ""}</time></header>
        </article>`;
      }
      return `<article class="hive-event swarm-msg-card" data-id="${esc(m.id)}" data-type="${esc(m.sender_type)}">
        ${badgeAvatar(avatar, m.sender_type === "agent" ? m.sender_name : "user", m.sender_name || "你")}
        <div class="swarm-msg-main">
          <div class="swarm-msg-head">
            <strong>${esc(shortHandle(m.sender_name || "系统"))}</strong>
            ${to ? `<span class="swarm-msg-arrow">→</span><span class="swarm-msg-to">${esc(to)}</span>` : ""}
            ${step ? `<span class="tag">${esc(LABELS[step.kind] || step.kind)}</span>` : ""}
            <span class="swarm-msg-meta">#${idx + 1}${clock ? ` · ${esc(clock)}` : ""}</span>
          </div>
          ${m.sender_type === "agent" ? clampableMarkdown(md(m.content), m.content, `msg-${m.id}`, expandedSet) : `<p class="swarm-msg-text">${esc(m.content)}</p>`}
        </div>
      </article>`;
    })
    .join("");
  const notices = (room.hive.steps || [])
    .filter((s) => s.error && s.status !== "failed")
    .map((s) => `<p class="hive-warning">${esc(LABELS[s.kind] || s.kind)} · ${esc(s.error)}</p>`)
    .join("");
  return `<div class="swarm-feed-list">${messages + notices || `<p class="hive-caption">${q ? "未找到匹配的消息" : "还没有群聊消息"}</p>`}</div>`;
}

function membersHtml(room, avatar, stamp, query) {
  const native = room.hive?.mode === "native";
  const q = String(query || "").trim().toLowerCase();
  const activeKey = room.hive?.active_agent || room.hive?.lead_agent;
  const members = resolveAllMembers(room);

  const enriched = members.map((m, idx) => {
    const meta = memberDisplayMeta(m);
    const steps = native
      ? []
      : (room.hive?.steps || []).filter((s) => s.agent === m.agent_type || s.to_agent === m.agent_type || s.target_agent === m.agent_type);
    const task = steps.find(isStepActive) || steps.at(-1) || m;
    const status = native ? m.status || "recorded" : task?.status || m.status || "idle";
    const isLead = native ? !m.parent && idx === 0 : Boolean(activeKey && m.agent_type === activeKey);
    const latestStepMsg = steps.length
      ? cleanMessagePreview(stepText(room, steps.at(-1)) || stepTask(steps.at(-1)) || "")
      : "";
    const lastMsg = native ? memberLastMessage(m) : latestStepMsg || cleanMessagePreview(m.record?.last_message || "");
    const messageBody = lastMsg || "暂无回复";
    const hasReply = Boolean(lastMsg);
    const metaRight = [
      m.model || (native ? shortAgentLabel(m.agent_type) : "CLI 默认模型"),
      native && m.record?.updated_at ? shortClock(m.record.updated_at) || stamp(m.record.updated_at) : "",
    ]
      .filter(Boolean)
      .join(" · ");
    return { m, meta, status, isLead, messageBody, hasReply, metaRight, done: isDone(status) && !isLead };
  });

  const filtered = q
    ? enriched.filter(({ m, meta, messageBody }) =>
        [m.key, meta.title, meta.badge, m.display_name, m.agent_type, m.role, m.model, messageBody].some((v) =>
          String(v || "").toLowerCase().includes(q)
        )
      )
    : enriched;

  if (!filtered.length) {
    return `<p class="hive-caption">${q ? "未找到匹配的成员" : "主代理规划中，委派的子代理将自动出现在这里。"}</p>`;
  }

  const activeRows = filtered.filter((x) => !x.done);
  const doneRows = filtered.filter((x) => x.done);

  const renderRow = ({ m, meta, status, isLead, messageBody, hasReply, metaRight }) => {
    const tag = native ? "button" : "article";
    const extra = native ? ` type="button" data-open-record="${esc(m.key)}" data-depth="${m.depth || 0}"` : "";
    return `<${tag}${extra} class="hive-person swarm-member-card${isLead ? " is-lead" : ""}${native ? " is-clickable" : ""}">
      <div class="swarm-member-top">
        ${badgeAvatar(avatar, m.agent_type, meta.title)}
        <div class="swarm-member-identity">
          <div class="swarm-member-name-row">
            <strong>${esc(meta.handle)}</strong>
            ${meta.isTaskTitle ? `<span class="swarm-kind-pill">${esc(meta.badge)}</span>` : ""}
            ${isLead ? `<span class="hive-step-kind">${native ? "根成员" : "当前主代理"}</span>` : ""}
            ${stateTag(status)}
          </div>
          ${meta.subtitle ? `<span class="swarm-member-role">${esc(meta.subtitle)}</span>` : ""}
        </div>
      </div>
      <div class="swarm-member-body">
        <p class="swarm-member-message${hasReply ? "" : " is-empty"}">${esc(messageBody)}</p>
      </div>
      <div class="swarm-member-bottom">
        ${agentPill(m.agent_type, shortAgentLabel(m.agent_type))}
        <small>${esc(metaRight)}</small>
      </div>
    </${tag}>`;
  };

  const parts = [];
  if (activeRows.length) {
    parts.push(`<div class="swarm-member-list">${activeRows.map(renderRow).join("")}</div>`);
  }
  if (doneRows.length) {
    parts.push(`<details class="swarm-members-archive" open>
      <summary>${glyphChevron(12)}<span>已完成 / 归档 · ${doneRows.length}</span></summary>
      <div class="swarm-member-list">${doneRows.map(renderRow).join("")}</div>
    </details>`);
  }
  return parts.join("");
}

/* ===== Tab 4: Original Axial Honeycomb Graph ===== */

const HEX_SQRT3 = Math.sqrt(3);
const HEX_STEP = 64;
const HEX_RADIUS = 43;

// Six standard axial neighbor directions.
const AXIAL_DIRS = [
  [1, 0],
  [1, -1],
  [0, -1],
  [-1, 0],
  [-1, 1],
  [0, 1],
];

// Landscape-first ring ordering so compact drawer viewports display a wide, balanced honeycomb.
const RING1_BALANCED = [
  [1, 0],
  [-1, 0],
  [1, -1],
  [0, -1],
  [0, 1],
  [-1, 1],
];

function hexKey(q, r) {
  return `${q},${r}`;
}

function axialDistance(q1, r1, q2, r2) {
  const dq = q1 - q2;
  const dr = r1 - r2;
  return (Math.abs(dq) + Math.abs(dq + dr) + Math.abs(dr)) / 2;
}

function axialToPixel(q, r, step = HEX_STEP) {
  return {
    x: HEX_SQRT3 * step * (q + r / 2),
    y: 1.5 * step * r,
  };
}

function hexVertex(cx, cy, radius, index) {
  const rad = (Math.PI / 180) * (60 * index - 90);
  return {
    x: cx + Math.cos(rad) * radius,
    y: cy + Math.sin(rad) * radius,
  };
}

function roundedHexPath(cx, cy, radius, cornerRatio = 0.16) {
  const pts = Array.from({ length: 6 }, (_, i) => hexVertex(cx, cy, radius, i));
  let d = "";
  for (let i = 0; i < 6; i++) {
    const cur = pts[i];
    const prev = pts[(i + 5) % 6];
    const next = pts[(i + 1) % 6];
    const ax = cur.x + (prev.x - cur.x) * cornerRatio;
    const ay = cur.y + (prev.y - cur.y) * cornerRatio;
    const bx = cur.x + (next.x - cur.x) * cornerRatio;
    const by = cur.y + (next.y - cur.y) * cornerRatio;
    d += i === 0 ? `M ${ax.toFixed(1)} ${ay.toFixed(1)}` : ` L ${ax.toFixed(1)} ${ay.toFixed(1)}`;
    d += ` Q ${cur.x.toFixed(1)} ${cur.y.toFixed(1)} ${bx.toFixed(1)} ${by.toFixed(1)}`;
  }
  return `${d} Z`;
}

function axialRing(cq, cr, radius) {
  if (radius <= 0) return [[cq, cr]];
  const out = [];
  let q = cq + AXIAL_DIRS[4][0] * radius;
  let r = cr + AXIAL_DIRS[4][1] * radius;
  for (let side = 0; side < 6; side++) {
    const [dq, dr] = AXIAL_DIRS[side];
    for (let step = 0; step < radius; step++) {
      out.push([q, r]);
      q += dq;
      r += dr;
    }
  }
  return out;
}

function findFreeAxialSlot(targetQ, targetR, occupied, biasQ = 0, biasR = 0) {
  const baseKey = hexKey(targetQ, targetR);
  if (!occupied.has(baseKey)) return [targetQ, targetR];

  const basePt = axialToPixel(targetQ, targetR, 1);
  const biasPt = axialToPixel(biasQ, biasR, 1);
  const hasBias = biasQ !== targetQ || biasR !== targetR;

  for (let ring = 1; ring <= 8; ring++) {
    const candidates = axialRing(targetQ, targetR, ring).filter(([q, r]) => !occupied.has(hexKey(q, r)));
    if (!candidates.length) continue;
    candidates.sort((a, b) => {
      const pa = axialToPixel(a[0], a[1], 1);
      const pb = axialToPixel(b[0], b[1], 1);
      // Keep layout compact and landscape-balanced while fanning children cleanly around parent.
      const aspectA = Math.abs(pa.y) * 1.45 + Math.abs(pa.x) * 0.55;
      const aspectB = Math.abs(pb.y) * 1.45 + Math.abs(pb.x) * 0.55;
      const biasA = hasBias ? Math.hypot(pa.x - biasPt.x, pa.y - biasPt.y) * 0.45 : 0;
      const biasB = hasBias ? Math.hypot(pb.x - biasPt.x, pb.y - biasPt.y) * 0.45 : 0;
      const parentA = Math.hypot(pa.x - basePt.x, pa.y - basePt.y) * 0.9;
      const parentB = Math.hypot(pb.x - basePt.x, pb.y - basePt.y) * 0.9;
      return aspectA + biasA + parentA - (aspectB + biasB + parentB);
    });
    return candidates[0];
  }
  return [targetQ, targetR];
}

function buildConnectorPath(fromPos, toPos, isCurved, curveSign = 1) {
  const dx = toPos.x - fromPos.x;
  const dy = toPos.y - fromPos.y;
  const dist = Math.hypot(dx, dy) || 1;
  const ux = dx / dist;
  const uy = dy / dist;
  const trimStart = HEX_RADIUS + 2;
  const trimEnd = HEX_RADIUS + 4;
  const sx = fromPos.x + ux * trimStart;
  const sy = fromPos.y + uy * trimStart;
  const ex = toPos.x - ux * trimEnd;
  const ey = toPos.y - uy * trimEnd;
  if (!isCurved || dist <= HEX_STEP * 1.95) {
    return `M ${sx.toFixed(1)} ${sy.toFixed(1)} L ${ex.toFixed(1)} ${ey.toFixed(1)}`;
  }
  const mx = (sx + ex) / 2;
  const my = (sy + ey) / 2;
  const nx = -uy * curveSign;
  const ny = ux * curveSign;
  const bow = Math.min(34, Math.max(14, dist * 0.14));
  return `M ${sx.toFixed(1)} ${sy.toFixed(1)} Q ${(mx + nx * bow).toFixed(1)} ${(my + ny * bow).toFixed(1)} ${ex.toFixed(1)} ${ey.toFixed(1)}`;
}

function computeHoneycombLayout(nodes, edges, rootId) {
  const axial = new Map();
  const occupied = new Set();

  const assign = (id, q, r) => {
    axial.set(id, { q, r });
    occupied.add(hexKey(q, r));
  };

  if (!nodes.length) {
    return {
      width: 440,
      height: 300,
      positions: new Map(),
      axial,
      lattice: [],
      edgePaths: [],
      contentBounds: { x: 0, y: 0, w: 440, h: 300 },
    };
  }

  // Place root / lead cell at exact honeycomb origin (0, 0).
  const firstId = rootId && nodes.some((n) => n.id === rootId) ? rootId : nodes[0].id;
  assign(firstId, 0, 0);

  // Build parent -> children map for clean breadth-first placement.
  const childrenOf = new Map();
  for (const n of nodes) childrenOf.set(n.id, []);
  for (const e of edges) {
    if (childrenOf.has(e.from) && e.to !== firstId) {
      childrenOf.get(e.from).push(e.to);
    }
  }

  // Group direct children of origin evenly on Ring 1 (or spill to Ring 2+).
  const queue = [firstId];
  const visited = new Set([firstId]);
  while (queue.length) {
    const parentId = queue.shift();
    const pCoord = axial.get(parentId);
    const kids = (childrenOf.get(parentId) || []).filter((id) => !visited.has(id));
    if (!kids.length) continue;

    if (parentId === firstId && kids.length <= 6) {
      // Spread direct children using landscape-first Ring 1 symmetry around (0, 0).
      kids.forEach((kidId, idx) => {
        const [dq, dr] = RING1_BALANCED[idx];
        const [q, r] = findFreeAxialSlot(dq, dr, occupied, dq, dr);
        assign(kidId, q, r);
        visited.add(kidId);
        queue.push(kidId);
      });
    } else {
      kids.forEach((kidId, idx) => {
        const aimQ = pCoord.q + (pCoord.q >= 0 ? 1 : -1);
        const aimR = pCoord.r + (idx % 2 === 0 ? 0 : pCoord.r >= 0 ? -1 : 1);
        const [q, r] = findFreeAxialSlot(pCoord.q, pCoord.r, occupied, aimQ, aimR);
        assign(kidId, q, r);
        visited.add(kidId);
        queue.push(kidId);
      });
    }
  }

  // Place any remaining disconnected nodes onto the next open spiral ring around origin.
  for (const n of nodes) {
    if (visited.has(n.id)) continue;
    const [q, r] = findFreeAxialSlot(0, 0, occupied, 1, 0);
    assign(n.id, q, r);
    visited.add(n.id);
  }

  // Convert axial coordinates to raw pixel space and compute tight content bounds.
  const rawPos = new Map();
  let minX = Infinity;
  let maxX = -Infinity;
  let minY = Infinity;
  let maxY = -Infinity;
  let maxRing = 1;
  for (const [id, coord] of axial.entries()) {
    const pt = axialToPixel(coord.q, coord.r, HEX_STEP);
    rawPos.set(id, pt);
    minX = Math.min(minX, pt.x);
    maxX = Math.max(maxX, pt.x);
    minY = Math.min(minY, pt.y);
    maxY = Math.max(maxY, pt.y);
    maxRing = Math.max(maxRing, axialDistance(0, 0, coord.q, coord.r));
  }

  const margin = 92;
  const rawW = maxX - minX + margin * 2;
  const rawH = maxY - minY + margin * 2;
  const width = Math.max(440, Math.round(rawW));
  const height = Math.max(300, Math.round(rawH));
  const shiftX = (width - (maxX + minX)) / 2;
  const shiftY = (height - (maxY + minY)) / 2;

  const positions = new Map();
  for (const [id, pt] of rawPos.entries()) {
    positions.set(id, { x: pt.x + shiftX, y: pt.y + shiftY });
  }

  // Generate clean static background honeycomb lattice framing the graph.
  const lattice = [];
  const latticeRadius = Math.min(6, maxRing + 1);
  for (let q = -latticeRadius; q <= latticeRadius; q++) {
    const rMin = Math.max(-latticeRadius, -q - latticeRadius);
    const rMax = Math.min(latticeRadius, -q + latticeRadius);
    for (let r = rMin; r <= rMax; r++) {
      if (occupied.has(hexKey(q, r))) continue;
      const pt = axialToPixel(q, r, HEX_STEP);
      const x = pt.x + shiftX;
      const y = pt.y + shiftY;
      if (x < -HEX_RADIUS || x > width + HEX_RADIUS || y < -HEX_RADIUS || y > height + HEX_RADIUS) continue;
      lattice.push({ x, y });
    }
  }

  // Precompute clean connector paths between occupied hex borders.
  const edgePaths = edges
    .map((e, idx) => {
      const fromPos = positions.get(e.from);
      const toPos = positions.get(e.to);
      const fc = axial.get(e.from);
      const tc = axial.get(e.to);
      if (!fromPos || !toPos || !fc || !tc) return null;
      const hexDist = axialDistance(fc.q, fc.r, tc.q, tc.r);
      const isCurved = hexDist > 1;
      const curveSign = idx % 2 === 0 ? 1 : -1;
      return {
        ...e,
        d: buildConnectorPath(fromPos, toPos, isCurved, curveSign),
      };
    })
    .filter(Boolean);

  const padBox = HEX_RADIUS + 26;
  const contentBounds = {
    x: Math.max(0, minX + shiftX - padBox),
    y: Math.max(0, minY + shiftY - padBox),
    w: Math.min(width, maxX - minX + padBox * 2),
    h: Math.min(height, maxY - minY + padBox * 2),
  };

  return { width, height, positions, axial, lattice, edgePaths, contentBounds };
}

function hiveClusterIcon(kind) {
  if (kind === "session") {
    return `<svg width="13" height="13" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="2.5" y="3" width="11" height="8" rx="1.8"/><path d="M5.5 13h5M8 11v2"/></svg>`;
  }
  return `<svg width="13" height="13" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M8 1.8 13.2 4.8v6L8 13.8 2.8 10.8v-6z"/></svg>`;
}

function hiveUserMarkSvg(size = 16) {
  return `<svg width="${size}" height="${size}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="12" cy="8.5" r="3.6"/><path d="M5.5 19.2c1.2-3.3 3.7-5 6.5-5s5.3 1.7 6.5 5"/></svg>`;
}

function hiveHandoffMarkSvg(size = 16) {
  return `<svg width="${size}" height="${size}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M5 12h13"/><path d="m13 7 5 5-5 5"/></svg>`;
}

function buildHiveMapModel(room) {
  const native = room.hive?.mode === "native";
  const isGroup = room.hive?.mode === "group";
  const auto = isAutonomousHive(room);
  const st = hiveStatus(room);
  const metrics = countMetrics(room);

  const devices = []; // { name, kind, cellIds }
  const cells = new Map(); // id -> cell descriptor
  const edges = []; // { from, to, isHandoff, isRunning }
  const edgeKeys = new Set();
  let rootId = null;

  const addDevice = (name, kind = "cluster") => {
    const idx = devices.length;
    devices.push({ name: name || `分组 ${idx + 1}`, kind, cellIds: [] });
    return idx;
  };
  const addCell = (cell) => {
    cells.set(cell.id, cell);
    devices[cell.device].cellIds.push(cell.id);
    if (!rootId && cell.isRoot) rootId = cell.id;
    return cell;
  };
  const addEdge = (from, to, isHandoff = false, isRunning = false) => {
    if (!from || !to || from === to || !cells.has(from) || !cells.has(to)) return;
    const k = `${from}=>${to}`;
    if (edgeKeys.has(k)) return;
    edgeKeys.add(k);
    edges.push({ from, to, isHandoff, isRunning });
  };

  if (native) {
    const members = room.members || [];
    const rootIdx = addDevice(clampText(room.title || "主会话", 14), "session");
    const rootTone = members.some((m) => isWorking(m.status)) ? "running" : "done";
    addCell({
      id: "__root__",
      device: rootIdx,
      isRoot: true,
      agentType: members[0]?.agent_type || "claude",
      title: room.title || "主会话",
      shortLabel: clampUnits(room.title || "主会话", 10),
      badge: "SESSION",
      subtitle: `${metrics.memberCount} 位子代理`,
      status: rootTone === "running" ? "working" : "recorded",
      statusLabel: rootTone === "running" ? "进行中" : "已记录",
      tone: rootTone,
      busy: rootTone === "running",
      waiting: false,
      asked: false,
      failed: false,
      isHandoff: false,
      preview: room.project_dir || "当前主会话",
      actionLabel: "查看概览",
      actionType: "overview",
      cls: "is-root",
    });

    const byKey = new Map(members.map((m) => [m.key, m]));
    const prefixCounts = new Map();
    for (const m of members) {
      const p = extractPrefix(m.role) || extractPrefix(m.display_name);
      if (p) prefixCounts.set(p, (prefixCounts.get(p) || 0) + 1);
    }
    const usePrefix = [...prefixCounts.values()].some((n) => n >= 2);
    const topAncestor = (m) => {
      let cur = m;
      let guard = 0;
      while (cur?.parent && byKey.has(cur.parent) && guard++ < 10) cur = byKey.get(cur.parent);
      return cur;
    };

    const groupDevIdx = new Map();
    for (const m of members) {
      const meta = memberDisplayMeta(m);
      let gKey = "members";
      let gName = "子代理";
      if (usePrefix) {
        const p = extractPrefix(m.role) || extractPrefix(m.display_name);
        if (p && prefixCounts.get(p) >= 2) {
          gKey = `p:${p}`;
          gName = p;
        }
      } else {
        const root = topAncestor(m);
        if (root) {
          const rMeta = memberDisplayMeta(root);
          gKey = `r:${root.key}`;
          gName = clampText(rMeta.title || "子代理", 14);
        }
      }
      if (!groupDevIdx.has(gKey)) {
        groupDevIdx.set(gKey, addDevice(gName, "cluster"));
      }
      const devIdx = groupDevIdx.get(gKey);
      const tone = statusTone(m.status || "recorded");
      const lastMsg = memberLastMessage(m);
      addCell({
        id: m.key,
        device: devIdx,
        isRoot: false,
        agentType: m.agent_type,
        title: meta.title,
        shortLabel: clampUnits(meta.title || meta.badge, 9),
        badge: meta.isTaskTitle ? meta.badge : shortAgentLabel(m.agent_type),
        subtitle: meta.subtitle || m.model || "",
        status: m.status || "recorded",
        statusLabel: STATUS[m.status || "recorded"] || m.status || "有记录",
        tone,
        busy: tone === "running",
        waiting: m.status === "paused",
        asked: m.status === "pending",
        failed: tone === "failed",
        isHandoff: false,
        preview: lastMsg || (!meta.isTaskTitle && m.role ? m.role : "暂无回复"),
        recordKey: m.key,
        depth: m.depth ?? 0,
        actionLabel: "查看记录",
        actionType: "record",
        cls: m.depth > 0 ? "is-nested" : "",
      });
    }

    for (const m of members) {
      const parentId = m.parent && cells.has(m.parent) ? m.parent : "__root__";
      addEdge(parentId, m.key, false, isWorking(m.status));
    }
  } else if (isGroup) {
    const members = room.members || [];
    const messages = room.messages || [];
    const rootDevIdx = addDevice(clampText(room.title || "协作群", 14), "session");
    const workingCount = members.filter((m) => m.status === "working").length;
    addCell({
      id: "__root__",
      device: rootDevIdx,
      isRoot: true,
      agentType: "chief",
      title: room.title || "群聊",
      shortLabel: clampUnits(room.title || "群聊", 9),
      badge: "群聊",
      subtitle: room.goal || `${members.length} 位成员`,
      status: workingCount > 0 ? "running" : "done",
      statusLabel: workingCount > 0 ? `${workingCount} 执行中` : `${members.length} 位成员`,
      tone: workingCount > 0 ? "running" : "done",
      busy: workingCount > 0,
      waiting: false,
      asked: false,
      failed: false,
      isHandoff: false,
      preview: room.goal || `共 ${members.length} 位成员 · ${messages.length} 条消息`,
      actionLabel: "查看成员",
      actionType: "members",
      cls: "is-root",
    });

    const memberCellIds = new Map();
    const memberById = new Map();
    const memberByName = new Map();
    members.forEach((m, idx) => {
      const cid = m.id || m.key || `grp-${idx}`;
      const meta = memberDisplayMeta(m);
      const title = m.display_name || meta.title || shortAgentLabel(m.agent_type);
      const tone = m.status === "working" ? "running" : "done";
      const lastMsg = [...messages]
        .reverse()
        .find((msg) => (msg.member_id && msg.member_id === m.id) || (!msg.member_id && msg.agent_type === m.agent_type && msg.sender_name === m.display_name));
      const previewText = lastMsg?.content
        ? cleanMessagePreview(lastMsg.content)
        : m.role || meta.subtitle || "等待发言";
      addCell({
        id: cid,
        device: rootDevIdx,
        isRoot: false,
        agentType: m.agent_type,
        avatar: m.avatar || null,
        memberId: cid,
        title,
        shortLabel: clampUnits(title, 9),
        badge: shortAgentLabel(m.agent_type),
        subtitle: [m.role, m.model].filter(Boolean).join(" · ") || "群聊成员",
        status: m.status === "working" ? "working" : "idle",
        statusLabel: m.status === "working" ? "发言中" : "就绪",
        tone,
        busy: tone === "running",
        waiting: false,
        asked: false,
        failed: false,
        isHandoff: false,
        preview: previewText,
        actionLabel: "管理成员",
        actionType: "members",
        cls: "",
      });
      memberCellIds.set(cid, m);
      if (m.id) memberById.set(m.id, cid);
      if (m.display_name) memberByName.set(String(m.display_name).toLowerCase(), cid);
      addEdge("__root__", cid, false, m.status === "working");
    });

    // Add golden handoff edges for real @mention relays between members.
    const seenRelay = new Set();
    for (const msg of messages) {
      const fromCid = (msg.member_id && memberById.get(msg.member_id))
        || (msg.sender_name && memberByName.get(String(msg.sender_name).toLowerCase()));
      if (!fromCid || !msg.content) continue;
      const lower = String(msg.content).toLowerCase();
      for (const [cid, target] of memberCellIds.entries()) {
        if (cid === fromCid) continue;
        const nameHit = target.display_name && lower.includes(`@${String(target.display_name).toLowerCase()}`);
        const idHit = target.id && lower.includes(`@${String(target.id).toLowerCase()}`);
        if (nameHit || idHit) {
          const edgeKey = `${fromCid}->${cid}`;
          if (!seenRelay.has(edgeKey)) {
            seenRelay.add(edgeKey);
            addEdge(fromCid, cid, true, target.status === "working");
          }
        }
      }
    }
  } else {
    const steps = room.hive?.steps || [];
    const leadKey = room.hive?.lead_agent || room.hive?.active_agent || room.members?.[0]?.agent_type || "lead";
    const agentDevIdx = new Map();
    const ensureAgentDev = (key) => {
      const k = key || leadKey;
      if (!agentDevIdx.has(k)) {
        agentDevIdx.set(k, addDevice(agentName(room, k), "cluster"));
      }
      return agentDevIdx.get(k);
    };

    ensureAgentDev(leadKey);
    if (!steps.length) {
      addCell({
        id: "__root__",
        device: ensureAgentDev(leadKey),
        isRoot: true,
        agentType: leadKey,
        title: agentName(room, leadKey),
        shortLabel: clampUnits(agentName(room, leadKey), 9),
        badge: "LEAD",
        subtitle: room.goal || "",
        status: st,
        statusLabel: STATUS[st] || st,
        tone: statusTone(st),
        busy: isWorking(st),
        waiting: st === "paused",
        asked: st === "pending",
        failed: isFailed(st),
        isHandoff: false,
        preview: "主代理正在分析目标并拆解步骤…",
        actionLabel: "查看概览",
        actionType: "overview",
        cls: "is-root",
      });
    } else {
      const stepItems = [];
      steps.forEach((s, idx) => {
        const isHandoff = s.kind === "handoff";
        const route = isHandoff ? handoffRoute(room, s) : null;
        const actor = isHandoff ? route.to : s.agent || leadKey;
        const devIdx = ensureAgentDev(actor);
        const tone = statusTone(s.status);
        const id = `step-${idx}`;
        const title = isHandoff
          ? `${route.fromName} → ${route.toName}`
          : s.role || stepTask(s) || LABELS[s.kind] || s.kind;
        const shortLabel = isHandoff
          ? clampUnits(route.toName, 10)
          : clampUnits(s.role || LABELS[s.kind] || agentName(room, actor), 10);
        const body = isHandoff
          ? s.reason || stepText(room, s) || "控制权移交"
          : cleanMessagePreview(stepText(room, s) || stepTask(s) || s.error || "暂无回复");
        addCell({
          id,
          device: devIdx,
          isRoot: s.kind === "plan" && idx === 0,
          agentType: actor,
          title,
          shortLabel,
          badge: isHandoff ? "移交" : LABELS[s.kind] || shortAgentLabel(actor),
          subtitle: s.turn != null ? `第 ${s.turn} 轮` : agentName(room, actor),
          status: s.status || "pending",
          statusLabel: STATUS[s.status] || s.status || "等待中",
          tone,
          busy: isWorking(s.status),
          waiting: s.status === "paused",
          asked: s.status === "pending",
          failed: isFailed(s.status),
          isHandoff,
          preview: body,
          stepIdx: idx,
          replyId: !auto && s.reply_id ? s.reply_id : "",
          stepOrder: idx,
          totalSteps: steps.length,
          actionLabel: isHandoff ? "查看移交" : "查看步骤",
          actionType: !auto && s.reply_id ? "reply" : "step",
          cls: [
            s.kind === "plan" && idx === 0 ? "is-root" : "",
            s.kind === "plan" ? "is-plan" : "",
            isHandoff ? "is-handoff" : "",
            s.kind === "complete" ? "is-complete" : "",
          ]
            .filter(Boolean)
            .join(" "),
        });
        stepItems.push({ id, step: s, isHandoff });
      });

      // Connect sequential steps and parallel delegate waves cleanly.
      let prevLayerIds = [];
      for (let i = 0; i < stepItems.length; ) {
        const cur = stepItems[i];
        if (cur.step.kind === "delegate") {
          const wave = cur.step.group ?? cur.step.turn;
          const batch = [];
          while (
            i < stepItems.length &&
            stepItems[i].step.kind === "delegate" &&
            (stepItems[i].step.group ?? stepItems[i].step.turn) === wave
          ) {
            batch.push(stepItems[i]);
            i++;
          }
          for (const item of batch) {
            for (const pId of prevLayerIds) {
              addEdge(pId, item.id, false, isWorking(item.step.status));
            }
          }
          prevLayerIds = batch.map((b) => b.id);
        } else {
          for (const pId of prevLayerIds) {
            addEdge(pId, cur.id, cur.isHandoff, isWorking(cur.step.status));
          }
          prevLayerIds = [cur.id];
          i++;
        }
      }
    }
  }

  const matesOf = (cellId) => {
    const set = new Set();
    for (const e of edges) {
      if (e.from === cellId) set.add(e.to);
      else if (e.to === cellId) set.add(e.from);
    }
    return set;
  };

  const nodeList = [...cells.values()];
  const layout = computeHoneycombLayout(nodeList, edges, rootId || nodeList[0]?.id);

  const key = JSON.stringify([
    room.id,
    devices.map((d) => [d.name, d.cellIds]),
    edges.map((e) => [e.from, e.to, e.isHandoff, e.isRunning]),
    nodeList.map((c) => [c.id, c.status, c.tone, c.busy, c.waiting, c.asked]),
  ]);

  return {
    devices,
    cells,
    edges,
    matesOf,
    layout,
    contentBounds: layout.contentBounds,
    chain: auto ? handoffChain(room) : [],
    key,
  };
}

function hiveCellSheetHtml(model, cell, avatar) {
  if (!cell) return "";
  const dev = model.devices[cell.device];
  const mates = [...model.matesOf(cell.id)].map((id) => model.cells.get(id)).filter(Boolean);
  const progressBlock =
    cell.totalSteps > 1 && cell.stepOrder != null
      ? `<div class="hive-sheet-task">
          <div class="hive-sheet-task-head">
            <strong>${esc(cell.title)}</strong>
            <span>${cell.stepOrder + 1} / ${cell.totalSteps}</span>
          </div>
          <div class="hive-sheet-steps" aria-hidden="true">${Array.from(
            { length: Math.min(8, cell.totalSteps) },
            (_, i) => {
              const idx = cell.totalSteps <= 8 ? i : Math.round((i / 7) * (cell.totalSteps - 1));
              const cls =
                idx < cell.stepOrder ? "is-done" : idx === cell.stepOrder ? (cell.busy ? "is-active" : "is-done") : "";
              return `<i class="${cls}"></i>`;
            }
          ).join("")}</div>
        </div>`
      : "";
  const dotCls = cell.failed
    ? " is-failed"
    : cell.waiting || cell.isHandoff
      ? " is-gold"
      : cell.busy
        ? " is-running"
        : "";
  return `<div class="hive-sheet-head">
      ${badgeAvatar(avatar, cell.agentType, cell.title, cell)}
      <div class="hive-sheet-id">
        <div class="hive-sheet-name-row">
          <strong>${esc(cell.title)}</strong>
          <span class="hive-sheet-badge">${esc(cell.badge)}</span>
        </div>
        <div class="hive-sheet-meta">${esc([dev?.name, cell.statusLabel, cell.subtitle].filter(Boolean).join(" · "))}</div>
      </div>
      <button type="button" class="btn btn-sm hive-sheet-cta" data-sheet-open="1">${esc(cell.actionLabel || "查看详情")}</button>
      <button type="button" class="hive-sheet-close" data-sheet-close="1" aria-label="关闭详情">×</button>
    </div>
    ${progressBlock}
    ${
      cell.preview
        ? `<div class="hive-sheet-preview"><i class="hive-sheet-dot${dotCls}"></i><span>${esc(cell.preview)}</span></div>`
        : ""
    }
    ${
      mates.length
        ? `<div class="hive-sheet-mates"><small>关联节点</small>${mates
            .slice(0, 5)
            .map(
              (m) =>
                `<button type="button" class="hive-sheet-mate-chip" data-pick-cell="${esc(m.id)}">${esc(clampText(m.title, 14))}</button>`
            )
            .join("")}</div>`
        : ""
    }`;
}

function hiveDeviceSheetHtml(model, devIdx, avatar) {
  const dev = model.devices[devIdx];
  if (!dev) return "";
  const list = dev.cellIds.map((id) => model.cells.get(id)).filter(Boolean);
  const busyCount = list.filter((c) => c.busy).length;
  return `<div class="hive-sheet-head">
      <span class="hive-sheet-dev-ico">${hiveClusterIcon(dev.kind)}</span>
      <div class="hive-sheet-id">
        <div class="hive-sheet-name-row"><strong>${esc(dev.name)}</strong></div>
        <div class="hive-sheet-meta">${esc(`${list.length} 个节点${busyCount ? ` · ${busyCount} 执行中` : ""}`)}</div>
      </div>
      <button type="button" class="hive-sheet-close" data-sheet-close="1" aria-label="关闭详情">×</button>
    </div>
    <div class="hive-sheet-list">${list
      .map(
        (c) => `<button type="button" class="hive-sheet-row" data-pick-cell="${esc(c.id)}">
          ${badgeAvatar(avatar, c.agentType, c.title)}
          <span class="hive-sheet-row-title">${esc(c.title)}</span>
          ${stateTag(c.status)}
        </button>`
      )
      .join("")}</div>`;
}

function renderHiveMap(room, avatar, ui) {
  const model = buildHiveMapModel(room);
  const { layout, devices, cells, chain, contentBounds } = model;
  const { width, height, positions, lattice, edgePaths } = layout;

  const pickedId = ui.pickedCell && cells.has(ui.pickedCell) ? ui.pickedCell : null;
  if (ui.pickedCell && !pickedId) ui.pickedCell = null;
  const pickedDevice = ui.pickedDevice != null && devices[ui.pickedDevice] ? ui.pickedDevice : null;
  if (ui.pickedDevice != null && pickedDevice == null) ui.pickedDevice = null;

  const mates = pickedId ? model.matesOf(pickedId) : new Set();
  const hasPick = Boolean(pickedId);

  // Clean static drafting-paper background hex grid lattice.
  const latticeSvg = lattice
    .map((pt) => `<path class="hive-lattice-hex" d="${roundedHexPath(pt.x, pt.y, HEX_RADIUS + 2, 0.12)}" />`)
    .join("");

  // Connector edges with directional markers & highlight on selection.
  const edgesSvg = edgePaths
    .map((e) => {
      const isSelectedEdge = hasPick && (e.from === pickedId || e.to === pickedId);
      if (isSelectedEdge) {
        const cls = `hive-route-flow${e.isHandoff ? " is-handoff" : ""}`;
        const marker = e.isHandoff ? "url(#hive-arrow-gold)" : "url(#hive-arrow-active)";
        return `<path class="${cls}" d="${e.d}" marker-end="${marker}" />`;
      }
      const cls = [
        "hive-edge",
        e.isHandoff ? "is-handoff" : "",
        e.isRunning ? "is-running" : "",
        hasPick ? "is-dimmed" : "",
      ]
        .filter(Boolean)
        .join(" ");
      const marker = e.isHandoff
        ? "url(#hive-arrow-gold)"
        : e.isRunning
          ? "url(#hive-arrow-active)"
          : "url(#hive-arrow)";
      return `<path class="${cls}" d="${e.d}" marker-end="${marker}" />`;
    })
    .join("");

  // Hexagon cell surfaces & crisp status corner badges.
  const cellsSvg = [...cells.values()]
    .map((c) => {
      const pos = positions.get(c.id);
      if (!pos) return "";
      const isPicked = pickedId === c.id;
      const isMate = mates.has(c.id);
      const dimmed = hasPick && !isPicked && !isMate;
      const hex = roundedHexPath(pos.x, pos.y, HEX_RADIUS, 0.16);
      const haloHex = roundedHexPath(pos.x, pos.y, HEX_RADIUS + 4.5, 0.16);
      const stateCls =
        c.tone === "running"
          ? "is-busy"
          : c.tone === "done"
            ? "is-done"
            : c.tone === "failed"
              ? "is-failed"
              : c.tone === "paused"
                ? "is-paused"
                : "is-waiting";
      const cls = [
        "hive-cell-group",
        c.cls,
        stateCls,
        isPicked ? "is-picked" : "",
        isMate ? "is-mate" : "",
        dimmed ? "is-dimmed" : "",
      ]
        .filter(Boolean)
        .join(" ");

      const badgeVertex = hexVertex(pos.x, pos.y, HEX_RADIUS - 3, 1);
      const badgeGlyph = c.failed ? "!" : c.waiting ? "‖" : c.asked ? "?" : "";
      const badgeCls = c.failed
        ? "is-failed"
        : c.busy
          ? "is-running"
          : c.waiting || c.asked
            ? "is-waiting"
            : "is-done";
      const badgeSvg = c.isRoot && !c.busy
        ? ""
        : `<g class="hive-cell-badge">
            <circle class="hive-status-dot ${badgeCls}" cx="${badgeVertex.x.toFixed(1)}" cy="${badgeVertex.y.toFixed(1)}" r="${badgeGlyph ? "6.2" : "4.2"}" />
            ${badgeGlyph ? `<text class="hive-status-glyph" x="${badgeVertex.x.toFixed(1)}" y="${(badgeVertex.y + 0.3).toFixed(1)}">${badgeGlyph}</text>` : ""}
          </g>`;

      return `<g class="${cls}" data-cell-svg="${esc(c.id)}">
        ${c.busy ? `<path class="hive-cell-pulse" d="${hex}" />` : ""}
        ${isPicked ? `<path class="hive-cell-halo" d="${haloHex}" />` : ""}
        <path class="hive-cell-body" d="${hex}" />
        <path class="hive-cell-tint" d="${hex}" />
        ${badgeSvg}
      </g>`;
    })
    .join("");

  // Accessible HTML node overlay centered over every hexagon: avatar + visible short label.
  const nodeButtons = [...cells.values()]
    .map((c) => {
      const pos = positions.get(c.id);
      if (!pos) return "";
      const isPicked = pickedId === c.id;
      const isMate = mates.has(c.id);
      const dimmed = hasPick && !isPicked && !isMate;
      const boxW = Math.round(HEX_RADIUS * 1.62);
      const boxH = Math.round(HEX_RADIUS * 1.66);
      const cls = [
        "hive-node",
        "hive-cell-mark",
        c.cls,
        isPicked ? "is-picked" : "",
        isMate ? "is-mate" : "",
        dimmed ? "is-dimmed" : "",
      ]
        .filter(Boolean)
        .join(" ");
      const dataAttrs = [
        `data-cell-id="${esc(c.id)}"`,
        `data-device-idx="${c.device}"`,
        `data-tone="${esc(c.tone)}"`,
        `data-agent-tone="${esc(agentTone(c.agentType))}"`,
        c.recordKey ? `data-open-record="${esc(c.recordKey)}" data-depth="${c.depth}"` : "",
        c.stepIdx != null ? `data-step-target="${c.stepIdx}"` : "",
        c.replyId ? `data-reply-target="${esc(c.replyId)}"` : "",
      ]
        .filter(Boolean)
        .join(" ");
      const tip = [c.title, c.badge, c.statusLabel, c.preview].filter(Boolean).join(" · ");
      const iconCls = c.isRoot ? "hive-node-icon is-root" : c.isHandoff ? "hive-node-icon is-handoff" : "hive-node-icon";
      const iconInner = c.isRoot
        ? hiveUserMarkSvg(16)
        : c.isHandoff
          ? hiveHandoffMarkSvg(16)
          : avatar
            ? avatar(c.agentType, c)
            : esc((c.badge || "A").slice(0, 1));
      const subText = c.isRoot ? "主节点" : c.isHandoff ? "移交" : c.badge ? clampUnits(c.badge, 8) : "";
      return `<button type="button" class="${cls}" ${dataAttrs} title="${esc(tip)}" aria-label="${esc(tip)}" aria-pressed="${isPicked ? "true" : "false"}" style="left:${(pos.x - boxW / 2).toFixed(1)}px;top:${(pos.y - boxH / 2).toFixed(1)}px;width:${boxW}px;height:${boxH}px">
        <span class="${iconCls}" data-agent-tone="${esc(agentTone(c.agentType))}">${iconInner}</span>
        <span class="hive-node-label">${esc(c.shortLabel || clampUnits(c.title, 9))}</span>
        ${subText ? `<span class="hive-node-sub">${esc(subText)}</span>` : ""}
      </button>`;
    })
    .join("");

  // Non-overlapping group summary pills rendered in a tidy strip above the canvas.
  const deviceTags = devices
    .map((dev, idx) => {
      if (!dev.cellIds.length) return "";
      const devCells = dev.cellIds.map((id) => cells.get(id)).filter(Boolean);
      const busy = devCells.filter((c) => c.busy).length;
      const waiting = devCells.some((c) => c.waiting);
      const isPickedDev = pickedDevice === idx;
      return `<button type="button" class="hive-device-tag${isPickedDev ? " is-picked" : ""}" data-pick-device="${idx}" aria-pressed="${isPickedDev ? "true" : "false"}">
        ${hiveClusterIcon(dev.kind)}
        <span class="hive-device-name">${esc(dev.name)}</span>
        <span class="hive-device-count">${devCells.length}</span>
        ${busy > 0 ? `<span class="hive-device-busy">${busy} 执行中</span>` : ""}
        ${waiting ? `<i class="hive-device-wait" aria-label="等待处理"></i>` : ""}
      </button>`;
    })
    .join("");

  const sheetBody = pickedId
    ? hiveCellSheetHtml(model, cells.get(pickedId), avatar)
    : pickedDevice != null
      ? hiveDeviceSheetHtml(model, pickedDevice, avatar)
      : "";
  const sheetOpen = Boolean(sheetBody);

  const chainBanner =
    chain.length > 1
      ? `<span class="swarm-graph-chain">${esc(chain.map((k) => agentName(room, k)).join(" → "))}</span>`
      : "";

  const busyTotal = [...cells.values()].filter((c) => c.busy).length;

  return `<div class="hive-map-wrap" data-map-key="${esc(model.key)}" data-mw="${width}" data-mh="${height}" data-bx="${contentBounds.x.toFixed(1)}" data-by="${contentBounds.y.toFixed(1)}" data-bw="${contentBounds.w.toFixed(1)}" data-bh="${contentBounds.h.toFixed(1)}" data-picked="${esc(pickedId || "")}" data-picked-device="${pickedDevice != null ? pickedDevice : ""}">
    <div class="hive-map-toolbar">
      <div class="hive-map-stats">
        <strong>${devices.length}</strong><span>分组</span>
        <span class="hive-map-sep">·</span>
        <strong>${cells.size}</strong><span>节点</span>
        ${busyTotal > 0 ? `<span class="hive-map-sep">·</span><strong class="is-running">${busyTotal}</strong><span>执行中</span>` : ""}
        ${chainBanner}
      </div>
      <div class="hive-map-controls" role="group" aria-label="拓扑图缩放控制">
        <button type="button" class="hive-map-btn" data-map-zoom="out" aria-label="缩小" title="缩小">−</button>
        <button type="button" class="hive-map-btn is-readout" data-map-zoom="reset" aria-label="重置为 100%" title="重置为 100%">100%</button>
        <button type="button" class="hive-map-btn" data-map-zoom="in" aria-label="放大" title="放大">+</button>
        <button type="button" class="hive-map-btn" data-map-zoom="fit" aria-label="适配窗口" title="适配窗口">适配</button>
      </div>
    </div>
    ${deviceTags ? `<div class="hive-map-tags" aria-label="节点分组">${deviceTags}</div>` : ""}
    <div class="hive-map-viewport" aria-label="可拖拽缩放的蜂巢拓扑图">
      <div class="hive-map-stage" style="width:${width}px;height:${height}px">
        <svg class="hive-map-svg" width="${width}" height="${height}" viewBox="0 0 ${width} ${height}" role="img" aria-label="Swarm 蜂巢协作拓扑图">
          <defs>
            <marker id="hive-arrow" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="5.5" markerHeight="5.5" orient="auto-start-reverse">
              <path d="M 1 1.5 L 8.5 5 L 1 8.5 z" fill="var(--hex-edge-stroke)" />
            </marker>
            <marker id="hive-arrow-active" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="5.5" markerHeight="5.5" orient="auto-start-reverse">
              <path d="M 1 1.5 L 8.5 5 L 1 8.5 z" fill="var(--blue)" />
            </marker>
            <marker id="hive-arrow-gold" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="5.5" markerHeight="5.5" orient="auto-start-reverse">
              <path d="M 1 1.5 L 8.5 5 L 1 8.5 z" fill="var(--gold)" />
            </marker>
          </defs>
          <g class="hive-layer-lattice">${latticeSvg}</g>
          <g class="hive-layer-edges">${edgesSvg}</g>
          <g class="hive-layer-cells">${cellsSvg}</g>
        </svg>
        <div class="hive-map-nodes">${nodeButtons}</div>
      </div>
      <aside class="hive-map-sheet${sheetOpen ? " is-open" : ""}" aria-label="节点详情"${sheetOpen ? "" : " hidden"}>${sheetBody}</aside>
    </div>
    <div class="hive-map-legend" aria-label="蜂巢状态图例">
      <span><i class="is-running"></i>执行中</span>
      <span><i class="is-done"></i>已完成</span>
      <span><i class="is-handoff"></i>等待 / 移交</span>
      <span><i class="is-failed"></i>失败 / 中断</span>
      <span><i class="is-route"></i>选中连线</span>
    </div>
    ${cells.size <= 1 ? '<p class="hive-caption" style="text-align:center;margin:2px 0 0">规划生成中，子节点将自动呈现…</p>' : ""}
  </div>`;
}

export function renderHive(pane, room, { avatar, markdown, onUpdate, tab, readRecord, stamp }) {
  const native = room.hive.mode === "native";
  const projected = native || room.hive.mode === "group";
  const auto = isAutonomousHive(room);

  let ui = roomUi.get(room.id);
  if (!ui) {
    ui = {
      tab: "overview",
      text: "",
      action: auto ? "steer" : "note",
      sending: false,
      acting: false,
      error: "",
      boardQuery: "",
      memberQuery: "",
      expanded: new Set(),
      dagView: null,
      pickedCell: null,
      pickedDevice: null,
      mapView: null,
    };
    roomUi.set(room.id, ui);
  }
  if (tab) ui.tab = tab;
  if (!tab && pane.querySelector(".hive-shell")?.dataset.room === room.id) {
    pane.__orchPaintSwarmFeed?.();
    return;
  }

  pane.innerHTML = `<div class="orch-shell hive-shell" data-room="${esc(room.id)}">
    <div class="hive-header">
      <div class="hive-tabs" role="tablist">
        <button class="tab-btn" type="button" role="tab" data-hive-tab="overview">概览</button>
        <button class="tab-btn" type="button" role="tab" data-hive-tab="board">消息板 <span class="hive-tab-badge" data-badge="board"></span></button>
        <button class="tab-btn" type="button" role="tab" data-hive-tab="members">成员 <span class="hive-tab-badge" data-badge="members"></span></button>
        <button class="tab-btn" type="button" role="tab" data-hive-tab="flow">拓扑图</button>
      </div>
      <div class="hive-meta"><strong class="hive-progress"></strong></div>
    </div>
    <div class="hive-lead-bar" ${projected ? "hidden" : ""}></div>
    <div class="hive-controls" ${projected ? "hidden" : ""}></div>
    <div class="hive-search-slot" hidden>
      <label class="swarm-search-box">
        ${glyphSearch(14)}
        <input type="search" class="swarm-search-input" aria-label="搜索协作内容" placeholder="搜索消息、成员或步骤…" />
      </label>
    </div>
    <section class="hive-feed"></section>
    <form class="hive-compose" ${projected ? "hidden" : ""}>
      <textarea class="harness-textarea" rows="2" aria-label="蜂巢消息" maxlength="2000" placeholder="输入插话引导主代理调整方向，或切换为仅记笔记…"></textarea>
      <div class="hive-toolbar"><select class="input" aria-label="发送模式">
        <option value="steer">插话引导（steer）</option>
        <option value="note">仅记笔记（note）</option>
      </select><span role="alert"></span><button class="btn btn-sm btn-primary" type="submit">发送引导</button></div>
    </form></div>`;

  const q = (sel) => pane.querySelector(sel);
  const feed = q(".hive-feed");
  const form = q(".hive-compose");
  const leadBar = q(".hive-lead-bar");
  const controlsBar = q(".hive-controls");
  const searchSlot = q(".hive-search-slot");
  const searchInput = q(".swarm-search-input");
  const input = form.querySelector("textarea");
  const actionSelect = form.querySelector("select");
  const send = form.querySelector("button");
  input.value = ui.text;
  actionSelect.value = ui.action;

  let current = room;
  let previous = "";
  let lastTab = "";
  let reading = "";
  let backTop = 0;

  function syncSearchBar() {
    const showSearch = !reading && (ui.tab === "board" || ui.tab === "members");
    searchSlot.hidden = !showSearch;
    if (!showSearch) return;
    const isMembers = ui.tab === "members";
    const desiredPh = isMembers ? "搜索成员…" : "搜索消息、成员或步骤…";
    const desiredVal = isMembers ? ui.memberQuery : ui.boardQuery;
    if (searchInput.placeholder !== desiredPh) searchInput.placeholder = desiredPh;
    if (searchInput.value !== desiredVal && document.activeElement !== searchInput) {
      searchInput.value = desiredVal;
    }
  }

  function back() {
    const k = reading;
    reading = "";
    previous = "";
    paint();
    feed.scrollTop = backTop;
    [...feed.querySelectorAll("[data-open-record]")].find((el) => el.getAttribute("data-open-record") === k)?.focus({ preventScroll: true });
  }

  function paintControls() {
    if (projected || !form.isConnected) return;
    if (input.value !== ui.text) input.value = ui.text;
    if (actionSelect.value !== ui.action) actionSelect.value = ui.action;
    const isSteer = ui.action === "steer";
    actionSelect.disabled = ui.sending || ui.acting;
    send.disabled = ui.sending || ui.acting;
    send.textContent = isSteer ? "发送引导" : "记录笔记";
    input.placeholder = isSteer
      ? "插话引导主代理调整计划或补充约束（Ctrl+Enter 发送）…"
      : "仅记录到看板，不打断当前执行（Ctrl+Enter 发送）…";
    form.querySelector("[role=alert]").textContent = ui.error;

    const st = hiveStatus(current);
    const active = current.hive?.active_agent || current.hive?.lead_agent || current.members?.[0]?.agent_type;
    const chain = handoffChain(current);
    const maxTurns = current.hive?.max_turns;
    const turn = current.hive?.turn ?? 0;

    if (auto || active || maxTurns != null) {
      leadBar.hidden = false;
      leadBar.innerHTML = `
        ${active ? `<span class="hive-lead-badge">${badgeAvatar(avatar, active, agentName(current, active))}<span>${esc(agentName(current, active))}</span></span>` : ""}
        ${chain.length > 1 ? `<span class="hive-lead-chain" title="控制权移交链路">${esc(chain.map((k) => agentName(current, k)).join(" → "))}</span>` : ""}
        ${stateTag(st)}
        ${maxTurns != null ? `<span class="hive-turn-pill">${esc(String(turn))} / ${esc(String(maxTurns))} 轮</span>` : ""}
      `;
    } else {
      leadBar.hidden = true;
    }

    const dis = ui.acting ? "disabled" : "";
    if (st === "planning" || st === "running") {
      controlsBar.hidden = false;
      controlsBar.innerHTML = `<span class="hive-controls-label">${esc(STATUS[st])} · 可随时干预</span>
        <button type="button" class="btn btn-sm" data-hive-action="pause" ${dis}>暂停</button>
        <button type="button" class="btn btn-sm" data-hive-action="cancel" ${dis}>中止</button>`;
    } else if (st === "paused") {
      controlsBar.hidden = false;
      controlsBar.innerHTML = `<span class="hive-controls-label">已暂停 · 可继续或插话引导</span>
        <button type="button" class="btn btn-sm" data-hive-action="resume" ${dis}>继续</button>
        <button type="button" class="btn btn-sm" data-hive-action="cancel" ${dis}>中止</button>`;
    } else if (auto) {
      controlsBar.hidden = false;
      controlsBar.innerHTML = `<span class="hive-controls-label">${esc(STATUS[st] || st)}</span>`;
    } else {
      controlsBar.hidden = true;
    }
  }

  function paint() {
    if (!feed.isConnected) return;
    current = onUpdate() || current;
    const steps = current.hive.steps || [];
    const st = hiveStatus(current);
    const metrics = countMetrics(current);
    const signature = JSON.stringify([
      ui.tab,
      ui.boardQuery,
      ui.memberQuery,
      ui.pickedCell,
      ui.pickedDevice,
      [...ui.expanded],
      st,
      current.hive.active_agent,
      current.hive.lead_agent,
      current.hive.handoff_chain,
      current.hive.turn,
      current.hive.max_turns,
      (current.messages || []).length,
      current.messages?.at(-1)?.id,
      steps.map((s) => [s.id, s.kind, s.status, s.agent, s.from_agent, s.to_agent, s.target_agent, s.role, s.task, s.title, s.error, s.reply_id, s.result, s.summary, s.reason]),
      (current.members || []).map((m) => [m.key, m.display_name, m.role, m.status, m.model, m.parent, m.depth, m.record?.updated_at, m.record?.last_message]),
    ]);
    paintControls();
    syncSearchBar();
    if (signature === previous) return;
    previous = signature;

    q('[data-badge="board"]').textContent = metrics.boardCount || "";
    q('[data-badge="members"]').textContent = metrics.memberCount || "";
    q(".hive-progress").textContent = projected || auto ? "" : hiveProgress(current);
    pane.querySelectorAll("[data-hive-tab]").forEach((b) => {
      const active = b.dataset.hiveTab === ui.tab;
      b.classList.toggle("is-active", active);
      b.setAttribute("aria-selected", active ? "true" : "false");
    });

    if (reading && current.members.some((m) => m.key === reading)) return;
    reading = "";
    syncSearchBar();

    const nearEnd = feed.scrollHeight - feed.clientHeight - feed.scrollTop < 60;
    const top = feed.scrollTop;
    const openDetails = new Set(
      [...feed.querySelectorAll("details[open]")].map((d) => d.closest("[data-step-idx]")?.dataset.stepIdx).filter(Boolean)
    );

    feed.innerHTML =
      ui.tab === "overview"
        ? overviewHtml(current, avatar, stamp)
        : ui.tab === "board"
          ? native
            ? nativeBoardHtml(current, avatar, stamp, ui.boardQuery)
            : auto
              ? autonomousBoardHtml(current, avatar, markdown, ui.boardQuery, ui.expanded)
              : legacyBoardHtml(current, avatar, markdown, ui.boardQuery, ui.expanded)
          : ui.tab === "members"
            ? membersHtml(current, avatar, stamp, ui.memberQuery)
            : renderHiveMap(current, avatar, ui);

    if (ui.tab === "flow") mountHiveMapInteractions();

    if (openDetails.size) {
      feed.querySelectorAll("[data-step-idx]").forEach((card) => {
        if (openDetails.has(card.dataset.stepIdx)) {
          const det = card.querySelector("details");
          if (det) det.open = true;
        }
      });
    }
    feed.scrollTop =
      !native && ui.tab === "board" && !ui.boardQuery && (nearEnd || lastTab !== ui.tab)
        ? feed.scrollHeight
        : lastTab === ui.tab
          ? top
          : 0;
    lastTab = ui.tab;
  }

  async function runAction(action, content = "") {
    if (projected || ui.acting) return;
    ui.acting = true;
    ui.error = "";
    paintControls();
    try {
      const next = await api.hiveMessage(room.id, content, action);
      if (next?.hive) onUpdate(next);
      else {
        previous = "";
        paint();
      }
    } catch (e) {
      ui.error = String(e?.message || e);
    } finally {
      ui.acting = false;
      if (form.isConnected) {
        previous = "";
        paint();
      } else if (pane.querySelector(".hive-shell")?.dataset.room === room.id) {
        pane.__orchPaintSwarmFeed?.();
      }
    }
  }

  let suppressMapClick = false;

  function openMapCellAction(cellId) {
    if (!cellId) return;
    if (cellId === "__root__") {
      ui.tab = "overview";
      previous = "";
      paint();
      return;
    }
    if (native) {
      const member = current.members.find((m) => m.key === cellId);
      if (!member) return;
      reading = cellId;
      backTop = feed.scrollTop;
      syncSearchBar();
      readRecord(feed, member);
      feed.querySelector("[data-back]")?.focus({ preventScroll: true });
      return;
    }
    if (current.hive?.mode === "group") {
      ui.tab = "members";
      previous = "";
      paint();
      return;
    }
    const cellBtn = feed.querySelector(`.hive-cell-mark[data-cell-id="${cellId.replace(/"/g, '\\"')}"]`);
    const replyId = cellBtn?.getAttribute("data-reply-target");
    if (replyId && !auto) {
      ui.tab = "board";
      ui.boardQuery = "";
      searchInput.value = "";
      paint();
      feed.querySelector(`[data-id="${replyId}"]`)?.scrollIntoView({ block: "center" });
      return;
    }
    const stepTarget = cellBtn?.getAttribute("data-step-target");
    if (stepTarget != null) {
      ui.tab = "board";
      ui.boardQuery = "";
      searchInput.value = "";
      paint();
      feed.querySelector(`[data-step-idx="${stepTarget}"]`)?.scrollIntoView({ block: "center" });
    }
  }

  function mountHiveMapInteractions() {
    const wrap = feed.querySelector(".hive-map-wrap");
    if (!wrap) return;
    const viewport = wrap.querySelector(".hive-map-viewport");
    const stage = wrap.querySelector(".hive-map-stage");
    const readout = wrap.querySelector('[data-map-zoom="reset"]');
    if (!viewport || !stage) return;

    const mw = Math.max(240, Number(wrap.dataset.mw) || 520);
    const mh = Math.max(180, Number(wrap.dataset.mh) || 340);
    const bx = Number(wrap.dataset.bx) || 0;
    const by = Number(wrap.dataset.by) || 0;
    const bw = Math.max(160, Number(wrap.dataset.bw) || mw);
    const bh = Math.max(120, Number(wrap.dataset.bh) || mh);

    const viewSize = () => ({
      vw: viewport.clientWidth || 440,
      vh: viewport.clientHeight || 340,
    });

    const clampScale = (s) => Math.max(0.45, Math.min(2.2, s));

    const computeFit = () => {
      const { vw, vh } = viewSize();
      const s = clampScale(Math.min((vw - 12) / bw, (vh - 12) / bh, 1.32));
      return {
        roomId: current.id,
        scale: s,
        tx: (vw - bw * s) / 2 - bx * s,
        ty: (vh - bh * s) / 2 - by * s,
      };
    };

    const computeReset = () => {
      const { vw, vh } = viewSize();
      const s = 1;
      return {
        roomId: current.id,
        scale: s,
        tx: (vw - bw * s) / 2 - bx * s,
        ty: (vh - bh * s) / 2 - by * s,
      };
    };

    const applyView = () => {
      const v = ui.mapView;
      stage.style.transform = `translate(${v.tx.toFixed(1)}px, ${v.ty.toFixed(1)}px) scale(${v.scale.toFixed(3)})`;
      if (readout) readout.textContent = `${Math.round(v.scale * 100)}%`;
    };

    const zoomAround = (factor, clientX, clientY) => {
      const rect = viewport.getBoundingClientRect();
      const px = clientX != null ? clientX - rect.left : (rect.width || 440) / 2;
      const py = clientY != null ? clientY - rect.top : (rect.height || 340) / 2;
      const v = ui.mapView;
      const nextScale = clampScale(v.scale * factor);
      const ratio = nextScale / v.scale;
      v.tx = px - (px - v.tx) * ratio;
      v.ty = py - (py - v.ty) * ratio;
      v.scale = nextScale;
      applyView();
    };

    if (!ui.mapView || ui.mapView.roomId !== current.id) {
      ui.mapView = computeFit();
    }
    applyView();

    const tagsBar = wrap.querySelector(".hive-map-tags");
    if (tagsBar) {
      tagsBar.onclick = (e) => {
        const devBtn = e.target.closest("[data-pick-device]");
        if (!devBtn) return;
        const idx = Number(devBtn.getAttribute("data-pick-device"));
        ui.pickedDevice = ui.pickedDevice === idx ? null : idx;
        ui.pickedCell = null;
        previous = "";
        paint();
      };
    }

    wrap.querySelectorAll("[data-map-zoom]").forEach((btn) => {
      btn.onclick = (e) => {
        e.stopPropagation();
        const act = btn.dataset.mapZoom;
        if (act === "in") zoomAround(1.25);
        else if (act === "out") zoomAround(0.8);
        else if (act === "reset") {
          ui.mapView = computeReset();
          applyView();
        } else if (act === "fit") {
          ui.mapView = computeFit();
          applyView();
        }
      };
    });

    viewport.addEventListener(
      "wheel",
      (e) => {
        if (e.target.closest(".hive-map-sheet")) return;
        e.preventDefault();
        const factor = e.deltaY < 0 ? 1.14 : 0.88;
        zoomAround(factor, e.clientX, e.clientY);
      },
      { passive: false }
    );

    let drag = null;
    viewport.addEventListener("pointerdown", (e) => {
      if (e.button !== 0 || e.target.closest(".hive-map-sheet")) return;
      drag = { x: e.clientX, y: e.clientY, tx: ui.mapView.tx, ty: ui.mapView.ty, moved: false, id: e.pointerId };
    });
    viewport.addEventListener("pointermove", (e) => {
      if (!drag || e.pointerId !== drag.id) return;
      const dx = e.clientX - drag.x;
      const dy = e.clientY - drag.y;
      if (!drag.moved && Math.hypot(dx, dy) > 4) {
        drag.moved = true;
        viewport.classList.add("is-panning");
        try {
          viewport.setPointerCapture(e.pointerId);
        } catch {
          // Ignore synthetic events without active pointer capture.
        }
      }
      if (drag.moved) {
        ui.mapView.tx = drag.tx + dx;
        ui.mapView.ty = drag.ty + dy;
        applyView();
      }
    });
    const endDrag = (e) => {
      if (!drag || (e.pointerId != null && e.pointerId !== drag.id)) return;
      if (drag.moved) {
        suppressMapClick = true;
        setTimeout(() => {
          suppressMapClick = false;
        }, 0);
      }
      viewport.classList.remove("is-panning");
      try {
        viewport.releasePointerCapture(drag.id);
      } catch {
        // Ignore if not captured.
      }
      drag = null;
    };
    viewport.addEventListener("pointerup", endDrag);
    viewport.addEventListener("pointercancel", endDrag);

    viewport.onclick = (e) => {
      if (suppressMapClick) return;
      const target = e.target;

      // Sheet controls
      if (target.closest("[data-sheet-close]")) {
        ui.pickedCell = null;
        ui.pickedDevice = null;
        previous = "";
        paint();
        return;
      }
      if (target.closest("[data-sheet-open]")) {
        openMapCellAction(ui.pickedCell);
        return;
      }
      const pickFromSheet = target.closest("[data-pick-cell]");
      if (pickFromSheet) {
        ui.pickedCell = pickFromSheet.getAttribute("data-pick-cell");
        ui.pickedDevice = null;
        previous = "";
        paint();
        return;
      }
      if (target.closest(".hive-map-sheet")) return;

      // Hex node button: first click selects + opens detail card, second click opens record / step.
      const cellBtn = target.closest("[data-cell-id]");
      if (cellBtn) {
        const cellId = cellBtn.getAttribute("data-cell-id");
        if (ui.pickedCell === cellId) {
          openMapCellAction(cellId);
        } else {
          ui.pickedCell = cellId;
          ui.pickedDevice = null;
          previous = "";
          paint();
        }
        return;
      }

      // Device/group tag pill
      const devBtn = target.closest("[data-pick-device]");
      if (devBtn) {
        const idx = Number(devBtn.getAttribute("data-pick-device"));
        ui.pickedDevice = ui.pickedDevice === idx ? null : idx;
        ui.pickedCell = null;
        previous = "";
        paint();
        return;
      }

      // Empty map canvas tap clears selection.
      if (ui.pickedCell != null || ui.pickedDevice != null) {
        ui.pickedCell = null;
        ui.pickedDevice = null;
        previous = "";
        paint();
      }
    };
  }

  function handleFeedActivation(target) {
    if (suppressMapClick) return;
    if (target.closest(".hive-map-viewport")) return;
    if (reading && target.closest("[data-back]")) return back();

    const expandBtn = target.closest("[data-toggle-expand]");
    if (expandBtn) {
      const key = expandBtn.getAttribute("data-toggle-expand");
      if (ui.expanded.has(key)) ui.expanded.delete(key);
      else ui.expanded.add(key);
      previous = "";
      paint();
      return;
    }

    const switchTabEl = target.closest("[data-switch-tab]");
    if (switchTabEl) {
      ui.tab = switchTabEl.getAttribute("data-switch-tab");
      previous = "";
      paint();
      return;
    }

    const recordKey = target.closest("[data-open-record]")?.getAttribute("data-open-record");
    if (native && recordKey) {
      const member = current.members.find((m) => m.key === recordKey);
      if (!member) return;
      reading = recordKey;
      backTop = feed.scrollTop;
      syncSearchBar();
      readRecord(feed, member);
      feed.querySelector("[data-back]")?.focus({ preventScroll: true });
      return;
    }

    const jumpIdx = target.closest("[data-jump-step]")?.getAttribute("data-jump-step");
    if (jumpIdx != null) {
      ui.tab = "board";
      ui.boardQuery = "";
      searchInput.value = "";
      paint();
      feed.querySelector(`[data-step-idx="${jumpIdx}"]`)?.scrollIntoView({ block: "center" });
      return;
    }

    const id = target.closest("[data-reply]")?.getAttribute("data-reply");
    if (!id) return;
    ui.tab = "board";
    ui.boardQuery = "";
    searchInput.value = "";
    paint();
    feed.querySelector(`[data-id="${id}"]`)?.scrollIntoView({ block: "center" });
  }

  pane.__orchPaintSwarmFeed = paint;
  pane.querySelectorAll("[data-hive-tab]").forEach((b) => {
    b.onclick = () => {
      ui.tab = b.dataset.hiveTab;
      if (reading) {
        reading = "";
      }
      previous = "";
      paint();
    };
  });
  searchInput.oninput = () => {
    if (ui.tab === "members") ui.memberQuery = searchInput.value;
    else ui.boardQuery = searchInput.value;
    paint();
  };
  controlsBar.onclick = (e) => {
    const actionBtn = e.target.closest("[data-hive-action]");
    if (!actionBtn || actionBtn.disabled) return;
    runAction(actionBtn.dataset.hiveAction, "");
  };
  feed.onclick = (e) => handleFeedActivation(e.target);
  feed.onkeydown = (e) => {
    if (e.key === "Escape" && (ui.pickedCell != null || ui.pickedDevice != null)) {
      e.preventDefault();
      e.stopPropagation();
      ui.pickedCell = null;
      ui.pickedDevice = null;
      previous = "";
      paint();
    }
  };
  input.oninput = () => {
    ui.text = input.value;
  };
  actionSelect.onchange = () => {
    ui.action = actionSelect.value;
    paintControls();
  };
  input.onkeydown = (e) => {
    if (e.key === "Enter" && (e.ctrlKey || e.metaKey) && !e.isComposing && !e.repeat) {
      e.preventDefault();
      form.requestSubmit();
    }
  };
  form.onsubmit = async (e) => {
    e.preventDefault();
    if (projected || ui.sending || !ui.text.trim() || send.disabled) return;
    const raw = ui.text;
    const action = ui.action || "steer";
    ui.sending = true;
    ui.error = "";
    paintControls();
    try {
      const next = await api.hiveMessage(room.id, raw.trim(), action);
      if (!next?.hive) throw new Error("未确认消息状态，请先刷新");
      if (ui.text === raw) ui.text = "";
      ui.tab = "board";
      onUpdate(next);
    } catch (err) {
      ui.error = String(err?.message || err);
    } finally {
      ui.sending = false;
      if (form.isConnected) {
        input.value = ui.text;
        actionSelect.value = ui.action;
        previous = "";
        paint();
      } else if (pane.querySelector(".hive-shell")?.dataset.room === room.id) {
        pane.__orchPaintSwarmFeed?.();
      }
    }
  };
  paint();
}

const embeddedTopoUi = new Map();

/**
 * Mount the reusable Swarm hexagonal honeycomb topology map into any container
 * (e.g. group chat right sidebar Overview tab).
 */
export function mountHiveTopology(host, room, { avatar, onOpenMembers } = {}) {
  if (!host || !room) return;
  const projectedRoom = room.hive
    ? room
    : { ...room, hive: { mode: "group", steps: [] } };
  const stateKey = room.id || "__embedded__";
  let ui = embeddedTopoUi.get(stateKey);
  if (!ui) {
    ui = { pickedCell: null, pickedDevice: null, mapView: null };
    embeddedTopoUi.set(stateKey, ui);
  }

  let suppressMapClick = false;

  function renderAndBind() {
    if (!host.isConnected) return;
    host.innerHTML = renderHiveMap(projectedRoom, avatar, ui);
    const wrap = host.querySelector(".hive-map-wrap");
    if (!wrap) return;
    const viewport = wrap.querySelector(".hive-map-viewport");
    const stage = wrap.querySelector(".hive-map-stage");
    const readout = wrap.querySelector('[data-map-zoom="reset"]');
    if (!viewport || !stage) return;

    const mw = Math.max(240, Number(wrap.dataset.mw) || 520);
    const mh = Math.max(180, Number(wrap.dataset.mh) || 340);
    const bx = Number(wrap.dataset.bx) || 0;
    const by = Number(wrap.dataset.by) || 0;
    const bw = Math.max(160, Number(wrap.dataset.bw) || mw);
    const bh = Math.max(120, Number(wrap.dataset.bh) || mh);

    const viewSize = () => ({
      vw: viewport.clientWidth || 320,
      vh: viewport.clientHeight || 280,
    });
    const clampScale = (s) => Math.max(0.45, Math.min(2.2, s));
    const computeFit = () => {
      const { vw, vh } = viewSize();
      const s = clampScale(Math.min((vw - 12) / bw, (vh - 12) / bh, 1.25));
      return {
        roomId: projectedRoom.id,
        scale: s,
        tx: (vw - bw * s) / 2 - bx * s,
        ty: (vh - bh * s) / 2 - by * s,
      };
    };
    const computeReset = () => {
      const { vw, vh } = viewSize();
      return {
        roomId: projectedRoom.id,
        scale: 1,
        tx: (vw - bw) / 2 - bx,
        ty: (vh - bh) / 2 - by,
      };
    };
    const applyView = () => {
      const v = ui.mapView;
      stage.style.transform = `translate(${v.tx.toFixed(1)}px, ${v.ty.toFixed(1)}px) scale(${v.scale.toFixed(3)})`;
      if (readout) readout.textContent = `${Math.round(v.scale * 100)}%`;
    };
    const zoomAround = (factor, clientX, clientY) => {
      const rect = viewport.getBoundingClientRect();
      const px = clientX != null ? clientX - rect.left : (rect.width || 320) / 2;
      const py = clientY != null ? clientY - rect.top : (rect.height || 280) / 2;
      const v = ui.mapView;
      const nextScale = clampScale(v.scale * factor);
      const ratio = nextScale / v.scale;
      v.tx = px - (px - v.tx) * ratio;
      v.ty = py - (py - v.ty) * ratio;
      v.scale = nextScale;
      applyView();
    };

    if (!ui.mapView || ui.mapView.roomId !== projectedRoom.id) {
      ui.mapView = computeFit();
    }
    applyView();

    const tagsBar = wrap.querySelector(".hive-map-tags");
    if (tagsBar) {
      tagsBar.onclick = (e) => {
        const devBtn = e.target.closest("[data-pick-device]");
        if (!devBtn) return;
        const idx = Number(devBtn.getAttribute("data-pick-device"));
        ui.pickedDevice = ui.pickedDevice === idx ? null : idx;
        ui.pickedCell = null;
        renderAndBind();
      };
    }

    wrap.querySelectorAll("[data-map-zoom]").forEach((btn) => {
      btn.onclick = (e) => {
        e.stopPropagation();
        const act = btn.dataset.mapZoom;
        if (act === "in") zoomAround(1.25);
        else if (act === "out") zoomAround(0.8);
        else if (act === "reset") {
          ui.mapView = computeReset();
          applyView();
        } else if (act === "fit") {
          ui.mapView = computeFit();
          applyView();
        }
      };
    });

    viewport.addEventListener(
      "wheel",
      (e) => {
        if (e.target.closest(".hive-map-sheet")) return;
        e.preventDefault();
        zoomAround(e.deltaY < 0 ? 1.14 : 0.88, e.clientX, e.clientY);
      },
      { passive: false }
    );

    let drag = null;
    viewport.addEventListener("pointerdown", (e) => {
      if (e.button !== 0 || e.target.closest(".hive-map-sheet")) return;
      drag = { x: e.clientX, y: e.clientY, tx: ui.mapView.tx, ty: ui.mapView.ty, moved: false, id: e.pointerId };
    });
    viewport.addEventListener("pointermove", (e) => {
      if (!drag || e.pointerId !== drag.id) return;
      const dx = e.clientX - drag.x;
      const dy = e.clientY - drag.y;
      if (!drag.moved && Math.hypot(dx, dy) > 4) {
        drag.moved = true;
        viewport.classList.add("is-panning");
        try {
          viewport.setPointerCapture(e.pointerId);
        } catch {}
      }
      if (drag.moved) {
        ui.mapView.tx = drag.tx + dx;
        ui.mapView.ty = drag.ty + dy;
        applyView();
      }
    });
    const endDrag = (e) => {
      if (!drag || (e.pointerId != null && e.pointerId !== drag.id)) return;
      if (drag.moved) {
        suppressMapClick = true;
        setTimeout(() => {
          suppressMapClick = false;
        }, 0);
      }
      viewport.classList.remove("is-panning");
      try {
        viewport.releasePointerCapture(drag.id);
      } catch {}
      drag = null;
    };
    viewport.addEventListener("pointerup", endDrag);
    viewport.addEventListener("pointercancel", endDrag);

    viewport.onclick = (e) => {
      if (suppressMapClick) return;
      const target = e.target;
      if (target.closest("[data-sheet-close]")) {
        ui.pickedCell = null;
        ui.pickedDevice = null;
        renderAndBind();
        return;
      }
      if (target.closest("[data-sheet-open]")) {
        onOpenMembers?.(ui.pickedCell);
        return;
      }
      const pickFromSheet = target.closest("[data-pick-cell]");
      if (pickFromSheet) {
        ui.pickedCell = pickFromSheet.getAttribute("data-pick-cell");
        ui.pickedDevice = null;
        renderAndBind();
        return;
      }
      if (target.closest(".hive-map-sheet")) return;
      const cellBtn = target.closest("[data-cell-id]");
      if (cellBtn) {
        const cellId = cellBtn.getAttribute("data-cell-id");
        if (ui.pickedCell === cellId) {
          onOpenMembers?.(cellId);
        } else {
          ui.pickedCell = cellId;
          ui.pickedDevice = null;
          renderAndBind();
        }
        return;
      }
      if (ui.pickedCell != null || ui.pickedDevice != null) {
        ui.pickedCell = null;
        ui.pickedDevice = null;
        renderAndBind();
      }
    };
  }

  renderAndBind();
}
