//! Built-in backend plugin for Antigravity (`agent-agy`).

use super::{
    apply_patch, capabilities_value, settings_value, split_extra_args, AgentPluginConfig,
    AgentPluginSpec, PermissionOption,
};
use crate::plugins::Plugin;

pub const PERMISSIONS: &[PermissionOption] = &[
    PermissionOption {
        value: "auto",
        label: "自动 (Auto)",
        hint: "传入 --mode auto，由 Antigravity 自动判定执行与权限边界",
        danger: false,
    },
    PermissionOption {
        value: "accept-edits",
        label: "自动允许编辑",
        hint: "传入 --mode accept-edits，自动放行文件编辑操作",
        danger: false,
    },
    PermissionOption {
        value: "plan",
        label: "仅规划 (Plan)",
        hint: "传入 --mode plan，只读分析与规划方案，不直接修改文件",
        danger: false,
    },
    PermissionOption {
        value: "sandbox",
        label: "沙箱受限",
        hint: "传入 --sandbox，在受限终端沙箱中运行",
        danger: false,
    },
    PermissionOption {
        value: "turbo",
        label: "Turbo（全部放行）",
        hint: "传入 --dangerously-skip-permissions，自动放行全部工具权限请求（高风险）",
        danger: true,
    },
];

mod discovery;

pub const SPEC: AgentPluginSpec = AgentPluginSpec {
    slash_commands: Some(discovery::slash_commands),
    mentions: Some(discovery::mentions),
    adapter: Some(|| &crate::commands::agents::agy::Agy),
    plugin_id: "agent-agy",
    agent_key: "agy",
    aliases: &["antigravity", "google antigravity", "agy-cli"],
    dispatch_key: "antigravity",
    galaxia_agent_type: "antigravity",
    magpie_id: "antigravity",
    display_name: "Antigravity",
    full_name: "Antigravity",
    transcript: Some(crate::commands::transcripts::agy_transcript::SPEC),
    permissions: PERMISSIONS,
    thinking_levels: &[],
    thinking_embedded: true,
    supports_approvals: true,
    supports_streaming: true,
    supports_continue: true,
    continue_requires_cwd: false,
    supports_steer: true,
    supports_attachments: true,
    max_image_bytes: None,
    supports_native_system_prompt: false,
    supports_catalog: true,
    mcp_transport: "env",
};

pub fn extra_turn_args(plugin_cfg: &AgentPluginConfig) -> Vec<String> {
    let mut args = Vec::new();
    match super::resolve_permission_mode(None, plugin_cfg) {
        "" | "inherit" | "standard" | "auto" => {
            args.push("--mode".into());
            args.push("auto".into());
        }
        "accept-edits" => {
            args.push("--mode".into());
            args.push("accept-edits".into());
        }
        "plan" | "readonly" => {
            args.push("--mode".into());
            args.push("plan".into());
        }
        "sandbox" => {
            args.push("--sandbox".into());
        }
        "turbo" | "yolo" => {
            args.push("--dangerously-skip-permissions".into());
        }
        _ => {}
    }
    if let Ok(extra) = split_extra_args(&plugin_cfg.extra_args) {
        args.extend(extra);
    }
    args
}

pub(in crate::plugins) const PLUGIN: Plugin = Plugin {
    after_configure: None,
    native_gateway: None,
    default_disabled: false,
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
