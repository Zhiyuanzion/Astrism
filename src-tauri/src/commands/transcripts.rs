//! Structured agent transcripts for herdr panes.
//!
//! Alma-style integration: a pane is shown as the conversation its agent wrote
//! to disk, not as a screen scrape. Three formats are understood:
//!
//! - pi / omp: `~/.pi/agent/sessions/<cwd-slug>/<start>_<id>.jsonl`
//! - Codex:    `~/.codex/sessions/<Y>/<M>/<D>/rollout-*.jsonl`
//! - Claude:   `~/.claude/projects/<cwd-slug>/<session-id>.jsonl`
//!
//! Panes are matched to transcripts by working directory plus pane creation
//! time; the newest candidate written after the pane started wins.

mod identity;
pub mod message_pages;
pub(super) use identity::{link_managed, recover_pending_codex};
use super::herdr::AgentChatSession;

use crate::models::{HerdrConversationDetail, HerdrTurn, HerdrTurnBlock};
use serde_json::Value;
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::UNIX_EPOCH;

const MAX_DETAIL_BYTES: u64 = 64 * 1024 * 1024;
const MAX_ACTIVITY_BYTES: u64 = 256 * 1024;
const MAX_LAST_MESSAGE_BYTES: u64 = 32 * 1024;
const MAX_LAST_MESSAGE_CHARS: usize = 220;
const MAX_TURNS: usize = 400;
/// A transcript may start slightly before the pane does (agent boot).
const MATCH_SLACK_MS: u64 = 120_000;

#[derive(Debug, Clone)]
pub struct PaneTranscript {
    pub source: String,
    pub session_id: Option<String>,
    pub path: PathBuf,
    pub detail: HerdrConversationDetail,
    pub activity: String,
}

#[derive(Default)]
struct Parsed {
    turns: Vec<HerdrTurn>,
    session_id: Option<String>,
    model: Option<String>,
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
}

fn mtime_ms(meta: &std::fs::Metadata) -> u128 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

/// Old codeg chat workspaces were per-conversation hash directories, not
/// projects; keep them out of the folder-grouped history list.
fn is_internal_session_cwd(cwd: &str) -> bool {
    let l = cwd.replace('/', "\\").to_lowercase();
    l.contains("\\app.codeg\\chat-sessions\\")
        || l.ends_with("\\app.codeg\\chat-sessions")
        || l.contains("\\.codex\\visualizations\\")
}

fn normalize_cwd(cwd: &str) -> String {
    cwd.trim()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase()
}

fn read_tail_from_file(file: &mut File, max_bytes: u64) -> std::io::Result<String> {
    let len = file.metadata()?.len();
    let start = len.saturating_sub(max_bytes);
    file.seek(SeekFrom::Start(start))?;
    let mut buf = Vec::with_capacity((len - start) as usize);
    file.take(max_bytes).read_to_end(&mut buf)?;
    let text = String::from_utf8_lossy(&buf).into_owned();
    if start == 0 {
        return Ok(text);
    }
    match text.find('\n') {
        Some(idx) => Ok(text[idx + 1..].to_string()),
        None => Ok(String::new()),
    }
}

fn read_tail(path: &Path, max_bytes: u64) -> std::io::Result<String> {
    let mut file = File::open(path)?;
    read_tail_from_file(&mut file, max_bytes)
}

fn summarize_assistant_text(raw: &str) -> Option<String> {
    let collapsed = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        return None;
    }
    let mut chars = collapsed.chars();
    let head: String = chars.by_ref().take(MAX_LAST_MESSAGE_CHARS).collect();
    if chars.next().is_some() {
        let clipped: String = collapsed.chars().take(MAX_LAST_MESSAGE_CHARS - 1).collect();
        Some(format!("{}…", clipped.trim_end()))
    } else {
        Some(head)
    }
}

fn assistant_text_from_content(content: &Value, codex: bool) -> String {
    match content {
        Value::String(s) => s.clone(),
        Value::Array(items) => items
            .iter()
            .filter_map(|item| {
                if item["is_error"] == true || item["isError"] == true {
                    return None;
                }
                let kind = item["type"].as_str();
                if codex {
                    match kind {
                        Some("output_text") | Some("text") | None => item["text"].as_str(),
                        _ => None,
                    }
                } else {
                    match kind {
                        Some("text") => item["text"].as_str(),
                        _ => None,
                    }
                }
            })
            .collect::<Vec<_>>()
            .join(" "),
        _ => String::new(),
    }
}

fn is_error_flag(value: &Value) -> bool {
    value["is_error"] == true
        || value["isError"] == true
        || value["isApiErrorMessage"] == true
        || matches!(
            value["stopReason"].as_str().or_else(|| value["stop_reason"].as_str()),
            Some("error")
        )
}

fn is_compaction_text(text: &str) -> bool {
    let trimmed = text.trim_start();
    let lower = trimmed.to_ascii_lowercase();
    lower.starts_with("this session is being continued from a previous conversation")
        || lower.starts_with("the conversation is being continued")
        || lower.starts_with("this conversation is being continued")
        || lower.starts_with("another language model started to solve this problem")
        || lower.starts_with("a summary of the previous conversation")
        || lower.contains("the conversation history before this point was compacted into the following summary:")
        || lower.contains("<compaction_summary>")
        || lower.contains("<conversation_summary>")
}

fn is_compaction_record(value: &Value) -> bool {
    value["isCompactSummary"] == true
        || matches!(
            value["type"].as_str(),
            Some("summary" | "compaction" | "branch_summary" | "compacted")
        )
        || value["subtype"].as_str() == Some("compact_boundary")
        || value["message"]["role"].as_str() == Some("compactionSummary")
        || (value["type"].as_str() == Some("event_msg")
            && value["payload"]["type"].as_str() == Some("context_compacted"))
}

fn compaction_summary_text(value: &Value) -> String {
    let text = value["summary"]
        .as_str()
        .or_else(|| value["payload"]["message"].as_str())
        .or_else(|| value["payload"]["summary"].as_str())
        .map(str::to_string)
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            let from_msg = content_text(&value["message"]["content"]);
            (!from_msg.trim().is_empty()).then_some(from_msg)
        })
        .or_else(|| {
            let from_content = content_text(&value["content"]);
            (!from_content.trim().is_empty()).then_some(from_content)
        })
        .unwrap_or_else(|| "上下文已压缩".to_string());
    text
}

fn extract_last_assistant_message(agent: &str, tail: &str) -> Option<String> {
    for line in tail.lines().rev() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(value) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        if is_error_flag(&value) || value["isMeta"] == true || is_compaction_record(&value) {
            continue;
        }
        let text = match agent {
            "claude" => {
                if value["type"].as_str() != Some("assistant") {
                    continue;
                }
                let message = &value["message"];
                if is_error_flag(message) {
                    continue;
                }
                assistant_text_from_content(&message["content"], false)
            }
            "codex" => {
                if value["type"].as_str() != Some("response_item") {
                    continue;
                }
                let payload = &value["payload"];
                if payload["type"].as_str() != Some("message")
                    || payload["role"].as_str() != Some("assistant")
                    || is_error_flag(payload)
                {
                    continue;
                }
                assistant_text_from_content(&payload["content"], true)
            }
            _ => {
                if value["type"].as_str() != Some("message") {
                    continue;
                }
                let message = &value["message"];
                if message["role"].as_str() != Some("assistant") || is_error_flag(message) {
                    continue;
                }
                assistant_text_from_content(&message["content"], false)
            }
        };
        if is_compaction_text(&text) {
            continue;
        }
        if let Some(summary) = summarize_assistant_text(&text) {
            return Some(summary);
        }
    }
    None
}

fn first_line(path: &Path) -> Option<String> {
    let file = File::open(path).ok()?;
    let mut line = String::new();
    BufReader::new(file).read_line(&mut line).ok()?;
    Some(line)
}

/// pi / omp encode a cwd as `--<cwd with : \ / replaced by ->--`.
pub fn pi_slug(cwd: &str) -> String {
    let mut out = String::with_capacity(cwd.len() + 4);
    out.push_str("--");
    for ch in cwd.trim().chars() {
        out.push(if matches!(ch, ':' | '\\' | '/') { '-' } else { ch });
    }
    out.push_str("--");
    out
}

/// Claude Code replaces every non-alphanumeric character with `-`.
pub fn claude_slug(cwd: &str) -> String {
    cwd.trim()
        .chars()
        .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '-' })
        .collect()
}

fn newest_jsonl(dir: &Path, created_ms: u64) -> Option<PathBuf> {
    let mut best: Option<(u128, PathBuf)> = None;
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("jsonl") {
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        if !meta.is_file() {
            continue;
        }
        let mtime = mtime_ms(&meta);
        if mtime + (MATCH_SLACK_MS as u128) >= created_ms as u128
            && best.as_ref().map_or(true, |(m, _)| mtime > *m)
        {
            best = Some((mtime, path));
        }
    }
    best.map(|(_, path)| path)
}

/// omp stores cwds under the home directory relative to it:
/// `C:\Users\me\AppData\x` -> `-AppData-x`.
fn pi_home_slug(cwd: &str) -> Option<String> {
    let home = home_dir()?;
    let home_text = home.to_string_lossy();
    let cwd_lower = cwd.trim().to_lowercase();
    let home_lower = home_text.trim_end_matches(['\\', '/']).to_lowercase();
    if !cwd_lower.starts_with(&home_lower) {
        return None;
    }
    let rest = &cwd.trim()[home_text.trim_end_matches(['\\', '/']).len()..];
    let rest = rest.trim_start_matches(['\\', '/']);
    if rest.is_empty() {
        return None;
    }
    let mut slug = String::from("-");
    for ch in rest.chars() {
        slug.push(if matches!(ch, ':' | '\\' | '/') { '-' } else { ch });
    }
    Some(slug)
}

fn find_pi(cwd: &str, created_ms: u64, roots: &[&str]) -> Option<PathBuf> {
    let home = home_dir()?;
    let mut slugs = vec![pi_slug(cwd)];
    if let Some(relative) = pi_home_slug(cwd) {
        slugs.push(relative);
    }
    for root in roots {
        for slug in &slugs {
            let dir = home.join(root).join("agent").join("sessions").join(slug);
            if let Some(path) = newest_jsonl(&dir, created_ms) {
                return Some(path);
            }
        }
    }
    None
}

fn find_claude(cwd: &str, created_ms: u64) -> Option<PathBuf> {
    let home = home_dir()?;
    let dir = home
        .join(".claude")
        .join("projects")
        .join(claude_slug(cwd));
    newest_jsonl(&dir, created_ms)
}

fn codex_day_dirs(created_ms: u64) -> Vec<PathBuf> {
    use chrono::{Datelike, Local, TimeZone};
    let Some(base) = home_dir().map(|h| h.join(".codex").join("sessions")) else {
        return Vec::new();
    };
    let Some(anchor) = Local.timestamp_millis_opt(created_ms as i64).single() else {
        return Vec::new();
    };
    let mut dirs = Vec::new();
    for offset in [-1i64, 0, 1] {
        let day = anchor + chrono::Duration::days(offset);
        dirs.push(
            base.join(format!("{:04}", day.year()))
                .join(format!("{:02}", day.month()))
                .join(format!("{:02}", day.day())),
        );
    }
    dirs
}

