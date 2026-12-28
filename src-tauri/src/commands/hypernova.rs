//! Hypernova: an explicit, per-Aureole-session alignment/approval/execution state
//! machine. It is not a thinking level and never grants new tool permissions.
use crate::commands::{herdr::AgentChatSession, agent_engine::TraceHandle};
use crate::models::{now_ms,AppState};
use crate::plugins;
use serde::{Deserialize,Serialize};
use serde_json::{json,Value};
use sha2::{Digest,Sha256};
use std::{collections::{BTreeMap,HashSet},fs,path::{Path,PathBuf},sync::{LazyLock,Mutex},sync::atomic::{AtomicU64,Ordering}};
use tauri::{AppHandle,Emitter,State,Manager};
mod runtime;
use runtime::*;
pub(crate) mod wake;

const EVENT:&str="hypernova-updated";
pub(crate) const REPORT_PROMPT:&str="生成 Hypernova Iris 报告";
pub(crate) const RESUME_PROMPT:&str="继续执行已审核计划";
const TIERS:[&str;4]=["simple","regular","complex","critical"];
static IO:LazyLock<Mutex<()>>=LazyLock::new(Mutex::default);
static SEQ:AtomicU64=AtomicU64::new(0);
fn nonce()->String{format!("{}-{}",now_ms(),SEQ.fetch_add(1,Ordering::Relaxed))}
static BOOT:LazyLock<String>=LazyLock::new(||format!("{}-{}",std::process::id(),now_ms()));
fn claim_nonce()->String{format!("{}:{}",*BOOT,nonce())}
fn stale_claim(s:&HypernovaState)->bool{
    s.phase=="executing" && !s.claim_id.as_deref().is_some_and(|id|id.starts_with(&format!("{}:",*BOOT)))
}
fn recover_interrupted(config:&Path,id:&str)->Result<HypernovaState,String>{
    let s=read(config,id)?;
    if !stale_claim(&s){return Ok(s);}
    edit(config,id,|s|{
        if stale_claim(s){
            s.phase="failed".into();s.approved_revision=None;s.wake_at_ms=None;s.claim_id=None;
            s.last_error=Some("上次进程在执行时退出；操作结果未确认，禁止自动重放".into());
            for t in s.plan.iter_mut().filter(|t|t.status=="running"){t.status="failed".into();t.result=Some("进程退出，结果未确认".into());}
        }Ok(())
    })
}
fn aureole_agent()->String{"native".into()}
fn idle()->String{"idle".into()}
fn pending()->String{"pending".into()}
fn regular()->String{"regular".into()}
fn default_collab_mode()->String{"default".into()}

#[derive(Debug,Clone,Default,Serialize,Deserialize,PartialEq,Eq)]
#[serde(default)]
pub struct Route {
    #[serde(default="aureole_agent")]
    pub agent:String,
    pub model:String,
    pub effort:Option<String>,
}
#[derive(Debug,Clone,Default,Serialize,Deserialize,PartialEq,Eq)]
#[serde(default)]
pub struct RouteGroup{
    pub id:String,
    pub name:String,
    pub tiers:BTreeMap<String,Route>,
    pub updated_at_ms:u64,
}
#[derive(Debug,Clone,Default,Serialize,Deserialize,PartialEq,Eq)]
#[serde(default)]
pub struct Attempt{
    pub agent:String,pub model:String,pub effort:Option<String>,pub status:String,pub at_ms:u64,
    pub error:Option<String>,pub actual_model:Option<String>,pub actual_effort:Option<String>,
}
#[derive(Debug,Clone,Serialize,Deserialize,PartialEq,Eq)]
#[serde(default)]
pub struct PlanStep{
    pub id:String,pub task:String,pub status:String,pub complexity:String,
    pub agent:Option<String>,pub model:Option<String>,pub effort:Option<String>,
    pub requires_write:bool,pub attempts:Vec<Attempt>,pub result:Option<String>,
}
impl Default for PlanStep{
    fn default()->Self{Self{id:String::new(),task:String::new(),status:pending(),complexity:regular(),agent:None,model:None,effort:None,requires_write:false,attempts:vec![],result:None}}
}
#[derive(Debug,Clone,Default,Serialize,Deserialize,PartialEq,Eq)]
#[serde(default)]
pub struct QuestionItem{
    pub question:String,
    pub options:Vec<String>,
    pub recommended:Option<String>,
}
#[derive(Debug,Clone,Default,Serialize,Deserialize,PartialEq,Eq)]
#[serde(default)]
struct Scope{cwd:String,git_dir:String,branch:String}

