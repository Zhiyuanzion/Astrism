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

fn draft_message<'a>(
    nexus: &'a mut StellaState,
    message_id: &str,
) -> Result<&'a mut StellaMessage, String> {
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

pub async fn stella_cancel_plan(state: &Store, message_id: String) -> Result<StellaState, String> {
    edit_state(state, |nexus| {
        if let Some(plan) = &mut draft_message(nexus, &message_id)?.plan {
            plan.status = "cancelled".to_string();
        }
        Ok(())
    })
    .await
}

pub async fn stella_add_memory(
    state: &Store,
    tag: String,
    content: String,
    pinned: Option<bool>,
) -> Result<StellaState, String> {
    let memory = new_memory(tag, content, pinned.unwrap_or(false));
    insert_memory(state, &memory).await
}

pub(super) async fn clear_memories_internal(state: &Store) -> Result<StellaState, String> {
    let snapshot = edit_state(state, |nexus| {
        nexus.memories.clear();
        Ok(())
    })
    .await?;
    memory_changed(state, json!({"op":"clear"})).await?;
    Ok(snapshot)
}

pub async fn stella_clear_memories(state: &Store) -> Result<StellaState, String> {
    clear_memories_internal(state).await
}

pub async fn stella_delete_memory(state: &Store, id: String) -> Result<StellaState, String> {
    let snapshot = edit_state(state, |nexus| {
        nexus.memories.retain(|memory| memory.id != id);
        Ok(())
    })
    .await?;
    memory_changed(state, json!({"op":"delete","id":id})).await?;
    Ok(snapshot)
}

