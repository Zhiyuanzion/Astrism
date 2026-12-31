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
        if let Some(session) = value["sessionId"].as_str() {
            parsed.session_id = Some(session.to_string());
        }
        let kind = value["type"].as_str().unwrap_or("");
        let timestamp = value["timestamp"].as_str();
        if value["isCompactSummary"] == true
            || kind == "summary"
            || value["subtype"].as_str() == Some("compact_boundary")
        {
            let text = compaction_summary_text(&value);
            push_turn(&mut parsed.turns, "compaction", timestamp, vec![text_block(&text)]);
            continue;
        }
        if kind != "user" && kind != "assistant" {
            continue;
        }
        let message = &value["message"];
        if let Some(model) = message["model"].as_str() {
            parsed.model = Some(model.to_string());
        }
        let mut text_blocks = Vec::new();
        let mut tool_results = Vec::new();
        if let Some(items) = message["content"].as_array() {
            for item in items {
                match item["type"].as_str() {
                    Some("text") => {
                        let text = item["text"].as_str().unwrap_or("");
                        if !text.trim().is_empty() {
                            text_blocks.push(text_block(text));
                        }
                    }
                    Some("thinking") => {
                        let text = item["thinking"]
                            .as_str()
                            .or_else(|| item["text"].as_str())
                            .unwrap_or("");
                        if !text.trim().is_empty() {
                            text_blocks.push(thinking_block(text));
                        }
                    }
                    Some("tool_use") => text_blocks.push(tool_use_block(
                        item["id"].as_str(),
                        item["name"].as_str().unwrap_or("tool"),
                        &item["input"],
                    )),
                    Some("tool_result") => tool_results.push((
                        item["tool_use_id"].as_str().map(str::to_string),
                        content_text(&item["content"]),
                        item["is_error"].as_bool().unwrap_or(false),
                    )),
                    _ => {}
                }
            }
        } else if let Some(text) = message["content"].as_str() {
            if !text.trim().is_empty() {
                text_blocks.push(text_block(text));
            }
        }
        if kind == "user" {
            for (id, output, is_error) in tool_results {
                attach_result(&mut parsed.turns, id.as_deref(), None, &output, is_error);
            }
            if !text_blocks.is_empty() {
                let is_compact = text_blocks
                    .iter()
                    .filter_map(|b| b.text.as_deref())
                    .any(is_compaction_text);
                let turn_role = if is_compact { "compaction" } else { "user" };
                push_turn(&mut parsed.turns, turn_role, timestamp, text_blocks);
            }
        } else if !text_blocks.is_empty() {
            push_turn(&mut parsed.turns, "assistant", timestamp, text_blocks);
        }
    }
    parsed
}


fn root() -> Option<PathBuf> { home_dir().map(|home| home.join(".claude/projects")) }
fn peek(path: &Path, mtime: u128) -> Option<HistorySession> {
    let row = peek_json_history(path, "claude", mtime, false, record)?;
    let mut row = row; if row.origin.sidechain { identity::read_claude_label(&mut row, path); }
    Some(row)
}
fn collect_provider(root: &Path, _: usize, out: &mut Vec<PathBuf>) { collect_jsonl(root, 0, 8, out); }
fn accepts(path: &Path) -> bool { !path.components().any(|c| c.as_os_str() == "subagents") || path.file_name().and_then(|v| v.to_str()).is_some_and(|name| name.starts_with("agent-")) }
fn find_chat_session(sid: &str, cwd: &str) -> Vec<PathBuf> {
    let Some(home) = home_dir() else { return Vec::new() };
    let dir = home.join(".claude").join("projects").join(claude_slug(cwd));
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    entries.flatten().map(|e| e.path()).filter(|p| claude_file_matches(p, sid)).collect()
}

fn prose_line(line: &str) -> Option<(String, String, Option<String>)> {
    let value: Value = serde_json::from_str(line).ok()?;
    if !matches!(value["type"].as_str(), Some("user" | "assistant")) || value["isMeta"] == true {
        return None;
    }
    standard_prose_from_value(&value, &value["message"])
}
pub const SPEC: TranscriptSpec = TranscriptSpec { root, parse, peek, collect: collect_provider, accepts: accepts, titles: no_titles, find: None, terminal_markers: &["claude"], terminal_stems: &["claude"], owns_path: default_owns_path, delete_file: default_delete_file, native_titles: default_native_titles, find_chat_session: find_chat_session, prose_line: prose_line, grouping: GroupingKind::Sidechain, stem_member_name: false, preferred_read_path: default_read_path };

pub(super) fn record(head: &mut HistoryHead, value: &Value, path: &Path) -> Option<()> {
                    head.origin.observe_claude(&value);
                    if head.parent_thread.is_none() {
                        head.parent_thread = value["parentSessionId"].as_str()
                            .or_else(|| value["parent_session_id"].as_str())
                            .filter(|s| !s.is_empty()).map(str::to_owned);
                    }
                    if head.origin.sidechain && head.member_name.is_none() {
                        head.member_name = value["agentId"].as_str().map(str::to_owned);
                    }

    shared_history_record(head, value, path)?;
    Some(())
}
