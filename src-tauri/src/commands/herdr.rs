//! Herdr JSON-RPC over a direct pipe/socket or a fallback hc connect process.
//! Keep subscriptions, health checks and normal requests on separate connections.
//! Long-running commands own their transport until the result arrives.

pub(crate) mod acp_transport;
pub(crate) use super::approvals::acp::TRANSPORT as ACP_TRANSPORT;
mod long_turn;
pub(crate) use long_turn::Tree as LspProcessTree;
pub(crate) use long_turn::IDLE_LIMIT as COLLABORATION_IDLE_LIMIT;
pub(crate) mod onboarding;
pub(crate) use onboarding::registry_root;
pub use onboarding::*;
mod agy;
use agy::*;
mod streaming;
use streaming::*;
mod catalog;
pub use catalog::*;
mod extension;
pub use extension::*;
mod slash;
pub use slash::*;
mod mentions;
pub use mentions::*;
pub(super) mod terminal;
mod history;
pub use history::*;

use crate::models::{
    now_ms, AppState, HerdrConversationDetail, HerdrLogEvent, HerdrSession, HerdrTurn,
    HerdrTurnBlock,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio::sync::{oneshot, Mutex as AsyncMutex, mpsc};

type PendingMap = Arc<StdMutex<HashMap<u64, oneshot::Sender<Result<Value, String>>>>>;

const WATCH_INTERVAL_MS: u64 = 1200;
const WATCH_READ_LINES: u32 = 500;
const DEFAULT_WAIT_SECS: u64 = 180;
const EVENTS_RETRY_MS: u64 = 3000;

/// Methods a frontend may call through the generic passthrough.
const RPC_ALLOWLIST: &[&str] = &[
    "server.status",
    "templates.list",
    "terminal.list",
    "terminal.get",
    "terminal.read",
    "terminal.wait",
    "terminal.keys",
    "terminal.interrupt",
    "terminal.label",
    "terminal.keep",
    "machine.list",
    "machine.connect",
    "doc.get",
    "doc.set",
    "terminal.rm",
];

pub struct HerdClient {
    rpc: AsyncMutex<Option<RpcConn>>,
    heartbeat: AsyncMutex<Option<RpcConn>>,
    events_task: AsyncMutex<Option<tokio::task::JoinHandle<()>>>,
    watch: AsyncMutex<Option<WatchHandle>>,
    next_id: AtomicU64,
    #[cfg(test)]
    pub(crate) fixture: Option<mpsc::UnboundedSender<(Value, oneshot::Sender<Value>)>>,
}

impl Default for HerdClient {
    fn default() -> Self {
        Self {
            rpc: AsyncMutex::new(None),
            heartbeat: AsyncMutex::new(None),
            events_task: AsyncMutex::new(None),
            watch: AsyncMutex::new(None),
            #[cfg(test)]
            fixture: None,
            next_id: AtomicU64::new(2), // 1 is reserved for hello
        }
    }
}

#[derive(Clone)]
struct RpcConn {
    core_id: Option<String>,
    target: HerdrTarget,
    pending: PendingMap,
    tx: mpsc::UnboundedSender<String>,
    alive: Arc<AtomicBool>,
}

/// One live connection to herdr: either the direct herdr socket/named pipe
/// (preferred, like Alma) or a fallback `hc connect` child's stdio.
struct HerdrIo {
    core_id: Option<String>,
    reader: BufReader<Box<dyn AsyncRead + Unpin + Send>>,
    writer: Box<dyn AsyncWrite + Unpin + Send>,
    child: Option<tokio::process::Child>,
}

struct WatchHandle {
    id: String,
    join: tokio::task::JoinHandle<()>,
}

#[cfg(target_os = "windows")]
pub(crate) fn hide_console(cmd: &mut Command) {
    cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
}

#[cfg(not(target_os = "windows"))]
pub(crate) fn hide_console(_cmd: &mut Command) {}

#[cfg(target_os = "windows")]
fn normalize_proxy_url(raw: &str, default_scheme: &str) -> Option<String> {
    let v = raw.trim().trim_matches(|c| c == '"' || c == '\'').trim();
    if v.is_empty() {
        return None;
    }
    if v.contains("://") {
        Some(v.to_string())
    } else {
        Some(format!("{default_scheme}://{v}"))
    }
}

#[cfg(target_os = "windows")]
fn query_windows_reg_value(key: &str, value_name: &str) -> Option<String> {
    use std::os::windows::process::CommandExt;
    let out = std::process::Command::new("reg")
        .args(["query", key, "/v", value_name])
        .creation_flags(0x08000000)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.to_ascii_lowercase().starts_with(&value_name.to_ascii_lowercase()) {
            let parts: Vec<&str> = trimmed.split_whitespace().collect();
            if parts.len() >= 3 {
                return Some(parts[2..].join(" "));
            }
        }
    }
    None
}

#[cfg(target_os = "windows")]
fn detect_windows_proxy() -> (Option<String>, Option<String>, Option<String>) {
    // 1. Windows System Proxy (WinINET registry: Clash / Mihomo / v2rayN, etc.)
    let reg_key = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Internet Settings";
    let enabled = query_windows_reg_value(reg_key, "ProxyEnable")
        .map(|v| v.trim().eq_ignore_ascii_case("0x1") || v.trim() == "1")
        .unwrap_or(false);
    if enabled {
        if let Some(server) = query_windows_reg_value(reg_key, "ProxyServer") {
            let s = server.trim();
            if s.contains('=') {
                let mut http_p = None;
                let mut https_p = None;
                let mut all_p = None;
                for entry in s.split(';') {
                    if let Some((k, v)) = entry.split_once('=') {
                        match k.trim().to_ascii_lowercase().as_str() {
                            "http" => http_p = normalize_proxy_url(v, "http"),
                            "https" => https_p = normalize_proxy_url(v, "http"),
                            "socks" | "socks5" => all_p = normalize_proxy_url(v, "socks5"),
                            _ => {}
                        }
                    }
                }
                if https_p.is_none() {
                    https_p = http_p.clone();
                }
                if http_p.is_some() || https_p.is_some() || all_p.is_some() {
                    return (http_p, https_p, all_p);
                }
            } else if let Some(url) = normalize_proxy_url(s, "http") {
                return (Some(url.clone()), Some(url), None);
            }
        }
    }

    // 2. Fallback: PowerShell $PROFILE proxy assignments ($env:HTTP_PROXY / HTTPS_PROXY / ALL_PROXY)
    if let Ok(profile_dir) = std::env::var("USERPROFILE") {
        let base = PathBuf::from(profile_dir).join("Documents");
        let candidates = [
            base.join("PowerShell").join("Microsoft.PowerShell_profile.ps1"),
            base.join("WindowsPowerShell").join("Microsoft.PowerShell_profile.ps1"),
        ];
        let mut http_p = None;
        let mut https_p = None;
        let mut all_p = None;
        for path in candidates {
            let Ok(content) = std::fs::read_to_string(&path) else {
                continue;
            };
            for line in content.lines() {
                let trimmed = line.trim();
                if trimmed.is_empty() || trimmed.starts_with('#') {
                    continue;
                }
                let lower = trimmed.to_ascii_lowercase();
                if let Some((lhs, rhs)) = trimmed.split_once('=') {
                    let key = lhs.trim().to_ascii_lowercase();
                    let val = rhs.split('#').next().unwrap_or(rhs).trim();
                    if key == "$env:http_proxy" {
                        http_p = normalize_proxy_url(val, "http");
                    } else if key == "$env:https_proxy" {
                        https_p = normalize_proxy_url(val, "http");
                    } else if key == "$env:all_proxy" {
                        all_p = normalize_proxy_url(val, "http");
                    }
                } else if lower.contains("set-item") {
                    continue;
                }
            }
            if http_p.is_some() || https_p.is_some() || all_p.is_some() {
                if https_p.is_none() {
                    https_p = http_p.clone();
                }
                return (http_p, https_p, all_p);
            }
        }
    }
    (None, None, None)
}

#[cfg(target_os = "windows")]
type ProxyTuple = (Option<String>, Option<String>, Option<String>);

#[cfg(target_os = "windows")]
fn detect_windows_proxy_cached() -> ProxyTuple {
    use std::sync::{Mutex, OnceLock};
    const TTL: Duration = Duration::from_secs(30);
    static CACHE: OnceLock<Mutex<Option<(std::time::Instant, ProxyTuple)>>> = OnceLock::new();
    let lock = CACHE.get_or_init(|| Mutex::new(None));
    if let Ok(guard) = lock.lock() {
        if let Some((at, ref cached)) = *guard {
            if at.elapsed() < TTL {
                return cached.clone();
            }
        }
    }
    let detected = detect_windows_proxy();
    if let Ok(mut guard) = lock.lock() {
        *guard = Some((std::time::Instant::now(), detected.clone()));
    }
    detected
}

/// Inherit Windows system proxy or PowerShell profile proxy into child agent CLIs
/// when no explicit proxy env var is already present in the GUI process.
#[cfg(target_os = "windows")]
pub(crate) fn inject_proxy_env(cmd: &mut Command) {
    let has_any = ["HTTP_PROXY", "http_proxy", "HTTPS_PROXY", "https_proxy", "ALL_PROXY", "all_proxy"]
        .iter()
        .any(|k| std::env::var(k).map(|v| !v.trim().is_empty()).unwrap_or(false));
    let mut active_proxy = has_any;
    if !has_any {
        let (http_p, https_p, all_p) = detect_windows_proxy_cached();
        if let Some(ref p) = http_p {
            cmd.env("HTTP_PROXY", p).env("http_proxy", p);
            active_proxy = true;
        }
        if let Some(ref p) = https_p {
            cmd.env("HTTPS_PROXY", p).env("https_proxy", p);
            active_proxy = true;
        }
        if let Some(ref p) = all_p {
            cmd.env("ALL_PROXY", p).env("all_proxy", p);
            active_proxy = true;
        }
    }
    if active_proxy
        && std::env::var("NO_PROXY").map(|v| v.trim().is_empty()).unwrap_or(true)
        && std::env::var("no_proxy").map(|v| v.trim().is_empty()).unwrap_or(true)
    {
        cmd.env("NO_PROXY", "127.0.0.1,localhost,::1")
            .env("no_proxy", "127.0.0.1,localhost,::1");
    }
}

#[cfg(not(target_os = "windows"))]
pub(crate) fn inject_proxy_env(_cmd: &mut Command) {}

/// Resolve the `hc` executable: explicit config path → PATH → default install dir.
pub fn resolve_hc_path(configured: &str) -> Result<PathBuf, String> {
    resolve_hc_path_in(
        configured,
        std::env::var_os("PATH").as_deref(),
        std::env::var_os("LOCALAPPDATA").as_deref(),
    )
}

