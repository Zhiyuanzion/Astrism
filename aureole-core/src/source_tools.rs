use std::{fs,path::Path};
use serde_json::{json,Value};
use tokio::process::Command;
use crate::path::{validate_safe_path,is_sensitive_filename,BLOCKED_PATH_SEGMENTS};
pub const MAX_DIR_ENTRIES: usize = 200;
pub const MAX_READ_LINES: usize = 300;
pub const MAX_TOOL_OUTPUT_CHARS: usize = 20_000;
pub const MAX_DIFF_CHARS: usize = 16_000;
pub const EXACT_LINE_COUNT_THRESHOLD: u64 = 8 * 1024 * 1024;

pub const SKIP_DIRS: &[&str] = &[
    ".git",
    "node_modules",
    "target",
    "dist",
    "build",
    ".next",
    ".nuxt",
    ".venv",
    "venv",
    "__pycache__",
    ".cache",
    ".turbo",
    ".parcel-cache",
    "out",
    "coverage",
    ".svelte-kit",
];

pub fn truncate_chars(text: &str, max_chars: usize) -> String {
    match text.char_indices().nth(max_chars) {
        Some((idx, _)) => format!("{}…", &text[..idx]),
        None => text.to_string(),
    }
}

pub fn json_escaped_chars_len(text: &str) -> usize {
    serde_json::to_string(text)
        .map(|s| s.chars().count().saturating_sub(2))
        .unwrap_or(0)
}

pub fn truncate_string_to_json_budget(
    text: &str,
    max_raw_chars: usize,
    max_encoded_chars: usize,
) -> (String, bool) {
    if text.chars().count() <= max_raw_chars && json_escaped_chars_len(text) <= max_encoded_chars {
        return (text.to_string(), false);
    }
    if max_raw_chars == 0 || max_encoded_chars == 0 {
        return (String::new(), true);
    }
    let char_offsets: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
    let total_chars = char_offsets.len();
    let max_prefix = total_chars.min(max_raw_chars.saturating_sub(1));
    let mut lo = 0usize;
    let mut hi = max_prefix;
    let mut best = String::new();
    while lo <= hi {
        let mid = (lo + hi) / 2;
        let end = if mid < total_chars {
            char_offsets[mid]
        } else {
            text.len()
        };
        let candidate = format!("{}…", &text[..end]);
        if candidate.chars().count() <= max_raw_chars
            && json_escaped_chars_len(&candidate) <= max_encoded_chars
        {
            best = candidate;
            lo = mid + 1;
        } else if mid == 0 {
            break;
        } else {
            hi = mid - 1;
        }
    }
    (best, true)
}

