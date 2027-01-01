//! Hypernova mode: user approval, route preferences and durable wake.
//! Goal/Plan and model/tool execution belong to Aureole.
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
pub(crate) use runtime::{schedule_wake,wake_definition,timer_definition,read_timer};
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
            // The last persisted observation is the latest known execution time after a crash.
            s.timer.interrupt(s.updated_at_ms);
            s.phase="failed".into();s.approved_revision=None;s.wake_at_ms=None;s.claim_id=None;
            s.last_error=Some("上次进程在执行时退出；操作结果未确认，禁止自动重放".into());
        }Ok(())
    })
}
fn aureole_agent()->String{"native".into()}
fn idle()->String{"idle".into()}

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
/// The approved text is a durable alarm input, not a second execution plan.
#[derive(Debug,Clone,Default,Serialize,Deserialize,PartialEq,Eq)]
#[serde(default)]
pub struct ApprovedPlan { pub task:String }
#[derive(Debug,Clone,Default,Serialize,Deserialize,PartialEq,Eq)]
#[serde(default)]
struct Scope{cwd:String}

/// Task-local wall clock and active-turn clock. Waiting for later wake/approval
/// is not active execution. No deadlines or scheduling decisions depend on this.
#[derive(Debug,Clone,Default,Serialize,Deserialize)]
#[serde(default)]
pub struct TaskTimer {
    started_at_ms:Option<u64>,
    active_since_ms:Option<u64>,
    active_ms:u64,
    ended_at_ms:Option<u64>,
    interrupted:bool,
}
impl TaskTimer {
    fn observe(&mut self, now:u64, active:bool, ended:bool) {
        if active {
            self.started_at_ms.get_or_insert(now);
            self.active_since_ms.get_or_insert(now);
        } else if let Some(start)=self.active_since_ms.take() {
            self.active_ms=self.active_ms.saturating_add(now.saturating_sub(start));
        }
        if ended && self.started_at_ms.is_some() {self.ended_at_ms.get_or_insert(now);}
        else {self.ended_at_ms=None;}
    }
    fn interrupt(&mut self,last_seen:u64) {
        if self.active_since_ms.is_some() {
            self.interrupted=true;
            self.observe(last_seen,false,true);
        }
    }
    fn snapshot(&self,now:u64)->Value {
        let turn=self.active_since_ms.map(|start|now.saturating_sub(start)).unwrap_or(0);
        let elapsed=self.started_at_ms.map(|start|self.ended_at_ms.unwrap_or(now).saturating_sub(start));
        json!({"started_at_ms":self.started_at_ms,"now_ms":now,
            "elapsed_ms":elapsed,"active_elapsed_ms":self.active_ms.saturating_add(turn),
            "current_turn_elapsed_ms":turn,"running":self.active_since_ms.is_some(),
            "active_time_lower_bound":self.interrupted})
    }
}
fn observe_timer(s:&mut HypernovaState,now:u64) {
    let active=s.enabled && (s.phase=="aligning" && s.claim_id.is_some()
        || s.phase=="executing" && s.claim_started);
    let ended=!s.enabled||matches!(s.phase.as_str(),"idle"|"completed"|"failed"|"cancelled");
    s.timer.observe(now,active,ended);
}
#[derive(Debug,Clone,Serialize,Deserialize)]
#[serde(default)]
pub struct HypernovaState{
    pub session_id:String,pub enabled:bool,
    pub phase:String,pub goal:String,
    pub plan:Vec<ApprovedPlan>,pub plan_revision:String,
    pub route_group:Option<String>,
    pub wake_at_ms:Option<u64>,pub last_error:Option<String>,pub updated_at_ms:u64,
    pub timer:TaskTimer,
    pub lead_model:Option<String>,pub lead_effort:Option<String>,pub lead_actual_effort:Option<String>,pub lead_route_downgraded:bool,pub alignment_source:Option<String>,
    scope:Scope,
    approved_revision:Option<String>,claim_id:Option<String>,claim_started:bool,
}
impl Default for HypernovaState{
    fn default()->Self{Self{session_id:String::new(),enabled:false,phase:idle(),goal:String::new(),plan:vec![],
        plan_revision:String::new(),route_group:None,
        wake_at_ms:None,last_error:None,updated_at_ms:0,timer:TaskTimer::default(),lead_model:None,lead_effort:None,lead_actual_effort:None,lead_route_downgraded:false,alignment_source:None,
        scope:Scope::default(),approved_revision:None,claim_id:None,claim_started:false}}
}
#[derive(Debug,Clone,Deserialize,Default)]
#[serde(default,deny_unknown_fields)]
pub struct ConfigPatch{
    pub enabled:Option<bool>,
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
    let value:HypernovaState=read_file(&state_path(config,id)?)?.unwrap_or_else(||HypernovaState{session_id:id.into(),..Default::default()});
    if value.session_id!=id{return Err("Hypernova 会话标识不匹配".into());}Ok(value)
}
fn read(config:&Path,id:&str)->Result<HypernovaState,String>{
    let _g=IO.lock().unwrap_or_else(|e|e.into_inner());read_unlocked(config,id)
}
fn edit(config:&Path,id:&str,f:impl FnOnce(&mut HypernovaState)->Result<(),String>)->Result<HypernovaState,String>{
    let _g=IO.lock().unwrap_or_else(|e|e.into_inner());
    let mut s=read_unlocked(config,id)?;
    f(&mut s)?;let now=now_ms();observe_timer(&mut s,now);
    s.updated_at_ms=now.max(s.updated_at_ms.saturating_add(1));write_file(&state_path(config,id)?,&s)?;Ok(s)
}
fn emit(app:Option<&AppHandle>,s:&HypernovaState){if let Some(app)=app{let _=app.emit(EVENT,s);}}
fn groups_unlocked(config:&Path)->Result<Vec<RouteGroup>,String>{Ok(read_file(&base(config).join("groups.json"))?.unwrap_or_default())}
fn current_group(config:&Path,id:Option<&str>)->Result<Option<RouteGroup>,String>{
    let _g=IO.lock().unwrap_or_else(|e|e.into_inner());
    id.map(|id|groups_unlocked(config)?.into_iter().find(|g|g.id==id).ok_or("路由组不存在".into())).transpose()
}
async fn session(state:&AppState,id:&str)->Result<AgentChatSession,String>{
    let s=state.agent_sessions.read().await.iter().find(|s|s.id==id).cloned().ok_or("找不到会话")?;
    if !super::aureole_agent::is_native(&s.agent){return Err("Hypernova 仅支持 Aureole 会话".into());}
    Ok(s)
}
fn scope(cwd:&str)->Result<Scope,String>{
    let root=super::stella::tools::validate_safe_path(cwd,false,true)?;
    Ok(Scope{cwd:crate::plugins::lumen::normalize_cwd(&root.to_string_lossy())})
}
async fn session_scope(s:&AgentChatSession)->Result<Scope,String>{let cwd=s.cwd.clone();tokio::task::spawn_blocking(move||scope(&cwd)).await.map_err(|e|e.to_string())?}
fn scope_ok(s:&HypernovaState,actual:&Scope)->Result<(),String>{
    if s.scope.cwd!=actual.cwd{return Err("会话工作目录已变化".into());}Ok(())
}
fn invalidate(s:&mut HypernovaState){
    s.approved_revision=None;s.claim_id=None;s.claim_started=false;s.plan_revision.clear();
    s.phase=if s.goal.is_empty(){idle()}else{"aligning".into()};
    s.last_error=None;
}
fn active_turn(id:&str)->Result<bool,String>{
    Ok(super::run_control::herdr_running_turns()?.iter().any(|r|r.session_id==id))
}
fn revision(s:&HypernovaState)->String{
    // Identify the actual proposal the user approved. Changing model, route
    // preferences, branch or alarm time is not a different user plan.
    let plan:Vec<_>=s.plan.iter().map(|t|&t.task).collect();
    let bytes=serde_json::to_vec(&json!({"session":s.session_id,"goal":s.goal,"plan":plan})).unwrap_or_default();
    Sha256::digest(bytes).iter().map(|b|format!("{b:02x}")).collect()
}

