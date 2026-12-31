//! First-class Kimi Code plugin. ACP provides the actual models and effort levels.
use super::{apply_patch, capabilities_value, settings_value, AgentPluginSpec, PermissionOption};
use crate::plugins::Plugin;

pub(crate) mod adapter;
mod kap;
mod slash;

pub const PERMISSIONS: &[PermissionOption] = &[
    PermissionOption { value: "inherit", label: "跟随 CLI", hint: "沿用 Kimi 当前权限模式", danger: false },
    PermissionOption { value: "default", label: "手动审批", hint: "按需询问工具权限", danger: false },
    PermissionOption { value: "plan", label: "计划模式", hint: "使用 Kimi 原生规划模式", danger: false },
    PermissionOption { value: "yolo", label: "自动执行", hint: "自动批准常规操作，敏感操作仍可能询问", danger: true },
    PermissionOption { value: "auto", label: "无人值守", hint: "自动执行并遵循 Kimi 的显式拒绝规则", danger: true },
];

pub const SPEC: AgentPluginSpec = AgentPluginSpec {
    slash_commands: Some(slash::collect),
    mentions: None,
    adapter: Some(|| &crate::commands::agents::kimi::Kimi),
    plugin_id: "agent-kimi",
    agent_key: "kimi",
    aliases: &["kimi-code"],
    dispatch_key: "kimi",
    galaxia_agent_type: "kimi",
    magpie_id: "kimi",
    display_name: "Kimi Code",
    full_name: "Kimi Code",
    transcript: Some(crate::commands::transcripts::kimi::SPEC),
    permissions: PERMISSIONS,
    thinking_levels: &[],
    thinking_embedded: false,
    supports_approvals: true,
    supports_streaming: true,
    supports_continue: true,
    continue_requires_cwd: true,
    supports_steer: true,
    supports_attachments: true,
    max_image_bytes: None,
    supports_native_system_prompt: false,
    supports_catalog: true,
    mcp_transport: "acp",
};

pub(in crate::plugins) const PLUGIN: Plugin = Plugin {
    after_configure: None,
    native_gateway: None,
    default_disabled: false,
    id: SPEC.plugin_id,
    commands: &["capabilities"],
    menu: &[],
    settings: |all| settings_value(&all.agents.kimi),
    configure: |all, patch| apply_patch(&SPEC, &mut all.agents.kimi, crate::plugins::decode(patch)?),
    invoke: |_state, all, command, _params| Box::pin(async move {
        match command {
            "capabilities" => Ok(capabilities_value(&SPEC, &all.agents.kimi)),
            _ => Err("不支持的命令".into()),
        }
    }),
    background: |_app, _all| Box::pin(async {}),
};
