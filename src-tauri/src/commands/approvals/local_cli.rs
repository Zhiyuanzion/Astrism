//! Opt-in local CLI integration. The endpoint is ephemeral loopback only.
//! Clear inherited credentials; do not substitute a real model/provider.
//! cargo test --lib commands::approvals::local_cli -- --ignored --nocapture
use super::*;
use tokio::io::AsyncReadExt;
use tokio::net::TcpListener;
use tokio::time::timeout;

fn codex_reply(n: usize, request: &Value) -> String {
    let item = if n == 0 {
        let tools = request["tools"]
            .as_array()
            .expect("fixture needs provider tools");
        let (name, args) = if tools.iter().any(|t| t["name"] == "shell_command") {
            (
                "shell_command",
                json!({"command":"echo PANEL_LOCAL_CHECK","sandbox_permissions":"require_escalated","justification":"Run just the local echo fixture?"}),
            )
        } else if tools.iter().any(|t| t["name"] == "exec_command") {
            (
                "exec_command",
                json!({"cmd":"echo PANEL_LOCAL_CHECK","sandbox_permissions":"require_escalated","justification":"Run just the local echo fixture?"}),
            )
        } else {
            panic!(
                "CLI does not advertise a supported echo tool: {:?}",
                tools
                    .iter()
                    .filter_map(|t| t["name"].as_str())
                    .take(16)
                    .collect::<Vec<_>>()
            );
        };
        json!({"type":"function_call","id":"fc_panel","call_id":"call_panel","name":name,"arguments":args.to_string(),"status":"completed"})
    } else {
        json!({"type":"message","id":"msg_panel","role":"assistant","phase":"final_answer","status":"completed",
            "content":[{"type":"output_text","text":"fixture complete","annotations":[]}]})
    };
    let id = format!("resp_panel_{n}");
    [
        json!({"type":"response.created","response":{"id":id,"status":"in_progress"}}),
        json!({"type":"response.output_item.added","output_index":0,"item":item}),
        json!({"type":"response.output_item.done","output_index":0,"item":item}),
        json!({"type":"response.completed","response":{"id":id,"status":"completed","output":[item],
            "usage":{"input_tokens":8,"output_tokens":5,"total_tokens":13}}}),
    ]
    .iter()
    .map(|v| format!("data: {v}\n\n"))
    .collect()
}

fn claude_reply(n: usize, test_file: &str) -> String {
    let first = n == 0;
    let block = if first {
        json!({"type":"tool_use","id":"toolu_panel","name":"Edit","input":{}})
    } else {
        json!({"type":"text","text":""})
    };
    let delta = if first {
        json!({"type":"input_json_delta","partial_json":json!({
            "file_path":test_file, "old_string":"","new_string":"PANEL_LOCAL_CHECK","replace_all":false
        }).to_string()})
    } else {
        json!({"type":"text_delta","text":"fixture complete"})
    };
    [
        json!({"type":"message_start","message":{"id":format!("msg_panel_{n}"),"type":"message","role":"assistant",
            "content":[],"model":"claude-sonnet-4-6","stop_reason":null,"stop_sequence":null,"usage":{"input_tokens":8,"output_tokens":1}}}),
        json!({"type":"content_block_start","index":0,"content_block":block}),
        json!({"type":"content_block_delta","index":0,"delta":delta}),
        json!({"type":"content_block_stop","index":0}),
        json!({"type":"message_delta","delta":{"stop_reason":if first {"tool_use"} else {"end_turn"},"stop_sequence":null},"usage":{"output_tokens":5}}),
        json!({"type":"message_stop"}),
    ].iter().map(|v|format!("event: {}\ndata: {v}\n\n",v["type"].as_str().unwrap())).collect()
}

