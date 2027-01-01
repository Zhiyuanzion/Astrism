mod stella_tools;

use crate::{
    commands::herdr::HerdClient,
    models::{AppState, HubConfig},
    plugins::PluginEvents,
};
use std::sync::atomic::AtomicBool;
use tempfile::TempDir;
use tokio::sync::RwLock;

pub fn test_state() -> (TempDir, AppState) {
    let dir = TempDir::new().expect("tempdir");
    let root = dir.path();
    let state = AppState {
        http: reqwest::Client::new(),
        config: RwLock::new(HubConfig::default()),
        config_path: root.join("config.json"),
        package_registry: Default::default(),
                plugin_events: PluginEvents::default(),
        window_state_path: root.join("window.json"),
        last_maximized: AtomicBool::new(false),
        herdr: HerdClient::default(),
        agent_sessions_path: root.join("agent_sessions.json"),
        agent_sessions: RwLock::new(Vec::new()),
        subagent_ext_path: root.join("subagents.json"),
        mcp: None,
    };
    (dir, state)
}
