#[derive(Default)]
pub struct SourceDigest {
    pub nexus_msgs: Vec<(String, String, u64)>,
    pub swarm_msgs: Vec<(String, String, u64)>,
    pub rollout_snippets: Vec<(String, String, u64)>,
    pub agent_signals: Vec<AgentSignalSnapshot>,
    pub scanned_rollout_sessions: usize,
    pub legacy_memories: Vec<StellaMemory>,
    pub brain_model: String,
    pub watermark_ms: u64,
    pub native_watermark_ms: u64,
    pub time_zone: String,
    pub incomplete_rollout: bool,
}

pub fn user_snippets(
    turns: &[HerdrTurn],
    agent: &str,
    fallback_ms: u64,
    after: u64,
    snippets: &mut Vec<(String, String, u64)>,
) -> Option<String> {
    let mut latest = None;
    for turn in turns.iter().filter(|t| t.role == "user") {
        let timestamp = turn
            .timestamp
            .as_deref()
            .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
            .and_then(|t| u64::try_from(t.timestamp_millis()).ok())
            .unwrap_or(fallback_ms);
        let text = turn
            .blocks
            .iter()
            .filter(|b| b.block_type == "text")
            .filter_map(|b| b.text.as_deref())
            .collect::<Vec<_>>()
            .join("\n");
        let clean = strip_injected_memory_blocks(&text);
        if clean.trim().is_empty() {
            continue;
        }
        latest = Some(truncate_chars(&clean, 140));
        if timestamp > after {
            snippets.push((format!("{agent}:user"), clean, timestamp));
        }
    }
    latest
}

pub fn record_signal(
    map: &mut BTreeMap<String, AgentSignalSnapshot>,
    agent: &str,
    title: &str,
    cwd: &str,
    updated: u64,
    excerpt: &str,
) {
    let entry = map
        .entry(agent.to_owned())
        .or_insert_with(|| AgentSignalSnapshot {
            agent: agent.to_owned(),
            ..Default::default()
        });
    entry.session_count += 1;
    if entry.session_count == 1 || updated > entry.latest_at_ms {
        entry.latest_title = title.to_owned();
        entry.latest_cwd = cwd.to_owned();
        entry.latest_at_ms = updated;
        entry.excerpt = truncate_chars(&strip_injected_memory_blocks(excerpt), 140);
    }
}
