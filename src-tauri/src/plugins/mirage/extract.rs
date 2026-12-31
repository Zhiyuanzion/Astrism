use super::*;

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
}

pub fn user_snippets(
    turns: &[HerdrTurn],
    agent: &str,
    fallback_ms: u64,
    after: u64,
    snippets: &mut Vec<(String, String, u64)>,
) -> Option<String> {
    let mut latest = None;
    for turn in turns.iter().rev().filter(|t| t.role == "user").take(6).collect::<Vec<_>>().into_iter().rev() {
        let timestamp = turn.timestamp.as_deref()
            .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
            .and_then(|t| u64::try_from(t.timestamp_millis()).ok())
            .unwrap_or(fallback_ms);
        let text = turn.blocks.iter().filter(|b| b.block_type == "text")
            .filter_map(|b| b.text.as_deref()).collect::<Vec<_>>().join("\n");
        let clean = strip_injected_memory_blocks(&text);
        if clean.len() < 8 { continue; }
        latest = Some(truncate_chars(&clean, 140));
        if timestamp > after {
            snippets.push((format!("{agent}:user"), truncate_chars(&clean, 240), timestamp));
        }
    }
    latest
}

pub fn record_signal(map: &mut BTreeMap<String, AgentSignalSnapshot>, agent: &str,
    title: &str, cwd: &str, updated: u64, excerpt: &str) {
    let entry = map.entry(agent.to_owned()).or_insert_with(|| AgentSignalSnapshot {
        agent: agent.to_owned(), ..Default::default()
    });
    entry.session_count += 1;
    if entry.session_count == 1 || updated > entry.latest_at_ms {
        entry.latest_title = title.to_owned();
        entry.latest_cwd = cwd.to_owned();
        entry.latest_at_ms = updated;
        entry.excerpt = truncate_chars(&strip_injected_memory_blocks(excerpt), 140);
    }
}

/// Panel and TUI use the same native transcript store. Reuse their existing
/// session metadata and inspect transcripts only when they have changed.
pub fn collect_native_sources(config: &Path, mut sessions: Vec<AgentChatSession>, after: u64,
    prior: Option<&AgentSignalSnapshot>, snippets: &mut Vec<(String, String, u64)>,
    signals: &mut BTreeMap<String, AgentSignalSnapshot>) -> (usize, u64) {
    if let Some(parent) = config.parent() {
        sessions.extend(aureole_agent::tui::sessions(&parent.join("tui_sessions")).unwrap_or_default());
    }
    let mut seen = HashSet::new();
    let mut recent: Vec<_> = sessions.into_iter()
        .filter(|s| aureole_agent::is_native(&s.agent) && seen.insert(s.id.clone()))
        .filter_map(|s| aureole_agent::transcript_modified_ms(config, &s.id).map(|ts| (s, ts)))
        .collect();
    recent.sort_by_key(|(_, ts)| std::cmp::Reverse(*ts));
    let mut scanned = 0;
    let mut watermark = after;
    for (session, timestamp) in recent {
        let mut excerpt = prior.filter(|p| p.latest_at_ms == timestamp)
            .map(|p| p.excerpt.clone()).unwrap_or_default();
        if timestamp > after {
            let turns = aureole_agent::load_turns(config, &session.id);
            if turns.is_empty() { continue; }
            scanned += 1;
            watermark = watermark.max(timestamp);
            if let Some(text) = user_snippets(&turns, "native", timestamp, after, snippets) {
                excerpt = text;
            }
        }
        record_signal(signals, "native", &session.title, &session.cwd, timestamp, &excerpt);
    }
    (scanned, watermark)
}

