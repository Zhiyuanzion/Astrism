mod models;
use crate::models::AppState;
use futures_util::StreamExt;
use models::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter};
use tokio_tungstenite::{connect_async, tungstenite::Message};

const MAX_HISTORY_ITEMS: usize = 500;
static HISTORY_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

fn history_lock() -> &'static Mutex<()> {
    HISTORY_LOCK.get_or_init(|| Mutex::new(()))
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn history_path(state: &AppState) -> PathBuf {
    state.config_path.with_file_name("aria2_history.json")
}

fn extract_first_uri(obj: &serde_json::Map<String, Value>) -> Option<String> {
    obj.get("files")
        .and_then(|f| f.as_array())
        .and_then(|arr| arr.first())
        .and_then(|f| f.get("uris"))
        .and_then(|u| u.as_array())
        .and_then(|a| a.first())
        .and_then(|u| u.get("uri"))
        .and_then(|s| s.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
}

pub fn build_rpc_params(secret: &str, params: Vec<Value>) -> Vec<Value> {
    let trimmed = secret.trim();
    let clean = trimmed.strip_prefix("token:").unwrap_or(trimmed).trim();
    if clean.is_empty() {
        return params;
    }
    let mut full = Vec::with_capacity(params.len() + 1);
    full.push(Value::String(format!("token:{clean}")));
    full.extend(params);
    full
}

fn parse_u64(v: Option<&Value>) -> u64 {
    match v {
        Some(Value::Number(n)) => n.as_u64().unwrap_or(0),
        Some(Value::String(s)) => s.trim().parse::<u64>().unwrap_or(0),
        _ => 0,
    }
}

fn derive_task_name(obj: &serde_json::Map<String, Value>, gid: &str) -> String {
    if let Some(bt_name) = obj
        .get("bittorrent")
        .and_then(|b| b.get("info"))
        .and_then(|i| i.get("name"))
        .and_then(|n| n.as_str())
    {
        if !bt_name.trim().is_empty() {
            return bt_name.to_string();
        }
    }

    if let Some(files) = obj.get("files").and_then(|f| f.as_array()) {
        if let Some(first) = files.first().and_then(|f| f.as_object()) {
            if let Some(path) = first.get("path").and_then(|p| p.as_str()) {
                let trimmed = path.trim();
                if !trimmed.is_empty() {
                    if let Some(base) = trimmed.rsplit(['/', '\\']).next() {
                        if !base.is_empty() {
                            return base.to_string();
                        }
                    }
                    return trimmed.to_string();
                }
            }
            if let Some(uri) = first
                .get("uris")
                .and_then(|u| u.as_array())
                .and_then(|a| a.first())
                .and_then(|u| u.get("uri"))
                .and_then(|s| s.as_str())
            {
                let without_query = uri.split('?').next().unwrap_or(uri);
                if let Some(seg) = without_query.rsplit('/').next() {
                    if !seg.is_empty() {
                        return seg.to_string();
                    }
                }
                return uri.to_string();
            }
        }
    }

    format!("Task {gid}")
}

fn parse_task(v: &Value) -> Option<Aria2Task> {
    let obj = v.as_object()?;
    let gid = obj.get("gid")?.as_str()?.to_string();
    let status = obj
        .get("status")
        .and_then(|s| s.as_str())
        .unwrap_or("unknown")
        .to_string();
    let total_length = parse_u64(obj.get("totalLength"));
    let completed_length = parse_u64(obj.get("completedLength"));
    let download_speed = parse_u64(obj.get("downloadSpeed"));
    let upload_speed = parse_u64(obj.get("uploadSpeed"));
    let connections = parse_u64(obj.get("connections"));
    let progress_pct = if total_length > 0 {
        ((completed_length as f64 / total_length as f64) * 100.0).clamp(0.0, 100.0)
    } else if status == "complete" {
        100.0
    } else {
        0.0
    };
    let error_message = obj
        .get("errorMessage")
        .and_then(|e| e.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);

    let file_path = obj
        .get("files")
        .and_then(|f| f.as_array())
        .and_then(|arr| arr.first())
        .and_then(|f| f.get("path"))
        .and_then(|p| p.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);
    let dir = obj
        .get("dir")
        .and_then(|d| d.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);
    let uri = extract_first_uri(obj);
    let num_files = obj
        .get("files")
        .and_then(|f| f.as_array())
        .map(|a| a.len())
        .unwrap_or(0);

    Some(Aria2Task {
        name: derive_task_name(obj, &gid),
        gid,
        status,
        uri,
        file_path,
        dir,
        total_length,
        completed_length,
        download_speed,
        upload_speed,
        connections,
        num_files,
        progress_pct,
        error_message,
    })
}

fn parse_task_list(v: Option<&Value>) -> Vec<Aria2Task> {
    v.and_then(|val| val.as_array())
        .map(|arr| arr.iter().filter_map(parse_task).collect())
        .unwrap_or_default()
}

pub fn parse_global_stat(v: &Value) -> Aria2GlobalStat {
    let Some(obj) = v.as_object() else {
        return Aria2GlobalStat::default();
    };
    Aria2GlobalStat {
        download_speed: parse_u64(obj.get("downloadSpeed")),
        upload_speed: parse_u64(obj.get("uploadSpeed")),
        num_active: parse_u64(obj.get("numActive")),
        num_waiting: parse_u64(obj.get("numWaiting")),
        num_stopped: parse_u64(obj.get("numStopped")),
    }
}

fn unwrap_multicall_entry(entry: Option<&Value>) -> Result<&Value, String> {
    let val = entry.ok_or_else(|| "aria2 multicall 返回条目缺失".to_string())?;
    if let Some(arr) = val.as_array() {
        arr.first()
            .ok_or_else(|| "aria2 multicall 返回空数组".to_string())
    } else if let Some(err_obj) = val.as_object() {
        let msg = err_obj
            .get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("未知 RPC 错误");
        Err(format!("aria2 RPC 错误: {msg}"))
    } else {
        Err("aria2 multicall 响应格式异常".to_string())
    }
}

pub fn parse_overview_multicall(result: &Value) -> Result<Aria2Overview, String> {
    let arr = result
        .as_array()
        .ok_or_else(|| "aria2 system.multicall 未返回数组".to_string())?;
    let stat_val = unwrap_multicall_entry(arr.first())?;
    let active_val = unwrap_multicall_entry(arr.get(1))?;
    let waiting_val = unwrap_multicall_entry(arr.get(2))?;
    let stopped_val = unwrap_multicall_entry(arr.get(3))?;

    Ok(Aria2Overview {
        stat: parse_global_stat(stat_val),
        active: parse_task_list(Some(active_val)),
        waiting: parse_task_list(Some(waiting_val)),
        stopped: parse_task_list(Some(stopped_val)),
    })
}

fn rpc_error(msg: &str, secret: &str) -> String {
    let trimmed = secret.trim();
    super::service_message(msg, trimmed.strip_prefix("token:").unwrap_or(trimmed))
}

async fn send_jsonrpc(
    client: &reqwest::Client,
    rpc_url: &str,
    method: &str,
    params: Value,
    secret: &str,
) -> Result<Value, String> {
    let clean_url = rpc_url.trim();
    if clean_url.is_empty() {
        return Err("aria2 RPC 地址不能为空".to_string());
    }
    let body = json!({
        "jsonrpc": "2.0",
        "id": "hub-panel",
        "method": method,
        "params": params
    });
    let resp = client
        .post(clean_url)
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("aria2 连接失败: {e}"))?;
    let status = resp.status();
    if !status.is_success() {
        return Err(format!("aria2 HTTP {status}"));
    }
    let payload: Value = resp
        .json()
        .await
        .map_err(|e| format!("aria2 响应解析失败: {e}"))?;
    if let Some(err) = payload.get("error") {
        let msg = err
            .get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("RPC 调用失败");
        if msg.eq_ignore_ascii_case("Unauthorized") {
            return Err("aria2 认证失败 (Unauthorized)：请点击「配置 Key / 地址」核对 rpc-secret，若本机 aria2 未设密码请留空".to_string());
        }
        return Err(format!("aria2 错误: {}", rpc_error(msg, secret)));
    }
    Ok(payload.get("result").cloned().unwrap_or(Value::Null))
}

