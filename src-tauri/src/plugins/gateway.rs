//! Astrism's multi-provider model transport. Magpie is an optional provider, not the transport owner.
mod protocols;
mod usage;
pub(crate) use usage::{read_all_records, UsageRecord};
pub(crate) mod external_usage;

use crate::models::AppState;
pub use protocols::Protocol;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
fn pick_str(obj: &serde_json::Map<String, Value>, keys: &[&str]) -> Option<String> {
    for k in keys {
        if let Some(v) = obj.get(*k) {
            if let Some(s) = v.as_str() {
                let trimmed = s.trim();
                if !trimmed.is_empty() {
                    return Some(trimmed.to_string());
                }
            } else if let Some(n) = v.as_i64() {
                return Some(n.to_string());
            }
        }
    }
    None
}

fn pick_bool(obj: &serde_json::Map<String, Value>, keys: &[&str]) -> bool {
    for k in keys {
        if let Some(v) = obj.get(*k).and_then(|val| val.as_bool()) {
            return v;
        }
    }
    false
}


#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ModelItem {
    pub id: String,
    pub display_name: String,
    pub magpie_label: String,
    pub owned_by: String,
    pub context_length: Option<u64>,
    pub reasoning: bool,
    pub reasoning_levels: Vec<String>,
}

pub(crate) async fn get_json(
    client: &reqwest::Client,
    url: &str,
    token: Option<&str>,
) -> Result<Value, String> {
    let mut req = client.get(url);
    if let Some(tok) = token {
        let t = tok.trim();
        if !t.is_empty() {
            req = req.bearer_auth(t);
        }
    }
    let resp = req
        .send()
        .await
        .map_err(|e| format!("模型网关 连接失败: {e}"))?;
    let status = resp.status();
    let body = resp
        .text()
        .await
        .map_err(|e| format!("读取 模型网关 响应失败: {e}"))?;
    if !status.is_success() {
        let detail = serde_json::from_str::<Value>(&body)
            .ok()
            .and_then(|v| v["error"]["message"].as_str().map(str::to_owned))
            .map(|msg| format!(" · {}", super::service_message(&msg, token.unwrap_or(""))))
            .unwrap_or_default();
        return Err(format!("模型网关 HTTP {status}{detail}"));
    }
    serde_json::from_str::<Value>(&body).map_err(|e| format!("模型网关 返回 JSON 解析失败: {e}"))
}

pub fn normalize_models_payload(payload: &Value) -> Vec<ModelItem> {
    let entries = payload
        .get("data")
        .and_then(|v| v.as_array())
        .or_else(|| payload.as_array());
    let Some(arr) = entries else {
        return Vec::new();
    };
    arr.iter()
        .filter_map(|item| {
            let obj = item.as_object()?;
            let id = pick_str(obj, &["id"])?.trim().to_string();
            if id.is_empty() {
                return None;
            }
            let display_name =
                pick_str(obj, &["display_name", "name"]).unwrap_or_else(|| id.clone());
            let magpie_label =
                pick_str(obj, &["magpie_label"]).unwrap_or_else(|| display_name.clone());
            let owned_by = pick_str(obj, &["owned_by", "provider"])
                .unwrap_or_else(|| id.split('/').next().unwrap_or("provider").to_string());
            let context_length = item
                .get("context_length")
                .or_else(|| item.get("context_window"))
                .and_then(|v| v.as_u64());
            let reasoning = pick_bool(obj, &["reasoning"]);
            let mut reasoning_levels: Vec<String> = item
                .get("reasoning_levels")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| {
                            v.as_str()
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .map(str::to_string)
                        })
                        .collect()
                })
                .unwrap_or_default();
            if reasoning_levels.is_empty() {
                if let Some(arr) = item
                    .get("supported_reasoning_levels")
                    .and_then(|v| v.as_array())
                {
                    reasoning_levels = arr
                        .iter()
                        .filter_map(|v| {
                            v.get("effort")
                                .and_then(|e| e.as_str())
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .map(str::to_string)
                        })
                        .collect();
                }
            }
            Some(ModelItem {
                id,
                display_name,
                magpie_label,
                owned_by,
                context_length,
                reasoning,
                reasoning_levels,
            })
        })
        .collect()
}

pub(crate) async fn catalog_at(http: &reqwest::Client, url: &str, token: Option<&str>) -> Result<Vec<ModelItem>, String> {
    super::validate_endpoint(url)?;
    let endpoint = Endpoint { base_url:url.trim_end_matches('/').to_owned(), token:token.unwrap_or_default().into(), direct:false, protocol:Protocol::Openai, models:String::new(), id:String::new(), name:String::new(), owner:None };
    list_endpoint_models(http,&endpoint).await
}

pub async fn list_endpoint_models(
    http: &reqwest::Client,
    cfg: &Endpoint,
) -> Result<Vec<ModelItem>, String> {
    let clean_base = cfg.base_url.as_str();
    let effective_token = Some(cfg.token.as_str());
    let fetched = match cfg.protocol {
        Protocol::Anthropic => protocols::list_anthropic_models(http, clean_base, &cfg.token).await,
        Protocol::Gemini => protocols::list_gemini_models(http, clean_base, &cfg.token).await,
        Protocol::Openai => {
            let url = format!("{clean_base}/models");
            get_json(http, &url, effective_token)
                .await
                .map(|payload| normalize_models_payload(&payload))
        }
    };
    let mut models = match fetched {
        Ok(rows) => rows,
        Err(_) if !cfg.manual_models().is_empty() => vec![],
        Err(e) => return Err(e),
    };
    for item in cfg.manual_models() {
        if !models.iter().any(|m|m.id == item.id) { models.push(item); }
    }
    if let Ok(mut cache) = context_windows().lock() {
        cache.retain(|(base,_),_| base != clean_base);
        for model in &models {
            if let Some(n) = model.context_length.filter(|n| *n > 0) {
                cache.insert((clean_base.to_owned(), model.id.clone()), n as usize);
            }
        }
    }
    Ok(models)
}

// Reuse model metadata already fetched by the picker. Never probe a gateway on each turn.
type Windows = Mutex<HashMap<(String, String), usize>>;
fn context_windows() -> &'static Windows {
    static CACHE: OnceLock<Windows> = OnceLock::new();
    CACHE.get_or_init(Default::default)
}

pub(crate) fn context_window(base: &str, model: &str) -> Option<usize> {
    context_windows().lock().ok()?.get(&(base.trim().trim_end_matches('/').into(), model.trim().into())).copied()
}

/// Best-effort one-time warmup of model context windows per gateway base URL
/// when a session runs before the user opens the model picker.
pub(crate) async fn ensure_context_window(
    http: &reqwest::Client,
    cfg: &Endpoint,
    model: &str,
) -> Option<usize> {
    if let Some(w) = context_window(&cfg.base_url, model) {
        return Some(w);
    }
    let clean_base = cfg.base_url.trim().trim_end_matches('/').to_string();
    if cfg!(test) || clean_base.is_empty() || model.trim().is_empty() {
        return None;
    }
    static PROBED: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    let should_probe = PROBED
        .get_or_init(Default::default)
        .lock()
        .map(|mut set| set.insert(clean_base.clone()))
        .unwrap_or(false);
    if should_probe {
        let url = format!("{clean_base}/models");
        let token = (!cfg.token.trim().is_empty()).then_some(cfg.token.as_str());
        if let Ok(Ok(payload)) = tokio::time::timeout(
            Duration::from_secs(5),
            get_json(http, &url, token),
        )
        .await
        {
            let models = normalize_models_payload(&payload);
            if let Ok(mut cache) = context_windows().lock() {
                for m in &models {
                    if let Some(window) = m.context_length.filter(|n| *n > 0) {
                        cache.insert((clean_base.clone(), m.id.clone()), window as usize);
                    }
                }
            }
        }
    }
    context_window(&clean_base, model)
}

