//! Opt-in, local Agent lifecycle hooks. No prompt, tool arguments or credentials.
use crate::{commands::herdr::AgentChatSession, models::now_ms};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, VecDeque},
    io::Read,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, Mutex},
    time::{Duration, Instant, UNIX_EPOCH},
};
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::{io::AsyncReadExt, sync::mpsc};

const MAX_STDOUT_BYTES: usize = 16 * 1024;
const MAX_CONFIG_HASH_BYTES: usize = 256 * 1024;
const HOOK_TIMEOUT: Duration = Duration::from_secs(10);
const WATCH_INTERVAL: Duration = Duration::from_secs(2);
const MAIN_SOURCE_NAME: &str = "agent-hooks.json";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Rule {
    pub enabled: bool,
    pub program: String,
    #[serde(default)]
    pub args: Vec<String>,
    /// Optional regex matcher tested against the event target.
    /// Empty or `None` matches all occurrences of the event.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matcher: Option<String>,
}

/// Per-event list of hook rules.
/// Accepts both legacy single-object JSON and array JSON via `deserialize_rules_bytes`.
pub type Rules = BTreeMap<String, Vec<Rule>>;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HookDecision {
    pub blocked: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl HookDecision {
    pub fn allow() -> Self {
        Self {
            blocked: false,
            reason: None,
        }
    }

    pub fn block(reason: impl Into<String>) -> Self {
        let trimmed = reason.into().trim().to_string();
        Self {
            blocked: true,
            reason: (!trimmed.is_empty()).then_some(trimmed),
        }
    }

    pub fn into_result(self, event: &str, target: &str) -> Result<(), String> {
        if !self.blocked {
            return Ok(());
        }
        let detail = self
            .reason
            .unwrap_or_else(|| "被自定义 Hook 阻止".to_string());
        if target.is_empty() {
            Err(format!("Hook ({event}) 已阻止：{detail}"))
        } else {
            Err(format!("Hook ({event} / {target}) 已阻止：{detail}"))
        }
    }
}

pub const EVENTS: [&str; 5] = [
    "SessionStart",
    "TurnStart",
    "ToolCall",
    "TurnEnd",
    "SessionEnd",
];

#[derive(Deserialize)]
#[serde(untagged)]
enum RuleOrList {
    Many(Vec<Rule>),
    One(Rule),
}

pub fn deserialize_rules_value(value: Value) -> Result<Rules, String> {
    let raw: BTreeMap<String, RuleOrList> =
        serde_json::from_value(value).map_err(|e| format!("Hook 配置格式无效：{e}"))?;
    let mut rules = Rules::new();
    for (event, entry) in raw {
        let list = match entry {
            RuleOrList::Many(items) => items,
            RuleOrList::One(item) => vec![item],
        };
        rules.insert(event, list);
    }
    Ok(rules)
}

pub fn deserialize_rules_bytes(bytes: &[u8]) -> Result<Rules, String> {
    let value: Value =
        serde_json::from_slice(bytes).map_err(|e| format!("无法解析 Hook JSON：{e}"))?;
    deserialize_rules_value(value)
}

/// Returns the target string matched by `Rule::matcher`:
/// - `ToolCall`: `tool` if non-empty, otherwise `agent`.
/// - `TurnEnd`: `result` if non-empty, otherwise `agent`.
/// - All other events (`SessionStart`, `TurnStart`, `SessionEnd`): `tool` if non-empty,
///   otherwise `agent` if non-empty, otherwise `event`.
pub fn match_target<'a>(event: &'a str, agent: &'a str, tool: &'a str, result: &'a str) -> &'a str {
    match event {
        "ToolCall" => {
            if !tool.is_empty() {
                tool
            } else {
                agent
            }
        }
        "TurnEnd" => {
            if !result.is_empty() {
                result
            } else {
                agent
            }
        }
        _ => {
            if !tool.is_empty() {
                tool
            } else if !agent.is_empty() {
                agent
            } else {
                event
            }
        }
    }
}

fn rule_matches(rule: &Rule, target: &str) -> bool {
    if !rule.enabled {
        return false;
    }
    let Some(pattern) = rule.matcher.as_deref().map(str::trim).filter(|s| !s.is_empty()) else {
        return true;
    };
    Regex::new(pattern)
        .map(|re| re.is_match(target))
        .unwrap_or(false)
}

pub fn validate(rules: &Rules) -> Result<(), String> {
    for (event, list) in rules {
        if !EVENTS.contains(&event.as_str()) {
            return Err(format!("未知 Hook 事件：{event}"));
        }
        for (idx, rule) in list.iter().enumerate() {
            let label = format!("{event}[{idx}]");
            if let Some(pattern) = rule
                .matcher
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                Regex::new(pattern)
                    .map_err(|e| format!("{label} 的 matcher 正则无效：{e}"))?;
            }
            if rule.enabled {
                let path = Path::new(&rule.program);
                if !path.is_absolute() || !path.is_file() {
                    return Err(format!("{label} 需要可执行程序的完整路径"));
                }
                #[cfg(windows)]
                if !path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
                {
                    return Err(format!("{label} 请选择 .exe 程序，脚本请使用解释器执行"));
                }
            }
        }
    }
    Ok(())
}