pub async fn fetch_global_stat(
    client: &reqwest::Client,
    rpc_url: &str,
    secret: &str,
) -> Result<Aria2GlobalStat, String> {
    let params = Value::Array(build_rpc_params(secret, vec![]));
    let res = send_jsonrpc(client, rpc_url, "aria2.getGlobalStat", params, secret).await?;
    Ok(parse_global_stat(&res))
}

pub async fn pause_all_aria2(
    client: &reqwest::Client,
    rpc_url: &str,
    secret: &str,
) -> Result<String, String> {
    let params = Value::Array(build_rpc_params(secret, vec![]));
    let res = send_jsonrpc(client, rpc_url, "aria2.pauseAll", params, secret).await?;
    Ok(res.as_str().unwrap_or("OK").to_string())
}

pub async fn unpause_all_aria2(
    client: &reqwest::Client,
    rpc_url: &str,
    secret: &str,
) -> Result<String, String> {
    let params = Value::Array(build_rpc_params(secret, vec![]));
    let res = send_jsonrpc(client, rpc_url, "aria2.unpauseAll", params, secret).await?;
    Ok(res.as_str().unwrap_or("OK").to_string())
}

pub async fn purge_download_result_aria2(
    client: &reqwest::Client,
    rpc_url: &str,
    secret: &str,
) -> Result<String, String> {
    let params = Value::Array(build_rpc_params(secret, vec![]));
    let res = send_jsonrpc(client, rpc_url, "aria2.purgeDownloadResult", params, secret).await?;
    Ok(res.as_str().unwrap_or("OK").to_string())
}