pub async fn collect_source_digest(state: &AppState, cfg: &PluginConfig, current: &MirageState, force: bool) -> SourceDigest {
    let allow_nexus = is_source_enabled_for_target(cfg, "nexus");
    let allow_swarm = is_source_enabled_for_target(cfg, "swarm");
    let scan_agent_logs = cfg.mirage.scan_agent_logs;
    let source_map = cfg.mirage.source_agents.clone();
    let after = if force { 0 } else { current.last_source_watermark_ms };
    let native_after = if force { 0 } else { current.last_native_watermark_ms };
    let allow_native = scan_agent_logs && is_source_enabled_for_target(cfg, "native");
    let native_sessions: Vec<_> = if allow_native {
        state.agent_sessions.read().await.iter().filter(|s| aureole_agent::is_native(&s.agent)).cloned().collect()
    } else { Vec::new() };
    let config = state.config_path.clone();
    let prior_native = current.agent_signals.iter().find(|s| s.agent == "native").cloned();

    let (nexus_msgs, swarm_msgs, legacy_memories, brain_model, mut watermark_ms) = {
        let nexus = state.stella_state.read().await;
        let mut max_ts = 0u64;
        let nexus_msgs: Vec<(String, String, u64)> = if allow_nexus {
            nexus
                .messages
                .iter()
                .rev()
                .take(30)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .filter(|m| m.role == "user")
                .filter_map(|m| {
                    max_ts = max_ts.max(m.timestamp_ms);
                    if m.timestamp_ms <= after { return None; }
                    let clean = strip_injected_memory_blocks(&m.content);
                    if clean.is_empty() {
                        return None;
                    }
                    Some((m.role.clone(), truncate_chars(&clean, 280), m.timestamp_ms))
                })
                .collect()
        } else {
            Vec::new()
        };

        let mut swarm_all: Vec<(String, String, u64)> = Vec::new();
        if allow_swarm {
            for room in &nexus.swarm_rooms {
                for msg in room.messages.iter().rev().take(8) {
                    if msg.sender_type != "user" {
                        continue;
                    }
                    max_ts = max_ts.max(msg.timestamp_ms);
                    if msg.timestamp_ms <= after {
                        continue;
                    }
                    let clean = strip_injected_memory_blocks(&msg.content);
                    if clean.is_empty() {
                        continue;
                    }
                    swarm_all.push(("user".to_string(), truncate_chars(&clean, 240), msg.timestamp_ms));
                }
            }
            swarm_all.sort_by_key(|(_, _, ts)| *ts);
            if swarm_all.len() > 24 {
                let drain = swarm_all.len() - 24;
                swarm_all.drain(..drain);
            }
        }

        let legacy = if allow_nexus {
            nexus.memories.iter().filter_map(|mem| {
                max_ts = max_ts.max(mem.created_at_ms);
                (force || mem.created_at_ms > after).then(|| mem.clone())
            }).collect::<Vec<_>>()
        } else {
            Vec::new()
        };

        (
            nexus_msgs,
            swarm_all,
            legacy,
            nexus.brain_model.clone(),
            max_ts,
        )
    };

    let (rollout_snippets, agent_signals, scanned_rollout_sessions, rollout_ts, native_watermark_ms) =
        if scan_agent_logs {
            tokio::task::spawn_blocking(move || {
                let sessions = transcripts::list_history_sessions(None, 24);
                let mut snippets = Vec::new();
                let mut signals_map = BTreeMap::new();
                let mut max_ts = after;
                let mut scanned = 0usize;
                for sess in sessions.into_iter().take(16) {
                    let agent_key = canonical_target_key(&sess.agent);
                    if source_map.get(&agent_key) == Some(&false) { continue; }
                    let mut excerpt = sess.last_message.clone().unwrap_or_default();
                    if sess.updated_at > after {
                        let path = PathBuf::from(&sess.path);
                        let Some((transcript, _page)) =
                            transcripts::load_session_path(&path, Some(10), None)
                        else { continue; };
                        scanned += 1;
                        max_ts = max_ts.max(sess.updated_at);
                        if let Some(text) = user_snippets(&transcript.detail.turns,
                            &agent_key, sess.updated_at, after, &mut snippets) {
                            excerpt = text;
                        }
                    }
                    record_signal(&mut signals_map, &agent_key, &sess.title, &sess.cwd,
                        sess.updated_at, &excerpt);
                }
                let native_ts = if allow_native {
                    let (n, ts) = collect_native_sources(&config, native_sessions, native_after,
                        prior_native.as_ref(), &mut snippets, &mut signals_map);
                    scanned += n;
                    ts
                } else { native_after };
                // Agent sessions are enumerated newest first, but the actual
                // evidence is chronological. Retain the newest snippets.
                snippets.sort_by_key(|(_, _, ts)| *ts);
                if snippets.len() > 36 { let drop_count = snippets.len() - 36; snippets.drain(..drop_count); }
                let mut signals: Vec<_> = signals_map.into_values().collect();
                signals.sort_by_key(|s| std::cmp::Reverse(s.latest_at_ms));
                (snippets, signals, scanned, max_ts, native_ts)
            })
            .await
            .unwrap_or_else(|_| (Vec::new(), Vec::new(), 0, after, native_after))
        } else {
            (Vec::new(), Vec::new(), 0, after, native_after)
        };

    watermark_ms = watermark_ms.max(rollout_ts);

    SourceDigest {
        nexus_msgs,
        swarm_msgs,
        rollout_snippets,
        agent_signals,
        scanned_rollout_sessions,
        legacy_memories,
        brain_model,
        watermark_ms,
        native_watermark_ms,
        time_zone: local_time_zone_offset(),
    }
}

