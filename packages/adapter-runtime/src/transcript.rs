//! Reusable transcript parsing/wire helpers for independent Agent plugins. The desktop does not compile this module.
use serde::{Serialize,Deserialize};
use serde_json::{Value,json};
use std::{collections::HashMap,fs::File,io::{BufReader,BufRead,Read,Seek,SeekFrom},path::{Path,PathBuf},time::UNIX_EPOCH};
use astrism_runtime::envelope::strip_injected_memory_blocks;

pub const MAX_DETAIL_BYTES:u64=64*1024*1024;
pub const MAX_LAST_MESSAGE_BYTES:u64=32*1024;
const MAX_LAST_MESSAGE_CHARS:usize=220;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct HerdrTurnBlock {
    pub block_type: String,
    pub text: Option<String>,
    pub tool_use_id: Option<String>,
    pub tool_name: Option<String>,
    pub input_preview: Option<String>,
    pub output_preview: Option<String>,
    pub is_error: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct HerdrTurn {
    pub id: String,
    pub role: String,
    pub timestamp: Option<String>,
    pub blocks: Vec<HerdrTurnBlock>,
}


#[derive(Default, Serialize, Deserialize)]
pub struct Parsed {
    pub turns: Vec<HerdrTurn>,
    pub session_id: Option<String>,
    pub model: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupingKind {
    Directory,
    ThreadId,
    Sidechain,
}

#[derive(Debug, Clone, Copy)]
pub struct TranscriptSpec {
    pub root: fn() -> Option<PathBuf>,
    pub parse: fn(&str) -> Parsed,
    pub peek: fn(&Path, u128) -> Option<HistorySession>,
    pub collect: fn(&Path, usize, &mut Vec<PathBuf>),
    pub accepts: fn(&Path) -> bool,
    pub titles: fn(&Path) -> HashMap<String, String>,
    pub find: Option<fn(&str, Option<&str>) -> Option<PathBuf>>,
    pub terminal_markers: &'static [&'static str],
    pub terminal_stems: &'static [&'static str],
    pub owns_path: fn(&Path, &Path) -> bool,
    pub delete_file: fn(&Path) -> Result<(), String>,
    pub native_titles: Option<fn(&str, &[String]) -> HashMap<String, String>>,
    pub find_chat_session: fn(&str, &str) -> Vec<PathBuf>,
    pub prose_line: fn(&str) -> Option<(String, String, Option<String>)>,
    pub grouping: GroupingKind,
    pub stem_member_name: bool,
    pub preferred_read_path: fn(&Path) -> PathBuf,
}


#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Origin {
    pub astrism: bool,
    pub sidechain: bool,
    pub sdk: bool,
    pub parent_uuid: Option<String>,
    pub messages: Vec<String>,
}

impl Origin {
    pub fn observe_claude(&mut self, value: &Value) {
        self.sdk |= value["entrypoint"] == "sdk-cli" && value["promptSource"] == "sdk";
        self.sidechain |= value["isSidechain"] == true;
        if self.sidechain && self.parent_uuid.is_none() {
            self.parent_uuid = value["parentUuid"]
                .as_str()
                .filter(|id| !id.is_empty())
                .map(str::to_owned);
        }
        if let Some(id) = value["uuid"].as_str().filter(|id| !id.is_empty()) {
            self.messages.push(id.to_owned());
        }
    }
}


#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct HistorySession {
    #[serde(default)]
    pub parent_thread: Option<String>,
    #[serde(default)]
    pub origin: Origin,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub managed_id: Option<String>,
    #[serde(default)]
    pub forked_from: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub previous: Vec<HistorySpan>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub member_name: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<HistorySession>,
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

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct HistorySpan {
    pub id: String,
    pub before: u64,
}


pub fn read_claude_label(row: &mut HistorySession, path: &Path) {
    let meta_path = path.with_extension("meta.json");
    let Ok(info) = std::fs::symlink_metadata(&meta_path) else {
        return;
    };
    if !info.is_file() || info.len() > 64 * 1024 {
        return;
    }
    let Ok(bytes) = std::fs::read(meta_path) else {
        return;
    };
    let Ok(meta) = serde_json::from_slice::<Value>(&bytes) else {
        return;
    };
    apply_claude_label(row, &meta);
}

