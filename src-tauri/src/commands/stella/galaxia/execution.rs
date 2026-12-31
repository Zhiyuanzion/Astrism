use super::*;

pub(super) async fn run_auto_loop(
    state: &AppState,
    room_id: String,
    ctrl: Arc<RunControl>,
    member_hints: Vec<Assignment>,
    app: Option<&AppHandle>,
) -> Result<(), String> {
    let _guard = ActiveRunGuard {
        room_id: room_id.clone(),
        ctrl: ctrl.clone(),
    };
    let _stall_monitor = StallMonitorGuard::spawn(app, &room_id, &ctrl);

    let (goal, cwd, max_turns, max_concurrency, max_handoffs, mut active_agent, mut active_meta) = {
        let nexus = state.stella_state.read().await;
        let room = nexus
            .swarm_rooms
            .iter()
            .find(|r| r.id == room_id)
            .ok_or("找不到自主协作房间")?;
        let run = room.hive.as_ref().ok_or("房间不是自主协作模式")?;
        let lead = run
            .active_agent
            .clone()
            .or_else(|| run.lead_agent.clone())
            .ok_or("缺少主代理")?;
        (
            room.goal.clone(),
            room.project_dir.clone(),
            run.max_turns,
            clamp_max_concurrency(Some(run.max_concurrency)),
            run.max_handoffs,
            lead,
            AgentTurnMeta {
                model: run.lead_model.clone(),
                thinking: run.lead_thinking.clone(),
                permission_mode: None,
            },
        )
    };

    let mut handoff_count: u32 = 0;
    let mut observations: Vec<ObservationEntry> = Vec::new();
    let mut latest_handoff_context: Option<String> = None;
    let mut nudge_tracker = EmptyTurnNudgeTracker::default();

    for turn in (1u32..).take_while(|turn| max_turns == 0 || *turn <= max_turns) {
        if !wait_if_paused(state, &room_id, &ctrl, app).await {
            return Ok(());
        }
        let steers = ctrl.take_steers().await;
        let plan_step_id = format!("step-{}-t{turn}-plan", stella_id());
        let plan_started = now_ms();

        ctrl.record_progress(plan_started).await;
        let (_, trigger_refs) = update_state(state, |m| {
            let room = galaxia_room_mut(m, &room_id)?;
            ensure_member(room, &active_agent, Some("主代理（自主规划）"));
            set_member_status(room, &active_agent, "working");
            let run = room.hive.as_mut().ok_or("Galaxia 协作不存在")?;
            run.turn = turn;
            run.active_agent = Some(active_agent.clone());
            if !run.paused {
                run.status = "running".into();
            }
            run.steps.push(HiveStep {
                id: plan_step_id.clone(),
                agent: active_agent.clone(),
                kind: "plan".into(),
                status: "running".into(),
                turn,
                role: Some("主代理规划".into()),
                title: Some(format!("第 {turn} 轮自主规划")),
                started_at_ms: Some(plan_started),
                ..Default::default()
            });
            room.updated_at_ms = now_ms();
            let mut refs: Vec<_> = latest_room_ref(room).into_iter().collect();
            refs.push(plan_step_id.clone());
            Ok(refs)
        })
        .await?;
        emit_maybe(app, state).await;

        let cfg = state.config.read().await.clone();
        let manager_prompt = build_manager_prompt(
            &goal,
            &cwd,
            &active_agent,
            active_meta.model.as_deref(),
            turn,
            max_turns,
            handoff_count,
            max_handoffs,
            &cfg,
            &observations,
            &steers,
            &member_hints,
        );

        let manager_reply = execute_agent_turn_with_nudge(
            state,
            app,
            &ctrl,
            &room_id,
            &plan_step_id,
            &active_agent,
            "主代理",
            &cwd,
            &active_meta,
            &manager_prompt,
            trigger_refs,
            &mut nudge_tracker,
        )
        .await;
        ctrl.record_progress(now_ms()).await;

        if is_run_cancelled(state, &room_id, &ctrl).await {
            edit_state(state, |m| {
                if let Ok(room) = galaxia_room_mut(m, &room_id) {
                    mark_pending_skipped(room, "用户已中止");
                }
                Ok(())
            })
            .await
            .ok();
            emit_maybe(app, state).await;
            return Ok(());
        }

        let reply_text = match manager_reply {
            Ok(text) => text,
            Err(err) => {
                let finished = now_ms();
                let _ = edit_state(state, |m| {
                    let room = galaxia_room_mut(m, &room_id)?;
                    set_member_status(room, &active_agent, "waiting");
                    let run = room.hive.as_mut().ok_or("Galaxia 协作不存在")?;
                    if let Some(step) = find_step_mut(run, &plan_step_id) {
                        step.status = "error".into();
                        step.error = Some(err.clone());
                        step.finished_at_ms = Some(finished);
                        step.duration_ms = Some(finished.saturating_sub(plan_started));
                    }
                    run.status = "failed".into();
                    run.paused = false;
                    run.error = Some(err.clone());
                    let msg = message(
                        stella_id(),
                        "system",
                        "调度",
                        &format!("主代理 {} 执行失败：{err}", display_name(&active_agent)),
                        None,
                        vec![],
                    );
                    let refs = latest_room_ref(room).into_iter().collect();
                    push_room_message(room, message_with_kind(msg, "error", refs));
                    room.updated_at_ms = finished;
                    Ok(())
                })
                .await;
                emit_maybe(app, state).await;
                return Ok(());
            }
        };

        let action = parse_galaxia_action(&reply_text);
        let plan_finished = now_ms();
        let (plan_kind, plan_note) = match &action {
            GalaxiaAction::Delegate { plan, tasks } => (
                "decision",
                format!("{plan}（委派 {} 个子任务）", tasks.len()),
            ),
            GalaxiaAction::Handoff {
                target_agent,
                reason,
                ..
            } => ("handoff", format!("建议移交给 {target_agent}：{reason}")),
            GalaxiaAction::Complete { summary } => ("result", summary.clone()),
        };

        let (_, plan_ref) = update_state(state, |m| {
            let room = galaxia_room_mut(m, &room_id)?;
            set_member_status(room, &active_agent, "waiting");
            let msg_id = stella_id();
            let run = room.hive.as_mut().ok_or("Galaxia 协作不存在")?;
            if let Some(step) = find_step_mut(run, &plan_step_id) {
                step.status = "done".into();
                step.result = Some(plan_note.clone());
                step.reply_id = Some(msg_id.clone());
                step.finished_at_ms = Some(plan_finished);
                step.duration_ms = Some(plan_finished.saturating_sub(plan_started));
            }
            let msg = message(
                msg_id,
                "agent",
                display_name(&active_agent),
                &plan_note,
                Some(active_agent.clone()),
                vec![],
            );
            let refs = latest_room_ref(room).into_iter().collect();
            let (_, _, plan_ref) = push_room_message(room, message_with_kind(msg, plan_kind, refs));
            room.updated_at_ms = plan_finished;
            Ok(plan_ref)
        })
        .await?;
        emit_maybe(app, state).await;

        match action {
            GalaxiaAction::Delegate { plan, mut tasks } => {
                let dispersion_mode = {
                    let nexus = state.stella_state.read().await;
                    nexus
                        .swarm_rooms
                        .iter()
                        .find(|r| r.id == room_id)
                        .and_then(|r| r.hive.as_ref())
                        .map(|h| h.dispersion_mode.clone())
                        .unwrap_or_else(|| "confirm".into())
                };
                if dispersion_mode == "confirm" {
                    let source = crate::worktrees::task_source(&cwd).await.ok();
                    let pending_tasks: Vec<PendingDispersionTask> = tasks
                        .iter()
                        .map(|t| PendingDispersionTask {
                            worktree: source.as_ref().and_then(|base| {
                                crate::worktrees::TaskTree::candidate(base, &stella_id())
                            }),
                            id: t.id.clone(),
                            agent: t.agent.clone(),
                            role: t.role.clone(),
                            task: t.task.clone(),
                            files_boundary: t.files_boundary.clone(),
                            thinking: t.thinking.clone(),
                            permission_mode: t.permission_mode.clone(),
                        })
                        .collect();
                    let pending_count = pending_tasks.len();
                    let pending_files: Vec<String> = pending_tasks
                        .iter()
                        .flat_map(|t| t.files_boundary.iter().cloned())
                        .collect();
                    edit_state(state, |m| {
                        let room = galaxia_room_mut(m, &room_id)?;
                        let run = room.hive.as_mut().ok_or("Galaxia 协作不存在")?;
                        if ctrl.is_cancelled() || run.status == "cancelled" || room.project_dir != cwd {
                            return Err("任务已中止或项目已变化".into());
                        }
                        run.pending_dispersion = Some(PendingDispersion {
                            id: stella_id(),
                            plan: plan.clone(),
                            tasks: pending_tasks,
                            created_at_ms: now_ms(),
                        });
                        run.status = "awaiting_confirm".into();
                        run.paused = true;
                        let msg = message(
                            stella_id(),
                            "system",
                            "Dispersion",
                            &format!(
                                "已生成色散预览（{pending_count} 个子任务），等待确认或微调后派发。"
                            ),
                            None,
                            vec![],
                        );
                        push_room_message(
                            room,
                            message_with_kind(msg, "decision", vec![plan_ref.clone()]),
                        );
                        room.updated_at_ms = now_ms();
                        Ok(())
                    })
                    .await?;
                    record_galaxia_trail(
                        state,
                        &cwd,
                        "galaxia",
                        &active_agent,
                        "Dispersion 等待确认",
                        &format!("{plan}（{pending_count} 个子任务）"),
                        pending_files,
                    );
                    emit_maybe(app, state).await;

                    let decision = loop {
                        let notified = ctrl.notify.notified();
                        tokio::pin!(notified);
                        notified.as_mut().enable();
                        if is_run_cancelled(state, &room_id, &ctrl).await {
                            edit_state(state, |m| {
                                if let Ok(room) = galaxia_room_mut(m, &room_id) {
                                    if let Some(run) = room.hive.as_mut() {
                                        run.pending_dispersion = None;
                                    }
                                    mark_pending_skipped(room, "用户已中止");
                                }
                                Ok(())
                            })
                            .await
                            .ok();
                            emit_maybe(app, state).await;
                            return Ok(());
                        }
                        if let Some(d) = ctrl.take_dispersion_decision().await {
                            break d;
                        }
                        notified.await;
                    };

                    match decision {
                        DispersionDecision::Confirm(override_tasks) => {
                            if let Some(edited) = override_tasks {
                                tasks = edited
                                    .into_iter()
                                    .map(|t| DelegateTask {
                                        worktree: t.worktree,
                                        id: t.id,
                                        agent: t.agent,
                                        role: t.role,
                                        task: t.task,
                                        files_boundary: t.files_boundary,
                                        thinking: t.thinking,
                                        permission_mode: t.permission_mode,
                                    })
                                    .collect();
                            }
                            edit_state(state, |m| {
                                let room = galaxia_room_mut(m, &room_id)?;
                                let run = room.hive.as_mut().ok_or("Galaxia 协作不存在")?;
                                run.pending_dispersion = None;
                                run.status = "running".into();
                                run.paused = false;
                                room.updated_at_ms = now_ms();
                                Ok(())
                            })
                            .await?;
                            emit_maybe(app, state).await;
                        }
                        DispersionDecision::Reject(reason) => {
                            let clean_reason = if reason.trim().is_empty() {
                                "用户拒绝当前色散方案，请重新规划。".to_string()
                            } else {
                                reason.trim().to_string()
                            };
                            edit_state(state, |m| {
                                let room = galaxia_room_mut(m, &room_id)?;
                                let run = room.hive.as_mut().ok_or("Galaxia 协作不存在")?;
                                run.pending_dispersion = None;
                                run.status = "running".into();
                                run.paused = false;
                                let msg = message(
                                    stella_id(),
                                    "system",
                                    "Dispersion",
                                    &format!("已驳回色散预览，正在回传主代理重规划：{clean_reason}"),
                                    None,
                                    vec![active_agent.clone()],
                                );
                                push_room_message(
                                    room,
                                    message_with_kind(msg, "decision", vec![plan_ref.clone()]),
                                );
                                room.updated_at_ms = now_ms();
                                Ok(())
                            })
                            .await?;
                            observations.push(ObservationEntry {
                                turn,
                                kind: "dispersion_reject".into(),
                                agent: "user".into(),
                                role: "色散审阅".into(),
                                status: "rejected".into(),
                                detail: format!("用户驳回了本次色散方案，原因：{clean_reason}。请调整任务拆解、Agent 分配或文件边界后重新规划。"),
                            });
                            record_galaxia_trail(
                                state,
                                &cwd,
                                "galaxia",
                                "user",
                                "Dispersion 方案已驳回",
                                &clean_reason,
                                vec![],
                            );
                            emit_maybe(app, state).await;
                            continue;
                        }
                    }
                }

                let disperse_files: Vec<String> = tasks
                    .iter()
                    .flat_map(|t| t.files_boundary.iter().cloned())
                    .collect();
                let disperse_count = tasks.len();
                record_galaxia_trail(
                    state,
                    &cwd,
                    "galaxia",
                    &active_agent,
                    "Dispersion 开始派发",
                    &format!("{plan}（{disperse_count} 个子任务）"),
                    disperse_files,
                );

                let mut prepared = Vec::with_capacity(tasks.len());
                edit_state(state, |m| {
                    let room = galaxia_room_mut(m, &room_id)?;
                    let run = room.hive.as_mut().ok_or("Galaxia 协作不存在")?;
                    for (idx, t) in tasks.into_iter().enumerate() {
                        let step_id = format!("step-{}-t{turn}-d{idx}-{}", stella_id(), t.id);
                        run.steps.push(HiveStep {
                            id: step_id.clone(),
                            agent: t.agent.clone(),
                            kind: "delegate".into(),
                            task_id: Some(t.id.clone()),
                            task: Some(t.task.clone()),
                            files_boundary: t.files_boundary.clone(),
                            worktree: t.worktree.clone(),
                            worktree_state: t.worktree.as_ref().map(|_| "planned".to_owned()),
                            status: "pending".into(),
                            turn,
                            role: Some(t.role.clone()),
                            title: Some({
                                let first_line = t.task.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
                                if first_line.is_empty() {
                                    format!("{} · {}", t.role, t.id)
                                } else {
                                    first_line.chars().take(48).collect::<String>()
                                }
                            }),
                            parent_id: Some(plan_step_id.clone()),
                            reason: Some(plan.clone()),
                            thinking: t.thinking.clone(),
                            permission_mode: t.permission_mode.clone(),
                            ..Default::default()
                        });
                        prepared.push((step_id, t));
                    }
                    room.updated_at_ms = now_ms();
                    Ok(())
                })
                .await?;
                emit_maybe(app, state).await;

                let sem = Arc::new(Semaphore::new(max_concurrency as usize));
                let handoff_ctx_ref = latest_handoff_context.clone();
                let worker_futs = prepared.into_iter().map(|(step_id, task)| {
                    let plan_ref = &plan_ref;
                    let sem = sem.clone();
                    let ctrl = ctrl.clone();
                    let room_id = room_id.clone();
                    let goal = goal.clone();
                    let cwd = cwd.clone();
                    let handoff_ctx_ref = handoff_ctx_ref.clone();
                    async move {
                        let permit = tokio::select! {
                            biased;
                            _ = async {
                                loop {
                                    let notified = ctrl.notify.notified();
                                    tokio::pin!(notified);
                                    notified.as_mut().enable();
                                    if ctrl.is_cancelled() { return; }
                                    notified.await;
                                }
                            } => return None,
                            res = sem.acquire_owned() => match res {
                                Ok(p) => p,
                                Err(_) => return None,
                            }
                        };
                        let _permit = permit;
                        if is_run_cancelled(state, &room_id, &ctrl).await {
                            let _ = edit_state(state, |m| {
                                if let Ok(room) = galaxia_room_mut(m, &room_id) {
                                    if let Some(run) = room.hive.as_mut() {
                                        if let Some(s) = find_step_mut(run, &step_id) {
                                            s.status = "skipped".into();
                                            s.error = Some("用户已中止".into());
                                        }
                                    }
                                }
                                Ok(())
                            })
                            .await;
                            return None;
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
                                        &format!(
                                            "委派失败（{}）：{err}，已回传主代理重规划",
                                            task.agent
                                        ),
                                        None,
                                        vec![],
                                    );
                                    push_room_message(
                                        room,
                                        message_with_kind(msg, "error", vec![plan_ref.clone()]),
                                    );
                                    room.updated_at_ms = now;
                                    Ok(())
                                })
                                .await;
                                emit_maybe(app, state).await;
                                return Some(ObservationEntry {
                                    turn,
                                    kind: "delegate".into(),
                                    agent: task.agent,
                                    role: task.role,
                                    status: "error".into(),
                                    detail: format!("ERROR: {err}。请改派其他已启用的 Agent 插件。"),
                                });
                            }
                        };

                        let started = now_ms();
                        ctrl.record_progress(started).await;
                        let member_model = {
                            let nexus = state.stella_state.read().await;
                            nexus
                                .swarm_rooms
                                .iter()
                                .find(|r| r.id == room_id)
                                .and_then(|r| {
                                    r.members
                                        .iter()
                                        .find(|m| member_matches(m, &canonical))
                                        .and_then(|m| m.model.clone())
                                })
                        };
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

                        let boundary_note = if task.files_boundary.is_empty() {
                            task.task.clone()
                        } else {
                            format!(
                                "{}\n\n[写入文件边界] 仅允许修改：{}",
                                task.task,
                                task.files_boundary.join(", ")
                            )
                        };
                        let worker_cwd = task.worktree.as_ref().map_or(cwd.as_str(), |tree| tree.path.as_str());
                        let worker_prompt = build_worker_prompt(
                            &goal,
                            worker_cwd,
                            &canonical,
                            &task.role,
                            &boundary_note,
                            handoff_ctx_ref.as_deref(),
                        );
                        let worker_meta = AgentTurnMeta {
                            model: member_model,
                            thinking: task.thinking.clone(),
                            permission_mode: task.permission_mode.clone(),
                        };
                        let result = if let Some(tree) = &task.worktree {
                            execute_isolated_worker(
                                state, app, &ctrl, &room_id, &step_id, &canonical,
                                &cwd, tree, &worker_meta, &worker_prompt,
                            ).await
                        } else {
                            execute_agent_turn_with_nudge(
                                state,
                                app,
                                &ctrl,
                                &room_id,
                                &step_id,
                                &canonical,
                                &task.role,
                                &cwd,
                                &worker_meta,
                                &worker_prompt,
                                vec![plan_ref.clone(), step_id.clone()],
                                &mut EmptyTurnNudgeTracker::default(),
                            )
                            .await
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
                                            if matches!(s.status.as_str(), "running" | "pending") {
                                                s.status = "skipped".into();
                                                s.error = Some("用户已中止".into());
                                                s.finished_at_ms = Some(finished);
                                                s.duration_ms = Some(duration);
                                            }
                                        }
                                    }
                                }
                                Ok(())
                            })
                            .await;
                            return None;
                        }

                        let obs = match result {
                            Ok(output) => {
                                let _ = edit_state(state, |m| {
                                    let room = galaxia_room_mut(m, &room_id)?;
                                    set_member_status(room, &canonical, "waiting");
                                    let msg_id = stella_id();
                                    let run = room.hive.as_mut().ok_or("Galaxia 协作不存在")?;
                                    if let Some(s) = find_step_mut(run, &step_id) {
                                        s.status = "done".into();
                                        s.result = Some(output.clone());
                                        s.reply_id = Some(msg_id.clone());
                                        s.finished_at_ms = Some(finished);
                                        s.duration_ms = Some(duration);
                                    }
                                    let msg = message(
                                        msg_id,
                                        "agent",
                                        display_name(&canonical),
                                        &output,
                                        Some(canonical.clone()),
                                        vec![],
                                    );
                                    push_room_message(
                                        room,
                                        message_with_kind(msg, "result", vec![plan_ref.clone()]),
                                    );
                                    room.updated_at_ms = finished;
                                    Ok(())
                                })
                                .await;
                                record_galaxia_trail(
                                    state,
                                    worker_cwd,
                                    "galaxia",
                                    &canonical,
                                    &format!("子任务完成 · {}", task.role),
                                    &output.chars().take(240).collect::<String>(),
                                    task.files_boundary.clone(),
                                );
                                ObservationEntry {
                                    turn,
                                    kind: "delegate".into(),
                                    agent: canonical.clone(),
                                    role: task.role,
                                    status: "done".into(),
                                    detail: match &task.worktree {
                                        Some(tree) => format!("工作树 {} · {}\n{output}", tree.branch, tree.path),
                                        None => output,
                                    },
                                }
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
                                        &format!(
                                            "{}（{}）未完成：{err}",
                                            display_name(&canonical),
                                            task.role
                                        ),
                                        None,
                                        vec![],
                                    );
                                    push_room_message(
                                        room,
                                        message_with_kind(msg, "error", vec![plan_ref.clone()]),
                                    );
                                    room.updated_at_ms = finished;
                                    Ok(())
                                })
                                .await;
                                record_galaxia_trail(
                                    state,
                                    worker_cwd,
                                    "galaxia",
                                    &canonical,
                                    &format!("子任务失败 · {}", task.role),
                                    &err,
                                    task.files_boundary.clone(),
                                );
                                ObservationEntry {
                                    turn,
                                    kind: "delegate".into(),
                                    agent: canonical.to_string(),
                                    role: task.role,
                                    status: "error".into(),
                                    detail: format!("ERROR: {err}"),
                                }
                            }
                        };
                        emit_maybe(app, state).await;
                        Some(obs)
                    }
                });

                let results = join_all(worker_futs).await;
                for item in results.into_iter().flatten() {
                    observations.push(item);
                }
                if is_run_cancelled(state, &room_id, &ctrl).await {
                    return Ok(());
                }
            }
            GalaxiaAction::Handoff {
                target_agent,
                role,
                reason,
                context,
                thinking,
                permission_mode,
            } => {
                let step_id = format!("step-{}-t{turn}-handoff", stella_id());
                let now = now_ms();
                let cfg_now = state.config.read().await.clone();
                let check = if max_handoffs > 0 && handoff_count >= max_handoffs {
                    Err(format!("已达移交次数上限（{max_handoffs} 次），请当前主代理自行完成或委派子任务"))
                } else {
                    check_agent_enabled(&cfg_now, &target_agent)
                };
                match check {
                    Ok(target_canonical) => {
                        handoff_count += 1;
                        let from = active_agent.clone();
                        active_agent = target_canonical.clone();
                        active_meta = AgentTurnMeta {
                            model: None,
                            thinking: thinking.clone(),
                            permission_mode: permission_mode.clone(),
                        };
                        latest_handoff_context = (!context.trim().is_empty()).then(|| context.clone());
                        edit_state(state, |m| {
                            let room = galaxia_room_mut(m, &room_id)?;
                            ensure_member(room, &target_canonical, Some(&role));
                            let run = room.hive.as_mut().ok_or("Galaxia 协作不存在")?;
                            run.handoff_count = handoff_count;
                            run.active_agent = Some(target_canonical.clone());
                            run.handoff_chain.push(target_canonical.clone());
                            run.steps.push(HiveStep {
                                id: step_id,
                                agent: target_canonical.clone(),
                                kind: "handoff".into(),
                                status: "done".into(),
                                turn,
                                role: Some(role.clone()),
                                title: Some(format!(
                                    "{} → {}",
                                    display_name(&from),
                                    display_name(&target_canonical)
                                )),
                                parent_id: Some(plan_step_id),
                                reason: Some(reason.clone()),
                                result: Some(context.clone()),
                                thinking,
                                permission_mode,
                                started_at_ms: Some(now),
                                finished_at_ms: Some(now),
                                duration_ms: Some(0),
                                ..Default::default()
                            });
                            let msg = message(
                                stella_id(),
                                "system",
                                "移交",
                                &format!(
                                    "{} 将控制权移交给 {}（{role}）：{reason}",
                                    display_name(&from),
                                    display_name(&target_canonical)
                                ),
                                Some(target_canonical.clone()),
                                vec![target_canonical.clone()],
                            );
                            push_room_message(
                                room,
                                message_with_kind(msg, "handoff", vec![plan_ref.clone()]),
                            );
                            room.updated_at_ms = now;
                            Ok(())
                        })
                        .await?;
                        ctrl.record_progress(now_ms()).await;
                        observations.push(ObservationEntry {
                            turn,
                            kind: "handoff".into(),
                            agent: target_canonical,
                            role,
                            status: "done".into(),
                            detail: format!("由 {from} 移交原因：{reason}\n交接上下文：{context}"),
                        });
                    }
                    Err(err) => {
                        edit_state(state, |m| {
                            let room = galaxia_room_mut(m, &room_id)?;
                            let run = room.hive.as_mut().ok_or("Galaxia 协作不存在")?;
                            run.steps.push(HiveStep {
                                id: step_id,
                                agent: target_agent.clone(),
                                kind: "handoff".into(),
                                status: "error".into(),
                                turn,
                                role: Some(role.clone()),
                                title: Some(format!("移交 {target_agent} 失败")),
                                parent_id: Some(plan_step_id),
                                reason: Some(reason.clone()),
                                error: Some(err.clone()),
                                started_at_ms: Some(now),
                                finished_at_ms: Some(now),
                                duration_ms: Some(0),
                                ..Default::default()
                            });
                            let msg = message(
                                stella_id(),
                                "system",
                                "移交",
                                &format!("移交 {target_agent} 失败：{err}，请重规划"),
                                None,
                                vec![],
                            );
                            push_room_message(
                                room,
                                message_with_kind(msg, "error", vec![plan_ref.clone()]),
                            );
                            room.updated_at_ms = now;
                            Ok(())
                        })
                        .await?;
                        observations.push(ObservationEntry {
                            turn,
                            kind: "handoff".into(),
                            agent: target_agent,
                            role,
                            status: "error".into(),
                            detail: format!("HANDOFF ERROR: {err}。请重规划。"),
                        });
                    }
                }
                emit_maybe(app, state).await;
            }
            GalaxiaAction::Complete { summary } => {
                let now = now_ms();
                edit_state(state, |m| {
                    let room = galaxia_room_mut(m, &room_id)?;
                    reset_all_members_waiting(room);
                    let run = room.hive.as_mut().ok_or("Galaxia 协作不存在")?;
                    run.status = "completed".into();
                    run.paused = false;
                    run.summary = Some(summary.clone());
                    run.steps.push(HiveStep {
                        id: format!("step-{}-t{turn}-complete", stella_id()),
                        agent: active_agent.clone(),
                        kind: "complete".into(),
                        status: "done".into(),
                        turn,
                        role: Some("主代理汇总".into()),
                        title: Some("任务完成".into()),
                        parent_id: Some(plan_step_id),
                        result: Some(summary.clone()),
                        started_at_ms: Some(now),
                        finished_at_ms: Some(now),
                        duration_ms: Some(0),
                        ..Default::default()
                    });
                    room.updated_at_ms = now;
                    Ok(())
                })
                .await?;
                record_galaxia_trail(
                    state,
                    &cwd,
                    "galaxia",
                    &active_agent,
                    "Galaxia 协作完成",
                    &summary.chars().take(280).collect::<String>(),
                    vec![],
                );
                emit_maybe(app, state).await;
                return Ok(());
            }
        }
    }

    // An explicit turn limit stops the run; it is not evidence that the goal is complete.
    if is_run_cancelled(state, &room_id, &ctrl).await {
        return Ok(());
    }
    let summary = synthesize_max_turns_summary(max_turns, &observations);
    let now = now_ms();
    edit_state(state, |m| {
        let room = galaxia_room_mut(m, &room_id)?;
        reset_all_members_waiting(room);
        let run = room.hive.as_mut().ok_or("Galaxia 协作不存在")?;
        run.status = "interrupted".into();
        run.paused = false;
        run.summary = Some(summary.clone());
        run.steps.push(HiveStep {
            id: format!("step-{}-max-turns", stella_id()),
            agent: active_agent.clone(),
            kind: "summary".into(),
            status: "interrupted".into(),
            turn: max_turns,
            role: Some("轮次上限".into()),
            title: Some("达到轮次上限，协作未完成".into()),
            result: Some(summary.clone()),
            started_at_ms: Some(now),
            finished_at_ms: Some(now),
            duration_ms: Some(0),
            ..Default::default()
        });
        let msg = message(stella_id(), "system", "调度", &summary, None, vec![]);
        let refs = latest_room_ref(room).into_iter().collect();
        push_room_message(room, message_with_kind(msg, "result", refs));
        room.updated_at_ms = now;
        Ok(())
    })
    .await?;
    record_galaxia_trail(
        state,
        &cwd,
        "galaxia",
        &active_agent,
        "Galaxia 达到指定轮次上限",
        &summary.chars().take(280).collect::<String>(),
        vec![],
    );
    emit_maybe(app, state).await;
    Ok(())
}

