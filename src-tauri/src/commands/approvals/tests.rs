//! Exercise the same JSON line driver and approval IPC as the desktop, without
//! running commands from the model or spending any provider tokens.
use super::*;
use tokio::io::{duplex, split, DuplexStream, Lines, ReadHalf, WriteHalf};
use tokio::task::JoinHandle;
use tokio::time::{sleep, timeout};

struct Peer {
    sid: String,
    rx: Lines<BufReader<ReadHalf<DuplexStream>>>,
    tx: WriteHalf<DuplexStream>,
    task: JoinHandle<Result<Value, String>>,
    binding: oneshot::Receiver<String>,
}

impl Peer {
    fn new(sid: &str, agent: &str, resume: bool) -> Peer {
        Self::configured(sid, agent, resume, None, false)
    }
    fn claude_yolo(sid: &str, resume: bool) -> Peer {
        Self::configured(sid, "claude", resume, None, true)
    }
    fn configured(sid: &str, agent: &str, resume: bool, mode: Option<&'static str>, claude_auto_allow: bool) -> Peer {
        let (client, peer) = duplex(65536);
        let (cr, cw) = split(client);
        let (pr, pw) = split(peer);
        let session = AgentChatSession {
            id: sid.into(),
            agent: agent.into(),
            title: "离线验证".into(),
            cwd: "D:\\local fixture".into(),
            agent_session_id: Some(if resume { "thread-a" } else { "hub-pending" }.into()),
            ..Default::default()
        };
        let (bound, binding) = oneshot::channel();
        let task = tokio::spawn(async move {
            let bind = |id| async move {
                let _ = bound.send(id);
                Ok(())
            };
            if session.agent == "claude" {
                drive(
                    None,
                    &session,
                    claude::Claude::default().with_auto_allow(claude_auto_allow),
                    claude::input("检查", &[]).await?,
                    cr,
                    cw,
                    bind,
                )
                .await
            } else {
                let cmd = codex::Codex::new(
                    "检查",
                    Some("example"),
                    Some("high"),
                    &["D:\\图 片.png".into()],
                );
                drive(
                    None,
                    &session,
                    cmd.with_permissions(mode)?,
                    codex::initialize(),
                    cr,
                    cw,
                    bind,
                )
                .await
            }
        });
        Self {
            sid: sid.into(),
            rx: BufReader::new(pr).lines(),
            tx: pw,
            task,
            binding,
        }
    }

