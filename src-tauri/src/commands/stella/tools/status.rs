//! A bounded read-only runtime snapshot. No transcript scanning, prompts,
//! terminal keys, protocol messages, model calls or guessing by display name.
use super::{normalize_path_key, serialize_bounded_json_list, MAX_TOOL_OUTPUT_CHARS};
use crate::{
    commands::{
        approvals::{self, acp::RetainedStatus, ApprovalStatus},
        herdr::{self, AgentChatSession},
        run_control::{self, Turn},
    },
    models::{now_ms, AppState, GalaxiaRoom},
};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

#[derive(Default)]
struct Filters<'a> {
    kind: &'a str,
    agent: &'a str,
    project: &'a str,
    session_id: &'a str,
    room_id: &'a str,
    member_id: &'a str,
    limit: usize,
}
fn canonical_agent(raw: &str) -> String {
    crate::plugins::agents::canonical_key(raw)
        .map(str::to_string)
        .unwrap_or_else(|| herdr::normalize_agent_key(raw))
}
fn same_project(a: &str, b: &str) -> bool {
    !a.trim().is_empty() && !b.trim().is_empty() && normalize_path_key(a) == normalize_path_key(b)
}
impl<'a> Filters<'a> {
    fn parse(args: &'a Value) -> Result<Self, String> {
        let obj = args.as_object().ok_or("状态查询参数必须为对象")?;
        if obj.keys().any(|k| {
            !matches!(
                k.as_str(),
                "kind" | "agent" | "project" | "session_id" | "room_id" | "member_id" | "limit"
            )
        }) {
            return Err("未知状态查询参数".into());
        }
        let field = |key: &str| -> Result<&'a str, String> {
            let Some(v) = args.get(key) else {
                return Ok("");
            };
            let s = v
                .as_str()
                .ok_or_else(|| format!("{key} 必须是字符串"))?
                .trim();
            if s.len() > 8192 || s.chars().any(char::is_control) {
                return Err(format!("{key} 无效或过长"));
            }
            Ok(s)
        };
        let kind = field("kind")?;
        if !matches!(
            kind,
            "" | "all"
                | "panel_session"
                | "terminal"
                | "swarm_member"
                | "swarm_chief"
                | "galaxia_run"
                | "galaxia_step"
        ) {
            return Err("无效状态来源类型".into());
        }
        let limit = match args.get("limit") {
            Some(v) => v.as_u64().ok_or("limit 必须是正整数")?.clamp(1, 50) as usize,
            None => 20,
        };
        Ok(Self {
            kind,
            agent: field("agent")?,
            project: field("project")?,
            session_id: field("session_id")?,
            room_id: field("room_id")?,
            member_id: field("member_id")?,
            limit,
        })
    }

    fn allows_kind(&self, kind: &str) -> bool {
        matches!(self.kind, "" | "all") || self.kind == kind
    }
    fn matches(&self, row: &Value) -> bool {
        let text = |k: &str| row[k].as_str().unwrap_or("");
        self.allows_kind(text("kind"))
            && (self.agent.is_empty()
                || canonical_agent(text("agent")) == canonical_agent(self.agent))
            && (self.project.is_empty() || same_project(text("cwd"), self.project))
            && (self.session_id.is_empty()
                || [
                    text("id"),
                    text("native_session_id"),
                    text("source_session_id"),
                ]
                .contains(&self.session_id))
            && (self.room_id.is_empty() || text("room_id") == self.room_id)
            && (self.member_id.is_empty() || text("member_id") == self.member_id)
    }
    fn needs_herdr(&self) -> bool {
        self.room_id.is_empty()
            && self.member_id.is_empty()
            && !matches!(canonical_agent(self.agent).as_str(), "native" | "stella")
            && (self.allows_kind("terminal") || self.allows_kind("panel_session"))
    }
}
fn label_agent(term: &Value) -> String {
    // Unlike transcript discovery, never inspect command arguments or process
    // content. Only the agent label, known template, reported app and argv[0]
    // stem can establish a type; unknown terminals remain unknown.
    if let Some(label) = term["labels"]["agent"]
        .as_str()
        .filter(|s| !s.trim().is_empty() && s.len() <= 80)
    {
        if let Some(agent) = crate::plugins::agents::canonical_key(label) {
            return agent.to_string();
        }
        if label
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | ':' | '.'))
        {
            return canonical_agent(label);
        }
    }
    for candidate in [
        term["template"].as_str(),
        term["status"]["app"].as_str(),
        term["foreground"]["name"].as_str(),
        term["argv"][0].as_str(),
    ]
    .into_iter()
    .flatten()
    {
        let stem = herdr::terminal_program_stem(candidate);
        if let Some(agent) = crate::plugins::agents::canonical_key(stem) {
            return agent.to_string();
        }
    }
    "unknown".into()
}

