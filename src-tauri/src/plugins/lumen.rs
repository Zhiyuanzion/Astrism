//! Lumen: per-project living workspace state plugin (project status, user
//! requirements, work trail, and optional architecture cache).
//!
//! Storage is isolated under `<config_dir>/lumen/<sha256_16(canonical_cwd)>.json`
//! so Lumen never writes files into user repositories.

use crate::commands::write_atomic;
use crate::models::{now_ms, AppState};
use crate::plugins::{decode, Plugin, PluginConfig};
use futures_util::future::BoxFuture;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

pub const PLUGIN_ID: &str = "lumen";
pub const EVENT_UPDATED: &str = "lumen-updated";

const DEFAULT_MAX_TRAIL_ITEMS: usize = 120;
const DEFAULT_MAX_PROMPT_CHARS: usize = 2000;
const MAX_DIRTY_FILES: usize = 60;
const MAX_RECENT_COMMITS: usize = 5;
const MAX_TRAIL_FILES: usize = 24;
const MAX_REQUIREMENT_TOMBSTONES: usize = 200;
const MAX_GIT_OUTPUT_BYTES: usize = 256 * 1024;
const GIT_TIMEOUT_MS: u64 = 4_000;
const BACKGROUND_POLL_SECS: u64 = 30;

static NEXT_SEQ: AtomicU64 = AtomicU64::new(0);
static IO_LOCK: LazyLock<Mutex<()>> = LazyLock::new(Mutex::default);

fn next_id(prefix: &str) -> String {
    let seq = NEXT_SEQ.fetch_add(1, Ordering::Relaxed);
    format!("{prefix}-{}-{seq}", now_ms())
}

fn default_true() -> bool {
    true
}

fn default_max_trail_items() -> usize {
    DEFAULT_MAX_TRAIL_ITEMS
}

fn default_max_prompt_chars() -> usize {
    DEFAULT_MAX_PROMPT_CHARS
}

fn default_requirement_status() -> String {
    "active".to_string()
}

fn default_trail_kind() -> String {
    "manual".to_string()
}

fn default_fill_mode() -> String {
    "agent".to_string()
}

pub fn normalize_fill_mode(raw: &str) -> Result<String, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "agent" => Ok("agent".to_string()),
        "model" => Ok("model".to_string()),
        "both" => Ok("both".to_string()),
        _ => Err("填充模式应为 agent、model 或 both".to_string()),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Config {
    #[serde(default = "default_true")]
    pub auto_track_git: bool,
    #[serde(default = "default_true")]
    pub auto_extract_requirements: bool,
    #[serde(default = "default_max_trail_items")]
    pub max_trail_items: usize,
    #[serde(default = "default_max_prompt_chars")]
    pub max_prompt_chars: usize,
    #[serde(default = "default_fill_mode")]
    pub fill_mode: String,
    #[serde(default)]
    pub synthesis_model: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            auto_track_git: true,
            auto_extract_requirements: true,
            max_trail_items: DEFAULT_MAX_TRAIL_ITEMS,
            max_prompt_chars: DEFAULT_MAX_PROMPT_CHARS,
            fill_mode: default_fill_mode(),
            synthesis_model: String::new(),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct ProjectStatus {
    pub branch: String,
    pub dirty_files: Vec<String>,
    pub recent_commits: Vec<String>,
    pub summary: String,
    pub manual_summary: bool,
    pub updated_at_ms: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct UserRequirement {
    pub id: String,
    pub title: String,
    pub detail: String,
    #[serde(default = "default_requirement_status")]
    pub status: String,
    pub updated_at_ms: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct WorkTrailEvent {
    pub id: String,
    #[serde(default = "default_trail_kind")]
    pub kind: String,
    pub actor: String,
    pub title: String,
    pub detail: String,
    pub files: Vec<String>,
    pub at_ms: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct RequirementTombstone {
    pub id: String,
    pub title_key: String,
    pub deleted_at_ms: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct LumenState {
    pub cwd: String,
    pub project_status: ProjectStatus,
    pub user_requirements: Vec<UserRequirement>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub requirement_tombstones: Vec<RequirementTombstone>,
    pub work_trail: Vec<WorkTrailEvent>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arch_cache: Option<Value>,
    pub updated_at_ms: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct SessionLumenState {
    pub session_id: String,
    pub cwd: String,
    pub goal: String,
    pub summary: String,
    pub requirements: Vec<UserRequirement>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub requirement_tombstones: Vec<RequirementTombstone>,
    pub trail: Vec<WorkTrailEvent>,
    pub files: Vec<String>,
    pub updated_at_ms: u64,
}

pub(super) const PLUGIN: Plugin = Plugin {
    id: PLUGIN_ID,
    commands: &[
        "getState",
        "refreshProject",
        "upsertRequirement",
        "deleteRequirement",
        "setSummary",
        "recordTrail",
        "clearTrail",
        "listProjects",
        "previewPrompt",
        "synthesizeProject",
        "getSessionState",
        "setSessionGoal",
        "upsertSessionRequirement",
        "deleteSessionRequirement",
        "recordSessionTrail",
        "clearSessionTrail",
        "synthesizeSession",
    ],
    menu: &[],
    settings,
    configure,
    invoke,
    background,
};

fn bool_str(v: bool) -> &'static str {
    if v {
        "true"
    } else {
        "false"
    }
}

fn parse_bool_value(val: &Value, field: &str) -> Result<bool, String> {
    if let Some(b) = val.as_bool() {
        return Ok(b);
    }
    if let Some(s) = val.as_str() {
        match s.trim().to_ascii_lowercase().as_str() {
            "true" | "1" | "yes" | "on" => return Ok(true),
            "false" | "0" | "no" | "off" => return Ok(false),
            _ => {}
        }
    }
    Err(format!("设置项 {field} 应为 true 或 false"))
}

fn settings(cfg: &PluginConfig) -> Value {
    let c = &cfg.lumen;
    json!({
        "auto_track_git": bool_str(c.auto_track_git),
        "auto_extract_requirements": bool_str(c.auto_extract_requirements),
        "max_trail_items": c.max_trail_items,
        "max_prompt_chars": c.max_prompt_chars,
        "fill_mode": normalize_fill_mode(&c.fill_mode).unwrap_or_else(|_| default_fill_mode()),
        "synthesis_model": c.synthesis_model,
    })
}

fn configure(cfg: &mut PluginConfig, patch: Value) -> Result<(), String> {
    let obj = patch
        .as_object()
        .ok_or_else(|| "Lumen 设置格式不正确".to_string())?;
    let mut next = cfg.lumen.clone();
    for (key, value) in obj {
        match key.as_str() {
            "auto_track_git" => next.auto_track_git = parse_bool_value(value, key)?,
            "auto_extract_requirements" => {
                next.auto_extract_requirements = parse_bool_value(value, key)?;
            }
            "max_trail_items" => {
                let n = value
                    .as_u64()
                    .ok_or_else(|| "工作轨迹上限应为 10 至 500 的整数".to_string())?
                    as usize;
                if !(10..=500).contains(&n) {
                    return Err("工作轨迹上限应在 10 至 500 之间".to_string());
                }
                next.max_trail_items = n;
            }
            "max_prompt_chars" => {
                let n = value
                    .as_u64()
                    .ok_or_else(|| "上下文字符预算应为 200 至 12000 的整数".to_string())?
                    as usize;
                if !(200..=12000).contains(&n) {
                    return Err("上下文字符预算应在 200 至 12000 之间".to_string());
                }
                next.max_prompt_chars = n;
            }
            "fill_mode" => {
                let raw = value
                    .as_str()
                    .ok_or_else(|| "填充模式应为 agent、model 或 both".to_string())?;
                next.fill_mode = normalize_fill_mode(raw)?;
            }
            "synthesis_model" => {
                let raw = value
                    .as_str()
                    .ok_or_else(|| "自动填充模型名称应为字符串".to_string())?;
                next.synthesis_model = raw.trim().to_string();
            }
            _ => return Err(format!("Lumen 不支持设置项 {key}")),
        }
    }
    cfg.lumen = next;
    Ok(())
}

/// Normalize a project path consistently before hashing so equivalent paths
/// map to the same Lumen storage file.
pub fn normalize_cwd(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let resolved = fs::canonicalize(trimmed)
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| trimmed.to_string());
    let without_verbatim = if let Some(rest) = resolved.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = resolved.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        resolved
    };
    let mut slashed = without_verbatim.replace('\\', "/");
    while slashed.len() > 1 && slashed.ends_with('/') {
        let bytes = slashed.as_bytes();
        if bytes.len() == 3 && bytes[1] == b':' && bytes[2] == b'/' {
            break;
        }
        slashed.pop();
    }
    #[cfg(windows)]
    {
        slashed = slashed.to_lowercase();
    }
    slashed
}

/// Compute a deterministic 16-hex-character SHA-256 prefix for a project cwd.
pub fn project_hash(cwd: &str) -> String {
    let normalized = normalize_cwd(cwd);
    let digest = Sha256::digest(normalized.as_bytes());
    let mut hex = String::with_capacity(16);
    for byte in &digest[..8] {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{byte:02x}");
    }
    hex
}

fn lumen_dir(config_path: &Path) -> Option<PathBuf> {
    if config_path.as_os_str().is_empty() {
        return None;
    }
    if config_path.is_dir() {
        return Some(config_path.join("lumen"));
    }
    config_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(|p| p.join("lumen"))
}

fn project_file_path(config_path: &Path, cwd: &str) -> Option<PathBuf> {
    let trimmed = cwd.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(lumen_dir(config_path)?.join(format!("{}.json", project_hash(trimmed))))
}

/// Convert an arbitrary session id into a safe, collision-resistant filename stem
/// for `<config_dir>/lumen/sessions/<safe_session_id>.json`.
pub fn safe_session_id(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let all_simple = trimmed
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_');
    let is_reserved = matches!(
        trimmed.to_ascii_uppercase().as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    );
    if all_simple && !is_reserved && trimmed.len() <= 96 {
        return trimmed.to_string();
    }

    let mut sanitized = String::with_capacity(trimmed.len().min(64));
    for ch in trimmed.chars() {
        if sanitized.len() >= 64 {
            break;
        }
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
            sanitized.push(ch);
        } else {
            sanitized.push('_');
        }
    }
    let stem = sanitized.trim_matches('_');
    let digest = Sha256::digest(trimmed.as_bytes());
    let mut hex = String::with_capacity(12);
    for byte in &digest[..6] {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{byte:02x}");
    }
    if stem.is_empty() {
        format!("s-{hex}")
    } else {
        format!("{stem}-{hex}")
    }
}

fn sessions_dir(config_path: &Path) -> Option<PathBuf> {
    Some(lumen_dir(config_path)?.join("sessions"))
}

fn session_file_path(config_path: &Path, session_id: &str) -> Option<PathBuf> {
    let safe = safe_session_id(session_id);
    if safe.is_empty() {
        return None;
    }
    Some(sessions_dir(config_path)?.join(format!("{safe}.json")))
}

fn normalize_requirement_status(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "done" | "completed" | "finished" | "已完成" | "完成" => "done",
        "paused" | "hold" | "blocked" | "已暂停" | "暂停" => "paused",
        _ => "active",
    }
    .to_string()
}

fn normalize_trail_kind(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "git" => "git",
        "edit" | "file" => "edit",
        "chat" | "conversation" => "chat",
        "galaxia" | "swarm" | "hive" | "dispersion" => "galaxia",
        _ => "manual",
    }
    .to_string()
}

fn sanitize_files(files: Vec<String>) -> Vec<String> {
    let mut out = Vec::new();
    for raw in files {
        let cleaned = raw.trim().replace('\\', "/");
        if cleaned.is_empty() || out.contains(&cleaned) {
            continue;
        }
        out.push(cleaned);
        if out.len() >= MAX_TRAIL_FILES {
            break;
        }
    }
    out
}

fn build_auto_summary(status: &ProjectStatus, requirements: &[UserRequirement]) -> String {
    let mut parts = Vec::new();
    if !status.branch.trim().is_empty() {
        parts.push(format!("分支 {}", status.branch.trim()));
    }
    if !status.dirty_files.is_empty() {
        parts.push(format!("{} 个未提交改动", status.dirty_files.len()));
    } else if !status.branch.trim().is_empty() {
        parts.push("工作区干净".to_string());
    }
    let active_count = requirements.iter().filter(|r| r.status == "active").count();
    let paused_count = requirements.iter().filter(|r| r.status == "paused").count();
    if active_count > 0 {
        parts.push(format!("{active_count} 项进行中需求"));
    }
    if paused_count > 0 {
        parts.push(format!("{paused_count} 项暂停"));
    }
    parts.join(" · ")
}

fn refresh_auto_summary(state: &mut LumenState) {
    if !state.project_status.manual_summary {
        state.project_status.summary =
            build_auto_summary(&state.project_status, &state.user_requirements);
    }
}

fn load_project_state_unlocked(config_path: &Path, cwd: &str) -> LumenState {
    let trimmed = cwd.trim();
    if let Some(path) = project_file_path(config_path, trimmed) {
        if let Ok(bytes) = fs::read(&path) {
            if let Ok(mut state) = serde_json::from_slice::<LumenState>(&bytes) {
                if state.cwd.trim().is_empty() {
                    state.cwd = trimmed.to_string();
                }
                return state;
            }
        }
    }
    LumenState {
        cwd: trimmed.to_string(),
        ..Default::default()
    }
}

