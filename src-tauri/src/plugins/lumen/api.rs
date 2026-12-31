use super::*;

pub fn list_projects_summary(config_path: &Path) -> Vec<Value> {
    let Some(dir) = lumen_dir(config_path) else {
        return Vec::new();
    };
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut list: Vec<(u64, Value)> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()) != Some("json") {
            continue;
        }
        let Ok(bytes) = fs::read(&path) else {
            continue;
        };
        let Ok(state) = serde_json::from_slice::<LumenState>(&bytes) else {
            continue;
        };
        if state.cwd.trim().is_empty() {
            continue;
        }
        let hash = path
            .file_stem()
            .and_then(|s| s.to_str())
            .map(str::to_string)
            .unwrap_or_else(|| project_hash(&state.cwd));
        let active_requirements = state
            .user_requirements
            .iter()
            .filter(|r| r.status == "active")
            .count();
        let item = json!({
            "hash": hash,
            "cwd": state.cwd,
            "branch": state.project_status.branch,
            "dirty_count": state.project_status.dirty_files.len(),
            "active_requirements": active_requirements,
            "trail_count": state.work_trail.len(),
            "updated_at_ms": state.updated_at_ms,
        });
        list.push((state.updated_at_ms, item));
    }
    list.sort_by(|a, b| b.0.cmp(&a.0));
    list.into_iter().map(|(_, v)| v).collect()
}