/// Base conversation state is independent of Hypernova's execution claim.
#[derive(Debug,Clone,Serialize,Deserialize)]
#[serde(default)]
pub struct AsterSessionState {
    pub goal:String,
    pub collaboration_mode:String,
    pub proposed_plan:Option<PlanProposal>,
    generation:String,
}
impl Default for AsterSessionState {
    fn default()->Self {Self{goal:String::new(),collaboration_mode:default_collab_mode(),proposed_plan:None,generation:String::new()}}
}
#[derive(Debug,Clone,Serialize,Deserialize)]
pub struct PlanProposal {
    pub markdown:String,
    pub revision:String,
    scope:Scope,
}
#[derive(Debug,Clone,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanAcceptance {
    pub source_session_id:String,
    pub revision:String,
}
fn invalidate_proposal(s:&mut AsterSessionState){
    s.proposed_plan=None;s.generation=nonce();
}
fn proposal_revision(id:&str,s:&AsterSessionState,scope:&Scope,markdown:&str)->String{
    let bytes=serde_json::to_vec(&json!({"session":id,"generation":s.generation,"goal":s.goal,"scope":scope,"markdown":markdown})).unwrap_or_default();
    Sha256::digest(bytes).iter().map(|b|format!("{b:02x}")).collect()
}
#[derive(Debug,Clone,Serialize,Deserialize)]
#[serde(default)]
pub struct HypernovaState{
    pub session_id:String,pub enabled:bool,
    pub aster:AsterSessionState,
    pub phase:String,pub goal:String,
    pub questions:Vec<String>,pub question_items:Vec<QuestionItem>,pub notes:Vec<String>,
    pub plan:Vec<PlanStep>,pub plan_revision:String,
    pub network_allowed:bool,pub allow_workspace_writes:bool,pub route_group:Option<String>,
    pub wake_at_ms:Option<u64>,pub last_error:Option<String>,pub updated_at_ms:u64,
    pub lead_model:Option<String>,pub lead_effort:Option<String>,pub lead_actual_effort:Option<String>,pub lead_route_downgraded:bool,pub alignment_source:Option<String>,pub swarm_room_id:Option<String>,pub swarm_turn:Option<u32>,
    scope:Scope,answers:Vec<String>,routes:BTreeMap<String,Route>,group_snapshot:Option<RouteGroup>,
    approved_revision:Option<String>,claim_id:Option<String>,claim_started:bool,
}
impl Default for HypernovaState{
    fn default()->Self{Self{session_id:String::new(),enabled:false,aster:AsterSessionState::default(),phase:idle(),goal:String::new(),questions:vec![],question_items:vec![],notes:vec![],plan:vec![],
        plan_revision:String::new(),network_allowed:false,allow_workspace_writes:false,route_group:None,
        wake_at_ms:None,last_error:None,updated_at_ms:0,lead_model:None,lead_effort:None,lead_actual_effort:None,lead_route_downgraded:false,alignment_source:None,swarm_room_id:None,swarm_turn:None,
        scope:Scope::default(),answers:vec![],routes:BTreeMap::new(),group_snapshot:None,approved_revision:None,claim_id:None,claim_started:false}}
}
#[derive(Debug,Clone,Deserialize,Default)]
#[serde(default,deny_unknown_fields)]
pub struct ConfigPatch{
    pub enabled:Option<bool>,pub network_allowed:Option<bool>,pub allow_workspace_writes:Option<bool>,
    // Distinguish an absent field from null (clear the setting).
    #[serde(deserialize_with="nullable")]
    pub route_group:Option<Option<String>>,
    #[serde(deserialize_with="nullable")]
    pub wake_at_ms:Option<Option<u64>>,
}
fn nullable<'de,D,T:Deserialize<'de>>(de:D)->Result<Option<Option<T>>,D::Error> where D:serde::Deserializer<'de>{
    Option::<T>::deserialize(de).map(Some)
}

