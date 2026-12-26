//! Herdr owns the lifetime of the relay terminal; ACP never traverses the PTY.
//! The current Astrism instance supplies a single-use authenticated loopback
//! endpoint. The relay forwards only the agent's private stdout/stdin; it exits
//! on owner disconnect to avoid leaving an unreviewed turn running.
use super::{herdr_request, hide_console, inject_proxy_env, inject_widened_path, AppState};
use base64::{engine::general_purpose::STANDARD, Engine};
use ring::{
    hmac,
    rand::{SecureRandom, SystemRandom},
};
use serde_json::{json, Value};
use std::{io, path::Path, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt, BufReader},
    net::{
        tcp::{OwnedReadHalf, OwnedWriteHalf},
        TcpListener, TcpStream,
    },
    process::Command,
    time::{timeout, Instant},
};

const TOKEN_ENV: &str = "ASTRISM_ACP_RELAY_TOKEN";
const BOOT: Duration = Duration::from_secs(12);
const AUTH: Duration = Duration::from_secs(2);
pub(crate) const RELAY_PANEL: &str = "astrism-acp";
pub(crate) const MAX_FRAME: usize = 30 * 1024 * 1024;
const MAX_HANDSHAKE: usize = 64 * 1024;

pub(crate) type Reader = Frames<BufReader<OwnedReadHalf>>;

pub(crate) struct Relay {
    pub(crate) reader: Reader,
    pub(crate) writer: OwnedWriteHalf,
    terminal: Option<String>,
    label: String,
}

/// Only an identity and non-consuming socket observation, never auth material
/// or a protocol frame. Kept internal to correlate with the Herdr snapshot.
pub(crate) struct RelayStatus {
    pub terminal: Option<String>,
    pub label: String,
    pub wire: &'static str,
}

impl Relay {
    #[cfg(test)]
    pub(crate) fn fixture(stream: TcpStream) -> Self {
        let (reader, writer) = stream.into_split();
        Self {
            reader: Frames::new(BufReader::new(reader), MAX_FRAME),
            writer,
            terminal: None,
            label: String::new(),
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
        RelayStatus { terminal: self.terminal.clone(), label: self.label.clone(), wire }
    }

    /// The relay drops its socket only after killing/reaping the child. An
    /// orderly half-close lets it finish that cleanup before the next turn.
    pub(crate) async fn close(&mut self, state: &AppState) -> bool {
        let closed = timeout(Duration::from_secs(3), async {
            self.writer.shutdown().await?;
            io_copy(&mut self.reader.input, &mut tokio::io::sink()).await
        })
        .await
        .is_ok_and(|result| result.is_ok());
        if closed {
            return true;
        }
        let Some(address) = self.terminal.as_ref() else {
            return false;
        };
        let params = json!({"terminal":address});
        let info = match herdr_request(state, "terminal.get", params.clone(), AUTH).await {
            Ok(info) => info,
            Err(_) => {
                return herdr_request(state, "terminal.list", json!({"all": true}), AUTH)
                    .await
                    .ok()
                    .and_then(|value| {
                        value["terminals"].as_array().map(|entries| {
                            !entries.iter().any(|t| t["labels"]["relay"] == self.label)
                        })
                    })
                    .unwrap_or(false)
            }
        };
        if info["labels"]["panel"] != RELAY_PANEL || info["labels"]["relay"] != self.label {
            return false; // address can be reused after a Herdr restart
        }
        info["state"] == "finished"
            || herdr_request(state, "terminal.rm", params, AUTH)
                .await
                .is_ok()
    }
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
        b"Astrism ACP relay v1\0".as_slice(),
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

fn decode_secret(text: &str) -> Result<[u8; 32], String> {
    STANDARD
        .decode(text)
        .ok()
        .and_then(|b| b.try_into().ok())
        .ok_or_else(|| "ACP 本地认证失败".into())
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

async fn auth_relay(stream: TcpStream, secret: &[u8], argv: &[String]) -> Result<Relay, String> {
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
        }),
    )
    .await?;
    // Ignore unauthenticated connections in launch(). Once authenticated the
    // relay owns an ACP process only, no prompt has been sent yet.
    let ready = reader.read().await?;
    if ready["ready"] != true {
        return Err("无法启动 ACP CLI".into());
    }
    reader.limit = MAX_FRAME;
    Ok(Relay {
        reader,
        writer,
        terminal: None,
        label: String::new(),
    })
}

