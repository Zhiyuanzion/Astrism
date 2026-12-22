//! Built-in backend plugin for Antigravity (`agent-agy`).

use super::{
    apply_patch, capabilities_value, settings_value, split_extra_args, AgentPluginConfig,
    AgentPluginSpec, PermissionOption,
};
use crate::plugins::Plugin;

pub const PERMISSIONS: &[PermissionOption] = &[
    PermissionOption {
        value: "inherit",
        label: "跟随默认",
        hint: "沿用 Antigravity CLI 默认策略",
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
        hint: "使用 Antigravity 默认执行策略",
        danger: false,
    },
    PermissionOption {
        value: "yolo",
        label: "完全放开",
        hint: "自动放行全部操作（高风险）",
        danger: true,
    },
];

pub const SPEC: AgentPluginSpec = AgentPluginSpec {
    plugin_id: "agent-agy",
    agent_key: "agy",
    permissions: PERMISSIONS,
    thinking_levels: &[],
    thinking_embedded: true,
    supports_approvals: false,
    supports_streaming: false,
    mcp_transport: "env",
};

pub fn extra_turn_args(plugin_cfg: &AgentPluginConfig) -> Vec<String> {
    split_extra_args(&plugin_cfg.extra_args).unwrap_or_default()
}

pub(in crate::plugins) const PLUGIN: Plugin = Plugin {
    id: SPEC.plugin_id,
    commands: &["capabilities"],
    menu: &[],
    settings: |all| settings_value(&all.agents.agy),
    configure: |all, patch| apply_patch(&SPEC, &mut all.agents.agy, crate::plugins::decode(patch)?),
    invoke: |_state, all, command, _params| {
        Box::pin(async move {
            match command {
                "capabilities" => Ok(capabilities_value(&SPEC, &all.agents.agy)),
                _ => Err("不支持的命令".into()),
            }
        })
    },
    background: |_app, _all| Box::pin(async {}),
};
