pub(crate) mod aureole_agent;
pub(crate) mod aureole_state;
pub(crate) mod side_chat;
pub(crate) mod project_terminal;
pub(crate) mod webdev;
pub(crate) mod hypernova;
pub mod agent_engine;
pub mod agents;
pub mod approvals;
pub mod attachments;
pub mod herdr;
pub mod stella;
pub mod project_arch;
pub mod project_files;
pub mod project_extensions;
pub(crate) mod project_editor;
pub mod file_preview;
pub mod run_control;
pub mod transcripts;
pub mod updater;

use crate::models::{AppState, HubConfig};
use std::sync::atomic::{AtomicU64, Ordering};
use tauri::State;

// Keep the previous complete file if the new data cannot be written.
pub(crate) fn write_atomic(path: &std::path::Path, contents: &[u8]) -> std::io::Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let tmp = path.with_extension(format!(
        "{}.{}.{}.tmp",
        std::process::id(),
        crate::models::now_ms(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let written = std::fs::write(&tmp, contents).and_then(|()| std::fs::rename(&tmp, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written
}

pub(crate) fn persist_config(state: &AppState, cfg: &HubConfig) -> Result<(), String> {
    if let Some(parent) = state.config_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("创建配置目录失败: {e}"))?;
    }
    let json = serde_json::to_string_pretty(cfg).map_err(|e| format!("序列化配置失败: {e}"))?;
    write_atomic(&state.config_path, json.as_bytes()).map_err(|e| format!("写入配置文件失败: {e}"))?;
    crate::commands::transcripts::update_custom_transcript_roots(cfg);
    Ok(())
}

// Only the shell's fields cross the general config IPC. Native plugin secrets
// are write-only and can never be overwritten by an old theme/settings form.
fn public_config(cfg: &HubConfig) -> serde_json::Value {
    serde_json::json!({
        "herdr_hc_path":cfg.herdr_hc_path, "theme":cfg.theme,
        "agent_disabled":cfg.agent_disabled,
        "custom_agents":cfg.custom_agents.iter().filter(|a| a.registry_plugin().is_none()).collect::<Vec<_>>(),
        "agent_registry_ids":crate::models::AGENT_REGISTRY_IDS.iter().copied().collect::<std::collections::BTreeMap<_,_>>(),
        "agent_connections":cfg.custom_agents.iter().filter_map(|a| a.registry_plugin().map(|id| (id,a))).collect::<std::collections::BTreeMap<_,_>>()
    })
}

#[tauri::command]
pub async fn hub_load_config(state: State<'_, AppState>) -> Result<serde_json::Value, String> {
    Ok(public_config(&*state.config.read().await))
}

#[derive(serde::Deserialize)]
pub struct ShellConfigPatch {
    herdr_hc_path: Option<String>,
    theme: Option<String>,
}

#[tauri::command]
pub async fn hub_save_config(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    config: ShellConfigPatch,
) -> Result<serde_json::Value, String> {
    let mut guard = state.config.write().await;
    let mut next = guard.clone();
    if let Some(path) = config.herdr_hc_path {
        next.herdr_hc_path = path;
    }
    if let Some(theme) = config.theme {
        next.theme = theme;
    }
    persist_config(&state, &next)?;
    let changed = guard.herdr_hc_path.trim() != next.herdr_hc_path.trim();
    *guard = next;
    let saved = public_config(&guard);
    drop(guard);
    if changed {
        state.herdr.connection_changed(app).await;
    }
    Ok(saved)
}

/// Write text to the system clipboard (Tauri plugin, works without browser grants).
#[tauri::command]
pub fn hub_copy_text(app: tauri::AppHandle, text: String) -> Result<(), String> {
    use tauri_plugin_clipboard_manager::ClipboardExt;
    app.clipboard()
        .write_text(text)
        .map_err(|e| format!("复制失败: {e}"))
}
