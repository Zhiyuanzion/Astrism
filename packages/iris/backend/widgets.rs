use super::*;
use std::sync::atomic::{AtomicU64, Ordering};
static NEXT: AtomicU64 = AtomicU64::new(1);
fn path(config: &Path, sid: &str) -> Result<PathBuf, String> {
    // Keep original file names for existing session IDs, encode other IDs rather than rejecting them.
    if sid.trim().is_empty() {
        return Err("缺少组件会话".into());
    }
    let safe = sid.len() < 160
        && sid
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        && !sid.starts_with('.')
        && !sid.contains("..");
    let key = if safe {
        sid.to_owned()
    } else {
        use sha2::{Digest, Sha256};
        format!(
            "~{}",
            Sha256::digest(sid.as_bytes())
                .iter()
                .map(|v| format!("{v:02x}"))
                .collect::<String>()
        )
    };
    Ok(config
        .parent()
        .ok_or("配置路径无效")?
        .join("ui_widgets")
        .join(format!("{key}.json")))
}
fn lock(path: &Path) -> Result<fs::File, String> {
    fs::create_dir_all(path.parent().ok_or("组件存储目录无效")?).map_err(|e| e.to_string())?;
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path.with_extension("lock"))
        .map_err(|e| e.to_string())?;
    lock.lock().map_err(|e| e.to_string())?;
    Ok(lock)
}
fn read(path: &Path) -> Result<Vec<Value>, String> {
    match fs::read(path) {
        Ok(v) => serde_json::from_slice(&v).map_err(|e| e.to_string()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(vec![]),
        Err(e) => Err(e.to_string()),
    }
}
pub fn list(cfg: &Path, sid: &str) -> Reply {
    Ok(json!(read(&path(cfg, sid)?)?))
}
pub fn delete(cfg: &Path, sid: &str) -> Reply {
    let path = path(cfg, sid)?;
    let _lock = lock(&path)?;
    match fs::remove_file(path) {
        Ok(_) => Ok(Value::Null),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Value::Null),
        Err(e) => Err(e.to_string()),
    }
}
fn persist(cfg: &Path, sid: &str, p: &Value) -> Result<(), String> {
    let path = path(cfg, sid)?;
    let _lock = lock(&path)?;
    let mut entries = read(&path)?;
    entries.retain(|v| v["widget_id"] != p["widget_id"]);
    entries.push(p.clone());
    write_atomic(
        &path,
        &serde_json::to_vec(&entries).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())
}
pub async fn render(cfg: &'static Path, sid: &str, a: &Value) -> Reply {
    let tier = a["tier"]
        .as_str()
        .unwrap_or_else(|| TIER.get().map(String::as_str).unwrap_or("standard"))
        .to_ascii_lowercase();
    if !matches!(tier.as_str(), "light" | "standard" | "boost") {
        return Err(format!("不支持的 Iris 渲染档位：{tier}"));
    }
    let spec = &a["spec"];
    if !spec.is_null() && !spec.is_array() && !spec.is_object() {
        return Err("spec 必须是组件对象或数组".into());
    }
    if spec.is_null()
        && !["markup", "html"]
            .iter()
            .any(|k| a[*k].as_str().is_some_and(|v| !v.trim().is_empty()))
    {
        return Err("需要 spec、markup 或 html".into());
    }
    let ms = now_ms();
    let id = a["widget_id"]
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| format!("iris-{ms}-{}", NEXT.fetch_add(1, Ordering::Relaxed)));
    let p = json!({"session_id":sid,"widget_id":id,"tier":tier,"title":a["title"],"spec":spec,"markup":a["markup"],"html":a["html"],"timestamp_ms":ms});
    if !sid.is_empty() {
        let data = p.clone();
        let sid = sid.to_string();
        tokio::task::spawn_blocking(move || persist(cfg, &sid, &data))
            .await
            .map_err(|e| e.to_string())??
    }
    host("emit", json!({"event":"hub-ui-render","payload":p})).await?;
    Ok(json!({"ok":true,"widget_id":id,"tier":tier,"session_id":sid}))
}
