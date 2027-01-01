// All paths are directed and backed by call sites. Never walk import edges.
import {mountPopoverSelect} from "astrism/scripts/popover-select.js";
const label = { call:"调用", ipc:"跨端命令", event:"事件通知", read:"读取", write:"写入", network:"请求", state:"共享状态" };
const role = { command:"后端命令", listener:"事件监听", handler:"界面操作", entry:"初始化", read:"读取", write:"写入", network:"网络" };
const base = p => p.split("/").at(-1);
const feature = p => {
  const parts=p.file.split("/");
  const stem=base(p.file).replace(/\.[^.]+$/, "");
  return /^(mod|index|__init__)$/.test(stem) ? parts.at(-2)||stem : stem;
};
const title = p => role[p.kind] || (/\.[cm]?[jt]sx?$/.test(p.file) ? "脚本" : /\.rs$/.test(p.file) ? "Rust" : /\.py$/.test(p.file) ? "Python" : "Go");
const weight=e=>({ipc:12,event:11,state:9,write:8,read:7,network:9}[e.kind]||1);
export function indexFlow(flow) {
  const points=flow.points.map((p,id)=>({...p,id,in:[],out:[]}));
  for (const e of flow.links) {
    if(!points[e.from]||!points[e.to])continue;
    points[e.from].out.push(e);
    points[e.to].in.push(e);
  }
  const score=e=>weight(e)*5-(points[e.to].in.length>40?16:0)+(points[e.to].file!==points[e.from].file?9:0)+Math.min(points[e.to].out.length,5);
  for(const p of points) for(const edges of [p.in,p.out]) edges.sort((a,b)=>score(b)-score(a)||a.line-b.line);
  // Prefer a real entry with both callers and observable downstream effects.
  const rank=p=>(p.in.some(e=>e.kind==="ipc"&&points[e.from].in.length)?70:0)
    + (p.out.some(e=>e.kind==="event")?18:0)
    + (p.in.length?8:0) + (p.out.length?16:0) + Math.min(p.out.length,6)
    + (p.out.some(e=>points[e.to].out.length)?8:0) + (p.kind==="handler"?6:0) + (p.out.filter(e=>e.kind==="event").length===1?4:0);
  const order=points.slice().sort((a,b)=>rank(b)-rank(a)||a.name.localeCompare(b.name));
  return {points,order};
}

// A breadth-first slice on either side of the focal function. Every displayed
// step retains the original call-site edge. Extra branches remain reachable.
export function neighborhood(points,id,depth,limit) {
  const columns=new Map([[0,[id]]]), used=new Set([id]),edges=[];
  for(const dir of [-1,1]){
    let frontier=[id];
    for(let i=1;i<=depth;i++){
      const next=[];
      const groups=frontier.map(n=>points[n][dir<0?"in":"out"]);
      for(let j=0;j<Math.max(...groups.map(g=>g.length))&&next.length<limit;j++){
        for(const group of groups){
          const e=group[j]; if(!e)continue;
          const n=dir<0?e.from:e.to;
          if(used.has(n))continue;
          next.push(n);used.add(n);edges.push(e);
          if(next.length===limit)break;
        }
      }
      if(!next.length)break;
      // Keep children of each branch together after round-robin sampling.
      const parents=new Map(edges.map(e=>dir<0?[e.from,e.to]:[e.to,e.from]));
      next.sort((a,b)=>frontier.indexOf(parents.get(a))-frontier.indexOf(parents.get(b)));
      columns.set(i*dir,next);frontier=next;
    }
  }
  return {columns,edges,used};
}

