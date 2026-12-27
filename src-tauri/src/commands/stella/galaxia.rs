//! Autonomous manager-style Swarm orchestration (Agents-as-Tools + Handoff).
//!
//! Each round is driven by the current `active_agent` (initially `lead_agent`).
//! It receives the user goal, cwd, enabled agent plugin catalog, prior step
//! observations, and any live user steers. It returns a structured
//! `swarm-action` block (`delegate`, `handoff`, or `complete`).
mod planning;
use planning::*;
mod execution;
use execution::*;
mod dispersion;
pub use dispersion::*;
mod mcp;
pub(crate) use mcp::*;
mod monitor;
pub(crate) use monitor::*;

use super::*;
use crate::commands::{agents, herdr};
use crate::models::{HiveRun, HiveStep, HubConfig, PendingDispersion, PendingDispersionTask};
use crate::plugins::agents as agent_plugins;
use futures_util::future::join_all;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::sync::{Notify, Semaphore};

const DEFAULT_MAX_TURNS: u32 = 8;
const MAX_TURNS_LIMIT: u32 = 16;
const DEFAULT_MAX_CONCURRENCY: u32 = 4;
const MAX_CONCURRENCY_LIMIT: u32 = 8;
const DEFAULT_MAX_HANDOFFS: u32 = 4;
const MAX_TASKS_PER_TURN: usize = 12;
const MAX_OBSERVATION_CHARS: usize = 1600;
const MAX_TOTAL_HISTORY_CHARS: usize = 12000;

static ACTIVE_RUNS: LazyLock<Mutex<HashMap<String, Arc<RunControl>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

enum DispersionDecision {
    Confirm(Option<Vec<PendingDispersionTask>>),
    Reject(String),
}

struct RunControl {
    cancelled: AtomicBool,
    notify: Notify,
    steers: Mutex<Vec<String>>,
    dispersion_decision: Mutex<Option<DispersionDecision>>,
    stall_monitor: Mutex<StallMonitorState>,
}

impl RunControl {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            cancelled: AtomicBool::new(false),
            notify: Notify::new(),
            steers: Mutex::new(Vec::new()),
            dispersion_decision: Mutex::new(None),
            stall_monitor: Mutex::new(StallMonitorState::new(now_ms())),
        })
    }

    fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
        self.notify.notify_waiters();
    }

    async fn push_steer(&self, text: String) {
        self.steers.lock().await.push(text);
        self.notify.notify_waiters();
    }

    async fn take_steers(&self) -> Vec<String> {
        let mut guard = self.steers.lock().await;
        std::mem::take(&mut *guard)
    }

    async fn set_dispersion_decision(&self, decision: DispersionDecision) {
        if matches!(&decision, DispersionDecision::Confirm(_)) {
            self.record_progress(now_ms()).await;
        }
        *self.dispersion_decision.lock().await = Some(decision);
        self.notify.notify_waiters();
    }

    async fn take_dispersion_decision(&self) -> Option<DispersionDecision> {
        self.dispersion_decision.lock().await.take()
    }

    async fn record_progress(&self, now_ms: u64) {
        self.stall_monitor.lock().await.record_progress(now_ms);
    }

    async fn check_stall_alert(&self, now_ms: u64) -> Option<(u64, u32)> {
        self.stall_monitor.lock().await.check_and_mark(now_ms)
    }
}

struct ActiveRunGuard {
    room_id: String,
    ctrl: Arc<RunControl>,
}

impl Drop for ActiveRunGuard {
    fn drop(&mut self) {
        let room_id = self.room_id.clone();
        let ctrl = self.ctrl.clone();
        if let Ok(mut map) = ACTIVE_RUNS.try_lock() {
            if map.get(&room_id).is_some_and(|cur| Arc::ptr_eq(cur, &ctrl)) {
                map.remove(&room_id);
            }
        } else {
            tokio::spawn(async move {
                let mut map = ACTIVE_RUNS.lock().await;
                if map.get(&room_id).is_some_and(|cur| Arc::ptr_eq(cur, &ctrl)) {
                    map.remove(&room_id);
                }
            });
        }
    }
}

async fn register_control(room_id: &str, ctrl: Arc<RunControl>) {
    ACTIVE_RUNS
        .lock()
        .await
        .insert(room_id.to_string(), ctrl);
}

async fn get_control(room_id: &str) -> Option<Arc<RunControl>> {
    ACTIVE_RUNS.lock().await.get(room_id).cloned()
}

/// Runtime registration complements the persisted run/step state. A stored
/// running flag without this registration is not evidence that a worker lives.
pub(super) async fn active_status_snapshot() -> HashMap<String, bool> {
    ACTIVE_RUNS.lock().await.iter().map(|(id, ctrl)| (id.clone(), ctrl.is_cancelled())).collect()
}