pub fn state_payload(config_path: &Path, cfg: &PluginConfig, state: &LumenState) -> Value {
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
    let stitched_trail =
        stitch_project_work_trail(config_path, state, cfg.lumen().max_trail_items);
    let trail_count = stitched_trail.len();
    json!({
        "cwd": state.cwd,
        "project_hash": if state.cwd.trim().is_empty() { String::new() } else { project_hash(&state.cwd) },
        "project_status": state.project_status,
        "user_requirements": state.user_requirements,
        "active_work": state.active_work,
        "work_trail": stitched_trail,
        "edit_attribution": crate::plugins::trail::provenance::project_events(config_path, Path::new(&state.cwd), None),
        "arch_cache": state.arch_cache,
        "updated_at_ms": state.updated_at_ms,
        "settings": settings(cfg),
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

pub async fn resolve_cwd(state: &AppState, requested: Option<&str>) -> String {
    if let Some(raw) = requested.map(str::trim).filter(|s| !s.is_empty()) {
        return raw.to_string();
    }
    let sessions = state.agent_sessions.read().await;
    if let Some(latest) = sessions
        .iter()
        .filter(|s| !s.cwd.trim().is_empty())
        .max_by_key(|s| s.updated_ms)
    {
        return latest.cwd.trim().to_string();
    }
    drop(sessions);
    list_projects_summary(&state.config_path)
        .first()
        .and_then(|v| v.get("cwd"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct CwdParams {
    pub cwd: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct UpsertRequirementParams {
    pub cwd: Option<String>,
    pub id: Option<String>,
    pub title: String,
    pub detail: Option<String>,
    pub status: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct DeleteRequirementParams {
    pub cwd: Option<String>,
    pub id: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct SetSummaryParams {
    pub cwd: Option<String>,
    pub summary: String,
    pub manual: Option<bool>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct RecordTrailParams {
    pub cwd: Option<String>,
    pub kind: Option<String>,
    pub actor: Option<String>,
    pub title: String,
    pub detail: Option<String>,
    pub files: Option<Vec<String>>,
}

pub fn session_state_payload(config_path: &Path, state: &SessionLumenState) -> Value {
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
        "edit_attribution": crate::plugins::trail::provenance::project_events(config_path, Path::new(&state.cwd), Some(&state.session_id)),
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

pub fn require_session_id(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("缺少会话 ID".to_string());
    }
    Ok(trimmed.to_string())
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct PreviewPromptParams {
    pub cwd: Option<String>,
    pub max_chars: Option<usize>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct SessionStateParams {
    pub session_id: String,
    pub cwd: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct SetSessionGoalParams {
    pub session_id: String,
    pub cwd: Option<String>,
    pub goal: Option<String>,
    pub summary: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct UpsertSessionRequirementParams {
    pub session_id: String,
    pub cwd: Option<String>,
    pub id: Option<String>,
    pub title: String,
    pub detail: Option<String>,
    pub status: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct DeleteSessionRequirementParams {
    pub session_id: String,
    pub cwd: Option<String>,
    pub id: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct RecordSessionTrailParams {
    pub session_id: String,
    pub cwd: Option<String>,
    pub kind: Option<String>,
    pub actor: Option<String>,
    pub title: String,
    pub detail: Option<String>,
    pub files: Option<Vec<String>>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct SynthesizeProjectParams {
    pub cwd: Option<String>,
    pub force: Option<bool>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct SynthesizeSessionParams {
    pub session_id: String,
    pub cwd: Option<String>,
    pub messages: Option<Vec<Value>>,
    pub force: Option<bool>,
    pub auto: Option<bool>,
}

pub fn invoke<'a>(
    state: &'a AppState,
    cfg: &'a PluginConfig,
    command: &'a str,
    params: Value,
) -> BoxFuture<'a, Result<Value, String>> {
    Box::pin(async move {
        match command {
            "getState" => {
                let args: CwdParams = decode(params)?;
                let cwd = resolve_cwd(state, args.cwd.as_deref()).await;
                let data = load_project_state(&state.config_path, &cwd);
                Ok(state_payload(&state.config_path, cfg, &data))
            }
            "refreshProject" => {
                let args: CwdParams = decode(params)?;
                let cwd = resolve_cwd(state, args.cwd.as_deref()).await;
                if cwd.is_empty() {
                    return Err("请先选择或填写项目路径".to_string());
                }
                let config_path = state.config_path.clone();
                let cwd_clone = cwd.clone();
                let updated =
                    tokio::task::spawn_blocking(move || refresh_git_status(&config_path, &cwd_clone))
                        .await
                        .map_err(|e| format!("刷新项目状态失败: {e}"))??;
                Ok(state_payload(&state.config_path, cfg, &updated))
            }
            "upsertRequirement" => {
                let args: UpsertRequirementParams = decode(params)?;
                let cwd = resolve_cwd(state, args.cwd.as_deref()).await;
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
                let _guard = io_lock(&state.config_path)?;
                let mut data = load_project_state_unlocked(&state.config_path, &cwd);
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
                    let ts =
                        next_live_write_ms(&data.requirement_tombstones, &new_id, &title, now);
                    clear_superseded_tombstones(
                        &mut data.requirement_tombstones,
                        &new_id,
                        &title,
                        ts,
                    );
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
                refresh_auto_summary(&mut data);
                save_project_state_unlocked(&state.config_path, &data)?;
                Ok(state_payload(&state.config_path, cfg, &data))
            }
            "deleteRequirement" => {
                let args: DeleteRequirementParams = decode(params)?;
                let cwd = resolve_cwd(state, args.cwd.as_deref()).await;
                if cwd.is_empty() {
                    return Err("请先选择或填写项目路径".to_string());
                }
                let id = args.id.trim();
                if id.is_empty() {
                    return Err("缺少需求编号".to_string());
                }
                let now = now_ms();
                let _guard = io_lock(&state.config_path)?;
                let mut data = load_project_state_unlocked(&state.config_path, &cwd);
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
                refresh_auto_summary(&mut data);
                save_project_state_unlocked(&state.config_path, &data)?;
                Ok(state_payload(&state.config_path, cfg, &data))
            }
            "setSummary" => {
                let args: SetSummaryParams = decode(params)?;
                let cwd = resolve_cwd(state, args.cwd.as_deref()).await;
                if cwd.is_empty() {
                    return Err("请先选择或填写项目路径".to_string());
                }
                let now = now_ms();
                let trimmed = args.summary.trim().to_string();
                let _guard = io_lock(&state.config_path)?;
                let mut data = load_project_state_unlocked(&state.config_path, &cwd);
                data.cwd = cwd;
                let manual = args.manual.unwrap_or(!trimmed.is_empty());
                data.project_status.manual_summary = manual;
                if manual {
                    data.project_status.summary = trimmed;
                } else {
                    data.project_status.summary =
                        build_auto_summary(&data.project_status, &data.user_requirements);
                }
                data.project_status.updated_at_ms = now;
                data.updated_at_ms = now;
                save_project_state_unlocked(&state.config_path, &data)?;
                Ok(state_payload(&state.config_path, cfg, &data))
            }
            "recordTrail" => {
                let args: RecordTrailParams = decode(params)?;
                let cwd = resolve_cwd(state, args.cwd.as_deref()).await;
                if cwd.is_empty() {
                    return Err("请先选择或填写项目路径".to_string());
                }
                let updated = record_trail_event_capped(
                    &state.config_path,
                    &cwd,
                    args.kind.as_deref().unwrap_or("manual"),
                    args.actor.as_deref().unwrap_or("user"),
                    &args.title,
                    args.detail.as_deref().unwrap_or(""),
                    args.files.unwrap_or_default(),
                    cfg.lumen().max_trail_items,
                )?;
                Ok(state_payload(&state.config_path, cfg, &updated))
            }
            "clearTrail" => {
                let args: CwdParams = decode(params)?;
                let cwd = resolve_cwd(state, args.cwd.as_deref()).await;
                if cwd.is_empty() {
                    return Err("请先选择或填写项目路径".to_string());
                }
                let now = now_ms();
                let _guard = io_lock(&state.config_path)?;
                let mut data = load_project_state_unlocked(&state.config_path, &cwd);
                data.cwd = cwd;
                data.work_trail.clear();
                data.updated_at_ms = now;
                save_project_state_unlocked(&state.config_path, &data)?;
                Ok(state_payload(&state.config_path, cfg, &data))
            }
            "listProjects" => Ok(json!({ "projects": list_projects_summary(&state.config_path) })),
            "previewPrompt" => {
                let args: PreviewPromptParams = decode(params)?;
                let cwd = resolve_cwd(state, args.cwd.as_deref()).await;
                let max_chars = args
                    .max_chars
                    .unwrap_or(cfg.lumen().max_prompt_chars)
                    .clamp(200, 12000);
                let prompt = format_prompt_context(&state.config_path, &cwd, max_chars);
                Ok(json!({
                    "cwd": cwd,
                    "max_chars": max_chars,
                    "chars": prompt.chars().count(),
                    "prompt": prompt,
                }))
            }
            "synthesizeProject" => {
                let args: SynthesizeProjectParams = decode(params)?;
                let force = args.force.unwrap_or(false);
                let cwd = resolve_cwd(state, args.cwd.as_deref()).await;
                if cwd.is_empty() {
                    return Err("请先选择或填写项目路径".to_string());
                }
                // Record snapshot start BEFORE git refresh and async LLM synthesis so any
                // concurrent live writes remain protected during merge.
                let snapshot_started_at_ms = now_ms();
                let config_path = state.config_path.clone();
                let cwd_clone = cwd.clone();
                let current =
                    tokio::task::spawn_blocking(move || refresh_git_status(&config_path, &cwd_clone))
                        .await
                        .map_err(|e| format!("刷新项目状态失败: {e}"))??;

                let norm_cwd = normalize_cwd(&cwd);
                let recent_sessions = {
                    let sessions = state.agent_sessions.read().await;
                    let mut list: Vec<_> = sessions
                        .iter()
                        .filter(|s| !s.cwd.trim().is_empty() && normalize_cwd(&s.cwd) == norm_cwd)
                        .cloned()
                        .collect();
                    list.sort_by(|a, b| b.updated_ms.cmp(&a.updated_ms));
                    list.truncate(10);
                    list
                };

                let mut session_lines = Vec::new();
                for s in &recent_sessions {
                    let sl = load_session_state(&state.config_path, &s.id, &cwd);
                    let mut line = format!("- [{}|{}] {}", s.agent, s.id, s.title.trim());
                    if !sl.goal.trim().is_empty() {
                        line.push_str(&format!(" | 目标: {}", truncate_chars(&sl.goal, 80)));
                    }
                    if !sl.summary.trim().is_empty() {
                        line.push_str(&format!(" | 摘要: {}", truncate_chars(&sl.summary, 100)));
                    }
                    session_lines.push(line);
                }

                let existing_reqs = current
                    .user_requirements
                    .iter()
                    .map(|r| format!("- [{}] {}: {}", r.status, r.title, r.detail))
                    .collect::<Vec<_>>()
                    .join("\n");
                let trail_text = current
                    .work_trail
                    .iter()
                    .take(20)
                    .map(|t| format!("- [{}|{}] {} {}", t.kind, t.actor, t.title, truncate_chars(&t.detail, 80)))
                    .collect::<Vec<_>>()
                    .join("\n");

                let system_prompt = r#"你是 Lumen 项目状态合成器。请根据项目的 Git 状态、最近工作轨迹、近期会话和已有需求，生成简洁准确的项目状态摘要和需求列表。
严格输出如下 JSON（不要附加任何多余解释或 Markdown 代码块）：
{
  "summary": "1-2句中文项目现状摘要（简洁具体，<=160字）",
  "next_action": "最优先的下一步具体动作（<=60字，没有可留空）",
  "waiting_on": "当前阻塞或等待事项（<=40字，没有留空）",
  "requirements": [
    { "title": "需求标题（<=30字）", "detail": "简要说明（<=80字）", "status": "active|done|paused" }
  ]
}
规则：
1. status 只能是 active、done 或 paused。
2. 只返回新增或明确变化的需求，沿用原有标题；只有实际验证满足原需求时才标为 done。未验证或部分完成仍为 active；未提到的旧需求保留。
3. 严禁虚构不存在的改动或任务。"#;

                let user_prompt = format!(
                    "项目目录: {cwd}\nGit 分支: {}\n未提交文件 ({}):\n{}\n最近提交:\n{}\n\n已有 Active work:\n- 下一步: {}\n- 等待中: {}\n- 关键标识: {}\n\n已有摘要:\n{}\n\n已有需求:\n{}\n\n近期工作轨迹:\n{}\n\n近期会话:\n{}",
                    current.project_status.branch,
                    current.project_status.dirty_files.len(),
                    current.project_status.dirty_files.iter().take(25).cloned().collect::<Vec<_>>().join("\n"),
                    current.project_status.recent_commits.join("\n"),
                    truncate_chars(&current.active_work.next_action, 120),
                    truncate_chars(&current.active_work.waiting_on, 80),
                    current.active_work.key_identifiers.join(", "),
                    truncate_chars(&current.project_status.summary, 300),
                    existing_reqs,
                    truncate_chars(&trail_text, 1600),
                    truncate_chars(&session_lines.join("\n"), 1800),
                );

                let llm_messages = vec![
                    json!({ "role": "system", "content": system_prompt }),
                    json!({ "role": "user", "content": user_prompt }),
                ];
                let reply = if cfg.lumen().synthesis_provider == "magpie" {
                    let model = resolve_synthesis_model(state, cfg, None, Some(&cwd)).await;
                    if model.trim().is_empty() { return Err("请先配置 Lumen 合成模型或选择 Stella 模型".into()); }
                    crate::plugins::chat(state, &model, None, llm_messages, &NoopSink).await?
                } else {
                    synthesize_cli(state, cfg, &cwd, llm_messages).await?
                };
                let parsed = parse_project_synthesis(&reply).map_err(|e| {
                    if cfg.lumen().synthesis_provider == "magpie" { e } else { "CLI 合成结果格式无效".into() }
                })?;

                let now = now_ms();
                let _guard = io_lock(&state.config_path)?;
                let mut data = load_project_state_unlocked(&state.config_path, &cwd);
                data.cwd = cwd;
                let summary_hint = parsed.summary.clone();
                if (!data.project_status.manual_summary || force) && !parsed.summary.is_empty() {
                    data.project_status.summary = parsed.summary;
                    data.project_status.manual_summary = true;
                    data.project_status.updated_at_ms = now;
                }
                if !parsed.requirements.is_empty() || force {
                    merge_requirements(
                        &mut data.user_requirements,
                        &data.requirement_tombstones,
                        parsed.requirements,
                        "req",
                        force,
                        snapshot_started_at_ms,
                        now,
                    );
                }
                merge_project_active_work(
                    &mut data,
                    &parsed.next_action,
                    &parsed.waiting_on,
                    force,
                    &[&summary_hint],
                );
                data.updated_at_ms = now;
                save_project_state_unlocked(&state.config_path, &data)?;
                Ok(state_payload(&state.config_path, cfg, &data))
            }
            "getSessionState" => {
                let args: SessionStateParams = decode(params)?;
                let session_id = require_session_id(&args.session_id)?;
                let cwd = args.cwd.as_deref().unwrap_or("").trim();
                let data = load_session_state(&state.config_path, &session_id, cwd);
                Ok(session_state_payload(&state.config_path, &data))
            }
            "setSessionGoal" => {
                let args: SetSessionGoalParams = decode(params)?;
                let session_id = require_session_id(&args.session_id)?;
                let cwd = args.cwd.as_deref().unwrap_or("").trim();
                let now = now_ms();
                let _guard = io_lock(&state.config_path)?;
                let mut data = load_session_state_unlocked(&state.config_path, &session_id, cwd);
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
                save_session_state_unlocked(&state.config_path, &data)?;
                if !data.cwd.trim().is_empty() {
                    let _ = upsert_session_summary_trail_unlocked(
                        &state.config_path,
                        &data.cwd,
                        &session_id,
                        "",
                        &data,
                        cfg.lumen().max_trail_items,
                    );
                }
                Ok(session_state_payload(&state.config_path, &data))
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
                let _guard = io_lock(&state.config_path)?;
                let mut data = load_session_state_unlocked(&state.config_path, &session_id, cwd);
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
                    let ts =
                        next_live_write_ms(&data.requirement_tombstones, &new_id, &title, now);
                    clear_superseded_tombstones(
                        &mut data.requirement_tombstones,
                        &new_id,
                        &title,
                        ts,
                    );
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
                save_session_state_unlocked(&state.config_path, &data)?;
                Ok(session_state_payload(&state.config_path, &data))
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
                let _guard = io_lock(&state.config_path)?;
                let mut data = load_session_state_unlocked(&state.config_path, &session_id, cwd);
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
                save_session_state_unlocked(&state.config_path, &data)?;
                Ok(session_state_payload(&state.config_path, &data))
            }
            "recordSessionTrail" => {
                let args: RecordSessionTrailParams = decode(params)?;
                let session_id = require_session_id(&args.session_id)?;
                let cwd = args.cwd.as_deref().unwrap_or("").trim();
                let title = args.title.trim();
                if title.is_empty() {
                    return Err("工作轨迹标题不能为空".to_string());
                }
                let cap = cfg.lumen().max_trail_items.clamp(10, 500);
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
                let _guard = io_lock(&state.config_path)?;
                let mut data = load_session_state_unlocked(&state.config_path, &session_id, cwd);
                data.session_id = session_id;
                if !cwd.is_empty() {
                    data.cwd = cwd.to_string();
                }
                data.trail.insert(0, event);
                data.trail.truncate(cap);
                for f in files {
                    if !data.files.contains(&f) && data.files.len() < MAX_TRAIL_FILES {
                        data.files.push(f);
                    }
                }
                data.updated_at_ms = now;
                save_session_state_unlocked(&state.config_path, &data)?;
                Ok(session_state_payload(&state.config_path, &data))
            }
            "clearSessionTrail" => {
                let args: SessionStateParams = decode(params)?;
                let session_id = require_session_id(&args.session_id)?;
                let cwd = args.cwd.as_deref().unwrap_or("").trim();
                let now = now_ms();
                let _guard = io_lock(&state.config_path)?;
                let mut data = load_session_state_unlocked(&state.config_path, &session_id, cwd);
                data.session_id = session_id;
                if !cwd.is_empty() {
                    data.cwd = cwd.to_string();
                }
                data.trail.clear();
                data.updated_at_ms = now;
                save_session_state_unlocked(&state.config_path, &data)?;
                Ok(session_state_payload(&state.config_path, &data))
            }
            "synthesizeSession" => {
                let args: SynthesizeSessionParams = decode(params)?;
                let session_id = require_session_id(&args.session_id)?;
                let force = args.force.unwrap_or(false);
                let auto = args.auto.unwrap_or(false);
                let explicit_msgs = args.messages.as_ref().filter(|m| !m.is_empty());
                let use_transcript = explicit_msgs.is_none();
                let snapshot_started_at_ms = now_ms();
                let session_meta = {
                    let sessions = state.agent_sessions.read().await;
                    sessions.iter().find(|s| s.id == session_id).cloned()
                };
                let cwd = args
                    .cwd
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .or_else(|| session_meta.as_ref().map(|s| s.cwd.clone()))
                    .unwrap_or_default();

                let current = load_session_state(&state.config_path, &session_id, &cwd);
                let (turns, total_turns, start_idx) = if use_transcript {
                    let cp = state.config_path.clone();
                    let sid_load = session_id.clone();
                    let meta_load = session_meta.clone();
                    let turns = tokio::task::spawn_blocking(move || {
                        let meta = meta_load?;
                        if crate::commands::aureole_agent::is_native(&meta.agent) {
                            return Some(crate::commands::aureole_agent::load_turns(&cp, &sid_load));
                        }
                        if meta.agent_session_id.as_deref().map(str::trim).unwrap_or("").is_empty() {
                            return Some(Vec::new());
                        }
                        crate::commands::transcripts::load_chat_session_history(
                            &meta.agent,
                            &meta.cwd,
                            meta.agent_session_id.as_deref(),
                            meta.created_ms,
                            None,
                            None,
                        )
                        .map(|(transcript, _)| transcript.detail.turns)
                    })
                    .await
                    .ok()
                    .flatten()
                    .unwrap_or_default();
                    let total = turns.len();
                    let start = if current.summarized_turns <= total {
                        current.summarized_turns
                    } else {
                        0
                    };
                    (turns, total, start)
                } else {
                    (Vec::new(), 0, 0)
                };

                let (msg_digest, consumed) = if let Some(msgs) = explicit_msgs {
                    (format_messages_digest(msgs), 0)
                } else {
                    let unsummarized = &turns[start_idx..];
                    let new_chars: usize = unsummarized
                        .iter()
                        .take(64)
                        .map(|t| {
                            24 + t
                                .blocks
                                .iter()
                                .map(|b| {
                                    b.text
                                        .as_deref()
                                        .or(b.input_preview.as_deref())
                                        .or(b.output_preview.as_deref())
                                        .unwrap_or("")
                                        .chars()
                                        .count()
                                        .min(1200)
                                })
                                .sum::<usize>()
                        })
                        .sum();
                    if auto && !force {
                        let manual_locked = current.manual_summary && !current.summary.trim().is_empty();
                        let below_threshold = !current.summary.trim().is_empty()
                            && new_chars < AUTO_SESSION_SUMMARY_MIN_NEW_CHARS
                            && unsummarized.len() < AUTO_SESSION_SUMMARY_MIN_NEW_TURNS;
                        if manual_locked || unsummarized.is_empty() || below_threshold {
                            return Ok(session_state_payload(&state.config_path, &current));
                        }
                    }
                    let (digest, consumed) =
                        format_rolling_turns_digest(unsummarized, SESSION_SUMMARY_NEW_BUDGET_CHARS);
                    (digest, consumed)
                };

                let tail_text = if use_transcript && total_turns > 0 && start_idx + consumed == total_turns {
                    let tail_start = total_turns.saturating_sub(SESSION_SUMMARY_TAIL_TURNS);
                    turns[tail_start..]
                        .iter()
                        .map(|t| format_turn_for_session_summary(t, 800))
                        .filter(|s| !s.is_empty())
                        .collect::<Vec<_>>()
                        .join("\n")
                } else {
                    String::new()
                };

                let existing_reqs = current
                    .requirements
                    .iter()
                    .map(|r| format!("- [{}] {}: {}", r.status, r.title, r.detail))
                    .collect::<Vec<_>>()
                    .join("\n");
                let trail_text = current
                    .trail
                    .iter()
                    .take(12)
                    .map(|t| format!("- [{}|{}] {}", t.kind, t.actor, truncate_chars(&t.title.replace('\n', " "), 60)))
                    .collect::<Vec<_>>()
                    .join("\n");
                let title_hint = session_meta
                    .as_ref()
                    .map(|s| s.title.trim())
                    .unwrap_or("");

                let system_prompt = r#"你是 Lumen 的长任务会话上下文压缩摘要器，作用类似编程助手的 context compaction / 任务交接摘要：当对话变长时，用结构化摘要保留继续工作所需的全部关键信息。
输入包含：上一份摘要（若有）、自上次压缩以来尚未压缩的新增对话、以及近期消息参考。
请把新增信息合并进上一份摘要，淘汰已被推翻的临时状态，但绝不能遗忘或篡改仍然有效的关键事实。

严格输出如下 JSON（不要附加解释或 Markdown 代码块）：
{
  "goal": "核心目标与验收标准（<=80字）",
  "decisions": "关键决策、架构选择、用户明确约束与禁忌（多条用换行分隔，可用 '- ' 列表）",
  "completed": "已完成的具体工作、验证结论与结果（含测试/编译是否通过，多条用换行分隔）",
  "files_changed": ["本次涉及或改动的相对文件路径（只列真实提到的，没有则 []）"],
  "current_progress": "当前进行到哪一步、正在修改或排查什么",
  "pending_requests": "用户尚未被满足的要求、待回答问题或明确的后续事项（没有则空字符串）",
  "summary": "一句话补充备注（可选，<=60字，没有留空）",
  "next_action": "最优先的下一步具体动作（<=80字）",
  "waiting_on": "当前阻塞或等待事项（<=60字，没有留空）",
  "requirements": [
    { "title": "需求标题（<=30字）", "detail": "简要说明（<=80字）", "status": "active|done|paused" }
  ]
}
规则：
1. 保留具体标识符：文件路径、函数/模块名、命令行、分支/commit/PR/issue 编号、精确报错文本、模型名；不要泛泛概括成"修复了问题"。
2. 上一份摘要中的关键决策、已完成工作、文件改动与未处理要求必须继承并更新，除非新对话明确推翻；不要从零重写导致遗忘。
3. 严格区分"已验证完成"与"计划做/未验证"；严禁虚构结论、测试通过或文件改动。
4. 每个字段控制在 400 字以内，精炼 bullet，不写流水账；无内容字段留空字符串或空数组。
5. status 只能是 active、done 或 paused；只返回新增或明确变化的需求，沿用原有标题。实际验证满足验收条件才标为 done，未验证或部分完成仍为 active；未提到的旧需求保留。"#;

                let prev_summary = if current.summary.trim().is_empty() {
                    String::from("（尚无摘要，请根据对话与轨迹建立第一份完整结构化摘要）")
                } else {
                    truncate_chars(current.summary.trim(), SESSION_SUMMARY_PREV_MAX_CHARS)
                };
                let new_turns_block = if msg_digest.trim().is_empty() {
                    String::from("（本次无新增对话文本，可参考已有摘要与下方近期参考进行整理）")
                } else {
                    msg_digest.clone()
                };
                let tail_block = if tail_text.is_empty() {
                    String::from("（无额外参考）")
                } else {
                    tail_text
                };
                let user_prompt = format!(
                    "会话 ID: {session_id}\n会话标题: {title_hint}\n项目目录: {cwd}\n\n【上一份压缩摘要（必须在其基础上滚动合并）】\n{prev_summary}\n\n【已有目标】\n{}\n【已有 Active work】\n- 下一步: {}\n- 等待中: {}\n- 关键标识: {}\n【已有需求】\n{}\n【相关工作轨迹（节选）】\n{}\n\n【尚未压缩的新增对话】\n{}\n\n【近期消息参考（校准当前进度与下一步，勿重复堆砌）】\n{tail_block}",
                    truncate_chars(&current.goal, 200),
                    truncate_chars(&current.active_work.next_action, 120),
                    truncate_chars(&current.active_work.waiting_on, 80),
                    current.active_work.key_identifiers.join(", "),
                    existing_reqs,
                    truncate_chars(&trail_text, 1000),
                    new_turns_block,
                );

                let llm_messages = vec![
                    json!({ "role": "system", "content": system_prompt }),
                    json!({ "role": "user", "content": user_prompt }),
                ];
                let reply = if cfg.lumen().synthesis_provider == "magpie" {
                    let session_model_opt = session_meta.as_ref().and_then(|s| s.model.as_deref());
                    let model = resolve_synthesis_model(
                        state,
                        cfg,
                        session_model_opt,
                        (!cwd.is_empty()).then_some(cwd.as_str()),
                    )
                    .await;
                    if model.trim().is_empty() { return Err("请先配置 Lumen 合成模型或选择 Stella 模型".into()); }
                    crate::plugins::chat(state, &model, None, llm_messages, &NoopSink).await?
                } else {
                    synthesize_cli(state, cfg, &cwd, llm_messages).await?
                };
                let parsed = parse_session_synthesis(&reply).map_err(|e| {
                    if cfg.lumen().synthesis_provider == "magpie" { e } else { "CLI 合成结果格式无效".into() }
                })?;

                let now = now_ms();
                let _guard = io_lock(&state.config_path)?;
                let mut data = load_session_state_unlocked(&state.config_path, &session_id, &cwd);
                data.session_id = session_id;
                if !cwd.is_empty() {
                    data.cwd = cwd;
                }
                for f in &parsed.files_changed {
                    let f = f.trim().replace('\\', "/");
                    if !f.is_empty() && !data.files.contains(&f) && data.files.len() < MAX_TRAIL_FILES {
                        data.files.push(f);
                    }
                }
                let composed = compose_session_summary(&parsed, &data.files);
                let mut summary_updated = false;
                if !composed.trim().is_empty() && (!data.manual_summary || force) {
                    data.summary = composed;
                    data.manual_summary = false;
                    summary_updated = true;
                }
                if use_transcript && summary_updated {
                    data.summarized_turns = (start_idx + consumed).min(total_turns);
                }
                let goal_hint = parsed.goal.clone();
                if (data.goal.trim().is_empty() || force) && !parsed.goal.is_empty() {
                    data.goal = parsed.goal;
                }
                if !parsed.requirements.is_empty() || force {
                    merge_requirements(
                        &mut data.requirements,
                        &data.requirement_tombstones,
                        parsed.requirements,
                        "sreq",
                        force,
                        snapshot_started_at_ms,
                        now,
                    );
                }
                merge_session_active_work(
                    &mut data,
                    &parsed.next_action,
                    &parsed.waiting_on,
                    true,
                    &[&goal_hint],
                );
                data.updated_at_ms = now;
                let agent_hint = session_meta
                    .as_ref()
                    .map(|s| s.agent.as_str())
                    .unwrap_or("");
                if let Some(ev) = build_session_summary_trail_event(
                    &data.session_id,
                    agent_hint,
                    &data,
                ) {
                    upsert_edit_trail_vec(&mut data.trail, ev, cfg.lumen().max_trail_items);
                }
                save_session_state_unlocked(&state.config_path, &data)?;
                if !data.cwd.trim().is_empty() {
                    let _ = upsert_session_summary_trail_unlocked(
                        &state.config_path,
                        &data.cwd,
                        &data.session_id,
                        agent_hint,
                        &data,
                        cfg.lumen().max_trail_items,
                    );
                }
                Ok(session_state_payload(&state.config_path, &data))
            }
            _ => Err("Lumen 没有此命令".to_string()),
        }
    })
}

pub fn background(app: AppHandle, cfg: PluginConfig) -> BoxFuture<'static, ()> {
    Box::pin(async move {
        if !cfg.lumen().auto_track_git {
            std::future::pending::<()>().await;
            return;
        }
        tokio::time::sleep(Duration::from_secs(10)).await;
        loop {
            let state = app.state::<AppState>();
            let cwd = resolve_cwd(&state, None).await;
            if !cwd.is_empty() {
                let config_path = state.config_path.clone();
                let before = load_project_state(&config_path, &cwd);
                let cwd_clone = cwd.clone();
                if let Ok(Ok(after)) =
                    tokio::task::spawn_blocking(move || refresh_git_status(&config_path, &cwd_clone))
                        .await
                {
                    let git_changed = before.project_status.branch != after.project_status.branch
                        || before.project_status.dirty_files != after.project_status.dirty_files
                        || before.project_status.recent_commits
                            != after.project_status.recent_commits;
                    if git_changed {
                        emit_updated(&app, &after);
                    }
                }
            }
            tokio::time::sleep(Duration::from_secs(BACKGROUND_POLL_SECS)).await;
        }
    })
}

