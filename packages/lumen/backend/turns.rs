pub fn format_turn_for_session_summary(turn: &HerdrTurn) -> String {
    let role = match turn.role.trim() {
        "user" => "user",
        "assistant" => "assistant",
        other if other.is_empty() => "turn",
        other => other,
    };
    let mut pieces = Vec::new();
    for block in &turn.blocks {
        if let Some(text) = block
            .text
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            pieces.push(text.to_string());
        } else {
            if let Some(name) = block.tool_name.as_deref() {
                pieces.push(format!("工具: {name}"));
            }
            if let Some(value) = block.input_preview.as_deref() {
                pieces.push(format!("输入（记录）: {value}"));
            }
            if let Some(value) = block.output_preview.as_deref() {
                pieces.push(format!("输出（记录）: {value}"));
            }
        }
    }
    if pieces.is_empty() {
        return format!("[{role}] (空/非文本块)");
    }
    format!("[{role}] {}", pieces.join("\n"))
}

/// Pack complete transcript turns using the selected model's estimated
/// request budget (UTF-8 bytes). Unknown model windows have no invented cap.
/// A single oversized turn is sent intact; provider failure does not advance
/// the transcript cursor. Never mark a truncated turn summarized.
pub fn format_rolling_turns_digest(
    turns: &[HerdrTurn],
    budget_bytes: Option<usize>,
) -> (String, usize) {
    let mut out = Vec::new();
    let mut used = 0usize;
    for turn in turns {
        let entry = format_turn_for_session_summary(turn);
        let cost = serde_json::to_vec(&entry).map_or(entry.len(), |data| data.len());
        if !out.is_empty() && budget_bytes.is_some_and(|budget| used.saturating_add(cost) > budget)
        {
            break;
        }
        used = used.saturating_add(cost);
        out.push(entry);
    }
    let consumed = out.len();
    (out.join("\n\n"), consumed)
}

pub fn format_messages_digest(messages: &[Value]) -> String {
    let mut lines = Vec::new();
    for msg in messages {
        let line = if let Some(s) = msg.as_str() {
            s.trim().to_string()
        } else {
            let role = msg.get("role").and_then(Value::as_str).unwrap_or("msg");
            let text = msg
                .get("content")
                .and_then(Value::as_str)
                .or_else(|| msg.get("text").and_then(Value::as_str))
                .unwrap_or("")
                .trim();
            if text.is_empty() {
                String::new()
            } else {
                format!("[{role}] {text}")
            }
        };
        if !line.is_empty() {
            lines.push(line);
        }
    }
    lines.join("\n")
}