fn resolve_hc_path_in(
    configured: &str,
    path: Option<&std::ffi::OsStr>,
    local_app_data: Option<&std::ffi::OsStr>,
) -> Result<PathBuf, String> {
    let configured = configured.trim();
    if !configured.is_empty() {
        let p = PathBuf::from(configured);
        if p.is_file() {
            return Ok(p);
        }
        let with_exe = p.with_extension("exe");
        if with_exe.is_file() {
            return Ok(with_exe);
        }
        return Err(format!("配置的 hc 路径不存在: {configured}"));
    }
    if let Some(path_var) = path {
        for dir in std::env::split_paths(path_var) {
            let candidate = dir.join(if cfg!(windows) { "hc.exe" } else { "hc" });
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }
    if cfg!(windows) {
        if let Some(local) = local_app_data {
            let candidate = PathBuf::from(local)
                .join("Programs")
                .join("herdr-core")
                .join("hc.exe");
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }
    Err("未找到 hc 可执行文件（herdr-core）。请在设置中填写 hc 路径，或将 herdr-core 加入 PATH。".to_string())
}

fn json_line(value: &Value) -> String {
    let mut s = value.to_string();
    s.push('\n');
    s
}

/// One selection policy for request, heartbeat, subscription and passive reads.
/// A configured binary owns discovery; explicit socket targets never fall back
/// to another instance. The connection key also invalidates stale cached RPCs.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct HerdrTarget {
    configured: String,
    direct: Option<PathBuf>,
    explicit_socket: Option<PathBuf>,
    session: Option<String>,
}
impl HerdrTarget {
    fn current(configured: &str) -> Self {
        Self::select(configured, |key| std::env::var(key).ok())
    }
    fn select(configured: &str, get: impl Fn(&str) -> Option<String>) -> Self {
        let value = |key: &str| get(key).map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
        let configured = configured.trim().to_owned();
        let hc_session = value("HC_SESSION");
        let legacy_session = value("HERDR_SESSION");
        let session = hc_session.clone().or_else(|| legacy_session.clone());
        let explicit_socket = selected_socket(&get);
        let direct = if !configured.is_empty() {
            None
        } else if explicit_socket.is_some() {
            explicit_socket.clone()
        } else if hc_session.is_some() {
            // hc owns its native session directory and SID naming convention.
            None
        } else {
            default_herdr_socket(legacy_session.as_deref(), &value)
        };
        Self { configured, direct, explicit_socket, session }
    }
    fn configure_hc_environment(&self, cmd: &mut std::process::Command) {
        cmd.env_remove("HC_SESSION").env_remove("HC_SOCKET");
        if let Some(session) = &self.session { cmd.env("HC_SESSION", session); }
        if let Some(socket) = &self.explicit_socket { cmd.env("HC_SOCKET", socket); }
    }
    fn matches(&self, conn: &RpcConn) -> bool {
        conn.target == *self && conn.alive.load(Ordering::Acquire)
    }
}

fn selected_socket(get: impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let value = |key: &str| get(key).map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
    if let Some(path) = value("HC_SOCKET") { return Some(path.into()); }
    if value("HC_SESSION").is_some() { return None; }
    value("HERDR_SOCKET_PATH").or_else(|| value("HERDR_SOCKET")).map(PathBuf::from)
}

fn default_herdr_socket(session: Option<&str>, value: impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        let user = value("USERNAME")?;
        let session = session.unwrap_or("default");
        // Never enumerate other users' pipes by session suffix.
        Some(PathBuf::from(format!(r"\\.\pipe\herdr-core-{user}-{session}.sock")))
    }
    #[cfg(not(target_os = "windows"))]
    {
        let base = value("XDG_CONFIG_HOME").map(PathBuf::from)
            .or_else(|| value("HOME").map(|h| PathBuf::from(h).join(".config")))?;
        let dir = base.join("herdr");
        Some(match session {
            Some(session) => dir.join("sessions").join(session).join("herdr.sock"),
            None => dir.join("herdr.sock"),
        })
    }
}

fn spawn_conn(hc_path: &Path, target: &HerdrTarget) -> Result<tokio::process::Child, String> {
    let mut cmd = Command::new(hc_path);
    // Feed the same resolved environment target into hc instead of allowing
    // a fallback to silently choose a different session.
    target.configure_hc_environment(cmd.as_std_mut());
    cmd.arg("connect")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);
    hide_console(&mut cmd);
    cmd.spawn().map_err(|e| format!("启动 hc connect 失败: {e}"))
}

async fn write_and_flush(
    writer: &mut Box<dyn AsyncWrite + Unpin + Send>,
    line: &str,
) -> Result<(), String> {
    writer
        .write_all(line.as_bytes())
        .await
        .map_err(|e| format!("写入 herdr 连接失败: {e}"))?;
    writer
        .flush()
        .await
        .map_err(|e| format!("写入 herdr 连接失败: {e}"))
}

async fn open_direct(path: &Path) -> Result<HerdrIo, String> {
    #[cfg(target_os = "windows")]
    {
        use tokio::net::windows::named_pipe::ClientOptions;
        let client = ClientOptions::new()
            .open(path)
            .map_err(|e| format!("连接 herdr 命名管道失败: {e}"))?;
        let (reader, writer) = tokio::io::split(client);
        Ok(HerdrIo {
            core_id: None,
            reader: BufReader::new(Box::new(reader)),
            writer: Box::new(writer),
            child: None,
        })
    }
    #[cfg(not(target_os = "windows"))]
    {
        let stream = tokio::net::UnixStream::connect(path)
            .await
            .map_err(|e| format!("连接 herdr socket 失败: {e}"))?;
        let (reader, writer) = stream.into_split();
        Ok(HerdrIo {
            core_id: None,
            reader: BufReader::new(Box::new(reader)),
            writer: Box::new(writer),
            child: None,
        })
    }
}

async fn read_json_line(io: &mut HerdrIo, timeout_secs: u64) -> Result<Option<Value>, String> {
    let mut line = String::new();
    let read = tokio::time::timeout(
        Duration::from_secs(timeout_secs),
        io.reader.read_line(&mut line),
    )
    .await
    .map_err(|_| "herdr 响应超时".to_string())?
    .map_err(|e| format!("读取 herdr 响应失败: {e}"))?;
    if read == 0 {
        return Ok(None);
    }
    Ok(serde_json::from_str::<Value>(line.trim()).ok())
}

async fn handshake(io: &mut HerdrIo) -> Result<(), String> {
    write_and_flush(
        &mut io.writer,
        &json_line(&json!({"jsonrpc": "2.0", "id": 1, "method": "hello", "params": {"generation": 1}})),
    )
    .await?;
    let val = read_json_line(io, 10)
        .await?
        .ok_or_else(|| "herdr 连接已退出".to_string())?;
    validate_hello(&val)?;
    io.core_id = val["result"]["core"]["id"].as_str().map(str::to_owned);
    Ok(())
}

fn validate_hello(val: &Value) -> Result<(), String> {
    if val["jsonrpc"] != "2.0" || val["id"].as_u64() != Some(1)
        || val.get("method").is_some() {
        return Err("Invalid hc hello response envelope".into());
    }
    if let Some(err) = val.get("error") {
        return Err(format!("herdr hello 被拒绝: {err}"));
    }
    if val["result"]["generation"].as_u64() != Some(1) {
        return Err("Missing or incompatible hc protocol generation".into());
    }
    Ok(())
}

/// Direct connection only: safe for passive status observation.
async fn connect_direct_target(target: &HerdrTarget) -> Result<HerdrIo, String> {
    let path = target.direct.as_ref().ok_or("Herdr 目标需要 hc，当前没有可复用连接")?;
    let mut io = open_direct(path).await?;
    handshake(&mut io).await?;
    Ok(io)
}

async fn connect_herdr(target: &HerdrTarget) -> Result<HerdrIo, String> {
    let mut direct_err = None;
    if target.direct.is_some() {
        match connect_direct_target(target).await {
            Ok(io) => return Ok(io),
            Err(err) if target.explicit_socket.is_some() => return Err(err),
            Err(err) => direct_err = Some(err),
        }
    }
    let fallback = async {
        let hc_path = resolve_hc_path(&target.configured)?;
        connect_stdio(&hc_path, target).await
    }.await;
    fallback.map_err(|err| match direct_err {
        Some(direct) => format!("{direct}；hc connect: {err}"),
        None => err,
    })
}

async fn connect_stdio(hc_path: &Path, target: &HerdrTarget) -> Result<HerdrIo, String> {
    let mut child = spawn_conn(hc_path, target)?;
    let stdin = child
        .stdin
        .take()
        .ok_or_else(|| "hc connect 无标准输入".to_string())?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "hc connect 无标准输出".to_string())?;
    let mut io = HerdrIo {
        core_id: None,
        reader: BufReader::new(Box::new(stdout)),
        writer: Box::new(stdin),
        child: Some(child),
    };
    handshake(&mut io).await?;
    Ok(io)
}

async fn spawn_events_conn(target: &HerdrTarget) -> Result<HerdrIo, String> {
    let io = connect_herdr(target).await?;
    subscribe_events(io, Duration::from_secs(10)).await
}

// The caller matches numeric IDs before handing a reply to this decoder.
fn rpc_result(mut reply: Value) -> Result<Value, String> {
    if reply["jsonrpc"] != "2.0" || reply.get("method").is_some()
        || reply.get("result").is_some() == reply.get("error").is_some()
    {
        return Err("herdr RPC 响应格式无效".into());
    }
    if let Some(err) = reply.get("error") {
        let msg = err["message"].as_str().unwrap_or("herdr 请求被拒绝");
        let hint = err["data"]["hint"].as_str().unwrap_or("");
        return Err(if hint.is_empty() {
            msg.to_string()
        } else {
            format!("{msg} ({hint})")
        });
    }
    // An explicit null is valid for ordinary calls. A missing result is not.
    Ok(reply["result"].take())
}

async fn subscribe_events(mut io: HerdrIo, deadline: Duration) -> Result<HerdrIo, String> {
    // One budget covers flushing the request and all reads, including unrelated events.
    tokio::time::timeout(deadline, async {
        write_and_flush(
            &mut io.writer,
            &json_line(&json!({"jsonrpc": "2.0", "id": 2, "method": "events.subscribe", "params": {}})),
        )
        .await?;
        loop {
            let val = read_json_line(&mut io, 10)
                .await?
                .ok_or_else(|| "herdr 连接已退出".to_string())?;
            if val["id"].as_u64() != Some(2) {
                continue;
            }
            let snapshot = rpc_result(val)
                .map_err(|err| format!("herdr events.subscribe 失败: {err}"))?;
            if snapshot["seq"].as_u64().is_none() || !snapshot["terminals"].is_array() {
                return Err("herdr events.subscribe 快照无效".to_string());
            }
            return Ok(io);
        }
    })
    .await
    .map_err(|_| "herdr events.subscribe 超时".to_string())?
}

impl HerdClient {
    async fn call(
        &self,
        conn: &RpcConn,
        method: &str,
        params: Value,
        timeout: impl Into<Option<Duration>>,
    ) -> Result<Value, String> {
        self.call_with_policy(conn, method, params, timeout, true).await
    }

