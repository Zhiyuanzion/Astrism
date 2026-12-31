//! Spark: experimental next-message input prediction built-in plugin
//! (evolved from Composer Predictions with Efficient / Boost 2-tier context modes).
//!
//! Design invariants:
//! - Disabled by default; requires explicit user opt-in after risk warning.
//! - Global tier `mode`:
//!   - `"efficient"` (default): feeds Lumen project state summary + complete user inputs
//!     + final assistant execution results (stripping intermediate tool-call traces,
//!     thinking blocks, and process noise), using a user-selected gateway model
//!     without forking CLI sessions.
//!   - `"boost"`: preserves full-context strategies (Codex native setting takeover,
//!     Claude session fork, AGY side query, Aureole actual model context).
//!     Agents without a full-context API use Efficient instead.
//! - Per-agent granular enable/disable switches (`agent_policies`).
//! - Takes over Codex's `~/.codex/config.toml` `[desktop] composer-predictions-enabled`
//!   setting while enabled, and cleanly restores the prior value on disable.

use crate::commands::{persist_config, write_atomic};
use crate::models::AppState;
use crate::plugins::{decode, DeltaSink, Plugin, PluginConfig};
use futures_util::future::BoxFuture;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex};
use std::time::Instant;
use tokio::sync::watch;

pub const PLUGIN_ID: &str = "spark";
pub const MODE_EFFICIENT: &str = "efficient";
pub const MODE_BOOST: &str = "boost";
const LUMEN_CONTEXT_MAX_CHARS: usize = 1600;

static INFLIGHT: LazyLock<Mutex<HashMap<String, watch::Sender<bool>>>> =
    LazyLock::new(Mutex::default);

/// Actual logical model request plus completed native reply, retained only
/// until the isolated background prediction consumes it. Not persisted.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct BoostContext {
    pub model: String,
    pub thinking: Option<String>,
    pub messages: Vec<Value>,
    pub tools: Vec<Value>,
}

static NATIVE_CONTEXT: LazyLock<Mutex<HashMap<String, BoostContext>>> =
    LazyLock::new(Mutex::default);

pub(crate) fn native_boost_enabled(cfg: &PluginConfig) -> bool {
    is_agent_enabled(cfg, "native") && normalize_mode(&cfg.spark.mode) == MODE_BOOST
}

pub(crate) fn remember_native_context(session: &str, context: BoostContext) {
    NATIVE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner()).insert(session.to_owned(), context);
}

fn take_native_context(session: &str) -> Option<BoostContext> {
    NATIVE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner()).remove(session)
}

pub(crate) fn discard_native_context(session: &str) {
    let _ = take_native_context(session);
}



fn default_mode() -> String {
    MODE_EFFICIENT.to_string()
}

fn default_timeout_secs() -> u64 {
    30
}

fn default_agent_policies() -> BTreeMap<String, bool> {
    crate::plugins::agents::ALL_SPECS
        .iter()
        .map(|spec| (spec.agent_key.to_string(), false))
        .collect()
}

pub fn normalize_mode(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        MODE_BOOST => MODE_BOOST,
        _ => MODE_EFFICIENT,
    }
}

pub fn parse_mode(raw: &str) -> Result<String, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        MODE_EFFICIENT => Ok(MODE_EFFICIENT.to_string()),
        MODE_BOOST => Ok(MODE_BOOST.to_string()),
        _ => Err("mode 必须为 efficient 或 boost".to_string()),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Config {
    /// Global default tier: `"efficient"` (default) or `"boost"`.
    #[serde(default = "default_mode")]
    pub mode: String,
    /// Explicit gateway model for the lightweight prediction path only.
    #[serde(default)]
    pub efficient_model: String,
    #[serde(default)]
    pub takeover_codex: bool,
    #[serde(default = "default_timeout_secs")]
    pub timeout_secs: u64,
    #[serde(default = "default_agent_policies")]
    pub agent_policies: BTreeMap<String, bool>,
    /// Snapshot of `~/.codex/config.toml`'s `[desktop] composer-predictions-enabled`
    /// prior to takeover: `"true"`, `"false"`, or `"absent"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codex_original_setting: Option<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            mode: default_mode(),
            efficient_model: String::new(),
            takeover_codex: false,
            timeout_secs: default_timeout_secs(),
            agent_policies: default_agent_policies(),
            codex_original_setting: None,
        }
    }
}

/// Core instruction appended as the single trailing user message on top of the
/// conversation prefix.
pub const PREDICTION_PROMPT_BASE: &str = concat!(
    "Based strictly on the conversation above, predict the single most likely complete next message ",
    "the user will send next.\n",
    "Rules:\n",
    "- Match the user's language, phrasing style, and conciseness.\n",
    "- Predict a complete, immediately actionable follow-up message (typically 1 short sentence, under 25 words / 60 Chinese characters).\n",
    "- Do NOT call any tools, do NOT explain your reasoning, and do NOT wrap the response in prose.\n",
    "- If the task appears complete or there is no clear next user message, return null for prediction."
);

pub fn prediction_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "prediction": {
                "type": ["string", "null"],
                "description": "The single most likely complete next user message, or null if no strong prediction exists."
            }
        },
        "required": ["prediction"],
        "additionalProperties": false
    })
}

/// Assemble the trailing prompt with the exact JSON schema suffix.
pub fn build_prediction_prompt() -> String {
    let schema = serde_json::to_string(&prediction_schema()).unwrap_or_default();
    format!("{PREDICTION_PROMPT_BASE}\n\nReturn only JSON matching this schema: {schema}.")
}

