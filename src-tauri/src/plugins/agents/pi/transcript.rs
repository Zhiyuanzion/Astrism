use super::*;

pub(super) fn parse(text: &str) -> Parsed {
    let mut parsed = Parsed {
        turns: Vec::new(),
        session_id: None,
        model: None,
    };
    for line in text.lines() {
        let Ok(value) = serde_json::from_str::<Value>(line.trim()) else {
            continue;
        };
        match value["type"].as_str() {
            Some("session") => {
                parsed.session_id = value["id"].as_str().map(str::to_string);
            }
            Some("model_change") => {
                if let Some(model) = model_selector(&value) {
                    parsed.model = Some(model);
                }
            }
            Some("compaction") | Some("branch_summary") => {
                let text = compaction_summary_text(&value);
                push_turn(
                    &mut parsed.turns,
                    "compaction",
                    value["timestamp"].as_str(),
                    vec![text_block(&text)],
                );
            }
            Some("message") => {
                let message = &value["message"];
                let role = message["role"].as_str().unwrap_or("");
                let timestamp = value["timestamp"].as_str();
                match role {
                    "compactionSummary" => {
                        let text = compaction_summary_text(&value);
                        push_turn(&mut parsed.turns, "compaction", timestamp, vec![text_block(&text)]);
                    }
                    "user" => {
                        let text = content_text(&message["content"]);
                        if !text.trim().is_empty() {
                            let turn_role = if is_compaction_text(&text) { "compaction" } else { "user" };
                            push_turn(&mut parsed.turns, turn_role, timestamp, vec![text_block(&text)]);
                        }
                    }
                    "assistant" => {
                        // OMP can switch models on resume without a model_change event.
                        if message["provider"].is_string() || parsed.model.is_none() {
                            if let Some(model) = model_selector(message) {
                                parsed.model = Some(model);
                            }
                        }
                        let mut blocks = Vec::new();
                        if let Some(items) = message["content"].as_array() {
                            for item in items {
                                match item["type"].as_str() {
                                    Some("text") => {
                                        let text = item["text"].as_str().unwrap_or("");
                                        if !text.trim().is_empty() {
                                            blocks.push(text_block(text));
                                        }
                                    }
                                    Some("thinking") => {
                                        let text = item["thinking"]
                                            .as_str()
                                            .or_else(|| item["text"].as_str())
                                            .unwrap_or("");
                                        if !text.trim().is_empty() {
                                            blocks.push(thinking_block(text));
                                        }
                                    }
                                    Some("toolCall") => blocks.push(tool_use_block(
                                        item["id"].as_str(),
                                        item["name"].as_str().unwrap_or("tool"),
                                        &item["arguments"],
                                    )),
                                    _ => {}
                                }
                            }
                        }
                        push_turn(&mut parsed.turns, "assistant", timestamp, blocks);
                    }
                    "toolResult" => {
                        let id = message["toolCallId"]
                            .as_str()
                            .or_else(|| message["tool_call_id"].as_str());
                        let name = message["toolName"]
                            .as_str()
                            .or_else(|| message["tool_name"].as_str());
                        let output = content_text(&message["content"]);
                        let is_error = message["isError"]
                            .as_bool()
                            .or_else(|| message["is_error"].as_bool())
                            .unwrap_or(false);
                        attach_result(&mut parsed.turns, id, name, &output, is_error);
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    parsed
}


fn root() -> Option<PathBuf> { home_dir().map(|home| home.join(".pi/agent/sessions")) }
fn peek(path: &Path, mtime: u128) -> Option<HistorySession> {
    let row = peek_json_history(path, "pi", mtime, true, shared_history_record)?;
    Some(row)
}
fn collect_provider(root: &Path, _: usize, out: &mut Vec<PathBuf>) { collect_jsonl(root, 0, 8, out); }
fn accepts(path: &Path) -> bool { !path.components().any(|c| c.as_os_str() == "subagent-artifacts") }
fn find_chat_session(sid: &str, cwd: &str) -> Vec<PathBuf> {
    crate::commands::transcripts::pi_session_paths("pi", cwd, sid)
}

pub(super) fn prose_pi_line(line: &str) -> Option<(String, String, Option<String>)> {
    let value: Value = serde_json::from_str(line).ok()?;
    if value["type"] != "message" {
        return None;
    }
    standard_prose_from_value(&value, &value["message"])
}
pub const SPEC: TranscriptSpec = TranscriptSpec { root, parse, peek, collect: collect_provider, accepts: accepts, titles: no_titles, find: None, terminal_markers: &["pi-coding-agent", "@earendil-works/pi"], terminal_stems: &["pi"], owns_path: default_owns_path, delete_file: default_delete_file, native_titles: default_native_titles, find_chat_session: find_chat_session, prose_line: prose_pi_line, grouping: GroupingKind::Directory, stem_member_name: false, preferred_read_path: default_read_path };