    async fn write(&mut self, v: Value) {
        send(&mut self.tx, &v).await.unwrap();
    }
    async fn read(&mut self) -> Value {
        let line = timeout(Duration::from_secs(2), self.rx.next_line())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        serde_json::from_str(&line).unwrap()
    }
    async fn silent(&mut self) {
        assert!(
            timeout(Duration::from_millis(25), self.rx.next_line())
                .await
                .is_err(),
            "must not auto-answer"
        );
    }
    async fn codex(sid: &str, resume: bool) -> Self {
        let mut p = Self::new(sid, "codex", resume);
        assert_eq!(p.read().await["method"], "initialize");
        p.write(json!({"id":1,"result":{}})).await;
        assert_eq!(p.read().await["method"], "initialized");
        let start = p.read().await;
        assert_eq!(
            start["method"],
            if resume {
                "thread/resume"
            } else {
                "thread/start"
            }
        );
        assert_eq!(start["params"]["approvalsReviewer"], "user");
        assert!(start["params"].get("sandbox").is_none());
        assert!(start["params"].get("approvalPolicy").is_none());
        if resume {
            assert_eq!(start["params"]["threadId"], "thread-a");
        }
        p.write(json!({"id":2,"result":{"thread":{"id":"thread-a"},"model":"example","approvalsReviewer":"user"}})).await;
        let turn = p.read().await;
        assert_eq!(turn["method"], "turn/start");
        assert_eq!(
            turn["params"]["input"][1],
            json!({"type":"localImage","path":"D:\\图 片.png"})
        );
        assert_eq!(turn["params"]["effort"], "high");
        p.write(json!({"id":3,"result":{"turn":{"id":"turn-a"}}}))
            .await;
        p
    }
    async fn approval(&mut self, id: Value, command: &str) {
        self.write(json!({"id":id,"method":"item/commandExecution/requestApproval","params":{
            "threadId":"thread-a","turnId":"turn-a","itemId":"shared-item","command":command,"reason":"测试"
        }})).await;
    }
    async fn cards(&self, count: usize) -> Vec<Card> {
        timeout(Duration::from_secs(2), async {
            loop {
                let rows: Vec<_> = herdr_approvals_pending()
                    .unwrap()
                    .into_iter()
                    .filter(|c| c.session_id == self.sid)
                    .collect();
                if rows.len() == count {
                    return rows;
                }
                sleep(Duration::from_millis(4)).await;
            }
        })
        .await
        .expect("pending snapshot was not reconciled")
    }
    async fn resolve(&self, card: &Card, allow: bool) {
        herdr_approval_resolve(self.sid.clone(), card.key.clone(), allow, None)
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn codex_fresh_and_resumed_do_not_cross_route_and_reject_duplicates() {
    let mut a = Peer::codex("chat-fixture-fresh", false).await;
    let mut b = Peer::codex("past:codex:fixture-b", true).await;
    a.approval(json!(7), "echo a").await;
    b.approval(json!(7), "echo b").await;
    let ca = a.cards(1).await.remove(0);
    let cb = b.cards(1).await.remove(0);
    assert_eq!(ca.detail, "echo a");
    assert_eq!(cb.detail, "echo b");
    assert_ne!(ca.key, cb.key);
    assert!(herdr_approval_resolve(b.sid.clone(), ca.key.clone(), true, None)
        .await
        .is_err());
    a.silent().await;
    b.silent().await;
    // Re-reading a snapshot (webview reconnect) keeps the very same callback.
    assert_eq!(a.cards(1).await[0].key, ca.key);
    b.resolve(&cb, false).await;
    assert_eq!(
        b.read().await,
        json!({"id":7,"result":{"decision":"decline"}})
    );
    let (x, y) = tokio::join!(
        herdr_approval_resolve(a.sid.clone(), ca.key.clone(), true, None),
        herdr_approval_resolve(a.sid.clone(), ca.key.clone(), true, None)
    );
    assert_ne!(x.is_ok(), y.is_ok());
    assert_eq!(
        a.read().await,
        json!({"id":7,"result":{"decision":"accept"}})
    );
    a.silent().await;
    a.write(
        json!({"method":"item/completed","params":{"threadId":"thread-a","turnId":"turn-a",
        "item":{"type":"agentMessage","text":"收到","id":"reply"}}}),
    )
    .await;
    a.write(json!({"method":"turn/completed","params":{"threadId":"thread-a","turn":{"id":"turn-a","status":"completed"}}})).await;
    let result = a.task.await.unwrap().unwrap();
    assert_eq!(result["reply"], "收到");
    assert_eq!(result["agent_session_id"], "thread-a");
    b.task.abort();
}

#[tokio::test]
async fn original_numeric_and_string_ids_cancel_independently() {
    let mut p = Peer::codex("chat-fixture-id", false).await;
    p.approval(json!(15), "echo numeric").await;
    p.approval(json!("15"), "echo string").await;
    let cards = p.cards(2).await;
    p.write(
        json!({"method":"serverRequest/resolved","params":{"threadId":"thread-a","requestId":15}}),
    )
    .await;
    let remaining = p.cards(1).await.remove(0);
    assert_eq!(remaining.detail, "echo string");
    let stale = cards.iter().find(|c| c.key != remaining.key).unwrap();
    assert!(
        herdr_approval_resolve(p.sid.clone(), stale.key.clone(), true, None)
            .await
            .is_err()
    );
    p.resolve(&remaining, true).await;
    assert_eq!(
        p.read().await,
        json!({"id":"15","result":{"decision":"accept"}})
    );
    p.approval(json!("15"), "echo replay").await;
    assert!(p.task.await.unwrap().is_err());
}

#[tokio::test]
async fn file_requests_separate_session_grants() {
    let mut p = Peer::codex("chat-fixture-patch", false).await;
    let mut params = json!({"threadId":"thread-a","turnId":"turn-a","itemId":"patch"});
    p.write(json!({"method":"item/fileChange/requestApproval","id":"unknown","params":params}))
        .await;
    let card = p.cards(1).await.remove(0);
    assert!(card.can_allow && card.can_session);
    assert!(card.detail.contains("未提供补丁"));
    p.resolve(&card, false).await;
    assert_eq!(p.read().await["result"]["decision"], "decline");
    p.write(
        json!({"method":"item/started","params":{"threadId":"thread-a","turnId":"turn-a",
        "item":{"type":"fileChange","id":"patch","changes":[
            {"path":"README.md","kind":{"type":"update","move_path":"GUIDE.md"},"diff":"+fixture"}
        ]}}}),
    )
    .await;
    p.write(json!({"method":"item/fileChange/requestApproval","id":"edit","params":params}))
        .await;
    let card = p.cards(1).await.remove(0);
    assert!(
        card.can_allow
            && card.detail.contains("README.md → GUIDE.md")
            && card.detail.contains("+fixture")
    );
    p.resolve(&card, true).await;
    assert_eq!(
        p.read().await,
        json!({"id":"edit","result":{"decision":"accept"}})
    );
    params["grantRoot"] = json!("D:\\");
    p.write(json!({"method":"item/fileChange/requestApproval","id":20,"params":params}))
        .await;
    let card = p.cards(1).await.remove(0);
    assert!(card.can_allow && card.can_session);
    herdr_approval_resolve(p.sid.clone(), card.key, true, Some(true)).await.unwrap();
    assert_eq!(p.read().await["result"]["decision"], "acceptForSession");
    p.task.abort();
}

#[tokio::test]
async fn permission_grant_is_explicit_and_limited_to_one_turn() {
    let mut p = Peer::codex("chat-fixture-permission", false).await;
    for (id, allow) in [(2, false), (3, true)] {
        p.write(
            json!({"method":"item/permissions/requestApproval","id":id,"params":{
                "threadId":"thread-a","turnId":"turn-a","itemId":"ask",
                "permissions":{"network":{"enabled":true},"fileSystem":null}
            }}),
        )
        .await;
        let card = p.cards(1).await.remove(0);
        assert_eq!(card.scope, "turn");
        p.resolve(&card, allow).await;
        let grant = if allow {
            json!({"network":{"enabled":true}})
        } else {
            json!({})
        };
        assert_eq!(
            p.read().await,
            json!({"id":id, "result":{"permissions":grant,"scope":"turn"}})
        );
    }
    p.task.abort();
}

#[tokio::test]
async fn orphaned_commands_stop_and_eof_clear_callbacks_never_reuse_keys() {
    let sid = "chat-fixture-drop";
    let mut p = Peer::codex(sid, false).await;
    p.approval(json!(1), "echo pending").await;
    let old = p.cards(1).await.remove(0);
    p.task.abort();
    let _ = (&mut p.task).await;
    p.cards(0).await;
    let mut p = Peer::codex(sid, false).await;
    p.approval(json!(1), "echo another").await;
    assert_ne!(p.cards(1).await[0].key, old.key);
    assert!(herdr_approval_resolve(sid.into(), old.key, true, None)
        .await
        .is_err());
    p.tx.shutdown().await.unwrap();
    assert!((&mut p.task).await.unwrap().is_err());
    p.cards(0).await;
    let mut p = Peer::codex(sid, false).await;
    p.write(
        json!({"method":"item/commandExecution/requestApproval","id":5,"params":{
            "threadId":"someone-else","turnId":"turn-a","itemId":"mismatch","command":"echo noop"
        }}),
    )
    .await;
    assert!((&mut p.task).await.unwrap().is_err());
    p.cards(0).await;
}

#[tokio::test]
async fn native_binding_precedes_reply_and_survives_failed_first_turn() {
    let mut first = Peer::codex("chat-live-codex", false).await;
    assert_eq!(first.binding.try_recv().unwrap(), "thread-a");
    assert!(!first.task.is_finished());
    first.task.abort();

    let mut resumed = Peer::codex("chat-resumed", true).await;
    assert!(resumed.binding.try_recv().is_err());
    resumed.task.abort();

    let mut claude = Peer::new("chat-live-claude", "claude", false);
    claude.read().await;
    claude.write(json!({"type":"system","subtype":"init","session_id":"claude-run"})).await;
    assert_eq!(timeout(Duration::from_secs(1), &mut claude.binding).await.unwrap().unwrap(), "claude-run");
    claude.write(json!({"type":"result","session_id":"claude-run","is_error":true})).await;
    assert!(claude.task.await.unwrap().is_err());
}

#[tokio::test]
async fn claude_host_response_keeps_input_and_no_permission_updates() {
    let mut p = Peer::new("past:claude:fixture", "claude", true);
    assert_eq!(p.read().await["message"]["content"][0]["text"], "检查");
    p.write(json!({"type":"system","subtype":"init","session_id":"thread-a","model":"fixture"}))
        .await;
    let input = json!({"command":"echo 123","description":"只是测试"});
    for id in ["cancel", "reject", "accept", "always"] {
        p.write(json!({"type":"control_request","request_id":id,"request":{
            "subtype":"can_use_tool","tool_name":"Bash","input":input,"tool_use_id":"op",
            "permission_suggestions":[{"type":"addRules","destination":"userSettings"}]
        }}))
        .await;
        let card = p.cards(1).await.remove(0);
        assert!(card.detail.contains("echo 123"));
        p.silent().await;
        if id == "cancel" {
            p.write(json!({"type":"control_cancel_request","request_id":"cancel"}))
                .await;
            p.cards(0).await;
            continue;
        }
        if id == "always" {
            assert!(card.can_session && card.detail.contains("userSettings"));
            herdr_approval_resolve(p.sid.clone(), card.key, true, Some(true)).await.unwrap();
            let result = p.read().await;
            assert_eq!(result["response"]["response"]["updatedPermissions"][0]["destination"], "userSettings");
            continue;
        }
        p.resolve(&card, id == "accept").await;
        let response = p.read().await;
        assert_eq!(response["response"]["request_id"], id);
        let payload = &response["response"]["response"];
        assert_eq!(payload["toolUseID"], "op");
        if id == "accept" {
            assert_eq!(
                payload,
                &json!({"toolUseID":"op","behavior":"allow","updatedInput":input})
            );
        } else {
            assert_eq!(payload["behavior"], "deny");
            assert!(payload.get("updatedInput").is_none());
        }
    }
    p.write(json!({"type":"result","session_id":"thread-a","subtype":"success","result":"完毕"}))
        .await;
    let result = p.task.await.unwrap().unwrap();
    assert_eq!(result["reply"], "完毕");
    assert_eq!(result["actual_model"], "fixture");
}

#[test]
fn claude_thinking_streams_and_does_not_duplicate() {
    let session = AgentChatSession {
        id: "chat-think".into(),
        agent: "claude".into(),
        cwd: "D:\\local fixture".into(),
        agent_session_id: Some("thread-a".into()),
        ..Default::default()
    };
    let mut claude = claude::Claude::default();
    let thinking_of = |turn: &Turn| -> Vec<(String, Value)> {
        turn.logs
            .iter()
            .filter(|(kind, _, _)| *kind == "thinking")
            .map(|(_, text, raw)| (text.clone(), raw.clone()))
            .collect()
    };
    // Deltas stream live; the finished block must not repeat them.
    let (tx, _rx) = mpsc::unbounded_channel();
    let mut turn = Turn {
        app: None,
        session: &session,
        tx,
        callbacks: HashMap::new(),
        seen: HashSet::new(),
        outbox: Vec::new(),
        logs: Vec::new(),
        declined: false,
        blocked_reason: None,
        started: Instant::now(),
    };
    claude
        .receive(&mut turn, &json!({"type":"system","subtype":"init","session_id":"thread-a"}))
        .unwrap();
    claude
        .receive(&mut turn, &json!({"type":"stream_event","session_id":"thread-a",
            "event":{"delta":{"type":"thinking_delta","thinking":"想一想"}}}))
        .unwrap();
    claude
        .receive(&mut turn, &json!({"type":"assistant","session_id":"thread-a","message":{"model":"m",
            "content":[{"type":"thinking","thinking":"想一想"},{"type":"text","text":"答"}]}}))
        .unwrap();
    let rows = thinking_of(&turn);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].0, "想一想");
    assert_eq!(rows[0].1["delta"], true);

