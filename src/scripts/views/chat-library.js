// Sidebar organization lives in Panel. The keys survive changing paths in a
// paginated transcript and the transition from a local draft to a native ID.
export const LIBRARY_STORAGE = "herdr.library.v1";
export const PINNED = "pinned";
export const LIBRARY_WIDTH_MIN = 180;
export const LIBRARY_WIDTH_MAX = 720;
export const VIEWS = { folders: "文件夹", recent: "最近对话", agent: "按代理", activity: "动态" };
export const SORTS = { updated: "最近更新", created: "创建时间", title: "对话名称", manual: "手动排序" };
export const FILTERS = { all: "全部会话", attention: "待处理", unread: "未读", busy: "进行中", draft: "有草稿" };

function strings(value) {
  return Array.isArray(value) ? [...new Set(value.filter(v => typeof v === "string" && v))] : [];
}

function entries(value, valid) {
  return new Map(Object.entries(value || {}).filter(([, v]) => valid(v)));
}

function ordered(items, keys, id) {
  const rank = new Map(keys.map((key, i) => [key, i]));
  return items.slice().sort((a, b) => (rank.get(id(a)) ?? keys.length) - (rank.get(id(b)) ?? keys.length));
}

export function moveItem(list, key, before) {
  if (key === before) return list;
  const result = list.filter(k => k !== key);
  const pos = result.indexOf(before);
  result.splice(pos === -1 ? result.length : pos, 0, key);
  return result;
}

export function visibleIn(row, filter) {
  if (filter === "attention") return row.attention || row.unread;
  return !filter || filter === "all" || !!row[filter];
}

