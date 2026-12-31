//! Model catalogue discovery owned by the pi adapter.
use serde_json::{json, Value};
use std::time::Duration;
use tokio::process::Command;
use crate::commands::herdr::{hide_console, inject_widened_path};
use crate::commands::herdr::catalog::{home_dir_path, read_json_file, classify_catalog_problem, build_catalog_warning, resolve_command_program, combine_probe_text, pick_probe_detail, is_missing_spawn_error};

/// pi's own configured default: `~/.pi/agent/settings.json`.
fn pi_configured_default() -> (Option<String>, Option<String>) {
    let path = home_dir_path().join(".pi").join("agent").join("settings.json");
    let Some(settings) = read_json_file(&path) else {
        return (None, None);
    };
    let provider = settings["defaultProvider"].as_str().unwrap_or("").trim();
    let model = settings["defaultModel"].as_str().unwrap_or("").trim();
    if model.is_empty() {
        return (None, None);
    }
    let full = if provider.is_empty() {
        model.to_string()
    } else {
        format!("{provider}/{model}")
    };
    let thinking = settings["modelThinkingLevels"][&full]
        .as_str()
        .or_else(|| settings["defaultThinkingLevel"].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    (Some(full), thinking)
}


pub(super) fn configured_model() -> (Option<String>, Option<String>) {
    pi_configured_default()
}

pub(super) async fn load(_state: &crate::models::AppState) -> Result<Value, String> {
    let adapter = crate::commands::agents::adapter_for("pi");
    let Some(argv) = adapter.catalog_argv() else {
        return Ok(json!({
            "models": [], "thinking_embedded": false,
            "configured_model": null, "configured_thinking": null,
            "source": "none", "problem": "missing",
            "warning": build_catalog_warning("Pi", "missing", ""),
        }));
    };
    let program = resolve_command_program(&argv[0]);
    let mut cmd = Command::new(&program);
    cmd.args(&argv[1..]).stdin(std::process::Stdio::null()).kill_on_drop(true);
    hide_console(&mut cmd);
    inject_widened_path(&mut cmd);
    let root = home_dir_path().join(".pi/agent");
    let config = read_json_file(&root.join("models.json")).unwrap_or_default();
    let settings = read_json_file(&root.join("settings.json")).unwrap_or_default();
    let output = tokio::time::timeout(Duration::from_secs(8), cmd.output()).await;
    let mut issue: Option<(&'static str, String)> = None;
    let listing = match output {
        Ok(Ok(out)) => {
            let stdout = String::from_utf8_lossy(&out.stdout);
            let stderr = String::from_utf8_lossy(&out.stderr);
            let parsed = if out.status.success() {
                adapter.parse_catalog(&stdout)
            } else {
                Default::default()
            };
            if parsed.models.is_empty() {
                let combined = combine_probe_text(&stderr, &stdout);
                let prob = classify_catalog_problem(false, false, out.status.success(), &combined);
                let detail = pick_probe_detail(&stderr, &stdout);
                issue = Some((prob, detail));
            }
            parsed
        }
        Ok(Err(err)) => {
            let prob = classify_catalog_problem(is_missing_spawn_error(&err), false, false, &err.to_string());
            issue = Some((prob, err.to_string()));
            Default::default()
        }
        Err(_) => {
            issue = Some((classify_catalog_problem(false, true, false, ""), String::new()));
            Default::default()
        }
    };
    let source = if listing.models.is_empty() { "pi models.json" } else { "pi --list-models" };
    let models = crate::commands::agents::pi::picker_models(listing, &config, &settings);
    let (configured_model, configured_thinking) = pi_configured_default();
    if models.is_empty() {
        let (prob, detail) = issue.unwrap_or(("empty", String::new()));
        return Ok(json!({
            "models": [], "thinking_embedded": false,
            "configured_model": configured_model, "configured_thinking": configured_thinking,
            "source": "none", "problem": prob,
            "warning": build_catalog_warning("Pi", prob, &detail),
        }));
    }
    let (problem, warning) = match issue {
        Some((prob, detail)) => {
            let base = build_catalog_warning("Pi", prob, &detail);
            (json!(prob), json!(format!("{base}（已回退到 pi models.json）")))
        }
        None => (Value::Null, Value::Null),
    };
    Ok(json!({
        "models": models, "thinking_embedded": false,
        "configured_model": configured_model, "configured_thinking": configured_thinking,
        "source": source, "problem": problem, "warning": warning,
    }))
}