#[derive(Debug, Clone, serde::Deserialize)]
pub struct Assignment {
    pub agent: String,
    #[serde(default)]
    pub brief: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DelegateTask {
    pub id: String,
    pub agent: String,
    pub role: String,
    pub task: String,
    pub files_boundary: Vec<String>,
    pub thinking: Option<String>,
    pub permission_mode: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SwarmAction {
    Delegate {
        plan: String,
        tasks: Vec<DelegateTask>,
    },
    Handoff {
        target_agent: String,
        role: String,
        reason: String,
        context: String,
        thinking: Option<String>,
        permission_mode: Option<String>,
    },
    Complete {
        summary: String,
    },
}

#[derive(Debug, Clone)]
struct AgentTurnMeta {
    model: Option<String>,
    thinking: Option<String>,
    permission_mode: Option<String>,
}

#[derive(Debug, Clone)]
struct ObservationEntry {
    turn: u32,
    kind: String,
    agent: String,
    role: String,
    status: String,
    detail: String,
}

pub(super) fn require_regular(room: &SwarmRoom) -> Result<(), String> {
    if room.hive.is_some() {
        return Err("请在自主协作看板操作".into());
    }
    Ok(())
}

pub(super) fn busy(room: &SwarmRoom) -> bool {
    room.hive.as_ref().is_some_and(|h| {
        matches!(h.status.as_str(), "running" | "paused")
            || h.steps
                .iter()
                .any(|s| matches!(s.status.as_str(), "working" | "running" | "pending"))
    })
}

pub(super) fn interrupt(room: &mut SwarmRoom) {
    if let Some(run) = &mut room.hive {
        let mut touched = false;
        for step in &mut run.steps {
            if matches!(step.status.as_str(), "working" | "running" | "pending") {
                step.status = "interrupted".into();
                step.error = Some("上次退出，未确认结果。请先核对项目，未自动重试。".into());
                touched = true;
            }
        }
        if matches!(run.status.as_str(), "running" | "paused") || touched {
            run.paused = false;
            run.status = "failed".into();
            if run.error.is_none() {
                run.error = Some("上次退出时协作尚未完成，未自动重试。".into());
            }
        }
    }
}

fn checked_id(key: &str) -> Result<String, String> {
    if !(16..=64).contains(&key.len()) || !key.bytes().all(|c| c.is_ascii_hexdigit() || c == b'-') {
        return Err("无效的请求编号".into());
    }
    Ok(format!("hive-{key}"))
}

fn resolve_room_id(request_id: Option<&str>) -> Result<String, String> {
    match request_id.map(str::trim).filter(|s| !s.is_empty()) {
        Some(key) => checked_id(key),
        None => Ok(format!("hive-{}", nexus_id())),
    }
}

fn dispatch_key(canonical: &str) -> &'static str {
    agent_plugins::spec_for(canonical)
        .map(|s| s.dispatch_key)
        .unwrap_or("codex")
}

fn display_name(canonical: &str) -> &'static str {
    agent_plugins::spec_for(canonical)
        .map(|s| s.display_name)
        .unwrap_or("Agent")
}

fn check_agent_enabled(cfg: &HubConfig, raw: &str) -> Result<&'static str, String> {
    let Some(key) = agent_plugins::canonical_key(raw) else {
        return Err(format!("未知或不支持的 Agent：{raw}"));
    };
    if cfg.plugins.is_agent_plugin_disabled(key)
        || cfg
            .agent_disabled
            .iter()
            .any(|id| agent_plugins::canonical_key(id) == Some(key))
    {
        let pid = agent_plugins::plugin_id_for(key).unwrap_or(key);
        return Err(format!("插件 {pid} 已停用，请在插件面板启用"));
    }
    if key == "native" && cfg.plugins.is_plugin_disabled("magpie") {
        return Err("原生 Agent 需要启用 Magpie 模型网关".into());
    }
    Ok(key)
}

fn enabled_agents(cfg: &HubConfig) -> Vec<&'static str> {
    agent_plugins::lead_priority_specs()
        .into_iter()
        .map(|s| s.agent_key)
        .filter(|key| check_agent_enabled(cfg, key).is_ok())
        .collect()
}

fn pick_lead_agent(
    cfg: &HubConfig,
    requested: Option<&str>,
    require_executable: bool,
) -> Result<&'static str, String> {
    if let Some(raw) = requested.map(str::trim).filter(|s| !s.is_empty()) {
        let key = check_agent_enabled(cfg, raw)?;
        if require_executable && key != "native" {
            let pcfg = cfg.plugins.agent_config(key);
            if herdr::find_agent_executable_with_plugin(dispatch_key(key), &pcfg).is_none() {
                return Err(format!("未找到 {} 可执行程序", display_name(key)));
            }
        }
        return Ok(key);
    }

    let candidates = enabled_agents(cfg);
    if candidates.is_empty() {
        return Err("没有已启用的 Agent 插件，请先在插件面板启用至少一个".into());
    }
    if require_executable {
        for key in &candidates {
            if *key == "native" { return Ok(key); }
            let pcfg = cfg.plugins.agent_config(key);
            if herdr::find_agent_executable_with_plugin(dispatch_key(key), &pcfg).is_some() {
                return Ok(key);
            }
        }
        return Err("未找到任何已启用 Agent 的可执行程序".into());
    }
    Ok(candidates[0])
}

