//! A managed external agent turn is not a model HTTP request: its private
//! tool/model loop may make several calls or may expose no token accounting.
use super::usage::{append_record, UsageRecord};
use crate::models::{now_ms, AppState};
use serde_json::Value;
use std::{path::PathBuf, time::Instant};

pub(crate) struct ExternalTurn {
    path: PathBuf,
    started: Instant,
    entry: Option<UsageRecord>,
}

impl ExternalTurn {
    pub(crate) fn start(state: &AppState, agent: &str, session: &str, model: Option<&str>) -> Self {
        Self {
            path: super::usage_path(state),
            started: Instant::now(),
            entry: Some(UsageRecord {
                time_ms: now_ms(),
                route: format!("External agent · {agent}"),
                provider_id: format!("external:{agent}"),
                agent: agent.to_owned(),
                session: session.to_owned(),
                model: model.unwrap_or_default().to_owned(),
                status: "canceled".into(),
                error: None,
                retried: 0,
                ttft_ms: None,
                duration_ms: None,
                cost: None,
                input: None,
                output: None,
                cached: None,
            }),
        }
    }

    /// ACP capability detection can return no applicable route; that is not a turn.
    pub(crate) fn skip(mut self) {
        self.entry.take();
    }

    pub(crate) fn finish(mut self, result: Result<&Value, &str>) {
        if let Some(entry) = self.entry.as_mut() {
            match result {
                Ok(value) => {
                    entry.status = "ok".into();
                    if let Some(model) = value["actual_model"].as_str().filter(|s| !s.is_empty()) {
                        entry.model = model.to_owned();
                    }
                    // Only fields explicitly populated from whole-turn provider
                    // usage are accepted here. UI progress snapshots are not totals.
                    let usage = &value["turn_usage"];
                    let tokens = |key: &str| usage[key].as_u64().and_then(|n| usize::try_from(n).ok());
                    entry.input = tokens("input");
                    entry.output = tokens("output");
                    entry.cached = tokens("cached");
                    entry.cost = usage["cost"].as_f64().filter(|n| n.is_finite() && *n >= 0.0);
                }
                Err(err) => {
                    entry.status = if err == crate::commands::run_control::CANCELLED { "canceled" } else { "error" }.into();
                    // Provider errors can echo request bodies or credentials.
                }
            }
        }
    }
}

impl Drop for ExternalTurn {
    fn drop(&mut self) {
        if let Some(mut entry) = self.entry.take() {
            entry.duration_ms = Some(self.started.elapsed().as_millis().try_into().unwrap_or(u64::MAX));
            if let Err(err) = append_record(&self.path, &entry) {
                eprintln!("external usage append failed: {err}");
            }
        }
    }
}

/// Claude reports uncached input separately from both cache classes.
pub(crate) fn claude_usage(usage: &Value, cost: &Value) -> Value {
    let input = usage["input_tokens"].as_u64();
    let cached = usage["cache_read_input_tokens"].as_u64();
    let created = usage["cache_creation_input_tokens"].as_u64();
    let total = input.map(|n| n.saturating_add(cached.unwrap_or(0)).saturating_add(created.unwrap_or(0)));
    serde_json::json!({"input": total, "cached": cached, "output": usage["output_tokens"], "cost": cost})
}

/// Pi/OMP JSON output includes one usage object per completed assistant
/// message, including tool-call messages. Missing fields stay unknown.
pub(crate) fn accumulate_pi_usage(total: &mut Value, usage: &Value) {
    let input = usage["input"].as_u64()
        .zip(usage["cacheRead"].as_u64())
        .zip(usage["cacheWrite"].as_u64())
        .map(|((input, read), write)| input.saturating_add(read).saturating_add(write));
    let current = serde_json::json!({
        "input": input, "cached": usage["cacheRead"], "output": usage["output"],
        "cost": usage["cost"]["total"],
    });
    if total.is_null() {
        *total = current;
    } else {
        for key in ["input", "cached", "output"] {
            total[key] = serde_json::json!(total[key].as_u64().zip(current[key].as_u64()).map(|(a,b)| a.saturating_add(b)));
        }
        total["cost"] = serde_json::json!(total["cost"].as_f64().zip(current["cost"].as_f64()).map(|(a,b)| a+b));
    }
}
