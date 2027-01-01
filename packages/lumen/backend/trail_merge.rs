pub fn upsert_edit_trail_vec(trail: &mut Vec<WorkTrailEvent>, event: WorkTrailEvent, cap: usize) {
    trail.retain(|e| e.id != event.id);
    trail.insert(0, event);
    trail.truncate(cap.clamp(10, 300));
}
