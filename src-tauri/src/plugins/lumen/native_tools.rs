//! lumen tool contribution. Registered by the shared compiled host.
use super::*;

async fn handle_lumen_get_state(
    backend: &Backend,
    args: Value,
    header_session_id: Option<&str>,
) -> Result<Value, ToolError> {
    let session_id = opt_str(&args, "session_id").or_else(|| header_session_id.map(str::to_string));
    let (sess_cwd, _, _) = backend.resolve_session_meta(session_id.as_deref()).await;
    let cwd = opt_str(&args, "cwd").or(sess_cwd).unwrap_or_default();
    if cwd.trim().is_empty() {
        return Err(ToolError::Execution(
            "lumen_get_state 无法确定项目目录，请显式传入 cwd".into(),
        ));
    }
    let cfg_path = backend.config_path();
    let state = crate::plugins::lumen::load_project_state(&cfg_path, &cwd);
    let summary = crate::plugins::lumen::format_prompt_context(&cfg_path, &cwd, 1600);
    let session_state = if let Some(native) = backend.native.as_ref() {
        let scope=crate::commands::project_arch::features::scope(Path::new(&cwd));
        Some(crate::plugins::lumen::aureole::checked_state(&cfg_path,&native.session_id,&scope)
            .map_err(ToolError::Execution)?)
    } else { None };
    let mut result = json!({"ok":true,"cwd":cwd,"state":state,"summary":summary});
    if let Some(session) = session_state { result["session_state"] = json!(session); }
    Ok(result)
}

async fn handle_lumen_update_state(
    backend: &Backend,
    args: Value,
    header_session_id: Option<&str>,
) -> Result<Value, ToolError> {
    let cfg = backend.read_config().await;
    if cfg.plugins.lumen().fill_mode.trim().eq_ignore_ascii_case("model") {
        return Ok(json!({
            "ok": false,
            "skipped": true,
            "reason": "model_only",
            "message": "Lumen 当前设为指定模型自动填充模式，未写入 Agent 更新；如需 Agent 自行填写请切换为 agent 或 both 模式",
        }));
    }

    let session_id = opt_str(&args, "session_id").or_else(|| header_session_id.map(str::to_string));
    let (sess_cwd, sess_agent, _) = backend.resolve_session_meta(session_id.as_deref()).await;
    let cwd = opt_str(&args, "cwd").or(sess_cwd);

    let scope = opt_str(&args, "scope")
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_else(|| "project".to_string());

    let mut enriched = match args {
        Value::Object(map) => map,
        _ => serde_json::Map::new(),
    };
    enriched.insert("scope".to_string(), json!(scope));
    if let Some(ref c) = cwd {
        enriched.insert("cwd".to_string(), json!(c));
    }
    if let Some(ref sid) = session_id {
        enriched.insert("session_id".to_string(), json!(sid));
    }
    if let Some(Value::Object(trail)) = enriched.get_mut("trail_entry") {
        let missing_actor = trail
            .get("actor")
            .and_then(Value::as_str)
            .map(str::trim)
            .is_none_or(str::is_empty);
        if missing_actor {
            trail.insert(
                "actor".to_string(),
                json!(sess_agent.unwrap_or_else(|| "agent".to_string())),
            );
        }
    }

    if scope == "project" && cwd.as_deref().unwrap_or("").trim().is_empty() {
        return Err(ToolError::Execution(
            "lumen_update_state 无法确定项目目录，请显式传入 cwd".into(),
        ));
    }
    if scope == "session" && session_id.as_deref().unwrap_or("").trim().is_empty() {
        return Err(ToolError::Execution(
            "lumen_update_state 更新会话级状态需要 session_id".into(),
        ));
    }

    let cfg_path = backend.config_path();
    if let Some(native)=backend.native.as_ref() {
        let scope=crate::commands::project_arch::features::scope(Path::new(cwd.as_deref().unwrap_or_default()));
        crate::plugins::lumen::aureole::checked_state(&cfg_path,&native.session_id,&scope)
            .map_err(ToolError::Execution)?;
    }
    let max_trail_items = cfg.plugins.lumen().max_trail_items;
    let updated = crate::plugins::lumen::apply_agent_update(&cfg_path, &Value::Object(enriched), max_trail_items)
        .map_err(ToolError::Execution)?;
    let _ = backend
        .emit_event(
            crate::plugins::lumen::EVENT_UPDATED,
            updated["state"].clone(),
        )
        .await;
    Ok(updated)
}

