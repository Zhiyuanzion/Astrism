use super::*;

// ------------------------------------------------- structured agent turns --

/// One panel-owned agent chat session (one logical conversation per project dir).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AgentChatSession {
    pub id: String,
    pub agent: String,
    pub cwd: String,
    /// pi session-id / codex session id / agy conversation id; stable across turns.
    pub agent_session_id: Option<String>,
    /// Pre-binding versions could create a second native file on "continue".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prior_session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transport: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub registry_id: Option<String>,
    pub model: Option<String>,
    pub thinking: Option<String>,
    pub title: String,
    pub created_ms: u64,
    pub updated_ms: u64,
}

/// Result of one agent turn (structured when the agent supports it).
#[derive(Debug, Clone, Default, Serialize)]
pub struct AgentTurnResult {
    pub reply: String,
    pub actual_model: Option<String>,
    pub actual_thinking: Option<String>,
    pub cost_usd: Option<f64>,
    pub turn_usage: Value,
    pub tools: Vec<Value>,
    pub thinking_text: String,
    pub agent_session_id: Option<String>,
    pub mode: String,
}

pub fn block_text(block: &Value) -> String {
    match block {
        Value::String(s) => s.clone(),
        Value::Array(parts) => parts
            .iter()
            .filter_map(|p| {
                if p["type"].as_str() == Some("text") {
                    p["text"].as_str().map(str::to_string)
                } else {
                    None
                }
            })
            .collect::<Vec<_>>()
            .join(""),
        Value::Object(_) => block["text"].as_str().map(str::to_string).unwrap_or_default(),
        _ => String::new(),
    }
}

/// Model/thinking flag conventions per agent.

/// Non-interactive argv per agent. The prompt is always the last argument;
/// herdr `machine.exec` runs argv without a shell, so no quoting hazards.
/// `pi_entry` is the resolved node entry of pi (npm ships a .cmd shim that
/// CreateProcess cannot run directly).

/// Resolve pi's node entry (`%APPDATA%\npm\node_modules\...cli.js`). The npm
/// `pi` shim is a .cmd file, which machine.exec's raw spawn cannot execute.
pub fn pi_cli_entry() -> Option<String> {
    crate::commands::agents::pi::cli_entry().map(|p| p.to_string_lossy().into_owned())
}

/// Use the same native entry points as direct chat, including npm installs.
/// The process cwd and Codex's explicit project root must agree on resume.
pub fn prepare_project_argv(
    agent: &str, cli: &str, cwd: &str, argv: &mut Vec<String>,
) -> Result<(), String> {
    if !matches!(agent, "codex" | "claude") {
        return Ok(());
    }
    let cwd = cwd.trim();
    if !cwd.is_empty() {
        if !Path::new(cwd).is_absolute() || !Path::new(cwd).is_dir() {
            return Err(format!("项目目录不可用，请重新选择项目：{cwd}"));
        }
        if agent == "codex" && argv.get(1).is_some_and(|a| a == "exec") {
            argv.splice(2..2, ["--cd".into(), cwd.into()]);
        }
    }
    let cmd = crate::commands::approvals::native_command_with_path(agent, Some(cli))?;
    let cmd = cmd.as_std();
    let launch = std::iter::once(cmd.get_program()).chain(cmd.get_args())
        .map(|s| s.to_string_lossy().into_owned());
    argv.splice(0..1, launch);
    Ok(())
}

/// Keep bounded one-shot callers unchanged; collaboration uses real pipe
/// activity, never a whole-turn wall clock.
#[derive(Clone, Copy)]
pub enum TurnLimit {
    Background,
    Collaboration,
}

