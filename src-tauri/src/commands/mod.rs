pub mod agents;
pub mod approvals;
pub mod attachments;
pub mod herdr;
pub mod nexus;
pub mod project_files;
pub mod run_control;
pub mod transcripts;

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
    write_atomic(&state.config_path, json.as_bytes()).map_err(|e| format!("写入配置文件失败: {e}"))
}

// Only the shell's fields cross the general config IPC. Native plugin secrets
// are write-only and can never be overwritten by an old theme/settings form.
fn public_config(cfg: &HubConfig) -> serde_json::Value {
    serde_json::json!({
        "herdr_hc_path":cfg.herdr_hc_path, "theme":cfg.theme,
        "agent_disabled":cfg.agent_disabled, "custom_agents":cfg.custom_agents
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
    *guard = next;
    Ok(public_config(&guard))
}

/// Write text to the system clipboard (Tauri plugin, works without browser grants).
#[tauri::command]
pub fn hub_copy_text(app: tauri::AppHandle, text: String) -> Result<(), String> {
    use tauri_plugin_clipboard_manager::ClipboardExt;
    app.clipboard()
        .write_text(text)
        .map_err(|e| format!("复制失败: {e}"))
}

fn strip_line_anchor(raw: &str) -> &str {
    let trimmed = raw.trim();
    let without_hash = trimmed.split('#').next().unwrap_or(trimmed);
    // Strip trailing :line or :line:col (e.g. `src/main.rs:42` or `E:\a\b.rs:12:4`)
    // while keeping Windows drive colon (`E:\...`).
    if let Some((prefix, tail)) = without_hash.rsplit_once(':') {
        if !prefix.is_empty() && tail.chars().all(|c| c.is_ascii_digit()) {
            if let Some((prefix2, tail2)) = prefix.rsplit_once(':') {
                if prefix2.len() > 1 && tail2.chars().all(|c| c.is_ascii_digit()) {
                    return prefix2;
                }
            }
            if prefix.len() > 1 {
                return prefix;
            }
        }
    }
    without_hash
}

fn resolve_local_target(path: &str, base_dir: Option<&str>) -> Result<std::path::PathBuf, String> {
    let mut clean = path.trim();
    if let Some(rest) = clean.strip_prefix("file:///") {
        clean = rest;
    } else if let Some(rest) = clean.strip_prefix("file://") {
        clean = rest;
    }
    if clean.is_empty() {
        return Err("文件路径为空".to_string());
    }
    let build_candidate = |raw: &str| -> std::path::PathBuf {
        let p = std::path::PathBuf::from(raw);
        if p.is_absolute() {
            p
        } else if let Some(base) = base_dir.map(str::trim).filter(|b| !b.is_empty()) {
            std::path::Path::new(base).join(raw)
        } else {
            p
        }
    };
    let direct = build_candidate(clean);
    if direct.exists() {
        return Ok(direct);
    }
    let stripped = strip_line_anchor(clean);
    if stripped != clean {
        let alt = build_candidate(stripped);
        if alt.exists() {
            return Ok(alt);
        }
        return Ok(alt);
    }
    Ok(direct)
}

/// Open a local file or directory with the OS default handler (single-click on output file links).
#[tauri::command]
pub fn hub_open_local_path(path: String, base_dir: Option<String>) -> Result<(), String> {
    let target = resolve_local_target(&path, base_dir.as_deref())?;
    if !target.exists() {
        return Err(format!("文件不存在或已被移动: {}", target.display()));
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let normalized = target.to_string_lossy().replace('/', "\\");
        std::process::Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", &normalized])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| format!("打开文件失败: {e}"))?;
        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = target;
        Err("当前平台暂不支持打开本地文件".to_string())
    }
}

/// Open the containing folder in Explorer and select the file (double-click on output file links).
#[tauri::command]
pub fn hub_reveal_local_path(path: String, base_dir: Option<String>) -> Result<(), String> {
    let target = resolve_local_target(&path, base_dir.as_deref())?;
    #[cfg(target_os = "windows")]
    {
        let normalized = target.to_string_lossy().replace('/', "\\");
        if target.is_file() {
            std::process::Command::new("explorer.exe")
                .arg(format!("/select,{normalized}"))
                .spawn()
                .map_err(|e| format!("打开所在文件夹失败: {e}"))?;
            return Ok(());
        }
        let dir = if target.is_dir() {
            normalized
        } else if let Some(parent) = target.parent().filter(|p| p.exists()) {
            parent.to_string_lossy().replace('/', "\\")
        } else {
            return Err(format!("目录或文件不存在: {}", target.display()));
        };
        std::process::Command::new("explorer.exe")
            .arg(dir)
            .spawn()
            .map_err(|e| format!("打开文件夹失败: {e}"))?;
        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = target;
        Err("当前平台暂不支持定位文件夹".to_string())
    }
}

#[cfg(test)]
mod local_path_tests {
    use super::*;

    #[test]
    fn resolves_relative_and_strips_line_anchors() {
        let dir = std::env::temp_dir().join(format!("herdr-link-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let sample = dir.join("demo.txt");
        std::fs::write(&sample, "ok").unwrap();

        let resolved = resolve_local_target("demo.txt:42:3", dir.to_str()).unwrap();
        assert_eq!(resolved, sample);

        let with_hash = resolve_local_target(&format!("{}#L10", sample.display()), None).unwrap();
        assert_eq!(with_hash, sample);

        let _ = std::fs::remove_file(&sample);
        let _ = std::fs::remove_dir(&dir);
    }
}