pub fn hooks_dir_for(config_path: &Path) -> PathBuf {
    config_path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("agent-hooks.d")
}

fn sorted_dir_json_files(hooks_dir: &Path) -> Result<Vec<(String, PathBuf)>, String> {
    if !hooks_dir.exists() {
        return Ok(Vec::new());
    }
    if !hooks_dir.is_dir() {
        return Err(format!("{} 不是目录", hooks_dir.display()));
    }
    let mut files = Vec::new();
    let entries =
        std::fs::read_dir(hooks_dir).map_err(|e| format!("无法读取 Hooks 目录：{e}"))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("读取 Hooks 目录项失败：{e}"))?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let is_json = path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("json"));
        if !is_json {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        files.push((name, path));
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(files)
}

fn hash_file_into(hasher: &mut Sha256, path: &Path) {
    match std::fs::metadata(path) {
        Ok(meta) => {
            hasher.update([1u8]);
            hasher.update(meta.len().to_le_bytes());
            let mtime_nanos = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            hasher.update(mtime_nanos.to_le_bytes());
            if let Ok(file) = std::fs::File::open(path) {
                let mut buf = Vec::new();
                if file
                    .take(MAX_CONFIG_HASH_BYTES as u64)
                    .read_to_end(&mut buf)
                    .is_ok()
                {
                    hasher.update((buf.len() as u64).to_le_bytes());
                    hasher.update(&buf);
                }
            }
        }
        Err(_) => {
            hasher.update([0u8]);
        }
    }
}

fn compute_fingerprint(main_path: &Path, hooks_dir: &Path) -> Vec<u8> {
    let mut hasher = Sha256::new();
    hasher.update(b"main:");
    hash_file_into(&mut hasher, main_path);
    hasher.update(b"dir:");
    match sorted_dir_json_files(hooks_dir) {
        Ok(files) => {
            hasher.update((files.len() as u64).to_le_bytes());
            for (name, path) in files {
                hasher.update(name.as_bytes());
                hasher.update([0u8]);
                hash_file_into(&mut hasher, &path);
            }
        }
        Err(err) => {
            hasher.update(b"err:");
            hasher.update(err.as_bytes());
        }
    }
    hasher.finalize().to_vec()
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct RuleEntry {
    rule: Rule,
    source: String,
}

struct Job {
    entry: RuleEntry,
    target: String,
    payload: Value,
}

struct ExecOutcome {
    status: String,
    decision: HookDecision,
}

#[derive(Default)]
struct Registry {
    /// Editable rules from `agent-hooks.json`.
    file_rules: Rules,
    /// Read-only rules loaded from `agent-hooks.d/*.json`.
    dir_rules: Rules,
    /// Merged effective rules (`file_rules` followed by sorted `dir_rules`).
    rules: Rules,
    /// Merged rules retaining source filenames for diagnostics.
    entries: BTreeMap<String, Vec<RuleEntry>>,
    /// Sorted list of loaded `*.json` filenames from `agent-hooks.d/`.
    dir_files: Vec<String>,
    recent: VecDeque<Value>,
    dropped: u64,
    error: Option<String>,
    reload_error: Option<String>,
    fingerprint: Option<Vec<u8>>,
}

impl Registry {
    fn record(&mut self, job: &Job, outcome: &ExecOutcome) {
        let event = job.payload["event"].as_str().unwrap_or_default();
        self.recent.push_front(json!({
            "event": event,
            "target": job.target,
            "time": now_ms(),
            "status": outcome.status,
            "blocked": outcome.decision.blocked,
            "reason": outcome.decision.reason,
            "matcher": job.entry.rule.matcher,
            "source": job.entry.source,
        }));
        self.recent.truncate(20);
    }
}

pub struct Hooks {
    path: PathBuf,
    hooks_dir: PathBuf,
    registry: Arc<Mutex<Registry>>,
    tx: mpsc::Sender<Job>,
}

fn build_payload(event: &str, sid: &str, agent: &str, cwd: &str, tool: &str, result: &str) -> Value {
    // STRICT PRIVACY RED LINE: Never include user prompt or tool arguments here.
    json!({
        "event": event,
        "session_id": sid,
        "agent": agent,
        "cwd": cwd,
        "tool": tool,
        "result": result,
        "timestamp_ms": now_ms(),
    })
}

fn parse_decision_json(raw: &str) -> Option<HookDecision> {
    let val: Value = serde_json::from_str(raw).ok()?;
    let obj = val.as_object()?;
    if obj.get("block").and_then(Value::as_bool) == Some(true) {
        let reason = obj
            .get("reason")
            .and_then(Value::as_str)
            .unwrap_or("");
        Some(HookDecision::block(reason))
    } else {
        Some(HookDecision::allow())
    }
}

pub fn parse_decision(stdout: &[u8]) -> HookDecision {
    let text = String::from_utf8_lossy(stdout);
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return HookDecision::allow();
    }
    if let Some(decision) = parse_decision_json(trimmed) {
        return decision;
    }
    if let Some(last_line) = trimmed.lines().rev().map(str::trim).find(|l| !l.is_empty()) {
        if last_line.starts_with('{') && last_line.ends_with('}') {
            if let Some(decision) = parse_decision_json(last_line) {
                return decision;
            }
        }
    }
    HookDecision::allow()
}

