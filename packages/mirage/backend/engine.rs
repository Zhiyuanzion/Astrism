use super::*;
use astrism_runtime::host;
use std::sync::RwLock;
pub(super) fn read<T: serde::de::DeserializeOwned>(value: &Value) -> Result<T, String> {
    serde_json::from_value(value.clone()).map_err(|e| e.to_string())
}
pub(super) async fn service(id: &str, svc: &str, p: Value) -> Reply {
    host("plugin.service", json!({"id":id,"service":svc,"params":p})).await
}
pub(super) fn edit<T>(
    path: &Path,
    mutate: impl FnOnce(&mut MirageState) -> Result<T, String>,
) -> Result<(T, MirageState), String> {
    let dir = path.parent().ok_or("Missing Mirage storage directory")?;
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path.with_extension("lock"))
        .map_err(|e| e.to_string())?;
    lock.lock().map_err(|e| e.to_string())?;
    let mut state = read_memory(path)?;
    let old = state.clone();
    let result = mutate(&mut state)?;
    if old != state {
        let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
        serde_json::to_writer_pretty(tmp.as_file_mut(), &state).map_err(|e| e.to_string())?;
        tmp.as_file().sync_all().map_err(|e| e.to_string())?;
        tmp.persist(path).map_err(|e| e.to_string())?;
    }
    Ok((result, state))
}
pub(super) async fn publish(settings: &Value, _: &MirageState) {
    // Serialize mirror writes and re-read the current revision after acquiring the lock.
    static MIRROR: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    if bool_setting(&settings["takeover_nexus"], true) {
        let _guard = MIRROR.lock().await;
        if let Some((path, _)) = PATH.get() {
            if let Ok(latest) = read_memory(path) {
                let _ = service(
                    "stella",
                    "memory.document",
                    json!({"markdown":render_memory_md_document(&latest)}),
                )
                .await;
            }
        }
    }
    let _ = astrism_runtime::emit("mirage-updated", Value::Null);
}
fn agent_rows(value: &Value) -> impl Iterator<Item = &Value> {
    value
        .as_array()
        .or_else(|| value["agents"].as_array())
        .into_iter()
        .flatten()
}
fn key_for(row: &Value) -> Option<&str> {
    row["capabilities"]["agent_key"]
        .as_str()
        .or_else(|| row["agent_type"].as_str())
}
fn apply_to(settings: &Value, key: &str, custom: bool) -> bool {
    bool_setting(
        &settings["apply_agents"][key],
        key == "nexus" || (custom && bool_setting(&settings["default_for_custom"], false)),
    )
}
pub(super) async fn target_enabled(settings: &Value, key: &str) -> Result<bool, String> {
    if !settings["apply_agents"][key].is_null()
        || !bool_setting(&settings["default_for_custom"], false)
        || matches!(key, "nexus" | "swarm" | "native")
    {
        return Ok(apply_to(settings, key, false));
    }
    let agents = host("agent.list", json!({})).await?;
    let custom = agent_rows(&agents)
        .any(|a| a["custom"] == true && key_for(a).is_some_and(|k| canonical_target_key(k) == key));
    Ok(apply_to(settings, key, custom))
}
async fn panel(settings: &Value, state: &MirageState) -> Reply {
    let agents = host("agent.list", json!({})).await?;
    let mut catalog = vec![];
    let source = |k: &str| bool_setting(&settings["source_agents"][k], true);
    for (k, label, kind, mode) in [
        ("nexus", "Stella", "hub", "hub-system-prompt"),
        ("swarm", "Galaxia", "hub", "swarm-context"),
    ] {
        catalog.push(json!({"key":k,"label":label,"kind":kind,"injection_mode":mode,"available":true,"enabled":apply_to(settings,k,false),"source_enabled":source(k)}))
    }
    for a in agents
        .as_array()
        .or_else(|| agents["agents"].as_array())
        .into_iter()
        .flatten()
    {
        let Some(key) = a["capabilities"]["agent_key"]
            .as_str()
            .or_else(|| a["agent_type"].as_str())
        else {
            continue;
        };
        let label = a["capabilities"]["display_name"]
            .as_str()
            .or_else(|| a["name"].as_str())
            .unwrap_or(key);
        catalog.push(json!({"key":key,"label":label,"kind":if a["custom"]==true{"custom"}else{"agent"},"available":a["available"],"enabled":apply_to(settings,key,a["custom"]==true),"source_enabled":source(key),"injection_mode":"prompt-context-prefix"}));
    }
    let mut x = json!(state);
    let n = state.items.len();
    x["enabled"] = json!(true);
    x["settings"] = settings.clone();
    for k in ["takeover_nexus", "unified_memory", "default_for_custom"] {
        x[k] = json!(bool_setting(&settings[k], k != "default_for_custom"));
    }
    x["apply_agents"] = json!(catalog
        .iter()
        .map(|a| (a["key"].as_str().unwrap_or_default(), &a["enabled"]))
        .collect::<BTreeMap<_, _>>());
    x["source_agents"] = json!(catalog
        .iter()
        .map(|a| (a["key"].as_str().unwrap_or_default(), &a["source_enabled"]))
        .collect::<BTreeMap<_, _>>());
    x["stats"] = json!({"total_items":n,"pinned_items":state.items.iter().filter(|x|x.pinned&&!x.is_merged()).count(),"expired_items":state.items.iter().filter(|x|x.temporal_state=="expired"&&!x.is_merged()).count(),"active_items":state.items.iter().filter(|x|x.is_active_unmerged()).count(),"unified_items":state.items.iter().filter(|x|x.is_active_unmerged()&&normalize_scope(&x.scope)=="global").count(),"merged_items":state.items.iter().filter(|x|x.is_merged()).count(),"total_agent_count":catalog.len(),"applied_agent_count":catalog.iter().filter(|x|x["enabled"]==true).count(),"source_agent_count":catalog.iter().filter(|x|x["source_enabled"]==true).count()});
    x["agents_catalog"] = json!(catalog);
    Ok(x)
}

