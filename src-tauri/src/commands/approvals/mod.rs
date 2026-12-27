//! Per-turn, bidirectional local transports. Only the worker holding the child's
//! stdin can answer a request. UI events are invalidation signals, never grants.
//! No stored decisions, terminal scraping, command injection, or fallback to a
//! less restrictive transport if one of these clients cannot start.
pub(super) mod acp;
pub(crate) mod adapter_acp;
mod claude;
mod codex;
pub(super) mod fork;
#[cfg(test)]
mod local_cli;
#[cfg(test)]
mod tests;

use super::herdr::{find_agent_executable, AgentChatSession};
use crate::models::now_ms;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio::sync::{mpsc, oneshot};

const GONE: &str = "这条审批已结束或失效，不会重复提交。";
static NEXT: AtomicU64 = AtomicU64::new(1);
static PENDING: LazyLock<Mutex<HashMap<String, Entry>>> = LazyLock::new(Mutex::default);

#[derive(Clone, Serialize)]
pub struct Card {
    key: String,
    session_id: String,
    agent: String,
    title: String,
    cwd: String,
    action: String,
    detail: String,
    reason: String,
    scope: &'static str,
    can_allow: bool,
    can_session: bool,
    created_ms: u64,
}

struct Decision {
    key: String,
    allow: bool,
    session: bool,
    receipt: oneshot::Sender<Result<(), String>>,
}

struct Entry {
    card: Card,
    tx: mpsc::UnboundedSender<Decision>,
    submitting: bool,
}

#[tauri::command]
pub fn herdr_approvals_pending() -> Result<Vec<Card>, String> {
    let guard = PENDING.lock().map_err(|_| "无法载入待审批操作")?;
    let mut cards: Vec<_> = guard.values().map(|e| e.card.clone()).collect();
    cards.sort_by_key(|c| c.created_ms);
    Ok(cards)
}

/// A sanitized snapshot of the outstanding permission callbacks. The Stella
/// read-only query must never receive a Card's detail, command or callback key.
pub(crate) struct ApprovalStatus {
    pub session_id: String,
    pub agent: String,
    pub cwd: String,
    pub created_ms: u64,
    pub submitting: bool,
}
pub(crate) fn approval_status_snapshot(panel_ids: &HashSet<String>) -> Result<Vec<ApprovalStatus>, String> {
    let guard = PENDING.lock().map_err(|_| "审批状态不可用")?;
    Ok(guard.values().filter(|entry| panel_ids.contains(&entry.card.session_id) && !entry.tx.is_closed()).map(|entry| ApprovalStatus {
        session_id: entry.card.session_id.clone(),
        agent: entry.card.agent.clone(),
        cwd: entry.card.cwd.clone(),
        created_ms: entry.card.created_ms,
        submitting: entry.submitting,
    }).collect())
}

#[tauri::command]
pub async fn herdr_approval_resolve(
    session_id: String,
    key: String,
    allow: bool,
    session: Option<bool>,
) -> Result<(), String> {
    // Authorize only a currently outstanding callback from the same turn.
    // Neither protocol request IDs nor original tool arguments come from JS.
    let (receipt, ack) = oneshot::channel();
    {
        let mut guard = PENDING.lock().map_err(|_| "审批状态不可用")?;
        let item = guard
            .get_mut(&key)
            .filter(|e| e.card.session_id == session_id && !e.submitting)
            .ok_or(GONE)?;
        let session = session.unwrap_or(false);
        if (session && (!allow || !item.card.can_session)) || (allow && !session && !item.card.can_allow) {
            return Err("Agent 未提供该选项。".into());
        }
        item.tx
            .send(Decision {
                key,
                allow,
                session,
                receipt,
            })
            .map_err(|_| GONE)?;
        item.submitting = true;
    }
    // Only report success after a write + flush on that specific child's stdin.
    ack.await.map_err(|_| GONE)?
}

