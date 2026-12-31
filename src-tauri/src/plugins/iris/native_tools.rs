//! iris tool contribution. Registered by the shared compiled host.
use super::*;

async fn handle_iris_render(
    backend: &Backend,
    args: Value,
    header_session_id: Option<&str>,
) -> Result<Value, ToolError> {
    let cfg = backend.read_config().await;
    if cfg.plugins.is_plugin_disabled("iris") {
        return Err(ToolError::Execution(
            "插件 iris 已停用，请在插件面板启用后再渲染交互式界面".into(),
        ));
    }

    let tier = opt_str(&args, "tier")
        .map(|t| t.to_ascii_lowercase())
        .unwrap_or_else(|| cfg.plugins.iris().tier.clone());
    if !matches!(tier.as_str(), "light" | "standard" | "boost") {
        return Err(ToolError::Execution(format!(
            "iris_render 参数 tier 仅支持 light、standard 或 boost（收到：{tier}）"
        )));
    }

    let title = opt_str(&args, "title");
    let spec = match args.get("spec") {
        None | Some(Value::Null) => None,
        Some(v) if v.is_object() || v.is_array() => Some(v.clone()),
        Some(_) => {
            return Err(ToolError::Execution(
                "iris_render 参数 spec 必须是 JSON 对象或数组".into(),
            ));
        }
    };
    let markup = opt_str(&args, "markup");
    let html = opt_str(&args, "html");

    if spec.is_none() && markup.is_none() && html.is_none() {
        return Err(ToolError::Execution(
            "iris_render 至少需要提供非空的 spec、markup 或 html 参数".into(),
        ));
    }

    let spec_bytes = spec
        .as_ref()
        .map(|v| serde_json::to_vec(v).map(|b| b.len()).unwrap_or(MAX_UI_PAYLOAD_BYTES + 1))
        .unwrap_or(0);
    let markup_bytes = markup.as_deref().map(str::len).unwrap_or(0);
    let html_bytes = html.as_deref().map(str::len).unwrap_or(0);
    if !ui_payload_fits(spec_bytes, markup_bytes, html_bytes) {
        return Err(ToolError::Execution(format!(
            "iris_render 载荷过大（上限 {} 字节）",
            MAX_UI_PAYLOAD_BYTES
        )));
    }

    let session_id = opt_str(&args, "session_id")
        .or_else(|| header_session_id.map(str::to_string))
        .unwrap_or_default();
    let timestamp_ms = now_ms();
    let widget_id = opt_str(&args, "widget_id").unwrap_or_else(|| {
        format!(
            "iris-{timestamp_ms}-{}",
            NEXT_WIDGET_ID.fetch_add(1, Ordering::Relaxed)
        )
    });

    let payload = json!({
        "session_id": session_id,
        "widget_id": widget_id,
        "tier": tier,
        "title": title,
        "spec": spec,
        "markup": markup,
        "html": html,
        "timestamp_ms": timestamp_ms,
    });
    backend
        .emit_ui_render(payload)
        .await
        .map_err(ToolError::Execution)?;

    Ok(json!({
        "ok": true,
        "widget_id": widget_id,
        "tier": tier,
        "session_id": session_id,
    }))
}