fn terminal_phase(term: &Value) -> (&'static str, &'static str, Option<&'static str>) {
    if term["state"] == "finished" {
        let phase = match term["reason"].as_str() {
            Some("killed") => "cancelled",
            Some("holder_lost" | "server_stop" | "host_shutdown" | "stopped_by_restart") => {
                "disconnected"
            }
            _ => "exited",
        };
        return (phase, "herdr_process_lifecycle", None);
    }
    if term["state"] != "live" || term["reason"] == "spawn_pending" {
        return ("unknown", "herdr_process_lifecycle", None);
    }
    let root = &term["status"];
    // Herdr Core uses its own OSC root status, otherwise a blocked child
    // record (e.g. startup trust/auth dialog). No status means unknown.
    let child = term["records"].as_object().and_then(|r| {
        r.values()
            .find(|c| c["state"] == "blocked" && c["kind"] == "permission")
            .or_else(|| r.values().find(|c| c["state"] == "blocked"))
    });
    let report = if root["state"].as_str().is_some() {
        root
    } else {
        child.unwrap_or(root)
    };
    let blocked = match report["kind"].as_str() {
        Some("permission") => Some("permission"),
        Some("question") => Some("question"),
        Some("auth") => Some("auth"),
        _ => None,
    };
    let phase = match report["state"].as_str() {
        Some("working") => "working",
        Some("idle") => "idle",
        Some("done") => "turn_done",
        Some("blocked") if blocked == Some("permission") => "awaiting_approval",
        Some("blocked") => "blocked",
        Some("error") => "error",
        _ => return ("unknown", "herdr_process_lifecycle", None),
    };
    (
        phase,
        "agent_reported_osc7501",
        if report["state"] == "blocked" {
            blocked
        } else {
            None
        },
    )
}
fn terminal_row(term: &Value, observed: u64) -> Option<Value> {
    if term["labels"]["panel"] == herdr::acp_transport::RELAY_PANEL {
        return None;
    }
    let id = term["address"].as_str().filter(|v| !v.is_empty())?;
    let agent = label_agent(term);
    let (status, source, blocked_kind) = terminal_phase(term);
    let changed = if term["state"] == "finished" {
        &term["finished_ms"]
    } else {
        &term["status_ms"]
    };
    let blocked_children = term["records"].as_object().map_or(0, |r| {
        r.values().filter(|c| c["state"] == "blocked").count()
    });
    Some(json!({
        "kind":"terminal", "id":id, "agent":agent, "cwd":term["cwd"].as_str(),
        "cwd_basis":"herdr_launch_directory", "status":status, "source":source,
        "observed_at_ms":observed, "state_changed_at_ms":changed.as_u64(),
        "blocked_kind":blocked_kind, "blocked_children":blocked_children,
        "process_live":term["state"] == "live", "exit_code":term["exit_code"].as_i64(),
        "foreground_cwd_matches_launch":term["foreground"]["cwd"].as_str().zip(term["cwd"].as_str()).map(|(a,b)| same_project(a,b)),
    }))
}