fn codex_cwd_matches(path: &Path, wanted: &str) -> bool {
    let Some(line) = first_line(path) else { return false };
    let Ok(value) = serde_json::from_str::<Value>(line.trim()) else {
        return false;
    };
    value["payload"]["cwd"]
        .as_str()
        .map(normalize_cwd)
        .is_some_and(|cwd| cwd == wanted)
}

fn find_codex(cwd: &str, created_ms: u64) -> Option<PathBuf> {
    let wanted = normalize_cwd(cwd);
    for dir in codex_day_dirs(created_ms) {
        if !dir.is_dir() {
            continue;
        }
        let mut best: Option<(u128, PathBuf)> = None;
        for entry in std::fs::read_dir(&dir).ok()?.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("jsonl") {
                continue;
            }
            let Ok(meta) = entry.metadata() else { continue };
            let mtime = mtime_ms(&meta);
            if mtime + (MATCH_SLACK_MS as u128) < created_ms as u128 {
                continue;
            }
            if best.as_ref().is_some_and(|(m, _)| mtime <= *m) {
                continue;
            }
            if codex_cwd_matches(&path, &wanted) {
                best = Some((mtime, path));
            }
        }
        if let Some((_, path)) = best {
            return Some(path);
        }
    }
    None
}

/// Map a herdr terminal fact to the agent whose transcript we can read.
pub fn agent_key_for_terminal(term: &Value) -> String {
    if let Some(label) = term["labels"]["agent"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return crate::commands::agents::normalize_agent_key(label);
    }

    let mut probes: Vec<String> = Vec::new();
    for key in ["argv", "agent"] {
        if let Some(argv) = term[key].as_array() {
            for item in argv {
                if let Some(s) = item.as_str() {
                    probes.push(s.to_lowercase());
                }
            }
        }
    }
    for key in ["foreground", "status"] {
        if let Some(argv) = term[key]["argv"].as_array() {
            for item in argv {
                if let Some(s) = item.as_str() {
                    probes.push(s.to_lowercase());
                }
            }
        }
    }
    if let Some(name) = term["foreground"]["name"].as_str() {
        probes.push(name.to_lowercase());
    }

    let joined = probes.join(" ");
    if joined.contains("claude") {
        return "claude".to_string();
    }
    if joined.contains("codex") {
        return "codex".to_string();
    }
    if joined.contains("@oh-my-pi") || joined.contains("oh-my-pi") {
        return "omp".to_string();
    }
    if joined.contains("pi-coding-agent") || joined.contains("@earendil-works/pi") {
        return "pi".to_string();
    }
    for probe in &probes {
        let stem = Path::new(probe)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("");
        match stem {
            "claude" => return "claude".to_string(),
            "codex" => return "codex".to_string(),
            "pi" => return "pi".to_string(),
            "omp" => return "omp".to_string(),
            _ => {}
        }
    }
    String::new()
}

static CACHE: LazyLock<Mutex<HashMap<String, PathBuf>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn locate(agent: &str, cwd: &str, created_ms: u64) -> Option<(String, PathBuf)> {
    let key = format!("{agent}|{cwd}|{created_ms}");
    if let Some(path) = CACHE.lock().ok().and_then(|c| c.get(&key).cloned()) {
        if path.is_file() {
            return Some((agent.to_string(), path));
        }
    }
    let found = match agent {
        "pi" => find_pi(cwd, created_ms, &[".pi", ".omp"]).map(|p| ("pi".to_string(), p)),
        "omp" => find_pi(cwd, created_ms, &[".omp", ".pi"]).map(|p| ("omp".to_string(), p)),
        "codex" => find_codex(cwd, created_ms).map(|p| ("codex".to_string(), p)),
        "claude" => find_claude(cwd, created_ms).map(|p| ("claude".to_string(), p)),
        _ => None,
    };
    if let Some((_, path)) = &found {
        if let Ok(mut guard) = CACHE.lock() {
            guard.insert(key, path.clone());
        }
    }
    found
}


fn block(
    block_type: &str,
    text: Option<String>,
    tool_use_id: Option<String>,
    tool_name: Option<String>,
    input_preview: Option<String>,
    output_preview: Option<String>,
    is_error: bool,
) -> HerdrTurnBlock {
    HerdrTurnBlock {
        block_type: block_type.to_string(),
        text,
        tool_use_id,
        tool_name,
        input_preview,
        output_preview,
        is_error,
    }
}

fn text_block(text: &str) -> HerdrTurnBlock {
    block("text", Some(text.to_string()), None, None, None, None, false)
}

fn thinking_block(text: &str) -> HerdrTurnBlock {
    block("thinking", Some(text.to_string()), None, None, None, None, false)
}

fn tool_use_block(id: Option<&str>, name: &str, input: &Value) -> HerdrTurnBlock {
    let preview = match input {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        other => serde_json::to_string(other).unwrap_or_default(),
    };
    block(
        "tool_use",
        None,
        id.map(str::to_string),
        Some(name.to_string()),
        Some(preview),
        None,
        false,
    )
}

fn tool_result_block(id: Option<&str>, name: Option<&str>, output: &str, is_error: bool) -> HerdrTurnBlock {
    block(
        "tool_result",
        None,
        id.map(str::to_string),
        name.map(str::to_string),
        None,
        Some(output.to_string()),
        is_error,
    )
}

fn content_text(content: &Value) -> String {
    match content {
        Value::String(s) => s.clone(),
        Value::Array(items) => items
            .iter()
            .filter_map(|item| {
                item["text"]
                    .as_str()
                    .or_else(|| item["content"].as_str())
                    .map(str::to_string)
            })
            .collect::<Vec<_>>()
            .join("\n"),
        Value::Object(_) => content["text"].as_str().unwrap_or_default().to_string(),
        _ => String::new(),
    }
}

fn json_value(value: &Value) -> Value {
    if let Some(raw) = value.as_str() {
        serde_json::from_str(raw).unwrap_or_else(|_| Value::String(raw.to_string()))
    } else {
        value.clone()
    }
}

fn push_turn(turns: &mut Vec<HerdrTurn>, role: &str, timestamp: Option<&str>, blocks: Vec<HerdrTurnBlock>) {
    if blocks.is_empty() {
        return;
    }
    turns.push(HerdrTurn {
        id: format!("turn-{}", turns.len()),
        role: role.to_string(),
        timestamp: timestamp.map(str::to_string),
        blocks,
    });
}

fn append_block(turns: &mut Vec<HerdrTurn>, timestamp: Option<&str>, item: HerdrTurnBlock) {
    if let Some(last) = turns.last_mut() {
        if last.role == "assistant" {
            last.blocks.push(item);
            return;
        }
    }
    push_turn(turns, "assistant", timestamp, vec![item]);
}

fn attach_result(
    turns: &mut Vec<HerdrTurn>,
    id: Option<&str>,
    name: Option<&str>,
    output: &str,
    is_error: bool,
) {
    let item = tool_result_block(id, name, output, is_error);
    if let Some(last) = turns.last_mut() {
        if last.role == "assistant" {
            last.blocks.push(item);
            return;
        }
    }
    push_turn(turns, "assistant", None, vec![item]);
}

// OMP records the full selector in "model", Pi uses provider + modelId.
fn model_selector(event: &Value) -> Option<String> {
    let id = event["modelId"].as_str().or_else(|| event["model"].as_str())?;
    match event["provider"].as_str().filter(|p| !p.is_empty()) {
        Some(provider) if !id.starts_with(&format!("{provider}/")) => Some(format!("{provider}/{id}")),
        _ => Some(id.to_string()),
    }
}

