import { openGitReview } from "./git-review.js";
import { api, isTauriEnv } from "../api.js";
import { escapeHtml as esc } from "../store.js";
import { showConfirmDialog } from "../ui-utils.js";

const events = { SessionStart:"创建会话", TurnStart:"开始一轮", ToolCall:"调用工具", TurnEnd:"结束一轮", SessionEnd:"删除会话" };
const time = ms => new Date(ms).toLocaleTimeString("zh-CN", {hour12:false});
const error = e => String(e?.message || e);

export function initAgentWorkspace(root, openProject, onBack, recipientsFor) {
  root.innerHTML=`<div class="br-wrap">
    <header><div style="display:flex;align-items:center;gap:8px">${onBack ? '<button class="btn btn-sm" data-back>← 返回</button>' : ""}<h2></h2></div><button class="btn btn-sm" data-refresh>刷新</button></header>
    <div role="status" class="br-message"></div>
    <div data-pane="trees" hidden>
      <h3>仓库目录</h3><div class="br-line"><input class="input" aria-label="仓库目录" data-root placeholder="选择项目或已有工作树"><button class="btn btn-sm" data-pick>浏览</button><button class="btn btn-sm" data-list>读取</button></div>
      <div data-rows></div><div data-review-host></div>
      <form data-add hidden>
        <h3>添加工作树</h3><small data-source></small>
        <div class="br-line"><select class="input" name="mode" aria-label="分支模式"><option value="create">从 HEAD 新建分支</option><option value="checkout">已有本地分支</option></select>
          <input class="input" name="branch" aria-label="分支名" placeholder="分支名，如 feat/search" required></div>
        <div class="br-line"><input class="input" name="dest" aria-label="新目录" placeholder="新目录的绝对路径" required><button type="button" class="btn btn-sm" data-dest>浏览</button>
        <button class="btn btn-sm btn-primary" type="submit">创建工作树</button></div>
        <p>未提交改动不会复制；移除工作树保留分支。</p>
      </form>
    </div>
    <div data-pane="hooks" hidden>

      <form data-rules hidden></form>
      <details><summary>Hook 配置参考</summary>
        <p>创建或分叉会话时触发 SessionStart，删除时触发 SessionEnd。每轮对话另有开始和结束通知，工具通知来自客户端上报及 Bridge。按顺序异步执行，单次限时 10 秒，不阻塞对话。</p>
        <p>使用可信程序的绝对路径。脚本请填写解释器路径，参数为 JSON 字符串数组。工作目录为程序所在目录。</p>
        <code>["D:\\\\scripts\\\\notify.py"]</code>
        <p>从环境变量 ASTRISM_HOOK_EVENT 读取 JSON。字段包括 event、timestamp_ms、session_id、agent、cwd、tool 和 result。Bridge 调用标记为 mcp。事件不含消息和工具参数。</p>
      </details>
      <h3>最近执行</h3><div data-recent></div>
    </div></div>`;
  let closeReview;
  const q = selector => root.querySelector(selector);
  const repo=q("[data-root]"), form=q("[data-add]"), rules=q("[data-rules]");
  let tab="", timer, version=0, loaded=false, busy=false, rows=[], listed="", autoDest="";
  let generation=0, pendingList=false;
  function say(text="",bad=false){
    q(".br-message").textContent=text;
    q(".br-message").classList.toggle("br-bad",bad);
  }
  function showHooks(data){
    if(!loaded){
      rules.innerHTML=Object.entries(events).map(([key,label])=>{
        const rule=data.rules[key]||{};
        return `<fieldset><label><input type="checkbox" name="${key}" ${rule.enabled?"checked":""}> ${label} <code>${key}</code></label>
        <div class="br-line"><input class="input" name="${key}Program" aria-label="${label}程序" value="${esc(rule.program)}" placeholder="可执行程序的绝对路径">
        <input class="input" name="${key}Args" aria-label="${label}参数" value="${esc(JSON.stringify(rule.args||[]))}" placeholder="参数数组 []"></div></fieldset>`;
      }).join("")+'<button class="btn btn-sm btn-primary" type="submit">保存 Hooks</button>';
      rules.hidden=false;
      loaded=true;
    }
    q("[data-recent]").innerHTML=(data.dropped?`<p class="br-bad">队列已满，跳过 ${data.dropped} 次通知</p>`:"")+
      (data.recent.map(r=>`<div class="br-row"><small>${time(r.time)}</small><code>${esc(r.event)}</code><span class="${r.status==="成功"?"br-ok":"br-bad"}">${esc(r.status)}</span></div>`).join("")||"<p>暂无执行记录</p>");
    if(data.error) say(data.error,true);
  }
  async function refresh(){
    clearTimeout(timer);
    const id=++version;
    if(tab==="trees") return trees();
    if(!tab)return;
    try {
      if (root.closest(".view-panel")?.classList.contains("is-hidden") || document.hidden) return;
      const data=await api.agentHooks();
      if(id===version)showHooks(data);
    }catch(e){if(id===version)say(error(e),true)}
    finally { if(id===version)timer=setTimeout(refresh,3000); }
  }
  rules.onsubmit=async e=>{
    e.preventDefault();
    const config={};
    const button=rules.querySelector("button");
    try{
      for(const [key,label] of Object.entries(events)){
        let args;
        try{args=JSON.parse(rules.elements[key+"Args"].value.trim()||"[]")}catch{}
        if(!Array.isArray(args)||args.some(a=>typeof a!=="string"))throw Error(label+"参数需要 JSON 字符串数组");
        config[key]={enabled:rules.elements[key].checked,program:rules.elements[key+"Program"].value.trim(),args};
      }
      button.disabled=true;
      await api.agentHooks(config);
      if(tab==="hooks")say("已保存到本机，后续事件生效");
    }catch(e){say(error(e),true)}finally{button.disabled=false}
  };
  function renderRows(){
    q("[data-rows]").innerHTML=rows.map((r,i)=>`<div class="br-row">
      <div><b>${esc(r.branch||"分离 HEAD")}</b> <small>${esc(r.head.slice(0,12))} ${r.primary?"主工作树":""} ${r.current?"当前":""} ${r.locked?"锁定":""} ${r.missing?"路径失效":""}</small><code>${esc(r.path)}</code></div>
      ${!r.missing&&!r.bare?`<button class="btn btn-sm" data-workbench="${i}">打开工作区</button><button class="btn btn-sm" data-inspect="${i}">审阅</button><button class="btn btn-sm" data-open="${i}">新对话</button>`:""}
      ${!r.current&&!r.primary&&!r.locked&&!r.missing&&!r.bare?`<button class="btn btn-sm" data-remove="${i}">移除</button>`:""}
    </div>`).join("");
    const source=rows.find(r=>r.current);
    q("[data-source]").textContent=source ? `当前来源 ${source.branch||"分离 HEAD"} @ ${source.head.slice(0,12)} · ${source.path}` : "";
    form.hidden=!source;
  }
  function resetTrees(){
    generation++;
    closeReview?.();
    rows=[];listed="";autoDest="";
    form.reset();renderRows();
  }
  async function trees(action="list",path=null,branch=null,target=null){
    const cwd=repo.value.trim(), id=generation;
    if(busy){if(action==="list")pendingList=true;return}
    if(!cwd){resetTrees();return}
    if(action!=="list" && (cwd!==listed || target&&!rows.includes(target))){
      say("工作树列表已变化，请刷新再确认",true);return;
    }
    const expected=action==="list" ? null : {
      current:rows.find(r=>r.current),primary:rows.find(r=>r.primary),target,
    };
    busy=true;
    q('[data-pane="trees"]').inert=true;
    say("正在读取 Git…");
    try{
      const result=await api.worktrees(cwd,action,path,branch,expected);
      if(id!==generation||tab!=="trees"||repo.value.trim()!==cwd)return;
      rows=result;listed=cwd;
      renderRows();
      if(action==="create"||action==="checkout"){form.reset();autoDest=""}
      say(action==="list"||action==="open"?"":action==="remove"?"已移除工作树，分支已保留":"工作树已创建，点击新对话即可使用");
      return true;
    }catch(e){
      if(id!==generation)return;
      say(error(e),true);
      if(action==="list"){rows=[];listed="";renderRows()}
    }finally{
      busy=false;q('[data-pane="trees"]').inert=false;
      if(pendingList){pendingList=false;if(tab==="trees")void trees()}
    }
  }
  repo.oninput=resetTrees;
  repo.onkeydown=e=>{if(e.key==="Enter")void trees()};
  form.elements.branch.oninput=()=>{
    const dest=form.elements.dest;
    if(dest.value && dest.value!==autoDest)return;
    const suffix=form.elements.branch.value.trim().replace(/[\\/]/g,"-");
    autoDest=suffix?listed.replace(/[\\/]+$/,"")+"-"+suffix:"";
    dest.value=autoDest;
  };
  form.onsubmit=e=>{e.preventDefault();void trees(form.elements.mode.value,form.elements.dest.value.trim(),form.elements.branch.value.trim())};
  function show(which,project){
    tab=which;
    say();
    for(const p of root.querySelectorAll("[data-pane]"))p.hidden=p.dataset.pane!==tab;
    q("h2").textContent = tab==="trees" ? "Git 工作树" : "Agent Hooks";
    if(tab==="trees"){
      if(project && project!==repo.value){resetTrees();repo.value=project}
    }
    if(!isTauriEnv())say("浏览器预览，实际操作请使用桌面端");
    void refresh();
  }
  root.onclick=async e=>{
    const b=e.target.closest("button");
    if(!b)return;
    const d=b.dataset,id=generation;
    try{
      if("back" in d){onBack?.();return}
      if("refresh" in d || "list" in d){say();await refresh()}
      else if("pick" in d || "dest" in d){
        const path=await api.pickFolder(repo.value||null);
        if(!path||id!==generation||tab!=="trees")return;
        if("dest" in d)form.elements.dest.value=path;
        else {resetTrees();repo.value=path;await trees()}
      } else if("inspect" in d || "open" in d || "workbench" in d){
        const r=rows[d.inspect??d.open??d.workbench];
        if(!r||!await trees("open",r.path,null,r)||id!==generation)return;
        if("workbench" in d)openProject(r.path,{workspace:true});
        else if("open" in d)openProject(r.path);
        else closeReview=openGitReview({host:q("[data-review-host]"),cwd:r.path,recipients:recipientsFor?.(r.path,()=>root.isConnected&&tab==="trees"&&id===generation),onChanged:()=>void trees()});
      } else if("remove" in d){
        const r=rows[d.remove], base=rows.find(row=>row.primary);
        if(!r||!base)return;
        const message=`移除 ${r.path}？\n${r.branch} @ ${r.head.slice(0,12)} → ${base.branch} @ ${base.head.slice(0,12)}\n将删除工作目录并保留分支。未合并或含本地文件、改动时会停止。`;
        if(await showConfirmDialog({title:"移除工作树",message,confirmLabel:"移除",danger:true}) && id===generation && tab==="trees"){
          await trees("remove",r.path,null,r);
        }
      }
    }catch(e){say(error(e),true)}
  };
  return {show,hide(){generation++;closeReview?.();clearTimeout(timer);version++;tab=""}};
}
