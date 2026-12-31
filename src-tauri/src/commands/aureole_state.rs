//! Ordinary Aureole goals, planning mode and the latest plan proposal.
use super::{agent_engine::TraceHandle, herdr::AgentChatSession};
use crate::models::{now_ms, AppState};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{fs, path::{Path, PathBuf}, sync::{LazyLock, Mutex}, sync::atomic::{AtomicU64, Ordering}};
use tauri::{AppHandle, Emitter, State};

static IO: LazyLock<Mutex<()>> = LazyLock::new(Mutex::default);
static SEQ: AtomicU64 = AtomicU64::new(0);
fn default_mode() -> String { "default".into() }

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlanProposal {
    pub markdown: String,
    pub revision: String,
    #[serde(default)]
    cwd: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PlanAcceptance {
    pub source_session_id: String,
    pub revision: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AureoleState {
    pub session_id: String,
    pub goal: String,
    pub collaboration_mode: String,
    pub proposed_plan: Option<PlanProposal>,
    pub updated_at_ms: u64,
}
impl Default for AureoleState {
    fn default() -> Self {
        Self { session_id: String::new(), goal: String::new(), collaboration_mode: default_mode(), proposed_plan: None, updated_at_ms: 0 }
    }
}

fn path(config: &Path, id: &str) -> Result<PathBuf, String> {
    if !id.starts_with("chat-") || id.len() > 128 || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
        return Err("无效的 Aureole 会话 ID".into());
    }
    Ok(config.parent().unwrap_or(Path::new(".")).join("native_sessions").join(format!("{id}.interaction.json")))
}

fn save(path: &Path, state: &AureoleState) -> Result<(), String> {
    fs::create_dir_all(path.parent().ok_or("无效会话目录")?).map_err(|e| e.to_string())?;
    super::write_atomic(path, &serde_json::to_vec(state).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}

fn read_unlocked(config: &Path, id: &str) -> Result<AureoleState, String> {
    let file = path(config, id)?;
    match fs::read(&file) {
        Ok(raw) => serde_json::from_slice(&raw).map_err(|e| e.to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let mut state = AureoleState { session_id: id.into(), ..Default::default() };
            // One-time import of ordinary interaction fields from versions that
            // stored them inside the optional Hypernova state.
            let legacy = config.parent().unwrap_or(Path::new(".")).join("hypernova/sessions").join(format!("{id}.json"));
            if let Some(raw) = fs::read(legacy).ok().and_then(|raw| serde_json::from_slice::<Value>(&raw).ok()) {
                let ordinary = raw.get("aster").filter(|v| v.is_object()).unwrap_or(&raw);
                if !raw["enabled"].as_bool().unwrap_or(false) || !std::ptr::eq(ordinary, &raw) {
                    state.goal = ordinary["goal"].as_str().unwrap_or_default().to_owned();
                    if ordinary["collaboration_mode"] == "plan" { state.collaboration_mode = "plan".into(); }
                    if let Some(p) = ordinary["proposed_plan"].as_object() {
                        if let (Some(markdown), Some(revision)) = (p.get("markdown").and_then(Value::as_str), p.get("revision").and_then(Value::as_str)) {
                            state.proposed_plan = Some(PlanProposal { markdown: markdown.into(), revision: revision.into(), cwd: p.get("scope").and_then(|s| s["cwd"].as_str()).unwrap_or_default().into() });
                        }
                    }
                }
            }
            save(&file, &state)?;
            Ok(state)
        }
        Err(e) => Err(e.to_string()),
    }
}
pub(crate) fn read(config: &Path, id: &str) -> Result<AureoleState, String> {
    let _lock = IO.lock().unwrap_or_else(|e| e.into_inner());
    read_unlocked(config, id)
}
fn edit(config: &Path, id: &str, f: impl FnOnce(&mut AureoleState)) -> Result<AureoleState, String> {
    let _lock = IO.lock().unwrap_or_else(|e| e.into_inner());
    let mut state = read_unlocked(config, id)?;
    f(&mut state);
    state.updated_at_ms = now_ms().max(state.updated_at_ms.saturating_add(1));
    save(&path(config, id)?, &state)?;
    Ok(state)
}
pub(crate) fn delete(config: &Path, id: &str) -> Result<(), String> {
    let _lock = IO.lock().unwrap_or_else(|e| e.into_inner());
    match fs::remove_file(path(config, id)?) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}
pub(crate) fn emit(app: Option<&AppHandle>, state: &AureoleState) {
    if let Some(app) = app { let _ = app.emit("aureole-state-updated", state); }
}
pub(crate) async fn session(state: &AppState, id: &str) -> Result<AgentChatSession, String> {
    let session = state.agent_sessions.read().await.iter().find(|s| s.id == id).cloned().ok_or("找不到会话")?;
    if !super::aureole_agent::is_native(&session.agent) { return Err("仅支持 Aureole 会话".into()); }
    Ok(session)
}
pub(crate) fn set_goal(config: &Path, id: &str, goal: &str) -> Result<AureoleState, String> {
    edit(config, id, |s| {
        let goal = goal.trim();
        if s.goal != goal {
            s.goal = goal.into();
            s.proposed_plan = None;
        }
    })
}
pub(crate) fn set_mode(config: &Path, id: &str, mode: &str) -> Result<AureoleState, String> {
    if !matches!(mode, "default" | "plan") { return Err("无效的协作模式".into()); }
    edit(config, id, |s| s.collaboration_mode = mode.into())
}
pub(crate) fn clear_proposal(config: &Path, id: &str) -> Result<AureoleState, String> {
    edit(config, id, |s| s.proposed_plan = None)
}
pub(crate) fn extract_proposed_plan(reply: &str) -> Option<String> {
    let (_, tail) = reply.split_once("<proposed_plan>")?;
    let (body, _) = tail.split_once("</proposed_plan>")?;
    let body = body.trim();
    (!body.is_empty()).then(|| body.to_owned())
}
pub(crate) fn propose(config: &Path, id: &str, cwd: &str, markdown: String) -> Result<AureoleState, String> {
    edit(config, id, |s| {
        let revision = format!("{}-{}-{}", std::process::id(), now_ms(), SEQ.fetch_add(1, Ordering::Relaxed));
        s.proposed_plan = Some(PlanProposal { markdown, revision, cwd: cwd.into() });
    })
}
#[tauri::command]
pub async fn aureole_get_state(state: State<'_, AppState>, session_id: String) -> Result<AureoleState, String> {
    session(&state, &session_id).await?;
    read(&state.config_path, &session_id)
}
#[tauri::command]
pub async fn aureole_set_goal(app: AppHandle, state: State<'_, AppState>, session_id: String, goal: String) -> Result<AureoleState, String> {
    session(&state, &session_id).await?;
    let next = set_goal(&state.config_path, &session_id, &goal)?;
    emit(Some(&app), &next);
    Ok(next)
}
#[tauri::command]
pub async fn aureole_set_mode(app: AppHandle, state: State<'_, AppState>, session_id: String, mode: String) -> Result<AureoleState, String> {
    session(&state, &session_id).await?;
    let next = set_mode(&state.config_path, &session_id, &mode)?;
    emit(Some(&app), &next);
    Ok(next)
}
#[tauri::command]
pub async fn aureole_add_note(state: State<'_, AppState>, session_id: String, note: String) -> Result<(), String> {
    session(&state, &session_id).await?;
    super::aureole_agent::user_input::push_live_note(&session_id, note)
}

fn normalized_cwd(cwd: &str) -> String {
    crate::plugins::lumen::normalize_cwd(&fs::canonicalize(cwd).unwrap_or_else(|_| PathBuf::from(cwd)).to_string_lossy())
}
fn accept_proposal(config: &Path, source: &AgentChatSession, target: &AgentChatSession, revision: &str) -> Result<(AureoleState, AureoleState, PlanProposal), String> {
    let _lock = IO.lock().unwrap_or_else(|e| e.into_inner());
    let mut origin = read_unlocked(config, &source.id)?;
    let proposal = origin.proposed_plan.clone().ok_or("没有当前可执行计划")?;
    if proposal.revision != revision { return Err("计划已更新，请确认当前版本".into()); }
    // A fresh conversation may use the same project directory; changing Git
    // branches is not a reason to discard the accepted plan.
    let cwd = if proposal.cwd.is_empty() { &source.cwd } else { &proposal.cwd };
    if normalized_cwd(cwd) != normalized_cwd(&target.cwd) { return Err("目标会话不在计划的项目目录".into()); }
    origin.collaboration_mode = default_mode();
    origin.proposed_plan = None;
    origin.updated_at_ms = now_ms().max(origin.updated_at_ms.saturating_add(1));
    let destination = if source.id == target.id {
        origin.clone()
    } else {
        let mut next = read_unlocked(config, &target.id)?;
        next.goal = origin.goal.clone();
        next.collaboration_mode = default_mode();
        next.proposed_plan = None;
        next.updated_at_ms = now_ms().max(next.updated_at_ms.saturating_add(1));
        save(&path(config, &target.id)?, &next)?;
        next
    };
    save(&path(config, &source.id)?, &origin)?;
    Ok((origin, destination, proposal))
}
#[allow(clippy::too_many_arguments)]
pub(crate) async fn dispatch(app: &AppHandle, state: &AppState, target: &AgentChatSession, prompt: &str, model: Option<&str>,
    thinking: Option<&str>, mode: Option<&str>, acceptance: Option<PlanAcceptance>, trace: &TraceHandle) -> Result<Value, String> {
    if let Some(acceptance) = acceptance {
        let source = session(state, &acceptance.source_session_id).await?;
        let (origin, destination, proposal) = accept_proposal(&state.config_path, &source, target, &acceptance.revision)?;
        emit(Some(app), &origin);
        if origin.session_id != destination.session_id { emit(Some(app), &destination); }
        let exact = format!("请执行以下已确认的实施计划：\n\n{}", proposal.markdown);
        return super::aureole_agent::run_with_collab(app, state, target, &exact, model, thinking, mode, "default", &destination.goal, trace).await;
    }
    let current = read(&state.config_path, &target.id)?;
    if current.collaboration_mode == "plan" && current.proposed_plan.is_some() {
        emit(Some(app), &clear_proposal(&state.config_path, &target.id)?);
    }
    let result = super::aureole_agent::run_with_collab(app, state, target, prompt, model, thinking, mode, &current.collaboration_mode, &current.goal, trace).await?;
    if current.collaboration_mode == "plan" {
        if let Some(markdown) = result["reply"].as_str().and_then(extract_proposed_plan) {
            emit(Some(app), &propose(&state.config_path, &target.id, &target.cwd, markdown)?);
        }
    }
    Ok(result)
}
