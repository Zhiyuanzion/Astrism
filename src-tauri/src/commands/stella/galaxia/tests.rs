use super::*;
use base64::Engine as _;
use tokio::sync::{mpsc, oneshot, RwLock};

type Requests = mpsc::UnboundedReceiver<(Value, oneshot::Sender<Value>)>;

fn make_state(mut cfg: HubConfig, room: Option<GalaxiaRoom>) -> (AppState, Requests) {
    let mut herdr = herdr::HerdClient::default();
    let (tx, rx) = mpsc::unbounded_channel();
    herdr.fixture = Some(tx);
    let mut nexus = StellaState::default();
    nexus.memories.push(new_memory(
        "private".into(),
        "DO_NOT_SEND_PRIVATE".into(),
        true,
    ));
    let tmp = std::env::temp_dir().join(format!(
        "hub-test-hive-{}-{}",
        std::process::id(),
        stella_id()
    ));
    if let Some(mut r) = room {
        fs::create_dir_all(&tmp).unwrap();
        if !r.project_dir.is_empty() {
            let project = tmp.join("demo project");
            fs::create_dir(&project).unwrap();
            r.project_dir = project.to_string_lossy().into_owned();
        }
        for name in ["codex", "claude"] {
            let bin = tmp.join(format!("{name}.exe"));
            fs::write(&bin, []).unwrap();
            cfg.plugins.agents.get_mut(name).unwrap().cli_path = bin.to_string_lossy().into_owned();
        }
        insert_room(&mut nexus, r).unwrap();
    }
    (
        AppState {
            config: RwLock::new(cfg),
            config_path: Default::default(),
            plugin_events: Default::default(),
            window_state_path: Default::default(),
            http: reqwest::Client::new(),
            herdr,
            last_maximized: Default::default(),
            agent_sessions_path: Default::default(),
            agent_sessions: Default::default(),
            subagent_ext_path: Default::default(),
            stella_state_path: tmp.join("nexus.json"),
            stella_state: RwLock::new(nexus),
            mirage_state_path: tmp.join("mirage.json"),
            mirage_state: Default::default(),
            mcp: None,
        },
        rx,
    )
}

