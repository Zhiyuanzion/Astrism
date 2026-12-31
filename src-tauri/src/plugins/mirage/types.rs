use super::*;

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
    /// Native conversations have their own cursor: older ones were never
    /// included in the external CLI transcript scan.
    pub last_native_watermark_ms: u64,
    pub takeover_migrated: bool,
    pub extraction_health: MirageExtractionHealth,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub load_error: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MirageSearchHit {
    pub item: MirageMemoryItem,
    pub score: f64,
    pub matched_terms: Vec<String>,
}

