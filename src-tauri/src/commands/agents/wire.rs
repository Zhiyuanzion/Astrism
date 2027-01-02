//! Data transferred to independent Agent processes. No desktop dependencies.
use serde::{Deserialize, Serialize};
use serde_json::Value;
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct AgentPluginConfig {
    pub permission_mode: String,
    pub default_thinking: String,
    pub cli_path: String,
    pub acp_adapter_path: String,
    pub force_legacy_connection: bool,
    pub allowed_tools: String,
    pub disallowed_tools: String,
    pub extra_args: String,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub settings: std::collections::BTreeMap<String, Value>,
}

impl Default for AgentPluginConfig {
    fn default() -> Self {
        Self {
            permission_mode: "inherit".to_string(),
            default_thinking: String::new(),
            cli_path: String::new(),
            acp_adapter_path: String::new(),
            force_legacy_connection: false,
            allowed_tools: String::new(),
            disallowed_tools: String::new(),
            extra_args: String::new(),
            settings: std::collections::BTreeMap::new(),
        }
    }
}

impl AgentPluginConfig {
    pub fn setting_bool(&self, key: &str) -> bool {
        self.settings.get(key).and_then(Value::as_bool).unwrap_or(false)
    }

    pub fn setting_str(&self, key: &str) -> &str {
        self.settings.get(key).and_then(Value::as_str).unwrap_or("")
    }
}

impl<'de> Deserialize<'de> for AgentPluginConfig {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(default)]
        struct Raw {
            permission_mode: String,
            default_thinking: String,
            cli_path: String,
            acp_adapter_path: String,
            force_legacy_connection: bool,
            allowed_tools: String,
            disallowed_tools: String,
            extra_args: String,
            settings: std::collections::BTreeMap<String, Value>,
            #[serde(flatten)]
            extra: std::collections::BTreeMap<String, Value>,
        }
        impl Default for Raw {
            fn default() -> Self {
                let d = AgentPluginConfig::default();
                Self {
                    permission_mode: d.permission_mode,
                    default_thinking: d.default_thinking,
                    cli_path: d.cli_path,
                    acp_adapter_path: d.acp_adapter_path,
                    force_legacy_connection: d.force_legacy_connection,
                    allowed_tools: d.allowed_tools,
                    disallowed_tools: d.disallowed_tools,
                    extra_args: d.extra_args,
                    settings: d.settings,
                    extra: std::collections::BTreeMap::new(),
                }
            }
        }
        let raw = Raw::deserialize(deserializer)?;
        let mut settings = raw.settings;
        for (key, value) in raw.extra {
            settings.entry(key).or_insert(value);
        }
        Ok(Self {
            permission_mode: raw.permission_mode,
            default_thinking: raw.default_thinking,
            cli_path: raw.cli_path,
            acp_adapter_path: raw.acp_adapter_path,
            force_legacy_connection: raw.force_legacy_connection,
            allowed_tools: raw.allowed_tools,
            disallowed_tools: raw.disallowed_tools,
            extra_args: raw.extra_args,
            settings,
        })
    }
}

/// An Astrism conversation can have several independent agent sessions.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AgentHandoff {
    pub previous_id: String,
    pub conversation_id: String,
    #[serde(default)]
    pub sent: bool,
    #[serde(default)]
    pub retrying: bool,
}

/// One panel-owned agent chat session (one logical conversation per project dir).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AgentChatSession {
    pub id: String,
    pub agent: String,
    pub cwd: String,
    /// pi session-id / codex session id / agy conversation id; stable across turns.
    pub agent_session_id: Option<String>,
    /// Pre-binding versions could create a second native file on "continue".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prior_session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transport: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub registry_id: Option<String>,
    pub model: Option<String>,
    pub thinking: Option<String>,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handoff: Option<AgentHandoff>,
    pub created_ms: u64,
    pub updated_ms: u64,
}

/// Result of one agent turn (structured when the agent supports it).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AgentTurnResult {
    pub reply: String,
    pub actual_model: Option<String>,
    pub actual_thinking: Option<String>,
    pub cost_usd: Option<f64>,
    pub turn_usage: Value,
    pub tools: Vec<Value>,
    pub thinking_text: String,
    pub agent_session_id: Option<String>,
    pub mode: String,
}

/// One non-interactive turn request, already trimmed of panel concerns.
#[derive(Serialize, Deserialize)]
pub struct TurnSpec<'a> {
    pub agent_session_id: Option<&'a str>,
    pub model: Option<&'a str>,
    pub thinking: Option<&'a str>,
    pub ephemeral: bool,
    pub prompt: &'a str,
}

