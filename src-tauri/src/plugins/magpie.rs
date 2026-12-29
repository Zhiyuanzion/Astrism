pub(crate) mod library;
mod limit;
mod models;
use crate::models::{now_ms, AppState};
use models::*;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};
use tokio::sync::RwLock;

fn clamp_pct(v: f64) -> f64 {
    v.clamp(0.0, 100.0)
}

fn value_as_f64(v: &Value) -> Option<f64> {
    if let Some(n) = v.as_f64() {
        Some(n)
    } else if let Some(s) = v.as_str() {
        s.trim_end_matches('%').trim().parse::<f64>().ok()
    } else {
        None
    }
}

fn pick_str(obj: &serde_json::Map<String, Value>, keys: &[&str]) -> Option<String> {
    for k in keys {
        if let Some(v) = obj.get(*k) {
            if let Some(s) = v.as_str() {
                let trimmed = s.trim();
                if !trimmed.is_empty() {
                    return Some(trimmed.to_string());
                }
            } else if let Some(n) = v.as_i64() {
                return Some(n.to_string());
            }
        }
    }
    None
}

fn pick_f64(obj: &serde_json::Map<String, Value>, keys: &[&str]) -> Option<f64> {
    for k in keys {
        if let Some(v) = obj.get(*k).and_then(value_as_f64) {
            return Some(v);
        }
    }
    None
}

fn pick_bool(obj: &serde_json::Map<String, Value>, keys: &[&str]) -> bool {
    for k in keys {
        if let Some(v) = obj.get(*k).and_then(|val| val.as_bool()) {
            return v;
        }
    }
    false
}

fn parse_window(fallback_label: &str, v: &Value) -> Option<MagpieWindow> {
    let obj = v.as_object()?;
    let name = pick_str(obj, &["name", "label", "window", "type", "period"])
        .unwrap_or_else(|| fallback_label.to_string());

    let mut remaining = pick_f64(
        obj,
        &[
            "remaining_pct",
            "remainingPct",
            "remaining_percent",
            "remainingPercent",
            "remaining",
            "left_pct",
            "left",
        ],
    );
    let mut used = pick_f64(
        obj,
        &[
            "used_pct",
            "usedPct",
            "used_percent",
            "usedPercent",
            "utilization",
            "used",
        ],
    );

    if remaining.is_none() {
        if let (Some(rem_abs), Some(limit_abs)) = (
            pick_f64(obj, &["remaining_amount", "available", "balance"]),
            pick_f64(obj, &["limit", "total", "quota"]),
        ) {
            if limit_abs > 0.0 {
                remaining = Some((rem_abs / limit_abs) * 100.0);
            }
        }
    }
    if used.is_none() {
        if let (Some(used_abs), Some(limit_abs)) = (
            pick_f64(obj, &["used_amount", "consumed", "amount"]),
            pick_f64(obj, &["limit", "total", "quota"]),
        ) {
            if limit_abs > 0.0 {
                used = Some((used_abs / limit_abs) * 100.0);
            }
        }
    }

    if remaining.is_none() {
        if let Some(u) = used {
            remaining = Some(100.0 - u);
        }
    }
    if used.is_none() {
        if let Some(r) = remaining {
            used = Some(100.0 - r);
        }
    }

    let reset_at = pick_str(
        obj,
        &[
            "resetsAt",
            "reset_at",
            "resetAt",
            "resets_at",
            "reset_time",
            "reset",
        ],
    );
    let display = pick_str(obj, &["display"]);
    let aside = pick_bool(obj, &["aside"]);
    let runs_out_at = pick_str(obj, &["runsOutAt", "runs_out_at"]);

    Some(MagpieWindow {
        name: name.clone(),
        label: if fallback_label.is_empty() {
            name
        } else {
            fallback_label.to_string()
        },
        remaining_pct: remaining.map(clamp_pct),
        used_pct: used.map(clamp_pct),
        reset_at,
        display,
        aside,
        runs_out_at,
        raw: v.clone(),
    })
}

fn extract_windows(obj: &serde_json::Map<String, Value>) -> Vec<MagpieWindow> {
    let mut windows = Vec::new();
    if let Some(w_val) = obj.get("windows") {
        if let Some(arr) = w_val.as_array() {
            for item in arr {
                if let Some(w) = parse_window("", item) {
                    windows.push(w);
                }
            }
        } else if let Some(map) = w_val.as_object() {
            for (k, val) in map {
                if let Some(w) = parse_window(k, val) {
                    windows.push(w);
                }
            }
        }
    }

    if windows.is_empty() {
        for (keys, label) in [
            (&["5h", "five_hour", "fiveHour", "window_5h"][..], "5h"),
            (&["weekly", "7d", "week", "window_weekly"][..], "7d"),
        ] {
            for k in keys {
                if let Some(val) = obj.get(*k) {
                    if let Some(w) = parse_window(label, val) {
                        windows.push(w);
                        break;
                    }
                }
            }
        }
    }

    windows
}

fn find_compat_window(windows: &[MagpieWindow], keywords: &[&str]) -> Option<MagpieWindow> {
    windows
        .iter()
        .find(|w| {
            let n = w.name.to_lowercase();
            let l = w.label.to_lowercase();
            keywords.iter().any(|kw| n.contains(kw) || l.contains(kw))
        })
        .cloned()
}

pub fn normalize_quotas_payload(payload: &Value) -> MagpieQuotasResponse {
    let candidates = if let Some(arr) = payload.as_array() {
        arr.clone()
    } else if let Some(obj) = payload.as_object() {
        ["data", "quotas", "accounts", "providers", "items"]
            .iter()
            .find_map(|k| obj.get(*k).and_then(|v| v.as_array()).cloned())
            .unwrap_or_default()
    } else {
        Vec::new()
    };

    let mut items = Vec::with_capacity(candidates.len());
    let mut lowest: Option<f64> = None;

    for (idx, entry) in candidates.into_iter().enumerate() {
        let Some(obj) = entry.as_object() else {
            continue;
        };
        let provider = pick_str(obj, &["provider", "vendor", "type", "service"])
            .unwrap_or_else(|| "unknown".to_string());
        let display_name =
            pick_str(obj, &["name", "providerName", "title"]).unwrap_or_else(|| provider.clone());
        let account = pick_str(obj, &["user", "account", "email", "label", "name", "id"])
            .unwrap_or_else(|| format!("account-{}", idx + 1));
        let plan = pick_str(obj, &["plan", "tier", "subscription"]);
        let error = pick_str(obj, &["error", "err", "errorMessage"]);
        let read_at = pick_str(obj, &["readAt", "read_at", "updatedAt"]);
        let id = pick_str(obj, &["id", "account_id", "accountId"])
            .unwrap_or_else(|| format!("{provider}:{account}"));
        let status = if error.is_some() {
            "error".to_string()
        } else {
            pick_str(obj, &["status", "state"]).unwrap_or_else(|| "active".to_string())
        };

        let mut windows = extract_windows(obj);
        if windows.is_empty() && error.is_none() {
            if let Some(w) = parse_window("default", &entry) {
                if w.remaining_pct.is_some() {
                    windows.push(w);
                }
            }
        }

        let window_5h = find_compat_window(&windows, &["5 hour", "5h", "five_hour", "fivehour"]);
        let window_weekly = find_compat_window(&windows, &["7 day", "7d", "weekly", "week"]);

        let has_primary = windows
            .iter()
            .any(|w| !w.aside && w.remaining_pct.is_some());
        let mut item_min: Option<f64> = None;
        for w in &windows {
            if has_primary && w.aside {
                continue;
            }
            if let Some(pct) = w.remaining_pct {
                item_min = Some(match item_min {
                    Some(cur) => cur.min(pct),
                    None => pct,
                });
            }
        }

        if error.is_none() {
            if let Some(min_pct) = item_min {
                lowest = Some(match lowest {
                    Some(cur) => cur.min(min_pct),
                    None => min_pct,
                });
            }
        }

        items.push(MagpieQuotaItem {
            id,
            provider,
            display_name,
            account,
            kind: None,
            enabled: true,
            is_snapshot: false,
            plan,
            status,
            error,
            read_at,
            windows,
            window_5h,
            window_weekly,
            min_remaining_pct: item_min,
            raw: entry,
        });
    }

    MagpieQuotasResponse {
        items,
        lowest_remaining_pct: lowest,
        usage: None,
        fetched_at_ms: now_ms(),
    }
}

fn match_account_key(provider: &str, account: &str) -> (String, String) {
    (
        provider.trim().to_lowercase(),
        account.trim().to_lowercase(),
    )
}

pub fn merge_accounts_and_quotas(
    accounts_payload: Option<&Value>,
    quotas_payload: &Value,
) -> MagpieQuotasResponse {
    let mut res = normalize_quotas_payload(quotas_payload);
    let Some(acc_val) = accounts_payload else {
        return res;
    };
    let acc_arr = if let Some(a) = acc_val.as_array() {
        a.clone()
    } else if let Some(obj) = acc_val.as_object() {
        ["data", "accounts", "items"]
            .iter()
            .find_map(|k| obj.get(*k).and_then(|v| v.as_array()).cloned())
            .unwrap_or_default()
    } else {
        Vec::new()
    };

    for (idx, entry) in acc_arr.into_iter().enumerate() {
        let Some(obj) = entry.as_object() else {
            continue;
        };
        let provider = pick_str(obj, &["provider", "vendor", "type", "service"])
            .unwrap_or_else(|| "unknown".to_string());
        let display_name =
            pick_str(obj, &["providerName", "name", "title"]).unwrap_or_else(|| provider.clone());
        let account = pick_str(obj, &["user", "label", "account", "email", "id"])
            .unwrap_or_else(|| format!("account-{}", idx + 1));
        let kind = pick_str(obj, &["kind"]);
        let plan = pick_str(obj, &["plan", "tier", "subscription"]);
        let enabled = obj.get("on").and_then(|v| v.as_bool()).unwrap_or(true);
        let id = pick_str(obj, &["id", "pin"]).unwrap_or_else(|| format!("{provider}:{account}"));

        let key = match_account_key(&provider, &account);
        if let Some(existing) = res
            .items
            .iter_mut()
            .find(|item| match_account_key(&item.provider, &item.account) == key)
        {
            existing.enabled = enabled;
            if existing.kind.is_none() {
                existing.kind = kind;
            }
            if !display_name.is_empty() {
                existing.display_name = display_name;
            }
            if existing.plan.is_none() {
                existing.plan = plan;
            }
            if !enabled && existing.error.is_none() {
                existing.status = "disabled".to_string();
            }
        } else {
            res.items.push(MagpieQuotaItem {
                id,
                provider,
                display_name,
                account,
                kind,
                enabled,
                is_snapshot: false,
                plan,
                status: if enabled {
                    "active".to_string()
                } else {
                    "disabled".to_string()
                },
                error: None,
                read_at: None,
                windows: Vec::new(),
                window_5h: None,
                window_weekly: None,
                min_remaining_pct: None,
                raw: entry,
            });
        }
    }

    let mut lowest: Option<f64> = None;
    for item in &res.items {
        if !item.enabled || item.error.is_some() {
            continue;
        }
        if let Some(min_pct) = item.min_remaining_pct {
            lowest = Some(match lowest {
                Some(cur) => cur.min(min_pct),
                None => min_pct,
            });
        }
    }
    res.lowest_remaining_pct = lowest;
    res
}

