import {el,button,input,page,report,textTime,jsonObject,table} from "./ui.mjs";
import {modify,numeric} from "./data.mjs";
export function mountExperiments(root,project){
  const {head,content,status}=page(root,"实验记录");let disposed=false,selected=null,editing=false;
  const refresh=report(status,async()=>{
    const runs=(await project.read("runs")??[]).slice().reverse();
    if(disposed||editing)return;
    content.replaceChildren();
    if(!runs.length){content.append(el("p","使用运行或调试启动第一次实验。"));return;}
    const list=el("div",null,"quaere-list");
    for(const r of runs){
      const b=button((r.title||r.id)+" · "+(r.state||"运行中"),()=>{selected=r.id;refresh();});
      b.classList.toggle("active",r.id===selected);list.append(b);
    }
    content.append(list);
    const r=runs.find(r=>r.id===selected)||runs[0];selected=r.id;
    const meta=el("dl",null,"quaere-meta");
    for(const [k,v] of [["ID",r.id],["命令",r.command],["目录",r.cwd],["开始",textTime(r.startedAt)],["结束",textTime(r.endedAt)],["退出码",r.exitCode],["Git",r.revision]]){
      if(v!=null&&v!=="")meta.append(el("dt",k),el("dd",String(v)));
    }
    content.append(meta);
    const form=el("div",null,"quaere-form");
    const title=input("名称",r.title),group=input("实验组",r.group),params=input("参数 / 配置（JSON）",JSON.stringify(r.parameters||{},null,2),true),
      metrics=input("指标（JSON）",JSON.stringify(r.metrics||{},null,2),true),sources=input("数据与输出文件（每行一个项目相对路径）",(r.sources||[]).join("\n"),true),
      note=input("实验结论",r.note,true);
    for(const f of [title,group,params,metrics,sources,note]){
      form.append(f.wrap);f.control.oninput=()=>{editing=true;};
    }
    form.append(button("保存",report(status,async()=>{
      const p=jsonObject(params.control.value,"参数"),m=jsonObject(metrics.control.value,"指标");
      if(Object.values(m).some(v=>numeric(v)===null))throw Error("指标必须是有限数值");
      await modify(project,"runs",[],all=>all.map(x=>x.id===r.id?{...x,title:title.control.value||x.command,group:group.control.value,parameters:p,metrics:m,sources:sources.control.value.split(/\r?\n/).map(s=>s.trim()).filter(Boolean),note:note.control.value}:x));
      editing=false;await refresh();
    }),true),button("取消编辑",()=>{editing=false;refresh();}));
    content.append(form);
    for(const source of r.sources||[])content.append(button(source,report(status,()=>project.openFile(source))));
    if(r.output){const details=el("details"),summary=el("summary","运行输出");details.append(summary,el("pre",typeof r.output==="string"?r.output:JSON.stringify(r.output,null,2)));content.append(details);}
    const columns=["实验","状态",...new Set(runs.flatMap(x=>Object.keys(x.metrics||{})))];
    if(columns.length>2)content.append(el("h4","实验对比"),table(runs.map(x=>({"实验":x.title,"状态":x.state,...x.metrics})),columns));
  });
  head.append(button("刷新",()=>{editing=false;refresh();}));refresh();
  return {refresh,dispose(){disposed=true;}};
}
