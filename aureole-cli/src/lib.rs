//! Aureole terminal session controller. The model/runtime is supplied by the host;
//! sessions, slash commands, history, user questions, permissions and UI live here.
mod env;
use aureole_core::{now_ms, questions as user_input, state as aureole_state, transcript::load};
use aureole_tui as screen;
use screen::{ConfirmDecision, ContextInfo, Message};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    future::Future,
    io::{self, IsTerminal, Write},
    path::{Path, PathBuf},
    pin::Pin,
    sync::{LazyLock, Mutex},
};
use tokio::sync::oneshot;

/// Stable metadata for terminal-owned sessions. Host adapters may convert this
/// to their own session types; the JSON format remains unchanged.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Session {
    pub id: String,
    pub agent: String,
    pub cwd: String,
    pub agent_session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prior_session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transport: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub registry_id: Option<String>,
    pub model: Option<String>,
    pub thinking: Option<String>,
    pub title: String,
    pub created_ms: u64,
    pub updated_ms: u64,
}

#[derive(Debug, Clone, Default)]
pub struct ModelInfo {
    pub id: String,
    pub reasoning_levels: Vec<String>,
}
#[derive(Debug, Clone, Default)]
pub struct PermissionInfo {
    pub resolved: String,
    pub allowed: String,
    pub disallowed: String,
}

/// Runtime-specific turn execution inputs. The CLI persists the ordinary
/// interaction state and the host owns actual model/tool work, tracing and hooks.
pub struct TurnRequest<'a> {
    pub session: &'a Session,
    pub prompt: &'a str,
    pub thinking: Option<&'a str>,
    pub mode: &'a str,
    pub collaboration_mode: &'a str,
    pub goal: &'a str,
    pub hypernova: bool,
}
pub type Interrupt<'a> = Pin<Box<dyn Future<Output = ()> + 'a>>;
pub enum TurnOutcome {
    Completed(String),
    Interrupted,
}

/// Only the host-specific model connection, permissions and turn execution.
/// `run_turn` should select on the supplied interrupt future, terminate its
/// current execution, and finish any hooks/traces before returning Interrupted.
/// Stream output via `write_output`/`tool_result`/`show_plan`, and ask the user
/// through `ask`/`confirm` when the runtime needs an interactive response.
#[allow(async_fn_in_trait)]
pub trait TerminalRuntime: Sized {
    fn default_config() -> Result<PathBuf, String> {
        Ok(config_root()?.join("aureole/config.json"))
    }
    fn open(config_path: PathBuf) -> Result<Self, String>;
    async fn models(&self) -> Result<Vec<ModelInfo>, String>;
    async fn default_model(&self) -> Result<Option<String>, String>;
    async fn permissions(&self, configured: &str) -> PermissionInfo;
    async fn run_turn(
        &self,
        request: TurnRequest<'_>,
        interrupt: Interrupt<'_>,
    ) -> Result<TurnOutcome, String>;
}

static SESSION_GRANTS: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(Mutex::default);

const DEFAULT_SESSION_TITLE: &str = "Aureole terminal";

const HELP: &str = "Aureole terminal\n\
Usage: aureole [--plain] [--model MODEL] [-C PROJECT] [--thinking off|low|medium|high|xhigh|max|ultra|hypernova] [--permission confirm|readonly|acceptEdits|auto|yolo] [--config FILE]\n\
       aureole --resume SESSION_ID [--config FILE]\n\
       aureole --version\n\
       aureole --models [--config FILE]\n\
       aureole --sessions [--config FILE]\n\
       aureole --install-path | --uninstall-path\n\
       aureole --set-env KEY=VALUE | --unset-env KEY\n\n\
Environment defaults: AUREOLE_CONFIG, AUREOLE_MODEL, AUREOLE_THINKING, AUREOLE_PERMISSION.\n\
Shortcuts: / slash commands, Shift+Tab cycle permission mode, ↑/↓ prompt history, Shift+Enter or Ctrl+J newline, Mouse wheel / drag scrollbar / PgUp / PgDn / Ctrl+Home / Ctrl+End scroll, Esc interrupt, Ctrl+L clear, Ctrl+C/Ctrl+D exit.\n\
Commands: /permissions, /mode, /thinking, /hypernova, /title, /goal, /plan, /model, /resume, /new, /env, /clear, /history, /help, /exit.";

#[derive(Default, Debug)]
pub struct Options {
    config: Option<PathBuf>,
    project: Option<PathBuf>,
    model: Option<String>,
    thinking: Option<String>,
    permission: Option<String>,
    resume: Option<String>,
    models: bool,
    sessions: bool,
    install_path: bool,
    uninstall_path: bool,
    set_env: Option<String>,
    unset_env: Option<String>,
    help: bool,
    version: bool,
    plain: bool,
}

impl Options {
    pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Self, String> {
        let mut args = args.into_iter();
        let mut opts = Self::default();
        while let Some(arg) = args.next() {
            let mut value = || {
                args.next()
                    .ok_or_else(|| format!("Missing value for {arg}"))
            };
            match arg.as_str() {
                "--plain" => opts.plain = true,
                "--config" => opts.config = Some(value()?.into()),
                "-C" | "--project" => opts.project = Some(value()?.into()),
                "-m" | "--model" => opts.model = Some(value()?),
                "--thinking" => opts.thinking = Some(value()?),
                "--permission" => opts.permission = Some(permission(&value()?)?),
                "--resume" => opts.resume = Some(value()?),
                "--models" => opts.models = true,
                "--sessions" => opts.sessions = true,
                "--install-path" | "--add-to-path" => opts.install_path = true,
                "--uninstall-path" | "--remove-from-path" => opts.uninstall_path = true,
                "--set-env" => opts.set_env = Some(value()?),
                "--unset-env" => opts.unset_env = Some(value()?),
                "-h" | "--help" => opts.help = true,
                "-V" | "--version" => opts.version = true,
                _ => return Err(format!("Unknown option: {arg}. Use --help.")),
            }
        }
        let exclusive = usize::from(opts.resume.is_some())
            + usize::from(opts.models)
            + usize::from(opts.sessions)
            + usize::from(opts.install_path)
            + usize::from(opts.uninstall_path)
            + usize::from(opts.set_env.is_some())
            + usize::from(opts.unset_env.is_some());
        if exclusive > 1 {
            return Err("Choose only one of --resume, --models, --sessions, --install-path, --uninstall-path, --set-env or --unset-env".into());
        }
        Ok(opts)
    }