async fn serve(listener: TcpListener, codex: bool, test_file: String) {
    let mut count = 0;
    loop {
        let (stream, _) = listener.accept().await.unwrap();
        let mut stream = BufReader::new(stream);
        let mut line = String::new();
        stream.read_line(&mut line).await.unwrap();
        let primary = line.starts_with("POST ")
            && if codex {
                line.contains("/responses")
            } else {
                line.contains("/messages?") || line.contains("/messages ")
            };
        let mut length = 0;
        loop {
            line.clear();
            stream.read_line(&mut line).await.unwrap();
            if line.trim().is_empty() {
                break;
            }
            if let Some(n) = line.to_lowercase().strip_prefix("content-length:") {
                length = n.trim().parse().unwrap();
            }
        }
        if length > 8 * 1024 * 1024 {
            continue;
        }
        let mut body = vec![0; length];
        if stream.read_exact(&mut body).await.is_err() {
            continue;
        }
        let (status, mime, reply) = if primary {
            let request: Value =
                serde_json::from_slice(&body).expect("expected local fixture JSON");
            if codex && count > 0 {
                let output = request["input"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|v| v["type"] == "function_call_output" && v["call_id"] == "call_panel")
                    .and_then(|v| v["output"].as_str())
                    .expect("expected the echo result");
                assert!(output.contains("PANEL_LOCAL_CHECK") && output.contains("code 0"));
            }
            let r = if codex {
                codex_reply(count, &request)
            } else {
                claude_reply(count, &test_file)
            };
            count += 1;
            eprintln!("loopback response {count}");
            ("200 OK", "text/event-stream", r)
        } else {
            ("404 Not Found", "application/json", "{}".to_string())
        };
        let response = format!("HTTP/1.1 {status}\r\nContent-Type: {mime}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{reply}",reply.len());
        let _ = stream.get_mut().write_all(response.as_bytes()).await;
    }
}

