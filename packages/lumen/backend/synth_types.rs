#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct SynthesizedRequirement {
    pub title: String,
    pub detail: String,
    pub status: String,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct ProjectSynthesisOutput {
    pub summary: String,
    pub requirements: Vec<SynthesizedRequirement>,
    pub next_action: String,
    pub waiting_on: String,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct SessionSynthesisOutput {
    pub goal: String,
    pub summary: String,
    #[serde(default)]
    pub decisions: String,
    #[serde(default)]
    pub completed: String,
    #[serde(default)]
    pub current_progress: String,
    #[serde(default)]
    pub pending_requests: String,
    #[serde(default)]
    pub files_changed: Vec<String>,
    pub requirements: Vec<SynthesizedRequirement>,
    pub next_action: String,
    pub waiting_on: String,
}

pub fn extract_json_object(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.starts_with('{') && trimmed.ends_with('}') {
        return Some(trimmed.to_string());
    }
    if let Some(start) = trimmed.find("```") {
        let rest = &trimmed[start + 3..];
        let body = rest.split_once('\n').map(|(_, b)| b).unwrap_or(rest);
        if let Some(end) = body.find("```") {
            let candidate = body[..end].trim();
            if candidate.starts_with('{') && candidate.ends_with('}') {
                return Some(candidate.to_string());
            }
        }
    }
    let first = trimmed.find('{')?;
    let last = trimmed.rfind('}')?;
    if last > first {
        Some(trimmed[first..=last].to_string())
    } else {
        None
    }
}

pub fn parse_project_synthesis(raw: &str) -> Result<ProjectSynthesisOutput, String> {
    let json_str =
        extract_json_object(raw).ok_or_else(|| "模型未返回有效的 JSON 对象".to_string())?;
    let mut parsed: ProjectSynthesisOutput = serde_json::from_str(&json_str)
        .map_err(|e| format!("解析项目 Lumen 合成 JSON 失败: {e}"))?;
    parsed.summary = parsed.summary.trim().to_string();
    parsed.next_action = normalize_anchor_text(&parsed.next_action);
    parsed.waiting_on = normalize_anchor_text(&parsed.waiting_on);
    parsed.requirements = parsed
        .requirements
        .into_iter()
        .filter_map(|mut r| {
            r.title = r.title.trim().to_string();
            if r.title.is_empty() {
                return None;
            }
            r.detail = r.detail.trim().to_string();
            if !r.status.trim().is_empty() {
                r.status = normalize_requirement_status(&r.status);
            }
            Some(r)
        })
        .collect();
    Ok(parsed)
}

pub fn parse_session_synthesis(raw: &str) -> Result<SessionSynthesisOutput, String> {
    let json_str =
        extract_json_object(raw).ok_or_else(|| "模型未返回有效的 JSON 对象".to_string())?;
    let mut parsed: SessionSynthesisOutput = serde_json::from_str(&json_str)
        .map_err(|e| format!("解析会话 Lumen 合成 JSON 失败: {e}"))?;
    parsed.goal = parsed.goal.trim().to_string();
    parsed.summary = parsed.summary.trim().to_string();
    parsed.decisions = clean_summary_section(&parsed.decisions);
    parsed.completed = clean_summary_section(&parsed.completed);
    parsed.current_progress = clean_summary_section(&parsed.current_progress);
    parsed.pending_requests = clean_summary_section(&parsed.pending_requests);
    parsed.files_changed = parsed
        .files_changed
        .into_iter()
        .map(|f| f.trim().replace('\\', "/"))
        .filter(|f| !f.is_empty())
        .collect();
    parsed.next_action = normalize_anchor_text(&parsed.next_action);
    parsed.waiting_on = normalize_anchor_text(&parsed.waiting_on);
    parsed.requirements = parsed
        .requirements
        .into_iter()
        .filter_map(|mut r| {
            r.title = r.title.trim().to_string();
            if r.title.is_empty() {
                return None;
            }
            r.detail = r.detail.trim().to_string();
            if !r.status.trim().is_empty() {
                r.status = normalize_requirement_status(&r.status);
            }
            Some(r)
        })
        .collect();
    Ok(parsed)
}

pub fn clean_summary_section(raw: &str) -> String {
    let trimmed = raw.trim();
    if is_blank_anchor(trimmed) {
        return String::new();
    }
    trimmed.to_string()
}

pub fn compose_session_summary(parsed: &SessionSynthesisOutput, files: &[String]) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut push_section = |heading: &str, body: &str| {
        let clean = clean_summary_section(body);
        if !clean.is_empty() {
            parts.push(format!("## {heading}\n{clean}"));
        }
    };
    push_section("关键决策与约束", &parsed.decisions);
    push_section("已完成工作与结论", &parsed.completed);
    let mut merged_files: Vec<String> = Vec::new();
    for f in parsed.files_changed.iter().chain(files.iter()) {
        let f = f.trim().replace('\\', "/");
        if !f.is_empty() && !merged_files.contains(&f) {
            merged_files.push(f);
        }
    }
    if !merged_files.is_empty() {
        let body = merged_files
            .iter()
            .map(|f| format!("- {f}"))
            .collect::<Vec<_>>()
            .join("\n");
        push_section("涉及文件", &body);
    }
    push_section("当前进度", &parsed.current_progress);
    push_section("未处理要求", &parsed.pending_requests);

    if parts.is_empty() {
        return clean_summary_section(&parsed.summary);
    }
    let note = clean_summary_section(&parsed.summary);
    if !note.is_empty() {
        parts.push(format!("## 备注\n{note}"));
    }
    parts.join("\n\n")
}
