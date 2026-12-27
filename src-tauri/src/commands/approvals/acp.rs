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
const MAX_TOOL_LOGS: usize = 256;
const MAX_REPLY_BYTES: usize = 4 * 1024 * 1024;
static SESSIONS: LazyLock<Mutex<HashMap<String, Connection>>> = LazyLock::new(Mutex::default);
static STOPPING: LazyLock<Mutex<HashMap<String, Relay>>> = LazyLock::new(Mutex::default);

type AcpResult<T> = Result<T, String>;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Launch {
    registry: Option<crate::models::RegistryInstall>,
    argv: Vec<String>,
    /// Only set modes which map to a known restriction in this ACP adapter.
    mode: Option<&'static str>,
}

fn built_in_acp(agent: &str) -> bool {
    matches!(agent, "omp" | "agy" | "dsh")
}

fn select_launch(
    agent: &str,
    cfg: &AgentPluginConfig,
    approved_mode: Option<&str>,
) -> Option<Launch> {
    if !cfg.allowed_tools.trim().is_empty()
        || !cfg.disallowed_tools.trim().is_empty()
        || !cfg.extra_args.trim().is_empty()
    {
        // A transport must not silently drop CLI-specific ACLs or flags.
        return None;
    }
    let mode = crate::plugins::agents::resolve_permission_mode(approved_mode, cfg);
    let override_path = Some(cfg.cli_path.trim()).filter(|s| !s.is_empty());
    let extension = cfg.acp_adapter_path.trim();
    let native = built_in_acp(agent);
    let (program, mut args, mode) = match agent {
        "omp" if matches!(mode, "inherit" | "standard") => {
            let (program, args) = crate::commands::agents::omp::resolve_launch(override_path);
            (program, args, None)
        }
        "agy" => {
            // Legacy default uses --mode auto. Confirm a matching named mode
            // through ACP before allowing a request, not from a UI label.
            let target = match mode {
                "inherit" | "standard" | "auto" => "auto",
                "accept-edits" => "accept-edits",
                "plan" | "readonly" => "plan",
                _ => return None,
            };
            let program = override_path
                .map(PathBuf::from)
                .unwrap_or_else(crate::commands::agents::agy::resolve_agy_binary);
            (program, Vec::new(), Some(target))
        }
        "dsh" if matches!(mode, "inherit" | "standard") => {
            let cli = override_path
                .map(str::to_string)
                .or_else(|| find_agent_executable(agent))?;
            let cli = PathBuf::from(cli);
            #[cfg(windows)]
            if cli
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("cmd"))
            {
                let entry = cli
                    .parent()?
                    .join("node_modules/@deepseek-ai/dsh/lib/bin.js");
                let node = PathBuf::from(find_agent_executable("node")?);
                return (entry.is_file()
                    && node.is_absolute()
                    && node.is_file()
                    && node
                        .extension()
                        .is_some_and(|e| e.eq_ignore_ascii_case("exe")))
                .then(|| Launch {
                    registry: None,
                    argv: vec![
                        node.to_string_lossy().into_owned(),
                        entry.to_string_lossy().into_owned(),
                        "--profile".into(),
                        "acp".into(),
                    ],
                    mode: None,
                });
            }
            (cli, vec!["--profile".into()], None)
        }
        // Registry adapters are separate installs. Only run one explicitly
        // configured by the owner, never replace a configured CLI executable.
        "codex" if !extension.is_empty() && override_path.is_none() && mode == "readonly" => {
            (PathBuf::from(extension), Vec::new(), Some("read-only"))
        }
        "claude" if !extension.is_empty() && override_path.is_none() => {
            let target = match mode {
                "default" => "default",
                "plan" => "plan",
                "acceptEdits" => "acceptEdits",
                _ => return None,
            };
            (PathBuf::from(extension), Vec::new(), Some(target))
        }
        "pi" if !extension.is_empty()
            && override_path.is_none()
            && matches!(mode, "inherit" | "standard") =>
        {
            (PathBuf::from(extension), Vec::new(), None)
        }
        _ => return None,
    };
    let program = if program.is_absolute() {
        program
    } else if override_path.is_some() || !native {
        return None; // do not resolve an owner-supplied override in another cwd
    } else {
        PathBuf::from(find_agent_executable(agent)?)
    };
    if !program.is_file() || !program.is_absolute() {
        return None;
    }
    #[cfg(windows)]
    if !program
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
    {
        return None; // no shell wrappers, including .cmd/.bat
    }
    let mut argv = vec![program.to_str()?.to_string()];
    argv.append(&mut args);
    if native {
        argv.push("acp".into());
    }
    Some(Launch { argv, mode, registry: None })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Route {
    Start,
    Resume,
    Legacy,
}

