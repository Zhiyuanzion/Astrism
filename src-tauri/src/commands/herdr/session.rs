use super::*;

// ------------------------------------------------------------ chat registry --

pub fn load_agent_sessions(path: &PathBuf) -> Vec<AgentChatSession> {
    let sessions: Vec<AgentChatSession> = std::fs::read_to_string(path)
        .ok()
        .and_then(|content| serde_json::from_str(&content).ok())
        .unwrap_or_default();
    sessions
}

pub fn persist_agent_sessions(path: &PathBuf, sessions: &[AgentChatSession]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("创建会话目录失败: {e}"))?;
    }
    let json = serde_json::to_string_pretty(sessions).map_err(|e| format!("序列化会话失败: {e}"))?;
    crate::commands::write_atomic(path, json.as_bytes()).map_err(|e| format!("写入会话失败: {e}"))
}

pub async fn update_agent_sessions<T>(
    state: &AppState,
    edit: impl FnOnce(&mut Vec<AgentChatSession>) -> Result<T, String>,
) -> Result<T, String> {
    let mut sessions = state.agent_sessions.write().await;
    let mut next = sessions.clone();
    let result = edit(&mut next)?;
    persist_agent_sessions(&state.agent_sessions_path, &next)?;
    *sessions = next;
    Ok(result)
}

// A new chat starts with a panel-local ID. Keep the UI / queue ID stable
// and only replace the placeholder used to resume the native transcript.
pub fn attach_native_id(
    sessions: &mut [AgentChatSession],
    launch: &AgentChatSession,
    native_id: &str,
) -> Result<bool, String> {
    if !launch.id.starts_with("chat-") || native_id.trim().is_empty() {
        return Ok(false);
    }
    let Some(row) = sessions.iter_mut().find(|s| s.id == launch.id) else {
        return Ok(false); // Deleted while the CLI was starting.
    };
    if row.agent_session_id.as_deref() == Some(native_id) {
        return Ok(false);
    }
    if row.agent != launch.agent || row.created_ms != launch.created_ms
        || row.agent_session_id != launch.agent_session_id
        || row.agent_session_id.as_deref().is_some_and(|id| !id.is_empty() && !id.starts_with("hub-"))
    {
        return Err("会话编号已变更，无法关联到本轮记录。".into());
    }
    row.agent_session_id = Some(native_id.to_owned());
    Ok(true)
}

pub async fn bind_agent_session(
    app: &AppHandle,
    launch: &AgentChatSession,
    native_id: &str,
) -> Result<(), String> {
    let state = app.state::<AppState>();
    let mut sessions = state.agent_sessions.write().await;
    if attach_native_id(&mut sessions, launch, native_id)? {
        let saved = persist_agent_sessions(&state.agent_sessions_path, &sessions);
        drop(sessions);
        let _ = app.emit("herdr-session-bound", json!({
            "session_id": launch.id, "agent_session_id": native_id,
        }));
        saved?;
    }
    Ok(())
}

/// Record an ACP session before attempting its first prompt. Never migrate an
/// already-bound legacy session into ACP or guess a replacement native ID.
pub async fn bind_acp_session(
    app: &AppHandle,
    launch: &AgentChatSession,
    native_id: &str,
    registry_id: Option<&str>,
) -> Result<(), String> {
    let state = app.state::<AppState>();
    update_agent_sessions(&state, |sessions| {
        if !attach_native_id(sessions, launch, native_id)? {
            return Err("ACP 会话已变更或删除，未发送消息。".into());
        }
        let row = sessions.iter_mut().find(|row| row.id == launch.id)
            .ok_or("ACP 会话已删除")?;
        row.transport = Some(crate::commands::approvals::acp::TRANSPORT.into());
        row.registry_id = registry_id.map(str::to_owned);
        Ok(())
    }).await?;
    let _ = app.emit("herdr-session-bound", json!({
        "session_id": launch.id, "agent_session_id": native_id,
        "transport": crate::commands::approvals::acp::TRANSPORT,
    }));
    Ok(())
}

