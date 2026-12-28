use super::*;

fn parse_dispersion_override_tasks(
    existing: &[PendingDispersionTask],
    raw_tasks: Vec<Value>,
) -> Result<Vec<PendingDispersionTask>, String> {
    if raw_tasks.is_empty() {
        return Err("确认派发的任务列表不能为空".into());
    }
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::with_capacity(raw_tasks.len());
    for (idx, item) in raw_tasks.iter().enumerate() {
        let obj = item
            .as_object()
            .ok_or_else(|| format!("tasks[{idx}] 必须是 JSON 对象"))?;
        // A user can remove or reorder tasks, so position is never identity.
        let id = json_string(obj, &["id"]).ok_or_else(|| format!("tasks[{idx}] 缺少 id"))?;
        let mut matches = existing.iter().filter(|e| e.id == id);
        let base = matches.next().ok_or_else(|| format!("未知任务：{id}"))?;
        if matches.next().is_some() || !seen.insert(id.clone()) {
            return Err(format!("重复的任务标识：{id}"));
        }
        let agent =
            json_string(obj, &["agent", "target_agent"]).unwrap_or_else(|| base.agent.clone());
        let role = json_string(obj, &["role", "title"]).unwrap_or_else(|| base.role.clone());
        let task = json_string(obj, &["task", "prompt", "brief", "instruction"])
            .unwrap_or_else(|| base.task.clone());
        let files_boundary = match obj
            .get("files_boundary")
            .or_else(|| obj.get("filesBoundary"))
        {
            None => base.files_boundary.clone(),
            Some(Value::Array(v))
                if v.iter()
                    .all(|f| f.as_str().is_some_and(|s| !s.trim().is_empty())) =>
            {
                json_string_list(obj, &["files_boundary", "filesBoundary"])
            }
            Some(_) => return Err(format!("任务 {id} 的写入边界无效")),
        };
        let thinking = base.thinking.clone();
        let permission_mode = base.permission_mode.clone();
        let worktree = match obj.get("isolate") {
            None | Some(Value::Bool(false)) => None,
            Some(Value::Bool(true)) => Some(
                base.worktree
                    .clone()
                    .ok_or("当前项目没有可确认的工作树基线")?,
            ),
            _ => return Err("无效的独立工作树选项".into()),
        };
        out.push(PendingDispersionTask {
            worktree,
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
) -> Result<GalaxiaRoom, String> {
    let normalized = normalize_dispersion_mode(Some(mode), true)?;
    let (snapshot, ()) = update_state(state, |m| {
        let room = galaxia_room_mut(m, room_id)?;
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

fn take_plan(
    room: &mut GalaxiaRoom,
    ctrl: &RunControl,
    project_dir: &str,
    plan_id: &str,
) -> Result<PendingDispersion, String> {
    let run = room.hive.as_mut().ok_or("不是 Galaxia 协作房间")?;
    if ctrl.is_cancelled()
        || room.project_dir != project_dir
        || run.status != "awaiting_confirm"
        || plan_id.is_empty()
        || !run
            .pending_dispersion
            .as_ref()
            .is_some_and(|p| p.id == plan_id)
    {
        return Err("项目或待确认方案已变化，请重新查看".into());
    }
    let pending = run
        .pending_dispersion
        .take()
        .ok_or("当前没有等待确认的色散计划")?;
    run.status = "running".into();
    run.paused = false;
    Ok(pending)
}

pub(super) async fn confirm_dispersion_inner(
    state: &AppState,
    room_id: &str,
    project_dir: &str,
    plan_id: &str,
    tasks: Option<Vec<Value>>,
) -> Result<GalaxiaRoom, String> {
    let ctrl = get_control(room_id)
        .await
        .ok_or("当前协作已不在运行中，无法继续确认")?;
    let (snapshot, edited_tasks) = update_state(state, |m| {
        let room = galaxia_room_mut(m, room_id)?;
        let pending = take_plan(room, &ctrl, project_dir, plan_id)?;
        let edited = match tasks {
            Some(raw) => Some(parse_dispersion_override_tasks(&pending.tasks, raw)?),
            None => None,
        };
        room.messages.push(message(
            stella_id(),
            "system",
            "Dispersion",
            &format!(
                "已确认派发 {} 个子任务。",
                edited.as_ref().map(Vec::len).unwrap_or(pending.tasks.len())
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
    project_dir: &str,
    plan_id: &str,
    reason: Option<String>,
) -> Result<GalaxiaRoom, String> {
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
        let room = galaxia_room_mut(m, room_id)?;
        take_plan(room, &ctrl, project_dir, plan_id)?;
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
) -> Result<GalaxiaRoom, String> {
    let room = set_dispersion_mode_inner(&state, &room_id, &mode).await?;
    emit_update(&app, &state).await;
    Ok(room)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn galaxia_confirm_dispersion(
    app: AppHandle,
    state: State<'_, AppState>,
    room_id: String,
    project_dir: String,
    plan_id: String,
    tasks: Option<Vec<Value>>,
) -> Result<GalaxiaRoom, String> {
    let room = confirm_dispersion_inner(&state, &room_id, &project_dir, &plan_id, tasks).await?;
    emit_update(&app, &state).await;
    Ok(room)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn galaxia_reject_dispersion(
    app: AppHandle,
    state: State<'_, AppState>,
    room_id: String,
    project_dir: String,
    plan_id: String,
    reason: Option<String>,
) -> Result<GalaxiaRoom, String> {
    let room = reject_dispersion_inner(&state, &room_id, &project_dir, &plan_id, reason).await?;
    emit_update(&app, &state).await;
    Ok(room)
}