fn is_agent_argv(argv: &[String], agent: &str) -> bool {
    let check = |s: &str| {
        let lower = s.to_ascii_lowercase();
        let stem = Path::new(s)
            .file_stem()
            .and_then(|v| v.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        match agent {
            "pi" => stem == "pi" || lower.contains("pi-coding-agent"),
            "claude" => stem == "claude" || lower.contains("claude-code"),
            "codex" => stem == "codex",
            "omp" => stem == "omp",
            "dsh" => stem == "dsh" || lower.contains("@deepseek-ai/dsh"),
            _ => stem == agent,
        }
    };
    argv.iter().take(2).any(|part| check(part))
}

fn respond(req: (Value, oneshot::Sender<Value>), content: &str, ok: bool) -> (Vec<String>, String) {
    let (params, tx) = req;
    let argv: Vec<String> = params["argv"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect();
    let prompt = argv.last().unwrap().clone();
    if params["cwd"].is_string() && (is_agent_argv(&argv, "codex") || is_agent_argv(&argv, "claude")) {
        let cwd = params["cwd"].as_str().unwrap();
        assert!(Path::new(cwd).is_dir());
        if is_agent_argv(&argv, "codex") {
            assert!(argv.windows(2).any(|pair| pair == ["--cd", cwd]));
        }
    }
    assert!(!prompt.contains("DO_NOT_SEND_PRIVATE"));
    assert!(!argv.iter().any(|x| x == "resume" || x == "--resume"));
    let raw = if is_agent_argv(&argv, "codex") {
        json!({"type":"item.completed","item":{"type":"agent_message","text":content}})
            .to_string()
    } else if is_agent_argv(&argv, "pi") {
        json!({"type":"message_end","message":{"role":"assistant","content":[{"type":"text","text":content}]}})
            .to_string()
    } else {
        content.to_string()
    };
    let encoded = base64::engine::general_purpose::STANDARD.encode(raw);
    let _ = tx.send(json!({
        "exit_code": if ok { 0 } else { 1 },
        "stdout": encoded
    }));
    (argv, prompt)
}

fn read_room_and_cleanup(state: &AppState) -> GalaxiaRoom {
    let data = fs::read(&state.stella_state_path).unwrap();
    let parsed: StellaState = serde_json::from_slice(&data).unwrap();
    let _ = fs::remove_file(&state.stella_state_path);
    cleanup_fixture(state);
    parsed.swarm_rooms.into_iter().next().unwrap()
}

fn cleanup_fixture(state: &AppState) {
    let dir = state.stella_state_path.parent().unwrap();
    let _ = fs::remove_file(dir.join("codex.exe"));
    let _ = fs::remove_file(dir.join("claude.exe"));
    let _ = fs::remove_dir(dir.join("demo project"));
    let _ = fs::remove_dir(dir);
}

#[test]
fn stall_monitor_threshold_cooldown_cap_and_progress_reset() {
    let mut monitor = StallMonitorState::new(0);
    assert_eq!(monitor.evaluate(179_999), StallDecision::None);
    assert_eq!(
        monitor.evaluate(180_000),
        StallDecision::Alert {
            idle_ms: 180_000,
            alert_number: 1
        },
    );
    assert_eq!(monitor.check_and_mark(180_000), Some((180_000, 1)));
    assert_eq!(monitor.evaluate(779_999), StallDecision::Cooldown);
    assert_eq!(
        monitor.evaluate(780_000),
        StallDecision::Alert {
            idle_ms: 780_000,
            alert_number: 2
        },
    );
    assert_eq!(monitor.check_and_mark(780_000), Some((780_000, 2)));
    assert_eq!(monitor.check_and_mark(1_380_000), Some((1_380_000, 3)));
    assert_eq!(monitor.evaluate(1_980_000), StallDecision::Capped);

    monitor.record_progress(2_000_000);
    monitor.record_progress(1_999_999);
    assert_eq!(monitor.last_progress_ms, 2_000_000);
    assert_eq!(monitor.last_stall_alert_ms, None);
    assert_eq!(monitor.stall_alert_count, 0);
    assert_eq!(monitor.evaluate(2_179_999), StallDecision::None);
    assert_eq!(monitor.check_and_mark(2_180_000), Some((180_000, 1)));
}

#[test]
fn galaxia_message_fields_serialize_and_legacy_messages_still_load() {
    let legacy: GalaxiaMessage = serde_json::from_value(json!({ "id": "legacy" })).unwrap();
    assert_eq!(legacy.kind, "message");
    assert!(legacy.refs.is_empty());
    assert_eq!(legacy.seq, None);

    let serialized = serde_json::to_value(&legacy).unwrap();
    assert_eq!(serialized["kind"], "message");
    assert!(serialized.get("refs").is_none());
    assert!(serialized.get("seq").is_none());
    assert_eq!(message_ref_label(&legacy, None).as_deref(), Some("legacy"));

    let post = GalaxiaMessage {
        seq: Some(2),
        kind: "decision".into(),
        refs: vec!["#1".into()],
        ..legacy
    };
    let serialized = serde_json::to_value(&post).unwrap();
    assert_eq!(serialized["kind"], "decision");
    assert_eq!(serialized["refs"], json!(["#1"]));
    assert_eq!(serialized["seq"], 2);
    assert_eq!(post.ref_label().as_deref(), Some("#2"));
}

#[tokio::test]
async fn stall_poll_skips_paused_runs_and_posts_with_step_reference() {
    let room = GalaxiaRoom {
        id: "stall-room".into(),
        messages: vec![GalaxiaMessage {
            id: "goal".into(),
            ..Default::default()
        }],
        hive: Some(HiveRun {
            status: "running".into(),
            paused: true,
            lead_agent: Some("codex".into()),
            steps: vec![HiveStep {
                id: "step-plan".into(),
                status: "running".into(),
                ..Default::default()
            }],
            ..Default::default()
        }),
        ..Default::default()
    };
    let (state, _) = make_state(HubConfig::default(), Some(room));
    let ctrl = RunControl::new();
    let now = now_ms() + STALL_THRESHOLD_MS;
    poll_room_stall(&state, None, "stall-room", &ctrl, now).await;
    assert!(ctrl.take_steers().await.is_empty());
    state.stella_state.write().await.swarm_rooms[0]
        .hive
        .as_mut()
        .unwrap()
        .paused = false;
    poll_room_stall(&state, None, "stall-room", &ctrl, now).await;
    poll_room_stall(&state, None, "stall-room", &ctrl, now).await;
    let saved = read_room_and_cleanup(&state);
    assert_eq!(saved.messages.len(), 2);
    let alert = &saved.messages[1];
    assert_eq!(alert.kind, "stall");
    assert_eq!(alert.seq, Some(2));
    assert_eq!(alert.refs, ["#1", "step-plan"]);
    assert_eq!(alert.mentions, ["codex"]);
    assert!(alert.content.contains("1/3"));
    assert_eq!(ctrl.take_steers().await, [alert.content.clone()]);
    assert_eq!(ctrl.stall_monitor.lock().await.stall_alert_count, 1);
}

#[test]
fn room_posts_keep_ids_and_number_new_and_legacy_messages() {
    let mut room = GalaxiaRoom::default();
    for seq in 1..=2 {
        let id = format!("post-{seq}");
        let msg = GalaxiaMessage {
            id: id.clone(),
            kind: "  ProGress ".into(),
            ..Default::default()
        };
        assert_eq!(
            push_room_message(&mut room, msg),
            (id, seq, format!("#{seq}"))
        );
    }
    room.messages.push(GalaxiaMessage {
        id: "legacy".into(),
        ..Default::default()
    });
    assert_eq!(latest_room_ref(&room).as_deref(), Some("#3"));
    let msg = GalaxiaMessage {
        id: "post-4".into(),
        kind: " Custom ".into(),
        refs: vec![" #2 ".into(), " ".into(), "#1".into(), "#2".into()],
        ..Default::default()
    };
    assert_eq!(
        push_room_message(&mut room, msg),
        ("post-4".into(), 4, "#4".into())
    );
    assert_eq!(room.messages[0].kind, "progress");
    assert_eq!(room.messages[2].seq, None);
    assert_eq!(room.messages[3].kind, "custom");
    assert_eq!(room.messages[3].refs, ["#2", "#1"]);
    assert_eq!(latest_room_ref(&room).as_deref(), Some("#4"));
    assert_eq!(normalize_post_kind(" "), "message");
}

#[test]
fn empty_turn_tracker_nudges_each_key_once() {
    let mut tracker = EmptyTurnNudgeTracker::default();
    assert!(!tracker.should_nudge("plan", "done"));
    assert!(tracker.should_nudge("plan", " \n\t"));
    assert!(!tracker.should_nudge("plan", ""));
    assert!(tracker.should_nudge("worker", ""));
}

#[tokio::test]
async fn empty_turn_retries_once_and_persists_the_nudge() {
    for retry_output in ["", "已完成"] {
        let (state, mut requests) = make_state(
            HubConfig::default(),
            Some(GalaxiaRoom {
                id: "nudge-room".into(),
                messages: vec![GalaxiaMessage {
                    id: "goal".into(),
                    seq: Some(1),
                    ..Default::default()
                }],
                ..Default::default()
            }),
        );
        let ctrl = RunControl::new();
        let meta = AgentTurnMeta {
            model: None,
            thinking: None,
            permission_mode: None,
        };
        let mut tracker = EmptyTurnNudgeTracker::default();
        let execute = execute_agent_turn_with_nudge(
            &state,
            None,
            &ctrl,
            "nudge-room",
            "step-1",
            "codex",
            "主代理",
            "",
            &meta,
            "完成任务",
            vec!["#1".into()],
            &mut tracker,
        );
        let fixture = async {
            let (_, tx) = requests.recv().await.unwrap();
            tx.send(json!({ "exit_code": 0, "stdout": "" })).unwrap();
            let (params, tx) = requests.recv().await.unwrap();
            let prompt = params["argv"]
                .as_array()
                .unwrap()
                .last()
                .unwrap()
                .as_str()
                .unwrap();
            assert!(prompt.starts_with("完成任务"));
            assert!(prompt.contains("主代理，上一轮没有返回可用输出"));
            if retry_output.is_empty() {
                tx.send(json!({ "exit_code": 0, "stdout": "" })).unwrap();
            } else {
                respond((params, tx), retry_output, true);
            }
        };
        let (result, ()) = tokio::time::timeout(Duration::from_secs(5), async {
            tokio::join!(execute, fixture)
        })
        .await
        .expect("空输出最多重试一次");
        assert!(matches!(
            requests.try_recv(),
            Err(mpsc::error::TryRecvError::Empty)
        ));
        if retry_output.is_empty() {
            assert!(result.unwrap_err().contains("重试后仍未收到有效输出"));
        } else {
            assert_eq!(result.unwrap(), retry_output);
        }
        let room = read_room_and_cleanup(&state);
        assert_eq!(room.messages.len(), 2);
        let nudge = &room.messages[1];
        assert_eq!(nudge.kind, "nudge");
        assert_eq!(nudge.seq, Some(2));
        assert_eq!(nudge.refs, ["#1"]);
        assert_eq!(nudge.mentions, ["codex"]);
    }
}

#[tokio::test]
async fn failed_or_timed_out_turns_do_not_nudge() {
    for (response, error) in [
        (json!({ "exit_code": 7, "stdout": "" }), "进程退出码 7"),
        (
            json!({ "exit_code": 0, "stdout": "", "timed_out": true }),
            "Agent 无输出超时，未自动重试",
        ),
    ] {
        let (state, mut requests) = make_state(
            HubConfig::default(),
            Some(GalaxiaRoom {
                id: "failure-room".into(),
                ..Default::default()
            }),
        );
        let ctrl = RunControl::new();
        let meta = AgentTurnMeta {
            model: None,
            thinking: None,
            permission_mode: None,
        };
        let mut tracker = EmptyTurnNudgeTracker::default();
        let execute = execute_agent_turn_with_nudge(
            &state,
            None,
            &ctrl,
            "failure-room",
            "step-1",
            "codex",
            "主代理",
            "",
            &meta,
            "完成任务",
            Vec::new(),
            &mut tracker,
        );
        let fixture = async {
            let (_, tx) = requests.recv().await.unwrap();
            tx.send(response).unwrap();
        };
        let (result, ()) = tokio::time::timeout(Duration::from_secs(5), async {
            tokio::join!(execute, fixture)
        })
        .await
        .expect("硬失败不应重试");
        assert!(result.unwrap_err().ends_with(error));
        assert!(matches!(
            requests.try_recv(),
            Err(mpsc::error::TryRecvError::Empty)
        ));
        assert!(state.stella_state.read().await.swarm_rooms[0]
            .messages
            .is_empty());
        cleanup_fixture(&state);
    }
}

#[test]
fn zero_member_auto_lead_selection_respects_disabled_plugins() {
    let mut cfg = HubConfig::default();
    assert_eq!(pick_lead_agent(&cfg, None, false).unwrap(), "codex");
    assert_eq!(
        pick_lead_agent(&cfg, Some("antigravity"), false).unwrap(),
        "agy"
    );

    cfg.plugins.set_agent_plugin_enabled("codex", false);
    assert_eq!(pick_lead_agent(&cfg, None, false).unwrap(), "claude");
    assert!(pick_lead_agent(&cfg, Some("codex"), false)
        .unwrap_err()
        .contains("agent-codex"));

    cfg.agent_disabled.push("claude".into());
    assert_eq!(pick_lead_agent(&cfg, None, false).unwrap(), "pi");

    let room = make_auto_room(
        "hive-auto-1".into(),
        "梳理发布流程",
        "D:/repo".into(),
        "pi",
        None,
        None,
        clamp_max_turns(None),
        clamp_max_concurrency(None),
        Some("sess-1".into()),
        Some("原对话".into()),
        None,
        "confirm".into(),
        &[],
    )
    .unwrap();
    let run = room.hive.unwrap();
    assert_eq!(run.mode, "auto");
    assert_eq!(run.lead_agent.as_deref(), Some("pi"));
    assert_eq!(run.active_agent.as_deref(), Some("pi"));
    assert_eq!(run.max_turns, DEFAULT_MAX_TURNS);
    assert_eq!(clamp_max_turns(Some(50)), 50);
    assert_eq!(clamp_max_concurrency(Some(12)), 12);
    assert_eq!(run.max_concurrency, default_max_concurrency());
    assert_eq!(run.status, "running");
    assert_eq!(run.source_session.as_deref(), Some("sess-1"));
    assert_eq!(run.source_title.as_deref(), Some("原对话"));
}

#[test]
fn parses_galaxia_action_fences_raw_json_and_plain_text() {
    let delegate = parse_galaxia_action(
        "先并行分析：\n```swarm-action\n{\"action\":\"delegate\",\"plan\":\"分工\",\"tasks\":[{\"id\":\"t1\",\"agent\":\"claude\",\"role\":\"审查\",\"task\":\"看 diff\",\"thinking\":\"high\",\"permission_mode\":\"readonly\"}]}\n```",
    );
    match delegate {
        GalaxiaAction::Delegate { plan, tasks } => {
            assert_eq!(plan, "分工");
            assert_eq!(tasks.len(), 1);
            assert_eq!(tasks[0].agent, "claude");
            assert!(tasks[0].files_boundary.is_empty());
            assert_eq!(tasks[0].thinking.as_deref(), Some("high"));
            assert_eq!(tasks[0].permission_mode.as_deref(), Some("readonly"));
        }
        other => panic!("unexpected action: {other:?}"),
    }

    let handoff = parse_galaxia_action(
        "```json\n{\"action\":\"handoff\",\"target_agent\":\"claude\",\"role\":\"安全审计\",\"reason\":\"需要深挖\",\"context\":\"已完成初筛\"}\n```",
    );
    assert!(matches!(handoff, GalaxiaAction::Handoff { target_agent, .. } if target_agent == "claude"));

    let bare = parse_galaxia_action("{\"action\":\"complete\",\"summary\":\"全部完成\"}");
    assert!(matches!(bare, GalaxiaAction::Complete { summary } if summary == "全部完成"));

    let plain = parse_galaxia_action("直接给出的最终回答。");
    assert!(matches!(plain, GalaxiaAction::Complete { summary } if summary == "直接给出的最终回答。"));
}

#[tokio::test]
async fn manager_parallel_delegate_observe_and_complete_loop() {
    let cfg = HubConfig::default();
    let room = make_auto_room(
        "hive-mgr-1".into(),
        "完成代码审查与测试建议",
        "D:/repo".into(),
        "codex",
        None,
        None,
        8,
        2,
        None,
        None,
        None,
        "auto".into(),
        &[],
    )
    .unwrap();
    let (state, mut rx) = make_state(cfg, Some(room));
    let ctrl = RunControl::new();
    register_control("hive-mgr-1", ctrl.clone()).await;

    let mock = async {
        // Turn 1: manager delegates to claude (plan, high) and pi (readonly)
        let (argv1, prompt1) = respond(
            rx.recv().await.unwrap(),
            "```swarm-action\n{\"action\":\"delegate\",\"plan\":\"并行审查与检查\",\"tasks\":[{\"id\":\"t1\",\"agent\":\"claude\",\"role\":\"代码审查\",\"task\":\"检查风险\",\"thinking\":\"high\",\"permission_mode\":\"plan\"},{\"id\":\"t2\",\"agent\":\"pi\",\"role\":\"测试建议\",\"task\":\"列测试用例\",\"permission_mode\":\"readonly\"}]}\n```",
            true,
        );
        assert!(is_agent_argv(&argv1, "codex"));
        assert!(argv1.windows(2).any(|p| p[0] == "--cd" && p[1].ends_with("demo project")));
        assert!(prompt1.contains("claude") && prompt1.contains("pi"));

        // Receive both worker calls concurrently (up to max_concurrency=2)
        let w1 = rx.recv().await.unwrap();
        let w2 = rx.recv().await.unwrap();
        let (wa, _) = respond(w1, "发现 1 处边界问题", true);
        let (wb, _) = respond(w2, "建议补充 2 条单测", true);
        let all_workers = [wa, wb];
        let claude_argv = all_workers.iter().find(|a| is_agent_argv(a, "claude")).unwrap();
        let pi_argv = all_workers.iter().find(|a| is_agent_argv(a, "pi")).unwrap();
        assert!(claude_argv.iter().any(|x| x == "--effort"));
        assert!(pi_argv.iter().any(|x| x == "--tools"));

        // Turn 2: manager observes both worker outputs and completes
        let (_, prompt2) = respond(
            rx.recv().await.unwrap(),
            "```swarm-action\n{\"action\":\"complete\",\"summary\":\"已完成审查并列出 2 条单测\"}\n```",
            true,
        );
        assert!(prompt2.contains("发现 1 处边界问题"));
        assert!(prompt2.contains("建议补充 2 条单测"));
    };

    let (res, _) = tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(
            run_auto_loop(&state, "hive-mgr-1".into(), ctrl, vec![], None),
            mock
        )
    })
    .await
    .unwrap();
    res.unwrap();

    let saved = read_room_and_cleanup(&state);
    assert!(!busy(&saved));
    assert_eq!(saved.messages[0].ref_label().as_deref(), Some("#1"));
    assert_eq!(saved.messages[0].kind, "message");
    assert_eq!(saved.messages[1].kind, "decision");
    assert_eq!(saved.messages[1].refs, ["#1"]);
    for msg in &saved.messages[2..4] {
        assert_eq!(msg.kind, "result");
        assert_eq!(msg.refs, ["#2"]);
    }
    assert_eq!(saved.messages[4].kind, "result");
    assert_eq!(saved.messages[4].refs, ["#4"]);
    let run = saved.hive.unwrap();
    assert_eq!(
        run.steps[0].reply_id.as_deref(),
        Some(saved.messages[1].id.as_str())
    );
    assert_eq!(run.status, "completed");
    assert_eq!(run.turn, 2);
    assert_eq!(run.summary.as_deref(), Some("已完成审查并列出 2 条单测"));
    assert_eq!(
        run.steps.iter().filter(|s| s.kind == "delegate").count(),
        2
    );
    assert!(run
        .steps
        .iter()
        .filter(|s| s.kind == "delegate")
        .all(|s| s.status == "done" && s.parent_id.is_some() && s.duration_ms.is_some()));
    assert!(run.steps.iter().any(|s| s.kind == "complete" && s.status == "done"));
}

