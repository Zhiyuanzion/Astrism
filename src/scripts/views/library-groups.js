import {escapeHtml as esc} from "../store.js";
import {PINNED, visibleIn} from "./chat-library.js";

const paths = {
  pin:"M15 3l6 6-3 1-5 5-1 4-7-7 4-1 5-5zM8 16l-5 5",
  section:"M4 5h16M4 12h16M4 19h10", down:"M6 9l6 6 6-6",
  options:"M3 6h9m4 0h5M3 12h3m4 0h11M3 18h11m4 0h3M12 4v4m-6 2v4m8 2v4",
  archive:"M3 4h18v4H3zM5 8v12h14V8M10 12h4",
  activity:"M2 12h5l3-8 4 16 3-8h5", sidebar:"M3 4h18v16H3zM9 4v16",
  parallel:"M3 4h18v16H3zM14 4v16M6 9h5m-5 4h4",
  back:"M15 5l-7 7 7 7", forward:"M9 5l7 7-7 7",
  more:"M5 12h.5m6.25 0h.5m6.25 0h.5",
  find:"M17 10a7 7 0 1 1-14 0 7 7 0 1 1 14 0Zm-2 5 6 6",
  folder:"M3 6a2 2 0 0 1 2-2h5l2 3h7a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2Z",
  chat:"M21 15a2 2 0 0 1-2 2H7l-4 4V5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2z",
  close:"M6 6l12 12M18 6 6 18", plus:"M5 12h14M12 5v14", check:"M4 12l5 5 11-11",
  expand:"M6 9l6-6 6 6M6 15l6 6 6-6", collapse:"M6 4l6 6 6-6M6 20l6-6 6 6",
  clock:"M21 12a9 9 0 1 1-18 0 9 9 0 1 1 18 0M12 7v6l4 2",
  draft:"M4 20h4L21 7l-4-4L4 16zm10-14 4 4",
  members:"M9 6a3 3 0 1 1-6 0 3 3 0 0 1 6 0M6 9v6a3 3 0 0 0 3 3h6m0 0a3 3 0 1 0 6 0 3 3 0 0 0-6 0M6 12h9a3 3 0 0 0 3-3m0 0a3 3 0 1 0 0-6 3 3 0 0 0 0 6",
  lumen:"M12 4a8 8 0 1 1 0 16 8 8 0 0 1 0-16Zm2.8 5.2-1.8 4.4-4.4 1.8 1.8-4.4Z",
  starmap:"M12 3.5l1.9 5.6 5.6 1.9-5.6 1.9L12 18.5l-1.9-5.6L4.5 11l5.6-1.9Z",
};

export function icon(name, size = 16) {
  return `<svg width="${size}" height="${size}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="${name === "more" ? 3.5 : 1.8}" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="${paths[name]}"/></svg>`;
}
export function iconButton(id, title, name, attrs = "") {
  return `<button type="button" class="library-icon" ${id ? `id="library-${id}"` : ""} title="${esc(title)}" aria-label="${esc(title)}" ${attrs}>${icon(name)}</button>`;
}

export function attentionFirst(items) {
  if (!Array.isArray(items) || items.length < 2) return Array.isArray(items) ? items.slice() : [];
  const needs = [];
  const rest = [];
  for (const item of items) {
    if (item?.chat ? item.chat.attention : item?.attention) needs.push(item);
    else rest.push(item);
  }
  return needs.length ? [...needs, ...rest] : items.slice();
}

export function renderChat(row, {selected, stamp, avatar, agent, showProject}) {
  const {session:s, sid, key, unread, busy, draft, attention, waiting} = row;
  const past = sid.startsWith("past:");
  const title = s.title || "未命名会话";
  const state = [attention && "待处理", busy && "进行中", waiting && "有排队消息", draft && "有草稿", unread && "未读"].filter(Boolean);
  if (row.memberCount) state.push(`${row.memberCount} 条子代理记录`);
  const sub = [agent, past ? "历史会话" : "面板会话", s.model || "默认模型", s.branch, stamp].filter(Boolean).join(" · ");
  const status = attention ? "attention" : busy ? "busy" : unread ? "unread" : "";
  const [day, hour] = stamp.split(" ");
  const preferTime = row.memberCount || row.sameDayTitle || new Date(row.time).toDateString() === new Date().toDateString();
  const hint = [title, s.cwd, sub, row.sameDayTitle && (s.session_id || s.agent_session_id || sid), state.join(" · ")].filter(Boolean).join("\n");
  return `<div class="chat-line${attention ? " is-attention" : ""}" data-library-key="${esc(key)}" draggable="true">
    <button type="button" class="conv-row${selected ? " is-selected" : ""}${unread ? " is-unread" : ""}${attention ? " is-attention" : ""}" ${past ? "data-past" : "data-sid"}="${esc(sid)}" title="${esc(hint)}" ${selected ? 'aria-current="true"' : ""} aria-label="${esc([title, ...state, agent, stamp].filter(Boolean).join("，"))}">
      <span class="conv-icon-wrap">${avatar}${status ? `<i class="library-dot is-${status}"></i>` : ""}</span>
      <span class="conv-title">${esc(title)}</span>
      ${attention ? `<span class="library-attention-badge" aria-hidden="true">待处理</span>` : ""}
      ${row.memberCount ? `<span class="library-members" data-chat-members title="展开或收起 ${row.memberCount} 条子代理记录">${icon("members",13)}${row.memberCount}</span>` : ""}
      ${draft ? `<span class="library-pencil" title="有草稿">${icon("draft",12)}</span>` : ""}
      <span class="conv-age">${day ? `<span class="${preferTime ? "age-extra" : ""}">${esc(day)}</span><span class="age-extra"> </span><span class="${preferTime ? "" : "age-extra"}">${esc(hour || "")}</span>` : ""}</span>
      ${showProject && row.project ? `<small class="library-project">${esc(row.project)}${s.branch ? " · " + esc(s.branch) : ""}</small>` : ""}
    </button>
    ${iconButton("", "对话操作", "more", 'data-chat-menu aria-haspopup="menu"')}
  </div>`;
}

