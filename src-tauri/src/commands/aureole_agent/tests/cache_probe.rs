use super::*;
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
};

// Collect production requests with deterministic assistant history. Replay only
// synthetic data on loopback. No model-generated tool call is ever executed.
async fn capture_requests(edit: bool) -> Vec<Value> {
    capture_history(edit, None).await
}

async fn capture_history(edit: bool, covered: Option<usize>) -> Vec<Value> {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project");
    std::fs::create_dir(&project).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut cfg = HubConfig::default();
    cfg.plugins.magpie.magpie_url = format!("http://{}", listener.local_addr().unwrap());
    cfg.plugins.magpie.magpie_token.clear();
    let (state, _rx) = native_fixture(dir.path(), cfg);
    let session = AgentChatSession {
        id: format!("chat-cache-probe-{}", listener.local_addr().unwrap().port()),
        agent: "native".into(),
        cwd: project.to_string_lossy().into_owned(),
        ..Default::default()
    };
    let trace = TraceHandle::start(
        "chat",
        "native",
        "native",
        &session.cwd,
        &session.id,
        None,
        None,
        "fixture",
    );
    let model = "qwen4-35b-a3b-apex-i-compact";
    let count = if covered.is_some() { 16 } else { 10 };
    if let Some(n) = covered {
        let mut turns = Vec::new();
        for i in 0..16 {
            let question = format!("复核模块 {i} 的构建结果。");
            let log = format!(
                "模块 {i} 已通过。{}",
                "验证项目构建成功，没有新增错误。".repeat(49)
            );
            turns.push(turn("user", format!("u{i}"), vec![text_block(&question)]));
            turns.push(turn("assistant", format!("a{i}"), vec![text_block(&log)]));
        }
        save(&state.config_path, &session.id, &turns).unwrap();
        let mut saved =
            plugins::lumen::load_session_state(&state.config_path, &session.id, &session.cwd);
        saved.summary = "模块 0 至 15 构建均通过，下一步执行回归测试，保留打包前确认。".into();
        saved.summarized_turns = n;
        plugins::lumen::save_session_state(&state.config_path, &saved).unwrap();
    }
    let server = tokio::spawn(async move {
        let mut requests = Vec::new();
        for _ in 0..count {
            let (stream, _) = listener.accept().await.unwrap();
            let mut reader = BufReader::new(stream);
            let mut count = None;
            loop {
                let mut line = String::new();
                assert_ne!(reader.read_line(&mut line).await.unwrap(), 0);
                if line == "\r\n" {
                    break;
                }
                if let Some(n) = line.to_lowercase().strip_prefix("content-length:") {
                    count = Some(n.trim().parse::<usize>().unwrap());
                }
            }
            let mut body = vec![0; count.unwrap()];
            reader.read_exact(&mut body).await.unwrap();
            requests.push(serde_json::from_slice::<Value>(&body).unwrap());
            let body = json!({"choices":[{"message":{"content":"OK"},"finish_reason":"stop"}]})
                .to_string();
            reader.into_inner().write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",body.len(),body).as_bytes()).await.unwrap();
        }
        requests
    });
    for i in 0..count {
        if edit && matches!(i, 2 | 7) {
            let mut saved =
                plugins::lumen::load_session_state(&state.config_path, &session.id, &session.cwd);
            saved.summary = format!("MANUAL_EDIT_{i}");
            saved.manual_summary = true;
            plugins::lumen::save_session_state(&state.config_path, &saved).unwrap();
            let mut project = plugins::lumen::load_project_state(&state.config_path, &session.cwd);
            project.project_status.manual_summary = true;
            project.project_status.summary = format!("PROJECT_EDIT_{i}");
            plugins::lumen::save_project_state(&state.config_path, &project).unwrap();
        }
        if i == 5 && covered.is_none() {
            let mut turns = load(&state.config_path, &session.id).unwrap();
            turns.push(turn(
                "user",
                "large".into(),
                vec![text_block(&"x".repeat(100_000))],
            ));
            turns.push(turn("assistant", "ack".into(), vec![text_block("OK")]));
            save(&state.config_path, &session.id, &turns).unwrap();
        }
        let prompt = format!(
            "批次 {i}，以下为合成日志。{} 请仅回复 OK，不调用工具。",
            "完成检查，结果正常。".repeat(35)
        );
        let backend = Backend::test(state.clone(), Arc::new(tokio::sync::Mutex::new(Vec::new())));
        run_inner(
            None,
            &state,
            &session,
            &prompt,
            Some(model),
            Some("none"),
            None,
            &trace,
            backend,
        )
        .await
        .unwrap();
    }
    let turns = load(&state.config_path, &session.id).unwrap();
    assert!(
        covered.is_some()
            || turns
                .iter()
                .any(|t| t.id == "large" && t.blocks[0].text.as_ref().unwrap().len() == 100_000)
    );
    server.await.unwrap()
}

