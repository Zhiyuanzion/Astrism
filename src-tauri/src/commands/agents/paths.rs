//! PATH discovery shared by the desktop launcher and independent Agent processes.
use std::path::PathBuf;
use tokio::process::Command;
#[cfg(windows)] use std::time::Duration;
pub fn home_dir_path() -> PathBuf {
    std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .map(PathBuf::from)
        .unwrap_or_default()
}

fn normalize_path_entry(dir: &str) -> String {
    dir.trim()
        .trim_end_matches(['\\', '/'])
        .to_ascii_lowercase()
}

/// Merge `current` PATH entries (preserved first) with newly discovered `fresh`
/// entries, deduplicating case-insensitively while ignoring trailing slashes.
/// Mirrors Alma's `winpath.Widen` semantics using `;` as the Windows separator.
fn widen_path_entries(current: &str, fresh: &str) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for raw in current.split(';').chain(fresh.split(';')) {
        let trimmed = raw.trim();
        let norm = normalize_path_entry(trimmed);
        if norm.is_empty() || !seen.insert(norm) {
            continue;
        }
        out.push(trimmed.to_string());
    }
    out
}

#[cfg(windows)]
fn expand_windows_env_vars(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.char_indices().peekable();
    while let Some((idx, ch)) = chars.next() {
        if ch != '%' {
            out.push(ch);
            continue;
        }
        let mut end = None;
        for (j, c) in raw[idx + 1..].char_indices() {
            if c == '%' {
                end = Some(idx + 1 + j);
                break;
            }
        }
        let Some(close_idx) = end else {
            out.push('%');
            continue;
        };
        let name = &raw[idx + 1..close_idx];
        if !name.is_empty() {
            if let Ok(val) = std::env::var(name) {
                out.push_str(&val);
                while let Some(&(next_idx, _)) = chars.peek() {
                    if next_idx <= close_idx {
                        chars.next();
                    } else {
                        break;
                    }
                }
                continue;
            }
        }
        out.push('%');
    }
    out
}

#[cfg(windows)]
fn parse_reg_path_output(output: &str, value_name: &str) -> Option<String> {
    let target = value_name.to_ascii_lowercase();
    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let lower = trimmed.to_ascii_lowercase();
        if !lower.starts_with(&target) {
            continue;
        }
        let after_name = &trimmed[value_name.len()..];
        let Some(first_ws) = after_name.chars().next().filter(|c| c.is_whitespace()) else {
            continue;
        };
        let _ = first_ws;
        let rest = after_name.trim_start();
        let Some((reg_type, tail)) = rest.split_once(char::is_whitespace) else {
            continue;
        };
        if !reg_type.to_ascii_uppercase().starts_with("REG_") {
            continue;
        }
        let value = tail.trim();
        if !value.is_empty() {
            return Some(value.to_string());
        }
    }
    None
}

#[cfg(windows)]
fn query_registry_path_value(key: &str) -> Option<String> {
    use std::os::windows::process::CommandExt;
    let out = std::process::Command::new("reg")
        .args(["query", key, "/v", "Path"])
        .creation_flags(0x08000000) // CREATE_NO_WINDOW
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    parse_reg_path_output(&text, "Path").map(|v| expand_windows_env_vars(&v))
}

#[cfg(windows)]
fn known_windows_cli_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let home = home_dir_path();
    if let Ok(appdata) = std::env::var("APPDATA") {
        dirs.push(PathBuf::from(appdata).join("npm"));
    }
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        let local_pb = PathBuf::from(local);
        dirs.push(local_pb.join("npm"));
    }
    dirs.push(home.join(".local").join("bin"));
    dirs.push(home.join(".bun").join("bin"));
    dirs.push(home.join(".cargo").join("bin"));
    dirs
}

#[cfg(windows)]
fn refreshed_windows_fresh_path() -> String {
    use std::sync::{Mutex, OnceLock};
    const TTL: Duration = Duration::from_secs(15);
    static CACHE: OnceLock<Mutex<Option<(std::time::Instant, String)>>> = OnceLock::new();
    let lock = CACHE.get_or_init(|| Mutex::new(None));
    if let Ok(guard) = lock.lock() {
        if let Some((at, ref cached)) = *guard {
            if at.elapsed() < TTL {
                return cached.clone();
            }
        }
    }
    let mut parts = Vec::new();
    if let Some(machine) = query_registry_path_value(
        r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Environment",
    ) {
        parts.push(machine);
    }
    if let Some(user) = query_registry_path_value(r"HKCU\Environment") {
        parts.push(user);
    }
    for dir in known_windows_cli_dirs() {
        parts.push(dir.to_string_lossy().into_owned());
    }
    let fresh = parts.join(";");
    if let Ok(mut guard) = lock.lock() {
        *guard = Some((std::time::Instant::now(), fresh.clone()));
    }
    fresh
}

#[cfg(windows)]
fn widened_process_path() -> Option<String> {
    let current = std::env::var("PATH").unwrap_or_default();
    let fresh = refreshed_windows_fresh_path();
    let merged = widen_path_entries(&current, &fresh);
    (!merged.is_empty()).then(|| merged.join(";"))
}

#[cfg(windows)]
pub fn inject_widened_path(cmd: &mut Command) {
    if let Some(path) = widened_process_path() {
        cmd.env("PATH", path);
    }
}

#[cfg(not(windows))]
pub fn inject_widened_path(_cmd: &mut Command) {}

pub fn command_on_path(name: &str) -> Option<String> {
    #[cfg(windows)]
    let dirs: Vec<PathBuf> = {
        let current = std::env::var("PATH").unwrap_or_default();
        let fresh = refreshed_windows_fresh_path();
        widen_path_entries(&current, &fresh)
            .into_iter()
            .map(PathBuf::from)
            .collect()
    };
    #[cfg(not(windows))]
    let dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    for dir in dirs {
        for ext in ["exe", "cmd", "bat"] {
            let candidate = dir.join(format!("{name}.{ext}"));
            if candidate.is_file() {
                return Some(candidate.to_string_lossy().into_owned());
            }
        }
        let bare = dir.join(name);
        if bare.is_file() {
            return Some(bare.to_string_lossy().into_owned());
        }
    }
    None
}