// Resolve both sides of a Tauri bridge to their feature, not one giant API
// module. Never merge unrelated features just to meet a screen-size limit.
function domain(p) {
  const parts=p.file.replace(/\.[^.]+$/,"").split("/");
  const k=parts.findLastIndex(x=>/^(commands|plugins|features|modules|services|views)$/.test(x));
  let key=k>=0?parts[k+1]:feature(p);
  if(!key||/^(index|mod|main|lib|api|store|__init__)$/.test(key))return parts.slice(-2).join("/");
  if(k>=0)key=key.split("-")[0];
  return key;
}
export function overview(points) {
  const groups=new Map(),owner=[];
  for(const p of points){
    const ipc=p.out.find(e=>e.kind==="ipc");
    const key=domain(ipc?points[ipc.to]:p);
    if(!groups.has(key))groups.set(key,{key,members:[],ties:new Map()});
    const g=groups.get(key);g.members.push(p);owner[p.id]=g;
  }
  const join=(a,b,w)=>a.ties.set(b,(a.ties.get(b)||0)+w);
  for(const p of points)for(const e of p.out){
    const a=owner[e.from],b=owner[e.to];if(a===b)continue;
    join(a,b,weight(e));join(b,a,weight(e));
  }
  const list=[...groups.values()].sort((a,b)=>b.ties.size-a.ties.size||b.members.length-a.members.length);
  list.forEach((g,id)=>{
    g.id=id;g.name=g.key;g.in=[];g.out=[];g.internal=[];
  });
  const links=new Map();
  for(const p of points)for(const e of p.out){
    const a=owner[e.from],b=owner[e.to];
    if(a===b){a.internal.push(e);continue;}
    const k=a.id+"-"+b.id;
    if(!links.has(k)){
      const edge={from:a.id,to:b.id,sites:[]};links.set(k,edge);
      a.out.push(edge);b.in.push(edge);
    }
    links.get(k).sites.push(e);
  }
  for(const edge of links.values())edge.sites.sort((a,b)=>weight(b)-weight(a));
  return {list,links:[...links.values()],owner};
}
export function pathTo(points,start,end){
  const prev=new Map([[start,null]]),queue=[start];
  for(let k=0;k<queue.length&&!prev.has(end);k++){
    for(const e of points[queue[k]].out){
      if(prev.has(e.to))continue;
      prev.set(e.to,e);queue.push(e.to);
    }
  }
  if(!prev.has(end))return null;
  const edges=[];
  for(let n=end;n!==start;){const e=prev.get(n);edges.unshift(e);n=e.from;}
  const ids=[start,...edges.map(e=>e.to)];
  return {columns:new Map(ids.map((id,i)=>[i,[id]])),edges,used:new Set(ids)};
}