fn base(config:&Path)->PathBuf{config.parent().unwrap_or(Path::new(".")).join("hypernova")}
fn valid_id(id:&str)->bool{!id.is_empty()&&id.len()<=128&&id.bytes().all(|c|c.is_ascii_alphanumeric()||c==b'-'||c==b'_')}
fn state_path(config:&Path,id:&str)->Result<PathBuf,String>{
    if !id.starts_with("chat-")||!valid_id(id){return Err("无效的 Hypernova 会话 ID".into());}
    Ok(base(config).join("sessions").join(format!("{id}.json")))
}
fn read_file<T:for<'de>Deserialize<'de>>(path:&Path)->Result<Option<T>,String>{
    match fs::read(path){
        Ok(raw)=>serde_json::from_slice(&raw).map(Some).map_err(|_|"Hypernova 状态损坏；未恢复任务".into()),
        Err(e) if e.kind()==std::io::ErrorKind::NotFound=>Ok(None),
        Err(e)=>Err(e.to_string())
    }
}
fn write_file<T:Serialize>(path:&Path,value:&T)->Result<(),String>{
    fs::create_dir_all(path.parent().ok_or("缺少 Hypernova 状态目录")?).map_err(|e|e.to_string())?;
    crate::commands::write_atomic(path,&serde_json::to_vec_pretty(value).map_err(|e|e.to_string())?).map_err(|e|e.to_string())
}
fn read_unlocked(config:&Path,id:&str)->Result<HypernovaState,String>{
    let value:HypernovaState=match read_file::<Value>(&state_path(config,id)?)? {
        Some(raw)=>{
            let mut state:HypernovaState=serde_json::from_value(raw.clone()).map_err(|_|"会话状态损坏")?;
            if raw.get("aster").is_none(){
                // Old persisted plans were never scope/revision-bound. Retain
                // the goal and mode, but require a new reviewed proposal.
                if !state.enabled {
                    state.aster.goal=std::mem::take(&mut state.goal);
                    state.aster.collaboration_mode=if raw["collaboration_mode"]=="plan" {"plan"}else{"default"}.into();
                    state.questions.clear();state.question_items.clear();state.notes.clear();state.answers.clear();
                    state.plan.clear();state.plan_revision.clear();state.approved_revision=None;
                }
            }
            state
        },
        None=>HypernovaState{session_id:id.into(),..Default::default()},
    };
    if value.session_id!=id{return Err("Hypernova 会话标识不匹配".into());}Ok(value)
}
fn read(config:&Path,id:&str)->Result<HypernovaState,String>{
    let _g=IO.lock().unwrap_or_else(|e|e.into_inner());read_unlocked(config,id)
}
fn edit(config:&Path,id:&str,f:impl FnOnce(&mut HypernovaState)->Result<(),String>)->Result<HypernovaState,String>{
    let _g=IO.lock().unwrap_or_else(|e|e.into_inner());
    let mut s=read_unlocked(config,id)?;
    f(&mut s)?;s.updated_at_ms=now_ms().max(s.updated_at_ms.saturating_add(1));write_file(&state_path(config,id)?,&s)?;Ok(s)
}
fn emit(app:Option<&AppHandle>,s:&HypernovaState){if let Some(app)=app{let _=app.emit(EVENT,s);}}
fn groups_unlocked(config:&Path)->Result<Vec<RouteGroup>,String>{Ok(read_file(&base(config).join("groups.json"))?.unwrap_or_default())}
fn current_group(config:&Path,id:Option<&str>)->Result<Option<RouteGroup>,String>{
    let _g=IO.lock().unwrap_or_else(|e|e.into_inner());
    id.map(|id|groups_unlocked(config)?.into_iter().find(|g|g.id==id).ok_or("路由组不存在".into())).transpose()
}
async fn session(state:&AppState,id:&str)->Result<AgentChatSession,String>{
    let s=state.agent_sessions.read().await.iter().find(|s|s.id==id).cloned().ok_or("找不到会话")?;
    if !super::aureole_agent::is_native(&s.agent){return Err("Hypernova 仅支持 Aureole 原生会话".into());}
    Ok(s)
}
fn scope(cwd:&str)->Result<Scope,String>{
    let root=super::stella::tools::validate_safe_path(cwd,false,true)?;
    let git=|args:&[&str]|{
        let mut c=std::process::Command::new("git");
        c.current_dir(&root).args(args).env_remove("GIT_DIR").env_remove("GIT_WORK_TREE").env_remove("GIT_COMMON_DIR")
            .stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        #[cfg(windows)]{use std::os::windows::process::CommandExt;c.creation_flags(0x08000000);}
        c.output().ok().filter(|o|o.status.success()).and_then(|o|String::from_utf8(o.stdout).ok()).map(|s|s.trim().to_owned())
    };
    let git_dir=git(&["rev-parse","--absolute-git-dir"]).unwrap_or_default();
    let branch=if git_dir.is_empty(){String::new()} else {
        git(&["symbolic-ref","--short","HEAD"]).map(|s|format!("branch:{s}"))
            .or_else(||git(&["rev-parse","HEAD"]).map(|s|format!("detached:{s}"))).ok_or("无法核实当前 Git 分支")?
    };
    Ok(Scope{cwd:crate::plugins::lumen::normalize_cwd(&root.to_string_lossy()),git_dir:if git_dir.is_empty(){git_dir}else{crate::plugins::lumen::normalize_cwd(&git_dir)},branch})
}
async fn session_scope(s:&AgentChatSession)->Result<Scope,String>{let cwd=s.cwd.clone();tokio::task::spawn_blocking(move||scope(&cwd)).await.map_err(|e|e.to_string())?}
fn scope_ok(s:&HypernovaState,actual:&Scope)->Result<(),String>{
    if s.scope!=*actual{return Err("工作树或分支已变化，旧 Hypernova 授权不可继续使用；请重新对齐".into());}Ok(())
}
fn invalidate(s:&mut HypernovaState){
    s.approved_revision=None;s.claim_id=None;s.claim_started=false;s.plan_revision.clear();s.group_snapshot=None;
    s.phase=if s.goal.is_empty(){idle()}else{"aligning".into()};
    s.last_error=None;
}
fn revise_conditions(s:&mut HypernovaState,note:String){
    s.notes.push(note);
    invalidate(s);s.plan.clear();s.questions.clear();s.question_items.clear();
    s.last_error=Some("条件已更新，发送消息继续对齐，旧计划已失效".into());
}
fn reset_task(s:&mut HypernovaState){
    invalidate(s);s.answers.clear();s.questions.clear();s.question_items.clear();s.notes.clear();
    s.plan.clear();s.wake_at_ms=None;s.swarm_room_id=None;s.swarm_turn=None;
    s.lead_model=None;s.lead_effort=None;s.lead_actual_effort=None;s.lead_route_downgraded=false;
    s.alignment_source=None;s.routes.clear();
}
fn active_turn(id:&str)->Result<bool,String>{
    Ok(super::run_control::herdr_running_turns()?.iter().any(|r|r.session_id==id))
}
fn revision(s:&HypernovaState)->String{
    let plan:Vec<_>=s.plan.iter().map(|t|json!({"id":t.id,"task":t.task,"complexity":t.complexity,"requires_write":t.requires_write})).collect();
    let bytes=serde_json::to_vec(&json!({"session":s.session_id,"scope":s.scope,"goal":s.goal,"answers":s.answers,"notes":s.notes,
        "plan":plan,"network":s.network_allowed,"writes":s.allow_workspace_writes,"group":s.group_snapshot,
        "lead_model":s.lead_model,"lead_effort":s.lead_effort,"lead_actual_effort":s.lead_actual_effort,
        "lead_route_downgraded":s.lead_route_downgraded,"routes":s.routes,"wake":s.wake_at_ms})).unwrap_or_default();
    Sha256::digest(bytes).iter().map(|b|format!("{b:02x}")).collect()
}