fn acp_phase(
    retained: &RetainedStatus,
    terminals: Option<&[Value]>,
    herdr_observed_at_ms: u64,
) -> (&'static str, &'static str) {
    if retained.relay.wire == "disconnected" {
        return ("disconnected", "acp_relay_socket");
    }
    if retained.stopping {
        return ("stopping_unconfirmed", "acp_cleanup_registry");
    }
    let Some(terminals) = terminals else {
        return ("unknown", "acp_retained_cache");
    };
    let Some(address) = retained.relay.terminal.as_deref() else {
        return ("unknown", "acp_retained_cache");
    };
    let term = terminals.iter().find(|t| {
        t["address"] == address
            && t["labels"]["panel"] == herdr::acp_transport::RELAY_PANEL
            && t["labels"]["relay"] == retained.relay.label
            && t["cwd"]
                .as_str()
                .zip(retained.cwd.as_deref())
                .is_some_and(|(a, b)| same_project(a, b))
    });
    match term {
        Some(t) if t["state"] == "live" && t["reason"] != "spawn_pending" => {
            if retained.relay.wire == "no_disconnect_observed" {
                ("idle", "acp_last_confirmed_turn_and_live_relay")
            } else {
                ("unknown", "acp_relay_unread_data")
            }
        }
        Some(t) if t["state"] == "finished" => ("disconnected", "herdr_relay_lifecycle"),
        Some(_) => ("unknown", "herdr_relay_lifecycle"),
        None if retained
            .last_confirmed_at_ms
            .is_some_and(|t| t > herdr_observed_at_ms) =>
        {
            ("unknown", "acp_cache_newer_than_herdr_snapshot")
        }
        None => ("disconnected", "herdr_relay_identity_not_found"),
    }
}

fn panel_row(
    session: &AgentChatSession,
    turns: Option<&[Turn]>,
    approvals: Option<&[ApprovalStatus]>,
    retained: Option<&[RetainedStatus]>,
    terminals: Option<&[Value]>,
    herdr_observed_at_ms: u64,
    observed: u64,
) -> Value {
    let run = turns.and_then(|ts| ts.iter().find(|turn| turn.session_id == session.id));
    let pending: Vec<_> = approvals
        .into_iter()
        .flatten()
        .filter(|card| {
            card.session_id == session.id
                && same_project(&card.cwd, &session.cwd)
                && canonical_agent(&card.agent) == canonical_agent(&session.agent)
                && run.is_none_or(|r| card.created_ms >= r.started_ms)
        })
        .collect();
    let approval_count = pending.iter().filter(|card| !card.submitting).count();
    let submitting = pending.len().saturating_sub(approval_count);
    let cache = retained.and_then(|entries| {
        entries.iter().find(|c| {
            c.panel_id == session.id
                && (c.stopping
                    || (c
                        .cwd
                        .as_deref()
                        .is_some_and(|d| same_project(d, &session.cwd))
                        && c.native_id.as_deref() == session.agent_session_id.as_deref()))
        })
    });
    let acp_bound = session.transport.as_deref() == Some(herdr::ACP_TRANSPORT);
    let native = crate::commands::agents::adapter_for(&session.agent).in_process_runtime();
    let (status, source) = if run.is_some_and(|r| r.stopping) {
        ("stopping", "panel_run_control")
    } else if approval_count > 0 {
        ("awaiting_approval", "approval_callback_registry")
    } else if submitting > 0 {
        ("approval_submitting", "approval_callback_registry")
    } else if run.is_some() {
        // Covers setup / reasoning / tools, not necessarily model progress.
        ("running", "panel_run_control")
    } else if turns.is_none() || approvals.is_none() {
        ("unknown", "panel_runtime_unavailable")
    } else if acp_bound {
        match cache {
            Some(c) => acp_phase(c, terminals, herdr_observed_at_ms),
            None if retained.is_some() => ("not_connected", "acp_retained_cache"),
            None => ("unknown", "acp_retained_cache_unavailable"),
        }
    } else if native {
        ("idle", "native_no_registered_turn")
    } else {
        // Legacy adapters and custom commands do not all expose persistent
        // controllers; a saved ID, transcript or absence of a run is not proof.
        ("unknown", "legacy_no_live_status")
    };
    json!({
        "kind":"panel_session", "id":session.id, "native_session_id":session.agent_session_id,
        "agent":canonical_agent(&session.agent), "cwd":session.cwd,
        "transport":if native {"native"} else if acp_bound {"herdr-acp"} else {"legacy"},
        "status":status, "source":source, "observed_at_ms":observed,
        "run_started_at_ms":run.map(|r| r.started_ms), "run_id":run.map(|r| &r.run_id),
        "pending_approvals":approval_count, "approval_submitting":submitting,
        "oldest_pending_approval_at_ms":pending.iter().filter(|c| !c.submitting).map(|c| c.created_ms).min(),
        "last_confirmed_acp_at_ms":cache.and_then(|c| c.last_confirmed_at_ms),
        "record_updated_at_ms":session.updated_ms,
    })
}

