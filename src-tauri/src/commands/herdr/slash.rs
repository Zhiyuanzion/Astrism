use super::*;

pub(super) const MAX_SLASH_SCAN_FILES: usize = 128;
const MAX_SLASH_FILE_BYTES: u64 = 4 * 1024;
const MAX_SLASH_DEPTH: usize = 4;
pub(super) const MAX_SLASH_DESC_CHARS: usize = 120;
const MAX_SLASH_CMD_CHARS: usize = 64;

pub(crate) fn truncate_chars(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() && max_chars > 1 {
        let clipped: String = text.chars().take(max_chars - 1).collect();
        format!("{}…", clipped.trim_end())
    } else {
        head
    }
}

pub(crate) fn clean_slash_token(raw: &str) -> Option<String> {
    let token = raw.trim().trim_start_matches('/').trim();
    if token.is_empty() || token.len() > MAX_SLASH_CMD_CHARS {
        return None;
    }
    if token
        .chars()
        .any(|c| c.is_control() || c.is_whitespace() || matches!(c, '/' | '\\' | '"' | '\''))
        || token.contains("..")
    {
        return None;
    }
    Some(token.to_string())
}

pub(crate) fn push_slash_cmd(
    commands: &mut Vec<Value>,
    seen: &mut std::collections::HashSet<String>,
    cmd: &str,
    desc: &str,
    panel: bool,
    source: &str,
    usage: Option<&str>,
) {
    let Some(token) = clean_slash_token(cmd) else {
        return;
    };
    let key = token.to_ascii_lowercase();
    if !seen.insert(key) {
        return;
    }
    let full = format!("/{token}");
    let desc = desc.split_whitespace().collect::<Vec<_>>().join(" ");
    let desc = truncate_chars(&desc, MAX_SLASH_DESC_CHARS);
    let mut entry = json!({
        "cmd": full,
        "desc": desc,
        "panel": panel,
        "source": source,
    });
    if let Some(u) = usage.filter(|s| !s.trim().is_empty()) {
        entry["usage"] = json!(u.trim());
    }
    commands.push(entry);
}

pub(crate) fn unquote_yaml_scalar(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.len() >= 2 {
        let bytes = trimmed.as_bytes();
        if (bytes[0] == b'"' && bytes[trimmed.len() - 1] == b'"')
            || (bytes[0] == b'\'' && bytes[trimmed.len() - 1] == b'\'')
        {
            return trimmed[1..trimmed.len() - 1].trim().to_string();
        }
    }
    trimmed.to_string()
}

/// Extract YAML frontmatter `name`/`description` (bounded 4 KiB text) or fall back
/// to the first non-empty body line.
pub(crate) fn parse_markdown_command_meta(raw: &str) -> (Option<String>, Option<String>) {
    let text = raw.strip_prefix('\u{feff}').unwrap_or(raw);
    let mut name: Option<String> = None;
    let mut desc: Option<String> = None;
    let mut lines = text.lines().peekable();
    let mut body_lines: Vec<&str> = Vec::new();

    if matches!(lines.peek().map(|l| l.trim()), Some("---")) {
        lines.next();
        let mut block_desc: Option<Vec<String>> = None;
        let mut closed = false;
        for line in lines.by_ref() {
            let trimmed = line.trim();
            if trimmed == "---" || trimmed == "..." {
                closed = true;
                break;
            }
            if let Some(ref mut parts) = block_desc {
                if line.starts_with(' ') || line.starts_with('\t') {
                    if !trimmed.is_empty() {
                        parts.push(trimmed.to_string());
                    }
                    continue;
                }
                let joined = parts.join(" ");
                if !joined.is_empty() {
                    desc = Some(joined);
                }
                block_desc = None;
            }
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let Some((k, v)) = trimmed.split_once(':') else {
                continue;
            };
            match k.trim() {
                "name" if name.is_none() => {
                    let val = unquote_yaml_scalar(v);
                    if !val.is_empty() {
                        name = Some(val);
                    }
                }
                "description" if desc.is_none() => {
                    let val = v.trim();
                    if matches!(val, ">" | ">-" | ">+" | "|" | "|-" | "|+") {
                        block_desc = Some(Vec::new());
                    } else {
                        let cleaned = unquote_yaml_scalar(val);
                        if !cleaned.is_empty() {
                            desc = Some(cleaned);
                        }
                    }
                }
                _ => {}
            }
        }
        if let Some(parts) = block_desc {
            let joined = parts.join(" ");
            if desc.is_none() && !joined.is_empty() {
                desc = Some(joined);
            }
        }
        if closed {
            body_lines.extend(lines);
        }
    } else {
        body_lines.extend(lines);
    }

    if desc.is_none() {
        desc = body_lines
            .into_iter()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(|l| l.trim_start_matches('#').trim())
            .find(|l| !l.is_empty())
            .map(str::to_string);
    }

    (name, desc)
}

