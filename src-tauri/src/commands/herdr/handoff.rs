//! One visible conversation, independent native sessions. A retired segment is
//! snapshotted once for display; the new agent receives only real user text.
use super::*;
use crate::commands::agents::wire::AgentHandoff;
use std::collections::HashSet;
use std::sync::{LazyLock, Weak};

static GATES: LazyLock<StdMutex<HashMap<String, Weak<AsyncMutex<()>>>>> =
    LazyLock::new(|| StdMutex::new(HashMap::new()));

pub(super) fn gate(id: &str) -> Arc<AsyncMutex<()>> {
    let mut gates = GATES.lock().unwrap_or_else(|e| e.into_inner());
    gates.retain(|_, lock| lock.strong_count() > 0);
    if let Some(lock) = gates.get(id).and_then(Weak::upgrade) {
        return lock;
    }
    let lock = Arc::new(AsyncMutex::new(()));
    gates.insert(id.into(), Arc::downgrade(&lock));
    lock
}

fn archive_path(state: &AppState, id: &str) -> Result<PathBuf, String> {
    if !id.starts_with("chat-") || id.contains(['/', '\\', ':']) {
        return Err("无效会话编号".into());
    }
    Ok(state
        .config_path
        .parent()
        .ok_or("配置目录不存在")?
        .join("agent-handoffs")
        .join(format!("{id}.json")))
}

#[derive(Serialize, Deserialize)]
struct Archive {
    agent: String,
    model: Option<String>,
    turns: Vec<HerdrTurn>,
    #[serde(default)]
    retrying: bool,
}

fn prefix(id: &str) -> String {
    format!("<astrism_handoff id=\"{id}\">\n")
}

const CLOSE: &str = "\n</astrism_handoff>\n";

/// Only strip the envelope generated for this particular segment. The native
/// transcript remains byte-for-byte as written by its own agent.
pub(crate) fn clean_handoff_history(id: &str, turns: &mut [HerdrTurn]) {
    let start = prefix(id);
    for turn in turns.iter_mut().filter(|t| t.role == "user") {
        for block in turn.blocks.iter_mut().filter(|b| b.block_type == "text") {
            if let Some(text) = block.text.as_ref() {
                if let Some((_, actual)) =
                    text.strip_prefix(&start).and_then(|s| s.split_once(CLOSE))
                {
                    block.text = Some(actual.to_owned());
                }
            }
        }
    }
}

fn user_messages(turns: &[HerdrTurn]) -> Vec<String> {
    turns
        .iter()
        .filter(|t| t.role == "user")
        .filter_map(|t| {
            let text = t
                .blocks
                .iter()
                .filter(|b| b.block_type == "text")
                .filter_map(|b| b.text.as_deref())
                .collect::<Vec<_>>()
                .join("\n");
            (!text.trim().is_empty()).then_some(text)
        })
        .collect()
}

