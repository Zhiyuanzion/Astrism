//! Optional direct and relayed mobile companion. The desktop remains the only Agent host.
mod relay;
use crate::{
    commands::{approvals, aureole_agent::user_input, herdr, run_control},
    models::AppState,
};
use axum::{
    extract::{Path, Query, State},
    http::{header, HeaderMap, StatusCode},
    middleware::{self, Next},
    response::{
        sse::{Event, KeepAlive, Sse},
        IntoResponse, Response,
    },
    routing::{get, post},
    Json, Router,
};
use futures_util::stream;
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashMap},
    convert::Infallible,
    net::{IpAddr, SocketAddr},
    sync::Arc,
};
use tauri::{AppHandle, Emitter, EventId, Listener, Manager};
use tokio::sync::{broadcast, watch, Mutex};

#[derive(Clone, Serialize, Deserialize)]
pub struct Project {
    path: String,
    name: String,
}

#[derive(Default)]
pub struct RemoteHost {
    running: Mutex<Option<Running>>,
    projects: Arc<Mutex<Vec<Project>>>,
}

struct Running {
    address: SocketAddr,
    token: String,
    stop: watch::Sender<bool>,
    listeners: Vec<EventId>,
    task: tauri::async_runtime::JoinHandle<()>,
    bridge: Bridge,
    relay: Option<relay::Relay>,
}

#[derive(Clone)]
struct Bridge {
    app: AppHandle,
    token: Arc<str>,
    events: broadcast::Sender<Value>,
    stop: watch::Receiver<bool>,
    projects: Arc<Mutex<Vec<Project>>>,
}

#[derive(Serialize)]
pub struct Status {
    address: Option<String>,
    token: Option<String>,
    interfaces: Vec<String>,
    relay: Option<relay::RelayStatus>,
}

fn addresses() -> Vec<String> {
    let mut rows: Vec<_> = if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .map(|i| i.ip())
        .filter(|ip| !ip.is_unspecified() && !ip.is_loopback() && !ip.is_multicast())
        .filter(|ip| !matches!(ip, IpAddr::V6(v) if v.is_unicast_link_local()))
        .map(|ip| ip.to_string())
        .collect();
    rows.sort();
    rows.dedup();
    rows.insert(0, "127.0.0.1".into());
    rows
}

fn status(running: &Option<Running>) -> Status {
    Status {
        address: running.as_ref().map(|r| r.address.to_string()),
        token: running.as_ref().map(|r| r.token.clone()),
        interfaces: addresses(),
        relay: running.as_ref().and_then(|r|r.relay.as_ref()).map(|r|r.status()),
    }
}

fn random_token() -> Result<String, String> {
    let mut bytes = [0u8; 32];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| "Unable to generate pairing key")?;
    use base64::Engine;
    Ok(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes))
}

#[tauri::command]
pub async fn remote_status(host: tauri::State<'_, RemoteHost>) -> Result<Status, String> {
    let running = host.running.lock().await;
    Ok(status(&running))
}

#[tauri::command]
pub async fn remote_set_projects(
    host: tauri::State<'_, RemoteHost>,
    projects: Vec<Project>,
) -> Result<(), String> {
    *host.projects.lock().await = projects;
    Ok(())
}