#[tauri::command]
pub async fn hypernova_get(state:State<'_,AppState>,session_id:String)->Result<HypernovaState,String>{
    let _=session(&state,&session_id).await?;recover_interrupted(&state.config_path,&session_id)
}
#[tauri::command]
pub async fn hypernova_configure(app:AppHandle,state:State<'_,AppState>,session_id:String,patch:ConfigPatch)->Result<HypernovaState,String>{
    let sess=session(&state,&session_id).await?;
    let actual=session_scope(&sess).await?;
    recover_interrupted(&state.config_path,&session_id)?;
    if patch.enabled.is_some()&&active_turn(&session_id)?{return Err("请等待当前会话完成后切换模式".into());}
    if let Some(Some(ref id))=patch.route_group{current_group(&state.config_path,Some(id))?;}
    let result=edit(&state.config_path,&session_id,|s|{
        if s.phase=="executing"{return Err("执行中；请先取消 Hypernova".into());}
        let before=(s.enabled,s.network_allowed,s.allow_workspace_writes,s.route_group.clone(),s.wake_at_ms);
        if let Some(v)=patch.enabled{s.enabled=v;}
        if let Some(v)=patch.network_allowed{s.network_allowed=v;}
        if let Some(v)=patch.allow_workspace_writes{s.allow_workspace_writes=v;}
        if let Some(v)=patch.route_group{s.route_group=v;}
        if let Some(v)=patch.wake_at_ms{s.wake_at_ms=v;}
        if before.0!=s.enabled{
            s.goal.clear();reset_task(s);
            if s.enabled {s.wake_at_ms=patch.wake_at_ms.flatten();}
            // Base Plan is independent but an old proposal is no longer valid.
            invalidate_proposal(&mut s.aster);
        }
        if before!=(s.enabled,s.network_allowed,s.allow_workspace_writes,s.route_group.clone(),s.wake_at_ms)||s.scope!=actual{
            invalidate(s);s.scope=actual;
        }
        if !s.enabled{s.phase=idle();s.wake_at_ms=None;}
        Ok(())
    })?;
    emit(Some(&app),&result);Ok(result)
}
#[tauri::command]
pub async fn hypernova_add_note(app:AppHandle,state:State<'_,AppState>,session_id:String,note:String)->Result<HypernovaState,String>{
    let note=note.trim().to_owned();
    if note.is_empty(){return Err("补充说明不能为空".into());}
    let _=session(&state,&session_id).await?;
    let running=active_turn(&session_id)?;
    let result=edit(&state.config_path,&session_id,|s|{
        if !s.enabled {
            if !running{return Err("当前没有执行中的 Aureole 轮次，请直接发送消息".into());}
            // The ordinary turn already invalidated the previous proposal.
            // Its live queue only accepts notes before its completion gate.
            super::aureole_agent::user_input::push_live_note(&session_id,note.clone())?;
            return Ok(())
        }
        if s.phase=="executing"{return Err("请先取消执行，再修改条件并重新审核计划".into());}
        if matches!(s.phase.as_str(),"completed"|"failed"|"cancelled"){
            return Err("当前任务已结束，请发送新的任务".into());
        }
        revise_conditions(s,note.clone());
        Ok(())
    })?;
    emit(Some(&app),&result);Ok(result)
}
#[tauri::command]
pub async fn hypernova_set_goal(app:AppHandle,state:State<'_,AppState>,session_id:String,goal:String)->Result<HypernovaState,String>{
    let goal=goal.trim().to_owned();
    let sess=session(&state,&session_id).await?;
    let actual=session_scope(&sess).await?;
    let result=edit(&state.config_path,&session_id,|s|{
        if s.enabled {
            if s.phase=="executing"{return Err("执行中；请先取消 Hypernova".into());}
            if s.goal!=goal||s.scope!=actual{
                s.goal=goal.clone();s.scope=actual;reset_task(s);
            }
        }else if s.aster.goal!=goal{
            if active_turn(&session_id)?{return Err("请等待当前会话完成，或使用插话补充本轮".into());}
            s.aster.goal=goal.clone();invalidate_proposal(&mut s.aster);
        }
        Ok(())
    })?;
    emit(Some(&app),&result);Ok(result)
}
#[tauri::command]
pub async fn hypernova_set_mode(app:AppHandle,state:State<'_,AppState>,session_id:String,mode:String)->Result<HypernovaState,String>{
    let mode=mode.trim().to_ascii_lowercase();
    if !matches!(mode.as_str(),"default"|"plan"){return Err("协作模式仅支持 default 或 plan".into());}
    let _=session(&state,&session_id).await?;
    if active_turn(&session_id)?{return Err("请等待当前会话完成后切换模式".into());}
    let result=edit(&state.config_path,&session_id,|s|{
        if s.enabled{return Err("请先退出 Hypernova，再切换基础协作模式".into());}
        if active_turn(&session_id)?{return Err("请等待当前会话完成后切换模式".into());}
        if s.aster.collaboration_mode!=mode{
            s.aster.collaboration_mode=mode.clone();invalidate_proposal(&mut s.aster);
        }
        Ok(())
    })?;
    emit(Some(&app),&result);Ok(result)
}
fn extract_proposed_plan(reply:&str)->Option<String>{
    let start=reply.find("<proposed_plan>")? + "<proposed_plan>".len();
    let rest=&reply[start..];
    let end=rest.find("</proposed_plan>")?;
    let body=rest[..end].trim();
    (!body.is_empty()).then(||body.to_owned())
}
#[tauri::command]
pub async fn hypernova_list_groups(state:State<'_,AppState>)->Result<Value,String>{
    let _g=IO.lock().unwrap_or_else(|e|e.into_inner());Ok(json!({"groups":groups_unlocked(&state.config_path)?}))
}
#[derive(Deserialize)]
pub struct GroupInput{pub id:Option<String>,pub name:String,pub tiers:BTreeMap<String,Route>}
#[tauri::command]
pub async fn hypernova_upsert_group(state:State<'_,AppState>,group:GroupInput)->Result<RouteGroup,String>{
    let caps=catalog(&state).await?;
    if group.name.trim().is_empty()||group.tiers.len()!=4||TIERS.iter().any(|t|!group.tiers.contains_key(*t)){
        return Err("必须为四个复杂度档位配置模型和路由组名称".into());
    }
    let mut tiers=group.tiers;
    for route in tiers.values_mut(){
        if route.agent.is_empty(){route.agent=aureole_agent();}
        validate_route(route,&caps)?;
    }
    let id=group.id.filter(|id|!id.is_empty()).unwrap_or_else(||format!("route-{}",nonce()));
    if !valid_id(&id){return Err("无效路由组 ID".into());}
    let value=RouteGroup{id:id.clone(),name:group.name.trim().into(),tiers,updated_at_ms:now_ms()};
    let _g=IO.lock().unwrap_or_else(|e|e.into_inner());
    let mut groups=groups_unlocked(&state.config_path)?;
    groups.retain(|g|g.id!=id);groups.push(value.clone());write_file(&base(&state.config_path).join("groups.json"),&groups)?;
    Ok(value)
}
#[tauri::command]
pub async fn hypernova_delete_group(state:State<'_,AppState>,group_id:String)->Result<Value,String>{
    let _g=IO.lock().unwrap_or_else(|e|e.into_inner());
    let mut groups=groups_unlocked(&state.config_path)?;groups.retain(|g|g.id!=group_id);
    write_file(&base(&state.config_path).join("groups.json"),&groups)?;Ok(json!({"ok":true}))
}
#[tauri::command]
pub async fn hypernova_approve(app:AppHandle,state:State<'_,AppState>,session_id:String,plan_revision:String)->Result<HypernovaState,String>{
    let sess=session(&state,&session_id).await?;let actual=session_scope(&sess).await?;
    let current=read(&state.config_path,&session_id)?;
    let group=current_group(&state.config_path,current.route_group.as_deref())?;
    let result=approve_state(&state.config_path,&session_id,&actual,&plan_revision,group)?;
    emit(Some(&app),&result);Ok(result)
}
fn approve_state(config:&Path,id:&str,actual:&Scope,plan_revision:&str,group:Option<RouteGroup>)->Result<HypernovaState,String>{
    edit(config,id,|s|{
        scope_ok(s,actual)?;
        if !s.enabled||s.phase!="awaiting_approval"||!s.questions.is_empty()||s.plan.is_empty()||
            s.plan_revision!=plan_revision||revision(s)!=plan_revision||s.group_snapshot!=group{
            return Err("计划、路由或权限已变化，或尚未完成澄清；请重新对齐".into());
        }
        if s.plan.iter().any(|t|t.requires_write)&&!s.allow_workspace_writes{
            return Err("计划含文件修改；请先明确允许工作树写入并重新对齐".into());
        }
        s.approved_revision=Some(plan_revision.into());
        s.phase=if s.wake_at_ms.is_some(){"waiting".into()}else{"approved".into()};
        Ok(())
    })
}
#[tauri::command]
pub async fn hypernova_cancel(app:AppHandle,state:State<'_,AppState>,session_id:String)->Result<HypernovaState,String>{
    let _=session(&state,&session_id).await?;
    let running=super::run_control::herdr_running_turns().ok().and_then(|runs|runs.into_iter().find(|r|r.session_id==session_id));
    let s=edit(&state.config_path,&session_id,|s|{
        s.phase="cancelled".into();s.approved_revision=None;s.wake_at_ms=None;s.last_error=Some("用户已取消；已执行操作不会撤销".into());
        for t in s.plan.iter_mut().filter(|t|t.status=="running"){t.status="failed".into();t.result=Some("执行结果未确认，禁止自动重放".into());}
        Ok(())
    })?;
    if let(Some(room),Some(turn))=(&s.swarm_room_id,s.swarm_turn){
        super::stella::galaxia::cancel_hypernova_room(&state,Some(&app),&session_id,&s.scope.cwd,room,turn).await;
    }
    if let Some(run)=running{let _=super::run_control::herdr_cancel_turn(session_id,run.run_id);}
    emit(Some(&app),&s);Ok(s)
}
#[tauri::command]
pub async fn hypernova_wake(app:AppHandle,state:State<'_,AppState>,session_id:String)->Result<HypernovaState,String>{
    let _=session(&state,&session_id).await?;
    match claim_due(&state,&session_id,now_ms()).await?{
        Some(DueEvent::Claim(claim))=>{run_due(&app,&state,claim).await?;}
        Some(DueEvent::Invalidated(s))=>emit(Some(&app),&s),
        None=>{}
    }
    read(&state.config_path,&session_id)
}