#[tauri::command]
pub async fn hypernova_get(state:State<'_,AppState>,session_id:String)->Result<HypernovaState,String>{
    let _=session(&state,&session_id).await?;recover_interrupted(&state.config_path,&session_id)
}
#[tauri::command]
pub async fn hypernova_configure(app:AppHandle,state:State<'_,AppState>,session_id:String,patch:ConfigPatch)->Result<HypernovaState,String>{
    let sess=session(&state,&session_id).await?;
    super::aureole_state::read(&state.config_path,&session_id)?;
    let actual=session_scope(&sess).await?;
    recover_interrupted(&state.config_path,&session_id)?;
    if patch.enabled.is_some()&&active_turn(&session_id)?{return Err("请等待当前会话完成后切换模式".into());}
    if let Some(Some(ref id))=patch.route_group{current_group(&state.config_path,Some(id))?;}
    let result=edit(&state.config_path,&session_id,|s|{
        let was_enabled=s.enabled;
        if let Some(v)=patch.enabled{s.enabled=v;}
        if let Some(v)=patch.route_group{s.route_group=v;}
        if let Some(v)=patch.wake_at_ms{s.wake_at_ms=v;}
        if was_enabled!=s.enabled && s.enabled{
            if patch.wake_at_ms.is_some(){s.wake_at_ms=patch.wake_at_ms.flatten();}
        }
        s.scope=actual;
        if s.enabled && !s.plan.is_empty() && !s.plan_revision.is_empty(){
            s.plan_revision=revision(s);
            if s.approved_revision.is_some(){s.approved_revision=Some(s.plan_revision.clone());}
        }
        if !s.enabled{s.wake_at_ms=None;}
        Ok(())
    })?;
    emit(Some(&app),&result);Ok(result)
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
    if group.name.trim().is_empty(){
        return Err("请输入路由组名称".into());
    }
    let mut tiers=BTreeMap::new();
    for (tier,mut route) in group.tiers{
        if !TIERS.contains(&tier.as_str()) || route.model.trim().is_empty(){continue;}
        if route.agent.is_empty(){route.agent=aureole_agent();}
        validate_route(&route,&caps)?;
        tiers.insert(tier,route);
    }
    if tiers.is_empty(){
        return Err("请至少为一个复杂度档位配置模型".into());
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
    let result=approve_state(&state.config_path,&session_id,&actual,&plan_revision)?;
    emit(Some(&app),&result);Ok(result)
}
fn approve_state(config:&Path,id:&str,actual:&Scope,plan_revision:&str)->Result<HypernovaState,String>{
    edit(config,id,|s|{
        if !s.enabled||s.plan.is_empty()||!matches!(s.phase.as_str(),"awaiting_approval"|"failed"|"cancelled"){
            return Err("当前没有可审核的计划".into());
        }
        if !plan_revision.is_empty()&&!s.plan_revision.is_empty()&&s.plan_revision!=plan_revision{
            return Err("计划已更新，请重新确认".into());
        }
        s.scope=actual.clone();
        s.plan_revision=revision(s);
        s.approved_revision=Some(s.plan_revision.clone());
        s.last_error=None;
        s.phase=if s.wake_at_ms.is_some(){"waiting".into()}else{"approved".into()};
        Ok(())
    })
}
#[tauri::command]
pub async fn hypernova_cancel(app:AppHandle,state:State<'_,AppState>,session_id:String)->Result<HypernovaState,String>{
    let _=session(&state,&session_id).await?;
    let running=super::run_control::herdr_running_turns().ok().and_then(|runs|runs.into_iter().find(|r|r.session_id==session_id));
    let s=edit(&state.config_path,&session_id,|s|{
        s.phase="cancelled".into();s.approved_revision=None;s.wake_at_ms=None;s.claim_id=None;s.claim_started=false;s.last_error=Some("用户已取消；已执行操作不会撤销".into());
        Ok(())
    })?;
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

/// Atomically claim the observed alarm once; changing routes or branches
/// does not invalidate an approved goal.
fn admit_due(config:&Path,sess:AgentChatSession,observed:&HypernovaState,now:u64,
    actual:Result<Scope,String>
)->Result<Option<DueEvent>,String>{
    let _g=IO.lock().unwrap_or_else(|e|e.into_inner());
    let mut s=read_unlocked(config,&sess.id)?;
    if !s.enabled||s.phase!="waiting"||!s.wake_at_ms.is_some_and(|n|n<=now)
        ||s.plan_revision!=observed.plan_revision||s.wake_at_ms!=observed.wake_at_ms{return Ok(None);}
    let valid=actual.as_ref().is_ok_and(|scope|scope_ok(&s,scope).is_ok())
        && s.approved_revision.as_deref()==Some(&s.plan_revision);
    if !valid{
        s.phase="failed".into();s.last_error=Some("定时任务的会话目录或已批准计划不可用".into());
        s.approved_revision=None;s.wake_at_ms=None;s.claim_id=None;s.claim_started=false;s.updated_at_ms=now_ms();
        observe_timer(&mut s,now);
        write_file(&state_path(config,&sess.id)?,&s)?;return Ok(Some(DueEvent::Invalidated(s)));
    }
    let token=claim_nonce();
    s.phase="executing".into();s.claim_id=Some(token.clone());s.claim_started=false;s.wake_at_ms=None;s.updated_at_ms=now_ms();
    observe_timer(&mut s,now);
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
    admit_due(&state.config_path,sess,&prior,now,actual)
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

pub(crate) fn enabled(config:&Path,id:&str)->Result<bool,String>{Ok(read(config,id)?.enabled)}
pub(crate) async fn dispatch(app:&AppHandle,state:&AppState,session:&AgentChatSession,prompt:&str,model:Option<&str>,
    thinking:Option<&str>,mode:Option<&str>,trace:&TraceHandle)->Result<Value,String>{
    let s=recover_interrupted(&state.config_path,&session.id)?;
    if !s.enabled{return Err("当前会话未开启 Hypernova".into());}
    if prompt.trim()==REPORT_PROMPT{return report_inner(app,state,session,&s,trace).await;}
    if prompt.trim()==RESUME_PROMPT{
        if s.phase=="waiting"{return Ok(json!({"reply":"已批准，等待定时唤醒。","mode":"hypernova-waiting","agent_session_id":session.id}));}
        if !matches!(s.phase.as_str(),"approved"|"failed")||s.plan.is_empty(){return Err("当前没有可执行计划".into());}
        let claim=edit(&state.config_path,&session.id,|n|{
            if !matches!(n.phase.as_str(),"approved"|"failed")||n.plan.is_empty(){return Err("当前没有可执行计划".into());}
            n.phase="executing".into();n.claim_id=Some(claim_nonce());n.claim_started=true;n.last_error=None;
            n.approved_revision=Some(n.plan_revision.clone());Ok(())
        })?;
        emit(Some(app),&claim);
        let mut guard=ExecutionGuard::new(&state.config_path,&session.id,claim.claim_id.clone(),Some(app));
        let result=execute_claimed(Some(app),state,session,trace,claim).await;
        guard.finish(&result);return result;
    }
    if s.phase=="executing"{return Err("Hypernova 已在执行；请先取消".into());}
    align(Some(app),state,session,prompt,model,trace).await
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
    if !s.enabled||!matches!(s.phase.as_str(),"completed"|"failed"|"cancelled")||s.plan.is_empty() {
        return Err("尚无已返回的执行结果".into());
    }
    let model=s.lead_model.as_deref().ok_or("缺少已审核模型")?;
    let prompt=format!("根据本会话实际执行记录，为当前 Hypernova 任务生成总结。适合时使用 Iris Boost。目标：{}。明确区分已完成工作和阻塞。",s.goal);
    super::aureole_agent::run_hypernova_report(app,state,session,&prompt,model,
        s.lead_effort.as_deref().or(Some(super::aureole_agent::HYPERNOVA_MODEL_DEFAULT)),&s.plan_revision,trace).await
}

pub(crate) async fn validate_alignment_scope(state:&AppState,session:&AgentChatSession,claim:&str)->Result<(),String>{
    let s=read(&state.config_path,&session.id)?;
    if !s.enabled||s.phase!="aligning"||s.claim_id.as_deref()!=Some(claim) {
        return Err("Hypernova 对齐已取消".into());
    }
    Ok(())
}
pub(crate) async fn validate_managed_scope(state:&AppState,session:&AgentChatSession,claim:&str,_tool:Option<&str>)->Result<(),String>{
    let s=read(&state.config_path,&session.id)?;
    if !s.enabled||s.phase!="executing"||s.claim_id.as_deref()!=Some(claim)||!s.claim_started{
        return Err("Hypernova 执行已取消".into());
    }
    Ok(())
}
pub(crate) async fn validate_report_scope(state:&AppState,session:&AgentChatSession,_revision_id:&str)->Result<(),String>{
    let s=read(&state.config_path,&session.id)?;
    if !s.enabled||!matches!(s.phase.as_str(),"completed"|"failed"|"cancelled")||s.plan.is_empty(){
        return Err("Hypernova 报告任务状态已变化".into());
    }
    Ok(())
}


#[cfg(test)]
mod timer_tests {
    use super::*;
    #[test]
    fn timer_accumulates_active_intervals_and_freezes_after_completion() {
        let mut it=HypernovaState{enabled:true,phase:"aligning".into(),claim_id:Some("align".into()),..Default::default()};
        observe_timer(&mut it,1000);
        it.phase="awaiting_approval".into();it.claim_id=None;
        observe_timer(&mut it,4000);
        assert_eq!(it.timer.snapshot(9000)["active_elapsed_ms"],3000);
        it.phase="executing".into();it.claim_started=true;
        observe_timer(&mut it,10000);
        assert_eq!(it.timer.snapshot(15000)["active_elapsed_ms"],8000);
        it.phase="waiting".into();it.claim_started=false;
        observe_timer(&mut it,16000);
        // Persist/reload between wakeups; do not count the sleeping interval as execution.
        let mut it:HypernovaState=serde_json::from_value(serde_json::to_value(it).unwrap()).unwrap();
        it.phase="executing".into();it.claim_started=true;
        observe_timer(&mut it,30000);
        it.phase="completed".into();it.claim_started=false;
        observe_timer(&mut it,34000);
        let result=it.timer.snapshot(100000);
        assert_eq!(result["elapsed_ms"],33000);
        assert_eq!(result["active_elapsed_ms"],13000);
        assert_eq!(result["current_turn_elapsed_ms"],0);
        let mut timer=TaskTimer::default();timer.observe(1000,true,false);timer.interrupt(2000);
        assert_eq!(timer.snapshot(9000)["active_elapsed_ms"],1000);
        assert_eq!(timer.snapshot(9000)["active_time_lower_bound"],true);
    }
}
