use super::*;

#[derive(Debug, Clone)]
pub(crate) struct McpDelegateTask {
    pub id: String,
    pub agent: String,
    pub role: String,
    pub task: String,
    pub files_boundary: Vec<String>,
    pub thinking: Option<String>,
    pub model: Option<String>,
    pub hypernova_worker:Option<crate::commands::hypernova::WorkerScope>,
    pub permission_mode: Option<String>,
    pub cwd: Option<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct McpDelegateRequest {
    pub goal: Option<String>,
    pub session_id: Option<String>,
    pub source_title: Option<String>,
    pub caller_agent: Option<String>,
    pub cwd: String,
    pub tasks: Vec<McpDelegateTask>,
}

#[derive(Debug, Clone)]
pub(crate) struct McpHandoffRequest {
    pub target_agent: String,
    pub role: String,
    pub reason: String,
    pub context: String,
    pub thinking: Option<String>,
    pub permission_mode: Option<String>,
    pub session_id: Option<String>,
    pub source_title: Option<String>,
    pub caller_agent: Option<String>,
    pub cwd: String,
}

// A source conversation can explicitly delegate to another worktree; those
// runs belong to different project rooms. Compare existing directories by
// their real path (including Windows case/prefix aliases).
fn same_project(a: &str, b: &str) -> bool {
    let (a, b) = (a.trim(), b.trim());
    a == b
        || (!a.is_empty() && !b.is_empty()
            && std::fs::canonicalize(a).ok().zip(std::fs::canonicalize(b).ok())
                .is_some_and(|(a, b)| a == b))
}

async fn ensure_mcp_room(
    state: &AppState,
    app: Option<&AppHandle>,
    session_id: Option<&str>,
    source_title: Option<&str>,
    caller_agent: Option<&str>,
    fallback_agent: Option<&str>,
    goal_hint: &str,
    cwd: &str,
) -> Result<(String, Arc<RunControl>, u32, String), String> {
    let cfg = state.config.read().await.clone();
    let lead_canonical = caller_agent
        .and_then(|raw| check_agent_enabled(&cfg, raw).ok())
        .or_else(|| fallback_agent.and_then(|raw| check_agent_enabled(&cfg, raw).ok()))
        .or_else(|| enabled_agents(&cfg).into_iter().next())
        .unwrap_or_else(|| "codex".to_string());
    let clean_sid = clean_opt(session_id);
    let clean_goal = {
        let g: String = goal_hint.trim().chars().take(4000).collect();
        if g.is_empty() {
            "MCP 代理协作".to_string()
        } else {
            g
        }
    };

    let (room_id, turn, active_agent) = update_state(state, |m| {
        if let Some(sid) = clean_sid.as_deref() {
            let matches_room = |r: &GalaxiaRoom| r.hive.as_ref().is_some_and(|h| {
                h.mode == "auto"
                    && h.source_session.as_deref() == Some(sid)
                    && h.status != "cancelled"
                    && same_project(&r.project_dir, cwd)
            });
            if m.swarm_rooms.iter().any(|r| matches_room(r) && r.hive.as_ref().is_some_and(|h| {
                !matches!(h.status.as_str(), "completed" | "failed")
            })) {
                return Err("当前会话的此项目已有协作正在执行，请等待结果或先中止该协作。并行子任务可放在同一个 tasks 数组中。".into());
            }
            if let Some(room) = m.swarm_rooms.iter_mut().find(|r| {
                matches_room(r)
                    && r.hive
                        .as_ref()
                        .is_some_and(|h| matches!(h.status.as_str(), "completed" | "failed"))
            }) {
                let run = room.hive.as_mut().unwrap();
                run.turn = run.turn.saturating_add(1);
                if run.max_turns != 0 && run.turn > run.max_turns {
                    run.max_turns = run.turn;
                }
                run.status = "running".into();
                run.paused = false;
                run.error = None;
                let active = run
                    .active_agent
                    .clone()
                    .or_else(|| run.lead_agent.clone())
                    .unwrap_or_else(|| lead_canonical.to_string());
                room.updated_at_ms = now_ms();
                return Ok((room.id.clone(), run.turn, active));
            }
        }

        let id = format!("hive-mcp-{}", stella_id());
        let mut room = make_auto_room(
            id.clone(),
            &clean_goal,
            cwd.trim().to_string(),
            &lead_canonical,
            None,
            None,
            DEFAULT_MAX_TURNS,
            default_max_concurrency(),
            clean_sid.clone(),
            clean_opt(source_title),
            clean_sid.clone().or_else(|| Some("mcp".into())),
            "auto".into(),
            &[],
        )?;
        if let Some(run) = room.hive.as_mut() {
            run.turn = 1;
            run.status = "running".into();
        }
        m.swarm_rooms.insert(0, room);
        Ok((id, 1u32, lead_canonical.to_string()))
    })
    .await
    .map(|(_, val)| val)?;

    // The state update above exclusively claimed this room. A previous
    // completed call's guard may still be unwinding, so never reuse its
    // control; ActiveRunGuard removes only its own Arc.
    let ctrl = RunControl::new();
    register_control(&room_id, ctrl.clone()).await;
    emit_maybe(app, state).await;
    Ok((room_id, ctrl, turn, active_agent))
}

async fn finish_mcp_room_if_active(
    state: &AppState,
    app: Option<&AppHandle>,
    room_id: &str,
    summary: String,
    success: bool,
) {
    let _ = edit_state(state, |m| {
        if let Ok(room) = galaxia_room_mut(m, room_id) {
            reset_all_members_waiting(room);
            if let Some(run) = room.hive.as_mut() {
                if matches!(run.status.as_str(), "running" | "paused") {
                    run.status = if success { "completed" } else { "failed" }.into();
                    run.paused = false;
                    run.error = (!success).then(|| summary.clone());
                    run.summary = Some(summary);
                }
            }
            room.updated_at_ms = now_ms();
        }
        Ok(())
    })
    .await;
    emit_maybe(app, state).await;
}

/// Entry point invoked by `mcp_bridge` when a主代理 calls `galaxia_disperse`.
/// Registers steps into `NexusState`, emits `hub-nexus-updated`, executes workers
/// concurrently while respecting plugin disablement and Galaxia pause/cancel controls.
pub(crate) async fn delegate_via_mcp(
    state: &AppState,
    app: Option<&AppHandle>,
    req: McpDelegateRequest,
) -> Result<Value, String> {
    delegate_via_mcp_with_room(state,app,req,|_,_|Ok(())).await
}

/// The native Hypernova orchestrator records the exact room generation before
/// dispatching workers, so cancellation cannot leave a hidden child run.
pub(crate) async fn delegate_via_mcp_with_room(
    state:&AppState,app:Option<&AppHandle>,req:McpDelegateRequest,
    on_room:impl FnOnce(&str,u32)->Result<(),String>,
)->Result<Value,String>{
    if req.tasks.is_empty() {
        return Err("galaxia_disperse 的 tasks 不能为空".into());
    }
    let goal = req
        .goal
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| {
            req.tasks
                .iter()
                .map(|t| t.role.as_str())
                .collect::<Vec<_>>()
                .join(" · ")
        });
    let (room_id, ctrl, turn, active_agent) = ensure_mcp_room(
        state,
        app,
        req.session_id.as_deref(),
        req.source_title.as_deref(),
        req.caller_agent.as_deref(),
        req.tasks.first().map(|t| t.agent.as_str()),
        &goal,
        &req.cwd,
    )
    .await?;
    let _guard = ActiveRunGuard {
        room_id: room_id.clone(),
        ctrl: ctrl.clone(),
    };
    let _stall_monitor = StallMonitorGuard::spawn(app, &room_id, &ctrl);
    if let Err(err)=on_room(&room_id,turn){
        if let Some(sid)=req.session_id.as_deref(){cancel_hypernova_room(state,app,sid,&req.cwd,&room_id,turn).await;}
        return Err(err);
    }