    async fn call_with_policy(
        &self, conn: &RpcConn, method: &str, params: Value,
        timeout: impl Into<Option<Duration>>, retire_on_timeout: bool,
    ) -> Result<Value, String> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        conn.pending
            .lock()
            .expect("pending map poisoned")
            .insert(id, tx);
        // Cancellation (including an outer passive-read deadline) must also
        // drop the outstanding sender, without poisoning a shared connection.
        struct PendingRead(PendingMap, u64);
        impl Drop for PendingRead {
            fn drop(&mut self) {
                if let Ok(mut pending) = self.0.lock() { pending.remove(&self.1); }
            }
        }
        let _pending = PendingRead(conn.pending.clone(), id);
        let line = json_line(&json!({
            "jsonrpc": "2.0", "id": id, "method": method, "params": params
        }));
        if !conn.alive.load(Ordering::Acquire) || conn.tx.send(line).is_err() {
            conn.alive.store(false, Ordering::Release);
            conn.pending.lock().expect("pending map poisoned").remove(&id);
            return Err("herdr 连接已关闭".to_string());
        }
        let Some(timeout) = timeout.into() else {
            return rx.await.map_err(|_| "herdr 连接已断开".to_string())?;
        };
        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err("herdr 连接已断开".to_string()),
            Err(_) => {
                conn.pending.lock().expect("pending map poisoned").remove(&id);
                // A stalled transport may never reach EOF. Retire it for new calls
                // without replaying commands or cancelling other in-flight callers.
                if retire_on_timeout { conn.alive.store(false, Ordering::Release); }
                Err(format!("herdr 请求超时 ({method})"))
            }
        }
    }

    fn start_rpc(io: HerdrIo, target: HerdrTarget) -> RpcConn {
        let HerdrIo { core_id, reader, mut writer, child } = io;
        let (tx, mut rx) = mpsc::unbounded_channel::<String>();
        let conn = RpcConn {
            core_id,
            target,
            tx,
            alive: Arc::new(AtomicBool::new(true)),
            pending: Arc::new(StdMutex::new(HashMap::new())),
        };
        let pending = Arc::clone(&conn.pending);
        let alive = Arc::clone(&conn.alive);
        tokio::spawn(async move {
            let _child = child;
            let write = async {
                while let Some(line) = rx.recv().await {
                    if write_and_flush(&mut writer, &line).await.is_err() {
                        break;
                    }
                }
            };
            let read = async {
                let mut lines = reader.lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    let Ok(val) = serde_json::from_str::<Value>(&line) else {
                        continue;
                    };
                    let Some(id) = val.get("id").and_then(Value::as_u64) else {
                        continue; // rpc conn never subscribes; ignore notifications
                    };
                    let Some(sender) = pending.lock().expect("pending map poisoned").remove(&id)
                    else {
                        continue;
                    };
                    let _ = sender.send(rpc_result(val));
                }
            };
            // Either half closing invalidates only this connection's pending calls.
            tokio::select! {
                _ = read => {},
                _ = write => {},
            }
            alive.store(false, Ordering::Release);
            for (_, sender) in pending.lock().expect("pending map poisoned").drain() {
                let _ = sender.send(Err("herdr 连接已断开".to_string()));
            }
        });
        conn
    }

    async fn request(
        &self,
        configured: &str,
        method: &str,
        params: Value,
        timeout: impl Into<Option<Duration>>,
    ) -> Result<Value, String> {
        #[cfg(test)]
        if let Some(tx) = &self.fixture {
            assert_eq!(method, "machine.exec");
            let (reply, rx) = oneshot::channel();
            tx.send((params, reply)).expect("fixture worker");
            return rx.await.map_err(|_| "fixture disconnected".into());
        }
        let target = HerdrTarget::current(configured);
        let conn = self.connection(&target, method, &params).await?;
        self.call(&conn, method, params, timeout).await
    }

    async fn connection(&self, target: &HerdrTarget, method: &str, params: &Value) -> Result<RpcConn, String> {
        let dedicated = matches!(method, "machine.exec" | "terminal.wait")
            || (method == "terminal.send" && params["wait"] == true);
        let conn = if dedicated {
            Self::start_rpc(connect_herdr(&target).await?, target.clone())
        } else {
            let slot = if method == "server.status" { &self.heartbeat } else { &self.rpc };
            let mut guard = slot.lock().await;
            if !guard.as_ref().is_some_and(|c| target.matches(c)) {
                *guard = None;
                *guard = Some(Self::start_rpc(connect_herdr(&target).await?, target.clone()));
            }
            guard.as_ref().expect("connected above").clone()
        };
        Ok(conn)
    }

    /// Passive reads first reuse a live connection with the same selection
    /// key (including heartbeat), then try only that target's direct socket.
    /// They never spawn hc, invalidate a shared RPC, or guess another target.
    async fn passive_terminal_list(&self, target: &HerdrTarget) -> Result<Vec<Value>, String> {
        let rpc = self.rpc.lock().await.as_ref().filter(|c| target.matches(c)).cloned();
        let cached = match rpc {
            Some(conn) => Some(conn),
            None => self.heartbeat.lock().await.as_ref().filter(|c| target.matches(c)).cloned(),
        };
        let conn = match cached {
            Some(conn) => conn,
            None => Self::start_rpc(connect_direct_target(target).await?, target.clone()),
        };
        let result = self.call_with_policy(
            &conn, "terminal.list", json!({"all":true}), Duration::from_secs(3), false
        ).await?;
        result["terminals"].as_array().cloned().ok_or("Herdr 终端列表格式无效".into())
    }

    /// Start the auto-reconnecting events bridge once.
    pub async fn ensure_events_loop(&self, app: AppHandle) {
        let mut guard = self.events_task.lock().await;
        if guard.as_ref().is_some_and(|h| !h.is_finished()) {
            return;
        }
        *guard = Some(tokio::spawn(events_loop(app)));
    }

    /// A saved target change also stops stale terminal watches immediately.
    /// In-flight calls retain their connection; new calls must match the new key.
    pub async fn connection_changed(&self, app: AppHandle) {
        self.stop_watch(None).await;
        self.heartbeat.lock().await.take();
        self.rpc.lock().await.take();
        let mut events = self.events_task.lock().await;
        if let Some(previous) = events.take() {
            previous.abort();
            *events = Some(tokio::spawn(events_loop(app)));
        }
    }

    async fn stop_watch(&self, expected: Option<&str>) {
        let mut guard = self.watch.lock().await;
        if expected.is_some_and(|id| guard.as_ref().is_none_or(|watch| watch.id != id)) {
            return;
        }
        if let Some(handle) = guard.take() {
            handle.join.abort();
        }
    }

    async fn start_watch(&self, app: AppHandle, terminal: String, instance_id: String, id: String) {
        let mut guard = self.watch.lock().await;
        if let Some(previous) = guard.take() {
            previous.join.abort();
        }
        let join = tokio::spawn(watch_loop(app, terminal, instance_id, id.clone()));
        *guard = Some(WatchHandle { id, join });
    }
}

async fn events_loop(app: AppHandle) {
    loop {
        let state = app.state::<AppState>();
        let configured = state.config.read().await.herdr_hc_path.clone();
        let target = HerdrTarget::current(&configured);
        match spawn_events_conn(&target).await {
                Err(err) => {
                    let _ = app.emit(
                        "herdr-status",
                        json!({"online": false, "error": err}),
                    );
                }
                Ok(io) => {
                    let HerdrIo {
                        reader,
                        writer,
                        child,
                        ..
                    } = io;
                    let _keep = (writer, child);
                    let _ = app.emit("herdr-status", json!({"online": true, "error": null}));
                    let mut lines = reader.lines();
                    loop {
                        // Re-read the configured selection even when no events
                        // arrive; do not continue reporting an old server.
                        let line = tokio::select! {
                            result = lines.next_line() => match result { Ok(Some(line)) => line, _ => break },
                            _ = tokio::time::sleep(Duration::from_millis(800)) => {
                                let current = state.config.read().await.herdr_hc_path.clone();
                                if HerdrTarget::current(&current) != target { break; }
                                continue;
                            }
                        };
                        let current = state.config.read().await.herdr_hc_path.clone();
                        if HerdrTarget::current(&current) != target { break; }
                        let Ok(val) = serde_json::from_str::<Value>(&line) else {
                            continue;
                        };
                        let Some(method) = val.get("method").and_then(Value::as_str) else {
                            continue;
                        };
                        if method != "event" {
                            continue; // heartbeat / missed handled via snapshot refresh
                        }
                        let params = val.get("params").cloned().unwrap_or(Value::Null);
                        // Events identify a routing address only. Never append their
                        // unverified payload to a possibly recycled terminal's log.
                        let _ = app.emit("herdr-event", params);
                    }
                    let _ = app.emit(
                        "herdr-status",
                        json!({"online": false, "error": "herdr 事件连接已断开"}),
                    );
                }
        }
        tokio::time::sleep(Duration::from_millis(EVENTS_RETRY_MS)).await;
    }
}

async fn watch_loop(app: AppHandle, terminal: String, instance_id: String, watch_id: String) {
    let state = app.state::<AppState>();
    let emit = |kind: &str, content: String| {
        let _ = app.emit("herdr-log", HerdrLogEvent {
            session_id: terminal.clone(),
            seq: None,
            kind: kind.to_owned(),
            content,
            timestamp_ms: now_ms(),
            raw: Some(json!({"instance_id":instance_id,"watch_id":watch_id})),
        });
    };
    let mut last: Option<String> = None;
    let mut disconnected = false;
    let mut last_status = None;
    loop {
        let result = terminal::screen(&state, &terminal, &instance_id, WATCH_READ_LINES).await;
        let (term, text) = match result {
            Ok(out) => out,
            Err(err) => {
                if !disconnected {
                    emit("disconnected", format!("终端监视重连中：{err}"));
                }
                disconnected = true;
                tokio::time::sleep(Duration::from_millis(EVENTS_RETRY_MS)).await;
                continue;
            }
        };
        if last.is_none() || disconnected {
            emit("connected", format!("已连接 herdr 终端 {terminal}"));
        }
        // The first screen on a new subscription or after a gap is the
        // recovery snapshot. Only append deltas for a true extension.
        if let Some(prev) = last.as_deref().filter(|_| !disconnected) {
            if text.starts_with(prev) {
                let delta = diff_suffix(prev, &text);
                if !delta.is_empty() { emit("assistant", delta); }
            } else {
                emit("screen", text.clone());
            }
        } else {
            emit("screen", text.clone());
        }
        let status = session_from_terminal(&term).status;
        if last_status.as_ref() != Some(&status) {
            if last_status.is_some() { emit("status", status.clone()); }
            last_status = Some(status);
        }
        if term["state"] == "finished" { break; }
        disconnected = false;
        last = Some(text);
        tokio::time::sleep(Duration::from_millis(WATCH_INTERVAL_MS)).await;
    }
}

/// Returns the new tail of `next` relative to `prev`; empty when nothing new.
pub fn diff_suffix(prev: &str, next: &str) -> String {
    if next == prev {
        return String::new();
    }
    if next.len() > prev.len() && next.starts_with(prev) {
        return next[prev.len()..].to_string();
    }
    if prev.len() > next.len() && prev.starts_with(next) {
        return String::new(); // screen shrank (redraw in progress)
    }
    // Screens can be redrawn; emit only the changed tail.
    let common = prev
        .chars()
        .zip(next.chars())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.to_string())
        .collect::<String>();
    let common_len = common.len();
    let tail = &next[common_len..];
    // Avoid re-emitting an unchanged screen when only the tail shrank.
    if prev[common_len..].contains(tail) && !tail.is_empty() && prev[common_len..].len() >= tail.len() {
        // Ambiguous redraw; report the whole tail so the pane stays close to truth.
        return tail.to_string();
    }
    tail.to_string()
}

pub fn validate_terminal_id(terminal: &str) -> Result<&str, String> {
    let trimmed = terminal.trim();
    if trimmed.is_empty() {
        return Err("终端标识不能为空".to_string());
    }
    if trimmed.len() > 64
        || trimmed
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || matches!(c, '"' | '\'' | '\\' | ';' | '|' | '$' | '`'))
    {
        return Err("终端标识包含非法字符".to_string());
    }
    Ok(trimmed)
}

/// Canonical agent key: `custom:omp` → `omp`, `Antigravity` → `antigravity`.
pub use super::agents::normalize_agent_key;


/// A Herdr machine can use different path separators from the desktop.
/// Only remove executable suffixes, so e.g. "codex.backup" stays distinct.
pub(crate) fn terminal_program_stem(raw: &str) -> &str {
    let name = raw.trim().rsplit(['/', '\\']).next().unwrap_or_default();
    if let Some((stem, ext)) = name.rsplit_once('.') {
        if !stem.is_empty() && ["exe", "cmd", "bat", "ps1", "com"]
            .iter()
            .any(|suffix| ext.eq_ignore_ascii_case(suffix))
        {
            return stem;
        }
    }
    name
}

fn terminal_program(term: &Value) -> String {
    term["template"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| term["argv"][0].as_str())
        .map(|raw| terminal_program_stem(raw).to_lowercase())
        .unwrap_or_default()
}

/// Does a terminal's program (template or argv[0] stem) belong to `agent_type`?
pub fn agent_matches_terminal(term: &Value, agent_type: &str) -> bool {
    let program = terminal_program(term);
    if !program.is_empty() && super::agents::agent_matches_terminal(&program, agent_type) {
        return true;
    }
    // Terminals launched by the panel carry an `agent` label.
    term["labels"]["agent"].as_str().map(normalize_agent_key).is_some_and(|label| {
        label == normalize_agent_key(agent_type)
    })
}


