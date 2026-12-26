//! Built-in loopback MCP Server (Streamable HTTP + JSON-RPC 2.0).
//!
//! Binds strictly to `127.0.0.1:0`, requires a fresh per-launch 256-bit Bearer
//! token on every `/mcp` request, rejects non-loopback `Origin` headers, and
//! exposes Astrism's Swarm collaboration and Intelligent UI rendering tools
//! to all managed coding agents with zero external crate dependencies.

use crate::models::{now_ms, AppState};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::AbortHandle;

pub const PROTOCOL_VERSION: &str = "2025-03-26";
pub const SERVER_NAME: &str = "astrism";
pub const SERVER_VERSION: &str = "1.0.0";
pub const MAX_HTTP_BODY_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_UI_PAYLOAD_BYTES: usize = 64 * 1024;
pub const MAX_PERSISTED_UI_WIDGETS: usize = 30;
pub const SESSION_HEADER: &str = "x-hub-session-id";
pub const ENV_MCP_URL: &str = "ASTRISM_MCP_URL";
pub const ENV_MCP_TOKEN: &str = "ASTRISM_MCP_TOKEN";
pub const ENV_SESSION_ID: &str = "ASTRISM_SESSION_ID";

static NEXT_WIDGET_ID: AtomicU64 = AtomicU64::new(1);
static NEXT_TEMP_FILE_ID: AtomicU64 = AtomicU64::new(1);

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