/// Strip intermediate XML reasoning / tool-call blocks and process-noise lines
/// from an assistant reply while keeping the final execution result intact.
pub fn strip_assistant_noise(raw: &str) -> String {
    const BLOCK_TAGS: &[&str] = &[
        "thinking",
        "think",
        "thought",
        "tool_call",
        "tool_use",
        "tool_result",
        "function_calls",
        "function_call",
        "function_result",
        "tool_code",
    ];
    let mut text = raw.to_string();
    for tag in BLOCK_TAGS {
        text = strip_xml_block(&text, tag);
    }

    let mut out_lines: Vec<String> = Vec::new();
    let mut in_fence = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("```") {
            in_fence = !in_fence;
            out_lines.push(line.to_string());
            continue;
        }
        if !in_fence && is_process_noise_line(trimmed) {
            continue;
        }
        out_lines.push(line.to_string());
    }

    collapse_blank_lines(&out_lines.join("\n"))
}

fn strip_xml_block(input: &str, tag: &str) -> String {
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let lower = input.to_ascii_lowercase();
    let mut result = String::with_capacity(input.len());
    let mut cursor = 0;

    while let Some(rel_start) = lower[cursor..].find(&open) {
        let start = cursor + rel_start;
        let after_name = start + open.len();
        let next_ch = lower[after_name..].chars().next();
        let is_valid_open = matches!(next_ch, Some('>' | ' ' | '\t' | '\n' | '\r' | '/'));
        if !is_valid_open {
            result.push_str(&input[cursor..after_name]);
            cursor = after_name;
            continue;
        }
        let Some(rel_gt) = lower[after_name..].find('>') else {
            // Unclosed opening tag: drop from tag start to end.
            result.push_str(&input[cursor..start]);
            return result;
        };
        let open_end = after_name + rel_gt + 1;
        let is_self_closing = input[after_name..after_name + rel_gt].trim_end().ends_with('/');
        result.push_str(&input[cursor..start]);
        if is_self_closing {
            cursor = open_end;
            continue;
        }
        if let Some(rel_close) = lower[open_end..].find(&close) {
            cursor = open_end + rel_close + close.len();
        } else {
            // Unclosed block tag: drop trailing reasoning/tool payload.
            return result;
        }
    }
    result.push_str(&input[cursor..]);
    result
}

fn is_process_noise_line(trimmed: &str) -> bool {
    if trimmed.is_empty() {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    const NOISE_PREFIXES: &[&str] = &[
        "[tool ",
        "[tool]",
        "[tool:",
        "[tool_call",
        "[tool_result",
        "[thinking",
        "tool call:",
        "tool result:",
        "calling tool:",
        "running tool:",
        "executing tool:",
        "invoking tool:",
        "thought:",
        "thinking:",
    ];
    if NOISE_PREFIXES.iter().any(|p| lower.starts_with(p)) {
        return true;
    }
    const NOISE_CN_PREFIXES: &[&str] = &[
        "【工具调用】",
        "【工具结果】",
        "【思考过程】",
        "正在调用工具：",
        "正在调用工具:",
        "工具调用：",
        "工具调用:",
        "工具结果：",
        "工具结果:",
    ];
    NOISE_CN_PREFIXES.iter().any(|p| trimmed.starts_with(p))
}

fn collapse_blank_lines(input: &str) -> String {
    let mut lines: Vec<&str> = Vec::new();
    let mut blank_run = 0usize;
    for line in input.lines() {
        if line.trim().is_empty() {
            blank_run += 1;
            if blank_run <= 1 && !lines.is_empty() {
                lines.push("");
            }
        } else {
            blank_run = 0;
            lines.push(line.trim_end());
        }
    }
    while lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    lines.join("\n").trim().to_string()
}

/// Build chat messages for Spark **Efficient** mode:
/// - Compact Lumen project state summary (if available) as a system block.
/// - Complete user inputs preserved verbatim.
/// - Final assistant execution results with thinking/tool-call traces and process noise stripped.
/// - Trailing prediction prompt.
pub fn build_efficient_messages(
    lumen_context: Option<&str>,
    recent_turns: &[(String, String)],
) -> Vec<Value> {
    let mut messages: Vec<Value> = Vec::new();
    if let Some(ctx) = lumen_context.map(str::trim).filter(|s| !s.is_empty()) {
        messages.push(json!({
            "role": "system",
            "content": format!("Project state summary (Lumen):\n{ctx}"),
        }));
    }
    for (user_input, assistant_result) in recent_turns {
        let user_text = user_input.trim();
        if !user_text.is_empty() {
            messages.push(json!({
                "role": "user",
                "content": user_text,
            }));
        }
        let cleaned_assistant = strip_assistant_noise(assistant_result);
        if !cleaned_assistant.is_empty() {
            messages.push(json!({
                "role": "assistant",
                "content": cleaned_assistant,
            }));
        }
    }
    messages.push(json!({
        "role": "user",
        "content": build_prediction_prompt(),
    }));
    messages
}

/// Convert a flat list of visible messages into `(complete_user_input, final_assistant_result)`
/// turn pairs for Efficient mode. When multiple assistant messages follow a user turn,
/// prefer the last one that remains non-empty after stripping process/tool noise.
fn pair_recent_turns(recent_messages: &[RecentMessage]) -> Vec<(String, String)> {
    let mut turns: Vec<(String, String)> = Vec::new();
    let mut pending_user: Option<String> = None;
    let mut last_assistant: Option<String> = None;

    let flush = |turns: &mut Vec<(String, String)>,
                 user: &mut Option<String>,
                 assistant: &mut Option<String>| {
        if user.is_some() || assistant.is_some() {
            turns.push((
                user.take().unwrap_or_default(),
                assistant.take().unwrap_or_default(),
            ));
        }
    };

    for msg in recent_messages {
        let text = msg.content.trim();
        if text.is_empty() {
            continue;
        }
        match msg.role.trim() {
            "assistant" => {
                let cleaned = strip_assistant_noise(text);
                if !cleaned.is_empty() {
                    last_assistant = Some(cleaned);
                } else if last_assistant.is_none() {
                    last_assistant = Some(text.to_string());
                }
            }
            _ => {
                flush(&mut turns, &mut pending_user, &mut last_assistant);
                pending_user = Some(text.to_string());
            }
        }
    }
    flush(&mut turns, &mut pending_user, &mut last_assistant);
    turns
}

/// Parse a structured JSON prediction response (or `NO_PREDICTION` sentinel).
pub fn parse_prediction_response(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("NO_PREDICTION") {
        return None;
    }
    let candidate = strip_code_fence(trimmed);
    if let Ok(val) = serde_json::from_str::<Value>(candidate) {
        return extract_prediction_value(&val);
    }
    if let (Some(start), Some(end)) = (candidate.find('{'), candidate.rfind('}')) {
        if start < end {
            if let Ok(val) = serde_json::from_str::<Value>(&candidate[start..=end]) {
                return extract_prediction_value(&val);
            }
        }
    }
    None
}

fn strip_code_fence(s: &str) -> &str {
    let t = s.trim();
    if let Some(rest) = t.strip_prefix("```") {
        let after_lang = rest.find('\n').map(|idx| &rest[idx + 1..]).unwrap_or(rest);
        if let Some(body) = after_lang.strip_suffix("```") {
            return body.trim();
        }
        return after_lang.trim();
    }
    t
}

fn extract_prediction_value(val: &Value) -> Option<String> {
    let text = val
        .get("prediction")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| {
            !s.is_empty()
                && !s.eq_ignore_ascii_case("NO_PREDICTION")
                && !s.eq_ignore_ascii_case("null")
        })?;
    let single_line = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if single_line.is_empty() || single_line.chars().count() > 240 {
        return None;
    }
    Some(single_line)
}

