//! Common structured CLI format shared by the compatible RPC adapters.
use crate::AgentTurnResult;
use serde_json::{json,Value};
fn block_text(block: &Value) -> String {
    match block {
        Value::String(s) => s.clone(),
        Value::Array(parts) => parts
            .iter()
            .filter_map(|p| {
                if p["type"].as_str() == Some("text") {
                    p["text"].as_str().map(str::to_string)
                } else {
                    None
                }
            })
            .collect::<Vec<_>>()
            .join(""),
        Value::Object(_) => block["text"].as_str().map(str::to_string).unwrap_or_default(),
        _ => String::new(),
    }
}

pub fn text_from_blocks(blocks: &Value) -> String {
    blocks
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter(|b| b["type"].as_str() == Some("text"))
                .map(|b| {
                    let t = b["text"].as_str().unwrap_or_default();
                    if t.is_empty() {
                        String::new()
                    } else {
                        format!("{t}\n")
                    }
                })
                .collect::<String>()
                .trim()
                .to_string()
        })
        .unwrap_or_default()
}

/// Parse `pi -p --mode json` stdout: one JSON event per line.
pub fn parse_json_output(stdout: &str) -> AgentTurnResult {
    let mut result = AgentTurnResult {
        mode: "json".to_string(),
        ..Default::default()
    };
    for line in stdout.lines() {
        let Ok(ev) = serde_json::from_str::<Value>(line.trim()) else {
            continue;
        };
        match ev["type"].as_str() {
            Some("session") => {
                result.agent_session_id = ev["id"].as_str().map(str::to_string);
            }
            Some("message_end") => {
                let msg = &ev["message"];
                if msg["role"].as_str() != Some("assistant") {
                    continue;
                }
                let mut text = String::new();
                if let Some(blocks) = msg["content"].as_array() {
                    for block in blocks {
                        match block["type"].as_str() {
                            Some("text") => {
                                if !text.is_empty() {
                                    text.push('\n');
                                }
                                text.push_str(&block_text(block));
                            }
                            Some(t) if t.contains("tool") => {
                                result.tools.push(json!({
                                    "name": block["name"].as_str().or(block["toolName"].as_str()).unwrap_or("tool"),
                                    "input": block.get("arguments").or(block.get("input")).cloned().unwrap_or(Value::Null),
                                    "output": Value::Null,
                                    "is_error": false,
                                }));
                            }
                            _ => {}
                        }
                    }
                }
                if !text.trim().is_empty() {
                    result.reply = text;
                }
                if !msg["model"].is_null() {
                    result.actual_model = msg["model"].as_str().map(str::to_string);
                }
                result.actual_thinking = msg["thinkingLevel"].as_str().map(str::to_string);
                result.cost_usd = msg["usage"]["cost"]["total"].as_f64();
                accumulate_pi_usage(&mut result.turn_usage, &msg["usage"]);
                result.thinking_text = msg["content"]
                    .as_array()
                    .map(|blocks| {
                        blocks
                            .iter()
                            .filter(|b| b["type"].as_str() == Some("thinking"))
                            .map(|b| b["text"].as_str().unwrap_or_default())
                            .collect::<Vec<_>>()
                            .join("\n")
                    })
                    .unwrap_or_default();
            }
            Some("turn_end") => {
                if let Some(results) = ev["toolResults"].as_array() {
                    for tr in results {
                        result.tools.push(json!({
                            "name": tr["toolName"].as_str().or(tr["toolCallName"].as_str()).unwrap_or("tool"),
                            "input": Value::Null,
                            "output": block_text(&tr["content"]),
                            "is_error": tr["isError"].as_bool().unwrap_or(false),
                        }));
                    }
                }
            }
            _ => {}
        }
    }
    result
}

/// Pi/OMP JSON output includes one usage object per completed assistant
/// message, including tool-call messages. Missing fields stay unknown.
pub fn accumulate_pi_usage(total: &mut Value, usage: &Value) {
    let input = usage["input"].as_u64()
        .zip(usage["cacheRead"].as_u64())
        .zip(usage["cacheWrite"].as_u64())
        .map(|((input, read), write)| input.saturating_add(read).saturating_add(write));
    let current = serde_json::json!({
        "input": input, "cached": usage["cacheRead"], "output": usage["output"],
        "cost": usage["cost"]["total"],
    });
    if total.is_null() {
        *total = current;
    } else {
        for key in ["input", "cached", "output"] {
            total[key] = serde_json::json!(total[key].as_u64().zip(current[key].as_u64()).map(|(a,b)| a.saturating_add(b)));
        }
        total["cost"] = serde_json::json!(total["cost"].as_f64().zip(current["cost"].as_f64()).map(|(a,b)| a+b));
    }
    total["last_input"] = serde_json::json!(input);
}
