pub(crate) mod library;
mod limit;
mod models;
use crate::models::{now_ms, AppState};
use models::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::OnceLock;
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

pub(crate) use super::gateway::get_json as get_magpie_json;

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

pub async fn magpie_list_models(
    state: &AppState,
    base_url: String,
    token: Option<String>,
) -> Result<Vec<super::gateway::ModelItem>, String> {
    super::gateway::list_endpoint_models(&state.http, &super::gateway::Endpoint::magpie(base_url, token.unwrap_or_default())).await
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
    after_configure: None,
    native_gateway: None,
    default_disabled: true,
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
            "url": all.magpie().magpie_url,
            "hasToken": !all.magpie().magpie_token.is_empty(),
            "cliPath": all.magpie().magpie_cli_path,
            "configDir": all.magpie().magpie_config_dir,
        })
    },
    configure: |all, patch| {
        let mut cfg = all.magpie();
        apply(&mut cfg, super::decode(patch)?)?;
        all.set_magpie(cfg);
        Ok(())
    },
    invoke: |state, all, command, input| {
        Box::pin(async move {
            let mut cfg = all.magpie().clone();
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
            let cfg = all.magpie();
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

impl crate::plugins::PluginConfig {
    pub(crate) fn magpie(&self) -> Config {
        self.flat_typed(&["magpie_url", "magpie_token", "magpie_cli_path", "magpie_config_dir"])
    }
    pub(crate) fn set_magpie(&mut self, v: Config) { self.set_flat_typed(&v); }
}