/// Flags that must never be smuggled in via `extra_args` because they override
/// explicit permission or tool ACL controls.
const FORBIDDEN_EXTRA_FLAGS: &[&str] = &[
    "--dangerously-skip-permissions",
    "--allow-dangerously-skip-permissions",
    "--permission-mode",
    "--permission-prompt-tool",
    "--allowedtools",
    "--allowed-tools",
    "--disallowedtools",
    "--disallowed-tools",
    "--sandbox",
    "--approval-policy",
    "--dangerously-bypass-approvals-and-sandbox",
    "--full-auto",
    "--yolo",
    "--no-sandbox",
    "--tools",
];

/// Split `extra_args` into argv tokens respecting simple single/double quotes
/// while rejecting control characters and shell metacharacters.
pub fn split_extra_args(raw: &str) -> Result<Vec<String>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    if trimmed.chars().any(|c| c.is_control() || matches!(c, ';' | '|' | '&' | '`' | '$')) {
        return Err("附加参数包含不安全或控制字符".into());
    }
    let mut args = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut in_token = false;
    for ch in trimmed.chars() {
        match quote {
            Some(q) if ch == q => quote = None,
            Some(_) => current.push(ch),
            None if ch == '\'' || ch == '"' => {
                quote = Some(ch);
                in_token = true;
            }
            None if ch.is_whitespace() => {
                if in_token {
                    args.push(std::mem::take(&mut current));
                    in_token = false;
                }
            }
            None => {
                current.push(ch);
                in_token = true;
            }
        }
    }
    if quote.is_some() {
        return Err("附加参数存在未闭合的引号".into());
    }
    if in_token {
        args.push(current);
    }
    for arg in &args {
        let flag = arg.split_once('=').map(|(k, _)| k).unwrap_or(arg.as_str());
        let lower = flag.to_ascii_lowercase();
        if FORBIDDEN_EXTRA_FLAGS.contains(&lower.as_str()) {
            return Err(format!(
                "附加参数不允许覆盖权限或工具安全选项：{flag}"
            ));
        }
    }
    Ok(args)
}

pub fn csv_tools(raw: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for part in raw.split(',') {
        let tool = part.trim();
        if tool.is_empty() {
            continue;
        }
        if tool.starts_with('-') || tool.chars().any(|c| c.is_control()) {
            return Err(format!("工具名称无效：{tool}"));
        }
        out.push(tool.to_string());
    }
    Ok(out)
}

/// Prefer per-turn `request_mode` unless absent or `"inherit"`; otherwise fall
/// back to the plugin's configured `permission_mode`.
pub fn resolve_permission_mode<'a>(
    request_mode: Option<&'a str>,
    plugin_cfg: &'a AgentPluginConfig,
) -> &'a str {
    if let Some(mode) = request_mode.map(str::trim).filter(|s| !s.is_empty()) {
        if mode != "inherit" {
            return mode;
        }
    }
    let fallback = plugin_cfg.permission_mode.trim();
    if fallback.is_empty() {
        "inherit"
    } else {
        fallback
    }
}

/// Prefer per-turn `request_thinking` unless absent or empty; otherwise fall
/// back to the plugin's configured `default_thinking`.
pub fn resolve_thinking<'a>(
    request_thinking: Option<&'a str>,
    plugin_cfg: &'a AgentPluginConfig,
) -> Option<&'a str> {
    if let Some(level) = request_thinking.map(str::trim).filter(|s| !s.is_empty()) {
        return Some(level);
    }
    let fallback = plugin_cfg.default_thinking.trim();
    (!fallback.is_empty()).then_some(fallback)
}

/// Approval packets cross the adapter boundary and stay private to the CLI host.
/// Only the visible card fields are sent to the workbench.
#[derive(Serialize,Deserialize)]
pub struct Request {
    pub id:Value,
    pub action:String,
    pub detail:String,
    pub reason:String,
    pub cwd:Option<String>,
    pub scope:String,
    pub session:Option<Value>,
    pub accept:Option<Value>,
    pub decline:Value,
}

#[derive(Serialize,Deserialize)]
#[serde(rename_all="camelCase")]
pub enum SteerAction{
    AwaitTurnId{packet:Value,expected_turn_id:String},
    Immediate(Value),
}
#[derive(Serialize,Deserialize)]
#[serde(rename_all="camelCase")]
pub enum Effect{
    Log{kind:String,content:String,raw:Value},
    Approval(Request),
    Cancel(Value)
}
