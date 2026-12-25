//! RollLog-Dreaming: asynchronous long-term memory consolidation plugin inspired by
//! Dreaming V3. Scans Hub (Nexus) conversations, Swarm rooms, legacy memories, and
//! local Agent RollLog transcripts to synthesize a living user profile & structured
//! memory items, taking over Nexus memory and injecting per-agent memory slices.

use crate::commands::nexus::write_memory_md_raw;
use crate::commands::{persist_config, transcripts, write_atomic};
use crate::models::{now_ms, AppState, NexusMemory};
use crate::plugins::{chat, decode, DeltaSink, Plugin, PluginConfig};
use futures_util::future::BoxFuture;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};

pub const PLUGIN_ID: &str = "rolllog-dreaming";
const EVENT_UPDATED: &str = "rolllog-dreaming-updated";
const MAX_ITEMS: usize = 80;
const MAX_RUNS: usize = 20;
const STALE_PLANNED_MS: u64 = 30 * 24 * 60 * 60 * 1000;

static NEXT_SEQ: AtomicU64 = AtomicU64::new(0);

const HUB_TARGETS: &[(&str, &str, &str, &str)] = &[
    ("nexus", "中枢总控", "hub", "hub-system-prompt"),
    ("swarm", "Swarm 群聊", "hub", "swarm-context"),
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

fn default_apply_agents() -> BTreeMap<String, bool> {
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
    3200
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Config {
    #[serde(default = "default_true")]
    pub takeover_nexus: bool,
    #[serde(default = "default_true")]
    pub unified_memory: bool,
    #[serde(default = "default_auto_dream_minutes")]
    pub auto_dream_minutes: u64,
    #[serde(default)]
    pub synthesis_model: String,
    #[serde(default = "default_true")]
    pub scan_agent_logs: bool,
    #[serde(default = "default_max_prompt_chars")]
    pub max_prompt_chars: usize,
    #[serde(default)]
    pub default_for_custom: bool,
    #[serde(default = "default_apply_agents")]
    pub apply_agents: BTreeMap<String, bool>,
    #[serde(default = "default_apply_agents")]
    pub source_agents: BTreeMap<String, bool>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            takeover_nexus: true,
            unified_memory: true,
            auto_dream_minutes: 30,
            synthesis_model: String::new(),
            scan_agent_logs: true,
            max_prompt_chars: 3200,
            default_for_custom: false,
            apply_agents: default_apply_agents(),
            source_agents: default_apply_agents(),
        }
    }
}

