//! Model catalogue discovery owned by the claude adapter.
use serde_json::{json, Value};
use crate::commands::herdr::catalog::{home_dir_path, build_catalog_warning};

fn claude_settings_with_issue() -> (Value, Option<(&'static str, String)>) {
    let dir = std::env::var_os("CLAUDE_CONFIG_DIR").filter(|v| !v.is_empty())
        .map(std::path::PathBuf::from).unwrap_or_else(|| home_dir_path().join(".claude"));
    let path = dir.join("settings.json");
    if !path.exists() {
        return (Value::Null, None);
    }
    match std::fs::read_to_string(&path) {
        Ok(raw) => match serde_json::from_str::<Value>(&raw) {
            Ok(val) => (val, None),
            Err(err) => (Value::Null, Some(("failed", format!("settings.json 解析失败：{err}")))),
        },
        Err(err) => (Value::Null, Some(("failed", format!("settings.json 读取失败：{err}")))),
    }
}

fn claude_settings() -> Value {
    claude_settings_with_issue().0
}

fn claude_default(settings: &Value) -> Option<&str> {
    [&settings["model"], &settings["env"]["ANTHROPIC_MODEL"]].into_iter()
        .filter_map(Value::as_str).map(str::trim).find(|s| !s.is_empty())
}

fn claude_configured_thinking(settings: &Value) -> Option<String> {
    settings["effortLevel"]
        .as_str()
        .map(str::trim)
        .filter(|s| crate::plugins::agents::claude::THINKING_LEVELS.contains(s))
        .map(str::to_string)
}

fn claude_catalog_with_issue(settings: &Value, issue: Option<(&str, &str)>) -> Value {
    let mut models = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let options = settings["modelPicker"]["options"].as_array().filter(|a| !a.is_empty())
        .or_else(|| settings["availableModels"].as_array());
    let env = &settings["env"];
    let fallback = ["ANTHROPIC_MODEL", "ANTHROPIC_DEFAULT_OPUS_MODEL",
        "ANTHROPIC_DEFAULT_SONNET_MODEL", "ANTHROPIC_DEFAULT_HAIKU_MODEL", "ANTHROPIC_SMALL_FAST_MODEL"]
        .map(|key| &env[key]);
    let rows: Vec<_> = options.map(|a| a.iter().collect()).unwrap_or_else(|| fallback.to_vec());
    let thinking_levels = crate::plugins::agents::claude::THINKING_LEVELS;
    let configured_thinking = claude_configured_thinking(settings);
    for row in rows {
        let Some(id) = row.as_str().or_else(|| row["model"].as_str()).map(str::trim)
            .filter(|s| !s.is_empty() && !s.starts_with('-') && !s.contains(char::is_control)) else { continue };
        if !seen.insert(id) { continue; }
        let label = row["label"].as_str().filter(|s| !s.trim().is_empty()).unwrap_or(id);
        let mut model = json!({
            "id": id,
            "label": label,
            "sub": row["description"].as_str().unwrap_or(""),
            "thinking": thinking_levels,
        });
        if let Some(level) = configured_thinking.as_deref() {
            model["default_thinking"] = json!(level);
        }
        models.push(model);
    }
    if models.is_empty() {
        if let Some(id) = claude_default(settings) {
            let mut model = json!({"id": id, "label": id, "thinking": thinking_levels});
            if let Some(level) = configured_thinking.as_deref() {
                model["default_thinking"] = json!(level);
            }
            models.push(model);
        }
    }
    let source = "Claude Code settings.json";
    let (problem, warning) = match issue {
        Some((prob, detail)) => (json!(prob), json!(build_catalog_warning("Claude Code", prob, detail))),
        None if models.is_empty() => (json!("empty"), json!("Claude Code 未提供模型目录，请在 CLI 中配置或选择模型")),
        None => (Value::Null, Value::Null),
    };
    json!({
        "source": source,
        "configured_model": claude_default(settings),
        "configured_thinking": configured_thinking,
        "thinking_embedded": false,
        "thinking_levels": thinking_levels,
        "problem": problem,
        "warning": warning,
        "models": models,
    })
}


pub(super) fn configured_model() -> (Option<String>, Option<String>) {
    let settings = claude_settings();
    (claude_default(&settings).map(str::to_owned), claude_configured_thinking(&settings))
}

pub(super) async fn load(_state: &crate::models::AppState) -> Result<Value, String> {
    let (settings, issue) = claude_settings_with_issue();
    Ok(claude_catalog_with_issue(
        &settings,
        issue.as_ref().map(|(p, d)| (*p, d.as_str())),
    ))
}
