//! Built-in backend plugins for the 6 managed coding agents.
//!
//! Each agent plugin owns its permission options, thinking levels, feature
//! flags, config validation and independent persistence under `HubConfig.plugins.agents`.

pub mod agy;
pub mod claude;
pub mod codex;
pub mod dsh;
pub mod omp;
pub mod pi;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct AgentPluginConfig {
    pub permission_mode: String,
    pub default_thinking: String,
    pub cli_path: String,
    pub allowed_tools: String,
    pub disallowed_tools: String,
    pub extra_args: String,
}

impl Default for AgentPluginConfig {
    fn default() -> Self {
        Self {
            permission_mode: "inherit".to_string(),
            default_thinking: String::new(),
            cli_path: String::new(),
            allowed_tools: String::new(),
            disallowed_tools: String::new(),
            extra_args: String::new(),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentsConfig {
    pub claude: AgentPluginConfig,
    pub codex: AgentPluginConfig,
    pub pi: AgentPluginConfig,
    pub omp: AgentPluginConfig,
    pub agy: AgentPluginConfig,
    pub dsh: AgentPluginConfig,
}

impl AgentsConfig {
    pub fn get(&self, agent: &str) -> Option<&AgentPluginConfig> {
        match canonical_key(agent)? {
            "claude" => Some(&self.claude),
            "codex" => Some(&self.codex),
            "pi" => Some(&self.pi),
            "omp" => Some(&self.omp),
            "agy" => Some(&self.agy),
            "dsh" => Some(&self.dsh),
            _ => None,
        }
    }

    pub fn get_mut(&mut self, agent: &str) -> Option<&mut AgentPluginConfig> {
        match canonical_key(agent)? {
            "claude" => Some(&mut self.claude),
            "codex" => Some(&mut self.codex),
            "pi" => Some(&mut self.pi),
            "omp" => Some(&mut self.omp),
            "agy" => Some(&mut self.agy),
            "dsh" => Some(&mut self.dsh),
            _ => None,
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AgentPluginPatch {
    pub permission_mode: Option<String>,
    pub default_thinking: Option<String>,
    pub cli_path: Option<String>,
    pub allowed_tools: Option<String>,
    pub disallowed_tools: Option<String>,
    pub extra_args: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct PermissionOption {
    pub value: &'static str,
    pub label: &'static str,
    pub hint: &'static str,
    pub danger: bool,
}

pub fn mcp_env_vars(url: &str, token: &str, session_id: &str) -> [(&'static str, String); 3] {
    [
        ("HUB_PANEL_MCP_URL", url.to_string()),
        ("HUB_PANEL_MCP_TOKEN", token.to_string()),
        ("HUB_PANEL_SESSION_ID", session_id.trim().to_string()),
    ]
}

#[derive(Debug, Clone, Copy)]
pub struct AgentPluginSpec {
    pub plugin_id: &'static str,
    pub agent_key: &'static str,
    pub permissions: &'static [PermissionOption],
    pub thinking_levels: &'static [&'static str],
    pub thinking_embedded: bool,
    pub supports_approvals: bool,
    pub supports_streaming: bool,
    pub mcp_transport: &'static str,
}

pub const ALL_SPECS: &[AgentPluginSpec] = &[
    claude::SPEC,
    codex::SPEC,
    pi::SPEC,
    omp::SPEC,
    agy::SPEC,
    dsh::SPEC,
];

/// Map any known agent key or alias (`antigravity`, `claude-code`, `custom:omp`, ...)
/// to its canonical plugin agent key.
pub fn canonical_key(raw: &str) -> Option<&'static str> {
    let mut key = raw.trim().to_ascii_lowercase();
    if let Some(rest) = key.strip_prefix("custom:") {
        key = rest.to_string();
    }
    match key.as_str() {
        "claude" | "claude-code" => Some("claude"),
        "codex" => Some("codex"),
        "pi" => Some("pi"),
        "omp" => Some("omp"),
        "agy" | "antigravity" => Some("agy"),
        "dsh" => Some("dsh"),
        _ => None,
    }
}

pub fn spec_for(agent: &str) -> Option<&'static AgentPluginSpec> {
    let key = canonical_key(agent)?;
    ALL_SPECS.iter().find(|s| s.agent_key == key)
}

pub fn plugin_id_for(agent: &str) -> Option<&'static str> {
    spec_for(agent).map(|s| s.plugin_id)
}

pub fn capabilities_value(spec: &AgentPluginSpec, cfg: &AgentPluginConfig) -> Value {
    let default_permission = if cfg.permission_mode.trim().is_empty() {
        "inherit"
    } else {
        cfg.permission_mode.trim()
    };
    json!({
        "permissions": spec.permissions,
        "thinking_levels": spec.thinking_levels,
        "thinking_embedded": spec.thinking_embedded,
        "supports_approvals": spec.supports_approvals,
        "supports_streaming": spec.supports_streaming,
        "mcp_transport": spec.mcp_transport,
        "default_permission": default_permission,
        "default_thinking": cfg.default_thinking.trim(),
    })
}

pub fn capabilities_for(agent: &str, all: &super::PluginConfig) -> Option<Value> {
    let spec = spec_for(agent)?;
    let cfg = all.agents.get(spec.agent_key)?;
    Some(capabilities_value(spec, cfg))
}

pub fn settings_value(cfg: &AgentPluginConfig) -> Value {
    json!({
        "permission_mode": cfg.permission_mode,
        "default_thinking": cfg.default_thinking,
        "cli_path": cfg.cli_path,
        "allowed_tools": cfg.allowed_tools,
        "disallowed_tools": cfg.disallowed_tools,
        "extra_args": cfg.extra_args,
    })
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

pub fn apply_patch(
    spec: &AgentPluginSpec,
    cfg: &mut AgentPluginConfig,
    patch: AgentPluginPatch,
) -> Result<(), String> {
    if let Some(mode) = patch.permission_mode {
        let mode = mode.trim();
        let mode = if mode.is_empty() { "inherit" } else { mode };
        if !spec.permissions.iter().any(|p| p.value == mode) {
            return Err(format!("{} 不支持的权限模式：{mode}", spec.plugin_id));
        }
        cfg.permission_mode = mode.to_string();
    }
    if let Some(thinking) = patch.default_thinking {
        let thinking = thinking.trim();
        if !thinking.is_empty() {
            if spec.thinking_embedded {
                return Err(format!(
                    "{} 的思考等级内嵌在模型 ID 中，不支持单独配置 default_thinking",
                    spec.plugin_id
                ));
            }
            if !spec.thinking_levels.is_empty() && !spec.thinking_levels.contains(&thinking) {
                return Err(format!("{} 不支持的思考等级：{thinking}", spec.plugin_id));
            }
        }
        cfg.default_thinking = thinking.to_string();
    }
    if let Some(cli_path) = patch.cli_path {
        let cli_path = cli_path.trim();
        if cli_path.chars().any(|c| c.is_control()) {
            return Err("CLI 路径包含无效控制字符".into());
        }
        cfg.cli_path = cli_path.to_string();
    }
    if let Some(allowed) = patch.allowed_tools {
        let allowed = allowed.trim();
        let _ = csv_tools(allowed)?;
        cfg.allowed_tools = allowed.to_string();
    }
    if let Some(disallowed) = patch.disallowed_tools {
        let disallowed = disallowed.trim();
        let _ = csv_tools(disallowed)?;
        cfg.disallowed_tools = disallowed.to_string();
    }
    if let Some(extra_args) = patch.extra_args {
        let extra_args = extra_args.trim();
        let _ = split_extra_args(extra_args)?;
        cfg.extra_args = extra_args.to_string();
    }
    Ok(())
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::HubConfig;
    use crate::plugins::PluginConfig;

    #[test]
    fn all_six_agent_plugins_are_registered_and_report_capabilities() {
        let cfg = PluginConfig::default();
        for (agent, expected_id) in [
            ("claude", "agent-claude"),
            ("codex", "agent-codex"),
            ("pi", "agent-pi"),
            ("omp", "agent-omp"),
            ("agy", "agent-agy"),
            ("antigravity", "agent-agy"),
            ("dsh", "agent-dsh"),
        ] {
            assert_eq!(plugin_id_for(agent), Some(expected_id));
            let plugin = crate::plugins::registered(expected_id).unwrap();
            assert!(plugin.enabled(&cfg));
            assert_eq!(plugin.commands, &["capabilities"]);
            let info = plugin.info(&cfg);
            assert_eq!(info["id"], expected_id);
            for field in [
                "permission_mode",
                "default_thinking",
                "cli_path",
                "allowed_tools",
                "disallowed_tools",
                "extra_args",
            ] {
                assert!(
                    info["settings"].get(field).is_some(),
                    "{expected_id} missing settings.{field}"
                );
            }
            let caps = capabilities_for(agent, &cfg).unwrap();
            assert!(caps["permissions"].as_array().is_some_and(|a| !a.is_empty()));
            assert!(caps["thinking_levels"].is_array());
            assert!(caps["thinking_embedded"].is_boolean());
            assert!(caps["supports_approvals"].is_boolean());
            assert!(caps["supports_streaming"].is_boolean());
            assert_eq!(caps["default_permission"], "inherit");
            assert_eq!(caps["default_thinking"], "");
        }
    }

    #[test]
    fn legacy_config_loads_with_agent_defaults_and_persists_independently() {
        let mut cfg: HubConfig = serde_json::from_value(json!({
            "theme": "dark",
            "magpie_url": "http://localhost:3425",
            "aria2_split": 12
        }))
        .unwrap();
        assert_eq!(cfg.plugins.agents.claude.permission_mode, "inherit");
        assert_eq!(cfg.plugins.agents.codex.default_thinking, "");

        let claude_plugin = crate::plugins::registered("agent-claude").unwrap();
        claude_plugin
            .update(
                &mut cfg.plugins,
                None,
                Some(json!({
                    "permission_mode": "bypassPermissions",
                    "default_thinking": "high",
                    "allowed_tools": "Read,Edit",
                    "disallowed_tools": "Bash(rm:*)",
                    "extra_args": "--max-turns 8"
                })),
            )
            .unwrap();
        let codex_plugin = crate::plugins::registered("agent-codex").unwrap();
        codex_plugin
            .update(
                &mut cfg.plugins,
                Some(false),
                Some(json!({
                    "permission_mode": "readonly",
                    "default_thinking": "xhigh"
                })),
            )
            .unwrap();

        let saved = serde_json::to_string(&cfg).unwrap();
        let reloaded: HubConfig = serde_json::from_str(&saved).unwrap();
        assert_eq!(reloaded.theme, "dark");
        assert_eq!(reloaded.plugins.agents.claude.permission_mode, "bypassPermissions");
        assert_eq!(reloaded.plugins.agents.claude.default_thinking, "high");
        assert_eq!(reloaded.plugins.agents.claude.allowed_tools, "Read,Edit");
        assert_eq!(reloaded.plugins.agents.claude.disallowed_tools, "Bash(rm:*)");
        assert_eq!(reloaded.plugins.agents.claude.extra_args, "--max-turns 8");
        assert!(claude_plugin.enabled(&reloaded.plugins));
        assert!(!codex_plugin.enabled(&reloaded.plugins));
        assert_eq!(reloaded.plugins.agents.codex.permission_mode, "readonly");
        assert_eq!(reloaded.plugins.agents.codex.default_thinking, "xhigh");
        // Other agents remain untouched
        assert_eq!(reloaded.plugins.agents.pi.permission_mode, "inherit");
    }

    #[test]
    fn validation_rejects_bad_modes_embedded_thinking_and_unsafe_extra_args() {
        let mut cfg = PluginConfig::default();
        assert!(crate::plugins::registered("agent-claude")
            .unwrap()
            .update(&mut cfg, None, Some(json!({"permission_mode": "yolo"})))
            .is_err());
        assert!(crate::plugins::registered("agent-claude")
            .unwrap()
            .update(&mut cfg, None, Some(json!({"default_thinking": "ultra"})))
            .is_err());
        assert!(crate::plugins::registered("agent-agy")
            .unwrap()
            .update(&mut cfg, None, Some(json!({"default_thinking": "high"})))
            .is_err());
        assert!(split_extra_args("--dangerously-skip-permissions").is_err());
        assert!(split_extra_args("--permission-mode=bypassPermissions").is_err());
        assert!(split_extra_args("--foo; rm -rf /").is_err());
        assert!(split_extra_args("--foo \"unterminated").is_err());
        assert_eq!(
            split_extra_args("--max-turns 5 --verbose").unwrap(),
            vec!["--max-turns", "5", "--verbose"]
        );
        assert!(csv_tools("Read, --evil").is_err());
        assert_eq!(csv_tools(" Read , Edit , ").unwrap(), vec!["Read", "Edit"]);
    }

    #[test]
    fn resolve_helpers_prefer_turn_override_then_plugin_default() {
        let cfg = AgentPluginConfig {
            permission_mode: "acceptEdits".into(),
            default_thinking: "medium".into(),
            ..Default::default()
        };
        assert_eq!(resolve_permission_mode(None, &cfg), "acceptEdits");
        assert_eq!(resolve_permission_mode(Some("inherit"), &cfg), "acceptEdits");
        assert_eq!(resolve_permission_mode(Some("plan"), &cfg), "plan");
        assert_eq!(resolve_thinking(None, &cfg), Some("medium"));
        assert_eq!(resolve_thinking(Some("  "), &cfg), Some("medium"));
        assert_eq!(resolve_thinking(Some("max"), &cfg), Some("max"));
    }
}
