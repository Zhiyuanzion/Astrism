//! Transport-independent Astrism plugin tool catalog and execution services.
//! Both the HTTP MCP bridge and Astrism's native function-calling agent use this
//! module. It never starts an HTTP listener or obtains a bridge token.
use crate::models::{now_ms, AppState};
use serde_json::{json, Value};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager};
pub const MAX_UI_PAYLOAD_BYTES: usize = 256 * 1024 * 1024;
// A JSON string can encode a single byte as six ASCII bytes (\u0000).
// Reserve envelope space so the transport does not reject a legal artifact.
pub(crate) const MAX_UI_WIRE_BYTES: usize = MAX_UI_PAYLOAD_BYTES * 6 + 2 * 1024 * 1024;
pub const MAX_PERSISTED_UI_WIDGETS: usize = 30;
static NEXT_WIDGET_ID: AtomicU64 = AtomicU64::new(1);

pub const TOOL_NAMES: &[&str] = &[
    "galaxia_list_agents",
    "galaxia_disperse",
    "galaxia_handoff",
    "lumen_get_state",
    "lumen_update_state",
    "mirage_search",
    "iris_render",
    "iris_edit_intent",
];

fn safe_widget_session_key(session_id: &str) -> Option<&str> {
    let sid = session_id.trim();
    if sid.is_empty() || sid.len() > 128 {
        return None;
    }
    sid.bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        .then_some(sid)
        .filter(|s| !s.contains("..") && !s.starts_with('.'))
}

fn ui_widgets_file(config_path: &Path, session_id: &str) -> Option<PathBuf> {
    let key = safe_widget_session_key(session_id)?;
    let root = config_path.parent().unwrap_or_else(|| Path::new("."));
    Some(root.join("ui_widgets").join(format!("{key}.json")))
}

pub fn load_persisted_ui_widgets(config_path: &Path, session_id: &str) -> Vec<Value> {
    let Some(path) = ui_widgets_file(config_path, session_id) else {
        return Vec::new();
    };
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return Vec::new();
    };
    serde_json::from_str::<Vec<Value>>(&raw).unwrap_or_default()
}

pub fn delete_persisted_ui_widgets(config_path: &Path, session_id: &str) {
    if let Some(path) = ui_widgets_file(config_path, session_id) {
        let _ = std::fs::remove_file(path);
    }
}

pub(crate) fn persist_ui_widget(config_path: &Path, payload: &Value) {
    let Some(sid) = payload["session_id"].as_str() else {
        return;
    };
    let Some(path) = ui_widgets_file(config_path, sid) else {
        return;
    };
    if let Some(parent) = path.parent() {
        if std::fs::create_dir_all(parent).is_err() {
            return;
        }
    }
    let mut items = load_persisted_ui_widgets(config_path, sid);
    if let Some(wid) = payload["widget_id"].as_str() {
        items.retain(|item| item["widget_id"].as_str() != Some(wid));
    }
    items.push(payload.clone());
    if items.len() > MAX_PERSISTED_UI_WIDGETS {
        let drain_count = items.len() - MAX_PERSISTED_UI_WIDGETS;
        items.drain(0..drain_count);
    }
    let Ok(bytes) = serde_json::to_vec(&items) else {
        return;
    };
    let tmp = path.with_extension("json.tmp");
    if std::fs::write(&tmp, bytes).is_ok() {
        let _ = std::fs::rename(&tmp, &path);
    }
}

enum BackendSource {
    App(AppHandle),
    Terminal(Arc<AppState>, Arc<crate::agent_hooks::Hooks>),
    #[cfg(test)]
    Test {
        state: Arc<AppState>,
        ui_events: Arc<tokio::sync::Mutex<Vec<Value>>>,
    },
}

/// Trusted identity for a panel-managed native agent conversation.
#[derive(Clone)]
pub(crate) struct NativeScope {
    pub(crate) cwd: Option<String>,
    pub(crate) session_id: String,
    pub(crate) agent: String,
    canonical_root: Option<PathBuf>,
}

