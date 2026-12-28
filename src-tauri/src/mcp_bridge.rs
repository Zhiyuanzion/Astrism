//! Built-in loopback MCP Server (Streamable HTTP + JSON-RPC 2.0).
//!
//! Binds strictly to `127.0.0.1:0`, requires a fresh per-launch 256-bit Bearer
//! token on every `/mcp` request, rejects non-loopback `Origin` headers, and
//! exposes Astrism's Swarm collaboration and Intelligent UI rendering tools
//! to all managed coding agents with zero external crate dependencies.

use crate::models::{now_ms, AppState};
use crate::native_plugin_tools::{Backend, ToolError, dispatch_tool};
pub use crate::native_plugin_tools::{
    delete_persisted_ui_widgets, load_persisted_ui_widgets, tool_definitions,
    MAX_PERSISTED_UI_WIDGETS, MAX_UI_PAYLOAD_BYTES, TOOL_NAMES,
};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, State};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::AbortHandle;

pub const PROTOCOL_VERSION: &str = "2025-03-26";
pub const SERVER_NAME: &str = "astrism";
pub const SERVER_VERSION: &str = "1.0.0";
pub const MAX_HTTP_BODY_BYTES: usize = 2 * 1024 * 1024;
pub const SESSION_HEADER: &str = "x-hub-session-id";
pub const ENV_MCP_URL: &str = "ASTRISM_MCP_URL";
pub const ENV_MCP_TOKEN: &str = "ASTRISM_MCP_TOKEN";
pub const ENV_SESSION_ID: &str = "ASTRISM_SESSION_ID";

