//! Herdr JSON-RPC over a direct pipe/socket or a fallback hc connect process.
//! Keep subscriptions, health checks and normal requests on separate connections.
//! Long-running commands own their transport until the result arrives.

pub(crate) mod acp_transport;
pub(crate) use super::approvals::acp::TRANSPORT as ACP_TRANSPORT;
mod long_turn;
pub(crate) use long_turn::Tree as LspProcessTree;
pub(crate) use long_turn::IDLE_LIMIT as COLLABORATION_IDLE_LIMIT;
pub(crate) mod onboarding;
pub(crate) use onboarding::registry_root;
pub use onboarding::*;
mod streaming;
use streaming::*;
pub(crate) mod catalog;
pub use catalog::*;
mod extension;
pub use extension::*;
pub(crate) mod slash;
pub use slash::*;
pub(crate) mod mentions;
pub use mentions::*;
pub(super) mod terminal;
mod history;
pub use history::*;

use crate::models::{
    now_ms, AppState, HerdrConversationDetail, HerdrLogEvent, HerdrSession, HerdrTurn,
    HerdrTurnBlock,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio::sync::{oneshot, Mutex as AsyncMutex, mpsc};

mod client;
mod terminals;
mod turn;
mod session;
mod handoff;
pub(crate) use handoff::*;
mod project;

pub(crate) use client::*;
pub(crate) use terminals::*;
pub(crate) use turn::*;
pub(crate) use session::*;
pub(crate) use project::*;
