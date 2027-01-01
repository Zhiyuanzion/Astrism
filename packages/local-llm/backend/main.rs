//! Local runtime inspector. Only this installed package probes the configured endpoints.
use futures_util::future::join_all;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
const PLUGIN_ID: &str = "local-llm";
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct TestParams {
    endpoints: Option<String>,
    #[serde(rename = "apiKey")]
    api_key: Option<String>,
}

fn probe_http_client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        service_http_builder()
            .connect_timeout(Duration::from_millis(900))
            .timeout(Duration::from_millis(2400))
            .build()
            .expect("failed to build local-llm probe HTTP client")
    })
}

fn parse_endpoints(raw: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for piece in raw.split(|c| c == ',' || c == ';' || c == '\n' || c == '\r') {
        let trimmed = piece.trim().trim_end_matches('/');
        if trimmed.is_empty() {
            continue;
        }
        validate_endpoint(trimmed)?;
        let key = trimmed.to_ascii_lowercase();
        if seen.insert(key) {
            out.push(trimmed.to_string());
        }
    }
    if out.is_empty() {
        return Err("请至少填写一个有效的本地服务地址".into());
    }
    Ok(out)
}

async fn invoke(settings: &Value, command: &str, params: Value) -> Result<Value, String> {
    match command {
        "overview" => {
            let endpoints = parse_endpoints(settings["endpoints"].as_str().unwrap_or(""))?;
            let api_key = settings["apiKey"].as_str().unwrap_or("").trim();
            Ok(probe_all(&endpoints, api_key).await)
        }
        "test" => {
            let p: TestParams = decode(params)?;
            let raw_endpoints = p
                .endpoints
                .as_deref()
                .unwrap_or(settings["endpoints"].as_str().unwrap_or(""));
            let endpoints = parse_endpoints(raw_endpoints)?;
            let api_key = p
                .api_key
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| settings["apiKey"].as_str().unwrap_or("").trim());
            let overview = probe_all(&endpoints, api_key).await;
            let online = overview["online_count"].as_u64().unwrap_or(0);
            let total = overview["total_count"].as_u64().unwrap_or(0);
            if online == 0 {
                return Err(format!(
                    "已探测 {total} 个地址，当前均未检测到在线的本地推理服务"
                ));
            }
            let labels: Vec<String> = overview["runtimes"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|r| r["online"].as_bool() == Some(true))
                .filter_map(|r| r["engine_label"].as_str().map(str::to_string))
                .collect();
            Ok(json!({
                "ok": true,
                "online_count": online,
                "total_count": total,
                "message": format!("检测到 {online}/{total} 个本地推理服务在线（{}）", labels.join("、")),
            }))
        }
        _ => Err(format!("插件 {PLUGIN_ID} 不支持命令 {command}")),
    }
}

async fn probe_all(endpoints: &[String], api_key: &str) -> Value {
    let client = probe_http_client();
    let futures = endpoints.iter().map(|url| probe_one(client, url, api_key));
    let runtimes: Vec<Value> = join_all(futures).await;
    let online_count = runtimes
        .iter()
        .filter(|r| r["online"].as_bool() == Some(true))
        .count();
    json!({
        "fetched_at_ms": now_ms(),
        "online_count": online_count,
        "total_count": runtimes.len(),
        "runtimes": runtimes,
    })
}

async fn get_json(client: &reqwest::Client, url: &str, api_key: &str) -> Result<Value, String> {
    let mut req = client.get(url);
    if !api_key.is_empty() {
        req = req.bearer_auth(api_key);
    }
    let resp = req
        .send()
        .await
        .map_err(|e| service_message(&e.to_string(), api_key))?;
    let status = resp.status();
    if !status.is_success() {
        return Err(format!("HTTP {}", status.as_u16()));
    }
    resp.json::<Value>()
        .await
        .map_err(|e| service_message(&e.to_string(), api_key))
}

