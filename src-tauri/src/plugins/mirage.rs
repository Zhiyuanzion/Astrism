//! Mirage: long-term memory consolidation and hybrid retrieval.
//! Scans Stella conversations, Galaxia rooms, legacy memories, and
//! local Agent session transcripts to synthesize a living user profile & structured
//! memory items, taking over Stella memory and injecting per-agent memory slices.

use crate::commands::stella::write_memory_md_raw;
use crate::commands::{aureole_agent, persist_config, transcripts, write_atomic};
use crate::models::{now_ms, AppState, HerdrTurn, StellaMemory};
use crate::commands::herdr::AgentChatSession;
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

pub(super) const PLUGIN: Plugin = Plugin {
    after_configure: None,
    native_gateway: None,
    default_disabled: false,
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

mod config;
mod types;
mod text;
mod search;
mod prompt;
mod state;
mod api;
mod extract;
mod consolidate;

pub(crate) use config::*;
pub(crate) use types::*;
pub(crate) use text::*;
pub(crate) use search::*;
pub(crate) use prompt::*;
pub(crate) use state::*;
pub(crate) use api::*;
pub(crate) use extract::*;
pub(crate) use consolidate::*;

#[cfg(test)]
mod corrupt_state_tests {
    #[test]
    fn corrupt_mirage_state_is_never_silently_overwritten() {
        let dir = std::env::temp_dir().join(format!("mirage-corrupt-{}", super::now_ms()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("mirage-state.json");
        std::fs::write(&path, b"{not valid json").unwrap();
        let loaded = super::load_persisted_state(&path, &[]);
        assert!(!loaded.load_error.is_empty());
        assert!(super::persist_mirage_state(&path, &loaded).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"{not valid json");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod regression {
    use super::*;

    #[test]
    fn native_panel_and_tui_history_is_incremental() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("config.json");
        let panel = AgentChatSession { id: "chat-native-fixture".into(), agent: "native".into(),
            cwd: dir.path().to_string_lossy().into_owned(), title: "Panel".into(), ..Default::default() };
        let terminal = AgentChatSession { id: "chat-tui-fixture".into(), title: "Terminal".into(), ..panel.clone() };
        let tui = dir.path().join("tui_sessions");
        let transcripts = dir.path().join("native_sessions");
        fs::create_dir_all(&tui).unwrap();
        fs::create_dir_all(&transcripts).unwrap();
        fs::write(tui.join(format!("{}.json", terminal.id)), serde_json::to_vec(&terminal).unwrap()).unwrap();
        for session in [&panel, &terminal] {
            let turns = json!([
                {"id":"u","role":"user","timestamp":"2026-01-01T00:00:00+00:00","blocks":[
                    {"block_type":"text","text":format!("{} durable preference", session.title),"is_error":false}]},
                {"id":"a","role":"assistant","timestamp":"2026-01-01T00:00:01+00:00","blocks":[
                    {"block_type":"text","text":"Assistant conjecture must not become memory","is_error":false}]}
            ]);
            fs::write(transcripts.join(format!("{}.json", session.id)), turns.to_string()).unwrap();
        }
        let mut snippets = Vec::new();
        let mut signals = BTreeMap::new();
        let (scanned, watermark) = collect_native_sources(&config, vec![panel.clone()], 0,
            None, &mut snippets, &mut signals);
        assert_eq!(scanned, 2);
        assert_eq!(snippets.len(), 2);
        assert!(snippets.iter().all(|(source, text, _)| source == "native:user" && text.contains("durable preference")));
        let mut next = Vec::new();
        let (scanned, same) = collect_native_sources(&config, vec![panel], watermark,
            signals.get("native"), &mut next, &mut BTreeMap::new());
        assert_eq!(scanned, 0);
        assert_eq!(same, watermark);
        assert!(next.is_empty());
    }

    #[test]
    fn dream_can_add_memory_after_old_capacity() {
        let mut state = MirageState::default();
        for i in 0..80 {
            state.items.push(MirageMemoryItem { id: format!("old-{i}"), content: format!("Existing fact {i}"),
                scope: "global".into(), category: "fact".into(), temporal_state: "active".into(), ..Default::default() });
        }
        let output = serde_json::from_value(json!({"items":[{"content":"Distinct new preference","category":"preference"}]})).unwrap();
        let (added, _, _, _, _) = apply_llm_output(&mut state, output, now_ms());
        assert_eq!(added, 1);
        assert_eq!(state.items.len(), 81);
    }
}

impl crate::plugins::PluginConfig {
    pub(crate) fn mirage(&self) -> config::Config { self.typed_alias("mirage", "rolllog_dreaming") }
    pub(crate) fn set_mirage(&mut self, v: config::Config) {
        self.set_typed("mirage", &v);
        self.plugin_states.remove("rolllog_dreaming");
    }
}