fn canonical_agent_key(agent: &str) -> String {
    crate::plugins::agents::canonical_key(agent)
        .map(str::to_string)
        .unwrap_or_else(|| agent.trim().to_ascii_lowercase())
}

pub fn is_agent_enabled(cfg: &PluginConfig, agent: &str) -> bool {
    if cfg.is_plugin_disabled(PLUGIN_ID) {
        return false;
    }
    let key = canonical_agent_key(agent);
    if key == "codex" {
        return false;
    }
    cfg.spark.agent_policies.get(&key).copied().unwrap_or(false)
}

fn strategy_for_agent(agent: &str, mode: &str) -> (&'static str, &'static str) {
    if agent == "codex" {
        return (
            "codex-native-disabled",
            "已禁用 Spark，直接使用 Codex 原生输入预测（不改写 ~/.codex/config.toml）",
        );
    }
    match normalize_mode(mode) {
        MODE_BOOST => match agent {
            "claude" => (
                "claude-fork-session",
                "Boost · 原生 --resume --fork-session 临时分支（完整上下文、MCP 工具与系统提示词前缀）",
            ),
            "native" => ("native-context", "Boost · Aureole 原模型请求 + 最终回复"),
            "agy" => ("agy-side-query", "Boost · 原生旁聊（可用时）"),
            _ => ("efficient-lumen", "当前 Agent 无完整上下文接口 · Efficient"),
        },
        _ => (
            "efficient-lumen",
            "Efficient · Lumen + 精简结果（指定模型）",
        ),
    }
}

/// Update or remove `composer-predictions-enabled` under `[desktop]` in a Codex
/// `config.toml` string while preserving all other sections, keys, and comments.
/// Returns `(updated_toml, previous_value)`.
pub fn upsert_desktop_composer_predictions(
    content: &str,
    desired: Option<bool>,
) -> Result<(String, Option<bool>), String> {
    use toml_edit::{DocumentMut, Item, Table};
    const KEY: &str = "composer-predictions-enabled";
    let mut doc = content
        .parse::<DocumentMut>()
        .map_err(|e| format!("Codex config.toml 解析失败，已保留原文件：{}", e.message()))?;
    if !doc.contains_key("desktop") && desired.is_none() {
        return Ok((content.into(), None));
    }
    let desktop = doc
        .entry("desktop")
        .or_insert(Item::Table(Table::new()))
        .as_table_like_mut()
        .ok_or("Codex desktop 必须为 TOML 表")?;
    let prev = desktop
        .get(KEY)
        .map(|v| v.as_bool().ok_or("Codex 输入预测设置必须为布尔值"))
        .transpose()?;
    if prev == desired {
        return Ok((content.into(), prev));
    }
    if let Some(flag) = desired {
        let mut value = toml_edit::Value::from(flag);
        if let Some(old) = desktop.get(KEY).and_then(Item::as_value) {
            *value.decor_mut() = old.decor().clone();
        }
        desktop.insert(KEY, Item::Value(value));
    } else {
        desktop.remove(KEY);
    }
    let mut out = doc.to_string();
    if content.contains("\r\n") {
        out = out.replace("\r\n", "\n").replace('\n', "\r\n");
    }
    Ok((out, prev))
}

