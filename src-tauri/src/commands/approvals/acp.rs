//! ACP v1 for CLIs with a supported, locally installed ACP server. Herdr owns
//! the process; this module owns the protocol and the existing approval UI.
use super::*;
use crate::commands::herdr::{
    acp_transport::{self, Relay},
    AgentChatSession,
};
use crate::models::AppState;
use crate::plugins::agents::AgentPluginConfig;
use base64::{engine::general_purpose::STANDARD, Engine};
use std::path::Path;
use tokio::time::{timeout, Instant as AsyncInstant};

pub(crate) const TRANSPORT: &str = "herdr-acp";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(45);
const CANCEL_TIMEOUT: Duration = Duration::from_secs(6);
const CANCELLED: &str = "本轮已停止。已执行的操作不会撤销。";
const UNCERTAIN: &str = "ACP 本轮未确认完成，Astrism 不会自动重发。请检查会话后再继续。";
const IDLE_LIMIT: usize = 8;
const MAX_REPLY_BYTES: usize = 4 * 1024 * 1024;
static SESSIONS: LazyLock<Mutex<HashMap<String, Connection>>> = LazyLock::new(Mutex::default);
static STOPPING: LazyLock<Mutex<HashMap<String, Relay>>> = LazyLock::new(Mutex::default);

type AcpResult<T> = Result<T, String>;

#[derive(Clone, Debug, PartialEq, Eq,serde::Deserialize)]
pub(crate) struct Launch {
    pub(crate) registry: Option<crate::models::RegistryInstall>,
    pub(crate) argv: Vec<String>,
    /// Only set modes which map to a known restriction in this ACP adapter.
    pub(crate) mode: Option<String>,
}

pub(crate) fn extension_launch(program: &str, mode: Option<String>) -> Option<Launch> {
    let program = PathBuf::from(program);
    if !program.is_absolute() || !program.is_file() {
        return None;
    }
    #[cfg(windows)]
    if !program.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("exe")) {
        return None;
    }
    Some(Launch {
        registry: None,
        argv: vec![program.to_string_lossy().into_owned()],
        mode,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Route {
    Start,
    Resume,
    Legacy,
}

fn rpc_packet(id: u64, method: &str, params: Value) -> Value {
    json!({"jsonrpc":"2.0", "id":id, "method":method, "params":params})
}

fn option_result(id: &Value, option: Option<&str>) -> Value {
    let outcome = match option {
        Some(id) => json!({"outcome":"selected","optionId":id}),
        None => json!({"outcome":"cancelled"}),
    };
    json!({"jsonrpc":"2.0", "id":id, "result":{"outcome":outcome}})
}

fn invalid_method(id: &Value) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"ACP client method not supported"}})
}

fn api_error(packet: &Value, conn: &Connection) -> Option<String> {
    let err = packet.get("error")?;
    let code = err["data"]["code"].as_str().unwrap_or_default();
    if err["code"].as_i64() == Some(429) || err["data"]["status"].as_i64() == Some(429)
        || matches!(code, "insufficient_quota" | "quota_exhausted" | "rate_limit_exceeded" | "usage_limit_exceeded" | "RESOURCE_EXHAUSTED") {
        return Some(format!("quota_exhausted: {}", err["message"].as_str().unwrap_or("额度已耗尽")));
    }
    Some(match err["code"].as_i64() {
        Some(-32000) => conn.profile["authMessage"].as_str().unwrap_or("ACP 需要在本地 CLI 登录后才能继续。").into(),
        Some(code) => match err["message"].as_str().filter(|m| !m.trim().is_empty()) {
            Some(msg) => format!("ACP CLI 拒绝请求（{code}）：{msg}"),
            None => format!("ACP CLI 拒绝请求（{code}）。请检查 CLI 状态和会话配置。"),
        },
        None => "ACP CLI 返回无效的错误响应".into(),
    })
}

struct Connection {
    profile:Value,
    relay: Relay,
    launch: Launch,
    agent: String,
    cwd: String,
    next_id: u64,
    caps: Value,
    session: String,
    config: Value,
    modes: Value,
    steering: bool,
    system_sent: Option<String>,
    last_used: Instant,
}

impl Connection {
    async fn open(
        state: &AppState,
        launch: Launch,
        agent: &str,
        cwd: &str,
        panel_session_id: Option<&str>,
        keep_alive: bool,
    ) -> AcpResult<(Self, Value)> {
        let relay = acp_transport::launch(
            state,
            cwd,
            &launch.argv,
            launch.registry.as_ref(),
            acp_transport::LaunchMeta {
                session_id: panel_session_id,
                agent: Some(agent),
                keep_alive,
            },
        )
        .await?;
        let profile=Self::profile_for(state,agent);
        let mut conn = Self {
            profile,
            relay,
            launch,
            agent: agent.to_string(),
            cwd: cwd.to_string(),
            next_id: 0,
            caps: Value::Null,
            session: String::new(),
            config: Value::Null,
            modes: Value::Null,
            steering: false,
            system_sent: None,
            last_used: Instant::now(),
        };
        let init = match conn
            .rpc(
                "initialize",
                json!({
                    "protocolVersion": 1,
                    "clientCapabilities": {},
                    "clientInfo": { "name":"astrism", "title":"Astrism", "version":env!("CARGO_PKG_VERSION") },
                }),
            )
            .await
        {
            Ok(init) => init,
            Err(err) => {
                let _ = conn.relay.close(state).await;
                return Err(err);
            }
        };
        if init["protocolVersion"] != 1 {
            let _ = conn.relay.close(state).await;
            return Err("本地 CLI 未提供兼容的 ACP v1 协议".into());
        }
        conn.caps = init["agentCapabilities"].clone();
        conn.steering = init["_meta"]["steering"]["supported"] == true;
        Ok((conn, init))
    }

    fn profile_for(state:&AppState,agent:&str)->Value {
        crate::plugins::packages::adapters::find(state,agent)
            .map(|r|r.manifest["agent"]["runtime"]["nativeAcp"].clone())
            .unwrap_or(Value::Null)
    }

    async fn try_reattach(
        state: &AppState,
        panel_id: &str,
        launch: &Launch,
        agent: &str,
        cwd: &str,
        expected_native: Option<&str>,
    ) -> Option<Self> {
        let record = acp_transport::load_record(state, panel_id)?;
        let matches = record.agent == agent
            && record.cwd == cwd
            && record.argv == launch.argv
            && expected_native.map_or(true, |id| id == record.native_session);
        if !matches {
            if let Some(old) = acp_transport::take_record(state, panel_id) {
                let _ = acp_transport::shutdown_record(state, &old).await;
            }
            return None;
        }
        match acp_transport::reattach(state, &record).await {
            Ok(relay) => Some(Self {
                profile:Self::profile_for(state,agent),
                relay,
                launch: launch.clone(),
                agent: record.agent,
                cwd: record.cwd,
                next_id: record.next_id,
                caps: record.caps,
                session: record.native_session,
                config: record.config,
                modes: record.modes,
                steering: record.steering,
                system_sent: record.system_sent,
                last_used: Instant::now(),
            }),
            Err(_) => {
                acp_transport::take_record(state, panel_id);
                None
            }
        }
    }

    fn persist(&self, state: &AppState, panel_id: &str) {
        if !self.relay.keep_alive || self.relay.port == 0 || self.session.is_empty() {
            return;
        }
        acp_transport::save_record(
            state,
            acp_transport::RelayRecord {
                panel_id: panel_id.to_string(),
                agent: self.agent.clone(),
                cwd: self.cwd.clone(),
                argv: self.launch.argv.clone(),
                port: self.relay.port,
                secret: acp_transport::encode_secret(&self.relay.secret),
                terminal: self.relay.terminal.clone(),
                label: self.relay.label.clone(),
                native_session: self.session.clone(),
                next_id: self.next_id,
                caps: self.caps.clone(),
                config: self.config.clone(),
                modes: self.modes.clone(),
                steering: self.steering,
                system_sent: self.system_sent.clone(),
            },
        );
    }

    async fn request(&mut self, method: &str, params: Value) -> AcpResult<u64> {
        self.next_id += 1;
        self.send(&rpc_packet(self.next_id, method, params)).await?;
        Ok(self.next_id)
    }

    async fn send(&mut self, packet: &Value) -> AcpResult<()> {
        acp_transport::write_packet(&mut self.relay.writer, packet).await
    }

