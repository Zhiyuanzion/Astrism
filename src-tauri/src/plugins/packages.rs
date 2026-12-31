//! Runtime-installable V2 JavaScript plugin packages. Code files live on disk
//! under `<app_config_dir>/plugins/<id>/<version>/` and are loaded by the
//! webview through the `astrism-plugin` custom protocol.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Manager};

pub const MAX_SOURCE_BYTES: usize = 8 * 1024 * 1024;
const MAX_FILE_BYTES: usize = 2 * 1024 * 1024;
const MAX_FILES: usize = 64;

const ALLOWED_PERMISSIONS: &[&str] = &[
    "view", "settings", "metrics", "search", "commands", "storage", "events", "services",
    "workspace", "poll", "copy",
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
    if p.is_empty() || p.len() > 200 || p.contains('\\') || p.contains('%') || p.starts_with('/') {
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
    if files.is_empty() || files.len() > MAX_FILES {
        return Err(format!("代码插件需要 1 至 {MAX_FILES} 个文件"));
    }
    if !files.iter().any(|(k, _)| k == &entry) {
        return Err("代码插件的 files 中缺少入口文件 entry".into());
    }
    let mut total = 0usize;
    for (k, text) in &files {
        let size = text.len();
        if size > MAX_FILE_BYTES {
            return Err(format!("插件文件 {k} 超过 2 MB 上限"));
        }
        total += size;
        if total > MAX_SOURCE_BYTES {
            return Err("代码插件总体积超过 8 MB 上限".into());
        }
    }
    Ok(Some((entry, files)))
}

fn validate_source(source: &str) -> Result<(Value, String, String, Option<(String, Vec<(String, String)>)>), String> {
    if source.len() > MAX_SOURCE_BYTES {
        return Err("插件包不能超过 8 MB".into());
    }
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
    let tmp = root.join(format!(".installed-{}.json.tmp", now_ms()));
    let text = serde_json::to_string_pretty(items).map_err(|e| e.to_string())?;
    fs::write(&tmp, text).map_err(|e| format!("写入插件注册表失败：{e}"))?;
    fs::rename(&tmp, registry_path(root)).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("提交插件注册表失败：{e}")
    })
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
        format!("http://astrism-plugin.localhost/{}/{}/", item.id, item.version)
    } else {
        format!("astrism-plugin://localhost/{}/{}/", item.id, item.version)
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
    let pkg_root = root.join(&id);
    fs::create_dir_all(&pkg_root).map_err(|e| format!("创建插件包目录失败：{e}"))?;
    let tmp = pkg_root.join(format!(".tmp-{}", now_ms()));
    let write_result = (|| -> Result<(), String> {
        for (rel, text) in files.unwrap_or_default() {
            let dest = tmp.join(&rel);
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent).map_err(|e| format!("创建子目录失败：{e}"))?;
            }
            fs::write(&dest, text).map_err(|e| format!("写入插件文件 {rel} 失败：{e}"))?;
        }
        Ok(())
    })();
    if let Err(e) = write_result {
        let _ = fs::remove_dir_all(&tmp);
        let _ = fs::remove_dir(&pkg_root);
        return Err(e);
    }
    let dest = pkg_root.join(&version);
    if dest.exists() {
        fs::remove_dir_all(&dest).map_err(|e| format!("替换旧版本目录失败：{e}"))?;
    }
    if let Err(e) = fs::rename(&tmp, &dest) {
        let _ = fs::remove_dir_all(&tmp);
        return Err(format!("启用新版本目录失败：{e}"));
    }

    let mut list = read_registry(root)?;
    let previous_enabled = list.iter().find(|p| p.id == id).map(|p| p.enabled);
    let enabled = enabled_override.or(previous_enabled).unwrap_or(true);
    list.retain(|p| p.id != id);
    let record = InstalledPackage {
        id: id.clone(),
        version: version.clone(),
        enabled,
        source: source.to_string(),
        installed_at_ms: now_ms(),
    };
    list.push(record.clone());
    if let Err(e) = write_registry(root, &list) {
        let _ = fs::remove_dir_all(&dest);
        return Err(e);
    }

    if let Ok(entries) = fs::read_dir(&pkg_root) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = entry.path();
            if path.is_dir() && name != version && name.starts_with(".tmp-") {
                let _ = fs::remove_dir_all(&path);
            } else if path.is_dir() && valid_version(&name) && name != version {
                let _ = fs::remove_dir_all(&path);
            }
        }
    }
    Ok(record)
}

fn remove_at(root: &Path, id: &str) -> Result<(), String> {
    if !valid_id(id) {
        return Err("非法插件 ID".into());
    }
    let dir = root.join(id);
    if dir.exists() {
        fs::remove_dir_all(&dir).map_err(|e| format!("删除插件文件失败：{e}"))?;
    }
    let mut list = read_registry(root)?;
    list.retain(|p| p.id != id);
    write_registry(root, &list)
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
    let list = read_registry(&root)?;
    Ok(list.iter().map(public_record).collect())
}

#[tauri::command]
pub async fn plugin_package_install(app: AppHandle, source: String) -> Result<Value, String> {
    let root = package_root(&app)?;
    let record = install_at(&root, &source, None)?;
    Ok(public_record(&record))
}

#[tauri::command]
pub async fn plugin_package_remove(app: AppHandle, id: String) -> Result<(), String> {
    let root = package_root(&app)?;
    remove_at(&root, &id)
}

#[tauri::command]
pub async fn plugin_package_set_enabled(app: AppHandle, id: String, enabled: bool) -> Result<(), String> {
    let root = package_root(&app)?;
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
    if segments.len() < 3
        || !valid_id(segments[0])
        || !valid_version(segments[1])
        || !valid_rel_path(&segments[2..].join("/"))
    {
        return not_found();
    }
    let Ok(root) = app.path().app_config_dir().map(|p| p.join("plugins")) else {
        return not_found();
    };
    let base = root.join(segments[0]).join(segments[1]);
    let candidate = base.join(segments[2..].join("/"));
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