fn codex_config_file() -> Option<PathBuf> {
    crate::commands::agents::codex::home().map(|dir| dir.join("config.toml"))
}

fn read_codex_setting_status(cfg: &PluginConfig) -> Value {
    let path = codex_config_file();
    let exists = path.as_ref().is_some_and(|p| p.is_file());
    let current_value = path
        .as_ref()
        .filter(|p| p.is_file())
        .and_then(|p| fs::read_to_string(p).ok())
        .and_then(|content| upsert_desktop_composer_predictions(&content, None).ok()?.1);
    let plugin_enabled = !cfg.is_plugin_disabled(PLUGIN_ID);
    let taking_over = plugin_enabled && cfg.spark.takeover_codex;
    let desired = taking_over.then(|| cfg.spark.agent_policies.get("codex").copied().unwrap_or(false));
    json!({
        "config_path": path.as_ref().map(|p| p.to_string_lossy().into_owned()),
        "config_exists": exists,
        "taking_over": taking_over,
        "current_value": current_value,
        "desired_value": desired,
        "original_setting": cfg.spark.codex_original_setting,
        "in_sync": desired.map(|d| current_value == Some(d)).unwrap_or(true),
    })
}

/// Synchronize `~/.codex/config.toml`'s `[desktop] composer-predictions-enabled`
/// when taking over Codex, or restore the original setting when releasing takeover.
pub(crate) fn sync_codex_takeover(cfg: &mut PluginConfig) -> Result<(), String> {
    let Some(path) = codex_config_file() else {
        return Ok(());
    };
    let plugin_enabled = !cfg.is_plugin_disabled(PLUGIN_ID);
    let should_takeover = plugin_enabled && cfg.spark.takeover_codex;

    if should_takeover {
        let desired = cfg.spark.agent_policies.get("codex").copied().unwrap_or(false);
        let existing = if path.is_file() {
            fs::read_to_string(&path).map_err(|e| format!("读取 Codex config.toml 失败：{e}"))?
        } else {
            String::new()
        };
        let (updated, prev) = upsert_desktop_composer_predictions(&existing, Some(desired))?;
        if cfg.spark.codex_original_setting.is_none() {
            cfg.spark.codex_original_setting = Some(match prev {
                Some(true) => "true".to_string(),
                Some(false) => "false".to_string(),
                None => "absent".to_string(),
            });
        }
        if updated != existing || !path.is_file() {
            if let Some(parent) = path.parent() {
                let _ = fs::create_dir_all(parent);
            }
            write_atomic(&path, updated.as_bytes())
                .map_err(|e| format!("写入 Codex config.toml 失败：{e}"))?;
        }
    } else if let Some(orig) = cfg.spark.codex_original_setting.take() {
        if path.is_file() {
            let existing = fs::read_to_string(&path)
                .map_err(|e| format!("读取 Codex config.toml 失败：{e}"))?;
            let restore = match orig.as_str() {
                "true" => Some(true),
                "false" => Some(false),
                _ => None,
            };
            let (updated, _) = upsert_desktop_composer_predictions(&existing, restore)?;
            if updated != existing {
                write_atomic(&path, updated.as_bytes())
                    .map_err(|e| format!("恢复 Codex config.toml 失败：{e}"))?;
            }
        }
    }
    Ok(())
}

fn cancel_session_inflight(session_id: &str) {
    discard_native_context(session_id);
    if let Ok(mut map) = INFLIGHT.lock() {
        if let Some(tx) = map.remove(session_id) {
            let _ = tx.send(true);
        }
    }
}

fn register_session_inflight(session_id: &str) -> watch::Receiver<bool> {
    let (tx, rx) = watch::channel(false);
    if let Ok(mut map) = INFLIGHT.lock() {
        if let Some(prev) = map.insert(session_id.to_string(), tx) {
            let _ = prev.send(true);
        }
    }
    rx
}

fn clear_all_inflight() {
    NATIVE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner()).clear();
    if let Ok(mut map) = INFLIGHT.lock() {
        for (_, tx) in map.drain() {
            let _ = tx.send(true);
        }
    }
}

struct NoopSink;
impl DeltaSink for NoopSink {
    fn source(&self) -> (&'static str, Option<&str>) { ("spark", None) }
    fn emit<'a>(&'a self, _delta: &'a str, _accumulated: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }
}

struct SampleGuard<'a> {
    id: &'a str,
    owner: watch::Receiver<bool>,
}

impl Drop for SampleGuard<'_> {
    fn drop(&mut self) {
        finish_sample(self.id, &self.owner);
    }
}

fn finish_sample(id: &str, owner: &watch::Receiver<bool>) -> bool {
    let Ok(mut map) = INFLIGHT.lock() else {
        return false;
    };
    if map
        .get(id)
        .is_some_and(|tx| tx.subscribe().same_channel(owner))
    {
        map.remove(id);
        return true;
    }
    false
}

