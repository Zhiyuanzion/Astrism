use super::*;

// ---------------------------------------------------------------- commands --

#[tauri::command]
pub async fn herdr_status(state: State<'_, AppState>) -> Result<Value, String> {
    let res = herdr_request(&state, "server.status", json!({}), Duration::from_secs(4)).await?;
    if !res.is_object() {
        return Err("herdr 心跳响应格式无效".to_string());
    }
    Ok(json!({
        "online": true,
        "version": res["version"],
        "core_name": res["core"]["name"],
        "live": res["live"],
        "finished": res["finished"],
    }))
}

#[tauri::command]
pub async fn herdr_list_terminals(
    state: State<'_, AppState>,
    all: Option<bool>,
) -> Result<Vec<HerdrSession>, String> {
    let include_finished = all.unwrap_or(false);
    let facts = list_terminal_facts(&state, include_finished).await?;
    Ok(facts.iter().map(session_from_terminal).collect())
}

#[tauri::command]
pub async fn herdr_get_conversation(
    state: State<'_, AppState>,
    terminal: String,
) -> Result<HerdrConversationDetail, String> {
    let tid = validate_terminal_id(&terminal)?;
    let res = herdr_request(
        &state,
        "terminal.read",
        json!({"terminal": tid, "lines": 500}),
        Duration::from_secs(15),
    )
    .await?;
    let text = res["text"].as_str().unwrap_or_default().to_string();
    let terminals = list_terminal_facts(&state, true).await?;
    let term = terminals
        .iter()
        .find(|t| t["address"].as_str() == Some(tid))
        .cloned()
        .unwrap_or_else(|| json!({}));
    let session = session_from_terminal(&term);
    Ok(HerdrConversationDetail {
        id: session.id.clone(),
        title: session.title.clone(),
        agent_type: session.agent.clone(),
        model: session.model.clone(),
        total_turns: 1,
        turns: vec![HerdrTurn {
            id: format!("turn-{}", now_ms()),
            role: "assistant".to_string(),
            timestamp: session.updated_at.clone(),
            blocks: vec![HerdrTurnBlock {
                block_type: "text".to_string(),
                text: Some(if text.trim().is_empty() {
                    "（终端暂无输出）".to_string()
                } else {
                    text
                }),
                tool_use_id: None,
                tool_name: None,
                input_preview: None,
                output_preview: None,
                is_error: false,
            }],
        }],
    })
}

#[tauri::command]
pub async fn herdr_get_transcript(
    state: State<'_, AppState>,
    terminal: String,
) -> Result<Value, String> {
    let tid = validate_terminal_id(&terminal)?;
    let term = herdr_request(
        &state,
        "terminal.get",
        json!({"terminal": tid}),
        Duration::from_secs(10),
    )
    .await?;
    let session = session_from_terminal(&term);
    let agent = crate::commands::transcripts::agent_key_for_terminal(&term);
    let created_ms = term["created_ms"].as_u64().unwrap_or_else(now_ms);
    let state_word = term["status"]["state"].as_str();
    match crate::commands::transcripts::load_detail(
        &agent,
        &session.project,
        created_ms,
        &session.title,
        state_word,
    ) {
        Some(transcript) => Ok(json!({
            "available": true,
            "source": transcript.source,
            "session_id": transcript.session_id,
            "path": transcript.path.to_string_lossy(),
            "activity": transcript.activity,
            "detail": transcript.detail,
        })),
        None => Ok(json!({
            "available": false,
            "agent": agent,
            "activity": "",
            "reason": if agent.is_empty() {
                "该终端不是可识别的 agent"
            } else {
                "未找到该 agent 的转录文件"
            },
        })),
    }
}

