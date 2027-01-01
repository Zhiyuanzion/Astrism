//! Private, owned stdio transport between a desktop turn and aureole.
//! The loop/network, transcript and Lumen checkpoint live in the worker.
//! Desktop tools and questions use the existing host execution path.
use super::*;
use serde::{Deserialize,Serialize};
use std::io::{BufRead,Write};
use tokio::io::{AsyncBufReadExt,AsyncWriteExt,BufReader};

#[derive(Serialize,Deserialize)]
struct Turn {
    #[serde(default)]
    previous: Option<context::prefix::Prefix>,
    #[serde(default)]
    capture_request: bool,
    config: PathBuf,
    session: AgentChatSession,
    prompt: String,
    model: Option<String>,
    thinking: Option<String>,
    mode: Option<String>,
    collaboration_mode: String,
    goal: String,
    policy: RunPolicy,
}
#[derive(Serialize,Deserialize)]
#[serde(tag="kind",rename_all="snake_case")]
enum Message {
    Event { event:String, payload:Value },
    Trace { trace:super::super::agent_engine::TurnTrace },
    RequestSnapshot { context:Value },
    Prefix { prefix: context::prefix::Prefix },
    Call { method:String, args:Value },
    Done { result:Result<Value,String> },
}

fn write_message(message:&Message) -> Result<(),String> {
    let mut out=std::io::stdout().lock();
    serde_json::to_writer(&mut out,message).map_err(|e| e.to_string())?;
    out.write_all(b"\n").and_then(|_|out.flush()).map_err(|e|e.to_string())
}
static INPUT: std::sync::OnceLock<std::sync::Mutex<std::sync::mpsc::Receiver<String>>> = std::sync::OnceLock::new();

fn read_line<T:serde::de::DeserializeOwned>() -> Result<T,String> {
    // The reader also watches for a vanished desktop while HTTP is in flight.
    let receiver=INPUT.get_or_init(|| {
        let (send,recv)=std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for line in std::io::stdin().lock().lines() {
                match line {
                    Ok(line)=>if send.send(line).is_err(){return;},
                    Err(_)=>break,
                }
            }
            // No desktop remains to receive tools/questions/results.
            std::process::exit(0);
        });
        std::sync::Mutex::new(recv)
    });
    let line=receiver.lock().unwrap_or_else(|e|e.into_inner()).recv()
        .map_err(|_|"Astrism desktop worker connection closed")?;
    serde_json::from_str(&line).map_err(|_|"Invalid Aureole worker protocol response".into())
}
pub(super) fn event(event:&str,payload:Value) {
    let _=write_message(&Message::Event {event:event.into(),payload});
}
pub(super) fn trace(trace:&TraceHandle) {
    if let Some(trace)=trace.worker_snapshot(){ let _=write_message(&Message::Trace {trace}); }
}
static CAPTURE:std::sync::atomic::AtomicBool=std::sync::atomic::AtomicBool::new(false);
pub(super) fn capture_requested()->bool{CAPTURE.load(std::sync::atomic::Ordering::Relaxed)}
pub(super) fn request_snapshot(context:Value) {
    let _ = write_message(&Message::RequestSnapshot { context });
}
pub(super) fn return_prefix(prefix: context::prefix::Prefix) {
    let _ = write_message(&Message::Prefix { prefix });
}
fn call(method:&str,args:Value) -> Result<Value,String> {
    write_message(&Message::Call {method:method.into(),args})?;
    read_line::<Result<Value,String>>()?
}
pub(super) async fn sync_state(state:&AppState)->Result<Vec<String>,String>{
    let mut v=call("sync",Value::Null)?;
    let cfg=serde_json::from_value(v["config"].take()).map_err(|_|"Invalid desktop configuration")?;
    *state.config.write().await=cfg;
    serde_json::from_value(v["notes"].take()).map_err(|_|"Invalid desktop steering notes".into())
}
pub(super) async fn refresh_config(state:&AppState)->Result<(),String>{
    let cfg=serde_json::from_value(call("config",Value::Null)?).map_err(|_|"Invalid desktop configuration")?;
    *state.config.write().await=cfg;
    Ok(())
}
pub(super) fn finish_if_empty()->Result<bool,String>{ Ok(call("finish",Value::Null)?==true) }
pub(super) fn has_live_notes()->Result<bool,String>{ Ok(call("notes_pending",Value::Null)?==true) }
pub(super) fn tool(name:&str,id:&str,args:Value)->Result<String,String>{
    let v=call("tool",json!({"name":name,"id":id,"args":args}))?;
    v.as_str().map(str::to_owned).ok_or("Invalid desktop tool response".into())
}

