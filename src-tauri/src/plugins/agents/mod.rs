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
pub mod aureole;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct AgentPluginConfig {
    pub permission_mode: String,
    pub default_thinking: String,
    pub cli_path: String,
    pub acp_adapter_path: String,
    pub force_legacy_connection: bool,
    pub fast_mode: bool,
    pub allowed_tools: String,
    pub disallowed_tools: String,
    pub extra_args: String,
    pub lsp_servers: String,
}

impl Default for AgentPluginConfig {
    fn default() -> Self {
        Self {
            permission_mode: "inherit".to_string(),
            default_thinking: String::new(),
            cli_path: String::new(),
            acp_adapter_path: String::new(),
            force_legacy_connection: false,
            fast_mode: false,
            allowed_tools: String::new(),
            disallowed_tools: String::new(),
            extra_args: String::new(),
            lsp_servers: String::new(),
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
    pub native: AgentPluginConfig,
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
            "native" => Some(&self.native),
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
            "native" => Some(&mut self.native),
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
    pub acp_adapter_path: Option<String>,
    pub force_legacy_connection: Option<bool>,
    pub fast_mode: Option<bool>,
    pub allowed_tools: Option<String>,
    pub disallowed_tools: Option<String>,
    pub extra_args: Option<String>,
    pub lsp_servers: Option<String>,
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
        ("ASTRISM_MCP_URL", url.to_string()),
        ("ASTRISM_MCP_TOKEN", token.to_string()),
        ("ASTRISM_SESSION_ID", session_id.trim().to_string()),
    ]
}

#[derive(Debug, Clone, Copy)]
pub struct AgentPluginSpec {
    pub plugin_id: &'static str,
    pub agent_key: &'static str,
    pub aliases: &'static [&'static str],
    /// Key emitted by `herdr_list_agents` and accepted by chat/herdr dispatch.
    pub dispatch_key: &'static str,
    /// Canonical `GalaxiaMember.agent_type` used by Galaxia group rooms.
    pub galaxia_agent_type: &'static str,
    /// Agent identifier in Magpie Library (`library.json`).
    pub magpie_id: &'static str,
    /// Short display label (e.g. `Claude`, `Antigravity`).
    pub display_name: &'static str,
    /// Full descriptive name (e.g. `Claude Code`, `Antigravity`).
    pub full_name: &'static str,
    /// Priority rank when selecting a Hive lead agent (smaller = higher priority).
    pub lead_priority: u8,
    pub permissions: &'static [PermissionOption],
    pub thinking_levels: &'static [&'static str],
    pub thinking_embedded: bool,
    pub supports_approvals: bool,
    pub supports_streaming: bool,
    pub supports_continue: bool,
    pub continue_requires_cwd: bool,
    pub supports_steer: bool,
    pub supports_attachments: bool,
    pub max_image_bytes: Option<u64>,
    pub supports_native_system_prompt: bool,
    pub supports_catalog: bool,
    pub mcp_transport: &'static str,
}

pub const ALL_SPECS: &[AgentPluginSpec] = &[
    claude::SPEC,
    codex::SPEC,
    pi::SPEC,
    omp::SPEC,
    agy::SPEC,
    dsh::SPEC,
    aureole::SPEC,
];

fn matches_spec(spec: &AgentPluginSpec, normalized: &str) -> bool {
    spec.agent_key == normalized
        || spec.dispatch_key == normalized
        || spec.magpie_id == normalized
        || spec
            .galaxia_agent_type
            .strip_prefix("custom:")
            .unwrap_or(spec.galaxia_agent_type)
            == normalized
        || spec.display_name.eq_ignore_ascii_case(normalized)
        || spec.full_name.eq_ignore_ascii_case(normalized)
        || spec.aliases.iter().any(|a| a.eq_ignore_ascii_case(normalized))
}

/// Map any known agent key or alias (`antigravity`, `claude-code`, `custom:omp`, ...)
/// to its canonical plugin agent key.
pub fn canonical_key(raw: &str) -> Option<&'static str> {
    let mut key = raw.trim().to_ascii_lowercase();
    if let Some(rest) = key.strip_prefix("custom:") {
        key = rest.trim().to_string();
    }
    if key.is_empty() {
        return None;
    }
    ALL_SPECS
        .iter()
        .find(|s| matches_spec(s, &key))
        .map(|s| s.agent_key)
}

pub fn spec_for(agent: &str) -> Option<&'static AgentPluginSpec> {
    let key = canonical_key(agent)?;
    ALL_SPECS.iter().find(|s| s.agent_key == key)
}

pub fn spec_for_magpie_id(id: &str) -> Option<&'static AgentPluginSpec> {
    let norm = id.trim().to_ascii_lowercase();
    if norm.is_empty() {
        return None;
    }
    ALL_SPECS.iter().find(|s| s.magpie_id == norm)
}

pub fn lead_priority_specs() -> Vec<&'static AgentPluginSpec> {
    let mut list: Vec<&'static AgentPluginSpec> = ALL_SPECS.iter().collect();
    list.sort_by_key(|s| s.lead_priority);
    list
}

pub fn plugin_id_for(agent: &str) -> Option<&'static str> {
    spec_for(agent).map(|s| s.plugin_id)
}