fn build_command_env(
    program: &str,
    args: &[String],
    payload: &Value,
) -> std::process::Command {
    let mut cmd = std::process::Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    // Never interpolate event data into CLI args or run inside the agent's checkout.
    cmd.args(args)
        .env("ASTRISM_HOOK_EVENT", payload.to_string())
        .env_remove("ASTRISM_MCP_TOKEN")
        .env_remove("ASTRISM_MCP_URL")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    if let Some(parent) = Path::new(program).parent() {
        cmd.current_dir(parent);
    }
    cmd
}

async fn read_bounded_stdout<R: tokio::io::AsyncRead + Unpin>(mut reader: R) -> Vec<u8> {
    let mut captured = Vec::with_capacity(MAX_STDOUT_BYTES.min(1024));
    let mut chunk = [0u8; 2048];
    loop {
        match reader.read(&mut chunk).await {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                let remaining = MAX_STDOUT_BYTES.saturating_sub(captured.len());
                if remaining > 0 {
                    let take = n.min(remaining);
                    captured.extend_from_slice(&chunk[..take]);
                }
                // Keep draining past the cap so the child never stalls on a full pipe.
            }
        }
    }
    captured
}

fn read_bounded_stdout_sync<R: Read>(mut reader: R) -> Vec<u8> {
    let mut captured = Vec::with_capacity(MAX_STDOUT_BYTES.min(1024));
    let mut chunk = [0u8; 2048];
    loop {
        match reader.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                let remaining = MAX_STDOUT_BYTES.saturating_sub(captured.len());
                if remaining > 0 {
                    let take = n.min(remaining);
                    captured.extend_from_slice(&chunk[..take]);
                }
            }
        }
    }
    captured
}

fn outcome_from_result(
    status: std::process::ExitStatus,
    stdout: &[u8],
) -> ExecOutcome {
    let decision = parse_decision(stdout);
    let label = if decision.blocked {
        "已阻止".into()
    } else if status.success() {
        "成功".into()
    } else {
        format!("退出码 {}", status.code().unwrap_or(-1))
    };
    ExecOutcome {
        status: label,
        decision,
    }
}

async fn execute_async(job: &Job) -> ExecOutcome {
    let mut cmd = tokio::process::Command::new(&job.entry.rule.program);
    #[cfg(windows)]
    cmd.creation_flags(0x08000000);
    // Never interpolate event data into a command or run in the agent's checkout.
    cmd.args(&job.entry.rule.args)
        .env("ASTRISM_HOOK_EVENT", job.payload.to_string())
        .env_remove("ASTRISM_MCP_TOKEN")
        .env_remove("ASTRISM_MCP_URL")
        .kill_on_drop(true)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    if let Some(parent) = Path::new(&job.entry.rule.program).parent() {
        cmd.current_dir(parent);
    }

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(_) => {
            return ExecOutcome {
                status: "启动失败".into(),
                decision: HookDecision::allow(),
            }
        }
    };
    let stdout = child.stdout.take();
    let run = async {
        let reader_fut = async move {
            match stdout {
                Some(out) => read_bounded_stdout(out).await,
                None => Vec::new(),
            }
        };
        let (wait_res, out_bytes) = tokio::join!(child.wait(), reader_fut);
        (wait_res, out_bytes)
    };
    match tokio::time::timeout(HOOK_TIMEOUT, run).await {
        Ok((Ok(status), out_bytes)) => outcome_from_result(status, &out_bytes),
        Ok((Err(_), _)) => ExecOutcome {
            status: "启动失败".into(),
            decision: HookDecision::allow(),
        },
        Err(_) => {
            let _ = child.kill().await;
            let _ = child.wait().await;
            ExecOutcome {
                status: "超时".into(),
                decision: HookDecision::allow(),
            }
        }
    }
}

fn execute_blocking(job: &Job) -> ExecOutcome {
    let mut cmd = build_command_env(&job.entry.rule.program, &job.entry.rule.args, &job.payload);
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(_) => {
            return ExecOutcome {
                status: "启动失败".into(),
                decision: HookDecision::allow(),
            }
        }
    };
    let stdout_handle = child.stdout.take().map(|out| {
        std::thread::spawn(move || read_bounded_stdout_sync(out))
    });
    let deadline = Instant::now() + HOOK_TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Ok(st),
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    break Err(true);
                }
                std::thread::sleep(Duration::from_millis(15));
            }
            Err(_) => break Err(false),
        }
    };
    let out_bytes = stdout_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();
    match status {
        Ok(st) => outcome_from_result(st, &out_bytes),
        Err(true) => ExecOutcome {
            status: "超时".into(),
            decision: HookDecision::allow(),
        },
        Err(false) => ExecOutcome {
            status: "启动失败".into(),
            decision: HookDecision::allow(),
        },
    }
}

