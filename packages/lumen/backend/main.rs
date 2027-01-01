//! Lumen stores project and session memos. Its only source of model synthesis is Mirage Dream.
use astrism_runtime::Reply;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        OnceLock,
    },
    time::{SystemTime, UNIX_EPOCH},
};
mod state;
use state::*;
mod aureole;
mod dream;
mod memo;
use memo::*;
#[cfg(test)]
mod tests;
fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
fn decode<T: serde::de::DeserializeOwned>(v: Value) -> Result<T, String> {
    serde_json::from_value(v).map_err(|e| e.to_string())
}
fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut tmp = tempfile::NamedTempFile::new_in(path.parent().unwrap_or(Path::new(".")))?;
    tmp.write_all(bytes)?;
    tmp.as_file().sync_all()?;
    tmp.persist(path)?;
    Ok(())
}
fn text<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or("").trim()
}
fn inherit_context(params: &mut Value, context: &Value) {
    for (k, wire) in [("cwd", "cwd"), ("session_id", "sessionId")] {
        let supplied = context[wire]
            .as_str()
            .or_else(|| context[k].as_str())
            .filter(|s| !s.is_empty());
        if (context["native"] == true || text(params, k).is_empty()) && supplied.is_some() {
            params[k] = json!(supplied);
        }
    }
}
static CONFIG: OnceLock<(PathBuf, Value)> = OnceLock::new();
#[tokio::main(flavor = "current_thread")]
async fn main() {
    astrism_runtime::run(handle).await
}
async fn handle(method: String, r: Value) -> Reply {
    if method == "initialize" {
        CONFIG
            .set((
                PathBuf::from(r["configPath"].as_str().ok_or("Missing configPath")?),
                r["settings"].clone(),
            ))
            .map_err(|_| "Already initialized")?;
        return Ok(Value::Null);
    }
    let (path, cfg) = CONFIG.get().ok_or("Lumen not initialized")?;
    if method == "activate" {
        return Ok(Value::Null);
    }
    let (op, mut p) = match method.as_str() {
        "tool" => (text(&r, "name"), r["arguments"].clone()),
        "command" => (text(&r, "command"), r["params"].clone()),
        "service" => (text(&r, "service"), r["params"].clone()),
        _ => return Err(format!("Unexpected Lumen method {method}")),
    };
    if !p.is_object() {
        p = json!({})
    }
    inherit_context(&mut p, &r["context"]);
    let cwd = text(&p, "cwd");
    let sid = text(&p, "session_id");
    match op {
        "context.config" => Ok(
            json!({"max_prompt_chars":usize::MAX,"aster_compaction_percent":cfg["aster_compaction_percent"].as_u64().or_else(||cfg["aster_compaction_percent"].as_str()?.parse().ok()).unwrap_or(60),"write_hook":"上下文将被压缩。请用 lumen_update_state 把本次会话交接给自己：保留用户要什么、已验证的结果、影响后续的决定、仍卡在哪里和下一步。已有摘要就滚动更新，不要复述操作流水。只有明确完成的需求才更新其状态。"}),
        ),
        "context.read" | "context.render" | "checkpoint" => aureole::service(path, op, &p).await,
        "dream.sync" => dream::sync(path, &p["settings"], text(&p, "model")).await,
        "lifecycle" => {
            if text(&p, "event") == "FileWritten"
                && !text(&p, "result").is_empty()
                && !cwd.is_empty()
            {
                let _l = io_lock(path)?;
                let mut s = project(path, cwd)?;
                if let Some(g) = s.arch_cache.as_mut().and_then(Value::as_object_mut) {
                    if g.get("dirty") != Some(&Value::Bool(true)) {
                        g.insert("dirty".into(), json!(true));
                        save_project(path, &s)?;
                    }
                }
            }
            Ok(Value::Null)
        }
        "previewPrompt" => {
            let pr = project(path, cwd)?;
            let prompt = render(&pr.project_status.summary, &pr.user_requirements);
            Ok(json!({"cwd":cwd,"prompt":prompt,"chars":prompt.chars().count()}))
        }
        "archiveGraph" => {
            let _lock = io_lock(path)?;
            let mut s = project(path, cwd)?;
            let mut g = p["graph"].clone();
            if let Some(m) = g.as_object_mut() {
                m.entry("dirty").or_insert(json!(false));
                m.entry("cached_at_ms").or_insert(json!(now_ms()));
            }
            s.arch_cache = Some(g);
            save_project(path, &s)?;
            Ok(Value::Null)
        }
        "project.state" => Ok(json!(project(path, cwd)?)),
        "project.summary" | "session.summary" => {
            if cwd.is_empty() && op == "project.summary" {
                return Ok(Value::Null);
            }
            let s = if op == "session.summary" {
                let s = session(path, sid, cwd)?;
                render(&s.summary, &s.requirements)
            } else {
                let p = project(path, cwd)?;
                render(&p.project_status.summary, &p.user_requirements)
            };
            Ok(if s.is_empty() { Value::Null } else { json!(s) })
        }
        "listProjects" => Ok(json!({"projects":project_list(path)?})),
        "getState" | "refreshProject" => {
            let chosen = if cwd.is_empty() {
                project_list(path)?
                    .first()
                    .map(|v| text(v, "cwd").to_owned())
                    .unwrap_or_default()
            } else {
                cwd.into()
            };
            let s = if chosen.is_empty() {
                Project::default()
            } else {
                project(path, &chosen)?
            };
            Ok(with_trail(project_view(&s)).await)
        }
        "getSessionState" => Ok(with_trail(session_view(&session(path, sid, cwd)?)).await),
        "lumen_get_state" => {
            let mut out = json!({"ok":true,"cwd":cwd,"state":Value::Null,"summary":""});
            if !cwd.is_empty() {
                let pr = project(path, cwd)?;
                out["state"] = project_view(&pr);
                out["summary"] = json!(render(&pr.project_status.summary, &pr.user_requirements));
            }
            if !sid.is_empty() {
                out["session_state"] = session_view(&session(path, sid, cwd)?);
            }
            Ok(out)
        }
        "lumen_update_state"
        | "upsertRequirement"
        | "deleteRequirement"
        | "setSummary"
        | "setSessionSummary"
        | "upsertSessionRequirement"
        | "deleteSessionRequirement" => {
            let (ss, s) = write_memo(path, op, &p)?;
            if ss
                && method == "tool"
                && r["context"]["native"] != true
                && !text(&p, "summary").is_empty()
            {
                // A task-end memo covers the transcript the external agent just worked on.
                // Only Dream's cursor changes; this is never a native history-trimming boundary.
                if let Ok(history) =
                    astrism_runtime::host("session.history", json!({"session_id":sid})).await
                {
                    if let Some(turns) = history.as_array() {
                        let _l = io_lock(path)?;
                        let mut latest = session(path, sid, cwd)?;
                        // A tool is running inside the current exchange. Even if the provider
                        // has published partial assistant text, the entire last exchange is open.
                        let n = turns
                            .iter()
                            .rposition(|t| t["role"] == "user")
                            .and_then(|last| {
                                turns[..last].iter().rposition(|t| t["role"] == "assistant")
                            })
                            .map_or(0, |i| i + 1);
                        if s["revision"] == latest.revision && n > latest.dream_turns {
                            latest.dream_turns = n;
                            latest.last_turn = text(&turns[n - 1], "id").into();
                            save_session_state_unlocked(path, &latest)?;
                        }
                    }
                }
            }
            let _ = astrism_runtime::emit(
                "lumen-updated",
                json!({"cwd":cwd,"session_id":if ss{sid}else{""}}),
            );
            if op == "lumen_update_state" {
                Ok(json!({"ok":true,"scope":if ss{"session"}else{"project"},"state":s}))
            } else {
                Ok(with_trail(s).await)
            }
        }
        other => Err(format!("Unknown Lumen operation: {other}")),
    }
}
async fn with_trail(mut snap: Value) -> Value {
    if !text(&snap, "cwd").is_empty() {
        if let Ok(v)=astrism_runtime::host("plugin.service",json!({"id":"trail","service":"project_events","params":{"cwd":snap["cwd"],"session_id":snap["session_id"]}})).await{if !v.is_null(){snap["edit_attribution"]=v}}
    }
    snap
}
