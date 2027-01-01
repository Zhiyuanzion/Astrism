//! Duplex JSON-lines transport. A process belongs to one installation only.
//! No shared ABI, automatic replay of failed calls or request deadline.
use super::{Host, Registration, Reply};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::{Child, Command},
    sync::{mpsc, watch},
    task::{AbortHandle, JoinSet},
};

type Writer = mpsc::UnboundedSender<Value>;
type Pending = Arc<Mutex<HashMap<u64, mpsc::UnboundedSender<Reply>>>>;

#[derive(Clone)]
pub struct Progress {
    writer: Writer,
    id: u64,
}
impl Progress {
    pub fn send(&self, value: Value) -> Result<(), String> {
        self.writer
            .send(json!({"id":self.id,"event":value}))
            .map_err(|_| "插件已退出".into())
    }
}

struct Request<'a> {
    pipe: &'a Pipe,
    id: u64,
}
impl Drop for Request<'_> {
    fn drop(&mut self) {
        if self.pipe.pending.lock().unwrap().remove(&self.id).is_some() {
            let _ = self
                .pipe
                .tx
                .send(json!({"method":"cancel","params":{"id":self.id}}));
        }
    }
}

pub(super) struct Pipe {
    tx: Writer,
    pending: Pending,
    next: AtomicU64,
    stopped: watch::Sender<bool>,
}
impl Drop for Pipe {
    fn drop(&mut self) {
        self.stopped.send_replace(true);
    }
}

pub(super) fn program_path(base: &Path, backend: &Value) -> Result<PathBuf, String> {
    let rel = backend["program"].as_str().ok_or("缺少 backend.program")?;
    if !super::relative(rel) {
        return Err("后端入口必须位于插件包内".into());
    }
    let mut path = base.join(rel);
    if cfg!(windows) && backend.get("runtime").is_none() && path.extension().is_none() {
        path.set_extension("exe");
    }
    Ok(path)
}

fn launch(reg: &Registration) -> Result<Command, String> {
    let backend = &reg.manifest["backend"];
    let path = program_path(&reg.dir, backend)?
        .canonicalize()
        .map_err(|e| format!("插件 {} 后端不可用: {e}", reg.id()))?;
    let base = reg.dir.canonicalize().map_err(|e| e.to_string())?;
    if !path.is_file() || !path.starts_with(&base) {
        return Err("插件入口越过包目录".into());
    }
    let mut cmd = match backend.get("runtime").and_then(Value::as_str) {
        None => Command::new(path),
        Some(runtime) => {
            let mut cmd = Command::new(match runtime {
                "node" => "node",
                "python" if !cfg!(windows) => "python3",
                "python" => "python",
                "sh" => "sh",
                "powershell" if cfg!(windows) => "powershell.exe",
                "powershell" => "pwsh",
                _ => return Err(format!("未知脚本运行环境 {runtime}")),
            });
            if runtime == "powershell" {
                cmd.args(["-NoProfile", "-File"]);
            }
            // Rust canonicalize returns a verbatim Windows path (\\?\\C:\\...).
            // Script interpreters such as Node can fail resolving that prefix.
            // The checked entry is relative to the package working directory.
            let entry = path.strip_prefix(&base).map_err(|e| e.to_string())?;
            cmd.arg(Path::new(".").join(entry));
            cmd
        }
    };
    for arg in backend["args"].as_array().into_iter().flatten() {
        cmd.arg(arg.as_str().ok_or("无效的插件启动参数")?);
    }
    cmd.current_dir(&reg.dir)
        .env_remove("ASTRISM_MCP_TOKEN")
        .env_remove("ASTRISM_MCP_URL")
        .env_remove("ASTRISM_SESSION_ID")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);
    Ok(cmd)
}

fn response(mut msg: Value) -> Reply {
    if let Some(err) = msg.get("error").filter(|v| !v.is_null()) {
        Err(err
            .as_str()
            .or_else(|| err["message"].as_str())
            .map(str::to_owned)
            .unwrap_or_else(|| err.to_string()))
    } else {
        msg.get_mut("result")
            .map(Value::take)
            .ok_or_else(|| "插件回复缺少 result".into())
    }
}
pub(super) async fn oneshot(reg: &Registration, method: &str, params: Value) -> Reply {
    let mut child = launch(reg)?
        .spawn()
        .map_err(|e| format!("启动 {} 失败: {e}", reg.id()))?;
    let mut data =
        serde_json::to_vec(&json!({"id":1,"method":method,"params":params,"settings":reg.config}))
            .map_err(|e| e.to_string())?;
    data.push(b'\n');
    let mut input = child.stdin.take().unwrap();
    let write = async move {
        input.write_all(&data).await?;
        drop(input);
        Ok::<_, std::io::Error>(())
    };
    let (_, output) =
        tokio::try_join!(write, child.wait_with_output()).map_err(|e| e.to_string())?;
    let result = serde_json::from_slice::<Value>(&output.stdout);
    if !output.status.success() && !result.as_ref().is_ok_and(|v| v.get("error").is_some()) {
        return Err(format!("插件 {} 退出: {}", reg.id(), output.status));
    }
    response(result.map_err(|e| format!("插件没有返回有效 JSON: {e}"))?)
}