fn pick_u64(obj: &serde_json::Map<String, Value>, keys: &[&str]) -> Option<u64> {
    for k in keys {
        if let Some(v) = obj.get(*k) {
            if let Some(n) = v.as_u64() {
                return Some(n);
            }
            if let Some(f) = v.as_f64() {
                if f.is_finite() && f >= 0.0 {
                    return Some(f.round() as u64);
                }
            }
        }
    }
    None
}

fn pick_f64(obj: &serde_json::Map<String, Value>, keys: &[&str]) -> Option<f64> {
    for k in keys {
        if let Some(f) = obj.get(*k).and_then(Value::as_f64) {
            if f.is_finite() {
                return Some(f);
            }
        }
    }
    None
}

fn parse_reasoning_levels(model: &Value) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(arr) = model.get("reasoning_levels").and_then(Value::as_array) {
        for item in arr {
            if let Some(s) = item.as_str() {
                let t = s.trim();
                if !t.is_empty() && !out.iter().any(|x| x == t) {
                    out.push(t.to_string());
                }
            }
        }
    }
    if out.is_empty() {
        if let Some(arr) = model
            .get("supported_reasoning_levels")
            .and_then(Value::as_array)
        {
            for item in arr {
                let s = item
                    .as_str()
                    .or_else(|| item.get("effort").and_then(Value::as_str));
                if let Some(s) = s {
                    let t = s.trim();
                    if !t.is_empty() && !out.iter().any(|x| x == t) {
                        out.push(t.to_string());
                    }
                }
            }
        }
    }
    out
}

fn parse_openai_models(v1_models: &Value) -> Vec<Value> {
    let Some(arr) = v1_models.get("data").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for m in arr {
        let Some(obj) = m.as_object() else {
            continue;
        };
        let Some(id) = obj.get("id").and_then(Value::as_str) else {
            continue;
        };
        let context_length = pick_u64(
            obj,
            &["max_model_len", "context_length", "max_context_length"],
        )
        .or_else(|| {
            obj.get("meta")
                .and_then(Value::as_object)
                .and_then(|meta| pick_u64(meta, &["n_ctx", "n_ctx_train"]))
        });
        let loaded = match obj
            .get("status")
            .and_then(|s| s.get("value"))
            .and_then(Value::as_str)
        {
            Some("unloaded") | Some("loading") => false,
            Some("loaded") => true,
            _ => true,
        };
        let vision = obj
            .get("architecture")
            .and_then(|a| a.get("input_modalities"))
            .and_then(Value::as_array)
            .is_some_and(|mods| mods.iter().any(|x| x.as_str() == Some("image")));
        let levels = parse_reasoning_levels(m);
        let reasoning = obj
            .get("reasoning")
            .and_then(Value::as_bool)
            .unwrap_or(false)
            || !levels.is_empty();
        let owned_by = obj.get("owned_by").and_then(Value::as_str);
        out.push(json!({
            "id": id,
            "loaded": loaded,
            "context_length": context_length,
            "vision": vision,
            "reasoning": reasoning,
            "reasoning_levels": levels,
            "owned_by": owned_by,
            "size_bytes": Value::Null,
            "vram_bytes": Value::Null,
            "quantization": Value::Null,
            "parameter_size": Value::Null,
        }));
    }
    out
}