fn ensure_member(room: &mut SwarmRoom, canonical: &str, role: Option<&str>) {
    if let Some(existing) = room
        .members
        .iter_mut()
        .find(|m| agent_plugins::canonical_key(&m.agent_type) == Some(canonical))
    {
        if let Some(role) = role.map(str::trim).filter(|s| !s.is_empty()) {
            existing.role = role.chars().take(120).collect();
        }
        return;
    }
    room.members.push(SwarmMember {
        agent_type: canonical.to_string(),
        display_name: display_name(canonical).to_string(),
        role: role
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("自主协作代理")
            .chars()
            .take(120)
            .collect(),
        status: "waiting".into(),
        ..SwarmMember::default()
    });
}

fn set_member_status(room: &mut SwarmRoom, canonical: &str, status: &str) {
    if let Some(member) = room
        .members
        .iter_mut()
        .find(|m| agent_plugins::canonical_key(&m.agent_type) == Some(canonical))
    {
        member.status = status.into();
    }
}

fn reset_all_members_waiting(room: &mut SwarmRoom) {
    for member in &mut room.members {
        member.status = "waiting".into();
    }
}

fn message(
    id: String,
    sender: &str,
    name: &str,
    content: &str,
    agent_type: Option<String>,
    targets: Vec<String>,
) -> SwarmMessage {
    SwarmMessage {
        id,
        sender_type: sender.into(),
        sender_name: name.into(),
        agent_type,
        content: content.into(),
        mentions: targets,
        timestamp_ms: now_ms(),
        ..Default::default()
    }
}

fn message_with_kind(mut msg: SwarmMessage, kind: &str, refs: Vec<String>) -> SwarmMessage {
    msg.kind = kind.into();
    msg.refs = refs;
    msg
}

fn clamp_max_turns(val: Option<u32>) -> u32 {
    val.unwrap_or(DEFAULT_MAX_TURNS).clamp(1, MAX_TURNS_LIMIT)
}

fn clamp_max_concurrency(val: Option<u32>) -> u32 {
    val.unwrap_or(DEFAULT_MAX_CONCURRENCY)
        .clamp(1, MAX_CONCURRENCY_LIMIT)
}