fn persist_ui_widget(config_path: &Path, payload: &Value) {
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

#[tauri::command]
pub async fn herdr_list_ui_widgets(
    state: State<'_, AppState>,
    session_id: String,
) -> Result<Vec<Value>, String> {
    let config_path = state.config_path.clone();
    tokio::task::spawn_blocking(move || load_persisted_ui_widgets(&config_path, &session_id))
        .await
        .map_err(|e| e.to_string())
}

enum Backend {
    App(AppHandle),
    #[cfg(test)]
    Test {
        state: Arc<AppState>,
        ui_events: Arc<tokio::sync::Mutex<Vec<Value>>>,
    },
}

impl Backend {
    fn app_handle(&self) -> Option<&AppHandle> {
        match self {
            Self::App(app) => Some(app),
            #[cfg(test)]
            Self::Test { .. } => None,
        }
    }

    async fn emit_ui_render(&self, payload: Value) -> Result<(), String> {
        match self {
            Self::App(app) => {
                let config_path = app.state::<AppState>().config_path.clone();
                let to_save = payload.clone();
                let _ = tokio::task::spawn_blocking(move || persist_ui_widget(&config_path, &to_save)).await;
                app.emit("hub-ui-render", payload)
                    .map_err(|e| format!("推送 Iris 渲染事件失败：{e}"))
            }
            #[cfg(test)]
            Self::Test { state, ui_events } => {
                persist_ui_widget(&state.config_path, &payload);
                ui_events.lock().await.push(payload);
                Ok(())
            }
        }
    }

    async fn emit_event(&self, event: &str, payload: Value) -> Result<(), String> {
        match self {
            Self::App(app) => app
                .emit(event, payload)
                .map_err(|e| format!("推送事件 {event} 失败：{e}")),
            #[cfg(test)]
            Self::Test { ui_events, .. } => {
                ui_events
                    .lock()
                    .await
                    .push(json!({ "_event": event, "payload": payload }));
                Ok(())
            }
        }
    }

    fn config_path(&self) -> PathBuf {
        match self {
            Self::App(app) => app.state::<AppState>().config_path.clone(),
            #[cfg(test)]
            Self::Test { state, .. } => state.config_path.clone(),
        }
    }

    async fn read_config(&self) -> crate::models::HubConfig {
        match self {
            Self::App(app) => app.state::<AppState>().config.read().await.clone(),
            #[cfg(test)]
            Self::Test { state, .. } => state.config.read().await.clone(),
        }
    }

    async fn resolve_session_meta(
        &self,
        session_id: Option<&str>,
    ) -> (Option<String>, Option<String>, Option<String>) {
        let Some(sid) = session_id.map(str::trim).filter(|s| !s.is_empty()) else {
            return (None, None, None);
        };
        match self {
            Self::App(app) => {
                let state = app.state::<AppState>();
                let sessions = state.agent_sessions.read().await;
                let found = sessions.iter().find(|s| s.id == sid);
                (
                    found.map(|s| s.cwd.clone()).filter(|s| !s.trim().is_empty()),
                    found.map(|s| s.agent.clone()).filter(|s| !s.trim().is_empty()),
                    found.map(|s| s.title.clone()).filter(|s| !s.trim().is_empty()),
                )
            }
            #[cfg(test)]
            Self::Test { state, .. } => {
                let sessions = state.agent_sessions.read().await;
                let found = sessions.iter().find(|s| s.id == sid);
                (
                    found.map(|s| s.cwd.clone()).filter(|s| !s.trim().is_empty()),
                    found.map(|s| s.agent.clone()).filter(|s| !s.trim().is_empty()),
                    found.map(|s| s.title.clone()).filter(|s| !s.trim().is_empty()),
                )
            }
        }
    }
}

pub struct TempMcpConfig {
    path: PathBuf,
}

impl TempMcpConfig {
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempMcpConfig {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

#[derive(Default)]
struct Activity {
    requests: u64,
    rejected: u64,
    calls: u64,
    active: u64,
    failed: u64,
    recent: std::collections::VecDeque<Value>,
}
type Metrics = Arc<std::sync::Mutex<Activity>>;

struct ToolCall {
    metrics: Metrics,
    name: &'static str,
    started: std::time::Instant,
    ok: bool,
}
impl ToolCall {
    fn new(metrics: &Metrics, name: &str) -> Self {
        let mut state = metrics.lock().unwrap();
        state.calls += 1;
        state.active += 1;
        Self {
            metrics: metrics.clone(),
            name: TOOL_NAMES.iter().copied().find(|key| *key == name).unwrap_or("unknown"),
            started: std::time::Instant::now(),
            ok: false,
        }
    }
}
impl Drop for ToolCall {
    fn drop(&mut self) {
        let mut state = self.metrics.lock().unwrap();
        state.active -= 1;
        state.failed += u64::from(!self.ok);
        state.recent.push_front(json!({
            "time":now_ms(),"name":self.name,"ok":self.ok,"ms":self.started.elapsed().as_millis() as u64
        }));
        state.recent.truncate(32);
    }
}

pub struct McpBridge {
    metrics: Metrics,
    started_ms: u64,
    port: u16,
    url: String,
    token: String,
    abort: AbortHandle,
}

impl Drop for McpBridge {
    fn drop(&mut self) {
        self.abort.abort();
    }
}

impl McpBridge {
    pub async fn start_for_app(app: AppHandle) -> Result<Arc<Self>, String> {
        Self::start_with_backend(Arc::new(Backend::App(app))).await
    }

    #[cfg(test)]
    pub(crate) async fn start_for_test(
        state: Arc<AppState>,
    ) -> Result<(Arc<Self>, Arc<tokio::sync::Mutex<Vec<Value>>>), String> {
        let ui_events = Arc::new(tokio::sync::Mutex::new(Vec::new()));
        let bridge = Self::start_with_backend(Arc::new(Backend::Test {
            state,
            ui_events: ui_events.clone(),
        }))
        .await?;
        Ok((bridge, ui_events))
    }

    async fn start_with_backend(backend: Arc<Backend>) -> Result<Arc<Self>, String> {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .map_err(|e| format!("无法绑定本地 MCP 回环端口：{e}"))?;
        let port = listener
            .local_addr()
            .map_err(|e| format!("无法获取本地 MCP 端口：{e}"))?
            .port();
        let url = format!("http://127.0.0.1:{port}/mcp");
        let token = generate_token()?;
        let expected_token = Arc::new(token.clone());
        let metrics = Metrics::default();
        let activity = metrics.clone();

        let handle = tokio::spawn(async move {
            loop {
                let Ok((stream, _peer)) = listener.accept().await else {
                    break;
                };
                let backend = backend.clone();
                let expected = expected_token.clone();
                let metrics = activity.clone();
                tokio::spawn(async move {
                    let _ = tokio::time::timeout(
                        Duration::from_secs(600),
                        handle_connection(stream, backend, expected, metrics),
                    )
                    .await;
                });
            }
        });

        Ok(Arc::new(Self {
            port,
            url,
            token,
            metrics,
            started_ms: now_ms(),
            abort: handle.abort_handle(),
        }))
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    #[cfg(test)]
    pub(crate) fn token(&self) -> &str {
        &self.token
    }

    /// Inject Astrism MCP connection variables into a spawned agent child process.
    /// The token is never logged or persisted in config files.
    pub fn apply_env(&self, cmd: &mut tokio::process::Command, session_id: &str) {
        for (key, val) in crate::plugins::agents::mcp_env_vars(&self.url, &self.token, session_id) {
            cmd.env(key, val);
        }
    }

    /// Build Codex `-c` overrides that register `astrism` as an HTTP MCP server.
    /// Uses `bearer_token_env_var` so the secret token stays off the CLI argv.
    pub fn codex_mcp_args(&self, session_id: &str) -> Vec<String> {
        crate::plugins::agents::codex::mcp_args(&self.url, session_id)
    }

    /// Write a short-lived session MCP config JSON file for Claude Code `--mcp-config`.
    /// Dropped automatically when the returned guard leaves scope.
    pub fn write_claude_mcp_config(&self, session_id: &str) -> Result<TempMcpConfig, String> {
        let dir = std::env::temp_dir().join("astrism-mcp");
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("无法创建临时 MCP 配置目录：{e}"))?;
        let seq = NEXT_TEMP_FILE_ID.fetch_add(1, Ordering::Relaxed);
        let path = dir.join(format!(
            "claude-{}-{}-{seq}.json",
            std::process::id(),
            now_ms()
        ));
        let mut headers = serde_json::Map::new();
        headers.insert(
            "Authorization".to_string(),
            json!(format!("Bearer {}", self.token)),
        );
        if !session_id.trim().is_empty() {
            headers.insert(
                "X-Hub-Session-Id".to_string(),
                json!(session_id.trim()),
            );
        }
        let body = json!({
            "mcpServers": {
                "astrism": {
                    "type": "http",
                    "url": self.url,
                    "headers": headers,
                }
            }
        });
        let bytes = serde_json::to_vec(&body)
            .map_err(|e| format!("序列化 MCP 配置失败：{e}"))?;
        std::fs::write(&path, bytes)
            .map_err(|e| format!("写入临时 MCP 配置失败：{e}"))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
        }
        Ok(TempMcpConfig { path })
    }
}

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

pub const INTELLIGENT_UI_PROMPT_NO_MCP: &str = "\
In Astrism (iris plugin), render KPIs, tables, charts, progress, collapses, or forms using allowlisted tags or ```ui-spec JSON (no <script>, <iframe>, on*, style).
Tags: <ui-card title tone>, <ui-metrics>/<ui-metric label value delta tone/>, <ui-table title columns=\"A,B\">/<ui-row cells=\"a,b\"/>, <ui-chart type=\"bar|sparkline\" data=\"A:10,B:20\"/>, <ui-progress label value max/>, <ui-collapse title>, <ui-form id><ui-input name label/><ui-button action=\"increment|toggle|copy|reset|submit\" target label/></ui-form>.
Ex: <ui-card title=\"OK\" tone=\"blue\"><ui-metrics><ui-metric label=\"Pass\" value=\"98%\" tone=\"success\"/></ui-metrics><ui-chart type=\"bar\" data=\"Core:94,UI:88\"/></ui-card>";

pub const INTELLIGENT_UI_PROMPT_WITH_MCP: &str = "\
In Astrism (iris plugin), render UI via iris_render (tier light|standard|boost, widget_id, spec/markup/html) or emit allowlisted tags / ```ui-spec JSON (no <script>, <iframe>, on*, style).
Tags: <ui-card title tone>, <ui-metrics>/<ui-metric label value delta tone/>, <ui-table title columns=\"A,B\">/<ui-row cells=\"a,b\"/>, <ui-chart type=\"bar|sparkline\" data=\"A:10,B:20\"/>, <ui-progress label value max/>, <ui-collapse title>, <ui-form id><ui-input name label/><ui-button action=\"increment|toggle|copy|reset|submit\" target label/></ui-form>.
Ex: <ui-card title=\"OK\" tone=\"blue\"><ui-metrics><ui-metric label=\"Pass\" value=\"98%\" tone=\"success\"/></ui-metrics><ui-chart type=\"bar\" data=\"Core:94,UI:88\"/></ui-card>
MCP: galaxia_list_agents, galaxia_disperse, galaxia_handoff, lumen_get_state, lumen_update_state, mirage_search, iris_edit_intent (report path, lines & reason before editing).";

pub const ASTRISM_MCP_TOOLS_PROMPT: &str = "\
Astrism built-in MCP server (`astrism`) tools — use them proactively when helpful:
- `galaxia_list_agents`: list enabled local agents and their capabilities before delegating.
- `galaxia_disperse`: split complex multi-module work into parallel sub-tasks (`goal`, `tasks[{id,agent,role,task,files_boundary}]`).
- `galaxia_handoff`: hand off the task to a specialist agent with self-contained `context`.
- `lumen_get_state`: read current project Lumen state (git status, user requirements, work trail).
- `lumen_update_state`: update project or session Lumen (`scope: \"project\"|\"session\"`, `summary`, `goal`, `requirements`, `trail_entry`) when goals or milestones change.
- `mirage_search`: search long-term Mirage memory (`query`, optional `scope`/`category`/`limit`).
- `iris_render`: render interactive Iris UI in chat (`tier: \"light\"|\"standard\"|\"boost\"`, `widget_id`, `spec`/`markup`/`html`).
- `iris_edit_intent`: before editing a source file, report `{path, line_start, line_end, reason}` so Astrism opens the file, jumps to the line, and shows your modification reason live.";

pub fn astrism_mcp_tools_system_prompt() -> &'static str {
    ASTRISM_MCP_TOOLS_PROMPT
}

/// Compact, cross-agent system prompt teaching Astrism's Iris UI contract.
/// When `has_mcp` is true, also documents `iris_render`, `iris_edit_intent`,
/// `lumen_get_state`, `mirage_search`, and the Galaxia collaboration MCP tools.
pub fn intelligent_ui_system_prompt(has_mcp: bool) -> &'static str {
    if has_mcp {
        INTELLIGENT_UI_PROMPT_WITH_MCP
    } else {
        INTELLIGENT_UI_PROMPT_NO_MCP
    }
}

