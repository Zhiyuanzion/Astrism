use astrism_adapter_runtime::transcript::*;
use serde_json::Value;
use std::path::{Path,PathBuf};

pub(super) fn parse(text: &str) -> Parsed {
    let mut parsed = Parsed::default();
    let mut pending_tool_ids: std::collections::VecDeque<(String, String)> =
        std::collections::VecDeque::new();
    for (line_idx, line) in text.lines().enumerate() {
        let Ok(value) = serde_json::from_str::<Value>(line.trim()) else {
            continue;
        };
        let timestamp = value["created_at"].as_str();
        let step_idx = value["step_index"].as_i64().unwrap_or(line_idx as i64);
        if parsed.model.is_none() {
            parsed.model = value["model"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .map(str::to_string);
        }
        match value["type"].as_str() {
            Some("USER_INPUT") => {
                pending_tool_ids.clear();
                let raw = value["content"].as_str().unwrap_or("");
                let clean = extract_agy_user_text(raw);
                if !clean.is_empty() && !is_noise_user_text(&clean) {
                    push_turn(&mut parsed.turns, "user", timestamp, vec![text_block(&clean)]);
                }
            }
            Some("PLANNER_RESPONSE") => {
                let mut blocks = Vec::new();
                if let Some(thinking) = value["thinking"]
                    .as_str()
                    .or_else(|| value["thought"].as_str())
                    .or_else(|| value["thinking_summary"].as_str())
                    .or_else(|| value["thought_summary"].as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    blocks.push(thinking_block(thinking));
                }
                if let Some(content) = value["content"].as_str().filter(|s| !s.trim().is_empty()) {
                    blocks.push(text_block(content.trim()));
                }
                if let Some(calls) = value["tool_calls"].as_array() {
                    for (call_idx, call) in calls.iter().enumerate() {
                        let name = call["name"].as_str().unwrap_or("tool");
                        let args = unwrap_agy_compact_value(&call["args"]);
                        let id = call["id"]
                            .as_str()
                            .filter(|s| !s.trim().is_empty())
                            .map(str::to_string)
                            .unwrap_or_else(|| format!("agy-tc-{step_idx}-{call_idx}"));
                        pending_tool_ids.push_back((id.clone(), name.to_string()));
                        blocks.push(tool_use_block(Some(&id), name, &args));
                    }
                }
                if !blocks.is_empty() {
                    push_turn(&mut parsed.turns, "assistant", timestamp, blocks);
                }
            }
            Some("GENERIC") => {
                let is_err = value["exit_code"].as_i64().is_some_and(|c| c != 0);
                let paired = pending_tool_ids.pop_front();
                let content = value["content"].as_str().unwrap_or("");
                let preview: String = content.chars().take(1200).collect();
                if !preview.trim().is_empty() || paired.is_some() {
                    attach_result(
                        &mut parsed.turns,
                        paired.as_ref().map(|(id, _)| id.as_str()),
                        paired.as_ref().map(|(_, n)| n.as_str()),
                        &preview,
                        is_err,
                    );
                }
            }
            _ => {}
        }
    }
    parsed
}


fn root() -> Option<PathBuf> { home_dir().map(|home| home.join(".gemini/antigravity-cli/brain")) }
fn peek(path: &Path, mtime: u128) -> Option<HistorySession> {
    let row = peek_json_history(path, "agy", mtime, false, record, parse)?;
    Some(row)
}
fn collect_provider(root: &Path, limit: usize, out: &mut Vec<PathBuf>) { collect_agy_transcripts(root, limit, out); }
fn accepts(path: &Path) -> bool { path.file_name().is_some_and(|v| v == "transcript.jsonl") }
fn find_chat_session(sid: &str, _cwd: &str) -> Vec<PathBuf> {
    let safe = !sid.is_empty() && sid.len() <= 128
        && sid.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'));
    if !safe { return Vec::new(); }
    let Some(home) = home_dir() else { return Vec::new() };
    let path = home.join(".gemini").join("antigravity-cli").join("brain")
        .join(sid).join(".system_generated").join("logs").join("transcript.jsonl");
    if path.is_file() { vec![path] } else { Vec::new() }
}
pub const SPEC: TranscriptSpec = TranscriptSpec { root, parse, peek, collect: collect_provider, accepts: accepts, titles: no_titles, find: None, terminal_markers: &[], terminal_stems: &[], owns_path: default_owns_path, delete_file: default_delete_file, native_titles: None, find_chat_session: find_chat_session, prose_line: no_prose_line, grouping: GroupingKind::Directory, stem_member_name: false, preferred_read_path: agy_preferred_transcript_path };

fn record(head: &mut HistoryHead, value: &Value, path: &Path) -> Option<()> {
    if head.session_id.is_empty() {
        if let Some(id) = agy_session_id_from_path(path) {
            head.session_id = id;
        }
    }
    if head.cwd.is_empty() {
        if let Some(c) = value["cwd"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
            head.cwd = c.to_string();
        } else if value["type"].as_str() == Some("SYSTEM_MESSAGE") {
            if let Some(c) = value["content"].as_str().and_then(extract_agy_workspace_cwd) {
                head.cwd = c;
            }
        }
    }
    if head.created_at.is_none() {
        head.created_at = event_time_ms(&value["created_at"]);
    }
    if head.model.is_none() {
        head.model = value["model"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .map(str::to_string);
    }
    if head.title.is_empty() && value["type"].as_str() == Some("USER_INPUT") {
        if let Some(content) = value["content"].as_str() {
            let user_text = extract_agy_user_text(content);
            if is_galaxia_first_user_message(&user_text) {
                return None;
            }
            head.title = user_title(&user_text);
        }
    }
    Some(())
}
