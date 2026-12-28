import { escapeHtml } from "./store.js";
import { agentThemeFor } from "../plugins/agents/shared.js";

function agentTheme(agentType) {
  return agentThemeFor(agentType);
}

function normDirName(projectDir) {
  const clean = String(projectDir || "").trim().replace(/[\\/]+$/, "");
  if (!clean) return "默认工作区";
  const parts = clean.split(/[\\/]/).filter(Boolean);
  return parts[parts.length - 1] || clean;
}

function shortTime(ts) {
  if (!ts) return "--:--";
  const d = new Date(Number(ts));
  return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
}

/**
 * Derive structured Galaxia Overview data (Goal, Workgroup Threads, Dispersion/Relay Edges, Timeline)
 * directly from the room roster and message board.
 */
export function buildGalaxiaOverviewData(room, chiefName = "Stella") {
  const members = Array.isArray(room?.members) ? room.members : [];
  const messages = Array.isArray(room?.messages) ? room.messages : [];
  const dirLabel = normDirName(room?.project_dir);

  const lastUserMsg = [...messages].reverse().find((m) => m.sender_type === "user");
  const goalTitle =
    String(room?.goal || "").trim() ||
    `${room?.title || "群聊"} · ${dirLabel}`;
  const goalLine = lastUserMsg
    ? `最新指令：${String(lastUserMsg.content || "").replace(/\s+/g, " ").slice(0, 72)}`
    : `各成员上下文独立，共同围绕「${room?.project_dir || "默认工作区"}」并行分工与 @ 接力。`;

  const msgCountByAgent = new Map();
  const lastReplyByAgent = new Map();
  const relayEdgeMap = new Map();
  let errorCount = 0;

  for (const m of messages) {
    if (m.sender_type === "system" && /失败|error|HTTP\s+500/i.test(String(m.content || ""))) {
      errorCount += 1;
    }
    const msgKey = m.member_id || m.agent_type;
    if (msgKey) {
      const key = String(msgKey);
      msgCountByAgent.set(key, (msgCountByAgent.get(key) || 0) + 1);
      lastReplyByAgent.set(key, m);
    }
    const sourceKey =
      m.sender_type === "chief"
        ? "__chief__"
        : m.sender_type === "user"
        ? "__user__"
        : msgKey || "";
    if (sourceKey && Array.isArray(m.mentions)) {
      for (const target of m.mentions) {
        if (!target || target === sourceKey) continue;
        const ek = `${sourceKey}=>${target}`;
        relayEdgeMap.set(ek, {
          from: sourceKey,
          to: target,
          count: (relayEdgeMap.get(ek)?.count || 0) + 1,
        });
      }
    }
  }

  const threads = members.map((mem) => {
    const memId = mem.id || mem.agent_type;
    const latest = lastReplyByAgent.get(memId) || lastReplyByAgent.get(mem.agent_type) || null;
    const count = msgCountByAgent.get(memId) ?? msgCountByAgent.get(mem.agent_type) ?? 0;
    const sysErr = [...messages]
      .reverse()
      .find(
        (m) =>
          m.sender_type === "system" &&
          String(m.content || "").includes(mem.display_name) &&
          /失败|error|HTTP/i.test(String(m.content || ""))
      );
    const state =
      mem.status === "working"
        ? "working"
        : sysErr && (!latest || sysErr.timestamp_ms > latest.timestamp_ms)
        ? "error"
        : latest
        ? "active"
        : "waiting";
    const summary =
      state === "working"
        ? "正在生成回复并更新看板..."
        : state === "error"
        ? String(sysErr?.content || "执行异常").slice(0, 70)
        : latest
        ? String(latest.content || "").replace(/\s+/g, " ").slice(0, 70)
        : "独立上下文待命中，可通过 @点名 或「发言」触发";

    return {
      id: memId,
      agent_type: mem.agent_type,
      display_name: mem.display_name,
      avatar: mem.avatar || "",
      role: mem.role || "群聊成员",
      model: mem.model || "默认模型",
      reasoning_effort: mem.reasoning_effort || "",
      connected: Boolean(mem.connection_id || mem.agent_session_id),
      state,
      count,
      summary,
      lastAt: latest?.timestamp_ms || null,
    };
  });

  const timeline = [];
  for (const m of messages.slice(-14).reverse()) {
    const content = String(m.content || "");
    const shotMatch = content.match(/Screenshot:\s*([^|\r\n]+)(?:\|\s*(.+))?/i);
    const isErr = m.sender_type === "system" && /失败|error|HTTP/i.test(content);
    timeline.push({
      id: m.id,
      time: shortTime(m.timestamp_ms),
      sender: m.sender_type === "user" ? "你" : m.sender_type === "chief" ? chiefName : m.sender_name,
      kind: isErr ? "error" : shotMatch ? "screenshot" : m.proactive ? "relay" : m.sender_type,
      title: shotMatch
        ? String(shotMatch[2] || "界面阶段快照").trim()
        : content.replace(/\s+/g, " ").slice(0, 68),
      screenshotPath: shotMatch ? String(shotMatch[1] || "").trim() : "",
      agentType: m.agent_type || "",
    });
  }

  return {
    goalTitle,
    goalLine,
    dirLabel,
    workingCount: members.filter((m) => m.status === "working").length,
    connectedCount: members.filter((m) => Boolean(m.connection_id)).length,
    totalMembers: members.length,
    totalMessages: messages.length,
    errorCount,
    threads,
    relayEdges: Array.from(relayEdgeMap.values()),
    timeline,
  };
}

