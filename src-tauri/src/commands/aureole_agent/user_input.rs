//! Interactive `request_user_input` tool for Aureole (Codex-style blocking
//! structured question prompt available across all thinking tiers and modes).
use crate::models::now_ms;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    sync::{LazyLock, Mutex},
};
use tauri::{AppHandle, Emitter};
use tokio::sync::oneshot;

const EVENT: &str = "aureole-user-input";

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UserInputOption {
    pub label: String,
    #[serde(default)]
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UserInputQuestion {
    pub id: String,
    #[serde(default)]
    pub header: String,
    pub question: String,
    #[serde(default = "default_true", rename = "isOther")]
    pub is_other: bool,
    #[serde(default, rename = "isSecret")]
    pub is_secret: bool,
    #[serde(default)]
    pub options: Option<Vec<UserInputOption>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PendingUserInput {
    pub call_id: String,
    pub session_id: String,
    pub questions: Vec<UserInputQuestion>,
    pub created_at_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct UserInputAnswer {
    pub answers: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct UserInputResponse {
    pub answers: HashMap<String, UserInputAnswer>,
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

pub(super) fn definition() -> Value {
    json!({
        "type": "function",
        "function": {
            "name": "request_user_input",
            "description": "向用户提出 1-3 个简短的结构化问题（每题建议提供 2-4 个互斥候选选项，首项为推荐项并注明推荐理由；系统会自动提供自由输入栏），阻塞等待用户作答后立即返回结构化答案继续本轮。",
            "parameters": {
                "type": "object",
                "properties": {
                    "questions": {
                        "type": "array",
                        "minItems": 1,
                        "maxItems": 3,
                        "description": "要向用户提出的问题列表（1-3 题）。",
                        "items": {
                            "type": "object",
                            "properties": {
                                "id": {
                                    "type": "string",
                                    "description": "稳定标识（如 scope、storage_mode），用于返回答案映射。"
                                },
                                "header": {
                                    "type": "string",
                                    "description": "简短标签（最多 12 字），用于显示在问题上方。"
                                },
                                "question": {
                                    "type": "string",
                                    "description": "清晰具体的一句话问题。"
                                },
                                "isOther": {
                                    "type": "boolean",
                                    "description": "是否允许用户输入自定义答案，默认 true。"
                                },
                                "isSecret": {
                                    "type": "boolean",
                                    "description": "不支持敏感输入；必须为 false，勿索要口令、密钥或其他秘密。", "enum": [false]
                                },
                                "options": {
                                    "type": "array",
                                    "maxItems": 4,
                                    "description": "2-4 个互斥候选选项；推荐项放第一位并在 label 末尾注明 (推荐)。",
                                    "items": {
                                        "type": "object",
                                        "properties": {
                                            "label": { "type": "string", "description": "简短选项标题。" },
                                            "description": { "type": "string", "description": "一句话说明选择该项的影响或权衡。" }
                                        },
                                        "required": ["label"],
                                        "additionalProperties": false
                                    }
                                }
                            },
                            "required": ["id", "question"],
                            "additionalProperties": false
                        }
                    }
                },
                "required": ["questions"],
                "additionalProperties": false
            }
        }
    })
}

pub(super) fn parse_questions(args: &Value) -> Result<Vec<UserInputQuestion>, String> {
    if args.as_object().map_or(true, |o| o.len()!=1 || !o.contains_key("questions")) {
        return Err("request_user_input 参数只能包含 questions".into());
    }
    let raw = args
        .get("questions")
        .and_then(Value::as_array)
        .filter(|arr| !arr.is_empty())
        .ok_or("request_user_input 需要至少 1 个问题（questions 数组）")?;
    if raw.len() > 3 {
        return Err("request_user_input 单次最多支持 3 个问题".into());
    }
    let mut questions = Vec::with_capacity(raw.len());
    let mut ids = HashSet::new();
    for (idx, item) in raw.iter().enumerate() {
        let mut q: UserInputQuestion = serde_json::from_value(item.clone())
            .map_err(|e| format!("问题 #{} 参数格式无效: {e}", idx + 1))?;
        q.id = q.id.trim().to_owned();
        if q.id.is_empty() || q.id.len() > 64 || !q.id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
            || matches!(q.id.as_str(), "__proto__" | "constructor" | "prototype") || !ids.insert(q.id.clone()) {
            return Err(format!("问题 #{} 需要唯一、非空且安全的 id", idx+1));
        }
        if q.is_secret {
            return Err("request_user_input 不支持敏感内容。不要索要口令、API 密钥或其他秘密；请使用独立安全配置。".into());
        }
        q.header = q.header.trim().to_owned();
        q.question = q.question.trim().to_owned();
        if q.question.is_empty() || q.question.chars().count() > 2000 || q.header.chars().count() > 64 {
            return Err(format!("问题 #{} 内容无效", idx + 1));
        }
        if let Some(opts) = &mut q.options {
            if !(2..=4).contains(&opts.len()) {
                return Err(format!("问题 #{} 需要 2-4 项互斥选项（开放式问题可省略 options）",idx+1));
            }
            let mut labels=HashSet::new();
            for o in opts.iter_mut() {
                o.label = o.label.trim().to_owned();
                o.description = o.description.trim().to_owned();
                if o.label.is_empty() || o.label.chars().count()>300 || o.description.chars().count()>1000 || !labels.insert(o.label.clone()) {
                    return Err(format!("问题 #{} 的选项必须唯一且非空",idx+1));
                }
            }
        } else if !q.is_other {
            return Err(format!("问题 #{} 必须提供选项或允许自由输入",idx+1));
        }
        questions.push(q);
    }
    Ok(questions)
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

pub(super) fn validate_answers(questions: &[UserInputQuestion], answers: HashMap<String, Vec<String>>) -> Result<UserInputResponse,String> {
    if answers.len() != questions.len() {
        return Err("请回答每道问题，不得包含未知问题".into());
    }
    let mut mapped=HashMap::new();
    for q in questions {
        let vals=answers.get(&q.id).ok_or("缺少必答问题的回答")?;
        if vals.len()!=1 {return Err("每道问题只允许一个回答".into());}
        let answer=vals[0].trim();
        if answer.is_empty() || answer.chars().count()>4000 {return Err("回答为空或过长".into());}
        if q.is_secret {return Err("不支持敏感输入".into());}
        if !q.is_other && !q.options.as_ref().is_some_and(|opts|opts.iter().any(|o|o.label==answer)){
            return Err("回答必须选择提供的选项".into());
        }
        mapped.insert(q.id.clone(),UserInputAnswer{answers:vec![answer.to_owned()]});
    }
    Ok(UserInputResponse {answers:mapped})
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn steering_cancels_only_its_pending_question_and_rejects_new_stale_question(){
        let sid="test-steering-cancel-own";let other="test-steering-cancel-other";
        let turn=LiveTurn::begin(sid).unwrap();
        let _other_turn=LiveTurn::begin(other).unwrap();
        let make_prompt=|key:&str,session:&str|PendingUserInput{call_id:key.into(),session_id:session.into(),questions:vec![],created_at_ms:0};
        let (tx,mut rx)=oneshot::channel();
        let (other_tx,mut other_rx)=oneshot::channel();
        register_pending(make_prompt("test-own",sid),tx).unwrap();
        register_pending(make_prompt("test-other",other),other_tx).unwrap();
        push_live_note(sid,"new requirement".into()).unwrap();
        assert!(rx.try_recv().unwrap().unwrap_err().contains("旧提问已取消"));
        assert!(matches!(other_rx.try_recv(),Err(tokio::sync::oneshot::error::TryRecvError::Empty)));
        let (stale_tx,_)=oneshot::channel();
        assert!(register_pending(make_prompt("test-stale",sid),stale_tx).is_err());
        assert!(!turn.finish_if_empty());
        assert_eq!(drain_live_notes(sid),vec!["new requirement"]);
        assert!(turn.finish_if_empty());
        PENDING.lock().unwrap().remove("test-other");
    }

    #[test]
    fn only_unique_complete_nonsecret_answers() {
        let q=json!({"questions":[{"id":"mode","question":"Mode?","isOther":false,
            "options":[{"label":"A"},{"label":"B"}]},{"id":"why","question":"Why?"}]});
        let questions=parse_questions(&q).unwrap();
        assert!(validate_answers(&questions,HashMap::from([("mode".into(),vec!["A".into()])])).is_err());
        assert!(validate_answers(&questions,HashMap::from([("mode".into(),vec!["C".into()]),("why".into(),vec!["reason".into()])])).is_err());
        assert!(validate_answers(&questions,HashMap::from([("mode".into(),vec!["A".into()]),("wrong".into(),vec!["reason".into()])])).is_err());
        let valid=validate_answers(&questions,HashMap::from([("mode".into(),vec!["A".into()]),("why".into(),vec!["reason".into()])])).unwrap();
        let text=serde_json::to_string(&valid).unwrap();
        assert!(format_answers_preview(Some(&q),&text).contains("reason"));
        assert!(parse_questions(&json!({"questions":[{"id":"dup","question":"Q?"},{"id":"dup","question":"Another?"}]})).is_err());
        let secret=json!({"questions":[{"id":"secret","question":"Token?","isSecret":true}]});
        assert!(parse_questions(&secret).is_err());
        assert_eq!(format_questions_preview(&secret),"{}");
        assert_eq!(format_answers_preview(Some(&secret),r#"{"answers":{"secret":{"answers":["sentinel-secret"]}}}"#),"用户已作答");
    }
}
