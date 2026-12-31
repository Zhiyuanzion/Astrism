//! Built-in backend plugins for the 6 managed coding agents.
//!
//! Each agent plugin owns its permission options, thinking levels, feature
//! flags, config validation and independent persistence under `HubConfig.plugins.agents`.

pub mod agy;
pub mod claude;
pub mod codex;
pub mod dsh;
pub mod kimi;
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
    pub kimi: AgentPluginConfig,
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
            "kimi" => Some(&self.kimi),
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
            "kimi" => Some(&mut self.kimi),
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
    pub slash_commands: Option<DiscoveryFn>,
    pub mentions: Option<DiscoveryFn>,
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
    /// Runtime bridge registered by the owning plugin (native uses its own loop).
    pub adapter: Option<fn() -> &'static dyn crate::commands::agents::AgentAdapter>,
    pub transcript: Option<crate::commands::transcripts::TranscriptSpec>,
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

pub type DiscoveryFn = fn(&std::path::Path, Option<&std::path::Path>, &mut usize, &mut Vec<Value>, &mut std::collections::HashSet<String>);

pub const ALL_SPECS: &[AgentPluginSpec] = &[
    claude::SPEC,
    codex::SPEC,
    pi::SPEC,
    omp::SPEC,
    agy::SPEC,
    dsh::SPEC,
    kimi::SPEC,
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

pub fn plugin_id_for(agent: &str) -> Option<&'static str> {
    spec_for(agent).map(|s| s.plugin_id)
}

/// A downloaded adapter manifest activates a matching compiled host bridge.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AgentPackage {
    pub id: String,
    pub api_version: u32,
    pub version: String,
    pub agent: String,
    pub bridge: String,
    /// Downloaded UI/adapter contract. Existing local/Registry bridges use
    /// native capabilities instead of pretending a package was downloaded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub definition: Option<Value>,
}

pub(crate) fn external_spec(id: &str) -> Option<&'static AgentPluginSpec> {
    ALL_SPECS.iter().find(|s| s.agent_key != "native" && s.plugin_id == id)
}

impl AgentPackage {
    // Existing managed adapters and official Registry installs already own their
    // integration; only a new market download needs to fetch the manifest.
    pub(crate) fn managed(spec: &AgentPluginSpec) -> Self {
        Self {
            id: spec.plugin_id.into(),
            api_version: 1,
            version: "1.0.0".into(),
            agent: spec.agent_key.into(),
            bridge: "astrism-managed".into(),
            definition: None,
        }
    }

    pub(crate) fn validate(&self, spec: &AgentPluginSpec) -> Result<(), String> {
        if self.id != spec.plugin_id || self.agent != spec.agent_key
            || self.api_version != 1 || self.bridge != "astrism-managed"
            || semver::Version::parse(&self.version).is_err() {
            return Err("适配器清单与当前 Astrism 版本不匹配".into());
        }
        if let Some(d) = &self.definition {
            let permissions = d["permissions"].as_array().ok_or("适配器缺少权限定义")?;
            let fields = d["fields"].as_array().ok_or("适配器缺少设置定义")?;
            if permissions.is_empty() || d["thinkingLevels"].as_array().is_none()
                || fields.is_empty() {
                return Err("适配器缺少必要的运行定义".into());
            }
            // Native validation remains the authority for actions/settings.
            // Keep UI declarations bound to real native permission modes and
            // known form shapes; the downloaded labels/options may evolve.
            for p in permissions {
                let mode = p["value"].as_str().ok_or("适配器权限格式错误")?;
                let native = spec.permissions.iter().find(|v| v.value == mode)
                    .ok_or("适配器声明了当前连接桥不支持的权限模式")?;
                if native.danger && p["danger"].as_bool() != Some(true) {
                    return Err("适配器缺少权限风险标记".into());
                }
            }
            for f in fields {
                if !matches!(f["key"].as_str(), Some("permission_mode" | "default_thinking" |
                    "cli_path" | "acp_adapter_path" | "force_legacy_connection" | "fast_mode" |
                    "allowed_tools" | "disallowed_tools" | "extra_args"))
                    || f["label"].as_str().is_none()
                    || !matches!(f["type"].as_str(), Some("text" | "checkbox" | "select")) {
                    return Err("适配器设置字段格式错误".into());
                }
            }
        }
        Ok(())
    }
}

pub(crate) async fn download_package(id: &str) -> Result<AgentPackage, String> {
    let spec = external_spec(id).ok_or("不是可下载的 Agent 适配器")?;
    let url = format!(
        "https://raw.githubusercontent.com/Zhiyuanzion/Astrism/main/market/{}/package-v1.json",
        spec.plugin_id
    );
    fetch_package(spec, &url).await
}

async fn fetch_package(spec: &AgentPluginSpec, url: &str) -> Result<AgentPackage, String> {
    let package: AgentPackage = super::http_client().get(url).send().await
        .map_err(|e| format!("下载适配器清单失败：{e}"))?
        .error_for_status().map_err(|e| format!("下载适配器清单失败：{e}"))?
        .json().await.map_err(|e| format!("无法读取适配器清单：{e}"))?;
    package.validate(spec)?;
    if package.definition.is_none() { return Err("下载的适配器缺少运行定义".into()); }
    Ok(package)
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