/// Read-only status command for UI/settings inspection. Never exposes the Bearer token.
#[tauri::command]
pub fn hub_mcp_info(state: State<'_, AppState>) -> Value {
    status(state.mcp.as_deref())
}

fn status(bridge: Option<&McpBridge>) -> Value {
    let metrics = bridge.map(|b| b.metrics.clone()).unwrap_or_default();
    let m = metrics.lock().unwrap();
    json!({
        "running":bridge.is_some_and(|b| !b.abort.is_finished()),
        "url":bridge.map(|b| b.url()), "port":bridge.map(|b| b.port()),
        "started_ms":bridge.map(|b| b.started_ms),
        "protocol_version":PROTOCOL_VERSION, "server_name":SERVER_NAME,
        "server_version":SERVER_VERSION,"tools":TOOL_NAMES,
        "requests":m.requests,"rejected":m.rejected,"calls":m.calls,"active":m.active,
        "failed":m.failed,"recent":m.recent,
    })
}

fn generate_token() -> Result<String, String> {
    let mut bytes = [0u8; 32];
    fill_random_bytes(&mut bytes)?;
    let mut hex = String::with_capacity(64);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{b:02x}");
    }
    Ok(hex)
}

#[cfg(target_os = "windows")]
fn fill_random_bytes(buf: &mut [u8]) -> Result<(), String> {
    #[link(name = "bcrypt")]
    extern "system" {
        fn BCryptGenRandom(
            h_algorithm: *mut core::ffi::c_void,
            pb_buffer: *mut u8,
            cb_buffer: u32,
            dw_flags: u32,
        ) -> i32;
    }
    const BCRYPT_USE_SYSTEM_PREFERRED_RNG: u32 = 0x0000_0002;
    let status = unsafe {
        BCryptGenRandom(
            std::ptr::null_mut(),
            buf.as_mut_ptr(),
            buf.len() as u32,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    if status != 0 {
        return Err(format!("系统随机数生成失败 (NTSTATUS {status})"));
    }
    Ok(())
}

#[cfg(not(target_os = "windows"))]
fn fill_random_bytes(buf: &mut [u8]) -> Result<(), String> {
    use std::io::Read;
    let mut file = std::fs::File::open("/dev/urandom")
        .map_err(|e| format!("无法读取系统随机源：{e}"))?;
    file.read_exact(buf)
        .map_err(|e| format!("读取系统随机数失败：{e}"))
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    let mut diff = a.len() ^ b.len();
    let len = a.len().max(b.len());
    for i in 0..len {
        let ba = *a.get(i).unwrap_or(&0);
        let bb = *b.get(i).unwrap_or(&0);
        diff |= (ba ^ bb) as usize;
    }
    diff == 0
}

fn is_authorized(auth_header: Option<&str>, expected_token: &str) -> bool {
    let Some(raw) = auth_header.map(str::trim) else {
        return false;
    };
    let mut parts = raw.splitn(2, char::is_whitespace);
    let Some(scheme) = parts.next() else {
        return false;
    };
    let Some(token) = parts.next().map(str::trim) else {
        return false;
    };
    if !scheme.eq_ignore_ascii_case("bearer") || token.is_empty() {
        return false;
    }
    constant_time_eq(token.as_bytes(), expected_token.as_bytes())
}

fn is_origin_allowed(origin: Option<&str>) -> bool {
    let Some(raw) = origin.map(str::trim).filter(|s| !s.is_empty()) else {
        return true;
    };
    let Ok(parsed) = url::Url::parse(raw) else {
        return false;
    };
    if !matches!(parsed.scheme(), "http" | "https") {
        return false;
    }
    let Some(host) = parsed.host_str() else {
        return false;
    };
    matches!(
        host.to_ascii_lowercase().as_str(),
        "127.0.0.1" | "localhost" | "[::1]" | "::1"
    )
}

async fn write_response(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    body: &[u8],
) -> std::io::Result<()> {
    let header = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(header.as_bytes()).await?;
    if !body.is_empty() {
        stream.write_all(body).await?;
    }
    stream.flush().await
}

async fn write_json(stream: &mut TcpStream, status: &str, value: &Value) -> std::io::Result<()> {
    let body = serde_json::to_vec(value).unwrap_or_else(|_| b"{}".to_vec());
    write_response(stream, status, "application/json; charset=utf-8", &body).await
}

fn rpc_ok(id: Value, result: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result,
    })
}

fn rpc_error(id: Value, code: i64, message: impl Into<String>) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": code,
            "message": message.into(),
        }
    })
}

async fn read_chunked_body<R: AsyncBufReadExt + Unpin>(
    reader: &mut R,
) -> Result<Vec<u8>, &'static str> {
    let mut out = Vec::new();
    loop {
        let mut size_line = String::new();
        let n = reader
            .read_line(&mut size_line)
            .await
            .map_err(|_| "read_error")?;
        if n == 0 {
            return Err("truncated_chunk");
        }
        let hex_part = size_line.split(';').next().unwrap_or("").trim();
        let chunk_len = usize::from_str_radix(hex_part, 16).map_err(|_| "bad_chunk_size")?;
        if chunk_len == 0 {
            // Drain trailing headers until empty line.
            let mut trailer = String::new();
            loop {
                trailer.clear();
                let tn = reader.read_line(&mut trailer).await.unwrap_or(0);
                if tn == 0 || trailer == "\r\n" || trailer == "\n" {
                    break;
                }
            }
            break;
        }
        if out.len().saturating_add(chunk_len) > MAX_HTTP_BODY_BYTES {
            return Err("payload_too_large");
        }
        let start = out.len();
        out.resize(start + chunk_len, 0);
        reader
            .read_exact(&mut out[start..start + chunk_len])
            .await
            .map_err(|_| "truncated_chunk")?;
        let mut crlf = String::new();
        let _ = reader.read_line(&mut crlf).await;
    }
    Ok(out)
}

