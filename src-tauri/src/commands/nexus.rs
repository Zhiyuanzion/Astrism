pub mod hive;
mod tools;
use crate::plugins;
use super::herdr::agent_turn_session_id_for_room;
use crate::models::{
    now_ms, AppState, NexusMemory, NexusMessage, NexusMission, NexusPlan, NexusSchedule,
    NexusState, NexusStep, NexusToolTrace, OrchestratorDocs, SwarmMember, SwarmMessage, SwarmRoom,
};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::fs;
use super::write_atomic;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Weak};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::sync::Mutex;
use tokio::task::JoinSet;

const MESSAGE_LIMIT: usize = 120;
const MISSION_LIMIT: usize = 60;
const SCHEDULE_RUNNING: &str = "运行中";
const SWARM_MAX_HOP: u8 = 2;
const AGENT_TURN_TIMEOUT_SECS: u64 = 180;
const MAX_BRAIN_TOOL_ROUNDS: usize = 8;
const DEFAULT_SOUL: &str = "# 人格与决策\n\n你是用户的 AI 总协调员，负责核实状态、澄清目标、汇总进展并协调分工。\n沟通时结论先行，以短句为主。\n只读查询（项目、目录、文件、Git、会话、面板状态）直接调用内置只读工具自动核实并作答；凡涉及改代码、跑命令、下载或派发任务，输出待确认方案经用户确认后再执行。\n";
const DEFAULT_AGENTS: &str = "# 成员分工\n\n- Claude Code：复杂架构、代码审查与多文件重构。\n- Codex：后端、逻辑与测试。\n- Antigravity：前端、全栈与系统分析。\n- Pi：快速编码与脚本。\n- OMP：轻量定制 Agent。\n- DSH：深度推理与问题诊断。\n\n群聊中可用 `@agent` 点名，互相呼叫协同。\n";
const DEFAULT_USER: &str = "# 用户偏好与常用环境\n\n- 操作偏好：默认用中文，先给结论，再补充必要细节。\n- 常用环境：当前工作区、Herdr Agent 终端与 aria2 下载。目录及运行状态以实时上下文为准。\n";

static NEXT_ID: AtomicU64 = AtomicU64::new(0);
static PROMPT_LOCKS: LazyLock<Mutex<HashMap<String, Weak<Mutex<()>>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static SWARM_LOCKS: LazyLock<Mutex<HashMap<String, Weak<Mutex<()>>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn nexus_id() -> String {
    let seq = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    format!("nexus-{}-{seq}", now_ms())
}

pub fn load_persisted_nexus_state(path: &PathBuf) -> NexusState {
    let mut state: NexusState = fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    for mission in &mut state.missions {
        let mut interrupted = false;
        for step in &mut mission.steps {
            if matches!(step.status.as_str(), "pending" | "dispatched") {
                step.status = "failed".to_string();
                step.error = Some("应用退出时尚未记录执行结果".to_string());
                interrupted = true;
            }
        }
        if interrupted {
            update_mission_status(mission);
            sync_message_steps(&mut state.messages, mission);
        }
    }
    for schedule in &mut state.schedules {
        if schedule.last_status.as_deref() == Some(SCHEDULE_RUNNING) {
            schedule.last_status = Some("应用退出时尚未记录执行结果".to_string());
        }
    }
    for room in &mut state.swarm_rooms {
        hive::interrupt(room);
        for member in &mut room.members {
            if member.status == "working" {
                member.status = "waiting".to_string();
            }
        }
    }
    if let Err(err) = ensure_orchestrator_docs_seeded(&orchestrator_docs_dir(path), &state) {
        eprintln!("初始化中枢文档失败: {err}");
    }
    state
}

fn orchestrator_docs_dir(state_path: &Path) -> PathBuf {
    state_path
        .parent()
        .unwrap_or_else(|| Path::new(""))
        .join("orchestrator")
}

fn create_docs_dir(docs_dir: &Path) -> Result<(), String> {
    fs::create_dir_all(docs_dir)
        .map_err(|err| format!("创建文档目录 {} 失败: {err}", docs_dir.display()))
}

fn read_doc(path: &Path) -> Result<String, String> {
    fs::read_to_string(path).map_err(|err| format!("读取 {} 失败: {err}", path.display()))
}

fn seed_doc(path: &Path, contents: impl FnOnce() -> String) -> Result<String, String> {
    match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
    {
        Ok(mut file) => {
            let contents = contents();
            if let Err(err) = file.write_all(contents.as_bytes()) {
                drop(file);
                let _ = fs::remove_file(path);
                return Err(format!("初始化 {} 失败: {err}", path.display()));
            }
            Ok(contents)
        }
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => read_doc(path),
        Err(err) => Err(format!("初始化 {} 失败: {err}", path.display())),
    }
}

fn memory_markdown(memories: &[NexusMemory]) -> String {
    let mut markdown = "# 记忆\n".to_string();
    for (pinned, heading) in [(true, "置顶记忆"), (false, "记忆日志")] {
        markdown.push_str(&format!("\n## {heading}\n\n"));
        for memory in memories.iter().filter(|memory| memory.pinned == pinned) {
            markdown.push_str(&format!("- [{}] ", memory.tag));
            markdown.push_str(&memory.content.trim().replace('\n', "\n  "));
            markdown.push('\n');
        }
    }
    markdown
}

pub fn sync_memory_md(docs_dir: &Path, memories: &[NexusMemory]) -> Result<(), String> {
    create_docs_dir(docs_dir)?;
    let path = docs_dir.join("MEMORY.md");
    write_atomic(&path, memory_markdown(memories).as_bytes())
        .map_err(|err| format!("同步 {} 失败: {err}", path.display()))
}

pub(crate) fn write_memory_md_raw(state_path: &Path, markdown: &str) -> Result<(), String> {
    let docs_dir = orchestrator_docs_dir(state_path);
    create_docs_dir(&docs_dir)?;
    let path = docs_dir.join("MEMORY.md");
    write_atomic(&path, markdown.as_bytes())
        .map_err(|err| format!("同步 {} 失败: {err}", path.display()))
}

pub fn ensure_orchestrator_docs_seeded(
    docs_dir: &Path,
    state: &NexusState,
) -> Result<OrchestratorDocs, String> {
    create_docs_dir(docs_dir)?;
    Ok(OrchestratorDocs {
        soul_md: seed_doc(&docs_dir.join("SOUL.md"), || DEFAULT_SOUL.to_string())?,
        agents_md: seed_doc(&docs_dir.join("AGENTS.md"), || DEFAULT_AGENTS.to_string())?,
        user_md: seed_doc(&docs_dir.join("USER.md"), || DEFAULT_USER.to_string())?,
        memory_md: seed_doc(&docs_dir.join("MEMORY.md"), || {
            memory_markdown(&state.memories)
        })?,
        docs_dir: docs_dir.to_string_lossy().into_owned(),
    })
}

async fn read_orchestrator_docs(state: &AppState) -> Result<OrchestratorDocs, String> {
    // Serialize seeding with document writes and structured memory edits.
    let nexus = state.nexus_state.write().await;
    ensure_orchestrator_docs_seeded(&orchestrator_docs_dir(&state.nexus_state_path), &nexus)
}

fn trim_history(state: &mut NexusState) {
    let discard = state.messages.len().saturating_sub(MESSAGE_LIMIT);
    state.messages.drain(..discard);
    if state.missions.len() > MISSION_LIMIT {
        state
            .missions
            .sort_by_key(|mission| std::cmp::Reverse(mission.created_at_ms));
        state.missions.truncate(MISSION_LIMIT);
    }
}

pub fn persist_nexus_state(path: &PathBuf, state: &NexusState) -> Result<(), String> {
    let mut snapshot = state.clone();
    trim_history(&mut snapshot);
    let json = serde_json::to_vec_pretty(&snapshot)
        .map_err(|err| format!("序列化 Nexus 状态失败: {err}"))?;
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent).map_err(|err| format!("创建 Nexus 状态目录失败: {err}"))?;
    }
    write_atomic(path, &json).map_err(|err| format!("保存 Nexus 状态失败: {err}"))
}

async fn update_state<T>(
    state: &AppState,
    edit: impl FnOnce(&mut NexusState) -> Result<T, String>,
) -> Result<(NexusState, T), String> {
    let mut current = state.nexus_state.write().await;
    let mut next = current.clone();
    let result = edit(&mut next)?;
    let discard = next.messages.len().saturating_sub(MESSAGE_LIMIT);
    next.messages.drain(..discard);
    // Keep work in progress addressable by callbacks even if it ages out of disk history.
    let mut retained = 0;
    next.missions.retain(|mission| {
        retained += 1;
        retained <= MISSION_LIMIT || mission.status == "active"
    });
    if next.memories != current.memories {
        let docs_dir = orchestrator_docs_dir(&state.nexus_state_path);
        let path = docs_dir.join("MEMORY.md");
        let previous = match fs::read(&path) {
            Ok(bytes) => Some(bytes),
            Err(err) if err.kind() == io::ErrorKind::NotFound => None,
            Err(err) => return Err(format!("读取 {} 失败: {err}", path.display())),
        };
        sync_memory_md(&docs_dir, &next.memories)?;
        if let Err(err) = persist_nexus_state(&state.nexus_state_path, &next) {
            let rollback = match previous {
                Some(bytes) => write_atomic(&path, &bytes),
                None => fs::remove_file(&path),
            };
            rollback.map_err(|rollback| format!("{err}，恢复 MEMORY.md 失败: {rollback}"))?;
            return Err(err);
        }
    } else {
        persist_nexus_state(&state.nexus_state_path, &next)?;
    }
    *current = next.clone();
    Ok((next, result))
}

async fn edit_state(
    state: &AppState,
    edit: impl FnOnce(&mut NexusState) -> Result<(), String>,
) -> Result<NexusState, String> {
    update_state(state, edit)
        .await
        .map(|(snapshot, ())| snapshot)
}

