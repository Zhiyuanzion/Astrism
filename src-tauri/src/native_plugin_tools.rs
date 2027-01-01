//! Transport-independent Astrism plugin tool catalog and execution services.
//! Both the HTTP MCP bridge and Astrism's native function-calling agent use this
//! module. It never starts an HTTP listener or obtains a bridge token.
use crate::models::AppState;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager};
pub const MAX_UI_PAYLOAD_BYTES: usize = 256 * 1024 * 1024;
// A JSON string can encode a single byte as six ASCII bytes (\u0000).
// Reserve envelope space so the transport does not reject a legal artifact.
pub(crate) const MAX_UI_WIRE_BYTES: usize = MAX_UI_PAYLOAD_BYTES * 6 + 2 * 1024 * 1024;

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
}

impl NativeScope {
    pub(crate) fn new(cwd: Option<&str>, session_id: &str) -> Self {
        let cwd = cwd
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        Self {
            cwd,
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
        Self {
            source: BackendSource::App(app),
            native: None,
        }
    }

    pub(crate) fn terminal(state: Arc<AppState>, hooks: Arc<crate::agent_hooks::Hooks>) -> Self {
        Self {
            source: BackendSource::Terminal(state, hooks),
            native: None,
        }
    }

    pub(crate) fn is_terminal(&self) -> bool {
        matches!(&self.source, BackendSource::Terminal(..))
    }

    #[cfg(test)]
    pub(crate) fn test(
        state: Arc<AppState>,
        ui_events: Arc<tokio::sync::Mutex<Vec<Value>>>,
    ) -> Self {
        Self {
            source: BackendSource::Test { state, ui_events },
            native: None,
        }
    }

    pub(crate) fn native(mut self, scope: NativeScope) -> Self {
        self.native = Some(scope);
        self
    }

    pub(crate) async fn terminal_tool_checked(
        &self,
        sid: &str,
        cwd: &str,
        name: &str,
    ) -> Result<(), String> {
        if let BackendSource::Terminal(_, hooks) = &self.source {
            hooks
                .eval_event_async("ToolCall", sid, "native", cwd, name, "")
                .await?;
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

    pub(crate) fn accepts_large_payload(&self, name: &str) -> bool {
        self.state()
            .package_registry
            .tool(name)
            .is_some_and(|t| t.definition["largePayload"] == true)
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
            return (
                scope.cwd.clone(),
                Some(scope.agent.clone()),
                Some("Aureole".into()),
            );
        }
        let Some(sid) = session_id.map(str::trim).filter(|s| !s.is_empty()) else {
            return (None, None, None);
        };
        let sessions = self.state().agent_sessions.read().await;
        let found = sessions.iter().find(|s| s.id == sid);
        (
            found
                .map(|s| s.cwd.clone())
                .filter(|s| !s.trim().is_empty()),
            found
                .map(|s| s.agent.clone())
                .filter(|s| !s.trim().is_empty()),
            found
                .map(|s| s.title.clone())
                .filter(|s| !s.trim().is_empty()),
        )
    }
}

pub(crate) enum ToolError {
    Protocol(i64, String),
    Execution(String),
}

/// Runtime packages own both the declaration and the code they execute. A
/// disabled runtime owner cannot fall back to its old compiled implementation.
pub(crate) fn catalog(
    state: &AppState,
    _cfg: &crate::plugins::PluginConfig,
    native: bool,
    desktop: bool,
) -> Vec<Value> {
    let mut defs = Vec::new();
    let reg = &state.package_registry;
    for tool in reg.tools() {
        let meta = &tool.definition;
        if (!native && meta["nativeOnly"] == true) || (!desktop && meta["desktopOnly"] == true) {
            continue;
        }
        let d = tool.schema(native);
        defs.push(if native {json!({"type":"function","function":{"name":d["name"],"description":d["description"],"parameters":d["inputSchema"]}})} else {d});
    }
    defs
}

impl Backend {
    pub(crate) async fn mcp_definitions(&self) -> Vec<Value> {
        let cfg = self.state().config.read().await;
        catalog(self.state(), &cfg.plugins, false, !self.is_terminal())
    }

    pub(crate) async fn invoke_package(
        &self,
        tool: &astrism_plugin_host::Tool,
        mut args: Value,
        sid: Option<&str>,
    ) -> Result<Value, String> {
        if self.is_terminal() && tool.definition["desktopOnly"] == true {
            return Err("该工具需要 Astrism 桌面".into());
        }
        if self.native.is_none() && tool.definition["nativeOnly"] == true {
            return Err("该工具仅用于原生会话".into());
        }
        let sid = self
            .native
            .as_ref()
            .map(|scope| scope.session_id.as_str())
            .or(sid);
        let (cwd, agent, title) = self.resolve_session_meta(sid).await;
        if let Some(scope) = &self.native {
            if tool.definition["project"] == true && cwd.is_none() {
                return Err("工具需要项目目录".into());
            }
            let args = args.as_object_mut().ok_or("工具参数必须是 JSON 对象")?;
            // Native routing is supplied separately, never by the model.
            for field in ["cwd", "session_id", "agent"] {
                args.remove(field);
            }
            if let Some(app) = self.app_handle() {
                crate::agent_hooks::native_tool_checked(
                    app,
                    &scope.session_id,
                    scope.cwd.as_deref().unwrap_or(""),
                    &scope.agent,
                    tool.name(),
                )
                .await?;
            }
            self.terminal_tool_checked(
                &scope.session_id,
                scope.cwd.as_deref().unwrap_or(""),
                tool.name(),
            )
            .await?;
        }
        tool.invoke(args,json!({"sessionId":sid,"cwd":cwd,"agent":agent,"title":title,"native":self.native.is_some(),"desktop":!self.is_terminal()})).await
    }
}
pub(crate) enum NativeCall {
    Executed(Value),
    AwaitingConfirmation(Value),
}

#[path = "../../packages/runtime/support/project_member.rs"]
mod project_member;
pub(crate) use project_member::validate_project_path;

impl Backend {
    /// No bridge instance or bearer token is involved. Before dispatch, enforce
    /// the active plugin, trusted context and the same blocking lifecycle Hook
    /// semantics as the MCP entry point.
    pub(crate) async fn native_call(
        &self,
        name: &str,
        args: Value,
        confirmed: bool,
    ) -> Result<NativeCall, String> {
        let scope = self.native.as_ref().ok_or("缺少原生工具上下文")?;
        let tool = self
            .state()
            .package_registry
            .tool(name)
            .ok_or("未知原生插件工具")?;
        if tool.requires_confirmation(&args) && !confirmed {
            return Ok(NativeCall::AwaitingConfirmation(args));
        }
        self.invoke_package(&tool, args, Some(&scope.session_id))
            .await
            .map(NativeCall::Executed)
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
    if let Some(tool) = backend.state().package_registry.tool(name) {
        if tool.definition["nativeOnly"] == true && backend.native.is_none() {
            return Err(ToolError::Protocol(
                -32601,
                format!("未知的 MCP 工具：{name}"),
            ));
        }
        return backend
            .invoke_package(&tool, args, header_session_id)
            .await
            .map_err(ToolError::Execution);
    }
    Err(ToolError::Protocol(
        -32601,
        format!("未知的 MCP 工具：{name}"),
    ))
}