fn default_scope() -> String {
    "global".to_string()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct DreamMemoryItem {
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
    pub created_at_ms: u64,
    pub updated_at_ms: u64,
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
pub struct DreamRunRecord {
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
pub struct DreamingState {
    pub summary_md: String,
    pub cross_agent_brief: String,
    pub agent_signals: Vec<AgentSignalSnapshot>,
    pub items: Vec<DreamMemoryItem>,
    pub runs: Vec<DreamRunRecord>,
    pub last_dream_at_ms: u64,
    pub last_source_watermark_ms: u64,
    pub takeover_migrated: bool,
}

pub(super) const PLUGIN: Plugin = Plugin {
    id: PLUGIN_ID,
    commands: &[
        "state",
        "dreamNow",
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
    let c = &cfg.rolllog_dreaming;
    json!({
        "takeover_nexus": bool_str(c.takeover_nexus),
        "unified_memory": bool_str(c.unified_memory),
        "auto_dream_minutes": c.auto_dream_minutes,
        "synthesis_model": c.synthesis_model,
        "scan_agent_logs": bool_str(c.scan_agent_logs),
        "max_prompt_chars": c.max_prompt_chars,
        "default_for_custom": bool_str(c.default_for_custom),
    })
}

fn configure(cfg: &mut PluginConfig, patch: Value) -> Result<(), String> {
    let obj = patch
        .as_object()
        .ok_or_else(|| "RollLog-Dreaming 设置格式不正确".to_string())?;
    let mut next = cfg.rolllog_dreaming.clone();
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
            }
            "max_prompt_chars" => {
                let n = value
                    .as_u64()
                    .ok_or_else(|| "注入字符预算应为整数".to_string())? as usize;
                if !(400..=16000).contains(&n) {
                    return Err("注入字符预算应在 400 至 16000 之间".to_string());
                }
                next.max_prompt_chars = n;
            }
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
            _ => return Err(format!("RollLog-Dreaming 不支持设置项 {key}")),
        }
    }
    cfg.rolllog_dreaming = next;
    Ok(())
}

pub(crate) fn canonical_target_key(raw: &str) -> String {
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.is_empty() {
        return String::new();
    }
    match trimmed.as_str() {
        "nexus" | "orchestrator" | "hub" => return "nexus".to_string(),
        "swarm" | "hive" => return "swarm".to_string(),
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

pub(crate) fn is_taking_over_nexus(cfg: &PluginConfig) -> bool {
    !cfg.is_plugin_disabled(PLUGIN_ID) && cfg.rolllog_dreaming.takeover_nexus
}

pub(crate) fn is_enabled_for_target(cfg: &PluginConfig, target: &str) -> bool {
    if cfg.is_plugin_disabled(PLUGIN_ID) {
        return false;
    }
    let key = canonical_target_key(target);
    if key.is_empty() {
        return false;
    }
    if let Some(&enabled) = cfg.rolllog_dreaming.apply_agents.get(&key) {
        return enabled;
    }
    if is_builtin_target(&key) {
        true
    } else {
        cfg.rolllog_dreaming.default_for_custom
    }
}

pub(crate) fn is_source_enabled_for_target(cfg: &PluginConfig, target: &str) -> bool {
    let key = canonical_target_key(target);
    if key.is_empty() {
        return false;
    }
    if let Some(&enabled) = cfg.rolllog_dreaming.source_agents.get(&key) {
        return enabled;
    }
    true
}

fn normalize_scope(raw: &str) -> String {
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.is_empty() || matches!(trimmed.as_str(), "global" | "unified" | "all" | "统一") {
        "global".to_string()
    } else {
        canonical_target_key(&trimmed)
    }
}

pub(crate) fn strip_injected_memory_blocks(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    const OPEN: &str = "<rolllog_dreaming_memory";
    const CLOSE: &str = "</rolllog_dreaming_memory>";
    while let Some(start) = rest.find(OPEN) {
        out.push_str(&rest[..start]);
        let after_open = &rest[start..];
        if let Some(end) = after_open.find(CLOSE) {
            rest = &after_open[end + CLOSE.len()..];
        } else {
            // Unclosed injected block: drop to end to stay safe.
            rest = "";
            break;
        }
    }
    out.push_str(rest);
    out.trim().to_string()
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
        format!("{collected}…")
    } else {
        collected
    }
}

pub(crate) fn render_memory_block(
    cfg: &PluginConfig,
    dreaming: &DreamingState,
    target: &str,
) -> Option<String> {
    if !is_enabled_for_target(cfg, target) {
        return None;
    }
    let key = canonical_target_key(target);
    let unified = cfg.rolllog_dreaming.unified_memory;
    let mut active_items: Vec<&DreamMemoryItem> = dreaming
        .items
        .iter()
        .filter(|it| {
            if it.temporal_state == "expired" || it.content.trim().is_empty() {
                return false;
            }
            let item_scope = normalize_scope(&it.scope);
            if unified {
                item_scope == "global" || item_scope == key
            } else {
                // Isolated mode: only items scoped to this agent, sourced by this agent, or pinned global constraints.
                item_scope == key
                    || it.sources.iter().any(|s| canonical_target_key(s) == key)
                    || (it.pinned && item_scope == "global")
            }
        })
        .collect();
    let summary = dreaming.summary_md.trim();
    let cross_brief = if unified {
        dreaming.cross_agent_brief.trim()
    } else {
        ""
    };
    if summary.is_empty() && cross_brief.is_empty() && active_items.is_empty() {
        return None;
    }

    active_items.sort_by(|a, b| {
        b.pinned
            .cmp(&a.pinned)
            .then_with(|| category_rank(&a.category).cmp(&category_rank(&b.category)))
            .then_with(|| b.updated_at_ms.cmp(&a.updated_at_ms))
    });

    let budget = cfg.rolllog_dreaming.max_prompt_chars.clamp(400, 16000);
    let mode_tag = if unified { "unified" } else { "isolated" };
    let open = format!(
        "<rolllog_dreaming_memory target=\"{key}\" mode=\"{mode_tag}\">\n这是由 RollLog-Dreaming 合成的用户长期记忆上下文（{}），仅作背景参考，不要主动复述或提及此标记，除非与当前请求直接相关。\n",
        if unified { "跨 Agent 统一记忆" } else { "单 Agent 隔离记忆" }
    );
    let close = "\n</rolllog_dreaming_memory>";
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
            let sliced = truncate_chars(summary, sum_budget);
            body.push_str(header);
            body.push_str(&sliced);
            remaining = remaining.saturating_sub(header.chars().count() + sliced.chars().count());
        }
    }

    if !cross_brief.is_empty() && remaining > 40 {
        let header = "\n\n## 跨 Agent 近期交接上下文\n";
        let brief_budget = ((remaining * 40) / 100).saturating_sub(header.chars().count());
        if brief_budget > 20 {
            let sliced = truncate_chars(cross_brief, brief_budget);
            body.push_str(header);
            body.push_str(&sliced);
            remaining = remaining.saturating_sub(header.chars().count() + sliced.chars().count());
        }
    }

    if !active_items.is_empty() && remaining > 30 {
        let header = "\n\n## 核心记忆条目\n";
        if remaining > header.chars().count() + 16 {
            body.push_str(header);
            remaining = remaining.saturating_sub(header.chars().count());
            for item in active_items {
                let pin_prefix = if item.pinned { "[置顶]" } else { "" };
                let scope_tag = if normalize_scope(&item.scope) == "global" {
                    "[统一]"
                } else {
                    "[专属]"
                };
                let line = format!(
                    "- {pin_prefix}{scope_tag}[{}/{}] {}\n",
                    item.category,
                    item.temporal_state,
                    item.content.trim().replace('\n', " ")
                );
                let len = line.chars().count();
                if len > remaining {
                    if remaining > 24 {
                        body.push_str(&truncate_chars(&line, remaining.saturating_sub(1)));
                    }
                    break;
                }
                body.push_str(&line);
                remaining = remaining.saturating_sub(len);
            }
        }
    }

    if body.trim().is_empty() {
        return None;
    }

    Some(format!("{open}{}{close}", body.trim_end()))
}

pub(crate) fn combine_system_prompts(iui: Option<&str>, memory: Option<&str>) -> Option<String> {
    let parts: Vec<&str> = [iui, memory]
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
        Some(block) => format!("{block}\n\n{prompt}"),
        None => prompt.to_string(),
    }
}