/// Launch argv for an agent type; known agents get a model flag when set.

fn format_created_ms(ms: u64) -> String {
    // Local "MM-DD HH:MM" without pulling chrono in.
    let secs = ms / 1000;
    // Days since epoch → y/m/d via civil algorithm (Howard Hinnant).
    let days = (secs / 86_400) as i64;
    let rem = (secs % 86_400) as i64;
    let (h, mi) = (rem / 3600, (rem % 3600) / 60);
    let z = days + 719_468;
    let _era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    format!("{:02}-{:02} {:02}:{:02}", m, d, h, mi)
}

pub fn session_from_terminal(term: &Value) -> HerdrSession {
    let address = term["address"].as_str().unwrap_or("t0").to_string();
    let state = term["state"].as_str().unwrap_or("finished");
    let program = {
        let p = terminal_program(term);
        if p.is_empty() {
            "shell".to_string()
        } else {
            p
        }
    };
    let agent = normalize_agent_key(&program);
    let title = ["name", "title"]
        .iter()
        .find_map(|k| term[*k].as_str().map(str::to_string).filter(|s| !s.trim().is_empty()))
        .unwrap_or_else(|| program.clone());
    let status = if state == "finished" {
        let reason = term["reason"].as_str().unwrap_or("exited");
        format!("finished ({reason})")
    } else {
        match term["status"]["state"].as_str() {
            Some(word) if !word.is_empty() => word.to_string(),
            _ => "live".to_string(),
        }
    };
    let labels = term["labels"].clone();
    let model = labels["model"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let created_ms = term["created_ms"].as_u64().unwrap_or_else(now_ms);
    HerdrSession {
        id: address,
        instance_id: None,
        exit_code: (state == "finished").then(|| term["exit_code"].as_i64()
            .or_else(|| term["exitCode"].as_i64())).flatten(),
        title,
        agent,
        model,
        status,
        project: term["cwd"].as_str().unwrap_or("-").to_string(),
        is_live: state == "live",
        updated_at: Some(format_created_ms(created_ms)),
        labels,
        raw: term.clone(),
    }
}


pub(super) async fn herdr_request(
    state: &AppState,
    method: &str,
    params: Value,
    timeout: impl Into<Option<Duration>>,
) -> Result<Value, String> {
    let configured = state.config.read().await.herdr_hc_path.clone();
    state.herdr.request(&configured, method, params, timeout).await
}

/// Status inspection must never start a daemon, helper, or Agent. Reuse the
/// current RPC connection or connect directly to an already listening core.
/// Includes internal ACP relays solely for identity checks, not UI exposure.
pub(crate) async fn live_status_terminal_facts(state: &AppState) -> Result<Vec<Value>, String> {
    async fn read(state: &AppState) -> Result<Vec<Value>, String> {
        #[cfg(test)]
        if let Some(tx) = &state.herdr.fixture {
            let (reply, rx) = oneshot::channel();
            tx.send((json!({"method":"terminal.list","all":true}), reply)).map_err(|_| "fixture gone")?;
            let result = rx.await.map_err(|_| "fixture disconnected")?;
            return result["terminals"].as_array().cloned().ok_or("invalid terminal list".into());
        }
        let configured = state.config.read().await.herdr_hc_path.clone();
        state.herdr.passive_terminal_list(&HerdrTarget::current(&configured)).await
    }
    tokio::time::timeout(Duration::from_secs(5), read(state)).await
        .map_err(|_| "Herdr 状态查询超时".to_string())?
}


/// Start a terminal for an agent; returns its address.
pub(crate) async fn run_agent_terminal(
    state: &AppState,
    agent_type: &str,
    working_dir: Option<&str>,
    model: Option<&str>,
) -> Result<String, String> {
    if super::aureole_agent::is_native(agent_type) {
        return Err("Aureole 是应用内代理，请通过新建对话使用，不启动终端".into());
    }

    let custom_cmd = {
        let cfg = state.config.read().await;
        let custom = custom_agent_command(&cfg, agent_type);
        check_agent_dispatch_allowed(&cfg, agent_type, custom.is_some())?;
        custom
    };
    let key = normalize_agent_key(agent_type);
    let mut argv = match custom_cmd {
        Some(cmd) => vec![cmd],
        None => {
            let adapter = super::agents::adapter_for(agent_type);
            let cfg = state.config.read().await.plugins.agent_config(adapter.key());
            adapter.terminal_launch_with_config(model, &cfg)?
        },
    };
    if argv.is_empty() {
        argv.push(key.clone());
    }
    let mut params = json!({
        "argv": argv,
        "keep": true,
        "labels": {"panel": "hub", "agent": key},
    });
    if let Some(dir) = working_dir.map(str::trim).filter(|s| !s.is_empty()) {
        params["cwd"] = json!(dir);
    }
    let res = herdr_request(state, "terminal.run", params, Duration::from_secs(20)).await?;
    res["address"]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| format!("herdr terminal.run 未返回终端地址: {res}"))
}



// ------------------------------------------------- structured agent turns --

/// One panel-owned agent chat session (one logical conversation per project dir).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AgentChatSession {
    pub id: String,
    pub agent: String,
    pub cwd: String,
    /// pi session-id / codex session id / agy conversation id; stable across turns.
    pub agent_session_id: Option<String>,
    /// Pre-binding versions could create a second native file on "continue".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prior_session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transport: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub registry_id: Option<String>,
    pub model: Option<String>,
    pub thinking: Option<String>,
    pub title: String,
    pub created_ms: u64,
    pub updated_ms: u64,
}

/// Result of one agent turn (structured when the agent supports it).
#[derive(Debug, Clone, Default, Serialize)]
pub struct AgentTurnResult {
    pub reply: String,
    pub actual_model: Option<String>,
    pub actual_thinking: Option<String>,
    pub cost_usd: Option<f64>,
    pub turn_usage: Value,
    pub tools: Vec<Value>,
    pub thinking_text: String,
    pub agent_session_id: Option<String>,
    pub mode: String,
}

fn block_text(block: &Value) -> String {
    match block {
        Value::String(s) => s.clone(),
        Value::Array(parts) => parts
            .iter()
            .filter_map(|p| {
                if p["type"].as_str() == Some("text") {
                    p["text"].as_str().map(str::to_string)
                } else {
                    None
                }
            })
            .collect::<Vec<_>>()
            .join(""),
        Value::Object(_) => block["text"].as_str().map(str::to_string).unwrap_or_default(),
        _ => String::new(),
    }
}

/// Parse `pi -p --mode json` stdout: one JSON event per line.
pub fn parse_pi_json_output(stdout: &str) -> AgentTurnResult {
    super::agents::pi::parse_json_output(stdout)
}

/// Model/thinking flag conventions per agent.

/// Non-interactive argv per agent. The prompt is always the last argument;
/// herdr `machine.exec` runs argv without a shell, so no quoting hazards.
/// `pi_entry` is the resolved node entry of pi (npm ships a .cmd shim that
/// CreateProcess cannot run directly).

/// Resolve pi's node entry (`%APPDATA%\npm\node_modules\...cli.js`). The npm
/// `pi` shim is a .cmd file, which machine.exec's raw spawn cannot execute.
fn pi_cli_entry() -> Option<String> {
    super::agents::pi::cli_entry().map(|p| p.to_string_lossy().into_owned())
}

/// Use the same native entry points as direct chat, including npm installs.
/// The process cwd and Codex's explicit project root must agree on resume.
pub(super) fn prepare_project_argv(
    agent: &str, cli: &str, cwd: &str, argv: &mut Vec<String>,
) -> Result<(), String> {
    if !matches!(agent, "codex" | "claude") {
        return Ok(());
    }
    let cwd = cwd.trim();
    if !cwd.is_empty() {
        if !Path::new(cwd).is_absolute() || !Path::new(cwd).is_dir() {
            return Err(format!("项目目录不可用，请重新选择项目：{cwd}"));
        }
        if agent == "codex" && argv.get(1).is_some_and(|a| a == "exec") {
            argv.splice(2..2, ["--cd".into(), cwd.into()]);
        }
    }
    let cmd = super::approvals::native_command_with_path(agent, Some(cli))?;
    let cmd = cmd.as_std();
    let launch = std::iter::once(cmd.get_program()).chain(cmd.get_args())
        .map(|s| s.to_string_lossy().into_owned());
    argv.splice(0..1, launch);
    Ok(())
}

/// Keep bounded one-shot callers unchanged; collaboration uses real pipe
/// activity, never a whole-turn wall clock.
#[derive(Clone, Copy)]
pub(crate) enum TurnLimit {
    Background,
    Collaboration,
}

pub(crate) async fn collaboration_command(
    _state: &AppState,
    argv: &[String],
    agent: &str,
    cwd: Option<&str>,
    plugin_cfg: &crate::plugins::agents::AgentPluginConfig,
) -> Result<(String, String, i64), String> {
    #[cfg(test)]
    if let Some(tx) = &_state.herdr.fixture {
        let (reply, rx) = oneshot::channel();
        tx.send((json!({"argv":argv,"cwd":cwd}), reply)).map_err(|_| "fixture disconnected")?;
        let result = rx.await.map_err(|_| "fixture disconnected")?;
        if result["timed_out"] == true { return Err("Agent 无输出超时，未自动重试".into()); }
        return Ok((
            String::from_utf8_lossy(&base64_decode(result["stdout"].as_str().unwrap_or_default())).into_owned(),
            String::from_utf8_lossy(&base64_decode(result["stderr"].as_str().unwrap_or_default())).into_owned(),
            result["exit_code"].as_i64().unwrap_or(-1),
        ));
    }
    let cmd = local_agent_command(argv, agent, cwd, plugin_cfg)?;
    let out = long_turn::run(cmd).await?;
    Ok((out.stdout, out.stderr, out.exit))
}

fn local_agent_command(
    argv: &[String],
    agent: &str,
    cwd: Option<&str>,
    plugin_cfg: &crate::plugins::agents::AgentPluginConfig,
) -> Result<Command, String> {
    let configured_cli = {
        let trimmed = plugin_cfg.cli_path.trim();
        (!trimmed.is_empty()).then_some(trimmed)
    };
    let (executable, prefix) = if agent == "omp" {
        crate::commands::agents::omp::resolve_launch(configured_cli)
    } else {
        (PathBuf::from(argv.first().ok_or("Agent 缺少启动命令")?), Vec::new())
    };
    let mut cmd = Command::new(executable);
    cmd.args(&prefix).args(&argv[1..]);
    if let Some(dir) = cwd.map(str::trim).filter(|s| !s.is_empty()) { cmd.current_dir(dir); }
    cmd.stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    hide_console(&mut cmd);
    inject_widened_path(&mut cmd);
    inject_proxy_env(&mut cmd);
    Ok(cmd)
}

pub(crate) fn custom_agent_command_for(cfg: &crate::HubConfig, agent: &str) -> Option<String> {
    custom_agent_command(cfg, agent)
}

pub(crate) fn check_agent_dispatch_allowed_for(
    cfg: &crate::HubConfig,
    agent: &str,
    is_custom: bool,
) -> Result<(), String> {
    check_agent_dispatch_allowed(cfg, agent, is_custom)
}

/// Run one agent turn through the unified `agent_engine`.
pub(crate) async fn agent_turn(
    state: &AppState,
    agent: &str,
    cwd: Option<&str>,
    agent_session_id: Option<&str>,
    model: Option<&str>,
    thinking: Option<&str>,
    ephemeral: bool,
    prompt: &str,
    limit: TurnLimit,
    subagent_ext_path: Option<&PathBuf>,
) -> Result<AgentTurnResult, String> {
    super::agent_engine::invoke_headless(
        state,
        super::agent_engine::HeadlessInvokeRequest {
            caller: match limit {
                TurnLimit::Collaboration => "swarm",
                TurnLimit::Background => "background",
            },
            agent,
            cwd,
            agent_session_id,
            model,
            thinking,
            permission_mode: None,
            ephemeral,
            prompt,
            limit,
            subagent_ext_path,
            hypernova_worker:None,
        },
    )
    .await
}

