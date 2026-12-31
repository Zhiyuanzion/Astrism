//! Structured agent transcripts for herdr panes.
//!
//! Alma-style integration: a pane is shown as the conversation its agent wrote
//! to disk, not as a screen scrape. Three formats are understood:
//!
//! - pi / omp: `~/.pi/agent/sessions/<cwd-slug>/<start>_<id>.jsonl`
//! - Codex:    `~/.codex/sessions/<Y>/<M>/<D>/rollout-*.jsonl`
//! - Claude:   `~/.claude/projects/<cwd-slug>/<session-id>.jsonl`
//!
//! Only a verified native session in the same project can supply pane history.
//! Other terminals render their own Herdr screen.

mod identity;
#[path = "../plugins/agents/codex/transcript.rs"]
pub(crate) mod codex_transcript;
#[path = "../plugins/agents/claude/transcript.rs"]
pub(crate) mod claude_transcript;
#[path = "../plugins/agents/pi/transcript.rs"]
pub(crate) mod pi_transcript;
#[path = "../plugins/agents/omp/transcript.rs"]
pub(crate) mod omp_transcript;
#[path = "../plugins/agents/agy/transcript.rs"]
pub(crate) mod agy_transcript;
#[path = "../plugins/agents/kimi/transcript.rs"]
pub(crate) mod kimi;
pub(super) mod panes;
pub mod message_pages;
pub(super) use identity::{link_managed, recover_pending_codex};
use super::herdr::AgentChatSession;

use crate::models::{HerdrConversationDetail, HerdrTurn, HerdrTurnBlock};
use serde_json::Value;
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, RwLock};
use std::time::UNIX_EPOCH;

pub(crate) const MAX_DETAIL_BYTES: u64 = 64 * 1024 * 1024;
const MAX_ACTIVITY_BYTES: u64 = 256 * 1024;
const MAX_LAST_MESSAGE_BYTES: u64 = 32 * 1024;
const MAX_LAST_MESSAGE_CHARS: usize = 220;
const MAX_TURNS: usize = 400;
#[derive(Debug, Clone)]
pub struct PaneTranscript {
    pub source: String,
    pub session_id: Option<String>,
    pub path: PathBuf,
    pub detail: HerdrConversationDetail,
    pub activity: String,
}

#[derive(Default)]
pub(crate) struct Parsed {
    turns: Vec<HerdrTurn>,
    session_id: Option<String>,
    model: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupingKind {
    Directory,
    ThreadId,
    Sidechain,
}

#[derive(Debug, Clone, Copy)]
pub struct TranscriptSpec {
    pub(crate) root: fn() -> Option<PathBuf>,
    pub(crate) parse: fn(&str) -> Parsed,
    pub(crate) peek: fn(&Path, u128) -> Option<HistorySession>,
    pub(crate) collect: fn(&Path, usize, &mut Vec<PathBuf>),
    pub(crate) accepts: fn(&Path) -> bool,
    pub(crate) titles: fn(&Path) -> HashMap<String, String>,
    pub(crate) find: Option<fn(&str, Option<&str>) -> Option<PathBuf>>,
    pub(crate) terminal_markers: &'static [&'static str],
    pub(crate) terminal_stems: &'static [&'static str],
    pub(crate) owns_path: fn(&Path, &Path) -> bool,
    pub(crate) delete_file: fn(&Path) -> Result<(), String>,
    pub(crate) native_titles: fn(&str, &[String]) -> HashMap<String, String>,
    pub(crate) find_chat_session: fn(&str, &str) -> Vec<PathBuf>,
    pub(crate) prose_line: fn(&str) -> Option<(String, String, Option<String>)>,
    pub(crate) grouping: GroupingKind,
    pub(crate) stem_member_name: bool,
    pub(crate) preferred_read_path: fn(&Path) -> PathBuf,
}