fn build_state_payload(cfg: &PluginConfig) -> Value {
    let c = &cfg.spark;
    let mode = normalize_mode(&c.mode);
    let agents: Vec<Value> = crate::plugins::agents::ALL_SPECS
        .iter()
        .map(|spec| {
            let enabled = c.agent_policies.get(spec.agent_key).copied().unwrap_or(false);
            let (strategy_id, strategy_desc) = strategy_for_agent(spec.agent_key, mode);
            json!({
                "key": spec.agent_key,
                "name": spec.full_name,
                "enabled": enabled,
                "takeover": spec.agent_key == "codex" && c.takeover_codex,
                "strategy_id": strategy_id,
                "strategy_desc": strategy_desc,
                "model_policy": if strategy_id == "efficient-lumen" {
                    if c.efficient_model.is_empty() { "未选择模型" } else { c.efficient_model.as_str() }
                } else if spec.agent_key == "codex" { "Codex 原生" }
                else { "沿用当前会话模型" },
                "agent_plugin_disabled": cfg.is_agent_plugin_disabled(spec.agent_key),
            })
        })
        .collect();
    json!({
        "mode": mode,
        "efficient_model": c.efficient_model,
        "takeover_codex": c.takeover_codex,
        "timeout_secs": c.timeout_secs,
        "agent_policies": c.agent_policies,
        "agents": agents,
        "codex_takeover": read_codex_setting_status(cfg),
        "prompt_preview": build_prediction_prompt(),
        "cache_entries": 0,
    })
}

fn settings_value(cfg: &PluginConfig) -> Value {
    let c = &cfg.spark;
    let mut map = serde_json::Map::new();
    map.insert("mode".to_string(), json!(normalize_mode(&c.mode)));
    map.insert("efficient_model".into(), json!(c.efficient_model));
    map.insert("takeover_codex".to_string(), json!(c.takeover_codex));
    for spec in crate::plugins::agents::ALL_SPECS {
        let enabled = c
            .agent_policies
            .get(spec.agent_key)
            .copied()
            .unwrap_or(false);
        map.insert(format!("agent_{}", spec.agent_key), json!(enabled));
    }
    map.insert("timeout_secs".to_string(), json!(c.timeout_secs));
    Value::Object(map)
}

fn parse_bool_field(v: &Value) -> Option<bool> {
    if let Some(b) = v.as_bool() {
        return Some(b);
    }
    match v
        .as_str()
        .map(str::trim)
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("true" | "1" | "yes" | "on") => Some(true),
        Some("false" | "0" | "no" | "off") => Some(false),
        _ => None,
    }
}