pub fn local_agent_command(
    argv: &[String],
    agent: &str,
    cwd: Option<&str>,
    plugin_cfg: &crate::plugins::agents::AgentPluginConfig,
) -> Result<Command, String> {
    let configured_cli = {
        let trimmed = plugin_cfg.cli_path.trim();
        (!trimmed.is_empty()).then_some(trimmed)
    };
    let (executable, prefix) = if agent == "omp" {
        crate::commands::agents::omp::resolve_launch(configured_cli)
    } else {
        (PathBuf::from(argv.first().ok_or("Agent 缺少启动命令")?), Vec::new())
    };
    let mut cmd = Command::new(executable);
    cmd.args(&prefix).args(&argv[1..]);
    if let Some(dir) = cwd.map(str::trim).filter(|s| !s.is_empty()) { cmd.current_dir(dir); }
    cmd.stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    hide_console(&mut cmd);
    inject_widened_path(&mut cmd);
    Ok(cmd)
}

pub fn custom_agent_command_for(cfg: &crate::HubConfig, agent: &str) -> Option<String> {
    custom_agent_command(cfg, agent)
}

pub fn check_agent_dispatch_allowed_for(
    cfg: &crate::HubConfig,
    agent: &str,
    is_custom: bool,
) -> Result<(), String> {
    check_agent_dispatch_allowed(cfg, agent, is_custom)
}

/// Run one agent turn through the unified `agent_engine`.
pub async fn agent_turn(
    state: &AppState,
    agent: &str,
    cwd: Option<&str>,
    agent_session_id: Option<&str>,
    model: Option<&str>,
    thinking: Option<&str>,
    ephemeral: bool,
    prompt: &str,
    limit: TurnLimit,
    subagent_ext_path: Option<&PathBuf>,
) -> Result<AgentTurnResult, String> {
    crate::commands::agent_engine::invoke_headless(
        state,
        crate::commands::agent_engine::HeadlessInvokeRequest {
            caller: match limit {
                TurnLimit::Collaboration => "swarm",
                TurnLimit::Background => "background",
            },
            agent,
            cwd,
            agent_session_id,
            model,
            thinking,
            permission_mode: None,
            ephemeral,
            prompt,
            limit,
            subagent_ext_path,
            hypernova_worker:None,
        },
    )
    .await
}

