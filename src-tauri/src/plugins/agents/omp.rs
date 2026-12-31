//! Built-in backend plugin for OMP (`agent-omp`).

use super::{
    apply_patch, capabilities_value, resolve_permission_mode, settings_value, split_extra_args,
    AgentPluginConfig, AgentPluginSpec, PermissionOption,
};
use crate::plugins::Plugin;

pub const THINKING_LEVELS: [&str; 6] = ["off", "minimal", "low", "medium", "high", "xhigh"];
pub const READONLY_TOOLS: &str = "read,grep,glob,find";
pub(crate) const STANDARD_APPROVAL: &str = "--approval-mode=write";
pub(crate) const AUTO_APPROVE: &str = "--auto-approve";

pub const PERMISSIONS: &[PermissionOption] = &[
    PermissionOption {
        value: "inherit",
        label: "跟随默认",
        hint: "沿用 OMP 本地 config.yml 配置",
        danger: false,
    },
    PermissionOption {
        value: "readonly",
        label: "只读模式",
        hint: "切入 OMP 原生 ACP plan 模式，仅做只读分析与规划，不修改文件",
        danger: false,
    },
    PermissionOption {
        value: "standard",
        label: "标准模式",
        hint: "传入 --approval-mode=write，只读放行，写入与命令执行经 ACP 审批",
        danger: false,
    },
    PermissionOption {
        value: "yolo",
        label: "完全放开",
        hint: "传入 --auto-approve，自动放行全部工具调用（高风险）",
        danger: true,
    },
];

mod discovery;

pub const SPEC: AgentPluginSpec = AgentPluginSpec {
    slash_commands: Some(discovery::slash_commands),
    mentions: Some(discovery::mentions),
    adapter: Some(|| &crate::commands::agents::omp::Omp),
    plugin_id: "agent-omp",
    agent_key: "omp",
    aliases: &["oh-my-pi", "oh my pi"],
    dispatch_key: "omp",
    galaxia_agent_type: "custom:omp",
    magpie_id: "omp",
    display_name: "OMP",
    full_name: "OMP",
    transcript: Some(crate::commands::transcripts::omp_transcript::SPEC),
    permissions: PERMISSIONS,
    thinking_levels: &THINKING_LEVELS,
    thinking_embedded: false,
    supports_approvals: true,
    supports_streaming: true,
    supports_continue: true,
    continue_requires_cwd: true,
    supports_steer: true,
    supports_attachments: true,
    max_image_bytes: None,
    supports_native_system_prompt: true,
    supports_catalog: true,
    mcp_transport: "env",
};

pub fn extra_turn_args(plugin_cfg: &AgentPluginConfig) -> Vec<String> {
    let mut args = Vec::new();
    match resolve_permission_mode(None, plugin_cfg) {
        "readonly" => args.extend(["--tools".into(), READONLY_TOOLS.into()]),
        "standard" | "default" => args.push(STANDARD_APPROVAL.into()),
        "yolo" => args.push(AUTO_APPROVE.into()),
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
    settings: |all| settings_value(&all.agents.omp),
    configure: |all, patch| apply_patch(&SPEC, &mut all.agents.omp, crate::plugins::decode(patch)?),
    invoke: |_state, all, command, _params| {
        Box::pin(async move {
            match command {
                "capabilities" => Ok(capabilities_value(&SPEC, &all.agents.omp)),
                _ => Err("不支持的命令".into()),
            }
        })
    },
    background: |_app, _all| Box::pin(async {}),
};
