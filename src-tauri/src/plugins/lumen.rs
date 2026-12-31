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

pub(crate) mod aureole;

pub const PLUGIN_ID: &str = "lumen";
pub const EVENT_UPDATED: &str = "lumen-updated";

const DEFAULT_MAX_TRAIL_ITEMS: usize = 120;
const DEFAULT_MAX_PROMPT_CHARS: usize = 1500;
const DEFAULT_AUREOLE_COMPACTION_PERCENT: usize = 60;
const MAX_DIRTY_FILES: usize = 60;
const MAX_RECENT_COMMITS: usize = 5;
const MAX_COMMIT_TRAIL_ITEMS: usize = 30;
const MAX_TRAIL_FILES: usize = 24;
const MAX_REQUIREMENT_TOMBSTONES: usize = 200;
const MAX_ACTIVE_WORK_IDENTIFIERS: usize = 12;
const MAX_IDENTIFIER_CHARS: usize = 80;
const MAX_GIT_OUTPUT_BYTES: usize = 256 * 1024;
const GIT_TIMEOUT_MS: u64 = 4_000;
const BACKGROUND_POLL_SECS: u64 = 30;
const SESSION_SUMMARY_MAX_STORE_CHARS: usize = 3_200;
const SESSION_SUMMARY_SECTION_MAX_CHARS: usize = 640;
const SESSION_SUMMARY_PREV_MAX_CHARS: usize = 3_600;
const SESSION_SUMMARY_NEW_BUDGET_CHARS: usize = 24_000;
const SESSION_SUMMARY_TURN_MAX_CHARS: usize = 1_200;
const SESSION_SUMMARY_TAIL_TURNS: usize = 8;
const AUTO_SESSION_SUMMARY_MIN_NEW_CHARS: usize = 12_000;
const AUTO_SESSION_SUMMARY_MIN_NEW_TURNS: usize = 12;

static NEXT_SEQ: AtomicU64 = AtomicU64::new(0);
// Desktop and Aureole may update the same checkpoint from different processes.
fn io_lock(config_path: &Path) -> Result<fs::File, String> {
    let dir = config_path.parent().ok_or("无效的 Lumen 配置目录")?.join("lumen");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let file = fs::OpenOptions::new().read(true).write(true).create(true).truncate(false)
        .open(dir.join(".io.lock")).map_err(|e| e.to_string())?;
    file.lock().map_err(|e| e.to_string())?;
    Ok(file)
}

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

fn default_aureole_compaction_percent() -> usize { DEFAULT_AUREOLE_COMPACTION_PERCENT }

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
    #[serde(default = "default_aureole_compaction_percent")]
    pub aster_compaction_percent: usize,
    #[serde(default = "default_fill_mode")]
    pub fill_mode: String,
    #[serde(default)]
    pub synthesis_model: String,
    pub synthesis_provider: String,
    pub synthesis_cli_path: String,
    pub synthesis_cli_model: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            auto_track_git: true,
            auto_extract_requirements: true,
            max_trail_items: DEFAULT_MAX_TRAIL_ITEMS,
            max_prompt_chars: DEFAULT_MAX_PROMPT_CHARS,
            aster_compaction_percent: DEFAULT_AUREOLE_COMPACTION_PERCENT,
            fill_mode: default_fill_mode(),
            synthesis_model: String::new(),
            synthesis_provider: super::cli_synthesis::DEFAULT_PROVIDER.into(),
            synthesis_cli_path: String::new(),
            synthesis_cli_model: String::new(),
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

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct ActiveWork {
    pub next_action: String,
    pub waiting_on: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub key_identifiers: Vec<String>,
}

impl ActiveWork {
    pub fn is_empty(&self) -> bool {
        self.next_action.trim().is_empty()
            && self.waiting_on.trim().is_empty()
            && self.key_identifiers.is_empty()
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct LumenState {
    pub cwd: String,
    pub project_status: ProjectStatus,
    pub user_requirements: Vec<UserRequirement>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub requirement_tombstones: Vec<RequirementTombstone>,
    #[serde(default, skip_serializing_if = "ActiveWork::is_empty")]
    pub active_work: ActiveWork,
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
    #[serde(default)]
    pub manual_summary: bool,
    #[serde(default)]
    pub summarized_turns: usize,
    pub requirements: Vec<UserRequirement>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub requirement_tombstones: Vec<RequirementTombstone>,
    #[serde(default, skip_serializing_if = "ActiveWork::is_empty")]
    pub active_work: ActiveWork,
    pub trail: Vec<WorkTrailEvent>,
    pub files: Vec<String>,
    /// Runtime evidence maintained by the Aureole turn, not a model summary.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aster_checkpoint: Option<aureole::Checkpoint>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) aureole_prompt: Option<aureole::PromptSnapshot>,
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
        "aster_compaction_percent": c.aster_compaction_percent,
        "fill_mode": normalize_fill_mode(&c.fill_mode).unwrap_or_else(|_| default_fill_mode()),
        "synthesis_model": c.synthesis_model,
        "synthesis_provider": c.synthesis_provider,
        "synthesis_cli_path": c.synthesis_cli_path,
        "synthesis_cli_model": c.synthesis_cli_model,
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
            "aster_compaction_percent" => {
                let n=value.as_u64().filter(|n| (10..=95).contains(n))
                    .ok_or("Aureole 自动压缩触发比例应为 10 至 95 的整数百分比")?;
                next.aster_compaction_percent=n as usize;
            }
            "fill_mode" => {
                let raw = value
                    .as_str()
                    .ok_or_else(|| "填充模式应为 agent、model 或 both".to_string())?;
                next.fill_mode = normalize_fill_mode(raw)?;
            }
            "synthesis_provider" => next.synthesis_provider = super::cli_synthesis::normalize_provider(value)?,
            "synthesis_cli_path" => next.synthesis_cli_path = super::cli_synthesis::parse_text(value, 4096)?,
            "synthesis_cli_model" => next.synthesis_cli_model = super::cli_synthesis::parse_text(value, 200)?,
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
        "commit" => "commit",
        "session" => "session",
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
    let _guard = io_lock(config_path).ok();
    load_project_state_unlocked(config_path, cwd)
}

/// Persist Lumen state into `<config_dir>/lumen/<hash16>.json`.
pub fn save_project_state(config_path: &Path, state: &LumenState) -> Result<(), String> {
    let _guard = io_lock(config_path)?;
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
    let _guard = io_lock(config_path).ok();
    load_session_state_unlocked(config_path, session_id, cwd)
}

/// Persist session-level Lumen state into `<config_dir>/lumen/sessions/<safe_session_id>.json`.
pub fn save_session_state(
    config_path: &Path,
    state: &SessionLumenState,
) -> Result<(), String> {
    let _guard = io_lock(config_path)?;
    let mut merged = state.clone();
    let latest = load_session_state_unlocked(config_path, &state.session_id, &state.cwd);
    // Public writers of manual/auto Lumen state may have loaded an older copy.
    if latest.aster_checkpoint.is_some() {
        if latest.aster_checkpoint != merged.aster_checkpoint {
            for path in latest.files {
                if !merged.files.contains(&path) {merged.files.push(path);}
            }
        }
        merged.aster_checkpoint = latest.aster_checkpoint;
        merged.aureole_prompt = latest.aureole_prompt;
    }
    save_session_state_unlocked(config_path, &merged)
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

#[derive(Debug, Clone, PartialEq, Eq)]
struct GitCommitInfo {
    full_hash: String,
    short_hash: String,
    at_ms: u64,
    author: String,
    subject: String,
}

fn parse_git_commit_log(raw: &str) -> Vec<GitCommitInfo> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for line in raw.lines() {
        let trimmed = line.trim_end_matches('\r');
        if trimmed.trim().is_empty() {
            continue;
        }
        let mut parts = trimmed.split('\x1f');
        let Some(full_hash) = parts.next().map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        let Some(short_hash) = parts.next().map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        let ts_secs: u64 = parts
            .next()
            .map(str::trim)
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        let author = parts.next().map(str::trim).unwrap_or("git");
        let subject = parts.next().map(str::trim).unwrap_or("");
        if !seen.insert(short_hash.to_ascii_lowercase()) {
            continue;
        }
        out.push(GitCommitInfo {
            full_hash: full_hash.to_string(),
            short_hash: short_hash.to_string(),
            at_ms: ts_secs.saturating_mul(1000),
            author: if author.is_empty() {
                "git".to_string()
            } else {
                author.to_string()
            },
            subject: if subject.is_empty() {
                short_hash.to_string()
            } else {
                subject.to_string()
            },
        });
    }
    out
}

fn commit_to_trail_event(c: &GitCommitInfo) -> WorkTrailEvent {
    WorkTrailEvent {
        id: format!("commit:{}", c.short_hash),
        kind: "commit".to_string(),
        actor: c.author.clone(),
        title: c.subject.clone(),
        detail: c.short_hash.clone(),
        files: Vec::new(),
        at_ms: c.at_ms,
    }
}

fn sort_and_cap_trail(trail: &mut Vec<WorkTrailEvent>, max_items: usize) {
    trail.sort_by(|a, b| b.at_ms.cmp(&a.at_ms).then_with(|| a.id.cmp(&b.id)));
    trail.truncate(max_items.clamp(10, 500));
}

fn sync_commit_trails(
    trail: &mut Vec<WorkTrailEvent>,
    commits: Vec<WorkTrailEvent>,
    max_items: usize,
) {
    let mut by_id: std::collections::HashMap<String, WorkTrailEvent> =
        std::collections::HashMap::with_capacity(trail.len() + commits.len());
    for ev in trail.drain(..) {
        by_id.insert(ev.id.clone(), ev);
    }
    for commit in commits {
        by_id.insert(commit.id.clone(), commit);
    }
    *trail = by_id.into_values().collect();
    sort_and_cap_trail(trail, max_items);
}

fn build_session_summary_trail_event(
    session_id: &str,
    agent: &str,
    session: &SessionLumenState,
) -> Option<WorkTrailEvent> {
    let sid = session_id.trim();
    if sid.is_empty() {
        return None;
    }
    let summary = session.summary.trim();
    let goal = session.goal.trim();
    let long_summary = summary.contains('\n') || summary.chars().count() > 80;
    let title = if !summary.is_empty() && !long_summary {
        summary.to_string()
    } else if !goal.is_empty() {
        truncate_chars(goal, 80)
    } else if !summary.is_empty() {
        let first_line = summary
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .unwrap_or(summary);
        truncate_chars(first_line.trim_start_matches('#').trim(), 60)
    } else {
        return None;
    };
    let detail = if !summary.is_empty() && !goal.is_empty() && goal != summary {
        goal.to_string()
    } else {
        String::new()
    };
    let actor = {
        let a = agent.trim();
        if !a.is_empty() {
            a.to_string()
        } else {
            session
                .trail
                .iter()
                .map(|t| t.actor.trim())
                .find(|a| !a.is_empty() && *a != "user")
                .unwrap_or("session")
                .to_string()
        }
    };
    Some(WorkTrailEvent {
        id: format!("session:{sid}"),
        kind: "session".to_string(),
        actor,
        title,
        detail,
        files: session.files.iter().take(MAX_TRAIL_FILES).cloned().collect(),
        at_ms: if session.updated_at_ms > 0 {
            session.updated_at_ms
        } else {
            now_ms()
        },
    })
}

fn upsert_session_summary_trail_unlocked(
    config_path: &Path,
    cwd: &str,
    session_id: &str,
    agent: &str,
    session: &SessionLumenState,
    max_items: usize,
) -> Result<Option<LumenState>, String> {
    let trimmed_cwd = cwd.trim();
    if trimmed_cwd.is_empty() {
        return Ok(None);
    }
    let Some(ev) = build_session_summary_trail_event(session_id, agent, session) else {
        return Ok(None);
    };
    let mut state = load_project_state_unlocked(config_path, trimmed_cwd);
    state.cwd = trimmed_cwd.to_string();
    let id = ev.id.clone();
    state.work_trail.retain(|item| item.id != id);
    let ts = ev.at_ms;
    state.work_trail.push(ev);
    sort_and_cap_trail(&mut state.work_trail, max_items);
    state.updated_at_ms = state.updated_at_ms.max(ts);
    save_project_state_unlocked(config_path, &state)?;
    Ok(Some(state))
}

fn upsert_session_summary_trail(
    config_path: &Path,
    cwd: &str,
    session_id: &str,
    agent: &str,
    session: &SessionLumenState,
    max_items: usize,
) -> Result<Option<LumenState>, String> {
    let _guard = io_lock(config_path)?;
    upsert_session_summary_trail_unlocked(config_path, cwd, session_id, agent, session, max_items)
}

fn collect_session_summary_trails(config_path: &Path, cwd: &str) -> Vec<WorkTrailEvent> {
    let norm_cwd = normalize_cwd(cwd);
    if norm_cwd.is_empty() {
        return Vec::new();
    }
    let Some(dir) = sessions_dir(config_path) else {
        return Vec::new();
    };
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()) != Some("json") {
            continue;
        }
        let Ok(bytes) = fs::read(&path) else {
            continue;
        };
        let Ok(session) = serde_json::from_slice::<SessionLumenState>(&bytes) else {
            continue;
        };
        if session.cwd.trim().is_empty() || normalize_cwd(&session.cwd) != norm_cwd {
            continue;
        }
        if let Some(ev) = build_session_summary_trail_event(&session.session_id, "", &session) {
            out.push(ev);
        }
    }
    out
}

