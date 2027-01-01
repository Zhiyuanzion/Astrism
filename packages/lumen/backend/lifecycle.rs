use super::*;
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
        if sid_clean.is_empty() {
            "proj"
        } else {
            sid_clean
        },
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

    guard.insert(key, now);
    true
}

pub async fn dispatch(config: &Path, settings: &Value, cfg: &Config, p: &Value) -> Reply {
    let text = |k: &str| p[k].as_str().unwrap_or("");
    let cwd = text("cwd");
    let sid = text("session_id");
    let agent = text("agent");
    let e = text("event");
    let result = text("result");
    if e == "SessionStart" && !sid.is_empty() {
        let s = load_session_state(config, sid, cwd);
        if s.updated_at_ms == 0 {
            save_session_state(config, &s)?;
        }
    }
    if matches!(e, "SessionStart" | "TurnEnd")
        && bool_setting(&settings["auto_track_git"], true)
        && !cwd.is_empty()
        && should_refresh_git(cwd)
    {
        let path = config.to_owned();
        let cwd = cwd.to_owned();
        let s = tokio::task::spawn_blocking(move || refresh_git_status(&path, &cwd))
            .await
            .map_err(|e| e.to_string())??;
        let _ = astrism_runtime::emit(EVENT_UPDATED, json!(s));
    }
    if e == "ToolCall" && p["native"] != true {
        if let Some(s) = handle_tool_call_hook(config, sid, agent, cwd, text("tool"), result) {
            let _ = astrism_runtime::emit(EVENT_UPDATED, json!(s));
        }
    } else if e == "SessionEnd" {
        if let Some(s) = handle_session_end_hook(config, sid, agent, cwd) {
            let _ = astrism_runtime::emit(EVENT_UPDATED, json!(s));
        }
    }
    let mode = settings["fill_mode"].as_str().unwrap_or("agent");
    if e == "AureoleCompacted"
        && result != "cancelled"
        && matches!(mode, "model" | "both")
        && !sid.is_empty()
    {
        let session =
            compression::synthesize(config, settings, cfg, "synthesizeSession", p).await?;
        if session.get("skipped").is_none() && !cwd.is_empty() {
            let project =
                compression::synthesize(config, settings, cfg, "synthesizeProject", p).await?;
            let _ = astrism_runtime::emit(EVENT_UPDATED, project);
        }
    }
    Ok(Value::Null)
}
pub fn start(path: PathBuf, settings: Value) {
    static STARTED: OnceLock<()> = OnceLock::new();
    if STARTED.set(()).is_err() || !bool_setting(&settings["auto_track_git"], true) {
        return;
    }
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(10)).await;
        loop {
            if let Ok(sessions) = astrism_runtime::host("session.list", json!({})).await {
                if let Some(cwd) = sessions
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|s| s["cwd"].as_str().is_some_and(|s| !s.trim().is_empty()))
                    .max_by_key(|s| s["updated_ms"].as_u64())
                    .and_then(|s| s["cwd"].as_str())
                    .map(str::to_owned)
                {
                    let path = path.clone();
                    let _ = tokio::task::spawn_blocking(move || {
                        let before = load_project_state(&path, &cwd);
                        if let Ok(after) = refresh_git_status(&path, &cwd) {
                            if before.project_status.branch != after.project_status.branch
                                || before.project_status.dirty_files
                                    != after.project_status.dirty_files
                                || before.project_status.recent_commits
                                    != after.project_status.recent_commits
                            {
                                let _ = astrism_runtime::emit(EVENT_UPDATED, json!(after));
                            }
                        }
                    })
                    .await;
                }
            }
            tokio::time::sleep(Duration::from_secs(BACKGROUND_POLL_SECS)).await;
        }
    });
}
