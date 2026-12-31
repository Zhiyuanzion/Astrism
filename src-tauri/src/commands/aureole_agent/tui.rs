//! Terminal frontend for the same native Aureole tool loop. No Herdr or MCP
//! process is required. CLI metadata is separate from desktop panel records.
mod env;
mod screen;
use screen::{ContextInfo, Message};
use super::{load, run_inner_policy, user_input, RunPolicy};
use crate::{
    agent_hooks::Hooks,
    commands::{agent_engine::TraceHandle, herdr::{self, AgentChatSession}, stella},
    models::{now_ms, AppState},
    native_plugin_tools::Backend,
    plugins,
};
use serde_json::Value;
use std::{
    collections::HashMap,
    io::{self, IsTerminal, Write},
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicBool},
};
use tokio::sync::{oneshot, RwLock};

const HELP: &str = "Aureole terminal\n\
Usage: aureole [--plain] [--model MODEL] [-C PROJECT] [--thinking LEVEL] [--permission confirm|readonly|acceptEdits|auto|yolo] [--config FILE]\n\
       aureole --resume SESSION_ID [--config FILE]\n\
       aureole --version\n\
       aureole --models [--config FILE]\n\
       aureole --sessions [--config FILE]\n\
       aureole --install-path | --uninstall-path\n\
       aureole --set-env KEY=VALUE | --unset-env KEY\n\n\
Environment defaults: AUREOLE_CONFIG, AUREOLE_MODEL, AUREOLE_THINKING, AUREOLE_PERMISSION.\n\
Shortcuts: / slash commands, Shift+Tab cycle mode, ↑/↓ prompt history, Shift+Enter or Ctrl+J newline, PgUp/PgDn scroll, Esc interrupt, Ctrl+L clear, Ctrl+C/Ctrl+D exit.\n\
Commands: /goal, /plan, /model, /mode, /thinking, /resume, /new, /env, /clear, /history, /help, /exit.";