async fn resolve_model(
    http: &reqwest::Client,
    cfg: &Endpoint,
    preferred: &str,
) -> Result<String, String> {
    let trimmed = preferred.trim();
    if !trimmed.is_empty() {
        return Ok(trimmed.to_string());
    }
    let clean_base = cfg.base_url.trim().trim_end_matches('/');
    if clean_base.is_empty() {
        return Err("模型网关服务地址不能为空".to_string());
    }
    list_endpoint_models(http, cfg).await?
        .into_iter()
        .next()
        .map(|m| m.id)
        .ok_or_else(|| "暂无可用模型，请检查模型服务连接".to_string())
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ToolCallItem {
    pub id: String,
    pub name: String,
    pub arguments: String,
}

#[derive(Debug, Clone, Default)]
pub struct ChatCompletionTurn {
    pub content: String,
    /// Reasoning returned by a Chat Completions provider for assistant history.
    /// Keep it separate from user-visible text and tool arguments.
    pub reasoning_content: String,
    pub tool_calls: Vec<ToolCallItem>,
    #[allow(dead_code)]
    pub finish_reason: Option<String>,
    /// Provider-reported input token count, when the gateway returns usage.
    pub prompt_tokens: Option<usize>,
    pub cached_tokens: Option<usize>,
    pub completion_tokens: Option<usize>,
    pub reported_cost: Option<f64>,
    pub model: String,
    pub reported_model: Option<String>,
}

#[derive(Default)]
struct StreamAccumulator {
    tool_calls: std::collections::BTreeMap<usize, ToolCallItem>,
    reported_model: Option<String>,
    finish_reason: Option<String>,
    done: bool,
    stream_error: Option<String>,
    prompt_tokens: Option<usize>,
    cached_tokens: Option<usize>,
    completion_tokens: Option<usize>,
    reported_cost: Option<f64>,
}

impl StreamAccumulator {
    fn ingest_usage(&mut self,event:&Value) {
        if let Some(model) = event["model"].as_str().filter(|s| !s.is_empty()) { self.reported_model = Some(model.to_owned()); }
        let usage = &event["usage"];
        if let Some(cost) = usage["cost"].as_f64().filter(|n| n.is_finite() && *n >= 0.0) {
            self.reported_cost = Some(cost);
        }
        if let Some(n) = usage["completion_tokens"].as_u64().or_else(|| usage["output_tokens"].as_u64()).and_then(|n| usize::try_from(n).ok()) {
            self.completion_tokens = Some(n);
        }
        if let Some(n) = usage["prompt_tokens_details"]["cached_tokens"].as_u64()
            .or_else(|| usage["input_tokens_details"]["cached_tokens"].as_u64())
            .or_else(|| usage["prompt_cache_hit_tokens"].as_u64())
            .and_then(|n| usize::try_from(n).ok()) {
            self.cached_tokens = Some(n);
        }
        if let Some(n)=event["usage"]["prompt_tokens"].as_u64()
            .or_else(||event["usage"]["input_tokens"].as_u64())
            .and_then(|n| usize::try_from(n).ok()) {
            self.prompt_tokens=Some(n);
        }
    }
    fn ingest_tool_calls(&mut self, list: &[Value]) {
        for (pos, tc) in list.iter().enumerate() {
            let idx = tc
                .get("index")
                .and_then(Value::as_u64)
                .map(|n| n as usize)
                .unwrap_or(pos);
            let entry = self.tool_calls.entry(idx).or_default();
            if let Some(id) = tc.get("id").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                entry.id = id.to_string();
            }
            if let Some(func) = tc.get("function") {
                if let Some(name) = func
                    .get("name")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                {
                    if entry.name.is_empty() {
                        entry.name = name.to_string();
                    } else if !entry.name.ends_with(name) {
                        entry.name.push_str(name);
                    }
                }
                if let Some(args) = func.get("arguments").and_then(Value::as_str) {
                    entry.arguments.push_str(args);
                }
            }
        }
    }

    fn finish(self) -> Vec<ToolCallItem> {
        self.tool_calls
            .into_iter()
            .filter_map(|(idx, mut item)| {
                if item.name.trim().is_empty() {
                    return None;
                }
                if item.id.trim().is_empty() {
                    item.id = format!("call_{idx}");
                }
                if item.arguments.trim().is_empty() {
                    item.arguments = "{}".to_string();
                }
                Some(item)
            })
            .collect()
    }
}

// HTTP chunks may end inside a UTF-8 code point. Decode complete SSE lines
// only and flush the last line at EOF, even without a trailing newline.
enum StreamEvent {
    Text(String),
    Thinking(String),
}

fn openai_reasoning(message: &Value) -> Option<&str> {
    ["reasoning_content", "reasoning"].into_iter()
        .find_map(|key| message[key].as_str().filter(|s| !s.is_empty()))
}

fn chat_stream_events(
    pending: &mut Vec<u8>,
    bytes: &[u8],
    acc: &mut StreamAccumulator,
) -> Vec<StreamEvent> {
    let mut out = Vec::new();
    for part in bytes.split_inclusive(|b| *b == b'\n') {
        pending.extend_from_slice(part);
        if !part.ends_with(b"\n") {
            continue;
        }
        let data = std::str::from_utf8(pending).ok()
            .and_then(|line| line.trim().strip_prefix("data:"));
        if data.is_some_and(|data| data.trim() == "[DONE]") {
            acc.done = true;
        }
        if let Some(event) = data.and_then(|data| serde_json::from_str::<Value>(data).ok()) {
            acc.ingest_usage(&event);
            if let Some(error) = event.get("error").filter(|e| !e.is_null()) {
                acc.stream_error = Some(error["message"].as_str().unwrap_or("模型接口报告流错误").to_string());
            }
            let choice = &event["choices"][0];
            if let Some(reason) = choice["finish_reason"]
                .as_str()
                .filter(|s| !s.is_empty())
            {
                acc.finish_reason = Some(reason.to_string());
            }
            if let Some(thinking) = openai_reasoning(&choice["delta"])
                .or_else(|| openai_reasoning(&choice["message"]))
            {
                out.push(StreamEvent::Thinking(thinking.to_string()));
            }
            if let Some(text) = choice["delta"]["content"]
                .as_str()
                .or_else(|| choice["message"]["content"].as_str())
                .filter(|text| !text.is_empty())
            {
                out.push(StreamEvent::Text(text.to_string()));
            }
            if let Some(tcs) = choice["delta"]["tool_calls"]
                .as_array()
                .or_else(|| choice["message"]["tool_calls"].as_array())
            {
                acc.ingest_tool_calls(tcs);
            }
        }
        pending.clear();
    }
    out
}

const MAX_REFUSED_PARAM_RETRIES: usize = 2;
const DROPPABLE_PARAMS: [&str; 5] = [
    "stream_options",
    "reasoning_effort",
    "tool_choice",
    "parallel_tool_calls",
    "tools",
];

type RefusedParamsCache = Mutex<HashMap<(String, String), HashSet<&'static str>>>;

fn refused_params_cache() -> &'static RefusedParamsCache {
    static CACHE: OnceLock<RefusedParamsCache> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn get_cached_refused_params(base_url: &str, model: &str) -> HashSet<&'static str> {
    let key = (base_url.to_string(), model.to_string());
    refused_params_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&key)
        .cloned()
        .unwrap_or_default()
}

fn record_refused_params(base_url: &str, model: &str, params: &[&'static str]) {
    if params.is_empty() {
        return;
    }
    let key = (base_url.to_string(), model.to_string());
    let mut guard = refused_params_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    guard
        .entry(key)
        .or_default()
        .extend(params.iter().copied());
}

fn droppable_param(name: &str) -> Option<&'static str> {
    match name.trim().to_ascii_lowercase().as_str() {
        "stream_options" | "stream_options.include_usage" => Some("stream_options"),
        "reasoning_effort" => Some("reasoning_effort"),
        "tool_choice" => Some("tool_choice"),
        "parallel_tool_calls" => Some("parallel_tool_calls"),
        "tools" => Some("tools"),
        _ => None,
    }
}

fn preceded_by_value_qualifier(text: &str, start: usize) -> bool {
    let prefix = text[..start].trim_end();
    let prefix_lower = prefix.to_ascii_lowercase();
    let stripped = prefix_lower.trim_end_matches(|c: char| matches!(c, '"' | '\'' | '`' | '\\'));
    let stripped = stripped.trim_end();
    [
        "value of",
        "value for",
        "values of",
        "values for",
        "invalid value",
        "unsupported value",
        "format for",
        "schema for",
    ]
    .iter()
    .any(|q| stripped.ends_with(q))
}

