use std::{fs, path::Path};
use tauri::WebviewWindow;
#[cfg(windows)]
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowPlacement, SWP_NOACTIVATE, SWP_NOZORDER, SetWindowPos, WINDOWPLACEMENT,
};

/// Saved outer window dimensions in logical pixels, plus maximized state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SavedSize {
    pub width: f64,
    pub height: f64,
    pub maximized: bool,
}

pub fn load(file: &Path) -> Option<SavedSize> {
    let value: serde_json::Value = serde_json::from_slice(&fs::read(file).ok()?).ok()?;
    let size = SavedSize {
        width: value["width"].as_f64()?,
        height: value["height"].as_f64()?,
        maximized: value["maximized"].as_bool()?,
    };
    (size.width.is_finite()
        && size.height.is_finite()
        && size.width >= 400.0
        && size.height >= 300.0)
        .then_some(size)
}

#[cfg(windows)]
pub fn capture(
    window: &WebviewWindow,
    last_maximized: bool,
) -> Result<SavedSize, Box<dyn std::error::Error>> {
    // Win32 retains normal bounds while maximized/minimized in rcNormalPosition.
    let mut placement = WINDOWPLACEMENT {
        length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
        ..Default::default()
    };
    unsafe {
        GetWindowPlacement(
            windows::Win32::Foundation::HWND(window.hwnd()?.0),
            &mut placement,
        )?;
    }
    let rect = placement.rcNormalPosition;
    let scale = window.scale_factor()?;
    let width = f64::from(rect.right - rect.left) / scale;
    let height = f64::from(rect.bottom - rect.top) / scale;
    let maximized = if window.is_minimized()? {
        last_maximized
    } else {
        window.is_maximized()?
    };
    Ok(SavedSize {
        width,
        height,
        maximized,
    })
}

#[cfg(not(windows))]
pub fn capture(
    window: &WebviewWindow,
    last_maximized: bool,
) -> Result<SavedSize, Box<dyn std::error::Error>> {
    if window.is_minimized()? || window.is_maximized()? || window.is_fullscreen()? {
        return Err("skip capture while minimized/maximized/fullscreen".into());
    }
    let dimensions = window.outer_size()?;
    let scale = window.scale_factor()?;
    Ok(SavedSize {
        width: f64::from(dimensions.width) / scale,
        height: f64::from(dimensions.height) / scale,
        maximized: last_maximized,
    })
}

pub fn save(file: &Path, size: SavedSize) -> std::io::Result<()> {
    if !size.width.is_finite() || !size.height.is_finite() || size.width < 400.0 || size.height < 300.0 {
        return Ok(());
    }
    if let Some(parent) = file.parent() {
        fs::create_dir_all(parent)?;
    }
    let payload = serde_json::json!({
        "width": size.width,
        "height": size.height,
        "maximized": size.maximized,
    })
    .to_string();
    let temporary = file.with_extension(format!("{}.tmp", std::process::id()));
    fs::write(&temporary, &payload)?;
    if fs::rename(&temporary, file).is_err() {
        let _ = fs::remove_file(file);
        if fs::rename(&temporary, file).is_err() {
            let _ = fs::remove_file(&temporary);
            fs::write(file, &payload)?;
        }
    }
    Ok(())
}

pub fn inner_dimensions(
    work: (u32, u32),
    frame: (u32, u32),
    scale: f64,
    saved: Option<SavedSize>,
) -> (u32, u32) {
    let default_w = (1120.0 * scale).min(f64::from(work.0) * 0.88);
    let default_h = (740.0 * scale).min(f64::from(work.1) * 0.88);
    let outer = saved
        .map(|size| (size.width * scale, size.height * scale))
        .unwrap_or((default_w, default_h));
    (
        (outer.0.round() as u32)
            .min(work.0)
            .saturating_sub(frame.0)
            .max(1),
        (outer.1.round() as u32)
            .min(work.1)
            .saturating_sub(frame.1)
            .max(1),
    )
}

pub fn place(
    window: &WebviewWindow,
    monitor: Option<&tauri::Monitor>,
    saved: Option<SavedSize>,
) -> tauri::Result<()> {
    let Some(monitor) = monitor else {
        return window.center();
    };
    let work = monitor.work_area();
    let scale = window.scale_factor()?;
    let outer = window.outer_size()?;
    let inner = window.inner_size()?;
    let frame = (
        outer.width.saturating_sub(inner.width),
        outer.height.saturating_sub(inner.height),
    );
    let (width, height) = inner_dimensions((work.size.width, work.size.height), frame, scale, saved);
    window.set_min_size(Some(tauri::PhysicalSize::new(
        ((900.0 * scale).round() as u32).min(width),
        ((600.0 * scale).round() as u32).min(height),
    )))?;

    #[cfg(windows)]
    {
        let target_outer_w = width.saturating_add(frame.0).min(work.size.width).max(1);
        let target_outer_h = height.saturating_add(frame.1).min(work.size.height).max(1);
        let x = work.position.x + (work.size.width.saturating_sub(target_outer_w) / 2) as i32;
        let y = work.position.y + (work.size.height.saturating_sub(target_outer_h) / 2) as i32;
        if let Ok(raw_hwnd) = window.hwnd() {
            let hwnd = windows::Win32::Foundation::HWND(raw_hwnd.0);
            if unsafe {
                SetWindowPos(
                    hwnd,
                    None,
                    x,
                    y,
                    target_outer_w as i32,
                    target_outer_h as i32,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                )
            }
            .is_ok()
            {
                if saved.is_some_and(|s| s.maximized) {
                    let _ = window.maximize();
                }
                return Ok(());
            }
        }
    }

    window.set_size(tauri::PhysicalSize::new(width, height))?;
    let outer = window.outer_size()?;
    window.set_position(tauri::PhysicalPosition::new(
        work.position.x + (work.size.width.saturating_sub(outer.width) / 2) as i32,
        work.position.y + (work.size.height.saturating_sub(outer.height) / 2) as i32,
    ))?;
    if saved.is_some_and(|s| s.maximized) {
        let _ = window.maximize();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn restored_size_tracks_dpi_and_fits_smaller_displays() {
        let saved = Some(SavedSize {
            width: 1400.0,
            height: 850.0,
            maximized: false,
        });
        assert_eq!(
            inner_dimensions((2560, 1400), (20, 49), 1.25, saved),
            (1730, 1014)
        );
        assert_eq!(
            inner_dimensions((1280, 720), (16, 39), 1.25, saved),
            (1264, 681)
        );
    }

    #[test]
    fn settings_round_trip_and_invalid_preferences_use_default() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let directory = std::env::temp_dir().join(format!(
            "hub-panel-winstate-{}-{}",
            std::process::id(),
            nonce
        ));
        let file = directory.join("window-state.json");
        assert_eq!(load(&file), None);
        let size = SavedSize {
            width: 1368.0,
            height: 736.0,
            maximized: true,
        };
        save(&file, size).unwrap();
        assert_eq!(load(&file), Some(size));
        save(&file, SavedSize { maximized: false, ..size }).unwrap();
        assert!(!load(&file).unwrap().maximized);
        fs::write(&file, r#"{"width":0,"height":900,"maximized":false}"#).unwrap();
        assert_eq!(load(&file), None);
        fs::write(&file, "incomplete").unwrap();
        assert_eq!(load(&file), None);
        let _ = fs::remove_file(file);
        let _ = fs::remove_dir(directory);
    }
}
