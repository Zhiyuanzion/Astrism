import { escapeHtml as esc, formatTime } from "../store.js";
import {
  LABELS, STATUS, isStepActive, isDone, statusTone, shortAgentLabel, memberDisplayMeta,
  cleanMessagePreview, memberLastMessage, clampText, shortHandle, shortClock, glyphCheck,
  glyphFolder, glyphChevron, statusIcon, agentPill, badgeAvatar, agentName,
  isAutonomousHive, hiveStatus, stateTag, stepText, stepTask, taskWorktreeHtml, handoffRoute,
  buildWorkThreads, resolveAllMembers, countMetrics,
  postKindBadgeHtml, postRefsChipsHtml, postSeqLabel,
} from "./galaxia-shared.js";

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

export function overviewHtml(room, avatar, stamp) {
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
    ? metrics.totalTasks && metrics.doneTasks === metrics.totalTasks
      ? "done"
      : members.some((m) => ["working", "running", "planning"].includes(m.status))
        ? "running"
        : "waiting"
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
      progressTone === "done"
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

export function nativeBoardHtml(room, avatar, stamp, query) {
  const q = String(query || "").trim().toLowerCase();
  // Chronological order (#1 oldest -> #N latest) like a real message board
  const rows = [...(room.members || [])].sort(
    (a, b) => (a.record?.started_at || a.record?.updated_at || 0) - (b.record?.started_at || b.record?.updated_at || 0),
  );
  const filtered = q
    ? rows.filter((m) => {
        const meta = memberDisplayMeta(m);
        return [m.key, meta.title, meta.badge, m.display_name, m.agent_type, m.role, m.model, m.parentName, memberLastMessage(m)].some((v) =>
          String(v || "").toLowerCase().includes(q)
        );
      })
    : rows;
  if (!filtered.length) return `<p class="hive-caption">${q ? "未找到匹配的消息" : "暂无协作消息"}</p>`;
  return `<div class="swarm-feed-list">${filtered
    .map((m, idx) => {
      const seq = idx + 1;
      const meta = memberDisplayMeta(m);
      const lastMsg = memberLastMessage(m);
      const taskText = !meta.isTaskTitle && m.role ? m.role : "";
      const bodyText = lastMsg || taskText;
      const clock = shortClock(m.record?.updated_at) || stamp(m.record?.updated_at);
      const fromHandle = m.parentName ? shortHandle(m.parentName) : "@主代理";
      const toHandle = meta.handle;
      const hasReply = Boolean(lastMsg);
      const sender = hasReply ? toHandle : fromHandle;
      const receiver = hasReply ? fromHandle : toHandle;
      return `<button type="button" class="swarm-msg-card is-clickable" data-open-record="${esc(m.key)}" data-depth="${m.depth || 0}">
        ${badgeAvatar(avatar, m.agent_type, meta.title)}
        <div class="swarm-msg-main">
          <div class="swarm-msg-head">
            <strong>${esc(sender)}</strong>
            <span class="swarm-msg-arrow">→</span>
            <span class="swarm-msg-to">${esc(receiver)}</span>
            <span class="swarm-msg-meta">#${seq}${clock ? ` · ${esc(clock)}` : ""}</span>
          </div>
          ${taskText && hasReply ? `<p class="swarm-msg-text is-muted" style="margin-bottom:4px;font-size:11.5px;">任务：${esc(taskText)}</p>` : ""}
          ${bodyText ? `<p class="swarm-msg-text is-clamped-3">${esc(bodyText)}</p>` : `<p class="swarm-msg-text is-muted">等待回复…</p>`}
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
        ${taskWorktreeHtml(step)}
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

export function autonomousBoardHtml(room, avatar, md, query, expandedSet) {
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
          const kindBadge = postKindBadgeHtml(m.kind);
          const refsHtml = postRefsChipsHtml(m.refs);
          const seqText = postSeqLabel(m, steps.length + idx + 1);
          const clock = shortClock(m.timestamp_ms) || formatTime(m.timestamp_ms);
          if (m.sender_type === "system") {
            return `<article class="hive-event" data-id="${esc(m.id)}" data-type="system" data-post-kind="${esc(m.kind || "message")}">
              <p>${kindBadge ? `${kindBadge} ` : ""}${esc(m.content)}${refsHtml ? ` ${refsHtml}` : ""}</p>
              <header><time>${esc(seqText)}${clock ? ` · ${esc(clock)}` : ""}</time></header>
            </article>`;
          }
          return `<article class="hive-event swarm-msg-card" data-id="${esc(m.id)}" data-type="${esc(m.sender_type)}" data-post-kind="${esc(m.kind || "message")}">
            ${badgeAvatar(avatar, m.sender_type === "agent" ? m.sender_name : "user", m.sender_name || "你")}
            <div class="swarm-msg-main">
              <div class="swarm-msg-head">
                <strong>${esc(shortHandle(m.sender_name || "你"))}</strong>
                ${to ? `<span class="swarm-msg-arrow">→</span><span class="swarm-msg-to">${esc(to)}</span>` : ""}
                ${kindBadge}
                ${actionTag ? `<span class="tag">${esc(actionTag)}</span>` : ""}
                ${refsHtml}
                <span class="swarm-msg-meta">${esc(seqText)}${clock ? ` · ${esc(clock)}` : ""}</span>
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

export function legacyBoardHtml(room, avatar, md, query, expandedSet) {
  const q = String(query || "").trim().toLowerCase();
  const raw = room.messages || [];
  const filtered = q
    ? raw.filter((m) => [m.sender_name, m.content, ...(m.mentions || [])].some((v) => String(v || "").toLowerCase().includes(q)))
    : raw;
  const messages = filtered
    .map((m, idx) => {
      const step = (room.hive.steps || []).find((s) => s.reply_id === m.id);
      const to = m.sender_type === "system" ? "" : (m.mentions || []).map((k) => shortHandle(agentName(room, k))).join("、");
      const kindBadge = postKindBadgeHtml(m.kind);
      const refsHtml = postRefsChipsHtml(m.refs);
      const seqText = postSeqLabel(m, idx + 1);
      const clock = shortClock(m.timestamp_ms) || formatTime(m.timestamp_ms);
      if (m.sender_type === "system") {
        return `<article class="hive-event" data-id="${esc(m.id)}" data-type="system" data-post-kind="${esc(m.kind || "message")}">
          <p>${kindBadge ? `${kindBadge} ` : ""}${esc(m.content)}${refsHtml ? ` ${refsHtml}` : ""}</p><header><time>${esc(seqText)}${clock ? ` · ${esc(clock)}` : ""}</time></header>
        </article>`;
      }
      return `<article class="hive-event swarm-msg-card" data-id="${esc(m.id)}" data-type="${esc(m.sender_type)}" data-post-kind="${esc(m.kind || "message")}">
        ${badgeAvatar(avatar, m.sender_type === "agent" ? m.sender_name : "user", m.sender_name || "你")}
        <div class="swarm-msg-main">
          <div class="swarm-msg-head">
            <strong>${esc(shortHandle(m.sender_name || "系统"))}</strong>
            ${to ? `<span class="swarm-msg-arrow">→</span><span class="swarm-msg-to">${esc(to)}</span>` : ""}
            ${kindBadge}
            ${step ? `<span class="tag">${esc(LABELS[step.kind] || step.kind)}</span>` : ""}
            ${refsHtml}
            <span class="swarm-msg-meta">${esc(seqText)}${clock ? ` · ${esc(clock)}` : ""}</span>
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

export function membersHtml(room, avatar, stamp, query) {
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
    parts.push(`<div class="swarm-members-section-title" style="font-size:11px;font-weight:700;color:var(--success);padding:4px 6px 2px;letter-spacing:.04em;">干活中 · ${activeRows.length}</div>
      <div class="swarm-member-list">${activeRows.map(renderRow).join("")}</div>`);
  }
  if (doneRows.length) {
    parts.push(`<details class="swarm-members-archive" open>
      <summary>${glyphChevron(12)}<span>静默 / 已结束 · ${doneRows.length}</span></summary>
      <div class="swarm-member-list">${doneRows.map(renderRow).join("")}</div>
    </details>`);
  }
  return parts.join("");
}
