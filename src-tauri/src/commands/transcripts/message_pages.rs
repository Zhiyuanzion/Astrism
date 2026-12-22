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

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn request(before: Option<u64>) -> Request {
        Request {
            id: "fixture".into(),
            before,
        }
    }
    fn record(text: &str) -> String {
        serde_json::json!({"type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":text}]}}).to_string()+"\n"
    }

    #[test]
    fn filters_non_message_records_and_handles_native_formats() {
        assert!(prose(
            "codex",
            r#"{"type":"response_item","payload":{"type":"function_call_output","output":"消息"}}"#,
            1
        )
        .is_none());
        assert!(prose("codex",r#"{"type":"response_item","payload":{"type":"message","role":"user","content":"<environment_context>hidden"}}"#,1).is_none());
        assert!(prose(
            "claude",
            r#"{"type":"user","message":{"content":[{"type":"tool_result","text":"hidden"}]}}"#,
            1
        )
        .is_none());
        assert!(prose(
            "omp",
            r#"{"type":"message","message":{"role":"toolResult","content":"hidden"}}"#,
            1
        )
        .is_none());
        for agent in ["pi", "omp"] {
            assert_eq!(prose(agent,r#"{"type":"message","message":{"role":"assistant","content":[{"type":"thinking","text":"hidden"},{"type":"text","text":"可见"}]}}"#,1).unwrap().text,"可见");
        }
        assert_eq!(
            prose(
                "claude",
                r#"{"type":"user","message":{"content":"中文"}}"#,
                1
            )
            .unwrap()
            .text,
            "中文"
        );
    }

    #[test]
    fn case_insensitive_search_returns_newest_hit_and_frozen_context() {
        let old = record("先前的语句") + &record("早期 Tcp") + &record("中文 TCP 测试 🌱");
        let mut file = Cursor::new(old.clone() + &record("后续"));
        let (hits, _) = read_page(&mut file, "codex", &request(None), Some("tcp"), WINDOW).unwrap();
        assert_eq!(hits.messages.len(), 1);
        assert_eq!(hits.messages[0].end, old.len() as u64);
        let (page, _) = read_page(
            &mut file,
            "codex",
            &request(Some(hits.messages[0].end)),
            None,
            WINDOW,
        )
        .unwrap();
        assert_eq!(page.messages.len(), 3);
        assert_eq!(page.messages[2].text, "中文 TCP 测试 🌱");
        let (older, _) = read_page(
            &mut file,
            "codex",
            &request(hits.before),
            Some("tcp"),
            WINDOW,
        )
        .unwrap();
        assert_eq!(older.messages[0].text, "早期 Tcp");
        assert!(read_page(&mut file, "codex", &request(Some(1000000)), None, WINDOW).is_none());
    }

    #[test]
    fn page_boundaries_do_not_skip_or_repeat_messages() {
        let data: String = (0..145).map(|i| record(&format!("消息{i}"))).collect();
        for cap in [421, WINDOW] {
            let mut file = Cursor::new(data.as_bytes());
            let mut before = None;
            let mut seen = Vec::new();
            for _ in 0..160 {
                let (page, _) = read_page(&mut file, "codex", &request(before), None, cap).unwrap();
                assert!(!page.skipped);
                seen.extend(page.messages.into_iter().rev().map(|m| m.text));
                if page.before.is_none() {
                    break;
                }
                assert!(page.before < before.or(Some(data.len() as u64)));
                before = page.before;
            }
            assert_eq!(
                seen,
                (0..145)
                    .rev()
                    .map(|i| format!("消息{i}"))
                    .collect::<Vec<_>>()
            );
        }
    }

    #[test]
    fn oversized_or_broken_line_cannot_stall_scanning() {
        let mut data = record("保留").into_bytes();
        data.extend([255, 10]);
        data.extend(vec![b'x'; 4096]);
        data.push(10);
        let mut file = Cursor::new(data);
        let mut before = None;
        let mut found = false;
        for _ in 0..15 {
            let (page, _) = read_page(&mut file, "codex", &request(before), None, 512).unwrap();
            if page.messages.iter().any(|m| m.text == "保留") {
                found = true;
            }
            before = page.before;
            if before.is_none() {
                break;
            }
        }
        assert!(found && before.is_none());
    }

    #[test]
    #[ignore = "read-only integration check against the local indexed agent stores"]
    fn local_read_and_search() {
        let rows = super::super::list_history_sessions(None, 0);
        for agent in ["codex", "claude", "omp", "pi"] {
            let mut seen = 0;
            let mut checked = 0;
            for row in rows.iter().filter(|r| r.agent == agent).take(8) {
                seen += 1;
                let req = || Request { id: row.id.clone(), before: None };
                let first = load(vec![req()], None).unwrap().pop().unwrap();
                let Some(last) = first.messages.last() else { continue };
                let query = last.text.chars().take(12).collect::<String>();
                let result = load(vec![req()], Some(query)).unwrap().pop().unwrap();
                assert!(!result.unavailable);
                assert_eq!(result.messages.len(), 1);
                assert!(result.messages[0].end >= last.end);
                checked += 1;
            }
            eprintln!("{agent} native round trips: {checked} / {seen} recent files");
            assert!(seen == 0 || checked > 0);
        }
    }

    #[test]
    fn refuses_unindexed_sources() {
        let pages = load(vec![request(None)], Some("test".into())).unwrap();
        assert!(pages[0].unavailable);
        assert!(load(vec![], Some("  ".into())).is_err());
        assert!(load(vec![], None).is_err());
    }
}
