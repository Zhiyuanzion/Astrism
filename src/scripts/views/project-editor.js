import { api } from "../api.js";
import { showConfirmDialog } from "../ui-utils.js";
import { localFilePath, relativeProjectFile } from "./file-preview.js";

// EditorState and source stay in memory. Closed panels keep dirty buffers only.
const drafts = new Map();
const scope = root => /^[a-z]:|^\\\\/i.test(root) ? root.toLowerCase() : root;
const keyOf = (root, path) => JSON.stringify([scope(root),scope(root+"/"+path)]);
const errorText = error => String(error?.message || error);
const lines = text => text.replace(/\r\n?/g,"\n");
export const projectDrafts = root => [...drafts.values()].filter(doc => scope(doc.root) === scope(root)).map(doc=>doc.path);

let dirtyQueue = Promise.resolve();
function mark(doc) {
  const previous = drafts.size;
  const dirty = !!doc.pending || !doc.state.doc.eq(doc.saved);
  if (dirty === drafts.has(doc.key)) return;
  if (dirty) drafts.set(doc.key,doc);
  else drafts.delete(doc.key);
  if (Boolean(previous) !== Boolean(drafts.size)) {
    const any = !!drafts.size;
    dirtyQueue = dirtyQueue.then(() => api.projectEditorDirty(any)).catch(console.error);
  }
  window.dispatchEvent(new CustomEvent("astrism:project-drafts",{detail:{root:doc.root}}));
}
window.addEventListener("beforeunload", e => {
  if (drafts.size) { e.preventDefault(); e.returnValue = ""; }
});

async function save(doc) {
  if (doc.pending) return doc.pending;
  const content = doc.state.doc;
  if (content.eq(doc.saved)) return;
  doc.pending = (async () => {
    const result = await api.projectFilesSave({
      token: await doc.authorize(doc.root), relative:doc.path, expectedPath:doc.file.path,
      revision:doc.file.revision, text:content.toString(),
    });
    Object.assign(doc.file,result);
    doc.saved = content;
    doc.error = "";
    window.dispatchEvent(new CustomEvent("astrism:project-written",{detail:{root:doc.root,path:doc.path}}));
    doc.savedView?.(doc.file);
  })();
  doc.refresh?.();
  try { await doc.pending; }
  catch(error) { doc.error = errorText(error); throw error; }
  finally { doc.pending = null; mark(doc); doc.refresh?.(); }
}

export async function saveBeforeTask(cwd, task) {
  const root = localFilePath(cwd);
  const pending = projectDrafts(root);
  if (!pending.length) return true;
  const ok = await showConfirmDialog({title:task+"前保存更改",message:pending.join("\n"),confirmLabel:"保存并"+task});
  if (!ok) return false;
  for (const path of pending) {
    const doc = drafts.get(keyOf(root,path));
    if (doc) await save(doc);
  }
  if (projectDrafts(root).length) throw Error("保存期间出现新更改，请确认后再启动任务。");
  return true;
}

function language(cm,path) {
  const ext = path.split(".").pop().toLowerCase();
  if (/^(?:[cm]?[jt]s|[jt]sx)$/.test(ext)) {
    return cm.javascript({typescript:ext.includes("t"),jsx:ext.endsWith("x")});
  }
  const name = ({py:"python",pyi:"python",rs:"rust",go:"go",c:"cpp",h:"cpp",cc:"cpp",cpp:"cpp",
    cxx:"cpp",hpp:"cpp",html:"html",htm:"html",css:"css",json:"json",yaml:"yaml",yml:"yaml",md:"markdown"})[ext];
  return typeof name === "string" ? cm[name]() : [];
}

