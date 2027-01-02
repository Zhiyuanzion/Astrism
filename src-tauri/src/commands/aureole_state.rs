//! Ordinary Aureole goals, planning mode and the latest plan proposal.
use super::{agent_engine::TraceHandle, herdr::AgentChatSession};
use crate::models::AppState;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use tauri::{AppHandle, Emitter, State};

pub(crate) use aureole_core::state::{AureoleState, read, delete, set_goal, set_mode, clear_proposal, extract_proposed_plan, propose};
#[derive(Debug, Clone, Deserialize)]
pub struct PlanAcceptance {
    pub source_session_id: String,
    pub revision: String,
}

pub(crate) fn emit(app: Option<&AppHandle>, state: &AureoleState) {
    if let Some(app) = app { let _ = app.emit("aureole-state-updated", state); }
}
pub(crate) async fn session(state: &AppState, id: &str) -> Result<AgentChatSession, String> {
    let session = state.agent_sessions.read().await.iter().find(|s| s.id == id).cloned().ok_or("找不到会话")?;
    if !super::aureole_agent::is_native(&session.agent) { return Err("仅支持 Aureole 会话".into()); }
    Ok(session)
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

#[allow(clippy::too_many_arguments)]
pub(crate) async fn dispatch(app: &AppHandle, state: &AppState, target: &AgentChatSession, prompt: &str, model: Option<&str>,
    thinking: Option<&str>, mode: Option<&str>, acceptance: Option<PlanAcceptance>, trace: &TraceHandle) -> Result<Value, String> {
    if let Some(acceptance) = acceptance {
        let source = session(state, &acceptance.source_session_id).await?;
        let (origin, destination, proposal) = aureole_core::state::accept_proposal(&state.config_path,&source.id,&source.cwd,&target.id,&target.cwd,&acceptance.revision)?;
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
