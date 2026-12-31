//! Codex model discovery and configured defaults. Shared catalog helpers live in Herdr.
use serde_json::{json, Value};
use crate::commands::herdr::catalog::{build_catalog_warning, classify_codex_error, read_json_file};

/// Codex's own configured default: top-level `model` / `model_reasoning_effort`.
pub(super) fn configured_default(content: &str) -> (Option<String>, Option<String>) {
    let mut model = None;
    let mut effort = None;
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            break;
        }
        let Some((k, v)) = trimmed.split_once('=') else {
            continue;
        };
        let value = v.trim().trim_matches('"').trim().to_string();
        match k.trim() {
            "model" if model.is_none() && !value.is_empty() => model = Some(value),
            "model_reasoning_effort" if effort.is_none() && !value.is_empty() => effort = Some(value),
            _ => {}
        }
    }
    (model, effort)
}

pub(super) async fn load() -> Result<Value, String> {
    use crate::commands::agents::codex;
    let Some(home) = codex::home() else {
        return Ok(json!({
            "models": [], "thinking_embedded": false,
            "configured_model": null, "configured_thinking": null,
            "source": "none", "problem": "missing",
            "warning": build_catalog_warning("Codex", "missing", "未找到 Codex 主目录"),
        }));
    };
    let content = std::fs::read_to_string(home.join("config.toml")).unwrap_or_default();
    let (configured, effort) = configured_default(&content);
    let mut issue: Option<(&'static str, String)> = None;
    let rows = match crate::commands::approvals::codex_models().await {
        Ok(rows) => rows,
        Err(err) => {
            let prob = classify_codex_error(&err);
            issue = Some((prob, err));
            Vec::new()
        }
    };
    let mut models = codex::picker_models(&rows);
    let mut source = "codex model/list";
    if models.is_empty() && issue.is_none() {
        issue = Some(("empty", String::new()));
    }
    if models.is_empty() {
        source = "codex models_cache.json";
        let cache = read_json_file(&home.join("models_cache.json")).unwrap_or_default();
        if let Some(rows) = cache["models"].as_array() {
            models = codex::picker_models(rows);
        }
    }
    if models.is_empty() {
        source = "codex config.toml";
        models = codex::parse_config_catalog(&content).models.iter().map(|m| m.to_json()).collect();
    }
    if models.is_empty() {
        let (prob, detail) = issue.unwrap_or(("empty", String::new()));
        return Ok(json!({
            "models": [], "thinking_embedded": false,
            "configured_model": configured, "configured_thinking": effort,
            "source": "none", "problem": prob,
            "warning": build_catalog_warning("Codex", prob, &detail),
        }));
    }
    let fallback_levels = json!(crate::plugins::agents::codex::THINKING_LEVELS);
    for model in &mut models {
        if model["thinking"].as_array().is_none_or(|a| a.is_empty()) {
            model["thinking"] = fallback_levels.clone();
        }
    }
    let selected = configured.or_else(|| models.iter().find(|m| m["is_default"] == true)
        .and_then(|m| m["id"].as_str().map(str::to_owned)));
    let (problem, warning) = if source != "codex model/list" {
        let (prob, detail) = issue.unwrap_or(("empty", String::new()));
        let base = build_catalog_warning("Codex", prob, &detail);
        (json!(prob), json!(format!("{base}（已回退到 {source}）")))
    } else {
        (Value::Null, Value::Null)
    };
    Ok(json!({
        "models": models, "thinking_embedded": false,
        "configured_model": selected, "configured_thinking": effort,
        "source": source, "problem": problem, "warning": warning,
    }))
}
