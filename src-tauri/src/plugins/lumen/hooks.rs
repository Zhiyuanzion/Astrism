use super::*;

pub static AUTO_SYNTH_INFLIGHT: LazyLock<Mutex<std::collections::HashSet<String>>> =
    LazyLock::new(|| Mutex::new(std::collections::HashSet::new()));

pub fn is_file_edit_tool(tool: &str) -> bool {
    let lower = tool.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return false;
    }
    matches!(
        lower.as_str(),
        "edit"
            | "write"
            | "multiedit"
            | "edit_file"
            | "write_file"
            | "apply_patch"
            | "str_replace"
            | "replace_file_content"
            | "multi_replace_file_content"
            | "create_file"
            | "delete_file"
            | "iris_edit_intent"
    ) || lower.contains("apply_edits")
        || lower.contains("edit_file")
        || lower.contains("write_file")
        || lower.contains("apply_patch")
}

pub fn normalize_edited_file_for_trail(cwd: &str, raw_path: &str) -> String {
    let trimmed = raw_path.trim().replace('\\', "/");
    if trimmed.is_empty() {
        return String::new();
    }
    let norm_cwd = cwd.trim().replace('\\', "/");
    let norm_cwd = norm_cwd.trim_end_matches('/');
    if !norm_cwd.is_empty() {
        let lower_path = trimmed.to_ascii_lowercase();
        let lower_cwd = format!("{}/", norm_cwd.to_ascii_lowercase());
        if lower_path.starts_with(&lower_cwd) {
            return trimmed[norm_cwd.len() + 1..].to_string();
        }
    }
    trimmed
}

pub fn upsert_edit_trail_vec(
    trail: &mut Vec<WorkTrailEvent>,
    event: WorkTrailEvent,
    cap: usize,
) {
    trail.retain(|e| e.id != event.id);
    trail.insert(0, event);
    trail.truncate(cap.clamp(10, 300));
}

pub fn handle_tool_call_hook(
    config_path: &Path,
    sid: &str,
    agent: &str,
    cwd: &str,
    tool: &str,
    edited_path: &str,
) -> Option<LumenState> {
    let cwd = cwd.trim();
    let edited_rel = normalize_edited_file_for_trail(cwd, edited_path);
    if !is_file_edit_tool(tool) && edited_rel.is_empty() {
        return None;
    }
    if !cwd.is_empty() {
        mark_arch_dirty(config_path, cwd);
    }

    let now = now_ms();
    let actor = if agent.trim().is_empty() {
        "agent".to_string()
    } else {
        agent.trim().to_string()
    };
    let sid_clean = sid.trim();
    let file_name = if !edited_rel.is_empty() {
        edited_rel
            .rsplit('/')
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or(&edited_rel)
            .to_string()
    } else {
        String::new()
    };
    let key_part = if !edited_rel.is_empty() {
        edited_rel.to_ascii_lowercase()
    } else {
        tool.trim().to_ascii_lowercase()
    };
    let event_id = format!(
        "edit:{}:{}",
        if sid_clean.is_empty() { "proj" } else { sid_clean },
        key_part
    );
    let title = if !file_name.is_empty() {
        format!("修改 {file_name}")
    } else {
        format!("文件改动 ({})", tool.trim())
    };
    let detail = if !edited_rel.is_empty() && edited_rel != file_name {
        edited_rel.clone()
    } else {
        String::new()
    };
    let files = if !edited_rel.is_empty() {
        vec![edited_rel.clone()]
    } else {
        Vec::new()
    };
    let ev = WorkTrailEvent {
        id: event_id,
        kind: "edit".into(),
        actor,
        title,
        detail,
        files,
        at_ms: now,
    };

    if !sid_clean.is_empty() {
        let mut s = load_session_state(config_path, sid_clean, cwd);
        if !edited_rel.is_empty() && !s.files.iter().any(|f| f.eq_ignore_ascii_case(&edited_rel)) {
            s.files.push(edited_rel.clone());
            if s.files.len() > 60 {
                let overflow = s.files.len() - 60;
                s.files.drain(0..overflow);
            }
        }
        upsert_edit_trail_vec(&mut s.trail, ev.clone(), DEFAULT_MAX_TRAIL_ITEMS);
        s.updated_at_ms = now;
        let _ = save_session_state(config_path, &s);
    }

    if cwd.is_empty() {
        return None;
    }
    let mut state = load_project_state(config_path, cwd);
    upsert_edit_trail_vec(&mut state.work_trail, ev, DEFAULT_MAX_TRAIL_ITEMS);
    state.updated_at_ms = now;
    save_project_state(config_path, &state).ok()?;
    Some(state)
}