pub fn shrink_object_strings_to_budget(
    obj: &mut serde_json::Map<String, Value>,
    skip_keys: &[&str],
    max_chars: usize,
) {
    loop {
        let current_len = serde_json::to_string_pretty(&Value::Object(obj.clone()))
            .unwrap_or_default()
            .chars()
            .count();
        if current_len <= max_chars {
            break;
        }
        let excess = current_len - max_chars;
        let longest_key = obj
            .iter()
            .filter(|(k, v)| !skip_keys.contains(&k.as_str()) && v.is_string())
            .max_by_key(|(_, v)| v.as_str().map(json_escaped_chars_len).unwrap_or(0))
            .map(|(k, _)| k.clone());
        let Some(key) = longest_key else {
            break;
        };
        let val = obj
            .get(&key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if val.is_empty() {
            break;
        }
        let encoded_len = json_escaped_chars_len(&val);
        let target_encoded = encoded_len.saturating_sub(excess.max(1));
        let (shorter, _) = truncate_string_to_json_budget(&val, usize::MAX, target_encoded);
        if shorter == val {
            obj.insert(key, Value::String(String::new()));
        } else {
            obj.insert(key, Value::String(shorter));
        }
    }
}

/// Serialize a structured JSON object containing a list field within `max_chars`.
/// Shrinks the list (preserving prefix, or suffix when `keep_from_end` is true) before
/// serializing so the output is always valid JSON, within `max_chars`, and reports
/// `"truncated": true` whenever any item was omitted due to either an upstream cap
/// (`initially_truncated`) or the character budget.
pub fn serialize_bounded_json_list(
    mut base: serde_json::Map<String, Value>,
    list_key: &str,
    count_key: Option<&str>,
    items: &[Value],
    initially_truncated: bool,
    keep_from_end: bool,
    max_chars: usize,
) -> (String, usize, bool) {
    let build = |base: &serde_json::Map<String, Value>, count: usize, truncated: bool| -> String {
        let mut obj = base.clone();
        if let Some(ck) = count_key {
            obj.insert(ck.to_string(), json!(count));
        }
        if let Some(offset) = base.get("offset").and_then(Value::as_u64) {
            if truncated && count != 0 {
                obj.insert("next_offset".into(), json!(offset.saturating_add(count as u64)));
            }
        }
        obj.insert("truncated".to_string(), json!(truncated));
        let slice = if keep_from_end {
            &items[items.len().saturating_sub(count)..]
        } else {
            &items[..count]
        };
        obj.insert(list_key.to_string(), json!(slice));
        serde_json::to_string_pretty(&Value::Object(obj)).unwrap_or_default()
    };

    let full_out = build(&base, items.len(), initially_truncated);
    if full_out.chars().count() <= max_chars {
        return (full_out, items.len(), initially_truncated);
    }

    if items.is_empty() {
        base.insert("truncated".to_string(), json!(true));
        if let Some(ck) = count_key {
            base.insert(ck.to_string(), json!(0));
        }
        base.insert(list_key.to_string(), json!([]));
        shrink_object_strings_to_budget(&mut base, &["truncated", list_key], max_chars);
        let out = serde_json::to_string_pretty(&Value::Object(base)).unwrap_or_default();
        return (out, 0, true);
    }

    let mut lo = 0usize;
    let mut hi = items.len().saturating_sub(1);
    let mut best_count = 0usize;
    let mut best_out: Option<String> = None;

    while lo <= hi {
        let mid = (lo + hi) / 2;
        let candidate = build(&base, mid, true);
        if candidate.chars().count() <= max_chars {
            best_count = mid;
            best_out = Some(candidate);
            lo = mid + 1;
        } else if mid == 0 {
            break;
        } else {
            hi = mid - 1;
        }
    }

    if let Some(out) = best_out {
        return (out, best_count, true);
    }

    base.insert("truncated".to_string(), json!(true));
    if let Some(ck) = count_key {
        base.insert(ck.to_string(), json!(0));
    }
    base.insert(list_key.to_string(), json!([]));
    shrink_object_strings_to_budget(&mut base, &["truncated", list_key], max_chars);
    let out = serde_json::to_string_pretty(&Value::Object(base)).unwrap_or_default();
    (out, 0, true)
}

pub fn serialize_bounded_json_sections(
    mut obj: serde_json::Map<String, Value>,
    section_keys: &[&str],
    initially_truncated: bool,
    max_chars: usize,
) -> (String, bool) {
    obj.insert("truncated".to_string(), json!(initially_truncated));
    let full_out = serde_json::to_string_pretty(&Value::Object(obj.clone())).unwrap_or_default();
    if full_out.chars().count() <= max_chars {
        return (full_out, initially_truncated);
    }

    obj.insert("truncated".to_string(), json!(true));
    loop {
        let out = serde_json::to_string_pretty(&Value::Object(obj.clone())).unwrap_or_default();
        if out.chars().count() <= max_chars {
            return (out, true);
        }
        let target_key = section_keys
            .iter()
            .filter_map(|key| {
                let arr = obj.get(*key)?.as_array()?;
                if arr.is_empty() {
                    return None;
                }
                let size = serde_json::to_string(arr).map(|s| s.len()).unwrap_or(0);
                Some((*key, size))
            })
            .max_by_key(|(_, size)| *size)
            .map(|(k, _)| k);
        let Some(key) = target_key else {
            shrink_object_strings_to_budget(&mut obj, &["truncated"], max_chars);
            let out = serde_json::to_string_pretty(&Value::Object(obj)).unwrap_or_default();
            return (out, true);
        };
        if let Some(arr) = obj.get_mut(key).and_then(Value::as_array_mut) {
            arr.pop();
        }
    }
}

pub fn compact_path_label(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "(未指定路径)".to_string();
    }
    let norm = trimmed.replace('\\', "/");
    let parts: Vec<&str> = norm.split('/').filter(|s| !s.is_empty()).collect();
    if parts.len() <= 3 {
        trimmed.to_string()
    } else {
        format!("…/{}", parts[parts.len() - 2..].join("/"))
    }
}


