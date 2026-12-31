import {el,button,input,select,page,report} from "./ui.mjs";
import {modify} from "./data.mjs";
const empty=()=>({papers:[],edges:[]});
const relationNames={cites:"引用",supports:"支持",contradicts:"反驳",method:"方法",evidence:"实验依据",related:"相关"};
const ns="http://www.w3.org/2000/svg";
function svg(tag,attrs,text){const n=document.createElementNS(ns,tag);for(const [k,v] of Object.entries(attrs))n.setAttribute(k,v);if(text!=null)n.textContent=text;return n;}
function drawGraph(nodes,edges,onSelect){
  if(!nodes.length)return el("p","添加文献后建立关系图。");
  const width=480,height=Math.max(300,Math.ceil(nodes.length/8)*250);
  const canvas=svg("svg",{viewBox:`0 0 ${width} ${height}`,class:"quaere-graph","aria-label":"文献与实验逻辑图",role:"img"});
  const pos=new Map(nodes.map((v,i)=>{const a=i/nodes.length*Math.PI*2-Math.PI/2;return[v.id,[width/2+Math.cos(a)*(width/2-88),height/2+Math.sin(a)*(height/2-42)]];}));
  for(const edge of edges){
    if(!pos.has(edge.from)||!pos.has(edge.to))continue;
    const [x1,y1]=pos.get(edge.from),[x2,y2]=pos.get(edge.to);
    const line=svg("line",{x1,y1,x2,y2,stroke:edge.type==="contradicts"?"#cb6b75":"#79a7dc","stroke-width":1.4,"stroke-opacity":.75});
    line.append(svg("title",{},(relationNames[edge.type]||edge.type)+"："+(edge.note||"")));canvas.append(line);
    const angle=Math.atan2(y2-y1,x2-x1), tip=[x2-Math.cos(angle)*16,y2-Math.sin(angle)*16];
    canvas.append(svg("path",{d:`M${tip[0]-Math.cos(angle-.45)*10} ${tip[1]-Math.sin(angle-.45)*10}L${tip[0]} ${tip[1]}L${tip[0]-Math.cos(angle+.45)*10} ${tip[1]-Math.sin(angle+.45)*10}`,stroke:"currentColor",fill:"none",opacity:.55}));
    canvas.append(svg("text",{x:(x1+x2)/2,y:(y1+y2)/2-4,fill:"currentColor","font-size":10,"text-anchor":"middle"},relationNames[edge.type]||edge.type));
  }
  for(const node of nodes){
    const [x,y]=pos.get(node.id),g=svg("g",{role:"button",tabindex:0,"aria-label":node.title,style:"cursor:pointer"});
    g.append(svg("circle",{cx:x,cy:y,r:14,fill:node.kind==="run"?"#8b75cd":"#5597da","fill-opacity":.68,stroke:"currentColor","stroke-width":.8}),
      svg("text",{x,y:y+29,"font-size":11,"text-anchor":"middle",fill:"currentColor"},node.title.length>18?node.title.slice(0,17)+"…":node.title),svg("title",{},node.title));
    g.onclick=()=>onSelect(node);g.onkeydown=e=>{if(e.key==="Enter"||e.key===" "){e.preventDefault();onSelect(node);}};canvas.append(g);
  }
  return canvas;
}
function bibtex(papers){
  const field=(name,value)=>value? "  "+name+" = {"+String(value).replace(/[{}]/g,"")+"},\n":"";
  return papers.map(p=>"@misc{"+(p.key||p.id)+",\n"+field("title",p.title)+field("author",p.authors)+field("year",p.year)+field("howpublished",p.venue)+field("doi",p.doi)+field("eprint",p.arxiv)+field("file",p.path)+"}\n").join("\n");
}
export function mountLiterature(root,project){
  const {head,content,status}=page(root,"文献库 · 逻辑图");let chosen=null,disposed=false,dirty=false;
  const search=input("搜索",""),tabs=el("div",null,"quaere-actions"),body=el("div");let mode="library";
  content.append(search.wrap,tabs,body);
  const refresh=report(status,async()=>{
    const lib=await project.read("library")??empty(),runs=await project.read("runs")??[];
    if(disposed||dirty)return;body.replaceChildren();
    const papers=lib.papers, nodes=[...papers.map(p=>({...p,kind:"paper"})),...runs.map(r=>({id:"run:"+r.id,title:r.title||r.id,kind:"run",run:r}))];
    if(mode==="graph"){
      body.append(drawGraph(nodes,lib.edges,node=>{
        if(node.kind==="paper"){chosen=node.id;mode="library";refresh();}
        else{detail.replaceChildren(el("h4",node.title),el("p",node.run.command),el("pre",JSON.stringify(node.run.metrics||{},null,2)),el("p",node.run.note||""));}
      }));
      const detail=el("div");body.append(detail);
      const options=nodes.map(p=>[p.id,p.title]),from=select("来源",options),to=select("目标",options),relation=select("关系",Object.entries(relationNames)),note=input("依据（页码、链接、实验说明）");
      const form=el("div",null,"quaere-form");
      for(const f of [from,to,relation,note])form.append(f.wrap);
      form.append(button("添加关系",report(status,async()=>{
        if(!from.control.value||!to.control.value||from.control.value===to.control.value)throw Error("请选择不同的来源和目标");
        await modify(project,"library",empty(),data=>{data.edges.push({id:crypto.randomUUID(),from:from.control.value,to:to.control.value,type:relation.control.value,note:note.control.value});return data;});await refresh();
      }),true));body.append(form);
      for(const edge of lib.edges){
        const row=el("div",null,"quaere-edge");
        row.append(el("span",`${nodes.find(n=>n.id===edge.from)?.title||edge.from} → ${relationNames[edge.type]} → ${nodes.find(n=>n.id===edge.to)?.title||edge.to}`),el("small",edge.note||""),button("移除",report(status,async()=>{await modify(project,"library",empty(),data=>({...data,edges:data.edges.filter(e=>e.id!==edge.id)}));await refresh();})));
        body.append(row);
      }
      return;
    }
    const query=search.control.value.toLowerCase(), filtered=papers.filter(p=>[p.title,p.authors,p.doi,p.arxiv,p.venue,p.tags,p.path].join(" ").toLowerCase().includes(query));
    const list=el("div",null,"quaere-list");for(const p of filtered){const b=button(p.title,()=>{chosen=p.id;refresh();});b.classList.toggle("active",chosen===p.id);list.append(b);}body.append(list);
    const p=papers.find(x=>x.id===chosen)||{};
    const fields={title:"标题",authors:"作者",year:"年份",venue:"期刊 / 会议",doi:"DOI",arxiv:"arXiv",key:"引用键",tags:"标签",path:"项目中文献文件（PDF 等）",note:"摘录 / 页码 / 笔记"};
    const form=el("div",null,"quaere-form"),controls={};
    for(const [name,label] of Object.entries(fields)){const f=input(label,p[name],name==="note");controls[name]=f.control;f.control.oninput=()=>{dirty=true;};form.append(f.wrap);}
    form.append(button("浏览项目文件",report(status,async()=>{
      const browse=el("div",null,"quaere-list");
      async function directory(relative="."){
        const entries=(await project.list(relative)).entries||[];browse.replaceChildren();
        if(relative!==".")browse.append(button("上一级",()=>directory(relative.split("/").slice(0,-1).join("/")||".").catch(e=>status.textContent=String(e))));
        for(const e of entries){const file=(relative==="."?"":relative+"/")+e.name;
          if(e.dir)browse.append(button("▸ "+e.name,report(status,()=>directory(file))));
          else if(/\.(pdf|md|txt|html|docx|epub)$/i.test(e.name))browse.append(button(e.name,()=>{controls.path.value=file;dirty=true;browse.remove();}));
        }
      }
      body.append(browse);await directory();
    })),button("保存",report(status,async()=>{
      const record=Object.fromEntries(Object.entries(controls).map(([k,v])=>[k,v.value.trim()]));
      if(!record.title)throw Error("请输入文献标题");
      if(record.path){await project.preview(record.path);}
      record.id=p.id||crypto.randomUUID();chosen=record.id;
      await modify(project,"library",empty(),data=>{const old=data.papers.findIndex(it=>it.id===record.id);if(old>=0)data.papers[old]=record;else data.papers.push(record);return data;});
      dirty=false;await refresh();
    }),true),button("取消编辑",()=>{dirty=false;refresh();}));
    if(p.path)form.append(button("打开原文",report(status,()=>project.openFile(p.path))));
    body.append(form);
  });
  search.control.oninput=()=>{if(!dirty)refresh();};
  tabs.append(button("文献",()=>{if(!dirty){mode="library";refresh();}}),button("关系图",()=>{if(!dirty){mode="graph";refresh();}}),button("新增文献",()=>{if(!dirty){chosen=null;mode="library";refresh();}}));
  head.append(button("BibTeX",report(status,async()=>{const lib=await project.read("library")??empty();const data=el("textarea",null,"input");data.rows=6;data.value=bibtex(lib.papers);body.append(data);data.select();})),button("刷新",()=>{dirty=false;refresh();}));
  refresh();return{refresh,dispose(){disposed=true;}};
}