#[tauri::command]
pub async fn remote_start(
    app: AppHandle,
    host: tauri::State<'_, RemoteHost>,
    address: String,
    port: u16,
) -> Result<Status, String> {
    let mut running = host.running.lock().await;
    if running.is_some() {
        return Ok(status(&running));
    }
    let ip: IpAddr = address.parse().map_err(|_| "Enter a local IP address")?;
    let listener = tokio::net::TcpListener::bind(SocketAddr::new(ip, port))
        .await
        .map_err(|e| e.to_string())?;
    let address = listener.local_addr().map_err(|e| e.to_string())?;
    let token = random_token()?;
    let (events, _) = broadcast::channel(512);
    let (stop, stop_rx) = watch::channel(false);
    let bridge = Bridge {
        app: app.clone(),
        token: Arc::from(token.as_str()),
        events: events.clone(),
        stop: stop_rx.clone(),
        projects: host.projects.clone(),
    };
    let mut listeners = Vec::new();
    for name in [
        "herdr-log",
        "herdr-turn-start",
        "herdr-turn-end",
        "herdr-approvals",
        "herdr-session-bound",
        "aureole-user-input",
    ] {
        let tx = events.clone();
        listeners.push(app.listen(name, move |event| {
            let payload: Value = serde_json::from_str(event.payload()).unwrap_or(Value::Null);
            // Only conversation display events cross the bridge, never raw provider payloads.
            let payload = if name == "herdr-log" {
                json!({"session_id":payload["session_id"],"kind":payload["kind"],"content":payload["content"],
                    "raw":{"delta":payload["raw"]["delta"],"complete":payload["raw"]["complete"],"itemId":payload["raw"]["itemId"]}})
            } else { payload };
            let _ = tx.send(json!({"event":name,"payload":payload}));
        }));
    }
    let http_bridge=bridge.clone();
    let task = tauri::async_runtime::spawn(async move {
        let mut shutdown = stop_rx;
        let _ = axum::serve(listener, router(http_bridge))
            .with_graceful_shutdown(async move {
                let _ = shutdown.wait_for(|v| *v).await;
            })
            .await;
    });
    *running = Some(Running {
        address,
        token,
        stop,
        listeners,
        task,
        bridge,
        relay: None,
    });
    Ok(status(&running))
}

#[tauri::command]
pub async fn remote_stop(
    app: AppHandle,
    host: tauri::State<'_, RemoteHost>,
) -> Result<Status, String> {
    let mut running = host.running.lock().await;
    if let Some(r) = running.take() {
        let _ = r.stop.send(true);
        for id in r.listeners {
            app.unlisten(id);
        }
        // Revokes this pairing without cancelling Agent turns started by the phone.
        if let Some(relay)=r.relay { relay.task.abort(); }
        r.task.abort();
    }
    Ok(status(&running))
}

#[tauri::command]
pub async fn remote_relay_start(app:AppHandle,host:tauri::State<'_,RemoteHost>,url:String,host_key:String)->Result<Status,String>{
    relay::validate_config(&url,&host_key)?;
    // Only start an internal loopback listener if no direct connection is active.
    if host.running.lock().await.is_none(){
        remote_start(app,host.clone(),"127.0.0.1".into(),0).await?;
    }
    let mut running=host.running.lock().await;
    let r=running.as_mut().ok_or("Remote service is not running")?;
    if r.relay.is_none(){r.relay=Some(relay::launch(&url,host_key,r.bridge.clone())?);}
    Ok(status(&running))
}

#[tauri::command]
pub async fn remote_relay_stop(host:tauri::State<'_,RemoteHost>)->Result<Status,String>{
    let mut running=host.running.lock().await;
    if let Some(r)=running.as_mut(){if let Some(relay)=r.relay.take(){relay.task.abort();}}
    Ok(status(&running))
}

type ApiResult = Result<Json<Value>, (StatusCode, Json<Value>)>;
fn error(code: StatusCode, message: impl Into<String>) -> (StatusCode, Json<Value>) {
    (code, Json(json!({"error":message.into()})))
}
fn result<T: Serialize>(r: Result<T, String>) -> ApiResult {
    r.map(|v| Json(json!(v)))
        .map_err(|e| error(StatusCode::BAD_REQUEST, e))
}

fn authorized(headers: &HeaderMap, token: &str) -> bool {
    let Some(key) = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
    else {
        return false;
    };
    let mac = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, token.as_bytes());
    let expected = ring::hmac::sign(&mac, token.as_bytes());
    ring::hmac::verify(&mac, key.as_bytes(), expected.as_ref()).is_ok()
}

