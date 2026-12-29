//! Mirage: long-term memory consolidation and hybrid retrieval.
//! Scans Stella conversations, Galaxia rooms, legacy memories, and
//! local Agent session transcripts to synthesize a living user profile & structured
//! memory items, taking over Stella memory and injecting per-agent memory slices.

use crate::commands::stella::write_memory_md_raw;
use crate::commands::{persist_config, transcripts, write_atomic};
use crate::models::{now_ms, AppState, StellaMemory};
use crate::plugins::{chat, decode, DeltaSink, Plugin, PluginConfig};
use chrono::{DateTime, Datelike, FixedOffset, Local, Timelike};
use futures_util::future::BoxFuture;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};

pub const PLUGIN_ID: &str = "mirage";
const EVENT_UPDATED: &str = "mirage-updated";
// Limit automatic additions without evicting existing or user-supplied memories.
const MAX_ITEMS: usize = 80;
const MAX_RUNS: usize = 20;
const STALE_PLANNED_MS: u64 = 30 * 24 * 60 * 60 * 1000;
const DEFAULT_SEARCH_LIMIT: usize = 8;
const MAX_SEARCH_LIMIT: usize = 30;
const EXTRACTION_ERROR_MAX_CHARS: usize = 200;
const SUBSET_DISCLAIMER: &str =
    "注：以上仅为自动召回子集，如需更多历史请调用 mirage_search。";
const SLEEP_CONSOLIDATION_JACCARD_THRESHOLD: f64 = 0.55;
const LEGACY_STATE_FILES: &[&str] = &[
    "rolllog_dreaming.json",
    "rolllog-dreaming.json",
    "dreaming.json",
];

static NEXT_SEQ: AtomicU64 = AtomicU64::new(0);

// Persisted scope key shared by Stella and the legacy Nexus aliases.
const STELLA_TARGET: &str = "nexus";
const HUB_TARGETS: &[(&str, &str, &str, &str)] = &[
    (STELLA_TARGET, "Stella 主控", "hub", "hub-system-prompt"),
    ("swarm", "Galaxia 协作", "hub", "swarm-context"),
];

fn builtin_targets() -> Vec<(&'static str, &'static str, &'static str, &'static str)> {
    let mut out = Vec::with_capacity(HUB_TARGETS.len() + crate::plugins::agents::ALL_SPECS.len());
    out.extend_from_slice(HUB_TARGETS);
    for spec in crate::plugins::agents::ALL_SPECS {
        let mode = if spec.supports_native_system_prompt {
            "native-system-prompt"
        } else {
            "prompt-context-prefix"
        };
        out.push((spec.agent_key, spec.full_name, "agent", mode));
    }
    out
}

fn is_builtin_target(key: &str) -> bool {
    HUB_TARGETS.iter().any(|(k, _, _, _)| *k == key)
        || crate::plugins::agents::ALL_SPECS
            .iter()
            .any(|s| s.agent_key == key)
}

fn next_id(prefix: &str) -> String {
    let seq = NEXT_SEQ.fetch_add(1, Ordering::Relaxed);
    format!("{prefix}-{}-{seq}", now_ms())
}

static DREAM_SCHEDULE_WAKE: std::sync::LazyLock<tokio::sync::Notify> =
    std::sync::LazyLock::new(tokio::sync::Notify::new);

fn default_apply_agents() -> BTreeMap<String, bool> {
    builtin_targets()
        .into_iter()
        .map(|(key, _, _, _)| (key.to_string(), key == STELLA_TARGET))
        .collect()
}

fn default_source_agents() -> BTreeMap<String, bool> {
    builtin_targets()
        .into_iter()
        .map(|(key, _, _, _)| (key.to_string(), true))
        .collect()
}

fn default_true() -> bool {
    true
}

fn default_auto_dream_minutes() -> u64 {
    30
}

fn default_max_prompt_chars() -> usize {
    2000
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Config {
    #[serde(default = "default_true")]
    pub takeover_nexus: bool,
    #[serde(default = "default_true")]
    // Legacy setting key. Only the optional handoff brief is gated by this flag.
    pub unified_memory: bool,
    #[serde(default = "default_auto_dream_minutes")]
    pub auto_dream_minutes: u64,
    #[serde(default)]
    pub synthesis_model: String,
    pub synthesis_provider: String,
    pub synthesis_cli_path: String,
    pub synthesis_cli_model: String,
    #[serde(default = "default_true")]
    pub scan_agent_logs: bool,
    #[serde(default = "default_max_prompt_chars")]
    pub max_prompt_chars: usize,
    #[serde(default)]
    pub default_for_custom: bool,
    #[serde(default = "default_apply_agents")]
    pub apply_agents: BTreeMap<String, bool>,
    #[serde(default = "default_source_agents")]
    pub source_agents: BTreeMap<String, bool>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            takeover_nexus: true,
            unified_memory: true,
            auto_dream_minutes: 30,
            synthesis_model: String::new(),
            synthesis_provider: super::cli_synthesis::DEFAULT_PROVIDER.into(),
            synthesis_cli_path: String::new(),
            synthesis_cli_model: String::new(),
            scan_agent_logs: true,
            max_prompt_chars: 2000,
            default_for_custom: false,
            apply_agents: default_apply_agents(),
            source_agents: default_source_agents(),
        }
    }
}

fn default_scope() -> String {
    "global".to_string()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct MirageMemoryItem {
    pub id: String,
    pub category: String,
    pub content: String,
    pub temporal_state: String,
    #[serde(default = "default_scope")]
    pub scope: String,
    pub pinned: bool,
    pub confidence: u8,
    pub sources: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub legacy_id: Option<String>,
    /// Source message/event timestamp anchor (distinct from saved-at created_at_ms/updated_at_ms).
    #[serde(default, alias = "sentAt", skip_serializing_if = "Option::is_none")]
    pub sent_at: Option<String>,
    /// Source message/event time zone (e.g. "+08:00" or IANA name).
    #[serde(default, alias = "timeZone", skip_serializing_if = "Option::is_none")]
    pub time_zone: Option<String>,
    /// Provenance: when archived by sleep consolidation, ID of the surviving target item.
    #[serde(default, alias = "mergedInto", skip_serializing_if = "Option::is_none")]
    pub merged_into: Option<String>,
    /// Provenance: on a surviving consolidated item, IDs of source items absorbed into it.
    #[serde(default, alias = "mergedFrom", skip_serializing_if = "Vec::is_empty")]
    pub merged_from: Vec<String>,
    /// Provenance: earliest source event time anchor across target and absorbed items.
    #[serde(
        default,
        alias = "earliestSentAt",
        skip_serializing_if = "Option::is_none"
    )]
    pub earliest_sent_at: Option<String>,
    /// Provenance: latest source event time anchor across target and absorbed items.
    #[serde(
        default,
        alias = "latestSentAt",
        skip_serializing_if = "Option::is_none"
    )]
    pub latest_sent_at: Option<String>,
    pub created_at_ms: u64,
    pub updated_at_ms: u64,
}

impl MirageMemoryItem {
    pub fn is_merged(&self) -> bool {
        self.merged_into
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty())
    }

    pub fn is_active_unmerged(&self) -> bool {
        self.temporal_state != "expired" && !self.is_merged()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ConsolidationCluster {
    pub target_id: String,
    pub target_content: String,
    pub target_pinned: bool,
    pub category: String,
    pub scope: String,
    pub merged_source_ids: Vec<String>,
    pub merged_source_contents: Vec<String>,
    pub proposed_content: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub earliest_sent_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latest_sent_at: Option<String>,
    pub rationale: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ConsolidationPlan {
    pub dry_run: bool,
    pub generated_at_ms: u64,
    pub total_active_before: usize,
    pub total_active_after: usize,
    pub total_merged_sources: usize,
    pub clusters: Vec<ConsolidationCluster>,
    pub kept_ids: Vec<String>,
    pub summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ZeroLossReport {
    pub verified: bool,
    pub checked_active_before: usize,
    pub still_active_count: usize,
    pub archived_with_provenance_count: usize,
    pub pinned_preserved_count: usize,
    pub issues: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SleepConsolidationResult {
    pub applied: bool,
    pub plan: ConsolidationPlan,
    pub verification: ZeroLossReport,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct AgentSignalSnapshot {
    pub agent: String,
    pub session_count: usize,
    pub latest_title: String,
    pub latest_cwd: String,
    pub latest_at_ms: u64,
    pub excerpt: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct MirageRunRecord {
    pub id: String,
    pub started_at_ms: u64,
    pub finished_at_ms: u64,
    pub mode: String,
    pub model: String,
    pub scanned_nexus_msgs: usize,
    pub scanned_swarm_msgs: usize,
    pub scanned_rollout_sessions: usize,
    pub added: usize,
    pub updated: usize,
    pub expired: usize,
    pub conflicts_resolved: usize,
    pub note: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct MirageExtractionHealth {
    pub model: String,
    pub fallback_model: String,
    pub last_error: String,
    pub consecutive_failures: u32,
    pub last_failed_at_ms: u64,
    pub last_succeeded_at_ms: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct MirageState {
    pub summary_md: String,
    pub manual_summary: bool,
    pub reset_at_ms: u64,
    pub deleted_legacy_ids: std::collections::BTreeSet<String>,
    pub deleted_content: std::collections::BTreeSet<String>,
    pub cross_agent_brief: String,
    pub agent_signals: Vec<AgentSignalSnapshot>,
    pub items: Vec<MirageMemoryItem>,
    pub runs: Vec<MirageRunRecord>,
    pub last_dream_at_ms: u64,
    pub last_source_watermark_ms: u64,
    pub takeover_migrated: bool,
    pub extraction_health: MirageExtractionHealth,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MirageSearchHit {
    pub item: MirageMemoryItem,
    pub score: f64,
    pub matched_terms: Vec<String>,
}

pub(super) const PLUGIN: Plugin = Plugin {
    id: PLUGIN_ID,
    commands: &[
        "state",
        "search",
        "dreamNow",
        "sleepConsolidate",
        "saveSummary",
        "upsertItem",
        "deleteItem",
        "togglePin",
        "setAgentPolicies",
        "setTuning",
        "previewPrompt",
        "importLegacy",
        "reset",
    ],
    menu: &[],
    settings,
    configure,
    invoke,
    background,
};

fn bool_str(v: bool) -> &'static str {
    if v {
        "true"
    } else {
        "false"
    }
}

fn parse_bool_value(val: &Value, field: &str) -> Result<bool, String> {
    if let Some(b) = val.as_bool() {
        return Ok(b);
    }
    if let Some(s) = val.as_str() {
        match s.trim().to_ascii_lowercase().as_str() {
            "true" | "1" | "yes" | "on" => return Ok(true),
            "false" | "0" | "no" | "off" => return Ok(false),
            _ => {}
        }
    }
    Err(format!("设置项 {field} 应为 true 或 false"))
}

fn settings(cfg: &PluginConfig) -> Value {
    let c = &cfg.mirage;
    json!({
        "takeover_nexus": bool_str(c.takeover_nexus),
        "unified_memory": bool_str(c.unified_memory),
        "auto_dream_minutes": c.auto_dream_minutes,
        "synthesis_model": c.synthesis_model,
        "synthesis_provider": c.synthesis_provider,
        "synthesis_cli_path": c.synthesis_cli_path,
        "synthesis_cli_model": c.synthesis_cli_model,
        "scan_agent_logs": bool_str(c.scan_agent_logs),
        "max_prompt_chars": c.max_prompt_chars,
        "default_for_custom": bool_str(c.default_for_custom),
    })
}

fn configure(cfg: &mut PluginConfig, patch: Value) -> Result<(), String> {
    let obj = patch
        .as_object()
        .ok_or_else(|| "Mirage 设置格式不正确".to_string())?;
    let mut next = cfg.mirage.clone();
    for (key, value) in obj {
        match key.as_str() {
            "takeover_nexus" => next.takeover_nexus = parse_bool_value(value, key)?,
            "unified_memory" => next.unified_memory = parse_bool_value(value, key)?,
            "scan_agent_logs" => next.scan_agent_logs = parse_bool_value(value, key)?,
            "default_for_custom" => next.default_for_custom = parse_bool_value(value, key)?,
            "auto_dream_minutes" => {
                let n = value
                    .as_u64()
                    .ok_or_else(|| "自动做梦间隔应为 0 至 1440 的整数".to_string())?;
                if n > 1440 {
                    return Err("自动做梦间隔不能超过 1440 分钟".to_string());
                }
                next.auto_dream_minutes = n;
                DREAM_SCHEDULE_WAKE.notify_one();
            }
            "max_prompt_chars" => {
                let n = value
                    .as_u64()
                    .ok_or_else(|| "注入字符预算应为整数".to_string())?
                    as usize;
                if !(400..=16000).contains(&n) {
                    return Err("注入字符预算应在 400 至 16000 之间".to_string());
                }
                next.max_prompt_chars = n;
            }
            "synthesis_provider" => next.synthesis_provider = super::cli_synthesis::normalize_provider(value)?,
            "synthesis_cli_path" => next.synthesis_cli_path = super::cli_synthesis::parse_text(value, 4096)?,
            "synthesis_cli_model" => next.synthesis_cli_model = super::cli_synthesis::parse_text(value, 200)?,
            "synthesis_model" => {
                let s = value
                    .as_str()
                    .ok_or_else(|| "合成模型应为字符串".to_string())?;
                if s.len() > 200 {
                    return Err("合成模型名称过长".to_string());
                }
                next.synthesis_model = s.trim().to_string();
            }
            "apply_agents" => {
                let map = value
                    .as_object()
                    .ok_or_else(|| "apply_agents 应为键值映射对象".to_string())?;
                for (k, v) in map {
                    let canon = canonical_target_key(k);
                    if canon.is_empty() {
                        continue;
                    }
                    next.apply_agents.insert(canon, parse_bool_value(v, k)?);
                }
            }
            "source_agents" => {
                let map = value
                    .as_object()
                    .ok_or_else(|| "source_agents 应为键值映射对象".to_string())?;
                for (k, v) in map {
                    let canon = canonical_target_key(k);
                    if canon.is_empty() {
                        continue;
                    }
                    next.source_agents.insert(canon, parse_bool_value(v, k)?);
                }
            }
            _ => return Err(format!("Mirage 不支持设置项 {key}")),
        }
    }
    cfg.mirage = next;
    Ok(())
}

pub(crate) fn canonical_target_key(raw: &str) -> String {
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.is_empty() {
        return String::new();
    }
    match trimmed.as_str() {
        STELLA_TARGET | "stella" | "orchestrator" | "hub" => return STELLA_TARGET.to_string(),
        "swarm" | "galaxia" | "hive" => return "swarm".to_string(),
        _ => {}
    }
    if let Some(canon) = crate::plugins::agents::canonical_key(&trimmed) {
        return canon.to_string();
    }
    trimmed
        .strip_prefix("custom:")
        .unwrap_or(&trimmed)
        .trim()
        .to_string()
}

pub(crate) fn supports_native_system_prompt(agent: &str) -> bool {
    let key = canonical_target_key(agent);
    crate::plugins::agents::spec_for(&key).is_some_and(|s| s.supports_native_system_prompt)
}

pub(crate) fn is_taking_over_stella(cfg: &PluginConfig) -> bool {
    !cfg.is_plugin_disabled(PLUGIN_ID) && cfg.mirage.takeover_nexus
}

pub fn takeover_enabled(cfg: &PluginConfig) -> bool {
    is_taking_over_stella(cfg)
}

pub(crate) fn is_enabled_for_target(cfg: &PluginConfig, target: &str) -> bool {
    if cfg.is_plugin_disabled(PLUGIN_ID) {
        return false;
    }
    let key = canonical_target_key(target);
    if key.is_empty() {
        return false;
    }
    if let Some(&enabled) = cfg.mirage.apply_agents.get(&key) {
        return enabled;
    }
    if key == STELLA_TARGET {
        true
    } else if is_builtin_target(&key) {
        false
    } else {
        cfg.mirage.default_for_custom
    }
}

pub(crate) fn is_source_enabled_for_target(cfg: &PluginConfig, target: &str) -> bool {
    let key = canonical_target_key(target);
    if key.is_empty() {
        return false;
    }
    if let Some(&enabled) = cfg.mirage.source_agents.get(&key) {
        return enabled;
    }
    true
}

fn local_time_zone_offset() -> String {
    Local::now().offset().to_string()
}

fn normalize_optional_field(raw: Option<&str>) -> Option<String> {
    raw.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn parse_fixed_offset(raw: &str) -> Option<FixedOffset> {
    let trimmed = raw.trim();
    if trimmed.eq_ignore_ascii_case("z") || trimmed.eq_ignore_ascii_case("utc") {
        return FixedOffset::east_opt(0);
    }
    let bytes = trimmed.as_bytes();
    if bytes.len() == 6 && (bytes[0] == b'+' || bytes[0] == b'-') && bytes[3] == b':' {
        let sign = if bytes[0] == b'-' { -1 } else { 1 };
        let hours: i32 = std::str::from_utf8(&bytes[1..3]).ok()?.parse().ok()?;
        let mins: i32 = std::str::from_utf8(&bytes[4..6]).ok()?.parse().ok()?;
        if hours <= 23 && mins <= 59 {
            return FixedOffset::east_opt(sign * (hours * 3600 + mins * 60));
        }
    }
    None
}

fn format_ts_with_tz(ts_ms: u64, tz: Option<&str>) -> Option<String> {
    if ts_ms == 0 {
        return None;
    }
    let dt = DateTime::from_timestamp_millis(ts_ms as i64)?;
    let offset = tz
        .and_then(parse_fixed_offset)
        .unwrap_or_else(|| *Local::now().offset());
    let local = dt.with_timezone(&offset);
    Some(format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}{}",
        local.year(),
        local.month(),
        local.day(),
        local.hour(),
        local.minute(),
        local.second(),
        offset
    ))
}

fn parse_sent_at_ms(raw: &str) -> Option<u64> {
    let trimmed = raw.trim();
    if let Ok(dt) = DateTime::parse_from_rfc3339(trimmed) {
        return u64::try_from(dt.timestamp_millis()).ok();
    }
    None
}

fn compare_time_anchor(a: &str, b: &str) -> std::cmp::Ordering {
    match (parse_sent_at_ms(a), parse_sent_at_ms(b)) {
        (Some(ta), Some(tb)) => ta.cmp(&tb).then_with(|| a.cmp(b)),
        _ => a.cmp(b),
    }
}

fn sent_at_bounds<'a>(items: impl IntoIterator<Item = &'a MirageMemoryItem>) -> (Option<String>, Option<String>) {
    let mut earliest: Option<String> = None;
    let mut latest: Option<String> = None;
    for item in items {
        for cand in [
            item.sent_at.as_deref(),
            item.earliest_sent_at.as_deref(),
            item.latest_sent_at.as_deref(),
        ]
        .into_iter()
        .flatten()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        {
            if earliest
                .as_deref()
                .is_none_or(|cur| compare_time_anchor(cand, cur).is_lt())
            {
                earliest = Some(cand.to_string());
            }
            if latest
                .as_deref()
                .is_none_or(|cur| compare_time_anchor(cand, cur).is_gt())
            {
                latest = Some(cand.to_string());
            }
        }
    }
    (earliest, latest)
}

fn format_prompt_time_hint(item: &MirageMemoryItem) -> String {
    let mut parts = Vec::new();
    if let Some(sent_at) = item.sent_at.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let tz = item
            .time_zone
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let sent_display = match tz {
            Some(tz_str) if !sent_at.ends_with(tz_str) => format!("{sent_at} {tz_str}"),
            _ => sent_at.to_string(),
        };
        parts.push(format!("事件:{sent_display}"));
    }
    if item.created_at_ms > 0 {
        if let Some(saved) = format_ts_with_tz(item.created_at_ms, item.time_zone.as_deref()) {
            let short = saved.get(..10).unwrap_or(saved.as_str());
            parts.push(format!("保存:{short}"));
        }
    }
    if parts.is_empty() {
        String::new()
    } else {
        format!("({}) ", parts.join("; "))
    }
}

fn normalize_scope(raw: &str) -> String {
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.is_empty() || matches!(trimmed.as_str(), "global" | "unified" | "all" | "统一") {
        "global".to_string()
    } else {
        canonical_target_key(&trimmed)
    }
}

const CONTEXT_START: &str = "<astrism_context source=\"turn\">\n";
const CONTEXT_END: &str = "\n</astrism_context>";

pub(crate) fn strip_injected_memory_blocks(text: &str) -> String {
    let mut rest = text.trim_start();
    if let Some(body) = rest.strip_prefix(CONTEXT_START) {
        if let Some((_, prompt)) = body.split_once(CONTEXT_END) {
            return prompt.trim().to_owned();
        }
        return text.to_owned();
    }
    // Older clients emitted consecutive tagged prefixes without an envelope.
    // Never scan inside the user's request or discard an unterminated example.
    for (open, close) in [
        ("<lumen_state cwd=\"", "</lumen_state>"),
        ("<rolllog_dreaming_memory target=\"", "</rolllog_dreaming_memory>"),
        ("<mirage_memory target=\"", "</mirage_memory>"),
    ] {
        if let Some(body) = rest.strip_prefix(open) {
            if let Some((_, tail)) = body.split_once(close) {
                if tail.is_empty() || tail.starts_with('\n') || tail.starts_with("\r\n")
                    || tail.starts_with("<mirage_memory target=\"")
                {
                    rest = tail.trim_start();
                }
            }
        }
    }
    rest.trim_end().to_owned()
}

fn normalize_category(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "profile" | "画像" | "用户画像" => "profile",
        "preference" | "偏好" | "习惯" | "风格" => "preference",
        "constraint" | "约束" | "规则" | "禁忌" => "constraint",
        "project" | "项目" | "架构" | "任务" => "project",
        "timeline" | "时间线" | "进展" | "计划" | "日程" => "timeline",
        _ => "fact",
    }
    .to_string()
}

fn normalize_temporal(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "planned" | "计划" | "计划中" => "planned",
        "completed" | "done" | "已完成" => "completed",
        "expired" | "stale" | "已过期" => "expired",
        _ => "active",
    }
    .to_string()
}

fn category_rank(cat: &str) -> u8 {
    match cat {
        "constraint" => 0,
        "preference" => 1,
        "project" => 2,
        "profile" => 3,
        "timeline" => 4,
        _ => 5,
    }
}

fn category_label(cat: &str) -> &'static str {
    match cat {
        "profile" => "画像",
        "preference" => "偏好",
        "constraint" => "约束",
        "project" => "项目",
        "timeline" => "时间线",
        _ => "事实",
    }
}

fn tokenize_mixed(text: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut ascii = String::new();
    let mut previous_cjk = None;
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() {
            ascii.push(ch.to_ascii_lowercase());
            previous_cjk = None;
            continue;
        }
        if !ascii.is_empty() {
            tokens.push(std::mem::take(&mut ascii));
        }
        if matches!(
            ch,
            '\u{3041}'..='\u{309f}' | '\u{30a1}'..='\u{30fa}' | '\u{30fc}'..='\u{30ff}'
                | '\u{31f0}'..='\u{31ff}'
                | '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}'
                | '\u{f900}'..='\u{faff}' | '\u{ff66}'..='\u{ff9f}'
                | '\u{1b000}'..='\u{1b16f}'
                | '\u{20000}'..='\u{2ee5f}' | '\u{2f800}'..='\u{2fa1f}'
                | '\u{30000}'..='\u{3347f}'
        ) {
            if let Some(previous) = previous_cjk {
                tokens.push([previous, ch].into_iter().collect());
            }
            tokens.push(ch.to_string());
            previous_cjk = Some(ch);
        } else {
            previous_cjk = None;
        }
    }
    if !ascii.is_empty() {
        tokens.push(ascii);
    }
    tokens
}

#[derive(Default)]
struct SearchField {
    length: usize,
    frequencies: BTreeMap<String, usize>,
}

impl SearchField {
    fn new(text: &str) -> Self {
        let mut field = Self::default();
        for token in tokenize_mixed(text) {
            // CJK bigrams overlap their unigrams. Count each position once for length normalization.
            if token.is_ascii() || token.chars().count() == 1 {
                field.length += 1;
            }
            *field.frequencies.entry(token).or_default() += 1;
        }
        field
    }
}

fn search_boost(item: &MirageMemoryItem, now: u64) -> f64 {
    let pinned = if item.pinned { 0.35 } else { 0.0 };
    let confidence = f64::from(item.confidence.min(100)) / 100.0 * 0.2;
    let item_ts = item.updated_at_ms.max(item.created_at_ms);
    let age_days = now.saturating_sub(item_ts) as f64 / 86_400_000.0;
    pinned + confidence + 0.25 / (1.0 + age_days / 30.0)
}

fn search_memories<'a>(
    items: impl Iterator<Item = &'a MirageMemoryItem>,
    query: &str,
    limit: usize,
) -> Vec<MirageSearchHit> {
    const WEIGHTS: [f64; 4] = [1.0, 0.6, 0.4, 0.25];
    const K1: f64 = 1.2;
    const B: f64 = 0.75;

    let limit = if limit == 0 {
        DEFAULT_SEARCH_LIMIT
    } else {
        limit.min(MAX_SEARCH_LIMIT)
    };
    let now = now_ms();
    let mut ranked = Vec::new();
    if query.trim().is_empty() {
        ranked.extend(items.map(|item| (item, search_boost(item, now), Vec::new())));
    } else {
        let terms: std::collections::BTreeSet<_> = tokenize_mixed(query).into_iter().collect();
        if terms.is_empty() {
            return Vec::new();
        }
        let documents: Vec<_> = items
            .map(|item| {
                let category = normalize_category(&item.category);
                let fields = [
                    SearchField::new(&item.content),
                    SearchField::new(&format!("{category} {}", category_label(&category))),
                    SearchField::new(&normalize_scope(&item.scope)),
                    SearchField::new(&item.sources.join(" ")),
                ];
                (item, fields)
            })
            .collect();
        if documents.is_empty() {
            return Vec::new();
        }
        let n = documents.len() as f64;
        let average_lengths: [f64; 4] = std::array::from_fn(|i| {
            documents
                .iter()
                .map(|(_, fields)| fields[i].length)
                .sum::<usize>() as f64
                / n
        });
        let idfs: Vec<_> = terms
            .into_iter()
            .filter_map(|term| {
                let df = documents
                    .iter()
                    .filter(|(_, fields)| {
                        fields
                            .iter()
                            .any(|field| field.frequencies.contains_key(&term))
                    })
                    .count() as f64;
                (df > 0.0).then(|| {
                    let idf = ((n - df + 0.5) / (df + 0.5) + 1.0).ln().max(0.0);
                    (term, idf)
                })
            })
            .collect();

        for (item, fields) in documents {
            let length_norms: [f64; 4] = std::array::from_fn(|i| {
                // A field with mean length zero has no matches.
                let relative_length = if average_lengths[i] > 0.0 {
                    fields[i].length as f64 / average_lengths[i]
                } else {
                    0.0
                };
                K1 * (1.0 - B + B * relative_length)
            });
            let mut bm25_score = 0.0;
            let mut matched_terms = Vec::new();
            for (term, idf) in &idfs {
                let mut term_score = 0.0;
                for (i, field) in fields.iter().enumerate() {
                    if let Some(&frequency) = field.frequencies.get(term) {
                        let tf = frequency as f64;
                        term_score += WEIGHTS[i] * tf * (K1 + 1.0) / (tf + length_norms[i]);
                    }
                }
                if term_score > 0.0 {
                    bm25_score += idf * term_score;
                    matched_terms.push(term.clone());
                }
            }
            if bm25_score > 0.0 {
                ranked.push((item, bm25_score + search_boost(item, now), matched_terms));
            }
        }
    }

    ranked.sort_by(|(a, score_a, _), (b, score_b, _)| {
        score_b
            .total_cmp(score_a)
            .then_with(|| b.pinned.cmp(&a.pinned))
            .then_with(|| b.created_at_ms.cmp(&a.created_at_ms))
    });
    ranked
        .into_iter()
        .take(limit)
        .map(|(item, score, matched_terms)| MirageSearchHit {
            item: item.clone(),
            score: (score * 10_000.0).round() / 10_000.0,
            matched_terms,
        })
        .collect()
}