pub fn capabilities_value(spec: &AgentPluginSpec, cfg: &AgentPluginConfig) -> Value {
    let configured = cfg.permission_mode.trim();
    let default_permission = if !configured.is_empty()
        && spec.permissions.iter().any(|p| p.value == configured)
    {
        configured
    } else {
        spec.permissions
            .first()
            .map(|p| p.value)
            .unwrap_or("inherit")
    };
    json!({
        "agent_key": spec.agent_key,
        "dispatch_key": spec.dispatch_key,
        "magpie_id": spec.magpie_id,
        "display_name": spec.display_name,
        "full_name": spec.full_name,
        "aliases": spec.aliases,
        "permissions": spec.permissions,
        "thinking_levels": spec.thinking_levels,
        "thinking_embedded": spec.thinking_embedded,
        "supports_approvals": spec.supports_approvals,
        "supports_streaming": spec.supports_streaming,
        "supports_continue": spec.supports_continue,
        "continue_requires_cwd": spec.continue_requires_cwd,
        "supports_steer": spec.supports_steer,
        "supports_attachments": spec.supports_attachments,
        "max_image_bytes": spec.max_image_bytes,
        "supports_native_system_prompt": spec.supports_native_system_prompt,
        "supports_catalog": spec.supports_catalog,
        "mcp_transport": spec.mcp_transport,
        "default_permission": default_permission,
        "default_thinking": cfg.default_thinking.trim(),
        "fast_mode": cfg.fast_mode,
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
        "acp_adapter_path": cfg.acp_adapter_path,
        "force_legacy_connection": cfg.force_legacy_connection,
        "fast_mode": cfg.fast_mode,
        "allowed_tools": cfg.allowed_tools,
        "disallowed_tools": cfg.disallowed_tools,
        "extra_args": cfg.extra_args,
        "lsp_servers": cfg.lsp_servers,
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
        let fallback = spec.permissions.first().map(|p| p.value).unwrap_or("inherit");
        let mode = if mode.is_empty() { fallback } else { mode };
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
    if let Some(path) = patch.acp_adapter_path {
        let path = path.trim();
        if !path.is_empty() && (!std::path::Path::new(path).is_absolute()
            || path.chars().any(char::is_control))
        {
            return Err("ACP 适配器必须是本机文件的绝对路径".into());
        }
        cfg.acp_adapter_path = path.to_string();
    }
    if let Some(force_legacy) = patch.force_legacy_connection {
        cfg.force_legacy_connection = force_legacy;
    }
    if let Some(fast_mode) = patch.fast_mode {
        if spec.agent_key == "codex" {
            cfg.fast_mode = fast_mode;
        } else if fast_mode {
            return Err("只有 Codex 支持快速模式".into());
        }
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
    if let Some(raw) = patch.lsp_servers {
        if spec.agent_key == "native" {
            cfg.lsp_servers = crate::commands::aureole_agent::lsp::normalize_config(&raw)?;
        } else if !raw.trim().is_empty() { return Err("只有 Aureole 支持此 LSP 配置".into()); }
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
    fn all_builtin_agents_are_registered_and_report_capabilities() {
        let cfg = PluginConfig::default();
        for spec in ALL_SPECS {
            let agent = spec.agent_key;
            let expected_id = spec.plugin_id;
            assert_eq!(expected_id, format!("agent-{agent}"));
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
                "acp_adapter_path",
                "force_legacy_connection",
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
            assert!(caps["supports_continue"].is_boolean());
            assert!(caps["continue_requires_cwd"].is_boolean());
            assert!(caps["supports_steer"].is_boolean());
            assert!(caps["supports_attachments"].is_boolean());
            assert!(caps["supports_native_system_prompt"].is_boolean());
            assert!(caps["supports_catalog"].is_boolean());
            let expected_default = spec_for(agent)
                .and_then(|s| s.permissions.first())
                .map(|p| p.value)
                .unwrap_or("inherit");
            assert_eq!(caps["default_permission"], expected_default);
            assert_eq!(caps["default_thinking"], "");
        }
        assert_eq!(
            lead_priority_specs()
                .iter()
                .map(|s| s.agent_key)
                .collect::<Vec<_>>(),
            vec!["codex", "claude", "pi", "omp", "agy", "dsh", "native"]
        );
        assert_eq!(plugin_id_for("antigravity"), Some("agent-agy"));
        for alias in ["native", "Astrism Native", "astrism-native", "Aureole", "Astrism Aureole", "astrism-aureole", "Aster", "Astrism Aster", "astrism-aster"] {
            assert_eq!(canonical_key(alias), Some("native"));
            assert_eq!(plugin_id_for(alias), Some("agent-native"));
            assert_eq!(spec_for(alias).unwrap().display_name, "Aureole");
        }
        assert_eq!(capabilities_for("native", &cfg).unwrap()["default_permission"], "confirm");
        assert_eq!(
            spec_for_magpie_id("antigravity").map(|s| s.agent_key),
            Some("agy")
        );
        assert_eq!(canonical_key("Claude Code"), Some("claude"));
        assert_eq!(canonical_key("cc"), Some("claude"));
        assert_eq!(canonical_key("oh-my-pi"), Some("omp"));
        assert_eq!(canonical_key("deepseek"), Some("dsh"));
        assert!(spec_for("agy").unwrap().supports_streaming);
        assert!(spec_for("agy").unwrap().supports_continue);
        assert!(!spec_for("agy").unwrap().continue_requires_cwd);
        assert!(!spec_for("dsh").unwrap().supports_continue);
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