pub fn display_clean_path(path: &Path) -> String {
    let raw = path.to_string_lossy();
    #[cfg(target_os = "windows")]
    {
        raw.strip_prefix(r"\\?\").unwrap_or(&raw).to_string()
    }
    #[cfg(not(target_os = "windows"))]
    {
        raw.into_owned()
    }
}

pub fn is_safe_git_ref(r: &str) -> bool {
    let trimmed = r.trim();
    !trimmed.is_empty()
        && trimmed.len() <= 128
        && !trimmed.starts_with('-')
        && !trimmed.contains("..")
        && trimmed.chars().all(|c| {
            c.is_ascii_alphanumeric()
                || matches!(c, '.' | '_' | '/' | '~' | '^' | ':' | '-' | '@')
        })
}

pub async fn run_git_readonly(cwd: &Path, args: &[&str]) -> Result<String, String> {
    let mut cmd = Command::new("git");
    cmd.arg("-C").arg(cwd);
    for a in args {
        cmd.arg(a);
    }
    cmd.kill_on_drop(true);
    #[cfg(target_os = "windows")]
    {
        cmd.creation_flags(0x0800_0000);
    }
    let output = cmd.output().await
        .map_err(|err| format!("执行 git 失败（请确认已安装 git）: {err}"))?;

    let stdout = String::from_utf8_lossy(&output.stdout).trim_end().to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim_end().to_string();
    if !output.status.success() {
        let detail = if !stderr.is_empty() { stderr } else { stdout };
        return Err(format!(
            "git 返回失败: {}",
            truncate_chars(&detail, 400)
        ));
    }
    Ok(stdout)
}

pub async fn exec_list_directory(args: &Value) -> Result<(String, String), String> {
    let raw_path = args
        .get("path")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let max_depth = args
        .get("max_depth")
        .and_then(Value::as_u64)
        .unwrap_or(1)
        .max(1) as usize;
    let offset = args["offset"].as_u64().unwrap_or(0);
    let include_hidden = args
        .get("include_hidden")
        .and_then(Value::as_bool)
        .unwrap_or(false);

    tokio::task::spawn_blocking(move || {
        let root = validate_safe_path(&raw_path, false, true)?;
        let mut entries = Vec::new();
        let mut truncated = false;
        let mut skip = offset;

        fn walk(
            root: &Path,
            dir: &Path,
            depth: usize,
            max_depth: usize,
            include_hidden: bool,
            entries: &mut Vec<Value>,
            skip: &mut u64,
            truncated: &mut bool,
        ) {
            if depth > max_depth || *truncated {
                return;
            }
            let Ok(read_dir) = fs::read_dir(dir) else {
                return;
            };
            let mut items: Vec<fs::DirEntry> = read_dir.flatten().collect();
            items.sort_by_key(|e| e.file_name().to_string_lossy().to_ascii_lowercase());

            for entry in items {
                if entries.len() >= MAX_DIR_ENTRIES {
                    *truncated = true;
                    return;
                }
                let name = entry.file_name().to_string_lossy().into_owned();
                let lower = name.to_ascii_lowercase();
                if !include_hidden && name.starts_with('.') && name != ".gitignore" {
                    continue;
                }
                let Ok(ft) = entry.file_type() else {
                    continue;
                };
                if ft.is_symlink() {
                    continue;
                }
                if ft.is_dir() {
                    if BLOCKED_PATH_SEGMENTS.contains(&lower.as_str()) {
                        continue;
                    }
                    let rel = entry
                        .path()
                        .strip_prefix(root)
                        .unwrap_or(&entry.path())
                        .to_string_lossy()
                        .replace('\\', "/");
                    let skipped = SKIP_DIRS.contains(&lower.as_str());
                    if *skip > 0 { *skip -= 1; } else { entries.push(json!({
                        "path": format!("{rel}/"),
                        "kind": "dir",
                        "skipped_subtree": skipped,
                    })); }
                    if !skipped && depth < max_depth {
                        walk(
                            root,
                            &entry.path(),
                            depth + 1,
                            max_depth,
                            include_hidden,
                            entries,
                            skip, truncated,
                        );
                    }
                } else if ft.is_file() {
                    if is_sensitive_filename(&name) {
                        continue;
                    }
                    if *skip > 0 { *skip -= 1; continue; }
                    let rel = entry
                        .path()
                        .strip_prefix(root)
                        .unwrap_or(&entry.path())
                        .to_string_lossy()
                        .replace('\\', "/");
                    let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
                    entries.push(json!({
                        "path": rel,
                        "kind": "file",
                        "size_bytes": size,
                    }));
                }
            }
        }

        walk(&root, &root, 1, max_depth, include_hidden, &mut entries, &mut skip, &mut truncated);
        let mut base = serde_json::Map::new();
        base.insert("offset".into(),json!(offset));
        base.insert("root".to_string(), json!(display_clean_path(&root)));
        let (out, count, final_truncated) = serialize_bounded_json_list(
            base,
            "entries",
            Some("count"),
            &entries,
            truncated,
            false,
            MAX_TOOL_OUTPUT_CHARS,
        );
        Ok((
            out,
            format!("{count} 项{}", if final_truncated { "（已截断）" } else { "" }),
        ))
    })
    .await
    .map_err(|err| format!("读取目录任务失败: {err}"))?
}

pub async fn exec_search_files(args: &Value) -> Result<(String, String), String> {
    let raw_path = args
        .get("path")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let query = args
        .get("query")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if query.is_empty() {
        return Err("搜索关键词 query 不能为空".to_string());
    }
    let case_sensitive = args
        .get("case_sensitive")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let file_ext = args
        .get("file_ext")
        .and_then(Value::as_str)
        .map(|s| s.trim().trim_start_matches('.').to_ascii_lowercase())
        .filter(|s| !s.is_empty());
    let max_results = args
        .get("max_results")
        .and_then(Value::as_u64)
        .unwrap_or(40)
        .max(1).min(MAX_TOOL_OUTPUT_CHARS as u64) as usize;
    let offset = args["offset"].as_u64().unwrap_or(0);

    tokio::task::spawn_blocking(move || {
        let root = validate_safe_path(&raw_path, false, true)?;
        let needle = if case_sensitive {
            query.clone()
        } else {
            query.to_ascii_lowercase()
        };

        let mut matches = Vec::new();
        let mut files_scanned = 0usize;
        let mut truncated = false;

        let mut skip = offset;
        let mut dirs = vec![root.clone()];
        'search: while let Some(dir) = dirs.pop() {
            let Ok(read_dir) = fs::read_dir(dir) else { continue };
            let mut items: Vec<_> = read_dir.flatten().collect();
            items.sort_by_key(|e| e.file_name());
            let mut children = Vec::new();
            for entry in items {
                let Ok(ft) = entry.file_type() else { continue };
                let name = entry.file_name().to_string_lossy().into_owned();
                if ft.is_dir() {
                    let lower = name.to_ascii_lowercase();
                    if !name.starts_with('.') && !SKIP_DIRS.contains(&lower.as_str())
                        && !BLOCKED_PATH_SEGMENTS.contains(&lower.as_str()) {
                        children.push(entry.path());
                    }
                    continue;
                }
                if !ft.is_file() || is_sensitive_filename(&name) { continue; }
                let path = entry.path();
                if let Some(ext) = &file_ext {
                    if !path.extension().is_some_and(|s| s.to_string_lossy().eq_ignore_ascii_case(ext)) { continue; }
                }
                use std::io::BufRead;
                let Ok(file) = fs::File::open(&path) else { continue };
                let mut reader = std::io::BufReader::new(file);
                if reader.fill_buf().map_or(true, |head| head.contains(&0)) { continue; }
                files_scanned += 1;
                let rel = path.strip_prefix(&root).unwrap_or(&path).to_string_lossy().replace('\\', "/");
                let mut bytes = Vec::new();
                for line_no in 1usize.. {
                    bytes.clear();
                    if !matches!(reader.read_until(b'\n', &mut bytes), Ok(n) if n > 0) { break; }
                    let line = String::from_utf8_lossy(&bytes);
                    let hit = if case_sensitive { line.contains(&needle) } else { line.to_ascii_lowercase().contains(&needle) };
                    if !hit { continue; }
                    if skip > 0 { skip -= 1; continue; }
                    if matches.len() == max_results {
                        truncated = true;
                        break 'search;
                    }
                    matches.push(format!("{rel}:{line_no}: {}", truncate_chars(line.trim(), 180)));
                }
            }
            dirs.extend(children.into_iter().rev());
        }

        let match_values: Vec<Value> = matches.into_iter().map(Value::String).collect();
        let mut base = serde_json::Map::new();
        base.insert("root".to_string(), json!(display_clean_path(&root)));
        base.insert("query".to_string(), json!(query));
        base.insert("offset".into(),json!(offset));
        base.insert("files_scanned".to_string(), json!(files_scanned));
        let (out, hit_count, final_truncated) = serialize_bounded_json_list(
            base,
            "matches",
            Some("match_count"),
            &match_values,
            truncated,
            false,
            MAX_TOOL_OUTPUT_CHARS,
        );
        Ok((
            out,
            format!(
                "{hit_count} 处命中（扫描 {files_scanned} 文件{}）",
                if final_truncated { "，已截断" } else { "" }
            ),
        ))
    })
    .await
    .map_err(|err| format!("搜索文件任务失败: {err}"))?
}

