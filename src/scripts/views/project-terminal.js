import { dispatchProjectRun } from "../plugins/projects.js";
import { openCodePreview } from "./project-files.js";
import { saveBeforeTask } from "./project-editor.js";
import { sendProjectContext } from "./project-context.js";
import { editTasks, taskCommands, terminalArgs, taskNames } from "./project-tasks.js";
import { taskOutput } from "./task-output.js";
import { api } from "../api.js";

// The terminal emulator is only needed when a user actually opens a shell.
let emulator;
function loadScript(path) {
  return new Promise((resolve,reject)=>{
    const script=document.createElement("script");
    script.src=new URL(path,import.meta.url).href;
    script.onload=resolve;
    script.onerror=()=>{script.remove();reject(new Error("终端渲染组件加载失败"));};
    document.head.appendChild(script);
  });
}
function loadEmulator() {
  if(!emulator)emulator=(async()=>{
    if(!globalThis.Terminal)await loadScript("../../assets/vendor/xterm/xterm.js");
    if(!globalThis.FitAddon)await loadScript("../../assets/vendor/xterm/addon-fit.js");
  })().catch(e=>{emulator=null;throw e;});
  return emulator;
}

function encode(bytes) {
  let binary = "";
  for (let i=0; i<bytes.length; i+=8192) binary += String.fromCharCode(...bytes.subarray(i,i+8192));
  return btoa(binary);
}
function decode(data) {return Uint8Array.from(atob(data), ch=>ch.charCodeAt(0));}

const darkQuery = window.matchMedia?.("(prefers-color-scheme: dark)");
function isDarkSurface() {
  const mode = document.documentElement.dataset.theme;
  return mode === "dark" || (mode !== "light" && !!darkQuery?.matches);
}
function terminalTheme() {
  if (isDarkSurface()) {
    return {
      background: "#141924",
      foreground: "#e5eaf2",
      cursor: "#d47aa6",
      cursorAccent: "#0f172a",
      selectionBackground: "rgba(212, 122, 166, 0.24)",
      black: "#1e2636",
      red: "#f87171",
      green: "#6ccb5f",
      yellow: "#f0c975",
      blue: "#7ab4f8",
      magenta: "#e7a2c4",
      cyan: "#67d4e8",
      white: "#e2e8f0",
      brightBlack: "#64748b",
      brightRed: "#fca5a5",
      brightGreen: "#86efac",
      brightYellow: "#fde68a",
      brightBlue: "#93c5fd",
      brightMagenta: "#f5c2db",
      brightCyan: "#a5f3fc",
      brightWhite: "#f8fafc",
    };
  }
  return {
    background: "#f6f8fc",
    foreground: "#1e293b",
    cursor: "#0067c0",
    cursorAccent: "#ffffff",
    selectionBackground: "rgba(0, 103, 192, 0.18)",
    black: "#1e293b",
    red: "#c42b1c",
    green: "#0f7b0f",
    yellow: "#a16207",
    blue: "#0067c0",
    magenta: "#8b3dbf",
    cyan: "#0e7490",
    white: "#cbd5e1",
    brightBlack: "#64748b",
    brightRed: "#dc2626",
    brightGreen: "#15803d",
    brightYellow: "#b45309",
    brightBlue: "#2563eb",
    brightMagenta: "#9333ea",
    brightCyan: "#0891b2",
    brightWhite: "#f8fafc",
  };
}

