//! Private, owned stdio transport between a desktop turn and aureole.
//! The loop/network, transcript and Lumen checkpoint live in the worker.
//! Desktop tools and questions use the existing host execution path.
use super::*;
use serde::{Deserialize,Serialize};
use std::io::{BufRead,Write};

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
    let result=rt.block_on(async {
        let exe=std::env::current_exe().map_err(|e|e.to_string())?;
        let model_process=aureole_core::model_worker::ModelProcess::spawn(&exe)?;
        plugins::gateway::with_aureole_model_process(model_process,
            run_inner_policy_with_remote(None,&state,&turn.session,&turn.prompt,turn.model.as_deref(),turn.thinking.as_deref(),turn.mode.as_deref(),&turn.collaboration_mode,&turn.goal,&trace_handle,Backend::terminal(state.clone(),hooks),turn.policy,true)).await
    });
    trace(&trace_handle);
    write_message(&Message::Done {result})
}

#[allow(clippy::too_many_arguments)]
static WORKERS: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<String, std::sync::Weak<tokio::sync::Mutex<()>>>>> =
    std::sync::LazyLock::new(Default::default);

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
    let _session_guard=session_lock.lock_owned().await;
    let process=model_process()?;
    trace_handle.set_transport("aureole-worker",None);
    trace_handle.stage("Aureole 进程","启动","active",0,format!("PID {}",process.pid().unwrap_or_default()),None);
    // Hosted context, plugins, checkpoints and transcript are managed here.
    // The independent executable receives request copies only, over its pipe.
    plugins::gateway::with_aureole_model_process(process,
        run_inner_policy(Some(app),state,&session,prompt,model,thinking,mode,collaboration_mode,goal,trace_handle,Backend::app(app.clone()),policy)).await
}

pub(super) fn model_process()->Result<aureole_core::model_worker::ModelProcess,String>{
    let filename=if cfg!(windows){"aureole.exe"}else{"aureole"};
    let sibling=std::env::current_exe().map_err(|e|e.to_string())?.with_file_name(filename);
    let executable=if sibling.is_file(){sibling}else{std::path::PathBuf::from(filename)};
    aureole_core::model_worker::ModelProcess::spawn(&executable)
}