#[derive(Debug,Clone)]
pub(crate) struct DueClaim{pub session:AgentChatSession,pub claim_id:String}
pub(crate) enum DueEvent{Claim(DueClaim),Invalidated(HypernovaState)}

/// The atomic admission compares the precise observed waiting revision before
/// writing a new claim. Errors (deleted scope/group/permission changes) are
/// terminal invalidations, not an endlessly retried alarm.
fn admit_due(config:&Path,sess:AgentChatSession,observed:&HypernovaState,now:u64,
    actual:Result<Scope,String>,group:Result<Option<RouteGroup>,String>,permission_ok:bool
)->Result<Option<DueEvent>,String>{
    let _g=IO.lock().unwrap_or_else(|e|e.into_inner());
    let mut s=read_unlocked(config,&sess.id)?;
    if !s.enabled||s.phase!="waiting"||!s.wake_at_ms.is_some_and(|n|n<=now)
        ||s.plan_revision!=observed.plan_revision||s.wake_at_ms!=observed.wake_at_ms{return Ok(None);}
    let valid=actual.as_ref().is_ok_and(|scope|scope_ok(&s,scope).is_ok())&&
        group.as_ref().is_ok_and(|g|*g==s.group_snapshot)&&permission_ok&&
        s.approved_revision.as_deref()==Some(&s.plan_revision)&&revision(&s)==s.plan_revision;
    if !valid{
        s.phase="failed".into();s.last_error=Some("定时任务的已审核工作树、路由或权限失效；需重新对齐".into());
        s.approved_revision=None;s.wake_at_ms=None;s.claim_id=None;s.claim_started=false;s.updated_at_ms=now_ms();
        write_file(&state_path(config,&sess.id)?,&s)?;return Ok(Some(DueEvent::Invalidated(s)));
    }
    let token=claim_nonce();
    s.phase="executing".into();s.claim_id=Some(token.clone());s.claim_started=false;s.wake_at_ms=None;s.updated_at_ms=now_ms();
    write_file(&state_path(config,&sess.id)?,&s)?;Ok(Some(DueEvent::Claim(DueClaim{session:sess,claim_id:token})))
}
/// Claim due jobs once, durably, before spawning any worker. A crash after
/// admission is ambiguous and cannot automatically replay an executing claim.
pub(crate) async fn claim_due(state:&AppState,session_id:&str,now:u64)->Result<Option<DueEvent>,String>{
    let sess=session(state,session_id).await?;
    let prior=read(&state.config_path,session_id)?;
    if stale_claim(&prior){return recover_interrupted(&state.config_path,session_id).map(|s|Some(DueEvent::Invalidated(s)));}
    if !prior.enabled||prior.phase!="waiting"||!prior.wake_at_ms.is_some_and(|n|n<=now){return Ok(None);}
    // Let an already active native turn finish; it must not race a wake claim.
    if super::run_control::herdr_running_turns()?.iter().any(|r|r.session_id==session_id){return Ok(None);}
    let actual=session_scope(&sess).await;
    let group=current_group(&state.config_path,prior.route_group.as_deref());
    let permission_ok=!prior.plan.iter().any(|p|p.requires_write)||!plugins_readonly_mode(state,None).await;
    admit_due(&state.config_path,sess,&prior,now,actual,group,permission_ok)
}
fn start_due(config:&Path,id:&str,token:&str)->Result<HypernovaState,String>{
    edit(config,id,|s|{
        if !s.enabled||s.phase!="executing"||s.claim_id.as_deref()!=Some(token)||s.claim_started
            ||s.approved_revision.as_deref()!=Some(&s.plan_revision){
            return Err("定时任务领取标识已过期或已开始；未执行".into());
        }
        s.claim_started=true;Ok(())
    })
}
static DUE_ADMISSIONS:LazyLock<Mutex<HashSet<String>>>=LazyLock::new(Mutex::default);
struct AdmissionGuard(String);
impl AdmissionGuard{
    fn start(token:&str)->Result<Self,String>{
        let mut current=DUE_ADMISSIONS.lock().unwrap_or_else(|e|e.into_inner());
        if !current.insert(token.into()){return Err("相同定时领取已在派发，未重复执行".into());}
        Ok(Self(token.into()))
    }
}
impl Drop for AdmissionGuard{
    fn drop(&mut self){DUE_ADMISSIONS.lock().unwrap_or_else(|e|e.into_inner()).remove(&self.0);}
}
fn fail_unstarted_claim(config:&Path,id:&str,token:&str)->Result<HypernovaState,String>{
    edit(config,id,|s|{
        if s.phase=="executing"&&s.claim_id.as_deref()==Some(token)&&!s.claim_started{
            s.phase="failed".into();s.approved_revision=None;s.claim_id=None;s.last_error=Some("定时领取未能启动会话；未执行，不自动重放".into());
        }Ok(())
    })
}
pub(crate) async fn run_due(app:&AppHandle,state:&AppState,claim:DueClaim)->Result<Value,String>{
    let session=claim.session;
    let token=claim.claim_id;
    let _admitted=AdmissionGuard::start(&token)?;
    let did_start=std::sync::atomic::AtomicBool::new(false);
    let trace=TraceHandle::start("chat","native","native",&session.cwd,&session.id,None,None,RESUME_PROMPT);
    // Registration must succeed before creating a failure guard, so a stale
    // or duplicate dispatcher cannot mark a different live claim as failed.
    let result=super::run_control::controlled(app,&session.id,async{
        let current=start_due(&state.config_path,&session.id,&token)?;
        did_start.store(true,Ordering::Release);
        emit(Some(app),&current);
        let mut guard=ExecutionGuard::new(&state.config_path,&session.id,Some(token.clone()),Some(app));
        let result=match crate::agent_hooks::Run::begin_checked(app,&session).await{
            Ok(mut hooks)=>{
                let out=execute_claimed(Some(app),state,&session,&trace,current).await;
                hooks.outcome=if out.is_ok(){"success"}else{"error"};
                if let Some(watch)=hooks.trail.take(){let _=watch.finish().await;}
                out
            }
            Err(e)=>Err(e),
        };
        guard.finish(&result);result
    }).await;
    if result.is_err()&&!did_start.load(Ordering::Acquire){
        if let Ok(s)=fail_unstarted_claim(&state.config_path,&session.id,&token){emit(Some(app),&s);}
    }
    match &result{Ok(v)=>trace.finish_ok(v["reply"].as_str().unwrap_or_default().chars().count()),Err(e)=>trace.finish_err(e)}
    result
}