/// Execute a built-in or legacy custom CLI headless turn after `agent_engine::prepare_turn_context`.
#[allow(clippy::too_many_arguments)]
pub async fn run_prepared_headless_turn(
    state: &AppState,
    agent: &str,
    cwd: Option<&str>,
    agent_session_id: Option<&str>,
    model: Option<&str>,
    thinking: Option<&str>,
    ephemeral: bool,
    prompt: &str,
    limit: TurnLimit,
    subagent_ext_path: Option<&PathBuf>,
    prepared: crate::commands::agent_engine::PreparedTurnContext,
) -> Result<AgentTurnResult, String> {
    if prepared.custom_cmd.is_none() {
        if let Some(turn) = crate::commands::agents::adapter_for(agent).headless_turn(
            state, cwd, agent_session_id, model, thinking, ephemeral, prompt, &prepared,
        ) {
            return turn.await;
        }
    }
    let custom_cmd = prepared.custom_cmd;
    let plugin_cfg = prepared.plugin_cfg;
    let iris_prompt = prepared.system_prompt;
    let memory_block = prepared.memory_block;
    let effective_prompt =
        crate::plugins::mirage::prepend_prompt_memory(prompt.trim(), memory_block.as_deref());
    let spec = crate::commands::agents::TurnSpec {
        agent_session_id,
        model,
        thinking,
        ephemeral,
        prompt: &effective_prompt,
    };
    let pi_entry = if !plugin_cfg.cli_path.trim().is_empty()
        && Path::new(plugin_cfg.cli_path.trim()).is_file()
        && normalize_agent_key(agent) == "pi"
    {
        Some(plugin_cfg.cli_path.trim().to_string())
    } else {
        pi_cli_entry()
    };
    let custom = custom_cmd.is_some();
    let combined_sys = iris_prompt;
    let argv = match custom_cmd {
        Some(cmd) => vec![cmd, effective_prompt.clone()],
        None => crate::commands::agents::turn_argv_for_with_options(
            agent,
            &spec,
            pi_entry.as_deref(),
            subagent_ext_path.map(std::path::Path::new),
            &plugin_cfg,
            combined_sys.as_deref(),
        )?,
    };
    // npm's Windows .cmd shims cannot be passed to raw machine.exec.
    // Resolve the executable directly, never interpolate a prompt into cmd.exe.
    #[cfg(windows)]
    let argv = {
        let mut argv = argv;
        if !custom && matches!(agent, "claude" | "dsh") {
            if let Some(bin) = find_agent_executable_with_plugin(agent, &plugin_cfg)
                .filter(|p| p.ends_with(".cmd"))
            {
                let modules = Path::new(&bin).parent().unwrap_or(Path::new(".")).join("node_modules");
                let claude = modules.join("@anthropic-ai/claude-code/bin/claude.exe");
                let dsh = modules.join("@deepseek-ai/dsh/lib/bin.js");
                if agent == "claude" && claude.is_file() {
                    argv[0] = claude.to_string_lossy().into_owned();
                } else if agent == "dsh" && dsh.is_file() {
                    argv[0] = "node".to_string();
                    argv.insert(1, dsh.to_string_lossy().into_owned());
                }
            } else if !plugin_cfg.cli_path.trim().is_empty()
                && Path::new(plugin_cfg.cli_path.trim()).is_file()
            {
                argv[0] = plugin_cfg.cli_path.trim().to_string();
            }
        } else if !custom && !plugin_cfg.cli_path.trim().is_empty()
            && Path::new(plugin_cfg.cli_path.trim()).is_file()
            && normalize_agent_key(agent) != "pi"
        {
            argv[0] = plugin_cfg.cli_path.trim().to_string();
        }
        argv
    };
    let mut argv = argv;
    let canonical = normalize_agent_key(agent);
    let native_project = !custom && matches!(canonical.as_str(), "claude" | "codex");
    if native_project {
        prepare_project_argv(&canonical, &plugin_cfg.cli_path, cwd.unwrap_or_default(), &mut argv)?;
    }
    let bridge = state.mcp.as_deref().filter(|_| !custom);
    #[cfg(test)]
    let use_fixture = state.herdr.fixture.is_some();
    #[cfg(not(test))]
    let use_fixture = false;
    let (stdout, stderr, exit, timed_out) =
        if !use_fixture && (native_project || bridge.is_some() || matches!(limit, TurnLimit::Collaboration)) {
            let bridge_session_id = agent_session_id.map(str::trim).unwrap_or("");
            let mut _mcp_cfg = None;
            let canonical = normalize_agent_key(agent);
            if let Some(bridge) = bridge.filter(|_| canonical == "codex") {
                let extra = bridge.codex_mcp_args(bridge_session_id);
                let insert_at = argv
                    .iter()
                    .position(|a| a == "--")
                    .unwrap_or_else(|| argv.len().saturating_sub(1));
                argv.splice(insert_at..insert_at, extra);
            } else if let Some(bridge) = bridge.filter(|_| canonical == "claude") {
                let cfg_guard = bridge.write_claude_mcp_config(bridge_session_id)?;
                let extra = crate::plugins::agents::claude::mcp_args(cfg_guard.path());
                let insert_at = argv.len().saturating_sub(1);
                argv.splice(insert_at..insert_at, extra);
                _mcp_cfg = Some(cfg_guard);
            }
            let mut cmd = local_agent_command(&argv, if custom { "custom" } else { &canonical }, cwd, &plugin_cfg)?;
            if let Some(bridge) = bridge { bridge.apply_env(&mut cmd, bridge_session_id); }
            let out = long_turn::run(cmd).await?;
            (out.stdout, out.stderr, out.exit, false)
        } else {
            let mut params = json!({ "argv": argv });
            if let Some(dir) = cwd.map(str::trim).filter(|s| !s.is_empty()) {
                params["cwd"] = json!(dir);
            }
            let res = herdr_request(
                state,
                "machine.exec",
                params,
                None,
            )
            .await?;
            let stdout = String::from_utf8_lossy(
                &base64_decode(res["stdout"].as_str().unwrap_or_default()),
            )
            .into_owned();
            let stderr = String::from_utf8_lossy(
                &base64_decode(res["stderr"].as_str().unwrap_or_default()),
            )
            .into_owned();
            let exit = res["exit_code"]
                .as_i64()
                .or_else(|| res["exitCode"].as_i64())
                .unwrap_or(0);
            (stdout, stderr, exit, res["timed_out"] == true)
        };
    if !custom && agent == "dsh" && stdout.lines().filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .any(|ev| ev["type"] == "final" && ev["reason"]["error"].is_object()) {
        return Err("DSH 未完成回复，请检查本机配置与额度".into());
    }
    let mut result = if custom {
        AgentTurnResult { reply: stdout.trim().to_string(), mode: "text".into(), ..Default::default() }
    } else {
        crate::commands::agents::adapter_for(agent).parse_turn_output(&stdout, agent_session_id, &AgentTurnResult::default())
    };
    let structured_error = stdout.lines().rev().find_map(|line| {
        let ev = serde_json::from_str::<Value>(line).ok()?;
        match ev["type"].as_str()? {
            "turn.failed" => ev["error"]["message"].as_str(),
            "error" => ev["message"].as_str(),
            "message_end" => ev["message"]["errorMessage"].as_str(),
            _ => None,
        }.map(str::to_owned)
    });
    // Only a confirmed clean exit without a reported failure may be nudged.
    if exit != 0 || timed_out || (matches!(limit, TurnLimit::Collaboration) && structured_error.is_some())
        || (result.reply.trim().is_empty() && !matches!(limit, TurnLimit::Collaboration)) {
        let diagnostic = structured_error
            .or_else(|| stderr.lines().rev().find(|l| !l.trim().is_empty()).map(str::to_owned))
            .unwrap_or_else(|| {
                if timed_out {
                    "Agent 无输出超时，未自动重试".into()
                } else if exit != 0 {
                    format!("进程退出码 {exit}")
                } else {
                    "请检查模型和连接，或稍后重试".into()
                }
            });
        return Err(format!("{agent} 未完成回复。{}", diagnostic.chars().take(400).collect::<String>()));
    }
    if result.agent_session_id.is_none() {
        result.agent_session_id = agent_session_id.map(str::to_string);
    }
    if !custom {
        crate::agent_hooks::commit_session_turn_context(
            result.agent_session_id.as_deref().unwrap_or(""),
            memory_block.as_deref(),
        );
    }
    Ok(result)
}

