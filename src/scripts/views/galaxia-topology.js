import { escapeHtml as esc } from "../store.js";
import {
  LABELS, STATUS, isWorking, isFailed, statusTone, agentTone, shortAgentLabel,
  memberDisplayMeta, cleanMessagePreview, memberLastMessage, clampUnits, clampText,
  badgeAvatar, agentName, isAutonomousHive, hiveStatus, handoffChain, stateTag, stepText,
  stepTask, handoffRoute, extractPrefix, countMetrics,
} from "./galaxia-shared.js";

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

export function renderHiveMap(room, avatar, ui) {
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
      ? `<span class="galaxia-graph-chain">${esc(chain.map((k) => agentName(room, k)).join(" → "))}</span>`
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
    <div class="hive-map-viewport" aria-label="可拖拽缩放的 Galaxia 拓扑图">
      <div class="hive-map-stage" style="width:${width}px;height:${height}px">
        <svg class="hive-map-svg" width="${width}" height="${height}" viewBox="0 0 ${width} ${height}" role="img" aria-label="Galaxia 协作拓扑图">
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
    <div class="hive-map-legend" aria-label="Galaxia 状态图例">
      <span><i class="is-running"></i>执行中</span>
      <span><i class="is-done"></i>已完成</span>
      <span><i class="is-handoff"></i>等待 / 移交</span>
      <span><i class="is-failed"></i>失败 / 中断</span>
      <span><i class="is-route"></i>选中连线</span>
    </div>
    ${cells.size <= 1 ? '<p class="hive-caption" style="text-align:center;margin:2px 0 0">规划生成中，子节点将自动呈现…</p>' : ""}
  </div>`;
}

const embeddedTopoUi = new Map();

/**
 * Mount the reusable Galaxia hexagonal honeycomb topology map into any container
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
