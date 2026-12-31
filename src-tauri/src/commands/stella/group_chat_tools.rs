//! Native project group-chat contributions. The existing room handlers own persistence
//! and message delivery; there is no separate agent-only room store.
use super::*;
use crate::models::{GalaxiaMemberSpec, GalaxiaRoom};

fn current_project(args: &Value) -> Result<&str, ToolError> {
    args["cwd"].as_str().ok_or_else(|| ToolError::Execution("当前会话没有选定项目".into()))
}

fn in_project(room: &GalaxiaRoom, cwd: &str) -> bool {
    room.hive.is_none() && crate::plugins::lumen::normalize_cwd(&room.project_dir)
        == crate::plugins::lumen::normalize_cwd(cwd)
}

async fn list_groups(backend: &Backend, args: Value) -> Result<Value, ToolError> {
    let cwd = current_project(&args)?;
    let nexus = backend.state().stella_state.read().await;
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

async fn inspect_group(backend: &Backend, args: Value) -> Result<Value, ToolError> {
    let cwd = current_project(&args)?;
    let room_id = opt_str(&args, "room_id").ok_or_else(|| ToolError::Execution("缺少 room_id".into()))?;
    let nexus = backend.state().stella_state.read().await;
    let room = nexus.swarm_rooms.iter().find(|room| room.id == room_id && in_project(room, cwd))
        .ok_or_else(|| ToolError::Execution("当前项目中没有该群聊".into()))?;
    Ok(json!({"group": room}))
}

async fn create_group(backend: &Backend, args: Value) -> Result<Value, ToolError> {
    let cwd = current_project(&args)?.to_owned();
    let title = opt_str(&args, "title").ok_or_else(|| ToolError::Execution("缺少群聊名称".into()))?;
    let specs: Vec<GalaxiaMemberSpec> = serde_json::from_value(args["members"].clone())
        .map_err(|e| ToolError::Execution(format!("成员配置无效: {e}")))?;
    let (snapshot, id) = crate::commands::stella::create_room(
        backend.state(), title, None, None, Some(cwd), Some(specs), opt_str(&args, "goal"),
    ).await.map_err(ToolError::Execution)?;
    backend.emit_event("hub-stella-updated", json!(snapshot)).await.map_err(ToolError::Execution)?;
    Ok(json!({"room_id": id, "group": snapshot.swarm_rooms.iter().find(|room| room.id == id)}))
}

async fn send_group(backend: &Backend, args: Value) -> Result<Value, ToolError> {
    let cwd = current_project(&args)?;
    let room_id = opt_str(&args, "room_id").ok_or_else(|| ToolError::Execution("缺少 room_id".into()))?;
    let content = opt_str(&args, "content").ok_or_else(|| ToolError::Execution("消息不能为空".into()))?;
    let app = backend.app_handle().cloned()
        .ok_or_else(|| ToolError::Execution("群聊消息发送需要 Astrism 桌面运行环境".into()))?;
    let (_, message_id) = crate::commands::stella::post_room_message(
        app, backend.state(), room_id.clone(), content, None, None, Some(cwd),
    ).await.map_err(ToolError::Execution)?;
    Ok(json!({"room_id": room_id, "message_id": message_id, "status": "posted", "responses": "pending"}))
}

pub(super) const TOOLS: &[RegisteredTool] = &[
    RegisteredTool {
        name: "group_chat_list", plugin: "swarm-rooms", native_only: true, project: true,
        schema: || json!({
            "name": "group_chat_list",
            "description": "列出当前项目普通群聊及成员，区别于 Galaxia 并行任务和临时子代理。",
            "inputSchema": {"type":"object","properties":{},"additionalProperties":false}
        }),
        enabled: |cfg| !cfg.is_plugin_disabled("swarm-rooms"),
        confirmation: |_| false,
        native_schema: noop_native_schema,
        normalize_args: noop_normalize_args,
        dispatch: |backend,args,_sid| Box::pin(list_groups(backend,args)),
    },
    RegisteredTool {
        name: "group_chat_create", plugin: "swarm-rooms", native_only: true, project: true,
        schema: || json!({
            "name": "group_chat_create",
            "description": "在当前项目创建一个可在 Astrism 群聊界面打开的普通群聊。只创建并配置成员，不会自动派发任务或启动模型请求。需要独立并行子任务时使用 galaxia_disperse，不必创建群聊。",
            "inputSchema": {"type":"object","required":["title","members"],"properties":{
                "title":{"type":"string"},
                "goal":{"type":"string"},
                "members":{"type":"array","items":{"type":"object","required":["agent_type"],"properties":{
                    "agent_type":{"type":"string","description":"已配置的 Agent 类型，如 native、codex、kimi"},
                    "display_name":{"type":"string"},
                    "role":{"type":"string"},
                    "model":{"type":"string","description":"可选该成员使用的模型，留空使用该 Agent 的配置"},
                    "reasoning_effort":{"type":"string"}
                },"additionalProperties":false}}
            },"additionalProperties":false}
        }),
        enabled: |cfg| !cfg.is_plugin_disabled("swarm-rooms"),
        confirmation: |_| true,
        native_schema: noop_native_schema,
        normalize_args: noop_normalize_args,
        dispatch: |backend,args,_sid| Box::pin(create_group(backend,args)),
    },
    RegisteredTool {
        name: "group_chat_inspect", plugin: "swarm-rooms", native_only: true, project: true,
        schema: || json!({
            "name":"group_chat_inspect",
            "description":"读取当前项目普通群聊的消息、成员状态及目标；可用于查看已发送消息的后续回复。",
            "inputSchema":{"type":"object","required":["room_id"],"properties":{"room_id":{"type":"string"}},"additionalProperties":false}
        }),
        enabled: |cfg| !cfg.is_plugin_disabled("swarm-rooms"),
        confirmation: |_| false,
        native_schema: noop_native_schema,
        normalize_args: noop_normalize_args,
        dispatch: |backend,args,_sid| Box::pin(inspect_group(backend,args)),
    },
    RegisteredTool {
        name: "group_chat_send", plugin: "swarm-rooms", native_only: true, project: true,
        schema: || json!({
            "name":"group_chat_send",
            "description":"向当前项目普通群聊发送一条署名 Aureole 的消息，按正常群聊逻辑异步触发回应；可用 @成员名 指定接收者。返回消息 ID，可随后使用 group_chat_inspect 查看回复。不会冒充用户。",
            "inputSchema":{"type":"object","required":["room_id","content"],"properties":{
                "room_id":{"type":"string"},"content":{"type":"string"}
            },"additionalProperties":false}
        }),
        enabled: |cfg| !cfg.is_plugin_disabled("swarm-rooms"),
        confirmation: |_| true,
        native_schema: noop_native_schema,
        normalize_args: noop_normalize_args,
        dispatch: |backend,args,_sid| Box::pin(send_group(backend,args)),
    },
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{HubConfig, StellaState};
    use std::sync::atomic::AtomicBool;
    use tokio::sync::{Mutex, RwLock};

    #[tokio::test]
    async fn native_group_creation_uses_the_project_room_store() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let project = root.join("project");
        let other = root.join("other");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        let state = Arc::new(AppState {
            http: reqwest::Client::new(),
            config: RwLock::new(HubConfig::default()),
            config_path: root.join("config.json"),
            plugin_events: Default::default(),
            window_state_path: root.join("window.json"),
            last_maximized: AtomicBool::new(false),
            herdr: Default::default(),
            agent_sessions_path: root.join("agent_sessions.json"),
            agent_sessions: RwLock::new(Vec::new()),
            subagent_ext_path: root.join("subagents.json"),
            stella_state_path: root.join("nexus_state.json"),
            stella_state: RwLock::new(StellaState::default()),
            mirage_state_path: root.join("mirage.json"),
            mirage_state: RwLock::new(Default::default()),
            mcp: None,
        });
        let events = Arc::new(Mutex::new(Vec::new()));
        let backend = Backend::test(state.clone(), events.clone())
            .native(NativeScope::new(project.to_str(), "local"));
        let created = backend.native_call("group_chat_create", json!({
            "title":"review","goal":"review code",
            "members":[{"agent_type":"native","display_name":"reviewer","model":"test-model"}]
        }), true).await.unwrap();
        let NativeCall::Executed(created) = created else { panic!("expected created group") };
        let room_id = created["room_id"].as_str().unwrap();
        let persisted: StellaState = serde_json::from_slice(
            &std::fs::read(&state.stella_state_path).unwrap()
        ).unwrap();
        let room = persisted.swarm_rooms.iter().find(|room| room.id == room_id).unwrap();
        assert!(room.hive.is_none());
        assert_eq!(room.project_dir, project.to_string_lossy());
        assert_eq!(room.members[0].display_name, "reviewer");
        assert_eq!(room.members[0].model.as_deref(), Some("test-model"));
        assert!(room.messages.is_empty());
        assert_eq!(events.lock().await[0]["_event"], "hub-stella-updated");
        let inspected = backend.native_call("group_chat_inspect", json!({"room_id":room_id}), false).await.unwrap();
        let NativeCall::Executed(inspected) = inspected else { panic!("expected group") };
        assert_eq!(inspected["group"]["id"], room_id);
        let outside = Backend::test(state.clone(), events)
            .native(NativeScope::new(other.to_str(), "outside"));
        assert!(outside.native_call("group_chat_inspect", json!({"room_id":room_id}), false).await.is_err());
    }
}
