use super::*;

pub(super) fn parse(text: &str) -> Parsed {
    let mut parsed = Parsed {
        turns: Vec::new(),
        session_id: None,
        model: None,
    };
    let mut subagent_start_ordinal: usize = 0;
    let mut response_item_ordinal: usize = 0;
    for line in text.lines() {
        let Ok(value) = serde_json::from_str::<Value>(line.trim()) else {
            continue;
        };
        let timestamp = value["timestamp"].as_str();
        match value["type"].as_str() {
            Some("session_meta") if parsed.session_id.is_none() => {
                let payload = &value["payload"];
                parsed.session_id = payload["id"]
                    .as_str()
                    .or_else(|| payload["session_id"].as_str())
                    .map(str::to_string);
                if let Some(start) = payload["subagent_history_start_ordinal"].as_u64() {
                    subagent_start_ordinal = start as usize;
                }
            }
            Some("turn_context") => {
                if let Some(model) = value["payload"]["model"].as_str() {
                    parsed.model = Some(model.to_string());
                }
            }
            Some("compacted") => {
                let text = compaction_summary_text(&value);
                push_turn(&mut parsed.turns, "compaction", timestamp, vec![text_block(&text)]);
            }
            Some("event_msg") if value["payload"]["type"].as_str() == Some("context_compacted") => {
                let text = compaction_summary_text(&value);
                push_turn(&mut parsed.turns, "compaction", timestamp, vec![text_block(&text)]);
            }
            Some("response_item") => {
                let cur_ordinal = response_item_ordinal;
                response_item_ordinal += 1;
                if cur_ordinal < subagent_start_ordinal {
                    continue;
                }
                let payload = &value["payload"];
                match payload["type"].as_str() {
                    Some("message") => {
                        let role = payload["role"].as_str().unwrap_or("");
                        if role != "user" && role != "assistant" {
                            continue;
                        }
                        let text = content_text(&payload["content"]);
                        let text = text.trim();
                        if text.is_empty() {
                            continue;
                        }
                        if role == "user" && is_noise_user_text(text) {
                            continue;
                        }
                        let turn_role = if role == "user" && is_compaction_text(text) {
                            "compaction"
                        } else {
                            role
                        };
                        push_turn(
                            &mut parsed.turns,
                            turn_role,
                            timestamp,
                            vec![text_block(text)],
                        );
                    }
                    Some("custom_tool_call") | Some("function_call") | Some("local_shell_call") => {
                        append_block(
                            &mut parsed.turns,
                            timestamp,
                            tool_use_block(
                                payload["call_id"].as_str(),
                                payload["name"].as_str().unwrap_or("tool"),
                                &json_value(
                                    payload
                                        .get("input")
                                        .or_else(|| payload.get("arguments"))
                                        .unwrap_or(&Value::Null),
                                ),
                            ),
                        );
                    }
                    Some(kind) if kind.ends_with("_output") => {
                        let output = content_text(&payload["output"]);
                        attach_result(
                            &mut parsed.turns,
                            payload["call_id"].as_str(),
                            payload["name"].as_str(),
                            &output,
                            false,
                        );
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    parsed
}


fn root() -> Option<PathBuf> { home_dir().map(|home| home.join(".codex/sessions")) }
fn peek(path: &Path, mtime: u128) -> Option<HistorySession> {
    let row = peek_json_history(path, "codex", mtime, false, record)?;
    Some(row)
}
fn collect_provider(root: &Path, _: usize, out: &mut Vec<PathBuf>) { collect_jsonl(root, 0, 4, out); }
fn titles(root: &Path) -> HashMap<String,String> { read_tail(&root.with_file_name("session_index.jsonl"), MAX_DETAIL_BYTES).map(|text| codex_thread_names(&text)).unwrap_or_default() }
fn native_titles(_agent: &str, sids: &[String]) -> std::collections::HashMap<String, String> {
    let wanted: std::collections::HashSet<&str> = sids.iter().map(String::as_str).collect();
    let mut combined = std::collections::HashMap::new();
    for (root, root_agent) in crate::commands::transcripts::session_roots() {
        if root_agent != "codex" { continue; }
        if let Ok(text) = crate::commands::transcripts::read_tail(&root.with_file_name("session_index.jsonl"), crate::commands::transcripts::MAX_DETAIL_BYTES) {
            combined.extend(crate::commands::transcripts::codex_thread_names(&text));
        }
    }
    combined.into_iter().filter(|(k, _)| wanted.contains(k.as_str())).collect()
}

fn find_chat_session(sid: &str, _cwd: &str) -> Vec<PathBuf> {
    if sid.starts_with("hub-") { return Vec::new(); }
    crate::commands::transcripts::list_history_sessions(Some("codex"), 0)
        .into_iter().find(|row| row.session_id == sid)
        .map(|entry| vec![PathBuf::from(entry.path)]).unwrap_or_default()
}

fn prose_line(line: &str) -> Option<(String, String, Option<String>)> {
    let head = &line[..line.floor_char_boundary(line.len().min(280))];
    if !head.contains("\"response_item\"") || !head.contains("\"message\"") {
        return None;
    }
    let value: Value = serde_json::from_str(line).ok()?;
    if value["type"] != "response_item" || value["payload"]["type"] != "message" {
        return None;
    }
    standard_prose_from_value(&value, &value["payload"])
}
pub const SPEC: TranscriptSpec = TranscriptSpec { root, parse, peek, collect: collect_provider, accepts: accepts_all, titles: titles, find: None, terminal_markers: &["codex"], terminal_stems: &["codex"], owns_path: default_owns_path, delete_file: default_delete_file, native_titles: native_titles, find_chat_session: find_chat_session, prose_line: prose_line, grouping: GroupingKind::ThreadId, stem_member_name: false, preferred_read_path: default_read_path };

fn record(head: &mut HistoryHead, value: &Value, _path: &Path) -> Option<()> {
    match value["type"].as_str() {
            // Spawned threads may contain a copy of the parent's session_meta.
            // Only the outer header describes this transcript.
            Some("session_meta") if head.session_id.is_empty() => {
                let payload = &value["payload"];
                head.origin.astrism = payload["originator"] == "astrism";
                head.created_at = event_time_ms(&payload["timestamp"]).or(head.created_at);
                head.branch = payload["git"]["branch"].as_str().filter(|s| !s.trim().is_empty())
                    .map(str::to_owned).or(head.branch.take());
                head.history_base = serde_json::from_value(payload["history_base"].clone()).ok();
                head.forked_from = payload["forked_from_id"].as_str().map(str::to_owned);
                let sub = &payload["source"]["subagent"];
                if sub["other"] == "guardian" || payload["thread_source"] == "guardian_review" {
                    return None;
                }
                let spawn = &sub["thread_spawn"];
                if !sub.is_null() || payload["subagent_history_start_ordinal"].is_number()
                    || payload["source"] == "subagent" || payload["thread_source"] == "subagent" {
                    head.parent_thread = spawn["parent_thread_id"].as_str()
                        .or_else(|| payload["parent_thread_id"].as_str())
                        .or_else(|| payload["forked_from_id"].as_str()).map(str::to_owned);
                    head.member_name = spawn["agent_path"].as_str()
                        .or_else(|| payload["agent_path"].as_str())
                        .or_else(|| spawn["agent_nickname"].as_str())
                        .or_else(|| sub["other"].as_str()).map(str::to_owned);
                }
                if head.parent_thread.is_some() && payload["subagent_history_start_ordinal"].is_number() {
                    // Inherited messages describe the parent's task.
                    head.title = head.member_name.clone().unwrap_or_else(|| "子代理".into());
                }
                head.session_id = payload["id"]
                    .as_str()
                    .or_else(|| payload["session_id"].as_str())
                    .unwrap_or("")
                    .to_string();
                head.cwd = payload["cwd"].as_str().unwrap_or("").to_string();
            }
            Some("turn_context") => {
                if head.model.is_none() {
                    head.model = value["payload"]["model"].as_str().map(str::to_string);
                }
            }
            Some("response_item") => {
                let payload = &value["payload"];
                if head.title.is_empty()
                    && payload["type"].as_str() == Some("message")
                    && payload["role"].as_str() == Some("user")
                {
                    let user_text = content_text(&payload["content"]);
                    if is_galaxia_first_user_message(&user_text) {
                        return None;
                    }
                    head.title = user_title(&user_text);
                }
            }
            _ => {}
    }
    Some(())
}