    // Without partial messages only the finished block arrives; emit it once.
    let (tx, _rx) = mpsc::unbounded_channel();
    let mut turn = Turn {
        app: None,
        session: &session,
        tx,
        callbacks: HashMap::new(),
        seen: HashSet::new(),
        outbox: Vec::new(),
        logs: Vec::new(),
        declined: false,
        blocked_reason: None,
        started: Instant::now(),
    };
    claude.receive(&mut turn, &json!({"type":"system","subtype":"init","session_id":"thread-a"})).unwrap();
    claude
        .receive(&mut turn, &json!({"type":"assistant","session_id":"thread-a","message":{"model":"m",
            "content":[{"type":"thinking","thinking":"完整思考"}]}}))
        .unwrap();
    let rows = thinking_of(&turn);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].0, "完整思考");
    assert_eq!(rows[0].1["complete"], true);
}

#[tokio::test]
async fn claude_yolo_auto_allows_host_permission_requests() {
    let mut p = Peer::claude_yolo("yolo:claude:fixture", true);
    assert_eq!(p.read().await["message"]["content"][0]["text"], "检查");
    p.write(json!({"type":"system","subtype":"init","session_id":"thread-a"}))
        .await;
    let input = json!({"command":"rm -rf out/menu","description":"清理构建产物"});
    for id in ["r1", "r2"] {
        p.write(json!({"type":"control_request","request_id":id,"request":{
            "subtype":"can_use_tool","tool_name":"Bash","input":input,"tool_use_id":"op",
            "decision_reason":"危险 rm 操作"
        }}))
        .await;
        // The CLI still forwards safety-check requests under bypassPermissions;
        // YOLO answers allow immediately and creates no approval card.
        let response = p.read().await;
        assert_eq!(response["type"], "control_response");
        assert_eq!(response["response"]["request_id"], id);
        assert_eq!(
            response["response"]["response"],
            json!({"toolUseID":"op","behavior":"allow","updatedInput":input})
        );
    }
    p.cards(0).await;
    p.silent().await;
    p.write(json!({"type":"result","session_id":"thread-a","subtype":"success","result":"完毕"}))
        .await;
    assert_eq!(p.task.await.unwrap().unwrap()["reply"], "完毕");
}

