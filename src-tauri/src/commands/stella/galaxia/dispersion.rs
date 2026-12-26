use super::*;

fn parse_dispersion_override_tasks(
    existing: &[PendingDispersionTask],
    raw_tasks: Vec<Value>,
) -> Result<Vec<PendingDispersionTask>, String> {
    if raw_tasks.is_empty() {
        return Err("确认派发的任务列表不能为空".into());
    }
    if raw_tasks.len() > MAX_TASKS_PER_TURN {
        return Err(format!("单次最多支持 {MAX_TASKS_PER_TURN} 个并行子任务"));
    }
    let mut out = Vec::with_capacity(raw_tasks.len());
    for (idx, item) in raw_tasks.iter().enumerate() {
        let obj = item
            .as_object()
            .ok_or_else(|| format!("tasks[{idx}] 必须是 JSON 对象"))?;
        let raw_id = json_string(obj, &["id"]);
        let base = raw_id
            .as_deref()
            .and_then(|id| existing.iter().find(|e| e.id == id))
            .or_else(|| existing.get(idx));
        let id = raw_id
            .or_else(|| base.map(|b| b.id.clone()))
            .unwrap_or_else(|| format!("t{}", idx + 1));
        let agent = json_string(obj, &["agent", "target_agent"])
            .or_else(|| base.map(|b| b.agent.clone()))
            .ok_or_else(|| format!("tasks[{idx}] 缺少 agent"))?;
        let role = json_string(obj, &["role", "title"])
            .or_else(|| base.map(|b| b.role.clone()))
            .unwrap_or_else(|| "子任务执行".into());
        let task = json_string(obj, &["task", "prompt", "brief", "instruction"])
            .or_else(|| base.map(|b| b.task.clone()))
            .ok_or_else(|| format!("tasks[{idx}] 缺少 task"))?;
        let files_boundary = if obj.contains_key("files_boundary") || obj.contains_key("filesBoundary")
        {
            json_string_list(obj, &["files_boundary", "filesBoundary"])
        } else {
            base.map(|b| b.files_boundary.clone()).unwrap_or_default()
        };
        let thinking = if obj.contains_key("thinking") {
            json_string(obj, &["thinking"])
        } else {
            base.and_then(|b| b.thinking.clone())
        };
        let permission_mode = if obj.contains_key("permission_mode") {
            json_string(obj, &["permission_mode"])
        } else {
            base.and_then(|b| b.permission_mode.clone())
        };
        out.push(PendingDispersionTask {
            id,
            agent,
            role,
            task,
            files_boundary,
            thinking,
            permission_mode,
        });
    }
    Ok(out)
}

async fn set_dispersion_mode_inner(
    state: &AppState,
    room_id: &str,
    mode: &str,
) -> Result<SwarmRoom, String> {
    let normalized = normalize_dispersion_mode(Some(mode), true)?;
    let (snapshot, ()) = update_state(state, |m| {
        let room = swarm_room_mut(m, room_id)?;
        let run = room.hive.as_mut().ok_or("不是 Galaxia 协作房间")?;
        run.dispersion_mode = normalized.clone();
        room.updated_at_ms = now_ms();
        Ok(())
    })
    .await?;
    snapshot
        .swarm_rooms
        .into_iter()
        .find(|r| r.id == room_id)
        .ok_or_else(|| "协作房间已删除".into())
}

pub(super) async fn confirm_dispersion_inner(
    state: &AppState,
    room_id: &str,
    tasks: Option<Vec<Value>>,
) -> Result<SwarmRoom, String> {
    let ctrl = get_control(room_id)
        .await
        .ok_or("当前协作已不在运行中，无法继续确认")?;
    let (snapshot, edited_tasks) = update_state(state, |m| {
        let room = swarm_room_mut(m, room_id)?;
        let run = room.hive.as_mut().ok_or("不是 Galaxia 协作房间")?;
        let pending = run
            .pending_dispersion
            .take()
            .ok_or("当前没有等待确认的色散计划")?;
        let edited = match tasks {
            Some(raw) => Some(parse_dispersion_override_tasks(&pending.tasks, raw)?),
            None => None,
        };
        run.status = "running".into();
        run.paused = false;
        room.messages.push(message(
            nexus_id(),
            "system",
            "Dispersion",
            &format!(
                "已确认派发 {} 个子任务。",
                edited
                    .as_ref()
                    .map(Vec::len)
                    .unwrap_or(pending.tasks.len())
            ),
            None,
            vec![],
        ));
        room.updated_at_ms = now_ms();
        Ok(edited)
    })
    .await?;
    ctrl.set_dispersion_decision(DispersionDecision::Confirm(edited_tasks))
        .await;
    snapshot
        .swarm_rooms
        .into_iter()
        .find(|r| r.id == room_id)
        .ok_or_else(|| "协作房间已删除".into())
}

pub(super) async fn reject_dispersion_inner(
    state: &AppState,
    room_id: &str,
    reason: Option<String>,
) -> Result<SwarmRoom, String> {
    let ctrl = get_control(room_id)
        .await
        .ok_or("当前协作已不在运行中，无法驳回")?;
    let clean_reason = reason
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("用户驳回当前色散计划，请重新规划")
        .to_string();
    let (snapshot, ()) = update_state(state, |m| {
        let room = swarm_room_mut(m, room_id)?;
        let run = room.hive.as_mut().ok_or("不是 Galaxia 协作房间")?;
        if run.pending_dispersion.is_none() {
            return Err("当前没有等待确认的色散计划".into());
        }
        run.pending_dispersion = None;
        run.status = "running".into();
        run.paused = false;
        room.updated_at_ms = now_ms();
        Ok(())
    })
    .await?;
    ctrl.set_dispersion_decision(DispersionDecision::Reject(clean_reason))
        .await;
    snapshot
        .swarm_rooms
        .into_iter()
        .find(|r| r.id == room_id)
        .ok_or_else(|| "协作房间已删除".into())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn galaxia_set_dispersion_mode(
    app: AppHandle,
    state: State<'_, AppState>,
    room_id: String,
    mode: String,
) -> Result<SwarmRoom, String> {
    let room = set_dispersion_mode_inner(&state, &room_id, &mode).await?;
    emit_update(&app, &state).await;
    Ok(room)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn galaxia_confirm_dispersion(
    app: AppHandle,
    state: State<'_, AppState>,
    room_id: String,
    tasks: Option<Vec<Value>>,
) -> Result<SwarmRoom, String> {
    let room = confirm_dispersion_inner(&state, &room_id, tasks).await?;
    emit_update(&app, &state).await;
    Ok(room)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn galaxia_reject_dispersion(
    app: AppHandle,
    state: State<'_, AppState>,
    room_id: String,
    reason: Option<String>,
) -> Result<SwarmRoom, String> {
    let room = reject_dispersion_inner(&state, &room_id, reason).await?;
    emit_update(&app, &state).await;
    Ok(room)
}