    if !wait_if_paused(state, &room_id, &ctrl, app).await {
        return Err("协作运行已中止".into());
    }

    let plan_step_id = format!("step-{}-t{turn}-mcp-plan", stella_id());
    let plan_now = now_ms();
    ctrl.record_progress(plan_now).await;
    let mcp_files: Vec<String> = req
        .tasks
        .iter()
        .flat_map(|t| t.files_boundary.iter().cloned())
        .collect();
    record_galaxia_trail(
        state,
        &req.cwd,
        "galaxia",
        &active_agent,
        "MCP Dispersion 派发",
        &format!("{goal}（{} 个子任务）", req.tasks.len()),
        mcp_files,
    );
    let mut prepared = Vec::with_capacity(req.tasks.len());
    let mut room_concurrency = 0u32;
    edit_state(state, |m| {
        let room = galaxia_room_mut(m, &room_id)?;
        ensure_member(room, &active_agent, Some("主代理（MCP 委派）"));
        let run = room.hive.as_mut().ok_or("Galaxia 协作不存在")?;
        room_concurrency = run.max_concurrency;
        let task_summaries: Vec<(String, String)> = req
            .tasks
            .iter()
            .map(|t| summarize_delegate_task(&t.task, &t.role, &t.id))
            .collect();
        let plan_title = {
            let joined: Vec<&str> = task_summaries
                .iter()
                .take(2)
                .map(|(title, _)| title.as_str())
                .filter(|s| !s.is_empty())
                .collect();
            if joined.is_empty() {
                format!("并行任务（{} 项）", req.tasks.len())
            } else if task_summaries.len() > 2 {
                format!("{} 等 {} 项任务", joined.join(" / "), task_summaries.len())
            } else {
                joined.join(" / ")
            }
        };
        run.steps.push(HiveStep {
            id: plan_step_id.clone(),
            agent: active_agent.clone(),
            kind: "plan".into(),
            status: "done".into(),
            turn,
            role: Some("任务拆解".into()),
            title: Some(plan_title),
            task: Some(goal.clone()),
            result: Some(goal.clone()),
            started_at_ms: Some(plan_now),
            finished_at_ms: Some(plan_now),
            duration_ms: Some(0),
            ..Default::default()
        });
        for ((idx, t), (short_title, clean_task)) in req.tasks.into_iter().enumerate().zip(task_summaries) {
            let step_id = format!("step-{}-t{turn}-mcp-d{idx}-{}", stella_id(), t.id);
            run.steps.push(HiveStep {
                id: step_id.clone(),
                agent: t.agent.clone(),
                kind: "delegate".into(),
                task_id: Some(t.id.clone()),
                task: Some(clean_task),
                files_boundary: t.files_boundary.clone(),
                status: "pending".into(),
                turn,
                role: Some(t.role.clone()),
                title: Some(short_title),
                parent_id: Some(plan_step_id.clone()),
                reason: Some(goal.clone()),
                thinking:t.thinking.clone(),
                permission_mode: t.permission_mode.clone(),
                ..Default::default()
            });
            prepared.push((step_id, t));
        }
        room.updated_at_ms = plan_now;
        Ok(())
    })
    .await?;
    emit_maybe(app, state).await;