#[tokio::test]
#[ignore = "requires installed Codex CLI; only performs initialize and model/list"]
async fn local_codex_catalog() {
    let rows = codex_models().await.unwrap();
    let models = crate::commands::agents::codex::picker_models(&rows);
    assert!(!models.is_empty());
    assert!(models
        .iter()
        .any(|m| m["thinking"].as_array().is_some_and(|v| !v.is_empty())));
    println!("Codex picker: {} visible models", models.len());
    for m in models {
        println!("{} {:?}", m["id"], m["thinking"]);
    }
}

#[tokio::test]
async fn steer_targets_the_running_turn_and_waits_for_ack() {
    use crate::commands::run_control::{herdr_running_turns, herdr_steer_turn, Registration};
    let sid = "past:codex:test-steering";
    let (_guard, _cancel) = Registration::start(sid).unwrap();
    let mut peer = Peer::codex(sid, true).await;
    let turns = serde_json::to_value(herdr_running_turns().unwrap()).unwrap();
    let run = turns
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["session_id"] == sid)
        .unwrap()["run_id"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(herdr_steer_turn(sid.into(), "old".into(), "stale".into())
        .await
        .is_err());
    peer.approval(json!("test"), "example").await;
    peer.cards(1).await;
    let steering = tokio::spawn(herdr_steer_turn(sid.into(), run, "补充要求".into()));
    let packet = peer.read().await;
    assert_eq!(packet["method"], "turn/steer");
    assert_eq!(packet["params"]["threadId"], "thread-a");
    assert_eq!(packet["params"]["expectedTurnId"], "turn-a");
    assert_eq!(packet["params"]["input"][0]["text"], "补充要求");
    assert!(!steering.is_finished());
    peer.write(json!({"id":packet["id"],"result":{"turnId":"turn-a"}}))
        .await;
    timeout(Duration::from_secs(2), steering)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    peer.task.abort();
    let _ = peer.task.await;
}

