import { api, isTauriEnv } from "../api.js";
import { escapeHtml as esc } from "../store.js";
import { showConfirmDialog } from "../ui-utils.js";

const events = { SessionStart:"创建会话", TurnStart:"开始一轮", ToolCall:"调用工具", TurnEnd:"结束一轮", SessionEnd:"删除会话" };
const tools = { hub_ui_render:"呈现交互界面", hub_list_agents:"查询可用 Agent", hub_delegate_agent:"委派任务", hub_handoff_agent:"移交任务" };
const time = ms => new Date(ms).toLocaleTimeString("zh-CN", {hour12:false});
const error = e => String(e?.message || e);

function overview(s) {
  const min = Math.max(0, Math.floor((Date.now() - s.started_ms) / 60000));
  const state = s.preview ? "浏览器预览" : s.running ? "运行中" : "未运行";
  const meta = s.running ? `启动于 ${time(s.started_ms)} · 已运行 ${Math.floor(min/60)} 小时 ${min%60} 分钟`
    : s.preview ? "请在桌面端查看本机数据" : "本机监听器不可用，请检查启动日志";
  return `<div class="br-server">
    <div><div class="br-name"><i class="br-light ${s.running?"on":""}"></i>${state}</div>
    <code>${esc(s.url || "本地回环服务")}</code><small>${meta}</small></div>
    <div><small>服务</small><b>${esc(s.server_name || "astrism")} ${esc(s.server_version || "")}</b>
    <small>协议版本</small><code>${esc(s.protocol_version || "—")}</code></div>
    ${s.running?'<button class="btn btn-sm" data-copy>复制地址</button>':""}
  </div>
  <div class="br-metrics">${[["已验证请求",s.requests],["工具调用",s.calls],["进行中",s.active],["调用失败",s.failed],["拒绝访问",s.rejected]].map(([label,n])=>`<div><small>${label}</small><strong>${n??"—"}</strong></div>`).join("")}</div>
  <div class="br-columns"><section><h3>内置工具 <small>${s.tools.length}</small></h3>
    ${s.tools.map(name=>`<div class="br-row"><div><b>${esc(tools[name]||name)}</b><code>${esc(name)}</code></div></div>`).join("")}
  </section>
  <section><h3>最近调用 <small>最多 32 条</small></h3>
    ${s.recent.length?s.recent.map(r=>`<div class="br-row"><small>${time(r.time)}</small><code>${esc(r.name)}</code><span class="${r.ok?"br-ok":"br-bad"}">${r.ok?"成功":"失败"}</span><small>${r.ms} ms</small></div>`).join(""):'<p class="br-empty">暂无工具调用</p>'}
  </section></div>
  <p>仅监听本机。统计自启动起累计，每 3 秒刷新，记录不包含令牌、请求参数或返回内容。</p>`;
}