    pub fn is_oneshot(&self) -> bool {
        self.help
            || self.version
            || self.models
            || self.sessions
            || self.install_path
            || self.uninstall_path
            || self.set_env.is_some()
            || self.unset_env.is_some()
    }
}

fn permission(raw: &str) -> Result<String, String> {
    match raw {
        "confirm" | "readonly" | "acceptEdits" | "auto" | "yolo" | "inherit" => Ok(raw.to_owned()),
        _ => Err("Permission must be confirm, readonly, acceptEdits, auto, yolo or inherit".into()),
    }
}

pub fn config_root() -> Result<PathBuf, String> {
    let root = if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        std::env::var_os("HOME").map(|p| PathBuf::from(p).join("Library/Application Support"))
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| std::env::var_os("HOME").map(|p| PathBuf::from(p).join(".config")))
    };
    root.ok_or_else(|| "Cannot find configuration directory; use --config FILE".to_owned())
}

/// Untrusted model/tool strings must not execute terminal escape sequences.
fn safe_text(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .collect()
}

pub fn write_output(s: &str) {
    if screen::enabled() {
        screen::send(Message::Output(safe_text(s)));
        return;
    }
    let mut out = io::stdout().lock();
    let _ = out.write_all(safe_text(s).as_bytes());
    let _ = out.flush();
}

pub fn tool_result(name: &str, text: &str, error: bool) {
    // Full intermediate reads can flood the terminal. Errors, plans and
    // command output are useful to the person following the turn.
    let preview = if error || matches!(name, "run_command" | "read_command_output") {
        text.chars().take(4000).collect::<String>()
    } else {
        String::new()
    };
    let status = if error { "failed" } else { "done" };
    write_output(&format!("[{status}] {name}\n"));
    if !preview.is_empty() {
        write_output(&format!(
            "{preview}{}\n",
            if preview.len() < text.len() {
                " …"
            } else {
                ""
            }
        ));
    }
}

pub fn show_plan(plan: &Value) {
    if let Some(steps) = plan["steps"].as_array() {
        write_output("Plan:\n");
        for step in steps {
            write_output(&format!(
                "  [{}] {}\n",
                step["status"].as_str().unwrap_or_default(),
                step["step"]
                    .as_str()
                    .or_else(|| step["title"].as_str())
                    .unwrap_or_default()
            ));
        }
    }
}

// Use one short-lived OS thread per prompt rather than Tokio's blocking
// stdin, which can hold runtime shutdown open on Ctrl+C.
async fn read_line(prompt: &'static str) -> Result<Option<String>, String> {
    if screen::enabled() {
        let (tx, rx) = oneshot::channel();
        screen::send(Message::Prompt(prompt, tx));
        return rx.await.map_err(|_| "Terminal closed".into());
    }
    write_output(prompt);
    let (tx, rx) = oneshot::channel();
    std::thread::spawn(move || {
        let mut line = String::new();
        let result = io::stdin()
            .read_line(&mut line)
            .map(|n| {
                if n == 0 {
                    None
                } else {
                    Some(line.trim_end_matches(['\r', '\n']).to_owned())
                }
            })
            .map_err(|e| e.to_string());
        let _ = tx.send(result);
    });
    rx.await.map_err(|_| "Terminal input closed".to_owned())?
}

fn grant_key_and_label(name: &str, detail: &str) -> (String, String) {
    if name == "run_command" {
        if let Some(first) = detail.lines().next().and_then(|l| l.strip_prefix("$ ")) {
            let token = first.trim().split_whitespace().next().unwrap_or("");
            let prog = token.trim_matches('"');
            if !prog.is_empty() {
                return (format!("run_command:{prog}"), format!("'{prog}'"));
            }
        }
    }
    (name.to_owned(), name.to_owned())
}

fn has_session_grant(key: &str) -> bool {
    SESSION_GRANTS
        .lock()
        .map(|g| g.contains(key))
        .unwrap_or(false)
}

fn add_session_grant(key: String) {
    if let Ok(mut g) = SESSION_GRANTS.lock() {
        g.insert(key);
    }
}

fn clear_session_grants() -> usize {
    SESSION_GRANTS
        .lock()
        .map(|mut g| {
            let n = g.len();
            g.clear();
            n
        })
        .unwrap_or(0)
}

fn session_grants_list() -> Vec<String> {
    let mut items = SESSION_GRANTS
        .lock()
        .map(|g| g.iter().cloned().collect::<Vec<_>>())
        .unwrap_or_default();
    items.sort();
    items
}

fn derive_session_title(prompt: &str) -> String {
    let collapsed: String = prompt.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = collapsed.chars();
    let head: String = chars.by_ref().take(36).collect();
    if chars.next().is_some() {
        format!("{head}…")
    } else if head.is_empty() {
        DEFAULT_SESSION_TITLE.to_owned()
    } else {
        head
    }
}

pub async fn confirm(name: &str, detail: &str) -> Result<bool, String> {
    let (grant_key, grant_label) = grant_key_and_label(name, detail);
    if has_session_grant(&grant_key) {
        write_output(&format!("[allowed] {name} ({grant_label} · session)\n"));
        return Ok(true);
    }
    if screen::enabled() {
        return match screen::confirm_dialog(name.to_owned(), grant_label.clone(), detail.to_owned())
            .await
        {
            ConfirmDecision::AllowOnce => Ok(true),
            ConfirmDecision::AllowSession => {
                add_session_grant(grant_key);
                write_output(&format!("✓ Session permission granted for {grant_label}\n"));
                Ok(true)
            }
            ConfirmDecision::Deny => Ok(false),
        };
    }
    write_output(&format!("\nApproval required: {name}\n{detail}\n"));
    let answer = read_line("Execute? [y=once / a=always in session / N=deny] ").await?;
    match answer
        .as_deref()
        .map(|s| s.trim().to_lowercase())
        .as_deref()
    {
        Some("y" | "yes") => Ok(true),
        Some("a" | "always") => {
            add_session_grant(grant_key);
            write_output(&format!("✓ Session permission granted for {grant_label}\n"));
            Ok(true)
        }
        _ => Ok(false),
    }
}