fn parse_ollama_models(ps: Option<&Value>, tags: Option<&Value>) -> Vec<Value> {
    let mut running: HashMap<String, &Value> = HashMap::new();
    if let Some(arr) = ps.and_then(|v| v.get("models")).and_then(Value::as_array) {
        for m in arr {
            if let Some(name) = m
                .get("name")
                .or_else(|| m.get("model"))
                .and_then(Value::as_str)
            {
                running.insert(name.to_string(), m);
            }
        }
    }
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    if let Some(arr) = ps.and_then(|v| v.get("models")).and_then(Value::as_array) {
        for m in arr {
            let Some(name) = m
                .get("name")
                .or_else(|| m.get("model"))
                .and_then(Value::as_str)
            else {
                continue;
            };
            seen.insert(name.to_string());
            let details = m.get("details").and_then(Value::as_object);
            out.push(json!({
                "id": name,
                "loaded": true,
                "context_length": m.get("context_length").and_then(Value::as_u64),
                "vision": false,
                "reasoning": false,
                "reasoning_levels": [],
                "owned_by": "ollama",
                "size_bytes": m.get("size").and_then(Value::as_u64),
                "vram_bytes": m.get("size_vram").and_then(Value::as_u64),
                "quantization": details.and_then(|d| d.get("quantization_level")).and_then(Value::as_str),
                "parameter_size": details.and_then(|d| d.get("parameter_size")).and_then(Value::as_str),
            }));
        }
    }
    if let Some(arr) = tags.and_then(|v| v.get("models")).and_then(Value::as_array) {
        for m in arr {
            let Some(name) = m
                .get("name")
                .or_else(|| m.get("model"))
                .and_then(Value::as_str)
            else {
                continue;
            };
            if !seen.insert(name.to_string()) {
                continue;
            }
            let details = m.get("details").and_then(Value::as_object);
            out.push(json!({
                "id": name,
                "loaded": running.contains_key(name),
                "context_length": Value::Null,
                "vision": false,
                "reasoning": false,
                "reasoning_levels": [],
                "owned_by": "ollama",
                "size_bytes": m.get("size").and_then(Value::as_u64),
                "vram_bytes": Value::Null,
                "quantization": details.and_then(|d| d.get("quantization_level")).and_then(Value::as_str),
                "parameter_size": details.and_then(|d| d.get("parameter_size")).and_then(Value::as_str),
            }));
        }
    }
    out
}

fn friendly_offline_reason(err: &str) -> String {
    let lower = err.to_ascii_lowercase();
    if lower.contains("refused") || lower.contains("10061") {
        "端口未监听（服务未启动）".into()
    } else if lower.contains("timed out") || lower.contains("timeout") {
        "连接超时".into()
    } else if lower.contains("dns") || lower.contains("resolve") {
        "无法解析主机地址".into()
    } else {
        err.chars().take(120).collect()
    }
}

