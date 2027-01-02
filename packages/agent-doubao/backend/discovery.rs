use astrism_adapter_runtime::discovery::scan_skill_dirs;
use serde_json::Value;
use std::{collections::HashSet, path::Path};

pub(super) fn slash_commands(
    home: &Path,
    cwd: Option<&Path>,
    budget: &mut usize,
    commands: &mut Vec<Value>,
    seen: &mut HashSet<String>,
) {
    // ACP supplies built-in commands and online skills via available_commands_update.
    scan_skill_dirs(&home.join("Doubao/skills"), budget, commands, seen);
    scan_skill_dirs(&home.join(".agents/skills"), budget, commands, seen);
    if let Some(project) = cwd {
        scan_skill_dirs(&project.join(".agents/skills"), budget, commands, seen);
    }
}