fn scan_refused_params_text(text: &str, out: &mut HashSet<&'static str>) {
    static LIST_RE: OnceLock<Regex> = OnceLock::new();
    static WORD_RE: OnceLock<Regex> = OnceLock::new();
    static NAME_RE: OnceLock<Regex> = OnceLock::new();
    static IS_UNSUPPORTED_RE: OnceLock<Regex> = OnceLock::new();
    static DIRECT_RE: OnceLock<Regex> = OnceLock::new();
    static TOOLS_UNSUPPORTED_RE: OnceLock<Regex> = OnceLock::new();
    static EXTRA_RE: OnceLock<Regex> = OnceLock::new();
    static LOC_RE: OnceLock<Regex> = OnceLock::new();

    let list_re = LIST_RE.get_or_init(|| {
        Regex::new(r#"(?i)not\s+support\s+param(?:eter)?s?:?\s*[\[{]([^\]}]*)[\]}]"#)
            .expect("valid list regex")
    });
    let word_re = WORD_RE.get_or_init(|| {
        Regex::new(r#"[a-z_]+(?:\.[a-z_]+)*"#).expect("valid word regex")
    });
    let name_re = NAME_RE.get_or_init(|| {
        Regex::new(
            r#"(?i)(?:unsupported|unknown|unrecognized|unexpected)(?:\s+request|\s+keyword)?\s+(?:parameter|param|argument|field|name|property)(?:s|\(s\))?(?:\s+supplied)?\s*:?\s*[\\"'`]*([a-z_]+(?:\.[a-z_]+)*)"#,
        )
        .expect("valid name regex")
    });
    let is_unsupported_re = IS_UNSUPPORTED_RE.get_or_init(|| {
        Regex::new(
            r#"(?i)(?:^|[\s"'`\\:(])(stream_options|reasoning_effort|tool_choice|parallel_tool_calls|tools)(?:["'`\\)]|\s)+(?:is|are)\s+(?:not\s+supported|unsupported|not\s+permitted|not\s+allowed)\b"#,
        )
        .expect("valid is_unsupported regex")
    });
    let direct_re = DIRECT_RE.get_or_init(|| {
        Regex::new(
            r#"(?i)(?:does\s+not|doesn'?t|do\s+not|don'?t)\s+support\s+(?:the\s+)?(?:param(?:eter)?\s+)?["'`\\]*(stream_options|reasoning_effort|tool_choice|parallel_tool_calls|tools)["'`\\]*\b"#,
        )
        .expect("valid direct regex")
    });
    let tools_unsupported_re = TOOLS_UNSUPPORTED_RE.get_or_init(|| {
        Regex::new(
            r#"(?i)(?:(?:does\s+not|doesn'?t|do\s+not|don'?t|no\s+endpoints?\s+found\s+that|cannot)\s+support|not\s+support(?:ed)?\s*:?|unsupported|lack(?:s)?\s+support\s+for)\s+(?:the\s+)?["'`\\]*(?:tools?|tool[_\s-]?use|tool[_\s-]?calling|function[_\s-]?call(?:ing|s)?)["'`\\]*\b|\b(?:tools?|tool[_\s-]?use|tool[_\s-]?calling|function[_\s-]?call(?:ing|s)?)\s+(?:is|are)\s+(?:not\s+supported|unsupported|not\s+available|not\s+permitted|not\s+allowed|disabled)\b"#,
        )
        .expect("valid tools unsupported regex")
    });
    let extra_re = EXTRA_RE.get_or_init(|| {
        Regex::new(r#"(?i)extra_forbidden|extra inputs are not permitted"#)
            .expect("valid extra regex")
    });
    let loc_re = LOC_RE.get_or_init(|| {
        Regex::new(
            r#"(?i)"body\\*"\s*,\s*\\*"([a-z_]+)\\*"\s*\]|([a-z_]+(?:\.[a-z_]+)*)\s*(?::|—|-)\s*extra inputs"#,
        )
        .expect("valid loc regex")
    });

    for cap in list_re.captures_iter(text) {
        if let Some(list) = cap.get(1) {
            for word in word_re.find_iter(list.as_str()) {
                if let Some(param) = droppable_param(word.as_str()) {
                    out.insert(param);
                }
            }
        }
    }

    for cap in name_re.captures_iter(text) {
        if let Some(m) = cap.get(1) {
            if let Some(param) = droppable_param(m.as_str()) {
                out.insert(param);
            }
        }
    }

    for cap in is_unsupported_re.captures_iter(text) {
        if let Some(m) = cap.get(1) {
            if !preceded_by_value_qualifier(text, m.start()) {
                if let Some(param) = droppable_param(m.as_str()) {
                    out.insert(param);
                }
            }
        }
    }

    for cap in direct_re.captures_iter(text) {
        if let Some(m) = cap.get(1) {
            let after = text[m.end()..]
                .trim_start_matches(|c: char| matches!(c, '"' | '\'' | '`' | '\\'))
                .trim_start();
            if !after.starts_with('=') && !preceded_by_value_qualifier(text, m.start()) {
                if let Some(param) = droppable_param(m.as_str()) {
                    out.insert(param);
                }
            }
        }
    }

    if tools_unsupported_re.is_match(text) {
        out.insert("tools");
    }

    if extra_re.is_match(text) {
        for cap in loc_re.captures_iter(text) {
            for idx in [1, 2] {
                if let Some(m) = cap.get(idx) {
                    if let Some(param) = droppable_param(m.as_str()) {
                        out.insert(param);
                    }
                }
            }
        }
    }
}

fn parse_refused_params(err_body: &str) -> Vec<&'static str> {
    let mut found = HashSet::new();
    let mut texts = Vec::new();

    let parsed = serde_json::from_str::<Value>(err_body).ok();
    if let Some(parsed) = parsed.as_ref() {
        if let Some(msg) = parsed["error"]["message"].as_str() {
            texts.push(msg);
        } else if let Some(msg) = parsed["error"].as_str() {
            texts.push(msg);
        }
        if let Some(msg) = parsed["message"].as_str() {
            texts.push(msg);
        }
        if let Some(msg) = parsed["detail"].as_str() {
            texts.push(msg);
        } else if let Some(items) = parsed["detail"].as_array() {
            for item in items {
                let is_extra = item["type"].as_str() == Some("extra_forbidden");
                if is_extra {
                    if let Some(loc) = item["loc"].as_array() {
                        if loc.first().and_then(Value::as_str) == Some("body") {
                            if let Some(name) = loc.get(1).and_then(Value::as_str) {
                                if let Some(param) = droppable_param(name) {
                                    found.insert(param);
                                }
                            }
                        }
                    }
                }
                if let Some(msg) = item["msg"].as_str() {
                    texts.push(msg);
                }
            }
        }
    }

    if texts.is_empty() {
        scan_refused_params_text(err_body, &mut found);
    } else {
        for text in texts {
            scan_refused_params_text(text, &mut found);
        }
    }

    DROPPABLE_PARAMS
        .into_iter()
        .filter(|p| found.contains(p))
        .collect()
}

fn apply_refused_params_to_payload(
    payload: &mut serde_json::Map<String, Value>,
    refused: &HashSet<&'static str>,
    has_tool_history: bool,
) -> Vec<&'static str> {
    let mut dropped = Vec::new();
    if refused.contains("stream_options") && payload.remove("stream_options").is_some() {
        dropped.push("stream_options");
    }
    if refused.contains("reasoning_effort") && payload.remove("reasoning_effort").is_some() {
        dropped.push("reasoning_effort");
    }
    if refused.contains("parallel_tool_calls") && payload.remove("parallel_tool_calls").is_some() {
        dropped.push("parallel_tool_calls");
    }
    if refused.contains("tools") && !has_tool_history {
        if payload.remove("tools").is_some() {
            dropped.push("tools");
        }
        // Without `tools`, `tool_choice` is invalid on OpenAI-compatible endpoints.
        payload.remove("tool_choice");
    }
    if refused.contains("tool_choice")
        && payload.get("tool_choice").and_then(Value::as_str) == Some("auto")
    {
        payload.remove("tool_choice");
        dropped.push("tool_choice");
    }
    dropped
}

pub(super) struct TurnMetrics {
    ttft_ms: Option<u64>,
    duration_ms: u64,
    retried: u32,
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(super) async fn stream_chat_with_tools(
    http: &reqwest::Client,
    cfg: &Endpoint,
    preferred_model: &str,
    reasoning_effort: Option<&str>,
    messages: Vec<Value>,
    tools: Option<&[Value]>,
    timeout_secs: Option<u64>,
    delta_sink: &dyn super::DeltaSink,
) -> Result<ChatCompletionTurn, String> {
    stream_chat_with_tools_metered(
        http,
        cfg,
        preferred_model,
        reasoning_effort,
        messages,
        tools,
        timeout_secs,
        delta_sink,
    )
    .await
    .map(|(turn, _)| turn)
}

pub(super) fn request_user_agent(sink: &dyn super::DeltaSink) -> String {
    let (agent, _) = sink.source();
    match agent {
        "aureole" => format!("aureole/{}", crate::AUREOLE_CORE_VERSION),
        "" => format!("astrism/{}", env!("CARGO_PKG_VERSION")),
        other => format!("{other}/{}", env!("CARGO_PKG_VERSION")),
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn stream_chat_with_tools_metered(
    http: &reqwest::Client,
    cfg: &Endpoint,
    preferred_model: &str,
    reasoning_effort: Option<&str>,
    messages: Vec<Value>,
    tools: Option<&[Value]>,
    timeout_secs: Option<u64>,
    delta_sink: &dyn super::DeltaSink,
) -> Result<(ChatCompletionTurn, TurnMetrics), String> {
    let started_at = Instant::now();
    let clean_base = cfg.base_url.trim().trim_end_matches('/');
    if clean_base.is_empty() {
        return Err("模型网关服务地址不能为空".to_string());
    }
    let model = resolve_model(http, cfg, preferred_model).await?;

    match cfg.protocol {
        Protocol::Anthropic => {
            let (turn, ttft_ms) = protocols::stream_anthropic_chat(
                http,
                cfg,
                &model,
                reasoning_effort,
                messages,
                tools,
                timeout_secs,
                delta_sink,
                started_at,
            )
            .await?;
            return Ok((
                turn,
                TurnMetrics {
                    ttft_ms,
                    duration_ms: started_at.elapsed().as_millis() as u64,
                    retried: 0,
                },
            ));
        }
        Protocol::Gemini => {
            let (turn, ttft_ms) = protocols::stream_gemini_chat(
                http,
                cfg,
                &model,
                reasoning_effort,
                messages,
                tools,
                timeout_secs,
                delta_sink,
                started_at,
            )
            .await?;
            return Ok((
                turn,
                TurnMetrics {
                    ttft_ms,
                    duration_ms: started_at.elapsed().as_millis() as u64,
                    retried: 0,
                },
            ));
        }
        Protocol::Openai => {}
    }

    let collaboration = timeout_secs.is_none();
    // Resolve aliases with the normal short-lived service client. The
    // actual model request instead uses a separate idle-based client.
    let http = if collaboration { super::collaboration_http_client() } else { http };
    let url = format!("{clean_base}/chat/completions");

    let has_tool_history = messages
        .iter()
        .any(|m| m.get("role").and_then(Value::as_str) == Some("tool"));
    let use_tools = tools.filter(|t| !t.is_empty());

    let mut refused = get_cached_refused_params(clean_base, &model);
    let mut retries = 0usize;

    let mut resp = loop {
        let mut payload = serde_json::Map::new();
        payload.insert("model".to_string(), json!(model));
        payload.insert("messages".to_string(), json!(messages));
        payload.insert("stream".to_string(), json!(true));
        if let Some(effort) = reasoning_effort.map(str::trim).filter(|s| !s.is_empty()) {
            payload.insert("reasoning_effort".to_string(), json!(effort));
        }
        if let Some(t) = use_tools {
            payload.insert("tools".to_string(), json!(t));
            payload.insert("tool_choice".to_string(), json!("auto"));
        }
        payload.insert("stream_options".into(), json!({"include_usage":true}));
        apply_refused_params_to_payload(&mut payload, &refused, has_tool_history);
        let sent_stream_options = payload.contains_key("stream_options");
        let sent_reasoning_effort = payload.contains_key("reasoning_effort");
        let sent_parallel_tool_calls = payload.contains_key("parallel_tool_calls");
        let sent_tool_choice_auto =
            payload.get("tool_choice").and_then(Value::as_str) == Some("auto");
        let sent_tools = payload.contains_key("tools");

        delta_sink.request(&payload);
        let mut req = http
            .post(&url)
            .header(reqwest::header::USER_AGENT, request_user_agent(delta_sink))
            .json(&Value::Object(payload));
        if let Some(timeout_secs) = timeout_secs {
            req = req.timeout(Duration::from_secs(timeout_secs));
        }
        if !cfg.token.trim().is_empty() {
            req = req.bearer_auth(cfg.token.trim());
        }
        // Header latency is independent of the total turn duration.
        let sent = if collaboration {
            tokio::time::timeout(crate::commands::herdr::COLLABORATION_IDLE_LIMIT, req.send()).await
                .map_err(|_| "模型网关 连续 20 分钟未收到响应头；请求可能已送达，未自动重试".to_string())?
        } else {
            req.send().await
        };
        let resp = sent.map_err(|err| format!("连接 模型网关 模型接口失败: {err}"))?;
        let status = resp.status();
        if status.is_success() {
            break resp;
        }
        let body = resp.text().await.unwrap_or_default();
        if retries < MAX_REFUSED_PARAM_RETRIES && matches!(status.as_u16(), 400 | 422) {
            let detected = parse_refused_params(&body);
            let mut newly_refused = Vec::new();
            for param in detected {
                let present_and_droppable = match param {
                    "stream_options" => sent_stream_options,
                    "reasoning_effort" => sent_reasoning_effort,
                    "parallel_tool_calls" => sent_parallel_tool_calls,
                    "tool_choice" => sent_tool_choice_auto,
                    "tools" => sent_tools && !has_tool_history,
                    _ => false,
                };
                if present_and_droppable && refused.insert(param) {
                    newly_refused.push(param);
                }
            }
            if !newly_refused.is_empty() {
                record_refused_params(clean_base, &model, &newly_refused);
                eprintln!(
                    "[RefusedParams] 模型网关 {} (model={}) refused {:?} (HTTP {}), retrying without: {}",
                    clean_base,
                    model,
                    newly_refused,
                    status,
                    super::service_message(&body, &cfg.token)
                );
                retries += 1;
                continue;
            }
        }
        let err_msg = serde_json::from_str::<Value>(&body)
            .ok()
            .and_then(|v| v["error"]["message"].as_str().map(str::to_string))
            .unwrap_or(body);
        return Err(format!(
            "模型网关 HTTP {status} · {}",
            super::service_message(&err_msg, &cfg.token)
        ));
    };

    let mut raw_buf = Vec::new();
    let mut pending = Vec::new();
    let mut accumulated = String::new();
    let mut reasoning_content = String::new();
    let mut acc = StreamAccumulator::default();
    let mut ttft_ms: Option<u64> = None;
    loop {
        let chunk = resp
            .chunk()
            .await
            .map_err(|err| format!("读取 模型网关 流失败: {err}"))?;
        let bytes = chunk.as_deref().unwrap_or(b"\n");
        // Some gateways return a single JSON message despite stream=true.
        if accumulated.is_empty() && reasoning_content.is_empty() && acc.tool_calls.is_empty() {
            raw_buf.extend_from_slice(bytes);
        }
        for ev in chat_stream_events(&mut pending, bytes, &mut acc) {
            if ttft_ms.is_none() {
                ttft_ms = Some(started_at.elapsed().as_millis() as u64);
            }
            match ev {
                StreamEvent::Text(delta) => {
                    accumulated.push_str(&delta);
                    delta_sink.emit(&delta, &accumulated).await;
                }
                StreamEvent::Thinking(delta) => {
                    reasoning_content.push_str(&delta);
                    delta_sink.emit_thinking(&delta).await;
                }
            }
        }
        if ttft_ms.is_none() && !acc.tool_calls.is_empty() {
            ttft_ms = Some(started_at.elapsed().as_millis() as u64);
        }
        if let Some(error) = &acc.stream_error {
            return Err(format!("模型网关 模型流失败：{}；未自动重试", super::service_message(error, &cfg.token)));
        }
        if chunk.is_none() || acc.done {
            break;
        }
    }

    let mut complete_json_response = false;
    if accumulated.trim().is_empty() && reasoning_content.is_empty() && acc.tool_calls.is_empty() {
        if let Ok(parsed) = serde_json::from_slice::<Value>(&raw_buf) {
            acc.ingest_usage(&parsed);
            let choice = &parsed["choices"][0];
            complete_json_response = choice["message"].is_object();
            if parsed.get("error").is_some_and(|e| !e.is_null()) {
                return Err("模型网关 模型接口报告错误；未自动重试".into());
            }
            if let Some(reasoning) = openai_reasoning(&choice["message"]) {
                ttft_ms = Some(started_at.elapsed().as_millis() as u64);
                reasoning_content.push_str(reasoning);
                delta_sink.emit_thinking(reasoning).await;
            }
            if let Some(txt) = choice["message"]["content"].as_str() {
                accumulated = txt.to_string();
                if !accumulated.is_empty() {
                    if ttft_ms.is_none() {
                        ttft_ms = Some(started_at.elapsed().as_millis() as u64);
                    }
                    delta_sink.emit(&accumulated, &accumulated).await;
                }
            }
            if let Some(tcs) = choice["message"]["tool_calls"].as_array() {
                acc.ingest_tool_calls(tcs);
            }
            if let Some(reason) = choice["finish_reason"].as_str() {
                acc.finish_reason = Some(reason.to_string());
            }
        }
    }

    if (collaboration || delta_sink.require_complete()) && !acc.done && acc.finish_reason.is_none() && !complete_json_response {
        return Err("模型网关 连接结束，但未收到完整轮次结束标记；未自动重试".into());
    }
    if matches!(acc.finish_reason.as_deref(), Some("error" | "failed" | "cancelled" | "content_filter")) {
        return Err(format!("模型网关 模型未完成响应（{}）", acc.finish_reason.as_deref().unwrap_or_default()));
    }
    let finish_reason = acc.finish_reason.clone();
    let prompt_tokens = acc.prompt_tokens;
    let cached_tokens = acc.cached_tokens.filter(|&c| prompt_tokens.is_some_and(|n| c <= n));
    let completion_tokens = acc.completion_tokens;
    let reported_cost = acc.reported_cost;
    let reported_model = acc.reported_model.clone();
    let tool_calls = acc.finish();
    Ok((
        ChatCompletionTurn {
            content: accumulated,
            reasoning_content,
            tool_calls,
            finish_reason,
            prompt_tokens,
            cached_tokens,
            completion_tokens,
            reported_cost,
            model,
            reported_model,
        },
        TurnMetrics {
            ttft_ms,
            duration_ms: started_at.elapsed().as_millis() as u64,
            retried: retries as u32,
        },
    ))
}



fn default_true() -> bool {
    true
}

/// The direct endpoint supports OpenAI-compatible, Anthropic Messages, and Google Gemini protocols.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Config {
    providers: Vec<Provider>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
struct Provider {
    id: String,
    name: String,
    preset: String,
    protocol: Protocol,
    url: String,
    token: String,
    models: String,
    #[serde(default = "default_true")]
    enabled: bool,
}

impl Default for Provider {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            preset: String::new(),
            protocol: Protocol::Openai,
            url: String::new(),
            token: String::new(),
            models: String::new(),
            enabled: true,
        }
    }
}

// One-time read of the old single-endpoint config; subsequent saves use providers only.
// Preserve the direct/ model identifier used by existing sessions.
impl<'de> Deserialize<'de> for Config {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Default, Deserialize)]
        #[serde(default)]
        struct Stored {
            providers: Option<Vec<Provider>>,
            url: String,
            token: String,
            models: String,
        }
        let old = Stored::deserialize(d)?;
        Ok(Self { providers: old.providers.unwrap_or_else(|| {
            if old.url.is_empty() { vec![] } else {
                vec![Provider { id: "direct".into(), name: "直连".into(), preset: "custom".into(),
                    protocol: Protocol::Openai, url: old.url,
                    token: old.token, models: old.models, enabled: true }]
            }
        })})
    }
}