pub(crate) fn read_bounded_utf8(path: &Path, max_bytes: u64) -> Option<String> {
    use std::io::Read;
    let file = std::fs::File::open(path).ok()?;
    let mut buf = Vec::new();
    file.take(max_bytes).read_to_end(&mut buf).ok()?;
    Some(String::from_utf8_lossy(&buf).into_owned())
}

fn is_within_root(root_canon: &Path, candidate: &Path) -> bool {
    candidate
        .canonicalize()
        .is_ok_and(|resolved| resolved.starts_with(root_canon))
}

pub(crate) fn scan_markdown_commands(
    root: &Path,
    budget: &mut usize,
    commands: &mut Vec<Value>,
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
    let Ok(root_canon) = root.canonicalize() else {
        return;
    };

    fn walk(
        dir: &Path,
        root_canon: &Path,
        rel_parts: &mut Vec<String>,
        depth: usize,
        budget: &mut usize,
        commands: &mut Vec<Value>,
        seen: &mut std::collections::HashSet<String>,
    ) {
        if *budget == 0 || depth > MAX_SLASH_DEPTH {
            return;
        }
        let Ok(entries) = std::fs::read_dir(dir) else {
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
            if ft.is_dir() {
                if let Some(seg) = path.file_name().and_then(|s| s.to_str()) {
                    rel_parts.push(seg.to_string());
                    walk(&path, root_canon, rel_parts, depth + 1, budget, commands, seen);
                    rel_parts.pop();
                }
                continue;
            }
            if !ft.is_file() {
                continue;
            }
            let is_md = path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("md"));
            if !is_md || !is_within_root(root_canon, &path) {
                continue;
            }
            *budget = budget.saturating_sub(1);
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            let mut parts = rel_parts.clone();
            parts.push(stem.to_string());
            let fallback_name = parts.join(":");
            let (fm_name, fm_desc) = read_bounded_utf8(&path, MAX_SLASH_FILE_BYTES)
                .map(|text| parse_markdown_command_meta(&text))
                .unwrap_or((None, None));
            let cmd = if rel_parts.is_empty() {
                fm_name
                    .as_deref()
                    .and_then(clean_slash_token)
                    .unwrap_or(fallback_name)
            } else {
                fallback_name
            };
            let desc = fm_desc.unwrap_or_else(|| "自定义命令".to_string());
            push_slash_cmd(commands, seen, &cmd, &desc, false, "command", None);
        }
    }

    let mut rel_parts = Vec::new();
    walk(root, &root_canon, &mut rel_parts, 0, budget, commands, seen);
}

