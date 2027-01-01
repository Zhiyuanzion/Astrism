//! Read the native Kimi Code session store (not the system prompt, config or
//! subagent internals). Layout and wire events follow Kimi Code CLI 2.x.
use astrism_adapter_runtime::transcript::*;
use serde_json::Value;
use std::{path::{Path,PathBuf},fs::File,io::{BufReader,BufRead}};

pub(super) fn root() -> Option<PathBuf> {
    std::env::var_os("KIMI_CODE_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| home_dir().map(|home| home.join(".kimi-code")))
        .map(|home| home.join("sessions"))
}

pub(super) fn is_main_wire(path: &Path) -> bool {
    path.file_name().is_some_and(|v| v == "wire.jsonl")
        && path.parent().and_then(Path::file_name).is_some_and(|v| v == "main")
        && path.parent().and_then(Path::parent).and_then(Path::file_name).is_some_and(|v| v == "agents")
}

pub(super) fn owns_session_path(path: &Path, root: &Path) -> bool {
    let Ok(resolved) = path.canonicalize() else { return false };
    let Ok(root) = root.canonicalize() else { return false };
    is_main_wire(&resolved) && resolved.strip_prefix(root).is_ok_and(|relative| relative.components().count() == 5)
}

pub(super) fn delete_session(_path: &Path) -> Result<(), String> {
    // Kimi owns a session as a whole; its wire log is only one component.
    Err("请使用 Kimi Code 的会话管理删除原生会话".into())
}

fn session_dir(path: &Path) -> Option<&Path> {
    is_main_wire(path).then(|| path.parent()?.parent()?.parent()).flatten()
}

fn state(path: &Path) -> Option<Value> {
    let dir = session_dir(path)?;
    let value: Value = serde_json::from_slice(&std::fs::read(dir.join("state.json")).ok()?).ok()?;
    (value["id"].as_str()? == dir.file_name()?.to_str()?).then_some(value)
}

fn wire_path(dir: &Path) -> PathBuf { dir.join("agents/main/wire.jsonl") }

/// No recursive scan through subagents, background task logs or credentials.
pub(super) fn collect(root: &Path, files: &mut Vec<PathBuf>) {
    let Ok(workspaces) = std::fs::read_dir(root) else { return };
    for workspace in workspaces.flatten() {
        if !workspace.file_type().is_ok_and(|t| t.is_dir()) { continue }
        let Ok(sessions) = std::fs::read_dir(workspace.path()) else { continue };
        for session in sessions.flatten() {
            if !session.file_type().is_ok_and(|t| t.is_dir()) { continue }
            let path = wire_path(&session.path());
            if path.is_file() && owns_session_path(&path,root) { files.push(path); }
        }
    }
}

pub(super) fn find(sid: &str, cwd: Option<&str>) -> Option<PathBuf> {
    let mut components = Path::new(sid).components();
    if !matches!(components.next(), Some(std::path::Component::Normal(_))) || components.next().is_some() {
        return None;
    }
    // The exact ID belongs to a workspace bucket. Identify the directory
    // directly without walking every session's contents.
    for workspace in std::fs::read_dir(root()?).ok()?.flatten() {
        if !workspace.file_type().is_ok_and(|t| t.is_dir()) { continue }
        let path = wire_path(&workspace.path().join(sid));
        if !path.is_file() || !root().is_some_and(|r|owns_session_path(&path,&r)) { continue; }
        let Some(meta) = state(&path) else { continue };
        if cwd.is_some_and(|expected| {
            meta["cwd"].as_str().is_none_or(|actual| normalize_fs_path(Path::new(expected)) != normalize_fs_path(Path::new(actual)))
        }) { continue }
        return Some(path);
    }
    None
}

pub(super) fn title(sid: &str) -> Option<String> {
    let path = find(sid, None)?;
    state(&path)?["title"].as_str().filter(|s| !s.trim().is_empty()).map(str::to_owned)
}

pub(super) fn peek(path: &Path, mtime: u128) -> Option<HistorySession> {
    let meta = state(path)?;
    let sid = meta["id"].as_str()?;
    let cwd = meta["cwd"].as_str()?;
    // Probe sessions contain no conversation. Group member history is
    // already shown via its own room, matching other transcript providers.
    let mut file = File::open(path).ok()?;
    let mut model = None;
    let mut first_prompt = None;
    for line in BufReader::new(&mut file).lines().map_while(Result::ok) {
        let Ok(row) = serde_json::from_str::<Value>(&line) else { continue };
        if row["type"] == "profile.bind" {
            model = row["modelAlias"].as_str().map(str::to_owned);
        } else if row["type"] == "turn.prompt" {
            first_prompt = Some(content_text(&row["input"]));
            break;
        }
    }
    let first_prompt = first_prompt?;
    if is_galaxia_first_user_message(&first_prompt) { return None; }
    let title = meta["title"].as_str().filter(|s| !s.trim().is_empty())
        .map(str::to_owned).unwrap_or_else(|| user_title(&first_prompt));
    let last_message = read_tail_from_file(&mut file, MAX_LAST_MESSAGE_BYTES).ok()
        .and_then(|tail| last_assistant(&tail));
    Some(HistorySession {
        id: format!("kimi:{}", path.to_string_lossy()),
        agent: "kimi".into(), session_id: sid.into(), cwd: cwd.into(),
        title, model, last_message, path: path.to_string_lossy().into_owned(),
        updated_at: meta["updatedAt"].as_u64().unwrap_or(mtime as u64),
        created_at: meta["createdAt"].as_u64().unwrap_or(mtime as u64),
        ..Default::default()
    })
}

pub(super) fn last_assistant(text: &str) -> Option<String> {
    text.lines().rev().find_map(|line| {
        let row: Value = serde_json::from_str(line).ok()?;
        let event = &row["event"];
        if row["type"] == "context.append_loop_event" && event["type"] == "content.part" && event["part"]["type"] == "text" {
            return summarize_assistant_text(event["part"]["text"].as_str()?);
        }
        None
    })
}

pub(super) fn visible_prose(value: &Value) -> Option<(String, String, Option<String>)> {
    let (role, text) = if value["type"] == "turn.prompt" && value["origin"]["kind"] == "user" {
        ("user", content_text(&value["input"]))
    } else if value["type"] == "context.append_loop_event" && value["event"]["type"] == "content.part"
        && value["event"]["part"]["type"] == "text" {
        ("assistant", value["event"]["part"]["text"].as_str()?.to_owned())
    } else { return None; };
    let text = if role == "user" { astrism_runtime::envelope::strip_injected_memory_blocks(&text) } else { text };
    if text.trim().is_empty() || (role == "user" && is_noise_user_text(&text)) { return None; }
    let stamp = event_time_ms(&value["time"])
        .and_then(|ms| chrono::DateTime::from_timestamp_millis(ms as i64)).map(|dt| dt.to_rfc3339());
    Some((role.into(), text, stamp))
}

pub(super) fn parse(text: &str) -> Parsed {
    let mut out = Parsed::default();
    for line in text.lines() {
        let Ok(row) = serde_json::from_str::<Value>(line) else { continue };
        let stamp = event_time_ms(&row["time"]).and_then(|ms| chrono::DateTime::from_timestamp_millis(ms as i64)).map(|dt| dt.to_rfc3339());
        let stamp = stamp.as_deref();
        match row["type"].as_str() {
            Some("profile.bind") => out.model = row["modelAlias"].as_str().map(str::to_owned).or(out.model),
            Some("turn.prompt") => {
                if row["origin"]["kind"] == "user" {
                    let text = content_text(&row["input"]);
                    if !text.trim().is_empty() { push_turn(&mut out.turns, "user", stamp, vec![text_block(&text)]); }
                }
            }
            Some("context.append_loop_event") => {
                let event = &row["event"];
                match event["type"].as_str() {
                    Some("content.part") => {
                        let part = &event["part"];
                        match part["type"].as_str() {
                            Some("text") => {
                                if let Some(text) = part["text"].as_str() {
                                    append_block(&mut out.turns, stamp, text_block(text));
                                }
                            }
                            Some("think" | "thinking" | "reasoning") => {
                                if let Some(text) = part["think"].as_str().or_else(|| part["text"].as_str()) {
                                    append_block(&mut out.turns, stamp, thinking_block(text));
                                }
                            }
                            _ => {}
                        }
                    }
                    Some("tool.call") => {
                        let id = event["toolCallId"].as_str();
                        let name = event["name"].as_str().unwrap_or("tool");
                        append_block(&mut out.turns, stamp, tool_use_block(id, name, &event["args"]));
                    }
                    Some("tool.result") => {
                        let result = &event["result"];
                        let output = content_text(&result["output"]);
                        attach_result(&mut out.turns, event["toolCallId"].as_str(), None, &output, result["isError"] == true);
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_history_keeps_user_reply_and_tools_without_injected_context() {
        let text = r#"{"type":"profile.bind","modelAlias":"kimi","systemPrompt":"not chat"}
{"type":"turn.prompt","origin":{"kind":"user"},"input":[{"type":"text","text":"Review"}]}
{"type":"context.append_message","message":{"role":"user","origin":{"kind":"injection"},"content":[{"type":"text","text":"not chat"}]}}
{"type":"context.append_loop_event","event":{"type":"tool.call","toolCallId":"call-1","name":"Read","args":{"path":"file"}}}
{"type":"context.append_loop_event","event":{"type":"tool.result","toolCallId":"call-1","result":{"output":"file content","isError":false}}}
{"type":"context.append_loop_event","event":{"type":"content.part","part":{"type":"text","text":"Done"}}}"#;
        let parsed = parse(text);
        assert_eq!(parsed.model.as_deref(), Some("kimi"));
        assert_eq!(parsed.turns.len(), 2);
        assert_eq!(parsed.turns[0].blocks[0].text.as_deref(), Some("Review"));
        assert_eq!(parsed.turns[1].blocks.len(), 3);
        assert_eq!(parsed.turns[1].blocks[0].tool_use_id.as_deref(), Some("call-1"));
        assert_eq!(parsed.turns[1].blocks[1].output_preview.as_deref(), Some("file content"));
        assert_eq!(last_assistant(text).as_deref(), Some("Done"));
    }
}

fn collect_provider(root: &Path, _: usize, files: &mut Vec<PathBuf>) { collect(root, files); }
fn native_titles(_agent: &str, sids: &[String]) -> std::collections::HashMap<String, String> {
    sids.iter().filter_map(|sid| title(sid).map(|t| (sid.clone(), t))).collect()
}

fn find_chat_session(sid: &str, cwd: &str) -> Vec<PathBuf> {
    find(sid, Some(cwd)).into_iter().collect()
}

fn prose_line(line: &str) -> Option<(String, String, Option<String>)> {
    let value: Value = serde_json::from_str(line).ok()?;
    visible_prose(&value)
}
pub const SPEC: TranscriptSpec = TranscriptSpec { root, parse, peek, collect: collect_provider, accepts: is_main_wire, titles: no_titles, find: Some(find), terminal_markers: &["@moonshot-ai/kimi-code", "@moonshot-ai\\kimi-code"], terminal_stems: &["kimi"], owns_path: owns_session_path, delete_file: delete_session, native_titles: Some(native_titles), find_chat_session: find_chat_session, prose_line: prose_line, grouping: GroupingKind::Directory, stem_member_name: false, preferred_read_path: default_read_path };
