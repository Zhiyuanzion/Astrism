use super::*;

pub(crate) const STALL_THRESHOLD_MS: u64 = 180_000;
pub(crate) const STALL_ALERT_COOLDOWN_MS: u64 = 600_000;
pub(crate) const STALL_MAX_ALERTS: u32 = 3;
pub(crate) const STALL_POLL_INTERVAL_SECS: u64 = 15;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum StallDecision {
    None,
    Cooldown,
    Capped,
    Alert { idle_ms: u64, alert_number: u32 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StallMonitorState {
    pub last_progress_ms: u64,
    pub last_stall_alert_ms: Option<u64>,
    pub stall_alert_count: u32,
}

impl StallMonitorState {
    pub(crate) fn new(now_ms: u64) -> Self {
        Self {
            last_progress_ms: now_ms,
            last_stall_alert_ms: None,
            stall_alert_count: 0,
        }
    }

    pub(crate) fn record_progress(&mut self, now_ms: u64) {
        self.last_progress_ms = self.last_progress_ms.max(now_ms);
        self.last_stall_alert_ms = None;
        self.stall_alert_count = 0;
    }

    pub(crate) fn evaluate(&self, now_ms: u64) -> StallDecision {
        let idle_ms = now_ms.saturating_sub(self.last_progress_ms);
        if idle_ms < STALL_THRESHOLD_MS {
            return StallDecision::None;
        }
        if self.stall_alert_count >= STALL_MAX_ALERTS {
            return StallDecision::Capped;
        }
        if self
            .last_stall_alert_ms
            .is_some_and(|last| now_ms.saturating_sub(last) < STALL_ALERT_COOLDOWN_MS)
        {
            return StallDecision::Cooldown;
        }
        StallDecision::Alert {
            idle_ms,
            alert_number: self.stall_alert_count + 1,
        }
    }

    pub(crate) fn record_alert(&mut self, now_ms: u64) {
        self.last_stall_alert_ms = Some(now_ms);
        self.stall_alert_count += 1;
    }

    pub(crate) fn check_and_mark(&mut self, now_ms: u64) -> Option<(u64, u32)> {
        if let StallDecision::Alert {
            idle_ms,
            alert_number,
        } = self.evaluate(now_ms)
        {
            self.record_alert(now_ms);
            Some((idle_ms, alert_number))
        } else {
            None
        }
    }
}


pub(super) struct StallMonitorGuard(tokio::task::JoinHandle<()>);

impl StallMonitorGuard {
    pub(super) fn spawn(
        store: &Store,
        room_id: &str,
        ctrl: &Arc<RunControl>,
    ) -> Option<Self> {
        if !store.desktop {return None;}
        let state=store.clone();
        let room_id = room_id.to_string();
        let ctrl = ctrl.clone();
        Some(Self(tokio::spawn(async move {

            let period = Duration::from_secs(STALL_POLL_INTERVAL_SECS);
            let mut ticks = tokio::time::interval_at(tokio::time::Instant::now() + period, period);
            ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                ticks.tick().await;
                poll_room_stall(&state, &room_id, &ctrl, now_ms()).await;
            }
        })))
    }
}

impl Drop for StallMonitorGuard {
    fn drop(&mut self) {
        self.0.abort();
    }
}

pub(super) async fn poll_room_stall(
    state: &Store,

    room_id: &str,
    ctrl: &RunControl,
    now: u64,
) {
    let running = |room: &GalaxiaRoom| {
        room.hive
            .as_ref()
            .is_some_and(|run| run.status == "running" && !run.paused)
    };
    let active = {
        let Ok(nexus)=state.read() else {return;};
        nexus
            .swarm_rooms
            .iter()
            .find(|room| room.id == room_id)
            .is_some_and(running)
    };
    if !active || ctrl.is_cancelled() {
        return;
    }
    let Some((idle_ms, alert_number)) = ctrl.check_stall_alert(now).await else {
        return;
    };
    let text = format!(
        "协作已 {} 秒无进展（提醒 {alert_number}/{STALL_MAX_ALERTS}），请检查当前步骤并说明进展或阻塞。",
        idle_ms / 1000,
    );
    let saved = edit_state(state, |m| {
        let room = galaxia_room_mut(m, room_id)?;
        let run = room
            .hive
            .as_ref()
            .filter(|_| running(room) && !ctrl.is_cancelled())
            .ok_or("协作未在运行")?;
        let targets = run
            .active_agent
            .as_deref()
            .or(run.lead_agent.as_deref())
            .filter(|agent| !agent.trim().is_empty())
            .unwrap_or("stella");
        let mut refs: Vec<_> = latest_room_ref(room).into_iter().collect();
        refs.extend(
            run.steps
                .iter()
                .rev()
                .find(|step| step.status == "running")
                .map(|step| step.id.clone()),
        );
        let msg = message(
            stella_id(),
            "system",
            "失速监控",
            &text,
            None,
            vec![targets.to_string()],
        );
        push_room_message(room, message_with_kind(msg, "stall", refs));
        room.updated_at_ms = now;
        Ok(())
    })
    .await;
    if saved.is_ok() {
        ctrl.push_steer(text).await;
        let _ = state.emit_update();
    }
}
