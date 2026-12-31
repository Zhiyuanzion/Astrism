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
    scan_markdown_commands(
        &home.join(".dsh").join("commands"),
        budget,
        commands,
        seen,
    );
}

pub(super) fn mentions(home: &Path, _cwd: Option<&Path>, budget: &mut usize, items: &mut Vec<Value>, seen: &mut HashSet<String>) {
    let base = home.join(".dsh");
    scan_mention_entries(
        &base.join("plugins"),
        "plugin",
        "DSH 插件",
        "dsh:plugins",
        true,
        &["node_modules"],
        budget,
        items,
        seen,
    );
    for fname in ["config.json", "settings.json"] {
        if let Some(cfg) = read_bounded_json(&base.join(fname)) {
            match cfg.get("plugins") {
                Some(Value::Object(_)) => add_json_object_keys(
                    cfg.get("plugins"),
                    "plugin",
                    "DSH 插件",
                    "dsh:config",
                    true,
                    budget,
                    items,
                    seen,
                ),
                Some(Value::Array(arr)) => {
                    for entry in arr {
                        if *budget == 0 {
                            break;
                        }
                        let raw = entry.as_str().or_else(|| entry["name"].as_str());
                        if let Some(name) = raw {
                            *budget = budget.saturating_sub(1);
                            push_mention(items, seen, name, name, "plugin", "DSH 插件", "dsh:config");
                        }
                    }
                }
                _ => {}
            }
            add_json_object_keys(
                cfg.get("mcpServers"),
                "mcp",
                "DSH MCP 服务",
                "dsh:config",
                false,
                budget,
                items,
                seen,
            );
        }
    }
}
