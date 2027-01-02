use crate::{models::AppState, native_plugin_tools as native, plugins};
use astrism_plugin_host::Progress;
use futures_util::future::BoxFuture;
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter};
struct Sink<'a>(&'a Progress, &'a str);
impl plugins::DeltaSink for Sink<'_> {
    fn source(&self) -> (&str, Option<&str>) {
        (self.1, None)
    }
    fn emit<'a>(&'a self, delta: &'a str, accumulated: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let _ = self
                .0
                .send(json!({"type":"delta","delta":delta,"accumulated":accumulated}));
        })
    }
    fn emit_thinking<'a>(&'a self, delta: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let _ = self.0.send(json!({"type":"thinking","delta":delta}));
        })
    }
}
fn field<'a>(p: &'a Value, k: &str) -> Result<&'a str, String> {
    p[k].as_str().ok_or_else(|| format!("缺少 {k}"))
}
pub(super) async fn dispatch(
    app: Option<&AppHandle>,
    state: &AppState,
    owner: &str,
    method: &str,
    params: Value,
    progress: Progress,
) -> Result<Value, String> {
    match method {
        "skills.bundled" => Ok(json!(crate::builtin_skills::ALL_BUILTIN_SKILLS
            .iter()
            .map(|s| json!({"name":s.id,"markdown":s.content}))
            .collect::<Vec<_>>())),
        "plugins.list" => Ok(json!(state
            .package_registry
            .all()
            .iter()
            .map(|r| r.id().to_string())
            .collect::<Vec<_>>())),
        "ui.tooltip" => {
            if let Some(app) = app {
                super::super::tooltip(app, owner, params["text"].as_str().map(str::to_owned));
            }
            Ok(Value::Null)
        }
        "emit" => {
            if let Some(app) = app {
                app.emit(field(&params, "event")?, &params["payload"])
                    .map_err(|e| e.to_string())?;
            }
            Ok(Value::Null)
        }
        "herdr.request" => {
            crate::commands::herdr::herdr_request(
                &state,
                field(&params, "method")?,
                params["params"].clone(),
                params["timeoutSeconds"]
                    .as_u64()
                    .map(std::time::Duration::from_secs),
            )
            .await
        }
        "settings.patch" => {
            super::patch_settings(state, owner, &params["patch"]).await?;
            Ok(Value::Null)
        }
        "transcript.list" | "transcript.read" => {
            super::transcripts::dispatch(state, method, &params).await
        }
        "session.list" => {
            let cwd = params["cwd"].as_str().map(std::path::Path::new);
            let mut sessions = state.agent_sessions.read().await.clone();
            let panel_ids: std::collections::HashSet<_> = sessions.iter().map(|s| s.id.clone()).collect();
            let running = crate::commands::run_control::herdr_running_turns().ok();
            if params["include_tui"] == true {
                if let Some(parent) = state.config_path.parent() {
                    sessions.extend(crate::commands::aureole_agent::tui::sessions(&parent.join("tui_sessions"))?);
                }
            }
            let mut seen = std::collections::HashSet::new();
            Ok(Value::Array(sessions.iter().filter(|s|cwd.is_none_or(|dir|dir==std::path::Path::new(&s.cwd)) && seen.insert(s.id.clone())).map(|s| {
                let updated_ms = if params["include_tui"] == true && crate::commands::aureole_agent::is_native(&s.agent) {
                    crate::commands::aureole_agent::transcript_modified_ms(&state.config_path, &s.id).unwrap_or(s.updated_ms)
                } else { s.updated_ms };
                let running = if panel_ids.contains(&s.id) { running.as_ref().map(|turns| turns.iter().any(|t| t.session_id == s.id)) } else { None };
                json!({"id":s.id,"cwd":s.cwd,"agent":s.agent,"model":s.model,"title":s.title,"created_ms":s.created_ms,"updated_ms":updated_ms,"running":running})
            }).collect()))
        }
        "session.history" => {
            let id = field(&params, "session_id")?;
            if params["completed_only"] == true && crate::commands::run_control::herdr_running_turns()?.iter().any(|turn| turn.session_id == id) {
                return Err("会话仍在运行，下次 Dream 更新".into());
            }
            let metadata = state.agent_sessions.read().await.iter().find(|s| s.id == id).cloned();
            let path = state.config_path.clone();
            let id = id.to_owned();
            tokio::task::spawn_blocking(move || {
                let metadata = match metadata {
                    Some(s) => s,
                    None => crate::commands::aureole_agent::tui::sessions(&path.parent().ok_or("配置目录不存在")?.join("tui_sessions"))?
                        .into_iter().find(|s| s.id == id).ok_or("会话不存在")?,
                };
                let mut turns = if crate::commands::aureole_agent::is_native(&metadata.agent) {
                    crate::commands::aureole_agent::load(&path, &metadata.id)?
                } else {
                    let (transcript, page) = crate::commands::transcripts::load_chat_session_history(
                        &metadata.agent, &metadata.cwd, metadata.agent_session_id.as_deref(),
                        metadata.created_ms, None, None,
                    ).ok_or("未找到此会话的转录记录")?;
                    if page.byte_clipped { return Err("会话转录没有完整读取".into()); }
                    transcript.detail.turns
                };
                if metadata.handoff.is_some() {
                    crate::commands::herdr::clean_handoff_history(&metadata.id, &mut turns);
                }
                serde_json::to_value(turns).map_err(|e| e.to_string())
            }).await.map_err(|e| e.to_string())?
        }
        "agent.predictFromSession" => super::prediction::callback(state, params).await,
        "gateway.models" => serde_json::to_value(
            plugins::gateway::catalog_at(
                &state.http,
                field(&params, "url")?,
                params["token"].as_str(),
            )
            .await?,
        )
        .map_err(|e| e.to_string()),
        "model.synthesize" => {
            let content = super::super::cli_synthesis::synthesize(
                state,
                field(&params, "provider")?,
                params["cli_path"].as_str().unwrap_or(""),
                params["model"].as_str().unwrap_or(""),
                field(&params, "scope")?,
                params["messages"].as_array().ok_or("缺少合成消息")?.clone(),
            )
            .await?;
            Ok(json!({"content":content}))
        }
        "model.info" => {
            let cfg = state.config.read().await;
            let window = params["model"]
                .as_str()
                .and_then(|m| plugins::gateway::selected_context_window(&cfg.plugins, m));
            Ok(
                json!({"available":plugins::gateway::available(&cfg.plugins),"contextWindow":window}),
            )
        }
        "model.chat" => {
            let sink = Sink(&progress, owner);
            let turn = plugins::chat_with_tools(
                &state,
                field(&params, "model")?,
                params["effort"].as_str(),
                params["messages"].as_array().ok_or("缺少模型消息")?.clone(),
                params["tools"].as_array().map(Vec::as_slice),
                &sink,
            )
            .await?;
            Ok(
                json!({"model":turn.model,"reported_model":turn.reported_model,"content":turn.content,"reasoning_content":turn.reasoning_content,
                "finish_reason":turn.finish_reason,"tool_calls":turn.tool_calls,"prompt_tokens":turn.prompt_tokens,"cached_tokens":turn.cached_tokens,
                "completion_tokens":turn.completion_tokens,"reported_cost":turn.reported_cost}),
            )
        }
        "tools.list" => {
            let cfg = state.config.read().await;
            let mut defs = crate::commands::stella::tools::definitions();
            defs.push(crate::commands::aureole_agent::read_skill_definition());
            defs.extend(native::catalog(&state, &cfg.plugins, true, true));
            let mut names = std::collections::HashSet::new();
            defs.retain(|d| names.insert(d["function"]["name"].clone()));
            Ok(Value::Array(defs))
        }
        "tools.call" => {
            let ctx = &params["context"];
            let cwd = ctx["cwd"].as_str();
            let name = field(&params, "name")?;
            let args = &params["arguments"];
            if name == "read_skill" {
                return crate::commands::aureole_agent::read_skill_shared(args).map(Value::String);
            }
            if state.package_registry.tool(name).is_some() {
                let backend =
                    native::Backend::app(app.ok_or("该工具回调需要桌面会话")?.clone()).native(
                        native::NativeScope::new(cwd, ctx["turnId"].as_str().unwrap_or("")),
                    );
                return match backend.native_call(name, args.clone(), true).await? {
                    native::NativeCall::Executed(v) => Ok(v),
                    _ => Err("工具需要确认".into()),
                };
            }
            let known = ctx
                .get("knownProjects")
                .map(|v| serde_json::from_value(v.clone()))
                .transpose()
                .map_err(|e| e.to_string())?
                .unwrap_or_else(Vec::new);
            let context = crate::commands::stella::tools::ToolContext {
                cwd,
                known_projects: &known,
            };
            crate::commands::stella::tools::execute_scoped(
                state,
                app,
                name,
                &args.to_string(),
                &context,
            )
            .await
            .map(|(v, _)| Value::String(v))
        }
        _ => super::collaboration::callback(state, method, params, progress).await,
    }
}
