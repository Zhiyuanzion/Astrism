use super::*;

pub(super) fn build_agy_steer_prompt(
    previous_prompt: &str,
    steer_text: &str,
    has_bound_session: bool,
) -> String {
    let steer = steer_text.trim();
    if has_bound_session {
        steer.to_string()
    } else {
        format!(
            "{}\n\n[用户运行中插话补充/纠正]\n{}",
            previous_prompt.trim(),
            steer
        )
    }
}

fn is_safe_agy_cid(cid: &str) -> bool {
    !cid.is_empty()
        && cid.len() <= 128
        && cid
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn agy_transcript_paths(conversation_id: &str) -> Vec<PathBuf> {
    if !is_safe_agy_cid(conversation_id) {
        return Vec::new();
    }
    let logs = home_dir_path()
        .join(".gemini")
        .join("antigravity-cli")
        .join("brain")
        .join(conversation_id)
        .join(".system_generated")
        .join("logs");
    vec![
        logs.join("transcript_full.jsonl"),
        logs.join("transcript.jsonl"),
    ]
}

fn unwrap_agy_compact_value(val: &Value) -> Value {
    match val {
        Value::String(s) => {
            let t = s.trim();
            if (t.starts_with('"') && t.ends_with('"') && t.len() >= 2)
                || (t.starts_with('[') && t.ends_with(']'))
                || (t.starts_with('{') && t.ends_with('}'))
            {
                if let Ok(inner) = serde_json::from_str::<Value>(t) {
                    return unwrap_agy_compact_value(&inner);
                }
            }
            val.clone()
        }
        Value::Array(arr) => Value::Array(arr.iter().map(unwrap_agy_compact_value).collect()),
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(k, v)| (k.clone(), unwrap_agy_compact_value(v)))
                .collect(),
        ),
        _ => val.clone(),
    }
}