async fn handle_iris_edit_intent(
    backend: &Backend,
    args: Value,
    header_session_id: Option<&str>,
) -> Result<Value, ToolError> {
    let path = opt_str(&args, "path")
        .ok_or_else(|| ToolError::Execution("iris_edit_intent 缺少 path 参数".into()))?;
    let line_start = args
        .get("line_start")
        .and_then(Value::as_u64)
        .filter(|n| *n >= 1);
    let line_end = args
        .get("line_end")
        .and_then(Value::as_u64)
        .filter(|n| *n >= 1);
    let reason = opt_str(&args, "reason").unwrap_or_default();
    let session_id = opt_str(&args, "session_id")
        .or_else(|| header_session_id.map(str::to_string))
        .unwrap_or_default();
    let (sess_cwd, sess_agent, _) = backend.resolve_session_meta((!session_id.is_empty()).then_some(session_id.as_str())).await;
    let agent = opt_str(&args, "agent").or(sess_agent).unwrap_or_else(|| "agent".to_string());
    let cwd = opt_str(&args, "cwd").or(sess_cwd).unwrap_or_default();
    let at_ms = now_ms();

    let payload = json!({
        "path": path,
        "line_start": line_start,
        "line_end": line_end,
        "cwd": cwd,
        "reason": reason,
        "agent": agent,
        "session_id": session_id,
        "at_ms": at_ms,
    });
    backend
        .emit_event("iris-edit-intent", payload.clone())
        .await
        .map_err(ToolError::Execution)?;

    if !cwd.trim().is_empty() {
        let cfg_path = backend.config_path();
        let line_hint = match (line_start, line_end) {
            (Some(s), Some(e)) if e >= s => format!("{path}:{s}-{e}"),
            (Some(s), _) => format!("{path}:{s}"),
            _ => path.clone(),
        };
        let detail = if reason.is_empty() {
            line_hint
        } else {
            format!("{line_hint} — {reason}")
        };
        let _ = crate::plugins::lumen::record_trail_event(
            &cfg_path,
            &cwd,
            "edit",
            &agent,
            &format!("准备修改 {}", path.rsplit(['/', '\\']).next().unwrap_or(&path)),
            &detail,
            vec![path.clone()],
        );
        crate::plugins::lumen::mark_arch_dirty(&cfg_path, &cwd);
    }

    Ok(json!({
        "ok": true,
        "event": payload,
    }))
}

async fn handle_project_features(backend: &Backend, args: Value) -> Result<Value, ToolError> {
            let cwd=args["cwd"].as_str().ok_or_else(||ToolError::Execution("未绑定项目".into()))?.to_owned();
            let state=backend.state();
            let with_lumen=!state.config.read().await.plugins.is_plugin_disabled("lumen");
            let config=backend.config_path();
            let result=tokio::task::spawn_blocking(move||crate::commands::project_arch::features::native_query(&config,&cwd,&args,with_lumen)).await.map_err(|e|ToolError::Execution(e.to_string()))?.map_err(ToolError::Execution)?;
            Ok(result)
}

fn iris_render_normalize_args(scope: &NativeScope, obj: &mut serde_json::Map<String, Value>) -> Result<(), String> {
    obj.insert("session_id".into(), json!(scope.session_id));
    Ok(())
}

fn iris_edit_intent_normalize_args(scope: &NativeScope, obj: &mut serde_json::Map<String, Value>) -> Result<(), String> {
    let cwd = Path::new(scope.cwd.as_deref().unwrap_or(""));
    validate_project_path(cwd, obj.get("path").and_then(Value::as_str).ok_or("缺少 path 参数")?)?;
    if let Some(agent) = obj.remove("agent") {
        if agent.as_str() != Some(scope.agent.as_str()) {
            return Err("不能代替其它 Agent 上报修改".into());
        }
    }
    obj.insert("agent".into(), json!(scope.agent));
    Ok(())
}

