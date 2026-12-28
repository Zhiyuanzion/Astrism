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
    const aster = state.aster && typeof state.aster === "object" ? state.aster : null;
    if (aster) {
      state = {
        ...state,
        goal: typeof state.goal === "string" ? state.goal : (aster.goal || ""),
        collaboration_mode: typeof state.collaboration_mode === "string" ? state.collaboration_mode : (aster.collaboration_mode || "default"),
        proposed_plan: state.proposed_plan !== undefined ? state.proposed_plan : (aster.proposed_plan ?? null),
      };
    }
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
        if (!canUse) return {enabled:false,disabled:true,disabledReason:"请新建或打开 Aureole 托管会话"};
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
    addNote: (sid, note) => mutate(sid,()=>api.hypernovaAddNote(sid, note)),
    setGoal: (sid, goal) => mutate(sid,()=>api.hypernovaSetGoal(sid, goal)),
    setMode: (sid, mode) => mutate(sid,()=>api.hypernovaSetMode(sid, mode)),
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
    <p class="account-note">为当前会话使用独立路由组或复用已有组。不改变 Aureole 的全局默认模型。</p>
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
      if(!model)continue;
      const m=modelById(model);
      if(!m || (effort&&!m.thinking?.includes(effort)))throw Error(TIERS[row.dataset.tier]+"：请选择可用模型及真实支持的档位");
      result[row.dataset.tier]={agent:"native",model,effort};
    }
    if(!Object.keys(result).length)throw Error("请至少为一个复杂度档位配置模型");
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

const questionDrafts = new Map();
const questionSteps = new Map();
const submittedQuestionKeys = new Set();
const planCollapseState = new Map();
const userInputDrafts = new Map();
const userInputSteps = new Map();
let activeUserInputKeyHandler = null;

function detachUserInputKeys() {
  if (activeUserInputKeyHandler) {
    window.removeEventListener("keydown", activeUserInputKeyHandler);
    activeUserInputKeyHandler = null;
  }
}

function questionItemsOf(state) {
  const rich = Array.isArray(state?.question_items) ? state.question_items : [];
  if (rich.length) {
    return rich.map(item => ({
      question: String(item?.question || ""),
      options: Array.isArray(item?.options) ? item.options.map(String).filter(Boolean) : [],
      recommended: item?.recommended ? String(item.recommended).trim() : "",
    })).filter(item => item.question.trim());
  }
  const plain = Array.isArray(state?.questions) ? state.questions : [];
  return plain.map(q => ({ question: String(q || ""), options: [], recommended: "" })).filter(item => item.question.trim());
}