fn render_memory_md_document(dreaming: &DreamingState) -> String {
    let mut md = String::from("# 记忆（由 RollLog-Dreaming 接管合成）\n\n");
    if !dreaming.summary_md.trim().is_empty() {
        md.push_str("## 活体记忆摘要\n\n");
        md.push_str(dreaming.summary_md.trim());
        md.push_str("\n\n");
    }
    md.push_str("## 置顶与核心条目\n\n");
    let mut active: Vec<&DreamMemoryItem> = dreaming
        .items
        .iter()
        .filter(|it| it.temporal_state != "expired")
        .collect();
    active.sort_by(|a, b| {
        b.pinned
            .cmp(&a.pinned)
            .then_with(|| category_rank(&a.category).cmp(&category_rank(&b.category)))
            .then_with(|| b.updated_at_ms.cmp(&a.updated_at_ms))
    });
    for item in active {
        let pin = if item.pinned { "(置顶) " } else { "" };
        md.push_str(&format!(
            "- {pin}[{}/{}] {}\n",
            category_label(&item.category),
            item.temporal_state,
            item.content.trim().replace('\n', "\n  ")
        ));
    }
    md
}

fn build_local_summary(items: &[DreamMemoryItem]) -> String {
    let mut by_cat: BTreeMap<&str, Vec<&DreamMemoryItem>> = BTreeMap::new();
    for item in items.iter().filter(|it| it.temporal_state != "expired") {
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
                .then_with(|| b.updated_at_ms.cmp(&a.updated_at_ms))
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

fn import_legacy_into_state(dreaming: &mut DreamingState, legacy: &[NexusMemory]) -> usize {
    let mut seen_legacy: HashSet<String> = dreaming
        .items
        .iter()
        .filter_map(|it| it.legacy_id.clone())
        .collect();
    let mut seen_content: HashSet<String> = dreaming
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
        dreaming.items.push(DreamMemoryItem {
            id: next_id("dream"),
            category: normalize_category(&mem.tag),
            content: content.to_string(),
            temporal_state: "active".to_string(),
            scope: "global".to_string(),
            pinned: mem.pinned,
            confidence: 95,
            sources: vec!["nexus-legacy".to_string()],
            legacy_id: Some(mem.id.clone()),
            created_at_ms: if mem.created_at_ms > 0 {
                mem.created_at_ms
            } else {
                now
            },
            updated_at_ms: now,
        });
        added += 1;
    }
    if dreaming.items.len() > MAX_ITEMS {
        trim_items(&mut dreaming.items);
    }
    added
}

fn trim_items(items: &mut Vec<DreamMemoryItem>) {
    items.sort_by(|a, b| {
        b.pinned
            .cmp(&a.pinned)
            .then_with(|| (a.temporal_state == "expired").cmp(&(b.temporal_state == "expired")))
            .then_with(|| b.updated_at_ms.cmp(&a.updated_at_ms))
    });
    items.truncate(MAX_ITEMS);
}

pub fn load_persisted_state(path: &Path, legacy_memories: &[NexusMemory]) -> DreamingState {
    if let Ok(bytes) = fs::read(path) {
        if let Ok(state) = serde_json::from_slice::<DreamingState>(&bytes) {
            return state;
        }
    }
    let mut state = DreamingState::default();
    if !legacy_memories.is_empty() {
        let added = import_legacy_into_state(&mut state, legacy_memories);
        if added > 0 {
            state.summary_md = build_local_summary(&state.items);
            state.takeover_migrated = true;
            let _ = persist_dreaming_state(path, &state);
        }
    }
    state
}

fn persist_dreaming_state(path: &Path, state: &DreamingState) -> Result<(), String> {
    if path.as_os_str().is_empty() {
        return Ok(());
    }
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent).map_err(|e| format!("创建 RollLog-Dreaming 目录失败: {e}"))?;
    }
    let json = serde_json::to_vec_pretty(state)
        .map_err(|e| format!("序列化 RollLog-Dreaming 状态失败: {e}"))?;
    write_atomic(path, &json).map_err(|e| format!("保存 RollLog-Dreaming 状态失败: {e}"))
}

fn maybe_sync_memory_md(state: &AppState, cfg: &PluginConfig, dreaming: &DreamingState) {
    if is_taking_over_nexus(cfg) && !state.nexus_state_path.as_os_str().is_empty() {
        let md = render_memory_md_document(dreaming);
        let _ = write_memory_md_raw(&state.nexus_state_path, &md);
    }
}

pub(crate) async fn mirror_nexus_add(state: &AppState, mem: &NexusMemory) {
    let cfg = state.config.read().await.plugins.clone();
    if !is_taking_over_nexus(&cfg) {
        return;
    }
    let mut guard = state.dreaming_state.write().await;
    let added = import_legacy_into_state(&mut guard, std::slice::from_ref(mem));
    if added > 0 {
        if guard.summary_md.trim().is_empty() {
            guard.summary_md = build_local_summary(&guard.items);
        }
        let _ = persist_dreaming_state(&state.dreaming_state_path, &guard);
        maybe_sync_memory_md(state, &cfg, &guard);
    }
}

pub(crate) async fn mirror_nexus_delete(state: &AppState, legacy_id: &str) {
    let cfg = state.config.read().await.plugins.clone();
    if !is_taking_over_nexus(&cfg) {
        return;
    }
    let mut guard = state.dreaming_state.write().await;
    let before = guard.items.len();
    guard
        .items
        .retain(|it| it.legacy_id.as_deref() != Some(legacy_id) && it.id != legacy_id);
    if guard.items.len() != before {
        let _ = persist_dreaming_state(&state.dreaming_state_path, &guard);
        maybe_sync_memory_md(state, &cfg, &guard);
    }
}