fn configure_patch(cfg: &mut PluginConfig, patch: Value) -> Result<(), String> {
    let obj = patch.as_object().ok_or_else(|| "插件设置格式不正确".to_string())?;
    let mut next = cfg.spark.clone();
    for (k, v) in obj {
        match k.as_str() {
            "mode" => {
                let raw = v.as_str().ok_or_else(|| "mode 必须为 efficient 或 boost".to_string())?;
                next.mode = parse_mode(raw)?;
            }
            "efficient_model" => {
                next.efficient_model = v.as_str().ok_or("Efficient 模型必须为文本")?.trim().to_owned();
            }
            "takeover_codex" => {
                next.takeover_codex = parse_bool_field(v).ok_or_else(|| "takeover_codex 必须为 true 或 false".to_string())?;
            }
            "timeout_secs" => {
                let secs = v
                    .as_u64()
                    .or_else(|| v.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
                    .ok_or_else(|| "timeout_secs 必须为整数".to_string())?;
                if !(5..=90).contains(&secs) {
                    return Err(format!("timeout_secs 必须在 5 到 90 秒之间（收到 {secs}）"));
                }
                next.timeout_secs = secs;
            }
            "agent_policies" => {
                let map = v.as_object().ok_or_else(|| "agent_policies 必须是对象".to_string())?;
                for (agent, value) in map {
                    let enabled = parse_bool_field(value)
                        .ok_or_else(|| format!("agent_policies.{agent} 必须为 true 或 false"))?;
                    let canon = canonical_agent_key(agent);
                    if canon.trim().is_empty() {
                        return Err("agent_policies 中存在空的 Agent 名称".to_string());
                    }
                    next.agent_policies.insert(canon, enabled);
                }
            }
            _ if k.starts_with("agent_") => {
                let raw_agent = k.trim_start_matches("agent_");
                if raw_agent.trim().is_empty() {
                    return Err(format!("Spark 不支持设置项 {k}"));
                }
                let enabled = parse_bool_field(v).ok_or_else(|| format!("{k} 必须为 true 或 false"))?;
                let canon = canonical_agent_key(raw_agent);
                next.agent_policies.insert(canon, enabled);
            }
            _ => return Err(format!("Spark 不支持设置项 {k}")),
        }
    }
    cfg.spark = next;
    Ok(())
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct PredictParams {
    session_id: String,
    agent: String,
    agent_session_id: Option<String>,
    cwd: Option<String>,
    model: Option<String>,
    thinking: Option<String>,
    approval_mode: Option<String>,
    /// Optional per-request tier override (`"efficient"` or `"boost"`).
    mode: Option<String>,
    /// Optional pre-rendered Lumen context summary; when absent and `cwd` is set,
    /// Spark reads Lumen via `crate::plugins::lumen::format_prompt_context`.
    lumen_context: Option<String>,
    recent_messages: Vec<RecentMessage>,
}

#[derive(Debug, Clone, Deserialize)]
struct RecentMessage {
    role: String,
    content: String,
}

async fn run_predict(
    state: &AppState,
    cfg: &PluginConfig,
    params: PredictParams,
) -> Result<Value, String> {
    let started = Instant::now();
    let agent = canonical_agent_key(&params.agent);
    if agent.is_empty() || params.session_id.trim().is_empty() {
        return Ok(
            json!({ "prediction": Value::Null, "skipped": true, "reason": "missing_session" }),
        );
    }
    if agent == "codex" {
        return Ok(json!({
            "prediction": Value::Null,
            "skipped": true,
            "reason": "codex_native_managed",
        }));
    }
    if !is_agent_enabled(cfg, &agent) {
        return Ok(
            json!({ "prediction": Value::Null, "skipped": true, "reason": "agent_disabled" }),
        );
    }

    let mode = match params.mode.as_deref() {
        Some(raw) if !raw.trim().is_empty() => normalize_mode(raw),
        _ => normalize_mode(&cfg.spark.mode),
    };

    let cancel_rx = register_session_inflight(params.session_id.trim());
    let guard = SampleGuard {
        id: params.session_id.trim(),
        owner: cancel_rx.clone(),
    };
    let timeout_secs = cfg.spark.timeout_secs.clamp(5, 90);
    let prompt = build_prediction_prompt();

    let (plugin_cfg, static_sys_prompt, session_from_store) = {
        let app_cfg = state.config.read().await;
        let sessions = state.agent_sessions.read().await;
        let found = sessions.iter().find(|s| s.id == params.session_id).cloned();
        (
            app_cfg.plugins.agent_config(&agent),
            crate::agent_hooks::build_static_system_prompt(&app_cfg.plugins, state.mcp.is_some()),
            found,
        )
    };

    let mut session =
        session_from_store.unwrap_or_else(|| crate::commands::herdr::AgentChatSession {
            id: params.session_id.clone(),
            agent: agent.clone(),
            cwd: params.cwd.clone().unwrap_or_default(),
            agent_session_id: params.agent_session_id.clone(),
            model: params.model.clone(),
            thinking: params.thinking.clone(),
            ..Default::default()
        });
    if session.agent_session_id.is_none() && params.agent_session_id.is_some() {
        session.agent_session_id = params.agent_session_id.clone();
    }
    if session.cwd.trim().is_empty() {
        if let Some(ref cwd) = params.cwd {
            session.cwd = cwd.clone();
        }
    }

    let main_model = params
        .model
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            session
                .model
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
        });

    if *cancel_rx.borrow() {
        return Ok(json!({"prediction":null,"cancelled":true}));
    }
    if canonical_agent_key(&session.agent) != agent {
        return Err("预测目标与会话 Agent 不一致".into());
    }

    let acp_bound = session.transport.as_deref() == Some(crate::commands::herdr::ACP_TRANSPORT);
    let prior = take_native_context(&params.session_id);
    let native_context = prior.filter(|_| agent == "native" && mode == MODE_BOOST);
    let forkable = !acp_bound && session.agent_session_id.as_deref()
        .is_some_and(|s| !s.trim().is_empty() && !s.starts_with("hub-"));
    let (actual_mode, strategy_id) = if native_context.is_some() {
        (MODE_BOOST, "native-context")
    } else if mode == MODE_BOOST && forkable && agent == "agy" {
        (MODE_BOOST, "agy-side-query")
    } else if mode == MODE_BOOST && forkable && agent == "claude" {
        (MODE_BOOST, "claude-fork-session")
    } else {
        (MODE_EFFICIENT, "efficient-lumen")
    };
    let prediction_model = selected_prediction_model(&cfg.spark, actual_mode,
        native_context.as_ref(), main_model).map(str::to_owned);
    if actual_mode == MODE_EFFICIENT && prediction_model.is_none() {
        return Ok(json!({"prediction":null,"skipped":true,"reason":"efficient_model_unconfigured",
            "mode":actual_mode,"requested_mode":mode,"strategy":strategy_id}));
    }
    let mut sample_usage = None;
    let raw_result = if let Some(context) = native_context {
        run_native_boost_sample(state, context, &prompt, timeout_secs, cancel_rx).await.map(|turn| {
            sample_usage = Some((turn.prompt_tokens, turn.cached_tokens));
            turn.content
        })
    } else if strategy_id == "agy-side-query" {
        run_agy_btw_sample(&session, &prompt, main_model, timeout_secs, cancel_rx).await
    } else if strategy_id == "claude-fork-session" {
        crate::commands::approvals::claude_sample(
            &session, &prompt, main_model,
            params.thinking.as_deref().or(session.thinking.as_deref()),
            params.approval_mode.as_deref(), &plugin_cfg, state.mcp.as_deref(),
            static_sys_prompt.as_deref(), timeout_secs, cancel_rx,
        ).await
    } else {
        let explicit_lumen = params
            .lumen_context
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let lumen_context = if explicit_lumen.is_some() {
            explicit_lumen
        } else {
            let effective_cwd = params
                .cwd
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .or_else(|| {
                    let s = session.cwd.trim();
                    (!s.is_empty()).then_some(s)
                });
            effective_cwd
                .map(|cwd| {
                    crate::plugins::lumen::format_prompt_context(
                        &state.config_path,
                        cwd,
                        LUMEN_CONTEXT_MAX_CHARS,
                    )
                })
                .filter(|s| !s.trim().is_empty())
        };
        let turns = pair_recent_turns(&params.recent_messages);
        let messages = build_efficient_messages(lumen_context.as_deref(), &turns);
        run_efficient_sample(
            state,
            &agent,
            prediction_model.as_deref().unwrap_or_default(),
            messages,
            timeout_secs,
            cancel_rx,
        )
        .await.map(|turn| {
            sample_usage = Some((turn.prompt_tokens, turn.cached_tokens));
            turn.content
        })
    };

    if !finish_sample(guard.id, &guard.owner) {
        return Ok(json!({"prediction":null, "cancelled":true}));
    }

    match raw_result {
        Ok(raw_text) => {
            let prediction = parse_prediction_response(&raw_text);
            Ok(json!({
                "prediction": prediction,
                "agent": agent,
                "mode": actual_mode,
                "requested_mode": mode,
                "model": prediction_model,
                "strategy": strategy_id,
                "cached": sample_usage.and_then(|(_, cached)| cached).map(|n| n > 0),
                "input_tokens": sample_usage.and_then(|(input, _)| input),
                "cached_tokens": sample_usage.and_then(|(_, cached)| cached),
                "elapsed_ms": started.elapsed().as_millis() as u64,
            }))
        }
        Err(err) => {
            if err == "预测已取消" {
                return Ok(json!({
                    "prediction": Value::Null,
                    "cancelled": true,
                    "agent": agent,
                    "mode": actual_mode,
                    "requested_mode": mode,
                    "model": prediction_model,
                    "elapsed_ms": started.elapsed().as_millis() as u64,
                }));
            }
            Ok(json!({
                "prediction": Value::Null,
                "error": err,
                "agent": agent,
                "mode": actual_mode,
                "requested_mode": mode,
                "model": prediction_model,
                "strategy": strategy_id,
                "cached": false,
                "elapsed_ms": started.elapsed().as_millis() as u64,
            }))
        }
    }
}