    let sem = Arc::new(Semaphore::new(clamp_max_concurrency(Some(room_concurrency)) as usize));
    let futs = prepared.into_iter().map(|(step_id, task)| {
        let sem = sem.clone();
        let ctrl = ctrl.clone();
        let room_id = room_id.clone();
        let goal = goal.clone();
        let default_cwd = req.cwd.clone();
        async move {
            let _permit = match tokio::select! {
                biased;
                _ = async {
                    loop {
                        let notified = ctrl.notify.notified();
                        tokio::pin!(notified);
                        notified.as_mut().enable();
                        if ctrl.is_cancelled() { return; }
                        notified.await;
                    }
                } => None,
                res = sem.acquire_owned() => res.ok(),
            } {
                Some(p) => p,
                None => {
                    return json!({
                        "id": task.id,
                        "agent": task.agent,
                        "role": task.role,
                        "status": "skipped",
                        "error": "用户已中止",
                    });
                }
            };

            if !wait_if_paused(state, &room_id, &ctrl, app).await {
                let _ = edit_state(state, |m| {
                    if let Ok(room) = galaxia_room_mut(m, &room_id) {
                        if let Some(run) = room.hive.as_mut() {
                            if let Some(s) = find_step_mut(run, &step_id) {
                                s.status = "skipped".into();
                                s.error = Some("用户已中止".into());
                                s.finished_at_ms = Some(now_ms());
                            }
                        }
                    }
                    Ok(())
                })
                .await;
                emit_maybe(app, state).await;
                return json!({
                    "id": task.id,
                    "agent": task.agent,
                    "role": task.role,
                    "status": "skipped",
                    "error": "用户已中止",
                });
            }

            let cfg_now = state.config.read().await.clone();
            let canonical = match check_agent_enabled(&cfg_now, &task.agent) {
                Ok(key) => key,
                Err(err) => {
                    let now = now_ms();
                    let _ = edit_state(state, |m| {
                        let room = galaxia_room_mut(m, &room_id)?;
                        let run = room.hive.as_mut().ok_or("Galaxia 协作不存在")?;
                        if let Some(s) = find_step_mut(run, &step_id) {
                            s.status = "error".into();
                            s.error = Some(err.clone());
                            s.finished_at_ms = Some(now);
                            s.duration_ms = Some(0);
                        }
                        let msg = message(
                            stella_id(),
                            "system",
                            "调度",
                            &format!("MCP 委派失败（{}）：{err}", task.agent),
                            None,
                            vec![],
                        );
                        let refs = latest_room_ref(room).into_iter().collect();
                        push_room_message(room, message_with_kind(msg, "error", refs));
                        room.updated_at_ms = now;
                        Ok(())
                    })
                    .await;
                    emit_maybe(app, state).await;
                    return json!({
                        "id": task.id,
                        "agent": task.agent,
                        "role": task.role,
                        "status": "error",
                        "error": err,
                        "duration_ms": 0,
                    });
                }
            };

            let started = now_ms();
            ctrl.record_progress(started).await;
            let _ = edit_state(state, |m| {
                let room = galaxia_room_mut(m, &room_id)?;
                ensure_member(room, &canonical, Some(&task.role));
                set_member_status(room, &canonical, "working");
                let run = room.hive.as_mut().ok_or("Galaxia 协作不存在")?;
                if let Some(s) = find_step_mut(run, &step_id) {
                    s.agent = canonical.clone();
                    s.status = "running".into();
                    s.started_at_ms = Some(started);
                }
                room.updated_at_ms = started;
                Ok(())
            })
            .await;
            emit_maybe(app, state).await;

            let task_cwd = task.cwd.as_deref().unwrap_or(default_cwd.as_str());
            let boundary_note = if task.files_boundary.is_empty() {
                task.task.clone()
            } else {
                format!(
                    "{}\n\n[写入文件边界] 仅允许修改：{}",
                    task.task,
                    task.files_boundary.join(", ")
                )
            };
            let worker_prompt =
                build_worker_prompt(&goal, task_cwd, &canonical, &task.role, &boundary_note, None);
            let meta = AgentTurnMeta {
                model: task.model.clone(),
                thinking: task.thinking.clone(),
                permission_mode: task.permission_mode.clone(),
            };
            let result=if task.model.is_some() {
                // Hypernova chooses a concrete Magpie model and effort. Use
                // the same checked Galaxia headless path but preserve its
                // actual gateway route, rather than inventing model metadata.
                execute_agent_turn_checked_result(state,&canonical,task_cwd,&meta,&worker_prompt,&ctrl,task.hypernova_worker.as_ref()).await
                    .map(|r|(r.reply.trim().to_owned(),r.actual_model,r.actual_thinking))
                    .map_err(|err|match err{
                        TurnExecutionError::EmptyOutput=>"未收到有效输出".into(),
                        TurnExecutionError::Failed(e)=>e,
                    })
            }else{
                execute_agent_turn_with_nudge(state,app,&ctrl,&room_id,&step_id,&canonical,&task.role,task_cwd,&meta,
                    &worker_prompt,vec![step_id.clone()],&mut EmptyTurnNudgeTracker::default()).await
                    .map(|reply|(reply,None,None))
            };
            let finished = now_ms();
            ctrl.record_progress(finished).await;
            let duration = finished.saturating_sub(started);

            if is_run_cancelled(state, &room_id, &ctrl).await {
                let _ = edit_state(state, |m| {
                    if let Ok(room) = galaxia_room_mut(m, &room_id) {
                        set_member_status(room, &canonical, "waiting");
                        if let Some(run) = room.hive.as_mut() {
                            if let Some(s) = find_step_mut(run, &step_id) {
                                s.status = "skipped".into();
                                s.error = Some("用户已中止".into());
                                s.finished_at_ms = Some(finished);
                                s.duration_ms = Some(duration);
                            }
                        }
                    }
                    Ok(())
                })
                .await;
                emit_maybe(app, state).await;
                return json!({
                    "id": task.id,
                    "agent": canonical,
                    "role": task.role,
                    "status": "skipped",
                    "error": "用户已中止",
                    "duration_ms": duration,
                });
            }

            let out = match result {
                Ok((reply,actual_model,actual_thinking)) => {
                    let _ = edit_state(state, |m| {
                        let room = galaxia_room_mut(m, &room_id)?;
                        set_member_status(room, &canonical, "waiting");
                        let msg_id = stella_id();
                        let run = room.hive.as_mut().ok_or("Galaxia 协作不存在")?;
                        if let Some(s) = find_step_mut(run, &step_id) {
                            s.status = "done".into();
                            if task.model.is_some(){s.thinking=actual_thinking.clone();}
                            s.result = Some(reply.clone());
                            s.reply_id = Some(msg_id.clone());
                            s.finished_at_ms = Some(finished);
                            s.duration_ms = Some(duration);
                        }
                        let msg = message(
                            msg_id,
                            "agent",
                            display_name(&canonical),
                            &reply,
                            Some(canonical.clone()),
                            vec![],
                        );
                        let refs = latest_room_ref(room).into_iter().collect();
                        push_room_message(room, message_with_kind(msg, "result", refs));
                        room.updated_at_ms = finished;
                        Ok(())
                    })
                    .await;
                    json!({
                        "id": task.id,
                        "agent": canonical,
                        "role": task.role,
                        "status": "done",
                        "requested_model":task.model,
                        "requested_thinking":task.thinking,
                        "actual_model":actual_model,
                        "actual_thinking":actual_thinking,
                        "reply": reply,
                        "duration_ms": duration,
                    })
                }
                Err(err) => {
                    let _ = edit_state(state, |m| {
                        let room = galaxia_room_mut(m, &room_id)?;
                        set_member_status(room, &canonical, "waiting");
                        let run = room.hive.as_mut().ok_or("Galaxia 协作不存在")?;
                        if let Some(s) = find_step_mut(run, &step_id) {
                            s.status = "error".into();
                            s.error = Some(err.clone());
                            s.finished_at_ms = Some(finished);
                            s.duration_ms = Some(duration);
                        }
                        let msg = message(
                            stella_id(),
                            "system",
                            "调度",
                            &format!("{}（{}）未完成：{err}", display_name(&canonical), task.role),
                            None,
                            vec![],
                        );
                        let refs = latest_room_ref(room).into_iter().collect();
                        push_room_message(room, message_with_kind(msg, "error", refs));
                        room.updated_at_ms = finished;
                        Ok(())
                    })
                    .await;
                    json!({
                        "id": task.id,
                        "agent": canonical,
                        "role": task.role,
                        "status": "error",
                        "error": err,
                        "duration_ms": duration,
                    })
                }
            };
            emit_maybe(app, state).await;
            out
        }
    });

