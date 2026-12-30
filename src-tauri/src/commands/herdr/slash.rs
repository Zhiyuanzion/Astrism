use super::*;

pub(super) const MAX_SLASH_SCAN_FILES: usize = 128;
const MAX_SLASH_FILE_BYTES: u64 = 4 * 1024;
const MAX_SLASH_DEPTH: usize = 4;
pub(super) const MAX_SLASH_DESC_CHARS: usize = 120;
const MAX_SLASH_CMD_CHARS: usize = 64;

pub(super) fn truncate_chars(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() && max_chars > 1 {
        let clipped: String = text.chars().take(max_chars - 1).collect();
        format!("{}…", clipped.trim_end())
    } else {
        head
    }
}

pub(super) fn clean_slash_token(raw: &str) -> Option<String> {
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

fn push_slash_cmd(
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

pub(super) fn unquote_yaml_scalar(raw: &str) -> String {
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
pub(super) fn parse_markdown_command_meta(raw: &str) -> (Option<String>, Option<String>) {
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

pub(super) fn read_bounded_utf8(path: &Path, max_bytes: u64) -> Option<String> {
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

fn scan_markdown_commands(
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

pub(super) fn scan_skill_dirs(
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

pub(super) fn validate_slash_cwd(cwd: Option<&str>) -> Option<PathBuf> {
    let raw = cwd?.trim();
    if raw.is_empty() || raw.chars().any(char::is_control) {
        return None;
    }
    let path = PathBuf::from(raw);
    path.is_dir().then_some(path)
}

pub(super) fn collect_agent_slash_commands(
    key: &str,
    home: &Path,
    claude_dir: Option<&Path>,
    codex_dir: Option<&Path>,
    pi_doc: Option<&str>,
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
    match key {
        "native" => {
            if let Some(project) = cwd {
                scan_skill_dirs(&project.join(".agents").join("skills"), &mut budget, &mut commands, &mut seen);
            }
            for skill in crate::builtin_skills::AUREOLE_SKILLS {
                push_slash_cmd(&mut commands, &mut seen, skill.id, skill.description(), false, "skill", None);
            }
        }
        "claude" => {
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
                push_slash_cmd(&mut commands, &mut seen, cmd, desc, false, "builtin", None);
            }
            let base = claude_dir
                .map(Path::to_path_buf)
                .unwrap_or_else(|| home.join(".claude"));
            scan_markdown_commands(&base.join("commands"), &mut budget, &mut commands, &mut seen);
            scan_skill_dirs(&base.join("skills"), &mut budget, &mut commands, &mut seen);
            if let Some(project) = cwd {
                let local = project.join(".claude");
                scan_markdown_commands(&local.join("commands"), &mut budget, &mut commands, &mut seen);
                scan_skill_dirs(&local.join("skills"), &mut budget, &mut commands, &mut seen);
            }
        }
        "codex" => {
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
                push_slash_cmd(&mut commands, &mut seen, cmd, desc, false, "builtin", None);
            }
            let base = codex_dir
                .map(Path::to_path_buf)
                .unwrap_or_else(|| home.join(".codex"));
            scan_markdown_commands(&base.join("prompts"), &mut budget, &mut commands, &mut seen);
            scan_skill_dirs(&base.join("skills"), &mut budget, &mut commands, &mut seen);
            if let Some(project) = cwd {
                scan_skill_dirs(&project.join(".codex").join("skills"), &mut budget, &mut commands, &mut seen);
            }
        }
        "omp" => {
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
                push_slash_cmd(&mut commands, &mut seen, cmd, desc, false, "builtin", None);
            }
            let base = home.join(".omp").join("agent");
            scan_markdown_commands(&base.join("commands"), &mut budget, &mut commands, &mut seen);
            scan_skill_dirs(&base.join("skills"), &mut budget, &mut commands, &mut seen);
            if let Some(project) = cwd {
                scan_skill_dirs(&project.join(".omp").join("skills"), &mut budget, &mut commands, &mut seen);
            }
        }
        "pi" => {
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
                    push_slash_cmd(&mut commands, &mut seen, cmd_name, desc, false, "builtin", Some(cmd));
                }
            }
            let base = home.join(".pi").join("agent");
            scan_markdown_commands(&base.join("commands"), &mut budget, &mut commands, &mut seen);
            scan_skill_dirs(&base.join("skills"), &mut budget, &mut commands, &mut seen);
        }
        "agy" | "antigravity" => {
            for (cmd, desc) in [
                ("/compact", "压缩当前对话上下文"),
                ("/status", "查看会话与模型状态"),
                ("/clear", "清空当前对话历史"),
                ("/review", "审查代码变更"),
                ("/plan", "进入或切换规划模式"),
            ] {
                push_slash_cmd(&mut commands, &mut seen, cmd, desc, false, "builtin", None);
            }
            scan_skill_dirs(
                &home.join(".gemini").join("config").join("skills"),
                &mut budget,
                &mut commands,
                &mut seen,
            );
        }
        "kimi" | "kimi-code" => {
            // These are Kimi's ACP commands, not TUI-only actions.
            for (cmd, desc) in [
                ("/compact", "压缩上下文"), ("/status", "会话状态"),
                ("/usage", "Token 用量"), ("/mcp", "MCP 状态"),
                ("/tasks", "后台任务"), ("/help", "ACP 命令"),
            ] { push_slash_cmd(&mut commands, &mut seen, cmd, desc, false, "builtin", None); }
            let kimi_home = std::env::var_os("KIMI_CODE_HOME").filter(|v| !v.is_empty())
                .map(PathBuf::from).unwrap_or_else(|| home.join(".kimi-code"));
            scan_skill_dirs(&kimi_home.join("skills"), &mut budget, &mut commands, &mut seen);
            scan_skill_dirs(&home.join(".agents/skills"), &mut budget, &mut commands, &mut seen);
            if let Some(project) = cwd {
                scan_skill_dirs(&project.join(".kimi-code/skills"), &mut budget, &mut commands, &mut seen);
                scan_skill_dirs(&project.join(".agents/skills"), &mut budget, &mut commands, &mut seen);
            }
        }
        "dsh" => {
            for (cmd, desc) in [
                ("/compact", "压缩当前对话上下文"),
                ("/status", "查看会话与模型状态"),
                ("/clear", "清空当前对话历史"),
                ("/review", "审查代码变更"),
                ("/plan", "进入或切换规划模式"),
            ] {
                push_slash_cmd(&mut commands, &mut seen, cmd, desc, false, "builtin", None);
            }
            scan_markdown_commands(
                &home.join(".dsh").join("commands"),
                &mut budget,
                &mut commands,
                &mut seen,
            );
        }
        _ => {}
    }

    commands
}

/// Slash commands and skills for each agent, plus the commands handled locally
/// by the panel. `cwd` is optional for backward compatibility.
#[tauri::command]
pub async fn herdr_agent_slash_commands(
    _state: State<'_, AppState>,
    agent: String,
    cwd: Option<String>,
) -> Result<Value, String> {
    let key = normalize_agent_key(&agent);
    let commands = tokio::task::spawn_blocking(move || {
        let home = home_dir_path();
        let claude_dir = std::env::var_os("CLAUDE_CONFIG_DIR")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from);
        let codex_dir = crate::commands::agents::codex::home();
        let pi_doc = if key == "pi" {
            pi_cli_entry().and_then(|entry| {
                // The npm package ships the reference next to cli.js
                // (dist/bundle/slash-commands.md); fall back to pkg-root docs/.
                let bundle_dir = Path::new(&entry).parent()?.to_path_buf();
                let beside = bundle_dir.join("slash-commands.md");
                if beside.is_file() {
                    return std::fs::read_to_string(beside).ok();
                }
                let pkg = bundle_dir.parent()?.parent()?.to_path_buf();
                std::fs::read_to_string(pkg.join("docs").join("slash-commands.md")).ok()
            })
        } else {
            None
        };
        let cwd_path = validate_slash_cwd(cwd.as_deref());
        collect_agent_slash_commands(
            &key,
            &home,
            claude_dir.as_deref(),
            codex_dir.as_deref(),
            pi_doc.as_deref(),
            cwd_path.as_deref(),
        )
    })
    .await
    .map_err(|e| format!("读取斜杠命令失败: {e}"))?;
    Ok(json!(commands))
}