/// Antigravity native `/btw` side-question prediction: runs directly against the
/// active Antigravity conversation and model without polluting the main thread.
async fn run_agy_btw_sample(
    session: &crate::commands::herdr::AgentChatSession,
    prompt: &str,
    main_model: Option<&str>,
    timeout_secs: u64,
    mut cancel_rx: watch::Receiver<bool>,
) -> Result<String, String> {
    use crate::commands::agents::{agy::Agy, AgentAdapter};
    let bin = crate::commands::agents::agy::resolve_agy_binary();
    let mut cmd = tokio::process::Command::new(&bin);
    #[cfg(windows)]
    cmd.creation_flags(0x08000000);
    cmd.arg("--output-format").arg("stream-json");
    if let Some(sid) = session
        .agent_session_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.starts_with("hub-"))
    {
        cmd.arg("--conversation").arg(sid);
    }
    if let Some(m) = main_model.map(str::trim).filter(|s| !s.is_empty()) {
        cmd.arg("--model").arg(m);
    }
    cmd.arg(format!("--print=/btw {prompt}"));
    if !session.cwd.trim().is_empty() {
        cmd.current_dir(session.cwd.trim());
    }
    cmd.stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);

    let child = cmd
        .spawn()
        .map_err(|e| format!("启动 agy /btw 预测失败: {e}"))?;

    let output = tokio::select! {
        _ = cancel_rx.changed() => {
            return Err("cancelled".into());
        }
        res = tokio::time::timeout(
            std::time::Duration::from_secs(timeout_secs.clamp(5, 90)),
            child.wait_with_output(),
        ) => {
            match res {
                Ok(Ok(out)) => out,
                Ok(Err(e)) => return Err(format!("agy /btw 执行失败: {e}")),
                Err(_) => return Err("agy /btw 预测超时".into()),
            }
        }
    };
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let fallback = crate::commands::herdr::AgentTurnResult::default();
    let parsed = Agy.parse_turn_output(&stdout, session.agent_session_id.as_deref(), &fallback);
    if !parsed.reply.trim().is_empty() {
        Ok(parsed.reply)
    } else if !stdout.trim().is_empty() {
        Ok(stdout)
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        Err(format!("agy /btw 返回为空: {}", stderr.trim()))
    }
}

fn selected_prediction_model<'a>(
    config: &'a Config, actual_mode: &str, context: Option<&'a BoostContext>, main_model: Option<&'a str>,
) -> Option<&'a str> {
    if actual_mode == MODE_EFFICIENT {
        let model = config.efficient_model.trim();
        (!model.is_empty()).then_some(model)
    } else {
        context.map(|ctx| ctx.model.as_str()).or(main_model)
    }
}

#[cfg(test)]
#[test]
fn efficient_uses_only_its_configured_model() {
    let mut cfg = PluginConfig::default();
    let main = Some("provider/primary/expensive");
    assert_eq!(selected_prediction_model(&cfg.spark, MODE_EFFICIENT, None, main), None);
    configure_patch(&mut cfg, json!({"efficient_model":" provider/budget/cheap "})).unwrap();
    assert_eq!(settings_value(&cfg)["efficient_model"], "provider/budget/cheap");
    assert_eq!(selected_prediction_model(&cfg.spark, MODE_EFFICIENT, None, main), Some("provider/budget/cheap"));
    assert_eq!(selected_prediction_model(&cfg.spark, MODE_BOOST, None, main), main);
    let context = BoostContext { model:"provider/actual/boost".into(), thinking:None, messages:vec![], tools:vec![] };
    assert_eq!(selected_prediction_model(&cfg.spark, MODE_BOOST, Some(&context), main), Some("provider/actual/boost"));
    configure_patch(&mut cfg, json!({"efficient_model":""})).unwrap();
    assert_eq!(selected_prediction_model(&cfg.spark, MODE_EFFICIENT, None, main), None);
}

