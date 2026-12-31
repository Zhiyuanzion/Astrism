//! galaxia tool contribution. Registered by the shared compiled host.
use super::*;

async fn handle_list_agents(backend: &Backend) -> Result<Value, ToolError> {
    let cfg = backend.read_config().await;
    let mut agents = Vec::new();
    for spec in crate::plugins::agents::ALL_SPECS {
        let row = crate::commands::herdr::build_managed_agent_row(
            spec.dispatch_key,
            spec.display_name,
            &cfg,
        );
        if row["enabled"].as_bool() != Some(true) {
            continue;
        }
        agents.push(json!({
            "agent_type": row["agent_type"],
            "plugin_id": row["plugin_id"],
            "name": row["name"],
            "installed": row["available"],
            "capabilities": row["capabilities"],
        }));
    }
    Ok(json!({ "agents": agents }))
}

async fn handle_galaxia_disperse(
    backend: &Backend,
    args: Value,
    header_session_id: Option<&str>,
) -> Result<Value, ToolError> {
    let Some(raw_tasks) = args.get("tasks").and_then(Value::as_array) else {
        return Err(ToolError::Execution(
            "galaxia_disperse 需要提供 tasks 数组".into(),
        ));
    };
    if raw_tasks.is_empty() {
        return Err(ToolError::Execution(
            "galaxia_disperse 的 tasks 不能为空".into(),
        ));
    }
    let mut tasks = Vec::with_capacity(raw_tasks.len());
    for (idx, item) in raw_tasks.iter().enumerate() {
        let agent = opt_str(item, "agent")
            .ok_or_else(|| ToolError::Execution(format!("tasks[{idx}] 缺少 agent")))?;
        let task = opt_str(item, "task")
            .ok_or_else(|| ToolError::Execution(format!("tasks[{idx}] 缺少 task")))?;
        tasks.push(crate::commands::stella::galaxia::McpDelegateTask {
            id: opt_str(item, "id").unwrap_or_else(|| format!("t{}", idx + 1)),
            agent,
            role: opt_str(item, "role").unwrap_or_else(|| "子任务执行".into()),
            task,
            files_boundary: opt_str_vec(item, "files_boundary"),
            thinking: opt_str(item, "thinking"),
            model: opt_str(item, "model"),
            permission_mode: opt_str(item, "permission_mode"),
            cwd: opt_str(item, "cwd"),
        });
    }

    let preview_only = args
        .get("preview_only")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let session_id = opt_str(&args, "session_id").or_else(|| header_session_id.map(str::to_string));
    let (sess_cwd, sess_agent, sess_title) = backend.resolve_session_meta(session_id.as_deref()).await;
    let cwd = opt_str(&args, "cwd").or(sess_cwd).unwrap_or_default();
    let goal = opt_str(&args, "goal");

    if preview_only {
        let preview_tasks: Vec<Value> = tasks
            .iter()
            .map(|t| {
                json!({
                    "id": t.id,
                    "agent": t.agent,
                    "role": t.role,
                    "task": t.task,
                    "files_boundary": t.files_boundary,
                    "thinking": t.thinking,
                    "model": t.model,
                    "permission_mode": t.permission_mode,
                    "cwd": t.cwd,
                })
            })
            .collect();
        return Ok(json!({
            "ok": true,
            "preview_only": true,
            "goal": goal,
            "cwd": cwd,
            "session_id": session_id.unwrap_or_default(),
            "tasks": preview_tasks,
        }));
    }

    let req = crate::commands::stella::galaxia::McpDelegateRequest {
        goal,
        session_id,
        source_title: sess_title,
        caller_agent: sess_agent,
        cwd,
        tasks,
    };

    crate::commands::stella::galaxia::delegate_via_mcp(backend.state(), backend.app_handle(), req)
        .await
        .map_err(ToolError::Execution)
}

async fn handle_galaxia_handoff(
    backend: &Backend,
    args: Value,
    header_session_id: Option<&str>,
) -> Result<Value, ToolError> {
    let target_agent = opt_str(&args, "target_agent")
        .ok_or_else(|| ToolError::Execution("galaxia_handoff 缺少 target_agent".into()))?;
    let context = opt_str(&args, "context")
        .ok_or_else(|| ToolError::Execution("galaxia_handoff 缺少 context".into()))?;
    let session_id = opt_str(&args, "session_id").or_else(|| header_session_id.map(str::to_string));
    let (sess_cwd, sess_agent, sess_title) = backend.resolve_session_meta(session_id.as_deref()).await;
    let cwd = opt_str(&args, "cwd").or(sess_cwd).unwrap_or_default();
    let req = crate::commands::stella::galaxia::McpHandoffRequest {
        target_agent,
        role: opt_str(&args, "role").unwrap_or_else(|| "接管协作".into()),
        reason: opt_str(&args, "reason").unwrap_or_else(|| "主代理发起移交".into()),
        context,
        thinking: opt_str(&args, "thinking"),
        permission_mode: opt_str(&args, "permission_mode"),
        session_id,
        source_title: sess_title,
        caller_agent: sess_agent,
        cwd,
    };

    crate::commands::stella::galaxia::handoff_via_mcp(backend.state(), backend.app_handle(), req)
        .await
        .map_err(ToolError::Execution)
}

