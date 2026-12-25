//! Composer Predictions: default-disabled experimental built-in plugin that
//! predicts the user's next message after an agent turn completes.
//!
//! Design invariants:
//! - Disabled by default; requires explicit user opt-in after risk warning.
//! - Per-agent granular enable/disable switches (`agent_policies`).
//! - Takes over Codex's `~/.codex/config.toml` `[desktop] composer-predictions-enabled`
//!   setting while enabled, and cleanly restores the prior value on disable.
//! - Strictly follows the main conversation's active model (never switches model)
//!   and preserves the exact conversation/system/tool prefix to maximize KV /
//!   Prompt Cache hits.

use crate::commands::{persist_config, write_atomic};
use crate::models::AppState;
use crate::plugins::{chat, decode, DeltaSink, Plugin, PluginConfig};
use futures_util::future::BoxFuture;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex};
use std::time::Instant;
use tokio::sync::watch;

pub const PLUGIN_ID: &str = "composer-predictions";
const MAX_CACHE_ENTRIES: usize = 256;

static CACHE: LazyLock<Mutex<HashMap<String, Option<String>>>> = LazyLock::new(Mutex::default);
static INFLIGHT: LazyLock<Mutex<HashMap<String, watch::Sender<bool>>>> =
    LazyLock::new(Mutex::default);

fn default_true() -> bool {
    true
}

fn default_timeout_secs() -> u64 {
    30
}

fn default_agent_policies() -> BTreeMap<String, bool> {
    crate::plugins::agents::ALL_SPECS
        .iter()
        .map(|spec| (spec.agent_key.to_string(), spec.agent_key == "codex"))
        .collect()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Config {
    #[serde(default = "default_true")]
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
            takeover_codex: true,
            timeout_secs: default_timeout_secs(),
            agent_policies: default_agent_policies(),
            codex_original_setting: None,
        }
    }
}

/// Core instruction appended as the single trailing user message on top of the
/// unmodified conversation prefix (modeled after Codex's `composer_predictions`
/// prompt + `early-bootstrap.js` JSON schema suffix).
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

/// Assemble the trailing prompt with the exact JSON schema suffix used by Codex
/// desktop's `early-bootstrap.js` (`Return only JSON matching this schema: ...`).
pub fn build_prediction_prompt() -> String {
    let schema = serde_json::to_string(&prediction_schema()).unwrap_or_default();
    format!("{PREDICTION_PROMPT_BASE}\n\nReturn only JSON matching this schema: {schema}.")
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
        let after_lang = rest
            .find('\n')
            .map(|idx| &rest[idx + 1..])
            .unwrap_or(rest);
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
    cfg.composer_predictions
        .agent_policies
        .get(&key)
        .copied()
        .unwrap_or(false)
}

fn strategy_for_agent(agent: &str) -> (&'static str, &'static str) {
    match agent {
        "codex" => (
            "codex-native-setting",
            "仅接管 ~/.codex/config.toml 原生设置，使用 Codex 自带输入预测",
        ),
        "claude" => (
            "claude-fork-session",
            "原生 --resume --fork-session 临时分支（复用原会话、MCP 工具与系统提示词完整前缀）",
        ),
        _ => (
            "strict-prefix-replay",
            "严格复用主对话系统提示词与会话历史前缀，跟随主对话模型进行无痕预测",
        ),
    }
}

