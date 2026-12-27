import {api} from "../api.js";
import {escapeHtml as esc, store} from "../store.js";

// Only follow a segment when both the logical conversation and the previous
// filename agree with the agent's recorded byte boundary.
export function sessionSources(files) {
  if (!files.length) return [];
  if (files[0].previous?.length) return [{id:files[0].id,before:null},...files[0].previous];
  const sources = [];
  const seen = new Set();
  let current = files[0], before = null;
  while (current && !seen.has(current.id)) {
    seen.add(current.id);
    sources.push({id:current.id,before});
    const base = current.history_base;
    if (!base?.thread_id || !Number.isSafeInteger(base.end_byte_offset) || base.end_byte_offset <= 0) break;
    current = files.find(f => f.path?.toLowerCase().endsWith(base.thread_id.toLowerCase()+".jsonl"));
    before = base.end_byte_offset;
  }
  return sources;
}

function when(ms) {
  const dt = new Date(ms);
  if (!ms || !Number.isFinite(dt.getTime())) return "";
  return dt.toLocaleString("zh-CN",{month:"2-digit",day:"2-digit",hour:"2-digit",minute:"2-digit",hour12:false});
}
function highlight(body,phrase) {
  const text = String(body || "");
  const i = phrase ? text.toLowerCase().indexOf(phrase.toLowerCase()) : -1;
  if (i < 0) return esc(text);
  // Case conversion can expand a Unicode code point (e.g. İ -> i + dot).
  // Search the whole lowercased string, then map its UTF-16 offsets back
  // to whole original code points. This preserves original text and casing.
  const end = i + phrase.toLowerCase().length;
  let original = 0, folded = 0, start = 0, stop = text.length;
  for (const ch of text) {
    const nextFolded = folded + ch.toLowerCase().length;
    if (folded <= i && i < nextFolded) start = original;
    if (folded < end && end <= nextFolded) {
      stop = original + ch.length;
      break;
    }
    original += ch.length;
    folded = nextFolded;
  }
  return esc(text.slice(0,start))+"<mark>"+esc(text.slice(start,stop))+"</mark>"+esc(text.slice(stop));
}
function memoryMessages(sid) {
  return (store.herdr.logsBySession.get(sid) || [])
    .filter(m => (m.kind === "prompt" || m.kind === "assistant") && m.content && !m._pending)
    .map(m => ({role:m.kind === "prompt" ? "user" : "assistant",text:m.content,timestamp:m.timestamp_ms}));
}
function cursorAfter(job,page) {
  if (page.before > 0 && (!job.before || page.before < job.before)) return {...job,before:page.before};
  const next = job.row.sources[job.index+1];
  return next ? {row:job.row,index:job.index+1,...next} : null;
}
const asRequest = job => ({id:job.id,before:job.before ?? null});
const firstJob = row => row.sources?.length ? {row,index:0,...row.sources[0]} : null;

function installReader(container,modal,select) {
  const dialog = modal(container,"library-reader","历史原文");
  const section = dialog.querySelector("section");
  let token = 0;
  dialog.addEventListener("close",() => {token++;section.replaceChildren();});
  return (row,hit=null,phrase="") => {
    const generation = ++token;
    const job = hit?.job;
    let cursor = job ? {...job,before:hit.message.end} : firstJob(row);
    const live = job ? [] : memoryMessages(row.sid);
    const title = row.title || row.session.title;
    section.innerHTML = `<div class="reader-meta"><strong>${esc(title)}</strong><small>${esc([row.session.agent,row.project,job && "截至匹配消息"].filter(Boolean).join(" · "))}</small></div>
      <div class="library-reader-text" tabindex="0"></div>
      <div class="reader-status" role="status"></div>
      <div class="library-dialog-actions"><button type="button" class="btn btn-sm" data-before>加载更早的原文</button><button type="button" class="btn btn-sm btn-primary" data-open-chat>打开对话</button></div>`;
    const body = section.querySelector(".library-reader-text");
    const more = section.querySelector("[data-before]");
    const moreLabel = more.textContent;
    const status = section.querySelector(".reader-status");
    section.querySelector("[data-open-chat]").onclick = () => {dialog.close();select(row.sid);};
    function prepend(messages) {
      const fragment = document.createDocumentFragment();
      for (const m of messages) {
        const article = document.createElement("article");
        article.innerHTML = `<small>${m.role === "user" ? "我" : "助手"} · ${esc(when(m.timestamp))}</small><p>${highlight(m.text,phrase)}</p>`;
        fragment.append(article);
      }
      body.prepend(fragment);
    }
    let skipped = false;
    async function read(first=false) {
      more.disabled = true;
      status.textContent = "正在读取…";
      const height = body.scrollHeight;
      const y = body.scrollTop;
      let pages = 0;
      try {
        while (cursor && pages++ < 8) {
          const [page] = await api.herdrMessagePages([asRequest(cursor)]);
          if (!dialog.open || generation !== token) return;
          if (!page || page.id !== cursor.id || page.unavailable) throw new Error("记录不可用或已变化，请刷新会话列表后重试");
          skipped ||= page.skipped;
          cursor = cursorAfter(cursor,page);
          prepend(page.messages);
          if (page.messages.length) break;
        }
        more.hidden = !cursor;
        more.textContent = moreLabel;
        status.textContent = [skipped && "部分超长或损坏的记录已跳过", !body.children.length && (cursor ? "本页没有正文，可继续向前读取" : "没有可读的正文")].filter(Boolean).join(" · ");
        if (first) {
          body.scrollTop = body.scrollHeight;
          const mark = body.lastElementChild?.querySelector("mark");
          mark?.scrollIntoView({block:"center"});
        } else body.scrollTop = y + body.scrollHeight-height;
      } catch (error) {
        status.textContent = String(error?.message || error);
        more.textContent = "重试";
      } finally {more.disabled=false;}
    }
    more.onclick = () => read();
    dialog.showModal();
    prepend(live);
    read(true);
  };
}