#[tokio::test]
async fn handoff_switches_active_agent_and_enforces_limit() {
    let cfg = HubConfig::default();
    let mut room = make_auto_room(
        "hive-ho-1".into(),
        "安全评估",
        "D:/repo".into(),
        "codex",
        None,
        None,
        6,
        2,
        None,
        None,
        None,
        "auto".into(),
        &[],
    )
    .unwrap();
    room.hive.as_mut().unwrap().max_handoffs = 1;
    let (state, mut rx) = make_state(cfg, Some(room));
    let ctrl = RunControl::new();
    register_control("hive-ho-1", ctrl.clone()).await;

    let mock = async {
        // Turn 1: codex hands off to claude
        let (a1, _) = respond(
            rx.recv().await.unwrap(),
            "```swarm-action\n{\"action\":\"handoff\",\"target_agent\":\"claude\",\"role\":\"安全审计\",\"reason\":\"专长匹配\",\"context\":\"关注鉴权逻辑\",\"thinking\":\"high\"}\n```",
            true,
        );
        assert!(is_agent_argv(&a1, "codex"));

        // Turn 2: claude tries to hand off again -> rejected by max_handoffs=1
        let req2 = rx.recv().await.unwrap();
        let (a2, p2) = respond(
            req2,
            "```swarm-action\n{\"action\":\"handoff\",\"target_agent\":\"pi\",\"role\":\"二次移交\",\"reason\":\"测试上限\",\"context\":\"\"}\n```",
            true,
        );
        assert!(is_agent_argv(&a2, "claude"));
        assert!(a2.iter().any(|x| x == "--effort"));
        assert!(p2.contains("关注鉴权逻辑"));

        // Turn 3: claude sees limit error and completes
        let (a3, p3) = respond(
            rx.recv().await.unwrap(),
            "```swarm-action\n{\"action\":\"complete\",\"summary\":\"审计完成\"}\n```",
            true,
        );
        assert!(is_agent_argv(&a3, "claude"));
        assert!(p3.contains("移交次数上限"));
    };

    let (res, _) = tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(
            run_auto_loop(&state, "hive-ho-1".into(), ctrl, vec![], None),
            mock
        )
    })
    .await
    .unwrap();
    res.unwrap();

    let saved = read_room_and_cleanup(&state);
    let run = saved.hive.unwrap();
    assert_eq!(run.status, "completed");
    assert_eq!(run.active_agent.as_deref(), Some("claude"));
    assert_eq!(run.handoff_count, 1);
    assert_eq!(run.handoff_chain, vec!["codex", "claude"]);
    let handoffs: Vec<_> = run.steps.iter().filter(|s| s.kind == "handoff").collect();
    assert_eq!(handoffs.len(), 2);
    assert_eq!(handoffs[0].status, "done");
    assert_eq!(handoffs[1].status, "error");
}

