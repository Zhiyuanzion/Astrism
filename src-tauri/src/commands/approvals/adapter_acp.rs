//! ACP v1 over stdio. Use the same approval queue, tool hooks and stream as native agents.
use super::*;
use std::sync::Arc;
use tokio::process::Child;

#[derive(Default)]
struct Pending {
    session: String,
    permissions: HashMap<String, Value>,
}

struct InFlight {
    child: Option<Child>,
    pending: Arc<Mutex<Pending>>,
}

impl Drop for InFlight {
    fn drop(&mut self) {
        let Some(mut child) = self.child.take() else {
            return;
        };
        let pending = std::mem::take(&mut *self.pending.lock().unwrap());
        if pending.session.is_empty() {
            return;
        }
        // RunControl cancels by dropping the future. Finish the protocol shutdown
        // on the owned pipes, then force-close a nonresponsive child.
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(async move {
                let _ = tokio::time::timeout(Duration::from_secs(1), async {
                    if let Some(stdin) = &mut child.stdin {
                        for id in pending.permissions.values() {
                            let _ = send(stdin,&json!({"jsonrpc":"2.0","id":id,"result":{"outcome":{"outcome":"cancelled"}}})).await;
                        }
                        let _ = send(stdin,&json!({"jsonrpc":"2.0","method":"session/cancel","params":{"sessionId":pending.session}})).await;
                    }
                    let _ = child.wait().await;
                }).await;
            });
        }
    }
}

#[derive(Default)]
struct Acp {
    calls: HashMap<String, Value>,
    pending: Arc<Mutex<Pending>>,
    prompt: String,
    cwd: String,
    sid: String,
    reply: String,
    load: bool,
    prompting: bool,
    automatic: bool,
    next: u64,
}

fn packet(id: u64, method: &str, params: Value) -> Value {
    json!({"jsonrpc":"2.0","id":id,"method":method,"params":params})
}

impl Acp {
    fn start(&mut self) -> Value {
        if !self.sid.is_empty() {
            return self.ask();
        }
        self.next = 1;
        packet(
            1,
            "initialize",
            json!({
                "protocolVersion":1, "clientCapabilities":{},
                "clientInfo":{"name":"astrism","version":env!("CARGO_PKG_VERSION")}
            }),
        )
    }

    fn ask(&mut self) -> Value {
        self.prompting = true;
        self.pending.lock().unwrap().session.clone_from(&self.sid);
        self.next += 1;
        packet(
            self.next,
            "session/prompt",
            json!({
                "sessionId":self.sid, "prompt":[{"type":"text","text":self.prompt}]
            }),
        )
    }

    fn permission(&self, t: &mut Turn<'_>, id: &Value, p: &Value) -> Result<(), String> {
        let option = |kind: &str| {
            let key = p["options"]
                .as_array()?
                .iter()
                .find(|o| o["kind"] == kind)?["optionId"]
                .as_str()?;
            Some(
                json!({"jsonrpc":"2.0","id":id,"result":{"outcome":{"outcome":"selected","optionId":key}}}),
            )
        };
        let decline = option("reject_once").unwrap_or_else(
            || json!({"jsonrpc":"2.0","id":id,"result":{"outcome":{"outcome":"cancelled"}}}),
        );
        if self.automatic || !self.prompting || p["sessionId"] != self.sid {
            t.outbox.push(decline);
            return Ok(());
        }
        let tool = &p["toolCall"];
        self.pending
            .lock()
            .unwrap()
            .permissions
            .insert(id.to_string(), id.clone());
        t.request(Request {
            id: id.clone(),
            cwd: None,
            action: tool["title"].as_str().unwrap_or("ACP 工具调用").to_owned(),
            detail: tool["rawInput"].to_string().chars().take(4000).collect(),
            reason: "ACP Agent 请求执行此操作".into(),
            scope: "once",
            accept: option("allow_once"),
            session: None,
            decline,
        })
    }

