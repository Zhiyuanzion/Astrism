//! Disk-backed, on-demand Mirage memory retrieval. Ranking is only run by a
//! request for search; no user query, historical prompt or transcript is mutated.
#![allow(dead_code)]
use astrism_runtime::Reply;
use chrono::{DateTime, Datelike, FixedOffset, Local, Timelike};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Map;
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        OnceLock,
    },
    time::{SystemTime, UNIX_EPOCH},
};
fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
fn default_scope() -> String {
    "global".into()
}
const DEFAULT_SEARCH_LIMIT: usize = 8;
const SLEEP_CONSOLIDATION_JACCARD_THRESHOLD: f64 = 0.55;
fn canonical_target_key(s: &str) -> String {
    let t = s.trim().to_ascii_lowercase();
    match t.as_str() {
        "stella" | "orchestrator" | "hub" => "nexus".into(),
        "galaxia" | "hive" => "swarm".into(),
        _ => t.strip_prefix("custom:").unwrap_or(&t).to_owned(),
    }
}
mod types;
use types::*;
mod text;
use text::*;
include!("ranking.rs");
include!("summarize.rs");
include!("memory_index.rs");
include!("storage_path.rs");
include!("recall.rs");
include!("visible.rs");
include!("sleep.rs");
const PLUGIN_ID: &str = "mirage";
fn next_id(prefix: &str) -> String {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    format!(
        "{prefix}-{}-{}-{}",
        now_ms(),
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    )
}
#[derive(Clone, Default, Deserialize)]
#[serde(default)]
pub struct StellaMemory {
    id: String,
    content: String,
    tag: String,
    created_at_ms: u64,
    pinned: bool,
}
include!("import.rs");
include!("index.rs");
include!("stella_ops.rs");
#[derive(Default, Deserialize)]
#[serde(default)]
pub struct HerdrTurn {
    role: String,
    timestamp: Option<String>,
    blocks: Vec<Block>,
}
#[derive(Default, Deserialize)]
#[serde(default)]
struct Block {
    block_type: String,
    text: Option<String>,
}
const MAX_RUNS: usize = 20;
const EXTRACTION_ERROR_MAX_CHARS: usize = 200;
include!("sources.rs");
include!("brief.rs");
include!("params.rs");
include!("upsert.rs");
include!("messages.rs");
include!("extraction.rs");
include!("merge.rs");
include!("checkpoint.rs");
include!("sleep_result.rs");
mod dream;
mod engine;
include!("document.rs");
static PATH: OnceLock<(PathBuf, std::sync::RwLock<Value>)> = OnceLock::new();
fn bool_setting(v: &Value, d: bool) -> bool {
    v.as_bool()
        .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
        .unwrap_or(d)
}
fn stella_memory(path: &Path, settings: &Value, p: &Value) -> Reply {
    if !bool_setting(&settings["takeover_nexus"], true) {
        return Ok(Value::Null);
    }
    engine::edit(path, |state| {
        match p["op"].as_str().unwrap_or("") {
            "add" => {
                if !bool_setting(&settings["source_agents"]["nexus"], true) {
                    return Ok(Value::Null);
                }
                let m: StellaMemory =
                    serde_json::from_value(p["memory"].clone()).map_err(|e| e.to_string())?;
                if import_legacy_into_state(state, &[m]) == 0 {
                    return Ok(Value::Null);
                }
                state.refresh_summary()
            }
            "delete" => state.forget(p["id"].as_str().ok_or("Missing memory id")?, true),
            "pin" => {
                pin_stella_memory(
                    state,
                    p["id"].as_str().ok_or("Missing memory id")?,
                    p["pinned"].as_bool().ok_or("Missing pinned value")?,
                );
            }
            "clear" => clear_stella_memory(state, now_ms()),
            op => return Err(format!("Unknown memory operation: {op}")),
        }
        Ok(Value::Null)
    })
    .map(|(v, _)| v)
}
fn read_memory(path: &Path) -> Result<MirageState, String> {
    match fs::read(path) {
        Ok(bytes) => parse_persisted_state(&bytes)
            .ok_or_else(|| format!("Invalid Mirage state: {}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            for filename in [
                "rolllog_dreaming.json",
                "rolllog-dreaming.json",
                "dreaming.json",
            ] {
                let legacy = path.with_file_name(filename);
                match fs::read(&legacy) {
                    Ok(bytes) => {
                        return parse_persisted_state(&bytes)
                            .ok_or_else(|| format!("Invalid Mirage state: {}", legacy.display()))
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => return Err(e.to_string()),
                }
            }
            Ok(MirageState::default())
        }
        Err(e) => Err(e.to_string()),
    }
}
#[tokio::main(flavor = "current_thread")]
async fn main() {
    astrism_runtime::run(handle).await;
}
async fn handle(method: String, r: Value) -> Reply {
    if method == "initialize" {
        let cfg = r["configPath"].as_str().ok_or("Missing configPath")?;
        PATH.set((
            resolve_mirage_path(Path::new(cfg)),
            std::sync::RwLock::new(r["settings"].clone()),
        ))
        .map_err(|_| "Already initialized")?;
        return Ok(Value::Null);
    }
    if method == "activate" {
        if r["desktop"] == true {
            dream::start()
        }
        return Ok(Value::Null);
    }
    let (name, p) = match method.as_str() {
        "command" => (r["command"].as_str(), &r["params"]),
        "tool" => (r["name"].as_str(), &r["arguments"]),
        "service" => (r["service"].as_str(), &r["params"]),
        _ => return Err(format!("Unsupported Mirage method: {method}")),
    };
    let (path, settings_lock) = PATH.get().ok_or("Mirage not initialized")?;
    let settings = &settings_lock.read().map_err(|e| e.to_string())?.clone();
    if name == Some("stella.takeover") {
        return Ok(json!(bool_setting(&settings["takeover_nexus"], true)));
    }
    if method == "command" && name != Some("search") {
        return engine::command(path, settings, name.unwrap_or(""), p).await;
    }
    if name == Some("stella.memory") {
        let out = stella_memory(path, settings, p)?;
        engine::publish(settings, &read_memory(path)?).await;
        return Ok(out);
    }
    if name == Some("context.enabled") {
        let target = canonical_target_key(p["agent"].as_str().ok_or("Missing index recipient")?);
        return Ok(json!(engine::target_enabled(settings, &target).await?));
    }
    let state = read_memory(path)?;
    if matches!(name, Some("stella.index" | "stella.recall"))
        && (!bool_setting(&settings["takeover_nexus"], true)
            || !bool_setting(&settings["apply_agents"]["nexus"], true))
    {
        return Ok(Value::Null);
    }
    if name == Some("stella.recall") {
        return Ok(json!(recall_for_target(
            &state,
            "nexus",
            p["query"].as_str().unwrap_or(""),
            None,
            None,
            p["limit"].as_u64().unwrap_or(3) as usize
        )));
    }
    if matches!(name, Some("stella.index" | "context.index")) {
        let target = if name == Some("stella.index") {
            "nexus"
        } else {
            p["agent"].as_str().ok_or("Missing index recipient")?
        };
        let target = canonical_target_key(target);
        if !engine::target_enabled(settings, &target).await? {
            return Ok(Value::Null);
        }
        let budget = settings["max_prompt_chars"]
            .as_u64()
            .or_else(|| {
                settings["max_prompt_chars"]
                    .as_str()
                    .and_then(|s| s.parse().ok())
            })
            .unwrap_or(1600);
        return Ok(Value::String(index_for(&state, &target, budget as usize)));
    }
    let q = p["query"].as_str().unwrap_or("");
    let limit = p["limit"]
        .as_u64()
        .map(|v| v as usize)
        .unwrap_or(DEFAULT_SEARCH_LIMIT);
    let scope = p["scope"].as_str();
    let cat = p["category"].as_str();
    let hits = match name.unwrap_or("") {
        "mirage_search" => {
            let target = r["context"]["agent"]
                .as_str()
                .filter(|s| !s.is_empty())
                .unwrap_or("global");
            recall_for_target(&state, target, q, scope, cat, limit)
        }
        "search" => search_items_filtered(
            &state,
            q,
            scope,
            cat,
            p["temporal_state"].as_str(),
            p["pinned_only"].as_bool().unwrap_or(false),
            limit,
        ),
        "sleep.preview" => {
            let now = now_ms();
            let plan = build_sleep_consolidation_plan(&state, now);
            let candidate = apply_sleep_consolidation_plan(&state, &plan, now);
            return Ok(
                json!({"applied":false,"verification":verify_consolidation_zero_loss(&state,&candidate),"plan":plan}),
            );
        }
        other => return Err(format!("Unknown Mirage operation: {other}")),
    };
    Ok(json!({"ok":true,"query":q,"count":hits.len(),"hits":hits}))
}

#[cfg(test)]
mod tests;
