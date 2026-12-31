use super::*;

pub type PendingMap = Arc<StdMutex<HashMap<u64, oneshot::Sender<Result<Value, String>>>>>;

pub const WATCH_INTERVAL_MS: u64 = 1200;

pub const WATCH_READ_LINES: u32 = 500;

pub const DEFAULT_WAIT_SECS: u64 = 180;

pub const EVENTS_RETRY_MS: u64 = 3000;

/// Methods a frontend may call through the generic passthrough.
pub const RPC_ALLOWLIST: &[&str] = &[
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
    pub rpc: AsyncMutex<Option<RpcConn>>,
    pub heartbeat: AsyncMutex<Option<RpcConn>>,
    pub events_task: AsyncMutex<Option<tokio::task::JoinHandle<()>>>,
    pub watch: AsyncMutex<Option<WatchHandle>>,
    pub next_id: AtomicU64,
    #[cfg(test)]
    pub fixture: Option<mpsc::UnboundedSender<(Value, oneshot::Sender<Value>)>>,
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
pub struct RpcConn {
    pub core_id: Option<String>,
    pub target: HerdrTarget,
    pub pending: PendingMap,
    pub tx: mpsc::UnboundedSender<String>,
    pub alive: Arc<AtomicBool>,
}

/// One live connection to herdr: either the direct herdr socket/named pipe
/// (preferred, like Alma) or a fallback `hc connect` child's stdio.
pub struct HerdrIo {
    pub core_id: Option<String>,
    pub reader: BufReader<Box<dyn AsyncRead + Unpin + Send>>,
    pub writer: Box<dyn AsyncWrite + Unpin + Send>,
    pub child: Option<tokio::process::Child>,
}

pub struct WatchHandle {
    pub id: String,
    pub join: tokio::task::JoinHandle<()>,
}

#[cfg(target_os = "windows")]
pub fn hide_console(cmd: &mut Command) {
    cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
}

#[cfg(not(target_os = "windows"))]
pub fn hide_console(_cmd: &mut Command) {}

/// Resolve the `hc` executable: explicit config path → PATH → default install dir.
pub fn resolve_hc_path(configured: &str) -> Result<PathBuf, String> {
    resolve_hc_path_in(
        configured,
        std::env::var_os("PATH").as_deref(),
        std::env::var_os("LOCALAPPDATA").as_deref(),
    )
}

pub fn resolve_hc_path_in(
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

pub fn json_line(value: &Value) -> String {
    let mut s = value.to_string();
    s.push('\n');
    s
}

/// One selection policy for request, heartbeat, subscription and passive reads.
/// A configured binary owns discovery; explicit socket targets never fall back
/// to another instance. The connection key also invalidates stale cached RPCs.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct HerdrTarget {
    pub configured: String,
    pub direct: Option<PathBuf>,
    pub explicit_socket: Option<PathBuf>,
    pub session: Option<String>,
}

impl HerdrTarget {
    pub fn current(configured: &str) -> Self {
        Self::select(configured, |key| std::env::var(key).ok())
    }
    pub fn select(configured: &str, get: impl Fn(&str) -> Option<String>) -> Self {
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
    pub fn configure_hc_environment(&self, cmd: &mut std::process::Command) {
        cmd.env_remove("HC_SESSION").env_remove("HC_SOCKET");
        if let Some(session) = &self.session { cmd.env("HC_SESSION", session); }
        if let Some(socket) = &self.explicit_socket { cmd.env("HC_SOCKET", socket); }
    }
    pub fn matches(&self, conn: &RpcConn) -> bool {
        conn.target == *self && conn.alive.load(Ordering::Acquire)
    }
}

pub fn selected_socket(get: impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let value = |key: &str| get(key).map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
    if let Some(path) = value("HC_SOCKET") { return Some(path.into()); }
    if value("HC_SESSION").is_some() { return None; }
    value("HERDR_SOCKET_PATH").or_else(|| value("HERDR_SOCKET")).map(PathBuf::from)
}

pub fn default_herdr_socket(session: Option<&str>, value: impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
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

pub fn spawn_conn(hc_path: &Path, target: &HerdrTarget) -> Result<tokio::process::Child, String> {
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

pub async fn write_and_flush(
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

pub async fn open_direct(path: &Path) -> Result<HerdrIo, String> {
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

pub async fn read_json_line(io: &mut HerdrIo, timeout_secs: u64) -> Result<Option<Value>, String> {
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

pub async fn handshake(io: &mut HerdrIo) -> Result<(), String> {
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

pub fn validate_hello(val: &Value) -> Result<(), String> {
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
pub async fn connect_direct_target(target: &HerdrTarget) -> Result<HerdrIo, String> {
    let path = target.direct.as_ref().ok_or("Herdr 目标需要 hc，当前没有可复用连接")?;
    let mut io = open_direct(path).await?;
    handshake(&mut io).await?;
    Ok(io)
}

pub async fn connect_herdr(target: &HerdrTarget) -> Result<HerdrIo, String> {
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

pub async fn connect_stdio(hc_path: &Path, target: &HerdrTarget) -> Result<HerdrIo, String> {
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

pub async fn spawn_events_conn(target: &HerdrTarget) -> Result<HerdrIo, String> {
    let io = connect_herdr(target).await?;
    subscribe_events(io, Duration::from_secs(10)).await
}

// The caller matches numeric IDs before handing a reply to this decoder.
pub fn rpc_result(mut reply: Value) -> Result<Value, String> {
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

pub async fn subscribe_events(mut io: HerdrIo, deadline: Duration) -> Result<HerdrIo, String> {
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
    pub async fn call(
        &self,
        conn: &RpcConn,
        method: &str,
        params: Value,
        timeout: impl Into<Option<Duration>>,
    ) -> Result<Value, String> {
        self.call_with_policy(conn, method, params, timeout, true).await
    }

    pub async fn call_with_policy(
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

    pub fn start_rpc(io: HerdrIo, target: HerdrTarget) -> RpcConn {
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

    pub async fn request(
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

    pub async fn connection(&self, target: &HerdrTarget, method: &str, params: &Value) -> Result<RpcConn, String> {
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
    pub async fn passive_terminal_list(&self, target: &HerdrTarget) -> Result<Vec<Value>, String> {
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

    pub async fn stop_watch(&self, expected: Option<&str>) {
        let mut guard = self.watch.lock().await;
        if expected.is_some_and(|id| guard.as_ref().is_none_or(|watch| watch.id != id)) {
            return;
        }
        if let Some(handle) = guard.take() {
            handle.join.abort();
        }
    }

    pub async fn start_watch(&self, app: AppHandle, terminal: String, instance_id: String, id: String) {
        let mut guard = self.watch.lock().await;
        if let Some(previous) = guard.take() {
            previous.join.abort();
        }
        let join = tokio::spawn(watch_loop(app, terminal, instance_id, id.clone()));
        *guard = Some(WatchHandle { id, join });
    }
}

pub async fn events_loop(app: AppHandle) {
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

pub async fn watch_loop(app: AppHandle, terminal: String, instance_id: String, watch_id: String) {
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