pub fn base64_decode(s: &str) -> Vec<u8> {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD
        .decode(s.trim())
        .unwrap_or_default()
}

/// Run one turn on a registered chat session; persists model/thinking changes
/// and the agent's own session id, emits structured `herdr-log` events.
/// Short human summary of a tool call's arguments, e.g. `读取 a.rs` / `编辑 b.rs` / `命令 ls`.
pub fn summarize_tool_args(tool_name: &str, args: &Value) -> String {
    let label = match tool_name {
        "read" => "读取",
        "write" | "edit" => "编辑",
        "bash" => "命令",
        "find" => "查找",
        "ls" => "列目录",
        "herdr_delegate" => "委派",
        "galaxia_disperse" => "色散委派",
        "galaxia_handoff" => "移交",
        "galaxia_list_agents" => "查看代理",
        "lumen_get_state" => "读取状态",
        "lumen_update_state" => "更新状态",
        "mirage_search" => "检索记忆",
        "iris_render" => "渲染界面",
        "iris_edit_intent" => "改文件意图",
        other => other,
    };
    let target = args["path"]
        .as_str()
        .or_else(|| args["file_path"].as_str())
        .or_else(|| args["cwd"].as_str())
        .map(str::to_string)
        .or_else(|| args["command"].as_str().map(str::to_string))
        .or_else(|| args["task"].as_str().map(str::to_string))
        .unwrap_or_default();
    if target.is_empty() {
        label.to_string()
    } else {
        format!("{label} {}", target.chars().take(120).collect::<String>())
    }
}

