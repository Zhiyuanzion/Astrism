//! Herdr owns the lifetime of the relay terminal; ACP never traverses the PTY.
//! Each keep-alive relay binds its own loopback listener inside Herdr and keeps
//! the ACP child process alive across Astrism disconnects/restarts until
//! explicitly shut down or the child exits.
use super::{herdr_request, hide_console, inject_proxy_env, inject_widened_path, AppState};
use base64::{engine::general_purpose::STANDARD, Engine};
use ring::{
    hmac,
    rand::{SecureRandom, SystemRandom},
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashMap},
    io,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{LazyLock, Mutex},
    time::Duration,
};
use tokio::{
    io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt, BufReader},
    net::{
        tcp::{OwnedReadHalf, OwnedWriteHalf},
        TcpListener, TcpStream,
    },
    process::{Child, ChildStdin, ChildStdout, Command},
    time::{timeout, Instant},
};

const TOKEN_ENV: &str = "ASTRISM_ACP_RELAY_TOKEN";
const BOOT: Duration = Duration::from_secs(12);
const AUTH: Duration = Duration::from_secs(2);
pub(crate) const RELAY_PANEL: &str = "astrism-acp";
pub(crate) const MAX_FRAME: usize = 30 * 1024 * 1024;
const MAX_HANDSHAKE: usize = 64 * 1024;
static REGISTRY_LOCK: LazyLock<Mutex<()>> = LazyLock::new(Mutex::default);

pub(crate) type Reader = Frames<BufReader<OwnedReadHalf>>;

pub(crate) struct Relay {
    pub(crate) reader: Reader,
    pub(crate) writer: OwnedWriteHalf,
    pub(crate) port: u16,
    pub(crate) secret: [u8; 32],
    pub(crate) terminal: Option<String>,
    pub(crate) label: String,
    pub(crate) keep_alive: bool,
}

/// Persisted keep-alive relay metadata stored locally (never inside Herdr labels)
/// so Astrism can reattach to a live Herdr-managed ACP process after restart.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct RelayRecord {
    pub panel_id: String,
    pub agent: String,
    pub cwd: String,
    pub argv: Vec<String>,
    pub port: u16,
    pub secret: String,
    pub terminal: Option<String>,
    pub label: String,
    pub native_session: String,
    pub next_id: u64,
    pub caps: Value,
    pub config: Value,
    pub modes: Value,
    pub steering: bool,
    pub system_sent: Option<String>,
}

/// Only an identity and non-consuming socket observation, never auth material
/// or a protocol frame. Kept internal to correlate with the Herdr snapshot.
pub(crate) struct RelayStatus {
    pub terminal: Option<String>,
    pub label: String,
    pub wire: &'static str,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct LaunchMeta<'a> {
    pub session_id: Option<&'a str>,
    pub agent: Option<&'a str>,
    pub keep_alive: bool,
}

impl Relay {
    #[cfg(test)]
    pub(crate) fn fixture(stream: TcpStream) -> Self {
        let (reader, writer) = stream.into_split();
        Self {
            reader: Frames::new(BufReader::new(reader), MAX_FRAME),
            writer,
            port: 0,
            secret: [0; 32],
            terminal: None,
            label: String::new(),
            keep_alive: false,
        }
    }

    /// Called only while the idle relay cache is locked; never competes with
    /// the active controller for bytes. EOF is evidence of disconnect. Pending
    /// readiness is not a ping or proof of a healthy remote model connection.
    pub(crate) fn status_snapshot(&mut self) -> RelayStatus {
        let wire = if !self.reader.input.buffer().is_empty() || !self.reader.frame.is_empty() {
            "unread_data"
        } else {
            let mut bytes = [0u8; 1];
            let mut buf = tokio::io::ReadBuf::new(&mut bytes);
            let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
            match self.reader.input.get_mut().poll_peek(&mut cx, &mut buf) {
                std::task::Poll::Ready(Ok(0)) | std::task::Poll::Ready(Err(_)) => "disconnected",
                std::task::Poll::Ready(Ok(_)) => "unread_data",
                std::task::Poll::Pending => "no_disconnect_observed",
            }
        };
        RelayStatus {
            terminal: self.terminal.clone(),
            label: self.label.clone(),
            wire,
        }
    }