#[derive(Clone)]
pub(crate) struct Endpoint {
    base_url: String, token:String, direct:bool, protocol:Protocol, models:String, id:String, name:String,
    owner:Option<std::sync::Arc<astrism_plugin_host::Registration>>,
}

fn installed_gateway(cfg:&super::PluginConfig) -> Option<std::sync::Arc<astrism_plugin_host::Registration>> {
    cfg.package_registry()?.all().into_iter().find(|r|r.manifest["backend"]["gateway"]==true)
}
fn runtime_route(cfg:&super::PluginConfig) -> Result<Option<Endpoint>,String> {
    let Some(owner)=installed_gateway(cfg) else{return Ok(None)};
    let value=owner.call_sync("gateway.endpoint",json!({}))?;
    let url=value["url"].as_str().ok_or("网关插件未提供接口地址")?;
    super::validate_endpoint(url)?;
    Ok(Some(Endpoint{base_url:url.trim_end_matches('/').to_owned(),token:value["token"].as_str().unwrap_or_default().into(),
        direct:false,protocol:Protocol::Openai,models:String::new(),id:owner.id().into(),
        name:value["name"].as_str().unwrap_or(owner.id()).into(),owner:Some(owner)}))
}
impl Endpoint {
    fn native(cfg: &Provider) -> Self {
        Self { base_url: cfg.url.clone(), token: cfg.token.clone(), direct: true,
            protocol: cfg.protocol,
            models: cfg.models.clone(), id: cfg.id.clone(), name: cfg.name.clone(),owner:None }
    }

