//! Every supported coding agent implements [`AgentAdapter`]:
//! launch argv, non-interactive turn argv, output parsing, model catalog and
//! slash-command sources all live with the agent instead of match arms
//! scattered through the command layer.

use crate::commands::herdr::AgentTurnResult;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

#[path = "../../plugins/agents/agy/adapter.rs"]
pub mod agy;
#[path = "../../plugins/agents/claude/adapter.rs"]
pub mod claude;
#[path = "../../plugins/agents/codex/adapter.rs"]
pub mod codex;
#[path = "../../plugins/agents/dsh/adapter.rs"]
pub mod dsh;
pub mod generic;
pub(crate) use crate::plugins::agents::kimi::adapter as kimi;
#[path = "../../plugins/agents/omp/adapter.rs"]
pub mod omp;
#[path = "../../plugins/agents/pi/adapter.rs"]
pub mod pi;

/// One non-interactive turn request, already trimmed of panel concerns.
pub struct TurnSpec<'a> {
    pub agent_session_id: Option<&'a str>,
    pub model: Option<&'a str>,
    pub thinking: Option<&'a str>,
    pub ephemeral: bool,
    pub prompt: &'a str,
}

#[derive(Debug, Clone)]
pub struct CatalogModel {
    pub id: String,
    pub label: String,
    pub sub: String,
    /// Empty when the model cannot think; otherwise ordered level ids.
    pub thinking: Vec<String>,
}

impl CatalogModel {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id, "label": self.label,
            "sub": self.sub, "thinking": self.thinking,
        })
    }
}

#[derive(Debug, Clone, Default)]
pub struct CatalogResult {
    pub models: Vec<CatalogModel>,
    /// The reasoning level is part of the model id (agy): no separate control.
    pub thinking_embedded: bool,
    pub source: String,
}

impl CatalogResult {
    pub fn to_json(&self) -> Value {
        json!({
            "models": self.models.iter().map(|m| m.to_json()).collect::<Vec<_>>(),
            "thinking_embedded": self.thinking_embedded,
            "source": self.source,
        })
    }
}

pub struct PredictionSample<'a> {
    pub session: &'a crate::commands::herdr::AgentChatSession,
    pub prompt: &'a str,
    pub model: Option<&'a str>,
    pub thinking: Option<&'a str>,
    pub permission_mode: Option<&'a str>,
    pub plugin_cfg: &'a crate::plugins::agents::AgentPluginConfig,
    pub mcp: Option<&'a crate::mcp_bridge::McpBridge>,
    pub static_system_prompt: Option<&'a str>,
    pub timeout_secs: u64,
    pub cancel_rx: tokio::sync::watch::Receiver<bool>,
}

