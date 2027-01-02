use std::{collections::HashMap,path::{Path,PathBuf,Component},process::Stdio,sync::{atomic::{AtomicU64,Ordering},LazyLock,Mutex}};
use serde_json::{Value,json};
use tokio::io::{AsyncRead,AsyncReadExt};
const MAX_COMMAND_PAGE_BYTES: usize = 12_000;
const MAX_CAPTURED_STREAM_BYTES: usize = 64 * 1024 * 1024;
const MAX_CACHED_OUTPUTS_PER_SESSION: usize = 16;

struct CapturedCommandOutput {
    seq: u64,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
}

static COMMAND_OUTPUT_SEQ: AtomicU64 = AtomicU64::new(1);
static COMMAND_OUTPUTS: LazyLock<Mutex<HashMap<(String, String), CapturedCommandOutput>>> =
    LazyLock::new(Mutex::default);

fn slice_utf8_page(bytes: &[u8], offset: usize, max_bytes: usize) -> (String, Option<usize>, bool) {
    let total = bytes.len();
    if offset >= total {
        return (String::new(), None, false);
    }
    let page_limit = max_bytes.max(1);
    let mut end = offset.saturating_add(page_limit).min(total);
    // Avoid splitting a multi-byte UTF-8 sequence when possible.
    if end < total {
        let mut adjusted = end;
        let floor = offset.saturating_add(page_limit.saturating_sub(3));
        while adjusted > offset && adjusted > floor && (bytes[adjusted] & 0xC0) == 0x80 {
            adjusted -= 1;
        }
        if adjusted > offset {
            end = adjusted;
        }
    }
    let text = String::from_utf8_lossy(&bytes[offset..end]).into_owned();
    let next_offset = (end < total).then_some(end);
    (text, next_offset, next_offset.is_some())
}

fn store_command_output(session_id: &str, stdout: Vec<u8>, stderr: Vec<u8>) -> String {
    let seq = COMMAND_OUTPUT_SEQ.fetch_add(1, Ordering::Relaxed);
    let output_id = format!("cmd-{seq}");
    if let Ok(mut guard) = COMMAND_OUTPUTS.lock() {
        let session_keys: Vec<(u64, (String, String))> = guard
            .iter()
            .filter(|((sid, _), _)| sid == session_id)
            .map(|(k, v)| (v.seq, k.clone()))
            .collect();
        if session_keys.len() >= MAX_CACHED_OUTPUTS_PER_SESSION {
            let mut sorted = session_keys;
            sorted.sort_by_key(|(s, _)| *s);
            let remove_count = sorted.len() + 1 - MAX_CACHED_OUTPUTS_PER_SESSION;
            for (_, key) in sorted.into_iter().take(remove_count) {
                guard.remove(&key);
            }
        }
        guard.insert(
            (session_id.to_string(), output_id.clone()),
            CapturedCommandOutput { seq, stdout, stderr },
        );
    }
    output_id
}

