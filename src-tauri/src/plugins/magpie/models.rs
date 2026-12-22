use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MagpieWindow {
    pub name: String,
    pub label: String,
    pub remaining_pct: Option<f64>,
    pub used_pct: Option<f64>,
    pub reset_at: Option<String>,
    pub display: Option<String>,
    pub aside: bool,
    pub runs_out_at: Option<String>,
    pub raw: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MagpieQuotaItem {
    pub id: String,
    pub provider: String,
    pub display_name: String,
    pub account: String,
    pub kind: Option<String>,
    pub enabled: bool,
    pub is_snapshot: bool,
    pub plan: Option<String>,
    pub status: String,
    pub error: Option<String>,
    pub read_at: Option<String>,
    pub windows: Vec<MagpieWindow>,
    pub window_5h: Option<MagpieWindow>,
    pub window_weekly: Option<MagpieWindow>,
    pub min_remaining_pct: Option<f64>,
    pub raw: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MagpieUsageEntry {
    pub id: String,
    pub name: String,
    pub provider: Option<String>,
    pub host: Option<String>,
    pub calls: u64,
    pub errors: u64,
    pub retried: u64,
    pub canceled: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cost: f64,
    pub ttft_ms: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MagpieUsageSummary {
    pub period: String,
    pub calls: u64,
    pub errors: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cost: f64,
    pub ttft_ms: Option<f64>,
    pub models: Vec<MagpieUsageEntry>,
    pub sessions: Vec<MagpieUsageEntry>,
    pub agents: Vec<MagpieUsageEntry>,
    pub providers: Vec<MagpieUsageEntry>,
    pub series: Vec<MagpieUsageEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MagpieQuotasResponse {
    pub items: Vec<MagpieQuotaItem>,
    pub lowest_remaining_pct: Option<f64>,
    pub usage: Option<MagpieUsageSummary>,
    pub fetched_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MagpieHistoryRow {
    pub provider: String,
    pub user: String,
    pub window_name: String,
    pub left_pct: Option<f64>,
    pub at: Option<String>,
    pub resets_at: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MagpieModelItem {
    pub id: String,
    pub display_name: String,
    pub magpie_label: String,
    pub owned_by: String,
    pub context_length: Option<u64>,
    pub reasoning: bool,
    pub reasoning_levels: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MagpieHistoryResponse {
    pub items: Vec<Value>,
    pub rows: Vec<MagpieHistoryRow>,
    pub raw: Value,
}