#[tokio::test]
async fn claude_steer_writes_stream_json_user_message_immediately() {
    use crate::commands::run_control::{herdr_running_turns, herdr_steer_turn, Registration};
    let sid = "past:claude:test-steering";
    let (_guard, _cancel) = Registration::start(sid).unwrap();
    let mut peer = Peer::new(sid, "claude", true);
    let _first = peer.read().await;
    peer.write(json!({
        "type": "system",
        "subtype": "init",
        "session_id": "thread-a",
        "model": "claude-sonnet-4",
        "permissionMode": "default"
    }))
    .await;
    let turns = serde_json::to_value(herdr_running_turns().unwrap()).unwrap();
    let run = turns
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["session_id"] == sid)
        .unwrap()["run_id"]
        .as_str()
        .unwrap()
        .to_string();
    let steering = tokio::spawn(herdr_steer_turn(sid.into(), run, "改用简单实现".into()));
    let packet = peer.read().await;
    assert_eq!(packet["type"], "user");
    assert_eq!(packet["message"]["role"], "user");
    assert_eq!(packet["message"]["content"][0]["text"], "改用简单实现");
    timeout(Duration::from_secs(2), steering)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    peer.task.abort();
    let _ = peer.task.await;
}

#[test]
fn claude_init_warns_when_cli_falls_back_to_plan_mode() {
    let session = AgentChatSession {
        id: "chat-plan-warn".into(),
        agent: "claude".into(),
        ..Default::default()
    };
    let (tx, _rx) = mpsc::unbounded_channel();
    let mut turn = Turn {
        app: None,
        session: &session,
        callbacks: HashMap::new(),
        seen: HashSet::new(),
        tx,
        outbox: Vec::new(),
        logs: Vec::new(),
        declined: false,
        blocked_reason: None,
        started: Instant::now(),
    };
    let mut claude = claude::Claude::default().with_requested_mode("bypassPermissions");
    claude
        .receive(
            &mut turn,
            &json!({
                "type": "system",
                "subtype": "init",
                "session_id": "thread-plan",
                "model": "claude-sonnet-4",
                "permissionMode": "plan"
            }),
        )
        .unwrap();
    assert!(turn.logs.iter().any(|(kind, content, _)| {
        *kind == "system" && content.contains("plan") && content.contains("settings.json")
    }));
}