pub fn read_command_output(session_id: &str, args: &Value) -> Result<Value, String> {
    let output_id = args["output_id"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or("缺少 output_id")?;
    let stream = args["stream"].as_str().unwrap_or("stdout");
    if !matches!(stream, "stdout" | "stderr") {
        return Err("stream 仅支持 stdout 或 stderr".into());
    }
    let offset = args["offset"].as_u64().unwrap_or(0) as usize;
    let max_bytes = args["max_bytes"]
        .as_u64()
        .unwrap_or(MAX_COMMAND_PAGE_BYTES as u64)
        .clamp(1, MAX_COMMAND_PAGE_BYTES as u64) as usize;
    let guard = COMMAND_OUTPUTS.lock().map_err(|_| "命令输出缓存不可用")?;
    let entry = guard
        .get(&(session_id.to_string(), output_id.to_string()))
        .ok_or("未找到对应的命令输出，可能属于其他会话或已被清理")?;
    let bytes = if stream == "stderr" { &entry.stderr } else { &entry.stdout };
    let (content, next_offset, truncated) = slice_utf8_page(bytes, offset, max_bytes);
    Ok(json!({
        "output_id": output_id,
        "stream": stream,
        "offset": offset,
        "next_offset": next_offset,
        "total_bytes": bytes.len(),
        "truncated": truncated,
        "content": content,
    }))
}

pub fn ensure_trusted_root(cwd: &str) -> Result<(), String> {
    let root = crate::path::validate_safe_path(cwd, false, true)?;
    if root != PathBuf::from(cwd) {
        return Err("当前项目的真实工作树已变化，请重新打开会话".into());
    }
    Ok(())
}

pub fn target_path(cwd: &str, raw: &str) -> Result<PathBuf, String> {
    let root = Path::new(cwd);
    ensure_trusted_root(cwd)?;
    crate::project_member::validate_project_path(root, raw)?;
    let p = Path::new(raw);
    Ok(if p.is_absolute() { p.to_path_buf() } else { root.join(p) })
}

fn validate_write_segment(name: &str) -> Result<(), String> {
    if name.eq_ignore_ascii_case(".git") {
        return Err("禁止写入 Git 内部目录".into());
    }
    #[cfg(windows)]
    {
        let stem = name.split('.').next().unwrap_or("").to_ascii_uppercase();
        let reserved = matches!(stem.as_str(), "CON"|"PRN"|"AUX"|"NUL"|"CONIN$"|"CONOUT$")
            || ((stem.starts_with("COM") || stem.starts_with("LPT"))
                && stem.chars().count()==4 && stem.chars().last().is_some_and(|ch|matches!(ch,'1'..='9'|'¹'|'²'|'³')));
        if reserved || name.ends_with('.') || name.ends_with(' ') || name.chars().any(|c| c.is_control() || matches!(c, ':'|'<'|'>'|'|'|'?'|'*'|'"')) {
            return Err("禁止 Windows 设备名、数据流或别名路径".into());
        }
    }
    Ok(())
}

pub fn file_for_write(cwd: &str, raw: &str) -> Result<PathBuf, String> {
    let target = target_path(cwd, raw)?;
    if target.components().any(|c| match c {
        Component::Normal(n) => n.to_string_lossy().eq_ignore_ascii_case(".git"),
        _ => false,
    }) { return Err("禁止写入 Git 内部目录".into()); }
    let name = target.file_name().and_then(|n| n.to_str()).ok_or("文件名无效")?;
    if crate::path::is_sensitive_filename(name) { return Err("禁止写入敏感文件".into()); }
    validate_write_segment(name)?;
    let parent = target.parent().ok_or("文件目录无效")?;
    // Walk up to the nearest existing ancestor so `mode="create"` can create
    // missing subdirectories inside the worktree while still pinning the real
    // ancestor against symlink escapes.
    let mut existing_ancestor = parent;
    let mut missing_dirs: Vec<String> = Vec::new();
    loop {
        match std::fs::symlink_metadata(existing_ancestor) {
            Ok(m) if m.file_type().is_symlink() || !m.is_dir() => {
                return Err("不允许通过链接或非目录路径写入".into());
            }
            Ok(_) => break,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let seg = existing_ancestor.file_name().and_then(|n| n.to_str()).ok_or("文件目录无效")?;
                validate_write_segment(seg)?;
                missing_dirs.push(seg.to_string());
                existing_ancestor = existing_ancestor.parent().ok_or("文件目录无效")?;
            }
            Err(e) => return Err(e.to_string()),
        }
    }
    let canonical_ancestor = crate::path::validate_safe_path(&existing_ancestor.to_string_lossy(), false, true)?;
    if !canonical_ancestor.starts_with(Path::new(cwd)) || canonical_ancestor.components().any(|c| match c {
        Component::Normal(n) => n.to_string_lossy().eq_ignore_ascii_case(".git"),
        _ => false,
    }) { return Err("禁止写入工作树以外或 Git 内部目录".into()); }
    let mut pinned_parent = canonical_ancestor;
    for seg in missing_dirs.into_iter().rev() {
        pinned_parent.push(seg);
    }
    match std::fs::symlink_metadata(&target) {
        Ok(m) if m.file_type().is_symlink() || !m.is_file() => return Err("不允许写入链接或非普通文件".into()),
        Ok(_) => { crate::path::validate_safe_path(&target.to_string_lossy(), true, false)?; }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.to_string()),
    }
    // Pin the real ancestor + validated relative dirs, so a symlink inside the
    // project cannot redirect the approved filename while confirmation is open.
    Ok(pinned_parent.join(name))
}