fn accept_proposal(config:&Path,source_id:&str,target_id:&str,actual:&Scope,revision_id:&str)->Result<(HypernovaState,PlanProposal),String>{
    let _g=IO.lock().unwrap_or_else(|e|e.into_inner());
    let mut source=read_unlocked(config,source_id)?;
    let proposal=source.aster.proposed_plan.clone().ok_or("没有当前已审阅计划")?;
    if (source_id!=target_id&&active_turn(source_id)?)||source.enabled||source.aster.collaboration_mode!="plan"||proposal.scope!=*actual||
        proposal.revision!=revision_id||proposal_revision(source_id,&source.aster,actual,&proposal.markdown)!=revision_id {
        return Err("计划版本或当前工作树已变化，请重新规划".into());
    }
    if source_id!=target_id {
        let mut target=read_unlocked(config,target_id)?;
        if target.enabled||target.aster.collaboration_mode!="default"||target.aster.proposed_plan.is_some()||!target.aster.generation.is_empty(){
            return Err("新会话已配置其他协作任务".into());
        }
        target.aster.goal=source.aster.goal.clone();
        invalidate_proposal(&mut target.aster);
        target.updated_at_ms=now_ms().max(target.updated_at_ms.saturating_add(1));
        write_file(&state_path(config,target_id)?,&target)?;
    }
    source.aster.collaboration_mode="default".into();
    invalidate_proposal(&mut source.aster);
    source.updated_at_ms=now_ms().max(source.updated_at_ms.saturating_add(1));
    write_file(&state_path(config,source_id)?,&source)?;
    Ok((source,proposal))
}
pub(crate) async fn dispatch(app:&AppHandle,state:&AppState,session:&AgentChatSession,prompt:&str,model:Option<&str>,
    thinking:Option<&str>,mode:Option<&str>,acceptance:Option<PlanAcceptance>,trace:&TraceHandle)->Result<Value,String>{
    let mut s=recover_interrupted(&state.config_path,&session.id)?;
    if let Some(accepted)=acceptance{
        let source=self::session(state,&accepted.source_session_id).await?;
        let actual=session_scope(session).await?;
        if session_scope(&source).await?!=actual{return Err("源计划与执行会话工作树不同".into());}
        if source.id!=session.id&&active_turn(&source.id)?{return Err("源计划会话正在更新".into());}
        let (source_state,proposal)=accept_proposal(&state.config_path,&source.id,&session.id,&actual,&accepted.revision)?;
        emit(Some(app),&source_state);
        s=read(&state.config_path,&session.id)?;
        if source.id!=session.id{emit(Some(app),&s);}
        let exact_prompt=format!("请执行以下已确认的实施计划（版本 {}）：\n\n{}",proposal.revision,proposal.markdown);
        return super::aureole_agent::run_with_collab(app,state,session,&exact_prompt,model,thinking,mode,"default",&s.aster.goal,trace).await;
    }
    if !s.enabled{
        let collab=if s.aster.collaboration_mode=="plan"{"plan"}else{"default"};
        let prepared=edit(&state.config_path,&session.id,|n|{
            if n.enabled||n.aster.collaboration_mode!=collab{return Err("协作模式已变化，请重新发送".into());}
            invalidate_proposal(&mut n.aster);Ok(())
        })?;
        let actual=if collab=="plan"{Some(session_scope(session).await?)}else{None};
        emit(Some(app),&prepared);
        let result=super::aureole_agent::run_with_collab(app,state,session,prompt,model,thinking,mode,collab,&prepared.aster.goal,trace).await;
        if let (Some(scope),Ok(val))=(actual,result.as_ref()) {
            if let Some(plan_md)=val["reply"].as_str().and_then(extract_proposed_plan) {
                if session_scope(session).await?==scope {
                    if let Ok(updated)=edit(&state.config_path,&session.id,|n|{
                        if n.enabled||n.aster.collaboration_mode!="plan"||n.aster.generation!=prepared.aster.generation{
                            return Err("规划条件已变化，旧计划不再有效".into());
                        }
                        let revision=proposal_revision(&session.id,&n.aster,&scope,&plan_md);
                        n.aster.proposed_plan=Some(PlanProposal{markdown:plan_md,revision,scope});Ok(())
                    }){emit(Some(app),&updated);}
                }
            }
        }
        return result;
    }
    if prompt.trim()==REPORT_PROMPT{return report_inner(app,state,session,&s,trace).await;}
    if prompt.trim()==RESUME_PROMPT{
        if s.phase=="waiting"{return Ok(json!({"reply":"已批准，等待定时唤醒。","mode":"hypernova-waiting","agent_session_id":session.id}));}
        if s.phase!="approved"{return Err("必须先在 Hypernova 审核并批准计划".into());}
        if model.filter(|m|!m.trim().is_empty()).is_some_and(|m|Some(m)!=s.lead_model.as_deref()){return Err("模型与审核计划不同；请重新对齐".into());}
        if plugins_readonly_mode(state,mode).await && s.allow_workspace_writes{return Err("当前会话为只读，不能执行已审批写入计划".into());}
        let actual=session_scope(session).await?;
        let group=current_group(&state.config_path,s.route_group.as_deref())?;
        let claim=edit(&state.config_path,&session.id,|n|{
            scope_ok(n,&actual)?;
            if n.phase!="approved"||n.group_snapshot!=group||n.approved_revision.as_deref()!=Some(&n.plan_revision)||revision(n)!=n.plan_revision{return Err("授权已失效，需重新对齐".into());}
            n.phase="executing".into();n.claim_id=Some(claim_nonce());n.claim_started=true;Ok(())
        })?;
        emit(Some(app),&claim);
        let mut guard=ExecutionGuard::new(&state.config_path,&session.id,claim.claim_id.clone(),Some(app));
        let result=execute_claimed(Some(app),state,session,trace,claim).await;
        guard.finish(&result);return result;
    }
    if s.phase=="executing"{return Err("Hypernova 已在执行；请先取消".into());}
    align(Some(app),state,session,prompt,model,trace).await
}