// Live Codex-style `request_user_input` interactive card (works across all thinking tiers and modes).
export function renderAureoleUserInput(host, prompt, { onSubmit, onCancel } = {}) {
  if (!prompt || !Array.isArray(prompt.questions) || !prompt.questions.length) {
    detachUserInputKeys();
    host.hidden = true;
    host.dataset.signature = "";
    return;
  }
  const sig = JSON.stringify(prompt);
  if (host.dataset.signature === sig && !host.hidden) return;
  host.dataset.signature = sig;
  host.hidden = false;
  const callId = String(prompt.call_id || "");
  let drafts = userInputDrafts.get(callId);
  if (!drafts || typeof drafts !== "object") {
    drafts = Object.create(null);
    userInputDrafts.set(callId, drafts);
  }
  const qs = prompt.questions;
  let stepIdx = Math.min(Math.max(0, Number(userInputSteps.get(callId) || 0)), qs.length - 1);
  const qidOf = idx => String(qs[idx]?.id || `q${idx + 1}`);
  const isAnswered = idx => {
    const d = drafts[qidOf(idx)];
    return Boolean(d?.custom?.trim() || d?.selected?.trim());
  };
  const allAnswered = () => qs.every((_, i) => isAnswered(i));
  const stepBarHtml = qs.length > 1
    ? `<div style="display:flex;align-items:center;gap:6px;flex-wrap:wrap;margin:2px 0 6px">${qs.map((_, idx) =>
        `<button type="button" class="btn btn-sm" data-aui-step="${idx}" style="min-width:28px;padding:2px 8px;font-size:11px">${idx + 1}</button>`
      ).join("")}</div>`
    : "";
  host.innerHTML = `<div class="herdr-pinned-plan-head hn-plan-head" style="gap:8px">
    <span class="herdr-pinned-plan-label">Aureole 提问</span>
    <span class="herdr-pinned-plan-count" data-aui-progress>${qs.length > 1 ? `第 ${stepIdx + 1} / ${qs.length} 题` : "1 题待确认"}</span>
    <span class="herdr-pinned-plan-current">${qs.length > 1 ? "选选项自动进入下一题，最后统一提交" : "选候选或手动输入后提交，立即继续本轮"}</span>
  </div>
  <div class="herdr-pinned-plan-body hn-plan-body">
    ${stepBarHtml}
    <div style="display:flex;flex-direction:column;gap:8px;margin:4px 0 8px">
      ${qs.map((q, idx) => {
        const qid = qidOf(idx);
        const d = drafts[qid] || (drafts[qid] = { selected: "", custom: "" });
        const opts = Array.isArray(q.options) ? q.options : [];
        const isOther = q.isOther !== false;
        const inputType = q.isSecret ? "password" : "text";
        const headerTag = q.header ? `<span style="display:inline-block;padding:1px 6px;margin-right:6px;border-radius:4px;font-size:11px;background:var(--surface-muted, rgba(127,127,127,.14));color:var(--ink-soft)">${escapeHtml(q.header)}</span>` : "";
        const optsHtml = opts.length
          ? `<div style="display:flex;flex-direction:column;gap:5px;margin:6px 0 4px">${opts.map((opt, oi) => {
              const label = String(opt?.label || "").trim();
              const desc = String(opt?.description || "").trim();
              const active = !d.custom.trim() && d.selected === label;
              return `<button type="button" class="btn btn-sm${active ? " btn-primary" : ""}" data-aui-q="${escapeHtml(qid)}" data-aui-opt="${escapeHtml(label)}" style="text-align:left;display:flex;flex-direction:column;align-items:flex-start;gap:2px;height:auto;padding:6px 10px">
                <span><strong>${oi + 1}.</strong> ${escapeHtml(label)}</span>
                ${desc ? `<span style="font-size:11px;opacity:.8;font-weight:400;white-space:normal">${escapeHtml(desc)}</span>` : ""}
              </button>`;
            }).join("")}</div>`
          : "";
        const inputHtml = (isOther || !opts.length)
          ? `<input type="${inputType}" class="input" data-aui-input="${escapeHtml(qid)}" value="${escapeHtml(d.custom)}" placeholder="${opts.length ? "其他 / 手动输入…" : "输入你的回答…"}" style="width:100%;margin-top:4px;font-size:12px">`
          : "";
        return `<div data-aui-card="${escapeHtml(qid)}" data-aui-idx="${idx}"${idx !== stepIdx ? " hidden" : ""} style="padding:8px 10px;border:1px solid var(--line);border-radius:8px;background:var(--surface-paper)">
          <div>${headerTag}<strong>${idx + 1}.</strong> ${escapeHtml(q.question)}</div>
          ${optsHtml}
          ${inputHtml}
        </div>`;
      }).join("")}
    </div>
    <div style="display:flex;align-items:center;gap:8px;flex-wrap:wrap">
      ${qs.length > 1 ? `<button type="button" class="btn btn-sm" data-aui-action="prev">上一题</button><button type="button" class="btn btn-sm btn-primary" data-aui-action="next">下一题</button>` : ""}
      <button type="button" class="btn btn-sm btn-primary" data-aui-action="submit">提交回答</button>
      <button type="button" class="btn btn-sm" data-aui-action="cancel">取消提问</button>
    </div>
  </div>`;
  const progressEl = host.querySelector("[data-aui-progress]");
  const prevButton = host.querySelector('[data-aui-action="prev"]');
  const nextButton = host.querySelector('[data-aui-action="next"]');
  const submitButton = host.querySelector('[data-aui-action="submit"]');
  let sending = false;
  const syncStep = () => {
    userInputSteps.set(callId, stepIdx);
    for (const card of host.querySelectorAll("[data-aui-card]")) {
      card.hidden = Number(card.dataset.auiIdx) !== stepIdx;
    }
    if (progressEl && qs.length > 1) {
      progressEl.textContent = `第 ${stepIdx + 1} / ${qs.length} 题`;
    }
    for (const pill of host.querySelectorAll("[data-aui-step]")) {
      const idx = Number(pill.dataset.auiStep);
      pill.classList.toggle("btn-primary", idx === stepIdx);
      pill.textContent = isAnswered(idx) ? `${idx + 1} ✓` : String(idx + 1);
      pill.disabled = sending;
    }
    const isLast = stepIdx >= qs.length - 1;
    if (prevButton) prevButton.disabled = sending || stepIdx <= 0;
    if (nextButton) {
      nextButton.hidden = isLast;
      nextButton.disabled = sending || !isAnswered(stepIdx);
    }
    if (submitButton) {
      submitButton.hidden = !isLast;
      submitButton.disabled = sending || !allAnswered();
    }
  };
  syncStep();
  for (const pill of host.querySelectorAll("[data-aui-step]")) {
    pill.addEventListener("click", () => {
      stepIdx = Number(pill.dataset.auiStep);
      syncStep();
    });
  }
  prevButton?.addEventListener("click", () => {
    if (stepIdx > 0) {
      stepIdx -= 1;
      syncStep();
    }
  });
  nextButton?.addEventListener("click", () => {
    if (stepIdx < qs.length - 1 && isAnswered(stepIdx)) {
      stepIdx += 1;
      syncStep();
    }
  });
  for (const btn of host.querySelectorAll("[data-aui-q][data-aui-opt]")) {
    btn.addEventListener("click", () => {
      const qid = btn.dataset.auiQ;
      const opt = btn.dataset.auiOpt;
      const d = drafts[qid] || (drafts[qid] = { selected: "", custom: "" });
      const isLast = stepIdx >= qs.length - 1;
      d.selected = isLast && d.selected === opt ? "" : opt;
      d.custom = "";
      const card = host.querySelector(`[data-aui-card="${CSS.escape(qid)}"]`);
      if (card) {
        const input = card.querySelector("[data-aui-input]");
        if (input) input.value = "";
        for (const sibling of card.querySelectorAll("[data-aui-opt]")) {
          sibling.classList.toggle("btn-primary", sibling.dataset.auiOpt === d.selected);
        }
      }
      if (!isLast && d.selected) stepIdx += 1;
      syncStep();
    });
  }
  for (const input of host.querySelectorAll("[data-aui-input]")) {
    input.addEventListener("input", () => {
      const qid = input.dataset.auiInput;
      const d = drafts[qid] || (drafts[qid] = { selected: "", custom: "" });
      d.custom = input.value;
      const card = host.querySelector(`[data-aui-card="${CSS.escape(qid)}"]`);
      if (card) {
        const hasCustom = Boolean(d.custom.trim());
        for (const sibling of card.querySelectorAll("[data-aui-opt]")) {
          sibling.classList.toggle("btn-primary", !hasCustom && sibling.dataset.auiOpt === d.selected);
        }
      }
      syncStep();
    });
    input.addEventListener("keydown", e => {
      if (e.key === "Enter" && !e.isComposing) {
        if (stepIdx < qs.length - 1 && isAnswered(stepIdx)) {
          e.preventDefault();
          stepIdx += 1;
          syncStep();
        } else if (stepIdx >= qs.length - 1 && allAnswered()) {
          e.preventDefault();
          submitButton?.click();
        }
      }
    });
  }
  submitButton?.addEventListener("click", () => {
    const answers = Object.create(null);
    let answeredCount = 0;
    for (let i = 0; i < qs.length; i++) {
      const qid = qidOf(i);
      const d = drafts[qid] || { selected: "", custom: "" };
      const val = (d.custom.trim() || d.selected.trim());
      if (val) {
        answers[qid] = [val];
        answeredCount += 1;
      }
    }
    if (answeredCount !== qs.length) return;
    if (submitButton.disabled) return;
    sending = true;
    detachUserInputKeys();
    host.hidden = true;
    host.dataset.signature = "";
    Promise.resolve(onSubmit?.(callId, answers)).then(ok => {
      if (ok !== false) {
        userInputDrafts.delete(callId);
        userInputSteps.delete(callId);
      } else {
        host.hidden = false;
        host.dataset.signature = sig;
        syncStep();
      }
    }).finally(() => {
      sending = false;
      if (!host.hidden && submitButton.isConnected) syncStep();
    });
  });
  host.querySelector('[data-aui-action="cancel"]')?.addEventListener("click", () => {
    detachUserInputKeys();
    userInputDrafts.delete(callId);
    userInputSteps.delete(callId);
    host.hidden = true;
    host.dataset.signature = "";
    onCancel?.(callId);
  });
  detachUserInputKeys();
  activeUserInputKeyHandler = (e) => {
    if (host.hidden || !host.isConnected || e.altKey || e.ctrlKey || e.metaKey || e.isComposing) return;
    const tag = String(document.activeElement?.tagName || "").toLowerCase();
    if (tag === "input" || tag === "textarea" || document.activeElement?.isContentEditable) return;
    if (e.key >= "1" && e.key <= "4") {
      const optIdx = Number(e.key) - 1;
      const targetQ = qs[stepIdx];
      if (!targetQ || !Array.isArray(targetQ.options) || optIdx >= targetQ.options.length) return;
      const qid = qidOf(stepIdx);
      const btns = host.querySelectorAll(`[data-aui-card="${CSS.escape(qid)}"] [data-aui-opt]`);
      if (btns[optIdx]) {
        e.preventDefault();
        btns[optIdx].click();
      }
    } else if (e.key === "Enter") {
      if (stepIdx < qs.length - 1 && isAnswered(stepIdx)) {
        e.preventDefault();
        stepIdx += 1;
        syncStep();
      } else if (stepIdx >= qs.length - 1 && allAnswered()) {
        e.preventDefault();
        submitButton?.click();
      }
    }
  };
  window.addEventListener("keydown", activeUserInputKeyHandler);
}