#[tokio::test]
async fn disabled_plugin_delegate_returns_error_for_replan() {
    let mut cfg = HubConfig::default();
    cfg.plugins.set_agent_plugin_enabled("claude", false);
    let room = make_auto_room(
        "hive-dis-1".into(),
        "检查脚本",
        "D:/repo".into(),
        "codex",
        None,
        None,
        6,
        2,
        None,
        None,
        None,
        "auto".into(),
        &[],
    )
    .unwrap();
    let (state, mut rx) = make_state(cfg, Some(room));
    let ctrl = RunControl::new();
    register_control("hive-dis-1", ctrl.clone()).await;

    let mock = async {
        // Turn 1: tries disabled claude
        let (_, p1) = respond(
            rx.recv().await.unwrap(),
            "```swarm-action\n{\"action\":\"delegate\",\"plan\":\"先让 claude 审查\",\"tasks\":[{\"id\":\"t1\",\"agent\":\"claude\",\"role\":\"审查\",\"task\":\"看代码\"}]}\n```",
            true,
        );
        assert!(!p1.contains("- `claude`"));

        // Turn 2: observes disabled plugin error, replans to pi
        let (_, p2) = respond(
            rx.recv().await.unwrap(),
            "```swarm-action\n{\"action\":\"delegate\",\"plan\":\"改派 pi\",\"tasks\":[{\"id\":\"t2\",\"agent\":\"pi\",\"role\":\"审查\",\"task\":\"看代码\"}]}\n```",
            true,
        );
        assert!(p2.contains("agent-claude") && p2.contains("已停用"));

        let (pa, _) = respond(rx.recv().await.unwrap(), "pi 检查通过", true);
        assert!(is_agent_argv(&pa, "pi"));

        // Turn 3: completes
        let (_, p3) = respond(
            rx.recv().await.unwrap(),
            "```swarm-action\n{\"action\":\"complete\",\"summary\":\"已改派 pi 完成\"}\n```",
            true,
        );
        assert!(p3.contains("pi 检查通过"));
    };

    let (res, _) = tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(
            run_auto_loop(&state, "hive-dis-1".into(), ctrl, vec![], None),
            mock
        )
    })
    .await
    .unwrap();
    res.unwrap();

    let saved = read_room_and_cleanup(&state);
    let run = saved.hive.unwrap();
    assert_eq!(run.status, "completed");
    let delegates: Vec<_> = run.steps.iter().filter(|s| s.kind == "delegate").collect();
    assert_eq!(delegates.len(), 2);
    assert_eq!(delegates[0].status, "error");
    assert!(delegates[0].error.as_deref().unwrap().contains("agent-claude"));
    assert_eq!(delegates[1].status, "done");
}