/// Activity for every live agent pane: needs_input / working / done.
#[tauri::command]
pub async fn herdr_activity_scan(state: State<'_, AppState>) -> Result<Value, String> {
    let facts = list_terminal_facts(&state, false).await?;
    let mut rows = Vec::new();
    for term in facts {
        let agent = crate::commands::transcripts::agent_key_for_terminal(&term);
        if agent.is_empty() {
            continue;
        }
        let session = session_from_terminal(&term);
        let created_ms = term["created_ms"].as_u64().unwrap_or_else(now_ms);
        let state_word = term["status"]["state"].as_str();
        if let Some((activity, session_id)) = crate::commands::transcripts::load_activity(
            &agent,
            &session.project,
            created_ms,
            state_word,
        ) {
            rows.push(json!({
                "terminal": session.id,
                "agent": agent,
                "activity": activity,
                "session_id": session_id,
                "model": session.model,
            }));
        }
    }
    Ok(json!(rows))
}

/// Alma-style notifications: poll pane transcripts and announce the
/// transitions that need a human (blocked on a question, turn finished).
pub async fn activity_notify_loop(app: AppHandle) {
    use tauri_plugin_notification::NotificationExt;
    let mut last: HashMap<String, String> = HashMap::new();
    loop {
        tokio::time::sleep(Duration::from_secs(5)).await;
        let state = app.state::<AppState>();
        let Ok(facts) = list_terminal_facts(&state, false).await else {
            continue;
        };
        for term in facts {
            let agent = crate::commands::transcripts::agent_key_for_terminal(&term);
            if agent.is_empty() {
                continue;
            }
            let session = session_from_terminal(&term);
            let created_ms = term["created_ms"].as_u64().unwrap_or_else(now_ms);
            let state_word = term["status"]["state"].as_str();
            let Some((activity, _)) = crate::commands::transcripts::load_activity(
                &agent,
                &session.project,
                created_ms,
                state_word,
            ) else {
                continue;
            };
            let previous = last.insert(session.id.clone(), activity.clone());
            if previous.as_deref() == Some(activity.as_str()) {
                continue;
            }
            let title = match activity.as_str() {
                "needs_input" => "Agent 等待你的输入",
                "done" => "Agent 已完成",
                _ => continue,
            };
            let body = format!("{} · {}", session.title, session.project);
            let _ = app.notification().builder().title(title).body(body).show();
            let _ = app.emit(
                "herdr-activity",
                json!({"terminal": session.id, "activity": activity}),
            );
        }
    }
}

/// Every past conversation found in the installed agents' session stores.
#[tauri::command]
pub async fn herdr_list_agent_sessions(
    app: AppHandle,
    agent: Option<String>,
    limit: Option<u32>,
) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let rows = crate::commands::transcripts::list_managed_history(agent.as_deref(), limit.unwrap_or(0) as usize, |rows| {
            let state = app.state::<AppState>();
            let mut chats = state.agent_sessions.blocking_write();
            crate::commands::transcripts::link_managed(rows, &mut chats);
        });
        serde_json::to_value(rows).map_err(|e| format!("序列化历史会话失败: {e}"))
    }).await.map_err(|e|format!("读取历史失败：{e}"))?
}

#[tauri::command]
pub async fn herdr_message_pages(
    requests: Vec<crate::commands::transcripts::message_pages::Request>,
    query: Option<String>,
) -> Result<Vec<crate::commands::transcripts::message_pages::Page>, String> {
    tauri::async_runtime::spawn_blocking(move || crate::commands::transcripts::message_pages::load(requests, query))
        .await.map_err(|e| format!("读取对话正文失败：{e}"))?
}

fn history_response(
    result: Option<(crate::commands::transcripts::PaneTranscript, crate::commands::transcripts::HistoryPage)>,
) -> Value {
    let Some((transcript, page)) = result else {
        return json!({"available": false, "reason": "未找到匹配的历史转录或记录已发生变化"});
    };
    json!({
        "available": true,
        "source": transcript.source,
        "session_id": transcript.session_id,
        "path": transcript.path.to_string_lossy(),
        "activity": transcript.activity,
        "detail": transcript.detail,
        "page": page,
    })
}

#[tauri::command]
pub async fn herdr_get_agent_session(
    path: String,
    limit: Option<usize>,
    snapshot_end: Option<u64>,
) -> Result<Value, String> {
    let path_buf = PathBuf::from(&path);
    if crate::commands::transcripts::session_agent_for_path(&path_buf).is_none() {
        return Err("只能读取 agent 会话目录下的转录文件".to_string());
    }
    tauri::async_runtime::spawn_blocking(move || {
        history_response(crate::commands::transcripts::load_session_path(&path_buf, limit, snapshot_end))
    }).await.map_err(|e| format!("读取历史失败：{e}"))
}

