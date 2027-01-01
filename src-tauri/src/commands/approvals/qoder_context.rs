//! Qoder CN context window size and real occupancy.
//! Qoder's ACP server emits neither `usage_update` nor model window sizes, so we
//! resolve effective windows from the local `qoderclicn --sdk` daemon catalog and
//! read the exact `context_usage_ratio` persisted on each session JSONL record.

use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;

const CACHE_TTL: Duration = Duration::from_secs(5 * 60);
const SDK_TIMEOUT: Duration = Duration::from_secs(20);

struct WindowCache {
    fetched_at: Option<Instant>,
    windows: BTreeMap<String, u64>,
}

static WINDOW_CACHE: LazyLock<Mutex<WindowCache>> = LazyLock::new(|| {
    Mutex::new(WindowCache { fetched_at: None, windows: BTreeMap::new() })
});
static FETCH_LOCK: LazyLock<tokio::sync::Mutex<()>> = LazyLock::new(|| tokio::sync::Mutex::new(()));

pub(crate) fn is_qoder_agent(key: &str, cli_hint: Option<&str>) -> bool {
    key.eq_ignore_ascii_case("qoder")
        || key.eq_ignore_ascii_case("qoder-cn")
        || cli_hint
            .and_then(|p| Path::new(p).file_stem())
            .is_some_and(|stem| stem.to_string_lossy().to_ascii_lowercase().starts_with("qoderclicn"))
}

fn home_dir() -> Option<PathBuf> {
    crate::commands::transcripts::home_dir()
}

fn resolve_cli(hint: Option<&str>) -> Option<PathBuf> {
    let valid = |p: &Path| {
        p.is_file()
            && p.extension()
                .map_or(true, |ext| !matches!(ext.to_string_lossy().to_ascii_lowercase().as_str(), "cmd" | "bat" | "ps1"))
    };
    if let Some(raw) = hint.map(str::trim).filter(|s| !s.is_empty()) {
        let p = PathBuf::from(raw);
        if valid(&p) {
            return Some(p);
        }
    }
    if let Ok(env_path) = std::env::var("QODERCN_PATH") {
        let p = PathBuf::from(env_path.trim());
        if valid(&p) {
            return Some(p);
        }
    }
    for name in ["qoderclicn", "qodercn"] {
        if let Some(found) = crate::commands::herdr::find_agent_executable(name) {
            let p = PathBuf::from(found);
            if valid(&p) {
                return Some(p);
            }
        }
    }
    let home = home_dir()?;
    let fallback = home
        .join(".qoder-cn")
        .join("bin")
        .join("qoderclicn")
        .join(if cfg!(windows) { "qoderclicn.exe" } else { "qoderclicn" });
    valid(&fallback).then_some(fallback)
}

fn is_valid_window(w: u64, max_input: u64, available: &[u64]) -> bool {
    if w == 0 {
        return false;
    }
    if available.is_empty() {
        w <= max_input
    } else {
        available.contains(&w)
    }
}

fn window_for_entry(entry: &Value, global_override: Option<u64>) -> u64 {
    let max_input = entry["maxInputTokens"].as_u64().filter(|n| *n > 0).unwrap_or(1_048_576);
    let available: Vec<u64> = entry["availableContextWindows"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_u64)
        .filter(|n| *n > 0)
        .collect();
    if let Some(t) = global_override.filter(|w| is_valid_window(*w, max_input, &available)) {
        return t;
    }
    if let Some(r) = entry["defaultContextWindow"]
        .as_u64()
        .filter(|w| is_valid_window(*w, max_input, &available))
    {
        return r;
    }
    max_input
}

fn settings_overrides(model_id: &str) -> (Option<u64>, Option<u64>) {
    let Some(path) = home_dir().map(|h| h.join(".qoder-cn").join("settings.json")) else {
        return (None, None);
    };
    let Ok(text) = std::fs::read_to_string(path) else {
        return (None, None);
    };
    let Ok(v) = serde_json::from_str::<Value>(&text) else {
        return (None, None);
    };
    let global = v["model"]["contextWindow"].as_u64();
    let pref = v["model"]["preferences"][model_id]["contextWindow"].as_u64();
    (global, pref)
}

fn build_window_map(models: &[Value]) -> BTreeMap<String, u64> {
    let mut out = BTreeMap::new();
    for entry in models {
        let Some(value) = entry["value"].as_str().filter(|s| !s.trim().is_empty()) else {
            continue;
        };
        let model_id = entry["modelId"].as_str().unwrap_or(value);
        let (global, pref) = settings_overrides(value);
        let window = window_for_entry(entry, pref.or(global));
        out.insert(value.to_string(), window);
        if !model_id.is_empty() {
            out.entry(model_id.to_string()).or_insert(window);
        }
    }
    out
}