fn avg_ttft(obj: &serde_json::Map<String, Value>) -> Option<f64> {
    let raw_ttft = obj.get("ttft_ms").and_then(value_as_f64)?;
    let timed = obj.get("timed").and_then(|v| v.as_u64()).unwrap_or(0);
    if timed > 0 {
        Some(raw_ttft / timed as f64)
    } else {
        Some(raw_ttft)
    }
}

fn map_usage_entry(m: &serde_json::Map<String, Value>) -> MagpieUsageEntry {
    let id = pick_str(
        m,
        &["id", "time", "agent", "model", "provider", "label", "name"],
    )
    .unwrap_or_else(|| "-".to_string());
    let name = pick_str(m, &["label", "model", "agent", "name", "provider", "id"])
        .unwrap_or_else(|| id.clone());
    MagpieUsageEntry {
        id,
        name,
        provider: pick_str(m, &["provider"]),
        host: pick_str(m, &["host", "account", "user", "time"]),
        calls: m.get("calls").and_then(|v| v.as_u64()).unwrap_or(0),
        errors: m.get("errors").and_then(|v| v.as_u64()).unwrap_or(0),
        retried: m.get("retried").and_then(|v| v.as_u64()).unwrap_or(0),
        canceled: m.get("canceled").and_then(|v| v.as_u64()).unwrap_or(0),
        input_tokens: m.get("input").and_then(|v| v.as_u64()).unwrap_or(0),
        output_tokens: m.get("output").and_then(|v| v.as_u64()).unwrap_or(0),
        cache_read_tokens: m.get("cache_read").and_then(|v| v.as_u64()).unwrap_or(0),
        cost: m.get("cost").and_then(value_as_f64).unwrap_or(0.0),
        ttft_ms: avg_ttft(m),
    }
}

fn parse_usage_entries(obj: &serde_json::Map<String, Value>, key: &str) -> Vec<MagpieUsageEntry> {
    let Some(arr) = obj.get(key).and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let mut entries: Vec<MagpieUsageEntry> = arr
        .iter()
        .filter_map(|item| item.as_object().map(map_usage_entry))
        .collect();
    entries.sort_by_key(|entry| std::cmp::Reverse(entry.calls));
    entries.truncate(50);
    entries
}

fn parse_usage_series(obj: &serde_json::Map<String, Value>) -> Vec<MagpieUsageEntry> {
    let Some(arr) = obj.get("series").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let mut entries: Vec<MagpieUsageEntry> = arr
        .iter()
        .filter_map(|item| item.as_object().map(map_usage_entry))
        .collect();
    entries.reverse();
    entries
}

pub fn parse_usage_summary(payload: &Value) -> Option<MagpieUsageSummary> {
    let obj = payload.as_object()?;
    let period = pick_str(obj, &["period"]).unwrap_or_else(|| "30d".to_string());
    let calls = obj.get("calls").and_then(|v| v.as_u64()).unwrap_or(0);
    let errors = obj.get("errors").and_then(|v| v.as_u64()).unwrap_or(0);
    let input_tokens = obj.get("input").and_then(|v| v.as_u64()).unwrap_or(0);
    let output_tokens = obj.get("output").and_then(|v| v.as_u64()).unwrap_or(0);
    let cache_read_tokens = obj.get("cache_read").and_then(|v| v.as_u64()).unwrap_or(0);
    let cost = obj.get("cost").and_then(value_as_f64).unwrap_or(0.0);
    let ttft_ms = avg_ttft(obj);

    Some(MagpieUsageSummary {
        period,
        calls,
        errors,
        input_tokens,
        output_tokens,
        cache_read_tokens,
        cost,
        ttft_ms,
        models: parse_usage_entries(obj, "models"),
        sessions: parse_usage_entries(obj, "sessions"),
        agents: parse_usage_entries(obj, "agents"),
        providers: parse_usage_entries(obj, "providers"),
        series: parse_usage_series(obj),
    })
}

pub fn backfill_history_snapshots(items: &mut [MagpieQuotaItem], history_payload: Option<&Value>) {
    let Some(hist_val) = history_payload else {
        return;
    };
    let hist_arr = if let Some(arr) = hist_val.as_array() {
        arr
    } else if let Some(arr) = hist_val.as_object().and_then(|o| {
        ["data", "history", "items"]
            .iter()
            .find_map(|k| o.get(*k)?.as_array())
    }) {
        arr
    } else {
        return;
    };

    for item in items.iter_mut() {
        if !item.windows.is_empty() || item.error.is_some() {
            continue;
        }
        let target_key = match_account_key(&item.provider, &item.account);
        let Some(hist_obj) = hist_arr.iter().find_map(|entry| {
            let obj = entry.as_object()?;
            let prov = pick_str(obj, &["provider", "service"]).unwrap_or_default();
            let usr = pick_str(obj, &["user", "account", "email"]).unwrap_or_default();
            if match_account_key(&prov, &usr) == target_key {
                Some(obj)
            } else {
                None
            }
        }) else {
            continue;
        };

        let Some(lines) = hist_obj.get("lines").and_then(|v| v.as_array()) else {
            continue;
        };

        let mut windows = Vec::new();
        let mut latest_at: Option<String> = None;

        for line in lines {
            let Some(line_obj) = line.as_object() else {
                continue;
            };
            let win_name =
                pick_str(line_obj, &["name", "window"]).unwrap_or_else(|| "Quota".to_string());
            let Some(last_pt) = line_obj
                .get("points")
                .and_then(|v| v.as_array())
                .and_then(|arr| arr.last())
                .and_then(|p| p.as_object())
            else {
                continue;
            };
            let rem = pick_f64(last_pt, &["left", "remaining", "remaining_pct"]).map(clamp_pct);
            let used = rem.map(|r| clamp_pct(100.0 - r));
            let reset_at = pick_str(last_pt, &["resetsAt", "reset_at"]);
            if let Some(at) = pick_str(last_pt, &["at", "time"]) {
                latest_at = Some(at);
            }

            windows.push(MagpieWindow {
                name: win_name.clone(),
                label: win_name,
                remaining_pct: rem,
                used_pct: used,
                reset_at,
                display: None,
                aside: false,
                runs_out_at: None,
                raw: Value::Object(last_pt.clone()),
            });
        }

        if !windows.is_empty() {
            item.min_remaining_pct = windows
                .iter()
                .filter_map(|w| w.remaining_pct)
                .reduce(f64::min);
            item.window_5h = find_compat_window(&windows, &["5 hour", "5h", "five_hour"]);
            item.window_weekly = find_compat_window(&windows, &["7 day", "7d", "weekly", "week"]);
            item.windows = windows;
            item.is_snapshot = true;
            if item.read_at.is_none() {
                item.read_at = latest_at;
            }
        }
    }
}

pub fn normalize_history_payload(payload: &Value) -> MagpieHistoryResponse {
    let items = if let Some(arr) = payload.as_array() {
        arr.clone()
    } else if let Some(obj) = payload.as_object() {
        ["data", "history", "records", "items"]
            .iter()
            .find_map(|k| obj.get(*k).and_then(|v| v.as_array()).cloned())
            .unwrap_or_default()
    } else {
        Vec::new()
    };

    let mut rows = Vec::new();
    for entry in &items {
        let Some(obj) = entry.as_object() else {
            continue;
        };
        let provider =
            pick_str(obj, &["provider", "service"]).unwrap_or_else(|| "unknown".to_string());
        let user = pick_str(obj, &["user", "account", "email"]).unwrap_or_else(|| "-".to_string());

        if let Some(lines) = obj.get("lines").and_then(|v| v.as_array()) {
            for line in lines {
                let Some(line_obj) = line.as_object() else {
                    continue;
                };
                let window_name =
                    pick_str(line_obj, &["name", "window"]).unwrap_or_else(|| "-".to_string());
                if let Some(points) = line_obj.get("points").and_then(|v| v.as_array()) {
                    if let Some(last_pt) = points.last().and_then(|p| p.as_object()) {
                        rows.push(MagpieHistoryRow {
                            provider: provider.clone(),
                            user: user.clone(),
                            window_name,
                            left_pct: pick_f64(last_pt, &["left", "remaining", "remaining_pct"])
                                .map(clamp_pct),
                            at: pick_str(last_pt, &["at", "time", "timestamp"]),
                            resets_at: pick_str(last_pt, &["resetsAt", "reset_at"]),
                        });
                    }
                }
            }
        } else {
            rows.push(MagpieHistoryRow {
                provider,
                user,
                window_name: pick_str(obj, &["window", "name"]).unwrap_or_else(|| "-".to_string()),
                left_pct: pick_f64(obj, &["left", "remaining", "remaining_pct"]).map(clamp_pct),
                at: pick_str(obj, &["at", "time", "timestamp"]),
                resets_at: pick_str(obj, &["resetsAt", "reset_at"]),
            });
        }
    }

    rows.sort_by(|a, b| b.at.cmp(&a.at));

    MagpieHistoryResponse {
        items,
        rows,
        raw: payload.clone(),
    }
}

pub(crate) async fn get_magpie_json(
    client: &reqwest::Client,
    url: &str,
    token: Option<&str>,
) -> Result<Value, String> {
    let mut req = client.get(url);
    if let Some(tok) = token {
        let t = tok.trim();
        if !t.is_empty() {
            req = req.bearer_auth(t);
        }
    }
    let resp = req
        .send()
        .await
        .map_err(|e| format!("Magpie 连接失败: {e}"))?;
    let status = resp.status();
    let body = resp
        .text()
        .await
        .map_err(|e| format!("读取 Magpie 响应失败: {e}"))?;
    if !status.is_success() {
        let detail = serde_json::from_str::<Value>(&body)
            .ok()
            .and_then(|v| v["error"]["message"].as_str().map(str::to_owned))
            .map(|msg| format!(" · {}", super::service_message(&msg, token.unwrap_or(""))))
            .unwrap_or_default();
        return Err(format!("Magpie HTTP {status}{detail}"));
    }
    serde_json::from_str::<Value>(&body).map_err(|e| format!("Magpie 返回 JSON 解析失败: {e}"))
}

async fn fetch_capped_key_quota(
    client: &reqwest::Client,
    base_url: &str,
    token: Option<&str>,
) -> Option<MagpieQuotasResponse> {
    let token = token.filter(|token| !token.trim().is_empty())?;
    let url = format!("{}/v1/magpie/limit", base_url.trim_end_matches('/'));
    let payload = get_magpie_json(client, &url, Some(token)).await.ok()?;
    let limit = limit::parse_key_limit(&payload).ok()?;
    limit.capped.then(|| limit.into_response())
}

