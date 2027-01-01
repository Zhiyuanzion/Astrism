//! Client of a user-hosted blind relay. Only existing mobile API routes run.
use super::*;
use axum::body::{to_bytes, Body};
use axum::http::Request;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
use futures_util::{SinkExt, StreamExt};
use ring::{aead, digest, hkdf};
use std::{collections::HashMap, time::Duration};
use tokio::sync::mpsc;
use tokio_tungstenite::{
    connect_async,
    tungstenite::{client::IntoClientRequest, Message},
};
use tower::ServiceExt;

pub(super) struct Relay {
    pub link: String,
    pub url: String,
    pub state: watch::Receiver<String>,
    pub task: tauri::async_runtime::JoinHandle<()>,
}
#[derive(Serialize)]
pub struct RelayStatus {
    url: String,
    link: String,
    state: String,
}
impl Relay {
    pub(super) fn status(&self) -> RelayStatus {
        RelayStatus {
            url: self.url.clone(),
            link: self.link.clone(),
            state: self.state.borrow().clone(),
        }
    }
}

const DOMAIN: &[u8] = b"astrism-relay/v1";
fn random() -> Result<[u8; 32], String> {
    let mut n = [0; 32];
    SystemRandom::new()
        .fill(&mut n)
        .map_err(|_| "Random generation failed")?;
    Ok(n)
}
fn route(secret: &[u8]) -> String {
    let mut input = DOMAIN.to_vec();
    input.extend_from_slice(b"/route");
    input.extend_from_slice(secret);
    digest::digest(&digest::SHA256, &input)
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
fn key(
    secret: &[u8],
    client: &[u8],
    host: &[u8],
    direction: &[u8],
) -> Result<aead::LessSafeKey, String> {
    let mut salt = client.to_vec();
    salt.extend_from_slice(host);
    let prk = hkdf::Salt::new(hkdf::HKDF_SHA256, &salt).extract(secret);
    struct Len;
    impl hkdf::KeyType for Len {
        fn len(&self) -> usize {
            32
        }
    }
    let labels = [DOMAIN, direction];
    let okm = prk
        .expand(&labels, Len)
        .map_err(|_| "Key derivation failed")?;
    let mut out = [0; 32];
    okm.fill(&mut out).map_err(|_| "Key derivation failed")?;
    Ok(aead::LessSafeKey::new(
        aead::UnboundKey::new(&aead::AES_256_GCM, &out).map_err(|_| "Invalid key")?,
    ))
}
fn nonce(n: u64) -> aead::Nonce {
    let mut bytes = [0; 12];
    bytes[4..].copy_from_slice(&n.to_be_bytes());
    aead::Nonce::assume_unique_for_key(bytes)
}
struct Cipher {
    tx: aead::LessSafeKey,
    rx: aead::LessSafeKey,
    send: u64,
    recv: u64,
}
impl Cipher {
    fn host(secret: &[u8], client: &[u8], host: &[u8]) -> Result<Self, String> {
        Ok(Self {
            tx: key(secret, client, host, b"/host")?,
            rx: key(secret, client, host, b"/phone")?,
            send: 0,
            recv: 0,
        })
    }
    fn seal(&mut self, value: &Value) -> Result<Value, String> {
        let n = self.send;
        self.send = self
            .send
            .checked_add(1)
            .ok_or("Session counter exhausted")?;
        let mut raw = serde_json::to_vec(value).map_err(|e| e.to_string())?;
        self.tx
            .seal_in_place_append_tag(nonce(n), aead::Aad::from(DOMAIN), &mut raw)
            .map_err(|_| "Encryption failed")?;
        Ok(json!({"n":n.to_string(),"ciphertext":B64.encode(raw)}))
    }
    fn open(&mut self, value: &Value) -> Result<Value, String> {
        let n = value["n"]
            .as_str()
            .and_then(|s| s.parse::<u64>().ok())
            .ok_or("Invalid counter")?;
        if n != self.recv {
            return Err("Out of sequence encrypted frame".into());
        }
        let mut raw = B64
            .decode(value["ciphertext"].as_str().ok_or("Missing ciphertext")?)
            .map_err(|_| "Invalid ciphertext")?;
        let plain = self
            .rx
            .open_in_place(nonce(n), aead::Aad::from(DOMAIN), &mut raw)
            .map_err(|_| "Authentication failed")?;
        let parsed = serde_json::from_slice(plain).map_err(|_| "Invalid encrypted payload")?;
        self.recv = self
            .recv
            .checked_add(1)
            .ok_or("Session counter exhausted")?;
        Ok(parsed)
    }
}
struct Peer {
    cipher: Cipher,
    id: u64,
}
enum Outgoing {
    Reply(String, u64, Value),
}
async fn rpc(router: Router, token: Arc<str>, request: Value) -> Value {
    let id = request["id"].clone();
    let response = async {
        let path = request["path"].as_str().ok_or("Missing API path")?;
        let method = request["method"].as_str().unwrap_or("GET");
        // This is a transport for the existing companion API, not a proxy
        // for arbitrary local services or filesystem paths.
        if !path.starts_with("/api/")
            || path.starts_with("/api/events")
            || !matches!(method, "GET" | "POST")
        {
            return Err("Unknown companion API".to_owned());
        }
        let body = if method == "POST" {
            Body::from(request["body"].to_string())
        } else {
            Body::empty()
        };
        let req = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {token}"))
            .header("content-type", "application/json")
            .body(body)
            .map_err(|e| e.to_string())?;
        let response = router.oneshot(req).await.map_err(|e| e.to_string())?;
        let status = response.status().as_u16();
        let bytes = to_bytes(response.into_body(), usize::MAX)
            .await
            .map_err(|e| e.to_string())?;
        let body: Value = serde_json::from_slice(&bytes)
            .unwrap_or_else(|_| json!({"error":String::from_utf8_lossy(&bytes)}));
        Ok::<_, String>((status, body))
    }
    .await;
    match response {
        Ok((status, body)) => json!({"type":"response","id":id,"status":status,"body":body}),
        Err(e) => json!({"type":"response","id":id,"status":400,"body":{"error":e}}),
    }
}
fn wire(peer: &str, data: Value) -> Message {
    Message::Text(json!({"peer":peer,"data":data}).to_string())
}
#[derive(Clone)]
struct RelayTarget {
    router: Router,
    token: Arc<str>,
    events: broadcast::Sender<Value>,
    stop: watch::Receiver<bool>,
}
async fn connection(
    url: &str,
    host_key: &str,
    secret: &[u8; 32],
    target: &RelayTarget,
    status: &watch::Sender<String>,
) -> Result<(), String> {
    let mut request = url.into_client_request().map_err(|e| e.to_string())?;
    request.headers_mut().insert(
        "authorization",
        format!("Bearer {host_key}")
            .parse()
            .map_err(|_| "Invalid host key")?,
    );
    let (mut ws, _) = connect_async(request).await.map_err(|e| e.to_string())?;
    let _ = status.send("connected".into());
    let mut peers: HashMap<String, Peer> = HashMap::new();
    let mut generation = 0u64;
    let mut events = target.events.subscribe();
    let mut stop = target.stop.clone();
    let router = target.router.clone();
    let (tx, mut rx) = mpsc::unbounded_channel::<Outgoing>();
    loop {
        tokio::select! {
            _=stop.changed()=>return Ok(()),
            received=ws.next()=>{
                let Some(frame)=received else{return Err("Relay disconnected".into())};
                match frame.map_err(|e|e.to_string())? {
                    Message::Text(raw)=>{
                        let Ok(frame)=serde_json::from_str::<Value>(&raw)else{continue};
                        let Some(peer)=frame["peer"].as_str()else{continue};
                        let peer=peer.to_owned();
                        if frame["type"]=="left" {peers.remove(&peer);continue;}
                        let data=&frame["data"];
                        if data["type"]=="hello" {
                            let Ok(client)=B64.decode(data["nonce"].as_str().unwrap_or_default())else{continue};
                            if client.len()!=32{continue;}
                            let host=random()?;
                            let mut cipher=Cipher::host(secret,&client,&host)?;
                            generation=generation.wrapping_add(1);
                            ws.send(wire(&peer,json!({"type":"hello","nonce":B64.encode(host)}))).await.map_err(|e|e.to_string())?;
                            ws.send(wire(&peer,cipher.seal(&json!({"type":"ready"}))?)).await.map_err(|e|e.to_string())?;
                            peers.insert(peer,Peer{cipher,id:generation});
                            continue;
                        }
                        let Some(p)=peers.get_mut(&peer)else{continue};
                        let Ok(value)=p.cipher.open(data)else{
                            peers.remove(&peer);
                            ws.send(Message::Text(json!({"peer":peer,"type":"close"}).to_string())).await.map_err(|e|e.to_string())?;
                            continue;
                        };
                        if value["type"]=="rpc"{
                            let id=p.id;let tx=tx.clone();let router=router.clone();let token=target.token.clone();
                            tokio::spawn(async move{
                                let res=rpc(router,token,value).await;let _=tx.send(Outgoing::Reply(peer,id,res));
                            });
                        }
                        // The encrypted client ready frame proves possession;
                        // no application data is sent until this frame arrives.
                    }
                    Message::Ping(p)=>ws.send(Message::Pong(p)).await.map_err(|e|e.to_string())?,
                    Message::Close(_)=>return Err("Relay disconnected".into()),
                    _=>{}
                }
            },
            out=rx.recv()=>{
                if let Some(Outgoing::Reply(peer,id,value))=out {
                    if let Some(p)=peers.get_mut(&peer).filter(|p|p.id==id){
                        ws.send(wire(&peer,p.cipher.seal(&value)?)).await.map_err(|e|e.to_string())?;
                    }
                }
            },
            ev=events.recv()=>{
                let value=match ev{
                    Ok(v)=>v,Err(broadcast::error::RecvError::Lagged(_))=>json!({"event":"resync"}),
                    Err(_)=>return Ok(()),
                };
                for (peer,p) in peers.iter_mut().filter(|(_,p)|p.cipher.recv>0) {
                    ws.send(wire(peer,p.cipher.seal(&json!({"type":"event","value":value}))?)).await.map_err(|e|e.to_string())?;
                }
            }
        }
    }
}
pub(super) fn validate_config(relay_url: &str, host_key: &str) -> Result<url::Url, String> {
    let origin = url::Url::parse(relay_url.trim()).map_err(|_| "Enter a relay HTTPS address")?;
    if origin.scheme() != "https"
        || origin.host_str().is_none()
        || !origin.username().is_empty()
        || origin.password().is_some()
        || origin.query().is_some()
        || origin.fragment().is_some()
        || origin.path() != "/"
    {
        return Err("Use the relay HTTPS origin, for example https://relay.example.com".into());
    }
    if host_key.trim().is_empty() {
        return Err("Enter the host key configured when deploying the relay".into());
    }
    Ok(origin)
}
pub(super) fn launch(relay_url: &str, host_key: String, bridge: Bridge) -> Result<Relay, String> {
    let mut origin = validate_config(relay_url, &host_key)?;
    let secret = random()?;
    let route = route(&secret);
    let base = origin.to_string();
    let link = format!("{base}#relay={}", B64.encode(secret));
    origin
        .set_scheme("wss")
        .map_err(|_| "Invalid relay scheme")?;
    origin.set_path(&format!("/v1/{route}/host"));
    let url = origin.to_string();
    let (state, rx) = watch::channel("connecting".into());
    let target = RelayTarget {
        router: router(bridge.clone()),
        token: bridge.token,
        events: bridge.events,
        stop: bridge.stop,
    };
    let task = tauri::async_runtime::spawn(async move {
        let mut stop = target.stop.clone();
        loop {
            if *stop.borrow() {
                break;
            }
            let _ = state.send("connecting".into());
            let outcome = tokio::select! {
                _=stop.changed()=>break,
                outcome=connection(&url,&host_key,&secret,&target,&state)=>outcome,
            };
            if outcome.is_ok() || *stop.borrow() {
                break;
            }
            let _ = state.send(format!("reconnecting: {}", outcome.unwrap_err()));
            tokio::select! {_=stop.changed()=>break,_=tokio::time::sleep(Duration::from_secs(2))=>{}}
        }
    });
    Ok(Relay {
        link,
        url: base,
        state: rx,
        task,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    #[ignore = "requires local Wrangler dev; run from the relay development guide"]
    async fn relay_worker_webcrypto_roundtrip() {
        let origin = std::env::var("ASTRISM_RELAY_LOCAL").expect("set local Worker origin");
        let host_key = std::env::var("ASTRISM_RELAY_HOST_KEY").expect("set fixture host key");
        let secret = [7; 32];
        let address = format!(
            "{}/v1/{}/host",
            origin.replace("http", "ws"),
            route(&secret)
        );
        let router = Router::new()
            .route(
                "/api/snapshot",
                get(|| async { Json(json!({"sessions":[{"id":"fixture"}]})) }),
            )
            .route(
                "/api/echo",
                post(|headers: HeaderMap, Json(value): Json<Value>| async move {
                    assert!(authorized(&headers, "fixture-local-api"));
                    Json(value)
                }),
            );
        let (events, _) = broadcast::channel(16);
        let (stop, rx) = watch::channel(false);
        let (status, mut state) = watch::channel("connecting".into());
        let target = RelayTarget {
            router,
            token: Arc::from("fixture-local-api"),
            events: events.clone(),
            stop: rx,
        };
        let host = tokio::spawn(async move {
            connection(&address, &host_key, &secret, &target, &status).await
        });
        tokio::time::timeout(
            Duration::from_secs(10),
            state.wait_for(|s| s == "connected"),
        )
        .await
        .unwrap()
        .unwrap();
        let probe =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../remote/relay/probe.mjs");
        let emitter = tokio::spawn(async move {
            loop {
                let _ = events.send(json!({"event":"fixture","payload":"encrypted event"}));
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        });
        let result = tokio::process::Command::new("node")
            .arg(probe)
            .env("ASTRISM_RELAY_ORIGIN", origin)
            .env("ASTRISM_RELAY_PAIR", B64.encode(secret))
            .output()
            .await
            .unwrap();
        emitter.abort();
        let _ = stop.send(true);
        let _ = host.await;
        assert!(
            result.status.success(),
            "{} {}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
    }
    #[test]
    fn encrypted_frames_are_directional_and_replay_is_rejected() {
        let secret = [1; 32];
        let client = [2; 32];
        let server = [3; 32];
        let mut host = Cipher::host(&secret, &client, &server).unwrap();
        let mut phone = Cipher {
            tx: key(&secret, &client, &server, b"/phone").unwrap(),
            rx: key(&secret, &client, &server, b"/host").unwrap(),
            send: 0,
            recv: 0,
        };
        let msg = json!({"type":"rpc","body":{"prompt":"private"}});
        let sealed = phone.seal(&msg).unwrap();
        assert!(!sealed.to_string().contains("private"));
        assert_eq!(host.open(&sealed).unwrap(), msg);
        assert!(host.open(&sealed).is_err());
        assert_eq!(
            phone
                .open(&host.seal(&json!({"ok":true})).unwrap())
                .unwrap(),
            json!({"ok":true})
        );
        let mut new_host = Cipher::host(&secret, &client, &[4; 32]).unwrap();
        assert!(new_host.open(&sealed).is_err());
    }
}
