use std::{collections::HashSet, path::Path};
use serde_json::Value;
use astrism_adapter_runtime::discovery::*;

pub(super) fn slash_commands(home: &Path, _cwd: Option<&Path>, budget: &mut usize, commands: &mut Vec<Value>, seen: &mut HashSet<String>) {
    // Built-in slash commands are populated dynamically from ACP `available_commands_update`;
    // do not hardcode static lists here.
    scan_skill_dirs(
        &home.join(".gemini").join("config").join("skills"),
        budget,
        commands,
        seen,
    );
}

pub(super) fn mentions(home: &Path, _cwd: Option<&Path>, budget: &mut usize, items: &mut Vec<Value>, seen: &mut HashSet<String>) {
    let base = home.join(".gemini").join("config");
    scan_mention_entries(
        &base.join("plugins"),
        "plugin",
        "AGY 插件",
        "agy:plugins",
        false,
        &["node_modules"],
        budget,
        items,
        seen,
    );
    scan_mention_skills(&base.join("skills"), "agy:skills", budget, items, seen);
}