pub(crate) fn scan_skill_dirs(
    root: &Path,
    budget: &mut usize,
    commands: &mut Vec<Value>,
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
    let Ok(root_canon) = root.canonicalize() else {
        return;
    };
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for dir in paths {
        if *budget == 0 {
            break;
        }
        let Ok(meta) = std::fs::symlink_metadata(&dir) else {
            continue;
        };
        if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
            continue;
        }
        let skill_file = dir.join("SKILL.md");
        let Ok(skill_meta) = std::fs::symlink_metadata(&skill_file) else {
            continue;
        };
        if skill_meta.file_type().is_symlink() || !skill_meta.file_type().is_file() {
            continue;
        }
        if !is_within_root(&root_canon, &skill_file) {
            continue;
        }
        *budget = budget.saturating_sub(1);
        let Some(dir_name) = dir.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        let (fm_name, fm_desc) = read_bounded_utf8(&skill_file, MAX_SLASH_FILE_BYTES)
            .map(|text| parse_markdown_command_meta(&text))
            .unwrap_or((None, None));
        let cmd = fm_name
            .as_deref()
            .and_then(clean_slash_token)
            .unwrap_or_else(|| dir_name.to_string());
        let desc = fm_desc.unwrap_or_else(|| "技能".to_string());
        push_slash_cmd(commands, seen, &cmd, &desc, false, "skill", None);
    }
}

pub(crate) fn validate_slash_cwd(cwd: Option<&str>) -> Option<PathBuf> {
    let raw = cwd?.trim();
    if raw.is_empty() || raw.chars().any(char::is_control) {
        return None;
    }
    let path = PathBuf::from(raw);
    path.is_dir().then_some(path)
}

pub(crate) fn collect_agent_slash_commands(
    key: &str,
    home: &Path,
    cwd: Option<&Path>,
) -> Vec<Value> {
    let mut commands = Vec::new();
    let mut seen = std::collections::HashSet::new();

    for (cmd, desc) in [
        ("/goal", "设置或清空置顶目标（/goal 内容 或 /goal clear）"),
        ("/plan", "进入或切换规划对齐模式（可附带目标）"),
        ("/model", "切换模型（面板处理）"),
        ("/thinking", "设置思考强度（面板处理）"),
        ("/new", "新建会话（面板处理）"),
    ] {
        push_slash_cmd(&mut commands, &mut seen, cmd, desc, true, "panel", None);
    }

    let mut budget = MAX_SLASH_SCAN_FILES;
    if let Some(collect) = crate::plugins::agents::spec_for(key).and_then(|s| s.slash_commands) {
        collect(home, cwd, &mut budget, &mut commands, &mut seen);
    }

    commands
}

/// Slash commands and skills for each agent, plus the commands handled locally
/// by the panel. `cwd` is optional for backward compatibility.
#[tauri::command]
pub async fn herdr_agent_slash_commands(
    state: State<'_, AppState>,
    agent: String,
    cwd: Option<String>,
) -> Result<Value, String> {
    if let Some(r)=crate::plugins::packages::adapters::find(&state,&agent) {
        let home=home_dir_path(); let cwd=validate_slash_cwd(cwd.as_deref());
        let mut panel=collect_agent_slash_commands("",&home,cwd.as_deref());
        if r.manifest["agent"]["runtime"]["slashCommands"]==true {
            let seen:Vec<_>=panel.iter().filter_map(|c|c["cmd"].as_str().map(|s|s.trim_start_matches('/'))).collect();
            let extra:Vec<Value>=crate::plugins::packages::adapters::request(&r,"agent.slash",json!({"home":home,"cwd":cwd,"seen":seen})).await?;
            panel.extend(extra);
        }
        return Ok(json!(panel));
    }
    let key = normalize_agent_key(&agent);
    let commands = tokio::task::spawn_blocking(move || {
        let home = home_dir_path();
        let cwd_path = validate_slash_cwd(cwd.as_deref());
        collect_agent_slash_commands(
            &key,
            &home,
            cwd_path.as_deref(),
        )
    })
    .await
    .map_err(|e| format!("读取斜杠命令失败: {e}"))?;
    Ok(json!(commands))
}