fn specific_filter(filter: Option<&str>) -> Option<&str> {
    filter
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("all"))
}

/// Browse or search using exact scopes. The "scoped" filter selects all non-global entries.
pub fn search_items_filtered(
    state: &MirageState,
    query: &str,
    scope: Option<&str>,
    category: Option<&str>,
    temporal_state: Option<&str>,
    pinned_only: bool,
    limit: usize,
) -> Vec<MirageSearchHit> {
    let scope = specific_filter(scope).map(normalize_scope);
    let category = specific_filter(category).map(normalize_category);
    let temporal = specific_filter(temporal_state).map(normalize_temporal);
    let items = state.items.iter().filter(|item| {
        (!pinned_only || item.pinned)
            && !item.is_merged()
            && scope.as_deref().is_none_or(|scope| {
                let item_scope = normalize_scope(&item.scope);
                if scope == "scoped" {
                    item_scope != "global"
                } else {
                    item_scope == scope
                }
            })
            && category
                .as_deref()
                .is_none_or(|category| item.category == category)
            && temporal
                .as_deref()
                .is_none_or(|temporal| item.temporal_state == temporal)
            && (temporal_state.is_some() || item.temporal_state != "expired")
    });
    search_memories(items, query, limit)
}

pub fn search_items(
    state: &MirageState,
    query: &str,
    scope: Option<&str>,
    category: Option<&str>,
    temporal_state: Option<&str>,
    limit: usize,
) -> Vec<MirageSearchHit> {
    search_items_filtered(state, query, scope, category, temporal_state, false, limit)
}

pub fn search_from_disk(
    config_path: &Path,
    query: &str,
    scope: Option<&str>,
    category: Option<&str>,
    limit: usize,
) -> Vec<MirageSearchHit> {
    let state = load_persisted_state(&resolve_mirage_path(config_path), &[]);
    search_items(&state, query, scope, category, None, limit)
}

fn normalized_key(text: &str) -> String {
    text.trim()
        .to_ascii_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let mut chars = text.chars();
    let collected: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        let mut shortened = collected;
        shortened.pop();
        shortened.push('…');
        shortened
    } else {
        collected
    }
}

pub fn prompt_for_target(cfg: &PluginConfig, state: &MirageState, target: &str) -> Option<String> {
    render_memory_block(cfg, state, target)
}

fn prompt_items<'a>(
    state: &'a MirageState,
    target_key: &'a str,
) -> impl Iterator<Item = &'a MirageMemoryItem> + 'a {
    state.items.iter().filter(move |item| {
        let scope = normalize_scope(&item.scope);
        item.is_active_unmerged()
            && !item.content.trim().is_empty()
            && (scope == "global" || scope == target_key)
    })
}

/// A small stable memory brief and one-line index for Stella. Use in-memory
/// state, without BM25, cross-agent transcript loading, or full item content.
pub(crate) fn stella_context_index(cfg:&PluginConfig,state:&MirageState) -> String {
    if !is_enabled_for_target(cfg, STELLA_TARGET) { return String::new(); }
    let mut budget = cfg.mirage.max_prompt_chars.min(1600);
    let mut lines = Vec::new();
    let summary = strip_injected_memory_blocks(&state.summary_md).split_whitespace().collect::<Vec<_>>().join(" ");
    if !summary.is_empty() && budget > 20 {
        let line = format!("稳定记忆摘要：{}",truncate_chars(&summary,budget.saturating_sub(10).min(650)));
        budget = budget.saturating_sub(line.chars().count()+1);
        lines.push(line);
    }
    let mut items: Vec<_> = prompt_items(state, STELLA_TARGET).collect();
    items.sort_by(|a,b|b.pinned.cmp(&a.pinned).then_with(||b.updated_at_ms.cmp(&a.updated_at_ms)));
    for item in items.into_iter().take(10) {
        let content = strip_injected_memory_blocks(&item.content).split_whitespace().collect::<Vec<_>>().join(" ");
        if content.is_empty() { continue; }
        let line = format!("[{}{}] {}",if item.pinned {"置顶 · "} else {""},category_label(&item.category),
            truncate_chars(&content,if item.pinned {120} else {60}));
        let n = line.chars().count()+1;
        if n > budget { break; }
        budget-=n;
        lines.push(line);
    }
    lines.join("\n")
}

/// Apply the trusted recipient's visibility before ranking, so private items
/// cannot affect relevance or crowd out visible hits. Filters only narrow it.
pub(crate) fn recall_for_target(
    state: &MirageState,
    target: &str,
    query: &str,
    scope: Option<&str>,
    category: Option<&str>,
    limit: usize,
) -> Vec<MirageSearchHit> {
    let target = canonical_target_key(target);
    if target.is_empty() || query.trim().is_empty() {
        return Vec::new();
    }
    let scope = specific_filter(scope).map(normalize_scope);
    let category = specific_filter(category).map(normalize_category);
    let visible = prompt_items(state, &target).filter(|item| {
        scope.as_deref().is_none_or(|s| normalize_scope(&item.scope) == s)
            && category.as_deref().is_none_or(|c| item.category == c)
    });
    search_memories(visible, query, limit)
}

pub(crate) fn stella_recall(state: &MirageState, query: &str, limit: usize) -> Vec<MirageSearchHit> {
    recall_for_target(state, STELLA_TARGET, query, None, None, limit.clamp(1, 3))
}

/// Render relevant and pinned memories for a target directly from in-memory Mirage state.
pub fn build_query_aware_prompt(
    cfg: &PluginConfig,
    state: &MirageState,
    target: &str,
    query: Option<&str>,
    cwd: Option<&str>,
) -> Option<String> {
    if !is_enabled_for_target(cfg, target) {
        return None;
    }
    let Some(query) = query.map(str::trim).filter(|q| !q.is_empty()) else {
        return render_memory_block(cfg, state, target);
    };

    let key = canonical_target_key(target);
    let basename = cwd.and_then(|path| {
        let name = path
            .trim()
            .trim_end_matches(['/', '\\'])
            .rsplit(['/', '\\'])
            .next()?;
        (!matches!(name, "" | "." | "..") && !name.ends_with(':')).then_some(name)
    });
    let query = match basename {
        Some(basename) => format!("{query} {basename}"),
        None => query.to_string(),
    };
    let hits = search_memories(prompt_items(state, &key), &query, DEFAULT_SEARCH_LIMIT);
    let mut pinned: Vec<_> = prompt_items(state, &key)
        .filter(|item| item.pinned)
        .collect();
    pinned.sort_by(|a, b| b.created_at_ms.cmp(&a.created_at_ms));
    let mut seen = HashSet::new();
    let items = hits
        .iter()
        .map(|hit| (&hit.item, true))
        .chain(pinned.into_iter().map(|item| (item, false)))
        .filter(|(item, _)| seen.insert(item.id.as_str()))
        .collect();
    render_prompt(cfg, state, &key, items, true)
}

pub(crate) fn render_memory_block(
    cfg: &PluginConfig,
    mirage: &MirageState,
    target: &str,
) -> Option<String> {
    if !is_enabled_for_target(cfg, target) {
        return None;
    }
    let key = canonical_target_key(target);
    let mut active_items: Vec<_> = prompt_items(mirage, &key).collect();
    active_items.sort_by(|a, b| {
        b.pinned
            .cmp(&a.pinned)
            .then_with(|| category_rank(&a.category).cmp(&category_rank(&b.category)))
            .then_with(|| b.created_at_ms.cmp(&a.created_at_ms))
    });
    render_prompt(
        cfg,
        mirage,
        &key,
        active_items.into_iter().map(|item| (item, false)).collect(),
        false,
    )
}

fn render_prompt(
    cfg: &PluginConfig,
    mirage: &MirageState,
    key: &str,
    mut active_items: Vec<(&MirageMemoryItem, bool)>,
    query_aware: bool,
) -> Option<String> {
    let summary = strip_injected_memory_blocks(&mirage.summary_md);
    let cross_brief = if cfg.mirage.unified_memory {
        strip_injected_memory_blocks(&mirage.cross_agent_brief)
    } else {
        String::new()
    };
    let budget = cfg.mirage.max_prompt_chars.min(16000);
    let key = key
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;");
    let open = format!(
        "<mirage_memory target=\"{key}\" mode=\"unified\">\n这是由 Mirage 合成的用户长期记忆上下文（跨 Agent 统一记忆），仅作背景参考，不要主动复述或提及此标记，除非与当前请求直接相关。\n",
    );
    let close = format!("\n\n{SUBSET_DISCLAIMER}\n</mirage_memory>");
    let overhead = open.chars().count() + close.chars().count();
    let mut remaining = budget.saturating_sub(overhead);

    let mut body = String::new();
    if !summary.is_empty() && remaining > 40 {
        let header = "\n## 活体记忆摘要\n";
        let sum_budget = if active_items.is_empty() && cross_brief.is_empty() {
            remaining.saturating_sub(header.chars().count())
        } else {
            ((remaining * 45) / 100).saturating_sub(header.chars().count())
        };
        if sum_budget > 20 {
            let sliced = truncate_chars(&summary, sum_budget);
            body.push_str(header);
            body.push_str(&sliced);
            remaining = remaining.saturating_sub(header.chars().count() + sliced.chars().count());
        }
    }

    if !cross_brief.is_empty() && remaining > 40 {
        let header = "\n\n## 跨 Agent 近期交接上下文\n";
        let brief_budget = if active_items.is_empty() {
            remaining.saturating_sub(header.chars().count())
        } else {
            ((remaining * 40) / 100).saturating_sub(header.chars().count())
        };
        if brief_budget > 20 {
            let sliced = truncate_chars(&cross_brief, brief_budget);
            body.push_str(header);
            body.push_str(&sliced);
            remaining = remaining.saturating_sub(header.chars().count() + sliced.chars().count());
        }
    }

    if !active_items.is_empty() && remaining > 30 {
        let header = "\n\n## 核心记忆条目\n";
        if remaining > header.chars().count() + 16 {
            let mut lines = String::new();
            remaining = remaining.saturating_sub(header.chars().count());
            if query_aware {
                let slots = (remaining / 48).max(1);
                if active_items.len() > slots {
                    // Reserve a line for a pinned memory if none made the cut.
                    if slots > 1 && !active_items[..slots].iter().any(|(item, _)| item.pinned) {
                        if let Some(&pinned) =
                            active_items[slots..].iter().find(|(item, _)| item.pinned)
                        {
                            active_items[slots - 1] = pinned;
                        }
                    }
                    active_items.truncate(slots);
                }
            }
            let item_count = active_items.len();
            for (index, (item, relevant)) in active_items.into_iter().enumerate() {
                let content = strip_injected_memory_blocks(&item.content);
                if content.is_empty() {
                    continue;
                }
                let relevance_tag = if relevant { "[相关]" } else { "" };
                let pin_prefix = if item.pinned { "[置顶]" } else { "" };
                let scope_tag = if normalize_scope(&item.scope) == "global" {
                    "[统一]"
                } else {
                    "[专属]"
                };
                let time_hint = format_prompt_time_hint(item);
                let line = format!(
                    "- {relevance_tag}{pin_prefix}{scope_tag}[{}/{}] {time_hint}{}",
                    item.category,
                    item.temporal_state,
                    content.replace('\n', " ")
                );
                if remaining <= 24 {
                    break;
                }
                let line_budget = if query_aware {
                    remaining / (item_count - index)
                } else {
                    remaining
                };
                if line_budget <= 1 {
                    break;
                }
                let line = truncate_chars(&line, line_budget - 1);
                remaining -= line.chars().count() + 1;
                lines.push_str(&line);
                lines.push('\n');
            }
            if !lines.is_empty() {
                body.push_str(header);
                body.push_str(&lines);
            }
        }
    }

    if body.trim().is_empty() {
        return None;
    }

    Some(format!("{open}{}{close}", body.trim_end()))
}

pub(crate) fn combine_system_prompts(iris_prompt: Option<&str>, memory: Option<&str>) -> Option<String> {
    let parts: Vec<&str> = [iris_prompt, memory]
        .into_iter()
        .flatten()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("\n\n"))
    }
}

pub(crate) fn prepend_prompt_memory(prompt: &str, memory: Option<&str>) -> String {
    match memory.map(str::trim).filter(|s| !s.is_empty()) {
        Some(block) => format!("{CONTEXT_START}{block}{CONTEXT_END}\n\n{prompt}"),
        None => prompt.to_string(),
    }
}

fn render_memory_md_document(mirage: &MirageState) -> String {
    let mut md = String::from("# 记忆（由 Mirage 接管合成）\n\n");
    if !mirage.summary_md.trim().is_empty() {
        md.push_str("## 活体记忆摘要\n\n");
        md.push_str(mirage.summary_md.trim());
        md.push_str("\n\n");
    }
    md.push_str("## 置顶与核心条目\n\n");
    let mut active: Vec<&MirageMemoryItem> = mirage
        .items
        .iter()
        .filter(|it| it.is_active_unmerged())
        .collect();
    active.sort_by(|a, b| {
        b.pinned
            .cmp(&a.pinned)
            .then_with(|| category_rank(&a.category).cmp(&category_rank(&b.category)))
            .then_with(|| b.created_at_ms.cmp(&a.created_at_ms))
    });
    for item in active {
        let pin = if item.pinned { "(置顶) " } else { "" };
        let time_hint = format_prompt_time_hint(item);
        md.push_str(&format!(
            "- {pin}[{}/{}] {time_hint}{}\n",
            category_label(&item.category),
            item.temporal_state,
            item.content.trim().replace('\n', "\n  ")
        ));
    }
    md
}

fn build_local_summary(items: &[MirageMemoryItem]) -> String {
    let mut by_cat: BTreeMap<&str, Vec<&MirageMemoryItem>> = BTreeMap::new();
    for item in items.iter().filter(|it| it.is_active_unmerged()) {
        by_cat.entry(item.category.as_str()).or_default().push(item);
    }
    if by_cat.is_empty() {
        return String::new();
    }
    let sections = [
        ("profile", "### 用户画像"),
        ("preference", "### 交互与工作偏好"),
        ("constraint", "### 核心约束与规则"),
        ("project", "### 进行中项目与环境"),
        ("timeline", "### 近期时间线"),
        ("fact", "### 关键事实"),
    ];
    let mut parts = Vec::new();
    for (key, heading) in sections {
        let Some(list) = by_cat.get_mut(key) else {
            continue;
        };
        list.sort_by(|a, b| {
            b.pinned
                .cmp(&a.pinned)
                .then_with(|| b.created_at_ms.cmp(&a.created_at_ms))
        });
        let mut block = format!("{heading}\n");
        for item in list.iter().take(8) {
            let pin = if item.pinned { "[置顶] " } else { "" };
            let state_tag = if item.temporal_state != "active" {
                format!(" ({})", item.temporal_state)
            } else {
                String::new()
            };
            block.push_str(&format!(
                "- {pin}{}{state_tag}\n",
                item.content.trim().replace('\n', " ")
            ));
        }
        parts.push(block.trim_end().to_string());
    }
    parts.join("\n\n")
}

