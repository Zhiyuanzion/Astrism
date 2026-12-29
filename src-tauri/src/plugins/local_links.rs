//! Native backend for the `local-links` plugin.
//! Opens local files with the OS default handler on single click and reveals
//! them in the file manager on double click.
use super::Plugin;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub(crate) const PLUGIN_ID: &str = "local-links";

pub(super) const PLUGIN: Plugin = Plugin {
    id: PLUGIN_ID,
    commands: &["delay", "open", "reveal"],
    menu: &[],
    settings: |cfg| {
        json!({
            "doubleClickReveal": cfg.local_links_double_click_reveal.unwrap_or(true),
        })
    },
    configure: |cfg, patch| {
        for (key, value) in patch.as_object().ok_or("本地链接设置无效")? {
            if key != "doubleClickReveal" {
                return Err("未知的本地链接设置".into());
            }
            cfg.local_links_double_click_reveal =
                Some(value.as_bool().ok_or("doubleClickReveal 必须是布尔值")?);
        }
        Ok(())
    },
    invoke: |_, _, command, params| {
        Box::pin(async move {
            match command {
                "delay" => Ok(json!({ "delayMs": double_click_delay_ms() })),
                "open" => {
                    let (path, base_dir) = parse_link_params(&params)?;
                    tokio::task::spawn_blocking(move || open_local_path(&path, base_dir.as_deref()))
                        .await
                        .map_err(|err| format!("打开本地链接任务失败：{err}"))??;
                    Ok(json!({ "ok": true }))
                }
                "reveal" => {
                    let (path, base_dir) = parse_link_params(&params)?;
                    tokio::task::spawn_blocking(move || {
                        reveal_local_path(&path, base_dir.as_deref())
                    })
                    .await
                    .map_err(|err| format!("定位本地文件任务失败：{err}"))??;
                    Ok(json!({ "ok": true }))
                }
                _ => Err("本地链接插件不支持此命令".into()),
            }
        })
    },
    background: |_, _| Box::pin(async {}),
};

fn parse_link_params(params: &Value) -> Result<(String, Option<String>), String> {
    let path = params
        .get("path")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or("文件路径无效")?;
    let base_dir = params
        .get("baseDir")
        .and_then(Value::as_str)
        .map(str::to_owned);
    Ok((path, base_dir))
}

fn normalize_windows_path(path: &Path) -> String {
    path.to_string_lossy().replace('/', "\\")
}

fn double_click_delay_ms() -> u32 {
    #[cfg(windows)]
    return unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime() };
    #[cfg(not(windows))]
    500
}

fn local_path(path: &str, base_dir: Option<&str>) -> Result<PathBuf, String> {
    #[cfg(windows)]
    if path.contains('"') || path.chars().any(|c| c.is_control()) {
        return Err("链接路径包含非法字符".into());
    }
    let path = Path::new(path);
    #[cfg(windows)]
    if !path.is_absolute()
        && (path.has_root()
            || matches!(
                path.components().next(),
                Some(std::path::Component::Prefix(_))
            ))
    {
        return Err("链接路径必须是完整路径或项目内的相对路径".into());
    }
    let absolute = if path.is_absolute() {
        path.to_owned()
    } else {
        let base = base_dir
            .map(Path::new)
            .filter(|p| p.is_absolute())
            .ok_or("当前会话没有可用的项目目录")?;
        base.join(path)
    };
    // A local link always starts with a drive letter on Windows, never a UNC or device path.
    #[cfg(windows)]
    if !matches!(
        absolute.components().next(),
        Some(std::path::Component::Prefix(p)) if matches!(p.kind(), std::path::Prefix::Disk(_))
    ) {
        return Err("请选择本机磁盘上的文件".into());
    }
    Ok(absolute)
}

fn strip_location(path: &str) -> &str {
    let mut path = path.split_once('#').map_or(path, |(before, _)| before);
    for _ in 0..2 {
        let Some((before, suffix)) = path.rsplit_once(':') else {
            break;
        };
        if before.len() < 2 || suffix.is_empty() || !suffix.bytes().all(|b| b.is_ascii_digit()) {
            break;
        }
        path = before;
    }
    path
}

fn resolve(path: &str, base_dir: Option<&str>) -> Result<PathBuf, String> {
    let path = path.trim();
    if path.is_empty() {
        return Err("文件路径为空".into());
    }
    let target = local_path(path, base_dir)?;
    if target.exists() {
        return Ok(target);
    }
    local_path(strip_location(path), base_dir)
}