pub async fn fetch_lowest_quota_pct(
    client: &reqwest::Client,
    base_url: &str,
    token: Option<&str>,
) -> Result<Option<f64>, String> {
    if let Some(report) = fetch_capped_key_quota(client, base_url, token).await {
        return Ok(report.lowest_remaining_pct);
    }
    let url = format!("{}/v1/magpie/quotas", base_url.trim_end_matches('/'));
    let payload = get_magpie_json(client, &url, token).await?;
    Ok(normalize_quotas_payload(&payload).lowest_remaining_pct)
}

pub fn parse_agy_usage_json(payload: &Value) -> Option<MagpieQuotaItem> {
    let groups = payload.pointer("/command/data/groups")?.as_array()?;
    let mut windows = Vec::new();

    for group in groups {
        let Some(g_obj) = group.as_object() else {
            continue;
        };
        let raw_gname = pick_str(g_obj, &["name"]).unwrap_or_else(|| "Antigravity".to_string());
        let group_short = match raw_gname.as_str() {
            "Gemini Models" => "Gemini".to_string(),
            "Claude and GPT models" => "Claude & GPT".to_string(),
            _ => raw_gname,
        };

        let Some(buckets) = g_obj.get("buckets").and_then(|v| v.as_array()) else {
            continue;
        };

        for bucket in buckets {
            let Some(b_obj) = bucket.as_object() else {
                continue;
            };
            let Some(frac) = pick_f64(b_obj, &["remaining_fraction", "remainingFraction"]) else {
                continue;
            };
            let rem_pct = clamp_pct(frac * 100.0);
            let used_pct = clamp_pct(100.0 - rem_pct);

            let win_code = pick_str(b_obj, &["window"])
                .or_else(|| pick_str(b_obj, &["name"]))
                .unwrap_or_else(|| "Quota".to_string());
            let win_label = match win_code.as_str() {
                "5h" => "5 hours".to_string(),
                "weekly" => "Weekly".to_string(),
                _ => win_code.clone(),
            };
            let full_name = format!("{group_short} · {win_label}");

            let reset_at = pick_str(b_obj, &["reset_time", "resetTime"])
                .filter(|ts| !ts.is_empty() && !ts.starts_with("1970-01-01"));

            windows.push(MagpieWindow {
                name: full_name,
                label: win_label,
                remaining_pct: Some(rem_pct),
                used_pct: Some(used_pct),
                reset_at,
                display: None,
                aside: false,
                runs_out_at: None,
                raw: bucket.clone(),
            });
        }
    }

    if windows.is_empty() {
        return None;
    }

    let window_5h = find_compat_window(&windows, &["5 hour", "5h"]);
    let window_weekly = find_compat_window(&windows, &["weekly", "7d", "7 day"]);
    let min_remaining_pct = windows
        .iter()
        .filter_map(|w| w.remaining_pct)
        .reduce(f64::min);

    Some(MagpieQuotaItem {
        id: "agy-cli:local-agy".to_string(),
        provider: "agy-cli".to_string(),
        display_name: "Antigravity (AGY)".to_string(),
        account: "agy CLI 实时额度".to_string(),
        kind: Some("account".to_string()),
        enabled: true,
        is_snapshot: false,
        plan: Some("Live CLI".to_string()),
        status: "active".to_string(),
        error: None,
        read_at: None,
        windows,
        window_5h,
        window_weekly,
        min_remaining_pct,
        raw: payload.clone(),
    })
}

#[derive(Default, Clone)]
struct AgyCacheState {
    item: Option<MagpieQuotaItem>,
    error: Option<String>,
    updated_at: Option<Instant>,
}

static AGY_CACHE: OnceLock<RwLock<AgyCacheState>> = OnceLock::new();
static REFRESH: tokio::sync::Notify = tokio::sync::Notify::const_new();

fn agy_cache() -> &'static RwLock<AgyCacheState> {
    AGY_CACHE.get_or_init(|| RwLock::new(AgyCacheState::default()))
}

async fn fetch_live_agy_quota() -> Result<MagpieQuotaItem, String> {
    let bin = crate::commands::agents::agy::resolve_agy_binary();
    let mut cmd = tokio::process::Command::new(&bin);
    cmd.args(["-p", "/usage", "--output-format", "json"]);
    cmd.kill_on_drop(true).stdin(std::process::Stdio::null());
    #[cfg(target_os = "windows")]
    cmd.creation_flags(0x0800_0000);

    let output = tokio::time::timeout(Duration::from_secs(35), cmd.output())
        .await
        .map_err(|_| "agy -p /usage 超时 (35s)".to_string())?
        .map_err(|e| format!("无法执行 agy CLI: {e}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        let detail = if !stderr.trim().is_empty() {
            stderr.trim().to_string()
        } else {
            stdout.trim().to_string()
        };
        return Err(format!("agy CLI 返回错误: {detail}"));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let val: Value =
        serde_json::from_str(stdout.trim()).map_err(|e| format!("解析 agy CLI 输出失败: {e}"))?;
    parse_agy_usage_json(&val).ok_or_else(|| "agy CLI 未返回有效额度分组数据".to_string())
}

async fn refresh_agy(app: &AppHandle) {
    loop {
        let res = fetch_live_agy_quota().await;
        {
            let mut guard = agy_cache().write().await;
            match &res {
                Ok(item) => {
                    guard.item = Some(item.clone());
                    guard.error = None;
                    guard.updated_at = Some(Instant::now());
                }
                Err(err) => {
                    guard.error = Some(err.clone());
                    guard.updated_at = Some(Instant::now());
                }
            }
        }
        let _ = app.emit("hub-agy-quota-updated", true);
        REFRESH.notified().await;
    }
}

pub async fn magpie_get_quotas(
    state: &AppState,
    base_url: String,
    token: Option<String>,
) -> Result<MagpieQuotasResponse, String> {
    let clean_base = base_url.trim().trim_end_matches('/');
    if clean_base.is_empty() {
        return Err("Magpie 服务地址不能为空".to_string());
    }
    let effective_token = token;
    let quotas_url = format!("{clean_base}/v1/magpie/quotas");
    let accounts_url = format!("{clean_base}/v1/magpie/accounts");
    let history_url = format!("{clean_base}/v1/magpie/quotas/history");
    let usage_url = format!("{clean_base}/v1/magpie/usage");
    let (quotas_res, accounts_res, history_res, usage_res) = tokio::join!(
        get_magpie_json(&state.http, &quotas_url, effective_token.as_deref()),
        get_magpie_json(&state.http, &accounts_url, effective_token.as_deref()),
        get_magpie_json(&state.http, &history_url, effective_token.as_deref()),
        get_magpie_json(&state.http, &usage_url, effective_token.as_deref()),
    );
    let quotas_payload = quotas_res?;
    let accounts_payload = accounts_res.ok();
    let history_payload = history_res.ok();
    let usage_payload = usage_res.ok();

    let mut res = merge_accounts_and_quotas(accounts_payload.as_ref(), &quotas_payload);
    backfill_history_snapshots(&mut res.items, history_payload.as_ref());

    // Replace any stale Magpie agy-cli snapshot with cached / background live agy CLI quota
    res.items
        .retain(|item| !item.provider.eq_ignore_ascii_case("agy-cli"));

    let cached = agy_cache().read().await.clone();
    let is_stale = cached
        .updated_at
        .map(|t| t.elapsed() >= Duration::from_secs(45))
        .unwrap_or(true);
    if is_stale {
        REFRESH.notify_one();
    }

    if let Some(live_agy) = cached.item {
        res.items.push(live_agy);
    } else if let Some(err_msg) = cached.error {
        res.items.push(MagpieQuotaItem {
            id: "agy-cli:local-agy".to_string(),
            provider: "agy-cli".to_string(),
            display_name: "Antigravity (AGY)".to_string(),
            account: "agy CLI".to_string(),
            kind: Some("account".to_string()),
            enabled: true,
            is_snapshot: false,
            plan: Some("Live CLI".to_string()),
            status: "error".to_string(),
            error: Some(err_msg),
            read_at: None,
            windows: Vec::new(),
            window_5h: None,
            window_weekly: None,
            min_remaining_pct: None,
            raw: Value::Null,
        });
    } else {
        res.items.push(MagpieQuotaItem {
            id: "agy-cli:local-agy".to_string(),
            provider: "agy-cli".to_string(),
            display_name: "Antigravity (AGY)".to_string(),
            account: "正在从 agy CLI 刷新实时额度...".to_string(),
            kind: Some("account".to_string()),
            enabled: true,
            is_snapshot: false,
            plan: Some("Live CLI".to_string()),
            status: "loading".to_string(),
            error: None,
            read_at: None,
            windows: Vec::new(),
            window_5h: None,
            window_weekly: None,
            min_remaining_pct: None,
            raw: Value::Null,
        });
    }

    res.lowest_remaining_pct = res
        .items
        .iter()
        .filter(|i| i.enabled && i.error.is_none())
        .filter_map(|i| i.min_remaining_pct)
        .reduce(f64::min);

    res.usage = usage_payload.as_ref().and_then(parse_usage_summary);
    Ok(res)
}

pub async fn magpie_get_history(
    state: &AppState,
    base_url: String,
    token: Option<String>,
) -> Result<MagpieHistoryResponse, String> {
    let clean_base = base_url.trim().trim_end_matches('/');
    if clean_base.is_empty() {
        return Err("Magpie 服务地址不能为空".to_string());
    }
    let effective_token = token;
    let url = format!("{clean_base}/v1/magpie/quotas/history");
    let payload = get_magpie_json(&state.http, &url, effective_token.as_deref()).await?;
    Ok(normalize_history_payload(&payload))
}

pub fn normalize_models_payload(payload: &Value) -> Vec<MagpieModelItem> {
    let entries = payload
        .get("data")
        .and_then(|v| v.as_array())
        .or_else(|| payload.as_array());
    let Some(arr) = entries else {
        return Vec::new();
    };
    arr.iter()
        .filter_map(|item| {
            let obj = item.as_object()?;
            let id = pick_str(obj, &["id"])?.trim().to_string();
            if id.is_empty() {
                return None;
            }
            let display_name =
                pick_str(obj, &["display_name", "name"]).unwrap_or_else(|| id.clone());
            let magpie_label =
                pick_str(obj, &["magpie_label"]).unwrap_or_else(|| display_name.clone());
            let owned_by = pick_str(obj, &["owned_by", "provider"])
                .unwrap_or_else(|| id.split('/').next().unwrap_or("magpie").to_string());
            let context_length = item
                .get("context_length")
                .or_else(|| item.get("context_window"))
                .and_then(|v| v.as_u64());
            let reasoning = pick_bool(obj, &["reasoning"]);
            let mut reasoning_levels: Vec<String> = item
                .get("reasoning_levels")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| {
                            v.as_str()
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .map(str::to_string)
                        })
                        .collect()
                })
                .unwrap_or_default();
            if reasoning_levels.is_empty() {
                if let Some(arr) = item
                    .get("supported_reasoning_levels")
                    .and_then(|v| v.as_array())
                {
                    reasoning_levels = arr
                        .iter()
                        .filter_map(|v| {
                            v.get("effort")
                                .and_then(|e| e.as_str())
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .map(str::to_string)
                        })
                        .collect();
                }
            }
            Some(MagpieModelItem {
                id,
                display_name,
                magpie_label,
                owned_by,
                context_length,
                reasoning,
                reasoning_levels,
            })
        })
        .collect()
}

