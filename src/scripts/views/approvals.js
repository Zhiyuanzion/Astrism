import { api } from "../api.js";
import { agentShortName } from "../../plugins/agents/shared.js";
import { looksLikeDiff, renderDiffElement, sanitizeVisibleText } from "./herdr-changes.js";

// Events never include actionable data. Always reconcile with the authoritative
// snapshot, also on a page reload or when the user returns to this window.
export function mountApprovals(root, onPending = () => {}) {
  const dialog = document.createElement("section");
  dialog.id = "herdr-approvals";
  dialog.hidden = true;
  dialog.setAttribute("aria-labelledby","approval-title");
  dialog.innerHTML = '<header><h2 id="approval-title" role="status"></h2></header>' +
    '<div class="approval-feedback" role="status" hidden></div><div class="approval-queue"></div>';
  root.querySelector("#herdr-composer-wrap").before(dialog);
  const queue = dialog.querySelector(".approval-queue");
  const feedback = dialog.querySelector(".approval-feedback");
  let activeSid;
  function updateTrigger(sid) {
    if (sid === activeSid) return;
    activeSid = sid;
    if (rows.length) draw();
  }
  const submitting = new Set();
  let rows = [];
  let sequence = 0;
  let unavailable = false;

  let unsubscribe;

  function note(message = "", error = false) {
    feedback.hidden = !message;
    feedback.classList.toggle("is-error", error);
    feedback.textContent = message;
  }

  // Render command strings, titles, paths, diffs and reasons as text. Make
  // invisible direction overrides visible rather than reversing a command.
  function text(parent, tag, value, className = "") {
    const el = document.createElement(tag);
    el.className = className;
    el.textContent = sanitizeVisibleText(value);
    parent.append(el);
    return el;
  }

  async function decide(row, allow, actions, session = false) {
    if (submitting.has(row.key) || dialog.hidden || !actions.isConnected) return;
    if (!rows.some(r => r.key === row.key && r.session_id === row.session_id)) return;
    submitting.add(row.key);
    for (const btn of actions.querySelectorAll("button")) btn.disabled = true;
    note("正在提交…");
    try {
      await api.resolveApproval(row.session_id, row.key, allow, session);
      note((allow ? "已发送允许决定" : "已发送拒绝决定") + " · " + row.title);
    } catch (error) {
      note(String(error?.message || error), true);
    } finally {
      submitting.delete(row.key);
      await refresh(true);
    }
  }

  function card(row, expanded) {
    const shell = document.createElement("details");
    shell.dataset.request = row.key;
    shell.open = expanded;
    const summary = document.createElement("summary");
    shell.append(summary);
    const agent = agentShortName(row.agent);
    text(summary, "strong", row.action);
    text(summary, "span", agent + " · " + (row.title || row.session_id));
    const meta = text(shell, "div", "", "approval-meta");
    text(meta, "span", "会话");
    text(meta, "code", row.session_id);
    text(meta, "span", "目录");
    text(meta, "code", row.cwd);
    if (row.reason) text(shell, "p", row.reason, "approval-reason");
    const detailText = String(row.detail ?? "");
    if (looksLikeDiff(detailText)) {
      const diffEl = renderDiffElement(detailText, { ariaLabel: "操作明细" });
      diffEl.classList.add("approval-diff");
      shell.append(diffEl);
    } else {
      const command = text(shell, "pre", detailText, "approval-code");
      command.tabIndex = 0;
      command.setAttribute("aria-label", "操作明细");
    }
    const scope = row.scope === "turn" ? "授权持续到本轮结束" : "仅对这一次请求有效";
    const actions = text(shell, "div", "", "approval-actions");
    const rules = row.scope === "rules" && row.can_session;
    text(actions, "span", rules ? "始终允许会应用上方规则，可能写入持久设置" : row.can_session ? "始终允许仅限当前代理会话" : row.can_allow ? scope : "代理未提供可用的授权选项，请查看操作明细");
    if (row.can_session) {
      const btn = text(actions, "button", rules ? "始终允许（按规则）" : "始终允许（本会话）", "btn");
      btn.type = "button";
      btn.dataset.decision = "session";
      btn.disabled = submitting.has(row.key);
      btn.onclick = () => decide(row, true, actions, true);
    }
    for (const allow of [false, true]) {
      if (allow && !row.can_allow) continue;
      const label = allow ? (row.scope === "turn" ? "允许本轮" : "仅本次允许") : "拒绝";
      const btn = text(actions, "button", label, "btn" + (allow ? " btn-primary" : ""));
      btn.type = "button";
      btn.dataset.decision = allow ? "allow" : "deny";
      btn.disabled = submitting.has(row.key);
      btn.addEventListener("click", () => decide(row, allow, actions));
    }
    return shell;
  }

  function draw() {
    dialog.hidden = !rows.length && !unavailable;
    dialog.querySelector("h2").textContent = unavailable ? "审批连接异常" : "等待审批 · " + rows.length;
    if (dialog.hidden) note();
    const previous = new Set(Array.from(queue.querySelectorAll("details"), el => el.dataset.request));
    const expanded = new Set(Array.from(queue.querySelectorAll("details[open]"), el => el.dataset.request));
    queue.replaceChildren();
    if (unavailable) {
      text(queue, "p", "审批通道暂不可用。请确认打开的是最新的桌面版。", "approval-empty");
      const reload = text(queue, "button", "重新连接", "btn btn-sm");
      reload.type = "button";
      reload.addEventListener("click", () => refresh(true));
      return;
    }
    if (!rows.length) {
      text(queue, "p", "暂无待处理的权限请求", "approval-empty");
      return;
    }
    const visible = rows.slice().sort((a, b) => Number(b.session_id === activeSid) - Number(a.session_id === activeSid));
    visible.forEach((row, index) => {
      // Never replace a resolved button with the next request's Allow button.
      queue.append(card(row, expanded.has(row.key) || (!previous.has(row.key) && index === 0)));
    });

  }

  async function refresh(force = false) {
    const seq = ++sequence;
    try {
      const fresh = await api.pendingApprovals();
      if (seq !== sequence || !root.isConnected) return;
      const changed = unavailable || rows.length !== fresh.length || fresh.some((r, i) => r.key !== rows[i]?.key);
      rows = fresh;
      unavailable = false;
      if (changed || force) {
        onPending(new Set(rows.map(r => r.session_id).filter(Boolean)));
        draw();
      }
    } catch {
      if (seq !== sequence) return;
      rows = [];
      unavailable = true;
      draw();
    }
  }

  const wake = () => {
    if (root.isConnected) refresh();
    else {
      unsubscribe?.();
      window.removeEventListener("focus", wake);
    }
  };
  window.addEventListener("focus", wake);
  api.listen("herdr-approvals", wake).then(off => { unsubscribe = off; }).catch(() => {}).finally(wake);
  return updateTrigger;
}
