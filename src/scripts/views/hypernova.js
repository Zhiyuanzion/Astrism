import { api } from "../api.js";
import { escapeHtml } from "../store.js";
import { showConfirmDialog, showAlertDialog } from "../ui-utils.js";

const TIERS = { simple:"简单", regular:"常规", complex:"复杂", critical:"极难" };
const PHASES = { idle:"等待目标", aligning:"目标对齐中", awaiting_approval:"等待计划审核", approved:"计划已审核", executing:"执行中", waiting:"等待唤醒", completed:"已完成", failed:"失败", cancelled:"已取消" };
const ACTIVE_PHASES = ["aligning","awaiting_approval","approved","executing","waiting"];
const STATUS = { pending:"待处理", running:"进行中", done:"完成", failed:"失败", skipped:"已跳过", returned:"已返回", returned_with_downgrade:"实际档位与请求不同" };
const errText = e => String(e?.message || e);
const initialDraft = () => ({enabled:false, network_allowed:false, allow_workspace_writes:false, route_group:null, wake_at_ms:null});
const localTimeValue = ms => {
  if (!Number.isFinite(ms) || !ms) return "";
  const d = new Date(ms);
  return new Date(ms - d.getTimezoneOffset()*60000).toISOString().slice(0,16);
};

export function createHypernovaController({ onUpdate, onError, onContinue }) {
  const states = new Map(), requests = new Map(), busy = new Set(), cancelling = new Set(), errors = new Map();
  let draft = initialDraft();
  const put = state => {
    if (!state?.session_id) return null;
    const previous = states.get(state.session_id);
    if (previous && Number(previous.updated_at_ms) > Number(state.updated_at_ms)) return previous;
    states.set(state.session_id,state);
    errors.delete(state.session_id);
    onUpdate(state.session_id);
    return state;
  };
  const read = sid => {
    if (states.has(sid) || requests.has(sid) || errors.has(sid)) return;
    const req = api.hypernovaGet(sid).then(value => { if (!put(value)) throw Error("后端未返回 Hypernova 会话状态"); }).catch(e => {
      errors.set(sid,errText(e));
      onUpdate(sid);
    }).finally(() => requests.delete(sid));
    requests.set(sid, req);
  };
  // Only session-scoped durable backend state enables the live toggle.
  const mutate = async (sid, task) => {
    if (busy.has(sid) || cancelling.has(sid)) return null;
    busy.add(sid); onUpdate(sid);
    try { const state=put(await task()); if (!state) throw Error("后端未确认 Hypernova 状态"); return state; }
    catch (e) { errors.set(sid,errText(e)); onError(sid,errText(e)); return null; }
    finally { busy.delete(sid); onUpdate(sid); }
  };
  api.listen("hypernova-updated", ({payload}) => put(payload));
  return {
    read, state: sid => states.get(sid) || null,
    error: sid => errors.get(sid) || "",
    busy: sid => busy.has(sid) || cancelling.has(sid),
    cancelling: sid => cancelling.has(sid),
    picker: (sid, canUse) => ({
      snapshot: () => {
        if (!canUse) return {enabled:false,disabled:true,disabledReason:"请新建或打开 Aster 托管会话"};
        if (!states.has(sid)) return { enabled:false,disabled:true,disabledReason:errors.get(sid) || "正在读取 Hypernova 状态" };
        return {...states.get(sid),busy:busy.has(sid) || cancelling.has(sid)};
      },
      toggle: enabled => mutate(sid,() => api.hypernovaConfigure(sid,{enabled})),
      settings: () => openHypernovaSettings({
        value:states.get(sid), save: async patch => Boolean(await mutate(sid,()=>api.hypernovaConfigure(sid,patch))),
      }),
    }),
    draftPicker: () => ({
      snapshot: () => draft,
      toggle: async enabled => { draft = {...draft,enabled}; onUpdate(null); },
      settings: () => openHypernovaSettings({value:draft, save: async patch => { draft={...draft,...patch}; onUpdate(null); return true; }}),
    }),
    draft: () => ({...draft}),
    clearDraft: () => {draft=initialDraft(); onUpdate(null);},
    configureNew: async (sid, value) => { const state=put(await api.hypernovaConfigure(sid,value)); if (!state?.enabled || state.session_id!==sid) throw Error("后端未确认开启 Hypernova，消息未发送"); return state; },
    configure: (sid, patch) => mutate(sid,()=>api.hypernovaConfigure(sid,patch)),
    approve: async (sid, revision) => {
      const state = states.get(sid);
      if (!state || state.plan_revision !== revision || state.phase !== "awaiting_approval") return;
      const result = await mutate(sid,()=>api.hypernovaApprove(sid,revision));
      // Future-approved plans enter waiting; do not send before due.
      if (result?.phase === "approved" && !cancelling.has(sid) && states.get(sid)?.phase === "approved") await onContinue(sid);
    },
    cancel: async sid => {
      const initial = states.get(sid);
      if (cancelling.has(sid) || !ACTIVE_PHASES.includes(initial?.phase)) return;
      // Cancellation must not queue behind a long foreground send or a wake
      // request. Lock cancellation separately and keep the pinned session ID.
      cancelling.add(sid); onUpdate(sid);
      try {
        if (!await showConfirmDialog({title:"取消 Hypernova",message:"停止当前计划与已安排的唤醒。已完成的修改不会撤销。",confirmLabel:"取消计划",danger:true})) return;
        const current = states.get(sid);
        if (!ACTIVE_PHASES.includes(current?.phase)) return;
        if (initial.plan_revision && initial.plan_revision !== current.plan_revision) throw Error("计划已变化，请重新确认取消");
        // Backend owns native transport cancellation; do not also dispatch a
        // generic Stop action that may target a different run/session.
        const next = await api.hypernovaCancel(sid);
        if (next?.session_id !== sid || !put(next)) throw Error("后端未确认当前计划的取消状态");
      } catch (e) { errors.set(sid,errText(e)); onError(sid,errText(e)); }
      finally { cancelling.delete(sid); onUpdate(sid); }
    },
    wake: sid => mutate(sid,()=>api.hypernovaWake(sid)),
  };
}

