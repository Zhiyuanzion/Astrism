pub fn list_projects_summary(config_path: &Path) -> Vec<Value> {
    let Some(dir) = lumen_dir(config_path) else {
        return Vec::new();
    };
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut list: Vec<(u64, Value)> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()) != Some("json") {
            continue;
        }
        let Ok(bytes) = fs::read(&path) else {
            continue;
        };
        let Ok(state) = serde_json::from_slice::<LumenState>(&bytes) else {
            continue;
        };
        if state.cwd.trim().is_empty() {
            continue;
        }
        let hash = path
            .file_stem()
            .and_then(|s| s.to_str())
            .map(str::to_string)
            .unwrap_or_else(|| project_hash(&state.cwd));
        let active_requirements = state
            .user_requirements
            .iter()
            .filter(|r| r.status == "active")
            .count();
        let item = json!({
            "hash": hash,
            "cwd": state.cwd,
            "branch": state.project_status.branch,
            "dirty_count": state.project_status.dirty_files.len(),
            "active_requirements": active_requirements,
            "trail_count": state.work_trail.len(),
            "updated_at_ms": state.updated_at_ms,
        });
        list.push((state.updated_at_ms, item));
    }
    list.sort_by(|a, b| b.0.cmp(&a.0));
    list.into_iter().map(|(_, v)| v).collect()
}