pub(super) const TOOLS: &[RegisteredTool] = &[
    RegisteredTool {
        name: "iris_render", plugin: "iris", native_only: false, project: false,
        schema: || json!({
            "name": "iris_render",
            "description": "向当前 Astrism 对话流实时渲染 Iris 三档可视化组件（light 轻量原生组件 / standard 持久化交互组件 / boost 受限沙箱 HTML）。至少提供 spec、markup 或 html 之一，总载荷不超过 256 MiB。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "tier": {
                        "type": "string",
                        "enum": ["light", "standard", "boost"],
                        "description": "可选渲染档位：light、standard 或 boost；省略时使用插件设置里的默认可视化档位"
                    },
                    "widget_id": {
                        "type": "string",
                        "description": "可选组件唯一 ID（用于 standard/boost 状态持久化或就地更新）"
                    },
                    "title": {
                        "type": "string",
                        "description": "可选组件标题，展示在卡片或降级摘要头部"
                    },
                    "spec": {
                        "type": "object",
                        "description": "与 iris 插件 ui-spec 围栏块一致的 JSON 组件树"
                    },
                    "markup": {
                        "type": "string",
                        "description": "白名单声明式标签字符串，支持 <ui-card> <ui-metrics> <ui-metric> <ui-table> <ui-row> <ui-collapse> <ui-form> <ui-input> <ui-button> <ui-progress> <ui-chart>"
                    },
                    "html": {
                        "type": "string",
                        "description": "仅用于 tier=\"boost\" 的自包含 HTML 片段（在严格 CSP 无同源沙箱 iframe 中渲染）"
                    },
                    "session_id": {
                        "type": "string",
                        "description": "可选目标会话 ID；缺省自动读取 HTTP 请求头 X-Hub-Session-Id"
                    }
                },
                "additionalProperties": false
            }
        }),
        enabled: |cfg| !cfg.is_plugin_disabled("iris"),
        confirmation: |_| false,
        native_schema: noop_native_schema,
        normalize_args: iris_render_normalize_args,
        dispatch: |backend, args, sid| Box::pin(handle_iris_render(backend, args, sid)),
    },
    RegisteredTool {
        name: "iris_edit_intent", plugin: "iris", native_only: false, project: true,
        schema: || json!({
            "name": "iris_edit_intent",
            "description": "Agent 修改文件前必须调用此工具上报目标文件路径、行号范围与修改原因，驱动 Trail 在右侧实时打开文件、跳转高亮行并显示修改理由，同时写入 Lumen 工作轨迹并标记架构缓存为 dirty。",
            "inputSchema": {
                "type": "object",
                "required": ["path"],
                "properties": {
                    "path": {
                        "type": "string",
                        "description": "即将修改的目标文件路径（相对项目根目录或绝对路径）"
                    },
                    "line_start": {
                        "type": "integer",
                        "minimum": 1,
                        "description": "可选起始行号（1-based）"
                    },
                    "line_end": {
                        "type": "integer",
                        "minimum": 1,
                        "description": "可选结束行号（1-based）"
                    },
                    "reason": {
                        "type": "string",
                        "description": "可选修改原因说明，显示在右侧实时跟随浮条"
                    },
                    "agent": {
                        "type": "string",
                        "description": "可选上报 Agent 名称；缺省继承会话 Agent"
                    },
                    "session_id": {
                        "type": "string",
                        "description": "可选会话 ID；缺省自动读取 X-Hub-Session-Id"
                    },
                    "cwd": {
                        "type": "string",
                        "description": "可选项目目录绝对路径；缺省继承会话项目目录"
                    }
                },
                "additionalProperties": false
            }
        }),
        enabled: |cfg| !cfg.is_plugin_disabled("iris"),
        confirmation: |_| true,
        native_schema: noop_native_schema,
        normalize_args: iris_edit_intent_normalize_args,
        dispatch: |backend, args, sid| Box::pin(handle_iris_edit_intent(backend, args, sid)),
    },
    RegisteredTool {
        name: "iris_project_features", plugin: "iris", native_only: true, project: true,
        schema: || json!({"name":"iris_project_features","description":"查询当前工作树的 Iris 功能、用途和源码依据。不传 reference 返回可分页目录；再用返回的 reference 展开一个功能、与其文件匹配的 Lumen 记录及当前会话关联。不会调用模型或执行项目代码。","inputSchema":{"type":"object","properties":{"offset":{"type":"integer","minimum":0},"limit":{"type":"integer","minimum":1},"reference":{"type":"object","description":"目录条目随附的 reference 原样传入"}},"additionalProperties":false}}),
        enabled: |cfg| !cfg.is_plugin_disabled("iris"),
        confirmation: |_| false,
        native_schema: noop_native_schema,
        normalize_args: noop_normalize_args,
        dispatch: |backend, args, _sid| Box::pin(handle_project_features(backend, args)),
    },
];
