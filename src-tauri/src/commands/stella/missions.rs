use super::*;

pub(super) fn update_mission_status(mission: &mut StellaMission) {
    let status = if mission
        .steps
        .iter()
        .any(|step| matches!(step.status.as_str(), "pending" | "dispatched"))
    {
        "active"
    } else if mission.steps.iter().any(|step| step.status == "failed") {
        "partial_failed"
    } else {
        "completed"
    };
    mission.status = status.to_string();
    mission.updated_at_ms = now_ms();
}

pub(super) fn sync_message_steps(messages: &mut [StellaMessage], mission: &StellaMission) {
    if let Some(plan) = messages
        .iter_mut()
        .find(|message| message.mission_id.as_deref() == Some(&mission.id))
        .and_then(|message| message.plan.as_mut())
    {
        plan.steps.clone_from(&mission.steps);
    }
}

fn store_step(
    nexus: &mut StellaState,
    mission_id: &str,
    step_index: usize,
    step: StellaStep,
) -> Result<(), String> {
    let mission = nexus
        .missions
        .iter_mut()
        .find(|mission| mission.id == mission_id)
        .ok_or_else(|| "找不到 Stella 任务".to_string())?;
    mission.steps[step_index] = step;
    update_mission_status(mission);
    sync_message_steps(&mut nexus.messages, mission);
    Ok(())
}

fn draft_message<'a>(nexus: &'a mut StellaState, message_id: &str) -> Result<&'a mut StellaMessage, String> {
    let message = nexus
        .messages
        .iter_mut()
        .find(|message| message.id == message_id)
        .ok_or_else(|| "找不到 Stella 消息".to_string())?;
    match message.plan.as_ref().map(|plan| plan.status.as_str()) {
        Some("draft") => Ok(message),
        Some(_) => Err("该计划已处理".to_string()),
        None => Err("该消息没有调度计划".to_string()),
    }
}

pub(super) fn new_memory(tag: String, content: String, pinned: bool) -> StellaMemory {
    StellaMemory {
        id: stella_id(),
        tag,
        content,
        pinned,
        created_at_ms: now_ms(),
    }
}

fn next_run(now: u64, interval_minutes: u64) -> u64 {
    now.saturating_add(interval_minutes.max(1).saturating_mul(60_000))
}

fn set_step_reference(step: &mut StellaStep, status: &str, result: Result<String, String>) {
    match result {
        Ok(id) => {
            step.status = status.to_string();
            step.ref_id = Some(id);
        }
        Err(err) => {
            step.status = "failed".to_string();
            step.error = Some(err);
        }
    }
}

fn spawn_agent_step(
    app: AppHandle,
    mission_id: String,
    step_index: usize,
    mut step: StellaStep,
    agent: String,
) {
    tokio::spawn(async move {
        let state = app.state::<AppState>();
        let session_id = format!("nexus-{mission_id}-{step_index}");
        let result = agent_turn_reply(
            &state,
            &agent,
            step.cwd.as_deref(),
            Some(&session_id),
            None,
            None,
            false,
            &step.payload,
            super::super::herdr::TurnLimit::Background,
            None,
        )
        .await;
        match result {
            Ok(reply) => {
                step.status = "done".to_string();
                step.result = Some(reply.reply);
            }
            Err(err) => {
                step.status = "failed".to_string();
                step.error = Some(err);
            }
        }
        match edit_state(&state, |nexus| store_step(nexus, &mission_id, step_index, step)).await {
            Ok(_) => {
                emit_update(&app, &state).await;
            }
            Err(err) => eprintln!("保存 Stella 派发结果失败: {err}"),
        }
    });
}

