import { api } from "../api.js";
import { sanitizeVisibleText, changeRelativePath } from "./herdr-changes.js";
import { openCodePreview } from "./project-files.js";
import { sendProjectContext } from "./project-context.js";
import { cleanOutput, taskLocation } from "./task-output.js";

const bad = state => ["FAILURE","ERROR","TIMED_OUT","ACTION_REQUIRED","STARTUP_FAILURE","CANCELLED"]
  .includes(String(state).toUpperCase());
const pending = state => ["PENDING","EXPECTED","IN_PROGRESS","QUEUED","REQUESTED","WAITING"]
  .includes(String(state).toUpperCase());
const visible = value => sanitizeVisibleText(value ?? "");
const error = e => visible(e?.message || e);
const short = oid => String(oid || "").slice(0,12);

export function createGitHubChecks({cwd,target,version,invoke,el,btn}) {
  const root=el("div",null,"gr-checks");
  const button=btn("刷新 PR / CI",()=>void refresh());
  const status=el("small"), summary=el("div"), details=el("div",null,"gr-evidence");
  status.setAttribute("role","status");
  root.append(button,status,summary,details);
  const repo=version.remote;
  let closed=false, timer, activeHead, activePR, revision=0;
  const valid=()=>!closed && root.isConnected && (!target || target.same());
  const row=(label,failed=false)=>el("div",visible(label),failed?"gr-run br-bad":"gr-run");
  function link(parent,url) {
    if (!url) return;
    const copy=btn("复制链接",async()=>{
      try {await api.copyText(url);copy.textContent="已复制";}
      catch(e) {status.textContent=error(e);}
    });
    copy.title=visible(url);
    parent.append(copy);
  }
  function handoff(parent,title,body,locations=[]) {
    if (!target) return;
    const head=activeHead, pr=activePR;
    parent.append(btn("交给 Agent",()=>{
      if (!valid() || head!==activeHead || pr!==activePR) {status.textContent="审阅对象已变化，请刷新。";return;}
      const instruction="请根据以下 GitHub 证据核对项目状态，分析原因并给出可验证的修复建议。";
      void sendProjectContext({target,cwd,title,instruction,
        details:[repo,pr ? version.branch+" → "+pr.base : version.branch,"GitHub "+head,"本地 HEAD "+version.head,body].join("\n"),
        locations:head===version.head ? locations : [],
      }).catch(e=>{status.textContent=error(e);});
    }));
  }
  function source(parent,loc) {
    if (!loc || activeHead!==version.head) return;
    parent.append(btn(`${loc.path}:${loc.line}`,()=>openCodePreview(cwd,loc.path,loc)));
  }
  async function read(action,selection,render) {
    const stamp=++revision;
    details.textContent="正在读取…";
    try {
      const response=await invoke(action,{selection});
      if (!valid() || stamp!==revision) return;
      details.replaceChildren();
      render(response);
      details.scrollIntoView({block:"nearest"});
    } catch(e) {
      if (valid() && stamp===revision) details.replaceChildren(el("small",error(e),"br-bad"));
    }
  }
  function log(run,url) {
    const selection={number:run.id,attempt:run.run_attempt,head:activeHead};
    void read("actions_log",selection,result=>{
      const text=visible(cleanOutput(result.text));
      const title=`${run.name} · #${run.id} · 第 ${run.run_attempt} 次`;
      const bar=row(title);
      details.append(bar);
      if (!text.trim()) { details.append(el("small","该次运行没有可读取的失败步骤日志。")); return; }
      if (result.truncated) details.append(el("small","显示失败日志末尾 128 KiB。"));
      details.append(el("pre",text));
      const locations=[];
      if (activeHead===version.head) {
        for (const line of text.split("\n")) {
          const loc=taskLocation(cwd,line.split("\t").at(-1).replace(/^\d{4}-\d\d-\d\dT\S+\s+/,""));
          if (!loc || locations.some(item=>item.path===loc.path && item.line===loc.line)) continue;
          locations.push(loc);
          source(bar,loc);
          if (locations.length===3) break;
        }
      }
      handoff(bar,title,[title,url,text].join("\n"),locations);
    });
  }
  function comments(pr) {
    void read("pr_comments",{number:pr.number,head:pr.head,base:pr.base},data=>{
      const heading=`#${pr.number} · 评审与评论`;
      details.append(el("strong",heading));
      function notes(group,title,thread) {
        const nodes=group?.nodes || [];
        if (group?.totalCount>nodes.length) details.append(el("small",`${title}仅显示最近 ${nodes.length}/${group.totalCount} 条`));
        for (const item of nodes) {
          const who="@"+(item.author?.login || "已删除用户");
          const path=thread?.path;
          const position=path ? path+":"+(thread.line || thread.originalLine || "—") : "";
          const label=[who,item.state,item.submittedAt || item.createdAt,short(item.commit?.oid),
            position,thread && (thread.isResolved ? "已解决" : "待处理"),thread?.isOutdated && "已过时"].filter(Boolean).join(" · ");
          const card=el("article",null,"gr-note");
          card.append(el("small",visible(label)),el("div",visible(item.bodyText)));
          const location=path && !thread.isOutdated && thread.diffSide==="RIGHT" && thread.line>0
            && changeRelativePath(cwd,path) ? {path,line:thread.line} : null;
          source(card,location);
          if (item.bodyText) handoff(card,heading,[pr.url,label,item.bodyText].join("\n"),location?[location]:[]);
          details.append(card);
        }
      }
      notes(data.reviews,"评审");
      notes(data.comments,"评论");
      const threads=data.reviewThreads?.nodes || [];
      if (data.reviewThreads?.totalCount>threads.length) details.append(el("small",`显示最近 ${threads.length}/${data.reviewThreads.totalCount} 个讨论`));
      for (const thread of threads) notes(thread.comments,"讨论回复",thread);
      if (!details.querySelector("article")) details.append(el("small","暂无评审或评论。"));
    });
  }
  function render(data) {
    summary.replaceChildren();
    const pr=data.pr;
    if (data.actionHead!==activeHead || pr?.number!==activePR?.number || pr?.base!==activePR?.base) {
      activePR=pr;
      ++revision;
      details.replaceChildren();
      activeHead=data.actionHead;
    }
    if (data.pr_error) summary.append(row(data.pr_error,true));
    else if (pr) {
      const phase=({OPEN:"开放",MERGED:"已合并",CLOSED:"已关闭"})[pr.state] || pr.state;
      const title=`#${pr.number} · ${pr.title || phase}`;
      const header=row(title);
      header.append(btn("评审与评论",()=>comments(pr)));
      link(header,pr.url);
      summary.append(header,row([version.branch+" → "+pr.base,pr.author && "@"+pr.author,phase,pr.draft && "草稿",pr.review,pr.merge,pr.mergeable]
        .filter(Boolean).join(" · ")));
      if (!pr.current) summary.append(row("远端 PR 提交与本地 HEAD 不同，以下检查和日志属于远端提交。",true));
      summary.append(row("Checks · "+(pr.ci || "未报告")+" · "+short(pr.head),bad(pr.ci)));
      for (const check of pr.checks) {
        const label=check.name+" · "+check.state;
        const item=row(label,bad(check.state));
        link(item,check.url);
        if (bad(check.state)) handoff(item,title,[pr.url,label,check.url].filter(Boolean).join("\n"));
        summary.append(item);
      }
      if (pr.total>pr.checks.length) summary.append(el("small",`已显示 ${pr.checks.length}/${pr.total} 项检查`));
    } else if (version.branch!==version.base) {
      summary.append(row(data.more?"近期记录未匹配到同仓库 PR，仍有更早记录。":"没有匹配当前分支的 PR。"));
    }
    summary.append(el("strong","Actions · "+short(activeHead)));
    if (data.actions_error) summary.append(row(data.actions_error,true));
    if (data.actions_error || data.pr_error) summary.append(el("small","请确认已安装 GitHub CLI、执行 gh auth login 并有对应仓库的读取权限。"));
    const runs=data.actions?.items || [];
    for (const run of runs) {
      const state=run.conclusion || run.status;
      const item=row(`${run.name} · ${run.event} · ${state} · 第 ${run.run_attempt} 次`,bad(state));
      const url=`https://github.com/${repo}/actions/runs/${run.id}/attempts/${run.run_attempt}`;
      if (bad(state)) item.append(btn("失败日志",()=>log(run,url)));
      link(item,url);
      summary.append(item);
    }
    if (data.actions?.total===0) summary.append(el("small","本次提交暂无 Actions 记录。"));
    if (data.actions?.total>runs.length) summary.append(el("small",`显示最近 ${runs.length}/${data.actions.total} 次运行`));
    return pending(pr?.ci) || pr?.checks.some(check=>pending(check.state)) || runs.some(run=>pending(run.status));
  }
  function schedule() {
    clearTimeout(timer);
    timer=setTimeout(()=>{
      if (!valid()) return;
      if (document.hidden || !root.getClientRects().length) schedule();
      else void refresh();
    },30000);
  }
  async function refresh() {
    if (!valid() || button.disabled) return;
    clearTimeout(timer);
    button.disabled=true;
    status.textContent="正在查询 GitHub…";
    try {
      const data=await invoke("pr_status");
      if (!valid()) return;
      const running=render(data);
      status.textContent=running ? "检查进行中，面板可见时自动刷新" : "更新于 "+new Date().toLocaleTimeString();
      if (running) schedule();
    } catch(e) {
      if (valid()) {status.textContent=error(e);summary.replaceChildren();details.replaceChildren();++revision;}
    } finally { button.disabled=false; }
  }
  return {root,refresh,version,close(){closed=true;clearTimeout(timer);}};
}
