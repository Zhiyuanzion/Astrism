//! Thin client of the optional runtime context package. No storage or synthesis engine in the host.
use crate::models::AppState;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::Path;
use tauri::{AppHandle, Manager};
pub(crate) mod aureole;
mod hooks;
pub(crate) use hooks::*;
include!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../packages/runtime/src/workspace_path.rs"
));
fn truncate_chars(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}
#[derive(Deserialize, Default)]
#[serde(default)]
pub(crate) struct SessionLumenState {
    pub summarized_turns: usize,
    pub aureole_prompt: Option<aureole::PromptSnapshot>,
}
#[derive(Deserialize, Default)]
#[serde(default)]
pub(crate) struct ContextConfig {
    pub max_prompt_chars: usize,
    pub max_trail_items: usize,
    pub aster_compaction_percent: usize,
    pub write_hook: String,
}
pub(crate) async fn context_config(state: &AppState) -> Result<ContextConfig, String> {
    let Some(reg) = state.package_registry.get("lumen") else {
        return Ok(ContextConfig::default());
    };
    serde_json::from_value(
        reg.call("service", json!({"service":"context.config","params":{}}))
            .await?,
    )
    .map_err(|e| e.to_string())
}
