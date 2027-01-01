//! Shared on-disk state and host protocol for the independently installed
//! Stella, Galaxia and Swarm Rooms programs. No dependency on the desktop.
pub mod agents;
pub mod models;
pub mod rooms;
pub mod store;
pub mod worktrees;

use astrism_runtime::{host, Reply};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{atomic::{AtomicU64, Ordering}, Arc, OnceLock, Weak};
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::sync::Mutex;

pub use models::*;
pub use store::Store;

static STATE: OnceLock<Store> = OnceLock::new();

pub fn initialize(params: &Value) -> Result<&'static Store, String> {
    let config = params["configPath"].as_str().filter(|s| !s.is_empty()).ok_or("缺少配置目录")?;
    STATE.set(Store::new(config, params["desktop"].as_bool().unwrap_or(false))?)
        .map_err(|_| "插件已经初始化")?;
    state()
}

pub fn state() -> Result<&'static Store, String> {
    STATE.get().ok_or_else(|| "插件尚未初始化".to_string())
}

pub fn arg<T: DeserializeOwned>(params: &Value, name: &str) -> Result<T, String> {
    serde_json::from_value(params[name].clone()).map_err(|e| format!("参数 {name} 无效：{e}"))
}

pub fn reply(value: impl Serialize) -> Reply {
    serde_json::to_value(value).map_err(|e| e.to_string())
}

pub fn opt_str(params: &Value, name: &str) -> Option<String> {
    params[name].as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned)
}

pub async fn service(id: &str, service: &str, params: Value) -> Reply {
    host("plugin.service", json!({"id":id,"service":service,"params":params})).await
}

pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or_default()
}

pub fn stella_id() -> String {
    static NEXT_ID: AtomicU64 = AtomicU64::new(0);
    format!("nexus-{}-{}-{}", now_ms(), std::process::id(), NEXT_ID.fetch_add(1, Ordering::Relaxed))
}

pub async fn keyed_lock(
    locks: &Mutex<HashMap<String, Weak<Mutex<()>>>>,
    key: String,
) -> Arc<Mutex<()>> {
    let mut locks = locks.lock().await;
    locks.retain(|_, lock| lock.strong_count() != 0);
    let entry = locks.entry(key).or_default();
    entry.upgrade().unwrap_or_else(|| {
        let lock = Arc::new(Mutex::new(()));
        *entry = Arc::downgrade(&lock);
        lock
    })
}

pub async fn model_info(model: Option<&str>) -> Reply {
    host("model.info", json!({"model":model})).await
}

pub async fn require_model_gateway() -> Result<(), String> {
    if model_info(None).await?["available"].as_bool() == Some(true) {
        Ok(())
    } else {
        Err("请先配置 Astrism 模型网关，或启用 Magpie".into())
    }
}

pub async fn project_context(cwd: &str, reference: Value) -> Reply {
    service("iris", "feature.context", json!({"cwd":cwd,"reference":reference})).await
}

pub fn excerpt(text:&str, limit:usize)->&str {
    match text.char_indices().nth(limit) {
        Some((end, _)) => &text[..end],
        None => text,
    }
}

/// All three packages serve the same snapshot; desktop consumers may ask for
/// just the top-level fields they use rather than transfer full transcripts.
pub fn snapshot(store: &Store, params: &Value) -> Reply {
    if let Some(fields)=params["fields"].as_array() { return store.project_fields(fields); }
    reply(store.read()?)
}