    fn update_config(&mut self, update: &Value) {
        match update["sessionUpdate"].as_str() {
            Some("config_option_update") if update["configOptions"].is_array() => {
                self.config = update["configOptions"].clone();
            }
            Some("current_mode_update") if update["currentModeId"].is_string() => {
                if !self.modes.is_object() {
                    self.modes = json!({});
                }
                self.modes["currentModeId"] = update["currentModeId"].clone();
            }
            Some("available_commands_update") if update["availableCommands"].is_array() => {
                crate::commands::herdr::slash::record_runtime_slash_commands(
                    &self.agent,
                    &update["availableCommands"],
                );
            }
            _ => {}
        }
    }

    async fn rpc(&mut self, method: &str, params: Value) -> AcpResult<Value> {
        self.rpc_with_timeout(method, params, REQUEST_TIMEOUT).await
    }

    async fn rpc_with_timeout(
        &mut self,
        method: &str,
        params: Value,
        limit: Duration,
    ) -> AcpResult<Value> {
        let id = self.request(method, params).await?;
        timeout(limit, async {
            loop {
                let packet = self.relay.reader.read().await?;
                if packet["jsonrpc"] != "2.0" {
                    return Err("ACP CLI 未返回兼容的 JSON-RPC 帧".into());
                }
                match packet["method"].as_str() {
                    None if packet["id"].as_u64() == Some(id) => {
                        if let Some(err) = api_error(&packet, self) {
                            return Err(err);
                        }
                        return packet
                            .get("result")
                            .cloned()
                            .ok_or("ACP 响应缺少 result".into());
                    }
                    Some("session/update") if packet["params"]["sessionId"] == self.session => {
                        self.update_config(&packet["params"]["update"]);
                    }
                    Some(method) if packet.get("id").is_some() => {
                        let response = if method == "session/request_permission" {
                            option_result(&packet["id"], None)
                        } else {
                            invalid_method(&packet["id"])
                        };
                        self.send(&response).await?;
                    }
                    // session/load may replay full history; native history
                    // remains authoritative and replay must not repeat UI/hooks.
                    _ => {}
                }
            }
        })
        .await
        .map_err(|_| "ACP 设置超时，未提交用户消息")?
    }

    fn resume_method(&self) -> Option<&'static str> {
        if (self.profile["preferResume"]==true) && self.caps["sessionCapabilities"]["resume"].is_object() {
            Some("session/resume")
        } else if self.caps["loadSession"] == true {
            Some("session/load")
        } else if self.caps["sessionCapabilities"]["resume"].is_object() {
            Some("session/resume")
        } else {
            None
        }
    }

    async fn session_setup(
        &mut self,
        state: &AppState,
        panel_id: &str,
        native: Option<&str>,
    ) -> AcpResult<()> {
        let mcp = state
            .mcp
            .as_deref()
            .filter(|_| self.caps["mcpCapabilities"]["http"] == true)
            .map(|bridge| bridge.acp_server(panel_id));
        let mut params = json!({"cwd":self.cwd, "mcpServers":mcp.into_iter().collect::<Vec<_>>()});
        let method = if let Some(native) = native {
            let method = self
                .resume_method()
                .ok_or("当前 CLI 不支持 ACP 恢复，未创建重复会话。")?;
            params["sessionId"] = json!(native);
            self.session = native.to_owned();
            method
        } else {
            "session/new"
        };
        let res = self.rpc(method, params).await?;
        let got = res["sessionId"].as_str();
        if let Some(native) = native {
            if got.is_some_and(|id| id != native) {
                return Err("ACP 加载后返回了不同的会话编号，未发送消息。".into());
            }
        } else {
            self.session = got
                .filter(|s| !s.trim().is_empty())
                .ok_or("ACP 未返回会话编号，未发送消息")?
                .to_string();
        }
        if res["configOptions"].is_array() {
            self.config = res["configOptions"].clone();
        }
        if res["modes"].is_object() {
            self.modes = res["modes"].clone();
        }
        Ok(())
    }

    fn config_value(&self, category: &str) -> Value {
        config_option(&self.config, category)
            .and_then(|v| v.get("currentValue"))
            .cloned()
            .unwrap_or_default()
    }

    async fn select_config(&mut self, category: &str, wanted: &str) -> AcpResult<()> {
        let option = config_option(&self.config, category);
        let offered = option
            .map(|o| option_choices(&o["options"]))
            .unwrap_or_default();
        let selected = match_choice(&offered, wanted, category == "model")
            .or_else(|| {
                if category == "model" {
                    option.and_then(|o| match_option_by_name(&o["options"], wanted))
                } else {
                    None
                }
            })
            .unwrap_or_else(|| wanted.to_string());
        if option.is_some_and(|o| o["currentValue"] == selected) {
            return Ok(());
        }
        let id = option
            .and_then(|o| o["id"].as_str())
            .unwrap_or(category)
            .to_string();
        let out = self
            .rpc(
                "session/set_config_option",
                json!({
                    "sessionId": self.session, "configId": id, "value": selected
                }),
            )
            .await?;
        if out["configOptions"].is_array() {
            self.config = out["configOptions"].clone();
        }
        Ok(())
    }

    async fn apply_mode(&mut self) -> AcpResult<()> {
        let Some(mode) = self.launch.mode.clone() else {
            return Ok(());
        };
        let mode = mode.as_str();
        if config_option(&self.config, "mode").is_some() {
            return self.select_config("mode", mode).await;
        }
        if self.modes["currentModeId"] == mode {
            return Ok(());
        }
        if self.modes["availableModes"]
            .as_array()
            .is_some_and(|options| options.iter().any(|option| option["id"] == mode))
        {
            let res = self
                .rpc(
                    "session/set_mode",
                    json!({"sessionId":self.session,"modeId":mode}),
                )
                .await?;
            if res["currentModeId"] == mode || self.modes["currentModeId"] == mode {
                return Ok(());
            }
            if self.config_value("mode") == mode {
                return Ok(());
            }
        }
        // Fail closed if the agent doesn't confirm the named mode.
        Err("ACP 未确认配置的权限模式，未发送消息。".into())
    }
}

fn config_option<'a>(config: &'a Value, category: &str) -> Option<&'a Value> {
    config.as_array()?.iter().find(|entry| {
        entry["type"] == "select"
            && (entry["category"] == category
                || (category == "thought_level" && entry["id"] == "reasoning_effort"))
    })
}

fn option_choices(v: &Value) -> Vec<String> {
    v.as_array()
        .into_iter()
        .flatten()
        .flat_map(|v| {
            if let Some(value) = v["value"].as_str() {
                vec![value.to_string()]
            } else {
                v["options"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|sub| sub["value"].as_str().map(str::to_string))
                    .collect()
            }
        })
        .collect()
}

fn is_orchestrator_thinking_spec(value: &str) -> bool {
    let trimmed = value.trim();
    trimmed.starts_with("plan=")
        && trimmed.split(';').all(|part| {
            part.trim()
                .strip_prefix("plan=")
                .or_else(|| part.trim().strip_prefix("exec="))
                .is_some_and(|rest| rest.rsplit_once(':').is_some_and(|(m, e)| !m.is_empty() && !e.is_empty()))
        })
}