#[tokio::test]
async fn max_turns_guard_auto_converges() {
    let cfg = HubConfig::default();
    let room = make_auto_room(
        "hive-max-1".into(),
        "持续探索",
        "D:/repo".into(),
        "codex",
        None,
        None,
        2,
        2,
        None,
        None,
        None,
        "auto".into(),
        &[],
    )
    .unwrap();
    let (state, mut rx) = make_state(cfg, Some(room));
    let ctrl = RunControl::new();
    register_control("hive-max-1", ctrl.clone()).await;

    let mock = async {
        for round in 1..=2 {
            respond(
                rx.recv().await.unwrap(),
                &format!(
                    "```swarm-action\n{{\"action\":\"delegate\",\"plan\":\"轮 {round}\",\"tasks\":[{{\"id\":\"t{round}\",\"agent\":\"pi\",\"role\":\"探索\",\"task\":\"继续\"}}]}}\n```"
                ),
                true,
            );
            respond(rx.recv().await.unwrap(), &format!("产出 {round}"), true);
        }
    };

    let (res, _) = tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(
            run_auto_loop(&state, "hive-max-1".into(), ctrl, vec![], None),
            mock
        )
    })
    .await
    .unwrap();
    res.unwrap();
    assert!(rx.try_recv().is_err());

    let saved = read_room_and_cleanup(&state);
    let run = saved.hive.unwrap();
    assert_eq!(run.status, "completed");
    assert_eq!(run.turn, 2);
    assert!(run.summary.as_deref().unwrap().contains("最大轮次上限"));
    assert!(run
        .steps
        .iter()
        .any(|s| s.kind == "complete" && s.title.as_deref().unwrap().contains("自动收束")));
}

