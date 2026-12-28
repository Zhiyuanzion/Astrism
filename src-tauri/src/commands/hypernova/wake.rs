//! Hypernova's in-process alarm pump. The persisted task state and atomic due
//! claim live in the parent module; this pump never interprets state files or
//! reconstructs a prompt itself.

use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use tauri::{AppHandle, Manager};
use tokio::time::MissedTickBehavior;

use crate::commands::{herdr::AgentChatSession, aureole_agent};
use crate::models::{now_ms, AppState};

use super::{claim_due, run_due, DueEvent};

// One scheduler per application process, independent of the webview. Closing
// (hiding) the main window must not stop it. The explicit application Quit
// path stops new claims; persisted unclaimed alarms remain for the next launch.
static STARTED: AtomicBool = AtomicBool::new(false);
static STOPPING: AtomicBool = AtomicBool::new(false);
const POLL_EVERY: Duration = Duration::from_secs(2);

fn native_session_ids(sessions: &[AgentChatSession]) -> Vec<String> {
    let mut ids: Vec<_> = sessions
        .iter()
        .filter(|session| aureole_agent::is_native(&session.agent) && !session.id.trim().is_empty())
        .map(|session| session.id.clone())
        .collect();
    ids.sort_unstable();
    ids.dedup();
    ids
}

/// A claim, not a timer tick, conveys the right to initiate a turn. Scan
/// errors are isolated to the affected session; a successfully claimed session
/// is dispatched before the next claim, without waiting for its turn to finish.
/// The injectable boundary also permits deterministic tests of catch-up and
/// at-most-once dispatch without sleeping or invoking a model.
async fn scan<Session, Claim, ClaimFuture, Start, Stopping>(
    ids: Vec<String>,
    now: u64,
    mut claim: Claim,
    mut start: Start,
    mut stopping: Stopping,
) -> Vec<(String, String)>
where
    Claim: FnMut(String, u64) -> ClaimFuture,
    ClaimFuture: Future<Output = Result<Option<Session>, String>>,
    Start: FnMut(Session),
    Stopping: FnMut() -> bool,
{
    let mut errors = Vec::new();
    for id in ids {
        if stopping() {
            break;
        }
        match claim(id.clone(), now).await {
            Ok(Some(session)) => start(session),
            Ok(None) => {}
            Err(err) => errors.push((id, err)),
        }
    }
    errors
}

/// Start after `AppState` has been installed. The first interval tick is
/// immediate, so an unclaimed alarm which became due while Astrism was closed
/// can be handled on next launch. The wall clock is sampled for each scan;
/// monotonic polling alone is not the alarm timestamp. No backlog of ticks is
/// replayed after sleep/suspension, and the parent owns durable deduplication.
pub(crate) fn wake_loop(app: AppHandle) {
    if STOPPING.load(Ordering::Acquire) || STARTED.swap(true, Ordering::AcqRel) {
        return;
    }
    tauri::async_runtime::spawn(async move {
        let mut timer = tokio::time::interval(POLL_EVERY);
        timer.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            timer.tick().await;
            if STOPPING.load(Ordering::Acquire) {
                break;
            }
            let ids = {
                let state = app.state::<AppState>();
                let sessions = state.agent_sessions.read().await;
                native_session_ids(sessions.as_slice())
            };
            let claim_app = app.clone();
            let run_app = app.clone();
            let errors = scan(
                ids,
                now_ms(),
                move |id, now| {
                    let app = claim_app.clone();
                    async move {
                        let state = app.state::<AppState>();
                        // The live canonical session, authorization and durable
                        // claim are rechecked by the parent before dispatch.
                        claim_due(&state, &id, now).await
                    }
                },
                move |event:DueEvent| {
                    let app=run_app.clone();
                    match event {
                        DueEvent::Invalidated(s)=>super::emit(Some(&app),&s),
                        DueEvent::Claim(claim)=>{tauri::async_runtime::spawn(async move {
                            let id=claim.session.id.clone();
                            let state=app.state::<AppState>();
                            if let Err(err)=run_due(&app,&state,claim).await{
                                eprintln!("Hypernova 定时唤醒 {id} 执行失败: {err}");
                            }
                        });}
                    }
                },
                || STOPPING.load(Ordering::Acquire),
            )
            .await;
            for (id, err) in errors {
                eprintln!("Hypernova 定时唤醒 {id} 领取失败: {err}");
            }
        }
    });
}

/// Prevent new claims when the user quits Astrism. Already admitted work keeps
/// its durable claim (no replay by the pump); normal process interruption and
/// recovery remain the responsibility of the controlled native runtime.
pub(crate) fn stop_wake_loop() {
    STOPPING.store(true, Ordering::Release);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex};

    #[test]
    fn only_unique_native_session_ids_are_scanned() {
        let session = |id: &str, agent: &str| AgentChatSession {
            id: id.into(),
            agent: agent.into(),
            ..Default::default()
        };
        let ids = native_session_ids(&[
            session("b", "native"),
            session("a", "native"),
            session("a", "native"),
            session("external", "codex"),
            session("", "native"),
        ]);
        assert_eq!(ids, ["a", "b"]);
    }

    #[tokio::test]
    async fn overdue_and_now_are_dispatched_once_future_waits() {
        let alarms = Arc::new(Mutex::new(BTreeMap::from([
            ("overdue".to_string(), 5u64),
            ("due".to_string(), 10u64),
            ("future".to_string(), 11u64),
        ])));
        let mut dispatched = Vec::new();
        let ids = vec!["overdue".into(), "due".into(), "future".into()];
        // The same persisted claims are seen on the immediate startup scan and
        // later ticks. Removing the due record models the parent's atomic
        // claim boundary; no timer-side state is used to guess eligibility.
        for now in [10, 10, 11, 12] {
            let alarms = alarms.clone();
            let errors = scan(
                ids.clone(),
                now,
                move |id, now| {
                    let alarms = alarms.clone();
                    async move {
                        let mut alarms = alarms.lock().unwrap();
                        if alarms.get(&id).is_some_and(|wake_at| *wake_at <= now) {
                            alarms.remove(&id);
                            Ok(Some(id))
                        } else {
                            Ok(None)
                        }
                    }
                },
                |session| dispatched.push((session, now)),
                || false,
            )
            .await;
            assert!(errors.is_empty());
        }
        assert_eq!(dispatched, [("overdue".into(),10), ("due".into(),10), ("future".into(),11)]);
    }

    #[tokio::test]
    async fn a_bad_claim_does_not_prevent_unrelated_due_turns() {
        let mut dispatched = Vec::new();
        let errors = scan(
            vec!["bad".into(), "due-a".into(), "due-b".into()],
            7,
            |id, _| async move {
                if id == "bad" {
                    Err("persist failed".into())
                } else {
                    Ok(Some(id))
                }
            },
            |id| dispatched.push(id),
            || false,
        )
        .await;
        assert_eq!(errors, [("bad".into(), "persist failed".into())]);
        assert_eq!(dispatched, ["due-a", "due-b"]);
    }

    #[tokio::test]
    async fn quit_stops_further_claims_but_does_not_discard_claimed_turn() {
        let stopped = AtomicBool::new(false);
        let mut dispatched = Vec::new();
        let errors = scan(
            vec!["first".into(), "second".into()],
            10,
            |id, _| async move { Ok(Some(id)) },
            |id| {
                dispatched.push(id);
                stopped.store(true, Ordering::Release);
            },
            || stopped.load(Ordering::Acquire),
        )
        .await;
        assert!(errors.is_empty());
        assert_eq!(dispatched, ["first"]);
    }
}
