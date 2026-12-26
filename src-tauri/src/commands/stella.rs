pub mod galaxia;
pub(crate) mod tools;
mod rooms;
pub use rooms::*;
mod missions;
pub use missions::*;

use crate::plugins;
use super::herdr::agent_turn_session_id_for_room;
use crate::models::{
    now_ms, AppState, NexusMemory, NexusMessage, NexusMission, NexusPlan, NexusSchedule,
    NexusState, NexusStep, NexusToolTrace, OrchestratorDocs, SwarmMember, SwarmMemberSpec,
    SwarmMessage, SwarmRoom,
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
const MAX_BRAIN_TOOL_ROUNDS: usize = 8;
const DEFAULT_SOUL: &str = "# 人格与风格\n\n你是 Stella，用户的个人 AI 搭档兼项目总控。\n- 语气自然、真诚、简练，像靠谱的同事直接沟通，不说官话套话，不堆砌客套。\n- 日常闲聊与问答直接自然作答；查代码/项目/Git/会话时主动调只读工具核实一手事实；只有用户要求动手改代码、跑命令或发起协作时，才给出精简可确认的执行方案。\n";
const DEFAULT_AGENTS: &str = "# 成员分工（Galaxia 星群）\n\n- Claude Code：复杂架构、代码审查与多文件重构。\n- Codex：后端、逻辑与测试。\n- Antigravity：前端、全栈与系统分析。\n- Pi：快速编码与脚本。\n- OMP：轻量定制 Agent。\n- DSH：深度推理与问题诊断。\n\n可用 Dispersion（色散）预览并确认子任务与写入边界后并行委派；群聊中可用 `@agent` 点名协同。\n";
const DEFAULT_USER: &str = "# 用户偏好与常用环境\n\n- 操作偏好：默认用中文，先给结论，再补充必要细节。\n- 常用环境：Stella 主控、Galaxia/Dispersion 协作、Lumen 项目状态、Mirage 长期记忆、Herdr Agent 终端与 aria2 下载。目录及运行状态以实时上下文为准。\n";

static NEXT_ID: AtomicU64 = AtomicU64::new(0);
static PROMPT_LOCKS: LazyLock<Mutex<HashMap<String, Weak<Mutex<()>>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static SWARM_LOCKS: LazyLock<Mutex<HashMap<String, Weak<Mutex<()>>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn nexus_id() -> String {
    let seq = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    format!("nexus-{}-{seq}", now_ms())
}

fn migrate_chief_avatar(state: &mut NexusState) {
    // Older versions persisted the Gemini preset even when never selected.
    if !state.stella_avatar_migrated {
        if state.chief_avatar == "assets/gijinka/agy.png" || state.chief_avatar.is_empty() {
            state.chief_avatar = NexusState::default().chief_avatar;
        }
        state.stella_avatar_migrated = true;
    }
}

pub fn load_persisted_nexus_state(path: &PathBuf) -> NexusState {
    let mut state: NexusState = fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    migrate_chief_avatar(&mut state);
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
        galaxia::interrupt(room);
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
            "swarm" | "group" | "room" => "swarm",
            _ => "agent",
        };
        let cwd = text("cwd").trim().to_string();
        let swarm_members = step
            .get("swarm_members")
            .or_else(|| step.get("members"))
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|item| {
                        if let Some(s) = item.as_str() {
                            let agent_type = s.trim();
                            (!agent_type.is_empty()).then(|| SwarmMemberSpec {
                                agent_type: agent_type.to_string(),
                                ..SwarmMemberSpec::default()
                            })
                        } else if let Some(obj) = item.as_object() {
                            let opt_str = |k: &str| {
                                obj.get(k)
                                    .and_then(Value::as_str)
                                    .map(str::trim)
                                    .filter(|v| !v.is_empty())
                                    .map(str::to_string)
                            };
                            let agent_type = opt_str("agent_type")
                                .or_else(|| opt_str("agent"))
                                .or_else(|| opt_str("type"))?;
                            Some(SwarmMemberSpec {
                                agent_type,
                                display_name: opt_str("display_name").or_else(|| opt_str("name")),
                                role: opt_str("role"),
                                avatar: opt_str("avatar"),
                                model: opt_str("model"),
                                reasoning_effort: opt_str("reasoning_effort"),
                            })
                        } else {
                            None
                        }
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        plan.steps.push(NexusStep {
            id: nexus_id(),
            title: text("title").to_string(),
            kind: kind.to_string(),
            target: text("target").to_string(),
            cwd: (!cwd.is_empty()).then_some(cwd),
            payload: text("payload").to_string(),
            interval_minutes: step.get("interval_minutes").and_then(Value::as_u64),
            swarm_members,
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
    chief_system_prompt_for_stella(state, docs, live_context, memory_override, "", "")
}

fn chief_system_prompt_for_stella(
    state: &NexusState,
    docs: &OrchestratorDocs,
    live_context: &str,
    memory_override: Option<&str>,
    lumen_context: &str,
    agent_roster: &str,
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
    let lumen_section = if lumen_context.trim().is_empty() {
        String::new()
    } else {
        format!("\n\n<lumen_state>\n{}\n</lumen_state>", lumen_context.trim())
    };
    let roster_section = if agent_roster.trim().is_empty() {
        String::new()
    } else {
        format!("\n可用 Agent: {}", agent_roster.trim())
    };
    let memory_section = if memory_text.trim().is_empty() {
        String::new()
    } else {
        format!("\n\n<mirage_memory>\n{}\n</mirage_memory>", memory_text.trim())
    };
    let live_section = if live_context.trim().is_empty() {
        String::new()
    } else {
        format!("\n\n<live_workspace>\n{}\n</live_workspace>", excerpt(live_context.trim(), 1200))
    };

    format!(
        r#"你是 {chief_name}（Stella），用户的个人 AI 搭档与 Astrism 总控。用自然、直接、简洁的中文交流，像熟识的工程伙伴一样对话，不要机械复述规则或使用客服/工单腔。

工作方式：
1. 普通对话与提问：直接自然回答，不需要附带任何 JSON 计划块。
2. 事实核查：涉及项目、目录、代码、Git、会话或面板状态时，直接调用内置只读工具（list_projects、list_directory、read_file、search_files、git_inspect、list_sessions、read_session、query_agent_status、inspect_hub_state）查证后作答，不要靠猜。如果用户询问 Astrism 本身的功能、界面、群聊、连接或架构，先调用 query_astrism_guide 按需查询内置产品指南；当前界面、插件和运行状态另行核实。问 Agent 正在做什么、是否完成、卡住或等待审批时，先用 query_agent_status 按已知项目完整路径/会话 ID 查询；不要把聊天记录、调度状态、旧状态或无记录当作 Agent 当前空闲/已完成，更不要为了问状态额外发指令。仅解释使用方法时不要派代理改代码。
3. 动手执行与协作派发：仅当用户明确要求改代码、跑命令、发起 Galaxia/Dispersion 协作、派发 Agent、下载或建定时任务时，先简述方案并附一个 `nexus-plan` 代码块供用户确认（确认前勿声称已执行）：
```nexus-plan
{{"summary":"简述方案","steps":[{{"title":"步骤标题","kind":"agent|swarm|aria2|schedule|memory","target":"目标Agent/协作总目标/URL/标签","cwd":"项目绝对路径(可选)","payload":"可执行指令或群聊开场消息","interval_minutes":60,"swarm_members":[{{"agent_type":"codex","display_name":"角色名","role":"职责","avatar":"assets/gijinka/codex.png","model":""}}]}}]}}
```

<persona>
{soul}
</persona>

<agents_guide>
{agents}
</agents_guide>

<user_profile>
{user}
</user_profile>{roster_section}{memory_section}{lumen_section}{live_section}"#,
        soul = excerpt(&docs.soul_md, 1400),
        agents = excerpt(&docs.agents_md, 1000),
        user = excerpt(&docs.user_md, 1000),
    )
}

fn build_enabled_agent_roster(cfg: &crate::models::HubConfig) -> String {
    let mut parts = Vec::new();
    for spec in crate::plugins::agents::ALL_SPECS {
        let row = super::herdr::build_managed_agent_row(spec.dispatch_key, spec.display_name, cfg);
        if row["enabled"].as_bool() != Some(true) {
            continue;
        }
        let mark = if row["available"].as_bool() == Some(true) {
            "✓"
        } else {
            "✗"
        };
        parts.push(format!("{}{mark}", spec.agent_key));
    }
    parts.join(" ")
}

/// Build a sliding-window conversation history with an automatic rolling digest
/// of older messages beyond the recent window (modeled after modern agent bots).
fn build_stella_history(messages: &[NexusMessage]) -> Vec<Value> {
    const RECENT_WINDOW_MAX_MSGS: usize = 18;
    const RECENT_WINDOW_MAX_CHARS: usize = 14_000;
    const OLDER_DIGEST_MAX_ITEMS: usize = 16;

    let dialog: Vec<&NexusMessage> = messages
        .iter()
        .filter(|m| matches!(m.role.as_str(), "user" | "nexus"))
        .collect();

    let mut recent: Vec<&NexusMessage> = Vec::new();
    let mut budget = 0usize;
    for msg in dialog.iter().rev() {
        if recent.len() >= RECENT_WINDOW_MAX_MSGS {
            break;
        }
        let len = msg.content.chars().count();
        if !recent.is_empty() && budget + len > RECENT_WINDOW_MAX_CHARS {
            break;
        }
        budget += len;
        recent.push(*msg);
    }
    recent.reverse();

    let older_count = dialog.len().saturating_sub(recent.len());
    let mut out = Vec::with_capacity(recent.len() + 1);
    if older_count > 0 {
        let start = older_count.saturating_sub(OLDER_DIGEST_MAX_ITEMS);
        let mut digest_lines = Vec::new();
        for m in &dialog[start..older_count] {
            let who = if m.role == "user" { "用户" } else { "Stella" };
            let one_line: String = m
                .content
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            if !one_line.is_empty() {
                digest_lines.push(format!("- {who}: {}", excerpt(&one_line, 120)));
            }
        }
        if !digest_lines.is_empty() {
            out.push(json!({
                "role": "system",
                "content": format!(
                    "<earlier_conversation_digest omitted_turns=\"{older_count}\">\n{}\n</earlier_conversation_digest>",
                    digest_lines.join("\n")
                )
            }));
        }
    }

    for msg in recent {
        let role = if msg.role == "user" {
            "user"
        } else {
            "assistant"
        };
        let mut content = msg.content.clone();
        if role == "assistant" && !msg.tool_traces.is_empty() {
            let traces: Vec<String> = msg
                .tool_traces
                .iter()
                .take(4)
                .map(|t| format!("{}({})", t.name, excerpt(&t.summary, 60)))
                .collect();
            if !traces.is_empty() {
                content = format!("[已核查工具: {}]\n{}", traces.join("; "), content);
            }
        }
        out.push(json!({ "role": role, "content": content }));
    }
    out
}

async fn resolve_stella_active_cwd(
    state: &AppState,
    nexus: &NexusState,
    explicit_cwd: Option<&str>,
    live_context: &str,
) -> Option<String> {
    if let Some(dir) = explicit_cwd.map(str::trim).filter(|s| !s.is_empty()) {
        if Path::new(dir).is_dir() {
            return Some(dir.to_string());
        }
    }
    {
        let sessions = state.agent_sessions.read().await;
        if let Some(s) = sessions
            .iter()
            .filter(|s| !s.cwd.trim().is_empty() && Path::new(s.cwd.trim()).is_dir())
            .max_by_key(|s| s.updated_ms)
        {
            return Some(s.cwd.trim().to_string());
        }
    }
    if let Some(room) = nexus
        .swarm_rooms
        .iter()
        .find(|r| !r.project_dir.trim().is_empty() && Path::new(r.project_dir.trim()).is_dir())
    {
        return Some(room.project_dir.trim().to_string());
    }
    for line in live_context.lines() {
        let trimmed = line.trim();
        for prefix in ["cwd:", "cwd：", "project_dir:", "项目目录:", "项目目录："] {
            if let Some(rest) = trimmed.strip_prefix(prefix) {
                let candidate = rest.trim().trim_matches(|c| c == '`' || c == '"');
                if !candidate.is_empty() && Path::new(candidate).is_dir() {
                    return Some(candidate.to_string());
                }
            }
        }
    }
    None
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
    if let Some(spec) = crate::plugins::agents::spec_for(name) {
        return spec.swarm_agent_type.to_string();
    }
    name.to_string()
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
        member_id: Option<String>,
        agent_type: Option<String>,
        sender_name: String,
    },
}

impl PromptEvents {
    async fn is_active(&self) -> bool {
        match self {
            Self::Brain(_) => true,
            Self::Swarm {
                chain, member_id, ..
            } => {
                let state = chain.app.state::<AppState>();
                let nexus = state.nexus_state.read().await;
                chain.is_active(&nexus, member_id.as_deref())
            }
        }
    }

    async fn wait_inactive(&self) {
        loop {
            if !self.is_active().await { return; }
            tokio::time::sleep(Duration::from_secs(1)).await;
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
                member_id,
                agent_type,
                sender_name,
            } => {
                let state = chain.app.state::<AppState>();
                let nexus = state.nexus_state.read().await;
                if chain.is_active(&nexus, member_id.as_deref()) {
                    let _ = chain.app.emit(
                        "swarm-delta",
                        json!({
                            "room_id": chain.room_id,
                            "member_id": member_id.as_deref().unwrap_or("chief"),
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

/// Run one agent turn and surface the reply.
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
    limit: super::herdr::TurnLimit,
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

    if let Some(events) = &events {
        if !events.is_active().await { return Err("Swarm 回复请求已取消".into()); }
    }
    let task = super::herdr::agent_turn(
        state,
        agent,
        cwd,
        resume_session(agent, agent_session_id),
        model,
        thinking,
        ephemeral,
        prompt,
        limit,
        Some(&state.subagent_ext_path),
    );
    let result = if let Some(events) = &events {
        tokio::select! {
            biased;
            _ = events.wait_inactive() => Err("Swarm 回复请求已取消，未自动重试".into()),
            out = task => out,
        }
    } else {
        task.await
    };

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
    cwd: Option<String>,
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
        let history_msgs = build_stella_history(&nexus.messages);
        nexus.messages.push(user.clone());
        Ok(history_msgs)
    })
    .await?;

    let docs = read_orchestrator_docs(&state).await?;
    let live_context = live_context.as_deref().unwrap_or_default();
    let active_cwd = resolve_stella_active_cwd(&state, &snapshot, cwd.as_deref(), live_context).await;
    let (dreaming_override, lumen_context, agent_roster) = {
        let cfg = state.config.read().await;
        let memory_override = if plugins::mirage::is_taking_over_nexus(&cfg.plugins) {
            let dreaming = state.mirage_state.read().await;
            let query_aware = plugins::mirage::build_query_aware_prompt(
                &state.config_path,
                &cfg.plugins,
                "stella",
                Some(message),
                active_cwd.as_deref(),
            );
            Some(
                query_aware
                    .or_else(|| plugins::mirage::render_memory_block(&cfg.plugins, &dreaming, "stella"))
                    .unwrap_or_default(),
            )
        } else {
            None
        };
        let lumen_ctx = if !cfg.plugins.is_plugin_disabled(plugins::lumen::PLUGIN_ID) {
            active_cwd
                .as_deref()
                .map(|dir| plugins::lumen::format_prompt_context(&state.config_path, dir, 1600))
                .unwrap_or_default()
        } else {
            String::new()
        };
        let roster = build_enabled_agent_roster(&cfg);
        (memory_override, lumen_ctx, roster)
    };
    let system_prompt = chief_system_prompt_for_stella(
        &snapshot,
        &docs,
        live_context,
        dreaming_override.as_deref(),
        &lumen_context,
        &agent_roster,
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

#[cfg(test)]
mod tests;
