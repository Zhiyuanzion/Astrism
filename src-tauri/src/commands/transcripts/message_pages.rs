//! On-demand, bounded reads of user and assistant prose. The renderer passes
//! IDs from the public sidebar index, never filesystem paths or shell input.
use super::{is_noise_user_text, session_agent_for_path, HistorySession};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex};

const WINDOW: u64 = 4 * 1024 * 1024;
const MAX_BATCH: u64 = 32 * 1024 * 1024;
const MAX_MESSAGES: usize = 60;

#[derive(Clone)]
struct Source {
    path: PathBuf,
    agent: String,
}

static SOURCES: LazyLock<Mutex<HashMap<String, Source>>> = LazyLock::new(Default::default);

pub(super) fn index(rows: &[HistorySession]) {
    let sources = rows
        .iter()
        .filter(|r| r.parent_thread.is_none() && r.member_name.is_none())
        .map(|r| {
            (
                r.id.clone(),
                Source {
                    path: PathBuf::from(&r.path),
                    agent: r.agent.clone(),
                },
            )
        })
        .collect();
    if let Ok(mut guard) = SOURCES.lock() {
        *guard = sources;
    }
}

#[derive(Debug, Deserialize)]
pub struct Request {
    id: String,
    before: Option<u64>,
}

#[derive(Default, Serialize, Debug)]
pub struct Page {
    id: String,
    before: Option<u64>,
    messages: Vec<Message>,
    skipped: bool,
    unavailable: bool,
}

#[derive(Debug, Serialize)]
struct Message {
    role: String,
    text: String,
    timestamp: Option<String>,
    end: u64,
}

// Exclude thinking, tool input/results, attachments, command metadata and
// duplicate event_msg records even if they contain the requested phrase.
fn prose(agent: &str, line: &str, end: u64) -> Option<Message> {
    if agent == "codex" {
        // Most bytes in large rollouts are tool output, images and traces.
        // Skip these records before allocating the JSON value.
        let head = &line[..line.floor_char_boundary(line.len().min(280))];
        if !head.contains("\"response_item\"") || !head.contains("\"message\"") {
            return None;
        }
    }
    let value: Value = serde_json::from_str(line).ok()?;
    if agent == "kimi" {
        let (role, text) = if value["type"] == "turn.prompt" && value["origin"]["kind"] == "user" {
            ("user", super::content_text(&value["input"]))
        } else if value["type"] == "context.append_loop_event" && value["event"]["type"] == "content.part"
            && value["event"]["part"]["type"] == "text" {
            ("assistant", value["event"]["part"]["text"].as_str()?.to_owned())
        } else { return None; };
        let text = if role == "user" { crate::plugins::mirage::strip_injected_memory_blocks(&text) } else { text };
        if text.trim().is_empty() || (role == "user" && is_noise_user_text(&text)) { return None; }
        return Some(Message { role: role.into(), text, timestamp: super::event_time_ms(&value["time"])
            .and_then(|ms| chrono::DateTime::from_timestamp_millis(ms as i64)).map(|dt| dt.to_rfc3339()), end });
    }
    let message = match agent {
        "codex" if value["type"] == "response_item" && value["payload"]["type"] == "message" => {
            &value["payload"]
        }
        "claude"
            if matches!(value["type"].as_str(), Some("user" | "assistant"))
                && value["isMeta"] != true =>
        {
            &value["message"]
        }
        "pi" | "omp" if value["type"] == "message" => &value["message"],
        _ => return None,
    };
    let role = message["role"]
        .as_str()
        .or_else(|| value["type"].as_str())?;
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
    Some(Message {
        role: role.into(),
        text: text.into(),
        timestamp: value["timestamp"].as_str().map(str::to_owned),
        end,
    })
}

fn snippet(text: &str, needle: &str) -> Option<String> {
    let lower = text.to_lowercase();
    let offset = lower.find(needle)?;
    let left = lower[..offset].chars().count().saturating_sub(48);
    let width = needle.chars().count() + 116;
    let mut chars = text.chars().skip(left);
    let body: String = chars.by_ref().take(width).collect();
    Some(format!(
        "{}{}{}",
        if left > 0 { "…" } else { "" },
        body,
        if chars.next().is_some() { "…" } else { "" }
    ))
}

