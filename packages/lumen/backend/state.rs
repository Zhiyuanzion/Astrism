use super::*;
use std::collections::BTreeMap;
pub fn io_lock(config_path: &Path) -> Result<fs::File, String> {
    let dir = lumen_dir(config_path).ok_or("无效的 Lumen 配置目录")?;
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join(".io.lock"))
        .map_err(|e| e.to_string())?;
    file.lock().map_err(|e| e.to_string())?;
    Ok(file)
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Requirement {
    pub id: String,
    pub title: String,
    pub detail: String,
    #[serde(default = "active")]
    pub status: String,
    pub updated_at_ms: u64,
    pub revision: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from_session: Option<String>,
}
fn active() -> String {
    "active".into()
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectStatus {
    pub summary: String,
    pub manual_summary: bool,
    pub updated_at_ms: u64,
}
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Project {
    pub cwd: String,
    pub project_status: ProjectStatus,
    pub user_requirements: Vec<Requirement>,
    pub arch_cache: Option<Value>,
    pub updated_at_ms: u64,
    pub revision: u64,
    pub synced_sessions: BTreeMap<String, u64>,
}
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionLumenState {
    pub session_id: String,
    pub cwd: String,
    pub summary: String,
    pub requirements: Vec<Requirement>,
    pub revision: u64,
    pub updated_at_ms: u64,
    pub summarized_turns: usize,
    // Dream progress is independent of native compaction and crash checkpoints.
    pub dream_turns: usize,
    pub last_turn: String,
    pub observed_history_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub aster_checkpoint: Option<aureole::Checkpoint>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub aureole_prompt: Option<aureole::PromptSnapshot>,
}
/// Normalize a project path consistently before hashing so equivalent paths
/// map to the same Lumen storage file.
pub use astrism_runtime::workspace_path::normalize_cwd;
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

fn file(path: Option<PathBuf>) -> Result<PathBuf, String> {
    path.ok_or_else(|| "缺少项目或会话标识".into())
}
fn read(path: &Path) -> Result<Option<Value>, String> {
    match fs::read(path) {
        Ok(raw) => serde_json::from_slice(&raw)
            .map(Some)
            .map_err(|e| format!("{}: {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}
fn persist(path: PathBuf, state: Value) -> Result<(), String> {
    let parent = path.parent().ok_or("缺少 Lumen 目录")?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    // First write only: keep every byte of the previous schema, including retired fields.
    // Readers never rewrite files. No change to raw conversation history.
    let mut state = state;
    state["schema_version"] = json!(2);
    if !path.with_extension("v1.backup").exists() {
        if let Some(existing) = read(&path)? {
            if existing["schema_version"].as_u64().unwrap_or(1) < 2 {
                let raw = fs::read(&path).map_err(|e| e.to_string())?;
                write_atomic(&path.with_extension("v1.backup"), &raw).map_err(|e| e.to_string())?;
            }
        }
    }
    write_atomic(
        &path,
        &serde_json::to_vec(&state).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())
}
pub fn project(path: &Path, cwd: &str) -> Result<Project, String> {
    let mut s: Project = match read(&file(project_file_path(path, cwd))?)? {
        Some(v) => decode(v)?,
        None => Project::default(),
    };
    if !s.cwd.is_empty() && normalize_cwd(&s.cwd) != normalize_cwd(cwd) {
        return Err("项目与 Lumen 记录不符".into());
    }
    if s.cwd.is_empty() {
        s.cwd = cwd.to_owned()
    }
    Ok(s)
}
pub fn save_project(path: &Path, p: &Project) -> Result<(), String> {
    persist(file(project_file_path(path, &p.cwd))?, json!(p))
}
pub fn session(path: &Path, sid: &str, cwd: &str) -> Result<SessionLumenState, String> {
    let mut s = match read(&file(session_file_path(path, sid))?)? {
        None => SessionLumenState::default(),
        Some(v) => {
            let mut s: SessionLumenState = decode(v.clone())?;
            if v["schema_version"].as_u64().unwrap_or(1) < 2 {
                if let Some(goal) = v["goal"].as_str().filter(|g| !g.trim().is_empty()) {
                    s.summary = format!(
                        "{}{}原会话目标：{}",
                        s.summary,
                        if s.summary.is_empty() { "" } else { "\n" },
                        goal
                    );
                }
                if !s.summary.is_empty() || !s.requirements.is_empty() {
                    s.revision = 1;
                }
                s.dream_turns = s.summarized_turns;
            }
            s
        }
    };
    if !s.session_id.is_empty() && s.session_id != sid {
        return Err("会话标识与 Lumen 记录不符".into());
    }
    if !s.cwd.is_empty() && !cwd.is_empty() && normalize_cwd(&s.cwd) != normalize_cwd(cwd) {
        return Err("会话与项目不符".into());
    }
    s.session_id = sid.to_owned();
    if s.cwd.is_empty() {
        s.cwd = cwd.to_owned()
    }
    Ok(s)
}
pub fn save_session_state_unlocked(path: &Path, s: &SessionLumenState) -> Result<(), String> {
    persist(file(session_file_path(path, &s.session_id))?, json!(s))
}
pub fn rows(dir: Option<PathBuf>) -> Result<Vec<Value>, String> {
    let dir = file(dir)?;
    let files = match fs::read_dir(dir) {
        Ok(v) => v,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(e.to_string()),
    };
    let mut out = vec![];
    for entry in files {
        let p = entry.map_err(|e| e.to_string())?.path();
        if p.extension().and_then(|s| s.to_str()) == Some("json") {
            if let Some(v) = read(&p)? {
                out.push(v)
            }
        }
    }
    Ok(out)
}
