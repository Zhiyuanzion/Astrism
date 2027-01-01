pub fn normalize_title_key(title: &str) -> String {
    title.trim().to_ascii_lowercase()
}

pub fn tombstone_matches(t: &RequirementTombstone, id: &str, title_key: &str) -> bool {
    (!id.is_empty() && !t.id.is_empty() && t.id == id)
        || (!title_key.is_empty() && !t.title_key.is_empty() && t.title_key == title_key)
}

pub fn is_requirement_tombstoned(
    tombstones: &[RequirementTombstone],
    id: &str,
    title: &str,
    existing_updated_at_ms: Option<u64>,
) -> bool {
    let id = id.trim();
    let title_key = normalize_title_key(title);
    tombstones.iter().any(|t| {
        if !tombstone_matches(t, id, &title_key) {
            return false;
        }
        // A strictly newer live write supersedes an older tombstone.
        !matches!(existing_updated_at_ms, Some(ts) if ts > t.deleted_at_ms)
    })
}

pub fn record_requirement_tombstone(
    tombstones: &mut Vec<RequirementTombstone>,
    id: &str,
    title: &str,
    deleted_at_ms: u64,
) {
    let id = id.trim();
    let title_key = normalize_title_key(title);
    if id.is_empty() && title_key.is_empty() {
        return;
    }
    tombstones.retain(|t| !tombstone_matches(t, id, &title_key));
    tombstones.push(RequirementTombstone {
        id: id.to_string(),
        title_key,
        deleted_at_ms,
    });
    tombstones.sort_by(|a, b| b.deleted_at_ms.cmp(&a.deleted_at_ms));
    tombstones.truncate(MAX_REQUIREMENT_TOMBSTONES);
}

pub fn next_live_write_ms(
    tombstones: &[RequirementTombstone],
    id: &str,
    title: &str,
    now: u64,
) -> u64 {
    let id = id.trim();
    let title_key = normalize_title_key(title);
    let max_matching_deleted = tombstones
        .iter()
        .filter(|t| tombstone_matches(t, id, &title_key))
        .map(|t| t.deleted_at_ms)
        .max();
    match max_matching_deleted {
        Some(deleted_at) if deleted_at == now => deleted_at.saturating_add(1),
        _ => now,
    }
}

pub fn clear_superseded_tombstones(
    tombstones: &mut Vec<RequirementTombstone>,
    id: &str,
    title: &str,
    updated_at_ms: u64,
) {
    let id = id.trim();
    let title_key = normalize_title_key(title);
    tombstones
        .retain(|t| !(tombstone_matches(t, id, &title_key) && updated_at_ms > t.deleted_at_ms));
}

pub fn merge_requirements(
    existing: &mut Vec<UserRequirement>,
    tombstones: &[RequirementTombstone],
    incoming: Vec<SynthesizedRequirement>,
    id_prefix: &str,
    force: bool,
    snapshot_started_at_ms: u64,
    now: u64,
) {
    existing
        .retain(|r| !is_requirement_tombstoned(tombstones, &r.id, &r.title, Some(r.updated_at_ms)));

    let mut to_prepend = Vec::new();
    let mut queued_keys = std::collections::HashSet::new();
    for item in incoming {
        let trimmed_title = item.title.trim();
        if trimmed_title.is_empty() {
            continue;
        }
        let key = normalize_title_key(trimmed_title);
        if let Some(found) = existing
            .iter_mut()
            .find(|r| normalize_title_key(&r.title) == key)
        {
            if found.updated_at_ms > snapshot_started_at_ms {
                continue;
            }
            if (force || found.detail.trim().is_empty()) && !item.detail.trim().is_empty() {
                found.detail = item.detail.trim().to_string();
                found.updated_at_ms = now;
            }
            let new_status = normalize_requirement_status(&item.status);
            if !item.status.trim().is_empty() && found.status != new_status {
                found.status = new_status;
                found.updated_at_ms = now;
            }
        } else {
            if is_requirement_tombstoned(tombstones, "", trimmed_title, None)
                || !queued_keys.insert(key)
            {
                continue;
            }
            to_prepend.push(UserRequirement {
                id: next_id(id_prefix),
                title: trimmed_title.to_string(),
                detail: item.detail.trim().to_string(),
                status: normalize_requirement_status(&item.status),
                updated_at_ms: now,
            });
        }
    }
    if !to_prepend.is_empty() {
        to_prepend.append(existing);
        *existing = to_prepend;
    }
}