async fn probe_one(client: &reqwest::Client, base: &str, api_key: &str) -> Value {
    let started = Instant::now();
    let health_url = format!("{base}/health");
    let models_url = format!("{base}/v1/models");
    let (health_res, models_res) = tokio::join!(
        get_json(client, &health_url, api_key),
        get_json(client, &models_url, api_key),
    );

    let health = health_res.as_ref().ok();
    let v1_models = models_res.as_ref().ok();

    // 1) PolyStrata fast path
    if health
        .and_then(|h| h.get("service"))
        .and_then(Value::as_str)
        == Some("strata")
    {
        let status_url = format!("{base}/v1/status");
        let metrics_url = format!("{base}/metrics");
        let slots_url = format!("{base}/slots");
        let (status_res, metrics_res, slots_res) = tokio::join!(
            get_json(client, &status_url, api_key),
            get_json(client, &metrics_url, api_key),
            get_json(client, &slots_url, api_key),
        );
        let status = status_res.ok();
        let metrics = metrics_res.ok();
        let slots = slots_res.ok();
        let models = v1_models.map(parse_openai_models).unwrap_or_default();
        let loaded = status
            .as_ref()
            .and_then(|s| s.get("loaded"))
            .and_then(Value::as_bool)
            .or_else(|| {
                health
                    .and_then(|h| h.get("loaded"))
                    .and_then(Value::as_bool)
            })
            .unwrap_or(!models.is_empty());
        let state = metrics
            .as_ref()
            .and_then(|m| m.get("live"))
            .and_then(|l| l.get("state"))
            .and_then(Value::as_str)
            .unwrap_or(if loaded { "idle" } else { "unloaded" });
        let active_model = status
            .as_ref()
            .and_then(|s| s.get("model"))
            .and_then(Value::as_str)
            .or_else(|| health.and_then(|h| h.get("model")).and_then(Value::as_str))
            .or_else(|| models.first().and_then(|m| m["id"].as_str()));
        let context_length = status
            .as_ref()
            .and_then(|s| s.get("context"))
            .and_then(|c| c.get("native"))
            .and_then(Value::as_u64)
            .or_else(|| {
                health
                    .and_then(|h| h.get("max_context"))
                    .and_then(Value::as_u64)
            })
            .or_else(|| models.first().and_then(|m| m["context_length"].as_u64()));
        let slots_arr = slots.as_ref().and_then(Value::as_array);
        let slots_total = slots_arr
            .map(|a| a.len() as u64)
            .or_else(|| {
                status
                    .as_ref()
                    .and_then(|s| s.get("concurrency"))
                    .and_then(|c| c.get("serving"))
                    .and_then(Value::as_u64)
            })
            .unwrap_or(1);
        let slots_busy = slots_arr
            .map(|a| {
                a.iter()
                    .filter(|s| s.get("is_processing").and_then(Value::as_bool) == Some(true))
                    .count() as u64
            })
            .or_else(|| {
                status
                    .as_ref()
                    .and_then(|s| s.get("activity"))
                    .and_then(|a| a.get("in_flight"))
                    .and_then(Value::as_u64)
            })
            .unwrap_or(0);
        let context_used = metrics
            .as_ref()
            .and_then(|m| m.get("live"))
            .and_then(|l| l.get("prompt_tokens"))
            .and_then(Value::as_u64)
            .or_else(|| {
                slots_arr.and_then(|a| {
                    a.iter()
                        .filter_map(|s| s.get("n_prompt_tokens").and_then(Value::as_u64))
                        .max()
                })
            });
        let live_obj = metrics
            .as_ref()
            .and_then(|m| m.get("live"))
            .and_then(Value::as_object);
        let last_timings = status
            .as_ref()
            .and_then(|s| s.get("last_timings"))
            .and_then(Value::as_object);
        let tok_s = live_obj
            .and_then(|l| pick_f64(l, &["tok_s", "tok_s_mean"]))
            .or_else(|| last_timings.and_then(|t| pick_f64(t, &["predicted_per_second"])));
        let prefill_tok_s = live_obj
            .and_then(|l| pick_f64(l, &["prefill_tok_s_mean"]))
            .or_else(|| last_timings.and_then(|t| pick_f64(t, &["prompt_per_second"])));
        let vision = status
            .as_ref()
            .and_then(|s| s.get("vision"))
            .and_then(|v| v.get("enabled"))
            .and_then(Value::as_bool)
            .or_else(|| {
                health
                    .and_then(|h| h.get("images"))
                    .and_then(Value::as_bool)
            })
            .unwrap_or(false);
        let gpu = status
            .as_ref()
            .and_then(|s| s.get("machine"))
            .and_then(|m| m.get("gpu"))
            .cloned()
            .unwrap_or(Value::Null);
        let ram = status
            .as_ref()
            .and_then(|s| s.get("machine"))
            .and_then(|m| m.get("ram"))
            .cloned()
            .unwrap_or(Value::Null);
        return json!({
            "url": base,
            "online": true,
            "engine": "polystrata",
            "engine_label": "PolyStrata",
            "engine_version": status.as_ref().and_then(|s| s.get("engine")).and_then(Value::as_str),
            "state": state,
            "active_model": active_model,
            "models": models,
            "context_length": context_length,
            "context_used": context_used,
            "slots_total": slots_total,
            "slots_busy": slots_busy,
            "tok_s": tok_s,
            "prefill_tok_s": prefill_tok_s,
            "requests_total": status.as_ref().and_then(|s| s.get("activity")).and_then(|a| a.get("requests")).and_then(Value::as_u64),
            "in_flight": status.as_ref().and_then(|s| s.get("activity")).and_then(|a| a.get("in_flight")).and_then(Value::as_u64).unwrap_or(0),
            "uptime_s": status.as_ref().and_then(|s| s.get("uptime_s")).and_then(Value::as_u64),
            "vision": vision,
            "web_ui_url": format!("{base}/"),
            "api_base_url": format!("{base}/v1"),
            "gpu": gpu,
            "ram": ram,
            "latency_ms": started.elapsed().as_millis() as u64,
            "error": Value::Null,
        });
    }

    // 2) Secondary probes for Ollama (/api/version, /api/ps, /api/tags)
    let is_ollama_port = base.contains(":11434");
    let maybe_ollama = is_ollama_port
        || (health.is_none() && v1_models.is_none())
        || v1_models
            .and_then(|m| m.get("data"))
            .and_then(Value::as_array)
            .is_some_and(|arr| {
                arr.iter()
                    .any(|x| x.get("owned_by").and_then(Value::as_str) == Some("library"))
            });

    if maybe_ollama {
        let ver_url = format!("{base}/api/version");
        let ps_url = format!("{base}/api/ps");
        let tags_url = format!("{base}/api/tags");
        let (ver_res, ps_res, tags_res) = tokio::join!(
            get_json(client, &ver_url, api_key),
            get_json(client, &ps_url, api_key),
            get_json(client, &tags_url, api_key),
        );
        if ver_res.is_ok() || ps_res.is_ok() || tags_res.is_ok() {
            let ver = ver_res.ok();
            let ps = ps_res.ok();
            let tags = tags_res.ok();
            let models = parse_ollama_models(ps.as_ref(), tags.as_ref());
            let loaded_models: Vec<&Value> = models
                .iter()
                .filter(|m| m["loaded"].as_bool() == Some(true))
                .collect();
            let active_model = loaded_models
                .first()
                .copied()
                .or_else(|| models.first())
                .and_then(|m| m["id"].as_str());
            let context_length = loaded_models
                .first()
                .and_then(|m| m["context_length"].as_u64());
            let total_vram_mib: u64 = loaded_models
                .iter()
                .filter_map(|m| m["vram_bytes"].as_u64())
                .sum::<u64>()
                / (1024 * 1024);
            let gpu = if total_vram_mib > 0 {
                json!({ "name": Value::Null, "used_mib": total_vram_mib, "total_mib": Value::Null, "util_pct": Value::Null, "temp_c": Value::Null, "power_w": Value::Null })
            } else {
                Value::Null
            };
            return json!({
                "url": base,
                "online": true,
                "engine": "ollama",
                "engine_label": "Ollama",
                "engine_version": ver.as_ref().and_then(|v| v.get("version")).and_then(Value::as_str),
                "state": if loaded_models.is_empty() { "unloaded" } else { "idle" },
                "active_model": active_model,
                "models": models,
                "context_length": context_length,
                "context_used": Value::Null,
                "slots_total": loaded_models.len() as u64,
                "slots_busy": 0,
                "tok_s": Value::Null,
                "prefill_tok_s": Value::Null,
                "requests_total": Value::Null,
                "in_flight": 0,
                "uptime_s": Value::Null,
                "vision": false,
                "web_ui_url": Value::Null,
                "api_base_url": format!("{base}/v1"),
                "gpu": gpu,
                "ram": Value::Null,
                "latency_ms": started.elapsed().as_millis() as u64,
                "error": Value::Null,
            });
        }
    }

    if health.is_none() && v1_models.is_none() {
        let err = models_res
            .err()
            .or_else(|| health_res.err())
            .unwrap_or_else(|| "无法连接".into());
        return json!({
            "url": base,
            "online": false,
            "engine": "unknown",
            "engine_label": "离线",
            "engine_version": Value::Null,
            "state": "offline",
            "active_model": Value::Null,
            "models": [],
            "context_length": Value::Null,
            "context_used": Value::Null,
            "slots_total": 0,
            "slots_busy": 0,
            "tok_s": Value::Null,
            "prefill_tok_s": Value::Null,
            "requests_total": Value::Null,
            "in_flight": 0,
            "uptime_s": Value::Null,
            "vision": false,
            "web_ui_url": Value::Null,
            "api_base_url": format!("{base}/v1"),
            "gpu": Value::Null,
            "ram": Value::Null,
            "latency_ms": started.elapsed().as_millis() as u64,
            "error": friendly_offline_reason(&err),
        });
    }

    // 3) Probe llama.cpp (/props + /slots)
    let props_url = format!("{base}/props");
    let slots_url = format!("{base}/slots");
    let (props_res, slots_res) = tokio::join!(
        get_json(client, &props_url, api_key),
        get_json(client, &slots_url, api_key),
    );
    let props = props_res.ok();
    let slots = slots_res.ok();
    let models = v1_models.map(parse_openai_models).unwrap_or_default();

    let is_llama_cpp = props.as_ref().is_some_and(|p| {
        p.get("default_generation_settings").is_some() || p.get("total_slots").is_some()
    }) || slots.as_ref().is_some_and(Value::is_array);

    if is_llama_cpp {
        let slots_arr = slots.as_ref().and_then(Value::as_array);
        let slots_total = slots_arr
            .map(|a| a.len() as u64)
            .or_else(|| {
                props
                    .as_ref()
                    .and_then(|p| p.get("total_slots"))
                    .and_then(Value::as_u64)
            })
            .unwrap_or(1);
        let slots_busy = slots_arr
            .map(|a| {
                a.iter()
                    .filter(|s| s.get("is_processing").and_then(Value::as_bool) == Some(true))
                    .count() as u64
            })
            .unwrap_or(0);
        let context_length = props
            .as_ref()
            .and_then(|p| p.get("default_generation_settings"))
            .and_then(|d| d.get("n_ctx"))
            .and_then(Value::as_u64)
            .or_else(|| {
                slots_arr
                    .and_then(|a| a.first())
                    .and_then(|s| s.get("n_ctx"))
                    .and_then(Value::as_u64)
            })
            .or_else(|| models.first().and_then(|m| m["context_length"].as_u64()));
        let context_used = slots_arr.and_then(|a| {
            a.iter()
                .filter_map(|s| {
                    s.get("n_prompt_tokens")
                        .and_then(Value::as_u64)
                        .or_else(|| {
                            s.get("next_token")
                                .and_then(Value::as_array)
                                .and_then(|nt| nt.first())
                                .and_then(|t| t.get("n_decoded"))
                                .and_then(Value::as_u64)
                        })
                })
                .max()
        });
        let health_status = health.and_then(|h| h.get("status")).and_then(Value::as_str);
        let state = if health_status == Some("loading model") {
            "loading"
        } else if slots_busy > 0 {
            "generating"
        } else {
            "idle"
        };
        let active_model = props
            .as_ref()
            .and_then(|p| p.get("model_alias").or_else(|| p.get("model_path")))
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .or_else(|| models.first().and_then(|m| m["id"].as_str()));
        let vision = props
            .as_ref()
            .and_then(|p| p.get("modalities"))
            .and_then(|m| m.get("vision"))
            .and_then(Value::as_bool)
            .unwrap_or_else(|| models.iter().any(|m| m["vision"].as_bool() == Some(true)));
        return json!({
            "url": base,
            "online": true,
            "engine": "llama.cpp",
            "engine_label": "llama.cpp",
            "engine_version": props.as_ref().and_then(|p| p.get("build_info")).and_then(Value::as_str),
            "state": state,
            "active_model": active_model,
            "models": models,
            "context_length": context_length,
            "context_used": context_used,
            "slots_total": slots_total,
            "slots_busy": slots_busy,
            "tok_s": Value::Null,
            "prefill_tok_s": Value::Null,
            "requests_total": Value::Null,
            "in_flight": slots_busy,
            "uptime_s": Value::Null,
            "vision": vision,
            "web_ui_url": format!("{base}/"),
            "api_base_url": format!("{base}/v1"),
            "gpu": Value::Null,
            "ram": Value::Null,
            "latency_ms": started.elapsed().as_millis() as u64,
            "error": Value::Null,
        });
    }

    // 4) LM Studio / vLLM / Generic OpenAI-compatible runtime
    let is_lmstudio = base.contains(":1234")
        || models
            .iter()
            .any(|m| m["owned_by"].as_str() == Some("organization_owner"));
    let (engine, engine_label) = if is_lmstudio {
        ("lmstudio", "LM Studio")
    } else {
        ("openai-compat", "OpenAI Compatible")
    };
    let active_model = models.first().and_then(|m| m["id"].as_str());
    let context_length = models.first().and_then(|m| m["context_length"].as_u64());
    let vision = models.iter().any(|m| m["vision"].as_bool() == Some(true));
    json!({
        "url": base,
        "online": true,
        "engine": engine,
        "engine_label": engine_label,
        "engine_version": Value::Null,
        "state": if models.is_empty() { "unloaded" } else { "idle" },
        "active_model": active_model,
        "models": models,
        "context_length": context_length,
        "context_used": Value::Null,
        "slots_total": 0,
        "slots_busy": 0,
        "tok_s": Value::Null,
        "prefill_tok_s": Value::Null,
        "requests_total": Value::Null,
        "in_flight": 0,
        "uptime_s": Value::Null,
        "vision": vision,
        "web_ui_url": Value::Null,
        "api_base_url": format!("{base}/v1"),
        "gpu": Value::Null,
        "ram": Value::Null,
        "latency_ms": started.elapsed().as_millis() as u64,
        "error": Value::Null,
    })
}