fn route(session: &AgentChatSession, key: &str, cfg: &AgentPluginConfig) -> Route {
    if !session.id.starts_with("chat-") {
        return Route::Legacy;
    }
    if session.transport.as_deref() == Some(TRANSPORT) {
        return Route::Resume;
    }
    if cfg.force_legacy_connection || resume_id(session).is_some() {
        return Route::Legacy;
    }
    if built_in_acp(key)
        || (!cfg.acp_adapter_path.is_empty() && matches!(key, "codex" | "claude" | "pi"))
    {
        Route::Start
    } else {
        Route::Legacy
    }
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

fn api_error(packet: &Value) -> Option<String> {
    let err = packet.get("error")?;
    Some(match err["code"].as_i64() {
        Some(-32000) => "ACP 需要在本地 CLI 登录后才能继续。".into(),
        Some(code) => format!("ACP CLI 拒绝请求（{code}）。请检查 CLI 状态和会话配置。"),
        None => "ACP CLI 返回无效的错误响应".into(),
    })
}

struct Connection {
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
        let mut conn = Self {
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
        let init = conn
            .rpc(
                "initialize",
                json!({
                    "protocolVersion": 1,
                    "clientCapabilities": {},
                    "clientInfo": { "name":"astrism", "title":"Astrism", "version":env!("CARGO_PKG_VERSION") },
                }),
            )
            .await?;
        if init["protocolVersion"] != 1 {
            let _ = conn.relay.close(state).await;
            return Err("本地 CLI 未提供兼容的 ACP v1 协议".into());
        }
        conn.caps = init["agentCapabilities"].clone();
        conn.steering = init["_meta"]["steering"]["supported"] == true;
        Ok((conn, init))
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
                        if let Some(err) = api_error(&packet) {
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
        if self.caps["loadSession"] == true {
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
        let option = config_option(&self.config, category)
            .ok_or_else(|| format!("当前 ACP CLI 没有公开 {category} 选择，未发送消息。"))?;
        let offered = option_choices(&option["options"]);
        let selected = match_choice(&offered, wanted, category == "model")
            .ok_or_else(|| format!("当前 ACP 会话未提供指定的 {category}，未发送消息。"))?;
        if option["currentValue"] == selected {
            return Ok(());
        }
        let id = option["id"]
            .as_str()
            .ok_or("ACP 配置项缺少编号")?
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
        if self.config_value(category) != selected {
            return Err(format!("ACP 未确认 {category} 变更，未发送消息。"));
        }
        Ok(())
    }

    async fn apply_mode(&mut self) -> AcpResult<()> {
        let Some(mode) = self.launch.mode else {
            return Ok(());
        };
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
}

pub(in crate::commands) async fn forget_agent(state: &AppState, agent: &str) {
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
    images: &[PathBuf],
    approval_mode: Option<&str>,
    plugin_cfg: &AgentPluginConfig,
    system_prompt: Option<&str>,
    memory_prompt: Option<&str>,
) -> AcpResult<Option<Value>> {
    let mut route = route(session, key, plugin_cfg);
    // Only unbound chats opt in. Existing sessions keep their original provider.
    let may_start = session.id.starts_with("chat-") && route != Route::Resume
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
        if built_in_acp(key) || !plugin_cfg.acp_adapter_path.is_empty() {
            transport_status(app, session, "使用原会话连接");
        }
        return Ok(None);
    }
    let selected = if let (Some(agent), Some(reg)) = (connection.as_ref(), registry) {
        let mode = crate::plugins::agents::resolve_permission_mode(approval_mode, plugin_cfg);
        let mapped = match (key, mode) {
            (_, "inherit") | ("pi", "standard") => Some(None),
            ("codex", "readonly") => Some(Some("read-only")),
            ("claude", "default") => Some(Some("default")),
            ("claude", "acceptEdits") => Some(Some("acceptEdits")),
            ("claude", "plan") | ("agy", "plan" | "readonly") => Some(Some("plan")),
            ("agy", "auto" | "standard") => Some(Some("auto")),
            ("agy", "accept-edits") => Some(Some("accept-edits")),
            _ => None,
        };
        let compatible = [&plugin_cfg.allowed_tools, &plugin_cfg.disallowed_tools,
            &plugin_cfg.extra_args].iter().all(|s| s.trim().is_empty());
        mapped.filter(|_| compatible).map(|mode| {
            let mut argv = vec![agent.command.clone()];
            argv.extend(agent.adapter.as_ref().unwrap().args.iter().cloned());
            Launch { argv, mode, registry: Some(reg.clone()) }
        })
    } else {
        select_launch(key, plugin_cfg, approval_mode)
    };
    let Some(launch) = selected else {
        if route == Route::Resume {
            return Err(
                "当前 CLI 或工具/权限配置不兼容现有 ACP 会话。未改用其他连接或重发。".into(),
            );
        }
        transport_status(app, session, "当前 CLI 或权限配置不支持 ACP，使用原连接");
        return Ok(None);
    };
    let thinking_resolved = crate::plugins::agents::resolve_thinking(thinking, plugin_cfg);
    let allow_legacy_fallback = route == Route::Start && registry.is_none();
    run_acp_turn(
        Some(app),
        state,
        session,
        key,
        launch,
        route == Route::Resume,
        allow_legacy_fallback,
        false,
        prompt,
        model,
        thinking_resolved.as_deref(),
        images,
        system_prompt,
        memory_prompt,
        false,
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
    images: &[PathBuf],
    system_prompt: Option<&str>,
    memory_prompt: Option<&str>,
    ephemeral: bool,
) -> AcpResult<Value> {
    let profile = custom.adapter.as_ref().ok_or("未配置 ACP 适配器")?;
    let mut argv = vec![custom.command.clone()];
    argv.extend(profile.args.iter().cloned());
    let launch = Launch {
        argv,
        mode: None,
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
        true,
        prompt,
        model,
        thinking,
        images,
        system_prompt,
        memory_prompt,
        ephemeral,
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
            if let Some(levels) = thinking {
                model["thinking"] = levels.clone();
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

/// Ephemeral ACP `session/new` probe feeding the model picker for custom ACP plugins.
pub(in crate::commands) async fn custom_model_catalog(
    state: &AppState,
    custom: &crate::models::CustomAgent,
) -> AcpResult<Value> {
    let profile = custom.adapter.as_ref().ok_or("未配置适配器")?;
    if profile.transport != "acp" {
        return Err("该插件不是 ACP 传输".into());
    }
    let mut argv = vec![custom.command.clone()];
    argv.extend(profile.args.iter().cloned());
    let launch = Launch {
        argv,
        mode: None,
        registry: profile.registry.clone(),
    };
    let cwd = std::env::temp_dir().to_string_lossy().into_owned();
    let (mut conn, _init) = Connection::open(state, launch, &custom.id, &cwd, None, false).await?;
    let session = conn
        .rpc("session/new", json!({"cwd": cwd, "mcpServers": []}))
        .await;
    let sid = session
        .as_ref()
        .ok()
        .and_then(|res| res["sessionId"].as_str().map(str::to_string));
    let out = match session {
        Ok(res) => {
            if let Some(id) = res["sessionId"].as_str() {
                conn.session = id.to_string();
            }
            let (mut models, configured_model, mut configured_thinking) =
                model_catalog_from_session(&res);
            let missing_thinking = models.iter().any(|m| m.get("thinking").is_none());
            if missing_thinking && !models.is_empty() {
                let mut candidates: Vec<String> = Vec::new();
                if let Some(opt) = config_option(&res["configOptions"], "model") {
                    for c in option_choices(&opt["options"]) {
                        if c != "auto" && !candidates.contains(&c) {
                            candidates.push(c);
                        }
                    }
                }
                for m in models.iter().filter_map(|m| m["id"].as_str()) {
                    if m != "auto" && !candidates.iter().any(|c| c == m) {
                        candidates.push(m.to_string());
                    }
                }
                let mut switched_any = false;
                for probe_id in candidates.into_iter().take(6) {
                    let sid_str = conn.session.clone();
                    let Ok(switch) = conn
                        .rpc_with_timeout(
                            "session/set_config_option",
                            json!({"sessionId": sid_str, "configId": "model", "value": probe_id}),
                            Duration::from_secs(20),
                        )
                        .await
                    else {
                        continue;
                    };
                    switched_any = true;
                    let mut levels_cfg = if switch["configOptions"].is_array() {
                        switch["configOptions"].clone()
                    } else {
                        conn.config.clone()
                    };
                    let (mut levels, mut default_th) = thought_levels(&levels_cfg);
                    if levels.is_empty() {
                        levels_cfg = conn.config.clone();
                        let fallback = thought_levels(&levels_cfg);
                        levels = fallback.0;
                        default_th = fallback.1;
                    }
                    if !levels.is_empty() {
                        let lv = json!(levels);
                        for m in models.iter_mut() {
                            m["thinking"] = lv.clone();
                        }
                        if let Some(d) = default_th {
                            configured_thinking = json!(d);
                        }
                        break;
                    }
                }
                let orig = configured_model.as_str().map(str::to_string);
                if switched_any {
                    if let Some(orig) = orig {
                        let sid_str = conn.session.clone();
                        let _ = conn
                            .rpc_with_timeout(
                                "session/set_config_option",
                                json!({"sessionId": sid_str, "configId": "model", "value": orig}),
                                Duration::from_secs(15),
                            )
                            .await;
                    }
                }
            }
            let empty = models.is_empty();
            Ok(json!({
                "models": models,
                "thinking_embedded": false,
                "configured_model": configured_model,
                "configured_thinking": configured_thinking,
                "source": "ACP session/new",
                "problem": if empty { json!("empty") } else { Value::Null },
                "warning": if empty { json!("该 ACP Agent 未在 session/new 中公开模型列表") } else { Value::Null },
            }))
        }
        Err(err) => Err(err),
    };
    if let Some(sid) = sid {
        let _ = conn
            .rpc_with_timeout(
                "session/delete",
                json!({"sessionId": sid}),
                Duration::from_secs(5),
            )
            .await;
    }
    let _ = conn.relay.close(state).await;
    out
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
    is_custom: bool,
    prompt: &str,
    model: Option<&str>,
    thinking: Option<&str>,
    images: &[PathBuf],
    system_prompt: Option<&str>,
    memory_prompt: Option<&str>,
    ephemeral: bool,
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
                Some(conn)
                    if conn.launch == launch
                        && conn.cwd == session.cwd
                        && Some(conn.session.as_str()) == native =>
                {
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
            let capability_missing = if is_custom {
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
                    super::super::herdr::bind_acp_session(app, session, &conn.session, registry_id)
                        .await?;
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
                if !is_custom || config_option(&conn.config, "model").is_some() {
                    conn.select_config("model", model).await?;
                }
            }
            if let Some(thinking) = thinking {
                if !is_custom || config_option(&conn.config, "thought_level").is_some() {
                    conn.select_config("thought_level", thinking).await?;
                }
            }
            Ok::<(), String>(())
        };
        tokio::select! {
            biased;
            _ = &mut cancellation => return Err(CANCELLED.into()),
            result = configured => result?,
        };
        let mut effective_prompt =
            crate::plugins::mirage::prepend_prompt_memory(prompt, memory_prompt);
        let system_prompt = system_prompt.filter(|s| !s.trim().is_empty());
        if let Some(context) = system_prompt.filter(|s| Some(*s) != conn.system_sent.as_deref()) {
            // ACP v1 has no generic system-prompt field. Inject app context
            // once per connection (or when it changes) rather than every turn.
            effective_prompt = format!(
                "<astrism_context>\n{context}\n</astrism_context>\n\n{effective_prompt}"
            );
        }
        let blocks = prompt_blocks(&effective_prompt, images).await?;
        if cancellation.try_recv().is_ok() {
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
        let finished = drive_turn(app, session, &mut conn, turn_id, cancellation).await;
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

fn tool_update(turn: &mut Turn<'_>, tools: &mut HashMap<String, Tool>, update: &Value) {
    let Some(id) = update["toolCallId"]
        .as_str()
        .filter(|s| !s.is_empty() && s.len() <= 256)
    else {
        return;
    };
    let new = !tools.contains_key(id);
    if new && tools.len() >= MAX_TOOL_LOGS {
        return;
    }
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
    let done = matches!(update["status"].as_str(), Some("completed" | "failed"));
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
        scope: "tool",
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
) -> AcpResult<Outcome> {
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
                    if stopping || packet["result"]["stopReason"] == "cancelled" { return Ok(Outcome::Cancelled); }
                    if let Some(err) = api_error(&packet) {
                        return Err(format!("{err} 本轮不会自动重发。"));
                    }
                    let reason = packet["result"]["stopReason"].as_str().unwrap_or("");
                    if !matches!(reason, "end_turn"|"max_tokens"|"max_turn_requests"|"refusal") {
                        return Err(UNCERTAIN.into());
                    }
                    let tools = tools_json(&mut turn, tools);
                    if reply.trim().is_empty() && turn.declined {
                        return Ok(Outcome::Complete(json!({
                            "mode":"approval-denied","reply":"操作未获批准，本轮已结束。","agent_session_id":conn.session,"tools":tools
                        })));
                    }
                    if reply.trim().is_empty() {
                        return Err("ACP 已结束本轮，但没有返回正文。未自动重发。".into());
                    }
                    return Ok(Outcome::Complete(json!({
                        "mode":"acp","reply":reply,"thinking_text":thoughts,"tools":tools,
                        "agent_session_id":conn.session,
                        "actual_model":conn.config_value("model"),
                        "actual_thinking":conn.config_value("thought_level"),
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
                            && conn.launch.mode != Some("read-only")
                        {
                            handle_permission(&mut turn, &packet)?;
                        } else {
                            conn.send(&option_result(&packet["id"], None)).await.map_err(|_| UNCERTAIN.to_string())?;
                        }
                    }
                    Some("session/update") if p["sessionId"] == conn.session && !stopping => {
                        let update = &p["update"];
                        match update["sessionUpdate"].as_str() {
                            Some(kind @ ("agent_message_chunk"|"agent_thought_chunk")) => {
                                if let Some(chunk) = text_block(&update["content"]) {
                                    if kind == "agent_message_chunk" {
                                        append_bounded(&mut reply, chunk)?;
                                        turn.log("assistant", chunk, json!({"delta":true}));
                                    } else {
                                        append_bounded(&mut thoughts, chunk)?;
                                        turn.log("thinking", chunk, json!({"delta":true}));
                                    }
                                }
                            }
                            Some("tool_call"|"tool_call_update") => tool_update(&mut turn, &mut tools, update),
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

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::{TcpListener, TcpStream};

    async fn pair() -> (Connection, Relay) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let addr = listener.local_addr().unwrap();
        let stream = TcpStream::connect(addr).await.unwrap();
        let (peer, _) = listener.accept().await.unwrap();
        let conn = Connection {
            relay: Relay::fixture(stream),
            launch: Launch {
                registry: None,
                argv: Vec::new(),
                mode: None,
            },
            agent: "omp".into(),
            cwd: "/fixture".into(),
            next_id: 0,
            caps: Value::Null,
            session: "fixture-acp-session".into(),
            config: Value::Null,
            modes: Value::Null,
            steering: false,
            system_sent: None,
            last_used: Instant::now(),
        };
        (conn, Relay::fixture(peer))
    }

    fn panel(name: &str) -> AgentChatSession {
        AgentChatSession {
            id: format!("chat-acp-{name}"),
            agent: "omp".into(),
            agent_session_id: Some("hub-fixture".into()),
            ..Default::default()
        }
    }

    fn event(session_id: &str, update: Value) -> Value {
        json!({"jsonrpc":"2.0", "method":"session/update",
            "params":{"sessionId":session_id,"update":update}})
    }

    async fn write(peer: &mut Relay, packet: Value) {
        acp_transport::write_packet(&mut peer.writer, &packet)
            .await
            .unwrap()
    }

    fn approval(id: u64, session: &str) -> Value {
        json!({"jsonrpc":"2.0","id":id,"method":"session/request_permission","params":{
            "sessionId":session, "toolCall":{
                "title":"Inspect fixture","kind":"read", "toolCallId":"t1",
                "locations":[{"path":"/fixture/readme"}]
            },
            "options":[
                {"kind":"allow_always","optionId":"permanent","name":"Remember"},
                {"kind":"allow_once","optionId":"yes-once","name":"Allow once"},
                {"kind":"reject_once","optionId":"no-once","name":"Reject"}
            ]
        }})
    }

    async fn card(sid: &str) -> Card {
        for _ in 0..50 {
            if let Some(found) = herdr_approvals_pending()
                .unwrap()
                .into_iter()
                .find(|c| c.session_id == sid)
            {
                return found;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("expected ACP approval for {sid}");
    }

    #[test]
    fn transport_restore_keeps_identity_and_never_migrates_old_sessions() {
        let mut session = panel("route");
        let mut cfg = AgentPluginConfig::default();
        assert_eq!(route(&session, "omp", &cfg), Route::Start);
        assert_eq!(route(&session, "dsh", &cfg), Route::Start);
        assert_eq!(route(&session, "codex", &cfg), Route::Legacy);
        cfg.acp_adapter_path = "/fixture/codex-acp".into();
        assert_eq!(route(&session, "codex", &cfg), Route::Start);
        cfg.force_legacy_connection = true;
        assert_eq!(route(&session, "omp", &cfg), Route::Legacy);
        cfg.force_legacy_connection = false;
        session.agent_session_id = Some("native-existing".into());
        assert_eq!(route(&session, "omp", &cfg), Route::Legacy);
        session.transport = Some(TRANSPORT.into());
        cfg.force_legacy_connection = true;
        assert_eq!(route(&session, "omp", &cfg), Route::Resume);
    }

    #[test]
    fn model_selection_never_guesses_across_providers() {
        let offered = vec!["p1/model".into(), "p2/model".into(), "p3/unique".into()];
        assert_eq!(match_choice(&offered, "model", true), None);
        assert_eq!(
            match_choice(&offered, "unique", true).as_deref(),
            Some("p3/unique")
        );
        assert_eq!(
            match_choice(&offered, "p2/model", true).as_deref(),
            Some("p2/model")
        );
        assert_eq!(match_choice(&offered, "unique", false), None);
        assert_eq!(
            option_choices(&json!([{"group":"a","options":[{"value":"m"}]}])),
            vec!["m".to_string()]
        );
    }

    #[tokio::test]
    async fn same_connection_handles_two_turns_tool_lifecycle_and_scoped_one_shot_approval() {
        let (mut conn, mut peer) = pair().await;
        let session = panel("two");
        for n in 0..2 {
            let (_cancel, cancellation) = oneshot::channel();
            let id = conn
                .request(
                    "session/prompt",
                    json!({"sessionId":conn.session,"prompt":[]}),
                )
                .await
                .unwrap();
            assert_eq!(id, n + 1);
            let (result, _) = tokio::join!(
                drive_turn(None, &session, &mut conn, id, cancellation),
                async {
                    let req = peer.reader.read().await.unwrap();
                    assert_eq!(req["method"], "session/prompt");
                    assert_eq!(req["id"], id);
                    write(&mut peer, event("different-session", json!({
                        "sessionUpdate":"agent_message_chunk", "content":{"type":"text","text":"foreign"}
                    }))).await;
                    write(&mut peer, event("fixture-acp-session", json!({
                        "sessionUpdate":"agent_thought_chunk", "content":{"type":"text","text":"step"}
                    }))).await;
                    write(&mut peer, event("fixture-acp-session", json!({
                        "sessionUpdate":"tool_call","toolCallId":"t1","kind":"read","title":"Read","status":"pending"
                    }))).await;
                    write(&mut peer, approval(11, "fixture-acp-session")).await;
                    let card = card(&session.id).await;
                    assert!(!card.can_session);
                    assert!(herdr_approval_resolve(
                        "other-session".into(),
                        card.key.clone(),
                        true,
                        None
                    )
                    .await
                    .is_err());
                    let (confirmed, response) = tokio::join!(
                        herdr_approval_resolve(session.id.clone(), card.key, true, None),
                        peer.reader.read(),
                    );
                    confirmed.unwrap();
                    let response = response.unwrap();
                    assert_eq!(response["id"], 11);
                    assert_eq!(response["result"]["outcome"]["optionId"], "yes-once");
                    write(&mut peer, event("fixture-acp-session", json!({
                        "sessionUpdate":"tool_call_update","toolCallId":"t1","status":"completed",
                        "content":[{"type":"content","content":{"type":"text","text":"fixture-read"}}]
                    }))).await;
                    for text in ["ACP ", "answer"] {
                        write(&mut peer, event("fixture-acp-session", json!({
                            "sessionUpdate":"agent_message_chunk","content":{"type":"text","text":text}
                        }))).await;
                    }
                    write(
                        &mut peer,
                        json!({"jsonrpc":"2.0","id":id,"result":{"stopReason":"end_turn"}}),
                    )
                    .await;
                }
            );
            let Outcome::Complete(value) = result.unwrap() else {
                panic!("cancelled")
            };
            assert_eq!(value["reply"], "ACP answer");
            assert_eq!(value["thinking_text"], "step");
            assert_eq!(value["tools"][0]["output"], "fixture-read");
            assert_eq!(value["agent_session_id"], "fixture-acp-session");
        }
    }

    #[tokio::test]
    async fn cancel_drains_pending_approval_without_granting_and_awaits_matching_response() {
        let (mut conn, mut peer) = pair().await;
        let session = panel("cancel");
        let (cancel, cancellation) = oneshot::channel();
        let (result, _) = tokio::join!(
            drive_turn(None, &session, &mut conn, 17, cancellation),
            async {
                write(&mut peer, approval(42, "fixture-acp-session")).await;
                let card = card(&session.id).await;
                cancel.send(()).unwrap();
                let notification = peer.reader.read().await.unwrap();
                assert_eq!(notification["method"], "session/cancel");
                let response = peer.reader.read().await.unwrap();
                assert_eq!(response["id"], 42);
                assert_eq!(response["result"]["outcome"]["outcome"], "cancelled");
                assert!(
                    herdr_approval_resolve(session.id.clone(), card.key, true, None)
                        .await
                        .is_err()
                );
                write(
                    &mut peer,
                    json!({"jsonrpc":"2.0","id":17,"result":{"stopReason":"cancelled"}}),
                )
                .await;
            }
        );
        assert!(matches!(result, Ok(Outcome::Cancelled)));
    }

    #[tokio::test]
    async fn no_replay_on_disconnect_after_request_write() {
        let (mut conn, mut peer) = pair().await;
        let session = panel("lost");
        let (_cancel, cancellation) = oneshot::channel();
        let id = conn
            .request(
                "session/prompt",
                json!({"sessionId":conn.session,"prompt":[]}),
            )
            .await
            .unwrap();
        let (result, _) = tokio::join!(
            drive_turn(None, &session, &mut conn, id, cancellation),
            async move {
                assert_eq!(peer.reader.read().await.unwrap()["id"], id);
                drop(peer); // server could already have run the prompt
            }
        );
        assert!(matches!(result, Err(e) if e == UNCERTAIN));
    }

    #[test]
    fn model_catalog_reads_config_options_and_falls_back_to_models() {
        let res = json!({
            "configOptions": [
                {
                    "type": "select", "id": "model", "category": "model", "currentValue": "auto",
                    "options": [
                        {"value": "auto", "name": "Auto", "description": "Auto select"},
                        {"group": "flagship", "options": [
                            {"value": "qmodel_latest", "name": "Qwen Latest", "description": "flagship"}
                        ]}
                    ]
                },
                {
                    "type": "select", "id": "reasoning_effort", "category": "thought_level", "currentValue": "medium",
                    "options": [{"value": "low"}, {"value": "medium"}, {"value": "high"}]
                }
            ],
            "models": {"currentModelId": "ignored", "availableModels": [{"modelId": "fallback-only"}]}
        });
        let (models, configured, thinking) = model_catalog_from_session(&res);
        assert_eq!(models.len(), 2);
        assert_eq!(models[0]["id"], "auto");
        assert_eq!(models[1]["id"], "qmodel_latest");
        assert_eq!(models[1]["label"], "Qwen Latest");
        assert_eq!(models[1]["thinking"], json!(["low", "medium", "high"]));
        assert_eq!(configured, json!("auto"));
        assert_eq!(thinking, json!("medium"));

        let legacy = json!({
            "models": {
                "currentModelId": "m1",
                "availableModels": [{"modelId": "m1", "name": "Model One", "description": "d"}]
            }
        });
        let (models, configured, thinking) = model_catalog_from_session(&legacy);
        assert_eq!(models.len(), 1);
        assert_eq!(models[0]["id"], "m1");
        assert_eq!(models[0]["label"], "Model One");
        assert_eq!(configured, json!("m1"));
        assert_eq!(thinking, Value::Null);
    }

    #[tokio::test]
    async fn restore_capabilities_choose_load_or_resume() {
        let (mut conn, _) = pair().await;
        assert_eq!(conn.resume_method(), None);
        conn.caps = json!({"sessionCapabilities":{"resume":{}}});
        assert_eq!(conn.resume_method(), Some("session/resume"));
        conn.caps["loadSession"] = json!(true);
        assert_eq!(conn.resume_method(), Some("session/load"));
    }
}
