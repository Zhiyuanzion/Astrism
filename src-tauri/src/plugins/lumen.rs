//! Lumen: per-project living workspace state plugin (project status, user
//! requirements, work trail, and optional architecture cache).
//!
//! Storage is isolated under `<config_dir>/lumen/<sha256_16(canonical_cwd)>.json`
//! so Lumen never writes files into user repositories.

use crate::commands::write_atomic;
use crate::models::{now_ms, AppState};
use crate::plugins::{decode, Plugin, PluginConfig};
use futures_util::future::BoxFuture;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

pub(crate) mod aureole;

pub(super) const PLUGIN: Plugin = Plugin {
    after_configure: None,
    native_gateway: None,
    default_disabled: false,
    id: PLUGIN_ID,
    commands: &[
        "getState",
        "refreshProject",
        "upsertRequirement",
        "deleteRequirement",
        "setSummary",
        "recordTrail",
        "clearTrail",
        "listProjects",
        "previewPrompt",
        "synthesizeProject",
        "getSessionState",
        "setSessionGoal",
        "upsertSessionRequirement",
        "deleteSessionRequirement",
        "recordSessionTrail",
        "clearSessionTrail",
        "synthesizeSession",
    ],
    menu: &[],
    settings,
    configure,
    invoke,
    background,
};

mod config;
mod state;
mod git;
mod identifiers;
mod prompt;
mod synthesis;
mod api;
mod hooks;

pub(crate) use config::*;
pub(crate) use state::*;
pub(crate) use git::*;
pub(crate) use identifiers::*;
pub(crate) use prompt::*;
pub(crate) use synthesis::*;
pub(crate) use api::*;
pub(crate) use hooks::*;

#[cfg(test)]
mod corrupt_state_tests {
    #[test]
    fn corrupt_lumen_state_is_preserved_and_saves_fail_loudly() {
        let dir = std::env::temp_dir().join(format!("lumen-corrupt-{}", super::now_ms()));
        let _ = std::fs::create_dir_all(&dir);
        let path = super::project_file_path(&dir, "D:/proj").unwrap();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"{broken").unwrap();
        let state = super::load_project_state(&dir, "D:/proj");
        assert!(!state.load_error.is_empty());
        assert!(super::save_project_state(&dir, &state).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"{broken");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

impl crate::plugins::PluginConfig {
    pub(crate) fn lumen(&self) -> config::Config { self.typed("lumen") }
    pub(crate) fn set_lumen(&mut self, v: config::Config) { self.set_typed("lumen", &v); }
}