fn lumen_normalize_args(scope: &NativeScope, obj: &mut serde_json::Map<String, Value>) -> Result<(), String> {
    let cwd = Path::new(scope.cwd.as_deref().unwrap_or(""));
    if let Some(files) = obj.get("files") {
        for path in files.as_array().ok_or("files 必须是路径数组")? {
            validate_project_path(cwd, path.as_str().ok_or("文件路径必须为字符串")?)?;
        }
    }
    if let Some(trail) = obj.get_mut("trail_entry").and_then(Value::as_object_mut) {
        if let Some(files) = trail.get("files") {
            for path in files.as_array().ok_or("trail_entry.files 必须是路径数组")? {
                validate_project_path(cwd, path.as_str().ok_or("文件路径必须为字符串")?)?;
            }
        }
        if let Some(actor) = trail.remove("actor") {
            if actor.as_str() != Some(scope.agent.as_str()) {
                return Err("不能代替其它 Agent 写入工作轨迹".into());
            }
        }
        trail.insert("actor".into(), json!(scope.agent));
    }
    Ok(())
}

pub(super) const TOOLS: &[RegisteredTool] = &[
    RegisteredTool {
        name: "lumen_get_state", plugin: "lumen", native_only: false, project: true,
        schema: || json!({
            "name": "lumen_get_state",
            "description": "读取指定项目（缺省继承当前会话项目目录）的 Lumen 状态（跨会话滚动项目摘要、Git 实时信息、用户需求、工作轨迹、架构缓存）及压缩提示词摘要。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "cwd": {
                        "type": "string",
                        "description": "可选项目目录绝对路径；缺省继承当前会话项目目录"
                    },
                    "session_id": {
                        "type": "string",
                        "description": "可选会话 ID；缺省自动读取 X-Hub-Session-Id"
                    }
                },
                "additionalProperties": false
            }
        }),
        enabled: |cfg| !cfg.is_plugin_disabled("lumen"),
        confirmation: |_| false,
        native_schema: noop_native_schema,
        normalize_args: noop_normalize_args,
        dispatch: |backend, args, sid| Box::pin(handle_lumen_get_state(backend, args, sid)),
    },
    RegisteredTool {
        name: "lumen_update_state", plugin: "lumen", native_only: false, project: true,
        schema: || json!({
            "name": "lumen_update_state",
            "description": "更新项目级（scope=\"project\"）或会话级（scope=\"session\"）的 Lumen 状态，支持写入现状摘要、会话目标、需求条目（按 id 或标题新增/更新）、下一步/等待事项/关键标识与工作轨迹。主动维护在收到上下文压缩 Hook 时进行；用户明确要求写入时也可直接调用。若用户将 Lumen 设为 model-only 自动填充模式，将返回提示且不覆盖状态。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "scope": {
                        "type": "string",
                        "enum": ["project", "session"],
                        "description": "更新层级：project（默认，项目级）或 session（当前会话级）"
                    },
                    "cwd": {
                        "type": "string",
                        "description": "可选项目目录绝对路径；缺省继承当前会话项目目录"
                    },
                    "session_id": {
                        "type": "string",
                        "description": "可选会话 ID；缺省自动读取 X-Hub-Session-Id"
                    },
                    "summary": {
                        "type": "string",
                        "description": "项目级为跨会话滚动压缩上下文（项目目的、功能、实现方式、架构、约定、缺口），结合旧摘要更新并保留未改变的信息；会话级为当前任务接续摘要。没有变化就省略此字段。"
                    },
                    "goal": {
                        "type": "string",
                        "description": "仅 scope=\"session\" 有效：会话核心目标"
                    },
                    "requirements": {
                        "type": "array",
                        "description": "待新增或更新的需求列表（按 id 或标题匹配，支持 status: active|done|paused）",
                        "items": {
                            "type": "object",
                            "properties": {
                                "id": { "type": "string" },
                                "title": { "type": "string" },
                                "detail": { "type": "string" },
                                "status": {
                                    "type": "string",
                                    "enum": ["active", "done", "paused"]
                                }
                            }
                        }
                    },
                    "active_work": {
                        "type": "object",
                        "description": "当前任务接续信息，仅更新提供的字段；空字符串或空数组清除对应字段",
                        "properties": {
                            "next_action": { "type": "string" },
                            "waiting_on": { "type": "string" },
                            "key_identifiers": { "type": "array", "items": { "type": "string" } }
                        }
                    },
                    "trail_entry": {
                        "type": "object",
                        "description": "可选新增一条工作轨迹记录",
                        "properties": {
                            "title": { "type": "string" },
                            "detail": { "type": "string" },
                            "files": {
                                "type": "array",
                                "items": { "type": "string" }
                            },
                            "kind": {
                                "type": "string",
                                "enum": ["git", "edit", "chat", "galaxia", "manual"]
                            },
                            "actor": { "type": "string" }
                        }
                    },
                    "files": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "仅 scope=\"session\" 有效：追加关联文件路径列表"
                    }
                },
                "additionalProperties": false
            }
        }),
        enabled: |cfg| !cfg.is_plugin_disabled("lumen"),
        confirmation: |_| true,
        native_schema: noop_native_schema,
        normalize_args: lumen_normalize_args,
        dispatch: |backend, args, sid| Box::pin(handle_lumen_update_state(backend, args, sid)),
    },
];
