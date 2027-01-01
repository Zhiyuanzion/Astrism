//! Optional SDK for Astrism's duplex JSON-lines protocol. No desktop dependency.
//! stdout carries the protocol. Use stderr for diagnostic output.
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    future::Future,
    io::Write,
    sync::{
        atomic::{AtomicU64, Ordering},
        LazyLock, Mutex,
    },
};
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    sync::mpsc,
    task::JoinSet,
};

pub type Reply = Result<Value, String>;
type Pending = HashMap<u64, mpsc::UnboundedSender<Value>>;
static PENDING: LazyLock<Mutex<Pending>> = LazyLock::new(Mutex::default);
static NEXT: AtomicU64 = AtomicU64::new(1);
tokio::task_local! {static REQUEST:u64;}

fn send(value: Value) -> Result<(), String> {
    let mut line = serde_json::to_vec(&value).map_err(|e| e.to_string())?;
    line.push(b'\n');
    let mut out = std::io::stdout().lock();
    out.write_all(&line)
        .and_then(|_| out.flush())
        .map_err(|e| e.to_string())
}
pub fn emit(event: &str, payload: Value) -> Result<(), String> {
    notify("emit", json!({"event":event,"payload":payload}))
}
pub fn notify(method: &str, params: Value) -> Result<(), String> {
    send(json!({"method":method,"params":params,"parent":REQUEST.try_with(|id|*id).ok()}))
}
pub fn progress(event: Value) -> Result<(), String> {
    let id = REQUEST
        .try_with(|id| *id)
        .map_err(|_| "No active plugin request")?;
    send(json!({"id":id,"event":event}))
}
struct Callback {
    id: u64,
    done: bool,
}
impl Drop for Callback {
    fn drop(&mut self) {
        PENDING.lock().unwrap().remove(&self.id);
        if !self.done {
            let _ = send(json!({"method":"cancel","params":{"id":self.id}}));
        }
    }
}
pub async fn host(method: &str, params: Value) -> Reply {
    host_stream(method, params, |_| {}).await
}
pub async fn host_stream(method: &str, params: Value, mut event: impl FnMut(Value)) -> Reply {
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let (tx, mut rx) = mpsc::unbounded_channel();
    PENDING.lock().unwrap().insert(id, tx);
    let mut guard = Callback { id, done: false };
    send(json!({"id":id,"method":method,"params":params,"parent":REQUEST.try_with(|id|*id).ok()}))?;
    while let Some(mut response) = rx.recv().await {
        if let Some(value) = response.get_mut("event") {
            event(value.take());
            continue;
        }
        guard.done = true;
        return if let Some(error) = response.get("error") {
            Err(error
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| error.to_string()))
        } else {
            response
                .get_mut("result")
                .map(Value::take)
                .ok_or_else(|| "Missing host result".into())
        };
    }
    Err("Host disconnected".into())
}

/// Process calls concurrently so a plugin can receive replies and cancellation
/// while waiting for an agent or model. Stdin EOF shuts down the whole service.
pub async fn run<F, Fut>(handler: F)
where
    F: Fn(String, Value) -> Fut + Copy + Send + Sync + 'static,
    Fut: Future<Output = Reply> + Send + 'static,
{
    let mut input = BufReader::new(tokio::io::stdin()).lines();
    let mut tasks = JoinSet::new();
    let mut running = HashMap::<u64, tokio::task::AbortHandle>::new();
    loop {
        let line = tokio::select! {
            line=input.next_line()=>match line{Ok(Some(s))=>s,_=>break},
            Some(joined)=tasks.join_next(),if !tasks.is_empty()=>{
                match joined{
                    Ok(Some(id))=>{running.remove(&id);}
                    Err(e) if !e.is_cancelled()=>{
                        if let Some(id)=running.iter().find_map(|(&id,h)|(h.id()==e.id()).then_some(id)){
                            running.remove(&id);let _=send(json!({"id":id,"error":e.to_string()}));
                        }
                    }
                    _=>{}
                }
                continue;
            }
        };
        let Ok(mut message) = serde_json::from_str::<Value>(&line) else {
            break;
        };
        let id = message["id"].as_u64();
        let Some(method) = message["method"].as_str().map(str::to_owned) else {
            if let Some(id) = id {
                if let Some(tx) = PENDING.lock().unwrap().get(&id) {
                    let _ = tx.send(message);
                }
            }
            continue;
        };
        let params = message["params"].take();
        if method == "cancel" {
            if let Some(handle) = params["id"].as_u64().and_then(|id| running.remove(&id)) {
                handle.abort();
            }
            continue;
        }
        let task = tasks.spawn(async move {
            if let Some(id) = id {
                let response = match REQUEST.scope(id, handler(method, params)).await {
                    Ok(value) => json!({"id":id,"result":value}),
                    Err(error) => json!({"id":id,"error":error}),
                };
                let _ = send(response);
            } else if let Err(error) = handler(method, params).await {
                eprintln!("{error}");
            }
            id
        });
        if let Some(id) = id {
            running.insert(id, task);
        }
    }
    tasks.abort_all();
    PENDING.lock().unwrap().clear();
}

pub mod workspace_path;pub mod envelope;
