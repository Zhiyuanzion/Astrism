pub fn apply_local_heuristic_consolidation(
    next: &mut MirageState,
    digest: &SourceDigest,
    _now: u64,
) -> (usize, usize, usize, usize, String) {
    let added = import_legacy_into_state(next, &digest.legacy_memories);
    let mut updated = 0usize;
    let expired = 0usize;
    let conflicts_resolved = 0usize;

    sort_items(&mut next.items);
    let generated_summary = build_local_summary(&next.items);
    if !next.manual_summary && generated_summary != next.summary_md {
        next.summary_md = generated_summary;
        updated += 1;
    }

    let note = format!(
        "本地巩固完成（已关闭关键词自动抓取，仅同步手动记忆）：扫描用户发言 {} 条、群聊 {} 条、本地会话 {} 段",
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