function openDocument(cm,root,path,file,authorize) {
  const doc = {root,path,file,authorize,key:keyOf(root,path)};
  const shortcut = (key,action) => ({key,run:()=>{doc.action?.(action);return true;}});
  doc.state = cm.EditorState.create({
    doc:lines(file.text),
    extensions:[
      cm.lineNumbers(),cm.highlightActiveLineGutter(),cm.highlightSpecialChars(),cm.history(),
      cm.foldGutter(),cm.drawSelection(),cm.dropCursor(),cm.rectangularSelection(),cm.indentOnInput(),
      cm.syntaxHighlighting(cm.classHighlighter),cm.bracketMatching(),cm.closeBrackets(),
      cm.autocompletion(),cm.highlightActiveLine(),cm.search({top:true}),cm.highlightSelectionMatches(),
      cm.EditorView.contentAttributes.of({"aria-label":path,spellcheck:"false"}),
      cm.keymap.of([
        shortcut("Mod-s","save"),shortcut("F12","definition"),shortcut("Shift-F12","references"),
        shortcut("Mod-Shift-o","document_symbols"),shortcut("Alt-ArrowLeft","back"),
        cm.indentWithTab,...cm.closeBracketsKeymap,...cm.defaultKeymap,...cm.historyKeymap,
        ...cm.searchKeymap,...cm.foldKeymap,...cm.completionKeymap,
      ]),
      language(cm,path),
      cm.EditorView.updateListener.of(update => {
        doc.state = update.state;
        if (update.docChanged) { doc.error = ""; mark(doc); }
        if (update.docChanged || update.selectionSet) doc.refresh?.();
      }),
    ],
  });
  doc.saved = doc.state.doc;
  return doc;
}

