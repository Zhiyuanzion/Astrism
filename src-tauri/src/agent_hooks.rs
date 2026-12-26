//! Opt-in, local Agent lifecycle notifications. No prompt, tool arguments or credentials.
use crate::{commands::herdr::AgentChatSession, models::now_ms};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, VecDeque},
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, Mutex},
    time::Duration,
};
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::sync::mpsc;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Rule {
    enabled: bool,
    program: String,
    #[serde(default)]
    args: Vec<String>,
}
type Rules = BTreeMap<String, Rule>;
const EVENTS: [&str; 5] = [
    "SessionStart",
    "TurnStart",
    "ToolCall",
    "TurnEnd",
    "SessionEnd",
];
fn validate(rules: &Rules) -> Result<(), String> {
    for (event, rule) in rules {
        if !EVENTS.contains(&event.as_str()) {
            return Err("未知 Hook 事件".into());
        }
        if rule.enabled {
            let path = Path::new(&rule.program);
            if !path.is_absolute() || !path.is_file() {
                return Err(format!("{event} 需要可执行程序的完整路径"));
            }
            #[cfg(windows)]
            if !path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
            {
                return Err(format!("{event} 请选择 .exe 程序，脚本请使用解释器执行"));
            }
        }
    }
    Ok(())
}

struct Job {
    rule: Rule,
    payload: Value,
}
#[derive(Default)]
struct Registry {
    rules: Rules,
    recent: VecDeque<Value>,
    dropped: u64,
    error: Option<String>,
}
pub struct Hooks {
    path: PathBuf,
    registry: Arc<Mutex<Registry>>,
    tx: mpsc::Sender<Job>,
}
async fn execute(job: &Job) -> String {
    let mut cmd = tokio::process::Command::new(&job.rule.program);
    #[cfg(windows)]
    cmd.creation_flags(0x08000000);
    // Never interpolate event data into a command or run in the agent's checkout.
    cmd.args(&job.rule.args)
        .env("ASTRISM_HOOK_EVENT", job.payload.to_string())
        .env_remove("ASTRISM_MCP_TOKEN")
        .env_remove("ASTRISM_MCP_URL")
        .kill_on_drop(true)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(parent) = Path::new(&job.rule.program).parent() {
        cmd.current_dir(parent);
    }
    match tokio::time::timeout(Duration::from_secs(10), cmd.status()).await {
        Ok(Ok(status)) if status.success() => "成功".into(),
        Ok(Ok(status)) => format!("退出码 {}", status.code().unwrap_or(-1)),
        Ok(Err(_)) => "启动失败".into(),
        Err(_) => "超时".into(),
    }
}
impl Hooks {
    pub fn new(path: PathBuf) -> Self {
        let mut data = Registry::default();
        if path.exists() {
            match std::fs::read(&path)
                .ok()
                .and_then(|b| serde_json::from_slice(&b).ok())
            {
                Some(rules) => {
                    data.error = validate(&rules).err();
                    data.rules = rules;
                }
                None => data.error = Some("无法读取本地 Hook 配置".into()),
            }
        }
        let registry = Arc::new(Mutex::new(data));
        let shared = registry.clone();
        let (tx, mut rx) = mpsc::channel::<Job>(64);
        tauri::async_runtime::spawn(async move {
            while let Some(job) = rx.recv().await {
                let event = job.payload["event"].as_str().unwrap_or_default();
                if shared.lock().unwrap().rules.get(event) != Some(&job.rule) {
                    continue;
                }
                let status = execute(&job).await;
                let mut reg = shared.lock().unwrap();
                reg.recent
                    .push_front(json!({"event":event,"time":now_ms(),"status":status}));
                reg.recent.truncate(20);
            }
        });
        Self { path, registry, tx }
    }
    fn fire(&self, event: &str, sid: &str, agent: &str, cwd: &str, tool: &str, result: &str) {
        let mut reg = self.registry.lock().unwrap();
        if reg.error.is_some() {
            return;
        }
        let Some(rule) = reg.rules.get(event).filter(|r| r.enabled).cloned() else {
            return;
        };
        let payload = json!({"event":event,"session_id":sid,"agent":agent,"cwd":cwd,"tool":tool,"result":result,"timestamp_ms":now_ms()});
        if self.tx.try_send(Job { rule, payload }).is_err() {
            reg.dropped += 1
        }
    }
}
#[tauri::command]
pub fn hub_agent_hooks(hooks: State<'_, Hooks>, rules: Option<Rules>) -> Result<Value, String> {
    let mut reg = hooks.registry.lock().unwrap();
    if let Some(rules) = rules {
        validate(&rules)?;
        let bytes = serde_json::to_vec_pretty(&rules).map_err(|e| e.to_string())?;
        crate::commands::write_atomic(&hooks.path, &bytes).map_err(|e| e.to_string())?;
        reg.rules = rules;
        reg.error = None;
    }
    Ok(json!({"rules":reg.rules,"recent":reg.recent,"dropped":reg.dropped,"error":reg.error}))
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
            "file",
            "filename",
        ],
    )?;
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

