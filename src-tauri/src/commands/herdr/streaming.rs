use super::*;

/// Convert a `pi`/`omp` print-mode argv (`-p --mode json ... [--] <prompt>`)
/// into an interactive RPC-mode argv (`--mode rpc ...`) that accepts JSONL
/// commands (`prompt`, `steer`, `get_state`) on stdin.
pub(super) fn rpc_turn_argv(strip_ddash: bool, mut argv: Vec<String>) -> Vec<String> {
    if !argv.is_empty() {
        argv.pop();
    }
    if strip_ddash && argv.last().map(String::as_str) == Some("--") {
        argv.pop();
    }
    let mut out = Vec::with_capacity(argv.len());
    let mut i = 0;
    while i < argv.len() {
        if argv[i] == "-p" || argv[i] == "--print" {
            i += 1;
            continue;
        }
        if argv[i] == "--mode" && i + 1 < argv.len() && argv[i + 1] == "json" {
            out.push("--mode".to_string());
            out.push("rpc".to_string());
            i += 2;
            continue;
        }
        out.push(argv[i].clone());
        i += 1;
    }
    out
}

async fn encode_rpc_images(images: &[PathBuf]) -> Result<Vec<Value>, String> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    let mut out = Vec::with_capacity(images.len());
    for path in images {
        let bytes = tokio::fs::read(path)
            .await
            .map_err(|e| format!("读取图片失败：{e}"))?;
        let mime = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            "image/png"
        } else if bytes.starts_with(b"\xff\xd8\xff") {
            "image/jpeg"
        } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
            "image/gif"
        } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
            "image/webp"
        } else {
            return Err("不支持的图片格式".into());
        };
        out.push(json!({
            "type": "image",
            "data": STANDARD.encode(bytes),
            "mimeType": mime,
        }));
    }
    Ok(out)
}

async fn write_rpc_line(
    stdin: &mut tokio::process::ChildStdin,
    payload: &Value,
) -> Result<(), String> {
    let mut bytes = serde_json::to_vec(payload).map_err(|e| format!("编码 RPC 请求失败：{e}"))?;
    bytes.push(b'\n');
    tokio::time::timeout(Duration::from_secs(15), async {
        stdin.write_all(&bytes).await?;
        stdin.flush().await
    })
    .await
    .map_err(|_| "写入代理 stdin 超时".to_string())?
    .map_err(|e| format!("写入代理 stdin 失败：{e}"))
}

