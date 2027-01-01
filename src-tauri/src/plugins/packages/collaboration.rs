//! Shared application capabilities for independently installed collaboration
//! plugins. Sessions, Git checkout ownership and model execution stay in the
//! existing host; plugins own their orchestration state and decisions.
use crate::{
    commands::{
        agent_engine::{invoke_headless, HeadlessInvokeRequest},
        herdr::{self, TurnLimit},
    },
    models::AppState,
    worktrees,
};
use serde_json::Value;

fn text<'a>(params: &'a Value, key: &str) -> Option<&'a str> {
    params
        .get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
}
fn required<'a>(params: &'a Value, key: &str) -> Result<&'a str, String> {
    text(params, key).ok_or_else(|| format!("缺少 {key}"))
}

pub(super) async fn callback(
    state: &AppState,
    method: &str,
    params: Value,
    progress: astrism_plugin_host::Progress,
) -> Result<Value, String> {
    match method {
        "agent.list" => herdr::list_agent_rows(state).await,
        "agent.turn" => {
            let req = HeadlessInvokeRequest {
                caller: text(&params, "caller").unwrap_or("background"),
                agent: required(&params, "agent")?,
                cwd: text(&params, "cwd"),
                agent_session_id: text(&params, "agentSessionId"),
                model: text(&params, "model"),
                thinking: text(&params, "thinking"),
                permission_mode: text(&params, "permissionMode"),
                ephemeral: params["ephemeral"].as_bool().unwrap_or(false),
                prompt: required(&params, "prompt")?,
                limit: if params["limit"] == "collaboration" {
                    TurnLimit::Collaboration
                } else {
                    TurnLimit::Background
                },
                subagent_ext_path: params["subagentExtension"]
                    .as_bool()
                    .unwrap_or(false)
                    .then_some(&state.subagent_ext_path),
            };
            let result = crate::commands::agent_engine::HEADLESS_PROGRESS
                .scope(Some(progress), invoke_headless(state, req))
                .await?;
            serde_json::to_value(result).map_err(|e| e.to_string())
        }
        "worktree.source" => {
            serde_json::to_value(worktrees::task_source(required(&params, "cwd")?).await?)
                .map_err(|e| e.to_string())
        }
        "worktree.setup" | "worktree.release" => {
            let tree: worktrees::TaskTree =
                serde_json::from_value(params["tree"].clone()).map_err(|e| e.to_string())?;
            let cwd = required(&params, "cwd")?;
            if method == "worktree.setup" {
                tree.setup(cwd).await?;
            } else {
                tree.release(cwd).await?;
            }
            Ok(Value::Null)
        }
        _ => Err(format!("未知宿主方法: {method}")),
    }
}
