#[derive(Default, Deserialize)]
#[serde(default)]
pub struct CwdParams {
    pub cwd: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct UpsertRequirementParams {
    pub cwd: Option<String>,
    pub id: Option<String>,
    pub title: String,
    pub detail: Option<String>,
    pub status: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct DeleteRequirementParams {
    pub cwd: Option<String>,
    pub id: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct SetSummaryParams {
    pub cwd: Option<String>,
    pub summary: String,
    pub manual: Option<bool>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct RecordTrailParams {
    pub cwd: Option<String>,
    pub kind: Option<String>,
    pub actor: Option<String>,
    pub title: String,
    pub detail: Option<String>,
    pub files: Option<Vec<String>>,
}

pub fn require_session_id(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("缺少会话 ID".to_string());
    }
    Ok(trimmed.to_string())
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct PreviewPromptParams {
    pub cwd: Option<String>,
    pub max_chars: Option<usize>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct SessionStateParams {
    pub session_id: String,
    pub cwd: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct SetSessionGoalParams {
    pub session_id: String,
    pub cwd: Option<String>,
    pub goal: Option<String>,
    pub summary: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct UpsertSessionRequirementParams {
    pub session_id: String,
    pub cwd: Option<String>,
    pub id: Option<String>,
    pub title: String,
    pub detail: Option<String>,
    pub status: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct DeleteSessionRequirementParams {
    pub session_id: String,
    pub cwd: Option<String>,
    pub id: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct RecordSessionTrailParams {
    pub session_id: String,
    pub cwd: Option<String>,
    pub kind: Option<String>,
    pub actor: Option<String>,
    pub title: String,
    pub detail: Option<String>,
    pub files: Option<Vec<String>>,
}
