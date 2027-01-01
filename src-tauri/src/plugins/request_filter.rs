//! Transform only the transport copy. Packages own their implementation and per-turn
//! mappings; conversation history and upstream private context are never edited.
use super::{ChatCompletionTurn, DeltaSink};
use crate::{commands::agent_engine::TraceHandle, models::AppState};
use astrism_plugin_host::Registration;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use futures_util::future::BoxFuture;
use ring::rand::{SecureRandom, SystemRandom};
use serde_json::{json, Value};
use std::{sync::Arc, time::Instant};
use tokio::sync::Mutex;

const SERVICE: &str = "request.transform";
pub(crate) struct Turn {
    worker: Arc<Registration>,
    id: String,
}
impl Turn {
    async fn call(&self, op: &str, mut p: Value) -> Result<Value, String> {
        p["op"] = json!(op);
        p["turn"] = json!(&self.id);
        self.worker
            .call("service", json!({"service":SERVICE,"params":p}))
            .await
    }
    async fn start(
        state: &AppState,
        messages: &mut Vec<Value>,
        tools: &mut Option<Vec<Value>>,
        trace: Option<&TraceHandle>,
    ) -> Result<Option<Self>, String> {
        let Some(worker) = state.package_registry.service(SERVICE) else {
            return Ok(None);
        };
        let start = Instant::now();
        // The handle authorizes restoring this request; don't reuse a session ID.
        let mut nonce = [0u8; 24];
        SystemRandom::new()
            .fill(&mut nonce)
            .map_err(|_| "Cannot create request handle")?;
        let turn = Self {
            worker,
            id: URL_SAFE_NO_PAD.encode(nonce),
        };
        let mut result = turn
            .call(
                "prepare",
                json!({"messages":std::mem::take(messages),"tools":tools.take()}),
            )
            .await?;
        let hits = result["hits"]
            .as_u64()
            .ok_or("Missing request transform count")? as usize;
        *messages = serde_json::from_value(result["messages"].take()).map_err(|e| e.to_string())?;
        *tools = serde_json::from_value(result["tools"].take()).map_err(|e| e.to_string())?;
        if let Some(trace) = trace {
            trace.model_request_masking(hits, Some(start.elapsed().as_millis() as u64));
        }
        Ok((hits != 0).then_some(turn))
    }
    pub(crate) async fn restore(&self, text: &str) -> Result<String, String> {
        let value = self.call("restore", json!({"value":text})).await?;
        value
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| "Invalid transformed reply".into())
    }
    pub(crate) async fn restore_external(&self, mut result: Value) -> Result<Value, String> {
        for key in ["reply", "thinking_text", "reasoning_content"] {
            if let Some(s) = result[key].as_str() {
                result[key] = json!(self.restore(s).await?);
            }
        }
        Ok(result)
    }
}
impl Drop for Turn {
    fn drop(&mut self) {
        let worker = self.worker.clone();
        let id = self.id.clone();
        if let Ok(rt) = tokio::runtime::Handle::try_current() {
            rt.spawn(async move {
                let _ = worker
                    .call(
                        "service",
                        json!({"service":SERVICE,"params":{"op":"release","turn":id}}),
                    )
                    .await;
            });
        }
    }
}
/// At external CLI/ACP boundaries only Astrism-owned textual inputs are visible.
pub(crate) async fn external(
    state: &AppState,
    prompt: &mut String,
    system: &mut Option<String>,
    context: &mut Option<String>,
    trace: Option<&TraceHandle>,
) -> Result<Option<Turn>, String> {
    if state.package_registry.service(SERVICE).is_none() {
        return Ok(None);
    }
    let mut messages = vec![
        json!({"role":"user","content":prompt}),
        json!({"role":"system","content":system}),
        json!({"role":"system","content":context}),
    ];
    let turn = Turn::start(state, &mut messages, &mut None, trace).await?;
    if let [p, s, c] = messages.as_slice() {
        *prompt = p["content"]
            .as_str()
            .ok_or("Missing transformed prompt")?
            .into();
        *system = serde_json::from_value(s["content"].clone()).map_err(|e| e.to_string())?;
        *context = serde_json::from_value(c["content"].clone()).map_err(|e| e.to_string())?;
    } else {
        return Err("Invalid transformed prompt".into());
    }
    Ok(turn)
}

struct Sink<'a> {
    sink: &'a dyn DeltaSink,
    turn: &'a Turn,
    accum: Mutex<String>,
    err: Mutex<Option<String>>,
}
impl Sink<'_> {
    async fn push(&self, stream: &str, text: &str, flush: bool) {
        if self.err.lock().await.is_some() {
            return;
        }
        match self
            .turn
            .call("delta", json!({"stream":stream,"text":text,"flush":flush}))
            .await
        {
            Ok(v) => match v.as_str() {
                Some("") => {}
                Some(s) if stream == "thinking" => self.sink.emit_thinking(s).await,
                Some(s) => {
                    let mut accum = self.accum.lock().await;
                    accum.push_str(s);
                    self.sink.emit(s, &accum).await;
                }
                None => *self.err.lock().await = Some("Invalid transformed stream".into()),
            },
            Err(e) => *self.err.lock().await = Some(e),
        }
    }
}
impl DeltaSink for Sink<'_> {
    fn trace(&self) -> Option<&TraceHandle> {
        self.sink.trace()
    }
    fn request(&self, p: &serde_json::Map<String, Value>) {
        self.sink.request(p)
    }
    fn require_complete(&self) -> bool {
        self.sink.require_complete()
    }
    fn source(&self) -> (&str, Option<&str>) {
        self.sink.source()
    }
    fn emit<'a>(&'a self, d: &'a str, _: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(self.push("text", d, false))
    }
    fn emit_thinking<'a>(&'a self, d: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(self.push("thinking", d, false))
    }
}
pub(super) async fn direct(
    state: &AppState,
    route: &super::gateway::Endpoint,
    model: &str,
    effort: Option<&str>,
    mut messages: Vec<Value>,
    tools: Option<&[Value]>,
    sink: &dyn DeltaSink,
) -> Result<(ChatCompletionTurn, super::gateway::TurnMetrics), String> {
    use super::gateway::stream_chat_with_tools_metered as stream;
    if state.package_registry.service(SERVICE).is_none() {
        return stream(
            &state.http,
            route,
            model,
            effort,
            messages,
            tools,
            None,
            sink,
        )
        .await;
    }
    let mut defs = tools.map(<[Value]>::to_vec);
    let Some(turn) = Turn::start(state, &mut messages, &mut defs, sink.trace()).await? else {
        return stream(
            &state.http,
            route,
            model,
            effort,
            messages,
            defs.as_deref(),
            None,
            sink,
        )
        .await;
    };
    let restoring = Sink {
        sink,
        turn: &turn,
        accum: Mutex::default(),
        err: Mutex::default(),
    };
    let (mut out, metrics) = stream(
        &state.http,
        route,
        model,
        effort,
        messages,
        defs.as_deref(),
        None,
        &restoring,
    )
    .await?;
    restoring.push("text", "", true).await;
    restoring.push("thinking", "", true).await;
    if let Some(err) = restoring.err.lock().await.take() {
        return Err(err);
    }
    out.content = turn.restore(&out.content).await?;
    out.reasoning_content = turn.restore(&out.reasoning_content).await?;
    for call in &mut out.tool_calls {
        call.arguments = turn.restore(&call.arguments).await?;
    }
    Ok((out, metrics))
}