async fn read_http_request(
    reader: &mut BufReader<TcpStream>,
) -> Result<(String, String, Vec<(String, String)>, Vec<u8>), (&'static str, &'static str)> {
    let mut request_line = String::new();
    let n = tokio::time::timeout(Duration::from_secs(15), reader.read_line(&mut request_line))
        .await
        .map_err(|_| ("408 Request Timeout", "request timeout"))?
        .map_err(|_| ("400 Bad Request", "read failed"))?;
    if n == 0 {
        return Err(("400 Bad Request", "empty request"));
    }
    if request_line.len() > 8192 {
        return Err(("414 URI Too Long", "request line too long"));
    }
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("").to_ascii_uppercase();
    let raw_target = parts.next().unwrap_or("");
    let path = raw_target.split('?').next().unwrap_or("").to_string();

    let mut headers = Vec::new();
    let mut content_length: Option<usize> = None;
    let mut is_chunked = false;
    let mut header_bytes = 0usize;
    loop {
        let mut line = String::new();
        let hn = tokio::time::timeout(Duration::from_secs(15), reader.read_line(&mut line))
            .await
            .map_err(|_| ("408 Request Timeout", "header timeout"))?
            .map_err(|_| ("400 Bad Request", "header read failed"))?;
        if hn == 0 {
            return Err(("400 Bad Request", "incomplete headers"));
        }
        header_bytes += hn;
        if header_bytes > 64 * 1024 || headers.len() >= 128 {
            return Err(("431 Request Header Fields Too Large", "headers too large"));
        }
        if line == "\r\n" || line == "\n" {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim().to_string();
            if key == "content-length" {
                let parsed = val
                    .parse::<usize>()
                    .map_err(|_| ("400 Bad Request", "invalid content-length"))?;
                if parsed > MAX_HTTP_BODY_BYTES {
                    return Err(("413 Payload Too Large", "body exceeds limit"));
                }
                content_length = Some(parsed);
            } else if key == "transfer-encoding" && val.to_ascii_lowercase().contains("chunked") {
                is_chunked = true;
            }
            headers.push((key, val));
        }
    }

    let body = if is_chunked {
        tokio::time::timeout(Duration::from_secs(30), read_chunked_body(reader))
            .await
            .map_err(|_| ("408 Request Timeout", "body timeout"))?
            .map_err(|code| match code {
                "payload_too_large" => ("413 Payload Too Large", "body exceeds limit"),
                _ => ("400 Bad Request", "invalid chunked body"),
            })?
    } else if let Some(len) = content_length {
        let mut buf = vec![0u8; len];
        if len > 0 {
            tokio::time::timeout(Duration::from_secs(30), reader.read_exact(&mut buf))
                .await
                .map_err(|_| ("408 Request Timeout", "body timeout"))?
                .map_err(|_| ("400 Bad Request", "incomplete body"))?;
        }
        buf
    } else {
        Vec::new()
    };

    Ok((method, path, headers, body))
}

fn find_header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

async fn handle_connection(
    stream: TcpStream,
    backend: Arc<Backend>,
    expected_token: Arc<String>,
    metrics: Metrics,
) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream);
    let (method, path, headers, body) = match read_http_request(&mut reader).await {
        Ok(req) => req,
        Err((status, msg)) => {
            let mut stream = reader.into_inner();
            let _ = write_json(&mut stream, status, &json!({ "error": msg })).await;
            return Ok(());
        }
    };
    let mut stream = reader.into_inner();

    let origin = find_header(&headers, "origin");
    if !is_origin_allowed(origin) {
        metrics.lock().unwrap().rejected += 1;
        return write_json(
            &mut stream,
            "403 Forbidden",
            &rpc_error(Value::Null, -32003, "拒绝跨站 Origin 请求"),
        )
        .await;
    }

    match (method.as_str(), path.as_str()) {
        ("GET", "/health") => {
            write_json(
                &mut stream,
                "200 OK",
                &json!({
                    "ok": true,
                    "server": SERVER_NAME,
                    "protocolVersion": PROTOCOL_VERSION,
                }),
            )
            .await
        }
        ("POST", "/mcp") => {
            let auth = find_header(&headers, "authorization");
            if !is_authorized(auth, &expected_token) {
                metrics.lock().unwrap().rejected += 1;
                return write_json(
                    &mut stream,
                    "401 Unauthorized",
                    &rpc_error(Value::Null, -32001, "未授权：缺少或无效的 Bearer Token"),
                )
                .await;
            }
            metrics.lock().unwrap().requests += 1;
            let header_session_id = find_header(&headers, SESSION_HEADER)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);

            let req: Value = match serde_json::from_slice(&body) {
                Ok(v) => v,
                Err(_) => {
                    return write_json(
                        &mut stream,
                        "400 Bad Request",
                        &rpc_error(Value::Null, -32700, "Parse error: 无效的 JSON 请求体"),
                    )
                    .await;
                }
            };
            let Some(obj) = req.as_object() else {
                return write_json(
                    &mut stream,
                    "400 Bad Request",
                    &rpc_error(Value::Null, -32600, "Invalid Request: 仅支持 JSON-RPC 2.0 对象"),
                )
                .await;
            };
            let id = obj.get("id").cloned();
            let Some(rpc_method) = obj.get("method").and_then(Value::as_str) else {
                return write_json(
                    &mut stream,
                    "400 Bad Request",
                    &rpc_error(id.unwrap_or(Value::Null), -32600, "Invalid Request: 缺少 method"),
                )
                .await;
            };
            let params = obj.get("params").cloned().unwrap_or_else(|| json!({}));

            match rpc_method {
                "notifications/initialized" => {
                    write_response(&mut stream, "202 Accepted", "application/json", b"").await
                }
                m if m.starts_with("notifications/") && id.is_none() => {
                    write_response(&mut stream, "202 Accepted", "application/json", b"").await
                }
                "initialize" => {
                    let resp = rpc_ok(
                        id.unwrap_or(Value::Null),
                        json!({
                            "protocolVersion": PROTOCOL_VERSION,
                            "capabilities": {
                                "tools": {}
                            },
                            "serverInfo": {
                                "name": SERVER_NAME,
                                "version": SERVER_VERSION,
                            }
                        }),
                    );
                    write_json(&mut stream, "200 OK", &resp).await
                }
                "ping" => write_json(&mut stream, "200 OK", &rpc_ok(id.unwrap_or(Value::Null), json!({}))).await,
                "tools/list" => {
                    let resp = rpc_ok(
                        id.unwrap_or(Value::Null),
                        json!({ "tools": tool_definitions() }),
                    );
                    write_json(&mut stream, "200 OK", &resp).await
                }
                "tools/call" => {
                    let rpc_id = id.unwrap_or(Value::Null);
                    let Some(tool_name) = params.get("name").and_then(Value::as_str) else {
                        return write_json(
                            &mut stream,
                            "200 OK",
                            &rpc_error(rpc_id, -32602, "Invalid params: 缺少 tool name"),
                        )
                        .await;
                    };
                    let args = params
                        .get("arguments")
                        .cloned()
                        .unwrap_or_else(|| json!({}));
                    let mut call = ToolCall::new(&metrics, tool_name);
                    if let Some(app) = backend.app_handle() {
                        if let Err(err) = crate::agent_hooks::bridge_tool_checked(
                            app,
                            header_session_id.as_deref().unwrap_or(""),
                            tool_name,
                        )
                        .await
                        {
                            call.ok = false;
                            drop(call);
                            return write_json(
                                &mut stream,
                                "200 OK",
                                &rpc_ok(
                                    rpc_id,
                                    json!({
                                        "content": [{ "type": "text", "text": err }],
                                        "isError": true,
                                    }),
                                ),
                            )
                            .await;
                        }
                    }
                    let response = match dispatch_tool(
                        &backend,
                        tool_name,
                        args,
                        header_session_id.as_deref(),
                    )
                    .await
                    {
                        Ok(val) => rpc_ok(
                            rpc_id,
                            json!({
                                "content": [{
                                    "type": "text",
                                    "text": serde_json::to_string(&val).unwrap_or_else(|_| "{}".into()),
                                }],
                                "structuredContent": val,
                                "isError": false,
                            }),
                        ),
                        Err(ToolError::Protocol(code, msg)) => rpc_error(rpc_id, code, msg),
                        Err(ToolError::Execution(msg)) => rpc_ok(
                            rpc_id,
                            json!({
                                "content": [{ "type": "text", "text": msg }],
                                "isError": true,
                            }),
                        ),
                    };
                    call.ok = response["result"]["isError"] == false;
                    drop(call);
                    write_json(&mut stream, "200 OK", &response).await
                }
                other => {
                    write_json(
                        &mut stream,
                        "200 OK",
                        &rpc_error(
                            id.unwrap_or(Value::Null),
                            -32601,
                            format!("Method not found: {other}"),
                        ),
                    )
                    .await
                }
            }
        }
        (_, "/mcp") => {
            write_json(
                &mut stream,
                "405 Method Not Allowed",
                &json!({ "error": "仅支持 POST /mcp" }),
            )
            .await
        }
        _ => {
            write_json(
                &mut stream,
                "404 Not Found",
                &json!({ "error": "not found" }),
            )
            .await
        }
    }
}