/**
 * Renders the Galaxia Orbital Topology Graph (Interactive SVG, theme-aware).
 */
export function renderGalaxiaTopologySvg(
  room,
  { width = 320, height = 210, selectedAgent = "", chiefName = "Stella" } = {}
) {
  const members = Array.isArray(room?.members) ? room.members : [];
  if (!members.length) {
    return `<div class="empty-state" style="padding:18px;">暂无成员，拉入成员后将在此生成 Galaxia 协作星图。</div>`;
  }

  const data = buildGalaxiaOverviewData(room, chiefName);
  const cx = width / 2;
  const cy = height / 2 + 2;
  const rx = Math.max(82, width * 0.34);
  const ry = Math.max(54, height * 0.29);

  const memberCoords = new Map();
  const nodes = members.map((m, idx) => {
    const memId = m.id || m.agent_type;
    const angle = (idx / members.length) * Math.PI * 2 - Math.PI / 2;
    const x = cx + Math.cos(angle) * rx;
    const y = cy + Math.sin(angle) * ry;
    const theme = agentTheme(m.agent_type);
    const thread = data.threads.find((t) => (t.id || t.agent_type) === memId);
    const nodeR = width >= 460 ? 20 : 16;
    const item = { id: memId, member: m, thread, x, y, angle, theme, nodeR };
    memberCoords.set(memId, item);
    return item;
  });

  // Hub Stella center node
  const hubR = width >= 460 ? 25 : 20;
  const spokeEdges = nodes
    .map((n) => {
      const lit =
        !selectedAgent ||
        selectedAgent === n.id ||
        n.member.status === "working";
      const isErr = n.thread?.state === "error";
      const isWorking = n.member.status === "working";
      const stroke = isErr
        ? "var(--danger)"
        : isWorking
          ? "var(--blue)"
          : "var(--line-strong)";
      const mx = (cx + n.x) / 2 + (n.y - cy) * 0.14;
      const my = (cy + n.y) / 2 - (n.x - cx) * 0.14;
      return `
        <path
          class="galaxia-topo-spoke ${lit ? "is-lit" : ""}"
          d="M${cx.toFixed(1)},${cy.toFixed(1)} Q${mx.toFixed(1)},${my.toFixed(1)} ${n.x.toFixed(1)},${n.y.toFixed(1)}"
          fill="none"
          stroke="${stroke}"
          stroke-width="${isWorking ? 2.1 : 1.4}"
          ${isWorking ? 'stroke-dasharray="6 4"' : ""}
          style="--node-color:${n.theme.color};"
        />
      `;
    })
    .join("");

  const relayPaths = data.relayEdges
    .map((edge) => {
      const src =
        edge.from === "__chief__" || edge.from === "__user__"
          ? { x: cx, y: cy, nodeR: hubR }
          : memberCoords.get(edge.from);
      const dst = memberCoords.get(edge.to);
      if (!src || !dst) return "";
      const dx = dst.x - src.x;
      const dy = dst.y - src.y;
      const dist = Math.hypot(dx, dy) || 1;
      const srcPad = (src.nodeR || 16) + 2;
      const dstPad = (dst.nodeR || 16) + 5;
      const sx = src.x + (dx / dist) * srcPad;
      const sy = src.y + (dy / dist) * srcPad;
      const ex = dst.x - (dx / dist) * dstPad;
      const ey = dst.y - (dy / dist) * dstPad;
      const mx = (sx + ex) / 2 + (ey - sy) * 0.22;
      const my = (sy + ey) / 2 - (ex - sx) * 0.22;
      const lit =
        !selectedAgent ||
        selectedAgent === edge.from ||
        selectedAgent === edge.to;
      return `
        <path
          class="galaxia-topo-relay ${lit ? "is-lit" : ""}"
          d="M${sx.toFixed(1)},${sy.toFixed(1)} Q${mx.toFixed(1)},${my.toFixed(1)} ${ex.toFixed(1)},${ey.toFixed(1)}"
          marker-end="url(#galaxia-arrow)"
        />
      `;
    })
    .join("");

  const nodeMarkup = nodes
    .map((n) => {
      const isSel = selectedAgent === n.id;
      const isWorking = n.member.status === "working";
      const isErr = n.thread?.state === "error";
      const nodeR = n.nodeR;
      const isUpper = Math.sin(n.angle) < -0.35;
      const labelY = isUpper
        ? n.y - nodeR - (width >= 460 ? 17 : 7)
        : n.y + nodeR + 13;
      const subY = isUpper ? n.y - nodeR - 6 : n.y + nodeR + 24;
      const subLabel =
        n.member.model && n.member.model.length > 14
          ? `${n.member.model.slice(0, 12)}…`
          : n.member.model || "默认";
      return `
        <g
          class="galaxia-topo-node ${isSel ? "is-selected" : ""} ${isWorking ? "is-working" : ""} ${isErr ? "is-error" : ""}"
          data-galaxia-topo-agent="${escapeHtml(n.id)}"
        >
          ${
            isWorking || isSel
              ? `<circle cx="${n.x.toFixed(1)}" cy="${n.y.toFixed(1)}" r="${nodeR + 5}" class="galaxia-topo-halo" style="--node-color:${n.theme.color};" />`
              : ""
          }
          <circle
            cx="${n.x.toFixed(1)}"
            cy="${n.y.toFixed(1)}"
            r="${nodeR}"
            fill="var(--surface-paper)"
            stroke="${isErr ? "var(--danger)" : n.theme.color}"
            stroke-width="${isSel ? 2.4 : 1.7}"
          />
          <text
            x="${n.x.toFixed(1)}"
            y="${(n.y + 3.5).toFixed(1)}"
            text-anchor="middle"
            font-size="${width >= 460 ? "10.5" : "9.5"}"
            font-weight="700"
            fill="${isErr ? "var(--danger)" : n.theme.color}"
          >${escapeHtml(n.theme.badge)}</text>
          <text
            x="${n.x.toFixed(1)}"
            y="${labelY.toFixed(1)}"
            text-anchor="middle"
            class="galaxia-topo-label"
          >${escapeHtml(n.member.display_name)}</text>
          ${
            width >= 460
              ? `<text x="${n.x.toFixed(1)}" y="${subY.toFixed(1)}" text-anchor="middle" class="galaxia-topo-sub">${escapeHtml(subLabel)}</text>`
              : ""
          }
          <title>${escapeHtml(`${n.member.display_name} · ${n.member.model || "默认模型"}`)}</title>
        </g>
      `;
    })
    .join("");

  return `
    <svg class="galaxia-topo-svg" viewBox="0 0 ${width} ${height}" width="100%" height="${height}" role="img" aria-label="Galaxia 协作星图">
      <defs>
        <radialGradient id="galaxia-topo-bg" cx="50%" cy="50%" r="60%">
          <stop offset="0%" stop-color="var(--blue-soft)" />
          <stop offset="70%" stop-color="var(--gold-soft)" stop-opacity="0.35" />
          <stop offset="100%" stop-color="transparent" />
        </radialGradient>
        <marker id="galaxia-arrow" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="5" markerHeight="5" orient="auto-start-reverse">
          <path d="M 0 1 L 10 5 L 0 9 z" fill="var(--gold)" />
        </marker>
      </defs>
      <ellipse cx="${cx}" cy="${cy}" rx="${rx}" ry="${ry}" fill="none" stroke="var(--line-strong)" stroke-dasharray="3 5" opacity="0.55" />
      <ellipse cx="${cx}" cy="${cy}" rx="${width * 0.45}" ry="${height * 0.45}" fill="url(#galaxia-topo-bg)" />
      ${spokeEdges}
      ${relayPaths}
      <g class="galaxia-topo-hub" data-galaxia-topo-hub="1">
        <circle cx="${cx}" cy="${cy}" r="${hubR}" fill="var(--surface-paper)" stroke="var(--blue)" stroke-width="1.8" />
        <text x="${cx}" y="${cy - 1}" text-anchor="middle" font-size="9.5" font-weight="700" fill="var(--blue)">Stella</text>
        <text x="${cx}" y="${cy + 10}" text-anchor="middle" font-size="8" fill="var(--ink-muted)">${escapeHtml(data.dirLabel.slice(0, 10))}</text>
      </g>
      ${nodeMarkup}
    </svg>
  `;
}