pub(super) fn validate_continue_target(agent: &str, session_id: &str, cwd: &str) -> Result<(), String> {
    let Some(spec) = crate::plugins::agents::spec_for(agent) else {
        return Err(format!("该 agent 暂不支持续聊: {agent}"));
    };
    if !spec.supports_continue {
        return Err(format!("该 agent 暂不支持续聊: {agent}"));
    }
    if session_id.trim().is_empty() {
        return Err("该会话缺少 session id，无法续聊".to_string());
    }
    if spec.continue_requires_cwd && cwd.trim().is_empty() {
        return Err("该会话缺少 session id 或工作目录，无法续聊".to_string());
    }
    Ok(())
}

/// Continue a stored agent session from its transcript file (past-conversation chat).
#[tauri::command]
pub async fn herdr_continue_agent_session(
    app: AppHandle,
    state: State<'_, AppState>,
    path: String,
    prompt: String,
    model: Option<String>,
    thinking: Option<String>,
    attachments: Option<Vec<String>>,
    approval_mode: Option<String>,
) -> Result<Value, String> {
    let path_buf = PathBuf::from(&path);
    let target = crate::commands::transcripts::session_target(&path_buf)
        .ok_or_else(|| "找不到该会话的 agent 信息".to_string())?;
    validate_continue_target(&target.agent, &target.session_id, &target.cwd)?;
    if state.agent_sessions.read().await.iter().any(|row| {
        row.transport.as_deref() == Some(ACP_TRANSPORT)
            && row.agent_session_id.as_deref() == Some(target.session_id.as_str())
            && crate::plugins::agents::canonical_key(&row.agent)
                == crate::plugins::agents::canonical_key(&target.agent)
    }) {
        return Err("这个会话已由 Herdr + ACP 持有，请回到原对话继续。".into());
    }
    let effective_model = model
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let effective_thinking = thinking
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let session = AgentChatSession {
        id: format!("past:{}:{path}", target.agent),
        agent: target.agent,
        agent_session_id: Some(target.session_id),
        prior_session_id: None,
        transport: None,
        registry_id: None,
        cwd: target.cwd,
        title: target.title,
        model: effective_model,
        thinking: effective_thinking,
        created_ms: 0,
        updated_ms: 0,
    };
    dispatch_chat_turn(
        &app, &state, &session, &prompt, session.model.as_deref(),
        session.thinking.as_deref(), attachments, approval_mode,
    ).await
}

/// Past transcript behind a panel-owned chat session (loaded after restart).
#[tauri::command]
pub async fn herdr_get_chat_transcript(
    state: State<'_, AppState>,
    session_id: String,
    limit: Option<usize>,
    snapshot_end: Option<u64>,
) -> Result<Value, String> {
    let session = state
        .agent_sessions
        .read()
        .await
        .iter()
        .find(|s| s.id == session_id)
        .cloned();
    let Some(session) = session else {
        return Ok(json!({"available": false, "reason": "会话不存在"}));
    };
    if crate::commands::native_agent::is_native(&session.agent) {
        return crate::commands::native_agent::history(&state.config_path, &session, limit, snapshot_end);
    }
    let agent = normalize_agent_key(&session.agent);
    tauri::async_runtime::spawn_blocking(move || {
        history_response(crate::commands::transcripts::load_chat_session_history(
            &agent, &session.cwd, session.agent_session_id.as_deref(), session.created_ms,
            limit, snapshot_end,
        ))
    }).await.map_err(|e| format!("读取历史失败：{e}"))
}

