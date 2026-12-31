import { updateTurnChanges } from "./project-files.js";
import { withTrailFiles, changeCards, extractTurnChanges, prepareChangeButtons } from "./herdr-changes.js";
import { store } from "../store.js";
import {
  timelineFragment, groupToolSteps, updateToolGroupSummary, groupCommand,
  updateCommandSummary, showTimelineBody, updateStreamingThinkingNode, hydrateIris, normalizeTodoRows, extractPlanSteps,
  partHtml, paintPlainStreamPart, deferToolOutput, retainIrisBoost,
} from "./herdr-messages.js";

export function createStreamRenderer({
  chatPaneEl, latestPlanFromEntry, paintPinnedPlan, activeStreams,
  projectForChanges, makeIrisHydrateOptions, nearBottom, renderConversation, paintStatus,
  state,
}) {
  // Live streaming turns: chat session id → pending entry being filled by
  // backend delta/progress events.
  function upsertStreamTool(entry, payload) {
    if (!Array.isArray(entry.tools)) entry.tools = [];
    const raw = payload.raw || {};
    const planSteps = !raw.isError && extractPlanSteps(raw.toolName, raw.args);
    if (planSteps) {
      const existingPlan = entry.parts.find((p) => p.kind === "plan");
      if (existingPlan) existingPlan.steps = planSteps;
      else entry.parts.push({ kind: "plan", steps: planSteps });
      return;
    }
    const id = String(raw.toolCallId || "");
    const status = raw.phase || raw.status;
    const phase = ["end", "completed", "success", "finished", "failed"].includes(status)
      ? "end" : status === "update" ? "update" : "start";
    const index = id ? entry.tools.findIndex((t) => t.toolCallId === id) : -1;
    let tool = index < 0 ? null : { ...entry.tools[index] };
    if (!tool) {
      tool = {
        toolCallId: id,
        toolName: String(raw.toolName || "tool"),
        args: raw.args ?? null,
        phase: "start",
        text: "",
      };
      entry.parts.push({kind:"tool", index:entry.tools.length});
      entry.tools.push(tool);
    } else {
      entry.tools[index] = tool;
    }
    tool.phase = phase;
    if (raw.args != null && (!tool.args || Object.keys(raw.args).length)) tool.args = raw.args;
    if (Array.isArray(raw.files) && raw.files.length) tool.files = raw.files;
    if (raw.toolName) tool.toolName = String(raw.toolName);
    if (phase !== "start") tool.text = String(payload.content ?? raw.text ?? tool.text);
    if (raw.durationMs != null) tool.durationMs = Number(raw.durationMs) || 0;
    if (phase === "end") tool.is_error = status === "failed" || Boolean(raw.isError || raw.is_error);
    if (typeof raw.diff === "string" && raw.diff) tool.diff = raw.diff;
  }

  function paintStream(stream, bubble, sid) {
    const { entry } = stream;
    if (stream.view?.bubble !== bubble) {
      stream.view = {
        bubble,
        parts: bubble.querySelector("[data-stream-parts]"),
        body: bubble.querySelector("[data-stream-body]"),
        speed: bubble.querySelector("[data-stream-speed]"),
        nodes: [],
      };
    }
    const view = stream.view;
    if (view.body.hidden !== !!entry.parts.length) view.body.hidden = !!entry.parts.length;
    const diskChanged = view.trailFiles !== entry.trailFiles;
    let changesUpdated = diskChanged;
    const completed = [];
    view.trailFiles = entry.trailFiles;
    const groups = new Set(), toolGroups = new Set();
    let toolsChanged = false;
    let planChanged = false;
    entry.parts.forEach((part, i) => {
      const value = part.kind === "tool"
        ? entry.tools[part.index]
        : part.kind === "ui_widget"
          ? part
          : part.kind === "plan"
            ? JSON.stringify(normalizeTodoRows(part.steps))
            : part.text ?? part.steps;
      const old = view.nodes[i];
      if (old?.kind === part.kind && old.value === value) return;
      if (part.kind === "tool" && old?.kind === "tool" && deferToolOutput(old.node, old.value, value)) {
        old.value = value;
        return;
      }
      if (part.kind === "tool" || old?.kind === "tool") toolsChanged = true;
      if (part.kind === "plan" || old?.kind === "plan") planChanged = true;
      if (part.kind === "text") {
        // Once a closed Boost block is followed by a newline, subsequent
        // plain deltas only need the Markdown renderer for the trailing text.
        if (old?.boostTail && part.text.startsWith(old.boostTail.prefix)) {
          const { prefix, body } = old.boostTail;
          if (paintPlainStreamPart(body, part.text.slice(prefix.length))) {
            old.value = value;
            return;
          }
        }
        const node = old?.plain ? old.node : document.createElement("div");
        if (paintPlainStreamPart(node, part.text)) {
          if (!old?.plain) {
            node.className = "md-body";
            if (old) {
              old.node.__irisHandle?.();
              old.node.replaceWith(node);
            }
            else view.parts.append(node);
          }
          view.nodes[i] = {kind: part.kind, value, node, plain: true};
          return;
        }
      }
      if (part.kind === "thinking" && old?.kind === "thinking" && updateStreamingThinkingNode(old.node, part.text)) {
        view.nodes[i] = {kind: part.kind, value, node: old.node};
        return;
      }
      const bodies = [];
      const html = partHtml(part, entry.tools, bodies, true, sid);
      const fragment = timelineFragment(html || "<div></div>", bodies);
      const node = fragment.firstElementChild;
      if (old) {
        const details = node.querySelector("details");
        const previous = old.node.querySelector("details");
        if (details && previous) {
          details.open = previous.open;
          if (details.open) {
            showTimelineBody(details);
            const prevLog = previous.querySelector(".tl-log-collapse");
            const nextLog = details.querySelector(".tl-log-collapse");
            if (prevLog && nextLog) nextLog.open = prevLog.open;
          }
        }
        const move = retainIrisBoost([old.node], node);
        old.node.before(node);
        move?.();
        old.node.__irisHandle?.();
        old.node.remove();
      } else view.parts.append(node);
      node.__irisHandle = hydrateIris(node, makeIrisHydrateOptions(sid));
      const command = part.kind === "tool" && node.querySelector(".tl-command");
      if (command) groupCommand(command, groups);
      const group = part.kind === "tool" && node.closest(".tl-tool-group");
      if (group) toolGroups.add(group);
      view.nodes[i] = {kind: part.kind, value, node};
      if (part.kind === "text" && part.text.endsWith("\n") &&
          node.lastElementChild?.matches(".iris-artifact") &&
          node.lastElementChild.querySelector(".iris-boost-shell")) {
        const body = document.createElement("div");
        node.append(body);
        view.nodes[i].boostTail = { prefix: part.text, body };
      }
      if (part.kind === "tool" && value.phase === "end") {
        changesUpdated = true;
        completed.push(value);
      }
    });
    if (toolsChanged) {
      groups.forEach(updateCommandSummary);
      groupToolSteps(view.parts, toolGroups);
      toolGroups.forEach(updateToolGroupSummary);
      paintStatus();
    }
    if (changesUpdated) {
      const changes = bubble.querySelector(".herdr-stream-changes");
      const cwd = projectForChanges(state.feed?.sid);
      const sess = store.herdr.agentSessions?.find((s) => s.id === state.feed?.sid);
      const tools = withTrailFiles(entry.tools, entry.trailFiles, cwd);
      changes.innerHTML = changeCards(tools, {
        agent: entry.agent || sess?.agent,
        model: entry.model || sess?.model,
      });
      prepareChangeButtons(changes, cwd);
      if (cwd) {
        const list = extractTurnChanges(tools, cwd, entry.content || "");
        const target = (diskChanged && entry.trailFiles?.at(-1)?.path)
          || extractTurnChanges(completed, cwd).at(-1)?.relPath;
        if (target) view.changesShown = true;
        updateTurnChanges(cwd, list, { autoFollow: target || false });
      }
    }
    if (planChanged || toolsChanged) {
      const livePlan = latestPlanFromEntry(entry);
      if (livePlan) paintPinnedPlan(livePlan, state.feed?.sid || store.herdr.selectedSessionId);
    }
    if (view.speed.textContent !== entry.speed) view.speed.textContent = entry.speed;
  }

  // Accumulate deltas immediately, but perform at most one DOM/layout pass per frame.
  let logFrame = null;
  function streamRender(sid) {
    if (sid !== store.herdr.selectedSessionId || state.activeSubView !== "chat" || document.hidden ||
        !store.windowVisible || store.activeView !== "herdr" || logFrame !== null) return;
    logFrame = requestAnimationFrame(() => {
      logFrame = null;
      if (state.activeSubView !== "chat" || store.activeView !== "herdr" || !store.windowVisible) return;
      const current = store.herdr.selectedSessionId;
      if (!current || state.feed?.sid !== current) {
        renderConversation();
        return;
      }
      const stream = activeStreams.get(current);
      if (!stream) {
        if (!current.startsWith("chat-")) renderConversation();
        return;
      }
      const bubble = state.feed.rows.findLast((row) => row.entry === stream.entry)?.el;
      if (!bubble) return;
      const follow = nearBottom();
      paintStream(stream, bubble, current);
      if (follow) chatPaneEl.scrollTop = chatPaneEl.scrollHeight;
    });
  }

  return { upsertStreamTool, streamRender };
}