#[derive(Default, Debug)]
struct Options {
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
    fn parse(args: impl IntoIterator<Item=String>) -> Result<Self, String> {
        let mut args = args.into_iter();
        let mut opts = Self::default();
        while let Some(arg) = args.next() {
            let mut value = || args.next().ok_or_else(|| format!("Missing value for {arg}"));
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

    fn is_oneshot(&self) -> bool {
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

fn default_config() -> Result<PathBuf, String> {
    let root = if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else if cfg!(target_os="macos") {
        std::env::var_os("HOME").map(|p| PathBuf::from(p).join("Library/Application Support"))
    } else {
        std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| std::env::var_os("HOME").map(|p| PathBuf::from(p).join(".config")))
    };
    Ok(root.ok_or("Cannot find Astrism configuration directory; use --config FILE")?
        .join("local.astrism/config.json"))
}

/// Untrusted model/tool strings must not execute terminal escape sequences.
fn safe_text(s: &str) -> String {
    s.chars().filter(|c| !c.is_control() || matches!(c, '\n' | '\t')).collect()
}

pub(super) fn write_output(s: &str) {
    if screen::enabled() {
        screen::send(Message::Output(safe_text(s)));
        return;
    }
    let mut out = io::stdout().lock();
    let _ = out.write_all(safe_text(s).as_bytes());
    let _ = out.flush();
}

pub(super) fn tool_result(name: &str, text: &str, error: bool) {
    // Full intermediate reads can flood the terminal. Errors, plans and
    // command output are useful to the person following the turn.
    let preview = if error || matches!(name, "run_command" | "read_command_output") {
        text.chars().take(4000).collect::<String>()
    } else { String::new() };
    let status = if error { "failed" } else { "done" };
    write_output(&format!("[{status}] {name}\n"));
    if !preview.is_empty() {
        write_output(&format!("{preview}{}\n", if preview.len()<text.len() {" …"} else {""}));
    }
}

pub(super) fn show_plan(plan: &Value) {
    if let Some(steps)=plan["steps"].as_array() {
        write_output("Plan:\n");
        for step in steps {
            write_output(&format!("  [{}] {}\n",
                step["status"].as_str().unwrap_or_default(),
                step["step"].as_str().or_else(||step["title"].as_str()).unwrap_or_default()));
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
        let result = io::stdin().read_line(&mut line).map(|n| {
            if n==0 {None} else {Some(line.trim_end_matches(['\r','\n']).to_owned())}
        }).map_err(|e| e.to_string());
        let _ = tx.send(result);
    });
    rx.await.map_err(|_| "Terminal input closed".to_owned())?
}

pub(super) async fn confirm(name: &str, detail: &str) -> Result<bool,String> {
    if screen::enabled() {
        return Ok(screen::confirm_dialog(name.to_owned(), detail.to_owned()).await);
    }
    write_output(&format!("\nApproval required: {name}\n{detail}\n"));
    Ok(read_line("Execute this operation? [y/N] ").await?
        .is_some_and(|s| matches!(s.trim().to_lowercase().as_str(), "y" | "yes")))
}

pub(super) async fn ask(args: &Value) -> Result<String,String> {
    let questions = user_input::parse_questions(args)?;
    let mut answers = HashMap::new();
    for q in &questions {
        write_output(&format!("\n{}\n{}\n", q.header, q.question));
        if let Some(options) = &q.options {
            for (i,o) in options.iter().enumerate() {
                write_output(&format!("  {}. {} {}\n", i+1, o.label, o.description));
            }
        }
        loop {
            let input = read_line(if q.is_other { "Answer (option number or text; /cancel): " } else { "Select an option (/cancel): " }).await?;
            let input = input.ok_or("Input closed; question cancelled")?;
            if input.trim() == "/cancel" {return Err("User cancelled question".into());}
            let answer = input.trim().parse::<usize>().ok()
                .and_then(|i| i.checked_sub(1))
                .and_then(|i|q.options.as_ref()?.get(i))
                .map(|o|o.label.clone()).unwrap_or_else(||input.trim().to_owned());
            if answer.is_empty() ||
                (!q.is_other && !q.options.as_ref().is_some_and(|ops|ops.iter().any(|o|o.label==answer))) {
                write_output("Please enter a valid answer.\n");
                continue;
            }
            answers.insert(q.id.clone(), vec![answer]);
            break;
        }
    }
    serde_json::to_string(&user_input::validate_answers(&questions, answers)?).map_err(|e|e.to_string())
}

pub(super) fn state(config_path: PathBuf) -> Result<Arc<AppState>, String> {
    let dir = config_path.parent().ok_or("Missing configuration directory")?;
    // Do not silently replace invalid existing credentials/settings with defaults.
    let raw = std::fs::read_to_string(&config_path).map_err(|e|
        format!("Cannot read Astrism configuration {}: {e}. Configure the model gateway in Astrism or pass --config FILE.", config_path.display()))?;
    let mut cfg = serde_json::from_str::<crate::models::HubConfig>(&raw)
        .map_err(|e| format!("Invalid Astrism configuration: {e}"))?;
    crate::migrate_legacy_plugin_ids(&mut cfg);
    let stella_state_path = dir.join("nexus_state.json");
    let nexus = stella::load_persisted_stella_state(&stella_state_path);
    let mirage_state_path = plugins::mirage::resolve_mirage_path(&config_path);
    let mirage = plugins::mirage::load_persisted_state(&mirage_state_path, &nexus.memories);
    let agent_sessions_path = dir.join("agent_sessions.json");
    Ok(Arc::new(AppState {
        http: plugins::http_client(),
        config: RwLock::new(cfg),
        config_path: config_path.clone(),
        plugin_events: Default::default(),
        window_state_path: dir.join("window-state.json"),
        last_maximized: AtomicBool::new(false),
        herdr: herdr::HerdClient::default(),
        agent_sessions: RwLock::new(herdr::load_agent_sessions(&agent_sessions_path)),
        agent_sessions_path,
        subagent_ext_path: dir.join("herdr/herdr-subagent.ts"),
        stella_state_path,
        stella_state: RwLock::new(nexus),
        mirage_state_path,
        mirage_state: RwLock::new(mirage),
        mcp: None,
    }))
}

fn session_path(dir: &Path, id: &str) -> Result<PathBuf,String> {
    if !id.starts_with("chat-tui-") || id.len()>128 || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b==b'-' || b==b'_') {
        return Err("Invalid terminal session ID (use --sessions)".into());
    }
    Ok(dir.join(format!("{id}.json")))
}

fn save_session(dir: &Path, session: &AgentChatSession) -> Result<(),String> {
    std::fs::create_dir_all(dir).map_err(|e|e.to_string())?;
    crate::commands::write_atomic(&session_path(dir,&session.id)?,
        &serde_json::to_vec(session).map_err(|e|e.to_string())?).map_err(|e|e.to_string())
}

fn load_session(dir: &Path, id: &str) -> Result<AgentChatSession,String> {
    let session: AgentChatSession = serde_json::from_slice(&std::fs::read(session_path(dir,id)?)
        .map_err(|e|format!("Cannot read session: {e}"))?).map_err(|e|e.to_string())?;
    if session.id != id || session.agent != "native" { return Err("Invalid terminal session metadata".into()); }
    Ok(session)
}

struct SessionLock(PathBuf);
impl SessionLock {
    fn acquire(dir: &Path,id: &str)->Result<Self,String> {
        let path=session_path(dir,id)?.with_extension("lock");
        let mut f=std::fs::OpenOptions::new().write(true).create_new(true).open(&path)
            .map_err(|e|format!("Cannot lock session {}: {e}. If a previous process crashed, check it is stopped before removing the lock file.",path.display()))?;
        let _=writeln!(f,"{}",std::process::id());
        Ok(Self(path))
    }
}
impl Drop for SessionLock {
    fn drop(&mut self) {let _=std::fs::remove_file(&self.0);}
}

fn history(state: &AppState,session: &AgentChatSession) -> Result<(),String> {
    for turn in load(&state.config_path, &session.id)? {
        for block in turn.blocks {
            if let Some(text)=block.text {
                write_output(&format!("\n{}: {text}\n",turn.role));
            } else if let Some(tool)=block.tool_name {
                write_output(&format!("[{}] {tool}\n",block.block_type));
            }
        }
    }
    Ok(())
}

fn validate_project(session:&AgentChatSession)->Result<(),String>{
    let root = crate::commands::stella::tools::validate_safe_path(&session.cwd, false, true)?;
    if root != PathBuf::from(&session.cwd) {
        return Err("The session project has changed; start a new session.".into());
    }
    Ok(())
}

pub(crate) fn sessions(dir:&Path)->Result<Vec<AgentChatSession>,String>{
    let mut entries=Vec::new();
    if dir.is_dir(){
        for file in std::fs::read_dir(dir).map_err(|e|e.to_string())?.flatten(){
            let path=file.path();
            if path.extension().and_then(|e|e.to_str())!=Some("json"){continue;}
            if let Some(id)=path.file_stem().and_then(|s|s.to_str()){
                if let Ok(s)=load_session(dir,id){entries.push(s);}
            }
        }
    }
    entries.sort_by_key(|s|std::cmp::Reverse(s.updated_ms));
    Ok(entries)
}

async fn model_ids(state:&Arc<AppState>)->Result<Vec<String>,String>{
    Ok(plugins::gateway::models(state).await?.into_iter().map(|m|m.id).collect())
}

fn env_nonempty(key: &str) -> Option<String> {
    std::env::var(key).ok().map(|s| s.trim().to_owned()).filter(|s| !s.is_empty())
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

async fn main_loop(opts: Options) -> Result<(),String> {
    if opts.help {write_output(&format!("{HELP}\n"));return Ok(());}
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
    let config_path = match opts.config.or_else(|| env_nonempty("AUREOLE_CONFIG").map(PathBuf::from)) {
        Some(p) => p,
        None => default_config()?,
    };
    let config_path = std::fs::canonicalize(&config_path)
        .map_err(|e|format!("Cannot find config {}: {e}. Set up the model gateway in Astrism or use --config FILE.", config_path.display()))?;
    let dir = config_path.parent().ok_or("Missing configuration directory")?.join("tui_sessions");
    if opts.sessions {
        for s in sessions(&dir)? {write_output(&format!("{}  {}  {}\n",s.id,s.model.unwrap_or_default(),s.cwd));}
        return Ok(());
    }
    let state=state(config_path)?;
    if opts.models {
        for id in model_ids(&state).await? {write_output(&format!("{id}\n"));}
        return Ok(());
    }
    let resumed=opts.resume.is_some();
    let mut session=if let Some(id)=opts.resume {
        let s=load_session(&dir,&id)?;
        if let Some(p)=opts.project {
            if std::fs::canonicalize(p).map_err(|e|e.to_string())?!=PathBuf::from(&s.cwd) {
                return Err("Resumed sessions retain their original project; start a new session for another project.".into());
            }
        }
        s
    } else {
        let project=opts.project.unwrap_or(std::env::current_dir().map_err(|e|e.to_string())?);
        let project=std::fs::canonicalize(project).map_err(|e|e.to_string())?;
        if !project.is_dir(){return Err("Project must be a directory".into());}
        let now=now_ms();
        AgentChatSession{
            id:format!("chat-tui-{now}-{}",std::process::id()), agent:"native".into(),
            cwd:project.to_string_lossy().into_owned(), agent_session_id:None, prior_session_id:None,
            transport:None, registry_id:None, model:None, thinking:None, title:"Aureole terminal".into(),
            created_ms:now, updated_ms:now,
        }
    };
    validate_project(&session)?;
    if let Some(m)=opts.model.or_else(|| if resumed { None } else { env_nonempty("AUREOLE_MODEL") }) {
        session.model=Some(m);
    }
    if session.model.as_deref().is_none_or(|m| m.trim().is_empty()) {
        // Auto-select a sensible default model: most recent TUI session -> Stella brain model -> first gateway model.
        let recent = sessions(&dir)
            .ok()
            .and_then(|list| list.into_iter().find_map(|s| s.model.filter(|m| !m.trim().is_empty())));
        let fallback = if let Some(m) = recent {
            Some(m)
        } else {
            let brain = state.stella_state.read().await.brain_model.trim().to_owned();
            if !brain.is_empty() {
                Some(brain)
            } else {
                model_ids(&state).await.ok().and_then(|mut ids| if ids.is_empty() { None } else { Some(ids.remove(0)) })
            }
        };
        if let Some(m) = fallback {
            session.model = Some(m);
        }
    }
    if let Some(t)=opts.thinking.or_else(|| if resumed { None } else { env_nonempty("AUREOLE_THINKING") }) {
        session.thinking=Some(t);
    }
    let env_perm = match env_nonempty("AUREOLE_PERMISSION") {
        Some(raw) => Some(permission(&raw)?),
        None => None,
    };
    let mut mode=opts.permission.or(env_perm).unwrap_or_else(|| "inherit".into());
    if !screen::enabled() && session.model.as_deref().is_none_or(|m|m.trim().is_empty()){
        return Err("Select a model with --model MODEL (list available IDs with --models).".into());
    }
    std::fs::create_dir_all(&dir).map_err(|e|e.to_string())?;
    let mut _lock=SessionLock::acquire(&dir,&session.id)?;
    if session.model.is_some(){save_session(&dir,&session)?;}
    let hooks=Arc::new(Hooks::new(state.config_path.parent().unwrap().join("agent-hooks.json")));
    let mut in_path = tokio::task::spawn_blocking(env::is_current_exe_in_user_path)
        .await
        .ok()
        .and_then(Result::ok)
        .unwrap_or(false);
    if matches!(mode.as_str(),"auto"|"yolo") {write_output("YOLO: file changes and local commands will execute without confirmation.\n");}
    if mode=="acceptEdits" {write_output("acceptEdits: file changes do not prompt; local commands and plugin mutations still require approval.\n");}
    if screen::enabled() {
        if resumed {
            history(&state,&session)?;
            write_output(&format!("Resumed {} · permissions: {mode}\n", session.id));
        }
    } else {
        write_output(&format!("\n✦ AUREOLE | {}\nProject: {}\nSession: {}\nPermissions: {} (inherits Astrism configuration when unspecified)\n/help for commands. Ctrl+C interrupts and exits.\n",session.model.as_deref().unwrap_or_default(),session.cwd,session.id,mode));
    }
    loop {
        if screen::enabled() {
            let effective = {
                let cfg = state.config.read().await;
                let plugin = cfg.plugins.agent_config("native");
                super::permission_mode(plugins::agents::resolve_permission_mode(Some(&mode), &plugin))
            };
            let status = if mode == "inherit" {effective.to_owned()} else {mode.clone()};
            screen::send(Message::Context(ContextInfo {
                project: session.cwd.clone(),
                model: session.model.clone().unwrap_or_default(),
                thinking: session.thinking.clone().unwrap_or_default(),
                mode: status,
            }));
        }
        let line=tokio::select!{
            line=read_line(screen::CHAT)=>line?,
            _=screen::interrupted()=>{write_output("\nExiting.\n");return Ok(());}
        };
        let Some(line)=line else {return Ok(());};
        let prompt=line.trim();
        if prompt.is_empty(){continue;}
        if matches!(prompt,"/quit"|"/exit"){return Ok(());}
        if prompt=="/help"{write_output(&format!("{HELP}\n"));continue;}
        if prompt=="/history"{history(&state,&session)?;continue;}
        if prompt=="/clear" && screen::enabled() {screen::send(Message::Reset);continue;}
        if prompt=="/new" {
            let now = now_ms();
            let next_id = format!("chat-tui-{now}-{}", std::process::id());
            let next_lock = SessionLock::acquire(&dir, &next_id)?;
            _lock = next_lock;
            session = AgentChatSession {
                id: next_id,
                agent: "native".into(),
                cwd: session.cwd.clone(),
                agent_session_id: None,
                prior_session_id: None,
                transport: None,
                registry_id: None,
                model: session.model.clone(),
                thinking: session.thinking.clone(),
                title: "Aureole terminal".into(),
                created_ms: now,
                updated_ms: now,
            };
            if session.model.is_some() { save_session(&dir, &session)?; }
            if screen::enabled() { screen::send(Message::Reset); }
            else { write_output(&format!("Started new session {}\n", session.id)); }
            continue;
        }
        if prompt=="/__cycle_mode" {
            let effective = if mode == "inherit" {
                let cfg = state.config.read().await;
                let plugin = cfg.plugins.agent_config("native");
                super::permission_mode(plugins::agents::resolve_permission_mode(Some(&mode), &plugin)).to_owned()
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
            continue;
        }
        if prompt=="/install-path" {
            match tokio::task::spawn_blocking(env::install_to_user_path).await {
                Ok(Ok(msg)) => { in_path = true; write_output(&format!("✓ {msg}\n")); }
                Ok(Err(e)) => write_output(&format!("Error: {e}\n")),
                Err(e) => write_output(&format!("Error: {e}\n")),
            }
            continue;
        }
        if prompt=="/uninstall-path" {
            match tokio::task::spawn_blocking(env::uninstall_from_user_path).await {
                Ok(Ok(msg)) => { in_path = false; write_output(&format!("✓ {msg}\n")); }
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
                    Ok((k, v)) => match tokio::task::spawn_blocking(move || env::set_user_env(&k, &v)).await {
                        Ok(Ok(msg)) => write_output(&format!("✓ {msg}\n")),
                        Ok(Err(e)) => write_output(&format!("Error: {e}\n")),
                        Err(e) => write_output(&format!("Error: {e}\n")),
                    },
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
        if prompt=="/env" {
            if screen::enabled() {
                let exe_dir = env::current_exe_dir()
                    .map(|p| env::clean_display_path(&p))
                    .unwrap_or_default();
                let mut items = Vec::new();
                if in_path {
                    items.push(("uninstall_path".into(), format!("Remove Aureole from user PATH  ({exe_dir})")));
                } else {
                    items.push(("install_path".into(), format!("Add Aureole to user PATH  ({exe_dir})")));
                }
                if let Some(m) = session.model.as_deref().filter(|s| !s.is_empty()) {
                    items.push(("save_model".into(), format!("Save AUREOLE_MODEL = {m}")));
                }
                if mode != "inherit" {
                    items.push(("save_perm".into(), format!("Save AUREOLE_PERMISSION = {mode}")));
                }
                let cfg_disp = env::clean_display_path(&state.config_path);
                items.push(("save_config".into(), format!("Save AUREOLE_CONFIG = {cfg_disp}")));
                items.push(("status".into(), "Show current PATH & AUREOLE_* status".into()));
                if let Some(choice) = screen::choose("Environment & PATH", items).await {
                    match choice.as_str() {
                        "install_path" => match tokio::task::spawn_blocking(env::install_to_user_path).await {
                            Ok(Ok(msg)) => { in_path = true; write_output(&format!("✓ {msg}\n")); }
                            Ok(Err(e)) => write_output(&format!("Error: {e}\n")),
                            Err(e) => write_output(&format!("Error: {e}\n")),
                        },
                        "uninstall_path" => match tokio::task::spawn_blocking(env::uninstall_from_user_path).await {
                            Ok(Ok(msg)) => { in_path = false; write_output(&format!("✓ {msg}\n")); }
                            Ok(Err(e)) => write_output(&format!("Error: {e}\n")),
                            Err(e) => write_output(&format!("Error: {e}\n")),
                        },
                        "save_model" => if let Some(m) = session.model.clone() {
                            match tokio::task::spawn_blocking(move || env::set_user_env("AUREOLE_MODEL", &m)).await {
                                Ok(Ok(msg)) => write_output(&format!("✓ {msg}\n")),
                                Ok(Err(e)) => write_output(&format!("Error: {e}\n")),
                                Err(e) => write_output(&format!("Error: {e}\n")),
                            }
                        },
                        "save_perm" => {
                            let p = mode.clone();
                            match tokio::task::spawn_blocking(move || env::set_user_env("AUREOLE_PERMISSION", &p)).await {
                                Ok(Ok(msg)) => write_output(&format!("✓ {msg}\n")),
                                Ok(Err(e)) => write_output(&format!("Error: {e}\n")),
                                Err(e) => write_output(&format!("Error: {e}\n")),
                            }
                        }
                        "save_config" => {
                            let c = env::clean_display_path(&state.config_path);
                            match tokio::task::spawn_blocking(move || env::set_user_env("AUREOLE_CONFIG", &c)).await {
                                Ok(Ok(msg)) => write_output(&format!("✓ {msg}\n")),
                                Ok(Err(e)) => write_output(&format!("Error: {e}\n")),
                                Err(e) => write_output(&format!("Error: {e}\n")),
                            }
                        }
                        "status" => {
                            let st = tokio::task::spawn_blocking(move || format_env_status(in_path))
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
            let models=tokio::select! {
                result=model_ids(&state)=>result,
                _=screen::interrupted()=>return Ok(()),
            };
            match models {
                Ok(ids)=>{
                    let items=ids.into_iter().map(|id|(id.clone(),id)).collect();
                    if let Some(model)=screen::choose("Models",items).await {
                        session.model=Some(model);
                        save_session(&dir,&session)?;
                    }
                }
                Err(e)=>write_output(&format!("Error: {e}\nUse /model MODEL_ID to enter a model manually.\n"))
            }
            continue;
        }
        if screen::enabled() && matches!(prompt, "/resume" | "/sessions") {
            let items=sessions(&dir)?.into_iter().filter(|s|s.id!=session.id)
                .map(|s|(s.id.clone(),format!("{}  {}  {}",s.id,s.model.unwrap_or_default(),s.cwd.trim_start_matches(r"\\?\")))).collect();
            if let Some(id)=screen::choose("Resume session",items).await {
                let open=||{
                    let next_lock=SessionLock::acquire(&dir,&id)?;
                    let next=load_session(&dir,&id)?;
                    validate_project(&next)?;
                    Ok::<_,String>((next_lock,next))
                };
                match open() {
                    Ok((next_lock,next))=>{
                        _lock=next_lock;
                        session=next;
                        screen::send(Message::Reset);
                        history(&state,&session)?;
                        write_output(&format!("Resumed {} · permissions: {mode}\n",session.id));
                    }
                    Err(e)=>write_output(&format!("Error: {e}\n")),
                }
            }
            continue;
        }
        if screen::enabled() && matches!(prompt, "/mode" | "/permission") {
            let items = vec![
                ("confirm".into(), "confirm      Ask before edits and commands".into()),
                ("acceptEdits".into(), "acceptEdits  Auto-approve file edits; ask before commands".into()),
                ("auto".into(), "auto         Auto-approve edits and local commands".into()),
                ("readonly".into(), "readonly     Read-only inspection".into()),
                ("yolo".into(), "yolo         Unrestricted local execution".into()),
                ("inherit".into(), "inherit      Follow Astrism desktop settings".into()),
            ];
            if let Some(chosen) = screen::choose("Permission mode", items).await {
                mode = chosen;
            }
            continue;
        }
        if screen::enabled() && prompt == "/thinking" {
            let items = vec![
                ("off".into(), "off     Disable extra reasoning".into()),
                ("low".into(), "low     Fast, light reasoning".into()),
                ("medium".into(), "medium  Balanced reasoning".into()),
                ("high".into(), "high    Deep reasoning".into()),
            ];
            if let Some(chosen) = screen::choose("Thinking effort", items).await {
                session.thinking = if chosen == "off" { None } else { Some(chosen) };
                if session.model.is_some() { save_session(&dir, &session)?; }
            }
            continue;
        }
        if let Some(level) = prompt.strip_prefix("/thinking ") {
            let lv = level.trim();
            session.thinking = if lv.is_empty() || lv == "off" { None } else { Some(lv.to_owned()) };
            if session.model.is_some() { save_session(&dir, &session)?; }
            continue;
        }
        if let Some(model)=prompt.strip_prefix("/model ") {
            if !model.trim().is_empty(){session.model=Some(model.trim().into());save_session(&dir,&session)?;}
            continue;
        }
        if let Some(raw)=prompt.strip_prefix("/permission ").or_else(|| prompt.strip_prefix("/mode ")) {
            match permission(raw.trim()) {Ok(p)=>{mode=p;write_output(&format!("Permissions: {mode}\n"));if matches!(mode.as_str(),"auto"|"yolo"){write_output("YOLO: local commands and mutations now run without confirmation.\n");}},Err(e)=>write_output(&format!("{e}\n"))}
            continue;
        }
        if prompt == "/goal" || prompt.starts_with("/goal ") {
            use crate::commands::aureole_state;
            let arg=prompt.strip_prefix("/goal").unwrap_or("").trim();
            let interaction=if arg.is_empty(){aureole_state::read(&state.config_path,&session.id)?}
            else{aureole_state::set_goal(&state.config_path,&session.id,if arg=="clear"{""}else{arg})?};
            write_output(&format!("Goal: {}\n",if interaction.goal.is_empty(){"(unset)"}else{&interaction.goal}));
            continue;
        }
        if matches!(prompt,"/plan"|"/plan on"|"/plan off") {
            use crate::commands::aureole_state;
            let current=aureole_state::read(&state.config_path,&session.id)?;
            let next=if prompt=="/plan off"||(prompt=="/plan"&&current.collaboration_mode=="plan"){"default"}else{"plan"};
            aureole_state::set_mode(&state.config_path,&session.id,next)?;
            write_output(&format!("Collaboration: {next}\n"));
            continue;
        }
        let interaction=crate::commands::aureole_state::read(&state.config_path,&session.id)?;
        if session.model.as_deref().is_none_or(|m|m.trim().is_empty()) {
            write_output("No model selected. Type /model to choose one.\n");
            continue;
        }
        let trace=TraceHandle::start("terminal","native","native",&session.cwd,&session.id,session.model.as_deref(),session.thinking.as_deref(),prompt);
        trace.set_transport("native-tui",None);
        let turn=async {
            {
                let cfg=state.config.read().await;
                herdr::check_agent_dispatch_allowed(&cfg,"native",false)?;
            }
            hooks.eval_event_async("TurnStart",&session.id,"native",&session.cwd,"","").await?;
            write_output("\nAureole > ");
            run_inner_policy(None,&state,&session,prompt,session.model.as_deref(),session.thinking.as_deref(),Some(&mode),&interaction.collaboration_mode,&interaction.goal,&trace,Backend::terminal(state.clone(),hooks.clone()),RunPolicy::Normal).await
        };
        let result=tokio::select! {
            result=turn=>result,
            _=screen::interrupted()=>{
                trace.finish_cancelled();
                let _=hooks.eval_event_async("TurnEnd",&session.id,"native",&session.cwd,"","cancelled").await;
                if screen::enabled() {
                    write_output("\nTurn interrupted. You can continue this session.\n");
                    session.updated_ms=now_ms();
                    save_session(&dir,&session)?;
                    continue;
                }
                write_output("\nTurn interrupted. Resume this session with --resume.\n");
                return Ok(());
            }
        };
        match result {
            Ok(reply)=>{
                if interaction.collaboration_mode=="plan"{
                    if let Some(plan)=reply["reply"].as_str().and_then(crate::commands::aureole_state::extract_proposed_plan){
                        crate::commands::aureole_state::propose(&state.config_path,&session.id,&session.cwd,plan)?;
                    }
                }
                trace.finish_ok(reply["reply"].as_str().unwrap_or_default().chars().count());let _=hooks.eval_event_async("TurnEnd",&session.id,"native",&session.cwd,"","ok").await;write_output("\n");}
            Err(e)=>{trace.finish_err(&e);let _=hooks.eval_event_async("TurnEnd",&session.id,"native",&session.cwd,"","failed").await;write_output(&format!("\nError: {e}\n"));}
        }
        session.updated_ms=now_ms();
        save_session(&dir,&session)?;
    }
}

pub(crate) fn run()->Result<(),String>{
    let opts=Options::parse(std::env::args().skip(1))?;
    if opts.version { println!("Aureole Core {}", crate::AUREOLE_CORE_VERSION); return Ok(()); }
    let fullscreen=!(opts.is_oneshot() || opts.plain)
        && io::stdin().is_terminal() && io::stdout().is_terminal();
    let runtime=tokio::runtime::Builder::new_multi_thread().enable_all().build().map_err(|e|e.to_string())?;
    if fullscreen {runtime.block_on(screen::run(opts))} else {runtime.block_on(main_loop(opts))}
}