/// Forward herdr_delegate tool activity to the swarm panel (hub-delegate).
pub fn forward_delegate_event(
    app: &AppHandle,
    session_id: &str,
    tool_name: &str,
    args: &Value,
    phase: &str,
    text: Option<&str>,
) {
    if tool_name != "herdr_delegate" {
        return;
    }
    let _ = app.emit(
        "hub-delegate",
        json!({
            "session_id": session_id,
            "agent": args["agent"].as_str().unwrap_or("codex"),
            "task": args["task"].as_str().unwrap_or(""),
            "phase": phase,
            "text": text.unwrap_or(""),
        }),
    );
}

pub async fn forget_market_connection(state: &AppState, agent: &crate::models::CustomAgent) {
    crate::commands::approvals::acp::forget_agent(state, &agent.id).await;
    onboarding::cleanup_registry(agent);
}

pub fn check_agent_dispatch_allowed(
    cfg: &crate::models::HubConfig,
    agent: &str,
    custom: bool,
) -> Result<(), String> {
    let key = normalize_agent_key(agent);
    if custom {
        if cfg.agent_disabled.iter().any(|d| normalize_agent_key(d) == key) {
            return Err("此 Agent 已停用，请在插件页启用".into());
        }
        return Ok(());
    }
    if onboarding::is_generated_id(&key) {
        return Err("此 Agent 插件已卸载".into());
    }
    crate::plugins::require_agent(&cfg.plugins, agent)?;
    let canonical = crate::plugins::agents::canonical_key(agent);
    if cfg
        .agent_disabled
        .iter()
        .any(|d| crate::plugins::agents::canonical_key(d) == canonical && canonical.is_some())
    {
        let plugin_id = crate::plugins::agents::plugin_id_for(agent).unwrap_or(agent);
        return Err(format!("插件 {plugin_id} 已停用，请在插件面板启用"));
    }
    Ok(())
}

/// Use the same transport (including approvals and image inputs) for
/// Panel-created sessions and imported transcripts. Never fall through to a
/// text-only adapter after an interactive request fails.
pub async fn dispatch_chat_turn(
    app: &AppHandle, state: &AppState, session: &AgentChatSession, prompt: &str,
    model: Option<&str>, thinking: Option<&str>, attachments: Option<Vec<String>>,
    approval_mode: Option<String>,
    plan_acceptance: Option<crate::commands::hypernova::PlanAcceptance>,
) -> Result<Value, String> {
    let mut run = crate::agent_hooks::Run::begin_checked(app, session).await?;
    let mut result = Box::pin(dispatch_chat_inner(app, state, session, prompt, model, thinking, attachments, approval_mode, plan_acceptance)).await;
    if let Some(watch) = run.trail.take() {
        let files = watch.finish().await;
        if let Ok(value) = &mut result {
            if !files.is_empty() { value["trail_files"] = json!(files); }
        }
    }
    run.outcome = match &result {
        Ok(value) if value["mode"] == "approval-denied" => "denied",
        Ok(_) => "success",
        Err(_) => "error",
    };
    result
}