pub trait AgentAdapter: Send + Sync {
    /// Input prediction supplied by the agent itself, not a Spark request.
    fn owns_input_prediction(&self) -> bool { false }
    /// Optional full-context prediction transport owned by this adapter.
    fn boost_strategy(&self) -> Option<(&'static str, &'static str)> { None }
    fn boost_sample<'a>(&self, _sample: PredictionSample<'a>) -> Option<futures_util::future::BoxFuture<'a, Result<String, String>>> { None }
    /// Canonical key (`pi`, `codex`, `agy`, `omp`).
    fn key(&self) -> &'static str;
    /// Alternative keys this adapter answers to (e.g. `antigravity` → agy).
    fn aliases(&self) -> &'static [&'static str] {
        &[]
    }
    /// Interactive terminal launcher (herdr terminal.run argv).
    fn terminal_launch(&self, model: Option<&str>) -> Vec<String>;
    /// Configured terminal launch when the adapter has a specialized executable.
    fn terminal_launch_with_config(&self, model: Option<&str>, _cfg: &crate::plugins::agents::AgentPluginConfig) -> Result<Vec<String>, String> {
        Ok(self.terminal_launch(model))
    }
    /// Native ACP policy owned by a managed adapter, rather than a registry CLI.
    fn native_acp(&self) -> Option<&'static crate::commands::approvals::acp::NativeAcp> { None }
    /// Whether this plugin speaks ACP natively without external extension adapters.
    fn builtin_acp(&self) -> bool { self.native_acp().is_some() }
    /// Whether an explicitly configured `acp_adapter_path` extension may be launched.
    fn supports_acp_extension(&self) -> bool { false }
    /// Plugin-owned launch construction for an ACP extension or native profile.
    fn acp_extension_launch(
        &self,
        _cfg: &crate::plugins::agents::AgentPluginConfig,
        _mode: &str,
    ) -> Option<crate::commands::approvals::acp::Launch> {
        None
    }
    /// Map a logical permission mode to this adapter's ACP registry mode.
    /// `Some(None)` means use the adapter default, `None` means unsupported.
    fn acp_registry_mode(&self, _mode: &str) -> Option<Option<String>> { None }
    /// Validate/normalize a plugin-specific setting key. `None` removes the key.
    fn normalize_setting(&self, _key: &str, value: &Value) -> Result<Option<Value>, String> {
        default_normalize_setting(value)
    }
    /// Non-interactive turn argv; `pi_ext` is the panel's subagent extension
    /// for agents that support pi extensions.
    fn turn_argv(&self, spec: &TurnSpec, pi_entry: Option<&str>, pi_ext: Option<&Path>) -> Vec<String>;
    /// Non-interactive turn argv with the agent's built-in plugin configuration applied.
    fn turn_argv_with_config(
        &self,
        spec: &TurnSpec,
        pi_entry: Option<&str>,
        pi_ext: Option<&Path>,
        _plugin_cfg: &crate::plugins::agents::AgentPluginConfig,
    ) -> Result<Vec<String>, String> {
        Ok(self.turn_argv(spec, pi_entry, pi_ext))
    }
    /// Append a verified native system/developer prompt flag to turn argv.
    fn append_system_prompt(&self, _argv: &mut Vec<String>, _prompt: &str) {}
    /// The turn streams structured stdout events (direct child process) instead
    /// of returning everything at exit via machine.exec.
    fn streams(&self) -> bool {
        false
    }
    /// Parse non-streaming stdout into a turn result (text adapters: stdout is the reply).
    fn parse_turn_output(
        &self,
        stdout: &str,
        fallback_session: Option<&str>,
        fallback: &AgentTurnResult,
    ) -> AgentTurnResult;
    /// Discover the adapter's model catalogue using its own protocol and local configuration.
    fn model_catalog<'a>(&'a self, _state: &'a crate::models::AppState) -> Option<futures_util::future::BoxFuture<'a, Result<Value, String>>> { None }
    fn configured_model(&self) -> (Option<String>, Option<String>) { (None, None) }
    /// argv to fetch the model catalog, when the agent offers one.
    fn catalog_argv(&self) -> Option<Vec<String>> {
        None
    }
    /// Parse catalog stdout.
    fn parse_catalog(&self, _stdout: &str) -> CatalogResult {
        CatalogResult::default()
    }
    /// Sync catalog (no subprocess), when the agent has no list command.
    fn catalog_static(&self) -> Option<CatalogResult> {
        None
    }
    /// Candidate paths of the agent's own slash-command reference document.
    fn slash_doc_candidates(&self, pi_entry: Option<&str>) -> Vec<PathBuf> {
        let _ = pi_entry;
        Vec::new()
    }

    /// Managed collaboration transport, if this agent has its own native
    /// cross-agent API instead of the generic subprocess path.
    fn headless_transport(&self) -> Option<&'static str> { None }
    fn headless_injected_mcp(&self) -> bool { true }

    #[allow(clippy::too_many_arguments)]
    fn headless_turn<'a>(
        &self,
        _state: &'a crate::models::AppState,
        _cwd: Option<&'a str>,
        _native_session: Option<&'a str>,
        _model: Option<&'a str>,
        _thinking: Option<&'a str>,
        _ephemeral: bool,
        _prompt: &'a str,
        _prepared: &'a crate::commands::agent_engine::PreparedTurnContext,
    ) -> Option<futures_util::future::BoxFuture<'a, Result<AgentTurnResult, String>>> { None }

    /// Terminal program stem used for matching live terminals to this adapter.
    fn matches_program(&self, program: &str) -> bool {
        program == self.key() || self.aliases().contains(&program)
    }
    /// In-process runtime (Aureole native loop) rather than an external CLI subprocess.
    fn in_process_runtime(&self) -> bool { false }
    /// Commit turn context when a non-streaming turn produces its final result.
    fn commit_context_on_turn_result(&self) -> bool { self.streams() }
    /// Launch locally via direct native binary instead of Herdr machine.exec.
    fn uses_native_project_exec(&self) -> bool { false }
    fn project_cwd_exec_flag(&self) -> Option<&'static str> { None }
    #[cfg(windows)]
    fn windows_native_program(&self, bin: PathBuf, _modules: &Path) -> Result<(PathBuf, Option<PathBuf>), String> {
        Ok((bin, None))
    }
    fn resolve_launch_argv0(&self, _configured_cli: Option<&str>, argv0: &str) -> (PathBuf, Vec<String>) {
        (PathBuf::from(argv0), Vec::new())
    }
    /// `pi_entry` script path argument is consumed by turn_argv and replaces argv0 on Windows.
    fn uses_entry_script(&self) -> bool { false }
    fn overrides_cli_argv0(&self) -> bool { true }
    fn windows_shim_exe(&self) -> Option<&'static str> { None }
    fn windows_shim_script(&self) -> Option<&'static str> { None }
    fn inject_mcp_bridge_args(
        &self,
        _bridge: &crate::mcp_bridge::McpBridge,
        _session_id: &str,
        _argv: &mut Vec<String>,
    ) -> Result<Option<crate::mcp_bridge::TempMcpConfig>, String> { Ok(None) }
    fn check_turn_stdout(&self, _stdout: &str) -> Result<(), String> { Ok(()) }
    fn is_pending_history_chat(&self, _chat: &crate::commands::herdr::AgentChatSession) -> bool { false }
    fn supports_native_fork(&self) -> bool { false }
    fn keeps_image_path_in_receipt(&self) -> bool { false }
    fn escapes_positional_at_prompt(&self) -> bool { false }
    fn uses_rpc_streaming(&self) -> bool { false }
    fn rpc_strip_double_dash(&self) -> bool { false }
    fn custom_streaming_loop(&self) -> bool { false }
    fn streaming_entry_script(&self, _configured_cli: Option<&str>) -> Result<Option<String>, String> { Ok(None) }
    fn groups_external_usage_by_session(&self) -> bool { false }
    fn refills_missing_usage_parts(&self) -> bool { false }
}