pub(crate) async fn model_windows(cli_hint: Option<&str>) -> BTreeMap<String, u64> {
    {
        let cache = WINDOW_CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if cache
            .fetched_at
            .is_some_and(|at| at.elapsed() < CACHE_TTL && !cache.windows.is_empty())
        {
            return cache.windows.clone();
        }
    }
    let _guard = FETCH_LOCK.lock().await;
    {
        let cache = WINDOW_CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if cache
            .fetched_at
            .is_some_and(|at| at.elapsed() < CACHE_TTL && !cache.windows.is_empty())
        {
            return cache.windows.clone();
        }
    }
    if let Some(exe) = resolve_cli(cli_hint) {
        if let Ok(Ok(windows)) = tokio::time::timeout(SDK_TIMEOUT, fetch_windows_sdk(&exe)).await {
            if !windows.is_empty() {
                let mut cache = WINDOW_CACHE.lock().unwrap_or_else(|e| e.into_inner());
                cache.fetched_at = Some(Instant::now());
                cache.windows = windows.clone();
                return windows;
            }
        }
    }
    WINDOW_CACHE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .windows
        .clone()
}

async fn fetch_windows_sdk(exe: &Path) -> Result<BTreeMap<String, u64>, String> {
    let mut cmd = Command::new(exe);
    cmd.arg("--sdk")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .env_remove("QODER_SDK_AUTH_PAYLOAD_FILE");
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);
    let mut child = cmd.spawn().map_err(|e| format!("启动 qoderclicn --sdk 失败：{e}"))?;
    let mut stdin = child.stdin.take().ok_or("缺少 --sdk stdin")?;
    let stdout = child.stdout.take().ok_or("缺少 --sdk stdout")?;
    let result = fetch_windows_inner(&mut stdin, stdout).await;
    let _ = child.kill().await;
    result
}

async fn fetch_windows_inner(
    stdin: &mut tokio::process::ChildStdin,
    stdout: tokio::process::ChildStdout,
) -> Result<BTreeMap<String, u64>, String> {
    let mut reader = BufReader::new(stdout);
    let init = json!({
        "type": "control_request",
        "request_id": "init",
        "request": {
            "subtype": "daemon.initialize",
            "daemon_protocol_version": 2,
            "sdk_version": "1.0.0",
            "capabilities": ["multi_session_v2"],
            "sdk_language": "rust",
            "auth": {"type": "qodercli"},
            "business": {"product": "qoder-cn", "version": "1.2.6"},
        }
    });
    let res = daemon_request(stdin, &mut reader, &init, "init").await?;
    if res["subtype"] != "success" {
        return Err(format!("daemon.initialize 失败：{}", res["error"]));
    }
    let auth = json!({
        "type": "control_request",
        "request_id": "auth",
        "request": {
            "subtype": "daemon.authenticate",
            "auth": {"type": "qodercli"},
        }
    });
    let res = daemon_request(stdin, &mut reader, &auth, "auth").await?;
    if res["subtype"] != "success" || res["response"]["authenticated"] != true {
        return Err(format!("daemon.authenticate 失败：{res}"));
    }
    let list = json!({
        "type": "control_request",
        "request_id": "models",
        "request": {"subtype": "daemon.get_models"}
    });
    let res = daemon_request(stdin, &mut reader, &list, "models").await?;
    if res["subtype"] != "success" {
        return Err(format!("daemon.get_models 失败：{}", res["error"]));
    }
    let models = res["response"]["models"]
        .as_array()
        .ok_or("daemon.get_models 未返回 models")?;
    Ok(build_window_map(models))
}

async fn daemon_request(
    stdin: &mut tokio::process::ChildStdin,
    reader: &mut BufReader<tokio::process::ChildStdout>,
    frame: &Value,
    request_id: &str,
) -> Result<Value, String> {
    let mut line = frame.to_string();
    line.push('\n');
    stdin
        .write_all(line.as_bytes())
        .await
        .map_err(|e| format!("写入 --sdk 请求失败：{e}"))?;
    stdin.flush().await.map_err(|e| format!("刷新 --sdk 输入失败：{e}"))?;
    loop {
        let mut buf = String::new();
        let n = tokio::time::timeout(Duration::from_secs(15), reader.read_line(&mut buf))
            .await
            .map_err(|_| "等待 qoderclicn --sdk 响应超时".to_string())?
            .map_err(|e| format!("读取 --sdk 响应失败：{e}"))?;
        if n == 0 {
            return Err("qoderclicn --sdk 提前退出".into());
        }
        let Ok(ev) = serde_json::from_str::<Value>(buf.trim()) else {
            continue;
        };
        if ev["type"] == "control_response" && ev["response"]["request_id"].as_str() == Some(request_id) {
            return Ok(ev["response"].clone());
        }
    }
}

fn lookup_window(windows: &BTreeMap<String, u64>, model_id: &str) -> Option<u64> {
    let clean = model_id.trim();
    if clean.is_empty() {
        return None;
    }
    windows.get(clean).copied().or_else(|| {
        clean
            .rsplit_once('/')
            .and_then(|(_, short)| windows.get(short).copied())
    })
}