fn save_project_state_unlocked(config_path: &Path, state: &LumenState) -> Result<(), String> {
    if state.cwd.trim().is_empty() {
        return Err("项目路径不能为空".to_string());
    }
    let Some(path) = project_file_path(config_path, &state.cwd) else {
        return Ok(());
    };
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建 Lumen 目录失败: {e}"))?;
    }
    let bytes = serde_json::to_vec_pretty(state).map_err(|e| format!("序列化 Lumen 状态失败: {e}"))?;
    write_atomic(&path, &bytes).map_err(|e| format!("写入 Lumen 状态失败: {e}"))
}

/// Load persisted Lumen state for the given project cwd. Returns an empty
/// initialized state when no snapshot exists yet.
pub fn load_project_state(config_path: &Path, cwd: &str) -> LumenState {
    let _guard = IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    load_project_state_unlocked(config_path, cwd)
}

/// Persist Lumen state into `<config_dir>/lumen/<hash16>.json`.
pub fn save_project_state(config_path: &Path, state: &LumenState) -> Result<(), String> {
    let _guard = IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    save_project_state_unlocked(config_path, state)
}

fn load_session_state_unlocked(config_path: &Path, session_id: &str, cwd: &str) -> SessionLumenState {
    let trimmed_id = session_id.trim();
    let trimmed_cwd = cwd.trim();
    if let Some(path) = session_file_path(config_path, trimmed_id) {
        if let Ok(bytes) = fs::read(&path) {
            if let Ok(mut state) = serde_json::from_slice::<SessionLumenState>(&bytes) {
                if state.session_id.trim().is_empty() {
                    state.session_id = trimmed_id.to_string();
                }
                if state.cwd.trim().is_empty() && !trimmed_cwd.is_empty() {
                    state.cwd = trimmed_cwd.to_string();
                }
                return state;
            }
        }
    }
    SessionLumenState {
        session_id: trimmed_id.to_string(),
        cwd: trimmed_cwd.to_string(),
        ..Default::default()
    }
}

fn save_session_state_unlocked(
    config_path: &Path,
    state: &SessionLumenState,
) -> Result<(), String> {
    if state.session_id.trim().is_empty() {
        return Err("会话 ID 不能为空".to_string());
    }
    let Some(path) = session_file_path(config_path, &state.session_id) else {
        return Err("无效的会话 ID".to_string());
    };
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建会话 Lumen 目录失败: {e}"))?;
    }
    let bytes =
        serde_json::to_vec_pretty(state).map_err(|e| format!("序列化会话 Lumen 状态失败: {e}"))?;
    write_atomic(&path, &bytes).map_err(|e| format!("写入会话 Lumen 状态失败: {e}"))
}

/// Load persisted session-level Lumen state for the given session id.
pub fn load_session_state(config_path: &Path, session_id: &str, cwd: &str) -> SessionLumenState {
    let _guard = IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    load_session_state_unlocked(config_path, session_id, cwd)
}

/// Persist session-level Lumen state into `<config_dir>/lumen/sessions/<safe_session_id>.json`.
pub fn save_session_state(
    config_path: &Path,
    state: &SessionLumenState,
) -> Result<(), String> {
    let _guard = IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    save_session_state_unlocked(config_path, state)
}

fn run_git_with_timeout(cwd: &str, args: &[&str], timeout: Duration) -> Option<String> {
    if !Path::new(cwd).is_dir() {
        return None;
    }
    let mut cmd = Command::new("git");
    cmd.arg("-C")
        .arg(cwd)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }

    let mut child = cmd.spawn().ok()?;
    let stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let mut limited = stdout.take(MAX_GIT_OUTPUT_BYTES as u64);
        let _ = limited.read_to_end(&mut buf);
        buf
    });

    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };

    let bytes = reader.join().unwrap_or_default();
    let status = status?;
    if !status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

struct GitSnapshot {
    branch: String,
    dirty_files: Vec<String>,
    recent_commits: Vec<String>,
}