pub async fn magpie_list_models(
    state: &AppState,
    base_url: String,
    token: Option<String>,
) -> Result<Vec<MagpieModelItem>, String> {
    let clean_base = base_url.trim().trim_end_matches('/');
    let effective_token = token;
    let url = format!("{clean_base}/v1/models");
    let payload = get_magpie_json(&state.http, &url, effective_token.as_deref()).await?;
    let models = normalize_models_payload(&payload);
    if let Ok(mut cache) = context_windows().lock() {
        cache.retain(|(base,_),_| base != clean_base);
        for model in &models {
            if let Some(n) = model.context_length.filter(|n| *n > 0) {
                cache.insert((clean_base.to_owned(), model.id.clone()), n as usize);
            }
        }
    }
    Ok(models)
}

// Reuse model metadata already fetched by the picker. Never probe a gateway on each turn.
type Windows = Mutex<HashMap<(String, String), usize>>;
fn context_windows() -> &'static Windows {
    static CACHE: OnceLock<Windows> = OnceLock::new();
    CACHE.get_or_init(Default::default)
}

pub(crate) fn context_window(base: &str, model: &str) -> Option<usize> {
    context_windows().lock().ok()?.get(&(base.trim().trim_end_matches('/').into(), model.trim().into())).copied()
}

/// Best-effort one-time warmup of model context windows per gateway base URL
/// when a session runs before the user opens the model picker.
pub(crate) async fn ensure_context_window(
    http: &reqwest::Client,
    cfg: &Config,
    model: &str,
) -> Option<usize> {
    if let Some(w) = context_window(&cfg.magpie_url, model) {
        return Some(w);
    }
    let clean_base = cfg.magpie_url.trim().trim_end_matches('/').to_string();
    if cfg!(test) || clean_base.is_empty() || model.trim().is_empty() {
        return None;
    }
    static PROBED: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    let should_probe = PROBED
        .get_or_init(Default::default)
        .lock()
        .map(|mut set| set.insert(clean_base.clone()))
        .unwrap_or(false);
    if should_probe {
        let url = format!("{clean_base}/v1/models");
        let token = (!cfg.magpie_token.trim().is_empty()).then_some(cfg.magpie_token.as_str());
        if let Ok(Ok(payload)) = tokio::time::timeout(
            Duration::from_secs(5),
            get_magpie_json(http, &url, token),
        )
        .await
        {
            let models = normalize_models_payload(&payload);
            if let Ok(mut cache) = context_windows().lock() {
                for m in &models {
                    if let Some(window) = m.context_length.filter(|n| *n > 0) {
                        cache.insert((clean_base.clone(), m.id.clone()), window as usize);
                    }
                }
            }
        }
    }
    context_window(&clean_base, model)
}

async fn resolve_magpie_model(
    http: &reqwest::Client,
    cfg: &Config,
    preferred: &str,
) -> Result<String, String> {
    let trimmed = preferred.trim();
    if !trimmed.is_empty() {
        return Ok(trimmed.to_string());
    }
    let clean_base = cfg.magpie_url.trim().trim_end_matches('/');
    if clean_base.is_empty() {
        return Err("Magpie 服务地址不能为空".to_string());
    }
    let url = format!("{clean_base}/v1/models");
    let token = (!cfg.magpie_token.trim().is_empty()).then_some(cfg.magpie_token.as_str());
    let payload = get_magpie_json(http, &url, token).await?;
    normalize_models_payload(&payload)
        .into_iter()
        .next()
        .map(|m| m.id)
        .ok_or_else(|| "Magpie 暂无可用模型，请先检查 Magpie 供应商连接".to_string())
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ToolCallItem {
    pub id: String,
    pub name: String,
    pub arguments: String,
}

#[derive(Debug, Clone, Default)]
pub struct ChatCompletionTurn {
    pub content: String,
    pub tool_calls: Vec<ToolCallItem>,
    #[allow(dead_code)]
    pub finish_reason: Option<String>,
    /// Provider-reported input token count, when the gateway returns usage.
    pub prompt_tokens: Option<usize>,
    pub cached_tokens: Option<usize>,
}

#[derive(Default)]
struct StreamAccumulator {
    tool_calls: std::collections::BTreeMap<usize, ToolCallItem>,
    finish_reason: Option<String>,
    done: bool,
    stream_error: Option<String>,
    prompt_tokens: Option<usize>,
    cached_tokens: Option<usize>,
}

impl StreamAccumulator {
    fn ingest_usage(&mut self,event:&Value) {
        let usage = &event["usage"];
        if let Some(n) = usage["prompt_tokens_details"]["cached_tokens"].as_u64()
            .or_else(|| usage["input_tokens_details"]["cached_tokens"].as_u64())
            .or_else(|| usage["prompt_cache_hit_tokens"].as_u64())
            .and_then(|n| usize::try_from(n).ok()) {
            self.cached_tokens = Some(n);
        }
        if let Some(n)=event["usage"]["prompt_tokens"].as_u64()
            .or_else(||event["usage"]["input_tokens"].as_u64())
            .and_then(|n| usize::try_from(n).ok()).filter(|n|*n>0) {
            self.prompt_tokens=Some(n);
        }
    }
    fn ingest_tool_calls(&mut self, list: &[Value]) {
        for (pos, tc) in list.iter().enumerate() {
            let idx = tc
                .get("index")
                .and_then(Value::as_u64)
                .map(|n| n as usize)
                .unwrap_or(pos);
            let entry = self.tool_calls.entry(idx).or_default();
            if let Some(id) = tc.get("id").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                entry.id = id.to_string();
            }
            if let Some(func) = tc.get("function") {
                if let Some(name) = func
                    .get("name")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                {
                    if entry.name.is_empty() {
                        entry.name = name.to_string();
                    } else if !entry.name.ends_with(name) {
                        entry.name.push_str(name);
                    }
                }
                if let Some(args) = func.get("arguments").and_then(Value::as_str) {
                    entry.arguments.push_str(args);
                }
            }
        }
    }

    fn finish(self) -> Vec<ToolCallItem> {
        self.tool_calls
            .into_iter()
            .filter_map(|(idx, mut item)| {
                if item.name.trim().is_empty() {
                    return None;
                }
                if item.id.trim().is_empty() {
                    item.id = format!("call_{idx}");
                }
                if item.arguments.trim().is_empty() {
                    item.arguments = "{}".to_string();
                }
                Some(item)
            })
            .collect()
    }
}

// HTTP chunks may end inside a UTF-8 code point. Decode complete SSE lines
// only and flush the last line at EOF, even without a trailing newline.
enum StreamEvent {
    Text(String),
    Thinking(String),
}

fn chat_deltas(pending: &mut Vec<u8>, bytes: &[u8]) -> Vec<String> {
    let mut acc = StreamAccumulator::default();
    chat_stream_deltas(pending, bytes, &mut acc)
}

fn chat_stream_deltas(
    pending: &mut Vec<u8>,
    bytes: &[u8],
    acc: &mut StreamAccumulator,
) -> Vec<String> {
    chat_stream_events(pending, bytes, acc)
        .into_iter()
        .filter_map(|ev| match ev {
            StreamEvent::Text(t) => Some(t),
            StreamEvent::Thinking(_) => None,
        })
        .collect()
}

fn chat_stream_events(
    pending: &mut Vec<u8>,
    bytes: &[u8],
    acc: &mut StreamAccumulator,
) -> Vec<StreamEvent> {
    let mut out = Vec::new();
    for part in bytes.split_inclusive(|b| *b == b'\n') {
        pending.extend_from_slice(part);
        if !part.ends_with(b"\n") {
            continue;
        }
        let data = std::str::from_utf8(pending).ok()
            .and_then(|line| line.trim().strip_prefix("data:"));
        if data.is_some_and(|data| data.trim() == "[DONE]") {
            acc.done = true;
        }
        if let Some(event) = data.and_then(|data| serde_json::from_str::<Value>(data).ok()) {
            acc.ingest_usage(&event);
            if let Some(error) = event.get("error").filter(|e| !e.is_null()) {
                acc.stream_error = Some(error["message"].as_str().unwrap_or("模型接口报告流错误").to_string());
            }
            let choice = &event["choices"][0];
            if let Some(reason) = choice["finish_reason"]
                .as_str()
                .filter(|s| !s.is_empty())
            {
                acc.finish_reason = Some(reason.to_string());
            }
            if let Some(thinking) = choice["delta"]["reasoning_content"]
                .as_str()
                .or_else(|| choice["delta"]["reasoning"].as_str())
                .or_else(|| choice["message"]["reasoning_content"].as_str())
                .filter(|text| !text.is_empty())
            {
                out.push(StreamEvent::Thinking(thinking.to_string()));
            }
            if let Some(text) = choice["delta"]["content"]
                .as_str()
                .or_else(|| choice["message"]["content"].as_str())
                .filter(|text| !text.is_empty())
            {
                out.push(StreamEvent::Text(text.to_string()));
            }
            if let Some(tcs) = choice["delta"]["tool_calls"]
                .as_array()
                .or_else(|| choice["message"]["tool_calls"].as_array())
            {
                acc.ingest_tool_calls(tcs);
            }
        }
        pending.clear();
    }
    out
}

pub(super) async fn stream_chat(
    http: &reqwest::Client,
    cfg: &Config,
    preferred_model: &str,
    reasoning_effort: Option<&str>,
    messages: Vec<Value>,
    timeout_secs: Option<u64>,
    delta_sink: &dyn super::DeltaSink,
) -> Result<String, String> {
    let turn = stream_chat_with_tools(
        http,
        cfg,
        preferred_model,
        reasoning_effort,
        messages,
        None,
        timeout_secs,
        delta_sink,
    )
    .await?;
    Ok(turn.content)
}

const MAX_REFUSED_PARAM_RETRIES: usize = 2;
const DROPPABLE_PARAMS: [&str; 5] = [
    "stream_options",
    "reasoning_effort",
    "tool_choice",
    "parallel_tool_calls",
    "tools",
];

type RefusedParamsCache = Mutex<HashMap<(String, String), HashSet<&'static str>>>;

fn refused_params_cache() -> &'static RefusedParamsCache {
    static CACHE: OnceLock<RefusedParamsCache> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn get_cached_refused_params(base_url: &str, model: &str) -> HashSet<&'static str> {
    let key = (base_url.to_string(), model.to_string());
    refused_params_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&key)
        .cloned()
        .unwrap_or_default()
}

