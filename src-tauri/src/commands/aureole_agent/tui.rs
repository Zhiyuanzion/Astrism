//! Terminal frontend for the same native Aureole tool loop. No Herdr or MCP
//! process is required. CLI metadata is separate from desktop panel records.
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
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicBool},
};
use tokio::sync::{oneshot, RwLock};

const HELP: &str = "Aureole terminal\nUsage: aureole --model MODEL [-C PROJECT] [--thinking LEVEL] [--permission confirm|readonly|acceptEdits|yolo] [--config FILE]\n       aureole --resume SESSION_ID [--config FILE]\n       aureole --models [--config FILE]\n       aureole --sessions [--config FILE]\n\nInteractive commands: /help, /history, /model MODEL, /permission confirm|readonly|acceptEdits|yolo|inherit, /quit. Ctrl+C interrupts and exits.";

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
    help: bool,
}

impl Options {
    fn parse(args: impl IntoIterator<Item=String>) -> Result<Self, String> {
        let mut args = args.into_iter();
        let mut opts = Self::default();
        while let Some(arg) = args.next() {
            let mut value = || args.next().ok_or_else(|| format!("Missing value for {arg}"));
            match arg.as_str() {
                "--config" => opts.config = Some(value()?.into()),
                "-C" | "--project" => opts.project = Some(value()?.into()),
                "-m" | "--model" => opts.model = Some(value()?),
                "--thinking" => opts.thinking = Some(value()?),
                "--permission" => opts.permission = Some(permission(&value()?)?),
                "--resume" => opts.resume = Some(value()?),
                "--models" => opts.models = true,
                "--sessions" => opts.sessions = true,
                "-h" | "--help" => opts.help = true,
                _ => return Err(format!("Unknown option: {arg}. Use --help.")),
            }
        }
        if usize::from(opts.resume.is_some()) + usize::from(opts.models) + usize::from(opts.sessions) > 1 {
            return Err("Choose one of --resume, --models or --sessions".into());
        }
        Ok(opts)
    }
}

