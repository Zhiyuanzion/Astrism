use super::*;

pub const PLUGIN_ID: &str = "mirage";

pub const EVENT_UPDATED: &str = "mirage-updated";

pub const MAX_RUNS: usize = 20;

pub const STALE_PLANNED_MS: u64 = 30 * 24 * 60 * 60 * 1000;

pub const DEFAULT_SEARCH_LIMIT: usize = 8;

pub const MAX_SEARCH_LIMIT: usize = 30;

pub const EXTRACTION_ERROR_MAX_CHARS: usize = 200;

pub const SUBSET_DISCLAIMER: &str =
    "注：以上仅为自动召回子集，如需更多历史请调用 mirage_search。";

pub const SLEEP_CONSOLIDATION_JACCARD_THRESHOLD: f64 = 0.55;

pub const LEGACY_STATE_FILES: &[&str] = &[
    "rolllog_dreaming.json",
    "rolllog-dreaming.json",
    "dreaming.json",
];

pub static NEXT_SEQ: AtomicU64 = AtomicU64::new(0);

// Persisted scope key shared by Stella and the legacy Nexus aliases.
pub const STELLA_TARGET: &str = "nexus";

pub const HUB_TARGETS: &[(&str, &str, &str, &str)] = &[
    (STELLA_TARGET, "Stella 主控", "hub", "hub-system-prompt"),
    ("swarm", "Galaxia 协作", "hub", "swarm-context"),
];

pub fn builtin_targets() -> Vec<(&'static str, &'static str, &'static str, &'static str)> {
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

pub fn is_builtin_target(key: &str) -> bool {
    HUB_TARGETS.iter().any(|(k, _, _, _)| *k == key)
        || crate::plugins::agents::ALL_SPECS
            .iter()
            .any(|s| s.agent_key == key)
}

pub fn next_id(prefix: &str) -> String {
    let seq = NEXT_SEQ.fetch_add(1, Ordering::Relaxed);
    format!("{prefix}-{}-{seq}", now_ms())
}

pub static DREAM_SCHEDULE_WAKE: std::sync::LazyLock<tokio::sync::Notify> =
    std::sync::LazyLock::new(tokio::sync::Notify::new);

pub fn default_apply_agents() -> BTreeMap<String, bool> {
    builtin_targets()
        .into_iter()
        .map(|(key, _, _, _)| (key.to_string(), key == STELLA_TARGET))
        .collect()
}

pub fn default_source_agents() -> BTreeMap<String, bool> {
    builtin_targets()
        .into_iter()
        .map(|(key, _, _, _)| (key.to_string(), true))
        .collect()
}

pub fn default_true() -> bool {
    true
}

pub fn default_auto_dream_minutes() -> u64 {
    30
}

pub fn default_max_prompt_chars() -> usize {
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
            synthesis_provider: crate::plugins::cli_synthesis::DEFAULT_PROVIDER.into(),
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

pub fn default_scope() -> String {
    "global".to_string()
}

pub fn bool_str(v: bool) -> &'static str {
    if v {
        "true"
    } else {
        "false"
    }
}

pub fn parse_bool_value(val: &Value, field: &str) -> Result<bool, String> {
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

pub fn settings(cfg: &PluginConfig) -> Value {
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

pub fn configure(cfg: &mut PluginConfig, patch: Value) -> Result<(), String> {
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
            "synthesis_provider" => next.synthesis_provider = crate::plugins::cli_synthesis::normalize_provider(value)?,
            "synthesis_cli_path" => next.synthesis_cli_path = crate::plugins::cli_synthesis::parse_text(value, 4096)?,
            "synthesis_cli_model" => next.synthesis_cli_model = crate::plugins::cli_synthesis::parse_text(value, 200)?,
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

pub fn canonical_target_key(raw: &str) -> String {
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

pub fn is_taking_over_stella(cfg: &PluginConfig) -> bool {
    !cfg.is_plugin_disabled(PLUGIN_ID) && cfg.mirage.takeover_nexus
}

pub fn is_enabled_for_target(cfg: &PluginConfig, target: &str) -> bool {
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

pub fn is_source_enabled_for_target(cfg: &PluginConfig, target: &str) -> bool {
    let key = canonical_target_key(target);
    if key.is_empty() {
        return false;
    }
    if let Some(&enabled) = cfg.mirage.source_agents.get(&key) {
        return enabled;
    }
    true
}