#[tauri::command]
pub async fn stella_dispatch_plan(
    app: AppHandle,
    state: State<'_, AppState>,
    message_id: String,
    mut plan: StellaPlan,
) -> Result<StellaState, String> {
    if plan.steps.iter().any(|s| s.enabled && s.kind == "aria2") {
        plugins::require_downloads(&state).await?;
    }
    plan.status = "dispatched".to_string();
    for step in &mut plan.steps {
        if step.id.is_empty() {
            step.id = stella_id();
        }
        reset_step(step);
    }

    // Claim the draft before any external request so it can only be dispatched once.
    let mission_id = stella_id();
    let started = edit_state(&state, |nexus| {
        let message = draft_message(nexus, &message_id)?;
        message.mission_id = Some(mission_id.clone());
        message.plan = Some(plan.clone());

        let mut mission = StellaMission {
            id: mission_id.clone(),
            goal: plan.summary.clone(),
            steps: plan.steps.clone(),
            created_at_ms: now_ms(),
            ..StellaMission::default()
        };
        update_mission_status(&mut mission);
        nexus.missions.insert(0, mission);
        Ok(())
    })
    .await?;
    for (index, mut step) in plan.steps.into_iter().enumerate().filter(|(_, step)| step.enabled) {
        match step.kind.as_str() {
            "memory" | "schedule" => {
                let mut created_mem: Option<StellaMemory> = None;
                edit_state(&state, |nexus| {
                    let id = if step.kind == "memory" {
                        let memory = new_memory(step.target.clone(), step.payload.clone(), false);
                        let id = memory.id.clone();
                        created_mem = Some(memory.clone());
                        nexus.memories.insert(0, memory);
                        id
                    } else {
                        let interval_minutes = step.interval_minutes.unwrap_or(60).max(1);
                        let schedule = StellaSchedule {
                            id: stella_id(),
                            name: step.title.clone(),
                            target: target_agent(&step.target, &started.brain_agent),
                            payload: step.payload.clone(),
                            interval_minutes,
                            next_run_ms: next_run(now_ms(), interval_minutes),
                            enabled: true,
                            ..StellaSchedule::default()
                        };
                        let id = schedule.id.clone();
                        nexus.schedules.insert(0, schedule);
                        id
                    };
                    set_step_reference(&mut step, "done", Ok(id));
                    store_step(nexus, &mission_id, index, step)
                })
                .await?;
                if let Some(mem) = created_mem {
                    plugins::mirage::mirror_stella_add(&state, &mem).await;
                }
            }
            "aria2" => {
                let result = plugins::download(&state, &step.target).await;
                set_step_reference(&mut step, "done", result);
                edit_state(&state, |nexus| store_step(nexus, &mission_id, index, step)).await?;
            }
            "agent" => {
                let agent = target_agent(&step.target, &started.brain_agent);
                set_step_reference(&mut step, "dispatched", Ok(format!("nexus-{mission_id}-{index}")));
                edit_state(&state, |nexus| store_step(nexus, &mission_id, index, step.clone())).await?;
                spawn_agent_step(app.clone(), mission_id.clone(), index, step, agent);
            }
            "swarm" => {
                let room_title = if step.title.trim().is_empty() {
                    "Stella 协作群".to_string()
                } else {
                    step.title.trim().to_string()
                };
                let room_goal = step.target.trim().to_string();
                let room_dir = step.cwd.clone().unwrap_or_default().trim().to_string();
                let opening = step.payload.trim().to_string();
                let specs = if step.swarm_members.is_empty() {
                    vec![GalaxiaMemberSpec {
                        agent_type: started.brain_agent.clone(),
                        ..GalaxiaMemberSpec::default()
                    }]
                } else {
                    step.swarm_members.clone()
                };
                let mut built_members: Vec<GalaxiaMember> = Vec::new();
                let mut build_err: Option<String> = None;
                for spec in &specs {
                    match build_galaxia_member(&built_members, spec) {
                        Ok(m) => built_members.push(m),
                        Err(err) => {
                            build_err = Some(err);
                            break;
                        }
                    }
                }
                if let Some(err) = build_err {
                    set_step_reference(&mut step, "failed", Err(err));
                    edit_state(&state, |nexus| store_step(nexus, &mission_id, index, step)).await?;
                } else {
                    let room_id = stella_id();
                    let now = now_ms();
                    let mut kickoff: Option<(String, Vec<Option<String>>)> = None;
                    let mut room = GalaxiaRoom {
                        id: room_id.clone(),
                        title: room_title,
                        goal: room_goal,
                        project_dir: room_dir,
                        members: built_members.clone(),
                        messages: Vec::new(),
                        created_at_ms: now,
                        updated_at_ms: now,
                        ..GalaxiaRoom::default()
                    };
                    if !opening.is_empty() {
                        let mentions = parse_galaxia_mentions(&opening, &built_members);
                        let msg_id = stella_id();
                        galaxia::push_room_message(
                            &mut room,
                            GalaxiaMessage {
                                id: msg_id.clone(),
                                sender_type: "chief".to_string(),
                                sender_name: started.chief_name.clone(),
                                content: opening.clone(),
                                mentions: mentions.clone(),
                                timestamp_ms: now,
                                ..GalaxiaMessage::default()
                            },
                        );
                        if !mentions.is_empty() {
                            kickoff = Some((msg_id, mentions.into_iter().map(Some).collect()));
                        }
                    }
                    let room_id_for_step = room_id.clone();
                    edit_state(&state, |nexus| {
                        nexus.swarm_rooms.insert(0, room);
                        set_step_reference(&mut step, "done", Ok(room_id_for_step));
                        store_step(nexus, &mission_id, index, step)
                    })
                    .await?;
                    if let Some((anchor_id, targets)) = kickoff {
                        let track_room_id = room_id.clone();
                        let chain = GalaxiaChain {
                            app: app.clone(),
                            room_id,
                            trigger_id: anchor_id.clone(),
                            anchor_id,
                            live_context: String::new(),
                            feature_cwd: None,
                        };
                        let handle = tokio::spawn(chain.run(targets, 0, HashSet::new()));
                        rooms::track_galaxia_task(&track_room_id, handle.abort_handle());
                    }
                }
            }
            _ => {
                step.status = "failed".to_string();
                step.error = Some(format!("不支持的步骤类型: {}", step.kind));
                edit_state(&state, |nexus| store_step(nexus, &mission_id, index, step)).await?;
            }
        }
    }
    Ok(emit_update(&app, &state).await)
}