#[tauri::command]
pub async fn herdr_send_prompt(
    state: State<'_, AppState>,
    terminal: String,
    prompt: String,
    wait: Option<bool>,
    timeout_secs: Option<u64>,
) -> Result<Value, String> {
    let tid = validate_terminal_id(&terminal)?;
    let text = prompt.trim();
    if text.is_empty() {
        return Err("指令内容不能为空".to_string());
    }
    let mut params = json!({"terminal": tid, "text": text, "caller": "astrism"});
    if wait.unwrap_or(false) {
        params["wait"] = json!(true);
        params["timeout"] = json!(timeout_secs.unwrap_or(DEFAULT_WAIT_SECS));
    }
    herdr_request(&state, "terminal.send", params, Duration::from_secs(timeout_secs.unwrap_or(DEFAULT_WAIT_SECS) + 15)).await
}

#[tauri::command]
pub async fn herdr_run_agent(
    state: State<'_, AppState>,
    agent_type: String,
    working_dir: Option<String>,
    model: Option<String>,
    wait: Option<bool>,
) -> Result<Value, String> {
    let address = run_agent_terminal(&state, &agent_type, working_dir.as_deref(), model.as_deref()).await?;
    if wait.unwrap_or(false) {
        let _ = herdr_request(
            &state,
            "terminal.wait",
            json!({"terminal": address, "timeout": 60}),
            Duration::from_secs(70),
        )
        .await;
    }
    Ok(json!({"address": address}))
}

#[tauri::command]
pub async fn herdr_interrupt(state: State<'_, AppState>, terminal: String) -> Result<Value, String> {
    let tid = validate_terminal_id(&terminal)?;
    herdr_request(&state, "terminal.interrupt", json!({"terminal": tid}), Duration::from_secs(10)).await
}

#[tauri::command]
pub async fn herdr_kill(state: State<'_, AppState>, terminal: String) -> Result<Value, String> {
    let tid = validate_terminal_id(&terminal)?;
    herdr_request(&state, "terminal.kill", json!({"terminal": tid}), Duration::from_secs(10)).await
}

#[tauri::command]
pub async fn herdr_rpc(
    state: State<'_, AppState>,
    method: String,
    params: Option<Value>,
) -> Result<Value, String> {
    let method = method.trim();
    if !RPC_ALLOWLIST.contains(&method) {
        return Err(format!("herdr 不允许调用方法: {method}"));
    }
    if !method
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '.')
    {
        return Err("herdr 方法名包含非法字符".to_string());
    }
    herdr_request(&state, method, params.unwrap_or_else(|| json!({})), Duration::from_secs(20)).await
}

/// Open the terminal in a real console window via `hc attach`.
#[tauri::command]
pub async fn herdr_open_native(
    state: State<'_, AppState>,
    terminal: String,
    hc_path: Option<String>,
) -> Result<(), String> {
    let tid = validate_terminal_id(&terminal)?;
    let configured = match hc_path.filter(|s| !s.trim().is_empty()) {
        Some(path) => path,
        None => state.config.read().await.herdr_hc_path.clone(),
    };
    let target = super::HerdrTarget::current(&configured);
    let hc = resolve_hc_path(&target.configured)?;
    #[cfg(target_os = "windows")]
    {
        let mut command = std::process::Command::new("cmd");
        target.configure_hc_environment(&mut command);
        command.args([
                "/c",
                "start",
                "herdr attach",
                hc.to_string_lossy().as_ref(),
                "attach",
                tid,
            ])
            .spawn()
            .map_err(|e| format!("无法打开终端窗口: {e}"))?;
        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        let mut command = std::process::Command::new(&hc);
        target.configure_hc_environment(&mut command);
        command.args(["attach", tid])
            .spawn()
            .map_err(|e| format!("无法打开终端窗口: {e}"))?;
        Ok(())
    }
}

#[tauri::command]
pub async fn herdr_subscribe_stream(
    app: AppHandle,
    state: State<'_, AppState>,
    terminal: String,
) -> Result<(), String> {
    let tid = validate_terminal_id(&terminal)?.to_string();
    state.herdr.ensure_events_loop(app.clone()).await;
    state.herdr.start_watch(app, tid).await;
    Ok(())
}

#[tauri::command]
pub async fn herdr_unsubscribe_stream(state: State<'_, AppState>) -> Result<(), String> {
    state.herdr.stop_watch().await;
    Ok(())
}