fn content_digest(text: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(normalized_key(text).as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

impl MirageState {
    fn refresh_summary(&mut self) {
        if !self.manual_summary {
            self.summary_md = build_local_summary(&self.items);
        }
    }

    fn forget(&mut self, id: &str, legacy: bool) {
        let before = self.items.len();
        self.items.retain(|it| {
            if it.id != id && !(legacy && it.legacy_id.as_deref() == Some(id)) {
                return true;
            }
            if let Some(key) = &it.legacy_id {
                self.deleted_legacy_ids.insert(key.clone());
            }
            self.deleted_content.insert(content_digest(&it.content));
            false
        });
        if self.items.len() == before {
            return;
        }
        self.refresh_summary();
        self.cross_agent_brief.clear();
        self.agent_signals.clear();
    }
}

fn import_legacy_into_state(mirage: &mut MirageState, legacy: &[StellaMemory]) -> usize {
    let mut seen_legacy: HashSet<String> = mirage
        .items
        .iter()
        .filter_map(|it| it.legacy_id.clone())
        .collect();
    let mut seen_content: HashSet<String> = mirage
        .items
        .iter()
        .map(|it| normalized_key(&it.content))
        .collect();
    let mut added = 0usize;
    let now = now_ms();
    for mem in legacy {
        let content = mem.content.trim();
        if content.is_empty() {
            continue;
        }
        if seen_legacy.contains(&mem.id) || seen_content.contains(&normalized_key(content)) {
            continue;
        }
        seen_legacy.insert(mem.id.clone());
        seen_content.insert(normalized_key(content));
        let legacy_tz = (mem.created_at_ms > 0).then(local_time_zone_offset);
        let legacy_sent_at = format_ts_with_tz(mem.created_at_ms, legacy_tz.as_deref());
        mirage.items.push(MirageMemoryItem {
            id: next_id(PLUGIN_ID),
            category: normalize_category(&mem.tag),
            content: content.to_string(),
            temporal_state: "active".to_string(),
            scope: "global".to_string(),
            pinned: mem.pinned,
            confidence: 95,
            sources: vec!["nexus-legacy".to_string()],
            legacy_id: Some(mem.id.clone()),
            sent_at: legacy_sent_at,
            time_zone: legacy_tz,
            created_at_ms: if mem.created_at_ms > 0 {
                mem.created_at_ms
            } else {
                now
            },
            updated_at_ms: now,
            ..Default::default()
        });
        added += 1;
    }
    if mirage.items.len() > MAX_ITEMS {
        sort_items(&mut mirage.items);
    }
    added
}

fn sort_items(items: &mut [MirageMemoryItem]) {
    items.sort_by(|a, b| {
        b.pinned
            .cmp(&a.pinned)
            .then_with(|| a.is_merged().cmp(&b.is_merged()))
            .then_with(|| (a.temporal_state == "expired").cmp(&(b.temporal_state == "expired")))
            .then_with(|| b.created_at_ms.cmp(&a.created_at_ms))
    });
}

/// Accept either a configuration directory or a configuration file path.
pub fn resolve_mirage_path(config_path: &Path) -> PathBuf {
    let looks_like_json = config_path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.to_ascii_lowercase().ends_with(".json"));
    if config_path.is_dir() || (config_path.extension().is_none() && !looks_like_json) {
        config_path.join("mirage.json")
    } else {
        config_path
            .parent()
            .unwrap_or(config_path)
            .join("mirage.json")
    }
}

pub fn migrate_legacy_state_if_needed(config_path: &Path) -> PathBuf {
    let path = resolve_mirage_path(config_path);
    if !path.exists() {
        load_persisted_state(&path, &[]);
    }
    path
}

fn parse_persisted_state(bytes: &[u8]) -> Option<MirageState> {
    let mut state: MirageState = serde_json::from_slice(bytes).ok()?;
    // Older files lack provenance. Protect custom text unless it is a known generated summary.
    if !state.summary_md.is_empty()
        && state.summary_md != build_local_summary(&state.items)
        && !state
            .runs
            .first()
            .is_some_and(|r| r.mode == "llm-synthesis")
        && serde_json::from_slice::<Value>(bytes).is_ok_and(|v| v.get("manual_summary").is_none())
    {
        state.manual_summary = true;
    }
    Some(state)
}

pub fn load_persisted_state(path: &Path, legacy_memories: &[StellaMemory]) -> MirageState {
    match fs::read(path) {
        Ok(bytes) => {
            if let Some(state) = parse_persisted_state(&bytes) {
                return state;
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            if !path.as_os_str().is_empty() {
                for name in LEGACY_STATE_FILES {
                    if let Some(state) = fs::read(path.with_file_name(name))
                        .ok()
                        .and_then(|bytes| parse_persisted_state(&bytes))
                    {
                        let _ = persist_mirage_state(path, &state);
                        return state;
                    }
                }
            }
        }
        Err(_) => {}
    }
    let mut state = MirageState::default();
    if !legacy_memories.is_empty() {
        let added = import_legacy_into_state(&mut state, legacy_memories);
        if added > 0 {
            state.summary_md = build_local_summary(&state.items);
            state.takeover_migrated = true;
            let _ = persist_mirage_state(path, &state);
        }
    }
    state
}

fn persist_mirage_state(path: &Path, state: &MirageState) -> Result<(), String> {
    if path.as_os_str().is_empty() {
        return Ok(());
    }
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent).map_err(|e| format!("创建 Mirage 目录失败: {e}"))?;
    }
    let json =
        serde_json::to_vec_pretty(state).map_err(|e| format!("序列化 Mirage 状态失败: {e}"))?;
    write_atomic(path, &json).map_err(|e| format!("保存 Mirage 状态失败: {e}"))
}

fn maybe_sync_memory_md(state: &AppState, cfg: &PluginConfig, mirage: &MirageState) {
    if is_taking_over_stella(cfg) && !state.stella_state_path.as_os_str().is_empty() {
        let md = render_memory_md_document(mirage);
        let _ = write_memory_md_raw(&state.stella_state_path, &md);
    }
}

pub(crate) async fn sync_stella_memory(state: &AppState, mem: &StellaMemory) {
    mirror_stella_add(state, mem).await
}

pub(crate) async fn mirror_stella_add(state: &AppState, mem: &StellaMemory) {
    let cfg = state.config.read().await.plugins.clone();
    if !is_taking_over_stella(&cfg) || !is_source_enabled_for_target(&cfg, "nexus") {
        return;
    }
    let mut guard = state.mirage_state.write().await;
    let added = import_legacy_into_state(&mut guard, std::slice::from_ref(mem));
    if added > 0 {
        guard.refresh_summary();
        let _ = persist_mirage_state(&state.mirage_state_path, &guard);
        maybe_sync_memory_md(state, &cfg, &guard);
    }
}

pub(crate) async fn mirror_stella_delete(state: &AppState, legacy_id: &str) {
    let cfg = state.config.read().await.plugins.clone();
    if !is_taking_over_stella(&cfg) {
        return;
    }
    let mut guard = state.mirage_state.write().await;
    let before = guard.items.len();
    guard.forget(legacy_id, true);
    if guard.items.len() != before {
        let _ = persist_mirage_state(&state.mirage_state_path, &guard);
        maybe_sync_memory_md(state, &cfg, &guard);
    }
}

pub(crate) async fn mirror_stella_toggle_pin(state: &AppState, legacy_id: &str, pinned: bool) {
    let cfg = state.config.read().await.plugins.clone();
    if !is_taking_over_stella(&cfg) {
        return;
    }
    let mut guard = state.mirage_state.write().await;
    let mut changed = false;
    for item in &mut guard.items {
        if item.legacy_id.as_deref() == Some(legacy_id) || item.id == legacy_id {
            item.pinned = pinned;
            item.updated_at_ms = now_ms();
            changed = true;
        }
    }
    if changed {
        let _ = persist_mirage_state(&state.mirage_state_path, &guard);
        maybe_sync_memory_md(state, &cfg, &guard);
    }
}

async fn state_payload(state: &AppState) -> Value {
    let cfg = state.config.read().await.clone();
    let mirage = state.mirage_state.read().await.clone();
    let (legacy_count, brain_model) = {
        let nexus = state.stella_state.read().await;
        (nexus.memories.len(), nexus.brain_model.trim().to_string())
    };

    let mut catalog = Vec::new();
    for (key, label, kind, injection_mode) in builtin_targets() {
        let available = if kind == "agent" {
            !cfg.plugins.is_agent_plugin_disabled(key)
        } else {
            true
        };
        catalog.push(json!({
            "key": key,
            "label": label,
            "kind": kind,
            "injection_mode": injection_mode,
            "available": available,
            "enabled": is_enabled_for_target(&cfg.plugins, key),
            "source_enabled": is_source_enabled_for_target(&cfg.plugins, key),
        }));
    }
    for custom in &cfg.custom_agents {
        if custom.registry_plugin().is_some() { continue; }
        let key = canonical_target_key(&custom.id);
        if key.is_empty() || is_builtin_target(&key) {
            continue;
        }
        catalog.push(json!({
            "key": key,
            "label": if custom.name.trim().is_empty() { custom.id.clone() } else { custom.name.clone() },
            "kind": "custom",
            "injection_mode": "prompt-context-prefix",
            "available": true,
            "enabled": is_enabled_for_target(&cfg.plugins, &key),
            "source_enabled": is_source_enabled_for_target(&cfg.plugins, &key),
        }));
    }
    for (k, _) in &cfg.plugins.mirage.apply_agents {
        if !is_builtin_target(k)
            && !cfg
                .custom_agents
                .iter()
                .any(|c| canonical_target_key(&c.id) == *k)
        {
            catalog.push(json!({
                "key": k,
                "label": k,
                "kind": "custom",
                "injection_mode": "prompt-context-prefix",
                "available": true,
                "enabled": is_enabled_for_target(&cfg.plugins, k),
                "source_enabled": is_source_enabled_for_target(&cfg.plugins, k),
            }));
        }
    }

    let total_items = mirage.items.len();
    let merged_items = mirage.items.iter().filter(|it| it.is_merged()).count();
    let pinned_items = mirage
        .items
        .iter()
        .filter(|it| it.pinned && !it.is_merged())
        .count();
    let unified_items = mirage
        .items
        .iter()
        .filter(|it| it.is_active_unmerged() && normalize_scope(&it.scope) == "global")
        .count();
    let expired_items = mirage
        .items
        .iter()
        .filter(|it| it.temporal_state == "expired" && !it.is_merged())
        .count();
    let active_items = mirage
        .items
        .iter()
        .filter(|it| it.is_active_unmerged())
        .count();
    let applied_agent_count = catalog
        .iter()
        .filter(|entry| entry["enabled"].as_bool() == Some(true))
        .count();
    let source_agent_count = catalog
        .iter()
        .filter(|entry| entry["source_enabled"].as_bool() == Some(true))
        .count();

    let effective_primary = if cfg.plugins.mirage.synthesis_provider != "magpie" {
        super::cli_synthesis::model_label(&cfg.plugins.mirage.synthesis_provider, &cfg.plugins.mirage.synthesis_cli_model)
    } else if !cfg.plugins.mirage.synthesis_model.trim().is_empty() {
        cfg.plugins.mirage.synthesis_model.trim().to_string()
    } else {
        brain_model
    };
    let extraction_health = if mirage.extraction_health.consecutive_failures > 0
        && !effective_primary.is_empty()
        && !mirage.extraction_health.model.is_empty()
        && effective_primary != mirage.extraction_health.model
    {
        MirageExtractionHealth::default()
    } else {
        mirage.extraction_health.clone()
    };

    json!({
        "enabled": !cfg.plugins.is_plugin_disabled(PLUGIN_ID),
        "takeover_nexus": cfg.plugins.mirage.takeover_nexus,
        "unified_memory": cfg.plugins.mirage.unified_memory,
        "default_for_custom": cfg.plugins.mirage.default_for_custom,
        "settings": settings(&cfg.plugins),
        "apply_agents": cfg.plugins.mirage.apply_agents,
        "source_agents": cfg.plugins.mirage.source_agents,
        "agents_catalog": catalog,
        "summary_md": mirage.summary_md,
        "cross_agent_brief": mirage.cross_agent_brief,
        "agent_signals": mirage.agent_signals,
        "items": mirage.items,
        "runs": mirage.runs,
        "last_dream_at_ms": mirage.last_dream_at_ms,
        "last_source_watermark_ms": mirage.last_source_watermark_ms,
        "extraction_health": extraction_health,
        "stats": {
            "total_items": total_items,
            "pinned_items": pinned_items,
            "unified_items": unified_items,
            "active_items": active_items,
            "expired_items": expired_items,
            "merged_items": merged_items,
            "applied_agent_count": applied_agent_count,
            "source_agent_count": source_agent_count,
            "total_agent_count": catalog.len(),
            "legacy_memory_count": legacy_count,
        }
    })
}

#[derive(Default)]
struct SourceDigest {
    nexus_msgs: Vec<(String, String, u64)>,
    swarm_msgs: Vec<(String, String, u64)>,
    rollout_snippets: Vec<(String, String, u64)>,
    agent_signals: Vec<AgentSignalSnapshot>,
    scanned_rollout_sessions: usize,
    legacy_memories: Vec<StellaMemory>,
    brain_model: String,
    watermark_ms: u64,
    time_zone: String,
}

async fn collect_source_digest(state: &AppState, cfg: &PluginConfig) -> SourceDigest {
    let allow_nexus = is_source_enabled_for_target(cfg, "nexus");
    let allow_swarm = is_source_enabled_for_target(cfg, "swarm");
    let scan_agent_logs = cfg.mirage.scan_agent_logs;
    let source_map = cfg.mirage.source_agents.clone();

    let (nexus_msgs, swarm_msgs, legacy_memories, brain_model, mut watermark_ms) = {
        let nexus = state.stella_state.read().await;
        let mut max_ts = 0u64;
        let nexus_msgs: Vec<(String, String, u64)> = if allow_nexus {
            nexus
                .messages
                .iter()
                .rev()
                .take(30)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .filter_map(|m| {
                    max_ts = max_ts.max(m.timestamp_ms);
                    let clean = strip_injected_memory_blocks(&m.content);
                    if clean.is_empty() {
                        return None;
                    }
                    Some((m.role.clone(), truncate_chars(&clean, 280), m.timestamp_ms))
                })
                .collect()
        } else {
            Vec::new()
        };

        let mut swarm_all: Vec<(String, String, u64)> = Vec::new();
        if allow_swarm {
            for room in &nexus.swarm_rooms {
                for msg in room.messages.iter().rev().take(8) {
                    max_ts = max_ts.max(msg.timestamp_ms);
                    let clean = strip_injected_memory_blocks(&msg.content);
                    if clean.is_empty() {
                        continue;
                    }
                    let src = msg
                        .agent_type
                        .as_deref()
                        .map(canonical_target_key)
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| msg.sender_name.clone());
                    swarm_all.push((src, truncate_chars(&clean, 240), msg.timestamp_ms));
                }
            }
            swarm_all.sort_by_key(|(_, _, ts)| *ts);
            if swarm_all.len() > 24 {
                let drain = swarm_all.len() - 24;
                swarm_all.drain(..drain);
            }
        }

        let legacy = if allow_nexus {
            nexus.memories.clone()
        } else {
            Vec::new()
        };
        for mem in &legacy {
            max_ts = max_ts.max(mem.created_at_ms);
        }

        (
            nexus_msgs,
            swarm_all,
            legacy,
            nexus.brain_model.clone(),
            max_ts,
        )
    };

    let (rollout_snippets, agent_signals, scanned_rollout_sessions, rollout_ts) =
        if scan_agent_logs {
            tokio::task::spawn_blocking(move || {
                let sessions = transcripts::list_history_sessions(None, 24);
                let mut snippets = Vec::new();
                let mut signals_map: BTreeMap<String, AgentSignalSnapshot> = BTreeMap::new();
                let mut max_ts = 0u64;
                let mut scanned = 0usize;
                for sess in sessions.into_iter().take(16) {
                    let agent_key = canonical_target_key(&sess.agent);
                    if source_map.get(&agent_key) == Some(&false) {
                        continue;
                    }
                    max_ts = max_ts.max(sess.updated_at);
                    let path = PathBuf::from(&sess.path);
                    let Some((transcript, _page)) =
                        transcripts::load_session_path(&path, Some(10), None)
                    else {
                        continue;
                    };
                    scanned += 1;
                    let mut latest_excerpt = sess.last_message.clone().unwrap_or_default();
                    for turn in transcript.detail.turns.into_iter().rev().take(6).rev() {
                        if !matches!(turn.role.as_str(), "user" | "assistant") {
                            continue;
                        }
                        let joined: String = turn
                            .blocks
                            .into_iter()
                            .filter(|b| b.block_type == "text")
                            .filter_map(|b| b.text)
                            .collect::<Vec<_>>()
                            .join("\n");
                        let clean = strip_injected_memory_blocks(&joined);
                        if clean.len() < 8 {
                            continue;
                        }
                        if turn.role == "user" {
                            latest_excerpt = truncate_chars(&clean, 140);
                        }
                        snippets.push((
                            format!("{agent_key}:{}", turn.role),
                            truncate_chars(&clean, 240),
                            sess.updated_at,
                        ));
                    }
                    let entry = signals_map.entry(agent_key.clone()).or_insert_with(|| {
                        AgentSignalSnapshot {
                            agent: agent_key.clone(),
                            session_count: 0,
                            latest_title: sess.title.clone(),
                            latest_cwd: sess.cwd.clone(),
                            latest_at_ms: sess.updated_at,
                            excerpt: truncate_chars(
                                &strip_injected_memory_blocks(&latest_excerpt),
                                140,
                            ),
                        }
                    });
                    entry.session_count += 1;
                    if sess.updated_at > entry.latest_at_ms {
                        entry.latest_at_ms = sess.updated_at;
                        entry.latest_title = sess.title.clone();
                        entry.latest_cwd = sess.cwd.clone();
                        entry.excerpt =
                            truncate_chars(&strip_injected_memory_blocks(&latest_excerpt), 140);
                    }
                }
                if snippets.len() > 36 {
                    let drain = snippets.len() - 36;
                    snippets.drain(..drain);
                }
                let mut signals: Vec<AgentSignalSnapshot> = signals_map.into_values().collect();
                signals.sort_by(|a, b| b.latest_at_ms.cmp(&a.latest_at_ms));
                (snippets, signals, scanned, max_ts)
            })
            .await
            .unwrap_or_default()
        } else {
            (Vec::new(), Vec::new(), 0, 0)
        };

    watermark_ms = watermark_ms.max(rollout_ts);

    SourceDigest {
        nexus_msgs,
        swarm_msgs,
        rollout_snippets,
        agent_signals,
        scanned_rollout_sessions,
        legacy_memories,
        brain_model,
        watermark_ms,
        time_zone: local_time_zone_offset(),
    }
}

fn build_cross_agent_brief(digest: &SourceDigest) -> String {
    let mut lines = Vec::new();
    for sig in digest.agent_signals.iter().take(6) {
        let cwd = if sig.latest_cwd.trim().is_empty() {
            String::new()
        } else {
            format!(" ({})", sig.latest_cwd.trim())
        };
        let detail = if !sig.excerpt.trim().is_empty() {
            sig.excerpt.trim().replace('\n', " ")
        } else {
            sig.latest_title.trim().replace('\n', " ")
        };
        if !detail.is_empty() {
            lines.push(format!(
                "- [{}]{cwd}：{}",
                sig.agent,
                truncate_chars(&detail, 130)
            ));
        }
    }
    if let Some((role, text, _)) = digest.nexus_msgs.last() {
        lines.push(format!(
            "- [stella/{role}]：{}",
            truncate_chars(&text.replace('\n', " "), 120)
        ));
    }
    lines.join("\n")
}

struct NoopSink;

impl DeltaSink for NoopSink {
    fn emit<'a>(&'a self, _delta: &'a str, _accumulated: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }
}

#[derive(Deserialize)]
struct LlmSynthesisOutput {
    #[serde(default)]
    summary_md: String,
    #[serde(default)]
    cross_agent_brief: String,
    #[serde(default)]
    items: Vec<LlmSynthesisItem>,
    #[serde(default)]
    conflicts_resolved: usize,
    #[serde(default)]
    note: String,
}

#[derive(Deserialize)]
struct LlmSynthesisItem {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    category: String,
    #[serde(default)]
    content: String,
    #[serde(default)]
    temporal_state: String,
    #[serde(default)]
    scope: String,
    #[serde(default)]
    pinned: bool,
    #[serde(default)]
    confidence: Option<u8>,
    #[serde(default)]
    sources: Vec<String>,
    #[serde(default, alias = "sentAt")]
    sent_at: Option<String>,
    #[serde(default, alias = "timeZone")]
    time_zone: Option<String>,
}