async fn plugins_readonly_mode(state:&AppState,mode:Option<&str>)->bool{
    let cfg=state.config.read().await.plugins.agent_config("native");
    plugins::agents::resolve_permission_mode(mode,&cfg)=="readonly"
}

#[tauri::command]
pub async fn hypernova_report(app:AppHandle,state:State<'_,AppState>,session_id:String)->Result<Value,String>{
    let sess=session(&state,&session_id).await?;
    let current=recover_interrupted(&state.config_path,&session_id)?;
    let trace=TraceHandle::start("chat","native","native",&sess.cwd,&sess.id,current.lead_model.as_deref(),current.lead_effort.as_deref(),REPORT_PROMPT);
    let result=super::run_control::controlled(&app,&sess.id,report_inner(&app,&state,&sess,&current,&trace)).await;
    match &result{Ok(v)=>trace.finish_ok(v["reply"].as_str().unwrap_or_default().chars().count()),Err(e)=>trace.finish_err(e)}
    result
}
async fn report_inner(app:&AppHandle,state:&AppState,session:&AgentChatSession,s:&HypernovaState,trace:&TraceHandle)->Result<Value,String>{
    if !s.enabled||s.phase!="completed"||s.plan.iter().any(|p|p.status!="done") {return Err("仅已完成的 Hypernova 任务可以生成 Iris 报告".into());}
    scope_ok(s,&session_scope(session).await?)?;
    let model=s.lead_model.as_deref().ok_or("缺少已审核模型")?;
    let prompt=format!("仅为已完成 Hypernova 任务按需生成 Iris 交互报告。目标：{}。真实记录：{}。必须用 Iris render，展示实际结论、依据、局限性和未独立核实项。只读报告，不执行任务、不编辑、不派发。不虚构结果。",s.goal,json!(s.plan));
    let result=super::aureole_agent::run_hypernova_report(app,state,session,&prompt,model,
        s.lead_effort.as_deref().or(Some(super::aureole_agent::HYPERNOVA_MODEL_DEFAULT)),&s.plan_revision,trace).await?;
    if result["successful_iris"].as_u64().unwrap_or(0)==0{return Err("模型未成功生成 Iris 报告".into());}
    Ok(result)
}