    /// Explicitly terminate the relay and its child process. Unlike simply
    /// dropping the socket (which leaves a keep-alive relay running in Herdr),
    /// this sends an authenticated shutdown command and falls back to Herdr
    /// `terminal.rm` if the socket is unreachable.
    pub(crate) async fn close(&mut self, state: &AppState) -> bool {
        if self.keep_alive && self.port != 0 {
            let _ = send_shutdown(self.port, &self.secret).await;
        }
        let closed = timeout(Duration::from_secs(3), async {
            let _ = self.writer.shutdown().await;
            io_copy(&mut self.reader.input, &mut tokio::io::sink()).await
        })
        .await
        .is_ok_and(|result| result.is_ok());
        if closed {
            return true;
        }
        remove_herdr_terminal(state, self.terminal.as_deref(), &self.label).await
    }
}

async fn remove_herdr_terminal(state: &AppState, address: Option<&str>, label: &str) -> bool {
    let Some(address) = address else {
        return false;
    };
    let params = json!({"terminal": address});
    let info = match herdr_request(state, "terminal.get", params.clone(), AUTH).await {
        Ok(info) => info,
        Err(_) => {
            return herdr_request(state, "terminal.list", json!({"all": true}), AUTH)
                .await
                .ok()
                .and_then(|value| {
                    value["terminals"].as_array().map(|entries| {
                        !entries.iter().any(|t| t["labels"]["relay"] == label)
                    })
                })
                .unwrap_or(false);
        }
    };
    if info["labels"]["panel"] != RELAY_PANEL || info["labels"]["relay"] != label {
        return false; // address can be reused after a Herdr restart
    }
    info["state"] == "finished"
        || herdr_request(state, "terminal.rm", params, AUTH)
            .await
            .is_ok()
}

pub(crate) async fn shutdown_record(state: &AppState, record: &RelayRecord) -> bool {
    if let Ok(secret) = decode_secret(&record.secret) {
        if record.port != 0 && send_shutdown(record.port, &secret).await.is_ok() {
            return true;
        }
    }
    remove_herdr_terminal(state, record.terminal.as_deref(), &record.label).await
}

fn registry_path(state: &AppState) -> PathBuf {
    state.agent_sessions_path.with_file_name("acp-relays.json")
}

fn read_registry(path: &Path) -> HashMap<String, RelayRecord> {
    let Ok(bytes) = std::fs::read(path) else {
        return HashMap::new();
    };
    serde_json::from_slice(&bytes).unwrap_or_default()
}

fn write_registry(path: &Path, map: &HashMap<String, RelayRecord>) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(bytes) = serde_json::to_vec_pretty(map) {
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, &bytes).is_ok() {
            if std::fs::rename(&tmp, path).is_err() {
                let _ = std::fs::write(path, &bytes);
                let _ = std::fs::remove_file(&tmp);
            }
        }
    }
}

pub(crate) fn save_record(state: &AppState, record: RelayRecord) {
    let path = registry_path(state);
    let Ok(_guard) = REGISTRY_LOCK.lock() else {
        return;
    };
    let mut map = read_registry(&path);
    map.insert(record.panel_id.clone(), record);
    write_registry(&path, &map);
}

pub(crate) fn load_record(state: &AppState, panel_id: &str) -> Option<RelayRecord> {
    let path = registry_path(state);
    let Ok(_guard) = REGISTRY_LOCK.lock() else {
        return None;
    };
    read_registry(&path).remove(panel_id)
}

pub(crate) fn take_record(state: &AppState, panel_id: &str) -> Option<RelayRecord> {
    let path = registry_path(state);
    let Ok(_guard) = REGISTRY_LOCK.lock() else {
        return None;
    };
    let mut map = read_registry(&path);
    let removed = map.remove(panel_id);
    if removed.is_some() {
        write_registry(&path, &map);
    }
    removed
}

pub(crate) fn take_records_for_agent(state: &AppState, agent: &str) -> Vec<RelayRecord> {
    let path = registry_path(state);
    let Ok(_guard) = REGISTRY_LOCK.lock() else {
        return Vec::new();
    };
    let mut map = read_registry(&path);
    let keys: Vec<String> = map
        .iter()
        .filter(|(_, rec)| rec.agent == agent)
        .map(|(k, _)| k.clone())
        .collect();
    let mut removed = Vec::with_capacity(keys.len());
    for k in keys {
        if let Some(rec) = map.remove(&k) {
            removed.push(rec);
        }
    }
    if !removed.is_empty() {
        write_registry(&path, &map);
    }
    removed
}