export function renderHypernovaGoal(host, state, { busy, onClearGoal, onPlan } = {}) {
  const goal = String(state?.goal || "").trim();
  if (!goal) {
    host.hidden = true;
    host.dataset.signature = "";
    return;
  }
  const enabled = Boolean(state?.enabled);
  const inPlan = state?.collaboration_mode === "plan";
  const sig = JSON.stringify([goal, enabled, inPlan, Boolean(busy)]);
  if (host.dataset.signature === sig && !host.hidden) return;
  host.dataset.signature = sig;
  host.hidden = false;
  const dis = busy ? " disabled" : "";
  host.innerHTML = `<div class="herdr-pinned-plan-head hn-plan-head" style="gap:8px">
    <span class="herdr-pinned-plan-label">目标</span>
    <span class="herdr-pinned-plan-current" style="flex:1;min-width:0;text-align:left;color:var(--ink);font-weight:500">${escapeHtml(goal)}</span>
    ${inPlan ? `<span class="herdr-pinned-plan-count">Plan 模式</span>` : (!enabled && onPlan ? `<button type="button" class="btn btn-sm" data-hn-goal-action="plan"${dis}>进入 /plan</button>` : "")}
    ${onClearGoal ? `<button type="button" class="btn btn-sm" data-hn-goal-action="clear"${dis}>清除</button>` : ""}
  </div>`;
  host.querySelector('[data-hn-goal-action="plan"]')?.addEventListener("click", () => onPlan?.());
  host.querySelector('[data-hn-goal-action="clear"]')?.addEventListener("click", () => onClearGoal?.());
}