pub(crate) async fn enrich_catalog(agent: &str, argv: &[String], catalog: &mut Value) {
    let cli_hint = argv.first().map(String::as_str);
    if !is_qoder_agent(agent, cli_hint) {
        return;
    }
    let windows = model_windows(cli_hint).await;
    let Some(models) = catalog.get_mut("models").and_then(Value::as_array_mut) else {
        return;
    };
    for m in models {
        let id = m["id"].as_str().unwrap_or("").to_string();
        let label = m["label"].as_str().unwrap_or("").to_string();
        if let Some(w) = lookup_window(&windows, &id).or_else(|| lookup_window(&windows, &label)) {
            m["context_length"] = json!(w);
        }
    }
}

fn claude_slug(cwd: &str) -> String {
    cwd.trim()
        .chars()
        .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '-' })
        .collect()
}

fn find_session_file(cwd: &str, session_id: &str) -> Option<PathBuf> {
    if session_id.is_empty()
        || !session_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return None;
    }
    let root = home_dir()?.join(".qoder-cn").join("projects");
    let file_name = format!("{session_id}.jsonl");
    let primary = root.join(claude_slug(cwd)).join(&file_name);
    if primary.is_file() {
        return Some(primary);
    }
    for entry in std::fs::read_dir(&root).ok()?.flatten() {
        let candidate = entry.path().join(&file_name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn last_context_ratio(path: &Path) -> Option<(f64, Option<String>)> {
    let mut file = std::fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    let tail = 4 * 1024 * 1024u64;
    if len > tail {
        file.seek(SeekFrom::Start(len - tail)).ok()?;
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    for line in text.lines().rev() {
        if !line.contains("context_usage_ratio") {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(line.trim()) else {
            continue;
        };
        let ratio = v["message"]["usage"]["context_usage_ratio"]
            .as_f64()
            .or_else(|| v["usage"]["context_usage_ratio"].as_f64());
        if let Some(r) = ratio.filter(|r| r.is_finite() && (0.0..=1.0).contains(r)) {
            let model = v["message"]["model"].as_str().map(str::to_string);
            return Some((r, model));
        }
    }
    None
}

fn usage_from_ratio(ratio: f64, window: u64, model: Option<&Value>) -> Value {
    let input = (ratio * window as f64).round() as u64;
    let mut out = json!({"input": input, "window": window, "source": "window"});
    if let Some(m) = model.filter(|m| m.as_str().is_some_and(|s| !s.trim().is_empty())) {
        out["model"] = m.clone();
    }
    out
}

pub(crate) async fn session_context_usage(
    cwd: &str,
    session_id: &str,
    model: &Value,
    cli_hint: Option<&str>,
) -> Value {
    if session_id.trim().is_empty() {
        return Value::Null;
    }
    let cwd = cwd.to_string();
    let sid = session_id.to_string();
    let ratio_info = tokio::task::spawn_blocking(move || {
        let path = find_session_file(&cwd, &sid)?;
        last_context_ratio(&path)
    })
    .await
    .ok()
    .flatten();
    let Some((ratio, record_model)) = ratio_info else {
        return Value::Null;
    };
    let windows = model_windows(cli_hint).await;
    let selected = model.as_str().unwrap_or("");
    let window = lookup_window(&windows, selected)
        .or_else(|| record_model.as_deref().and_then(|m| lookup_window(&windows, m)));
    let Some(window) = window else {
        return Value::Null;
    };
    usage_from_ratio(ratio, window, Some(model))
}

pub(crate) async fn transcript_context_usage(path: &Path, detail_model: Option<&str>) -> Value {
    let path_buf = path.to_path_buf();
    let ratio_info = tokio::task::spawn_blocking(move || last_context_ratio(&path_buf))
        .await
        .ok()
        .flatten();
    let Some((ratio, record_model)) = ratio_info else {
        return Value::Null;
    };
    let windows = model_windows(None).await;
    let window = detail_model
        .and_then(|m| lookup_window(&windows, m))
        .or_else(|| record_model.as_deref().and_then(|m| lookup_window(&windows, m)));
    let Some(window) = window else {
        return Value::Null;
    };
    // Leave `model` unset so the ring never rejects a transcript recorded under a
    // routed model name (e.g. `kmodel`) while the picker shows `auto`/`qmodel_latest`.
    usage_from_ratio(ratio, window, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn effective_window_matches_qoder_rules() {
        let entry = json!({
            "maxInputTokens": 180000,
            "defaultContextWindow": 200000,
            "availableContextWindows": [200000, 400000, 1000000]
        });
        assert_eq!(window_for_entry(&entry, None), 200000);
        assert_eq!(window_for_entry(&entry, Some(400000)), 400000);
        assert_eq!(window_for_entry(&entry, Some(90000)), 200000);
        assert_eq!(claude_slug("C:\\Users\\ASUS"), "C--Users-ASUS");
    }
}