// A placed item has one owner. Flat, agent and activity views are projections
// of the same collection, so an individually pinned chat still appears once.
export function libraryGroups({lib, filter, rows, folders, block, chat, more, agentName, newIcon}) {
  const {view} = lib.prefs;
  const all = rows.filter(r => !r.archived && visibleIn(r,filter));
  const titles = new Map();
  for (const row of all) {
    const key = JSON.stringify([row.folder,row.session.title,new Date(row.time).toDateString()]);
    if (titles.has(key)) {
      row.sameDayTitle = true;
      titles.get(key).sameDayTitle = true;
    } else titles.set(key,row);
  }
  const sorted = attentionFirst(lib.sortRows(all));
  const result = [];
  const addGroup = (id,label,items,glyph,showProject = true,action = "",extra = {}) => {
    if (!items.length && !action) return;
    result.push(block({id,label,icon:icon(glyph,14),action, ...extra,
      rows:more(id,items,r => chat(r,showProject)) || '<div class="library-empty">暂无会话</div>'}));
  };
  if (view === "activity") {
    const groups = new Map([["待处理",[]],["进行中",[]],["未读",[]],["有草稿",[]]]);
    for (const r of sorted) {
      const name = r.attention ? "待处理" : r.busy ? "进行中" : r.unread ? "未读" : r.draft ? "有草稿" : "";
      if (name) groups.get(name).push(r);
    }
    for (const [name,items] of groups) addGroup("activity-"+name,name,items,"activity");
  } else if (view === "agent") {
    const groups = new Map();
    for (const r of sorted) {
      const name = agentName(r.session.agent);
      if (!groups.has(name)) groups.set(name,[]);
      groups.get(name).push(r);
    }
    for (const [name,items] of groups) addGroup("agent-"+name,name,items,"chat");
  } else if (view === "recent") {
    addGroup("recent", "全部对话", sorted,"clock");
  } else {
    const placed = new Map();
    const byFolder = new Map();
    for (const r of sorted) {
      if (lib.owners.has(r.key)) placed.set(r.key, {key:r.key, time:r.time, chat:r});
      else {
        if (!byFolder.has(r.folder)) byFolder.set(r.folder,[]);
        byFolder.get(r.folder).push(r);
      }
    }
    const counts = new Map();
    for (const f of folders) counts.set(f.name.toLowerCase(), (counts.get(f.name.toLowerCase()) || 0) + 1);
    const defaults = [];
    for (const f of folders) {
      const items = byFolder.get(f.id) || [];
      if (!items.length && filter !== "all") continue;
      const same = counts.get(f.name.toLowerCase()) > 1;
      const inSection = lib.owners.has(f.id);
      const html = block({id:f.id, label:f.name, title:f.path, project:true, icon:icon("folder",14),
        parent:same ? f.path.replace(/[\\/]+$/, "").replace(/[\\/][^\\/]+$/, "") : "",
        action:iconButton("", "项目级 Lumen 状态", "lumen", `data-project-lumen="${esc(f.path)}" data-project-name="${esc(f.name)}" aria-haspopup="dialog" aria-expanded="false"`) +
          iconButton("", "打开项目星图", "starmap", `data-project-starmap="${esc(f.path)}" data-project-name="${esc(f.name)}"`) +
          iconButton("", "文件夹操作", "more", 'data-folder-menu aria-haspopup="menu"') +
          `<button type="button" class="icon-mini-btn" data-new-in-folder="${esc(f.id)}" title="在此文件夹新建对话" aria-label="在 ${esc(f.path)} 新建对话">${newIcon}</button>`,
        rows:more(f.id,items,r => chat(r,false)) || '<div class="library-empty">暂无会话</div>'});
      if (inSection) placed.set(f.id,{key:f.id, time:items.reduce((n,r) => Math.max(n,r.time),0), attention:items.some(r => r.attention), html});
      else defaults.push(html);
    }
    for (const part of lib.sections) {
      const items = attentionFirst(lib.sortSection(part.items.map(k => placed.get(k)).filter(Boolean),part));
      const pin = part.id === PINNED;
      if (!items.length && (pin || filter !== "all")) continue;
      result.push(block({id:part.id,label:part.name,section:true,icon:icon(pin?"pin":"section",14),
        action:iconButton("", "分区操作", "more", 'data-section-menu aria-haspopup="menu"'),
        rows:items.map(item => item.html || chat(item.chat,true)).join("") ||
          '<div class="library-empty">将对话或文件夹拖到这里</div>'}));
    }
    result.push(...defaults);
    const temp = byFolder.get(null) || [];
    if (filter === "all" || temp.length) addGroup("temp-chat","临时聊天",temp,"chat",false,
      `<button type="button" class="icon-mini-btn" data-new-temp-chat="1" title="新建临时聊天" aria-label="新建临时聊天">${newIcon}</button>`);
  }
  return result;
}