fn record_refused_params(base_url: &str, model: &str, params: &[&'static str]) {
    if params.is_empty() {
        return;
    }
    let key = (base_url.to_string(), model.to_string());
    let mut guard = refused_params_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    guard
        .entry(key)
        .or_default()
        .extend(params.iter().copied());
}

fn droppable_param(name: &str) -> Option<&'static str> {
    match name.trim().to_ascii_lowercase().as_str() {
        "stream_options" | "stream_options.include_usage" => Some("stream_options"),
        "reasoning_effort" => Some("reasoning_effort"),
        "tool_choice" => Some("tool_choice"),
        "parallel_tool_calls" => Some("parallel_tool_calls"),
        "tools" => Some("tools"),
        _ => None,
    }
}

fn preceded_by_value_qualifier(text: &str, start: usize) -> bool {
    let prefix = text[..start].trim_end();
    let prefix_lower = prefix.to_ascii_lowercase();
    let stripped = prefix_lower.trim_end_matches(|c: char| matches!(c, '"' | '\'' | '`' | '\\'));
    let stripped = stripped.trim_end();
    [
        "value of",
        "value for",
        "values of",
        "values for",
        "invalid value",
        "unsupported value",
        "format for",
        "schema for",
    ]
    .iter()
    .any(|q| stripped.ends_with(q))
}