#[tauri::command]
pub async fn herdr_agent_list(
    state: State<'_, AppState>,
    cached_only: Option<bool>,
) -> Result<Vec<AgentChatSession>, String> {
    let snapshot = state.agent_sessions.read().await.clone();
    // First paint uses persisted titles. Ordinary polls reconcile them with the CLI stores.
    if cached_only == Some(true) {
        return Ok(snapshot);
    }
    let pairs: Vec<(String, String)> = snapshot
        .iter()
        .filter_map(|s| {
            s.agent_session_id
                .as_deref()
                .filter(|id| !id.trim().is_empty())
                .map(|id| (s.agent.clone(), id.to_string()))
        })
        .collect();
    if pairs.is_empty() {
        return Ok(snapshot);
    }
    let native_titles = tokio::task::spawn_blocking(move || {
        crate::commands::transcripts::lookup_native_session_titles(&pairs)
    })
    .await
    .unwrap_or_default();
    if native_titles.is_empty() {
        return Ok(snapshot);
    }
    let any_changed = snapshot.iter().any(|s| {
        s.agent_session_id
            .as_deref()
            .and_then(|id| native_titles.get(id))
            .map(|t| !t.is_empty() && t != &s.title)
            .unwrap_or(false)
    });
    if !any_changed {
        return Ok(snapshot);
    }
    let _ = update_agent_sessions(&state, |sessions| {
        for s in sessions.iter_mut() {
            if let Some(t) = s.agent_session_id.as_deref().and_then(|id| native_titles.get(id)) {
                if s.handoff.is_none() && !t.is_empty() && t != &s.title {
                    s.title = t.clone();
                }
            }
        }
        Ok(())
    })
    .await;
    Ok(state.agent_sessions.read().await.clone())
}

pub async fn create_agent_session_internal(
    app: &AppHandle,
    state: &AppState,
    agent: String,
    cwd: String,
    title: Option<String>,
    model: Option<String>,
    thinking: Option<String>,
) -> Result<AgentChatSession, String> {
    let cwd = cwd.trim().to_string();
    if cwd.is_empty() {
        return Err("项目目录不能为空".to_string());
    }
    {
        let cfg = state.config.read().await;
        check_agent_dispatch_allowed_for(&state,&cfg, &agent, custom_agent_command(&cfg, &agent).is_some())?;
    }
    if crate::commands::aureole_agent::is_native(&agent) {
        let cfg = state.config.read().await;
        if !crate::plugins::gateway::available(&cfg.plugins) {
            return Err("请先配置模型网关".into());
        }
        if !Path::new(&cwd).is_dir() { return Err("Aureole 项目目录不存在".into()); }
    }
    let now = now_ms();
    static NATIVE_SESSIONS: AtomicU64 = AtomicU64::new(1);
    let native = crate::commands::aureole_agent::is_native(&agent);
    let id = if native {
        format!("chat-native-{now}-{}", NATIVE_SESSIONS.fetch_add(1, Ordering::Relaxed))
    } else { format!("chat-{}-{now}", now % 100_000) };
    let session = AgentChatSession {
        id: id.clone(),
        agent: normalize_agent_key(&agent),
        agent_session_id: Some(if native { id } else { format!("hub-{}-{now}", now % 1_000_000) }),
        prior_session_id: None,
        handoff: None,
        transport: None,
        registry_id: None,
        cwd: cwd.clone(),
        model: model.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string),
        thinking: thinking.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string),
        title: title
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("{} · {}", normalize_agent_key(&agent), cwd.split(['\\', '/']).last().unwrap_or(&cwd))),
        created_ms: now,
        updated_ms: now,
    };
    update_agent_sessions(state, |sessions| {
        sessions.insert(0, session.clone());
        Ok(())
    })
    .await?;
    crate::agent_hooks::session_event(app, &session, true);
    Ok(session)
}

#[tauri::command]
pub async fn herdr_agent_create(
    app: AppHandle,
    state: State<'_, AppState>,
    agent: String,
    cwd: String,
    title: Option<String>,
    model: Option<String>,
    thinking: Option<String>,
) -> Result<AgentChatSession, String> {
    create_agent_session_internal(&app, &state, agent, cwd, title, model, thinking).await
}