fn stitch_project_work_trail(
    config_path: &Path,
    state: &LumenState,
    max_items: usize,
) -> Vec<WorkTrailEvent> {
    let mut by_id: std::collections::HashMap<String, WorkTrailEvent> =
        std::collections::HashMap::with_capacity(state.work_trail.len());
    for ev in &state.work_trail {
        by_id.insert(ev.id.clone(), ev.clone());
    }
    for sess_ev in collect_session_summary_trails(config_path, &state.cwd) {
        match by_id.get(&sess_ev.id) {
            Some(existing)
                if existing.at_ms > sess_ev.at_ms
                    || (existing.at_ms == sess_ev.at_ms
                        && existing.actor != "session"
                        && sess_ev.actor == "session") => {}
            _ => {
                by_id.insert(sess_ev.id.clone(), sess_ev);
            }
        }
    }
    let mut stitched: Vec<WorkTrailEvent> = by_id.into_values().collect();
    sort_and_cap_trail(&mut stitched, max_items);
    stitched
}

struct GitSnapshot {
    is_git: bool,
    branch: String,
    dirty_files: Vec<String>,
    recent_commits: Vec<String>,
    commit_trails: Vec<WorkTrailEvent>,
}

fn collect_git_snapshot(cwd: &str) -> GitSnapshot {
    let timeout = Duration::from_millis(GIT_TIMEOUT_MS);
    let branch = run_git_with_timeout(cwd, &["rev-parse", "--abbrev-ref", "HEAD"], timeout)
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    if branch.is_empty() {
        return GitSnapshot {
            is_git: false,
            branch: String::new(),
            dirty_files: Vec::new(),
            recent_commits: Vec::new(),
            commit_trails: Vec::new(),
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
    let formatted_log = run_git_with_timeout(
        cwd,
        &[
            "log",
            "-n",
            "30",
            "--format=%H%x1f%h%x1f%ct%x1f%an%x1f%s",
        ],
        timeout,
    )
    .unwrap_or_default();
    let parsed_commits = parse_git_commit_log(&formatted_log);
    let commit_trails: Vec<WorkTrailEvent> = parsed_commits
        .iter()
        .take(MAX_COMMIT_TRAIL_ITEMS)
        .map(commit_to_trail_event)
        .collect();
    let recent_commits = if !parsed_commits.is_empty() {
        parsed_commits
            .iter()
            .take(MAX_RECENT_COMMITS)
            .map(|c| format!("{} {}", c.short_hash, c.subject))
            .collect()
    } else {
        run_git_with_timeout(cwd, &["log", "-n", "5", "--oneline"], timeout)
            .map(|s| {
                s.lines()
                    .map(str::trim)
                    .filter(|line| !line.is_empty())
                    .take(MAX_RECENT_COMMITS)
                    .map(str::to_string)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
    };
    GitSnapshot {
        is_git: true,
        branch,
        dirty_files,
        recent_commits,
        commit_trails,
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

    let _guard = io_lock(config_path)?;
    let mut state = load_project_state_unlocked(config_path, trimmed);
    state.cwd = trimmed.to_string();
    state.project_status.branch = snapshot.branch;
    state.project_status.dirty_files = snapshot.dirty_files;
    state.project_status.recent_commits = snapshot.recent_commits;
    if snapshot.is_git && !snapshot.commit_trails.is_empty() {
        sync_commit_trails(
            &mut state.work_trail,
            snapshot.commit_trails,
            DEFAULT_MAX_TRAIL_ITEMS,
        );
    }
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

    let _guard = io_lock(config_path)?;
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

fn is_blank_anchor(raw: &str) -> bool {
    let lower = raw.trim().to_ascii_lowercase();
    lower.is_empty()
        || matches!(
            lower.as_str(),
            "none" | "n/a" | "na" | "nil" | "null" | "-" | "无" | "暂无" | "没有"
        )
}

fn normalize_anchor_text(raw: &str) -> String {
    let trimmed = raw.trim().replace('\n', " ");
    let collapsed = trimmed.split_whitespace().collect::<Vec<_>>().join(" ");
    if is_blank_anchor(&collapsed) {
        String::new()
    } else {
        collapsed
    }
}

fn strip_token_punctuation(raw: &str) -> &str {
    raw.trim_matches(|c: char| {
        matches!(
            c,
            '`' | '\'' | '"' | '(' | ')' | '[' | ']' | '<' | '>' | '{' | '}' | ',' | ';' | '.'
                | '!' | '?' | '，' | '。' | '；' | '：' | '、' | '）' | '（' | '】' | '【'
        )
    })
    .trim_end_matches(':')
}

fn sanitize_identifier(raw: &str) -> Option<String> {
    let stripped = strip_token_punctuation(raw).trim();
    if stripped.is_empty() || is_blank_anchor(stripped) {
        return None;
    }
    if stripped.chars().any(char::is_whitespace) {
        return None;
    }
    let normalized = if stripped.contains('\\') {
        stripped.replace('\\', "/")
    } else {
        stripped.to_string()
    };
    if normalized.chars().count() > MAX_IDENTIFIER_CHARS {
        return None;
    }
    if !normalized.chars().any(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    Some(normalized)
}

fn push_unique_identifier(
    out: &mut Vec<String>,
    seen: &mut std::collections::HashSet<String>,
    raw: &str,
) {
    if out.len() >= MAX_ACTIVE_WORK_IDENTIFIERS {
        return;
    }
    if let Some(id) = sanitize_identifier(raw) {
        let key = id.to_ascii_lowercase();
        if seen.insert(key) {
            out.push(id);
        }
    }
}

fn is_valid_branch_token(raw: &str) -> bool {
    let s = strip_token_punctuation(raw);
    !s.is_empty()
        && s.len() <= MAX_IDENTIFIER_CHARS
        && s.bytes()
            .next()
            .is_some_and(|b| b.is_ascii_alphanumeric())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'/' | b'-'))
}

fn is_hex_sha(s: &str, require_mixed: bool) -> bool {
    if !(7..=40).contains(&s.len()) || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return false;
    }
    if !require_mixed {
        return true;
    }
    let has_digit = s.bytes().any(|b| b.is_ascii_digit());
    let has_alpha = s.bytes().any(|b| b.is_ascii_alphabetic());
    has_digit && has_alpha
}

fn is_build_timestamp(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 12 || !b.iter().all(u8::is_ascii_digit) {
        return false;
    }
    if !s.starts_with("20") {
        return false;
    }
    let month: u8 = s[4..6].parse().unwrap_or(0);
    let day: u8 = s[6..8].parse().unwrap_or(0);
    let hour: u8 = s[8..10].parse().unwrap_or(99);
    let min: u8 = s[10..12].parse().unwrap_or(99);
    (1..=12).contains(&month) && (1..=31).contains(&day) && hour <= 23 && min <= 59
}

fn is_semver_token(s: &str) -> bool {
    let body = s.strip_prefix('v').or_else(|| s.strip_prefix('V')).unwrap_or(s);
    let core = body.split('-').next().unwrap_or(body);
    let mut parts = core.split('.');
    let (Some(a), Some(b), Some(c), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return false;
    };
    !a.is_empty()
        && !b.is_empty()
        && !c.is_empty()
        && a.bytes().all(|ch| ch.is_ascii_digit())
        && b.bytes().all(|ch| ch.is_ascii_digit())
        && c.bytes().all(|ch| ch.is_ascii_digit())
}

fn is_known_file_extension(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    const EXTS: &[&str] = &[
        ".rs", ".js", ".ts", ".tsx", ".jsx", ".mjs", ".cjs", ".json", ".toml", ".css", ".html",
        ".md", ".yml", ".yaml", ".sh", ".bat", ".cmd", ".ps1", ".py", ".go", ".sql", ".lock",
        ".svg", ".txt", ".xml", ".ini", ".cfg",
    ];
    EXTS.iter().any(|ext| lower.ends_with(ext))
}

fn is_likely_path_or_branch(s: &str) -> bool {
    if !s.is_ascii() || s.len() > MAX_IDENTIFIER_CHARS {
        return false;
    }
    if s.starts_with("http://")
        || s.starts_with("https://")
        || s.starts_with("file://")
        || s.starts_with("//")
    {
        return false;
    }
    if !s
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'/' | b'-' | b'+'))
    {
        return false;
    }
    if is_known_file_extension(s) {
        return s.bytes().any(|b| b.is_ascii_alphanumeric());
    }
    if !s.contains('/') || s.ends_with('/') {
        return false;
    }
    let lower = s.to_ascii_lowercase();
    const PREFIXES: &[&str] = &[
        "feat/",
        "feature/",
        "fix/",
        "bugfix/",
        "chore/",
        "refactor/",
        "hotfix/",
        "release/",
        "codex/",
        "src/",
        "src-tauri/",
        "docs/",
        "tests/",
        "test/",
        "scripts/",
        "electron/",
        "server-go/",
        "assets/",
        "plugins/",
        "commands/",
        "./",
    ];
    PREFIXES.iter().any(|p| lower.starts_with(p))
}

fn extract_dirty_file_path(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let after_rename = trimmed
        .split_once(" -> ")
        .map(|(_, right)| right.trim())
        .unwrap_or(trimmed);
    let candidate = if let Some((prefix, rest)) = after_rename.split_once(char::is_whitespace) {
        if (1..=2).contains(&prefix.len())
            && prefix
                .bytes()
                .all(|b| matches!(b, b'M' | b'A' | b'D' | b'R' | b'C' | b'U' | b'?' | b'!'))
        {
            rest.trim()
        } else {
            after_rename
        }
    } else {
        after_rename
    };
    sanitize_identifier(candidate)
}

fn extract_commit_sha(line: &str) -> Option<String> {
    let first = strip_token_punctuation(line.split_whitespace().next()?);
    if is_hex_sha(first, false) {
        Some(first.to_ascii_lowercase())
    } else {
        None
    }
}

fn extract_leading_digits(raw: &str) -> Option<&str> {
    let s = raw.trim_start_matches('#');
    let end = s
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(s.len());
    if end > 0 {
        Some(&s[..end])
    } else {
        None
    }
}

fn extract_identifiers_from_text(
    text: &str,
    out: &mut Vec<String>,
    seen: &mut std::collections::HashSet<String>,
) {
    if text.trim().is_empty() || out.len() >= MAX_ACTIVE_WORK_IDENTIFIERS {
        return;
    }

    // 1. GitHub Actions CI run IDs inside URLs or paths (actions/runs/<digits>).
    let mut rest = text;
    while let Some(pos) = rest.find("actions/runs/") {
        let after = &rest[pos + "actions/runs/".len()..];
        if let Some(digits) = extract_leading_digits(after) {
            if digits.len() >= 6 {
                push_unique_identifier(out, seen, &format!("run:{digits}"));
            }
        }
        rest = after;
    }

    // 2. Token-by-token scan for labeled IDs and concrete hard-fact tokens.
    let tokens: Vec<&str> = text.split_whitespace().collect();
    let mut i = 0;
    while i < tokens.len() && out.len() < MAX_ACTIVE_WORK_IDENTIFIERS {
        let raw_tok = tokens[i];
        let tok = strip_token_punctuation(raw_tok);
        let lower = tok.to_ascii_lowercase();

        // Labeled PR / Issue / Build / CI run / Branch / Commit.
        if matches!(lower.as_str(), "pr" | "pull") {
            if let Some(next) = tokens.get(i + 1) {
                let next_clean = strip_token_punctuation(next);
                if let Some(digits) = extract_leading_digits(next_clean) {
                    if (1..=7).contains(&digits.len())
                        && (next_clean.starts_with('#') || digits.len() == next_clean.len())
                    {
                        push_unique_identifier(out, seen, &format!("PR#{digits}"));
                        i += 2;
                        continue;
                    }
                }
            }
        }
        if let Some(num_part) = lower
            .strip_prefix("pr#")
            .or_else(|| lower.strip_prefix("pr:"))
        {
            if let Some(digits) = extract_leading_digits(num_part) {
                if (1..=7).contains(&digits.len()) && digits.len() == num_part.len() {
                    push_unique_identifier(out, seen, &format!("PR#{digits}"));
                    i += 1;
                    continue;
                }
            }
        }
        if lower == "issue" {
            if let Some(next) = tokens.get(i + 1) {
                let next_clean = strip_token_punctuation(next);
                if let Some(digits) = extract_leading_digits(next_clean) {
                    if (1..=7).contains(&digits.len())
                        && (next_clean.starts_with('#') || digits.len() == next_clean.len())
                    {
                        push_unique_identifier(out, seen, &format!("issue#{digits}"));
                        i += 2;
                        continue;
                    }
                }
            }
        }
        if let Some(num_part) = lower
            .strip_prefix("issue#")
            .or_else(|| lower.strip_prefix("issue:"))
        {
            if let Some(digits) = extract_leading_digits(num_part) {
                if (1..=7).contains(&digits.len()) && digits.len() == num_part.len() {
                    push_unique_identifier(out, seen, &format!("issue#{digits}"));
                    i += 1;
                    continue;
                }
            }
        }
        if matches!(lower.as_str(), "run" | "run_id" | "run-id") {
            if let Some(next) = tokens.get(i + 1) {
                let next_clean = strip_token_punctuation(next);
                if let Some(digits) = extract_leading_digits(next_clean) {
                    if digits.len() >= 6 && digits.len() == next_clean.len() {
                        push_unique_identifier(out, seen, &format!("run:{digits}"));
                        i += 2;
                        continue;
                    }
                }
            }
        }
        if let Some(num_part) = lower
            .strip_prefix("run:")
            .or_else(|| lower.strip_prefix("run_id:"))
            .or_else(|| lower.strip_prefix("run="))
        {
            if let Some(digits) = extract_leading_digits(num_part) {
                if digits.len() >= 6 && digits.len() == num_part.len() {
                    push_unique_identifier(out, seen, &format!("run:{digits}"));
                    i += 1;
                    continue;
                }
            }
        }
        if lower == "build" {
            if let Some(next) = tokens.get(i + 1) {
                let next_clean = strip_token_punctuation(next);
                if is_build_timestamp(next_clean) {
                    push_unique_identifier(out, seen, next_clean);
                    i += 2;
                    continue;
                }
                if let Some(digits) = extract_leading_digits(next_clean) {
                    if digits.len() >= 4 && digits.len() == next_clean.len() {
                        push_unique_identifier(out, seen, &format!("build:{digits}"));
                        i += 2;
                        continue;
                    }
                }
            }
        }
        if let Some(num_part) = lower
            .strip_prefix("build:")
            .or_else(|| lower.strip_prefix("build#"))
        {
            if let Some(digits) = extract_leading_digits(num_part) {
                if digits.len() >= 4 && digits.len() == num_part.len() {
                    push_unique_identifier(out, seen, &format!("build:{digits}"));
                    i += 1;
                    continue;
                }
            }
        }
        if lower == "branch" {
            if let Some(next) = tokens.get(i + 1) {
                let next_clean = strip_token_punctuation(next);
                if is_valid_branch_token(next_clean) {
                    push_unique_identifier(out, seen, next_clean);
                    i += 2;
                    continue;
                }
            }
        }
        if let Some(br_part) = tok
            .strip_prefix("branch:")
            .or_else(|| tok.strip_prefix("Branch:"))
        {
            if is_valid_branch_token(br_part) {
                push_unique_identifier(out, seen, br_part);
                i += 1;
                continue;
            }
        }
        if matches!(lower.as_str(), "commit" | "committed" | "pushed" | "merged") {
            if let Some(next) = tokens.get(i + 1) {
                let next_clean = strip_token_punctuation(next);
                if is_hex_sha(next_clean, false) {
                    push_unique_identifier(out, seen, &next_clean.to_ascii_lowercase());
                    i += 2;
                    continue;
                }
            }
        }

        // Standalone concrete tokens (never prose).
        let normalized_tok = if tok.contains('\\') {
            tok.replace('\\', "/")
        } else {
            tok.to_string()
        };
        if is_build_timestamp(&normalized_tok) {
            push_unique_identifier(out, seen, &normalized_tok);
        } else if is_hex_sha(&normalized_tok, true) {
            push_unique_identifier(out, seen, &normalized_tok.to_ascii_lowercase());
        } else if let Some(digits) = normalized_tok.strip_prefix('#') {
            if (1..=7).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit()) {
                push_unique_identifier(out, seen, &normalized_tok);
            }
        } else if is_semver_token(&normalized_tok) {
            push_unique_identifier(out, seen, &normalized_tok);
        } else if is_likely_path_or_branch(&normalized_tok) {
            push_unique_identifier(out, seen, &normalized_tok);
        }

        i += 1;
    }
}

fn collect_project_key_identifiers(state: &LumenState, extra_texts: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();

    // 1. Current git branch (highest priority anchor).
    let branch = state.project_status.branch.trim();
    if !branch.is_empty() && is_valid_branch_token(branch) {
        push_unique_identifier(&mut out, &mut seen, branch);
    }

    // 2. Identifiers referenced in active next_action / waiting_on and extra synthesis text.
    extract_identifiers_from_text(&state.active_work.next_action, &mut out, &mut seen);
    extract_identifiers_from_text(&state.active_work.waiting_on, &mut out, &mut seen);
    for text in extra_texts {
        extract_identifiers_from_text(text, &mut out, &mut seen);
    }

    // 3. Preserve previously recorded concrete identifiers (no prose sentences).
    for id in &state.active_work.key_identifiers {
        push_unique_identifier(&mut out, &mut seen, id);
    }

    // 4. Recent commit SHAs.
    for commit in state.project_status.recent_commits.iter().take(2) {
        if let Some(sha) = extract_commit_sha(commit) {
            push_unique_identifier(&mut out, &mut seen, &sha);
        }
    }

    // 5. Dirty files and recent trail files.
    for dirty in state.project_status.dirty_files.iter().take(6) {
        if let Some(path) = extract_dirty_file_path(dirty) {
            push_unique_identifier(&mut out, &mut seen, &path);
        }
    }
    for ev in state.work_trail.iter().take(6) {
        for f in &ev.files {
            push_unique_identifier(&mut out, &mut seen, f);
        }
    }

    // 6. Concrete IDs in summary, active requirements, and recent trail prose.
    extract_identifiers_from_text(&state.project_status.summary, &mut out, &mut seen);
    for req in state
        .user_requirements
        .iter()
        .filter(|r| r.status != "done")
        .take(8)
    {
        extract_identifiers_from_text(&req.title, &mut out, &mut seen);
        extract_identifiers_from_text(&req.detail, &mut out, &mut seen);
    }
    for ev in state.work_trail.iter().take(8) {
        extract_identifiers_from_text(&ev.title, &mut out, &mut seen);
        extract_identifiers_from_text(&ev.detail, &mut out, &mut seen);
    }

    out
}

fn collect_session_key_identifiers(state: &SessionLumenState, extra_texts: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();

    // 1. Active next_action / waiting_on and extra synthesis text.
    extract_identifiers_from_text(&state.active_work.next_action, &mut out, &mut seen);
    extract_identifiers_from_text(&state.active_work.waiting_on, &mut out, &mut seen);
    for text in extra_texts {
        extract_identifiers_from_text(text, &mut out, &mut seen);
    }

    // 2. Preserve existing concrete identifiers (no prose sentences).
    for id in &state.active_work.key_identifiers {
        push_unique_identifier(&mut out, &mut seen, id);
    }

    // 3. Modified / tracked session files and recent trail files.
    for f in state.files.iter().take(6) {
        push_unique_identifier(&mut out, &mut seen, f);
    }
    for ev in state.trail.iter().take(6) {
        for f in &ev.files {
            push_unique_identifier(&mut out, &mut seen, f);
        }
    }

    // 4. Concrete IDs in goal, summary, active requirements, and trail prose.
    extract_identifiers_from_text(&state.goal, &mut out, &mut seen);
    extract_identifiers_from_text(&state.summary, &mut out, &mut seen);
    for req in state
        .requirements
        .iter()
        .filter(|r| r.status != "done")
        .take(8)
    {
        extract_identifiers_from_text(&req.title, &mut out, &mut seen);
        extract_identifiers_from_text(&req.detail, &mut out, &mut seen);
    }
    for ev in state.trail.iter().take(8) {
        extract_identifiers_from_text(&ev.title, &mut out, &mut seen);
        extract_identifiers_from_text(&ev.detail, &mut out, &mut seen);
    }

    out
}

fn merge_project_active_work(
    state: &mut LumenState,
    incoming_next: &str,
    incoming_waiting: &str,
    force: bool,
    extra_texts: &[&str],
) {
    let next_action = normalize_anchor_text(incoming_next);
    if !next_action.is_empty() && (state.active_work.next_action.trim().is_empty() || force) {
        state.active_work.next_action = next_action;
    }
    let waiting_on = normalize_anchor_text(incoming_waiting);
    if !waiting_on.is_empty() && (state.active_work.waiting_on.trim().is_empty() || force) {
        state.active_work.waiting_on = waiting_on;
    }
    state.active_work.key_identifiers = collect_project_key_identifiers(state, extra_texts);
}

fn merge_session_active_work(
    state: &mut SessionLumenState,
    incoming_next: &str,
    incoming_waiting: &str,
    force: bool,
    extra_texts: &[&str],
) {
    let next_action = normalize_anchor_text(incoming_next);
    if !next_action.is_empty() {
        state.active_work.next_action = next_action;
    }
    let waiting_on = normalize_anchor_text(incoming_waiting);
    if !waiting_on.is_empty() && (state.active_work.waiting_on.trim().is_empty() || force) {
        state.active_work.waiting_on = waiting_on;
    }
    state.active_work.key_identifiers = collect_session_key_identifiers(state, extra_texts);
}

fn format_active_work_section(
    next_action: &str,
    waiting_on: &str,
    key_identifiers: &[String],
    budget: usize,
) -> String {
    let next = normalize_anchor_text(next_action);
    let waiting = normalize_anchor_text(waiting_on);
    if next.is_empty() && waiting.is_empty() && key_identifiers.is_empty() {
        return String::new();
    }
    let header = "## Active work\n";
    if budget <= header.trim_end().chars().count() + 8 {
        return String::new();
    }
    let mut section = String::from(header);
    if !next.is_empty() {
        let prefix = "- 下一步：";
        let avail = budget.saturating_sub(section.chars().count() + prefix.chars().count() + 1);
        if avail >= 6 {
            section.push_str(prefix);
            section.push_str(&truncate_chars(&next, avail));
            section.push('\n');
        }
    }
    if !waiting.is_empty() {
        let prefix = "- 等待中：";
        let avail = budget.saturating_sub(section.chars().count() + prefix.chars().count() + 1);
        if avail >= 6 {
            section.push_str(prefix);
            section.push_str(&truncate_chars(&waiting, avail));
            section.push('\n');
        }
    }
    if !key_identifiers.is_empty() {
        let prefix = "- 关键标识：";
        let base_len = section.chars().count() + prefix.chars().count();
        if base_len < budget {
            let mut joined = String::new();
            for id in key_identifiers {
                let sep = if joined.is_empty() { "" } else { ", " };
                let needed = base_len + joined.chars().count() + sep.chars().count() + id.chars().count();
                if needed > budget {
                    break;
                }
                joined.push_str(sep);
                joined.push_str(id);
            }
            if !joined.is_empty() {
                section.push_str(prefix);
                section.push_str(&joined);
                section.push('\n');
            }
        }
    }
    let trimmed = section.trim_end();
    if trimmed.chars().count() > header.trim_end().chars().count() {
        trimmed.to_string()
    } else {
        String::new()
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
    let key_identifiers = collect_project_key_identifiers(state, &[]);
    let has_active_work = !state.active_work.next_action.trim().is_empty()
        || !state.active_work.waiting_on.trim().is_empty()
        || !key_identifiers.is_empty();
    if !has_active_work && !has_status && !has_reqs && !has_trail {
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

    if has_active_work && remaining > 24 {
        let budget = if has_status || has_reqs || has_trail {
            remaining.min((max_chars * 35) / 100).max(remaining.min(80))
        } else {
            remaining
        };
        let active_section = format_active_work_section(
            &state.active_work.next_action,
            &state.active_work.waiting_on,
            &key_identifiers,
            budget,
        );
        if !active_section.is_empty() {
            let len = active_section.chars().count();
            body.push_str(&active_section);
            remaining = remaining.saturating_sub(len);
        }
    }

    if has_status && remaining > 24 {
        let header = if body.is_empty() {
            "## 项目现状\n"
        } else {
            "\n\n## 项目现状\n"
        };
        let mut section = String::from(header);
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
            let share = (remaining * 55) / 100;
            remaining
                .min((max_chars * 40) / 100)
                .min(share)
                .max(remaining.min(60))
        } else {
            remaining
        };
        let sliced = truncate_chars(section.trim_end(), budget);
        let len = sliced.chars().count();
        if len > header.trim().chars().count() {
            body.push_str(&sliced);
            remaining = remaining.saturating_sub(len);
        }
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

/// Format a session's rolling summary and current anchor into a context block
/// injected into the session's agent turns, strictly bounded by `max_chars`.
pub fn format_session_prompt_context(
    config_path: &Path,
    session_id: &str,
    cwd: &str,
    max_chars: usize,
) -> String {
    let sid = session_id.trim();
    if sid.is_empty() || max_chars < 120 {
        return String::new();
    }
    let state = load_session_state(config_path, sid, cwd);
    format_session_prompt_block(&state, max_chars)
}

fn format_session_prompt_block(state: &SessionLumenState, max_chars: usize) -> String {
    let active_reqs: Vec<&UserRequirement> = state
        .requirements
        .iter()
        .filter(|r| r.status != "done" && !r.title.trim().is_empty())
        .collect();
    if state.summary.trim().is_empty()
        && state.goal.trim().is_empty()
        && state.active_work.is_empty()
        && active_reqs.is_empty()
    {
        return String::new();
    }
    let open = "<lumen_session_summary>\n以下是该会话较早对话的滚动压缩摘要，请结合近期未压缩消息从中断处继续工作，不要向用户复述本摘要。\n";
    let close = "\n</lumen_session_summary>";
    let overhead = open.chars().count() + close.chars().count();
    if max_chars <= overhead + 40 {
        return String::new();
    }
    let budget = max_chars - overhead;
    let used = |secs: &[String]| -> usize {
        if secs.is_empty() {
            0
        } else {
            secs.iter().map(|s| s.chars().count()).sum::<usize>() + 2 * (secs.len() - 1)
        }
    };
    let mut sections: Vec<String> = Vec::new();

    if !state.goal.trim().is_empty() {
        let avail = budget.saturating_sub(used(&sections) + 16);
        if avail >= 20 {
            sections.push(format!("## 会话目标\n{}", truncate_chars(state.goal.trim(), avail.min(240))));
        }
    }
    if !state.active_work.is_empty() {
        let remaining = budget.saturating_sub(used(&sections) + 2);
        let aw_budget = remaining.min(400);
        if aw_budget >= 80 {
            let aw = format_active_work_section(
                &state.active_work.next_action,
                &state.active_work.waiting_on,
                &state.active_work.key_identifiers,
                aw_budget,
            );
            if !aw.trim().is_empty() {
                sections.push(aw.trim_end().to_string());
            }
        }
    }
    if !state.summary.trim().is_empty() {
        let header = "## 会话压缩摘要\n";
        let remaining = budget.saturating_sub(used(&sections) + 2 + header.chars().count());
        if remaining >= 60 {
            sections.push(format!(
                "{header}{}",
                truncate_chars(state.summary.trim(), remaining)
            ));
        }
    }
    if !active_reqs.is_empty() {
        let header = "## 会话需求";
        let remaining = budget.saturating_sub(used(&sections) + 2 + header.chars().count());
        if remaining >= 24 {
            let mut sec = String::from(header);
            for r in active_reqs.iter().take(8) {
                let line = format!("\n- [{}] {}", r.status, truncate_chars(r.title.trim(), 60));
                if sec.chars().count() + line.chars().count() > remaining + header.chars().count() {
                    break;
                }
                sec.push_str(&line);
            }
            if sec.chars().count() > header.chars().count() {
                sections.push(sec);
            }
        }
    }
    let body = sections.join("\n\n");
    format!("{open}{body}{close}")
}

/// Mark the cached project architecture map as dirty so Iris knows to rebuild.
pub fn mark_arch_dirty(config_path: &Path, cwd: &str) {
    let trimmed = cwd.trim();
    if trimmed.is_empty() {
        return;
    }
    let Ok(_guard) = io_lock(config_path) else { return; };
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
    let _guard = io_lock(config_path)?;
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
    next_action: String,
    waiting_on: String,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
struct SessionSynthesisOutput {
    goal: String,
    summary: String,
    #[serde(default)]
    decisions: String,
    #[serde(default)]
    completed: String,
    #[serde(default)]
    current_progress: String,
    #[serde(default)]
    pending_requests: String,
    #[serde(default)]
    files_changed: Vec<String>,
    requirements: Vec<SynthesizedRequirement>,
    next_action: String,
    waiting_on: String,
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
    parsed.next_action = normalize_anchor_text(&parsed.next_action);
    parsed.waiting_on = normalize_anchor_text(&parsed.waiting_on);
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
    parsed.decisions = clean_summary_section(&parsed.decisions, SESSION_SUMMARY_SECTION_MAX_CHARS);
    parsed.completed = clean_summary_section(&parsed.completed, SESSION_SUMMARY_SECTION_MAX_CHARS);
    parsed.current_progress =
        clean_summary_section(&parsed.current_progress, SESSION_SUMMARY_SECTION_MAX_CHARS);
    parsed.pending_requests =
        clean_summary_section(&parsed.pending_requests, SESSION_SUMMARY_SECTION_MAX_CHARS);
    parsed.files_changed = parsed
        .files_changed
        .into_iter()
        .map(|f| f.trim().replace('\\', "/"))
        .filter(|f| !f.is_empty())
        .take(40)
        .collect();
    parsed.next_action = normalize_anchor_text(&parsed.next_action);
    parsed.waiting_on = normalize_anchor_text(&parsed.waiting_on);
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

fn clean_summary_section(raw: &str, max_chars: usize) -> String {
    let trimmed = raw.trim();
    if is_blank_anchor(trimmed) {
        return String::new();
    }
    truncate_chars(trimmed, max_chars)
}

fn compose_session_summary(parsed: &SessionSynthesisOutput, files: &[String]) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut push_section = |heading: &str, body: &str| {
        let clean = clean_summary_section(body, SESSION_SUMMARY_SECTION_MAX_CHARS);
        if !clean.is_empty() {
            parts.push(format!("## {heading}\n{clean}"));
        }
    };
    push_section("关键决策与约束", &parsed.decisions);
    push_section("已完成工作与结论", &parsed.completed);
    let mut merged_files: Vec<String> = Vec::new();
    for f in parsed.files_changed.iter().chain(files.iter()) {
        let f = f.trim().replace('\\', "/");
        if !f.is_empty() && !merged_files.contains(&f) {
            merged_files.push(f);
        }
        if merged_files.len() >= MAX_TRAIL_FILES {
            break;
        }
    }
    if !merged_files.is_empty() {
        let body = merged_files
            .iter()
            .map(|f| format!("- {f}"))
            .collect::<Vec<_>>()
            .join("\n");
        push_section("涉及文件", &body);
    }
    push_section("当前进度", &parsed.current_progress);
    push_section("未处理要求", &parsed.pending_requests);

    if parts.is_empty() {
        return clean_summary_section(&parsed.summary, SESSION_SUMMARY_MAX_STORE_CHARS);
    }
    let composed = parts.join("\n\n");
    if parsed.summary.trim().is_empty()
        || parsed.summary.contains('\n')
        || parsed.summary.chars().count() > 160
    {
        return truncate_chars(&composed, SESSION_SUMMARY_MAX_STORE_CHARS);
    }
    let with_legacy = format!("{composed}\n\n## 备注\n{}", parsed.summary.trim());
    truncate_chars(&with_legacy, SESSION_SUMMARY_MAX_STORE_CHARS)
}

fn format_turn_for_session_summary(turn: &crate::models::HerdrTurn, max_chars: usize) -> String {
    let role = match turn.role.trim() {
        "user" => "user",
        "assistant" => "assistant",
        other if other.is_empty() => "turn",
        other => other,
    };
    let mut pieces: Vec<String> = Vec::new();
    for block in &turn.blocks {
        if let Some(text) = block.text.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            pieces.push(text.to_string());
        }
    }
    if pieces.is_empty() {
        return String::new();
    }
    let raw = format!("[{role}] {}", pieces.join("\n"));
    truncate_chars(&raw, max_chars.max(64))
}

fn format_rolling_turns_digest(
    turns: &[crate::models::HerdrTurn],
    budget_chars: usize,
) -> (String, usize) {
    if turns.is_empty() || budget_chars == 0 {
        return (String::new(), 0);
    }
    let mut out: Vec<String> = Vec::new();
    let mut used = 0usize;
    for turn in turns {
        let remaining = budget_chars.saturating_sub(used);
        let formatted = format_turn_for_session_summary(
            turn,
            remaining.min(SESSION_SUMMARY_TURN_MAX_CHARS).max(64),
        );
        let entry = if formatted.is_empty() {
            format!("[{}] (空/非文本块)", turn.role)
        } else {
            formatted
        };
        let cost = entry.chars().count();
        if !out.is_empty() && (remaining < 80 || used + cost > budget_chars) {
            break;
        }
        used += cost;
        out.push(entry);
    }
    let consumed = out.len();
    (out.join("\n\n"), consumed)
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

fn apply_active_work_update(work: &mut ActiveWork, args: &Value) -> bool {
    let Some(update) = args.get("active_work").and_then(Value::as_object) else { return false; };
    let before = work.clone();
    if let Some(value) = update.get("next_action").and_then(Value::as_str) {
        work.next_action = value.trim().to_owned();
    }
    if let Some(value) = update.get("waiting_on").and_then(Value::as_str) {
        work.waiting_on = value.trim().to_owned();
    }
    if let Some(values) = update.get("key_identifiers").and_then(Value::as_array) {
        work.key_identifiers = values.iter().filter_map(Value::as_str)
            .map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned).collect();
    }
    *work != before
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
            let _guard = io_lock(config_path)?;
            let mut state = load_project_state_unlocked(config_path, cwd);
            state.cwd = cwd.to_string();
            let mut changed = apply_active_work_update(&mut state.active_work, args);

            let mut summary_provided = false;
            if let Some(summary) = args.get("summary").and_then(Value::as_str) {
                let trimmed = summary.trim();
                // Agent-written summaries must never set `manual_summary = true`;
                // only explicit user edits in the UI mark a summary as manual.
                if trimmed.is_empty() {
                    state.project_status.manual_summary = false;
                    state.project_status.summary =
                        build_auto_summary(&state.project_status, &state.user_requirements);
                } else if !state.project_status.manual_summary {
                    state.project_status.summary = trimmed.to_string();
                    summary_provided = true;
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
                if !summary_provided {
                    refresh_auto_summary(&mut state);
                }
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
            let _guard = io_lock(config_path)?;
            let mut data = load_session_state_unlocked(config_path, session_id, cwd);
            data.session_id = session_id.to_string();
            if !cwd.is_empty() {
                data.cwd = cwd.to_string();
            }
            let mut changed = apply_active_work_update(&mut data.active_work, args);

            if let Some(goal) = args.get("goal").and_then(Value::as_str) {
                data.goal = goal.trim().to_string();
                changed = true;
            }
            if let Some(summary) = args.get("summary").and_then(Value::as_str) {
                // Agent-written summaries must never set `manual_summary = true`.
                if !data.manual_summary {
                    data.summary = summary.trim().to_string();
                    changed = true;
                }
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

fn state_payload(config_path: &Path, cfg: &PluginConfig, state: &LumenState) -> Value {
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
    let stitched_trail =
        stitch_project_work_trail(config_path, state, cfg.lumen.max_trail_items);
    let trail_count = stitched_trail.len();
    json!({
        "cwd": state.cwd,
        "project_hash": if state.cwd.trim().is_empty() { String::new() } else { project_hash(&state.cwd) },
        "project_status": state.project_status,
        "user_requirements": state.user_requirements,
        "active_work": state.active_work,
        "work_trail": stitched_trail,
        "arch_cache": state.arch_cache,
        "updated_at_ms": state.updated_at_ms,
        "settings": settings(cfg),
        "stats": {
            "dirty_count": state.project_status.dirty_files.len(),
            "active_requirements": active_requirements,
            "paused_requirements": paused_requirements,
            "done_requirements": done_requirements,
            "trail_count": trail_count,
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
        "manual_summary": state.manual_summary,
        "summarized_turns": state.summarized_turns,
        "requirements": state.requirements,
        "active_work": state.active_work,
        "trail": state.trail,
        "files": state.files,
        "aster_checkpoint": state.aster_checkpoint,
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
    auto: Option<bool>,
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
    state.stella_state.read().await.brain_model.trim().to_string()
}

// Background lifecycle synthesis also uses this path; a revoked or changed
// provider must not receive a later request captured under stale settings.
async fn synthesize_cli(state: &AppState, cfg: &PluginConfig, messages: Vec<Value>) -> Result<String, String> {
    let (live, mut changed) = super::permit(state, &PLUGIN, None).await?;
    if live.lumen != cfg.lumen {
        return Err("Lumen 设置已更新".into());
    }
    tokio::select! {
        biased;
        _ = changed.changed() => Err("Lumen 设置已更新".into()),
        result = super::cli_synthesis::synthesize(
            state,
            &cfg.lumen.synthesis_provider,
            &cfg.lumen.synthesis_cli_path,
            &cfg.lumen.synthesis_cli_model,
            messages,
        ) => result,
    }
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
                Ok(state_payload(&state.config_path, cfg, &data))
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
                Ok(state_payload(&state.config_path, cfg, &updated))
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
                let _guard = io_lock(&state.config_path)?;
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
                Ok(state_payload(&state.config_path, cfg, &data))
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
                let _guard = io_lock(&state.config_path)?;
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
                Ok(state_payload(&state.config_path, cfg, &data))
            }
            "setSummary" => {
                let args: SetSummaryParams = decode(params)?;
                let cwd = resolve_cwd(state, args.cwd.as_deref()).await;
                if cwd.is_empty() {
                    return Err("请先选择或填写项目路径".to_string());
                }
                let now = now_ms();
                let trimmed = args.summary.trim().to_string();
                let _guard = io_lock(&state.config_path)?;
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
                Ok(state_payload(&state.config_path, cfg, &data))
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
                Ok(state_payload(&state.config_path, cfg, &updated))
            }
            "clearTrail" => {
                let args: CwdParams = decode(params)?;
                let cwd = resolve_cwd(state, args.cwd.as_deref()).await;
                if cwd.is_empty() {
                    return Err("请先选择或填写项目路径".to_string());
                }
                let now = now_ms();
                let _guard = io_lock(&state.config_path)?;
                let mut data = load_project_state_unlocked(&state.config_path, &cwd);
                data.cwd = cwd;
                data.work_trail.clear();
                data.updated_at_ms = now;
                save_project_state_unlocked(&state.config_path, &data)?;
                Ok(state_payload(&state.config_path, cfg, &data))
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
  "next_action": "最优先的下一步具体动作（<=60字，没有可留空）",
  "waiting_on": "当前阻塞或等待事项（<=40字，没有留空）",
  "requirements": [
    { "title": "需求标题（<=30字）", "detail": "简要说明（<=80字）", "status": "active|done|paused" }
  ]
}
规则：
1. status 只能是 active、done 或 paused。
2. 最多输出 8 条最具价值的需求，保留已有仍有效的需求。
3. 严禁虚构不存在的改动或任务。"#;

                let user_prompt = format!(
                    "项目目录: {cwd}\nGit 分支: {}\n未提交文件 ({}):\n{}\n最近提交:\n{}\n\n已有 Active work:\n- 下一步: {}\n- 等待中: {}\n- 关键标识: {}\n\n已有摘要:\n{}\n\n已有需求:\n{}\n\n近期工作轨迹:\n{}\n\n近期会话:\n{}",
                    current.project_status.branch,
                    current.project_status.dirty_files.len(),
                    current.project_status.dirty_files.iter().take(25).cloned().collect::<Vec<_>>().join("\n"),
                    current.project_status.recent_commits.join("\n"),
                    truncate_chars(&current.active_work.next_action, 120),
                    truncate_chars(&current.active_work.waiting_on, 80),
                    current.active_work.key_identifiers.join(", "),
                    truncate_chars(&current.project_status.summary, 300),
                    truncate_chars(&existing_reqs, 1600),
                    truncate_chars(&trail_text, 1600),
                    truncate_chars(&session_lines.join("\n"), 1800),
                );

                let llm_messages = vec![
                    json!({ "role": "system", "content": system_prompt }),
                    json!({ "role": "user", "content": user_prompt }),
                ];
                let reply = if cfg.lumen.synthesis_provider == "magpie" {
                    let model = resolve_synthesis_model(state, cfg, None, Some(&cwd)).await;
                    if model.trim().is_empty() { return Err("请先配置 Lumen 合成模型或选择 Stella 模型".into()); }
                    crate::plugins::chat(state, &model, None, llm_messages, &NoopSink).await?
                } else {
                    synthesize_cli(state, cfg, llm_messages).await?
                };
                let parsed = parse_project_synthesis(&reply).map_err(|e| {
                    if cfg.lumen.synthesis_provider == "magpie" { e } else { "CLI 合成结果格式无效".into() }
                })?;

                let now = now_ms();
                let _guard = io_lock(&state.config_path)?;
                let mut data = load_project_state_unlocked(&state.config_path, &cwd);
                data.cwd = cwd;
                let summary_hint = parsed.summary.clone();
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
                merge_project_active_work(
                    &mut data,
                    &parsed.next_action,
                    &parsed.waiting_on,
                    force,
                    &[&summary_hint],
                );
                data.updated_at_ms = now;
                save_project_state_unlocked(&state.config_path, &data)?;
                Ok(state_payload(&state.config_path, cfg, &data))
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
                let _guard = io_lock(&state.config_path)?;
                let mut data = load_session_state_unlocked(&state.config_path, &session_id, cwd);
                data.session_id = session_id.clone();
                if !cwd.is_empty() {
                    data.cwd = cwd.to_string();
                }
                if let Some(goal) = args.goal {
                    data.goal = goal.trim().to_string();
                }
                if let Some(summary) = args.summary {
                    let next_summary = summary.trim().to_string();
                    if next_summary != data.summary.trim() {
                        data.manual_summary = !next_summary.is_empty();
                    }
                    data.summary = next_summary;
                }
                data.updated_at_ms = now;
                save_session_state_unlocked(&state.config_path, &data)?;
                if !data.cwd.trim().is_empty() {
                    let _ = upsert_session_summary_trail_unlocked(
                        &state.config_path,
                        &data.cwd,
                        &session_id,
                        "",
                        &data,
                        cfg.lumen.max_trail_items,
                    );
                }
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
                let _guard = io_lock(&state.config_path)?;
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
                let _guard = io_lock(&state.config_path)?;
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
                let _guard = io_lock(&state.config_path)?;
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
                let _guard = io_lock(&state.config_path)?;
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
                let auto = args.auto.unwrap_or(false);
                let explicit_msgs = args.messages.as_ref().filter(|m| !m.is_empty());
                let use_transcript = explicit_msgs.is_none();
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
                let (turns, total_turns, start_idx) = if use_transcript {
                    let cp = state.config_path.clone();
                    let sid_load = session_id.clone();
                    let meta_load = session_meta.clone();
                    let turns = tokio::task::spawn_blocking(move || {
                        let meta = meta_load?;
                        if crate::commands::aureole_agent::is_native(&meta.agent) {
                            return Some(crate::commands::aureole_agent::load_turns(&cp, &sid_load));
                        }
                        if meta.agent_session_id.as_deref().map(str::trim).unwrap_or("").is_empty() {
                            return Some(Vec::new());
                        }
                        crate::commands::transcripts::load_chat_session_history(
                            &meta.agent,
                            &meta.cwd,
                            meta.agent_session_id.as_deref(),
                            meta.created_ms,
                            None,
                            None,
                        )
                        .map(|(transcript, _)| transcript.detail.turns)
                    })
                    .await
                    .ok()
                    .flatten()
                    .unwrap_or_default();
                    let total = turns.len();
                    let start = if current.summarized_turns <= total {
                        current.summarized_turns
                    } else {
                        0
                    };
                    (turns, total, start)
                } else {
                    (Vec::new(), 0, 0)
                };

                let (msg_digest, consumed) = if let Some(msgs) = explicit_msgs {
                    (format_messages_digest(msgs), 0)
                } else {
                    let unsummarized = &turns[start_idx..];
                    let new_chars: usize = unsummarized
                        .iter()
                        .take(64)
                        .map(|t| {
                            24 + t
                                .blocks
                                .iter()
                                .map(|b| {
                                    b.text
                                        .as_deref()
                                        .or(b.input_preview.as_deref())
                                        .or(b.output_preview.as_deref())
                                        .unwrap_or("")
                                        .chars()
                                        .count()
                                        .min(1200)
                                })
                                .sum::<usize>()
                        })
                        .sum();
                    if auto && !force {
                        let manual_locked = current.manual_summary && !current.summary.trim().is_empty();
                        let below_threshold = !current.summary.trim().is_empty()
                            && new_chars < AUTO_SESSION_SUMMARY_MIN_NEW_CHARS
                            && unsummarized.len() < AUTO_SESSION_SUMMARY_MIN_NEW_TURNS;
                        if manual_locked || unsummarized.is_empty() || below_threshold {
                            return Ok(session_state_payload(&current));
                        }
                    }
                    let (digest, consumed) =
                        format_rolling_turns_digest(unsummarized, SESSION_SUMMARY_NEW_BUDGET_CHARS);
                    (digest, consumed)
                };

                let tail_text = if use_transcript && total_turns > 0 && start_idx + consumed == total_turns {
                    let tail_start = total_turns.saturating_sub(SESSION_SUMMARY_TAIL_TURNS);
                    turns[tail_start..]
                        .iter()
                        .map(|t| format_turn_for_session_summary(t, 800))
                        .filter(|s| !s.is_empty())
                        .collect::<Vec<_>>()
                        .join("\n")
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
                    .take(12)
                    .map(|t| format!("- [{}|{}] {}", t.kind, t.actor, truncate_chars(&t.title.replace('\n', " "), 60)))
                    .collect::<Vec<_>>()
                    .join("\n");
                let title_hint = session_meta
                    .as_ref()
                    .map(|s| s.title.trim())
                    .unwrap_or("");

                let system_prompt = r#"你是 Lumen 的长任务会话上下文压缩摘要器，作用类似编程助手的 context compaction / 任务交接摘要：当对话变长时，用结构化摘要保留继续工作所需的全部关键信息。
输入包含：上一份摘要（若有）、自上次压缩以来尚未压缩的新增对话、以及近期消息参考。
请把新增信息合并进上一份摘要，淘汰已被推翻的临时状态，但绝不能遗忘或篡改仍然有效的关键事实。

严格输出如下 JSON（不要附加解释或 Markdown 代码块）：
{
  "goal": "核心目标与验收标准（<=80字）",
  "decisions": "关键决策、架构选择、用户明确约束与禁忌（多条用换行分隔，可用 '- ' 列表）",
  "completed": "已完成的具体工作、验证结论与结果（含测试/编译是否通过，多条用换行分隔）",
  "files_changed": ["本次涉及或改动的相对文件路径（只列真实提到的，没有则 []）"],
  "current_progress": "当前进行到哪一步、正在修改或排查什么",
  "pending_requests": "用户尚未被满足的要求、待回答问题或明确的后续事项（没有则空字符串）",
  "summary": "一句话补充备注（可选，<=60字，没有留空）",
  "next_action": "最优先的下一步具体动作（<=80字）",
  "waiting_on": "当前阻塞或等待事项（<=60字，没有留空）",
  "requirements": [
    { "title": "需求标题（<=30字）", "detail": "简要说明（<=80字）", "status": "active|done|paused" }
  ]
}
规则：
1. 保留具体标识符：文件路径、函数/模块名、命令行、分支/commit/PR/issue 编号、精确报错文本、模型名；不要泛泛概括成"修复了问题"。
2. 上一份摘要中的关键决策、已完成工作、文件改动与未处理要求必须继承并更新，除非新对话明确推翻；不要从零重写导致遗忘。
3. 严格区分"已验证完成"与"计划做/未验证"；严禁虚构结论、测试通过或文件改动。
4. 每个字段控制在 400 字以内，精炼 bullet，不写流水账；无内容字段留空字符串或空数组。
5. status 只能是 active、done 或 paused，requirements 最多 8 条并保留未过时的已有条目。"#;

                let prev_summary = if current.summary.trim().is_empty() {
                    String::from("（尚无摘要，请根据对话与轨迹建立第一份完整结构化摘要）")
                } else {
                    truncate_chars(current.summary.trim(), SESSION_SUMMARY_PREV_MAX_CHARS)
                };
                let new_turns_block = if msg_digest.trim().is_empty() {
                    String::from("（本次无新增对话文本，可参考已有摘要与下方近期参考进行整理）")
                } else {
                    msg_digest.clone()
                };
                let tail_block = if tail_text.is_empty() {
                    String::from("（无额外参考）")
                } else {
                    tail_text
                };
                let user_prompt = format!(
                    "会话 ID: {session_id}\n会话标题: {title_hint}\n项目目录: {cwd}\n\n【上一份压缩摘要（必须在其基础上滚动合并）】\n{prev_summary}\n\n【已有目标】\n{}\n【已有 Active work】\n- 下一步: {}\n- 等待中: {}\n- 关键标识: {}\n【已有需求】\n{}\n【相关工作轨迹（节选）】\n{}\n\n【尚未压缩的新增对话】\n{}\n\n【近期消息参考（校准当前进度与下一步，勿重复堆砌）】\n{tail_block}",
                    truncate_chars(&current.goal, 200),
                    truncate_chars(&current.active_work.next_action, 120),
                    truncate_chars(&current.active_work.waiting_on, 80),
                    current.active_work.key_identifiers.join(", "),
                    truncate_chars(&existing_reqs, 1200),
                    truncate_chars(&trail_text, 1000),
                    new_turns_block,
                );

                let llm_messages = vec![
                    json!({ "role": "system", "content": system_prompt }),
                    json!({ "role": "user", "content": user_prompt }),
                ];
                let reply = if cfg.lumen.synthesis_provider == "magpie" {
                    let session_model_opt = session_meta.as_ref().and_then(|s| s.model.as_deref());
                    let model = resolve_synthesis_model(
                        state,
                        cfg,
                        session_model_opt,
                        (!cwd.is_empty()).then_some(cwd.as_str()),
                    )
                    .await;
                    if model.trim().is_empty() { return Err("请先配置 Lumen 合成模型或选择 Stella 模型".into()); }
                    crate::plugins::chat(state, &model, None, llm_messages, &NoopSink).await?
                } else {
                    synthesize_cli(state, cfg, llm_messages).await?
                };
                let parsed = parse_session_synthesis(&reply).map_err(|e| {
                    if cfg.lumen.synthesis_provider == "magpie" { e } else { "CLI 合成结果格式无效".into() }
                })?;

                let now = now_ms();
                let _guard = io_lock(&state.config_path)?;
                let mut data = load_session_state_unlocked(&state.config_path, &session_id, &cwd);
                data.session_id = session_id;
                if !cwd.is_empty() {
                    data.cwd = cwd;
                }
                for f in &parsed.files_changed {
                    let f = f.trim().replace('\\', "/");
                    if !f.is_empty() && !data.files.contains(&f) && data.files.len() < MAX_TRAIL_FILES {
                        data.files.push(f);
                    }
                }
                let composed = compose_session_summary(&parsed, &data.files);
                let mut summary_updated = false;
                if !composed.trim().is_empty() && (!data.manual_summary || force) {
                    data.summary = composed;
                    data.manual_summary = false;
                    summary_updated = true;
                }
                if use_transcript && summary_updated {
                    data.summarized_turns = (start_idx + consumed).min(total_turns);
                }
                let goal_hint = parsed.goal.clone();
                if (data.goal.trim().is_empty() || force) && !parsed.goal.is_empty() {
                    data.goal = parsed.goal;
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
                merge_session_active_work(
                    &mut data,
                    &parsed.next_action,
                    &parsed.waiting_on,
                    true,
                    &[&goal_hint],
                );
                data.updated_at_ms = now;
                let agent_hint = session_meta
                    .as_ref()
                    .map(|s| s.agent.as_str())
                    .unwrap_or("");
                if let Some(ev) = build_session_summary_trail_event(
                    &data.session_id,
                    agent_hint,
                    &data,
                ) {
                    upsert_edit_trail_vec(&mut data.trail, ev, cfg.lumen.max_trail_items);
                }
                save_session_state_unlocked(&state.config_path, &data)?;
                if !data.cwd.trim().is_empty() {
                    let _ = upsert_session_summary_trail_unlocked(
                        &state.config_path,
                        &data.cwd,
                        &data.session_id,
                        agent_hint,
                        &data,
                        cfg.lumen.max_trail_items,
                    );
                }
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

fn normalize_edited_file_for_trail(cwd: &str, raw_path: &str) -> String {
    let trimmed = raw_path.trim().replace('\\', "/");
    if trimmed.is_empty() {
        return String::new();
    }
    let norm_cwd = cwd.trim().replace('\\', "/");
    let norm_cwd = norm_cwd.trim_end_matches('/');
    if !norm_cwd.is_empty() {
        let lower_path = trimmed.to_ascii_lowercase();
        let lower_cwd = format!("{}/", norm_cwd.to_ascii_lowercase());
        if lower_path.starts_with(&lower_cwd) {
            return trimmed[norm_cwd.len() + 1..].to_string();
        }
    }
    trimmed
}

fn upsert_edit_trail_vec(
    trail: &mut Vec<WorkTrailEvent>,
    event: WorkTrailEvent,
    cap: usize,
) {
    trail.retain(|e| e.id != event.id);
    trail.insert(0, event);
    trail.truncate(cap.clamp(10, 300));
}

fn handle_tool_call_hook(
    config_path: &Path,
    sid: &str,
    agent: &str,
    cwd: &str,
    tool: &str,
    edited_path: &str,
) -> Option<LumenState> {
    let cwd = cwd.trim();
    let edited_rel = normalize_edited_file_for_trail(cwd, edited_path);
    if !is_file_edit_tool(tool) && edited_rel.is_empty() {
        return None;
    }
    if !cwd.is_empty() {
        mark_arch_dirty(config_path, cwd);
    }

    let now = now_ms();
    let actor = if agent.trim().is_empty() {
        "agent".to_string()
    } else {
        agent.trim().to_string()
    };
    let sid_clean = sid.trim();
    let file_name = if !edited_rel.is_empty() {
        edited_rel
            .rsplit('/')
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or(&edited_rel)
            .to_string()
    } else {
        String::new()
    };
    let key_part = if !edited_rel.is_empty() {
        edited_rel.to_ascii_lowercase()
    } else {
        tool.trim().to_ascii_lowercase()
    };
    let event_id = format!(
        "edit:{}:{}",
        if sid_clean.is_empty() { "proj" } else { sid_clean },
        key_part
    );
    let title = if !file_name.is_empty() {
        format!("修改 {file_name}")
    } else {
        format!("文件改动 ({})", tool.trim())
    };
    let detail = if !edited_rel.is_empty() && edited_rel != file_name {
        edited_rel.clone()
    } else {
        String::new()
    };
    let files = if !edited_rel.is_empty() {
        vec![edited_rel.clone()]
    } else {
        Vec::new()
    };
    let ev = WorkTrailEvent {
        id: event_id,
        kind: "edit".into(),
        actor,
        title,
        detail,
        files,
        at_ms: now,
    };

    if !sid_clean.is_empty() {
        let mut s = load_session_state(config_path, sid_clean, cwd);
        if !edited_rel.is_empty() && !s.files.iter().any(|f| f.eq_ignore_ascii_case(&edited_rel)) {
            s.files.push(edited_rel.clone());
            if s.files.len() > 60 {
                let overflow = s.files.len() - 60;
                s.files.drain(0..overflow);
            }
        }
        upsert_edit_trail_vec(&mut s.trail, ev.clone(), DEFAULT_MAX_TRAIL_ITEMS);
        s.updated_at_ms = now;
        let _ = save_session_state(config_path, &s);
    }

    if cwd.is_empty() {
        return None;
    }
    let mut state = load_project_state(config_path, cwd);
    upsert_edit_trail_vec(&mut state.work_trail, ev, DEFAULT_MAX_TRAIL_ITEMS);
    state.updated_at_ms = now;
    save_project_state(config_path, &state).ok()?;
    Some(state)
}

fn handle_session_end_hook(
    config_path: &Path,
    sid: &str,
    agent: &str,
    cwd: &str,
) -> Option<LumenState> {
    if sid.trim().is_empty() || cwd.trim().is_empty() {
        return None;
    }
    let s = load_session_state(config_path, sid, cwd);
    let agent_name = if agent.trim().is_empty() {
        "agent"
    } else {
        agent.trim()
    };
    upsert_session_summary_trail(
        config_path,
        cwd,
        sid,
        agent_name,
        &s,
        DEFAULT_MAX_TRAIL_ITEMS,
    )
    .ok()?
}

static LAST_GIT_REFRESH_MS: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashMap<String, u64>>,
> = std::sync::LazyLock::new(|| std::sync::Mutex::new(std::collections::HashMap::new()));

const GIT_REFRESH_DEBOUNCE_MS: u64 = 3_000;

fn should_refresh_git(cwd: &str) -> bool {
    let key = project_hash(cwd);
    let now = now_ms();
    let mut guard = LAST_GIT_REFRESH_MS
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if let Some(&last) = guard.get(&key) {
        if now.saturating_sub(last) < GIT_REFRESH_DEBOUNCE_MS {
            return false;
        }
    }
    if guard.len() >= 256 && !guard.contains_key(&key) {
        guard.clear();
    }
    guard.insert(key, now);
    true
}

pub(crate) const AUREOLE_COMPACTED: &str = "AureoleCompacted";

fn should_auto_synthesize(event: &str, agent: &str, fill_mode: &str, result: &str) -> bool {
    result != "cancelled" && matches!(fill_mode, "model" | "both")
        && if agent == "native" { event == AUREOLE_COMPACTED } else { event == "TurnEnd" }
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
                if !cwd.is_empty() && plugin_cfg.lumen.auto_track_git && should_refresh_git(&cwd) {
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
                // Aureole records completed operations itself, after approval and execution.
                if agent == "native" { return; }
                if (!cwd.is_empty() || !sid.is_empty())
                    && (is_file_edit_tool(&tool) || !result.is_empty())
                {
                    let cp = config_path.clone();
                    let sid_c = sid.clone();
                    let agent_c = agent.clone();
                    let cwd_c = cwd.clone();
                    let tool_c = tool.clone();
                    let edited_c = result.clone();
                    if let Ok(Some(updated)) = tokio::task::spawn_blocking(move || {
                        handle_tool_call_hook(&cp, &sid_c, &agent_c, &cwd_c, &tool_c, &edited_c)
                    })
                    .await
                    {
                        emit_updated(&app_handle, &updated);
                    }
                }
            }
            "TurnEnd" | AUREOLE_COMPACTED => {
                if event == "TurnEnd" && !cwd.is_empty() && plugin_cfg.lumen.auto_track_git && should_refresh_git(&cwd) {
                    let cp = config_path.clone();
                    let cwd_c = cwd.clone();
                    if let Ok(Ok(updated)) =
                        tokio::task::spawn_blocking(move || refresh_git_status(&cp, &cwd_c)).await
                    {
                        emit_updated(&app_handle, &updated);
                    }
                }
                let fill_mode = plugin_cfg.lumen.fill_mode.as_str();
                if should_auto_synthesize(&event, &agent, fill_mode, &result) {
                    struct InflightGuard(String);
                    impl Drop for InflightGuard {
                        fn drop(&mut self) {
                            let mut guard = AUTO_SYNTH_INFLIGHT
                                .lock()
                                .unwrap_or_else(|e| e.into_inner());
                            guard.remove(&self.0);
                        }
                    }
                    let key = format!("turn:{sid}:{cwd}");
                    let acquired = {
                        let mut guard = AUTO_SYNTH_INFLIGHT
                            .lock()
                            .unwrap_or_else(|e| e.into_inner());
                        guard.insert(key.clone())
                    };
                    if acquired {
                        let _inflight_guard = InflightGuard(key);
                        let mut session_updated = false;
                        if !sid.is_empty() {
                            if let Ok(val) = invoke(
                                &state,
                                &plugin_cfg,
                                "synthesizeSession",
                                json!({ "session_id": sid, "cwd": cwd, "auto": true }),
                            )
                            .await
                            {
                                session_updated = val.get("skipped").is_none();
                            }
                        }
                        if session_updated && !cwd.is_empty() {
                            if let Ok(val) = invoke(
                                &state,
                                &plugin_cfg,
                                "synthesizeProject",
                                json!({ "cwd": cwd }),
                            )
                            .await
                            {
                                if val.get("skipped").is_none() {
                                    let _ = app_handle.emit(EVENT_UPDATED, &val);
                                }
                            }
                        }
                    }
                }
            }
            "SessionEnd" => {
                if !sid.is_empty() && !cwd.is_empty() {
                    let cp = config_path.clone();
                    let sid_c = sid.clone();
                    let cwd_c = cwd.clone();
                    let agent_c = agent.clone();
                    if let Ok(Some(updated)) = tokio::task::spawn_blocking(move || {
                        handle_session_end_hook(&cp, &sid_c, &agent_c, &cwd_c)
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
