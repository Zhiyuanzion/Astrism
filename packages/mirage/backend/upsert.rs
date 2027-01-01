pub fn upsert_item(guard: &mut MirageState, args: UpsertItemParams) -> Result<(), String> {
    let content = args.content.trim().to_string();
    if content.is_empty() {
        return Err("记忆内容不能为空".to_string());
    }
    let now = now_ms();
    guard.deleted_content.remove(&content_digest(&content));
    let target_id = args
        .id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    if let Some(existing) = target_id
        .as_deref()
        .and_then(|id| guard.items.iter_mut().find(|it| it.id == id))
    {
        existing.category = normalize_category(&args.category);
        existing.content = content;
        if let Some(ts) = args.temporal_state.as_deref() {
            existing.temporal_state = normalize_temporal(ts);
        }
        if let Some(sc) = args.scope.as_deref() {
            existing.scope = normalize_scope(sc);
        }
        if let Some(pinned) = args.pinned {
            existing.pinned = pinned;
        }
        if let Some(conf) = args.confidence {
            existing.confidence = conf.min(100);
        }
        if let Some(sources) = args.sources {
            if !sources.is_empty() {
                existing.sources = sources;
            }
        }
        if let Some(sent_at) = args.sent_at {
            existing.sent_at = normalize_optional_field(Some(&sent_at));
        }
        if let Some(time_zone) = args.time_zone {
            existing.time_zone = normalize_optional_field(Some(&time_zone));
        }
        existing.updated_at_ms = now;
    } else {
        guard.items.insert(
            0,
            MirageMemoryItem {
                id: target_id.unwrap_or_else(|| next_id(PLUGIN_ID)),
                category: normalize_category(&args.category),
                content,
                temporal_state: normalize_temporal(
                    args.temporal_state.as_deref().unwrap_or("active"),
                ),
                scope: normalize_scope(args.scope.as_deref().unwrap_or("global")),
                pinned: args.pinned.unwrap_or(false),
                confidence: args.confidence.unwrap_or(95).min(100),
                sources: args
                    .sources
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| vec!["manual".to_string()]),
                legacy_id: None,
                sent_at: normalize_optional_field(args.sent_at.as_deref()),
                time_zone: normalize_optional_field(args.time_zone.as_deref()),
                created_at_ms: now,
                updated_at_ms: now,
                ..Default::default()
            },
        );
        sort_items(&mut guard.items);
    }
    guard.refresh_summary();
    Ok(())
}
