//! Persistent user-level environment variable & PATH management for the
//! standalone `aureole` terminal binary.
//!
//! - Windows: reads/writes `HKCU\Environment` via `[System.Environment]`
//!   (which broadcasts `WM_SETTINGCHANGE` and avoids `setx`'s 1024-char limit).
//! - Unix: manages a `# Aureole CLI` block in the user's shell rc file.

use std::path::{Path, PathBuf};

/// Strip Windows extended-length path prefix (`\\?\`) for human-readable PATH entries.
pub(super) fn clean_display_path(path: &Path) -> String {
    let raw = path.to_string_lossy();
    raw.strip_prefix(r"\\?\").unwrap_or(&raw).to_owned()
}

/// Directory containing the currently running `aureole` executable.
pub(super) fn current_exe_dir() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| format!("Cannot locate aureole executable: {e}"))?;
    let exe = std::fs::canonicalize(&exe).unwrap_or(exe);
    let dir = exe
        .parent()
        .ok_or_else(|| "Cannot determine executable parent directory".to_owned())?;
    Ok(PathBuf::from(clean_display_path(dir)))
}

/// Validate a user environment variable name.
/// Disallows `PATH` here so callers must use the dedicated PATH add/remove helpers.
pub(super) fn validate_env_key(key: &str) -> Result<&str, String> {
    let key = key.trim();
    if key.is_empty() || key.len() > 128 {
        return Err("Environment variable name must be 1–128 characters.".into());
    }
    let mut chars = key.chars();
    let first = chars.next().unwrap();
    if !(first.is_ascii_alphabetic() || first == '_') {
        return Err("Environment variable name must start with an ASCII letter or '_'.".into());
    }
    if !chars.all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err("Environment variable name may only contain ASCII letters, digits, and '_'.".into());
    }
    if key.eq_ignore_ascii_case("PATH") {
        return Err("Use --install-path / --uninstall-path (or /env) to modify PATH safely.".into());
    }
    Ok(key)
}

/// Parse `KEY=VALUE` pair for `--set-env` / `/env set`.
pub(super) fn parse_key_value(raw: &str) -> Result<(String, String), String> {
    let (k, v) = raw
        .split_once('=')
        .ok_or_else(|| "Expected KEY=VALUE format (for example: AUREOLE_MODEL=gpt-5).".to_owned())?;
    let key = validate_env_key(k)?;
    Ok((key.to_owned(), v.to_owned()))
}