async fn emit_update(app: &AppHandle, state: &AppState) -> NexusState {
    let snapshot = state.nexus_state.read().await;
    let _ = app.emit("hub-nexus-updated", &*snapshot);
    snapshot.clone()
}

fn reset_step(step: &mut NexusStep) {
    step.status = if step.enabled { "pending" } else { "skipped" }.to_string();
    step.ref_id = None;
    step.result = None;
    step.error = None;
}

pub fn extract_nexus_plan(markdown: &str) -> (String, Option<NexusPlan>) {
    let mut offset = 0;
    let mut fence = None;
    let mut fallback = None;
    for line in markdown.split_inclusive('\n') {
        let next = offset + line.len();
        let marker = line.trim();
        if let Some((start, body, width, language)) = fence {
            if marker.len() >= width && marker.bytes().all(|byte| byte == b'`') {
                fence = None;
                if matches!(language, "nexus-plan" | "json") {
                    if let Some(plan) = parse_plan(&markdown[body..offset]) {
                        if language == "nexus-plan" {
                            return (remove_plan_block(markdown, start, next), Some(plan));
                        }
                        fallback.get_or_insert((start, next, plan));
                    }
                }
            }
        } else {
            let width = marker.bytes().take_while(|&byte| byte == b'`').count();
            if width >= 3 && !marker[width..].contains('`') {
                fence = Some((offset, next, width, marker[width..].trim()));
            }
        }
        offset = next;
    }
    match fallback {
        Some((start, end, plan)) => (remove_plan_block(markdown, start, end), Some(plan)),
        None => (markdown.trim().to_string(), None),
    }
}

fn parse_plan(body: &str) -> Option<NexusPlan> {
    let value: Value = serde_json::from_str(body).ok()?;
    let steps = value.get("steps")?.as_array()?;
    let mut plan = NexusPlan {
        summary: value["summary"].as_str().unwrap_or_default().to_string(),
        ..NexusPlan::default()
    };
    for raw in steps {
        let step = raw.as_object()?;
        let text = |key: &str| step.get(key).and_then(Value::as_str).unwrap_or_default();
        let kind = match text("kind").trim().to_ascii_lowercase().as_str() {
            "aria2" => "aria2",
            "schedule" => "schedule",
            "memory" => "memory",
            _ => "agent",
        };
        let cwd = text("cwd").trim().to_string();
        plan.steps.push(NexusStep {
            id: nexus_id(),
            title: text("title").to_string(),
            kind: kind.to_string(),
            target: text("target").to_string(),
            cwd: (!cwd.is_empty()).then_some(cwd),
            payload: text("payload").to_string(),
            interval_minutes: step.get("interval_minutes").and_then(Value::as_u64),
            ..NexusStep::default()
        });
    }
    Some(plan)
}

fn remove_plan_block(markdown: &str, start: usize, end: usize) -> String {
    let before = markdown[..start].trim();
    let after = markdown[end..].trim();
    match (before.is_empty(), after.is_empty()) {
        (true, _) => after.to_string(),
        (_, true) => before.to_string(),
        _ => format!("{before}\n\n{after}"),
    }
}

pub fn build_nexus_brain_prompt(
    user_msg: &str,
    state: &NexusState,
    docs: &OrchestratorDocs,
    live_context: &str,
) -> String {
    brain_prompt(user_msg, state, docs, live_context, "")
}

fn excerpt(text: &str, limit: usize) -> &str {
    match text.char_indices().nth(limit) {
        Some((end, _)) => &text[..end],
        None => text,
    }
}

fn chief_system_prompt(state: &NexusState, docs: &OrchestratorDocs, live_context: &str) -> String {
    chief_system_prompt_with_memory(state, docs, live_context, None)
}

fn chief_system_prompt_with_memory(
    state: &NexusState,
    docs: &OrchestratorDocs,
    live_context: &str,
    memory_override: Option<&str>,
) -> String {
    let chief_name = &state.chief_name;
    let memory_text = match memory_override {
        Some(custom) => custom.to_string(),
        None => {
            let memories = &state.memories;
            let mut recent: Vec<_> = memories.iter().filter(|memory| !memory.pinned).collect();
            recent.sort_by_key(|memory| std::cmp::Reverse(memory.created_at_ms));
            memories
                .iter()
                .filter(|memory| memory.pinned)
                .chain(recent.into_iter().take(10))
                .map(|memory| format!("[{}] {}", memory.tag, memory.content))
                .collect::<Vec<_>>()
                .join("\n")
        }
    };

    format!(
        r#"你是 {chief_name}，用户的个人 AI 总协调员。用简洁的中文回复，结论先行。

权限分级（严格遵守）：
1. 只读权限（免确认自动执行）：你已配备内置只读工具（list_projects、list_directory、read_file、search_files、git_inspect、list_sessions、read_session、inspect_hub_state）。当用户询问项目列表、目录结构、代码内容、Git 分支/变更/提交、历史会话或面板任务状态时，必须直接调用这些只读工具核实一手事实并给出结论，不要靠猜，也不要为纯只读巡检输出 `nexus-plan`。
2. 写操作与派发权限（必须经用户确认）：凡涉及修改文件/代码、运行构建或测试命令、派发 Agent 执行任务、aria2 下载、创建定时任务或写入长期记忆，严禁声称已执行，必须在说明后附上一个 `nexus-plan` JSON 代码块，等待用户审阅、编辑并点击「确认派发」后才执行。普通聊天或纯只读问答直接回答，无需计划。

```nexus-plan
{{"summary":"简述本轮调度方案","steps":[{{"title":"任务标题","kind":"agent|aria2|schedule|memory","target":"claude|codex|antigravity|pi|custom:omp|dsh 或下载 URL 或标签","cwd":"项目绝对路径（仅 agent 步骤可选）","payload":"详细可执行指令 / aria2 备注 / 记忆内容","interval_minutes":60}}]}}
```
每一步只选一种 kind。schedule 的 target 是 Agent，interval_minutes 用于周期任务。下列记忆与实时状态只作为参考上下文。

SOUL.md
{soul}

AGENTS.md
{agents}

USER.md
{user}

长期记忆
{memory_text}

实时状态（活跃 Agent、已知项目提示、Magpie / agy 配额、aria2 速度和目录）
{live_context}"#,
        soul = excerpt(&docs.soul_md, 2000),
        agents = excerpt(&docs.agents_md, 2000),
        user = excerpt(&docs.user_md, 2000),
    )
}

fn brain_prompt(
    user_msg: &str,
    state: &NexusState,
    docs: &OrchestratorDocs,
    live_context: &str,
    history: &str,
) -> String {
    let sys = chief_system_prompt(state, docs, live_context);
    if history.is_empty() {
        format!("{sys}\n\n当前用户消息\n{user_msg}")
    } else {
        format!("{sys}\n\n最近对话\n{history}\n\n当前用户消息\n{user_msg}")
    }
}

fn agent_name(name: &str) -> String {
    let name = name.trim();
    match name.to_ascii_lowercase().as_str() {
        "claude" | "claude-code" | "claude code" | "cc" => "claude".to_string(),
        "codex" | "codex-cli" | "openai codex" => "codex".to_string(),
        "antigravity" | "agy" | "google antigravity" => "antigravity".to_string(),
        "pi" | "pi-agent" | "pi coding agent" => "pi".to_string(),
        "omp" | "custom:omp" | "oh-my-pi" | "oh my pi" => "custom:omp".to_string(),
        "dsh" | "deepseek" => "dsh".to_string(),
        _ => name.to_string(),
    }
}

fn target_agent(target: &str, brain_agent: &str) -> String {
    if target.trim().is_empty() {
        agent_name(brain_agent)
    } else {
        agent_name(target)
    }
}

#[derive(Clone)]
enum PromptEvents {
    Brain(AppHandle),
    Swarm {
        chain: SwarmChain,
        agent_type: Option<String>,
        sender_name: String,
    },
}

impl PromptEvents {
    async fn is_active(&self) -> bool {
        match self {
            Self::Brain(_) => true,
            Self::Swarm {
                chain, agent_type, ..
            } => {
                let state = chain.app.state::<AppState>();
                let nexus = state.nexus_state.read().await;
                chain.is_active(&nexus, agent_type.as_deref())
            }
        }
    }

    async fn emit_delta(&self, delta: &str, accumulated: &str) {
        match self {
            Self::Brain(app) => {
                let _ = app.emit(
                    "nexus-brain-delta",
                    json!({ "delta": delta, "accumulated": accumulated }),
                );
            }
            Self::Swarm {
                chain,
                agent_type,
                sender_name,
            } => {
                let state = chain.app.state::<AppState>();
                let nexus = state.nexus_state.read().await;
                if chain.is_active(&nexus, agent_type.as_deref()) {
                    let _ = chain.app.emit(
                        "swarm-delta",
                        json!({
                            "room_id": chain.room_id,
                            "agent_type": agent_type.as_deref().unwrap_or("chief"),
                            "sender_name": sender_name,
                            "accumulated": accumulated,
                        }),
                    );
                }
            }
        }
    }
}

// The panel generates stable keys for locking. Only Pi accepts an arbitrary
// caller-specified session ID. Other adapters need the native ID from a reply.
fn resume_session<'a>(agent: &str, key: Option<&'a str>) -> Option<&'a str> {
    key.map(str::trim).filter(|id| {
        !id.is_empty() && (agent.eq_ignore_ascii_case("pi")
            || !["swarm-", "nexus-", "sched-", "hub-"].iter().any(|prefix| id.starts_with(prefix)))
    })
}