/// Approval for an in-process tool. The model cannot grant this, and the
/// temporary callback is removed when the owning turn is stopped or dropped.
pub(crate) async fn native_consent(
    app: &AppHandle, session: &AgentChatSession, action: &str, detail: &str,
) -> Result<bool, String> {
    if detail.len() > 128 * 1024 {
        return Err("原生工具审批参数过长，请拆分操作".into());
    }
    let now = now_ms();
    let key = format!("native-{}-{now}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
    let (tx, mut rx) = mpsc::unbounded_channel();
    let card = Card {
        key: key.clone(), session_id: session.id.clone(), agent: session.agent.clone(),
        title: session.title.clone(), cwd: session.cwd.clone(), action: action.into(),
        detail: detail.into(), reason: "Astrism Native 请求执行此项变更".into(),
        scope: "once", can_allow: true, can_session: false, created_ms: now,
    };
    PENDING.lock().map_err(|_| "审批状态不可用")?
        .insert(key.clone(), Entry { card, tx, submitting: false });
    struct PendingNative<'a> { app: &'a AppHandle, key: String }
    impl Drop for PendingNative<'_> {
        fn drop(&mut self) {
            if let Ok(mut pending) = PENDING.lock() { pending.remove(&self.key); }
            let _ = self.app.emit("herdr-approvals", ());
        }
    }
    let guard = PendingNative { app, key: key.clone() };
    let _ = app.emit("herdr-approvals", ());
    let decision = tokio::time::timeout(Duration::from_secs(300), rx.recv()).await
        .map_err(|_| "原生工具审批已超时，未执行")?.ok_or(GONE)?;
    if decision.key != key || decision.session {
        let _ = decision.receipt.send(Err(GONE.into()));
        return Err(GONE.into());
    }
    let allow = decision.allow;
    // The receipt is for recording this one-time consent, not tool success.
    drop(guard);
    let _ = decision.receipt.send(Ok(()));
    Ok(allow)
}

struct Request {
    id: Value,
    action: String,
    detail: String,
    reason: String,
    cwd: Option<String>,
    scope: &'static str,
    session: Option<Value>,
    accept: Option<Value>,
    decline: Value,
}

struct Callback {
    key: String,
    session: Option<Value>,
    accept: Option<Value>,
    decline: Value,
}

struct Turn<'a> {
    app: Option<&'a AppHandle>,
    session: &'a AgentChatSession,
    callbacks: HashMap<String, Callback>,
    seen: HashSet<String>,
    tx: mpsc::UnboundedSender<Decision>,
    outbox: Vec<Value>,
    /// Mirror of every `log` call so offline tests can assert on them.
    logs: Vec<(&'static str, String, Value)>,
    declined: bool,
    blocked_reason: Option<String>,
    started: Instant,
}

impl<'a> Turn<'a> {
    fn changed(&self) {
        if let Some(app) = self.app {
            let _ = app.emit("herdr-approvals", ());
        }
    }

    fn log(&mut self, kind: &'static str, content: &str, raw: Value) {
        if kind == "tool" {
            if let (Some(app), Some(name)) = (self.app, raw["toolName"].as_str()) {
                if raw["phase"] == "start" {
                    if let Err(err) = crate::agent_hooks::tool_with_args_checked_sync(
                        app,
                        self.session,
                        name,
                        &raw["args"],
                    ) {
                        self.blocked_reason = Some(err);
                        return;
                    }
                } else if raw["phase"] == "update" {
                    crate::agent_hooks::tool_builtin_only(app, self.session, name, &raw["args"]);
                }
            }
        }
        self.logs.push((kind, content.to_owned(), raw.clone()));
        if let Some(app) = self.app {
            let _ = app.emit(
                "herdr-log",
                json!({
                    "session_id": self.session.id, "kind": kind, "content": content,
                    "timestamp_ms": now_ms(), "raw": raw,
                }),
            );
        }
    }