pub fn handle_session_end_hook(
    config_path: &Path,
    sid: &str,
    agent: &str,
    cwd: &str,
) -> Option<LumenState> {
    if sid.trim().is_empty() || cwd.trim().is_empty() {
        return None;
    }
    let s = load_session_state(config_path, sid, cwd);
    let agent_name = if agent.trim().is_empty() {
        "agent"
    } else {
        agent.trim()
    };
    upsert_session_summary_trail(
        config_path,
        cwd,
        sid,
        agent_name,
        &s,
        DEFAULT_MAX_TRAIL_ITEMS,
    )
    .ok()?
}

pub static LAST_GIT_REFRESH_MS: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashMap<String, u64>>,
> = std::sync::LazyLock::new(|| std::sync::Mutex::new(std::collections::HashMap::new()));

pub const GIT_REFRESH_DEBOUNCE_MS: u64 = 3_000;

pub fn should_refresh_git(cwd: &str) -> bool {
    let key = project_hash(cwd);
    let now = now_ms();
    let mut guard = LAST_GIT_REFRESH_MS
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if let Some(&last) = guard.get(&key) {
        if now.saturating_sub(last) < GIT_REFRESH_DEBOUNCE_MS {
            return false;
        }
    }
    if guard.len() >= 256 && !guard.contains_key(&key) {
        guard.clear();
    }
    guard.insert(key, now);
    true
}

pub const AUREOLE_COMPACTED: &str = "AureoleCompacted";

pub fn should_auto_synthesize(event: &str, agent: &str, fill_mode: &str, result: &str) -> bool {
    result != "cancelled" && matches!(fill_mode, "model" | "both")
        && if crate::commands::agents::adapter_for(agent).in_process_runtime() { event == AUREOLE_COMPACTED } else { event == "TurnEnd" }
}