export function folderId(path) {
  const raw = String(path || "").trim().replace(/\//g, "\\")
    .replace(/^\\\\\?\\UNC\\/i, "\\\\").replace(/^\\\\\?\\/, "");
  if (!raw || raw === "-") return null;
  const key = (raw.startsWith("\\\\") ? "\\" : "") + raw.replace(/\\+/g, "\\").replace(/\\+$/, "").toLowerCase();
  // The Tauri temporary working directory is an implementation detail.
  if (/(^|\\)(local\.astrism|astrism)\\chat-sessions$/.test(key)) return null;
  return "cwd:" + key;
}

export function createLibrary(storage, onFailure = () => {}) {
  let raw;
  try { raw = JSON.parse(storage.getItem(LIBRARY_STORAGE)); } catch { /* Start with usable defaults. */ }
  if (!raw || typeof raw !== "object") raw = {};
  const archived = entries(raw.archived, Number.isFinite);
  const names = entries(raw.names, v => typeof v === "string" && v.trim());
  const observed = entries(raw.observed, Number.isFinite);
  const unread = new Set(strings(raw.unread));
  const manualUnread = new Set(strings(raw.manualUnread).filter(key => unread.has(key)));
  const sections = [{id:PINNED, name:"已置顶", items:strings(raw.pins)}];
  const owners = new Map(sections[0].items.map(key => [key, PINNED]));
  if (Array.isArray(raw.sections)) for (const part of raw.sections) {
    if (!part || typeof part.id !== "string" || !/^section-[\w-]+$/.test(part.id) ||
        typeof part.name !== "string" || !part.name.trim() || sections.some(s => s.id === part.id)) continue;
    const items = strings(part.items).filter(key => !owners.has(key));
    sections.push({id:part.id, name:part.name, items});
    for (const key of items) owners.set(key, part.id);
  }
  const prefs = {
    view: Object.hasOwn(VIEWS, raw.view) ? raw.view : "folders",
    sort: Object.hasOwn(SORTS, raw.sort) ? raw.sort : "updated",
    pinsByTime: raw.pinsByTime === true,
    limit: [6, 12, 30, 0].includes(raw.limit) ? raw.limit : 12,
    width: Number.isFinite(raw.width) ? Math.max(LIBRARY_WIDTH_MIN, Math.min(LIBRARY_WIDTH_MAX, raw.width)) : 0,
    hidden: raw.hidden === true,
    folders: strings(raw.folders),
    chats: strings(raw.chats),
    recent: strings(raw.recent).slice(0, 40),
    last: typeof raw.last === "string" ? raw.last : "",
  };
  if (!raw.width) prefs.width = 0;
  let warned = false;
  function save() {
    try {
      storage.setItem(LIBRARY_STORAGE, JSON.stringify({
        ...prefs, pins:sections[0].items, sections:sections.slice(1),
        archived:Object.fromEntries(archived), names:Object.fromEntries(names),
        observed:Object.fromEntries(observed), unread:[...unread], manualUnread:[...manualUnread],
      }));
    } catch {
      if (!warned) onFailure();
      warned = true;
    }
  }
  function place(key, target, before = null) {
    const next = sections.find(s => s.id === target);
    if (target && !next) return;
    const old = sections.find(s => s.id === owners.get(key));
    if (old && old !== next) old.items = old.items.filter(k => k !== key);
    if (next) {
      next.items = moveItem(next.items, key, before);
      owners.set(key, next.id);
    } else owners.delete(key);
  }
  function removeSection(id) {
    const i = sections.findIndex(s => s.id === id);
    if (i <= 0) return;
    for (const key of sections[i].items) owners.delete(key);
    sections.splice(i, 1);
  }
  function mark(key, value) {
    if (value) { unread.add(key); manualUnread.add(key); }
    else { unread.delete(key); manualUnread.delete(key); }
  }
  function visit(key) {
    prefs.recent = moveItem(prefs.recent, key, prefs.recent[0]).slice(0, 40);
    prefs.last = key;
    mark(key, false);
    save();
  }
  // Existing history starts read. Only subsequent activity gets a dot, and
  // an explicitly unread chat stays that way until the user opens it again.
  function observe(rows, reading) {
    let changed = false;
    for (const row of rows) {
      const {key, time} = row;
      if (!time || observed.get(key) >= time) continue;
      if (observed.has(key) && !archived.has(key) && !manualUnread.has(key)) {
        if (reading(row)) unread.delete(key);
        else unread.add(key);
      }
      observed.set(key, time);
      changed = true;
    }
    if (changed) save();
  }
  function migrate(from, to) {
    if (from === to || !from || !to) return;
    const section = sections.find(s => s.id === owners.get(from));
    if (section) {
      section.items = strings(section.items.map(k => k === from ? to : k));
      if (owners.has(to) && owners.get(to) !== section.id) section.items = section.items.filter(k => k !== to);
      else owners.set(to, section.id);
      owners.delete(from);
    }
    for (const map of [observed, archived]) {
      if (map.has(from)) map.set(to, Math.max(map.get(to) || 0, map.get(from)));
      map.delete(from);
    }
    for (const set of [unread,manualUnread]) if (set.delete(from)) set.add(to);
    for (const prop of ["recent","chats"]) prefs[prop] = strings(prefs[prop].map(k => k === from ? to : k));
    if (prefs.last === from) prefs.last = to;
    save();
  }
  function forget(key) {
    place(key, null);
    mark(key, false);
    observed.delete(key);
    archived.delete(key);
    if (prefs.last === key) prefs.last = "";
    prefs.recent = prefs.recent.filter(k => k !== key);
    prefs.chats = prefs.chats.filter(k => k !== key);
    save();
  }
  function sortRows(rows) {
    if (prefs.sort === "manual") return ordered(rows, prefs.chats, r => r.key);
    if (prefs.sort === "title") return rows.slice().sort((a,b) => a.session.title.localeCompare(b.session.title,"zh-CN",{numeric:true}));
    if (prefs.sort === "created") return rows.slice().sort((a,b) => b.created - a.created);
    return rows.slice().sort((a,b) => b.time - a.time);
  }
  return {
    prefs, archived, names, sections, unread, manualUnread, owners, save, visit, observe,
    place, mark, removeSection, migrate, forget, sortRows,
    sortFolders: folders => ordered(folders, prefs.folders, f => f.id),
    sortSection: (items, section) => section.id === PINNED && prefs.pinsByTime
      ? items.slice().sort((a,b) => b.time - a.time) : ordered(items, section.items, item => item.key),
  };
}