fn extract_json_object(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.starts_with('{') && trimmed.ends_with('}') {
        return Some(trimmed.to_string());
    }
    if let Some(start) = trimmed.find("```") {
        let rest = &trimmed[start + 3..];
        let body = rest.split_once('\n').map(|(_, b)| b).unwrap_or(rest);
        if let Some(end) = body.find("```") {
            let candidate = body[..end].trim();
            if candidate.starts_with('{') && candidate.ends_with('}') {
                return Some(candidate.to_string());
            }
        }
    }
    let first = trimmed.find('{')?;
    let last = trimmed.rfind('}')?;
    if last > first {
        Some(trimmed[first..=last].to_string())
    } else {
        None
    }
}

fn sanitize_extraction_error_with_secret(raw: &str, secret: &str) -> String {
    static URL_QUERY_RE: OnceLock<Regex> = OnceLock::new();
    static BEARER_RE: OnceLock<Regex> = OnceLock::new();
    static KEY_PREFIX_RE: OnceLock<Regex> = OnceLock::new();
    static KV_SECRET_RE: OnceLock<Regex> = OnceLock::new();

    let url_query_re = URL_QUERY_RE
        .get_or_init(|| Regex::new(r#"(https?://[^\s"'?#]+)\?[^\s"'#]*"#).expect("valid url regex"));
    let bearer_re = BEARER_RE
        .get_or_init(|| Regex::new(r#"(?i)\b(bearer\s+)[^\s"',;]+"#).expect("valid bearer regex"));
    let key_prefix_re = KEY_PREFIX_RE.get_or_init(|| {
        Regex::new(r"\b(?:sk-[A-Za-z0-9_-]{8,}|AIza[0-9A-Za-z_-]{10,}|gh[pousr]_[A-Za-z0-9]{10,}|xox[baprs]-[A-Za-z0-9-]{10,})\b")
            .expect("valid key prefix regex")
    });
    let kv_secret_re = KV_SECRET_RE.get_or_init(|| {
        Regex::new(
            r#"(?i)\b(api[_-]?key|access[_-]?token|refresh[_-]?token|auth[_-]?token|token|secret|password)\s*[:=]\s*([^\s"',;&}]+)"#,
        )
        .expect("valid kv secret regex")
    });

    let mut text = raw.to_string();
    let trimmed_secret = secret.trim();
    if trimmed_secret.len() >= 8 && trimmed_secret != "magpie" {
        text = text.replace(trimmed_secret, "[REDACTED]");
    }
    text = url_query_re.replace_all(&text, "$1").into_owned();
    text = bearer_re.replace_all(&text, "${1}[REDACTED]").into_owned();
    text = key_prefix_re.replace_all(&text, "[REDACTED]").into_owned();
    text = kv_secret_re.replace_all(&text, "${1}=[REDACTED]").into_owned();

    let single_line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = single_line.chars();
    let truncated: String = chars.by_ref().take(EXTRACTION_ERROR_MAX_CHARS).collect();
    if chars.next().is_some() {
        format!("{}…", truncated.trim_end())
    } else {
        truncated
    }
}

fn sanitize_extraction_error(raw: &str) -> String {
    sanitize_extraction_error_with_secret(raw, "")
}

struct LlmSynthesisOutcome {
    output: Option<LlmSynthesisOutput>,
    model_used: String,
    primary_model: String,
    fallback_model: String,
    error: Option<String>,
    attempted: bool,
}

impl LlmSynthesisOutcome {
    fn skipped() -> Self {
        Self {
            output: None,
            model_used: String::new(),
            primary_model: String::new(),
            fallback_model: String::new(),
            error: None,
            attempted: false,
        }
    }

    fn should_advance_watermark(&self) -> bool {
        !self.attempted || self.output.is_some()
    }
}

async fn run_llm_with_fallback<F, Fut>(
    primary_model: &str,
    brain_model: &str,
    secret: &str,
    mut run: F,
) -> LlmSynthesisOutcome
where
    F: FnMut(String) -> Fut,
    Fut: std::future::Future<Output = Result<LlmSynthesisOutput, String>>,
{
    let primary = primary_model.trim();
    if primary.is_empty() {
        return LlmSynthesisOutcome::skipped();
    }
    match run(primary.to_string()).await {
        Ok(output) => LlmSynthesisOutcome {
            output: Some(output),
            model_used: primary.to_string(),
            primary_model: primary.to_string(),
            fallback_model: String::new(),
            error: None,
            attempted: true,
        },
        Err(err) => {
            let primary_err = sanitize_extraction_error_with_secret(&err, secret);
            let brain = brain_model.trim();
            if !brain.is_empty() && brain != primary {
                match run(brain.to_string()).await {
                    Ok(output) => LlmSynthesisOutcome {
                        output: Some(output),
                        model_used: brain.to_string(),
                        primary_model: primary.to_string(),
                        fallback_model: brain.to_string(),
                        error: Some(primary_err),
                        attempted: true,
                    },
                    Err(fb_err) => {
                        let fb_clean = sanitize_extraction_error_with_secret(&fb_err, secret);
                        let combined = sanitize_extraction_error_with_secret(
                            &format!("{primary_err}；回退 {brain} 失败: {fb_clean}"),
                            secret,
                        );
                        LlmSynthesisOutcome {
                            output: None,
                            model_used: String::new(),
                            primary_model: primary.to_string(),
                            fallback_model: brain.to_string(),
                            error: Some(combined),
                            attempted: true,
                        }
                    }
                }
            } else {
                LlmSynthesisOutcome {
                    output: None,
                    model_used: String::new(),
                    primary_model: primary.to_string(),
                    fallback_model: String::new(),
                    error: Some(primary_err),
                    attempted: true,
                }
            }
        }
    }
}

fn apply_extraction_health(
    health: &mut MirageExtractionHealth,
    outcome: &LlmSynthesisOutcome,
    finished_at_ms: u64,
) {
    if !outcome.attempted {
        return;
    }
    if outcome.output.is_some() && outcome.error.is_none() {
        health.model = outcome.primary_model.clone();
        health.fallback_model.clear();
        health.last_error.clear();
        health.consecutive_failures = 0;
        health.last_succeeded_at_ms = finished_at_ms;
        return;
    }
    if let Some(err) = &outcome.error {
        if health.model != outcome.primary_model {
            health.consecutive_failures = 0;
        }
        health.model = outcome.primary_model.clone();
        health.fallback_model = outcome.fallback_model.clone();
        health.last_error = err.clone();
        health.consecutive_failures = health.consecutive_failures.saturating_add(1);
        health.last_failed_at_ms = finished_at_ms;
        if outcome.output.is_some() {
            health.last_succeeded_at_ms = finished_at_ms;
        }
    }
}

async fn try_llm_synthesis(
    state: &AppState,
    model: &str,
    current: &MirageState,
    digest: &SourceDigest,
    config: &Config,
) -> Result<LlmSynthesisOutput, String> {
    if model.trim().is_empty() {
        return Err("未配置可用的合成模型".to_string());
    }
    let secret = state.config.read().await.plugins.magpie.magpie_token.clone();
    let tz_fallback = if digest.time_zone.trim().is_empty() {
        local_time_zone_offset()
    } else {
        digest.time_zone.trim().to_string()
    };
    let mut raw_logs = String::new();
    if !digest.legacy_memories.is_empty() {
        raw_logs.push_str("### Stella 历史静态记忆\n");
        for m in digest.legacy_memories.iter().take(20) {
            let anchor = format_ts_with_tz(m.created_at_ms, Some(&tz_fallback))
                .map(|t| format!("[事件:{t} {tz_fallback}] "))
                .unwrap_or_default();
            raw_logs.push_str(&format!(
                "- [{}]{} {anchor}{}\n",
                m.tag,
                if m.pinned { "(置顶)" } else { "" },
                truncate_chars(&m.content, 200)
            ));
        }
    }
    if !digest.nexus_msgs.is_empty() {
        raw_logs.push_str("\n### Stella 近期对话\n");
        for (role, text, ts) in &digest.nexus_msgs {
            let anchor = format_ts_with_tz(*ts, Some(&tz_fallback))
                .map(|t| format!("[事件:{t} {tz_fallback}] "))
                .unwrap_or_default();
            raw_logs.push_str(&format!("- [{role}] {anchor}{text}\n"));
        }
    }
    if !digest.swarm_msgs.is_empty() {
        raw_logs.push_str("\n### Galaxia 群聊摘录\n");
        for (src, text, ts) in &digest.swarm_msgs {
            let anchor = format_ts_with_tz(*ts, Some(&tz_fallback))
                .map(|t| format!("[事件:{t} {tz_fallback}] "))
                .unwrap_or_default();
            raw_logs.push_str(&format!("- [{src}] {anchor}{text}\n"));
        }
    }
    if !digest.rollout_snippets.is_empty() {
        raw_logs.push_str("\n### Agent 会话日志摘录\n");
        for (src, text, ts) in &digest.rollout_snippets {
            let anchor = format_ts_with_tz(*ts, Some(&tz_fallback))
                .map(|t| format!("[事件:{t} {tz_fallback}] "))
                .unwrap_or_default();
            raw_logs.push_str(&format!("- [{src}] {anchor}{text}\n"));
        }
    }

    // Send only whole records. Omitted records stay untouched by the delta merge.
    let mut records = Vec::new();
    let mut remaining = 4000usize;
    for item in &current.items {
        if item.is_merged() {
            continue;
        }
        let record = serde_json::to_string(item)
            .map_err(|e| sanitize_extraction_error_with_secret(&format!("序列化已有记忆失败: {e}"), &secret))?;
        let size = record.chars().count() + 1;
        if size <= remaining {
            records.push(record);
            remaining -= size;
        }
    }
    let existing_items_json = format!("[{}]", records.join(","));
    let system_prompt = r#"你是 Mirage 后台记忆巩固引擎。
请阅读已有记忆与最新多源日志，合并重复信息、消解冲突、修订过期时效，输出严格 JSON（不要附加多余解释）：
{
  "summary_md": "精炼中文 Markdown 活体用户画像（包含偏好、约束、进行中项目与关键背景，<=1200字）",
  "items": [
    {
      "id": "可选，沿用已有 id",
      "category": "profile|preference|constraint|project|timeline|fact",
      "content": "简洁明确的中文记忆陈述",
      "temporal_state": "active|planned|completed|expired",
      "pinned": false,
      "confidence": 90,
      "sources": ["nexus", "codex"],
      "sent_at": "源消息事件时间 ISO-8601（与保存时间 created_at_ms/updated_at_ms 区分）",
      "time_zone": "源事件时区，如 +08:00"
    }
  ],
  "conflicts_resolved": 0,
  "note": "一句话总结本轮巩固变更"
}
规则：
1. items 只返回新增或修改的条目，修改必须沿用原 id，未列出的条目自动保留。不要改动置顶条目。
2. 忽略临时报错或一次性寒暄，只沉淀长期有价值的偏好、约束、项目与进展。
3. 若旧计划已经完成或过时，将 temporal_state 更新为 completed 或 expired。
4. 严格区分「事件/源消息时间 (sent_at + time_zone)」与「保存时间 (created_at_ms / updated_at_ms)」，尽量保留原始日志中的事件时间锚点。"#;

    let user_prompt = format!(
        "当前保存时间戳(ms): {}（时区: {}）\n\n已有摘要:\n{}\n\n已有条目 JSON:\n{}\n\n待巩固多源日志:\n{}",
        now_ms(),
        tz_fallback,
        truncate_chars(&current.summary_md, 1600),
        truncate_chars(&existing_items_json, 4000),
        truncate_chars(&raw_logs, 7000),
    );

    let messages = vec![
        json!({ "role": "system", "content": system_prompt }),
        json!({ "role": "user", "content": user_prompt }),
    ];

    let reply = if config.synthesis_provider == "magpie" {
        chat(state, model, None, messages, &NoopSink).await
            .map_err(|e| sanitize_extraction_error_with_secret(&e, &secret))?
    } else {
        let (live, mut changed) = super::permit(state, &PLUGIN, None).await?;
        if &live.mirage != config {
            return Err("Mirage 设置已更新".into());
        }
        tokio::select! {
            biased;
            _ = changed.changed() => Err("Mirage 设置已更新".into()),
            result = super::cli_synthesis::synthesize(
                &config.synthesis_provider, &config.synthesis_cli_path,
                &config.synthesis_cli_model, messages,
            ) => result,
        }?
    };
    let json_str = extract_json_object(&reply)
        .ok_or_else(|| "模型未返回有效 JSON 对象".to_string())?;
    serde_json::from_str::<LlmSynthesisOutput>(&json_str)
        .map_err(|e| if config.synthesis_provider == "magpie" {
            sanitize_extraction_error_with_secret(&format!("解析合成 JSON 失败: {e}"), &secret)
        } else { "CLI 合成结果格式无效".into() })
}

fn heuristic_category_for_line(line: &str) -> Option<&'static str> {
    let lower = line.to_ascii_lowercase();
    if [
        "必须", "严禁", "不要", "禁止", "规则", "约束", "never ", "always ", "must ",
    ]
    .iter()
    .any(|kw| line.contains(kw) || lower.contains(kw))
    {
        return Some("constraint");
    }
    if [
        "偏好",
        "喜欢",
        "习惯",
        "默认用",
        "记住",
        "prefer",
        "remember",
    ]
    .iter()
    .any(|kw| line.contains(kw) || lower.contains(kw))
    {
        return Some("preference");
    }
    if ["项目", "仓库", "架构", "插件", "workspace", "d:\\", "d:/"]
        .iter()
        .any(|kw| line.contains(kw) || lower.contains(kw))
    {
        return Some("project");
    }
    None
}

fn apply_local_heuristic_consolidation(
    next: &mut MirageState,
    digest: &SourceDigest,
    now: u64,
) -> (usize, usize, usize, usize, String) {
    let mut added = import_legacy_into_state(next, &digest.legacy_memories);
    let mut updated = 0usize;
    let mut expired = 0usize;
    let conflicts_resolved = 0usize;

    // Do not collapse explicitly scoped or pinned entries with identical wording.
    let mut seen: HashSet<_> = next
        .items
        .iter()
        .map(|it| normalized_key(&it.content))
        .collect();

    // Age out stale unpinned planned items (> 30 days).
    for item in &mut next.items {
        if !item.pinned
            && item.temporal_state == "planned"
            && now.saturating_sub(item.updated_at_ms) > STALE_PLANNED_MS
        {
            item.temporal_state = "expired".to_string();
            item.updated_at_ms = now;
            expired += 1;
        }
    }

    // Extract high-signal explicit user cues (bounded to 8 per cycle).
    let mut cue_added = 0usize;
    let candidate_sources = digest
        .nexus_msgs
        .iter()
        .filter(|(role, _, _)| role == "user")
        .map(|(_, text, ts)| ("nexus".to_string(), text.as_str(), *ts))
        .chain(
            digest
                .rollout_snippets
                .iter()
                .filter(|(src, _, _)| src.ends_with(":user"))
                .map(|(src, text, ts)| {
                    (
                        src.split(':').next().unwrap_or("agent").to_string(),
                        text.as_str(),
                        *ts,
                    )
                }),
        );

    let tz_fallback = if digest.time_zone.trim().is_empty() {
        local_time_zone_offset()
    } else {
        digest.time_zone.trim().to_string()
    };
    for (source, text, ts) in candidate_sources {
        if cue_added >= 8 {
            break;
        }
        for raw_line in text.lines() {
            let line = raw_line.trim().trim_start_matches(['-', '*', '•']).trim();
            let char_len = line.chars().count();
            if !(12..=180).contains(&char_len) {
                continue;
            }
            let Some(cat) = heuristic_category_for_line(line) else {
                continue;
            };
            let norm = normalized_key(line);
            if seen.contains(&norm)
                || next.items.len() >= MAX_ITEMS
                || next.deleted_content.contains(&content_digest(line))
            {
                continue;
            }
            seen.insert(norm);
            let event_tz = (ts > 0).then(|| tz_fallback.clone());
            let event_sent_at = format_ts_with_tz(ts, event_tz.as_deref());
            next.items.push(MirageMemoryItem {
                id: next_id(PLUGIN_ID),
                category: cat.to_string(),
                content: line.to_string(),
                temporal_state: "active".to_string(),
                scope: "global".to_string(),
                pinned: false,
                confidence: 78,
                sources: vec![source.clone()],
                legacy_id: None,
                sent_at: event_sent_at,
                time_zone: event_tz,
                created_at_ms: if ts > 0 { ts } else { now },
                updated_at_ms: now,
                ..Default::default()
            });
            added += 1;
            cue_added += 1;
            if cue_added >= 8 {
                break;
            }
        }
    }

    sort_items(&mut next.items);
    let generated_summary = build_local_summary(&next.items);
    if !next.manual_summary && generated_summary != next.summary_md {
        next.summary_md = generated_summary;
        updated += 1;
    }

    let note = format!(
        "本地启发巩固完成：扫描 Stella {} 条、Galaxia {} 条、本地会话 {} 段",
        digest.nexus_msgs.len(),
        digest.swarm_msgs.len(),
        digest.scanned_rollout_sessions
    );
    (added, updated, expired, conflicts_resolved, note)
}

fn apply_llm_output(
    next: &mut MirageState,
    llm: LlmSynthesisOutput,
    now: u64,
) -> (usize, usize, usize, usize, String) {
    let (mut added, mut updated, mut expired) = (0, 0, 0);
    let mut touched = HashSet::new();
    for item in llm.items {
        let content = item.content.trim();
        if content.is_empty() || next.deleted_content.contains(&content_digest(content)) {
            continue;
        }
        let existing = item
            .id
            .as_deref()
            .and_then(|id| next.items.iter().position(|it| it.id == id));
        let scope = existing
            .map(|i| next.items[i].scope.clone())
            .unwrap_or_else(|| normalize_scope(&item.scope));
        let norm = normalized_key(content);
        if next.items.iter().enumerate().any(|(i, it)| {
            Some(i) != existing
                && normalize_scope(&it.scope) == normalize_scope(&scope)
                && normalized_key(&it.content) == norm
        }) {
            continue;
        }
        let entry = if let Some(i) = existing {
            let old = &mut next.items[i];
            if old.pinned || !touched.insert(old.id.clone()) {
                continue;
            }
            updated += 1;
            old
        } else {
            if next.items.len() >= MAX_ITEMS || item.temporal_state == "expired" {
                continue;
            }
            next.items.push(MirageMemoryItem {
                id: next_id(PLUGIN_ID),
                created_at_ms: now,
                scope,
                category: "fact".into(),
                temporal_state: "active".into(),
                confidence: 88,
                sources: vec!["mirage".into()],
                ..Default::default()
            });
            added += 1;
            next.items.last_mut().unwrap()
        };
        entry.content = content.into();
        entry.updated_at_ms = now;
        if !item.category.is_empty() {
            entry.category = normalize_category(&item.category);
        }
        if !item.temporal_state.is_empty() {
            entry.temporal_state = normalize_temporal(&item.temporal_state);
        }
        if entry.temporal_state == "expired" {
            expired += 1;
        }
        if let Some(score) = item.confidence {
            entry.confidence = score.min(100);
        }
        if !item.sources.is_empty() {
            entry.sources = item.sources;
        }
        if let Some(sent_at) = normalize_optional_field(item.sent_at.as_deref()) {
            entry.sent_at = Some(sent_at);
        }
        if let Some(tz) = normalize_optional_field(item.time_zone.as_deref()) {
            entry.time_zone = Some(tz);
        }
        entry.pinned = item.pinned;
    }
    sort_items(&mut next.items);
    if !next.manual_summary {
        if !llm.summary_md.trim().is_empty() {
            next.summary_md = llm.summary_md.trim().to_string();
        } else if added + updated > 0 {
            next.refresh_summary();
        }
    }
    if !llm.cross_agent_brief.trim().is_empty() {
        next.cross_agent_brief = llm.cross_agent_brief.trim().to_string();
    }

    let note = if llm.note.trim().is_empty() {
        "LLM 异步记忆巩固完成".to_string()
    } else {
        llm.note.trim().to_string()
    };
    (added, updated, expired, llm.conflicts_resolved, note)
}

fn meaningful_tokens(text: &str) -> BTreeSet<String> {
    let all = tokenize_mixed(text);
    let multi: BTreeSet<String> = all
        .iter()
        .filter(|t| t.chars().count() >= 2)
        .cloned()
        .collect();
    if multi.is_empty() {
        all.into_iter().collect()
    } else {
        multi
    }
}

fn items_similar_for_sleep(a: &MirageMemoryItem, b: &MirageMemoryItem) -> bool {
    if a.category != b.category || normalize_scope(&a.scope) != normalize_scope(&b.scope) {
        return false;
    }
    let na = normalized_key(&a.content);
    let nb = normalized_key(&b.content);
    if na.is_empty() || nb.is_empty() {
        return false;
    }
    if na == nb {
        return true;
    }
    let short_len = na.chars().count().min(nb.chars().count());
    if short_len >= 6 && (na.contains(&nb) || nb.contains(&na)) {
        return true;
    }
    let ta = meaningful_tokens(&a.content);
    let tb = meaningful_tokens(&b.content);
    if ta.is_empty() || tb.is_empty() {
        return false;
    }
    let inter = ta.intersection(&tb).count() as f64;
    let union = ta.union(&tb).count() as f64;
    union > 0.0 && (inter / union) >= SLEEP_CONSOLIDATION_JACCARD_THRESHOLD
}

fn merge_clause_text(target: &MirageMemoryItem, sources: &[&MirageMemoryItem]) -> String {
    if target.pinned {
        return target.content.clone();
    }
    let mut parts = vec![target.content.trim().to_string()];
    let mut seen = BTreeSet::new();
    seen.insert(normalized_key(&target.content));
    let target_norm = normalized_key(&target.content);
    for src in sources {
        let trimmed = src.content.trim();
        let src_norm = normalized_key(trimmed);
        if trimmed.is_empty() || seen.contains(&src_norm) {
            continue;
        }
        // Skip if target already contains the entire source text.
        if target_norm.contains(&src_norm) {
            continue;
        }
        // If the source contains the target text verbatim, upgrade the primary prefix.
        if src_norm.contains(&target_norm) && parts.len() == 1 {
            parts[0] = trimmed.to_string();
            seen.insert(src_norm);
            continue;
        }
        seen.insert(src_norm);
        parts.push(trimmed.to_string());
    }
    parts.join("；")
}

/// Layer 1 (dry-run preview): Analyze active memories and build a deterministic
/// sleep consolidation plan without mutating persisted state.
pub fn build_sleep_consolidation_plan(state: &MirageState, now: u64) -> ConsolidationPlan {
    let active: Vec<&MirageMemoryItem> = state
        .items
        .iter()
        .filter(|it| it.is_active_unmerged() && !it.content.trim().is_empty())
        .collect();
    let n = active.len();
    let mut parent: Vec<usize> = (0..n).collect();

    fn find(parent: &mut [usize], mut x: usize) -> usize {
        while parent[x] != x {
            parent[x] = parent[parent[x]];
            x = parent[x];
        }
        x
    }
    fn union(parent: &mut [usize], a: usize, b: usize) {
        let ra = find(parent, a);
        let rb = find(parent, b);
        if ra != rb {
            parent[rb] = ra;
        }
    }

    for i in 0..n {
        for j in (i + 1)..n {
            if items_similar_for_sleep(active[i], active[j]) {
                union(&mut parent, i, j);
            }
        }
    }

    let mut groups: BTreeMap<usize, Vec<&MirageMemoryItem>> = BTreeMap::new();
    for (idx, item) in active.iter().enumerate() {
        let root = find(&mut parent, idx);
        groups.entry(root).or_default().push(*item);
    }

    let mut clusters = Vec::new();
    let mut kept_ids = Vec::new();
    let mut total_merged_sources = 0usize;

    for mut members in groups.into_values() {
        if members.len() < 2 {
            kept_ids.push(members[0].id.clone());
            continue;
        }
        // Choose surviving target: pinned first, then highest confidence, longest content, oldest created_at_ms, id.
        members.sort_by(|a, b| {
            b.pinned
                .cmp(&a.pinned)
                .then_with(|| b.confidence.cmp(&a.confidence))
                .then_with(|| b.content.chars().count().cmp(&a.content.chars().count()))
                .then_with(|| a.created_at_ms.cmp(&b.created_at_ms))
                .then_with(|| a.id.cmp(&b.id))
        });
        let target = members[0];
        let mut sources = Vec::new();
        for m in &members[1..] {
            // Never auto-merge a pinned item into another item; preserve all pinned items intact.
            if m.pinned {
                kept_ids.push(m.id.clone());
            } else {
                sources.push(*m);
            }
        }
        if sources.is_empty() {
            kept_ids.push(target.id.clone());
            continue;
        }
        let proposed_content = merge_clause_text(target, &sources);
        let (earliest_sent_at, latest_sent_at) =
            sent_at_bounds(std::iter::once(target).chain(sources.iter().copied()));
        let merged_source_ids: Vec<String> = sources.iter().map(|s| s.id.clone()).collect();
        let merged_source_contents: Vec<String> =
            sources.iter().map(|s| s.content.clone()).collect();
        total_merged_sources += merged_source_ids.len();
        kept_ids.push(target.id.clone());
        let rationale = if target.pinned {
            format!(
                "同分类/作用域下发现 {} 条与置顶条目高度重合的记忆；保留置顶原文不动，并将重复项归档至 merged_into",
                merged_source_ids.len()
            )
        } else {
            format!(
                "同分类({})/作用域({})下内容重合度达到阈值，合并 {} 条来源并保留完整 provenance",
                category_label(&target.category),
                normalize_scope(&target.scope),
                merged_source_ids.len()
            )
        };
        clusters.push(ConsolidationCluster {
            target_id: target.id.clone(),
            target_content: target.content.clone(),
            target_pinned: target.pinned,
            category: target.category.clone(),
            scope: normalize_scope(&target.scope),
            merged_source_ids,
            merged_source_contents,
            proposed_content,
            earliest_sent_at,
            latest_sent_at,
            rationale,
        });
    }

    clusters.sort_by(|a, b| a.target_id.cmp(&b.target_id));
    kept_ids.sort();

    let total_active_before = n;
    let total_active_after = n.saturating_sub(total_merged_sources);
    let summary = if clusters.is_empty() {
        format!("干跑预览完成：{total_active_before} 条活跃记忆中未发现可安全合并的重复簇")
    } else {
        format!(
            "干跑预览完成：发现 {} 个可合并簇，预计归档 {} 条来源（活跃 {} → {}，零丢失）",
            clusters.len(),
            total_merged_sources,
            total_active_before,
            total_active_after
        )
    };

    ConsolidationPlan {
        dry_run: true,
        generated_at_ms: now,
        total_active_before,
        total_active_after,
        total_merged_sources,
        clusters,
        kept_ids,
        summary,
    }
}

/// Layer 2 (provenance-preserving apply): Apply a consolidation plan onto a cloned
/// state without deleting any source item; archived sources carry `merged_into`.
pub fn apply_sleep_consolidation_plan(
    before: &MirageState,
    plan: &ConsolidationPlan,
    now: u64,
) -> MirageState {
    let mut after = before.clone();
    let idx_by_id: HashMap<String, usize> = after
        .items
        .iter()
        .enumerate()
        .map(|(i, it)| (it.id.clone(), i))
        .collect();

    for cluster in &plan.clusters {
        let Some(&target_idx) = idx_by_id.get(&cluster.target_id) else {
            continue;
        };
        let mut combined_sources: Vec<String> = after.items[target_idx].sources.clone();
        let mut merged_from: BTreeSet<String> =
            after.items[target_idx].merged_from.iter().cloned().collect();
        let mut max_conf = after.items[target_idx].confidence;
        let mut time_inputs: Vec<MirageMemoryItem> = vec![after.items[target_idx].clone()];

        for src_id in &cluster.merged_source_ids {
            if src_id == &cluster.target_id {
                continue;
            }
            let Some(&src_idx) = idx_by_id.get(src_id) else {
                continue;
            };
            // Double-guard: never archive a pinned item.
            if after.items[src_idx].pinned {
                continue;
            }
            let src_snapshot = after.items[src_idx].clone();
            time_inputs.push(src_snapshot.clone());
            max_conf = max_conf.max(src_snapshot.confidence);
            for s in src_snapshot.sources {
                if !combined_sources.contains(&s) {
                    combined_sources.push(s);
                }
            }
            merged_from.insert(src_id.clone());
            after.items[src_idx].merged_into = Some(cluster.target_id.clone());
            after.items[src_idx].updated_at_ms = now;
        }

        let (earliest, latest) = sent_at_bounds(time_inputs.iter());
        let target = &mut after.items[target_idx];
        if !target.pinned && !cluster.proposed_content.trim().is_empty() {
            target.content = cluster.proposed_content.trim().to_string();
        }
        target.sources = combined_sources;
        target.merged_from = merged_from.into_iter().collect();
        target.confidence = max_conf;
        if earliest.is_some() {
            target.earliest_sent_at = earliest;
        }
        if latest.is_some() {
            target.latest_sent_at = latest;
        }
        target.updated_at_ms = now;
    }

    sort_items(&mut after.items);
    after.refresh_summary();
    after
}

/// Layer 3 (deterministic zero-loss verifier): Verify before committing that:
/// (a) Every pre-consolidation active unmerged item is either still active or
///     archived with a valid, acyclic `merged_into` pointing to an active target.
/// (b) Pinned items are never dropped, unpinned, expired, archived, or silently altered.
/// (c) Every surviving target records provenance (`merged_from`) for all items
///     pointing to it via `merged_into`, keeps non-empty content, and preserves
///     `earliest_sent_at`/`latest_sent_at` time anchor bounds.
pub fn verify_consolidation_zero_loss(
    before: &MirageState,
    after: &MirageState,
) -> ZeroLossReport {
    let mut issues = Vec::new();
    let after_by_id: HashMap<&str, &MirageMemoryItem> = after
        .items
        .iter()
        .map(|it| (it.id.as_str(), it))
        .collect();

    let before_active: Vec<&MirageMemoryItem> = before
        .items
        .iter()
        .filter(|it| it.is_active_unmerged())
        .collect();
    let mut still_active_count = 0usize;
    let mut archived_with_provenance_count = 0usize;

    // (a) Complete accounting for every pre-consolidation active item.
    for old in &before_active {
        let Some(new_item) = after_by_id.get(old.id.as_str()).copied() else {
            issues.push(format!("条目丢失：原活跃条目 {} 未在整理后状态中找到", old.id));
            continue;
        };
        if new_item.is_active_unmerged() {
            still_active_count += 1;
            continue;
        }
        if let Some(target_id) = new_item
            .merged_into
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            // Follow merged_into chain checking for self-loops, cycles, dangling or inactive targets.
            let mut visited = HashSet::new();
            visited.insert(new_item.id.as_str());
            let mut cur_target = target_id;
            let mut valid = true;
            loop {
                if !visited.insert(cur_target) {
                    issues.push(format!(
                        "引用成环：条目 {} 的 merged_into 链存在循环（涉及 {cur_target}）",
                        old.id
                    ));
                    valid = false;
                    break;
                }
                let Some(target_item) = after_by_id.get(cur_target).copied() else {
                    issues.push(format!(
                        "悬空引用：条目 {} 的 merged_into 指向不存在的目标 {cur_target}",
                        old.id
                    ));
                    valid = false;
                    break;
                };
                if let Some(next_tid) = target_item
                    .merged_into
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    cur_target = next_tid;
                    continue;
                }
                if !target_item.is_active_unmerged() {
                    issues.push(format!(
                        "目标失效：条目 {} 的 merged_into 目标 {cur_target} 已过期或非活跃",
                        old.id
                    ));
                    valid = false;
                }
                break;
            }
            if valid {
                archived_with_provenance_count += 1;
            }
        } else {
            issues.push(format!(
                "条目异常失活：原活跃条目 {} 不再活跃且缺少 merged_into 溯源",
                old.id
            ));
        }
    }

    // (b) Pinned items must never be dropped, unpinned, archived, expired, or altered.
    let mut pinned_preserved_count = 0usize;
    for old in before.items.iter().filter(|it| it.pinned) {
        let Some(new_item) = after_by_id.get(old.id.as_str()).copied() else {
            issues.push(format!("置顶丢失：置顶条目 {} 被删除", old.id));
            continue;
        };
        let mut ok = true;
        if !new_item.pinned {
            issues.push(format!("置顶丢失：条目 {} 的置顶状态被取消", old.id));
            ok = false;
        }
        if new_item.is_merged() {
            issues.push(format!(
                "置顶被合并归档：置顶条目 {} 不得被 merged_into 归档",
                old.id
            ));
            ok = false;
        }
        if old.temporal_state != "expired" && new_item.temporal_state == "expired" {
            issues.push(format!("置顶被过期：置顶条目 {} 被标记为 expired", old.id));
            ok = false;
        }
        if new_item.content != old.content {
            issues.push(format!("置顶被改动：置顶条目 {} 的内容发生变化", old.id));
            ok = false;
        }
        if ok {
            pinned_preserved_count += 1;
        }
    }

    // (c) Inbound provenance references, non-empty target content, and time anchor bounds.
    let mut inbound: HashMap<&str, Vec<&MirageMemoryItem>> = HashMap::new();
    for item in &after.items {
        if let Some(tid) = item
            .merged_into
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            inbound.entry(tid).or_default().push(item);
        }
    }
    for (tid, sources) in inbound {
        let Some(target) = after_by_id.get(tid).copied() else {
            issues.push(format!("悬空目标：存在来源指向不存在的目标 {tid}"));
            continue;
        };
        if target.content.trim().is_empty() {
            issues.push(format!("目标内容为空：存活目标 {tid} 内容为空"));
        }
        let recorded: HashSet<&str> = target.merged_from.iter().map(String::as_str).collect();
        for src in &sources {
            if !recorded.contains(src.id.as_str()) {
                issues.push(format!(
                    "溯源缺失：目标 {tid} 的 merged_from 未记录来源 {}",
                    src.id
                ));
            }
        }
        let (expected_earliest, expected_latest) =
            sent_at_bounds(std::iter::once(target).chain(sources.iter().copied()));
        if let Some(exp_e) = expected_earliest.as_deref() {
            match target.earliest_sent_at.as_deref().map(str::trim) {
                Some(got) if !got.is_empty() && compare_time_anchor(got, exp_e).is_le() => {}
                _ => issues.push(format!(
                    "时间锚点丢失：目标 {tid} 缺少覆盖 {exp_e} 的 earliest_sent_at"
                )),
            }
        }
        if let Some(exp_l) = expected_latest.as_deref() {
            match target.latest_sent_at.as_deref().map(str::trim) {
                Some(got) if !got.is_empty() && compare_time_anchor(got, exp_l).is_ge() => {}
                _ => issues.push(format!(
                    "时间锚点丢失：目标 {tid} 缺少覆盖 {exp_l} 的 latest_sent_at"
                )),
            }
        }
    }

    ZeroLossReport {
        verified: issues.is_empty(),
        checked_active_before: before_active.len(),
        still_active_count,
        archived_with_provenance_count,
        pinned_preserved_count,
        issues,
    }
}