/// Internal typed scope passed through Galaxia to the native headless
/// worker, separate from model reasoning preference and tool arguments.
#[derive(Debug,Clone)]
pub(crate) struct WorkerScope{pub(crate) session_id:String,pub(crate) claim_id:String,pub(crate) aligning:bool}
pub(crate) async fn validate_worker_scope(state:&AppState,cwd:&str,worker:&WorkerScope)->Result<(),String>{
    let sess=session(state,&worker.session_id).await?;
    if plugins::lumen::normalize_cwd(&sess.cwd)!=plugins::lumen::normalize_cwd(cwd){return Err("Hypernova worker 不得读取其他工作树".into());}
    let actual=session_scope(&sess).await?;
    let s=read(&state.config_path,&worker.session_id)?;
    let phase_ok=if worker.aligning{s.phase=="aligning"}else{
        s.phase=="executing"&&s.claim_started&&s.approved_revision.as_deref()==Some(&s.plan_revision)
    };
    if !s.enabled||!phase_ok||s.claim_id.as_deref()!=Some(&worker.claim_id){return Err("Hypernova worker 已取消或旧任务授权失效".into());}
    scope_ok(&s,&actual)?;
    if current_group(&state.config_path,s.route_group.as_deref())?!=s.group_snapshot{return Err("Hypernova 路由组已变化".into());}
    Ok(())
}
pub(crate) async fn validate_managed_scope(state:&AppState,session:&AgentChatSession,claim:&str,tool:Option<&str>)->Result<(),String>{
    let actual=session_scope(session).await?;
    let readonly=plugins_readonly_mode(state,None).await;
    let s=read(&state.config_path,&session.id)?;
    if !s.enabled||s.phase!="executing"||s.claim_id.as_deref()!=Some(claim)||!s.claim_started||
        s.approved_revision.as_deref()!=Some(&s.plan_revision){return Err("Hypernova 执行授权已变化，未执行工具".into());}
    scope_ok(&s,&actual)?;
    if current_group(&state.config_path,s.route_group.as_deref())?!=s.group_snapshot{return Err("路由组已变化，未执行工具".into());}
    if readonly||!s.allow_workspace_writes{return Err("当前工作树写入授权已失效".into());}
    if tool==Some("run_command")&&!s.network_allowed{return Err("没有已审核的本地命令/网络许可".into());}
    Ok(())
}
pub(crate) async fn validate_report_scope(state:&AppState,session:&AgentChatSession,revision_id:&str)->Result<(),String>{
    let actual=session_scope(session).await?;
    let s=read(&state.config_path,&session.id)?;
    if !s.enabled||s.phase!="completed"||s.plan_revision!=revision_id||s.plan.iter().any(|t|t.status!="done"){
        return Err("Hypernova 报告任务状态已变化".into());
    }
    scope_ok(&s,&actual)
}

#[cfg(test)]
mod tests;