/// Execute a built-in or legacy custom CLI headless turn after `agent_engine::prepare_turn_context`.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn run_prepared_headless_turn(
    state: &AppState,
    agent: &str,
    cwd: Option<&str>,
    agent_session_id: Option<&str>,
    model: Option<&str>,
    thinking: Option<&str>,
    ephemeral: bool,
    prompt: &str,
    limit: TurnLimit,
    subagent_ext_path: Option<&PathBuf>,
    prepared: super::agent_engine::PreparedTurnContext,
) -> Result<AgentTurnResult, String> {
    if prepared.custom_cmd.is_none() {
        if let Some(turn) = super::agents::adapter_for(agent).headless_turn(
            state, cwd, agent_session_id, model, thinking, ephemeral, prompt, &prepared,
        ) {
            return turn.await;
        }
    }
    let custom_cmd = prepared.custom_cmd;
    let plugin_cfg = prepared.plugin_cfg;
    let iris_prompt = prepared.system_prompt;
    let memory_block = prepared.memory_block;
    let effective_prompt =
        crate::plugins::mirage::prepend_prompt_memory(prompt.trim(), memory_block.as_deref());
    let spec = super::agents::TurnSpec {
        agent_session_id,
        model,
        thinking,
        ephemeral,
        prompt: &effective_prompt,
    };
    let pi_entry = if !plugin_cfg.cli_path.trim().is_empty()
        && Path::new(plugin_cfg.cli_path.trim()).is_file()
        && normalize_agent_key(agent) == "pi"
    {
        Some(plugin_cfg.cli_path.trim().to_string())
    } else {
        pi_cli_entry()
    };
    let custom = custom_cmd.is_some();
    let combined_sys = iris_prompt;
    let argv = match custom_cmd {
        Some(cmd) => vec![cmd, effective_prompt.clone()],
        None => super::agents::turn_argv_for_with_options(
            agent,
            &spec,
            pi_entry.as_deref(),
            subagent_ext_path.map(std::path::Path::new),
            &plugin_cfg,
            combined_sys.as_deref(),
        )?,
    };
    // npm's Windows .cmd shims cannot be passed to raw machine.exec.
    // Resolve the executable directly, never interpolate a prompt into cmd.exe.
    #[cfg(windows)]
    let argv = {
        let mut argv = argv;
        if !custom && matches!(agent, "claude" | "dsh") {
            if let Some(bin) = find_agent_executable_with_plugin(agent, &plugin_cfg)
                .filter(|p| p.ends_with(".cmd"))
            {
                let modules = Path::new(&bin).parent().unwrap_or(Path::new(".")).join("node_modules");
                let claude = modules.join("@anthropic-ai/claude-code/bin/claude.exe");
                let dsh = modules.join("@deepseek-ai/dsh/lib/bin.js");
                if agent == "claude" && claude.is_file() {
                    argv[0] = claude.to_string_lossy().into_owned();
                } else if agent == "dsh" && dsh.is_file() {
                    argv[0] = "node".to_string();
                    argv.insert(1, dsh.to_string_lossy().into_owned());
                }
            } else if !plugin_cfg.cli_path.trim().is_empty()
                && Path::new(plugin_cfg.cli_path.trim()).is_file()
            {
                argv[0] = plugin_cfg.cli_path.trim().to_string();
            }
        } else if !custom && !plugin_cfg.cli_path.trim().is_empty()
            && Path::new(plugin_cfg.cli_path.trim()).is_file()
            && normalize_agent_key(agent) != "pi"
        {
            argv[0] = plugin_cfg.cli_path.trim().to_string();
        }
        argv
    };
    let mut argv = argv;
    let canonical = normalize_agent_key(agent);
    let native_project = !custom && matches!(canonical.as_str(), "claude" | "codex");
    if native_project {
        prepare_project_argv(&canonical, &plugin_cfg.cli_path, cwd.unwrap_or_default(), &mut argv)?;
    }
    let bridge = state.mcp.as_deref().filter(|_| !custom);
    #[cfg(test)]
    let use_fixture = state.herdr.fixture.is_some();
    #[cfg(not(test))]
    let use_fixture = false;
    let (stdout, stderr, exit, timed_out) =
        if !use_fixture && (native_project || bridge.is_some() || matches!(limit, TurnLimit::Collaboration)) {
            let bridge_session_id = agent_session_id.map(str::trim).unwrap_or("");
            let mut _mcp_cfg = None;
            let canonical = normalize_agent_key(agent);
            if let Some(bridge) = bridge.filter(|_| canonical == "codex") {
                let extra = bridge.codex_mcp_args(bridge_session_id);
                let insert_at = argv
                    .iter()
                    .position(|a| a == "--")
                    .unwrap_or_else(|| argv.len().saturating_sub(1));
                argv.splice(insert_at..insert_at, extra);
            } else if let Some(bridge) = bridge.filter(|_| canonical == "claude") {
                let cfg_guard = bridge.write_claude_mcp_config(bridge_session_id)?;
                let extra = crate::plugins::agents::claude::mcp_args(cfg_guard.path());
                let insert_at = argv.len().saturating_sub(1);
                argv.splice(insert_at..insert_at, extra);
                _mcp_cfg = Some(cfg_guard);
            }
            let mut cmd = local_agent_command(&argv, if custom { "custom" } else { &canonical }, cwd, &plugin_cfg)?;
            if let Some(bridge) = bridge { bridge.apply_env(&mut cmd, bridge_session_id); }
            let out = long_turn::run(cmd).await?;
            (out.stdout, out.stderr, out.exit, false)
        } else {
            let mut params = json!({ "argv": argv });
            if let Some(dir) = cwd.map(str::trim).filter(|s| !s.is_empty()) {
                params["cwd"] = json!(dir);
            }
            let res = herdr_request(
                state,
                "machine.exec",
                params,
                None,
            )
            .await?;
            let stdout = String::from_utf8_lossy(
                &base64_decode(res["stdout"].as_str().unwrap_or_default()),
            )
            .into_owned();
            let stderr = String::from_utf8_lossy(
                &base64_decode(res["stderr"].as_str().unwrap_or_default()),
            )
            .into_owned();
            let exit = res["exit_code"]
                .as_i64()
                .or_else(|| res["exitCode"].as_i64())
                .unwrap_or(0);
            (stdout, stderr, exit, res["timed_out"] == true)
        };
    if !custom && agent == "dsh" && stdout.lines().filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .any(|ev| ev["type"] == "final" && ev["reason"]["error"].is_object()) {
        return Err("DSH 未完成回复，请检查本机配置与额度".into());
    }
    let mut result = if custom {
        AgentTurnResult { reply: stdout.trim().to_string(), mode: "text".into(), ..Default::default() }
    } else {
        super::agents::adapter_for(agent).parse_turn_output(&stdout, agent_session_id, &AgentTurnResult::default())
    };
    let structured_error = stdout.lines().rev().find_map(|line| {
        let ev = serde_json::from_str::<Value>(line).ok()?;
        match ev["type"].as_str()? {
            "turn.failed" => ev["error"]["message"].as_str(),
            "error" => ev["message"].as_str(),
            "message_end" => ev["message"]["errorMessage"].as_str(),
            _ => None,
        }.map(str::to_owned)
    });
    // Only a confirmed clean exit without a reported failure may be nudged.
    if exit != 0 || timed_out || (matches!(limit, TurnLimit::Collaboration) && structured_error.is_some())
        || (result.reply.trim().is_empty() && !matches!(limit, TurnLimit::Collaboration)) {
        let diagnostic = structured_error
            .or_else(|| stderr.lines().rev().find(|l| !l.trim().is_empty()).map(str::to_owned))
            .unwrap_or_else(|| {
                if timed_out {
                    "Agent 无输出超时，未自动重试".into()
                } else if exit != 0 {
                    format!("进程退出码 {exit}")
                } else {
                    "请检查模型和连接，或稍后重试".into()
                }
            });
        return Err(format!("{agent} 未完成回复。{}", diagnostic.chars().take(400).collect::<String>()));
    }
    if result.agent_session_id.is_none() {
        result.agent_session_id = agent_session_id.map(str::to_string);
    }
    if !custom {
        crate::agent_hooks::commit_session_turn_context(
            result.agent_session_id.as_deref().unwrap_or(""),
            memory_block.as_deref(),
        );
    }
    Ok(result)
}

fn base64_decode(s: &str) -> Vec<u8> {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD
        .decode(s.trim())
        .unwrap_or_default()
}

// ------------------------------------------------------------ chat registry --

pub(crate) fn load_agent_sessions(path: &PathBuf) -> Vec<AgentChatSession> {
    let mut sessions: Vec<AgentChatSession> = std::fs::read_to_string(path)
        .ok()
        .and_then(|content| serde_json::from_str(&content).ok())
        .unwrap_or_default();
    super::transcripts::recover_pending_codex(&mut sessions);
    sessions
}

pub(crate) fn persist_agent_sessions(path: &PathBuf, sessions: &[AgentChatSession]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("创建会话目录失败: {e}"))?;
    }
    let json = serde_json::to_string_pretty(sessions).map_err(|e| format!("序列化会话失败: {e}"))?;
    std::fs::write(path, json).map_err(|e| format!("写入会话失败: {e}"))
}

async fn update_agent_sessions<T>(
    state: &AppState,
    edit: impl FnOnce(&mut Vec<AgentChatSession>) -> Result<T, String>,
) -> Result<T, String> {
    let mut sessions = state.agent_sessions.write().await;
    let result = edit(&mut sessions)?;
    persist_agent_sessions(&state.agent_sessions_path.clone(), &sessions)?;
    Ok(result)
}

// A new chat starts with a panel-local ID. Keep the UI / queue ID stable
// and only replace the placeholder used to resume the native transcript.
fn attach_native_id(
    sessions: &mut [AgentChatSession],
    launch: &AgentChatSession,
    native_id: &str,
) -> Result<bool, String> {
    if !launch.id.starts_with("chat-") || native_id.trim().is_empty() {
        return Ok(false);
    }
    let Some(row) = sessions.iter_mut().find(|s| s.id == launch.id) else {
        return Ok(false); // Deleted while the CLI was starting.
    };
    if row.agent_session_id.as_deref() == Some(native_id) {
        return Ok(false);
    }
    if row.agent != launch.agent || row.created_ms != launch.created_ms
        || row.agent_session_id != launch.agent_session_id
        || row.agent_session_id.as_deref().is_some_and(|id| !id.is_empty() && !id.starts_with("hub-"))
    {
        return Err("会话编号已变更，无法关联到本轮记录。".into());
    }
    row.agent_session_id = Some(native_id.to_owned());
    Ok(true)
}

pub(super) async fn bind_agent_session(
    app: &AppHandle,
    launch: &AgentChatSession,
    native_id: &str,
) -> Result<(), String> {
    let state = app.state::<AppState>();
    let mut sessions = state.agent_sessions.write().await;
    if attach_native_id(&mut sessions, launch, native_id)? {
        let saved = persist_agent_sessions(&state.agent_sessions_path, &sessions);
        drop(sessions);
        let _ = app.emit("herdr-session-bound", json!({
            "session_id": launch.id, "agent_session_id": native_id,
        }));
        saved?;
    }
    Ok(())
}