async fn real_turn(agent: &str, allow: bool) {
    let codex = agent == "codex";
    let sid = format!("chat-fixture-{agent}-{}-{}", std::process::id(), now_ms());
    let base = std::env::temp_dir().join(&sid);
    let cwd = base.join("workspace");
    let home = base.join("isolated");
    std::fs::create_dir(&base).unwrap();
    std::fs::create_dir(&cwd).unwrap();
    std::fs::create_dir(&home).unwrap();
    let test_file = cwd.join("approval-fixture.txt");
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let api = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(serve(listener, codex, test_file.display().to_string()));
    let session = AgentChatSession {
        id: sid.clone(),
        agent: agent.into(),
        cwd: cwd.display().to_string(),
        ..Default::default()
    };
    let mut command = local_command(&session).unwrap();
    command.env_clear();
    for key in [
        "Path",
        "PATH",
        "SystemRoot",
        "windir",
        "COMSPEC",
        "PATHEXT",
        "ProgramFiles",
        "ProgramFiles(x86)",
        "SystemDrive",
        "NUMBER_OF_PROCESSORS",
    ] {
        if let Some(value) = std::env::var_os(key) {
            command.env(key, value);
        }
    }
    for key in [
        "CODEX_HOME",
        "USERPROFILE",
        "APPDATA",
        "LOCALAPPDATA",
        "HOME",
        "CLAUDE_CONFIG_DIR",
        "TEMP",
        "TMP",
        "TMPDIR",
    ] {
        command.env(key, &home);
    }
    // If some optional CLI component ignores a local provider URL, fail closed.
    command
        .env("HTTP_PROXY", "http://127.0.0.1:1")
        .env("HTTPS_PROXY", "http://127.0.0.1:1")
        .env("NO_PROXY", "127.0.0.1,localhost")
        .env("OPENAI_BASE_URL", &api)
        .env("ANTHROPIC_BASE_URL", &api);
    if codex {
        std::fs::write(home.join("config.toml"),format!(
            "model_provider=\"fixture\"\nmodel=\"gpt-5.4\"\napproval_policy=\"on-request\"\nsandbox_mode=\"read-only\"\n\
             [model_providers.fixture]\nname=\"Panel fixture\"\nbase_url=\"{api}/v1\"\nwire_api=\"responses\"\n\
             requires_openai_auth=false\nsupports_websockets=false\n[analytics]\nenabled=false\n"
        )).unwrap();
        command.args(["app-server", "--stdio"]);
    } else {
        command
            .env("ANTHROPIC_API_KEY", "panel-fixture-not-a-key")
            .env("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1")
            .env("DISABLE_AUTOUPDATER", "1");
        claude::configure(&mut command, &session, Some("claude-sonnet-4-6"), None).unwrap();
        command.args([
            "--bare",
            "--permission-mode",
            "manual",
            "--strict-mcp-config",
            "--no-session-persistence",
        ]);
    }
    let mut child = command.spawn().unwrap();
    let stdout = child.stdout.take().unwrap();
    let stdin = child.stdin.take().unwrap();
    let (bound, mut binding) = oneshot::channel();
    let turn = tokio::spawn(async move {
        let bind = |id| async move {
            let _ = bound.send(id);
            Ok(())
        };
        if codex {
            drive(
                None,
                &session,
                codex::Codex::new("Local fixture only", None, None, &[]),
                codex::initialize(),
                stdout,
                stdin,
                bind,
            )
            .await
        } else {
            drive(
                None,
                &session,
                claude::Claude::default(),
                claude::input("Local fixture only", &[]).await?,
                stdout,
                stdin,
                bind,
            )
            .await
        }
    });
    let card = timeout(Duration::from_secs(20), async {
        loop {
            if let Some(c) = herdr_approvals_pending()
                .unwrap()
                .into_iter()
                .find(|c| c.session_id == sid)
            {
                return Some(c);
            }
            if turn.is_finished() || server.is_finished() {
                return None;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("no callback from local CLI");
    let live_id;
    if let Some(card) = card {
        live_id = binding.try_recv().expect("native id must arrive before approval or completion");
        assert!(!test_file.exists());
        assert!(card.can_allow);
        if codex {
            assert_eq!(card.scope, "once");
            assert!(card.detail.contains("echo PANEL_LOCAL_CHECK"));
            assert_eq!(card.action, "执行命令");
        } else {
            // Some Claude versions propose rules in addition to a one-time
            // decision. Check the exact rules shown, but never apply them here.
            let rules = card.detail.split_once("始终允许将应用以下 Claude Code 规则（含保存位置）\n");
            assert_eq!(card.can_session, rules.is_some());
            if let Some((_, raw)) = rules {
                assert_eq!(card.scope, "rules");
                let suggestions: Value = serde_json::from_str(raw).unwrap();
                assert!(suggestions.as_array().is_some_and(|items| !items.is_empty()
                    && items.iter().all(|item| item["type"].is_string())));
            } else {
                assert_eq!(card.scope, "once");
            }
            let input: Value =
                serde_json::from_str(card.detail.split("\n\n").next().unwrap()).unwrap();
            assert_eq!(
                input,
                json!({"file_path":test_file,"old_string":"","new_string":"PANEL_LOCAL_CHECK","replace_all":false})
            );
            assert_eq!(card.action, "使用 Edit");
        }
        eprintln!("{agent}: observed real {} → {allow}", card.action);
        herdr_approval_resolve(sid.clone(), card.key, allow, None)
            .await
            .unwrap();
    } else {
        panic!(
            "local CLI ended without scoped approval: {:?}",
            timeout(Duration::from_millis(500), turn).await
        );
    }
    let result = timeout(Duration::from_secs(15), turn)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(result["agent_session_id"], live_id);
    assert!(result["agent_session_id"]
        .as_str()
        .is_some_and(|s| !s.is_empty()));
    if codex && !allow && result["mode"] == "approval-denied" {
        assert!(result["reply"].as_str().unwrap().contains("已拒绝"));
    } else {
        assert_eq!(result["reply"], "fixture complete");
    }
    if !codex {
        assert_eq!(test_file.is_file(), allow);
    }
    if let Ok(content) = std::fs::read_to_string(&test_file) {
        assert_eq!(content.trim(), "PANEL_LOCAL_CHECK");
    }
    assert!(!herdr_approvals_pending()
        .unwrap()
        .iter()
        .any(|c| c.session_id == sid));
    server.abort();
    if timeout(Duration::from_secs(2), child.wait()).await.is_err() {
        let _ = child.kill().await;
    }
    if codex && allow {
        // Reuse this test's credential-free command and temporary CODEX_HOME.
        // No provider is listening by this point. Forking must not send input.
        let parent = result["agent_session_id"].as_str().unwrap();
        let child_id = super::fork::run(&mut command, parent).await.unwrap();
        assert_ne!(parent, child_id);
        crate::commands::transcripts::check_fixture_fork(&home.join("sessions"),parent,&child_id);
        eprintln!("Codex native fork created a distinct thread in the isolated store");
    }
    let temp = std::env::temp_dir().canonicalize().unwrap();
    let target = base.canonicalize().unwrap();
    assert!(target.parent() == Some(temp.as_path()) && target.file_name() == Some(sid.as_ref()));
    let _ = std::fs::remove_dir_all(target);
}

#[tokio::test]
#[ignore = "requires installed Codex CLI and isolated loopback"]
async fn codex_local() {
    real_turn("codex", false).await;
    real_turn("codex", true).await;
}

#[tokio::test]
#[ignore = "requires installed Claude Code CLI and isolated loopback"]
async fn claude_local() {
    real_turn("claude", false).await;
    real_turn("claude", true).await;
}
