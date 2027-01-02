// This package owns group configuration, binding and failover policy. The host
// provides its ordinary agent/model picker and the same chat handoff action.
export const routeKey = route => JSON.stringify([route.agent,route.model]);
export function isQuotaError(error) {
  return /(?:\bHTTP\s*429\b|\bstatus(?:_code| code)?[\s:=]+429\b|\b(?:insufficient_quota|rate_limit_exceeded|usage_limit_exceeded|usage_limit_reached|resource_exhausted|quota_exhausted|quota_exceeded)\b|\b(?:usage|rate|quota) limit (?:has been )?(?:reached|exceeded)\b|\byou(?:'ve| have) hit your usage limit\b|额度(?:已)?(?:用尽|耗尽|不足)|配额(?:已)?(?:用尽|耗尽|不足))/i.test(String(error));
}
export function nextRoute(group,current,attempted,error) {
  if(!group || !isQuotaError(error))return null;
  const key=routeKey(current), first=group.members.findIndex(r=>routeKey(r)===key);
  if(first<0)return null;
  const tried=new Set([...attempted,key]);
  const ordered=[...group.members.slice(first+1),...group.members.slice(0,first)];
  const route=ordered.find(r=>r.agent&&r.model&&!tried.has(routeKey(r)));
  return route?{route,groupId:group.id,attempted:[...tried]}:null;
}
function el(tag,text,cls) {
  const node=document.createElement(tag);
  if(text)node.textContent=text;
  if(cls)node.className=cls;
  return node;
}
export function activate(ctx) {
  const state=ctx.storage.get("routing",{groups:[],bindings:{}});
  const persist=()=>ctx.storage.set("routing",state);
  const groupFor=key=>state.groups.find(g=>g.id===state.bindings[key]);
  const bind=(key,id)=>{if(id)state.bindings[key]=id;else delete state.bindings[key];persist();};
  const move=(from,to)=>{if(from!==to&&state.bindings[from]){bind(to,state.bindings[from]);bind(from,null);}};
  function edit(target,refresh){
    const dialog=el("dialog",null,"herdr-dialog");dialog.setAttribute("aria-label","路由组");
    const header=el("header");header.append(el("strong","路由组"));
    const body=el("section");body.style.cssText="display:grid;gap:8px;min-width:320px";
    const selection=el("select",null,"input");
    selection.setAttribute("aria-label","选择路由组");
    const list=el("div");list.style.cssText="display:grid;gap:8px";
    const actions=el("div");actions.style.cssText="display:flex;justify-content:flex-end;gap:8px;flex-wrap:wrap";
    const status=el("div");status.setAttribute("role","status");
    const name=el("input",null,"input");name.placeholder="组名";name.setAttribute("aria-label","组名");
    const add=el("button","添加路由","btn btn-sm");
    const save=el("button","保存","btn btn-sm"), use=el("button","使用此组","btn btn-sm");
    const remove=el("button","删除","btn btn-sm"), close=el("button","关闭","btn btn-sm");
    actions.append(add,remove,save,use,close);body.append(selection,name,list,status,actions);dialog.append(header,body);
    document.body.append(dialog);
    let draft;
    function begin(group){
      draft=structuredClone(group||{id:globalThis.crypto.randomUUID(),name:"",members:[]});
      name.value=draft.name;paint();
    }
    function options(){
      selection.replaceChildren(new Option("不使用路由组",""),...state.groups.map(g=>new Option(g.name,g.id)),new Option("新建路由组","new"));
    }
    function paint(){
      list.replaceChildren();
      draft.members.forEach((member,i)=>{
        const row=el("div");row.style.cssText="display:grid;grid-template-columns:1fr auto auto;gap:6px;align-items:center";
        const picker=el("div");picker.style.cssText="display:grid;gap:4px";
        const up=el("button","↑","btn btn-sm"), del=el("button","×","btn btn-sm");
        up.disabled=i===0;up.title="提前";del.title="移除";
        row.append(picker,up,del);list.append(row);
        target.pickRoute(picker,member,route=>{draft.members[i]=route;});
        up.onclick=()=>{[draft.members[i-1],draft.members[i]]=[draft.members[i],draft.members[i-1]];paint();};
        del.onclick=()=>{draft.members.splice(i,1);paint();};
      });
    }
    function storeDraft(){
      if(!name.value.trim()||!draft.members.length||draft.members.some(r=>!r.agent||!r.model)){
        throw new Error("填写组名并选择每条路由的实际模型");
      }
      const keys=draft.members.map(routeKey);
      if(new Set(keys).size!==keys.length)throw new Error("同一 Agent／模型路由不能重复");
      draft.name=name.value.trim();
      const i=state.groups.findIndex(g=>g.id===draft.id);
      if(i<0)state.groups.push(structuredClone(draft));else state.groups[i]=structuredClone(draft);
      persist();options();selection.value=draft.id;refresh();
    }
    selection.onchange=()=>{if(!selection.value){bind(target.key,null);refresh();dialog.close();return;}begin(state.groups.find(g=>g.id===selection.value));};
    add.onclick=()=>{draft.members.push({agent:"",model:null,thinking:null});paint();};
    save.onclick=()=>{try{storeDraft();status.textContent="已保存";}catch(e){status.textContent=e.message;}};
    remove.onclick=()=>{state.groups=state.groups.filter(g=>g.id!==draft.id);for(const [key,id] of Object.entries(state.bindings)){if(id===draft.id)delete state.bindings[key];}persist();options();selection.value="new";begin();refresh();};
    use.onclick=async()=>{
      try{
        storeDraft();
        const current={agent:target.session.agent,model:target.selection.model};
        const matched=draft.members.some(r=>routeKey(r)===routeKey(current));
        if(matched)bind(target.key,draft.id);
        else{
          const next=await target.switchRoute(draft.members[0]);
          bind(next.handoff?.conversation_id||next.id,draft.id);
        }
        refresh();dialog.close();
      }catch(e){status.textContent=String(e?.message||e);}
    };
    close.onclick=()=>dialog.close();
    dialog.addEventListener("close",()=>dialog.remove(),{once:true});
    options();begin(groupFor(target.key));selection.value=groupFor(target.key)?.id||"new";
    dialog.showModal();
  }
  ctx.services.provide("chat-routing",{
    bind,move,
    next({key,agent,model,attempted=[],error}){return nextRoute(groupFor(key),{agent,model},attempted,error);},
    mount(host,target){
      let btn=host.querySelector("button");
      if(!btn){btn=el("button",null,"btn btn-sm");host.replaceChildren(btn);}
      const refresh=()=>{btn.textContent=groupFor(target.key)?.name||"路由组";};
      refresh();btn.disabled=target.busy;btn.onclick=()=>edit(target,refresh);
    }
  });
}