fn scan_refused_params_text(text: &str, out: &mut HashSet<&'static str>) {
    static LIST_RE: OnceLock<Regex> = OnceLock::new();
    static WORD_RE: OnceLock<Regex> = OnceLock::new();
    static NAME_RE: OnceLock<Regex> = OnceLock::new();
    static IS_UNSUPPORTED_RE: OnceLock<Regex> = OnceLock::new();
    static DIRECT_RE: OnceLock<Regex> = OnceLock::new();
    static TOOLS_UNSUPPORTED_RE: OnceLock<Regex> = OnceLock::new();
    static EXTRA_RE: OnceLock<Regex> = OnceLock::new();
    static LOC_RE: OnceLock<Regex> = OnceLock::new();

    let list_re = LIST_RE.get_or_init(|| {
        Regex::new(r#"(?i)not\s+support\s+param(?:eter)?s?:?\s*[\[{]([^\]}]*)[\]}]"#)
            .expect("valid list regex")
    });
    let word_re = WORD_RE.get_or_init(|| {
        Regex::new(r#"[a-z_]+(?:\.[a-z_]+)*"#).expect("valid word regex")
    });
    let name_re = NAME_RE.get_or_init(|| {
        Regex::new(
            r#"(?i)(?:unsupported|unknown|unrecognized|unexpected)(?:\s+request|\s+keyword)?\s+(?:parameter|param|argument|field|name|property)(?:s|\(s\))?(?:\s+supplied)?\s*:?\s*[\\"'`]*([a-z_]+(?:\.[a-z_]+)*)"#,
        )
        .expect("valid name regex")
    });
    let is_unsupported_re = IS_UNSUPPORTED_RE.get_or_init(|| {
        Regex::new(
            r#"(?i)(?:^|[\s"'`\\:(])(stream_options|reasoning_effort|tool_choice|parallel_tool_calls|tools)(?:["'`\\)]|\s)+(?:is|are)\s+(?:not\s+supported|unsupported|not\s+permitted|not\s+allowed)\b"#,
        )
        .expect("valid is_unsupported regex")
    });
    let direct_re = DIRECT_RE.get_or_init(|| {
        Regex::new(
            r#"(?i)(?:does\s+not|doesn'?t|do\s+not|don'?t)\s+support\s+(?:the\s+)?(?:param(?:eter)?\s+)?["'`\\]*(stream_options|reasoning_effort|tool_choice|parallel_tool_calls|tools)["'`\\]*\b"#,
        )
        .expect("valid direct regex")
    });
    let tools_unsupported_re = TOOLS_UNSUPPORTED_RE.get_or_init(|| {
        Regex::new(
            r#"(?i)(?:(?:does\s+not|doesn'?t|do\s+not|don'?t|no\s+endpoints?\s+found\s+that|cannot)\s+support|not\s+support(?:ed)?\s*:?|unsupported|lack(?:s)?\s+support\s+for)\s+(?:the\s+)?["'`\\]*(?:tools?|tool[_\s-]?use|tool[_\s-]?calling|function[_\s-]?call(?:ing|s)?)["'`\\]*\b|\b(?:tools?|tool[_\s-]?use|tool[_\s-]?calling|function[_\s-]?call(?:ing|s)?)\s+(?:is|are)\s+(?:not\s+supported|unsupported|not\s+available|not\s+permitted|not\s+allowed|disabled)\b"#,
        )
        .expect("valid tools unsupported regex")
    });
    let extra_re = EXTRA_RE.get_or_init(|| {
        Regex::new(r#"(?i)extra_forbidden|extra inputs are not permitted"#)
            .expect("valid extra regex")
    });
    let loc_re = LOC_RE.get_or_init(|| {
        Regex::new(
            r#"(?i)"body\\*"\s*,\s*\\*"([a-z_]+)\\*"\s*\]|([a-z_]+(?:\.[a-z_]+)*)\s*(?::|—|-)\s*extra inputs"#,
        )
        .expect("valid loc regex")
    });

    for cap in list_re.captures_iter(text) {
        if let Some(list) = cap.get(1) {
            for word in word_re.find_iter(list.as_str()) {
                if let Some(param) = droppable_param(word.as_str()) {
                    out.insert(param);
                }
            }
        }
    }

    for cap in name_re.captures_iter(text) {
        if let Some(m) = cap.get(1) {
            if let Some(param) = droppable_param(m.as_str()) {
                out.insert(param);
            }
        }
    }

    for cap in is_unsupported_re.captures_iter(text) {
        if let Some(m) = cap.get(1) {
            if !preceded_by_value_qualifier(text, m.start()) {
                if let Some(param) = droppable_param(m.as_str()) {
                    out.insert(param);
                }
            }
        }
    }

    for cap in direct_re.captures_iter(text) {
        if let Some(m) = cap.get(1) {
            let after = text[m.end()..]
                .trim_start_matches(|c: char| matches!(c, '"' | '\'' | '`' | '\\'))
                .trim_start();
            if !after.starts_with('=') && !preceded_by_value_qualifier(text, m.start()) {
                if let Some(param) = droppable_param(m.as_str()) {
                    out.insert(param);
                }
            }
        }
    }

    if tools_unsupported_re.is_match(text) {
        out.insert("tools");
    }

    if extra_re.is_match(text) {
        for cap in loc_re.captures_iter(text) {
            for idx in [1, 2] {
                if let Some(m) = cap.get(idx) {
                    if let Some(param) = droppable_param(m.as_str()) {
                        out.insert(param);
                    }
                }
            }
        }
    }
}

fn parse_refused_params(err_body: &str) -> Vec<&'static str> {
    let mut found = HashSet::new();
    let mut texts = Vec::new();

    let parsed = serde_json::from_str::<Value>(err_body).ok();
    if let Some(parsed) = parsed.as_ref() {
        if let Some(msg) = parsed["error"]["message"].as_str() {
            texts.push(msg);
        } else if let Some(msg) = parsed["error"].as_str() {
            texts.push(msg);
        }
        if let Some(msg) = parsed["message"].as_str() {
            texts.push(msg);
        }
        if let Some(msg) = parsed["detail"].as_str() {
            texts.push(msg);
        } else if let Some(items) = parsed["detail"].as_array() {
            for item in items {
                let is_extra = item["type"].as_str() == Some("extra_forbidden");
                if is_extra {
                    if let Some(loc) = item["loc"].as_array() {
                        if loc.first().and_then(Value::as_str) == Some("body") {
                            if let Some(name) = loc.get(1).and_then(Value::as_str) {
                                if let Some(param) = droppable_param(name) {
                                    found.insert(param);
                                }
                            }
                        }
                    }
                }
                if let Some(msg) = item["msg"].as_str() {
                    texts.push(msg);
                }
            }
        }
    }

    if texts.is_empty() {
        scan_refused_params_text(err_body, &mut found);
    } else {
        for text in texts {
            scan_refused_params_text(text, &mut found);
        }
    }

    DROPPABLE_PARAMS
        .into_iter()
        .filter(|p| found.contains(p))
        .collect()
}

fn apply_refused_params_to_payload(
    payload: &mut serde_json::Map<String, Value>,
    refused: &HashSet<&'static str>,
    has_tool_history: bool,
) -> Vec<&'static str> {
    let mut dropped = Vec::new();
    if refused.contains("stream_options") && payload.remove("stream_options").is_some() {
        dropped.push("stream_options");
    }
    if refused.contains("reasoning_effort") && payload.remove("reasoning_effort").is_some() {
        dropped.push("reasoning_effort");
    }
    if refused.contains("parallel_tool_calls") && payload.remove("parallel_tool_calls").is_some() {
        dropped.push("parallel_tool_calls");
    }
    if refused.contains("tools") && !has_tool_history {
        if payload.remove("tools").is_some() {
            dropped.push("tools");
        }
        // Without `tools`, `tool_choice` is invalid on OpenAI-compatible endpoints.
        payload.remove("tool_choice");
    }
    if refused.contains("tool_choice")
        && payload.get("tool_choice").and_then(Value::as_str) == Some("auto")
    {
        payload.remove("tool_choice");
        dropped.push("tool_choice");
    }
    dropped
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn stream_chat_with_tools(
    http: &reqwest::Client,
    cfg: &Config,
    preferred_model: &str,
    reasoning_effort: Option<&str>,
    messages: Vec<Value>,
    tools: Option<&[Value]>,
    timeout_secs: Option<u64>,
    delta_sink: &dyn super::DeltaSink,
) -> Result<ChatCompletionTurn, String> {
    let clean_base = cfg.magpie_url.trim().trim_end_matches('/');
    if clean_base.is_empty() {
        return Err("Magpie 服务地址不能为空".to_string());
    }
    let model = resolve_magpie_model(http, cfg, preferred_model).await?;
    let collaboration = timeout_secs.is_none();
    // Resolve aliases with the normal short-lived service client. The
    // actual model request instead uses a separate idle-based client.
    let http = if collaboration { super::collaboration_http_client() } else { http };
    let url = format!("{clean_base}/v1/chat/completions");

    let has_tool_history = messages
        .iter()
        .any(|m| m.get("role").and_then(Value::as_str) == Some("tool"));
    let use_tools = tools.filter(|t| !t.is_empty());

    let mut refused = get_cached_refused_params(clean_base, &model);
    let mut retries = 0usize;

    let mut resp = loop {
        let mut payload = serde_json::Map::new();
        payload.insert("model".to_string(), json!(model));
        payload.insert("messages".to_string(), json!(messages));
        payload.insert("stream".to_string(), json!(true));
        if let Some(effort) = reasoning_effort.map(str::trim).filter(|s| !s.is_empty()) {
            payload.insert("reasoning_effort".to_string(), json!(effort));
        }
        if let Some(t) = use_tools {
            payload.insert("tools".to_string(), json!(t));
            payload.insert("tool_choice".to_string(), json!("auto"));
        }
        if delta_sink.include_usage() {
            payload.insert("stream_options".into(), json!({"include_usage":true}));
        }
        apply_refused_params_to_payload(&mut payload, &refused, has_tool_history);
        let sent_stream_options = payload.contains_key("stream_options");
        let sent_reasoning_effort = payload.contains_key("reasoning_effort");
        let sent_parallel_tool_calls = payload.contains_key("parallel_tool_calls");
        let sent_tool_choice_auto =
            payload.get("tool_choice").and_then(Value::as_str) == Some("auto");
        let sent_tools = payload.contains_key("tools");

        delta_sink.request(&payload);
        let mut req = http.post(&url).json(&Value::Object(payload));
        if let Some(timeout_secs) = timeout_secs {
            req = req.timeout(Duration::from_secs(timeout_secs));
        }
        if !cfg.magpie_token.trim().is_empty() {
            req = req.bearer_auth(cfg.magpie_token.trim());
        }
        // Header latency is independent of the total turn duration.
        let sent = if collaboration {
            tokio::time::timeout(crate::commands::herdr::COLLABORATION_IDLE_LIMIT, req.send()).await
                .map_err(|_| "Magpie 连续 20 分钟未收到响应头；请求可能已送达，未自动重试".to_string())?
        } else {
            req.send().await
        };
        let resp = sent.map_err(|err| format!("连接 Magpie 模型接口失败: {err}"))?;
        let status = resp.status();
        if status.is_success() {
            break resp;
        }
        let body = resp.text().await.unwrap_or_default();
        if retries < MAX_REFUSED_PARAM_RETRIES && matches!(status.as_u16(), 400 | 422) {
            let detected = parse_refused_params(&body);
            let mut newly_refused = Vec::new();
            for param in detected {
                let present_and_droppable = match param {
                    "stream_options" => sent_stream_options,
                    "reasoning_effort" => sent_reasoning_effort,
                    "parallel_tool_calls" => sent_parallel_tool_calls,
                    "tool_choice" => sent_tool_choice_auto,
                    "tools" => sent_tools && !has_tool_history,
                    _ => false,
                };
                if present_and_droppable && refused.insert(param) {
                    newly_refused.push(param);
                }
            }
            if !newly_refused.is_empty() {
                record_refused_params(clean_base, &model, &newly_refused);
                eprintln!(
                    "[RefusedParams] Magpie {} (model={}) refused {:?} (HTTP {}), retrying without: {}",
                    clean_base,
                    model,
                    newly_refused,
                    status,
                    super::service_message(&body, &cfg.magpie_token)
                );
                retries += 1;
                continue;
            }
        }
        let err_msg = serde_json::from_str::<Value>(&body)
            .ok()
            .and_then(|v| v["error"]["message"].as_str().map(str::to_string))
            .unwrap_or(body);
        return Err(format!(
            "Magpie HTTP {status} · {}",
            super::service_message(&err_msg, &cfg.magpie_token)
        ));
    };

    let mut raw_buf = Vec::new();
    let mut pending = Vec::new();
    let mut accumulated = String::new();
    let mut acc = StreamAccumulator::default();
    loop {
        let chunk = resp
            .chunk()
            .await
            .map_err(|err| format!("读取 Magpie 流失败: {err}"))?;
        let bytes = chunk.as_deref().unwrap_or(b"\n");
        // Some gateways return a single JSON message despite stream=true.
        if accumulated.is_empty() && acc.tool_calls.is_empty() {
            raw_buf.extend_from_slice(bytes);
        }
        for ev in chat_stream_events(&mut pending, bytes, &mut acc) {
            match ev {
                StreamEvent::Text(delta) => {
                    accumulated.push_str(&delta);
                    delta_sink.emit(&delta, &accumulated).await;
                }
                StreamEvent::Thinking(delta) => {
                    delta_sink.emit_thinking(&delta).await;
                }
            }
        }
        if let Some(error) = &acc.stream_error {
            return Err(format!("Magpie 模型流失败：{}；未自动重试", super::service_message(error, &cfg.magpie_token)));
        }
        if chunk.is_none() || acc.done {
            break;
        }
    }

    let mut complete_json_response = false;
    if accumulated.trim().is_empty() && acc.tool_calls.is_empty() {
        if let Ok(parsed) = serde_json::from_slice::<Value>(&raw_buf) {
            acc.ingest_usage(&parsed);
            let choice = &parsed["choices"][0];
            complete_json_response = choice["message"].is_object();
            if parsed.get("error").is_some_and(|e| !e.is_null()) {
                return Err("Magpie 模型接口报告错误；未自动重试".into());
            }
            if let Some(txt) = choice["message"]["content"].as_str() {
                accumulated = txt.to_string();
                if !accumulated.is_empty() {
                    delta_sink.emit(&accumulated, &accumulated).await;
                }
            }
            if let Some(tcs) = choice["message"]["tool_calls"].as_array() {
                acc.ingest_tool_calls(tcs);
            }
            if let Some(reason) = choice["finish_reason"].as_str() {
                acc.finish_reason = Some(reason.to_string());
            }
        }
    }

    if (collaboration || delta_sink.require_complete()) && !acc.done && acc.finish_reason.is_none() && !complete_json_response {
        return Err("Magpie 连接结束，但未收到完整轮次结束标记；未自动重试".into());
    }
    if matches!(acc.finish_reason.as_deref(), Some("error" | "failed" | "cancelled" | "content_filter")) {
        return Err(format!("Magpie 模型未完成响应（{}）", acc.finish_reason.as_deref().unwrap_or_default()));
    }
    let finish_reason = acc.finish_reason.clone();
    let prompt_tokens = acc.prompt_tokens;
    let cached_tokens = acc.cached_tokens.filter(|&c| prompt_tokens.is_some_and(|n| c <= n));
    let tool_calls = acc.finish();
    Ok(ChatCompletionTurn {
        content: accumulated,
        tool_calls,
        finish_reason,
        prompt_tokens,
        cached_tokens,
    })
}

#[cfg(test)]
mod tests {
    use super::{
        backfill_history_snapshots, merge_accounts_and_quotas, normalize_history_payload,
        normalize_models_payload, normalize_quotas_payload, parse_agy_usage_json,
        parse_usage_summary,
    };
    use serde_json::json;

    #[test]
    fn reported_prompt_tokens_survive_split_stream_usage_event() {
        let input=b"data: {\"choices\":[],\"usage\":{\"prompt_tokens\":600,\"prompt_tokens_details\":{\"cached_tokens\":480},\"completion_tokens\":20}}\n\ndata: [DONE]\n\n";
        let mut acc=super::StreamAccumulator::default();
        let mut pending=Vec::new();
        for part in input.chunks(7) {super::chat_stream_deltas(&mut pending,part,&mut acc);}
        assert_eq!(acc.prompt_tokens,Some(600));
        assert_eq!(acc.cached_tokens,Some(480));
        assert!(acc.done);
    }

    #[test]
    fn usage_distinguishes_zero_from_missing_and_stream_options_can_be_declined() {
        let mut acc = super::StreamAccumulator::default();
        acc.ingest_usage(&json!({"usage":{"prompt_tokens":42}}));
        assert_eq!(acc.cached_tokens, None);
        acc.ingest_usage(&json!({"usage":{"prompt_tokens_details":{"cached_tokens":0}}}));
        assert_eq!(acc.cached_tokens, Some(0));
        acc.ingest_usage(&json!({"usage":{"input_tokens":50,"input_tokens_details":{"cached_tokens":40}}}));
        assert_eq!((acc.prompt_tokens, acc.cached_tokens), (Some(50), Some(40)));
        let refused = super::parse_refused_params("Unsupported parameter: stream_options");
        assert_eq!(refused, ["stream_options"]);
        let mut payload = json!({"stream_options":{"include_usage":true},"tools":[{}]});
        super::apply_refused_params_to_payload(payload.as_object_mut().unwrap(), &refused.into_iter().collect(), true);
        assert_eq!(payload, json!({"tools":[{}]}));
    }

    #[test]
    fn handles_split_utf8_and_unterminated_gateway_events() {
        let input = concat!(
            "event: message\r\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"你好\"}}]}\r\n\r\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"，继续👋\"}}]}",
        );
        for size in 1..=input.len() {
            let mut pending = Vec::new();
            let mut parts = Vec::new();
            for chunk in input.as_bytes().chunks(size) {
                parts.extend(super::chat_deltas(&mut pending, chunk));
            }
            parts.extend(super::chat_deltas(&mut pending, b"\n"));
            assert_eq!(parts, ["你好", "，继续👋"]);
            assert!(super::chat_deltas(&mut pending, b"data: [DONE]\n\n").is_empty());
        }
    }

    #[test]
    fn assembles_streaming_tool_calls_across_chunks() {
        let input = concat!(
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_a\",\"type\":\"function\",\"function\":{\"name\":\"git_inspect\",\"arguments\":\"{\\\"path\\\":\\\"d:/\"}}]}}]}\n",
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"arguments\":\"panel\\\",\\\"action\\\":\\\"status\\\"}\"}}]}}]}\n",
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":1,\"type\":\"function\",\"function\":{\"name\":\"list_projects\",\"arguments\":\"{}\"}}]},\"finish_reason\":\"tool_calls\"}]}\n",
            "data: [DONE]\n",
        );
        for size in [7usize, 23, input.len()] {
            let mut pending = Vec::new();
            let mut acc = super::StreamAccumulator::default();
            for chunk in input.as_bytes().chunks(size) {
                let _ = super::chat_stream_deltas(&mut pending, chunk, &mut acc);
            }
            let _ = super::chat_stream_deltas(&mut pending, b"\n", &mut acc);
            assert_eq!(acc.finish_reason.as_deref(), Some("tool_calls"));
            let calls = acc.finish();
            assert_eq!(calls.len(), 2);
            assert_eq!(calls[0].id, "call_a");
            assert_eq!(calls[0].name, "git_inspect");
            assert_eq!(calls[0].arguments, r#"{"path":"d:/panel","action":"status"}"#);
            assert_eq!(calls[1].id, "call_1");
            assert_eq!(calls[1].name, "list_projects");
            assert_eq!(calls[1].arguments, "{}");
        }
    }

    #[test]
    fn normalizes_live_magpie_data_shape() {
        let payload = json!({
            "data": [
                {
                    "provider": "codex",
                    "name": "ChatGPT",
                    "plan": "plus",
                    "user": "sample1@example.com",
                    "windows": [
                        { "name": "5 hours", "used": 0, "remaining": 100, "resetsAt": "2026-12-07T23:03:15+08:00" },
                        { "name": "7 days", "used": 93, "remaining": 7, "resetsAt": "2026-12-10T15:38:13+08:00" }
                    ],
                    "readAt": "2026-12-07T20:16:25+08:00"
                },
                {
                    "provider": "zcode",
                    "name": "ZCode",
                    "user": "ZCode",
                    "windows": [],
                    "error": "this account has no GLM Coding Plan"
                },
                {
                    "provider": "workbuddy",
                    "name": "WorkBuddy",
                    "plan": "Free plan",
                    "user": "demo-account-a@example.com",
                    "windows": [
                        { "name": "Credits", "used": 100, "remaining": 0, "display": "500 / 500", "aside": true },
                        { "name": "Total credits", "used": 89.78, "remaining": 10.22, "display": "4367.31 / 4864" }
                    ]
                }
            ]
        });
        let res = normalize_quotas_payload(&payload);
        assert_eq!(res.items.len(), 3);
        assert_eq!(res.items[0].display_name, "ChatGPT");
        assert_eq!(res.items[0].account, "sample1@example.com");
        assert_eq!(res.items[0].windows.len(), 2);
        assert_eq!(
            res.items[0].window_5h.as_ref().unwrap().remaining_pct,
            Some(100.0)
        );
        assert_eq!(
            res.items[0].window_weekly.as_ref().unwrap().remaining_pct,
            Some(7.0)
        );
        assert_eq!(res.items[1].status, "error");
        assert!(res.items[1].error.is_some());
        // WorkBuddy primary window min should ignore aside=true (0%), so min is 10.22
        assert!((res.items[2].min_remaining_pct.unwrap() - 10.22).abs() < 0.01);
        assert_eq!(res.lowest_remaining_pct, Some(7.0));
    }

    #[test]
    fn normalizes_history_lines_into_rows() {
        let payload = json!({
            "data": [
                {
                    "provider": "agy-cli",
                    "user": "sample2@example.com",
                    "lines": [
                        {
                            "name": "Claude & GPT · 5 hours",
                            "points": [
                                { "at": "2026-11-27T06:33:28Z", "left": 100, "resetsAt": "2026-11-27T11:33:26Z" },
                                { "at": "2026-12-07T16:05:00Z", "left": 65.5, "resetsAt": "2026-12-07T21:05:00Z" }
                            ]
                        }
                    ]
                }
            ]
        });
        let hist = normalize_history_payload(&payload);
        assert_eq!(hist.rows.len(), 1);
        assert_eq!(hist.rows[0].provider, "agy-cli");
        assert_eq!(hist.rows[0].left_pct, Some(65.5));
        assert_eq!(hist.rows[0].window_name, "Claude & GPT · 5 hours");
    }

    #[test]
    fn merges_accounts_and_quotas_and_excludes_disabled_from_lowest() {
        let accounts = json!({
            "data": [
                { "provider": "codex", "providerName": "ChatGPT", "kind": "account", "user": "main@example.com", "plan": "plus", "on": true },
                { "provider": "codex", "providerName": "ChatGPT", "kind": "account", "user": "backup@example.com", "plan": "free", "on": false },
                { "provider": "qwen-cn", "providerName": "Qwen (China)", "kind": "key", "label": "demo-key-placeholder", "on": true }
            ]
        });
        let quotas = json!({
            "data": [
                {
                    "provider": "codex",
                    "name": "ChatGPT",
                    "user": "main@example.com",
                    "windows": [{ "name": "5 hours", "remaining": 62.0 }]
                },
                {
                    "provider": "codex",
                    "name": "ChatGPT",
                    "user": "backup@example.com",
                    "windows": [{ "name": "5 hours", "remaining": 5.0 }]
                }
            ]
        });
        let merged = merge_accounts_and_quotas(Some(&accounts), &quotas);
        assert_eq!(merged.items.len(), 3);
        let backup = merged
            .items
            .iter()
            .find(|i| i.account == "backup@example.com")
            .unwrap();
        assert!(!backup.enabled);
        assert_eq!(backup.status, "disabled");
        let qwen = merged
            .items
            .iter()
            .find(|i| i.provider == "qwen-cn")
            .unwrap();
        assert_eq!(qwen.kind.as_deref(), Some("key"));
        assert_eq!(qwen.display_name, "Qwen (China)");
        // Disabled account's 5% should not pull down lowest_remaining_pct
        assert_eq!(merged.lowest_remaining_pct, Some(62.0));
    }

    #[test]
    fn backfills_antigravity_history_snapshot_and_parses_usage() {
        let accounts = json!({
            "data": [
                { "provider": "agy-cli", "providerName": "Antigravity (local agy CLI)", "kind": "account", "user": "sample3@example.com", "on": false }
            ]
        });
        let quotas = json!({ "data": [] });
        let history = json!({
            "data": [
                {
                    "provider": "agy-cli",
                    "user": "sample3@example.com",
                    "lines": [
                        {
                            "name": "Gemini · 5 hours",
                            "points": [{ "at": "2026-12-06T13:18:32Z", "left": 86.82, "resetsAt": "2026-12-06T18:18:32Z" }]
                        },
                        {
                            "name": "Claude & GPT · 5 hours",
                            "points": [{ "at": "2026-12-06T13:18:32Z", "left": 100.0, "resetsAt": "2026-12-06T18:18:32Z" }]
                        }
                    ]
                }
            ]
        });
        let mut merged = merge_accounts_and_quotas(Some(&accounts), &quotas);
        backfill_history_snapshots(&mut merged.items, Some(&history));
        assert!(merged.items[0].is_snapshot);
        assert_eq!(merged.items[0].windows.len(), 2);
        assert!((merged.items[0].min_remaining_pct.unwrap() - 86.82).abs() < 0.01);

        let usage = json!({
            "period": "30d",
            "calls": 12122,
            "errors": 32,
            "input": 60836568,
            "output": 7725924,
            "cache_read": 1791256427,
            "cost": 105.489,
            "ttft_ms": 1420.5,
            "models": [
                { "id": "workbuddy/deepseek-v4.1-flash", "provider": "workbuddy", "model": "deepseek-v4.1-flash", "host": "demo-account-a@example.com", "calls": 4543, "errors": 10, "retried": 19, "canceled": 17, "input": 18238964, "output": 3945119, "cache_read": 865534976, "cost": 12.5 }
            ],
            "sessions": [
                { "id": "sess-1", "agent": "alma", "calls": 663, "errors": 4, "retried": 14, "canceled": 4, "input": 6692617, "output": 96462, "cache_read": 143042304, "cost": 35.52 }
            ],
            "series": [
                { "label": "Dec 6", "time": "2026-12-06T00:00:00+08:00", "calls": 279, "errors": 3, "retried": 2, "canceled": 6, "input": 900229, "output": 259819, "cache_read": 13495807, "cost": 0.21, "timed": 263, "ttft_ms": 1458648.0 },
                { "label": "Dec 7", "time": "2026-12-07T00:00:00+08:00", "calls": 436, "errors": 0, "retried": 1, "canceled": 8, "input": 1542288, "output": 329264, "cache_read": 56010527, "cost": 0.095, "timed": 426, "ttft_ms": 2197124.0 }
            ]
        });
        let u = parse_usage_summary(&usage).unwrap();
        assert_eq!(u.calls, 12122);
        assert_eq!(u.period, "30d");
        assert!((u.cost - 105.489).abs() < 0.001);
        assert_eq!(u.models.len(), 1);
        assert_eq!(u.models[0].name, "deepseek-v4.1-flash");
        assert_eq!(u.sessions.len(), 1);
        assert_eq!(u.sessions[0].calls, 663);
        assert_eq!(u.series.len(), 2);
        assert_eq!(u.series[0].name, "Dec 7");
        assert!((u.series[0].ttft_ms.unwrap() - (2197124.0 / 426.0)).abs() < 0.1);
    }

    #[test]
    fn parses_live_agy_cli_usage_json() {
        let payload = json!({
            "status": "SUCCESS",
            "command": {
                "name": "usage",
                "data": {
                    "groups": [
                        {
                            "name": "Gemini Models",
                            "buckets": [
                                { "id": "gemini-weekly", "window": "weekly", "remaining_fraction": 0.7223, "reset_time": "2026-12-13T09:52:21Z" },
                                { "id": "gemini-5h", "window": "5h", "remaining_fraction": 0.1480, "reset_time": "2026-12-07T17:17:41Z" }
                            ]
                        },
                        {
                            "name": "Claude and GPT models",
                            "buckets": [
                                { "id": "3p-weekly", "window": "weekly", "remaining_fraction": 1, "reset_time": "1970-01-01T00:00:00Z" },
                                { "id": "3p-5h", "window": "5h", "remaining_fraction": 1, "reset_time": "1970-01-01T00:00:00Z" }
                            ]
                        }
                    ]
                }
            }
        });
        let item = parse_agy_usage_json(&payload).unwrap();
        assert_eq!(item.provider, "agy-cli");
        assert!(!item.is_snapshot);
        assert_eq!(item.windows.len(), 4);
        assert_eq!(item.windows[0].name, "Gemini · Weekly");
        assert!((item.windows[0].remaining_pct.unwrap() - 72.23).abs() < 0.05);
        assert_eq!(item.windows[1].name, "Gemini · 5 hours");
        assert!((item.windows[1].remaining_pct.unwrap() - 14.80).abs() < 0.05);
        assert_eq!(item.windows[2].name, "Claude & GPT · Weekly");
        assert_eq!(item.windows[2].reset_at, None);
        assert!((item.min_remaining_pct.unwrap() - 14.80).abs() < 0.05);
    }

    #[test]
    fn normalizes_magpie_models_list() {
        let raw = json!({
            "object": "list",
            "data": [
                {
                    "id": "agy-cli/gemini-4-hydrogen",
                    "display_name": "Gemini 4 Hydrogen",
                    "magpie_label": "Gemini 4 Hydrogen · Antigravity",
                    "owned_by": "agy-cli",
                    "context_length": 1048576,
                    "reasoning": true,
                    "reasoning_levels": ["low", "medium", "high", "xhigh"]
                },
                {
                    "id": "local/qwen4-35b-a3b-apex-i-compact",
                    "owned_by": "local"
                }
            ]
        });
        let models = normalize_models_payload(&raw);
        assert_eq!(models.len(), 2);
        assert_eq!(models[0].id, "agy-cli/gemini-4-hydrogen");
        assert_eq!(models[0].display_name, "Gemini 4 Hydrogen");
        assert_eq!(models[0].context_length, Some(1048576));
        assert!(models[0].reasoning);
        assert_eq!(
            models[0].reasoning_levels,
            vec!["low", "medium", "high", "xhigh"]
        );
        assert_eq!(models[1].display_name, "local/qwen4-35b-a3b-apex-i-compact");
        assert!(!models[1].reasoning);
        assert!(models[1].reasoning_levels.is_empty());
    }

    #[test]
    fn parses_refused_params_from_gateway_errors() {
        // LiteLLM list and dict formats
        assert_eq!(
            super::parse_refused_params(
                r#"{"error":{"message":"litellm.UnsupportedParamsError: anthropic does not support parameters: ['reasoning_effort', 'tool_choice'], for model=claude-sonnet-5-6."}}"#
            ),
            vec!["reasoning_effort", "tool_choice"]
        );
        assert_eq!(
            super::parse_refused_params(
                "does not support parameters: {'parallel_tool_calls': True}"
            ),
            vec!["parallel_tool_calls"]
        );

        // OpenAI / Gemini / serde / Python formats
        assert_eq!(
            super::parse_refused_params(
                r#"{"error":{"message":"Unsupported parameter: 'reasoning_effort' is not supported with this model.","param":"reasoning_effort"}}"#
            ),
            vec!["reasoning_effort"]
        );
        assert_eq!(
            super::parse_refused_params(r#"{"error":{"message":"Unknown parameter: 'tool_choice'."}}"#),
            vec!["tool_choice"]
        );
        assert_eq!(
            super::parse_refused_params("Unrecognized request argument supplied: parallel_tool_calls"),
            vec!["parallel_tool_calls"]
        );
        assert_eq!(
            super::parse_refused_params(r#"Unknown name "reasoning_effort": Cannot find field."#),
            vec!["reasoning_effort"]
        );
        assert_eq!(
            super::parse_refused_params("unexpected keyword argument 'parallel_tool_calls'"),
            vec!["parallel_tool_calls"]
        );
        assert_eq!(
            super::parse_refused_params(
                r#"{"error":{"message":"tool_choice is not supported by this provider"}}"#
            ),
            vec!["tool_choice"]
        );
        assert_eq!(
            super::parse_refused_params("property 'tool_choice' is unsupported"),
            vec!["tool_choice"]
        );

        // Pydantic 422 extra_forbidden structured and text formats
        assert_eq!(
            super::parse_refused_params(
                r#"{"detail":[{"type":"extra_forbidden","loc":["body","reasoning_effort"],"msg":"Extra inputs are not permitted"}]}"#
            ),
            vec!["reasoning_effort"]
        );
        assert_eq!(
            super::parse_refused_params("parallel_tool_calls: Extra inputs are not permitted"),
            vec!["parallel_tool_calls"]
        );

        // Direct "does not support <param>" phrasing
        assert_eq!(
            super::parse_refused_params("This model does not support reasoning_effort."),
            vec!["reasoning_effort"]
        );

        // Explicit tools / function-calling unsupported errors
        assert_eq!(
            super::parse_refused_params(
                r#"{"error":{"message":"This model does not support tools"}}"#
            ),
            vec!["tools"]
        );
        assert_eq!(
            super::parse_refused_params(
                r#"{"error":{"message":"No endpoints found that support tool use"}}"#
            ),
            vec!["tools"]
        );
        assert_eq!(
            super::parse_refused_params(
                r#"{"error":{"message":"function calling is not supported for this model"}}"#
            ),
            vec!["tools"]
        );
        assert_eq!(
            super::parse_refused_params(
                r#"{"error":{"message":"tools are not supported by this deployment"}}"#
            ),
            vec!["tools"]
        );
    }

    #[test]
    fn ignores_unrelated_errors_when_parsing_refused_params() {
        assert!(super::parse_refused_params(
            r#"{"error":{"message":"Invalid value for 'temperature': 2.5. Must be between 0 and 2."}}"#
        )
        .is_empty());
        assert!(super::parse_refused_params(
            r#"{"error":{"message":"This model's maximum context length is 8192 tokens, requested 10240."}}"#
        )
        .is_empty());
        assert!(super::parse_refused_params(
            r#"{"error":{"message":"Invalid value for 'reasoning_effort': 'extreme'.","param":"reasoning_effort"}}"#
        )
        .is_empty());
        assert!(super::parse_refused_params(
            r#"{"error":{"message":"The value of 'tool_choice' is not supported"}}"#
        )
        .is_empty());
        assert!(super::parse_refused_params(
            r#"{"error":{"message":"Invalid schema for function 'search' in tools[0]: missing 'type'"}}"#
        )
        .is_empty());
        assert!(super::parse_refused_params(
            r#"{"error":{"message":"model does not support reasoning_effort='xhigh'"}}"#
        )
        .is_empty());
        assert!(super::parse_refused_params(
            r#"{"error":{"message":"Unsupported parameter: 'temperature'"}}"#
        )
        .is_empty());
    }

    #[test]
    fn caches_refused_params_per_endpoint_and_model_and_applies_safely() {
        let base_a = "http://unit-test-refused-a.local:3425";
        let base_b = "http://unit-test-refused-b.local:3425";
        let model = "test-model-refused-cache";

        super::record_refused_params(base_a, model, &["reasoning_effort", "tool_choice"]);
        super::record_refused_params(base_b, model, &["tools"]);

        let cached_a = super::get_cached_refused_params(base_a, model);
        assert!(cached_a.contains("reasoning_effort"));
        assert!(cached_a.contains("tool_choice"));
        assert!(!cached_a.contains("tools"));

        let cached_other_model = super::get_cached_refused_params(base_a, "other-model");
        assert!(cached_other_model.is_empty());

        // Dropping reasoning_effort and tool_choice preserves tools, even with tool history
        let mut payload = serde_json::Map::new();
        payload.insert("model".into(), json!(model));
        payload.insert("reasoning_effort".into(), json!("high"));
        payload.insert("tools".into(), json!([{"type": "function"}]));
        payload.insert("tool_choice".into(), json!("auto"));
        let dropped = super::apply_refused_params_to_payload(&mut payload, &cached_a, true);
        assert_eq!(dropped, vec!["reasoning_effort", "tool_choice"]);
        assert!(!payload.contains_key("reasoning_effort"));
        assert!(!payload.contains_key("tool_choice"));
        assert!(payload.contains_key("tools"));

        // Non-auto tool_choice stays untouched
        let mut non_auto = serde_json::Map::new();
        non_auto.insert("tool_choice".into(), json!("required"));
        let dropped_non_auto =
            super::apply_refused_params_to_payload(&mut non_auto, &cached_a, false);
        assert!(dropped_non_auto.is_empty());
        assert_eq!(non_auto.get("tool_choice"), Some(&json!("required")));

        // Cached `tools` drops tools + orphan tool_choice only when !has_tool_history
        let cached_b = super::get_cached_refused_params(base_b, model);
        let mut payload_no_hist = serde_json::Map::new();
        payload_no_hist.insert("tools".into(), json!([{"type": "function"}]));
        payload_no_hist.insert("tool_choice".into(), json!("auto"));
        let dropped_b =
            super::apply_refused_params_to_payload(&mut payload_no_hist, &cached_b, false);
        assert_eq!(dropped_b, vec!["tools"]);
        assert!(!payload_no_hist.contains_key("tools"));
        assert!(!payload_no_hist.contains_key("tool_choice"));

        let mut payload_with_hist = serde_json::Map::new();
        payload_with_hist.insert("tools".into(), json!([{"type": "function"}]));
        payload_with_hist.insert("tool_choice".into(), json!("auto"));
        let dropped_hist =
            super::apply_refused_params_to_payload(&mut payload_with_hist, &cached_b, true);
        assert!(dropped_hist.is_empty());
        assert!(payload_with_hist.contains_key("tools"));
        assert!(payload_with_hist.contains_key("tool_choice"));
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(default)]
pub struct Config {
    pub magpie_url: String,
    pub magpie_token: String,
    pub magpie_cli_path: String,
    pub magpie_config_dir: String,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            magpie_url: "http://127.0.0.1:3425".into(),
            magpie_token: "magpie".into(),
            magpie_cli_path: String::new(),
            magpie_config_dir: String::new(),
        }
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Patch {
    url: Option<String>,
    token: Option<String>,
    #[serde(rename = "cliPath")]
    cli_path: Option<String>,
    #[serde(rename = "configDir")]
    config_dir: Option<String>,
}
fn apply(cfg: &mut Config, patch: Patch) -> Result<(), String> {
    if let Some(url) = patch.url {
        let url = url.trim().trim_end_matches('/');
        super::validate_endpoint(url)?;
        if url != cfg.magpie_url.trim_end_matches('/') {
            cfg.magpie_token.clear();
        }
        cfg.magpie_url = url.to_owned();
    }
    if let Some(token) = patch.token {
        cfg.magpie_token = token;
    }
    if let Some(cli_path) = patch.cli_path {
        cfg.magpie_cli_path = cli_path.trim().to_owned();
    }
    if let Some(config_dir) = patch.config_dir {
        cfg.magpie_config_dir = config_dir.trim().to_owned();
    }
    Ok(())
}

pub(super) const PLUGIN: super::Plugin = super::Plugin {
    id: "magpie",
    commands: &[
        "quotas",
        "models",
        "history",
        "test",
        "libraryOverview",
        "libraryAction",
    ],
    menu: &[],
    settings: |all| {
        json!({
            "url": all.magpie.magpie_url,
            "hasToken": !all.magpie.magpie_token.is_empty(),
            "cliPath": all.magpie.magpie_cli_path,
            "configDir": all.magpie.magpie_config_dir,
        })
    },
    configure: |all, patch| apply(&mut all.magpie, super::decode(patch)?),
    invoke: |state, all, command, input| {
        Box::pin(async move {
            let mut cfg = all.magpie.clone();
            if command == "test" {
                apply(&mut cfg, super::decode(input)?)?;
                let url = cfg.magpie_url.clone();
                let token = (!cfg.magpie_token.is_empty()).then_some(cfg.magpie_token.clone());
                return Ok(json!(magpie_list_models(state, url, token).await?));
            }
            let url = cfg.magpie_url.clone();
            let token = (!cfg.magpie_token.is_empty()).then_some(cfg.magpie_token.clone());
            Ok(match command {
                "quotas" => {
                    match fetch_capped_key_quota(&state.http, &url, token.as_deref()).await {
                        Some(report) => json!(report),
                        None => json!(magpie_get_quotas(state, url, token).await?),
                    }
                }
                "models" => json!(magpie_list_models(state, url, token).await?),
                "history" => json!(magpie_get_history(state, url, token).await?),
                "libraryOverview" => json!(library::get_overview(all, &cfg).await?),
                "libraryAction" => library::run_action(all, &cfg, input).await?,
                _ => return Err("无效的模型网关命令".into()),
            })
        })
    },
    background: |app, all| {
        Box::pin(async move {
            use tauri::Manager;
            let cfg = all.magpie;
            let status = async {
                let state = app.state::<AppState>();
                loop {
                    let tip = match fetch_lowest_quota_pct(
                        &state.http,
                        &cfg.magpie_url,
                        Some(&cfg.magpie_token),
                    )
                    .await
                    {
                        Ok(Some(pct)) => format!("Magpie 最低额度: {pct:.0}%"),
                        Ok(None) => "Magpie: 无数据".to_string(),
                        Err(_) => "Magpie: 离线".to_string(),
                    };
                    super::tooltip(&app, "magpie", Some(tip));
                    tokio::time::sleep(Duration::from_secs(30)).await;
                }
            };
            tokio::join!(status, refresh_agy(&app));
        })
    },
};