pub(crate) async fn run_sleep_consolidation(
    state: &AppState,
    dry_run: bool,
) -> Result<SleepConsolidationResult, String> {
    let started_at_ms = now_ms();
    if dry_run {
        let current = state.mirage_state.read().await.clone();
        let plan = build_sleep_consolidation_plan(&current, started_at_ms);
        let candidate = apply_sleep_consolidation_plan(&current, &plan, started_at_ms);
        let verification = verify_consolidation_zero_loss(&current, &candidate);
        return Ok(SleepConsolidationResult {
            applied: false,
            plan,
            verification,
        });
    }

    let cfg = state.config.read().await.plugins.clone();
    if cfg.is_plugin_disabled(PLUGIN_ID) {
        return Err(format!("插件 {PLUGIN_ID} 已停用，请在插件面板启用"));
    }
    let mut guard = state.mirage_state.write().await;
    let before = guard.clone();
    let mut plan = build_sleep_consolidation_plan(&before, started_at_ms);
    plan.dry_run = false;
    let mut candidate = apply_sleep_consolidation_plan(&before, &plan, started_at_ms);
    let verification = verify_consolidation_zero_loss(&before, &candidate);
    if !verification.verified {
        return Err(format!(
            "睡眠整理零丢失校验失败，已中止且未改动状态：{}",
            verification.issues.join("；")
        ));
    }

    let applied = !plan.clusters.is_empty();
    if applied {
        let finished_at_ms = now_ms();
        candidate.runs.insert(
            0,
            MirageRunRecord {
                id: next_id("sleep"),
                started_at_ms,
                finished_at_ms,
                mode: "sleep-consolidation".to_string(),
                model: "local-3tier".to_string(),
                scanned_nexus_msgs: 0,
                scanned_swarm_msgs: 0,
                scanned_rollout_sessions: 0,
                added: 0,
                updated: plan.clusters.len(),
                expired: 0,
                conflicts_resolved: plan.total_merged_sources,
                note: format!(
                    "三层睡眠整理完成：合并 {} 簇、归档 {} 条来源，零丢失校验通过（置顶保留 {} 条）",
                    plan.clusters.len(),
                    plan.total_merged_sources,
                    verification.pinned_preserved_count
                ),
            },
        );
        candidate.runs.truncate(MAX_RUNS);
        persist_mirage_state(&state.mirage_state_path, &candidate)?;
        maybe_sync_memory_md(state, &cfg, &candidate);
        *guard = candidate;
    }

    Ok(SleepConsolidationResult {
        applied,
        plan,
        verification,
    })
}

pub(crate) async fn run_consolidation_cycle(
    state: &AppState,
    force: bool,
    prefer_llm: bool,
) -> Result<bool, String> {
    let started_at_ms = now_ms();
    let cfg = state.config.read().await.plugins.clone();
    if cfg.is_plugin_disabled(PLUGIN_ID) {
        return Err(format!("插件 {PLUGIN_ID} 已停用，请在插件面板启用"));
    }
    let current = state.mirage_state.read().await.clone();
    let mut digest = collect_source_digest(state, &cfg).await;
    let cutoff = current.reset_at_ms;
    let allowed = |text: &str, ts: u64| {
        (cutoff == 0 || ts > cutoff) && !current.deleted_content.contains(&content_digest(text))
    };
    digest.legacy_memories.retain(|m| {
        !current.deleted_legacy_ids.contains(&m.id) && allowed(&m.content, m.created_at_ms)
    });
    digest.nexus_msgs.retain(|(_, text, ts)| allowed(text, *ts));
    digest.swarm_msgs.retain(|(_, text, ts)| allowed(text, *ts));
    digest
        .rollout_snippets
        .retain(|(_, text, ts)| allowed(text, *ts));
    digest
        .agent_signals
        .retain(|signal| allowed(&signal.excerpt, signal.latest_at_ms));

    if !force
        && current.last_dream_at_ms > 0
        && digest.watermark_ms <= current.last_source_watermark_ms
    {
        return Ok(false);
    }

    let target_model = if cfg.mirage.synthesis_provider != "magpie" {
        super::cli_synthesis::model_label(&cfg.mirage.synthesis_provider, &cfg.mirage.synthesis_cli_model)
    } else if !cfg.mirage.synthesis_model.trim().is_empty() {
        cfg.mirage.synthesis_model.trim().to_string()
    } else {
        digest.brain_model.clone()
    };

    let secret = cfg.magpie.magpie_token.clone();
    let cli_selected = cfg.mirage.synthesis_provider != "magpie";
    let llm_outcome = if prefer_llm && (cli_selected || !cfg.is_plugin_disabled("magpie")) {
        let current_ref = &current;
        let digest_ref = &digest;
        let config_ref = &cfg.mirage;
        // Explicit CLI choice never silently sends the private digest to Magpie.
        let fallback = if cli_selected { "" } else { digest.brain_model.as_str() };
        run_llm_with_fallback(&target_model, fallback, &secret, |model| async move {
            try_llm_synthesis(state, &model, current_ref, digest_ref, config_ref).await
        })
        .await
    } else {
        LlmSynthesisOutcome::skipped()
    };

    let finished_at_ms = now_ms();
    // Compare under the write lock after inference. An edit or reset always wins.
    let live = state.config.read().await;
    if live.plugins.is_plugin_disabled(PLUGIN_ID) || live.plugins.mirage != cfg.mirage {
        return Err("记忆配置已改变，已丢弃本轮旧结果".into());
    }
    let mut guard = state.mirage_state.write().await;
    if *guard != current {
        return Err("记忆已更新，已保留最新编辑。请重新运行巩固".into());
    }
    let mut next = current;
    next.cross_agent_brief.clear();
    apply_extraction_health(&mut next.extraction_health, &llm_outcome, finished_at_ms);
    let advance_watermark = llm_outcome.should_advance_watermark();
    let (mode, model_used, added, updated, expired, conflicts_resolved, note) =
        if let Some(llm) = llm_outcome.output {
            let (a, u, e, c, n) = apply_llm_output(&mut next, llm, finished_at_ms);
            let note = if let Some(primary_err) = llm_outcome.error {
                format!(
                    "主合成模型 {} 失败，已回退 {}（{}）；{n}",
                    llm_outcome.primary_model, llm_outcome.model_used, primary_err
                )
            } else {
                n
            };
            ("llm-synthesis".to_string(), llm_outcome.model_used, a, u, e, c, note)
        } else {
            let (a, u, e, c, n) =
                apply_local_heuristic_consolidation(&mut next, &digest, finished_at_ms);
            let note = if let Some(err) = llm_outcome.error {
                format!("LLM 合成失败（已回退本地启发归纳，未推进水位线：{err}）；{n}")
            } else {
                n
            };
            (
                "local-heuristic".to_string(),
                "local".to_string(),
                a,
                u,
                e,
                c,
                note,
            )
        };

    next.agent_signals = digest.agent_signals.clone();
    let local_brief = build_cross_agent_brief(&digest);
    if mode != "llm-synthesis" || next.cross_agent_brief.trim().is_empty() {
        next.cross_agent_brief = local_brief;
    }

    next.last_dream_at_ms = finished_at_ms;
    if advance_watermark {
        next.last_source_watermark_ms = digest.watermark_ms;
    }
    next.runs.insert(
        0,
        MirageRunRecord {
            id: next_id("run"),
            started_at_ms,
            finished_at_ms,
            mode,
            model: model_used,
            scanned_nexus_msgs: digest.nexus_msgs.len(),
            scanned_swarm_msgs: digest.swarm_msgs.len(),
            scanned_rollout_sessions: digest.scanned_rollout_sessions,
            added,
            updated,
            expired,
            conflicts_resolved,
            note,
        },
    );
    next.runs.truncate(MAX_RUNS);

    persist_mirage_state(&state.mirage_state_path, &next)?;
    maybe_sync_memory_md(state, &cfg, &next);
    *guard = next;
    Ok(true)
}