export function createSourceEditor({root,area,authorize,jump,external,compare,setup,saved}) {
  const el = document.createElement("div");
  el.hidden = true;
  el.className = "project-editor";
  el.innerHTML = `<div class="source-actions" role="toolbar" aria-label="源码编辑">
    <button data-do="save" title="保存 (Ctrl+S)">保存</button>
    <button data-do="compare" title="比较磁盘文件与当前缓冲区">对比磁盘</button>
    <button data-do="search" title="查找和替换 (Ctrl+F)">查找</button>
    <button data-do="line" title="转到行 (Ctrl+G)">转到行</button>
    <button data-do="back" title="返回 (Alt+←)">返回</button>
    <button data-do="definition" title="转到定义 (F12)">定义</button>
    <button data-do="references" title="查找引用 (Shift+F12)">引用</button>
    <button data-do="hover" title="查看类型或文档">类型</button>
    <button data-do="document_symbols" title="文件符号 (Ctrl+Shift+O)">符号</button>
    <button data-do="setup" title="配置语言服务器">LSP</button>
  </div>
  <div class="source-container"></div>
  <div class="source-results" hidden><button data-do="dismiss" aria-label="关闭结果">×</button><div></div></div>
  <div class="source-foot"><span role="status"></span><span data-cursor></span></div>`;
  area.after(el);
  const q = selector => el.querySelector(selector);
  const host = q(".source-container"), status = q("[role=status]"), result = q(".source-results"), list = result.lastElementChild;
  const docs = new Map(), trail = [];
  let view, current, cm, sequence = 0, query = 0, note = "";
  const docFor = path => drafts.get(keyOf(root,path)) || docs.get(keyOf(root,path));
  function position() {
    const head = view.state.selection.main.head, line = view.state.doc.lineAt(head);
    return {path:current.path,line:line.number,column:head-line.from+1};
  }
  function refresh() {
    if (!view) return;
    const doc = current, pos = position();
    const dirty = !doc.saved.eq(doc.state.doc);
    q("[data-do=save]").disabled = !!doc.pending || !dirty;
    q("[data-do=back]").disabled = !trail.length;
    q("[data-cursor]").textContent = `${pos.line}:${pos.column}`;
    status.textContent = doc.error || note || (doc.pending ? "保存中…" : dirty ? "有未保存的更改" : "已同步");
    status.title = status.textContent;
    status.classList.toggle("is-error",!!doc.error);
  }
  function hide() {
    sequence++;
    query++;
    if (view) {
      current.scroll = view.scrollDOM.scrollTop;
      current.action = current.refresh = current.savedView = null;
      view.destroy();
    }
    current = view = null;
    note = "";
    host.replaceChildren();
    list.replaceChildren();
    result.hidden = el.hidden = true;
    area.hidden = false;
  }
  async function open(path,file,{line,column,focus=false}={}) {
    hide();
    const stamp = sequence;
    area.hidden = true;
    el.hidden = false;
    status.textContent = "正在加载编辑器…";
    cm ||= await import("../../assets/vendor/codemirror/editor.js");
    if (stamp !== sequence) return;
    let doc = docFor(path);
    if (!doc || (!drafts.has(doc.key) && (doc.file.revision !== file.revision || doc.file.path !== file.path))) {
      doc = openDocument(cm,root,path,file,authorize);
    }
    if (doc.file.revision !== file.revision || doc.file.path !== file.path) {
      doc.error = "磁盘文件已变更，保留了编辑内容。请先对比磁盘。";
    }
    docs.set(doc.key,doc);
    current = doc;
    doc.action = action;
    doc.refresh = refresh;
    doc.savedView = saved;
    view = new cm.EditorView({state:doc.state,parent:host});
    if (line > 0) {
      const row = doc.state.doc.line(Math.min(line,doc.state.doc.lines));
      const anchor = Math.min(row.to,row.from+Math.max(0,(column||1)-1));
      view.dispatch({selection:{anchor},effects:cm.EditorView.scrollIntoView(anchor,{y:"center"})});
    } else if (doc.scroll) view.scrollDOM.scrollTop = doc.scroll;
    if (focus) view.focus();
    refresh();
  }
  async function discard(path) {
    const key = keyOf(root,path), doc = drafts.get(key);
    if (doc?.pending) { try { await doc.pending; } catch { /* keep the draft */ } }
    if (drafts.has(key)) {
      const state = doc.state.doc;
      if (!await showConfirmDialog({title:"放弃未保存的更改？",message:path,confirmLabel:"放弃更改",danger:true})) return false;
      if (doc.pending || doc.state.doc !== state) return false;
      doc.saved = state;
      mark(doc);
    }
    docs.delete(key);
    return true;
  }
  async function follow(location) {
    const path = relativeProjectFile(root,location.path);
    const {line,character} = location.range.start;
    const to = {line:line+1,column:character+1,edit:true};
    if (!path) {
      const stamp = sequence;
      const file = await api.localFilePreview(location.path);
      if (stamp === sequence) external(location.path,file,null,to);
      return;
    }
    trail.push(position());
    await jump(path,to);
  }
  async function lookup(operation) {
    const doc = current, data = doc.state.doc, pos = position(), stamp = ++query;
    result.hidden = true;
    list.replaceChildren();
    note = "LSP 查询中…";
    refresh();
    try {
      const response = await api.projectLspQuery(await authorize(root),{
        operation,path:doc.path,text:data.toString(),line:pos.line-1,character:pos.column-1,
      });
      if (stamp !== query) return;
      if (doc.state.doc !== data) { note = "文档已变化，请重新查询。"; return; }
      const items = response.items || [];
      if (operation==="definition" && items.length===1) {
        note = "";
        return await follow(items[0]);
      }
      if (response.contents) list.textContent = response.contents;
      for (const item of items) {
        const loc = item.location || item, start = loc.range.start;
        const btn = document.createElement("button");
        btn.textContent = `${item.name ? item.name + " · " : ""}${loc.path}:${start.line+1}:${start.character+1}`;
        btn.onclick = () => follow(loc).catch(error => { note = errorText(error); refresh(); });
        list.append(btn);
      }
      result.hidden = !list.childNodes.length;
      note = result.hidden ? "没有找到结果" : response.omitted_or_truncated ? "仅显示部分结果" : "";
    } catch(error) {
      if (stamp === query) note = errorText(error);
    } finally { if (stamp === query) refresh(); }
  }
  async function action(name) {
    const doc = current;
    if (!doc) return;
    note = "";
    try {
      switch (name) {
        case "save": return await save(doc);
        case "setup": return await setup();
        case "search": return cm.openSearchPanel(view);
        case "line": return cm.gotoLine(view);
        case "dismiss": result.hidden = true; view.focus(); break;
        case "back": {
          const to = trail.pop();
          if (to) await jump(to.path,{...to,edit:true});
          break;
        }
        case "compare": {
          const disk = await api.projectFilesPreview(await authorize(root),doc.path);
          if (doc !== current) return;
          if (disk.kind !== "text" || disk.truncated) throw Error("磁盘文件已无法完整读取。");
          const text = doc.state.doc.toString();
          if (lines(disk.text) === text) note = "与磁盘内容一致";
          else compare(doc.path,{...doc.file,text},null,{snapshotText:lines(disk.text)});
          break;
        }
        default: return await lookup(name);
      }
    } catch(error) { if (doc===current) note = errorText(error); }
    finally { if (doc===current) refresh(); }
  }
  el.addEventListener("click",e => {
    const name = e.target.closest("[data-do]")?.dataset.do;
    if (name) void action(name);
  });
  return {open,hide,discard,dirty:path=>drafts.has(keyOf(root,path)),data:path=>docFor(path)?.file,
    text:()=>current?.state.doc.toString(),get active(){return !!view;}};
}
