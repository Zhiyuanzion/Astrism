//! Associate one panel chat with its native files. A title by itself never
//! establishes identity. Never write to an agent's own transcript store.
use super::{home_dir, peek_history, AgentChatSession, HistorySession};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::Path;

#[derive(Clone, Debug, Default)]
pub(super) struct Origin {
    pub hub_panel: bool,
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

fn claude_root(row: &HistorySession) -> bool {
    row.agent == "claude"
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
        if row.agent != "claude" {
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
    chat.agent == "codex"
        && chat.id.starts_with("chat-")
        && chat
            .agent_session_id
            .as_deref()
            .is_some_and(|id| id.starts_with("hub-"))
}

fn recover_id(
    chat: &AgentChatSession,
    all: &[AgentChatSession],
    rows: &[HistorySession],
) -> Option<String> {
    let row = unique(rows.iter().filter(|row| {
        row.origin.hub_panel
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

#[cfg(test)]
mod tests {
    use super::super::{group_members, read_history_head};
    use super::*;
    use serde_json::json;

    fn claude(id: &str, title: &str, ts: u64, extra: Value) -> HistorySession {
        let mut message = json!({"type":"user","message":{"content":title},"sessionId":id,"cwd":"D:/project",
            "timestamp":ts,"entrypoint":"sdk-cli","promptSource":"sdk","uuid":format!("msg-{id}"),"isSidechain":false});
        message
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        read_history_head(
            message.to_string().as_bytes(),
            Path::new(&format!("project/{id}.jsonl")),
            "claude",
            (ts + 2_000) as u128,
        )
        .unwrap()
    }

    fn launch(agent: &str, id: &str) -> AgentChatSession {
        AgentChatSession {
            id: "chat-stable".into(),
            agent: agent.into(),
            agent_session_id: Some(id.into()),
            cwd: "d:\\project".into(),
            title: "整理结果".into(),
            created_ms: 1_800_000_000_000,
            updated_ms: 1_800_000_030_000,
            ..Default::default()
        }
    }

    #[test]
    fn sidechains_require_an_unambiguous_native_parent() {
        let ts = launch("claude", "a").created_ms;
        let a = claude("a", "相同", ts, json!({}));
        let b = claude("b", "相同", ts, json!({}));
        let mut user_copy = claude("copy", "相同", ts, json!({"parentUuid":"msg-a"}));
        user_copy.path = "project/copy.jsonl".into();
        let explicit = claude("explicit", "任务", ts, json!({"parentSessionId":"a"}));
        let by_message = claude(
            "x",
            "任务",
            ts,
            json!({"isSidechain":true,"agentId":"review","parentUuid":"msg-b"}),
        );
        let mut shared = claude(
            "a",
            "任务",
            ts,
            json!({"isSidechain":true,"agentId":"worker"}),
        );
        shared.path = "project/agent-worker.jsonl".into();
        let mut other = by_message.clone();
        other.path = "another/agent-x.jsonl".into();
        let roots = group_members(vec![
            a.clone(),
            b.clone(),
            explicit,
            by_message.clone(),
            shared,
            user_copy,
            other,
        ]);
        assert_eq!(roots.len(), 4);
        assert_eq!(roots[0].children.len(), 2);
        assert_eq!(roots[1].children[0].member_name.as_deref(), Some("review"));
        let fork = claude("fork", "相同", ts, json!({"uuid":"msg-b"}));
        assert_eq!(group_members(vec![b, fork, by_message]).len(), 3);
    }

    #[test]
    fn legacy_claude_continuation_preserves_the_first_record_and_native_workflow() {
        let chat = launch("claude", "latest");
        let ts = chat.created_ms;
        let start = claude("first", "整理结果", ts + 1_000, json!({}));
        let mut last = claude("latest", "继续", ts + 18_000, json!({}));
        last.updated_at = ts + 29_000;
        let mut child = claude(
            "latest",
            "核对",
            ts + 21_000,
            json!({"isSidechain":true,"agentId":"worker"}),
        );
        child.path = "project/latest/subagents/workflows/wf-1/agent-w.jsonl".into();
        let old = claude("independent", "整理结果", ts - 1_000_000, json!({}));
        let original = vec![last, child, start, old];
        let mut rows = original.clone();
        let mut chats = vec![chat];
        link_managed(&mut rows, &mut chats);
        assert_eq!(chats[0].prior_session_id.as_deref(), Some("first"));
        let roots = group_members(rows);
        assert_eq!(roots.len(), 2);
        assert_eq!(roots[0].managed_id.as_deref(), Some("chat-stable"));
        assert_eq!(roots[0].children.len(), 2);
        assert_eq!(roots[0].children[1].session_id, "first");
        assert_eq!(roots[0].children[1].path, "project/first.jsonl");
        assert_eq!(roots[1].session_id, "independent");

        chats[0].title = "用户改名".into();
        let mut reloaded: Vec<AgentChatSession> = serde_json::from_value(json!(chats)).unwrap();
        let mut rows = original;
        link_managed(&mut rows, &mut reloaded);
        let roots = group_members(rows);
        assert_eq!(roots[0].children[1].session_id, "first");
        assert_eq!(roots.len(), 2);
    }

    #[test]
    fn independent_or_ambiguous_claude_sessions_stay_separate() {
        let chat = launch("claude", "latest");
        let ts = chat.created_ms;
        let start = claude("first", "整理结果", ts + 1_000, json!({}));
        let last = claude("latest", "继续", ts + 18_000, json!({}));
        let mut also_owned = launch("claude", "first");
        also_owned.id = "chat-other".into();
        let mut off_project = start.clone();
        off_project.cwd = "D:/other".into();
        let mut off_time = start.clone();
        off_time.updated_at = ts + 20_000;
        let mut non_sdk = start.clone();
        non_sdk.origin.sdk = false;
        for (mut rows, mut owners) in [
            (
                vec![last.clone(), start.clone()],
                vec![chat.clone(), also_owned],
            ),
            (vec![last.clone(), off_project], vec![chat.clone()]),
            (vec![last.clone(), off_time], vec![chat.clone()]),
            (vec![last.clone(), non_sdk], vec![chat.clone()]),
            (
                vec![
                    last,
                    start.clone(),
                    claude("third", "整理结果", ts + 1_500, json!({})),
                ],
                vec![chat.clone()],
            ),
            (
                vec![claude("latest", "整理结果", ts + 18_000, json!({})), start],
                vec![chat],
            ),
        ] {
            let n = rows.len();
            link_managed(&mut rows, &mut owners);
            assert_eq!(group_members(rows).len(), n);
        }
    }

    #[test]
    fn sidecar_titles_do_not_change_native_identity() {
        let mut row = claude(
            "shared",
            "initial",
            1_800_000_000_000,
            json!({"isSidechain":true,"agentId":"worker"}),
        );
        let meta =
            json!({"agentType":"workflow-subagent","description":"核对表格","sessionId":"other"});
        apply_claude_label(&mut row, &meta);
        assert_eq!(row.member_name.as_deref(), Some("工作流"));
        assert_eq!(row.title, "核对表格");
        assert_eq!(row.session_id, "shared");
        apply_claude_label(&mut row, &json!({"description":"  "}));
        assert_eq!(row.title, "核对表格");
    }

    #[test]
    fn only_recover_one_unclaimed_panel_codex_launch() {
        let chat = launch("codex", "hub-temp");
        let raw = format!(
            "{}\n{}\n",
            json!({"type":"session_meta","payload":{"id":"native","cwd":"D:/project",
                "timestamp":chat.created_ms+2_000,"originator":"hub_panel"}}),
            json!({"type":"response_item","payload":{"type":"message","role":"user",
                "content":[{"type":"input_text","text":"整理结果"}]}})
        );
        let row = read_history_head(
            raw.as_bytes(),
            Path::new("rollout-native.jsonl"),
            "codex",
            0,
        )
        .unwrap();
        let recover =
            |rows: &[HistorySession]| recover_id(&chat, std::slice::from_ref(&chat), rows);
        assert_eq!(
            recover(std::slice::from_ref(&row)).as_deref(),
            Some("native")
        );
        let mut duplicate = row.clone();
        duplicate.session_id = "also".into();
        assert!(recover(&[row.clone(), duplicate]).is_none());
        for mode in 0..5 {
            let mut copy = row.clone();
            match mode {
                0 => copy.origin.hub_panel = false,
                1 => copy.created_at += 20_000,
                2 => copy.forked_from = Some("elsewhere".into()),
                3 => copy.parent_thread = Some("parent".into()),
                _ => copy.title = "其他任务".into(),
            }
            assert!(recover(&[copy]).is_none());
        }
        let mut other = launch("codex", "native");
        other.id = "chat-other".into();
        assert!(recover_id(
            &chat,
            &[chat.clone(), other.clone()],
            std::slice::from_ref(&row)
        )
        .is_none());
        other.agent_session_id = Some("hub-other".into());
        assert!(recover_id(&chat, &[chat.clone(), other], &[row]).is_none());
    }
}