pub(crate) fn take_all_records(state: &AppState) -> Vec<RelayRecord> {
    let path = registry_path(state);
    let Ok(_guard) = REGISTRY_LOCK.lock() else {
        return Vec::new();
    };
    let mut map = read_registry(&path);
    if map.is_empty() {
        return Vec::new();
    }
    let removed: Vec<RelayRecord> = map.drain().map(|(_, rec)| rec).collect();
    write_registry(&path, &map);
    removed
}

pub(crate) async fn shutdown_all_relays(state: &AppState) -> usize {
    let records = take_all_records(state);
    let mut stopped = 0usize;
    for rec in records {
        if shutdown_record(state, &rec).await {
            stopped += 1;
        }
    }
    stopped
}

/// A cancellation-safe, bounded newline-delimited JSON reader. A partially
/// read frame is kept across select! branches and reused on the next poll.
pub(crate) struct Frames<R> {
    input: R,
    frame: Vec<u8>,
    limit: usize,
}

impl<R: AsyncBufRead + Unpin> Frames<R> {
    fn new(input: R, limit: usize) -> Self {
        Self {
            input,
            frame: Vec::new(),
            limit,
        }
    }

    pub(crate) async fn read(&mut self) -> Result<Value, String> {
        loop {
            let available = self
                .input
                .fill_buf()
                .await
                .map_err(|_| "ACP 连接读取失败")?;
            if available.is_empty() {
                return Err("ACP 连接已断开".into());
            }
            let newline = available.iter().position(|b| *b == b'\n');
            let n = newline.map_or(available.len(), |pos| pos + 1);
            if self.frame.len().saturating_add(n) > self.limit {
                return Err("ACP 消息超过大小限制".into());
            }
            self.frame.extend_from_slice(&available[..n]);
            self.input.consume(n);
            if newline.is_some() {
                let frame = std::mem::take(&mut self.frame);
                if frame.iter().all(u8::is_ascii_whitespace) {
                    continue;
                }
                return serde_json::from_slice(&frame)
                    .map_err(|_| "ACP 返回了无效的 JSON 消息".into());
            }
        }
    }
}

fn random() -> Result<[u8; 32], String> {
    let mut bytes = [0; 32];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| "无法初始化 ACP 本地认证")?;
    Ok(bytes)
}

fn proof_data(role: &[u8], client_nonce: &[u8], relay_nonce: &[u8]) -> Vec<u8> {
    [
        b"Astrism ACP relay v2\0".as_slice(),
        role,
        client_nonce,
        relay_nonce,
    ]
    .concat()
}

fn make_proof(secret: &[u8], role: &[u8], a: &[u8], b: &[u8]) -> String {
    let key = hmac::Key::new(hmac::HMAC_SHA256, secret);
    STANDARD.encode(hmac::sign(&key, &proof_data(role, a, b)))
}

fn check_proof(
    secret: &[u8],
    role: &[u8],
    a: &[u8],
    b: &[u8],
    proof: &Value,
) -> Result<(), String> {
    let proof = decode_secret(proof.as_str().unwrap_or_default())?;
    let key = hmac::Key::new(hmac::HMAC_SHA256, secret);
    hmac::verify(&key, &proof_data(role, a, b), &proof).map_err(|_| "ACP 本地认证失败".into())
}

pub(crate) fn decode_secret(text: &str) -> Result<[u8; 32], String> {
    STANDARD
        .decode(text)
        .ok()
        .and_then(|b| b.try_into().ok())
        .ok_or_else(|| "ACP 本地认证失败".into())
}

pub(crate) fn encode_secret(secret: &[u8; 32]) -> String {
    STANDARD.encode(secret)
}