fn normalize_model_alias(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn match_option_by_name(v: &Value, wanted: &str) -> Option<String> {
    let needle = normalize_model_alias(wanted);
    if needle.is_empty() {
        return None;
    }
    let mut matches = v
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|entry| {
            if entry["value"].is_string() {
                vec![entry]
            } else {
                entry["options"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .collect()
            }
        })
        .filter_map(|entry| {
            let value = entry["value"].as_str()?;
            let name = entry["name"].as_str().or_else(|| entry["label"].as_str())?;
            (normalize_model_alias(name) == needle || normalize_model_alias(value) == needle)
                .then(|| value.to_string())
        });
    let first = matches.next()?;
    matches.next().is_none().then_some(first)
}

fn match_choice(choices: &[String], wanted: &str, allow_model_suffix: bool) -> Option<String> {
    if let Some(found) = choices.iter().find(|s| s.as_str() == wanted) {
        return Some(found.clone());
    }
    if !allow_model_suffix || wanted.contains('/') {
        return None;
    }
    let mut matches = choices.iter().filter(|choice| {
        choice
            .rsplit_once('/')
            .is_some_and(|(_, name)| name == wanted)
    });
    let first = matches.next()?;
    matches.next().is_none().then(|| first.clone())
}

pub(in crate::commands) async fn close_session(state: &AppState, sid: &str) {
    let cached = SESSIONS.lock().ok().and_then(|mut c| c.remove(sid));
    let stopping = STOPPING.lock().ok().and_then(|mut s| s.remove(sid));
    let record = acp_transport::take_record(state, sid);
    if let Some(mut conn) = cached {
        let _ = conn.relay.close(state).await;
    } else if let Some(mut relay) = stopping {
        let _ = relay.close(state).await;
    } else if let Some(rec) = record {
        let _ = acp_transport::shutdown_record(state, &rec).await;
    }
    acp_transport::close_session_relays(state, sid).await;
}

pub(crate) async fn forget_agent(state: &AppState, agent: &str) {
    let cached: Vec<Connection> = SESSIONS
        .lock()
        .ok()
        .map(|mut cache| {
            let keys: Vec<String> = cache
                .iter()
                .filter(|(_, conn)| conn.agent == agent)
                .map(|(k, _)| k.clone())
                .collect();
            keys.into_iter().filter_map(|k| cache.remove(&k)).collect()
        })
        .unwrap_or_default();
    for mut conn in cached {
        let _ = conn.relay.close(state).await;
    }
    for rec in acp_transport::take_records_for_agent(state, agent) {
        let _ = acp_transport::shutdown_record(state, &rec).await;
    }
}

async fn stop_or_remember(state: &AppState, sid: &str, mut relay: Relay) -> bool {
    acp_transport::take_record(state, sid);
    if relay.close(state).await {
        true
    } else {
        if let Ok(mut stopping) = STOPPING.lock() {
            stopping.insert(sid.to_string(), relay);
        }
        false
    }
}

pub(in crate::commands) struct RetainedStatus {
    pub panel_id: String,
    pub native_id: Option<String>,
    pub cwd: Option<String>,
    pub last_confirmed_at_ms: Option<u64>,
    pub stopping: bool,
    pub relay: acp_transport::RelayStatus,
}

/// Retained connections already completed a protocol turn. Active controllers
/// are removed from this cache while running and observed through run_control.
/// No session/load, prompt, heartbeat RPC or read-side consumption here.
pub(in crate::commands) fn retained_status_snapshot(panel_ids: &HashSet<String>) -> Result<Vec<RetainedStatus>, String> {
    let mut cache = SESSIONS.lock().map_err(|_| "ACP 状态不可用")?;
    let mut result: Vec<_> = cache.iter_mut().filter(|(id, _)| panel_ids.contains(*id)).map(|(id, conn)| RetainedStatus {
        panel_id: id.clone(),
        native_id: Some(conn.session.clone()),
        cwd: Some(conn.cwd.clone()),
        last_confirmed_at_ms: Some(now_ms().saturating_sub(conn.last_used.elapsed().as_millis().min(u64::MAX as u128) as u64)),
        stopping: false,
        relay: conn.relay.status_snapshot(),
    }).collect();
    drop(cache);
    let mut stopping = STOPPING.lock().map_err(|_| "ACP 停止状态不可用")?;
    result.extend(stopping.iter_mut().filter(|(id, _)| panel_ids.contains(*id)).map(|(id, relay)| RetainedStatus {
        panel_id: id.clone(),
        native_id: None,
        cwd: None,
        last_confirmed_at_ms: None,
        stopping: true,
        relay: relay.status_snapshot(),
    }));
    Ok(result)
}

fn take_connection(sid: &str) -> Option<Connection> {
    SESSIONS.lock().ok()?.remove(sid)
}

fn store_connection(session: String, mut conn: Connection) {
    let Ok(mut cache) = SESSIONS.lock() else {
        return;
    };
    conn.last_used = Instant::now();
    if cache.len() >= IDLE_LIMIT {
        if let Some(older) = cache
            .iter()
            .min_by_key(|(_, item)| item.last_used)
            .map(|(id, _)| id.clone())
        {
            cache.remove(&older);
        }
    }
    cache.insert(session, conn);
}

fn transport_status(app: &AppHandle, session: &AgentChatSession, status: &str) {
    let _ = app.emit(
        "herdr-log",
        json!({
            "session_id": session.id, "kind":"progress", "content":status,
            "timestamp_ms":now_ms(), "raw":{ "transport": true }
        }),
    );
}

async fn prompt_blocks(prompt: &str, images: &[PathBuf]) -> AcpResult<Vec<Value>> {
    let mut blocks = vec![json!({"type":"text","text":prompt})];
    for img in images {
        let bytes = tokio::fs::read(img)
            .await
            .map_err(|_| "无法读取 ACP 图片附件")?;
        let mime_type = crate::commands::attachments::file_mime(&bytes);
        if !mime_type.starts_with("image/") {
            return Err("ACP 附件并非有效图片，未发送消息".into());
        }
        blocks.push(json!({"type":"image","data":STANDARD.encode(bytes), "mimeType":mime_type}));
    }
    Ok(blocks)
}

#[allow(clippy::too_many_arguments)]
pub(in crate::commands) async fn maybe_turn(
    app: &AppHandle,
    state: &AppState,
    session: &AgentChatSession,
    key: &str,
    prompt: &str,
    model: Option<&str>,
    thinking: Option<&str>,
    context_window: Option<&str>,
    images: &[PathBuf],
    approval_mode: Option<&str>,
    plugin_cfg: &AgentPluginConfig,
    system_prompt: Option<&str>,
    memory_prompt: Option<&str>,
    trace: &crate::commands::agent_engine::TraceHandle,
) -> AcpResult<Option<Value>> {
    let provider=crate::plugins::packages::adapters::find(state,key);
    let profile=provider.as_ref().map(|r|&r.manifest["agent"]["runtime"]);
    let native=profile.is_some_and(|p|p["nativeAcp"].is_object());
    let mut route=if let Some(p)=profile {
        if native || session.transport.as_deref()==Some(TRANSPORT) {
            if resume_id(session).is_some() || session.transport.as_deref()==Some(TRANSPORT){Route::Resume}else{Route::Start}
        } else if session.id.starts_with("chat-") && !plugin_cfg.force_legacy_connection && resume_id(session).is_none() &&
            (p["builtinAcp"]==true || (p["supportsAcpExtension"]==true && !plugin_cfg.acp_adapter_path.is_empty())){Route::Start}
        else{Route::Legacy}
    }else if session.transport.as_deref()==Some(TRANSPORT){Route::Resume}else{Route::Legacy};
    let may_start = !native && session.id.starts_with("chat-") && route != Route::Resume
        && resume_id(session).is_none() && !plugin_cfg.force_legacy_connection
        && plugin_cfg.acp_adapter_path.trim().is_empty();
    let connection = if may_start || session.registry_id.is_some() {
        let cfg = state.config.read().await;
        cfg.registry_connection(key).cloned()
    } else { None };
    let registry = connection.as_ref().and_then(|a| a.adapter.as_ref())
        .and_then(|p| p.registry.as_ref());
    if let Some(bound) = &session.registry_id {
        if registry.map(|r| &r.id) != Some(bound) {
            return Err("此会话绑定的 ACP 连接已移除或停用，请在 Agent 插件中恢复连接。".into());
        }
    }
    if may_start && registry.is_some() { route = Route::Start; }
    if route == Route::Legacy {
        if profile.is_some_and(|p|p["builtinAcp"]==true) || !plugin_cfg.acp_adapter_path.is_empty() {
            transport_status(app, session, "使用原会话连接");
        }
        return Ok(None);
    }
    let selected = if let (Some(agent), Some(reg)) = (connection.as_ref(), registry) {
        let mode = crate::plugins::agents::resolve_permission_mode(approval_mode, plugin_cfg);
        let mapped = if mode == "inherit" {
            Some(None)
        } else {
            if let Some(r)=&provider {
                let v=r.call("agent.registryMode",json!({"mode":mode})).await?;
                (v["supported"]==true).then(||v["mode"].as_str().map(str::to_owned))
            }else{None}
        };
        let compatible = [&plugin_cfg.allowed_tools, &plugin_cfg.disallowed_tools,
            &plugin_cfg.extra_args].iter().all(|s| s.trim().is_empty());
        mapped.filter(|_| compatible).map(|mode| {
            let mut argv = vec![agent.command.clone()];
            argv.extend(agent.adapter.as_ref().unwrap().args.iter().cloned());
            Launch { argv, mode, registry: Some(reg.clone()) }
        })
    } else if let Some(r)=&provider {
        let compatible=[&plugin_cfg.allowed_tools,&plugin_cfg.disallowed_tools,&plugin_cfg.extra_args].iter().all(|s|s.trim().is_empty());
        if compatible {crate::plugins::packages::adapters::request(r,"agent.acp",json!({"config":plugin_cfg,"mode":crate::plugins::agents::resolve_permission_mode(approval_mode,plugin_cfg)})).await?}else{None}
    } else {
        None
    };
    let Some(launch) = selected else {
        if let Some(reason)=profile.and_then(|p|p["nativeAcp"]["invalidLaunch"].as_str()){return Err(reason.into());}
        if route == Route::Resume {
            return Err(
                "当前 CLI 或工具/权限配置不兼容现有 ACP 会话。未改用其他连接或重发。".into(),
            );
        }
        transport_status(app, session, "当前 CLI 或权限配置不支持 ACP，使用原连接");
        return Ok(None);
    };
    let thinking_resolved = crate::plugins::agents::resolve_thinking(thinking, plugin_cfg);
    let allow_legacy_fallback = !native && route == Route::Start && registry.is_none();
    run_acp_turn(
        Some(app),
        state,
        session,
        key,
        launch,
        route == Route::Resume,
        allow_legacy_fallback,
        AcpTurnPolicy {
            require_http_mcp: profile
                .and_then(|p| p["nativeAcp"]["requireHttpMcp"].as_bool())
                .unwrap_or(true),
        },
        prompt,
        model,
        thinking_resolved.as_deref(),
        context_window,
        images,
        system_prompt,
        memory_prompt,
        false,
        trace,
    )
    .await
}

/// Unified Herdr + ACP turn for installed custom or standalone ACP Registry plugins.
#[allow(clippy::too_many_arguments)]
pub(in crate::commands) async fn custom_turn(
    app: Option<&AppHandle>,
    state: &AppState,
    custom: &crate::models::CustomAgent,
    session: &AgentChatSession,
    prompt: &str,
    model: Option<&str>,
    thinking: Option<&str>,
    permission_mode: Option<&str>,
    images: &[PathBuf],
    system_prompt: Option<&str>,
    memory_prompt: Option<&str>,
    ephemeral: bool,
    trace: &crate::commands::agent_engine::TraceHandle,
) -> AcpResult<Value> {
    let profile = custom.adapter.as_ref().ok_or("未配置 ACP 适配器")?;
    let mut argv = vec![custom.command.clone()];
    argv.extend(profile.args.iter().cloned());
    let mode = permission_mode
        .map(str::trim)
        .filter(|m| !m.is_empty() && !matches!(*m, "inherit" | "standard"))
        .map(str::to_string);
    let launch = Launch {
        argv,
        mode,
        registry: profile.registry.clone(),
    };
    let is_resume = !ephemeral && resume_id(session).is_some();
    let result = run_acp_turn(
        app,
        state,
        session,
        &custom.id,
        launch,
        is_resume,
        false,
        AcpTurnPolicy {
            require_http_mcp: false,
        },
        prompt,
        model,
        thinking,
        None,
        images,
        system_prompt,
        memory_prompt,
        ephemeral,
        trace,
    )
    .await?;
    result.ok_or_else(|| "ACP 连接未能建立".into())
}

/// Ephemeral Herdr + ACP probe and authentication used by plugin onboarding & ACP Market.
pub(in crate::commands) async fn probe_and_auth(
    state: &AppState,
    agent_id: &str,
    cwd: &str,
    argv: Vec<String>,
    registry: Option<crate::models::RegistryInstall>,
    auth_method: Option<String>,
) -> AcpResult<Value> {
    let launch = Launch {
        argv,
        mode: None,
        registry,
    };
    let (mut conn, init) = Connection::open(state, launch, agent_id, cwd, None, false).await?;
    let out = if let Some(method) = auth_method.as_deref() {
        let offered = init["authMethods"]
            .as_array()
            .is_some_and(|methods| methods.iter().any(|m| m["id"] == method));
        if !offered {
            Err("此 Agent 未提供所选登录方式".into())
        } else {
            conn.rpc_with_timeout(
                "authenticate",
                json!({"methodId": method}),
                Duration::from_secs(300),
            )
            .await
            .map(|_| json!({"authenticated": true}))
        }
    } else {
        Ok(json!({
            "load_session": conn.resume_method().is_some(),
            "methods": init["authMethods"],
        }))
    };
    let _ = conn.relay.close(state).await;
    out
}

fn model_choices_into(choices: &Value, thinking: Option<&Value>, out: &mut Vec<Value>) {
    for entry in choices.as_array().into_iter().flatten() {
        if let Some(value) = entry["value"].as_str().filter(|s| !s.trim().is_empty()) {
            let label = entry["name"]
                .as_str()
                .or_else(|| entry["label"].as_str())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(value);
            let sub = entry["description"].as_str().unwrap_or("");
            let mut model = json!({"id": value, "label": label, "sub": sub});
            let per_model_efforts: Vec<String> = entry["_meta"]["effortOptions"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|e| e["value"].as_str().or_else(|| e.as_str()))
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect();
            if !per_model_efforts.is_empty() {
                model["thinking"] = json!(per_model_efforts);
            } else if let Some(levels) = thinking {
                model["thinking"] = levels.clone();
            }
            let context_windows: Vec<Value> = entry["_meta"]["contextWindowOptions"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|cw| {
                    let val = cw["value"].as_str().map(str::trim).filter(|s| !s.is_empty())?;
                    let lbl = cw["name"]
                        .as_str()
                        .or_else(|| cw["label"].as_str())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .unwrap_or(val);
                    Some(json!({"value": val, "label": lbl}))
                })
                .collect();
            if !context_windows.is_empty() {
                model["context_windows"] = json!(context_windows);
                if let Some(def) = entry["_meta"]["defaultContextWindow"]
                    .as_u64()
                    .map(|n| n.to_string())
                    .or_else(|| {
                        entry["_meta"]["defaultContextWindow"]
                            .as_str()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string)
                    })
                {
                    model["default_context_window"] = json!(def);
                }
            }
            out.push(model);
        } else if entry["options"].is_array() {
            model_choices_into(&entry["options"], thinking, out);
        }
    }
}