pub fn build_cross_agent_brief(digest: &SourceDigest) -> String {
    let mut lines = Vec::new();
    for sig in digest.agent_signals.iter().take(6) {
        let cwd = if sig.latest_cwd.trim().is_empty() {
            String::new()
        } else {
            format!(" ({})", sig.latest_cwd.trim())
        };
        let detail = if !sig.excerpt.trim().is_empty() {
            sig.excerpt.trim().replace('\n', " ")
        } else {
            sig.latest_title.trim().replace('\n', " ")
        };
        if !detail.is_empty() {
            lines.push(format!(
                "- [{}]{cwd}：{}",
                sig.agent,
                truncate_chars(&detail, 130)
            ));
        }
    }
    if let Some((role, text, _)) = digest.nexus_msgs.last() {
        lines.push(format!(
            "- [stella/{role}]：{}",
            truncate_chars(&text.replace('\n', " "), 120)
        ));
    }
    lines.join("\n")
}

pub struct NoopSink;

impl DeltaSink for NoopSink {
    fn emit<'a>(&'a self, _delta: &'a str, _accumulated: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }
}

#[derive(Deserialize)]
pub struct LlmSynthesisOutput {
    #[serde(default)]
    pub summary_md: String,
    #[serde(default)]
    pub cross_agent_brief: String,
    #[serde(default)]
    pub items: Vec<LlmSynthesisItem>,
    #[serde(default)]
    pub conflicts_resolved: usize,
    #[serde(default)]
    pub note: String,
}

#[derive(Deserialize)]
pub struct LlmSynthesisItem {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub content: String,
    #[serde(default)]
    pub temporal_state: String,
    #[serde(default)]
    pub scope: String,
    #[serde(default)]
    #[allow(dead_code)]
    pub pinned: bool,
    #[serde(default)]
    pub confidence: Option<u8>,
    #[serde(default)]
    pub sources: Vec<String>,
    #[serde(default, alias = "sentAt")]
    pub sent_at: Option<String>,
    #[serde(default, alias = "timeZone")]
    pub time_zone: Option<String>,
}

pub fn extract_json_object(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.starts_with('{') && trimmed.ends_with('}') {
        return Some(trimmed.to_string());
    }
    if let Some(start) = trimmed.find("```") {
        let rest = &trimmed[start + 3..];
        let body = rest.split_once('\n').map(|(_, b)| b).unwrap_or(rest);
        if let Some(end) = body.find("```") {
            let candidate = body[..end].trim();
            if candidate.starts_with('{') && candidate.ends_with('}') {
                return Some(candidate.to_string());
            }
        }
    }
    let first = trimmed.find('{')?;
    let last = trimmed.rfind('}')?;
    if last > first {
        Some(trimmed[first..=last].to_string())
    } else {
        None
    }
}