    let results = join_all(futs).await;
    let all_ok = results.iter().all(|r| r["status"] == "done");
    let done_count = results.iter().filter(|r| r["status"] == "done").count();
    let summary = format!("MCP 委派完成：{done_count}/{} 个子任务成功", results.len());
    finish_mcp_room_if_active(state, app, &room_id, summary, all_ok).await;

    Ok(json!({
        "ok": all_ok,
        "room_id": room_id,
        "session_id": req.session_id.unwrap_or_default(),
        "results": results,
    }))
}

/// Extract a clean, human-readable (short_title, clean_task) pair from a delegated
/// subagent prompt so Galaxia cards and overview rows show the concrete task rather
/// than generic "委派" or internal Hypernova prompt boilerplate.
fn summarize_delegate_task(raw: &str, role: &str, id: &str) -> (String, String) {
    let mut text = raw.trim();
    for prefix in ["已审核任务：", "已审核任务:", "任务：", "任务:"] {
        if let Some(rest) = text.strip_prefix(prefix) {
            text = rest.trim_start();
        }
    }
    for marker in [
        "\n\n前置已完成步骤摘要",
        "\n前置已完成步骤摘要",
        "\n\n请检查和分析",
        "\n请检查和分析",
        "\n\n请基于",
        "\n请直接修改",
    ] {
        if let Some(idx) = text.find(marker) {
            let head = text[..idx].trim();
            if !head.is_empty() {
                text = head;
            }
        }
    }
    let clean = text.trim().to_string();
    let first_line = clean
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("");
    let short_title = if first_line.is_empty() {
        format!("{role} · {id}")
    } else if first_line.chars().count() > 48 {
        let mut s: String = first_line.chars().take(48).collect();
        s.push('…');
        s
    } else {
        first_line.to_string()
    };
    let clean_task = if clean.is_empty() {
        short_title.clone()
    } else {
        clean
    };
    (short_title, clean_task)
}

