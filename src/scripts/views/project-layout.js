import { openCodePreview, closeCodePreview, openProjectFiles, closeProjectFiles, projectFileLayout, syncProjectFilesRoot } from "./project-files.js";
import { projectDrafts } from "./project-editor.js";
import { bindPaneGrip } from "./project-resize.js";
import { closeGitReview } from "./git-review.js";
import { localFilePath } from "./file-preview.js";

const minimum = {chat:180,source:180,git:180};
const paneKeys = Object.keys(minimum);
const widthKey = {source:"--cp-width",git:"--gr-width"};
const storageKey = cwd => "astrism.pro.layout:"+(/^[a-z]:|^\\\\/i.test(cwd) ? cwd.toLowerCase() : cwd);
function preferences(cwd) {
  let saved;
  try { saved=JSON.parse(localStorage.getItem(storageKey(cwd))); } catch { /* use defaults */ }
  const sizes = {};
  for (const name of ["--cp-width","--gr-width","--terminal-height","--pf-dock-width"]) {
    const px=saved?.sizes?.[name];
    if (Number.isFinite(px) && px>0) sizes[name]=px;
  }
  return {pinned:true,focus:"chat",chat:true,showSource:true,showGit:true,...saved,sizes};
}

export function installProjectLayout(container,{terminal,openGit,configureLsp}) {
  const q = selector=>container.querySelector(selector);
  const grid=q(".herdr-layout"), bench=q(".project-workbench"), tools=q(".project-tools");
  const workspace=q(".harness-workspace"), consolePane=q("#project-terminal-panel");
  const main=q(".harness-main"), pin=q("[data-pin-layout]");
  const buttons = {chat:q("[data-show-chat]"),source:q("[data-show-source]"),git:q("[data-show-git]")};
  let current, prefs, previous, restoring=false;
  const panes=()=>{
    const src=q("#code-preview-panel");
    const git=q("#project-git-review");
    return {chat:main,source:src?.closest("#side-browser-stage")?null:src,git:git?.closest("#side-browser-stage")?null:git};
  };
  const currentFiles=()=>projectFileLayout(current.cwd);
  function remember() {
    if (!current || restoring) return;
    const {source,files}=currentFiles();
    Object.assign(prefs,{source,files,git:q("#project-git-review")?.dataset.worktree===current.cwd,
      terminal:!consolePane.hidden});
    const value=JSON.stringify(prefs);
    if (value===previous) return;
    try { localStorage.setItem(storageKey(current.cwd),value); previous=value; } catch { /* in-memory only */ }
  }
  const flag = name => ({chat:"chat",source:"showSource",git:"showGit"})[name];
  function focus(name) {
    if (!current) return;
    prefs[flag(name)]=true;
    prefs.focus=name;
    apply();
    remember();
  }
  function apply() {
    if (!current) return;
    const elements=panes(), available=paneKeys.filter(name=>elements[name] && prefs[flag(name)]);
    if (!available.length) { prefs.chat=true; available.push("chat"); }
    if (!available.includes(prefs.focus)) prefs.focus=available[0];
    const side = ["#side-browser","#galaxia-panel","#dev-browser-panel","#herdr-sidechat"].map(q)
      .reduce((width,el)=>width+(!el?.hidden && el?.offsetWidth && !el.closest("#side-browser-stage") && getComputedStyle(el).position!=="absolute" ? el.offsetWidth : 0),0);
    const width=Math.max(0,workspace.clientWidth-8-side);
    const visible=[prefs.focus];
    let remaining=width-minimum[prefs.focus];
    for (const name of ["chat","git","source"]) {
      if (!prefs.pinned || !available.includes(name) || name===prefs.focus || remaining<minimum[name]+8) continue;
      visible.push(name);
      remaining-=minimum[name]+8;
    }
    const first=paneKeys.find(name=>visible.includes(name));
    for (const name of paneKeys) {
      const el=elements[name], shown=visible.includes(name);
      if (buttons[name]) {
        buttons[name].hidden=name==="source" ? !el : false;
        buttons[name].setAttribute("aria-pressed",String(shown));
      }
      if (!el) continue;
      el.classList.toggle("project-pane-hidden",!shown);
      el.classList.toggle("project-pane-fill",name===first);
      if (name==="chat") continue;
      const grip=q(name==="source"?"#code-preview-resizer":"#project-git-grip");
      grip?.classList.toggle("project-pane-hidden",!shown || first===name);
      if (shown && name!==first) {
        const desired=prefs.sizes[widthKey[name]] || width/(visible.length===2?2.2:3);
        const extra=Math.min(Math.max(0,desired-minimum[name]),remaining);
        remaining-=extra;
        el.style.setProperty("--pane-span",Math.round(minimum[name]+extra)+"px");
      }
    }
    q("[data-show-files]")?.setAttribute("aria-pressed",String(currentFiles().files));
    if (pin) {
      pin.hidden=false;
      pin.setAttribute("aria-pressed",String(prefs.pinned));
      pin.title=prefs.pinned?"已固定并排布局，点击改为单栏切换":"固定并排布局";
    }
  }
  function toggle(name) {
    if (!current) return;
    const els=panes(), el=els[name];
    if (name==="git" && !el) {
      prefs.pinned=true;
      openGit(current.cwd);
      if (panes().git) focus("git");
      return;
    }
    if (!el || el.classList.contains("project-pane-hidden")) {
      prefs.pinned=true;
      return focus(name);
    }
    if (!prefs.pinned) return focus(name);
    const other=paneKeys.find(k=>k!==name && els[k] && prefs[flag(k)]);
    if (!other) return focus("chat");
    prefs[flag(name)]=false;
    if (name===prefs.focus) prefs.focus=other;
    apply();
    remember();
  }
  for (const [name,button] of Object.entries(buttons)) if (button) button.onclick=()=>toggle(name);
  const filesBtn=q("[data-show-files]");
  if (filesBtn) filesBtn.onclick=()=>{ if(current) void openProjectFiles(current.cwd); };
  const lspBtn=q("[data-lsp-setup]");
  if (lspBtn) lspBtn.onclick=()=>{ if(current) void configureLsp(current.cwd); };
  if (pin) pin.onclick=()=>{
    prefs.pinned=!prefs.pinned;
    if (prefs.pinned) prefs.chat=prefs.showSource=prefs.showGit=true;
    apply();remember();
  };
  const mutations=new MutationObserver(()=>{
    if (!current || restoring) return;
    apply();remember();
  });
  for (const parent of [workspace,grid]) mutations.observe(parent,{childList:true});
  mutations.observe(consolePane,{attributes:true,attributeFilter:["hidden"]});
  const sizeObserver=new ResizeObserver(()=>apply());
  for (const el of [workspace,q("#side-browser"),q("#galaxia-panel"),q("#dev-browser-panel"),q("#herdr-sidechat")]) {
    if (el) sizeObserver.observe(el);
  }
  window.addEventListener("astrism:source-tabs",e=>{
    if (current && e.detail.root===localFilePath(current.cwd)) {apply();remember();}
  });
  window.addEventListener("astrism:source-focus",e=>{
    if (current && e.detail.root===localFilePath(current.cwd)) focus("source");
  });
  workspace.addEventListener("astrism:git-focus",()=>{ if (!restoring) focus("git"); });
  grid.addEventListener("astrism:project-resize",e=>{
    if (!current) return;
    const {property,value,done}=e.detail;
    if (value===null) delete prefs.sizes[property];
    else prefs.sizes[property]=value;
    apply();
    if (done) remember();
  });
  bindPaneGrip(q("#project-terminal-grip"),consolePane,bench,"--terminal-height",130,()=>Math.min(bench.clientHeight*.68,bench.clientHeight-346),true);
  function sync(next) {
    const setMainLabel = info => {
      if (!info || !buttons.chat) return;
      const text = info.mainLabel || (info.id.startsWith("project:") ? "项目" : "会话");
      (buttons.chat.querySelector("[data-pane-label]") || buttons.chat).textContent = text;
    };
    if (current?.id===next?.id && current?.cwd===next?.cwd) {
      if (next) { current.mainLabel = next.mainLabel; setMainLabel(next); }
      return;
    }
    const old=current;
    remember();
    restoring=true;
    if (old) {
      closeGitReview();
      if (!next) {closeCodePreview();closeProjectFiles();}
    }
    current=next;
    previous=null;
    if (tools) tools.hidden=!next;
    bench.classList.toggle("has-project",!!next);
    main.classList.remove("project-pane-hidden","project-pane-fill");
    grid.style.removeProperty("--pf-dock-width");
    bench.style.removeProperty("--terminal-height");
    if (next) {
      const {cwd}=next;
      prefs=preferences(cwd);
      syncProjectFilesRoot(cwd);
      const label=q("[data-worktree]");
      if (label) {
        label.title=cwd;
        if (label.parentElement) label.parentElement.title=cwd;
        label.textContent=cwd.split(/[\\/]/).filter(Boolean).pop()||cwd;
      }
      setMainLabel(next);
      if (prefs.sizes["--pf-dock-width"]) grid.style.setProperty("--pf-dock-width",prefs.sizes["--pf-dock-width"]+"px");
      if (prefs.sizes["--terminal-height"]) bench.style.setProperty("--terminal-height",prefs.sizes["--terminal-height"]+"px");
      const {source,files}=currentFiles();
      if (prefs.files && !files) void openProjectFiles(cwd);
      const saved=prefs.source;
      const draft=projectDrafts(localFilePath(cwd))[0];
      if (!source && (saved?.path || draft)) void openCodePreview(cwd,saved?.path||draft,
        {tabs:saved?.tabs,edit:saved?.edit??true,restoring:true});
      if (prefs.git) openGit(cwd);
    }
    // Restoring a visible terminal never runs a command or opens a shell.
    terminal.sync(next,!!next && prefs.terminal);
    restoring=false;
    apply();
  }
  return {sync,showMain:()=>focus("chat")};
}