    fn request(&mut self, req: Request) -> Result<(), String> {
        // JSON encoding intentionally distinguishes 5 from "5".
        let wire = req.id.to_string();
        if (!req.id.is_string() && !req.id.is_i64() && !req.id.is_u64())
            || !self.seen.insert(wire.clone())
        {
            return Err("代理返回了无效或重复的审批编号，已停止本轮。".into());
        }
        let now = now_ms();
        let key = format!(
            "{}-{}-{}",
            std::process::id(),
            now,
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let card = Card {
            key: key.clone(),
            session_id: self.session.id.clone(),
            agent: self.session.agent.clone(),
            title: self.session.title.clone(),
            cwd: req.cwd.unwrap_or_else(|| self.session.cwd.clone()),
            action: req.action,
            detail: req.detail,
            reason: req.reason,
            scope: req.scope,
            can_session: req.session.is_some(),
            can_allow: req.accept.is_some(),
            created_ms: now,
        };
        let entry = Entry {
            card,
            tx: self.tx.clone(),
            submitting: false,
        };
        PENDING
            .lock()
            .map_err(|_| "审批状态不可用")?
            .insert(key.clone(), entry);
        self.callbacks.insert(
            wire,
            Callback {
                key,
                session: req.session,
                accept: req.accept,
                decline: req.decline,
            },
        );
        self.changed();
        Ok(())
    }

    fn forget(&mut self, wire: &str) {
        if let Some(cb) = self.callbacks.remove(wire) {
            if let Ok(mut pending) = PENDING.lock() {
                pending.remove(&cb.key);
            }
            self.changed();
        }
    }

    fn cancel(&mut self, id: &Value) {
        self.forget(&id.to_string());
    }

    fn finish(
        &self,
        reply: &str,
        thread: &str,
        model: &Value,
        effort: &Value,
        tokens: &Value,
        cost: &Value,
    ) -> Result<Value, String> {
        if reply.trim().is_empty() {
            return Err("代理结束了本轮，但未返回回复。".into());
        }
        let ms = self.started.elapsed().as_millis().max(1) as u64;
        Ok(json!({
            "reply": reply, "mode": "json-stream", "agent_session_id": thread,
            "actual_model": model, "actual_thinking": effort, "duration_ms": ms,
            "tokens_out": tokens, "cost_usd": cost,
            "tok_per_sec": tokens.as_f64().map(|n| n * 1000.0 / ms as f64),
        }))
    }
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        // Includes explicit stop, EOF, panic unwinding and a failed child.
        if !self.callbacks.is_empty() {
            if let Ok(mut pending) = PENDING.lock() {
                for cb in self.callbacks.values() {
                    pending.remove(&cb.key);
                }
            }
            self.changed();
        }
    }
}

fn resume_id(session: &AgentChatSession) -> Option<&str> {
    session
        .agent_session_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.starts_with("hub-"))
}

enum SteerAction {
    /// Expect a Codex JSON-RPC response matching `request_id` and `turnId`.
    AwaitTurnId { packet: Value, expected_turn_id: String },
    /// Fire-and-forget stdin message (e.g. Claude Code `stream-json` user frame):
    /// once written and flushed, log steer and acknowledge immediately.
    Immediate(Value),
}