fn open_local_path(path: &str, base_dir: Option<&str>) -> Result<(), String> {
    let target = resolve(path, base_dir)?;
    if !target.is_file() && !target.is_dir() {
        return Err("文件不存在或已被移动".into());
    }
    #[cfg(windows)]
    {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use windows::core::{w, PCWSTR};
        use windows::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};

        let normalized = normalize_windows_path(&target);
        let wide = OsStr::new(&normalized)
            .encode_wide()
            .chain([0])
            .collect::<Vec<_>>();
        let result = unsafe {
            ShellExecuteW(
                None,
                w!("open"),
                PCWSTR(wide.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        if result.0 as isize <= 32 {
            return Err("Windows 无法用默认应用打开此文件".into());
        }
        return Ok(());
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(&target)
            .spawn()
            .map_err(|err| format!("无法用默认应用打开此文件：{err}"))?;
        return Ok(());
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open")
            .arg(&target)
            .spawn()
            .map_err(|err| format!("无法用默认应用打开此文件：{err}"))?;
        return Ok(());
    }
    #[cfg(not(any(windows, unix)))]
    Err("当前系统不支持此功能".into())
}

fn reveal_local_path(path: &str, base_dir: Option<&str>) -> Result<(), String> {
    let target = resolve(path, base_dir)?;
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut cmd = std::process::Command::new("explorer.exe");
        if target.is_file() {
            let normalized = normalize_windows_path(&target);
            cmd.raw_arg(format!("/select,\"{normalized}\""));
        } else {
            let dir = if target.is_dir() {
                Some(target.as_path())
            } else {
                target.parent()
            };
            let dir = dir.filter(|dir| dir.is_dir()).ok_or("文件或目录不存在")?;
            cmd.arg(normalize_windows_path(dir));
        }
        cmd.spawn()
            .map_err(|err| format!("无法打开所在文件夹：{err}"))?;
        return Ok(());
    }
    #[cfg(target_os = "macos")]
    {
        let mut cmd = std::process::Command::new("open");
        if target.is_file() {
            cmd.arg("-R").arg(&target);
        } else {
            let dir = if target.is_dir() {
                Some(target.as_path())
            } else {
                target.parent()
            };
            let dir = dir.filter(|dir| dir.is_dir()).ok_or("文件或目录不存在")?;
            cmd.arg(dir);
        }
        cmd.spawn()
            .map_err(|err| format!("无法打开所在文件夹：{err}"))?;
        return Ok(());
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let dir = if target.is_dir() {
            Some(target.as_path())
        } else {
            target.parent()
        };
        let dir = dir.filter(|dir| dir.is_dir()).ok_or("文件或目录不存在")?;
        std::process::Command::new("xdg-open")
            .arg(dir)
            .spawn()
            .map_err(|err| format!("无法打开所在文件夹：{err}"))?;
        return Ok(());
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = target;
        Err("当前系统不支持此功能".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::PluginConfig;

    #[test]
    fn resolves_absolute_and_relative_paths_with_optional_line_numbers() {
        let root = std::env::current_dir().unwrap();
        let file = root.join("Cargo.toml");
        assert!(file.is_file());
        assert_eq!(resolve("Cargo.toml:42:3", root.to_str()).unwrap(), file);
        assert_eq!(
            resolve(&format!("{}#L10", file.display()), None).unwrap(),
            file
        );
        assert_eq!(
            resolve(&format!("{}#L10-L20", file.display()), None).unwrap(),
            file
        );
        assert!(resolve("Cargo.toml", None).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn rejects_network_device_and_quoted_paths() {
        assert!(resolve(r"\\server\share\a.txt", None).is_err());
        assert!(resolve(r"\\?\C:\a.txt", None).is_err());
        assert!(resolve("C:\\a\"b.txt", None).is_err());
    }

    #[test]
    fn normalizes_forward_slashes_for_windows_shell() {
        assert_eq!(
            normalize_windows_path(Path::new("E:/a/b.txt")),
            r"E:\a\b.txt"
        );
    }

    #[test]
    fn plugin_defaults_disabled_and_validates_settings() {
        let mut cfg = PluginConfig::default();
        assert!(cfg.is_plugin_disabled(PLUGIN_ID));
        assert!(PLUGIN.check(&cfg, Some("delay")).is_err());
        assert!(PLUGIN.check(&cfg, Some("open")).is_err());
        assert!(PLUGIN.check(&cfg, Some("reveal")).is_err());

        assert!(PLUGIN
            .update(&mut cfg, None, Some(json!({ "unknown": true })))
            .is_err());
        assert!(PLUGIN
            .update(&mut cfg, None, Some(json!({ "doubleClickReveal": "yes" })))
            .is_err());

        PLUGIN
            .update(&mut cfg, Some(true), Some(json!({ "doubleClickReveal": false })))
            .unwrap();
        assert!(!cfg.is_plugin_disabled(PLUGIN_ID));
        assert!(PLUGIN.check(&cfg, Some("delay")).is_ok());
        assert!(PLUGIN.check(&cfg, Some("open")).is_ok());
        assert!(PLUGIN.check(&cfg, Some("reveal")).is_ok());
        assert_eq!(
            PLUGIN.info(&cfg)["settings"]["doubleClickReveal"],
            json!(false)
        );
    }

    #[tokio::test]
    async fn delay_command_returns_positive_ms() {
        let state = crate::plugins::tests::state();
        PLUGIN
            .update(&mut state.config.write().await.plugins, Some(true), None)
            .unwrap();
        let res = crate::plugins::invoke(&state, PLUGIN_ID, "delay", json!({}))
            .await
            .unwrap();
        assert!(res["delayMs"].as_u64().unwrap_or(0) > 0);
    }
}