// Descriptive captions supplement the exact symbol. Calls and their direction
// always come from the parser, never from the label.
const terms={send:"发送",message:"消息",chat:"对话",prompt:"指令",file:"文件",files:"文件",project:"项目",read:"读取",write:"写入",save:"保存",load:"加载",state:"状态",render:"渲染",stream:"流式",dispatch:"分发",turn:"轮次",update:"更新",agent:"代理",agents:"代理",sessions:"会话",session:"会话",persist:"持久化",search:"搜索",list:"列出",create:"创建",open:"打开",close:"关闭",status:"状态",query:"查询",history:"历史",model:"模型",models:"模型",request:"请求",response:"响应",cache:"缓存",arch:"架构",architecture:"架构",scan:"扫描",log:"日志",tool:"工具",tools:"工具",data:"数据",event:"事件",config:"配置",settings:"设置",execute:"执行",run:"运行",delete:"删除",remove:"移除",add:"添加",check:"检查",build:"构建",parse:"解析",user:"用户",order:"订单",payment:"支付",login:"登录",auth:"认证",validate:"校验",submit:"提交",handle:"处理",process:"处理",get:"获取",set:"设置",fetch:"请求",sync:"同步",prepare:"准备",context:"上下文",memory:"记忆",plugin:"插件",task:"任务",result:"结果",change:"变更",select:"选择",preview:"预览",start:"启动",stop:"停止",init:"初始化",call:"调用",api:"API",service:"服务",server:"服务端",client:"客户端",page:"页面",room:"房间",input:"输入",output:"输出",delta:"增量",reload:"重载",manage:"管理",verify:"验证",token:"令牌",test:"测试",edit:"编辑",apply:"应用",download:"下载",upload:"上传",refresh:"刷新",connect:"连接",export:"导出",import:"导入",reset:"重置",generate:"生成",senders:"发送者",saveas:"另存为"};
function caption(p){
  const words=p.name.replace(/([a-z0-9])([A-Z])/g,"$1_$2").toLowerCase().split(/[._-]/);
  if(p.kind==="listener")return "接收事件";
  if(p.kind==="command")return "处理后端命令";
  if(p.out.some(e=>e.kind==="ipc"))return "请求后端";
  if(words.includes("render")&&words.includes("stream"))return "流式渲染";
  if(words.includes("send")&&words.includes("agent"))return "向代理发送消息";
  if(words.includes("dispatch")&&words.includes("chat"))return "调度对话";
  if(words.includes("send")&&words.includes("message"))return "发送消息";
  if(p.kind==="handler")return "界面触发";
  const verb=words.find(w=>/^(send|submit|dispatch|load|run|save|update|create|read|write|scan|list|get|open|delete|handle|render|persist|fetch|check|execute|query|build|prepare|set|parse|validate|search|sync|init|start|stop|generate|refresh|edit|verify|apply)$/.test(w));
  if(!verb)return title(p);
  const parts=words.filter(w=>w!==verb&&Object.hasOwn(terms,w)).map(w=>terms[w]);
  return parts.length?terms[verb]+parts.join(""):title(p);
}
const make=(tag,cls,text)=>{
  const el=document.createElement(tag);el.className=cls;
  if(text!=null)el.textContent=text;return el;
};
const button=(txt,fn,cls="if-btn")=>{
  const b=make("button",cls,txt);b.type="button";b.onclick=fn;return b;
};
function svg(tag,attrs={}){
  const e=document.createElementNS("http://www.w3.org/2000/svg",tag);
  for(const [k,v] of Object.entries(attrs))e.setAttribute(k,v);
  return e;
}
let serial=0;
export function createFlow({open,initial,onState}){
  const root=make("section","if-root");
  const controls=make("div","if-controls"),plot=make("div","if-plot"),stage=make("div","if-stage");
  const details=make("div","if-details"),find=make("div","if-find"),search=make("input","if-search"),results=make("div","if-results");
  const legend=make("div","if-legend");
  const uid="if"+(++serial);
  let model,map,focus=0,group=0,mode=initial?.mode||"flow",depth=initial?.depth||2;
  let activeEdge=null,zoom=1,panX=0,panY=0,drag,history=[],data=null,selectedSite;
  const move=()=>{stage.style.transform="translate("+panX+"px,"+panY+"px) scale("+zoom+")";};
  const reset=()=>{panX=panY=0;zoom=1;move()};
  function scale(f,x=plot.clientWidth/2,y=plot.clientHeight/2){
    const z=Math.min(2.6,Math.max(.32,zoom*f));
    panX=x-(x-panX)*z/zoom;panY=y-(y-panY)*z/zoom;zoom=z;move();
  }
  const plus=button("+",()=>scale(1.2)),minus=button("−",()=>scale(.82));
  plus.title="放大";minus.title="缩小";
  const tools=make("div","if-zoom");
  tools.append(minus,button("适配",()=>draw()),plus);
  const back=button("←",()=>{const state=history.pop();if(state){restore(state);draw()}});
  back.title="返回上一处";
  let destination=initial?.destination??null,seeking=false;
  let page=0;
  const cycle=button("下一组",()=>{page++;activeEdge=null;draw();});
  cycle.title="查看其余直连功能组";
  const target=button("追到…",()=>{
    if(destination!==null||seeking){destination=null;seeking=false;search.value="";results.hidden=true;draw();return;}
    seeking=true;search.placeholder="选择下游目标";target.textContent="取消";search.focus();suggestions();
  });
  target.title="沿调用方向查找从当前函数到目标函数的最短路径";
  const picker=make("div","if-picker");
  let pickerCtrl=null;
  const closePopovers=()=>{for(const p of root.querySelectorAll(".popover-select-menu:not(.is-hidden)"))p.classList.add("is-hidden");};
  document.addEventListener("click",closePopovers);
  const depthBtn=button("",()=>{depth=depth===2?1:2;draw()});
  search.placeholder="定位功能、函数、事件或文件";search.type="search";search.setAttribute("aria-label",search.placeholder);
  results.hidden=true;
  find.append(search,results);controls.append(back,find,target,depthBtn,picker,cycle);
  plot.append(stage,tools);root.append(controls,plot,legend,details);
  const state=()=>({mode,depth,focus,group,destination});
  function restore(s){({mode,depth,focus,group,destination}=s);activeEdge=null;selectedSite=null;}
  function remember(){history.push(state());if(history.length>60)history.shift();}
  function go(id,site=null){
    if(!model?.points[id])return;page=0;
    remember();destination=null;seeking=false;focus=id;group=map.owner[focus].id;mode="flow";activeEdge=null;selectedSite=site;
    results.hidden=true;search.value="";draw();
  }
  function selectGroup(id,edge=null){
    if(group!==id||mode!=="map")remember();
    destination=null;seeking=false;if(group!==id)page=0;group=id;mode="map";activeEdge=edge;selectedSite=null;draw();
  }
  function suggestions(){
    if(!model)return;
    const term=search.value.trim().toLowerCase();
    const hits=model.order.filter(p=>(p.name+" "+p.file+" "+caption(p)+" "+map.owner[p.id].name).toLowerCase().includes(term));
    hits.sort((a,b)=>Number(b.name.toLowerCase()===term)-Number(a.name.toLowerCase()===term)||Number(b.name.toLowerCase().startsWith(term))-Number(a.name.toLowerCase().startsWith(term)));
    results.replaceChildren();results.hidden=false;
    if(!hits.length)results.append(make("div","if-muted","没有匹配的调用节点"));
    for(const p of hits.slice(0,60)){
      const row=button("",()=>{
        if(!seeking){go(p.id);return;}
        if(p.id===focus||!pathTo(model.points,focus,p.id)){
          results.querySelector(".if-note")?.remove();
          results.prepend(make("div","if-note",p.id===focus?"请选择另一个目标":"没有解析出通往该目标的有向路径"));
          results.scrollTop=0;return;
        }
        remember();destination=p.id;selectedSite=null;seeking=false;results.hidden=true;search.value="";draw();
      },"if-hit");
      row.append(make("b","",caption(p)+" · "+p.name),make("small","",p.file+":"+p.line));results.append(row);
    }
  }
  search.oninput=search.onfocus=suggestions;
  search.onkeydown=e=>{
    if(e.key==="Enter"){e.preventDefault();results.querySelector("button")?.click();}
    if(e.key==="Escape"){results.hidden=true;seeking=false;search.blur();draw();e.stopPropagation();}
  };
  find.onfocusout=e=>{if(!find.contains(e.relatedTarget))results.hidden=true};
  plot.onwheel=e=>{e.preventDefault();const r=plot.getBoundingClientRect();scale(e.deltaY>0?.9:1.1,e.clientX-r.left,e.clientY-r.top)};
  plot.onpointerdown=e=>{
    if(e.button!==0||e.target.closest("button,.if-wire"))return;
    drag=[e.clientX-panX,e.clientY-panY];plot.setPointerCapture(e.pointerId);
  };
  plot.onpointermove=e=>{if(drag){panX=e.clientX-drag[0];panY=e.clientY-drag[1];move()}};
  plot.onpointerup=plot.onpointercancel=()=>{drag=null};
  function source(p,line=p.line){
    const b=button(base(p.file)+":"+line,()=>open?.(p.file,line),"if-source");
    b.title=p.file+":"+line;b.disabled=!open;return b;
  }
  function siteRow(e){
    const a=model.points[e.from],b=model.points[e.to];
    const r=make("div","if-site");
    const jump=button("",()=>go(e.from===focus&&mode==="flow"?e.to:e.from,e),"if-step");
    jump.append(make("span","",a.name),make("em","",label[e.kind]+" →"),make("span","",b.name));
    jump.title=a.name+" → "+b.name;r.append(jump,source(a,e.line));
    return r;
  }
  function showDetails(){
    details.replaceChildren();details.scrollTop=0;
    const bar=make("div","if-evidence"),list=make("div","if-sites");
    let sites;
    if(mode==="map"){
      const g=map.list[group];
      const links=[...g.in,...g.out].sort((a,b)=>weight(b.sites[0])-weight(a.sites[0])||b.sites.length-a.sites.length);
      sites=activeEdge?activeEdge.sites:[...links.map(e=>e.sites[0]),...links.flatMap(e=>e.sites.slice(1)),...g.internal];
      bar.append(make("b","",activeEdge?map.list[activeEdge.from].name+" → "+map.list[activeEdge.to].name:g.name),
        make("span","if-muted",sites.length+" 处调用"));
      if(activeEdge)bar.append(button("全部关联",()=>selectGroup(group)));
      if(sites.length)bar.append(button("展开调用链 →",()=>go(sites[0].from,sites[0]),"if-btn is-primary"));
    }else{
      const p=model.points[focus];
      bar.append(make("b","",p.name),source(p),make("span","if-muted",p.in.length+" 上游 · "+p.out.length+" 下游"));
      sites=destination!==null?pathTo(model.points,focus,destination)?.edges||[]:[...p.in,...p.out];
      if(selectedSite)sites=[selectedSite,...sites.filter(s=>s!==selectedSite)];
    }
    details.append(bar,list);
    let offset=0;
    const more=button("更多调用 ↓",appendRows);
    function appendRows(){
      more.remove();
      for(const e of sites.slice(offset,offset+40))list.append(siteRow(e));
      offset+=40;if(offset<sites.length)list.append(more);
    }
    appendRows();
  }
  function canvas(w,h){
    const layer=svg("svg",{width:w,height:h,viewBox:"0 0 "+w+" "+h});
    const defs=svg("defs");
    for(const key of ["in","out","event","muted"]){
      const m=svg("marker",{id:uid+key,viewBox:"0 0 10 10",refX:9,refY:5,markerWidth:7,markerHeight:7,orient:"auto-start-reverse",markerUnits:"userSpaceOnUse"});
      m.append(svg("path",{d:"M 0 0 L 10 5 L 0 10 Z",fill:"var(--if-"+key+")"}));defs.append(m);
    }
    layer.append(defs);stage.replaceChildren(layer);
    stage.style.width=w+"px";stage.style.height=h+"px";
    zoom=Math.min(1.15,(plot.clientWidth-12)/w,(plot.clientHeight-12)/h);
    panX=(plot.clientWidth-w*zoom)/2;panY=(plot.clientHeight-h*zoom)/2;move();
    return layer;
  }
  function wire(layer,d,key,thick,fn,hint){
    const path=svg("path",{d,fill:"none",stroke:"var(--if-"+key+")","stroke-width":thick,"marker-end":"url(#"+uid+key+")","stroke-dasharray":key==="event"?"5 4":"none"});
    layer.append(path);
    if(!fn)return;
    const hit=svg("path",{d,fill:"none",stroke:"transparent","stroke-width":13,class:"if-wire"});
    const t=svg("title",{});t.textContent=hint;hit.append(t);
    hit.onpointerenter=()=>path.setAttribute("stroke-width",thick+2);
    hit.onpointerleave=()=>path.setAttribute("stroke-width",thick);
    hit.onclick=fn;layer.append(hit);
  }
  function drawMap(){
    const g=map.list[group],narrow=plot.clientWidth<560;
    const w=narrow?520:1030,h=narrow?760:530;
    const layer=canvas(w,h);
    const count=narrow?8:12,pages=Math.max(1,Math.ceil(g.ties.size/count));
    page%=pages;
    cycle.hidden=pages<=1;cycle.textContent="换一组 "+(page+1)+"/"+pages;
    const peers=map.list.filter(x=>x!==g&&g.ties.has(x)).sort((a,b)=>(g.ties.get(b)||0)-(g.ties.get(a)||0)).slice(page*count,(page+1)*count);
    const positions=new Map([[g.id,[w/2,h/2]]]);
    const total=Math.max(1,peers.length);
    peers.forEach((p,i)=>{
      const angle=2*Math.PI*i/total-Math.PI/2;
      positions.set(p.id,[w/2+Math.cos(angle)*(w/2-87),h/2+Math.sin(angle)*(h/2-55)]);
    });
    const near=e=>e.from===group||e.to===group;
    const shown=map.links.filter(e=>positions.has(e.from)&&positions.has(e.to));
    shown.sort((a,b)=>Number(near(a))-Number(near(b)));
    for(const e of shown){
      const [x,y]=positions.get(e.from),[x2,y2]=positions.get(e.to);
      const dx=x2-x,dy=y2-y,r=Math.hypot(dx,dy),ux=dx/r,uy=dy/r;
      const off=(id)=>Math.min((id===group?90:69)/Math.abs(ux),(id===group?43:30)/Math.abs(uy));
      const a=off(e.from),b=off(e.to)+4;
      const key=!near(e)?"muted":e.to===group?"in":"out";
      const bend=near(e)?16:9;
      const d="M"+(x+ux*a)+" "+(y+uy*a)+" Q "+((x+x2)/2-uy*bend)+" "+((y+y2)/2+ux*bend)+" "+(x2-ux*b)+" "+(y2-uy*b);
      wire(layer,d,key,activeEdge===e?5:near(e)?1.4+Math.min(2,Math.log10(e.sites.length)):0.7,
        near(e)?()=>selectGroup(group,e):null,map.list[e.from].name+" → "+map.list[e.to].name+" · "+e.sites.length+" 处");
    }
    for(const p of [g,...peers]){
      const [x,y]=positions.get(p.id),main=p===g;
      const node=button("",()=>main?go(model.order.find(q=>map.owner[q.id]===p)?.id):selectGroup(p.id),"if-module"+(main?" is-center":!g.ties.has(p)?" is-muted":""));
      node.style.left=x+"px";node.style.top=y+"px";
      const from=p.out.find(e=>e.to===group),to=p.in.find(e=>e.from===group);
      node.append(make("b","",p.name),make("small","",main?p.members.length+" 个节点 · 展开 ↗":
        [from&&("输入 "+from.sites.length),to&&("输出 "+to.sites.length)].filter(Boolean).join(" · ")||p.members.length+" 个节点"));
      node.title=[...new Set(p.members.map(q=>q.file))].slice(0,12).join("\n");
      stage.append(node);
    }
    legend.textContent="蓝色调入 · 绿色调出 · 显示 "+peers.length+"/"+g.ties.size+" 个直连功能组 · 选择连线查看源码";
  }
  function drawFlow(){
    const narrow=plot.clientWidth<680;
    const view=(destination!==null?pathTo(model.points,focus,destination):null)||neighborhood(model.points,focus,depth,narrow?2:4);
    const cols=[...view.columns.keys()].sort((a,b)=>a-b);
    const largest=Math.max(...[...view.columns.values()].map(a=>a.length));
    const dx=narrow?159:230,dy=narrow?107:101;
    const w=narrow?dx*largest+12:dx*cols.length-24;
    const h=narrow?dy*cols.length+6:dy*largest+52;
    const layer=canvas(w,h),pos=new Map();
    cols.forEach((col,i)=>{
      const ids=view.columns.get(col);
      ids.forEach((id,j)=>{
        const x=narrow?w/2+(j-(ids.length-1)/2)*dx:w/2+(i-(cols.length-1)/2)*dx;
        const y=narrow?h/2+(i-(cols.length-1)/2)*dy:h/2+12+(j-(ids.length-1)/2)*dy;
        pos.set(id,{x,y,col});
      });
      if(!narrow){
        const header=make("div","if-col",destination!==null?"步骤 "+(col+1):col===0?"当前功能":col<0?"上游 · "+(-col):"下游 · "+col);
        header.style.left=pos.get(ids[0]).x+"px";stage.append(header);
      }
    });
    const boxW=narrow?146:168,boxH=70;
    for(const e of view.edges){
      const a=pos.get(e.from),b=pos.get(e.to);
      const x=a.x+(narrow?0:boxW/2),y=a.y+(narrow?boxH/2:0);
      const u=b.x-(narrow?0:boxW/2+3),v=b.y-(narrow?boxH/2+3:0);
      const mx=(x+u)/2,my=(y+v)/2;
      const d=narrow?"M"+x+" "+y+" C "+x+" "+my+" "+u+" "+my+" "+u+" "+v:"M"+x+" "+y+" C "+mx+" "+y+" "+mx+" "+v+" "+u+" "+v;
      const key=["event","state"].includes(e.kind)?"event":a.col<0?"in":"out";
      wire(layer,d,key,selectedSite===e?3.4:1.8,()=>{selectedSite=e;showDetails();},model.points[e.from].file+":"+e.line+" · "+label[e.kind]);
    }
    for(const [id,{x,y,col}] of pos){
      const p=model.points[id],e=view.edges.find(e=>col<0?e.from===id:e.to===id);
      const node=button("",()=>id===focus?open?.(p.file,p.line):go(id,e),"if-point"+(id===focus?" is-center":""));
      node.dataset.id=id;node.dataset.side=col<0?"in":e?.kind==="event"?"event":"out";
      node.style.left=x+"px";node.style.top=y+"px";node.style.width=boxW+"px";
      const head=make("small","",caption(p));
      const extra=p[col<0?"in":"out"].filter(l=>!view.used.has(col<0?l.from:l.to)).length;
      if(e)head.append(make("span","",label[e.kind]+(extra?" +"+extra:"")));
      node.append(head,make("b","",p.name),make("code","",base(p.file)+":"+p.line));
      node.title=p.name+" · "+p.file+":"+p.line+(id===focus?" · 打开源码":" · 继续追踪");
      stage.append(node);
    }
    legend.textContent=destination!==null?"有向路径 · "+view.edges.length+" 步 · 按下方顺序查看调用位置":"上游调用 → 当前功能 → 下游调用   ·   虚线表示事件或共享状态   ·   +N 其余分支";
  }
  function draw(){
    back.disabled=!history.length;cycle.hidden=true;
    picker.hidden=mode!=="map";pickerCtrl?.setValue(String(group));
    target.hidden=mode==="map";depthBtn.disabled=destination!==null;
    target.textContent=destination!==null?"退出路径":seeking?"取消":"追到…";
    if(!seeking)search.placeholder="定位功能、函数或文件";
    depthBtn.hidden=mode!=="flow";depthBtn.textContent=depth===2?"两层":"一层";
    depthBtn.title="切换上下游展开层数";onState?.(state());
    if(!model?.points.length){
      reset();stage.replaceChildren();details.replaceChildren();legend.textContent="";
      tools.hidden=true;stage.removeAttribute("style");
      stage.append(make("div","if-blank",data?"未找到可定位的调用。可切换到目录依赖查看导入关系。":"正在解析源码中的调用关系…"));return;
    }
    tools.hidden=false;
    if(!plot.clientWidth||!plot.clientHeight)return;
    if(mode==="map")drawMap();else drawFlow();
    showDetails();
  }
  const resize=new ResizeObserver(()=>draw());resize.observe(plot);
  return {root,draw,state,
    openAt(file,line){const found=model?.points.filter(p=>p.file===file&&p.line===line);if(found?.length!==1)return false;go(found[0].id);return true;},
    setMode(next){if(next!==mode){remember();destination=null;seeking=false;results.hidden=true;if(next==="flow"&&map?.list[group]&&map.owner[focus]?.id!==group)focus=model.order.find(q=>map.owner[q.id].id===group).id;mode=next;activeEdge=null;selectedSite=null;}draw()},
    setData(g){
      if(data===g)return;
      const old=model?.points[focus];page=0;seeking=false;
      data=g;model=g?.flow?indexFlow(g.flow):null;map=model?overview(model.points):null;
      focus=model?.points.find(p=>p.file===old?.file&&p.name===old?.name)?.id??model?.points[initial?.focus]?.id??model?.order[0]?.id??0;
      group=map?.list[initial?.group]?.id??map?.owner[focus]?.id??0;
      const groupOptions=(map?.list||[]).map(g=>({value:String(g.id),label:g.name+" · "+g.members.length}));
      if(groupOptions.length){
        pickerCtrl=mountPopoverSelect(picker,{value:String(group),options:groupOptions,placeholder:"切换功能组",compact:true,dropDirection:"down",onChange:(v)=>selectGroup(Number(v))});
        picker.querySelector(".popover-select-trigger")?.setAttribute("aria-label","切换功能组");
      }else{pickerCtrl=null;picker.replaceChildren();}
      if(!initial||!model?.points[destination])destination=null;
      history=[];activeEdge=null;selectedSite=null;initial=null;search.value="";results.hidden=true;draw();
    },
    highlight(path){
      for(const n of stage.querySelectorAll(".if-point")){
        if(model.points[n.dataset.id].file.toLowerCase()===path.toLowerCase())n.animate([{boxShadow:"0 0 0 4px var(--gold)"},{boxShadow:"none"}],2200);
      }
    },
    destroy(){resize.disconnect();document.removeEventListener("click",closePopovers);}
  };
}