async fn patch(settings: &RwLock<Value>, patch: Value) -> Reply {
    let value = host("settings.patch", json!({"patch":patch})).await?;
    let mut s = settings.write().map_err(|e| e.to_string())?;
    if let Some(entries) = patch.as_object() {
        for (k, v) in entries {
            s[k] = v.clone()
        }
    }
    Ok(value)
}
fn cleared(s: &mut MirageState, p: &ResetParams) {
    if p.clear_items.unwrap_or(false) {
        s.items.clear();
        s.reset_at_ms = now_ms();
        s.last_source_watermark_ms = s.reset_at_ms;
        s.last_native_watermark_ms = s.reset_at_ms;
        s.deleted_content.clear();
        s.deleted_legacy_ids.clear();
        s.cross_agent_brief.clear();
        s.agent_signals.clear();
        s.refresh_summary();
    }
    if p.clear_summary.unwrap_or(false) {
        s.summary_md.clear();
        s.manual_summary = false
    }
    if p.clear_runs.unwrap_or(false) {
        s.runs.clear()
    }
}
pub(super) async fn command(path: &Path, settings: &Value, name: &str, p: &Value) -> Reply {
    if name == "state" {
        return panel(settings, &read_memory(path)?).await;
    }
    if name == "dreamNow" {
        let args: DreamNowParams = read(p)?;
        super::dream::run(
            path,
            settings,
            args.force.unwrap_or(true),
            args.prefer_llm.unwrap_or(true),
        )
        .await?;
        return panel(settings, &read_memory(path)?).await;
    }
    if name == "previewPrompt" {
        let target = canonical_target_key(p["target"].as_str().unwrap_or("nexus"));
        let enabled = target_enabled(settings, &target).await?;
        let prompt = if enabled {
            index_for(
                &read_memory(path)?,
                &target,
                settings["max_prompt_chars"].as_u64().unwrap_or(1600) as usize,
            )
        } else {
            String::new()
        };
        return Ok(
            json!({"canonical_target":target,"target":target,"enabled":enabled,"injection_mode":"prompt-context-prefix","chars":prompt.chars().count(),"prompt":prompt}),
        );
    }
    let lock = &PATH.get().ok_or("Not initialized")?.1;
    if matches!(name, "setAgentPolicies" | "setTuning") {
        let mut changes = p.clone();
        let map = changes.as_object_mut().ok_or("Missing settings object")?;
        map.retain(|_, v| !v.is_null());
        for k in ["apply_agents", "source_agents"] {
            if let Some(obj) = map.get_mut(k) {
                let mut merged = settings[k].as_object().cloned().unwrap_or_default();
                for (key, v) in obj.as_object().ok_or("Invalid agent policy")? {
                    merged.insert(canonical_target_key(key), v.clone());
                }
                *obj = json!(merged);
            }
        }
        patch(lock, changes).await?;
        let latest = lock.read().map_err(|e| e.to_string())?.clone();
        return panel(&latest, &read_memory(path)?).await;
    }
    if name == "saveSummary" && !p["takeover_nexus"].is_null() {
        patch(lock, json!({"takeover_nexus":p["takeover_nexus"]})).await?;
    }
    let legacy = if name == "importLegacy" {
        let snapshot = service("stella", "collaboration.snapshot", json!({"fields":["memories"]})).await?;
        read::<Vec<StellaMemory>>(&snapshot["memories"])?
    } else {
        vec![]
    };
    let (meta, state) = edit(path, |s| {
        match name {
            "upsertItem" => upsert_item(s, read(p)?)?,
            "deleteItem" => s.forget(p["id"].as_str().ok_or("Missing memory id")?, false),
            "togglePin" => {
                let id = p["id"].as_str().ok_or("Missing memory id")?;
                let item = s
                    .items
                    .iter_mut()
                    .find(|it| it.id == id)
                    .ok_or("Unknown memory id")?;
                item.pinned = !item.pinned;
                item.updated_at_ms = now_ms();
            }
            "saveSummary" => {
                let args: SaveSummaryParams = read(p)?;
                s.summary_md = args.summary_md.trim().into();
                s.manual_summary = !s.summary_md.is_empty()
            }
            "reset" => cleared(s, &read(p)?),
            "sleepConsolidate" => {
                let args: SleepConsolidateParams = read(p)?;
                let (candidate, report) = sleep_result(s, now_ms(), args.dry_run)?;
                if report.applied {
                    *s = candidate
                };
                return Ok(json!(report));
            }
            "importLegacy" => {
                let n = import_legacy_into_state(s, &legacy);
                s.takeover_migrated = true;
                s.refresh_summary();
                s.runs.insert(
                    0,
                    MirageRunRecord {
                        id: next_id("import"),
                        started_at_ms: now_ms(),
                        finished_at_ms: now_ms(),
                        mode: "legacy-import".into(),
                        model: "local".into(),
                        added: n,
                        ..Default::default()
                    },
                );
            }
            _ => return Err(format!("Unknown Mirage command: {name}")),
        }
        Ok(Value::Null)
    })?;
    let latest = lock.read().map_err(|e| e.to_string())?.clone();
    if name != "sleepConsolidate" || meta["applied"] == true {
        publish(&latest, &state).await;
    }
    let mut out = panel(&latest, &state).await?;
    if name == "sleepConsolidate" {
        let mut report = meta;
        report["state"] = out;
        out = report;
    }
    Ok(out)
}
