//! Runtime-installable V2 JavaScript plugin packages. Code files live on disk
//! under `<app_config_dir>/plugins/<id>/<version>/` and are loaded by the
//! webview through the `astrism-plugin` custom protocol.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs;
use std::io::Write;
use std::sync::Mutex;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Manager};

static PACKAGE_IO: Mutex<()> = Mutex::new(());

const ALLOWED_PERMISSIONS: &[&str] = &[
    "view", "settings", "metrics", "search", "commands", "storage", "events", "services",
    "workspace", "poll", "copy", "projects",
];
const RESERVED_IDS: &[&str] = &[
    "herdr", "settings", "plugins", "constructor", "prototype", "workspace", "gateway", "hypernova",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstalledPackage {
    pub id: String,
    pub version: String,
    pub enabled: bool,
    pub source: String,
    pub installed_at_ms: u64,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn valid_id(id: &str) -> bool {
    let mut chars = id.chars();
    let Some(first) = chars.next() else { return false };
    first.is_ascii_lowercase()
        && (2..=48).contains(&id.len())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn valid_version(v: &str) -> bool {
    if v.is_empty() || v.len() > 40 || v.contains('/') || v.contains('\\') || v.contains(' ') {
        return false;
    }
    let core = v.split_once('-').map(|(c, _)| c).unwrap_or(v);
    let parts: Vec<&str> = core.split('.').collect();
    parts.len() == 3 && parts.iter().all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
}

fn valid_rel_path(p: &str) -> bool {
    if p.is_empty() || p.contains('\\') || p.contains('%') || p.starts_with('/') {
        return false;
    }
    if !p.split('/').all(|seg| {
        !seg.is_empty()
            && seg != "."
            && seg != ".."
            && seg.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    }) {
        return false;
    }
    let lower = p.to_ascii_lowercase();
    [".js", ".mjs", ".css", ".json", ".svg", ".txt"].iter().any(|ext| lower.ends_with(ext))
}

fn package_files(data: &Value) -> Result<Option<(String, Vec<(String, String)>)>, String> {
    let has_code = data.get("code").is_some() || data.get("files").is_some() || data.get("entry").is_some();
    if !has_code {
        return Ok(None);
    }
    let entry = data.get("entry").and_then(Value::as_str).unwrap_or("index.js").to_string();
    if !valid_rel_path(&entry) || !(entry.ends_with(".js") || entry.ends_with(".mjs")) {
        return Err("插件入口 entry 必须是包内的 .js 或 .mjs 相对路径".into());
    }
    let mut files: Vec<(String, String)> = Vec::new();
    if let Some(obj) = data.get("files").and_then(Value::as_object) {
        for (k, v) in obj {
            if !valid_rel_path(k) {
                return Err(format!("插件文件路径不合法：{k}"));
            }
            let Some(text) = v.as_str() else {
                return Err(format!("插件文件 {k} 内容必须是字符串"));
            };
            files.push((k.clone(), text.to_string()));
        }
    }
    if let Some(code) = data.get("code").and_then(Value::as_str) {
        files.retain(|(k, _)| k != &entry);
        files.push((entry.clone(), code.to_string()));
    }
    if !files.iter().any(|(k, _)| k == &entry) {
        return Err("代码插件的 files 中缺少入口文件 entry".into());
    }
    Ok(Some((entry, files)))
}

fn validate_source(source: &str) -> Result<(Value, String, String, Option<(String, Vec<(String, String)>)>), String> {
    let data: Value = serde_json::from_str(source).map_err(|_| "无法解析插件 JSON 清单".to_string())?;
    if !data.is_object() || data.get("apiVersion").and_then(Value::as_u64) != Some(super::API_VERSION as u64) {
        return Err("插件需要声明 apiVersion: 2".into());
    }
    let id = data.get("id").and_then(Value::as_str).unwrap_or("").to_string();
    if !valid_id(&id)
        || RESERVED_IDS.contains(&id.as_str())
        || super::PLUGINS.iter().any(|p| p.id == id)
    {
        return Err(format!("插件 ID 不可用或与内置插件冲突：{id}"));
    }
    let version = data.get("version").and_then(Value::as_str).unwrap_or("").to_string();
    if !valid_version(&version) {
        return Err("插件版本需要使用 1.0.0 格式".into());
    }
    for key in ["name", "description"] {
        if data.get(key).and_then(Value::as_str).is_none_or(|s| s.trim().is_empty()) {
            return Err(format!("插件清单缺少 {key}"));
        }
    }
    if let Some(perms) = data.get("permissions") {
        let arr = perms.as_array().ok_or("permissions 必须是数组")?;
        for p in arr {
            let name = p.as_str().ok_or("权限名必须是字符串")?;
            if !ALLOWED_PERMISSIONS.contains(&name) {
                return Err(format!("本地代码插件不允许声明权限 {name}"));
            }
        }
    }
    let files = package_files(&data)?;
    Ok((data, id, version, files))
}

fn registry_path(root: &Path) -> PathBuf {
    root.join("installed.json")
}

fn read_registry(root: &Path) -> Result<Vec<InstalledPackage>, String> {
    let path = registry_path(root);
    if !path.is_file() {
        return Ok(Vec::new());
    }
    let text = fs::read_to_string(&path).map_err(|e| format!("读取插件注册表失败：{e}"))?;
    serde_json::from_str(&text).map_err(|e| format!("插件注册表损坏：{e}"))
}

fn write_registry(root: &Path, items: &[InstalledPackage]) -> Result<(), String> {
    fs::create_dir_all(root).map_err(|e| format!("创建插件目录失败：{e}"))?;
    let mut tmp = tempfile::NamedTempFile::new_in(root).map_err(|e| format!("创建插件注册表失败：{e}"))?;
    tmp.write_all(&serde_json::to_vec_pretty(items).map_err(|e| e.to_string())?)
        .map_err(|e| format!("写入插件注册表失败：{e}"))?;
    tmp.persist(registry_path(root)).map_err(|e| format!("提交插件注册表失败：{e}"))?;
    Ok(())
}

fn package_root(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_config_dir()
        .map_err(|e| format!("无法定位应用配置目录：{e}"))?
        .join("plugins");
    fs::create_dir_all(&dir).map_err(|e| format!("创建插件根目录失败：{e}"))?;
    Ok(dir)
}

fn public_record(item: &InstalledPackage) -> Value {
    let base_url = if cfg!(any(target_os = "windows", target_os = "android")) {
        format!("http://astrism-plugin.localhost/{}/{}/{}/", item.id, item.version, item.installed_at_ms)
    } else {
        format!("astrism-plugin://localhost/{}/{}/{}/", item.id, item.version, item.installed_at_ms)
    };
    json!({
        "id": item.id,
        "version": item.version,
        "enabled": item.enabled,
        "source": item.source,
        "installedAtMs": item.installed_at_ms,
        "baseUrl": base_url,
    })
}

fn install_at(root: &Path, source: &str, enabled_override: Option<bool>) -> Result<InstalledPackage, String> {
    let (_data, id, version, files) = validate_source(source)?;
    let mut list = read_registry(root)?;
    let previous = list.iter().find(|p| p.id == id);
    let generation = now_ms().max(previous.map(|p| p.installed_at_ms.saturating_add(1)).unwrap_or(0));
    let enabled = enabled_override.or(previous.map(|p| p.enabled)).unwrap_or(true);
    let pkg_root = root.join(&id);
    let version_root = pkg_root.join(&version);
    let dest = version_root.join(generation.to_string());
    fs::create_dir_all(&dest).map_err(|e| format!("创建插件包目录失败：{e}"))?;
    let write_result = (|| -> Result<(), String> {
        for (rel, text) in files.map(|(_, files)| files).unwrap_or_default() {
            let path = dest.join(&rel);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).map_err(|e| format!("创建子目录失败：{e}"))?;
            }
            fs::write(&path, text).map_err(|e| format!("写入插件文件 {rel} 失败：{e}"))?;
        }
        Ok(())
    })();
    if let Err(e) = write_result {
        let _ = fs::remove_dir_all(&dest);
        return Err(e);
    }
    list.retain(|p| p.id != id);
    let record = InstalledPackage { id: id.clone(), version: version.clone(), enabled,
        source: source.to_string(), installed_at_ms: generation };
    list.push(record.clone());
    if let Err(e) = write_registry(root, &list) {
        let _ = fs::remove_dir_all(&dest);
        return Err(e);
    }
    // Keep the prior installation intact until the new registry is committed.
    if let Ok(entries) = fs::read_dir(&pkg_root) {
        for entry in entries.flatten() {
            if entry.path() != version_root && entry.path().is_dir() {
                let _ = fs::remove_dir_all(entry.path());
            }
        }
    }
    if let Ok(entries) = fs::read_dir(&version_root) {
        for entry in entries.flatten() {
            if entry.path() != dest {
                let _ = if entry.path().is_dir() { fs::remove_dir_all(entry.path()) } else { fs::remove_file(entry.path()) };
            }
        }
    }
    Ok(record)
}

fn remove_at(root: &Path, id: &str) -> Result<(), String> {
    if !valid_id(id) {
        return Err("非法插件 ID".into());
    }
    let mut list = read_registry(root)?;
    list.retain(|p| p.id != id);
    write_registry(root, &list)?;
    let dir = root.join(id);
    if dir.exists() {
        fs::remove_dir_all(&dir).map_err(|e| format!("删除插件文件失败：{e}"))?;
    }
    Ok(())
}

fn set_enabled_at(root: &Path, id: &str, enabled: bool) -> Result<(), String> {
    let mut list = read_registry(root)?;
    let item = list.iter_mut().find(|p| p.id == id).ok_or("插件未安装")?;
    item.enabled = enabled;
    write_registry(root, &list)
}

#[tauri::command]
pub async fn plugin_package_list(app: AppHandle) -> Result<Vec<Value>, String> {
    let root = package_root(&app)?;
    let _lock = PACKAGE_IO.lock().map_err(|e| e.to_string())?;
    let list = read_registry(&root)?;
    Ok(list.iter().map(public_record).collect())
}

#[tauri::command]
pub async fn plugin_package_fetch(state: tauri::State<'_, crate::models::AppState>, url: String) -> Result<String, String> {
    let url = url::Url::parse(&url).map_err(|e| format!("插件地址无效：{e}"))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err("请输入 HTTP(S) 插件包地址".into());
    }
    let response = state.http.get(url).send().await.map_err(|e| format!("下载插件失败：{e}"))?;
    response.error_for_status().map_err(|e| format!("下载插件失败：{e}"))?
        .text().await.map_err(|e| format!("读取插件包失败：{e}"))
}