enum ToolError {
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
                        "maxItems": 12,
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
            "description": "更新项目级（scope=\"project\"）或会话级（scope=\"session\"）的 Lumen 状态，支持写入摘要、会话目标、需求条目（按 id 或标题新增/更新）与工作轨迹。若用户将 Lumen 设为 model-only 自动填充模式，将返回提示且不覆盖状态。",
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
            "description": "向当前 Astrism 对话流实时渲染 Iris 三档可视化组件（light 轻量原生组件 / standard 持久化交互组件 / boost 受限沙箱 HTML）。至少提供 spec、markup 或 html 之一，总载荷不超过 64 KiB。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "tier": {
                        "type": "string",
                        "enum": ["light", "standard", "boost"],
                        "description": "可选渲染档位：light（默认）、standard 或 boost"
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
            "description": "Agent 修改文件前必须调用此工具上报目标文件路径、行号范围与修改原因，驱动右侧 Iris 面板实时打开文件、跳转高亮行并显示修改理由，同时写入 Lumen 工作轨迹并标记架构缓存为 dirty。",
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

async fn dispatch_tool(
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
        .unwrap_or_else(|| "light".to_string());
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
    if spec_bytes
        .saturating_add(markup_bytes)
        .saturating_add(html_bytes)
        > MAX_UI_PAYLOAD_BYTES
    {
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
    Ok(json!({
        "ok": true,
        "cwd": cwd,
        "state": state,
        "summary": summary,
    }))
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
    let cfg_path = backend.config_path();
    let hits = crate::plugins::mirage::search_from_disk(
        &cfg_path,
        &query,
        scope.as_deref(),
        category.as_deref(),
        limit,
    );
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
    if raw_tasks.len() > 12 {
        return Err(ToolError::Execution(
            "galaxia_disperse 单次最多支持 12 个并行子任务".into(),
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

    let app = backend.app_handle();
    let res = match backend {
        Backend::App(app_handle) => {
            let state = app_handle.state::<AppState>();
            crate::commands::stella::galaxia::delegate_via_mcp(&state, app, req).await
        }
        #[cfg(test)]
        Backend::Test { state, .. } => {
            crate::commands::stella::galaxia::delegate_via_mcp(state, app, req).await
        }
    };
    res.map_err(ToolError::Execution)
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

    let app = backend.app_handle();
    let res = match backend {
        Backend::App(app_handle) => {
            let state = app_handle.state::<AppState>();
            crate::commands::stella::galaxia::handoff_via_mcp(&state, app, req).await
        }
        #[cfg(test)]
        Backend::Test { state, .. } => {
            crate::commands::stella::galaxia::handoff_via_mcp(state, app, req).await
        }
    };
    res.map_err(ToolError::Execution)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::herdr::HerdClient;
    use crate::models::{HubConfig, NexusState};
    use base64::Engine as _;
    use tokio::sync::{mpsc, oneshot, RwLock};

    fn test_state(cfg: HubConfig) -> (Arc<AppState>, mpsc::UnboundedReceiver<(Value, oneshot::Sender<Value>)>) {
        let mut herdr = HerdClient::default();
        let (tx, rx) = mpsc::unbounded_channel();
        herdr.fixture = Some(tx);
        let tmp = std::env::temp_dir().join(format!(
            "hub-test-mcp-{}-{}",
            std::process::id(),
            NEXT_TEMP_FILE_ID.fetch_add(1, Ordering::Relaxed)
        ));
        let state = Arc::new(AppState {
            http: reqwest::Client::new(),
            config: RwLock::new(cfg),
            config_path: tmp.join("config.json"),
            plugin_events: Default::default(),
            window_state_path: tmp.join("win.json"),
            last_maximized: Default::default(),
            herdr,
            agent_sessions_path: tmp.join("sessions.json"),
            agent_sessions: Default::default(),
            subagent_ext_path: tmp.join("ext.ts"),
            nexus_state_path: tmp.join("nexus.json"),
            nexus_state: RwLock::new(NexusState::default()),
            mirage_state_path: tmp.join("mirage.json"),
            mirage_state: Default::default(),
            mcp: None,
        });
        (state, rx)
    }

    async fn raw_http(
        port: u16,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: &str,
    ) -> (u16, String) {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        let mut req = format!(
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Length: {}\r\nConnection: close\r\n",
            body.len()
        );
        for (k, v) in headers {
            req.push_str(&format!("{k}: {v}\r\n"));
        }
        req.push_str("\r\n");
        req.push_str(body);
        stream.write_all(req.as_bytes()).await.unwrap();
        let mut resp = Vec::new();
        stream.read_to_end(&mut resp).await.unwrap();
        let text = String::from_utf8_lossy(&resp).into_owned();
        let (head, payload) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
        let status = head
            .lines()
            .next()
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|s| s.parse::<u16>().ok())
            .unwrap_or(0);
        (status, payload.to_string())
    }

    async fn mcp_call(
        bridge: &McpBridge,
        session_id: Option<&str>,
        payload: Value,
    ) -> (u16, Value) {
        let auth = format!("Bearer {}", bridge.token());
        let mut headers = vec![
            ("Content-Type", "application/json"),
            ("Authorization", auth.as_str()),
        ];
        if let Some(sid) = session_id {
            headers.push(("X-Hub-Session-Id", sid));
        }
        let (status, body) = raw_http(bridge.port(), "POST", "/mcp", &headers, &payload.to_string()).await;
        let json = if body.trim().is_empty() {
            Value::Null
        } else {
            serde_json::from_str(&body).unwrap_or_else(|e| panic!("invalid JSON body `{body}`: {e}"))
        };
        (status, json)
    }

    #[tokio::test]
    async fn enforces_bearer_token_and_loopback_origin() {
        let (state, _rx) = test_state(HubConfig::default());
        let (bridge, _ui) = McpBridge::start_for_test(state).await.unwrap();
        assert_eq!(bridge.token().len(), 64);

        let (h_status, h_body) = raw_http(bridge.port(), "GET", "/health", &[], "").await;
        assert_eq!(h_status, 200);
        assert!(!h_body.contains(bridge.token()));

        let body = json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}).to_string();
        let (s1, _) = raw_http(bridge.port(), "POST", "/mcp", &[], &body).await;
        assert_eq!(s1, 401);

        let (s2, _) = raw_http(
            bridge.port(),
            "POST",
            "/mcp",
            &[("Authorization", "Bearer deadbeef")],
            &body,
        )
        .await;
        assert_eq!(s2, 401);

        let auth = format!("Bearer {}", bridge.token());
        let (s3, _) = raw_http(
            bridge.port(),
            "POST",
            "/mcp",
            &[
                ("Authorization", auth.as_str()),
                ("Origin", "https://evil.example"),
            ],
            &body,
        )
        .await;
        assert_eq!(s3, 403);

        let (s4, _) = raw_http(
            bridge.port(),
            "POST",
            "/mcp",
            &[
                ("Authorization", auth.as_str()),
                ("Origin", "http://127.0.0.1:1420"),
            ],
            &body,
        )
        .await;
        assert_eq!(s4, 200);
    }

    #[tokio::test]
    async fn initialize_and_tools_list_expose_all_seven_tools() {
        let (state, _rx) = test_state(HubConfig::default());
        let (bridge, _ui) = McpBridge::start_for_test(state).await.unwrap();

        let (s_init, init) = mcp_call(
            &bridge,
            None,
            json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}),
        )
        .await;
        assert_eq!(s_init, 200);
        assert_eq!(init["result"]["protocolVersion"], "2025-03-26");
        assert_eq!(init["result"]["serverInfo"]["name"], "astrism");

        let (s_notif, _) = mcp_call(
            &bridge,
            None,
            json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
        )
        .await;
        assert_eq!(s_notif, 202);

        let (s_list, list) = mcp_call(
            &bridge,
            None,
            json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
        )
        .await;
        assert_eq!(s_list, 200);
        let tools = list["result"]["tools"].as_array().unwrap();
        let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert_eq!(
            names,
            vec![
                "galaxia_list_agents",
                "galaxia_disperse",
                "galaxia_handoff",
                "lumen_get_state",
                "lumen_update_state",
                "mirage_search",
                "iris_render",
                "iris_edit_intent",
            ]
        );
        for t in tools {
            assert_eq!(t["inputSchema"]["type"], "object");
        }
    }