/// Record an ACP session before attempting its first prompt. Never migrate an
/// already-bound legacy session into ACP or guess a replacement native ID.
pub(super) async fn bind_acp_session(
    app: &AppHandle,
    launch: &AgentChatSession,
    native_id: &str,
    registry_id: Option<&str>,
) -> Result<(), String> {
    let state = app.state::<AppState>();
    update_agent_sessions(&state, |sessions| {
        if !attach_native_id(sessions, launch, native_id)? {
            return Err("ACP 会话已变更或删除，未发送消息。".into());
        }
        let row = sessions.iter_mut().find(|row| row.id == launch.id)
            .ok_or("ACP 会话已删除")?;
        row.transport = Some(super::approvals::acp::TRANSPORT.into());
        row.registry_id = registry_id.map(str::to_owned);
        Ok(())
    }).await?;
    let _ = app.emit("herdr-session-bound", json!({
        "session_id": launch.id, "agent_session_id": native_id,
        "transport": super::approvals::acp::TRANSPORT,
    }));
    Ok(())
}

#[tauri::command]
pub async fn herdr_agent_list(state: State<'_, AppState>) -> Result<Vec<AgentChatSession>, String> {
    let snapshot = state.agent_sessions.read().await.clone();
    let pairs: Vec<(String, String)> = snapshot
        .iter()
        .filter_map(|s| {
            s.agent_session_id
                .as_deref()
                .filter(|id| !id.trim().is_empty())
                .map(|id| (s.agent.clone(), id.to_string()))
        })
        .collect();
    if pairs.is_empty() {
        return Ok(snapshot);
    }
    let native_titles = tokio::task::spawn_blocking(move || {
        super::transcripts::lookup_native_session_titles(&pairs)
    })
    .await
    .unwrap_or_default();
    if native_titles.is_empty() {
        return Ok(snapshot);
    }
    let any_changed = snapshot.iter().any(|s| {
        s.agent_session_id
            .as_deref()
            .and_then(|id| native_titles.get(id))
            .map(|t| !t.is_empty() && t != &s.title)
            .unwrap_or(false)
    });
    if !any_changed {
        return Ok(snapshot);
    }
    let _ = update_agent_sessions(&state, |sessions| {
        for s in sessions.iter_mut() {
            if let Some(t) = s.agent_session_id.as_deref().and_then(|id| native_titles.get(id)) {
                if !t.is_empty() && t != &s.title {
                    s.title = t.clone();
                }
            }
        }
        Ok(())
    })
    .await;
    Ok(state.agent_sessions.read().await.clone())
}

pub(crate) async fn create_agent_session_internal(
    app: &AppHandle,
    state: &AppState,
    agent: String,
    cwd: String,
    title: Option<String>,
    model: Option<String>,
    thinking: Option<String>,
) -> Result<AgentChatSession, String> {
    let cwd = cwd.trim().to_string();
    if cwd.is_empty() {
        return Err("项目目录不能为空".to_string());
    }
    {
        let cfg = state.config.read().await;
        check_agent_dispatch_allowed(&cfg, &agent, custom_agent_command(&cfg, &agent).is_some())?;
    }
    if super::aureole_agent::is_native(&agent) {
        let cfg = state.config.read().await;
        if !crate::plugins::gateway::available(&cfg.plugins) {
            return Err("请先配置模型网关".into());
        }
        if !Path::new(&cwd).is_dir() { return Err("Aureole 项目目录不存在".into()); }
    }
    let now = now_ms();
    static NATIVE_SESSIONS: AtomicU64 = AtomicU64::new(1);
    let native = super::aureole_agent::is_native(&agent);
    let id = if native {
        format!("chat-native-{now}-{}", NATIVE_SESSIONS.fetch_add(1, Ordering::Relaxed))
    } else { format!("chat-{}-{now}", now % 100_000) };
    let session = AgentChatSession {
        id: id.clone(),
        agent: normalize_agent_key(&agent),
        agent_session_id: Some(if native { id } else { format!("hub-{}-{now}", now % 1_000_000) }),
        prior_session_id: None,
        transport: None,
        registry_id: None,
        cwd: cwd.clone(),
        model: model.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string),
        thinking: thinking.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string),
        title: title
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("{} · {}", normalize_agent_key(&agent), cwd.split(['\\', '/']).last().unwrap_or(&cwd))),
        created_ms: now,
        updated_ms: now,
    };
    update_agent_sessions(state, |sessions| {
        sessions.insert(0, session.clone());
        Ok(())
    })
    .await?;
    crate::agent_hooks::session_event(app, &session, true);
    Ok(session)
}

#[tauri::command]
pub async fn herdr_agent_create(
    app: AppHandle,
    state: State<'_, AppState>,
    agent: String,
    cwd: String,
    title: Option<String>,
    model: Option<String>,
    thinking: Option<String>,
) -> Result<AgentChatSession, String> {
    create_agent_session_internal(&app, &state, agent, cwd, title, model, thinking).await
}

#[tauri::command]
pub async fn herdr_agent_fork(
    app: AppHandle,
    state: State<'_, AppState>,
    session_id: String,
    title: String,
) -> Result<AgentChatSession, String> {
    let source = if let Some(history_id) = session_id.strip_prefix("past:") {
        let history_id = history_id.to_owned();
        tauri::async_runtime::spawn_blocking(move || {
            super::transcripts::list_history_sessions(Some("codex"), 0)
                .into_iter().find(|row| row.id == history_id)
                .map(|row| AgentChatSession {
                    agent: row.agent,
                    cwd: row.cwd,
                    agent_session_id: Some(row.session_id),
                    model: row.model,
                    ..Default::default()
                })
        }).await.map_err(|e| e.to_string())?
    } else {
        state.agent_sessions.read().await.iter().find(|s| s.id == session_id).cloned()
    }.ok_or("找不到原会话，请刷新列表")?;
    if source.transport.as_deref() == Some(super::approvals::acp::TRANSPORT) {
        return Err("ACP 会话暂不支持从这里创建原生 CLI 分支。".into());
    }
    {
        let cfg = state.config.read().await;
        check_agent_dispatch_allowed(&cfg, &source.agent, false)?;
    }
    let native_id = super::approvals::fork::from_session(&source).await?;
    let now = now_ms();
    let session = AgentChatSession {
        id: format!("chat-fork-{native_id}"),
        agent_session_id: Some(native_id),
        title: title.trim().chars().take(200).collect(),
        created_ms: now,
        updated_ms: now,
        ..source
    };
    update_agent_sessions(&state, |sessions| {
        sessions.insert(0, session.clone());
        Ok(())
    }).await.map_err(|e| format!("分支已在 Codex 创建，但面板保存失败。请刷新历史记录。{e}"))?;
    crate::agent_hooks::session_event(&app, &session, true);
    Ok(session)
}

#[tauri::command]
pub async fn herdr_agent_delete(app: AppHandle, state: State<'_, AppState>, id: String) -> Result<(), String> {
    let native = state.agent_sessions.read().await.iter().any(|s| s.id == id && super::aureole_agent::is_native(&s.agent));
    if native && super::run_control::herdr_running_turns()?.iter().any(|t|
        serde_json::to_value(t).ok().and_then(|v| v["session_id"].as_str().map(str::to_owned)).as_deref()==Some(&id)) {
        return Err("请先停止原生会话，完成当前轮次后再删除".into());
    }
    if let Ok(turns) = super::run_control::herdr_running_turns() {
        for turn in turns {
            if let Ok(val) = serde_json::to_value(&turn) {
                let matches_session =
                    val.get("session_id").and_then(Value::as_str) == Some(id.as_str());
                let stopping = val.get("stopping").and_then(Value::as_bool).unwrap_or(false);
                if matches_session && !stopping {
                    if let Some(run_id) = val.get("run_id").and_then(Value::as_str) {
                        let _ = super::run_control::herdr_cancel_turn(id.clone(), run_id.to_string());
                    }
                }
            }
        }
    }
    if native { super::aureole_agent::delete(&state.config_path, &id)?; }
    crate::mcp_bridge::delete_persisted_ui_widgets(&state.config_path, &id);
    let deleted = update_agent_sessions(&state, |sessions| {
        Ok(sessions.iter().position(|s| s.id == id).map(|i| sessions.remove(i)))
    }).await?;
    super::approvals::acp::close_session(&state, &id).await;
    if let Some(session) = deleted {
        crate::agent_hooks::session_event(&app, &session, false);
    }
    Ok(())
}

/// Delete a past conversation's transcript file from the agent's session store.
#[tauri::command]
pub async fn herdr_agent_history_delete(path: String) -> Result<(), String> {
    super::transcripts::delete_history_session(Path::new(path.trim()))
}

#[tauri::command]
pub async fn herdr_agent_rename(
    state: State<'_, AppState>,
    id: String,
    title: String,
) -> Result<(), String> {
    let title = title.trim().to_string();
    update_agent_sessions(&state, |sessions| {
        let s = sessions
            .iter_mut()
            .find(|s| s.id == id)
            .ok_or_else(|| "找不到会话".to_string())?;
        s.title = title;
        Ok(())
    })
    .await
}

/// Run one turn on a registered chat session; persists model/thinking changes
/// and the agent's own session id, emits structured `herdr-log` events.
/// Short human summary of a tool call's arguments, e.g. `读取 a.rs` / `编辑 b.rs` / `命令 ls`.
fn summarize_tool_args(tool_name: &str, args: &Value) -> String {
    let label = match tool_name {
        "read" => "读取",
        "write" | "edit" => "编辑",
        "bash" => "命令",
        "find" => "查找",
        "ls" => "列目录",
        "herdr_delegate" => "委派",
        "galaxia_disperse" => "色散委派",
        "galaxia_handoff" => "移交",
        "galaxia_list_agents" => "查看代理",
        "lumen_get_state" => "读取状态",
        "lumen_update_state" => "更新状态",
        "mirage_search" => "检索记忆",
        "iris_render" => "渲染界面",
        "iris_edit_intent" => "改文件意图",
        other => other,
    };
    let target = args["path"]
        .as_str()
        .or_else(|| args["file_path"].as_str())
        .or_else(|| args["cwd"].as_str())
        .map(str::to_string)
        .or_else(|| args["command"].as_str().map(str::to_string))
        .or_else(|| args["task"].as_str().map(str::to_string))
        .unwrap_or_default();
    if target.is_empty() {
        label.to_string()
    } else {
        format!("{label} {}", target.chars().take(120).collect::<String>())
    }
}

/// Forward herdr_delegate tool activity to the swarm panel (hub-delegate).
fn forward_delegate_event(
    app: &AppHandle,
    session_id: &str,
    tool_name: &str,
    args: &Value,
    phase: &str,
    text: Option<&str>,
) {
    if tool_name != "herdr_delegate" {
        return;
    }
    let _ = app.emit(
        "hub-delegate",
        json!({
            "session_id": session_id,
            "agent": args["agent"].as_str().unwrap_or("codex"),
            "task": args["task"].as_str().unwrap_or(""),
            "phase": phase,
            "text": text.unwrap_or(""),
        }),
    );
}

pub(crate) async fn forget_market_connection(state: &AppState, agent: &crate::models::CustomAgent) {
    crate::commands::approvals::acp::forget_agent(state, &agent.id).await;
    onboarding::cleanup_registry(agent);
}

pub(crate) fn check_agent_dispatch_allowed(
    cfg: &crate::models::HubConfig,
    agent: &str,
    custom: bool,
) -> Result<(), String> {
    let key = normalize_agent_key(agent);
    if custom {
        if cfg.agent_disabled.iter().any(|d| normalize_agent_key(d) == key) {
            return Err("此 Agent 已停用，请在插件页启用".into());
        }
        return Ok(());
    }
    if onboarding::is_generated_id(&key) {
        return Err("此 Agent 插件已卸载".into());
    }
    crate::plugins::require_agent(&cfg.plugins, agent)?;
    let canonical = crate::plugins::agents::canonical_key(agent);
    if cfg
        .agent_disabled
        .iter()
        .any(|d| crate::plugins::agents::canonical_key(d) == canonical && canonical.is_some())
    {
        let plugin_id = crate::plugins::agents::plugin_id_for(agent).unwrap_or(agent);
        return Err(format!("插件 {plugin_id} 已停用，请在插件面板启用"));
    }
    Ok(())
}