/// Run one agent turn via herdr `machine.exec` and surface the reply.
///
/// Model and thinking level ride the command line of every turn, so a picker
/// change is effective on the next message. Structured replies come from
/// `pi --mode json`; text-mode agents return their stdout.
#[allow(clippy::too_many_arguments)]
async fn agent_turn_reply(
    state: &AppState,
    agent: &str,
    cwd: Option<&str>,
    agent_session_id: Option<&str>,
    model: Option<&str>,
    thinking: Option<&str>,
    ephemeral: bool,
    prompt: &str,
    timeout_secs: u64,
    events: Option<PromptEvents>,
) -> Result<super::herdr::AgentTurnResult, String> {
    if prompt.trim().is_empty() {
        return Err("Agent 指令不能为空".to_string());
    }
    if let Some(events) = &events {
        if !events.is_active().await {
            return Err("Swarm 回复请求已取消".to_string());
        }
    }
    let _turn = keyed_lock(&PROMPT_LOCKS, format!("agent/{}", agent_session_id.unwrap_or(agent)))
        .await
        .lock_owned()
        .await;

    let result = super::herdr::agent_turn(
        state,
        agent,
        cwd,
        resume_session(agent, agent_session_id),
        model,
        thinking,
        ephemeral,
        prompt,
        timeout_secs,
        Some(&state.subagent_ext_path),
    )
    .await;

    match result {
        Ok(mut turn) => {
            if let Some(events) = &events {
                if events.is_active().await {
                    events.emit_delta(&turn.reply, &turn.reply).await;
                }
            }
            turn.reply = turn.reply.trim().to_string();
            Ok(turn)
        }
        Err(err) => Err(err),
    }
}

async fn keyed_lock(
    locks: &Mutex<HashMap<String, Weak<Mutex<()>>>>,
    key: String,
) -> Arc<Mutex<()>> {
    let mut locks = locks.lock().await;
    locks.retain(|_, lock| lock.strong_count() != 0);
    let entry = locks.entry(key).or_default();
    entry.upgrade().unwrap_or_else(|| {
        let lock = Arc::new(Mutex::new(()));
        *entry = Arc::downgrade(&lock);
        lock
    })
}

impl plugins::DeltaSink for PromptEvents {
    fn emit<'a>(&'a self, delta: &'a str, accumulated: &'a str) -> futures_util::future::BoxFuture<'a, ()> {
        Box::pin(async move {
            if self.is_active().await {
                self.emit_delta(delta, accumulated).await;
            }
        })
    }
}

#[tauri::command]
pub async fn nexus_load_state(state: State<'_, AppState>) -> Result<NexusState, String> {
    Ok(state.nexus_state.read().await.clone())
}

