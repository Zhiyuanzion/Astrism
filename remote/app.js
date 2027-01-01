import { RelayClient } from "./relay-transport.js";
const $=id=>document.getElementById(id);
let relayMode=!!document.querySelector("meta[name=astrism-relay]")||sessionStorage.getItem("astrism.remote.mode")==="relay",relay=null;
let relayOrigin=sessionStorage.getItem("astrism.remote.relayOrigin")||location.origin;
let key=sessionStorage.getItem("astrism.remote.key")||"", snapshot={sessions:[],projects:[],running:[],approvals:[],questions:[]};
let sid="", history=[], page={}, liveParts=new Map(), pending=null, liveError="", connection=null, epoch=0, timer=0, tab="chat", baseline="";
const el=(tag,text,cls)=>{const x=document.createElement(tag);if(text!=null)x.textContent=text;if(cls)x.className=cls;return x;};
const button=(text,fn,cls)=>{const b=el("button",text,cls);b.type="button";b.onclick=fn;return b;};
const endpoint=(tail)=>"/api/sessions/"+encodeURIComponent(sid)+"/"+tail;
const current=()=>snapshot.sessions.find(s=>s.id===sid);
const running=()=>snapshot.running.find(r=>r.session_id===sid);
const displayAgent=s=>s.agent==="native"?"Aureole":s.agent;
let toastTimer;
function toast(text){$("toast").textContent=text;$("toast").hidden=false;clearTimeout(toastTimer);toastTimer=setTimeout(()=>$("toast").hidden=true,4500);}
async function api(path,body,signal){
  if(relayMode){if(!relay)throw Error("Pair with your relay");return relay.rpc(path,body);}
  const opts={headers:{Authorization:"Bearer "+key},cache:"no-store",signal};
  if(body!==undefined){opts.method="POST";opts.headers["Content-Type"]="application/json";opts.body=JSON.stringify(body);}
  const r=await fetch(path,opts);
  if(r.status===401){disconnect("配对已失效，请重新连接");throw new Error("配对已失效");}
  const data=await r.json();if(!r.ok)throw new Error(data.error||"请求失败");return data;
}
function disconnect(message=""){
  epoch++;connection?.abort();connection=null;relay?.close();relay=null;clearInterval(timer);key="";sessionStorage.removeItem("astrism.remote.key");sessionStorage.removeItem("astrism.remote.mode");sessionStorage.removeItem("astrism.remote.relayOrigin");
  sid="";history=[];page={};liveParts.clear();pending=null;liveError="";
  $("pair").hidden=false;$("workspace").hidden=true;$("key").value="";$("pair-error").textContent=message;
}
async function pair(candidate){
  key=candidate.trim();
  if(key.includes("#relay=")){
    const u=new URL(key);relayOrigin=u.origin;key=new URLSearchParams(u.hash.slice(1)).get("relay")||"";relayMode=true;
  }
  if(key.startsWith("relay=")){
    const params=new URLSearchParams(key);key=params.get("relay")||"";
    const origin=params.get("origin");if(origin){const u=new URL(origin);if(u.protocol!=="https:"||u.origin!==origin){$("pair-error").textContent="Invalid HTTPS relay";return;}relayOrigin=u.origin;}
    relayMode=true;
  }
  if(relayMode){relay?.close();relay=new RelayClient(key,onEvent,relayOrigin);}
  $("pair-error").textContent="";
  try{snapshot=await api("/api/snapshot");}
  catch(e){relay?.close();relay=null;$("pair-error").textContent=e.message;return;}
  sessionStorage.setItem("astrism.remote.key",key);
  if(relayMode){sessionStorage.setItem("astrism.remote.mode","relay");sessionStorage.setItem("astrism.remote.relayOrigin",relayOrigin);}
  $("pair").hidden=true;$("workspace").hidden=false;renderProjects();renderState();
  clearInterval(timer);timer=setInterval(()=>{if(key)refreshSnapshot().catch(()=>{});},5000);
  startEvents();
}
$("pair-form").onsubmit=e=>{e.preventDefault();pair($("key").value);};
$("disconnect").onclick=()=>{if(confirm("断开与桌面的连接？Agent 会继续运行。"))disconnect();};
$("refresh").onclick=()=>refreshSnapshot().catch(e=>toast(e.message));
function renderProjects(){
  const out=$("projects");out.replaceChildren();
  const all=new Map(snapshot.projects.map(p=>[p.path,{...p,sessions:[]}]));
  for(const s of snapshot.sessions){if(!all.has(s.cwd))all.set(s.cwd,{name:s.cwd,path:s.cwd,sessions:[]});all.get(s.cwd).sessions.push(s);}
  for(const p of all.values()){
    const a=el("section",null,"project");const h=el("div",null,"project-title");h.append(el("strong",p.name),el("span",p.sessions.length+" 个会话"));a.append(h);
    for(const s of p.sessions){
      const b=button("",()=>openSession(s.id),"session");
      const t=el("strong");if(snapshot.running.some(r=>r.session_id===s.id))t.append(el("i",null,"dot"));t.append(document.createTextNode(s.title||displayAgent(s)));
      const need=snapshot.approvals.some(x=>x.session_id===s.id)||snapshot.questions.some(x=>x.session_id===s.id);
      b.append(t,el("small",[displayAgent(s),s.model,need?"等待你":null].filter(Boolean).join(" · ")));a.append(b);
    }
    if(!p.sessions.length)a.append(button("＋ 新建会话",()=>create(p.path),"session"));
    out.append(a);
  }if(!all.size)out.append(el("div","桌面还没有项目","empty"));
}
async function refreshSnapshot(){if(!key)return;const at=epoch;const data=await api("/api/snapshot");if(at!==epoch)return;snapshot=data;if(!sid)renderProjects();else if(!current())back();renderState();}
function back(){sid="";history=[];page={};liveParts.clear();pending=null;liveError="";$("conversation").hidden=true;$("overview").hidden=false;$("back").hidden=true;$("new").hidden=false;$("title").textContent="Astrism";$("subtitle").textContent="远程工作台";renderProjects();}
$("back").onclick=back;
const lastAssistant=()=>{const t=history.filter(t=>t.role==="assistant").at(-1);return t?JSON.stringify([t.id,t.blocks]):"";};
async function openSession(id){
  sid=id;history=[];page={};pending=null;liveParts.clear();liveError="";$("overview").hidden=true;$("conversation").hidden=false;$("back").hidden=false;$("new").hidden=true;
  showChat();renderState();await loadHistory();baseline=lastAssistant();
}
async function loadHistory(more=false){
 const requested=sid;if(!requested)return;let tail="history";
 if(more&&page.next_limit)tail+="?limit="+encodeURIComponent(page.next_limit)+"&snapshot_end="+encodeURIComponent(page.snapshot_end);
 try{const r=await api(endpoint(tail));if(requested!==sid)return;history=r.detail?.turns||[];page=r.page||{};
 if(!r.available&&r.reason)liveError=r.reason;
 if(more){const box=$("messages"),old=box.scrollHeight;renderChat(false);box.scrollTop=box.scrollHeight-old;}
 else renderChat(true);
 }catch(e){if(requested===sid)toast(e.message);}
}
$("earlier").onclick=()=>loadHistory(true);
function renderChat(scroll=true){
 const box=$("messages");if(tab!=="chat")return;
 const near=box.scrollHeight-box.scrollTop-box.clientHeight<140;
 box.replaceChildren();
 for(const t of history){
   const div=el("article",null,"turn "+(t.role==="user"?"user":"assistant"));
   if(t.role!=="user")div.append(el("div",displayAgent(current()||{agent:"Agent"}),"label"));
   for(const block of t.blocks||[]){
     if(block.block_type==="text"&&block.text)div.append(el("div",block.text));
     else if(block.block_type==="thinking"||String(block.block_type||"").startsWith("tool")){
       const details=el("details");details.append(el("summary",block.tool_name||"思考"),el("pre",block.text||block.input_preview||block.output_preview||""));div.append(details);
     }
   }
   if(div.children.length)box.append(div);
 }
 if(pending){
   const last=history.at(-1);
   const represented=last?.role==="user"&&(last.blocks||[]).some(b=>b.text===pending);
   if(!represented)box.append(el("article",pending,"turn user"));
 }
 if(liveParts.size||liveError){
   const div=el("article",null,"turn assistant");div.append(el("div",displayAgent(current()||{agent:"Agent"}),"label"));
   for(const p of liveParts.values()){
     if(p.kind==="thinking"||p.kind==="tool"){const d=el("details");d.append(el("summary",p.kind==="thinking"?"思考":p.text));if(p.kind==="thinking")d.append(el("pre",p.text));div.append(d);}
     else div.append(el("div",p.text));
   }if(liveError)div.append(el("div",liveError,"empty"));box.append(div);
 }
 if(!box.children.length)box.append(el("div","继续这段对话","empty"));
 $("earlier").hidden=!page.next_limit;
 if(scroll&&near)box.scrollTop=box.scrollHeight;
}
function renderState(){
 if(!sid)return;
 const s=current();if(!s)return;
 $("title").textContent=s.title||displayAgent(s);$("subtitle").textContent=[displayAgent(s),s.model,s.thinking].filter(Boolean).join(" · ");
 const r=running();$("stop").hidden=!r;$("stop").disabled=!!r?.stopping;
 $("run-state").textContent=r?(r.stopping?"正在停止…":"Agent 正在运行"):(pending?"正在发送…":"");
 $("send").disabled=!!pending&&!r;$("send").textContent=r?"插话 ↑":"发送 ↑";
 renderCards();
}
function renderCards(){
 const box=$("cards");
 // Preserve a partially answered question while unrelated live events arrive.
 const approvals=snapshot.approvals.filter(a=>a.session_id===sid), questions=snapshot.questions.filter(a=>a.session_id===sid);
 const sig=JSON.stringify([approvals,questions]);if(box.dataset.sig===sig)return;box.dataset.sig=sig;
 box.replaceChildren();
 for(const a of approvals){
   const c=el("section",null,"card");c.append(el("h3",a.title||a.action||"等待审批"),el("pre",a.detail||a.reason||""));
   const actions=el("div",null,"actions");const decide=async(allow,session=false)=>{for(const b of actions.children)b.disabled=true;
     try{await api("/api/approval",{session_id:a.session_id,key:a.key,allow,session});await refreshSnapshot();}catch(e){toast(e.message);for(const b of actions.children)b.disabled=false;}};
   actions.append(button("拒绝",()=>decide(false)));
   if(a.can_allow)actions.append(button("允许",()=>decide(true),"primary"));
   if(a.can_session)actions.append(button("本会话允许",()=>decide(true,true),"primary"));c.append(actions);box.append(c);
 }
 for(const q of questions){
   const form=el("form",null,"card");form.append(el("h3","Agent 有问题"));const inputs=[];
   for(const item of q.questions){
     const label=el("label",item.question||item.header);const input=item.options?.length&&!item.isOther?el("select"):el("input");
     if(input.tagName==="SELECT"){for(const o of item.options){const op=el("option",o.label);op.value=o.label;input.append(op);}}
     else{input.placeholder=item.options?.map(o=>o.label).join(" / ")||"输入回答";input.required=true;}
     label.append(input);form.append(label);inputs.push([item.id,input]);
   }const actions=el("div",null,"actions"), submit=el("button","回复","primary");
   actions.append(button("取消",async()=>{await api("/api/question",{call_id:q.call_id,cancelled:true}).catch(e=>toast(e.message));await refreshSnapshot();}),submit);form.append(actions);
   form.onsubmit=async e=>{e.preventDefault();submit.disabled=true;try{await api("/api/question",{call_id:q.call_id,answers:Object.fromEntries(inputs.map(([id,input])=>[id,[input.value]]))});await refreshSnapshot();}catch(err){toast(err.message);submit.disabled=false;}};
   box.append(form);
 }
}
$("composer").onsubmit=async e=>{
 e.preventDefault();const text=$("prompt").value.trim();if(!text||!sid)return;const id=sid,r=running();
 if(r){try{await api(endpoint("steer"),{run_id:r.run_id,text});if(id===sid)$("prompt").value="";}catch(e){toast(e.message);}return;}
 if(pending)return;
 baseline=lastAssistant();pending=text;liveParts.clear();liveError="";renderState();renderChat();
 try{await api(endpoint("send"),{prompt:text});if(id===sid)$("prompt").value="";await refreshSnapshot();}
 catch(err){if(id===sid){pending=null;renderState();renderChat();}toast(err.message);}
};
$("stop").onclick=async()=>{const r=running();if(!r)return;try{await api(endpoint("stop"),{run_id:r.run_id});await refreshSnapshot();}catch(e){toast(e.message);}};
function showChat(){tab="chat";$("messages").hidden=false;$("diff").hidden=true;$("composer").hidden=false;$("chat-tab").classList.add("selected");$("diff-tab").classList.remove("selected");renderChat();}
$("chat-tab").onclick=showChat;
$("diff-tab").onclick=async()=>{tab="diff";$("messages").hidden=true;$("diff").hidden=false;$("composer").hidden=true;$("diff-tab").classList.add("selected");$("chat-tab").classList.remove("selected");$("earlier").hidden=true;await diffList();};
async function diffList(){
 const id=sid, box=$("diff");box.replaceChildren(el("div","读取变更…","empty"));
 try{const data=await api(endpoint("diff"),{});if(id!==sid||tab!=="diff")return;box.replaceChildren();
 box.append(el("h2",data.version?.branch||"变更"));
 for(const [scope,title] of [["working","未暂存"],["staged","已暂存"],["committed","已提交"]]){
   const paths=data[scope]||[];if(!paths.length)continue;box.append(el("h2",title));
   for(const file of paths)box.append(button(file,async()=>{try{
      const d=await api(endpoint("diff"),{file,scope,expected:data.version});if(id!==sid)return;
      box.replaceChildren(button("‹ 文件列表",diffList),el("h2",file));const pre=el("pre",null,"patch");
      for(const line of String(d.text||"").split("\n"))pre.append(el("div",line||" ",line.startsWith("+")?"add":line.startsWith("-")?"del":""));box.append(pre);
   }catch(e){toast(e.message);}},"file"));
 }if(!data.working?.length&&!data.staged?.length&&!data.committed?.length)box.append(el("div","没有变更","empty"));
 }catch(e){box.replaceChildren(el("div",e.message,"empty"));}
}
async function create(cwd){
 try{const agents=await api("/api/agents");
 const p=$("create-project"),a=$("create-agent");p.replaceChildren();a.replaceChildren();
 for(const pr of snapshot.projects){const o=el("option",pr.name);o.value=pr.path;p.append(o);}
 for(const ag of agents){const o=el("option",ag.name||ag.agent_type);o.value=ag.agent_type;a.append(o);}
 if(cwd)p.value=cwd;
 $("create").showModal();
 $("create-form").onsubmit=async e=>{e.preventDefault();const ag=agents.find(x=>x.agent_type===a.value);if(!ag||!p.value)return;
 try{const s=await api("/api/sessions",{cwd:p.value,agent:ag.agent_type,model:ag.configured_model||null,thinking:ag.configured_thinking||null});$("create").close();await refreshSnapshot();await openSession(s.id);}catch(err){toast(err.message);}};
 }catch(e){toast(e.message);}
}
$("new").onclick=()=>create();$("create-close").onclick=()=>$("create").close();
let refreshScheduled=0;
function wake(){clearTimeout(refreshScheduled);refreshScheduled=setTimeout(()=>refreshSnapshot().catch(()=>{}),100);}
async function onEvent(m){
 const p=m.payload||{};
 if(m.event==="herdr-log"&&p.session_id===sid){
  if(["assistant","thinking"].includes(p.kind)){
    const id=p.kind+":"+(p.raw?.itemId||"default");const previous=liveParts.get(id);
    liveParts.set(id,{kind:p.kind,text:p.raw?.delta&&!p.raw?.complete?(previous?.text||"")+(p.content||""):(p.content||"")});
  }else if(p.kind==="tool"){liveParts.set("tool:"+(p.content||"tool"),{kind:p.kind,text:p.content||"工具"});}
  else if(p.kind==="error")liveError=p.content||"Agent 出错";
  renderChat();
 }else if(m.event==="herdr-turn-start"){if(p.session_id===sid&&!pending){baseline=lastAssistant();liveParts.clear();liveError="";}wake();}
 else if(m.event==="remote-turn-result"||m.event==="herdr-turn-end"){
  wake();if(p.session_id!==sid)return;
  if(m.event==="remote-turn-result"){
    if(p.error)liveError=p.error;else if(p.reply&&!liveParts.size)liveParts.set("assistant:result",{kind:"assistant",text:p.reply});
  }
  // A completed turn is reloaded from the same native transcript (not a mobile history).
  const was=sid;setTimeout(async()=>{if(was!==sid)return;await loadHistory();if(was!==sid)return;
   if(lastAssistant()!==baseline&&history.at(-1)?.role==="assistant"){liveParts.clear();pending=null;if(!p.error)liveError="";baseline=lastAssistant();}else if(m.event==="remote-turn-result"){pending=null;}
   renderState();renderChat();},400);
 }else if(m.event==="herdr-approvals"||m.event==="aureole-user-input"||m.event==="herdr-session-bound"||m.event==="resync"){wake();}
}
async function startEvents(){
 connection?.abort();const ctl=new AbortController();connection=ctl;const at=epoch;
 while(at===epoch&&!ctl.signal.aborted){
  try{
   if(relayMode){
     await relay.open();
     const closed=relay.closed;
     $("connection").textContent="\u5df2\u8fde\u63a5";$("connection").classList.add("online");
     await refreshSnapshot();if(sid)await loadHistory();
     await closed;
     if(ctl.signal.aborted||at!==epoch)return;
     $("connection").textContent="\u91cd\u8fde\u4e2d";$("connection").classList.remove("online");
     await new Promise(r=>setTimeout(r,1500));continue;
   }
   const r=await fetch("/api/events",{headers:{Authorization:"Bearer "+key},signal:ctl.signal,cache:"no-store"});
   if(r.status===401){disconnect("配对已失效，请重新连接");return;}if(!r.ok)throw new Error("连接失败");
   $("connection").textContent="已连接";$("connection").classList.add("online");
   await refreshSnapshot();if(sid)await loadHistory();
   const reader=r.body.getReader(), decoder=new TextDecoder();let buffer="";
   while(true){const {done,value}=await reader.read();if(done)break;
     buffer+=decoder.decode(value,{stream:true});let i;while((i=buffer.indexOf("\n\n"))>=0){
       const event=buffer.slice(0,i);buffer=buffer.slice(i+2);for(const line of event.split("\n"))if(line.startsWith("data:")){try{void onEvent(JSON.parse(line.slice(5)));}catch{}}
     }
   }
  }catch(e){if(ctl.signal.aborted||at!==epoch)return;}
  $("connection").textContent="重连中";$("connection").classList.remove("online");await new Promise(r=>setTimeout(r,1500));
 }
}
document.addEventListener("visibilitychange",()=>{if(!document.hidden&&key){refreshSnapshot().catch(()=>{});if(sid&&!running())loadHistory();}});
const fragment=location.hash.slice(1);if(fragment){window.history.replaceState(null,"",location.pathname+location.search);pair(decodeURIComponent(fragment));}
else if(key)pair(key);
