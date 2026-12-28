import {api} from "../api.js";
import {mountPopoverSelect} from "../popover-select.js";
import {featureNavigate,refOf} from "./iris-feature-context.js";
const node=(tag,text,cls)=>{const e=document.createElement(tag);if(text!=null)e.textContent=text;if(cls)e.className=cls;return e;};
const stack=(...children)=>{const row=node("div",null,"iris-f-row");row.append(...children);return row;};
export function createFeatures({cwd,open,trace}){
  const root=node("section",null,"iris-features");root.setAttribute("aria-label","项目功能地图");
  let catalog,detail,gen=0,closed=false,offWritten,semanticOffset=0,semanticNotice="";
  const key=p=>{let s=String(p||"").replaceAll("\\","/").replace(/^\/\/\?\/UNC\//i,"//").replace(/^\/\/\?\//,"").replace(/\/$/,"");return /^(?:[a-z]:\/|\/\/)/i.test(s)?s.toLowerCase():s;};
  function activity(ev,done){
    if(closed||!detail||!ev?.path||key(ev.cwd)!==key(detail.scope.cwd))return;
    const abs=key(ev.path),base=key(ev.cwd)+"/";const path=abs.startsWith(base)?abs.slice(base.length):abs;
    const match=detail.evidence.find(e=>key(e.path)===path||key(base+e.path)===abs);if(!match)return;
    const d=detail;
    const note=stack(node("small",(ev.agent||"Agent")+(done?" 已写入 ":" 准备修改 ")+match.path+(done?"（工作树事件）":"（仅意图）")),btn("更新依据",()=>inspect({id:d.id,view_id:d.scope.view_id,head:d.scope.head,catalog_revision:d.revision})));
    note.classList.add("iris-f-event");root.querySelector(".iris-f-event")?.remove();root.prepend(note);
  }
  const intent=({detail})=>activity(detail,false);
  const closePopovers=()=>{for(const p of root.querySelectorAll(".popover-select-menu:not(.is-hidden)"))p.classList.add("is-hidden");};
  window.addEventListener("trail:intent",intent);
  document.addEventListener("click",closePopovers);
  void api.listen("iris-feature-written",({payload})=>activity(payload,true)).then(off=>{if(closed)off();else offWritten=off;}).catch(()=>{});
  const call=(op,request={})=>api.irisFeatureCatalog(cwd(),op,request);
  function btn(text,fn,cls="iris-arch-btn"){
    const e=node("button",text,cls);e.type="button";e.onclick=async()=>{
      const tick=gen;e.disabled=true;
      try{await fn();}catch(err){if(!closed&&tick===gen)error(err);}
      finally{e.disabled=false;}
    };return e;
  }
  function error(err){root.querySelector(".iris-f-error")?.remove();const error=node("p",String(err?.message||err),"iris-f-error");error.setAttribute("role","alert");root.prepend(error);}
  function heading(eyebrow,title,body){const h=node("header",null,"iris-f-head");h.append(node("small",eyebrow),node("h2",title),node("p",body));return h;}
  async function load(){
    const tick=++gen;detail=null;catalog=null;root.replaceChildren(node("p","正在读取项目功能…"));
    if(!cwd()){root.replaceChildren(node("p","先选择一个项目。"));return;}
    try{const v=await call("list");if(!closed&&gen===tick){catalog=v;overview();}}
    catch(err){if(!closed&&gen===tick){root.replaceChildren(btn("重试",load));error(err);}}
  }
  function overview(){
    ++gen;detail=null;
    const list=catalog.features, scope=catalog.scope;
    const header=heading(scope.branch?"当前分支 · "+scope.branch:"本地项目","项目功能地图","先看能做什么，展开一项就能查它解决什么问题、代码落在哪里。");
    const filter=node("input",null,"iris-arch-search");filter.placeholder="筛选功能和用途";filter.type="search";filter.setAttribute("aria-label",filter.placeholder);
    const grid=node("div",null,"iris-f-grid");
    let limit=24;function paint(){const q=filter.value.toLowerCase().trim(),flat=list.filter(f=>(f.title+" "+f.purpose).toLowerCase().includes(q));
      grid.replaceChildren(...flat.slice(0,limit).map(f=>{const b=btn("",()=>inspect({id:f.id,view_id:scope.view_id,head:scope.head,catalog_revision:catalog.revision}),"iris-f-card");b.dataset.featureId=f.id;
        b.append(node("small",f.corrected?"本地修订 · "+f.provenance:f.provenance),node("strong",f.title),node("span",f.purpose||"项目未说明用途"),node("small",(f.implementation_hint?f.implementation_hint+" · ":"")+f.evidence_count+" 处依据 ›"));return b;}));
      if(flat.length>limit)grid.append(btn("继续显示（余 "+(flat.length-limit)+" 项）",()=>{limit+=24;paint();}));
      if(!flat.length)grid.append(node("p",q?"没有匹配的功能。":"尚无可识别的功能声明。可补充 README 的 Features / 核心功能段，或使用 .astrism/features.json；上方仍可查看静态调用链。"));
    }filter.oninput=()=>{limit=24;paint();};paint();
    const ai=node("section",null,"iris-f-understand");
    const msg=node("small",semanticNotice||"可先预览当前工作树的资料，不会自动发送给模型。");
    async function preview(){
      const tick=gen;
      const request={view_id:scope.view_id,head:scope.head,catalog_revision:catalog.revision,offset:semanticOffset};
      const v=await call("understand_preview",request);if(closed||gen!==tick)return;
      const materials=v.materials, n=materials.evidence.length;
      const panel=node("details");panel.open=true;panel.append(node("summary","本页将发给已配置的 Magpie 模型的资料"));
      const pre=node("pre",JSON.stringify(materials,null,2));panel.append(pre);
      const controls=stack(node("small",n+" 条已定位源码线索；候选只缓存在本机，不改仓库。"));
      if(n)controls.append(btn("发送本页并生成功能候选",async()=>{
        const now=gen;const result=await call("understand",{...request,packet:v.packet});if(closed||now!==gen)return;
        semanticOffset=result.next_offset??0;semanticNotice="此页得到 "+result.count+" 项可溯源候选。"+(result.next_offset!=null?"可继续查看下一页。":"已到最后一页。");await load();
      }));
      if(v.next_offset!=null)controls.append(btn("跳过，预览下一页",async()=>{semanticOffset=v.next_offset;await preview();}));
      controls.append(btn("收起，不发送",()=>{panel.remove();controls.remove();}));
      ai.replaceChildren(start,msg,panel,controls);
    }
    const start=btn(semanticOffset?"理解项目 · 下一页":"理解项目",preview);
    ai.append(start,msg);
    root.replaceChildren(header,stack(filter,node("small",list.length+" 项功能")),ai,grid);
  }
  async function inspect(ref,op="detail",extra={}){
    const tick=++gen;
    try{const d=await call(op,{...ref,...extra});if(closed||gen!==tick)return;detail=d;draw(d);}
    catch(err){if(!closed&&gen===tick){error(err);}}
  }
  async function current(d){
    const t=gen;const checked=await call("detail",refOf(d));if(closed||gen!==t||detail!==d)throw Error("视图已切换，请重新选择功能。");return checked;
  }
  function draw(d){
    const rf=refOf(d);const parts=[btn("‹ 全部功能",load),heading(d.provenance+" · "+(d.scope.branch||"本地项目"),d.title,d.purpose||"用途尚未记录。")];
    parts.push(node("h3","怎么实现"),node("p","依据来自项目声明或静态分析，不代表已经运行验证。"));
    for(const ev of d.evidence){
      const row=node("article",null,"iris-f-proof");
      row.append(node("strong",ev.note||"源码依据"),node("code",ev.path+(ev.line?":"+ev.line:"")),node("small",ev.status));
      if(ev.line){
        const go=async k=>{const checked=await current(d);const fresh=checked.evidence.find(x=>x.path===ev.path&&x.anchor===ev.anchor&&x.line===ev.line);if(!fresh)throw Error("源码已变化，请重新核对");return k(fresh.path,fresh.line);};
        row.append(stack(btn("查看源码",()=>go(open)),btn("调用链",()=>go(trace))));
      }parts.push(row);
    }
    if(!d.evidence.length)parts.push(node("p","暂无源码依据，不推测实现。"));
    const explain=node("p","");
    parts.push(stack(btn("让 Magpie 解读依据",async()=>{const tick=gen;const v=await call("explain",rf);if(!closed&&gen===tick)explain.textContent="AI 解读（非验证结果）："+v.explanation;}),node("small","仅点击时向所选模型发送此项依据")),explain);
    parts.push(node("h3","项目讨论"),node("p","放入下一条消息的上下文，不自动发送。"));
    async function navigate(act,id){const fresh=await current(d);await featureNavigate(act,fresh,id);}
    parts.push(stack(btn("问 Stella",()=>navigate("stella")),btn("新建 Aureole 会话",()=>navigate("aster")),btn("新建此项目群聊",()=>navigate("create")),btn("查看项目 Diff",()=>navigate("git"))));
    function linked(kind,items,label,mayOpen){
      const block=node("section",null,"iris-f-group");block.append(node("h4",label));
      const key=({room:"rooms",session:"sessions",task:"tasks",requirement:"requirements"})[kind],ids=d.links[key]||[];
      const visible=items.filter(x=>ids.includes(x.id));
      for(const x of visible){const b=stack(node("span",x.title||x.id));
        if(x.members?.length)b.append(node("small",x.members.map(m=>m.name+" · "+(m.status||"未知")).join("，")));
        if(x.agent)b.append(node("small",x.agent==="native"?"Aureole":x.agent));
        if(x.status)b.append(node("small",x.status));
        if(mayOpen)b.append(btn(kind==="room"?"在群内讨论":"打开会话",()=>navigate(kind,x.id)));
        b.append(btn("解除关联",()=>inspect(rf,"unlink",{kind,target:x.id})));block.append(b);
      }
      if(!visible.length)block.append(node("small","尚未关联"));
      const other=items.filter(x=>!ids.includes(x.id));if(other.length){
        const options=other.map(x=>({value:x.id,label:(x.agent==="native"?"Aureole · ":"")+(x.title||x.id)}));
        let selected=options[0].value;
        const host=node("div",null,"iris-f-select");
        mountPopoverSelect(host,{value:selected,options,placeholder:"选择"+label,dropDirection:"down",onChange:(v)=>{selected=v;}});
        host.querySelector(".popover-select-trigger")?.setAttribute("aria-label","选择"+label);
        block.append(stack(host,btn("关联",()=>inspect(rf,"link",{kind,target:selected}))));}
      parts.push(block);
    }
    linked("room",d.rooms||[],"项目群聊",true);linked("session",d.sessions||[],"Aureole / Agent 会话",true);linked("task",d.tasks||[],"项目任务",false);linked("requirement",d.requirements||[],"项目需求",false);
    parts.push(node("h3","与依据文件匹配的活动"),node("small","项目账本按目录记录，不证明活动发生在当前分支。准备修改是意图，不是写入。"));
    for(const ev of d.trail||[])parts.push(node("p",(ev.kind||"记录")+" · "+(ev.actor||"")+" · "+(ev.title||ev.detail||"")+" · "+(ev.files||[]).join("、")));
    for(const file of d.dirty_files||[])parts.push(node("p","Git 已记录的变更 · "+file+(d.status_at?" · "+new Date(d.status_at).toLocaleString():"")));
    if(!(d.trail?.length||d.dirty_files?.length))parts.push(node("small","暂无匹配的 Lumen 记录，不代表功能尚未实现。"));
    const edit=node("details");edit.append(node("summary","修订功能说明（仅当前工作树 / 分支）"));
    const title=node("input"),purpose=node("textarea");title.value=d.title;title.setAttribute("aria-label","功能名称");purpose.value=d.purpose;purpose.setAttribute("aria-label","功能用途");
    edit.append(title,purpose,stack(btn("保存修订",()=>inspect(rf,"correct",{title:title.value,purpose:purpose.value})),btn("恢复项目说明",()=>inspect(rf,"correct",{title:"",purpose:""}))));parts.push(edit);
    root.replaceChildren(...parts);root.scrollTop=0;
  }
  return {root,load,invalidate(){++gen;catalog=null;detail=null;semanticOffset=0;semanticNotice="";root.replaceChildren();},destroy(){closed=true;++gen;offWritten?.();window.removeEventListener("trail:intent",intent);document.removeEventListener("click",closePopovers);}};
}
