use super::*;
fn current_project(args: &Value) -> Result<&str, String> {
    args["cwd"].as_str().ok_or_else(|| "当前会话没有选定项目".to_string())
}

fn in_project(room: &GalaxiaRoom, cwd: &str) -> bool {
    room.hive.is_none() && normalize_cwd(&room.project_dir)
        == normalize_cwd(cwd)
}

pub(super) async fn list_groups(store: &Store, args: Value) -> Result<Value, String> {
    let cwd = current_project(&args)?;
    let nexus = store.read()?;
    let groups: Vec<Value> = nexus.swarm_rooms.iter()
        .filter(|room| in_project(room, cwd))
        .map(|room| json!({
            "room_id": room.id,
            "title": room.title,
            "goal": room.goal,
            "members": room.members,
            "message_count": room.messages.len(),
            "updated_at_ms": room.updated_at_ms,
        })).collect();
    Ok(json!({"groups": groups}))
}

pub(super) async fn inspect_group(store: &Store, args: Value) -> Result<Value, String> {
    let cwd = current_project(&args)?;
    let room_id = opt_str(&args, "room_id").ok_or_else(|| "缺少 room_id".to_string())?;
    let nexus = store.read()?;
    let room = nexus.swarm_rooms.iter().find(|room| room.id == room_id && in_project(room, cwd))
        .ok_or_else(|| "当前项目中没有该群聊".to_string())?;
    Ok(json!({"group": room}))
}

pub(super) async fn create_group(store: &Store, args: Value) -> Result<Value, String> {
    let cwd = current_project(&args)?.to_owned();
    let title = opt_str(&args, "title").ok_or_else(|| "缺少群聊名称".to_string())?;
    let specs: Vec<GalaxiaMemberSpec> = serde_json::from_value(args["members"].clone())
        .map_err(|e| format!("成员配置无效: {e}"))?;
    let (snapshot, id) = create_room(
        store, title, None, None, Some(cwd), Some(specs), opt_str(&args, "goal"),
    ).await?;
    store.emit_update()?;
    Ok(json!({"room_id": id, "group": snapshot.swarm_rooms.iter().find(|room| room.id == id)}))
}

pub(super) async fn send_group(store: &Store, args: Value) -> Result<Value, String> {
    let cwd = current_project(&args)?;
    let room_id = opt_str(&args, "room_id").ok_or_else(|| "缺少 room_id".to_string())?;
    let content = opt_str(&args, "content").ok_or_else(|| "消息不能为空".to_string())?;
    if !store.desktop { return Err("群聊消息发送需要 Astrism 桌面运行环境".into()); }
    let (_, message_id) = post_room_message(
        store, room_id.clone(), content, None, None, Some(cwd),
    ).await?;
    Ok(json!({"room_id": room_id, "message_id": message_id, "status": "posted", "responses": "pending"}))
}