/// Use the same transport (including approvals and image inputs) for
/// Panel-created sessions and imported transcripts. Never fall through to a
/// text-only adapter after an interactive request fails.
async fn dispatch_chat_turn(
    app: &AppHandle, state: &AppState, session: &AgentChatSession, prompt: &str,
    model: Option<&str>, thinking: Option<&str>, attachments: Option<Vec<String>>,
    approval_mode: Option<String>,
    plan_acceptance: Option<super::hypernova::PlanAcceptance>,
) -> Result<Value, String> {
    let mut run = crate::agent_hooks::Run::begin_checked(app, session).await?;
    let mut result = Box::pin(dispatch_chat_inner(app, state, session, prompt, model, thinking, attachments, approval_mode, plan_acceptance)).await;
    if let Some(watch) = run.trail.take() {
        let files = watch.finish().await;
        if let Ok(value) = &mut result {
            if !files.is_empty() { value["trail_files"] = json!(files); }
        }
    }
    run.outcome = match &result {
        Ok(value) if value["mode"] == "approval-denied" => "denied",
        Ok(_) => "success",
        Err(_) => "error",
    };
    result
}

async fn dispatch_chat_inner(
    app: &AppHandle,
    state: &AppState,
    session: &AgentChatSession,
    prompt: &str,
    model: Option<&str>,
    thinking: Option<&str>,
    attachments: Option<Vec<String>>,
    approval_mode: Option<String>,
    plan_acceptance: Option<super::hypernova::PlanAcceptance>,
) -> Result<Value, String> {
    if plan_acceptance.is_some()&&!super::aureole_agent::is_native(&session.agent){return Err("仅 Aureole 支持执行已审阅计划".into());}
    let canonical = crate::plugins::agents::canonical_key(&session.agent).unwrap_or(&session.agent);
    let trace = super::agent_engine::TraceHandle::start(
        "chat",
        &session.agent,
        canonical,
        &session.cwd,
        &session.id,
        model,
        thinking,
        prompt,
    );
    if super::aureole_agent::is_native(&session.agent) {
        {
            let cfg = state.config.read().await;
            if let Err(err) = check_agent_dispatch_allowed(&cfg, &session.agent, false) {
                trace.finish_err(&err);
                return Err(err);
            }
        }
        if attachments.as_ref().is_some_and(|items| !items.is_empty()) {
            let err = "Aureole 当前仅支持文本输入".to_string();
            trace.finish_err(&err);
            return Err(err);
        }
        trace.set_transport("native-agent", None);
        trace.stage("Aureole", "内置模型工具循环", "active", 0, "使用已配置的模型网关", None);
        let turn = Box::pin(super::hypernova::dispatch(app, state, session, prompt, model, thinking, approval_mode.as_deref(), plan_acceptance, &trace));
        let res = super::run_control::controlled(app, &session.id, turn).await;
        match &res {
            Ok(val) => trace.finish_ok(val["reply"].as_str().unwrap_or_default().chars().count()),
            Err(err) => trace.finish_err(err),
        }
        return res;
    }
    if let Some(custom) = onboarding::installed(state, &session.agent).await? {
        let is_acp = custom.adapter.as_ref().is_some_and(|a| a.transport == "acp");
        trace.set_transport(if is_acp { "herdr-acp (custom/registry)" } else { "custom-adapter-cli" }, None);
        trace.stage(
            "Agent Adapter",
            "扩展/Registry 插件调用",
            "active",
            0,
            format!("插件 {} · 传输 {}", custom.id, if is_acp { "Herdr 保活 + ACP" } else { "CLI" }),
            None,
        );
        let input = if is_acp {
            super::attachments::prepare(app, &custom.id, prompt, attachments).await?
        } else {
            if attachments.as_ref().is_some_and(|a| !a.is_empty()) {
                let err = "该 CLI Agent 插件暂仅支持文本消息".to_string();
                trace.finish_err(&err);
                return Err(err);
            }
            super::attachments::Prepared {
                prompt: prompt.to_string(),
                images: Vec::new(),
            }
        };
        let usage = crate::plugins::gateway::external_usage::ExternalTurn::start(state, canonical, &session.id, model);
        let res = Box::pin(onboarding::send(
            Some(app),
            state,
            &custom,
            session,
            &input.prompt,
            model,
            thinking,
            None,
            &input.images,
            false,
            &trace,
        ))
        .await;
        usage.finish(res.as_ref().map_err(String::as_str));
        match &res {
            Ok(val) => trace.finish_ok(val["reply"].as_str().unwrap_or_default().chars().count()),
            Err(err) => trace.finish_err(err),
        }
        return res;
    }
    let prepared = match Box::pin(super::agent_engine::prepare_turn_context(
        state,
        &trace,
        &session.agent,
        &session.cwd,
        prompt,
        &session.id,
        session.agent_session_id.as_deref(),
        approval_mode.as_deref(),
        true,
    ))
    .await
    {
        Ok(p) => p,
        Err(err) => {
            trace.finish_err(&err);
            return Err(err);
        }
    };
    let custom = prepared.custom_cmd.is_some();
    let plugin_cfg = prepared.plugin_cfg;
    let iris_prompt = prepared.system_prompt;
    let memory_block = prepared.memory_block;
    let adapter = super::agents::adapter_for(&session.agent);
    let key = if custom { "custom" } else { adapter.key() };
    let input = super::attachments::prepare(app, key, prompt, attachments).await?;
    if !custom || session.transport.as_deref() == Some(super::approvals::acp::TRANSPORT) {
        let usage = crate::plugins::gateway::external_usage::ExternalTurn::start(state, canonical, &session.id, model);
        match Box::pin(super::approvals::acp::maybe_turn(
            app, state, session, key, &input.prompt, model, thinking, &input.images,
            approval_mode.as_deref(), &plugin_cfg, iris_prompt.as_deref(), memory_block.as_deref(), &trace,
        )).await {
            Ok(Some(result)) => {
                usage.finish(Ok(&result));
                trace.set_transport("herdr-acp", None);
                trace.stage("Herdr + ACP", "ACP 保活通道执行完成", "active", 0, "通过 Herdr Relay 保活连接完成本轮调用", None);
                crate::agent_hooks::commit_session_turn_context(&session.id, memory_block.as_deref());
                trace.finish_ok(result["reply"].as_str().unwrap_or_default().chars().count());
                return Ok(result);
            }
            Ok(None) if !custom && adapter.native_acp().is_some() => {
                usage.skip();
                let err = adapter.native_acp().unwrap().required_message.to_string();
                trace.finish_err(&err);
                return Err(err);
            }
            Ok(None) => {
                usage.skip();
                trace.stage("Herdr + ACP", "回退至原生 CLI 通道", "fallback", 0, "未命中 ACP 适配器或已有旧 CLI 会话绑定，降级到本地 CLI 执行", None);
            }
            Err(err) => {
                usage.finish(Err(&err));
                trace.set_transport("herdr-acp", None);
                trace.finish_err(&err);
                return Err(err);
            }
        }
    }
    let usage = crate::plugins::gateway::external_usage::ExternalTurn::start(state, canonical, &session.id, model);
    let result = match key {
        "codex" => {
            trace.set_transport("codex-cli", Some("回退 Codex 原生 CLI".into()));
            Box::pin(super::approvals::codex_turn(app, session, &input.prompt, model, thinking, &input.images, approval_mode.as_deref(), &plugin_cfg, state.mcp.as_deref(), iris_prompt.as_deref(), memory_block.as_deref())).await
        }
        "claude" => {
            trace.set_transport("claude-cli", Some("回退 Claude 原生 CLI".into()));
            Box::pin(super::approvals::claude_turn(app, session, &input.prompt, model, thinking, &input.images, approval_mode.as_deref(), &plugin_cfg, state.mcp.as_deref(), iris_prompt.as_deref(), memory_block.as_deref())).await
        }
        _ if !custom && adapter.streams() => {
            trace.set_transport("streaming-cli", Some("回退流式 CLI".into()));
            let turn = Box::pin(streaming_agent_turn(app, state, session, &input.prompt, model, thinking, &input.images, &plugin_cfg, iris_prompt.as_deref(), memory_block.as_deref()));
            super::run_control::controlled(app, &session.id, turn).await
        },
        _ => {
            trace.set_transport("legacy-cli", Some("回退通用无头 CLI".into()));
            let turn = Box::pin(run_prepared_headless_turn(
                state,
                &session.agent,
                Some(&session.cwd),
                session.agent_session_id.as_deref(),
                model,
                thinking,
                false,
                &input.prompt,
                TurnLimit::Background,
                Some(&state.subagent_ext_path),
                super::agent_engine::PreparedTurnContext {
                    custom_cmd: if custom { custom_agent_command(&*state.config.read().await, &session.agent) } else { None },
                    plugin_cfg: plugin_cfg.clone(),
                    system_prompt: iris_prompt.clone(),
                    memory_block: memory_block.clone(),
                    is_resumed: prepared.is_resumed,
                },
            )).await;
            turn.map(|turn| json!({
                "reply": turn.reply,
                "actual_model": turn.actual_model,
                "actual_thinking": turn.actual_thinking,
                "thinking_text": turn.thinking_text,
                "cost_usd": turn.cost_usd,
                "turn_usage": turn.turn_usage,
                "tools": turn.tools,
                "agent_session_id": turn.agent_session_id,
                "tokens_out": Value::Null,
                "duration_ms": Value::Null,
                "tok_per_sec": Value::Null,
                "mode": turn.mode,
            }))
        }
    };
    usage.finish(result.as_ref().map_err(String::as_str));
    if result.is_ok() && !custom && (matches!(key, "codex" | "claude") || adapter.streams()) {
        crate::agent_hooks::commit_session_turn_context(&session.id, memory_block.as_deref());
    }
    match &result {
        Ok(val) => trace.finish_ok(val["reply"].as_str().unwrap_or_default().chars().count()),
        Err(err) => trace.finish_err(err),
    }
    result
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn send_agent_session_internal(
    app: &AppHandle,
    state: &AppState,
    session_id: String,
    prompt: String,
    model: Option<String>,
    thinking: Option<String>,
    attachments: Option<Vec<String>>,
    approval_mode: Option<String>,
    plan_acceptance: Option<super::hypernova::PlanAcceptance>,
) -> Result<Value, String> {
    let session = state
        .agent_sessions
        .read()
        .await
        .iter()
        .find(|s| s.id == session_id)
        .cloned()
        .ok_or_else(|| "找不到会话".to_string())?;
    let effective_model = model
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| session.model.clone());
    let effective_thinking = thinking
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        // An explicit model with no level means "use its default". Never
        // carry the previous model's override into the next request.
        .or_else(|| if model.is_none() { session.thinking.clone() } else { None });

    let mut result = Box::pin(dispatch_chat_turn(
        app, state, &session, &prompt, effective_model.as_deref(),
        effective_thinking.as_deref(), attachments, approval_mode, plan_acceptance,
    )).await;

    if let Err(err) = &result {
        let _ = app.emit(
            "herdr-log",
            HerdrLogEvent {
                session_id: session.id.clone(),
                seq: None,
                kind: "error".to_string(),
                content: err.clone(),
                timestamp_ms: now_ms(),
                raw: None,
            },
        );
    }

    let agent_session_id_from_turn = match &result {
        Ok(v) => v["agent_session_id"].as_str().map(str::to_string),
        Err(_) => None,
    };
    let effective_native_sid = agent_session_id_from_turn
        .clone()
        .or_else(|| session.agent_session_id.clone());
    let native_title = if let Some(nsid) = effective_native_sid {
        let agent_for_title = session.agent.clone();
        tokio::task::spawn_blocking(move || {
            super::transcripts::lookup_native_session_title(&agent_for_title, &nsid)
        })
        .await
        .ok()
        .flatten()
    } else {
        None
    };

    update_agent_sessions(state, |sessions| {
        let s = sessions
            .iter_mut()
            .find(|s| s.id == session_id)
            .ok_or_else(|| "找不到会话".to_string())?;
        s.updated_ms = now_ms();
        if let Some(m) = effective_model {
            s.model = Some(m);
        }
        s.thinking = effective_thinking;
        if let Some(sid) = agent_session_id_from_turn {
            s.agent_session_id = Some(sid);
        }
        if let Some(ref title) = native_title {
            if !title.is_empty() && title != &s.title {
                s.title = title.clone();
            }
        }
        Ok(())
    })
    .await?;

    if let (Ok(v), Some(title)) = (&mut result, native_title) {
        if let Some(obj) = v.as_object_mut() {
            obj.insert("title".to_string(), serde_json::Value::String(title));
        }
    }

    result
}

