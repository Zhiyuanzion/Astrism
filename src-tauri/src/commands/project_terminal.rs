//! Interactive user shell. This is independent of Herdr's Agent terminals;
//! never paste a human's keystrokes into a running Agent session.
mod tasks;
use tasks::ProjectCommands;
use crate::models::AppState;
use base64::{engine::general_purpose::STANDARD, Engine};
use portable_pty::{native_pty_system, Child, CommandBuilder, MasterPty, PtySize};
use serde::Serialize;
use std::{
    collections::{HashMap, VecDeque},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{atomic::{AtomicU64, Ordering}, Arc, Condvar, Mutex},
};
use tauri::State;

const BUFFER_SIZE: usize = 1024 * 1024;
const READ_SIZE: usize = 64 * 1024;
type Output = Arc<(Mutex<OutputState>, Condvar)>;

#[derive(Default)]
struct OutputState {
    bytes: VecDeque<u8>,
    eof: bool,
    closed: bool,
    error: Option<String>,
}

struct Shell {
    master: Mutex<Option<Box<dyn MasterPty + Send>>>,
    writer: Mutex<Box<dyn Write + Send>>,
    child: Mutex<Box<dyn Child + Send + Sync>>,
    output: Output,
    cwd: PathBuf,
    slot: String,
    #[cfg(windows)]
    job: Mutex<Option<crate::commands::herdr::LspProcessTree>>,
    cancelled: std::sync::atomic::AtomicBool,
}

#[derive(Serialize)]
pub struct Opened {
    terminal_id: String,
    cwd: String,
}

#[derive(Serialize)]
struct ReadResult {
    data: String,
    exited: bool,
    exit_code: Option<u32>,
    cancelled: bool,
    error: Option<String>,
}

fn size(rows: u16, cols: u16) -> Result<PtySize, String> {
    if rows == 0 || cols == 0 {
        return Err("终端尺寸不能为空".into());
    }
    Ok(PtySize {rows, cols, pixel_width: 0, pixel_height: 0})
}

fn default_shell(cwd: &Path, command: Option<&str>) -> CommandBuilder {
    // Native Windows shell by default; on Unix use the user's configured shell.
    #[cfg(windows)]
    let binary = std::env::var_os("SystemRoot")
        .map(|root| PathBuf::from(root).join("System32/WindowsPowerShell/v1.0/powershell.exe"))
        .filter(|path| path.is_file())
        .map(PathBuf::into_os_string)
        .unwrap_or_else(|| std::env::var_os("COMSPEC").unwrap_or_else(|| "cmd.exe".into()));
    #[cfg(not(windows))]
    let binary = std::env::var_os("SHELL").filter(|s| !s.is_empty()).unwrap_or_else(|| "/bin/sh".into());
    let mut cmd = CommandBuilder::new(&binary);
    if let Some(command) = command {
        #[cfg(windows)]
        if Path::new(&binary).file_stem().is_some_and(|s| s.to_string_lossy().eq_ignore_ascii_case("powershell")) {
            // Preserve the native program's exit code in Windows PowerShell.
            let script = format!("{command}\nif (-not $?) {{ if ($LASTEXITCODE) {{ exit $LASTEXITCODE }}; exit 1 }}; exit 0");
            let encoded = STANDARD.encode(script.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<_>>());
            cmd.args(["-NoProfile", "-EncodedCommand", &encoded]);
        } else {
            cmd.args(["/D", "/S", "/C", command]);
        }
        #[cfg(not(windows))]
        cmd.args(["-c", command]);
    }
    for var in ["ASTRISM_MCP_TOKEN","ASTRISM_MCP_URL","ASTRISM_SESSION_ID"] {
        cmd.env_remove(var);
    }
    cmd.cwd(cwd);
    cmd.env("TERM", "xterm-256color");
    cmd.env("COLORTERM", "truecolor");
    cmd
}

