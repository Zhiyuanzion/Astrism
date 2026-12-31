use super::*;

// Desktop and Aureole may update the same checkpoint from different processes.
pub fn io_lock(config_path: &Path) -> Result<fs::File, String> {
    let dir = config_path.parent().ok_or("无效的 Lumen 配置目录")?.join("lumen");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let file = fs::OpenOptions::new().read(true).write(true).create(true).truncate(false)
        .open(dir.join(".io.lock")).map_err(|e| e.to_string())?;
    file.lock().map_err(|e| e.to_string())?;
    Ok(file)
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
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub load_error: String,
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
    pub aureole_prompt: Option<aureole::PromptSnapshot>,
    pub updated_at_ms: u64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub load_error: String,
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

pub fn lumen_dir(config_path: &Path) -> Option<PathBuf> {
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

pub fn project_file_path(config_path: &Path, cwd: &str) -> Option<PathBuf> {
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

pub fn sessions_dir(config_path: &Path) -> Option<PathBuf> {
    Some(lumen_dir(config_path)?.join("sessions"))
}

pub fn session_file_path(config_path: &Path, session_id: &str) -> Option<PathBuf> {
    let safe = safe_session_id(session_id);
    if safe.is_empty() {
        return None;
    }
    Some(sessions_dir(config_path)?.join(format!("{safe}.json")))
}

pub fn normalize_requirement_status(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "done" | "completed" | "finished" | "已完成" | "完成" => "done",
        "paused" | "hold" | "blocked" | "已暂停" | "暂停" => "paused",
        _ => "active",
    }
    .to_string()
}

pub fn normalize_trail_kind(raw: &str) -> String {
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

pub fn sanitize_files(files: Vec<String>) -> Vec<String> {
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

pub fn build_auto_summary(status: &ProjectStatus, requirements: &[UserRequirement]) -> String {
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

pub fn refresh_auto_summary(state: &mut LumenState) {
    if !state.project_status.manual_summary {
        state.project_status.summary =
            build_auto_summary(&state.project_status, &state.user_requirements);
    }
}

pub fn load_project_state_unlocked(config_path: &Path, cwd: &str) -> LumenState {
    let trimmed = cwd.trim();
    let fresh = || LumenState {
        cwd: trimmed.to_string(),
        ..Default::default()
    };
    if let Some(path) = project_file_path(config_path, trimmed) {
        match fs::read(&path) {
            Ok(bytes) => match serde_json::from_slice::<LumenState>(&bytes) {
                Ok(mut state) => {
                    if state.cwd.trim().is_empty() {
                        state.cwd = trimmed.to_string();
                    }
                    return state;
                }
                Err(err) => {
                    let mut state = fresh();
                    state.load_error = format!(
                        "Lumen 项目状态文件 {} 解析失败：{err}；已保留原文件并拒绝覆盖",
                        path.display()
                    );
                    return state;
                }
            },
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => {
                let mut state = fresh();
                state.load_error = format!(
                    "Lumen 项目状态文件 {} 读取失败：{err}；已保留原文件并拒绝覆盖",
                    path.display()
                );
                return state;
            }
        }
    }
    fresh()
}

pub fn save_project_state_unlocked(config_path: &Path, state: &LumenState) -> Result<(), String> {
    if !state.load_error.is_empty() {
        return Err(state.load_error.clone());
    }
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

pub fn load_session_state_unlocked(config_path: &Path, session_id: &str, cwd: &str) -> SessionLumenState {
    let trimmed_id = session_id.trim();
    let trimmed_cwd = cwd.trim();
    let fresh = || SessionLumenState {
        session_id: trimmed_id.to_string(),
        cwd: trimmed_cwd.to_string(),
        ..Default::default()
    };
    if let Some(path) = session_file_path(config_path, trimmed_id) {
        match fs::read(&path) {
            Ok(bytes) => match serde_json::from_slice::<SessionLumenState>(&bytes) {
                Ok(mut state) => {
                    if state.session_id.trim().is_empty() {
                        state.session_id = trimmed_id.to_string();
                    }
                    if state.cwd.trim().is_empty() && !trimmed_cwd.is_empty() {
                        state.cwd = trimmed_cwd.to_string();
                    }
                    return state;
                }
                Err(err) => {
                    let mut state = fresh();
                    state.load_error = format!(
                        "Lumen 会话状态文件 {} 解析失败：{err}；已保留原文件并拒绝覆盖",
                        path.display()
                    );
                    return state;
                }
            },
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => {
                let mut state = fresh();
                state.load_error = format!(
                    "Lumen 会话状态文件 {} 读取失败：{err}；已保留原文件并拒绝覆盖",
                    path.display()
                );
                return state;
            }
        }
    }
    fresh()
}

pub fn save_session_state_unlocked(
    config_path: &Path,
    state: &SessionLumenState,
) -> Result<(), String> {
    if !state.load_error.is_empty() {
        return Err(state.load_error.clone());
    }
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