#[tauri::command]
pub async fn herdr_agent_send(
    app: AppHandle,
    state: State<'_, AppState>,
    session_id: String,
    prompt: String,
    model: Option<String>,
    thinking: Option<String>,
    attachments: Option<Vec<String>>,
    approval_mode: Option<String>,
    plan_acceptance: Option<super::hypernova::PlanAcceptance>,
) -> Result<Value, String> {
    send_agent_session_internal(
        &app,
        &state,
        session_id,
        prompt,
        model,
        thinking,
        attachments,
        approval_mode,
        plan_acceptance,
    )
    .await
}

fn validate_native_cli_token<'a>(value: &'a str, label: &str) -> Result<&'a str, String> {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.len() > 256 {
        return Err(format!("{label} 无效"));
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '/' | ':' | '@'))
    {
        return Err(format!("{label} 包含非法字符"));
    }
    Ok(trimmed)
}

fn validate_native_cwd(cwd: &str) -> Result<PathBuf, String> {
    let trimmed = cwd.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_control()) {
        return Err("工作目录无效".to_string());
    }
    let path = PathBuf::from(trimmed);
    if !path.is_dir() {
        return Err(format!("工作目录不存在: {trimmed}"));
    }
    Ok(path)
}

fn build_native_agent_argv(session: &AgentChatSession) -> Result<Vec<String>, String> {
    if super::aureole_agent::is_native(&session.agent) {
        return Err("Aureole 在 Astrism 内运行，没有外部 CLI".into());
    }
    let key = normalize_agent_key(&session.agent);
    let agent = validate_native_cli_token(&key, "代理名称")?;
    let argv = match agent {
        "pi" => {
            let mut v = vec!["pi".to_string()];
            if let Some(sid) = session.agent_session_id.as_deref().filter(|s| !s.trim().is_empty()) {
                v.push("--session-id".to_string());
                v.push(validate_native_cli_token(sid, "会话 ID")?.to_string());
            }
            if let Some(m) = session.model.as_deref().filter(|s| !s.trim().is_empty()) {
                v.push("--model".to_string());
                v.push(validate_native_cli_token(m, "模型名称")?.to_string());
            }
            v
        }
        other => vec![other.to_string()],
    };
    Ok(argv)
}

/// Open the chat session's agent in a real console (pi resumes the same session).
#[tauri::command]
pub fn herdr_open_agent_native(
    state: State<'_, AppState>,
    session: AgentChatSession,
    _hc_path: Option<String>,
) -> Result<(), String> {
    let acp_bound = state.agent_sessions.try_read()
        .map_err(|_| "会话状态正在更新，请稍后重试")?
        .iter().any(|row| row.id == session.id
            && row.transport.as_deref() == Some(super::approvals::acp::TRANSPORT));
    if acp_bound || session.transport.as_deref() == Some(super::approvals::acp::TRANSPORT) {
        return Err("此对话由 Herdr + ACP 持有，不能再启动另一个 CLI 接管。".into());
    }
    let cwd = validate_native_cwd(&session.cwd)?;
    let argv = build_native_agent_argv(&session)?;
    #[cfg(target_os = "windows")]
    {
        let mut cmd = std::process::Command::new("cmd");
        cmd.current_dir(&cwd);
        cmd.args(["/c", "start", "herdr chat", "cmd", "/k"]);
        cmd.args(&argv);
        cmd.spawn()
            .map_err(|e| format!("无法打开终端窗口: {e}"))?;
        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (cwd, argv);
        Err("当前平台暂不支持".to_string())
    }
}

/// Stable per-room-per-member pi session id, so relay members keep context.
pub(crate) fn agent_turn_session_id_for_room(room_id: &str, agent_type: &str) -> String {
    format!("swarm-{}-{}", room_id, normalize_agent_key(agent_type))
}


#[tauri::command]
pub async fn herdr_create_project(
    parent_dir: String,
    name: String,
    init_git: Option<bool>,
    create_readme: Option<bool>,
) -> Result<Value, String> {
    // git init + fs work must not block the UI thread.
    tokio::task::spawn_blocking(move || {
        create_project_dir(
            &parent_dir,
            &name,
            init_git.unwrap_or(true),
            create_readme.unwrap_or(true),
        )
    })
    .await
    .map_err(|e| format!("创建项目任务失败: {e}"))?
}

#[tauri::command]
pub fn herdr_ensure_temp_chat_dir(app: AppHandle) -> Result<String, String> {
    let base = app
        .path()
        .app_data_dir()
        .unwrap_or_else(|_| std::env::temp_dir().join("astrism"));
    let dir = base.join("chat-sessions");
    std::fs::create_dir_all(&dir).map_err(|e| format!("创建临时聊天目录失败: {e}"))?;
    Ok(dir.to_string_lossy().to_string())
}

pub fn validate_project_name(name: &str) -> Result<&str, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("项目名称不能为空".to_string());
    }
    if trimmed == "." || trimmed == ".." {
        return Err("项目名称不能为 . 或 ..".to_string());
    }
    if trimmed.ends_with('.') || trimmed.ends_with(' ') {
        return Err("项目名称不能以点或空格结尾".to_string());
    }
    if trimmed
        .chars()
        .any(|c| c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
    {
        return Err("项目名称包含非法路径字符".to_string());
    }
    Ok(trimmed)
}

pub fn create_project_dir(
    parent_dir: &str,
    name: &str,
    init_git: bool,
    create_readme: bool,
) -> Result<Value, String> {
    let clean_parent = parent_dir.trim();
    if clean_parent.is_empty() {
        return Err("父目录路径不能为空".to_string());
    }
    if !Path::new(clean_parent).is_absolute() {
        return Err("父目录路径必须为绝对路径".to_string());
    }
    let clean_name = validate_project_name(name)?;
    let target = PathBuf::from(clean_parent).join(clean_name);
    if target.exists() {
        return Err(format!("目标目录已存在: {}", target.display()));
    }
    std::fs::create_dir_all(&target).map_err(|e| format!("创建项目目录失败: {e}"))?;

    if create_readme {
        let readme_path = target.join("README.md");
        if let Err(e) = std::fs::write(&readme_path, format!("# {clean_name}\n")) {
            let _ = std::fs::remove_dir_all(&target);
            return Err(format!("写入 README.md 失败: {e}"));
        }
    }

    let mut git_initialized = false;
    let mut git_branch: Option<String> = None;
    if init_git {
        let mut cmd = std::process::Command::new("git");
        cmd.args(["init"]).current_dir(&target);
        #[cfg(target_os = "windows")]
        cmd.creation_flags(0x08000000);
        if let Ok(output) = cmd.output() {
            if output.status.success() {
                git_initialized = true;
                let mut branch_cmd = std::process::Command::new("git");
                branch_cmd
                    .args(["symbolic-ref", "--short", "HEAD"])
                    .current_dir(&target);
                #[cfg(target_os = "windows")]
                branch_cmd.creation_flags(0x08000000);
                git_branch = branch_cmd
                    .output()
                    .ok()
                    .filter(|o| o.status.success())
                    .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
                    .filter(|s| !s.is_empty())
                    .or_else(|| Some("main".to_string()));
            }
        }
    }

    Ok(json!({
        "path": target.to_string_lossy(),
        "name": clean_name,
        "git_initialized": git_initialized,
        "git_branch": git_branch,
    }))
}

#[cfg(target_os = "windows")]
pub(super) fn pick_folder_windows(default_dir: Option<String>, title: &'static str) -> Result<Option<String>, String> {
    pick_path_windows(default_dir, title, true)
}

#[tauri::command]
pub async fn agent_adapter_pick() -> Result<Option<String>, String> {
    #[cfg(windows)]
    {
        let path = tokio::task::spawn_blocking(|| pick_path_windows(None, "选择本机 ACP 服务", false))
            .await.map_err(|e| e.to_string())??;
        if path.as_ref().is_some_and(|p| !Path::new(p).extension().is_some_and(|e| e.eq_ignore_ascii_case("exe"))) {
            return Err("请选择 ACP 服务的 .exe 程序。需要脚本或参数时，请让目标 Agent 编写插件。".into());
        }
        Ok(path)
    }
    #[cfg(not(windows))]
    Ok(None)
}

#[cfg(windows)]
fn pick_path_windows(default_dir: Option<String>, title: &'static str, folder: bool) -> Result<Option<String>, String> {
    use windows::{
        core::{HSTRING, PWSTR},
        Win32::{
            Foundation::ERROR_CANCELLED,
            System::Com::{
                CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize,
                CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
            },
            UI::Shell::{
                FileOpenDialog, IFileOpenDialog, IShellItem, SHCreateItemFromParsingName,
                FOS_FORCEFILESYSTEM, FOS_PATHMUSTEXIST, FOS_PICKFOLDERS, FOS_FILEMUSTEXIST, SIGDN_FILESYSPATH,
            },
        },
    };

    std::thread::spawn(move || unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE)
            .ok()
            .map_err(|e| format!("初始化系统文件选择器失败: {e}"))?;

        let result = (|| -> Result<Option<String>, String> {
            let dialog: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)
                    .map_err(|e| format!("打开系统文件夹对话框失败: {e}"))?;

            let opts = dialog
                .GetOptions()
                .map_err(|e| format!("读取对话框选项失败: {e}"))?;
            dialog
                .SetOptions(opts | (if folder { FOS_PICKFOLDERS } else { FOS_FILEMUSTEXIST }) | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST)
                .map_err(|e| format!("设置文件夹选择模式失败: {e}"))?;
            dialog
                .SetTitle(&HSTRING::from(title))
                .ok();

            if let Some(dir) = default_dir.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                if Path::new(dir).exists() {
                    if let Ok(item) =
                        SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(dir), None)
                    {
                        let _ = dialog.SetFolder(&item);
                    }
                }
            }

            match dialog.Show(None) {
                Ok(()) => {}
                Err(err) if err.code() == ERROR_CANCELLED.into() => return Ok(None),
                Err(err) => return Err(format!("文件夹选择失败: {err}")),
            }

            let item = dialog
                .GetResult()
                .map_err(|e| format!("获取选中目录失败: {e}"))?;
            let pwstr: PWSTR = item
                .GetDisplayName(SIGDN_FILESYSPATH)
                .map_err(|e| format!("读取目录路径失败: {e}"))?;
            let path = pwstr
                .to_string()
                .map_err(|e| format!("解析目录路径失败: {e}"))?;
            CoTaskMemFree(Some(pwstr.0 as *const _));
            Ok(Some(path))
        })();

        CoUninitialize();
        result
    })
    .join()
    .map_err(|_| "文件选择器线程异常退出".to_string())?
}

#[tauri::command]
pub async fn hub_pick_folder(default_dir: Option<String>) -> Result<Option<String>, String> {
    #[cfg(target_os = "windows")]
    {
        tokio::task::spawn_blocking(move || pick_folder_windows(default_dir, "选择项目父目录"))
            .await
            .map_err(|e| format!("执行文件选择器失败: {e}"))?
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = default_dir;
        Ok(None)
    }
}