pub fn upsert_agent_requirement(
    list: &mut Vec<UserRequirement>,
    tombstones: &mut Vec<RequirementTombstone>,
    item: &Value,
    id_prefix: &str,
    now: u64,
) -> Option<u64> {
    let title = item
        .get("title")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    let id = item
        .get("id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if title.is_empty() && id.is_none() {
        return None;
    }
    let detail_opt = item
        .get("detail")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_string());
    let status_opt = item
        .get("status")
        .and_then(Value::as_str)
        .map(normalize_requirement_status);

    let title_key = normalize_title_key(title);
    let matched_idx = id
        .and_then(|target_id| list.iter().position(|r| r.id == target_id))
        .or_else(|| {
            if title_key.is_empty() {
                None
            } else {
                list.iter()
                    .position(|r| normalize_title_key(&r.title) == title_key)
            }
        });

    if let Some(idx) = matched_idx {
        let existing = &mut list[idx];
        if !title.is_empty() {
            existing.title = title.to_string();
        }
        if let Some(detail) = detail_opt {
            existing.detail = detail;
        }
        if let Some(status) = status_opt {
            existing.status = status;
        }
        let write_ts = next_live_write_ms(tombstones, &existing.id, &existing.title, now);
        existing.updated_at_ms = write_ts;
        clear_superseded_tombstones(tombstones, &existing.id, &existing.title, write_ts);
        Some(write_ts)
    } else if !title.is_empty() {
        let new_id = id.map(str::to_string).unwrap_or_else(|| next_id(id_prefix));
        let write_ts = next_live_write_ms(tombstones, &new_id, title, now);
        clear_superseded_tombstones(tombstones, &new_id, title, write_ts);
        list.insert(
            0,
            UserRequirement {
                id: new_id,
                title: title.to_string(),
                detail: detail_opt.unwrap_or_default(),
                status: status_opt.unwrap_or_else(default_requirement_status),
                updated_at_ms: write_ts,
            },
        );
        Some(write_ts)
    } else {
        None
    }
}

pub fn parse_trail_entry(val: &Value, id_prefix: &str, now: u64) -> Option<WorkTrailEvent> {
    let title = val
        .get("title")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    let detail = val
        .get("detail")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    let kind = val.get("kind").and_then(Value::as_str).unwrap_or("manual");
    let actor = val
        .get("actor")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("agent");
    let files = val
        .get("files")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    Some(WorkTrailEvent {
        id: next_id(id_prefix),
        kind: normalize_trail_kind(kind),
        actor: actor.to_string(),
        title: title.to_string(),
        detail: detail.to_string(),
        files: sanitize_files(files),
        at_ms: now,
    })
}