fn normalize_path_entry(entry: &str) -> String {
    let trimmed = entry.trim().trim_matches('"');
    let trimmed = trimmed.strip_prefix(r"\\?\").unwrap_or(trimmed);
    let trimmed = trimmed.trim_end_matches(['\\', '/']);
    if cfg!(windows) {
        trimmed.replace('/', "\\").to_lowercase()
    } else {
        trimmed.to_owned()
    }
}

pub(super) fn path_contains_dir(path_value: &str, dir: &str) -> bool {
    let target = normalize_path_entry(dir);
    if target.is_empty() {
        return false;
    }
    let sep = if cfg!(windows) { ';' } else { ':' };
    path_value
        .split(sep)
        .any(|entry| normalize_path_entry(entry) == target)
}

fn add_dir_to_path_value(path_value: &str, dir: &str) -> (String, bool) {
    if path_contains_dir(path_value, dir) {
        return (path_value.to_owned(), false);
    }
    let sep = if cfg!(windows) { ';' } else { ':' };
    let mut entries: Vec<&str> = path_value
        .split(sep)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    entries.push(dir.trim());
    (entries.join(&sep.to_string()), true)
}

fn remove_dir_from_path_value(path_value: &str, dir: &str) -> (String, bool) {
    let target = normalize_path_entry(dir);
    let sep = if cfg!(windows) { ';' } else { ':' };
    let mut removed = false;
    let entries: Vec<&str> = path_value
        .split(sep)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .filter(|entry| {
            if normalize_path_entry(entry) == target {
                removed = true;
                false
            } else {
                true
            }
        })
        .collect();
    (entries.join(&sep.to_string()), removed)
}

#[cfg(windows)]
fn run_powershell_env(script: &str, envs: &[(&str, &str)]) -> Result<String, String> {
    let mut cmd = std::process::Command::new("powershell.exe");
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", script]);
    for (k, v) in envs {
        cmd.env(k, v);
    }
    let output = cmd
        .output()
        .map_err(|e| format!("Failed to invoke powershell.exe for environment update: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        let detail = if !stderr.is_empty() { stderr } else { stdout };
        return Err(format!("Environment update failed: {detail}"));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim_end_matches(['\r', '\n']).to_owned())
}

#[cfg(windows)]
pub(super) fn get_user_env(key: &str) -> Result<Option<String>, String> {
    let script = "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; \
                  $v = [System.Environment]::GetEnvironmentVariable($env:AUREOLE_OP_KEY, 'User'); \
                  if ($null -ne $v) { [Console]::Write($v) }";
    let val = run_powershell_env(script, &[("AUREOLE_OP_KEY", key)])?;
    if val.is_empty() {
        Ok(None)
    } else {
        Ok(Some(val))
    }
}

#[cfg(windows)]
pub(super) fn set_user_env(key: &str, value: &str) -> Result<String, String> {
    let key = validate_env_key(key)?;
    let script = "[System.Environment]::SetEnvironmentVariable($env:AUREOLE_OP_KEY, $env:AUREOLE_OP_VAL, 'User')";
    run_powershell_env(
        script,
        &[("AUREOLE_OP_KEY", key), ("AUREOLE_OP_VAL", value)],
    )?;
    Ok(format!(
        "Saved user environment variable {key}={value}. Open a new terminal for it to take effect."
    ))
}

#[cfg(windows)]
pub(super) fn unset_user_env(key: &str) -> Result<String, String> {
    let key = validate_env_key(key)?;
    let script = "[System.Environment]::SetEnvironmentVariable($env:AUREOLE_OP_KEY, $null, 'User')";
    run_powershell_env(script, &[("AUREOLE_OP_KEY", key)])?;
    Ok(format!(
        "Removed user environment variable {key}. Open a new terminal for changes to take effect."
    ))
}

#[cfg(windows)]
pub(super) fn is_current_exe_in_user_path() -> Result<bool, String> {
    let dir = clean_display_path(&current_exe_dir()?);
    let current = get_user_env("Path")?.unwrap_or_default();
    Ok(path_contains_dir(&current, &dir))
}

#[cfg(windows)]
pub(super) fn install_to_user_path() -> Result<String, String> {
    let dir = clean_display_path(&current_exe_dir()?);
    let current = get_user_env("Path")?.unwrap_or_default();
    let (updated, changed) = add_dir_to_path_value(&current, &dir);
    if !changed {
        return Ok(format!("Already in user PATH: {dir}"));
    }
    let script = "[System.Environment]::SetEnvironmentVariable('Path', $env:AUREOLE_OP_VAL, 'User')";
    run_powershell_env(script, &[("AUREOLE_OP_VAL", &updated)])?;
    Ok(format!(
        "Added {dir} to user PATH. Open a new terminal and run `aureole` directly."
    ))
}

#[cfg(windows)]
pub(super) fn uninstall_from_user_path() -> Result<String, String> {
    let dir = clean_display_path(&current_exe_dir()?);
    let current = get_user_env("Path")?.unwrap_or_default();
    let (updated, changed) = remove_dir_from_path_value(&current, &dir);
    if !changed {
        return Ok(format!("Not present in user PATH: {dir}"));
    }
    let script = "[System.Environment]::SetEnvironmentVariable('Path', $env:AUREOLE_OP_VAL, 'User')";
    run_powershell_env(script, &[("AUREOLE_OP_VAL", &updated)])?;
    Ok(format!(
        "Removed {dir} from user PATH. Open a new terminal for changes to take effect."
    ))
}

#[cfg(not(windows))]
fn shell_rc_path() -> Result<PathBuf, String> {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or_else(|| "Cannot determine HOME directory".to_owned())?;
    let shell = std::env::var("SHELL").unwrap_or_default();
    if shell.ends_with("zsh") {
        Ok(home.join(".zshrc"))
    } else if shell.ends_with("bash") {
        Ok(home.join(".bashrc"))
    } else {
        Ok(home.join(".profile"))
    }
}

#[cfg(not(windows))]
fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

#[cfg(not(windows))]
pub(super) fn get_user_env(key: &str) -> Result<Option<String>, String> {
    Ok(std::env::var(key).ok().filter(|v| !v.is_empty()))
}

#[cfg(not(windows))]
pub(super) fn set_user_env(key: &str, value: &str) -> Result<String, String> {
    let key = validate_env_key(key)?;
    let rc = shell_rc_path()?;
    let marker = format!("# aureole-env:{key}");
    let existing = std::fs::read_to_string(&rc).unwrap_or_default();
    let mut lines: Vec<String> = existing
        .lines()
        .filter(|l| !l.trim_end().ends_with(&marker))
        .map(str::to_owned)
        .collect();
    lines.push(format!("export {key}={} {marker}", shell_quote(value)));
    std::fs::write(&rc, format!("{}\n", lines.join("\n"))).map_err(|e| e.to_string())?;
    Ok(format!(
        "Saved {key} in {}. Run `source {}` or open a new shell.",
        rc.display(),
        rc.display()
    ))
}

#[cfg(not(windows))]
pub(super) fn unset_user_env(key: &str) -> Result<String, String> {
    let key = validate_env_key(key)?;
    let rc = shell_rc_path()?;
    let marker = format!("# aureole-env:{key}");
    let existing = std::fs::read_to_string(&rc).unwrap_or_default();
    let lines: Vec<&str> = existing
        .lines()
        .filter(|l| !l.trim_end().ends_with(&marker))
        .collect();
    std::fs::write(&rc, format!("{}\n", lines.join("\n"))).map_err(|e| e.to_string())?;
    Ok(format!("Removed {key} from {}.", rc.display()))
}

#[cfg(not(windows))]
pub(super) fn is_current_exe_in_user_path() -> Result<bool, String> {
    let dir = clean_display_path(&current_exe_dir()?);
    let current = std::env::var("PATH").unwrap_or_default();
    if path_contains_dir(&current, &dir) {
        return Ok(true);
    }
    let rc = shell_rc_path()?;
    let content = std::fs::read_to_string(&rc).unwrap_or_default();
    Ok(content.contains("# aureole-path") && content.contains(&dir))
}

#[cfg(not(windows))]
pub(super) fn install_to_user_path() -> Result<String, String> {
    let dir = clean_display_path(&current_exe_dir()?);
    let rc = shell_rc_path()?;
    let existing = std::fs::read_to_string(&rc).unwrap_or_default();
    if existing.contains("# aureole-path") && existing.contains(&dir) {
        return Ok(format!("Already configured in {}: {dir}", rc.display()));
    }
    let mut lines: Vec<String> = existing
        .lines()
        .filter(|l| !l.trim_end().ends_with("# aureole-path"))
        .map(str::to_owned)
        .collect();
    lines.push(format!("export PATH=\"{}:$PATH\" # aureole-path", dir.replace('"', "\\\"")));
    std::fs::write(&rc, format!("{}\n", lines.join("\n"))).map_err(|e| e.to_string())?;
    Ok(format!(
        "Added {dir} to {}. Run `source {}` or open a new shell.",
        rc.display(),
        rc.display()
    ))
}

#[cfg(not(windows))]
pub(super) fn uninstall_from_user_path() -> Result<String, String> {
    let rc = shell_rc_path()?;
    let existing = std::fs::read_to_string(&rc).unwrap_or_default();
    let before = existing.lines().count();
    let lines: Vec<&str> = existing
        .lines()
        .filter(|l| !l.trim_end().ends_with("# aureole-path"))
        .collect();
    if lines.len() == before {
        return Ok(format!("No Aureole PATH entry found in {}.", rc.display()));
    }
    std::fs::write(&rc, format!("{}\n", lines.join("\n"))).map_err(|e| e.to_string())?;
    Ok(format!("Removed Aureole PATH entry from {}.", rc.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_add_and_remove_are_idempotent() {
        let base = if cfg!(windows) {
            r"C:\Tools;D:\Bin\"
        } else {
            "/usr/local/bin:/opt/bin/"
        };
        let target = if cfg!(windows) { r"D:\code\panel" } else { "/opt/aureole" };
        let (added, changed) = add_dir_to_path_value(base, target);
        assert!(changed);
        assert!(path_contains_dir(&added, target));
        // Duplicate add should be no-op (even with trailing slash or different case on Windows).
        let alt = if cfg!(windows) { r"d:\code\panel\" } else { "/opt/aureole/" };
        let (again, changed2) = add_dir_to_path_value(&added, alt);
        assert!(!changed2);
        assert_eq!(added, again);

        let (removed, did_remove) = remove_dir_from_path_value(&added, alt);
        assert!(did_remove);
        assert!(!path_contains_dir(&removed, target));
    }

    #[test]
    fn env_key_validation_rejects_invalid_and_path() {
        assert!(validate_env_key("AUREOLE_MODEL").is_ok());
        assert!(validate_env_key("_CUSTOM_1").is_ok());
        assert!(validate_env_key("").is_err());
        assert!(validate_env_key("1BAD").is_err());
        assert!(validate_env_key("BAD-KEY").is_err());
        assert!(validate_env_key("PATH").is_err());
        assert!(validate_env_key("Path").is_err());
        assert_eq!(
            parse_key_value("AUREOLE_MODEL=gpt-5").unwrap(),
            ("AUREOLE_MODEL".to_owned(), "gpt-5".to_owned())
        );
        assert!(parse_key_value("MISSING_EQUALS").is_err());
    }
}