    fn prefix(&self) -> String {
        if self.id == "direct" { "direct/".into() } else { format!("provider/{}/", self.id) }
    }
    // Keep Magpie's own routed IDs intact. Other upstream IDs need a source
    // tag in saved picker selections, just like native-provider IDs.
    fn catalog_id(&self, wire: &str) -> String {
        if self.direct { format!("{}{wire}", self.prefix()) }
        else if wire.starts_with(&format!("{}/",self.id)) { wire.into() }
        else { format!("{}:{wire}",self.id) }
    }

    fn model_id<'a>(&self, model: &'a str) -> &'a str {
        if self.direct { model.strip_prefix(&self.prefix()).unwrap_or(model) }
        else { model.strip_prefix(&format!("{}:",self.id)).unwrap_or(model) }
    }

    fn label(&self) -> &str { &self.name }

    fn manual_models(&self) -> Vec<ModelItem> {
        self.models.split([',', '\n']).map(str::trim).filter(|m| !m.is_empty())
            .map(|id| ModelItem { id: id.into(), display_name: id.into(), owned_by: self.name.clone(), ..Default::default() })
            .collect()
    }
}

pub(crate) fn available(cfg: &super::PluginConfig) -> bool {
    cfg.gateway().providers.iter().any(|p| p.enabled) || installed_gateway(cfg).is_some()
}

fn endpoint(cfg: &super::PluginConfig, model: &str) -> Result<Endpoint, String> {
    select_endpoint(cfg, model, runtime_route(cfg)?)
}
fn select_endpoint(cfg: &super::PluginConfig, model: &str,takeover:Option<Endpoint>) -> Result<Endpoint,String> {
    let native_id = model.strip_prefix("provider/").and_then(|s| s.split_once('/').map(|(id, _)| id))
        .or_else(|| model.starts_with("direct/").then_some("direct"));
    if let Some(route)=takeover {
        if native_id.is_some() || model.starts_with("provider/") { return Err(format!("{} 已接管模型网关，请重新选择模型",route.label())); }
        if model.trim().is_empty() { return Err(format!("请选择 {} 模型",route.label())); }
        return Ok(route);
    }
    if let Some(id) = native_id {
        let gw = cfg.gateway();
        let provider = gw.providers.iter().find(|p| p.id == id)
            .ok_or_else(|| format!("模型提供方 {id} 不存在，请重新选择模型"))?;
        if !provider.enabled {
            return Err(format!("模型提供方 {} 已停用，请先启用或切换模型", provider.name));
        }
        return Ok(Endpoint::native(provider));
    }
    if model.starts_with("magpie/") || model.starts_with("magpie:") {
        return Err("Magpie 已关闭，请重新选择原生网关模型".into());
    }
    // A sole enabled provider can still serve explicit raw model IDs in CLI calls.
    let gw = cfg.gateway();
    let enabled_providers: Vec<&Provider> = gw.providers.iter().filter(|p| p.enabled).collect();
    if enabled_providers.len() == 1 && !model.trim().is_empty() {
        return Ok(Endpoint::native(enabled_providers[0]));
    }
    Err("请在模型网关配置并启用提供方后选择模型".into())
}

pub(crate) fn selected_secret(cfg: &super::PluginConfig, model: &str) -> String {
    endpoint(cfg, model).map(|route|route.token).unwrap_or_default()
}

// Only the selected destination matters to a live conversation. Changing an
// unrelated provider's display name or catalog must not discard the prefix.
pub(crate) fn context_route(cfg: &super::PluginConfig, model: &str) -> Option<impl Serialize> {
    endpoint(cfg, model).ok().map(|r| (r.id, r.base_url, r.protocol, r.token))
}

pub(crate) fn selected_context_window(cfg: &super::PluginConfig, model: &str) -> Option<usize> {
    let route = endpoint(cfg, model).ok()?;
    context_window(&route.base_url, route.model_id(model))
}

pub(crate) async fn warm_context_window(http: &reqwest::Client, cfg: &super::PluginConfig, model: &str) -> Option<usize> {
    let route = endpoint(cfg, model).ok()?;
    ensure_context_window(http, &route, route.model_id(model)).await
}

async fn catalog_report(http: &reqwest::Client, cfg: &super::PluginConfig) -> (Vec<ModelItem>, Vec<String>) {
    let routes = match runtime_route(cfg){Ok(Some(route))=> vec![route], Ok(None)=>cfg.gateway().providers.iter().filter(|p|p.enabled).map(Endpoint::native).collect(),Err(error)=>return (vec![],vec![error])};
    catalog_routes(http,routes).await
}
async fn catalog_routes(http:&reqwest::Client,routes:Vec<Endpoint>)->(Vec<ModelItem>,Vec<String>){
    let results = futures_util::future::join_all(routes.iter().map(|route| async move {
        let mut models = list_endpoint_models(http, route).await?;
        for item in &mut models {
            item.id = route.catalog_id(&item.id);
            if route.direct { item.owned_by = route.name.clone(); }
        }
        Ok::<_, String>(models)
    })).await;
    let mut models = vec![];
    let mut errors = vec![];
    for (route, result) in routes.iter().zip(results) {
        match result {
            Ok(mut rows) => models.append(&mut rows),
            Err(err) => errors.push(format!("{}: {err}", route.label())),
        }
    }
    (models, errors)
}

async fn catalogs(http: &reqwest::Client, cfg: &super::PluginConfig) -> Result<Vec<ModelItem>, String> {
    let (models, errors) = catalog_report(http, cfg).await;
    if models.is_empty() && !errors.is_empty() { Err(errors.join("\n")) } else { Ok(models) }
}

pub(crate) async fn models(state: &AppState) -> Result<Vec<ModelItem>, String> {
    let cfg = state.config.read().await.plugins.clone();
    catalogs(&state.http, &cfg).await
}

pub(crate) async fn complete(
    state: &AppState, model: &str, effort: Option<&str>, messages: Vec<Value>,
    tools: Option<&[Value]>, sink: &dyn super::DeltaSink,
) -> Result<ChatCompletionTurn, String> {
    let (route, plugins) = {
        let cfg = state.config.read().await;
        (endpoint(&cfg.plugins, model)?, cfg.plugins.clone())
    };
    let started_at = Instant::now();
    let (agent, session) = sink.source();
    let wire_model = route.model_id(model).to_string();
    if let Some(trace) = sink.trace() {
        trace.begin_model_request(route.label(), &wire_model, context_window(&route.base_url, &wire_model));
    }
    let result = if route.direct {
        super::complete_native_request(state, &plugins, &route, &wire_model, effort, messages, tools, sink).await
    } else {
        let mut revoked = route.owner.as_ref().ok_or("网关插件已退出")?.on_revoke();
        tokio::select! {
            biased;
            _=revoked.wait_for(|v|*v)=>Err(format!("{} 已停用或重新配置", route.label())),
            response=stream_chat_with_tools_metered(&state.http,&route,&wire_model,effort,messages,tools,None,sink)=>response,
        }
    };
    match result {
        Ok((turn, metrics)) => {
            if let Some(trace) = sink.trace() {
                trace.finish_model_request(Some(&turn), metrics.duration_ms, metrics.ttft_ms,
                    Some(metrics.retried), context_window(&route.base_url, &turn.model));
            }
            if let Err(e) = record_usage_full(
                &usage_path(state),
                &route,
                &turn,
                &metrics,
                agent,
                session.unwrap_or(""),
            ) {
                eprintln!("保存本地模型用量失败: {e}");
            }
            Ok(turn)
        }
        Err(err) => {
            if let Some(trace) = sink.trace() {
                trace.finish_model_request(None, started_at.elapsed().as_millis() as u64, None, None,
                    context_window(&route.base_url, &wire_model));
            }
            let entry = usage::UsageRecord {
                time_ms: crate::models::now_ms(),
                route: route.label().into(),
                provider_id: route.id.clone(),
                model: wire_model,
                agent: agent.to_string(),
                session: session.unwrap_or("").to_string(),
                status: "error".into(),
                error: Some(super::service_message(&err, &route.token)),
                retried: 0,
                ttft_ms: None,
                duration_ms: Some(started_at.elapsed().as_millis() as u64),
                cost: None,
                cost_reported: false,
                input: None,
                output: None,
                cached: None,
            };
            if let Err(e) = usage::append_record(&usage_path(state), &entry) {
                eprintln!("保存本地模型错误日志失败: {e}");
            }
            Err(err)
        }
    }
}