fn permission(raw: &str) -> Result<String, String> {
    match raw {
        "confirm" | "readonly" | "acceptEdits" | "yolo" | "inherit" => Ok(raw.to_owned()),
        _ => Err("Permission must be confirm, readonly, acceptEdits, yolo or inherit".into()),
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
async fn read_line(prompt: &str) -> Result<Option<String>, String> {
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
            if answer.is_empty() || answer.chars().count()>4000 ||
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

fn state(config_path: PathBuf) -> Result<Arc<AppState>, String> {
    let dir = config_path.parent().ok_or("Missing configuration directory")?;
    // Do not silently replace invalid existing credentials/settings with defaults.
    let raw = std::fs::read_to_string(&config_path).map_err(|e|
        format!("Cannot read Astrism configuration {}: {e}. Configure Magpie in Astrism or pass --config FILE.", config_path.display()))?;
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

async fn main_loop(opts: Options) -> Result<(),String> {
    if opts.help {write_output(&format!("{HELP}\n"));return Ok(());}
    let config_path = match opts.config { Some(p)=>p,None=>default_config()? };
    let config_path = std::fs::canonicalize(&config_path)
        .map_err(|e|format!("Cannot find config {}: {e}. Set up Magpie in Astrism or use --config FILE.", config_path.display()))?;
    let dir = config_path.parent().ok_or("Missing configuration directory")?.join("tui_sessions");
    if opts.sessions {
        if dir.is_dir() {
            for file in std::fs::read_dir(&dir).map_err(|e|e.to_string())?.flatten() {
                if file.path().extension().and_then(|e|e.to_str())!=Some("json"){continue;}
                if let Some(id)=file.path().file_stem().and_then(|s|s.to_str()) {
                    if let Ok(s)=load_session(&dir,id){write_output(&format!("{}  {}  {}\n", s.id,s.model.unwrap_or_default(),s.cwd));}
                }
            }
        }
        return Ok(());
    }
    let state=state(config_path)?;
    if opts.models {
        let models=plugins::invoke(&state,"magpie","models",serde_json::json!({})).await?;
        for model in models.as_array().ok_or("Magpie returned no model list")? {
            if let Some(id)=model["id"].as_str(){write_output(&format!("{id}\n"));}
        }
        return Ok(());
    }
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
    let root = crate::commands::stella::tools::validate_safe_path(&session.cwd, false, true)?;
    if root != PathBuf::from(&session.cwd) {
        return Err("The session project has changed; start a new session.".into());
    }
    if let Some(m)=opts.model {session.model=Some(m);}
    if let Some(t)=opts.thinking {session.thinking=Some(t);}
    let mut mode=opts.permission.unwrap_or("inherit".into());
    if session.model.as_deref().is_none_or(|m|m.trim().is_empty()){
        return Err("Select a model with --model MODEL (list available IDs with --models).".into());
    }
    std::fs::create_dir_all(&dir).map_err(|e|e.to_string())?;
    let _lock=SessionLock::acquire(&dir,&session.id)?;
    save_session(&dir,&session)?;
    let hooks=Arc::new(Hooks::new(state.config_path.parent().unwrap().join("agent-hooks.json")));
    if mode=="yolo" {write_output("YOLO: file changes and local commands will execute without confirmation.\n");}
    if mode=="acceptEdits" {write_output("acceptEdits: file changes do not prompt; local commands and plugin mutations still require approval.\n");}
    write_output(&format!("\nAureole | {}\nProject: {}\nSession: {}\nPermissions: {} (inherits Astrism configuration when unspecified)\n/help for commands. Ctrl+C interrupts and exits.\n",session.model.as_deref().unwrap_or_default(),session.cwd,session.id,mode));
    loop {
        let line=tokio::select!{
            line=read_line("\nYou > ")=>line?,
            _=tokio::signal::ctrl_c()=>{write_output("\nExiting.\n");return Ok(());}
        };
        let Some(line)=line else {return Ok(());};
        let prompt=line.trim();
        if prompt.is_empty(){continue;}
        if matches!(prompt,"/quit"|"/exit"){return Ok(());}
        if prompt=="/help"{write_output(&format!("{HELP}\n"));continue;}
        if prompt=="/history"{history(&state,&session)?;continue;}
        if let Some(model)=prompt.strip_prefix("/model ") {
            if !model.trim().is_empty(){session.model=Some(model.trim().into());save_session(&dir,&session)?;}
            continue;
        }
        if let Some(raw)=prompt.strip_prefix("/permission ") {
            match permission(raw.trim()) {Ok(p)=>{mode=p;write_output(&format!("Permissions: {mode}\n"));if mode=="yolo"{write_output("YOLO: local commands and mutations now run without confirmation.\n");}},Err(e)=>write_output(&format!("{e}\n"))}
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
            run_inner_policy(None,&state,&session,prompt,session.model.as_deref(),session.thinking.as_deref(),Some(&mode),"default","",&trace,Backend::terminal(state.clone(),hooks.clone()),RunPolicy::Normal).await
        };
        let result=tokio::select! {
            result=turn=>result,
            _=tokio::signal::ctrl_c()=>{
                trace.finish_cancelled();
                let _=hooks.eval_event_async("TurnEnd",&session.id,"native",&session.cwd,"","cancelled").await;
                write_output("\nTurn interrupted. Resume this session with --resume.\n");
                return Ok(());
            }
        };
        match result {
            Ok(reply)=>{trace.finish_ok(reply["reply"].as_str().unwrap_or_default().chars().count());let _=hooks.eval_event_async("TurnEnd",&session.id,"native",&session.cwd,"","ok").await;write_output("\n");}
            Err(e)=>{trace.finish_err(&e);let _=hooks.eval_event_async("TurnEnd",&session.id,"native",&session.cwd,"","failed").await;write_output(&format!("\nError: {e}\n"));}
        }
        session.updated_ms=now_ms();
        save_session(&dir,&session)?;
    }
}

pub(crate) fn run()->Result<(),String>{
    let opts=Options::parse(std::env::args().skip(1))?;
    tokio::runtime::Builder::new_multi_thread().enable_all().build().map_err(|e|e.to_string())?.block_on(main_loop(opts))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn arguments_and_terminal_output() {
        let opts=Options::parse(["-C","project","-m","demo","--permission","readonly"].into_iter().map(String::from)).unwrap();
        assert_eq!(opts.model.as_deref(),Some("demo"));
        assert_eq!(opts.permission.as_deref(),Some("readonly"));
        assert!(Options::parse(["--resume","chat-tui-a","--models"].into_iter().map(String::from)).is_err());
        assert!(session_path(Path::new("sessions"),"../evil").is_err());
        assert_eq!(safe_text("x\x1b[31m\n"),"x[31m\n");
    }
}
