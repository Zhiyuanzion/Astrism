use std::{collections::HashSet, path::Path};
use serde_json::Value;
use crate::commands::herdr::{slash::*, mentions::*};

fn parse_omp_yaml_mentions(
    content: &str,
    budget: &mut usize,
    items: &mut Vec<Value>,
    seen: &mut std::collections::HashSet<String>,
) {
    let mut section: Option<(&'static str, usize)> = None;
    for line in content.lines() {
        if *budget == 0 {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = line.len() - line.trim_start_matches([' ', '\t']).len();
        if let Some((_, base_indent)) = section {
            if indent <= base_indent {
                section = None;
            }
        }
        if section.is_none() {
            if let Some((k, _)) = trimmed.split_once(':') {
                let kind = match k.trim() {
                    "mcp" | "mcpServers" | "mcp_servers" => Some("mcp"),
                    "plugins" => Some("plugin"),
                    "extensions" => Some("extension"),
                    _ => None,
                };
                if let Some(k) = kind {
                    section = Some((k, indent));
                }
            }
            continue;
        }
        if let Some((kind, base_indent)) = section {
            // Only read direct children of the section (not nested env/args keys).
            let entry = if let Some(rest) = trimmed.strip_prefix('-') {
                let val = unquote_yaml_scalar(rest);
                (!val.is_empty()).then_some(val)
            } else if indent == base_indent + 2 || indent == base_indent + 4 {
                trimmed
                    .split_once(':')
                    .map(|(k, _)| unquote_yaml_scalar(k))
                    .filter(|k| !k.is_empty() && !k.contains(' '))
            } else {
                None
            };
            if let Some(name) = entry {
                let desc = match kind {
                    "mcp" => "OMP MCP 服务",
                    "extension" => "OMP 扩展",
                    _ => "OMP 插件",
                };
                *budget = budget.saturating_sub(1);
                push_mention(items, seen, &name, &name, kind, desc, "omp:config");
            }
        }
    }
}


pub(super) fn slash_commands(home: &Path, cwd: Option<&Path>, budget: &mut usize, commands: &mut Vec<Value>, seen: &mut HashSet<String>) {
    for (cmd, desc) in [
        ("/compact", "压缩当前对话上下文"),
        ("/plan", "进入或切换规划模式"),
        ("/prewalk", "执行变更前检查"),
        ("/review", "审查当前代码变更"),
        ("/status", "查看会话与模型状态"),
        ("/clear", "清空当前对话历史"),
        ("/checkpoint", "创建会话检查点"),
        ("/rewind", "回退到先前检查点"),
    ] {
        push_slash_cmd(commands, seen, cmd, desc, false, "builtin", None);
    }
    let base = home.join(".omp").join("agent");
    scan_markdown_commands(&base.join("commands"), budget, commands, seen);
    scan_skill_dirs(&base.join("skills"), budget, commands, seen);
    if let Some(project) = cwd {
        scan_skill_dirs(&project.join(".omp").join("skills"), budget, commands, seen);
    }
}

pub(super) fn mentions(home: &Path, cwd: Option<&Path>, budget: &mut usize, items: &mut Vec<Value>, seen: &mut HashSet<String>) {
    let base = home.join(".omp").join("agent");
    scan_mention_entries(
        &base.join("plugins"),
        "plugin",
        "OMP 插件",
        "omp:plugins",
        true,
        &["node_modules"],
        budget,
        items,
        seen,
    );
    scan_mention_entries(
        &base.join("extensions"),
        "extension",
        "OMP 扩展",
        "omp:extensions",
        true,
        &["node_modules"],
        budget,
        items,
        seen,
    );
    if let Some(mcp) = read_bounded_json(&base.join("mcp.json")) {
        let target = mcp.get("mcpServers").unwrap_or(&mcp);
        add_json_object_keys(
            Some(target),
            "mcp",
            "OMP MCP 服务",
            "omp:mcp",
            false,
            budget,
            items,
            seen,
        );
    }
    for name in ["config.yml", "config.yaml"] {
        if let Some(yml) = read_bounded_utf8(&base.join(name), MAX_MENTION_FILE_BYTES) {
            parse_omp_yaml_mentions(&yml, budget, items, seen);
        }
    }
    scan_mention_skills(&base.join("skills"), "omp:skills", budget, items, seen);
    if let Some(project) = cwd {
        scan_mention_skills(
            &project.join(".omp").join("skills"),
            "project:omp",
            budget,
            items,
            seen,
        );
    }
}
