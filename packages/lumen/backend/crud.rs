pub fn project_command(
    path: &Path,
    cfg: &Config,
    cwd: String,
    command: &str,
    params: Value,
) -> Result<LumenState, String> {
    match command {
        "getState" => {
            let _: CwdParams = decode(params)?;
            let data = load_project_state(path, &cwd);
            Ok(data)
        }
        "refreshProject" => {
            let _: CwdParams = decode(params)?;
            if cwd.is_empty() {
                return Err("请先选择或填写项目路径".to_string());
            }
            let updated = refresh_git_status(path, &cwd)?;
            Ok(updated)
        }
        "upsertRequirement" => {
            let args: UpsertRequirementParams = decode(params)?;
            if cwd.is_empty() {
                return Err("请先选择或填写项目路径".to_string());
            }
            let title = args.title.trim().to_string();
            if title.is_empty() {
                return Err("需求标题不能为空".to_string());
            }
            let now = now_ms();
            let target_id = args
                .id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            let _guard = io_lock(path)?;
            let mut data = load_project_state_unlocked(path, &cwd);
            data.cwd = cwd;
            let write_ts = if let Some(existing) = target_id
                .as_deref()
                .and_then(|id| data.user_requirements.iter_mut().find(|r| r.id == id))
            {
                existing.title = title.clone();
                if let Some(detail) = args.detail {
                    existing.detail = detail.trim().to_string();
                }
                if let Some(status) = args.status.as_deref() {
                    existing.status = normalize_requirement_status(status);
                }
                let ts = next_live_write_ms(
                    &data.requirement_tombstones,
                    &existing.id,
                    &existing.title,
                    now,
                );
                existing.updated_at_ms = ts;
                let existing_id = existing.id.clone();
                let existing_title = existing.title.clone();
                clear_superseded_tombstones(
                    &mut data.requirement_tombstones,
                    &existing_id,
                    &existing_title,
                    ts,
                );
                ts
            } else {
                let new_id = target_id.unwrap_or_else(|| next_id("req"));
                let ts = next_live_write_ms(&data.requirement_tombstones, &new_id, &title, now);
                clear_superseded_tombstones(&mut data.requirement_tombstones, &new_id, &title, ts);
                data.user_requirements.insert(
                    0,
                    UserRequirement {
                        id: new_id,
                        title,
                        detail: args.detail.unwrap_or_default().trim().to_string(),
                        status: normalize_requirement_status(
                            args.status.as_deref().unwrap_or("active"),
                        ),
                        updated_at_ms: ts,
                    },
                );
                ts
            };
            data.updated_at_ms = data.updated_at_ms.max(write_ts);
            save_project_state_unlocked(path, &data)?;
            Ok(data)
        }
        "deleteRequirement" => {
            let args: DeleteRequirementParams = decode(params)?;
            if cwd.is_empty() {
                return Err("请先选择或填写项目路径".to_string());
            }
            let id = args.id.trim();
            if id.is_empty() {
                return Err("缺少需求编号".to_string());
            }
            let now = now_ms();
            let _guard = io_lock(path)?;
            let mut data = load_project_state_unlocked(path, &cwd);
            data.cwd = cwd;
            let removed = data.user_requirements.iter().find(|r| r.id == id).cloned();
            let deleted_at = removed
                .as_ref()
                .map(|r| now.max(r.updated_at_ms))
                .unwrap_or(now);
            let removed_title = removed.as_ref().map(|r| r.title.as_str()).unwrap_or("");
            record_requirement_tombstone(
                &mut data.requirement_tombstones,
                id,
                removed_title,
                deleted_at,
            );
            data.user_requirements.retain(|r| r.id != id);
            data.updated_at_ms = data.updated_at_ms.max(deleted_at);
            save_project_state_unlocked(path, &data)?;
            Ok(data)
        }
        "setSummary" => {
            let args: SetSummaryParams = decode(params)?;
            if cwd.is_empty() {
                return Err("请先选择或填写项目路径".to_string());
            }
            let now = now_ms();
            let trimmed = args.summary.trim().to_string();
            let _guard = io_lock(path)?;
            let mut data = load_project_state_unlocked(path, &cwd);
            data.cwd = cwd;
            let manual = args.manual.unwrap_or(!trimmed.is_empty());
            data.project_status.manual_summary = manual;
            data.project_status.summary = trimmed;
            data.project_status.updated_at_ms = now;
            data.updated_at_ms = now;
            save_project_state_unlocked(path, &data)?;
            Ok(data)
        }
        "recordTrail" => {
            let args: RecordTrailParams = decode(params)?;
            if cwd.is_empty() {
                return Err("请先选择或填写项目路径".to_string());
            }
            let updated = record_trail_event_capped(
                path,
                &cwd,
                args.kind.as_deref().unwrap_or("manual"),
                args.actor.as_deref().unwrap_or("user"),
                &args.title,
                args.detail.as_deref().unwrap_or(""),
                args.files.unwrap_or_default(),
                cfg.max_trail_items,
            )?;
            Ok(updated)
        }
        "clearTrail" => {
            let _: CwdParams = decode(params)?;
            if cwd.is_empty() {
                return Err("请先选择或填写项目路径".to_string());
            }
            let now = now_ms();
            let _guard = io_lock(path)?;
            let mut data = load_project_state_unlocked(path, &cwd);
            data.cwd = cwd;
            data.work_trail.clear();
            data.updated_at_ms = now;
            save_project_state_unlocked(path, &data)?;
            Ok(data)
        }
        _ => Err(format!("Unknown project command: {command}")),
    }
}
pub fn session_command(
    path: &Path,
    cfg: &Config,
    command: &str,
    params: Value,
) -> Result<SessionLumenState, String> {
    match command {
        "getSessionState" => {
            let args: SessionStateParams = decode(params)?;
            let session_id = require_session_id(&args.session_id)?;
            let cwd = args.cwd.as_deref().unwrap_or("").trim();
            let data = load_session_state(path, &session_id, cwd);
            Ok(data)
        }
        "setSessionGoal" => {
            let args: SetSessionGoalParams = decode(params)?;
            let session_id = require_session_id(&args.session_id)?;
            let cwd = args.cwd.as_deref().unwrap_or("").trim();
            let now = now_ms();
            let _guard = io_lock(path)?;
            let mut data = load_session_state_unlocked(path, &session_id, cwd);
            data.session_id = session_id.clone();
            if !cwd.is_empty() {
                data.cwd = cwd.to_string();
            }
            if let Some(goal) = args.goal {
                data.goal = goal.trim().to_string();
            }
            if let Some(summary) = args.summary {
                let next_summary = summary.trim().to_string();
                if next_summary != data.summary.trim() {
                    data.manual_summary = !next_summary.is_empty();
                }
                data.summary = next_summary;
            }
            data.updated_at_ms = now;
            save_session_state_unlocked(path, &data)?;
            if !data.cwd.trim().is_empty() {
                let _ = upsert_session_summary_trail_unlocked(
                    path,
                    &data.cwd,
                    &session_id,
                    "",
                    &data,
                    cfg.max_trail_items,
                );
            }
            Ok(data)
        }
        "upsertSessionRequirement" => {
            let args: UpsertSessionRequirementParams = decode(params)?;
            let session_id = require_session_id(&args.session_id)?;
            let cwd = args.cwd.as_deref().unwrap_or("").trim();
            let title = args.title.trim().to_string();
            if title.is_empty() {
                return Err("需求标题不能为空".to_string());
            }
            let now = now_ms();
            let target_id = args
                .id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            let _guard = io_lock(path)?;
            let mut data = load_session_state_unlocked(path, &session_id, cwd);
            data.session_id = session_id;
            if !cwd.is_empty() {
                data.cwd = cwd.to_string();
            }
            let write_ts = if let Some(existing) = target_id
                .as_deref()
                .and_then(|id| data.requirements.iter_mut().find(|r| r.id == id))
            {
                existing.title = title.clone();
                if let Some(detail) = args.detail {
                    existing.detail = detail.trim().to_string();
                }
                if let Some(status) = args.status.as_deref() {
                    existing.status = normalize_requirement_status(status);
                }
                let ts = next_live_write_ms(
                    &data.requirement_tombstones,
                    &existing.id,
                    &existing.title,
                    now,
                );
                existing.updated_at_ms = ts;
                let existing_id = existing.id.clone();
                let existing_title = existing.title.clone();
                clear_superseded_tombstones(
                    &mut data.requirement_tombstones,
                    &existing_id,
                    &existing_title,
                    ts,
                );
                ts
            } else {
                let new_id = target_id.unwrap_or_else(|| next_id("sreq"));
                let ts = next_live_write_ms(&data.requirement_tombstones, &new_id, &title, now);
                clear_superseded_tombstones(&mut data.requirement_tombstones, &new_id, &title, ts);
                data.requirements.insert(
                    0,
                    UserRequirement {
                        id: new_id,
                        title,
                        detail: args.detail.unwrap_or_default().trim().to_string(),
                        status: normalize_requirement_status(
                            args.status.as_deref().unwrap_or("active"),
                        ),
                        updated_at_ms: ts,
                    },
                );
                ts
            };
            data.updated_at_ms = data.updated_at_ms.max(write_ts);
            save_session_state_unlocked(path, &data)?;
            Ok(data)
        }
        "deleteSessionRequirement" => {
            let args: DeleteSessionRequirementParams = decode(params)?;
            let session_id = require_session_id(&args.session_id)?;
            let cwd = args.cwd.as_deref().unwrap_or("").trim();
            let id = args.id.trim();
            if id.is_empty() {
                return Err("缺少需求编号".to_string());
            }
            let now = now_ms();
            let _guard = io_lock(path)?;
            let mut data = load_session_state_unlocked(path, &session_id, cwd);
            data.session_id = session_id;
            if !cwd.is_empty() {
                data.cwd = cwd.to_string();
            }
            let removed = data.requirements.iter().find(|r| r.id == id).cloned();
            let deleted_at = removed
                .as_ref()
                .map(|r| now.max(r.updated_at_ms))
                .unwrap_or(now);
            let removed_title = removed.as_ref().map(|r| r.title.as_str()).unwrap_or("");
            record_requirement_tombstone(
                &mut data.requirement_tombstones,
                id,
                removed_title,
                deleted_at,
            );
            data.requirements.retain(|r| r.id != id);
            data.updated_at_ms = data.updated_at_ms.max(deleted_at);
            save_session_state_unlocked(path, &data)?;
            Ok(data)
        }
        "recordSessionTrail" => {
            let args: RecordSessionTrailParams = decode(params)?;
            let session_id = require_session_id(&args.session_id)?;
            let cwd = args.cwd.as_deref().unwrap_or("").trim();
            let title = args.title.trim();
            if title.is_empty() {
                return Err("工作轨迹标题不能为空".to_string());
            }
            let cap = cfg.max_trail_items;
            let files = sanitize_files(args.files.unwrap_or_default());
            let now = now_ms();
            let event = WorkTrailEvent {
                id: next_id("strail"),
                kind: normalize_trail_kind(args.kind.as_deref().unwrap_or("manual")),
                actor: {
                    let a = args.actor.as_deref().unwrap_or("user").trim();
                    if a.is_empty() {
                        "user".to_string()
                    } else {
                        a.to_string()
                    }
                },
                title: title.to_string(),
                detail: args.detail.unwrap_or_default().trim().to_string(),
                files: files.clone(),
                at_ms: now,
            };
            let _guard = io_lock(path)?;
            let mut data = load_session_state_unlocked(path, &session_id, cwd);
            data.session_id = session_id;
            if !cwd.is_empty() {
                data.cwd = cwd.to_string();
            }
            data.trail.insert(0, event);
            data.trail.truncate(cap);
            for f in files {
                if !data.files.contains(&f) {
                    data.files.push(f);
                }
            }
            data.updated_at_ms = now;
            save_session_state_unlocked(path, &data)?;
            Ok(data)
        }
        "clearSessionTrail" => {
            let args: SessionStateParams = decode(params)?;
            let session_id = require_session_id(&args.session_id)?;
            let cwd = args.cwd.as_deref().unwrap_or("").trim();
            let now = now_ms();
            let _guard = io_lock(path)?;
            let mut data = load_session_state_unlocked(path, &session_id, cwd);
            data.session_id = session_id;
            if !cwd.is_empty() {
                data.cwd = cwd.to_string();
            }
            data.trail.clear();
            data.updated_at_ms = now;
            save_session_state_unlocked(path, &data)?;
            Ok(data)
        }
        _ => Err(format!("Unknown session command: {command}")),
    }
}
