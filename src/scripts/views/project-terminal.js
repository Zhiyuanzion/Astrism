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

export function installProjectTerminal(container) {
  const panel = container.querySelector("#project-terminal-panel");
  const trigger = container.querySelector("#project-terminal-open");
  const screen = panel.querySelector("[data-terminal-screen]");
  const status = panel.querySelector("[data-terminal-status]");
  const cwd = panel.querySelector("[data-terminal-cwd]");
  const interrupt = panel.querySelector("[data-terminal-interrupt]");
  const restart = panel.querySelector("[data-terminal-restart]");
  const runs=new Map();
  let session=null, lifecycle=Promise.resolve();
  const selected=()=>runs.get(session);
  const queue=fn=>{lifecycle=lifecycle.then(fn,fn).catch(e=>{status.textContent=String(e);});return lifecycle;};
  function live(run){return runs.get(run.owner)===run && !run.closed;}
  function call(run,action,extra={}){return api.projectTerminalAction(run.owner,run.id,action,extra);}
  function render() {
    const run=selected();
    panel.hidden=!run;trigger.setAttribute("aria-expanded",String(!!run));
    for(const other of runs.values())other.screen.hidden=other!==run;
    status.textContent=run?.message||"";
    cwd.textContent=run?.cwd||"";cwd.title=run?.cwd||"";
    interrupt.disabled=!run?.id||run.exited;
    restart.hidden=!run?.exited;
    if(run?.fit)requestAnimationFrame(()=>fit(run));
  }
  function message(run,text) {
    run.message=text;
    if(selected()===run)render();
  }
  function control(run,action,extra={}){
    if(!live(run)||!run.id||run.exited)return;
    run.writes=run.writes.then(()=>{
      if(live(run)&&!run.exited)return call(run,action,extra);
    }).catch(e=>{if(live(run))message(run,String(e));});
  }
  function fit(run) {
    if(!live(run)||selected()!==run||!run.screen.offsetWidth||!run.screen.offsetHeight)return;
    run.fit.fit();
  }
  async function end(run,text) {
    if(!live(run))return;
    run.exited=true;
    if(run.term)run.term.options.disableStdin=true;
    message(run,text);
    if(run.id){
      const id=run.id;run.id=null;
      await api.projectTerminalAction(run.owner,id,"close").catch(()=>{});
    }
  }
  async function poll(run) {
    if(!live(run)||!run.id||run.exited)return;
    try{
      const out=await call(run,"read");
      if(!live(run))return;
      if(out.data)await new Promise(resolve=>run.term.write(decode(out.data),resolve));
      if(!live(run))return;
      if(out.exited){await end(run,out.error? "终端已结束："+out.error:"终端已结束");return;}
      run.timer=setTimeout(()=>poll(run),out.data?20:selected()===run?100:300);
    }catch(e){if(live(run))await end(run,"终端连接已断开："+String(e));}
  }
  async function close(run) {
    if(!run||!live(run))return;
    run.closed=true;runs.delete(run.owner);
    clearTimeout(run.timer);run.observer?.disconnect();run.term?.dispose();run.screen.remove();
    render();
    if(run.id) {
      const id=run.id;run.id=null;
      await api.projectTerminalAction(run.owner,id,"close");
    }
  }
  async function open(owner) {
    if(!owner||runs.has(owner))return;
    const view=document.createElement("div");
    view.className="project-terminal-instance";screen.append(view);
    const run={owner,id:null,screen:view,writes:Promise.resolve(),closed:false,exited:false,message:"正在启动本地 Shell…"};
    runs.set(owner,run);render();
    try {
      await loadEmulator();
      if(!live(run))return;
      run.term=new globalThis.Terminal({
        cursorBlink:true,fontSize:13,scrollback:3000,
        fontFamily:'"Cascadia Mono", Consolas, monospace',
        theme:{background:"#101720",foreground:"#e2e8f1",cursor:"#93c5fd",selectionBackground:"#344963"},
      });
      run.fit=new globalThis.FitAddon.FitAddon();
      run.term.loadAddon(run.fit);
      run.term.open(run.screen);fit(run);
      run.term.onData(data=>control(run,"input",{data:encode(new TextEncoder().encode(data))}));
      run.term.onBinary(data=>control(run,"input",{data:encode(Uint8Array.from(data,c=>c.charCodeAt(0)))}));
      run.term.onResize(({rows,cols})=>control(run,"resize",{rows,cols}));
      const opened=await api.projectTerminalOpen(run.owner,run.term.rows,run.term.cols);
      run.id=opened.terminal_id;
      run.cwd=opened.cwd;
      message(run,"本地 Shell · 切换对话时继续运行，关闭终端时结束");
      run.observer=new ResizeObserver(()=>fit(run));run.observer.observe(run.screen);
      if(selected()===run){fit(run);run.term.focus();}
      control(run,"resize",{rows:run.term.rows,cols:run.term.cols});
      void poll(run);
    }catch(e) {
      if(live(run)){
        await end(run,String(e));
        if(run.term)run.term.writeln("\r\n终端启动失败。");
      }
    }
  }
  // Terminal keyboard shortcuts belong to the shell, not the chat library.
  screen.addEventListener("keydown",e=>e.stopPropagation());
  trigger.addEventListener("click",()=>{
    const owner=session,run=selected();void queue(()=>run?close(run):open(owner));
  });
  panel.querySelector("[data-terminal-close]").addEventListener("click",()=>{
    const run=selected();void queue(()=>close(run));
  });
  interrupt.addEventListener("click",()=>{const run=selected();if(run){control(run,"interrupt");run.term?.focus();}});
  restart.addEventListener("click",()=>{
    const run=selected();if(run)void queue(async()=>{await close(run);await open(run.owner);});
  });
  // Keep the PTY and emulator instance with their originating conversation.
  // Switching views/conversations only changes visibility, never shell ownership.
  return {sync(sid){
    if(session!==sid){session=sid;render();}
    trigger.hidden=!sid;
  }};
}
