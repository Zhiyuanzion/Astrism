import { api } from "../api.js";
import { escapeHtml } from "../store.js";
import { installLibrarySearch } from "./library-search.js";

const magnifier = '<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true"><circle cx="10" cy="10" r="7"/><path d="m16 16 6 6"/></svg>';
const closeIcon = '<svg width="14" height="14" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true"><path d="M4 4l12 12M4 16 16 4"/></svg>';

function duration(start) {
  const seconds = Math.max(0, Math.floor((Date.now() - start) / 1000));
  return Math.floor(seconds / 60) + ":" + String(seconds % 60).padStart(2, "0");
}

function button(id, title, icon) {
  return `<button type="button" id="${id}" class="herdr-mini" aria-label="${title}" title="${title}">${icon}</button>`;
}

function sidFromRow(el) {
  return el.dataset.sid || el.dataset.past || el.dataset.term;
}

function modal(container, id, title) {
  const dialog = document.createElement("dialog");
  dialog.id = id;
  dialog.className = "herdr-dialog";
  dialog.setAttribute("aria-label", title);
  dialog.innerHTML = `<header><strong>${title}</strong>${button(id + "-close", "关闭", closeIcon)}</header><section></section>`;
  dialog.querySelector("button").onclick = () => dialog.close();
  dialog.addEventListener("click", (ev) => {
    if (ev.target !== dialog) return;
    const r = dialog.getBoundingClientRect();
    if (ev.clientX < r.left || ev.clientX > r.right || ev.clientY < r.top || ev.clientY > r.bottom) dialog.close();
  });
  container.append(dialog);
  return dialog;
}

async function copy(button, value) {
  const label = button.textContent;
  button.disabled = true;
  try {
    await api.copyText(value);
    button.textContent = "已复制";
  } catch {
    button.textContent = "复制失败";
  }
  setTimeout(() => { button.disabled = false; button.textContent = label; }, 1500);
}

// Highlight by ranges without wrapping text, rerendering messages or losing
// open tool details / in-progress edits. Only search displayed message bodies.
function installBodyFind(container, pane) {
  const host = document.createElement("div");
  host.className = "herdr-body-find";
  host.hidden = true;
  host.innerHTML = `
    <input type="search" aria-label="查找当前对话" id="herdr-find-query" placeholder="查找已加载的正文" />
    <span role="status"></span>
    ${button("herdr-find-prev", "上一处 (Shift+Enter)", "↑")}
    ${button("herdr-find-next", "下一处 (Enter)", "↓")}
    ${button("herdr-find-close", "关闭查找", closeIcon)}`;
  pane.before(host);
  const query = host.querySelector("input");
  const summary = host.querySelector("span");
  const prev = host.querySelector("#herdr-find-prev");
  const next = host.querySelector("#herdr-find-next");
  const registry = globalThis.CSS?.highlights;
  let index = -1, ranges = [], timer, current;
  function clear() {
    registry?.delete("herdr-current");
    registry?.delete("herdr-results");
    current?.classList.remove("herdr-find-match");
    current = null;
  }
  function jump(i, scroll = true) {
    current?.classList.remove("herdr-find-match");
    index = ranges.length ? (i + ranges.length) % ranges.length : -1;
    summary.textContent = ranges.length ? `${index + 1} / ${ranges.length}` : query.value ? "无结果" : "";
    prev.disabled = next.disabled = !ranges.length;
    if (!ranges.length) return;
    const r = ranges[index];
    if (registry) registry.set("herdr-current", new Highlight(r));
    else {
      current = r.startContainer.parentElement;
      current?.classList.add("herdr-find-match");
    }
    if (scroll) {
      const rect = r.getBoundingClientRect();
      const visible = pane.getBoundingClientRect();
      pane.scrollTop += rect.top - visible.top - visible.height / 2 + rect.height / 2;
    }
  }
  function scan(fresh) {
    clear();
    ranges = [];
    if (host.hidden) return;
    const value = query.value.toLowerCase();
    if (value) {
      for (const body of pane.querySelectorAll(".turn-user-body, .turn-assistant > .md-body, .msg-error > span, .herdr-change-path")) {
        if (!body.getClientRects().length) continue;
        const walker = document.createTreeWalker(body, NodeFilter.SHOW_TEXT);
        let node;
        while ((node = walker.nextNode())) {
          if (node.parentElement.closest("button")) continue;
          const text = node.data.toLowerCase();
          let pos = 0;
          while ((pos = text.indexOf(value, pos)) !== -1 && ranges.length < 2000) {
            if (pos + value.length > node.length) break;
            const range = document.createRange();
            range.setStart(node, pos);
            range.setEnd(node, pos + value.length);
            ranges.push(range);
            pos += value.length;
          }
          if (ranges.length >= 2000) break;
        }
        if (ranges.length >= 2000) break;
      }
      if (registry && ranges.length) registry.set("herdr-results", new Highlight(...ranges));
    }
    jump(fresh ? 0 : Math.max(0, Math.min(index, ranges.length - 1)), fresh);
  }
  const observer = new MutationObserver(() => {
    if (host.hidden || !query.value) return;
    clearTimeout(timer);
    timer = setTimeout(() => scan(false), 140);
  });
  function open(phrase) {
    if (typeof phrase === "string") query.value = phrase;
    host.hidden = false;
    observer.observe(pane, {childList: true, subtree: true, characterData: true});
    query.focus();
    query.select();
    scan(true);
  }
  function close(restore) {
    observer.disconnect();
    clearTimeout(timer);
    clear();
    host.hidden = true;
    query.value = "";
    ranges = [];
    if (restore) container.querySelector("#herdr-prompt-input")?.focus();
  }
  prev.onclick = () => jump(index - 1);
  next.onclick = () => jump(index + 1);
  host.querySelector("#herdr-find-close").onclick = () => close(true);
  query.oninput = () => scan(true);
  host.onkeydown = (e) => {
    if (e.isComposing) return;
    if (e.key === "Escape") { e.preventDefault(); close(true); }
    if (e.key === "Enter" && e.target === query) { e.preventDefault(); jump(index + (e.shiftKey ? -1 : 1)); }
  };
  return {open, close, next:step => host.hidden ? open() : jump(index+step)};
}