pub(crate) async fn write_packet(
    writer: &mut (impl AsyncWrite + Unpin),
    packet: &Value,
) -> Result<(), String> {
    let mut bytes = serde_json::to_vec(packet).map_err(|_| "ACP 请求无法编码")?;
    if bytes.len() >= MAX_FRAME {
        return Err("ACP 请求超过大小限制".into());
    }
    bytes.push(b'\n');
    timeout(Duration::from_secs(8), async {
        writer.write_all(&bytes).await?;
        writer.flush().await
    })
    .await
    .map_err(|_| "ACP 请求写入超时")?
    .map_err(|_| "ACP 请求未确认送达".to_string())
}

async fn auth_bootstrap(
    stream: TcpStream,
    secret: &[u8; 32],
    argv: &[String],
    env: Option<&BTreeMap<String, String>>,
    keep_alive: bool,
) -> Result<Relay, String> {
    let (reader, mut writer) = stream.into_split();
    let mut reader = Frames::new(BufReader::new(reader), MAX_HANDSHAKE);
    let client_nonce = random()?;
    write_packet(
        &mut writer,
        &json!({"nonce": STANDARD.encode(client_nonce)}),
    )
    .await?;
    let res = reader.read().await?;
    let relay_nonce = decode_secret(res["nonce"].as_str().unwrap_or_default())?;
    check_proof(secret, b"relay", &client_nonce, &relay_nonce, &res["proof"])?;
    write_packet(
        &mut writer,
        &json!({
            "proof": make_proof(secret, b"client", &client_nonce, &relay_nonce),
            "argv": argv,
            "env": env,
            "keep_alive": keep_alive,
        }),
    )
    .await?;
    let ready = reader.read().await?;
    if ready["ready"] != true {
        return Err("无法启动 ACP CLI".into());
    }
    let port = ready["port"]
        .as_u64()
        .and_then(|p| u16::try_from(p).ok())
        .unwrap_or(0);
    reader.limit = MAX_FRAME;
    Ok(Relay {
        reader,
        writer,
        port,
        secret: *secret,
        terminal: None,
        label: String::new(),
        keep_alive,
    })
}

async fn client_handshake(
    port: u16,
    secret: &[u8; 32],
    action: &str,
) -> Result<(Reader, OwnedWriteHalf), String> {
    let stream = timeout(AUTH, TcpStream::connect(("127.0.0.1", port)))
        .await
        .map_err(|_| "ACP 保活通道连接超时")?
        .map_err(|_| "ACP 保活通道不可达")?;
    let (reader, mut writer) = stream.into_split();
    let mut reader = Frames::new(BufReader::new(reader), MAX_HANDSHAKE);
    let client_nonce = random()?;
    write_packet(
        &mut writer,
        &json!({"nonce": STANDARD.encode(client_nonce)}),
    )
    .await?;
    let res = timeout(AUTH, reader.read())
        .await
        .map_err(|_| "ACP 保活认证超时")??;
    let relay_nonce = decode_secret(res["nonce"].as_str().unwrap_or_default())?;
    check_proof(secret, b"relay", &client_nonce, &relay_nonce, &res["proof"])?;
    write_packet(
        &mut writer,
        &json!({
            "proof": make_proof(secret, b"client", &client_nonce, &relay_nonce),
            "action": action,
        }),
    )
    .await?;
    let reply = timeout(AUTH, reader.read())
        .await
        .map_err(|_| "ACP 保活响应超时")??;
    if reply["ready"] != true && reply["ok"] != true {
        return Err("ACP 保活通道拒绝连接".into());
    }
    reader.limit = MAX_FRAME;
    Ok((reader, writer))
}

async fn send_shutdown(port: u16, secret: &[u8; 32]) -> Result<(), String> {
    let _ = client_handshake(port, secret, "shutdown").await?;
    Ok(())
}

/// Reattach to an existing keep-alive relay running inside Herdr.
pub(crate) async fn reattach(state: &AppState, record: &RelayRecord) -> Result<Relay, String> {
    if record.port == 0 {
        return Err("ACP 保活端口无效".into());
    }
    // Verify the Herdr terminal is still alive and owned by this relay before
    // connecting, so a recycled ephemeral port can never be mistaken for it.
    if let Some(address) = record.terminal.as_deref() {
        let info = herdr_request(state, "terminal.get", json!({"terminal": address}), AUTH)
            .await
            .map_err(|_| "Herdr 保活终端已不存在")?;
        if info["state"] != "live"
            || info["labels"]["panel"] != RELAY_PANEL
            || info["labels"]["relay"] != record.label
        {
            return Err("Herdr 保活终端已结束".into());
        }
    }
    let secret = decode_secret(&record.secret)?;
    let (reader, writer) = client_handshake(record.port, &secret, "attach").await?;
    Ok(Relay {
        reader,
        writer,
        port: record.port,
        secret,
        terminal: record.terminal.clone(),
        label: record.label.clone(),
        keep_alive: true,
    })
}