/// Unified internal `ToolCall` hook:
/// 1. Fires the opt-in external hook (never leaking prompt or tool args).
/// 2. Runs the built-in Iris Live-Edit Hook (emits `"iris-edit-intent"`).
/// 3. Triggers the built-in Lumen lifecycle hook (marks arch cache dirty + records trail).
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
    let iris_disabled = app
        .try_state::<crate::models::AppState>()
        .and_then(|st| {
            st.config
                .try_read()
                .ok()
                .map(|c| c.plugins.is_plugin_disabled("iris"))
        })
        .unwrap_or(false);
    if !iris_disabled {
        if let Some((path, line_start, line_end, reason)) =
            extract_edit_intent(name, args, &session.cwd)
        {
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
    crate::plugins::lumen::on_lifecycle_hook(
        app,
        "ToolCall",
        &session.id,
        &session.agent,
        &session.cwd,
        name,
        "",
    );
}

pub fn tool(app: &AppHandle, session: &AgentChatSession, name: &str) {
    tool_with_args(app, session, name, &Value::Null);
}

/// Unified `TurnStart` context injection hook for Iris, Lumen, and Mirage.
/// Returns `(iris_system_prompt, memory_and_lumen_prompt)`.
pub fn build_turn_context_hooks(
    config_path: &Path,
    cfg: &crate::plugins::PluginConfig,
    mirage_state: &crate::plugins::mirage::MirageState,
    agent: &str,
    cwd: &str,
    user_prompt: &str,
    has_mcp: bool,
) -> (Option<String>, Option<String>) {
    let iris_prompt = (!cfg.is_plugin_disabled("iris"))
        .then(|| crate::mcp_bridge::intelligent_ui_system_prompt(has_mcp).to_string());
    let mcp_tools_prompt =
        has_mcp.then(|| crate::mcp_bridge::astrism_mcp_tools_system_prompt().to_string());
    let system_tools_prompt = match (iris_prompt, mcp_tools_prompt) {
        (Some(iris), Some(mcp)) => Some(format!("{iris}\n\n{mcp}")),
        (Some(iris), None) => Some(iris),
        (None, Some(mcp)) => Some(mcp),
        (None, None) => None,
    };

    let mut context_parts: Vec<String> = Vec::new();
    if !cfg.is_plugin_disabled("lumen") && !cwd.trim().is_empty() {
        let max_chars = cfg.lumen.max_prompt_chars.min(1800);
        let lumen_ctx = crate::plugins::lumen::format_prompt_context(config_path, cwd, max_chars);
        if !lumen_ctx.trim().is_empty() {
            context_parts.push(lumen_ctx);
        }
    }

    if !cfg.is_plugin_disabled("mirage") {
        let cwd_opt = (!cwd.trim().is_empty()).then_some(cwd);
        let memory_ctx = crate::plugins::mirage::build_query_aware_prompt(
            config_path,
            cfg,
            agent,
            Some(user_prompt),
            cwd_opt,
        )
        .or_else(|| crate::plugins::mirage::render_memory_block(cfg, mirage_state, agent));
        if let Some(mem) = memory_ctx.filter(|s| !s.trim().is_empty()) {
            context_parts.push(mem);
        }
    }

    let memory_and_lumen = (!context_parts.is_empty()).then(|| context_parts.join("\n\n"));
    (system_tools_prompt, memory_and_lumen)
}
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
}
impl<'a> Run<'a> {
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

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn runs_only_enabled_events_in_order() {
        let path = std::env::temp_dir().join(format!(
            "astrism-hooks-{}-{}.json",
            std::process::id(),
            now_ms()
        ));
        let hooks = Hooks::new(path);
        #[cfg(windows)]
        let (program, args) = (
            format!(
                r"{}\System32\WindowsPowerShell\v1.0\powershell.exe",
                std::env::var("SystemRoot").unwrap()
            ),
            vec![
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "if (($env:ASTRISM_HOOK_EVENT | ConvertFrom-Json).agent -ne 'fixture') {exit 2}",
            ],
        );
        #[cfg(not(windows))]
        let (program, args) = (
            "/bin/sh".to_string(),
            vec!["-c", "test -n \"$ASTRISM_HOOK_EVENT\""],
        );
        let rule = Rule {
            enabled: true,
            program,
            args: args.into_iter().map(str::to_owned).collect(),
        };
        for key in ["SessionStart", "ToolCall", "SessionEnd"] {
            hooks
                .registry
                .lock()
                .unwrap()
                .rules
                .insert(key.into(), rule.clone());
        }
        validate(&hooks.registry.lock().unwrap().rules).unwrap();
        for event in EVENTS {
            hooks.fire(event, "test", "fixture", "", "", "");
        }
        tokio::time::timeout(Duration::from_secs(23), async {
            while hooks.registry.lock().unwrap().recent.len() < 3 {
                tokio::time::sleep(Duration::from_millis(40)).await
            }
        })
        .await
        .unwrap();
        let reg = hooks.registry.lock().unwrap();
        assert_eq!(reg.recent[0]["event"], "SessionEnd");
        assert_eq!(reg.recent[1]["event"], "ToolCall");
        assert_eq!(reg.recent[2]["event"], "SessionStart");
        assert!(reg.recent.iter().all(|r| r["status"] == "成功"));
    }

