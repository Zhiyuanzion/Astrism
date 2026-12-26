//! One cancellable turn per conversation, never a process-id based kill API.
//! Only local, owned futures with kill_on_drop children may opt in. A generic
//! machine.exec request cannot be stopped by merely dropping its RPC future.
use serde::Serialize;
use std::collections::HashMap;
use std::future::Future;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter};
use tokio::sync::{mpsc, oneshot};

static NEXT_RUN: AtomicU64 = AtomicU64::new(1);
static TURNS: LazyLock<Mutex<HashMap<String, Entry>>> = LazyLock::new(Mutex::default);
const CANCELLED: &str = "本轮已停止。已执行的操作不会撤销。";
const FINISHED: &str = "这一轮已结束，请检查最新状态。";

#[derive(Clone, Serialize)]
pub struct Turn {
    pub(crate) session_id: String,
    pub(crate) run_id: String,
    pub(crate) started_ms: u64,
    pub(crate) stopping: bool,
}

struct Entry {
    turn: Turn,
    steer: Option<mpsc::Sender<Steer>>,
    cancel: Option<oneshot::Sender<()>>,
}

pub(crate) struct Steer {
    pub text: String,
    pub receipt: oneshot::Sender<Result<(), String>>,
}

pub(crate) fn listen_steer(sid: &str) -> mpsc::Receiver<Steer> {
    let (tx, rx) = mpsc::channel(1);
    if let Ok(mut turns) = TURNS.lock() {
        if let Some(entry) = turns.get_mut(sid) {
            entry.steer = Some(tx);
        }
    }
    rx
}

#[tauri::command]
pub async fn herdr_steer_turn(
    session_id: String,
    run_id: String,
    text: String,
) -> Result<(), String> {
    if text.trim().is_empty() || text.len() > 1_000_000 {
        return Err("插话内容为空或过长".into());
    }
    let (receipt, rx) = oneshot::channel();
    {
        let turns = TURNS.lock().map_err(|_| "运行状态不可用")?;
        let entry = turns
            .get(&session_id)
            .filter(|e| e.turn.run_id == run_id && !e.turn.stopping)
            .ok_or(FINISHED)?;
        entry
            .steer
            .as_ref()
            .ok_or("当前代理尚未就绪或不支持插话")?
            .try_send(Steer { text, receipt })
            .map_err(|_| "上一次插话尚未完成或轮次已结束")?;
    }
    rx.await
        .map_err(|_| "未收到插话确认，请检查对话记录".to_owned())?
}

pub(crate) struct Registration(Turn);

impl Registration {
    pub(crate) fn start(session_id: &str) -> Result<(Self, oneshot::Receiver<()>), String> {
        let mut turns = TURNS.lock().map_err(|_| "运行状态不可用")?;
        if session_id.trim().is_empty() {
            return Err("没有关联的会话".into());
        }
        if turns.contains_key(session_id) {
            return Err("当前会话正在运行，请等这一轮结束后再发送。".into());
        }
        let (tx, rx) = oneshot::channel();
        let turn = Turn {
            session_id: session_id.to_string(),
            run_id: NEXT_RUN.fetch_add(1, Ordering::Relaxed).to_string(),
            started_ms: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64,
            stopping: false,
        };
        turns.insert(
            session_id.to_string(),
            Entry {
                turn: turn.clone(),
                steer: None,
                cancel: Some(tx),
            },
        );
        Ok((Self(turn), rx))
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        if let Ok(mut turns) = TURNS.lock() {
            if turns
                .get(&self.0.session_id)
                .is_some_and(|entry| entry.turn.run_id == self.0.run_id)
            {
                turns.remove(&self.0.session_id);
            }
        }
    }
}

#[tauri::command]
pub fn herdr_running_turns() -> Result<Vec<Turn>, String> {
    let turns = TURNS.lock().map_err(|_| "运行状态不可用")?;
    Ok(turns.values().map(|entry| entry.turn.clone()).collect())
}

