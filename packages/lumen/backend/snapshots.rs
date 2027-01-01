pub fn project_snapshot(
    config_path: &Path,
    config: &Config,
    settings: Value,
    state: &LumenState,
) -> Value {
    let active_requirements = state
        .user_requirements
        .iter()
        .filter(|r| r.status == "active")
        .count();
    let paused_requirements = state
        .user_requirements
        .iter()
        .filter(|r| r.status == "paused")
        .count();
    let done_requirements = state
        .user_requirements
        .iter()
        .filter(|r| r.status == "done")
        .count();
    let arch_dirty = state
        .arch_cache
        .as_ref()
        .and_then(|v| v.get("dirty"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let stitched_trail = stitch_project_work_trail(config_path, state, config.max_trail_items);
    let trail_count = stitched_trail.len();
    json!({
        "cwd": state.cwd,
        "project_hash": if state.cwd.trim().is_empty() { String::new() } else { project_hash(&state.cwd) },
        "project_status": state.project_status,
        "user_requirements": state.user_requirements,
        "active_work": state.active_work,
        "work_trail": stitched_trail,
        "arch_cache": state.arch_cache,
        "updated_at_ms": state.updated_at_ms,
        "settings": settings,
        "load_error": state.load_error,
        "stats": {
            "dirty_count": state.project_status.dirty_files.len(),
            "active_requirements": active_requirements,
            "paused_requirements": paused_requirements,
            "done_requirements": done_requirements,
            "trail_count": trail_count,
            "has_arch_cache": state.arch_cache.is_some(),
            "arch_dirty": arch_dirty,
        },
    })
}

pub fn session_snapshot(state: &SessionLumenState) -> Value {
    let active_requirements = state
        .requirements
        .iter()
        .filter(|r| r.status == "active")
        .count();
    let paused_requirements = state
        .requirements
        .iter()
        .filter(|r| r.status == "paused")
        .count();
    let done_requirements = state
        .requirements
        .iter()
        .filter(|r| r.status == "done")
        .count();
    json!({
        "session_id": state.session_id,
        "load_error": state.load_error,
        "safe_session_id": safe_session_id(&state.session_id),
        "cwd": state.cwd,
        "goal": state.goal,
        "summary": state.summary,
        "manual_summary": state.manual_summary,
        "summarized_turns": state.summarized_turns,
        "requirements": state.requirements,
        "active_work": state.active_work,
        "trail": state.trail,
        "files": state.files,
        "aster_checkpoint": state.aster_checkpoint,
        "updated_at_ms": state.updated_at_ms,
        "stats": {
            "active_requirements": active_requirements,
            "paused_requirements": paused_requirements,
            "done_requirements": done_requirements,
            "trail_count": state.trail.len(),
            "file_count": state.files.len(),
        },
    })
}
