use astrism_adapter_runtime::*;
use serde_json::Value;
pub const THINKING_LEVELS: [&str; 4] = ["low", "medium", "high", "max"];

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


/// Claude reports uncached input separately from both cache classes.
pub(crate) fn claude_usage(usage: &Value, cost: &Value) -> Value {
    let input = usage["input_tokens"].as_u64();
    let cached = usage["cache_read_input_tokens"].as_u64();
    let created = usage["cache_creation_input_tokens"].as_u64();
    let total = input.map(|n| n.saturating_add(cached.unwrap_or(0)).saturating_add(created.unwrap_or(0)));
    serde_json::json!({"input": total, "cached": cached, "output": usage["output_tokens"], "cost": cost})
}