pub(crate) async fn launch(state: &AppState, cwd: &str, argv: &[String]) -> Result<Relay, String> {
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
    let params = json!({
        "argv": [exe, "--astrism-acp-relay", &port.to_string()],
        "cwd": cwd,
        "env": { (TOKEN_ENV): STANDARD.encode(secret) },
        "labels": { "panel": RELAY_PANEL, "relay": label },
        "keep": true, "rm": true, "no_parent": true, "no_notify": true,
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
        match timeout(remaining.min(AUTH), auth_relay(stream, &secret, argv)).await {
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

async fn relay(port: u16, secret: [u8; 32]) -> Result<(), String> {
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
    let (program, args) = argv.split_first().ok_or("ACP 启动命令为空")?;
    if !Path::new(program).is_absolute() || !Path::new(program).is_file() {
        return Err("ACP 需要可验证的本地可执行文件".into());
    }

    let mut cmd = Command::new(program);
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
    let mut input = child.stdin.take().ok_or("无法写入 ACP CLI")?;
    let mut output = child.stdout.take().ok_or("无法读取 ACP CLI")?;
    write_packet(&mut writer, &json!({"ready": true})).await?;

    // Both streams can carry requests. The Herdr terminal never receives ACP
    // traffic, authentication data, model prompts, or tool arguments.
    tokio::select! {
        _ = io_copy(&mut reader.input, &mut input) => {},
        _ = io_copy(&mut output, &mut writer) => {},
        _ = child.wait() => {},
    }
    let _ = child.kill().await;
    let _ = child.wait().await;
    Ok(())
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
        let mut peer = TcpStream::connect(listener.local_addr().unwrap()).await.unwrap();
        let (socket, _) = listener.accept().await.unwrap();
        let mut relay = Relay::fixture(socket);
        assert_eq!(relay.status_snapshot().wire, "no_disconnect_observed");
        let packet = json!({"jsonrpc":"2.0","id":12,"result":{"ok":true}});
        write_packet(&mut peer, &packet).await.unwrap();
        relay.reader.input.get_ref().readable().await.unwrap();
        assert_eq!(relay.status_snapshot().wire, "unread_data");
        assert_eq!(relay.reader.read().await.unwrap(), packet);
        peer.shutdown().await.unwrap();
        // Readiness can be stale after draining a frame; poll again after
        // the FIN is delivered, without ever taking a protocol byte.
        timeout(Duration::from_secs(2), async {
            loop {
                if relay.status_snapshot().wire == "disconnected" { break; }
                tokio::task::yield_now().await;
            }
        }).await.unwrap();
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn real_relay_preserves_child_stdio_and_exits_on_owner_shutdown() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let secret = [8; 32];
        let task = tokio::spawn(relay(port, secret));
        let (stream, _) = listener.accept().await.unwrap();
        let argv = vec![
            "/bin/sh".into(), "-c".into(),
            "while IFS= read -r line; do printf 'stderr noise\\n' >&2; printf '%s\\n' \"$line\"; done".into(),
        ];
        let mut conn = auth_relay(stream, &secret, &argv).await.unwrap();
        for id in [1, 2] {
            let packet = json!({"jsonrpc":"2.0","id":id,"method":"test","params":{"text":"a\nb"}});
            write_packet(&mut conn.writer, &packet).await.unwrap();
            assert_eq!(conn.reader.read().await.unwrap(), packet);
        }
        conn.writer.shutdown().await.unwrap();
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