fn clean_opt(val: Option<&str>) -> Option<String> {
    val.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn normalize_dispersion_mode(raw: Option<&str>, strict: bool) -> Result<String, String> {
    match raw.map(str::trim).filter(|s| !s.is_empty()) {
        None if strict => Err("请指定 dispersion_mode（confirm 或 auto）".into()),
        None => Ok("confirm".into()),
        Some(v) => match v.to_ascii_lowercase().as_str() {
            "confirm" => Ok("confirm".into()),
            "auto" => Ok("auto".into()),
            other => Err(format!("不支持的 dispersion_mode：{other}（仅支持 confirm 或 auto）")),
        },
    }
}

fn record_galaxia_trail(
    state: &AppState,
    cwd: &str,
    kind: &str,
    actor: &str,
    title: &str,
    detail: &str,
    files: Vec<String>,
) {
    let dir = cwd.trim();
    if dir.is_empty() {
        return;
    }
    let _ = crate::plugins::lumen::record_trail_event(
        &state.config_path,
        dir,
        kind,
        actor,
        title,
        detail,
        files,
    );
}

#[allow(clippy::too_many_arguments)]
fn make_auto_room(
    id: String,
    goal: &str,
    cwd: String,
    lead_agent: &str,
    lead_model: Option<String>,
    lead_thinking: Option<String>,
    max_turns: u32,
    max_concurrency: u32,
    source_session: Option<String>,
    source_title: Option<String>,
    origin: Option<String>,
    dispersion_mode: String,
    hints: &[Assignment],
) -> Result<SwarmRoom, String> {
    let goal = goal.trim();
    if goal.is_empty() || goal.chars().count() > 4000 {
        return Err("请输入 1 至 4000 字的目标".into());
    }
    let now = now_ms();
    let mut members = vec![SwarmMember {
        agent_type: lead_agent.to_string(),
        display_name: display_name(lead_agent).to_string(),
        role: "主代理（自主规划）".into(),
        model: lead_model.clone(),
        reasoning_effort: lead_thinking.clone(),
        status: "waiting".into(),
        ..SwarmMember::default()
    }];
    for hint in hints {
        if let Some(key) = agent_plugins::canonical_key(&hint.agent) {
            if !members.iter().any(|m| m.agent_type == key) {
                members.push(SwarmMember {
                    agent_type: key.to_string(),
                    display_name: display_name(key).to_string(),
                    role: if hint.brief.trim().is_empty() {
                        "候选子代理".into()
                    } else {
                        hint.brief.trim().chars().take(120).collect()
                    },
                    status: "waiting".into(),
                    ..SwarmMember::default()
                });
            }
        }
    }
    let title: String = goal
        .lines()
        .next()
        .unwrap_or("自主协作")
        .chars()
        .take(28)
        .collect();
    let mut room = SwarmRoom {
        id,
        goal: goal.into(),
        title,
        members,
        relay_enabled: false,
        project_dir: cwd,
        created_at_ms: now,
        updated_at_ms: now,
        messages: Vec::new(),
        hive: Some(HiveRun {
            origin,
            mode: "auto".into(),
            dispersion_mode,
            pending_dispersion: None,
            lead_agent: Some(lead_agent.to_string()),
            active_agent: Some(lead_agent.to_string()),
            lead_model,
            lead_thinking,
            turn: 0,
            max_turns,
            max_concurrency,
            handoff_count: 0,
            max_handoffs: DEFAULT_MAX_HANDOFFS,
            paused: false,
            status: "running".into(),
            source_session,
            source_title,
            summary: None,
            error: None,
            handoff_chain: vec![lead_agent.to_string()],
            steps: Vec::new(),
        }),
    };
    push_room_message(
        &mut room,
        message(
            nexus_id(),
            "user",
            "你",
            goal,
            None,
            vec![lead_agent.to_string()],
        ),
    );
    Ok(room)
}

fn insert_room(nexus: &mut NexusState, room: SwarmRoom) -> Result<(), String> {
    if nexus.swarm_rooms.iter().any(|r| r.id == room.id) {
        return Err("请求已接收，请查看已有自主协作".into());
    }
    nexus.swarm_rooms.insert(0, room);
    Ok(())
}

fn build_turn_argv(
    cfg: &HubConfig,
    canonical: &str,
    model: Option<&str>,
    thinking: Option<&str>,
    permission_mode: Option<&str>,
    prompt: &str,
    system_prompt: Option<&str>,
) -> Result<Vec<String>, String> {
    let _ = check_agent_enabled(cfg, canonical)?;
    if canonical == "native" { return Err("原生 Agent 不使用 CLI argv".into()); }
    let spec_meta = agent_plugins::spec_for(canonical)
        .ok_or_else(|| format!("未注册的 Agent 插件：{canonical}"))?;
    let mut plugin_cfg = cfg.plugins.agent_config(canonical);

    if let Some(mode) = permission_mode.map(str::trim).filter(|s| !s.is_empty()) {
        if mode != "inherit" {
            if !spec_meta.permissions.iter().any(|p| p.value == mode) {
                return Err(format!(
                    "{} 不支持的权限模式：{mode}",
                    display_name(canonical)
                ));
            }
            plugin_cfg.permission_mode = mode.to_string();
        }
    }

    let effective_thinking = match thinking.map(str::trim).filter(|s| !s.is_empty()) {
        Some(level) => {
            if spec_meta.thinking_embedded {
                None
            } else if !spec_meta.thinking_levels.is_empty()
                && !spec_meta.thinking_levels.contains(&level)
            {
                return Err(format!(
                    "{} 不支持的思考等级：{level}",
                    display_name(canonical)
                ));
            } else {
                Some(level)
            }
        }
        None => None,
    };

    let dkey = dispatch_key(canonical);
    let pi_entry = if canonical == "pi" {
        let custom = plugin_cfg.cli_path.trim();
        if !custom.is_empty() && Path::new(custom).is_file() {
            Some(custom.to_string())
        } else {
            agents::pi::cli_entry().map(|p| p.to_string_lossy().into_owned())
        }
    } else {
        None
    };

    let turn_spec = agents::TurnSpec {
        agent_session_id: None,
        model: model.map(str::trim).filter(|s| !s.is_empty()),
        thinking: effective_thinking,
        ephemeral: true,
        prompt: prompt.trim(),
    };

    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut argv = agents::turn_argv_for_with_options(
        dkey,
        &turn_spec,
        pi_entry.as_deref(),
        None,
        &plugin_cfg,
        system_prompt,
    )?;

    #[cfg(windows)]
    {
        if matches!(dkey, "claude" | "dsh") {
            if let Some(bin) = herdr::find_agent_executable_with_plugin(dkey, &plugin_cfg)
                .filter(|p| p.ends_with(".cmd"))
            {
                let modules = Path::new(&bin)
                    .parent()
                    .unwrap_or(Path::new("."))
                    .join("node_modules");
                let claude = modules.join("@anthropic-ai/claude-code/bin/claude.exe");
                let dsh = modules.join("@deepseek-ai/dsh/lib/bin.js");
                if dkey == "claude" && claude.is_file() {
                    argv[0] = claude.to_string_lossy().into_owned();
                } else if dkey == "dsh" && dsh.is_file() {
                    argv[0] = "node".to_string();
                    argv.insert(1, dsh.to_string_lossy().into_owned());
                }
            } else if !plugin_cfg.cli_path.trim().is_empty()
                && Path::new(plugin_cfg.cli_path.trim()).is_file()
            {
                argv[0] = plugin_cfg.cli_path.trim().to_string();
            }
        } else if !plugin_cfg.cli_path.trim().is_empty()
            && Path::new(plugin_cfg.cli_path.trim()).is_file()
            && canonical != "pi"
        {
            argv[0] = plugin_cfg.cli_path.trim().to_string();
        }
    }

    Ok(argv)
}


pub(super) enum TurnExecutionError {
    EmptyOutput,
    Failed(String),
}

#[allow(dead_code)]
async fn execute_agent_turn(
    state: &AppState,
    canonical: &str,
    cwd: &str,
    meta: &AgentTurnMeta,
    prompt: &str,
    ctrl: &RunControl,
) -> Result<String, String> {
    execute_agent_turn_checked(state, canonical, cwd, meta, prompt, ctrl)
        .await
        .map_err(|err| match err {
            TurnExecutionError::EmptyOutput => {
                format!("{} 执行失败：未收到有效输出", display_name(canonical))
            }
            TurnExecutionError::Failed(err) => err,
        })
}

async fn execute_agent_turn_checked(
    state: &AppState,
    canonical: &str,
    cwd: &str,
    meta: &AgentTurnMeta,
    prompt: &str,
    ctrl: &RunControl,
) -> Result<String, TurnExecutionError> {
    if ctrl.is_cancelled() {
        return Err(TurnExecutionError::Failed("运行已中止".into()));
    }
    if canonical == "native" {
        {
            let cfg = state.config.read().await;
            check_agent_enabled(&cfg, canonical).map_err(TurnExecutionError::Failed)?;
        }
        let task = crate::commands::native_agent::headless_collaboration(
            state, Some(cwd), meta.model.as_deref(), meta.thinking.as_deref(), prompt,
        );
        let result = tokio::select! {
            biased;
            _ = async {
                loop {
                    let notified = ctrl.notify.notified();
                    if ctrl.is_cancelled() { return; }
                    notified.await;
                }
            } => return Err(TurnExecutionError::Failed("运行已中止".into())),
            out = task => out.map_err(TurnExecutionError::Failed)?,
        };
        if result.reply.trim().is_empty() { return Err(TurnExecutionError::EmptyOutput); }
        return Ok(result.reply);
    }
    let (cfg, memory_block) = {
        let cfg = state.config.read().await.clone();
        let block = if crate::plugins::mirage::is_enabled_for_target(&cfg.plugins, "swarm")
            && crate::plugins::mirage::is_enabled_for_target(&cfg.plugins, canonical)
        {
            let dreaming = state.mirage_state.read().await;
            crate::plugins::mirage::render_memory_block(&cfg.plugins, &dreaming, canonical)
        } else {
            None
        };
        (cfg, block)
    };
    let native_sys = crate::plugins::mirage::supports_native_system_prompt(canonical);
    let effective_prompt = if native_sys {
        prompt.to_string()
    } else {
        crate::plugins::mirage::prepend_prompt_memory(prompt, memory_block.as_deref())
    };
    let mut argv = build_turn_argv(
        &cfg,
        canonical,
        meta.model.as_deref(),
        meta.thinking.as_deref(),
        meta.permission_mode.as_deref(),
        &effective_prompt,
        if native_sys {
            memory_block.as_deref()
        } else {
            None
        },
    )
    .map_err(TurnExecutionError::Failed)?;
    herdr::prepare_project_argv(
        dispatch_key(canonical), &cfg.plugins.agent_config(canonical).cli_path, cwd, &mut argv,
    ).map_err(TurnExecutionError::Failed)?;
    let plugin_cfg = cfg.plugins.agent_config(canonical);
    let (stdout, stderr, exit) = tokio::select! {
        biased;
        _ = async {
            loop {
                let notified = ctrl.notify.notified();
                if ctrl.is_cancelled() {
                    return;
                }
                notified.await;
            }
        } => {
            return Err(TurnExecutionError::Failed("运行已中止".into()));
        }
        out = herdr::collaboration_command(state, &argv, dispatch_key(canonical), Some(cwd.trim()).filter(|dir| !dir.is_empty()), &plugin_cfg)
            => out.map_err(TurnExecutionError::Failed)?,
    };

    if ctrl.is_cancelled() {
        return Err(TurnExecutionError::Failed("运行已中止".into()));
    }

    let dkey = dispatch_key(canonical);
    if dkey == "dsh"
        && stdout
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .any(|ev| ev["type"] == "final" && ev["reason"]["error"].is_object())
    {
        return Err(TurnExecutionError::Failed(
            "DSH 未完成回复，请检查本机配置与额度".into(),
        ));
    }

    if let Some(error) = stdout.lines().rev().find_map(|line| {
        let ev = serde_json::from_str::<Value>(line).ok()?;
        match ev["type"].as_str()? {
            "turn.failed" => ev["error"]["message"].as_str(),
            "error" => ev["message"].as_str(),
            "message_end" => ev["message"]["errorMessage"].as_str(),
            _ => None,
        }.map(str::to_owned)
    }) {
        return Err(TurnExecutionError::Failed(format!("{} 执行失败：{}", display_name(canonical), error.chars().take(300).collect::<String>())));
    }
    let parsed = agents::adapter_for(dkey).parse_turn_output(
        &stdout,
        None,
        &herdr::AgentTurnResult::default(),
    );
    let empty = EmptyTurnNudgeTracker::is_output_empty(&parsed.reply);
    if exit == 0 && empty {
        return Err(TurnExecutionError::EmptyOutput);
    }
    if exit != 0 {
        let diag = stderr
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| {
                if exit != 0 {
                    format!("进程退出码 {exit}")
                } else {
                    "未收到有效输出".into()
                }
            });
        return Err(TurnExecutionError::Failed(format!(
            "{} 执行失败：{}",
            display_name(canonical),
            diag.chars().take(300).collect::<String>()
        )));
    }
    Ok(parsed.reply.trim().to_string())
}