#[tauri::command]
pub async fn stella_cancel_plan(
    state: State<'_, AppState>,
    message_id: String,
) -> Result<StellaState, String> {
    edit_state(&state, |nexus| {
        if let Some(plan) = &mut draft_message(nexus, &message_id)?.plan {
            plan.status = "cancelled".to_string();
        }
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn stella_add_memory(
    state: State<'_, AppState>,
    tag: String,
    content: String,
    pinned: Option<bool>,
) -> Result<StellaState, String> {
    let memory = new_memory(tag, content, pinned.unwrap_or(false));
    let snapshot = edit_state(&state, |nexus| {
        nexus.memories.insert(0, memory.clone());
        Ok(())
    })
    .await?;
    plugins::mirage::mirror_stella_add(&state, &memory).await;
    Ok(snapshot)
}

pub(super) async fn clear_memories_internal(state: &AppState) -> Result<StellaState, String> {
    let snapshot = edit_state(state, |nexus| {
        nexus.memories.clear();
        Ok(())
    })
    .await?;
    plugins::mirage::mirror_stella_clear(state).await;
    Ok(snapshot)
}

#[tauri::command]
pub async fn stella_clear_memories(state: State<'_, AppState>) -> Result<StellaState, String> {
    clear_memories_internal(&state).await
}

#[tauri::command]
pub async fn stella_delete_memory(state: State<'_, AppState>, id: String) -> Result<StellaState, String> {
    let snapshot = edit_state(&state, |nexus| {
        nexus.memories.retain(|memory| memory.id != id);
        Ok(())
    })
    .await?;
    plugins::mirage::mirror_stella_delete(&state, &id).await;
    Ok(snapshot)
}

#[tauri::command]
pub async fn stella_toggle_memory_pin(
    state: State<'_, AppState>,
    id: String,
) -> Result<StellaState, String> {
    let mut new_pinned = false;
    let snapshot = edit_state(&state, |nexus| {
        let memory = nexus
            .memories
            .iter_mut()
            .find(|memory| memory.id == id)
            .ok_or_else(|| "找不到 Stella 记忆".to_string())?;
        memory.pinned = !memory.pinned;
        new_pinned = memory.pinned;
        Ok(())
    })
    .await?;
    plugins::mirage::mirror_stella_toggle_pin(&state, &id, new_pinned).await;
    Ok(snapshot)
}

#[tauri::command]
pub async fn stella_upsert_schedule(
    state: State<'_, AppState>,
    id: Option<String>,
    name: String,
    kind: String,
    target: String,
    payload: String,
    interval_minutes: u64,
    enabled: bool,
) -> Result<StellaState, String> {
    let kind = kind.trim().to_ascii_lowercase();
    if kind == "aria2" { plugins::require_downloads(&state).await?; }
    if !matches!(kind.as_str(), "agent" | "aria2") {
        return Err("定时任务类型必须为 agent 或 aria2".to_string());
    }
    let interval_minutes = interval_minutes.max(1);
    edit_state(&state, |nexus| {
        let target = if kind == "agent" {
            target_agent(&target, &nexus.brain_agent)
        } else {
            target.trim().to_string()
        };
        let id = id.filter(|id| !id.trim().is_empty()).unwrap_or_else(stella_id);
        let existing = nexus.schedules.iter_mut().find(|schedule| schedule.id == id);
        let mut schedule = StellaSchedule {
            id,
            name,
            kind,
            target,
            payload,
            interval_minutes,
            enabled,
            next_run_ms: next_run(now_ms(), interval_minutes),
            ..StellaSchedule::default()
        };
        if let Some(existing) = existing {
            schedule.last_run_ms = existing.last_run_ms;
            schedule.last_status = existing.last_status.take();
            *existing = schedule;
        } else {
            nexus.schedules.insert(0, schedule);
        }
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn stella_delete_schedule(
    state: State<'_, AppState>,
    id: String,
) -> Result<StellaState, String> {
    edit_state(&state, |nexus| {
        nexus.schedules.retain(|schedule| schedule.id != id);
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn stella_toggle_schedule(
    state: State<'_, AppState>,
    id: String,
    enabled: bool,
) -> Result<StellaState, String> {
    edit_state(&state, |nexus| {
        let schedule = nexus
            .schedules
            .iter_mut()
            .find(|schedule| schedule.id == id)
            .ok_or_else(|| "找不到 Stella 定时任务".to_string())?;
        if enabled && !schedule.enabled {
            schedule.next_run_ms = next_run(now_ms(), schedule.interval_minutes);
        }
        schedule.enabled = enabled;
        Ok(())
    })
    .await
}

async fn execute_schedule(
    _app: &AppHandle,
    state: &AppState,
    schedule: &StellaSchedule,
) -> Result<(), String> {
    match schedule.kind.as_str() {
        "agent" => {
            let session_id = format!("sched-{}", schedule.id);
            agent_turn_reply(
                state,
                &schedule.target,
                None,
                Some(&session_id),
                None,
                None,
                false,
                &schedule.payload,
                super::super::herdr::TurnLimit::Background,
                None,
            )
            .await?;
        }
        "aria2" => {
            plugins::download(state, &schedule.target).await?;
        }
        _ => return Err(format!("不支持的定时任务类型: {}", schedule.kind)),
    }
    Ok(())
}

async fn run_schedule(
    app: &AppHandle,
    state: &AppState,
    id: &str,
    manual: bool,
) -> Result<StellaState, String> {
    let downloads = plugins::require_downloads(state).await;
    let (_, claimed) = update_state(state, |nexus| {
        let Some(schedule) = nexus.schedules.iter_mut().find(|schedule| schedule.id == id) else {
            return if manual { Err("找不到 Stella 定时任务".to_string()) } else { Ok(None) };
        };
        if schedule.kind == "aria2" && downloads.is_err() {
            return if manual { downloads.map(|_| None) } else { Ok(None) };
        }
        let now = now_ms();
        if schedule.last_status.as_deref() == Some(SCHEDULE_RUNNING)
            || (!manual && (!schedule.enabled || schedule.next_run_ms > now))
        {
            return Ok(None);
        }
        schedule.last_run_ms = Some(now);
        schedule.next_run_ms = next_run(now, schedule.interval_minutes);
        schedule.last_status = Some(SCHEDULE_RUNNING.to_string());
        Ok(Some(schedule.clone()))
    })
    .await?;
    let Some(claimed) = claimed else {
        return Ok(state.stella_state.read().await.clone());
    };

    let result = execute_schedule(app, state, &claimed).await;
    edit_state(state, |nexus| {
        if let Some(schedule) = nexus.schedules.iter_mut().find(|schedule| {
            schedule.id == id
                && schedule.last_run_ms == claimed.last_run_ms
                && schedule.last_status.as_deref() == Some(SCHEDULE_RUNNING)
        }) {
            schedule.last_status = Some(match result {
                Ok(()) => "执行成功".to_string(),
                Err(err) => format!("执行失败: {err}"),
            });
        }
        Ok(())
    })
    .await?;
    Ok(emit_update(app, state).await)
}

#[tauri::command]
pub async fn stella_run_schedule_now(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<StellaState, String> {
    run_schedule(&app, &state, &id, true).await
}

pub fn spawn_stella_scheduler_loop(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(30)).await;
            let state = app.state::<AppState>();
            let now = now_ms();
            let downloads = plugins::require_downloads(&state).await.is_ok();
            let due: Vec<_> = state
                .stella_state
                .read()
                .await
                .schedules
                .iter()
                .filter(|schedule| {
                    schedule.enabled
                        && (schedule.kind != "aria2" || downloads)
                        && schedule.next_run_ms <= now
                        && schedule.last_status.as_deref() != Some(SCHEDULE_RUNNING)
                })
                .map(|schedule| schedule.id.clone())
                .collect();
            for id in due {
                let app = app.clone();
                tokio::spawn(async move {
                    let state = app.state::<AppState>();
                    if let Err(err) = run_schedule(&app, &state, &id, false).await {
                        eprintln!("运行 Stella 定时任务 {id} 失败: {err}");
                    }
                });
            }
        }
    });
}
