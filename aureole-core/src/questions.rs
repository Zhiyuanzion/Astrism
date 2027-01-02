use serde::{Deserialize,Serialize};
use serde_json::{json,Value};
use std::collections::{HashMap,HashSet};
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
pub struct UserInputAnswer {
    pub answers: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct UserInputResponse {
    pub answers: HashMap<String, UserInputAnswer>,
}

pub fn definition() -> Value {
    json!({
        "type": "function",
        "function": {
            "name": "request_user_input",
            "description": "向用户提出结构化问题，可提供选项或自由输入，用户提交后返回答案。",
            "parameters": {
                "type": "object",
                "properties": {
                    "questions": {
                        "type": "array",
                        "minItems": 1,
                        "description": "要向用户提出的问题列表。",
                        "items": {
                            "type": "object",
                            "properties": {
                                "id": {
                                    "type": "string",
                                    "description": "稳定标识（如 scope、storage_mode），用于返回答案映射。"
                                },
                                "header": {
                                    "type": "string",
                                    "description": "简短标签，用于显示在问题上方。"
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
                                    "description": "可选的候选答案。",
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

pub fn parse_questions(args: &Value) -> Result<Vec<UserInputQuestion>, String> {
    if args.as_object().map_or(true, |o| o.len()!=1 || !o.contains_key("questions")) {
        return Err("request_user_input 参数只能包含 questions".into());
    }
    let raw = args
        .get("questions")
        .and_then(Value::as_array)
        .filter(|arr| !arr.is_empty())
        .ok_or("request_user_input 需要至少 1 个问题（questions 数组）")?;
    let mut questions = Vec::with_capacity(raw.len());
    let mut ids = HashSet::new();
    for (idx, item) in raw.iter().enumerate() {
        let mut q: UserInputQuestion = serde_json::from_value(item.clone())
            .map_err(|e| format!("问题 #{} 参数格式无效: {e}", idx + 1))?;
        q.id = q.id.trim().to_owned();
        if q.id.is_empty()
            || matches!(q.id.as_str(), "__proto__" | "constructor" | "prototype") || !ids.insert(q.id.clone()) {
            return Err(format!("问题 #{} 需要唯一、非空且安全的 id", idx+1));
        }
        if q.is_secret {
            return Err("request_user_input 不支持敏感内容。不要索要口令、API 密钥或其他秘密；请使用独立安全配置。".into());
        }
        q.header = q.header.trim().to_owned();
        q.question = q.question.trim().to_owned();
        if q.question.is_empty() {
            return Err(format!("问题 #{} 内容无效", idx + 1));
        }
        if q.options.as_ref().is_some_and(Vec::is_empty) { q.options = None; }
        if let Some(opts) = &mut q.options {
            let mut labels=HashSet::new();
            for o in opts.iter_mut() {
                o.label = o.label.trim().to_owned();
                o.description = o.description.trim().to_owned();
                if o.label.is_empty() || !labels.insert(o.label.clone()) {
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

pub fn validate_answers(questions: &[UserInputQuestion], answers: HashMap<String, Vec<String>>) -> Result<UserInputResponse,String> {
    if answers.len() != questions.len() {
        return Err("请回答每道问题，不得包含未知问题".into());
    }
    let mut mapped=HashMap::new();
    for q in questions {
        let vals=answers.get(&q.id).ok_or("缺少必答问题的回答")?;
        if vals.len()!=1 {return Err("每道问题只允许一个回答".into());}
        let answer=vals[0].trim();
        if answer.is_empty() {return Err("回答不能为空".into());}
        if q.is_secret {return Err("不支持敏感输入".into());}
        if !q.is_other && !q.options.as_ref().is_some_and(|opts|opts.iter().any(|o|o.label==answer)){
            return Err("回答必须选择提供的选项".into());
        }
        mapped.insert(q.id.clone(),UserInputAnswer{answers:vec![answer.to_owned()]});
    }
    Ok(UserInputResponse {answers:mapped})
}
