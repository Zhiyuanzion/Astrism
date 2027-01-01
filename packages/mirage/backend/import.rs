pub fn import_legacy_into_state(mirage: &mut MirageState, legacy: &[StellaMemory]) -> usize {
    let mut seen_legacy: HashSet<String> = mirage
        .items
        .iter()
        .filter_map(|it| it.legacy_id.clone())
        .collect();
    let mut seen_content: HashSet<String> = mirage
        .items
        .iter()
        .map(|it| normalized_key(&it.content))
        .collect();
    let mut added = 0usize;
    let now = now_ms();
    for mem in legacy {
        let content = mem.content.trim();
        if content.is_empty() {
            continue;
        }
        if seen_legacy.contains(&mem.id) || seen_content.contains(&normalized_key(content)) {
            continue;
        }
        seen_legacy.insert(mem.id.clone());
        seen_content.insert(normalized_key(content));
        let legacy_tz = (mem.created_at_ms > 0).then(local_time_zone_offset);
        let legacy_sent_at = format_ts_with_tz(mem.created_at_ms, legacy_tz.as_deref());
        mirage.items.push(MirageMemoryItem {
            id: next_id(PLUGIN_ID),
            category: normalize_category(&mem.tag),
            content: content.to_string(),
            temporal_state: "active".to_string(),
            scope: "global".to_string(),
            pinned: mem.pinned,
            confidence: 95,
            sources: vec!["nexus-legacy".to_string()],
            legacy_id: Some(mem.id.clone()),
            sent_at: legacy_sent_at,
            time_zone: legacy_tz,
            created_at_ms: if mem.created_at_ms > 0 {
                mem.created_at_ms
            } else {
                now
            },
            updated_at_ms: now,
            ..Default::default()
        });
        added += 1;
    }
    if added > 0 {
        sort_items(&mut mirage.items);
    }
    added
}