pub async fn exec_git_inspect(args: &Value) -> Result<(String, String), String> {
    let raw_path = args.get("path").and_then(Value::as_str).unwrap_or("");
    let action = args
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or("status")
        .trim();
    let limit = args
        .get("limit")
        .and_then(Value::as_u64)
        .unwrap_or(10)
        .max(1);
    let target_ref = args
        .get("target_ref")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let offset = args["offset"].as_u64().unwrap_or(0) as usize;

    let repo_dir = validate_safe_path(raw_path, false, true)?;
    if let Some(r) = target_ref {
        if !is_safe_git_ref(r) {
            return Err(format!("非法的 git target_ref 参数: {r}"));
        }
    }

    let limit_str = limit.to_string();
    let stdout = match action {
        "status" => run_git_readonly(&repo_dir, &["status", "--short", "--branch"]).await?,
        "log" => {
            run_git_readonly(
                &repo_dir,
                &[
                    "log",
                    "-n",
                    &limit_str,
                    "--date=short",
                    "--pretty=format:%h %ad %an | %s",
                ],
            )
            .await?
        }
        "branches" => run_git_readonly(&repo_dir, &["branch", "-vv", "--no-color"]).await?,
        "diff_stat" => {
            if let Some(r) = target_ref {
                run_git_readonly(&repo_dir, &["diff", "--stat", r]).await?
            } else {
                run_git_readonly(&repo_dir, &["diff", "--stat"]).await?
            }
        }
        "diff" => {
            if let Some(r) = target_ref {
                run_git_readonly(&repo_dir, &["diff", "--no-color", r]).await?
            } else {
                run_git_readonly(&repo_dir, &["diff", "--no-color"]).await?
            }
        }
        other => return Err(format!("不支持的 git_inspect action: {other}")),
    };

    let line_count = stdout.lines().count();
    let total_chars = stdout.chars().count();
    let slice_start_byte = stdout
        .char_indices()
        .nth(offset)
        .map(|(idx, _)| idx)
        .unwrap_or(stdout.len());
    let remaining_stdout = &stdout[slice_start_byte..];
    let mut shell = serde_json::Map::new();
    shell.insert("repo".to_string(), json!(display_clean_path(&repo_dir)));
    shell.insert("action".to_string(), json!(action));
    shell.insert("lines".to_string(), json!(line_count));
    shell.insert("offset".to_string(), json!(offset));
    shell.insert("total_chars".to_string(), json!(total_chars));
    shell.insert("next_offset".to_string(), json!(total_chars));
    shell.insert("truncated".to_string(), json!(false));
    shell.insert("output".to_string(), json!(""));
    shrink_object_strings_to_budget(
        &mut shell,
        &["action", "output", "truncated"],
        MAX_TOOL_OUTPUT_CHARS.saturating_sub(96),
    );
    let base_chars = serde_json::to_string_pretty(&Value::Object(shell.clone()))
        .unwrap_or_default()
        .chars()
        .count();
    let max_encoded = MAX_TOOL_OUTPUT_CHARS.saturating_sub(base_chars);
    let max_raw = if action == "diff" {
        MAX_DIFF_CHARS
    } else {
        MAX_TOOL_OUTPUT_CHARS
    };
    let (body, truncated) = truncate_string_to_json_budget(remaining_stdout, max_raw, max_encoded);
    let consumed_chars = if truncated {
        body.trim_end_matches('…').chars().count()
    } else {
        remaining_stdout.chars().count()
    };
    let next_offset = (truncated && consumed_chars > 0)
        .then_some(offset.saturating_add(consumed_chars));
    if let Some(next) = next_offset {
        shell.insert("next_offset".to_string(), json!(next));
    } else {
        shell.remove("next_offset");
    }
    shell.insert("truncated".to_string(), json!(truncated));
    shell.insert(
        "output".to_string(),
        json!(if body.is_empty() { "(无输出)" } else { &body }),
    );
    let out = serde_json::to_string_pretty(&Value::Object(shell)).unwrap_or_default();
    Ok((
        out,
        format!("{action} · {line_count} 行{}", if truncated { "（已截断，可用 next_offset 续读）" } else { "" }),
    ))
}


