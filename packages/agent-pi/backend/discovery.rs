use astrism_adapter_runtime::AgentAdapter;
use std::{collections::HashSet, path::Path};
use serde_json::Value;
use astrism_adapter_runtime::discovery::*;

fn package_display_name(raw: &str) -> String {
    let stripped = raw
        .trim()
        .trim_start_matches("npm:")
        .trim_start_matches("git:")
        .trim_start_matches("https://")
        .trim_start_matches("http://");
    let no_frag = stripped.split('#').next().unwrap_or(stripped);
    let trimmed = no_frag.trim_end_matches('/').trim_end_matches(".git");
    if trimmed.starts_with('@') {
        // Scoped npm package like @scope/pkg or @scope/pkg@1.2.3
        let parts: Vec<&str> = trimmed.split('/').collect();
        if parts.len() >= 2 {
            let pkg = parts[1].split('@').next().unwrap_or(parts[1]);
            return format!("{}/{}", parts[0], pkg);
        }
    }
    if let Some(last) = trimmed.rsplit(['/', '\\']).next() {
        let base = last.split('@').next().unwrap_or(last);
        if !base.is_empty() {
            return Path::new(base)
                .file_stem()
                .and_then(|s| s.to_str())
                .filter(|s| !s.is_empty() && (base.ends_with(".js") || base.ends_with(".ts") || base.ends_with(".mjs") || base.ends_with(".cjs")))
                .unwrap_or(base)
                .to_string();
        }
    }
    trimmed.to_string()
}


pub(super) fn slash_commands(home: &Path, _cwd: Option<&Path>, budget: &mut usize, commands: &mut Vec<Value>, seen: &mut HashSet<String>) {
    let entry = crate::adapter::cli_entry().map(|p|p.to_string_lossy().into_owned());
    let pi_doc = crate::adapter::Pi.slash_doc_candidates(entry.as_deref()).iter().find_map(|path| std::fs::read_to_string(path).ok());
    let pi_doc = pi_doc.as_deref();
    if let Some(doc) = pi_doc {
        for line in doc.lines() {
            let trimmed = line.trim();
            if !trimmed.starts_with("| `/") {
                continue;
            }
            let cells: Vec<&str> = trimmed.split('|').map(str::trim).collect();
            if cells.len() < 3 {
                continue;
            }
            let cmd = cells[1].trim_matches('`');
            let desc = cells[2];
            if cmd.is_empty() || desc.is_empty() || desc.starts_with('-') {
                continue;
            }
            let cmd_name = cmd.split(' ').next().unwrap_or(cmd);
            push_slash_cmd(commands, seen, cmd_name, desc, false, "builtin", Some(cmd));
        }
    }
    let base = home.join(".pi").join("agent");
    scan_markdown_commands(&base.join("commands"), budget, commands, seen);
    scan_skill_dirs(&base.join("skills"), budget, commands, seen);
}

pub(super) fn mentions(home: &Path, _cwd: Option<&Path>, budget: &mut usize, items: &mut Vec<Value>, seen: &mut HashSet<String>) {
    let base = home.join(".pi").join("agent");
    if let Some(settings) = read_bounded_json(&base.join("settings.json")) {
        for (field, kind, desc) in [
            ("packages", "plugin", "Pi 插件包"),
            ("extensions", "extension", "Pi 扩展"),
        ] {
            if let Some(arr) = settings.get(field).and_then(Value::as_array) {
                for entry in arr {
                    if *budget == 0 {
                        break;
                    }
                    let raw = entry
                        .as_str()
                        .or_else(|| entry["source"].as_str())
                        .or_else(|| entry["name"].as_str());
                    if let Some(spec) = raw {
                        let name = package_display_name(spec);
                        if !name.is_empty() {
                            *budget = budget.saturating_sub(1);
                            push_mention(items, seen, &name, &name, kind, desc, "pi:settings");
                        }
                    }
                }
            }
        }
    }
    scan_mention_entries(
        &base.join("extensions"),
        "extension",
        "Pi 扩展",
        "pi:extensions",
        true,
        &["node_modules"],
        budget,
        items,
        seen,
    );
    scan_mention_skills(&base.join("skills"), "pi:skills", budget, items, seen);
}