fn thought_levels(config: &Value) -> (Vec<String>, Option<String>) {
    let opt = config_option(config, "thought_level");
    let levels = opt
        .map(|o| option_choices(&o["options"]))
        .unwrap_or_default();
    let current = opt
        .and_then(|o| o["currentValue"].as_str())
        .filter(|s| !s.trim().is_empty() && s != &"none")
        .map(str::to_string);
    (levels, current)
}

fn model_catalog_from_session(res: &Value) -> (Vec<Value>, Value, Value) {
    let config = &res["configOptions"];
    let (levels, current_thinking) = thought_levels(config);
    let levels_val = (!levels.is_empty()).then(|| json!(levels));
    let mut models = Vec::new();
    let model_opt = config_option(config, "model");
    if let Some(opt) = model_opt {
        model_choices_into(&opt["options"], levels_val.as_ref(), &mut models);
    }
    if models.is_empty() {
        for m in res["models"]["availableModels"].as_array().into_iter().flatten() {
            let Some(id) = m["modelId"].as_str().filter(|s| !s.trim().is_empty()) else {
                continue;
            };
            let label = m["name"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(id);
            let sub = m["description"].as_str().unwrap_or("");
            let mut model = json!({"id": id, "label": label, "sub": sub});
            if let Some(th) = &levels_val {
                model["thinking"] = th.clone();
            }
            models.push(model);
        }
    }
    let configured_model = model_opt
        .and_then(|o| o["currentValue"].as_str())
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            res["models"]["currentModelId"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
        })
        .map(|s| json!(s))
        .unwrap_or(Value::Null);
    let configured_thinking = current_thinking.map(|s| json!(s)).unwrap_or(Value::Null);
    (models, configured_model, configured_thinking)
}

#[derive(Clone, Copy)]
struct AcpTurnPolicy {
    require_http_mcp: bool,
}