async function openHypernovaSettings({value,save}) {
  if (!value || document.querySelector("#hypernova-settings-dialog")) return;
  const previous = document.activeElement;
  const dlg = document.createElement("dialog");
  dlg.id = "hypernova-settings-dialog";
  dlg.className = "hub-confirm-backdrop hn-settings-backdrop";
  dlg.setAttribute("aria-labelledby","hn-settings-title");
  dlg.innerHTML = `<div class="hub-confirm-dialog hn-settings-dialog">
    <div class="hub-confirm-head"><h3 class="hub-confirm-title" id="hn-settings-title">Hypernova · 任务路由</h3></div>
    <p class="account-note">为当前会话使用独立路由组或复用已有组。不改变 Aster 的全局默认模型。</p>
    <label class="hn-field">路由组<select class="input" data-hn-group><option value="">使用当前模型（按实际支持档位）</option></select></label>
    <div data-hn-group-edit hidden>
      <label class="hn-field">组名称<input class="input" type="text" data-hn-group-name maxlength="80"></label>
      <div class="hn-tier-grid" data-hn-tiers></div>
      <div class="hn-settings-actions"><button type="button" class="btn btn-sm" data-hn-save-group>保存路由组</button><button type="button" class="btn btn-sm" data-hn-delete-group>删除此组</button></div>
    </div>
    <label class="hn-check"><input type="checkbox" data-hn-network>允许网络访问（仍遵循工具权限）</label>
    <label class="hn-check"><input type="checkbox" data-hn-write>允许工作区写入（仍需逐项授权）</label>
    <label class="hn-field">预计唤醒时间（可选）<input class="input" type="datetime-local" data-hn-wake></label>
    <p class="account-note">任务必须先审核。仅在 Astrism 运行时自动执行；关闭后由应用下次启动时检查授权。</p>
    <p role="status" class="hn-settings-error" data-hn-error>正在读取路由组与模型…</p>
    <div class="hub-confirm-actions"><button type="button" class="btn btn-sm" data-hn-close>关闭</button><button type="button" class="btn btn-sm btn-primary" data-hn-apply disabled>应用到会话</button></div>
  </div>`;
  const q = sel=>dlg.querySelector(sel), error = msg=>{q("[data-hn-error]").textContent=msg;};
  const group = q("[data-hn-group]"), editor = q("[data-hn-group-edit]"), apply = q("[data-hn-apply]");
  document.body.append(dlg); dlg.showModal();
  const close=()=>{dlg.close();dlg.remove();previous?.focus({preventScroll:true});};
  q("[data-hn-close]").addEventListener("click",close);
  dlg.addEventListener("cancel",e=>{e.preventDefault();close();});
  dlg.addEventListener("keydown",e=>{if(e.key==="Escape")e.stopPropagation();});
  q("[data-hn-network]").checked=Boolean(value.network_allowed);
  q("[data-hn-write]").checked=Boolean(value.allow_workspace_writes);
  q("[data-hn-wake]").value=localTimeValue(value.wake_at_ms);
  const NEW="__new_hypernova_group";
  let groups=[],models=[],working=false,dirty=false;
  const modelById=id=>models.find(m=>m.id===id);
  function renderGroups(selected) {
    group.replaceChildren(new Option("使用当前模型（按实际支持档位）",""), ...groups.map(g=>new Option(g.name,g.id)), new Option("新建专用组…",NEW));
    if (selected && ![...group.options].some(o=>o.value===selected)) {
      const unknown=new Option("原路由组不可用，请重新选择",selected); unknown.disabled=true;group.add(unknown);
    }
    group.value=selected || "";
    renderEditor();
  }
  function renderEditor() {
    const selected=groups.find(g=>g.id===group.value);
    editor.hidden=!selected && group.value!==NEW;
    dirty=group.value===NEW;
    q("[data-hn-delete-group]").hidden=!selected;
    q("[data-hn-group-name]").value=selected?.name || "";
    q("[data-hn-tiers]").replaceChildren();
    if (editor.hidden) return;
    for (const [tier,label] of Object.entries(TIERS)) {
      const row=document.createElement("div");row.className="hn-tier";
      row.innerHTML=`<span>${label}</span><select class="input" aria-label="${label}模型" data-model></select><select class="input" aria-label="${label}思考强度" data-effort></select>`;
      row.dataset.tier=tier;
      const model=row.querySelector("[data-model]"), effort=row.querySelector("[data-effort]");
      const saved=selected?.tiers?.[tier];
      model.replaceChildren(new Option("请选择模型",""),...models.map(m=>new Option(m.label||m.id,m.id)));
      if (saved?.model && !modelById(saved.model)) {const missing=new Option("模型不可用 · "+saved.model,saved.model);missing.disabled=true;model.add(missing);}
      model.value=saved?.model || "";
      const efforts = preserve => {
        const levelList=Array.isArray(modelById(model.value)?.thinking)?modelById(model.value).thinking:[];
        effort.replaceChildren(new Option("模型默认",""),...levelList.map(v=>new Option(v,v)));
        if(preserve&&!levelList.includes(preserve)){const unavailable=new Option("档位不可用 · "+preserve,preserve);unavailable.disabled=true;effort.add(unavailable);}
        effort.value=preserve || "";
      };
      efforts(saved?.effort);
      model.addEventListener("change",()=>efforts(null));
      q("[data-hn-tiers]").append(row);
    }
  }
  const refresh = async selected => {
    const data=await api.hypernovaListGroups();
    groups=Array.isArray(data?.groups)?data.groups:[];
    renderGroups(selected);
  };
  function setWorking(next){working=next;apply.disabled=next;group.disabled=next;q("[data-hn-save-group]").disabled=next;q("[data-hn-delete-group]").disabled=next;}
  function readTiers(){
    const result={};
    for(const row of q("[data-hn-tiers]").children){
      const model=row.querySelector("[data-model]").value,effort=row.querySelector("[data-effort]").value||null;
      const m=modelById(model);
      if(!m || (effort&&!m.thinking?.includes(effort)))throw Error(TIERS[row.dataset.tier]+"：请选择可用模型及真实支持的档位");
      result[row.dataset.tier]={agent:"native",model,effort};
    }
    return result;
  }
  editor.addEventListener("input",()=>{dirty=true;});
  editor.addEventListener("change",()=>{dirty=true;});
  group.addEventListener("change",()=>{renderEditor();error("");});
  q("[data-hn-save-group]").addEventListener("click",async()=>{
    if(working)return;
    try{
      const name=q("[data-hn-group-name]").value.trim();if(!name)throw Error("请输入路由组名称");
      const tiers=readTiers();
      setWorking(true);
      const saved=await api.hypernovaUpsertGroup({id:group.value===NEW?null:group.value,name,tiers});
      await refresh(saved.id); dirty=false;error("路由组已保存");
    }catch(e){error(errText(e));}finally{setWorking(false);}
  });
  q("[data-hn-delete-group]").addEventListener("click",async()=>{
    if(working || !group.value || group.value===NEW)return;
    const id=group.value;
    if(!await showConfirmDialog({title:"删除路由组",message:"删除共享路由组，正在使用的会话可能拒绝此操作。",confirmLabel:"删除",danger:true}))return;
    setWorking(true);
    try {await api.hypernovaDeleteGroup(id);await refresh("");error("已删除");}
    catch(e){error(errText(e));}finally{setWorking(false);}
  });
  apply.addEventListener("click",async()=>{
    if(working)return;
    if(group.value===NEW||dirty){error("请先保存路由组修改");return;}
    if(group.value&&!groups.some(g=>g.id===group.value)){error("请选择可用路由组");return;}
    try{
      if(group.value)readTiers();
      const local=q("[data-hn-wake]").value;
      const wake=local?new Date(local).getTime():null;
      if(local&&(!Number.isFinite(wake)||wake<=Date.now()))throw Error("唤醒时间必须在未来");
      setWorking(true);
      if(await save({route_group:group.value||null,network_allowed:q("[data-hn-network]").checked,allow_workspace_writes:q("[data-hn-write]").checked,wake_at_ms:wake}))close();
      else error("无法应用，会话未确认修改");
    }catch(e){error(errText(e));}finally{setWorking(false);}
  });
  try{
    const catalog=await api.herdrAgentCatalog("native");
    models=catalog?.models||[];
    await refresh(value.route_group);
    error(""); apply.disabled=false;
  }catch(e){error(errText(e)); await showAlertDialog({title:"读取 Hypernova 设置失败",message:errText(e)});}
}