#[allow(clippy::too_many_arguments)]
async fn execute_agent_turn_with_nudge(
    state: &AppState,
    app: Option<&AppHandle>,
    ctrl: &RunControl,
    room_id: &str,
    nudge_key: &str,
    canonical: &str,
    role_or_name: &str,
    cwd: &str,
    meta: &AgentTurnMeta,
    prompt: &str,
    trigger_refs: Vec<String>,
    tracker: &mut EmptyTurnNudgeTracker,
) -> Result<String, String> {
    let name = display_name(canonical);
    match execute_agent_turn_checked(state, canonical, cwd, meta, prompt, ctrl).await {
        Ok(out) if !EmptyTurnNudgeTracker::is_output_empty(&out) => return Ok(out),
        Err(TurnExecutionError::Failed(err)) => return Err(err),
        _ => {}
    }
    if !tracker.should_nudge(nudge_key, "") {
        return Err(format!("{name} 执行失败：未收到有效输出"));
    }
    edit_state(state, |m| {
        let room = swarm_room_mut(m, room_id)?;
        if ctrl.is_cancelled()
            || room
                .hive
                .as_ref()
                .is_some_and(|run| run.status == "cancelled")
        {
            return Err("运行已中止".into());
        }
        let msg = message(
            nexus_id(),
            "system",
            "调度",
            &format!("{name} 上一轮没有返回可用输出，已请求补充产出或说明阻塞。"),
            None,
            vec![canonical.to_string()],
        );
        push_room_message(room, message_with_kind(msg, "nudge", trigger_refs));
        room.updated_at_ms = now_ms();
        Ok(())
    })
    .await?;
    emit_maybe(app, state).await;

    let prompt = build_empty_turn_nudge_prompt(prompt, role_or_name);
    match execute_agent_turn_checked(state, canonical, cwd, meta, &prompt, ctrl).await {
        Ok(out) if !EmptyTurnNudgeTracker::is_output_empty(&out) => Ok(out),
        Err(TurnExecutionError::Failed(err)) => Err(err),
        _ => Err(format!("{name} 执行失败：重试后仍未收到有效输出")),
    }
}

