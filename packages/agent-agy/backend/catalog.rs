//! Model catalogue discovery owned by the agy adapter.
use astrism_adapter_runtime::home_dir_path;
use serde_json::{json, Value};
use std::time::Duration;
use tokio::process::Command;
use astrism_adapter_runtime::{hide_console, inject_widened_path};
use astrism_adapter_runtime::find_agent_executable;
use base64::{engine::general_purpose::STANDARD,Engine};
fn base64_decode(encoded:&str)->Vec<u8>{STANDARD.decode(encoded).unwrap_or_default()}
use std::path::PathBuf;
use astrism_adapter_runtime::catalog::{ read_json_file, classify_catalog_problem, build_catalog_warning, combine_probe_text, pick_probe_detail, is_missing_spawn_error, classify_process_error};

fn agy_configured_default() -> (Option<String>, Option<String>) {
    let path = home_dir_path().join(".gemini").join("antigravity-cli").join("settings.json");
    let label = read_json_file(&path)
        .and_then(|v| v["model"].as_str().map(str::trim).map(str::to_string));
    (label, None)
}

pub(super) fn configured_model() -> (Option<String>, Option<String>) {
    agy_configured_default()
}

/// Configuration labels and model IDs may spell the same variant differently,
/// e.g. "Gemini 4 Hydrogen (Low)" and "gemini-4-hydrogen-low".
/// Preserve every token, including the generation and embedded effort.
fn model_key(value: &str) -> String {
    value.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|part| !part.is_empty())
        .map(str::to_ascii_lowercase)
        .collect::<Vec<_>>()
        .join("-")
}

fn match_configured<'a>(
    models: &'a [astrism_adapter_runtime::CatalogModel],
    configured: &str,
) -> Option<&'a astrism_adapter_runtime::CatalogModel> {
    let configured = configured.trim();
    if let Some(exact) = models.iter().find(|m| m.id == configured) {
        return Some(exact);
    }
    let key = model_key(configured);
    if key.is_empty() { return None; }
    let mut matches = models.iter().filter(|m| {
        model_key(&m.id) == key || model_key(&m.label) == key
    });
    let selected = matches.next()?;
    if matches.next().is_some() { None } else { Some(selected) }
}