fn merge_entries(
    file_rules: &Rules,
    dir_parsed: &[(String, Rules)],
) -> (Rules, Rules, BTreeMap<String, Vec<RuleEntry>>) {
    let mut dir_rules = Rules::new();
    let mut merged_rules = Rules::new();
    let mut entries: BTreeMap<String, Vec<RuleEntry>> = BTreeMap::new();

    for (event, list) in file_rules {
        for rule in list {
            merged_rules
                .entry(event.clone())
                .or_default()
                .push(rule.clone());
            entries.entry(event.clone()).or_default().push(RuleEntry {
                rule: rule.clone(),
                source: MAIN_SOURCE_NAME.to_string(),
            });
        }
    }
    for (filename, rules) in dir_parsed {
        for (event, list) in rules {
            for rule in list {
                dir_rules
                    .entry(event.clone())
                    .or_default()
                    .push(rule.clone());
                merged_rules
                    .entry(event.clone())
                    .or_default()
                    .push(rule.clone());
                entries.entry(event.clone()).or_default().push(RuleEntry {
                    rule: rule.clone(),
                    source: filename.clone(),
                });
            }
        }
    }
    (dir_rules, merged_rules, entries)
}

fn reload_registry(main_path: &Path, hooks_dir: &Path, reg: &mut Registry, force: bool) {
    let fp = compute_fingerprint(main_path, hooks_dir);
    if !force && reg.fingerprint.as_deref() == Some(fp.as_slice()) {
        return;
    }

    let mut file_rules = Rules::new();
    let mut main_error = None;
    if main_path.exists() {
        match std::fs::read(main_path) {
            Ok(bytes) => match deserialize_rules_bytes(&bytes) {
                Ok(parsed) => {
                    main_error = validate(&parsed).err();
                    file_rules = parsed;
                }
                Err(err) => main_error = Some(err),
            },
            Err(err) => main_error = Some(format!("无法读取本地 Hook 配置：{err}")),
        }
    }

    let mut dir_parsed: Vec<(String, Rules)> = Vec::new();
    let mut dir_files: Vec<String> = Vec::new();
    let mut reload_errors: Vec<String> = Vec::new();
    match sorted_dir_json_files(hooks_dir) {
        Ok(files) => {
            for (name, path) in files {
                match std::fs::read(&path) {
                    Ok(bytes) => match deserialize_rules_bytes(&bytes) {
                        Ok(parsed) => match validate(&parsed) {
                            Ok(()) => {
                                dir_files.push(name.clone());
                                dir_parsed.push((name, parsed));
                            }
                            Err(err) => reload_errors.push(format!("{name}: {err}")),
                        },
                        Err(err) => reload_errors.push(format!("{name}: {err}")),
                    },
                    Err(err) => reload_errors.push(format!("{name}: 读取失败：{err}")),
                }
            }
        }
        Err(err) => reload_errors.push(err),
    }

    let (dir_rules, merged_rules, entries) = merge_entries(&file_rules, &dir_parsed);
    reg.file_rules = file_rules;
    reg.dir_rules = dir_rules;
    reg.rules = merged_rules;
    reg.entries = entries;
    reg.dir_files = dir_files;
    reg.error = main_error;
    reg.reload_error = (!reload_errors.is_empty()).then(|| reload_errors.join("；"));
    reg.fingerprint = Some(fp);
}

impl Hooks {
    pub fn new(path: PathBuf) -> Self {
        let hooks_dir = hooks_dir_for(&path);
        let mut data = Registry::default();
        reload_registry(&path, &hooks_dir, &mut data, true);
        let registry = Arc::new(Mutex::new(data));
        let (tx, mut rx) = mpsc::channel::<Job>(64);

        if tokio::runtime::Handle::try_current().is_ok() {
            let shared = registry.clone();
            let main_path = path.clone();
            let dir_path = hooks_dir.clone();
            tauri::async_runtime::spawn(async move {
                while let Some(job) = rx.recv().await {
                    let event = job.payload["event"].as_str().unwrap_or_default();
                    let still_present = {
                        let mut reg = shared.lock().unwrap();
                        reload_registry(&main_path, &dir_path, &mut reg, false);
                        reg.entries
                            .get(event)
                            .is_some_and(|list| list.contains(&job.entry))
                    };
                    if !still_present {
                        continue;
                    }
                    let outcome = execute_async(&job).await;
                    let mut reg = shared.lock().unwrap();
                    reg.record(&job, &outcome);
                }
            });

            // Lightweight background directory hot-reload watcher. Stops once Hooks is dropped.
            let weak = Arc::downgrade(&registry);
            let watch_main = path.clone();
            let watch_dir = hooks_dir.clone();
            tauri::async_runtime::spawn(async move {
                let mut ticker = tokio::time::interval(WATCH_INTERVAL);
                ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                loop {
                    ticker.tick().await;
                    let Some(shared) = weak.upgrade() else {
                        break;
                    };
                    if let Ok(mut reg) = shared.lock() {
                        reload_registry(&watch_main, &watch_dir, &mut reg, false);
                    };
                }
            });
        }

        Self {
            path,
            hooks_dir,
            registry,
            tx,
        }
    }

    pub fn refresh_if_changed(&self) {
        let mut reg = self.registry.lock().unwrap();
        reload_registry(&self.path, &self.hooks_dir, &mut reg, false);
    }

