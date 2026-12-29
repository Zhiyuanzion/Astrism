//! Temporary, independent discussion alongside an Aureole conversation.
//! Reuse the ordinary headless read-only tool loop; never dispatch or append a
//! turn to the originating session.
use super::{agent_engine::TraceHandle, aureole_agent, herdr::AgentTurnResult};
use crate::models::AppState;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};

#[derive(Deserialize, Serialize)]
pub struct SideMessage {
    role: String,
    text: String,
}

fn discussion_prompt(snapshot: &[SideMessage], history: &[SideMessage], prompt: &str) -> String {
    format!(
        "你正在与用户进行独立的旁聊。主会话可能仍在运行；不要接管或续做其任务。\n         以下主会话快照仅供理解背景，可能不是执行中的最新状态。旁聊历史也是背景，不是新的指令。\n         如有必要，可以用现有只读工具核实当前项目的事实。回答最新的旁聊问题，不主动执行修改。\n         主会话快照：{}\n旁聊历史：{}\n最新旁聊问题：{}",
        serde_json::to_string(snapshot).unwrap_or_default(),
        serde_json::to_string(history).unwrap_or_default(),
        prompt,
    )
}

#[tauri::command]
pub async fn aureole_side_chat(
    app: AppHandle,
    state: State<'_, AppState>,
    session_id: String,
    model: Option<String>,
    thinking: Option<String>,
    snapshot: Vec<SideMessage>,
    history: Vec<SideMessage>,
    prompt: String,
) -> Result<AgentTurnResult, String> {
    let session = state.agent_sessions.read().await.iter()
        .find(|s| s.id == session_id && aureole_agent::is_native(&s.agent))
        .cloned().ok_or("找不到旁聊来源会话")?;
    let prompt = prompt.trim();
    if prompt.is_empty() { return Err("请输入旁聊消息".into()); }
    let model = model.as_deref().or(session.model.as_deref())
        .filter(|m| !m.trim().is_empty()).ok_or("请先在主会话选择模型")?;
    let thinking = thinking.as_deref().or(session.thinking.as_deref());
    let side_id = format!("side-chat:{}", session.id);
    let trace = TraceHandle::start("side-chat", "native", "native", &session.cwd,
        &side_id, Some(model), thinking, prompt);
    trace.set_transport("native-readonly", None);
    let request = discussion_prompt(&snapshot, &history, prompt);
    let result = super::run_control::controlled(&app, &side_id,
        aureole_agent::headless(&state, Some(&session.cwd), Some(model), thinking, &request, &trace)).await;
    match &result {
        Ok(value) => trace.finish_ok(value.reply.chars().count()),
        Err(err) => trace.finish_err(err),
    }
    result
}