fn default_owns_path(_: &Path, _: &Path) -> bool { true }
fn default_read_path(path: &Path) -> PathBuf { path.to_path_buf() }
fn default_delete_file(path: &Path) -> Result<(), String> {
    std::fs::remove_file(path).map_err(|e| format!("删除失败: {e}"))
}
fn default_native_titles(agent: &str, sids: &[String]) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for sid in sids {
        if let Some(path) = find_transcript_path_for_session(agent, sid) {
            if let Ok(tail) = read_tail(&path, 128 * 1024) {
                if let Some(title) = latest_explicit_title_in_jsonl(&tail) {
                    out.insert(sid.clone(), title);
                }
            }
        }
    }
    out
}
fn no_prose_line(_: &str) -> Option<(String, String, Option<String>)> { None }
pub(crate) fn standard_prose_from_value(value: &Value, message: &Value) -> Option<(String, String, Option<String>)> {
    let role = message["role"].as_str().or_else(|| value["type"].as_str())?;
    if !matches!(role, "user" | "assistant") {
        return None;
    }
    let body = match &message["content"] {
        Value::String(s) => s.to_owned(),
        Value::Array(blocks) => blocks
            .iter()
            .filter_map(|item| match item["type"].as_str() {
                Some("text" | "input_text" | "output_text") | None => item["text"].as_str(),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n"),
        _ => return None,
    };
    let text = body.trim();
    if text.is_empty() || (role == "user" && is_noise_user_text(text)) {
        return None;
    }
    Some((role.to_string(), text.to_string(), value["timestamp"].as_str().map(str::to_owned)))
}

fn transcript_spec(agent: &str) -> Option<TranscriptSpec> {
    crate::plugins::agents::spec_for(agent).and_then(|spec| spec.transcript)
}

fn accepts_all(_: &Path) -> bool { true }
fn no_titles(_: &Path) -> HashMap<String,String> { HashMap::new() }

pub(crate) fn home_dir() -> Option<PathBuf> {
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
        || l.split('\\').collect::<Vec<_>>().windows(2).any(|parts| {
            parts[0] == "synthesis_sessions" && parts[1].len() == 64
                && parts[1].bytes().all(|b| b.is_ascii_hexdigit())
        })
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

pub(crate) fn read_tail(path: &Path, max_bytes: u64) -> std::io::Result<String> {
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
pub(crate) fn claude_slug(cwd: &str) -> String {
    cwd.trim()
        .chars()
        .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '-' })
        .collect()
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
    let specs = || crate::plugins::agents::ALL_SPECS.iter().filter_map(|s| s.transcript.map(|t| (s.agent_key, t)));
    for (key, t) in specs() {
        if t.terminal_markers.iter().any(|m| joined.contains(m)) {
            return key.to_string();
        }
    }
    for probe in &probes {
        let stem = Path::new(probe)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("");
        for (key, t) in specs() {
            if t.terminal_stems.contains(&stem) {
                return key.to_string();
            }
        }
    }
    String::new()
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

fn is_noise_user_text(text: &str) -> bool {
    let trimmed = text.trim_start();
    trimmed.starts_with("<environment_context>")
        || trimmed.starts_with("<user_instructions>")
        || trimmed.starts_with("<turn_aborted>")
        || trimmed.starts_with("<permissions instructions>")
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

pub(crate) fn agy_preferred_transcript_path(path: &Path) -> PathBuf {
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
    let mut parsed = transcript_spec(source)
        .map(|spec| (spec.parse)(text))
        .unwrap_or_else(|| pi_transcript::parse(text));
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
    pub status: String,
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
    if row_grouping(row) != GroupingKind::ThreadId || row.parent_thread.is_some() || row.session_id.is_empty() {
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

#[derive(Debug, Clone)]
pub struct CustomTranscriptRoot {
    pub agent: String,
    pub format: &'static str,
    pub root: PathBuf,
}

static CUSTOM_ROOTS: LazyLock<RwLock<Vec<CustomTranscriptRoot>>> =
    LazyLock::new(|| RwLock::new(Vec::new()));

fn resolve_custom_root(spec: &crate::models::TranscriptStoreSpec) -> Result<PathBuf, String> {
    if spec.format != "claude" {
        return Err(format!("暂不支持的转录格式: {}", spec.format));
    }
    let raw = spec.root.trim();
    if raw.is_empty() {
        return Err("会话目录 root 不能为空".into());
    }
    let path = if let Some(rest) = raw.strip_prefix("~/").or_else(|| raw.strip_prefix("~\\")) {
        home_dir().ok_or("无法解析用户目录")?.join(rest)
    } else {
        PathBuf::from(raw)
    };
    if !path.is_absolute() {
        return Err(format!("会话目录须为绝对路径或以 ~/ 开头: {raw}"));
    }
    Ok(path)
}

pub(crate) fn update_custom_transcript_roots(cfg: &crate::models::HubConfig) {
    let mut roots: Vec<CustomTranscriptRoot> = Vec::new();
    for custom in &cfg.custom_agents {
        match crate::commands::herdr::onboarding::custom_transcript_spec(custom) {
            Ok(Some(spec)) => match resolve_custom_root(&spec) {
                Ok(root) => {
                    if !roots.iter().any(|r| r.agent == custom.id) {
                        roots.push(CustomTranscriptRoot { agent: custom.id.clone(), format: "claude", root });
                    }
                }
                Err(err) => eprintln!("[transcripts] 自定义插件 {} 的会话目录无效: {err}", custom.id),
            },
            Ok(None) => {}
            Err(err) => eprintln!("[transcripts] 自定义插件 {} 的 transcripts 声明无效: {err}", custom.id),
        }
    }
    if let Ok(mut guard) = CUSTOM_ROOTS.write() {
        *guard = roots;
    }
}

fn custom_roots() -> Vec<CustomTranscriptRoot> {
    CUSTOM_ROOTS.read().map(|r| r.clone()).unwrap_or_default()
}


fn custom_owner_for_path(path: &Path, custom: &[CustomTranscriptRoot]) -> Option<(String, String)> {
    let candidate = normalize_fs_path(path);
    for store in custom {
        let root_norm = normalize_fs_path(&store.root);
        if candidate.starts_with(&format!("{root_norm}/")) {
            return Some((store.agent.clone(), store.format.to_string()));
        }
    }
    None
}

fn peek_custom_history(path: &Path, owner: &str, format: &str, mtime: u128) -> Option<HistorySession> {
    if format != "claude" { return None; }
    let file = File::open(path).ok()?;
    let mut reader = BufReader::new(file);
    let mut row = read_history_head(&mut reader, path, owner, mtime, false, claude_transcript::record)?;
    if row.origin.sidechain {
        identity::read_claude_label(&mut row, path);
    }
    let mut file = reader.into_inner();
    if let Ok(tail) = read_tail_from_file(&mut file, MAX_LAST_MESSAGE_BYTES) {
        row.last_message = extract_last_assistant_message(format, &tail);
        row.status = history_status(format, &tail, mtime);
    }
    Some(row)
}

fn custom_session_candidates(
    custom: &[CustomTranscriptRoot],
    agent: &str,
    sid: &str,
) -> Option<Vec<PathBuf>> {
    let store = custom.iter().find(|s| s.agent.eq_ignore_ascii_case(agent))?;
    let mut files = Vec::new();
    collect_jsonl(&store.root, 0, 8, &mut files);
    Some(files.into_iter().filter(|p| claude_file_matches(p, sid)).collect())
}

pub(crate) fn session_roots() -> Vec<(PathBuf, &'static str)> {
    crate::plugins::agents::ALL_SPECS.iter().filter_map(|spec| {
        let transcript = spec.transcript?;
        Some(((transcript.root)()?, spec.agent_key))
    }).collect()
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
/// without recursively walking `chunks/`; sort by mtime and honor the caller limit.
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
    if limit > 0 { ranked.truncate(limit); }
    out.extend(ranked.into_iter().map(|(_, p)| p));
}

fn is_galaxia_group_chat_text(text: &str) -> bool {
    text.lines().any(|line| {
        let trimmed = line.trim_start();
        trimmed.starts_with("<!-- astrism:swarm-room")
            || trimmed.contains("你在 Galaxia 多 Agent 群聊「")
            || trimmed.contains("你在 Swarm 多 Agent 群聊「")
    })
}

fn is_galaxia_first_user_message(text: &str) -> bool {
    let trimmed = text.trim();
    !trimmed.is_empty()
        && !is_noise_user_text(trimmed)
        && !is_compaction_text(trimmed)
        && is_galaxia_group_chat_text(trimmed)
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
    let spec = transcript_spec(agent)?;
    (spec.peek)(path, mtime)
}

fn history_status(format: &str, tail: &str, mtime: u128) -> String {
    if format == "claude" {
        for line in tail.lines().rev() {
            let Ok(value) = serde_json::from_str::<Value>(line.trim()) else { continue };
            if value["type"].as_str() != Some("assistant") || value["isMeta"] == true {
                continue;
            }
            if is_error_flag(&value) || is_error_flag(&value["message"]) {
                return "failed".to_string();
            }
            break;
        }
    }
    let turns = transcript_spec(format).map(|spec| (spec.parse)(tail)).map(|p| p.turns).unwrap_or_default();
    let last = turns.iter().rev().find(|t| !t.blocks.is_empty());
    let finished = last.is_none_or(|t| {
        t.role == "assistant" && t.blocks.last().is_none_or(|b| b.block_type != "tool_use")
    });
    if finished {
        return "done".to_string();
    }
    let now = std::time::SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    if now.saturating_sub(mtime) <= 300_000 { "running".to_string() } else { "interrupted".to_string() }
}

fn peek_json_history(path: &Path, agent: &str, mtime: u128, setup_only: bool, record: HistoryRecord) -> Option<HistorySession> {
    let file = File::open(path).ok()?;
    let mut reader = BufReader::new(file);
    let mut row = read_history_head(&mut reader, path, agent, mtime, setup_only, record)?;
    let mut file = reader.into_inner();
    if let Ok(tail) = read_tail_from_file(&mut file, MAX_LAST_MESSAGE_BYTES) {
        row.last_message = extract_last_assistant_message(agent, &tail);
        row.status = history_status(agent, &tail, mtime);
    }
    Some(row)
}

#[derive(Default)]
struct HistoryHead {
    session_id: String, cwd: String, model: Option<String>, title: String,
    created_at: Option<u64>, branch: Option<String>, history_base: Option<HistoryBase>,
    forked_from: Option<String>, parent_thread: Option<String>, origin: identity::Origin,
    member_name: Option<String>, setup_only: bool,
}
type HistoryRecord = fn(&mut HistoryHead, &Value, &Path) -> Option<()>;

fn shared_history_record(head: &mut HistoryHead, value: &Value, _path: &Path) -> Option<()> {
    head.setup_only &= matches!(value["type"].as_str(),
        Some("session" | "title" | "model_change" | "thinking_level_change"));
    if head.session_id.is_empty() {
        if let Some(id) = value["id"].as_str() {
            if value["type"].as_str() == Some("session") {
                head.session_id = id.to_string();
            }
        }
        if let Some(sid) = value["sessionId"].as_str() {
            head.session_id = sid.to_string();
        }
    }
    if head.cwd.is_empty() {
        if let Some(c) = value["cwd"].as_str() {
            head.cwd = c.to_string();
        }
    }
    if head.model.is_none() {
        head.model = model_selector(&value).or_else(|| model_selector(&value["message"]));
    }
    if let Some(gen_title) = explicit_title_from_record(&value) {
        head.title = gen_title;
    }
    if head.title.is_empty() && value["type"].as_str() == Some("message") && !is_compaction_record(&value) {
        let role = value["message"]["role"].as_str().unwrap_or("");
        if role == "user" {
            let user_text = content_text(&value["message"]["content"]);
            if is_galaxia_first_user_message(&user_text) {
                return None;
            }
            head.title = user_title(&user_text);
        }
    }
    if head.title.is_empty() && value["type"].as_str() == Some("user") && value["isMeta"] != true && !is_compaction_record(&value) {
        let user_text = content_text(&value["message"]["content"]);
        if is_galaxia_first_user_message(&user_text) {
            return None;
        }
        head.title = user_title(&user_text);
    }
    Some(())
}

fn read_history_head(reader: impl BufRead, path: &Path, agent: &str, mtime: u128, setup_only: bool, record: HistoryRecord) -> Option<HistorySession> {
    let mut head = HistoryHead { setup_only, ..Default::default() };
    // Bound the head scan by bytes: codex lines can be multi-MB system prompts.
    let mut budget: usize = 256 * 1024;
    for (idx, line) in reader.lines().enumerate() {
        if idx > 600 || budget == 0 {
            head.setup_only = false;
            break;
        }
        let line = line.ok()?;
        budget = budget.saturating_sub(line.len() + 1);
        let Ok(value) = serde_json::from_str::<Value>(&line) else {
            head.setup_only = false;
            continue;
        };
        if head.created_at.is_none() {
            head.created_at = event_time_ms(&value["timestamp"]);
        }
        if head.branch.is_none() {
            head.branch = value["gitBranch"].as_str().or_else(|| value["git"]["branch"].as_str())
                .filter(|s| !s.trim().is_empty()).map(str::to_owned);
        }
        record(&mut head, &value, path)?;
        if !head.session_id.is_empty() && !head.cwd.is_empty() && !head.title.is_empty() && head.model.is_some() {
            break;
        }
    }

    if head.setup_only {
        return None;
    }
    if head.session_id.is_empty() {
        head.session_id = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string();
    }
    if head.title.is_empty() {
        head.title = head.member_name.clone().unwrap_or_else(|| "未命名会话".into());
    }
    let HistoryHead { session_id, cwd, model, title, created_at, branch, history_base,
        forked_from, parent_thread, origin, member_name, .. } = head;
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
        status: "done".to_string(),
        path: path.to_string_lossy().into_owned(),
    })
}

// Claude sidechains share the parent's sessionId. Pi and OMP store
// child transcripts below a directory named after the parent file.
fn row_grouping(row: &HistorySession) -> GroupingKind {
    session_format_for_path(Path::new(&row.path))
        .and_then(|fmt| transcript_spec(&fmt))
        .map(|t| t.grouping)
        .unwrap_or(GroupingKind::Directory)
}

fn group_members(rows: Vec<HistorySession>) -> Vec<HistorySession> {
    let mut ids = HashMap::new();
    let mut files = HashMap::new();
    for (i, row) in rows.iter().enumerate() {
        if row_grouping(row) == GroupingKind::ThreadId {
            // The scan is newest first. Only the newest segment owns the
            // children, even when older segments carry the same thread ID.
            ids.entry(row.session_id.clone()).or_insert(i);
        } else {
            files.insert(PathBuf::from(&row.path).with_extension(""), i);
        }
    }
    let claude = identity::ClaudeParents::index(&rows);
    let parents: Vec<_> = rows.iter().map(|row| {
        if row_grouping(row) == GroupingKind::ThreadId {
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
        if child.member_name.is_none() && transcript_spec(&child.agent).is_some_and(|t| t.stem_member_name) {
            child.member_name = Path::new(&child.path).file_stem().and_then(|v| v.to_str()).map(str::to_owned);
        }
        rows[parent].as_mut().unwrap().children.push(child);
    }
    rows.into_iter().flatten().collect()
}

// Codex appends renames to its index without necessarily touching the rollout.
// Apply names after the metadata cache lookup, keyed by the native ID only.
pub(crate) fn codex_thread_names(index: &str) -> HashMap<String, String> {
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

fn explicit_title_from_record(value: &Value) -> Option<String> {
    let raw = match value["type"].as_str() {
        Some("custom-title") => value["customTitle"]
            .as_str()
            .or_else(|| value["custom_title"].as_str())
            .or_else(|| value["title"].as_str()),
        Some("ai-title") => value["aiTitle"]
            .as_str()
            .or_else(|| value["ai_title"].as_str())
            .or_else(|| value["title"].as_str()),
        Some("title") => value["title"].as_str().or_else(|| value["name"].as_str()),
        Some("session_info") => value["name"].as_str().or_else(|| value["title"].as_str()),
        _ => None,
    }?;
    let clean = title_from_text(raw);
    if clean.is_empty() { None } else { Some(clean) }
}

fn latest_explicit_title_in_jsonl(text: &str) -> Option<String> {
    let mut found = None;
    for line in text.lines() {
        let Ok(value) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if let Some(t) = explicit_title_from_record(&value) {
            found = Some(t);
        }
    }
    found
}

pub(crate) fn find_transcript_path_for_session(agent: &str, agent_session_id: &str) -> Option<PathBuf> {
    let spec = transcript_spec(agent)?;
    if let Some(find) = spec.find { return find(agent_session_id, None); }
    if let Ok(cache) = META_CACHE.lock() {
        if let Some(path) = cache
            .iter()
            .find(|(_, (_, entry))| entry.agent == agent && entry.session_id == agent_session_id)
            .map(|(p, _)| p.clone())
        {
            return Some(path);
        }
    }
    for (root, root_agent) in session_roots() {
        if root_agent != agent || !root.is_dir() {
            continue;
        }
        let mut files = Vec::new();
        (spec.collect)(&root, 0, &mut files);
        if let Some(p) = files.into_iter().find(|p| {
            p.file_stem()
                .and_then(|s| s.to_str())
                .map(|s| s == agent_session_id || s.contains(agent_session_id))
                .unwrap_or(false)
        }) {
            return Some(p);
        }
    }
    None
}

/// Read the agent-generated title for a single native session ID (e.g. Codex `session_index.jsonl`,
/// Claude `custom-title`/`ai-title`/`summary`, Pi/OMP `title`/`session_info`).
pub fn lookup_native_session_title(agent: &str, agent_session_id: &str) -> Option<String> {
    let sid = agent_session_id.trim();
    if sid.is_empty() {
        return None;
    }
    lookup_native_session_titles(&[(agent.to_string(), sid.to_string())]).get(sid).cloned()
}

/// Batch version of `lookup_native_session_title` that delegates batch reads to each transcript plugin.
pub fn lookup_native_session_titles(pairs: &[(String, String)]) -> HashMap<String, String> {
    let mut out = HashMap::new();
    if pairs.is_empty() {
        return out;
    }
    let mut groups: Vec<(String, TranscriptSpec, Vec<String>)> = Vec::new();
    for (agent, raw_sid) in pairs {
        let sid = raw_sid.trim();
        if sid.is_empty() || out.contains_key(sid) {
            continue;
        }
        let canonical = crate::plugins::agents::canonical_key(agent.trim())
            .map(str::to_string)
            .unwrap_or_else(|| agent.trim().to_lowercase());
        let Some(spec) = transcript_spec(&canonical) else { continue };
        if let Some((_, _, sids)) = groups.iter_mut().find(|(key, _, _)| key == &canonical) {
            if !sids.iter().any(|s| s == sid) {
                sids.push(sid.to_string());
            }
        } else {
            groups.push((canonical, spec, vec![sid.to_string()]));
        }
    }
    for (canonical, spec, sids) in groups {
        for (sid, title) in (spec.native_titles)(&canonical, &sids) {
            out.entry(sid).or_insert(title);
        }
    }
    out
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
        let Some(spec) = transcript_spec(agent) else { continue };
        let names = (spec.titles)(&root);
        let mut files = Vec::new();
        (spec.collect)(&root, limit, &mut files);
        for path in files {
            if !(spec.accepts)(&path) { continue; }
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
    for store in custom_roots() {
        if let Some(f) = filter.as_deref() {
            if !f.is_empty() && !store.agent.eq_ignore_ascii_case(f) {
                continue;
            }
        }
        if !store.root.is_dir() { continue; }
        let mut files = Vec::new();
        collect_jsonl(&store.root, 0, 4, &mut files);
        for path in files {
            let Ok(meta) = std::fs::metadata(&path) else { continue };
            if !meta.is_file() { continue; }
            let mtime = mtime_ms(&meta);
            let cached = META_CACHE
                .lock()
                .ok()
                .and_then(|c| c.get(&path).cloned());
            let entry = match cached {
                Some((cached_mtime, entry)) if cached_mtime == mtime && entry.agent == store.agent => entry,
                _ => match peek_custom_history(&path, &store.agent, &store.format, mtime) {
                    Some(entry) => {
                        if let Ok(mut guard) = META_CACHE.lock() {
                            guard.insert(path.clone(), (mtime, entry.clone()));
                        }
                        entry
                    }
                    None => continue,
                },
            };
            if is_internal_session_cwd(&path.to_string_lossy()) || is_internal_session_cwd(&entry.cwd) {
                continue;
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

/// Agent/plugin that owns a session file, refusing paths outside the session roots.
/// Built-in files return the canonical agent key; custom plugin stores return the plugin id.
pub fn session_agent_for_path(path: &Path) -> Option<String> {
    session_owner_and_format_for_path(path).map(|(owner, _)| owner)
}

pub fn session_format_for_path(path: &Path) -> Option<String> {
    session_owner_and_format_for_path(path).map(|(_, format)| format)
}

fn session_owner_and_format_for_path(path: &Path) -> Option<(String, String)> {
    let candidate = normalize_fs_path(path);
    for (root, agent) in session_roots() {
        let root_norm = normalize_fs_path(&root);
        if candidate.starts_with(&format!("{root_norm}/")) {
            if let Some(t) = transcript_spec(&agent) {
                if !(t.owns_path)(path, &root) {
                    return None;
                }
            }
            return Some((agent.to_string(), agent.to_string()));
        }
    }
    custom_owner_for_path(path, &custom_roots())
}

/// Delete a stored history transcript file, refusing paths outside the session roots.
pub fn delete_history_session(path: &Path) -> Result<(), String> {
    match session_agent_for_path(path).as_deref() {
        None => return Err("只能删除 agent 会话目录下的转录文件".to_string()),
        // Kimi's authoritative session includes state, tasks and a derived
        // session index. Removing only its wire log would corrupt the store.
        Some(owner) => {
            if let Some(t) = transcript_spec(owner) {
                (t.delete_file)(path)?;
            } else {
                std::fs::remove_file(path).map_err(|e| format!("删除失败: {e}"))?;
            }
        }
    }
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
    let (owner, format) = session_owner_and_format_for_path(path)?;
    let mtime = mtime_ms(&std::fs::metadata(path).ok()?);
    let custom = custom_roots().iter().any(|s| s.agent == owner);
    let meta = if custom {
        peek_custom_history(path, &owner, &format, mtime)?
    } else {
        peek_history(path, &owner, mtime)?
    };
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
    span_owner: &str,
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
        let prior = Path::new(span.id.strip_prefix(&format!("{span_owner}:"))?);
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
    let (owner, format) = session_owner_and_format_for_path(path)?;
    let is_custom = owner != format;
    if path.extension()?.to_str()? != "jsonl" { return None; }
    let meta = if is_custom { peek_custom_history(path, &owner, &format, mtime_ms(&std::fs::metadata(path).ok()?))? } else { peek_history(path, &owner, mtime_ms(&std::fs::metadata(path).ok()?))? };
    // When `limit` is None (default initial open), load the full conversation without
    // truncating to 400 turns; explicit `limit: Some(n)` keeps bounded paging.
    let effective_limit = limit.map(|n| n.clamp(MAX_TURNS, MAX_PAGE_TURNS));
    let max_bytes = effective_limit
        .map(|n| MAX_DETAIL_BYTES.min(4 * 1024 * 1024 * n.div_ceil(MAX_TURNS) as u64))
        .unwrap_or(u64::MAX);
    let thread_grouped = transcript_spec(&owner).is_some_and(|t| t.grouping == GroupingKind::ThreadId);
    let previous = if !is_custom && thread_grouped && meta.history_base.is_some() && meta.parent_thread.is_none() {
        list_history_sessions(Some(&owner),0).into_iter()
            .find(|r| r.id == meta.id).map(|r| r.previous).unwrap_or_default()
    } else { Vec::new() };
    let read_path = if !is_custom {
        transcript_spec(&owner).map(|t| (t.preferred_read_path)(path)).unwrap_or_else(|| path.to_path_buf())
    } else {
        path.to_path_buf()
    };
    let (text, end, byte_clipped) = read_with_history(&read_path, snapshot_end, max_bytes, &previous, &owner,
        |p| session_agent_for_path(p).as_deref() == Some(&owner))?;
    let mut parsed = parse_for(&format, &text);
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
        source: format.clone(),
        session_id: Some(meta.session_id),
        path: path.to_path_buf(),
        detail: HerdrConversationDetail {
            id: String::new(),
            title: meta.title,
            agent_type: owner,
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
pub(crate) fn claude_file_matches(path: &Path, sid: &str) -> bool {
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
    if let Some(candidates) = custom_session_candidates(&custom_roots(), agent, sid) {
        return candidates.into_iter().find_map(|path| load_matching(&path));
    }
    let agent = crate::plugins::agents::canonical_key(agent).unwrap_or(agent);
    let spec = transcript_spec(agent)?;
    (spec.find_chat_session)(sid, cwd).into_iter().find_map(|path| load_matching(&path))
}

/// Match a Pi-format session by project directory and exact filename suffix.
/// Callers also verify the session header before using any records.
pub(crate) fn pi_session_paths(agent: &str, cwd: &str, sid: &str) -> Vec<PathBuf> {
    let Some(home) = home_dir() else { return Vec::new() };
    let mut paths = Vec::new();
    let roots = match agent {
        "omp" => [".omp", ".pi"],
        "pi" => [".pi", ".omp"],
        _ => return paths,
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
                    paths.push(path);
                }
            }
        }
    }
    paths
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
        let parsed = codex_transcript::parse(&read_tail(&file, MAX_DETAIL_BYTES).unwrap());
        let inline = parsed.turns.iter().any(|t| t.role == "user");
        let inherited = info.history_base.as_ref().is_some_and(|base| base.thread_id == parent && base.end_byte_offset > 0);
        eprintln!("Codex fixture child: inline messages={inline}, linked history={inherited}");
        assert!(inline || inherited);
        let item = rows.iter().find(|r| r.session_id == child).unwrap();
        let (merged,_,_) = read_with_history(&file,None,MAX_DETAIL_BYTES,&item.previous,"codex",
            |p| p.starts_with(root)).unwrap();
        assert!(codex_transcript::parse(&merged).turns.iter().any(|t| t.role == "user"),
            "missing fork context, parent={:?} expected={parent}",item.forked_from);
        assert!(info.parent_thread.is_none());
        hit = true;
    }
    assert!(hit, "fork did not persist a readable rollout");
}

#[cfg(test)]
mod custom_transcript_tests {
    use super::*;
    use serde_json::json;

    fn fixture_session(sid: &str) -> Vec<String> {
        vec![
            json!({"type": "workspace-directories", "sessionId": sid}).to_string(),
            json!({"type": "runtime-config", "sessionId": sid, "model": "auto", "timestamp": 1798365637960_u64}).to_string(),
            json!({"type": "attachment", "sessionId": sid}).to_string(),
            json!({"type": "user", "uuid": "u1", "sessionId": sid, "cwd": "D:/proj", "gitBranch": "main",
                "timestamp": "2026-12-27T08:00:00.000Z", "message": {"role": "user", "content": [{"type": "text", "text": "检查 Qoder 历史加载"}]}}).to_string(),
            json!({"type": "assistant", "uuid": "a1", "sessionId": sid, "cwd": "D:/proj", "timestamp": "2026-12-27T08:00:05.000Z",
                "message": {"role": "assistant", "model": "qmodel_latest", "content": [{"type": "text", "text": "历史内容已恢复"}]}}).to_string(),
        ]
    }

    #[test]
    fn custom_claude_store_matches_owner_parses_and_links_managed_chat() {
        let dir = tempfile::tempdir().unwrap();
        let store_root = dir.path().join("projects");
        let slug_dir = store_root.join("D--proj");
        std::fs::create_dir_all(&slug_dir).unwrap();
        let sid = "11111111-2222-3333-4444-555555555555";
        let path = slug_dir.join(format!("{sid}.jsonl"));
        std::fs::write(&path, fixture_session(sid).join("\n")).unwrap();

        let custom = vec![CustomTranscriptRoot {
            agent: "ext-test-qoder".into(),
            format: "claude",
            root: store_root.clone(),
        }];

        assert_eq!(custom_owner_for_path(&path, &custom), Some(("ext-test-qoder".to_string(), "claude".to_string())));
        assert_eq!(custom_owner_for_path(&path, &[]), None);

        let candidates = custom_session_candidates(&custom, "EXT-TEST-QODER", sid).unwrap();
        assert_eq!(candidates, vec![path.clone()]);
        assert!(custom_session_candidates(&custom, "other-agent", sid).is_none());

        let mut row = peek_custom_history(&path, "ext-test-qoder", "claude", 100).unwrap();
        assert_eq!(row.agent, "ext-test-qoder");
        assert_eq!(row.session_id, sid);
        assert_eq!(row.cwd, "D:/proj");
        assert_eq!(row.title, "检查 Qoder 历史加载");
        assert_eq!(row.model.as_deref(), Some("auto"));
        assert!(row.last_message.as_deref().is_some_and(|m| m.contains("历史内容已恢复")));

        let mut chats = vec![AgentChatSession {
            id: "chat-qoder-1".into(),
            agent: "ext-test-qoder".into(),
            cwd: "D:/proj".into(),
            agent_session_id: Some(sid.into()),
            ..Default::default()
        }];
        link_managed(std::slice::from_mut(&mut row), &mut chats);
        assert_eq!(row.managed_id.as_deref(), Some("chat-qoder-1"));

        let parsed = parse_for("claude", &fixture_session(sid).join("\n"));
        assert_eq!(parsed.session_id.as_deref(), Some(sid));
        assert!(parsed.turns.iter().any(|t| t.role == "assistant"));
        assert!(parsed.turns.iter().any(|t| t.role == "user"));
        assert_eq!(parsed.model.as_deref(), Some("qmodel_latest"));
    }

    #[test]
    fn custom_store_root_rejects_non_claude_or_relative_paths() {
        let abs = if cfg!(windows) { "C:/qoder/projects" } else { "/tmp/qoder/projects" };
        assert!(resolve_custom_root(&crate::models::TranscriptStoreSpec {
            format: "pi".into(), root: abs.into(),
        }).is_err());
        assert!(resolve_custom_root(&crate::models::TranscriptStoreSpec {
            format: "claude".into(), root: "relative/projects".into(),
        }).is_err());
        assert!(resolve_custom_root(&crate::models::TranscriptStoreSpec {
            format: "claude".into(), root: "~/custom-projects".into(),
        }).unwrap().is_absolute());
    }
}