    fn update(&mut self, t: &mut Turn<'_>, u: &Value) -> Result<(), String> {
        match u["sessionUpdate"].as_str().unwrap_or("") {
            "agent_message_chunk" => {
                if let Some(text) = u["content"]["text"].as_str() {
                    if self.reply.len() + text.len() > 4_000_000 {
                        return Err("ACP 回复过长".into());
                    }
                    self.reply.push_str(text);
                    t.log("assistant", text, json!({"delta":true}));
                }
            }
            "plan" => {
                let steps: Vec<_> = u["entries"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|e| json!({"step":e["content"],"status":e["status"]}))
                    .collect();
                t.log("plan", "", json!({"plan":steps}));
            }
            "tool_call" | "tool_call_update" => {
                let phase = if matches!(u["status"].as_str(), Some("completed" | "failed")) {
                    "end"
                } else if u["sessionUpdate"] == "tool_call" {
                    "start"
                } else {
                    "update"
                };
                let id = u["toolCallId"].as_str().unwrap_or_default();
                let mut call = self.calls.remove(id).unwrap_or_else(|| json!({}));
                for field in ["title", "kind", "locations", "rawInput"] {
                    if !u[field].is_null() {
                        call[field] = u[field].clone();
                    }
                }
                let edit = matches!(call["kind"].as_str(), Some("edit" | "delete" | "move"));
                let mut args = call["rawInput"].clone();
                let mut name = call["title"]
                    .as_str()
                    .or_else(|| call["kind"].as_str())
                    .unwrap_or("ACP");
                if edit {
                    let op = if call["kind"] == "delete" {
                        "delete"
                    } else {
                        "update"
                    };
                    let mut files = vec![];
                    for path in call["locations"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|loc| &loc["path"])
                        .chain([&args["path"], &args["filePath"], &args["file_path"]])
                        .filter_map(Value::as_str)
                    {
                        if !path.is_empty() && !files.iter().any(|f: &Value| f["path"] == path) {
                            files.push(json!({"path":path,"kind":op}));
                        }
                    }
                    if !files.is_empty() {
                        name = "apply_patch";
                        args = json!({"files":files,"description":call["title"]});
                    }
                }
                let output = u["rawOutput"]
                    .as_str()
                    .or_else(|| u["content"][0]["content"]["text"].as_str())
                    .unwrap_or(name);
                t.log(
                    "tool",
                    output,
                    json!({"toolName":name, "toolCallId":u["toolCallId"],
                    "phase":phase,"args":args,"isError":u["status"]=="failed"}),
                );
                if phase != "end" && !id.is_empty() {
                    self.calls.insert(id.to_owned(), call);
                }
            }
            _ => {}
        }
        Ok(())
    }
}

impl Protocol for Acp {
    fn answered(&mut self, wire: &str) {
        self.pending.lock().unwrap().permissions.remove(wire);
    }
    fn native_id(&self) -> &str {
        &self.sid
    }
    fn receive(&mut self, t: &mut Turn<'_>, ev: &Value) -> Result<Option<Value>, String> {
        if ev["jsonrpc"] != "2.0" {
            return Err("需要 ACP v1 JSON-RPC 2.0 消息".into());
        }
        if let Some(method) = ev["method"].as_str() {
            let p = &ev["params"];
            if let Some(id) = ev.get("id") {
                if method == "session/request_permission" {
                    self.permission(t, id, p)?;
                } else {
                    t.outbox.push(json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"Method not supported"}}));
                }
            } else if method == "session/update" && self.prompting && p["sessionId"] == self.sid {
                self.update(t, &p["update"])?;
            }
            return Ok(None);
        }
        if ev["id"].as_u64() != Some(self.next) {
            return Ok(None);
        }
        if let Some(error) = ev.get("error") {
            return Err(format!(
                "ACP 请求失败：{}",
                error["message"]
                    .as_str()
                    .unwrap_or("请检查登录状态和启动参数")
            ));
        }
        let r = &ev["result"];
        if self.prompting {
            if !t.callbacks.is_empty() {
                return Err("ACP 在审批结束前提前完成".into());
            }
            if r["stopReason"] != "end_turn" {
                return Err(format!("ACP 本轮未完成：{}", r["stopReason"]));
            }
            let mut result = t.finish(
                &self.reply,
                &self.sid,
                &Value::Null,
                &Value::Null,
                &Value::Null,
                &Value::Null,
            )?;
            result["load_session"] = json!(self.load);
            return Ok(Some(result));
        }
        if self.next == 1 {
            if r["protocolVersion"] != 1 {
                return Err("Agent 未协商 ACP v1".into());
            }
            self.load = r["agentCapabilities"]["loadSession"] == true;
            let mut params = json!({"cwd":self.cwd,"mcpServers":[]});
            let method = if let Some(id) = resume_id(t.session) {
                if !self.load {
                    return Err("ACP 进程已关闭且不支持恢复，请新建对话".into());
                }
                self.sid = id.to_owned();
                params["sessionId"] = json!(id);
                "session/load"
            } else {
                "session/new"
            };
            self.next = 2;
            t.outbox.push(packet(2, method, params));
        } else {
            if self.sid.is_empty() {
                self.sid = r["sessionId"]
                    .as_str()
                    .filter(|s| !s.trim().is_empty())
                    .ok_or("ACP 未返回会话 ID")?
                    .to_owned();
            }
            t.outbox.push(self.ask());
        }
        Ok(None)
    }
}