trait Protocol {
    /// Available as soon as the CLI accepts a thread, before the first reply.
    fn native_id(&self) -> &str;
    fn answered(&mut self, _wire: &str) {}
    fn steer(&self, _text: &str, _id: u64) -> Result<SteerAction, String> {
        Err("当前代理不支持插话".into())
    }
    fn receive(&mut self, turn: &mut Turn<'_>, event: &Value) -> Result<Option<Value>, String>;
}

async fn send(writer: &mut (impl AsyncWrite + Unpin), packet: &Value) -> Result<(), String> {
    let mut line = serde_json::to_vec(packet).map_err(|_| "代理请求无法编码")?;
    line.push(b'\n');
    tokio::time::timeout(Duration::from_secs(30), async {
        writer.write_all(&line).await?;
        writer.flush().await
    })
    .await
    .map_err(|_| "代理写入超时")?
    .map_err(|e| format!("代理连接已断开：{e}"))
}

async fn drive<F: std::future::Future<Output = Result<(), String>>>(
    app: Option<&AppHandle>,
    session: &AgentChatSession,
    mut protocol: impl Protocol,
    first: Value,
    reader: impl AsyncRead + Unpin,
    mut writer: impl AsyncWrite + Unpin,
    bind: impl FnOnce(String) -> F,
) -> Result<Value, String> {
    let (tx, mut rx) = mpsc::unbounded_channel();
    let mut turn = Turn {
        app,
        session,
        tx,
        callbacks: HashMap::new(),
        seen: HashSet::new(),
        outbox: Vec::new(),
        logs: Vec::new(),
        declined: false,
        blocked_reason: None,
        started: Instant::now(),
    };
    let mut lines = BufReader::new(reader).lines();
    send(&mut writer, &first).await?;
    drop(first);
    let mut steering = super::run_control::listen_steer(&session.id);
    let mut binding = (session.id.starts_with("chat-") && resume_id(session).is_none()).then_some(bind);
    let mut request_id = 3u64;
    let mut pending: Option<(super::run_control::Steer, String)> = None;
    loop {
        // Keep draining the child while a person is reviewing. In particular
        // another client/agent may cancel a request or terminate the turn.
        tokio::select! {
            line = lines.next_line() => {
                let line = line.map_err(|e| format!("读取代理失败：{e}"))?
                    .ok_or_else(|| format!("{} 提前退出，未收到完成事件。请检查本地 CLI 版本及登录状态。", session.agent))?;
                if line.trim().is_empty() { continue; }
                let packet: Value = serde_json::from_str(&line).map_err(|_| "代理未返回有效的 JSON 消息")?;
                if pending.is_some() && packet.get("method").is_none() && packet["id"].as_u64() == Some(request_id) {
                    let (msg, expected) = pending.take().unwrap();
                    let result = if packet["result"]["turnId"].as_str() == Some(expected.as_str()) {
                        turn.log("steer", &msg.text, json!({}));
                        Ok(())
                    } else {
                        Err(packet["error"]["message"].as_str().unwrap_or("Codex 未确认当前轮次的插话").to_owned())
                    };
                    let _ = msg.receipt.send(result);
                    continue;
                }
                let result = protocol.receive(&mut turn, &packet)?;
                if let Some(reason) = turn.blocked_reason.take() {
                    return Err(reason);
                }
                // Codex writes its rollout on turn/start. Publish the real ID
                // before flushing that request, even if this turn later stops.
                if !protocol.native_id().is_empty() {
                    if let Some(bind) = binding.take() {
                        bind(protocol.native_id().to_owned()).await?;
                    }
                }
                if let Some(result) = result { return Ok(result); }
                for packet in turn.outbox.drain(..) {
                    send(&mut writer, &packet).await?;
                }
            }
            Some(msg) = steering.recv(), if pending.is_none() => {
                request_id += 1;
                match protocol.steer(&msg.text, request_id) {
                    Ok(SteerAction::AwaitTurnId { packet, expected_turn_id }) => {
                        send(&mut writer, &packet).await?;
                        pending = Some((msg, expected_turn_id));
                    }
                    Ok(SteerAction::Immediate(packet)) => {
                        match send(&mut writer, &packet).await {
                            Ok(()) => {
                                turn.log("steer", &msg.text, json!({}));
                                let _ = msg.receipt.send(Ok(()));
                            }
                            Err(e) => {
                                let _ = msg.receipt.send(Err(e.clone()));
                                return Err(e);
                            }
                        }
                    }
                    Err(e) => { let _ = msg.receipt.send(Err(e)); }
                }
            }
            Some(answer) = rx.recv() => {
                let Some((wire, callback)) = turn.callbacks.iter().find(|(_, cb)| cb.key == answer.key) else {
                    let _ = answer.receipt.send(Err(GONE.into()));
                    continue;
                };
                let wire = wire.clone();
                let packet = if answer.session { callback.session.as_ref().ok_or(GONE)? } else if answer.allow { callback.accept.as_ref().ok_or(GONE)? } else { &callback.decline };
                let sent = send(&mut writer, packet).await;
                turn.declined = sent.is_ok() && !answer.allow;
                if sent.is_ok() { protocol.answered(&wire); }
                turn.forget(&wire);
                let _ = answer.receipt.send(sent.clone());
                sent?;
            }
            _ = tokio::time::sleep(Duration::from_secs(560)), if turn.callbacks.is_empty() => {
                return Err("代理响应超时，已停止本轮。".into());
            }
        }
    }
}

fn local_command(session: &AgentChatSession) -> Result<Command, String> {
    local_command_with_path(session, None)
}

fn local_command_with_path(
    session: &AgentChatSession,
    cli_path: Option<&str>,
) -> Result<Command, String> {
    let mut cmd = native_command_with_path(&session.agent, cli_path)?;
    super::herdr::inject_widened_path(&mut cmd);
    cmd.current_dir(&session.cwd);
    Ok(cmd)
}

fn native_command(agent: &str) -> Result<Command, String> {
    native_command_with_path(agent, None)
}

#[cfg(windows)]
fn find_codex_exe_under(dir: &std::path::Path, depth: u8) -> Option<PathBuf> {
    if depth == 0 || !dir.is_dir() {
        return None;
    }
    let entries = std::fs::read_dir(dir).ok()?;
    let mut subdirs = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() {
            if path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.eq_ignore_ascii_case("codex.exe"))
            {
                return Some(path);
            }
        } else if path.is_dir() {
            let skip = path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with('.'));
            if !skip {
                subdirs.push(path);
            }
        }
    }
    for sub in subdirs {
        if let Some(found) = find_codex_exe_under(&sub, depth - 1) {
            return Some(found);
        }
    }
    None
}