pub fn sanitize_extraction_error_with_secret(raw: &str, secret: &str) -> String {
    static URL_QUERY_RE: OnceLock<Regex> = OnceLock::new();
    static BEARER_RE: OnceLock<Regex> = OnceLock::new();
    static KEY_PREFIX_RE: OnceLock<Regex> = OnceLock::new();
    static KV_SECRET_RE: OnceLock<Regex> = OnceLock::new();

    let url_query_re = URL_QUERY_RE
        .get_or_init(|| Regex::new(r#"(https?://[^\s"'?#]+)\?[^\s"'#]*"#).expect("valid url regex"));
    let bearer_re = BEARER_RE
        .get_or_init(|| Regex::new(r#"(?i)\b(bearer\s+)[^\s"',;]+"#).expect("valid bearer regex"));
    let key_prefix_re = KEY_PREFIX_RE.get_or_init(|| {
        Regex::new(r"\b(?:sk-[A-Za-z0-9_-]{8,}|AIza[0-9A-Za-z_-]{10,}|gh[pousr]_[A-Za-z0-9]{10,}|xox[baprs]-[A-Za-z0-9-]{10,})\b")
            .expect("valid key prefix regex")
    });
    let kv_secret_re = KV_SECRET_RE.get_or_init(|| {
        Regex::new(
            r#"(?i)\b(api[_-]?key|access[_-]?token|refresh[_-]?token|auth[_-]?token|token|secret|password)\s*[:=]\s*([^\s"',;&}]+)"#,
        )
        .expect("valid kv secret regex")
    });

    let mut text = raw.to_string();
    let trimmed_secret = secret.trim();
    if trimmed_secret.len() >= 8 && trimmed_secret != "magpie" {
        text = text.replace(trimmed_secret, "[REDACTED]");
    }
    text = url_query_re.replace_all(&text, "$1").into_owned();
    text = bearer_re.replace_all(&text, "${1}[REDACTED]").into_owned();
    text = key_prefix_re.replace_all(&text, "[REDACTED]").into_owned();
    text = kv_secret_re.replace_all(&text, "${1}=[REDACTED]").into_owned();

    let single_line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = single_line.chars();
    let truncated: String = chars.by_ref().take(EXTRACTION_ERROR_MAX_CHARS).collect();
    if chars.next().is_some() {
        format!("{}…", truncated.trim_end())
    } else {
        truncated
    }
}

pub struct LlmSynthesisOutcome {
    pub output: Option<LlmSynthesisOutput>,
    pub model_used: String,
    pub primary_model: String,
    pub fallback_model: String,
    pub error: Option<String>,
    pub attempted: bool,
}

impl LlmSynthesisOutcome {
    pub fn skipped() -> Self {
        Self {
            output: None,
            model_used: String::new(),
            primary_model: String::new(),
            fallback_model: String::new(),
            error: None,
            attempted: false,
        }
    }

    pub fn should_advance_watermark(&self) -> bool {
        !self.attempted || self.output.is_some()
    }
}

pub async fn run_llm_with_fallback<F, Fut>(
    primary_model: &str,
    brain_model: &str,
    secret: &str,
    mut run: F,
) -> LlmSynthesisOutcome
where
    F: FnMut(String) -> Fut,
    Fut: std::future::Future<Output = Result<LlmSynthesisOutput, String>>,
{
    let primary = primary_model.trim();
    if primary.is_empty() {
        return LlmSynthesisOutcome::skipped();
    }
    match run(primary.to_string()).await {
        Ok(output) => LlmSynthesisOutcome {
            output: Some(output),
            model_used: primary.to_string(),
            primary_model: primary.to_string(),
            fallback_model: String::new(),
            error: None,
            attempted: true,
        },
        Err(err) => {
            let primary_err = sanitize_extraction_error_with_secret(&err, secret);
            let brain = brain_model.trim();
            if !brain.is_empty() && brain != primary {
                match run(brain.to_string()).await {
                    Ok(output) => LlmSynthesisOutcome {
                        output: Some(output),
                        model_used: brain.to_string(),
                        primary_model: primary.to_string(),
                        fallback_model: brain.to_string(),
                        error: Some(primary_err),
                        attempted: true,
                    },
                    Err(fb_err) => {
                        let fb_clean = sanitize_extraction_error_with_secret(&fb_err, secret);
                        let combined = sanitize_extraction_error_with_secret(
                            &format!("{primary_err}；回退 {brain} 失败: {fb_clean}"),
                            secret,
                        );
                        LlmSynthesisOutcome {
                            output: None,
                            model_used: String::new(),
                            primary_model: primary.to_string(),
                            fallback_model: brain.to_string(),
                            error: Some(combined),
                            attempted: true,
                        }
                    }
                }
            } else {
                LlmSynthesisOutcome {
                    output: None,
                    model_used: String::new(),
                    primary_model: primary.to_string(),
                    fallback_model: String::new(),
                    error: Some(primary_err),
                    attempted: true,
                }
            }
        }
    }
}

pub fn apply_extraction_health(
    health: &mut MirageExtractionHealth,
    outcome: &LlmSynthesisOutcome,
    finished_at_ms: u64,
) {
    if !outcome.attempted {
        return;
    }
    if outcome.output.is_some() && outcome.error.is_none() {
        health.model = outcome.primary_model.clone();
        health.fallback_model.clear();
        health.last_error.clear();
        health.consecutive_failures = 0;
        health.last_succeeded_at_ms = finished_at_ms;
        return;
    }
    if let Some(err) = &outcome.error {
        if health.model != outcome.primary_model {
            health.consecutive_failures = 0;
        }
        health.model = outcome.primary_model.clone();
        health.fallback_model = outcome.fallback_model.clone();
        health.last_error = err.clone();
        health.consecutive_failures = health.consecutive_failures.saturating_add(1);
        health.last_failed_at_ms = finished_at_ms;
        if outcome.output.is_some() {
            health.last_succeeded_at_ms = finished_at_ms;
        }
    }
}

pub async fn try_llm_synthesis(
    state: &AppState,
    model: &str,
    current: &MirageState,
    digest: &SourceDigest,
    config: &Config,
) -> Result<LlmSynthesisOutput, String> {
    if model.trim().is_empty() {
        return Err("未配置可用的合成模型".to_string());
    }
    let secret = crate::plugins::gateway::selected_secret(&state.config.read().await.plugins, model);
    let tz_fallback = if digest.time_zone.trim().is_empty() {
        local_time_zone_offset()
    } else {
        digest.time_zone.trim().to_string()
    };
    let mut raw_logs = String::new();
    if !digest.legacy_memories.is_empty() {
        raw_logs.push_str("### Stella 历史静态记忆\n");
        for m in digest.legacy_memories.iter().take(20) {
            let anchor = format_ts_with_tz(m.created_at_ms, Some(&tz_fallback))
                .map(|t| format!("[事件:{t} {tz_fallback}] "))
                .unwrap_or_default();
            raw_logs.push_str(&format!(
                "- [{}]{} {anchor}{}\n",
                m.tag,
                if m.pinned { "(置顶)" } else { "" },
                truncate_chars(&m.content, 200)
            ));
        }
    }
    if !digest.nexus_msgs.is_empty() {
        raw_logs.push_str("\n### Stella 近期对话\n");
        for (role, text, ts) in &digest.nexus_msgs {
            let anchor = format_ts_with_tz(*ts, Some(&tz_fallback))
                .map(|t| format!("[事件:{t} {tz_fallback}] "))
                .unwrap_or_default();
            raw_logs.push_str(&format!("- [{role}] {anchor}{text}\n"));
        }
    }
    if !digest.swarm_msgs.is_empty() {
        raw_logs.push_str("\n### Galaxia 群聊摘录\n");
        for (src, text, ts) in &digest.swarm_msgs {
            let anchor = format_ts_with_tz(*ts, Some(&tz_fallback))
                .map(|t| format!("[事件:{t} {tz_fallback}] "))
                .unwrap_or_default();
            raw_logs.push_str(&format!("- [{src}] {anchor}{text}\n"));
        }
    }
    if !digest.rollout_snippets.is_empty() {
        raw_logs.push_str("\n### Agent 会话日志摘录\n");
        for (src, text, ts) in &digest.rollout_snippets {
            let anchor = format_ts_with_tz(*ts, Some(&tz_fallback))
                .map(|t| format!("[事件:{t} {tz_fallback}] "))
                .unwrap_or_default();
            raw_logs.push_str(&format!("- [{src}] {anchor}{text}\n"));
        }
    }

    // Send only whole records. Omitted records stay untouched by the delta merge.
    let mut records = Vec::new();
    let mut remaining = 4000usize;
    for item in &current.items {
        if item.is_merged() {
            continue;
        }
        let record = serde_json::to_string(item)
            .map_err(|e| sanitize_extraction_error_with_secret(&format!("序列化已有记忆失败: {e}"), &secret))?;
        let size = record.chars().count() + 1;
        if size <= remaining {
            records.push(record);
            remaining -= size;
        }
    }
    let existing_items_json = format!("[{}]", records.join(","));
    let system_prompt = r#"你是 Mirage 长期记忆整理引擎。
请阅读已有记忆与最新用户发言，只提炼真正值得跨会话长期保留的信息，输出严格 JSON（不要附加多余解释）：
{
  "summary_md": "精炼中文 Markdown 用户背景与长期偏好（<=400字，只写稳定偏好、常用环境与核心长期项目，不写流水账）",
  "items": [
    {
      "id": "可选，沿用已有 id",
      "category": "profile|preference|project|fact",
      "content": "简洁明确的中文长期记忆陈述",
      "temporal_state": "active|planned|completed|expired",
      "confidence": 90,
      "sources": ["nexus", "codex"],
      "sent_at": "源消息事件时间 ISO-8601（与保存时间 created_at_ms/updated_at_ms 区分）",
      "time_zone": "源事件时区，如 +08:00"
    }
  ],
  "conflicts_resolved": 0,
  "note": "一句话总结本轮整理变更"
}
严格规则：
1. items 只返回新增或修改的条目，修改必须沿用原 id，未列出的条目自动保留；不要改动已有置顶条目，也不要自行置顶任何条目。
2. 宁缺毋滥：只沉淀跨会话长期稳定的用户偏好、常用技术栈/环境、核心长期项目背景。没有新的长期信息时，items 返回空数组。
3. 不要把用户一次性的纠错、催促、情绪吐槽或针对单次任务的指令包装成永久「约束/规则」。
4. 严禁记录任何瞬态状态与流水账：包括但不限于 Agent/Stella 的工具清单、能力缺失、模式开关、会话挂载、进程 PID、构建/测试条数、临时 bug 排查过程、单次命令结果。若已有摘要或条目包含此类内容，必须从 summary_md 删除并将对应条目 temporal_state 设为 expired。
5. 若旧计划已完成或过时，将 temporal_state 更新为 completed 或 expired。
6. 严格区分「事件/源消息时间 (sent_at + time_zone)」与「保存时间 (created_at_ms / updated_at_ms)」，尽量保留原始日志中的事件时间锚点。"#;

    let user_prompt = format!(
        "当前保存时间戳(ms): {}（时区: {}）\n\n已有摘要:\n{}\n\n已有条目 JSON:\n{}\n\n待巩固多源日志:\n{}",
        now_ms(),
        tz_fallback,
        truncate_chars(&current.summary_md, 1600),
        truncate_chars(&existing_items_json, 4000),
        truncate_chars(&raw_logs, 7000),
    );

    let messages = vec![
        json!({ "role": "system", "content": system_prompt }),
        json!({ "role": "user", "content": user_prompt }),
    ];

    let reply = if config.synthesis_provider == "magpie" {
        chat(state, model, None, messages, &NoopSink).await
            .map_err(|e| sanitize_extraction_error_with_secret(&e, &secret))?
    } else {
        let (live, mut changed) = crate::plugins::permit(state, &PLUGIN, None).await?;
        if &live.mirage != config {
            return Err("Mirage 设置已更新".into());
        }
        tokio::select! {
            biased;
            _ = changed.changed() => Err("Mirage 设置已更新".into()),
            result = crate::plugins::cli_synthesis::synthesize(
            state,
                &config.synthesis_provider, &config.synthesis_cli_path,
                &config.synthesis_cli_model, messages,
            ) => result,
        }?
    };
    let json_str = extract_json_object(&reply)
        .ok_or_else(|| "模型未返回有效 JSON 对象".to_string())?;
    serde_json::from_str::<LlmSynthesisOutput>(&json_str)
        .map_err(|e| if config.synthesis_provider == "magpie" {
            sanitize_extraction_error_with_secret(&format!("解析合成 JSON 失败: {e}"), &secret)
        } else { "CLI 合成结果格式无效".into() })
}

pub fn apply_local_heuristic_consolidation(
    next: &mut MirageState,
    digest: &SourceDigest,
    now: u64,
) -> (usize, usize, usize, usize, String) {
    let added = import_legacy_into_state(next, &digest.legacy_memories);
    let mut updated = 0usize;
    let mut expired = 0usize;
    let conflicts_resolved = 0usize;

    // Age out stale unpinned planned items (> 30 days).
    for item in &mut next.items {
        if !item.pinned
            && item.temporal_state == "planned"
            && now.saturating_sub(item.updated_at_ms) > STALE_PLANNED_MS
        {
            item.temporal_state = "expired".to_string();
            item.updated_at_ms = now;
            expired += 1;
        }
    }

    sort_items(&mut next.items);
    let generated_summary = build_local_summary(&next.items);
    if !next.manual_summary && generated_summary != next.summary_md {
        next.summary_md = generated_summary;
        updated += 1;
    }

    let note = format!(
        "本地巩固完成（已关闭关键词自动抓取，仅同步手动记忆与过期清理）：扫描用户发言 {} 条、群聊 {} 条、本地会话 {} 段",
        digest.nexus_msgs.len(),
        digest.swarm_msgs.len(),
        digest.scanned_rollout_sessions
    );
    (added, updated, expired, conflicts_resolved, note)
}

pub fn apply_llm_output(
    next: &mut MirageState,
    llm: LlmSynthesisOutput,
    now: u64,
) -> (usize, usize, usize, usize, String) {
    let (mut added, mut updated, mut expired) = (0, 0, 0);
    let mut touched = HashSet::new();
    for item in llm.items {
        let content = item.content.trim();
        if content.is_empty() || next.deleted_content.contains(&content_digest(content)) {
            continue;
        }
        let existing = item
            .id
            .as_deref()
            .and_then(|id| next.items.iter().position(|it| it.id == id));
        let scope = existing
            .map(|i| next.items[i].scope.clone())
            .unwrap_or_else(|| normalize_scope(&item.scope));
        let norm = normalized_key(content);
        if next.items.iter().enumerate().any(|(i, it)| {
            Some(i) != existing
                && normalize_scope(&it.scope) == normalize_scope(&scope)
                && normalized_key(&it.content) == norm
        }) {
            continue;
        }
        let entry = if let Some(i) = existing {
            let old = &mut next.items[i];
            if old.pinned || !touched.insert(old.id.clone()) {
                continue;
            }
            updated += 1;
            old
        } else {
            if item.temporal_state == "expired" {
                continue;
            }
            next.items.push(MirageMemoryItem {
                id: next_id(PLUGIN_ID),
                created_at_ms: now,
                scope,
                category: "fact".into(),
                temporal_state: "active".into(),
                confidence: 88,
                sources: vec!["mirage".into()],
                ..Default::default()
            });
            added += 1;
            next.items.last_mut().unwrap()
        };
        entry.content = content.into();
        entry.updated_at_ms = now;
        if !item.category.is_empty() {
            entry.category = normalize_category(&item.category);
        }
        if !item.temporal_state.is_empty() {
            entry.temporal_state = normalize_temporal(&item.temporal_state);
        }
        if entry.temporal_state == "expired" {
            expired += 1;
        }
        if let Some(score) = item.confidence {
            entry.confidence = score.min(100);
        }
        if !item.sources.is_empty() {
            entry.sources = item.sources;
        }
        if let Some(sent_at) = normalize_optional_field(item.sent_at.as_deref()) {
            entry.sent_at = Some(sent_at);
        }
        if let Some(tz) = normalize_optional_field(item.time_zone.as_deref()) {
            entry.time_zone = Some(tz);
        }
        // Pinning is reserved for explicit user action; LLM synthesis never auto-pins items.
        entry.pinned = false;
    }
    sort_items(&mut next.items);
    if !next.manual_summary {
        if !llm.summary_md.trim().is_empty() {
            next.summary_md = llm.summary_md.trim().to_string();
        } else if added + updated > 0 {
            next.refresh_summary();
        }
    }
    if !llm.cross_agent_brief.trim().is_empty() {
        next.cross_agent_brief = llm.cross_agent_brief.trim().to_string();
    }

    let note = if llm.note.trim().is_empty() {
        "LLM 异步记忆巩固完成".to_string()
    } else {
        llm.note.trim().to_string()
    };
    (added, updated, expired, llm.conflicts_resolved, note)
}

