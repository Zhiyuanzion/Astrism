import { escapeHtml } from "./store.js";

const AGENT_THEME = {
  claude: { color: "#d97706", badge: "CC" },
  antigravity: { color: "#256ce0", badge: "AGY" },
  codex: { color: "#138a57", badge: "CDX" },
  pi: { color: "#64748b", badge: "Pi" },
  "custom:omp": { color: "#7c3aed", badge: "OMP" },
  dsh: { color: "#0284c7", badge: "DSH" },
};

function agentTheme(agentType) {
  const k = String(agentType || "").toLowerCase();
  if (k.includes("claude")) return AGENT_THEME.claude;
  if (k.includes("omp")) return AGENT_THEME["custom:omp"];
  if (k.includes("codex")) return AGENT_THEME.codex;
  if (k.includes("agy") || k.includes("antigravity")) return AGENT_THEME.antigravity;
  if (k === "pi") return AGENT_THEME.pi;
  if (k === "dsh" || k.includes("deepseek")) return AGENT_THEME.dsh;
  return { color: "#0ea5e9", badge: String(agentType || "AG").slice(0, 3).toUpperCase() };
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
 * Derive structured Swarm Overview data (Goal, Workgroup Threads, Relay Edges, Timeline)
 * directly from the room roster and message board.
 */
export function buildSwarmOverviewData(room, chiefName = "中枢") {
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
    if (m.agent_type) {
      const key = String(m.agent_type);
      msgCountByAgent.set(key, (msgCountByAgent.get(key) || 0) + 1);
      lastReplyByAgent.set(key, m);
    }
    const sourceKey =
      m.sender_type === "chief"
        ? "__chief__"
        : m.sender_type === "user"
        ? "__user__"
        : m.agent_type || "";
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
    const latest = lastReplyByAgent.get(mem.agent_type) || null;
    const count = msgCountByAgent.get(mem.agent_type) || 0;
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
      agent_type: mem.agent_type,
      display_name: mem.display_name,
      role: mem.role || "群聊成员",
      model: mem.model || "默认模型",
      reasoning_effort: mem.reasoning_effort || "",
      connected: Boolean(mem.connection_id),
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
 * Renders the Swarm Topology & Collaboration Graph (Interactive SVG).
 */
export function renderSwarmTopologySvg(
  room,
  { width = 320, height = 210, selectedAgent = "", chiefName = "中枢" } = {}
) {
  const members = Array.isArray(room?.members) ? room.members : [];
  if (!members.length) {
    return `<div class="empty-state" style="padding:18px;">暂无成员，拉入成员后将在此生成群聊协作拓扑图。</div>`;
  }

  const data = buildSwarmOverviewData(room, chiefName);
  const cx = width / 2;
  const cy = height / 2 + 2;
  const rx = Math.max(82, width * 0.33);
  const ry = Math.max(52, height * 0.28);

  const memberCoords = new Map();
  const nodes = members.map((m, idx) => {
    const angle = (idx / members.length) * Math.PI * 2 - Math.PI / 2;
    const x = cx + Math.cos(angle) * rx;
    const y = cy + Math.sin(angle) * ry;
    const theme = agentTheme(m.agent_type);
    const thread = data.threads.find((t) => t.agent_type === m.agent_type);
    const nodeR = width >= 460 ? 20 : 16;
    const item = { member: m, thread, x, y, angle, theme, nodeR };
    memberCoords.set(m.agent_type, item);
    return item;
  });

  // Hub workspace node
  const hubR = width >= 460 ? 24 : 19;
  const spokeEdges = nodes
    .map((n) => {
      const lit =
        !selectedAgent ||
        selectedAgent === n.member.agent_type ||
        n.member.status === "working";
      return `
        <line
          class="swarm-topo-spoke ${lit ? "is-lit" : ""}"
          x1="${cx.toFixed(1)}" y1="${cy.toFixed(1)}"
          x2="${n.x.toFixed(1)}" y2="${n.y.toFixed(1)}"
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
          class="swarm-topo-relay ${lit ? "is-lit" : ""}"
          d="M${sx.toFixed(1)},${sy.toFixed(1)} Q${mx.toFixed(1)},${my.toFixed(1)} ${ex.toFixed(1)},${ey.toFixed(1)}"
          marker-end="url(#swarm-arrow)"
        />
      `;
    })
    .join("");

  const nodeMarkup = nodes
    .map((n) => {
      const isSel = selectedAgent === n.member.agent_type;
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
          class="swarm-topo-node ${isSel ? "is-selected" : ""} ${isWorking ? "is-working" : ""} ${isErr ? "is-error" : ""}"
          data-swarm-topo-agent="${escapeHtml(n.member.agent_type)}"
        >
          ${
            isWorking || isSel
              ? `<circle cx="${n.x.toFixed(1)}" cy="${n.y.toFixed(1)}" r="${nodeR + 5}" class="swarm-topo-halo" style="--node-color:${n.theme.color};" />`
              : ""
          }
          <circle
            cx="${n.x.toFixed(1)}"
            cy="${n.y.toFixed(1)}"
            r="${nodeR}"
            fill="rgba(255,255,255,0.92)"
            stroke="${isErr ? "#dc2626" : n.theme.color}"
            stroke-width="${isSel ? 2.4 : 1.7}"
          />
          <text
            x="${n.x.toFixed(1)}"
            y="${(n.y + 3.5).toFixed(1)}"
            text-anchor="middle"
            font-size="${width >= 460 ? "10.5" : "9.5"}"
            font-weight="700"
            fill="${isErr ? "#dc2626" : n.theme.color}"
          >${escapeHtml(n.theme.badge)}</text>
          <text
            x="${n.x.toFixed(1)}"
            y="${labelY.toFixed(1)}"
            text-anchor="middle"
            class="swarm-topo-label"
          >${escapeHtml(n.member.display_name)}</text>
          ${
            width >= 460
              ? `<text x="${n.x.toFixed(1)}" y="${subY.toFixed(1)}" text-anchor="middle" class="swarm-topo-sub">${escapeHtml(subLabel)}</text>`
              : ""
          }
          <title>${escapeHtml(`${n.member.display_name} · ${n.member.model || "默认模型"}`)}</title>
        </g>
      `;
    })
    .join("");

  return `
    <svg class="swarm-topo-svg" viewBox="0 0 ${width} ${height}" width="100%" height="${height}" role="img" aria-label="群聊协作拓扑图">
      <defs>
        <radialGradient id="swarm-topo-bg" cx="50%" cy="50%" r="60%">
          <stop offset="0%" stop-color="rgba(37, 108, 224, 0.10)" />
          <stop offset="70%" stop-color="rgba(19, 138, 87, 0.05)" />
          <stop offset="100%" stop-color="rgba(255, 255, 255, 0)" />
        </radialGradient>
        <marker id="swarm-arrow" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="5" markerHeight="5" orient="auto-start-reverse">
          <path d="M 0 1 L 10 5 L 0 9 z" fill="#c99c47" />
        </marker>
      </defs>
      <ellipse cx="${cx}" cy="${cy}" rx="${width * 0.45}" ry="${height * 0.45}" fill="url(#swarm-topo-bg)" />
      ${spokeEdges}
      ${relayPaths}
      <g class="swarm-topo-hub" data-swarm-topo-hub="1">
        <circle cx="${cx}" cy="${cy}" r="${hubR}" fill="rgba(255,255,255,0.92)" stroke="#256ce0" stroke-width="1.8" />
        <text x="${cx}" y="${cy - 1}" text-anchor="middle" font-size="9.5" font-weight="700" fill="#256ce0">共用目录</text>
        <text x="${cx}" y="${cy + 10}" text-anchor="middle" font-size="8.5" fill="#475569">${escapeHtml(data.dirLabel.slice(0, 11))}</text>
      </g>
      ${nodeMarkup}
    </svg>
  `;
}