/// Entry point invoked by `mcp_bridge` when a主代理 calls `galaxia_handoff`.
/// Validates target plugin, appends a `handoff` step and `handoff_chain` entry
/// in `NexusState`, emits `hub-nexus-updated`, executes target agent, and returns result.
pub(crate) async fn handoff_via_mcp(
    state: &AppState,
    app: Option<&AppHandle>,
    req: McpHandoffRequest,
) -> Result<Value, String> {
    let cfg = state.config.read().await.clone();
    let target_canonical = check_agent_enabled(&cfg, &req.target_agent)?;

    let (room_id, ctrl, turn, from_agent) = ensure_mcp_room(
        state,
        app,
        req.session_id.as_deref(),
        req.source_title.as_deref(),
        req.caller_agent.as_deref(),
        Some(target_canonical.as_str()),
        &req.reason,
        &req.cwd,
    )
    .await?;
    let _guard = ActiveRunGuard {
        room_id: room_id.clone(),
        ctrl: ctrl.clone(),
    };
    let _stall_monitor = StallMonitorGuard::spawn(app, &room_id, &ctrl);

    if !wait_if_paused(state, &room_id, &ctrl, app).await {
        return Err("协作运行已中止".into());
    }

    let step_id = format!("step-{}-t{turn}-mcp-handoff", stella_id());
    let started = now_ms();
    ctrl.record_progress(started).await;
    let (_, (handoff_chain, handoff_msg_ref)) = update_state(state, |m| {
        let room = galaxia_room_mut(m, &room_id)?;
        ensure_member(room, &from_agent, Some("移交方"));
        ensure_member(room, &target_canonical, Some(&req.role));
        set_member_status(room, &target_canonical, "working");
        let run = room.hive.as_mut().ok_or("Galaxia 协作不存在")?;
        run.handoff_count = run.handoff_count.saturating_add(1);
        run.active_agent = Some(target_canonical.clone());
        if run.handoff_chain.last().map(String::as_str) != Some(target_canonical.as_str()) {
            run.handoff_chain.push(target_canonical.clone());
        }
        run.steps.push(HiveStep {
            id: step_id.clone(),
            agent: target_canonical.clone(),
            kind: "handoff".into(),
            status: "running".into(),
            turn,
            role: Some(req.role.clone()),
            title: Some(format!(
                "{} → {}",
                display_name(&from_agent),
                display_name(&target_canonical)
            )),
            reason: Some(req.reason.clone()),
            thinking: req.thinking.clone(),
            permission_mode: req.permission_mode.clone(),
            started_at_ms: Some(started),
            ..Default::default()
        });
        let chain = run.handoff_chain.clone();
        let msg = message(
            stella_id(),
            "system",
            "移交",
            &format!(
                "{} 通过 MCP 将任务移交给 {}（{}）：{}",
                display_name(&from_agent),
                display_name(&target_canonical),
                req.role,
                req.reason
            ),
            Some(target_canonical.clone()),
            vec![target_canonical.clone()],
        );
        let refs = latest_room_ref(room).into_iter().collect();
        let (_, _, handoff_msg_ref) =
            push_room_message(room, message_with_kind(msg, "handoff", refs));
        room.updated_at_ms = started;
        Ok((chain, handoff_msg_ref))
    })
    .await?;
    emit_maybe(app, state).await;

    let prompt = build_worker_prompt(
        &req.reason,
        &req.cwd,
        &target_canonical,
        &req.role,
        &req.context,
        Some(&req.context),
    );
    let meta = AgentTurnMeta {
        model: None,
        thinking: req.thinking.clone(),
        permission_mode: req.permission_mode.clone(),
    };
    let result = execute_agent_turn_with_nudge(
        state,
        app,
        &ctrl,
        &room_id,
        &step_id,
        &target_canonical,
        &req.role,
        &req.cwd,
        &meta,
        &prompt,
        vec![handoff_msg_ref.clone(), step_id.clone()],
        &mut EmptyTurnNudgeTracker::default(),
    )
    .await;
    let finished = now_ms();
    ctrl.record_progress(finished).await;
    let duration = finished.saturating_sub(started);

    if is_run_cancelled(state, &room_id, &ctrl).await {
        let _ = edit_state(state, |m| {
            if let Ok(room) = galaxia_room_mut(m, &room_id) {
                set_member_status(room, &target_canonical, "waiting");
                if let Some(run) = room.hive.as_mut() {
                    if let Some(s) = find_step_mut(run, &step_id) {
                        s.status = "skipped".into();
                        s.error = Some("用户已中止".into());
                        s.finished_at_ms = Some(finished);
                        s.duration_ms = Some(duration);
                    }
                }
            }
            Ok(())
        })
        .await;
        emit_maybe(app, state).await;
        return Err("协作运行已中止".into());
    }

    let response = match result {
        Ok(reply) => {
            let _ = edit_state(state, |m| {
                let room = galaxia_room_mut(m, &room_id)?;
                set_member_status(room, &target_canonical, "waiting");
                let msg_id = stella_id();
                let run = room.hive.as_mut().ok_or("Galaxia 协作不存在")?;
                if let Some(s) = find_step_mut(run, &step_id) {
                    s.status = "done".into();
                    s.result = Some(reply.clone());
                    s.reply_id = Some(msg_id.clone());
                    s.finished_at_ms = Some(finished);
                    s.duration_ms = Some(duration);
                }
                let msg = message(
                    msg_id,
                    "agent",
                    display_name(&target_canonical),
                    &reply,
                    Some(target_canonical.clone()),
                    vec![],
                );
                push_room_message(
                    room,
                    message_with_kind(msg, "result", vec![handoff_msg_ref.clone()]),
                );
                room.updated_at_ms = finished;
                Ok(())
            })
            .await;
            finish_mcp_room_if_active(
                state,
                app,
                &room_id,
                format!("已移交 {} 并完成执行", display_name(&target_canonical)),
                true,
            )
            .await;
            json!({
                "ok": true,
                "room_id": room_id,
                "session_id": req.session_id.unwrap_or_default(),
                "target_agent": target_canonical,
                "role": req.role,
                "status": "done",
                "reply": reply,
                "duration_ms": duration,
                "handoff_chain": handoff_chain,
            })
        }
        Err(err) => {
            let _ = edit_state(state, |m| {
                let room = galaxia_room_mut(m, &room_id)?;
                set_member_status(room, &target_canonical, "waiting");
                let run = room.hive.as_mut().ok_or("Galaxia 协作不存在")?;
                if let Some(s) = find_step_mut(run, &step_id) {
                    s.status = "error".into();
                    s.error = Some(err.clone());
                    s.finished_at_ms = Some(finished);
                    s.duration_ms = Some(duration);
                }
                let msg = message(
                    stella_id(),
                    "system",
                    "移交",
                    &format!("{} 执行失败：{err}", display_name(&target_canonical)),
                    None,
                    vec![],
                );
                push_room_message(
                    room,
                    message_with_kind(msg, "error", vec![handoff_msg_ref.clone()]),
                );
                room.updated_at_ms = finished;
                Ok(())
            })
            .await;
            finish_mcp_room_if_active(state, app, &room_id, err.clone(), false).await;
            json!({
                "ok": false,
                "room_id": room_id,
                "session_id": req.session_id.unwrap_or_default(),
                "target_agent": target_canonical,
                "role": req.role,
                "status": "error",
                "error": err,
                "duration_ms": duration,
                "handoff_chain": handoff_chain,
            })
        }
    };
    Ok(response)
}