export function installLibrarySearch({container,modal,getSessions,select,find}) {
  const dialog = modal(container,"herdr-session-search","查找会话");
  const reader = installReader(container,modal,sid => {
    if (dialog.open) dialog.close();
    return select(sid);
  });
  const section = dialog.querySelector("section");
  section.innerHTML = `<div class="library-search-box">
      <input id="herdr-session-query" type="search" placeholder="搜索标题、目录、分支、代理、模型或 ID" aria-label="查找会话" autofocus />
      <button type="button" data-search class="btn btn-sm" hidden>搜索</button>
    </div>
    <div class="library-tabs" role="group" aria-label="搜索范围">
      <button type="button" data-mode="title">会话</button>
      <button type="button" data-mode="body">正文</button>
      <button type="button" data-mode="unread">未读</button>
      <button type="button" data-mode="busy">进行中</button>
      <button type="button" data-mode="draft">草稿</button>
    </div>
    <div class="herdr-search-summary" role="status"></div>
    <div class="herdr-session-results"></div>`;
  const input = section.querySelector("input");
  const list = section.querySelector(".herdr-session-results");
  const summary = section.querySelector(".herdr-search-summary");
  const submit = section.querySelector("[data-search]");
  const placeholder = input.placeholder;
  let rows=[], matches=[], focus=0, count=50, mode="title", revision=0, busy=false;
  function setBusy(value) {
    busy=value;
    submit.textContent = busy ? "停止" : "搜索";
    list.setAttribute("aria-busy",String(busy));
  }
  function stop() {
    revision++;
    setBusy(false);
  }
  function paint() {
    const phrase = input.value.trim();
    const top = list.scrollTop;
    list.innerHTML = matches.slice(0,count).map(({row:r,hit},i) => {
      const m = hit?.message;
      return `<div class="library-match">
        <button type="button" data-session-result="${i}" class="${i === focus ? "is-current" : ""}" title="${esc(r.subtitle)}">
          <span>${highlight(r.title,phrase)}</span>
          <small>${esc(r.subtitle)}</small>
          ${m ? `<span class="library-excerpt">${m.role === "user" ? "我" : "助手"} · ${highlight(m.text,phrase)}</span>` : ""}
        </button>
        ${m ? `<button type="button" data-hit-open="${i}" title="在会话中查找">打开对话</button>` : ""}
      </div>`;
    }).join("") + (matches.length>count ? '<button type="button" data-search-more>显示更多</button>' : "");
    list.scrollTop = top;
  }
  function reset() {
    stop();
    focus=0;
    count=50;
    list.scrollTop=0;
    const terms = input.value.toLowerCase().trim().split(/\s+/);
    matches = mode === "body" ? [] : rows.filter(r => (mode === "title" || r[mode]) &&
      terms.every(term => r.index.includes(term))).map(row => ({row}));
    summary.textContent = mode === "body" ? "按 Enter 搜索本地对话正文。仅显示每个会话最新的一处匹配。" :
      matches.length ? `匹配 ${matches.length} 个会话` : "没有匹配的会话";
    paint();
  }
  function selectMode(next) {
    mode=next;
    for (const btn of section.querySelectorAll("[data-mode]")) btn.setAttribute("aria-pressed",String(btn.dataset.mode === mode));
    submit.hidden = mode !== "body";
    input.placeholder = submit.hidden ? placeholder : "输入原文片段，按 Enter 搜索";
    reset();
    input.focus();
  }
  function open(phrase="") {
    rows = getSessions().map(row => {
      const {sid,session:s,source,busy,unread} = row;
      const title = s.title || s.session_id || sid;
      const subtitle = [unread && "未读",busy && "工作中",source,s.agent,s.model,s.branch,s.cwd || s.project,when(row.time)].filter(Boolean).join(" · ");
      return {...row,title,subtitle,index:[row.index,title,subtitle,sid].filter(Boolean).join(" ").toLowerCase()};
    });
    input.value = typeof phrase === "string" ? phrase : "";
    dialog.showModal();
    selectMode(input.value ? "body" : "title");
    if (input.value) search();
  }
  async function search() {
    if (busy) {
      stop();
      summary.textContent = `已停止搜索 · 已匹配 ${matches.length} 个会话`;
      return;
    }
    const q = input.value.trim().toLowerCase();
    if (!q || Array.from(q).length > 256) {summary.textContent = "请输入 1 到 256 个字符";input.focus();return;}
    reset();
    setBusy(true);
    const run = revision;
    const queue = [];
    let skipped = 0, unavailable = 0;
    for (const row of rows) {
      if (!row.key) continue;
      const message = memoryMessages(row.sid).reverse().find(m => m.text.toLowerCase().includes(q));
      if (message) {
        const i = message.text.toLowerCase().indexOf(q);
        const text = message.text.slice(Math.max(0,i-48),i+q.length+72);
        matches.push({row,hit:{message:{...message,text}}});
      } else if (row.sources?.length) queue.push(firstJob(row));
    }
    paint();
    const total = queue.length;
    const progress = () => {
      const flags = [skipped && "部分超长或损坏的记录已跳过",unavailable && `${unavailable} 个文件无法读取`].filter(Boolean);
      summary.textContent = [busy && `正在搜索 ${total-queue.length} / ${total}`,
        `匹配 ${matches.length} 个会话`,...flags].filter(Boolean).join(" · ");
    };
    progress();
    try {
      while (queue.length && dialog.open && revision === run) {
        const batch = queue.slice(0,64);
        const pages = await api.herdrMessagePages(batch.map(asRequest),q);
        if (revision !== run || !dialog.open) return;
        if (!pages.length || pages.length > batch.length) throw new Error("未收到搜索结果");
        const old = matches.length;
        for (const page of pages) {
          const job = queue.shift();
          if (page.id !== job.id) throw new Error("会话索引已变化，请重新搜索");
          if (page.unavailable) unavailable++;
          if (page.skipped) skipped++;
          if (page.messages.length) matches.push({row:job.row,hit:{job,message:page.messages.at(-1)}});
          else {
            const next = cursorAfter(job,page);
            if (next) queue.push(next);
          }
        }
        progress();
        if (old !== matches.length) paint();
      }
      if (revision === run) {setBusy(false);progress();}
    } catch (error) {
      if (revision !== run) return;
      setBusy(false);
      summary.textContent = "搜索未完成 · " + String(error?.message || error);
    }
  }

  async function choose(i,openChat=false) {
    if (!matches[i]) return;
    const {row,hit} = matches[i];
    const phrase = input.value.trim();
    if (hit && !openChat) {
      if (busy) stop();
      reader(row,hit,phrase);
      return;
    }
    dialog.close();
    await select(row.sid);
    if (hit && store.herdr.selectedSessionId === row.sid) find.open(phrase);
  }
  dialog.addEventListener("close",() => {
    stop();
    rows=[];matches=[];list.replaceChildren();
  });
  section.querySelector(".library-tabs").onclick = e => {
    const btn = e.target.closest("[data-mode]");
    if (btn) selectMode(btn.dataset.mode);
  };
  submit.onclick = search;
  input.oninput = reset;
  input.onkeydown = e => {
    if (e.isComposing || e.keyCode === 229) return;
    if (e.key === "Escape") {e.preventDefault();dialog.close();return;}
    if (e.key === "Enter") {
      e.preventDefault();
      if (mode === "body" && !matches.length && !busy) search();
      else choose(focus,e.ctrlKey || e.metaKey);
      return;
    }
    if (!matches.length || !["ArrowDown","ArrowUp"].includes(e.key)) return;
    e.preventDefault();
    list.querySelector(".is-current")?.classList.remove("is-current");
    const n = Math.min(matches.length,count);
    focus = (focus+(e.key === "ArrowDown" ? 1 : -1)+n)%n;
    const btn = list.querySelector(`[data-session-result="${focus}"]`);
    btn?.classList.add("is-current");
    btn?.scrollIntoView({block:"nearest"});
  };
  list.onclick = e => {
    const item = e.target.closest("[data-session-result],[data-hit-open]");
    if (item) choose(Number(item.dataset.sessionResult ?? item.dataset.hitOpen),item.hasAttribute("data-hit-open"));
    else if (e.target.closest("[data-search-more]")) {count+=50;paint();}
  };
  return {open,reader};
}