#[tokio::test]
async fn explicit_modes_require_matching_cli_permissions_before_a_prompt() {
    for (resume, mode, policy, sandbox) in [
        (false, "ask", "untrusted", "workspace-write"),
        (true, "auto", "on-request", "workspace-write"),
        (false, "readonly", "never", "read-only"),
        (true, "yolo", "never", "danger-full-access"),
    ] {
        let mut p = Peer::configured("test:permissions", "codex", resume, Some(mode), false);
        assert_eq!(p.read().await["method"], "initialize");
        p.write(json!({"id":1,"result":{}})).await;
        assert_eq!(p.read().await["method"], "initialized");
        let req = p.read().await;
        assert_eq!(
            req["method"],
            if resume {
                "thread/resume"
            } else {
                "thread/start"
            }
        );
        assert_eq!(req["params"]["sandbox"], sandbox);
        assert_eq!(req["params"]["approvalPolicy"], policy);
        p.write(json!({"id":2,"result":{"thread":{"id":"thread-a"},"approvalsReviewer":"user","approvalPolicy":"untrusted","sandbox":{"type":"readOnly"}}})).await;
        let err = timeout(Duration::from_secs(2), p.task)
            .await
            .unwrap()
            .unwrap()
            .unwrap_err();
        assert!(err.contains("未应用所选审批"));
        assert!(p.rx.next_line().await.unwrap().is_none());
    }
}