#[tokio::test]
async fn pause_note_steer_resume_and_cancel_interventions() {
    let cfg = HubConfig::default();
    let room = make_auto_room(
        "hive-int-1".into(),
        "交互测试",
        "D:/repo".into(),
        "codex",
        None,
        None,
        5,
        2,
        None,
        None,
        None,
        "auto".into(),
        &[],
    )
    .unwrap();
    let (state, mut rx) = make_state(cfg, Some(room));
    let ctrl = RunControl::new();
    register_control("hive-int-1", ctrl.clone()).await;

    let loop_state = &state;
    let loop_ctrl = ctrl.clone();
    let driver = async {
        // Turn 1: respond with delegate, while pausing before turn 2
        let req1 = rx.recv().await.unwrap();
        let (paused_room, _) =
            apply_intervention(loop_state, "hive-int-1", None, "", Some("pause"))
                .await
                .unwrap();
        assert!(paused_room.hive.as_ref().unwrap().paused);
        respond(
            req1,
            "```swarm-action\n{\"action\":\"delegate\",\"plan\":\"先执行\",\"tasks\":[{\"id\":\"t1\",\"agent\":\"pi\",\"role\":\"执行\",\"task\":\"跑一步\"}]}\n```",
            true,
        );
        respond(rx.recv().await.unwrap(), "一步完成", true);

        // Note should NOT wake up the paused loop
        apply_intervention(loop_state, "hive-int-1", None, "只是备忘", Some("note"))
            .await
            .unwrap();
        assert!(
            tokio::time::timeout(Duration::from_millis(80), rx.recv())
                .await
                .is_err()
        );

        // Steer wakes up the paused loop and injects guidance into Turn 2
        let (steered, _) =
            apply_intervention(loop_state, "hive-int-1", None, "请优先关注性能", Some("steer"))
                .await
                .unwrap();
        assert!(!steered.hive.as_ref().unwrap().paused);

        let req2 = tokio::time::timeout(Duration::from_secs(2), rx.recv())
            .await
            .unwrap()
            .unwrap();
        let prompt2 = req2.0["argv"].as_array().unwrap().last().unwrap().as_str().unwrap();
        assert!(prompt2.contains("请优先关注性能"));
        assert!(!prompt2.contains("只是备忘"));

        // Cancel while turn 2 is in flight
        let (cancelled, _) =
            apply_intervention(loop_state, "hive-int-1", None, "", Some("cancel"))
                .await
                .unwrap();
        assert_eq!(cancelled.hive.as_ref().unwrap().status, "cancelled");
        // Late reply after cancel must not trigger another turn
        respond(req2, "```swarm-action\n{\"action\":\"delegate\",\"plan\":\"x\",\"tasks\":[{\"id\":\"t2\",\"agent\":\"pi\",\"role\":\"x\",\"task\":\"y\"}]}\n```", true);
    };

    let (res, _) = tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(
            run_auto_loop(loop_state, "hive-int-1".into(), loop_ctrl, vec![], None),
            driver
        )
    })
    .await
    .unwrap();
    res.unwrap();
    assert!(rx.try_recv().is_err());

    let saved = read_room_and_cleanup(&state);
    assert!(!busy(&saved));
    let run = saved.hive.unwrap();
    assert_eq!(run.status, "cancelled");
    assert!(!run.paused);
}

