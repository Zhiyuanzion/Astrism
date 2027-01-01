use super::RecentMessage;
use serde_json::{json, Value};
/// Core instruction appended as the single trailing user message on top of the
/// conversation prefix.
pub const PREDICTION_PROMPT_BASE: &str = concat!(
    "Based strictly on the conversation above, predict the single most likely complete next message ",
    "the user will send next.\n",
    "Rules:\n",
    "- Match the user's language, phrasing style, and conciseness.\n",
    "- Predict a complete, immediately actionable follow-up message (typically 1 short sentence, under 25 words / 60 Chinese characters).\n",
    "- Do NOT call any tools, do NOT explain your reasoning, and do NOT wrap the response in prose.\n",
    "- If the task appears complete or there is no clear next user message, return null for prediction."
);

pub fn prediction_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "prediction": {
                "type": ["string", "null"],
                "description": "The single most likely complete next user message, or null if no strong prediction exists."
            }
        },
        "required": ["prediction"],
        "additionalProperties": false
    })
}

/// Assemble the trailing prompt with the exact JSON schema suffix.
pub fn build_prediction_prompt() -> String {
    let schema = serde_json::to_string(&prediction_schema()).unwrap_or_default();
    format!("{PREDICTION_PROMPT_BASE}\n\nReturn only JSON matching this schema: {schema}.")
}

/// Strip intermediate XML reasoning / tool-call blocks and process-noise lines
/// from an assistant reply while keeping the final execution result intact.
pub fn strip_assistant_noise(raw: &str) -> String {
    const BLOCK_TAGS: &[&str] = &[
        "thinking",
        "think",
        "thought",
        "tool_call",
        "tool_use",
        "tool_result",
        "function_calls",
        "function_call",
        "function_result",
        "tool_code",
    ];
    let mut text = raw.to_string();
    for tag in BLOCK_TAGS {
        text = strip_xml_block(&text, tag);
    }

    let mut out_lines: Vec<String> = Vec::new();
    let mut in_fence = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("```") {
            in_fence = !in_fence;
            out_lines.push(line.to_string());
            continue;
        }
        if !in_fence && is_process_noise_line(trimmed) {
            continue;
        }
        out_lines.push(line.to_string());
    }

    collapse_blank_lines(&out_lines.join("\n"))
}

fn strip_xml_block(input: &str, tag: &str) -> String {
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let lower = input.to_ascii_lowercase();
    let mut result = String::with_capacity(input.len());
    let mut cursor = 0;

    while let Some(rel_start) = lower[cursor..].find(&open) {
        let start = cursor + rel_start;
        let after_name = start + open.len();
        let next_ch = lower[after_name..].chars().next();
        let is_valid_open = matches!(next_ch, Some('>' | ' ' | '\t' | '\n' | '\r' | '/'));
        if !is_valid_open {
            result.push_str(&input[cursor..after_name]);
            cursor = after_name;
            continue;
        }
        let Some(rel_gt) = lower[after_name..].find('>') else {
            // Unclosed opening tag: drop from tag start to end.
            result.push_str(&input[cursor..start]);
            return result;
        };
        let open_end = after_name + rel_gt + 1;
        let is_self_closing = input[after_name..after_name + rel_gt]
            .trim_end()
            .ends_with('/');
        result.push_str(&input[cursor..start]);
        if is_self_closing {
            cursor = open_end;
            continue;
        }
        if let Some(rel_close) = lower[open_end..].find(&close) {
            cursor = open_end + rel_close + close.len();
        } else {
            // Unclosed block tag: drop trailing reasoning/tool payload.
            return result;
        }
    }
    result.push_str(&input[cursor..]);
    result
}

