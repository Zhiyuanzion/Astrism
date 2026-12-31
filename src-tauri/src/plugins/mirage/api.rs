use super::*;

pub async fn state_payload(state: &AppState) -> Value {
    let cfg = state.config.read().await.clone();
    let mirage = state.mirage_state.read().await.clone();
    let (legacy_count, brain_model) = {
        let nexus = state.stella_state.read().await;
        (nexus.memories.len(), nexus.brain_model.trim().to_string())
    };

    let mut catalog = Vec::new();
    for (key, label, kind, injection_mode) in builtin_targets() {
        let available = if kind == "agent" {
            !cfg.plugins.is_agent_plugin_disabled(key)
        } else {
            true
        };
        catalog.push(json!({
            "key": key,
            "label": label,
            "kind": kind,
            "injection_mode": injection_mode,
            "available": available,
            "enabled": is_enabled_for_target(&cfg.plugins, key),
            "source_enabled": is_source_enabled_for_target(&cfg.plugins, key),
        }));
    }
    for custom in &cfg.custom_agents {
        if custom.registry_plugin().is_some() { continue; }
        let key = canonical_target_key(&custom.id);
        if key.is_empty() || is_builtin_target(&key) {
            continue;
        }
        catalog.push(json!({
            "key": key,
            "label": if custom.name.trim().is_empty() { custom.id.clone() } else { custom.name.clone() },
            "kind": "custom",
            "injection_mode": "prompt-context-prefix",
            "available": true,
            "enabled": is_enabled_for_target(&cfg.plugins, &key),
            "source_enabled": is_source_enabled_for_target(&cfg.plugins, &key),
        }));
    }
    for (k, _) in &cfg.plugins.mirage().apply_agents {
        if !is_builtin_target(k)
            && !cfg
                .custom_agents
                .iter()
                .any(|c| canonical_target_key(&c.id) == *k)
        {
            catalog.push(json!({
                "key": k,
                "label": k,
                "kind": "custom",
                "injection_mode": "prompt-context-prefix",
                "available": true,
                "enabled": is_enabled_for_target(&cfg.plugins, k),
                "source_enabled": is_source_enabled_for_target(&cfg.plugins, k),
            }));
        }
    }

    let total_items = mirage.items.len();
    let merged_items = mirage.items.iter().filter(|it| it.is_merged()).count();
    let pinned_items = mirage
        .items
        .iter()
        .filter(|it| it.pinned && !it.is_merged())
        .count();
    let unified_items = mirage
        .items
        .iter()
        .filter(|it| it.is_active_unmerged() && normalize_scope(&it.scope) == "global")
        .count();
    let expired_items = mirage
        .items
        .iter()
        .filter(|it| it.temporal_state == "expired" && !it.is_merged())
        .count();
    let active_items = mirage
        .items
        .iter()
        .filter(|it| it.is_active_unmerged())
        .count();
    let applied_agent_count = catalog
        .iter()
        .filter(|entry| entry["enabled"].as_bool() == Some(true))
        .count();
    let source_agent_count = catalog
        .iter()
        .filter(|entry| entry["source_enabled"].as_bool() == Some(true))
        .count();

    let effective_primary = if cfg.plugins.mirage().synthesis_provider != "magpie" {
        crate::plugins::cli_synthesis::model_label(&cfg.plugins.mirage().synthesis_provider, &cfg.plugins.mirage().synthesis_cli_model)
    } else if !cfg.plugins.mirage().synthesis_model.trim().is_empty() {
        cfg.plugins.mirage().synthesis_model.trim().to_string()
    } else {
        brain_model
    };
    let extraction_health = if mirage.extraction_health.consecutive_failures > 0
        && !effective_primary.is_empty()
        && !mirage.extraction_health.model.is_empty()
        && effective_primary != mirage.extraction_health.model
    {
        MirageExtractionHealth::default()
    } else {
        mirage.extraction_health.clone()
    };

    json!({
        "enabled": !cfg.plugins.is_plugin_disabled(PLUGIN_ID),
        "takeover_nexus": cfg.plugins.mirage().takeover_nexus,
        "unified_memory": cfg.plugins.mirage().unified_memory,
        "default_for_custom": cfg.plugins.mirage().default_for_custom,
        "settings": settings(&cfg.plugins),
        "apply_agents": cfg.plugins.mirage().apply_agents,
        "source_agents": cfg.plugins.mirage().source_agents,
        "agents_catalog": catalog,
        "summary_md": mirage.summary_md,
        "cross_agent_brief": mirage.cross_agent_brief,
        "agent_signals": mirage.agent_signals,
        "items": mirage.items,
        "runs": mirage.runs,
        "last_dream_at_ms": mirage.last_dream_at_ms,
        "last_source_watermark_ms": mirage.last_source_watermark_ms,
        "last_native_watermark_ms": mirage.last_native_watermark_ms,
        "extraction_health": extraction_health,
        "load_error": mirage.load_error,
        "stats": {
            "total_items": total_items,
            "pinned_items": pinned_items,
            "unified_items": unified_items,
            "active_items": active_items,
            "expired_items": expired_items,
            "merged_items": merged_items,
            "applied_agent_count": applied_agent_count,
            "source_agent_count": source_agent_count,
            "total_agent_count": catalog.len(),
            "legacy_memory_count": legacy_count,
        }
    })
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct SearchParams {
    pub query: String,
    pub scope: Option<String>,
    pub category: Option<String>,
    pub temporal_state: Option<String>,
    pub pinned_only: Option<bool>,
    pub limit: Option<usize>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct DreamNowParams {
    pub force: Option<bool>,
    pub prefer_llm: Option<bool>,
}

#[derive(Deserialize)]
#[serde(default)]
pub struct SleepConsolidateParams {
    #[serde(alias = "dryRun")]
    pub dry_run: bool,
}

impl Default for SleepConsolidateParams {
    fn default() -> Self {
        Self { dry_run: true }
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct SaveSummaryParams {
    pub summary_md: String,
    pub takeover_nexus: Option<bool>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct UpsertItemParams {
    pub id: Option<String>,
    pub category: String,
    pub content: String,
    pub temporal_state: Option<String>,
    pub scope: Option<String>,
    pub pinned: Option<bool>,
    pub confidence: Option<u8>,
    pub sources: Option<Vec<String>>,
    #[serde(alias = "sentAt")]
    pub sent_at: Option<String>,
    #[serde(alias = "timeZone")]
    pub time_zone: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct IdParams {
    pub id: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct SetAgentPoliciesParams {
    pub apply_agents: Option<Map<String, Value>>,
    pub source_agents: Option<Map<String, Value>>,
    pub default_for_custom: Option<bool>,
    pub takeover_nexus: Option<bool>,
    pub unified_memory: Option<bool>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct SetTuningParams {
    pub synthesis_model: Option<String>,
    pub synthesis_provider: Option<String>,
    pub synthesis_cli_path: Option<String>,
    pub synthesis_cli_model: Option<String>,
    pub auto_dream_minutes: Option<u64>,
    pub max_prompt_chars: Option<usize>,
    pub scan_agent_logs: Option<bool>,
    pub takeover_nexus: Option<bool>,
    pub unified_memory: Option<bool>,
    pub default_for_custom: Option<bool>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct PreviewPromptParams {
    pub target: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct ResetParams {
    pub clear_items: Option<bool>,
    pub clear_summary: Option<bool>,
    pub clear_runs: Option<bool>,
}

pub fn invoke<'a>(
    state: &'a AppState,
    _cfg: &'a PluginConfig,
    command: &'a str,
    params: Value,
) -> BoxFuture<'a, Result<Value, String>> {
    Box::pin(async move {
        match command {
            "state" => Ok(state_payload(state).await),
            "search" => {
                let args: SearchParams = decode(params)?;
                let guard = state.mirage_state.read().await;
                let hits = search_items_filtered(
                    &guard,
                    &args.query,
                    args.scope.as_deref(),
                    args.category.as_deref(),
                    args.temporal_state.as_deref(),
                    args.pinned_only.unwrap_or(false),
                    args.limit.unwrap_or(DEFAULT_SEARCH_LIMIT),
                );
                Ok(json!({ "query": args.query, "count": hits.len(), "hits": hits }))
            }
            "dreamNow" => {
                let args: DreamNowParams = decode(params)?;
                let _ = run_consolidation_cycle(
                    state,
                    args.force.unwrap_or(true),
                    args.prefer_llm.unwrap_or(true),
                )
                .await?;
                Ok(state_payload(state).await)
            }
            "sleepConsolidate" => {
                let args: SleepConsolidateParams = decode(params)?;
                let result = run_sleep_consolidation(state, args.dry_run).await?;
                let snapshot = state_payload(state).await;
                Ok(json!({
                    "applied": result.applied,
                    "plan": result.plan,
                    "verification": result.verification,
                    "state": snapshot,
                }))
            }
            "saveSummary" => {
                let args: SaveSummaryParams = decode(params)?;
                if let Some(takeover) = args.takeover_nexus {
                    let mut cfg_guard = state.config.write().await;
                    let mut next_cfg = cfg_guard.clone();
                    { let mut val = next_cfg.plugins.mirage(); val.takeover_nexus = takeover; next_cfg.plugins.set_mirage(val); }
                    persist_config(state, &next_cfg)?;
                    *cfg_guard = next_cfg;
                }
                let cfg = state.config.read().await.plugins.clone();
                let mut guard = state.mirage_state.write().await;
                guard.summary_md = args.summary_md.trim().to_string();
                guard.manual_summary = !guard.summary_md.is_empty();
                persist_mirage_state(&state.mirage_state_path, &guard)?;
                maybe_sync_memory_md(state, &cfg, &guard)?;
                drop(guard);
                Ok(state_payload(state).await)
            }
            "upsertItem" => {
                let args: UpsertItemParams = decode(params)?;
                let content = args.content.trim().to_string();
                if content.is_empty() {
                    return Err("记忆内容不能为空".to_string());
                }
                let now = now_ms();
                let cfg = state.config.read().await.plugins.clone();
                let mut guard = state.mirage_state.write().await;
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
                persist_mirage_state(&state.mirage_state_path, &guard)?;
                maybe_sync_memory_md(state, &cfg, &guard)?;
                drop(guard);
                Ok(state_payload(state).await)
            }
            "deleteItem" => {
                let args: IdParams = decode(params)?;
                let cfg = state.config.read().await.plugins.clone();
                let mut guard = state.mirage_state.write().await;
                guard.forget(&args.id, false);
                persist_mirage_state(&state.mirage_state_path, &guard)?;
                maybe_sync_memory_md(state, &cfg, &guard)?;
                drop(guard);
                Ok(state_payload(state).await)
            }
            "togglePin" => {
                let args: IdParams = decode(params)?;
                let cfg = state.config.read().await.plugins.clone();
                let mut guard = state.mirage_state.write().await;
                let item = guard
                    .items
                    .iter_mut()
                    .find(|it| it.id == args.id)
                    .ok_or_else(|| "找不到对应的记忆条目".to_string())?;
                item.pinned = !item.pinned;
                item.updated_at_ms = now_ms();
                persist_mirage_state(&state.mirage_state_path, &guard)?;
                maybe_sync_memory_md(state, &cfg, &guard)?;
                drop(guard);
                Ok(state_payload(state).await)
            }
            "setAgentPolicies" => {
                let args: SetAgentPoliciesParams = decode(params)?;
                {
                    let mut cfg_guard = state.config.write().await;
                    let mut next_cfg = cfg_guard.clone();
                    if let Some(map) = args.apply_agents {
                        for (k, v) in map {
                            let canon = canonical_target_key(&k);
                            if canon.is_empty() {
                                continue;
                            }
                            let enabled = parse_bool_value(&v, &k)?;
                            next_cfg.plugins.mirage().apply_agents.insert(canon, enabled);
                        }
                    }
                    if let Some(map) = args.source_agents {
                        for (k, v) in map {
                            let canon = canonical_target_key(&k);
                            if canon.is_empty() {
                                continue;
                            }
                            let enabled = parse_bool_value(&v, &k)?;
                            next_cfg.plugins.mirage().source_agents.insert(canon, enabled);
                        }
                    }
                    if let Some(def) = args.default_for_custom {
                        { let mut val = next_cfg.plugins.mirage(); val.default_for_custom = def; next_cfg.plugins.set_mirage(val); }
                    }
                    if let Some(takeover) = args.takeover_nexus {
                        { let mut val = next_cfg.plugins.mirage(); val.takeover_nexus = takeover; next_cfg.plugins.set_mirage(val); }
                    }
                    if let Some(unified) = args.unified_memory {
                        { let mut val = next_cfg.plugins.mirage(); val.unified_memory = unified; next_cfg.plugins.set_mirage(val); }
                    }
                    if !state.config_path.as_os_str().is_empty() {
                        persist_config(state, &next_cfg)?;
                    }
                    *cfg_guard = next_cfg;
                }
                let cfg = state.config.read().await.plugins.clone();
                let guard = state.mirage_state.read().await;
                maybe_sync_memory_md(state, &cfg, &guard)?;
                drop(guard);
                Ok(state_payload(state).await)
            }
            "setTuning" => {
                let args: SetTuningParams = decode(params)?;
                let mut model_changed = false;
                {
                    let mut cfg_guard = state.config.write().await;
                    let mut next_cfg = cfg_guard.clone();
                    let mut r_val = next_cfg.plugins.mirage();
                    let r = &mut r_val;
                    if let Some(provider) = args.synthesis_provider {
                        let next = crate::plugins::cli_synthesis::normalize_provider(&json!(provider))?;
                        model_changed |= next != r.synthesis_provider;
                        r.synthesis_provider = next;
                    }
                    if let Some(path) = args.synthesis_cli_path {
                        let next = crate::plugins::cli_synthesis::parse_text(&json!(path), 4096)?;
                        model_changed |= next != r.synthesis_cli_path;
                        r.synthesis_cli_path = next;
                    }
                    if let Some(model) = args.synthesis_cli_model {
                        let next = crate::plugins::cli_synthesis::parse_text(&json!(model), 200)?;
                        model_changed |= next != r.synthesis_cli_model;
                        r.synthesis_cli_model = next;
                    }
                    if let Some(model) = args.synthesis_model {
                        if model.len() > 200 {
                            return Err("合成模型名称过长".to_string());
                        }
                        let trimmed = model.trim().to_string();
                        if trimmed != r.synthesis_model {
                            model_changed = true;
                        }
                        r.synthesis_model = trimmed;
                    }
                    if let Some(minutes) = args.auto_dream_minutes {
                        if minutes > 1440 {
                            return Err("自动做梦间隔不能超过 1440 分钟".to_string());
                        }
                        r.auto_dream_minutes = minutes;
                        DREAM_SCHEDULE_WAKE.notify_one();
                    }
                    if let Some(chars) = args.max_prompt_chars {
                        if !(400..=16000).contains(&chars) {
                            return Err("注入字符预算应在 400 至 16000 之间".to_string());
                        }
                        r.max_prompt_chars = chars;
                    }
                    if let Some(scan) = args.scan_agent_logs {
                        r.scan_agent_logs = scan;
                    }
                    if let Some(takeover) = args.takeover_nexus {
                        r.takeover_nexus = takeover;
                    }
                    if let Some(unified) = args.unified_memory {
                        r.unified_memory = unified;
                    }
                    if let Some(def) = args.default_for_custom {
                        r.default_for_custom = def;
                    }
                    next_cfg.plugins.set_mirage(r_val);
                    if !state.config_path.as_os_str().is_empty() {
                        persist_config(state, &next_cfg)?;
                    }
                    *cfg_guard = next_cfg;
                }
                let cfg = state.config.read().await.plugins.clone();
                if model_changed {
                    let mut guard = state.mirage_state.write().await;
                    guard.extraction_health = MirageExtractionHealth::default();
                    persist_mirage_state(&state.mirage_state_path, &guard)?;
                    maybe_sync_memory_md(state, &cfg, &guard)?;
                } else {
                    let guard = state.mirage_state.read().await;
                    maybe_sync_memory_md(state, &cfg, &guard)?;
                }
                Ok(state_payload(state).await)
            }
            "previewPrompt" => {
                let args: PreviewPromptParams = decode(params)?;
                let target = if args.target.trim().is_empty() {
                    "nexus"
                } else {
                    args.target.trim()
                };
                let canon = canonical_target_key(target);
                let cfg = state.config.read().await.plugins.clone();
                let mirage = state.mirage_state.read().await.clone();
                let enabled = is_enabled_for_target(&cfg, &canon);
                let prompt = render_memory_block(&cfg, &mirage, &canon).unwrap_or_default();
                let injection_mode = builtin_targets()
                    .into_iter()
                    .find(|(k, _, _, _)| *k == canon)
                    .map(|(_, _, _, mode)| mode)
                    .unwrap_or("prompt-context-prefix");
                Ok(json!({
                    "target": target,
                    "canonical_target": canon,
                    "enabled": enabled,
                    "injection_mode": injection_mode,
                    "chars": prompt.chars().count(),
                    "prompt": prompt,
                }))
            }
            "importLegacy" => {
                let legacy = state.stella_state.read().await.memories.clone();
                let cfg = state.config.read().await.plugins.clone();
                let now = now_ms();
                let mut guard = state.mirage_state.write().await;
                let added = import_legacy_into_state(&mut guard, &legacy);
                if !guard.manual_summary
                    && guard.summary_md.trim().is_empty()
                    && !guard.items.is_empty()
                {
                    guard.summary_md = build_local_summary(&guard.items);
                }
                guard.takeover_migrated = true;
                guard.runs.insert(
                    0,
                    MirageRunRecord {
                        id: next_id("import"),
                        started_at_ms: now,
                        finished_at_ms: now_ms(),
                        mode: "legacy-import".to_string(),
                        model: "local".to_string(),
                        scanned_nexus_msgs: 0,
                        scanned_swarm_msgs: 0,
                        scanned_rollout_sessions: 0,
                        added,
                        updated: 0,
                        expired: 0,
                        conflicts_resolved: 0,
                        note: format!("从旧版 Stella 记忆导入 {added} 条新条目"),
                    },
                );
                guard.runs.truncate(MAX_RUNS);
                persist_mirage_state(&state.mirage_state_path, &guard)?;
                maybe_sync_memory_md(state, &cfg, &guard)?;
                drop(guard);
                Ok(state_payload(state).await)
            }
            "reset" => {
                let args: ResetParams = decode(params)?;
                let cfg = state.config.read().await.plugins.clone();
                let mut guard = state.mirage_state.write().await;
                if args.clear_items.unwrap_or(false) {
                    guard.load_error.clear();
                    guard.items.clear();
                    guard.reset_at_ms = now_ms();
                    guard.last_source_watermark_ms = guard.reset_at_ms;
                    guard.last_native_watermark_ms = guard.reset_at_ms;
                    guard.deleted_content.clear();
                    guard.deleted_legacy_ids.clear();
                    guard.cross_agent_brief.clear();
                    guard.agent_signals.clear();
                    guard.refresh_summary();
                }
                if args.clear_summary.unwrap_or(false) {
                    guard.summary_md.clear();
                    guard.manual_summary = false;
                }
                if args.clear_runs.unwrap_or(false) {
                    guard.runs.clear();
                }
                persist_mirage_state(&state.mirage_state_path, &guard)?;
                maybe_sync_memory_md(state, &cfg, &guard)?;
                drop(guard);
                Ok(state_payload(state).await)
            }
            _ => Err("Mirage 没有此命令".to_string()),
        }
    })
}

pub fn background(app: AppHandle, _cfg: PluginConfig) -> BoxFuture<'static, ()> {
    Box::pin(async move {
        // Delay first background check slightly so startup stays crisp.
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_secs(90)) => {}
            _ = DREAM_SCHEDULE_WAKE.notified() => {}
        }
        loop {
            let state = app.state::<AppState>();
            let minutes = {
                let cfg = state.config.read().await;
                if cfg.plugins.is_plugin_disabled(PLUGIN_ID) {
                    0
                } else {
                    cfg.plugins.mirage().auto_dream_minutes
                }
            };
            if minutes == 0 {
                DREAM_SCHEDULE_WAKE.notified().await;
                continue;
            }
            match run_consolidation_cycle(&state, false, true).await {
                Ok(true) => {
                    let payload = state_payload(&state).await;
                    let _ = app.emit(EVENT_UPDATED, payload);
                }
                Ok(false) => {}
                Err(err) => {
                    eprintln!("[mirage] 后台自动巩固失败：{err}");
                    {
                        let mut guard = state.mirage_state.write().await;
                        if guard.load_error.is_empty() {
                            guard.extraction_health.last_error = format!("后台自动巩固失败：{err}");
                            guard.extraction_health.last_failed_at_ms = now_ms();
                            guard.extraction_health.consecutive_failures =
                                guard.extraction_health.consecutive_failures.saturating_add(1);
                            let _ = persist_mirage_state(&state.mirage_state_path, &guard);
                        }
                    }
                    let payload = state_payload(&state).await;
                    let _ = app.emit(EVENT_UPDATED, payload);
                }
            }
            let interval = Duration::from_secs(minutes.saturating_mul(60));
            tokio::select! {
                _ = tokio::time::sleep(interval) => {}
                _ = DREAM_SCHEDULE_WAKE.notified() => {}
            }
        }
    })
}