pub fn normalize_agent_key(raw: &str) -> String {
    let mut key = raw.trim().to_lowercase();
    if let Some(rest) = key.strip_prefix("custom:") {
        key = rest.to_string();
    }
    key
}

/// Registry lookup; unknown keys fall back to a generic adapter that treats
/// the key as the executable name and stdout as the reply.
pub fn adapter_for(agent: &str) -> &'static dyn AgentAdapter {
    crate::plugins::agents::spec_for(agent)
        .and_then(|spec| spec.adapter)
        .map(|adapter| adapter())
        .unwrap_or(&generic::Generic)
}

pub(crate) fn default_normalize_setting(value: &Value) -> Result<Option<Value>, String> {
    match value {
        Value::Null => Ok(None),
        Value::Bool(_) | Value::Number(_) => Ok(Some(value.clone())),
        Value::String(s) if s.len() <= 65536 => Ok(Some(value.clone())),
        _ => Err("插件自定义配置值无效或过长".into()),
    }
}

pub fn agent_matches_terminal(term_program: &str, agent_type: &str) -> bool {
    let wanted = normalize_agent_key(agent_type);
    let adapter = adapter_for(&wanted);
    if adapter.key().is_empty() {
        // Unknown agent: match by the key itself (argv[0] stem).
        return term_program.to_lowercase() == wanted;
    }
    adapter.matches_program(&term_program.to_lowercase())
}

/// Build turn argv through the registry; unknown agents run their own key as
/// the executable followed by the prompt.
pub fn turn_argv_for(
    agent: &str,
    spec: &TurnSpec,
    pi_entry: Option<&str>,
    pi_ext: Option<&Path>,
) -> Vec<String> {
    let key = normalize_agent_key(agent);
    let adapter = adapter_for(&key);
    let mut argv = if adapter.key().is_empty() {
        vec![key.clone()]
    } else {
        Vec::new()
    };
    argv.extend(adapter.turn_argv(spec, pi_entry, pi_ext));
    argv
}

/// Build turn argv through the registry with the built-in agent plugin config applied.
pub fn turn_argv_for_with_config(
    agent: &str,
    spec: &TurnSpec,
    pi_entry: Option<&str>,
    pi_ext: Option<&Path>,
    plugin_cfg: &crate::plugins::agents::AgentPluginConfig,
) -> Result<Vec<String>, String> {
    let key = normalize_agent_key(agent);
    let adapter = adapter_for(&key);
    let mut argv = if adapter.key().is_empty() {
        vec![key.clone()]
    } else {
        Vec::new()
    };
    argv.extend(adapter.turn_argv_with_config(spec, pi_entry, pi_ext, plugin_cfg)?);
    Ok(argv)
}

/// Build turn argv through the registry with plugin config and an optional system prompt.
pub fn turn_argv_for_with_options(
    agent: &str,
    spec: &TurnSpec,
    pi_entry: Option<&str>,
    pi_ext: Option<&Path>,
    plugin_cfg: &crate::plugins::agents::AgentPluginConfig,
    system_prompt: Option<&str>,
) -> Result<Vec<String>, String> {
    let mut argv = turn_argv_for_with_config(agent, spec, pi_entry, pi_ext, plugin_cfg)?;
    if let Some(prompt) = system_prompt.map(str::trim).filter(|s| !s.is_empty()) {
        adapter_for(agent).append_system_prompt(&mut argv, prompt);
    }
    Ok(argv)
}
