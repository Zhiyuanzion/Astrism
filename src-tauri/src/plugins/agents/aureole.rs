//! In-process model-gateway agent; independent of Stella and all CLI adapters.
use super::{apply_patch, capabilities_value, settings_value, AgentPluginSpec, PermissionOption};
use crate::plugins::Plugin;

pub static AUREOLE_ADAPTER: AureoleAdapter = AureoleAdapter;
pub struct AureoleAdapter;

impl crate::commands::agents::AgentAdapter for AureoleAdapter {
    fn in_process_runtime(&self) -> bool { true }

    fn key(&self) -> &'static str {
        "native"
    }

    fn terminal_launch(&self, _model: Option<&str>) -> Vec<String> {
        Vec::new()
    }

    fn turn_argv(
        &self,
        _spec: &crate::commands::agents::TurnSpec,
        _pi_entry: Option<&str>,
        _pi_ext: Option<&std::path::Path>,
    ) -> Vec<String> {
        Vec::new()
    }

    fn parse_turn_output(
        &self,
        _stdout: &str,
        _fallback_session: Option<&str>,
        fallback: &crate::commands::herdr::AgentTurnResult,
    ) -> crate::commands::herdr::AgentTurnResult {
        fallback.clone()
    }

    fn normalize_setting(
        &self,
        key: &str,
        value: &serde_json::Value,
    ) -> Result<Option<serde_json::Value>, String> {
        if key == "lsp_servers" {
            let raw = value.as_str().ok_or("LSP 配置必须是字符串")?;
            let normalized = crate::commands::aureole_agent::lsp::normalize_config(raw)?;
            return Ok(Some(serde_json::json!(normalized)));
        }
        crate::commands::agents::default_normalize_setting(value)
    }
}

pub const PERMISSIONS: &[PermissionOption] = &[
    PermissionOption { value: "confirm", label: "变更审批", hint: "查询自动执行；文件写入、命令或插件变更仅本次确认", danger: false },
    PermissionOption { value: "acceptEdits", label: "自动编辑", hint: "文件写入自动执行，命令、插件变更和派发仍需确认", danger: false },
    PermissionOption { value: "auto", label: "自动执行", hint: "文件写入、本机命令、插件变更和派发均不逐次询问。命令不在沙箱内运行", danger: true },
    PermissionOption { value: "readonly", label: "只读", hint: "仅查询和展示，不执行变更或派发", danger: false },
];
mod discovery;

pub const SPEC: AgentPluginSpec = AgentPluginSpec {
    slash_commands: Some(discovery::slash_commands),
    mentions: None,
    adapter: Some(|| &AUREOLE_ADAPTER),
    plugin_id: "agent-native", agent_key: "native", aliases: &["aureole", "astrism-aureole", "astrism aureole", "aster", "astrism-aster", "astrism aster", "astrism-native", "astrism native"],
    dispatch_key: "native", galaxia_agent_type: "native", magpie_id: "native",
    display_name: "Aureole", full_name: "Aureole",
    permissions: PERMISSIONS,
    thinking_levels: &["low", "medium", "high", "xhigh", "max", "ultra"],
    thinking_embedded: false, supports_approvals: true, supports_streaming: true,
    supports_continue: true, continue_requires_cwd: true, supports_steer: false,
    supports_attachments: false, max_image_bytes: None,
    supports_native_system_prompt: true, supports_catalog: true, mcp_transport: "none",
};
pub(in crate::plugins) const PLUGIN: Plugin = Plugin {
    after_configure: None,
    native_gateway: None,
    default_disabled: false,
    id: SPEC.plugin_id, commands: &["capabilities"], menu: &[],
    settings: |all| settings_value(&all.agent_config(SPEC.agent_key)),
    configure: |all, patch| apply_patch(&SPEC, all.agents.get_mut(SPEC.agent_key).expect("Aureole config"), crate::plugins::decode(patch)?),
    invoke: |_state, all, command, _params| Box::pin(async move {
        match command {
            "capabilities" => Ok(capabilities_value(&SPEC, &all.agent_config(SPEC.agent_key))),
            _ => Err("不支持的命令".into()),
        }
    }),
    background: |_app, _all| Box::pin(async {}),
};
