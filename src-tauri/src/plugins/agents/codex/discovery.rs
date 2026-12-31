use std::{collections::HashSet, path::Path};
use serde_json::Value;
use crate::commands::herdr::{slash::*, mentions::*};

fn parse_toml_section_name(header: &str, prefix: &str) -> Option<(String, bool)> {
    let inner = header
        .strip_prefix('[')?
        .strip_suffix(']')?
        .trim();
    let rest = inner.strip_prefix(prefix)?;
    let (name, is_subtable) = if let Some(quoted) = rest.strip_prefix('"') {
        let end = quoted.find('"')?;
        let name = quoted[..end].trim();
        let after = quoted[end + 1..].trim();
        (name, !after.is_empty())
    } else if let Some(quoted) = rest.strip_prefix('\'') {
        let end = quoted.find('\'')?;
        let name = quoted[..end].trim();
        let after = quoted[end + 1..].trim();
        (name, !after.is_empty())
    } else {
        match rest.split_once('.') {
            Some((name, _)) => (name.trim(), true),
            None => (rest.trim(), false),
        }
    };
    (!name.is_empty()).then_some((name.to_string(), is_subtable))
}

fn parse_codex_toml_mentions(
    content: &str,
    budget: &mut usize,
    items: &mut Vec<Value>,
    seen: &mut std::collections::HashSet<String>,
) {
    let mut pending: Option<(String, &'static str, bool)> = None; // (name, kind, enabled)
    let flush = |pending: &mut Option<(String, &'static str, bool)>,
                 budget: &mut usize,
                 items: &mut Vec<Value>,
                 seen: &mut std::collections::HashSet<String>| {
        if let Some((name, kind, enabled)) = pending.take() {
            if enabled && *budget > 0 {
                let desc = if kind == "mcp" {
                    "Codex MCP 服务"
                } else {
                    "Codex 插件"
                };
                *budget = budget.saturating_sub(1);
                push_mention(items, seen, &name, &name, kind, desc, "codex:config");
            }
        }
    };

    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            flush(&mut pending, budget, items, seen);
            if let Some((name, is_sub)) = parse_toml_section_name(trimmed, "mcp_servers.") {
                if !is_sub {
                    pending = Some((name, "mcp", true));
                }
            } else if let Some((name, is_sub)) = parse_toml_section_name(trimmed, "plugins.") {
                if !is_sub {
                    pending = Some((name, "plugin", true));
                }
            }
            continue;
        }
        if let Some((_, _, ref mut enabled)) = pending {
            if let Some((k, v)) = trimmed.split_once('=') {
                if k.trim() == "enabled" {
                    let val = v.split('#').next().unwrap_or(v).trim();
                    if val == "false" {
                        *enabled = false;
                    }
                }
            }
        }
    }
    flush(&mut pending, budget, items, seen);
}


pub(super) fn slash_commands(home: &Path, cwd: Option<&Path>, budget: &mut usize, commands: &mut Vec<Value>, seen: &mut HashSet<String>) {
    let codex_dir = crate::commands::agents::codex::home();
    let codex_dir = codex_dir.as_deref();
    for (cmd, desc) in [
        ("/compact", "压缩当前对话上下文"),
        ("/diff", "查看当前 Git 变更差异"),
        ("/review", "审查代码变更"),
        ("/init", "为项目生成 AGENTS.md"),
        ("/status", "查看会话与模型状态"),
        ("/mention", "引用文件或目录"),
        ("/approvals", "管理命令审批策略"),
        ("/mcp", "查看已配置的 MCP 服务器"),
    ] {
        push_slash_cmd(commands, seen, cmd, desc, false, "builtin", None);
    }
    let base = codex_dir
        .map(Path::to_path_buf)
        .unwrap_or_else(|| home.join(".codex"));
    scan_markdown_commands(&base.join("prompts"), budget, commands, seen);
    scan_skill_dirs(&base.join("skills"), budget, commands, seen);
    if let Some(project) = cwd {
        scan_skill_dirs(&project.join(".codex").join("skills"), budget, commands, seen);
    }
}

pub(super) fn mentions(home: &Path, cwd: Option<&Path>, budget: &mut usize, items: &mut Vec<Value>, seen: &mut HashSet<String>) {
    let codex_dir = crate::commands::agents::codex::home();
    let codex_dir = codex_dir.as_deref();
    let base = codex_dir
        .map(Path::to_path_buf)
        .unwrap_or_else(|| home.join(".codex"));
    if let Some(toml) = read_bounded_utf8(&base.join("config.toml"), MAX_MENTION_FILE_BYTES) {
        parse_codex_toml_mentions(&toml, budget, items, seen);
    }
    scan_mention_skills(&base.join("skills"), "codex:skills", budget, items, seen);
    if let Some(project) = cwd {
        scan_mention_skills(
            &project.join(".codex").join("skills"),
            "project:codex",
            budget,
            items,
            seen,
        );
    }
}