/// Built-in Agent lifecycle hook handler invoked from `agent_hooks.rs`.
/// Runs asynchronously and never blocks the agent turn or user hooks.
pub fn on_lifecycle_hook(
    app: &AppHandle,
    event: &str,
    sid: &str,
    agent: &str,
    cwd: &str,
    tool: &str,
    result: &str,
) {
    let event = event.to_string();
    let sid = sid.trim().to_string();
    let agent = agent.trim().to_string();
    let cwd = cwd.trim().to_string();
    let tool = tool.trim().to_string();
    let result = result.trim().to_string();
    let app_handle = app.clone();

    tauri::async_runtime::spawn(async move {
        let Some(state) = app_handle.try_state::<AppState>() else {
            return;
        };
        let plugin_cfg = {
            let cfg = state.config.read().await;
            if cfg.plugins.is_plugin_disabled(PLUGIN_ID) {
                return;
            }
            cfg.plugins.clone()
        };
        let config_path = state.config_path.clone();

        match event.as_str() {
            "SessionStart" => {
                if !sid.is_empty() {
                    let cp = config_path.clone();
                    let sid_c = sid.clone();
                    let cwd_c = cwd.clone();
                    let _ = tokio::task::spawn_blocking(move || {
                        let s = load_session_state(&cp, &sid_c, &cwd_c);
                        if s.updated_at_ms == 0 {
                            let _ = save_session_state(&cp, &s);
                        }
                    })
                    .await;
                }
                if !cwd.is_empty() && plugin_cfg.lumen().auto_track_git && should_refresh_git(&cwd) {
                    let cp = config_path.clone();
                    let cwd_c = cwd.clone();
                    if let Ok(Ok(updated)) =
                        tokio::task::spawn_blocking(move || refresh_git_status(&cp, &cwd_c)).await
                    {
                        emit_updated(&app_handle, &updated);
                    }
                }
            }
            "ToolCall" => {
                // Aureole records completed operations itself, after approval and execution.
                if crate::commands::agents::adapter_for(&agent).in_process_runtime() { return; }
                if (!cwd.is_empty() || !sid.is_empty())
                    && (is_file_edit_tool(&tool) || !result.is_empty())
                {
                    let cp = config_path.clone();
                    let sid_c = sid.clone();
                    let agent_c = agent.clone();
                    let cwd_c = cwd.clone();
                    let tool_c = tool.clone();
                    let edited_c = result.clone();
                    if let Ok(Some(updated)) = tokio::task::spawn_blocking(move || {
                        handle_tool_call_hook(&cp, &sid_c, &agent_c, &cwd_c, &tool_c, &edited_c)
                    })
                    .await
                    {
                        emit_updated(&app_handle, &updated);
                    }
                }
            }
            "TurnEnd" | AUREOLE_COMPACTED => {
                if event == "TurnEnd" && !cwd.is_empty() && plugin_cfg.lumen().auto_track_git && should_refresh_git(&cwd) {
                    let cp = config_path.clone();
                    let cwd_c = cwd.clone();
                    if let Ok(Ok(updated)) =
                        tokio::task::spawn_blocking(move || refresh_git_status(&cp, &cwd_c)).await
                    {
                        emit_updated(&app_handle, &updated);
                    }
                }
                let lc = plugin_cfg.lumen();
                let fill_mode = lc.fill_mode.as_str();
                if should_auto_synthesize(&event, &agent, fill_mode, &result) {
                    struct InflightGuard(String);
                    impl Drop for InflightGuard {
                        fn drop(&mut self) {
                            let mut guard = AUTO_SYNTH_INFLIGHT
                                .lock()
                                .unwrap_or_else(|e| e.into_inner());
                            guard.remove(&self.0);
                        }
                    }
                    let key = format!("turn:{sid}:{cwd}");
                    let acquired = {
                        let mut guard = AUTO_SYNTH_INFLIGHT
                            .lock()
                            .unwrap_or_else(|e| e.into_inner());
                        guard.insert(key.clone())
                    };
                    if acquired {
                        let _inflight_guard = InflightGuard(key);
                        let mut session_updated = false;
                        let mut synth_errors: Vec<String> = Vec::new();
                        if !sid.is_empty() {
                            match invoke(
                                &state,
                                &plugin_cfg,
                                "synthesizeSession",
                                json!({ "session_id": sid, "cwd": cwd, "auto": true }),
                            )
                            .await
                            {
                                Ok(val) => session_updated = val.get("skipped").is_none(),
                                Err(err) => synth_errors.push(format!("会话自动摘要失败：{err}")),
                            }
                        }
                        if session_updated && !cwd.is_empty() {
                            match invoke(
                                &state,
                                &plugin_cfg,
                                "synthesizeProject",
                                json!({ "cwd": cwd }),
                            )
                            .await
                            {
                                Ok(val) => {
                                    if val.get("skipped").is_none() {
                                        let _ = app_handle.emit(EVENT_UPDATED, &val);
                                    }
                                }
                                Err(err) => synth_errors.push(format!("项目状态自动合成失败：{err}")),
                            }
                        }
                        if !synth_errors.is_empty() {
                            let joined = synth_errors.join("；");
                            eprintln!("[lumen] {joined}");
                            let _ = app_handle.emit(EVENT_UPDATED, json!({ "synthesis_error": joined }));
                        }
                    }
                }
            }
            "SessionEnd" => {
                if !sid.is_empty() && !cwd.is_empty() {
                    let cp = config_path.clone();
                    let sid_c = sid.clone();
                    let cwd_c = cwd.clone();
                    let agent_c = agent.clone();
                    if let Ok(Some(updated)) = tokio::task::spawn_blocking(move || {
                        handle_session_end_hook(&cp, &sid_c, &agent_c, &cwd_c)
                    })
                    .await
                    {
                        emit_updated(&app_handle, &updated);
                    }
                }
            }
            _ => {}
        }
    });
}