fn parse_pi(text: &str) -> Parsed {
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

fn is_noise_user_text(text: &str) -> bool {
    let trimmed = text.trim_start();
    trimmed.starts_with("<environment_context>")
        || trimmed.starts_with("<user_instructions>")
        || trimmed.starts_with("<turn_aborted>")
        || trimmed.starts_with("<permissions instructions>")
}

fn parse_codex(text: &str) -> Parsed {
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

fn parse_claude(text: &str) -> Parsed {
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

fn extract_agy_user_text(raw: &str) -> String {
    if let Some(start) = raw.find("<USER_REQUEST>") {
        let rest = &raw[start + "<USER_REQUEST>".len()..];
        let body = rest
            .split_once("</USER_REQUEST>")
            .map(|(inside, _)| inside)
            .unwrap_or(rest);
        return body.trim().to_string();
    }
    raw.trim().to_string()
}

fn is_safe_agy_session_id(sid: &str) -> bool {
    !sid.is_empty()
        && sid.len() <= 128
        && sid
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn agy_session_id_from_path(path: &Path) -> Option<String> {
    let parts: Vec<String> = path
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    let idx = parts.iter().rposition(|p| p.eq_ignore_ascii_case("brain"))?;
    let id = parts.get(idx + 1)?;
    (!id.is_empty() && !id.starts_with('.')).then(|| id.clone())
}

fn extract_agy_workspace_cwd(raw: &str) -> Option<String> {
    for line in raw.lines() {
        let trimmed = line.trim();
        let rest = trimmed
            .strip_prefix("[agy-fast startup snapshot] Workspace:")
            .or_else(|| trimmed.strip_prefix("Workspace:"))
            .or_else(|| trimmed.strip_prefix("Working directory:"))
            .or_else(|| trimmed.strip_prefix("Command Working Directory:"));
        if let Some(dir) = rest.map(str::trim).filter(|s| !s.is_empty()) {
            let clean = dir.trim_matches('"').trim_matches('`').trim();
            if !clean.is_empty() && !clean.contains('\0') {
                return Some(clean.to_string());
            }
        }
    }
    None
}

fn agy_preferred_transcript_path(path: &Path) -> PathBuf {
    if path.file_name().and_then(|n| n.to_str()) == Some("transcript.jsonl") {
        let full = path.with_file_name("transcript_full.jsonl");
        if full.is_file() {
            return full;
        }
    }
    path.to_path_buf()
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

fn parse_agy(text: &str) -> Parsed {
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

fn strip_injected_context_from_turns(turns: &mut [HerdrTurn]) {
    for turn in turns.iter_mut() {
        if turn.role != "user" {
            continue;
        }
        for block in &mut turn.blocks {
            if block.block_type != "text" {
                continue;
            }
            if let Some(raw) = block.text.as_deref() {
                if raw.contains("<mirage_memory")
                    || raw.contains("<lumen_state")
                    || raw.contains("<rolllog_dreaming_memory")
                    || raw.contains("<astrism_context")
                {
                    let cleaned = crate::plugins::mirage::strip_injected_memory_blocks(raw);
                    block.text = Some(cleaned);
                }
            }
        }
        turn.blocks.retain(|b| {
            b.block_type != "text" || b.text.as_deref().is_some_and(|t| !t.trim().is_empty())
        });
    }
}

fn parse_for(source: &str, text: &str) -> Parsed {
    let mut parsed = match source {
        "codex" => parse_codex(text),
        "claude" => parse_claude(text),
        "agy" => parse_agy(text),
        _ => parse_pi(text),
    };
    strip_injected_context_from_turns(&mut parsed.turns);
    parsed
}

fn activity_of(turns: &[HerdrTurn], herdr_state: Option<&str>) -> String {
    match herdr_state {
        Some("blocked") => return "needs_input".to_string(),
        Some("working") => return "working".to_string(),
        _ => {}
    }
    let Some(last) = turns.last() else {
        return String::new();
    };
    if last.role == "user" {
        return "working".to_string();
    }
    match last.blocks.last().map(|b| b.block_type.as_str()) {
        Some("tool_use") | Some("tool_result") => "working".to_string(),
        _ => "done".to_string(),
    }
}

fn load(
    agent: &str,
    cwd: &str,
    created_ms: u64,
    title: &str,
    herdr_state: Option<&str>,
    max_bytes: u64,
) -> Option<PaneTranscript> {
    if agent.is_empty() || cwd.trim().is_empty() || cwd == "-" {
        return None;
    }
    let (source, path) = locate(agent, cwd, created_ms)?;
    let read_path = if source == "agy" {
        agy_preferred_transcript_path(&path)
    } else {
        path.clone()
    };
    let text = read_tail(&read_path, max_bytes).ok()?;
    let mut parsed = parse_for(&source, &text);
    let total = parsed.turns.len();
    if total == 0 {
        return None;
    }
    if total > MAX_TURNS {
        parsed.turns.drain(0..total - MAX_TURNS);
    }
    let activity = activity_of(&parsed.turns, herdr_state);
    Some(PaneTranscript {
        source: source.clone(),
        session_id: parsed.session_id,
        path,
        detail: HerdrConversationDetail {
            id: String::new(),
            title: title.to_string(),
            agent_type: agent.to_string(),
            model: parsed.model,
            total_turns: total,
            turns: parsed.turns,
        },
        activity,
    })
}

/// Full transcript for one pane, for the chat pane.
pub fn load_detail(
    agent: &str,
    cwd: &str,
    created_ms: u64,
    title: &str,
    herdr_state: Option<&str>,
) -> Option<PaneTranscript> {
    load(agent, cwd, created_ms, title, herdr_state, MAX_DETAIL_BYTES)
}

/// Cheap tail parse for sidebar status / notifications.
pub fn load_activity(
    agent: &str,
    cwd: &str,
    created_ms: u64,
    herdr_state: Option<&str>,
) -> Option<(String, Option<String>)> {
    let transcript = load(agent, cwd, created_ms, "", herdr_state, MAX_ACTIVITY_BYTES)?;
    Some((transcript.activity, transcript.session_id))
}


// ------------------------------------------------------- session history --

/// One past conversation found in an agent's own session store.
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct HistorySession {
    #[serde(skip)]
    parent_thread: Option<String>,
    #[serde(skip)]
    origin: identity::Origin,
    #[serde(skip_serializing_if = "Option::is_none")]
    managed_id: Option<String>,
    #[serde(skip)]
    forked_from: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    previous: Vec<HistorySpan>,
    #[serde(skip_serializing_if = "Option::is_none")]
    member_name: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    children: Vec<HistorySession>,
    pub id: String,
    pub agent: String,
    pub session_id: String,
    pub title: String,
    pub cwd: String,
    pub updated_at: u64,
    pub created_at: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub history_base: Option<HistoryBase>,
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_message: Option<String>,
    pub path: String,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct HistoryBase {
    pub thread_id: String,
    pub end_byte_offset: u64,
}

#[derive(Debug, Clone, serde::Serialize)]
struct HistorySpan {
    id: String,
    before: u64,
}

// A physical segment has its own UUID after the underscore. The logical
// conversation ID in its outer session_meta stays constant across segments.
fn segment_id(row: &HistorySession) -> Option<&str> {
    if row.agent != "codex" || row.parent_thread.is_some() || row.session_id.is_empty() {
        return None;
    }
    let stem = Path::new(&row.path).file_stem()?.to_str()?;
    if let Some((prefix, suffix)) = stem.rsplit_once('_') {
        if prefix.ends_with(&row.session_id) && !suffix.is_empty() {
            return Some(suffix);
        }
    }
    stem.ends_with(&row.session_id).then_some(row.session_id.as_str())
}

fn link_segments(rows: &mut [HistorySession]) {
    let index: HashMap<String, usize> = rows.iter().enumerate()
        .filter_map(|(i,row)| Some((segment_id(row)?.to_owned(),i))).collect();
    for i in 0..rows.len() {
        let mut at = i;
        let mut seen = std::collections::HashSet::from([i]);
        let mut spans = Vec::new();
        while let Some(base) = &rows[at].history_base {
            let Some(&prev) = index.get(&base.thread_id) else { break };
            if !seen.insert(prev) || base.end_byte_offset == 0 || rows[at].parent_thread.is_some() { break; }
            if rows[at].session_id != rows[prev].session_id &&
                rows[at].forked_from.as_deref() != Some(&rows[prev].session_id) { break; }
            spans.push(HistorySpan { id: rows[prev].id.clone(), before: base.end_byte_offset });
            at = prev;
        }
        rows[i].previous = spans;
    }
}

fn event_time_ms(value: &Value) -> Option<u64> {
    if let Some(ms) = value.as_u64() {
        return if ms > 0 && ms < 10_000_000_000 { ms.checked_mul(1000) } else { Some(ms) };
    }
    chrono::DateTime::parse_from_rfc3339(value.as_str()?).ok()?.timestamp_millis().try_into().ok()
}

static META_CACHE: LazyLock<Mutex<HashMap<PathBuf, (u128, HistorySession)>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn session_roots() -> Vec<(PathBuf, &'static str)> {
    let Some(home) = home_dir() else {
        return Vec::new();
    };
    vec![
        (home.join(".codex").join("sessions"), "codex"),
        (home.join(".pi").join("agent").join("sessions"), "pi"),
        (home.join(".omp").join("agent").join("sessions"), "omp"),
        (home.join(".claude").join("projects"), "claude"),
        (home.join(".gemini").join("antigravity-cli").join("brain"), "agy"),
    ]
}

fn collect_jsonl(dir: &Path, depth: usize, max_depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if depth < max_depth && !path.is_symlink() {
                collect_jsonl(&path, depth + 1, max_depth, out);
            }
        } else if !path.is_symlink() && path.extension().and_then(|e| e.to_str()) == Some("jsonl") {
            out.push(path);
        }
    }
}

/// Fast path for agy: jump straight to `brain/<id>/.system_generated/logs/transcript.jsonl`
/// without recursively walking `chunks/` and sort by mtime descending, keeping the most
/// recent 200 sessions so cold scans across 800+ conversations stay instant.
fn collect_agy_transcripts(root: &Path, limit: usize, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    let mut ranked: Vec<(u128, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let path = dir
            .join(".system_generated")
            .join("logs")
            .join("transcript.jsonl");
        let Ok(meta) = std::fs::metadata(&path) else {
            continue;
        };
        if meta.is_file() {
            ranked.push((mtime_ms(&meta), path));
        }
    }
    ranked.sort_by(|a, b| b.0.cmp(&a.0));
    let cap = if limit > 0 { limit.min(200) } else { 200 };
    ranked.truncate(cap);
    out.extend(ranked.into_iter().map(|(_, p)| p));
}

fn is_swarm_group_chat_text(text: &str) -> bool {
    text.lines().any(|line| {
        let trimmed = line.trim_start();
        trimmed.starts_with("<!-- astrism:swarm-room")
            || trimmed.starts_with("你在 Swarm 多 Agent 群聊「")
            || (trimmed.starts_with("你是 ") && trimmed.contains("你在 Swarm 多 Agent 群聊「"))
    })
}

fn is_swarm_first_user_message(text: &str) -> bool {
    let trimmed = text.trim();
    !trimmed.is_empty()
        && !is_noise_user_text(trimmed)
        && !is_compaction_text(trimmed)
        && is_swarm_group_chat_text(trimmed)
}

fn user_title(text: &str) -> String {
    let cleaned = crate::plugins::mirage::strip_injected_memory_blocks(text);
    let text = cleaned.trim();
    if is_noise_user_text(text) || is_compaction_text(text) {
        return String::new();
    }
    // Keep attachment paths and response annotations out of sidebar titles.
    if text.starts_with("# Files mentioned by the user:") || text.starts_with("# Response annotations:") {
        return text.split_once("\n## My request:")
            .map(|(_, request)| title_from_text(request))
            .unwrap_or_default();
    }
    title_from_text(text)
}

fn title_from_text(text: &str) -> String {
    let first = text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    let clean: String = first.chars().take(64).collect();
    if clean.is_empty() {
        return String::new();
    }
    if first.chars().count() > 64 {
        format!("{clean}…")
    } else {
        clean
    }
}

fn peek_history(path: &Path, agent: &str, mtime: u128) -> Option<HistorySession> {
    let file = File::open(path).ok()?;
    let mut reader = BufReader::new(file);
    let mut row = read_history_head(&mut reader, path, agent, mtime)?;
    if agent == "claude" && row.origin.sidechain {
        identity::read_claude_label(&mut row, path);
    }
    let mut file = reader.into_inner();
    row.last_message = read_tail_from_file(&mut file, MAX_LAST_MESSAGE_BYTES)
        .ok()
        .and_then(|tail| extract_last_assistant_message(agent, &tail));
    Some(row)
}

fn read_history_head(reader: impl BufRead, path: &Path, agent: &str, mtime: u128) -> Option<HistorySession> {
    let mut session_id = String::new();
    let mut cwd = String::new();
    let mut model: Option<String> = None;
    let mut title = String::new();
    let mut created_at = None;
    let mut branch = None;
    let mut history_base = None;
    let mut forked_from = None;

    let mut parent_thread = None;
    let mut origin = identity::Origin::default();
    let mut member_name = None;
    // Pi and OMP can create a transcript before the first message. Only
    // discard one when we reach EOF having seen exclusively setup records.
    let mut setup_only = matches!(agent, "pi" | "omp");
    // Bound the head scan by bytes: codex lines can be multi-MB system prompts.
    let mut budget: usize = 256 * 1024;
    for (idx, line) in reader.lines().enumerate() {
        if idx > 600 || budget == 0 {
            setup_only = false;
            break;
        }
        let line = line.ok()?;
        budget = budget.saturating_sub(line.len() + 1);
        let Ok(value) = serde_json::from_str::<Value>(&line) else {
            setup_only = false;
            continue;
        };
        if created_at.is_none() {
            created_at = event_time_ms(&value["timestamp"]);
        }
        if branch.is_none() {
            branch = value["gitBranch"].as_str().or_else(|| value["git"]["branch"].as_str())
                .filter(|s| !s.trim().is_empty()).map(str::to_owned);
        }
        match agent {
            "agy" => {
                if session_id.is_empty() {
                    if let Some(id) = agy_session_id_from_path(path) {
                        session_id = id;
                    }
                }
                if cwd.is_empty() {
                    if let Some(c) = value["cwd"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                        cwd = c.to_string();
                    } else if value["type"].as_str() == Some("SYSTEM_MESSAGE") {
                        if let Some(c) = value["content"].as_str().and_then(extract_agy_workspace_cwd) {
                            cwd = c;
                        }
                    }
                }
                if created_at.is_none() {
                    created_at = event_time_ms(&value["created_at"]);
                }
                if model.is_none() {
                    model = value["model"]
                        .as_str()
                        .filter(|s| !s.trim().is_empty())
                        .map(str::to_string);
                }
                if title.is_empty() && value["type"].as_str() == Some("USER_INPUT") {
                    if let Some(content) = value["content"].as_str() {
                        let user_text = extract_agy_user_text(content);
                        if is_swarm_first_user_message(&user_text) {
                            return None;
                        }
                        title = user_title(&user_text);
                    }
                }
            }
            "codex" => match value["type"].as_str() {
                // Spawned threads may contain a copy of the parent's session_meta.
                // Only the outer header describes this transcript.
                Some("session_meta") if session_id.is_empty() => {
                    let payload = &value["payload"];
                    origin.astrism = payload["originator"] == "astrism";
                    created_at = event_time_ms(&payload["timestamp"]).or(created_at);
                    branch = payload["git"]["branch"].as_str().filter(|s| !s.trim().is_empty())
                        .map(str::to_owned).or(branch);
                    history_base = serde_json::from_value(payload["history_base"].clone()).ok();
                    forked_from = payload["forked_from_id"].as_str().map(str::to_owned);
                    let sub = &payload["source"]["subagent"];
                    if sub["other"] == "guardian" || payload["thread_source"] == "guardian_review" {
                        return None;
                    }
                    let spawn = &sub["thread_spawn"];
                    if !sub.is_null() || payload["subagent_history_start_ordinal"].is_number()
                        || payload["source"] == "subagent" || payload["thread_source"] == "subagent" {
                        parent_thread = spawn["parent_thread_id"].as_str()
                            .or_else(|| payload["parent_thread_id"].as_str())
                            .or_else(|| payload["forked_from_id"].as_str()).map(str::to_owned);
                        member_name = spawn["agent_path"].as_str()
                            .or_else(|| payload["agent_path"].as_str())
                            .or_else(|| spawn["agent_nickname"].as_str())
                            .or_else(|| sub["other"].as_str()).map(str::to_owned);
                    }
                    if parent_thread.is_some() && payload["subagent_history_start_ordinal"].is_number() {
                        // Inherited messages describe the parent's task.
                        title = member_name.clone().unwrap_or_else(|| "子代理".into());
                    }
                    session_id = payload["id"]
                        .as_str()
                        .or_else(|| payload["session_id"].as_str())
                        .unwrap_or("")
                        .to_string();
                    cwd = payload["cwd"].as_str().unwrap_or("").to_string();
                }
                Some("turn_context") => {
                    if model.is_none() {
                        model = value["payload"]["model"].as_str().map(str::to_string);
                    }
                }
                Some("response_item") => {
                    let payload = &value["payload"];
                    if title.is_empty()
                        && payload["type"].as_str() == Some("message")
                        && payload["role"].as_str() == Some("user")
                    {
                        let user_text = content_text(&payload["content"]);
                        if is_swarm_first_user_message(&user_text) {
                            return None;
                        }
                        title = user_title(&user_text);
                    }
                }
                _ => {}
            },
            _ => {
                setup_only &= matches!(value["type"].as_str(),
                    Some("session" | "title" | "model_change" | "thinking_level_change"));
                if agent == "claude" {
                    origin.observe_claude(&value);
                    if parent_thread.is_none() {
                        parent_thread = value["parentSessionId"].as_str()
                            .or_else(|| value["parent_session_id"].as_str())
                            .filter(|s| !s.is_empty()).map(str::to_owned);
                    }
                    if origin.sidechain && member_name.is_none() {
                        member_name = value["agentId"].as_str().map(str::to_owned);
                    }
                }
                if session_id.is_empty() {
                    if let Some(id) = value["id"].as_str() {
                        if value["type"].as_str() == Some("session") {
                            session_id = id.to_string();
                        }
                    }
                    if let Some(sid) = value["sessionId"].as_str() {
                        session_id = sid.to_string();
                    }
                }
                if cwd.is_empty() {
                    if let Some(c) = value["cwd"].as_str() {
                        cwd = c.to_string();
                    }
                }
                if model.is_none() {
                    model = model_selector(&value).or_else(|| model_selector(&value["message"]));
                }
                if title.is_empty() && value["type"].as_str() == Some("message") && !is_compaction_record(&value) {
                    let role = value["message"]["role"].as_str().unwrap_or("");
                    if role == "user" {
                        let user_text = content_text(&value["message"]["content"]);
                        if is_swarm_first_user_message(&user_text) {
                            return None;
                        }
                        title = user_title(&user_text);
                    }
                }
                if title.is_empty() && value["type"].as_str() == Some("user") && value["isMeta"] != true && !is_compaction_record(&value) {
                    let user_text = content_text(&value["message"]["content"]);
                    if is_swarm_first_user_message(&user_text) {
                        return None;
                    }
                    title = user_title(&user_text);
                }
            }
        }
        if !session_id.is_empty() && !cwd.is_empty() && !title.is_empty() && model.is_some() {
            break;
        }
    }

    if setup_only {
        return None;
    }
    if session_id.is_empty() {
        session_id = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string();
    }
    if title.is_empty() {
        title = member_name.clone().unwrap_or_else(|| "未命名会话".into());
    }
    Some(HistorySession {
        parent_thread, origin, managed_id: None, member_name, children: Vec::new(), forked_from, previous: Vec::new(),
        id: format!("{agent}:{}", path.to_string_lossy()),
        agent: agent.to_string(),
        session_id,
        title,
        cwd,
        updated_at: mtime as u64,
        created_at: created_at.unwrap_or(mtime as u64),
        branch,
        history_base,
        model,
        last_message: None,
        path: path.to_string_lossy().into_owned(),
    })
}

// Claude sidechains share the parent's sessionId. Pi and OMP store
// child transcripts below a directory named after the parent file.
fn group_members(rows: Vec<HistorySession>) -> Vec<HistorySession> {
    let mut ids = HashMap::new();
    let mut files = HashMap::new();
    for (i, row) in rows.iter().enumerate() {
        if row.agent == "codex" {
            // The scan is newest first. Only the newest segment owns the
            // children, even when older segments carry the same thread ID.
            ids.entry(row.session_id.clone()).or_insert(i);
        } else {
            files.insert(PathBuf::from(&row.path).with_extension(""), i);
        }
    }
    let claude = identity::ClaudeParents::index(&rows);
    let parents: Vec<_> = rows.iter().map(|row| {
        if row.agent == "codex" {
            return row.parent_thread.as_ref().and_then(|id| ids.get(id)).copied();
        }
        Path::new(&row.path).ancestors().skip(1).find_map(|dir| files.get(dir).copied())
            .or_else(|| claude.parent(row))
    }).collect();
    let mut rows: Vec<_> = rows.into_iter().map(Some).collect();
    let mut links = Vec::new();
    for (index, parent) in parents.iter().enumerate() {
        let Some(parent) = *parent else { continue };
        let mut depth = 1;
        let mut cursor = parent;
        while let Some(next) = parents[cursor] {
            depth += 1;
            if depth > 32 { break; }
            cursor = next;
        }
        if depth <= 32 { links.push((depth, index, parent)); }
    }
    links.sort_by_key(|&(depth, _, _)| std::cmp::Reverse(depth));
    for (_, index, parent) in links {
        let mut child = rows[index].take().unwrap();
        if child.member_name.is_none() && child.agent == "omp" {
            child.member_name = Path::new(&child.path).file_stem().and_then(|v| v.to_str()).map(str::to_owned);
        }
        rows[parent].as_mut().unwrap().children.push(child);
    }
    rows.into_iter().flatten().collect()
}

// Codex appends renames to its index without necessarily touching the rollout.
// Apply names after the metadata cache lookup, keyed by the native ID only.
fn codex_thread_names(index: &str) -> HashMap<String, String> {
    let mut names = HashMap::new();
    for line in index.lines() {
        let Ok(value) = serde_json::from_str::<Value>(line) else { continue };
        let Some(id) = value["id"].as_str() else { continue };
        let Some(name) = value["thread_name"].as_str() else { continue };
        let name = title_from_text(name);
        if name.is_empty() || name == id {
            names.remove(id);
        } else {
            names.insert(id.to_owned(), name);
        }
    }
    names
}

/// Use existing transcript metadata only; no directory traversal, transcript
/// reads, or refresh. Scope the predicate before cloning. Callers must label
/// this as a cache, not an exhaustive or live inventory.
pub(super) fn cached_history_sessions(
    matches: impl Fn(&HistorySession) -> bool,
    limit: usize,
) -> Vec<HistorySession> {
    let Ok(cache) = META_CACHE.lock() else { return Vec::new(); };
    let mut rows: Vec<_> = cache.values()
        .map(|(_, entry)| entry)
        .filter(|entry| !is_internal_session_cwd(&entry.cwd) && matches(entry))
        .collect();
    rows.sort_by(|a,b| b.updated_at.cmp(&a.updated_at));
    rows.into_iter().take(limit).cloned().collect()
}

/// List past conversations from every installed agent's session store.
pub fn list_history_sessions(agent_filter: Option<&str>, limit: usize) -> Vec<HistorySession> {
    list_managed_history(agent_filter, limit, |_| {})
}

pub(super) fn list_managed_history(
    agent_filter: Option<&str>,
    limit: usize,
    associate: impl FnOnce(&mut [HistorySession]),
) -> Vec<HistorySession> {
    let filter = agent_filter.map(|s| {
        let trimmed = s.trim();
        crate::plugins::agents::canonical_key(trimmed)
            .map(str::to_string)
            .unwrap_or_else(|| trimmed.to_lowercase())
    });
    let mut found: Vec<HistorySession> = Vec::new();
    for (root, agent) in session_roots() {
        if let Some(f) = filter.as_deref() {
            if !f.is_empty() && f != agent {
                continue;
            }
        }
        if !root.is_dir() {
            continue;
        }
        let names = if agent == "codex" {
            read_tail(&root.with_file_name("session_index.jsonl"), MAX_DETAIL_BYTES)
                .map(|text| codex_thread_names(&text))
                .unwrap_or_default()
        } else {
            HashMap::new()
        };
        let mut files = Vec::new();
        if agent == "agy" {
            collect_agy_transcripts(&root, limit, &mut files);
        } else {
            let max_depth = if agent == "codex" { 4 } else { 8 };
            collect_jsonl(&root, 0, max_depth, &mut files);
        }
        for path in files {
            let name = path.file_name().and_then(|v| v.to_str()).unwrap_or("");
            if (agent == "agy" && name != "transcript.jsonl")
                || (agent == "omp" && name == "changes.jsonl")
                || (agent == "claude" && path.components().any(|c| c.as_os_str() == "subagents") && !name.starts_with("agent-"))
                || (agent == "pi" && path.components().any(|c| c.as_os_str() == "subagent-artifacts")) {
                continue;
            }
            let Ok(meta) = std::fs::metadata(&path) else {
                continue;
            };
            let mtime = mtime_ms(&meta);
            let cached = META_CACHE
                .lock()
                .ok()
                .and_then(|c| c.get(&path).cloned());
            let mut entry = match cached {
                Some((cached_mtime, entry)) if cached_mtime == mtime => entry,
                _ => match peek_history(&path, agent, mtime) {
                    Some(entry) => {
                        if let Ok(mut guard) = META_CACHE.lock() {
                            guard.insert(path.clone(), (mtime, entry.clone()));
                        }
                        entry
                    }
                    None => continue,
                },
            };
            if is_internal_session_cwd(&entry.cwd) {
                continue;
            }
            if let Some(name) = names.get(&entry.session_id) {
                entry.title.clone_from(name);
            }
            found.push(entry);
        }
    }
    found.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    // Use a current registry snapshot even when the walk started before
    // the first native ID arrived. Keep these links out of the file cache.
    associate(&mut found);
    let mut found = group_members(found);
    link_segments(&mut found);
    if filter.as_deref().unwrap_or("").is_empty() {
        message_pages::index(&found);
    }
    if limit > 0 && found.len() > limit {
        found.truncate(limit);
    }
    found
}

fn normalize_fs_path(path: &Path) -> String {
    let resolved = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    resolved
        .to_string_lossy()
        .replace('\\', "/")
        .to_lowercase()
}

/// Agent that owns a session file, refusing paths outside the session roots.
pub fn session_agent_for_path(path: &Path) -> Option<&'static str> {
    let candidate = normalize_fs_path(path);
    for (root, agent) in session_roots() {
        let root_norm = normalize_fs_path(&root);
        if candidate.starts_with(&format!("{root_norm}/")) {
            return Some(agent);
        }
    }
    None
}

/// Delete a stored history transcript file, refusing paths outside the session roots.
pub fn delete_history_session(path: &Path) -> Result<(), String> {
    if session_agent_for_path(path).is_none() {
        return Err("只能删除 agent 会话目录下的转录文件".to_string());
    }
    std::fs::remove_file(path).map_err(|e| format!("删除失败: {e}"))?;
    if let Ok(mut guard) = META_CACHE.lock() {
        guard.remove(path);
    }
    Ok(())
}

/// Identity needed to continue a stored session from its transcript file.
#[derive(Debug, Clone)]
pub struct SessionTarget {
    pub agent: String,
    pub session_id: String,
    pub cwd: String,
    pub model: Option<String>,
    pub title: String,
}

pub fn session_target(path: &Path) -> Option<SessionTarget> {
    let agent = session_agent_for_path(path)?;
    let meta = peek_history(path, agent, mtime_ms(&std::fs::metadata(path).ok()?))?;
    Some(SessionTarget {
        agent: meta.agent,
        session_id: meta.session_id,
        cwd: meta.cwd,
        model: meta.model,
        title: meta.title,
    })
}

/// The first read fixes a byte boundary. Loading an older slice must not pull
/// in new turns already rendered from this window's in-memory send log.
#[derive(serde::Serialize)]
pub struct HistoryPage {
    pub snapshot_end: u64,
    pub byte_clipped: bool,
    pub next_limit: Option<usize>,
}

const MAX_PAGE_TURNS: usize = MAX_TURNS * 3;

fn read_history_slice(
    input: &mut (impl Read + Seek),
    boundary: Option<u64>,
    max_bytes: u64,
) -> Option<(String, u64, bool)> {
    let len = input.seek(SeekFrom::End(0)).ok()?;
    let end = boundary.unwrap_or(len);
    if end > len { return None; }
    let start = end.saturating_sub(max_bytes);
    // Check the preceding byte so an aligned first line survives clipping.
    let offset = start.saturating_sub(1);
    input.seek(SeekFrom::Start(offset)).ok()?;
    let mut bytes = Vec::with_capacity((end - offset) as usize);
    input.take(end - offset).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 != end - offset { return None; }
    let skip = if start == 0 { 0 } else { bytes.iter().position(|&b| b == b'\n')? + 1 };
    Some((String::from_utf8_lossy(&bytes[skip..]).into_owned(), end, start > 0))
}

fn read_with_history(
    path: &Path, snapshot_end: Option<u64>, max_bytes: u64, previous: &[HistorySpan],
    validate: impl Fn(&Path) -> bool,
) -> Option<(String, u64, bool)> {
    let (text, end, mut clipped) = read_history_slice(&mut File::open(path).ok()?, snapshot_end, max_bytes)?;
    if previous.is_empty() || clipped { return Some((text,end,clipped)); }
    let mut remaining = max_bytes.saturating_sub(text.len() as u64);
    let mut parts = vec![text];
    for span in previous {
        if clipped || remaining <= 1 { clipped = true; break; }
        // Spans come from the verified in-memory scan, never from a client
        // supplied path. Recheck the root against symlink replacements.
        let prior = Path::new(span.id.strip_prefix("codex:")?);
        if !validate(prior) { return None; }
        let mut file = File::open(prior).ok()?;
        let Some((prefix,_,cut)) = read_history_slice(&mut file,Some(span.before),remaining-1) else {
            clipped = true;
            break;
        };
        remaining = remaining.saturating_sub(prefix.len() as u64 + 1);
        parts.push(prefix);
        clipped = cut;
    }
    parts.reverse();
    Some((parts.join("\n"),end,clipped))
}

pub fn load_session_path(
    path: &Path,
    limit: Option<usize>,
    snapshot_end: Option<u64>,
) -> Option<(PaneTranscript, HistoryPage)> {
    let agent = session_agent_for_path(path)?;
    if path.extension()?.to_str()? != "jsonl" { return None; }
    let meta = peek_history(path, agent, mtime_ms(&std::fs::metadata(path).ok()?))?;
    // When `limit` is None (default initial open), load the full conversation without
    // truncating to 400 turns; explicit `limit: Some(n)` keeps bounded paging.
    let effective_limit = limit.map(|n| n.clamp(MAX_TURNS, MAX_PAGE_TURNS));
    let max_bytes = effective_limit
        .map(|n| MAX_DETAIL_BYTES.min(4 * 1024 * 1024 * n.div_ceil(MAX_TURNS) as u64))
        .unwrap_or(MAX_DETAIL_BYTES);
    let previous = if agent == "codex" && meta.history_base.is_some() && meta.parent_thread.is_none() {
        list_history_sessions(Some("codex"),0).into_iter()
            .find(|r| r.id == meta.id).map(|r| r.previous).unwrap_or_default()
    } else { Vec::new() };
    let read_path = if agent == "agy" {
        agy_preferred_transcript_path(path)
    } else {
        path.to_path_buf()
    };
    let (text, end, byte_clipped) = read_with_history(&read_path, snapshot_end, max_bytes, &previous,
        |p| session_agent_for_path(p) == Some("codex"))?;
    let mut parsed = parse_for(agent, &text);
    let total = parsed.turns.len();
    if total == 0 { return None; }
    if let Some(cap) = effective_limit {
        if total > cap {
            parsed.turns.drain(0..total - cap);
        }
    }
    let activity = activity_of(&parsed.turns, None);
    let more = effective_limit
        .is_some_and(|cap| (byte_clipped || total > cap) && cap < MAX_PAGE_TURNS);
    let transcript = PaneTranscript {
        source: agent.to_string(),
        session_id: Some(meta.session_id),
        path: path.to_path_buf(),
        detail: HerdrConversationDetail {
            id: String::new(),
            title: meta.title,
            agent_type: agent.to_string(),
            model: parsed.model.or(meta.model),
            total_turns: total,
            turns: parsed.turns,
        },
        activity,
    };
    let page = HistoryPage {
        snapshot_end: end,
        byte_clipped,
        next_limit: more
            .then(|| effective_limit.map(|cap| (cap + MAX_TURNS).min(MAX_PAGE_TURNS)))
            .flatten(),
    };
    Some((transcript, page))
}

// Compare filenames rather than joining the session id as a path component.
fn claude_file_matches(path: &Path, sid: &str) -> bool {
    path.extension().and_then(|s| s.to_str()) == Some("jsonl")
        && path.file_stem().and_then(|s| s.to_str()) == Some(sid)
}

/// Panel-owned conversations require a verified identifier. Never borrow the
/// newest conversation in the same folder, even when a legacy row has no id.
pub fn load_chat_session_history(
    agent: &str,
    cwd: &str,
    agent_session_id: Option<&str>,
    _created_ms: u64,
    limit: Option<usize>,
    snapshot_end: Option<u64>,
) -> Option<(PaneTranscript, HistoryPage)> {
    let sid = agent_session_id.map(str::trim).filter(|s| !s.is_empty())?;
    let load_matching = |path: &Path| {
        let (transcript, page) = load_session_path(path, limit, snapshot_end)?;
        (transcript.session_id.as_deref() == Some(sid)).then_some((transcript, page))
    };
    let agent = crate::plugins::agents::canonical_key(agent).unwrap_or(agent);
    if agent == "codex" {
        if sid.starts_with("hub-") { return None; }
        // A resumed thread can have newer segments days after creation.
        // Use the same cached, newest-first index as the sidebar.
        let entry = list_history_sessions(Some("codex"), 0)
            .into_iter().find(|row| row.session_id == sid)?;
        return load_matching(Path::new(&entry.path));
    }
    let home = home_dir()?;
    if agent == "agy" {
        if !is_safe_agy_session_id(sid) {
            return None;
        }
        let path = home
            .join(".gemini")
            .join("antigravity-cli")
            .join("brain")
            .join(sid)
            .join(".system_generated")
            .join("logs")
            .join("transcript.jsonl");
        if path.is_file() {
            return load_matching(&path);
        }
        return None;
    }
    if agent == "claude" {
        let dir = home.join(".claude").join("projects").join(claude_slug(cwd));
        for entry in std::fs::read_dir(dir).ok()?.flatten() {
            let path = entry.path();
            if claude_file_matches(&path, sid) {
                return load_matching(&path);
            }
        }
        return None;
    }
    let roots = match agent {
        "omp" => [".omp", ".pi"],
        "pi" => [".pi", ".omp"],
        _ => return None,
    };
    let suffix = format!("_{sid}.jsonl");
    for root in roots {
        for slug in [pi_slug(cwd), pi_home_slug(cwd).unwrap_or_default()] {
            if slug.is_empty() { continue; }
            let dir = home.join(root).join("agent").join("sessions").join(slug);
            let Ok(entries) = std::fs::read_dir(dir) else { continue };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.ends_with(&suffix)) {
                    if let Some(result) = load_matching(&path) {
                        return Some(result);
                    }
                }
            }
        }
    }
    None
}

#[cfg(test)]
pub(crate) fn check_fixture_fork(root: &Path, parent: &str, child: &str) {
    let mut files = Vec::new();
    collect_jsonl(root, 0, 6, &mut files);
    let mut rows: Vec<_> = files.iter().filter_map(|p| peek_history(p,"codex",0)).collect();
    link_segments(&mut rows);
    let mut hit = false;
    for file in files {
        let Some(info) = peek_history(&file, "codex", 0) else { continue; };
        if info.session_id != child { continue; }
        let parsed = parse_codex(&read_tail(&file, MAX_DETAIL_BYTES).unwrap());
        let inline = parsed.turns.iter().any(|t| t.role == "user");
        let inherited = info.history_base.as_ref().is_some_and(|base| base.thread_id == parent && base.end_byte_offset > 0);
        eprintln!("Codex fixture child: inline messages={inline}, linked history={inherited}");
        assert!(inline || inherited);
        let item = rows.iter().find(|r| r.session_id == child).unwrap();
        let (merged,_,_) = read_with_history(&file,None,MAX_DETAIL_BYTES,&item.previous,
            |p| p.starts_with(root)).unwrap();
        assert!(parse_codex(&merged).turns.iter().any(|t| t.role == "user"),
            "missing fork context, parent={:?} expected={parent}",item.forked_from);
        assert!(info.parent_thread.is_none());
        hit = true;
    }
    assert!(hit, "fork did not persist a readable rollout");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn history_head(agent: &str, raw: &str) -> Option<HistorySession> {
        read_history_head(raw.as_bytes(), Path::new("fixture.jsonl"), agent, 42)
    }

    #[test]
    fn header_time_branch_and_fork_boundaries_are_not_guessed_from_mtime() {
        let raw = r#"{"type":"session_meta","payload":{"cwd":"D:/tcp","id":"branch","timestamp":"2026-01-02T03:04:05Z","forked_from_id":"root","git":{"branch":"test/a"},"history_base":{"thread_id":"root","end_byte_offset":42}}}"#;
        let branch = history_head("codex",raw).unwrap();
        assert_eq!(branch.created_at,1767323045000);
        assert_eq!(branch.branch.as_deref(),Some("test/a"));
        let root = HistorySession {session_id:"root".into(),id:"codex:root.jsonl".into(),
            path:"root.jsonl".into(),agent:"codex".into(),..Default::default()};
        let mut unrelated=branch.clone();
        unrelated.forked_from=None;
        let mut rows=vec![root,branch,unrelated];
        link_segments(&mut rows);
        assert_eq!(rows[1].previous[0].before,42);
        assert_eq!(rows[1].previous[0].id,"codex:root.jsonl");
        assert!(rows[2].previous.is_empty());
        let claude = history_head("claude",r#"{"type":"user","sessionId":"s","timestamp":1700000000,"gitBranch":"dev","message":{"content":"hello"}}"#).unwrap();
        assert_eq!(claude.branch.as_deref(),Some("dev"));
        assert_eq!(claude.created_at,1700000000000);
    }

    #[test]
    fn linked_history_read_stops_at_the_original_fork_offset() {
        let temp = std::env::temp_dir().join(format!("panel-history-{}-{}",std::process::id(),crate::models::now_ms()));
        std::fs::create_dir(&temp).unwrap();
        let first = temp.join("a.jsonl");
        let second = temp.join("b.jsonl");
        std::fs::write(&first,"earlier\nlater\n").unwrap();
        std::fs::write(&second,"child\nappended\n").unwrap();
        let refs = [HistorySpan {id:format!("codex:{}",first.display()),before:8}];
        let (combined,end,cut) = read_with_history(&second,Some(6),1024,&refs,|p|p==first).unwrap();
        assert_eq!(combined,"earlier\n\nchild\n");
        assert_eq!(end,6);
        assert!(!cut);
        assert!(read_with_history(&second,Some(6),1024,&refs,|_|false).is_none());
        std::fs::remove_file(first).unwrap();
        std::fs::remove_file(second).unwrap();
        std::fs::remove_dir(temp).unwrap();
    }

    #[test]
    fn codex_index_uses_the_latest_name_per_thread() {
        let names = codex_thread_names(r#"{"id":"a","thread_name":"旧标题"}
{"id":"b","thread_name":"旧标题"}
{"id":"a","thread_name":"整理实验结果"}
{"id":"b","thread_name":""}
{"id":"c","thread_name":"c"}
{"id":"a","thread_name":"unfinished"#);
        assert_eq!(names.len(), 1);
        assert_eq!(names["a"], "整理实验结果");
    }

    #[test]
    fn guardian_metadata_is_not_conversation_history() {
        for meta in [
            r#"{"type":"session_meta","payload":{"id":"review","source":{"subagent":{"other":"guardian"}}}}"#,
            r#"{"type":"session_meta","payload":{"id":"review","thread_source":"guardian_review"}}"#,
        ] {
            assert!(history_head("codex", meta).is_none());
            let with_history = format!("{meta}\n{}", r#"{"type":"response_item","payload":{"type":"message","role":"user","content":"The following is the Codex agent history..."}}"#);
            assert!(history_head("codex", &with_history).is_none());
        }
        // Quoting an approval message in a real chat must not hide it.
        let user = history_head("codex", r#"{"type":"session_meta","payload":{"id":"visible","source":"vscode"}}
{"type":"response_item","payload":{"type":"message","role":"user","content":"The following is the Codex agent history..."}}"#).unwrap();
        assert!(user.title.starts_with("The following"));
    }

    #[test]
    fn codex_inherited_history_cannot_replace_the_outer_header() {
        let root = history_head("codex", r#"{"type":"session_meta","payload":{"id":"a","cwd":"project"}}"#).unwrap();
        let child = history_head("codex", r#"{"type":"session_meta","payload":{"id":"b","cwd":"worktree","source":{"subagent":{"thread_spawn":{"parent_thread_id":"a","agent_path":"/root/reviewer"}}},"subagent_history_start_ordinal":3}}
{"type":"session_meta","payload":{"id":"a","cwd":"project","source":{"subagent":{"thread_spawn":{"parent_thread_id":"older"}}}}}
{"type":"response_item","payload":{"type":"message","role":"user","content":"parent prompt"}}"#).unwrap();
        let fork = history_head("codex", r#"{"type":"session_meta","payload":{"id":"fork","cwd":"project","forked_from_id":"a","source":"vscode"}}"#).unwrap();
        assert_eq!(child.session_id, "b");
        assert_eq!(child.cwd, "worktree");
        assert_eq!(child.title, "/root/reviewer");
        assert!(fork.parent_thread.is_none());
        let rows = group_members(vec![root, child, fork]);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].children[0].session_id, "b");
        assert_eq!(rows[1].session_id, "fork");
    }

    #[test]
    fn codex_children_follow_the_latest_segment() {
        let root = history_head("codex", r#"{"type":"session_meta","payload":{"id":"a"}}"#).unwrap();
        let mut newest = root.clone();
        newest.path = "recent.jsonl".into();
        newest.updated_at += 1;
        let child = history_head("codex", r#"{"type":"session_meta","payload":{"id":"b","thread_source":"subagent","parent_thread_id":"a"}}"#).unwrap();
        let rows = group_members(vec![newest, root, child]);
        assert_eq!(rows[0].path, "recent.jsonl");
        assert_eq!(rows[0].children[0].session_id, "b");
        assert!(rows[1].children.is_empty());
    }

    #[test]
    fn sidebar_titles_use_the_request_and_keep_real_messages() {
        assert_eq!(user_title("# Files mentioned by the user:\r\n## file.pdf\r\n## My request:\r\n解释这份报告"), "解释这份报告");
        assert_eq!(user_title("# Response annotations:\ntext\n## My request:\n继续整理"), "继续整理");
        assert_eq!(user_title("正常标题\n## My request:\n正文"), "正常标题");
        let setup = r#"{"type":"title","title":""}
{"type":"session","id":"opaque-id","cwd":"project"}
{"type":"model_change","model":"some-model"}
{"type":"thinking_level_change","thinkingLevel":"high"}"#;
        for agent in ["pi", "omp"] {
            assert!(history_head(agent, setup).is_none());
            let raw = format!("{setup}\n{}", r#"{"type":"message","message":{"role":"user","content":"run"}}"#);
            assert_eq!(history_head(agent, &raw).unwrap().title, "run");
            let image = format!("{setup}\n{}", r#"{"type":"message","message":{"role":"user","content":[{"type":"image"}]}}"#);
            let row = history_head(agent, &image).unwrap();
            assert_eq!(row.title, "未命名会话");
            assert_eq!(row.session_id, "opaque-id");
        }
    }

    #[test]
    fn members_follow_native_parent_identity() {
        fn row(agent: &str, path: &str, id: &str, parent: Option<&str>) -> HistorySession {
            HistorySession { agent: agent.into(), path: path.into(), session_id: id.into(),
                parent_thread: parent.map(str::to_owned), ..Default::default() }
        }
        for (agent, path) in [
            ("pi", "project/root/run-abc/run-0/session.jsonl"),
            ("omp", "project/root/Reviewer.jsonl"),
            ("claude", "project/root/subagents/workflows/wf-1/agent-abc.jsonl"),
        ] {
            let child_id = if agent == "claude" { "root" } else { "child" };
            let roots = group_members(vec![
                row(agent, path, child_id, None),
                row(agent, "project/root.jsonl", "root", None),
                row(agent, "project/fork.jsonl", "fork", None),
            ]);
            assert_eq!(roots.len(), 2);
            assert_eq!(roots[0].children[0].path, path);
            assert!(roots[1].children.is_empty());
        }
        let roots = group_members(vec![
            row("codex", "c", "c", Some("b")),
            row("codex", "a", "a", None),
            row("codex", "b", "b", Some("a")),
            row("codex", "orphan", "d", Some("missing")),
        ]);
        assert_eq!(roots.len(), 2);
        assert_eq!(roots[0].children[0].children[0].session_id, "c");
    }

    #[test]
    #[ignore = "reads local agent stores"]
    fn local_member_scan() {
        let rows = list_history_sessions(None, 0);
        for agent in ["codex","omp","claude","pi"] {
            let roots: Vec<_> = rows.iter().filter(|r| r.agent == agent).collect();
            let children: Vec<_> = roots.iter().flat_map(|r| r.children.iter()).collect();
            println!("{agent}: {} roots, {} direct children",roots.len(),children.len());
            assert!(!roots.iter().any(|r| r.path.ends_with("changes.jsonl")));
            let readable = children.iter().filter(|child| load_session_path(Path::new(&child.path), None, None).is_some()).count();
            println!("{agent}: {readable} readable");
            assert!(children.is_empty() || readable > 0);
        }
    }

    #[test]
    fn history_pages_hold_the_initial_end_even_after_new_turns() {
        use std::io::Cursor;
        let old = "一\n二\n三\n".as_bytes();
        let mut bytes = old.to_vec();
        let (last, end, clipped) = read_history_slice(&mut Cursor::new(&bytes), None, 4).unwrap();
        assert_eq!(last, "三\n");
        assert!(clipped);
        bytes.extend("新\n".as_bytes());
        let (more, _, clipped) = read_history_slice(&mut Cursor::new(&bytes), Some(end), 10).unwrap();
        assert_eq!(more, "二\n三\n");
        assert!(clipped);
        let (all, _, clipped) = read_history_slice(&mut Cursor::new(&bytes), Some(end), 30).unwrap();
        assert_eq!(all.as_bytes(), old);
        assert!(!clipped);
        assert!(read_history_slice(&mut Cursor::new(b"x"), Some(end), 10).is_none());
    }

    #[test]
    fn panel_recovery_never_guesses_a_sibling_history() {
        assert!(load_chat_session_history("omp", "D:/demo", None, 0, None, None).is_none());
        assert!(load_chat_session_history("codex", "D:/demo", Some("  "), 0, None, None).is_none());
        let file = Path::new("project/abc-123.jsonl");
        assert!(claude_file_matches(file, "abc-123"));
        assert!(!claude_file_matches(file, "abc"));
        assert!(!claude_file_matches(file, "../abc-123"));
        assert!(!claude_file_matches(Path::new("abc-123.txt"), "abc-123"));
    }



    #[test]
    fn omp_history_retains_full_model_selector() {
        let parsed = parse_pi(r#"{"type":"model_change","model":"magpie/route/model-name"}"#);
        assert_eq!(parsed.model.as_deref(), Some("magpie/route/model-name"));
        let resumed = parse_pi(r#"{"type":"model_change","model":"first/model"}
{"type":"message","message":{"role":"assistant","provider":"magpie","model":"route/second"}}"#);
        assert_eq!(resumed.model.as_deref(), Some("magpie/route/second"));
    }

    #[test]
    fn pi_slug_matches_observed_layout() {
        assert_eq!(pi_slug("D:\\code\\panel"), "--D--code-panel--");
        assert_eq!(
            pi_slug("C:\\Users\\Demo\\AppData\\Roaming\\app.codeg\\chat-sessions"),
            "--C--Users-Demo-AppData-Roaming-app.codeg-chat-sessions--"
        );
    }

    #[test]
    fn claude_slug_replaces_non_alphanumerics() {
        assert_eq!(claude_slug("C:\\code\\panel"), "C--code-panel");
    }

    #[test]
    fn parses_pi_tool_calls_and_results() {
        let raw = r#"{"type":"session","id":"s1","timestamp":"2026-01-01T00:00:00Z"}
{"type":"message","timestamp":"2026-01-01T00:00:01Z","message":{"role":"user","content":[{"type":"text","text":"hi"}]}}
{"type":"message","timestamp":"2026-01-01T00:00:02Z","message":{"role":"assistant","content":[{"type":"thinking","thinking":"plan"},{"type":"toolCall","id":"c1","name":"bash","arguments":{"command":"ls"}}]}}
{"type":"message","timestamp":"2026-01-01T00:00:03Z","message":{"role":"toolResult","toolCallId":"c1","toolName":"bash","content":[{"type":"text","text":"ok"}],"isError":false}}
{"type":"message","timestamp":"2026-01-01T00:00:04Z","message":{"role":"assistant","content":[{"type":"text","text":"done"}]}}"#;
        let parsed = parse_pi(raw);
        assert_eq!(parsed.session_id.as_deref(), Some("s1"));
        assert_eq!(parsed.turns.len(), 3);
        assert_eq!(parsed.turns[1].blocks[1].tool_use_id.as_deref(), Some("c1"));
        assert_eq!(parsed.turns[1].blocks[2].block_type, "tool_result");
        assert_eq!(activity_of(&parsed.turns, None), "done");
        assert_eq!(activity_of(&parsed.turns[..2], None), "working");
    }

    #[test]
    fn parses_codex_messages_and_skips_context_noise() {
        let raw = r#"{"type":"session_meta","payload":{"id":"cx1","cwd":"D:\\code\\panel"}}
{"type":"turn_context","payload":{"model":"gpt-6"}}
{"type":"response_item","timestamp":"2026-01-01T00:00:01Z","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"<environment_context>cwd</environment_context>"}]}}
{"type":"response_item","timestamp":"2026-01-01T00:00:02Z","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"fix it"}]}}
{"type":"response_item","timestamp":"2026-01-01T00:00:03Z","payload":{"type":"custom_tool_call","call_id":"call1","name":"exec","input":"ls"}}
{"type":"response_item","timestamp":"2026-01-01T00:00:04Z","payload":{"type":"custom_tool_call_output","call_id":"call1","output":[{"type":"input_text","text":"ok"}]}}"#;
        let parsed = parse_codex(raw);
        assert_eq!(parsed.session_id.as_deref(), Some("cx1"));
        assert_eq!(parsed.model.as_deref(), Some("gpt-6"));
        assert_eq!(parsed.turns.len(), 2);
        assert_eq!(parsed.turns[0].role, "user");
        assert_eq!(parsed.turns[1].blocks[0].block_type, "tool_use");
        assert_eq!(parsed.turns[1].blocks[1].block_type, "tool_result");
    }

    #[test]
    fn parses_claude_tool_use_and_result() {
        let raw = r#"{"type":"assistant","sessionId":"cl1","timestamp":"2026-01-01T00:00:01Z","message":{"role":"assistant","model":"opus","content":[{"type":"text","text":"checking"},{"type":"tool_use","id":"tu1","name":"Read","input":{"path":"a.rs"}}]}}
{"type":"user","timestamp":"2026-01-01T00:00:02Z","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"tu1","content":"file body","is_error":false}]}}"#;
        let parsed = parse_claude(raw);
        assert_eq!(parsed.session_id.as_deref(), Some("cl1"));
        assert_eq!(parsed.turns.len(), 1);
        assert_eq!(parsed.turns[0].blocks.len(), 3);
        assert_eq!(parsed.turns[0].blocks[2].output_preview.as_deref(), Some("file body"));
    }

    #[test]
    fn detects_agent_from_argv() {
        let term = serde_json::json!({"argv":["node","C:\\npm\\node_modules\\@earendil-works\\pi-coding-agent\\dist\\cli.js"]});
        assert_eq!(agent_key_for_terminal(&term), "pi");
        let term = serde_json::json!({"labels":{"agent":"codex"}});
        assert_eq!(agent_key_for_terminal(&term), "codex");
    }

    #[test]
    fn extracts_last_assistant_message_skipping_errors_tools_and_truncating() {
        let claude = [
            r#"{"type":"assistant","sessionId":"s1","message":{"role":"assistant","content":[{"type":"text","text":"第一步完成"}]}}"#,
            r#"{"type":"assistant","sessionId":"s1","message":{"role":"assistant","content":[{"type":"tool_use","id":"t1","name":"Bash","input":{}}]}}"#,
            r#"{"type":"assistant","sessionId":"s1","isApiErrorMessage":true,"message":{"role":"assistant","content":[{"type":"text","text":"API error"}]}}"#,
            r#"{"type":"assistant","sessionId":"s1","message":{"role":"assistant","content":[{"type":"thinking","thinking":"hmm"},{"type":"text","text":"   "}]}}"#,
            r#"{"type":"user","sessionId":"s1","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","content":"ignored"}]}}"#,
        ]
        .join("\n");
        assert_eq!(extract_last_assistant_message("claude", &claude).as_deref(), Some("第一步完成"));

        let long_reply = "字".repeat(260);
        let claude_long = format!(
            r#"{{"type":"assistant","message":{{"role":"assistant","content":[{{"type":"text","text":"  第一行\n\n  {long_reply}"}}]}}}}"#
        );
        let summary = extract_last_assistant_message("claude", &claude_long).unwrap();
        assert_eq!(summary.chars().count(), MAX_LAST_MESSAGE_CHARS);
        assert!(summary.starts_with("第一行 "));
        assert!(summary.ends_with('…'));

        let codex = [
            r#"{"type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"Codex   最终\n结论"}]}}"#,
            r#"{"type":"response_item","payload":{"type":"custom_tool_call","call_id":"c1","name":"exec","input":"ls"}}"#,
            r#"{"type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"c1","output":"ok"}}"#,
        ]
        .join("\n");
        assert_eq!(extract_last_assistant_message("codex", &codex).as_deref(), Some("Codex 最终 结论"));

        let pi = [
            r#"{"type":"message","message":{"role":"assistant","content":[{"type":"text","text":"Pi 正常回复"}]}}"#,
            r#"{"type":"message","message":{"role":"assistant","stopReason":"error","content":[{"type":"text","text":"boom"}]}}"#,
            r#"{"type":"message","message":{"role":"toolResult","content":[{"type":"text","text":"tool output"}]}}"#,
        ]
        .join("\n");
        assert_eq!(extract_last_assistant_message("pi", &pi).as_deref(), Some("Pi 正常回复"));
        assert!(extract_last_assistant_message("omp", &pi).as_deref() == Some("Pi 正常回复"));

        // End-to-end bounded tail read via peek_history reuses the file handle.
        let temp = std::env::temp_dir().join(format!("panel-last-msg-{}-{}", std::process::id(), crate::models::now_ms()));
        std::fs::create_dir_all(&temp).unwrap();
        let file = temp.join("agent-test.jsonl");
        let mut content = String::from(
            r#"{"type":"user","sessionId":"s1","isSidechain":true,"agentId":"a1","cwd":"D:/p","message":{"role":"user","content":"run task"}}"#,
        );
        content.push('\n');
        content.push_str(
            r#"{"type":"assistant","sessionId":"s1","isSidechain":true,"agentId":"a1","message":{"role":"assistant","content":[{"type":"text","text":"旧回复"}]}}"#,
        );
        content.push('\n');
        // Pad > 32 KiB with filler user lines so the old assistant message falls outside the tail window.
        let pad = format!(
            "{}\n",
            serde_json::json!({"type":"user","message":{"role":"user","content":"x".repeat(4096)}})
        );
        for _ in 0..10 {
            content.push_str(&pad);
        }
        content.push_str(
            r#"{"type":"assistant","sessionId":"s1","isSidechain":true,"agentId":"a1","message":{"role":"assistant","content":[{"type":"text","text":"最新有效回复"}]}}"#,
        );
        content.push('\n');
        std::fs::write(&file, content).unwrap();
        let row = peek_history(&file, "claude", 123).unwrap();
        assert_eq!(row.last_message.as_deref(), Some("最新有效回复"));
        let json = serde_json::to_value(&row).unwrap();
        assert_eq!(json["last_message"], "最新有效回复");

        let empty_row = HistorySession { last_message: None, ..Default::default() };
        assert!(serde_json::to_value(&empty_row).unwrap().get("last_message").is_none());

        let _ = std::fs::remove_dir_all(temp);
    }

    #[test]
    fn parses_compaction_summaries_across_agents_and_skips_in_titles_and_last_message() {
        // Claude: isCompactSummary, summary, compact_boundary, continuation text
        let claude = [
            r#"{"type":"user","sessionId":"c1","isCompactSummary":true,"message":{"role":"user","content":"summary one"}}"#,
            r#"{"type":"summary","sessionId":"c1","summary":"summary two"}"#,
            r#"{"type":"system","sessionId":"c1","subtype":"compact_boundary","compactMetadata":{"preTokens":12000}}"#,
            r#"{"type":"user","sessionId":"c1","message":{"role":"user","content":"This session is being continued from a previous conversation.\nSummary:\n1. Primary Request"}}"#,
            r#"{"type":"user","sessionId":"c1","message":{"role":"user","content":"真正的第一条提问"}}"#,
            r#"{"type":"assistant","sessionId":"c1","message":{"role":"assistant","content":[{"type":"text","text":"真实助手回复"}]}}"#,
        ]
        .join("\n");
        let parsed_claude = parse_claude(&claude);
        assert_eq!(parsed_claude.turns.iter().filter(|t| t.role == "compaction").count(), 4);
        assert_eq!(parsed_claude.turns[1].blocks[0].text.as_deref(), Some("summary two"));
        assert_eq!(parsed_claude.turns[2].blocks[0].text.as_deref(), Some("上下文已压缩"));
        assert_eq!(history_head("claude", &claude).unwrap().title, "真正的第一条提问");
        assert_eq!(extract_last_assistant_message("claude", &claude).as_deref(), Some("真实助手回复"));

        // Pi / OMP: compaction, branch_summary, compactionSummary, summary text
        let pi = [
            r#"{"type":"compaction","summary":"pi compacted"}"#,
            r#"{"type":"branch_summary","summary":"branch note"}"#,
            r#"{"type":"message","message":{"role":"compactionSummary","content":"omp summary"}}"#,
            r#"{"type":"message","message":{"role":"user","content":"The conversation history before this point was compacted into the following summary:\n- done"}}"#,
            r#"{"type":"message","message":{"role":"user","content":"真实 Pi 任务"}}"#,
        ]
        .join("\n");
        let parsed_pi = parse_pi(&pi);
        assert_eq!(parsed_pi.turns.iter().filter(|t| t.role == "compaction").count(), 4);
        assert_eq!(parsed_pi.turns[0].blocks[0].text.as_deref(), Some("pi compacted"));
        assert_eq!(parsed_pi.turns[1].blocks[0].text.as_deref(), Some("branch note"));
        assert_eq!(parsed_pi.turns[2].blocks[0].text.as_deref(), Some("omp summary"));
        assert_eq!(history_head("pi", &pi).unwrap().title, "真实 Pi 任务");

        // Codex: compacted, event_msg context_compacted, continuation text
        let codex = [
            r#"{"type":"session_meta","payload":{"id":"cx1","cwd":"D:/p"}}"#,
            r#"{"type":"compacted","payload":{"message":"codex compacted"}}"#,
            r#"{"type":"event_msg","payload":{"type":"context_compacted"}}"#,
            r#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"Another language model started to solve this problem and produced a summary."}]}}"#,
            r#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"A summary of the previous conversation follows."}]}}"#,
            r#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"真实 Codex 请求"}]}}"#,
        ]
        .join("\n");
        let parsed_codex = parse_codex(&codex);
        assert_eq!(parsed_codex.turns.iter().filter(|t| t.role == "compaction").count(), 4);
        assert_eq!(parsed_codex.turns[0].blocks[0].text.as_deref(), Some("codex compacted"));
        assert_eq!(parsed_codex.turns[1].blocks[0].text.as_deref(), Some("上下文已压缩"));
        assert_eq!(history_head("codex", &codex).unwrap().title, "真实 Codex 请求");

        // Generic tags
        let generic = r#"{"type":"user","sessionId":"g1","message":{"role":"user","content":"<compaction_summary>done</compaction_summary>"}}"#;
        assert_eq!(parse_claude(generic).turns[0].role, "compaction");
        assert_eq!(user_title("<conversation_summary>x</conversation_summary>"), "");
    }

    #[test]
    fn parses_agy_transcript_and_validates_session_ids() {
        assert!(is_safe_agy_session_id("77179889-017e-4960-ae69-fbf54647d67b"));
        assert!(is_safe_agy_session_id("conv_123-abc"));
        for bad in ["", ".", "..", "../secret", "a/b", "a\\b", "C:\\Windows", "id with space"] {
            assert!(!is_safe_agy_session_id(bad), "expected {bad:?} to be rejected");
        }

        let raw = [
            r#"{"step_index":0,"type":"USER_INPUT","created_at":"2026-12-22T01:00:00Z","content":"prefix\n<USER_REQUEST>\nFix the bug\n</USER_REQUEST>\nextra"}"#,
            r#"{"step_index":2,"type":"PLANNER_RESPONSE","created_at":"2026-12-22T01:00:05Z","model":"gemini-4-neon-high","thinking":"Need to inspect a.rs before patching.","content":"Checking file now.","tool_calls":[{"name":"edit_file","args":{"Path":"\"D:\\\\code\\\\a.rs\"","Target":"\"old\"","Replacement":"\"new\""}}]}"#,
            r#"{"step_index":3,"type":"GENERIC","created_at":"2026-12-22T01:00:06Z","exit_code":0,"content":"Made 1 replacement"}"#,
        ]
        .join("\n");
        let parsed = parse_agy(&raw);
        assert_eq!(parsed.model.as_deref(), Some("gemini-4-neon-high"));
        assert_eq!(parsed.turns.len(), 2);
        assert_eq!(parsed.turns[0].role, "user");
        assert_eq!(parsed.turns[0].blocks[0].text.as_deref(), Some("Fix the bug"));
        assert_eq!(parsed.turns[1].role, "assistant");
        assert_eq!(parsed.turns[1].blocks[0].block_type, "thinking");
        assert_eq!(
            parsed.turns[1].blocks[0].text.as_deref(),
            Some("Need to inspect a.rs before patching.")
        );
        assert_eq!(parsed.turns[1].blocks[1].text.as_deref(), Some("Checking file now."));
        assert_eq!(parsed.turns[1].blocks[2].tool_name.as_deref(), Some("edit_file"));
        assert_eq!(parsed.turns[1].blocks[2].tool_use_id.as_deref(), Some("agy-tc-2-0"));
        let decoded_args: Value = serde_json::from_str(
            parsed.turns[1].blocks[2].input_preview.as_deref().unwrap(),
        )
        .unwrap();
        assert_eq!(decoded_args["Path"], "D:\\code\\a.rs");
        assert_eq!(decoded_args["Target"], "old");
        assert_eq!(decoded_args["Replacement"], "new");
        assert_eq!(parsed.turns[1].blocks[3].block_type, "tool_result");
        assert_eq!(parsed.turns[1].blocks[3].tool_use_id.as_deref(), Some("agy-tc-2-0"));
        assert_eq!(parsed.turns[1].blocks[3].output_preview.as_deref(), Some("Made 1 replacement"));
        assert_eq!(
            extract_agy_workspace_cwd(
                "prefix\n[agy-fast startup snapshot] Workspace: D:\\code\\nautcle\\nautile\nGit: main"
            )
            .as_deref(),
            Some("D:\\code\\nautcle\\nautile")
        );
    }

    #[test]
    fn collects_agy_transcripts_skipping_chunks_and_respecting_limit() {
        let root = std::env::temp_dir().join(format!(
            "astrism-agy-collect-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let s1 = root.join("sess-1").join(".system_generated").join("logs");
        let s2 = root.join("sess-2").join(".system_generated").join("logs");
        let chunks = root.join("sess-1").join("chunks");
        std::fs::create_dir_all(&s1).unwrap();
        std::fs::create_dir_all(&s2).unwrap();
        std::fs::create_dir_all(&chunks).unwrap();
        std::fs::write(s1.join("transcript.jsonl"), "{}\n").unwrap();
        std::fs::write(s2.join("transcript.jsonl"), "{}\n").unwrap();
        std::fs::write(chunks.join("ignored.jsonl"), "{}\n").unwrap();

        let mut all = Vec::new();
        collect_agy_transcripts(&root, 10, &mut all);
        assert_eq!(all.len(), 2);
        assert!(all.iter().all(|p| p.ends_with("transcript.jsonl")));

        let mut capped = Vec::new();
        collect_agy_transcripts(&root, 1, &mut capped);
        assert_eq!(capped.len(), 1);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn filters_swarm_group_chat_transcripts_while_keeping_normal_chats() {
        let codex_marker = [
            r#"{"type":"session_meta","payload":{"id":"sw-1","cwd":"D:/code/panel"}}"#,
            r#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"<environment_context>cwd</environment_context>"}]}}"#,
            r#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"<!-- astrism:swarm-room -->\n你是 Codex，负责后端。\n请回应触发本轮的消息"}]}}"#,
        ]
        .join("\n");
        assert!(history_head("codex", &codex_marker).is_none());

        let codex_legacy = [
            r#"{"type":"session_meta","payload":{"id":"sw-2","cwd":"D:/code/panel"}}"#,
            r#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"你是 Codex，负责后端。你在 Swarm 多 Agent 群聊「联调群」中协同工作。"}]}}"#,
        ]
        .join("\n");
        assert!(history_head("codex", &codex_legacy).is_none());

        let codex_with_memory_prefix = [
            r#"{"type":"session_meta","payload":{"id":"sw-3","cwd":"D:/code/panel"}}"#,
            r#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"<memory>偏好中文</memory>\n<!-- astrism:swarm-room -->\n继续在群聊中协作"}]}}"#,
        ]
        .join("\n");
        assert!(history_head("codex", &codex_with_memory_prefix).is_none());

        let claude_swarm = [
            r#"{"type":"user","sessionId":"sw-cl","cwd":"D:/code/panel","message":{"role":"user","content":"<!-- astrism:swarm-room -->\n你是 Claude Code，负责审查。"}}"#,
        ]
        .join("\n");
        assert!(history_head("claude", &claude_swarm).is_none());

        let pi_swarm = [
            r#"{"type":"session","id":"sw-pi","cwd":"D:/code/panel"}"#,
            r#"{"type":"message","message":{"role":"user","content":"你在 Swarm 多 Agent 群聊「重构」中协同工作。"}}"#,
        ]
        .join("\n");
        assert!(history_head("pi", &pi_swarm).is_none());

        let agy_swarm = [
            r#"{"step_index":0,"type":"USER_INPUT","created_at":"2026-12-26T01:00:00Z","content":"<USER_REQUEST>\n<!-- astrism:swarm-room -->\n你是 Antigravity\n</USER_REQUEST>"}"#,
        ]
        .join("\n");
        assert!(history_head("agy", &agy_swarm).is_none());

        let normal_codex = [
            r#"{"type":"session_meta","payload":{"id":"norm-1","cwd":"D:/code/panel"}}"#,
            r#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"帮我修复 transcript 过滤 `<!-- astrism:swarm-room -->` 泄漏的问题"}]}}"#,
        ]
        .join("\n");
        let row = history_head("codex", &normal_codex).unwrap();
        assert_eq!(row.session_id, "norm-1");
        assert!(row.title.starts_with("帮我修复 transcript"));

        let normal_claude = r#"{"type":"user","sessionId":"norm-cl","cwd":"D:/code/panel","message":{"role":"user","content":"解释这段 Rust 代码"}}"#;
        let cl_row = history_head("claude", normal_claude).unwrap();
        assert_eq!(cl_row.title, "解释这段 Rust 代码");
    }

    #[test]
    fn codex_subagent_skips_inherited_parent_turns() {
        let raw = [
            r#"{"type":"session_meta","payload":{"id":"sub-1","cwd":"D:/p","subagent_history_start_ordinal":2}}"#,
            r#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"Parent old question"}]}}"#,
            r#"{"type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"Parent old answer"}]}}"#,
            r#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"Subagent own task"}]}}"#,
            r#"{"type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"Subagent own result"}]}}"#,
        ]
        .join("\n");
        let parsed = parse_codex(&raw);
        assert_eq!(parsed.turns.len(), 2);
        assert_eq!(parsed.turns[0].blocks[0].text.as_deref(), Some("Subagent own task"));
        assert_eq!(parsed.turns[1].blocks[0].text.as_deref(), Some("Subagent own result"));
    }
}