// Only the native run token grants a stop action, never a pending UI bubble.
// Live hc terminals have a different command: interrupt, not killing the session.
export function installHerdrControls({container, activeStreams, isVisible, getSessions, select, repaint, reconnect, updateAction}) {
  const pane = container.querySelector("#herdr-chat-pane");
  const wrap = container.querySelector("#herdr-composer-wrap");
  const sidebar = container.querySelector("#herdr-session-list");
  const find = installBodyFind(container, pane);
  const {open:openSearch,reader:openReader} = installLibrarySearch({container,modal,getSessions,select,find});
  const slot = container.querySelector(".folder-head-actions");
  slot.insertAdjacentHTML("afterbegin",button("herdr-session-find","查找会话 (Ctrl+Shift+F)",magnifier));
  slot.querySelector("#herdr-session-find").onclick = openSearch;
  const ctx = modal(container, "herdr-context", "会话信息");
  const strip = document.createElement("div");
  strip.id = "herdr-run-strip";
  strip.hidden = true;
  strip.innerHTML = `
    <span class="herdr-run-label" role="status"></span><time></time>
    <button type="button" class="btn btn-sm" id="herdr-reconnect-btn" hidden>重连</button>
  `;
  const jump = document.createElement("button");
  jump.id = "herdr-jump-latest";
  jump.className = "btn btn-sm";
  jump.type = "button";
  jump.hidden = true;
  jump.textContent = "↓ 回到最新";
  wrap.prepend(jump);
  const foot = wrap.querySelector("#chat-composer-foot");
  if (foot) foot.before(strip);
  else wrap.querySelector(".harness-composer-card")?.append(strip);

  const label = strip.querySelector(".herdr-run-label");
  const timer = strip.querySelector("time");

  const retry = strip.querySelector("#herdr-reconnect-btn");
  const runs = new Map();
  const notices = new Map();
  const pendingInterrupt = new Map();
  let state = {}, revision = 0, interval;
  function setNotice(sid, message) {
    notices.set(sid, message);
    paint();
    setTimeout(() => {
      if (notices.get(sid) === message) { notices.delete(sid); paint(); }
    }, 5000);
  }
  function active(sid) {
    return !!sid && (activeStreams.has(sid) || runs.has(sid));
  }
  function badges() {
    for (const row of sidebar.querySelectorAll("[data-sid], [data-past]")) {
      const busy = active(sidFromRow(row));
      row.classList.toggle("is-busy-turn", busy);
      if (busy) row.setAttribute("aria-busy", "true");
      else row.removeAttribute("aria-busy");
    }
  }
  function updateJump() {
    jump.hidden = !state.sid || pane.scrollHeight - pane.scrollTop - pane.clientHeight < 110;
  }
  jump.onclick = () => { pane.scrollTop = pane.scrollHeight; updateJump(); };
  pane.addEventListener("scroll", updateJump, {passive: true});
  const sizeObserver = new ResizeObserver(updateJump);
  sizeObserver.observe(pane);
  function paint() {
    const {sid, term} = state;
    const run = runs.get(sid), stream = activeStreams.get(sid);
    updateAction({...state, busy:active(sid), live:!!(term?.is_live && term.instance_id),
      run, staging:!!stream?.staging, stopping:!!(stream?.cancelled || run?.stopping || pendingInterrupt.has(sid))});
    paintStatus();
  }
  // Elapsed time and tool progress never change the composer or its access picker.
  function paintStatus() {
    const {sid, term, connection} = state;
    const run = runs.get(sid);
    const stream = activeStreams.get(sid);
    const entry = stream?.entry;
    const staging = !!stream?.staging;
    const busy = active(sid);
    const live = !!(term?.is_live && term.instance_id);
    const disconn = live && ["error", "reconnecting"].includes(connection);
    const notice = notices.get(sid);
    strip.hidden = !(sid && (busy || term || notice));
    retry.hidden = !disconn;
    const start = Number(run?.started_ms || entry?.timestamp_ms);
    const elapsed = busy && start ? duration(start) : "";
    if (timer.textContent !== elapsed) timer.textContent = elapsed;
    if (busy && !interval) interval = setInterval(paintStatus, 1000);
    if (!busy && interval) { clearInterval(interval); interval = null; }
    if (strip.hidden) return;
    let status = "";
    if (live) {
      const phase = {needs_input:"等待输入", working:"工作中", prompting:"等待输入", done:"本轮结束"}[term.activity || term.status] ||
        (connection==="live" ? "已连接终端" : "正在连接终端");
      status = disconn ? "终端事件流已断开" : phase === "工作中" ? "工作中 · 可向终端补充消息" : phase;
    } else if (term?.is_live) {
      status = "无法验证终端实例，请刷新后核对项目";
    } else if (term) {
      const code = Number.isInteger(term.exit_code) ? "退出码 "+term.exit_code : "未提供退出码";
      const reason = term.raw?.reason;
      status = term.raw?.state === "finished" || Number.isInteger(term.exit_code) ? "终端已结束 · "+code+(reason ? " · "+reason : "") : "终端不可用 · "+(term.status || "状态未知");
    } else if (staging) {
      status = stream.cancelled ? "正在取消发送" : "正在准备附件";
    } else if (busy) {
      const tool = entry?.tools?.findLast(t => t.phase !== "end");
      const stage = tool ? "调用 " + (tool.toolName || "工具") : entry?.content ? "正在回复" : "等待回复";
      status = run?.stopping ? "正在停止本轮" : run ? stage : stage + " · 暂无可用的停止信号";
    }
    const message = notice || status;
    if (label.textContent !== message) label.textContent = message;
    if (label.title !== message) label.title = message;
    strip.classList.toggle("has-warning", !!notice || disconn || (!live && Number.isInteger(term?.exit_code) && term.exit_code!==0));
  }
  function refresh() {
    badges();
    paint();
    repaint();
  }
  async function sync() {
    const tick = ++revision;
    try {
      const list = await api.runningHerdrTurns();
      if (tick !== revision || !Array.isArray(list)) return;
      const next = new Map(list.filter(t => t?.session_id && t.run_id).map(t => [t.session_id, t]));
      if (next.size === runs.size && [...next].every(([sid, t]) => runs.get(sid)?.run_id === t.run_id && runs.get(sid)?.stopping === t.stopping)) return;
      runs.clear();
      next.forEach((turn, sid) => runs.set(sid, turn));
      refresh();
    } catch { /* Older hosts do not expose run control. Do not invent stop. */ }
  }
  function eventTurn({payload: turn}, started) {
    if (!turn?.session_id || !turn?.run_id) return;
    const sid = turn.session_id;
    ++revision;
    if (started) {
      runs.set(sid, turn);
      notices.delete(sid);
    } else if (runs.get(sid)?.run_id === turn.run_id) runs.delete(sid);
    else return;
    refresh();
  }
  Promise.all([
    api.listen("herdr-turn-start", ev => eventTurn(ev, true)),
    api.listen("herdr-turn-end", ev => eventTurn(ev, false)),
  ]).then(sync).catch(() => {});
  window.addEventListener("focus", sync);
  async function stop() {
    const {sid, term} = state;
    const stream = activeStreams.get(sid);
    if (stream?.staging) {
      stream.cancelled = true;
      paint();
      return;
    }
    const turn = runs.get(sid);
    if (turn && !turn.stopping) {
      ++revision;
      turn.stopping = true;
      paint();
      try {
        await api.cancelHerdrTurn(sid, turn.run_id);
      } catch (err) {
        if (runs.get(sid) === turn) {
          turn.stopping = false;
          setNotice(sid, String(err?.message || err));
          sync();
        }
      }
    } else if (!turn && term?.is_live && term.instance_id && !pendingInterrupt.has(sid)) {
      const ticket = {};
      pendingInterrupt.set(sid, ticket);
      paint();
      try {
        await api.interruptHerdr(sid,term.instance_id);
        if (pendingInterrupt.get(sid) !== ticket) return;
        setNotice(sid, "已发送中断信号，请查看终端响应");
      } catch (err) {
        if (pendingInterrupt.get(sid) !== ticket) return;
        setNotice(sid, (err?.attempted===false ? "未发出中断：" : "中断结果未确认，请核对终端响应：") + String(err?.message || err));
      } finally {
        if (pendingInterrupt.get(sid) === ticket) pendingInterrupt.delete(sid);
        paint();
      }
    }
  }
  retry.onclick = async () => {
    const {sid, term} = state;
    if (!term?.is_live || !term.instance_id || retry.disabled) return;
    retry.disabled = true;
    try { await reconnect(sid); }
    catch (err) { setNotice(sid, String(err?.message || err)); }
    finally { retry.disabled = false; }
  };
  function openInfo() {
    const {chat, past, term, source, selection} = state;
    const item = chat || past || term;
    if (!item) return;
    const info = chat || past ? "发送消息将继续当前对话。"
      : term.is_live ? "消息发送到正在运行的终端。中断只发信号，不会关闭终端。"
      : "终端已结束，仅可查看。";
    const dir = item.cwd || item.project;
    const pairs = [["来源", source], ["工作目录", dir || "未提供"], ["代理", item.agent], ["分支",item.branch], ["当前模型", selection?.model || item.model || "代理默认"], ["推理强度", selection?.thinking], ["原会话 ID", item.agent_session_id || item.session_id || term?.id]];
    const section = ctx.querySelector("section");
    section.innerHTML = `<p>${escapeHtml(info)}</p><dl>${pairs.filter(([,v]) => v).map(([k,v]) => `<dt>${k}</dt><dd>${escapeHtml(String(v))}</dd>`).join("")}</dl>` + (dir ? '<button type="button" class="btn btn-sm">复制目录</button>' : "");
    if (dir) section.querySelector("button").onclick = e => copy(e.currentTarget, dir);
    ctx.showModal();
  };
  document.addEventListener("keydown", (e) => {
    if (!(e.ctrlKey || e.metaKey) || e.altKey || e.isComposing || e.defaultPrevented || !isVisible() || !["f","g"].includes(e.key.toLowerCase())) return;
    if (document.querySelector('dialog[open], .hub-search-backdrop:not(.is-hidden), .hub-modal-backdrop:not(.is-hidden)')) return;
    if (e.key.toLowerCase() === "g") {
      if (state.sid) { e.preventDefault(); find.next(e.shiftKey ? -1 : 1); }
    } else if (e.shiftKey) { e.preventDefault(); openSearch(); }
    else if (state.sid) { e.preventDefault(); find.open(); }
  });
  return {
    clearTerminal(sid) { notices.delete(sid); pendingInterrupt.delete(sid); },
    active, badges, sync, paint, paintStatus, stop, setNotice, openInfo, openFind: find.open, openSearch, openReader, run: sid => runs.get(sid),
    hide() {
      state = {};

      find.close(false);
      jump.hidden = true;
      paint();
    },
    update({sid, chat, past, term, connection, selection}) {
      if (state.sid !== sid) {
        if (ctx.open) ctx.close();
        find.close(false);
      }
      const source = chat || past ? "对话" : term ? term.is_live ? "实时终端" : "终端记录" : "聊天模式";
      state = {sid, chat, past, term, connection, source, selection};

      paint();
      requestAnimationFrame(updateJump);
    },
  };
}
