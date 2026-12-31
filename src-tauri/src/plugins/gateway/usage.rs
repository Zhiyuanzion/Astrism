use chrono::{Local, TimeZone};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{BufRead, Write};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UsageRecord {
    pub time_ms: u64,
    pub route: String,
    #[serde(default)]
    pub provider_id: String,
    pub model: String,
    #[serde(default)]
    pub agent: String,
    #[serde(default)]
    pub session: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub retried: u32,
    #[serde(default)]
    pub ttft_ms: Option<u64>,
    #[serde(default)]
    pub duration_ms: Option<u64>,
    #[serde(default)]
    pub cost: Option<f64>,
    pub input: Option<usize>,
    pub output: Option<usize>,
    pub cached: Option<usize>,
}

/// Rough per-1M-token USD pricing table (input, output, cached_input) for local cost estimation.
pub fn estimate_cost(
    model: &str,
    input: Option<usize>,
    output: Option<usize>,
    cached: Option<usize>,
) -> f64 {
    let inp = input.unwrap_or(0) as f64;
    let out = output.unwrap_or(0) as f64;
    let cache = cached.unwrap_or(0).min(input.unwrap_or(0)) as f64;
    let fresh_inp = (inp - cache).max(0.0);
    if inp == 0.0 && out == 0.0 {
        return 0.0;
    }

    let m = model.to_ascii_lowercase();
    let (in_rate, out_rate, cache_rate) = if m.contains("claude-opus") || m.contains("opus-4") || m.contains("opus-5") {
        (15.0, 75.0, 1.5)
    } else if m.contains("claude-sonnet") || m.contains("sonnet-4") || m.contains("sonnet-3") {
        (3.0, 15.0, 0.3)
    } else if m.contains("claude-haiku") || m.contains("haiku") {
        (0.8, 4.0, 0.08)
    } else if m.contains("gpt-5") || m.contains("gpt-6") {
        (2.5, 10.0, 0.25)
    } else if m.contains("gpt-4.1-mini") || m.contains("gpt-4o-mini") || m.contains("o4-mini") || m.contains("o3-mini") {
        (0.4, 1.6, 0.1)
    } else if m.contains("gpt-4.1") || m.contains("gpt-4o") {
        (2.5, 10.0, 1.25)
    } else if m.contains("o3") || m.contains("o1") {
        (10.0, 40.0, 2.5)
    } else if m.contains("gemini-2.5-pro") || m.contains("gemini-3-pro") || m.contains("gemini-4") {
        (1.25, 10.0, 0.31)
    } else if m.contains("gemini-2.5-flash") || m.contains("gemini-2.0-flash") || m.contains("gemini-flash") {
        (0.15, 0.6, 0.04)
    } else if m.contains("deepseek-reasoner") || m.contains("deepseek-r1") {
        (0.55, 2.19, 0.14)
    } else if m.contains("deepseek") {
        (0.27, 1.10, 0.07)
    } else if m.contains("qwen-max") || m.contains("qwen4-max") || m.contains("qwen3-coder") {
        (1.2, 6.0, 0.3)
    } else if m.contains("qwen") {
        (0.3, 1.2, 0.08)
    } else if m.contains("glm") {
        (0.5, 2.0, 0.1)
    } else if m.contains("kimi") || m.contains("moonshot") {
        (0.6, 2.5, 0.15)
    } else if m.contains("grok-3-mini") {
        (0.3, 0.5, 0.08)
    } else if m.contains("grok") {
        (3.0, 15.0, 0.75)
    } else {
        (0.0, 0.0, 0.0)
    };

    (fresh_inp * in_rate + cache * cache_rate + out * out_rate) / 1_000_000.0
}

pub fn append_record(path: &Path, entry: &UsageRecord) -> Result<(), String> {
    let mut bytes = serde_json::to_vec(entry).map_err(|e| e.to_string())?;
    bytes.push(b'\n');
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .and_then(|mut f| f.write_all(&bytes))
        .map_err(|e| e.to_string())
}

pub fn clear_records(path: &Path) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}

#[derive(Default)]
struct AggBucket {
    id: String,
    name: String,
    provider: Option<String>,
    host: Option<String>,
    calls: u64,
    gateway_requests: u64,
    external_turns: u64,
    errors: u64,
    retried: u64,
    canceled: u64,
    input_tokens: u64,
    output_tokens: u64,
    cache_read_tokens: u64,
    input_reports: u64,
    output_reports: u64,
    cache_reports: u64,
    cache_paired_input: u64,
    cache_paired_read: u64,
    cost: f64,
    cost_reports: u64,
    ttft_sum: f64,
    ttft_count: u64,
    duration_sum: f64,
    duration_count: u64,
}

