//! Trail watches only during a managed turn. Disk events identify changes, not authors.
use super::{permit, Plugin};
use crate::{commands::herdr::AgentChatSession, models::AppState};
use notify::{
    event::{ModifyKind, RenameMode},
    Event, EventKind, RecursiveMode, Watcher,
};
use serde_json::{json, Value};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::{mpsc, oneshot};

pub(super) const PLUGIN: Plugin = Plugin {
    id: "trail",
    commands: &[],
    menu: &[],
    settings: |cfg| json!({"watchDisk":cfg.trail_watch_disk.unwrap_or(true)}),
    configure: |cfg, patch| {
        for (key, value) in patch.as_object().ok_or("Trail 设置无效")? {
            if key != "watchDisk" {
                return Err("未知的 Trail 设置".into());
            }
            cfg.trail_watch_disk = Some(value.as_bool().ok_or("watchDisk 必须是布尔值")?);
        }
        Ok(())
    },
    invoke: |_, _, _, _| Box::pin(async { Err("Trail 不提供可调用命令".into()) }),
    background: |_, _| Box::pin(async {}),
};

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
            || parts.len() >= 64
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
        #[cfg(windows)]
        if !crate::commands::project_files::safe_name(name) {
            return None;
        }
        parts.push(name);
    }
    let rel = parts.join("/");
    if rel.is_empty() || rel.len() > 2048 || rel.ends_with(".tmp") || rel.ends_with(".swp") {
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
                f["path"]
                    .as_str()
                    .is_some_and(|p| p.eq_ignore_ascii_case(&rel))
            }) {
                let prev = self.0.remove(index);
                if prev["kind"] == "add" && op == "update" {
                    op = "add";
                }
                if prev["kind"] == "delete" && op == "add" {
                    op = "update";
                }
            } else if self.0.len() >= 256 {
                continue;
            }
            self.0.push(
                json!({"path":rel,"kind":op,"source":"external","note":"Trail · 外部"}),
            );
            dirty = true;
        }
        dirty
    }
}

fn watch(root: &Path) -> notify::Result<(notify::RecommendedWatcher, mpsc::Receiver<Event>)> {
    let (tx, rx) = mpsc::channel(2048);
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<Event>| {
        if let Ok(event) = event {
            let _ = tx.try_send(event);
        }
    })?;
    watcher.watch(root, RecursiveMode::Recursive)?;
    Ok((watcher, rx))
}

pub(crate) struct TurnWatch {
    stop: oneshot::Sender<()>,
    task: tauri::async_runtime::JoinHandle<Vec<Value>>,
}

impl TurnWatch {
    pub(crate) async fn start(app: &AppHandle, session: &AgentChatSession) -> Option<Self> {
        let state = app.state::<AppState>();
        let (cfg, mut changed) = permit(&state, &PLUGIN, None).await.ok()?;
        let root = PathBuf::from(&session.cwd);
        if cfg.trail_watch_disk == Some(false)
            || !root.is_absolute()
            || root.parent().is_none()
            || !root.is_dir()
        {
            return None;
        }
        let dir = root.clone();
        let (watcher, mut rx) = tokio::task::spawn_blocking(move || watch(&dir))
            .await
            .ok()?
            .map_err(|e| eprintln!("Trail: {e}"))
            .ok()?;
        let (stop, mut done) = oneshot::channel();
        let app = app.clone();
        let sid = session.id.clone();
        let agent = session.agent.clone();
        let task = tauri::async_runtime::spawn(async move {
            let mut changes = Changes::default();
            let mut dirty = false;
            let mut tick = tokio::time::interval(Duration::from_millis(160));
            loop {
                tokio::select! {
                    biased;
                    _=changed.changed()=>return vec![],
                    _=&mut done=>break,
                    _=tick.tick(), if dirty=>{
                        let _=app.emit("trail-files",json!({"session_id":sid,"agent":agent,"cwd":root,"files":changes.0}));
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
                let _ = app.emit(
                    "trail-files",
                    json!({"session_id":sid,"agent":agent,"cwd":root,"files":changes.0}),
                );
            }
            changes.0
        });
        Some(Self { stop, task })
    }
    pub(crate) async fn finish(self) -> Vec<Value> {
        let _ = self.stop.send(());
        self.task.await.unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn sees_real_writes_and_excludes_noise() {
        let root = std::env::temp_dir().join(format!(
            "astrism-trail-{}-{}",
            std::process::id(),
            crate::models::now_ms()
        ));
        std::fs::create_dir(&root).unwrap();
        let (watcher, mut rx) = watch(&root).unwrap();
        let mut changes = Changes::default();
        let file = root.join("example.rs");
        std::fs::write(&file, "one").unwrap();
        tokio::time::timeout(Duration::from_secs(5), async {
            while let Some(event) = rx.recv().await {
                if changes.record(&root, event) {
                    break;
                }
            }
        })
        .await
        .unwrap();
        assert_eq!(changes.0[0]["path"], "example.rs");
        assert!(relative(&root, &root.join(".git/index")).is_none());
        assert!(relative(&root, &root.join("node_modules/a.js")).is_none());
        assert!(relative(&root, &root.join("../outside")).is_none());
        drop(watcher);
        std::fs::remove_file(file).unwrap();
        std::fs::remove_dir(root).unwrap();
    }
}