    fn collect_jobs(
        &self,
        event: &str,
        sid: &str,
        agent: &str,
        cwd: &str,
        tool: &str,
        result: &str,
    ) -> (String, Vec<Job>) {
        let target = match_target(event, agent, tool, result).to_string();
        let mut reg = self.registry.lock().unwrap();
        reload_registry(&self.path, &self.hooks_dir, &mut reg, false);
        if reg.error.is_some() && reg.dir_rules.is_empty() {
            return (target, Vec::new());
        }
        let Some(entries) = reg.entries.get(event) else {
            return (target, Vec::new());
        };
        let mut jobs = Vec::new();
        for entry in entries {
            // If main file has a validation/parse error, skip main-file rules but allow valid dir rules.
            if reg.error.is_some() && entry.source == MAIN_SOURCE_NAME {
                continue;
            }
            if rule_matches(&entry.rule, &target) {
                jobs.push(Job {
                    entry: entry.clone(),
                    target: target.clone(),
                    payload: build_payload(event, sid, agent, cwd, tool, result),
                });
            }
        }
        (target, jobs)
    }

    fn fire(&self, event: &str, sid: &str, agent: &str, cwd: &str, tool: &str, result: &str) {
        let (_, jobs) = self.collect_jobs(event, sid, agent, cwd, tool, result);
        if jobs.is_empty() {
            return;
        }
        let mut reg = self.registry.lock().unwrap();
        for job in jobs {
            if self.tx.try_send(job).is_err() {
                reg.dropped += 1;
            }
        }
    }

    pub async fn eval_event_async(
        &self,
        event: &str,
        sid: &str,
        agent: &str,
        cwd: &str,
        tool: &str,
        result: &str,
    ) -> Result<(), String> {
        let (target, jobs) = self.collect_jobs(event, sid, agent, cwd, tool, result);
        for job in jobs {
            let outcome = execute_async(&job).await;
            let decision = outcome.decision.clone();
            {
                let mut reg = self.registry.lock().unwrap();
                reg.record(&job, &outcome);
            }
            if decision.blocked {
                return decision.into_result(event, &target);
            }
        }
        Ok(())
    }

    pub fn eval_event_blocking(
        &self,
        event: &str,
        sid: &str,
        agent: &str,
        cwd: &str,
        tool: &str,
        result: &str,
    ) -> Result<(), String> {
        let (target, jobs) = self.collect_jobs(event, sid, agent, cwd, tool, result);
        for job in jobs {
            let outcome = execute_blocking(&job);
            let decision = outcome.decision.clone();
            {
                let mut reg = self.registry.lock().unwrap();
                reg.record(&job, &outcome);
            }
            if decision.blocked {
                return decision.into_result(event, &target);
            }
        }
        Ok(())
    }
}

#[tauri::command]
pub fn hub_agent_hooks(hooks: State<'_, Hooks>, rules: Option<Value>) -> Result<Value, String> {
    let mut reg = hooks.registry.lock().unwrap();
    if let Some(raw_rules) = rules {
        let parsed = deserialize_rules_value(raw_rules)?;
        validate(&parsed)?;
        let bytes = serde_json::to_vec_pretty(&parsed).map_err(|e| e.to_string())?;
        crate::commands::write_atomic(&hooks.path, &bytes).map_err(|e| e.to_string())?;
        reload_registry(&hooks.path, &hooks.hooks_dir, &mut reg, true);
    } else {
        reload_registry(&hooks.path, &hooks.hooks_dir, &mut reg, false);
    }
    Ok(json!({
        "rules": reg.file_rules,
        "dir_rules": reg.dir_rules,
        "effective_rules": reg.rules,
        "hooks_dir": hooks.hooks_dir.to_string_lossy(),
        "dir_files": reg.dir_files,
        "recent": reg.recent,
        "dropped": reg.dropped,
        "error": reg.error,
        "reload_error": reg.reload_error,
    }))
}

pub fn session_event(app: &AppHandle, s: &AgentChatSession, created: bool) {
    let ev = if created {
        "SessionStart"
    } else {
        "SessionEnd"
    };
    app.state::<Hooks>()
        .fire(ev, &s.id, &s.agent, &s.cwd, "", "");
    crate::plugins::lumen::on_lifecycle_hook(app, ev, &s.id, &s.agent, &s.cwd, "", "");
}

fn is_file_edit_tool(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return false;
    }
    matches!(
        lower.as_str(),
        "edit"
            | "write"
            | "multiedit"
            | "multi_edit"
            | "file_edit"
            | "file_write"
            | "notebookedit"
            | "writefile"
            | "editfile"
            | "patch"
            | "edit_file"
            | "write_file"
            | "apply_patch"
            | "str_replace"
            | "str_replace_editor"
            | "create_file"
            | "replace_file_content"
            | "multi_replace_file_content"
            | "write_to_file"
            | "patch_file"
            | "insert_text"
            | "delete_file"
    ) || lower.contains("apply_edits")
        || lower.contains("edit_file")
        || lower.contains("write_file")
        || lower.contains("apply_patch")
}

