//! Built-in backend plugin for DeepSeek Harness (`agent-dsh`).

use super::{
    apply_patch, capabilities_value, settings_value, split_extra_args, AgentPluginConfig,
    AgentPluginSpec, PermissionOption,
};
use crate::plugins::Plugin;

pub const PERMISSIONS: &[PermissionOption] = &[
    PermissionOption {
        value: "inherit",
        label: "跟随默认",
        hint: "沿用 DSH 默认策略",
        danger: false,
    },
    PermissionOption {
        value: "readonly",
        label: "只读模式",
        hint: "仅允许读取与分析",
        danger: false,
    },
    PermissionOption {
        value: "standard",
        label: "标准模式",
        hint: "使用 DSH 默认执行策略",
        danger: false,
    },
    PermissionOption {
        value: "yolo",
        label: "完全放开",
        hint: "允许全部操作（高风险）",
        danger: true,
    },
];

mod discovery;

pub const SPEC: AgentPluginSpec = AgentPluginSpec {
    slash_commands: Some(discovery::slash_commands),
    mentions: Some(discovery::mentions),
    adapter: Some(|| &crate::commands::agents::dsh::Dsh),
    plugin_id: "agent-dsh",
    agent_key: "dsh",
    aliases: &["deepseek"],
    dispatch_key: "dsh",
    galaxia_agent_type: "dsh",
    magpie_id: "dsh",
    display_name: "DSH",
    full_name: "DSH",
    transcript: None,
    permissions: PERMISSIONS,
    thinking_levels: &[],
    thinking_embedded: false,
    supports_approvals: false,
    supports_streaming: false,
    supports_continue: false,
    continue_requires_cwd: true,
    supports_steer: false,
    supports_attachments: false,
    max_image_bytes: None,
    supports_native_system_prompt: false,
    supports_catalog: false,
    mcp_transport: "env",
};

pub fn extra_turn_args(plugin_cfg: &AgentPluginConfig) -> Vec<String> {
    split_extra_args(&plugin_cfg.extra_args).unwrap_or_default()
}

pub(in crate::plugins) const PLUGIN: Plugin = Plugin {
    after_configure: None,
    native_gateway: None,
    default_disabled: false,
    id: SPEC.plugin_id,
    commands: &["capabilities"],
    menu: &[],
    settings: |all| settings_value(&all.agents.dsh),
    configure: |all, patch| apply_patch(&SPEC, &mut all.agents.dsh, crate::plugins::decode(patch)?),
    invoke: |_state, all, command, _params| {
        Box::pin(async move {
            match command {
                "capabilities" => Ok(capabilities_value(&SPEC, &all.agents.dsh)),
                _ => Err("不支持的命令".into()),
            }
        })
    },
    background: |_app, _all| Box::pin(async {}),
};