pub(super) fn native_command_with_path(agent: &str, cli_path: Option<&str>) -> Result<Command, String> {
    let override_path = cli_path
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let mut bin = PathBuf::from(
        override_path
            .or_else(|| find_agent_executable(agent))
            .ok_or_else(|| format!("找不到 {agent} 可执行文件"))?,
    );
    #[cfg(windows)]
    let mut node_script: Option<PathBuf> = None;
    #[cfg(windows)]
    {
        if bin
            .extension()
            .is_none_or(|s| !s.eq_ignore_ascii_case("exe"))
        {
            // npm shims are not a safe place to interpolate command-line args.
            let modules = bin
                .parent()
                .ok_or("找不到代理安装目录")?
                .join("node_modules");
            if agent == "claude" {
                let found_claude = [
                    bin.with_extension("exe"),
                    modules.join("@anthropic-ai/claude-code/bin/claude.exe"),
                ]
                .into_iter()
                .find(|p| p.is_file());
                if let Some(exe) = found_claude {
                    bin = exe;
                } else {
                    let js_entry = modules.join("@anthropic-ai/claude-code/cli.js");
                    if js_entry.is_file() {
                        node_script = Some(js_entry);
                    } else {
                        bin = modules.join("@anthropic-ai/claude-code/bin/claude.exe");
                    }
                }
            } else {
                let arch = if cfg!(target_arch = "aarch64") {
                    "aarch64"
                } else {
                    "x86_64"
                };
                let package = if arch == "aarch64" {
                    "codex-win32-arm64"
                } else {
                    "codex-win32-x64"
                };
                let vendor =
                    format!("@openai/{package}/vendor/{arch}-pc-windows-msvc/codex/codex.exe");
                let vendor_bin =
                    format!("@openai/{package}/vendor/{arch}-pc-windows-msvc/bin/codex.exe");
                let direct_vendor =
                    format!("@openai/codex/vendor/{arch}-pc-windows-msvc/codex/codex.exe");
                let found_exe = [
                    bin.with_extension("exe"),
                    modules.join("@openai/codex/node_modules").join(&vendor_bin),
                    modules.join("@openai/codex/node_modules").join(&vendor),
                    modules.join(&vendor_bin),
                    modules.join(&vendor),
                    modules.join(&direct_vendor),
                    modules.join(format!("@openai/{package}/bin/codex.exe")),
                    modules.join("@openai/codex/bin/codex.exe"),
                ]
                .into_iter()
                .find(|p| p.is_file())
                .or_else(|| find_codex_exe_under(&modules.join("@openai"), 9));

                if let Some(exe) = found_exe {
                    bin = exe;
                } else {
                    let js_entry = modules.join("@openai/codex/bin/codex.js");
                    if js_entry.is_file() {
                        node_script = Some(js_entry);
                    } else {
                        return Err(
                            "未找到 Codex 原生程序，请安装支持 app-server 的 CLI。".into(),
                        );
                    }
                }
            }
        }
    }
    #[cfg(windows)]
    let mut cmd = if let Some(script) = node_script {
        let mut c = Command::new("node");
        c.arg(script);
        c
    } else {
        if !bin.is_absolute() || !bin.is_file() {
            return Err(format!("未找到可用的 {agent} 原生程序，请检查 PATH。"));
        }
        Command::new(bin)
    };
    #[cfg(not(windows))]
    let mut cmd = {
        if !bin.is_absolute() || !bin.is_file() {
            return Err(format!("未找到可用的 {agent} 原生程序，请检查 PATH。"));
        }
        Command::new(bin)
    };
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(0x08000000);
    crate::commands::herdr::inject_proxy_env(&mut cmd);
    Ok(cmd)
}