#[tauri::command]
pub async fn plugin_package_install(app: AppHandle, source: String) -> Result<Value, String> {
    let root = package_root(&app)?;
    let _lock = PACKAGE_IO.lock().map_err(|e| e.to_string())?;
    let record = install_at(&root, &source, None)?;
    Ok(public_record(&record))
}

#[tauri::command]
pub async fn plugin_package_remove(app: AppHandle, id: String) -> Result<(), String> {
    let root = package_root(&app)?;
    let _lock = PACKAGE_IO.lock().map_err(|e| e.to_string())?;
    remove_at(&root, &id)
}

#[tauri::command]
pub async fn plugin_package_set_enabled(app: AppHandle, id: String, enabled: bool) -> Result<(), String> {
    let root = package_root(&app)?;
    let _lock = PACKAGE_IO.lock().map_err(|e| e.to_string())?;
    set_enabled_at(&root, &id, enabled)
}

pub fn serve_asset(app: &AppHandle, uri_path: &str) -> tauri::http::Response<Vec<u8>> {
    let not_found = || {
        tauri::http::Response::builder()
            .status(404)
            .header("Access-Control-Allow-Origin", "*")
            .header("Content-Type", "text/plain; charset=utf-8")
            .body(b"plugin asset not found".to_vec())
            .unwrap()
    };
    let rel_path = uri_path.trim_start_matches('/');
    let segments: Vec<&str> = rel_path.split('/').collect();
    if segments.len() < 4
        || !valid_id(segments[0])
        || !valid_version(segments[1])
        || segments[2].parse::<u64>().is_err()
        || !valid_rel_path(&segments[3..].join("/"))
    {
        return not_found();
    }
    let Ok(root) = app.path().app_config_dir().map(|p| p.join("plugins")) else {
        return not_found();
    };
    let base = root.join(segments[0]).join(segments[1]).join(segments[2]);
    let candidate = base.join(segments[3..].join("/"));
    let (Ok(base_canon), Ok(target_canon)) = (fs::canonicalize(&base), fs::canonicalize(&candidate)) else {
        return not_found();
    };
    if !target_canon.starts_with(&base_canon) || !target_canon.is_file() {
        return not_found();
    }
    let Ok(bytes) = fs::read(&target_canon) else { return not_found() };
    let mime = if uri_path.ends_with(".js") || uri_path.ends_with(".mjs") {
        "text/javascript; charset=utf-8"
    } else if uri_path.ends_with(".css") {
        "text/css; charset=utf-8"
    } else if uri_path.ends_with(".json") {
        "application/json; charset=utf-8"
    } else if uri_path.ends_with(".svg") {
        "image/svg+xml"
    } else {
        "text/plain; charset=utf-8"
    };
    tauri::http::Response::builder()
        .status(200)
        .header("Content-Type", mime)
        .header("Access-Control-Allow-Origin", "*")
        .header("Cache-Control", "no-cache")
        .body(bytes)
        .unwrap()
}