pub fn apply_active_work_update(work: &mut ActiveWork, args: &Value) -> bool {
    let Some(update) = args.get("active_work").and_then(Value::as_object) else {
        return false;
    };
    let before = work.clone();
    if let Some(value) = update.get("next_action").and_then(Value::as_str) {
        work.next_action = value.trim().to_owned();
    }
    if let Some(value) = update.get("waiting_on").and_then(Value::as_str) {
        work.waiting_on = value.trim().to_owned();
    }
    if let Some(values) = update.get("key_identifiers").and_then(Value::as_array) {
        work.key_identifiers = values
            .iter()
            .filter_map(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
    }
    *work != before
}

/// Apply an agent-originated MCP update to either project-level or session-level Lumen state.
pub fn apply_agent_update(
    config_path: &Path,
    args: &Value,
    max_trail_items: usize,
) -> Result<Value, String> {
    let scope = args
        .get("scope")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "project".to_string());
    let now = now_ms();

    match scope.as_str() {
        "project" => {
            let cwd = args
                .get("cwd")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            if cwd.is_empty() {
                return Err("更新项目级 Lumen 缺少 cwd 参数".to_string());
            }
            let _guard = io_lock(config_path)?;
            let mut state = load_project_state_unlocked(config_path, cwd);
            state.cwd = cwd.to_string();
            let mut changed = apply_active_work_update(&mut state.active_work, args);

            if let Some(summary) = args
                .get("summary")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
            {
                state.project_status.summary = summary.trim().to_string();
                state.project_status.manual_summary = false;
                state.project_status.updated_at_ms = now;
                changed = true;
            }
            if let Some(reqs) = args.get("requirements").and_then(Value::as_array) {
                for item in reqs {
                    if let Some(write_ts) = upsert_agent_requirement(
                        &mut state.user_requirements,
                        &mut state.requirement_tombstones,
                        item,
                        "req",
                        now,
                    ) {
                        state.updated_at_ms = state.updated_at_ms.max(write_ts);
                        changed = true;
                    }
                }
            }
            if let Some(entry_val) = args.get("trail_entry").filter(|v| v.is_object()) {
                if let Some(ev) = parse_trail_entry(entry_val, "trail", now) {
                    state.work_trail.insert(0, ev);
                    state.work_trail.truncate(max_trail_items);
                    changed = true;
                }
            }
            if changed {
                state.updated_at_ms = state.updated_at_ms.max(now);
                save_project_state_unlocked(config_path, &state)?;
            }
            Ok(json!({
                "ok": true,
                "scope": "project",
                "cwd": state.cwd,
                "state": state,
            }))
        }
        "session" => {
            let session_id = args
                .get("session_id")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            if session_id.is_empty() {
                return Err("更新会话级 Lumen 缺少 session_id 参数".to_string());
            }
            let cwd = args
                .get("cwd")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            let _guard = io_lock(config_path)?;
            let mut data = load_session_state_unlocked(config_path, session_id, cwd);
            data.session_id = session_id.to_string();
            if !cwd.is_empty() {
                data.cwd = cwd.to_string();
            }
            let mut changed = apply_active_work_update(&mut data.active_work, args);

            if let Some(goal) = args.get("goal").and_then(Value::as_str) {
                data.goal = goal.trim().to_string();
                changed = true;
            }
            if let Some(summary) = args
                .get("summary")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
            {
                data.summary = summary.trim().to_string();
                data.manual_summary = false;
                changed = true;
            }
            if let Some(reqs) = args.get("requirements").and_then(Value::as_array) {
                for item in reqs {
                    if let Some(write_ts) = upsert_agent_requirement(
                        &mut data.requirements,
                        &mut data.requirement_tombstones,
                        item,
                        "sreq",
                        now,
                    ) {
                        data.updated_at_ms = data.updated_at_ms.max(write_ts);
                        changed = true;
                    }
                }
            }
            if let Some(entry_val) = args.get("trail_entry").filter(|v| v.is_object()) {
                if let Some(ev) = parse_trail_entry(entry_val, "strail", now) {
                    for f in &ev.files {
                        if !data.files.contains(f) {
                            data.files.push(f.clone());
                        }
                    }
                    data.trail.insert(0, ev);
                    data.trail.truncate(max_trail_items);
                    changed = true;
                }
            }
            if let Some(files_arr) = args.get("files").and_then(Value::as_array) {
                let raw = files_arr
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect::<Vec<_>>();
                for f in sanitize_files(raw) {
                    if !data.files.contains(&f) {
                        data.files.push(f);
                        changed = true;
                    }
                }
            }
            if changed {
                data.updated_at_ms = data.updated_at_ms.max(now);
                save_session_state_unlocked(config_path, &data)?;
            }
            Ok(json!({
                "ok": true,
                "scope": "session",
                "session_id": data.session_id,
                "cwd": data.cwd,
                "state": data,
            }))
        }
        other => Err(format!(
            "不支持的 Lumen scope：{other}（应为 project 或 session）"
        )),
    }
}