impl NativeScope {
    pub(crate) fn new(cwd: Option<&str>, session_id: &str) -> Self {
        let cwd = cwd.map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned);
        let canonical_root = cwd.as_deref().and_then(|p| std::fs::canonicalize(p).ok());
        Self {
            cwd,
            canonical_root,
            session_id: session_id.to_owned(),
            agent: "native".into(),
        }
    }
}

pub(crate) struct Backend {
    source: BackendSource,
    native: Option<NativeScope>,
}

impl Backend {
    pub(crate) fn app(app: AppHandle) -> Self {
        Self { source: BackendSource::App(app), native: None }
    }

    pub(crate) fn terminal(state: Arc<AppState>, hooks: Arc<crate::agent_hooks::Hooks>) -> Self {
        Self { source: BackendSource::Terminal(state, hooks), native: None }
    }

    pub(crate) fn is_terminal(&self) -> bool {
        matches!(&self.source, BackendSource::Terminal(..))
    }

    #[cfg(test)]
    pub(crate) fn test(state: Arc<AppState>, ui_events: Arc<tokio::sync::Mutex<Vec<Value>>>) -> Self {
        Self { source: BackendSource::Test { state, ui_events }, native: None }
    }

    pub(crate) fn native(mut self, scope: NativeScope) -> Self {
        self.native = Some(scope);
        self
    }

    pub(crate) async fn terminal_tool_checked(&self, sid: &str, cwd: &str, name: &str) -> Result<(), String> {
        if let BackendSource::Terminal(_, hooks) = &self.source {
            hooks.eval_event_async("ToolCall", sid, "native", cwd, name, "").await?;
        }
        Ok(())
    }

    pub(crate) fn app_handle(&self) -> Option<&AppHandle> {
        match &self.source {
            BackendSource::App(app) => Some(app),
            BackendSource::Terminal(..) => None,
            #[cfg(test)]
            BackendSource::Test { .. } => None,
        }
    }

    async fn emit_ui_render(&self, payload: Value) -> Result<(), String> {
        match &self.source {
            BackendSource::App(app) => {
                let config_path = app.state::<AppState>().config_path.clone();
                let to_save = payload.clone();
                let _ = tokio::task::spawn_blocking(move || persist_ui_widget(&config_path, &to_save)).await;
                app.emit("hub-ui-render", payload)
                    .map_err(|e| format!("推送 Iris 渲染事件失败：{e}"))
            }
            BackendSource::Terminal(..) => Err("Iris 可视化需要桌面应用".into()),
            #[cfg(test)]
            BackendSource::Test { state, ui_events } => {
                persist_ui_widget(&state.config_path, &payload);
                ui_events.lock().await.push(payload);
                Ok(())
            }
        }
    }

    async fn emit_event(&self, event: &str, payload: Value) -> Result<(), String> {
        match &self.source {
            BackendSource::App(app) => app
                .emit(event, payload)
                .map_err(|e| format!("推送事件 {event} 失败：{e}")),
            BackendSource::Terminal(..) => Ok(()),
            #[cfg(test)]
            BackendSource::Test { ui_events, .. } => {
                ui_events
                    .lock()
                    .await
                    .push(json!({ "_event": event, "payload": payload }));
                Ok(())
            }
        }
    }

    fn state(&self) -> &AppState {
        match &self.source {
            BackendSource::App(app) => app.state::<AppState>().inner(),
            BackendSource::Terminal(state, _) => state,
            #[cfg(test)]
            BackendSource::Test { state, .. } => state,
        }
    }

    fn config_path(&self) -> PathBuf {
        self.state().config_path.clone()
    }

    async fn read_config(&self) -> crate::models::HubConfig {
        self.state().config.read().await.clone()
    }

    async fn resolve_session_meta(
        &self,
        session_id: Option<&str>,
    ) -> (Option<String>, Option<String>, Option<String>) {
        if let Some(scope) = &self.native {
            return (scope.cwd.clone(), Some(scope.agent.clone()), Some("Aureole".into()));
        }
        let Some(sid) = session_id.map(str::trim).filter(|s| !s.is_empty()) else {
            return (None, None, None);
        };
        let sessions = self.state().agent_sessions.read().await;
        let found = sessions.iter().find(|s| s.id == sid);
        (
            found.map(|s| s.cwd.clone()).filter(|s| !s.trim().is_empty()),
            found.map(|s| s.agent.clone()).filter(|s| !s.trim().is_empty()),
            found.map(|s| s.title.clone()).filter(|s| !s.trim().is_empty()),
        )
    }
}

