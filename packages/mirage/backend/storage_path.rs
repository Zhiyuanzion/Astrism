pub fn sort_items(items: &mut [MirageMemoryItem]) {
    items.sort_by(|a, b| {
        b.pinned
            .cmp(&a.pinned)
            .then_with(|| a.is_merged().cmp(&b.is_merged()))
            .then_with(|| (a.temporal_state == "expired").cmp(&(b.temporal_state == "expired")))
            .then_with(|| b.created_at_ms.cmp(&a.created_at_ms))
    });
}

/// Accept either a configuration directory or a configuration file path.
pub fn resolve_mirage_path(config_path: &Path) -> PathBuf {
    let looks_like_json = config_path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.to_ascii_lowercase().ends_with(".json"));
    if config_path.is_dir() || (config_path.extension().is_none() && !looks_like_json) {
        config_path.join("mirage.json")
    } else {
        config_path
            .parent()
            .unwrap_or(config_path)
            .join("mirage.json")
    }
}

pub fn parse_persisted_state(bytes: &[u8]) -> Option<MirageState> {
    let mut state: MirageState = serde_json::from_slice(bytes).ok()?;
    // Older files lack provenance. Protect custom text unless it is a known generated summary.
    if !state.summary_md.is_empty()
        && state.summary_md != build_local_summary(&state.items)
        && !state
            .runs
            .first()
            .is_some_and(|r| r.mode == "llm-synthesis")
        && serde_json::from_slice::<Value>(bytes).is_ok_and(|v| v.get("manual_summary").is_none())
    {
        state.manual_summary = true;
    }
    Some(state)
}