#[tauri::command]
pub fn herdr_cancel_turn(session_id: String, run_id: String) -> Result<(), String> {
    // Keep the entry until the task is dropped; a second send must not race it.
    let mut turns = TURNS.lock().map_err(|_| "运行状态不可用")?;
    let entry = turns
        .get_mut(&session_id)
        .filter(|e| e.turn.run_id == run_id)
        .ok_or(FINISHED)?;
    let tx = entry.cancel.take().ok_or("已经请求停止，请稍候。")?;
    entry.turn.stopping = true;
    drop(turns);
    tx.send(()).map_err(|_| FINISHED.to_string())
}

async fn run<T>(
    cancel: oneshot::Receiver<()>,
    task: impl Future<Output = Result<T, String>>,
) -> Result<T, String> {
    tokio::select! {
        biased;
        _ = cancel => Err(CANCELLED.into()),
        output = task => output,
    }
}

pub(crate) async fn controlled<T>(
    app: &AppHandle,
    session_id: &str,
    task: impl Future<Output = Result<T, String>>,
) -> Result<T, String> {
    controlled_with_cancel(app, session_id, |cancel| run(cancel, task)).await
}

/// Some wire protocols can recover a persistent conversation after a cancelled
/// turn. Keep the registration until their stop handshake completes.
pub(crate) async fn controlled_with_cancel<T, F>(
    app: &AppHandle,
    session_id: &str,
    task: impl FnOnce(oneshot::Receiver<()>) -> F,
) -> Result<T, String>
where
    F: Future<Output = Result<T, String>>,
{
    let (guard, cancel) = Registration::start(session_id)?;
    let _ = app.emit("herdr-turn-start", &guard.0);
    let output = task(cancel).await;
    let turn = guard.0.clone();
    drop(guard);
    let _ = app.emit("herdr-turn-end", &turn);
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;

    #[tokio::test]
    async fn only_the_requested_turn_stops_and_duplicate_runs_cannot_overlap() {
        let sid = "test:run-control:a";
        let (guard, cancel) = Registration::start(sid).unwrap();
        let (other, mut other_rx) = Registration::start("test:run-control:b").unwrap();
        assert!(Registration::start(sid).is_err());
        assert!(herdr_cancel_turn(sid.into(), other.0.run_id.clone()).is_err());
        let id = guard.0.run_id.clone();
        herdr_cancel_turn(sid.into(), id.clone()).unwrap();
        assert!(Registration::start(sid).is_err());
        assert!(herdr_cancel_turn(sid.into(), id.clone()).is_err());
        assert!(herdr_running_turns()
            .unwrap()
            .iter()
            .any(|t| t.session_id == sid && t.stopping));
        assert!(matches!(
            other_rx.try_recv(),
            Err(oneshot::error::TryRecvError::Empty)
        ));
        assert_eq!(run(cancel, async { Ok(1) }).await.unwrap_err(), CANCELLED);
        drop(guard);
        let (_next, next_rx) = Registration::start(sid).unwrap();
        assert!(herdr_cancel_turn(sid.into(), id).is_err());
        assert_eq!(run(next_rx, async { Ok(2) }).await.unwrap(), 2);
        assert_eq!(run(other_rx, async { Ok(3) }).await.unwrap(), 3);
    }

    #[tokio::test]
    async fn cancel_drops_the_owning_future_and_releases_session() {
        struct Owned<'a>(&'a AtomicBool);
        impl Drop for Owned<'_> {
            fn drop(&mut self) {
                self.0.store(true, Ordering::SeqCst);
            }
        }
        let sid = "past:pi:test:run-control:c";
        let dropped = AtomicBool::new(false);
        let (guard, cancel) = Registration::start(sid).unwrap();
        let id = guard.0.run_id.clone();
        let task = async {
            let _owned = Owned(&dropped);
            herdr_cancel_turn(sid.to_string(), id).unwrap();
            std::future::pending::<Result<(), String>>().await
        };
        assert_eq!(run(cancel, task).await.unwrap_err(), CANCELLED);
        assert!(dropped.load(Ordering::SeqCst));
        drop(guard);
        assert!(!herdr_running_turns()
            .unwrap()
            .iter()
            .any(|t| t.session_id == sid));
    }
}
