//! Collect only user-originated evidence; do not checkpoint discarded, failed,
//! or truncated input. The host supplies read-only transcript capabilities.
use super::*;
use astrism_runtime::host;
use engine::{edit, read, service};
fn allowed(settings: &Value, key: &str) -> bool {
    bool_setting(&settings["source_agents"][key], true)
}
async fn collect(
    settings: &Value,
    current: &MirageState,
    force: bool,
) -> Result<SourceDigest, String> {
    let after = if force {
        0
    } else {
        current.last_source_watermark_ms
    };
    let native_after = if force {
        0
    } else {
        current.last_native_watermark_ms
    };
    let mut out = SourceDigest {
        watermark_ms: after,
        native_watermark_ms: native_after,
        time_zone: local_time_zone_offset(),
        ..Default::default()
    };
    let inventory: Value = host("plugins.list", json!({})).await?;
    let installed = |id: &str| {
        inventory
            .as_array()
            .into_iter()
            .flatten()
            .any(|v| v.as_str() == Some(id) || v["id"] == id)
    };
    if installed("stella") {
        let fields = if allowed(settings, "nexus") {
            json!(["brain_model", "messages", "memories"])
        } else {
            json!(["brain_model"])
        };
        let v = service("stella", "collaboration.snapshot", json!({"fields":fields})).await?;
        out.brain_model = v["brain_model"].as_str().unwrap_or("").into();
        if allowed(settings, "nexus") {
            out.legacy_memories = read(v.get("memories").unwrap_or(&json!([])))?;
            for m in v["messages"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|m| m["role"] == "user")
            {
                let ts = m["timestamp_ms"].as_u64().unwrap_or(0);
                out.watermark_ms = out.watermark_ms.max(ts);
                if ts > after {
                    let text = strip_injected_memory_blocks(m["content"].as_str().unwrap_or(""));
                    if !text.trim().is_empty() {
                        out.nexus_msgs.push(("user".into(), text, ts));
                    }
                }
            }
        }
    }
    if installed("swarm-rooms") && allowed(settings, "swarm") {
        let v = service("swarm-rooms", "collaboration.snapshot", json!({"fields":["swarm_rooms"]})).await?;
        for m in v["swarm_rooms"]
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|room| room["messages"].as_array().into_iter().flatten())
            .filter(|m| m["sender_type"] == "user")
        {
            let ts = m["timestamp_ms"].as_u64().unwrap_or(0);
            out.watermark_ms = out.watermark_ms.max(ts);
            if ts > after {
                let text = strip_injected_memory_blocks(m["content"].as_str().unwrap_or(""));
                if !text.trim().is_empty() {
                    out.swarm_msgs.push(("user".into(), text, ts));
                }
            }
        }
    }
    if bool_setting(&settings["scan_agent_logs"], true) {
        let sessions: Vec<Value> = read(&host("transcript.list", json!({})).await?)?;
        let mut signals = BTreeMap::new();
        let mut seen = BTreeSet::new();
        for m in sessions {
            let agent = canonical_target_key(m["agent"].as_str().unwrap_or(""));
            if !allowed(settings, &agent) {
                continue;
            }
            let native = m["native"] == true;
            let prior = if native { native_after } else { after };
            let ts = m["updated_ms"].as_u64().unwrap_or(0);
            let id = m["id"].as_str().ok_or("Invalid transcript inventory")?;
            if !seen.insert(id.to_owned()) {
                continue;
            }
            let mut excerpt = current
                .agent_signals
                .iter()
                .find(|s| s.agent == agent && s.latest_at_ms == ts)
                .map(|s| s.excerpt.clone())
                .unwrap_or_default();
            if ts > prior {
                let page = host("transcript.read", json!({"id":id})).await?;
                // Do not send a partially read transcript to inference on a recurring loop.
                if page["byte_clipped"] == true {
                    return Err("记录未完整读取，未发起模型请求或推进水位".into());
                }
                let turns: Vec<HerdrTurn> = read(&page["turns"])?;
                if let Some(text) =
                    user_snippets(&turns, &agent, ts, prior, &mut out.rollout_snippets)
                {
                    excerpt = text
                }
                out.scanned_rollout_sessions += 1;
            }
            if native {
                out.native_watermark_ms = out.native_watermark_ms.max(ts)
            } else {
                out.watermark_ms = out.watermark_ms.max(ts)
            }
            record_signal(
                &mut signals,
                &agent,
                m["title"].as_str().unwrap_or(""),
                m["cwd"].as_str().unwrap_or(""),
                ts,
                &excerpt,
            );
        }
        out.agent_signals = signals.into_values().collect();
        out.agent_signals
            .sort_by_key(|s| std::cmp::Reverse(s.latest_at_ms));
        out.rollout_snippets.sort_by_key(|s| s.2);
    }
    let valid = |text: &str, ts: u64| {
        (current.reset_at_ms == 0 || ts > current.reset_at_ms)
            && !current.deleted_content.contains(&content_digest(text))
    };
    out.legacy_memories.retain(|m| {
        !current.deleted_legacy_ids.contains(&m.id) && valid(&m.content, m.created_at_ms)
    });
    out.nexus_msgs.retain(|(_, t, s)| valid(t, *s));
    out.swarm_msgs.retain(|(_, t, s)| valid(t, *s));
    out.rollout_snippets.retain(|(_, t, s)| valid(t, *s));
    out.agent_signals
        .retain(|s| valid(&s.excerpt, s.latest_at_ms));
    Ok(out)
}
static RUN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
pub(super) async fn run(
    path: &Path,
    settings: &Value,
    force: bool,
    prefer: bool,
) -> Result<bool, String> {
    let _run = RUN.lock().await;
    let before = read_memory(path)?;
    let started = now_ms();
    let d = collect(settings, &before, force).await?;
    let provider = settings["synthesis_provider"].as_str().unwrap_or("magpie");
    let cli = provider != "magpie";
    let model = if cli {
        settings["synthesis_cli_model"]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or(provider)
    } else {
        settings["synthesis_model"]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or(&d.brain_model)
    };
    // Project-memo progress is independent of Mirage's global memory watermark.
    // Each Dream gives Lumen one opportunity to reconcile unsummarized session
    // deltas; Lumen has its own per-session cursor and skips unchanged inputs.
    let mut lumen_changed = false;
    if prefer && !model.is_empty() {
        let inventory = host("plugins.list", json!({})).await?;
        let enabled = inventory.as_array().into_iter().flatten()
            .any(|v| v.as_str() == Some("lumen") || v["id"] == "lumen");
        if enabled {
            match service("lumen", "dream.sync", json!({"settings":settings,"model":model})).await {
                Ok(result) => {
                    lumen_changed = result["sessions_updated"].as_u64().unwrap_or(0) > 0
                        || result["projects_updated"].as_u64().unwrap_or(0) > 0;
                    for error in result["errors"].as_array().into_iter().flatten() {
                        eprintln!("Lumen dream: {error}");
                    }
                }
                Err(error) => eprintln!("Lumen dream: {error}"),
            }
        }
    }
    if !force
        && before.last_dream_at_ms > 0
        && d.watermark_ms <= before.last_source_watermark_ms
        && d.native_watermark_ms <= before.last_native_watermark_ms
    {
        return Ok(lumen_changed);
    }
    let evidence = !d.rollout_snippets.is_empty()
        || !d.nexus_msgs.is_empty()
        || !d.swarm_msgs.is_empty()
        || !d.legacy_memories.is_empty();
    let outcome = if prefer && evidence && !model.is_empty() {
        let messages = dream_messages(&before, &d, "")?;
        run_llm_with_fallback(model,if cli{""}else{&d.brain_model},"",|model|{
            let messages=messages.clone();async move {
                let reply=if cli{host("model.synthesize",json!({"provider":provider,"cli_path":settings["synthesis_cli_path"].as_str().unwrap_or(""),"model":settings["synthesis_cli_model"].as_str().unwrap_or(""),"scope":"mirage:global","messages":messages})).await?}else{
                    host("model.chat",json!({"model":model,"messages":messages})).await?};
                let obj=extract_json_object(reply["content"].as_str().unwrap_or("")).ok_or("模型未返回有效记忆 JSON")?;
                serde_json::from_str(&obj).map_err(|e|e.to_string())
            }
        }).await
    } else {
        LlmSynthesisOutcome::skipped()
    };
    let latest = PATH
        .get()
        .unwrap()
        .1
        .read()
        .map_err(|e| e.to_string())?
        .clone();
    if latest != *settings {
        return Err("记忆配置已改变，丢弃旧整理结果".into());
    }
    let (_, state) = edit(path, |s| {
        if *s != before {
            return Err("记忆已更新，保留最新编辑".into());
        }
        *s = dream_checkpoint(before, &d, outcome, started, now_ms());
        Ok(())
    })?;
    engine::publish(settings, &state).await;
    Ok(true)
}
pub(super) fn start() {
    static STARTED: OnceLock<()> = OnceLock::new();
    if STARTED.set(()).is_err() {
        return;
    }
    tokio::spawn(async {
        tokio::time::sleep(std::time::Duration::from_secs(90)).await;
        loop {
            let Some((path, lock)) = PATH.get() else {
                return;
            };
            let Ok(cfg) = lock.read().map(|x| x.clone()) else {
                return;
            };
            let minutes = cfg["auto_dream_minutes"]
                .as_u64()
                .or_else(|| {
                    cfg["auto_dream_minutes"]
                        .as_str()
                        .and_then(|m| m.parse().ok())
                })
                .unwrap_or(30);
            if minutes > 0 {
                if let Err(e) = run(path, &cfg, false, true).await {
                    eprintln!("Mirage dream: {e}")
                }
            }
            tokio::time::sleep(std::time::Duration::from_secs(if minutes == 0 {
                60
            } else {
                minutes.saturating_mul(60)
            }))
            .await;
        }
    });
}