// Scan backwards, ending each next page at the exact beginning of the
// oldest consumed line. Appends after the first read cannot shift offsets.
fn read_page(
    input: &mut (impl Read + Seek),
    agent: &str,
    request: &Request,
    needle: Option<&str>,
    cap: u64,
) -> Option<(Page, u64)> {
    let len = input.seek(SeekFrom::End(0)).ok()?;
    let end = request.before.unwrap_or(len);
    if end > len || end == 0 {
        return None;
    }
    let start = end.saturating_sub(cap);
    let offset = start.saturating_sub(1);
    input.seek(SeekFrom::Start(offset)).ok()?;
    let mut bytes = vec![0; (end - offset) as usize];
    input.read_exact(&mut bytes).ok()?;
    let mut page = Page {
        id: request.id.clone(),
        ..Default::default()
    };
    let skip = if start == 0 {
        0
    } else if let Some(i) = bytes.iter().position(|&b| b == b'\n') {
        i + 1
    } else {
        bytes.len()
    };
    let mut before = offset + skip as u64;
    if before >= end {
        // A single oversized record must not trap subsequent pages in a loop.
        page.skipped = true;
        page.before = (start > 0).then_some(start);
        return Some((page, end - start));
    }
    let valid = &bytes[skip..];
    let mut cursor = end;
    let mut consume = |line: Option<&str>, size: usize| {
        let record_end = cursor;
        cursor -= size as u64;
        let Some(line) = line else {
            page.skipped = true;
            return false;
        };
        let Some(mut message) = prose(agent, line.trim(), record_end) else {
            return false;
        };
        if let Some(q) = needle {
            let Some(excerpt) = snippet(&message.text, q) else {
                return false;
            };
            message.text = excerpt;
        }
        page.messages.push(message);
        if needle.is_some() || page.messages.len() >= MAX_MESSAGES {
            before = cursor;
            return true;
        }
        false
    };
    if let Ok(text) = std::str::from_utf8(valid) {
        text.split_inclusive('\n')
            .rev()
            .any(|s| consume(Some(s), s.len()));
    } else {
        // Keep exact offsets even if a writer stopped in the middle of a character.
        valid
            .split_inclusive(|&b| b == b'\n')
            .rev()
            .any(|s| consume(std::str::from_utf8(s).ok(), s.len()));
    }
    page.messages.reverse();
    page.before = (before > 0).then_some(before);
    Some((page, end - start))
}

pub fn load(requests: Vec<Request>, query: Option<String>) -> Result<Vec<Page>, String> {
    let query = query.map(|q| q.trim().to_lowercase());
    if query
        .as_ref()
        .is_some_and(|q| q.is_empty() || q.chars().count() > 256)
    {
        return Err("请输入 1 到 256 个字符".into());
    }
    if requests.len() > 64 || (query.is_none() && requests.len() != 1) {
        return Err("请求的会话数量不正确".into());
    }
    let work: Vec<_> = {
        let sources = SOURCES.lock().map_err(|_| "会话目录暂不可用")?;
        requests
            .into_iter()
            .map(|r| {
                let source = sources.get(&r.id).cloned();
                (r, source)
            })
            .collect()
    };
    let mut spent = 0;
    let mut pages = Vec::new();
    for (request, source) in work {
        if spent >= MAX_BATCH {
            break;
        }
        let result = source.and_then(|s| {
            if session_agent_for_path(&s.path)? != s.agent || s.path.extension()? != "jsonl" {
                return None;
            }
            read_page(
                &mut File::open(&s.path).ok()?,
                &s.agent,
                &request,
                query.as_deref(),
                WINDOW,
            )
        });
        if let Some((page, bytes)) = result {
            spent += bytes;
            pages.push(page);
        } else {
            pages.push(Page {
                id: request.id,
                unavailable: true,
                ..Default::default()
            });
        }
    }
    Ok(pages)
}