pub(crate) fn usage_path(state: &AppState) -> std::path::PathBuf {
    state.config_path.with_file_name("model-usage.jsonl")
}

fn record_usage_full(
    path: &std::path::Path,
    route: &Endpoint,
    turn: &ChatCompletionTurn,
    metrics: &TurnMetrics,
    agent: &str,
    session: &str,
) -> Result<(), String> {
    let entry = usage::UsageRecord {
        time_ms: crate::models::now_ms(),
        route: route.label().into(),
        provider_id: route.id.clone(),
        model: turn.model.clone(),
        agent: agent.to_string(),
        session: session.to_string(),
        status: "ok".into(),
        error: None,
        retried: metrics.retried,
        ttft_ms: metrics.ttft_ms,
        duration_ms: Some(metrics.duration_ms),
        cost: turn.reported_cost,
        cost_reported: turn.reported_cost.is_some(),
        input: turn.prompt_tokens,
        output: turn.completion_tokens,
        cached: turn.cached_tokens,
    };
    usage::append_record(path, &entry)
}

#[cfg(test)]
fn record_usage(path: &std::path::Path, route: &Endpoint, turn: &ChatCompletionTurn) -> Result<(), String> {
    record_usage_full(
        path,
        route,
        turn,
        &TurnMetrics { ttft_ms: None, duration_ms: 0, retried: 0 },
        "astrism",
        "",
    )
}

fn usage_totals(path: &std::path::Path) -> Result<Value, String> {
    usage::legacy_usage_totals(path)
}

#[derive(Deserialize)]
struct Patch {
    id: String,
    name: String,
    #[serde(default)]
    preset: String,
    #[serde(default)]
    protocol: Protocol,
    url: String,
    token: Option<String>,
    #[serde(default)]
    models: String,
    #[serde(default = "default_true")]
    enabled: bool,
}

fn apply(config: &mut Config, patch: Patch) -> Result<Provider, String> {
    let name = patch.name.trim();
    let url = patch.url.trim().trim_end_matches('/');
    if name.is_empty() || url.is_empty() { return Err("请填写提供方名称和 API 地址".into()); }
    // Stable route identifiers cannot contain a path separator.
    if patch.id.is_empty() || !patch.id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err("无效的提供方 ID".into());
    }
    super::validate_endpoint(url)?;
    let parsed = url::Url::parse(url).map_err(|e| e.to_string())?;
    if parsed.query().is_some() || parsed.fragment().is_some() || !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("API 地址请勿包含用户信息、查询参数或片段".into());
    }
    let normalized = if parsed.path() == "/" {
        match patch.protocol {
            Protocol::Gemini => format!("{url}/v1beta"),
            Protocol::Openai | Protocol::Anthropic => format!("{url}/v1"),
        }
    } else {
        url.into()
    };
    let old = config.providers.iter().find(|p| p.id == patch.id);
    let token = patch.token.unwrap_or_else(|| old.filter(|p| p.url == normalized).map(|p| p.token.clone()).unwrap_or_default());
    let provider = Provider {
        id: patch.id,
        name: name.into(),
        preset: patch.preset.trim().to_string(),
        protocol: patch.protocol,
        url: normalized,
        token,
        models: patch.models,
        enabled: patch.enabled,
    };
    if let Some(existing) = config.providers.iter_mut().find(|p| p.id == provider.id) {
        *existing = provider.clone();
    } else { config.providers.push(provider.clone()); }
    Ok(provider)
}

fn public_settings(cfg: &super::PluginConfig) -> Value {
    json!({
        "magpieEnabled": installed_gateway(cfg).is_some(),
        "nativeDefaultThinking": cfg.agent_config("native").default_thinking,
        "presets": protocols::provider_presets(),
        "providers": cfg.gateway().providers.iter().map(|p| json!({
            "id": p.id,
            "name": p.name,
            "preset": p.preset,
            "protocol": p.protocol.as_str(),
            "url": p.url,
            "hasToken": !p.token.is_empty(),
            "models": p.models,
            "enabled": p.enabled,
        })).collect::<Vec<_>>()
    })
}