async fn emit_maybe(app: Option<&AppHandle>, state: &AppState) {
    if let Some(app) = app {
        emit_update(app, state).await;
    }
}

async fn is_run_cancelled(state: &AppState, room_id: &str, ctrl: &RunControl) -> bool {
    if ctrl.is_cancelled() {
        return true;
    }
    let nexus = state.nexus_state.read().await;
    nexus.swarm_rooms
        .iter()
        .find(|r| r.id == room_id)
        .and_then(|r| r.hive.as_ref())
        .is_none_or(|h| h.status == "cancelled")
}

async fn wait_if_paused(
    state: &AppState,
    room_id: &str,
    ctrl: &RunControl,
    app: Option<&AppHandle>,
) -> bool {
    loop {
        if is_run_cancelled(state, room_id, ctrl).await {
            return false;
        }
        let notified = ctrl.notify.notified();
        let (paused, changed_to_paused) = {
            let nexus = state.nexus_state.read().await;
            let Some(run) = nexus
                .swarm_rooms
                .iter()
                .find(|r| r.id == room_id)
                .and_then(|r| r.hive.as_ref())
            else {
                return false;
            };
            if run.status == "cancelled" || ctrl.is_cancelled() {
                return false;
            }
            (run.paused, run.paused && run.status != "paused")
        };
        if !paused {
            return true;
        }
        if changed_to_paused {
            let _ = edit_state(state, |m| {
                if let Ok(room) = swarm_room_mut(m, room_id) {
                    if let Some(run) = room.hive.as_mut() {
                        if run.paused && run.status == "running" {
                            run.status = "paused".into();
                        }
                    }
                    room.updated_at_ms = now_ms();
                }
                Ok(())
            })
            .await;
            emit_maybe(app, state).await;
        }
        notified.await;
    }
}

fn find_step_mut<'a>(run: &'a mut HiveRun, step_id: &str) -> Option<&'a mut HiveStep> {
    run.steps.iter_mut().find(|s| s.id == step_id)
}

