import {PINNED} from "./chat-library.js";
import {openProjectFiles} from "./project-files.js";

const command = (label,shortcut,run) => ({label,shortcut,run});

export function installLibraryNavigation({container,list,lib,active,selected,rows,folders,controls,isVisible,
  open,openNew,addFolder,currentPath,markRead,mark,pin,renameChat,archive,showArchive,activity,toggle,
  copyPath,copyFile,notify,showHelp,revealFolder,create,view,beforeOpen,projects,discuss,settings,effort}) {
  const back = container.querySelector("#library-back");
  const forward = container.querySelector("#library-forward");
  let history = [], cursor = -1, moving = false;
  function update() {
    back.disabled = cursor <= 0;
    forward.disabled = cursor < 0 || cursor === history.length - 1;
  }
  update();
  function visit(key) {
    if (!moving && key && history[cursor] !== key) {
      history = [...history.slice(0,cursor+1),key].slice(-80);
      cursor = history.length-1;
    }
    update();
  }
  function navigate(step) {
    const map = new Map(rows().filter(r => !r.archived).map(r => [r.key,r]));
    for (let i=cursor+step; i>=0 && i<history.length; i+=step) {
      const r = map.get(history[i]);
      if (!r || r.sid === selected()) continue;
      cursor = i;
      moving = true;
      try { open(r.sid,true); } finally {moving = false;}
      update();
      return;
    }
    if (step < 0) back.disabled = true;
    else forward.disabled = true;
  }
  back.onclick = () => navigate(-1);
  forward.onclick = () => navigate(1);
  function visibleSids() {
    return [...list.querySelectorAll(".conv-row")].filter(n => n.offsetHeight || lib.prefs.hidden && !n.closest(".is-collapsed"))
      .map(n => n.dataset.sid || n.dataset.past || n.dataset.term).filter(Boolean);
  }
  function cycle(step,attention=false) {
    const available = rows().filter(r => !r.archived && (!attention || r.attention || r.unread));
    const ids = attention ? available.sort((a,b) => Number(b.attention)-Number(a.attention)).map(r => r.sid)
      : [...new Set([...visibleSids(), ...available.map(r => r.sid)])];
    if (!ids.length) return notify(attention ? "暂无待处理或未读对话" : "暂无可切换的对话");
    const index = ids.indexOf(selected());
    open(ids[index < 0 ? (step > 0 ? 0 : ids.length-1) : (index+step+ids.length)%ids.length],true);
  }
  function withChat(action) {
    return () => {
      const row = active();
      if (row) action(row);
      else notify("请先打开一个对话");
    };
  }
  function help() {
    showHelp([
      command("快速搜索","Ctrl+K"),command("命令菜单","Ctrl+Shift+P"),
      command("查找会话","Ctrl+Shift+F"),command("查找当前对话","Ctrl+F"),
      command("上一处 / 下一处匹配","Ctrl+Shift+G / Ctrl+G"),
      ...commands.filter(c => c.shortcut),
      command("侧栏中的第 1–9 个会话","Ctrl+1–9"),command("最近访问的会话","Ctrl+Alt+1–6"),
      command("调整同组顺序","Alt+↑ / ↓"),command("访问会话菜单","Shift+F10"),
      command("恢复当前对话上次的提示词","输入框为空时按 ↑"),
    ]);
  }
  const commands = [
    command("新建对话","Ctrl+N",() => openNew()),
    command("新建临时聊天","Ctrl+Alt+O",() => openNew(null)),
    command("添加文件夹","Ctrl+O",addFolder),
    command("切换文件夹","Ctrl+Alt+Shift+O",projects),
    command("并排新对话","Ctrl+Alt+S",withChat(discuss)),
    command("选择思考强度","Ctrl+Shift+M",effort),
    command("打开设置","Ctrl+,",settings),
    command("切换侧栏","Ctrl+B",toggle),
    command("后退","Ctrl+[",() => navigate(-1)),command("前进","Ctrl+]",() => navigate(1)),
    command("下一个对话","Ctrl+Tab",() => cycle(1)),command("上一个对话","Ctrl+Shift+Tab",() => cycle(-1)),
    command("浏览项目文件","Ctrl+Shift+E",() => currentPath() ? openProjectFiles(currentPath()) : notify("请先选择文件夹")),
    command("置顶或取消置顶","Ctrl+Alt+P",withChat(r => pin(r.key))),
    command("重命名对话","Ctrl+Alt+R",withChat(renameChat)),
    command("标为未读或已读","Ctrl+Shift+U",withChat(mark)),
    command("归档对话","Ctrl+Shift+A",withChat(r => archive([r]))),
    command("动态","Ctrl+Alt+U",activity),
    command("下一个待处理对话","Ctrl+Alt+A",() => cycle(1,true)),
    command("全部标为已读","Shift+Esc",() => markRead()),
    command("复制工作目录","Ctrl+Shift+C",copyPath),
    command("复制会话记录路径","Ctrl+Alt+Shift+C",copyFile),
    command("键盘快捷键","Ctrl+/",help),
    command("搜索会话与正文","",() => controls.openSearch()),
    command("查看归档","",showArchive),command("新建分区","",create),
    command("按文件夹分组","",() => view("folders")),command("最近对话","",() => view("recent")),
    command("显示未读对话","",() => view("folders","unread")),
    command("显示草稿","",() => view("folders","draft")),
    command("显示进行中的对话","",() => view("folders","busy")),
  ];
  const lookup = new Map(commands.filter(c => c.shortcut).map(c => [c.shortcut.toLowerCase(),c.run]));
  for (const [key,other] of Object.entries({"ctrl+shift+o":"ctrl+n","ctrl+shift+s":"ctrl+b","ctrl+pageup":"ctrl+shift+tab",
    "ctrl+pagedown":"ctrl+tab","alt+arrowleft":"ctrl+[","alt+arrowright":"ctrl+]"})) lookup.set(key,lookup.get(other));
  const blocked = () => !isVisible() || document.querySelector('dialog[open],.hub-search-backdrop:not(.is-hidden),.hub-modal-backdrop:not(.is-hidden),.hub-ctx-menu');
  document.addEventListener("keydown",e => {
    if (e.defaultPrevented || e.isComposing || e.keyCode === 229 || !(e.ctrlKey || e.metaKey || e.altKey || e.shiftKey && e.key === "Escape") || blocked()) return;
    const key = (e.ctrlKey || e.metaKey ? "ctrl+" : "") + (e.altKey ? "alt+" : "") + (e.shiftKey ? "shift+" : "") + (e.key === "Escape" ? "esc" : e.key.toLowerCase());
    if (key === "ctrl+shift+c" && (window.getSelection()?.toString() || e.target.selectionStart < e.target.selectionEnd)) return;
    let run = lookup.get(key);
    if (/^ctrl\+[1-9]$/.test(key)) run = () => {
      const sid = visibleSids()[Number(e.key)-1];
      if (sid) open(sid,true);
    };
    if (/^ctrl\+alt\+[1-6]$/.test(key)) run = () => {
      const recent = lib.prefs.recent.filter(k => k !== lib.prefs.last);
      const byKey = new Map(rows().filter(r => !r.archived).map(r => [r.key,r]));
      const row = recent.map(k => byKey.get(k)).filter(Boolean)[Number(e.key)-1];
      if (row) open(row.sid,true);
    };
    if (!run) return;
    e.preventDefault();
    if (!e.repeat || ["ctrl+tab","ctrl+shift+tab","ctrl+pageup","ctrl+pagedown"].includes(key)) run();
  });
  container.addEventListener("mouseup",e => {
    if (![3,4].includes(e.button) || blocked()) return;
    e.preventDefault();
    navigate(e.button === 3 ? -1 : 1);
  });
  function quickEntries(query) {
    const only = query.startsWith(">");
    const q = (only ? query.slice(1) : query).trim().toLowerCase();
    const terms = q.split(/\s+/);
    const matches = text => terms.every(term => text.toLowerCase().includes(term));
    const actions = commands.filter(c => matches(c.label+" "+c.shortcut)).map(c => ({
      kind:"命令",title:c.label,sub:c.shortcut || "工作区",run:c.run,
    }));
    if (only) return actions;
    const projects = folders().filter(f => matches(f.name+" "+f.path))
      .map(f => ({kind:"文件夹",title:f.name,sub:f.path,run:() => revealFolder(f)}));
    const recent = new Map(lib.prefs.recent.map((k,i) => [k,i]));
    const chats = rows().filter(r => !r.archived && matches(r.index));
    if (!q) chats.sort((a,b) => (recent.get(a.key) ?? 99)-(recent.get(b.key) ?? 99));
    else chats.sort((a,b) => Number(b.session.title.toLowerCase().includes(q))-Number(a.session.title.toLowerCase().includes(q)));
    const results = chats.slice(0,q ? 36 : 7).map(r => ({
      kind:lib.owners.get(r.key) === PINNED ? "置顶对话" : "对话",title:r.session.title,
      sub:[r.unread && "未读",r.busy && "进行中",r.session.agent,r.project,r.session.branch,r.time && new Date(r.time).toLocaleString()].filter(Boolean).join(" · "),
      run:() => open(r.sid,true),
    }));
    return q ? [...projects.slice(0,5),...results,...actions,
      {kind:"搜索",title:"在对话正文中查找",sub:query,run:() => controls.openSearch(query)}] :
      [...results,...actions.slice(0,3),...projects.slice(0,2)];
  }
  function migrate(from,to) {history=history.map(k => k === from ? to : k);}
  return {visit,quickEntries,help,beforeOpen,migrate};
}
