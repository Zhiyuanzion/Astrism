//! Interactive `request_user_input` tool for Aster (Codex-style blocking
//! structured question prompt available across all thinking tiers and modes).
use crate::models::now_ms;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex},
};
use tauri::{AppHandle, Emitter};
use tokio::sync::oneshot;

const EVENT: &str = "aster-user-input";

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserInputOption {
    pub label: String,
    #[serde(default)]
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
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
        let removed = PENDING
            .lock()
            .ok()
            .and_then(|mut g| g.remove(&self.call_id))
            .is_some();
        if removed {
            emit_pending(&self.app);
        }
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
                                    "description": "输入是否为敏感内容（掩码显示），默认 false。"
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

fn parse_questions(args: &Value) -> Result<Vec<UserInputQuestion>, String> {
    let raw = args
        .get("questions")
        .and_then(Value::as_array)
        .filter(|arr| !arr.is_empty())
        .ok_or("request_user_input 需要至少 1 个问题（questions 数组）")?;
    if raw.len() > 3 {
        return Err("request_user_input 单次最多支持 3 个问题".into());
    }
    let mut questions = Vec::with_capacity(raw.len());
    for (idx, item) in raw.iter().enumerate() {
        let mut q: UserInputQuestion = serde_json::from_value(item.clone())
            .map_err(|e| format!("问题 #{} 参数格式无效: {e}", idx + 1))?;
        q.id = q.id.trim().to_owned();
        if q.id.is_empty() {
            q.id = format!("q{}", idx + 1);
        }
        q.header = q.header.trim().to_owned();
        q.question = q.question.trim().to_owned();
        if q.question.is_empty() {
            return Err(format!("问题 #{} 内容不能为空", idx + 1));
        }
        if let Some(opts) = &mut q.options {
            opts.retain(|o| !o.label.trim().is_empty());
            for o in opts.iter_mut() {
                o.label = o.label.trim().to_owned();
                o.description = o.description.trim().to_owned();
            }
            if opts.len() > 4 {
                opts.truncate(4);
            }
            if opts.is_empty() {
                q.options = None;
            }
        }
        questions.push(q);
    }
    Ok(questions)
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
    {
        let mut guard = PENDING.lock().map_err(|_| "用户提问队列不可用")?;
        guard.insert(call_id.to_owned(), PendingEntry { prompt, tx });
    }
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
pub fn aster_user_input_pending() -> Vec<PendingUserInput> {
    PENDING
        .lock()
        .map(|g| snapshot_unlocked(&g))
        .unwrap_or_default()
}

#[tauri::command]
pub fn aster_user_input_resolve(
    app: AppHandle,
    call_id: String,
    answers: Option<HashMap<String, Vec<String>>>,
    cancelled: Option<bool>,
) -> Result<bool, String> {
    let entry = PENDING
        .lock()
        .map_err(|_| "用户提问队列不可用")?
        .remove(&call_id);
    emit_pending(&app);
    let Some(entry) = entry else {
        return Ok(false);
    };
    let result = if cancelled.unwrap_or(false) {
        Err("用户取消了本次提问".into())
    } else {
        let mut mapped = HashMap::new();
        for (k, vals) in answers.unwrap_or_default() {
            let cleaned: Vec<String> = vals
                .into_iter()
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
                .collect();
            mapped.insert(k, UserInputAnswer { answers: cleaned });
        }
        Ok(UserInputResponse { answers: mapped })
    };
    let _ = entry.tx.send(result);
    Ok(true)
}

static LIVE_NOTES: LazyLock<Mutex<HashMap<String, Vec<String>>>> = LazyLock::new(Mutex::default);

pub(crate) fn push_live_note(session_id: &str, note: String) {
    let trimmed = note.trim();
    if trimmed.is_empty() {
        return;
    }
    if let Ok(mut guard) = LIVE_NOTES.lock() {
        guard
            .entry(session_id.to_owned())
            .or_default()
            .push(trimmed.to_owned());
    }
}

pub(crate) fn clear_live_notes(session_id: &str) {
    if let Ok(mut guard) = LIVE_NOTES.lock() {
        guard.remove(session_id);
    }
}

pub(crate) fn drain_live_notes(session_id: &str) -> Vec<String> {
    LIVE_NOTES
        .lock()
        .ok()
        .and_then(|mut g| g.remove(session_id))
        .unwrap_or_default()
}

pub(super) fn format_questions_preview(args: &Value) -> String {
    let Some(qs) = args.get("questions").and_then(Value::as_array) else {
        return "{}".into();
    };
    let summary: Vec<Value> = qs
        .iter()
        .enumerate()
        .map(|(i, q)| {
            let id = q["id"].as_str().unwrap_or("");
            let header = q["header"].as_str().unwrap_or("");
            let question = q["question"].as_str().unwrap_or("");
            let options: Vec<&str> = q["options"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(|o| o["label"].as_str())
                        .collect()
                })
                .unwrap_or_default();
            json!({
                "id": if id.is_empty() { format!("q{}", i + 1) } else { id.to_owned() },
                "header": header,
                "question": question,
                "options": options
            })
        })
        .collect();
    serde_json::to_string(&json!({ "questions": summary })).unwrap_or_else(|_| "{}".into())
}

pub(super) fn format_answers_preview(args: Option<&Value>, raw_result: &str) -> String {
    let Ok(parsed) = serde_json::from_str::<Value>(raw_result) else {
        return "用户已作答".into();
    };
    let Some(ans_map) = parsed.get("answers").and_then(Value::as_object) else {
        return "用户已作答".into();
    };
    let mut lines = Vec::new();
    if let Some(qs) = args.and_then(|a| a.get("questions")).and_then(Value::as_array) {
        for (i, q) in qs.iter().enumerate() {
            let id = q["id"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| format!("q{}", i + 1));
            let title = q["question"].as_str().unwrap_or(&id).trim();
            let val = ans_map
                .get(&id)
                .and_then(|v| v.get("answers"))
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(" / ")
                })
                .unwrap_or_default();
            if !val.is_empty() {
                lines.push(format!("Q{}: {}\nA: {}", i + 1, title, val));
            }
        }
    }
    if lines.is_empty() {
        for (k, v) in ans_map {
            let val = v
                .get("answers")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(" / ")
                })
                .unwrap_or_default();
            if !val.is_empty() {
                lines.push(format!("{k}: {val}"));
            }
        }
    }
    if lines.is_empty() {
        "用户已作答".into()
    } else {
        lines.join("\n")
    }
}