export function initBridge(root,{currentProject,openProject}) {
  root.innerHTML=`<div class="br-scroll"><div class="br-wrap">
    <header><h2>MCP Bridge</h2><button class="btn btn-sm" data-refresh>刷新</button></header>
    <nav>${[["status","服务状态"],["trees","Git 工作树"],["hooks","Agent Hooks"]].map(([key,name])=>`<button data-br-tab="${key}">${name}</button>`).join("")}</nav>
    <div role="status" class="br-message"></div>
    <div data-pane="status"></div>
    <div data-pane="trees" hidden>
      <h3>仓库目录</h3><div class="br-line"><input class="input" aria-label="仓库目录" data-root placeholder="选择项目或已有工作树"><button class="btn btn-sm" data-pick>浏览</button><button class="btn btn-sm" data-list>读取</button></div>
      <div data-rows></div>
      <form data-add hidden>
        <h3>添加工作树</h3>
        <div class="br-line"><select class="input" name="mode" aria-label="分支模式"><option value="create">从 HEAD 新建分支</option><option value="checkout">已有本地分支</option></select>
          <input class="input" name="branch" aria-label="分支名" placeholder="分支名，如 feat/search" required></div>
        <div class="br-line"><input class="input" name="dest" aria-label="新目录" placeholder="新目录的绝对路径" required><button type="button" class="btn btn-sm" data-dest>浏览</button>
        <button class="btn btn-sm btn-primary" type="submit">创建工作树</button></div>
        <p>在独立目录中检出分支，原目录的未提交改动不会复制。移除工作树时保留分支。</p>
      </form>
    </div>
    <div data-pane="hooks" hidden>
      <p>创建或分叉会话时触发 SessionStart，删除时触发 SessionEnd。每轮对话另有开始和结束通知，工具通知来自客户端上报及 Bridge。按顺序异步执行，单次限时 10 秒，不阻塞对话。</p>
      <form data-rules hidden></form>
      <details><summary>程序如何读取事件？</summary>
        <p>使用可信程序的绝对路径。脚本请填写解释器路径，参数为 JSON 字符串数组。工作目录为程序所在目录。</p>
        <code>["D:\\\\scripts\\\\notify.py"]</code>
        <p>从环境变量 ASTRISM_HOOK_EVENT 读取 JSON。字段包括 event、timestamp_ms、session_id、agent、cwd、tool 和 result。Bridge 调用标记为 mcp。事件不含消息和工具参数。</p>
      </details>
      <h3>最近执行</h3><div data-recent></div>
    </div></div></div>`;
  const q = selector => root.querySelector(selector);
  const repo=q("[data-root]"), form=q("[data-add]"), rules=q("[data-rules]");
  let lastStatus="", tab="", timer, version=0, url="", loaded=false, busy=false, rows=[], listed="", autoDest="";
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
      const data=tab==="status"?await api.bridgeStatus():await api.agentHooks();
      if(id!==version)return;
      if(tab==="status"){
        url=data.url;
        const html=overview(data);
        if(lastStatus!==html){
          q('[data-pane="status"]').innerHTML=html;
          lastStatus=html;
        }
      } else showHooks(data);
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
      <div><b>${esc(r.branch||"分离 HEAD")}</b> <small>${esc(r.head)} ${r.primary?"主工作树":""} ${r.current?"当前":""} ${r.locked?"锁定":""} ${r.missing?"路径失效":""}</small><code>${esc(r.path)}</code></div>
      ${!r.missing&&!r.bare?`<button class="btn btn-sm" data-open="${i}">新对话</button>`:""}
      ${!r.current&&!r.primary&&!r.locked&&!r.missing&&!r.bare?`<button class="btn btn-sm" data-remove="${i}">移除</button>`:""}
    </div>`).join("");
    form.hidden=!rows.length;
  }
  async function trees(action="list",path=null,branch=null){
    const cwd=repo.value.trim();
    if(busy)return;
    if(!cwd){rows=[];renderRows();return}
    busy=true;
    q('[data-pane="trees"]').inert=true;
    say("正在读取 Git…");
    try{
      rows=await api.worktrees(cwd,action,path,branch);
      listed=cwd;
      renderRows();
      if(action==="create"||action==="checkout"){form.reset();autoDest=""}
      if(tab==="trees")say(action==="list"?"":action==="remove"?"已移除工作树，分支已保留":"工作树已创建，点击新对话即可使用");
    }catch(e){
      if(tab==="trees")say(error(e),true);
      if(action==="list"){rows=[];renderRows()}
    }finally{busy=false;q('[data-pane="trees"]').inert=false}
  }
  repo.oninput=()=>{rows=[];renderRows()};
  repo.onkeydown=e=>{if(e.key==="Enter")void trees()};
  form.elements.branch.oninput=()=>{
    const dest=form.elements.dest;
    if(dest.value && dest.value!==autoDest)return;
    const suffix=form.elements.branch.value.trim().replace(/[\\/]/g,"-");
    autoDest=suffix?listed.replace(/[\\/]+$/,"")+"-"+suffix:"";
    dest.value=autoDest;
  };
  form.onsubmit=e=>{e.preventDefault();void trees(form.elements.mode.value,form.elements.dest.value.trim(),form.elements.branch.value.trim())};
  function show(which="status"){
    tab=which;
    say();
    for(const p of root.querySelectorAll("[data-pane]"))p.hidden=p.dataset.pane!==tab;
    for(const btn of root.querySelectorAll("[data-br-tab]"))btn.setAttribute("aria-pressed",String(btn.dataset.brTab===tab));
    if(tab==="trees"){
      const project=currentProject();
      if(project && project!==repo.value){repo.value=project;form.reset();autoDest=""}
    }
    if(!isTauriEnv()&&tab!=="status")say("浏览器预览，实际操作请使用桌面端");
    void refresh();
  }
  root.onclick=async e=>{
    const b=e.target.closest("button");
    if(!b)return;
    const d=b.dataset;
    try{
      if(d.brTab)show(d.brTab);
      else if("refresh" in d || "list" in d){say();await refresh()}
      else if("copy" in d){await api.copyText(url);say("已复制服务地址")}
      else if("pick" in d || "dest" in d){
        const path=await api.pickFolder(repo.value||null);
        if(!path)return;
        if("dest" in d)form.elements.dest.value=path;
        else {repo.value=path;form.reset();autoDest="";await trees()}
      } else if("open" in d)openProject(rows[d.open].path);
      else if("remove" in d){
        const r=rows[d.remove];
        if(await showConfirmDialog({title:"移除工作树",message:`移除 ${r.path}？将删除工作目录并保留分支，含本地文件或改动时会停止。`,confirmLabel:"移除",danger:true}))await trees("remove",r.path);
      }
    }catch(e){say(error(e),true)}
  };
  return {show,hide(){clearTimeout(timer);version++;tab=""}};
}