fn scheduler_phase(saved: &str, live: Option<bool>) -> &'static str {
    match saved {
        "done" | "completed" => "task_completed",
        "error" | "failed" => "task_failed",
        "cancelled" => "cancelled",
        "skipped" | "rejected" => "skipped",
        "interrupted" => "interrupted",
        _ if live == Some(true) => "stopping",
        "working" | "running" if live == Some(false) => "scheduled_running",
        "paused" if live == Some(false) => "paused",
        "awaiting_confirm" if live == Some(false) => "awaiting_dispatch_confirmation",
        "pending" | "waiting" if live == Some(false) => "scheduled_waiting",
        _ => "unknown",
    }
}
fn room_rows(
    room: &GalaxiaRoom,
    active: &HashMap<String, bool>,
    locks: &HashSet<String>,
    observed: u64,
) -> Vec<Value> {
    let mut rows = Vec::new();
    if let Some(run) = &room.hive {
        let live = active.get(&room.id).copied();
        rows.push(json!({
            "kind":"galaxia_run", "id":room.id, "room_id":room.id, "cwd":room.project_dir,
            "agent":run.active_agent.as_deref().or(run.lead_agent.as_deref()).map(canonical_agent),
            "status":scheduler_phase(&run.status,live), "source":"galaxia_scheduler",
            "observed_at_ms":observed, "record_updated_at_ms":room.updated_at_ms, "runtime_registered":live.is_some(),
            "source_session_id":run.source_session,
        }));
        for step in &run.steps {
            rows.push(json!({
                "kind":"galaxia_step", "id":step.id,"room_id":room.id, "cwd":room.project_dir,
                "agent":canonical_agent(&step.agent), "status":scheduler_phase(&step.status,live),
                "source":"galaxia_scheduler", "observed_at_ms":observed,
                "source_session_id":run.source_session,
                "state_changed_at_ms":step.finished_at_ms.or(step.started_at_ms),
                "runtime_registered":live.is_some(),
            }));
        }
    } else {
        for member in &room.members {
            let member_id = member.effective_id();
            let held = locks.contains(&format!("{}/member/{}", room.id, member_id.to_lowercase()));
            let status = match (member.status.as_str(), held) {
                ("working", true) => "scheduled_running",
                ("waiting", false) => "scheduled_waiting",
                _ => "unknown",
            };
            rows.push(json!({
                "kind":"swarm_member", "id":member_id, "member_id":member_id, "room_id":room.id, "cwd":room.project_dir,
                "native_session_id":member.agent_session_id, "agent":canonical_agent(&member.agent_type),
                "status":status, "source":"swarm_scheduler", "observed_at_ms":observed,
                "record_updated_at_ms":room.updated_at_ms, "responder_lock_held":held,
            }));
        }
        if locks.contains(&format!("{}/chief", room.id)) {
            rows.push(json!({"kind":"swarm_chief","id":"stella","room_id":room.id,"cwd":room.project_dir,
                "agent":"stella","status":"scheduled_running","source":"swarm_scheduler","observed_at_ms":observed}));
        }
    }
    rows
}

