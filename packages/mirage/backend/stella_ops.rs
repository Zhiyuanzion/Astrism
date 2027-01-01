pub fn clear_stella_memory(guard: &mut MirageState, now: u64) {
    guard.items.clear();
    guard.deleted_content.clear();
    guard.deleted_legacy_ids.clear();
    guard.cross_agent_brief.clear();
    guard.agent_signals.clear();
    guard.summary_md.clear();
    guard.manual_summary = false;
    guard.reset_at_ms = now;
    guard.last_source_watermark_ms = now;
    guard.last_native_watermark_ms = now;
}
pub fn pin_stella_memory(guard: &mut MirageState, legacy_id: &str, pinned: bool) -> bool {
    let mut changed = false;
    for item in &mut guard.items {
        if item.legacy_id.as_deref() == Some(legacy_id) || item.id == legacy_id {
            item.pinned = pinned;
            item.updated_at_ms = now_ms();
            changed = true;
        }
    }
    changed
}
