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
static NEXT_WIDGET_ID: AtomicU64 = AtomicU64::new(1);

// Each component contributes its own schema, implementation and metadata.
type ToolDispatch = for<'a> fn(&'a Backend, Value, Option<&'a str>)
    -> futures_util::future::BoxFuture<'a, Result<Value, ToolError>>;
struct RegisteredTool {
    name: &'static str,
    plugin: &'static str,
    native_only: bool,
    project: bool,
    schema: fn() -> Value,
    enabled: fn(&crate::plugins::PluginConfig) -> bool,
    confirmation: fn(&Value) -> bool,
    dispatch: ToolDispatch,
}

#[path = "plugins/lumen/native_tools.rs"]
mod lumen_tools;
#[path = "plugins/mirage/native_tools.rs"]
mod mirage_tools;
#[path = "commands/project_arch/native_tools.rs"]
mod iris_tools;
#[path = "commands/stella/galaxia/native_tools.rs"]
mod galaxia_tools;

const TOOL_GROUPS: &[&[RegisteredTool]] = &[
    galaxia_tools::TOOLS, lumen_tools::TOOLS, mirage_tools::TOOLS, iris_tools::TOOLS,
];
fn registered_tools() -> impl Iterator<Item = &'static RegisteredTool> {
    TOOL_GROUPS.iter().flat_map(|group| group.iter())
}
fn registered_tool(name: &str) -> Option<&'static RegisteredTool> {
    registered_tools().find(|tool| tool.name == name)
}
pub static TOOL_NAMES: std::sync::LazyLock<Vec<&'static str>> =
    std::sync::LazyLock::new(|| registered_tools().filter(|tool| !tool.native_only).map(|tool| tool.name).collect());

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
    registered_tools().filter(|tool| !tool.native_only).map(|tool| (tool.schema)()).collect()
}

/// The transport returns shared schemas. Native function-calling gets the same
/// argument contract, minus routing fields owned by the native conversation.
pub(crate) fn native_definitions(cfg: &crate::plugins::PluginConfig) -> Vec<Value> {
    registered_tools().filter_map(|tool| {
        if !(tool.enabled)(cfg) { return None; }
        let name = tool.name.to_owned();
        let mut def = (tool.schema)();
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
    registered_tool(name).map(|tool| tool.plugin)
}

pub(crate) fn needs_confirmation(name: &str, args: &Value) -> bool {
    registered_tool(name).is_some_and(|tool| (tool.confirmation)(args))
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
    let project_tool = registered_tool(name).is_some_and(|tool| tool.project);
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
        let tool = registered_tool(name).ok_or("未知原生插件工具")?;
        let plugin = tool.plugin;
        if !(tool.enabled)(&self.state().config.read().await.plugins) {
            return Err(format!("当前 Aureole 会话未启用 {plugin} 插件"));
        }
        let normalized = normalize_native_args(scope, name, args)?;
        before.await?;
        if needs_confirmation(name, &normalized) && !confirmed {
            return Ok(NativeCall::AwaitingConfirmation(normalized));
        }
        // Recheck the plugin after the blocking hook (it may have been disabled).
        if !(tool.enabled)(&self.state().config.read().await.plugins) {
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
    let tool = registered_tool(name)
        .filter(|tool| !tool.native_only || backend.native.is_some())
        .ok_or_else(|| ToolError::Protocol(-32601, format!("未知的 MCP 工具：{name}")))?;
    (tool.dispatch)(backend, args, header_session_id).await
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