pub(crate) fn run()->Result<(),String>{
    let turn:Turn=read_line()?;
    CAPTURE.store(turn.capture_request,std::sync::atomic::Ordering::Relaxed);
    if !is_native(&turn.session.agent) {return Err("Expected native Aureole session".into());}
    if let Some(prefix) = turn.previous { context::prefix::remember(&turn.session.id, prefix); }
    let state=match tui::state(turn.config.clone()){Ok(s)=>s,Err(e)=>return write_message(&Message::Done{result:Err(e)})};
    let hooks=std::sync::Arc::new(crate::agent_hooks::Hooks::new(turn.config.parent().ok_or("Missing configuration directory")?.join("agent-hooks.json")));
    let rt=tokio::runtime::Builder::new_multi_thread().enable_all().build().map_err(|e|e.to_string())?;
    let trace_handle=TraceHandle::start("chat","native","native",&turn.session.cwd,&turn.session.id,turn.model.as_deref(),turn.thinking.as_deref(),&turn.prompt);
    let result=rt.block_on(run_inner_policy_with_remote(None,&state,&turn.session,&turn.prompt,turn.model.as_deref(),turn.thinking.as_deref(),turn.mode.as_deref(),&turn.collaboration_mode,&turn.goal,&trace_handle,Backend::terminal(state.clone(),hooks),turn.policy,true));
    trace(&trace_handle);
    write_message(&Message::Done {result})
}

#[allow(clippy::too_many_arguments)]
static WORKERS: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<String, std::sync::Weak<tokio::sync::Mutex<()>>>>> =
    std::sync::LazyLock::new(Default::default);

struct OwnedWorker {
    child: Option<tokio::process::Child>,
    session: Option<tokio::sync::OwnedMutexGuard<()>>,
    checkpoint: Option<(std::sync::Arc<astrism_plugin_host::Registration>,String,super::super::project_arch::features::Scope,String)>,
}
impl Drop for OwnedWorker {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.start_kill();
            let session = self.session.take();
            let checkpoint=self.checkpoint.take();
            if let Ok(handle) = tokio::runtime::Handle::try_current() {
                handle.spawn(async move {
                    let _ = child.wait().await;
                    if let Some((config,sid,scope,turn_id))=checkpoint {
                        let _=tokio::task::spawn_blocking(move ||plugins::lumen::aureole::interrupt_worker(&config,&sid,&scope,&turn_id)).await;
                    }
                    drop(session);
                });
            }
        }
    }
}

