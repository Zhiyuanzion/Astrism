//! Optional request masking for the native model gateway.
mod masking;

use super::{gateway::{self, Endpoint, TurnMetrics}, ChatCompletionTurn, DeltaSink, Plugin};
use crate::models::AppState;
use serde_json::{json, Value};
use std::time::Instant;

pub(super) const PLUGIN_ID: &str = "polarizer";

pub(super) const PLUGIN: Plugin = Plugin {
    id: PLUGIN_ID,
    commands: &["status", "remember", "clear"],
    menu: &[],
    settings: |_| json!({}),
    configure: |_, _| Ok(()),
    invoke: |state, cfg, command, params| Box::pin(async move {
        let overridden = !cfg.is_plugin_disabled("magpie");
        let path = state.config_path.clone();
        let command = command.to_owned();
        let count = tokio::task::spawn_blocking(move || {
            match command.as_str() {
                "status" => masking::count(&path),
                "remember" => masking::remember(&path, params["value"].as_str().ok_or("请输入敏感内容")?),
                "clear" => { masking::clear(&path)?; Ok(0) }
                _ => Err("未知 Polarizer 命令".into()),
            }
        }).await.map_err(|e| e.to_string())??;
        Ok(json!({"memory": count, "overridden": overridden}))
    }),
    background: |_, _| Box::pin(async {}),
};

pub(super) const NATIVE_GATEWAY_EXTENSION: super::NativeGatewayExtension =
    super::NativeGatewayExtension {
        plugin: &PLUGIN,
        complete: |state, route, model, effort, messages, tools, sink| {
            Box::pin(complete(state, route, model, effort, messages, tools, sink))
        },
    };

pub(super) async fn complete(
    state: &AppState, route: &Endpoint, model: &str, effort: Option<&str>,
    messages: Vec<Value>, tools: Option<&[Value]>, sink: &dyn DeltaSink,
) -> Result<(ChatCompletionTurn, TurnMetrics), String> {
    let config_path = state.config_path.clone();
    let masking_started = Instant::now();
    let (messages, mapped) = tokio::task::spawn_blocking(move || {
        let mut messages = messages;
        let mapped = masking::prepare(&config_path, &mut messages)?;
        Ok::<_, String>((messages, mapped))
    }).await.map_err(|e| format!("脱敏任务失败：{e}"))?
        .map_err(|e| format!("脱敏失败：{e}"))?;
    if let Some(trace) = sink.trace() {
        trace.model_request_masking(mapped.hits, Some(masking_started.elapsed().as_millis() as u64));
    }
    if mapped.hits == 0 {
        return gateway::stream_chat_with_tools_metered(&state.http, route, model, effort, messages, tools, None, sink).await;
    }
    let restoring = masking::RestoringSink::new(sink, &mapped);
    let mut result = gateway::stream_chat_with_tools_metered(&state.http, route, model, effort, messages, tools, None, &restoring).await?;
    restoring.flush().await;
    mapped.restore_turn(&mut result.0);
    Ok(result)
}