impl Shell {
    fn open(cwd: PathBuf, rows: u16, cols: u16, command: Option<String>, slot: String) -> Result<Self, String> {
        let pair = native_pty_system().openpty(size(rows, cols)?).map_err(|e| e.to_string())?;
        let mut reader = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
        let writer = pair.master.take_writer().map_err(|e| e.to_string())?;
        let child = pair.slave.spawn_command(default_shell(&cwd, command.as_deref())).map_err(|e| e.to_string())?;
        drop(pair.slave);
        #[cfg(windows)]
        let (child, job) = if command.is_some() {
            let mut child=child;
            let attached=child.as_raw_handle().ok_or_else(||"无法获取任务进程".to_owned())
                .and_then(crate::commands::herdr::LspProcessTree::attach_handle);
            let job=match attached {
                Ok(job)=>Some(job),
                Err(_) if matches!(child.try_wait(), Ok(Some(_)))=>None,
                Err(e)=>{let _=child.kill();return Err(e);}
            };
            (child,job)
        } else {(child,None)};
        let output = Arc::new((Mutex::new(OutputState::default()), Condvar::new()));
        let reader_output = output.clone();
        let shell = Self {master: Mutex::new(Some(pair.master)), writer: Mutex::new(writer),
            child: Mutex::new(child), output, cwd, slot,
            #[cfg(windows)]
            job: Mutex::new(job),
            cancelled: Default::default()};
        std::thread::Builder::new().name("project-pty-reader".into()).spawn(move || {
            let (lock, ready) = &*reader_output;
            let mut buf = [0u8; 8192];
            loop {
                // Backpressure instead of dropping bytes and corrupting terminal state.
                let mut state = lock.lock().unwrap();
                while !state.closed && state.bytes.len() + buf.len() > BUFFER_SIZE {
                    state = ready.wait(state).unwrap();
                }
                // Continue draining during shutdown: Windows ClosePseudoConsole
                // may need the reader to consume its final output.
                drop(state);
                match reader.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        let mut state = lock.lock().unwrap();
                        if !state.closed {state.bytes.extend(&buf[..n]);}
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(e) => {
                        // Linux PTYs signal slave hangup as EIO; that's ordinary EOF.
                        if !(cfg!(unix) && e.raw_os_error() == Some(5)) && e.kind() != std::io::ErrorKind::BrokenPipe {
                            lock.lock().unwrap().error = Some(e.to_string());
                        }
                        break;
                    }
                }
            }
            lock.lock().unwrap().eof = true;
        }).map_err(|e| e.to_string())?;
        Ok(shell)
    }

    fn read(&self) -> ReadResult {
        let (lock, ready) = &*self.output;
        let mut out = lock.lock().unwrap();
        let count = READ_SIZE.min(out.bytes.len());
        let data: Vec<_> = out.bytes.drain(..count).collect();
        let eof = out.eof && out.bytes.is_empty();
        let error = out.error.clone();
        ready.notify_one();
        drop(out);
        // ConPTY can hold the output pipe open until the owner closes.
        // Drop it off-thread so the reader can still drain the final bytes.
        let completion=self.child.lock().unwrap().try_wait();
        #[cfg(windows)]
        if matches!(&completion, Ok(Some(_))) {
            self.job.lock().unwrap().take();
            if let Some(master)=self.master.lock().unwrap().take() {
                std::thread::spawn(move || drop(master));
            }
        }
        let (exited,exit_code)=match completion {
            Ok(Some(status))=>(eof,Some(status.exit_code())),
            Ok(None)=>(false,None),
            Err(_)=>(eof,None),
        };
        ReadResult {data: STANDARD.encode(data),exited,error,exit_code,
            cancelled:self.cancelled.load(Ordering::Acquire)}
    }
    fn input(&self, bytes: &[u8]) -> Result<(), String> {
        let mut writer = self.writer.lock().unwrap();
        writer.write_all(bytes).and_then(|_| writer.flush()).map_err(|e| e.to_string())
    }
    fn resize(&self, rows: u16, cols: u16) -> Result<(), String> {
        if let Some(master)=self.master.lock().unwrap().as_ref() {
            master.resize(size(rows,cols)?).map_err(|e|e.to_string())?;
        }
        Ok(())
    }

    fn cancel(&self) -> Result<(),String> {
        let mut child=self.child.lock().unwrap();
        if child.try_wait().map_err(|e|e.to_string())?.is_some() {return Ok(());}
        #[cfg(windows)]
        self.job.lock().unwrap().take();
        #[cfg(unix)]
        if let Some(pid)=child.process_id() {
            // portable-pty creates a fresh session for the slave.
            if unsafe {libc::kill(-(pid as i32),libc::SIGKILL)} != 0 {
                child.kill().map_err(|e|e.to_string())?;
            }
        }
        self.cancelled.store(true,Ordering::Release);
        Ok(())
    }

    fn stop(&self) {
        let (lock, ready) = &*self.output;
        {
            let mut output = lock.lock().unwrap();
            if output.closed {return;}
            output.closed = true;
        }
        ready.notify_all();
        if self.slot!="shell" {let _=self.cancel();}
        let mut child = self.child.lock().unwrap();
        // PTY handles close when Shell drops, tearing down the attached session.
        if !matches!(child.try_wait(), Ok(Some(_))) {
            let _ = child.kill();
        }
        // Don't wait forever if a platform kill fails. The PTY is closed on
        // drop, and the reader keeps draining its final output.
        for _ in 0..30 {
            if matches!(child.try_wait(), Ok(Some(_))) {break;}
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
}

impl Drop for Shell {
    fn drop(&mut self) { self.stop(); }
}

// Keys include an independent generation; delayed calls from a closed panel
// cannot affect a newly opened terminal, even for the same chat.
#[derive(Default)]
pub struct Terminals {
    next: AtomicU64,
    entries: Mutex<HashMap<String, (String, Arc<Shell>)>>,
}

impl Terminals {
    pub async fn shutdown(&self) {
        let shells: Vec<_> = self.entries.lock().unwrap().drain().map(|(_, (_, shell))| shell).collect();
        let _ = tokio::task::spawn_blocking(move || {
            for shell in shells {shell.stop();}
        }).await;
    }
}

// Bind a chat task to its session. Project Hub and new chats use the
// same local directory grant as file browsing.
async fn project_cwd(state: &AppState,owner: &str,token: Option<String>,expected: Option<String>) -> Result<PathBuf,String> {
    let cwd=if let Some(project)=owner.strip_prefix("project:") {
        let root=super::project_files::project_path(&token.ok_or("请先打开项目目录")?,"")?;
        let requested=PathBuf::from(project);
        if requested.canonicalize().ok().as_ref()!=Some(&root) {return Err("项目授权与工作目录不符".into());}
        requested
    } else {
        state.agent_sessions.read().await.iter().find(|s|s.id==owner)
            .map(|s|PathBuf::from(&s.cwd)).ok_or("对话不存在")?
    };
    if !cwd.is_absolute() || !cwd.is_dir() {return Err("没有可用的本地项目目录".into());}
    if expected.is_some_and(|path|Path::new(&path)!=cwd) {return Err("工作目录已切换，请重试".into());}
    Ok(cwd)
}

#[tauri::command]
pub async fn project_terminal_commands(state: State<'_,AppState>,session_id:String,token:Option<String>,project:String) -> Result<ProjectCommands,String> {
    let cwd=project_cwd(&state,&session_id,token,Some(project)).await?;
    tokio::task::spawn_blocking(move ||tasks::detect(&cwd)).await.map_err(|e|e.to_string())
}

#[tauri::command]
pub async fn project_terminal_open(state: State<'_, AppState>, terminals: State<'_, Terminals>,
    session_id: String, rows: u16, cols: u16, command:Option<String>,kind:Option<String>,
    token:Option<String>,project:Option<String>) -> Result<Opened, String> {
    let cwd=project_cwd(&state,&session_id,token,project).await?;
    let slot=kind.unwrap_or_else(||"shell".to_owned());
    match (slot.as_str(),command.as_deref()) {
        ("shell",None)=>(),
        ("run"|"build"|"test"|"debug",Some(cmd)) if !cmd.trim().is_empty()=>(),
        _=>return Err("任务类型或命令无效".into()),
    }
    let shell=tokio::task::spawn_blocking(move || Shell::open(cwd,rows,cols,command,slot)).await.map_err(|e|e.to_string())??;
    let terminal_id = terminals.next.fetch_add(1, Ordering::Relaxed).to_string();
    let cwd = shell.cwd.to_string_lossy().into_owned();
    let previous = {
        let mut entries = terminals.entries.lock().unwrap();
        // A refreshed webview may have lost its previous terminal ID.
        let previous = entries.iter().find(|(_, (owner, old))| owner == &session_id && old.slot==shell.slot).map(|(id, _)| id.clone());
        let previous = previous.and_then(|id| entries.remove(&id)).map(|(_, shell)| shell);
        entries.insert(terminal_id.clone(), (session_id, Arc::new(shell)));
        previous
    };
    if let Some(old) = previous {let _ = tokio::task::spawn_blocking(move || old.stop()).await;}
    Ok(Opened {terminal_id, cwd})
}

#[tauri::command]
pub async fn project_terminal_action(terminals: State<'_, Terminals>, session_id: String, terminal_id: String,
    action: String, data: Option<String>, rows: Option<u16>, cols: Option<u16>) -> Result<serde_json::Value, String> {
    let shell = {
        let mut entries = terminals.entries.lock().unwrap();
        let (owner, shell) = entries.get(&terminal_id).ok_or("终端已关闭")?;
        if owner != &session_id {return Err("终端不属于该对话".into());}
        let shell = shell.clone();
        if action == "close" {entries.remove(&terminal_id);}
        shell
    };
    tokio::task::spawn_blocking(move || {
        match action.as_str() {
            "read" => return serde_json::to_value(shell.read()).map_err(|e| e.to_string()),
            "input" => shell.input(&STANDARD.decode(data.unwrap_or_default()).map_err(|e| e.to_string())?)?,
            "cancel" if shell.slot!="shell"=>shell.cancel()?,
            "interrupt" => shell.input(b"\x03")?,
            "resize" => shell.resize(rows.ok_or("缺少行数")?, cols.ok_or("缺少列数")?)?,
            "close" => shell.stop(),
            _ => return Err("未知终端操作".into()),
        }
        Ok(serde_json::Value::Null)
    }).await.map_err(|e| e.to_string())?
}
