use super::*;

impl MirageState {
    pub fn refresh_summary(&mut self) {
        if !self.manual_summary {
            self.summary_md = build_local_summary(&self.items);
        }
    }

    pub fn forget(&mut self, id: &str, legacy: bool) {
        let before = self.items.len();
        self.items.retain(|it| {
            if it.id != id && !(legacy && it.legacy_id.as_deref() == Some(id)) {
                return true;
            }
            if let Some(key) = &it.legacy_id {
                self.deleted_legacy_ids.insert(key.clone());
            }
            self.deleted_content.insert(content_digest(&it.content));
            false
        });
        if self.items.len() == before {
            return;
        }
        self.refresh_summary();
        self.cross_agent_brief.clear();
        self.agent_signals.clear();
    }
}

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

pub fn load_persisted_state(path: &Path, legacy_memories: &[StellaMemory]) -> MirageState {
    match fs::read(path) {
        Ok(bytes) => match parse_persisted_state(&bytes) {
            Some(state) => return state,
            None => {
                let msg = format!(
                    "Mirage 状态文件解析失败（{}）；原文件未被覆盖，请备份修复后重启或在面板显式清空重建",
                    path.display()
                );
                let mut state = MirageState::default();
                state.extraction_health.last_error = msg.clone();
                state.extraction_health.last_failed_at_ms = now_ms();
                state.extraction_health.consecutive_failures = 1;
                state.load_error = msg;
                return state;
            }
        },
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            if !path.as_os_str().is_empty() {
                for name in LEGACY_STATE_FILES {
                    if let Some(state) = fs::read(path.with_file_name(name))
                        .ok()
                        .and_then(|bytes| parse_persisted_state(&bytes))
                    {
                        if let Err(err) = persist_mirage_state(path, &state) {
                            let mut state = state;
                            state.extraction_health.last_error = format!("迁移旧 Mirage 状态写盘失败：{err}");
                            return state;
                        }
                        return state;
                    }
                }
            }
        }
        Err(err) => {
            let msg = format!("Mirage 状态文件读取失败（{}）：{err}；原文件未被覆盖", path.display());
            let mut state = MirageState::default();
            state.extraction_health.last_error = msg.clone();
            state.extraction_health.last_failed_at_ms = now_ms();
            state.extraction_health.consecutive_failures = 1;
            state.load_error = msg;
            return state;
        }
    }
    let mut state = MirageState::default();
    if !legacy_memories.is_empty() {
        let added = import_legacy_into_state(&mut state, legacy_memories);
        if added > 0 {
            state.summary_md = build_local_summary(&state.items);
            state.takeover_migrated = true;
            if let Err(err) = persist_mirage_state(path, &state) {
                state.extraction_health.last_error = format!("初始记忆导入后保存失败：{err}");
            }
        }
    }
    state
}

pub fn persist_mirage_state(path: &Path, state: &MirageState) -> Result<(), String> {
    if !state.load_error.is_empty() {
        return Err(format!("拒绝覆盖读取失败的 Mirage 原状态文件：{}", state.load_error));
    }
    if path.as_os_str().is_empty() {
        return Ok(());
    }
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent).map_err(|e| format!("创建 Mirage 目录失败: {e}"))?;
    }
    let json =
        serde_json::to_vec_pretty(state).map_err(|e| format!("序列化 Mirage 状态失败: {e}"))?;
    write_atomic(path, &json).map_err(|e| format!("保存 Mirage 状态失败: {e}"))
}

pub fn maybe_sync_memory_md(state: &AppState, cfg: &PluginConfig, mirage: &MirageState) -> Result<(), String> {
    if is_taking_over_stella(cfg) && !state.stella_state_path.as_os_str().is_empty() {
        let md = render_memory_md_document(mirage);
        write_memory_md_raw(&state.stella_state_path, &md).map_err(|e| format!("同步 Stella MEMORY.md 失败：{e}"))?;
    }
    Ok(())
}

pub async fn mirror_stella_add(state: &AppState, mem: &StellaMemory) {
    let cfg = state.config.read().await.plugins.clone();
    if !is_taking_over_stella(&cfg) || !is_source_enabled_for_target(&cfg, "nexus") {
        return;
    }
    let mut guard = state.mirage_state.write().await;
    let added = import_legacy_into_state(&mut guard, std::slice::from_ref(mem));
    if added > 0 {
        guard.refresh_summary();
        if let Err(err) = persist_mirage_state(&state.mirage_state_path, &guard)
            .and_then(|_| maybe_sync_memory_md(state, &cfg, &guard))
        {
            guard.extraction_health.last_error = err.clone();
            guard.extraction_health.last_failed_at_ms = now_ms();
            eprintln!("[mirage] {err}");
        }
    }
}

pub async fn mirror_stella_delete(state: &AppState, legacy_id: &str) {
    let cfg = state.config.read().await.plugins.clone();
    if !is_taking_over_stella(&cfg) {
        return;
    }
    let mut guard = state.mirage_state.write().await;
    let before = guard.items.len();
    guard.forget(legacy_id, true);
    if guard.items.len() != before {
        if let Err(err) = persist_mirage_state(&state.mirage_state_path, &guard)
            .and_then(|_| maybe_sync_memory_md(state, &cfg, &guard))
        {
            guard.extraction_health.last_error = err.clone();
            guard.extraction_health.last_failed_at_ms = now_ms();
            eprintln!("[mirage] {err}");
        }
    }
}

pub async fn mirror_stella_clear(state: &AppState) {
    let cfg = state.config.read().await.plugins.clone();
    if !is_taking_over_stella(&cfg) {
        return;
    }
    let now = now_ms();
    let mut guard = state.mirage_state.write().await;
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
    if let Err(err) = persist_mirage_state(&state.mirage_state_path, &guard)
        .and_then(|_| maybe_sync_memory_md(state, &cfg, &guard))
    {
        guard.extraction_health.last_error = err.clone();
        guard.extraction_health.last_failed_at_ms = now_ms();
        eprintln!("[mirage] {err}");
    }
}

pub async fn mirror_stella_toggle_pin(state: &AppState, legacy_id: &str, pinned: bool) {
    let cfg = state.config.read().await.plugins.clone();
    if !is_taking_over_stella(&cfg) {
        return;
    }
    let mut guard = state.mirage_state.write().await;
    let mut changed = false;
    for item in &mut guard.items {
        if item.legacy_id.as_deref() == Some(legacy_id) || item.id == legacy_id {
            item.pinned = pinned;
            item.updated_at_ms = now_ms();
            changed = true;
        }
    }
    if changed {
        if let Err(err) = persist_mirage_state(&state.mirage_state_path, &guard)
            .and_then(|_| maybe_sync_memory_md(state, &cfg, &guard))
        {
            guard.extraction_health.last_error = err.clone();
            guard.extraction_health.last_failed_at_ms = now_ms();
            eprintln!("[mirage] {err}");
        }
    }
}