export function installProjectTerminal(container,{targetFor,notify}) {
  const panel = container.querySelector("#project-terminal-panel");
  const trigger = container.querySelector("#project-terminal-open");
  const button = key => panel.querySelector("[data-terminal-"+key+"]");
  const screen = button("screen"), status = button("status"), tabs = button("tabs");
  const runs = new Map(), active = new Map(), names = {shell:"Shell",...taskNames};
  const tasks = [...panel.querySelectorAll("[data-task]")];
  let context, visible = false, lifecycle = Promise.resolve();
  function syncTheme() {
    const theme = terminalTheme();
    for (const run of runs.values()) {
      if (run.term) run.term.options.theme = theme;
    }
  }
  new MutationObserver(syncTheme).observe(document.documentElement,{attributes:true,attributeFilter:["data-theme"]});
  darkQuery?.addEventListener?.("change",syncTheme);
  const key = (id,kind) => JSON.stringify([id,kind]);
  const selected = () => context && runs.get(active.get(context.id));
  const queue = fn => {lifecycle=lifecycle.then(fn,fn).catch(e=>notify(String(e?.message || e)));};
  const live = run => runs.get(run.key)===run;
  const current = ctx => !!ctx && context?.id===ctx.id && context.cwd===ctx.cwd;
  const call = (run,action,extra={}) => api.projectTerminalAction(run.owner,run.id,action,extra);
  function focus(run) {
    if (!run || !live(run) || run.owner!==context?.id) return;
    visible = true;
    active.set(run.owner,run.key);
    render();
    run.term?.focus();
  }
  function paintIssues(run) {
    const issues = button("issues"), stop = run?.output?.stop, rows = run?.output?.issues || [];
    const problemsBtn = button("problems");
    (problemsBtn.querySelector("[data-problems-label]") || problemsBtn).textContent = "问题 "+rows.length;
    problemsBtn.disabled = !rows.length;
    problemsBtn.dataset.hasIssues = rows.length ? "true" : "false";
    problemsBtn.setAttribute("aria-pressed",String(!!run?.showIssues));
    issues.hidden = !rows.length || !run?.showIssues;
    issues.replaceChildren();
    if (!issues.hidden) {
      const fragment = document.createDocumentFragment();
      for (const issue of rows) {
        const el = document.createElement(issue.location ? "button" : "div");
        el.textContent = issue.label;
        if (issue.location) el.onclick = () => openCodePreview(run.cwd,issue.location.path,issue.location);
        fragment.append(el);
      }
      issues.append(fragment);
    }
    const where = button("location");
    where.hidden = !stop;
    if (stop) {
      where.textContent = `暂停位置 · ${stop.path}:${stop.line}`;
      where.onclick = () => openCodePreview(run.cwd,stop.path,stop);
    }
  }
  function render() {
    const run = selected();
    trigger.hidden = !context;
    panel.hidden = !context || !visible;
    trigger.setAttribute("aria-expanded",String(!panel.hidden));
    trigger.classList.toggle("is-active",!panel.hidden);
    const allowed = context?.terminalKinds;
    button("shell").hidden = !!allowed && !allowed.includes("shell");
    for (const task of tasks) task.hidden = !!allowed && !allowed.includes(task.dataset.task);
    const ownerRuns = context ? [...runs.values()].filter(item => item.owner===context.id) : [];
    trigger.dataset.state = ownerRuns.some(item => item.state==="running") ? "running" :
      ownerRuns.some(item => item.state==="failed") ? "failed" : "";
    for (const task of tasks) {
      const job = context && runs.get(key(context.id,task.dataset.task));
      task.dataset.state = job?.state || "";
      task.title = job ? job.command+" · "+job.message : taskNames[task.dataset.task];
    }
    tabs.replaceChildren();
    for (const item of runs.values()) {
      item.screen.hidden = item!==run;
      if (item.owner!==context?.id || (allowed && !allowed.includes(item.kind))) continue;
      const tab = document.createElement("button");
      tab.type = "button";
      tab.setAttribute("role","tab");
      tab.textContent = names[item.kind];
      tab.title = item.message;
      tab.setAttribute("aria-pressed",String(item===run));
      tab.setAttribute("aria-selected",String(item===run));
      tab.dataset.slot = item.kind;
      tab.dataset.state = item.state;
      tab.onclick = () => focus(item);
      tabs.append(tab);
    }
    status.textContent = run?.message || (allowed ? "选择任务" : "选择任务，或打开 Shell");
    status.dataset.state = run?.state || "";
    const meta = [run?.cwd || context?.cwd,run?.command].filter(Boolean).join("  ·  ");
    button("cwd").title = button("cwd").textContent = meta;
    button("interrupt").disabled = !run?.id || run.exited;
    button("restart").hidden = !run?.exited;
    button("cancel").hidden = !run || run.kind==="shell" || run.exited;
    button("cancel").disabled = !run?.id || run.cancelling;
    button("handoff").hidden = !run?.target || run.kind==="shell";
    button("close").disabled = !run;
    paintIssues(run);
    if (run?.fit && visible) requestAnimationFrame(()=>fit(run));
  }
  function control(run,action,extra={}) {
    if (!live(run) || !run.id || run.exited) return;
    run.writes=run.writes.then(()=>{
      if (live(run) && !run.exited) return call(run,action,extra);
    }).catch(e=>{
      if (live(run) && !run.exited) {run.cancelling=false;run.message=String(e);render();}
    });
  }
  function fit(run) {
    if (!live(run) || selected()!==run || !run.screen.offsetWidth || !run.screen.offsetHeight) return;
    run.fit.fit();
  }
  async function release(run) {
    if (!run.id) return;
    const id=run.id;run.id=null;
    await api.projectTerminalAction(run.owner,id,"close");
  }
  function reportRun(run, data) {
    if (run.kind === "shell" || !run.eventId) return;
    void dispatchProjectRun(run.projectPath,{id:run.eventId,kind:run.kind,command:run.command,cwd:run.cwd,startedAt:run.startedAt,...data}).catch(e=>notify("实验记录失败 · "+String(e?.message||e)));
  }
  async function end(run,out) {
    if (!live(run)) return;
    run.exited = true;
    if (run.term) run.term.options.disableStdin=true;
    run.state = out.cancelled ? "cancelled" : out.error || out.exit_code!==0 ? "failed" : "success";
    run.message = out.cancelled ? "已取消" : out.error || (out.exit_code==null ? "已结束，退出码未知" :
      (out.exit_code===0 ? "成功" : "失败")+" · 退出码 "+out.exit_code);
    if (run.state==="failed" && run.output?.issues.length) run.showIssues = true;
    reportRun(run,{endedAt:new Date().toISOString(),exitCode:out.exit_code??null,state:run.state,output:run.output?.log||""});
    render();
    await release(run).catch(e=>notify(String(e)));
  }
  async function poll(run) {
    if (!live(run) || !run.id || run.exited) return;
    try {
      const out = await call(run,"read");
      if (!live(run)) return;
      if (out.data || out.exited) {
        const bytes = decode(out.data || ""), version = run.output?.version;
        run.output?.feed(bytes,out.exited);
        if (version!==run.output?.version && selected()===run && visible) paintIssues(run);
        if (bytes.length) await new Promise(resolve=>run.term.write(bytes,resolve));
      }
      if (!live(run)) return;
      if (out.exited) return await end(run,out);
      run.timer=setTimeout(()=>poll(run),out.data ? 20 : selected()===run && visible ? 100 : 300);
    } catch(e) { if (live(run)) await end(run,{error:"终端连接已断开 · "+String(e)}); }
  }
  async function close(run) {
    if (!run || !live(run)) return;
    if (!run.exited) reportRun(run,{endedAt:new Date().toISOString(),exitCode:null,state:"cancelled",output:run.output?.log||""});
    runs.delete(run.key);
    clearTimeout(run.timer);
    run.observer?.disconnect();
    run.term?.dispose();
    run.screen.remove();
    if (active.get(run.owner)===run.key) {
      const other=[...runs.values()].find(item=>item.owner===run.owner);
      if (other) active.set(run.owner,other.key);
      else { active.delete(run.owner); if (context?.id===run.owner) visible=false; }
    }
    render();
    await release(run);
  }
  async function start(ctx,kind,command) {
    if (!current(ctx)) return;
    const runKey=key(ctx.id,kind), existing=runs.get(runKey);
    if (existing && !existing.exited) return focus(existing);
    if (kind!=="shell") {
      command ||= (await taskCommands(ctx))[kind];
      if (!current(ctx)) return;
      if (!command) command=await editTasks(ctx,kind,()=>current(ctx));
      if (!command || !current(ctx) || !await saveBeforeTask(ctx.cwd,names[kind])) return;
    }
    if (!current(ctx)) return;
    const args=await terminalArgs(ctx);
    if (!current(ctx)) return;
    if (existing) await close(existing);
    if (!current(ctx)) return;
    const holder=document.createElement("div");
    holder.className="project-terminal-instance";screen.append(holder);
    const run={key:runKey,id:null,owner:ctx.id,cwd:ctx.cwd,projectPath:ctx.cwd,kind,command,screen:holder,eventId:globalThis.crypto.randomUUID(),startedAt:new Date().toISOString(),
      writes:Promise.resolve(),message:"正在启动…",state:"running",target:kind!=="shell" && targetFor(ctx.id),
      output:kind==="shell"?null:taskOutput(ctx.cwd,kind==="debug")};
    runs.set(runKey,run);
    reportRun(run,{state:"running"});
    focus(run);
    try {
      await loadEmulator();
      if (!current(ctx)) return await close(run);
      run.term=new globalThis.Terminal({
        cursorBlink:true,fontSize:12.5,lineHeight:1.35,scrollback:3000,
        fontFamily:'"Cascadia Code", "Cascadia Mono", Consolas, monospace',
        theme:terminalTheme(),
      });
      run.fit=new globalThis.FitAddon.FitAddon();
      run.term.loadAddon(run.fit);
      run.term.open(run.screen);
      fit(run);
      run.term.onData(data=>control(run,"input",{data:encode(new TextEncoder().encode(data))}));
      run.term.onBinary(data=>control(run,"input",{data:encode(Uint8Array.from(data,c=>c.charCodeAt(0)))}));
      run.term.onResize(({rows,cols})=>control(run,"resize",{rows,cols}));
      const opened=await api.projectTerminalOpen(args,run.term.rows,run.term.cols,kind,command);
      run.id=opened.terminal_id;
      run.cwd=opened.cwd;
      run.message=kind==="shell" ? "本地 Shell" : kind==="debug" ? "调试中" : "运行中";
      run.observer=new ResizeObserver(()=>fit(run));run.observer.observe(run.screen);
      render();
      if (selected()===run && visible) run.term.focus();
      control(run,"resize",{rows:run.term.rows,cols:run.term.cols});
      void poll(run);
    } catch(e) {
      if (live(run)) await end(run,{error:"启动失败 · "+String(e?.message || e)});
    }
  }
  function launch(kind,command) {
    const ctx=context;
    queue(()=>start(ctx,kind,command));
  }
  screen.addEventListener("keydown",e=>e.stopPropagation());
  for (const task of tasks) task.onclick=()=>launch(task.dataset.task);
  container.querySelector("[data-task-settings]").onclick=()=>{
    const ctx=context;
    queue(()=>editTasks(ctx,null,()=>current(ctx)));
  };
  trigger.onclick=()=>{
    if (!visible && !selected() && !context?.terminalKinds) return launch("shell");
    visible=!visible;render();
    if (visible) selected()?.term?.focus();
  };
  button("shell").onclick=()=>launch("shell");
  button("hide").onclick=()=>{visible=false;render();};
  button("close").onclick=()=>{const run=selected();queue(()=>close(run));};
  button("restart").onclick=()=>{const run=selected();if(run)launch(run.kind,run.command);};
  button("interrupt").onclick=()=>{const run=selected();if(run){control(run,"interrupt");run.term?.focus();}};
  button("cancel").onclick=()=>{const run=selected();if(run?.id){run.cancelling=true;control(run,"cancel");render();}};
  button("problems").onclick=()=>{const run=selected();if(run){run.showIssues=!run.showIssues;paintIssues(run);}};
  button("handoff").onclick=()=>{
    const run=selected();
    if (!run?.output) return;
    const locations=run.output.issues.map(issue=>issue.location).filter(Boolean);
    if (run.output.stop) locations.unshift(run.output.stop);
    void sendProjectContext({target:run.target,cwd:run.cwd,title:names[run.kind]+" · 交给 Agent",
      instruction:"请分析这个项目任务的结果，定位原因，提出修复并说明如何验证。",
      details:[run.command,run.message,run.output.log].join("\n"),locations}).catch(e=>notify(String(e?.message||e)));
  };
  return {sync(next,restore=false) {
    if ((current(next) && String(next.terminalKinds)===String(context.terminalKinds)) || (!next && !context)) return;
    context=next;
    if (next?.terminalKinds && selected() && !next.terminalKinds.includes(selected().kind)) active.delete(next.id);
    visible=!!context && restore;
    render();
  }};
}
