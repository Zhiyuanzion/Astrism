use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use tokio::sync::RwLock;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct HubConfig {
    pub herdr_hc_path: String,
    #[serde(flatten)]
    pub plugins: crate::plugins::PluginConfig,
    pub theme: String,
    pub agent_disabled: Vec<String>,
    pub custom_agents: Vec<CustomAgent>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CustomAgent {
    pub id: String,
    pub name: String,
    pub command: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub adapter: Option<AgentAdapterProfile>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct AgentAdapterProfile {
    pub transport: String,
    pub args: Vec<String>,
    pub description: String,
    pub load_session: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub registry: Option<RegistryInstall>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub models: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permissions: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transcripts: Option<TranscriptStoreSpec>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct TranscriptStoreSpec {
    pub format: String,
    pub root: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RegistryInstall {
    pub id: String,
    pub version: String,
    pub distribution: String,
    pub directory: String,
    pub env: std::collections::BTreeMap<String, String>,
}

/// Official distributions that provide a connection for an existing plugin.
pub const AGENT_REGISTRY_IDS: &[(&str, &str)] = &[
    ("agent-codex", "codex-acp"),
    ("agent-claude", "claude-acp"),
    ("agent-pi", "pi-acp"),
    ("agent-agy", "antigravity-acp"),
];

impl CustomAgent {
    pub fn registry_plugin(&self) -> Option<&'static str> {
        let registration = self.adapter.as_ref()?.registry.as_ref()?;
        AGENT_REGISTRY_IDS.iter().find(|(_, id)| *id == registration.id).map(|(plugin, _)| *plugin)
    }
}

impl HubConfig {
    pub(crate) fn install_agent_package(&mut self, package: crate::plugins::agents::AgentPackage) -> Result<(), String> {
        use crate::plugins::agents;
        let spec = agents::external_spec(&package.id).ok_or("不是可下载的 Agent 适配器")?;
        package.validate(spec)?;
        if !self.plugins.is_plugin_installed(spec.plugin_id) {
            self.plugins.installed_agent_packages.insert(package.id.clone(), package);
            self.plugins.set_agent_plugin_enabled(spec.agent_key, true);
            self.agent_disabled.retain(|d| agents::canonical_key(d) != Some(spec.agent_key));
        }
        Ok(())
    }

    pub(crate) fn remove_agent_package(&mut self, id: &str) -> Result<Vec<CustomAgent>, String> {
        use crate::plugins::agents;
        let spec = agents::external_spec(id).ok_or("该插件不可卸载")?;
        let removed: Vec<_> = self.custom_agents.iter()
            .filter(|a| a.registry_plugin() == Some(spec.plugin_id)).cloned().collect();
        self.custom_agents.retain(|a| a.registry_plugin() != Some(spec.plugin_id));
        self.agent_disabled.retain(|d| !removed.iter().any(|a| &a.id == d)
            && agents::canonical_key(d) != Some(spec.agent_key));
        self.plugins.installed_agent_packages.remove(id);
        self.plugins.enabled_plugins.remove(id);
        self.plugins.disabled_plugins.remove(id);
        Ok(removed)
    }

    pub fn registry_connection(&self, key: &str) -> Option<&CustomAgent> {
        let plugin = crate::plugins::agents::plugin_id_for(key)?;
        self.custom_agents.iter().find(|a| a.registry_plugin() == Some(plugin)
            && !self.agent_disabled.contains(&a.id))
    }
}

impl Default for HubConfig {
    fn default() -> Self {
        Self {
            herdr_hc_path: String::new(),
            plugins: Default::default(),
            theme: "auto".to_string(),
            agent_disabled: Vec::new(),
            custom_agents: Vec::new(),
        }
    }
}

pub struct AppState {
    pub http: reqwest::Client,
    pub config: RwLock<HubConfig>,
    pub config_path: PathBuf,
    pub plugin_events: crate::plugins::PluginEvents,
    pub window_state_path: PathBuf,
    pub last_maximized: AtomicBool,
    pub herdr: crate::commands::herdr::HerdClient,
    pub agent_sessions_path: PathBuf,
    pub agent_sessions: RwLock<Vec<crate::commands::herdr::AgentChatSession>>,
    pub subagent_ext_path: PathBuf,
    pub stella_state_path: PathBuf,
    pub stella_state: RwLock<StellaState>,
    pub mirage_state_path: PathBuf,
    pub mirage_state: RwLock<crate::plugins::mirage::MirageState>,
    pub mcp: Option<std::sync::Arc<crate::mcp_bridge::McpBridge>>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct StellaToolTrace {
    pub id: String,
    pub name: String,
    pub label: String,
    pub summary: String,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ref_id: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GalaxiaMemberSpec {
    pub agent_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_effort: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct StellaStep {
    pub id: String,
    pub title: String,
    pub kind: String,
    pub target: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    pub payload: String,
    pub interval_minutes: Option<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub swarm_members: Vec<GalaxiaMemberSpec>,
    pub enabled: bool,
    pub status: String,
    pub ref_id: Option<String>,
    pub result: Option<String>,
    pub error: Option<String>,
}

impl Default for StellaStep {
    fn default() -> Self {
        Self {
            id: String::new(),
            title: String::new(),
            kind: "agent".to_string(),
            target: String::new(),
            cwd: None,
            payload: String::new(),
            interval_minutes: None,
            swarm_members: Vec::new(),
            enabled: true,
            status: "pending".to_string(),
            ref_id: None,
            result: None,
            error: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct StellaPlan {
    pub summary: String,
    pub steps: Vec<StellaStep>,
    pub status: String,
}

impl Default for StellaPlan {
    fn default() -> Self {
        Self {
            summary: String::new(),
            steps: Vec::new(),
            status: "draft".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct StellaMessage {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub iris_feature_key: Option<String>,
    pub id: String,
    pub role: String,
    pub content: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thinking_text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_effort: Option<String>,
    pub plan: Option<StellaPlan>,
    pub mission_id: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_traces: Vec<StellaToolTrace>,
    pub timestamp_ms: u64,
}

impl Default for StellaMessage {
    fn default() -> Self {
        Self {
            iris_feature_key: None,
            id: String::new(),
            role: "system".to_string(),
            content: String::new(),
            thinking_text: None,
            mode: None,
            reasoning_effort: None,
            plan: None,
            mission_id: None,
            tool_traces: Vec::new(),
            timestamp_ms: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct StellaMission {
    pub id: String,
    pub goal: String,
    pub status: String,
    pub steps: Vec<StellaStep>,
    pub created_at_ms: u64,
    pub updated_at_ms: u64,
}

impl Default for StellaMission {
    fn default() -> Self {
        Self {
            id: String::new(),
            goal: String::new(),
            status: "active".to_string(),
            steps: Vec::new(),
            created_at_ms: 0,
            updated_at_ms: 0,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StellaMemory {
    pub id: String,
    pub tag: String,
    pub content: String,
    pub pinned: bool,
    pub created_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct StellaSchedule {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub target: String,
    pub payload: String,
    pub interval_minutes: u64,
    pub enabled: bool,
    pub last_run_ms: Option<u64>,
    pub next_run_ms: u64,
    pub last_status: Option<String>,
}

impl Default for StellaSchedule {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            kind: "agent".to_string(),
            target: String::new(),
            payload: String::new(),
            interval_minutes: 60,
            enabled: false,
            last_run_ms: None,
            next_run_ms: 0,
            last_status: None,
        }
    }
}

fn default_stella_brain_mode() -> String {
    "work".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct StellaState {
    pub chief_name: String,
    pub chief_avatar: String,
    #[serde(default)]
    pub stella_avatar_migrated: bool,
    pub brain_model: String,
    pub brain_reasoning_effort: Option<String>,
    #[serde(default = "default_stella_brain_mode")]
    pub brain_mode: String,
    pub brain_agent: String,
    pub brain_terminal_id: Option<String>,
    pub messages: Vec<StellaMessage>,
    pub missions: Vec<StellaMission>,
    pub memories: Vec<StellaMemory>,
    pub schedules: Vec<StellaSchedule>,
    pub swarm_rooms: Vec<GalaxiaRoom>,
}

impl Default for StellaState {
    fn default() -> Self {
        Self {
            chief_name: "Stella".to_string(),
            chief_avatar: "assets/gijinka/stella.webp".to_string(),
            stella_avatar_migrated: true,
            brain_model: String::new(),
            brain_reasoning_effort: None,
            brain_mode: default_stella_brain_mode(),
            brain_agent: "antigravity".to_string(),
            brain_terminal_id: None,
            messages: Vec::new(),
            missions: Vec::new(),
            memories: Vec::new(),
            schedules: Vec::new(),
            swarm_rooms: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct GalaxiaMember {
    #[serde(default)]
    pub id: String,
    pub agent_type: String,
    pub display_name: String,
    pub role: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar: Option<String>,
    pub model: Option<String>,
    pub reasoning_effort: Option<String>,
    pub agent_session_id: Option<String>,
    pub status: String,
}

impl GalaxiaMember {
    pub fn effective_id(&self) -> &str {
        let trimmed = self.id.trim();
        if !trimmed.is_empty() {
            trimmed
        } else {
            self.agent_type.as_str()
        }
    }
}

impl Default for GalaxiaMember {
    fn default() -> Self {
        Self {
            id: String::new(),
            agent_type: String::new(),
            display_name: String::new(),
            role: String::new(),
            avatar: None,
            model: None,
            reasoning_effort: None,
            agent_session_id: None,
            status: "waiting".to_string(),
        }
    }
}

fn default_galaxia_message_kind() -> String {
    "message".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct GalaxiaMessage {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seq: Option<u32>,
    #[serde(default = "default_galaxia_message_kind")]
    pub kind: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub refs: Vec<String>,
    pub sender_type: String,
    pub sender_name: String,
    pub agent_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member_id: Option<String>,
    pub content: String,
    pub mentions: Vec<String>,
    pub proactive: bool,
    pub timestamp_ms: u64,
}

impl Default for GalaxiaMessage {
    fn default() -> Self {
        Self {
            id: String::new(),
            seq: None,
            kind: default_galaxia_message_kind(),
            refs: Vec::new(),
            sender_type: "system".to_string(),
            sender_name: String::new(),
            agent_type: None,
            member_id: None,
            content: String::new(),
            mentions: Vec::new(),
            proactive: false,
            timestamp_ms: 0,
        }
    }
}

impl GalaxiaMessage {
    pub fn ref_label(&self) -> Option<String> {
        self.seq.map(|n| format!("#{n}"))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct GalaxiaRoom {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hive: Option<HiveRun>,
    pub title: String,
    pub goal: String,
    pub project_dir: String,
    pub members: Vec<GalaxiaMember>,
    pub messages: Vec<GalaxiaMessage>,
    pub relay_enabled: bool,
    pub created_at_ms: u64,
    pub updated_at_ms: u64,
}

fn default_dispersion_mode() -> String {
    "confirm".to_string()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct PendingDispersionTask {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worktree: Option<crate::worktrees::TaskTree>,
    pub id: String,
    pub agent: String,
    pub role: String,
    pub task: String,
    #[serde(default)]
    pub files_boundary: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thinking: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub permission_mode: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct PendingDispersion {
    pub id: String,
    pub plan: String,
    #[serde(default)]
    pub tasks: Vec<PendingDispersionTask>,
    #[serde(default)]
    pub created_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct HiveRun {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    pub mode: String,
    #[serde(default = "default_dispersion_mode")]
    pub dispersion_mode: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_dispersion: Option<PendingDispersion>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lead_agent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_agent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lead_model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lead_thinking: Option<String>,
    pub turn: u32,
    pub max_turns: u32,
    pub max_concurrency: u32,
    pub handoff_count: u32,
    pub max_handoffs: u32,
    pub paused: bool,
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_session: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub handoff_chain: Vec<String>,
    pub steps: Vec<HiveStep>,
}

impl Default for HiveRun {
    fn default() -> Self {
        Self {
            origin: None,
            mode: String::new(),
            dispersion_mode: default_dispersion_mode(),
            pending_dispersion: None,
            lead_agent: None,
            active_agent: None,
            lead_model: None,
            lead_thinking: None,
            turn: 0,
            max_turns: 0,
            max_concurrency: 0,
            handoff_count: 0,
            max_handoffs: 0,
            paused: false,
            status: String::new(),
            source_session: None,
            source_title: None,
            summary: None,
            error: None,
            handoff_chain: Vec::new(),
            steps: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct HiveStep {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub files_boundary: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worktree: Option<crate::worktrees::TaskTree>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worktree_state: Option<String>,
    pub id: String,
    pub agent: String,
    pub kind: String,
    pub status: String,
    pub turn: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reply_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thinking: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub permission_mode: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub started_at_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finished_at_ms: Option<u64>,
}

impl Default for GalaxiaRoom {
    fn default() -> Self {
        Self {
            hive: None,
            id: String::new(),
            title: String::new(),
            goal: String::new(),
            project_dir: String::new(),
            members: Vec::new(),
            messages: Vec::new(),
            relay_enabled: true,
            created_at_ms: 0,
            updated_at_ms: 0,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct OrchestratorDocs {
    pub default_profile_revision: u32,
    pub differing_defaults: Vec<String>,
    pub soul_md: String,
    pub agents_md: String,
    pub user_md: String,
    pub memory_md: String,
    pub docs_dir: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct WindowStatePayload {
    pub maximized: bool,
    pub focused: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HerdrSession {
    pub id: String,
    pub instance_id: Option<String>,
    pub exit_code: Option<i64>,
    pub title: String,
    pub agent: String,
    pub model: Option<String>,
    pub status: String,
    pub project: String,
    pub is_live: bool,
    pub updated_at: Option<String>,
    pub labels: Value,
    pub raw: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HerdrTurnBlock {
    pub block_type: String,
    pub text: Option<String>,
    pub tool_use_id: Option<String>,
    pub tool_name: Option<String>,
    pub input_preview: Option<String>,
    pub output_preview: Option<String>,
    pub is_error: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HerdrTurn {
    pub id: String,
    pub role: String,
    pub timestamp: Option<String>,
    pub blocks: Vec<HerdrTurnBlock>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HerdrConversationDetail {
    pub id: String,
    pub title: String,
    pub agent_type: String,
    pub model: Option<String>,
    pub total_turns: usize,
    pub turns: Vec<HerdrTurn>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HerdrLogEvent {
    pub session_id: String,
    pub seq: Option<u64>,
    pub kind: String,
    pub content: String,
    pub timestamp_ms: u64,
    pub raw: Option<Value>,
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod market_tests {
    use super::*;

    #[test]
    fn agent_package_install_and_removal_preserve_settings() {
        let mut cfg = HubConfig::default();
        for spec in crate::plugins::agents::ALL_SPECS.iter().filter(|s| s.agent_key != "native") {
            assert!(!cfg.plugins.is_plugin_installed(spec.plugin_id));
        }
        assert!(cfg.plugins.is_plugin_installed("agent-native"));
        let mut package: crate::plugins::agents::AgentPackage = serde_json::from_str(
            include_str!("../../market/agent-kimi/package-v1.json")).unwrap();
        // Package data can evolve without an equality lock to compiled metadata.
        package.version = "1.1.0".into();
        package.definition.as_mut().unwrap()["permissions"][0]["label"] = "更新的选项".into();
        cfg.install_agent_package(package).unwrap();
        cfg.plugins.agents.kimi.cli_path = "custom-kimi".into();
        let mut cfg: HubConfig = serde_json::from_str(&serde_json::to_string(&cfg).unwrap()).unwrap();
        assert!(crate::plugins::require_agent(&cfg.plugins, "kimi").is_ok());
        assert_eq!(cfg.plugins.installed_agent_packages["agent-kimi"]
            .definition.as_ref().unwrap()["permissions"][0]["label"], "更新的选项");
        cfg.remove_agent_package("agent-kimi").unwrap();
        let cfg: HubConfig = serde_json::from_str(&serde_json::to_string(&cfg).unwrap()).unwrap();
        assert!(crate::plugins::require_agent(&cfg.plugins, "kimi").is_err());
        assert_eq!(cfg.plugins.agents.kimi.cli_path, "custom-kimi");
    }
}
