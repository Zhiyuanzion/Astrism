//! Interactive `request_user_input` tool for Aureole (Codex-style blocking
//! structured question prompt available across all thinking tiers and modes).
use crate::models::now_ms;
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex},
};
use tauri::{AppHandle, Emitter};
use tokio::sync::oneshot;

const EVENT: &str = "aureole-user-input";

pub use aureole_core::questions::{UserInputQuestion,UserInputOption,UserInputResponse,UserInputAnswer,definition,parse_questions,validate_answers};
#[derive(Debug, Clone, Serialize)]
pub struct PendingUserInput {
    pub call_id: String,
    pub session_id: String,
    pub questions: Vec<UserInputQuestion>,
    pub created_at_ms: u64,
}

struct PendingEntry {
    prompt: PendingUserInput,
    tx: oneshot::Sender<Result<UserInputResponse, String>>,
}

static PENDING: LazyLock<Mutex<HashMap<String, PendingEntry>>> = LazyLock::new(Mutex::default);

fn snapshot_unlocked(map: &HashMap<String, PendingEntry>) -> Vec<PendingUserInput> {
    let mut items: Vec<_> = map.values().map(|e| e.prompt.clone()).collect();
    items.sort_by_key(|p| p.created_at_ms);
    items
}

fn emit_pending(app: &AppHandle) {
    let items = PENDING
        .lock()
        .map(|g| snapshot_unlocked(&g))
        .unwrap_or_default();
    let _ = app.emit(EVENT, items);
}

struct PendingGuard {
    call_id: String,
    app: AppHandle,
}

impl Drop for PendingGuard {
    fn drop(&mut self) {
        if let Ok(mut pending)=PENDING.lock(){
            pending.remove(&self.call_id);
        }
        // Steering can remove this entry before the waiting future wakes.
        // Refresh the snapshot even if another path already removed it.
        emit_pending(&self.app);
    }
}

fn register_pending(prompt:PendingUserInput,tx:oneshot::Sender<Result<UserInputResponse,String>>) -> Result<(),String> {
    // Both registration and steering acquire LIVE_NOTES then PENDING.
    // An accepted steering message cannot race with a newly registered
    // obsolete question and leave the tool loop waiting indefinitely.
    let live=LIVE_NOTES.lock().map_err(|_|"插话队列不可用")?;
    if live.get(&prompt.session_id).is_some_and(|q|!q.notes.is_empty()){
        return Err("用户已补充条件；旧提问已取消，请先处理新条件".into());
    }
    let mut pending=PENDING.lock().map_err(|_|"用户提问队列不可用")?;
    if pending.contains_key(&prompt.call_id){return Err("提问标识已存在".into());}
    pending.insert(prompt.call_id.clone(),PendingEntry{prompt,tx});
    Ok(())
}