async fn read_segment(
    state: &AppState,
    session: &AgentChatSession,
) -> Result<Vec<HerdrTurn>, String> {
    if crate::commands::aureole_agent::is_native(&session.agent) {
        return crate::commands::aureole_agent::load(&state.config_path, &session.id);
    }
    let session = session.clone();
    tauri::async_runtime::spawn_blocking(move || {
        match crate::commands::transcripts::load_chat_session_history(
            &session.agent,
            &session.cwd,
            session.agent_session_id.as_deref(),
            session.created_ms,
            None,
            None,
        ) {
            Some((record, page)) if !page.byte_clipped => Ok(record.detail.turns),
            Some(_) => Err("无法完整读取会话历史".into()),
            None if session
                .agent_session_id
                .as_deref()
                .is_none_or(|id| id.starts_with("hub-")) =>
            {
                Ok(Vec::new())
            }
            None => Err("未找到原 Agent 的历史记录".into()),
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

async fn predecessors(
    state: &AppState,
    session: &AgentChatSession,
) -> Result<Vec<Archive>, String> {
    let sessions = state.agent_sessions.read().await;
    let mut previous = session.handoff.as_ref().map(|h| h.previous_id.clone());
    let mut seen = HashSet::new();
    let mut archives = Vec::new();
    while let Some(id) = previous {
        if !seen.insert(id.clone()) {
            return Err("会话交接链接循环".into());
        }
        let row = sessions
            .iter()
            .find(|s| s.id == id && s.cwd == session.cwd)
            .ok_or("找不到原 Agent 会话")?;
        let raw = std::fs::read(archive_path(state, &id)?).map_err(|e| e.to_string())?;
        archives.push(serde_json::from_slice(&raw).map_err(|e| e.to_string())?);
        previous = row.handoff.as_ref().map(|h| h.previous_id.clone());
    }
    archives.reverse();
    Ok(archives)
}

pub(super) async fn prepare_prompt(
    state: &AppState,
    session: &AgentChatSession,
    prompt: &str,
) -> Result<String, String> {
    if session.handoff.as_ref().is_none_or(|h| h.sent) {
        return Ok(prompt.into());
    }
    // A failed first turn may already have created a native transcript. If
    // the native conversation contains our handoff, it already has context.
    if let Ok(turns) = read_segment(state, session).await {
        let marker = prefix(&session.id);
        if turns
            .iter()
            .filter(|t| t.role == "user")
            .flat_map(|t| &t.blocks)
            .any(|b| b.text.as_deref().is_some_and(|s| s.starts_with(&marker)))
        {
            return Ok(prompt.into());
        }
    }
    let mut messages = Vec::new();
    for archive in predecessors(state, session).await? {
        let mut inputs = user_messages(&archive.turns);
        if archive.retrying && !messages.is_empty() && messages.last() == inputs.first() {
            inputs.remove(0);
        }
        messages.extend(inputs);
    }
    if session.handoff.as_ref().is_some_and(|h| h.retrying)
        && messages.last().is_some_and(|last| last == prompt)
    {
        messages.pop();
    }
    format_prompt(
        &session.id,
        &messages,
        prompt,
        session.handoff.as_ref().is_some_and(|h| h.retrying),
    )
}

fn format_prompt(
    id: &str,
    messages: &[String],
    prompt: &str,
    continuation: bool,
) -> Result<String, String> {
    if messages.is_empty() && !continuation {
        return Ok(prompt.into());
    }
    let history = serde_json::to_string(messages).map_err(|e| e.to_string())?;
    let note = if continuation {
        "The previous agent stopped because its quota was exhausted. Continue the current user task. First inspect the actual workspace, running processes and relevant operation state; earlier work may already have been completed. Continue from that state rather than executing the task from scratch.\n"
    } else {
        ""
    };
    Ok(format!("{}{note}Previous user messages, in chronological order (JSON array):\n{history}{CLOSE}{prompt}",prefix(id)))
}

/// Display old turns at their original position with their actual segment
/// attribution. Never replace a native conversation's identity or history.
pub(super) async fn merge_history(
    state: &AppState,
    session: &AgentChatSession,
    mut current: Value,
) -> Result<Value, String> {
    let mut turns = Vec::new();
    for archive in predecessors(state, session).await? {
        for turn in archive.turns {
            let mut value = json!(turn);
            value["agent"] = json!(archive.agent);
            value["model"] = json!(archive.model);
            turns.push(value);
        }
    }
    if current["page"]["byte_clipped"] == true {
        return Err("无法完整读取当前会话历史".into());
    }
    if current["available"] != true && session.handoff.as_ref().is_some_and(|h| h.sent) {
        return Err("未找到当前 Agent 的历史记录".into());
    }
    let mut tail: Vec<HerdrTurn> = if current["available"] == true {
        serde_json::from_value(current["detail"]["turns"].clone()).map_err(|e| e.to_string())?
    } else {
        Vec::new()
    };
    clean_handoff_history(&session.id, &mut tail);
    turns.extend(tail.into_iter().map(|turn| {
        let mut value = json!(turn);
        value["agent"] = json!(session.agent);
        value["model"] = json!(session.model);
        value
    }));
    let usage = current["detail"]["context_usage"].take();
    current["available"] = json!(true);
    current["detail"] = json!({"id":session.id,"title":session.title,"agent_type":session.agent,"model":session.model,
        "turns":turns,"total_turns":turns.len(),"context_usage":usage});
    current["page"] = json!({"snapshot_end":turns.len(),"byte_clipped":false,"next_limit":null});
    Ok(current)
}

#[tauri::command]
pub async fn herdr_agent_switch(
    app: AppHandle,
    state: State<'_, AppState>,
    session_id: String,
    agent: String,
    model: Option<String>,
    thinking: Option<String>,
    retrying: Option<bool>,
) -> Result<AgentChatSession, String> {
    let lock = gate(&session_id);
    let _guard = lock.try_lock().map_err(|_| "请先结束当前轮次")?;
    if crate::commands::run_control::herdr_running_turns()?
        .iter()
        .any(|t| t.session_id == session_id)
    {
        return Err("请先结束当前轮次".into());
    }
    let source = {
        let rows = state.agent_sessions.read().await;
        if rows.iter().any(|s| {
            s.handoff
                .as_ref()
                .is_some_and(|h| h.previous_id == session_id)
        }) {
            return Err("此 Agent 已交接，请选择当前会话".into());
        }
        rows.iter()
            .find(|s| s.id == session_id)
            .cloned()
            .ok_or("会话不存在")?
    };
    {
        let cfg = state.config.read().await;
        check_agent_dispatch_allowed_for(
            &state,
            &cfg,
            &agent,
            custom_agent_command(&cfg, &agent).is_some(),
        )?;
        if crate::commands::aureole_agent::is_native(&agent)
            && !crate::plugins::gateway::available(&cfg.plugins)
        {
            return Err("请先配置模型网关".into());
        }
    }
    let mut turns = read_segment(&state, &source).await?;
    clean_handoff_history(&source.id, &mut turns);
    let archive = Archive {
        agent: source.agent.clone(),
        model: source.model.clone(),
        turns,
        retrying: source.handoff.as_ref().is_some_and(|h| h.retrying),
    };
    let path = archive_path(&state, &source.id)?;
    std::fs::create_dir_all(path.parent().ok_or("归档目录不存在")?).map_err(|e| e.to_string())?;
    crate::commands::write_atomic(
        &path,
        &serde_json::to_vec(&archive).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let now = now_ms();
    let id = format!("chat-switch-{now}-{}", NEXT.fetch_add(1, Ordering::Relaxed));
    let native = crate::commands::aureole_agent::is_native(&agent);
    let session = AgentChatSession {
        id: id.clone(),
        agent: normalize_agent_key(&agent),
        cwd: source.cwd.clone(),
        agent_session_id: Some(if native {
            id.clone()
        } else {
            format!("hub-{id}")
        }),
        model,
        thinking,
        title: source.title.clone(),
        created_ms: now,
        updated_ms: now,
        handoff: Some(AgentHandoff {
            previous_id: source.id.clone(),
            conversation_id: source
                .handoff
                .as_ref()
                .map(|h| h.conversation_id.clone())
                .unwrap_or(source.id.clone()),
            sent: false,
            retrying: retrying.unwrap_or(false),
        }),
        ..Default::default()
    };
    update_agent_sessions(&state, |sessions| {
        if !sessions.iter().any(|s| s.id == source.id)
            || sessions.iter().any(|s| {
                s.handoff
                    .as_ref()
                    .is_some_and(|h| h.previous_id == source.id)
            })
        {
            return Err("当前会话已变化".into());
        }
        sessions.insert(0, session.clone());
        Ok(())
    })
    .await?;
    crate::commands::approvals::acp::close_session(&state, &source.id).await;
    crate::agent_hooks::session_event(&app, &source, false);
    crate::agent_hooks::session_event(&app, &session, true);
    Ok(session)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn turn(role: &str, text: &str) -> HerdrTurn {
        serde_json::from_value(json!({"id":"id","role":role,"timestamp":null,"blocks":[{"block_type":"text","text":text,
            "tool_use_id":null,"tool_name":null,"input_preview":null,"output_preview":null,"is_error":false}]})).unwrap()
    }
    #[test]
    fn exhausted_route_continues_against_actual_workspace_even_after_first_request() {
        let text = format_prompt("chat-next", &[], "build the feature", true).unwrap();
        assert!(text.contains("First inspect the actual workspace"));
        assert!(text.contains("rather than executing the task from scratch"));
        let mut turns = vec![turn("user", &text)];
        clean_handoff_history("chat-next", &mut turns);
        assert_eq!(user_messages(&turns), vec!["build the feature"]);
        assert_eq!(
            format_prompt("chat-next", &[], "hello", false).unwrap(),
            "hello"
        );
    }

    #[test]
    fn user_inputs_only_and_no_duplicate_injected_history() {
        let mut turns = vec![
            turn("system", "system"),
            turn("user", "first"),
            turn("assistant", "answer"),
            turn(
                "user",
                &format!("{}[]\n</astrism_handoff>\nsecond", prefix("chat-new")),
            ),
            turn("tool", "tool result"),
        ];
        clean_handoff_history("chat-new", &mut turns);
        assert_eq!(user_messages(&turns), vec!["first", "second"]);
        assert_eq!(turns[2].blocks[0].text.as_deref(), Some("answer"));
    }
}