pub(crate) async fn run_dream_cycle(
    state: &AppState,
    force: bool,
    prefer_llm: bool,
) -> Result<bool, String> {
    run_consolidation_cycle(state, force, prefer_llm).await
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct SearchParams {
    query: String,
    scope: Option<String>,
    category: Option<String>,
    temporal_state: Option<String>,
    pinned_only: Option<bool>,
    limit: Option<usize>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct DreamNowParams {
    force: Option<bool>,
    prefer_llm: Option<bool>,
}

#[derive(Deserialize)]
#[serde(default)]
struct SleepConsolidateParams {
    #[serde(alias = "dryRun")]
    dry_run: bool,
}

impl Default for SleepConsolidateParams {
    fn default() -> Self {
        Self { dry_run: true }
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct SaveSummaryParams {
    summary_md: String,
    takeover_nexus: Option<bool>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct UpsertItemParams {
    id: Option<String>,
    category: String,
    content: String,
    temporal_state: Option<String>,
    scope: Option<String>,
    pinned: Option<bool>,
    confidence: Option<u8>,
    sources: Option<Vec<String>>,
    #[serde(alias = "sentAt")]
    sent_at: Option<String>,
    #[serde(alias = "timeZone")]
    time_zone: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct IdParams {
    id: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct SetAgentPoliciesParams {
    apply_agents: Option<Map<String, Value>>,
    source_agents: Option<Map<String, Value>>,
    default_for_custom: Option<bool>,
    takeover_nexus: Option<bool>,
    unified_memory: Option<bool>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct SetTuningParams {
    synthesis_model: Option<String>,
    synthesis_provider: Option<String>,
    synthesis_cli_path: Option<String>,
    synthesis_cli_model: Option<String>,
    auto_dream_minutes: Option<u64>,
    max_prompt_chars: Option<usize>,
    scan_agent_logs: Option<bool>,
    takeover_nexus: Option<bool>,
    unified_memory: Option<bool>,
    default_for_custom: Option<bool>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct PreviewPromptParams {
    target: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct ResetParams {
    clear_items: Option<bool>,
    clear_summary: Option<bool>,
    clear_runs: Option<bool>,
}

fn invoke<'a>(
    state: &'a AppState,
    _cfg: &'a PluginConfig,
    command: &'a str,
    params: Value,
) -> BoxFuture<'a, Result<Value, String>> {
    Box::pin(async move {
        match command {
            "state" => Ok(state_payload(state).await),
            "search" => {
                let args: SearchParams = decode(params)?;
                let guard = state.mirage_state.read().await;
                let hits = search_items_filtered(
                    &guard,
                    &args.query,
                    args.scope.as_deref(),
                    args.category.as_deref(),
                    args.temporal_state.as_deref(),
                    args.pinned_only.unwrap_or(false),
                    args.limit.unwrap_or(DEFAULT_SEARCH_LIMIT),
                );
                Ok(json!({ "query": args.query, "count": hits.len(), "hits": hits }))
            }
            "dreamNow" => {
                let args: DreamNowParams = decode(params)?;
                let _ = run_consolidation_cycle(
                    state,
                    args.force.unwrap_or(true),
                    args.prefer_llm.unwrap_or(true),
                )
                .await?;
                Ok(state_payload(state).await)
            }
            "sleepConsolidate" => {
                let args: SleepConsolidateParams = decode(params)?;
                let result = run_sleep_consolidation(state, args.dry_run).await?;
                let snapshot = state_payload(state).await;
                Ok(json!({
                    "applied": result.applied,
                    "plan": result.plan,
                    "verification": result.verification,
                    "state": snapshot,
                }))
            }
            "saveSummary" => {
                let args: SaveSummaryParams = decode(params)?;
                if let Some(takeover) = args.takeover_nexus {
                    let mut cfg_guard = state.config.write().await;
                    let mut next_cfg = cfg_guard.clone();
                    next_cfg.plugins.mirage.takeover_nexus = takeover;
                    persist_config(state, &next_cfg)?;
                    *cfg_guard = next_cfg;
                }
                let cfg = state.config.read().await.plugins.clone();
                let mut guard = state.mirage_state.write().await;
                guard.summary_md = args.summary_md.trim().to_string();
                guard.manual_summary = !guard.summary_md.is_empty();
                persist_mirage_state(&state.mirage_state_path, &guard)?;
                maybe_sync_memory_md(state, &cfg, &guard);
                drop(guard);
                Ok(state_payload(state).await)
            }
            "upsertItem" => {
                let args: UpsertItemParams = decode(params)?;
                let content = args.content.trim().to_string();
                if content.is_empty() {
                    return Err("记忆内容不能为空".to_string());
                }
                let now = now_ms();
                let cfg = state.config.read().await.plugins.clone();
                let mut guard = state.mirage_state.write().await;
                guard.deleted_content.remove(&content_digest(&content));
                let target_id = args
                    .id
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string);
                if let Some(existing) = target_id
                    .as_deref()
                    .and_then(|id| guard.items.iter_mut().find(|it| it.id == id))
                {
                    existing.category = normalize_category(&args.category);
                    existing.content = content;
                    if let Some(ts) = args.temporal_state.as_deref() {
                        existing.temporal_state = normalize_temporal(ts);
                    }
                    if let Some(sc) = args.scope.as_deref() {
                        existing.scope = normalize_scope(sc);
                    }
                    if let Some(pinned) = args.pinned {
                        existing.pinned = pinned;
                    }
                    if let Some(conf) = args.confidence {
                        existing.confidence = conf.min(100);
                    }
                    if let Some(sources) = args.sources {
                        if !sources.is_empty() {
                            existing.sources = sources;
                        }
                    }
                    if let Some(sent_at) = args.sent_at {
                        existing.sent_at = normalize_optional_field(Some(&sent_at));
                    }
                    if let Some(time_zone) = args.time_zone {
                        existing.time_zone = normalize_optional_field(Some(&time_zone));
                    }
                    existing.updated_at_ms = now;
                } else {
                    guard.items.insert(
                        0,
                        MirageMemoryItem {
                            id: target_id.unwrap_or_else(|| next_id(PLUGIN_ID)),
                            category: normalize_category(&args.category),
                            content,
                            temporal_state: normalize_temporal(
                                args.temporal_state.as_deref().unwrap_or("active"),
                            ),
                            scope: normalize_scope(args.scope.as_deref().unwrap_or("global")),
                            pinned: args.pinned.unwrap_or(false),
                            confidence: args.confidence.unwrap_or(95).min(100),
                            sources: args
                                .sources
                                .filter(|s| !s.is_empty())
                                .unwrap_or_else(|| vec!["manual".to_string()]),
                            legacy_id: None,
                            sent_at: normalize_optional_field(args.sent_at.as_deref()),
                            time_zone: normalize_optional_field(args.time_zone.as_deref()),
                            created_at_ms: now,
                            updated_at_ms: now,
                            ..Default::default()
                        },
                    );
                    sort_items(&mut guard.items);
                }
                guard.refresh_summary();
                persist_mirage_state(&state.mirage_state_path, &guard)?;
                maybe_sync_memory_md(state, &cfg, &guard);
                drop(guard);
                Ok(state_payload(state).await)
            }
            "deleteItem" => {
                let args: IdParams = decode(params)?;
                let cfg = state.config.read().await.plugins.clone();
                let mut guard = state.mirage_state.write().await;
                guard.forget(&args.id, false);
                persist_mirage_state(&state.mirage_state_path, &guard)?;
                maybe_sync_memory_md(state, &cfg, &guard);
                drop(guard);
                Ok(state_payload(state).await)
            }
            "togglePin" => {
                let args: IdParams = decode(params)?;
                let cfg = state.config.read().await.plugins.clone();
                let mut guard = state.mirage_state.write().await;
                let item = guard
                    .items
                    .iter_mut()
                    .find(|it| it.id == args.id)
                    .ok_or_else(|| "找不到对应的记忆条目".to_string())?;
                item.pinned = !item.pinned;
                item.updated_at_ms = now_ms();
                persist_mirage_state(&state.mirage_state_path, &guard)?;
                maybe_sync_memory_md(state, &cfg, &guard);
                drop(guard);
                Ok(state_payload(state).await)
            }
            "setAgentPolicies" => {
                let args: SetAgentPoliciesParams = decode(params)?;
                {
                    let mut cfg_guard = state.config.write().await;
                    let mut next_cfg = cfg_guard.clone();
                    if let Some(map) = args.apply_agents {
                        for (k, v) in map {
                            let canon = canonical_target_key(&k);
                            if canon.is_empty() {
                                continue;
                            }
                            let enabled = parse_bool_value(&v, &k)?;
                            next_cfg.plugins.mirage.apply_agents.insert(canon, enabled);
                        }
                    }
                    if let Some(map) = args.source_agents {
                        for (k, v) in map {
                            let canon = canonical_target_key(&k);
                            if canon.is_empty() {
                                continue;
                            }
                            let enabled = parse_bool_value(&v, &k)?;
                            next_cfg.plugins.mirage.source_agents.insert(canon, enabled);
                        }
                    }
                    if let Some(def) = args.default_for_custom {
                        next_cfg.plugins.mirage.default_for_custom = def;
                    }
                    if let Some(takeover) = args.takeover_nexus {
                        next_cfg.plugins.mirage.takeover_nexus = takeover;
                    }
                    if let Some(unified) = args.unified_memory {
                        next_cfg.plugins.mirage.unified_memory = unified;
                    }
                    if !state.config_path.as_os_str().is_empty() {
                        persist_config(state, &next_cfg)?;
                    }
                    *cfg_guard = next_cfg;
                }
                let cfg = state.config.read().await.plugins.clone();
                let guard = state.mirage_state.read().await;
                maybe_sync_memory_md(state, &cfg, &guard);
                drop(guard);
                Ok(state_payload(state).await)
            }
            "setTuning" => {
                let args: SetTuningParams = decode(params)?;
                let mut model_changed = false;
                {
                    let mut cfg_guard = state.config.write().await;
                    let mut next_cfg = cfg_guard.clone();
                    let r = &mut next_cfg.plugins.mirage;
                    if let Some(provider) = args.synthesis_provider {
                        let next = super::cli_synthesis::normalize_provider(&json!(provider))?;
                        model_changed |= next != r.synthesis_provider;
                        r.synthesis_provider = next;
                    }
                    if let Some(path) = args.synthesis_cli_path {
                        let next = super::cli_synthesis::parse_text(&json!(path), 4096)?;
                        model_changed |= next != r.synthesis_cli_path;
                        r.synthesis_cli_path = next;
                    }
                    if let Some(model) = args.synthesis_cli_model {
                        let next = super::cli_synthesis::parse_text(&json!(model), 200)?;
                        model_changed |= next != r.synthesis_cli_model;
                        r.synthesis_cli_model = next;
                    }
                    if let Some(model) = args.synthesis_model {
                        if model.len() > 200 {
                            return Err("合成模型名称过长".to_string());
                        }
                        let trimmed = model.trim().to_string();
                        if trimmed != r.synthesis_model {
                            model_changed = true;
                        }
                        r.synthesis_model = trimmed;
                    }
                    if let Some(minutes) = args.auto_dream_minutes {
                        if minutes > 1440 {
                            return Err("自动做梦间隔不能超过 1440 分钟".to_string());
                        }
                        r.auto_dream_minutes = minutes;
                        DREAM_SCHEDULE_WAKE.notify_one();
                    }
                    if let Some(chars) = args.max_prompt_chars {
                        if !(400..=16000).contains(&chars) {
                            return Err("注入字符预算应在 400 至 16000 之间".to_string());
                        }
                        r.max_prompt_chars = chars;
                    }
                    if let Some(scan) = args.scan_agent_logs {
                        r.scan_agent_logs = scan;
                    }
                    if let Some(takeover) = args.takeover_nexus {
                        r.takeover_nexus = takeover;
                    }
                    if let Some(unified) = args.unified_memory {
                        r.unified_memory = unified;
                    }
                    if let Some(def) = args.default_for_custom {
                        r.default_for_custom = def;
                    }
                    if !state.config_path.as_os_str().is_empty() {
                        persist_config(state, &next_cfg)?;
                    }
                    *cfg_guard = next_cfg;
                }
                let cfg = state.config.read().await.plugins.clone();
                if model_changed {
                    let mut guard = state.mirage_state.write().await;
                    guard.extraction_health = MirageExtractionHealth::default();
                    persist_mirage_state(&state.mirage_state_path, &guard)?;
                    maybe_sync_memory_md(state, &cfg, &guard);
                } else {
                    let guard = state.mirage_state.read().await;
                    maybe_sync_memory_md(state, &cfg, &guard);
                }
                Ok(state_payload(state).await)
            }
            "previewPrompt" => {
                let args: PreviewPromptParams = decode(params)?;
                let target = if args.target.trim().is_empty() {
                    "nexus"
                } else {
                    args.target.trim()
                };
                let canon = canonical_target_key(target);
                let cfg = state.config.read().await.plugins.clone();
                let mirage = state.mirage_state.read().await.clone();
                let enabled = is_enabled_for_target(&cfg, &canon);
                let prompt = render_memory_block(&cfg, &mirage, &canon).unwrap_or_default();
                let injection_mode = builtin_targets()
                    .into_iter()
                    .find(|(k, _, _, _)| *k == canon)
                    .map(|(_, _, _, mode)| mode)
                    .unwrap_or("prompt-context-prefix");
                Ok(json!({
                    "target": target,
                    "canonical_target": canon,
                    "enabled": enabled,
                    "injection_mode": injection_mode,
                    "chars": prompt.chars().count(),
                    "prompt": prompt,
                }))
            }
            "importLegacy" => {
                let legacy = state.stella_state.read().await.memories.clone();
                let cfg = state.config.read().await.plugins.clone();
                let now = now_ms();
                let mut guard = state.mirage_state.write().await;
                let added = import_legacy_into_state(&mut guard, &legacy);
                if !guard.manual_summary
                    && guard.summary_md.trim().is_empty()
                    && !guard.items.is_empty()
                {
                    guard.summary_md = build_local_summary(&guard.items);
                }
                guard.takeover_migrated = true;
                guard.runs.insert(
                    0,
                    MirageRunRecord {
                        id: next_id("import"),
                        started_at_ms: now,
                        finished_at_ms: now_ms(),
                        mode: "legacy-import".to_string(),
                        model: "local".to_string(),
                        scanned_nexus_msgs: 0,
                        scanned_swarm_msgs: 0,
                        scanned_rollout_sessions: 0,
                        added,
                        updated: 0,
                        expired: 0,
                        conflicts_resolved: 0,
                        note: format!("从旧版 Stella 记忆导入 {added} 条新条目"),
                    },
                );
                guard.runs.truncate(MAX_RUNS);
                persist_mirage_state(&state.mirage_state_path, &guard)?;
                maybe_sync_memory_md(state, &cfg, &guard);
                drop(guard);
                Ok(state_payload(state).await)
            }
            "reset" => {
                let args: ResetParams = decode(params)?;
                let cfg = state.config.read().await.plugins.clone();
                let mut guard = state.mirage_state.write().await;
                if args.clear_items.unwrap_or(false) {
                    guard.items.clear();
                    guard.reset_at_ms = now_ms();
                    guard.last_source_watermark_ms = guard.reset_at_ms;
                    guard.deleted_content.clear();
                    guard.deleted_legacy_ids.clear();
                    guard.cross_agent_brief.clear();
                    guard.agent_signals.clear();
                    guard.refresh_summary();
                }
                if args.clear_summary.unwrap_or(false) {
                    guard.summary_md.clear();
                    guard.manual_summary = false;
                }
                if args.clear_runs.unwrap_or(false) {
                    guard.runs.clear();
                }
                persist_mirage_state(&state.mirage_state_path, &guard)?;
                maybe_sync_memory_md(state, &cfg, &guard);
                drop(guard);
                Ok(state_payload(state).await)
            }
            _ => Err("Mirage 没有此命令".to_string()),
        }
    })
}

fn background(app: AppHandle, _cfg: PluginConfig) -> BoxFuture<'static, ()> {
    Box::pin(async move {
        // Delay first background check slightly so startup stays crisp.
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_secs(90)) => {}
            _ = DREAM_SCHEDULE_WAKE.notified() => {}
        }
        loop {
            let state = app.state::<AppState>();
            let minutes = {
                let cfg = state.config.read().await;
                if cfg.plugins.is_plugin_disabled(PLUGIN_ID) {
                    0
                } else {
                    cfg.plugins.mirage.auto_dream_minutes
                }
            };
            if minutes == 0 {
                DREAM_SCHEDULE_WAKE.notified().await;
                continue;
            }
            if let Ok(true) = run_consolidation_cycle(&state, false, true).await {
                let payload = state_payload(&state).await;
                let _ = app.emit(EVENT_UPDATED, payload);
            }
            let interval = Duration::from_secs(minutes.saturating_mul(60));
            tokio::select! {
                _ = tokio::time::sleep(interval) => {}
                _ = DREAM_SCHEDULE_WAKE.notified() => {}
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::{invoke as plugin_invoke, tests::state as test_state};

    #[test]
    fn config_defaults_and_patch_validation() {
        let mut cfg = PluginConfig::default();
        assert!(is_taking_over_stella(&cfg));
        assert_eq!(canonical_target_key(" Stella "), "nexus");
        assert_eq!(canonical_target_key("GALAXIA"), "swarm");
        assert!(is_enabled_for_target(&cfg, "nexus"));
        assert!(!is_enabled_for_target(&cfg, "galaxia"));
        assert!(!is_enabled_for_target(&cfg, "antigravity"));
        assert!(!is_enabled_for_target(&cfg, "custom:omp"));
        assert!(!is_enabled_for_target(&cfg, "my-custom-cli"));

        PLUGIN
            .update(
                &mut cfg,
                None,
                Some(json!({
                    "takeover_nexus": "false",
                    "auto_dream_minutes": 45,
                    "max_prompt_chars": 2400,
                    "default_for_custom": "true",
                    "apply_agents": { "antigravity": true, "custom:omp": false }
                })),
            )
            .unwrap();
        assert!(!is_taking_over_stella(&cfg));
        assert!(is_enabled_for_target(&cfg, "agy"));
        assert!(!is_enabled_for_target(&cfg, "omp"));
        assert!(is_enabled_for_target(&cfg, "my-custom-cli"));

        for bad in [
            json!({"auto_dream_minutes": 9999}),
            json!({"max_prompt_chars": 100}),
            json!({"unknown_field": 1}),
            json!({"takeover_nexus": "maybe"}),
        ] {
            assert!(PLUGIN.update(&mut cfg, None, Some(bad)).is_err());
        }
    }

    #[test]
    fn strip_and_render_respect_policies_expiry_and_budget() {
        let mut cfg = PluginConfig::default();
        cfg.mirage.apply_agents.insert("claude".into(), true);
        cfg.mirage.apply_agents.insert("codex".into(), true);
        cfg.mirage.max_prompt_chars = 520;
        let mirage = MirageState {
            summary_md: "用户偏好中文结论先行，前端直接写，Rust 后端注重测试覆盖。".to_string(),
            items: vec![
                MirageMemoryItem {
                    id: "1".into(),
                    category: "constraint".into(),
                    content: "所有结论必须核实一手来源。".into(),
                    temporal_state: "active".into(),
                    pinned: true,
                    confidence: 98,
                    sources: vec!["nexus".into()],
                    ..Default::default()
                },
                MirageMemoryItem {
                    id: "2".into(),
                    category: "timeline".into(),
                    content: "已过期行程条目不应注入。".into(),
                    temporal_state: "expired".into(),
                    pinned: false,
                    confidence: 80,
                    sources: vec!["nexus".into()],
                    ..Default::default()
                },
            ],
            ..Default::default()
        };

        let rendered = render_memory_block(&cfg, &mirage, "claude").unwrap();
        assert!(rendered.contains("<mirage_memory target=\"claude\" mode=\"unified\">"));
        assert!(rendered.contains("所有结论必须核实一手来源"));
        assert!(!rendered.contains("已过期行程条目不应注入"));
        assert!(rendered.chars().count() <= 520);

        // Brief visibility is independent of shared memory injection.
        let mut cross_state = mirage.clone();
        cross_state.cross_agent_brief = "- [codex] 刚完成 Rust 插件后端测试".to_string();
        cross_state.items.push(MirageMemoryItem {
            id: "3".into(),
            category: "project".into(),
            content: "跨 Agent 共享架构结论".into(),
            temporal_state: "active".into(),
            scope: "global".into(),
            pinned: false,
            confidence: 90,
            sources: vec!["codex".into()],
            ..Default::default()
        });
        cfg.mirage.max_prompt_chars = 2400;
        let unified_claude = render_memory_block(&cfg, &cross_state, "claude").unwrap();
        assert!(unified_claude.contains("跨 Agent 近期交接上下文"));
        assert!(unified_claude.contains("跨 Agent 共享架构结论"));
        cfg.mirage.unified_memory = false;
        let without_brief = render_memory_block(&cfg, &cross_state, "claude").unwrap();
        assert!(without_brief.contains("mode=\"unified\""));
        assert!(!without_brief.contains("跨 Agent 近期交接上下文"));
        assert!(without_brief.contains("跨 Agent 共享架构结论"));
        cfg.mirage.unified_memory = true;

        // Stripping injected block prevents memory feedback loops.
        let combined = prepend_prompt_memory("帮我检查 cargo test", Some(&rendered));
        assert_eq!(
            strip_injected_memory_blocks(&combined),
            "帮我检查 cargo test"
        );
        let legacy = "<rolllog_dreaming_memory target=\"codex\">旧注入</rolllog_dreaming_memory>";
        assert_eq!(
            strip_injected_memory_blocks(&format!("{legacy}{rendered}\n保留")),
            "保留"
        );
        assert_eq!(
            strip_injected_memory_blocks(&format!("保留<mirage_memory>{legacy}未闭合")),
            format!("保留<mirage_memory>{legacy}未闭合")
        );
        for user in ["请解释 <lumen_state> 的作用", "代码 <mirage_memory>示例</mirage_memory>", "<lumen_state cwd=\"x\">未闭合"] {
            assert_eq!(strip_injected_memory_blocks(user), user);
            assert_eq!(strip_injected_memory_blocks(&prepend_prompt_memory(user, Some(&rendered))), user);
        }

        // Disabling a single agent stops injection for that agent only.
        cfg.mirage.apply_agents.insert("claude".into(), false);
        assert!(render_memory_block(&cfg, &mirage, "claude").is_none());
        assert!(render_memory_block(&cfg, &mirage, "codex").is_some());

        // Disabling the plugin stops injection everywhere and releases Stella takeover.
        cfg.set_plugin_disabled_for_test(PLUGIN_ID);
        assert!(!is_taking_over_stella(&cfg));
        assert!(render_memory_block(&cfg, &mirage, "codex").is_none());
    }

    #[test]
    fn partial_synthesis_preserves_items_and_manual_summary() {
        let mut data = MirageState {
            manual_summary: true,
            summary_md: "手写".into(),
            ..Default::default()
        };
        for i in 0..85 {
            data.items.push(MirageMemoryItem {
                id: i.to_string(),
                pinned: i != 0,
                content: format!("记忆{i}"),
                ..Default::default()
            });
        }
        for delta in [
            json!({}),
            json!({"summary_md":"自动","items":[{"id":"1","content":"覆盖置顶"},{"id":"0","content":"修订"}]}),
        ] {
            apply_llm_output(&mut data, serde_json::from_value(delta).unwrap(), 42);
        }
        assert_eq!(data.items.len(), 85);
        assert!(data
            .items
            .iter()
            .any(|i| i.id == "0" && i.content == "修订"));
        assert!(data
            .items
            .iter()
            .any(|i| i.id == "1" && i.content == "记忆1"));
        apply_local_heuristic_consolidation(&mut data, &SourceDigest::default(), 44);
        assert_eq!(data.items.len(), 85);
        assert_eq!(data.summary_md, "手写");
    }

    #[tokio::test]
    async fn edit_during_scan_wins_over_stale_result() {
        let state = test_state();
        state.config.write().await.plugins.mirage.scan_agent_logs = false;
        let lock = state.stella_state.write().await;
        let cycle = run_consolidation_cycle(&state, true, false);
        tokio::pin!(cycle);
        assert!(futures_util::poll!(&mut cycle).is_pending());
        state.mirage_state.write().await.summary_md = "新编辑".into();
        drop(lock);
        assert!(cycle.await.unwrap_err().contains("已保留最新编辑"));
        assert_eq!(state.mirage_state.read().await.summary_md, "新编辑");
    }

    #[tokio::test]
    async fn delete_and_reset_survive_another_cycle() {
        let state = test_state();
        state.config.write().await.plugins.mirage.scan_agent_logs = false;
        state.stella_state.write().await.memories.push(StellaMemory {
            id: "old".into(),
            tag: "fact".into(),
            content: "旧条目".into(),
            pinned: false,
            created_at_ms: 12,
        });
        run_consolidation_cycle(&state, true, false).await.unwrap();
        let data = state.mirage_state.read().await.clone();
        assert_eq!(data.last_source_watermark_ms, 12);
        assert!(data.summary_md.contains("旧条目"));
        plugin_invoke(
            &state,
            PLUGIN_ID,
            "deleteItem",
            json!({"id":data.items[0].id}),
        )
        .await
        .unwrap();
        run_consolidation_cycle(&state, true, false).await.unwrap();
        assert!(state.mirage_state.read().await.items.is_empty());
        assert!(state.mirage_state.read().await.summary_md.is_empty());
        state.mirage_state.write().await.cross_agent_brief = "旧简报".into();
        plugin_invoke(
            &state,
            PLUGIN_ID,
            "reset",
            json!({"clear_items":true,"clear_summary":true}),
        )
        .await
        .unwrap();
        run_consolidation_cycle(&state, true, false).await.unwrap();
        let data = state.mirage_state.read().await;
        assert!(data.items.is_empty() && data.cross_agent_brief.is_empty());
    }

    #[tokio::test]
    async fn consolidation_cycle_preserves_pinned_and_imports_legacy() {
        let state = test_state();
        {
            let mut nexus = state.stella_state.write().await;
            nexus.memories.push(StellaMemory {
                id: "legacy-1".into(),
                tag: "偏好".into(),
                content: "默认使用中文短句汇报".into(),
                pinned: true,
                created_at_ms: 1000,
            });
            nexus.messages.push(crate::models::StellaMessage {
                id: "m1".into(),
                role: "user".into(),
                content: "记住以后所有批量脚本必须保留回滚逻辑".into(),
                timestamp_ms: 2000,
                ..Default::default()
            });
        }
        {
            let mut cfg = state.config.write().await;
            cfg.plugins.mirage.scan_agent_logs = false;
        }
        let res = plugin_invoke(
            &state,
            PLUGIN_ID,
            "dreamNow",
            json!({"force": true, "prefer_llm": false}),
        )
        .await
        .unwrap();
        assert_eq!(res["runs"][0]["mode"], "local-heuristic");
        let items = res["items"].as_array().unwrap();
        assert!(items
            .iter()
            .any(|it| it["content"] == "默认使用中文短句汇报" && it["pinned"] == true));
        assert!(items
            .iter()
            .any(|it| it["content"].as_str().unwrap_or("").contains("回滚逻辑")));
        let search = plugin_invoke(
            &state,
            PLUGIN_ID,
            "search",
            json!({"query": "中文汇报", "pinned_only": true, "limit": 1}),
        )
        .await
        .unwrap();
        assert_eq!(search["query"], "中文汇报");
        assert_eq!(search["count"], 1);
        assert_eq!(search["hits"][0]["item"]["legacy_id"], "legacy-1");
        assert!(search["hits"][0]["item"]["id"]
            .as_str()
            .unwrap()
            .starts_with("mirage-"));
        assert!(search["hits"][0]["matched_terms"]
            .as_array()
            .unwrap()
            .contains(&json!("中文")));
        assert!(search["hits"][0]["score"].as_f64().unwrap() > 0.0);

        let after_policy = plugin_invoke(
            &state,
            PLUGIN_ID,
            "setAgentPolicies",
            json!({"apply_agents": {"codex": false}, "takeover_nexus": false}),
        )
        .await
        .unwrap();
        assert_eq!(after_policy["takeover_nexus"], false);
        assert_eq!(after_policy["apply_agents"]["codex"], false);

        let preview = plugin_invoke(
            &state,
            PLUGIN_ID,
            "previewPrompt",
            json!({"target": "codex"}),
        )
        .await
        .unwrap();
        assert_eq!(preview["enabled"], false);
        assert_eq!(preview["prompt"], "");
    }

    fn memory(id: &str, content: &str) -> MirageMemoryItem {
        MirageMemoryItem {
            id: id.into(),
            content: content.into(),
            category: "fact".into(),
            scope: "global".into(),
            temporal_state: "active".into(),
            ..Default::default()
        }
    }

    #[test]
    fn search_mixed_cjk_and_latin_bm25_ranking() {
        assert_eq!(
            tokenize_mixed("Rust_SRC_42 㐀字,かな カナ"),
            [
                "rust", "src", "42", "㐀", "㐀字", "字", "か", "かな", "な", "カ", "カナ", "ナ"
            ]
        );
        let state = MirageState {
            items: vec![
                memory("scattered", "Rust 汇 文 中 报"),
                memory("phrase", "Rust 默认使用中文短句汇报"),
                memory("english", "cargo test"),
                memory("unrelated", "gardening"),
            ],
            ..Default::default()
        };
        for query in ["中文汇报", "RUST 中文汇报"] {
            let hits = search_items(&state, query, None, None, None, 0);
            assert_eq!(hits.len(), 2);
            assert_eq!(hits[0].item.id, "phrase");
            assert_eq!(hits[1].item.id, "scattered");
            assert!(hits[0].score > hits[1].score);
            assert!(hits[0].matched_terms.contains(&"中文".into()));
            assert!(hits[0].matched_terms.contains(&"汇报".into()));
            assert!(!hits[1].matched_terms.contains(&"中文".into()));
        }
        let english = search_items(&state, "CARGO_test cargo", None, None, None, 0);
        assert_eq!(english.len(), 1);
        assert_eq!(english[0].item.id, "english");
        assert_eq!(english[0].matched_terms, ["cargo", "test"]);
        assert!(search_items(&state, "---", None, None, None, 0).is_empty());

        let fields = MirageState {
            items: vec![
                MirageMemoryItem {
                    category: "preference".into(),
                    ..memory("category", "notes")
                },
                MirageMemoryItem {
                    scope: "preference".into(),
                    ..memory("scope", "notes")
                },
                MirageMemoryItem {
                    sources: vec!["preference".into()],
                    ..memory("source", "notes")
                },
                memory("content", "preference"),
            ],
            ..Default::default()
        };
        let hits = search_items(&fields, "preference", None, None, None, 8);
        let ids: Vec<_> = hits.iter().map(|hit| hit.item.id.as_str()).collect();
        assert_eq!(ids, ["content", "category", "scope", "source"]);
        assert_eq!(
            search_items(&fields, "偏好", None, None, None, 8)[0]
                .item
                .id,
            "category"
        );
    }

    #[test]
    fn search_boosts_pinned_confidence_and_recency() {
        let now = now_ms();
        let state = MirageState {
            items: vec![
                MirageMemoryItem {
                    confidence: 255,
                    updated_at_ms: now,
                    ..memory("confident", "notes")
                },
                MirageMemoryItem {
                    pinned: true,
                    confidence: 100,
                    updated_at_ms: now,
                    ..memory("pinned", "notes")
                },
                MirageMemoryItem {
                    created_at_ms: now,
                    ..memory("recent", "notes")
                },
                MirageMemoryItem {
                    updated_at_ms: now - 30 * 86_400_000,
                    ..memory("old", "notes")
                },
                MirageMemoryItem {
                    pinned: true,
                    ..memory("unrelated", "apples")
                },
            ],
            ..Default::default()
        };
        let hits = search_items(&state, "notes", None, None, None, 8);
        let ids: Vec<_> = hits.iter().map(|hit| hit.item.id.as_str()).collect();
        assert_eq!(ids, ["pinned", "confident", "recent", "old"]);
        let browse = search_items(&state, " \t ", None, None, None, 0);
        assert_eq!(browse[0].score, 0.8);
        assert_eq!(browse[1].score, 0.45);
        assert!(browse.iter().all(|hit| hit.matched_terms.is_empty()));
        let old = browse.iter().find(|hit| hit.item.id == "old").unwrap();
        assert_eq!(old.score, 0.125);

        let state = MirageState {
            items: vec![memory("entry", "notes"); 40],
            ..Default::default()
        };
        assert_eq!(search_items(&state, "", None, None, None, 0).len(), 8);
        assert_eq!(
            search_items(&state, "", None, None, None, usize::MAX).len(),
            30
        );
    }

    #[test]
    fn search_filters_scope_category_temporal_and_pinned_only() {
        let state = MirageState {
            items: vec![
                memory("shared", "notes"),
                MirageMemoryItem {
                    scope: "codex".into(),
                    category: "project".into(),
                    pinned: true,
                    ..memory("codex", "notes")
                },
                MirageMemoryItem {
                    scope: "claude".into(),
                    category: "project".into(),
                    temporal_state: "completed".into(),
                    ..memory("claude", "notes")
                },
                MirageMemoryItem {
                    scope: "codex".into(),
                    category: "project".into(),
                    temporal_state: "expired".into(),
                    pinned: true,
                    ..memory("expired", "notes")
                },
                MirageMemoryItem {
                    scope: "nexus".into(),
                    ..memory("stella", "notes")
                },
            ],
            ..Default::default()
        };
        let filter = |scope, category, temporal, pinned| {
            let mut ids: Vec<_> =
                search_items_filtered(&state, "notes", scope, category, temporal, pinned, 30)
                    .into_iter()
                    .map(|hit| hit.item.id)
                    .collect();
            ids.sort();
            ids
        };
        assert_eq!(
            filter(None, None, None, false),
            ["claude", "codex", "shared", "stella"]
        );
        assert_eq!(filter(Some("GLOBAL"), None, None, false), ["shared"]);
        assert_eq!(filter(Some("codex"), Some("项目"), None, true), ["codex"]);
        assert_eq!(
            filter(Some("scoped"), Some("all"), None, false),
            ["claude", "codex", "stella"]
        );
        assert_eq!(filter(Some("stella"), None, None, false), ["stella"]);
        assert_eq!(filter(None, None, Some("done"), false), ["claude"]);
        assert_eq!(filter(None, None, Some("stale"), true), ["expired"]);
        assert_eq!(
            filter(Some("codex"), None, Some("all"), true),
            ["codex", "expired"]
        );
    }

    struct TestDirectory(PathBuf);

    impl TestDirectory {
        fn new() -> Self {
            let path =
                std::env::temp_dir().join(format!("{}-{}", next_id(PLUGIN_ID), std::process::id()));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            for name in LEGACY_STATE_FILES.iter().copied().chain(["mirage.json"]) {
                let _ = fs::remove_file(self.0.join(name));
            }
            let _ = fs::remove_dir(&self.0);
        }
    }

    #[test]
    fn search_from_disk_migrates_legacy_file() {
        let dir = TestDirectory::new();
        let config = dir.0.join("config.json");
        let path = dir.0.join("mirage.json");
        let state = MirageState {
            manual_summary: true,
            summary_md: "手写摘要".into(),
            deleted_legacy_ids: ["removed".to_string()].into(),
            items: vec![memory("dream-old", "prior work")],
            ..Default::default()
        };
        fs::write(dir.0.join("rolllog_dreaming.json"), b"broken").unwrap();
        let legacy = dir.0.join("rolllog-dreaming.json");
        fs::write(&legacy, serde_json::to_vec(&state).unwrap()).unwrap();
        fs::write(
            dir.0.join("dreaming.json"),
            br#"{"summary_md":"lower priority"}"#,
        )
        .unwrap();
        assert_eq!(resolve_mirage_path(&config), path);
        assert_eq!(resolve_mirage_path(&dir.0), path);
        assert_eq!(
            resolve_mirage_path(&dir.0.join("new")),
            dir.0.join("new/mirage.json")
        );
        assert!(!path.exists());
        assert_eq!(
            search_from_disk(&config, "work", None, None, 8)[0].item.id,
            "dream-old"
        );
        assert_eq!(
            parse_persisted_state(&fs::read(&path).unwrap()).unwrap(),
            state
        );
        fs::write(legacy, b"{}").unwrap();
        assert_eq!(migrate_legacy_state_if_needed(&config), path);
        assert_eq!(load_persisted_state(&path, &[]), state);

        let dir = TestDirectory::new();
        let path = resolve_mirage_path(&dir.0);
        let imported = load_persisted_state(
            &path,
            &[StellaMemory {
                id: "legacy-static".into(),
                tag: "偏好".into(),
                content: "旧静态记忆".into(),
                pinned: true,
                created_at_ms: 1000,
            }],
        );
        assert!(imported.takeover_migrated);
        assert!(imported.items[0].id.starts_with("mirage-"));
        assert_eq!(load_persisted_state(&path, &[]), imported);
    }

    #[test]
    fn stella_memory_brief_and_explicit_recall_are_bounded_and_scoped() {
        let cfg=PluginConfig::default();
        let state=MirageState {
            summary_md:"简短稳定结论".into(),
            cross_agent_brief:"不要自动注入的跨代理历史".into(),
            items:vec![
                MirageMemoryItem{pinned:true,..memory("pin","短答偏好")},
                MirageMemoryItem{scope:"stella".into(),..memory("long",&format!("Astrism {}详细尾部","背景".repeat(80)))},
                MirageMemoryItem{scope:"codex".into(),..memory("private","Astrism 私有工作")},
                MirageMemoryItem{temporal_state:"expired".into(),..memory("old","Astrism 过期数据")},
            ],..Default::default()
        };
        let index=stella_context_index(&cfg,&state);
        assert!(index.contains("简短稳定结论") && index.contains("短答偏好"));
        assert!(!index.contains("详细尾部") && !index.contains("私有工作") && !index.contains("跨代理历史"));
        assert!(index.chars().count()<=1600);
        assert!(stella_recall(&state,"",3).is_empty());
        let hits=stella_recall(&state,"Astrism",99);
        assert_eq!(hits.len(),1);
        assert_eq!(hits[0].item.id,"long");
        assert!(hits[0].item.content.contains("详细尾部"));
    }

    #[test]
    fn stella_index_and_recall_share_canonical_scope_and_exclusions() {
        let mut cfg = PluginConfig::default();
        let mut state = MirageState::default();
        for scope in ["global", "stella", "nexus", "hub", "orchestrator", "codex", "swarm"] {
            state.items.push(MirageMemoryItem {
                scope: scope.into(),
                ..memory(scope, &format!("lookup {scope} item"))
            });
        }
        state.items.push(MirageMemoryItem {
            scope: "nexus".into(),
            merged_into: Some("stella".into()),
            ..memory("merged", "lookup merged item")
        });
        let index = stella_context_index(&cfg, &state);
        for scope in ["global", "stella", "nexus", "hub", "orchestrator"] {
            assert!(index.contains(&format!("lookup {scope} item")));
            assert!(stella_recall(&state, scope, 3).iter().any(|hit| hit.item.id == scope));
        }
        for excluded in ["codex", "swarm", "merged"] {
            assert!(!index.contains(excluded));
            assert!(stella_recall(&state, excluded, 3).is_empty());
        }
        assert_eq!(stella_recall(&state, "lookup", 100).len(), 3);
        cfg.mirage.apply_agents.insert("nexus".into(), false);
        assert!(stella_context_index(&cfg, &state).is_empty());
    }

    #[test]
    fn build_query_aware_prompt_merges_relevant_and_pinned() {
        let dir = TestDirectory::new();
        let state = MirageState {
            summary_md: "手写摘要".into(),
            cross_agent_brief: "交接消息".into(),
            items: vec![
                memory("global", "中文短句汇报"),
                MirageMemoryItem {
                    scope: "codex".into(),
                    pinned: true,
                    ..memory("codex", "中文汇报格式")
                },
                MirageMemoryItem {
                    pinned: true,
                    ..memory("pin", "核实来源")
                },
                MirageMemoryItem {
                    scope: "claude".into(),
                    pinned: true,
                    ..memory("other", "中文汇报机密")
                },
                MirageMemoryItem {
                    temporal_state: "expired".into(),
                    pinned: true,
                    ..memory("expired", "中文汇报过期")
                },
                memory("cwd", "Astrism workspace"),
                memory("noise", "unrelated content"),
            ],
            ..Default::default()
        };
        let _ = dir;
        let mut cfg = PluginConfig::default();
        cfg.mirage.apply_agents.insert("codex".into(), true);
        let build = |cfg: &PluginConfig, query| {
            build_query_aware_prompt(cfg, &state, "codex", query, Some(r"D:\code\Astrism\"))
        };
        let prompt = build(&cfg, Some("中文汇报")).unwrap();
        assert!(prompt.starts_with("<mirage_memory target=\"codex\" mode=\"unified\">"));
        for text in [
            "手写摘要",
            "交接消息",
            "中文短句汇报",
            "Astrism workspace",
            "核实来源",
        ] {
            assert!(prompt.contains(text), "missing {text}");
        }
        for text in ["中文汇报机密", "中文汇报过期", "unrelated content"] {
            assert!(!prompt.contains(text), "unexpected {text}");
        }
        assert_eq!(prompt.matches("中文汇报格式").count(), 1);
        assert!(prompt.contains("[相关][置顶][专属]"));
        assert!(prompt.find("[相关]").unwrap() < prompt.find("核实来源").unwrap());
        assert_eq!(
            build(&cfg, None),
            render_memory_block(&cfg, &state, "codex")
        );
        assert_eq!(build(&cfg, Some("  ")), build(&cfg, None));

        cfg.mirage.max_prompt_chars = 400;
        cfg.mirage.unified_memory = false;
        let prompt = build(&cfg, Some("中文汇报")).unwrap();
        assert!(prompt.chars().count() <= 400);
        assert!(prompt.contains("核实来源"));
        assert!(!prompt.contains("交接消息"));
        cfg.mirage.max_prompt_chars = 100;
        assert!(build(&cfg, Some("中文汇报")).is_none_or(|p| p.chars().count() <= 100));
        cfg.mirage.apply_agents.insert("codex".into(), false);
        assert!(build(&cfg, Some("中文汇报")).is_none());
    }

    #[test]
    fn source_time_anchors_and_legacy_compat_distinguish_event_from_saved_at() {
        // Legacy JSON without new fields deserializes cleanly.
        let legacy: MirageMemoryItem = serde_json::from_value(json!({
            "id": "old-1",
            "category": "fact",
            "content": "旧格式记忆",
            "temporal_state": "active",
            "created_at_ms": 1_700_000_000_000u64,
            "updated_at_ms": 1_700_000_050_000u64
        }))
        .unwrap();
        assert!(legacy.sent_at.is_none());
        assert!(legacy.time_zone.is_none());
        assert!(legacy.merged_into.is_none());
        assert!(legacy.merged_from.is_empty());

        // camelCase aliases work for input.
        let anchored: MirageMemoryItem = serde_json::from_value(json!({
            "id": "new-1",
            "category": "timeline",
            "content": "发布 v0.2 计划",
            "temporal_state": "planned",
            "sentAt": "2026-12-20T09:30:00+08:00",
            "timeZone": "+08:00",
            "mergedInto": "target-1",
            "mergedFrom": ["src-a"],
            "earliestSentAt": "2026-12-19T08:00:00+08:00",
            "latestSentAt": "2026-12-20T09:30:00+08:00",
            "created_at_ms": 1_766_700_000_000u64,
            "updated_at_ms": 1_766_700_100_000u64
        }))
        .unwrap();
        assert_eq!(anchored.sent_at.as_deref(), Some("2026-12-20T09:30:00+08:00"));
        assert_eq!(anchored.time_zone.as_deref(), Some("+08:00"));
        assert_eq!(anchored.merged_into.as_deref(), Some("target-1"));
        assert_eq!(anchored.merged_from, vec!["src-a"]);

        let hint = format_prompt_time_hint(&anchored);
        assert!(hint.contains("事件:2026-12-20T09:30:00+08:00"));
        assert!(hint.contains("保存:"));
        assert!(hint.contains("2025-12-26") || hint.contains("保存:202"));

        // Rendered memory block includes event vs saved-at hint and ends with mirage_search disclaimer.
        let mut active_anchored = anchored.clone();
        active_anchored.merged_into = None;
        let state = MirageState {
            items: vec![active_anchored],
            ..Default::default()
        };
        let mut cfg = PluginConfig::default();
        cfg.mirage.apply_agents.insert("codex".into(), true);
        let rendered = render_memory_block(&cfg, &state, "codex").unwrap();
        assert!(rendered.contains("事件:2026-12-20T09:30:00+08:00"));
        assert!(rendered.contains("保存:"));
        assert!(rendered.ends_with(&format!("{SUBSET_DISCLAIMER}\n</mirage_memory>")));
        assert_eq!(
            prompt_for_target(&cfg, &state, "codex"),
            Some(rendered.clone())
        );
    }

    #[test]
    fn injection_block_ends_with_mirage_search_disclaimer() {
        let dir = TestDirectory::new();
        let state = MirageState {
            summary_md: "用户喜欢简洁中文结论".into(),
            items: vec![memory("m1", "始终先跑 cargo test 再汇报")],
            ..Default::default()
        };
        let _ = dir;
        let mut cfg = PluginConfig::default();
        cfg.mirage.apply_agents.insert("claude".into(), true);

        let rendered = render_memory_block(&cfg, &state, "claude").unwrap();
        assert!(rendered.contains("mirage_search"));
        assert!(rendered.ends_with(&format!("{SUBSET_DISCLAIMER}\n</mirage_memory>")));

        let query_rendered =
            build_query_aware_prompt(&cfg, &state, "claude", Some("cargo test"), None).unwrap();
        assert!(query_rendered.contains("mirage_search"));
        assert!(query_rendered.ends_with(&format!("{SUBSET_DISCLAIMER}\n</mirage_memory>")));
    }

    #[test]
    fn display_sorting_uses_created_at_ms() {
        let mut items = vec![
            MirageMemoryItem {
                created_at_ms: 1000,
                updated_at_ms: 9999,
                ..memory("older-created-newer-updated", "较早创建但刚编辑")
            },
            MirageMemoryItem {
                created_at_ms: 5000,
                updated_at_ms: 5000,
                ..memory("newer-created-older-updated", "较晚创建")
            },
            MirageMemoryItem {
                merged_into: Some("newer-created-older-updated".into()),
                created_at_ms: 9000,
                updated_at_ms: 9000,
                ..memory("archived", "已归档来源")
            },
        ];
        sort_items(&mut items);
        let ids: Vec<_> = items.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "newer-created-older-updated",
                "older-created-newer-updated",
                "archived"
            ]
        );

        let state = MirageState {
            items,
            ..Default::default()
        };
        let mut cfg = PluginConfig::default();
        cfg.mirage.apply_agents.insert("codex".into(), true);
        let block = render_memory_block(&cfg, &state, "codex").unwrap();
        let pos_new = block.find("较晚创建").unwrap();
        let pos_old = block.find("较早创建但刚编辑").unwrap();
        assert!(pos_new < pos_old);
        assert!(!block.contains("已归档来源"));

        let md = render_memory_md_document(&state);
        assert!(md.find("较晚创建").unwrap() < md.find("较早创建但刚编辑").unwrap());
        assert!(!md.contains("已归档来源"));
    }

    #[tokio::test]
    async fn sleep_consolidation_three_tier_dry_run_and_apply() {
        let state = test_state();
        state.mirage_state.write().await.items = vec![
            MirageMemoryItem {
                id: "dup-a".into(),
                category: "preference".into(),
                content: "汇报默认使用简洁专业中文并结论先行".into(),
                temporal_state: "active".into(),
                scope: "global".into(),
                pinned: true,
                confidence: 95,
                sources: vec!["nexus".into()],
                sent_at: Some("2026-12-20T08:00:00+08:00".into()),
                time_zone: Some("+08:00".into()),
                created_at_ms: 1000,
                updated_at_ms: 1000,
                ..Default::default()
            },
            MirageMemoryItem {
                id: "dup-b".into(),
                category: "preference".into(),
                content: "汇报默认使用简洁专业中文并结论先行，补充短句优先".into(),
                temporal_state: "active".into(),
                scope: "global".into(),
                pinned: false,
                confidence: 82,
                sources: vec!["codex".into()],
                sent_at: Some("2026-12-22T10:00:00+08:00".into()),
                time_zone: Some("+08:00".into()),
                created_at_ms: 2000,
                updated_at_ms: 2000,
                ..Default::default()
            },
            MirageMemoryItem {
                id: "pin-2".into(),
                category: "preference".into(),
                content: "汇报默认使用简洁专业中文并结论先行".into(),
                temporal_state: "active".into(),
                scope: "global".into(),
                pinned: true,
                confidence: 90,
                sources: vec!["claude".into()],
                sent_at: Some("2026-12-21T09:00:00+08:00".into()),
                time_zone: Some("+08:00".into()),
                created_at_ms: 1500,
                updated_at_ms: 1500,
                ..Default::default()
            },
            MirageMemoryItem {
                id: "distinct".into(),
                category: "project".into(),
                content: "Astrism 使用 Rust Tauri 桌面架构".into(),
                temporal_state: "active".into(),
                scope: "global".into(),
                pinned: false,
                confidence: 90,
                sources: vec!["manual".into()],
                created_at_ms: 3000,
                updated_at_ms: 3000,
                ..Default::default()
            },
        ];

        // Layer 1: Dry-run preview must NOT mutate state or add runs.
        let before = state.mirage_state.read().await.clone();
        let dry_res = plugin_invoke(
            &state,
            PLUGIN_ID,
            "sleepConsolidate",
            json!({ "dry_run": true }),
        )
        .await
        .unwrap();
        assert_eq!(dry_res["applied"], false);
        assert_eq!(dry_res["verification"]["verified"], true);
        assert_eq!(dry_res["plan"]["total_merged_sources"], 1);
        assert_eq!(*state.mirage_state.read().await, before);
        assert!(state.mirage_state.read().await.runs.is_empty());

        // Layer 2 & 3: Apply with provenance tracking and zero-loss verification.
        let apply_res = plugin_invoke(
            &state,
            PLUGIN_ID,
            "sleepConsolidate",
            json!({ "dryRun": false }),
        )
        .await
        .unwrap();
        assert_eq!(apply_res["applied"], true);
        assert_eq!(apply_res["verification"]["verified"], true);
        assert_eq!(apply_res["verification"]["pinned_preserved_count"], 2);

        let after = state.mirage_state.read().await.clone();
        // Zero deletion: all 4 original items still exist in state.items.
        assert_eq!(after.items.len(), 4);
        let dup_a = after.items.iter().find(|i| i.id == "dup-a").unwrap();
        let dup_b = after.items.iter().find(|i| i.id == "dup-b").unwrap();
        let pin_2 = after.items.iter().find(|i| i.id == "pin-2").unwrap();

        // Both pinned items remain active, unmerged, with exact original content.
        assert!(dup_a.pinned && !dup_a.is_merged());
        assert_eq!(dup_a.content, "汇报默认使用简洁专业中文并结论先行");
        assert!(pin_2.pinned && !pin_2.is_merged());

        // Absorbed unpinned item is archived with merged_into provenance.
        assert_eq!(dup_b.merged_into.as_deref(), Some("dup-a"));
        assert!(dup_a.merged_from.contains(&"dup-b".to_string()));
        assert!(dup_a.sources.contains(&"codex".to_string()));
        assert_eq!(
            dup_a.earliest_sent_at.as_deref(),
            Some("2026-12-20T08:00:00+08:00")
        );
        assert_eq!(
            dup_a.latest_sent_at.as_deref(),
            Some("2026-12-22T10:00:00+08:00")
        );
        assert_eq!(after.runs[0].mode, "sleep-consolidation");

        // Second dry-run finds nothing left to merge.
        let dry_again = run_sleep_consolidation(&state, true).await.unwrap();
        assert_eq!(dry_again.plan.clusters.len(), 0);
        assert!(dry_again.verification.verified);
    }

    #[test]
    fn zero_loss_verifier_catches_drops_dangling_cycles_pinned_and_provenance() {
        let before = MirageState {
            items: vec![
                MirageMemoryItem {
                    id: "p1".into(),
                    pinned: true,
                    content: "核心置顶规则".into(),
                    sent_at: Some("2026-12-01T10:00:00+08:00".into()),
                    ..memory("p1", "核心置顶规则")
                },
                MirageMemoryItem {
                    id: "s1".into(),
                    sent_at: Some("2026-12-05T10:00:00+08:00".into()),
                    ..memory("s1", "普通条目一")
                },
                MirageMemoryItem {
                    id: "s2".into(),
                    sent_at: Some("2026-12-06T10:00:00+08:00".into()),
                    ..memory("s2", "普通条目二")
                },
            ],
            ..Default::default()
        };

        // 1. Dropped item.
        let mut dropped = before.clone();
        dropped.items.retain(|i| i.id != "s2");
        let rep = verify_consolidation_zero_loss(&before, &dropped);
        assert!(!rep.verified);
        assert!(rep.issues.iter().any(|m| m.contains("条目丢失") && m.contains("s2")));

        // 2. Dangling merged_into pointer.
        let mut dangling = before.clone();
        dangling.items[1].merged_into = Some("nonexistent-id".into());
        let rep = verify_consolidation_zero_loss(&before, &dangling);
        assert!(!rep.verified);
        assert!(rep.issues.iter().any(|m| m.contains("悬空引用")));

        // 3. Cycle in merged_into pointers.
        let mut cycle = before.clone();
        cycle.items[1].merged_into = Some("s2".into());
        cycle.items[2].merged_into = Some("s1".into());
        let rep = verify_consolidation_zero_loss(&before, &cycle);
        assert!(!rep.verified);
        assert!(rep.issues.iter().any(|m| m.contains("引用成环")));

        // 4. Pinned item content silently altered & missing merged_from & missing time bounds.
        let mut bad_pin_and_prov = before.clone();
        bad_pin_and_prov.items[0].content = "被悄悄篡改".into();
        bad_pin_and_prov.items[1].merged_into = Some("p1".into());
        let rep = verify_consolidation_zero_loss(&before, &bad_pin_and_prov);
        assert!(!rep.verified);
        assert!(rep.issues.iter().any(|m| m.contains("置顶被改动")));
        assert!(rep.issues.iter().any(|m| m.contains("溯源缺失")));
        assert!(rep.issues.iter().any(|m| m.contains("时间锚点丢失")));

        // 5. Valid provenance & bounds passes cleanly.
        let mut valid = before.clone();
        valid.items[0].merged_from = vec!["s1".into()];
        valid.items[0].earliest_sent_at = Some("2026-12-01T10:00:00+08:00".into());
        valid.items[0].latest_sent_at = Some("2026-12-05T10:00:00+08:00".into());
        valid.items[1].merged_into = Some("p1".into());
        let rep = verify_consolidation_zero_loss(&before, &valid);
        assert!(rep.verified, "unexpected issues: {:?}", rep.issues);
        assert_eq!(rep.still_active_count, 2);
        assert_eq!(rep.archived_with_provenance_count, 1);
        assert_eq!(rep.pinned_preserved_count, 1);
    }

    #[test]
    fn extraction_error_sanitization_redacts_queries_keys_and_collapses_lines() {
        let raw = "HTTP 403\nPOST https://api.example.com/v1/chat?api_key=secret123&foo=bar\nAuthorization: Bearer eyJhbGciOiJIUzI1NiJ9.payload\ntoken=abc987xyz key sk-1234567890abcdef custom_secret_value_42";
        let clean = sanitize_extraction_error_with_secret(raw, "custom_secret_value_42");
        assert!(!clean.contains('\n'));
        assert!(!clean.contains("secret123"));
        assert!(!clean.contains("foo=bar"));
        assert!(!clean.contains("eyJhbGciOiJIUzI1NiJ9"));
        assert!(!clean.contains("abc987xyz"));
        assert!(!clean.contains("sk-1234567890abcdef"));
        assert!(!clean.contains("custom_secret_value_42"));
        assert!(clean.contains("https://api.example.com/v1/chat"));
        assert!(clean.contains("[REDACTED]"));

        // Truncates long errors to single line with ellipsis.
        let long = format!("error {}", "x".repeat(EXTRACTION_ERROR_MAX_CHARS + 50));
        let truncated = sanitize_extraction_error(&long);
        assert!(truncated.ends_with('…'));
        assert!(truncated.chars().count() <= EXTRACTION_ERROR_MAX_CHARS + 1);
    }

    #[tokio::test]
    async fn llm_fallback_and_extraction_health_lifecycle() {
        // 1. Custom model fails, brain_model fallback succeeds -> advances watermark and records fallback health.
        let mut called = Vec::new();
        let outcome = run_llm_with_fallback("custom-403", "brain-ok", "", |m| {
            called.push(m.clone());
            async move {
                if m == "custom-403" {
                    Err("403 forbidden https://gw.local/v1?key=leak".into())
                } else {
                    Ok(LlmSynthesisOutput {
                        summary_md: "ok".into(),
                        cross_agent_brief: String::new(),
                        items: vec![],
                        conflicts_resolved: 0,
                        note: "fallback ok".into(),
                    })
                }
            }
        })
        .await;
        assert_eq!(called, vec!["custom-403", "brain-ok"]);
        assert!(outcome.output.is_some());
        assert_eq!(outcome.model_used, "brain-ok");
        assert_eq!(outcome.fallback_model, "brain-ok");
        assert!(outcome.should_advance_watermark());
        assert!(!outcome.error.as_deref().unwrap_or("").contains("key=leak"));

        let mut health = MirageExtractionHealth::default();
        apply_extraction_health(&mut health, &outcome, 100);
        assert_eq!(health.model, "custom-403");
        assert_eq!(health.fallback_model, "brain-ok");
        assert_eq!(health.consecutive_failures, 1);
        assert_eq!(health.last_failed_at_ms, 100);
        assert_eq!(health.last_succeeded_at_ms, 100);

        // 2. Both primary and fallback fail -> watermark MUST NOT advance, consecutive_failures increments.
        let outcome_fail = run_llm_with_fallback("custom-403", "brain-ok", "", |m| async move {
            Err(format!("500 from {m}"))
        })
        .await;
        assert!(outcome_fail.attempted);
        assert!(outcome_fail.output.is_none());
        assert!(!outcome_fail.should_advance_watermark());
        apply_extraction_health(&mut health, &outcome_fail, 200);
        assert_eq!(health.consecutive_failures, 2);
        assert_eq!(health.last_failed_at_ms, 200);
        assert!(health.last_error.contains("500 from custom-403"));
        assert!(health.last_error.contains("回退 brain-ok 失败"));

        // 3. Same primary model == brain_model only attempts once.
        let mut once_calls = Vec::new();
        let outcome_same = run_llm_with_fallback("brain-only", "brain-only", "", |m| {
            once_calls.push(m);
            async move { Err("timeout".into()) }
        })
        .await;
        assert_eq!(once_calls, vec!["brain-only"]);
        assert!(outcome_same.fallback_model.is_empty());
        assert!(!outcome_same.should_advance_watermark());

        // 4. Primary success clears error & consecutive_failures.
        let outcome_ok = run_llm_with_fallback("custom-403", "brain-ok", "", |_| async move {
            Ok(LlmSynthesisOutput {
                summary_md: "healthy".into(),
                cross_agent_brief: String::new(),
                items: vec![],
                conflicts_resolved: 0,
                note: "ok".into(),
            })
        })
        .await;
        assert!(outcome_ok.should_advance_watermark());
        apply_extraction_health(&mut health, &outcome_ok, 300);
        assert_eq!(health.consecutive_failures, 0);
        assert!(health.last_error.is_empty());
        assert!(health.fallback_model.is_empty());
        assert_eq!(health.last_succeeded_at_ms, 300);

        // 5. Skipped LLM allows watermark advancement and leaves health untouched.
        let skipped = LlmSynthesisOutcome::skipped();
        assert!(skipped.should_advance_watermark());
        apply_extraction_health(&mut health, &skipped, 400);
        assert_eq!(health.last_succeeded_at_ms, 300);
    }

    #[tokio::test]
    async fn run_consolidation_cycle_guards_watermark_on_llm_failure_and_resets_on_model_change() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            for _ in 0..2 {
                if let Ok((mut sock, _)) = listener.accept().await {
                    let mut buf = [0u8; 4096];
                    let _ = sock.read(&mut buf).await;
                    let body = r#"{"error":{"message":"model not allowed https://gw.test/v1?api_key=TOPSECRET"}}"#;
                    let resp = format!(
                        "HTTP/1.1 403 Forbidden\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                }
            }
        });

        let state = test_state();
        {
            let mut cfg = state.config.write().await;
            cfg.plugins.mirage.scan_agent_logs = false;
            cfg.plugins.mirage.synthesis_model = "bad-custom".into();
            cfg.plugins.magpie.magpie_url = format!("http://{addr}");
            cfg.plugins.magpie.magpie_token = "tok-test-secret".into();
        }
        {
            let mut nexus = state.stella_state.write().await;
            nexus.brain_model = "fallback-brain".into();
            nexus.messages.push(crate::models::StellaMessage {
                id: "m1".into(),
                role: "user".into(),
                content: "请记住以后默认使用中文简报".into(),
                timestamp_ms: 5555,
                ..Default::default()
            });
        }
        state.mirage_state.write().await.last_source_watermark_ms = 1000;

        let ran = run_consolidation_cycle(&state, false, true).await.unwrap();
        assert!(ran);
        let _ = server.await;

        let after = state.mirage_state.read().await.clone();
        // Watermark MUST NOT advance when LLM synthesis failed.
        assert_eq!(after.last_source_watermark_ms, 1000);
        assert_eq!(after.extraction_health.model, "bad-custom");
        assert_eq!(after.extraction_health.fallback_model, "fallback-brain");
        assert_eq!(after.extraction_health.consecutive_failures, 1);
        assert!(after.extraction_health.last_failed_at_ms > 0);
        assert!(!after.extraction_health.last_error.is_empty());
        assert!(!after.extraction_health.last_error.contains("TOPSECRET"));
        assert!(!after.extraction_health.last_error.contains("api_key="));
        assert_eq!(after.runs[0].mode, "local-heuristic");
        assert!(after.runs[0].note.contains("未推进水位线"));

        // Exposed in state_payload.
        let payload = state_payload(&state).await;
        assert_eq!(payload["extraction_health"]["consecutive_failures"], 1);
        assert_eq!(payload["extraction_health"]["model"], "bad-custom");

        // Changing synthesis_model via setTuning resets extraction_health.
        let updated = plugin_invoke(
            &state,
            PLUGIN_ID,
            "setTuning",
            json!({ "synthesis_model": "good-model" }),
        )
        .await
        .unwrap();
        assert_eq!(updated["extraction_health"]["consecutive_failures"], 0);
        assert_eq!(updated["extraction_health"]["last_error"], "");
        assert_eq!(
            state.mirage_state.read().await.extraction_health,
            MirageExtractionHealth::default()
        );

        // Backward-compatible deserialization of legacy JSON without extraction_health.
        let legacy: MirageState = serde_json::from_str(r#"{"summary_md":"legacy"}"#).unwrap();
        assert_eq!(legacy.extraction_health, MirageExtractionHealth::default());
    }
}