impl AggBucket {
    fn ingest(&mut self, rec: &UsageRecord, cost: Option<f64>) {
        self.calls += 1;
        if rec.provider_id.starts_with("external:") {
            self.external_turns += 1;
        } else {
            self.gateway_requests += 1;
        }
        match rec.status.as_str() {
            "error" => self.errors += 1,
            "canceled" => self.canceled += 1,
            _ => {}
        }
        self.retried += u64::from(rec.retried);
        if let Some(n) = rec.input {
            self.input_tokens += n as u64;
            self.input_reports += 1;
        }
        if let Some(n) = rec.output {
            self.output_tokens += n as u64;
            self.output_reports += 1;
        }
        if let Some(n) = rec.cached {
            self.cache_read_tokens += n as u64;
            self.cache_reports += 1;
        }
        // Cache reads are a subset of provider-normalized input. Only paired,
        // internally consistent reports are eligible for the hit-rate denominator.
        if let (Some(input), Some(cached)) = (rec.input, rec.cached) {
            if cached <= input {
                self.cache_paired_input += input as u64;
                self.cache_paired_read += cached as u64;
            }
        }
        if let Some(cost) = cost { self.cost += cost; self.cost_reports += 1; }
        if let Some(t) = rec.ttft_ms {
            self.ttft_sum += t as f64;
            self.ttft_count += 1;
        }
        if let Some(d) = rec.duration_ms {
            self.duration_sum += d as f64;
            self.duration_count += 1;
        }
    }

    fn to_json(&self) -> Value {
        let ttft_ms = (self.ttft_count > 0).then(|| self.ttft_sum / self.ttft_count as f64);
        let avg_duration_ms =
            (self.duration_count > 0).then(|| self.duration_sum / self.duration_count as f64);
        json!({
            "id": self.id,
            "name": self.name,
            "provider": self.provider,
            "host": self.host,
            "calls": self.calls,
            "gateway_requests": self.gateway_requests,
            "external_turns": self.external_turns,
            "errors": self.errors,
            "retried": self.retried,
            "canceled": self.canceled,
            "input_tokens": self.input_tokens,
            "output_tokens": self.output_tokens,
            "cache_read_tokens": self.cache_read_tokens,
            "input_reports": self.input_reports,
            "output_reports": self.output_reports,
            "cache_reports": self.cache_reports,
            "cache_paired_input": self.cache_paired_input,
            "cache_paired_read": self.cache_paired_read,
            "cost": (self.cost_reports > 0).then_some(self.cost),
            "cost_reports": self.cost_reports,
            "ttft_ms": ttft_ms,
            "avg_duration_ms": avg_duration_ms,
        })
    }
}

#[derive(Default, Serialize)]
struct LegacyUsageTotals {
    requests: u64,
    input_reports: u64,
    output_reports: u64,
    cache_reports: u64,
    input: u64,
    output: u64,
    cached: u64,
}

fn day_key(time_ms: u64) -> String {
    Local
        .timestamp_millis_opt(time_ms as i64)
        .single()
        .map(|dt| dt.format("%Y-%m-%d").to_string())
        .unwrap_or_else(|| "unknown".to_string())
}

fn period_cutoff_ms(period: &str, now_ms: u64) -> Option<u64> {
    let days: u64 = match period {
        "7d" => 7,
        "14d" => 14,
        "30d" => 30,
        "all" => return None,
        _ => 30,
    };
    let local_now = Local.timestamp_millis_opt(i64::try_from(now_ms).ok()?).single()?;
    let first_day = local_now.date_naive().checked_sub_days(chrono::Days::new(days - 1))?;
    let midnight = first_day.and_hms_opt(0, 0, 0)?;
    Local.from_local_datetime(&midnight).earliest()
        .and_then(|dt| u64::try_from(dt.timestamp_millis()).ok())
        .or_else(|| Some(now_ms.saturating_sub(days * 86_400_000)))
}

pub(crate) fn read_all_records(path: &Path) -> Result<Vec<UsageRecord>, String> {
    let file = match std::fs::File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.to_string()),
    };
    let mut out = Vec::new();
    for line in std::io::BufReader::new(file).lines() {
        let line = line.map_err(|e| e.to_string())?;
        if let Ok(entry) = serde_json::from_str::<UsageRecord>(&line) {
            out.push(entry);
        }
    }
    Ok(out)
}

