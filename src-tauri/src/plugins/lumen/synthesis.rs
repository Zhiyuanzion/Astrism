use super::*;

pub struct NoopSink;

impl crate::plugins::DeltaSink for NoopSink {
    fn emit<'a>(&'a self, _delta: &'a str, _accumulated: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct SynthesizedRequirement {
    pub title: String,
    pub detail: String,
    pub status: String,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct ProjectSynthesisOutput {
    pub summary: String,
    pub requirements: Vec<SynthesizedRequirement>,
    pub next_action: String,
    pub waiting_on: String,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct SessionSynthesisOutput {
    pub goal: String,
    pub summary: String,
    #[serde(default)]
    pub decisions: String,
    #[serde(default)]
    pub completed: String,
    #[serde(default)]
    pub current_progress: String,
    #[serde(default)]
    pub pending_requests: String,
    #[serde(default)]
    pub files_changed: Vec<String>,
    pub requirements: Vec<SynthesizedRequirement>,
    pub next_action: String,
    pub waiting_on: String,
}

pub fn extract_json_object(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.starts_with('{') && trimmed.ends_with('}') {
        return Some(trimmed.to_string());
    }
    if let Some(start) = trimmed.find("```") {
        let rest = &trimmed[start + 3..];
        let body = rest.split_once('\n').map(|(_, b)| b).unwrap_or(rest);
        if let Some(end) = body.find("```") {
            let candidate = body[..end].trim();
            if candidate.starts_with('{') && candidate.ends_with('}') {
                return Some(candidate.to_string());
            }
        }
    }
    let first = trimmed.find('{')?;
    let last = trimmed.rfind('}')?;
    if last > first {
        Some(trimmed[first..=last].to_string())
    } else {
        None
    }
}

pub fn parse_project_synthesis(raw: &str) -> Result<ProjectSynthesisOutput, String> {
    let json_str = extract_json_object(raw)
        .ok_or_else(|| "模型未返回有效的 JSON 对象".to_string())?;
    let mut parsed: ProjectSynthesisOutput = serde_json::from_str(&json_str)
        .map_err(|e| format!("解析项目 Lumen 合成 JSON 失败: {e}"))?;
    parsed.summary = parsed.summary.trim().to_string();
    parsed.next_action = normalize_anchor_text(&parsed.next_action);
    parsed.waiting_on = normalize_anchor_text(&parsed.waiting_on);
    parsed.requirements = parsed
        .requirements
        .into_iter()
        .filter_map(|mut r| {
            r.title = r.title.trim().to_string();
            if r.title.is_empty() {
                return None;
            }
            r.detail = r.detail.trim().to_string();
            r.status = normalize_requirement_status(&r.status);
            Some(r)
        })
        .take(20)
        .collect();
    Ok(parsed)
}

pub fn parse_session_synthesis(raw: &str) -> Result<SessionSynthesisOutput, String> {
    let json_str = extract_json_object(raw)
        .ok_or_else(|| "模型未返回有效的 JSON 对象".to_string())?;
    let mut parsed: SessionSynthesisOutput = serde_json::from_str(&json_str)
        .map_err(|e| format!("解析会话 Lumen 合成 JSON 失败: {e}"))?;
    parsed.goal = parsed.goal.trim().to_string();
    parsed.summary = parsed.summary.trim().to_string();
    parsed.decisions = clean_summary_section(&parsed.decisions, SESSION_SUMMARY_SECTION_MAX_CHARS);
    parsed.completed = clean_summary_section(&parsed.completed, SESSION_SUMMARY_SECTION_MAX_CHARS);
    parsed.current_progress =
        clean_summary_section(&parsed.current_progress, SESSION_SUMMARY_SECTION_MAX_CHARS);
    parsed.pending_requests =
        clean_summary_section(&parsed.pending_requests, SESSION_SUMMARY_SECTION_MAX_CHARS);
    parsed.files_changed = parsed
        .files_changed
        .into_iter()
        .map(|f| f.trim().replace('\\', "/"))
        .filter(|f| !f.is_empty())
        .take(40)
        .collect();
    parsed.next_action = normalize_anchor_text(&parsed.next_action);
    parsed.waiting_on = normalize_anchor_text(&parsed.waiting_on);
    parsed.requirements = parsed
        .requirements
        .into_iter()
        .filter_map(|mut r| {
            r.title = r.title.trim().to_string();
            if r.title.is_empty() {
                return None;
            }
            r.detail = r.detail.trim().to_string();
            r.status = normalize_requirement_status(&r.status);
            Some(r)
        })
        .take(20)
        .collect();
    Ok(parsed)
}

pub fn clean_summary_section(raw: &str, max_chars: usize) -> String {
    let trimmed = raw.trim();
    if is_blank_anchor(trimmed) {
        return String::new();
    }
    truncate_chars(trimmed, max_chars)
}

pub fn compose_session_summary(parsed: &SessionSynthesisOutput, files: &[String]) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut push_section = |heading: &str, body: &str| {
        let clean = clean_summary_section(body, SESSION_SUMMARY_SECTION_MAX_CHARS);
        if !clean.is_empty() {
            parts.push(format!("## {heading}\n{clean}"));
        }
    };
    push_section("关键决策与约束", &parsed.decisions);
    push_section("已完成工作与结论", &parsed.completed);
    let mut merged_files: Vec<String> = Vec::new();
    for f in parsed.files_changed.iter().chain(files.iter()) {
        let f = f.trim().replace('\\', "/");
        if !f.is_empty() && !merged_files.contains(&f) {
            merged_files.push(f);
        }
        if merged_files.len() >= MAX_TRAIL_FILES {
            break;
        }
    }
    if !merged_files.is_empty() {
        let body = merged_files
            .iter()
            .map(|f| format!("- {f}"))
            .collect::<Vec<_>>()
            .join("\n");
        push_section("涉及文件", &body);
    }
    push_section("当前进度", &parsed.current_progress);
    push_section("未处理要求", &parsed.pending_requests);

    if parts.is_empty() {
        return clean_summary_section(&parsed.summary, SESSION_SUMMARY_MAX_STORE_CHARS);
    }
    let composed = parts.join("\n\n");
    if parsed.summary.trim().is_empty()
        || parsed.summary.contains('\n')
        || parsed.summary.chars().count() > 160
    {
        return truncate_chars(&composed, SESSION_SUMMARY_MAX_STORE_CHARS);
    }
    let with_legacy = format!("{composed}\n\n## 备注\n{}", parsed.summary.trim());
    truncate_chars(&with_legacy, SESSION_SUMMARY_MAX_STORE_CHARS)
}

pub fn format_turn_for_session_summary(turn: &crate::models::HerdrTurn, max_chars: usize) -> String {
    let role = match turn.role.trim() {
        "user" => "user",
        "assistant" => "assistant",
        other if other.is_empty() => "turn",
        other => other,
    };
    let mut pieces: Vec<String> = Vec::new();
    for block in &turn.blocks {
        if let Some(text) = block.text.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            pieces.push(text.to_string());
        }
    }
    if pieces.is_empty() {
        return String::new();
    }
    let raw = format!("[{role}] {}", pieces.join("\n"));
    truncate_chars(&raw, max_chars.max(64))
}