fn mark_pending_skipped(room: &mut SwarmRoom, reason: &str) {
    if let Some(run) = room.hive.as_mut() {
        for step in &mut run.steps {
            if matches!(step.status.as_str(), "pending" | "running" | "working") {
                step.status = "skipped".into();
                step.error = Some(reason.into());
                step.finished_at_ms = Some(now_ms());
            }
        }
    }
    reset_all_members_waiting(room);
    room.updated_at_ms = now_ms();
}

fn synthesize_max_turns_summary(max_turns: u32, observations: &[ObservationEntry]) -> String {
    let mut lines = vec![format!("已达到最大轮次上限（{max_turns} 轮），系统已自动收束。")];
    let done_count = observations.iter().filter(|o| o.status == "done").count();
    let err_count = observations.iter().filter(|o| o.status == "error").count();
    lines.push(format!("累计记录 {} 项观察（成功 {done_count}，失败 {err_count}）。", observations.len()));
    for entry in observations.iter().rev().take(4).rev() {
        let brief: String = entry.detail.chars().take(240).collect();
        lines.push(format!(
            "- 第{}轮 {} `{}` [{}]: {}",
            entry.turn, entry.kind, entry.agent, entry.status, brief
        ));
    }
    lines.join("\n")
}

fn spawn_auto_loop(
    app: AppHandle,
    room_id: String,
    ctrl: Arc<RunControl>,
    member_hints: Vec<Assignment>,
) {
    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        if let Err(e) = run_auto_loop(&state, room_id.clone(), ctrl, member_hints, Some(&app)).await
        {
            eprintln!("自主协作运行失败：{e}");
            if edit_state(&state, |m| {
                let room = swarm_room_mut(m, &room_id)?;
                if let Some(run) = room.hive.as_mut() {
                    if !matches!(run.status.as_str(), "completed" | "cancelled") {
                        run.status = "failed".into();
                        run.paused = false;
                        run.error = Some(e.clone());
                    }
                }
                reset_all_members_waiting(room);
                room.updated_at_ms = now_ms();
                Ok(())
            })
            .await
            .is_ok()
            {
                emit_update(&app, &state).await;
            }
        }
    });
}

async fn apply_intervention(
    state: &AppState,
    room_id: &str,
    request_id: Option<&str>,
    content: &str,
    action: Option<&str>,
) -> Result<(SwarmRoom, bool), String> {
    let trimmed = content.trim();
    let kind = match action.map(str::trim).filter(|s| !s.is_empty()) {
        Some(a) => a.to_ascii_lowercase(),
        None if !trimmed.is_empty() => "steer".to_string(),
        None => return Err("请指定干预动作或输入内容".into()),
    };
    let msg_id = resolve_room_id(request_id)?;
    let ctrl = get_control(room_id).await;
    let mut should_resume_notify = false;
    let mut should_cancel = false;
    let mut steer_text: Option<String> = None;

    let (snapshot, ()) = update_state(state, |m| {
        let room = swarm_room_mut(m, room_id)?;
        let latest_refs: Vec<_> = latest_room_ref(room).into_iter().collect();
        let run = room.hive.as_mut().ok_or("不是自主协作任务")?;
        if request_id.is_some() && room.messages.iter().any(|msg| msg.id == msg_id) {
            return Err("该消息已发送".into());
        }
        let finished = matches!(run.status.as_str(), "completed" | "cancelled" | "failed");
        match kind.as_str() {
            "pause" => {
                if finished {
                    return Err("协作已结束，无法暂停".into());
                }
                run.paused = true;
                if run.status == "running" {
                    run.status = "paused".into();
                }
                let msg = message(
                    msg_id,
                    "system",
                    "调度",
                    "已请求暂停，当前步骤完成后等待恢复或插话引导。",
                    None,
                    vec![],
                );
                push_room_message(room, message_with_kind(msg, "decision", latest_refs));
            }
            "resume" => {
                if finished {
                    return Err("协作已结束，无法恢复".into());
                }
                run.paused = false;
                run.status = "running".into();
                should_resume_notify = true;
                let msg = message(msg_id, "system", "调度", "已恢复自主协作。", None, vec![]);
                push_room_message(room, message_with_kind(msg, "decision", latest_refs));
            }
            "steer" => {
                if trimmed.is_empty() || trimmed.chars().count() > 2000 {
                    return Err("插话内容限 1 至 2000 字".into());
                }
                let active = run
                    .active_agent
                    .clone()
                    .or_else(|| run.lead_agent.clone())
                    .into_iter()
                    .collect();
                if !finished {
                    steer_text = Some(trimmed.to_string());
                    if run.paused {
                        run.paused = false;
                        run.status = "running".into();
                        should_resume_notify = true;
                    }
                }
                let msg = message(msg_id, "user", "你", trimmed, None, active);
                push_room_message(room, message_with_kind(msg, "decision", latest_refs));
            }
            "cancel" => {
                if !finished {
                    run.status = "cancelled".into();
                    run.paused = false;
                    run.pending_dispersion = None;
                    should_cancel = true;
                    mark_pending_skipped(room, "用户已中止");
                    let msg = message(
                        msg_id,
                        "system",
                        "调度",
                        "用户已中止本次自主协作。",
                        None,
                        vec![],
                    );
                    push_room_message(room, message_with_kind(msg, "decision", latest_refs));
                }
            }
            "note" => {
                if trimmed.is_empty() || trimmed.chars().count() > 2000 {
                    return Err("笔记限 1 至 2000 字".into());
                }
                push_room_message(room, message(msg_id, "user", "你", trimmed, None, vec![]));
            }
            other => return Err(format!("不支持的干预动作：{other}")),
        }
        room.updated_at_ms = now_ms();
        Ok(())
    })
    .await?;

    if let Some(ctrl) = ctrl {
        if should_cancel {
            ctrl.cancel();
        } else {
            if steer_text.is_some() || should_resume_notify {
                ctrl.record_progress(now_ms()).await;
            }
            if let Some(text) = steer_text {
                ctrl.push_steer(text).await;
            } else if should_resume_notify {
                ctrl.notify.notify_waiters();
            }
        }
    }

    let room = snapshot
        .swarm_rooms
        .into_iter()
        .find(|r| r.id == room_id)
        .ok_or("协作房间已删除")?;
    Ok((room, should_cancel || should_resume_notify))
}

