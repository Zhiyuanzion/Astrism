//! Resume a provider's independent prediction branch, only if its installed
//! adapter advertises one. Its private transcript never leaves the adapter.
use super::adapters;
use crate::{commands::herdr::AgentChatSession, models::AppState};
use serde_json::{json, Value};
pub(super) async fn callback(state: &AppState, p: Value) -> Result<Value, String> {
    let agent = p["agent"].as_str().ok_or("Missing agent")?;
    let Some(reg) = adapters::find(state, agent) else {
        return Ok(json!({"available":false}));
    };
    let runtime = &reg.manifest["agent"]["runtime"];
    if runtime["ownsInputPrediction"] == true {
        return Ok(json!({"available":false,"nativeManaged":true}));
    }
    let Some(strategy) = runtime["boostStrategy"].get(0).and_then(Value::as_str) else {
        return Ok(json!({"available":false}));
    };
    let id = p["session_id"].as_str().ok_or("Missing session")?;
    let mut session = state
        .agent_sessions
        .read()
        .await
        .iter()
        .find(|s| s.id == id)
        .cloned()
        .unwrap_or_else(|| AgentChatSession {
            id: id.into(),
            agent: agent.into(),
            cwd: p["cwd"].as_str().unwrap_or_default().into(),
            agent_session_id: p["agent_session_id"].as_str().map(str::to_string),
            ..Default::default()
        });
    if !session.agent.eq_ignore_ascii_case(agent)
        && !adapters::find(state, &session.agent).is_some_and(|owner| owner.id() == reg.id())
    {
        return Err("预测目标与会话 Agent 不一致".into());
    }
    if session.agent_session_id.is_none() {
        session.agent_session_id = p["agent_session_id"].as_str().map(str::to_owned);
    }
    if session.cwd.is_empty() {
        session.cwd = p["cwd"].as_str().unwrap_or_default().to_owned();
    }
    if session.transport.as_deref() == Some(crate::commands::herdr::ACP_TRANSPORT)
        || !session
            .agent_session_id
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty())
    {
        return Ok(json!({"available":false}));
    }
    let model = p["model"].as_str().or(session.model.as_deref());
    let thinking = p["thinking"].as_str().or(session.thinking.as_deref());
    let mut prompt = p["prompt"].as_str().ok_or("Missing prompt")?.to_owned();
    let mut system = {
        let c = state.config.read().await;
        crate::agent_hooks::build_static_system_prompt(&c.plugins, state.mcp.is_some())
    };
    let map =
        super::super::request_filter::external(state, &mut prompt, &mut system, &mut None, None)
            .await?;
    let body = json!({"config":reg.config,"session":session,"model":model,"thinking":thinking,"mode":p["approval_mode"],"system":system,"prompt":prompt,"timeout":p["timeout"]});
    let reply = reg.call("agent.boost", body).await?;
    let text = reply
        .as_str()
        .ok_or("Invalid adapter prediction response")?;
    let text = match map {
        Some(map) => map.restore(text).await?,
        None => text.into(),
    };
    Ok(json!({"available":true,"content":text,"model":model,"strategy":strategy}))
}