#[allow(clippy::too_many_arguments)]
async fn run_acp_turn(
    app: Option<&AppHandle>,
    state: &AppState,
    session: &AgentChatSession,
    agent_key: &str,
    launch: Launch,
    is_resume: bool,
    allow_legacy_fallback: bool,
    policy: AcpTurnPolicy,
    prompt: &str,
    model: Option<&str>,
    thinking: Option<&str>,
    context_window: Option<&str>,
    images: &[PathBuf],
    system_prompt: Option<&str>,
    memory_prompt: Option<&str>,
    ephemeral: bool,
    trace: &crate::commands::agent_engine::TraceHandle,
) -> AcpResult<Option<Value>> {
    let cwd = Path::new(&session.cwd);
    if !cwd.is_absolute() || !cwd.is_dir() {
        return Err("ACP 工作目录必须是存在的绝对路径".into());
    }
    let run_body = |mut cancellation: oneshot::Receiver<()>| async move {
        let native = if is_resume {
            Some(resume_id(session).ok_or("ACP 会话编号缺失，未创建重复会话")?)
        } else {
            None
        };
        let pending_stop = STOPPING
            .lock()
            .ok()
            .and_then(|mut entries| entries.remove(&session.id));
        if let Some(relay) = pending_stop {
            if !stop_or_remember(state, &session.id, relay).await {
                return Err("上一轮 ACP 的后台进程未确认停止，未开启新轮次。".into());
            }
        }
        let existing = if ephemeral {
            None
        } else {
            match take_connection(&session.id) {
                Some(mut conn)
                    if (conn.launch == launch || ((conn.profile["reuseModeChanges"]==true) && conn.launch.argv == launch.argv
                        && conn.launch.registry == launch.registry))
                        && conn.cwd == session.cwd
                        && Some(conn.session.as_str()) == native =>
                {
                    conn.launch.mode = launch.mode.clone();
                    Some(conn)
                }
                Some(conn) => {
                    if !stop_or_remember(state, &session.id, conn.relay).await {
                        return Err("旧的 ACP 后台进程未确认停止，未开启新轮次。".into());
                    }
                    None
                }
                None => None,
            }
        };
        // If not in the in-memory cache (e.g. after Astrism restarted), try to
        // reattach to the live keep-alive relay still running inside Herdr.
        let existing = if existing.is_some() || ephemeral {
            existing
        } else {
            Connection::try_reattach(state, &session.id, &launch, agent_key, &session.cwd, native)
                .await
        };
        let mut conn = if let Some(conn) = existing {
            conn
        } else {
            let keep_alive = !ephemeral;
            let opened = tokio::select! {
                biased;
                _ = &mut cancellation => return Err(CANCELLED.into()),
                opening = Connection::open(
                    state,
                    launch.clone(),
                    agent_key,
                    &session.cwd,
                    keep_alive.then_some(session.id.as_str()),
                    keep_alive,
                ) => opening,
            };
            let (mut conn, _) = match opened {
                Ok(pair) => pair,
                Err(_) if allow_legacy_fallback => {
                    if let Some(app) = app {
                        transport_status(app, session, "未能建立 ACP v1 通道，使用原连接");
                    }
                    return Ok(None); // no session and no prompt have been sent
                }
                Err(err) => return Err(err),
            };
            let registry_id = launch.registry.as_ref().map(|r| r.id.as_str());
            let capability_missing = if !policy.require_http_mcp {
                (!images.is_empty() && conn.caps["promptCapabilities"]["image"] != true)
                    || (native.is_some() && conn.resume_method().is_none())
            } else {
                (registry_id.is_none()
                    && state.mcp.is_some()
                    && conn.caps["mcpCapabilities"]["http"] != true)
                    || (!images.is_empty() && conn.caps["promptCapabilities"]["image"] != true)
                    || ((registry_id.is_none() || native.is_some())
                        && conn.resume_method().is_none())
            };
            if capability_missing {
                let _ = conn.relay.close(state).await;
                if allow_legacy_fallback {
                    if let Some(app) = app {
                        transport_status(app, session, "ACP 缺少所需能力，使用原连接");
                    }
                    return Ok(None);
                }
                return Err("ACP CLI 不支持本会话所需的恢复、附件或工具能力。".into());
            }
            // Once we try session/new or session/load, fail rather than falling
            // through to a different connection or creating another session.
            if let Err(err) = conn.session_setup(state, &session.id, native).await {
                let _ = conn.relay.close(state).await;
                return Err(err);
            }
            if native.is_none() && !ephemeral {
                if let Some(app) = app {
                    if let Err(err) = super::super::herdr::bind_acp_session(
                        app, session, &conn.session, registry_id,
                    )
                    .await
                    {
                        let _ = conn.relay.close(state).await;
                        return Err(err);
                    }
                }
            }
            conn
        };
        let configured = async {
            if !images.is_empty() && conn.caps["promptCapabilities"]["image"] != true {
                return Err("当前 ACP 会话不支持图片附件，未发送消息".into());
            }
            conn.apply_mode().await?;
            if let Some(model) = model {
                conn.select_config("model", model).await?;
            }
            if let Some(cw) = context_window.map(str::trim).filter(|s| !s.is_empty()) {
                if config_option(&conn.config, "context_window").is_some() {
                    conn.select_config("context_window", cw).await?;
                }
            }
            if let Some(thinking) = thinking.filter(|t| !is_orchestrator_thinking_spec(t)) {
                conn.select_config("thought_level", thinking).await?;
            }
            Ok::<(), String>(())
        };
        let configured_result = tokio::select! {
            biased;
            _ = &mut cancellation => Err(CANCELLED.to_string()),
            result = configured => result,
        };
        if let Err(err) = configured_result {
            let _ = stop_or_remember(state, &session.id, conn.relay).await;
            return Err(err);
        }
        let mut effective_prompt =
            crate::plugins::context_envelope::prepend_prompt_memory(prompt, memory_prompt);
        let system_prompt = system_prompt.filter(|s| !s.trim().is_empty());
        if let Some(context) = system_prompt.filter(|s| Some(*s) == conn.system_sent.as_deref()) {
            trace.mark_static_context_reused(context);
        }
        if let Some(context) = system_prompt.filter(|s| Some(*s) != conn.system_sent.as_deref()) {
            // ACP v1 has no generic system-prompt field. Inject app context
            // once per connection (or when it changes) rather than every turn.
            effective_prompt = format!(
                "<astrism_context>\n{context}\n</astrism_context>\n\n{effective_prompt}"
            );
        }
        let blocks = match prompt_blocks(&effective_prompt, images).await {
            Ok(blocks) => blocks,
            Err(err) => {
                let _ = stop_or_remember(state, &session.id, conn.relay).await;
                return Err(err);
            }
        };
        if cancellation.try_recv().is_ok() {
            let _ = stop_or_remember(state, &session.id, conn.relay).await;
            return Err(CANCELLED.into());
        }
        let turn_id = match conn
            .request(
                "session/prompt",
                json!({"sessionId":conn.session,"prompt":blocks}),
            )
            .await
        {
            Ok(id) => id,
            Err(_) => {
                stop_or_remember(state, &session.id, conn.relay).await;
                return Err(UNCERTAIN.into());
            }
        };
        if let Some(app) = app {
            transport_status(app, session, "Herdr 保活 · ACP");
        }
        let finished = drive_turn(app, session, &mut conn, turn_id, cancellation, trace).await;
        match finished {
            Ok(Outcome::Complete(result)) => {
                conn.system_sent = system_prompt.map(str::to_string);
                if ephemeral {
                    let _ = conn.relay.close(state).await;
                } else {
                    let sessions = state.agent_sessions.read().await;
                    if sessions.iter().any(|row| row.id == session.id) {
                        conn.persist(state, &session.id);
                        store_connection(session.id.clone(), conn);
                    } else {
                        let _ = conn.relay.close(state).await;
                    }
                }
                Ok(Some(result))
            }
            Ok(Outcome::Busy) => {
                let reason=conn.profile["busyMessage"].as_str().unwrap_or("ACP 正在执行后台任务，当前消息未提交。").to_owned();
                if app.is_some() && !ephemeral {
                    conn.persist(state, &session.id);
                    store_connection(session.id.clone(), conn);
                } else {
                    let _ = conn.relay.close(state).await;
                }
                Err(reason)
            }
            Ok(Outcome::Cancelled) => {
                stop_or_remember(state, &session.id, conn.relay).await;
                Err(CANCELLED.into())
            }
            Err(err) => {
                stop_or_remember(state, &session.id, conn.relay).await;
                Err(err)
            }
        }
    };
    if let Some(app) = app {
        super::super::run_control::controlled_with_cancel(app, &session.id, run_body).await
    } else {
        let (_tx, rx) = oneshot::channel();
        run_body(rx).await
    }
}

enum Outcome {
    Complete(Value),
    Cancelled,
    Busy,
}

#[derive(Default)]
struct Tool {
    name: String,
    title: String,
    args: Value,
    output: String,
    finished: bool,
    failed: bool,
    at: Option<Instant>,
    diff_evidence: Vec<(String, Vec<String>)>,
}

fn text_block(block: &Value) -> Option<&str> {
    (block["type"] == "text")
        .then(|| block["text"].as_str())
        .flatten()
}