pub(super) async fn ask(
    app: &AppHandle,
    session_id: &str,
    call_id: &str,
    args: &Value,
) -> Result<String, String> {
    let questions = parse_questions(args)?;
    let (tx, rx) = oneshot::channel();
    let prompt = PendingUserInput {
        call_id: call_id.to_owned(),
        session_id: session_id.to_owned(),
        questions,
        created_at_ms: now_ms(),
    };
    register_pending(prompt,tx)?;
    let _cleanup = PendingGuard {
        call_id: call_id.to_owned(),
        app: app.clone(),
    };
    emit_pending(app);
    let response = rx
        .await
        .map_err(|_| "提问已中断或会话已取消".to_owned())??;
    serde_json::to_string(&response).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn aureole_user_input_pending() -> Vec<PendingUserInput> {
    PENDING
        .lock()
        .map(|g| snapshot_unlocked(&g))
        .unwrap_or_default()
}

#[tauri::command]
pub fn aureole_user_input_resolve(
    app: AppHandle,
    call_id: String,
    answers: Option<HashMap<String, Vec<String>>>,
    cancelled: Option<bool>,
) -> Result<bool, String> {
    let (entry,result)={
        let mut pending=PENDING.lock().map_err(|_| "用户提问队列不可用")?;
        let Some(existing)=pending.get(&call_id) else {return Ok(false);};
        // Reject malformed/partial submissions without destroying the pending
        // question so a user can correct the answer and retry.
        let result=if cancelled.unwrap_or(false) {Err("用户取消了本次提问".into())}
            else {Ok(validate_answers(&existing.prompt.questions,answers.unwrap_or_default())?)};
        (pending.remove(&call_id).ok_or("提问已失效")?,result)
    };
    emit_pending(&app);
    Ok(entry.tx.send(result).is_ok())
}

#[derive(Default)]
struct LiveQueue {
    owned: bool,
    active: bool,
    notes: Vec<String>,
}
static LIVE_NOTES: LazyLock<Mutex<HashMap<String, LiveQueue>>> = LazyLock::new(Mutex::default);

// A successful final model response closes an empty queue atomically. Thus a
// late submission either belongs to this turn (and forces another model call)
// or returns a clear error, never a misleading successful receipt.
pub(super) struct LiveTurn { sid:String }
impl LiveTurn {
    pub(super) fn begin(sid:&str)->Result<Self,String>{
        let mut map=LIVE_NOTES.lock().map_err(|_|"插话队列不可用")?;
        let q=map.entry(sid.to_owned()).or_default();
        if q.owned{return Err("Aureole 会话已经有活动轮次".into());}
        q.owned=true;
        q.active=true;
        Ok(Self{sid:sid.to_owned()})
    }
    pub(super) fn finish_if_empty(&self)->bool{
        let Ok(mut map)=LIVE_NOTES.lock() else {return true;};
        if map.get(&self.sid).is_some_and(|q|!q.notes.is_empty()){return false;}
        if let Some(q)=map.get_mut(&self.sid){q.active=false;}
        true
    }
}
impl Drop for LiveTurn{
    fn drop(&mut self){
        if let Ok(mut map)=LIVE_NOTES.lock(){
            if let Some(q)=map.get_mut(&self.sid){q.active=false;q.owned=false;}
            if map.get(&self.sid).is_some_and(|q|q.notes.is_empty()){map.remove(&self.sid);}
        }
    }
}

pub(crate) fn push_live_note(session_id: &str, note: String) -> Result<(),String> {
    let trimmed=note.trim();
    if trimmed.is_empty(){return Err("补充说明不能为空".into());}
    let obsolete={
        // Serialize registration and steering in a single lock order.
        // Resolve/cancel and guard cleanup only lock PENDING.
        let mut map=LIVE_NOTES.lock().map_err(|_|"插话队列不可用")?;
        let q=map.get_mut(session_id).filter(|q|q.active)
            .ok_or("当前轮次已经结束，请直接发送新消息")?;
        let mut pending=PENDING.lock().map_err(|_|"用户提问队列不可用")?;
        q.notes.push(trimmed.to_owned());
        let ids:Vec<_>=pending.iter().filter(|(_,v)|v.prompt.session_id==session_id)
            .map(|(k,_)|k.clone()).collect();
        ids.iter().filter_map(|id|pending.remove(id)).collect::<Vec<_>>()
    };
    // No mutex is held while waking the model loop. The PendingGuard
    // updates the UI snapshot when the obsolete question is unwound.
    for entry in obsolete {
        let _=entry.tx.send(Err("用户已补充条件；旧提问已取消，请先处理新条件".into()));
    }
    Ok(())
}

pub(crate) fn has_live_notes(session_id: &str) -> bool {
    LIVE_NOTES.lock().map(|g|g.get(session_id).is_some_and(|q|!q.notes.is_empty())).unwrap_or(false)
}

pub(crate) fn drain_live_notes(session_id: &str) -> Vec<String> {
    LIVE_NOTES.lock().ok().and_then(|mut g|
        g.get_mut(session_id).map(|q|std::mem::take(&mut q.notes))).unwrap_or_default()
}

pub(super) fn format_questions_preview(args: &Value) -> String {
    // Do not persist unvalidated/secret question payloads; tag new approved
    // non-secret transcripts so old untagged results cannot leak secrets.
    let Ok(qs)=parse_questions(args) else {return "{}".into();};
    let summary: Vec<Value> = qs.iter().map(|q| json!({
        "id":q.id,"header":q.header,"question":q.question,
        "options":q.options.as_ref().map(|opts|opts.iter().map(|o|o.label.as_str()).collect::<Vec<_>>()).unwrap_or_default(),
    })).collect();
    json!({"questions":summary,"safe_for_history":true}).to_string()
}

pub(super) fn format_answers_preview(args: Option<&Value>, raw_result: &str) -> String {
    let Some(qs)=args.and_then(|a|parse_questions(a).ok()) else {return "用户已作答".into();};
    let Ok(parsed)=serde_json::from_str::<Value>(raw_result) else {return "用户已作答".into();};
    let Some(ans)=parsed.get("answers").and_then(Value::as_object) else {return "用户已作答".into();};
    let lines:Vec<_>=qs.iter().enumerate().filter_map(|(i,q)| {
        let answer=ans.get(&q.id)?.get("answers")?.as_array()?.first()?.as_str()?;
        Some(format!("Q{}: {}\nA: {}",i+1,q.question,answer))
    }).collect();
    lines.join("\n")
}
