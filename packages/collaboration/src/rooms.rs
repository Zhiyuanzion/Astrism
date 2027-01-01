//! Message numbering, status and empty-turn recovery for group chats and tasks.
use super::{agents::canonical_agent, GalaxiaMessage, GalaxiaRoom, StellaState};
use serde_json::{json, Value};
use std::collections::{HashMap,HashSet};
use std::fs;
pub fn format_ref_id(seq: u32) -> String {
    format!("#{seq}")
}

pub fn normalize_post_kind(raw: &str) -> String {
    let kind = raw.trim().to_lowercase();
    if kind.is_empty() {
        "message".into()
    } else {
        kind
    }
}

pub fn normalize_refs(refs: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::new();
    refs.into_iter()
        .map(|reference| reference.trim().to_string())
        .filter(|reference| !reference.is_empty() && seen.insert(reference.clone()))
        .collect()
}

pub fn next_message_seq(messages: &[GalaxiaMessage]) -> u32 {
    messages
        .iter()
        .enumerate()
        .map(|(i, message)| message.seq.unwrap_or((i + 1) as u32))
        .max()
        .unwrap_or(0)
        .saturating_add(1)
}

pub fn message_ref_label(msg: &GalaxiaMessage, fallback_idx: Option<usize>) -> Option<String> {
    msg.seq
        .map(format_ref_id)
        .or_else(|| fallback_idx.map(|i| format_ref_id((i + 1) as u32)))
        .or_else(|| (!msg.id.trim().is_empty()).then(|| msg.id.clone()))
}

pub fn latest_room_ref(room: &GalaxiaRoom) -> Option<String> {
    let (idx, message) = room.messages.iter().enumerate().next_back()?;
    message_ref_label(message, Some(idx))
}

pub fn push_room_message(
    room: &mut GalaxiaRoom,
    mut msg: GalaxiaMessage,
) -> (String, u32, String) {
    let seq = msg.seq.unwrap_or_else(|| next_message_seq(&room.messages));
    msg.seq = Some(seq);
    msg.kind = normalize_post_kind(&msg.kind);
    msg.refs = normalize_refs(msg.refs);
    let id = msg.id.clone();
    room.messages.push(msg);
    (id, seq, format_ref_id(seq))
}

#[derive(Debug, Clone, Default)]
pub struct EmptyTurnNudgeTracker {
    nudged_keys: HashSet<String>,
}

impl EmptyTurnNudgeTracker {
    pub fn is_output_empty(output: &str) -> bool {
        output.trim().is_empty()
    }

    pub fn should_nudge(&mut self, key: &str, output: &str) -> bool {
        if !Self::is_output_empty(output) {
            return false;
        }
        self.nudged_keys.insert(key.to_string())
    }
}

pub fn build_empty_turn_nudge_prompt(original_prompt: &str, role_or_name: &str) -> String {
    format!(
        "{original_prompt}\n\n{role_or_name}，上一轮没有返回可用输出或交付物。请给出具体产出，或明确说明阻塞原因。"
    )
}
pub fn galaxia_room_mut<'a>(nexus: &'a mut StellaState, id: &str) -> Result<&'a mut GalaxiaRoom, String> {
    nexus.swarm_rooms
        .iter_mut()
        .find(|room| room.id == id)
        .ok_or_else(|| "找不到 Galaxia 群聊".to_string())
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
pub fn room_rows(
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
pub fn normalize_cwd(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let resolved = fs::canonicalize(trimmed)
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| trimmed.to_string());
    let without_verbatim = if let Some(rest) = resolved.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = resolved.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        resolved
    };
    let mut slashed = without_verbatim.replace('\\', "/");
    while slashed.len() > 1 && slashed.ends_with('/') {
        let bytes = slashed.as_bytes();
        if bytes.len() == 3 && bytes[1] == b':' && bytes[2] == b'/' {
            break;
        }
        slashed.pop();
    }
    #[cfg(windows)]
    {
        slashed = slashed.to_lowercase();
    }
    slashed
}
