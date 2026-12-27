import {escapeHtml as esc} from "../store.js";
import {icon, iconButton} from "./library-groups.js";
import {PINNED} from "./chat-library.js";
import {showConfirmDialog} from "../ui-utils.js";

export function libraryDialogs(container) {
  const dialog = document.createElement("dialog");
  dialog.id = "library-dialog";
  dialog.className = "herdr-dialog";
  dialog.setAttribute("aria-labelledby","library-dialog-title");
  const toast = document.createElement("div");
  toast.className = "library-toast";
  toast.setAttribute("role","status");
  toast.hidden = true;
  container.append(dialog,toast);
  dialog.addEventListener("click",e => {
    if (e.target !== dialog) return;
    const rect = dialog.getBoundingClientRect();
    if (e.clientX < rect.left || e.clientX > rect.right || e.clientY < rect.top || e.clientY > rect.bottom) dialog.close();
  });
  let timeout;
  function notify(message, undo, action = "撤销") {
    clearTimeout(timeout);
    if (!message) {toast.hidden = true;toast.replaceChildren();return;}
    toast.hidden = false;
    toast.innerHTML = `<span>${esc(message)}</span>${undo ? `<button type="button" data-undo>${esc(action)}</button>` : ""}${iconButton("", "关闭", "close")}`;
    const hide = () => { toast.hidden = true; };
    toast.querySelector(".library-icon").onclick = hide;
    if (undo) toast.querySelector("[data-undo]").onclick = () => {hide(); undo();};
    timeout = setTimeout(hide,undo ? 8000 : 3500);
  }
  function show(title,body) {
    dialog.innerHTML = `<header><strong id="library-dialog-title">${esc(title)}</strong>${iconButton("dismiss","关闭","close")}</header><section>${body}</section>`;
    dialog.querySelector("#library-dismiss").onclick = () => dialog.close();
    if (!dialog.open) dialog.showModal();
    return dialog.querySelector("section");
  }
  function edit(title,value,onSave,{hint="",allowEmpty=false} = {}) {
    const form = show(title,`<form>
      <input type="text" aria-label="${esc(title)}" maxlength="200" autocomplete="off" ${allowEmpty ? "" : "required"} autofocus />
      <div class="herdr-search-summary">${esc(hint)}</div>
      <div class="library-dialog-actions"><button type="button" class="btn btn-sm">取消</button><button type="submit" class="btn btn-primary btn-sm">保存</button></div>
    </form>`).querySelector("form");
    const input = form.querySelector("input");
    input.value = value;
    input.focus();
    input.select();
    input.oninput = () => input.setCustomValidity("");
    form.querySelector("button").onclick = () => dialog.close();
    form.onsubmit = e => {
      e.preventDefault();
      const next = input.value.trim();
      if (!next && !allowEmpty) {
        input.setCustomValidity("请输入名称");
        input.reportValidity();
        return;
      }
      dialog.close();
      onSave(next);
    };
  }
  function chooseSection(lib,key,place,create) {
    const options = [{name:"默认位置",id:null}, ...lib.sections];
    const owner = lib.owners.get(key) || null;
    const el = show("移至分区",`<div class="library-picker">${options.map(({name,id},i) =>
      `<button type="button" data-destination="${i}">${icon(id === PINNED ? "pin" : id ? "section" : "folder")}<span>${esc(name)}</span>${id === owner ? icon("check") : ""}</button>`
    ).join("")}<button type="button" data-create>${icon("plus")}新建分区</button></div>`);
    el.onclick = e => {
      const choice = e.target.closest("[data-destination]");
      if (choice) {
        dialog.close();
        const target = options[choice.dataset.destination].id;
        if (owner !== target) place(key,target);
      } else if (e.target.closest("[data-create]")) create(key);
    };
  }
  function shortcuts(commands) {
    const el = show("键盘快捷键",`<div class="library-keys">${commands.map(({label,shortcut}) =>
      `<div><span>${esc(label)}</span><kbd>${esc(shortcut)}</kbd></div>`).join("")}</div>`);
    el.scrollTop = 0;
  }
  function archive(rows,restore) {
    const el = show("已归档的对话",`<input type="search" placeholder="按标题、代理或文件夹查找" aria-label="查找归档" autofocus />
      <div class="library-archive-head"><span class="herdr-search-summary" role="status"></span><button type="button" class="btn btn-sm" data-restore-all>恢复全部</button></div>
      <div class="library-archive-list"></div>`);
    const q = el.querySelector("input");
    const list = el.querySelector(".library-archive-list");
    const all = el.querySelector("[data-restore-all]");
    let matches;
    function refresh() {
      const terms = q.value.toLowerCase().trim().split(/\s+/);
      matches = rows().filter(r => r.archived && terms.every(t => r.index.includes(t))).sort((a,b) => b.archived-a.archived);
      el.querySelector("[role=status]").textContent = matches.length ? `${matches.length} 个会话 · 保留原始记录` : (q.value ? "没有匹配的归档" : "暂无归档");
      all.hidden = !matches.length;
      all.textContent = q.value.trim() ? "恢复匹配项" : "恢复全部";
      list.innerHTML = matches.map((r,i) => `<div><div title="${esc(r.session.cwd || "")}"><strong>${esc(r.session.title)}</strong>
        <small>${esc([r.session.agent,r.project,new Date(r.archived).toLocaleDateString()].filter(Boolean).join(" · "))}</small></div>
        <button type="button" class="btn btn-sm" data-restore="${i}">恢复</button>
        <button type="button" class="btn btn-sm" data-reopen="${i}">恢复并打开</button></div>`).join("");
    }
    list.onclick = e => {
      const btn = e.target.closest("button");
      if (!btn) return;
      const reopen = btn.hasAttribute("data-reopen");
      if (reopen) dialog.close();
      restore([matches[btn.dataset.restore ?? btn.dataset.reopen]],reopen);
      if (!reopen) refresh();
    };
    all.onclick = async () => {
      const pending = [...matches];
      if (pending.length > 1 && !(await showConfirmDialog({
        title: "恢复归档对话",
        message: `将 ${pending.length} 个会话恢复到原来的位置？`,
        confirmLabel: "恢复",
      }))) return;
      restore(pending,false);
      refresh();
    };
    q.oninput = refresh;
    q.onkeydown = e => {
      if (e.key === "Escape" && !e.isComposing && e.keyCode !== 229) {e.preventDefault();dialog.close();}
    };
    refresh();
    q.focus();
  }
  function projects(folders,rows,openFolder,newChat,addFolder) {
    const body = show("切换文件夹",`<input type="search" autofocus placeholder="按名称或路径搜索" aria-label="查找文件夹" />
      <div class="library-archive-head"><span class="herdr-search-summary"></span><button type="button" data-add class="btn btn-sm">添加文件夹</button></div>
      <div class="library-projects"></div><span class="library-project-status" role="status" aria-atomic="true"></span>`);
    const input = body.querySelector("input");
    const list = body.querySelector(".library-projects");
    const summary = body.querySelector(".herdr-search-summary");
    const selectionStatus = body.querySelector(".library-project-status");
    let matches=[],index=0;
    function announceSelection() {
      const current = matches[index];
      selectionStatus.textContent = current
        ? `${matches.length} 个文件夹 · 当前选择 ${current.name} · ${current.path}`
        : "没有匹配的文件夹";
    }
    function filter() {
      const terms = input.value.trim().toLowerCase().split(/\s+/);
      matches=folders.filter(f => terms.every(term => (f.name+" "+f.path).toLowerCase().includes(term)));
      index=0;
      summary.textContent = matches.length ? matches.length+" 个文件夹" : "没有匹配的文件夹";
      announceSelection();
      list.innerHTML = matches.map((f,i) => `<div class="${i ? "" : "is-current"}"><button type="button" data-project="${i}"${i === index ? ' aria-current="true"' : ""}>
        <strong>${esc(f.name)}</strong><small>${esc(f.path)}</small></button>
        <span>${rows.filter(r => !r.archived && r.folder === f.id).length} 个对话</span>
        <button type="button" data-compose="${i}">新建对话</button></div>`).join("");
    }
    function choose(f,create) {
      if (!f) return;
      dialog.close();
      if (create) newChat(f.id);
      else openFolder(f);
    }
    list.onclick = e => {
      const btn = e.target.closest("button");
      if (btn) choose(matches[btn.dataset.project ?? btn.dataset.compose],btn.hasAttribute("data-compose"));
    };
    body.querySelector("[data-add]").onclick = () => {dialog.close();addFolder();};
    input.oninput = filter;
    input.onkeydown = e => {
      if (e.isComposing || e.keyCode === 229) return;
      if (e.key === "Escape") {e.preventDefault();dialog.close();return;}
      if (!matches.length) return;
      if (e.key === "Enter") {e.preventDefault();choose(matches[index],e.shiftKey);return;}
      if (!["ArrowUp","ArrowDown"].includes(e.key)) return;
      e.preventDefault();
      list.children[index].classList.remove("is-current");
      list.children[index].querySelector("[data-project]").removeAttribute("aria-current");
      index=(index+(e.key==="ArrowDown"?1:-1)+matches.length)%matches.length;
      list.children[index].classList.add("is-current");
      list.children[index].querySelector("[data-project]").setAttribute("aria-current","true");
      announceSelection();
      list.children[index].scrollIntoView({block:"nearest"});
    };
    filter();
    input.focus();
  }
  return {edit,chooseSection,shortcuts,notify,archive,projects};
}
