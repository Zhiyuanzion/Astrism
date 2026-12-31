//! Built-in backend plugin for Claude Code (`agent-claude`).

use super::{
    apply_patch, capabilities_value, csv_tools, resolve_permission_mode, resolve_thinking,
    settings_value, split_extra_args, AgentPluginConfig, AgentPluginSpec, PermissionOption,
};
use crate::plugins::Plugin;

pub const THINKING_LEVELS: [&str; 4] = ["low", "medium", "high", "max"];

pub const PERMISSIONS: &[PermissionOption] = &[
    PermissionOption {
        value: "inherit",
        label: "跟随默认",
        hint: "沿用 Claude Code 本地 settings.json 与项目规则",
        danger: false,
    },
    PermissionOption {
        value: "default",
        label: "每次询问",
        hint: "写入与命令执行通过面板审批弹窗确认",
        danger: false,
    },
    PermissionOption {
        value: "acceptEdits",
        label: "自动允许编辑",
        hint: "自动接受文件编辑，危险命令仍需审批",
        danger: false,
    },
    PermissionOption {
        value: "auto",
        label: "自动判定",
        hint: "由 Claude Code 自动判定安全操作，高风险仍询问",
        danger: false,
    },
    PermissionOption {
        value: "plan",
        label: "仅规划",
        hint: "只读分析与规划方案，不直接修改文件",
        danger: false,
    },
    PermissionOption {
        value: "dontAsk",
        label: "不主动询问",
        hint: "未在允许列表中的操作直接拒绝",
        danger: false,
    },
    PermissionOption {
        value: "bypassPermissions",
        label: "跳过全部权限",
        hint: "同时传入 --permission-mode bypassPermissions 与 --dangerously-skip-permissions（高风险）",
        danger: true,
    },
];

mod discovery;

pub const SPEC: AgentPluginSpec = AgentPluginSpec {
    slash_commands: Some(discovery::slash_commands),
    mentions: Some(discovery::mentions),
    adapter: Some(|| &crate::commands::agents::claude::Claude),
    plugin_id: "agent-claude",
    agent_key: "claude",
    aliases: &["claude-code", "claude code", "cc"],
    dispatch_key: "claude",
    galaxia_agent_type: "claude",
    magpie_id: "claude",
    display_name: "Claude",
    full_name: "Claude Code",
    transcript: Some(crate::commands::transcripts::claude_transcript::SPEC),
    permissions: PERMISSIONS,
    thinking_levels: &THINKING_LEVELS,
    thinking_embedded: false,
    supports_approvals: true,
    supports_streaming: true,
    supports_continue: true,
    continue_requires_cwd: true,
    supports_steer: true,
    supports_attachments: true,
    max_image_bytes: Some(5 * 1024 * 1024),
    supports_native_system_prompt: true,
    supports_catalog: true,
    mcp_transport: "config_file",
};

/// Map Claude Code thinking effort level to `MAX_THINKING_TOKENS` for older
/// CLIs that still rely on the environment variable alongside `--effort`.
pub fn max_thinking_tokens(level: &str) -> Option<u32> {
    match level.trim() {
        "low" => Some(4_000),
        "medium" => Some(10_000),
        "high" => Some(24_000),
        "max" => Some(32_000),
        _ => None,
    }
}

/// Build validated CLI flags shared by both `commands/agents/claude.rs`
/// (`turn_argv`) and `commands/approvals/claude.rs` (`configure`).
pub fn build_cli_flags(
    request_permission: Option<&str>,
    request_thinking: Option<&str>,
    plugin_cfg: &AgentPluginConfig,
) -> Result<(Vec<String>, Vec<(&'static str, String)>), String> {
    let mut args = Vec::new();
    let mut envs = Vec::new();

    let mode = resolve_permission_mode(request_permission, plugin_cfg);
    match mode {
        "inherit" => {}
        "bypassPermissions" => {
            args.push("--permission-mode".to_string());
            args.push("bypassPermissions".to_string());
            args.push("--dangerously-skip-permissions".to_string());
        }
        "default" | "acceptEdits" | "plan" | "auto" | "dontAsk" => {
            args.push("--permission-mode".to_string());
            args.push(mode.to_string());
        }
        _ => return Err("Claude Code 权限模式无效".into()),
    }

    if let Some(level) = resolve_thinking(request_thinking, plugin_cfg) {
        let Some(tokens) = max_thinking_tokens(level) else {
            return Err(format!("Claude Code 思考等级无效：{level}"));
        };
        args.push("--effort".to_string());
        args.push(level.to_string());
        envs.push(("MAX_THINKING_TOKENS", tokens.to_string()));
    }

    let allowed = csv_tools(&plugin_cfg.allowed_tools)?;
    if !allowed.is_empty() {
        args.push("--allowedTools".to_string());
        args.push(allowed.join(","));
    }
    let disallowed = csv_tools(&plugin_cfg.disallowed_tools)?;
    if !disallowed.is_empty() {
        args.push("--disallowedTools".to_string());
        args.push(disallowed.join(","));
    }

    args.extend(split_extra_args(&plugin_cfg.extra_args)?);
    Ok((args, envs))
}

/// CLI arguments to pass the per-session Astrism MCP config file to Claude Code.
pub fn mcp_args(config_path: &std::path::Path) -> Vec<String> {
    vec![
        "--mcp-config".to_string(),
        config_path.to_string_lossy().into_owned(),
    ]
}

pub(in crate::plugins) const PLUGIN: Plugin = Plugin {
    after_configure: None,
    native_gateway: None,
    default_disabled: false,
    id: SPEC.plugin_id,
    commands: &["capabilities"],
    menu: &[],
    settings: |all| settings_value(&all.agents.claude),
    configure: |all, patch| apply_patch(&SPEC, &mut all.agents.claude, crate::plugins::decode(patch)?),
    invoke: |_state, all, command, _params| {
        Box::pin(async move {
            match command {
                "capabilities" => Ok(capabilities_value(&SPEC, &all.agents.claude)),
                _ => Err("不支持的命令".into()),
            }
        })
    },
    background: |_app, _all| Box::pin(async {}),
};