#[tauri::command]
pub async fn model_gateway(state: tauri::State<'_, AppState>, action: String, params: Option<Value>) -> Result<Value, String> {
    let params = params.unwrap_or_else(|| json!({}));
    match action.as_str() {
        "settings" => Ok(public_settings(&state.config.read().await.plugins)),
        "catalog" => {
            let cfg = state.config.read().await.plugins.clone();
            let (models, errors) = catalog_report(&state.http, &cfg).await;
            Ok(json!({"models": models, "errors": errors}))
        },
        "usage" => usage_totals(&usage_path(&state)),
        "usage_summary" => {
            let period = params["period"].as_str().unwrap_or("30d");
            usage::usage_summary(&usage_path(&state), period)
        }
        "clear_usage" => {
            usage::clear_records(&usage_path(&state))?;
            usage::usage_summary(&usage_path(&state), "30d")
        }
        "save" | "remove" | "toggle" => {
            let mut current = state.config.write().await;
            let mut next = current.clone();
            if action == "save" {
                let mut cfg = next.plugins.gateway();
                apply(&mut cfg, super::decode(params)?)?;
                next.plugins.set_gateway(cfg);
            } else if action == "toggle" {
                let id = params["id"].as_str().ok_or("缺少提供方 ID")?;
                let enabled = params["enabled"].as_bool().ok_or("缺少启用状态")?;
                let mut cfg = next.plugins.gateway();
                let provider = cfg.providers.iter_mut().find(|p| p.id == id)
                    .ok_or_else(|| format!("提供方 {id} 不存在"))?;
                provider.enabled = enabled;
                next.plugins.set_gateway(cfg);
            } else {
                let id = params["id"].as_str().ok_or("缺少提供方 ID")?;
                let mut cfg = next.plugins.gateway();
                cfg.providers.retain(|p| p.id != id);
                next.plugins.set_gateway(cfg);
            }
            crate::commands::persist_config(&state, &next)?;
            *current = next;
            Ok(public_settings(&current.plugins))
        }
        "test" => {
            let cfg = state.config.read().await.plugins.clone();
            if let Some(reg)=installed_gateway(&cfg) {
                return Err(format!("{} 已接管模型网关",reg.id()));
            }
            let mut config = cfg.gateway();
            let provider = apply(&mut config, super::decode(params)?)?;
            let mut route = Endpoint::native(&provider);
            route.models.clear();
            let started = Instant::now();
            let models = list_endpoint_models(&state.http, &route).await?;
            Ok(json!({
                "models": models,
                "latency_ms": started.elapsed().as_millis() as u64,
            }))
        }
        _ => Err("未知模型网关命令".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    struct Sink;
    impl super::super::DeltaSink for Sink {
        fn emit<'a>(&'a self, _: &'a str, _: &'a str) -> futures_util::future::BoxFuture<'a, ()> {
            Box::pin(async {})
        }
    }

    #[test]
    fn named_routes_preserve_identity_and_keys() {
        let mut cfg = super::super::PluginConfig::default();
        cfg.set_gateway(serde_json::from_value(json!({
            "url":"http://localhost:8080/v1","token":"legacy","models":"same-model"
        })).unwrap());
        assert_eq!(endpoint(&cfg, "direct/same-model").unwrap().token, "legacy");
        { let mut g = cfg.gateway(); apply(&mut g, Patch { id:"other".into(), name:"Other".into(),
            preset: String::new(), protocol: Protocol::Openai,
            url:"http://localhost:9090/v1".into(), token:Some("other-key".into()),
            models:"same-model".into(), enabled: true }).unwrap(); cfg.set_gateway(g); }
        let a = endpoint(&cfg,"direct/same-model").unwrap();
        let b = endpoint(&cfg,"provider/other/same-model").unwrap();
        assert_eq!((a.model_id("direct/same-model"),b.model_id("provider/other/same-model")),("same-model","same-model"));
        assert_eq!((a.base_url.as_str(), b.base_url.as_str()), ("http://localhost:8080/v1","http://localhost:9090/v1"));
        assert_eq!((a.token.as_str(),b.token.as_str()),("legacy","other-key"));
        assert!(endpoint(&cfg,"provider/missing/same-model").is_err());
        assert!(endpoint(&cfg,"same-model").is_err());
        assert!(!public_settings(&cfg).to_string().contains("other-key"));
        let migrated = serde_json::to_value(&cfg.gateway()).unwrap();
        assert!(migrated.get("url").is_none());
        assert_eq!(migrated["providers"].as_array().unwrap().len(),2);
        // URL changes must not carry credentials to a different host.
        let changed = { let mut g = cfg.gateway(); let r = apply(&mut g,Patch{id:"other".into(),name:"Other".into(),
            preset: String::new(), protocol: Protocol::Openai,
            url:"https://example.org/v1".into(),token:None,models:"same-model".into(), enabled: true}).unwrap(); cfg.set_gateway(g); r };
        assert!(changed.token.is_empty());
        // Disabled provider cannot be routed.
        { let mut g = cfg.gateway(); apply(&mut g,Patch{id:"other".into(),name:"Other".into(),
            preset: String::new(), protocol: Protocol::Openai,
            url:"https://example.org/v1".into(),token:None,models:"same-model".into(), enabled: false}).unwrap(); cfg.set_gateway(g); }
        assert!(endpoint(&cfg,"provider/other/same-model").is_err());
    }

    #[tokio::test]
    async fn magpie_takeover_keeps_native_configuration_and_routes_exclusive() {
        async fn provider(key: &'static str, model: &'static str, requests: usize)
            -> (String, tokio::task::JoinHandle<()>) {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = format!("http://{}", listener.local_addr().unwrap());
            let task = tokio::spawn(async move {
                for _ in 0..requests {
                    let (mut stream, _) = listener.accept().await.unwrap();
                    let mut request = Vec::new();
                    let mut buf = [0; 1024];
                    let headers_end = loop {
                        let n = stream.read(&mut buf).await.unwrap();
                        assert!(n > 0);
                        request.extend_from_slice(&buf[..n]);
                        if let Some(end) = request.windows(4).position(|w| w == b"\r\n\r\n") { break end + 4; }
                    };
                    let head = String::from_utf8_lossy(&request[..headers_end]).to_ascii_lowercase();
                    assert!(head.contains(&format!("authorization: bearer {key}")));
                    let body = if head.starts_with("get /v1/models ") {
                        json!({"data":[{"id":model}]})
                    } else {
                        assert!(head.starts_with("post /v1/chat/completions "));
                        let len: usize = head.lines().find_map(|l| l.strip_prefix("content-length: "))
                            .unwrap().parse().unwrap();
                        while request.len() < headers_end + len {
                            let n = stream.read(&mut buf).await.unwrap();
                            assert!(n > 0);
                            request.extend_from_slice(&buf[..n]);
                        }
                        let payload: Value = serde_json::from_slice(&request[headers_end..]).unwrap();
                        assert_eq!(payload["model"], model);
                        assert_eq!(payload["stream_options"]["include_usage"], true);
                        json!({"choices":[{"message":{"reasoning_content":"single JSON","content":"OK"},"finish_reason":"stop"}],
                            "usage":{"prompt_tokens":5,"completion_tokens":2}})
                    }.to_string();
                    let header = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                    stream.write_all(header.as_bytes()).await.unwrap();
                    stream.write_all(body.as_bytes()).await.unwrap();
                }
            });
            (url, task)
        }
        let (native_url, native_server) = provider("native-key", "native-model", 2).await;
        let (magpie_url, magpie_server) = provider("magpie-key", "same-model", 2).await;
        let mut cfg = super::super::PluginConfig::default();
        { let mut g = cfg.gateway(); apply(&mut g, Patch { id:"native-one".into(), name:"Native".into(),
            preset: String::new(), protocol: Protocol::Openai,
            url:native_url.clone(), token:Some("native-key".into()), models:String::new(), enabled: true }).unwrap(); cfg.set_gateway(g); }
        // Install a separate process supplying a gateway descriptor; a source
        // selected by an old checkbox must never remain active after disable.
        let tmp = tempfile::tempdir().unwrap();
        let registry=std::sync::Arc::new(astrism_plugin_host::Registry::default()); cfg.bind_package_registry(&registry);
        let store=astrism_plugin_host::Store{root:tmp.path().join("plugins"),dist:tmp.path().to_owned()};
        let fixture=r#"const readline=require('readline');let settings;
readline.createInterface({input:process.stdin}).on('line',l=>{let r=JSON.parse(l);
if(r.method==='initialize')settings=r.params.settings;
let result=r.method==='gateway.endpoint'?settings:null;
process.stdout.write(JSON.stringify({id:r.id,result})+'\n');});"#;
        let src=json!({"apiVersion":2,"id":"magpie","name":"Test gateway","description":"local fixture","version":"1.0.0","defaultDisabled":true,
          "backend":{"gateway":true,"program":"gateway.cjs","runtime":"node"},"files":{"gateway.cjs":fixture}});
        let registration=|item:&astrism_plugin_host::Installed|{
          let empty:astrism_plugin_host::Host=std::sync::Arc::new(|_,_,_,_,_|Box::pin(async{Err("unexpected callback".into())}));
          astrism_plugin_host::Registration::new(item,&store.root,json!({"url":format!("{magpie_url}/v1"),"token":"magpie-key","name":"Magpie"}),tmp.path().join("config.json"),false,empty)
        };
        let before = serde_json::to_value(&cfg.gateway()).unwrap();
        let http = super::super::http_client();
        let model_ids = |rows: Vec<ModelItem>| rows.into_iter().map(|m| m.id).collect::<Vec<_>>();
        assert_eq!(model_ids(catalogs(&http, &cfg).await.unwrap()), ["provider/native-one/native-model"]);
        store.install_checked(&http,&src.to_string(),None,&registry,&registration).await.unwrap();
        assert!(installed_gateway(&cfg).is_none());
        store.enable_checked("magpie",true,&registry,&registration).await.unwrap();
        let ids = model_ids(catalogs(&http,&cfg).await.unwrap());
        assert_eq!(ids, ["magpie:same-model"]);
        let chosen = &ids[0];
        let route = endpoint(&cfg, chosen).unwrap();
        assert_eq!(route.model_id("magpie/model"), "magpie/model");
        for wire in ["magpie/model", "provider/some/model", "magpie:upstream", "same-model"] {
            assert_eq!(route.model_id(&route.catalog_id(wire)), wire);
        }
        let turn = stream_chat_with_tools(&http, &route, route.model_id(chosen), None,
            vec![json!({"role":"user","content":"hello"})], None, None, &Sink).await.unwrap();
        assert_eq!((turn.content.as_str(),turn.prompt_tokens),("OK",Some(5)));
        assert_eq!(turn.reasoning_content, "single JSON");
        assert!(endpoint(&cfg, "provider/native-one/native-model").is_err());
        assert!(endpoint(&cfg, "direct/legacy").is_err());
        assert_eq!(endpoint(&cfg, "magpie/model").unwrap().token, "magpie-key");
        assert!(!endpoint(&cfg, "magpie/model").unwrap().direct);
        store.enable_checked("magpie",false,&registry,&registration).await.unwrap();
        assert_eq!(model_ids(catalogs(&http, &cfg).await.unwrap()), ["provider/native-one/native-model"]);
        assert_eq!(endpoint(&cfg, "provider/native-one/native-model").unwrap().token, "native-key");
        assert!(endpoint(&cfg, chosen).is_err());
        // CLI can still explicitly choose a raw model at the active sole provider.
        assert_eq!(endpoint(&cfg, "same-model").unwrap().token, "native-key");
        assert_eq!(before, serde_json::to_value(&cfg.gateway()).unwrap());
        native_server.await.unwrap();
        magpie_server.await.unwrap();
    }

    #[tokio::test]
    async fn direct_catalog_stream_and_metering_without_magpie() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut cfg = super::super::PluginConfig::default();
        assert!(installed_gateway(&cfg).is_none());
        assert!(!available(&cfg));
        { let mut g = cfg.gateway(); apply(&mut g, Patch {
            id: "direct".into(), name: "Fixture".into(), preset: String::new(), protocol: Protocol::Openai,
            url: format!("http://{}",listener.local_addr().unwrap()),
            token: Some("fixture-key".into()), models: String::new(), enabled: true,
        }).unwrap(); cfg.set_gateway(g); }
        let route = endpoint(&cfg,"direct/fixture-model").unwrap();
        assert!(route.direct);
        let server = tokio::spawn(async move {
            for i in 0..2 {
                let (mut s, _) = listener.accept().await.unwrap();
                let mut request = Vec::new();
                let mut buf = [0; 2048];
                loop {
                    let n = s.read(&mut buf).await.unwrap();
                    assert!(n > 0);
                    request.extend_from_slice(&buf[..n]);
                    let Some(end) = request.windows(4).position(|x| x == b"\r\n\r\n") else { continue; };
                    let header = String::from_utf8_lossy(&request[..end]);
                    let len = header.lines().find_map(|line| line.to_ascii_lowercase().strip_prefix("content-length:").and_then(|x| x.trim().parse::<usize>().ok())).unwrap_or(0);
                    if request.len() >= end+4+len { break; }
                }
                let req = String::from_utf8(request).unwrap();
                assert!(req.to_ascii_lowercase().contains("authorization: bearer fixture-key"));
                let (typ, body) = if i == 0 {
                    assert!(req.starts_with("GET /v1/models "));
                    ("application/json", r#"{"data":[{"id":"fixture-model","context_length":32000}]}"#)
                } else {
                    assert!(req.starts_with("POST /v1/chat/completions "));
                    let body: Value = serde_json::from_str(req.split_once("\r\n\r\n").unwrap().1).unwrap();
                    assert_eq!(body["model"], "fixture-model");
                    assert_eq!(body["stream_options"]["include_usage"], true);
                    ("text/event-stream", concat!(
                        "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\" 片段一\\n\"}}]}\n\n",
                        "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"\",\"reasoning\":\"片段二 \"}}]}\n\n",
                        "data: {\"choices\":[{\"delta\":{\"content\":\"你好\"},\"finish_reason\":null}]}\n\n",
                        "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
                        "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":12,\"completion_tokens\":3,\"prompt_tokens_details\":{\"cached_tokens\":4}}}\n\n",
                        "data: [DONE]\n\n"))
                };
                let header = format!("HTTP/1.1 200 OK\r\nContent-Type: {typ}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",body.len());
                s.write_all(header.as_bytes()).await.unwrap();
                s.write_all(body.as_bytes()).await.unwrap();
            }
        });
        let http = super::super::http_client();
        let models = catalogs(&http,&cfg).await.unwrap();
        assert_eq!(models[0].id,"direct/fixture-model");
        assert_eq!(selected_context_window(&cfg,&models[0].id),Some(32000));
        let turn = stream_chat_with_tools(&http,&route,route.model_id(&models[0].id),None,
            vec![json!({"role":"user","content":"hello"})],None,None,&Sink).await.unwrap();
        server.await.unwrap();
        assert_eq!(turn.content,"你好");
        assert_eq!(turn.reasoning_content, " 片段一\n片段二 ");
        assert_eq!((turn.prompt_tokens,turn.completion_tokens,turn.cached_tokens),(Some(12),Some(3),Some(4)));
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("usage.jsonl");
        record_usage(&path,&route,&turn).unwrap();
        record_usage(&path,&route,&ChatCompletionTurn { model: "fixture-model".into(), ..Default::default() }).unwrap();
        let stats = usage_totals(&path).unwrap();
        assert_eq!(stats[0]["usage"],json!({"requests":2,"input_reports":1,"output_reports":1,"cache_reports":1,"input":12,"output":3,"cached":4}));
        assert!(!std::fs::read_to_string(&path).unwrap().contains("fixture-key"));

        let summary = usage::usage_summary(&path, "30d").unwrap();
        assert_eq!(summary["calls"], 2);
        assert_eq!(summary["errors"], 0);
        assert_eq!(summary["input_tokens"], 12);
        assert_eq!(summary["output_tokens"], 3);
        assert_eq!(summary["cache_read_tokens"], 4);
        assert_eq!(summary["models"].as_array().unwrap().len(), 1);
        assert_eq!(summary["providers"].as_array().unwrap().len(), 1);
        assert_eq!(summary["series"].as_array().unwrap().len(), 1);
        assert_eq!(summary["recent"].as_array().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn anthropic_and_gemini_protocols_list_and_stream() {
        let anth_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let anth_url = format!("http://{}", anth_listener.local_addr().unwrap());
        let anth_server = tokio::spawn(async move {
            for i in 0..2 {
                let (mut s, _) = anth_listener.accept().await.unwrap();
                let mut req = Vec::new();
                let mut buf = [0; 2048];
                loop {
                    let n = s.read(&mut buf).await.unwrap();
                    req.extend_from_slice(&buf[..n]);
                    let Some(end) = req.windows(4).position(|x| x == b"\r\n\r\n") else { continue; };
                    let head = String::from_utf8_lossy(&req[..end]);
                    let len = head.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").and_then(|x| x.trim().parse::<usize>().ok())).unwrap_or(0);
                    if req.len() >= end + 4 + len { break; }
                }
                let text = String::from_utf8(req).unwrap();
                assert!(text.to_ascii_lowercase().contains("x-api-key: anth-secret"));
                assert!(text.to_ascii_lowercase().contains("anthropic-version: 2023-06-01"));
                let (typ, body) = if i == 0 {
                    assert!(text.starts_with("GET /v1/models "));
                    ("application/json", r#"{"data":[{"id":"claude-sonnet-4-6","display_name":"Claude Sonnet 4.6"}]}"#)
                } else {
                    assert!(text.starts_with("POST /v1/messages "));
                    ("text/event-stream", concat!(
                        "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":100,\"cache_read_input_tokens\":40}}}\n\n",
                        "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"Hello Claude\"}}\n\n",
                        "event: message_delta\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"},\"usage\":{\"output_tokens\":25}}\n\n",
                        "event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n"
                    ))
                };
                let hdr = format!("HTTP/1.1 200 OK\r\nContent-Type: {typ}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                s.write_all(hdr.as_bytes()).await.unwrap();
                s.write_all(body.as_bytes()).await.unwrap();
            }
        });

        let gem_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let gem_url = format!("http://{}", gem_listener.local_addr().unwrap());
        let gem_server = tokio::spawn(async move {
            for i in 0..2 {
                let (mut s, _) = gem_listener.accept().await.unwrap();
                let mut req = Vec::new();
                let mut buf = [0; 2048];
                loop {
                    let n = s.read(&mut buf).await.unwrap();
                    req.extend_from_slice(&buf[..n]);
                    let Some(end) = req.windows(4).position(|x| x == b"\r\n\r\n") else { continue; };
                    let head = String::from_utf8_lossy(&req[..end]);
                    let len = head.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").and_then(|x| x.trim().parse::<usize>().ok())).unwrap_or(0);
                    if req.len() >= end + 4 + len { break; }
                }
                let text = String::from_utf8(req).unwrap();
                assert!(text.to_ascii_lowercase().contains("x-goog-api-key: gem-secret"));
                let (typ, body) = if i == 0 {
                    assert!(text.starts_with("GET /v1beta/models "));
                    ("application/json", r#"{"models":[{"name":"models/gemini-2.5-pro","displayName":"Gemini 2.5 Pro","inputTokenLimit":1048576,"supportedGenerationMethods":["generateContent"]}]}"#)
                } else {
                    assert!(text.starts_with("POST /v1beta/models/gemini-2.5-pro:streamGenerateContent?alt=sse "));
                    ("text/event-stream", concat!(
                        "data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"Hello Gemini\"}]},\"finishReason\":\"STOP\"}],\"usageMetadata\":{\"promptTokenCount\":80,\"candidatesTokenCount\":15,\"cachedContentTokenCount\":20}}\n\n"
                    ))
                };
                let hdr = format!("HTTP/1.1 200 OK\r\nContent-Type: {typ}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                s.write_all(hdr.as_bytes()).await.unwrap();
                s.write_all(body.as_bytes()).await.unwrap();
            }
        });

        let mut cfg = super::super::PluginConfig::default();
        { let mut g = cfg.gateway(); apply(&mut g, Patch {
            id: "anth".into(), name: "Anthropic".into(), preset: "anthropic".into(),
            protocol: Protocol::Anthropic, url: anth_url, token: Some("anth-secret".into()),
            models: String::new(), enabled: true,
        }).unwrap(); cfg.set_gateway(g); }
        { let mut g = cfg.gateway(); apply(&mut g, Patch {
            id: "gem".into(), name: "Gemini".into(), preset: "gemini".into(),
            protocol: Protocol::Gemini, url: gem_url, token: Some("gem-secret".into()),
            models: String::new(), enabled: true,
        }).unwrap(); cfg.set_gateway(g); }

        let http = super::super::http_client();
        let all_models = catalogs(&http, &cfg).await.unwrap();
        assert!(all_models.iter().any(|m| m.id == "provider/anth/claude-sonnet-4-6"));
        assert!(all_models.iter().any(|m| m.id == "provider/gem/gemini-2.5-pro" && m.context_length == Some(1048576)));

        let anth_route = endpoint(&cfg, "provider/anth/claude-sonnet-4-6").unwrap();
        let anth_turn = stream_chat_with_tools(&http, &anth_route, "claude-sonnet-4-6", None,
            vec![json!({"role":"user","content":"hi"})], None, None, &Sink).await.unwrap();
        assert_eq!(anth_turn.content, "Hello Claude");
        assert_eq!((anth_turn.prompt_tokens, anth_turn.cached_tokens, anth_turn.completion_tokens), (Some(140), Some(40), Some(25)));

        let gem_route = endpoint(&cfg, "provider/gem/gemini-2.5-pro").unwrap();
        let gem_turn = stream_chat_with_tools(&http, &gem_route, "gemini-2.5-pro", None,
            vec![json!({"role":"user","content":"hi"})], None, None, &Sink).await.unwrap();
        assert_eq!(gem_turn.content, "Hello Gemini");
        assert_eq!((gem_turn.prompt_tokens, gem_turn.cached_tokens, gem_turn.completion_tokens), (Some(80), Some(20), Some(15)));

        anth_server.await.unwrap();
        gem_server.await.unwrap();
    }
}

impl crate::plugins::PluginConfig {
    pub(crate) fn gateway(&self) -> Config { self.typed("gateway") }
    pub(crate) fn set_gateway(&mut self, v: Config) { self.set_typed("gateway", &v); }
}