static NEXT_TEMP_FILE_ID: AtomicU64 = AtomicU64::new(1);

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
        Self::start_with_backend(Arc::new(Backend::app(app))).await
    }

    #[cfg(test)]
    pub(crate) async fn start_for_test(
        state: Arc<AppState>,
    ) -> Result<(Arc<Self>, Arc<tokio::sync::Mutex<Vec<Value>>>), String> {
        let ui_events = Arc::new(tokio::sync::Mutex::new(Vec::new()));
        let bridge = Self::start_with_backend(Arc::new(Backend::test(state, ui_events.clone())))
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
                    // Timeouts apply to HTTP wire I/O only, not the authenticated
                    // tool execution. A collaboration can outlive a short RPC
                    // timeout; dropping its future would abandon the room.
                    let _ = handle_connection(stream, backend, expected, metrics).await;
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

    /// ACP HTTP tool registration, written only to the authenticated agent
    /// channel. Do not include this value in terminal arguments or UI events.
    pub(crate) fn acp_server(&self, session_id: &str) -> Value {
        json!({
            "type": "http", "name": SERVER_NAME, "url": self.url,
            "headers": [
                {"name": "Authorization", "value": format!("Bearer {}", self.token)},
                {"name": "X-Hub-Session-Id", "value": session_id}
            ]
        })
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
Astrism MCP (`astrism`) tools (full schemas via MCP; use proactively):
- `galaxia_list_agents` / `galaxia_disperse` / `galaxia_handoff`: inspect agents, split multi-module work, or hand off.
- `lumen_get_state` / `lumen_update_state`: read or update project/session goals, requirements & work trail.
- `mirage_search`: search long-term memory beyond the auto-recalled subset.
- `iris_render` / `iris_edit_intent`: render UI or report file/lines/reason before editing.";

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
    // A peer that stopped reading must not hold an HTTP connection forever.
    tokio::time::timeout(Duration::from_secs(30), async {
        stream.write_all(header.as_bytes()).await?;
        if !body.is_empty() {
            stream.write_all(body).await?;
        }
        stream.flush().await
    })
    .await
    .map_err(|_| std::io::Error::new(std::io::ErrorKind::TimedOut, "response write timeout"))?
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
    // Limit the aggregate request-header/body ingestion time as well as the
    // per-read limits; do not include authenticated dispatch in this budget.
    let request = tokio::time::timeout(Duration::from_secs(60), read_http_request(&mut reader))
        .await
        .unwrap_or(Err(("408 Request Timeout", "request timeout")));
    let (method, path, headers, body) = match request {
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
                    // A disconnected client cannot receive the result. Do not
                    // redispatch or claim a successful RPC write in that case;
                    // the actual steps remain recorded in Galaxia.
                    let delivered = write_json(&mut stream, "200 OK", &response).await;
                    call.ok = delivered.is_ok()
                        && response["result"]["isError"] == false
                        && response["result"]["structuredContent"]["ok"] != false;
                    drop(call);
                    delivered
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native_plugin_tools::persist_ui_widget;
    use crate::commands::herdr::HerdClient;
    use crate::models::{HubConfig, NexusState};
    use tokio::sync::{mpsc, oneshot, RwLock};

    fn test_state(cfg: HubConfig) -> (Arc<AppState>, mpsc::UnboundedReceiver<(Value, oneshot::Sender<Value>)>) {
        let tmp = std::env::temp_dir().join(format!(
            "hub-test-mcp-{}-{}",
            std::process::id(),
            NEXT_TEMP_FILE_ID.fetch_add(1, Ordering::Relaxed)
        ));
        test_state_at(cfg, tmp)
    }

    fn test_state_at(cfg: HubConfig, tmp: PathBuf) -> (Arc<AppState>, mpsc::UnboundedReceiver<(Value, oneshot::Sender<Value>)>) {
        let mut herdr = HerdClient::default();
        let (tx, rx) = mpsc::unbounded_channel();
        herdr.fixture = Some(tx);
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
    async fn native_agent_tools_work_without_any_mcp_bridge_and_gate_mutations() {
        use crate::native_plugin_tools::{native_definitions, NativeCall, NativeScope};
        let mut cfg = HubConfig::default();
        cfg.plugins.mirage.apply_agents.insert("native".into(), true);
        let (state, mut rx) = test_state(cfg);
        assert!(state.mcp.is_none());
        let root = state.config_path.parent().unwrap().join("project");
        std::fs::create_dir_all(&root).unwrap();
        let cwd = root.to_string_lossy().into_owned();
        let scope = NativeScope::new(Some(&cwd), "chat-native-fixture");
        let ui_events = Arc::new(tokio::sync::Mutex::new(Vec::new()));
        let backend = Backend::test(state.clone(), ui_events.clone()).native(scope.clone());

        let defs = native_definitions(&state.config.read().await.plugins);
        assert_eq!(defs.len(), TOOL_NAMES.len()+1); // includes a native-only, worktree-bound Iris query
        for def in defs {
            assert_eq!(def["type"], "function");
            assert!(def["function"]["name"]=="iris_project_features" || TOOL_NAMES.contains(&def["function"]["name"].as_str().unwrap()));
            assert!(def["function"]["parameters"]["properties"].get("session_id").is_none());
            assert!(def["function"]["parameters"]["properties"].get("cwd").is_none());
        }

        std::fs::write(root.join("README.md"),"# Fixture\n## Features\n- Inspect: Show the current workspace\n").unwrap();
        let NativeCall::Executed(index)=backend.native_call("iris_project_features",json!({}),false).await.unwrap()else{panic!("read requested approval")};
        let reference=index["features"][0]["reference"].clone();
        let NativeCall::Executed(feature)=backend.native_call("iris_project_features",json!({"reference":reference}),false).await.unwrap()else{panic!("read requested approval")};
        assert_eq!(feature["title"],"Inspect");assert_eq!(feature["evidence"][0]["line"],3);
        assert!(backend.native_call("iris_project_features",json!({"cwd":"another-project"}),false).await.is_err());
        let read = backend.native_call("lumen_get_state", json!({}), false).await.unwrap();
        let NativeCall::Executed(read) = read else { panic!("read unexpectedly gated") };
        assert_eq!(read["cwd"], cwd);
        let before = crate::plugins::lumen::load_project_state(&state.config_path, &cwd);

        let blocked = backend.native_call_checked(
            "lumen_update_state", json!({"summary":"not allowed"}), true,
            async { Err("blocked by fixture hook".into()) },
        ).await;
        assert!(blocked.is_err());
        let pending = backend.native_call("lumen_update_state", json!({"summary":"approved later"}), false).await.unwrap();
        let NativeCall::AwaitingConfirmation(args) = pending else { panic!("unconfirmed mutation ran") };
        let after_unconfirmed = crate::plugins::lumen::load_project_state(&state.config_path, &cwd);
        assert_eq!(before.project_status.summary, after_unconfirmed.project_status.summary);
        let done = backend.native_call("lumen_update_state", args, true).await.unwrap();
        assert!(matches!(done, NativeCall::Executed(_)));
        let after_confirmed = crate::plugins::lumen::load_project_state(&state.config_path, &cwd);
        assert_eq!(after_confirmed.project_status.summary, "approved later");

        // Preview/awaiting dispatch never starts a worker or creates a room.
        let tasks = json!({"tasks":[{"agent":"codex","task":"inspect"}]});
        let pending = backend.native_call("galaxia_disperse", tasks.clone(), false).await.unwrap();
        assert!(matches!(pending, NativeCall::AwaitingConfirmation(_)));
        let preview = backend.native_call("galaxia_disperse", json!({"tasks":tasks["tasks"],"preview_only":true}), false).await.unwrap();
        assert!(matches!(preview, NativeCall::Executed(_)));
        assert!(state.nexus_state.read().await.swarm_rooms.is_empty());
        assert!(rx.try_recv().is_err());

        // Foreign session/worktree fields (including per-task overrides) fail
        // before the backend can be mutated or a hook can run.
        assert!(backend.native_call("lumen_get_state", json!({"session_id":"foreign"}), false).await.is_err());
        assert!(backend.native_call("lumen_update_state", json!({"cwd":"foreign","summary":"bad"}), true).await.is_err());
        assert!(backend.native_call("galaxia_disperse", json!({"tasks":[{"agent":"codex","task":"x","cwd":"other"}]}), true).await.is_err());
        assert!(backend.native_call("iris_edit_intent", json!({"path":"../escape.js"}), true).await.is_err());

        // The native conversation uses the normal Iris event and scoped
        // persisted widgets without ever constructing a bridge.
        for value in [1, 2] {
            let reply = backend.native_call("iris_render", json!({"widget_id":"counts","tier":"standard",
                "markup":format!("<ui-metric label=\"Count\" value=\"{value}\" />")}), false).await.unwrap();
            assert!(matches!(reply, NativeCall::Executed(_)));
        }
        let widgets = load_persisted_ui_widgets(&state.config_path, "chat-native-fixture");
        assert_eq!(widgets.len(), 1);
        assert_eq!(widgets[0]["session_id"], "chat-native-fixture");
        assert!(widgets[0]["markup"].as_str().unwrap().contains("2"));
        let events = ui_events.lock().await;
        assert_eq!(events.len(), 3); // one Lumen update event, two Iris updates
        assert_eq!(events.last().unwrap()["session_id"], "chat-native-fixture");
        drop(events);

        state.config.write().await.plugins.set_plugin_disabled_for_test("mirage");
        assert!(backend.native_call("mirage_search", json!({"query":"x"}), false).await.is_err());
        let defs = native_definitions(&state.config.read().await.plugins);
        assert!(!defs.iter().any(|d| d["function"]["name"] == "mirage_search"));
        let _ = std::fs::remove_dir_all(root.parent().unwrap());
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
        assert_eq!(events[0]["payload"]["cwd"], cwd);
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
        // The old machine.exec mock never reached native executable discovery.
        // Configuring a genuine offline executable makes this exercise the
        // real headless CLI path on a clean runner with neither agent installed.
        let fixture = tempfile::tempdir().unwrap();
        let project = fixture.path().join("project with spaces");
        std::fs::create_dir(&project).unwrap();
        std::fs::write(project.join("fixture-project"), "galaxia-test").unwrap();
        let worker = fixture.path().join(format!("worker{}", std::env::consts::EXE_SUFFIX));
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/galaxia_worker.rs");
        let compiler = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
        let compile = std::process::Command::new(compiler)
            .arg("--edition=2021")
            .arg(&source)
            .arg("-o")
            .arg(&worker)
            .output()
            .expect("compile offline worker fixture");
        assert!(compile.status.success(), "{}", String::from_utf8_lossy(&compile.stderr));
        let mut cfg = HubConfig::default();
        cfg.plugins.agents.codex.cli_path = worker.to_string_lossy().into_owned();
        cfg.plugins.agents.claude.cli_path = cfg.plugins.agents.codex.cli_path.clone();
        let (mut state, mut rx) = test_state_at(cfg, fixture.path().join("state"));
        Arc::get_mut(&mut state).unwrap().herdr.fixture = None;
        let cwd = project.to_string_lossy().into_owned();
        state.agent_sessions.write().await.push(crate::commands::herdr::AgentChatSession {
            id: "chat-swarm-1".into(),
            agent: "codex".into(),
            title: "fixture project".into(),
            cwd: cwd.clone(),
            ..Default::default()
        });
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

        assert_eq!(prev_res["result"]["structuredContent"]["cwd"], cwd);
        assert_eq!(prev_res["result"]["structuredContent"]["session_id"], "chat-swarm-1");
        assert!(!project.join("dispatch.log").exists());

        let (_, del_res) = mcp_call(
            &bridge,
            Some("chat-swarm-1"),
            json!({"jsonrpc":"2.0","id":10,"method":"tools/call","params":{"name":"galaxia_disperse","arguments":{
                "goal":"完成特性与检查",
                "tasks":[
                    {"id":"t1","agent":"codex","role":"实现","task":"编写后端接口","files_boundary":["src/a.rs"],"thinking":"high","permission_mode":"readonly"}
                ]
            }}}),
        )
        .await;
        assert_eq!(del_res["result"]["isError"], false);
        let del_body = &del_res["result"]["structuredContent"];
        assert_eq!(del_body["ok"], true, "{del_res:#}");
        assert_eq!(del_body["session_id"], "chat-swarm-1");
        assert_eq!(del_body["results"][0]["id"], "t1");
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
        assert_eq!(hand_body["ok"], true, "{hand_res:#}");
        assert_eq!(hand_body["session_id"], "chat-swarm-1");
        assert_eq!(hand_body["room_id"], room_id);
        assert_eq!(hand_body["reply"], "Claude 完成审查");
        assert_eq!(hand_body["handoff_chain"], json!(["codex", "claude"]));

        {
            let nexus = state.nexus_state.read().await;
            let room = nexus.swarm_rooms.iter().find(|r| r.id == room_id).unwrap();
            assert_eq!(room.project_dir, cwd);
            let hive = room.hive.as_ref().unwrap();
            assert_eq!(hive.origin.as_deref(), Some("chat-swarm-1"));
            assert_eq!(hive.source_session.as_deref(), Some("chat-swarm-1"));
            assert_eq!(hive.mode, "auto");
            assert_eq!(hive.status, "completed");
            let delegates: Vec<_> = hive.steps.iter().filter(|s| s.kind == "delegate").collect();
            assert_eq!(delegates.len(), 1);
            assert_eq!(delegates[0].status, "done");
            assert_eq!(delegates[0].result.as_deref(), Some("Codex 完成实现"));
            let handoffs: Vec<_> = hive.steps.iter().filter(|s| s.kind == "handoff").collect();
            assert_eq!(handoffs.len(), 1);
            assert_eq!(handoffs[0].status, "done");
            assert_eq!(handoffs[0].result.as_deref(), Some("Claude 完成审查"));
        }
        let dispatches = || std::fs::read_to_string(project.join("dispatch.log")).unwrap();
        assert_eq!(dispatches(), "codex:delegate\nclaude:handoff\n");

        // The server used to drop the entire HTTP handler at 600 seconds,
        // even though the owned CLI permits legitimate longer collaboration.
        // Wait for a real worker first, advance Tokio's clock without waiting
        // ten wall-clock minutes, then release that same process.
        let bridge_for_long = bridge.clone();
        let long_call = tokio::spawn(async move {
            mcp_call(
                &bridge_for_long,
                Some("chat-swarm-1"),
                json!({"jsonrpc":"2.0","id":14,"method":"tools/call","params":{"name":"galaxia_disperse","arguments":{
                    "tasks":[{"id":"long","agent":"codex","task":"[fixture:wait]"}]
                }}}),
            ).await
        });
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            while !project.join("worker-started").exists() {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        }).await.expect("long worker actually dispatched");
        // A retry while this room is executing must not run the same task a
        // second time or steal the running call's cancellation control.
        let (_, duplicate) = mcp_call(
            &bridge,
            Some("chat-swarm-1"),
            json!({"jsonrpc":"2.0","id":14,"method":"tools/call","params":{"name":"galaxia_disperse","arguments":{
                "cwd": project.join("."),
                "tasks":[{"id":"long","agent":"codex","task":"[fixture:wait]"}]
            }}}),
        ).await;
        assert_eq!(duplicate["result"]["isError"], true, "{duplicate:#}");
        assert!(duplicate["result"]["content"][0]["text"].as_str().unwrap().contains("已有协作正在执行"));
        assert_eq!(dispatches(), "codex:delegate\nclaude:handoff\ncodex:wait\n");

        // Explicitly targeting another project/worktree is not a duplicate:
        // it gets its own room and can finish while the first worker is active.
        let other = fixture.path().join("other project");
        std::fs::create_dir(&other).unwrap();
        std::fs::write(other.join("fixture-project"), "galaxia-test").unwrap();
        let (_, other_res) = mcp_call(
            &bridge,
            Some("chat-swarm-1"),
            json!({"jsonrpc":"2.0","id":15,"method":"tools/call","params":{"name":"galaxia_disperse","arguments":{
                "cwd": other,
                "tasks":[{"id":"other","agent":"claude","task":"[fixture:other]"}]
            }}}),
        ).await;
        let other_body = &other_res["result"]["structuredContent"];
        assert_eq!(other_body["ok"], true, "{other_res:#}");
        assert_ne!(other_body["room_id"], room_id);
        assert_eq!(std::fs::read_to_string(other.join("dispatch.log")).unwrap(), "claude:other\n");
        {
            let nexus = state.nexus_state.read().await;
            let active = nexus.swarm_rooms.iter().find(|r| r.id == room_id).unwrap();
            assert_eq!(active.hive.as_ref().unwrap().status, "running");
            let separate = nexus.swarm_rooms.iter().find(|r| Some(r.id.as_str()) == other_body["room_id"].as_str()).unwrap();
            assert_eq!(Path::new(&separate.project_dir), other);
        }
        // Pause stops future dispatch, not an in-flight CLI's own execution.
        // If the last worker finishes while paused, the room must still
        // become terminal instead of remaining permanently blocked.
        let (paused, _) = crate::commands::stella::galaxia::apply_intervention(
            &state, &room_id, None, "", Some("pause"),
        ).await.unwrap();
        assert_eq!(paused.hive.unwrap().status, "paused");
        tokio::time::pause();
        tokio::time::advance(Duration::from_secs(601)).await;
        tokio::task::yield_now().await;
        tokio::time::resume();
        std::fs::write(project.join("release-worker"), "").unwrap();
        let (_, long_res) = tokio::time::timeout(Duration::from_secs(10), long_call)
            .await.expect("long worker returned").unwrap();
        let long_body = &long_res["result"]["structuredContent"];
        assert_eq!(long_body["ok"], true, "{long_res:#}");
        assert_eq!(long_body["room_id"], room_id);
        assert_eq!(long_body["results"][0]["reply"], "Codex 完成实现");
        {
            let nexus = state.nexus_state.read().await;
            let run = nexus.swarm_rooms.iter().find(|r| r.id == room_id).unwrap().hive.as_ref().unwrap();
            assert_eq!(run.status, "completed");
            assert!(!run.paused);
        }
        assert_eq!(dispatches(), "codex:delegate\nclaude:handoff\ncodex:wait\n");
        for marker in ["worker-started", "worker-finished", "release-worker"] {
            std::fs::remove_file(project.join(marker)).unwrap();
        }

        // A valid-looking result on stdout followed by nonzero exit must be
        // recorded as a failure and never dispatched again.
        let (_, fail_res) = mcp_call(
            &bridge,
            Some("chat-swarm-1"),
            json!({"jsonrpc":"2.0","id":12,"method":"tools/call","params":{"name":"galaxia_disperse","arguments":{
                "tasks":[{"id":"fail","agent":"codex","task":"[fixture:fail]"}]
            }}}),
        ).await;
        let failed = &fail_res["result"]["structuredContent"];
        assert_eq!(failed["ok"], false, "{fail_res:#}");
        assert_eq!(failed["room_id"], room_id);
        assert_eq!(failed["results"][0]["status"], "error");
        assert!(failed["results"][0]["error"].as_str().unwrap().contains("fixture exit failure"));
        assert_eq!(dispatches(), "codex:delegate\nclaude:handoff\ncodex:wait\ncodex:fail\n");
        {
            let nexus = state.nexus_state.read().await;
            let hive = nexus.swarm_rooms.iter().find(|r| r.id == room_id).unwrap().hive.as_ref().unwrap();
            assert_eq!(hive.status, "failed");
        }

        // Use the same intervention handler as the Panel's hive_message
        // command once the subprocess is definitely running. One queued
        // task must also be skipped without ever launching a process.
        {
            let mut nexus = state.nexus_state.write().await;
            let room = nexus.swarm_rooms.iter_mut().find(|r| r.id == room_id).unwrap();
            room.hive.as_mut().unwrap().max_concurrency = 1;
        }
        let cancel = mcp_call(
            &bridge,
            Some("chat-swarm-1"),
            json!({"jsonrpc":"2.0","id":13,"method":"tools/call","params":{"name":"galaxia_disperse","arguments":{
                "tasks":[
                    {"id":"cancel","agent":"codex","task":"[fixture:cancel]"},
                    {"id":"queued","agent":"claude","task":"[fixture:other]"}
                ]
            }}}),
        );
        let intervene = async {
            tokio::time::timeout(std::time::Duration::from_secs(10), async {
                while !project.join("worker-started").exists() {
                    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                }
            }).await.expect("worker actually dispatched");
            let (room, _) = crate::commands::stella::galaxia::apply_intervention(
                &state, &room_id, None, "", Some("cancel"),
            ).await.unwrap();
            assert_eq!(room.hive.unwrap().status, "cancelled");
        };
        let ((_, cancel_res), _) = tokio::time::timeout(std::time::Duration::from_secs(15), async {
            tokio::join!(cancel, intervene)
        }).await.expect("cancelled worker returns to caller");
        let cancelled = &cancel_res["result"]["structuredContent"];
        assert_eq!(cancelled["ok"], false, "{cancel_res:#}");
        assert_eq!(cancelled["room_id"], room_id);
        assert_eq!(cancelled["results"][0]["status"], "skipped");
        assert_eq!(cancelled["results"][1]["id"], "queued");
        assert_eq!(cancelled["results"][1]["status"], "skipped");
        std::fs::write(project.join("release-worker"), "").unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        assert!(!project.join("worker-finished").exists(), "cancelled worker remained alive");
        assert_eq!(dispatches(), "codex:delegate\nclaude:handoff\ncodex:wait\ncodex:fail\ncodex:cancel\n");
        assert!(rx.try_recv().is_err(), "unexpected Herdr fixture request");
        {
            let metrics = bridge.metrics.lock().unwrap();
            assert_eq!(metrics.active, 0);
            assert_eq!(metrics.failed, 3, "duplicate, failed worker and cancelled worker");
        }
        let nexus = state.nexus_state.read().await;
        let hive = nexus.swarm_rooms.iter().find(|r| r.id == room_id).unwrap().hive.as_ref().unwrap();
        assert_eq!(hive.status, "cancelled");
        let delegate_steps: Vec<_> = hive.steps.iter().filter(|s| s.kind == "delegate").collect();
        assert_eq!(delegate_steps.len(), 5);
        assert_eq!(delegate_steps[1].status, "done");
        assert_eq!(delegate_steps[2].status, "error");
        assert!(delegate_steps[2].result.is_none());
        for step in &delegate_steps[3..] {
            assert_eq!(step.status, "skipped");
            assert!(step.result.is_none());
        }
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
