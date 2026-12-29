import { api } from "../api.js";
export function installDevBrowser(container) {
  const panel=container.querySelector("#dev-browser-panel");
  const trigger=container.querySelector("#dev-browser-open");
  const page=panel.querySelector("[data-browser-page]");
  const address=panel.querySelector("[data-browser-url]");
  const status=panel.querySelector("[data-browser-status]");
  let session=null, opened=null, visible=false, pending=Promise.resolve(), bounds="", raf=0, timer=0;
  const queue=fn=>{pending=pending.then(fn,fn).catch(e=>{status.textContent=String(e);});return pending;};
  const rect=()=>{const r=page.getBoundingClientRect();return {x:r.x,y:r.y,width:r.width,height:r.height};};
  async function call(action, extra={}) {
    if (!opened) return;
    return api.browserPanel(opened,action,extra);
  }
  function obstructed(){
    return document.hidden || !panel.getClientRects().length ||
      [...document.querySelectorAll("dialog[open],.hub-ctx-menu,.hub-confirm-backdrop")].some(el=>el.getClientRects().length);
  }
  function layout(){
    if(!opened)return;
    if(!panel.isConnected){void queue(close);return;}
    const next=!obstructed();
    if(next!==visible){visible=next;void call(next?"show":"hide").catch(()=>{});}
    if(next){const r=rect(), key=JSON.stringify(r);if(key!==bounds&&r.width>0&&r.height>0){bounds=key;void call("resize",{rect:r}).catch(()=>{});}}
  }
  function scheduleLayout(){if(!opened||raf)return;raf=requestAnimationFrame(()=>{raf=0;layout();});}
  const observer=new ResizeObserver(scheduleLayout);
  const changes=new MutationObserver(scheduleLayout);
  function watch(){
    observer.observe(page);
    changes.observe(document.body,{subtree:true,childList:true,attributes:true,attributeFilter:["hidden","open","class"]});
    document.addEventListener("visibilitychange",scheduleLayout);
    window.addEventListener("resize",scheduleLayout);
    timer=setInterval(()=>{if(opened&&visible)void call("status").then(r=>{if(r?.url&&document.activeElement!==address)address.value=r.url;}).catch(()=>{});},900);
  }
  function unwatch(){
    observer.disconnect();changes.disconnect();document.removeEventListener("visibilitychange",scheduleLayout);
    window.removeEventListener("resize",scheduleLayout);clearInterval(timer);timer=0;
    cancelAnimationFrame(raf);raf=0;
  }
  async function close(){
    const old=opened;opened=null;unwatch();panel.hidden=true;trigger.setAttribute("aria-expanded","false");
    if(old)await api.browserPanel(old,"close").catch(()=>{});
    visible=false;bounds="";
    if(panel.isConnected)container.querySelector("#library-more")?.focus();
  }
  async function open(){
    if(!session||opened)return;
    const owner=session;panel.hidden=false;status.textContent="正在启动独立 WebView2…";
    const r=rect();
    try{
      await api.browserPanel(owner,"open",{rect:r});opened=owner;visible=true;
      if(session!==owner){await close();return;}
      trigger.setAttribute("aria-expanded","true");status.textContent="独立临时浏览器 · Agent 仅操作本机开发页面";
      watch();scheduleLayout();address.focus();
    }catch(e){panel.hidden=true;status.textContent="";window.dispatchEvent(new CustomEvent("dev-browser-error",{detail:String(e)}));}
  }
  trigger.addEventListener("click",()=>queue(()=>opened?close():open()));
  panel.querySelector("[data-browser-close]").addEventListener("click",()=>queue(close));
  panel.querySelector("form").addEventListener("submit",e=>{e.preventDefault();const url=address.value.trim();if(url)queue(()=>call("navigate",{url}));});
  panel.addEventListener("click",e=>{const action=e.target.closest("[data-browser-nav]")?.dataset.browserNav;if(action)queue(()=>call(action));});
  return {sync(sid){if(session!==sid){session=sid;if(opened)queue(close);}trigger.hidden=!sid;}};
}