/// Query only the CLI catalog. Never start a thread or answer approval requests here.
pub(super) async fn codex_models() -> Result<Vec<Value>, String> {
    let mut child = native_command("codex")?
        .args(["app-server", "--stdio"])
        .spawn()
        .map_err(|e| e.to_string())?;
    let mut input = child.stdin.take().ok_or("Codex stdin")?;
    let mut output = BufReader::new(child.stdout.take().ok_or("Codex stdout")?).lines();
    let query = async {
        send(&mut input, &codex::initialize()).await?;
        let mut rows = Vec::new();
        let mut id = 1;
        let mut cursors = HashSet::new();
        while let Some(line) = output.next_line().await.map_err(|e| e.to_string())? {
            let event: Value = serde_json::from_str(&line).map_err(|e| e.to_string())?;
            if event.get("method").is_some() || event["id"] != id {
                continue;
            }
            let result = event.get("result").ok_or("Codex 未返回模型目录")?;
            let cursor = if id == 1 {
                send(&mut input, &json!({"method":"initialized","params":{}})).await?;
                None
            } else {
                rows.extend(
                    result["data"]
                        .as_array()
                        .ok_or("无法解析模型目录")?
                        .iter()
                        .cloned(),
                );
                let Some(next) = result["nextCursor"].as_str().filter(|s| !s.is_empty()) else {
                    return Ok(rows);
                };
                if !cursors.insert(next.to_string()) {
                    return Err("Codex 模型列表分页重复".into());
                }
                Some(next.to_string())
            };
            id += 1;
            send(
                &mut input,
                &json!({"id":id,"method":"model/list",
                "params":{"limit":100,"includeHidden":false,"cursor":cursor}}),
            )
            .await?;
        }
        Err("Codex 模型目录请求中断".to_string())
    };
    let result = tokio::time::timeout(Duration::from_secs(8), query).await;
    drop(input);
    if tokio::time::timeout(Duration::from_millis(500), child.wait())
        .await
        .is_err()
    {
        let _ = child.kill().await;
    }
    result.map_err(|_| "Codex 模型目录请求超时".to_string())?
}