#[tokio::test]
async fn native_prefix_is_stable_between_actual_compactions() {
    let requests = capture_requests(true).await;
    for (i, r) in requests.iter().enumerate() {
        assert_eq!(r["stream_options"]["include_usage"], true);
        let messages = r["messages"].as_array().unwrap();
        let text = r["messages"].to_string();
        for marker in ["MANUAL_EDIT_", "PROJECT_EDIT_"] {
            assert_eq!(
                text.matches(&format!("{marker}2")).count(),
                usize::from(i >= 5)
            );
            assert!(!text.contains(&format!("{marker}7")));
        }
        assert_eq!(
            text.matches("<aureole_context_compacted>").count(),
            usize::from(i >= 5)
        );
        if i >= 5 {
            assert!(!text.contains("批次 0"));
            assert_eq!(text.matches("旧消息已压缩").count(), 1);
        }
        if i != 0 && i != 5 {
            assert_eq!(r["tools"], requests[i - 1]["tools"]);
            assert!(
                messages.starts_with(requests[i - 1]["messages"].as_array().unwrap()),
                "round {i}"
            );
        }
    }
}

#[tokio::test]
#[ignore = "requires local PolyStrata Qwen4 on port 8080"]
async fn qwen_cache_probe() {
    replay(capture_requests(false).await).await;
}

#[tokio::test]
async fn summary_coverage_only_changes_history_after_compaction() {
    let without = capture_history(false, Some(0)).await;
    let with = capture_history(false, Some(32)).await;
    let mut changed = false;
    for (a, b) in without.iter().zip(&with) {
        let old = a["messages"].to_string();
        let new = b["messages"].to_string();
        assert!(new.contains("打包前确认"));
        if new.contains("<aureole_context_compacted>") {
            assert!(old.contains("复核模块 15"));
            assert!(!new.contains("复核模块 15"));
            assert!(new.contains("批次 0"));
            changed = true;
        } else {
            assert!(new.contains("复核模块 15"));
        }
    }
    assert!(changed);
}

#[tokio::test]
#[ignore = "requires local PolyStrata Qwen4 on port 8080"]
async fn qwen_long_history_probe() {
    for covered in [0, 32] {
        println!("covered={covered}");
        replay(capture_history(false, Some(covered)).await).await;
    }
}

async fn replay(requests: Vec<Value>) {
    let http = reqwest::Client::builder()
        .no_proxy()
        .timeout(std::time::Duration::from_secs(240))
        .build()
        .unwrap();
    let mut prompt = 0;
    let mut cached = 0;
    let mut boundary = None;
    for (i, mut payload) in requests.into_iter().enumerate() {
        if boundary.is_none()
            && payload["messages"]
                .to_string()
                .contains("<aureole_context_compacted>")
        {
            boundary = Some(i);
            println!("compacted {i}");
        }
        payload["stream"] = json!(false);
        payload.as_object_mut().unwrap().remove("stream_options");
        payload["reasoning_effort"] = json!("none");
        payload["temperature"] = json!(0);
        payload["max_tokens"] = json!(8);
        let now = Instant::now();
        let res: Value = http
            .post("http://127.0.0.1:8080/v1/chat/completions")
            .json(&payload)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let u = &res["usage"];
        println!(
            "probe {i} {} {} {} {:?}",
            u["prompt_tokens"],
            u["prompt_tokens_details"]["cached_tokens"],
            now.elapsed().as_millis(),
            res["choices"][0]["message"]["content"]
        );
        assert!(
            u["prompt_tokens_details"]["cached_tokens"].is_number(),
            "{res}"
        );
        assert_eq!(
            res["choices"][0]["message"]["content"]
                .as_str()
                .unwrap()
                .trim(),
            "OK"
        );
        if i != 0 {
            prompt += u["prompt_tokens"].as_u64().unwrap();
            cached += u["prompt_tokens_details"]["cached_tokens"]
                .as_u64()
                .unwrap();
        }
    }
    assert!(boundary.is_some(), "fixture never reached compaction");
    println!(
        "warm {cached}/{prompt} = {:.2}%",
        100.0 * cached as f64 / prompt as f64
    );
}