fn append_bounded(s: &mut String, text: &str) -> AcpResult<()> {
    if s.len().saturating_add(text.len()) > MAX_REPLY_BYTES {
        return Err("ACP 回复超过大小限制，已停止接收。".into());
    }
    s.push_str(text);
    Ok(())
}

fn tool_update(turn: &mut Turn<'_>, tools: &mut HashMap<String, Tool>, update: &Value, provenance_turn: Option<&str>, requested_model: Option<&str>, trail: Option<&crate::plugins::trail::provenance::Owner>) {
    let Some(id) = update["toolCallId"]
        .as_str()
        .filter(|s| !s.is_empty())
    else {
        return;
    };
    let new = !tools.contains_key(id);
    let tool = tools.entry(id.to_string()).or_default();
    if tool.finished {
        return;
    }
    if let Some(name) = update["name"].as_str().or_else(|| update["kind"].as_str()) {
        tool.name = name.chars().take(100).collect();
    }
    if tool.name.is_empty() {
        tool.name = "tool".into();
    }
    if let Some(title) = update["title"].as_str() {
        tool.title = title.chars().take(500).collect();
    }
    if tool.title.is_empty() {
        tool.title = tool.name.clone();
    }
    if let Some(args) = update.get("rawInput").filter(|v| !v.is_null()) {
        if args.to_string().len() <= 64 * 1024 {
            tool.args = args.clone();
        }
    }
    if !tool.args.is_object() {
        tool.args = json!({});
    }
    if let Some(path) = update["locations"][0]["path"].as_str() {
        if tool.args.get("path").is_none() {
            tool.args["path"] = json!(path);
        }
    }
    if let Some(diff) = update["content"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|block| block["type"] == "diff")
    {
        if let Some(path) = diff["path"].as_str().filter(|p| p.len() <= 4096) {
            tool.args["path"] = json!(path);
        }
        for (key, arg) in [("oldText", "old_string"), ("newText", "new_string")] {
            if let Some(text) = diff[key].as_str().filter(|text| text.len() <= 24_000) {
                tool.args[arg] = json!(text);
            }
        }
    }
    if let Some(owner)=trail {
    for block in update["content"].as_array().into_iter().flatten() {
        if block["type"] != "diff" { continue; }
        let (Some(path),Some(new)) = (block["path"].as_str(),block["newText"].as_str()) else { continue };
        // ACP specifies oldText=null for a newly created file. Missing oldText
        // is not evidence of its prior contents.
        let Some(old) = block.get("oldText").and_then(|v|v.as_str().or_else(||v.is_null().then_some(""))) else {continue};
        let hashes = crate::plugins::trail::provenance::text_hunks(owner,old,new);
        tool.diff_evidence.retain(|(prior,_)|prior!=path);
        tool.diff_evidence.push((path.to_owned(),hashes));
    }
    }
    let done = matches!(update["status"].as_str(), Some("completed" | "failed"));
    if trail.is_some() && update["status"] == "completed" {
        if let Some(app) = turn.app {
            use tauri::Manager;
            let state = app.state::<AppState>();
            let mut files = Vec::new();
            for (path,hashes) in &tool.diff_evidence {
                if let Some(source) = crate::plugins::trail::provenance::record(&state,&turn.session.cwd,path,
                    &turn.session.agent,None,requested_model.map(str::to_owned),&turn.session.id,provenance_turn.map(str::to_owned),id,
                    hashes.clone(),"structured_acp_diff") {
                    files.push(json!({"path":path,"kind":"update","attribution":source}));
                }
            }
            if !files.is_empty() { tool.args["files"] = json!(files); }
        }
    }
    if new {
        tool.at = Some(Instant::now());
        turn.log(
            "tool",
            &tool.title,
            json!({
                "toolCallId":id, "toolName":tool.name, "args":tool.args, "phase":"start"
            }),
        );
    }
    let mut output = update["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| text_block(&item["content"]))
        .flat_map(str::chars)
        .take(4000)
        .collect::<String>();
    if output.is_empty() {
        if let Some(message) = update["rawOutput"].as_str() {
            output = message.chars().take(4000).collect();
        }
    }
    if !output.is_empty() {
        tool.output = output;
    }
    tool.finished = done;
    tool.failed = update["status"] == "failed";
    if !new || done {
        turn.log(
            "tool",
            &tool.output,
            json!({
                "toolCallId":id,"toolName":tool.name,"args":tool.args,
                "phase": if done { "end" } else { "update" },
                "text":tool.output,"isError":tool.failed,
                "durationMs":tool.at.map(|at| at.elapsed().as_millis() as u64)
            }),
        );
    }
}

fn tools_json(turn: &mut Turn<'_>, tools: HashMap<String, Tool>) -> Value {
    let mut tools = tools.into_iter().collect::<Vec<_>>();
    tools.sort_by_key(|(_, tool)| tool.at);
    json!(tools.into_iter().map(|(id, tool)| {
        if !tool.finished {
            turn.log("tool", &tool.output, json!({
                "toolCallId":id, "toolName":tool.name, "args":tool.args,
                "phase":"end", "isError":true, "text":tool.output,
            }));
        }
        json!({"id":id, "name":tool.name,"input":tool.args,"output":tool.output,
            "is_error":!tool.finished || tool.failed,"duration_ms":tool.at.map(|t| t.elapsed().as_millis() as u64)})
    }).collect::<Vec<_>>())
}

fn handle_permission(turn: &mut Turn<'_>, pkt: &Value) -> AcpResult<()> {
    let p = &pkt["params"];
    let tool = &p["toolCall"];
    let options = p["options"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let option = |kind| {
        options.iter().find_map(|o| {
            (o["kind"] == kind)
                .then(|| {
                    o["optionId"]
                        .as_str()
                        .filter(|id| !id.is_empty() && id.len() <= 1024)
                })
                .flatten()
        })
    };
    let action = tool["kind"]
        .as_str()
        .unwrap_or("tool")
        .chars()
        .take(80)
        .collect();
    let title = tool["title"].as_str().unwrap_or("ACP 工具需要批准");
    let target = tool["rawInput"]["command"]
        .as_str()
        .or_else(|| tool["rawInput"]["path"].as_str())
        .or_else(|| tool["locations"][0]["path"].as_str())
        .filter(|v| !title.contains(v));
    let detail: String = format!(
        "{title}{}",
        target.map_or(String::new(), |v| format!("\n{v}"))
    )
    .chars()
    .take(2000)
    .collect();
    let reason = tool["_meta"]["intent"]
        .as_str()
        .unwrap_or("")
        .chars()
        .take(1000)
        .collect();
    let id = &pkt["id"];
    turn.request(Request {
        id: id.clone(),
        action,
        detail,
        reason,
        cwd: None,
        scope: "tool".into(),
        // Never translate allow_once into broader, remembered permission.
        session: None,
        accept: option("allow_once").map(|choice| option_result(id, Some(choice))),
        decline: option_result(id, option("reject_once")),
    })
}

async fn drive_turn(
    app: Option<&AppHandle>,
    session: &AgentChatSession,
    conn: &mut Connection,
    turn_id: u64,
    mut cancellation: oneshot::Receiver<()>,
    trace: &crate::commands::agent_engine::TraceHandle,
) -> AcpResult<Outcome> {
    use crate::plugins::gateway::external_usage::{acp_context, acp_counters};
    let mut context_usage = Value::Null;
    let (tx, mut decisions) = mpsc::unbounded_channel();
    let mut turn = Turn {
        app,
        session,
        callbacks: HashMap::new(),
        seen: HashSet::new(),
        tx,
        outbox: Vec::new(),
        logs: Vec::new(),
        declined: false,
        blocked_reason: None,
        started: Instant::now(),
    };
    let trace_snapshot=trace.worker_snapshot();
    let provenance_turn=trace_snapshot.as_ref().map(|t|t.id.clone()).unwrap_or_else(||format!("acp-{turn_id}-{}",now_ms()));
    let requested_model=trace_snapshot.and_then(|t|t.model).or_else(||conn.config_value("model").as_str().map(str::to_owned));
    let capture_trail=app.and_then(|app| {
        use tauri::Manager;
        crate::plugins::trail::provenance::owner(&app.state::<AppState>())
    });
    let mut tools: HashMap<String, Tool> = HashMap::new();
    let mut reply = String::new();
    let mut thoughts = String::new();
    let mut steer = conn
        .steering
        .then(|| super::super::run_control::listen_steer(&session.id));
    let mut pending_steer: Option<(u64, super::super::run_control::Steer)> = None;
    let mut stopping = false;
    let deadline = tokio::time::sleep(CANCEL_TIMEOUT);
    tokio::pin!(deadline);
    loop {
        tokio::select! {
            biased;
            _ = &mut cancellation, if !stopping => {
                stopping = true;
                deadline.as_mut().reset(AsyncInstant::now() + CANCEL_TIMEOUT);
                conn.send(&json!({
                    "jsonrpc":"2.0","method":"session/cancel","params":{"sessionId":conn.session}
                })).await.map_err(|_| UNCERTAIN.to_string())?;
                let pending: Vec<String> = turn.callbacks.keys().cloned().collect();
                for wire in pending {
                    if let Ok(id) = serde_json::from_str::<Value>(&wire) {
                        conn.send(&option_result(&id, None)).await.map_err(|_| UNCERTAIN.to_string())?;
                    }
                    turn.forget(&wire);
                }
            }
            _ = &mut deadline, if stopping => {
                return Err(UNCERTAIN.into());
            }
            Some(decision) = decisions.recv(), if !stopping => {
                let Some((wire, cb)) = turn.callbacks.iter().find(|(_, cb)| cb.key == decision.key) else {
                    let _ = decision.receipt.send(Err(GONE.to_string()));
                    continue;
                };
                let wire = wire.clone();
                let packet = if decision.allow { cb.accept.as_ref().ok_or(GONE)? } else { &cb.decline };
                let sent = conn.send(packet).await;
                turn.declined |= sent.is_ok() && !decision.allow;
                turn.forget(&wire);
                let _ = decision.receipt.send(sent.clone());
                sent.map_err(|_| UNCERTAIN.to_string())?;
            }
            Some(msg) = async {
                match steer.as_mut() {
                    Some(steer) => steer.recv().await,
                    None => std::future::pending().await,
                }
            }, if !stopping && pending_steer.is_none() => {
                let id = conn.request("_session/steering", json!({
                    "sessionId":conn.session, "prompt":[{"type":"text","text":msg.text}]
                })).await;
                match id {
                    Ok(id) => pending_steer = Some((id, msg)),
                    Err(_) => {
                        let _ = msg.receipt.send(Err("未收到 ACP 插话确认。".into()));
                        return Err(UNCERTAIN.into());
                    }
                }
            }
            packet = conn.relay.reader.read() => {
                let packet = packet.map_err(|_| UNCERTAIN.to_string())?;
                if packet["jsonrpc"] != "2.0" {
                    return Err(UNCERTAIN.into());
                }
                let method = packet["method"].as_str();
                if method.is_none() && packet["id"].as_u64() == Some(turn_id) {
                    if let Some((_, msg)) = pending_steer.take() {
                        let _ = msg.receipt.send(Err("当前轮次已结束，未收到插话确认。".into()));
                    }
                    let (turn_usage, reported_usage) = acp_counters(&conn.agent, &packet["result"]["usage"]);
                    if context_usage.is_null()
                        && super::qoder_context::is_qoder_agent(&conn.agent, conn.launch.argv.first().map(String::as_str))
                    {
                        let selected_model = conn.config_value("model");
                        let usage = super::qoder_context::session_context_usage(
                            &session.cwd,
                            &conn.session,
                            &selected_model,
                            conn.launch.argv.first().map(String::as_str),
                        )
                        .await;
                        if !usage.is_null() {
                            context_usage = usage;
                        }
                    }
                    if stopping || packet["result"]["stopReason"] == "cancelled" {
                        trace.observe_external(&json!({
                            "context_usage":context_usage, "turn_usage":turn_usage, "reported_usage":reported_usage
                        }));
                        return Ok(Outcome::Cancelled);
                    }
                    if conn.profile["busyCode"].as_str().filter(|s|!s.is_empty()).is_some_and(|code|packet["error"]["data"]["code"]==code) {
                        return Ok(Outcome::Busy);
                    }
                    if let Some(err) = api_error(&packet, conn) {
                        return Err(format!("{err} 本轮不会自动重发。"));
                    }
                    let reason = packet["result"]["stopReason"].as_str().unwrap_or("");
                    if !matches!(reason, "end_turn"|"max_tokens"|"max_turn_requests"|"refusal") {
                        return Err(UNCERTAIN.into());
                    }
                    let tools = tools_json(&mut turn, tools);
                    if reply.trim().is_empty() && turn.declined {
                        return Ok(Outcome::Complete(json!({
                            "mode":"approval-denied","reply":"操作未获批准，本轮已结束。","agent_session_id":conn.session,"tools":tools,
                            "context_usage":context_usage, "turn_usage":turn_usage, "reported_usage":reported_usage
                        })));
                    }
                    if reply.trim().is_empty() {
                        return Err("ACP 已结束本轮，但没有返回正文。未自动重发。".into());
                    }
                    return Ok(Outcome::Complete(json!({
                        "mode":"acp","reply":reply,"thinking_text":thoughts,"tools":tools,
                        "agent_session_id":conn.session,
                        "requested_model":requested_model,
                        "acknowledged_model":conn.config_value("model"),
                        "actual_model":packet["result"].get("actualModel").and_then(Value::as_str),
                        "context_usage":context_usage, "turn_usage":turn_usage, "reported_usage":reported_usage,
                        "acknowledged_thinking":conn.config_value("thought_level"),
                        "actual_thinking":packet["result"].get("actualThinking").and_then(Value::as_str),
                        "duration_ms":turn.started.elapsed().as_millis() as u64,
                        "stop_reason":reason,
                    })));
                }
                if method.is_none() && pending_steer.as_ref().is_some_and(|(id, _)| packet["id"].as_u64() == Some(*id)) {
                    let (_, msg) = pending_steer.take().unwrap();
                    if !stopping && packet["result"]["outcome"] == "injected" {
                        turn.log("steer", &msg.text, json!({}));
                        let _ = msg.receipt.send(Ok(()));
                    } else {
                        let _ = msg.receipt.send(Err("ACP 未将插话加入当前轮次。".into()));
                    }
                    continue;
                }
                let p = &packet["params"];
                // Turn::log retains a test mirror; stream production events
                // directly instead of retaining an unbounded delta transcript.
                if app.is_some() { turn.logs.clear(); }
                match method {
                    Some("session/request_permission") if packet.get("id").is_some() => {
                        if !stopping && p["sessionId"] == conn.session
                            && conn.launch.mode.as_deref() != Some("read-only")
                        {
                            handle_permission(&mut turn, &packet)?;
                        } else {
                            conn.send(&option_result(&packet["id"], None)).await.map_err(|_| UNCERTAIN.to_string())?;
                        }
                    }
                    Some("session/update") if p["sessionId"] == conn.session && p["update"]["sessionUpdate"] == "usage_update" => {
                        if let Some(snapshot) = acp_context(&p["update"], &conn.config_value("model")) {
                            context_usage = snapshot;
                            trace.observe_external(&json!({"context_usage":context_usage}));
                        }
                    }
                    Some("session/update") if p["sessionId"] == conn.session && !stopping => {
                        let update = &p["update"];
                        match update["sessionUpdate"].as_str() {
                            Some(kind @ ("agent_message_chunk"|"agent_thought_chunk")) => {
                                if let Some(chunk) = text_block(&update["content"]) {
                                    if kind == "agent_message_chunk" {
                                        append_bounded(&mut reply, chunk)?;
                                        crate::commands::agent_engine::headless_chunk("delta",chunk,Some(&reply));
                                        turn.log("assistant", chunk, json!({"delta":true}));
                                    } else {
                                        append_bounded(&mut thoughts, chunk)?;
                                        crate::commands::agent_engine::headless_chunk("thinking",chunk,None);
                                        turn.log("thinking", chunk, json!({"delta":true}));
                                    }
                                }
                            }
                            Some("tool_call"|"tool_call_update") => tool_update(&mut turn, &mut tools, update, Some(&provenance_turn), requested_model.as_deref(), capture_trail.as_ref()),
                            Some("plan") => turn.log("plan", "", json!({"plan":update["entries"]})),
                            _ => conn.update_config(update),
                        }
                        if let Some(err) = turn.blocked_reason.take() {
                            return Err(err);
                        }
                    }
                    Some(_) if packet.get("id").is_some() => {
                        conn.send(&invalid_method(&packet["id"])).await.map_err(|_| UNCERTAIN.to_string())?;
                    }
                    _ => {}
                }
            }
        }
    }
}

async fn inspect_catalog_session(conn: &mut Connection, res: &Value, label: &str, progressive: bool, selected_model: Option<&str>) -> Value {
    let (mut models, configured_model, configured_thinking) = model_catalog_from_session(res);
    let mut option_problem = None;
    for m in &mut models {
        let id = m["id"].as_str();
        let is_default = m["id"] == configured_model;
        if progressive && !is_default && id != selected_model {
            // The default model's effort options do not describe other models.
            m.as_object_mut().map(|row| row.remove("thinking"));
            continue;
        }
        let (levels, current) = if is_default {
            thought_levels(&res["configOptions"])
        } else if let Some(id) = id {
            match conn.select_config("model", id).await {
                Ok(()) => thought_levels(&conn.config),
                Err(err) if progressive => {
                    option_problem = Some(err);
                    m.as_object_mut().map(|row| row.remove("thinking"));
                    continue;
                }
                Err(_) => (Vec::new(), None),
            }
        } else { (Vec::new(), None) };
        m["thinking"] = json!(levels);
        if progressive { m["default_thinking"] = json!(current); }
    }
    if !progressive {
        if let Some(orig) = configured_model.as_str() {
            let _ = conn.select_config("model", orig).await;
        }
    }
    let empty = models.is_empty();
    json!({
        "models": models, "thinking_embedded": false, "on_demand_model_options": progressive, "option_problem":option_problem,
        "configured_model": configured_model, "configured_thinking": configured_thinking,
        "source": format!("{label} ACP"), "problem": if empty { json!("empty") } else { Value::Null },
        "warning": if empty { json!("Agent 未公开模型目录") } else { Value::Null },
    })
}

/// Read an ACP provider’s actual advertised models, without a user turn.
pub(in crate::commands) async fn package_catalog(state:&AppState,key:&str,label:&Value,launch:Value,progressive:bool,selected_model:Option<&str>)->AcpResult<Value>{
 let launch:Launch=serde_json::from_value(launch).map_err(|e|format!("无效 ACP 启动项：{e}"))?;
 let label=label.as_str().unwrap_or(key);
    let cli_hint = launch.argv.first().map(String::as_str);
    let qoder = super::qoder_context::is_qoder_agent(key, cli_hint);
    if qoder {
        super::qoder_context::prefetch_windows(cli_hint);
    }
    let cwd = std::env::temp_dir().to_string_lossy().into_owned();
    let (mut conn, _) = Connection::open(state, launch, key, &cwd, None, false).await?;
    let session = conn.rpc("session/new", json!({"cwd": cwd, "mcpServers": []})).await;
    let out = match session {
        Ok(res) => {
            conn.session = res["sessionId"].as_str().unwrap_or_default().to_owned();
            conn.config = res["configOptions"].clone();
            Ok(inspect_catalog_session(&mut conn,&res,label,progressive,selected_model).await)
        }
        Err(err) => Err(err),
    };
    if !conn.session.is_empty() {
        let sid = conn.session.clone();
        let _ = conn.rpc("session/delete", json!({"sessionId": sid})).await;
    }
    let _ = conn.relay.close(state).await;
    let mut catalog = out?;
    if qoder {
        super::qoder_context::enrich_catalog(&mut catalog).await;
    }
    Ok(catalog)
}

#[cfg(test)]
mod catalog_discovery_tests {
    use super::*;
    use tokio::{io::{AsyncBufReadExt, BufReader}, net::{TcpListener, TcpStream}};

    #[tokio::test]
    async fn catalog_options_follow_actual_selected_model_without_probing_other_models() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client = TcpStream::connect(listener.local_addr().unwrap()).await.unwrap();
        let (peer, _) = listener.accept().await.unwrap();
        let options = |model, effort, levels: &[&str]| json!([
            {"id":"model","type":"select","category":"model","currentValue":model,"options":[
                {"value":"a","name":"A"},{"value":"b","name":"B"},{"value":"c","name":"C"}]},
            {"id":"effort","type":"select","category":"thought_level","currentValue":effort,
             "options":levels.iter().map(|v| json!({"value":v})).collect::<Vec<_>>()}
        ]);
        let initial = json!({"sessionId":"fixture","configOptions":options("a","low",&["low","medium"])});
        let mut conn = Connection {
            profile:Value::Null, relay:Relay::fixture(client),
            launch:Launch{registry:None,argv:vec![],mode:None}, agent:"fixture".into(),
            cwd:String::new(), next_id:0, caps:Value::Null, session:"fixture".into(),
            config:initial["configOptions"].clone(), modes:Value::Null, steering:false,
            system_sent:None,last_used:Instant::now(),
        };
        let catalog = timeout(Duration::from_secs(2),
            inspect_catalog_session(&mut conn,&initial,"Fixture",true,None)).await.unwrap();
        assert_eq!(catalog["configured_model"],"a");
        assert_eq!(catalog["models"][0]["thinking"],json!(["low","medium"]));
        assert!(catalog["models"][1].get("thinking").is_none());
        assert!(catalog["models"][2].get("thinking").is_none());
        let mut scratch = [0;1];
        assert_eq!(peer.try_read(&mut scratch).unwrap_err().kind(), std::io::ErrorKind::WouldBlock);

        let selected = options("b","high",&["high","max"]);
        let server = tokio::spawn(async move {
            let (r, mut w) = peer.into_split();
            let mut lines = BufReader::new(r).lines();
            let request: Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
            assert_eq!(request["method"],"session/set_config_option");
            assert_eq!(request["params"]["value"],"b");
            acp_transport::write_packet(&mut w,&json!({
                "jsonrpc":"2.0","id":request["id"],"result":{"configOptions":selected}
            })).await.unwrap();
            // The connection is closed only after this selected model's result.
            assert!(timeout(Duration::from_millis(100),lines.next_line()).await.is_err());
        });
        let catalog = timeout(Duration::from_secs(2),
            inspect_catalog_session(&mut conn,&initial,"Fixture",true,Some("b"))).await.unwrap();
        assert_eq!(catalog["configured_model"],"a");
        assert_eq!(catalog["models"][1]["thinking"],json!(["high","max"]));
        assert!(catalog["models"][2].get("thinking").is_none());
        server.await.unwrap();
    }

    #[test]
    fn orchestrator_thinking_spec_is_recognized() {
        assert!(is_orchestrator_thinking_spec("plan=gemini-4-neon:medium;exec=gemini-4-helium:high"));
        assert!(!is_orchestrator_thinking_spec("high"));
        assert!(!is_orchestrator_thinking_spec("plan=gemini-4-neon"));
    }

    #[tokio::test]
    async fn select_config_passes_embedded_effort_model_without_local_whitelist() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client = TcpStream::connect(listener.local_addr().unwrap()).await.unwrap();
        let (peer, _) = listener.accept().await.unwrap();
        let config = json!([
            {"id":"model","type":"select","category":"model","currentValue":"gemini-4-neon","options":[
                {"value":"gemini-4-neon","name":"Gemini Neon"},
                {"value":"gemini-4-hydrogen","name":"Gemini Hydrogen"}]},
            {"id":"thought_level","type":"select","category":"thought_level","currentValue":"high",
             "options":[{"value":"low"},{"value":"high"}]}
        ]);
        let updated = json!([
            {"id":"model","type":"select","category":"model","currentValue":"gemini-4-hydrogen","options":[
                {"value":"gemini-4-neon","name":"Gemini Neon"},
                {"value":"gemini-4-hydrogen","name":"Gemini Hydrogen"}]},
            {"id":"thought_level","type":"select","category":"thought_level","currentValue":"low",
             "options":[{"value":"low"},{"value":"high"}]}
        ]);
        let mut conn = Connection {
            profile:Value::Null, relay:Relay::fixture(client),
            launch:Launch{registry:None,argv:vec![],mode:None}, agent:"agy".into(),
            cwd:String::new(), next_id:0, caps:Value::Null, session:"fixture".into(),
            config:config.clone(), modes:Value::Null, steering:false,
            system_sent:None,last_used:Instant::now(),
        };
        let server = tokio::spawn(async move {
            let (r, mut w) = peer.into_split();
            let mut lines = BufReader::new(r).lines();
            let request: Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
            assert_eq!(request["method"], "session/set_config_option");
            assert_eq!(request["params"]["configId"], "model");
            assert_eq!(request["params"]["value"], "gemini-4-hydrogen-low");
            acp_transport::write_packet(&mut w, &json!({
                "jsonrpc":"2.0","id":request["id"],"result":{"configOptions":updated}
            })).await.unwrap();
        });
        conn.select_config("model", "gemini-4-hydrogen-low").await.unwrap();
        assert_eq!(conn.config_value("model"), "gemini-4-hydrogen");
        assert_eq!(conn.config_value("thought_level"), "low");
        server.await.unwrap();
    }
}