impl Pipe {
    pub(super) fn open(reg: &Registration, host: Host) -> Result<Arc<Self>, String> {
        let child = launch(reg)?
            .spawn()
            .map_err(|e| format!("启动 {} 失败: {e}", reg.id()))?;
        let (tx, rx) = mpsc::unbounded_channel();
        let pending = Pending::default();
        let (stopped, mut stop) = watch::channel(false);
        let id = reg.id().to_owned();
        let generation = reg.generation;
        let pipe = Arc::new(Self {
            tx: tx.clone(),
            pending: pending.clone(),
            next: AtomicU64::new(1),
            stopped,
        });
        let mut revoked = reg.revoked.subscribe();
        let ended = pipe.stopped.clone();
        super::io().spawn(async move {
            let result = tokio::select! {
                biased;
                _=revoked.wait_for(|v|*v)=>Err(format!("插件 {id} 已停用或更新")),
                _=stop.wait_for(|v|*v)=>Err(format!("插件 {id} 已停止")),
                result=serve(child,tx,rx,pending.clone(),&id,generation,host)=>result,
            };
            ended.send_replace(true);
            let reason = result.err().unwrap_or_else(|| format!("插件 {id} 已退出"));
            for (_, sender) in pending.lock().unwrap().drain() {
                let _ = sender.send(Err(reason.clone()));
            }
        });
        Ok(pipe)
    }
    pub(super) fn alive(&self) -> bool {
        !*self.stopped.borrow() && !self.tx.is_closed()
    }
    pub(super) fn notify(&self, method: &str, params: Value) {
        let _ = self.tx.send(json!({"method":method,"params":params}));
    }
    pub(super) async fn request(
        &self,
        method: &str,
        params: Value,
        mut progress: impl FnMut(Value),
    ) -> Reply {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (tx, mut rx) = mpsc::unbounded_channel();
        self.pending.lock().unwrap().insert(id, tx);
        let _guard = Request { pipe: self, id };
        if !self.alive() {
            return Err("插件进程已退出".into());
        }
        self.tx
            .send(json!({"id":id,"method":method,"params":params}))
            .map_err(|_| "插件进程已断开")?;
        while let Some(msg) = rx.recv().await {
            let mut msg = msg?;
            if let Some(event) = msg.get_mut("event") {
                progress(event.take());
            } else {
                return response(msg);
            }
        }
        Err("插件未返回结果".into())
    }
}

async fn serve(
    mut child: Child,
    tx: Writer,
    mut rx: mpsc::UnboundedReceiver<Value>,
    pending: Pending,
    plugin: &str,
    generation: u64,
    host: Host,
) -> Result<(), String> {
    let mut input = child.stdin.take().unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap()).lines();
    let write = async move {
        while let Some(msg) = rx.recv().await {
            let mut data = serde_json::to_vec(&msg).map_err(|e| e.to_string())?;
            data.push(b'\n');
            input
                .write_all(&data)
                .await
                .map_err(|e| format!("插件输入已关闭: {e}"))?;
        }
        Ok(())
    };
    tokio::pin!(write);
    let mut callbacks = JoinSet::new();
    let mut running = HashMap::<u64, AbortHandle>::new();
    loop {
        let line = tokio::select! {
            result=&mut write=>return result,
            line=output.next_line()=>line.map_err(|e|e.to_string())?,
            Some(joined)=callbacks.join_next(), if !callbacks.is_empty()=>{
                match joined{
                    Ok(Some(id))=>{running.remove(&id);}
                    Err(e) if !e.is_cancelled()=>{
                        if let Some(id)=running.iter().find_map(|(&id,h)|(h.id()==e.id()).then_some(id)){
                            running.remove(&id);
                            let _=tx.send(json!({"id":id,"error":e.to_string()}));
                        }
                    }
                    _=>{}
                }
                continue;
            }
        };
        let Some(line) = line else {
            return Err(format!("插件 {plugin} 关闭了输出"));
        };
        let mut msg: Value =
            serde_json::from_str(&line).map_err(|e| format!("插件 {plugin} 返回无效 JSON: {e}"))?;
        let id = msg["id"].as_u64();
        if let Some(method) = msg["method"].as_str().map(str::to_owned) {
            let params = msg["params"].take();
            if method == "cancel" {
                if let Some(task) = params["id"].as_u64().and_then(|id| running.remove(&id)) {
                    task.abort();
                }
                continue;
            }
            let tx = tx.clone();
            let callback = host.clone();
            let plugin = plugin.to_owned();
            let task = callbacks.spawn(async move {
                let progress = Progress {
                    writer: tx.clone(),
                    id: id.unwrap_or_default(),
                };
                let result = callback(plugin, generation, method, params, progress).await;
                if let Some(id) = id {
                    let reply = match result {
                        Ok(value) => json!({"id":id,"result":value}),
                        Err(error) => json!({"id":id,"error":error}),
                    };
                    let _ = tx.send(reply);
                } else if let Err(e) = result {
                    eprintln!("{e}");
                }
                id
            });
            if let Some(id) = id {
                running.insert(id, task);
            }
        } else if let Some(id) = id {
            let mut map = pending.lock().unwrap();
            let to = if msg.get("event").is_some() {
                map.get(&id).cloned()
            } else {
                map.remove(&id)
            };
            if let Some(to) = to {
                let _ = to.send(Ok(msg));
            }
        } else {
            return Err(format!("插件 {plugin} 回复缺少 id"));
        }
    }
}