pub async fn ask(args: &Value) -> Result<String, String> {
    let questions = user_input::parse_questions(args)?;
    let mut answers = HashMap::new();
    for q in &questions {
        write_output(&format!("\n{}\n{}\n", q.header, q.question));
        if let Some(options) = &q.options {
            for (i, o) in options.iter().enumerate() {
                write_output(&format!("  {}. {} {}\n", i + 1, o.label, o.description));
            }
        }
        loop {
            let input = read_line(if q.is_other {
                "Answer (option number or text; /cancel): "
            } else {
                "Select an option (/cancel): "
            })
            .await?;
            let input = input.ok_or("Input closed; question cancelled")?;
            if input.trim() == "/cancel" {
                return Err("User cancelled question".into());
            }
            let answer = input
                .trim()
                .parse::<usize>()
                .ok()
                .and_then(|i| i.checked_sub(1))
                .and_then(|i| q.options.as_ref()?.get(i))
                .map(|o| o.label.clone())
                .unwrap_or_else(|| input.trim().to_owned());
            if answer.is_empty()
                || (!q.is_other
                    && !q
                        .options
                        .as_ref()
                        .is_some_and(|ops| ops.iter().any(|o| o.label == answer)))
            {
                write_output("Please enter a valid answer.\n");
                continue;
            }
            answers.insert(q.id.clone(), vec![answer]);
            break;
        }
    }
    serde_json::to_string(&user_input::validate_answers(&questions, answers)?)
        .map_err(|e| e.to_string())
}

fn session_path(dir: &Path, id: &str) -> Result<PathBuf, String> {
    if !id.starts_with("chat-tui-")
        || id.len() > 128
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err("Invalid terminal session ID (use --sessions)".into());
    }
    Ok(dir.join(format!("{id}.json")))
}

fn save_session(dir: &Path, session: &Session) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    aureole_core::write_atomic(
        &session_path(dir, &session.id)?,
        &serde_json::to_vec(session).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())
}

fn load_session(dir: &Path, id: &str) -> Result<Session, String> {
    let session: Session = serde_json::from_slice(
        &std::fs::read(session_path(dir, id)?).map_err(|e| format!("Cannot read session: {e}"))?,
    )
    .map_err(|e| e.to_string())?;
    if session.id != id || session.agent != "native" {
        return Err("Invalid terminal session metadata".into());
    }
    Ok(session)
}

struct SessionLock(PathBuf);
impl SessionLock {
    fn acquire(dir: &Path, id: &str) -> Result<Self, String> {
        let path = session_path(dir, id)?.with_extension("lock");
        let mut f=std::fs::OpenOptions::new().write(true).create_new(true).open(&path)
            .map_err(|e|format!("Cannot lock session {}: {e}. If a previous process crashed, check it is stopped before removing the lock file.",path.display()))?;
        let _ = writeln!(f, "{}", std::process::id());
        Ok(Self(path))
    }
}
impl Drop for SessionLock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn history(config_path: &Path, session: &Session) -> Result<(), String> {
    for turn in load(config_path, &session.id)? {
        for block in turn.blocks {
            if let Some(text) = block.text {
                write_output(&format!("\n{}: {text}\n", turn.role));
            } else if let Some(tool) = block.tool_name {
                write_output(&format!("[{}] {tool}\n", block.block_type));
            }
        }
    }
    Ok(())
}

fn validate_project(session: &Session) -> Result<(), String> {
    let root = aureole_core::path::validate_safe_path(&session.cwd, false, true)?;
    if root != PathBuf::from(&session.cwd) {
        return Err("The session project has changed; start a new session.".into());
    }
    Ok(())
}

pub fn sessions(dir: &Path) -> Result<Vec<Session>, String> {
    let mut entries = Vec::new();
    if dir.is_dir() {
        for file in std::fs::read_dir(dir).map_err(|e| e.to_string())?.flatten() {
            let path = file.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            if let Some(id) = path.file_stem().and_then(|s| s.to_str()) {
                if let Ok(s) = load_session(dir, id) {
                    entries.push(s);
                }
            }
        }
    }
    entries.sort_by_key(|s| std::cmp::Reverse(s.updated_ms));
    Ok(entries)
}

async fn model_ids(state: &impl TerminalRuntime) -> Result<Vec<String>, String> {
    Ok(state.models().await?.into_iter().map(|m| m.id).collect())
}

async fn resolve_hypernova_effort(
    state: &impl TerminalRuntime,
    model: Option<&str>,
) -> Option<String> {
    let model_id = model?.trim();
    if model_id.is_empty() {
        return None;
    }
    let models = state.models().await.ok()?;
    let entry = models.into_iter().find(|m| m.id == model_id)?;
    let rank = |s: &str| match s.to_ascii_lowercase().as_str() {
        "minimal" => Some(1),
        "low" => Some(2),
        "medium" => Some(3),
        "high" => Some(4),
        "xhigh" => Some(5),
        "max" => Some(6),
        "ultra" => Some(7),
        _ => None,
    };
    entry
        .reasoning_levels
        .into_iter()
        .filter(|s| !matches!(s.to_ascii_lowercase().as_str(), "off" | "none" | ""))
        .max_by_key(|s| rank(s).unwrap_or(0))
}

fn env_nonempty(key: &str) -> Option<String> {
    std::env::var(key)
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
}

fn format_env_status(in_path: bool) -> String {
    let dir = env::current_exe_dir()
        .map(|p| env::clean_display_path(&p))
        .unwrap_or_else(|e| format!("<error: {e}>"));
    let path_line = if in_path {
        format!("  PATH:               ✓ Installed ({dir})")
    } else {
        format!("  PATH:               Not installed ({dir})")
    };
    let read = |k: &str| {
        env::get_user_env(k)
            .ok()
            .flatten()
            .or_else(|| env_nonempty(k))
            .unwrap_or_else(|| "(unset)".into())
    };
    format!(
        "Environment & PATH status:\n{path_line}\n  AUREOLE_CONFIG:     {}\n  AUREOLE_MODEL:      {}\n  AUREOLE_THINKING:   {}\n  AUREOLE_PERMISSION: {}\n\nTip: use `/env set KEY=VALUE` or `/env unset KEY` to persist user variables.\n",
        read("AUREOLE_CONFIG"),
        read("AUREOLE_MODEL"),
        read("AUREOLE_THINKING"),
        read("AUREOLE_PERMISSION"),
    )
}