/// Update or remove `composer-predictions-enabled` under `[desktop]` in a Codex
/// `config.toml` string while preserving all other sections, keys, and comments.
/// Returns `(updated_toml, previous_value)`.
pub fn upsert_desktop_composer_predictions(
    content: &str,
    desired: Option<bool>,
) -> (String, Option<bool>) {
    let eol = if content.contains("\r\n") { "\r\n" } else { "\n" };
    let had_trailing_newline = content.ends_with('\n');
    let mut lines: Vec<String> = if content.is_empty() {
        Vec::new()
    } else {
        content.lines().map(str::to_string).collect()
    };

    let mut desktop_header_idx: Option<usize> = None;
    let mut desktop_end_idx: usize = lines.len();
    let mut key_idx: Option<usize> = None;
    let mut prev_value: Option<bool> = None;
    let mut in_desktop = false;

    for (idx, line) in lines.iter().enumerate() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && !trimmed.starts_with("[[") {
            if in_desktop {
                desktop_end_idx = idx;
                break;
            }
            if trimmed == "[desktop]" {
                in_desktop = true;
                desktop_header_idx = Some(idx);
            }
            continue;
        }
        if in_desktop && !trimmed.starts_with('#') {
            if let Some((k, v)) = trimmed.split_once('=') {
                if k.trim() == "composer-predictions-enabled" {
                    key_idx = Some(idx);
                    let raw_val = v.split('#').next().unwrap_or("").trim();
                    prev_value = match raw_val {
                        "true" => Some(true),
                        "false" => Some(false),
                        _ => None,
                    };
                }
            }
        }
    }

    match desired {
        Some(flag) => {
            let formatted = format!("composer-predictions-enabled = {flag}");
            if let Some(idx) = key_idx {
                lines[idx] = formatted;
            } else if desktop_header_idx.is_some() {
                let mut insert_at = desktop_end_idx;
                while insert_at > desktop_header_idx.unwrap_or(0) + 1
                    && lines[insert_at - 1].trim().is_empty()
                {
                    insert_at -= 1;
                }
                lines.insert(insert_at, formatted);
            } else {
                if !lines.is_empty() && !lines.last().is_some_and(|l| l.trim().is_empty()) {
                    lines.push(String::new());
                }
                lines.push("[desktop]".to_string());
                lines.push(formatted);
            }
        }
        None => {
            if let Some(idx) = key_idx {
                lines.remove(idx);
            }
        }
    }

    let mut out = lines.join(eol);
    if !out.is_empty() && (had_trailing_newline || desired.is_some()) {
        out.push_str(eol);
    }
    (out, prev_value)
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
        .and_then(|content| upsert_desktop_composer_predictions(&content, None).1);
    let plugin_enabled = !cfg.is_plugin_disabled(PLUGIN_ID);
    let taking_over = plugin_enabled && cfg.composer_predictions.takeover_codex;
    let desired = taking_over.then(|| {
        cfg.composer_predictions
            .agent_policies
            .get("codex")
            .copied()
            .unwrap_or(false)
    });
    json!({
        "config_path": path.as_ref().map(|p| p.to_string_lossy().into_owned()),
        "config_exists": exists,
        "taking_over": taking_over,
        "current_value": current_value,
        "desired_value": desired,
        "original_setting": cfg.composer_predictions.codex_original_setting,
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
    let should_takeover = plugin_enabled && cfg.composer_predictions.takeover_codex;

    if should_takeover {
        let desired = cfg
            .composer_predictions
            .agent_policies
            .get("codex")
            .copied()
            .unwrap_or(false);
        let existing = if path.is_file() {
            fs::read_to_string(&path).map_err(|e| format!("读取 Codex config.toml 失败：{e}"))?
        } else {
            String::new()
        };
        let (updated, prev) = upsert_desktop_composer_predictions(&existing, Some(desired));
        if cfg.composer_predictions.codex_original_setting.is_none() {
            cfg.composer_predictions.codex_original_setting = Some(match prev {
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
    } else if let Some(orig) = cfg.composer_predictions.codex_original_setting.take() {
        if path.is_file() {
            let existing = fs::read_to_string(&path)
                .map_err(|e| format!("读取 Codex config.toml 失败：{e}"))?;
            let restore = match orig.as_str() {
                "true" => Some(true),
                "false" => Some(false),
                _ => None,
            };
            let (updated, _) = upsert_desktop_composer_predictions(&existing, restore);
            if updated != existing {
                write_atomic(&path, updated.as_bytes())
                    .map_err(|e| format!("恢复 Codex config.toml 失败：{e}"))?;
            }
        }
    }
    Ok(())
}

fn cancel_session_inflight(session_id: &str) {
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
    if let Ok(mut map) = INFLIGHT.lock() {
        for (_, tx) in map.drain() {
            let _ = tx.send(true);
        }
    }
}

fn cache_get(key: &str) -> Option<Option<String>> {
    CACHE.lock().ok().and_then(|map| map.get(key).cloned())
}

fn cache_put(key: String, value: Option<String>) {
    if let Ok(mut map) = CACHE.lock() {
        if map.len() >= MAX_CACHE_ENTRIES {
            map.clear();
        }
        map.insert(key, value);
    }
}

struct NoopSink;
impl DeltaSink for NoopSink {
    fn emit<'a>(&'a self, _delta: &'a str, _accumulated: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }
}

fn build_state_payload(cfg: &PluginConfig) -> Value {
    let c = &cfg.composer_predictions;
    let agents: Vec<Value> = crate::plugins::agents::ALL_SPECS
        .iter()
        .map(|spec| {
            let enabled = c.agent_policies.get(spec.agent_key).copied().unwrap_or(false);
            let (strategy_id, strategy_desc) = strategy_for_agent(spec.agent_key);
            json!({
                "key": spec.agent_key,
                "name": spec.full_name,
                "enabled": enabled,
                "takeover": spec.agent_key == "codex" && c.takeover_codex,
                "strategy_id": strategy_id,
                "strategy_desc": strategy_desc,
                "model_policy": "跟随主对话模型",
                "agent_plugin_disabled": cfg.is_agent_plugin_disabled(spec.agent_key),
            })
        })
        .collect();
    let cache_count = CACHE.lock().map(|m| m.len()).unwrap_or(0);
    json!({
        "takeover_codex": c.takeover_codex,
        "timeout_secs": c.timeout_secs,
        "agent_policies": c.agent_policies,
        "agents": agents,
        "codex_takeover": read_codex_setting_status(cfg),
        "prompt_preview": build_prediction_prompt(),
        "cache_entries": cache_count,
    })
}

fn settings_value(cfg: &PluginConfig) -> Value {
    let c = &cfg.composer_predictions;
    let mut map = serde_json::Map::new();
    map.insert("takeover_codex".to_string(), json!(c.takeover_codex));
    for spec in crate::plugins::agents::ALL_SPECS {
        let enabled = c.agent_policies.get(spec.agent_key).copied().unwrap_or(false);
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
    let Some(obj) = patch.as_object() else {
        return Err("插件设置格式不正确".to_string());
    };
    let mut next = cfg.composer_predictions.clone();
    if let Some(v) = obj.get("takeover_codex") {
        next.takeover_codex = parse_bool_field(v)
            .ok_or_else(|| "takeover_codex 必须为 true 或 false".to_string())?;
    }
    if let Some(v) = obj.get("timeout_secs") {
        let secs = v
            .as_u64()
            .or_else(|| v.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
            .ok_or_else(|| "timeout_secs 必须为整数".to_string())?;
        next.timeout_secs = secs.clamp(5, 90);
    }
    for (k, v) in obj {
        if let Some(raw_agent) = k.strip_prefix("agent_") {
            if let Some(enabled) = parse_bool_field(v) {
                let canon = canonical_agent_key(raw_agent);
                if !canon.is_empty() {
                    next.agent_policies.insert(canon, enabled);
                }
            }
        }
    }
    if let Some(map) = obj.get("agent_policies").and_then(|v| v.as_object()) {
        for (k, v) in map {
            if let Some(enabled) = parse_bool_field(v) {
                let canon = canonical_agent_key(k);
                if !canon.is_empty() {
                    next.agent_policies.insert(canon, enabled);
                }
            }
        }
    }
    cfg.composer_predictions = next;
    Ok(())
}

#[derive(Debug, Deserialize)]
#[serde(default)]
struct SampleParams {
    session_id: String,
    agent: String,
    agent_session_id: Option<String>,
    cwd: Option<String>,
    model: Option<String>,
    thinking: Option<String>,
    approval_mode: Option<String>,
    turn_key: String,
    recent_messages: Vec<RecentMessage>,
}

impl Default for SampleParams {
    fn default() -> Self {
        Self {
            session_id: String::new(),
            agent: String::new(),
            agent_session_id: None,
            cwd: None,
            model: None,
            thinking: None,
            approval_mode: None,
            turn_key: String::new(),
            recent_messages: Vec::new(),
        }
    }
}

#[derive(Debug, Deserialize)]
struct RecentMessage {
    role: String,
    content: String,
}

async fn run_sample(
    state: &AppState,
    cfg: &PluginConfig,
    params: SampleParams,
) -> Result<Value, String> {
    let started = Instant::now();
    let agent = canonical_agent_key(&params.agent);
    if agent.is_empty() || params.session_id.trim().is_empty() {
        return Ok(json!({ "prediction": Value::Null, "skipped": true, "reason": "missing_session" }));
    }
    if agent == "codex" {
        return Ok(json!({
            "prediction": Value::Null,
            "skipped": true,
            "reason": "codex_native_managed",
        }));
    }
    if !is_agent_enabled(cfg, &agent) {
        return Ok(json!({ "prediction": Value::Null, "skipped": true, "reason": "agent_disabled" }));
    }
    let cache_key = format!("{}::{}", params.session_id.trim(), params.turn_key.trim());
    if !params.turn_key.trim().is_empty() {
        if let Some(cached) = cache_get(&cache_key) {
            return Ok(json!({
                "prediction": cached,
                "agent": agent,
                "model": params.model,
                "strategy": strategy_for_agent(&agent).0,
                "cached": true,
                "elapsed_ms": started.elapsed().as_millis() as u64,
            }));
        }
    }

    let cancel_rx = register_session_inflight(params.session_id.trim());
    let timeout_secs = cfg.composer_predictions.timeout_secs.clamp(5, 90);
    let prompt = build_prediction_prompt();

    let (plugin_cfg, intelligent_ui_enabled, memory_block, session_from_store) = {
        let app_cfg = state.config.read().await;
        let dreaming = state.dreaming_state.read().await;
        let sessions = state.agent_sessions.read().await;
        let found = sessions.iter().find(|s| s.id == params.session_id).cloned();
        (
            app_cfg.plugins.agent_config(&agent),
            !app_cfg.plugins.is_plugin_disabled("intelligent-ui"),
            crate::plugins::rolllog_dreaming::render_memory_block(
                &app_cfg.plugins,
                &dreaming,
                &agent,
            ),
            found,
        )
    };

    let mut session = session_from_store.unwrap_or_else(|| {
        crate::commands::herdr::AgentChatSession {
            id: params.session_id.clone(),
            agent: agent.clone(),
            cwd: params.cwd.clone().unwrap_or_default(),
            agent_session_id: params.agent_session_id.clone(),
            model: params.model.clone(),
            thinking: params.thinking.clone(),
            ..Default::default()
        }
    });
    if session.agent_session_id.is_none() && params.agent_session_id.is_some() {
        session.agent_session_id = params.agent_session_id.clone();
    }
    if session.cwd.trim().is_empty() {
        if let Some(ref cwd) = params.cwd {
            session.cwd = cwd.clone();
        }
    }

    // Strictly follow the main conversation model.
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

    let raw_result = match agent.as_str() {
        "claude" => {
            crate::commands::approvals::claude_sample(
                &session,
                &prompt,
                main_model,
                params.thinking.as_deref().or(session.thinking.as_deref()),
                params.approval_mode.as_deref(),
                &plugin_cfg,
                state.mcp.as_deref(),
                intelligent_ui_enabled,
                memory_block.as_deref(),
                timeout_secs,
                cancel_rx,
            )
            .await
        }
        _ => {
            run_prefix_replay_sample(
                state,
                &agent,
                main_model,
                intelligent_ui_enabled,
                memory_block.as_deref(),
                &params.recent_messages,
                &prompt,
                timeout_secs,
                cancel_rx,
            )
            .await
        }
    };

    cancel_session_inflight(params.session_id.trim());

    match raw_result {
        Ok(raw_text) => {
            let prediction = parse_prediction_response(&raw_text);
            if !params.turn_key.trim().is_empty() {
                cache_put(cache_key, prediction.clone());
            }
            Ok(json!({
                "prediction": prediction,
                "agent": agent,
                "model": main_model,
                "strategy": strategy_for_agent(&agent).0,
                "cached": false,
                "elapsed_ms": started.elapsed().as_millis() as u64,
            }))
        }
        Err(err) => {
            if err.contains("已取消") {
                return Ok(json!({
                    "prediction": Value::Null,
                    "cancelled": true,
                    "agent": agent,
                    "model": main_model,
                    "elapsed_ms": started.elapsed().as_millis() as u64,
                }));
            }
            if !params.turn_key.trim().is_empty() {
                cache_put(cache_key, None);
            }
            Ok(json!({
                "prediction": Value::Null,
                "error": err,
                "agent": agent,
                "model": main_model,
                "strategy": strategy_for_agent(&agent).0,
                "cached": false,
                "elapsed_ms": started.elapsed().as_millis() as u64,
            }))
        }
    }
}

/// Prefix-preserving replay for agents without native ephemeral-fork RPC
/// (`pi`, `omp`, `agy`, `dsh`): keeps the exact system prompt prefix +
/// conversation turns and calls the main conversation model via Magpie gateway
/// without mutating the agent's local session history.
#[allow(clippy::too_many_arguments)]
async fn run_prefix_replay_sample(
    state: &AppState,
    agent: &str,
    main_model: Option<&str>,
    intelligent_ui_enabled: bool,
    memory_block: Option<&str>,
    recent_messages: &[RecentMessage],
    prompt: &str,
    timeout_secs: u64,
    mut cancel_rx: watch::Receiver<bool>,
) -> Result<String, String> {
    let model = main_model
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("当前 {agent} 会话未确定主对话模型，跳过预测"))?;

    let iui_prompt = intelligent_ui_enabled.then(|| {
        crate::mcp_bridge::intelligent_ui_system_prompt(agent == "pi" && state.mcp.is_some())
    });
    let combined_sys =
        crate::plugins::rolllog_dreaming::combine_system_prompts(iui_prompt, memory_block);

    let mut messages: Vec<Value> = Vec::new();
    if let Some(sys) = combined_sys.filter(|s| !s.trim().is_empty()) {
        messages.push(json!({ "role": "system", "content": sys }));
    }
    for msg in recent_messages {
        let role = match msg.role.trim() {
            "assistant" => "assistant",
            _ => "user",
        };
        let text = msg.content.trim();
        if !text.is_empty() {
            messages.push(json!({ "role": role, "content": text }));
        }
    }
    if messages.is_empty() {
        return Err("没有可用于预测的对话上下文".to_string());
    }
    messages.push(json!({ "role": "user", "content": prompt }));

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
            chat(state, model, Some("low"), messages, &sink),
        ) => {
            res.map_err(|_| format!("{agent} 预测超时，已取消"))?
        }
    }
}

pub(in crate::plugins) const PLUGIN: Plugin = Plugin {
    id: PLUGIN_ID,
    commands: &["state", "setAgentPolicies", "sample", "cancel", "syncCodex"],
    menu: &[],
    settings: settings_value,
    configure: configure_patch,
    invoke: |state, cfg, command, params| {
        Box::pin(async move {
            match command {
                "state" => Ok(build_state_payload(cfg)),
                "setAgentPolicies" => {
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
                "sample" => {
                    let parsed: SampleParams = decode(params)?;
                    run_sample(state, cfg, parsed).await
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_plugin_config_has_composer_predictions_disabled() {
        let cfg = PluginConfig::default();
        assert!(cfg.is_plugin_disabled(PLUGIN_ID));
        assert!(!PLUGIN.enabled(&cfg));
        assert!(!is_agent_enabled(&cfg, "codex"));
    }

    #[test]
    fn toml_upsert_preserves_other_sections_and_restores_cleanly() {
        let orig = "model = \"gpt-6.2-astra\"\n\n[profiles.fast]\nmodel = \"gpt-6.1-sol\"\n";
        let (taken, prev) = upsert_desktop_composer_predictions(orig, Some(true));
        assert_eq!(prev, None);
        assert!(taken.contains("[desktop]\ncomposer-predictions-enabled = true"));
        assert!(taken.contains("[profiles.fast]\nmodel = \"gpt-6.1-sol\""));

        let (toggled, prev2) = upsert_desktop_composer_predictions(&taken, Some(false));
        assert_eq!(prev2, Some(true));
        assert!(toggled.contains("composer-predictions-enabled = false"));
        assert!(!toggled.contains("composer-predictions-enabled = true"));

        let (restored, prev3) = upsert_desktop_composer_predictions(&toggled, None);
        assert_eq!(prev3, Some(false));
        assert!(!restored.contains("composer-predictions-enabled"));
    }

    #[test]
    fn toml_upsert_updates_existing_desktop_section_in_place() {
        let orig = "[desktop]\ntheme = \"dark\"\ncomposer-predictions-enabled = false\n\n[profiles.dev]\nmodel = \"gpt-6.1-sol\"\n";
        let (updated, prev) = upsert_desktop_composer_predictions(orig, Some(true));
        assert_eq!(prev, Some(false));
        assert!(updated.contains("theme = \"dark\"\ncomposer-predictions-enabled = true\n"));
        assert!(updated.contains("[profiles.dev]\nmodel = \"gpt-6.1-sol\""));
    }

    #[test]
    fn parses_json_and_fenced_predictions_and_suppresses_nulls() {
        assert_eq!(
            parse_prediction_response(r#"{"prediction": "帮我跑一下 cargo test"}"#),
            Some("帮我跑一下 cargo test".to_string())
        );
        assert_eq!(
            parse_prediction_response("```json\n{\"prediction\": \"Continue with step 2\"}\n```"),
            Some("Continue with step 2".to_string())
        );
        assert_eq!(parse_prediction_response(r#"{"prediction": null}"#), None);
        assert_eq!(
            parse_prediction_response(r#"{"prediction": "NO_PREDICTION"}"#),
            None
        );
        assert_eq!(parse_prediction_response("NO_PREDICTION"), None);
    }

    #[test]
    fn prompt_appends_exact_schema_instruction() {
        let prompt = build_prediction_prompt();
        assert!(prompt.contains("Return only JSON matching this schema: "));
        assert!(prompt.contains("\"prediction\""));
    }
}