// Mounted into the existing pinned plan panel, not a separate execution view.
export function renderHypernovaPlan(host, state, { busy, cancelling, error, onApprove, onCancel, onWake, onContinue, onSettings, onReport, onSwarm }) {
  const phases=state?.phase;
  const visible=state?.enabled;
  if(!visible){host.hidden=true;return;}
  const sig=JSON.stringify([state,busy,cancelling,error]);
  if(host.dataset.signature===sig&&!host.hidden)return;
  host.dataset.signature=sig; host.hidden=false;
  const plan=Array.isArray(state.plan)?state.plan:[];
  const questions=Array.isArray(state.questions)?state.questions:[];
  const active=ACTIVE_PHASES.includes(phases);
  const disabled=busy?" disabled":"";
  const hasWrites=plan.some(step=>step.requires_write);
  const canApprove=phases==="awaiting_approval"&&state.plan_revision;
  const effortLabel = value => value === null ? "模型默认" : value === undefined ? "未报告档位" : String(value);
  const attemptMeta = attempt => {
    const downgraded = attempt.status==="returned_with_downgrade" ||
      (attempt.actual_model && attempt.actual_model!==attempt.model);
    if (downgraded) {
      return [attempt.agent==="native"?"Aster":attempt.agent,
        `请求：${attempt.model||"未报告模型"} / ${effortLabel(attempt.effort)}`,
        `实际：${attempt.actual_model||"未报告模型"} / ${effortLabel(attempt.actual_effort)}`,
        STATUS[attempt.status]||attempt.status,attempt.error].filter(Boolean).join(" · ");
    }
    return [attempt.agent==="native"?"Aster":attempt.agent,attempt.model,attempt.effort,STATUS[attempt.status]||attempt.status,attempt.error].filter(Boolean).join(" · ");
  };
  const routeStatus = step => {
    const model=step.model||""; const effort=step.effort||"";
    const attempts=Array.isArray(step.attempts)?step.attempts:[];
    return `<small class="hn-step-meta">${escapeHtml([TIERS[step.complexity]||step.complexity,step.agent==="native"?"Aster":step.agent,model,effort,step.requires_write?"需写入":null].filter(Boolean).join(" · "))}</small>
      ${attempts.map(attempt=>`<small class="hn-step-meta">${escapeHtml(attemptMeta(attempt))}</small>`).join("")}`;
  };
  host.innerHTML=`<div class="herdr-pinned-plan-head hn-plan-head"><span class="herdr-pinned-plan-label">Hypernova</span><span class="herdr-pinned-plan-count">${escapeHtml(PHASES[phases]||phases||"等待目标")}</span><span class="herdr-pinned-plan-current">${plan.filter(step=>step.status==="done").length}/${plan.length} · ${state.route_group?"专用路由组":"当前模型路由"}</span></div>
  <div class="herdr-pinned-plan-body hn-plan-body">
    ${state.goal?`<p class="hn-plan-goal">${escapeHtml(state.goal)}</p>`:""}
    ${state.lead_route_downgraded?`<p class="hn-plan-goal" role="status">${escapeHtml(`主控 ${state.lead_model||""} · 请求思考：${effortLabel(state.lead_effort)} · 实际思考：${effortLabel(state.lead_actual_effort)}`)}</p>`:""}
    ${questions.length?`<div class="hn-questions"><strong>待对齐问题</strong><ul>${questions.map(q=>`<li>${escapeHtml(q)}</li>`).join("")}</ul><small>在下方对话中回复，继续对齐。</small></div>`:""}
    ${plan.length?`<section class="turn-plan" aria-label="Hypernova 计划"><ul>${plan.map(step=>`<li class="${step.status==="done"?"done":step.status==="running"?"doing":step.status==="failed"?"failed":"pending"}"><span class="tp-status">${escapeHtml(STATUS[step.status]||step.status||"待处理")}</span><span class="tp-title">${escapeHtml(step.task)}${routeStatus(step)}${step.result?`<small class="hn-step-meta">${escapeHtml(step.result)}</small>`:""}</span></li>`).join("")}</ul></section>`:""}
    ${state.wake_at_ms?`<p class="hn-plan-goal">唤醒：${escapeHtml(new Date(state.wake_at_ms).toLocaleString())}</p>`:""}
    ${hasWrites&&!state.allow_workspace_writes?'<p role="status">计划包含写入：请先审核并配置写入权限。</p>':""}
    ${error||state.last_error?`<p class="hn-settings-error" role="alert">${escapeHtml(error||state.last_error)}</p>`:""}
    <div class="hn-settings-actions">${state.enabled?`<button class="btn btn-sm" data-hn-action="settings"${disabled}>路由设置</button>`:""}
    ${canApprove?`<button class="btn btn-sm btn-primary" data-hn-action="approve"${disabled || (hasWrites&&!state.allow_workspace_writes?" disabled":"")}>审核通过并授权执行</button>`:""}
    ${phases==="waiting"?`<button class="btn btn-sm" data-hn-action="wake"${disabled}>检查唤醒</button>`:""}
    ${phases==="approved"?`<button class="btn btn-sm btn-primary" data-hn-action="continue"${disabled}>继续执行</button>`:""}
    ${phases==="completed"?`<button class="btn btn-sm btn-primary" data-hn-action="report"${disabled}>生成 Iris Boost 报告</button>`:""}
    ${state.swarm_room_id && onSwarm?`<button class="btn btn-sm" data-hn-action="swarm">打开项目群聊</button>`:""}
    ${active?`<button class="btn btn-sm" data-hn-action="cancel"${cancelling?" disabled":""}>${cancelling?"取消处理中…":"取消计划"}</button>`:""}</div>
  </div>`;
  const map={approve:()=>onApprove(state.plan_revision),cancel:onCancel,wake:onWake,continue:onContinue,settings:onSettings,report:onReport,swarm:()=>onSwarm?.(state.swarm_room_id)};
  for(const button of host.querySelectorAll("[data-hn-action]"))button.addEventListener("click",()=>map[button.dataset.hnAction]?.());
}
