use super::*;

const MAX_MENTION_FILE_BYTES: u64 = 256 * 1024;

fn clean_mention_id(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 80 {
        return None;
    }
    if trimmed.chars().any(char::is_control) {
        return None;
    }
    Some(trimmed.to_string())
}

fn push_mention(
    items: &mut Vec<Value>,
    seen: &mut std::collections::HashSet<String>,
    id: &str,
    label: &str,
    kind: &str,
    desc: &str,
    source: &str,
) {
    let Some(clean_id) = clean_mention_id(id) else {
        return;
    };
    let dedup = clean_id.to_ascii_lowercase();
    if !seen.insert(dedup) {
        return;
    }
    let clean_label = if label.trim().is_empty() {
        clean_id.clone()
    } else {
        label.trim().to_string()
    };
    let clean_desc = desc.split_whitespace().collect::<Vec<_>>().join(" ");
    items.push(json!({
        "id": clean_id,
        "label": clean_label,
        "kind": kind,
        "desc": truncate_chars(&clean_desc, MAX_SLASH_DESC_CHARS),
        "source": source,
    }));
}

fn read_bounded_json(path: &Path) -> Option<Value> {
    let text = read_bounded_utf8(path, MAX_MENTION_FILE_BYTES)?;
    serde_json::from_str(&text).ok()
}

fn add_json_object_keys(
    val: Option<&Value>,
    kind: &str,
    desc: &str,
    source: &str,
    only_truthy: bool,
    budget: &mut usize,
    items: &mut Vec<Value>,
    seen: &mut std::collections::HashSet<String>,
) {
    let Some(obj) = val.and_then(Value::as_object) else {
        return;
    };
    let mut keys: Vec<&String> = obj.keys().collect();
    keys.sort();
    for k in keys {
        if *budget == 0 {
            break;
        }
        let v = &obj[k];
        if only_truthy && v.as_bool() == Some(false) {
            continue;
        }
        let label = k.split('@').next().unwrap_or(k).trim();
        let entry_desc = v
            .get("description")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(desc);
        *budget = budget.saturating_sub(1);
        push_mention(items, seen, k, label, kind, entry_desc, source);
    }
}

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

fn scan_mention_entries(
    root: &Path,
    kind: &str,
    default_desc: &str,
    source: &str,
    include_files: bool,
    skip_dirs: &[&str],
    budget: &mut usize,
    items: &mut Vec<Value>,
    seen: &mut std::collections::HashSet<String>,
) {
    if *budget == 0 || !root.is_dir() {
        return;
    }
    let Ok(root_meta) = std::fs::symlink_metadata(root) else {
        return;
    };
    if root_meta.file_type().is_symlink() {
        return;
    }
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        if *budget == 0 {
            break;
        }
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        let ft = meta.file_type();
        if ft.is_symlink() {
            continue;
        }
        let Some(fname) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if fname.starts_with('.') {
            continue;
        }
        if ft.is_dir() {
            if skip_dirs.iter().any(|s| s.eq_ignore_ascii_case(fname)) {
                continue;
            }
            *budget = budget.saturating_sub(1);
            push_mention(items, seen, fname, fname, kind, default_desc, source);
        } else if include_files && ft.is_file() {
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if matches!(ext.as_str(), "ts" | "js" | "mjs" | "cjs" | "json") {
                let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or(fname);
                *budget = budget.saturating_sub(1);
                push_mention(items, seen, stem, stem, kind, default_desc, source);
            }
        }
    }
}

fn scan_mention_skills(
    root: &Path,
    source: &str,
    budget: &mut usize,
    items: &mut Vec<Value>,
    seen: &mut std::collections::HashSet<String>,
) {
    let mut tmp = Vec::new();
    let mut local_seen = std::collections::HashSet::new();
    scan_skill_dirs(root, budget, &mut tmp, &mut local_seen);
    for entry in tmp {
        let Some(raw_cmd) = entry["cmd"].as_str() else {
            continue;
        };
        let id = raw_cmd.trim_start_matches('/');
        let desc = entry["desc"].as_str().unwrap_or("技能");
        push_mention(items, seen, id, id, "skill", desc, source);
    }
}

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