pub(super) async fn query(state: &AppState, args: &Value) -> Result<(String, String), String> {
    let filter = Filters::parse(args)?;
    tokio::time::timeout(std::time::Duration::from_secs(8), snapshot(state, filter))
        .await
        .map_err(|_| "状态查询超时，当前状态未知；未启动或发送 Agent 请求".to_string())?
}
async fn snapshot(state: &AppState, filter: Filters<'_>) -> Result<(String, String), String> {
    let herdr_result = if filter.needs_herdr() {
        Some(herdr::live_status_terminal_facts(state).await)
    } else {
        None
    };
    let herdr_observed = now_ms();
    let terminals = herdr_result
        .as_ref()
        .and_then(|r| r.as_ref().ok())
        .map(Vec::as_slice);
    let herdr_status = match &herdr_result {
        Some(Ok(_)) => "online",
        Some(Err(_)) => "unavailable",
        None => "not_requested",
    };
    let panels = if filter.allows_kind("panel_session")
        && filter.room_id.is_empty()
        && filter.member_id.is_empty()
    {
        let sessions = state.agent_sessions.read().await;
        sessions
            .iter()
            .filter(|s| {
                filter.matches(&json!({"kind":"panel_session","id":s.id,
            "native_session_id":s.agent_session_id,"agent":s.agent,"cwd":s.cwd}))
            })
            .cloned()
            .collect::<Vec<_>>()
    } else {
        Vec::new()
    };
    let panel_ids: HashSet<String> = panels.iter().map(|s| s.id.clone()).collect();
    let turns = if panel_ids.is_empty() {
        Ok(vec![])
    } else {
        run_control::herdr_running_turns()
    };
    let pending = if panel_ids.is_empty() {
        Ok(vec![])
    } else {
        approvals::approval_status_snapshot(&panel_ids)
    };
    let retained = if panel_ids.is_empty() {
        Ok(vec![])
    } else {
        approvals::acp::retained_status_snapshot(&panel_ids)
    };
    let observed = now_ms();
    let mut rows = Vec::new();
    let mut push = |row: Value| {
        if filter.matches(&row) {
            rows.push(row);
        }
    };
    if filter.allows_kind("terminal") && filter.room_id.is_empty() && filter.member_id.is_empty() {
        for term in terminals.into_iter().flatten() {
            if let Some(row) = terminal_row(term, herdr_observed) {
                if row["agent"] != "unknown" || !filter.session_id.is_empty() {
                    push(row);
                }
            }
        }
    }
    for s in &panels {
        push(panel_row(
            s,
            turns.as_deref().ok(),
            pending.as_deref().ok(),
            retained.as_deref().ok(),
            terminals,
            herdr_observed,
            observed,
        ));
    }
    if ["swarm_member", "swarm_chief", "galaxia_run", "galaxia_step"]
        .iter()
        .any(|kind| filter.allows_kind(kind))
    {
        let locks = super::super::rooms::responder_status_keys().await;
        let active = super::super::galaxia::active_status_snapshot().await;
        let nexus = state.stella_state.read().await;
        let observed = now_ms();
        for room in &nexus.swarm_rooms {
            if !filter.room_id.is_empty() && filter.room_id != room.id {
                continue;
            }
            if !filter.project.is_empty() && !same_project(&filter.project, &room.project_dir) {
                continue;
            }
            for row in room_rows(room, &active, &locks, observed) {
                push(row);
            }
        }
    }
    let priority = |row: &Value| match row["status"].as_str() {
        Some(
            "awaiting_approval"
            | "approval_submitting"
            | "blocked"
            | "awaiting_dispatch_confirmation",
        ) => 0,
        Some("working" | "running" | "scheduled_running" | "stopping" | "stopping_unconfirmed") => {
            1
        }
        Some("disconnected" | "error" | "task_failed" | "unknown") => 2,
        _ => 3,
    };
    rows.sort_by_key(|row| {
        (
            priority(row),
            std::cmp::Reverse(
                row["state_changed_at_ms"]
                    .as_u64()
                    .or(row["run_started_at_ms"].as_u64())
                    .or(row["record_updated_at_ms"].as_u64())
                    .unwrap_or(0),
            ),
        )
    });
    let total = rows.len();
    rows.truncate(filter.limit);
    let base = json!({
        "observed_at_ms":now_ms(),"herdr_status":herdr_status,"herdr_observed_at_ms":herdr_observed,
        "panel_runtime_requested":!panel_ids.is_empty(),"panel_run_registry_available":turns.is_ok(),"approval_registry_available":pending.is_ok(),
        "acp_cache_available":retained.is_ok(),"matched_count":total,
        "note":"各来源为独立时点快照，不同来源不是同一会话：terminal 是 Agent 自报/进程状态；panel_session 是本应用轮次/ACP 已确认事实；swarm_member/galaxia 是 Galaxia 群聊与星图的调度状态，不证明模型正输出。unknown/not_connected 或查无记录均不能推断空闲。时间为观察时刻或最后已知变更时刻，不代表持续进展。"
    });
    let (out, count, truncated) = serialize_bounded_json_list(
        base.as_object().unwrap().clone(),
        "agents",
        Some("returned_count"),
        &rows,
        total > rows.len(),
        false,
        MAX_TOOL_OUTPUT_CHARS,
    );
    let summary = format!(
        "Agent 状态：匹配 {total} 条，返回 {count} 条{}；Herdr {herdr_status}",
        if truncated { "（已截断）" } else { "" }
    );
    Ok((out, summary))
}