pub(crate) async fn mirror_nexus_toggle_pin(state: &AppState, legacy_id: &str, pinned: bool) {
    let cfg = state.config.read().await.plugins.clone();
    if !is_taking_over_nexus(&cfg) {
        return;
    }
    let mut guard = state.dreaming_state.write().await;
    let mut changed = false;
    for item in &mut guard.items {
        if item.legacy_id.as_deref() == Some(legacy_id) || item.id == legacy_id {
            item.pinned = pinned;
            item.updated_at_ms = now_ms();
            changed = true;
        }
    }
    if changed {
        let _ = persist_dreaming_state(&state.dreaming_state_path, &guard);
        maybe_sync_memory_md(state, &cfg, &guard);
    }
}

async fn state_payload(state: &AppState) -> Value {
    let cfg = state.config.read().await.clone();
    let dreaming = state.dreaming_state.read().await.clone();
    let legacy_count = state.nexus_state.read().await.memories.len();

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
    for (k, _) in &cfg.plugins.rolllog_dreaming.apply_agents {
        if !is_builtin_target(k)
            && !cfg.custom_agents.iter().any(|c| canonical_target_key(&c.id) == *k)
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

    let total_items = dreaming.items.len();
    let pinned_items = dreaming.items.iter().filter(|it| it.pinned).count();
    let unified_items = dreaming
        .items
        .iter()
        .filter(|it| it.temporal_state != "expired" && normalize_scope(&it.scope) == "global")
        .count();
    let expired_items = dreaming
        .items
        .iter()
        .filter(|it| it.temporal_state == "expired")
        .count();
    let active_items = total_items.saturating_sub(expired_items);
    let applied_agent_count = catalog
        .iter()
        .filter(|entry| entry["enabled"].as_bool() == Some(true))
        .count();
    let source_agent_count = catalog
        .iter()
        .filter(|entry| entry["source_enabled"].as_bool() == Some(true))
        .count();

    json!({
        "enabled": !cfg.plugins.is_plugin_disabled(PLUGIN_ID),
        "takeover_nexus": cfg.plugins.rolllog_dreaming.takeover_nexus,
        "unified_memory": cfg.plugins.rolllog_dreaming.unified_memory,
        "default_for_custom": cfg.plugins.rolllog_dreaming.default_for_custom,
        "settings": settings(&cfg.plugins),
        "apply_agents": cfg.plugins.rolllog_dreaming.apply_agents,
        "source_agents": cfg.plugins.rolllog_dreaming.source_agents,
        "agents_catalog": catalog,
        "summary_md": dreaming.summary_md,
        "cross_agent_brief": dreaming.cross_agent_brief,
        "agent_signals": dreaming.agent_signals,
        "items": dreaming.items,
        "runs": dreaming.runs,
        "last_dream_at_ms": dreaming.last_dream_at_ms,
        "last_source_watermark_ms": dreaming.last_source_watermark_ms,
        "stats": {
            "total_items": total_items,
            "pinned_items": pinned_items,
            "unified_items": unified_items,
            "active_items": active_items,
            "expired_items": expired_items,
            "applied_agent_count": applied_agent_count,
            "source_agent_count": source_agent_count,
            "total_agent_count": catalog.len(),
            "legacy_memory_count": legacy_count,
        }
    })
}

struct RollLogDigest {
    nexus_msgs: Vec<(String, String, u64)>,
    swarm_msgs: Vec<(String, String, u64)>,
    rollout_snippets: Vec<(String, String, u64)>,
    agent_signals: Vec<AgentSignalSnapshot>,
    scanned_rollout_sessions: usize,
    legacy_memories: Vec<NexusMemory>,
    brain_model: String,
    watermark_ms: u64,
}

async fn collect_rolllog_digest(state: &AppState, cfg: &PluginConfig) -> RollLogDigest {
    let allow_nexus = is_source_enabled_for_target(cfg, "nexus");
    let allow_swarm = is_source_enabled_for_target(cfg, "swarm");
    let scan_agent_logs = cfg.rolllog_dreaming.scan_agent_logs;
    let source_map = cfg.rolllog_dreaming.source_agents.clone();

    let (nexus_msgs, swarm_msgs, legacy_memories, brain_model, mut watermark_ms) = {
        let nexus = state.nexus_state.read().await;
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

        for mem in &nexus.memories {
            max_ts = max_ts.max(mem.created_at_ms);
        }

        (
            nexus_msgs,
            swarm_all,
            nexus.memories.clone(),
            nexus.brain_model.clone(),
            max_ts,
        )
    };

    let (rollout_snippets, agent_signals, scanned_rollout_sessions, rollout_ts) = if scan_agent_logs
    {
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
                let Some((transcript, _page)) = transcripts::load_session_path(&path, Some(10), None)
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
                let entry = signals_map
                    .entry(agent_key.clone())
                    .or_insert_with(|| AgentSignalSnapshot {
                        agent: agent_key.clone(),
                        session_count: 0,
                        latest_title: sess.title.clone(),
                        latest_cwd: sess.cwd.clone(),
                        latest_at_ms: sess.updated_at,
                        excerpt: truncate_chars(&strip_injected_memory_blocks(&latest_excerpt), 140),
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

    RollLogDigest {
        nexus_msgs,
        swarm_msgs,
        rollout_snippets,
        agent_signals,
        scanned_rollout_sessions,
        legacy_memories,
        brain_model,
        watermark_ms,
    }
}

fn build_cross_agent_brief(digest: &RollLogDigest) -> String {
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
            lines.push(format!("- [{}]{cwd}：{}", sig.agent, truncate_chars(&detail, 130)));
        }
    }
    if let Some((role, text, _)) = digest.nexus_msgs.last() {
        lines.push(format!(
            "- [nexus/{role}]：{}",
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
struct LlmDreamOutput {
    #[serde(default)]
    summary_md: String,
    #[serde(default)]
    cross_agent_brief: String,
    #[serde(default)]
    items: Vec<LlmDreamItem>,
    #[serde(default)]
    conflicts_resolved: usize,
    #[serde(default)]
    note: String,
}

#[derive(Deserialize)]
struct LlmDreamItem {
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

async fn try_llm_dream_synthesis(
    state: &AppState,
    model: &str,
    current: &DreamingState,
    digest: &RollLogDigest,
) -> Option<LlmDreamOutput> {
    if model.trim().is_empty() {
        return None;
    }
    let mut raw_logs = String::new();
    if !digest.legacy_memories.is_empty() {
        raw_logs.push_str("### 中枢历史静态记忆\n");
        for m in digest.legacy_memories.iter().take(20) {
            raw_logs.push_str(&format!(
                "- [{}]{} {}\n",
                m.tag,
                if m.pinned { "(置顶)" } else { "" },
                truncate_chars(&m.content, 200)
            ));
        }
    }
    if !digest.nexus_msgs.is_empty() {
        raw_logs.push_str("\n### 中枢近期对话\n");
        for (role, text, _) in &digest.nexus_msgs {
            raw_logs.push_str(&format!("- [{role}] {text}\n"));
        }
    }
    if !digest.swarm_msgs.is_empty() {
        raw_logs.push_str("\n### Swarm 群聊摘录\n");
        for (src, text, _) in &digest.swarm_msgs {
            raw_logs.push_str(&format!("- [{src}] {text}\n"));
        }
    }
    if !digest.rollout_snippets.is_empty() {
        raw_logs.push_str("\n### Agent RollLog 摘录\n");
        for (src, text, _) in &digest.rollout_snippets {
            raw_logs.push_str(&format!("- [{src}] {text}\n"));
        }
    }

    let existing_items_json =
        serde_json::to_string(&current.items).unwrap_or_else(|_| "[]".to_string());
    let system_prompt = r#"你是 RollLog-Dreaming 后台记忆巩固引擎（仿 Dreaming V3 架构）。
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
      "sources": ["nexus", "codex"]
    }
  ],
  "conflicts_resolved": 0,
  "note": "一句话总结本轮巩固变更"
}
规则：
1. 所有已有 pinned=true 条目必须原样保留且保持 pinned=true。
2. 忽略临时报错或一次性寒暄，只沉淀长期有价值的偏好、约束、项目与进展。
3. 若旧计划已经完成或过时，将 temporal_state 更新为 completed 或 expired。"#;

    let user_prompt = format!(
        "当前时间戳(ms): {}\n\n已有摘要:\n{}\n\n已有条目 JSON:\n{}\n\n待巩固多源日志:\n{}",
        now_ms(),
        truncate_chars(&current.summary_md, 1600),
        truncate_chars(&existing_items_json, 4000),
        truncate_chars(&raw_logs, 7000),
    );

    let messages = vec![
        json!({ "role": "system", "content": system_prompt }),
        json!({ "role": "user", "content": user_prompt }),
    ];

    let reply = chat(state, model, None, messages, &NoopSink).await.ok()?;
    let json_str = extract_json_object(&reply)?;
    serde_json::from_str::<LlmDreamOutput>(&json_str).ok()
}

fn heuristic_category_for_line(line: &str) -> Option<&'static str> {
    let lower = line.to_ascii_lowercase();
    if ["必须", "严禁", "不要", "禁止", "规则", "约束", "never ", "always ", "must "]
        .iter()
        .any(|kw| line.contains(kw) || lower.contains(kw))
    {
        return Some("constraint");
    }
    if ["偏好", "喜欢", "习惯", "默认用", "记住", "prefer", "remember"]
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
    next: &mut DreamingState,
    digest: &RollLogDigest,
    now: u64,
) -> (usize, usize, usize, usize, String) {
    let mut added = import_legacy_into_state(next, &digest.legacy_memories);
    let mut updated = 0usize;
    let mut expired = 0usize;
    let mut conflicts_resolved = 0usize;

    // Deduplicate existing items by normalized content (preferring pinned & newest).
    let mut deduped: Vec<DreamMemoryItem> = Vec::with_capacity(next.items.len());
    let mut seen: HashSet<String> = HashSet::new();
    next.items.sort_by(|a, b| {
        b.pinned
            .cmp(&a.pinned)
            .then_with(|| b.updated_at_ms.cmp(&a.updated_at_ms))
    });
    for item in next.items.drain(..) {
        let key = normalized_key(&item.content);
        if key.is_empty() {
            continue;
        }
        if seen.insert(key) {
            deduped.push(item);
        } else {
            conflicts_resolved += 1;
        }
    }
    next.items = deduped;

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
            if seen.contains(&norm) {
                continue;
            }
            seen.insert(norm);
            next.items.push(DreamMemoryItem {
                id: next_id("dream"),
                category: cat.to_string(),
                content: line.to_string(),
                temporal_state: "active".to_string(),
                scope: "global".to_string(),
                pinned: false,
                confidence: 78,
                sources: vec![source.clone()],
                legacy_id: None,
                created_at_ms: if ts > 0 { ts } else { now },
                updated_at_ms: now,
            });
            added += 1;
            cue_added += 1;
            if cue_added >= 8 {
                break;
            }
        }
    }

    trim_items(&mut next.items);
    let generated_summary = build_local_summary(&next.items);
    if !generated_summary.is_empty() && generated_summary != next.summary_md {
        next.summary_md = generated_summary;
        updated += 1;
    }

    let note = format!(
        "本地启发巩固完成：扫描中枢 {} 条、Swarm {} 条、RollLog {} 会话",
        digest.nexus_msgs.len(),
        digest.swarm_msgs.len(),
        digest.scanned_rollout_sessions
    );
    (added, updated, expired, conflicts_resolved, note)
}

fn apply_llm_output(
    next: &mut DreamingState,
    llm: LlmDreamOutput,
    now: u64,
) -> (usize, usize, usize, usize, String) {
    let old_by_id: BTreeMap<String, DreamMemoryItem> = next
        .items
        .iter()
        .map(|it| (it.id.clone(), it.clone()))
        .collect();
    let pinned_existing: Vec<DreamMemoryItem> =
        next.items.iter().filter(|it| it.pinned).cloned().collect();

    let mut merged: Vec<DreamMemoryItem> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut added = 0usize;
    let mut updated = 0usize;
    let mut expired = 0usize;

    // Preserve all pinned entries first so LLM output can never drop them.
    for p in pinned_existing {
        seen.insert(normalized_key(&p.content));
        merged.push(p);
    }

    for item in llm.items {
        let content = item.content.trim().to_string();
        if content.is_empty() {
            continue;
        }
        let norm = normalized_key(&content);
        if seen.contains(&norm) {
            continue;
        }
        seen.insert(norm);

        let temporal = normalize_temporal(&item.temporal_state);
        if temporal == "expired" {
            expired += 1;
        }
        let existing = item.id.as_deref().and_then(|id| old_by_id.get(id));
        if existing.is_some() {
            updated += 1;
        } else {
            added += 1;
        }
        merged.push(DreamMemoryItem {
            id: existing
                .map(|e| e.id.clone())
                .unwrap_or_else(|| next_id("dream")),
            category: normalize_category(&item.category),
            content,
            temporal_state: temporal,
            scope: if item.scope.trim().is_empty() {
                existing
                    .map(|e| normalize_scope(&e.scope))
                    .unwrap_or_else(|| "global".to_string())
            } else {
                normalize_scope(&item.scope)
            },
            pinned: item.pinned || existing.is_some_and(|e| e.pinned),
            confidence: item.confidence.unwrap_or(88).min(100),
            sources: if item.sources.is_empty() {
                vec!["dreaming".to_string()]
            } else {
                item.sources
            },
            legacy_id: existing.and_then(|e| e.legacy_id.clone()),
            created_at_ms: existing.map(|e| e.created_at_ms).unwrap_or(now),
            updated_at_ms: now,
        });
    }

    trim_items(&mut merged);
    next.items = merged;
    if !llm.summary_md.trim().is_empty() {
        next.summary_md = llm.summary_md.trim().to_string();
    } else if next.summary_md.trim().is_empty() {
        next.summary_md = build_local_summary(&next.items);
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

pub(crate) async fn run_dream_cycle(
    state: &AppState,
    force: bool,
    prefer_llm: bool,
) -> Result<bool, String> {
    let started_at_ms = now_ms();
    let cfg = state.config.read().await.plugins.clone();
    if cfg.is_plugin_disabled(PLUGIN_ID) {
        return Err(format!("插件 {PLUGIN_ID} 已停用，请在插件面板启用"));
    }
    let digest = collect_rolllog_digest(state, &cfg).await;
    let current = state.dreaming_state.read().await.clone();

    if !force && current.last_dream_at_ms > 0 && digest.watermark_ms <= current.last_source_watermark_ms
    {
        return Ok(false);
    }

    let target_model = if !cfg.rolllog_dreaming.synthesis_model.trim().is_empty() {
        cfg.rolllog_dreaming.synthesis_model.trim().to_string()
    } else {
        digest.brain_model.clone()
    };

    let llm_result = if prefer_llm && !cfg.is_plugin_disabled("magpie") {
        try_llm_dream_synthesis(state, &target_model, &current, &digest).await
    } else {
        None
    };

    let finished_at_ms = now_ms();
    let mut next = current;
    let (mode, model_used, added, updated, expired, conflicts_resolved, note) =
        if let Some(llm) = llm_result {
            let (a, u, e, c, n) = apply_llm_output(&mut next, llm, finished_at_ms);
            ("llm-synthesis".to_string(), target_model, a, u, e, c, n)
        } else {
            let (a, u, e, c, n) =
                apply_local_heuristic_consolidation(&mut next, &digest, finished_at_ms);
            (
                "local-heuristic".to_string(),
                "local".to_string(),
                a,
                u,
                e,
                c,
                n,
            )
        };

    next.agent_signals = digest.agent_signals.clone();
    let local_brief = build_cross_agent_brief(&digest);
    if !local_brief.is_empty() && (mode != "llm-synthesis" || next.cross_agent_brief.trim().is_empty())
    {
        next.cross_agent_brief = local_brief;
    }

    next.last_dream_at_ms = finished_at_ms;
    next.last_source_watermark_ms = digest.watermark_ms.max(finished_at_ms);
    next.runs.insert(
        0,
        DreamRunRecord {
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

    persist_dreaming_state(&state.dreaming_state_path, &next)?;
    maybe_sync_memory_md(state, &cfg, &next);
    *state.dreaming_state.write().await = next;
    Ok(true)
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct DreamNowParams {
    force: Option<bool>,
    prefer_llm: Option<bool>,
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
            "dreamNow" => {
                let args: DreamNowParams = decode(params)?;
                let _ = run_dream_cycle(
                    state,
                    args.force.unwrap_or(true),
                    args.prefer_llm.unwrap_or(true),
                )
                .await?;
                Ok(state_payload(state).await)
            }
            "saveSummary" => {
                let args: SaveSummaryParams = decode(params)?;
                if let Some(takeover) = args.takeover_nexus {
                    let mut cfg_guard = state.config.write().await;
                    let mut next_cfg = cfg_guard.clone();
                    next_cfg.plugins.rolllog_dreaming.takeover_nexus = takeover;
                    persist_config(state, &next_cfg)?;
                    *cfg_guard = next_cfg;
                }
                let cfg = state.config.read().await.plugins.clone();
                let mut guard = state.dreaming_state.write().await;
                guard.summary_md = args.summary_md.trim().to_string();
                persist_dreaming_state(&state.dreaming_state_path, &guard)?;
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
                let mut guard = state.dreaming_state.write().await;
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
                    existing.updated_at_ms = now;
                } else {
                    guard.items.insert(
                        0,
                        DreamMemoryItem {
                            id: target_id.unwrap_or_else(|| next_id("dream")),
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
                            created_at_ms: now,
                            updated_at_ms: now,
                        },
                    );
                    trim_items(&mut guard.items);
                }
                persist_dreaming_state(&state.dreaming_state_path, &guard)?;
                maybe_sync_memory_md(state, &cfg, &guard);
                drop(guard);
                Ok(state_payload(state).await)
            }
            "deleteItem" => {
                let args: IdParams = decode(params)?;
                let cfg = state.config.read().await.plugins.clone();
                let mut guard = state.dreaming_state.write().await;
                guard.items.retain(|it| it.id != args.id);
                persist_dreaming_state(&state.dreaming_state_path, &guard)?;
                maybe_sync_memory_md(state, &cfg, &guard);
                drop(guard);
                Ok(state_payload(state).await)
            }
            "togglePin" => {
                let args: IdParams = decode(params)?;
                let cfg = state.config.read().await.plugins.clone();
                let mut guard = state.dreaming_state.write().await;
                let item = guard
                    .items
                    .iter_mut()
                    .find(|it| it.id == args.id)
                    .ok_or_else(|| "找不到对应的记忆条目".to_string())?;
                item.pinned = !item.pinned;
                item.updated_at_ms = now_ms();
                persist_dreaming_state(&state.dreaming_state_path, &guard)?;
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
                            next_cfg
                                .plugins
                                .rolllog_dreaming
                                .apply_agents
                                .insert(canon, enabled);
                        }
                    }
                    if let Some(map) = args.source_agents {
                        for (k, v) in map {
                            let canon = canonical_target_key(&k);
                            if canon.is_empty() {
                                continue;
                            }
                            let enabled = parse_bool_value(&v, &k)?;
                            next_cfg
                                .plugins
                                .rolllog_dreaming
                                .source_agents
                                .insert(canon, enabled);
                        }
                    }
                    if let Some(def) = args.default_for_custom {
                        next_cfg.plugins.rolllog_dreaming.default_for_custom = def;
                    }
                    if let Some(takeover) = args.takeover_nexus {
                        next_cfg.plugins.rolllog_dreaming.takeover_nexus = takeover;
                    }
                    if let Some(unified) = args.unified_memory {
                        next_cfg.plugins.rolllog_dreaming.unified_memory = unified;
                    }
                    if !state.config_path.as_os_str().is_empty() {
                        persist_config(state, &next_cfg)?;
                    }
                    *cfg_guard = next_cfg;
                }
                let cfg = state.config.read().await.plugins.clone();
                let guard = state.dreaming_state.read().await;
                maybe_sync_memory_md(state, &cfg, &guard);
                drop(guard);
                Ok(state_payload(state).await)
            }
            "setTuning" => {
                let args: SetTuningParams = decode(params)?;
                {
                    let mut cfg_guard = state.config.write().await;
                    let mut next_cfg = cfg_guard.clone();
                    let r = &mut next_cfg.plugins.rolllog_dreaming;
                    if let Some(model) = args.synthesis_model {
                        if model.len() > 200 {
                            return Err("合成模型名称过长".to_string());
                        }
                        r.synthesis_model = model.trim().to_string();
                    }
                    if let Some(minutes) = args.auto_dream_minutes {
                        if minutes > 1440 {
                            return Err("自动做梦间隔不能超过 1440 分钟".to_string());
                        }
                        r.auto_dream_minutes = minutes;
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
                let guard = state.dreaming_state.read().await;
                maybe_sync_memory_md(state, &cfg, &guard);
                drop(guard);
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
                let dreaming = state.dreaming_state.read().await.clone();
                let enabled = is_enabled_for_target(&cfg, &canon);
                let prompt = render_memory_block(&cfg, &dreaming, &canon).unwrap_or_default();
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
                let legacy = state.nexus_state.read().await.memories.clone();
                let cfg = state.config.read().await.plugins.clone();
                let now = now_ms();
                let mut guard = state.dreaming_state.write().await;
                let added = import_legacy_into_state(&mut guard, &legacy);
                if guard.summary_md.trim().is_empty() && !guard.items.is_empty() {
                    guard.summary_md = build_local_summary(&guard.items);
                }
                guard.takeover_migrated = true;
                guard.runs.insert(
                    0,
                    DreamRunRecord {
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
                        note: format!("从旧版中枢记忆导入 {added} 条新条目"),
                    },
                );
                guard.runs.truncate(MAX_RUNS);
                persist_dreaming_state(&state.dreaming_state_path, &guard)?;
                maybe_sync_memory_md(state, &cfg, &guard);
                drop(guard);
                Ok(state_payload(state).await)
            }
            "reset" => {
                let args: ResetParams = decode(params)?;
                let cfg = state.config.read().await.plugins.clone();
                let mut guard = state.dreaming_state.write().await;
                if args.clear_items.unwrap_or(false) {
                    guard.items.clear();
                }
                if args.clear_summary.unwrap_or(false) {
                    guard.summary_md.clear();
                }
                if args.clear_runs.unwrap_or(false) {
                    guard.runs.clear();
                }
                persist_dreaming_state(&state.dreaming_state_path, &guard)?;
                maybe_sync_memory_md(state, &cfg, &guard);
                drop(guard);
                Ok(state_payload(state).await)
            }
            _ => Err("RollLog-Dreaming 没有此命令".to_string()),
        }
    })
}

fn background(app: AppHandle, cfg: PluginConfig) -> BoxFuture<'static, ()> {
    Box::pin(async move {
        let minutes = cfg.rolllog_dreaming.auto_dream_minutes;
        if minutes == 0 {
            std::future::pending::<()>().await;
            return;
        }
        // Delay first background check slightly so startup stays crisp.
        tokio::time::sleep(Duration::from_secs(90)).await;
        let interval = Duration::from_secs(minutes.saturating_mul(60));
        loop {
            let state = app.state::<AppState>();
            if let Ok(true) = run_dream_cycle(&state, false, true).await {
                let payload = state_payload(&state).await;
                let _ = app.emit(EVENT_UPDATED, payload);
            }
            tokio::time::sleep(interval).await;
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
        assert!(is_taking_over_nexus(&cfg));
        assert!(is_enabled_for_target(&cfg, "nexus"));
        assert!(is_enabled_for_target(&cfg, "antigravity"));
        assert!(is_enabled_for_target(&cfg, "custom:omp"));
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
                    "apply_agents": { "antigravity": false, "custom:omp": false }
                })),
            )
            .unwrap();
        assert!(!is_taking_over_nexus(&cfg));
        assert!(!is_enabled_for_target(&cfg, "agy"));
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
        cfg.rolllog_dreaming.max_prompt_chars = 520;
        let dreaming = DreamingState {
            summary_md: "用户偏好中文结论先行，前端直接写，Rust 后端注重测试覆盖。".to_string(),
            items: vec![
                DreamMemoryItem {
                    id: "1".into(),
                    category: "constraint".into(),
                    content: "所有结论必须核实一手来源。".into(),
                    temporal_state: "active".into(),
                    pinned: true,
                    confidence: 98,
                    sources: vec!["nexus".into()],
                    ..Default::default()
                },
                DreamMemoryItem {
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

        let rendered = render_memory_block(&cfg, &dreaming, "claude").unwrap();
        assert!(rendered.contains("<rolllog_dreaming_memory target=\"claude\" mode=\"unified\">"));
        assert!(rendered.contains("所有结论必须核实一手来源"));
        assert!(!rendered.contains("已过期行程条目不应注入"));
        assert!(rendered.chars().count() <= 520);

        // Unified vs isolated cross-agent memory filtering.
        let mut cross_state = dreaming.clone();
        cross_state.cross_agent_brief = "- [codex] 刚完成 Rust 插件后端测试".to_string();
        cross_state.items.push(DreamMemoryItem {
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
        cfg.rolllog_dreaming.max_prompt_chars = 2400;
        let unified_claude = render_memory_block(&cfg, &cross_state, "claude").unwrap();
        assert!(unified_claude.contains("跨 Agent 近期交接上下文"));
        assert!(unified_claude.contains("跨 Agent 共享架构结论"));
        cfg.rolllog_dreaming.unified_memory = false;
        let isolated_claude = render_memory_block(&cfg, &cross_state, "claude").unwrap();
        assert!(isolated_claude.contains("mode=\"isolated\""));
        assert!(!isolated_claude.contains("跨 Agent 近期交接上下文"));
        assert!(!isolated_claude.contains("跨 Agent 共享架构结论"));
        cfg.rolllog_dreaming.unified_memory = true;

        // Stripping injected block prevents RollLog feedback loops.
        let combined = prepend_prompt_memory("帮我检查 cargo test", Some(&rendered));
        assert_eq!(strip_injected_memory_blocks(&combined), "帮我检查 cargo test");

        // Disabling a single agent stops injection for that agent only.
        cfg.rolllog_dreaming
            .apply_agents
            .insert("claude".into(), false);
        assert!(render_memory_block(&cfg, &dreaming, "claude").is_none());
        assert!(render_memory_block(&cfg, &dreaming, "codex").is_some());

        // Disabling the plugin stops injection everywhere and releases Nexus takeover.
        cfg.set_plugin_disabled_for_test(PLUGIN_ID);
        assert!(!is_taking_over_nexus(&cfg));
        assert!(render_memory_block(&cfg, &dreaming, "codex").is_none());
    }

    #[tokio::test]
    async fn dream_cycle_preserves_pinned_and_imports_legacy() {
        let state = test_state();
        {
            let mut nexus = state.nexus_state.write().await;
            nexus.memories.push(NexusMemory {
                id: "legacy-1".into(),
                tag: "偏好".into(),
                content: "默认使用中文短句汇报".into(),
                pinned: true,
                created_at_ms: 1000,
            });
            nexus.messages.push(crate::models::NexusMessage {
                id: "m1".into(),
                role: "user".into(),
                content: "记住以后所有批量脚本必须保留回滚逻辑".into(),
                timestamp_ms: 2000,
                ..Default::default()
            });
        }
        {
            let mut cfg = state.config.write().await;
            cfg.plugins.rolllog_dreaming.scan_agent_logs = false;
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
        assert!(items.iter().any(|it| it["content"] == "默认使用中文短句汇报" && it["pinned"] == true));
        assert!(items.iter().any(|it| it["content"].as_str().unwrap_or("").contains("回滚逻辑")));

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

        let preview = plugin_invoke(&state, PLUGIN_ID, "previewPrompt", json!({"target": "codex"}))
            .await
            .unwrap();
        assert_eq!(preview["enabled"], false);
        assert_eq!(preview["prompt"], "");
    }
}
