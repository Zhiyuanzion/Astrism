mod codex;
mod prompt;
use astrism_runtime::{host, Reply};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{LazyLock, Mutex, OnceLock},
    time::{Duration, Instant},
};
use tokio::sync::watch;
#[derive(Clone, Deserialize)]
struct RecentMessage {
    role: String,
    content: String,
}
static SETTINGS: LazyLock<Mutex<Value>> = LazyLock::new(|| Mutex::new(json!({})));
static SNAPSHOTS: LazyLock<Mutex<HashMap<String, Value>>> = LazyLock::new(Mutex::default);
static ACTIVE: LazyLock<Mutex<HashMap<String, watch::Sender<bool>>>> =
    LazyLock::new(Mutex::default);
static ENV: OnceLock<(PathBuf, bool)> = OnceLock::new();
fn enabled(s: &Value, agent: &str) -> bool {
    s[format!("agent_{agent}")].as_bool().unwrap_or(false)
}
// Existing settings can arrive as a map. Normalize once at the package boundary
// rather than maintaining two sources for a toggle throughout the runtime.
fn flatten_policies(settings: &mut Value) {
    let Some(fields) = settings.as_object_mut() else {
        return;
    };
    if let Some(Value::Object(old)) = fields.remove("agent_policies") {
        for (key, v) in old {
            if v.is_boolean() {
                fields.insert(format!("agent_{key}"), v);
            }
        }
    }
}
fn state() -> Value {
    let mut v = SETTINGS.lock().unwrap().clone();
    let mut policies = json!({});
    if let Some(map) = v.as_object() {
        for k in map
            .keys()
            .filter_map(|k| k.strip_prefix("agent_"))
            .filter(|k| *k != "policies")
        {
            policies[k] = json!(enabled(&v, k));
        }
    }
    v["agent_policies"] = policies;
    v["prompt_preview"] = json!(prompt::build_prediction_prompt());
    v
}
fn sync(s: &Value, deactivate: bool) -> Reply {
    let (path, desktop) = ENV.get().ok_or("Not initialized")?;
    if !desktop {
        return Ok(Value::Null);
    }
    codex::sync(
        path,
        (!deactivate && s["takeover_codex"] == true).then(|| enabled(s, "codex")),
    )
}
fn skipped(reason: &str) -> Value {
    json!({"prediction":null,"skipped":true,"reason":reason})
}
async fn sample(s: &Value, mut p: Value, id: &str, agent: &str) -> Reply {
    let started = Instant::now();
    let mode = p["mode"]
        .as_str()
        .or(s["mode"].as_str())
        .unwrap_or("efficient")
        .to_owned();
    let prompt = prompt::build_prediction_prompt();
    let mut reply = None;
    let mut model = None;
    let mut strategy = "efficient-lumen".to_string();
    if mode == "boost" {
        let snap = SNAPSHOTS.lock().unwrap().remove(id);
        if let Some(mut snap) = snap {
            let messages = snap["messages"]
                .as_array_mut()
                .ok_or("Invalid request snapshot")?;
            messages.push(json!({"role":"user","content":prompt}));
            model = snap["model"].as_str().map(str::to_owned);
            snap["effort"] = snap["thinking"].take();
            reply = Some(host("model.chat", snap).await?);
            strategy = "native-context".into();
        } else if agent != "native" {
            p["prompt"] = json!(prompt);
            p["timeout"] = s["timeout_secs"].clone();
            let ext = host("agent.predictFromSession", p.clone()).await?;
            if ext["nativeManaged"] == true {
                return Ok(skipped("agent_native_managed"));
            }
            if ext["available"] == true {
                model = ext["model"].as_str().map(str::to_owned);
                strategy = ext["strategy"].as_str().unwrap_or("adapter-boost").into();
                reply = Some(ext);
            }
        }
    }
    let actual = if reply.is_some() {
        "boost"
    } else {
        "efficient"
    };
    let r = if let Some(r) = reply {
        r
    } else {
        let Some(selected) = s["efficient_model"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            return Ok(skipped("efficient_model_unconfigured"));
        };
        let mut summary = p["lumen_context"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .map(str::to_owned);
        if summary.is_none() {
            if let Some(cwd) = p["cwd"].as_str().filter(|s| !s.is_empty()) {
                summary = host(
                    "plugin.service",
                    json!({"id":"lumen","service":"project.summary","params":{"cwd":cwd}}),
                )
                .await
                .ok()
                .and_then(|v| v.as_str().map(str::to_owned));
            }
        }
        let recent: Vec<RecentMessage> =
            serde_json::from_value(p.get("recent_messages").cloned().unwrap_or(json!([])))
                .map_err(|e| e.to_string())?;
        let messages = prompt::build_efficient_messages(
            summary.as_deref(),
            &prompt::pair_recent_turns(&recent),
        );
        model = Some(selected.into());
        host("model.chat", json!({"model":selected,"messages":messages})).await?
    };
    Ok(
        json!({"prediction":prompt::parse_prediction_response(r["content"].as_str().unwrap_or_default()),"agent":agent,
        "mode":actual,"requested_mode":mode,"strategy":strategy,"model":r["reported_model"].as_str().or(model.as_deref()),
        "input_tokens":r["prompt_tokens"],"cached_tokens":r["cached_tokens"],"cached":r["cached_tokens"].as_u64().map(|n|n>0),"elapsed_ms":started.elapsed().as_millis()}),
    )
}
struct Pending(String, watch::Sender<bool>);
impl Drop for Pending {
    fn drop(&mut self) {
        let mut a = ACTIVE.lock().unwrap();
        if a.get(&self.0).is_some_and(|v| v.same_channel(&self.1)) {
            a.remove(&self.0);
        }
    }
}
async fn predict(s: Value, p: Value) -> Reply {
    let agent = p["agent"].as_str().unwrap_or("").trim().to_lowercase();
    let id = p["session_id"].as_str().unwrap_or("").trim().to_owned();
    if id.is_empty() || agent.is_empty() {
        return Ok(skipped("missing_session"));
    }
    if !enabled(&s, &agent) {
        return Ok(skipped("agent_disabled"));
    }
    // This CLI already owns its prediction surface; no second model request.
    if agent == "codex" {
        return Ok(skipped("codex_native_managed"));
    }
    let (tx, mut rx) = watch::channel(false);
    if let Some(prev) = ACTIVE.lock().unwrap().insert(id.clone(), tx.clone()) {
        let _ = prev.send(true);
    }
    let _pending = Pending(id.clone(), tx);
    let secs = s["timeout_secs"].as_u64();
    let deadline = async {
        if let Some(secs) = secs.filter(|n| *n > 0) {
            tokio::time::sleep(Duration::from_secs(secs)).await
        } else {
            std::future::pending::<()>().await
        }
    };
    tokio::select! {r=sample(&s,p,&id,&agent)=>r,_=rx.changed()=>Ok(json!({"prediction":null,"cancelled":true})),_=deadline=>Err("预测超时".into())}
}
async fn handle(method: &str, mut msg: Value) -> Reply {
    if method == "initialize" {
        let config = PathBuf::from(msg["configPath"].as_str().ok_or("Missing configPath")?);
        ENV.set((
            config
                .parent()
                .ok_or("Invalid config path")?
                .join("spark/codex-previous.json"),
            msg["desktop"] == true,
        ))
        .map_err(|_| "Already initialized")?;
        let mut settings = msg["settings"].take();
        flatten_policies(&mut settings);
        *SETTINGS.lock().unwrap() = settings;
        return Ok(Value::Null);
    }
    let s = SETTINGS.lock().unwrap().clone();
    if method == "activate" || method == "deactivate" {
        return sync(&s, method == "deactivate");
    }
    let mut p = msg["params"].take();
    let id = p["session_id"].as_str().unwrap_or("").to_owned();
    if method == "service" && msg["service"] == "request.snapshot" {
        let agent = p["agent"].as_str().unwrap_or("");
        let on = s["mode"] == "boost" && enabled(&s, agent);
        let mut map = SNAPSHOTS.lock().unwrap();
        return match p["op"].as_str() {
            Some("begin") => {
                map.remove(&id);
                Ok(json!(on))
            }
            Some("complete") => {
                if on {
                    map.insert(id, p["context"].take());
                }
                Ok(Value::Null)
            }
            _ => Err("Unknown snapshot operation".into()),
        };
    }
    if method != "command" {
        return Err(format!("Unknown method {method}"));
    }
    match msg["command"].as_str() {
        Some("state") => Ok(state()),
        Some("predict") => predict(s, p).await,
        Some("cancel") => {
            if id.is_empty() {
                ACTIVE.lock().unwrap().drain().for_each(|(_, v)| {
                    let _ = v.send(true);
                });
                SNAPSHOTS.lock().unwrap().clear();
            } else {
                if let Some(v) = ACTIVE.lock().unwrap().remove(&id) {
                    let _ = v.send(true);
                }
                SNAPSHOTS.lock().unwrap().remove(&id);
            }
            Ok(json!({"cancelled":true}))
        }
        Some("setMode" | "setTuning" | "setPolicies") => {
            if let Some(v) = p.get("mode") {
                if v != "boost" && v != "efficient" {
                    return Err("mode 必须为 efficient 或 boost".into());
                }
            }
            flatten_policies(&mut p);
            let patch = p.as_object().ok_or("Expected settings object")?.clone();
            host("settings.patch", json!({"patch":patch})).await?;
            {
                let mut s = SETTINGS.lock().unwrap();
                s.as_object_mut().ok_or("Invalid settings")?.extend(patch);
            }
            let mut v = state();
            v["codex_takeover"] = sync(&v, false)?;
            Ok(v)
        }
        Some("syncCodex") => {
            let mut v = state();
            v["codex_takeover"] = sync(&v, false)?;
            Ok(v)
        }
        _ => Err("Unknown command".into()),
    }
}
#[tokio::main(flavor = "current_thread")]
async fn main() {
    astrism_runtime::run(|m, p| async move { handle(&m, p).await }).await
}