#[allow(clippy::too_many_arguments)]
#[tauri::command(rename_all = "snake_case")]
pub async fn hive_start(
    app: AppHandle,
    state: State<'_, AppState>,
    goal: String,
    cwd: Option<String>,
    project_dir: Option<String>,
    request_id: Option<String>,
    mode: Option<String>,
    dispersion_mode: Option<String>,
    members: Option<Vec<Assignment>>,
    lead_agent: Option<String>,
    lead_model: Option<String>,
    lead_thinking: Option<String>,
    max_turns: Option<u32>,
    max_concurrency: Option<u32>,
    source_session: Option<String>,
    source_title: Option<String>,
    parent_session_id: Option<String>,
    origin: Option<String>,
) -> Result<SwarmRoom, String> {
    let _ = mode;
    let disp_mode = normalize_dispersion_mode(dispersion_mode.as_deref(), false)?;
    let id = resolve_room_id(request_id.as_deref())?;
    let raw_dir = cwd
        .or(project_dir)
        .unwrap_or_default()
        .trim()
        .to_string();
    let dir = Path::new(&raw_dir);
    #[cfg(windows)]
    if !matches!(dir.components().next(), Some(std::path::Component::Prefix(p)) if matches!(p.kind(), std::path::Prefix::Disk(_)))
    {
        return Err("请选择本机盘符下的项目目录".into());
    }
    if !dir.is_absolute() || !dir.is_dir() {
        return Err("请指定有效的本机项目目录".into());
    }

    let cfg = state.config.read().await.clone();
    let lead = pick_lead_agent(&cfg, lead_agent.as_deref(), true)?;
    let validated_origin = match origin.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(o) => {
            if o != "chief"
                && !["chat-", "past:", "swarm:", "terminal:"]
                    .iter()
                    .any(|prefix| o.starts_with(prefix))
            {
                return Err("协作来源无效".into());
            }
            Some(o.to_string())
        }
        None => None,
    };

    let member_hints = members.unwrap_or_default();
    let src_session = clean_opt(source_session.as_deref().or(parent_session_id.as_deref()));
    let room = make_auto_room(
        id.clone(),
        &goal,
        raw_dir.clone(),
        lead,
        clean_opt(lead_model.as_deref()),
        clean_opt(lead_thinking.as_deref()),
        clamp_max_turns(max_turns),
        clamp_max_concurrency(max_concurrency),
        src_session,
        clean_opt(source_title.as_deref()),
        validated_origin,
        disp_mode.clone(),
        &member_hints,
    )?;

    let ctrl = RunControl::new();
    register_control(&id, ctrl.clone()).await;
    if let Err(err) = edit_state(&state, |m| insert_room(m, room.clone())).await {
        ACTIVE_RUNS.lock().await.remove(&id);
        return Err(err);
    }
    record_galaxia_trail(
        &state,
        &raw_dir,
        "galaxia",
        lead,
        "Galaxia 协作启动",
        &format!("mode={disp_mode} | {}", goal.trim().chars().take(160).collect::<String>()),
        vec![],
    );
    emit_update(&app, &state).await;
    spawn_auto_loop(app, id, ctrl, member_hints);
    Ok(room)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn hive_message(
    app: AppHandle,
    state: State<'_, AppState>,
    room_id: String,
    content: Option<String>,
    action: Option<String>,
    request_id: Option<String>,
    target: Option<String>,
) -> Result<SwarmRoom, String> {
    let _ = target;
    let (room, _) = apply_intervention(
        &state,
        &room_id,
        request_id.as_deref(),
        content.as_deref().unwrap_or(""),
        action.as_deref(),
    )
    .await?;
    emit_update(&app, &state).await;
    Ok(room)
}

#[cfg(test)]
mod tests;