    #[tokio::test]
    async fn list_agents_and_iris_render_validate_and_emit() {
        let mut cfg = HubConfig::default();
        cfg.plugins.set_agent_plugin_enabled("dsh", false);
        let (state, _rx) = test_state(cfg);
        let (bridge, ui_events) = McpBridge::start_for_test(state.clone()).await.unwrap();

        let (_, res) = mcp_call(
            &bridge,
            None,
            json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"galaxia_list_agents","arguments":{}}}),
        )
        .await;
        assert_eq!(res["result"]["isError"], false);
        let agents = res["result"]["structuredContent"]["agents"].as_array().unwrap();
        assert!(agents.iter().any(|a| a["agent_type"] == "claude"));
        assert!(!agents.iter().any(|a| a["agent_type"] == "dsh"));

        // Empty payload rejected
        let (_, empty_res) = mcp_call(
            &bridge,
            Some("chat-123"),
            json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"iris_render","arguments":{"title":"空"}}}),
        )
        .await;
        assert_eq!(empty_res["result"]["isError"], true);
        let info = status(Some(&bridge));
        assert_eq!(info["calls"], 2);
        assert_eq!(info["failed"], 1);
        assert_eq!(info["active"], 0);
        assert_eq!(info["recent"][0]["name"], "iris_render");
        assert!(!info.to_string().contains(&bridge.token));
        assert!(!info.to_string().contains("chat-123"));

        // Invalid tier rejected
        let (_, tier_res) = mcp_call(
            &bridge,
            Some("chat-123"),
            json!({"jsonrpc":"2.0","id":20,"method":"tools/call","params":{"name":"iris_render","arguments":{"tier":"ultra","markup":"<ui-metric label=\"x\" value=\"1\" />"}}}),
        )
        .await;
        assert_eq!(tier_res["result"]["isError"], true);

        // Oversized payload rejected (> 64 KiB)
        let big = "a".repeat(MAX_UI_PAYLOAD_BYTES + 1);
        let (_, big_res) = mcp_call(
            &bridge,
            Some("chat-123"),
            json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"iris_render","arguments":{"markup": big}}}),
        )
        .await;
        assert_eq!(big_res["result"]["isError"], true);

        // Valid spec emits hub-ui-render with header session_id and boost html support
        let (_, ok_res) = mcp_call(
            &bridge,
            Some("chat-123"),
            json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"iris_render","arguments":{
                "tier":"standard",
                "widget_id":"w-custom-1",
                "title":"指标面板",
                "spec":{"type":"metric","label":"测试通过","value":"100%"}
            }}}),
        )
        .await;
        assert_eq!(ok_res["result"]["isError"], false);
        assert_eq!(ok_res["result"]["structuredContent"]["ok"], true);
        assert_eq!(ok_res["result"]["structuredContent"]["tier"], "standard");
        assert_eq!(ok_res["result"]["structuredContent"]["widget_id"], "w-custom-1");
        assert_eq!(ok_res["result"]["structuredContent"]["session_id"], "chat-123");

        let (_, boost_res) = mcp_call(
            &bridge,
            Some("chat-123"),
            json!({"jsonrpc":"2.0","id":41,"method":"tools/call","params":{"name":"iris_render","arguments":{
                "tier":"boost",
                "title":"沙箱视图",
                "html":"<div>Hello Iris Boost</div>"
            }}}),
        )
        .await;
        assert_eq!(boost_res["result"]["isError"], false);
        assert_eq!(boost_res["result"]["structuredContent"]["tier"], "boost");

        let events = ui_events.lock().await;
        assert_eq!(events.len(), 2);
        assert_eq!(events[0]["session_id"], "chat-123");
        assert_eq!(events[0]["tier"], "standard");
        assert_eq!(events[0]["widget_id"], "w-custom-1");
        assert_eq!(events[0]["title"], "指标面板");
        assert_eq!(events[0]["spec"]["type"], "metric");
        assert!(events[0]["timestamp_ms"].as_u64().unwrap() > 0);
        assert_eq!(events[1]["tier"], "boost");
        assert_eq!(events[1]["html"], "<div>Hello Iris Boost</div>");
        drop(events);

        // Disabled iris returns clear message
        state.config.write().await.plugins.set_plugin_disabled_for_test("iris");
        let (_, dis_res) = mcp_call(
            &bridge,
            Some("chat-123"),
            json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"iris_render","arguments":{"markup":"<ui-metric label=\"x\" value=\"1\" />"}}}),
        )
        .await;
        assert_eq!(dis_res["result"]["isError"], true);
        assert!(dis_res["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("iris"));
    }

    #[tokio::test]
    async fn lumen_mirage_and_iris_edit_intent_tools_work() {
        let (state, _rx) = test_state(HubConfig::default());
        let project_dir = state
            .config_path
            .parent()
            .unwrap()
            .join("sample-proj");
        std::fs::create_dir_all(&project_dir).unwrap();
        let cwd = project_dir.to_string_lossy().to_string();

        // Seed a Mirage memory on disk
        let mirage_path = crate::plugins::mirage::resolve_mirage_path(&state.config_path);
        std::fs::create_dir_all(mirage_path.parent().unwrap()).unwrap();
        let seeded_mirage = json!({
            "items": [{
                "id": "m-1",
                "content": "Dispersion 默认采用 confirm 预览确认模式",
                "category": "convention",
                "scope": "global",
                "confidence": 95,
                "pinned": true,
                "temporal_state": "active",
                "created_at_ms": 1000,
                "updated_at_ms": 2000
            }]
        });
        std::fs::write(&mirage_path, serde_json::to_string(&seeded_mirage).unwrap()).unwrap();

        let (bridge, ui_events) = McpBridge::start_for_test(state.clone()).await.unwrap();

        // iris_edit_intent emits event and appends to Lumen trail
        let (_, edit_res) = mcp_call(
            &bridge,
            Some("chat-edit-1"),
            json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"iris_edit_intent","arguments":{
                "path":"src/main.rs",
                "line_start":12,
                "line_end":34,
                "reason":"调整路由初始化",
                "agent":"codex",
                "cwd": cwd
            }}}),
        )
        .await;
        assert_eq!(edit_res["result"]["isError"], false);
        assert_eq!(edit_res["result"]["structuredContent"]["ok"], true);
        let events = ui_events.lock().await;
        assert_eq!(events.len(), 1);
        assert_eq!(events[0]["_event"], "iris-edit-intent");
        assert_eq!(events[0]["payload"]["path"], "src/main.rs");
        assert_eq!(events[0]["payload"]["line_start"], 12);
        assert_eq!(events[0]["payload"]["line_end"], 34);
        assert_eq!(events[0]["payload"]["reason"], "调整路由初始化");
        assert_eq!(events[0]["payload"]["agent"], "codex");
        assert_eq!(events[0]["payload"]["session_id"], "chat-edit-1");
        drop(events);

        // lumen_get_state returns the recorded trail event
        let (_, lumen_res) = mcp_call(
            &bridge,
            Some("chat-edit-1"),
            json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"lumen_get_state","arguments":{"cwd": cwd}}}),
        )
        .await;
        assert_eq!(lumen_res["result"]["isError"], false);
        let lumen_body = &lumen_res["result"]["structuredContent"];
        assert_eq!(lumen_body["ok"], true);
        let trail = lumen_body["state"]["work_trail"].as_array().unwrap();
        assert!(!trail.is_empty());
        assert_eq!(trail[0]["kind"], "edit");
        assert_eq!(trail[0]["actor"], "codex");

        // mirage_search returns ranked hits
        let (_, mirage_res) = mcp_call(
            &bridge,
            Some("chat-edit-1"),
            json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"mirage_search","arguments":{"query":"Dispersion 预览确认","limit":5}}}),
        )
        .await;
        assert_eq!(mirage_res["result"]["isError"], false);
        let mirage_body = &mirage_res["result"]["structuredContent"];
        assert_eq!(mirage_body["ok"], true);
        assert!(mirage_body["count"].as_u64().unwrap() >= 1);
    }

    #[tokio::test]
    async fn disperse_and_handoff_record_galaxia_steps_and_return_results() {
        let (state, mut rx) = test_state(HubConfig::default());
        let (bridge, _ui) = McpBridge::start_for_test(state.clone()).await.unwrap();

        // preview_only validates without invoking workers
        let (_, prev_res) = mcp_call(
            &bridge,
            Some("chat-swarm-1"),
            json!({"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":"galaxia_disperse","arguments":{
                "goal":"预览测试",
                "preview_only":true,
                "tasks":[
                    {"id":"p1","agent":"codex","role":"实现","task":"编写后端接口","files_boundary":["src/a.rs"]}
                ]
            }}}),
        )
        .await;
        assert_eq!(prev_res["result"]["isError"], false);
        assert_eq!(prev_res["result"]["structuredContent"]["preview_only"], true);
        assert_eq!(prev_res["result"]["structuredContent"]["tasks"][0]["files_boundary"], json!(["src/a.rs"]));

        let responder = tokio::spawn(async move {
            let mut count = 0usize;
            while let Some((params, tx)) = rx.recv().await {
                count += 1;
                let argv: Vec<String> = params["argv"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|v| v.as_str().unwrap().to_string())
                    .collect();
                let stdout_raw = if argv.iter().take(2).any(|s| s.contains("claude")) {
                    json!({"type":"result","result":"Claude 完成审查","session_id":"c-1"}).to_string()
                } else if argv.iter().take(2).any(|s| s.contains("codex")) {
                    json!({"type":"item.completed","item":{"type":"agent_message","text":"Codex 完成实现"}}).to_string()
                } else {
                    "子代理完成".to_string()
                };
                let _ = tx.send(json!({
                    "exit_code": 0,
                    "stdout": base64::engine::general_purpose::STANDARD.encode(stdout_raw),
                }));
                if count >= 2 {
                    break;
                }
            }
        });

        let (_, del_res) = mcp_call(
            &bridge,
            Some("chat-swarm-1"),
            json!({"jsonrpc":"2.0","id":10,"method":"tools/call","params":{"name":"galaxia_disperse","arguments":{
                "goal":"完成特性与检查",
                "tasks":[
                    {"id":"t1","agent":"codex","role":"实现","task":"编写后端接口","files_boundary":["src/a.rs"],"thinking":"high"}
                ]
            }}}),
        )
        .await;
        assert_eq!(del_res["result"]["isError"], false);
        let del_body = &del_res["result"]["structuredContent"];
        assert_eq!(del_body["ok"], true);
        assert_eq!(del_body["results"][0]["status"], "done");
        assert_eq!(del_body["results"][0]["reply"], "Codex 完成实现");
        let room_id = del_body["room_id"].as_str().unwrap().to_string();

        let (_, hand_res) = mcp_call(
            &bridge,
            Some("chat-swarm-1"),
            json!({"jsonrpc":"2.0","id":11,"method":"tools/call","params":{"name":"galaxia_handoff","arguments":{
                "target_agent":"claude",
                "role":"安全审计",
                "reason":"需要独立审查",
                "context":"已实现接口，请检查鉴权与边界"
            }}}),
        )
        .await;
        assert_eq!(hand_res["result"]["isError"], false);
        let hand_body = &hand_res["result"]["structuredContent"];
        assert_eq!(hand_body["ok"], true);
        assert_eq!(hand_body["room_id"], room_id);
        assert_eq!(hand_body["reply"], "Claude 完成审查");
        assert_eq!(hand_body["handoff_chain"], json!(["codex", "claude"]));

        let nexus = state.nexus_state.read().await;
        let room = nexus.swarm_rooms.iter().find(|r| r.id == room_id).unwrap();
        let hive = room.hive.as_ref().unwrap();
        assert_eq!(hive.origin.as_deref(), Some("chat-swarm-1"));
        assert_eq!(hive.mode, "auto");
        assert!(hive.steps.iter().any(|s| s.kind == "delegate" && s.status == "done"));
        assert!(hive.steps.iter().any(|s| s.kind == "handoff" && s.status == "done"));
        drop(nexus);
        responder.await.unwrap();
    }

    #[test]
    fn claude_temp_mcp_config_writes_and_cleans_up() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let path = rt.block_on(async {
            let (state, _rx) = test_state(HubConfig::default());
            let (bridge, _ui) = McpBridge::start_for_test(state).await.unwrap();
            let guard = bridge.write_claude_mcp_config("chat-abc").unwrap();
            let p = guard.path().to_path_buf();
            let content: Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
            assert_eq!(content["mcpServers"]["astrism"]["type"], "http");
            assert_eq!(content["mcpServers"]["astrism"]["url"], bridge.url());
            assert_eq!(
                content["mcpServers"]["astrism"]["headers"]["Authorization"],
                format!("Bearer {}", bridge.token())
            );
            assert_eq!(
                content["mcpServers"]["astrism"]["headers"]["X-Hub-Session-Id"],
                "chat-abc"
            );
            let codex_args = bridge.codex_mcp_args("chat-abc");
            assert!(codex_args.iter().any(|a| a.contains("mcp_servers.astrism.url=")));
            assert!(codex_args.iter().any(|a| a.contains("ASTRISM_MCP_TOKEN")));
            assert!(codex_args.iter().any(|a| {
                a.contains("mcp_servers.astrism.http_headers=")
                    && a.contains("X-Hub-Session-Id")
                    && a.contains("chat-abc")
            }));
            assert!(!codex_args.iter().any(|a| a.contains(bridge.token())));
            drop(guard);
            p
        });
        assert!(!path.exists());
    }

    #[test]
    fn intelligent_ui_prompts_are_compact_complete_and_safe() {
        let no_mcp = intelligent_ui_system_prompt(false);
        let with_mcp = intelligent_ui_system_prompt(true);

        for (label, prompt) in [("no_mcp", no_mcp), ("with_mcp", with_mcp)] {
            let len = prompt.chars().count();
            assert!(
                (500..=900).contains(&len),
                "{label} prompt length {len} outside 500..=900 chars"
            );
            for required in [
                "<ui-card",
                "<ui-metrics>",
                "<ui-metric",
                "<ui-table",
                "<ui-chart",
                "bar|sparkline",
                "<ui-progress",
                "<ui-collapse",
                "ui-spec",
                "<script>",
                "<iframe>",
                "Core:94,UI:88",
            ] {
                assert!(prompt.contains(required), "{label} missing `{required}`");
            }
        }
        assert!(!no_mcp.contains("iris_render"));
        assert!(with_mcp.contains("iris_render"));
        assert!(with_mcp.contains("iris_edit_intent"));
        assert!(with_mcp.contains("galaxia_list_agents"));
        assert!(with_mcp.contains("galaxia_disperse"));
        assert!(with_mcp.contains("galaxia_handoff"));
        assert!(with_mcp.contains("lumen_get_state"));
        assert!(with_mcp.contains("lumen_update_state"));
        assert!(with_mcp.contains("mirage_search"));
    }

    #[tokio::test]
    async fn lumen_update_state_respects_fill_mode_and_emits_event() {
        let cwd = std::env::temp_dir()
            .join(format!("astrism-mcp-lumen-{}", now_ms()))
            .to_string_lossy()
            .into_owned();
        let mut cfg = HubConfig::default();
        cfg.plugins.lumen.fill_mode = "agent".to_string();
        let (state, _rx) = test_state(cfg);
        let (bridge, events) = McpBridge::start_for_test(state.clone()).await.unwrap();

        let (_, proj_res) = mcp_call(
            &bridge,
            Some("chat-lumen-1"),
            json!({
                "jsonrpc": "2.0",
                "id": 21,
                "method": "tools/call",
                "params": {
                    "name": "lumen_update_state",
                    "arguments": {
                        "scope": "project",
                        "cwd": cwd,
                        "summary": "MCP 写入摘要",
                        "requirements": [{ "title": "新增工具", "status": "active" }],
                        "trail_entry": { "title": "完成更新", "kind": "edit" }
                    }
                }
            }),
        )
        .await;
        assert_eq!(proj_res["result"]["isError"], false);
        assert_eq!(proj_res["result"]["structuredContent"]["ok"], true);
        assert_eq!(
            proj_res["result"]["structuredContent"]["state"]["project_status"]["summary"],
            "MCP 写入摘要"
        );
        let evs = events.lock().await;
        assert!(evs.iter().any(|e| e["_event"] == crate::plugins::lumen::EVENT_UPDATED));
        drop(evs);

        // Switching to model-only mode rejects/skips agent writes with a clear hint
        state.config.write().await.plugins.lumen.fill_mode = "model".to_string();
        let (_, skipped_res) = mcp_call(
            &bridge,
            Some("chat-lumen-1"),
            json!({
                "jsonrpc": "2.0",
                "id": 22,
                "method": "tools/call",
                "params": {
                    "name": "lumen_update_state",
                    "arguments": {
                        "scope": "project",
                        "cwd": cwd,
                        "summary": "不应写入"
                    }
                }
            }),
        )
        .await;
        assert_eq!(skipped_res["result"]["isError"], false);
        assert_eq!(skipped_res["result"]["structuredContent"]["skipped"], true);
        assert!(skipped_res["result"]["structuredContent"]["message"]
            .as_str()
            .unwrap()
            .contains("指定模型自动填充模式"));
        let persisted = crate::plugins::lumen::load_project_state(&state.config_path, &cwd);
        assert_eq!(persisted.project_status.summary, "MCP 写入摘要");

        // `both` mode allows agent updates on session scope too
        state.config.write().await.plugins.lumen.fill_mode = "both".to_string();
        let (_, sess_res) = mcp_call(
            &bridge,
            Some("chat-lumen-1"),
            json!({
                "jsonrpc": "2.0",
                "id": 23,
                "method": "tools/call",
                "params": {
                    "name": "lumen_update_state",
                    "arguments": {
                        "scope": "session",
                        "cwd": cwd,
                        "goal": "会话级目标"
                    }
                }
            }),
        )
        .await;
        assert_eq!(sess_res["result"]["isError"], false);
        assert_eq!(sess_res["result"]["structuredContent"]["ok"], true);
        assert_eq!(
            sess_res["result"]["structuredContent"]["state"]["goal"],
            "会话级目标"
        );
    }

    #[test]
    fn persists_and_deletes_ui_widgets_per_session() {
        let dir = std::env::temp_dir().join(format!(
            "astrism-ui-widgets-{}-{}",
            std::process::id(),
            now_ms()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let cfg_path = dir.join("config.json");

        // Unsafe session IDs must be rejected silently.
        persist_ui_widget(&cfg_path, &json!({"session_id": "../evil", "widget_id": "w0", "markup": "<ui-card />"}));
        assert!(load_persisted_ui_widgets(&cfg_path, "../evil").is_empty());

        // Normal session persists, deduplicates by widget_id, and survives reload.
        persist_ui_widget(
            &cfg_path,
            &json!({"session_id": "chat-1", "widget_id": "w1", "title": "KPI", "markup": "<ui-metric label=\"x\" value=\"1\" />", "timestamp_ms": 100}),
        );
        persist_ui_widget(
            &cfg_path,
            &json!({"session_id": "chat-1", "widget_id": "w1", "title": "KPI v2", "markup": "<ui-metric label=\"x\" value=\"2\" />", "timestamp_ms": 101}),
        );
        let loaded = load_persisted_ui_widgets(&cfg_path, "chat-1");
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0]["title"], "KPI v2");

        // Delete removes persisted file cleanly.
        delete_persisted_ui_widgets(&cfg_path, "chat-1");
        assert!(load_persisted_ui_widgets(&cfg_path, "chat-1").is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
