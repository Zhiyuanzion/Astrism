use std::{collections::HashSet, path::Path};
use serde_json::Value;
use crate::commands::herdr::{slash::*, mentions::*};

pub(super) fn slash_commands(home: &Path, _cwd: Option<&Path>, budget: &mut usize, commands: &mut Vec<Value>, seen: &mut HashSet<String>) {
    for (cmd, desc) in [
        ("/compact", "压缩当前对话上下文"),
        ("/status", "查看会话与模型状态"),
        ("/clear", "清空当前对话历史"),
        ("/review", "审查代码变更"),
        ("/plan", "进入或切换规划模式"),
    ] {
        push_slash_cmd(commands, seen, cmd, desc, false, "builtin", None);
    }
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