// Keep non-reloadable sessions alive between turns. During a turn the future owns
// the child, so cancellation drops its pipes and kill_on_drop terminates it.
type Key = (String, String, String, String);
struct Idle {
    child: Child,
    next: u64,
    since: Instant,
}
static IDLE: LazyLock<Mutex<HashMap<Key, Idle>>> = LazyLock::new(Mutex::default);
pub(crate) fn forget(agent: &str) {
    IDLE.lock().unwrap().retain(|key, _| key.0 != agent);
}

pub(crate) async fn exchange(
    app: Option<&AppHandle>,
    session: &AgentChatSession,
    mut cmd: Command,
    prompt: &str,
    keep: bool,
) -> Result<Value, String> {
    let key = |id: &str| {
        (
            session.agent.clone(),
            session.cwd.clone(),
            session.id.clone(),
            id.to_owned(),
        )
    };
    let mut acp = Acp {
        prompt: prompt.to_owned(),
        cwd: session.cwd.clone(),
        automatic: app.is_none(),
        ..Default::default()
    };
    let idle = resume_id(session).and_then(|id| IDLE.lock().unwrap().remove(&key(id)));
    let child = if let Some(saved) = idle {
        acp.sid = resume_id(session).unwrap().to_owned();
        acp.next = saved.next;
        saved.child
    } else {
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| format!("无法启动 ACP：{e}"))?
    };
    let first = acp.start();
    let next = if acp.prompting { acp.next } else { 3 };
    let mut guard = InFlight {
        child: Some(child),
        pending: acp.pending.clone(),
    };
    let child = guard.child.as_mut().unwrap();
    let response = drive(
        app,
        session,
        acp,
        first,
        child.stdout.as_mut().ok_or("ACP stdout 不可用")?,
        child.stdin.as_mut().ok_or("ACP stdin 不可用")?,
        |_| async { Ok(()) },
    )
    .await?;
    let child = guard.child.take().unwrap();
    if keep && response["load_session"] == false {
        let mut idle = IDLE.lock().unwrap();
        if idle.len() >= 16 {
            if let Some(old) = idle
                .iter()
                .min_by_key(|(_, v)| v.since)
                .map(|(k, _)| k.clone())
            {
                idle.remove(&old);
            }
        }
        idle.insert(
            key(response["agent_session_id"].as_str().unwrap_or_default()),
            Idle {
                child,
                next,
                since: Instant::now(),
            },
        );
    }
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn streams_only_current_session_and_maps_permission_ids() {
        let session = AgentChatSession {
            id: "chat-offline-acp".into(),
            agent: "ext-fixture".into(),
            ..Default::default()
        };
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut turn = Turn {
            app: None,
            session: &session,
            tx,
            callbacks: HashMap::new(),
            seen: HashSet::new(),
            outbox: vec![],
            logs: vec![],
            declined: false,
            blocked_reason: None,
            started: Instant::now(),
        };
        let mut acp = Acp {
            sid: "s".into(),
            ..Default::default()
        };
        let _ = acp.ask();
        for sid in ["other", "s"] {
            acp.receive(&mut turn,&json!({"jsonrpc":"2.0","method":"session/update","params":{
                "sessionId":sid,"update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"hi"}}
            }})).unwrap();
        }
        assert_eq!(
            turn.logs,
            vec![("assistant", "hi".into(), json!({"delta":true}))]
        );
        acp.receive(
            &mut turn,
            &json!({"jsonrpc":"2.0","id":"perm","method":"session/request_permission","params":{
                "sessionId":"s","toolCall":{"title":"test"},"options":[
                    {"kind":"allow_always","optionId":"persistent"},
                    {"kind":"allow_once","optionId":"temporary"},
                    {"kind":"reject_once","optionId":"deny"}]
            }}),
        )
        .unwrap();
        let wire = json!("perm").to_string();
        let cb = &turn.callbacks[&wire];
        assert_eq!(
            cb.accept.as_ref().unwrap()["result"]["outcome"]["optionId"],
            "temporary"
        );
        assert_eq!(cb.decline["result"]["outcome"]["optionId"], "deny");
        assert!(cb.session.is_none());
        let answer = tokio::spawn(herdr_approval_resolve(
            session.id.clone(),
            cb.key.clone(),
            true,
            None,
        ));
        let msg = rx.recv().await.unwrap();
        assert!(msg.allow);
        msg.receipt.send(Ok(())).unwrap();
        answer.await.unwrap().unwrap();
        acp.answered(&wire);
        turn.forget(&wire);
        assert!(acp.pending.lock().unwrap().permissions.is_empty());
    }
}