pub(crate) async fn load(cli_path: Option<&str>) -> Result<Value, String> {
    use astrism_adapter_runtime::AgentAdapter;
    let adapter=super::Agy;
    let agy_bin = if let Some(path) = cli_path { path.to_string() } else {
        let native = crate::adapter::resolve_agy_binary();
        if native.is_file() {
            native.to_string_lossy().into_owned()
        } else {
            find_agent_executable("agy").or_else(|| find_agent_executable("antigravity")).unwrap_or_else(|| "agy".into())
        }
    };
    let cache_path = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(home_dir_path)
        .join("herdr")
        .join("agy_models_cache.txt");
    let mut cmd = Command::new(&agy_bin);
    cmd.arg("models").stdin(std::process::Stdio::null()).kill_on_drop(true);
    hide_console(&mut cmd);
    inject_widened_path(&mut cmd);
    let mut issue: Option<(&'static str, String)> = None;
    let mut catalog = adapter.parse_catalog("");
    match tokio::time::timeout(Duration::from_secs(25), cmd.output()).await {
        Ok(Ok(out)) => {
            let stdout = String::from_utf8_lossy(&out.stdout);
            let stderr = String::from_utf8_lossy(&out.stderr);
            if out.status.success() {
                catalog = adapter.parse_catalog(&stdout);
                if catalog.models.is_empty() {
                    catalog = adapter.parse_catalog(&stderr);
                } else if let Some(parent) = cache_path.parent().filter(|_| cli_path.is_none()) {
                    let _ = std::fs::create_dir_all(parent);
                    let _ = std::fs::write(&cache_path, stdout.as_bytes());
                }
            }
            if catalog.models.is_empty() {
                let combined = combine_probe_text(&stderr, &stdout);
                let prob = classify_catalog_problem(false, false, out.status.success(), &combined);
                let detail = pick_probe_detail(&stderr, &stdout);
                issue = Some((prob, detail));
            }
        }
        Ok(Err(err)) => {
            let prob = classify_catalog_problem(is_missing_spawn_error(&err), false, false, &err.to_string());
            issue = Some((prob, err.to_string()));
        }
        Err(_) => {
            issue = Some(("timeout", String::new()));
        }
    }
    if catalog.models.is_empty() {
        match astrism_runtime::host("herdr.request",json!({"method":"machine.exec","params":{"argv":[agy_bin,"models"],"timeout":25},"timeoutSeconds":27})).await {
            Ok(res) => {
                let stdout = String::from_utf8_lossy(&base64_decode(res["stdout"].as_str().unwrap_or_default())).into_owned();
                let stderr = String::from_utf8_lossy(&base64_decode(res["stderr"].as_str().unwrap_or_default())).into_owned();
                catalog = adapter.parse_catalog(&stdout);
                if !catalog.models.is_empty() {
                    issue = None;
                    if let Some(parent) = cache_path.parent().filter(|_| cli_path.is_none()) {
                        let _ = std::fs::create_dir_all(parent);
                        let _ = std::fs::write(&cache_path, stdout.as_bytes());
                    }
                } else {
                    let combined = combine_probe_text(&stderr, &stdout);
                    let remote_prob = classify_catalog_problem(false, false, res["exit_code"].as_i64().unwrap_or(1) == 0, &combined);
                    let remote_detail = pick_probe_detail(&stderr, &stdout);
                    if remote_prob == "auth" || issue.is_none() || (issue.as_ref().is_some_and(|(p, _)| *p == "missing") && remote_prob != "missing") {
                        issue = Some((remote_prob, remote_detail));
                    }
                }
            }
            Err(err) => {
                if issue.is_none() {
                    issue = Some((classify_process_error(&err), err));
                }
            }
        }
    }
    let mut from_cache = false;
    if catalog.models.is_empty() && cli_path.is_none() {
        if let Ok(cached_raw) = std::fs::read_to_string(&cache_path) {
            let cached_cat = adapter.parse_catalog(&cached_raw);
            if !cached_cat.models.is_empty() {
                catalog = cached_cat;
                catalog.source = "agy models (cached)".to_string();
                from_cache = true;
            }
        }
    }
    let (configured, _) = agy_configured_default();
    let selected = configured.as_deref().and_then(|v| match_configured(&catalog.models, v));
    let mut data = catalog.to_json();
    data["configured_model"] = json!(selected.map(|m| &m.id));
    data["configured_label"] = json!(configured);
    if catalog.models.is_empty() {
        let (prob, detail) = issue.unwrap_or(("empty", String::new()));
        data["problem"] = json!(prob);
        data["warning"] = json!(build_catalog_warning("agy", prob, &detail));
    } else if from_cache {
        let (prob, detail) = issue.unwrap_or(("failed", String::new()));
        let base = build_catalog_warning("agy", prob, &detail);
        data["problem"] = json!(prob);
        data["warning"] = json!(format!("{base}（已回退到缓存）"));
    } else {
        data["problem"] = Value::Null;
        data["warning"] = Value::Null;
    }
    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;
    use astrism_adapter_runtime::AgentAdapter;

    #[test]
    fn installed_agy_model_label_resolves_to_the_exact_effort_variant() {
        let catalog = super::super::Agy.parse_catalog(
            "gemini-4-hydrogen-high\tGemini Hydrogen (High)\n\
             gemini-4-hydrogen-low\tGemini Hydrogen (Low)\n\
             gemini-4-neon-low\tGemini Neon (Low)\n"
        );
        assert_eq!(match_configured(&catalog.models, "Gemini 4 Hydrogen (Low)").map(|m| m.id.as_str()),
            Some("gemini-4-hydrogen-low"));
        assert_eq!(match_configured(&catalog.models, "Gemini 4 Hydrogen (High)").map(|m| m.id.as_str()),
            Some("gemini-4-hydrogen-high"));
        assert!(match_configured(&catalog.models, "Gemini 4 Hydrogen").is_none());
    }
}