async fn drain(mut reader: impl AsyncRead + Unpin) -> Result<(Vec<u8>, bool), String> {
    let mut kept = Vec::new();
    let mut buf = [0; 8192];
    let mut capped = false;
    loop {
        let n = reader.read(&mut buf).await.map_err(|e| e.to_string())?;
        if n == 0 { break; }
        let room = MAX_CAPTURED_STREAM_BYTES.saturating_sub(kept.len());
        if room == 0 {
            capped = true;
            continue;
        }
        let take = n.min(room);
        kept.extend_from_slice(&buf[..take]);
        if take < n {
            capped = true;
        }
    }
    Ok((kept, capped))
}

pub fn resolve_command_program(program: &str) -> PathBuf {
    #[cfg(windows)]
    {
        let p = Path::new(program);
        // On Windows, CreateProcessW does not resolve bare `.cmd`/`.bat` shims
        // like `npm`, `npx`, `pnpm`, or `yarn` from PATH. Resolve via PATH + PATHEXT.
        if !program.contains(['\\', '/']) && p.extension().is_none() {
            if let Some(path_var) = std::env::var_os("PATH") {
                let pathext = std::env::var("PATHEXT")
                    .unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".to_string());
                let exts: Vec<String> = pathext
                    .split(';')
                    .map(|s| s.trim().to_ascii_lowercase())
                    .filter(|s| s.starts_with('.'))
                    .collect();
                for dir in std::env::split_paths(&path_var) {
                    for ext in &exts {
                        let candidate = dir.join(format!("{program}{ext}"));
                        if candidate.is_file() {
                            return candidate;
                        }
                    }
                }
            }
        }
    }
    PathBuf::from(program)
}

pub fn command_cwd(cwd: &str) -> PathBuf {
    #[cfg(windows)]
    {
        // Strip Windows extended-length prefix (\\?\C:\...) before spawning
        // child processes: cmd.exe and .cmd shims (npm/pnpm/npx) reject \\?\
        // working directories and fall back to C:\Windows.
        if let Some(rest) = cwd.strip_prefix(r"\\?\") {
            let bytes = rest.as_bytes();
            if bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'\\' {
                return PathBuf::from(rest);
            }
        }
    }
    PathBuf::from(cwd)
}

pub async fn command(session_id: &str, cwd: &str, args: &Value) -> Result<Value, String> {
    ensure_trusted_root(cwd)?;
    let program = args["program"].as_str().filter(|s| !s.trim().is_empty() && !s.contains(char::is_control)).ok_or("缺少有效程序")?;
    let argv = args["args"].as_array().ok_or("args 必须是数组")?;
    let argv: Vec<&str> = argv.iter().map(|v| v.as_str().ok_or("命令参数必须为字符串")).collect::<Result<_,_>>()?;
    let resolved_program = resolve_command_program(program);
    let mut cmd = tokio::process::Command::new(&resolved_program);
    cmd.args(argv).current_dir(command_cwd(cwd)).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    #[cfg(windows)] { cmd.creation_flags(0x0800_0000); }
    let mut child = cmd.spawn().map_err(|e| format!("启动命令失败: {e}"))?;
    let stdout = child.stdout.take().ok_or("无法读取 stdout")?;
    let stderr = child.stderr.take().ok_or("无法读取 stderr")?;
    let (status, (out_bytes, out_capped), (err_bytes, err_capped)) = tokio::try_join!(
        async { child.wait().await.map_err(|e| e.to_string()) }, drain(stdout), drain(stderr)
    )?;
    let out_total = out_bytes.len();
    let err_total = err_bytes.len();
    let (out, out_next, out_truncated) = slice_utf8_page(&out_bytes, 0, MAX_COMMAND_PAGE_BYTES / 2);
    let (err, err_next, err_truncated) = slice_utf8_page(&err_bytes, 0, MAX_COMMAND_PAGE_BYTES / 2);
    let output_id = if out_truncated || err_truncated {
        Some(store_command_output(session_id, out_bytes, err_bytes))
    } else {
        None
    };
    let mut payload = json!({
        "ok": status.success(),
        "exit_code": status.code(),
        "stdout": out,
        "stderr": err,
        "stdout_total_bytes": out_total,
        "stderr_total_bytes": err_total,
        "stdout_truncated": out_truncated || out_capped,
        "stderr_truncated": err_truncated || err_capped,
    });
    if let Some(next) = out_next { payload["stdout_next_offset"] = json!(next); }
    if let Some(next) = err_next { payload["stderr_next_offset"] = json!(next); }
    if let Some(id) = output_id { payload["output_id"] = json!(id); }
    Ok(payload)
}
