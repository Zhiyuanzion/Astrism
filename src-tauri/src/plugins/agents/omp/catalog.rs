//! Model catalogue discovery owned by the omp adapter.
use serde_json::{json, Value};
use std::time::Duration;
use tokio::process::Command;
use crate::commands::herdr::{hide_console, inject_widened_path};
use crate::commands::herdr::catalog::{home_dir_path, classify_catalog_problem, build_catalog_warning, resolve_command_program, combine_probe_text, pick_probe_detail, is_missing_spawn_error};

/// omp's own configured default: `~/.omp/agent/config.yml` `modelRoles.default`.
fn omp_configured_default() -> (Option<String>, Option<String>) {
    let path = home_dir_path()
        .join(".omp")
        .join("agent")
        .join("config.yml");
    let content = std::fs::read_to_string(path).unwrap_or_default();
    let mut in_roles = false;
    for line in content.lines() {
        if !line.starts_with(char::is_whitespace) {
            in_roles = line.trim_end().ends_with("modelRoles:");
            continue;
        }
        if !in_roles {
            continue;
        }
        let trimmed = line.trim();
        let Some(rest) = trimmed.strip_prefix("default:") else {
            continue;
        };
        let value = rest.trim().trim_matches('"').trim_matches('\'');
        if value.is_empty() {
            continue;
        }
        if let Some((model, level)) = value.rsplit_once(':') {
            if ["off", "minimal", "low", "medium", "high", "xhigh", "max"].contains(&level) {
                return (Some(model.to_string()), Some(level.to_string()));
            }
        }
        return (Some(value.to_string()), None);
    }
    (None, None)
}


pub(super) fn configured_model() -> (Option<String>, Option<String>) {
    omp_configured_default()
}

pub(super) async fn load(_state: &crate::models::AppState) -> Result<Value, String> {
    // Use the same local executable and profile as the chat itself.
    let adapter = crate::commands::agents::adapter_for("omp");
    let Some(argv) = adapter.catalog_argv() else {
        return Ok(json!({
            "models": [], "thinking_embedded": false,
            "configured_model": null, "configured_thinking": null,
            "source": "none", "problem": "missing",
            "warning": build_catalog_warning("OMP", "missing", ""),
        }));
    };
    let exe = crate::commands::agents::omp::executable();
    let program = resolve_command_program(&exe.to_string_lossy());
    let mut cmd = Command::new(&program);
    cmd.args(&argv[1..]).stdin(std::process::Stdio::null()).kill_on_drop(true);
    hide_console(&mut cmd);
    inject_widened_path(&mut cmd);
    let (model, thinking) = omp_configured_default();
    let output = match tokio::time::timeout(Duration::from_secs(20), cmd.output()).await {
        Ok(Ok(out)) => out,
        Ok(Err(err)) => {
            let prob = classify_catalog_problem(is_missing_spawn_error(&err), false, false, &err.to_string());
            return Ok(json!({
                "models": [], "thinking_embedded": false,
                "configured_model": model, "configured_thinking": thinking,
                "source": "none", "problem": prob,
                "warning": build_catalog_warning("OMP", prob, &err.to_string()),
            }));
        }
        Err(_) => {
            return Ok(json!({
                "models": [], "thinking_embedded": false,
                "configured_model": model, "configured_thinking": thinking,
                "source": "none", "problem": "timeout",
                "warning": build_catalog_warning("OMP", "timeout", ""),
            }));
        }
    };
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let combined = combine_probe_text(&stderr, &stdout);
    if !output.status.success() {
        let prob = classify_catalog_problem(false, false, false, &combined);
        let detail = pick_probe_detail(&stderr, &stdout);
        return Ok(json!({
            "models": [], "thinking_embedded": false,
            "configured_model": model, "configured_thinking": thinking,
            "source": "none", "problem": prob,
            "warning": build_catalog_warning("OMP", prob, &detail),
        }));
    }
    let catalog = adapter.parse_catalog(&stdout);
    if catalog.models.is_empty() {
        let prob = classify_catalog_problem(false, false, true, &combined);
        let detail = pick_probe_detail(&stderr, &stdout);
        return Ok(json!({
            "models": [], "thinking_embedded": false,
            "configured_model": model, "configured_thinking": thinking,
            "source": "none", "problem": prob,
            "warning": build_catalog_warning("OMP", prob, &detail),
        }));
    }
    let mut data = catalog.to_json();
    data["configured_model"] = json!(model);
    data["configured_thinking"] = json!(thinking);
    data["problem"] = Value::Null;
    data["warning"] = Value::Null;
    Ok(data)
}
