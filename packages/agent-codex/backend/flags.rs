use astrism_adapter_runtime::*;
pub const THINKING_LEVELS: [&str; 7] = ["low", "medium", "high", "xhigh", "max", "ultra", "persistent"];

/// Map a permission mode to `(approvalPolicy, sandbox, sandboxType)` for
/// Codex app-server v2.
pub fn permission_policy(
    mode: &str,
) -> Result<Option<(&'static str, &'static str, &'static str)>, String> {
    match mode.trim() {
        "" | "inherit" => Ok(None),
        "readonly" => Ok(Some(("never", "read-only", "readOnly"))),
        "ask" => Ok(Some(("untrusted", "workspace-write", "workspaceWrite"))),
        "auto" => Ok(Some(("on-request", "workspace-write", "workspaceWrite"))),
        "yolo" => Ok(Some(("never", "danger-full-access", "dangerFullAccess"))),
        _ => Err("未知的 Codex 审批模式，未发送消息。".into()),
    }
}

/// Build Codex `-c` override for Fast Mode (`service_tier="fast"`).
pub fn fast_mode_args(enabled: bool) -> Vec<String> {
    if enabled {
        vec!["-c".to_string(), "service_tier=\"fast\"".to_string()]
    } else {
        Vec::new()
    }
}

/// Optional CLI flags for non-interactive `codex exec` turns.
pub fn exec_args(plugin_cfg: &AgentPluginConfig) -> Vec<String> {
    let mut args = Vec::new();
    match resolve_permission_mode(None, plugin_cfg) {
        "inherit" => {}
        "readonly" => args.extend(["-s".into(), "read-only".into()]),
        "ask" => args.extend(["-a".into(), "untrusted".into(), "-s".into(), "workspace-write".into()]),
        "auto" => args.extend(["-a".into(), "on-request".into(), "-s".into(), "workspace-write".into()]),
        "yolo" => args.push("--dangerously-bypass-approvals-and-sandbox".into()),
        _ => {}
    }
    args.extend(fast_mode_args(plugin_cfg.setting_bool("fast_mode")));
    if let Ok(extra) = split_extra_args(&plugin_cfg.extra_args) {
        args.extend(extra);
    }
    args
}

fn toml_escape(raw: &str) -> String {
    raw.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .chars()
        .filter(|c| !c.is_control())
        .collect()
}

fn toml_escape_multiline(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 16);
    for ch in raw.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => {}
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// Build Codex `-c` override for `developer_instructions`.
pub fn developer_instructions_args(text: &str) -> Vec<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    vec![
        "-c".to_string(),
        format!(
            "developer_instructions=\"{}\"",
            toml_escape_multiline(trimmed)
        ),
    ]
}

/// Build Codex `-c` overrides that expose the Astrism loopback MCP server.
/// Uses `bearer_token_env_var` so the Bearer token is passed strictly via env.
pub fn mcp_args(url: &str, session_id: &str) -> Vec<String> {
    let mut args = vec![
        "-c".to_string(),
        format!("mcp_servers.astrism.url=\"{}\"", toml_escape(url)),
        "-c".to_string(),
        "mcp_servers.astrism.bearer_token_env_var=\"ASTRISM_MCP_TOKEN\"".to_string(),
    ];
    let sid = session_id.trim();
    if !sid.is_empty() {
        args.push("-c".to_string());
        args.push(format!(
            "mcp_servers.astrism.http_headers={{ \"X-Hub-Session-Id\" = \"{}\" }}",
            toml_escape(sid)
        ));
    }
    args
}