async fn run(
    app: &AppHandle,
    session: &AgentChatSession,
    mut command: Command,
    protocol: impl Protocol,
    first: Value,
) -> Result<Value, String> {
    let mut child = command
        .spawn()
        .map_err(|e| format!("无法启动 {}：{e}", session.agent))?;
    let stdout = child.stdout.take().ok_or("无法读取代理输出")?;
    let stdin = child.stdin.take().ok_or("无法写入代理输入")?;
    let stderr_task = child.stderr.take().map(|stderr| {
        tokio::spawn(async move {
            let mut lines = BufReader::new(stderr).lines();
            let mut tail: Vec<String> = Vec::new();
            while let Ok(Some(line)) = lines.next_line().await {
                let trimmed = line.trim();
                if !trimmed.is_empty() {
                    if tail.len() >= 3 {
                        tail.remove(0);
                    }
                    tail.push(trimmed.chars().take(240).collect());
                }
            }
            tail.join(" | ")
        })
    });
    let result = drive(Some(app), session, protocol, first, stdout, stdin, |id| async move {
        super::herdr::bind_agent_session(app, session, &id).await
    }).await;
    // Once stdio is closed, allow short-lived session/transcript writes to drain.
    if tokio::time::timeout(Duration::from_secs(2), child.wait())
        .await
        .is_err()
    {
        let _ = child.kill().await;
    }
    let stderr_tail = if let Some(task) = stderr_task {
        tokio::time::timeout(Duration::from_millis(400), task)
            .await
            .ok()
            .and_then(|r| r.ok())
            .unwrap_or_default()
    } else {
        String::new()
    };
    match result {
        Ok(v) => Ok(v),
        Err(err) => {
            if !stderr_tail.is_empty() && !err.contains(&stderr_tail) {
                Err(format!("{err}（stderr: {stderr_tail}）"))
            } else {
                Err(err)
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn codex_turn(
    app: &AppHandle,
    session: &AgentChatSession,
    prompt: &str,
    model: Option<&str>,
    thinking: Option<&str>,
    images: &[PathBuf],
    approval_mode: Option<&str>,
    plugin_cfg: &crate::plugins::agents::AgentPluginConfig,
    mcp: Option<&crate::mcp_bridge::McpBridge>,
    system_tools_prompt: Option<&str>,
    memory_prompt: Option<&str>,
) -> Result<Value, String> {
    let effective_mode =
        crate::plugins::agents::resolve_permission_mode(approval_mode, plugin_cfg);
    let effective_thinking =
        crate::plugins::agents::resolve_thinking(thinking, plugin_cfg);
    super::run_control::controlled(app, &session.id, async {
        let mut cmd = local_command_with_path(session, Some(&plugin_cfg.cli_path))?;
        if let Some(bridge) = mcp {
            codex::apply_mcp(&mut cmd, &session.id, bridge);
        }
        if let Some(sys_prompt) = system_tools_prompt
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            codex::apply_system_prompt(&mut cmd, Some(sys_prompt));
        }
        let effective_prompt =
            crate::plugins::mirage::prepend_prompt_memory(prompt, memory_prompt);
        cmd.args(["app-server", "--stdio"]);
        run(
            app,
            session,
            cmd,
            codex::Codex::new(&effective_prompt, model, effective_thinking, images)
                .with_permissions(Some(effective_mode))?,
            codex::initialize(),
        )
        .await
    })
    .await
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn claude_turn(
    app: &AppHandle,
    session: &AgentChatSession,
    prompt: &str,
    model: Option<&str>,
    thinking: Option<&str>,
    images: &[PathBuf],
    permission_mode: Option<&str>,
    plugin_cfg: &crate::plugins::agents::AgentPluginConfig,
    mcp: Option<&crate::mcp_bridge::McpBridge>,
    system_tools_prompt: Option<&str>,
    memory_prompt: Option<&str>,
) -> Result<Value, String> {
    // In bypassPermissions (YOLO) the CLI still forwards safety-check requests
    // to its permission host; the panel answers them automatically instead of
    // surfacing approval cards.
    let effective_mode =
        crate::plugins::agents::resolve_permission_mode(permission_mode, plugin_cfg);
    let auto_allow = effective_mode == "bypassPermissions";
    super::run_control::controlled(app, &session.id, async {
        let mut cmd = local_command_with_path(session, Some(&plugin_cfg.cli_path))?;
        let _mcp_cfg = if let Some(bridge) = mcp {
            Some(claude::apply_mcp(&mut cmd, &session.id, bridge)?)
        } else {
            None
        };
        claude::configure_with_plugin(
            &mut cmd,
            session,
            model,
            thinking,
            permission_mode,
            plugin_cfg,
        )?;
        if let Some(sys_prompt) = system_tools_prompt
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            claude::apply_system_prompt(&mut cmd, Some(sys_prompt));
        }
        let effective_prompt =
            crate::plugins::mirage::prepend_prompt_memory(prompt, memory_prompt);
        let first = claude::input(&effective_prompt, images).await?;
        run(
            app,
            session,
            cmd,
            claude::Claude::default()
                .with_requested_mode(effective_mode)
                .with_auto_allow(auto_allow),
            first,
        )
        .await
    })
    .await
}

/// Run an ephemeral forked Claude Code prediction on the exact same session,
/// model, tool ACL, MCP config, and `--append-system-prompt` prefix so Anthropic
/// prompt cache hits without mutating the main session history.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn claude_sample(
    session: &AgentChatSession,
    prompt: &str,
    model: Option<&str>,
    thinking: Option<&str>,
    permission_mode: Option<&str>,
    plugin_cfg: &crate::plugins::agents::AgentPluginConfig,
    mcp: Option<&crate::mcp_bridge::McpBridge>,
    system_tools_prompt: Option<&str>,
    timeout_secs: u64,
    mut cancel_rx: tokio::sync::watch::Receiver<bool>,
) -> Result<String, String> {
    let sid = resume_id(session)
        .ok_or_else(|| "当前 Claude 对话尚未建立会话，跳过预测".to_string())?;
    if !sid
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        || sid.starts_with('-')
    {
        return Err("Claude 会话编号无效".into());
    }
    let mut cmd = local_command_with_path(session, Some(&plugin_cfg.cli_path))?;
    let _mcp_cfg = if let Some(bridge) = mcp {
        Some(claude::apply_mcp(&mut cmd, &session.id, bridge)?)
    } else {
        None
    };
    cmd.args([
        "-p",
        "--output-format",
        "json",
        "--resume",
        sid,
        "--fork-session",
        "--no-session-persistence",
    ]);
    let (flags, envs) =
        crate::plugins::agents::claude::build_cli_flags(permission_mode, thinking, plugin_cfg)?;
    cmd.args(flags);
    for (key, value) in envs {
        cmd.env(key, value);
    }
    if let Some(m) = model.map(str::trim).filter(|s| !s.is_empty() && !s.starts_with('-')) {
        cmd.args(["--model", m]);
    }
    if let Some(sys_prompt) = system_tools_prompt
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        claude::apply_system_prompt(&mut cmd, Some(sys_prompt));
    }
    cmd.stdin(Stdio::piped());

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("无法启动 Claude 预测进程：{e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        use tokio::io::AsyncWriteExt;
        let _ = stdin.write_all(prompt.as_bytes()).await;
        let _ = stdin.shutdown().await;
    }

    let wait_future = child.wait_with_output();
    tokio::pin!(wait_future);
    let output = tokio::select! {
        biased;
        changed = cancel_rx.changed() => {
            if changed.is_err() || *cancel_rx.borrow() {
                return Err("预测已取消".to_string());
            }
            tokio::time::timeout(Duration::from_secs(timeout_secs.clamp(5, 90)), &mut wait_future)
                .await
                .map_err(|_| "Claude 预测超时，已取消".to_string())?
                .map_err(|e| format!("等待 Claude 预测失败：{e}"))?
        }
        res = tokio::time::timeout(Duration::from_secs(timeout_secs.clamp(5, 90)), &mut wait_future) => {
            res.map_err(|_| "Claude 预测超时，已取消".to_string())?
                .map_err(|e| format!("等待 Claude 预测失败：{e}"))?
        }
    };
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("Claude 预测返回错误：{}", stderr.trim().chars().take(200).collect::<String>()));
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    if let Ok(event) = serde_json::from_str::<Value>(stdout.trim()) {
        if event["type"] == "result" && event["is_error"] != true {
            return Ok(event["result"].as_str().unwrap_or_default().trim().to_string());
        }
    }
    Ok(stdout.trim().to_string())
}
