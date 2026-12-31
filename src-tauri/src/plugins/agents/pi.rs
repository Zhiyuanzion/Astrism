//! Built-in backend plugin for Pi (`agent-pi`).

use super::{
    apply_patch, capabilities_value, csv_tools, resolve_permission_mode, settings_value,
    split_extra_args, AgentPluginConfig, AgentPluginSpec, PermissionOption,
};
use crate::plugins::Plugin;

pub const THINKING_LEVELS: [&str; 6] = ["off", "minimal", "low", "medium", "high", "xhigh"];
pub const READONLY_TOOLS: &str = "read,grep,find,ls";

pub const PERMISSIONS: &[PermissionOption] = &[
    PermissionOption {
        value: "inherit",
        label: "跟随默认",
        hint: "沿用 Pi 本地 settings.json 配置",
        danger: false,
    },
    PermissionOption {
        value: "readonly",
        label: "只读模式",
        hint: "通过 --tools read,grep,find,ls 限制为只读工具",
        danger: false,
    },
    PermissionOption {
        value: "standard",
        label: "标准模式",
        hint: "使用 Pi 默认工具集（可按插件 allowed_tools 过滤）",
        danger: false,
    },
    PermissionOption {
        value: "yolo",
        label: "完全放开",
        hint: "启用完整工具能力，不做额外限制（高风险）",
        danger: true,
    },
];

mod discovery;

pub const SPEC: AgentPluginSpec = AgentPluginSpec {
    slash_commands: Some(discovery::slash_commands),
    mentions: Some(discovery::mentions),
    adapter: Some(|| &crate::commands::agents::pi::Pi),
    plugin_id: "agent-pi",
    agent_key: "pi",
    aliases: &["pi-agent", "pi coding agent"],
    dispatch_key: "pi",
    galaxia_agent_type: "pi",
    magpie_id: "pi",
    display_name: "Pi",
    full_name: "Pi",
    transcript: Some(crate::commands::transcripts::pi_transcript::SPEC),
    permissions: PERMISSIONS,
    thinking_levels: &THINKING_LEVELS,
    thinking_embedded: false,
    supports_approvals: false,
    supports_streaming: true,
    supports_continue: true,
    continue_requires_cwd: true,
    supports_steer: true,
    supports_attachments: true,
    max_image_bytes: None,
    supports_native_system_prompt: true,
    supports_catalog: true,
    mcp_transport: "pi_extension",
};

pub fn extra_turn_args(plugin_cfg: &AgentPluginConfig) -> Vec<String> {
    let mut args = Vec::new();
    match resolve_permission_mode(None, plugin_cfg) {
        "readonly" => {
            args.push("--tools".into());
            args.push(READONLY_TOOLS.into());
        }
        "inherit" | "standard" => {
            if let Ok(allowed) = csv_tools(&plugin_cfg.allowed_tools) {
                if !allowed.is_empty() {
                    args.push("--tools".into());
                    args.push(allowed.join(","));
                }
            }
        }
        "yolo" => {}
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
    settings: |all| settings_value(&all.agents.pi),
    configure: |all, patch| apply_patch(&SPEC, &mut all.agents.pi, crate::plugins::decode(patch)?),
    invoke: |_state, all, command, _params| {
        Box::pin(async move {
            match command {
                "capabilities" => Ok(capabilities_value(&SPEC, &all.agents.pi)),
                _ => Err("不支持的命令".into()),
            }
        })
    },
    background: |_app, _all| Box::pin(async {}),
};