pub(crate) async fn launch(
    state: &AppState,
    cwd: &str,
    argv: &[String],
    registry: Option<&crate::models::RegistryInstall>,
    meta: LaunchMeta<'_>,
) -> Result<Relay, String> {
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .map_err(|_| "无法创建 ACP 本地通道")?;
    let port = listener
        .local_addr()
        .map_err(|_| "无法取得 ACP 本地端口")?
        .port();
    let secret = random()?;
    let label = STANDARD.encode(random()?);
    let exe = std::env::current_exe().map_err(|_| "无法定位 Astrism 程序")?;
    let exe = exe.to_str().ok_or("Astrism 程序路径无法编码")?;
    let package_dir;
    let launch_cwd = if let Some(reg) = registry.filter(|reg| reg.distribution != "binary") {
        package_dir = super::registry_root()?.join(&reg.directory);
        package_dir.to_str().ok_or("ACP 安装路径无法编码")?
    } else {
        cwd
    };
    let mut labels = json!({
        "panel": RELAY_PANEL,
        "relay": label,
    });
    if let Some(sid) = meta.session_id {
        labels["session"] = json!(sid);
    }
    if let Some(agent) = meta.agent {
        labels["agent"] = json!(agent);
    }
    let params = json!({
        "argv": [exe, "--astrism-acp-relay", &port.to_string()],
        "cwd": launch_cwd,
        "env": { (TOKEN_ENV): STANDARD.encode(secret) },
        "labels": labels,
        "keep": true,
        "rm": true,
        "no_parent": true,
        "no_notify": true,
    });
    let terminal = herdr_request(state, "terminal.run", params, BOOT)
        .await
        .map_err(|_| "Herdr 无法启动 ACP 后台进程")?;
    let address = terminal["address"].as_str().map(str::to_string);
    let deadline = Instant::now() + BOOT;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        let (stream, addr) = timeout(remaining, listener.accept())
            .await
            .map_err(|_| "Herdr ACP 连接超时")?
            .map_err(|_| "Herdr ACP 本地连接失败")?;
        if !addr.ip().is_loopback() {
            continue;
        }
        match timeout(
            remaining.min(AUTH),
            auth_bootstrap(
                stream,
                &secret,
                argv,
                registry.map(|r| &r.env),
                meta.keep_alive,
            ),
        )
        .await
        {
            Ok(Ok(mut relay)) => {
                relay.terminal = address;
                relay.label = label;
                return Ok(relay);
            }
            // This response is reachable only after the relay's proof verifies.
            Ok(Err(error)) if error == "无法启动 ACP CLI" => return Err(error),
            _ => {}
        }
    }
}

enum ClientAction {
    Attach(BufReader<OwnedReadHalf>, OwnedWriteHalf),
    Shutdown,
}

async fn accept_client(stream: TcpStream, secret: &[u8; 32]) -> Result<ClientAction, String> {
    let (reader, mut writer) = stream.into_split();
    let mut reader = Frames::new(BufReader::new(reader), MAX_HANDSHAKE);
    let request = timeout(AUTH, reader.read())
        .await
        .map_err(|_| "ACP 重连认证超时")??;
    let client_nonce = decode_secret(request["nonce"].as_str().unwrap_or_default())?;
    let relay_nonce = random()?;
    write_packet(
        &mut writer,
        &json!({
            "nonce": STANDARD.encode(relay_nonce),
            "proof": make_proof(secret, b"relay", &client_nonce, &relay_nonce),
        }),
    )
    .await?;
    let reply = timeout(AUTH, reader.read())
        .await
        .map_err(|_| "ACP 重连认证超时")??;
    check_proof(secret, b"client", &client_nonce, &relay_nonce, &reply["proof"])?;
    match reply["action"].as_str() {
        Some("shutdown") => {
            let _ = write_packet(&mut writer, &json!({"ok": true})).await;
            Ok(ClientAction::Shutdown)
        }
        Some("attach") => {
            write_packet(&mut writer, &json!({"ready": true, "attached": true})).await?;
            Ok(ClientAction::Attach(reader.input, writer))
        }
        _ => Err("无效的 ACP 保活操作".into()),
    }
}

