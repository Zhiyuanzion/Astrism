//! Built-in loopback MCP Server (Streamable HTTP + JSON-RPC 2.0).
//!
//! Binds strictly to `127.0.0.1:0`, requires a fresh per-launch 256-bit Bearer
//! token on every `/mcp` request, rejects non-loopback `Origin` headers, and
//! exposes Astrism's Galaxia collaboration and Iris rendering tools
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

pub const IRIS_UI_PROMPT_NO_MCP: &str = "\
In Astrism (iris plugin), render KPIs, tables, charts, progress, collapses, or forms using allowlisted tags or ```ui-spec JSON (no <script>, <iframe>, on*, style).
Tags: <ui-card title tone>, <ui-metrics>/<ui-metric label value delta tone/>, <ui-table title columns=\"A,B\">/<ui-row cells=\"a,b\"/>, <ui-chart type=\"bar|sparkline\" data=\"A:10,B:20\"/>, <ui-progress label value max/>, <ui-collapse title>, <ui-form id><ui-input name label/><ui-button action=\"increment|toggle|copy|reset|submit\" target label/></ui-form>.
Ex: <ui-card title=\"OK\" tone=\"blue\"><ui-metrics><ui-metric label=\"Pass\" value=\"98%\" tone=\"success\"/></ui-metrics><ui-chart type=\"bar\" data=\"Core:94,UI:88\"/></ui-card>";

pub const IRIS_UI_PROMPT_WITH_MCP: &str = "\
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
pub fn iris_ui_system_prompt(has_mcp: bool) -> &'static str {
    if has_mcp {
        IRIS_UI_PROMPT_WITH_MCP
    } else {
        IRIS_UI_PROMPT_NO_MCP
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
    body_limit: usize,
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
        if out.len().saturating_add(chunk_len) > body_limit {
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
    expected_token: &str,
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
                content_length = Some(parsed);
            } else if key == "transfer-encoding" && val.to_ascii_lowercase().contains("chunked") {
                is_chunked = true;
            }
            headers.push((key, val));
        }
    }

    // Only authenticated loopback MCP requests can carry large Iris artifacts.
    // Tool-specific validation below retains the ordinary body cap elsewhere.
    let body_limit = if method == "POST" && path == "/mcp"
        && is_origin_allowed(find_header(&headers, "origin"))
        && is_authorized(find_header(&headers, "authorization"), expected_token)
    {
        crate::native_plugin_tools::MAX_UI_WIRE_BYTES
    } else {
        MAX_HTTP_BODY_BYTES
    };
    if content_length.is_some_and(|n| n > body_limit) {
        return Err(("413 Payload Too Large", "body exceeds limit"));
    }
    let body = if is_chunked {
        tokio::time::timeout(Duration::from_secs(30), read_chunked_body(reader, body_limit))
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
    let request = tokio::time::timeout(Duration::from_secs(60), read_http_request(&mut reader, &expected_token))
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
            if body.len() > MAX_HTTP_BODY_BYTES
                && !(req["method"] == "tools/call" && req["params"]["name"] == "iris_render")
            {
                return write_json(
                    &mut stream,
                    "413 Payload Too Large",
                    &rpc_error(Value::Null, -32600, "body exceeds limit"),
                ).await;
            }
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
#[tokio::test]
async fn authenticated_mcp_accepts_iris_body_above_old_limit() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let payload = json!({
        "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": "iris_render", "arguments": {"tier": "boost", "html": "x".repeat(MAX_HTTP_BODY_BYTES)}}
    }).to_string();
    let expected = payload.len();
    assert!(expected > MAX_HTTP_BODY_BYTES);
    let sender = tokio::spawn(async move {
        let mut client = TcpStream::connect(addr).await.unwrap();
        let headers = format!("POST /mcp HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer fixture-token\r\nContent-Length: {}\r\n\r\n", payload.len());
        client.write_all(headers.as_bytes()).await.unwrap();
        client.write_all(payload.as_bytes()).await.unwrap();
    });
    let (stream, _) = listener.accept().await.unwrap();
    let (_, _, _, body) = read_http_request(&mut BufReader::new(stream), "fixture-token").await.unwrap();
    assert_eq!(body.len(), expected);
    sender.await.unwrap();
}