fn load_history_unlocked(path: &Path) -> Vec<Aria2HistoryItem> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str::<Vec<Aria2HistoryItem>>(&raw).ok())
        .unwrap_or_default()
}

fn save_history_unlocked(path: &Path, items: &[Aria2HistoryItem]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let body = serde_json::to_string_pretty(items)
        .map_err(|e| format!("序列化下载历史失败: {e}"))?;
    let tmp = path.with_extension("json.tmp");
    if std::fs::write(&tmp, &body).is_ok() && std::fs::rename(&tmp, path).is_ok() {
        return Ok(());
    }
    let _ = std::fs::remove_file(&tmp);
    std::fs::write(path, body).map_err(|e| format!("写入下载历史失败: {e}"))
}

pub fn sync_history_from_tasks(path: &Path, tasks: &[Aria2Task]) -> Result<(), String> {
    let stopped_like: Vec<&Aria2Task> = tasks
        .iter()
        .filter(|t| matches!(t.status.as_str(), "complete" | "error" | "removed"))
        .collect();
    if stopped_like.is_empty() {
        return Ok(());
    }
    let _guard = history_lock().lock().unwrap_or_else(|e| e.into_inner());
    let mut items = load_history_unlocked(path);
    let mut changed = false;
    let now = now_ms();

    for task in stopped_like {
        if let Some(existing) = items.iter_mut().find(|h| h.gid == task.gid) {
            let mut item_changed = false;
            if existing.status != task.status {
                existing.status = task.status.clone();
                existing.recorded_at = now;
                item_changed = true;
            }
            if existing.name != task.name && !task.name.trim().is_empty() {
                existing.name = task.name.clone();
                item_changed = true;
            }
            if task.uri.is_some() && existing.uri != task.uri {
                existing.uri = task.uri.clone();
                item_changed = true;
            }
            if task.dir.is_some() && existing.dir != task.dir {
                existing.dir = task.dir.clone();
                item_changed = true;
            }
            if task.file_path.is_some() && existing.file_path != task.file_path {
                existing.file_path = task.file_path.clone();
                item_changed = true;
            }
            if task.total_length > 0 && existing.total_length != task.total_length {
                existing.total_length = task.total_length;
                item_changed = true;
            }
            if existing.completed_length != task.completed_length {
                existing.completed_length = task.completed_length;
                item_changed = true;
            }
            if existing.error_message != task.error_message {
                existing.error_message = task.error_message.clone();
                item_changed = true;
            }
            if existing.recorded_at == 0 {
                existing.recorded_at = now;
                item_changed = true;
            }
            if item_changed {
                changed = true;
            }
        } else {
            items.push(Aria2HistoryItem {
                gid: task.gid.clone(),
                name: task.name.clone(),
                uri: task.uri.clone(),
                dir: task.dir.clone(),
                file_path: task.file_path.clone(),
                total_length: task.total_length,
                completed_length: task.completed_length,
                status: task.status.clone(),
                error_message: task.error_message.clone(),
                recorded_at: now,
                file_exists: false,
            });
            changed = true;
        }
    }

    if changed {
        items.sort_by(|a, b| b.recorded_at.cmp(&a.recorded_at));
        if items.len() > MAX_HISTORY_ITEMS {
            items.truncate(MAX_HISTORY_ITEMS);
        }
        save_history_unlocked(path, &items)?;
    }
    Ok(())
}

pub fn list_history(path: &Path) -> Vec<Aria2HistoryItem> {
    let _guard = history_lock().lock().unwrap_or_else(|e| e.into_inner());
    let mut items = load_history_unlocked(path);
    items.sort_by(|a, b| b.recorded_at.cmp(&a.recorded_at));
    for item in &mut items {
        item.file_exists = item
            .file_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .is_some_and(|p| Path::new(p).exists());
    }
    items
}

