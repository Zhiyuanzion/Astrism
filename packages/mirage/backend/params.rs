#[derive(Default, Deserialize)]
#[serde(default)]
pub struct SearchParams {
    pub query: String,
    pub scope: Option<String>,
    pub category: Option<String>,
    pub temporal_state: Option<String>,
    pub pinned_only: Option<bool>,
    pub limit: Option<usize>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct DreamNowParams {
    pub force: Option<bool>,
    pub prefer_llm: Option<bool>,
}

#[derive(Deserialize)]
#[serde(default)]
pub struct SleepConsolidateParams {
    #[serde(alias = "dryRun")]
    pub dry_run: bool,
}

impl Default for SleepConsolidateParams {
    fn default() -> Self {
        Self { dry_run: true }
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct SaveSummaryParams {
    pub summary_md: String,
    pub takeover_nexus: Option<bool>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct UpsertItemParams {
    pub id: Option<String>,
    pub category: String,
    pub content: String,
    pub temporal_state: Option<String>,
    pub scope: Option<String>,
    pub pinned: Option<bool>,
    pub confidence: Option<u8>,
    pub sources: Option<Vec<String>>,
    #[serde(alias = "sentAt")]
    pub sent_at: Option<String>,
    #[serde(alias = "timeZone")]
    pub time_zone: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct IdParams {
    pub id: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct SetAgentPoliciesParams {
    pub apply_agents: Option<Map<String, Value>>,
    pub source_agents: Option<Map<String, Value>>,
    pub default_for_custom: Option<bool>,
    pub takeover_nexus: Option<bool>,
    pub unified_memory: Option<bool>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct SetTuningParams {
    pub synthesis_model: Option<String>,
    pub synthesis_provider: Option<String>,
    pub synthesis_cli_path: Option<String>,
    pub synthesis_cli_model: Option<String>,
    pub auto_dream_minutes: Option<u64>,
    pub max_prompt_chars: Option<usize>,
    pub scan_agent_logs: Option<bool>,
    pub takeover_nexus: Option<bool>,
    pub unified_memory: Option<bool>,
    pub default_for_custom: Option<bool>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct PreviewPromptParams {
    pub target: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct ResetParams {
    pub clear_items: Option<bool>,
    pub clear_summary: Option<bool>,
    pub clear_runs: Option<bool>,
}
