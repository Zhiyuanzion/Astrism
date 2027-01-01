import { escapeHtml, formatShortTime } from "astrism/scripts/store.js";
import { basenameOf } from "astrism/scripts/path-utils.js";
import { agentThemeFor } from "astrism/plugins/agents/shared.js";

function agentTheme(agentType) {
  return agentThemeFor(agentType);
}

function normDirName(projectDir) {
  return basenameOf(projectDir, "默认工作区");
}

const shortTime = formatShortTime;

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
    connectedCount: members.filter((m) => Boolean(m.agent_session_id)).length,
    totalMembers: members.length,
    totalMessages: messages.length,
    errorCount,
    threads,
    relayEdges: Array.from(relayEdgeMap.values()),
    timeline,
  };
}