pub fn format_rolling_turns_digest(
    turns: &[crate::models::HerdrTurn],
    budget_chars: usize,
) -> (String, usize) {
    if turns.is_empty() || budget_chars == 0 {
        return (String::new(), 0);
    }
    let mut out: Vec<String> = Vec::new();
    let mut used = 0usize;
    for turn in turns {
        let remaining = budget_chars.saturating_sub(used);
        let formatted = format_turn_for_session_summary(
            turn,
            remaining.min(SESSION_SUMMARY_TURN_MAX_CHARS).max(64),
        );
        let entry = if formatted.is_empty() {
            format!("[{}] (空/非文本块)", turn.role)
        } else {
            formatted
        };
        let cost = entry.chars().count();
        if !out.is_empty() && (remaining < 80 || used + cost > budget_chars) {
            break;
        }
        used += cost;
        out.push(entry);
    }
    let consumed = out.len();
    (out.join("\n\n"), consumed)
}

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
    tombstones.retain(|t| !(tombstone_matches(t, id, &title_key) && updated_at_ms > t.deleted_at_ms));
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
    if force {
        let old = std::mem::take(existing);
        let mut seen_keys = std::collections::HashSet::new();
        let mut matched_indices = std::collections::HashSet::new();
        let mut next = Vec::with_capacity(incoming.len());

        for item in incoming {
            let trimmed_title = item.title.trim();
            if trimmed_title.is_empty() {
                continue;
            }
            let key = normalize_title_key(trimmed_title);
            if !seen_keys.insert(key.clone()) {
                continue;
            }
            let matched = old
                .iter()
                .enumerate()
                .find(|(_, r)| normalize_title_key(&r.title) == key);

            if let Some((idx, existing_req)) = matched {
                matched_indices.insert(idx);
                if is_requirement_tombstoned(
                    tombstones,
                    &existing_req.id,
                    &existing_req.title,
                    Some(existing_req.updated_at_ms),
                ) {
                    continue;
                }
                if existing_req.updated_at_ms > snapshot_started_at_ms {
                    next.push(existing_req.clone());
                } else {
                    next.push(UserRequirement {
                        id: existing_req.id.clone(),
                        title: trimmed_title.to_string(),
                        detail: item.detail.trim().to_string(),
                        status: normalize_requirement_status(&item.status),
                        updated_at_ms: now,
                    });
                }
            } else {
                if is_requirement_tombstoned(tombstones, "", trimmed_title, None) {
                    continue;
                }
                next.push(UserRequirement {
                    id: next_id(id_prefix),
                    title: trimmed_title.to_string(),
                    detail: item.detail.trim().to_string(),
                    status: normalize_requirement_status(&item.status),
                    updated_at_ms: now,
                });
            }
        }

        // Preserve any concurrent live writes added after snapshot_started_at_ms
        // that were omitted from the stale synthesis snapshot.
        let mut preserved_live = Vec::new();
        for (idx, existing_req) in old.into_iter().enumerate() {
            if matched_indices.contains(&idx) {
                continue;
            }
            if is_requirement_tombstoned(
                tombstones,
                &existing_req.id,
                &existing_req.title,
                Some(existing_req.updated_at_ms),
            ) {
                continue;
            }
            if existing_req.updated_at_ms > snapshot_started_at_ms {
                preserved_live.push(existing_req);
            }
        }
        preserved_live.append(&mut next);
        *existing = preserved_live;
        return;
    }

    existing.retain(|r| {
        !is_requirement_tombstoned(tombstones, &r.id, &r.title, Some(r.updated_at_ms))
    });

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
            if found.detail.trim().is_empty() && !item.detail.trim().is_empty() {
                found.detail = item.detail.trim().to_string();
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
    let kind = val
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or("manual");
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
    let Some(update) = args.get("active_work").and_then(Value::as_object) else { return false; };
    let before = work.clone();
    if let Some(value) = update.get("next_action").and_then(Value::as_str) {
        work.next_action = value.trim().to_owned();
    }
    if let Some(value) = update.get("waiting_on").and_then(Value::as_str) {
        work.waiting_on = value.trim().to_owned();
    }
    if let Some(values) = update.get("key_identifiers").and_then(Value::as_array) {
        work.key_identifiers = values.iter().filter_map(Value::as_str)
            .map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned).collect();
    }
    *work != before
}