async fn format_permission_status(
    state: &impl TerminalRuntime,
    mode: &str,
    collaboration_mode: &str,
) -> String {
    let PermissionInfo {
        resolved,
        allowed,
        disallowed,
    } = state.permissions(mode).await;
    let effective = if collaboration_mode == "plan" {
        "readonly".to_owned()
    } else {
        resolved.clone()
    };
    let grants = session_grants_list();
    let grants_line = if grants.is_empty() {
        "(none)".to_owned()
    } else {
        grants.join(", ")
    };
    let mode_desc = match effective.as_str() {
        "readonly" => "Read-only inspection (no file writes or local commands)",
        "confirm" => "Ask before every file edit, local command, and plugin mutation",
        "acceptEdits" => "Auto-approve file edits; ask before local commands and plugin mutations",
        "auto" => "Auto-approve file edits, local commands, and plugin mutations",
        _ => "Ask before edits and commands",
    };
    let plan_note = if collaboration_mode == "plan" {
        format!("\n  Plan override:     active (enforcing readonly over '{resolved}')")
    } else {
        String::new()
    };
    format!(
        "Agent Permission Status:\n  Configured mode:   {mode}\n  Effective mode:    {effective} — {mode_desc}{plan_note}\n  Session grants:    {grants_line}\n  Allowed tools:     {}\n  Disallowed tools:  {}\n\nTip: Press Shift+Tab to cycle mode, `/permissions` to manage, or `/permissions reset` to clear session grants.\n",
        if allowed.is_empty() { "(all enabled)" } else { &allowed },
        if disallowed.is_empty() { "(none)" } else { &disallowed },
    )
}