#[tokio::test]
async fn legacy_guard_and_backward_compat_deserialization() {
    let legacy: HiveRun =
        serde_json::from_str(r#"{"mode":"review","steps":[{"agent":"codex","kind":"execute","status":"working"}]}"#)
            .unwrap();
    let mut room = GalaxiaRoom {
        hive: Some(legacy),
        ..Default::default()
    };
    assert!(require_regular(&room).is_err());
    assert!(require_regular(&serde_json::from_str::<GalaxiaRoom>("{}").unwrap()).is_ok());
    assert!(busy(&room));
    interrupt(&mut room);
    assert!(!busy(&room));
    assert_eq!(room.hive.as_ref().unwrap().status, "failed");
    assert_eq!(room.hive.as_ref().unwrap().steps[0].status, "interrupted");
    assert_eq!(room.hive.as_ref().unwrap().dispersion_mode, "confirm");
}

#[tokio::test]
async fn dispersion_confirm_mode_supports_reject_and_edited_confirm() {
    let cfg = HubConfig::default();
    let room = make_auto_room(
        "hive-disp-1".into(),
        "重构模块",
        "D:/repo".into(),
        "codex",
        None,
        None,
        4,
        2,
        None,
        None,
        None,
        "confirm".into(),
        &[],
    )
    .unwrap();
    let (state, mut rx) = make_state(cfg, Some(room));
    let ctrl = RunControl::new();
    register_control("hive-disp-1", ctrl.clone()).await;

    let state_ref = &state;
    let ctrl_ref = ctrl.clone();
    let driver = async move {
        // Turn 1: Manager proposes delegate -> pauses in awaiting_confirm
        let req1 = rx.recv().await.unwrap();
        respond(
            req1,
            "```swarm-action\n{\"action\":\"delegate\",\"plan\":\"初版色散\",\"tasks\":[{\"id\":\"t1\",\"agent\":\"claude\",\"role\":\"分析\",\"task\":\"分析旧结构\",\"files_boundary\":[\"src/a.rs\"]}]}\n```",
            true,
        );

        // Wait until awaiting_confirm
        for _ in 0..100 {
            let st = state_ref.stella_state.read().await;
            let h = st
                .swarm_rooms
                .iter()
                .find(|r| r.id == "hive-disp-1")
                .and_then(|r| r.hive.as_ref())
                .unwrap();
            if h.status == "awaiting_confirm" {
                assert!(h.paused);
                assert_eq!(h.pending_dispersion.as_ref().unwrap().tasks.len(), 1);
                break;
            }
            drop(st);
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let (project, first) = {
            let st = state_ref.stella_state.read().await;
            let room = &st.swarm_rooms[0];
            let pending = room.hive.as_ref().unwrap().pending_dispersion.as_ref().unwrap();
            (room.project_dir.clone(), pending.id.clone())
        };
        assert!(!first.is_empty());
        assert!(apply_intervention(state_ref, "hive-disp-1", None, "", Some("resume")).await.is_err());
        let (mut waiting, _) = apply_intervention(
            state_ref, "hive-disp-1", None, "项目不变", Some("steer"),
        ).await.unwrap();
        assert!(busy(&waiting));
        assert_eq!(waiting.hive.as_ref().unwrap().status, "awaiting_confirm");
        interrupt(&mut waiting);
        assert!(!busy(&waiting));
        assert!(waiting.hive.as_ref().unwrap().pending_dispersion.is_none());
        assert_eq!(waiting.hive.as_ref().unwrap().status, "failed");
        reject_dispersion_inner(state_ref, "hive-disp-1", &project, &first, Some("请改派 pi".into()))
            .await
            .unwrap();

        // Turn 2: Manager re-plans -> awaiting_confirm again
        let req2 = rx.recv().await.unwrap();
        respond(
            req2,
            "```swarm-action\n{\"action\":\"delegate\",\"plan\":\"二版色散\",\"tasks\":[{\"id\":\"t2\",\"agent\":\"pi\",\"role\":\"实现\",\"task\":\"原任务\",\"files_boundary\":[\"src/b.rs\"]}]}\n```",
            true,
        );
        for _ in 0..100 {
            let st = state_ref.stella_state.read().await;
            let h = st
                .swarm_rooms
                .iter()
                .find(|r| r.id == "hive-disp-1")
                .and_then(|r| r.hive.as_ref())
                .unwrap();
            if h.status == "awaiting_confirm" {
                break;
            }
            drop(st);
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let second = {
            let st = state_ref.stella_state.read().await;
            let run = st.swarm_rooms[0].hive.as_ref().unwrap();
            run.pending_dispersion.as_ref().unwrap().id.clone()
        };
        assert_ne!(first, second);
        // Old clicks, a different project or an invalid edit must leave the new plan intact.
        assert!(reject_dispersion_inner(state_ref, "hive-disp-1", &project, &first, None).await.is_err());
        for (cwd, id, tasks) in [
            (project.as_str(), first.as_str(), None),
            ("another-project", second.as_str(), None),
            (&project, &second, Some(vec![json!({"id":"t1"})])),
            (&project, &second, Some(vec![json!({"id":"t2"}),json!({"id":"t2"})])),
            (&project, &second, Some(vec![json!({"id":"t2","files_boundary":[42]})])),
        ] {
            assert!(confirm_dispersion_inner(state_ref, "hive-disp-1", cwd, id, tasks).await.is_err());
        }
        confirm_dispersion_inner(
            state_ref,
            "hive-disp-1",
            &project,
            &second,
            Some(vec![json!({"id":"t2","role":"精简实现","task":"调整后任务","files_boundary":["src/new.rs"]})]),
        )
        .await
        .unwrap();
        assert!(confirm_dispersion_inner(state_ref, "hive-disp-1", &project, &second, None).await.is_err());

        let req_w = rx.recv().await.unwrap();
        let worker_prompt = req_w.0["argv"].as_array().unwrap().last().unwrap().as_str().unwrap();
        assert!(worker_prompt.contains("src/new.rs") && !worker_prompt.contains("src/b.rs"));
        respond(req_w, "Pi 完成调整后任务", true);

        // Turn 3: Manager completes
        let req3 = rx.recv().await.unwrap();
        respond(
            req3,
            "```swarm-action\n{\"action\":\"complete\",\"summary\":\"色散确认流程完成\"}\n```",
            true,
        );
    };

    let (res, _) = tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(
            run_auto_loop(&state, "hive-disp-1".into(), ctrl_ref, vec![], None),
            driver
        )
    })
    .await
    .unwrap();
    res.unwrap();

    let saved = read_room_and_cleanup(&state);
    let run = saved.hive.unwrap();
    assert_eq!(run.status, "completed");
    assert!(run.pending_dispersion.is_none());
    assert_eq!(run.summary.as_deref(), Some("色散确认流程完成"));
    assert!(run
        .steps
        .iter()
        .any(|s| s.kind == "delegate" && s.status == "done" && s.role.as_deref() == Some("精简实现")));
}

async fn exercise_isolated_dispersion(case: &str) {
    let room_id = format!("test-isolation-{case}");
    let room = make_auto_room(
        room_id.clone(),
        "独立实现和共享复核",
        "D:/repo".into(),
        "codex",
        None,
        None,
        2,
        1,
        Some("source-session".into()),
        None,
        None,
        "confirm".into(),
        &[],
    )
    .unwrap();
    let (state, mut rx) = make_state(HubConfig::default(), Some(room));
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("source checkout");
    fs::create_dir(&root).unwrap();
    let project = root.to_str().unwrap().to_owned();
    state.stella_state.write().await.swarm_rooms[0].project_dir = project.clone();
    let git = |path: &Path, args: &[&str]| -> String {
        let out = std::process::Command::new("git")
            .current_dir(path)
            .args([
                "-c",
                "user.name=fixture",
                "-c",
                "user.email=test@example.invalid",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    };
    git(&root, &["init", "-b", "main"]);
    fs::write(root.join("source.txt"), "baseline").unwrap();
    git(&root, &["add", "source.txt"]);
    git(&root, &["commit", "-m", "seed"]);
    fs::write(root.join("source.txt"), "local edit").unwrap();
    let head = git(&root, &["rev-parse", "HEAD"]);
    let ctrl = RunControl::new();
    register_control(&room_id, ctrl.clone()).await;
    let driver = async {
        respond(
            rx.recv().await.unwrap(),
            r#"{ "action":"delegate", "plan":"实施与检查", "tasks":[
              {"id":"write", "agent":"codex", "task":"更新", "files_boundary":["source.txt"]},
              {"id":"inspect", "agent":"codex", "task":"复核", "isolate":true, "worktree":{"path":"/not-trusted"}}
            ]}"#,
            true,
        );
        let pending = loop {
            let room = state.stella_state.read().await.swarm_rooms[0].clone();
            if let Some(pd) = room.hive.unwrap().pending_dispersion {
                break pd;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        };
        let tree = pending.tasks[0].worktree.as_ref().unwrap();
        let target = Path::new(&tree.path);
        let other = pending.tasks[1].worktree.as_ref().unwrap();
        assert!(!target.exists() && !Path::new(&other.path).exists());
        assert_ne!(tree.path, other.path);
        assert_eq!(serde_json::to_value(&tree.base).unwrap()["head"], head);
        if case == "stale" {
            git(&root, &["commit", "--allow-empty", "-m", "moved"]);
        }
        let mut edited = vec![json!({"id":"write","isolate":true,"worktree":{"path":"ignored"}})];
        if case != "stale" {
            edited.push(json!({"id":"inspect"}));
        }
        confirm_dispersion_inner(&state, &room_id, &project, &pending.id, Some(edited))
            .await
            .unwrap();
        if case != "stale" {
            let mut worker = rx.recv().await.unwrap();
            assert_eq!(worker.0["cwd"], tree.path);
            assert_eq!(git(target, &["branch", "--show-current"]), tree.branch);
            assert_eq!(git(target, &["rev-parse", "HEAD"]), head);
            assert_eq!(
                fs::read_to_string(target.join("source.txt")).unwrap(),
                "baseline"
            );
            assert!(
                git(&root, &["worktree", "list", "--porcelain"]).contains("locked Astrism task ")
            );
            let disk: StellaState =
                serde_json::from_slice(&fs::read(&state.stella_state_path).unwrap()).unwrap();
            let step = disk.swarm_rooms[0]
                .hive
                .as_ref()
                .unwrap()
                .steps
                .iter()
                .find(|s| s.task_id.as_deref() == Some("write"))
                .unwrap();
            assert_eq!(step.worktree.as_ref(), Some(tree));
            assert_eq!(step.worktree_state.as_deref(), Some("ready"));
            assert_eq!(step.files_boundary, ["source.txt"]);
            fs::write(target.join("source.txt"), "worker change").unwrap();
            if case == "cancel" {
                apply_intervention(&state, &room_id, None, "", Some("cancel"))
                    .await
                    .unwrap();
                worker.1.closed().await;
                return;
            }
            let (_, prompt) = respond(worker, "isolated ok", true);
            assert!(prompt.contains(&tree.path) && prompt.contains("source.txt"));
            let shared = rx.recv().await.unwrap();
            assert_eq!(shared.0["cwd"], project);
            respond(shared, "shared ok", true);
        }
        let manager = rx.recv().await.unwrap();
        assert_eq!(manager.0["cwd"], project);
        let (_, prompt) = respond(manager, r#"{"action":"complete","summary":"已核对"}"#, true);
        if case == "stale" {
            assert!(prompt.contains("工作树准备失败"));
            assert!(!target.exists());
        } else {
            assert!(prompt.contains(&tree.path));
        }
        assert!(!Path::new(&other.path).exists());
    };
    let (result, _) = tokio::time::timeout(Duration::from_secs(20), async {
        tokio::join!(
            run_auto_loop(&state, room_id.clone(), ctrl, vec![], None),
            driver
        )
    })
    .await
    .unwrap();
    result.unwrap();
    assert!(rx.try_recv().is_err());
    let saved = read_room_and_cleanup(&state);
    let run = saved.hive.unwrap();
    assert_eq!(run.source_session.as_deref(), Some("source-session"));
    let step = run
        .steps
        .iter()
        .find(|s| s.task_id.as_deref() == Some("write"))
        .unwrap();
    assert_eq!(
        fs::read_to_string(root.join("source.txt")).unwrap(),
        "local edit"
    );
    if case == "stale" {
        assert_eq!(step.worktree_state.as_deref(), Some("setup_failed"));
        assert_eq!(step.status, "error");
    } else {
        let target = Path::new(&step.worktree.as_ref().unwrap().path);
        assert_eq!(step.worktree_state.as_deref(), Some("retained"));
        assert_eq!(
            fs::read_to_string(target.join("source.txt")).unwrap(),
            "worker change"
        );
        assert!(!git(&root, &["worktree", "list", "--porcelain"]).contains("locked Astrism task "));
        let other = run
            .steps
            .iter()
            .find(|s| s.task_id.as_deref() == Some("inspect"))
            .unwrap();
        assert!(other.worktree.is_none());
        if case == "cancel" {
            assert_eq!(run.status, "cancelled");
            assert_eq!(step.status, "skipped");
            assert_eq!(other.status, "skipped");
        } else {
            assert_eq!(step.status, "done");
            assert_eq!(other.status, "done");
        }
    }
}

#[tokio::test]
async fn isolated_worker_uses_real_checkout_and_leaves_other_tasks_shared() {
    exercise_isolated_dispersion("run").await;
}

#[tokio::test]
async fn isolated_worker_preserves_edits_and_stops_queue_on_cancel() {
    exercise_isolated_dispersion("cancel").await;
}

#[tokio::test]
async fn isolated_worker_never_falls_back_to_shared_when_base_changes() {
    exercise_isolated_dispersion("stale").await;
}
