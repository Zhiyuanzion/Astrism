use serde_json::{json, Value};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};
/// Update or remove `composer-predictions-enabled` under `[desktop]` in a Codex
/// `config.toml` string while preserving all other sections, keys, and comments.
/// Returns `(updated_toml, previous_value)`.
pub fn upsert_desktop_composer_predictions(
    content: &str,
    desired: Option<bool>,
) -> Result<(String, Option<bool>), String> {
    use toml_edit::{DocumentMut, Item, Table};
    const KEY: &str = "composer-predictions-enabled";
    let mut doc = content
        .parse::<DocumentMut>()
        .map_err(|e| format!("Codex config.toml 解析失败，已保留原文件：{}", e.message()))?;
    if !doc.contains_key("desktop") && desired.is_none() {
        return Ok((content.into(), None));
    }
    let desktop = doc
        .entry("desktop")
        .or_insert(Item::Table(Table::new()))
        .as_table_like_mut()
        .ok_or("Codex desktop 必须为 TOML 表")?;
    let prev = desktop
        .get(KEY)
        .map(|v| v.as_bool().ok_or("Codex 输入预测设置必须为布尔值"))
        .transpose()?;
    if prev == desired {
        return Ok((content.into(), prev));
    }
    if let Some(flag) = desired {
        let mut value = toml_edit::Value::from(flag);
        if let Some(old) = desktop.get(KEY).and_then(Item::as_value) {
            *value.decor_mut() = old.decor().clone();
        }
        desktop.insert(KEY, Item::Value(value));
    } else {
        desktop.remove(KEY);
    }
    let mut out = doc.to_string();
    if content.contains("\r\n") {
        out = out.replace("\r\n", "\n").replace('\n', "\r\n");
    }
    Ok((out, prev))
}

fn settings_path() -> Option<PathBuf> {
    std::env::var_os("CODEX_HOME")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("USERPROFILE")
                .or_else(|| std::env::var_os("HOME"))
                .map(|d| PathBuf::from(d).join(".codex"))
        })
        .map(|d| d.join("config.toml"))
}
fn replace(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let dir = path.parent().ok_or("Invalid settings path")?;
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut f = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
    f.write_all(bytes)
        .and_then(|_| f.as_file().sync_all())
        .map_err(|e| e.to_string())?;
    if let Ok(meta) = fs::metadata(path) {
        f.as_file()
            .set_permissions(meta.permissions())
            .map_err(|e| e.to_string())?;
    }
    f.persist(path).map_err(|e| e.to_string())?;
    Ok(())
}
// Record only the owned key and its previous value before changing it. Never
// save a copy of the user's entire Codex config. Restore on explicit opt-out.
pub(super) fn sync(backup: &Path, desired: Option<bool>) -> Result<Value, String> {
    let Some(path) = settings_path() else {
        return Ok(Value::Null);
    };
    if desired.is_none() && !backup.exists() {
        return Ok(json!({"taking_over":false}));
    }
    let content = match fs::read_to_string(&path) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e.to_string()),
    };
    let old = if backup.is_file() {
        Some(
            serde_json::from_slice::<Option<bool>>(&fs::read(backup).map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?,
        )
    } else {
        None
    };
    let target = desired.or(old.flatten());
    let (text, previous) = upsert_desktop_composer_predictions(&content, target)?;
    if desired.is_some() && old.is_none() {
        replace(
            backup,
            &serde_json::to_vec(&previous).map_err(|e| e.to_string())?,
        )?;
    }
    if text != content {
        replace(&path, text.as_bytes())?;
    }
    if desired.is_none() && backup.is_file() {
        fs::remove_file(backup).map_err(|e| e.to_string())?;
    }
    Ok(
        json!({"taking_over":desired.is_some(),"config_path":path,"current_value":target,"in_sync":true}),
    )
}
