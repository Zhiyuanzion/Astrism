use astrism_runtime::Reply;
use notify::{
    event::{ModifyKind, RenameMode},
    Event, EventKind, RecursiveMode, Watcher,
};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        LazyLock, Mutex,
    },
    time::Duration,
};
use tokio::sync::{mpsc, oneshot};
fn relative(root: &Path, path: &Path) -> Option<String> {
    let rel = path.strip_prefix(root).ok()?;
    let mut parts = Vec::new();
    for component in rel.components() {
        let std::path::Component::Normal(part) = component else {
            return None;
        };
        let name = part.to_str()?;
        if name.starts_with('.')
            || name.ends_with('~')
            || matches!(
                name.to_ascii_lowercase().as_str(),
                "node_modules"
                    | "target"
                    | "dist"
                    | "build"
                    | "__pycache__"
                    | "vendor"
                    | "coverage"
            )
        {
            return None;
        }
        parts.push(name);
    }
    let rel = parts.join("/");
    if rel.is_empty() || rel.ends_with(".tmp") || rel.ends_with(".swp") {
        return None;
    }
    Some(rel)
}

#[derive(Default)]
struct Changes(Vec<Value>);
impl Changes {
    fn record(&mut self, root: &Path, event: Event) -> bool {
        let kind = match event.kind {
            EventKind::Create(_) | EventKind::Modify(ModifyKind::Name(RenameMode::To)) => "add",
            EventKind::Remove(_) | EventKind::Modify(ModifyKind::Name(RenameMode::From)) => {
                "delete"
            }
            EventKind::Modify(ModifyKind::Metadata(_)) => return false,
            EventKind::Modify(_) => "update",
            _ => return false,
        };
        let mut dirty = false;
        for (idx, path) in event.paths.iter().enumerate() {
            let Some(rel) = relative(root, path) else {
                continue;
            };
            let mut op = if matches!(
                event.kind,
                EventKind::Modify(ModifyKind::Name(RenameMode::Both))
            ) {
                if idx == 0 {
                    "delete"
                } else {
                    "add"
                }
            } else {
                kind
            };
            if op != "delete" && !path.is_file() {
                continue;
            }
            if let Some(index) = self.0.iter().position(|f| {
                f["path"].as_str().is_some_and(|p| {
                    if cfg!(windows) {
                        p.eq_ignore_ascii_case(&rel)
                    } else {
                        p == rel
                    }
                })
            }) {
                let prev = self.0.remove(index);
                if prev["kind"] == "add" && op == "update" {
                    op = "add";
                }
                if prev["kind"] == "delete" && op == "add" {
                    op = "update";
                }
            }
            self.0
                .push(json!({"path":rel,"kind":op,"source":"external","note":"Trail · 外部"}));
            dirty = true;
        }
        dirty
    }
}

fn watch(
    root: &Path,
) -> notify::Result<(notify::RecommendedWatcher, mpsc::UnboundedReceiver<Event>)> {
    let (tx, rx) = mpsc::unbounded_channel();
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<Event>| {
        if let Ok(event) = event {
            let _ = tx.send(event);
        }
    })?;
    watcher.watch(root, RecursiveMode::Recursive)?;
    Ok((watcher, rx))
}

struct Turn {
    stop: oneshot::Sender<()>,
    task: tokio::task::JoinHandle<Vec<Value>>,
}
static NEXT: AtomicU64 = AtomicU64::new(1);
static TURNS: LazyLock<Mutex<HashMap<u64, Turn>>> = LazyLock::new(Mutex::default);
pub async fn start(p: &Value) -> Reply {
    if !super::WATCH_DISK.get().copied().unwrap_or(true) {
        return Ok(Value::Null);
    }
    let root = PathBuf::from(p["cwd"].as_str().ok_or("missing cwd")?);
    let sid = p["session_id"]
        .as_str()
        .ok_or("missing session_id")?
        .to_owned();
    let agent = p["agent"].as_str().ok_or("missing agent")?.to_owned();
    let dir = root.clone();
    let (watcher, mut rx) = tokio::task::spawn_blocking(move || watch(&dir))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    let (stop, mut done) = oneshot::channel();
    let task = tokio::spawn(async move {
        let mut changes = Changes::default();
        let mut dirty = false;
        let mut tick = tokio::time::interval(Duration::from_millis(160));
        loop {
            tokio::select! {
                biased;
                _=&mut done=>break,
                _=tick.tick(), if dirty=>{
                    let _=astrism_runtime::emit("trail-files",json!({"session_id":sid,"agent":agent,"cwd":root,"files":changes.0}));
                    dirty=false;
                }
                event=rx.recv()=>match event {
                    Some(e)=>dirty |= changes.record(&root,e),
                    None=>break,
                }
            }
        }
        drop(watcher);
        while let Ok(e) = rx.try_recv() {
            dirty |= changes.record(&root, e);
        }
        if dirty {
            let _ = astrism_runtime::emit(
                "trail-files",
                json!({"session_id":sid,"agent":agent,"cwd":root,"files":changes.0}),
            );
        }
        changes.0
    });

    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    TURNS.lock().unwrap().insert(id, Turn { stop, task });
    Ok(json!(id))
}
pub async fn finish(p: &Value) -> Reply {
    let id = p["watch_id"].as_u64().ok_or("missing watch_id")?;
    let Some(w) = TURNS.lock().unwrap().remove(&id) else {
        return Ok(json!([]));
    };
    let _ = w.stop.send(());
    Ok(json!(w.task.await.map_err(|e| e.to_string())?))
}