pub async fn dispatch_chat_inner(
    app: &AppHandle,
    state: &AppState,
    session: &AgentChatSession,
    prompt: &str,
    model: Option<&str>,
    thinking: Option<&str>,
    attachments: Option<Vec<String>>,
    approval_mode: Option<String>,
    plan_acceptance: Option<crate::commands::hypernova::PlanAcceptance>,
) -> Result<Value, String> {
    if plan_acceptance.is_some()&&!crate::commands::aureole_agent::is_native(&session.agent){return Err("仅 Aureole 支持执行已审阅计划".into());}
    let canonical = crate::plugins::agents::canonical_key(&session.agent).unwrap_or(&session.agent);
    let trace = crate::commands::agent_engine::TraceHandle::start(
        "chat",
        &session.agent,
        canonical,
        &session.cwd,
        &session.id,
        model,
        thinking,
        prompt,
    );
    if crate::commands::aureole_agent::is_native(&session.agent) {
        {
            let cfg = state.config.read().await;
            if let Err(err) = check_agent_dispatch_allowed(&cfg, &session.agent, false) {
                trace.finish_err(&err);
                return Err(err);
            }
        }
        if attachments.as_ref().is_some_and(|items| !items.is_empty()) {
            let err = "Aureole 当前仅支持文本输入".to_string();
            trace.finish_err(&err);
            return Err(err);
        }
        trace.set_transport("native-agent", None);
        trace.stage("Aureole", "内置模型工具循环", "active", 0, "使用已配置的模型网关", None);
        let turn = Box::pin(crate::commands::hypernova::dispatch(app, state, session, prompt, model, thinking, approval_mode.as_deref(), plan_acceptance, &trace));
        let res = crate::commands::run_control::controlled(app, &session.id, turn).await;
        match &res {
            Ok(val) => trace.finish_ok(val["reply"].as_str().unwrap_or_default().chars().count()),
            Err(err) => trace.finish_err(err),
        }
        return res;
    }
    if let Some(custom) = onboarding::installed(state, &session.agent).await? {
        let is_acp = custom.adapter.as_ref().is_some_and(|a| a.transport == "acp");
        trace.set_transport(if is_acp { "herdr-acp (custom/registry)" } else { "custom-adapter-cli" }, None);
        trace.stage(
            "Agent Adapter",
            "扩展/Registry 插件调用",
            "active",
            0,
            format!("插件 {} · 传输 {}", custom.id, if is_acp { "Herdr 保活 + ACP" } else { "CLI" }),
            None,
        );
        let input = if is_acp {
            crate::commands::attachments::prepare(app, &custom.id, prompt, attachments).await?
        } else {
            if attachments.as_ref().is_some_and(|a| !a.is_empty()) {
                let err = "该 CLI Agent 插件暂仅支持文本消息".to_string();
                trace.finish_err(&err);
                return Err(err);
            }
            crate::commands::attachments::Prepared {
                prompt: prompt.to_string(),
                images: Vec::new(),
            }
        };
        let usage = crate::plugins::gateway::external_usage::ExternalTurn::start(state, canonical, &session.id, model);
        let res = Box::pin(onboarding::send(
            Some(app),
            state,
            &custom,
            session,
            &input.prompt,
            model,
            thinking,
            approval_mode.as_deref(),
            &input.images,
            false,
            &trace,
        ))
        .await;
        usage.finish_traced(res.as_ref().map_err(String::as_str), &trace);
        match &res {
            Ok(val) => trace.finish_ok(val["reply"].as_str().unwrap_or_default().chars().count()),
            Err(err) => trace.finish_err(err),
        }
        return res;
    }
    let prepared = match Box::pin(crate::commands::agent_engine::prepare_turn_context(
        state,
        &trace,
        &session.agent,
        &session.cwd,
        prompt,
        &session.id,
        session.agent_session_id.as_deref(),
        approval_mode.as_deref(),
        true,
    ))
    .await
    {
        Ok(p) => p,
        Err(err) => {
            trace.finish_err(&err);
            return Err(err);
        }
    };
    let custom = prepared.custom_cmd.is_some();
    let plugin_cfg = prepared.plugin_cfg;
    let iris_prompt = prepared.system_prompt;
    let memory_block = prepared.memory_block;
    let adapter = crate::commands::agents::adapter_for(&session.agent);
    let key = if custom { "custom" } else { adapter.key() };
    let input = crate::commands::attachments::prepare(app, key, prompt, attachments).await?;
    if !custom || session.transport.as_deref() == Some(crate::commands::approvals::acp::TRANSPORT) {
        let usage = crate::plugins::gateway::external_usage::ExternalTurn::start(state, canonical, &session.id, model);
        match Box::pin(crate::commands::approvals::acp::maybe_turn(
            app, state, session, key, &input.prompt, model, thinking, &input.images,
            approval_mode.as_deref(), &plugin_cfg, iris_prompt.as_deref(), memory_block.as_deref(), &trace,
        )).await {
            Ok(Some(result)) => {
                usage.finish_traced(Ok(&result), &trace);
                trace.set_transport("herdr-acp", None);
                trace.stage("Herdr + ACP", "ACP 保活通道执行完成", "active", 0, "通过 Herdr Relay 保活连接完成本轮调用", None);
                crate::agent_hooks::commit_session_turn_context(&session.id, memory_block.as_deref());
                trace.finish_ok(result["reply"].as_str().unwrap_or_default().chars().count());
                return Ok(result);
            }
            Ok(None) if !custom && adapter.native_acp().is_some() => {
                usage.skip();
                let err = adapter.native_acp().unwrap().required_message.to_string();
                trace.finish_err(&err);
                return Err(err);
            }
            Ok(None) => {
                usage.skip();
                trace.stage("Herdr + ACP", "回退至原生 CLI 通道", "fallback", 0, "未命中 ACP 适配器或已有旧 CLI 会话绑定，降级到本地 CLI 执行", None);
            }
            Err(err) => {
                usage.finish_traced(Err(&err), &trace);
                trace.set_transport("herdr-acp", None);
                trace.finish_err(&err);
                return Err(err);
            }
        }
    }
    let usage = crate::plugins::gateway::external_usage::ExternalTurn::start(state, canonical, &session.id, model);
    let result = match key {
        "codex" => {
            trace.set_transport("codex-cli", Some("回退 Codex 原生 CLI".into()));
            Box::pin(crate::commands::approvals::codex_turn(app, session, &input.prompt, model, thinking, &input.images, approval_mode.as_deref(), &plugin_cfg, state.mcp.as_deref(), iris_prompt.as_deref(), memory_block.as_deref())).await
        }
        "claude" => {
            trace.set_transport("claude-cli", Some("回退 Claude 原生 CLI".into()));
            Box::pin(crate::commands::approvals::claude_turn(app, session, &input.prompt, model, thinking, &input.images, approval_mode.as_deref(), &plugin_cfg, state.mcp.as_deref(), iris_prompt.as_deref(), memory_block.as_deref())).await
        }
        _ if !custom && adapter.streams() => {
            trace.set_transport("streaming-cli", Some("回退流式 CLI".into()));
            let turn = Box::pin(streaming_agent_turn(app, state, session, &input.prompt, model, thinking, &input.images, &plugin_cfg, iris_prompt.as_deref(), memory_block.as_deref(), &trace));
            crate::commands::run_control::controlled(app, &session.id, turn).await
        },
        _ => {
            trace.set_transport("legacy-cli", Some("回退通用无头 CLI".into()));
            let turn = Box::pin(run_prepared_headless_turn(
                state,
                &session.agent,
                Some(&session.cwd),
                session.agent_session_id.as_deref(),
                model,
                thinking,
                false,
                &input.prompt,
                TurnLimit::Background,
                Some(&state.subagent_ext_path),
                crate::commands::agent_engine::PreparedTurnContext {
                    custom_cmd: if custom { custom_agent_command(&*state.config.read().await, &session.agent) } else { None },
                    plugin_cfg: plugin_cfg.clone(),
                    system_prompt: iris_prompt.clone(),
                    memory_block: memory_block.clone(),
                    is_resumed: prepared.is_resumed,
                },
            )).await;
            turn.map(|turn| json!({
                "reply": turn.reply,
                "actual_model": turn.actual_model,
                "actual_thinking": turn.actual_thinking,
                "thinking_text": turn.thinking_text,
                "cost_usd": turn.cost_usd,
                "turn_usage": turn.turn_usage,
                "tools": turn.tools,
                "agent_session_id": turn.agent_session_id,
                "tokens_out": Value::Null,
                "duration_ms": Value::Null,
                "tok_per_sec": Value::Null,
                "mode": turn.mode,
            }))
        }
    };
    usage.finish_traced(result.as_ref().map_err(String::as_str), &trace);
    if result.is_ok() && !custom && (matches!(key, "codex" | "claude") || adapter.streams()) {
        crate::agent_hooks::commit_session_turn_context(&session.id, memory_block.as_deref());
    }
    match &result {
        Ok(val) => trace.finish_ok(val["reply"].as_str().unwrap_or_default().chars().count()),
        Err(err) => trace.finish_err(err),
    }
    result
}