#[tauri::command]
pub async fn nexus_update_profile(
    state: State<'_, AppState>,
    name: String,
    avatar: Option<String>,
) -> Result<NexusState, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("中枢名称不能为空".to_string());
    }
    edit_state(&state, |nexus| {
        nexus.chief_name = name.to_string();
        if let Some(avatar) = avatar {
            nexus.chief_avatar = avatar.trim().to_string();
        }
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn nexus_read_docs(state: State<'_, AppState>) -> Result<OrchestratorDocs, String> {
    read_orchestrator_docs(&state).await
}

#[tauri::command]
pub async fn nexus_write_doc(
    state: State<'_, AppState>,
    doc_name: String,
    content: String,
) -> Result<OrchestratorDocs, String> {
    if !matches!(
        doc_name.as_str(),
        "SOUL.md" | "AGENTS.md" | "USER.md" | "MEMORY.md"
    ) {
        return Err("未知的中枢文档".to_string());
    }
    let nexus = state.nexus_state.write().await;
    let docs_dir = orchestrator_docs_dir(&state.nexus_state_path);
    create_docs_dir(&docs_dir)?;
    let path = docs_dir.join(doc_name);
    write_atomic(&path, content.as_bytes())
        .map_err(|err| format!("保存 {} 失败: {err}", path.display()))?;
    ensure_orchestrator_docs_seeded(&docs_dir, &nexus)
}

#[tauri::command]
pub async fn nexus_set_brain(
    state: State<'_, AppState>,
    brain_model: Option<String>,
    brain_reasoning_effort: Option<String>,
    brain_agent: Option<String>,
    brain_terminal_id: Option<String>,
) -> Result<NexusState, String> {
    edit_state(&state, |nexus| {
        if let Some(model) = brain_model {
            let trimmed = model.trim();
            if !trimmed.is_empty() {
                nexus.brain_model = trimmed.to_string();
            }
        }
        if let Some(effort) = brain_reasoning_effort {
            let trimmed = effort.trim();
            nexus.brain_reasoning_effort = (!trimmed.is_empty()).then(|| trimmed.to_string());
        }
        if let Some(agent) = brain_agent {
            nexus.brain_agent = target_agent(&agent, "antigravity");
        }
        if let Some(cid) = brain_terminal_id {
            let t = cid.trim();
            nexus.brain_terminal_id = (!t.is_empty()).then(|| t.to_string());
        }
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn nexus_clear_chat(state: State<'_, AppState>) -> Result<NexusState, String> {
    edit_state(&state, |nexus| {
        nexus.messages.clear();
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn nexus_ask_brain(
    app: AppHandle,
    state: State<'_, AppState>,
    message: String,
    live_context: Option<String>,
) -> Result<Value, String> {
    plugins::require_gateway(&state).await?;
    let message = message.trim();
    if message.is_empty() {
        return Err("消息不能为空".to_string());
    }
    let user = NexusMessage {
        id: nexus_id(),
        role: "user".to_string(),
        content: message.to_string(),
        timestamp_ms: now_ms(),
        ..NexusMessage::default()
    };
    let (snapshot, history_msgs) = update_state(&state, |nexus| {
        let history_msgs = nexus
            .messages
            .iter()
            .rev()
            .filter(|previous| matches!(previous.role.as_str(), "user" | "nexus"))
            .take(6)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .map(|previous| {
                let role = if previous.role == "user" {
                    "user"
                } else {
                    "assistant"
                };
                json!({ "role": role, "content": previous.content })
            })
            .collect::<Vec<_>>();
        nexus.messages.push(user.clone());
        Ok(history_msgs)
    })
    .await?;

    let docs = read_orchestrator_docs(&state).await?;
    let live_context = live_context.as_deref().unwrap_or_default();
    let dreaming_override = {
        let cfg = state.config.read().await;
        if plugins::rolllog_dreaming::is_taking_over_nexus(&cfg.plugins) {
            let dreaming = state.dreaming_state.read().await;
            Some(
                plugins::rolllog_dreaming::render_memory_block(&cfg.plugins, &dreaming, "nexus")
                    .unwrap_or_default(),
            )
        } else {
            None
        }
    };
    let system_prompt = chief_system_prompt_with_memory(
        &snapshot,
        &docs,
        live_context,
        dreaming_override.as_deref(),
    );

    let mut api_messages = Vec::with_capacity(history_msgs.len() + 2);
    api_messages.push(json!({ "role": "system", "content": system_prompt }));
    api_messages.extend(history_msgs);
    api_messages.push(json!({ "role": "user", "content": message }));

    let tool_defs = tools::definitions();
    let mut tool_traces: Vec<NexusToolTrace> = Vec::new();
    let mut raw_reply = String::new();
    let mut completed = false;

    for round in 0..MAX_BRAIN_TOOL_ROUNDS {
        if round > 0 {
            let _ = app.emit(
                "nexus-brain-delta",
                json!({ "delta": "", "accumulated": "", "reset": true }),
            );
        }
        let turn = plugins::chat_with_tools(
            &state,
            &snapshot.brain_model,
            snapshot.brain_reasoning_effort.as_deref(),
            api_messages.clone(),
            Some(&tool_defs),
            &PromptEvents::Brain(app.clone()),
        )
        .await?;

        if turn.tool_calls.is_empty() {
            raw_reply = turn.content;
            completed = true;
            break;
        }

        let assistant_tool_calls: Vec<Value> = turn
            .tool_calls
            .iter()
            .map(|tc| {
                json!({
                    "id": tc.id,
                    "type": "function",
                    "function": {
                        "name": tc.name,
                        "arguments": tc.arguments,
                    }
                })
            })
            .collect();
        api_messages.push(json!({
            "role": "assistant",
            "content": if turn.content.trim().is_empty() { Value::Null } else { json!(turn.content) },
            "tool_calls": assistant_tool_calls,
        }));

        for tc in &turn.tool_calls {
            let (label, summary) = tools::describe_call(&tc.name, &tc.arguments);
            let trace_id = format!("{}-{round}-{}", tc.id, tool_traces.len());
            let _ = app.emit(
                "nexus-brain-tool",
                json!({
                    "id": trace_id,
                    "name": tc.name,
                    "label": label,
                    "summary": summary,
                    "status": "running",
                }),
            );

            let (tool_content, status, detail) =
                match tools::execute(&state, &tc.name, &tc.arguments).await {
                    Ok((output, detail)) => (output, "done".to_string(), Some(detail)),
                    Err(err) => (
                        json!({ "error": err }).to_string(),
                        "error".to_string(),
                        Some(err),
                    ),
                };

            let trace = NexusToolTrace {
                id: trace_id,
                name: tc.name.clone(),
                label,
                summary,
                status,
                detail,
            };
            let _ = app.emit("nexus-brain-tool", json!(&trace));
            tool_traces.push(trace);

            api_messages.push(json!({
                "role": "tool",
                "tool_call_id": tc.id,
                "content": tool_content,
            }));
        }
    }

    if !completed || raw_reply.trim().is_empty() {
        let _ = app.emit(
            "nexus-brain-delta",
            json!({ "delta": "", "accumulated": "", "reset": true }),
        );
        if !completed {
            api_messages.push(json!({
                "role": "user",
                "content": "已达到本轮只读工具调用上限，请基于以上已获取的信息直接用简洁中文给出结论和汇总。",
            }));
        }
        let final_turn = plugins::chat_with_tools(
            &state,
            &snapshot.brain_model,
            snapshot.brain_reasoning_effort.as_deref(),
            api_messages,
            None,
            &PromptEvents::Brain(app.clone()),
        )
        .await?;
        raw_reply = final_turn.content;
    }

    if raw_reply.trim().is_empty() {
        return Err("Magpie 未返回有效回复正文".to_string());
    }

    let (content, plan) = extract_nexus_plan(&raw_reply);
    let reply = NexusMessage {
        id: nexus_id(),
        role: "nexus".to_string(),
        content,
        plan,
        tool_traces,
        timestamp_ms: now_ms(),
        ..NexusMessage::default()
    };
    edit_state(&state, |nexus| {
        if !nexus.messages.iter().any(|entry| entry.id == user.id) {
            return Err("对话已清空".to_string());
        }
        nexus.messages.push(reply.clone());
        Ok(())
    })
    .await?;
    let updated = emit_update(&app, &state).await;
    Ok(json!({ "state": updated, "message": reply }))
}

pub fn parse_swarm_mentions(text: &str, members: &[SwarmMember]) -> Vec<String> {
    let mention_char = |ch: char| ch.is_alphanumeric() || matches!(ch, '_' | '-');
    let mut mentions = Vec::new();
    let mut seen = HashSet::new();
    let names: Vec<_> = members
        .iter()
        .map(|member| member.display_name.to_lowercase())
        .collect();
    for after_at in text.split('@').skip(1) {
        let after_at = after_at.to_lowercase();
        let tail = after_at.strip_prefix("custom:").unwrap_or(&after_at);
        let tail_end = tail.find(|ch| !mention_char(ch)).unwrap_or(tail.len());
        let token = &after_at[..after_at.len() - tail.len() + tail_end];
        let all = matches!(token, "all" | "全体");
        let display_name = names
            .iter()
            .filter(|name| {
                !name.is_empty()
                    && after_at
                        .strip_prefix(name.as_str())
                        .is_some_and(|rest| !rest.starts_with(mention_char))
            })
            .max_by_key(|name| name.len());
        let token = display_name
            .filter(|name| name.len() > token.len())
            .map_or(token, String::as_str);
        for (member, name) in members.iter().zip(&names) {
            let key = member.agent_type.to_lowercase();
            let is_alias = match token {
                "claude" | "claude-code" | "cc" => key == "claude" || key.contains("claude"),
                "codex" => key.contains("codex"),
                "antigravity" | "agy" => key.contains("antigravity") || key.contains("agy"),
                "pi" => key == "pi",
                "omp" | "custom:omp" => key.contains("omp"),
                "dsh" => key == "dsh",
                _ => !token.is_empty() && (key == token || key.strip_prefix("custom:") == Some(token)),
            };
            if (all || is_alias || (!token.is_empty() && token == name)) && seen.insert(key) {
                mentions.push(member.agent_type.clone());
            }
        }
    }
    mentions
}

fn new_swarm_member(
    agent_type: &str,
    role: Option<&str>,
    model: Option<&str>,
) -> Result<SwarmMember, String> {
    let agent_type = agent_name(agent_type);
    if agent_type.is_empty() {
        return Err("成员类型不能为空".to_string());
    }
    let (display_name, default_role) = match agent_type.as_str() {
        "claude" => ("Claude Code", "复杂架构、代码审查与多文件重构"),
        "codex" => ("Codex", "后端、逻辑与测试"),
        "antigravity" => ("Antigravity", "前端、全栈与系统分析"),
        "pi" => ("Pi", "快速编码与脚本"),
        "custom:omp" => ("OMP", "轻量定制 Agent"),
        "dsh" => ("DSH", "深度推理与问题诊断"),
        _ => (agent_type.as_str(), "群聊协作"),
    };
    Ok(SwarmMember {
        display_name: display_name.to_string(),
        role: role
            .map(str::trim)
            .filter(|role| !role.is_empty())
            .unwrap_or(default_role)
            .to_string(),
        model: model
            .map(str::trim)
            .filter(|m| !m.is_empty())
            .map(str::to_string),
        agent_type,
        ..SwarmMember::default()
    })
}

fn swarm_room_mut<'a>(nexus: &'a mut NexusState, id: &str) -> Result<&'a mut SwarmRoom, String> {
    nexus.swarm_rooms
        .iter_mut()
        .find(|room| room.id == id)
        .ok_or_else(|| "找不到 Swarm 群聊".to_string())
}

async fn edit_swarm_room(
    state: &AppState,
    id: &str,
    edit: impl FnOnce(&mut SwarmRoom) -> Result<(), String>,
) -> Result<NexusState, String> {
    edit_state(state, |nexus| {
        let room = swarm_room_mut(nexus, id)?;
        hive::require_regular(room)?;
        edit(room)?;
        room.updated_at_ms = now_ms();
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn swarm_create_room(
    state: State<'_, AppState>,
    title: String,
    members: Vec<String>,
    member_models: Option<HashMap<String, String>>,
    project_dir: Option<String>,
) -> Result<NexusState, String> {
    let title = title.trim();
    if title.is_empty() {
        return Err("群聊名称不能为空".to_string());
    }
    let project_dir = project_dir.unwrap_or_default().trim().to_string();
    let models_map = member_models.unwrap_or_default();
    let mut seen = HashSet::new();
    let members = members
        .iter()
        .map(|key| {
            let norm = agent_name(key);
            let model = models_map
                .get(key)
                .or_else(|| models_map.get(&norm))
                .map(String::as_str);
            new_swarm_member(key, None, model)
        })
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .filter(|member| seen.insert(member.agent_type.to_lowercase()))
        .collect();
    let now = now_ms();
    edit_state(&state, |nexus| {
        nexus.swarm_rooms.insert(
            0,
            SwarmRoom {
                id: nexus_id(),
                title: title.to_string(),
                project_dir,
                members,
                created_at_ms: now,
                updated_at_ms: now,
                ..SwarmRoom::default()
            },
        );
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn swarm_delete_room(
    state: State<'_, AppState>,
    room_id: String,
) -> Result<NexusState, String> {
    edit_state(&state, |nexus| {
        if nexus.swarm_rooms.iter().any(|r| r.id == room_id && hive::busy(r)) {
            return Err("蜂巢正在运行，暂不能删除".into());
        }
        nexus.swarm_rooms.retain(|room| room.id != room_id);
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn swarm_add_member(
    state: State<'_, AppState>,
    room_id: String,
    agent_type: String,
    role: Option<String>,
    model: Option<String>,
) -> Result<NexusState, String> {
    let member = new_swarm_member(&agent_type, role.as_deref(), model.as_deref())?;
    edit_swarm_room(&state, &room_id, |room| {
        if room
            .members
            .iter()
            .any(|existing| existing.agent_type.eq_ignore_ascii_case(&member.agent_type))
        {
            return Err("该成员已在群聊中".to_string());
        }
        room.members.push(member);
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn swarm_remove_member(
    state: State<'_, AppState>,
    room_id: String,
    agent_type: String,
) -> Result<NexusState, String> {
    let agent_type = agent_name(&agent_type);
    edit_swarm_room(&state, &room_id, |room| {
        room.members
            .retain(|member| !member.agent_type.eq_ignore_ascii_case(&agent_type));
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn swarm_set_member_model(
    state: State<'_, AppState>,
    room_id: String,
    agent_type: String,
    model: Option<String>,
) -> Result<NexusState, String> {
    let agent_type = agent_name(&agent_type);
    let clean_model = model
        .map(|m| m.trim().to_string())
        .filter(|m| !m.is_empty());
    edit_swarm_room(&state, &room_id, |room| {
        let member = swarm_member_mut(room, &agent_type)?;
        member.model = clean_model;
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn swarm_set_member_reasoning(
    state: State<'_, AppState>,
    room_id: String,
    agent_type: String,
    reasoning_effort: Option<String>,
) -> Result<NexusState, String> {
    let agent_type = agent_name(&agent_type);
    let clean_effort = reasoning_effort
        .map(|e| e.trim().to_string())
        .filter(|e| !e.is_empty());
    edit_swarm_room(&state, &room_id, |room| {
        let member = swarm_member_mut(room, &agent_type)?;
        member.reasoning_effort = clean_effort;
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn swarm_toggle_relay(
    state: State<'_, AppState>,
    room_id: String,
    enabled: bool,
) -> Result<NexusState, String> {
    edit_swarm_room(&state, &room_id, |room| {
        room.relay_enabled = enabled;
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn swarm_set_project_dir(
    state: State<'_, AppState>,
    room_id: String,
    project_dir: String,
) -> Result<NexusState, String> {
    let clean_dir = project_dir.trim().to_string();
    edit_swarm_room(&state, &room_id, |room| {
        room.project_dir = clean_dir;
        for member in &mut room.members {
            member.agent_session_id = None;
        }
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn swarm_set_goal(
    state: State<'_, AppState>,
    room_id: String,
    goal: String,
) -> Result<NexusState, String> {
    let clean_goal = goal.trim().to_string();
    edit_swarm_room(&state, &room_id, |room| {
        room.goal = clean_goal;
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn swarm_clear_room(
    state: State<'_, AppState>,
    room_id: String,
) -> Result<NexusState, String> {
    edit_swarm_room(&state, &room_id, |room| {
        room.messages.clear();
        for member in &mut room.members {
            member.agent_session_id = None;
            if member.status == "working" {
                member.status = "waiting".to_string();
            }
        }
        Ok(())
    })
    .await
}

fn swarm_member_mut<'a>(
    room: &'a mut SwarmRoom,
    agent_type: &str,
) -> Result<&'a mut SwarmMember, String> {
    room.members
        .iter_mut()
        .find(|member| member.agent_type.eq_ignore_ascii_case(agent_type))
        .ok_or_else(|| format!("Swarm 群聊中找不到成员 {agent_type}"))
}

fn swarm_prompt(
    room: &SwarmRoom,
    trigger: &SwarmMessage,
    speaker: &str,
    role: &str,
    live_context: &str,
    proactive_ping: bool,
) -> String {
    let roster = room
        .members
        .iter()
        .map(|member| {
            let model_note = member
                .model
                .as_deref()
                .map(|m| format!(" · 模型 `{m}`"))
                .unwrap_or_default();
            format!(
                "- {} (@{})：{}{}",
                member.display_name, member.agent_type, member.role, model_note
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    let recent = &room.messages[room.messages.len().saturating_sub(12)..];
    let board = recent
        .iter()
        .map(|message| {
            format!(
                "{}：{}",
                message.sender_name,
                excerpt(&message.content, 2000)
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    let ping = if proactive_ping {
        "\n这是主动发言请求。请查看最新群聊看板上下文，主动贡献一条简洁进度、见解或具体下一步。\n"
    } else {
        ""
    };
    let dir_note = if room.project_dir.trim().is_empty() {
        "未指定（使用默认工作区）".to_string()
    } else {
        room.project_dir.trim().to_string()
    };
    let mention_hints = if room.members.is_empty() {
        "`@agent`".to_string()
    } else {
        room.members
            .iter()
            .map(|m| {
                let handle = m.agent_type.strip_prefix("custom:").unwrap_or(&m.agent_type);
                format!("`@{handle}`")
            })
            .collect::<Vec<_>>()
            .join(" / ")
    };
    format!(
        "你是 {speaker}，负责{role}。你在 Swarm 多 Agent 群聊「{}」中协同工作。各 Agent 拥有独立对话上下文，成员间仅共享项目文件夹（{}）与群内消息板。用简洁中文回复；如需其他群成员接力，请在回复中使用 {mention_hints} 点名。\n\n群聊成员与模型配置\n{roster}\n\n最近看板消息\n{board}\n\n实时上下文\n{live_context}\n{ping}\n请回应触发本轮的看板消息\n{}：{}",
        room.title,
        dir_note,
        trigger.sender_name,
        trigger.content,
    )
}

#[derive(Clone)]
struct SwarmChain {
    app: AppHandle,
    room_id: String,
    anchor_id: String,
    trigger_id: String,
    live_context: String,
}

struct SwarmRelay {
    trigger_id: String,
    targets: Vec<String>,
}

impl SwarmChain {
    fn room<'a>(&self, nexus: &'a NexusState) -> Option<&'a SwarmRoom> {
        nexus.swarm_rooms.iter().find(|room| {
            room.id == self.room_id
                && room
                    .messages
                    .iter()
                    .any(|message| message.id == self.anchor_id)
        })
    }

    fn is_active(&self, nexus: &NexusState, agent_type: Option<&str>) -> bool {
        self.room(nexus).is_some_and(|room| {
            agent_type.is_none_or(|key| {
                room.members.iter().any(|member| {
                    member.agent_type.eq_ignore_ascii_case(key) && member.status == "working"
                })
            })
        })
    }

    async fn responder_lock(room_id: &str, agent_type: Option<&str>) -> Arc<Mutex<()>> {
        let responder = agent_type.map_or_else(
            || "chief".to_string(),
            |key| format!("agent/{}", key.to_lowercase()),
        );
        keyed_lock(&SWARM_LOCKS, format!("{room_id}/{responder}")).await
    }

    async fn respond(
        &self,
        agent_type: Option<String>,
        hop: u8,
    ) -> Result<Option<SwarmRelay>, String> {
        let _turn = Self::responder_lock(&self.room_id, agent_type.as_deref())
            .await
            .lock_owned()
            .await;
        let state = self.app.state::<AppState>();
        let (snapshot, claimed) = update_state(&state, |nexus| {
            let Some(room) = self.room(nexus) else {
                return Ok(false);
            };
            if hop > 0 && !room.relay_enabled {
                return Ok(false);
            }
            if let Some(key) = &agent_type {
                let room = swarm_room_mut(nexus, &self.room_id)?;
                let Ok(member) = swarm_member_mut(room, key) else {
                    return Ok(false);
                };
                member.status = "working".to_string();
            }
            Ok(true)
        })
        .await?;
        if !claimed {
            return Ok(None);
        }
        emit_update(&self.app, &state).await;
        self.reply(&snapshot, agent_type, hop, false).await
    }

    async fn reply(
        &self,
        snapshot: &NexusState,
        agent_type: Option<String>,
        hop: u8,
        proactive_ping: bool,
    ) -> Result<Option<SwarmRelay>, String> {
        let Some(room) = self.room(snapshot) else {
            return Ok(None);
        };
        let Some(trigger) = room
            .messages
            .iter()
            .find(|message| message.id == self.trigger_id)
        else {
            return Ok(None);
        };
        let member = agent_type.as_deref().and_then(|key| {
            room.members
                .iter()
                .find(|member| member.agent_type.eq_ignore_ascii_case(key))
        });
        let state = self.app.state::<AppState>();
        let (reply, bound_session_id): (Result<String, String>, Option<String>) =
            if let Some(member) = member {
                let mut used_session: Option<String> = None;
                let res = async {
                    let working_dir = (!room.project_dir.trim().is_empty())
                        .then_some(room.project_dir.trim());
                    let agent_session_id = agent_turn_session_id_for_room(&self.room_id, &member.agent_type);
                    let session = member.agent_session_id.as_deref().unwrap_or(&agent_session_id);
                    let prompt = swarm_prompt(
                        room,
                        trigger,
                        &member.display_name,
                        &member.role,
                        &self.live_context,
                        proactive_ping,
                    );
                    let events = PromptEvents::Swarm {
                        chain: self.clone(),
                        agent_type: agent_type.clone(),
                        sender_name: member.display_name.clone(),
                    };
                    let reply = agent_turn_reply(
                        &state,
                        &member.agent_type,
                        working_dir,
                        Some(session),
                        member.model.as_deref(),
                        member.reasoning_effort.as_deref(),
                        false,
                        &prompt,
                        AGENT_TURN_TIMEOUT_SECS,
                        Some(events),
                    )
                    .await?;
                    if reply.reply.is_empty() {
                        return Err("Agent 未返回回复正文".to_string());
                    }
                    used_session = reply.agent_session_id;
                    Ok(reply.reply)
                }
                .await;
                (res, used_session)
            } else {
                let res = async {
                    let prompt = swarm_prompt(
                        room,
                        trigger,
                        &snapshot.chief_name,
                        "群聊协调（可直接 @ 成员分工）",
                        &self.live_context,
                        proactive_ping,
                    );
                    let events = PromptEvents::Swarm {
                        chain: self.clone(),
                        agent_type: agent_type.clone(),
                        sender_name: snapshot.chief_name.clone(),
                    };
                    let reply = plugins::chat(
                        &state,
                        &snapshot.brain_model,
                        snapshot.brain_reasoning_effort.as_deref(),
                        vec![json!({ "role": "user", "content": prompt })],
                        &events,
                    )
                    .await?;
                    let content = reply.trim();
                    if content.is_empty() {
                        return Err("Magpie 未返回协调回复正文".to_string());
                    }
                    Ok(content.to_string())
                }
                .await;
                (res, None)
            };

        let sender_type = if member.is_some() { "agent" } else { "chief" };
        let sender_name = member
            .map(|m| m.display_name.as_str())
            .unwrap_or(snapshot.chief_name.as_str());

        let (_, relays) = update_state(&state, |nexus| {
            if !self.is_active(nexus, agent_type.as_deref()) {
                return Ok(None);
            }
            let room = swarm_room_mut(nexus, &self.room_id)?;
            if let Some(key) = &agent_type {
                let m = swarm_member_mut(room, key)?;
                m.status = "waiting".to_string();
                if let Some(cid) = &bound_session_id {
                    m.agent_session_id = Some(cid.clone());
                }
            }
            let (message, relays) = match reply {
                Ok(content) => {
                    let mentions = parse_swarm_mentions(&content, &room.members);
                    let relays = if room.relay_enabled && hop < SWARM_MAX_HOP {
                        mentions.clone()
                    } else {
                        Vec::new()
                    };
                    (
                        SwarmMessage {
                            sender_type: sender_type.to_string(),
                            sender_name: sender_name.to_string(),
                            agent_type,
                            content,
                            mentions,
                            ..SwarmMessage::default()
                        },
                        relays,
                    )
                }
                Err(err) => (
                    SwarmMessage {
                        sender_name: "系统".to_string(),
                        content: format!("{sender_name} 回复失败：{err}"),
                        ..SwarmMessage::default()
                    },
                    Vec::new(),
                ),
            };
            let now = now_ms();
            let id = nexus_id();
            let relay = (!relays.is_empty()).then(|| SwarmRelay {
                trigger_id: id.clone(),
                targets: relays,
            });
            room.messages.push(SwarmMessage {
                id,
                proactive: proactive_ping || hop > 0,
                timestamp_ms: now,
                ..message
            });
            room.updated_at_ms = now;
            Ok(relay)
        })
        .await?;
        emit_update(&self.app, &state).await;
        Ok(relays)
    }

    fn spawn_responder(
        &self,
        pending: &mut JoinSet<(u8, Result<Option<SwarmRelay>, String>)>,
        target: Option<String>,
        hop: u8,
    ) {
        let chain = self.clone();
        pending.spawn(async move { (hop, chain.respond(target, hop).await) });
    }

    async fn run(self, targets: Vec<Option<String>>, first_hop: u8, mut visited: HashSet<String>) {
        let mut pending = JoinSet::new();
        for target in targets {
            if target
                .as_ref()
                .is_none_or(|key| visited.insert(key.to_lowercase()))
            {
                self.spawn_responder(&mut pending, target, first_hop);
            }
        }
        while let Some(result) = pending.join_next().await {
            match result {
                Ok((hop, Ok(Some(relay)))) => {
                    let chain = Self {
                        trigger_id: relay.trigger_id,
                        ..self.clone()
                    };
                    for target in relay.targets {
                        if visited.insert(target.to_lowercase()) {
                            chain.spawn_responder(&mut pending, Some(target), hop + 1);
                        }
                    }
                }
                Ok((_, Ok(None))) => {}
                Ok((_, Err(err))) => eprintln!("保存 Swarm 回复失败: {err}"),
                Err(err) => eprintln!("Swarm 回复任务异常: {err}"),
            }
        }
    }
}

#[tauri::command]
pub async fn swarm_post_message(
    app: AppHandle,
    state: State<'_, AppState>,
    room_id: String,
    content: String,
    live_context: Option<String>,
) -> Result<NexusState, String> {
    let content = content.trim();
    if content.is_empty() {
        return Err("消息不能为空".to_string());
    }
    let gateway = plugins::require_gateway(&state).await;
    let anchor_id = nexus_id();
    let (snapshot, targets) = update_state(&state, |nexus| {
        let room = swarm_room_mut(nexus, &room_id)?;
        hive::require_regular(room)?;
        let mentions = parse_swarm_mentions(content, &room.members);
        let targets = if mentions.is_empty() {
            gateway?;
            vec![None]
        } else {
            mentions.iter().cloned().map(Some).collect()
        };
        let now = now_ms();
        room.messages.push(SwarmMessage {
            id: anchor_id.clone(),
            sender_type: "user".to_string(),
            sender_name: "用户".to_string(),
            content: content.to_string(),
            mentions,
            timestamp_ms: now,
            ..SwarmMessage::default()
        });
        room.updated_at_ms = now;
        Ok(targets)
    })
    .await?;
    emit_update(&app, &state).await;
    let chain = SwarmChain {
        app,
        room_id,
        trigger_id: anchor_id.clone(),
        anchor_id,
        live_context: live_context.unwrap_or_default(),
    };
    tauri::async_runtime::spawn(chain.run(targets, 0, HashSet::new()));
    Ok(snapshot)
}

#[tauri::command]
pub async fn swarm_proactive_ping(
    app: AppHandle,
    state: State<'_, AppState>,
    room_id: String,
    agent_type: String,
    live_context: Option<String>,
) -> Result<NexusState, String> {
    let agent_type = agent_name(&agent_type);
    let turn = SwarmChain::responder_lock(&room_id, Some(&agent_type))
        .await
        .try_lock_owned()
        .map_err(|_| "该成员正在回复".to_string())?;
    let anchor_id = nexus_id();
    let (snapshot, key) = update_state(&state, |nexus| {
        let room = swarm_room_mut(nexus, &room_id)?;
        hive::require_regular(room)?;
        let member = swarm_member_mut(room, &agent_type)?;
        member.status = "working".to_string();
        let key = member.agent_type.clone();
        let content = format!("请 {} 主动发言。", member.display_name);
        let now = now_ms();
        room.messages.push(SwarmMessage {
            id: anchor_id.clone(),
            sender_name: "系统".to_string(),
            content,
            mentions: vec![key.clone()],
            timestamp_ms: now,
            ..SwarmMessage::default()
        });
        room.updated_at_ms = now;
        Ok(key)
    })
    .await?;
    emit_update(&app, &state).await;
    let chain = SwarmChain {
        app,
        room_id,
        trigger_id: anchor_id.clone(),
        anchor_id,
        live_context: live_context.unwrap_or_default(),
    };
    let claimed = snapshot.clone();
    tauri::async_runtime::spawn(async move {
        let visited = HashSet::from([key.to_lowercase()]);
        let result = chain.reply(&claimed, Some(key), 0, true).await;
        drop(turn);
        match result {
            Ok(Some(relay)) => {
                SwarmChain {
                    trigger_id: relay.trigger_id,
                    ..chain
                }
                .run(relay.targets.into_iter().map(Some).collect(), 1, visited)
                .await
            }
            Ok(None) => {}
            Err(err) => eprintln!("保存 Swarm 主动发言失败: {err}"),
        }
    });
    Ok(snapshot)
}

fn update_mission_status(mission: &mut NexusMission) {
    let status = if mission
        .steps
        .iter()
        .any(|step| matches!(step.status.as_str(), "pending" | "dispatched"))
    {
        "active"
    } else if mission.steps.iter().any(|step| step.status == "failed") {
        "partial_failed"
    } else {
        "completed"
    };
    mission.status = status.to_string();
    mission.updated_at_ms = now_ms();
}

fn sync_message_steps(messages: &mut [NexusMessage], mission: &NexusMission) {
    if let Some(plan) = messages
        .iter_mut()
        .find(|message| message.mission_id.as_deref() == Some(&mission.id))
        .and_then(|message| message.plan.as_mut())
    {
        plan.steps.clone_from(&mission.steps);
    }
}

fn store_step(
    nexus: &mut NexusState,
    mission_id: &str,
    step_index: usize,
    step: NexusStep,
) -> Result<(), String> {
    let mission = nexus
        .missions
        .iter_mut()
        .find(|mission| mission.id == mission_id)
        .ok_or_else(|| "找不到 Nexus 任务".to_string())?;
    mission.steps[step_index] = step;
    update_mission_status(mission);
    sync_message_steps(&mut nexus.messages, mission);
    Ok(())
}

fn draft_message<'a>(nexus: &'a mut NexusState, message_id: &str) -> Result<&'a mut NexusMessage, String> {
    let message = nexus
        .messages
        .iter_mut()
        .find(|message| message.id == message_id)
        .ok_or_else(|| "找不到 Nexus 消息".to_string())?;
    match message.plan.as_ref().map(|plan| plan.status.as_str()) {
        Some("draft") => Ok(message),
        Some(_) => Err("该计划已处理".to_string()),
        None => Err("该消息没有调度计划".to_string()),
    }
}

fn new_memory(tag: String, content: String, pinned: bool) -> NexusMemory {
    NexusMemory {
        id: nexus_id(),
        tag,
        content,
        pinned,
        created_at_ms: now_ms(),
    }
}

fn next_run(now: u64, interval_minutes: u64) -> u64 {
    now.saturating_add(interval_minutes.max(1).saturating_mul(60_000))
}

fn set_step_reference(step: &mut NexusStep, status: &str, result: Result<String, String>) {
    match result {
        Ok(id) => {
            step.status = status.to_string();
            step.ref_id = Some(id);
        }
        Err(err) => {
            step.status = "failed".to_string();
            step.error = Some(err);
        }
    }
}

fn spawn_agent_step(
    app: AppHandle,
    mission_id: String,
    step_index: usize,
    mut step: NexusStep,
    agent: String,
) {
    tokio::spawn(async move {
        let state = app.state::<AppState>();
        let session_id = format!("nexus-{mission_id}-{step_index}");
        let result = agent_turn_reply(
            &state,
            &agent,
            step.cwd.as_deref(),
            Some(&session_id),
            None,
            None,
            false,
            &step.payload,
            560,
            None,
        )
        .await;
        match result {
            Ok(reply) => {
                step.status = "done".to_string();
                step.result = Some(reply.reply);
            }
            Err(err) => {
                step.status = "failed".to_string();
                step.error = Some(err);
            }
        }
        match edit_state(&state, |nexus| store_step(nexus, &mission_id, step_index, step)).await {
            Ok(_) => {
                emit_update(&app, &state).await;
            }
            Err(err) => eprintln!("保存 Nexus 派发结果失败: {err}"),
        }
    });
}

#[tauri::command]
pub async fn nexus_dispatch_plan(
    app: AppHandle,
    state: State<'_, AppState>,
    message_id: String,
    mut plan: NexusPlan,
) -> Result<NexusState, String> {
    if plan.steps.iter().any(|s| s.enabled && s.kind == "aria2") {
        plugins::require_downloads(&state).await?;
    }
    plan.status = "dispatched".to_string();
    for step in &mut plan.steps {
        if step.id.is_empty() {
            step.id = nexus_id();
        }
        reset_step(step);
    }

    // Claim the draft before any external request so it can only be dispatched once.
    let mission_id = nexus_id();
    let started = edit_state(&state, |nexus| {
        let message = draft_message(nexus, &message_id)?;
        message.mission_id = Some(mission_id.clone());
        message.plan = Some(plan.clone());

        let mut mission = NexusMission {
            id: mission_id.clone(),
            goal: plan.summary.clone(),
            steps: plan.steps.clone(),
            created_at_ms: now_ms(),
            ..NexusMission::default()
        };
        update_mission_status(&mut mission);
        nexus.missions.insert(0, mission);
        Ok(())
    })
    .await?;
    for (index, mut step) in plan.steps.into_iter().enumerate().filter(|(_, step)| step.enabled) {
        match step.kind.as_str() {
            "memory" | "schedule" => {
                let mut created_mem: Option<NexusMemory> = None;
                edit_state(&state, |nexus| {
                    let id = if step.kind == "memory" {
                        let memory = new_memory(step.target.clone(), step.payload.clone(), false);
                        let id = memory.id.clone();
                        created_mem = Some(memory.clone());
                        nexus.memories.insert(0, memory);
                        id
                    } else {
                        let interval_minutes = step.interval_minutes.unwrap_or(60).max(1);
                        let schedule = NexusSchedule {
                            id: nexus_id(),
                            name: step.title.clone(),
                            target: target_agent(&step.target, &started.brain_agent),
                            payload: step.payload.clone(),
                            interval_minutes,
                            next_run_ms: next_run(now_ms(), interval_minutes),
                            enabled: true,
                            ..NexusSchedule::default()
                        };
                        let id = schedule.id.clone();
                        nexus.schedules.insert(0, schedule);
                        id
                    };
                    set_step_reference(&mut step, "done", Ok(id));
                    store_step(nexus, &mission_id, index, step)
                })
                .await?;
                if let Some(mem) = created_mem {
                    plugins::rolllog_dreaming::mirror_nexus_add(&state, &mem).await;
                }
            }
            "aria2" => {
                let result = plugins::download(&state, &step.target).await;
                set_step_reference(&mut step, "done", result);
                edit_state(&state, |nexus| store_step(nexus, &mission_id, index, step)).await?;
            }
            "agent" => {
                let agent = target_agent(&step.target, &started.brain_agent);
                set_step_reference(&mut step, "dispatched", Ok(format!("nexus-{mission_id}-{index}")));
                edit_state(&state, |nexus| store_step(nexus, &mission_id, index, step.clone())).await?;
                spawn_agent_step(app.clone(), mission_id.clone(), index, step, agent);
            }
            _ => {
                step.status = "failed".to_string();
                step.error = Some(format!("不支持的步骤类型: {}", step.kind));
                edit_state(&state, |nexus| store_step(nexus, &mission_id, index, step)).await?;
            }
        }
    }
    Ok(emit_update(&app, &state).await)
}

#[tauri::command]
pub async fn nexus_cancel_plan(
    state: State<'_, AppState>,
    message_id: String,
) -> Result<NexusState, String> {
    edit_state(&state, |nexus| {
        if let Some(plan) = &mut draft_message(nexus, &message_id)?.plan {
            plan.status = "cancelled".to_string();
        }
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn nexus_add_memory(
    state: State<'_, AppState>,
    tag: String,
    content: String,
    pinned: Option<bool>,
) -> Result<NexusState, String> {
    let memory = new_memory(tag, content, pinned.unwrap_or(false));
    let snapshot = edit_state(&state, |nexus| {
        nexus.memories.insert(0, memory.clone());
        Ok(())
    })
    .await?;
    plugins::rolllog_dreaming::mirror_nexus_add(&state, &memory).await;
    Ok(snapshot)
}

#[tauri::command]
pub async fn nexus_delete_memory(state: State<'_, AppState>, id: String) -> Result<NexusState, String> {
    let snapshot = edit_state(&state, |nexus| {
        nexus.memories.retain(|memory| memory.id != id);
        Ok(())
    })
    .await?;
    plugins::rolllog_dreaming::mirror_nexus_delete(&state, &id).await;
    Ok(snapshot)
}

#[tauri::command]
pub async fn nexus_toggle_memory_pin(
    state: State<'_, AppState>,
    id: String,
) -> Result<NexusState, String> {
    let mut new_pinned = false;
    let snapshot = edit_state(&state, |nexus| {
        let memory = nexus
            .memories
            .iter_mut()
            .find(|memory| memory.id == id)
            .ok_or_else(|| "找不到 Nexus 记忆".to_string())?;
        memory.pinned = !memory.pinned;
        new_pinned = memory.pinned;
        Ok(())
    })
    .await?;
    plugins::rolllog_dreaming::mirror_nexus_toggle_pin(&state, &id, new_pinned).await;
    Ok(snapshot)
}

#[tauri::command]
pub async fn nexus_upsert_schedule(
    state: State<'_, AppState>,
    id: Option<String>,
    name: String,
    kind: String,
    target: String,
    payload: String,
    interval_minutes: u64,
    enabled: bool,
) -> Result<NexusState, String> {
    let kind = kind.trim().to_ascii_lowercase();
    if kind == "aria2" { plugins::require_downloads(&state).await?; }
    if !matches!(kind.as_str(), "agent" | "aria2") {
        return Err("定时任务类型必须为 agent 或 aria2".to_string());
    }
    let interval_minutes = interval_minutes.max(1);
    edit_state(&state, |nexus| {
        let target = if kind == "agent" {
            target_agent(&target, &nexus.brain_agent)
        } else {
            target.trim().to_string()
        };
        let id = id.filter(|id| !id.trim().is_empty()).unwrap_or_else(nexus_id);
        let existing = nexus.schedules.iter_mut().find(|schedule| schedule.id == id);
        let mut schedule = NexusSchedule {
            id,
            name,
            kind,
            target,
            payload,
            interval_minutes,
            enabled,
            next_run_ms: next_run(now_ms(), interval_minutes),
            ..NexusSchedule::default()
        };
        if let Some(existing) = existing {
            schedule.last_run_ms = existing.last_run_ms;
            schedule.last_status = existing.last_status.take();
            *existing = schedule;
        } else {
            nexus.schedules.insert(0, schedule);
        }
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn nexus_delete_schedule(
    state: State<'_, AppState>,
    id: String,
) -> Result<NexusState, String> {
    edit_state(&state, |nexus| {
        nexus.schedules.retain(|schedule| schedule.id != id);
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn nexus_toggle_schedule(
    state: State<'_, AppState>,
    id: String,
    enabled: bool,
) -> Result<NexusState, String> {
    edit_state(&state, |nexus| {
        let schedule = nexus
            .schedules
            .iter_mut()
            .find(|schedule| schedule.id == id)
            .ok_or_else(|| "找不到 Nexus 定时任务".to_string())?;
        if enabled && !schedule.enabled {
            schedule.next_run_ms = next_run(now_ms(), schedule.interval_minutes);
        }
        schedule.enabled = enabled;
        Ok(())
    })
    .await
}

async fn execute_schedule(
    _app: &AppHandle,
    state: &AppState,
    schedule: &NexusSchedule,
) -> Result<(), String> {
    match schedule.kind.as_str() {
        "agent" => {
            let session_id = format!("sched-{}", schedule.id);
            agent_turn_reply(
                state,
                &schedule.target,
                None,
                Some(&session_id),
                None,
                None,
                false,
                &schedule.payload,
                560,
                None,
            )
            .await?;
        }
        "aria2" => {
            plugins::download(state, &schedule.target).await?;
        }
        _ => return Err(format!("不支持的定时任务类型: {}", schedule.kind)),
    }
    Ok(())
}

async fn run_schedule(
    app: &AppHandle,
    state: &AppState,
    id: &str,
    manual: bool,
) -> Result<NexusState, String> {
    let downloads = plugins::require_downloads(state).await;
    let (_, claimed) = update_state(state, |nexus| {
        let Some(schedule) = nexus.schedules.iter_mut().find(|schedule| schedule.id == id) else {
            return if manual { Err("找不到 Nexus 定时任务".to_string()) } else { Ok(None) };
        };
        if schedule.kind == "aria2" && downloads.is_err() {
            return if manual { downloads.map(|_| None) } else { Ok(None) };
        }
        let now = now_ms();
        if schedule.last_status.as_deref() == Some(SCHEDULE_RUNNING)
            || (!manual && (!schedule.enabled || schedule.next_run_ms > now))
        {
            return Ok(None);
        }
        schedule.last_run_ms = Some(now);
        schedule.next_run_ms = next_run(now, schedule.interval_minutes);
        schedule.last_status = Some(SCHEDULE_RUNNING.to_string());
        Ok(Some(schedule.clone()))
    })
    .await?;
    let Some(claimed) = claimed else {
        return Ok(state.nexus_state.read().await.clone());
    };

    let result = execute_schedule(app, state, &claimed).await;
    edit_state(state, |nexus| {
        if let Some(schedule) = nexus.schedules.iter_mut().find(|schedule| {
            schedule.id == id
                && schedule.last_run_ms == claimed.last_run_ms
                && schedule.last_status.as_deref() == Some(SCHEDULE_RUNNING)
        }) {
            schedule.last_status = Some(match result {
                Ok(()) => "执行成功".to_string(),
                Err(err) => format!("执行失败: {err}"),
            });
        }
        Ok(())
    })
    .await?;
    Ok(emit_update(app, state).await)
}

#[tauri::command]
pub async fn nexus_run_schedule_now(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<NexusState, String> {
    run_schedule(&app, &state, &id, true).await
}

pub fn spawn_nexus_scheduler_loop(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(30)).await;
            let state = app.state::<AppState>();
            let now = now_ms();
            let downloads = plugins::require_downloads(&state).await.is_ok();
            let due: Vec<_> = state
                .nexus_state
                .read()
                .await
                .schedules
                .iter()
                .filter(|schedule| {
                    schedule.enabled
                        && (schedule.kind != "aria2" || downloads)
                        && schedule.next_run_ms <= now
                        && schedule.last_status.as_deref() != Some(SCHEDULE_RUNNING)
                })
                .map(|schedule| schedule.id.clone())
                .collect();
            for id in due {
                let app = app.clone();
                tokio::spawn(async move {
                    let state = app.state::<AppState>();
                    if let Err(err) = run_schedule(&app, &state, &id, false).await {
                        eprintln!("运行 Nexus 定时任务 {id} 失败: {err}");
                    }
                });
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_real_native_sessions_are_resumed() {
        for agent in ["claude", "omp", "codex", "dsh"] {
            for id in ["swarm-a-claude", "nexus-3", "sched-2", "hub-start", ""] {
                assert_eq!(resume_session(agent, Some(id)), None);
            }
            assert_eq!(resume_session(agent, Some("session-1")), Some("session-1"));
        }
        assert_eq!(resume_session("pi", Some("swarm-a-pi")), Some("swarm-a-pi"));
    }

    #[test]
    fn extracts_nexus_plan_block_and_cleans_markdown() {
        let markdown = r#"先下载数据。

```nexus-plan
{"summary":"下载数据","status":"dispatched","steps":[{"title":"下载", "kind":" ARIA2 ", "target":"https://example.com/file","enabled":false,"status":"done","id":"injected","ref_id":"injected"}]}
```

完成后查看结果。"#;
        let (visible, plan) = extract_nexus_plan(markdown);
        assert_eq!(visible, "先下载数据。\n\n完成后查看结果。");
        let plan = plan.unwrap();
        assert_eq!(plan.summary, "下载数据");
        assert_eq!(plan.status, "draft");
        let step = &plan.steps[0];
        assert!(step.id.starts_with("nexus-"));
        assert!(step.enabled);
        assert_eq!(step.kind, "aria2");
        assert_eq!(step.status, "pending");
        assert!(step.ref_id.is_none());

        let generic = "回复\n\n```json\n{\"steps\": []}\n```";
        assert!(extract_nexus_plan(generic).1.is_some());
        let preferred = format!("{generic}\n\n{markdown}");
        let (visible, plan) = extract_nexus_plan(&preferred);
        assert!(visible.starts_with(generic));
        assert_eq!(plan.unwrap().summary, "下载数据");
    }

    #[test]
    fn returns_none_for_plain_chat_reply() {
        let plain = "   你好，有什么需要安排？\n\n";
        assert_eq!(extract_nexus_plan(plain).0, "你好，有什么需要安排？");
        assert!(extract_nexus_plan(plain).1.is_none());
        for invalid in [
            "```json\n{\"steps\": 5}\n```",
            "```nexus-plan\ninvalid JSON\n```",
            "```nexus-plan\n{\"steps\": []}",
        ] {
            let (visible, plan) = extract_nexus_plan(invalid);
            assert_eq!(visible, invalid);
            assert!(plan.is_none());
        }
    }

    #[test]
    fn builds_prompt_with_memories_and_live_context() {
        let mut memories = vec![NexusMemory {
            tag: "偏好".to_string(),
            content: "按模块汇报".to_string(),
            pinned: true,
            ..NexusMemory::default()
        }];
        for i in 0..11 {
            memories.push(NexusMemory {
                tag: "研究".to_string(),
                content: format!("编号<{i}>"),
                created_at_ms: i,
                ..NexusMemory::default()
            });
        }
        let state = NexusState {
            chief_name: "星桥".to_string(),
            memories,
            ..NexusState::default()
        };
        let docs = OrchestratorDocs {
            soul_md: format!("{}{}", "先".repeat(2000), "超过上限"),
            agents_md: "负责后端".to_string(),
            user_md: "使用工作区".to_string(),
            ..OrchestratorDocs::default()
        };
        let prompt = build_nexus_brain_prompt("请安排实验", &state, &docs, "aria2 速度 3 MB/s");
        assert!(prompt.contains("你是 星桥"));
        assert!(prompt.contains("SOUL.md\n先"));
        assert!(!prompt.contains("超过上限"));
        assert!(prompt.contains("AGENTS.md\n负责后端"));
        assert!(prompt.contains("USER.md\n使用工作区"));
        assert!(prompt.contains("[偏好] 按模块汇报"));
        assert!(prompt.contains("[研究] 编号<10>"));
        assert!(!prompt.contains("编号<0>"));
        assert!(prompt.contains("aria2 速度 3 MB/s"));
        assert!(prompt.contains("确认派发"));
        assert!(prompt.contains("list_projects"));
        assert!(prompt.contains("只读权限"));
        assert!(prompt.ends_with("请安排实验"));
    }

    #[test]
    fn parses_step_cwd_and_keeps_legacy_message_compat() {
        let md = r#"方案如下：
```nexus-plan
{"summary":"修复测试","steps":[{"title":"运行检查","kind":"agent","target":"codex","cwd":"d:\\code\\panel","payload":"修复编译警告"}]}
```"#;
        let (_, plan) = extract_nexus_plan(md);
        let plan = plan.unwrap();
        assert_eq!(plan.steps[0].cwd.as_deref(), Some(r"d:\code\panel"));

        let legacy: NexusMessage = serde_json::from_str(
            r#"{"id":"m1","role":"nexus","content":"hello","timestamp_ms":1}"#,
        )
        .unwrap();
        assert!(legacy.tool_traces.is_empty());
    }

    #[test]
    fn parses_swarm_mentions_and_all() {
        let members = [
            ("desktop-codex", "后端"),
            ("google-agy", "Antigravity"),
            ("pi", "Pi"),
            ("custom:omp", "Oh My Pi"),
            ("pipeline", "Build"),
        ]
        .map(|(agent_type, display_name)| SwarmMember {
            agent_type: agent_type.to_string(),
            display_name: display_name.to_string(),
            ..SwarmMember::default()
        });
        assert_eq!(
            parse_swarm_mentions(
                "@oMp，@AGY @后端；@pi @Codex: @custom:OMP @unknown",
                &members
            ),
            ["custom:omp", "google-agy", "desktop-codex", "pi"]
        );
        assert_eq!(
            parse_swarm_mentions("@Oh My Pi @all @全体", &members),
            [
                "custom:omp",
                "desktop-codex",
                "google-agy",
                "pi",
                "pipeline"
            ]
        );
        assert_eq!(
            parse_swarm_mentions("@全体", &members),
            [
                "desktop-codex",
                "google-agy",
                "pi",
                "custom:omp",
                "pipeline"
            ]
        );
        assert_eq!(
            parse_swarm_mentions("@Codex:检查 @custom:OMP:跟进", &members),
            ["desktop-codex", "custom:omp"]
        );
        assert!(parse_swarm_mentions("@unknown @Oh My Piano", &members).is_empty());
    }

    #[test]
    fn seed_and_roundtrip_orchestrator_docs() {
        let docs_dir =
            std::env::temp_dir().join(format!("orchestrator-{}-{}", std::process::id(), nexus_id()));
        let mut state = NexusState {
            memories: vec![
                new_memory("普通".to_string(), "日志条目".to_string(), false),
                new_memory("偏好".to_string(), "置顶条目".to_string(), true),
            ],
            ..NexusState::default()
        };
        let seeded = ensure_orchestrator_docs_seeded(&docs_dir, &state).unwrap();
        assert_eq!(seeded.docs_dir, docs_dir.to_string_lossy());
        assert!(seeded.soul_md.contains("结论先行"));
        assert!(seeded.agents_md.contains("Codex"));
        assert!(seeded.user_md.contains("常用环境"));
        assert!(seeded
            .memory_md
            .contains("## 置顶记忆\n\n- [偏好] 置顶条目\n"));
        assert!(seeded
            .memory_md
            .contains("## 记忆日志\n\n- [普通] 日志条目\n"));

        fs::write(docs_dir.join("SOUL.md"), "自定义人格\n").unwrap();
        fs::write(docs_dir.join("AGENTS.md"), "自定义成员\n").unwrap();
        fs::write(docs_dir.join("USER.md"), "自定义偏好\n").unwrap();
        fs::write(docs_dir.join("MEMORY.md"), "手动补充\n").unwrap();
        let edited = ensure_orchestrator_docs_seeded(&docs_dir, &state).unwrap();
        assert_eq!(edited.soul_md, "自定义人格\n");
        assert_eq!(edited.agents_md, "自定义成员\n");
        assert_eq!(edited.user_md, "自定义偏好\n");
        assert_eq!(edited.memory_md, "手动补充\n");

        state.memories.remove(0);
        state.memories[0].pinned = false;
        sync_memory_md(&docs_dir, &state.memories).unwrap();
        let updated = ensure_orchestrator_docs_seeded(&docs_dir, &state).unwrap();
        assert_eq!(updated.soul_md, edited.soul_md);
        assert!(updated
            .memory_md
            .contains("## 记忆日志\n\n- [偏好] 置顶条目\n"));
        assert!(!updated.memory_md.contains("日志条目"));

        for doc in ["SOUL.md", "AGENTS.md", "USER.md", "MEMORY.md"] {
            fs::remove_file(docs_dir.join(doc)).unwrap();
        }
        fs::remove_dir(docs_dir).unwrap();
    }

    #[test]
    fn swarm_prompt_isolates_chief_soul_and_memory_and_includes_models() {
        let room = SwarmRoom {
            id: "r1".to_string(),
            title: "联调群".to_string(),
            project_dir: "D:\\code\\panel".to_string(),
            members: vec![SwarmMember {
                agent_type: "codex".to_string(),
                display_name: "Codex".to_string(),
                role: "后端".to_string(),
                model: Some("gpt-6.2-sol".to_string()),
                reasoning_effort: None,
                agent_session_id: None,
                status: "waiting".to_string(),
            }],
            ..SwarmRoom::default()
        };
        let trigger = SwarmMessage {
            sender_name: "用户".to_string(),
            content: "@codex 检查接口".to_string(),
            ..SwarmMessage::default()
        };
        let prompt = super::swarm_prompt(&room, &trigger, "Codex", "后端", "Herdr 在线", true);
        assert!(prompt.contains("gpt-6.2-sol"));
        assert!(prompt.contains("D:\\code\\panel"));
        assert!(!prompt.contains("SOUL.md"));
        assert!(!prompt.contains("MEMORY.md"));
    }

    #[test]
    fn swarm_supports_claude_dsh_and_custom_plugin_agents() {
        assert_eq!(agent_name("claude"), "claude");
        assert_eq!(agent_name("claude-code"), "claude");
        assert_eq!(agent_name("cc"), "claude");
        assert_eq!(agent_name("dsh"), "dsh");

        let claude = new_swarm_member("claude-code", None, None).unwrap();
        assert_eq!(claude.agent_type, "claude");
        assert_eq!(claude.display_name, "Claude Code");

        let dsh = new_swarm_member("dsh", None, None).unwrap();
        assert_eq!(dsh.agent_type, "dsh");
        assert_eq!(dsh.display_name, "DSH");

        let custom = new_swarm_member("custom:mybot", None, None).unwrap();
        assert_eq!(custom.agent_type, "custom:mybot");

        let members = [claude, dsh, custom];
        assert_eq!(
            parse_swarm_mentions("@cc 审查一下，@dsh 分析原因，@mybot 跑回归", &members),
            ["claude", "dsh", "custom:mybot"]
        );

        let room = SwarmRoom {
            id: "r2".to_string(),
            title: "插件联调群".to_string(),
            project_dir: "E:\\Agent_output\\Projects\\Astrism".to_string(),
            members: members.to_vec(),
            ..SwarmRoom::default()
        };
        let trigger = SwarmMessage {
            sender_name: "用户".to_string(),
            content: "@claude 看下架构".to_string(),
            ..SwarmMessage::default()
        };
        let prompt = super::swarm_prompt(&room, &trigger, "Claude Code", "架构", "在线", false);
        assert!(prompt.contains("`@claude`"));
        assert!(prompt.contains("`@dsh`"));
        assert!(prompt.contains("`@mybot`"));
    }
}