#[tokio::test]
#[ignore = "requires local PolyStrata Qwen4 on port 8080"]
async fn qwen_stream_usage_and_recall() {
    let requests = capture_requests(true).await;
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = HubConfig::default();
    cfg.plugins.magpie.magpie_url = "http://127.0.0.1:8080".into();
    cfg.plugins.magpie.magpie_token.clear();
    let (state, _rx) = native_fixture(dir.path(), cfg);
    let trace = TraceHandle::start(
        "chat", "native", "native", "fixture", "chat-sse", None, None, "fixture",
    );
    for round in [5, 6, 7, 8, 9] {
        let payload = &requests[round];
        let mut messages = payload["messages"].as_array().unwrap().clone();
        if round == 9 {
            messages.last_mut().unwrap()["content"] = json!("当前 Lumen 快照中，已保存会话状态的摘要字段是哪一串英文和数字？仅输出该字段的原文，保留下划线，不调用工具。");
        }
        let sink = Sink {
            trace: &trace,
            round,
            app: None,
            sid: "chat-sse",
            round_id: round.to_string(),
            stream_assistant: true,
            terminal: false,
            actual_model: Default::default(),
            actual_thinking: Default::default(),
            estimated_request: AtomicUsize::new(0),
        };
        let response = tokio::time::timeout(
            std::time::Duration::from_secs(120),
            plugins::chat_with_tools(
                &state,
                payload["model"].as_str().unwrap(),
                Some("none"),
                messages,
                Some(payload["tools"].as_array().unwrap()),
                &sink,
            ),
        )
        .await
        .unwrap()
        .unwrap();
        context::check_response(&response, &trace).unwrap();
        println!(
            "SSE {round} {} {} {:?}",
            response.prompt_tokens.unwrap(),
            response.cached_tokens.unwrap(),
            response.content
        );
        assert!(response.tool_calls.is_empty());
        if round == 9 {
            assert!(response.content.contains("MANUAL_EDIT_2"));
        }
    }
}

#[tokio::test]
#[ignore = "requires local PolyStrata Qwen4 on port 8080"]
async fn qwen_live_tool_turns() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project");
    std::fs::create_dir(&project).unwrap();
    std::fs::write(project.join("sample.txt"), "build_label=ORBIT_4826").unwrap();
    let mut cfg = HubConfig::default();
    cfg.plugins.magpie.magpie_url = "http://127.0.0.1:8080".into();
    cfg.plugins.magpie.magpie_token.clear();
    cfg.plugins.agents.native.allowed_tools = "read_file".into();
    let (state, _rx) = native_fixture(dir.path(), cfg);
    let session = AgentChatSession {
        id: "chat-live-probe".into(),
        agent: "native".into(),
        cwd: project.to_string_lossy().into_owned(),
        ..Default::default()
    };
    let model = "qwen4-35b-a3b-apex-i-compact";
    let trace = TraceHandle::start(
        "chat",
        "native",
        "native",
        &session.cwd,
        &session.id,
        Some(model),
        Some("none"),
        "fixture",
    );
    for prompt in [
        "用 read_file 读取 sample.txt，只回复 build_label 的值。",
        "原样重复刚才的值，不再读文件。",
        "再原样重复一次，不调用工具。",
    ] {
        let backend = Backend::test(state.clone(), Arc::new(tokio::sync::Mutex::new(Vec::new())));
        let answer = tokio::time::timeout(
            std::time::Duration::from_secs(120),
            run_inner(
                None,
                &state,
                &session,
                prompt,
                Some(model),
                Some("none"),
                Some("readonly"),
                &trace,
                backend,
            ),
        )
        .await
        .unwrap()
        .unwrap();
        assert!(
            answer["reply"].as_str().unwrap().contains("ORBIT_4826"),
            "{answer}"
        );
    }
    let turns = load(&state.config_path, &session.id).unwrap();
    assert!(turns
        .iter()
        .flat_map(|t| &t.blocks)
        .any(|b| b.block_type == "tool_result"
            && b.tool_name.as_deref() == Some("read_file")
            && !b.is_error));
    let traces = crate::commands::agent_engine::agent_engine_list_traces()
        .await
        .unwrap();
    let usage: Vec<_> = traces
        .iter()
        .filter(|t| t.session_id == session.id)
        .flat_map(|t| &t.stages)
        .filter(|s| s.action == "输入用量")
        .collect();
    for u in &usage {
        println!("live {}", u.detail);
    }
    assert!(usage.len() >= 4 && usage.iter().all(|u| u.detail.contains("缓存命中 ")));
}