/// Apply an agent-originated MCP update to either project-level or session-level Lumen state.
pub fn apply_agent_update(config_path: &Path, args: &Value) -> Result<Value, String> {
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

            let mut summary_provided = false;
            if let Some(summary) = args.get("summary").and_then(Value::as_str) {
                let trimmed = summary.trim();
                // Agent-written summaries must never set `manual_summary = true`;
                // only explicit user edits in the UI mark a summary as manual.
                if trimmed.is_empty() {
                    state.project_status.manual_summary = false;
                    state.project_status.summary =
                        build_auto_summary(&state.project_status, &state.user_requirements);
                } else if !state.project_status.manual_summary {
                    state.project_status.summary = trimmed.to_string();
                    summary_provided = true;
                }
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
                if !summary_provided {
                    refresh_auto_summary(&mut state);
                }
            }
            if let Some(entry_val) = args.get("trail_entry").filter(|v| v.is_object()) {
                if let Some(ev) = parse_trail_entry(entry_val, "trail", now) {
                    state.work_trail.insert(0, ev);
                    state.work_trail.truncate(DEFAULT_MAX_TRAIL_ITEMS);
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
            if let Some(summary) = args.get("summary").and_then(Value::as_str) {
                // Agent-written summaries must never set `manual_summary = true`.
                if !data.manual_summary {
                    data.summary = summary.trim().to_string();
                    changed = true;
                }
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
                        if !data.files.contains(f) && data.files.len() < MAX_TRAIL_FILES {
                            data.files.push(f.clone());
                        }
                    }
                    data.trail.insert(0, ev);
                    data.trail.truncate(DEFAULT_MAX_TRAIL_ITEMS);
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
                    if !data.files.contains(&f) && data.files.len() < MAX_TRAIL_FILES {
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
        other => Err(format!("不支持的 Lumen scope：{other}（应为 project 或 session）")),
    }
}

pub fn format_messages_digest(messages: &[Value]) -> String {
    let mut lines = Vec::new();
    for msg in messages.iter().rev().take(24).rev() {
        let line = if let Some(s) = msg.as_str() {
            s.trim().to_string()
        } else {
            let role = msg
                .get("role")
                .and_then(Value::as_str)
                .unwrap_or("msg");
            let text = msg
                .get("content")
                .and_then(Value::as_str)
                .or_else(|| msg.get("text").and_then(Value::as_str))
                .unwrap_or("")
                .trim();
            if text.is_empty() {
                String::new()
            } else {
                format!("[{role}] {}", truncate_chars(&text.replace('\n', " "), 260))
            }
        };
        if !line.is_empty() {
            lines.push(line);
        }
    }
    lines.join("\n")
}

pub async fn resolve_synthesis_model(
    state: &AppState,
    cfg: &PluginConfig,
    session_model: Option<&str>,
    cwd: Option<&str>,
) -> String {
    let explicit = cfg.lumen.synthesis_model.trim();
    if !explicit.is_empty() {
        return explicit.to_string();
    }
    if let Some(m) = session_model.map(str::trim).filter(|s| !s.is_empty()) {
        return m.to_string();
    }
    if let Some(dir) = cwd.map(normalize_cwd).filter(|s| !s.is_empty()) {
        let sessions = state.agent_sessions.read().await;
        if let Some(m) = sessions
            .iter()
            .filter(|s| normalize_cwd(&s.cwd) == dir)
            .max_by_key(|s| s.updated_ms)
            .and_then(|s| s.model.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return m.to_string();
        }
    }
    state.stella_state.read().await.brain_model.trim().to_string()
}

// Background lifecycle synthesis also uses this path; a revoked or changed
// provider must not receive a later request captured under stale settings.
pub async fn synthesize_cli(state: &AppState, cfg: &PluginConfig, messages: Vec<Value>) -> Result<String, String> {
    let (live, mut changed) = crate::plugins::permit(state, &PLUGIN, None).await?;
    if live.lumen != cfg.lumen {
        return Err("Lumen 设置已更新".into());
    }
    tokio::select! {
        biased;
        _ = changed.changed() => Err("Lumen 设置已更新".into()),
        result = crate::plugins::cli_synthesis::synthesize(
            state,
            &cfg.lumen.synthesis_provider,
            &cfg.lumen.synthesis_cli_path,
            &cfg.lumen.synthesis_cli_model,
            messages,
        ) => result,
    }
}

