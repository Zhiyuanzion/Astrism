//! Kimi's ACP slash commands and native skill discovery.
use std::path::{Path, PathBuf};
use serde_json::Value;
use astrism_adapter_runtime::discovery::*;

pub(super) fn slash_commands(home: &Path, cwd: Option<&Path>, budget: &mut usize, commands: &mut Vec<Value>, seen: &mut std::collections::HashSet<String>) {
    // Built-in ACP commands are populated dynamically from ACP `available_commands_update`;
    // do not hardcode static lists here.
    let kimi_home = std::env::var_os("KIMI_CODE_HOME").filter(|v| !v.is_empty())
        .map(PathBuf::from).unwrap_or_else(|| home.join(".kimi-code"));
    scan_skill_dirs(&kimi_home.join("skills"), budget, commands, seen);
    scan_skill_dirs(&home.join(".agents/skills"), budget, commands, seen);
    if let Some(project) = cwd {
        scan_skill_dirs(&project.join(".kimi-code/skills"), budget, commands, seen);
        scan_skill_dirs(&project.join(".agents/skills"), budget, commands, seen);
    }
}