pub async fn main_loop<R: TerminalRuntime>(opts: Options) -> Result<(), String> {
    if opts.help {
        write_output(&format!("{HELP}\n"));
        return Ok(());
    }
    if opts.install_path {
        write_output(&format!("✓ {}\n", env::install_to_user_path()?));
        return Ok(());
    }
    if opts.uninstall_path {
        write_output(&format!("✓ {}\n", env::uninstall_from_user_path()?));
        return Ok(());
    }
    if let Some(raw) = opts.set_env {
        let (k, v) = env::parse_key_value(&raw)?;
        write_output(&format!("✓ {}\n", env::set_user_env(&k, &v)?));
        return Ok(());
    }
    if let Some(key) = opts.unset_env {
        write_output(&format!("✓ {}\n", env::unset_user_env(&key)?));
        return Ok(());
    }
    let config_path = match opts
        .config
        .or_else(|| env_nonempty("AUREOLE_CONFIG").map(PathBuf::from))
    {
        Some(p) => p,
        None => R::default_config()?,
    };
    let config_path = std::fs::canonicalize(&config_path).map_err(|e| {
        format!(
            "Cannot find config {}: {e}. Set up model access or use --config FILE.",
            config_path.display()
        )
    })?;
    let dir = config_path
        .parent()
        .ok_or("Missing configuration directory")?
        .join("tui_sessions");
    if opts.sessions {
        for s in sessions(&dir)? {
            write_output(&format!(
                "{}  {}  {}\n",
                s.id,
                s.model.unwrap_or_default(),
                s.cwd
            ));
        }
        return Ok(());
    }
    let state = R::open(config_path.clone())?;
    if opts.models {
        for id in model_ids(&state).await? {
            write_output(&format!("{id}\n"));
        }
        return Ok(());
    }
    let resumed = opts.resume.is_some();
    let mut session = if let Some(id) = opts.resume {
        let s = load_session(&dir, &id)?;
        if let Some(p) = opts.project {
            if std::fs::canonicalize(p).map_err(|e| e.to_string())? != PathBuf::from(&s.cwd) {
                return Err("Resumed sessions retain their original project; start a new session for another project.".into());
            }
        }
        s
    } else {
        let project = opts
            .project
            .unwrap_or(std::env::current_dir().map_err(|e| e.to_string())?);
        let project = std::fs::canonicalize(project).map_err(|e| e.to_string())?;
        if !project.is_dir() {
            return Err("Project must be a directory".into());
        }
        let now = now_ms();
        Session {
            id: format!("chat-tui-{now}-{}", std::process::id()),
            agent: "native".into(),
            cwd: project.to_string_lossy().into_owned(),
            agent_session_id: None,
            prior_session_id: None,
            transport: None,
            registry_id: None,
            model: None,
            thinking: None,
            title: "Aureole terminal".into(),
            created_ms: now,
            updated_ms: now,
        }
    };
    validate_project(&session)?;
    if let Some(m) = opts.model.or_else(|| {
        if resumed {
            None
        } else {
            env_nonempty("AUREOLE_MODEL")
        }
    }) {
        session.model = Some(m);
    }
    if session.model.as_deref().is_none_or(|m| m.trim().is_empty()) {
        // Auto-select a model: most recent TUI session -> host default -> first available model.
        let recent = sessions(&dir).ok().and_then(|list| {
            list.into_iter()
                .find_map(|s| s.model.filter(|m| !m.trim().is_empty()))
        });
        let fallback = if let Some(m) = recent {
            Some(m)
        } else {
            let preferred = state
                .default_model()
                .await?
                .filter(|m| !m.trim().is_empty());
            if let Some(model) = preferred {
                Some(model)
            } else {
                model_ids(&state).await.ok().and_then(|mut ids| {
                    if ids.is_empty() {
                        None
                    } else {
                        Some(ids.remove(0))
                    }
                })
            }
        };
        if let Some(m) = fallback {
            session.model = Some(m);
        }
    }
    if let Some(t) = opts.thinking.or_else(|| {
        if resumed {
            None
        } else {
            env_nonempty("AUREOLE_THINKING")
        }
    }) {
        session.thinking = Some(t);
    }
    let env_perm = match env_nonempty("AUREOLE_PERMISSION") {
        Some(raw) => Some(permission(&raw)?),
        None => None,
    };
    let mut mode = opts
        .permission
        .or(env_perm)
        .unwrap_or_else(|| "inherit".into());
    if !screen::enabled() && session.model.as_deref().is_none_or(|m| m.trim().is_empty()) {
        return Err("Select a model with --model MODEL (list available IDs with --models).".into());
    }
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let mut _lock = SessionLock::acquire(&dir, &session.id)?;
    if session.model.is_some() {
        save_session(&dir, &session)?;
    }
    let mut in_path = tokio::task::spawn_blocking(env::is_current_exe_in_user_path)
        .await
        .ok()
        .and_then(Result::ok)
        .unwrap_or(false);
    if matches!(mode.as_str(), "auto" | "yolo") {
        write_output("YOLO: file changes and local commands will execute without confirmation.\n");
    }
    if mode == "acceptEdits" {
        write_output("acceptEdits: file changes do not prompt; local commands and plugin mutations still require approval.\n");
    }
    if screen::enabled() {
        if resumed {
            history(&config_path, &session)?;
            write_output(&format!("Resumed {} · permissions: {mode}\n", session.id));
        }
    } else {
        write_output(&format!("\n✦ AUREOLE | {}\nProject: {}\nSession: {}\nPermissions: {} (inherits runtime configuration when unspecified)\n/help for commands. Ctrl+C interrupts and exits.\n",session.model.as_deref().unwrap_or_default(),session.cwd,session.id,mode));
    }
    loop {
        if screen::enabled() {
            let interaction = aureole_state::read(&config_path, &session.id).unwrap_or_default();
            let resolved = state.permissions(&mode).await.resolved;
            let effective = if interaction.collaboration_mode == "plan" {
                "readonly".to_owned()
            } else {
                resolved.to_owned()
            };
            let display_mode = if mode == "inherit" {
                resolved
            } else {
                mode.clone()
            };
            screen::send(Message::Context(ContextInfo {
                project: session.cwd.clone(),
                title: session.title.clone(),
                model: session.model.clone().unwrap_or_default(),
                thinking: session.thinking.clone().unwrap_or_default(),
                mode: display_mode,
                effective_mode: effective,
                collaboration_mode: interaction.collaboration_mode,
                goal: interaction.goal,
                session_grants: session_grants_list().len(),
            }));
        }
        let line = tokio::select! {
            line=read_line(screen::CHAT)=>line?,
            _=screen::interrupted()=>{write_output("\nExiting.\n");return Ok(());}
        };
        let Some(line) = line else {
            return Ok(());
        };
        let prompt = line.trim();
        if prompt.is_empty() {
            continue;
        }
        if matches!(prompt, "/quit" | "/exit") {
            return Ok(());
        }
        if prompt == "/help" {
            write_output(&format!("{HELP}\n"));
            continue;
        }
        if prompt == "/history" {
            history(&config_path, &session)?;
            continue;
        }
        if prompt == "/clear" && screen::enabled() {
            screen::send(Message::Reset);
            continue;
        }
        if prompt == "/title" {
            write_output(&format!(
                "Title: {}\nUse `/title NEW TITLE` to rename this session.\n",
                session.title
            ));
            continue;
        }
        if let Some(new_title) = prompt.strip_prefix("/title ") {
            let cleaned = new_title.trim();
            if cleaned.is_empty() {
                write_output("Title cannot be empty.\n");
            } else {
                session.title = cleaned.chars().take(60).collect();
                session.updated_ms = now_ms();
                if session.model.is_some() {
                    save_session(&dir, &session)?;
                }
                write_output(&format!("✓ Title updated: {}\n", session.title));
            }
            continue;
        }
        if prompt == "/new" {
            clear_session_grants();
            let now = now_ms();
            let next_id = format!("chat-tui-{now}-{}", std::process::id());
            let next_lock = SessionLock::acquire(&dir, &next_id)?;
            _lock = next_lock;
            session = Session {
                id: next_id,
                agent: "native".into(),
                cwd: session.cwd.clone(),
                agent_session_id: None,
                prior_session_id: None,
                transport: None,
                registry_id: None,
                model: session.model.clone(),
                thinking: session.thinking.clone(),
                title: DEFAULT_SESSION_TITLE.into(),
                created_ms: now,
                updated_ms: now,
            };
            if session.model.is_some() {
                save_session(&dir, &session)?;
            }
            if screen::enabled() {
                screen::send(Message::Reset);
            } else {
                write_output(&format!("Started new session {}\n", session.id));
            }
            continue;
        }
        if prompt == "/__cycle_mode" {
            let effective = if mode == "inherit" {
                state.permissions(&mode).await.resolved
            } else {
                mode.clone()
            };
            mode = match effective.as_str() {
                "confirm" => "acceptEdits",
                "acceptEdits" => "auto",
                "auto" | "yolo" => "readonly",
                _ => "confirm",
            }
            .to_owned();
            let interaction = aureole_state::read(&config_path, &session.id).unwrap_or_default();
            if interaction.collaboration_mode == "plan" && mode != "readonly" {
                write_output(&format!("Permissions: {mode} (plan mode currently enforces readonly; run /plan off to apply)\n"));
            }
            continue;
        }
        if prompt == "/install-path" {
            match tokio::task::spawn_blocking(env::install_to_user_path).await {
                Ok(Ok(msg)) => {
                    in_path = true;
                    write_output(&format!("✓ {msg}\n"));
                }
                Ok(Err(e)) => write_output(&format!("Error: {e}\n")),
                Err(e) => write_output(&format!("Error: {e}\n")),
            }
            continue;
        }
        if prompt == "/uninstall-path" {
            match tokio::task::spawn_blocking(env::uninstall_from_user_path).await {
                Ok(Ok(msg)) => {
                    in_path = false;
                    write_output(&format!("✓ {msg}\n"));
                }
                Ok(Err(e)) => write_output(&format!("Error: {e}\n")),
                Err(e) => write_output(&format!("Error: {e}\n")),
            }
            continue;
        }
        if let Some(rest) = prompt.strip_prefix("/env ") {
            let rest = rest.trim();
            if rest == "status" {
                let st = tokio::task::spawn_blocking(move || format_env_status(in_path))
                    .await
                    .unwrap_or_else(|e| format!("Error: {e}\n"));
                write_output(&st);
            } else if let Some(kv) = rest.strip_prefix("set ") {
                match env::parse_key_value(kv.trim()) {
                    Ok((k, v)) => {
                        match tokio::task::spawn_blocking(move || env::set_user_env(&k, &v)).await {
                            Ok(Ok(msg)) => write_output(&format!("✓ {msg}\n")),
                            Ok(Err(e)) => write_output(&format!("Error: {e}\n")),
                            Err(e) => write_output(&format!("Error: {e}\n")),
                        }
                    }
                    Err(e) => write_output(&format!("Error: {e}\n")),
                }
            } else if let Some(key) = rest.strip_prefix("unset ") {
                let k = key.trim().to_owned();
                match tokio::task::spawn_blocking(move || env::unset_user_env(&k)).await {
                    Ok(Ok(msg)) => write_output(&format!("✓ {msg}\n")),
                    Ok(Err(e)) => write_output(&format!("Error: {e}\n")),
                    Err(e) => write_output(&format!("Error: {e}\n")),
                }
            } else {
                write_output("Usage: /env | /env status | /env set KEY=VALUE | /env unset KEY\n");
            }
            continue;
        }
        if prompt == "/env" {
            if screen::enabled() {
                let exe_dir = env::current_exe_dir()
                    .map(|p| env::clean_display_path(&p))
                    .unwrap_or_default();
                let mut items = Vec::new();
                if in_path {
                    items.push((
                        "uninstall_path".into(),
                        format!("Remove Aureole from user PATH  ({exe_dir})"),
                    ));
                } else {
                    items.push((
                        "install_path".into(),
                        format!("Add Aureole to user PATH  ({exe_dir})"),
                    ));
                }
                if let Some(m) = session.model.as_deref().filter(|s| !s.is_empty()) {
                    items.push(("save_model".into(), format!("Save AUREOLE_MODEL = {m}")));
                }
                if mode != "inherit" {
                    items.push((
                        "save_perm".into(),
                        format!("Save AUREOLE_PERMISSION = {mode}"),
                    ));
                }
                let cfg_disp = env::clean_display_path(&config_path);
                items.push((
                    "save_config".into(),
                    format!("Save AUREOLE_CONFIG = {cfg_disp}"),
                ));
                items.push((
                    "status".into(),
                    "Show current PATH & AUREOLE_* status".into(),
                ));
                if let Some(choice) = screen::choose("Environment & PATH", items).await {
                    match choice.as_str() {
                        "install_path" => {
                            match tokio::task::spawn_blocking(env::install_to_user_path).await {
                                Ok(Ok(msg)) => {
                                    in_path = true;
                                    write_output(&format!("✓ {msg}\n"));
                                }
                                Ok(Err(e)) => write_output(&format!("Error: {e}\n")),
                                Err(e) => write_output(&format!("Error: {e}\n")),
                            }
                        }
                        "uninstall_path" => {
                            match tokio::task::spawn_blocking(env::uninstall_from_user_path).await {
                                Ok(Ok(msg)) => {
                                    in_path = false;
                                    write_output(&format!("✓ {msg}\n"));
                                }
                                Ok(Err(e)) => write_output(&format!("Error: {e}\n")),
                                Err(e) => write_output(&format!("Error: {e}\n")),
                            }
                        }
                        "save_model" => {
                            if let Some(m) = session.model.clone() {
                                match tokio::task::spawn_blocking(move || {
                                    env::set_user_env("AUREOLE_MODEL", &m)
                                })
                                .await
                                {
                                    Ok(Ok(msg)) => write_output(&format!("✓ {msg}\n")),
                                    Ok(Err(e)) => write_output(&format!("Error: {e}\n")),
                                    Err(e) => write_output(&format!("Error: {e}\n")),
                                }
                            }
                        }
                        "save_perm" => {
                            let p = mode.clone();
                            match tokio::task::spawn_blocking(move || {
                                env::set_user_env("AUREOLE_PERMISSION", &p)
                            })
                            .await
                            {
                                Ok(Ok(msg)) => write_output(&format!("✓ {msg}\n")),
                                Ok(Err(e)) => write_output(&format!("Error: {e}\n")),
                                Err(e) => write_output(&format!("Error: {e}\n")),
                            }
                        }
                        "save_config" => {
                            let c = env::clean_display_path(&config_path);
                            match tokio::task::spawn_blocking(move || {
                                env::set_user_env("AUREOLE_CONFIG", &c)
                            })
                            .await
                            {
                                Ok(Ok(msg)) => write_output(&format!("✓ {msg}\n")),
                                Ok(Err(e)) => write_output(&format!("Error: {e}\n")),
                                Err(e) => write_output(&format!("Error: {e}\n")),
                            }
                        }
                        "status" => {
                            let st =
                                tokio::task::spawn_blocking(move || format_env_status(in_path))
                                    .await
                                    .unwrap_or_else(|e| format!("Error: {e}\n"));
                            write_output(&st);
                        }
                        _ => {}
                    }
                }
            } else {
                write_output(&format_env_status(in_path));
            }
            continue;
        }
        if screen::enabled() && matches!(prompt, "/model" | "/models") {
            let models = tokio::select! {
                result=model_ids(&state)=>result,
                _=screen::interrupted()=>return Ok(()),
            };
            match models {
                Ok(ids) => {
                    let items = ids.into_iter().map(|id| (id.clone(), id)).collect();
                    if let Some(model) = screen::choose("Models", items).await {
                        session.model = Some(model);
                        save_session(&dir, &session)?;
                    }
                }
                Err(e) => write_output(&format!(
                    "Error: {e}\nUse /model MODEL_ID to enter a model manually.\n"
                )),
            }
            continue;
        }
        if screen::enabled() && matches!(prompt, "/resume" | "/sessions") {
            let items = sessions(&dir)?
                .into_iter()
                .filter(|s| s.id != session.id)
                .map(|s| {
                    (
                        s.id.clone(),
                        format!(
                            "{}  ·  {}  ·  {}",
                            s.title,
                            s.model.unwrap_or_default(),
                            s.cwd.trim_start_matches(r"\\?\")
                        ),
                    )
                })
                .collect();
            if let Some(id) = screen::choose("Resume session", items).await {
                let open = || {
                    let next_lock = SessionLock::acquire(&dir, &id)?;
                    let next = load_session(&dir, &id)?;
                    validate_project(&next)?;
                    Ok::<_, String>((next_lock, next))
                };
                match open() {
                    Ok((next_lock, next)) => {
                        clear_session_grants();
                        _lock = next_lock;
                        session = next;
                        screen::send(Message::Reset);
                        history(&config_path, &session)?;
                        write_output(&format!("Resumed {} · permissions: {mode}\n", session.id));
                    }
                    Err(e) => write_output(&format!("Error: {e}\n")),
                }
            }
            continue;
        }
        if matches!(
            prompt,
            "/permissions status" | "/perm status" | "/mode status"
        ) || (!screen::enabled()
            && matches!(prompt, "/permissions" | "/perm" | "/mode" | "/permission"))
        {
            let interaction = aureole_state::read(&config_path, &session.id).unwrap_or_default();
            let status =
                format_permission_status(&state, &mode, &interaction.collaboration_mode).await;
            write_output(&status);
            continue;
        }
        if matches!(prompt, "/permissions reset" | "/perm reset" | "/mode reset") {
            let cleared = clear_session_grants();
            write_output(&format!(
                "✓ Cleared {cleared} session-level tool approval(s).\n"
            ));
            continue;
        }
        if screen::enabled() && matches!(prompt, "/mode" | "/permission" | "/permissions" | "/perm")
        {
            let resolved = state.permissions(&mode).await.resolved;
            let mark = |k: &str| if mode == k { "✓ " } else { "  " };
            let mut items = vec![
                (
                    "confirm".into(),
                    format!(
                        "{}confirm      Ask before edits and commands",
                        mark("confirm")
                    ),
                ),
                (
                    "acceptEdits".into(),
                    format!(
                        "{}acceptEdits  Auto-approve file edits; ask before commands",
                        mark("acceptEdits")
                    ),
                ),
                (
                    "auto".into(),
                    format!(
                        "{}auto         Auto-approve edits and local commands",
                        mark("auto")
                    ),
                ),
                (
                    "readonly".into(),
                    format!(
                        "{}readonly     Read-only inspection (no writes or commands)",
                        mark("readonly")
                    ),
                ),
                (
                    "yolo".into(),
                    format!("{}yolo         Unrestricted local execution", mark("yolo")),
                ),
                (
                    "inherit".into(),
                    format!(
                        "{}inherit      Follow runtime settings (now: {resolved})",
                        mark("inherit")
                    ),
                ),
            ];
            let grants_count = session_grants_list().len();
            if grants_count > 0 {
                items.push((
                    "__reset_grants".into(),
                    format!("  reset        Clear {grants_count} session-level tool approval(s)"),
                ));
            }
            if mode != "inherit" {
                items.push((
                    "__save_perm".into(),
                    format!("  save         Persist AUREOLE_PERMISSION={mode} as default"),
                ));
            }
            items.push((
                "__perm_status".into(),
                "  status       Show full permission & tool policy status".into(),
            ));
            if let Some(chosen) = screen::choose("Agent Permissions", items).await {
                match chosen.as_str() {
                    "__reset_grants" => {
                        let cleared = clear_session_grants();
                        write_output(&format!(
                            "✓ Cleared {cleared} session-level tool approval(s).\n"
                        ));
                    }
                    "__save_perm" => {
                        let p = mode.clone();
                        match tokio::task::spawn_blocking(move || {
                            env::set_user_env("AUREOLE_PERMISSION", &p)
                        })
                        .await
                        {
                            Ok(Ok(msg)) => write_output(&format!("✓ {msg}\n")),
                            Ok(Err(e)) => write_output(&format!("Error: {e}\n")),
                            Err(e) => write_output(&format!("Error: {e}\n")),
                        }
                    }
                    "__perm_status" => {
                        let interaction =
                            aureole_state::read(&config_path, &session.id).unwrap_or_default();
                        let status = format_permission_status(
                            &state,
                            &mode,
                            &interaction.collaboration_mode,
                        )
                        .await;
                        write_output(&status);
                    }
                    _ => {
                        mode = chosen;
                        write_output(&format!("✓ Permission mode: {mode}\n"));
                        if matches!(mode.as_str(), "auto" | "yolo") {
                            write_output("YOLO: file changes and local commands will execute without confirmation.\n");
                        }
                    }
                }
            }
            continue;
        }
        if screen::enabled() && prompt == "/thinking" {
            let current = session.thinking.as_deref().unwrap_or("off");
            let mark = |k: &str| {
                if current.eq_ignore_ascii_case(k) {
                    "✓ "
                } else {
                    "  "
                }
            };
            let items = vec![
                (
                    "off".into(),
                    format!("{}○  off        Disable extra reasoning", mark("off")),
                ),
                (
                    "low".into(),
                    format!(
                        "{}☄  low        小行星 · Fast, light reasoning",
                        mark("low")
                    ),
                ),
                (
                    "medium".into(),
                    format!("{}☾  medium     月亮 · Balanced reasoning", mark("medium")),
                ),
                (
                    "high".into(),
                    format!("{}◉  high       地球 · Deep reasoning", mark("high")),
                ),
                (
                    "xhigh".into(),
                    format!("{}☀  xhigh      太阳 · Extra high reasoning", mark("xhigh")),
                ),
                (
                    "max".into(),
                    format!("{}◎  max        银河 · Maximum reasoning", mark("max")),
                ),
                (
                    "ultra".into(),
                    format!("{}✧  ultra      超频 · Ultra reasoning", mark("ultra")),
                ),
                (
                    "hypernova".into(),
                    format!(
                        "{}✴  hypernova  超新星 · Autonomous peak reasoning & deep execution",
                        mark("hypernova")
                    ),
                ),
            ];
            if let Some(chosen) = screen::choose("Thinking & Hypernova", items).await {
                session.thinking = if chosen == "off" {
                    None
                } else {
                    Some(chosen.clone())
                };
                if session.model.is_some() {
                    save_session(&dir, &session)?;
                }
                if chosen == "hypernova" {
                    write_output("✓ ✴ Hypernova enabled: using model peak reasoning + autonomous deep execution.\n");
                }
            }
            continue;
        }
        if matches!(prompt, "/hypernova" | "/hypernova on" | "/hypernova off") {
            let currently_on = session
                .thinking
                .as_deref()
                .is_some_and(|t| t.eq_ignore_ascii_case("hypernova"));
            let enable = match prompt {
                "/hypernova on" => true,
                "/hypernova off" => false,
                _ => !currently_on,
            };
            session.thinking = if enable {
                Some("hypernova".into())
            } else {
                None
            };
            if session.model.is_some() {
                save_session(&dir, &session)?;
            }
            if enable {
                write_output("✓ ✴ Hypernova enabled: using model peak reasoning + autonomous deep execution.\n");
            } else {
                write_output("✓ Hypernova disabled.\n");
            }
            continue;
        }
        if let Some(level) = prompt.strip_prefix("/thinking ") {
            let lv = level.trim();
            session.thinking = if lv.is_empty() || lv.eq_ignore_ascii_case("off") {
                None
            } else {
                Some(lv.to_owned())
            };
            if session.model.is_some() {
                save_session(&dir, &session)?;
            }
            if lv.eq_ignore_ascii_case("hypernova") {
                write_output("✓ ✴ Hypernova enabled: using model peak reasoning + autonomous deep execution.\n");
            }
            continue;
        }
        if let Some(model) = prompt.strip_prefix("/model ") {
            if !model.trim().is_empty() {
                session.model = Some(model.trim().into());
                save_session(&dir, &session)?;
            }
            continue;
        }
        if let Some(raw) = prompt
            .strip_prefix("/permission ")
            .or_else(|| prompt.strip_prefix("/mode "))
            .or_else(|| prompt.strip_prefix("/permissions "))
            .or_else(|| prompt.strip_prefix("/perm "))
        {
            match permission(raw.trim()) {
                Ok(p) => {
                    mode = p;
                    write_output(&format!("✓ Permission mode: {mode}\n"));
                    if matches!(mode.as_str(), "auto" | "yolo") {
                        write_output(
                            "YOLO: local commands and mutations now run without confirmation.\n",
                        );
                    }
                }
                Err(e) => write_output(&format!("{e}\n")),
            }
            continue;
        }
        if prompt == "/goal" || prompt.starts_with("/goal ") {
            let arg = prompt.strip_prefix("/goal").unwrap_or("").trim();
            let interaction = if arg.is_empty() {
                aureole_state::read(&config_path, &session.id)?
            } else {
                aureole_state::set_goal(
                    &config_path,
                    &session.id,
                    if arg == "clear" { "" } else { arg },
                )?
            };
            write_output(&format!(
                "Goal: {}\n",
                if interaction.goal.is_empty() {
                    "(unset)"
                } else {
                    &interaction.goal
                }
            ));
            continue;
        }
        if matches!(prompt, "/plan" | "/plan on" | "/plan off") {
            let current = aureole_state::read(&config_path, &session.id)?;
            let next = if prompt == "/plan off"
                || (prompt == "/plan" && current.collaboration_mode == "plan")
            {
                "default"
            } else {
                "plan"
            };
            aureole_state::set_mode(&config_path, &session.id, next)?;
            write_output(&format!("Collaboration: {next}\n"));
            continue;
        }
        let interaction = aureole_state::read(&config_path, &session.id)?;
        if session.model.as_deref().is_none_or(|m| m.trim().is_empty()) {
            write_output("No model selected. Type /model to choose one.\n");
            continue;
        }
        if session.title == DEFAULT_SESSION_TITLE {
            session.title = derive_session_title(prompt);
            if screen::enabled() {
                let resolved = state.permissions(&mode).await.resolved;
                let effective = if interaction.collaboration_mode == "plan" {
                    "readonly".to_owned()
                } else {
                    resolved.to_owned()
                };
                let display_mode = if mode == "inherit" {
                    resolved
                } else {
                    mode.clone()
                };
                screen::send(Message::Context(ContextInfo {
                    project: session.cwd.clone(),
                    title: session.title.clone(),
                    model: session.model.clone().unwrap_or_default(),
                    thinking: session.thinking.clone().unwrap_or_default(),
                    mode: display_mode,
                    effective_mode: effective,
                    collaboration_mode: interaction.collaboration_mode.clone(),
                    goal: interaction.goal.clone(),
                    session_grants: session_grants_list().len(),
                }));
            }
        }
        let hypernova_active = session
            .thinking
            .as_deref()
            .is_some_and(|t| t.eq_ignore_ascii_case("hypernova"));
        let wire_thinking: Option<String> = if hypernova_active {
            resolve_hypernova_effort(&state, session.model.as_deref()).await
        } else {
            session.thinking.clone()
        };
        write_output("\nAureole > ");
        let result = state
            .run_turn(
                TurnRequest {
                    session: &session,
                    prompt,
                    thinking: wire_thinking.as_deref(),
                    mode: &mode,
                    collaboration_mode: &interaction.collaboration_mode,
                    goal: &interaction.goal,
                    hypernova: hypernova_active,
                },
                Box::pin(screen::interrupted()),
            )
            .await;
        match result {
            Ok(TurnOutcome::Completed(reply)) => {
                if interaction.collaboration_mode == "plan" {
                    if let Some(plan) = aureole_state::extract_proposed_plan(&reply) {
                        aureole_state::propose(&config_path, &session.id, &session.cwd, plan)?;
                    }
                }
                write_output("\n");
            }
            Ok(TurnOutcome::Interrupted) => {
                if screen::enabled() {
                    write_output("\nTurn interrupted. You can continue this session.\n");
                    session.updated_ms = now_ms();
                    save_session(&dir, &session)?;
                    continue;
                }
                write_output("\nTurn interrupted. Resume this session with --resume.\n");
                return Ok(());
            }
            Err(e) => write_output(&format!("\nError: {e}\n")),
        }
        session.updated_ms = now_ms();
        save_session(&dir, &session)?;
    }
}

pub fn run<R: TerminalRuntime>(icon: Option<&'static [u8]>) -> Result<(), String> {
    run_args::<R>(std::env::args().skip(1), icon)
}

pub fn run_args<R: TerminalRuntime>(
    args: impl IntoIterator<Item = String>,
    icon: Option<&'static [u8]>,
) -> Result<(), String> {
    let opts = Options::parse(args)?;
    if opts.version {
        println!("Aureole Core {}", aureole_core::VERSION);
        return Ok(());
    }
    let fullscreen = cfg!(feature = "terminal-ui")
        && !(opts.is_oneshot() || opts.plain)
        && io::stdin().is_terminal()
        && io::stdout().is_terminal();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    if fullscreen {
        runtime.block_on(screen::run(main_loop::<R>(opts), icon))
    } else {
        runtime.block_on(main_loop::<R>(opts))
    }
}