pub async fn stella_toggle_memory_pin(state: &Store, id: String) -> Result<StellaState, String> {
    let mut new_pinned = false;
    let snapshot = edit_state(state, |nexus| {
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
    memory_changed(state, json!({"op":"pin","id":id,"pinned":new_pinned})).await?;
    Ok(snapshot)
}

pub async fn stella_upsert_schedule(
    state: &Store,
    id: Option<String>,
    name: String,
    kind: String,
    target: String,
    payload: String,
    interval_minutes: u64,
    enabled: bool,
) -> Result<StellaState, String> {
    let kind = kind.trim().to_ascii_lowercase();

    if !matches!(kind.as_str(), "agent" | "aria2") {
        return Err("定时任务类型必须为 agent 或 aria2".to_string());
    }
    let interval_minutes = interval_minutes.max(1);
    edit_state(state, |nexus| {
        let target = if kind == "agent" {
            target_agent(&target, &nexus.brain_agent)
        } else {
            target.trim().to_string()
        };
        let id = id
            .filter(|id| !id.trim().is_empty())
            .unwrap_or_else(stella_id);
        let existing = nexus
            .schedules
            .iter_mut()
            .find(|schedule| schedule.id == id);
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

pub async fn stella_delete_schedule(state: &Store, id: String) -> Result<StellaState, String> {
    edit_state(state, |nexus| {
        nexus.schedules.retain(|schedule| schedule.id != id);
        Ok(())
    })
    .await
}

pub async fn stella_toggle_schedule(
    state: &Store,
    id: String,
    enabled: bool,
) -> Result<StellaState, String> {
    edit_state(state, |nexus| {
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

async fn download(url: &str) -> Result<String, String> {
    let result = service("aria2", "download", json!({"url":url})).await?;
    result
        .as_str()
        .or_else(|| result["gid"].as_str())
        .map(str::to_owned)
        .ok_or("下载服务没有返回任务 ID".into())
}

pub(super) async fn dispatch(
    store: &'static Store,
    id: &str,
    mut plan: StellaPlan,
) -> Result<StellaState, String> {
    let mid = stella_id();
    plan.status = "dispatched".into();
    for step in &mut plan.steps {
        if step.id.is_empty() {
            step.id = stella_id()
        }
        prompt::reset_step(step);
    }
    let claimed = edit_state(store, |s| {
        let m = draft_message(s, id)?;
        m.mission_id = Some(mid.clone());
        m.plan = Some(plan.clone());
        let mut mission = StellaMission {
            id: mid.clone(),
            goal: plan.summary.clone(),
            steps: plan.steps.clone(),
            created_at_ms: now_ms(),
            ..Default::default()
        };
        update_mission_status(&mut mission);
        s.missions.insert(0, mission);
        Ok(())
    })
    .await?;
    for (i, mut step) in plan
        .steps
        .into_iter()
        .enumerate()
        .filter(|(_, s)| s.enabled)
    {
        let target = target_agent(&step.target, &claimed.brain_agent);
        if step.kind == "agent" {
            let key = format!("nexus-{mid}-{i}");
            step.status = "dispatched".into();
            step.ref_id = Some(key.clone());
            edit_state(store, |s| store_step(s, &mid, i, step.clone())).await?;
            let mid = mid.clone();
            tokio::spawn(async move {
                match agents::turn(
                    "stella",
                    &target,
                    step.cwd.as_deref(),
                    &key,
                    None,
                    None,
                    &step.payload,
                )
                .await
                {
                    Ok(turn) => {
                        step.result = Some(turn.reply);
                        step.status = "done".into();
                        if let Some(s) = turn.agent_session_id {
                            step.ref_id = Some(s)
                        }
                    }
                    Err(e) => {
                        step.status = "failed".into();
                        step.error = Some(e)
                    }
                }
                if let Err(e) = edit_state(store, |s| store_step(s, &mid, i, step))
                    .await
                    .and_then(|_| store.emit_update())
                {
                    eprintln!("保存 Stella 步骤失败：{e}");
                }
            });
            continue;
        }
        let result: Result<String, String> = match step.kind.as_str() {
            "memory" => {
                let m = new_memory(step.target.clone(), step.payload.clone(), false);
                insert_memory(store, &m).await.map(|_| m.id)
            }
            "schedule" => {
                let id = stella_id();
                stella_upsert_schedule(
                    store,
                    Some(id.clone()),
                    step.title.clone(),
                    "agent".into(),
                    target,
                    step.payload.clone(),
                    step.interval_minutes.unwrap_or(60),
                    true,
                )
                .await
                .map(|_| id)
            }
            "swarm" => {
                let members = if step.swarm_members.is_empty() {
                    vec![GalaxiaMemberSpec {
                        agent_type: claimed.brain_agent.clone(),
                        ..Default::default()
                    }]
                } else {
                    step.swarm_members.clone()
                };
                service("swarm-rooms","rooms.create",json!({"title":step.title,"goal":step.target,"cwd":step.cwd.as_deref().unwrap_or(""),"opening":step.payload,"chiefName":claimed.chief_name,"members":members})).await.and_then(|v|v.as_str().map(str::to_owned).ok_or("群聊未返回房间 ID".into()))
            }
            "aria2" => download(&step.target).await,
            other => Err(format!("不支持的步骤类型: {other}")),
        };
        match result {
            Ok(id) => {
                step.status = "done".into();
                step.ref_id = Some(id)
            }
            Err(e) => {
                step.status = "failed".into();
                step.error = Some(e)
            }
        }
        edit_state(store, |s| store_step(s, &mid, i, step)).await?;
    }
    store.emit_update()
}

pub(super) async fn run_schedule(
    store: &Store,
    id: &str,
    manual: bool,
) -> Result<StellaState, String> {
    let (_, claimed) = update_state(store, |s| {
        let Some(sc) = s.schedules.iter_mut().find(|s| s.id == id) else {
            return if manual {
                Err("找不到 Stella 定时任务".into())
            } else {
                Ok(None)
            };
        };
        let now = now_ms();
        if sc.last_status.as_deref() == Some("运行中")
            || (!manual && (!sc.enabled || sc.next_run_ms > now))
        {
            return Ok(None);
        }
        sc.last_status = Some("运行中".into());
        sc.last_run_ms = Some(now);
        sc.next_run_ms = next_run(now, sc.interval_minutes);
        Ok(Some(sc.clone()))
    })
    .await?;
    let Some(sc) = claimed else {
        return store.read();
    };
    let result = match sc.kind.as_str() {
        "agent" => agents::turn(
            "schedule",
            &sc.target,
            None,
            &format!("sched-{}", sc.id),
            None,
            None,
            &sc.payload,
        )
        .await
        .map(|_| ()),
        "aria2" => download(&sc.target).await.map(|_| ()),
        kind => Err(format!("不支持的定时任务类型：{kind}")),
    };
    edit_state(store, |s| {
        if let Some(s) = s.schedules.iter_mut().find(|s| {
            s.id == id
                && s.last_run_ms == sc.last_run_ms
                && s.last_status.as_deref() == Some("运行中")
        }) {
            s.last_status = Some(
                result
                    .map(|_| "执行成功".into())
                    .unwrap_or_else(|e| format!("执行失败: {e}")),
            );
        }
        Ok(())
    })
    .await?;
    store.emit_update()
}
pub(super) fn start_scheduler(store: &'static Store) {
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(30)).await;
            if let Ok(snapshot) = store.read() {
                for sc in snapshot.schedules.iter().filter(|s| {
                    s.enabled
                        && s.next_run_ms <= now_ms()
                        && s.last_status.as_deref() != Some("运行中")
                }) {
                    let id = sc.id.clone();
                    tokio::spawn(async move {
                        if let Err(e) = run_schedule(store, &id, false).await {
                            eprintln!("{e}")
                        }
                    });
                }
            }
        }
    });
}

/// A work-turn memory edit is owned by this process just like the UI action;
/// never send it to the desktop's pre-migration, cached writer.
pub(super) async fn manage_memory(store: &Store, args: Value) -> Reply {
    match args["action"].as_str() {
        Some("add") => {
            let tag = opt_str(&args, "tag").unwrap_or_else(|| "通用".into());
            let content = opt_str(&args, "content").ok_or("add 操作需要提供 content")?;
            let m = new_memory(tag, content, args["pinned"].as_bool().unwrap_or(false));
            insert_memory(store, &m).await?;
            Ok(json!({"ok":true,"action":"add","id":m.id,"tag":m.tag,"pinned":m.pinned}))
        }
        Some("delete") => {
            let id = opt_str(&args, "id").ok_or("delete 操作需要提供 id")?;
            stella_delete_memory(store, id.clone()).await?;
            Ok(json!({"ok":true,"action":"delete","id":id}))
        }
        Some("clear") => {
            stella_clear_memories(store).await?;
            Ok(json!({"ok":true,"action":"clear"}))
        }
        _ => Err("manage_memory 的 action 只能是 add、delete 或 clear".into()),
    }
}

async fn insert_memory(store: &Store, m: &StellaMemory) -> Result<StellaState, String> {
    let snapshot = edit_state(store, |s| {
        s.memories.insert(0, m.clone());
        Ok(())
    })
    .await?;
    memory_changed(store, json!({"op":"add","memory":m})).await?;
    Ok(snapshot)
}

pub(super) async fn recall(store: &Store, args: &Value) -> Reply {
    let q = opt_str(args, "query").ok_or("记忆查询需要具体关键词")?;
    let limit = args["limit"]
        .as_u64()
        .and_then(|v| usize::try_from(v).ok())
        .unwrap_or(3);
    if let Ok(Value::Array(matches)) =
        service("mirage", "stella.recall", json!({"query":q,"limit":limit})).await
    {
        return Ok(json!({"source":"Mirage","query":q,"matches":matches}));
    }
    let needle = q.to_lowercase();
    let mut rows = store.read()?.memories;
    rows.retain(|m| {
        m.tag.to_lowercase().contains(&needle) || m.content.to_lowercase().contains(&needle)
    });
    rows.sort_by_key(|m| {
        (
            std::cmp::Reverse(m.pinned),
            std::cmp::Reverse(m.created_at_ms),
        )
    });
    rows.truncate(limit);
    Ok(json!({"source":"Stella","query":q,"matches":rows}))
}

/// Called only after an installed generation owns execution. Never automatically
/// repeat a request whose result was lost when the previous process exited.
pub(super) async fn recover_interrupted(s: &Store) -> Result<(), String> {
    edit_state(s, |n| {
        for job in &mut n.schedules {
            if job.last_status.as_deref() == Some("运行中") {
                job.last_status = Some("应用退出时尚未记录执行结果".into());
            }
        }
        for mission in &mut n.missions {
            if mission.status != "active" {
                continue;
            }
            for step in &mut mission.steps {
                if matches!(step.status.as_str(), "pending" | "dispatched") {
                    step.status = "failed".into();
                    step.error = Some("上次 Stella 退出时未记录结果；未重试".into());
                }
            }
            update_mission_status(mission);
            sync_message_steps(&mut n.messages, mission);
        }
        Ok(())
    })
    .await
    .map(drop)
}