pub(super) const TOOLS: &[RegisteredTool] = &[
    RegisteredTool {
        name: "galaxia_list_agents", plugin: "galaxia", native_only: false, project: false,
        schema: || json!({
            "name": "galaxia_list_agents",
            "description": "列出 Astrism 当前已启用的本地 Agent 插件及其安装状态与能力声明（权限模式、思考等级、流式与审批支持），供主代理按能力选择合适的协作者。",
            "inputSchema": {
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }
        }),
        enabled: |cfg| !cfg.is_plugin_disabled("galaxia"),
        confirmation: |_| false,
        native_schema: noop_native_schema,
        normalize_args: noop_normalize_args,
        dispatch: |backend, _args, _sid| Box::pin(handle_list_agents(backend)),
    },
    RegisteredTool {
        name: "galaxia_disperse", plugin: "galaxia", native_only: false, project: true,
        schema: || json!({
            "name": "galaxia_disperse",
            "description": "由主代理通过 Dispersion 色散机制并行委派一个或多个自包含子任务给 Astrism 本地 Agent 插件。支持 preview_only=true 仅做校验与预览而不立即执行；正式派发会自动登记到当前会话的 Galaxia 实时观测面板（支持暂停/插话/中止），完成后返回结构化结果数组。",
            "inputSchema": {
                "type": "object",
                "required": ["tasks"],
                "properties": {
                    "goal": {
                        "type": "string",
                        "description": "可选协作总目标说明，用于在 Galaxia 面板展示"
                    },
                    "session_id": {
                        "type": "string",
                        "description": "可选所属对话会话 ID；缺省自动读取 X-Hub-Session-Id"
                    },
                    "cwd": {
                        "type": "string",
                        "description": "可选工作目录绝对路径；缺省继承当前会话项目目录"
                    },
                    "preview_only": {
                        "type": "boolean",
                        "description": "设为 true 时仅校验并返回色散预览，不执行子代理"
                    },
                    "tasks": {
                        "type": "array",
                        "minItems": 1,
                        "description": "并行委派的子任务列表",
                        "items": {
                            "type": "object",
                            "required": ["agent", "task"],
                            "properties": {
                                "id": { "type": "string", "description": "可选任务短 ID（如 t1）" },
                                "agent": { "type": "string", "description": "目标 Agent key（如 codex/claude/pi/omp/agy/dsh）" },
                                "role": { "type": "string", "description": "子代理角色说明（如 代码审查、单元测试）" },
                                "task": { "type": "string", "description": "完整自包含的可执行任务描述" },
                                "files_boundary": {
                                    "type": "array",
                                    "items": { "type": "string" },
                                    "description": "允许该子任务修改的文件路径边界"
                                },
                                "model": { "type": "string", "description": "可选目标 Agent 的实际模型 ID；省略时采用该 Agent 配置" },
                                "thinking": { "type": "string", "description": "可选思考等级覆写（如 low/medium/high/max/xhigh）" },
                                "permission_mode": { "type": "string", "description": "可选权限模式覆写（须在目标 Agent 支持范围内）" },
                                "cwd": { "type": "string", "description": "可选单任务工作目录覆写" }
                            },
                            "additionalProperties": false
                        }
                    }
                },
                "additionalProperties": false
            }
        }),
        enabled: |cfg| !cfg.is_plugin_disabled("galaxia"),
        confirmation: |args| args.get("preview_only").and_then(Value::as_bool) != Some(true),
        native_schema: noop_native_schema,
        normalize_args: noop_normalize_args,
        dispatch: |backend, args, sid| Box::pin(handle_galaxia_disperse(backend, args, sid)),
    },
    RegisteredTool {
        name: "galaxia_handoff", plugin: "galaxia", native_only: false, project: true,
        schema: || json!({
            "name": "galaxia_handoff",
            "description": "将当前任务与交接上下文移交给另一位专长 Agent 插件执行（Handoff）。会自动在 Galaxia 实时观测面板追加移交记录与 handoff_chain（支持暂停/中止），并返回目标 Agent 的执行结果。",
            "inputSchema": {
                "type": "object",
                "required": ["target_agent", "context"],
                "properties": {
                    "target_agent": {
                        "type": "string",
                        "description": "目标 Agent key（如 claude/codex/pi/omp/agy/dsh）"
                    },
                    "role": {
                        "type": "string",
                        "description": "接管角色说明（如 安全审计、重构专家）"
                    },
                    "reason": {
                        "type": "string",
                        "description": "移交原因"
                    },
                    "context": {
                        "type": "string",
                        "description": "交接上下文与待完成任务摘要（必须自包含）"
                    },
                    "thinking": {
                        "type": "string",
                        "description": "可选思考等级覆写"
                    },
                    "permission_mode": {
                        "type": "string",
                        "description": "可选权限模式覆写"
                    },
                    "session_id": {
                        "type": "string",
                        "description": "可选所属对话会话 ID；缺省自动读取 X-Hub-Session-Id"
                    },
                    "cwd": {
                        "type": "string",
                        "description": "可选工作目录绝对路径；缺省继承当前会话项目目录"
                    }
                },
                "additionalProperties": false
            }
        }),
        enabled: |cfg| !cfg.is_plugin_disabled("galaxia"),
        confirmation: |_| true,
        native_schema: noop_native_schema,
        normalize_args: noop_normalize_args,
        dispatch: |backend, args, sid| Box::pin(handle_galaxia_handoff(backend, args, sid)),
    },
];