fn collect_git_snapshot(cwd: &str) -> GitSnapshot {
    let timeout = Duration::from_millis(GIT_TIMEOUT_MS);
    let branch = run_git_with_timeout(cwd, &["rev-parse", "--abbrev-ref", "HEAD"], timeout)
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    if branch.is_empty() {
        return GitSnapshot {
            branch: String::new(),
            dirty_files: Vec::new(),
            recent_commits: Vec::new(),
        };
    }
    let dirty_files = run_git_with_timeout(cwd, &["status", "--short"], timeout)
        .map(|s| {
            s.lines()
                .map(str::trim_end)
                .filter(|line| !line.trim().is_empty())
                .take(MAX_DIRTY_FILES)
                .map(|line| line.trim_start().to_string())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let recent_commits = run_git_with_timeout(cwd, &["log", "-n", "5", "--oneline"], timeout)
        .map(|s| {
            s.lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .take(MAX_RECENT_COMMITS)
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    GitSnapshot {
        branch,
        dirty_files,
        recent_commits,
    }
}

/// Refresh git branch, dirty files, and recent commits for a project.
/// Gracefully records empty git fields when the path is not a git repository.
pub fn refresh_git_status(config_path: &Path, cwd: &str) -> Result<LumenState, String> {
    let trimmed = cwd.trim();
    if trimmed.is_empty() {
        return Err("项目路径不能为空".to_string());
    }
    let snapshot = collect_git_snapshot(trimmed);
    let now = now_ms();

    let _guard = IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut state = load_project_state_unlocked(config_path, trimmed);
    state.cwd = trimmed.to_string();
    state.project_status.branch = snapshot.branch;
    state.project_status.dirty_files = snapshot.dirty_files;
    state.project_status.recent_commits = snapshot.recent_commits;
    state.project_status.updated_at_ms = now;
    state.updated_at_ms = now;
    refresh_auto_summary(&mut state);
    save_project_state_unlocked(config_path, &state)?;
    Ok(state)
}

fn record_trail_event_capped(
    config_path: &Path,
    cwd: &str,
    kind: &str,
    actor: &str,
    title: &str,
    detail: &str,
    files: Vec<String>,
    max_items: usize,
) -> Result<LumenState, String> {
    let trimmed_cwd = cwd.trim();
    if trimmed_cwd.is_empty() {
        return Err("项目路径不能为空".to_string());
    }
    let trimmed_title = title.trim();
    if trimmed_title.is_empty() {
        return Err("工作轨迹标题不能为空".to_string());
    }
    let cap = max_items.clamp(10, 500);
    let now = now_ms();
    let event = WorkTrailEvent {
        id: next_id("trail"),
        kind: normalize_trail_kind(kind),
        actor: {
            let a = actor.trim();
            if a.is_empty() {
                "system".to_string()
            } else {
                a.to_string()
            }
        },
        title: trimmed_title.to_string(),
        detail: detail.trim().to_string(),
        files: sanitize_files(files),
        at_ms: now,
    };

    let _guard = IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut state = load_project_state_unlocked(config_path, trimmed_cwd);
    state.cwd = trimmed_cwd.to_string();
    state.work_trail.insert(0, event);
    state.work_trail.truncate(cap);
    state.updated_at_ms = now;
    save_project_state_unlocked(config_path, &state)?;
    Ok(state)
}

/// Append a work trail event for a project (newest first, capped at 120 items).
pub fn record_trail_event(
    config_path: &Path,
    cwd: &str,
    kind: &str,
    actor: &str,
    title: &str,
    detail: &str,
    files: Vec<String>,
) -> Result<LumenState, String> {
    record_trail_event_capped(
        config_path,
        cwd,
        kind,
        actor,
        title,
        detail,
        files,
        DEFAULT_MAX_TRAIL_ITEMS,
    )
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let mut chars = text.chars();
    let collected: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        let mut out = collected;
        out.pop();
        out.push('…');
        out
    } else {
        collected
    }
}

fn format_state_prompt(state: &LumenState, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let ps = &state.project_status;
    let has_status = !ps.branch.trim().is_empty()
        || !ps.dirty_files.is_empty()
        || !ps.recent_commits.is_empty()
        || !ps.summary.trim().is_empty();
    let has_reqs = !state.user_requirements.is_empty();
    let has_trail = !state.work_trail.is_empty();
    if !has_status && !has_reqs && !has_trail {
        return String::new();
    }

    let open = format!("<lumen_state cwd=\"{}\">\n", state.cwd.trim());
    let close = "\n</lumen_state>";
    let overhead = open.chars().count() + close.chars().count();
    if max_chars <= overhead + 16 {
        return truncate_chars(&open, max_chars);
    }
    let mut remaining = max_chars.saturating_sub(overhead);
    let mut body = String::new();

    if has_status && remaining > 24 {
        let mut section = String::from("## 项目现状\n");
        if !ps.branch.trim().is_empty() {
            section.push_str(&format!("- 分支：{}\n", ps.branch.trim()));
        }
        if !ps.summary.trim().is_empty() {
            section.push_str(&format!(
                "- 摘要：{}\n",
                ps.summary.trim().replace('\n', " ")
            ));
        }
        if !ps.dirty_files.is_empty() {
            let preview = ps
                .dirty_files
                .iter()
                .take(8)
                .cloned()
                .collect::<Vec<_>>()
                .join(", ");
            let extra = ps.dirty_files.len().saturating_sub(8);
            if extra > 0 {
                section.push_str(&format!(
                    "- 未提交改动（{}）：{} 等\n",
                    ps.dirty_files.len(),
                    preview
                ));
            } else {
                section.push_str(&format!(
                    "- 未提交改动（{}）：{}\n",
                    ps.dirty_files.len(),
                    preview
                ));
            }
        }
        if !ps.recent_commits.is_empty() {
            section.push_str("- 最近提交：");
            let commits = ps
                .recent_commits
                .iter()
                .take(3)
                .cloned()
                .collect::<Vec<_>>()
                .join(" | ");
            section.push_str(&commits);
            section.push('\n');
        }
        let budget = if has_reqs || has_trail {
            remaining.min((max_chars * 45) / 100).max(remaining / 3)
        } else {
            remaining
        };
        let sliced = truncate_chars(section.trim_end(), budget);
        let len = sliced.chars().count();
        body.push_str(&sliced);
        remaining = remaining.saturating_sub(len);
    }

    if has_reqs && remaining > 24 {
        let mut active: Vec<&UserRequirement> = state
            .user_requirements
            .iter()
            .filter(|r| r.status != "done")
            .collect();
        active.sort_by_key(|r| match r.status.as_str() {
            "active" => 0,
            "paused" => 1,
            _ => 2,
        });
        let done_count = state
            .user_requirements
            .iter()
            .filter(|r| r.status == "done")
            .count();

        let header = if body.is_empty() {
            "## 用户需求\n"
        } else {
            "\n\n## 用户需求\n"
        };
        if remaining > header.chars().count() + 12 {
            let mut section = String::from(header);
            for req in active.iter().take(12) {
                let tag = if req.status == "paused" {
                    "暂停"
                } else {
                    "进行中"
                };
                let detail = req.detail.trim().replace('\n', " ");
                let line = if detail.is_empty() {
                    format!("- [{tag}] {}\n", req.title.trim())
                } else {
                    format!(
                        "- [{tag}] {}：{}\n",
                        req.title.trim(),
                        truncate_chars(&detail, 80)
                    )
                };
                if section.chars().count() + line.chars().count() > remaining {
                    break;
                }
                section.push_str(&line);
            }
            if done_count > 0 {
                let line = format!("- （已完成 {done_count} 项需求）\n");
                if section.chars().count() + line.chars().count() <= remaining {
                    section.push_str(&line);
                }
            }
            let trimmed_section = section.trim_end();
            if trimmed_section.chars().count() > header.trim().chars().count() {
                let len = trimmed_section.chars().count();
                body.push_str(trimmed_section);
                remaining = remaining.saturating_sub(len);
            }
        }
    }

    if has_trail && remaining > 24 {
        let header = if body.is_empty() {
            "## 近期工作轨迹\n"
        } else {
            "\n\n## 近期工作轨迹\n"
        };
        if remaining > header.chars().count() + 12 {
            let mut section = String::from(header);
            for ev in state.work_trail.iter().take(8) {
                let files = if ev.files.is_empty() {
                    String::new()
                } else {
                    format!(" [{}]", ev.files.iter().take(3).cloned().collect::<Vec<_>>().join(", "))
                };
                let line = format!(
                    "- [{}|{}] {}{}\n",
                    ev.kind,
                    ev.actor,
                    ev.title.trim().replace('\n', " "),
                    files
                );
                if section.chars().count() + line.chars().count() > remaining {
                    break;
                }
                section.push_str(&line);
            }
            let trimmed_section = section.trim_end();
            if trimmed_section.chars().count() > header.trim().chars().count() {
                body.push_str(trimmed_section);
            }
        }
    }

    if body.trim().is_empty() {
        return String::new();
    }
    format!("{open}{}{close}", body.trim_end())
}

/// Format a project's Lumen state into a compact prompt context block,
/// strictly bounded by `max_chars`.
pub fn format_prompt_context(config_path: &Path, cwd: &str, max_chars: usize) -> String {
    if cwd.trim().is_empty() || max_chars == 0 {
        return String::new();
    }
    let state = load_project_state(config_path, cwd);
    format_state_prompt(&state, max_chars)
}

/// Mark the cached project architecture map as dirty so Iris knows to rebuild.
pub fn mark_arch_dirty(config_path: &Path, cwd: &str) {
    let trimmed = cwd.trim();
    if trimmed.is_empty() {
        return;
    }
    let _guard = IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut state = load_project_state_unlocked(config_path, trimmed);
    state.cwd = trimmed.to_string();
    let now = now_ms();
    match &mut state.arch_cache {
        Some(Value::Object(map)) => {
            map.insert("dirty".to_string(), Value::Bool(true));
            map.insert("dirty_at_ms".to_string(), json!(now));
        }
        _ => {
            state.arch_cache = Some(json!({ "dirty": true, "dirty_at_ms": now }));
        }
    }
    state.updated_at_ms = now;
    let _ = save_project_state_unlocked(config_path, &state);
}

/// Save a freshly computed architecture graph into Lumen's project cache.
pub fn save_arch_cache(config_path: &Path, cwd: &str, mut arch: Value) -> Result<(), String> {
    let trimmed = cwd.trim();
    if trimmed.is_empty() {
        return Err("项目路径不能为空".to_string());
    }
    let now = now_ms();
    if let Some(map) = arch.as_object_mut() {
        map.entry("dirty".to_string())
            .or_insert_with(|| Value::Bool(false));
        map.entry("cached_at_ms".to_string())
            .or_insert_with(|| json!(now));
    }
    let _guard = IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut state = load_project_state_unlocked(config_path, trimmed);
    state.cwd = trimmed.to_string();
    state.arch_cache = Some(arch);
    state.updated_at_ms = now;
    save_project_state_unlocked(config_path, &state)
}

/// Emit the `"lumen-updated"` Tauri event with the updated state snapshot.
pub fn emit_updated(app: &AppHandle, state: &LumenState) {
    let _ = app.emit(EVENT_UPDATED, state);
}

struct NoopSink;

impl crate::plugins::DeltaSink for NoopSink {
    fn emit<'a>(&'a self, _delta: &'a str, _accumulated: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
struct SynthesizedRequirement {
    title: String,
    detail: String,
    status: String,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
struct ProjectSynthesisOutput {
    summary: String,
    requirements: Vec<SynthesizedRequirement>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
struct SessionSynthesisOutput {
    goal: String,
    summary: String,
    requirements: Vec<SynthesizedRequirement>,
}

fn extract_json_object(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.starts_with('{') && trimmed.ends_with('}') {
        return Some(trimmed.to_string());
    }
    if let Some(start) = trimmed.find("```") {
        let rest = &trimmed[start + 3..];
        let body = rest.split_once('\n').map(|(_, b)| b).unwrap_or(rest);
        if let Some(end) = body.find("```") {
            let candidate = body[..end].trim();
            if candidate.starts_with('{') && candidate.ends_with('}') {
                return Some(candidate.to_string());
            }
        }
    }
    let first = trimmed.find('{')?;
    let last = trimmed.rfind('}')?;
    if last > first {
        Some(trimmed[first..=last].to_string())
    } else {
        None
    }
}

fn parse_project_synthesis(raw: &str) -> Result<ProjectSynthesisOutput, String> {
    let json_str = extract_json_object(raw)
        .ok_or_else(|| "模型未返回有效的 JSON 对象".to_string())?;
    let mut parsed: ProjectSynthesisOutput = serde_json::from_str(&json_str)
        .map_err(|e| format!("解析项目 Lumen 合成 JSON 失败: {e}"))?;
    parsed.summary = parsed.summary.trim().to_string();
    parsed.requirements = parsed
        .requirements
        .into_iter()
        .filter_map(|mut r| {
            r.title = r.title.trim().to_string();
            if r.title.is_empty() {
                return None;
            }
            r.detail = r.detail.trim().to_string();
            r.status = normalize_requirement_status(&r.status);
            Some(r)
        })
        .take(20)
        .collect();
    Ok(parsed)
}

fn parse_session_synthesis(raw: &str) -> Result<SessionSynthesisOutput, String> {
    let json_str = extract_json_object(raw)
        .ok_or_else(|| "模型未返回有效的 JSON 对象".to_string())?;
    let mut parsed: SessionSynthesisOutput = serde_json::from_str(&json_str)
        .map_err(|e| format!("解析会话 Lumen 合成 JSON 失败: {e}"))?;
    parsed.goal = parsed.goal.trim().to_string();
    parsed.summary = parsed.summary.trim().to_string();
    parsed.requirements = parsed
        .requirements
        .into_iter()
        .filter_map(|mut r| {
            r.title = r.title.trim().to_string();
            if r.title.is_empty() {
                return None;
            }
            r.detail = r.detail.trim().to_string();
            r.status = normalize_requirement_status(&r.status);
            Some(r)
        })
        .take(20)
        .collect();
    Ok(parsed)
}

fn normalize_title_key(title: &str) -> String {
    title.trim().to_ascii_lowercase()
}

fn tombstone_matches(t: &RequirementTombstone, id: &str, title_key: &str) -> bool {
    (!id.is_empty() && !t.id.is_empty() && t.id == id)
        || (!title_key.is_empty() && !t.title_key.is_empty() && t.title_key == title_key)
}

fn is_requirement_tombstoned(
    tombstones: &[RequirementTombstone],
    id: &str,
    title: &str,
    existing_updated_at_ms: Option<u64>,
) -> bool {
    let id = id.trim();
    let title_key = normalize_title_key(title);
    tombstones.iter().any(|t| {
        if !tombstone_matches(t, id, &title_key) {
            return false;
        }
        // A strictly newer live write supersedes an older tombstone.
        !matches!(existing_updated_at_ms, Some(ts) if ts > t.deleted_at_ms)
    })
}

fn record_requirement_tombstone(
    tombstones: &mut Vec<RequirementTombstone>,
    id: &str,
    title: &str,
    deleted_at_ms: u64,
) {
    let id = id.trim();
    let title_key = normalize_title_key(title);
    if id.is_empty() && title_key.is_empty() {
        return;
    }
    tombstones.retain(|t| !tombstone_matches(t, id, &title_key));
    tombstones.push(RequirementTombstone {
        id: id.to_string(),
        title_key,
        deleted_at_ms,
    });
    tombstones.sort_by(|a, b| b.deleted_at_ms.cmp(&a.deleted_at_ms));
    tombstones.truncate(MAX_REQUIREMENT_TOMBSTONES);
}

fn next_live_write_ms(
    tombstones: &[RequirementTombstone],
    id: &str,
    title: &str,
    now: u64,
) -> u64 {
    let id = id.trim();
    let title_key = normalize_title_key(title);
    let max_matching_deleted = tombstones
        .iter()
        .filter(|t| tombstone_matches(t, id, &title_key))
        .map(|t| t.deleted_at_ms)
        .max();
    match max_matching_deleted {
        Some(deleted_at) if deleted_at == now => deleted_at.saturating_add(1),
        _ => now,
    }
}

fn clear_superseded_tombstones(
    tombstones: &mut Vec<RequirementTombstone>,
    id: &str,
    title: &str,
    updated_at_ms: u64,
) {
    let id = id.trim();
    let title_key = normalize_title_key(title);
    tombstones.retain(|t| !(tombstone_matches(t, id, &title_key) && updated_at_ms > t.deleted_at_ms));
}

fn merge_requirements(
    existing: &mut Vec<UserRequirement>,
    tombstones: &[RequirementTombstone],
    incoming: Vec<SynthesizedRequirement>,
    id_prefix: &str,
    force: bool,
    snapshot_started_at_ms: u64,
    now: u64,
) {
    if force {
        let old = std::mem::take(existing);
        let mut seen_keys = std::collections::HashSet::new();
        let mut matched_indices = std::collections::HashSet::new();
        let mut next = Vec::with_capacity(incoming.len());

        for item in incoming {
            let trimmed_title = item.title.trim();
            if trimmed_title.is_empty() {
                continue;
            }
            let key = normalize_title_key(trimmed_title);
            if !seen_keys.insert(key.clone()) {
                continue;
            }
            let matched = old
                .iter()
                .enumerate()
                .find(|(_, r)| normalize_title_key(&r.title) == key);

            if let Some((idx, existing_req)) = matched {
                matched_indices.insert(idx);
                if is_requirement_tombstoned(
                    tombstones,
                    &existing_req.id,
                    &existing_req.title,
                    Some(existing_req.updated_at_ms),
                ) {
                    continue;
                }
                if existing_req.updated_at_ms > snapshot_started_at_ms {
                    next.push(existing_req.clone());
                } else {
                    next.push(UserRequirement {
                        id: existing_req.id.clone(),
                        title: trimmed_title.to_string(),
                        detail: item.detail.trim().to_string(),
                        status: normalize_requirement_status(&item.status),
                        updated_at_ms: now,
                    });
                }
            } else {
                if is_requirement_tombstoned(tombstones, "", trimmed_title, None) {
                    continue;
                }
                next.push(UserRequirement {
                    id: next_id(id_prefix),
                    title: trimmed_title.to_string(),
                    detail: item.detail.trim().to_string(),
                    status: normalize_requirement_status(&item.status),
                    updated_at_ms: now,
                });
            }
        }

        // Preserve any concurrent live writes added after snapshot_started_at_ms
        // that were omitted from the stale synthesis snapshot.
        let mut preserved_live = Vec::new();
        for (idx, existing_req) in old.into_iter().enumerate() {
            if matched_indices.contains(&idx) {
                continue;
            }
            if is_requirement_tombstoned(
                tombstones,
                &existing_req.id,
                &existing_req.title,
                Some(existing_req.updated_at_ms),
            ) {
                continue;
            }
            if existing_req.updated_at_ms > snapshot_started_at_ms {
                preserved_live.push(existing_req);
            }
        }
        preserved_live.append(&mut next);
        *existing = preserved_live;
        return;
    }

    existing.retain(|r| {
        !is_requirement_tombstoned(tombstones, &r.id, &r.title, Some(r.updated_at_ms))
    });

    let mut to_prepend = Vec::new();
    let mut queued_keys = std::collections::HashSet::new();
    for item in incoming {
        let trimmed_title = item.title.trim();
        if trimmed_title.is_empty() {
            continue;
        }
        let key = normalize_title_key(trimmed_title);
        if let Some(found) = existing
            .iter_mut()
            .find(|r| normalize_title_key(&r.title) == key)
        {
            if found.updated_at_ms > snapshot_started_at_ms {
                continue;
            }
            if found.detail.trim().is_empty() && !item.detail.trim().is_empty() {
                found.detail = item.detail.trim().to_string();
                found.updated_at_ms = now;
            }
        } else {
            if is_requirement_tombstoned(tombstones, "", trimmed_title, None)
                || !queued_keys.insert(key)
            {
                continue;
            }
            to_prepend.push(UserRequirement {
                id: next_id(id_prefix),
                title: trimmed_title.to_string(),
                detail: item.detail.trim().to_string(),
                status: normalize_requirement_status(&item.status),
                updated_at_ms: now,
            });
        }
    }
    if !to_prepend.is_empty() {
        to_prepend.append(existing);
        *existing = to_prepend;
    }
}

fn upsert_agent_requirement(
    list: &mut Vec<UserRequirement>,
    tombstones: &mut Vec<RequirementTombstone>,
    item: &Value,
    id_prefix: &str,
    now: u64,
) -> Option<u64> {
    let title = item
        .get("title")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    let id = item
        .get("id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if title.is_empty() && id.is_none() {
        return None;
    }
    let detail_opt = item
        .get("detail")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_string());
    let status_opt = item
        .get("status")
        .and_then(Value::as_str)
        .map(normalize_requirement_status);

    let title_key = normalize_title_key(title);
    let matched_idx = id
        .and_then(|target_id| list.iter().position(|r| r.id == target_id))
        .or_else(|| {
            if title_key.is_empty() {
                None
            } else {
                list.iter()
                    .position(|r| normalize_title_key(&r.title) == title_key)
            }
        });

    if let Some(idx) = matched_idx {
        let existing = &mut list[idx];
        if !title.is_empty() {
            existing.title = title.to_string();
        }
        if let Some(detail) = detail_opt {
            existing.detail = detail;
        }
        if let Some(status) = status_opt {
            existing.status = status;
        }
        let write_ts = next_live_write_ms(tombstones, &existing.id, &existing.title, now);
        existing.updated_at_ms = write_ts;
        clear_superseded_tombstones(tombstones, &existing.id, &existing.title, write_ts);
        Some(write_ts)
    } else if !title.is_empty() {
        let new_id = id.map(str::to_string).unwrap_or_else(|| next_id(id_prefix));
        let write_ts = next_live_write_ms(tombstones, &new_id, title, now);
        clear_superseded_tombstones(tombstones, &new_id, title, write_ts);
        list.insert(
            0,
            UserRequirement {
                id: new_id,
                title: title.to_string(),
                detail: detail_opt.unwrap_or_default(),
                status: status_opt.unwrap_or_else(default_requirement_status),
                updated_at_ms: write_ts,
            },
        );
        Some(write_ts)
    } else {
        None
    }
}

fn parse_trail_entry(val: &Value, id_prefix: &str, now: u64) -> Option<WorkTrailEvent> {
    let title = val
        .get("title")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    let detail = val
        .get("detail")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    let kind = val
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or("manual");
    let actor = val
        .get("actor")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("agent");
    let files = val
        .get("files")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    Some(WorkTrailEvent {
        id: next_id(id_prefix),
        kind: normalize_trail_kind(kind),
        actor: actor.to_string(),
        title: title.to_string(),
        detail: detail.to_string(),
        files: sanitize_files(files),
        at_ms: now,
    })
}

/// Apply an agent-originated MCP update to either project-level or session-level Lumen state.
pub fn apply_agent_update(config_path: &Path, args: &Value) -> Result<Value, String> {
    let scope = args
        .get("scope")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "project".to_string());
    let now = now_ms();

    match scope.as_str() {
        "project" => {
            let cwd = args
                .get("cwd")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            if cwd.is_empty() {
                return Err("更新项目级 Lumen 缺少 cwd 参数".to_string());
            }
            let _guard = IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            let mut state = load_project_state_unlocked(config_path, cwd);
            state.cwd = cwd.to_string();
            let mut changed = false;

            if let Some(summary) = args.get("summary").and_then(Value::as_str) {
                let trimmed = summary.trim();
                if trimmed.is_empty() {
                    state.project_status.manual_summary = false;
                    state.project_status.summary =
                        build_auto_summary(&state.project_status, &state.user_requirements);
                } else {
                    state.project_status.manual_summary = true;
                    state.project_status.summary = trimmed.to_string();
                }
                state.project_status.updated_at_ms = now;
                changed = true;
            }
            if let Some(reqs) = args.get("requirements").and_then(Value::as_array) {
                for item in reqs {
                    if let Some(write_ts) = upsert_agent_requirement(
                        &mut state.user_requirements,
                        &mut state.requirement_tombstones,
                        item,
                        "req",
                        now,
                    ) {
                        state.updated_at_ms = state.updated_at_ms.max(write_ts);
                        changed = true;
                    }
                }
                refresh_auto_summary(&mut state);
            }
            if let Some(entry_val) = args.get("trail_entry").filter(|v| v.is_object()) {
                if let Some(ev) = parse_trail_entry(entry_val, "trail", now) {
                    state.work_trail.insert(0, ev);
                    state.work_trail.truncate(DEFAULT_MAX_TRAIL_ITEMS);
                    changed = true;
                }
            }
            if changed {
                state.updated_at_ms = state.updated_at_ms.max(now);
                save_project_state_unlocked(config_path, &state)?;
            }
            Ok(json!({
                "ok": true,
                "scope": "project",
                "cwd": state.cwd,
                "state": state,
            }))
        }
        "session" => {
            let session_id = args
                .get("session_id")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            if session_id.is_empty() {
                return Err("更新会话级 Lumen 缺少 session_id 参数".to_string());
            }
            let cwd = args
                .get("cwd")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            let _guard = IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            let mut data = load_session_state_unlocked(config_path, session_id, cwd);
            data.session_id = session_id.to_string();
            if !cwd.is_empty() {
                data.cwd = cwd.to_string();
            }
            let mut changed = false;

            if let Some(goal) = args.get("goal").and_then(Value::as_str) {
                data.goal = goal.trim().to_string();
                changed = true;
            }
            if let Some(summary) = args.get("summary").and_then(Value::as_str) {
                data.summary = summary.trim().to_string();
                changed = true;
            }
            if let Some(reqs) = args.get("requirements").and_then(Value::as_array) {
                for item in reqs {
                    if let Some(write_ts) = upsert_agent_requirement(
                        &mut data.requirements,
                        &mut data.requirement_tombstones,
                        item,
                        "sreq",
                        now,
                    ) {
                        data.updated_at_ms = data.updated_at_ms.max(write_ts);
                        changed = true;
                    }
                }
            }
            if let Some(entry_val) = args.get("trail_entry").filter(|v| v.is_object()) {
                if let Some(ev) = parse_trail_entry(entry_val, "strail", now) {
                    for f in &ev.files {
                        if !data.files.contains(f) && data.files.len() < MAX_TRAIL_FILES {
                            data.files.push(f.clone());
                        }
                    }
                    data.trail.insert(0, ev);
                    data.trail.truncate(DEFAULT_MAX_TRAIL_ITEMS);
                    changed = true;
                }
            }
            if let Some(files_arr) = args.get("files").and_then(Value::as_array) {
                let raw = files_arr
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect::<Vec<_>>();
                for f in sanitize_files(raw) {
                    if !data.files.contains(&f) && data.files.len() < MAX_TRAIL_FILES {
                        data.files.push(f);
                        changed = true;
                    }
                }
            }
            if changed {
                data.updated_at_ms = data.updated_at_ms.max(now);
                save_session_state_unlocked(config_path, &data)?;
            }
            Ok(json!({
                "ok": true,
                "scope": "session",
                "session_id": data.session_id,
                "cwd": data.cwd,
                "state": data,
            }))
        }
        other => Err(format!("不支持的 Lumen scope：{other}（应为 project 或 session）")),
    }
}

fn format_messages_digest(messages: &[Value]) -> String {
    let mut lines = Vec::new();
    for msg in messages.iter().rev().take(24).rev() {
        let line = if let Some(s) = msg.as_str() {
            s.trim().to_string()
        } else {
            let role = msg
                .get("role")
                .and_then(Value::as_str)
                .unwrap_or("msg");
            let text = msg
                .get("content")
                .and_then(Value::as_str)
                .or_else(|| msg.get("text").and_then(Value::as_str))
                .unwrap_or("")
                .trim();
            if text.is_empty() {
                String::new()
            } else {
                format!("[{role}] {}", truncate_chars(&text.replace('\n', " "), 260))
            }
        };
        if !line.is_empty() {
            lines.push(line);
        }
    }
    lines.join("\n")
}

fn format_turns_digest(turns: &[crate::models::HerdrTurn]) -> String {
    let mut lines = Vec::new();
    for turn in turns.iter().rev().take(24).rev() {
        let text = turn
            .blocks
            .iter()
            .filter_map(|b| b.text.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        if !text.is_empty() {
            lines.push(format!(
                "[{}] {}",
                turn.role,
                truncate_chars(&text.replace('\n', " "), 260)
            ));
        }
    }
    lines.join("\n")
}

fn list_projects_summary(config_path: &Path) -> Vec<Value> {
    let Some(dir) = lumen_dir(config_path) else {
        return Vec::new();
    };
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut list: Vec<(u64, Value)> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()) != Some("json") {
            continue;
        }
        let Ok(bytes) = fs::read(&path) else {
            continue;
        };
        let Ok(state) = serde_json::from_slice::<LumenState>(&bytes) else {
            continue;
        };
        if state.cwd.trim().is_empty() {
            continue;
        }
        let hash = path
            .file_stem()
            .and_then(|s| s.to_str())
            .map(str::to_string)
            .unwrap_or_else(|| project_hash(&state.cwd));
        let active_requirements = state
            .user_requirements
            .iter()
            .filter(|r| r.status == "active")
            .count();
        let item = json!({
            "hash": hash,
            "cwd": state.cwd,
            "branch": state.project_status.branch,
            "dirty_count": state.project_status.dirty_files.len(),
            "active_requirements": active_requirements,
            "trail_count": state.work_trail.len(),
            "updated_at_ms": state.updated_at_ms,
        });
        list.push((state.updated_at_ms, item));
    }
    list.sort_by(|a, b| b.0.cmp(&a.0));
    list.into_iter().map(|(_, v)| v).collect()
}

fn state_payload(cfg: &PluginConfig, state: &LumenState) -> Value {
    let active_requirements = state
        .user_requirements
        .iter()
        .filter(|r| r.status == "active")
        .count();
    let paused_requirements = state
        .user_requirements
        .iter()
        .filter(|r| r.status == "paused")
        .count();
    let done_requirements = state
        .user_requirements
        .iter()
        .filter(|r| r.status == "done")
        .count();
    let arch_dirty = state
        .arch_cache
        .as_ref()
        .and_then(|v| v.get("dirty"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    json!({
        "cwd": state.cwd,
        "project_hash": if state.cwd.trim().is_empty() { String::new() } else { project_hash(&state.cwd) },
        "project_status": state.project_status,
        "user_requirements": state.user_requirements,
        "work_trail": state.work_trail,
        "arch_cache": state.arch_cache,
        "updated_at_ms": state.updated_at_ms,
        "settings": settings(cfg),
        "stats": {
            "dirty_count": state.project_status.dirty_files.len(),
            "active_requirements": active_requirements,
            "paused_requirements": paused_requirements,
            "done_requirements": done_requirements,
            "trail_count": state.work_trail.len(),
            "has_arch_cache": state.arch_cache.is_some(),
            "arch_dirty": arch_dirty,
        },
    })
}

async fn resolve_cwd(state: &AppState, requested: Option<&str>) -> String {
    if let Some(raw) = requested.map(str::trim).filter(|s| !s.is_empty()) {
        return raw.to_string();
    }
    let sessions = state.agent_sessions.read().await;
    if let Some(latest) = sessions
        .iter()
        .filter(|s| !s.cwd.trim().is_empty())
        .max_by_key(|s| s.updated_ms)
    {
        return latest.cwd.trim().to_string();
    }
    drop(sessions);
    list_projects_summary(&state.config_path)
        .first()
        .and_then(|v| v.get("cwd"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct CwdParams {
    cwd: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct UpsertRequirementParams {
    cwd: Option<String>,
    id: Option<String>,
    title: String,
    detail: Option<String>,
    status: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct DeleteRequirementParams {
    cwd: Option<String>,
    id: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct SetSummaryParams {
    cwd: Option<String>,
    summary: String,
    manual: Option<bool>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RecordTrailParams {
    cwd: Option<String>,
    kind: Option<String>,
    actor: Option<String>,
    title: String,
    detail: Option<String>,
    files: Option<Vec<String>>,
}

fn session_state_payload(state: &SessionLumenState) -> Value {
    let active_requirements = state
        .requirements
        .iter()
        .filter(|r| r.status == "active")
        .count();
    let paused_requirements = state
        .requirements
        .iter()
        .filter(|r| r.status == "paused")
        .count();
    let done_requirements = state
        .requirements
        .iter()
        .filter(|r| r.status == "done")
        .count();
    json!({
        "session_id": state.session_id,
        "safe_session_id": safe_session_id(&state.session_id),
        "cwd": state.cwd,
        "goal": state.goal,
        "summary": state.summary,
        "requirements": state.requirements,
        "trail": state.trail,
        "files": state.files,
        "updated_at_ms": state.updated_at_ms,
        "stats": {
            "active_requirements": active_requirements,
            "paused_requirements": paused_requirements,
            "done_requirements": done_requirements,
            "trail_count": state.trail.len(),
            "file_count": state.files.len(),
        },
    })
}

fn require_session_id(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("缺少会话 ID".to_string());
    }
    Ok(trimmed.to_string())
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct PreviewPromptParams {
    cwd: Option<String>,
    max_chars: Option<usize>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct SessionStateParams {
    session_id: String,
    cwd: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct SetSessionGoalParams {
    session_id: String,
    cwd: Option<String>,
    goal: Option<String>,
    summary: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct UpsertSessionRequirementParams {
    session_id: String,
    cwd: Option<String>,
    id: Option<String>,
    title: String,
    detail: Option<String>,
    status: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct DeleteSessionRequirementParams {
    session_id: String,
    cwd: Option<String>,
    id: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RecordSessionTrailParams {
    session_id: String,
    cwd: Option<String>,
    kind: Option<String>,
    actor: Option<String>,
    title: String,
    detail: Option<String>,
    files: Option<Vec<String>>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct SynthesizeProjectParams {
    cwd: Option<String>,
    force: Option<bool>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct SynthesizeSessionParams {
    session_id: String,
    cwd: Option<String>,
    messages: Option<Vec<Value>>,
    force: Option<bool>,
}

async fn resolve_synthesis_model(
    state: &AppState,
    cfg: &PluginConfig,
    session_model: Option<&str>,
    cwd: Option<&str>,
) -> String {
    let explicit = cfg.lumen.synthesis_model.trim();
    if !explicit.is_empty() {
        return explicit.to_string();
    }
    if let Some(m) = session_model.map(str::trim).filter(|s| !s.is_empty()) {
        return m.to_string();
    }
    if let Some(dir) = cwd.map(normalize_cwd).filter(|s| !s.is_empty()) {
        let sessions = state.agent_sessions.read().await;
        if let Some(m) = sessions
            .iter()
            .filter(|s| normalize_cwd(&s.cwd) == dir)
            .max_by_key(|s| s.updated_ms)
            .and_then(|s| s.model.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return m.to_string();
        }
    }
    state.nexus_state.read().await.brain_model.trim().to_string()
}

fn invoke<'a>(
    state: &'a AppState,
    cfg: &'a PluginConfig,
    command: &'a str,
    params: Value,
) -> BoxFuture<'a, Result<Value, String>> {
    Box::pin(async move {
        match command {
            "getState" => {
                let args: CwdParams = decode(params)?;
                let cwd = resolve_cwd(state, args.cwd.as_deref()).await;
                let data = load_project_state(&state.config_path, &cwd);
                Ok(state_payload(cfg, &data))
            }
            "refreshProject" => {
                let args: CwdParams = decode(params)?;
                let cwd = resolve_cwd(state, args.cwd.as_deref()).await;
                if cwd.is_empty() {
                    return Err("请先选择或填写项目路径".to_string());
                }
                let config_path = state.config_path.clone();
                let cwd_clone = cwd.clone();
                let updated =
                    tokio::task::spawn_blocking(move || refresh_git_status(&config_path, &cwd_clone))
                        .await
                        .map_err(|e| format!("刷新项目状态失败: {e}"))??;
                Ok(state_payload(cfg, &updated))
            }
            "upsertRequirement" => {
                let args: UpsertRequirementParams = decode(params)?;
                let cwd = resolve_cwd(state, args.cwd.as_deref()).await;
                if cwd.is_empty() {
                    return Err("请先选择或填写项目路径".to_string());
                }
                let title = args.title.trim().to_string();
                if title.is_empty() {
                    return Err("需求标题不能为空".to_string());
                }
                let now = now_ms();
                let target_id = args
                    .id
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string);
                let _guard = IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                let mut data = load_project_state_unlocked(&state.config_path, &cwd);
                data.cwd = cwd;
                let write_ts = if let Some(existing) = target_id
                    .as_deref()
                    .and_then(|id| data.user_requirements.iter_mut().find(|r| r.id == id))
                {
                    existing.title = title.clone();
                    if let Some(detail) = args.detail {
                        existing.detail = detail.trim().to_string();
                    }
                    if let Some(status) = args.status.as_deref() {
                        existing.status = normalize_requirement_status(status);
                    }
                    let ts = next_live_write_ms(
                        &data.requirement_tombstones,
                        &existing.id,
                        &existing.title,
                        now,
                    );
                    existing.updated_at_ms = ts;
                    let existing_id = existing.id.clone();
                    let existing_title = existing.title.clone();
                    clear_superseded_tombstones(
                        &mut data.requirement_tombstones,
                        &existing_id,
                        &existing_title,
                        ts,
                    );
                    ts
                } else {
                    let new_id = target_id.unwrap_or_else(|| next_id("req"));
                    let ts =
                        next_live_write_ms(&data.requirement_tombstones, &new_id, &title, now);
                    clear_superseded_tombstones(
                        &mut data.requirement_tombstones,
                        &new_id,
                        &title,
                        ts,
                    );
                    data.user_requirements.insert(
                        0,
                        UserRequirement {
                            id: new_id,
                            title,
                            detail: args.detail.unwrap_or_default().trim().to_string(),
                            status: normalize_requirement_status(
                                args.status.as_deref().unwrap_or("active"),
                            ),
                            updated_at_ms: ts,
                        },
                    );
                    ts
                };
                data.updated_at_ms = data.updated_at_ms.max(write_ts);
                refresh_auto_summary(&mut data);
                save_project_state_unlocked(&state.config_path, &data)?;
                Ok(state_payload(cfg, &data))
            }
            "deleteRequirement" => {
                let args: DeleteRequirementParams = decode(params)?;
                let cwd = resolve_cwd(state, args.cwd.as_deref()).await;
                if cwd.is_empty() {
                    return Err("请先选择或填写项目路径".to_string());
                }
                let id = args.id.trim();
                if id.is_empty() {
                    return Err("缺少需求编号".to_string());
                }
                let now = now_ms();
                let _guard = IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                let mut data = load_project_state_unlocked(&state.config_path, &cwd);
                data.cwd = cwd;
                let removed = data.user_requirements.iter().find(|r| r.id == id).cloned();
                let deleted_at = removed
                    .as_ref()
                    .map(|r| now.max(r.updated_at_ms))
                    .unwrap_or(now);
                let removed_title = removed.as_ref().map(|r| r.title.as_str()).unwrap_or("");
                record_requirement_tombstone(
                    &mut data.requirement_tombstones,
                    id,
                    removed_title,
                    deleted_at,
                );
                data.user_requirements.retain(|r| r.id != id);
                data.updated_at_ms = data.updated_at_ms.max(deleted_at);
                refresh_auto_summary(&mut data);
                save_project_state_unlocked(&state.config_path, &data)?;
                Ok(state_payload(cfg, &data))
            }
            "setSummary" => {
                let args: SetSummaryParams = decode(params)?;
                let cwd = resolve_cwd(state, args.cwd.as_deref()).await;
                if cwd.is_empty() {
                    return Err("请先选择或填写项目路径".to_string());
                }
                let now = now_ms();
                let trimmed = args.summary.trim().to_string();
                let _guard = IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                let mut data = load_project_state_unlocked(&state.config_path, &cwd);
                data.cwd = cwd;
                let manual = args.manual.unwrap_or(!trimmed.is_empty());
                data.project_status.manual_summary = manual;
                if manual {
                    data.project_status.summary = trimmed;
                } else {
                    data.project_status.summary =
                        build_auto_summary(&data.project_status, &data.user_requirements);
                }
                data.project_status.updated_at_ms = now;
                data.updated_at_ms = now;
                save_project_state_unlocked(&state.config_path, &data)?;
                Ok(state_payload(cfg, &data))
            }
            "recordTrail" => {
                let args: RecordTrailParams = decode(params)?;
                let cwd = resolve_cwd(state, args.cwd.as_deref()).await;
                if cwd.is_empty() {
                    return Err("请先选择或填写项目路径".to_string());
                }
                let updated = record_trail_event_capped(
                    &state.config_path,
                    &cwd,
                    args.kind.as_deref().unwrap_or("manual"),
                    args.actor.as_deref().unwrap_or("user"),
                    &args.title,
                    args.detail.as_deref().unwrap_or(""),
                    args.files.unwrap_or_default(),
                    cfg.lumen.max_trail_items,
                )?;
                Ok(state_payload(cfg, &updated))
            }
            "clearTrail" => {
                let args: CwdParams = decode(params)?;
                let cwd = resolve_cwd(state, args.cwd.as_deref()).await;
                if cwd.is_empty() {
                    return Err("请先选择或填写项目路径".to_string());
                }
                let now = now_ms();
                let _guard = IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                let mut data = load_project_state_unlocked(&state.config_path, &cwd);
                data.cwd = cwd;
                data.work_trail.clear();
                data.updated_at_ms = now;
                save_project_state_unlocked(&state.config_path, &data)?;
                Ok(state_payload(cfg, &data))
            }
            "listProjects" => Ok(json!({ "projects": list_projects_summary(&state.config_path) })),
            "previewPrompt" => {
                let args: PreviewPromptParams = decode(params)?;
                let cwd = resolve_cwd(state, args.cwd.as_deref()).await;
                let max_chars = args
                    .max_chars
                    .unwrap_or(cfg.lumen.max_prompt_chars)
                    .clamp(200, 12000);
                let prompt = format_prompt_context(&state.config_path, &cwd, max_chars);
                Ok(json!({
                    "cwd": cwd,
                    "max_chars": max_chars,
                    "chars": prompt.chars().count(),
                    "prompt": prompt,
                }))
            }
            "synthesizeProject" => {
                let args: SynthesizeProjectParams = decode(params)?;
                let force = args.force.unwrap_or(false);
                let cwd = resolve_cwd(state, args.cwd.as_deref()).await;
                if cwd.is_empty() {
                    return Err("请先选择或填写项目路径".to_string());
                }
                // Record snapshot start BEFORE git refresh and async LLM synthesis so any
                // concurrent live writes remain protected during merge.
                let snapshot_started_at_ms = now_ms();
                let config_path = state.config_path.clone();
                let cwd_clone = cwd.clone();
                let current =
                    tokio::task::spawn_blocking(move || refresh_git_status(&config_path, &cwd_clone))
                        .await
                        .map_err(|e| format!("刷新项目状态失败: {e}"))??;

                let norm_cwd = normalize_cwd(&cwd);
                let recent_sessions = {
                    let sessions = state.agent_sessions.read().await;
                    let mut list: Vec<_> = sessions
                        .iter()
                        .filter(|s| !s.cwd.trim().is_empty() && normalize_cwd(&s.cwd) == norm_cwd)
                        .cloned()
                        .collect();
                    list.sort_by(|a, b| b.updated_ms.cmp(&a.updated_ms));
                    list.truncate(10);
                    list
                };

                let mut session_lines = Vec::new();
                for s in &recent_sessions {
                    let sl = load_session_state(&state.config_path, &s.id, &cwd);
                    let mut line = format!("- [{}|{}] {}", s.agent, s.id, s.title.trim());
                    if !sl.goal.trim().is_empty() {
                        line.push_str(&format!(" | 目标: {}", truncate_chars(&sl.goal, 80)));
                    }
                    if !sl.summary.trim().is_empty() {
                        line.push_str(&format!(" | 摘要: {}", truncate_chars(&sl.summary, 100)));
                    }
                    session_lines.push(line);
                }

                let existing_reqs = current
                    .user_requirements
                    .iter()
                    .take(20)
                    .map(|r| format!("- [{}] {}: {}", r.status, r.title, truncate_chars(&r.detail, 80)))
                    .collect::<Vec<_>>()
                    .join("\n");
                let trail_text = current
                    .work_trail
                    .iter()
                    .take(20)
                    .map(|t| format!("- [{}|{}] {} {}", t.kind, t.actor, t.title, truncate_chars(&t.detail, 80)))
                    .collect::<Vec<_>>()
                    .join("\n");

                let system_prompt = r#"你是 Lumen 项目状态合成器。请根据项目的 Git 状态、最近工作轨迹、近期会话和已有需求，生成简洁准确的项目状态摘要和需求列表。
严格输出如下 JSON（不要附加任何多余解释或 Markdown 代码块）：
{
  "summary": "1-2句中文项目现状摘要（简洁具体，<=160字）",
  "requirements": [
    { "title": "需求标题（<=30字）", "detail": "简要说明（<=80字）", "status": "active|done|paused" }
  ]
}
规则：
1. status 只能是 active、done 或 paused。
2. 最多输出 8 条最具价值的需求，保留已有仍有效的需求。
3. 严禁虚构不存在的改动或任务。"#;

                let user_prompt = format!(
                    "项目目录: {cwd}\nGit 分支: {}\n未提交文件 ({}):\n{}\n最近提交:\n{}\n\n已有摘要:\n{}\n\n已有需求:\n{}\n\n近期工作轨迹:\n{}\n\n近期会话:\n{}",
                    current.project_status.branch,
                    current.project_status.dirty_files.len(),
                    current.project_status.dirty_files.iter().take(25).cloned().collect::<Vec<_>>().join("\n"),
                    current.project_status.recent_commits.join("\n"),
                    truncate_chars(&current.project_status.summary, 300),
                    truncate_chars(&existing_reqs, 1600),
                    truncate_chars(&trail_text, 1600),
                    truncate_chars(&session_lines.join("\n"), 1800),
                );

                let llm_messages = vec![
                    json!({ "role": "system", "content": system_prompt }),
                    json!({ "role": "user", "content": user_prompt }),
                ];
                let model = resolve_synthesis_model(state, cfg, None, Some(&cwd)).await;
                let reply = crate::plugins::chat(state, &model, None, llm_messages, &NoopSink).await?;
                let parsed = parse_project_synthesis(&reply)?;

                let now = now_ms();
                let _guard = IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                let mut data = load_project_state_unlocked(&state.config_path, &cwd);
                data.cwd = cwd;
                if (!data.project_status.manual_summary || force) && !parsed.summary.is_empty() {
                    data.project_status.summary = parsed.summary;
                    data.project_status.manual_summary = true;
                    data.project_status.updated_at_ms = now;
                }
                if !parsed.requirements.is_empty() || force {
                    merge_requirements(
                        &mut data.user_requirements,
                        &data.requirement_tombstones,
                        parsed.requirements,
                        "req",
                        force,
                        snapshot_started_at_ms,
                        now,
                    );
                }
                data.updated_at_ms = now;
                save_project_state_unlocked(&state.config_path, &data)?;
                Ok(state_payload(cfg, &data))
            }
            "getSessionState" => {
                let args: SessionStateParams = decode(params)?;
                let session_id = require_session_id(&args.session_id)?;
                let cwd = args.cwd.as_deref().unwrap_or("").trim();
                let data = load_session_state(&state.config_path, &session_id, cwd);
                Ok(session_state_payload(&data))
            }
            "setSessionGoal" => {
                let args: SetSessionGoalParams = decode(params)?;
                let session_id = require_session_id(&args.session_id)?;
                let cwd = args.cwd.as_deref().unwrap_or("").trim();
                let now = now_ms();
                let _guard = IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                let mut data = load_session_state_unlocked(&state.config_path, &session_id, cwd);
                data.session_id = session_id;
                if !cwd.is_empty() {
                    data.cwd = cwd.to_string();
                }
                if let Some(goal) = args.goal {
                    data.goal = goal.trim().to_string();
                }
                if let Some(summary) = args.summary {
                    data.summary = summary.trim().to_string();
                }
                data.updated_at_ms = now;
                save_session_state_unlocked(&state.config_path, &data)?;
                Ok(session_state_payload(&data))
            }
            "upsertSessionRequirement" => {
                let args: UpsertSessionRequirementParams = decode(params)?;
                let session_id = require_session_id(&args.session_id)?;
                let cwd = args.cwd.as_deref().unwrap_or("").trim();
                let title = args.title.trim().to_string();
                if title.is_empty() {
                    return Err("需求标题不能为空".to_string());
                }
                let now = now_ms();
                let target_id = args
                    .id
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string);
                let _guard = IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                let mut data = load_session_state_unlocked(&state.config_path, &session_id, cwd);
                data.session_id = session_id;
                if !cwd.is_empty() {
                    data.cwd = cwd.to_string();
                }
                let write_ts = if let Some(existing) = target_id
                    .as_deref()
                    .and_then(|id| data.requirements.iter_mut().find(|r| r.id == id))
                {
                    existing.title = title.clone();
                    if let Some(detail) = args.detail {
                        existing.detail = detail.trim().to_string();
                    }
                    if let Some(status) = args.status.as_deref() {
                        existing.status = normalize_requirement_status(status);
                    }
                    let ts = next_live_write_ms(
                        &data.requirement_tombstones,
                        &existing.id,
                        &existing.title,
                        now,
                    );
                    existing.updated_at_ms = ts;
                    let existing_id = existing.id.clone();
                    let existing_title = existing.title.clone();
                    clear_superseded_tombstones(
                        &mut data.requirement_tombstones,
                        &existing_id,
                        &existing_title,
                        ts,
                    );
                    ts
                } else {
                    let new_id = target_id.unwrap_or_else(|| next_id("sreq"));
                    let ts =
                        next_live_write_ms(&data.requirement_tombstones, &new_id, &title, now);
                    clear_superseded_tombstones(
                        &mut data.requirement_tombstones,
                        &new_id,
                        &title,
                        ts,
                    );
                    data.requirements.insert(
                        0,
                        UserRequirement {
                            id: new_id,
                            title,
                            detail: args.detail.unwrap_or_default().trim().to_string(),
                            status: normalize_requirement_status(
                                args.status.as_deref().unwrap_or("active"),
                            ),
                            updated_at_ms: ts,
                        },
                    );
                    ts
                };
                data.updated_at_ms = data.updated_at_ms.max(write_ts);
                save_session_state_unlocked(&state.config_path, &data)?;
                Ok(session_state_payload(&data))
            }
            "deleteSessionRequirement" => {
                let args: DeleteSessionRequirementParams = decode(params)?;
                let session_id = require_session_id(&args.session_id)?;
                let cwd = args.cwd.as_deref().unwrap_or("").trim();
                let id = args.id.trim();
                if id.is_empty() {
                    return Err("缺少需求编号".to_string());
                }
                let now = now_ms();
                let _guard = IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                let mut data = load_session_state_unlocked(&state.config_path, &session_id, cwd);
                data.session_id = session_id;
                if !cwd.is_empty() {
                    data.cwd = cwd.to_string();
                }
                let removed = data.requirements.iter().find(|r| r.id == id).cloned();
                let deleted_at = removed
                    .as_ref()
                    .map(|r| now.max(r.updated_at_ms))
                    .unwrap_or(now);
                let removed_title = removed.as_ref().map(|r| r.title.as_str()).unwrap_or("");
                record_requirement_tombstone(
                    &mut data.requirement_tombstones,
                    id,
                    removed_title,
                    deleted_at,
                );
                data.requirements.retain(|r| r.id != id);
                data.updated_at_ms = data.updated_at_ms.max(deleted_at);
                save_session_state_unlocked(&state.config_path, &data)?;
                Ok(session_state_payload(&data))
            }
            "recordSessionTrail" => {
                let args: RecordSessionTrailParams = decode(params)?;
                let session_id = require_session_id(&args.session_id)?;
                let cwd = args.cwd.as_deref().unwrap_or("").trim();
                let title = args.title.trim();
                if title.is_empty() {
                    return Err("工作轨迹标题不能为空".to_string());
                }
                let cap = cfg.lumen.max_trail_items.clamp(10, 500);
                let files = sanitize_files(args.files.unwrap_or_default());
                let now = now_ms();
                let event = WorkTrailEvent {
                    id: next_id("strail"),
                    kind: normalize_trail_kind(args.kind.as_deref().unwrap_or("manual")),
                    actor: {
                        let a = args.actor.as_deref().unwrap_or("user").trim();
                        if a.is_empty() {
                            "user".to_string()
                        } else {
                            a.to_string()
                        }
                    },
                    title: title.to_string(),
                    detail: args.detail.unwrap_or_default().trim().to_string(),
                    files: files.clone(),
                    at_ms: now,
                };
                let _guard = IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                let mut data = load_session_state_unlocked(&state.config_path, &session_id, cwd);
                data.session_id = session_id;
                if !cwd.is_empty() {
                    data.cwd = cwd.to_string();
                }
                data.trail.insert(0, event);
                data.trail.truncate(cap);
                for f in files {
                    if !data.files.contains(&f) && data.files.len() < MAX_TRAIL_FILES {
                        data.files.push(f);
                    }
                }
                data.updated_at_ms = now;
                save_session_state_unlocked(&state.config_path, &data)?;
                Ok(session_state_payload(&data))
            }
            "clearSessionTrail" => {
                let args: SessionStateParams = decode(params)?;
                let session_id = require_session_id(&args.session_id)?;
                let cwd = args.cwd.as_deref().unwrap_or("").trim();
                let now = now_ms();
                let _guard = IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                let mut data = load_session_state_unlocked(&state.config_path, &session_id, cwd);
                data.session_id = session_id;
                if !cwd.is_empty() {
                    data.cwd = cwd.to_string();
                }
                data.trail.clear();
                data.updated_at_ms = now;
                save_session_state_unlocked(&state.config_path, &data)?;
                Ok(session_state_payload(&data))
            }
            "synthesizeSession" => {
                let args: SynthesizeSessionParams = decode(params)?;
                let session_id = require_session_id(&args.session_id)?;
                let force = args.force.unwrap_or(false);
                // Record snapshot start BEFORE reading state and calling async LLM synthesis.
                let snapshot_started_at_ms = now_ms();
                let session_meta = {
                    let sessions = state.agent_sessions.read().await;
                    sessions.iter().find(|s| s.id == session_id).cloned()
                };
                let cwd = args
                    .cwd
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .or_else(|| session_meta.as_ref().map(|s| s.cwd.clone()))
                    .unwrap_or_default();

                let current = load_session_state(&state.config_path, &session_id, &cwd);
                let msg_digest = if let Some(msgs) = args.messages.as_ref().filter(|m| !m.is_empty()) {
                    format_messages_digest(msgs)
                } else if let Some(meta) = session_meta.clone() {
                    tokio::task::spawn_blocking(move || {
                        crate::commands::transcripts::load_chat_session_history(
                            &meta.agent,
                            &meta.cwd,
                            meta.agent_session_id.as_deref(),
                            meta.created_ms,
                            Some(30),
                            None,
                        )
                        .map(|(transcript, _)| format_turns_digest(&transcript.detail.turns))
                        .unwrap_or_default()
                    })
                    .await
                    .unwrap_or_default()
                } else {
                    String::new()
                };

                let existing_reqs = current
                    .requirements
                    .iter()
                    .take(20)
                    .map(|r| format!("- [{}] {}: {}", r.status, r.title, truncate_chars(&r.detail, 80)))
                    .collect::<Vec<_>>()
                    .join("\n");
                let trail_text = current
                    .trail
                    .iter()
                    .take(20)
                    .map(|t| format!("- [{}|{}] {} {}", t.kind, t.actor, t.title, truncate_chars(&t.detail, 80)))
                    .collect::<Vec<_>>()
                    .join("\n");
                let title_hint = session_meta
                    .as_ref()
                    .map(|s| s.title.trim())
                    .unwrap_or("");

                let system_prompt = r#"你是 Lumen 会话状态合成器。请根据当前会话标题、近期消息、已有目标/摘要、需求和工作轨迹，提炼 concise 的会话状态。
严格输出如下 JSON（不要附加任何多余解释或 Markdown 代码块）：
{
  "goal": "一句话会话核心目标（<=48字）",
  "summary": "1-2句中文进展摘要（<=160字）",
  "requirements": [
    { "title": "需求标题（<=30字）", "detail": "简要说明（<=80字）", "status": "active|done|paused" }
  ]
}
规则：
1. status 只能是 active、done 或 paused。
2. 最多输出 8 条会话需求，保留未过时的已有条目。
3. 严禁虚构不存在的结论或改动。"#;

                let user_prompt = format!(
                    "会话 ID: {session_id}\n会话标题: {title_hint}\n项目目录: {cwd}\n已有目标: {}\n已有摘要: {}\n已有需求:\n{}\n工作轨迹:\n{}\n相关文件: {}\n\n近期消息:\n{}",
                    truncate_chars(&current.goal, 200),
                    truncate_chars(&current.summary, 300),
                    truncate_chars(&existing_reqs, 1600),
                    truncate_chars(&trail_text, 1600),
                    current.files.join(", "),
                    truncate_chars(&msg_digest, 4000),
                );

                let llm_messages = vec![
                    json!({ "role": "system", "content": system_prompt }),
                    json!({ "role": "user", "content": user_prompt }),
                ];
                let session_model_opt = session_meta.as_ref().and_then(|s| s.model.as_deref());
                let model = resolve_synthesis_model(
                    state,
                    cfg,
                    session_model_opt,
                    (!cwd.is_empty()).then_some(cwd.as_str()),
                )
                .await;
                let reply = crate::plugins::chat(state, &model, None, llm_messages, &NoopSink).await?;
                let parsed = parse_session_synthesis(&reply)?;

                let now = now_ms();
                let _guard = IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                let mut data = load_session_state_unlocked(&state.config_path, &session_id, &cwd);
                data.session_id = session_id;
                if !cwd.is_empty() {
                    data.cwd = cwd;
                }
                if (data.goal.trim().is_empty() || force) && !parsed.goal.is_empty() {
                    data.goal = parsed.goal;
                }
                if (data.summary.trim().is_empty() || force) && !parsed.summary.is_empty() {
                    data.summary = parsed.summary;
                }
                if !parsed.requirements.is_empty() || force {
                    merge_requirements(
                        &mut data.requirements,
                        &data.requirement_tombstones,
                        parsed.requirements,
                        "sreq",
                        force,
                        snapshot_started_at_ms,
                        now,
                    );
                }
                data.updated_at_ms = now;
                save_session_state_unlocked(&state.config_path, &data)?;
                Ok(session_state_payload(&data))
            }
            _ => Err("Lumen 没有此命令".to_string()),
        }
    })
}

fn background(app: AppHandle, cfg: PluginConfig) -> BoxFuture<'static, ()> {
    Box::pin(async move {
        if !cfg.lumen.auto_track_git {
            std::future::pending::<()>().await;
            return;
        }
        tokio::time::sleep(Duration::from_secs(10)).await;
        loop {
            let state = app.state::<AppState>();
            let cwd = resolve_cwd(&state, None).await;
            if !cwd.is_empty() {
                let config_path = state.config_path.clone();
                let before = load_project_state(&config_path, &cwd);
                let cwd_clone = cwd.clone();
                if let Ok(Ok(after)) =
                    tokio::task::spawn_blocking(move || refresh_git_status(&config_path, &cwd_clone))
                        .await
                {
                    let git_changed = before.project_status.branch != after.project_status.branch
                        || before.project_status.dirty_files != after.project_status.dirty_files
                        || before.project_status.recent_commits
                            != after.project_status.recent_commits;
                    if git_changed {
                        emit_updated(&app, &after);
                    }
                }
            }
            tokio::time::sleep(Duration::from_secs(BACKGROUND_POLL_SECS)).await;
        }
    })
}

static AUTO_SYNTH_INFLIGHT: LazyLock<Mutex<std::collections::HashSet<String>>> =
    LazyLock::new(|| Mutex::new(std::collections::HashSet::new()));

fn is_file_edit_tool(tool: &str) -> bool {
    let lower = tool.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return false;
    }
    matches!(
        lower.as_str(),
        "edit"
            | "write"
            | "multiedit"
            | "edit_file"
            | "write_file"
            | "apply_patch"
            | "str_replace"
            | "replace_file_content"
            | "multi_replace_file_content"
            | "create_file"
            | "delete_file"
            | "iris_edit_intent"
    ) || lower.contains("apply_edits")
        || lower.contains("edit_file")
        || lower.contains("write_file")
        || lower.contains("apply_patch")
}

/// Built-in Agent lifecycle hook handler invoked from `agent_hooks.rs`.
/// Runs asynchronously and never blocks the agent turn or user hooks.
pub(crate) fn on_lifecycle_hook(
    app: &AppHandle,
    event: &str,
    sid: &str,
    agent: &str,
    cwd: &str,
    tool: &str,
    result: &str,
) {
    let event = event.to_string();
    let sid = sid.trim().to_string();
    let agent = agent.trim().to_string();
    let cwd = cwd.trim().to_string();
    let tool = tool.trim().to_string();
    let result = result.trim().to_string();
    let app_handle = app.clone();

    tauri::async_runtime::spawn(async move {
        let Some(state) = app_handle.try_state::<AppState>() else {
            return;
        };
        let plugin_cfg = {
            let cfg = state.config.read().await;
            if cfg.plugins.is_plugin_disabled(PLUGIN_ID) {
                return;
            }
            cfg.plugins.clone()
        };
        let config_path = state.config_path.clone();

        match event.as_str() {
            "SessionStart" => {
                if !sid.is_empty() {
                    let cp = config_path.clone();
                    let sid_c = sid.clone();
                    let cwd_c = cwd.clone();
                    let _ = tokio::task::spawn_blocking(move || {
                        let s = load_session_state(&cp, &sid_c, &cwd_c);
                        if s.updated_at_ms == 0 {
                            let _ = save_session_state(&cp, &s);
                        }
                    })
                    .await;
                }
                if !cwd.is_empty() && plugin_cfg.lumen.auto_track_git {
                    let cp = config_path.clone();
                    let cwd_c = cwd.clone();
                    if let Ok(Ok(updated)) =
                        tokio::task::spawn_blocking(move || refresh_git_status(&cp, &cwd_c)).await
                    {
                        emit_updated(&app_handle, &updated);
                    }
                }
            }
            "ToolCall" => {
                if !cwd.is_empty() && is_file_edit_tool(&tool) {
                    let cp = config_path.clone();
                    let cwd_c = cwd.clone();
                    let agent_c = if agent.is_empty() {
                        "agent".to_string()
                    } else {
                        agent.clone()
                    };
                    let tool_c = tool.clone();
                    let _ = tokio::task::spawn_blocking(move || {
                        mark_arch_dirty(&cp, &cwd_c);
                        let _ = record_trail_event(
                            &cp,
                            &cwd_c,
                            "edit",
                            &agent_c,
                            &format!("调用工具 {tool_c}"),
                            "",
                            Vec::new(),
                        );
                    })
                    .await;
                }
            }
            "TurnEnd" => {
                if !cwd.is_empty() && plugin_cfg.lumen.auto_track_git {
                    let cp = config_path.clone();
                    let cwd_c = cwd.clone();
                    if let Ok(Ok(updated)) =
                        tokio::task::spawn_blocking(move || refresh_git_status(&cp, &cwd_c)).await
                    {
                        emit_updated(&app_handle, &updated);
                    }
                }
                let fill_mode = plugin_cfg.lumen.fill_mode.as_str();
                if matches!(fill_mode, "model" | "both") && result != "cancelled" {
                    let key = format!("turn:{sid}:{cwd}");
                    let acquired = {
                        let mut guard = AUTO_SYNTH_INFLIGHT
                            .lock()
                            .unwrap_or_else(|e| e.into_inner());
                        guard.insert(key.clone())
                    };
                    if acquired {
                        if !sid.is_empty() {
                            if let Ok(val) = invoke(
                                &state,
                                &plugin_cfg,
                                "synthesizeSession",
                                json!({ "session_id": sid, "cwd": cwd }),
                            )
                            .await
                            {
                                let _ = app_handle.emit(EVENT_UPDATED, &val);
                            }
                        }
                        if !cwd.is_empty() {
                            if let Ok(val) = invoke(
                                &state,
                                &plugin_cfg,
                                "synthesizeProject",
                                json!({ "cwd": cwd }),
                            )
                            .await
                            {
                                let _ = app_handle.emit(EVENT_UPDATED, &val);
                            }
                        }
                        let mut guard = AUTO_SYNTH_INFLIGHT
                            .lock()
                            .unwrap_or_else(|e| e.into_inner());
                        guard.remove(&key);
                    }
                }
            }
            "SessionEnd" => {
                if !sid.is_empty() && !cwd.is_empty() {
                    let cp = config_path.clone();
                    let sid_c = sid.clone();
                    let cwd_c = cwd.clone();
                    let agent_c = if agent.is_empty() {
                        "agent".to_string()
                    } else {
                        agent.clone()
                    };
                    if let Ok(Some(updated)) = tokio::task::spawn_blocking(move || {
                        let s = load_session_state(&cp, &sid_c, &cwd_c);
                        let summary = if !s.summary.trim().is_empty() {
                            s.summary.trim().to_string()
                        } else if !s.goal.trim().is_empty() {
                            s.goal.trim().to_string()
                        } else {
                            return None;
                        };
                        record_trail_event(
                            &cp,
                            &cwd_c,
                            "chat",
                            &agent_c,
                            &format!("会话归档 ({sid_c})"),
                            &summary,
                            s.files,
                        )
                        .ok()
                    })
                    .await
                    {
                        emit_updated(&app_handle, &updated);
                    }
                }
            }
            _ => {}
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "astrism-lumen-test-{label}-{}-{}",
            std::process::id(),
            NEXT_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn config_defaults_and_validation() {
        let mut cfg = PluginConfig::default();
        assert!(cfg.lumen.auto_track_git);
        assert!(cfg.lumen.auto_extract_requirements);
        assert_eq!(cfg.lumen.max_trail_items, 120);
        assert_eq!(cfg.lumen.max_prompt_chars, 2000);
        assert_eq!(cfg.lumen.fill_mode, "agent");
        assert_eq!(cfg.lumen.synthesis_model, "");

        PLUGIN
            .update(
                &mut cfg,
                None,
                Some(json!({
                    "auto_track_git": "false",
                    "auto_extract_requirements": false,
                    "max_trail_items": 80,
                    "max_prompt_chars": 1500,
                    "fill_mode": "both",
                    "synthesis_model": " gemini-flash "
                })),
            )
            .unwrap();
        assert!(!cfg.lumen.auto_track_git);
        assert!(!cfg.lumen.auto_extract_requirements);
        assert_eq!(cfg.lumen.max_trail_items, 80);
        assert_eq!(cfg.lumen.max_prompt_chars, 1500);
        assert_eq!(cfg.lumen.fill_mode, "both");
        assert_eq!(cfg.lumen.synthesis_model, "gemini-flash");

        PLUGIN
            .update(&mut cfg, None, Some(json!({ "fill_mode": "MODEL" })))
            .unwrap();
        assert_eq!(cfg.lumen.fill_mode, "model");

        for bad in [
            json!({ "max_trail_items": 5 }),
            json!({ "max_trail_items": 999 }),
            json!({ "max_prompt_chars": 50 }),
            json!({ "auto_track_git": "maybe" }),
            json!({ "fill_mode": "invalid" }),
            json!({ "fill_mode": 123 }),
            json!({ "synthesis_model": true }),
            json!({ "unknown": true }),
        ] {
            assert!(PLUGIN.update(&mut cfg, None, Some(bad)).is_err());
        }
    }

    #[test]
    fn apply_agent_update_handles_project_and_session() {
        let root = temp_dir("agent-update");
        let config_path = root.join("config.json");
        let cwd = root.join("proj").to_string_lossy().into_owned();

        let proj_res = apply_agent_update(
            &config_path,
            &json!({
                "scope": "project",
                "cwd": cwd,
                "summary": "正在实现 Lumen 自动填充",
                "requirements": [
                    { "title": "支持 Agent 写入", "detail": "通过 MCP 工具", "status": "active" },
                    { "title": "支持模型合成", "status": "paused" }
                ],
                "trail_entry": {
                    "title": "新增 lumen_update_state",
                    "detail": "支持项目和会话双层更新",
                    "files": ["src-tauri/src/mcp_bridge.rs"],
                    "kind": "edit",
                    "actor": "codex"
                }
            }),
        )
        .unwrap();
        assert_eq!(proj_res["ok"], true);
        assert_eq!(proj_res["scope"], "project");
        let st = load_project_state(&config_path, &cwd);
        assert_eq!(st.project_status.summary, "正在实现 Lumen 自动填充");
        assert!(st.project_status.manual_summary);
        assert_eq!(st.user_requirements.len(), 2);
        assert_eq!(st.work_trail.len(), 1);
        assert_eq!(st.work_trail[0].actor, "codex");

        // Update existing requirement by case-insensitive title
        apply_agent_update(
            &config_path,
            &json!({
                "scope": "project",
                "cwd": cwd,
                "requirements": [
                    { "title": "支持 agent 写入", "status": "done" }
                ]
            }),
        )
        .unwrap();
        let st2 = load_project_state(&config_path, &cwd);
        assert_eq!(st2.user_requirements.len(), 2);
        let updated_req = st2
            .user_requirements
            .iter()
            .find(|r| r.title == "支持 agent 写入")
            .unwrap();
        assert_eq!(updated_req.status, "done");
        assert_eq!(updated_req.detail, "通过 MCP 工具");

        // Session update
        let sess_res = apply_agent_update(
            &config_path,
            &json!({
                "scope": "session",
                "session_id": "chat-agent-1",
                "cwd": cwd,
                "goal": "完成 Lumen 自动填充",
                "summary": "后端已就绪",
                "requirements": [
                    { "title": "补充单元测试", "status": "active" }
                ],
                "trail_entry": {
                    "title": "更新 lumen.rs",
                    "files": ["src-tauri/src/plugins/lumen.rs"]
                },
                "files": ["src/scripts/views/lumen-popovers.js"]
            }),
        )
        .unwrap();
        assert_eq!(sess_res["ok"], true);
        assert_eq!(sess_res["scope"], "session");
        let sl = load_session_state(&config_path, "chat-agent-1", &cwd);
        assert_eq!(sl.goal, "完成 Lumen 自动填充");
        assert_eq!(sl.summary, "后端已就绪");
        assert_eq!(sl.requirements.len(), 1);
        assert_eq!(sl.trail.len(), 1);
        assert_eq!(sl.files.len(), 2);

        assert!(apply_agent_update(&config_path, &json!({ "scope": "bad" })).is_err());
        assert!(apply_agent_update(&config_path, &json!({ "scope": "session" })).is_err());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn synthesis_json_parsing_and_merge_rules() {
        let fenced = "以下是结果：\n```json\n{\"summary\":\"  已完成核心开发  \",\"requirements\":[{\"title\":\"  API 改造 \",\"detail\":\"新增字段\",\"status\":\"COMPLETED\"},{\"title\":\"\",\"status\":\"active\"}]}\n```";
        let proj = parse_project_synthesis(fenced).unwrap();
        assert_eq!(proj.summary, "已完成核心开发");
        assert_eq!(proj.requirements.len(), 1);
        assert_eq!(proj.requirements[0].title, "API 改造");
        assert_eq!(proj.requirements[0].status, "done");

        let raw_sess = "说明 {\"goal\":\"修复 Bug\",\"summary\":\"已定位根因\",\"requirements\":[{\"title\":\"回归测试\",\"status\":\"hold\"}]} 结束";
        let sess = parse_session_synthesis(raw_sess).unwrap();
        assert_eq!(sess.goal, "修复 Bug");
        assert_eq!(sess.summary, "已定位根因");
        assert_eq!(sess.requirements[0].status, "paused");

        assert!(parse_project_synthesis("not json at all").is_err());

        // Non-force merge preserves existing status & detail
        let mut reqs = vec![UserRequirement {
            id: "r1".into(),
            title: "API 改造".into(),
            detail: "手动备注".into(),
            status: "paused".into(),
            updated_at_ms: 1,
        }];
        merge_requirements(
            &mut reqs,
            &[],
            vec![
                SynthesizedRequirement {
                    title: "api 改造".into(),
                    detail: "AI 新描述".into(),
                    status: "active".into(),
                },
                SynthesizedRequirement {
                    title: "前端按钮".into(),
                    detail: "AI 填充".into(),
                    status: "active".into(),
                },
            ],
            "req",
            false,
            2,
            2,
        );
        assert_eq!(reqs.len(), 2);
        let existing = reqs.iter().find(|r| r.id == "r1").unwrap();
        assert_eq!(existing.status, "paused");
        assert_eq!(existing.detail, "手动备注");

        // Force merge replaces list while reusing matching ID
        merge_requirements(
            &mut reqs,
            &[],
            vec![SynthesizedRequirement {
                title: "API 改造".into(),
                detail: "覆盖描述".into(),
                status: "done".into(),
            }],
            "req",
            true,
            3,
            3,
        );
        assert_eq!(reqs.len(), 1);
        assert_eq!(reqs[0].id, "r1");
        assert_eq!(reqs[0].detail, "覆盖描述");
        assert_eq!(reqs[0].status, "done");
    }

    #[test]
    fn force_merge_preserves_concurrent_live_writes_and_respects_tombstones() {
        // Initial state before synthesis starts at t=200.
        let mut reqs = vec![
            UserRequirement {
                id: "r-stale-drop".into(),
                title: "Old Stale".into(),
                detail: "older than snapshot".into(),
                status: "active".into(),
                updated_at_ms: 100,
            },
            UserRequirement {
                id: "r-stale-eq".into(),
                title: "Boundary Stale".into(),
                detail: "equal to snapshot start".into(),
                status: "active".into(),
                updated_at_ms: 200,
            },
            UserRequirement {
                id: "r-live-edit".into(),
                title: "Live Edited".into(),
                detail: "user updated during synthesis".into(),
                status: "done".into(),
                updated_at_ms: 250,
            },
            UserRequirement {
                id: "r-live-add".into(),
                title: "Live Added".into(),
                detail: "added via lumen_update_state while in flight".into(),
                status: "active".into(),
                updated_at_ms: 260,
            },
        ];

        let mut tombstones = Vec::new();
        record_requirement_tombstone(&mut tombstones, "r-deleted", "Deleted Req", 240);

        let snapshot_started_at_ms = 200;
        let now = 300;
        let stale_snapshot = vec![
            // Older synthesis view of r-live-edit must NOT overwrite live write.
            SynthesizedRequirement {
                title: "live edited".into(),
                detail: "stale snapshot detail".into(),
                status: "paused".into(),
            },
            // Tombstoned requirement must NOT be resurrected.
            SynthesizedRequirement {
                title: "Deleted Req".into(),
                detail: "should stay deleted".into(),
                status: "active".into(),
            },
            // Brand new requirement from synthesis should be inserted.
            SynthesizedRequirement {
                title: "Fresh Synthesized".into(),
                detail: "new item".into(),
                status: "active".into(),
            },
        ];

        merge_requirements(
            &mut reqs,
            &tombstones,
            stale_snapshot,
            "req",
            true,
            snapshot_started_at_ms,
            now,
        );

        // 1. Live add omitted from snapshot is preserved.
        let live_add = reqs.iter().find(|r| r.id == "r-live-add").unwrap();
        assert_eq!(live_add.title, "Live Added");
        assert_eq!(live_add.updated_at_ms, 260);

        // 2. Live edit with updated_at_ms > snapshot_started_at_ms is not overwritten.
        let live_edit = reqs.iter().find(|r| r.id == "r-live-edit").unwrap();
        assert_eq!(live_edit.title, "Live Edited");
        assert_eq!(live_edit.detail, "user updated during synthesis");
        assert_eq!(live_edit.status, "done");
        assert_eq!(live_edit.updated_at_ms, 250);

        // 3. Tombstoned requirement is NOT resurrected.
        assert!(reqs
            .iter()
            .all(|r| normalize_title_key(&r.title) != "deleted req"));

        // 4. Stale requirements with updated_at_ms <= snapshot_started_at_ms omitted from snapshot are removed.
        assert!(reqs.iter().all(|r| r.id != "r-stale-drop"));
        assert!(reqs.iter().all(|r| r.id != "r-stale-eq"));

        // New synthesized requirement is present.
        assert!(reqs.iter().any(|r| r.title == "Fresh Synthesized"));

        // Non-force merge also refuses to resurrect tombstoned requirements or overwrite newer live edits.
        merge_requirements(
            &mut reqs,
            &tombstones,
            vec![
                SynthesizedRequirement {
                    title: "Deleted Req".into(),
                    detail: "incremental attempt".into(),
                    status: "active".into(),
                },
                SynthesizedRequirement {
                    title: "Live Edited".into(),
                    detail: "should not touch".into(),
                    status: "active".into(),
                },
            ],
            "req",
            false,
            200,
            310,
        );
        assert!(reqs
            .iter()
            .all(|r| normalize_title_key(&r.title) != "deleted req"));
        assert_eq!(
            reqs.iter().find(|r| r.id == "r-live-edit").unwrap().detail,
            "user updated during synthesis"
        );

        // 5. Re-adding a previously tombstoned requirement via live write clears the tombstone.
        let readded_ts = upsert_agent_requirement(
            &mut reqs,
            &mut tombstones,
            &json!({
                "title": "Deleted Req",
                "detail": "explicitly re-added",
                "status": "active"
            }),
            "req",
            320,
        )
        .unwrap();
        assert_eq!(readded_ts, 320);
        assert!(tombstones.is_empty());
        let readded = reqs
            .iter()
            .find(|r| normalize_title_key(&r.title) == "deleted req")
            .unwrap();
        assert_eq!(readded.detail, "explicitly re-added");
        assert_eq!(readded.updated_at_ms, 320);

        // Subsequent synthesis no longer blocks the re-added requirement.
        merge_requirements(
            &mut reqs,
            &tombstones,
            vec![SynthesizedRequirement {
                title: "Deleted Req".into(),
                detail: "updated after re-add".into(),
                status: "done".into(),
            }],
            "req",
            true,
            400,
            410,
        );
        let after = reqs
            .iter()
            .find(|r| normalize_title_key(&r.title) == "deleted req")
            .unwrap();
        assert_eq!(after.detail, "updated after re-add");
        assert_eq!(after.status, "done");
    }

    #[test]
    fn tombstones_are_backward_compatible_and_persist_for_project_and_session() {
        let root = temp_dir("tombstone-compat");
        let config_path = root.join("config.json");
        let cwd = root.join("proj").to_string_lossy().into_owned();

        // Legacy JSON without requirement_tombstones deserializes cleanly.
        let legacy_proj: LumenState = serde_json::from_value(json!({
            "cwd": cwd,
            "user_requirements": [
                { "id": "r1", "title": "Keep", "detail": "", "status": "active", "updated_at_ms": 10 }
            ]
        }))
        .unwrap();
        assert!(legacy_proj.requirement_tombstones.is_empty());

        let legacy_sess: SessionLumenState = serde_json::from_value(json!({
            "session_id": "s1",
            "cwd": cwd,
            "requirements": [
                { "id": "sr1", "title": "Session Keep", "detail": "", "status": "active", "updated_at_ms": 10 }
            ]
        }))
        .unwrap();
        assert!(legacy_sess.requirement_tombstones.is_empty());

        // Project tombstone persists and blocks resurrection; re-add via apply_agent_update clears it.
        let mut proj = legacy_proj;
        record_requirement_tombstone(&mut proj.requirement_tombstones, "r1", "Keep", 50);
        proj.user_requirements.clear();
        save_project_state(&config_path, &proj).unwrap();

        let reloaded = load_project_state(&config_path, &cwd);
        assert_eq!(reloaded.requirement_tombstones.len(), 1);
        assert_eq!(reloaded.requirement_tombstones[0].title_key, "keep");

        // Same-millisecond re-add advances timestamp past deleted_at_ms so tombstone is cleared.
        let mut same_ms_list = Vec::new();
        let mut same_ms_tombstones = vec![RequirementTombstone {
            id: "r1".into(),
            title_key: "keep".into(),
            deleted_at_ms: 50,
        }];
        let ts = upsert_agent_requirement(
            &mut same_ms_list,
            &mut same_ms_tombstones,
            &json!({ "title": "Keep", "status": "active" }),
            "req",
            50,
        )
        .unwrap();
        assert_eq!(ts, 51);
        assert!(same_ms_tombstones.is_empty());

        // Session tombstone persists and clears on live re-add via apply_agent_update.
        let mut sess = legacy_sess;
        record_requirement_tombstone(&mut sess.requirement_tombstones, "sr1", "Session Keep", 60);
        sess.requirements.clear();
        save_session_state(&config_path, &sess).unwrap();

        apply_agent_update(
            &config_path,
            &json!({
                "scope": "session",
                "session_id": "s1",
                "cwd": cwd,
                "requirements": [{ "title": "Session Keep", "detail": "back", "status": "active" }]
            }),
        )
        .unwrap();
        let sess_after = load_session_state(&config_path, "s1", &cwd);
        assert!(sess_after.requirement_tombstones.is_empty());
        assert_eq!(sess_after.requirements.len(), 1);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn storage_is_isolated_per_project_and_never_touches_repo() {
        let root = temp_dir("isolation");
        let config_path = root.join("config.json");
        let repo_a = root.join("repo-a");
        let repo_b = root.join("repo-b");
        fs::create_dir_all(&repo_a).unwrap();
        fs::create_dir_all(&repo_b).unwrap();

        let cwd_a = repo_a.to_string_lossy().into_owned();
        let cwd_b = repo_b.to_string_lossy().into_owned();
        assert_ne!(project_hash(&cwd_a), project_hash(&cwd_b));
        assert_eq!(project_hash(&cwd_a).len(), 16);
        assert_eq!(
            project_hash(&format!("{cwd_a}/")),
            project_hash(&cwd_a.replace('\\', "/"))
        );

        let mut st_a = load_project_state(&config_path, &cwd_a);
        st_a.user_requirements.push(UserRequirement {
            id: "r1".into(),
            title: "实现 Lumen".into(),
            detail: "隔离存储".into(),
            status: "active".into(),
            updated_at_ms: 1,
        });
        save_project_state(&config_path, &st_a).unwrap();

        let mut st_b = load_project_state(&config_path, &cwd_b);
        st_b.project_status.branch = "dev".into();
        save_project_state(&config_path, &st_b).unwrap();

        assert_eq!(
            load_project_state(&config_path, &cwd_a)
                .user_requirements
                .len(),
            1
        );
        assert!(load_project_state(&config_path, &cwd_b)
            .user_requirements
            .is_empty());
        assert_eq!(
            load_project_state(&config_path, &cwd_b)
                .project_status
                .branch,
            "dev"
        );
        assert_eq!(fs::read_dir(&repo_a).unwrap().count(), 0);
        assert_eq!(fs::read_dir(&repo_b).unwrap().count(), 0);

        let listed = list_projects_summary(&config_path);
        assert_eq!(listed.len(), 2);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn trail_capping_and_sanitization_work() {
        let root = temp_dir("trail");
        let config_path = root.join("config.json");
        let cwd = root.join("proj").to_string_lossy().into_owned();

        for i in 0..15 {
            record_trail_event_capped(
                &config_path,
                &cwd,
                "edit",
                "codex",
                &format!("变更 {i}"),
                "细节",
                vec!["src\\main.rs".into(), "src/main.rs".into()],
                10,
            )
            .unwrap();
        }
        let state = load_project_state(&config_path, &cwd);
        assert_eq!(state.work_trail.len(), 10);
        assert_eq!(state.work_trail[0].title, "变更 14");
        assert_eq!(state.work_trail[9].title, "变更 5");
        assert_eq!(state.work_trail[0].files, vec!["src/main.rs".to_string()]);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn requirements_arch_cache_and_prompt_formatting() {
        let root = temp_dir("prompt");
        let config_path = root.join("config.json");
        let repo = root.join("app");
        fs::create_dir_all(&repo).unwrap();
        let cwd = repo.to_string_lossy().into_owned();

        // Non-git directory fallback should succeed cleanly.
        let refreshed = refresh_git_status(&config_path, &cwd).unwrap();
        assert!(refreshed.project_status.branch.is_empty());

        let mut state = load_project_state(&config_path, &cwd);
        state.project_status.branch = "feat/lumen".into();
        state.project_status.dirty_files = vec!["M src/lumen.rs".into()];
        state.project_status.recent_commits = vec!["abc1234 feat: add lumen".into()];
        state.user_requirements = vec![
            UserRequirement {
                id: "1".into(),
                title: "完成状态系统".into(),
                detail: "包含三大维度".into(),
                status: "active".into(),
                updated_at_ms: 10,
            },
            UserRequirement {
                id: "2".into(),
                title: "旧任务".into(),
                detail: "已经完成".into(),
                status: "done".into(),
                updated_at_ms: 5,
            },
        ];
        refresh_auto_summary(&mut state);
        save_project_state(&config_path, &state).unwrap();

        record_trail_event(
            &config_path,
            &cwd,
            "galaxia",
            "stella",
            "派发子任务",
            "并行构建前后端",
            vec!["src-tauri/src/plugins/lumen.rs".into()],
        )
        .unwrap();

        let prompt = format_prompt_context(&config_path, &cwd, 320);
        assert!(prompt.starts_with("<lumen_state cwd="));
        assert!(prompt.ends_with("</lumen_state>"));
        assert!(prompt.chars().count() <= 320);
        assert!(prompt.contains("feat/lumen"));
        assert!(prompt.contains("完成状态系统"));

        save_arch_cache(&config_path, &cwd, json!({ "nodes": 4 })).unwrap();
        let cached = load_project_state(&config_path, &cwd).arch_cache.unwrap();
        assert_eq!(cached["dirty"], false);
        assert_eq!(cached["nodes"], 4);

        mark_arch_dirty(&config_path, &cwd);
        let dirty = load_project_state(&config_path, &cwd).arch_cache.unwrap();
        assert_eq!(dirty["dirty"], true);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn session_storage_isolation_and_path_safety() {
        let root = temp_dir("session-isolation");
        let config_path = root.join("config.json");

        // Simple IDs stay readable; special characters get sanitized + hashed to avoid collisions.
        assert_eq!(safe_session_id("chat-123"), "chat-123");
        assert_eq!(safe_session_id("   "), "");
        let a_colon = safe_session_id("past:abc/def");
        let a_under = safe_session_id("past_abc_def");
        assert_ne!(a_colon, a_under);
        assert!(!a_colon.contains(':'));
        assert!(!a_colon.contains('/'));
        assert!(!a_colon.contains(".."));
        let traversal = safe_session_id("../../etc/passwd");
        assert!(!traversal.contains('/'));
        assert!(!traversal.contains(".."));
        let reserved = safe_session_id("CON");
        assert_ne!(reserved.to_ascii_uppercase(), "CON");

        let p_a = session_file_path(&config_path, "past:abc/def").unwrap();
        assert!(p_a.starts_with(root.join("lumen").join("sessions")));

        let mut s1 = load_session_state(&config_path, "chat-1", "d:/repo-a");
        s1.goal = "实现会话级 Lumen".into();
        s1.summary = "已完成后端结构".into();
        s1.requirements.push(UserRequirement {
            id: "sr-1".into(),
            title: "隔离存储".into(),
            detail: "按 session_id 存储".into(),
            status: "active".into(),
            updated_at_ms: 10,
        });
        save_session_state(&config_path, &s1).unwrap();

        let mut s2 = load_session_state(&config_path, "past:abc/def", "d:/repo-a");
        s2.goal = "另一个会话".into();
        save_session_state(&config_path, &s2).unwrap();

        // Project-level summary must ignore the sessions/ subdirectory.
        assert!(list_projects_summary(&config_path).is_empty());

        let loaded1 = load_session_state(&config_path, "chat-1", "");
        let loaded2 = load_session_state(&config_path, "past:abc/def", "");
        assert_eq!(loaded1.goal, "实现会话级 Lumen");
        assert_eq!(loaded1.requirements.len(), 1);
        assert_eq!(loaded2.goal, "另一个会话");
        assert!(loaded2.requirements.is_empty());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn session_goal_requirements_and_trail_crud() {
        let root = temp_dir("session-crud");
        let config_path = root.join("config.json");
        let session_id = "chat-crud-1";
        let cwd = "d:/code/panel";

        // Update goal & summary
        let mut s = load_session_state(&config_path, session_id, cwd);
        s.goal = "修复顶栏布局".into();
        s.summary = "添加 Lumen 胶囊".into();
        s.updated_at_ms = 100;
        save_session_state(&config_path, &s).unwrap();

        // Add, toggle, and delete requirements
        s.requirements.insert(
            0,
            UserRequirement {
                id: "r1".into(),
                title: "胶囊弹出卡片".into(),
                detail: "支持 Esc 关闭".into(),
                status: "active".into(),
                updated_at_ms: 101,
            },
        );
        s.requirements.insert(
            0,
            UserRequirement {
                id: "r2".into(),
                title: "主题适配".into(),
                detail: "深浅色可读".into(),
                status: "done".into(),
                updated_at_ms: 102,
            },
        );
        save_session_state(&config_path, &s).unwrap();

        let payload = session_state_payload(&load_session_state(&config_path, session_id, cwd));
        assert_eq!(payload["goal"], "修复顶栏布局");
        assert_eq!(payload["summary"], "添加 Lumen 胶囊");
        assert_eq!(payload["stats"]["active_requirements"], 1);
        assert_eq!(payload["stats"]["done_requirements"], 1);

        // Append trail and files, then clear trail
        let mut s = load_session_state(&config_path, session_id, cwd);
        let cleaned = sanitize_files(vec!["src\\scripts\\views\\herdr.js".into(), "src/scripts/views/herdr.js".into()]);
        s.trail.insert(
            0,
            WorkTrailEvent {
                id: "t1".into(),
                kind: "edit".into(),
                actor: "user".into(),
                title: "更新顶栏".into(),
                detail: "".into(),
                files: cleaned.clone(),
                at_ms: 200,
            },
        );
        s.files = cleaned;
        save_session_state(&config_path, &s).unwrap();

        let loaded = load_session_state(&config_path, session_id, cwd);
        assert_eq!(loaded.trail.len(), 1);
        assert_eq!(loaded.files, vec!["src/scripts/views/herdr.js".to_string()]);

        let mut cleared = loaded;
        cleared.trail.clear();
        cleared.requirements.retain(|r| r.id != "r1");
        save_session_state(&config_path, &cleared).unwrap();

        let final_state = load_session_state(&config_path, session_id, cwd);
        assert!(final_state.trail.is_empty());
        assert_eq!(final_state.requirements.len(), 1);
        assert_eq!(final_state.requirements[0].id, "r2");

        let _ = fs::remove_dir_all(&root);
    }
}
