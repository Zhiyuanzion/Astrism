use astrism_adapter_runtime::transcript::*;
use serde_json::Value;
use std::path::{Path, PathBuf};

fn codebuddy_slug(cwd: &str) -> String {
    let mut out = String::with_capacity(cwd.len());
    let mut prev_dash = false;
    for (i, ch) in cwd.trim().chars().enumerate() {
        if i == 0 && ch.is_ascii_alphabetic() {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if ch.is_ascii_alphanumeric() {
            out.push(ch);
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    out
}

fn content_items_text(content: &Value) -> String {
    if let Some(s) = content.as_str() {
        return s.to_string();
    }
    let Some(arr) = content.as_array() else {
        return String::new();
    };
    let mut parts = Vec::new();
    for item in arr {
        let text = item["text"]
            .as_str()
            .or_else(|| item["thinking"].as_str())
            .or_else(|| item["content"].as_str())
            .unwrap_or("");
        if !text.trim().is_empty() {
            parts.push(text);
        }
    }
    parts.join("\n")
}

// CodeBuddy stores some internal events as user messages. A quoted tag alone
// is not evidence of an internal event.
fn internal_message(value: &Value) -> bool {
    if value["type"] != "message" || value["role"] != "user" {
        return false;
    }
    let data = &value["providerData"];
    if data["isMeta"] == true || data["isCompactInternal"] == true {
        return true;
    }
    if data["skipRun"] != true {
        return false;
    }
    let text = content_items_text(&value["content"]);
    let text = text.trim();
    [("<system-reminder>", "</system-reminder>"),
     ("<local-command-stdout>", "</local-command-stdout>"),
     ("<local-command-stderr>", "</local-command-stderr>")]
        .iter().any(|(start, end)| text.starts_with(start) && text.ends_with(end))
}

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
        if let Some(sid) = value["sessionId"].as_str().filter(|s| !s.trim().is_empty()) {
            parsed.session_id = Some(sid.to_string());
        }
        if let Some(m) = value["model"]
            .as_str()
            .or_else(|| value["providerData"]["requestModelId"].as_str())
            .or_else(|| value["providerData"]["model"].as_str())
            .filter(|s| !s.trim().is_empty())
        {
            parsed.model = Some(m.to_string());
        }
        let kind = value["type"].as_str().unwrap_or("");
        let ts_owned = value["timestamp"].as_i64().map(|n| n.to_string());
        let timestamp = value["timestamp"].as_str().or(ts_owned.as_deref());

        match kind {
            "message" if !internal_message(&value) => {
                let role = value["role"].as_str().unwrap_or("");
                let body = content_items_text(&value["content"]);
                if body.trim().is_empty() {
                    continue;
                }
                if role == "user" {
                    let turn_role = if is_compaction_text(&body) {
                        "compaction"
                    } else {
                        "user"
                    };
                    push_turn(&mut parsed.turns, turn_role, timestamp, vec![text_block(&body)]);
                } else if role == "assistant" {
                    push_turn(
                        &mut parsed.turns,
                        "assistant",
                        timestamp,
                        vec![text_block(&body)],
                    );
                }
            }
            "reasoning" => {
                let raw = content_items_text(&value["content"]);
                let think = if !raw.trim().is_empty() {
                    raw
                } else {
                    value["providerData"]["reasoning"]
                        .as_str()
                        .unwrap_or("")
                        .to_string()
                };
                if !think.trim().is_empty() {
                    push_turn(
                        &mut parsed.turns,
                        "assistant",
                        timestamp,
                        vec![thinking_block(&think)],
                    );
                }
            }
            "function_call" => {
                let name = value["name"].as_str().unwrap_or("tool");
                let call_id = value["callId"].as_str().or_else(|| value["id"].as_str());
                let args_val = match &value["arguments"] {
                    Value::String(s) => serde_json::from_str::<Value>(s)
                        .unwrap_or_else(|_| Value::String(s.clone())),
                    other => other.clone(),
                };
                let mut blocks = Vec::new();
                if let Some(reason) = value["providerData"]["reasoning"]
                    .as_str()
                    .filter(|s| !s.trim().is_empty())
                {
                    blocks.push(thinking_block(reason));
                }
                blocks.push(tool_use_block(call_id, name, &args_val));
                push_turn(&mut parsed.turns, "assistant", timestamp, blocks);
            }
            "function_call_result" => {
                let call_id = value["callId"].as_str();
                let name = value["name"].as_str();
                let output = value["output"]["text"]
                    .as_str()
                    .map(str::to_string)
                    .unwrap_or_else(|| content_text(&value["output"]));
                let is_error = matches!(
                    value["status"].as_str(),
                    Some("error" | "failed" | "rejected")
                ) || value["isError"] == true;
                attach_result(&mut parsed.turns, call_id, name, &output, is_error);
            }
            _ => {}
        }
    }
    parsed
}

fn record(head: &mut HistoryHead, value: &Value, _path: &Path) -> Option<()> {
    if internal_message(value) {
        return Some(());
    }
    let kind = value["type"].as_str().unwrap_or("");
    head.setup_only &= matches!(
        kind,
        "session-meta" | "file-history-snapshot" | "ai-title" | "context-usage"
    );
    if head.session_id.is_empty() {
        if let Some(sid) = value["sessionId"].as_str().filter(|s| !s.trim().is_empty()) {
            head.session_id = sid.to_string();
        }
    }
    if head.cwd.is_empty() {
        if let Some(cwd) = value["cwd"].as_str().filter(|s| !s.trim().is_empty()) {
            head.cwd = cwd.to_string();
        }
    }
    if head.model.is_none() {
        head.model = value["model"]
            .as_str()
            .or_else(|| value["providerData"]["requestModelId"].as_str())
            .or_else(|| value["providerData"]["model"].as_str())
            .filter(|s| !s.trim().is_empty())
            .map(str::to_string);
    }
    if kind == "ai-title" {
        if let Some(title) = value["aiTitle"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
            head.title = title.to_string();
        }
    }
    if head.title.is_empty() && kind == "message" && value["role"].as_str() == Some("user") {
        let user_text = content_items_text(&value["content"]);
        if is_galaxia_first_user_message(&user_text) {
            return None;
        }
        head.title = user_title(&user_text);
    }
    Some(())
}

fn root() -> Option<PathBuf> {
    home_dir().map(|home| home.join(".codebuddy").join("projects"))
}

fn peek(path: &Path, mtime: u128) -> Option<HistorySession> {
    peek_json_history(path, "codebuddy", mtime, true, record, parse)
}

fn collect_provider(root: &Path, _: usize, out: &mut Vec<PathBuf>) {
    collect_jsonl(root, 0, 8, out);
}

fn accepts(path: &Path) -> bool {
    path.extension().is_some_and(|e| e == "jsonl")
        && !path.components().any(|c| c.as_os_str() == "subagents")
}

fn all_project_files(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    collect_jsonl(root, 0, 4, &mut out);
    out
}

fn find_chat_session(sid: &str, cwd: &str) -> Vec<PathBuf> {
    let Some(root) = root() else {
        return Vec::new();
    };
    if !cwd.is_empty() {
        for slug in [codebuddy_slug(cwd), claude_slug(cwd)] {
            if slug.is_empty() {
                continue;
            }
            let candidate = root.join(&slug).join(format!("{sid}.jsonl"));
            if candidate.is_file() {
                return vec![candidate];
            }
        }
    }
    all_project_files(&root)
        .into_iter()
        .filter(|p| claude_file_matches(p, sid))
        .collect()
}

fn prose_line(line: &str) -> Option<(String, String, Option<String>)> {
    let value: Value = serde_json::from_str(line).ok()?;
    if value["type"].as_str() != Some("message") || internal_message(&value) {
        return None;
    }
    let role = value["role"].as_str()?;
    if !matches!(role, "user" | "assistant") {
        return None;
    }
    let text = content_items_text(&value["content"]);
    let text = if role == "user" && text.trim_start().starts_with('<') {
        astrism_runtime::envelope::strip_injected_memory_blocks(&text)
    } else {
        text
    };
    if text.trim().is_empty() {
        return None;
    }
    let ts = value["timestamp"]
        .as_str()
        .map(str::to_string)
        .or_else(|| value["timestamp"].as_i64().map(|n| n.to_string()));
    Some((role.to_string(), text, ts))
}

pub const SPEC: TranscriptSpec = TranscriptSpec {
    root,
    parse,
    peek,
    collect: collect_provider,
    accepts,
    titles: no_titles,
    find: None,
    terminal_markers: &["@tencent-ai/codebuddy-code", "@tencent-ai\\codebuddy-code", "codebuddy"],
    terminal_stems: &["codebuddy", "cbc"],
    owns_path: default_owns_path,
    delete_file: default_delete_file,
    native_titles: None,
    find_chat_session,
    prose_line,
    grouping: GroupingKind::Directory,
    stem_member_name: false,
    preferred_read_path: default_read_path,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_windows_cwd_to_codebuddy_slug() {
        assert_eq!(codebuddy_slug(r"D:\code\panel"), "d-code-panel");
        assert_eq!(codebuddy_slug(r"C:\Users\ASUS\AppData\Local\Temp"), "c-Users-ASUS-AppData-Local-Temp");
    }

    #[test]
    fn history_ignores_internal_events_but_keeps_user_examples() {
        let mut head = HistoryHead { setup_only: true, ..Default::default() };
        let mut lines = Vec::new();
        for (flag, text) in [
            ("isMeta", "internal"),
            ("isCompactInternal", "compact instructions"),
            ("skipRun", "<system-reminder>internal</system-reminder>"),
            ("skipRun", "<local-command-stdout>output</local-command-stdout>"),
        ] {
            let event = serde_json::json!({"type":"message", "role":"user", "content":[{"text":text}],
                "providerData":{(flag):true}});
            record(&mut head, &event, Path::new("test.jsonl")).unwrap();
            assert!(prose_line(&event.to_string()).is_none());
            lines.push(event.to_string());
        }
        assert!(head.setup_only && head.title.is_empty());
        let example = "<system-reminder>example</system-reminder>";
        let message = serde_json::json!({"type":"message", "role":"user", "content":example});
        lines.push(message.to_string());
        let parsed = parse(&lines.join("\n"));
        assert_eq!(parsed.turns.len(), 1);
        assert_eq!(parsed.turns[0].blocks[0].text.as_deref(), Some(example));
        let request = serde_json::json!({"type":"message", "role":"user",
            "content":"<astrism_context>\nIris\n</astrism_context>\n\n<astrism_context source=\"turn\">\nmemory\n</astrism_context>\n\n修复导入"});
        record(&mut head, &request, Path::new("test.jsonl")).unwrap();
        assert_eq!(head.title, "修复导入");
        assert_eq!(prose_line(&request.to_string()).unwrap().1, "修复导入");
    }

    #[test]
    fn parses_messages_tools_and_results() {
        let sample = concat!(
            r#"{"type":"session-meta","sessionId":"s1","timestamp":1000}"#, "\n",
            r#"{"type":"message","role":"user","sessionId":"s1","cwd":"d:\\code\\panel","content":[{"type":"input_text","text":"hello"}]}"#, "\n",
            r#"{"type":"function_call","callId":"c1","name":"Bash","arguments":"{\"cmd\":\"ls\"}","providerData":{"requestModelId":"hy4std","reasoning":"check files"}}"#, "\n",
            r#"{"type":"function_call_result","callId":"c1","name":"Bash","status":"completed","output":{"type":"text","text":"ok"}}"#, "\n",
            r#"{"type":"message","role":"assistant","content":[{"type":"output_text","text":"done"}]}"#, "\n",
        );
        let parsed = parse(sample);
        assert_eq!(parsed.session_id.as_deref(), Some("s1"));
        assert_eq!(parsed.model.as_deref(), Some("hy4std"));
        assert_eq!(parsed.turns.len(), 3);
        assert_eq!(parsed.turns[0].role, "user");
        assert_eq!(parsed.turns[1].role, "assistant");
        assert_eq!(parsed.turns[2].role, "assistant");
    }
}