pub fn apply_claude_label(row: &mut HistorySession, meta: &Value) {
    let Some(text) = meta["description"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
    else {
        return;
    };
    row.title = title_from_text(text);
    row.member_name = match meta["agentType"].as_str() {
        Some("workflow-subagent") => Some("工作流".into()),
        Some(kind) if !kind.trim().is_empty() => Some(title_from_text(kind)),
        _ => None,
    };
}


pub fn default_owns_path(_: &Path, _: &Path) -> bool { true }
pub fn default_read_path(path: &Path) -> PathBuf { path.to_path_buf() }
pub fn default_delete_file(path: &Path) -> Result<(), String> {
    std::fs::remove_file(path).map_err(|e| format!("删除失败: {e}"))
}

pub fn no_prose_line(_: &str) -> Option<(String, String, Option<String>)> { None }
pub fn standard_prose_from_value(value: &Value, message: &Value) -> Option<(String, String, Option<String>)> {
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


pub fn accepts_all(_: &Path) -> bool { true }
pub fn no_titles(_: &Path) -> HashMap<String,String> { HashMap::new() }

pub fn home_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
}

pub fn mtime_ms(meta: &std::fs::Metadata) -> u128 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis())
        .unwrap_or(0)
}


pub fn read_tail_from_file(file: &mut File, max_bytes: u64) -> std::io::Result<String> {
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

pub fn read_tail(path: &Path, max_bytes: u64) -> std::io::Result<String> {
    let mut file = File::open(path)?;
    read_tail_from_file(&mut file, max_bytes)
}

pub fn summarize_assistant_text(raw: &str) -> Option<String> {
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

pub fn assistant_text_from_content(content: &Value, codex: bool) -> String {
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

pub fn is_error_flag(value: &Value) -> bool {
    value["is_error"] == true
        || value["isError"] == true
        || value["isApiErrorMessage"] == true
        || matches!(
            value["stopReason"].as_str().or_else(|| value["stop_reason"].as_str()),
            Some("error")
        )
}

pub fn is_compaction_text(text: &str) -> bool {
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

pub fn is_compaction_record(value: &Value) -> bool {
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

pub fn compaction_summary_text(value: &Value) -> String {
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

pub fn extract_last_assistant_message(agent: &str, tail: &str) -> Option<String> {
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
pub fn claude_slug(cwd: &str) -> String {
    cwd.trim()
        .chars()
        .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '-' })
        .collect()
}

/// omp stores cwds under the home directory relative to it:
/// `C:\Users\me\AppData\x` -> `-AppData-x`.
pub fn pi_home_slug(cwd: &str) -> Option<String> {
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


pub fn block(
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

pub fn text_block(text: &str) -> HerdrTurnBlock {
    block("text", Some(text.to_string()), None, None, None, None, false)
}

pub fn thinking_block(text: &str) -> HerdrTurnBlock {
    block("thinking", Some(text.to_string()), None, None, None, None, false)
}

pub fn tool_use_block(id: Option<&str>, name: &str, input: &Value) -> HerdrTurnBlock {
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

pub fn tool_result_block(id: Option<&str>, name: Option<&str>, output: &str, is_error: bool) -> HerdrTurnBlock {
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

pub fn content_text(content: &Value) -> String {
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

pub fn json_value(value: &Value) -> Value {
    if let Some(raw) = value.as_str() {
        serde_json::from_str(raw).unwrap_or_else(|_| Value::String(raw.to_string()))
    } else {
        value.clone()
    }
}

pub fn push_turn(turns: &mut Vec<HerdrTurn>, role: &str, timestamp: Option<&str>, blocks: Vec<HerdrTurnBlock>) {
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

pub fn append_block(turns: &mut Vec<HerdrTurn>, timestamp: Option<&str>, item: HerdrTurnBlock) {
    if let Some(last) = turns.last_mut() {
        if last.role == "assistant" {
            last.blocks.push(item);
            return;
        }
    }
    push_turn(turns, "assistant", timestamp, vec![item]);
}

pub fn attach_result(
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
pub fn model_selector(event: &Value) -> Option<String> {
    let id = event["modelId"].as_str().or_else(|| event["model"].as_str())?;
    match event["provider"].as_str().filter(|p| !p.is_empty()) {
        Some(provider) if !id.starts_with(&format!("{provider}/")) => Some(format!("{provider}/{id}")),
        _ => Some(id.to_string()),
    }
}

pub fn is_noise_user_text(text: &str) -> bool {
    let trimmed = text.trim_start();
    trimmed.starts_with("<environment_context>")
        || trimmed.starts_with("<user_instructions>")
        || trimmed.starts_with("<turn_aborted>")
        || trimmed.starts_with("<permissions instructions>")
}

pub fn extract_agy_user_text(raw: &str) -> String {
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

pub fn is_safe_agy_session_id(sid: &str) -> bool {
    !sid.is_empty()
        && sid.len() <= 128
        && sid
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

pub fn agy_session_id_from_path(path: &Path) -> Option<String> {
    let parts: Vec<String> = path
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    let idx = parts.iter().rposition(|p| p.eq_ignore_ascii_case("brain"))?;
    let id = parts.get(idx + 1)?;
    (!id.is_empty() && !id.starts_with('.')).then(|| id.clone())
}

pub fn extract_agy_workspace_cwd(raw: &str) -> Option<String> {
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

pub fn agy_preferred_transcript_path(path: &Path) -> PathBuf {
    if path.file_name().and_then(|n| n.to_str()) == Some("transcript.jsonl") {
        let full = path.with_file_name("transcript_full.jsonl");
        if full.is_file() {
            return full;
        }
    }
    path.to_path_buf()
}

pub fn unwrap_agy_compact_value(val: &Value) -> Value {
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


pub fn event_time_ms(value: &Value) -> Option<u64> {
    if let Some(ms) = value.as_u64() {
        return if ms > 0 && ms < 10_000_000_000 { ms.checked_mul(1000) } else { Some(ms) };
    }
    chrono::DateTime::parse_from_rfc3339(value.as_str()?).ok()?.timestamp_millis().try_into().ok()
}


pub fn collect_jsonl(dir: &Path, depth: usize, max_depth: usize, out: &mut Vec<PathBuf>) {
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
pub fn collect_agy_transcripts(root: &Path, limit: usize, out: &mut Vec<PathBuf>) {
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

pub fn is_galaxia_group_chat_text(text: &str) -> bool {
    text.lines().any(|line| {
        let trimmed = line.trim_start();
        trimmed.starts_with("<!-- astrism:swarm-room")
            || trimmed.contains("你在 Galaxia 多 Agent 群聊「")
            || trimmed.contains("你在 Swarm 多 Agent 群聊「")
    })
}

pub fn is_galaxia_first_user_message(text: &str) -> bool {
    let trimmed = text.trim();
    !trimmed.is_empty()
        && !is_noise_user_text(trimmed)
        && !is_compaction_text(trimmed)
        && is_galaxia_group_chat_text(trimmed)
}

pub fn user_title(text: &str) -> String {
    let cleaned = strip_injected_memory_blocks(text);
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

pub fn title_from_text(text: &str) -> String {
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


pub fn history_status(format: &str, tail: &str, mtime: u128, parser: fn(&str)->Parsed) -> String {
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
    let turns = parser(tail).turns;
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

pub fn peek_json_history(path: &Path, agent: &str, mtime: u128, setup_only: bool, record: HistoryRecord, parser: fn(&str)->Parsed) -> Option<HistorySession> {
    let file = File::open(path).ok()?;
    let mut reader = BufReader::new(file);
    let mut row = read_history_head(&mut reader, path, agent, mtime, setup_only, record)?;
    let mut file = reader.into_inner();
    if let Ok(tail) = read_tail_from_file(&mut file, MAX_LAST_MESSAGE_BYTES) {
        row.last_message = extract_last_assistant_message(agent, &tail);
        row.status = history_status(agent, &tail, mtime, parser);
    }
    Some(row)
}


#[derive(Default)]
pub struct HistoryHead {
    pub session_id: String, pub cwd: String, pub model: Option<String>, pub title: String,
    pub created_at: Option<u64>, pub branch: Option<String>, pub history_base: Option<HistoryBase>,
    pub forked_from: Option<String>, pub parent_thread: Option<String>, pub origin: Origin,
    pub member_name: Option<String>, pub setup_only: bool,
}
pub type HistoryRecord = fn(&mut HistoryHead, &Value, &Path) -> Option<()>;


pub fn shared_history_record(head: &mut HistoryHead, value: &Value, _path: &Path) -> Option<()> {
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

pub fn read_history_head(reader: impl BufRead, path: &Path, agent: &str, mtime: u128, setup_only: bool, record: HistoryRecord) -> Option<HistorySession> {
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
        if !head.setup_only && !head.session_id.is_empty() && !head.cwd.is_empty() && !head.title.is_empty() && head.model.is_some() {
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


pub fn codex_thread_names(index: &str) -> HashMap<String, String> {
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

pub fn explicit_title_from_record(value: &Value) -> Option<String> {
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

pub fn latest_explicit_title_in_jsonl(text: &str) -> Option<String> {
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


pub fn normalize_fs_path(path: &Path) -> String {
    let resolved = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    resolved
        .to_string_lossy()
        .replace('\\', "/")
        .to_lowercase()
}


pub fn claude_file_matches(path: &Path, sid: &str) -> bool {
    path.extension().and_then(|s| s.to_str()) == Some("jsonl")
        && path.file_stem().and_then(|s| s.to_str()) == Some(sid)
}


pub fn pi_session_paths(agent: &str, cwd: &str, sid: &str) -> Vec<PathBuf> {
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


static HISTORY_CACHE: std::sync::LazyLock<std::sync::Mutex<HashMap<PathBuf,(u128,u64,HistorySession)>>> = std::sync::LazyLock::new(Default::default);
pub fn list_rows(spec:&TranscriptSpec, root:&Path,limit:usize)->Vec<HistorySession>{
    let names=(spec.titles)(root);
    all_paths(spec,root,limit).into_iter().filter_map(|path|{
        let meta=std::fs::metadata(&path).ok()?;
        let mtime=mtime_ms(&meta);
        let cached=HISTORY_CACHE.lock().ok().and_then(|cache|cache.get(&path).cloned()).filter(|(old,size,_)|*old==mtime&&*size==meta.len());
        let mut row=if let Some((_,_,row))=cached{row}else{
            let row=(spec.peek)(&path,mtime)?;
            if let Ok(mut cache)=HISTORY_CACHE.lock(){cache.insert(path.clone(),(mtime,meta.len(),row.clone()));}
            row
        };
        if let Some(name)=names.get(&row.session_id){row.title.clone_from(name);}
        Some(row)
    }).collect()
}
fn all_paths(spec: &TranscriptSpec, root: &Path, limit: usize)->Vec<PathBuf>{
 let mut paths=Vec::new(); (spec.collect)(root,limit,&mut paths);
 let canonical=root.canonicalize().ok();
 paths.into_iter().filter(|p|(spec.accepts)(p)&&(spec.owns_path)(p,root)&&canonical.as_ref().is_some_and(|r|p.canonicalize().ok().is_some_and(|path|path.starts_with(r)))).collect()
}
fn find_path(spec:&TranscriptSpec, sid:&str)->Option<PathBuf>{
 if let Some(find)=spec.find{return find(sid,None);}
 all_paths(spec,&(spec.root)()?,0).into_iter().find(|p|p.file_stem().and_then(|s|s.to_str()).is_some_and(|s|s==sid||s.contains(sid)))
}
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

pub fn dispatch(spec:&TranscriptSpec,method:&str,p:&Value)->crate::Reply{
 let path=|| crate::text(p,"path").map(PathBuf::from);
 let root=|| p["root"].as_str().map(PathBuf::from).or_else(spec.root);
 let verify=|path:&Path| {
   root().is_some_and(|r| ((path.canonicalize().ok()).zip(r.canonicalize().ok())).is_some_and(|(p,r)|p.starts_with(&r)) && (spec.owns_path)(path,&r))
 };
 let result=match method{
   "agent.transcript.root"=>json!((spec.root)()),
   "agent.transcript.list"=>{
      let Some(root)=root()else{return Ok(json!([]))};
      json!(list_rows(spec,&root,p["limit"].as_u64().unwrap_or(0) as usize))
   },
   "agent.transcript.peek"=>{let path=path()?;if !verify(&path){return Ok(Value::Null)};json!((spec.peek)(&path,p["mtime"].as_u64().unwrap_or(0) as u128))},
   "agent.transcript.parse"=>json!((spec.parse)(crate::text(p,"text")?)),
   "agent.transcript.load"=>{
      let path=path()?;
      if !verify(&path){return Ok(Value::Null)}
      let preferred=if p["root"].is_string(){path}else{(spec.preferred_read_path)(&path)};
      if !verify(&preferred){return Ok(Value::Null)}
      let previous:Vec<HistorySpan>=crate::decode(&p["previous"])?;
      let owner=crate::text(p,"owner")?;
      let Some((content,end,clipped))=read_with_history(&preferred,p["snapshotEnd"].as_u64(),p["maxBytes"].as_u64().unwrap_or(u64::MAX),&previous,owner,verify)
        else{return Ok(Value::Null)};
      json!({"parsed":(spec.parse)(&content),"end":end,"clipped":clipped})
   },
   "agent.transcript.tailParse"=>{
      let path=path()?;
      if !verify(&path){return Ok(Value::Null)}
      let content=read_tail(&path,p["maxBytes"].as_u64().unwrap_or(u64::MAX)).map_err(|e|e.to_string())?;
      json!((spec.parse)(&content))
   },
   "agent.transcript.owns"=>json!(verify(&path()?)),
   "agent.transcript.preferred"=>{let path=path()?;if !verify(&path){return Ok(Value::Null)};json!((spec.preferred_read_path)(&path))},
   "agent.transcript.delete"=>{let path=path()?;if !verify(&path){return Err("Transcript outside registered root".into())};(spec.delete_file)(&path)?;if let Ok(mut cache)=HISTORY_CACHE.lock(){cache.remove(&path);}Value::Null},
   "agent.transcript.find"=>json!(find_path(spec,crate::text(p,"session")?)),
   "agent.transcript.candidates"=>{
     let sid=crate::text(p,"session")?;
     if p["root"].is_string(){
       let Some(root)=root()else{return Ok(json!([]))};
       json!(all_paths(spec,&root,0).into_iter().filter(|path|path.file_stem().and_then(|s|s.to_str())==Some(sid)).collect::<Vec<_>>())
     }else{json!((spec.find_chat_session)(sid,crate::text(p,"cwd")?))}
   },
   "agent.transcript.titles"=>{
      let sids:Vec<String>=crate::decode(&p["sessions"])?;
      if let Some(titles)=spec.native_titles{json!(titles(p["agent"].as_str().unwrap_or_default(),&sids))}else{
        let mut out=HashMap::new();
        for sid in sids{if let Some(path)=find_path(spec,&sid){if let Ok(tail)=read_tail(&path,128*1024){if let Some(title)=latest_explicit_title_in_jsonl(&tail){out.insert(sid,title);}}}}
        json!(out)
      }
   },
   "agent.transcript.prose"=>{let lines:Vec<String>=crate::decode(&p["lines"])?;json!(lines.iter().map(|line|(spec.prose_line)(line)).collect::<Vec<_>>())},
   _=>return Err(format!("Unknown transcript method {method}"))
 };
 Ok(result)
}