fn is_process_noise_line(trimmed: &str) -> bool {
    if trimmed.is_empty() {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    const NOISE_PREFIXES: &[&str] = &[
        "[tool ",
        "[tool]",
        "[tool:",
        "[tool_call",
        "[tool_result",
        "[thinking",
        "tool call:",
        "tool result:",
        "calling tool:",
        "running tool:",
        "executing tool:",
        "invoking tool:",
        "thought:",
        "thinking:",
    ];
    if NOISE_PREFIXES.iter().any(|p| lower.starts_with(p)) {
        return true;
    }
    const NOISE_CN_PREFIXES: &[&str] = &[
        "【工具调用】",
        "【工具结果】",
        "【思考过程】",
        "正在调用工具：",
        "正在调用工具:",
        "工具调用：",
        "工具调用:",
        "工具结果：",
        "工具结果:",
    ];
    NOISE_CN_PREFIXES.iter().any(|p| trimmed.starts_with(p))
}

fn collapse_blank_lines(input: &str) -> String {
    let mut lines: Vec<&str> = Vec::new();
    let mut blank_run = 0usize;
    for line in input.lines() {
        if line.trim().is_empty() {
            blank_run += 1;
            if blank_run <= 1 && !lines.is_empty() {
                lines.push("");
            }
        } else {
            blank_run = 0;
            lines.push(line.trim_end());
        }
    }
    while lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    lines.join("\n").trim().to_string()
}

/// Build chat messages for Spark **Efficient** mode:
/// - Compact Lumen project state summary (if available) as a system block.
/// - Complete user inputs preserved verbatim.
/// - Final assistant execution results with thinking/tool-call traces and process noise stripped.
/// - Trailing prediction prompt.
pub fn build_efficient_messages(
    lumen_context: Option<&str>,
    recent_turns: &[(String, String)],
) -> Vec<Value> {
    let mut messages: Vec<Value> = Vec::new();
    if let Some(ctx) = lumen_context.map(str::trim).filter(|s| !s.is_empty()) {
        messages.push(json!({
            "role": "system",
            "content": format!("Project state summary (Lumen):\n{ctx}"),
        }));
    }
    for (user_input, assistant_result) in recent_turns {
        let user_text = user_input.trim();
        if !user_text.is_empty() {
            messages.push(json!({
                "role": "user",
                "content": user_text,
            }));
        }
        let cleaned_assistant = strip_assistant_noise(assistant_result);
        if !cleaned_assistant.is_empty() {
            messages.push(json!({
                "role": "assistant",
                "content": cleaned_assistant,
            }));
        }
    }
    messages.push(json!({
        "role": "user",
        "content": build_prediction_prompt(),
    }));
    messages
}

/// Convert a flat list of visible messages into `(complete_user_input, final_assistant_result)`
/// turn pairs for Efficient mode. When multiple assistant messages follow a user turn,
/// prefer the last one that remains non-empty after stripping process/tool noise.
pub(super) fn pair_recent_turns(recent_messages: &[RecentMessage]) -> Vec<(String, String)> {
    let mut turns: Vec<(String, String)> = Vec::new();
    let mut pending_user: Option<String> = None;
    let mut last_assistant: Option<String> = None;

    let flush = |turns: &mut Vec<(String, String)>,
                 user: &mut Option<String>,
                 assistant: &mut Option<String>| {
        if user.is_some() || assistant.is_some() {
            turns.push((
                user.take().unwrap_or_default(),
                assistant.take().unwrap_or_default(),
            ));
        }
    };

    for msg in recent_messages {
        let text = msg.content.trim();
        if text.is_empty() {
            continue;
        }
        match msg.role.trim() {
            "assistant" => {
                let cleaned = strip_assistant_noise(text);
                if !cleaned.is_empty() {
                    last_assistant = Some(cleaned);
                } else if last_assistant.is_none() {
                    last_assistant = Some(text.to_string());
                }
            }
            _ => {
                flush(&mut turns, &mut pending_user, &mut last_assistant);
                pending_user = Some(text.to_string());
            }
        }
    }
    flush(&mut turns, &mut pending_user, &mut last_assistant);
    turns
}

/// Parse a structured JSON prediction response (or `NO_PREDICTION` sentinel).
pub fn parse_prediction_response(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("NO_PREDICTION") {
        return None;
    }
    let candidate = strip_code_fence(trimmed);
    if let Ok(val) = serde_json::from_str::<Value>(candidate) {
        return extract_prediction_value(&val);
    }
    if let (Some(start), Some(end)) = (candidate.find('{'), candidate.rfind('}')) {
        if start < end {
            if let Ok(val) = serde_json::from_str::<Value>(&candidate[start..=end]) {
                return extract_prediction_value(&val);
            }
        }
    }
    None
}

fn strip_code_fence(s: &str) -> &str {
    let t = s.trim();
    if let Some(rest) = t.strip_prefix("```") {
        let after_lang = rest.find('\n').map(|idx| &rest[idx + 1..]).unwrap_or(rest);
        if let Some(body) = after_lang.strip_suffix("```") {
            return body.trim();
        }
        return after_lang.trim();
    }
    t
}

fn extract_prediction_value(val: &Value) -> Option<String> {
    let text = val
        .get("prediction")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| {
            !s.is_empty()
                && !s.eq_ignore_ascii_case("NO_PREDICTION")
                && !s.eq_ignore_ascii_case("null")
        })?;
    let single_line = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if single_line.is_empty() || single_line.chars().count() > 240 {
        return None;
    }
    Some(single_line)
}
