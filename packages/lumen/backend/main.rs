//! Isolated Lumen package. Only derived checkpoints under the Lumen directory
//! are writable; raw chat history is not an input or a target of mutations.
#![allow(dead_code)]
use astrism_runtime::Reply;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicU64, Ordering},
        OnceLock,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
const DEFAULT_SYNTHESIS_PROVIDER: &str = "magpie";
fn bool_setting(v: &Value, d: bool) -> bool {
    v.as_bool()
        .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
        .unwrap_or(d)
}
fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
fn write_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let mut tmp = tempfile::NamedTempFile::new_in(path.parent().unwrap_or(Path::new(".")))?;
    tmp.write_all(data)?;
    tmp.as_file().sync_all()?;
    tmp.persist(path)?;
    Ok(())
}
mod aureole;
mod state;
use state::*;
mod git;
use git::*;
mod identifiers;
use identifiers::*;
include!("settings_types.rs");
include!("synth_types.rs");
include!("mutations.rs");
include!("render.rs");
include!("list.rs");
#[derive(Deserialize, Default)]
#[serde(default)]
pub struct HerdrTurn {
    role: String,
    blocks: Vec<Block>,
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct Block {
    text: Option<String>,
    tool_name: Option<String>,
    input_preview: Option<String>,
    output_preview: Option<String>,
}
include!("turns.rs");
include!("trail_merge.rs");
include!("compaction.rs");
mod compression;
mod lifecycle;
include!("params.rs");
include!("snapshots.rs");
include!("crud.rs");
fn decode<T: serde::de::DeserializeOwned>(value: Value) -> Result<T, String> {
    serde_json::from_value(value).map_err(|e| e.to_string())
}
async fn with_trail(mut snapshot: Value) -> Value {
    if let Ok(events)=astrism_runtime::host("plugin.service",json!({"id":"trail","service":"project_events","params":{"cwd":snapshot["cwd"],"session_id":snapshot["session_id"]}})).await {
        if !events.is_null(){snapshot["edit_attribution"]=events;}
    }
    snapshot
}

static CONFIG: OnceLock<(PathBuf, Value)> = OnceLock::new();
#[tokio::main(flavor = "current_thread")]
async fn main() {
    astrism_runtime::run(handle).await;
}
async fn handle(method: String, r: Value) -> Reply {
    if method == "initialize" {
        let path = r["configPath"].as_str().ok_or("Missing configPath")?;
        CONFIG
            .set((PathBuf::from(path), r["settings"].clone()))
            .map_err(|_| "Already initialized")?;
        return Ok(Value::Null);
    }
    let (path, cfg) = CONFIG.get().ok_or("Lumen not initialized")?;
    if method == "activate" {
        if r["desktop"] == true {
            lifecycle::start(path.clone(), cfg.clone());
        }
        return Ok(Value::Null);
    }
    let (name, mut p) = match method.as_str() {
        "tool" => (r["name"].as_str(), r["arguments"].clone()),
        "command" => (r["command"].as_str(), r["params"].clone()),
        "service" => (r["service"].as_str(), r["params"].clone()),
        _ => return Err(format!("Unsupported Lumen method: {method}")),
    };
    if !p.is_object() {
        p = json!({})
    }
    for k in ["cwd", "session_id"] {
        if (r["context"]["native"] == true || p[k].as_str().unwrap_or("").is_empty())
            && r["context"][k].is_string()
        {
            p[k] = r["context"][k].clone()
        }
    }
    if method == "tool" && p["trail_entry"].is_object() && r["context"]["agent"].is_string() {
        p["trail_entry"]["actor"] = r["context"]["agent"].clone();
    }
    let cwd = p["cwd"].as_str().unwrap_or("");
    let sid = p["session_id"].as_str().unwrap_or("");
    let size = |key: &str, default: usize| {
        cfg[key]
            .as_u64()
            .map(|x| x as usize)
            .or_else(|| cfg[key].as_str().and_then(|s| s.parse().ok()))
            .unwrap_or(default)
    };
    let chars = size("max_prompt_chars", DEFAULT_MAX_PROMPT_CHARS);
    let mut config = Config::default();
    config.aster_compaction_percent = size(
        "aster_compaction_percent",
        DEFAULT_AUREOLE_COMPACTION_PERCENT,
    );
    config.max_prompt_chars = chars;
    config.max_trail_items = size("max_trail_items", DEFAULT_MAX_TRAIL_ITEMS);
    let command = name.unwrap_or("");
    match command {
        "context.config" => Ok(
            json!({"max_prompt_chars":chars,"max_trail_items":config.max_trail_items,"aster_compaction_percent":config.aster_compaction_percent,"write_hook":if matches!(cfg["fill_mode"].as_str().unwrap_or("agent"),"agent"|"both"){NORMAL_HOOK}else{""}}),
        ),

        "lifecycle" => lifecycle::dispatch(path, cfg, &config, &p).await,
        "context.read" | "context.render" | "checkpoint" => {
            aureole::service(path, command, &p).await
        }
        "project.state" => Ok(json!(load_project_state(path, cwd))),
        "archiveGraph" => {
            save_arch_cache(path, cwd, p["graph"].clone())?;
            Ok(Value::Null)
        }
        "session.summary" => {
            let text = format_session_prompt_context(path, sid, cwd, chars);
            Ok(if text.trim().is_empty() {
                Value::Null
            } else {
                Value::String(text)
            })
        }
        "project.summary" => {
            if cwd.trim().is_empty() {
                return Ok(Value::Null);
            }
            let summary = format_prompt_context(path, cwd, chars);
            Ok(if summary.is_empty() {
                Value::Null
            } else {
                Value::String(summary)
            })
        }
        "synthesizeProject" | "synthesizeSession" => {
            compression::synthesize(path, cfg, &config, command, &p).await
        }

        "getState" | "refreshProject" | "upsertRequirement" | "deleteRequirement"
        | "setSummary" | "recordTrail" | "clearTrail" => {
            let cwd = if cwd.is_empty() {
                list_projects_summary(path)
                    .first()
                    .and_then(|v| v["cwd"].as_str())
                    .unwrap_or("")
                    .to_owned()
            } else {
                cwd.to_owned()
            };
            if command == "recordTrail" && p["actor"].is_null() {
                p["actor"] = p["source"].clone();
            }
            if command == "recordTrail" && p["kind"] == "edit" {
                mark_arch_dirty(path, &cwd);
            }
            let state = project_command(path, &config, cwd, command, p)?;
            Ok(with_trail(project_snapshot(path, &config, cfg.clone(), &state)).await)
        }
        "getSessionState"
        | "setSessionGoal"
        | "upsertSessionRequirement"
        | "deleteSessionRequirement"
        | "recordSessionTrail"
        | "clearSessionTrail" => {
            let state = session_command(path, &config, command, p)?;
            Ok(with_trail(session_snapshot(&state)).await)
        }

        "listProjects" => Ok(json!({"projects":list_projects_summary(path)})),
        "previewPrompt" => {
            let n = p["max_chars"].as_u64().map(|x| x as usize).unwrap_or(chars);
            let s = format_prompt_context(path, cwd, n);
            Ok(json!({"cwd":cwd,"max_chars":n,"chars":s.chars().count(),"prompt":s}))
        }
        "lumen_get_state" => {
            if cwd.trim().is_empty() {
                return Err("缺少项目目录".into());
            }
            let mut out = json!({"ok":true,"cwd":cwd,"state":load_project_state(path,cwd),"summary":format_prompt_context(path,cwd,chars)});
            if !sid.is_empty() {
                let session = load_session_state(path, sid, cwd);
                if !session.load_error.is_empty() {
                    return Err(session.load_error);
                }
                out["session_state"] = json!(session);
            }
            Ok(out)
        }
        "lumen_update_state" => {
            if cfg["fill_mode"] == "model" {
                return Ok(json!({"ok":false,"skipped":true,"reason":"model_only"}));
            }
            let result =
                apply_agent_update(path, &p, size("max_trail_items", DEFAULT_MAX_TRAIL_ITEMS))?;
            let _ = astrism_runtime::emit(
                EVENT_UPDATED,
                json!({"cwd":cwd,"session_id":sid,"state":result["state"]}),
            );
            Ok(result)
        }
        other => Err(format!("Unknown Lumen operation: {other}")),
    }
}

#[cfg(test)]
mod tests;
include!("hook_prompt.rs");
