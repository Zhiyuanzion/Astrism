use astrism_adapter_runtime::transcript::*;
use serde_json::Value;
use std::{path::{Path,PathBuf},fs::File,io::{BufReader,BufRead}};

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
    let row = peek_json_history(path, "pi", mtime, true, shared_history_record, parse)?;
    Some(row)
}
fn collect_provider(root: &Path, _: usize, out: &mut Vec<PathBuf>) { collect_jsonl(root, 0, 8, out); }
fn accepts(path: &Path) -> bool { !path.components().any(|c| c.as_os_str() == "subagent-artifacts") }
fn find_chat_session(sid: &str, cwd: &str) -> Vec<PathBuf> {
    pi_session_paths("pi", cwd, sid)
}

pub(super) fn prose_pi_line(line: &str) -> Option<(String, String, Option<String>)> {
    let value: Value = serde_json::from_str(line).ok()?;
    if value["type"] != "message" {
        return None;
    }
    standard_prose_from_value(&value, &value["message"])
}
pub const SPEC: TranscriptSpec = TranscriptSpec { root, parse, peek, collect: collect_provider, accepts: accepts, titles: no_titles, find: None, terminal_markers: &["pi-coding-agent", "@earendil-works/pi"], terminal_stems: &["pi"], owns_path: default_owns_path, delete_file: default_delete_file, native_titles: None, find_chat_session: find_chat_session, prose_line: prose_pi_line, grouping: GroupingKind::Directory, stem_member_name: false, preferred_read_path: default_read_path };

/// Normalize provider-native usage records without exposing transcript content.
pub fn usage_events(path:&Path,sid:&str,historic:bool)->Option<Vec<Value>>{
    let file=File::open(path).ok()?;
    let mut reader=BufReader::new(file).lines();
    let header=reader.by_ref().take(4).filter_map(|line|serde_json::from_str::<Value>(&line.ok()?).ok()).find(|e|e["type"]=="session")?;
    if header["id"]!=sid{return None}
    let lines:Box<dyn Iterator<Item=std::io::Result<String>>>=if historic{Box::new(reader)}else{Box::new(std::io::Cursor::new(read_tail(path,1024*1024).ok()?).lines())};
    let mut out=Vec::new();
    for line in lines{
        let Ok(event)=serde_json::from_str::<Value>(&line.ok()?)else{continue};
        if event["type"]!="message"{continue}
        let msg=&event["message"];
        let Some(timestamp)=msg["timestamp"].as_u64()else{continue};
        let Some(role)=msg["role"].as_str()else{continue};
        if role=="user"{out.push(serde_json::json!({"timestamp":timestamp,"role":"user"}));}
        else if role=="assistant"&&msg["usage"]["input"].is_u64(){
            let snap=&msg["contextSnapshot"];
            let parts=(||{
                let prompt=snap["promptTokens"].as_u64()?;
                let prefix=snap["nonMessageTokens"].as_u64()?;
                let tools=snap["toolSchemaTokens"].as_u64()?;
                Some(serde_json::json!({"messages":prompt.checked_sub(prefix)?,"tools":tools,"other":prefix.checked_sub(tools)?}))
            })();
            out.push(serde_json::json!({"timestamp":timestamp,"role":"assistant","usage":msg["usage"],"parts":parts}));
        }
    }
    Some(out)
}
pub fn usage_reply(p:&Value)->astrism_adapter_runtime::Reply{
 let path=Path::new(astrism_adapter_runtime::text(p,"path")?);
 let sid=astrism_adapter_runtime::text(p,"session")?;
 let cwd=astrism_adapter_runtime::text(p,"cwd")?;
 let agent=astrism_adapter_runtime::text(p,"agent")?;
 // The caller provides a path chosen by the same package's candidate query.
 // Check it still denotes that session, not an unrelated log.
 if !pi_session_paths(agent,cwd,sid).iter().any(|p|p==path){return Ok(Value::Null)}
 Ok(serde_json::json!(usage_events(path,sid,p["historic"]==true)))
}
#[cfg(test)]
mod usage_tests {
 use super::*;
 #[test] fn usage_records_only_include_verified_session_and_counts(){
   let fixture=tempfile::NamedTempFile::new().unwrap();
   std::fs::write(fixture.path(),r#"{"type":"session","id":"s"}
{"type":"message","message":{"timestamp":102,"role":"user","content":"private"}}
{"type":"message","message":{"timestamp":108,"role":"assistant","usage":{"input":16,"cacheRead":110,"output":2},"contextSnapshot":{"promptTokens":126,"nonMessageTokens":36,"toolSchemaTokens":20}}}"#).unwrap();
   assert!(usage_events(fixture.path(),"wrong",true).is_none());
   let rows=usage_events(fixture.path(),"s",true).unwrap();
   assert_eq!(rows.len(),2);
   assert_eq!(rows[1]["parts"],serde_json::json!({"messages":90,"tools":20,"other":16}));
   assert!(rows[0].get("content").is_none());
 }
}