pub fn delete_history_item(path: &Path, gid: &str) -> Result<bool, String> {
    let clean = gid.trim();
    if clean.is_empty() {
        return Err("历史记录 GID 不能为空".to_string());
    }
    let _guard = history_lock().lock().unwrap_or_else(|e| e.into_inner());
    let mut items = load_history_unlocked(path);
    let before = items.len();
    items.retain(|item| item.gid != clean);
    let removed = items.len() != before;
    if removed {
        save_history_unlocked(path, &items)?;
    }
    Ok(removed)
}

pub fn clear_history_items(path: &Path, status: Option<&str>) -> Result<usize, String> {
    let _guard = history_lock().lock().unwrap_or_else(|e| e.into_inner());
    let mut items = load_history_unlocked(path);
    let before = items.len();
    match status.map(str::trim).filter(|s| !s.is_empty()) {
        Some("failed") => items.retain(|item| item.status == "complete"),
        Some(target) => items.retain(|item| item.status != target),
        None => items.clear(),
    }
    let removed = before.saturating_sub(items.len());
    if removed > 0 {
        save_history_unlocked(path, &items)?;
    }
    Ok(removed)
}

#[cfg(target_os = "windows")]
fn pick_directory_sync(initial_dir: Option<String>) -> Result<Option<String>, String> {
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER,
        COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
    };
    use windows::Win32::UI::Shell::{
        FileOpenDialog, IFileOpenDialog, IShellItem, SHCreateItemFromParsingName,
        FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR, FOS_PICKFOLDERS, SIGDN_FILESYSPATH,
    };

    unsafe {
        let hr_init = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let should_uninit = hr_init.is_ok();
        let res = (|| -> Result<Option<String>, String> {
            let dialog: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)
                    .map_err(|e| format!("无法打开文件夹选择器: {e}"))?;
            let opts = dialog
                .GetOptions()
                .map_err(|e| format!("读取选择器选项失败: {e}"))?;
            dialog
                .SetOptions(opts | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR)
                .map_err(|e| format!("配置选择器选项失败: {e}"))?;
            dialog
                .SetTitle(&HSTRING::from("选择 aria2 下载保存目录"))
                .ok();
            if let Some(dir) = initial_dir
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                let norm = dir.replace('/', "\\");
                if Path::new(&norm).is_dir() {
                    let wide = HSTRING::from(norm);
                    if let Ok(folder) =
                        SHCreateItemFromParsingName::<PCWSTR, _, IShellItem>(PCWSTR(wide.as_ptr()), None)
                    {
                        let _ = dialog.SetFolder(&folder);
                    }
                }
            }
            if let Err(err) = dialog.Show(None) {
                // HRESULT_FROM_WIN32(ERROR_CANCELLED) == 0x800704C7
                if err.code().0 as u32 == 0x800704C7 {
                    return Ok(None);
                }
                return Err(format!("文件夹选择失败: {err}"));
            }
            let item = dialog
                .GetResult()
                .map_err(|e| format!("获取所选目录失败: {e}"))?;
            let raw_ptr = item
                .GetDisplayName(SIGDN_FILESYSPATH)
                .map_err(|e| format!("读取目录路径失败: {e}"))?;
            let path_str = raw_ptr
                .to_string()
                .map_err(|e| format!("目录路径解码失败: {e}"))?;
            CoTaskMemFree(Some(raw_ptr.0 as _));
            Ok(Some(path_str))
        })();
        if should_uninit {
            CoUninitialize();
        }
        res
    }
}

#[cfg(not(target_os = "windows"))]
fn pick_directory_sync(_initial_dir: Option<String>) -> Result<Option<String>, String> {
    Err("当前平台暂不支持原生目录选择".to_string())
}

pub async fn aria2_get_overview(
    state: &AppState,
    rpc_url: String,
    secret: String,
) -> Result<Aria2Overview, String> {
    let calls = json!([
        [
            {
                "methodName": "aria2.getGlobalStat",
                "params": build_rpc_params(&secret, vec![])
            },
            {
                "methodName": "aria2.tellActive",
                "params": build_rpc_params(&secret, vec![])
            },
            {
                "methodName": "aria2.tellWaiting",
                "params": build_rpc_params(&secret, vec![json!(0), json!(200)])
            },
            {
                "methodName": "aria2.tellStopped",
                "params": build_rpc_params(&secret, vec![json!(-1), json!(200)])
            }
        ]
    ]);
    let result = send_jsonrpc(&state.http, &rpc_url, "system.multicall", calls, &secret).await?;
    let overview =
        parse_overview_multicall(&result).map_err(|message| rpc_error(&message, &secret))?;
    let _ = sync_history_from_tasks(&history_path(state), &overview.stopped);
    Ok(overview)
}

