//! Kimi's ACP slash commands and native skill discovery.
use std::path::{Path, PathBuf};
use serde_json::Value;
use crate::commands::herdr::slash::{push_slash_cmd, scan_skill_dirs};

pub(super) fn collect(home: &Path, cwd: Option<&Path>, budget: &mut usize, commands: &mut Vec<Value>, seen: &mut std::collections::HashSet<String>) {
    // These are Kimi's ACP commands, not TUI-only actions.
    for (cmd, desc) in [
        ("/compact", "压缩上下文"), ("/status", "会话状态"),
        ("/usage", "Token 用量"), ("/mcp", "MCP 状态"),
        ("/tasks", "后台任务"), ("/help", "ACP 命令"),
    ] { push_slash_cmd(commands, seen, cmd, desc, false, "builtin", None); }
    let kimi_home = std::env::var_os("KIMI_CODE_HOME").filter(|v| !v.is_empty())
        .map(PathBuf::from).unwrap_or_else(|| home.join(".kimi-code"));
    scan_skill_dirs(&kimi_home.join("skills"), budget, commands, seen);
    scan_skill_dirs(&home.join(".agents/skills"), budget, commands, seen);
    if let Some(project) = cwd {
        scan_skill_dirs(&project.join(".kimi-code/skills"), budget, commands, seen);
        scan_skill_dirs(&project.join(".agents/skills"), budget, commands, seen);
    }
}