// Pure Q&A card for Hypernova alignment questions (never mixed with plan display).
export function renderHypernovaQuestions(host, state, { busy, onAnswer } = {}) {
  const questionItems = state?.enabled ? questionItemsOf(state) : [];
  const qSig = JSON.stringify(questionItems);
  const draftKey = state?.session_id ? `${state.session_id}:${qSig}` : "";
  if (!questionItems.length || submittedQuestionKeys.has(draftKey)) {
    host.hidden = true;
    host.dataset.signature = "";
    return;
  }
  let drafts = questionDrafts.get(draftKey);
  if (!Array.isArray(drafts) || drafts.length !== questionItems.length) {
    drafts = questionItems.map(() => ({ selected: "", custom: "" }));
    questionDrafts.set(draftKey, drafts);
  }
  const sig = JSON.stringify([draftKey, Boolean(busy)]);
  if (host.dataset.signature === sig && !host.hidden) return;
  host.dataset.signature = sig;
  host.hidden = false;
  const disabled = busy ? " disabled" : "";
  let qStep = Math.min(Math.max(0, Number(questionSteps.get(draftKey) || 0)), questionItems.length - 1);
  const qStepBarHtml = questionItems.length > 1
    ? `<div style="display:flex;align-items:center;gap:6px;flex-wrap:wrap;margin:2px 0 6px">${questionItems.map((_, i) =>
        `<button type="button" class="btn btn-sm" data-hn-q-step="${i}" style="min-width:28px;padding:2px 8px;font-size:11px"${disabled}>${i + 1}</button>`
      ).join("")}</div>`
    : "";
  host.innerHTML = `<div class="herdr-pinned-plan-head hn-plan-head" style="gap:8px">
    <span class="herdr-pinned-plan-label">提问</span>
    <span class="herdr-pinned-plan-count" data-hn-q-progress>${questionItems.length > 1 ? `第 ${qStep + 1} / ${questionItems.length} 题` : "1 题待确认"}</span>
    <span class="herdr-pinned-plan-current">${questionItems.length > 1 ? "选选项自动进入下一题，最后统一提交" : "选候选或手动输入后提交"}</span>
  </div>
  <div class="herdr-pinned-plan-body hn-plan-body">
    ${qStepBarHtml}
    <div style="display:flex;flex-direction:column;gap:8px;margin:4px 0 8px">
      ${questionItems.map((item, i) => {
        const d = drafts[i] || { selected: "", custom: "" };
        const opts = item.options.length
          ? `<div style="display:flex;flex-wrap:wrap;gap:6px;margin:6px 0 4px">${item.options.map(opt => {
              const activeOpt = !d.custom.trim() && d.selected === opt;
              const isRec = item.recommended && item.recommended === opt;
              return `<button type="button" class="btn btn-sm${activeOpt ? " btn-primary" : ""}" data-hn-q="${i}" data-hn-opt="${escapeHtml(opt)}"${disabled}>${escapeHtml(opt)}${isRec ? ` <span style="opacity:.75;font-size:11px">· 推荐</span>` : ""}</button>`;
            }).join("")}</div>`
          : "";
        return `<div data-hn-q-card="${i}"${i !== qStep ? " hidden" : ""} style="padding:8px 10px;border:1px solid var(--line);border-radius:8px;background:var(--surface-paper)">
          <div><strong>${i + 1}.</strong> ${escapeHtml(item.question)}</div>
          ${opts}
          <input type="text" class="input" data-hn-q-input="${i}" value="${escapeHtml(d.custom)}" placeholder="${item.options.length ? "其他 / 手动输入…" : "输入你的回答…"}" style="width:100%;margin-top:4px;font-size:12px"${disabled}>
        </div>`;
      }).join("")}
    </div>
    <div style="display:flex;align-items:center;gap:8px;flex-wrap:wrap">
      ${questionItems.length > 1 ? `<button type="button" class="btn btn-sm" data-hn-q-nav="prev"${disabled}>上一题</button><button type="button" class="btn btn-sm btn-primary" data-hn-q-nav="next"${disabled}>下一题</button>` : ""}
      ${onAnswer ? `<button type="button" class="btn btn-sm btn-primary" data-hn-action="submit-answers"${disabled}>提交回答</button>` : ""}
    </div>
  </div>`;
  const qProgressEl = host.querySelector("[data-hn-q-progress]");
  const qPrevBtn = host.querySelector('[data-hn-q-nav="prev"]');
  const qNextBtn = host.querySelector('[data-hn-q-nav="next"]');
  const answerButton = host.querySelector('[data-hn-action="submit-answers"]');
  let answering = false;
  const qAnswered = i => Boolean(drafts[i]?.custom?.trim() || drafts[i]?.selected?.trim());
  const allQAnswered = () => drafts.every(d => d.custom.trim() || d.selected.trim());
  const refreshAnswers = () => {
    questionSteps.set(draftKey, qStep);
    for (const card of host.querySelectorAll("[data-hn-q-card]")) {
      card.hidden = Number(card.dataset.hnQCard) !== qStep;
    }
    if (qProgressEl && questionItems.length > 1) qProgressEl.textContent = `第 ${qStep + 1} / ${questionItems.length} 题`;
    for (const pill of host.querySelectorAll("[data-hn-q-step]")) {
      const i = Number(pill.dataset.hnQStep);
      pill.classList.toggle("btn-primary", i === qStep);
      pill.textContent = qAnswered(i) ? `${i + 1} ✓` : String(i + 1);
      pill.disabled = Boolean(busy || answering);
    }
    const isLast = qStep >= questionItems.length - 1;
    if (qPrevBtn) qPrevBtn.disabled = Boolean(busy || answering || qStep <= 0);
    if (qNextBtn) {
      qNextBtn.hidden = isLast;
      qNextBtn.disabled = Boolean(busy || answering || !qAnswered(qStep));
    }
    if (answerButton) {
      answerButton.hidden = !isLast;
      answerButton.disabled = Boolean(busy || answering || !allQAnswered());
    }
  };
  refreshAnswers();
  for (const pill of host.querySelectorAll("[data-hn-q-step]")) {
    pill.addEventListener("click", () => { qStep = Number(pill.dataset.hnQStep); refreshAnswers(); });
  }
  qPrevBtn?.addEventListener("click", () => { if (qStep > 0) { qStep -= 1; refreshAnswers(); } });
  qNextBtn?.addEventListener("click", () => { if (qStep < questionItems.length - 1 && qAnswered(qStep)) { qStep += 1; refreshAnswers(); } });
  for (const btn of host.querySelectorAll("[data-hn-q][data-hn-opt]")) {
    btn.addEventListener("click", () => {
      const idx = Number(btn.dataset.hnQ);
      const opt = btn.dataset.hnOpt;
      const d = drafts[idx] || (drafts[idx] = { selected: "", custom: "" });
      const isLast = qStep >= questionItems.length - 1;
      d.selected = isLast && d.selected === opt ? "" : opt;
      d.custom = "";
      const card = host.querySelector(`[data-hn-q-card="${idx}"]`);
      if (card) {
        const input = card.querySelector("[data-hn-q-input]");
        if (input) input.value = "";
        for (const sibling of card.querySelectorAll("[data-hn-opt]")) {
          sibling.classList.toggle("btn-primary", sibling.dataset.hnOpt === d.selected);
        }
      }
      if (!isLast && d.selected) qStep += 1;
      refreshAnswers();
    });
  }
  for (const input of host.querySelectorAll("[data-hn-q-input]")) {
    input.addEventListener("input", () => {
      const idx = Number(input.dataset.hnQInput);
      const d = drafts[idx] || (drafts[idx] = { selected: "", custom: "" });
      d.custom = input.value;
      const card = host.querySelector(`[data-hn-q-card="${idx}"]`);
      if (card) {
        const hasCustom = Boolean(d.custom.trim());
        for (const sibling of card.querySelectorAll("[data-hn-opt]")) {
          sibling.classList.toggle("btn-primary", !hasCustom && sibling.dataset.hnOpt === d.selected);
        }
      }
      refreshAnswers();
    });
    input.addEventListener("keydown", e => {
      if (e.key === "Enter" && !e.isComposing) {
        if (qStep < questionItems.length - 1 && qAnswered(qStep)) {
          e.preventDefault();
          qStep += 1;
          refreshAnswers();
        } else if (qStep >= questionItems.length - 1 && allQAnswered()) {
          e.preventDefault();
          submitAnswers();
        }
      }
    });
  }
  const submitAnswers = () => {
    const lines = questionItems.map((item, i) => {
      const d = drafts[i] || { selected: "", custom: "" };
      const val = (d.custom.trim() || d.selected.trim());
      return val ? `${i + 1}. ${item.question}\n回答：${val}` : null;
    }).filter(Boolean);
    if (lines.length !== questionItems.length || answerButton?.disabled) return;
    answering = true;
    submittedQuestionKeys.add(draftKey);
    questionDrafts.delete(draftKey);
    questionSteps.delete(draftKey);
    host.hidden = true;
    host.dataset.signature = "";
    Promise.resolve(onAnswer?.(lines.join("\n\n"))).then(ok => {
      if (ok === false) {
        submittedQuestionKeys.delete(draftKey);
        host.hidden = false;
        host.dataset.signature = sig;
        refreshAnswers();
      }
    }).finally(() => {
      answering = false;
    });
  };
  answerButton?.addEventListener("click", submitAnswers);
}