pub fn legacy_usage_totals(path: &Path) -> Result<Value, String> {
    let records = read_all_records(path)?;
    let mut totals = BTreeMap::<(String, String), (String, LegacyUsageTotals)>::new();
    for entry in records {
        let id = if entry.provider_id.is_empty() {
            match entry.route.as_str() {
                "Astrism" => "direct".into(),
                "Magpie" => "magpie".into(),
                _ => entry.route.clone(),
            }
        } else {
            entry.provider_id
        };
        let (name, total) = totals.entry((id, entry.model)).or_default();
        *name = entry.route;
        total.requests += 1;
        if let Some(n) = entry.input {
            total.input_reports += 1;
            total.input += n as u64;
        }
        if let Some(n) = entry.output {
            total.output_reports += 1;
            total.output += n as u64;
        }
        if let Some(n) = entry.cached {
            total.cache_reports += 1;
            total.cached += n as u64;
        }
    }
    Ok(json!(totals
        .into_iter()
        .map(|((_id, model), (route, usage))| json!({
            "route": route,
            "model": model,
            "usage": usage
        }))
        .collect::<Vec<_>>()))
}

// Earlier gateway writers used zero as a sentinel for unknown cost. No
// provider-reported price is stored by this gateway, so keep that unknown.
fn record_cost(rec: &UsageRecord) -> Option<f64> {
    if rec.provider_id.starts_with("external:") {
        return rec.cost;
    }
    rec.cost.filter(|cost| *cost > 0.0).or_else(|| {
        let estimate = estimate_cost(&rec.model, rec.input, rec.output, rec.cached);
        (estimate > 0.0).then_some(estimate)
    })
}

pub fn usage_summary(path: &Path, period: &str) -> Result<Value, String> {
    let records = read_all_records(path)?;
    let now_ms = crate::models::now_ms();
    let normalized_period = match period {
        "7d" | "14d" | "30d" | "all" => period,
        _ => "30d",
    };
    let cutoff = period_cutoff_ms(normalized_period, now_ms);

    let mut total = AggBucket::default();
    let mut by_model: BTreeMap<(String, String), AggBucket> = BTreeMap::new();
    let mut by_provider: BTreeMap<String, AggBucket> = BTreeMap::new();
    let mut by_agent: BTreeMap<String, AggBucket> = BTreeMap::new();
    let mut by_session: BTreeMap<String, AggBucket> = BTreeMap::new();
    let mut by_day: BTreeMap<String, AggBucket> = BTreeMap::new();
    let mut recent: Vec<Value> = Vec::new();

    for rec in &records {
        let cost = record_cost(rec);
        let day = day_key(rec.time_ms);
        let day_bucket = by_day.entry(day.clone()).or_insert_with(|| AggBucket {
            id: day.clone(),
            name: day.clone(),
            host: Some(day.clone()),
            ..Default::default()
        });
        day_bucket.ingest(rec, cost);

        if let Some(min_ms) = cutoff {
            if rec.time_ms < min_ms {
                continue;
            }
        }

        total.ingest(rec, cost);

        let prov_id = if rec.provider_id.is_empty() {
            match rec.route.as_str() {
                "Astrism" => "direct".to_string(),
                "Magpie" => "magpie".to_string(),
                _ => rec.route.clone(),
            }
        } else {
            rec.provider_id.clone()
        };
        let prov_name = if rec.route.is_empty() {
            prov_id.clone()
        } else {
            rec.route.clone()
        };

        let m_bucket = by_model
            .entry((prov_id.clone(), rec.model.clone()))
            .or_insert_with(|| AggBucket {
                id: format!("{prov_id}/{}", rec.model),
                name: rec.model.clone(),
                provider: Some(prov_name.clone()),
                host: Some(prov_id.clone()),
                ..Default::default()
            });
        m_bucket.provider = Some(prov_name.clone());
        m_bucket.ingest(rec, cost);

        let p_bucket = by_provider
            .entry(prov_id.clone())
            .or_insert_with(|| AggBucket {
                id: prov_id.clone(),
                name: prov_name.clone(),
                provider: Some(prov_name.clone()),
                host: Some(prov_id.clone()),
                ..Default::default()
            });
        p_bucket.name = prov_name.clone();
        p_bucket.ingest(rec, cost);

        let agent_key = if rec.agent.trim().is_empty() {
            "astrism".to_string()
        } else {
            rec.agent.trim().to_string()
        };
        let a_bucket = by_agent
            .entry(agent_key.clone())
            .or_insert_with(|| AggBucket {
                id: agent_key.clone(),
                name: agent_key.clone(),
                ..Default::default()
            });
        a_bucket.ingest(rec, cost);

        if !rec.session.trim().is_empty() {
            let s_key = rec.session.trim().to_string();
            let s_bucket = by_session
                .entry(s_key.clone())
                .or_insert_with(|| AggBucket {
                    id: s_key.clone(),
                    name: s_key.clone(),
                    provider: Some(prov_name.clone()),
                    ..Default::default()
                });
            s_bucket.ingest(rec, cost);
        }
    }

    for rec in records.iter().rev().filter(|rec| cutoff.is_none_or(|min| rec.time_ms >= min)).take(100) {
        let cost = record_cost(rec);
        recent.push(json!({
            "time_ms": rec.time_ms,
            "route": rec.route,
            "provider_id": rec.provider_id,
            "model": rec.model,
            "agent": if rec.agent.is_empty() { "astrism" } else { rec.agent.as_str() },
            "session": rec.session,
            "status": if rec.status.is_empty() { "ok" } else { rec.status.as_str() },
            "error": rec.error,
            "retried": rec.retried,
            "ttft_ms": rec.ttft_ms,
            "duration_ms": rec.duration_ms,
            "cost": cost,
            "input": rec.input,
            "output": rec.output,
            "cached": rec.cached,
        }));
    }

    fn collect_sorted<K>(map: BTreeMap<K, AggBucket>) -> Vec<Value> {
        let mut items: Vec<AggBucket> = map.into_values().collect();
        items.sort_by_key(|b| std::cmp::Reverse(b.calls));
        items.truncate(50);
        items.into_iter().map(|b| b.to_json()).collect()
    }

    let mut series: Vec<Value> = by_day.into_values().map(|b| b.to_json()).collect();
    series.reverse();

    let ttft_ms = (total.ttft_count > 0).then(|| total.ttft_sum / total.ttft_count as f64);
    let avg_duration_ms =
        (total.duration_count > 0).then(|| total.duration_sum / total.duration_count as f64);

    Ok(json!({
        "period": normalized_period,
        "calls": total.calls,
        "gateway_requests": total.gateway_requests,
        "external_turns": total.external_turns,
        "errors": total.errors,
        "retried": total.retried,
        "canceled": total.canceled,
        "input_tokens": total.input_tokens,
        "output_tokens": total.output_tokens,
        "cache_read_tokens": total.cache_read_tokens,
        "input_reports": total.input_reports,
        "output_reports": total.output_reports,
        "cache_reports": total.cache_reports,
        "cache_paired_input": total.cache_paired_input,
        "cache_paired_read": total.cache_paired_read,
        "cost": (total.cost_reports > 0).then_some(total.cost),
        "cost_reports": total.cost_reports,
        "ttft_ms": ttft_ms,
        "avg_duration_ms": avg_duration_ms,
        "models": collect_sorted(by_model),
        "providers": collect_sorted(by_provider),
        "agents": collect_sorted(by_agent),
        "sessions": collect_sorted(by_session),
        "series": series,
        "recent": recent,
    }))
}

