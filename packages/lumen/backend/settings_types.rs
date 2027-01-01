pub const PLUGIN_ID: &str = "lumen";

pub const EVENT_UPDATED: &str = "lumen-updated";

pub const DEFAULT_MAX_TRAIL_ITEMS: usize = 120;

pub const DEFAULT_MAX_PROMPT_CHARS: usize = 1500;

pub const DEFAULT_AUREOLE_COMPACTION_PERCENT: usize = 60;

pub const MAX_DIRTY_FILES: usize = 60;

pub const MAX_RECENT_COMMITS: usize = 5;

pub const MAX_COMMIT_TRAIL_ITEMS: usize = 30;

pub const MAX_TRAIL_FILES: usize = 24;

pub const MAX_REQUIREMENT_TOMBSTONES: usize = 200;

pub const MAX_ACTIVE_WORK_IDENTIFIERS: usize = 12;

pub const MAX_IDENTIFIER_CHARS: usize = 80;

pub const MAX_GIT_OUTPUT_BYTES: usize = 256 * 1024;

pub const GIT_TIMEOUT_MS: u64 = 4_000;

pub const BACKGROUND_POLL_SECS: u64 = 30;

pub const AUTO_SESSION_SUMMARY_MIN_NEW_CHARS: usize = 12_000;

pub const AUTO_SESSION_SUMMARY_MIN_NEW_TURNS: usize = 12;

pub static NEXT_SEQ: AtomicU64 = AtomicU64::new(0);

pub fn next_id(prefix: &str) -> String {
    let seq = NEXT_SEQ.fetch_add(1, Ordering::Relaxed);
    format!("{prefix}-{}-{seq}", now_ms())
}

pub fn default_true() -> bool {
    true
}

pub fn default_max_trail_items() -> usize {
    DEFAULT_MAX_TRAIL_ITEMS
}

pub fn default_max_prompt_chars() -> usize {
    DEFAULT_MAX_PROMPT_CHARS
}

pub fn default_requirement_status() -> String {
    "active".to_string()
}

pub fn default_trail_kind() -> String {
    "manual".to_string()
}

pub fn default_aureole_compaction_percent() -> usize {
    DEFAULT_AUREOLE_COMPACTION_PERCENT
}

pub fn default_fill_mode() -> String {
    "agent".to_string()
}

pub fn normalize_fill_mode(raw: &str) -> Result<String, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "agent" => Ok("agent".to_string()),
        "model" => Ok("model".to_string()),
        "both" => Ok("both".to_string()),
        _ => Err("填充模式应为 agent、model 或 both".to_string()),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Config {
    #[serde(default = "default_true")]
    pub auto_track_git: bool,
    #[serde(default = "default_true")]
    pub auto_extract_requirements: bool,
    #[serde(default = "default_max_trail_items")]
    pub max_trail_items: usize,
    #[serde(default = "default_max_prompt_chars")]
    pub max_prompt_chars: usize,
    #[serde(default = "default_aureole_compaction_percent")]
    pub aster_compaction_percent: usize,
    #[serde(default = "default_fill_mode")]
    pub fill_mode: String,
    #[serde(default)]
    pub synthesis_model: String,
    pub synthesis_provider: String,
    pub synthesis_cli_path: String,
    pub synthesis_cli_model: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            auto_track_git: true,
            auto_extract_requirements: true,
            max_trail_items: DEFAULT_MAX_TRAIL_ITEMS,
            max_prompt_chars: DEFAULT_MAX_PROMPT_CHARS,
            aster_compaction_percent: DEFAULT_AUREOLE_COMPACTION_PERCENT,
            fill_mode: default_fill_mode(),
            synthesis_model: String::new(),
            synthesis_provider: DEFAULT_SYNTHESIS_PROVIDER.into(),
            synthesis_cli_path: String::new(),
            synthesis_cli_model: String::new(),
        }
    }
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