pub(super) async fn run_desktop(app:&AppHandle,state:&AppState,session:&AgentChatSession,prompt:&str,model:Option<&str>,thinking:Option<&str>,mode:Option<&str>,collaboration_mode:&str,goal:&str,trace_handle:&TraceHandle)->Result<Value,String>{
    run_desktop_policy(app,state,session,prompt,model,thinking,mode,collaboration_mode,goal,trace_handle,RunPolicy::Normal).await
}
pub(super) async fn run_desktop_policy(app:&AppHandle,state:&AppState,session:&AgentChatSession,prompt:&str,model:Option<&str>,thinking:Option<&str>,mode:Option<&str>,collaboration_mode:&str,goal:&str,trace_handle:&TraceHandle,policy:RunPolicy)->Result<Value,String>{
    let root=base_tools::validate_safe_path(&session.cwd,false,true)?;
    let session=AgentChatSession {cwd:root.to_string_lossy().into_owned(),..session.clone()};
    let session_lock = {
        let mut workers = WORKERS.lock().unwrap_or_else(|e|e.into_inner());
        workers.retain(|_, v| v.strong_count() > 0);
        if let Some(lock) = workers.get(&session.id).and_then(std::sync::Weak::upgrade) {lock}
        else {
            let lock = std::sync::Arc::new(tokio::sync::Mutex::new(()));
            workers.insert(session.id.clone(), std::sync::Arc::downgrade(&lock));
            lock
        }
    };
    let session_guard = session_lock.lock_owned().await;
    let capture=plugins::request_snapshot::begin(state,&session.agent,&session.id).await;
    let live=user_input::LiveTurn::begin(&session.id)?;
    let cfg=state.config.read().await.plugins.clone();
    let plugin_cfg=cfg.agent_config("native");
    let effective_mode=if collaboration_mode=="plan" {"readonly"}else{permission_mode(plugins::agents::resolve_permission_mode(mode,&plugin_cfg))};
    let readonly=effective_mode=="readonly";
    let lumen_scope=if state.package_registry.get("lumen").is_none(){None}else{
        let root=root.clone();
        Some(tokio::task::spawn_blocking(move || super::super::project_arch::features::scope(&root)).await.map_err(|e|e.to_string())?)
    };
    let exe=std::env::current_exe().map_err(|e|e.to_string())?.with_file_name(if cfg!(windows){"aureole.exe"}else{"aureole"});
    let mut cmd=tokio::process::Command::new(&exe);
    cmd.arg("--worker").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true);
    #[cfg(windows)] {cmd.creation_flags(0x0800_0000);}
    let child=cmd.spawn().map_err(|e|format!("无法启动 Aureole 执行进程 ({}): {e}",exe.display()))?;
    let mut worker=OwnedWorker { child:Some(child), session:Some(session_guard), checkpoint:None };
    let child=worker.child.as_mut().unwrap();
    let mut input=child.stdin.take().ok_or("Aureole worker stdin unavailable")?;
    let mut output=BufReader::new(child.stdout.take().ok_or("Aureole worker stdout unavailable")?).lines();
    let turn=Turn {capture_request:capture.is_some(),previous:context::prefix::take(&session.id),config:state.config_path.clone(),session:session.clone(),prompt:prompt.into(),model:model.map(str::to_owned),thinking:thinking.map(str::to_owned),mode:mode.map(str::to_owned),collaboration_mode:collaboration_mode.into(),goal:goal.into(),policy:policy.clone()};
    send(&mut input,&turn).await?;
    drop(turn);
    trace_handle.set_transport("aureole-worker",None);
    trace_handle.stage("Aureole 进程","启动","active",0,format!("PID {}",child.id().unwrap_or_default()),None);
    let stage_prefix=trace_handle.worker_snapshot().map_or(0,|t|t.stages.len());
    let backend=Backend::app(app.clone()).native(NativeScope::new(Some(&session.cwd),&session.id));
    let mut request_snapshot = None;
    let mut next_prefix = None;
    while let Some(line)=output.next_line().await.map_err(|e|e.to_string())? {
        let message:Message=serde_json::from_str(&line).map_err(|_|"Aureole worker returned an invalid protocol message")?;
        match message {
            Message::Event{event,payload} if event=="herdr-log"=>{let _=app.emit(&event,payload);}
            Message::Event{event,payload} if event=="checkpoint"=>{
                if let (Some(scope),Some(turn_id))=(&lumen_scope,payload["turn_id"].as_str()){
                    worker.checkpoint=state.package_registry.get("lumen").map(|reg|(reg,session.id.clone(),scope.clone(),turn_id.into()));
                }
            }
            Message::Event{event,payload} if event=="compacted"=>{
                plugins::lumen::on_lifecycle_hook(app,plugins::lumen::AUREOLE_COMPACTED,&session.id,"native",&session.cwd,"",payload["outcome"].as_str().unwrap_or("failed"));
            }
            Message::Event{..}=>return Err("Unknown Aureole worker event".into()),
            Message::Trace{trace}=>trace_handle.merge_worker_snapshot(trace,stage_prefix),
            Message::RequestSnapshot{context}=>request_snapshot=Some(context),
            Message::Prefix{prefix}=>next_prefix=Some(prefix),
            Message::Call{method,args}=>{
                let reply=match method.as_str(){
                    "sync"=>Ok(json!({"config":&*state.config.read().await,"notes":user_input::drain_live_notes(&session.id)})),
                    "config"=>Ok(json!(&*state.config.read().await)),
                    "finish"=>Ok(json!(live.finish_if_empty())),
                    "notes_pending"=>Ok(json!(user_input::has_live_notes(&session.id))),
                    "tool"=>{
                        let name=args["name"].as_str().ok_or("Missing Aureole tool name")?;
                        let id=args["id"].as_str().ok_or("Missing Aureole tool ID")?;
                        if user_input::has_live_notes(&session.id) {
                            Err("用户已补充条件，未执行旧工具调用；先处理新条件".into())
                        }else if name=="request_user_input"{
                            user_input::ask(app,&session.id,id,&args["args"]).await.map(Value::String)
                        }else {
                            let active_lumen=!state.config.read().await.plugins.is_plugin_disabled("lumen");
                            execute(Some(app),state,&session,&backend,name,args["args"].clone(),readonly,effective_mode,&policy,lumen_scope.as_ref().filter(|_|active_lumen)).await.map(Value::String)
                        }
                    }
                    _=>Err("Unknown Aureole worker method".into())
                };
                send(&mut input,&reply).await?;
            }
            Message::Done{result}=>{
                drop(input);
                let status=child.wait().await.map_err(|e|e.to_string())?;
                worker.child.take();
                if !status.success(){return Err(format!("Aureole worker exited: {status}"));}
                if result.is_ok() {
                    if let Some(prefix) = next_prefix { context::prefix::remember(&session.id, prefix); }
                }
                if result.is_ok() {
                    if let (Some(ticket),Some(context))=(capture,request_snapshot){ticket.complete(context).await;}
                }
                return result;
            }
        }
    }
    let status=child.wait().await.map_err(|e|e.to_string())?;
    Err(format!("Aureole worker disconnected before completing turn: {status}"))
}
async fn send(out:&mut tokio::process::ChildStdin,value:&impl Serialize)->Result<(),String>{
    let mut bytes=serde_json::to_vec(value).map_err(|_|"Cannot encode Aureole worker request")?;
    bytes.push(b'\n');
    out.write_all(&bytes).await.map_err(|e|format!("Aureole worker IPC: {e}"))
}