    #[test]
    fn build_turn_context_hooks_respects_plugin_flags() {
        let root = std::env::temp_dir().join(format!(
            "astrism-turn-hooks-{}-{}",
            std::process::id(),
            now_ms()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let config_path = root.join("config.json");
        let cwd = root.join("workspace").to_string_lossy().into_owned();

        let mut lumen_state = crate::plugins::lumen::LumenState {
            cwd: cwd.clone(),
            ..Default::default()
        };
        lumen_state.project_status.branch = "feat/stella-galaxia".into();
        lumen_state.user_requirements = vec![crate::plugins::lumen::UserRequirement {
            id: "req-1".into(),
            title: "统一 Hook 管道".into(),
            detail: "Iris + Lumen + Mirage".into(),
            status: "active".into(),
            updated_at_ms: 10,
        }];
        crate::plugins::lumen::save_project_state(&config_path, &lumen_state).unwrap();

        let mirage_state = crate::plugins::mirage::MirageState {
            summary_md: "用户偏好中文短句汇报".into(),
            items: vec![crate::plugins::mirage::MirageMemoryItem {
                id: "mem-1".into(),
                category: "preference".into(),
                content: "统一 Hook 管道上下文".into(),
                temporal_state: "active".into(),
                scope: "global".into(),
                pinned: true,
                confidence: 90,
                created_at_ms: 10,
                updated_at_ms: 10,
                ..Default::default()
            }],
            ..Default::default()
        };
        let mirage_path = crate::plugins::mirage::resolve_mirage_path(&config_path);
        std::fs::write(&mirage_path, serde_json::to_vec(&mirage_state).unwrap()).unwrap();

        let cfg = crate::plugins::PluginConfig::default();
        let (iris, ctx) = build_turn_context_hooks(
            &config_path,
            &cfg,
            &mirage_state,
            "codex",
            &cwd,
            "Hook 管道",
            true,
        );
        let iris_text = iris.as_deref().expect("expected iris + mcp tools prompt");
        assert!(iris_text.contains(crate::mcp_bridge::intelligent_ui_system_prompt(true)));
        assert!(iris_text.contains("lumen_update_state"));
        assert!(iris_text.contains("iris_edit_intent"));
        let ctx_text = ctx.expect("expected lumen + mirage context");
        assert!(ctx_text.contains("feat/stella-galaxia"));
        assert!(ctx_text.contains("统一 Hook 管道"));
        assert!(ctx_text.contains("统一 Hook 管道上下文"));

        let mut no_iris = cfg.clone();
        no_iris.set_plugin_disabled_for_test("iris");
        let (iris, ctx) = build_turn_context_hooks(
            &config_path,
            &no_iris,
            &mirage_state,
            "codex",
            &cwd,
            "Hook 管道",
            true,
        );
        // Even with Iris disabled, MCP tools prompt is still injected when has_mcp is true.
        let mcp_only = iris.as_deref().expect("expected mcp tools prompt");
        assert!(!mcp_only.contains("<ui-card"));
        assert!(mcp_only.contains("galaxia_disperse"));
        let ctx_text = ctx.unwrap();
        assert!(ctx_text.contains("feat/stella-galaxia"));
        assert!(ctx_text.contains("统一 Hook 管道上下文"));

        let mut no_lumen = cfg.clone();
        no_lumen.set_plugin_disabled_for_test("lumen");
        let (iris, ctx) = build_turn_context_hooks(
            &config_path,
            &no_lumen,
            &mirage_state,
            "codex",
            &cwd,
            "Hook 管道",
            false,
        );
        assert_eq!(
            iris.as_deref(),
            Some(crate::mcp_bridge::intelligent_ui_system_prompt(false))
        );
        let ctx_text = ctx.unwrap();
        assert!(!ctx_text.contains("feat/stella-galaxia"));
        assert!(ctx_text.contains("统一 Hook 管道上下文"));

        let mut no_mirage = cfg.clone();
        no_mirage.set_plugin_disabled_for_test("mirage");
        let (iris, ctx) = build_turn_context_hooks(
            &config_path,
            &no_mirage,
            &mirage_state,
            "codex",
            &cwd,
            "Hook 管道",
            false,
        );
        assert!(iris.is_some());
        let ctx_text = ctx.unwrap();
        assert!(ctx_text.contains("feat/stella-galaxia"));
        assert!(!ctx_text.contains("统一 Hook 管道上下文"));

        let mut all_off = cfg;
        all_off.set_plugin_disabled_for_test("iris");
        all_off.set_plugin_disabled_for_test("lumen");
        all_off.set_plugin_disabled_for_test("mirage");
        let (iris, ctx) = build_turn_context_hooks(
            &config_path,
            &all_off,
            &mirage_state,
            "codex",
            &cwd,
            "Hook 管道",
            false,
        );
        assert!(iris.is_none());
        assert!(ctx.is_none());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn extract_edit_intent_resolves_relative_paths_and_ignores_reads() {
        let cwd = if cfg!(windows) {
            r"D:\code\panel"
        } else {
            "/tmp/panel"
        };
        let intent = extract_edit_intent(
            "MultiEdit",
            &json!({
                "file_path": "src-tauri/src/agent_hooks.rs",
                "line_start": 42,
                "line_end": "80",
                "description": "unify hooks"
            }),
            cwd,
        )
        .unwrap();
        assert_eq!(
            PathBuf::from(&intent.0),
            Path::new(cwd).join("src-tauri/src/agent_hooks.rs")
        );
        assert_eq!(intent.1, Some(42));
        assert_eq!(intent.2, Some(80));
        assert_eq!(intent.3, "unify hooks");

        assert!(extract_edit_intent("read_file", &json!({"path": "a.rs"}), cwd).is_none());
    }
}
