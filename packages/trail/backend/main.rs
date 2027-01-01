//! Reads and appends records in the existing Trail store. The event records are never rewritten.
mod provenance;
mod watch;
use astrism_runtime::Reply;
use serde_json::{json, Value};
use std::{
    path::{Path, PathBuf},
    sync::OnceLock,
    time::{SystemTime, UNIX_EPOCH},
};
static CONFIG: OnceLock<PathBuf> = OnceLock::new();
static WATCH_DISK: OnceLock<bool> = OnceLock::new();
pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
#[tokio::main]
async fn main() {
    astrism_runtime::run(handle).await;
}
async fn handle(method: String, request: Value) -> Reply {
    if method == "initialize" {
        let _ = WATCH_DISK.set(request["settings"]["watchDisk"] != false);
        CONFIG
            .set(
                request["configPath"]
                    .as_str()
                    .ok_or("missing configPath")?
                    .into(),
            )
            .map_err(|_| "Trail already initialized")?;
        return Ok(Value::Null);
    }
    if method != "service" {
        return Err(format!("Unknown Trail method: {method}"));
    }
    let cfg = CONFIG.get().ok_or("Trail not initialized")?;
    let op = request["service"].as_str().ok_or("missing service")?;
    let p = &request["params"];
    if op == "watch_start" {
        return watch::start(p).await;
    }
    if op == "watch_finish" {
        return watch::finish(p).await;
    }
    let args = p.clone();
    let op = op.to_owned();
    tokio::task::spawn_blocking(move || {
        let p = &args;
        let get = |k: &str| p[k].as_str().ok_or_else(|| format!("Missing {k}"));
        let opt = |k: &str| p[k].as_str().map(str::to_owned);
        match op.as_str() {
            "project_events" => Ok(json!(provenance::project_events(
                cfg,
                Path::new(get("cwd")?),
                p["session_id"].as_str()
            ))),
            "review" => Ok(provenance::review(
                cfg,
                Path::new(get("cwd")?),
                get("path")?,
                get("diff")?,
            )),
            "text_hunks" => Ok(json!(provenance::text_hunks(get("before")?, get("after")?))),
            "fingerprints" => Ok(json!(provenance::fingerprints(get("diff")?))),
            "record_changes" => {
                let mut files = p["files"].as_array().ok_or("Missing files")?.clone();
                for file in &mut files {
                    let Some(path) = file["move_path"].as_str().or_else(|| file["path"].as_str())
                    else {
                        continue;
                    };
                    if let Some(event) = provenance::record(
                        cfg,
                        get("cwd")?,
                        path,
                        get("agent")?,
                        opt("actual_model"),
                        opt("requested_model"),
                        get("session_id")?,
                        opt("turn_id"),
                        get("tool_id")?,
                        file["diff"]
                            .as_str()
                            .map(provenance::fingerprints)
                            .unwrap_or_default(),
                        "structured_file_change",
                    ) {
                        file["attribution"] = event;
                    }
                }
                Ok(json!(files))
            }
            "record" => provenance::record(
                cfg,
                get("cwd")?,
                get("path")?,
                get("agent")?,
                opt("actual_model"),
                opt("requested_model"),
                get("session_id")?,
                opt("turn_id"),
                get("tool_id")?,
                serde_json::from_value(p["hunks"].clone()).map_err(|e| e.to_string())?,
                get("evidence")?,
            )
            .ok_or_else(|| "Trail could not record scoped edit".into()),
            _ => Err(format!("Unknown Trail service: {op}")),
        }
    })
    .await
    .map_err(|e| e.to_string())?
}