/// Read one newline-delimited line up to `MAX_FRAME` bytes. Returns `Ok(0)` on EOF.
async fn read_bounded_line(
    reader: &mut (impl AsyncBufRead + Unpin),
    buf: &mut Vec<u8>,
) -> io::Result<usize> {
    buf.clear();
    loop {
        let available = reader.fill_buf().await?;
        if available.is_empty() {
            return Ok(buf.len());
        }
        let newline = available.iter().position(|b| *b == b'\n');
        let n = newline.map_or(available.len(), |pos| pos + 1);
        if buf.len().saturating_add(n) > MAX_FRAME {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "frame exceeds MAX_FRAME",
            ));
        }
        buf.extend_from_slice(&available[..n]);
        reader.consume(n);
        if newline.is_some() {
            return Ok(buf.len());
        }
    }
}

async fn pump_relay(
    listener: TcpListener,
    secret: [u8; 32],
    keep_alive: bool,
    mut child: Child,
    mut child_in: ChildStdin,
    child_out: ChildStdout,
    initial_client: (BufReader<OwnedReadHalf>, OwnedWriteHalf),
) -> Result<(), String> {
    let mut child_out = BufReader::new(child_out);
    let mut active: Option<(BufReader<OwnedReadHalf>, OwnedWriteHalf)> = Some(initial_client);
    let mut c2p_buf = Vec::with_capacity(4096);
    let mut p2c_buf = Vec::with_capacity(4096);

    loop {
        if let Some((mut client_r, mut client_w)) = active.take() {
            let mut keep_running = true;
            let mut next_client: Option<(BufReader<OwnedReadHalf>, OwnedWriteHalf)> = None;
            loop {
                tokio::select! {
                    biased;
                    res = read_bounded_line(&mut client_r, &mut c2p_buf) => {
                        match res {
                            Ok(0) | Err(_) => {
                                // Client disconnected.
                                if !keep_alive {
                                    keep_running = false;
                                }
                                break;
                            }
                            Ok(_) => {
                                if child_in.write_all(&c2p_buf).await.is_err()
                                    || child_in.flush().await.is_err()
                                {
                                    keep_running = false;
                                    break;
                                }
                            }
                        }
                    }
                    res = read_bounded_line(&mut child_out, &mut p2c_buf) => {
                        match res {
                            Ok(0) | Err(_) => {
                                // Child exited.
                                keep_running = false;
                                break;
                            }
                            Ok(_) => {
                                if client_w.write_all(&p2c_buf).await.is_err()
                                    || client_w.flush().await.is_err()
                                {
                                    if !keep_alive {
                                        keep_running = false;
                                    }
                                    break;
                                }
                            }
                        }
                    }
                    accepted = listener.accept(), if keep_alive => {
                        if let Ok((stream, addr)) = accepted {
                            if addr.ip().is_loopback() {
                                match timeout(AUTH, accept_client(stream, &secret)).await {
                                    Ok(Ok(ClientAction::Shutdown)) => {
                                        keep_running = false;
                                        break;
                                    }
                                    Ok(Ok(ClientAction::Attach(r, w))) => {
                                        next_client = Some((r, w));
                                        break;
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                }
            }
            if !keep_running {
                break;
            }
            active = next_client;
        } else {
            // Detached keep-alive mode: child stays alive inside Herdr while
            // waiting for Astrism to reconnect or send shutdown.
            tokio::select! {
                biased;
                _ = child.wait() => {
                    break;
                }
                res = read_bounded_line(&mut child_out, &mut p2c_buf) => {
                    if matches!(res, Ok(0) | Err(_)) {
                        break;
                    }
                    // Drain any idle/unsolicited stdout so the child pipe never blocks.
                }
                accepted = listener.accept() => {
                    match accepted {
                        Ok((stream, addr)) if addr.ip().is_loopback() => {
                            match timeout(AUTH, accept_client(stream, &secret)).await {
                                Ok(Ok(ClientAction::Shutdown)) => break,
                                Ok(Ok(ClientAction::Attach(r, w))) => {
                                    active = Some((r, w));
                                }
                                _ => {}
                            }
                        }
                        Ok(_) => {}
                        Err(_) => break,
                    }
                }
            }
        }
    }

    let _ = child.kill().await;
    let _ = child.wait().await;
    Ok(())
}

async fn relay(port: u16, secret: [u8; 32]) -> Result<(), String> {
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .map_err(|_| "无法创建 ACP 保活监听端口")?;
    let listen_port = listener
        .local_addr()
        .map_err(|_| "无法获取 ACP 保活监听端口")?
        .port();

    let stream = timeout(AUTH, TcpStream::connect(("127.0.0.1", port)))
        .await
        .map_err(|_| "ACP 本地连接超时")?
        .map_err(|_| "ACP 本地连接已失效")?;
    let (reader, mut writer) = stream.into_split();
    let mut reader = Frames::new(BufReader::new(reader), MAX_HANDSHAKE);
    let request = timeout(AUTH, reader.read())
        .await
        .map_err(|_| "ACP 认证超时")??;
    let client_nonce = decode_secret(request["nonce"].as_str().unwrap_or_default())?;
    let relay_nonce = random()?;
    write_packet(
        &mut writer,
        &json!({
            "nonce": STANDARD.encode(relay_nonce),
            "proof": make_proof(&secret, b"relay", &client_nonce, &relay_nonce),
        }),
    )
    .await?;
    let launch = timeout(AUTH, reader.read())
        .await
        .map_err(|_| "ACP 认证超时")??;
    check_proof(
        &secret,
        b"client",
        &client_nonce,
        &relay_nonce,
        &launch["proof"],
    )?;
    let argv: Vec<String> =
        serde_json::from_value(launch["argv"].clone()).map_err(|_| "ACP 启动参数无效")?;
    let keep_alive = launch["keep_alive"].as_bool().unwrap_or(false);
    let (program, args) = argv.split_first().ok_or("ACP 启动命令为空")?;
    if !Path::new(program).is_absolute() || !Path::new(program).is_file() {
        return Err("ACP 需要可验证的本地可执行文件".into());
    }

    let env: Option<BTreeMap<String, String>> =
        serde_json::from_value(launch["env"].clone()).map_err(|_| "ACP 环境配置无效")?;
    let mut cmd = Command::new(program);
    if let Some(env) = env {
        cmd.envs(env);
    }
    cmd.args(args)
        .env_remove(TOKEN_ENV)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    hide_console(&mut cmd);
    inject_widened_path(&mut cmd);
    inject_proxy_env(&mut cmd);
    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(_) => {
            let _ = write_packet(&mut writer, &json!({"ready": false})).await;
            return Err("无法启动 ACP CLI".into());
        }
    };
    let input = child.stdin.take().ok_or("无法写入 ACP CLI")?;
    let output = child.stdout.take().ok_or("无法读取 ACP CLI")?;
    write_packet(&mut writer, &json!({"ready": true, "port": listen_port})).await?;

    pump_relay(
        listener,
        secret,
        keep_alive,
        child,
        input,
        output,
        (reader.input, writer),
    )
    .await
}

async fn io_copy(
    src: &mut (impl tokio::io::AsyncRead + Unpin),
    dst: &mut (impl AsyncWrite + Unpin),
) -> io::Result<u64> {
    tokio::io::copy(src, dst).await
}

/// Checked before Tauri or its single-instance manager opens.
pub(crate) fn run_sidecar() -> Option<bool> {
    let mut args = std::env::args_os().skip(1);
    if args.next().as_deref() != Some(std::ffi::OsStr::new("--astrism-acp-relay")) {
        return None;
    }
    let Some(port) = args
        .next()
        .and_then(|arg| arg.to_str()?.parse::<u16>().ok())
        .filter(|p| *p != 0)
    else {
        return Some(false);
    };
    let Some(secret) = std::env::var(TOKEN_ENV)
        .ok()
        .and_then(|s| decode_secret(&s).ok())
    else {
        return Some(false);
    };
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return Some(false);
    };
    Some(runtime.block_on(relay(port, secret)).is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn bounded_frames_keep_partial_messages_and_handle_crlf() {
        let (mut tx, rx) = tokio::io::duplex(128);
        let mut frames = Frames::new(BufReader::new(rx), 30);
        tx.write_all(b"{\"a\":").await.unwrap();
        assert!(timeout(Duration::from_millis(5), frames.read())
            .await
            .is_err());
        tx.write_all(b"1}\r\n{\"b\":2}\n").await.unwrap();
        assert_eq!(frames.read().await.unwrap(), json!({"a":1}));
        assert_eq!(frames.read().await.unwrap(), json!({"b":2}));
        tx.write_all(&[b'a'; 31]).await.unwrap();
        assert!(frames.read().await.unwrap_err().contains("大小"));
    }

    #[tokio::test]
    async fn status_peek_never_consumes_protocol_and_observes_eof() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let mut peer = TcpStream::connect(listener.local_addr().unwrap())
            .await
            .unwrap();
        let (socket, _) = listener.accept().await.unwrap();
        let mut relay = Relay::fixture(socket);
        assert_eq!(relay.status_snapshot().wire, "no_disconnect_observed");
        let packet = json!({"jsonrpc":"2.0","id":12,"result":{"ok":true}});
        write_packet(&mut peer, &packet).await.unwrap();
        relay.reader.input.get_ref().readable().await.unwrap();
        assert_eq!(relay.status_snapshot().wire, "unread_data");
        assert_eq!(relay.reader.read().await.unwrap(), packet);
        peer.shutdown().await.unwrap();
        timeout(Duration::from_secs(2), async {
            loop {
                if relay.status_snapshot().wire == "disconnected" {
                    break;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn keep_alive_relay_survives_client_disconnect_and_reattaches() {
        let node = crate::commands::herdr::catalog::command_on_path("node")
            .expect("node required for relay keep-alive test");
        let script = "process.stdin.setEncoding('utf8');let buf='';process.stdin.on('data',c=>{buf+=c;let i;while((i=buf.indexOf('\\n'))>=0){const l=buf.slice(0,i);buf=buf.slice(i+1);if(l.trim())process.stdout.write(l+'\\n');}});";
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let secret = [7; 32];
        let task = tokio::spawn(relay(port, secret));
        let (stream, _) = listener.accept().await.unwrap();
        let argv = vec![node, "-e".into(), script.into()];
        let mut conn = auth_bootstrap(stream, &secret, &argv, None, true)
            .await
            .unwrap();
        assert_ne!(conn.port, 0);
        let listen_port = conn.port;

        // Round 1 over initial connection
        let p1 = json!({"jsonrpc":"2.0","id":1,"method":"ping"});
        write_packet(&mut conn.writer, &p1).await.unwrap();
        assert_eq!(conn.reader.read().await.unwrap(), p1);

        // Simulate Astrism restart: drop the connection without shutdown.
        drop(conn);
        tokio::time::sleep(Duration::from_millis(40)).await;
        assert!(!task.is_finished(), "keep-alive relay must stay alive after disconnect");

        // Reattach to the same live child process!
        let (mut r2, mut w2) = client_handshake(listen_port, &secret, "attach")
            .await
            .unwrap();
        let p2 = json!({"jsonrpc":"2.0","id":2,"method":"ping2"});
        write_packet(&mut w2, &p2).await.unwrap();
        assert_eq!(r2.read().await.unwrap(), p2);

        // Explicit shutdown terminates the relay and child cleanly.
        send_shutdown(listen_port, &secret).await.unwrap();
        timeout(Duration::from_secs(3), task)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
    }

    #[test]
    fn handshake_authenticates_both_roles() {
        let token = [9; 32];
        let a = [1; 32];
        let b = [2; 32];
        let reply = json!(make_proof(&token, b"relay", &a, &b));
        assert!(check_proof(&token, b"relay", &a, &b, &reply).is_ok());
        assert!(check_proof(&token, b"client", &a, &b, &reply).is_err());
        assert!(check_proof(&[8; 32], b"relay", &a, &b, &reply).is_err());
        assert!(check_proof(&token, b"relay", &b, &a, &reply).is_err());
    }
}