// Collapsible Hypernova / Plan bar (separate from Q&A card).
export function renderHypernovaPlan(host, state, { busy, turnActive, cancelling, error, onApprove, onCancel, onWake, onContinue, onSettings, onReport, onGalaxia, onExitPlan, onExecutePlan, onExecutePlanFresh, onRevisePlan }) {
  const phases = state?.phase;
  const inPlanMode = Boolean(state?.collaboration_mode === "plan");
  const proposal = state?.proposed_plan;
  const proposedPlan = String(proposal?.markdown || "").trim();
  const plan = Array.isArray(state?.plan) ? state.plan : [];
  const notes = Array.isArray(state?.notes) ? state.notes : [];
  const hasPlanWork = Boolean((state?.enabled && ["awaiting_approval", "approved", "executing", "waiting", "failed"].includes(phases)) || plan.length || error || state?.last_error);
  const visible = Boolean(hasPlanWork || proposedPlan || plan.length);
  if (!visible) { host.hidden = true; host.dataset.signature = ""; return; }
  const sid = String(state?.session_id || "");
  const collapseKey = `${host.id || "hn"}:${sid}`;
  const phaseKey = plan.length ? String(phases || "plan") : (proposedPlan ? "proposed" : "plan");
  const defaultCollapsed = false;
  let collapseEntry = planCollapseState.get(collapseKey);
  if (!collapseEntry || collapseEntry.phase !== phaseKey) {
    collapseEntry = { phase: phaseKey, collapsed: defaultCollapsed };
    planCollapseState.set(collapseKey, collapseEntry);
  }
  const sig = JSON.stringify([state, busy, turnActive, cancelling, error, collapseEntry.collapsed]);
  if (host.dataset.signature === sig && !host.hidden) return;
  host.dataset.signature = sig;
  host.hidden = false;
  host.classList.toggle("is-collapsed", collapseEntry.collapsed);
  const active = state.enabled && ACTIVE_PHASES.includes(phases);
  const disabled = busy ? " disabled" : "";
  const canApprove = state.enabled && phases === "awaiting_approval" && state.plan_revision;
  const effortLabel = value => value === null ? "模型默认" : value === undefined ? "未报告档位" : String(value);
  const attemptMeta = attempt => {
    const downgraded = attempt.status === "returned_with_downgrade" ||
      (attempt.actual_model && attempt.actual_model !== attempt.model);
    if (downgraded) {
      return [attempt.agent === "native" ? "Aureole" : attempt.agent,
        `请求：${attempt.model || "未报告模型"} / ${effortLabel(attempt.effort)}`,
        `实际：${attempt.actual_model || "未报告模型"} / ${effortLabel(attempt.actual_effort)}`,
        STATUS[attempt.status] || attempt.status, attempt.error].filter(Boolean).join(" · ");
    }
    return [attempt.agent === "native" ? "Aureole" : attempt.agent, attempt.model, attempt.effort, STATUS[attempt.status] || attempt.status, attempt.error].filter(Boolean).join(" · ");
  };
  const routeStatus = step => {
    const model = step.model || ""; const effort = step.effort || "";
    const attempts = Array.isArray(step.attempts) ? step.attempts : [];
    return `<small class="hn-step-meta">${escapeHtml([TIERS[step.complexity] || step.complexity, step.agent === "native" ? "Aureole" : step.agent, model, effort, step.requires_write ? "需写入" : null].filter(Boolean).join(" · "))}</small>
      ${attempts.map(attempt => `<small class="hn-step-meta">${escapeHtml(attemptMeta(attempt))}</small>`).join("")}`;
  };
  const notesHtml = notes.length ? `<div style="margin:6px 0;padding:5px 8px;border-left:2px solid var(--line-strong);font-size:12px;color:var(--ink-soft)">
    <strong>中途补充：</strong>${notes.map(n => `<div>${escapeHtml(n)}</div>`).join("")}
  </div>` : "";
  const proposedPlanHtml = (inPlanMode && proposedPlan)
    ? `<div style="margin:6px 0;padding:8px 10px;border:1px solid var(--line);border-radius:8px;background:var(--surface-paper);display:flex;align-items:center;justify-content:space-between;gap:8px;flex-wrap:wrap">
        <span style="font-size:12px;color:var(--ink)"><strong>实施计划已就绪</strong> · 可切换回 Default 模式执行</span>
        <div style="display:flex;gap:6px;flex-wrap:wrap">
          ${onExecutePlan ? `<button type="button" class="btn btn-sm btn-primary" data-hn-action="execute-plan"${disabled}>当前上下文执行</button>` : ""}
          ${onExecutePlanFresh ? `<button type="button" class="btn btn-sm" data-hn-action="execute-plan-fresh"${disabled}>新开上下文执行</button>` : ""}
          ${onRevisePlan ? `<button type="button" class="btn btn-sm" data-hn-action="revise-plan"${disabled}>继续修改计划</button>` : ""}
        </div>
      </div>`
    : "";
  const headLabel = "Plan";
  const headCount = plan.length
    ? (PHASES[phases] || phases || "进行中")
    : (inPlanMode ? (proposedPlan ? "计划已就绪" : "只读规划中") : (PHASES[phases] || phases || "待继续"));
  const headMeta = plan.length
    ? `${plan.filter(step => step.status === "done").length}/${plan.length}${state.enabled ? ` · ${state.route_group ? "专用路由组" : "当前模型路由"}` : ""}`
    : (inPlanMode ? "只读不修改文件" : "");
  const actionsHtml = [
    state.enabled ? `<button class="btn btn-sm" data-hn-action="settings"${disabled}>路由设置</button>` : "",
    inPlanMode && onExitPlan ? `<button type="button" class="btn btn-sm" data-hn-action="exit-plan"${disabled}>退出 /plan</button>` : "",
    canApprove ? `<button class="btn btn-sm btn-primary" data-hn-action="approve"${disabled}>审核通过并授权执行</button>` : "",
    state.enabled && phases === "waiting" ? `<button class="btn btn-sm" data-hn-action="wake"${disabled}>检查唤醒</button>` : "",
    state.enabled && (phases === "approved" || (phases === "failed" && plan.length)) ? `<button class="btn btn-sm btn-primary" data-hn-action="continue"${disabled}>继续执行</button>` : "",
    plan.some(s => s.status === "done") ? `<button class="btn btn-sm btn-primary" data-hn-action="report"${disabled}>生成 Iris Boost 报告</button>` : "",
    state.swarm_room_id && onGalaxia ? `<button class="btn btn-sm" data-hn-action="galaxia">打开项目群聊</button>` : "",
    active ? `<button class="btn btn-sm" data-hn-action="cancel"${cancelling ? " disabled" : ""}>${cancelling ? "取消处理中…" : "取消计划"}</button>` : "",
  ].filter(Boolean).join("");
  host.innerHTML = `<div class="herdr-pinned-plan-head hn-plan-head" role="button" tabindex="0" aria-expanded="${collapseEntry.collapsed ? "false" : "true"}"><span class="herdr-pinned-plan-label">${headLabel}</span><span class="herdr-pinned-plan-count">${escapeHtml(headCount)}</span><span class="herdr-pinned-plan-current">${escapeHtml(headMeta)}</span><button type="button" class="herdr-pinned-plan-toggle" data-hn-toggle>${collapseEntry.collapsed ? "展开" : "收起"}</button></div>
  <div class="herdr-pinned-plan-body hn-plan-body">
    <div class="hn-plan-scroll">
      ${state.enabled && state.lead_route_downgraded ? `<p class="hn-plan-goal" role="status">${escapeHtml(`主控 ${state.lead_model || ""} · 请求思考：${effortLabel(state.lead_effort)} · 实际思考：${effortLabel(state.lead_actual_effort)}`)}</p>` : ""}
      ${proposedPlanHtml}
      ${notesHtml}
      ${plan.length ? `<section class="turn-plan" aria-label="Plan"><ul>${plan.map(step => `<li class="${step.status === "done" ? "done" : step.status === "running" ? "doing" : step.status === "failed" ? "failed" : "pending"}"><span class="tp-status">${escapeHtml(STATUS[step.status] || step.status || "待处理")}</span><span class="tp-title">${escapeHtml(step.task)}${routeStatus(step)}${step.result ? `<small class="hn-step-meta">${escapeHtml(step.result)}</small>` : ""}</span></li>`).join("")}</ul></section>` : ""}
      ${state.enabled && state.wake_at_ms ? `<p class="hn-plan-goal">唤醒：${escapeHtml(new Date(state.wake_at_ms).toLocaleString())}</p>` : ""}
      ${error || state.last_error ? `<p class="hn-settings-error" role="alert">${escapeHtml(error || state.last_error)}</p>` : ""}
    </div>
    ${actionsHtml ? `<div class="hn-settings-actions hn-plan-actions">${actionsHtml}</div>` : ""}
  </div>`;
  const headEl = host.querySelector(".hn-plan-head");
  const toggleBtn = host.querySelector("[data-hn-toggle]");
  const toggleCollapse = () => {
    collapseEntry.collapsed = !collapseEntry.collapsed;
    host.classList.toggle("is-collapsed", collapseEntry.collapsed);
    headEl?.setAttribute("aria-expanded", collapseEntry.collapsed ? "false" : "true");
    if (toggleBtn) toggleBtn.textContent = collapseEntry.collapsed ? "展开" : "收起";
    host.dataset.signature = JSON.stringify([state, busy, turnActive, cancelling, error, collapseEntry.collapsed]);
  };
  headEl?.addEventListener("click", toggleCollapse);
  headEl?.addEventListener("keydown", e => {
    if (e.key === "Enter" || e.key === " ") { e.preventDefault(); toggleCollapse(); }
  });
  const map = {
    approve: () => onApprove(state.plan_revision),
    cancel: onCancel,
    wake: onWake,
    continue: onContinue,
    settings: onSettings,
    report: onReport,
    galaxia: () => onGalaxia?.(state.swarm_room_id),
    "exit-plan": () => onExitPlan?.(),
    "execute-plan": () => onExecutePlan?.(proposal?.revision),
    "execute-plan-fresh": () => onExecutePlanFresh?.(proposal?.revision),
    "revise-plan": () => onRevisePlan?.(),
  };
  for (const button of host.querySelectorAll("[data-hn-action]")) button.addEventListener("click", () => map[button.dataset.hnAction]?.());
}
