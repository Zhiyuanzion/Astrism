use std::{collections::HashSet, path::Path};
use serde_json::Value;
use crate::commands::herdr::slash::*;

pub(super) fn slash_commands(_home: &Path, cwd: Option<&Path>, budget: &mut usize, commands: &mut Vec<Value>, seen: &mut HashSet<String>) {
    if let Some(project) = cwd {
        scan_skill_dirs(&project.join(".agents").join("skills"), budget, commands, seen);
    }
    for skill in crate::builtin_skills::AUREOLE_SKILLS {
        push_slash_cmd(commands, seen, skill.id, skill.description(), false, "skill", None);
    }
}