fn extract_arg_str(args: &Value, keys: &[&str]) -> Option<String> {
    let obj = args.as_object()?;
    for key in keys {
        if let Some(val) = obj.get(*key).and_then(Value::as_str) {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

fn extract_arg_u64(args: &Value, keys: &[&str]) -> Option<u64> {
    let obj = args.as_object()?;
    for key in keys {
        if let Some(val) = obj.get(*key) {
            if let Some(n) = val.as_u64().filter(|n| *n >= 1) {
                return Some(n);
            }
            if let Some(s) = val.as_str() {
                if let Ok(n) = s.trim().parse::<u64>() {
                    if n >= 1 {
                        return Some(n);
                    }
                }
            }
        }
    }
    None
}

fn resolve_edit_path(raw: &str, cwd: &str) -> String {
    let p = Path::new(raw);
    if p.is_absolute() || p.has_root() || cwd.trim().is_empty() {
        return raw.to_string();
    }
    Path::new(cwd.trim()).join(p).to_string_lossy().into_owned()
}

fn extract_edit_intent(
    name: &str,
    args: &Value,
    cwd: &str,
) -> Option<(String, Option<u64>, Option<u64>, String)> {
    if !is_file_edit_tool(name) {
        return None;
    }
    let raw_path = extract_arg_str(
        args,
        &[
            "path",
            "file_path",
            "filePath",
            "Path",
            "TargetFile",
            "target_file",
            "notebook_path",
            "move_path",
            "movePath",
            "file",
            "filename",
        ],
    )
    .or_else(|| {
        args.get("files")
            .and_then(Value::as_array)
            .and_then(|arr| arr.first())
            .and_then(|item| {
                item.as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .or_else(|| extract_arg_str(item, &["path", "file_path", "filePath"]))
            })
    })
    .or_else(|| {
        args.get("edits")
            .and_then(Value::as_array)
            .and_then(|arr| arr.first())
            .and_then(|item| extract_arg_str(item, &["path", "file_path", "filePath"]))
    })?;
    let path = resolve_edit_path(&raw_path, cwd);
    let line_start = extract_arg_u64(
        args,
        &["line_start", "start_line", "StartLine", "line", "lineStart"],
    );
    let line_end = extract_arg_u64(args, &["line_end", "end_line", "EndLine", "lineEnd"]);
    let basename = raw_path.rsplit(['/', '\\']).next().unwrap_or(&raw_path);
    let reason = extract_arg_str(
        args,
        &[
            "reason",
            "description",
            "Description",
            "toolSummary",
            "summary",
            "instruction",
            "Instruction",
        ],
    )
    .unwrap_or_else(|| format!("通过 {name} 修改 {basename}"));
    Some((path, line_start, line_end, reason))
}

fn edit_intents(name: &str, args: &Value, cwd: &str) -> Vec<(String, Option<u64>, Option<u64>, String)> {
    let mut intents = Vec::new();
    let mut collect = |value:&Value| {
        if let Some(intent) = extract_edit_intent(name, value, cwd) {
            if !intents.iter().any(|(path, ..): &(String, Option<u64>, Option<u64>, String)| path.eq_ignore_ascii_case(&intent.0)) {
                intents.push(intent);
            }
        }
    };
    for item in ["files","edits"].iter().filter_map(|k| args.get(*k)?.as_array()).flatten().take(256) {
        if let Some(path) = item.as_str().or_else(|| item["move_path"].as_str()).or_else(||item["movePath"].as_str()) {
            collect(&json!({"path":path}));
        } else { collect(item); }
    }
    if intents.is_empty() {
        return extract_edit_intent(name, args, cwd).into_iter().collect();
    }
    intents
}

fn run_builtin_tool_hooks(app: &AppHandle, session: &AgentChatSession, name: &str, args: &Value) {
    let intents = edit_intents(name, args, &session.cwd);
    let trail_disabled = app
        .try_state::<crate::models::AppState>()
        .and_then(|st| {
            st.config
                .try_read()
                .ok()
                .map(|c| c.plugins.is_plugin_disabled("trail"))
        })
        .unwrap_or(false);
    if !trail_disabled {
        for (path, line_start, line_end, reason) in &intents {
            let _ = app.emit(
                "iris-edit-intent",
                json!({
                    "path": path,
                    "line_start": line_start,
                    "line_end": line_end,
                    "reason": reason,
                    "agent": session.agent,
                    "session_id": session.id,
                    "cwd": session.cwd,
                    "source": "tool_stream",
                    "tool": name,
                    "at_ms": now_ms(),
                }),
            );
        }
    }
    let edited_path = intents.first()
        .map(|(p, ..)| p.as_str())
        .unwrap_or("");
    crate::plugins::lumen::on_lifecycle_hook(
        app,
        "ToolCall",
        &session.id,
        &session.agent,
        &session.cwd,
        name,
        edited_path,
    );
}

/// Async blocking-capable `ToolCall` hook:
/// 1. Evaluates opt-in external hooks synchronously (never leaking prompt or tool args).
///    Returns `Err(reason)` if a hook returns `{"block": true, "reason": "..."}`.
/// 2. Runs the Trail live-edit hook (emits `"iris-edit-intent"`).
/// 3. Triggers the built-in Lumen lifecycle hook (marks arch cache dirty + records trail).
pub async fn tool_with_args_checked(
    app: &AppHandle,
    session: &AgentChatSession,
    name: &str,
    args: &Value,
) -> Result<(), String> {
    // Native clients may also report a Bridge invocation. The server emits it once.
    if name.starts_with("mcp__astrism__") || crate::mcp_bridge::TOOL_NAMES.contains(&name) {
        return Ok(());
    }
    app.state::<Hooks>()
        .eval_event_async("ToolCall", &session.id, &session.agent, &session.cwd, name, "")
        .await?;
    run_builtin_tool_hooks(app, session, name, args);
    Ok(())
}

/// Sync blocking-capable `ToolCall` hook for non-async callers (e.g., `approvals::Turn::log`).
pub fn tool_with_args_checked_sync(
    app: &AppHandle,
    session: &AgentChatSession,
    name: &str,
    args: &Value,
) -> Result<(), String> {
    if name.starts_with("mcp__astrism__") || crate::mcp_bridge::TOOL_NAMES.contains(&name) {
        return Ok(());
    }
    app.state::<Hooks>().eval_event_blocking(
        "ToolCall",
        &session.id,
        &session.agent,
        &session.cwd,
        name,
        "",
    )?;
    run_builtin_tool_hooks(app, session, name, args);
    Ok(())
}

/// Fire built-in Iris/Lumen hooks when finalized tool args arrive on `"update"`.
pub fn tool_builtin_only(app: &AppHandle, session: &AgentChatSession, name: &str, args: &Value) {
    if name.starts_with("mcp__astrism__") || crate::mcp_bridge::TOOL_NAMES.contains(&name) {
        return;
    }
    run_builtin_tool_hooks(app, session, name, args);
}

#[allow(dead_code)]
pub fn tool_checked(app: &AppHandle, session: &AgentChatSession, name: &str) -> Result<(), String> {
    tool_with_args_checked_sync(app, session, name, &Value::Null)
}

/// Unified internal `ToolCall` hook (fire-and-forget variant).
#[allow(dead_code)]
pub fn tool_with_args(app: &AppHandle, session: &AgentChatSession, name: &str, args: &Value) {
    // Native clients may also report a Bridge invocation. The server emits it once.
    if name.starts_with("mcp__astrism__") || crate::mcp_bridge::TOOL_NAMES.contains(&name) {
        return;
    }
    app.state::<Hooks>().fire(
        "ToolCall",
        &session.id,
        &session.agent,
        &session.cwd,
        name,
        "",
    );
    run_builtin_tool_hooks(app, session, name, args);
}

#[allow(dead_code)]
pub fn tool(app: &AppHandle, session: &AgentChatSession, name: &str) {
    tool_with_args(app, session, name, &Value::Null);
}

static LAST_INJECTED_CONTEXT_HASH: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashMap<String, u64>>,
> = std::sync::LazyLock::new(|| std::sync::Mutex::new(std::collections::HashMap::new()));

fn fnv1a_64(text: &str) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in text.as_bytes() {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

/// Advice sent to the working agent at the actual context compaction point.
pub(crate) const LUMEN_COMPACTION_HOOK: &str = "Lumen 压缩 Hook：正在进行上下文压缩。使用 lumen_update_state 保存有价值的变化。项目级 scope=project 的 summary 是跨会话滚动压缩上下文：项目目的、已实现功能与实现入口、架构/API、重要决策约定及已确认缺口。结合完整已有项目摘要更新，保留无变化内容（必要时用 lumen_get_state 读取）。不是近期操作列表；没有实质项目变化就省略 summary。会话级 scope=session 保存本次任务现状、原始目标、要求、下一步及阻塞；重要修改与验证记录在 trail_entry。完成后继续当前任务。";

pub(crate) const LUMEN_NORMAL_COMPACTION_HOOK: &str = "Lumen 压缩 Hook：压缩后早期对话将不可直接见到，请用 lumen_update_state 保留接续所需信息。项目级 scope=project 的 summary 是整个项目跨会话累计的压缩上下文：项目目的、已实现功能与实现方式/入口、架构/API、关键决策和用户约定、已确认缺口。以前一份完整项目摘要为基础滚动合并（若看不到可用 lumen_get_state 读取），只改发生实质变化的部分，保留其他模块与约定；没有变化则省略 summary。不要把近期命令、提交、文件操作或会话进度写成项目总体摘要。旧摘要若只有 Git 状态或近期流水账，以已掌握的真实项目内容建立摘要，不猜测未了解模块。会话级 scope=session 保存本次任务现状、原始目标、验收条件、未完成事项和具体下一步；轨迹记录重要尝试、失败原因、修改位置和实际验证。逐项对照原需求，实际满足才更新同一需求 ID 为 done，未验证或部分完成仍为 active，暂停则 paused。随后继续当前任务。";

pub(crate) fn lumen_write_hook(cfg: &crate::plugins::PluginConfig, available: bool) -> bool {
    available && !cfg.is_plugin_disabled("lumen") && matches!(cfg.lumen().fill_mode.as_str(), "agent" | "both")
}

/// Build the static, session-invariant system prompt (Iris UI + MCP tools).
/// Kept free of per-turn dynamic data so provider prompt caches stay warm.
pub fn build_static_system_prompt(
    cfg: &crate::plugins::PluginConfig,
    has_mcp: bool,
) -> Option<String> {
    if !cfg.is_plugin_disabled("iris") {
        // The Iris prompt already lists the MCP tools.
        Some(crate::mcp_bridge::iris_ui_system_prompt(has_mcp).to_string())
    } else if has_mcp {
        Some(crate::mcp_bridge::astrism_mcp_tools_system_prompt().to_string())
    } else {
        None
    }
}

/// Deduplicate dynamic turn context (`Lumen + Mirage`) per session.
/// On resumed turns, if the rendered context is byte-identical to what was
/// already injected in an earlier turn of the same session, return `None`
/// so conversation history does not accumulate duplicate memory blocks.
pub fn dedup_session_turn_context(
    session_id: &str,
    is_resumed: bool,
    context: Option<String>,
) -> Option<String> {
    let text = context?.trim().to_string();
    if text.is_empty() {
        return None;
    }
    let key = session_id.trim();
    if key.is_empty() {
        return Some(text);
    }
    let hash = fnv1a_64(&text);
    let guard = LAST_INJECTED_CONTEXT_HASH
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if is_resumed && guard.get(key).copied() == Some(hash) {
        return None;
    }
    Some(text)
}

/// Failed or cancelled turns must leave their context available for retry.
pub fn commit_session_turn_context(session_id: &str, context: Option<&str>) {
    let key = session_id.trim();
    let Some(text) = context.map(str::trim).filter(|s| !s.is_empty()) else { return };
    if key.is_empty() {
        return;
    }
    let hash = fnv1a_64(text);
    let mut guard = LAST_INJECTED_CONTEXT_HASH
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if guard.len() >= 512 && !guard.contains_key(key) {
        guard.clear();
    }
    guard.insert(key.to_string(), hash);
}

/// Unified `TurnStart` context injection hook for Iris/MCP and Mirage.
/// Lumen project state is available on demand; Aureole writes at compaction.
/// Returns `(static_system_prompt, dynamic_memory_context)`.
pub fn build_turn_context_hooks(
    _config_path: &Path,
    cfg: &crate::plugins::PluginConfig,
    mirage_state: &crate::plugins::mirage::MirageState,
    agent: &str,
    cwd: &str,
    user_prompt: &str,
    has_mcp: bool,
    initial_index: Option<bool>,
) -> (Option<String>, Option<String>) {
    let system_tools_prompt = build_static_system_prompt(cfg, has_mcp);

    let memory_ctx = if !cfg.is_plugin_disabled("mirage") {
        if let Some(initial) = initial_index.filter(|_| has_mcp) {
            let index = if initial { crate::plugins::mirage::context_index(cfg, mirage_state, agent) } else { String::new() };
            (!index.is_empty()).then_some(index)
        } else {
        let cwd_opt = (!cwd.trim().is_empty()).then_some(cwd);
        crate::plugins::mirage::build_query_aware_prompt(
            cfg,
            mirage_state,
            agent,
            Some(user_prompt),
            cwd_opt,
        )
        .or_else(|| crate::plugins::mirage::render_memory_block(cfg, mirage_state, agent))
        .filter(|s| !s.trim().is_empty())
        }
    } else {
        None
    };

    (system_tools_prompt, memory_ctx)
}

/// Aureole invokes in-process tools directly, so no MCP request will run the
/// bridge hook. Evaluate the same blocking policy with trusted native metadata
/// (and no prompt or arguments), including when a deferred plan is confirmed.
pub(crate) async fn native_tool_checked(app: &AppHandle, sid: &str, cwd: &str, agent: &str, name: &str) -> Result<(), String> {
    app.state::<Hooks>()
        .eval_event_async("ToolCall", sid, agent, cwd, name, "")
        .await
}

pub async fn bridge_tool_checked(app: &AppHandle, sid: &str, name: &str) -> Result<(), String> {
    if crate::mcp_bridge::TOOL_NAMES.contains(&name) {
        app.state::<Hooks>()
            .eval_event_async("ToolCall", sid, "mcp", "", name, "")
            .await?;
    }
    Ok(())
}

#[allow(dead_code)]
pub fn bridge_tool(app: &AppHandle, sid: &str, name: &str) {
    if crate::mcp_bridge::TOOL_NAMES.contains(&name) {
        app.state::<Hooks>()
            .fire("ToolCall", sid, "mcp", "", name, "");
    }
}

pub struct Run<'a> {
    app: &'a AppHandle,
    session: &'a AgentChatSession,
    pub outcome: &'static str,
    pub(crate) trail: Option<crate::plugins::trail::TurnWatch>,
}

impl<'a> Run<'a> {
    pub async fn begin_checked(app: &'a AppHandle, session: &'a AgentChatSession) -> Result<Self, String> {
        app.state::<Hooks>()
            .eval_event_async(
                "TurnStart",
                &session.id,
                &session.agent,
                &session.cwd,
                "",
                "",
            )
            .await?;
        Ok(Self {
            app,
            session,
            outcome: "cancelled",
            trail: crate::plugins::trail::TurnWatch::start(app,session).await,
        })
    }

    #[allow(dead_code)]
    pub fn begin(app: &'a AppHandle, session: &'a AgentChatSession) -> Self {
        app.state::<Hooks>().fire(
            "TurnStart",
            &session.id,
            &session.agent,
            &session.cwd,
            "",
            "",
        );
        Self {
            app,
            session,
            outcome: "cancelled",
            trail: None,
        }
    }
}

impl Drop for Run<'_> {
    fn drop(&mut self) {
        let s = self.session;
        self.app
            .state::<Hooks>()
            .fire("TurnEnd", &s.id, &s.agent, &s.cwd, "", self.outcome);
        crate::plugins::lumen::on_lifecycle_hook(
            self.app,
            "TurnEnd",
            &s.id,
            &s.agent,
            &s.cwd,
            "",
            self.outcome,
        );
    }
}
