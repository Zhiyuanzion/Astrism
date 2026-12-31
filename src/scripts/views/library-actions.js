import { isProMode } from "../ui-prefs.js";
import {api} from "../api.js";
import {PINNED, VIEWS, SORTS, FILTERS, moveItem, LIBRARY_WIDTH_MIN, LIBRARY_WIDTH_MAX} from "./chat-library.js";
import {icon,iconButton} from "./library-groups.js";
import {libraryDialogs} from "./library-dialogs.js";
import {installLibraryNavigation} from "./library-navigation.js";
import {openProjectFiles, syncProjectFilesRoot} from "./project-files.js";
import {showConfirmDialog} from "../ui-utils.js";

const split = {separator:true};
const menuItem = (label,onSelect,shortcut,disabled=false) => ({label,onSelect,shortcut,disabled});
const checked = value => value ? "✓" : "";

export function installLibrary({lib,container,ctxMenu,rows,folders,selected,open,refresh,rename,remove,
  onArchive,openNew,addFolder,currentPath,openLogic,openGit,controls,isVisible,expand,settings,effort,fork,reference}) {
  const dialogs = libraryDialogs(container);
  const {notify} = dialogs;
  const {prefs,owners,sections} = lib;
  const $ = s => container.querySelector(s);
  const sidebar = $(".harness-sidebar");
  const list = $("#herdr-session-list");
  const layout = $(".herdr-layout");
  const projects = () => dialogs.projects(folders(),rows(),revealFolder,openNew,addFolder);
  const header = $(".folder-section-head");
  const active = () => rows().find(r => r.sid === selected() && !r.archived);
  let filter = "all", previousView = prefs.view === "activity" ? "folders" : prefs.view;

  header.querySelector("span").outerHTML = `<button type="button" id="library-view" aria-haspopup="menu" title="分组与排序"><span></span>${icon("down",12)}</button>`;
  $("#btn-toggle-folders").insertAdjacentHTML("beforebegin",iconButton("filter","筛选对话","options",'aria-haspopup="menu"'));
  header.insertAdjacentHTML("afterend",'<button id="library-clear" type="button" hidden></button>');
  sidebar.insertAdjacentHTML("beforeend",`<button type="button" id="sidebar-quota-dock" class="sidebar-quota-dock" title="点击打开 Magpie 额度明细" hidden></button><footer class="library-footer">
    <button type="button" id="library-activity" title="查看动态 (Ctrl+Alt+U)">${icon("activity")}动态<span></span></button>
    <button type="button" id="library-archive" title="恢复已归档的对话">${icon("archive")}归档<span></span></button>
    ${iconButton("organize","整理侧栏","more",'aria-haspopup="menu"')}
    </footer><div role="separator" id="library-grip" aria-label="调整侧栏宽度" aria-orientation="vertical" tabindex="0" title="拖动调整宽度，双击恢复默认"></div>`);
  const bar = $(".harness-topbar");
  bar.insertAdjacentHTML("afterbegin",`<div class="library-nav">
    ${iconButton("toggle","切换侧栏 (Ctrl+B)","sidebar")}
    ${iconButton("back","后退 (Ctrl+[)","back")}
    ${iconButton("forward","前进 (Ctrl+])","forward")}</div>`);
  bar.insertAdjacentHTML("beforeend",`<div class="library-nav">
    <button type="button" class="library-icon project-action" data-pro-only id="library-logic" title="Iris 项目功能地图 · 用途、实现与讨论" hidden>功能地图</button>
    <button type="button" class="library-icon project-action" data-pro-only id="library-git" title="Git · Commit / Push / 开 PR" hidden>Git</button>
    ${iconButton("files","浏览项目文件 (Ctrl+Shift+E)","folder")}
    ${iconButton("find","查找对话内容 (Ctrl+F)","find")}
    <button type="button" class="library-icon" id="side-browser-toggle" title="展开右侧栏" aria-label="切换右侧栏" aria-controls="side-browser" aria-expanded="false"><svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="3" y="4" width="18" height="16" rx="2"/><line x1="15" y1="4" x2="15" y2="20"/></svg></button></div>`);
  const terminalToggleBtn = $("#project-terminal-open");
  if (terminalToggleBtn) $("#side-browser-toggle")?.before(terminalToggleBtn);
  // Keep the original controls as the single source of availability, state
  // and click behavior. Expose them from the existing overflow menu instead
  // of rendering individual toolbar buttons.
  const topbarActions = [
    ["#herdr-sidechat-open", "旁聊"],
    ["#dev-browser-open", "开发浏览器"],
    ["#lumen-session-btn", "Lumen"],
    ["#galaxia-open", "Galaxia"],
    ["#chief-starmap-open", "星图"],
    ["#chief-drawer-open", "Stella 面板"],
    ["#library-logic", "功能地图"],
    ["#library-git", "Git"],
    ["#library-files", "浏览项目文件", "Ctrl+Shift+E"],
    ["#library-find", "查找对话内容", "Ctrl+F"],
  ];
  for (const [selector] of topbarActions) $(selector)?.classList.add("topbar-overflow-action");
  function overflowItems() {
    return topbarActions.flatMap(([selector, label, shortcut]) => {
      const button = $(selector);
      if (!button || button.hidden || (button.hasAttribute("data-pro-only") && (!isProMode() || container.classList.contains("project-profile-ide-hidden")))) return [];
      const state = button.getAttribute("aria-expanded") === "true" ? "✓" :
        button.dataset.busy === "1" ? "进行中" : shortcut;
      return [menuItem(label, () => button.click(), state, button.disabled)];
    });
  }
  const grip = $("#library-grip");
  const widthMin = LIBRARY_WIDTH_MIN;
  const widthMax = () => Math.max(widthMin, Math.min(LIBRARY_WIDTH_MAX, layout.clientWidth - 360));
  function size() {
    const maxW = widthMax();
    layout.classList.toggle("sidebar-closed",prefs.hidden);
    $("#library-toggle").setAttribute("aria-expanded",String(!prefs.hidden));
    const clamped = prefs.width ? Math.max(widthMin, Math.min(prefs.width, maxW)) : 0;
    if (clamped) layout.style.setProperty("--library-width",clamped+"px");
    else layout.style.removeProperty("--library-width");
    grip.setAttribute("aria-valuemin",String(widthMin));
    grip.setAttribute("aria-valuemax",String(maxW));
    grip.setAttribute("aria-valuenow",String(clamped || sidebar.offsetWidth || 248));
  }
  size();
  new ResizeObserver(size).observe(layout);
  function setWidth(next) {
    prefs.width = next === 0 ? 0 : Math.max(widthMin, Math.min(widthMax(),Math.round(next)));
    size();
  }
  let dragRaf = 0;
  let dragTargetX = 0;
  let dragOriginLeft = 0;
  grip.onpointerdown = e => {
    if (e.button !== 0) return;
    grip.setPointerCapture(e.pointerId);
    dragOriginLeft = sidebar.getBoundingClientRect().left;
    layout.classList.add("is-sizing");
  };
  grip.onpointermove = e => {
    if (!grip.hasPointerCapture(e.pointerId)) return;
    dragTargetX = e.clientX;
    if (!dragRaf) {
      dragRaf = requestAnimationFrame(() => {
        dragRaf = 0;
        setWidth(dragTargetX - dragOriginLeft);
      });
    }
  };
  grip.onlostpointercapture = () => {
    if (dragRaf) {
      cancelAnimationFrame(dragRaf);
      dragRaf = 0;
      setWidth(dragTargetX - dragOriginLeft);
    }
    layout.classList.remove("is-sizing");
    lib.save();
  };
  grip.ondblclick = () => {setWidth(0); lib.save();};
  grip.onkeydown = e => {
    if (!["ArrowRight","ArrowLeft","Home","End","Enter"].includes(e.key)) return;
    e.preventDefault();
    setWidth(e.key === "Enter" ? 0 : e.key === "Home" ? widthMin : e.key === "End" ? widthMax() :
      sidebar.offsetWidth + (e.key === "ArrowLeft" ? -12 : 12));
    lib.save();
  };
  function commit() {lib.save(); refresh();}
  function showSidebar() {prefs.hidden = false; size();}
  function toggle() {
    prefs.hidden = !prefs.hidden;
    size();
    lib.save();
  }
  const sidebarCollapseBtn = $("#sidebar-collapse-btn");
  if (sidebarCollapseBtn) sidebarCollapseBtn.onclick = toggle;
  function view(next,by="all") {
    if (prefs.view !== "activity") previousView = prefs.view;
    prefs.view = next;
    filter = by;
    showSidebar();
    list.scrollTop = 0;
    commit();
  }
  function activity() {view(prefs.view === "activity" ? previousView : "activity");}
  function setPref(key,value) {prefs[key] = value;commit();}
  function topState() {
    const path = currentPath();
    $("#library-logic").hidden = !path;
    $("#library-git").hidden = !path;
    $("#library-files").hidden = !path;
    $("#library-find").hidden = !selected();
    syncProjectFilesRoot(path);
  }
  function paint(data) {
    topState();
    const shown = data.filter(r => !r.archived);
    $("#library-view span").textContent = VIEWS[prefs.view];
    $("#library-view").title = "分组与排序 · " + SORTS[prefs.sort];
    $("#library-filter").setAttribute("aria-pressed",String(filter !== "all"));
    const clear = $("#library-clear");
    clear.hidden = filter === "all";
    clear.innerHTML = FILTERS[filter] + " · " + shown.filter(r => filter === "attention" ? r.attention || r.unread : r[filter]).length + icon("close",13);
    clear.title = "清除筛选";
    $("#library-activity").setAttribute("aria-pressed",String(prefs.view === "activity"));
    $("#library-activity span").textContent = shown.filter(r => r.unread || r.attention || r.busy || r.draft).length || "";
    $("#library-archive span").textContent = data.length - shown.length || "";
  }
  function popup(anchor,title,items,e) {
    const rect = anchor.getBoundingClientRect();
    ctxMenu.open({anchor:e ? ctxMenu.anchorFromEvent(e,anchor) : {x:rect.left,y:rect.bottom+3},header:title,items,highlightEl:anchor});
  }
  function reveal(key,focus=false) {
    const row = rows().find(r => r.key === key);
    const owner = owners.get(key);
    const ids = [owner,key,owners.get(row?.folder),row?.folder || "temp-chat"].filter(Boolean);
    expand(ids);
    const node = [...list.querySelectorAll("[data-library-key]")].find(n => n.dataset.libraryKey === key);
    const item = node?.matches(".chat-line") ? node.querySelector(".conv-row") : node?.querySelector(".folder-open-btn,.folder-toggle");
    if (focus) item?.focus({preventScroll:true});
    item?.scrollIntoView({block:"nearest"});
  }
  function place(key,target,before) {
    lib.place(key,target,before);
    if (target === PINNED && before) prefs.pinsByTime = false;
    view("folders");
    reveal(key);
  }
  function pin(key) {place(key, owners.get(key) === PINNED ? null : PINNED);}
  function create(key) {
    dialogs.edit("新建分区","",name => {
      const id = "section-" + Date.now().toString(36);
      sections.push({id,name,items:[]});
      if (key) place(key,id);
      else {
        view("folders");
        list.querySelector(`[data-fid="${id}"]`)?.scrollIntoView({block:"nearest"});
      }
    },{hint:"对话和文件夹可放在同一分区，原始路径保持不变。"});
  }
  function destination(key) {dialogs.chooseSection(lib,key,place,create);}
  function reorderSection(index,step) {
    const to = index+step;
    if (index <= 0 || to <= 0 || to >= sections.length) return;
    sections.splice(to,0,sections.splice(index,1)[0]);
    commit();
  }
  function sectionMenu(id,node,e) {
    const i = sections.findIndex(part => part.id === id);
    if (i < 0) return false;
    const part = sections[i];
    const items = id === PINNED ? [
      menuItem("手动排序",() => setPref("pinsByTime",false),checked(!prefs.pinsByTime)),
      menuItem("按最近更新排序",() => setPref("pinsByTime",true),checked(prefs.pinsByTime)),
    ] : [
      menuItem("重命名分区",() => dialogs.edit("重命名分区",part.name,name => {part.name = name;commit();})),
      menuItem("上移分区",() => reorderSection(i,-1),"",i === 1),
      menuItem("下移分区",() => reorderSection(i,1),"",i === sections.length-1),
      split,
      menuItem("移除分区", async () => {
        if (part.items.length && !(await showConfirmDialog({
          title: "移除分区",
          message: "移除此分区？其中的对话和文件夹将回到默认位置。",
          confirmLabel: "移除",
          danger: true,
        }))) return;
        lib.removeSection(id);
        commit();
      }),
    ];
    popup(node,part.name,[...items,split,menuItem("新建分区",() => create())],e);
    return true;
  }

  function markRead(data = rows()) {
    for (const r of data) lib.mark(r.key,false);
    commit();
  }
  function mark(r) {lib.mark(r.key,!lib.unread.has(r.key));commit();}
  function restore(data,reopen) {
    notify("");
    for (const r of data) lib.archived.delete(r.key);
    commit();
    if (reopen && data.length) open(data[0].sid,true);
  }
  const showArchive = () => {notify("");dialogs.archive(rows,restore);};
  const locked = r => r.busy || r.waiting || r.draft || r.attention;
  async function archive(data,bulk=false) {
    const keys = new Set(data.map(r => r.key));
    const eligible = () => rows().filter(r => keys.has(r.key) && !r.archived && !locked(r));
    let ready = eligible();
    if (!ready.length) return notify("有未发送的草稿、待处理请求或运行中的任务，暂不归档");
    const skipped = data.length - ready.length;
    if (bulk && !(await showConfirmDialog({
      title: "归档文件夹对话",
      message: `归档 ${ready.length} 个对话？${skipped ? "另有 " + skipped + " 个含草稿或任务的对话会保留。" : ""}可在侧栏底部恢复。`,
      confirmLabel: "归档",
    }))) return;
    ready = eligible();
    if (!ready.length) return;
    const now = Date.now();
    const current = selected();
    for (const r of ready) lib.archived.set(r.key,now);
    if (ready.some(r => r.sid === current)) {
      prefs.last = "";
      onArchive(current);
    }
    commit();
    notify(`已归档 ${ready.length} 个对话`,() => restore(ready,false));
  }
  async function copy(value,label) {
    if (!value) return notify("当前会话没有可复制的" + label);
    try { await api.copyText(value);notify("已复制" + label); }
    catch { notify("复制失败，请检查剪贴板权限"); }
  }
  const copyPath = () => copy(currentPath(),"工作目录");
  const copyFile = () => copy(active()?.path,"记录路径");
  function placementMenu(key,isChat) {
    const owner = owners.get(key);
    return [
      menuItem(owner === PINNED ? "取消置顶" : "置顶",() => pin(key),isChat ? "Ctrl+Alt+P" : ""),
      menuItem("移至分区…",() => destination(key)),
      ...(owner && owner !== PINNED ? [menuItem("移回默认位置",() => place(key,null))] : []),
    ];
  }
  function renameChat(row) {
    dialogs.edit("重命名对话",row.session.title,next => {
      if (next !== row.session.title) rename(row,next);
    });
  }
  function chatItems(row,full=true) {
    const {key,session:s,sid} = row;
    const nativeId = s.agent_session_id || s.session_id || sid;
    return [
      ...placementMenu(key,true),
      menuItem("重命名",() => renameChat(row),"Ctrl+Alt+R"),
      menuItem(row.unread ? "标为已读" : "标为未读",() => mark(row),"Ctrl+Shift+U"),
      menuItem("归档对话",() => archive([row]),"Ctrl+Shift+A",locked(row)),
      split,
      ...(s.agent === "codex" && (s.session_id || s.agent_session_id) && !nativeId.startsWith("hub-") ?
        [menuItem("创建 Codex 分支…",() => dialogs.edit("创建 Codex 分支",("分支 · "+s.title).slice(0,200),
          title => fork(row,title),{hint:"在本机 Codex 保存独立分支，沿用原历史。不会发送消息。"}))] : []),
      menuItem(row.folder ? "在同一文件夹新建对话" : "新建临时聊天",() => openNew(row.folder)),
      ...(row.folder ? [menuItem("浏览项目文件",() => openProjectFiles(s.cwd)),
        menuItem("复制文件夹路径",() => copy(s.cwd,"工作目录"))] : []),
      ...(row.sources?.length ? [menuItem("查看历史原文",() => controls.openReader(row))] : []),
      menuItem("复制会话 ID",() => copy(nativeId,"会话 ID")),
      ...(row.path ? [menuItem("复制记录路径",() => copy(row.path,"记录路径"))] : []),
      ...(full && !locked(row) ? [split,{...menuItem(sid.startsWith("past:") || s.agent === "native" ? "删除对话记录" : "移除会话入口",() => remove(row)),danger:true}] : []),
    ];
  }
  function folderItems(folder) {
    const {id,name} = folder;
    const data = () => rows().filter(r => r.folder === id && !r.archived);
    return [...placementMenu(id,false),
      menuItem("重命名文件夹显示名称",() => dialogs.edit("文件夹显示名称",name,next => {
        if (next) lib.names.set(id,next);
        else lib.names.delete(id);
        commit();
      },{hint:"仅影响面板中的显示。留空恢复原名。",allowEmpty:true})),
      menuItem("全部标为已读",() => markRead(data()),"",!data().some(r => r.unread)),
      menuItem("归档此文件夹的对话…",() => archive(data(),true),"",!data().length),split];
  }

  function locate(key) {
    const row = rows().find(r => r.key === key);
    const part = sections.find(s => s.id === owners.get(key));
    if (part) return {part, keys:part.items};
    if (row) return {prop:"chats",keys:lib.sortRows(rows().filter(r => !owners.has(r.key))).map(r => r.key),folder:row.folder};
    return {prop:"folders",keys:folders().filter(f => !owners.has(f.id)).map(f => f.id)};
  }
  function reorder(key,other,after) {
    const from = locate(key), to = locate(other);
    const before = after ? to.keys[to.keys.indexOf(other)+1] : other;
    if (before === key || key === other) return;
    if (to.part) {
      if (to.part.id === PINNED) prefs.pinsByTime = false;
      lib.place(key,to.part.id,before);
    } else {
      if (key.startsWith("cwd:") !== other.startsWith("cwd:")) return;
      if (to.prop === "chats" && rows().find(r => r.key === key)?.folder !== to.folder) {
        notify("跨文件夹整理请使用分区，原对话的工作目录会保留");
        return;
      }
      if (from.part) lib.place(key,null);
      if (to.prop === "chats") prefs.sort = "manual";
      prefs[to.prop] = moveItem([...new Set([...to.keys,...prefs[to.prop]])],key,before);
    }
    commit();
    reveal(key,true);
  }
  let dragKey;
  const dropStyle = () => list.querySelectorAll(".drop-before,.drop-after,.drop-into").forEach(n => n.classList.remove("drop-before","drop-after","drop-into"));
  function dropTarget(e) {
    if (!dragKey || prefs.view !== "folders") return null;
    const section = e.target.closest(".library-section");
    const item = e.target.closest("[data-library-key]");
    if (section && (!item || !section.contains(item))) return {node:section,part:section.dataset.fid};
    if (!item || item.dataset.libraryKey === dragKey) return null;
    const key = item.dataset.libraryKey;
    if (!owners.has(key) && key.startsWith("cwd:") !== dragKey.startsWith("cwd:")) {
      if (section) return {node:section,part:section.dataset.fid};
      return null;
    }
    const rect = item.getBoundingClientRect();
    return {node:item, key, after:e.clientY > rect.top + rect.height/2};
  }
  list.addEventListener("dragstart",e => {
    const header = e.target.closest(".folder-header[draggable='true']");
    const node = header ? header.closest("[data-library-key]") : e.target.closest("[data-library-key]:not(.folder-group)");
    if (!node || prefs.view !== "folders") {e.preventDefault();return;}
    dragKey = node.dataset.libraryKey;
    e.dataTransfer.effectAllowed = "move";
    e.dataTransfer.setData("application/x-panel-item",dragKey);
    if (header && typeof e.dataTransfer.setDragImage === "function") {
      e.dataTransfer.setDragImage(header, 16, Math.round(header.offsetHeight / 2));
    }
    list.classList.add("library-dragging");
  });
  list.addEventListener("dragover",e => {
    const target = dropTarget(e);
    dropStyle();
    if (!target) return;
    e.preventDefault();
    e.dataTransfer.dropEffect = "move";
    target.node.classList.add(target.part ? "drop-into" : target.after ? "drop-after" : "drop-before");
  });
  function endDrag() {
    dragKey = null;
    dropStyle();
    list.classList.remove("library-dragging");
  }
  list.addEventListener("dragend",endDrag);
  list.addEventListener("drop",e => {
    const target = dropTarget(e);
    if (!target) return;
    e.preventDefault();
    const key = dragKey;
    endDrag();
    if (target.part) place(key,target.part);
    else reorder(key,target.key,target.after);
  });
  list.addEventListener("keydown",e => {
    if (e.ctrlKey || e.metaKey || e.isComposing || e.defaultPrevented || !["ArrowDown","ArrowUp","Home","End","ArrowRight","ArrowLeft"].includes(e.key)) return;
    // Alt+Left/Right belongs to the global conversation-history shortcuts.
    // Do not consume it as local folder-tree navigation.
    if (e.altKey && (e.key === "ArrowLeft" || e.key === "ArrowRight")) return;
    const focused = e.target.closest(".conv-row,.folder-open-btn,.folder-toggle");
    if (!focused) return;
    e.preventDefault();
    const nodes = [...list.querySelectorAll(".conv-row,.folder-open-btn,.folder-toggle")].filter(n => n.offsetHeight);
    const i = nodes.indexOf(focused);
    if (e.key === "ArrowLeft" || e.key === "ArrowRight") {
      const head = focused.matches(".folder-open-btn,.folder-toggle");
      const left = e.key === "ArrowLeft";
      const toggler = head ? (focused.closest(".folder-header")?.querySelector("[data-toggle-folder]") || focused) : focused;
      if (head && (toggler.getAttribute("aria-expanded") === "true") === left) toggler.click();
      else if (left) focused.parentElement.closest(".folder-items")?.previousElementSibling?.querySelector(".folder-open-btn,.folder-toggle")?.focus();
      else nodes[i+1]?.focus();
      return;
    }
    const dir = e.key === "ArrowDown" ? 1 : -1;
    if (e.altKey && prefs.view === "folders") {
      const item = focused.closest("[data-library-key]");
      if (!item) return;
      const peers = [...item.parentElement.children].filter(n => n.dataset.libraryKey);
      const next = peers[peers.indexOf(item)+dir];
      if (next) reorder(item.dataset.libraryKey,next.dataset.libraryKey,dir > 0);
      return;
    }
    nodes[e.key === "Home" ? 0 : e.key === "End" ? nodes.length-1 : i+dir]?.focus();
  });

  function revealFolder(f) {
    view("folders");
    reveal(f.id,true);
  }
  function organize(node) {
    popup(node,"整理侧栏",[
      menuItem("切换文件夹",projects,"Ctrl+Alt+Shift+O"),
      menuItem("新建分区",() => create()),
      menuItem("全部标为已读",() => markRead(),"Shift+Esc"),
      menuItem("归档管理",showArchive),
      menuItem("恢复默认宽度",() => {setWidth(0);lib.save();}),
      menuItem("隐藏侧栏",toggle,"Ctrl+B"),
      menuItem("键盘快捷键",() => navigation.help(),"Ctrl+/"),
    ]);
  }
  const navigation = installLibraryNavigation({
    container,list,lib,active,selected,rows,folders,controls,isVisible,open,openNew,addFolder,currentPath,
    markRead,mark,pin,renameChat,archive,showArchive,activity,toggle,copyPath,copyFile,notify,
    showHelp:dialogs.shortcuts,revealFolder,create:() => create(),view,projects,settings,effort,
    beforeOpen:r => {
      if (filter !== "all" || (prefs.view === "activity" && !r.busy && !r.draft && !r.attention)) view("folders");
    },
  });
  $("#library-view").onclick = e => popup(e.currentTarget,"分组与排序",[
    ...Object.entries(VIEWS).map(([k,v]) => menuItem(v,() => view(k),checked(prefs.view === k))),split,
    ...Object.entries(SORTS).map(([k,v]) => menuItem(v,() => setPref("sort",k),checked(prefs.sort === k))),split,
    menuItem("新建分区",() => create()),
  ]);
  $("#library-filter").onclick = e => popup(e.currentTarget,"筛选对话",[
    ...Object.entries(FILTERS).map(([k,v]) => menuItem(v,() => view(prefs.view === "activity" ? previousView : prefs.view,k),checked(filter === k))),
    split,...[6,12,30,0].map(n => menuItem(n ? "每组显示 "+n+" 个" : "显示每组全部对话",() => setPref("limit",n),checked(prefs.limit === n))),
  ]);
  $("#library-clear").onclick = () => view(prefs.view);
  $("#library-activity").onclick = activity;
  $("#library-archive").onclick = showArchive;
  $("#library-organize").onclick = e => organize(e.currentTarget);
  $("#library-toggle").onclick = toggle;
  $("#library-logic").onclick = () => openLogic(currentPath());
  $("#library-git").onclick = () => openGit(currentPath());
  $("#library-files").onclick = () => {if (currentPath()) openProjectFiles(currentPath());};
  $("#library-find").onclick = () => controls.openFind();
  const moreBtn = $("#library-more");
  if (moreBtn) moreBtn.onclick = e => {
    const row = active();
    const items = row ? [...chatItems(row,false),
      menuItem("会话信息",controls.openInfo),split] : [];
    popup(e.currentTarget,row?.session.title || "工作区",[
      ...items,menuItem("查找会话",() => controls.openSearch(),"Ctrl+Shift+F"),
      menuItem("键盘快捷键",navigation.help,"Ctrl+/"),
    ]);
  };
  return {paint,topState,notify,chatItems,folderItems,sectionMenu,popup,reveal,migrate:navigation.migrate,
    overflowItems,
    filter:() => filter, visit:navigation.visit, quickEntries:navigation.quickEntries,
    beforeOpen:navigation.beforeOpen,help:navigation.help,showArchive,
    pin:() => {const r = active();if (r) pin(r.key);},
    rename:() => {const r = active();if (r) renameChat(r);},
    archive:() => {const r = active();if (r) archive([r]);},
  };
}