async fn save_worktree_state(
    state: &AppState,
    room_id: &str,
    step_id: &str,
    project: &str,
    tree: &crate::worktrees::TaskTree,
    phase: &str,
) -> Result<(), String> {
    edit_state(state, |m| {
        let room = galaxia_room_mut(m, room_id)?;
        if room.project_dir != project {
            return Err("任务所属项目已变化".into());
        }
        let run = room.hive.as_mut().ok_or("Galaxia 协作不存在")?;
        let step = find_step_mut(run, step_id).ok_or("找不到独立任务")?;
        if step.worktree.as_ref() != Some(tree) {
            return Err("任务工作树已变化".into());
        }
        if matches!(phase, "preparing" | "ready") && step.status != "running" {
            return Err("任务已停止".into());
        }
        step.worktree_state = Some(phase.to_owned());
        room.updated_at_ms = now_ms();
        Ok(())
    }).await?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn execute_isolated_worker(
    state: &AppState,
    app: Option<&AppHandle>,
    ctrl: &RunControl,
    room_id: &str,
    step_id: &str,
    agent: &str,
    project: &str,
    tree: &crate::worktrees::TaskTree,
    meta: &AgentTurnMeta,
    prompt: &str,
) -> Result<String, String> {
    let save = |phase| save_worktree_state(state, room_id, step_id, project, tree, phase);
    save("preparing").await?;
    emit_maybe(app, state).await;
    let setup = tokio::select! {
        biased;
        _ = async {
            loop {
                let notified = ctrl.notify.notified();
                tokio::pin!(notified);
                notified.as_mut().enable();
                if ctrl.is_cancelled() { return; }
                notified.await;
            }
        } => Err("已中止工作树准备，可能有部分文件，请先检查".to_owned()),
        result = tree.setup(project) => result,
    };
    if let Err(err) = setup {
        let _ = save("setup_failed").await;
        return Err(format!("独立工作树准备失败，未启动执行代理（{}）：{err}", tree.path));
    }

    // A write may already have succeeded even when the CLI returns no output.
    // Keep one invocation and leave the checkout available for inspection.
    let result = async {
        save("ready").await?;
        emit_maybe(app, state).await;
        if is_run_cancelled(state, room_id, ctrl).await {
            return Err("任务已中止".to_owned());
        }
        execute_agent_turn(state, agent, &tree.path, meta, prompt, ctrl).await
    }.await;
    let phase = if tree.release(project).await.is_ok() { "retained" } else { "check_lock" };
    let _ = save(phase).await;
    result
}