#[derive(Default)]
pub struct Aria2AddOptions {
    pub dir: Option<String>,
    pub split: Option<u32>,
    pub out: Option<String>,
    pub max_download_limit: Option<String>,
    pub headers: Option<Vec<String>>,
    pub pause: Option<bool>,
}

pub async fn aria2_add_uri(
    state: &AppState,
    rpc_url: String,
    secret: String,
    uri: String,
    options: Aria2AddOptions,
) -> Result<String, String> {
    let trimmed = uri.trim();
    if trimmed.is_empty() {
        return Err("下载链接不能为空".to_string());
    }
    let mut opts = serde_json::Map::new();
    if let Some(d) = options
        .dir
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        opts.insert("dir".to_string(), Value::String(d.to_string()));
    }
    if let Some(sp) = options.split.filter(|&n| n > 0) {
        let clamped = sp.min(64).to_string();
        opts.insert("split".to_string(), Value::String(clamped.clone()));
        opts.insert(
            "max-connection-per-server".to_string(),
            Value::String(clamped),
        );
    }
    if let Some(out) = options
        .out
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        opts.insert("out".to_string(), Value::String(out.to_string()));
    }
    if let Some(limit) = options
        .max_download_limit
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        opts.insert(
            "max-download-limit".to_string(),
            Value::String(limit.to_string()),
        );
    }
    if let Some(headers) = options.headers {
        let clean: Vec<Value> = headers
            .into_iter()
            .map(|h| h.trim().to_string())
            .filter(|h| !h.is_empty())
            .map(Value::String)
            .collect();
        if !clean.is_empty() {
            opts.insert("header".to_string(), Value::Array(clean));
        }
    }
    if options.pause == Some(true) {
        opts.insert("pause".to_string(), Value::String("true".to_string()));
    }
    let mut args = vec![json!([trimmed])];
    if !opts.is_empty() {
        args.push(Value::Object(opts));
    }
    let params = Value::Array(build_rpc_params(&secret, args));
    let result = send_jsonrpc(&state.http, &rpc_url, "aria2.addUri", params, &secret).await?;
    result
        .as_str()
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| "aria2 未返回下载任务 ID".to_string())
}

pub async fn aria2_set_global_options(
    state: &AppState,
    rpc_url: String,
    secret: String,
    dir: Option<String>,
    split: Option<u32>,
) -> Result<String, String> {
    let mut opts = serde_json::Map::new();
    if let Some(d) = dir.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        opts.insert("dir".to_string(), Value::String(d.to_string()));
    }
    if let Some(sp) = split.filter(|&n| n > 0) {
        let clamped = sp.min(64).to_string();
        opts.insert("split".to_string(), Value::String(clamped.clone()));
        opts.insert(
            "max-connection-per-server".to_string(),
            Value::String(clamped),
        );
    }
    if opts.is_empty() {
        return Ok("OK".to_string());
    }
    let params = Value::Array(build_rpc_params(&secret, vec![Value::Object(opts)]));
    let result = send_jsonrpc(
        &state.http,
        &rpc_url,
        "aria2.changeGlobalOption",
        params,
        &secret,
    )
    .await?;
    Ok(result.as_str().unwrap_or("OK").to_string())
}

pub fn aria2_open_file(path: String) -> Result<(), String> {
    let clean = path.trim();
    if clean.is_empty() {
        return Err("文件路径为空".to_string());
    }
    let p = std::path::Path::new(clean);
    if !p.exists() {
        return Err(format!("文件不存在或已被移动: {clean}"));
    }
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", clean])
            .spawn()
            .map_err(|e| format!("打开文件失败: {e}"))?;
        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        Err("当前平台暂不支持打开本地文件".to_string())
    }
}

pub fn aria2_reveal_in_folder(path: String) -> Result<(), String> {
    let clean = path.trim();
    if clean.is_empty() {
        return Err("路径为空".to_string());
    }
    let p = std::path::Path::new(clean);
    #[cfg(target_os = "windows")]
    {
        let normalized = clean.replace('/', "\\");
        if p.is_file() {
            std::process::Command::new("explorer.exe")
                .arg(format!("/select,{normalized}"))
                .spawn()
                .map_err(|e| format!("打开资源管理器失败: {e}"))?;
            return Ok(());
        }
        let target_dir = if p.is_dir() {
            normalized
        } else if let Some(parent) = p.parent().filter(|par| par.exists()) {
            parent.to_string_lossy().replace('/', "\\")
        } else {
            return Err(format!("目录或文件不存在: {clean}"));
        };
        std::process::Command::new("explorer.exe")
            .arg(target_dir)
            .spawn()
            .map_err(|e| format!("打开目录失败: {e}"))?;
        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = p;
        Err("当前平台暂不支持定位文件夹".to_string())
    }
}

