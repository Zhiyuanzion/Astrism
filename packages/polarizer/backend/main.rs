mod masking;

use astrism_runtime::Reply;
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{LazyLock, Mutex, OnceLock},
};

static CONFIG: OnceLock<PathBuf> = OnceLock::new();
struct Turn {
    map: masking::Masked,
    streams: HashMap<String, masking::Stream>,
}
static TURNS: LazyLock<Mutex<HashMap<String, Turn>>> = LazyLock::new(Mutex::default);

async fn handle(method: &str, mut p: Value) -> Reply {
    if method == "initialize" {
        let path = p["configPath"].as_str().ok_or("Missing configPath")?;
        CONFIG
            .set(PathBuf::from(path))
            .map_err(|_| "Already initialized")?;
        return Ok(Value::Null);
    }
    let path = CONFIG.get().ok_or("Not initialized")?;
    if method == "command" {
        let count = match p["command"].as_str() {
            Some("status") => masking::count(path)?,
            Some("remember") => {
                masking::remember(path, p["params"]["value"].as_str().ok_or("请输入敏感内容")?)?
            }
            Some("clear") => {
                masking::clear(path)?;
                0
            }
            _ => return Err("Unknown command".into()),
        };
        return Ok(json!({"memory":count}));
    }
    if method != "service" || p["service"] != "request.transform" {
        return Err("Unknown service".into());
    }
    let p = &mut p["params"];
    let id = p["turn"].as_str().ok_or("Missing turn")?.to_owned();
    let turns = || TURNS.lock().map_err(|_| "Request mapping unavailable");
    match p["op"].as_str() {
        Some("prepare") => {
            let mut tools = p["tools"].take();
            let mut messages =
                std::mem::take(p["messages"].as_array_mut().ok_or("Missing messages")?);
            // Disk and regex scans must not block reply deltas from another turn.
            // Retain no plaintext mapping if the SDK cancels this call while it is scanning.
            let (messages, tools, map) = tokio::task::spawn_blocking(move || {
                let map = masking::prepare_all(path, &mut messages, &mut tools)?;
                Ok::<_, String>((messages, tools, map))
            })
            .await
            .map_err(|e| e.to_string())??;
            let hits = map.hits;
            if hits > 0 {
                turns()?.insert(
                    id,
                    Turn {
                        map,
                        streams: HashMap::new(),
                    },
                );
            }
            Ok(json!({"messages":messages,"hits":hits,"tools":tools}))
        }
        Some("restore") => {
            let turns = turns()?;
            let turn = turns.get(&id).ok_or("Request mapping expired")?;
            let mut value = p["value"].take();
            turn.map.restore_value(&mut value);
            Ok(value)
        }
        Some("delta") => {
            let mut turns = turns()?;
            let turn = turns.get_mut(&id).ok_or("Request mapping expired")?;
            let stream = p["stream"].as_str().ok_or("Missing stream")?;
            let delta = p["text"].as_str().ok_or("Missing text")?;
            Ok(json!(turn
                .streams
                .entry(stream.to_owned())
                .or_default()
                .push(&turn.map, delta, p["flush"] == true)))
        }
        Some("release") => {
            turns()?.remove(&id);
            Ok(Value::Null)
        }
        _ => Err("Unknown transform operation".into()),
    }
}
#[tokio::main(flavor = "current_thread")]
async fn main() {
    astrism_runtime::run(|method, p| async move { handle(&method, p).await }).await
}
