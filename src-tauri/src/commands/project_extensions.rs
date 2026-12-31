//! Generic project profile and extension data, stored with the project.
use super::project_files::{project_path, WRITES};
use serde_json::{json, Value};
use std::{fs, io::Write, path::{Path, PathBuf}};

fn component(value: &str) -> Result<&str, String> {
    if !value.is_empty() && value.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        Ok(value)
    } else { Err("Invalid extension identifier".into()) }
}

fn directory(root: &Path, parts: &[&str], create: bool) -> Result<Option<PathBuf>, String> {
    let mut path = root.to_path_buf();
    for part in parts {
        path.push(part);
        if !path.exists() {
            if !create { return Ok(None); }
            fs::create_dir(&path).map_err(|e| e.to_string())?;
        }
        let resolved = fs::canonicalize(&path).map_err(|e| e.to_string())?;
        if !resolved.starts_with(root) || !resolved.is_dir() { return Err("Extension directory is outside the project".into()); }
        path = resolved;
    }
    Ok(Some(path))
}

fn read(root: &Path, path: &Path) -> Result<Option<Value>, String> {
    if !path.exists() { return Ok(None); }
    let actual = fs::canonicalize(path).map_err(|e| e.to_string())?;
    if !actual.starts_with(root) { return Err("Extension file is outside the project".into()); }
    serde_json::from_slice(&fs::read(actual).map_err(|e| e.to_string())?).map(Some).map_err(|e| e.to_string())
}

fn write(path: &Path, value: &Value) -> Result<(), String> {
    let mut temp = tempfile::NamedTempFile::new_in(path.parent().ok_or("Missing directory")?).map_err(|e| e.to_string())?;
    serde_json::to_writer_pretty(&mut temp, value).map_err(|e| e.to_string())?;
    temp.write_all(b"\n").and_then(|_| temp.as_file().sync_all()).map_err(|e| e.to_string())?;
    temp.persist(path).map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
pub async fn project_extension_profile(token: String, profile: Option<Value>) -> Result<Option<Value>, String> {
    tokio::task::spawn_blocking(move || {
        let _lock = WRITES.lock().map_err(|_| "Project write unavailable")?;
        let root = project_path(&token, ".")?;
        let Some(dir) = directory(&root, &[".astrism"], profile.is_some())? else { return Ok(None); };
        let path = dir.join("project-profile.json");
        let current = read(&root, &path)?;
        if let Some(profile) = profile {
            let id = component(profile.get("id").and_then(Value::as_str).ok_or("Missing profile id")?)?;
            if let Some(current) = current {
                if current.get("id").and_then(Value::as_str) != Some(id) { return Err("This project already has a profile".into()); }
                return Ok(Some(current));
            }
            let saved = json!({"id":id,"name":profile.get("name"),"hide":profile.get("hide"),"terminalKinds":profile.get("terminalKinds")});
            write(&path, &saved)?;
            Ok(Some(saved))
        } else { Ok(current) }
    }).await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn project_extension_data(token: String, extension: String, key: String, value: Option<Value>) -> Result<Option<Value>, String> {
    tokio::task::spawn_blocking(move || {
        let _lock = WRITES.lock().map_err(|_| "Project write unavailable")?;
        let root = project_path(&token, ".")?;
        let extension = component(&extension)?;
        let key = component(&key)?;
        let Some(dir) = directory(&root, &[".astrism", "extensions", extension], value.is_some())? else { return Ok(None); };
        let path = dir.join(format!("{key}.json"));
        let current = read(&root, &path)?;
        if let Some(value) = value {
            write(&path, &value)?;
            Ok(Some(value))
        } else { Ok(current) }
    }).await.map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::project_files::project_files_pick;

    #[tokio::test]
    async fn project_extensions_survive_profile_reload_without_affecting_other_projects() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        let token = |grant: Value| grant["token"].as_str().unwrap().to_owned();
        let first = token(project_files_pick(a.path().to_string_lossy().into_owned()).await.unwrap().unwrap());
        let second = token(project_files_pick(b.path().to_string_lossy().into_owned()).await.unwrap().unwrap());
        let profile = json!({"id":"research","name":"Research","hide":["ide"],"terminalKinds":["run","debug"]});
        assert_eq!(project_extension_profile(first.clone(), None).await.unwrap(), None);
        project_extension_profile(first.clone(), Some(profile.clone())).await.unwrap();
        assert_eq!(project_extension_profile(first.clone(), None).await.unwrap(), Some(profile));
        assert!(project_extension_profile(first.clone(), Some(json!({"id":"other"}))).await.is_err());
        project_extension_data(first.clone(), "research".into(), "runs".into(), Some(json!([{"id":"one"}]))).await.unwrap();
        assert_eq!(project_extension_data(first, "research".into(), "runs".into(), None).await.unwrap(),Some(json!([{"id":"one"}])));
        assert_eq!(project_extension_profile(second.clone(), None).await.unwrap(),None);
        assert_eq!(project_extension_data(second, "research".into(), "runs".into(), None).await.unwrap(),None);
    }
}