#[cfg(test)]
mod usage_tests {
    use super::*;

    #[test]
    fn cache_rate_pairs_only_reported_input_and_retains_unknown_agent_calls() {
        let mut totals = AggBucket::default();
        let mut record = UsageRecord {
            time_ms: 0, route: "provider".into(), provider_id: "provider".into(),
            model: "model".into(), agent: "native".into(), session: "a".into(),
            status: "ok".into(), error: None, retried: 0, ttft_ms: None,
            duration_ms: None, cost: None, input: Some(200), output: Some(50),
            cached: Some(100),
        };
        record.cost = Some(0.0);
        assert_eq!(record_cost(&record), None);
        record.model = "gpt-5".into();
        assert!(record_cost(&record).is_some_and(|cost| cost > 0.0));
        record.cost = None;
        totals.ingest(&record, None);
        record.agent = "codex".into();
        record.provider_id = "external:codex".into();
        record.input = None;
        record.output = None;
        record.cached = None;
        totals.ingest(&record, None);
        assert_eq!(totals.calls, 2);
        assert_eq!(totals.gateway_requests, 1);
        assert_eq!(totals.external_turns, 1);
        assert_eq!(totals.input_tokens + totals.output_tokens, 250);
        assert_eq!(totals.cache_paired_input, 200);
        assert_eq!(totals.cache_paired_read, 100);
        assert_eq!(totals.input_reports, 1);
        assert_eq!(totals.cache_reports, 1);
        record.input = Some(20);
        record.cached = None;
        totals.ingest(&record, None);
        assert_eq!(totals.cache_paired_input, 200);
        assert_eq!(totals.input_tokens, 220);
    }
}