#[derive(Clone)]
struct Pairing {
    token: Arc<str>,
    stop: watch::Receiver<bool>,
}
async fn authenticate(
    State(b): State<Pairing>,
    req: axum::extract::Request,
    next: Next,
) -> Response {
    if *b.stop.borrow() || !authorized(req.headers(), &b.token) {
        return error(
            StatusCode::UNAUTHORIZED,
            "Pair with Astrism on your desktop",
        )
        .into_response();
    }
    let mut response = next.run(req).await;
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
    response
}
fn asset(content_type: &'static str, bytes: &'static [u8]) -> Response {
    let mut response = (
        [
            (header::CONTENT_TYPE, content_type),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        bytes,
    )
        .into_response();
    response.headers_mut().insert(header::CONTENT_SECURITY_POLICY, "default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self'; connect-src 'self'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'".parse().unwrap());
    response
        .headers_mut()
        .insert(header::X_CONTENT_TYPE_OPTIONS, "nosniff".parse().unwrap());
    response
        .headers_mut()
        .insert(header::REFERRER_POLICY, "no-referrer".parse().unwrap());
    response
}
fn router(b: Bridge) -> Router {
    let api = Router::new()
        .route("/api/snapshot", get(snapshot))
        .route("/api/events", get(events))
        .route("/api/agents", get(agents))
        .route("/api/sessions", post(create_session))
        .route("/api/sessions/{id}/history", get(history))
        .route("/api/sessions/{id}/send", post(send))
        .route("/api/sessions/{id}/stop", post(cancel))
        .route("/api/sessions/{id}/steer", post(steer))
        .route("/api/sessions/{id}/diff", post(diff))
        .route("/api/approval", post(approval))
        .route("/api/question", post(question))
        .route_layer(middleware::from_fn_with_state(
            Pairing {
                token: b.token.clone(),
                stop: b.stop.clone(),
            },
            authenticate,
        ));
    Router::new()
        .route("/relay-transport.js", get(|| async { asset("text/javascript; charset=utf-8", include_bytes!("../../remote/relay-transport.js")) }))
        .route(
            "/",
            get(|| async {
                asset(
                    "text/html; charset=utf-8",
                    include_bytes!("../../remote/index.html"),
                )
            }),
        )
        .route(
            "/app.js",
            get(|| async {
                asset(
                    "text/javascript; charset=utf-8",
                    include_bytes!("../../remote/app.js"),
                )
            }),
        )
        .route(
            "/style.css",
            get(|| async {
                asset(
                    "text/css; charset=utf-8",
                    include_bytes!("../../remote/style.css"),
                )
            }),
        )
        .route(
            "/manifest.webmanifest",
            get(|| async {
                asset(
                    "application/manifest+json",
                    include_bytes!("../../remote/manifest.webmanifest"),
                )
            }),
        )
        .route(
            "/icon.png",
            get(|| async { asset("image/png", include_bytes!("../icons/icon.png")) }),
        )
        .merge(api)
        .with_state(b)
}

async fn events(
    State(b): State<Bridge>,
) -> Sse<impl futures_util::Stream<Item = Result<Event, Infallible>>> {
    let receiver = b.events.subscribe();
    let stream = stream::unfold((receiver, b.stop), |(mut rx, mut stop)| async move {
        if *stop.borrow() {
            return None;
        }
        tokio::select! {
            _ = stop.changed() => None,
            item = rx.recv() => {
                let value = match item {
                    Ok(v) => v,
                    Err(broadcast::error::RecvError::Lagged(_)) => json!({"event":"resync"}),
                    Err(_) => return None,
                };
                Some((Ok(Event::default().data(value.to_string())),(rx,stop)))
            }
        }
    });
    Sse::new(stream).keep_alive(KeepAlive::default())
}

async fn snapshot(State(b): State<Bridge>) -> ApiResult {
    let state = b.app.state::<AppState>();
    let mut sessions = state.agent_sessions.read().await.clone();
    sessions.sort_by_key(|s| std::cmp::Reverse(s.updated_ms));
    let mut projects: BTreeMap<_, _> = b
        .projects
        .lock()
        .await
        .iter()
        .cloned()
        .map(|p| (p.path.clone(), p))
        .collect();
    for session in &sessions {
        projects
            .entry(session.cwd.clone())
            .or_insert_with(|| Project {
                path: session.cwd.clone(),
                name: session
                    .cwd
                    .split(['\\', '/'])
                    .filter(|s| !s.is_empty())
                    .last()
                    .unwrap_or(&session.cwd)
                    .into(),
            });
    }
    let turns = run_control::herdr_running_turns()
        .map_err(|e| error(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    let approvals = approvals::herdr_approvals_pending()
        .map_err(|e| error(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(
        json!({"sessions":sessions,"projects":projects.into_values().collect::<Vec<_>>(),
        "running":turns,"approvals":approvals,"questions":user_input::aureole_user_input_pending()}),
    ))
}
async fn agents(State(b): State<Bridge>) -> ApiResult {
    let state = b.app.state::<AppState>();
    let rows = herdr::list_agent_rows(&state)
        .await
        .map_err(|e| error(StatusCode::BAD_REQUEST, e))?;
    // Avoid sending adapter launch environment, executable paths, or provider configuration.
    let rows: Vec<_> = rows.as_array().into_iter().flatten().filter(|r| r["enabled"] == true && r["available"] == true)
        .map(|r|json!({"agent_type":r["agent_type"],"name":r["name"],"configured_model":r["configured_model"],
            "configured_thinking":r["configured_thinking"]})).collect();
    Ok(Json(json!(rows)))
}
#[derive(Deserialize)]
struct CreateSession {
    cwd: String,
    agent: String,
    model: Option<String>,
    thinking: Option<String>,
}
async fn create_session(State(b): State<Bridge>, Json(req): Json<CreateSession>) -> ApiResult {
    let state = b.app.state::<AppState>();
    let known = b.projects.lock().await.iter().any(|p| p.path == req.cwd)
        || state
            .agent_sessions
            .read()
            .await
            .iter()
            .any(|s| s.cwd == req.cwd);
    if !known {
        return Err(error(StatusCode::BAD_REQUEST, "Choose a desktop project"));
    }
    result(
        herdr::create_agent_session_internal(
            &b.app,
            &state,
            req.agent,
            req.cwd,
            None,
            req.model,
            req.thinking,
        )
        .await,
    )
}
#[derive(Deserialize)]
struct HistoryQuery {
    limit: Option<usize>,
    snapshot_end: Option<u64>,
}
async fn history(
    State(b): State<Bridge>,
    Path(id): Path<String>,
    Query(q): Query<HistoryQuery>,
) -> ApiResult {
    result(
        herdr::herdr_get_chat_transcript(b.app.state::<AppState>(), id, q.limit, q.snapshot_end)
            .await,
    )
}

#[derive(Deserialize)]
struct Prompt {
    prompt: String,
}
async fn send(
    State(b): State<Bridge>,
    Path(id): Path<String>,
    Json(req): Json<Prompt>,
) -> ApiResult {
    if req.prompt.trim().is_empty() {
        return Err(error(StatusCode::BAD_REQUEST, "Empty message"));
    }
    if !b
        .app
        .state::<AppState>()
        .agent_sessions
        .read()
        .await
        .iter()
        .any(|s| s.id == id)
    {
        return Err(error(StatusCode::NOT_FOUND, "Conversation not found"));
    }
    let app = b.app.clone();
    // The turn belongs to the desktop, not to this HTTP request/phone connection.
    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        let response = herdr::send_agent_session_internal(
            &app,
            &state,
            id.clone(),
            req.prompt,
            None,
            None,
            None,
            None,
            None,
        )
        .await;
        let payload = match response {
            Ok(v) => json!({"session_id":id,"reply":v["reply"]}),
            Err(e) => json!({"session_id":id,"error":e}),
        };
        let _ = b
            .events
            .send(json!({"event":"remote-turn-result","payload":payload}));
        let _ = app.emit("remote-turn-finished", &payload);
    });
    Ok(Json(json!({"accepted":true})))
}
#[derive(Deserialize)]
struct RunRequest {
    run_id: String,
}
async fn cancel(Path(id): Path<String>, Json(req): Json<RunRequest>) -> ApiResult {
    result(run_control::herdr_cancel_turn(id, req.run_id))
}
#[derive(Deserialize)]
struct SteerRequest {
    run_id: String,
    text: String,
}
async fn steer(Path(id): Path<String>, Json(req): Json<SteerRequest>) -> ApiResult {
    result(run_control::herdr_steer_turn(id, req.run_id, req.text).await)
}
#[derive(Deserialize)]
struct ApprovalRequest {
    session_id: String,
    key: String,
    allow: bool,
    session: Option<bool>,
}
async fn approval(Json(req): Json<ApprovalRequest>) -> ApiResult {
    result(approvals::herdr_approval_resolve(req.session_id, req.key, req.allow, req.session).await)
}
#[derive(Deserialize)]
struct QuestionRequest {
    call_id: String,
    answers: Option<HashMap<String, Vec<String>>>,
    cancelled: Option<bool>,
}
async fn question(State(b): State<Bridge>, Json(req): Json<QuestionRequest>) -> ApiResult {
    result(user_input::aureole_user_input_resolve(
        b.app,
        req.call_id,
        req.answers,
        req.cancelled,
    ))
}
#[derive(Deserialize)]
struct DiffRequest {
    file: Option<String>,
    scope: Option<String>,
    expected: Option<crate::review_git::Version>,
}
async fn diff(
    State(b): State<Bridge>,
    Path(id): Path<String>,
    Json(req): Json<DiffRequest>,
) -> ApiResult {
    let state = b.app.state::<AppState>();
    let cwd = state
        .agent_sessions
        .read()
        .await
        .iter()
        .find(|s| s.id == id)
        .map(|s| s.cwd.clone())
        .ok_or_else(|| error(StatusCode::NOT_FOUND, "Conversation not found"))?;
    let action = if req.file.is_some() { "diff" } else { "state" };
    result(
        crate::worktrees::hub_review(
            state,
            cwd,
            action.into(),
            req.expected,
            None,
            req.scope,
            req.file,
            None,
            None,
            None,
        )
        .await,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn paired_http_requests_and_revocation() {
        let token = random_token().unwrap();
        let (stop, rx) = watch::channel(false);
        let pairing = Pairing {
            token: Arc::from(token.as_str()),
            stop: rx,
        };
        let router = Router::new()
            .route(
                "/api/snapshot",
                get(|| async { Json(json!({"sessions":[]})) }),
            )
            .route_layer(middleware::from_fn_with_state(pairing, authenticate));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });
        let url = format!("http://{address}/api/snapshot");
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        assert_eq!(
            client.get(&url).send().await.unwrap().status(),
            StatusCode::UNAUTHORIZED
        );
        let response = client.get(&url).bearer_auth(&token).send().await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response.json::<Value>().await.unwrap()["sessions"],
            json!([])
        );
        stop.send(true).unwrap();
        assert_eq!(
            client
                .get(&url)
                .bearer_auth(&token)
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::UNAUTHORIZED
        );
        server.abort();
    }
    #[test]
    fn pairing_key_requires_exact_bearer() {
        let key = random_token().unwrap();
        assert_ne!(key, random_token().unwrap());
        let mut headers = HeaderMap::new();
        assert!(!authorized(&headers, &key));
        headers.insert(
            header::AUTHORIZATION,
            format!("Bearer {key}").parse().unwrap(),
        );
        assert!(authorized(&headers, &key));
        assert!(!authorized(&headers, "incorrect"));
    }
}
