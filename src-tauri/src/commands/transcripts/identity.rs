//! Associate one panel chat with its native files. A title by itself never
//! establishes identity. Never write to an agent's own transcript store.
use super::{home_dir, peek_history, AgentChatSession, HistorySession};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::Path;

#[derive(Clone, Debug, Default)]
pub(super) struct Origin {
    pub astrism: bool,
    pub sidechain: bool,
    sdk: bool,
    parent_uuid: Option<String>,
    messages: Vec<String>,
}

impl Origin {
    pub fn observe_claude(&mut self, value: &Value) {
        self.sdk |= value["entrypoint"] == "sdk-cli" && value["promptSource"] == "sdk";
        self.sidechain |= value["isSidechain"] == true;
        if self.sidechain && self.parent_uuid.is_none() {
            self.parent_uuid = value["parentUuid"]
                .as_str()
                .filter(|id| !id.is_empty())
                .map(str::to_owned);
        }
        if let Some(id) = value["uuid"].as_str().filter(|id| !id.is_empty()) {
            self.messages.push(id.to_owned());
        }
    }
}

// The sidecar holds the display description. It does not establish
// ownership and may be absent while a new worker starts.
pub(super) fn read_claude_label(row: &mut HistorySession, path: &Path) {
    let meta_path = path.with_extension("meta.json");
    let Ok(info) = std::fs::symlink_metadata(&meta_path) else {
        return;
    };
    if !info.is_file() || info.len() > 64 * 1024 {
        return;
    }
    let Ok(bytes) = std::fs::read(meta_path) else {
        return;
    };
    let Ok(meta) = serde_json::from_slice::<Value>(&bytes) else {
        return;
    };
    apply_claude_label(row, &meta);
}

fn apply_claude_label(row: &mut HistorySession, meta: &Value) {
    let Some(text) = meta["description"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
    else {
        return;
    };
    row.title = super::title_from_text(text);
    row.member_name = match meta["agentType"].as_str() {
        Some("workflow-subagent") => Some("工作流".into()),
        Some(kind) if !kind.trim().is_empty() => Some(super::title_from_text(kind)),
        _ => None,
    };
}

fn is_claude_format(row: &HistorySession) -> bool {
    super::session_format_for_path(Path::new(&row.path)).as_deref() == Some("claude")
}

fn claude_root(row: &HistorySession) -> bool {
    is_claude_format(row)
        && !row.origin.sidechain
        && Path::new(&row.path).file_stem().and_then(|s| s.to_str()) == Some(&row.session_id)
}

// Some versions store sidechains beside the root. Keep UUIDs and session
// IDs in distinct namespaces and never follow a link into another project.
#[derive(Default)]
pub(super) struct ClaudeParents<'a> {
    sessions: HashMap<(&'a Path, &'a str), usize>,
    messages: HashMap<(&'a Path, &'a str), Option<usize>>,
}

impl<'a> ClaudeParents<'a> {
    pub fn index(rows: &'a [HistorySession]) -> Self {
        let mut index = Self::default();
        for (i, row) in rows.iter().enumerate().filter(|(_, r)| claude_root(r)) {
            let Some(dir) = Path::new(&row.path).parent() else {
                continue;
            };
            index.sessions.insert((dir, &row.session_id), i);
            for uuid in &row.origin.messages {
                // A copied message can occur in multiple forks.
                index
                    .messages
                    .entry((dir, uuid))
                    .and_modify(|hit| *hit = None)
                    .or_insert(Some(i));
            }
        }
        index
    }

    pub fn parent(&self, row: &HistorySession) -> Option<usize> {
        if !is_claude_format(row) {
            return None;
        }
        let dir = Path::new(&row.path).parent()?;
        if let Some(id) = row
            .parent_thread
            .as_deref()
            .filter(|id| *id != row.session_id)
        {
            return self.sessions.get(&(dir, id)).copied();
        }
        if !row.origin.sidechain {
            return None;
        }
        self.sessions
            .get(&(dir, &row.session_id))
            .copied()
            .or_else(|| {
                let parent = row.origin.parent_uuid.as_deref()?;
                self.messages.get(&(dir, parent)).copied().flatten()
            })
    }
}

fn unique<I: Iterator>(mut items: I) -> Option<I::Item> {
    let one = items.next()?;
    items.next().is_none().then_some(one)
}

fn same_launch(chat: &AgentChatSession, row: &HistorySession) -> bool {
    row.agent == chat.agent
        && row.parent_thread.is_none()
        && row.created_at >= chat.created_ms
        && row.created_at - chat.created_ms <= 15_000
        && !chat.cwd.is_empty()
        && chat
            .cwd
            .replace('\\', "/")
            .eq_ignore_ascii_case(&row.cwd.replace('\\', "/"))
        && !chat.title.is_empty()
        && chat.title != "未命名会话"
        && chat.title == row.title
}