pub async fn aria2_control(
    state: &AppState,
    rpc_url: String,
    secret: String,
    action: String,
    gid: String,
) -> Result<String, String> {
    let method = match action.as_str() {
        "pause" => "aria2.pause",
        "unpause" => "aria2.unpause",
        "remove" => "aria2.remove",
        "removeDownloadResult" => "aria2.removeDownloadResult",
        "pauseAll" => {
            return pause_all_aria2(&state.http, &rpc_url, &secret).await;
        }
        other => return Err(format!("不支持的 aria2 操作: {other}")),
    };
    if gid.trim().is_empty() {
        return Err("任务 GID 不能为空".to_string());
    }
    let params = Value::Array(build_rpc_params(&secret, vec![Value::String(gid)]));
    let result = send_jsonrpc(&state.http, &rpc_url, method, params, &secret).await?;
    Ok(result.as_str().unwrap_or("OK").to_string())
}

pub fn build_aria2_ws_url(rpc_url: &str) -> Result<String, String> {
    let clean = rpc_url.trim();
    if clean.is_empty() {
        return Err("aria2 RPC 地址不能为空".to_string());
    }
    let mut parsed = url::Url::parse(clean).map_err(|e| format!("aria2 URL 无效: {e}"))?;
    let ws_scheme = match parsed.scheme() {
        "https" | "wss" => "wss",
        "http" | "ws" => "ws",
        other => return Err(format!("不支持的 aria2 协议: {other}")),
    };
    parsed
        .set_scheme(ws_scheme)
        .map_err(|_| "无法转换为 WebSocket 协议".to_string())?;
    Ok(parsed.to_string())
}

fn format_speed(bytes_per_sec: u64) -> String {
    if bytes_per_sec >= 1024 * 1024 {
        format!("{:.1} MB/s", bytes_per_sec as f64 / (1024.0 * 1024.0))
    } else if bytes_per_sec >= 1024 {
        format!("{:.1} KB/s", bytes_per_sec as f64 / 1024.0)
    } else {
        format!("{bytes_per_sec} B/s")
    }
}

