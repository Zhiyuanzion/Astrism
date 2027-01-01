import { api } from "../api.js";

export function initRemoteSettings(host) {
  host.innerHTML = '<div class="dsh-row-meta"><div class="dsh-row-title">远程连接</div></div>'+
    '<div style="display:flex;gap:8px;align-items:center;flex-wrap:wrap">'+
    '<select class="input input-mono" aria-label="监听地址" id="remote-address" style="flex:1"></select>'+
    '<input class="input input-mono" type="number" min="0" max="65535" value="8765" aria-label="监听端口" id="remote-port" style="width:85px">'+
    '<button type="button" class="btn btn-sm" id="remote-toggle">开启</button></div>'+
    '<div id="remote-pair" hidden style="display:grid;gap:6px;margin-top:8px"><div id="remote-url" style="overflow-wrap:anywhere"></div>'+
    '<button type="button" class="btn btn-sm" id="remote-copy">复制配对链接</button></div>'+
    '<div class="dsh-row-desc" id="remote-status" role="status"></div>';
  const address=host.querySelector("#remote-address"),port=host.querySelector("#remote-port"),toggle=host.querySelector("#remote-toggle");
  const pair=host.querySelector("#remote-pair"),url=host.querySelector("#remote-url"),copy=host.querySelector("#remote-copy"),tip=host.querySelector("#remote-status");
  let state=null;
  function show(next) {
    state=next;
    const selected=address.value;address.replaceChildren();
    for(const ip of next.interfaces||[]){const o=document.createElement("option");o.value=ip;o.textContent=ip;address.append(o);}
    if(next.interfaces?.includes(selected))address.value=selected;
    else address.value=next.interfaces?.find(ip=>ip.startsWith("100."))||next.interfaces?.find(ip=>ip.startsWith("192.168.")||ip.startsWith("10.")||ip.startsWith("172."))||"127.0.0.1";
    const running=!!next.address;address.disabled=running;port.disabled=running;
    toggle.textContent=running?"关闭":"开启";pair.hidden=!running;pair.style.display=running?"grid":"none";
    url.textContent=running?"http://"+next.address+"/":"";
    tip.textContent=running?"已开启 · Tailscale 加密；普通局域网仅在可信网络使用。":"默认关闭";
  }
  async function refresh(){
    try{show(await api.remoteStatus());}catch(e){tip.textContent=String(e);}
  }
  toggle.onclick=async()=>{
    toggle.disabled=true;
    try{show(state?.address?await api.remoteStop():await api.remoteStart(address.value,Number(port.value)));}
    catch(e){tip.textContent=String(e);}finally{toggle.disabled=false;}
  };
  copy.onclick=async()=>{if(!state?.address)return;try{await api.copyText("http://"+state.address+"/#"+encodeURIComponent(state.token));tip.textContent="已复制配对链接";}catch(e){tip.textContent=String(e);}};
  pair.style.display="none";
  return refresh;
}