#[tauri::command]
pub async fn herdr_agent_fork(
    app: AppHandle,
    state: State<'_, AppState>,
    session_id: String,
    title: String,
) -> Result<AgentChatSession, String> {
    let source = if let Some(history_id) = session_id.strip_prefix("past:") {
        let history_id = history_id.to_owned();
        tauri::async_runtime::spawn_blocking(move || {
            crate::commands::transcripts::list_history_sessions(None, 0)
                .into_iter().find(|row| row.id == history_id)
                .map(|row| AgentChatSession {
                    agent: row.agent,
                    cwd: row.cwd,
                    agent_session_id: Some(row.session_id),
                    model: row.model,
                    ..Default::default()
                })
        }).await.map_err(|e| e.to_string())?
    } else {
        state.agent_sessions.read().await.iter().find(|s| s.id == session_id).cloned()
    }.ok_or("找不到原会话，请刷新列表")?;
    if source.transport.as_deref() == Some(crate::commands::approvals::acp::TRANSPORT) {
        return Err("ACP 会话暂不支持从这里创建原生 CLI 分支。".into());
    }
    {
        let cfg = state.config.read().await;
        check_agent_dispatch_allowed_for(&state,&cfg, &source.agent, false)?;
    }
    let provider=crate::plugins::packages::adapters::find(&state,&source.agent).ok_or("该会话未安装支持分支的适配器")?;
    let parent=source.agent_session_id.as_deref().filter(|s|!s.is_empty()).ok_or("尚未关联原生会话")?;
    let cli=provider.config["cli_path"].as_str().filter(|s|!s.is_empty());
    let native_id:String=crate::plugins::packages::adapters::request(&provider,"agent.fork",json!({"parent":parent,"cwd":source.cwd,"cli":cli})).await?;
    if native_id.is_empty() || native_id==parent{return Err("适配器未返回独立的分支编号".into())}
    let now = now_ms();
    let session = AgentChatSession {
        id: format!("chat-fork-{native_id}"),
        agent_session_id: Some(native_id),
        title: title.trim().chars().take(200).collect(),
        created_ms: now,
        updated_ms: now,
        handoff: None,
        ..source
    };
    update_agent_sessions(&state, |sessions| {
        sessions.insert(0, session.clone());
        Ok(())
    }).await.map_err(|e| format!("分支已在 Codex 创建，但面板保存失败。请刷新历史记录。{e}"))?;
    crate::agent_hooks::session_event(&app, &session, true);
    Ok(session)
}

#[tauri::command]
pub async fn herdr_agent_delete(app: AppHandle, state: State<'_, AppState>, id: String) -> Result<(), String> {
    let native = state.agent_sessions.read().await.iter().any(|s| s.id == id && crate::commands::aureole_agent::is_native(&s.agent));
    if native && crate::commands::run_control::herdr_running_turns()?.iter().any(|t|
        serde_json::to_value(t).ok().and_then(|v| v["session_id"].as_str().map(str::to_owned)).as_deref()==Some(&id)) {
        return Err("请先停止原生会话，完成当前轮次后再删除".into());
    }
    if let Ok(turns) = crate::commands::run_control::herdr_running_turns() {
        for turn in turns {
            if let Ok(val) = serde_json::to_value(&turn) {
                let matches_session =
                    val.get("session_id").and_then(Value::as_str) == Some(id.as_str());
                let stopping = val.get("stopping").and_then(Value::as_bool).unwrap_or(false);
                if matches_session && !stopping {
                    if let Some(run_id) = val.get("run_id").and_then(Value::as_str) {
                        let _ = crate::commands::run_control::herdr_cancel_turn(id.clone(), run_id.to_string());
                    }
                }
            }
        }
    }
    if native {
        crate::commands::aureole_agent::delete(&state.config_path, &id)?;
        crate::commands::aureole_state::delete(&state.config_path, &id)?;
    }
    if let Some(owner)=state.package_registry.get("iris"){
        owner.call("service",json!({"service":"widgets.delete","params":{"session_id":&id}})).await?;
    }
    let deleted = update_agent_sessions(&state, |sessions| {
        let Some(index) = sessions.iter().position(|s| s.id == id) else { return Ok(None); };
        let removed = sessions.remove(index);
        let mut previous = removed.handoff.as_ref().map(|h| h.previous_id.clone());
        while let Some(prior) = previous {
            let Some(index) = sessions.iter().position(|s| s.id == prior) else { break; };
            let row = sessions.remove(index);
            previous = row.handoff.map(|h| h.previous_id);
        }
        Ok(Some(removed))
    }).await?;
    crate::commands::approvals::acp::close_session(&state, &id).await;
    if let Some(session) = deleted {
        crate::agent_hooks::session_event(&app, &session, false);
    }
    Ok(())
}

/// Delete a past conversation's transcript file from the agent's session store.
#[tauri::command]
pub async fn herdr_agent_history_delete(path: String) -> Result<(), String> {
    crate::commands::transcripts::delete_history_session(Path::new(path.trim()))
}

#[tauri::command]
pub async fn herdr_agent_rename(
    state: State<'_, AppState>,
    id: String,
    title: String,
) -> Result<(), String> {
    let title = title.trim().to_string();
    update_agent_sessions(&state, |sessions| {
        let s = sessions
            .iter_mut()
            .find(|s| s.id == id)
            .ok_or_else(|| "找不到会话".to_string())?;
        s.title = title;
        Ok(())
    })
    .await
}

/// Stable per-room-per-member pi session id, so relay members keep context.
pub fn agent_turn_session_id_for_room(room_id: &str, agent_type: &str) -> String {
    format!("swarm-{}-{}", room_id, normalize_agent_key(agent_type))
}