#[cfg(test)]
mod package_lifecycle_tests {
    use super::*;

    #[test]
    fn installed_code_and_declarative_packages_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let source = include_str!("../../../market/example-notepad/package-v2.json");
        let first = install_at(root, source, None).unwrap();
        let first_path = root.join(&first.id).join(&first.version).join(first.installed_at_ms.to_string());
        assert!(first_path.join("index.js").is_file());
        assert!(first_path.join("defaults.js").is_file());
        set_enabled_at(root, &first.id, false).unwrap();
        assert!(!read_registry(root).unwrap()[0].enabled);
        let mut upgraded: Value = serde_json::from_str(source).unwrap();
        upgraded["files"]["defaults.js"] = json!("export const initial = 'updated';");
        let second = install_at(root, &upgraded.to_string(), None).unwrap();
        assert_ne!(public_record(&first)["baseUrl"], public_record(&second)["baseUrl"]);
        assert!(!second.enabled);
        assert!(!first_path.exists());
        let new_path = root.join(&second.id).join(&second.version).join(second.installed_at_ms.to_string());
        assert_eq!(fs::read_to_string(new_path.join("defaults.js")).unwrap(), "export const initial = 'updated';");
        set_enabled_at(root, &second.id, true).unwrap();
        assert!(read_registry(root).unwrap()[0].enabled);
        remove_at(root, &second.id).unwrap();
        assert!(read_registry(root).unwrap().is_empty());
        assert!(!root.join(&second.id).exists());
        let declarative = json!({"apiVersion":2,"id":"demo-notes","version":"1.0.0","name":"Notes","description":"notes","notes":true,"actions":[]});
        let installed = install_at(root, &declarative.to_string(), None).unwrap();
        assert_eq!(read_registry(root).unwrap()[0].id, installed.id);
    }
}
