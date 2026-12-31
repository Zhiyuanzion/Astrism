use std::{collections::HashSet, path::{Path, PathBuf}};
use serde_json::Value;
use crate::commands::herdr::{slash::*, mentions::*};

pub(super) fn slash_commands(home: &Path, cwd: Option<&Path>, budget: &mut usize, commands: &mut Vec<Value>, seen: &mut HashSet<String>) {
    let claude_dir = std::env::var_os("CLAUDE_CONFIG_DIR").filter(|v| !v.is_empty()).map(PathBuf::from);
    let claude_dir = claude_dir.as_deref();
    for (cmd, desc) in [
        ("/compact", "压缩当前对话上下文"),
        ("/clear", "清空当前对话历史"),
        ("/cost", "查看当前会话 Token 与费用"),
        ("/doctor", "诊断 Claude Code 环境与安装状态"),
        ("/init", "为项目生成 CLAUDE.md"),
        ("/memory", "编辑项目或用户记忆文件"),
        ("/review", "审查当前 PR 或代码变更"),
        ("/status", "查看会话、账户与连接状态"),
        ("/permissions", "查看或管理权限规则"),
        ("/mcp", "管理 MCP 服务器与连接状态"),
        ("/plan", "进入或切换规划模式"),
    ] {
        push_slash_cmd(commands, seen, cmd, desc, false, "builtin", None);
    }
    let base = claude_dir
        .map(Path::to_path_buf)
        .unwrap_or_else(|| home.join(".claude"));
    scan_markdown_commands(&base.join("commands"), budget, commands, seen);
    scan_skill_dirs(&base.join("skills"), budget, commands, seen);
    if let Some(project) = cwd {
        let local = project.join(".claude");
        scan_markdown_commands(&local.join("commands"), budget, commands, seen);
        scan_skill_dirs(&local.join("skills"), budget, commands, seen);
    }
}

pub(super) fn mentions(home: &Path, cwd: Option<&Path>, budget: &mut usize, items: &mut Vec<Value>, seen: &mut HashSet<String>) {
    let claude_dir = std::env::var_os("CLAUDE_CONFIG_DIR").filter(|v| !v.is_empty()).map(PathBuf::from);
    let claude_dir = claude_dir.as_deref();
    let base = claude_dir
        .map(Path::to_path_buf)
        .unwrap_or_else(|| home.join(".claude"));
    if let Some(settings) = read_bounded_json(&base.join("settings.json")) {
        add_json_object_keys(
            settings.get("enabledPlugins"),
            "plugin",
            "Claude 插件",
            "claude:settings",
            true,
            budget,
            items,
            seen,
        );
        add_json_object_keys(
            settings.get("mcpServers"),
            "mcp",
            "Claude MCP 服务",
            "claude:settings",
            false,
            budget,
            items,
            seen,
        );
    }
    if let Some(cfg) = read_bounded_json(&home.join(".claude.json")) {
        add_json_object_keys(
            cfg.get("mcpServers"),
            "mcp",
            "Claude MCP 服务",
            "claude:config",
            false,
            budget,
            items,
            seen,
        );
    }
    if let Some(project) = cwd {
        if let Some(mcp) = read_bounded_json(&project.join(".mcp.json")) {
            add_json_object_keys(
                mcp.get("mcpServers"),
                "mcp",
                "项目 MCP 服务",
                "project:.mcp.json",
                false,
                budget,
                items,
                seen,
            );
        }
    }
    let plugins_dir = base.join("plugins");
    if let Some(installed) = read_bounded_json(&plugins_dir.join("installed_plugins.json")) {
        let target = installed.get("plugins").unwrap_or(&installed);
        match target {
            Value::Object(_) => add_json_object_keys(
                Some(target),
                "plugin",
                "Claude 已装插件",
                "claude:plugins",
                false,
                budget,
                items,
                seen,
            ),
            Value::Array(arr) => {
                for entry in arr {
                    if *budget == 0 {
                        break;
                    }
                    let id = entry
                        .as_str()
                        .or_else(|| entry["id"].as_str())
                        .or_else(|| entry["name"].as_str());
                    if let Some(name) = id {
                        let label = name.split('@').next().unwrap_or(name);
                        *budget = budget.saturating_sub(1);
                        push_mention(items, seen, name, label, "plugin", "Claude 已装插件", "claude:plugins");
                    }
                }
            }
            _ => {}
        }
    }
    scan_mention_entries(
        &plugins_dir,
        "plugin",
        "Claude 插件",
        "claude:plugins",
        false,
        &["cache", "marketplaces", "node_modules"],
        budget,
        items,
        seen,
    );
    scan_mention_skills(&base.join("skills"), "claude:skills", budget, items, seen);
    if let Some(project) = cwd {
        scan_mention_skills(
            &project.join(".claude").join("skills"),
            "project:claude",
            budget,
            items,
            seen,
        );
    }
}
