//! One-time lookup for summaries saved before external usage was recorded.
//! Keep source IDs and all transcript content out of the trace store.
use super::{AgentChatSession, AppState, ContextParts, ExternalUsageTrace, TurnTrace, TURN_TRACES};
use crate::commands::transcripts;
use crate::plugins::gateway::{self, external_usage::accumulate_pi_usage, UsageRecord};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::path::Path;

pub(super) async fn recover(state: &AppState) {
    let pending: Vec<_> = TURN_TRACES
        .lock()
        .ok()
        .map(|mut traces| {
            traces
                .iter_mut()
                .filter(|t| {
                    !t.usage_checked
                        && t.finished_at_ms.is_some()
                        && t.requests.is_empty()
                        && t.caller == "chat"
                        && !crate::commands::agents::adapter_for(&t.canonical_agent).in_process_runtime()
                        && ((t.archived && t.external_usage.is_none())
                            || (crate::commands::agents::adapter_for(&t.canonical_agent).refills_missing_usage_parts()
                                && t.external_usage.as_ref().is_some_and(|u| u.parts.is_none())))
                })
                .map(|t| {
                    t.usage_checked = true;
                    TurnTrace {
                        id: t.id.clone(),
                        session_id: t.session_id.clone(),
                        archived: t.archived,
                        canonical_agent: t.canonical_agent.clone(),
                        started_at_ms: t.started_at_ms,
                        finished_at_ms: t.finished_at_ms,
                        ..Default::default()
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    if pending.is_empty() {
        return;
    }
    let path = gateway::usage_path(state);
    let sessions = state.agent_sessions.read().await.clone();
    let _ = tokio::task::spawn_blocking(move || {
        let records = if pending.iter().any(|t| t.archived) {
            gateway::read_all_records(&path).unwrap_or_default()
        } else {
            Vec::new()
        };
        let mut found = resolve(&pending, &records, &sessions);
        if let Ok(mut traces) = TURN_TRACES.lock() {
            for row in traces.iter_mut() {
                let Some(mut stats) = found.remove(&row.id) else {
                    continue;
                };
                if let Some(current) = &mut row.external_usage {
                    current.parts = stats.parts;
                } else {
                    stats.recovered = row.archived;
                    row.external_usage = Some(stats);
                }
            }
        }
    })
    .await;
}

fn resolve(
    traces: &[TurnTrace],
    records: &[UsageRecord],
    sessions: &[AgentChatSession],
) -> HashMap<String, ExternalUsageTrace> {
    let mut found = HashMap::new();
    let mut by_session = HashMap::<&str, Vec<&TurnTrace>>::new();
    for t in traces {
        if !t.archived {
            by_session.entry(&t.session_id).or_default().push(t);
            continue;
        }
        let Some(end) = t.finished_at_ms else {
            continue;
        };
        // ExternalTurn starts inside the trace. Its elapsed time is truncated
        // to milliseconds, so the endpoint can differ by one clock tick.
        let mut candidates = records.iter().filter(|r| {
            r.agent == t.canonical_agent
                && r.provider_id.strip_prefix("external:") == Some(r.agent.as_str())
                && r.time_ms >= t.started_at_ms
                && r.time_ms <= end
                && r.duration_ms
                    .is_some_and(|d| r.time_ms.saturating_add(d) <= end.saturating_add(1))
        });
        let Some(record) = candidates.next() else {
            continue;
        };
        if candidates.next().is_some() || record.session.is_empty() {
            continue;
        }
        if traces.iter().any(|other| {
            other.archived
                && other.id != t.id
                && other.canonical_agent == t.canonical_agent
                && other.started_at_ms <= record.time_ms
                && other
                    .finished_at_ms
                    .is_some_and(|finish| record.time_ms <= finish)
        }) {
            continue;
        }
        if let Some(usage) = ExternalUsageTrace::from_result(&json!({"turn_usage":{
            "input":record.input,"cached":record.cached,"output":record.output
        }})) {
            found.insert(t.id.clone(), usage);
        }
        if crate::commands::agents::adapter_for(&record.agent).groups_external_usage_by_session() {
            by_session.entry(&record.session).or_default().push(t);
        }
    }
    for (id, rows) in by_session {
        let Some(session) = sessions.iter().find(|s| s.id == id) else {
            continue;
        };
        let Some(sid) = session
            .agent_session_id
            .as_deref()
            .filter(|v| !v.is_empty())
        else {
            continue;
        };
        if rows.iter().any(|t| t.canonical_agent != session.agent) {
            continue;
        }
        let paths = transcripts::pi_session_paths(&session.agent, &session.cwd, sid);
        if let [path] = paths.as_slice() {
            if let Some(usage) = pi_turns(path, sid, &rows) {
                found.extend(usage);
            }
        }
    }
    found
}

fn pi_turns(
    path: &Path,
    sid: &str,
    traces: &[&TurnTrace],
) -> Option<HashMap<String, ExternalUsageTrace>> {
    let file = std::fs::File::open(path).ok()?;
    let mut reader = BufReader::new(file).lines();
    let header = reader
        .by_ref()
        .take(4)
        .filter_map(|line| serde_json::from_str::<Value>(&line.ok()?).ok())
        .find(|event| event["type"] == "session")?;
    if header["id"] != sid {
        return None;
    }
    // During a live session the counters come from ACP. Only inspect the
    // tail for the last request's category breakdown, never replay history.
    let historic = traces.iter().any(|t| t.archived);
    let lines: Box<dyn Iterator<Item = std::io::Result<String>>> = if historic {
        Box::new(reader)
    } else {
        let tail = transcripts::read_tail(path, 1024 * 1024).ok()?;
        Box::new(std::io::Cursor::new(tail).lines())
    };
    let mut turns = HashMap::<&str, (usize, Value, Option<ContextParts>)>::new();
    for line in lines {
        let Ok(event) = serde_json::from_str::<Value>(&line.ok()?) else {
            continue;
        };
        if event["type"] != "message" {
            continue;
        }
        let msg = &event["message"];
        let Some(at) = msg["timestamp"].as_u64() else {
            continue;
        };
        let mut within = traces
            .iter()
            .filter(|t| t.started_at_ms <= at && t.finished_at_ms.is_some_and(|end| at <= end));
        let Some(row) = within.next() else { continue };
        if within.next().is_some() {
            return None;
        }
        let (users, total, parts) = turns.entry(&row.id).or_default();
        match msg["role"].as_str() {
            Some("user") => *users += 1,
            Some("assistant")
                if (*users == 1 || !row.archived) && msg["usage"]["input"].is_u64() =>
            {
                accumulate_pi_usage(total, &msg["usage"]);
                *parts = ContextParts::from_snapshot(&msg["contextSnapshot"]);
            }
            _ => {}
        }
    }
    Some(
        turns
            .into_iter()
            .filter_map(|(id, (users, usage, parts))| {
                if users > 1 || !usage["last_input"].is_u64() {
                    return None;
                }
                let mut snapshot = ExternalUsageTrace::from_result(&json!({"turn_usage":usage}))?;
                snapshot.parts = parts;
                Some((id.to_owned(), snapshot))
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn snapshot_checks_session_turn_and_inclusive_tool_count() {
        let mut file = tempfile::NamedTempFile::new().unwrap();
        for row in [
            json!({"type":"title"}),
            json!({"type":"session","id":"s"}),
            json!({"type":"message","message":{"timestamp":90,"role":"assistant","usage":{"input":9999}}}),
            json!({"type":"message","message":{"timestamp":102,"role":"user"}}),
            json!({"type":"message","message":{"timestamp":108,"role":"assistant","usage":{
                "input":12,"cacheRead":100,"cacheWrite":0,"output":4
            }}}),
            json!({"type":"message","message":{"timestamp":110,"role":"assistant","usage":{
                "input":16,"cacheRead":110,"cacheWrite":0,"output":2
            },"contextSnapshot":{"promptTokens":126,"nonMessageTokens":36,"toolSchemaTokens":20}}}),
        ] {
            writeln!(file, "{row}").unwrap();
        }
        let mut t = TurnTrace {
            id: "t".into(),
            archived: true,
            started_at_ms: 100,
            finished_at_ms: Some(111),
            ..Default::default()
        };
        assert!(pi_turns(file.path(), "wrong", &[&t]).is_none());
        let recent = pi_turns(file.path(), "s", &[&t]).unwrap();
        assert_eq!(recent["t"].context_tokens, Some(126));
        assert_eq!(recent["t"].input_tokens, Some(238));
        let p = recent["t"].parts.as_ref().unwrap();
        assert_eq!((p.messages, p.tools, p.other), (90, 20, 16));
        t.archived = false;
        assert_eq!(
            pi_turns(file.path(), "s", &[&t]).unwrap()["t"]
                .parts
                .as_ref()
                .unwrap()
                .tools,
            20
        );
        assert!(pi_turns(file.path(), "s", &[&t, &t]).is_none());
        assert!(ContextParts::from_snapshot(
            &json!({"promptTokens":8,"nonMessageTokens":42,"toolSchemaTokens":9})
        )
        .is_none());
    }

    #[test]
    fn ambiguous_or_unrelated_usage_is_ignored() {
        let t = TurnTrace {
            id: "a".into(),
            archived: true,
            canonical_agent: "custom".into(),
            started_at_ms: 100,
            finished_at_ms: Some(200),
            ..Default::default()
        };
        let record: UsageRecord = serde_json::from_value(json!({
            "agent":"custom","session":"chat-1","time_ms":101,"duration_ms":98,
            "provider_id":"external:custom","model":"fixture","route":"cli","input":123
        }))
        .unwrap();
        assert_eq!(
            resolve(&[t.clone()], &[record.clone()], &[])["a"].input_tokens,
            Some(123)
        );
        assert!(resolve(&[t.clone()], &[record.clone(), record.clone()], &[]).is_empty());
        assert!(resolve(
            &[t],
            &[UsageRecord {
                time_ms: 45,
                ..record
            }],
            &[]
        )
        .is_empty());
    }
}