async fn watch(app: &AppHandle, rpc_url: &str) {
    let Ok(ws_url) = build_aria2_ws_url(rpc_url) else {
        return;
    };
    loop {
        if let Ok(Ok((mut stream, _))) =
            tokio::time::timeout(Duration::from_secs(3), connect_async(&ws_url)).await
        {
            while let Some(Ok(msg)) = stream.next().await {
                if matches!(msg, Message::Close(_)) {
                    break;
                }
                if !msg.is_text() && !msg.is_binary() {
                    continue;
                }
                if let Ok(event) = serde_json::from_slice::<Value>(&msg.into_data()) {
                    if let Some(method) = event["method"]
                        .as_str()
                        .filter(|m| m.starts_with("aria2.on"))
                    {
                        let gid = event["params"][0]["gid"].as_str().unwrap_or("");
                        let _ = app.emit("aria2-event", json!({"method":method,"gid":gid}));
                    }
                }
            }
        }
        tokio::time::sleep(Duration::from_secs(3)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::{build_aria2_ws_url, build_rpc_params, parse_overview_multicall};
    use serde_json::json;

    #[test]
    fn converts_aria2_rpc_url_to_websocket() {
        assert_eq!(
            build_aria2_ws_url("http://127.0.0.1:6800/jsonrpc").unwrap(),
            "ws://127.0.0.1:6800/jsonrpc"
        );
        assert_eq!(
            build_aria2_ws_url("https://dl.example.com:6800/jsonrpc").unwrap(),
            "wss://dl.example.com:6800/jsonrpc"
        );
    }

    #[test]
    fn injects_token_only_when_secret_present() {
        assert_eq!(
            build_rpc_params("", vec![json!("gid1")]),
            vec![json!("gid1")]
        );
        assert_eq!(
            build_rpc_params("my-secret", vec![json!("gid1")]),
            vec![json!("token:my-secret"), json!("gid1")]
        );
        assert_eq!(
            build_rpc_params("token:my-secret", vec![json!("gid1")]),
            vec![json!("token:my-secret"), json!("gid1")]
        );
    }

    #[test]
    fn parses_multicall_overview() {
        let raw = json!([
            [{ "downloadSpeed": "2048000", "uploadSpeed": "1024", "numActive": "1", "numWaiting": "0", "numStopped": "1" }],
            [[{
                "gid": "a1",
                "status": "active",
                "totalLength": "1000",
                "completedLength": "250",
                "downloadSpeed": "2048000",
                "uploadSpeed": "0",
                "connections": "8",
                "files": [{ "path": "D:/Downloads/ubuntu.iso" }]
            }]],
            [[]],
            [[{
                "gid": "s1",
                "status": "complete",
                "totalLength": "500",
                "completedLength": "500",
                "downloadSpeed": "0",
                "uploadSpeed": "0",
                "connections": "0",
                "files": [{ "uris": [{ "uri": "https://example.com/archive.tar.gz?token=1" }] }]
            }]]
        ]);
        let overview = parse_overview_multicall(&raw).unwrap();
        assert_eq!(overview.stat.download_speed, 2048000);
        assert_eq!(overview.active.len(), 1);
        assert_eq!(overview.active[0].name, "ubuntu.iso");
        assert_eq!(overview.active[0].progress_pct, 25.0);
        assert_eq!(overview.stopped.len(), 1);
        assert_eq!(overview.stopped[0].name, "archive.tar.gz");
        assert_eq!(
            overview.stopped[0].uri.as_deref(),
            Some("https://example.com/archive.tar.gz?token=1")
        );
    }

    #[test]
    fn syncs_lists_deletes_and_clears_history() {
        use super::{
            clear_history_items, delete_history_item, list_history, sync_history_from_tasks,
            Aria2Task,
        };
        let tmp = std::env::temp_dir().join(format!(
            "hub-panel-aria2-history-test-{}.json",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&tmp);

        let tasks = vec![
            Aria2Task {
                gid: "g1".into(),
                status: "complete".into(),
                name: "ok.zip".into(),
                uri: Some("https://example.com/ok.zip".into()),
                file_path: Some(tmp.to_string_lossy().into_owned()),
                dir: Some("D:/Downloads".into()),
                total_length: 1024,
                completed_length: 1024,
                download_speed: 0,
                upload_speed: 0,
                connections: 0,
                num_files: 1,
                progress_pct: 100.0,
                error_message: None,
            },
            Aria2Task {
                gid: "g2".into(),
                status: "error".into(),
                name: "fail.bin".into(),
                uri: Some("https://example.com/fail.bin".into()),
                file_path: None,
                dir: Some("D:/Downloads".into()),
                total_length: 2048,
                completed_length: 512,
                download_speed: 0,
                upload_speed: 0,
                connections: 0,
                num_files: 1,
                progress_pct: 25.0,
                error_message: Some("HTTP 404".into()),
            },
        ];
        sync_history_from_tasks(&tmp, &tasks).unwrap();
        let list = list_history(&tmp);
        assert_eq!(list.len(), 2);
        assert!(list.iter().find(|i| i.gid == "g1").unwrap().file_exists);

        // Clearing only failed items keeps complete items.
        let cleared_failed = clear_history_items(&tmp, Some("failed")).unwrap();
        assert_eq!(cleared_failed, 1);
        let after_failed = list_history(&tmp);
        assert_eq!(after_failed.len(), 1);
        assert_eq!(after_failed[0].gid, "g1");

        // Deleting by gid removes the remaining entry.
        assert!(delete_history_item(&tmp, "g1").unwrap());
        assert!(list_history(&tmp).is_empty());

        let _ = std::fs::remove_file(&tmp);
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub aria2_rpc_url: String,
    pub aria2_secret: String,
    pub aria2_download_dir: String,
    pub aria2_split: u32,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            aria2_rpc_url: "http://127.0.0.1:6800/jsonrpc".into(),
            aria2_secret: String::new(),
            aria2_download_dir: String::new(),
            aria2_split: 16,
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Patch {
    url: Option<String>,
    secret: Option<String>,
    dir: Option<String>,
    split: Option<u32>,
}
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Download {
    uri: String,
    dir: Option<String>,
    split: Option<u32>,
    out: Option<String>,
    max_download_limit: Option<String>,
    headers: Option<Vec<String>>,
    pause: Option<bool>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Control {
    action: String,
    #[serde(default)]
    gid: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    path: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HistoryDelete {
    gid: String,
}
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct HistoryClear {
    status: Option<String>,
}
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct PickDir {
    initial_dir: Option<String>,
}

fn apply(cfg: &mut Config, patch: Patch) -> Result<(), String> {
    if let Some(url) = patch.url {
        let url = url.trim();
        super::validate_endpoint(url)?;
        if url != cfg.aria2_rpc_url {
            cfg.aria2_secret.clear();
        }
        cfg.aria2_rpc_url = url.to_owned();
    }
    if let Some(secret) = patch.secret {
        cfg.aria2_secret = secret;
    }
    if let Some(dir) = patch.dir {
        cfg.aria2_download_dir = dir.trim().to_string();
    }
    if let Some(split) = patch.split {
        if !(1..=64).contains(&split) {
            return Err("下载分片数应在 1 到 64 之间".into());
        }
        cfg.aria2_split = split;
    }
    Ok(())
}

pub(super) const PLUGIN: super::Plugin = super::Plugin {
    id: "aria2",
    commands: &[
        "overview",
        "test",
        "addUri",
        "options",
        "control",
        "pauseAll",
        "unpauseAll",
        "purgeDownloadResult",
        "open",
        "reveal",
        "history",
        "deleteHistory",
        "clearHistory",
        "pickDir",
    ],
    menu: &[("pauseAll", "暂停全部 aria2 任务")],
    settings: |all| {
        let cfg = &all.aria2;
        json!({"url":cfg.aria2_rpc_url,"hasSecret":!cfg.aria2_secret.is_empty(),"dir":cfg.aria2_download_dir,"split":cfg.aria2_split})
    },
    configure: |all, patch| apply(&mut all.aria2, super::decode(patch)?),
    invoke: |state, all, command, input| {
        Box::pin(async move {
            let mut cfg = all.aria2.clone();
            if command == "test" {
                apply(&mut cfg, super::decode(input.clone())?)?;
            }
            let url = cfg.aria2_rpc_url;
            let secret = cfg.aria2_secret;
            Ok(match command {
                "test" | "overview" => json!(aria2_get_overview(state, url, secret).await?),
                "addUri" => {
                    let req: Download = super::decode(input)?;
                    json!(
                        aria2_add_uri(
                            state,
                            url,
                            secret,
                            req.uri,
                            Aria2AddOptions {
                                dir: req.dir.or(Some(cfg.aria2_download_dir)),
                                split: req.split.or(Some(cfg.aria2_split)),
                                out: req.out,
                                max_download_limit: req.max_download_limit,
                                headers: req.headers,
                                pause: req.pause,
                            }
                        )
                        .await?
                    )
                }
                "options" => json!(
                    aria2_set_global_options(
                        state,
                        url,
                        secret,
                        Some(cfg.aria2_download_dir),
                        Some(cfg.aria2_split)
                    )
                    .await?
                ),
                "pauseAll" => json!(pause_all_aria2(&state.http, &url, &secret).await?),
                "unpauseAll" => json!(unpause_all_aria2(&state.http, &url, &secret).await?),
                "purgeDownloadResult" => {
                    json!(purge_download_result_aria2(&state.http, &url, &secret).await?)
                }
                "control" => {
                    let req: Control = super::decode(input)?;
                    json!(aria2_control(state, url, secret, req.action, req.gid).await?)
                }
                "open" | "reveal" => {
                    let req: File = super::decode(input)?;
                    if command == "open" {
                        aria2_open_file(req.path)?;
                    } else {
                        aria2_reveal_in_folder(req.path)?;
                    }
                    Value::Null
                }
                "history" => json!(list_history(&history_path(state))),
                "deleteHistory" => {
                    let req: HistoryDelete = super::decode(input)?;
                    json!(delete_history_item(&history_path(state), &req.gid)?)
                }
                "clearHistory" => {
                    let req: HistoryClear = super::decode(input)?;
                    json!(clear_history_items(
                        &history_path(state),
                        req.status.as_deref()
                    )?)
                }
                "pickDir" => {
                    let req: PickDir = super::decode(input)?;
                    let initial = req.initial_dir.or_else(|| {
                        (!cfg.aria2_download_dir.trim().is_empty())
                            .then_some(cfg.aria2_download_dir)
                    });
                    let picked =
                        tokio::task::spawn_blocking(move || pick_directory_sync(initial))
                            .await
                            .map_err(|e| format!("目录选择任务异常: {e}"))??;
                    json!(picked)
                }
                _ => return Err("无效的下载命令".into()),
            })
        })
    },
    background: |app, all| {
        Box::pin(async move {
            use tauri::Manager;
            let cfg = all.aria2;
            let status = async {
                let state = app.state::<AppState>();
                loop {
                    let tip =
                        match fetch_global_stat(&state.http, &cfg.aria2_rpc_url, &cfg.aria2_secret)
                            .await
                        {
                            Ok(stat) => format!(
                                "aria2: ↓{} | 活跃 {}",
                                format_speed(stat.download_speed),
                                stat.num_active
                            ),
                            Err(_) => "aria2: 离线".to_string(),
                        };
                    super::tooltip(&app, "aria2", Some(tip));
                    tokio::time::sleep(Duration::from_secs(5)).await;
                }
            };
            tokio::join!(status, watch(&app, &cfg.aria2_rpc_url));
        })
    },
};