#[allow(clippy::too_many_arguments)]
pub async fn send_agent_session_internal(
    app: &AppHandle,
    state: &AppState,
    session_id: String,
    prompt: String,
    model: Option<String>,
    thinking: Option<String>,
    attachments: Option<Vec<String>>,
    approval_mode: Option<String>,
    plan_acceptance: Option<crate::commands::hypernova::PlanAcceptance>,
) -> Result<Value, String> {
    let session = state
        .agent_sessions
        .read()
        .await
        .iter()
        .find(|s| s.id == session_id)
        .cloned()
        .ok_or_else(|| "找不到会话".to_string())?;
    let effective_model = model
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| session.model.clone());
    let effective_thinking = thinking
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        // An explicit model with no level means "use its default". Never
        // carry the previous model's override into the next request.
        .or_else(|| if model.is_none() { session.thinking.clone() } else { None });

    let mut result = Box::pin(dispatch_chat_turn(
        app, state, &session, &prompt, effective_model.as_deref(),
        effective_thinking.as_deref(), attachments, approval_mode, plan_acceptance,
    )).await;

    if let Err(err) = &result {
        let _ = app.emit(
            "herdr-log",
            HerdrLogEvent {
                session_id: session.id.clone(),
                seq: None,
                kind: "error".to_string(),
                content: err.clone(),
                timestamp_ms: now_ms(),
                raw: None,
            },
        );
    }

    let agent_session_id_from_turn = match &result {
        Ok(v) => v["agent_session_id"].as_str().map(str::to_string),
        Err(_) => None,
    };
    let effective_native_sid = agent_session_id_from_turn
        .clone()
        .or_else(|| session.agent_session_id.clone());
    let native_title = if let Some(nsid) = effective_native_sid {
        let agent_for_title = session.agent.clone();
        tokio::task::spawn_blocking(move || {
            crate::commands::transcripts::lookup_native_session_title(&agent_for_title, &nsid)
        })
        .await
        .ok()
        .flatten()
    } else {
        None
    };

    update_agent_sessions(state, |sessions| {
        let s = sessions
            .iter_mut()
            .find(|s| s.id == session_id)
            .ok_or_else(|| "找不到会话".to_string())?;
        s.updated_ms = now_ms();
        if let Some(m) = effective_model {
            s.model = Some(m);
        }
        s.thinking = effective_thinking;
        if let Some(sid) = agent_session_id_from_turn {
            s.agent_session_id = Some(sid);
        }
        if let Some(ref title) = native_title {
            if !title.is_empty() && title != &s.title {
                s.title = title.clone();
            }
        }
        Ok(())
    })
    .await?;

    if let (Ok(v), Some(title)) = (&mut result, native_title) {
        if let Some(obj) = v.as_object_mut() {
            obj.insert("title".to_string(), serde_json::Value::String(title));
        }
    }

    result
}

#[tauri::command]
pub async fn herdr_agent_send(
    app: AppHandle,
    state: State<'_, AppState>,
    session_id: String,
    prompt: String,
    model: Option<String>,
    thinking: Option<String>,
    attachments: Option<Vec<String>>,
    approval_mode: Option<String>,
    plan_acceptance: Option<crate::commands::hypernova::PlanAcceptance>,
) -> Result<Value, String> {
    send_agent_session_internal(
        &app,
        &state,
        session_id,
        prompt,
        model,
        thinking,
        attachments,
        approval_mode,
        plan_acceptance,
    )
    .await
}