// Before IDs were saved on startup a cancelled first Claude turn left its
// original file behind. A later "continue" then became the registry owner.
// Only attach the unclaimed, uniquely anchored first run. Retain its own
// path, ID and any children for independent lazy reading.
pub(in crate::commands) fn link_managed(
    rows: &mut [HistorySession],
    chats: &mut [AgentChatSession],
) {
    if chats.is_empty() {
        return;
    }
    let owners: HashMap<_, _> = chats
        .iter()
        .enumerate()
        .filter_map(|(i, chat)| Some(((chat.agent.as_str(), chat.agent_session_id.as_deref()?), i)))
        .collect();
    for row in rows.iter_mut() {
        if let Some(&owner) = owners.get(&(row.agent.as_str(), row.session_id.as_str())) {
            row.managed_id = Some(chats[owner].id.clone());
        }
    }

    let mut discovered = Vec::new();
    for root in 0..rows.len() {
        let current = &rows[root];
        if !claude_root(current) || current.parent_thread.is_some() {
            continue;
        }
        let Some(&owner) = owners.get(&("claude", &current.session_id)) else {
            continue;
        };
        let chat = &chats[owner];
        let prior = chat.prior_session_id.as_deref();
        if prior.is_none()
            && (!current.origin.sdk
                || current.created_at > chat.updated_ms
                || current.title == chat.title
                || !matches!(
                    current.title.to_ascii_lowercase().as_str(),
                    "继续" | "continue"
                ))
        {
            continue;
        }
        let candidate = unique(
            rows.iter()
                .enumerate()
                .filter(|(_, row)| {
                    if !claude_root(row)
                        || row.managed_id.is_some()
                        || row.parent_thread.is_some()
                        || Path::new(&row.path).parent() != Path::new(&current.path).parent()
                    {
                        return false;
                    }
                    if let Some(id) = prior {
                        return row.session_id == id;
                    }
                    row.origin.sdk
                        && row.model == current.model
                        && same_launch(chat, row)
                        && row.updated_at >= row.created_at
                        && row.updated_at <= current.created_at
                        && current.created_at - row.updated_at <= 60_000
                })
                .map(|(idx, _)| idx),
        );
        if let Some(idx) = candidate {
            if prior.is_none() {
                if chats.iter().filter(|c| same_launch(c, &rows[idx])).count() != 1 {
                    continue;
                }
                discovered.push((owner, rows[idx].session_id.clone()));
            }
            rows[idx].parent_thread = Some(current.session_id.clone());
            rows[idx].member_name = Some("较早的会话记录".into());
        }
    }
    // The next normal registry write (including rename) saves the recovered
    // native ID. Merely browsing history never rewrites a file.
    for (owner, id) in discovered {
        chats[owner].prior_session_id = Some(id);
    }
}

fn pending(chat: &AgentChatSession) -> bool {
    crate::commands::agents::adapter_for(&chat.agent).is_pending_history_chat(chat)
}

fn recover_id(
    chat: &AgentChatSession,
    all: &[AgentChatSession],
    rows: &[HistorySession],
) -> Option<String> {
    let row = unique(rows.iter().filter(|row| {
        row.origin.astrism
            && row.history_base.is_none()
            && row.forked_from.is_none()
            && same_launch(chat, row)
            && !row.session_id.is_empty()
            && !all.iter().any(|s| {
                s.agent == row.agent && s.agent_session_id.as_ref() == Some(&row.session_id)
            })
    }))?;
    unique(all.iter().filter(|c| pending(c) && same_launch(c, row)))?;
    Some(row.session_id.clone())
}

// Only on loading a legacy registry, and only look in the launch minute(s).
// Never infer the target of an in-flight or already bound conversation.
pub(in crate::commands) fn recover_pending_codex(chats: &mut [AgentChatSession]) {
    if !chats.iter().any(pending) {
        return;
    }
    let Some(home) = home_dir() else { return };
    let root = home.join(".codex/sessions");
    let mut minutes = HashSet::new();
    for chat in chats.iter().filter(|s| pending(s)) {
        for ms in [chat.created_ms, chat.created_ms.saturating_add(15_000)] {
            let Some(utc) = chrono::DateTime::from_timestamp_millis(ms as i64) else {
                continue;
            };
            let local = utc.with_timezone(&chrono::Local);
            minutes.insert((
                root.join(local.format("%Y/%m/%d").to_string()),
                local.format("rollout-%Y-%m-%dT%H-%M-").to_string(),
            ));
        }
    }
    let mut rows = Vec::new();
    for (dir, prefix) in minutes {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !entry.file_name().to_string_lossy().starts_with(&prefix)
                || !entry.file_type().is_ok_and(|kind| kind.is_file())
                || path.extension().and_then(|ext| ext.to_str()) != Some("jsonl")
            {
                continue;
            }
            if let Some(row) = peek_history(&path, "codex", 0) {
                rows.push(row);
            }
        }
    }
    for i in 0..chats.len() {
        if !pending(&chats[i]) {
            continue;
        }
        if let Some(id) = recover_id(&chats[i], chats, &rows) {
            chats[i].agent_session_id = Some(id);
        }
    }
}
