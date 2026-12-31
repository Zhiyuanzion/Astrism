mod lumen_context;
mod mirage_memory;
mod stella_tools;

use crate::{
    commands::herdr::HerdClient,
    models::{AppState, HubConfig, StellaState},
    plugins::{mirage::MirageState, PluginEvents},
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
        plugin_events: PluginEvents::default(),
        window_state_path: root.join("window.json"),
        last_maximized: AtomicBool::new(false),
        herdr: HerdClient::default(),
        agent_sessions_path: root.join("agent_sessions.json"),
        agent_sessions: RwLock::new(Vec::new()),
        subagent_ext_path: root.join("subagents.json"),
        stella_state_path: root.join("nexus_state.json"),
        stella_state: RwLock::new(StellaState::default()),
        mirage_state_path: root.join("mirage.json"),
        mirage_state: RwLock::new(MirageState::default()),
        mcp: None,
    };
    (dir, state)
}