pub fn list_directory_definition()->Value {
json!({
            "type": "function",
            "function": {
                "name": "list_directory",
                "description": "只读列出指定本地目录的文件和子目录（自动跳过 node_modules/.git/target 等重目录及敏感文件）。不可扫描磁盘根目录。",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": { "type": "string", "description": "要查看的本地目录绝对路径。" },
                        "max_depth": { "type":"integer", "minimum":1, "description":"遍历深度，默认 1。" },
                        "offset": { "type":"integer", "minimum":0, "description":"继续读取时传上页 next_offset。" },
                        "include_hidden": { "type": "boolean", "description": "是否显示普通隐藏文件（敏感文件始终屏蔽），默认 false。" }
                    },
                    "required": ["path"]
                }
            }
        })
}

pub fn search_files_definition()->Value {
json!({
            "type": "function",
            "function": {
                "name": "search_files",
                "description": "在指定项目目录中只读搜索文本内容，返回匹配的相对路径、行号与代码片段。",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": { "type": "string", "description": "搜索根目录的绝对路径。" },
                        "query": { "type": "string", "description": "要搜索的文本关键词。" },
                        "case_sensitive": { "type": "boolean", "description": "是否区分大小写，默认 false。" },
                        "file_ext": { "type": "string", "description": "可选，仅搜索指定扩展名（如 rs、js、md、json，不带点）。" },
                        "offset": { "type":"integer", "minimum":0, "description":"继续搜索时传上页 next_offset。" },
                        "max_results": { "type":"integer", "minimum":1, "description":"每页期望条数，默认 40，按输出空间分页。" }
                    },
                    "required": ["path", "query"]
                }
            }
        })
}

pub fn git_inspect_definition()->Value {
json!({
            "type": "function",
            "function": {
                "name": "git_inspect",
                "description": "对本地 Git 仓库执行只读检查（status、log、branches、diff_stat、diff）。严禁任何修改操作。",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": { "type": "string", "description": "Git 仓库所在目录的绝对路径。" },
                        "action": {
                            "type": "string",
                            "enum": ["status", "log", "branches", "diff_stat", "diff"],
                            "description": "只读检查动作。"
                        },
                        "limit": { "type": "integer", "description": "仅 action=log 时有效，返回提交条数（正整数），默认 10。" },
                        "target_ref": { "type": "string", "description": "可选，diff_stat/diff 对比目标（如 HEAD~1 或 main）。" },
                        "offset": { "type": "integer", "minimum": 0, "description": "继续翻页读取较长 Git 输出时传上页 next_offset（字符偏移）。" }
                    },
                    "required": ["path", "action"]
                }
            }
        })
}