fn agy_arg_path(v: &Value) -> Option<&str> {
    v.get("Path")
        .or_else(|| v.get("path"))
        .or_else(|| v.get("file_path"))
        .or_else(|| v.get("TargetFile"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

pub(super) fn lookup_agy_transcript_tool_args_from_path(
    path: &Path,
    step_idx: i64,
    tool_name: &str,
    partial_args: &Value,
) -> Option<Value> {
    let raw = std::fs::read_to_string(path).ok()?;
    let target_path = agy_arg_path(partial_args).map(|p| p.replace('\\', "/").to_ascii_lowercase());
    let mut best: Option<(i64, bool, Value)> = None;

    for line in raw.lines() {
        let Ok(v) = serde_json::from_str::<Value>(line.trim()) else {
            continue;
        };
        if v["type"].as_str() != Some("PLANNER_RESPONSE") {
            continue;
        }
        let s_idx = v["step_index"].as_i64().unwrap_or(-1);
        if step_idx >= 0 && s_idx >= step_idx {
            continue;
        }
        let Some(calls) = v["tool_calls"].as_array() else {
            continue;
        };
        for call in calls {
            let name = call["name"].as_str().unwrap_or("");
            if !name.eq_ignore_ascii_case(tool_name) {
                continue;
            }
            let decoded = unwrap_agy_compact_value(&call["args"]);
            if !decoded.is_object() {
                continue;
            }
            let path_matches = match (&target_path, agy_arg_path(&decoded)) {
                (Some(want), Some(got)) => got.replace('\\', "/").to_ascii_lowercase() == *want,
                _ => false,
            };
            let take = match &best {
                None => true,
                Some((prev_idx, prev_match, _)) => {
                    s_idx > *prev_idx || (s_idx == *prev_idx && path_matches && !*prev_match)
                }
            };
            if take {
                best = Some((s_idx, path_matches, decoded));
            }
        }
    }

    best.map(|(_, _, found)| {
        if let (Some(base), Some(full)) = (partial_args.as_object(), found.as_object()) {
            let mut merged = base.clone();
            for (k, v) in full {
                merged.insert(k.clone(), v.clone());
            }
            Value::Object(merged)
        } else {
            found
        }
    })
}

fn enrich_agy_tool_args(
    conversation_id: Option<&str>,
    step_idx: i64,
    tool_name: &str,
    partial_args: Value,
) -> Value {
    let Some(cid) = conversation_id.map(str::trim).filter(|s| is_safe_agy_cid(s)) else {
        return partial_args;
    };
    for path in agy_transcript_paths(cid) {
        if !path.is_file() {
            continue;
        }
        if let Some(enriched) =
            lookup_agy_transcript_tool_args_from_path(&path, step_idx, tool_name, &partial_args)
        {
            return enriched;
        }
    }
    partial_args
}

// Both transcript files may contain the same step, and each flush revisits
// earlier lines. Index by step so a repeated read never adds tokens twice.
#[derive(Default)]
struct AgyUsage(std::collections::BTreeMap<i64, (u64, Option<u64>)>);

impl AgyUsage {
    fn observe(&mut self, step: i64, row: &Value) {
        if let Some(input) = row["input_tokens"].as_u64() {
            let read = row["cache_read_tokens"].as_u64();
            self.0.insert(step, (input.saturating_add(read.unwrap_or(0)), read));
        }
    }

    fn finish(&self, turn: &mut Value, model: Option<&str>) -> Value {
        let Some((_, (input, cached))) = self.0.last_key_value() else {
            return Value::Null;
        };
        let total = self.0.values().fold(0u64, |n, (input, _)| n.saturating_add(*input));
        let hits = self.0.values().try_fold(0u64, |n, (_, read)| read.map(|v| n.saturating_add(v)));
        turn["input"] = json!(total);
        turn["cached"] = json!(hits);
        json!({"input":input,"cached":cached,"source":"input","model":model})
    }
}

#[test]
fn agy_input_counts_each_step_once_and_keeps_the_latest_snapshot() {
    let mut usage = AgyUsage::default();
    let mut turn = json!({"output":845});
    usage.observe(4, &json!({"input_tokens":3280,"cache_read_tokens":34482}));
    usage.observe(2, &json!({"input_tokens":34481,"cache_read_tokens":0}));
    usage.observe(4, &json!({"input_tokens":3280,"cache_read_tokens":34482}));
    let snapshot = usage.finish(&mut turn, Some("fixture"));
    assert_eq!(snapshot["input"], 37762);
    assert_eq!(turn["input"], 72243);
    assert_eq!(turn["cached"], 34482);
    assert_eq!(turn["output"], 845);
}

fn read_agy_transcript_thinking_from_path(
    path: &Path,
    min_step_index_exclusive: i64,
    usage: &mut AgyUsage,
) -> Vec<(i64, String)> {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut rows: Vec<(i64, String)> = Vec::new();
    for line in raw.lines() {
        let Ok(v) = serde_json::from_str::<Value>(line.trim()) else {
            continue;
        };
        if v["type"].as_str() != Some("PLANNER_RESPONSE") {
            continue;
        }
        let step_idx = v["step_index"].as_i64().unwrap_or(-1);
        if step_idx <= min_step_index_exclusive {
            continue;
        }
        usage.observe(step_idx, &v);
        let Some(thinking) = v["thinking"]
            .as_str()
            .or_else(|| v["thought"].as_str())
            .or_else(|| v["thinking_summary"].as_str())
            .or_else(|| v["thought_summary"].as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        rows.push((step_idx, thinking.to_string()));
    }
    rows.sort_by_key(|(idx, _)| *idx);
    rows
}

fn read_agy_transcript_thinking(
    conversation_id: &str,
    min_step_index_exclusive: i64,
    usage: &mut AgyUsage,
) -> Vec<(i64, String)> {
    for path in agy_transcript_paths(conversation_id) {
        if !path.is_file() {
            continue;
        }
        let rows = read_agy_transcript_thinking_from_path(&path, min_step_index_exclusive, usage);
        if !rows.is_empty() {
            return rows;
        }
    }
    Vec::new()
}

fn agy_transcript_max_step_index(conversation_id: &str) -> i64 {
    let mut max_idx = -1i64;
    for path in agy_transcript_paths(conversation_id) {
        let Ok(raw) = std::fs::read_to_string(&path) else {
            continue;
        };
        for line in raw.lines() {
            let Ok(v) = serde_json::from_str::<Value>(line.trim()) else {
                continue;
            };
            if let Some(idx) = v["step_index"].as_i64() {
                max_idx = max_idx.max(idx);
            }
        }
        if max_idx >= 0 {
            break;
        }
    }
    max_idx
}

fn flush_agy_transcript_thinking(
    app: &AppHandle,
    sid: &str,
    conversation_id: Option<&str>,
    min_step_index_exclusive: i64,
    step_saw_thinking: &mut std::collections::HashSet<i64>,
    thinking_text: &mut String,
    usage: &mut AgyUsage,
) -> usize {
    let Some(cid) = conversation_id.map(str::trim).filter(|s| is_safe_agy_cid(s)) else {
        return 0;
    };
    let mut added = 0usize;
    for (step_idx, summary) in read_agy_transcript_thinking(cid, min_step_index_exclusive, usage) {
        if !step_saw_thinking.insert(step_idx) {
            continue;
        }
        if !thinking_text.is_empty() && !thinking_text.ends_with('\n') {
            thinking_text.push_str("\n\n");
        }
        thinking_text.push_str(&summary);
        let _ = app.emit(
            "herdr-log",
            HerdrLogEvent {
                session_id: sid.to_string(),
                seq: None,
                kind: "thinking".to_string(),
                content: summary,
                timestamp_ms: now_ms(),
                raw: Some(json!({
                    "complete": true,
                    "itemId": format!("agy-think-{step_idx}"),
                    "beforeText": true,
                })),
            },
        );
        added += 1;
    }
    added
}

/// Run an Antigravity (`agy`) turn as a direct child process in `stream-json` mode,
/// honoring plugin CLI override/extra args, MCP Bridge env injection, Iris,
/// and runtime steering (interrupting the active child and resuming seamlessly).
#[allow(clippy::too_many_arguments)]
pub(super) async fn streaming_agy_turn(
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
) -> Result<Value, String> {
    // `agy` uses `--print=<prompt>` and reads staged image/file paths from the
    // `[Panel附件:...]` receipt embedded in `prompt` rather than Pi/OMP `@path` args.
    let _ = images;
    let effective_prompt =
        crate::plugins::mirage::prepend_prompt_memory(prompt, memory_prompt);
    let configured_cli = plugin_cfg.cli_path.trim();
    let configured_cli = (!configured_cli.is_empty() && Path::new(configured_cli).is_file())
        .then_some(configured_cli);
    let executable = configured_cli
        .map(PathBuf::from)
        .or_else(|| find_agent_executable("antigravity").map(PathBuf::from))
        .unwrap_or_else(crate::commands::agents::agy::resolve_agy_binary);
    let mut steering = crate::commands::run_control::listen_steer(&session.id);
    let sid = session.id.clone();
    let mut current_prompt = effective_prompt;
    let mut thinking_text = String::new();
    let mut tools: Vec<Value> = Vec::new();
    let mut tokens_out: u64 = 0;
    let mut turn_usage = Value::Null;
    let mut duration_ms: u64 = 0;
    let mut agent_session_id = session.agent_session_id.clone();
    let mut awaiting_session = agent_session_id
        .as_deref()
        .is_none_or(|id| id.is_empty() || id.starts_with("hub-"));

    loop {
        let argv = crate::commands::agents::turn_argv_for_with_options(
            "agy",
            &crate::commands::agents::TurnSpec {
                agent_session_id: agent_session_id.as_deref(),
                model,
                thinking,
                ephemeral: false,
                prompt: &current_prompt,
            },
            None,
            None,
            plugin_cfg,
            system_tools_prompt,
        )?;
        let mut cmd = Command::new(&executable);
        cmd.args(&argv[1..]);
        if let Some(mcp) = state.mcp.as_deref() {
            mcp.apply_env(&mut cmd, &session.id);
        }
        inject_widened_path(&mut cmd);
        if !session.cwd.trim().is_empty() {
            cmd.current_dir(session.cwd.trim());
        }
        cmd.stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);
        hide_console(&mut cmd);
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("启动 agy 失败: {e}"))?;
        let started = std::time::Instant::now();
        let mut reply = String::new();
        let mut deltas = String::new();
        let mut active_tools: HashMap<i64, (String, Value)> = HashMap::new();
        let mut step_saw_thinking: std::collections::HashSet<i64> = std::collections::HashSet::new();
        let mut usage = AgyUsage::default();
        let mut turn_min_step_idx: i64 = agent_session_id
            .as_deref()
            .filter(|id| !id.is_empty() && !id.starts_with("hub-"))
            .map(agy_transcript_max_step_index)
            .unwrap_or(-1);
        let mut total_thinking_tokens: u64 = 0;
        let mut thinking_duration_secs: f64 = 0.0;
        let mut last_progress = std::time::Instant::now() - Duration::from_secs(10);
        let mut last_think_flush = std::time::Instant::now() - Duration::from_secs(10);
        let mut turn_error: Option<String> = None;
        let mut settled = false;
        let mut steered_next: Option<String> = None;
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
                    biased;
                    Some(msg) = steering.recv() => {
                        let has_bound = agent_session_id
                            .as_deref()
                            .is_some_and(|id| !id.is_empty() && !id.starts_with("hub-"));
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
                        steered_next = Some(build_agy_steer_prompt(&current_prompt, &msg.text, has_bound));
                        break;
                    }
                    res = tokio::time::timeout(Duration::from_secs(600), lines.next_line()) => {
                        match res
                            .map_err(|_| "agy 已有 10 分钟没有输出，已停止等待".to_string())?
                            .map_err(|e| format!("读取 agy 输出失败。{e}"))?
                        {
                            Some(l) => l,
                            None => break,
                        }
                    }
                };
                let Ok(ev) = serde_json::from_str::<Value>(line.trim()) else {
                    continue;
                };
            match ev["event"].as_str() {
                Some("init") if awaiting_session => {
                    if let Some(id) = ev["conversation_id"]
                        .as_str()
                        .filter(|id| !id.trim().is_empty())
                    {
                        awaiting_session = false;
                        if agent_session_id.as_deref() != Some(id) && sid.starts_with("chat-") {
                            bind_agent_session(app, session, id).await?;
                        }
                        agent_session_id = Some(id.to_string());
                    }
                }
                Some("step_update") => {
                    let su = &ev["step_update"];
                    let step_idx = su["step_index"].as_i64().unwrap_or(-1);
                    let step_type = su["step_type"].as_str().unwrap_or("");
                    let step_state = su["state"].as_str().unwrap_or("");
                    if step_type.eq_ignore_ascii_case("user_input") && step_idx >= 0 {
                        turn_min_step_idx = turn_min_step_idx.max(step_idx);
                    }
                    if awaiting_session {
                        if let Some(id) = su["conversation_id"]
                            .as_str()
                            .filter(|id| !id.trim().is_empty())
                        {
                            awaiting_session = false;
                            if agent_session_id.as_deref() != Some(id) && sid.starts_with("chat-") {
                                bind_agent_session(app, session, id).await?;
                            }
                            agent_session_id = Some(id.to_string());
                        }
                    }

                    // 1. Live tool call lifecycle (`step_type == "tool"`)
                    if step_type.eq_ignore_ascii_case("tool") {
                        flush_agy_transcript_thinking(
                            app,
                            &sid,
                            agent_session_id.as_deref(),
                            turn_min_step_idx,
                            &mut step_saw_thinking,
                            &mut thinking_text, &mut usage,
                        );
                        let tool_info = &su["tool_info"];
                        let tool_name = su["tool_name"]
                            .as_str()
                            .or_else(|| tool_info["name"].as_str())
                            .unwrap_or("tool")
                            .to_string();
                        let raw_args = tool_info
                            .get("parameters")
                            .or_else(|| tool_info.get("args"))
                            .or_else(|| tool_info.get("input"))
                            .cloned()
                            .unwrap_or(Value::Null);
                        let args = enrich_agy_tool_args(
                            agent_session_id.as_deref(),
                            step_idx,
                            &tool_name,
                            raw_args,
                        );
                        let call_id = format!("agy-step-{step_idx}");
                        let is_done = step_state.eq_ignore_ascii_case("DONE")
                            || step_state.eq_ignore_ascii_case("ERROR")
                            || step_state.eq_ignore_ascii_case("FAILED")
                            || step_state.eq_ignore_ascii_case("CANCELLED");

                        // If this is a todo/steps tool, also emit a live plan update.
                        if matches!(
                            tool_name.to_ascii_lowercase().as_str(),
                            "update_steps" | "update_plan" | "todo_write" | "todowrite" | "write_todos" | "set_todos"
                        ) {
                            let steps_val = args
                                .get("steps")
                                .or_else(|| args.get("plan"))
                                .or_else(|| args.get("todos"))
                                .or_else(|| args.get("tasks"))
                                .cloned();
                            if let Some(steps) = steps_val {
                                let _ = app.emit(
                                    "herdr-log",
                                    HerdrLogEvent {
                                        session_id: sid.clone(),
                                        seq: None,
                                        kind: "plan".to_string(),
                                        content: String::new(),
                                        timestamp_ms: now_ms(),
                                        raw: Some(json!({ "plan": steps })),
                                    },
                                );
                            }
                        }

                        if !active_tools.contains_key(&step_idx) {
                            if let Err(err) = crate::agent_hooks::tool_with_args_checked(app, session, &tool_name, &args).await {
                                turn_error = Some(err);
                                settled = true;
                                let _ = child.kill().await;
                                break;
                            }
                        }
                        if !is_done {
                            active_tools.insert(step_idx, (tool_name.clone(), args.clone()));
                            let _ = app.emit(
                                "herdr-log",
                                HerdrLogEvent {
                                    session_id: sid.clone(),
                                    seq: None,
                                    kind: "tool".to_string(),
                                    content: String::new(),
                                    timestamp_ms: now_ms(),
                                    raw: Some(json!({
                                        "phase": "start",
                                        "toolCallId": call_id,
                                        "toolName": tool_name,
                                        "args": args,
                                    })),
                                },
                            );
                        } else {
                            let prev = active_tools.remove(&step_idx);
                            let final_args = match (&args, prev) {
                                (Value::Object(cur), Some((_, Value::Object(old)))) => {
                                    let mut merged = old;
                                    for (k, v) in cur {
                                        merged.insert(k.clone(), v.clone());
                                    }
                                    Value::Object(merged)
                                }
                                (Value::Null, Some((_, old))) => old,
                                _ => args,
                            };
                            let is_error = step_state.eq_ignore_ascii_case("ERROR")
                                || step_state.eq_ignore_ascii_case("FAILED")
                                || tool_info["is_error"].as_bool().unwrap_or(false)
                                || tool_info["error"].as_str().is_some_and(|s| !s.trim().is_empty());
                            let output_str = tool_info["output"]
                                .as_str()
                                .or_else(|| tool_info["error"].as_str())
                                .or_else(|| su["error"].as_str())
                                .map(|s| s.chars().take(4000).collect::<String>())
                                .unwrap_or_default();
                            let tool_dur_ms = su["duration_seconds"]
                                .as_f64()
                                .map(|s| (s * 1000.0).round() as u64)
                                .unwrap_or(0);
                            let _ = app.emit(
                                "herdr-log",
                                HerdrLogEvent {
                                    session_id: sid.clone(),
                                    seq: None,
                                    kind: "tool".to_string(),
                                    content: output_str.clone(),
                                    timestamp_ms: now_ms(),
                                    raw: Some(json!({
                                        "phase": "end",
                                        "toolCallId": call_id,
                                        "toolName": tool_name,
                                        "args": final_args,
                                        "durationMs": tool_dur_ms,
                                        "isError": is_error,
                                    })),
                                },
                            );
                            tools.push(json!({
                                "toolCallId": call_id,
                                "toolName": tool_name,
                                "args": final_args,
                                "text": output_str,
                                "durationMs": tool_dur_ms,
                                "is_error": is_error,
                                "phase": "end",
                            }));
                        }
                    }

                    // 2. Live text & thinking deltas / summaries
                    if let Some(delta) = su["text_delta"].as_str().filter(|s| !s.is_empty()) {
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
                    let explicit_thinking = su["thinking_delta"]
                        .as_str()
                        .or_else(|| su["thinking"].as_str())
                        .or_else(|| su["thought"].as_str())
                        .or_else(|| su["thinking_summary"].as_str())
                        .or_else(|| su["thought_summary"].as_str())
                        .filter(|s| !s.is_empty());
                    if let Some(delta) = explicit_thinking {
                        step_saw_thinking.insert(step_idx);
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
                    } else if step_state.eq_ignore_ascii_case("DONE") {
                        let think_tok = su["usage"]["thinking_tokens"].as_u64().unwrap_or(0);
                        if think_tok > 0 {
                            total_thinking_tokens = total_thinking_tokens.saturating_add(think_tok);
                            if let Some(dur_s) = su["duration_seconds"].as_f64() {
                                thinking_duration_secs += dur_s.max(0.0);
                            }
                        }
                        if step_type.eq_ignore_ascii_case("agent_response") {
                            last_think_flush = std::time::Instant::now();
                            flush_agy_transcript_thinking(
                                app,
                                &sid,
                                agent_session_id.as_deref(),
                                turn_min_step_idx,
                                &mut step_saw_thinking,
                                &mut thinking_text, &mut usage,
                            );
                        }
                    } else if step_type.eq_ignore_ascii_case("agent_response")
                        && last_think_flush.elapsed() >= Duration::from_millis(400)
                    {
                        last_think_flush = std::time::Instant::now();
                        flush_agy_transcript_thinking(
                            app,
                            &sid,
                            agent_session_id.as_deref(),
                            turn_min_step_idx,
                            &mut step_saw_thinking,
                            &mut thinking_text, &mut usage,
                        );
                    }
                    let out_tok = su["usage"]["output_tokens"].as_u64().unwrap_or(0);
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
                    if let Some(secs) = su["duration_seconds"].as_f64() {
                        duration_ms = (secs * 1000.0).round() as u64;
                    }
                }
                Some("result") => {
                    let res = &ev["result"];
                    if awaiting_session {
                        if let Some(id) = res["conversation_id"]
                            .as_str()
                            .filter(|id| !id.trim().is_empty())
                        {
                            if agent_session_id.as_deref() != Some(id) && sid.starts_with("chat-") {
                                bind_agent_session(app, session, id).await?;
                            }
                            agent_session_id = Some(id.to_string());
                        }
                    }
                    if let Some(resp) = res["response"].as_str() {
                        reply = resp.to_string();
                    }
                    if reply.is_empty() {
                        reply = std::mem::take(&mut deltas);
                    }
                    if let Some(secs) = res["duration_seconds"].as_f64() {
                        duration_ms = (secs * 1000.0).round() as u64;
                    }
                    tokens_out = res["usage"]["output_tokens"].as_u64().unwrap_or(tokens_out);
                    turn_usage = json!({"output": res["usage"]["output_tokens"]});
                    let res_think_tok = res["usage"]["thinking_tokens"].as_u64().unwrap_or(0);
                    if res_think_tok > total_thinking_tokens {
                        total_thinking_tokens = res_think_tok;
                    }
                    if let Some(secs) = res["duration_seconds"].as_f64() {
                        if thinking_duration_secs <= 0.0 {
                            thinking_duration_secs = secs.max(0.0);
                        }
                    }
                    flush_agy_transcript_thinking(
                        app,
                        &sid,
                        agent_session_id.as_deref(),
                        turn_min_step_idx,
                        &mut step_saw_thinking,
                        &mut thinking_text, &mut usage,
                    );
                    if let Some(status) = res["status"].as_str() {
                        if !status.eq_ignore_ascii_case("SUCCESS") {
                            let msg = res["error"]
                                .as_str()
                                .or_else(|| res["message"].as_str())
                                .unwrap_or(status);
                            turn_error = Some(msg.to_string());
                        }
                    }
                    settled = true;
                    break;
                }
                _ => {}
            }
            }
        }
        if let Some(next_prompt) = steered_next {
            let _ = child.kill().await;
            let _ = child.wait().await;
            stderr_task.abort();
            current_prompt = next_prompt;
            continue;
        }
        if reply.trim().is_empty() && !deltas.trim().is_empty() {
            reply = deltas;
        }
        let status = tokio::time::timeout(Duration::from_secs(10), child.wait())
            .await
            .map_err(|_| "agy 未正常结束".to_string())?
            .map_err(|e| e.to_string())?;
        // Flush any newly written PLANNER_RESPONSE thinking summaries from agy's
        // local transcript log after child exit (with brief retries if disk flush lags).
        if flush_agy_transcript_thinking(
            app,
            &sid,
            agent_session_id.as_deref(),
            turn_min_step_idx,
            &mut step_saw_thinking,
            &mut thinking_text, &mut usage,
        ) == 0
            && thinking_text.trim().is_empty()
            && total_thinking_tokens > 0
        {
            for _ in 0..3 {
                tokio::time::sleep(Duration::from_millis(45)).await;
                if flush_agy_transcript_thinking(
                    app,
                    &sid,
                    agent_session_id.as_deref(),
                    turn_min_step_idx,
                    &mut step_saw_thinking,
                    &mut thinking_text, &mut usage,
                ) > 0
                {
                    break;
                }
            }
        }
        if thinking_text.trim().is_empty() && total_thinking_tokens > 0 {
            let summary = if thinking_duration_secs >= 0.1 {
                format!("已思考 {thinking_duration_secs:.1}s · {total_thinking_tokens} thinking tokens")
            } else {
                format!("已思考 · {total_thinking_tokens} thinking tokens")
            };
            thinking_text.push_str(&summary);
            let _ = app.emit(
                "herdr-log",
                HerdrLogEvent {
                    session_id: sid.clone(),
                    seq: None,
                    kind: "thinking".to_string(),
                    content: summary,
                    timestamp_ms: now_ms(),
                    raw: Some(json!({
                        "complete": true,
                        "itemId": "agy-think-fallback",
                        "beforeText": true,
                    })),
                },
            );
        }
        let stderr = tokio::time::timeout(Duration::from_secs(1), stderr_task)
            .await
            .ok()
            .and_then(Result::ok)
            .unwrap_or_default();
        if let Some(error) = turn_error {
            return Err(format!(
                "agy 请求失败。{}",
                error.chars().take(400).collect::<String>()
            ));
        }
        if reply.trim().is_empty() || (!settled && !status.success()) {
            return Err(format!(
                "agy 未完成回复。{}",
                if stderr.is_empty() {
                    "请检查模型和连接，或稍后重试"
                } else {
                    &stderr
                }
            ));
        }
        let tok_per_sec = if duration_ms > 0 {
            tokens_out as f64 / (duration_ms as f64 / 1000.0)
        } else {
            0.0
        };
        let context_usage = usage.finish(&mut turn_usage, model);
        return Ok(json!({
            "reply": reply.trim(),
            "actual_model": model,
            "actual_thinking": Value::Null,
            "cost_usd": Value::Null,
            "turn_usage": turn_usage,
            "context_usage": context_usage,
            "tools": tools,
            "thinking_text": thinking_text,
            "agent_session_id": agent_session_id,
            "tokens_out": tokens_out,
            "duration_ms": duration_ms,
            "tok_per_sec": tok_per_sec,
            "mode": "json-stream",
        }));
    }
}