fn service_http_builder() -> reqwest::ClientBuilder {
    // A 307/308 can replay the entire JSON-RPC body (including its secret).
    // Follow redirects only within the service the user configured.
    reqwest::Client::builder().redirect(reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() < 10
            && attempt
                .previous()
                .first()
                .is_some_and(|first| first.origin() == attempt.url().origin())
        {
            attempt.follow()
        } else {
            attempt.stop()
        }
    }))
}

fn service_message(message: &str, secret: &str) -> String {
    let secret = secret.trim();
    let clean = if secret.is_empty() {
        message.to_string()
    } else {
        message.replace(secret, "[已隐藏]")
    };
    clean.chars().take(480).collect()
}

fn validate_endpoint(url: &str) -> Result<(), String> {
    if let Ok(parsed) = reqwest::Url::parse(url) {
        if matches!(parsed.scheme(), "http" | "https")
            && parsed.has_host()
            && parsed.username().is_empty()
            && parsed.password().is_none()
        {
            return Ok(());
        }
    }
    Err("服务地址应为 http 或 https 地址，请在密钥字段中填写认证信息".to_string())
}

fn decode<T: serde::de::DeserializeOwned>(params: Value) -> Result<T, String> {
    serde_json::from_value(params).map_err(|_| "插件参数或设置格式不正确".into())
}

static SETTINGS: OnceLock<Value> = OnceLock::new();

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

#[tokio::main]
async fn main() {
    astrism_runtime::run(|method, p| async move {
        match method.as_str() {
            "initialize" => {
                SETTINGS
                    .set(p["settings"].clone())
                    .map_err(|_| "already initialized")?;
                Ok(json!({}))
            }
            "command" => {
                invoke(
                    SETTINGS.get().ok_or("not initialized")?,
                    p["command"].as_str().ok_or("missing command")?,
                    p["params"].clone(),
                )
                .await
            }
            _ => Err(format!("unknown method: {method}")),
        }
    })
    .await;
}