#[test]
fn spark_configure_rejects_invalid_values_loudly() {
    let mut cfg = PluginConfig::default();
    assert!(configure_patch(&mut cfg, json!({"timeout_secs": 2})).is_err());
    assert!(configure_patch(&mut cfg, json!({"timeout_secs": 999})).is_err());
    assert!(configure_patch(&mut cfg, json!({"agent_codex": "maybe"})).is_err());
    assert!(configure_patch(&mut cfg, json!({"agent_policies": {"codex": "nope"}})).is_err());
    assert!(configure_patch(&mut cfg, json!({"agent_policies": true})).is_err());
    assert!(configure_patch(&mut cfg, json!({"unknown_key": 1})).is_err());
    assert_eq!(cfg.spark.timeout_secs, default_timeout_secs());
    configure_patch(&mut cfg, json!({"timeout_secs": 45, "agent_codex": true})).unwrap();
    assert_eq!(cfg.spark.timeout_secs, 45);
}

/// Efficient mode uses the independently configured lightweight model and
/// compact Lumen state, user inputs and final assistant results.
async fn run_efficient_sample(
    state: &AppState,
    agent: &str,
    model: &str,
    messages: Vec<Value>,
    timeout_secs: u64,
    mut cancel_rx: watch::Receiver<bool>,
) -> Result<crate::plugins::ChatCompletionTurn, String> {
    // Must have at least Lumen context or one conversation message before trailing prompt.
    if messages.len() <= 1 {
        return Err("没有可用于预测的对话上下文".to_string());
    }

    let sink = NoopSink;
    tokio::select! {
        biased;
        changed = cancel_rx.changed() => {
            if changed.is_err() || *cancel_rx.borrow() {
                return Err("预测已取消".to_string());
            }
            Err("预测已取消".to_string())
        }
        res = tokio::time::timeout(
            std::time::Duration::from_secs(timeout_secs.clamp(5, 90)),
            crate::plugins::chat_with_tools(state, model, Some("low"), messages, None, &sink),
        ) => {
            res.map_err(|_| format!("{agent} Spark Efficient 预测超时，已取消"))?
        }
    }
}

/// Append precisely one prediction instruction to the completed model
/// context. Reuse original tools and model settings for prompt caching.
/// A prediction returns text only; tool calls are never dispatched.
async fn run_native_boost_sample(
    state: &AppState,
    mut context: BoostContext,
    prompt: &str,
    timeout_secs: u64,
    mut cancel_rx: watch::Receiver<bool>,
) -> Result<crate::plugins::ChatCompletionTurn, String> {
    context.messages.push(json!({"role":"user","content":prompt}));
    let sink = NoopSink;
    let response = tokio::select! {
        biased;
        _ = cancel_rx.changed() => return Err("预测已取消".into()),
        res = tokio::time::timeout(
            std::time::Duration::from_secs(timeout_secs),
            crate::plugins::chat_with_tools(state, &context.model, context.thinking.as_deref(),
                context.messages, Some(&context.tools), &sink),
        ) => res.map_err(|_| "Aureole Spark Boost 预测超时，已取消".to_string())??,
    };
    Ok(response)
}

pub(in crate::plugins) const PLUGIN: Plugin = Plugin {
    id: PLUGIN_ID,
    commands: &[
        "state",
        "predict",
        "cancel",
        "setPolicies",
        "setTuning",
        "setMode",
        "syncCodex",
    ],
    menu: &[],
    settings: settings_value,
    configure: configure_patch,
    invoke: |state, cfg, command, params| {
        Box::pin(async move {
            match command {
                "state" => Ok(build_state_payload(cfg)),
                "setPolicies" => {
                    let mut current = state.config.write().await;
                    let mut next = current.clone();
                    configure_patch(&mut next.plugins, params)?;
                    sync_codex_takeover(&mut next.plugins)?;
                    persist_config(state, &next)?;
                    *current = next;
                    let snapshot = build_state_payload(&current.plugins);
                    drop(current);
                    Ok(snapshot)
                }
                "setTuning" => {
                    let mut current = state.config.write().await;
                    let mut next = current.clone();
                    configure_patch(&mut next.plugins, params)?;
                    sync_codex_takeover(&mut next.plugins)?;
                    persist_config(state, &next)?;
                    *current = next;
                    let snapshot = build_state_payload(&current.plugins);
                    drop(current);
                    Ok(snapshot)
                }
                "setMode" => {
                    let raw = params
                        .get("mode")
                        .and_then(|v| v.as_str())
                        .ok_or_else(|| "mode 必须为 efficient 或 boost".to_string())?;
                    let mode = parse_mode(raw)?;
                    let mut current = state.config.write().await;
                    let mut next = current.clone();
                    next.plugins.spark.mode = mode;
                    persist_config(state, &next)?;
                    *current = next;
                    let snapshot = build_state_payload(&current.plugins);
                    drop(current);
                    Ok(snapshot)
                }
                "syncCodex" => {
                    let mut current = state.config.write().await;
                    let mut next = current.clone();
                    sync_codex_takeover(&mut next.plugins)?;
                    persist_config(state, &next)?;
                    *current = next;
                    let snapshot = build_state_payload(&current.plugins);
                    drop(current);
                    Ok(snapshot)
                }
                "cancel" => {
                    let sid = params["session_id"].as_str().unwrap_or("").trim();
                    if sid.is_empty() {
                        clear_all_inflight();
                    } else {
                        cancel_session_inflight(sid);
                    }
                    Ok(json!({ "cancelled": true }))
                }
                "predict" => {
                    let parsed: PredictParams = decode(params)?;
                    run_predict(state, cfg, parsed).await
                }
                _ => Err("不支持的命令".into()),
            }
        })
    },
    background: |_app, cfg| {
        Box::pin(async move {
            if cfg.is_plugin_disabled(PLUGIN_ID) {
                clear_all_inflight();
            }
        })
    },
};