/// Hidden console; the reply/meta is returned when the turn completes.
#[allow(clippy::too_many_arguments)]
pub(super) async fn streaming_agent_turn(
    app: &AppHandle,
    state: &AppState,
    session: &AgentChatSession,
    prompt: &str,
    model: Option<&str>,
    thinking: Option<&str>,
    images: &[PathBuf],
    plugin_cfg: &crate::plugins::agents::AgentPluginConfig,
    system_tools_prompt: Option<&str>,
    memory_prompt: Option<&str>,
    trace: &crate::commands::agent_engine::TraceHandle,
) -> Result<Value, String> {
    let adapter = crate::commands::agents::adapter_for(&session.agent);
    let package=crate::plugins::packages::adapters::find(state,&session.agent);
    let profile=package.as_ref().map(|r|&r.manifest["agent"]["runtime"]);
    let agent=package.as_ref().and_then(|r|r.manifest["agent"]["key"].as_str()).unwrap_or_else(||adapter.key());
    let configured_cli = plugin_cfg.cli_path.trim();
    let configured_cli = (!configured_cli.is_empty() && Path::new(configured_cli).is_file())
        .then_some(configured_cli);
    let pi_entry=if let Some(r)=&package{crate::plugins::packages::adapters::request(r,"agent.entry",json!({"cli":configured_cli})).await?}
      else{adapter.streaming_entry_script(configured_cli)?};
    let effective_prompt =
        crate::plugins::context_envelope::prepend_prompt_memory(prompt, memory_prompt);
    let static_sys = system_tools_prompt
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let mut argv=if let Some(r)=&package {
        crate::plugins::packages::adapters::request(r,"agent.turn",json!({"config":plugin_cfg,"system":static_sys,
          "entry":pi_entry,"extension":state.subagent_ext_path,"turn":{"agent_session_id":session.agent_session_id,"model":model,"thinking":thinking,
          "ephemeral":false,"prompt":effective_prompt}})).await?
    }else{crate::commands::agents::turn_argv_for_with_options(
        agent,
        &crate::commands::agents::TurnSpec {
            agent_session_id: session.agent_session_id.as_deref(),
            model,
            thinking,
            ephemeral: false,
            prompt: &effective_prompt,
        },
        pi_entry.as_deref(),
        Some(state.subagent_ext_path.as_path()),
        plugin_cfg,
        static_sys,
    )?};
    let use_rpc=profile.map_or_else(||adapter.uses_rpc_streaming(),|p|p["rpcStreaming"]==true);
    let rpc_images = if use_rpc && !images.is_empty() {
        encode_rpc_images(images).await?
    } else {
        Vec::new()
    };
    if use_rpc {
        argv = rpc_turn_argv(profile.map_or_else(||adapter.rpc_strip_double_dash(),|p|p["rpcStripDoubleDash"]==true), argv);
    } else {
        crate::commands::attachments::add_image_args(&mut argv, images)?;
    }
    let (executable, prefix_args) = if profile.map_or_else(||adapter.uses_entry_script(),|p|p["usesEntryScript"]==true) {
        if let Some(cli) = configured_cli {
            let cli_path = Path::new(cli);
            let is_js = cli_path.extension().is_some_and(|e| e.eq_ignore_ascii_case("js") || e.eq_ignore_ascii_case("mjs") || e.eq_ignore_ascii_case("cjs"));
            if is_js {
                (PathBuf::from(&argv[0]), Vec::new())
            } else {
                if argv.len() >= 2 && argv[0] == "node" { argv.remove(0); }
                (PathBuf::from(cli), Vec::new())
            }
        } else {
            (PathBuf::from(&argv[0]), Vec::new())
        }
    } else {
        if let Some(r)=&package {crate::plugins::packages::adapters::request(r,"agent.launch",json!({"cli":configured_cli,"program":argv.first().ok_or("Agent 缺少启动命令")?})).await?}else{adapter.resolve_launch_argv0(configured_cli, &argv[0])}
    };
    let mut cmd = Command::new(executable);
    cmd.args(&prefix_args);
    cmd.args(&argv[1..]);
    if let Some(mcp) = state.mcp.as_deref() {
        mcp.apply_env(&mut cmd, &session.id);
    }
    inject_widened_path(&mut cmd);
    if !session.cwd.trim().is_empty() {
        cmd.current_dir(session.cwd.trim());
    }
    cmd.stdin(if use_rpc {
        std::process::Stdio::piped()
    } else {
        std::process::Stdio::null()
    })
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    hide_console(&mut cmd);
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("启动 {agent} 失败: {e}"))?;
    let mut child_stdin = if use_rpc {
        let mut stdin = child.stdin.take().ok_or("无法写入代理输入")?;
        write_rpc_line(&mut stdin, &json!({"id": "state-1", "type": "get_state"})).await?;
        let mut prompt_cmd = json!({
            "id": "prompt-1",
            "type": "prompt",
            "message": prompt,
        });
        if !rpc_images.is_empty() {
            prompt_cmd["images"] = json!(rpc_images);
        }
        write_rpc_line(&mut stdin, &prompt_cmd).await?;
        Some(stdin)
    } else {
        None
    };
    let mut steering = use_rpc.then(|| crate::commands::run_control::listen_steer(&session.id));
    let mut pending_steer: Option<(String, crate::commands::run_control::Steer)> = None;
    let mut steer_seq: u64 = 0;
    let started = std::time::Instant::now();
    let sid = session.id.clone();
    let mut reply = String::new();
    let mut actual_model: Option<String> = None;
    let mut actual_thinking: Option<String> = None;
    let mut cost_usd: Option<f64> = None;
    let mut turn_usage = Value::Null;
    let mut context_window = None;
    let mut context_usage = Value::Null;
    let mut tools: Vec<Value> = Vec::new();
    let mut tokens_out: u64 = 0;
    let mut duration_ms: u64 = 0;
    let mut agent_session_id = session.agent_session_id.clone();
    let mut awaiting_session = agent_session_id.as_deref().is_none_or(|id| id.is_empty() || id.starts_with("hub-"));
    let mut last_progress = std::time::Instant::now() - Duration::from_secs(10);
    let mut last_tool_update = std::time::Instant::now() - Duration::from_secs(10);
    let mut thinking_text = String::new();
    let mut turn_error = None;
    let mut deltas = String::new();
    let mut tool_inputs = HashMap::new();
    let mut settled = false;
    let stderr = child.stderr.take().ok_or("无法读取错误输出")?;
    let stderr_task = tokio::spawn(async move {
        let mut lines = BufReader::new(stderr).lines();
        let mut tail = String::new();
        while let Ok(Some(line)) = lines.next_line().await {
            if !line.trim().is_empty() {
                tail = line.chars().take(400).collect();
            }
        }
        tail
    });
    if let Some(stdout) = child.stdout.take() {
        let mut lines = BufReader::new(stdout).lines();
        loop {
            let line = tokio::select! {
                res = tokio::time::timeout(Duration::from_secs(600), lines.next_line()) => {
                    match res
                        .map_err(|_| format!("{agent} 已有 10 分钟没有输出，已停止等待"))?
                        .map_err(|e| format!("读取 {agent} 输出失败。{e}"))?
                    {
                        Some(l) => l,
                        None => break,
                    }
                }
                Some(msg) = async {
                    match steering.as_mut() {
                        Some(rx) => rx.recv().await,
                        None => std::future::pending().await,
                    }
                }, if pending_steer.is_none() => {
                    if let Some(stdin) = child_stdin.as_mut() {
                        steer_seq += 1;
                        let req_id = format!("steer-{steer_seq}");
                        let cmd = json!({
                            "id": req_id,
                            "type": "steer",
                            "message": msg.text,
                        });
                        match write_rpc_line(stdin, &cmd).await {
                            Ok(()) => {
                                pending_steer = Some((req_id, msg));
                            }
                            Err(e) => {
                                let _ = msg.receipt.send(Err(e));
                            }
                        }
                    } else {
                        let _ = msg.receipt.send(Err("当前代理不支持插话".into()));
                    }
                    continue;
                }
            };
            let Ok(ev) = serde_json::from_str::<Value>(line.trim()) else {
                continue;
            };
            match ev["type"].as_str() {
                Some("response") => {
                    let resp_id = ev["id"].as_str().unwrap_or("");
                    if resp_id == "state-1" && ev["success"] == true {
                        // This is pre-prompt state. Only its capacity belongs to this turn.
                        context_window = ev["data"]["contextUsage"]["contextWindow"].as_u64()
                            .or_else(|| ev["data"]["model"]["contextWindow"].as_u64());
                        if !awaiting_session { continue; }
                        if let Some(id) = ev["data"]["sessionId"].as_str().filter(|id| !id.trim().is_empty()) {
                            awaiting_session = false;
                            if agent_session_id.as_deref() != Some(id) && sid.starts_with("chat-") {
                                bind_agent_session(app, session, id).await?;
                            }
                            agent_session_id = Some(id.to_string());
                        }
                    } else if resp_id == "prompt-1" {
                        if ev["success"] == false {
                            let msg = ev["error"].as_str().unwrap_or("提交消息失败");
                            turn_error = Some(msg.to_string());
                            break;
                        }
                        if ev["data"]["disposition"].as_str() == Some("handled")
                            || ev["data"]["agentInvoked"] == false
                        {
                            settled = true;
                            break;
                        }
                    } else if pending_steer
                        .as_ref()
                        .is_some_and(|(id, _)| id == resp_id)
                    {
                        let (_, msg) = pending_steer.take().unwrap();
                        if ev["success"] == true {
                            let _ = app.emit(
                                "herdr-log",
                                HerdrLogEvent {
                                    session_id: sid.clone(),
                                    seq: None,
                                    kind: "steer".to_string(),
                                    content: msg.text.clone(),
                                    timestamp_ms: now_ms(),
                                    raw: Some(json!({})),
                                },
                            );
                            let _ = msg.receipt.send(Ok(()));
                        } else {
                            let err = ev["error"]
                                .as_str()
                                .unwrap_or("代理拒绝了本次插话")
                                .to_string();
                            let _ = msg.receipt.send(Err(err));
                        }
                    }
                }
                Some("prompt_result") if ev["id"].as_str() == Some("prompt-1") => {
                    if ev["status"].as_str() == Some("error") && turn_error.is_none() {
                        if let Some(msg) = ev["error"]["message"].as_str() {
                            turn_error = Some(msg.to_string());
                        }
                    }
                    settled = true;
                    break;
                }
                Some("session") if awaiting_session => {
                    if let Some(id) = ev["id"].as_str().filter(|id| !id.trim().is_empty()) {
                        awaiting_session = false;
                        if agent_session_id.as_deref() != Some(id) && sid.starts_with("chat-") {
                            bind_agent_session(app, session, id).await?;
                        }
                        agent_session_id = Some(id.to_string());
                    }
                }
                Some("tool_execution_start") => {
                    let tool_name = ev["toolName"].as_str().unwrap_or("tool").to_string();
                    let call_id = ev["toolCallId"].as_str().unwrap_or("").to_string();
                    if let Err(err) = crate::agent_hooks::tool_with_args_checked(app, session, &tool_name, &ev["args"]).await {
                        turn_error = Some(err);
                        settled = true;
                        let _ = child.kill().await;
                        break;
                    }
                    tool_inputs.insert(call_id.clone(), ev["args"].clone());
                    let args_summary = summarize_tool_args(&tool_name, &ev["args"]);
                    let _ = app.emit(
                        "herdr-log",
                        HerdrLogEvent {
                            session_id: sid.clone(),
                            seq: None,
                            kind: "tool".to_string(),
                            content: args_summary.clone(),
                            timestamp_ms: now_ms(),
                            raw: Some(json!({
                                "toolCallId": call_id, "toolName": tool_name,
                                "args": ev["args"], "phase": "start",
                            })),
                        },
                    );
                    forward_delegate_event(app, &sid, &tool_name, &ev["args"], "start", None);
                }
                Some("tool_execution_update") => {
                    if last_tool_update.elapsed() >= Duration::from_millis(600) {
                        last_tool_update = std::time::Instant::now();
                        let tool_name = ev["toolName"].as_str().unwrap_or("tool").to_string();
                        let call_id = ev["toolCallId"].as_str().unwrap_or("").to_string();
                        let text = block_text(&ev["partialResult"]["content"]).chars().rev().take(400).collect::<Vec<_>>().into_iter().rev().collect::<String>();
                        let _ = app.emit(
                            "herdr-log",
                            HerdrLogEvent {
                                session_id: sid.clone(),
                                seq: None,
                                kind: "tool".to_string(),
                                content: text.clone(),
                                timestamp_ms: now_ms(),
                                raw: Some(json!({
                                    "toolCallId": call_id, "toolName": tool_name,
                                    "phase": "update", "text": text,
                                })),
                            },
                        );
                        forward_delegate_event(app, &sid, &tool_name, &ev["args"], "update", Some(&text));
                    }
                }
                Some("tool_execution_end") => {
                    let tool_name = ev["toolName"].as_str().unwrap_or("tool").to_string();
                    let call_id = ev["toolCallId"].as_str().unwrap_or("").to_string();
                    let result_text = block_text(&ev["result"]["content"]);
                    let result_diff = ev["result"]["details"]["diff"]
                        .as_str()
                        .or_else(|| ev["result"]["diff"].as_str())
                        .or_else(|| ev["diff"].as_str())
                        .map(|s| s.chars().take(24000).collect::<String>());
                    let duration = ev["durationMs"].as_u64().unwrap_or(0);
                    let is_err = ev["isError"].as_bool().unwrap_or(false);
                    let input_val = tool_inputs.remove(&call_id).unwrap_or_else(|| ev["args"].clone());
                    tools.push(json!({
                        "name": tool_name,
                        "input": input_val,
                        "output": result_text.clone(),
                        "diff": result_diff,
                        "is_error": is_err,
                        "duration_ms": duration,
                    }));
                    let _ = app.emit(
                        "herdr-log",
                        HerdrLogEvent {
                            session_id: sid.clone(),
                            seq: None,
                            kind: "tool".to_string(),
                            content: result_text.clone(),
                            timestamp_ms: now_ms(),
                            raw: Some(json!({
                                "toolCallId": call_id, "toolName": tool_name,
                                "phase": "end", "args": input_val, "isError": is_err, "durationMs": duration,
                                "diff": result_diff,
                                "text": result_text.chars().take(2000).collect::<String>(),
                            })),
                        },
                    );
                    forward_delegate_event(app, &sid, &tool_name, &ev["args"], "end", Some(&result_text));
                }
                Some("message_start") if ev["message"]["role"] == "assistant" => {
                    deltas.clear();
                }
                Some("message_update") => {
                    let usev = &ev["usage"];
                    let out_tok = usev["output"].as_u64().unwrap_or(0);
                    if out_tok > 0
                        && started.elapsed().as_millis() as u64 > 400
                        && last_progress.elapsed() >= Duration::from_millis(600)
                    {
                        last_progress = std::time::Instant::now();
                        tokens_out = out_tok;
                        let elapsed_s = started.elapsed().as_secs_f64().max(0.001);
                        let tps = out_tok as f64 / elapsed_s;
                        let _ = app.emit(
                            "herdr-log",
                            HerdrLogEvent {
                                session_id: sid.clone(),
                                seq: None,
                                kind: "progress".to_string(),
                                content: format!("{out_tok} tok · {tps:.1} tok/s"),
                                timestamp_ms: now_ms(),
                                raw: Some(json!({"tokens": out_tok, "tps": tps})),
                            },
                        );
                    }
                    let evt_type = ev["assistantMessageEvent"]["type"].as_str().unwrap_or("");
                    match evt_type {
                        "text_delta" => {
                            if let Some(delta) = ev["assistantMessageEvent"]["delta"].as_str() {
                                if !delta.is_empty() {
                                    deltas.push_str(delta);
                                    let _ = app.emit(
                                        "herdr-log",
                                        HerdrLogEvent {
                                            session_id: sid.clone(),
                                            seq: None,
                                            kind: "assistant".to_string(),
                                            content: delta.to_string(),
                                            timestamp_ms: now_ms(),
                                            raw: Some(json!({"delta": true})),
                                        },
                                    );
                                }
                            }
                        }
                        "thinking_delta" => {
                            if let Some(delta) = ev["assistantMessageEvent"]["delta"].as_str() {
                                if !delta.is_empty() {
                                    thinking_text.push_str(delta);
                                    let _ = app.emit(
                                        "herdr-log",
                                        HerdrLogEvent {
                                            session_id: sid.clone(),
                                            seq: None,
                                            kind: "thinking".to_string(),
                                            content: delta.to_string(),
                                            timestamp_ms: now_ms(),
                                            raw: Some(json!({"delta": true})),
                                        },
                                    );
                                }
                            }
                        }
                        _ => {}
                    }
                }
                Some("message_end") => {
                    let msg = &ev["message"];
                    if msg["role"].as_str() != Some("assistant") {
                        continue;
                    }
                    turn_error = match msg["stopReason"].as_str() {
                        Some("error" | "aborted") => Some(msg["errorMessage"].as_str()
                            .unwrap_or("模型请求失败或已中断").to_string()),
                        _ => None,
                    };
                    reply = msg["content"].as_array().into_iter().flatten().filter(|b|b["type"]=="text").filter_map(|b|b["text"].as_str()).collect::<Vec<_>>().join("\n");
                    if reply.is_empty() {
                        reply = std::mem::take(&mut deltas);
                    }
                    if !msg["model"].is_null() {
                        actual_model = msg["model"].as_str().map(str::to_string);
                    }
                    actual_thinking = msg["thinkingLevel"].as_str().map(str::to_string);
                    cost_usd = msg["usage"]["cost"]["total"].as_f64();
                    crate::plugins::gateway::external_usage::accumulate_pi_usage(&mut turn_usage, &msg["usage"]);
                    if turn_usage["last_input"].is_u64() {
                        context_usage = json!({
                            "input": turn_usage["last_input"], "window": context_window,
                            "model": actual_model, "source": "input",
                            "snapshot": msg["contextSnapshot"]
                        });
                    }
                    trace.observe_external(&json!({
                        "context_usage": context_usage, "turn_usage": turn_usage, "actual_model": actual_model
                    }));
                    tokens_out = msg["usage"]["output"].as_u64().unwrap_or(tokens_out);
                    duration_ms = msg["durationMs"].as_u64().unwrap_or(0);
                }
                Some("agent_settled") => {
                    settled = true;
                    break;
                }
                _ => {}
            }
        }
    }
    if let Some((_, msg)) = pending_steer.take() {
        let _ = msg.receipt.send(Err("这一轮已结束，插话未送达".into()));
    }
    // Close RPC stdin so pi/omp shuts down cleanly before we fall back to kill.
    drop(child_stdin);
    let status = if settled {
        match tokio::time::timeout(Duration::from_secs(2), child.wait()).await {
            Ok(res) => res.map_err(|e| e.to_string())?,
            Err(_) => {
                let _ = child.kill().await;
                tokio::time::timeout(Duration::from_secs(5), child.wait())
                    .await
                    .map_err(|_| format!("{agent} 未正常结束"))?
                    .map_err(|e| e.to_string())?
            }
        }
    } else {
        tokio::time::timeout(Duration::from_secs(10), child.wait())
            .await
            .map_err(|_| format!("{agent} 未正常结束"))?
            .map_err(|e| e.to_string())?
    };
    let stderr = tokio::time::timeout(Duration::from_secs(1), stderr_task).await
        .ok().and_then(Result::ok).unwrap_or_default();
    if let Some(error) = turn_error {
        return Err(format!("{agent} 请求失败。{}", error.chars().take(400).collect::<String>()));
    }
    if reply.trim().is_empty() || (!settled && !status.success()) {
        return Err(format!("{agent} 未完成回复。{}", if stderr.is_empty() {
            "请检查模型和连接，或稍后重试"
        } else { &stderr }));
    }
    let tok_per_sec = if duration_ms > 0 {
        tokens_out as f64 / (duration_ms as f64 / 1000.0)
    } else {
        0.0
    };
    Ok(json!({
        "reply": reply.trim(),
        "actual_model": actual_model,
        "actual_thinking": actual_thinking,
        "cost_usd": cost_usd,
        "turn_usage": turn_usage,
        "context_usage": context_usage,
        "tools": tools,
        "thinking_text": thinking_text,
        "agent_session_id": agent_session_id,
        "tokens_out": tokens_out,
        "duration_ms": duration_ms,
        "tok_per_sec": tok_per_sec,
        "mode": "json-stream",
    }))
}