pub(crate) enum ToolError {

    Protocol(i64, String),
    Execution(String),
}

pub fn tool_definitions() -> Vec<Value> {
    vec![
        json!({
            "name": "galaxia_list_agents",
            "description": "列出 Astrism 当前已启用的本地 Agent 插件及其安装状态与能力声明（权限模式、思考等级、流式与审批支持），供主代理按能力选择合适的协作者。",
            "inputSchema": {
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }
        }),
        json!({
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
        json!({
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
        json!({
            "name": "lumen_get_state",
            "description": "读取指定项目（缺省继承当前会话项目目录）的 Lumen 状态（项目 Git 现状、用户需求、工作轨迹、架构缓存）及压缩提示词摘要。",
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
        json!({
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
                        "description": "项目或会话摘要（项目级传空字符串可恢复 Git 自动摘要）"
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
        json!({
            "name": "mirage_search",
            "description": "在 Mirage 长期记忆中执行本地零依赖混合检索（中英文混合分词 + BM25 + 时间衰减 + 置顶/置信度加权），返回排序后的记忆命中列表。",
            "inputSchema": {
                "type": "object",
                "required": ["query"],
                "properties": {
                    "query": {
                        "type": "string",
                        "description": "检索关键词或自然语言问题"
                    },
                    "scope": {
                        "type": "string",
                        "description": "可选作用域过滤（如 global / stella / codex / claude）"
                    },
                    "category": {
                        "type": "string",
                        "description": "可选分类过滤"
                    },
                    "limit": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": 50,
                        "description": "返回最大条数（默认 10）"
                    }
                },
                "additionalProperties": false
            }
        }),
        json!({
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
        json!({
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
    ]
}

fn native_plugin_enabled(cfg: &crate::plugins::PluginConfig, plugin: &str) -> bool {
    if plugin == "mirage" {
        crate::plugins::mirage::is_enabled_for_target(cfg, "native")
    } else {
        !cfg.is_plugin_disabled(plugin)
    }
}

/// The transport returns shared schemas. Native function-calling gets the same
/// argument contract, minus routing fields owned by the native conversation.
pub(crate) fn native_definitions(cfg: &crate::plugins::PluginConfig) -> Vec<Value> {
    let feature=json!({"name":"iris_project_features","description":"查询当前工作树的 Iris 功能、用途和源码依据。不传 reference 返回可分页目录；再用返回的 reference 展开一个功能、与其文件匹配的 Lumen 记录及当前会话关联。不会调用模型或执行项目代码。","inputSchema":{"type":"object","properties":{"offset":{"type":"integer","minimum":0},"limit":{"type":"integer","minimum":1},"reference":{"type":"object","description":"目录条目随附的 reference 原样传入"}},"additionalProperties":false}});
    tool_definitions().into_iter().chain([feature]).filter_map(|mut def| {
        let name = def["name"].as_str()?.to_owned();
        if !native_plugin_enabled(cfg, plugin_for(&name)?) {
            return None;
        }
        if let Some(props) = def["inputSchema"]["properties"].as_object_mut() {
            if name == "mirage_search" {
                props.insert("scope".into(), json!({
                    "type":"string", "enum":["global", "native", "all"],
                    "description":"仅查询共享记忆与 Aureole 专属记忆，可进一步缩小范围。"
                }));
            }
            for key in ["session_id", "cwd", "agent"] {
                // A Galaxia task's agent (as opposed to iris_edit_intent
                // actor) remains a normal model argument.
                props.remove(key);
            }
            if let Some(task_props) = props.get_mut("tasks")
                .and_then(|v| v["items"]["properties"].as_object_mut()) {
                task_props.remove("cwd");
            }
        }
        let mut description = def["description"].as_str().unwrap_or_default().to_owned();
        description.push_str("。项目目录与所属会话由 Aureole 当前工作上下文提供，不接受跨项目路由。");
        if name == "galaxia_disperse" {
            description.push_str(" preview_only 仅预览，不派发任务。");
        }
        Some(json!({"type":"function","function":{
            "name":name,
            "description":description,
            "parameters":def["inputSchema"],
        }}))
    }).collect()
}

pub(crate) fn plugin_for(name: &str) -> Option<&'static str> {
    Some(match name {
        "galaxia_list_agents" | "galaxia_disperse" | "galaxia_handoff" => "galaxia",
        "lumen_get_state" | "lumen_update_state" => "lumen",
        "mirage_search" => "mirage",
        "iris_render" | "iris_edit_intent" | "iris_project_features" => "iris",
        _ => return None,
    })
}

pub(crate) fn needs_confirmation(name: &str, args: &Value) -> bool {
    match name {
        "galaxia_disperse" => args.get("preview_only").and_then(Value::as_bool) != Some(true),
        "galaxia_handoff" | "lumen_update_state" | "iris_edit_intent" => true,
        _ => false,
    }
}

pub(crate) enum NativeCall {
    Executed(Value),
    AwaitingConfirmation(Value),
}

pub(crate) fn validate_project_path(cwd: &Path, raw: &str) -> Result<(), String> {
    if raw.trim().is_empty() {
        return Err("文件路径不能为空".into());
    }
    let path = Path::new(raw);
    // Reject traversal even when a later canonicalization could resolve it.
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err("不允许路径跨出当前 Aureole 项目".into());
    }
    let root = std::fs::canonicalize(cwd).map_err(|_| "当前项目目录不可访问".to_string())?;
    let path = if path.is_absolute() { path.to_path_buf() } else { cwd.join(path) };
    // For files not yet created, canonicalize the nearest existing parent;
    // use symlink_metadata to avoid accepting a dangling escaping symlink.
    let mut ancestor = path.as_path();
    loop {
        match std::fs::symlink_metadata(ancestor) {
            Ok(_) => {
                let resolved = std::fs::canonicalize(ancestor)
                    .map_err(|_| "无法安全解析文件路径".to_string())?;
                if !resolved.starts_with(&root) {
                    return Err("文件路径不在当前 Aureole 项目内".into());
                }
                return Ok(());
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                ancestor = ancestor.parent().ok_or("无法确认文件路径属于当前项目")?;
            }
            Err(_) => return Err("无法检查文件路径".into()),
        }
    }
}

/// Validate and fill routing fields before the tool runs or a plan gets
/// persisted. Never trust a model-supplied session id, agent, or alternate
/// checkout (including per-worker cwd overrides).
fn normalize_native_args(scope: &NativeScope, name: &str, args: Value) -> Result<Value, String> {
    if plugin_for(name).is_none() {
        return Err(format!("未知原生插件工具: {name}"));
    }
    let mut obj = args.as_object().cloned().ok_or("工具参数必须是 JSON 对象")?;
    let session = &scope.session_id;
    if name == "mirage_search" && obj.get("scope").is_some_and(|value| {
        !matches!(value.as_str(), Some("global" | "native" | "all"))
    }) {
        return Err("只能检索共享记忆和 Aureole 专属记忆".into());
    }
    if let Some(sid) = obj.remove("session_id") {
        if sid.as_str() != Some(session.as_str()) {
            return Err("不能指定其它会话；使用当前 Aureole 会话".into());
        }
    }
    let project_tool = matches!(name, "galaxia_disperse" | "galaxia_handoff" | "lumen_get_state" | "lumen_update_state" | "iris_edit_intent" | "iris_project_features");
    if let Some(dir) = obj.remove("cwd") {
        if dir.as_str() != scope.cwd.as_deref() {
            return Err("不能指定其它项目目录；使用当前 Aureole 项目".into());
        }
    }
    if project_tool {
        let dir = scope.cwd.as_deref().ok_or("当前没有选定项目目录，请先在 Astrism 打开目标项目")?;
        let cwd = Path::new(dir);
        if !cwd.is_absolute() || !cwd.is_dir() || cwd.parent().is_none() {
            return Err("当前项目目录无效或超出工作区".into());
        }
        if scope.canonical_root.is_none() || std::fs::canonicalize(cwd).ok() != scope.canonical_root {
            return Err("当前项目的真实工作树已变化，请重新打开会话".into());
        }
        if let Some(tasks) = obj.get_mut("tasks").and_then(Value::as_array_mut) {
            for task in tasks {
                let t = task.as_object_mut().ok_or("子任务必须是 JSON 对象")?;
                if let Some(dir) = t.remove("cwd") {
                    if dir.as_str() != scope.cwd.as_deref() {
                        return Err("子任务不能指定其它工作树".into());
                    }
                }
                if let Some(paths) = t.get("files_boundary") {
                    for path in paths.as_array().ok_or("files_boundary 必须是路径数组")? {
                        validate_project_path(cwd, path.as_str().ok_or("文件路径必须为字符串")?)?;
                    }
                }
            }
        }
        if name == "iris_edit_intent" {
            validate_project_path(cwd, obj.get("path").and_then(Value::as_str).ok_or("缺少 path 参数")?)?;
            if let Some(agent) = obj.remove("agent") {
                if agent.as_str() != Some(scope.agent.as_str()) {
                    return Err("不能代替其它 Agent 上报修改".into());
                }
            }
            obj.insert("agent".into(), json!(scope.agent));
        }
        if name == "lumen_update_state" {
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
        }
        obj.insert("cwd".into(), json!(dir));
        obj.insert("session_id".into(), json!(session));
    } else if name == "iris_render" {
        obj.insert("session_id".into(), json!(session));
    }
    Ok(Value::Object(obj))
}

impl Backend {
    /// No bridge instance or bearer token is involved. Before dispatch, enforce
    /// the active plugin, trusted context and the same blocking lifecycle Hook
    /// semantics as the MCP entry point.
    pub(crate) async fn native_call(
        &self, name: &str, args: Value, confirmed: bool,
    ) -> Result<NativeCall, String> {
        let scope = self.native.as_ref().ok_or("缺少原生工具上下文")?;
        self.native_call_checked(name, args, confirmed, async {
            if let Some(app) = self.app_handle() {
                crate::agent_hooks::native_tool_checked(
                    app, &scope.session_id, scope.cwd.as_deref().unwrap_or(""), &scope.agent, name,
                ).await?;
            }
            self.terminal_tool_checked(&scope.session_id, scope.cwd.as_deref().unwrap_or(""), name).await
        }).await
    }

    pub(crate) async fn native_call_checked(
        &self, name: &str, args: Value, confirmed: bool,
        before: impl std::future::Future<Output = Result<(), String>>,
    ) -> Result<NativeCall, String> {
        let scope = self.native.as_ref().ok_or("缺少原生工具上下文")?;
        let plugin = plugin_for(name).ok_or("未知原生插件工具")?;
        if !native_plugin_enabled(&self.state().config.read().await.plugins, plugin) {
            return Err(format!("当前 Aureole 会话未启用 {plugin} 插件"));
        }
        let normalized = normalize_native_args(scope, name, args)?;
        before.await?;
        if needs_confirmation(name, &normalized) && !confirmed {
            return Ok(NativeCall::AwaitingConfirmation(normalized));
        }
        // Recheck the plugin after the blocking hook (it may have been disabled).
        if !native_plugin_enabled(&self.state().config.read().await.plugins, plugin) {
            return Err(format!("当前 Aureole 会话未启用 {plugin} 插件"));
        }
        dispatch_impl(self, name, normalized, Some(&scope.session_id)).await
            .map(NativeCall::Executed)
            .map_err(|err| match err {
                ToolError::Protocol(_, message) | ToolError::Execution(message) => message,
            })
    }
}

pub(crate) async fn dispatch_tool(
    backend: &Backend,
    name: &str,
    args: Value,
    header_session_id: Option<&str>,
) -> Result<Value, ToolError> {
    if backend.native.is_some() {
        return Err(ToolError::Execution("原生工具必须使用受控执行入口".into()));
    }
    dispatch_impl(backend, name, args, header_session_id).await
}

async fn dispatch_impl(
    backend: &Backend,
    name: &str,
    args: Value,
    header_session_id: Option<&str>,
) -> Result<Value, ToolError> {
    match name {
        "galaxia_list_agents" => handle_list_agents(backend).await,
        "galaxia_disperse" => handle_galaxia_disperse(backend, args, header_session_id).await,
        "galaxia_handoff" => handle_galaxia_handoff(backend, args, header_session_id).await,
        "lumen_get_state" => handle_lumen_get_state(backend, args, header_session_id).await,
        "lumen_update_state" => handle_lumen_update_state(backend, args, header_session_id).await,
        "mirage_search" => handle_mirage_search(backend, args).await,
        "iris_project_features" if backend.native.is_some()=> {
            let cwd=args["cwd"].as_str().ok_or_else(||ToolError::Execution("未绑定项目".into()))?.to_owned();
            let state=backend.state();
            let with_lumen=!state.config.read().await.plugins.is_plugin_disabled("lumen");
            let config=backend.config_path();
            let result=tokio::task::spawn_blocking(move||crate::commands::project_arch::features::native_query(&config,&cwd,&args,with_lumen)).await.map_err(|e|ToolError::Execution(e.to_string()))?.map_err(ToolError::Execution)?;
            Ok(result)
        }
        "iris_render" => handle_iris_render(backend, args, header_session_id).await,
        "iris_edit_intent" => handle_iris_edit_intent(backend, args, header_session_id).await,
        other => Err(ToolError::Protocol(
            -32601,
            format!("未知的 MCP 工具：{other}"),
        )),
    }
}

fn opt_str(args: &Value, key: &str) -> Option<String> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn opt_str_vec(args: &Value, key: &str) -> Vec<String> {
    args.get(key)
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn ui_payload_fits(spec: usize, markup: usize, html: usize) -> bool {
    spec.saturating_add(markup).saturating_add(html) <= MAX_UI_PAYLOAD_BYTES
}

#[cfg(test)]
#[test]
fn iris_payload_limit_is_combined_bytes() {
    assert!(ui_payload_fits(0, 0, 64 * 1024 + 1));
    assert!(ui_payload_fits(1024, 1024, 256 * 1024 * 1024 - 2048));
    assert!(!ui_payload_fits(1024, 1024, 256 * 1024 * 1024 - 2047));
}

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
        .unwrap_or_else(|| cfg.plugins.iris.tier.clone());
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
    if cfg.plugins.lumen.fill_mode.trim().eq_ignore_ascii_case("model") {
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
    let updated = crate::plugins::lumen::apply_agent_update(&cfg_path, &Value::Object(enriched))
        .map_err(ToolError::Execution)?;
    let _ = backend
        .emit_event(
            crate::plugins::lumen::EVENT_UPDATED,
            updated["state"].clone(),
        )
        .await;
    Ok(updated)
}

async fn handle_mirage_search(backend: &Backend, args: Value) -> Result<Value, ToolError> {
    let query = opt_str(&args, "query")
        .ok_or_else(|| ToolError::Execution("mirage_search 缺少 query 参数".into()))?;
    let scope = opt_str(&args, "scope");
    let category = opt_str(&args, "category");
    let limit = args
        .get("limit")
        .and_then(Value::as_u64)
        .map(|n| n.clamp(1, 50) as usize)
        .unwrap_or(10);
    let hits = if let Some(native) = &backend.native {
        let memory = backend.state().mirage_state.read().await;
        crate::plugins::mirage::recall_for_target(
            &memory, &native.agent, &query, scope.as_deref(), category.as_deref(), limit,
        )
    } else {
        crate::plugins::mirage::search_from_disk(
            &backend.config_path(), &query, scope.as_deref(), category.as_deref(), limit,
        )
    };
    Ok(json!({
        "ok": true,
        "query": query,
        "count": hits.len(),
        "hits": hits,
    }))
}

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
            model: None,
            hypernova_worker:None,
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
