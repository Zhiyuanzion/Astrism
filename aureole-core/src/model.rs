//! Provider HTTP/SSE transport shared by desktop and standalone Aureole.
pub mod protocols;
pub use protocols::Protocol;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use futures_util::future::BoxFuture;

#[derive(Clone)]
pub struct Endpoint {pub base_url:String,pub token:String,pub direct:bool,pub protocol:Protocol,pub models:String,pub id:String,pub name:String}
impl Endpoint {
    pub fn prefix(&self) -> String {
        if self.id == "direct" { "direct/".into() } else { format!("provider/{}/", self.id) }
    }
    // Keep Magpie's own routed IDs intact. Other upstream IDs need a source
    // tag in saved picker selections, just like native-provider IDs.
    pub fn catalog_id(&self, wire: &str) -> String {
        if self.direct { format!("{}{wire}", self.prefix()) }
        else if wire.starts_with(&format!("{}/",self.id)) { wire.into() }
        else { format!("{}:{wire}",self.id) }
    }

    pub fn model_id<'a>(&self, model: &'a str) -> &'a str {
        if self.direct { model.strip_prefix(&self.prefix()).unwrap_or(model) }
        else { model.strip_prefix(&format!("{}:",self.id)).unwrap_or(model) }
    }

    pub fn label(&self) -> &str { &self.name }

    pub fn manual_models(&self) -> Vec<ModelItem> {
        self.models.split([',', '\n']).map(str::trim).filter(|m| !m.is_empty())
            .map(|id| ModelItem { id: id.into(), display_name: id.into(), owned_by: self.name.clone(), ..Default::default() })
            .collect()
    }
}
pub trait DeltaSink: Sync {
    fn request(&self, _payload:&serde_json::Map<String,Value>) {}
    fn require_complete(&self)->bool{false}
    fn user_agent(&self)->String{format!("aureole/{}",env!("CARGO_PKG_VERSION"))}
    fn emit<'a>(&'a self,delta:&'a str,accumulated:&'a str)->BoxFuture<'a,()>;
    fn emit_thinking<'a>(&'a self,_delta:&'a str)->BoxFuture<'a,()>{Box::pin(async {})}
}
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

pub async fn get_json(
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
            .map(|msg| format!(" · {}", service_message(&msg, token.unwrap_or(""))))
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

pub async fn catalog_at(http: &reqwest::Client, url: &str, token: Option<&str>) -> Result<Vec<ModelItem>, String> {
    validate_endpoint(url)?;
    let endpoint = Endpoint { base_url:url.trim_end_matches('/').to_owned(), token:token.unwrap_or_default().into(), direct:false, protocol:Protocol::Openai, models:String::new(), id:String::new(), name:String::new() };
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

pub fn context_window(base: &str, model: &str) -> Option<usize> {
    context_windows().lock().ok()?.get(&(base.trim().trim_end_matches('/').into(), model.trim().into())).copied()
}

/// Best-effort one-time warmup of model context windows per gateway base URL
/// when a session runs before the user opens the model picker.
pub async fn ensure_context_window(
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

pub struct TurnMetrics {
    pub ttft_ms: Option<u64>,
    pub duration_ms: u64,
    pub retried: u32,
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub async fn stream_chat_with_tools(
    http: &reqwest::Client,
    cfg: &Endpoint,
    preferred_model: &str,
    reasoning_effort: Option<&str>,
    messages: Vec<Value>,
    tools: Option<&[Value]>,
    timeout_secs: Option<u64>,
    delta_sink: &dyn DeltaSink,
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

pub fn request_user_agent(sink: &dyn DeltaSink) -> String {sink.user_agent()}

#[allow(clippy::too_many_arguments)]
pub async fn stream_chat_with_tools_metered(
    http: &reqwest::Client,
    cfg: &Endpoint,
    preferred_model: &str,
    reasoning_effort: Option<&str>,
    messages: Vec<Value>,
    tools: Option<&[Value]>,
    timeout_secs: Option<u64>,
    delta_sink: &dyn DeltaSink,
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
    let http = if collaboration { collaboration_http_client() } else { http };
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
            tokio::time::timeout(crate::process_tree::IDLE_LIMIT, req.send()).await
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
                    service_message(&body, &cfg.token)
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
            service_message(&err_msg, &cfg.token)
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
            return Err(format!("模型网关 模型流失败：{}；未自动重试", service_message(error, &cfg.token)));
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



pub fn collaboration_http_client() -> &'static reqwest::Client {
    static CLIENT: std::sync::LazyLock<reqwest::Client> = std::sync::LazyLock::new(|| {
        service_http_builder()
            .connect_timeout(std::time::Duration::from_secs(30))
            .read_timeout(crate::process_tree::IDLE_LIMIT)
            .build()
            .expect("failed to build collaboration HTTP client")
    });
    &CLIENT
}

pub fn http_client() -> reqwest::Client {
    service_http_builder()
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .expect("failed to build plugin HTTP client")
}

fn service_http_builder() -> reqwest::ClientBuilder {
    // A 307/308 can replay the entire JSON-RPC body (including its secret).
    // Follow redirects only within the service the user configured.
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() < 10
                && attempt
                    .previous()
                    .first()
                    .is_some_and(|first| first.origin() == attempt.url().origin())
            {
                attempt.follow()
            } else {
                attempt.stop()
            }
        }))
}

pub fn service_message(message: &str, secret: &str) -> String {
    let secret = secret.trim();
    let clean = if secret.is_empty() {
        message.to_string()
    } else {
        message.replace(secret, "[已隐藏]")
    };
    clean.chars().take(480).collect()
}

pub fn validate_endpoint(url: &str) -> Result<(), String> {
    if let Ok(parsed) = url::Url::parse(url) {
        if matches!(parsed.scheme(), "http" | "https")
            && parsed.has_host()
            && parsed.username().is_empty()
            && parsed.password().is_none()
        {
            return Ok(());
        }
    }
    Err("服务地址应为 http 或 https 地址，请在密钥字段中填写认证信息".to_string())
}