pub(super) fn collect_agent_mentions(
    key: &str,
    home: &Path,
    claude_dir: Option<&Path>,
    codex_dir: Option<&Path>,
    cwd: Option<&Path>,
) -> Value {
    let mut items = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut budget = MAX_SLASH_SCAN_FILES;

    match key {
        "claude" => {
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
                    &mut budget,
                    &mut items,
                    &mut seen,
                );
                add_json_object_keys(
                    settings.get("mcpServers"),
                    "mcp",
                    "Claude MCP 服务",
                    "claude:settings",
                    false,
                    &mut budget,
                    &mut items,
                    &mut seen,
                );
            }
            if let Some(cfg) = read_bounded_json(&home.join(".claude.json")) {
                add_json_object_keys(
                    cfg.get("mcpServers"),
                    "mcp",
                    "Claude MCP 服务",
                    "claude:config",
                    false,
                    &mut budget,
                    &mut items,
                    &mut seen,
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
                        &mut budget,
                        &mut items,
                        &mut seen,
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
                        &mut budget,
                        &mut items,
                        &mut seen,
                    ),
                    Value::Array(arr) => {
                        for entry in arr {
                            if budget == 0 {
                                break;
                            }
                            let id = entry
                                .as_str()
                                .or_else(|| entry["id"].as_str())
                                .or_else(|| entry["name"].as_str());
                            if let Some(name) = id {
                                let label = name.split('@').next().unwrap_or(name);
                                budget = budget.saturating_sub(1);
                                push_mention(&mut items, &mut seen, name, label, "plugin", "Claude 已装插件", "claude:plugins");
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
                &mut budget,
                &mut items,
                &mut seen,
            );
            scan_mention_skills(&base.join("skills"), "claude:skills", &mut budget, &mut items, &mut seen);
            if let Some(project) = cwd {
                scan_mention_skills(
                    &project.join(".claude").join("skills"),
                    "project:claude",
                    &mut budget,
                    &mut items,
                    &mut seen,
                );
            }
        }
        "codex" => {
            let base = codex_dir
                .map(Path::to_path_buf)
                .unwrap_or_else(|| home.join(".codex"));
            if let Some(toml) = read_bounded_utf8(&base.join("config.toml"), MAX_MENTION_FILE_BYTES) {
                parse_codex_toml_mentions(&toml, &mut budget, &mut items, &mut seen);
            }
            scan_mention_skills(&base.join("skills"), "codex:skills", &mut budget, &mut items, &mut seen);
            if let Some(project) = cwd {
                scan_mention_skills(
                    &project.join(".codex").join("skills"),
                    "project:codex",
                    &mut budget,
                    &mut items,
                    &mut seen,
                );
            }
        }
        "omp" => {
            let base = home.join(".omp").join("agent");
            scan_mention_entries(
                &base.join("plugins"),
                "plugin",
                "OMP 插件",
                "omp:plugins",
                true,
                &["node_modules"],
                &mut budget,
                &mut items,
                &mut seen,
            );
            scan_mention_entries(
                &base.join("extensions"),
                "extension",
                "OMP 扩展",
                "omp:extensions",
                true,
                &["node_modules"],
                &mut budget,
                &mut items,
                &mut seen,
            );
            if let Some(mcp) = read_bounded_json(&base.join("mcp.json")) {
                let target = mcp.get("mcpServers").unwrap_or(&mcp);
                add_json_object_keys(
                    Some(target),
                    "mcp",
                    "OMP MCP 服务",
                    "omp:mcp",
                    false,
                    &mut budget,
                    &mut items,
                    &mut seen,
                );
            }
            for name in ["config.yml", "config.yaml"] {
                if let Some(yml) = read_bounded_utf8(&base.join(name), MAX_MENTION_FILE_BYTES) {
                    parse_omp_yaml_mentions(&yml, &mut budget, &mut items, &mut seen);
                }
            }
            scan_mention_skills(&base.join("skills"), "omp:skills", &mut budget, &mut items, &mut seen);
            if let Some(project) = cwd {
                scan_mention_skills(
                    &project.join(".omp").join("skills"),
                    "project:omp",
                    &mut budget,
                    &mut items,
                    &mut seen,
                );
            }
        }
        "pi" => {
            let base = home.join(".pi").join("agent");
            if let Some(settings) = read_bounded_json(&base.join("settings.json")) {
                for (field, kind, desc) in [
                    ("packages", "plugin", "Pi 插件包"),
                    ("extensions", "extension", "Pi 扩展"),
                ] {
                    if let Some(arr) = settings.get(field).and_then(Value::as_array) {
                        for entry in arr {
                            if budget == 0 {
                                break;
                            }
                            let raw = entry
                                .as_str()
                                .or_else(|| entry["source"].as_str())
                                .or_else(|| entry["name"].as_str());
                            if let Some(spec) = raw {
                                let name = package_display_name(spec);
                                if !name.is_empty() {
                                    budget = budget.saturating_sub(1);
                                    push_mention(&mut items, &mut seen, &name, &name, kind, desc, "pi:settings");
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
                &mut budget,
                &mut items,
                &mut seen,
            );
            scan_mention_skills(&base.join("skills"), "pi:skills", &mut budget, &mut items, &mut seen);
        }
        "agy" | "antigravity" => {
            let base = home.join(".gemini").join("config");
            scan_mention_entries(
                &base.join("plugins"),
                "plugin",
                "AGY 插件",
                "agy:plugins",
                false,
                &["node_modules"],
                &mut budget,
                &mut items,
                &mut seen,
            );
            scan_mention_skills(&base.join("skills"), "agy:skills", &mut budget, &mut items, &mut seen);
        }
        "dsh" => {
            let base = home.join(".dsh");
            scan_mention_entries(
                &base.join("plugins"),
                "plugin",
                "DSH 插件",
                "dsh:plugins",
                true,
                &["node_modules"],
                &mut budget,
                &mut items,
                &mut seen,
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
                            &mut budget,
                            &mut items,
                            &mut seen,
                        ),
                        Some(Value::Array(arr)) => {
                            for entry in arr {
                                if budget == 0 {
                                    break;
                                }
                                let raw = entry.as_str().or_else(|| entry["name"].as_str());
                                if let Some(name) = raw {
                                    budget = budget.saturating_sub(1);
                                    push_mention(&mut items, &mut seen, name, name, "plugin", "DSH 插件", "dsh:config");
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
                        &mut budget,
                        &mut items,
                        &mut seen,
                    );
                }
            }
        }
        _ => {}
    }

    json!({
        "agent": key,
        "items": items,
    })
}

/// Read-only list of real installed plugins, MCP servers, extensions and skills
/// for the given agent, used to populate the `@` mention menu.
#[tauri::command]
pub async fn herdr_agent_mentions(
    _state: State<'_, AppState>,
    agent: String,
    cwd: Option<String>,
) -> Result<Value, String> {
    let key = normalize_agent_key(&agent);
    tokio::task::spawn_blocking(move || {
        let home = home_dir_path();
        let claude_dir = std::env::var_os("CLAUDE_CONFIG_DIR")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from);
        let codex_dir = crate::commands::agents::codex::home();
        let cwd_path = validate_slash_cwd(cwd.as_deref());
        collect_agent_mentions(
            &key,
            &home,
            claude_dir.as_deref(),
            codex_dir.as_deref(),
            cwd_path.as_deref(),
        )
    })
    .await
    .map_err(|e| format!("读取提及列表失败: {e}"))
}
