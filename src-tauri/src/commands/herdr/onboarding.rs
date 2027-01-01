//! Discover local Agent plugins without executing them. All ACP plugins run
//! through the unified Herdr keep-alive + ACP transport engine.
use super::*;
use crate::commands::approvals::acp;
use crate::models::{AgentAdapterProfile, CustomAgent, TranscriptStoreSpec};
use std::process::Stdio;
mod registry;
pub(crate) use registry::root as registry_root;
pub use registry::*;

#[tauri::command]
pub fn agent_adapter_guide() -> &'static str {
    crate::builtin_skills::AGENT_ADAPTER.content
}

fn argv_for_agent(agent: &CustomAgent) -> Result<Vec<String>, String> {
    let profile = agent.adapter.as_ref().ok_or("未配置适配器")?;
    let mut argv = vec![agent.command.clone()];
    argv.extend(profile.args.iter().cloned());
    Ok(argv)
}

fn command_for_cli(agent: &CustomAgent, cwd: &str) -> Result<Command, String> {
    let profile = agent.adapter.as_ref().ok_or("未配置适配器")?;
    if !Path::new(cwd).is_absolute() || !Path::new(cwd).is_dir() {
        return Err("请选择有效的项目绝对路径".into());
    }
    let mut cmd = Command::new(&agent.command);
    inject_widened_path(&mut cmd);
    cmd.args(&profile.args).current_dir(cwd).kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(0x08000000);
    Ok(cmd)
}

async fn run_cli(
    agent: &CustomAgent,
    cwd: &str,
    prompt: &str,
) -> Result<Value, String> {
    let mut cmd = command_for_cli(agent, cwd)?;
    let output = tokio::time::timeout(
        Duration::from_secs(560),
        cmd.arg(prompt)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output(),
    )
    .await
    .map_err(|_| "CLI 超时")?
    .map_err(|e| format!("无法启动 CLI：{e}"))?;
    if !output.status.success() {
        return Err(format!("CLI 退出：{}", output.status));
    }
    let reply = String::from_utf8(output.stdout).map_err(|_| "CLI 输出不是 UTF-8")?;
    if reply.trim().is_empty() {
        return Err("CLI 未返回文本".into());
    }
    Ok(json!({"reply":reply.trim(),"mode":"cli"}))
}

#[derive(Deserialize)]
struct AdapterManifest {
    #[serde(rename = "apiVersion")]
    version: u8,
    name: String,
    description: String,
    transport: String,
    command: String,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default)]
    models: Option<Value>,
    #[serde(default)]
    permissions: Option<Value>,
    #[serde(default)]
    transcripts: Option<TranscriptStoreSpec>,
}

pub(crate) fn manifest_catalog(
    profile: &crate::models::AgentAdapterProfile,
) -> Result<Option<Value>, String> {
    let Some(raw) = profile.models.as_ref() else {
        return Ok(None);
    };
    let entries = raw.as_array().ok_or("adapter.models 必须是数组")?;
    if entries.is_empty() {
        return Err("adapter.models 不能为空数组；不提供静态模型目录时请移除 models 字段".into());
    }
    let mut models = Vec::with_capacity(entries.len());
    let mut seen = std::collections::HashSet::new();
    for (i, entry) in entries.iter().enumerate() {
        if !entry.is_string() && !entry.is_object() {
            return Err(format!("adapter.models[{i}] 必须是字符串或对象"));
        }
        let id = if let Some(s) = entry.as_str() {
            s.trim().to_string()
        } else {
            entry["id"].as_str().unwrap_or("").trim().to_string()
        };
        if id.is_empty() {
            return Err(format!("adapter.models[{i}] 缺少非空字符串 id"));
        }
        if !seen.insert(id.clone()) {
            return Err(format!("adapter.models 存在重复模型 id：{id}"));
        }
        if entry.get("label").is_some_and(|v| !v.is_string()) {
            return Err(format!("模型 {id} 的 label 必须是字符串"));
        }
        if entry.get("sub").is_some_and(|v| !v.is_string()) {
            return Err(format!("模型 {id} 的 sub 必须是字符串"));
        }
        if let Some(thinking) = entry.get("thinking") {
            let levels = thinking
                .as_array()
                .ok_or_else(|| format!("模型 {id} 的 thinking 必须是字符串数组"))?;
            for lv in levels {
                if !lv.as_str().is_some_and(|s| !s.trim().is_empty()) {
                    return Err(format!("模型 {id} 的 thinking 含有无效思考等级"));
                }
            }
        }
        let label = entry["label"].as_str().unwrap_or(&id);
        let sub = entry["sub"].as_str().unwrap_or("");
        let mut model = json!({"id": id, "label": label, "sub": sub});
        if let Some(thinking) = entry.get("thinking") {
            model["thinking"] = thinking.clone();
        }
        models.push(model);
    }
    Ok(Some(json!({
        "models": models,
        "thinking_embedded": false,
        "configured_model": Value::Null,
        "configured_thinking": Value::Null,
        "source": "manifest",
        "problem": Value::Null,
        "warning": Value::Null,
    })))
}

#[tauri::command]
pub async fn agent_adapter_candidates() -> Result<Value, String> {
    tokio::task::spawn_blocking(discover).await.map_err(|e| e.to_string())
}

fn discover() -> Value {
    let mut plugins = Vec::new();
    let mut errors = Vec::new();

    let root = catalog::home_dir_path().join(".astrism/agents");
    if root.is_absolute() && root.exists() {
        let entries = std::fs::read_dir(&root).map_err(|e| errors.push(e.to_string()));
        for entry in entries.into_iter().flatten().flatten() {
            let file = entry.path().join("agent.json");
            if !file.is_file() { continue; }
            let parsed = std::fs::File::open(&file).map_err(|e| e.to_string()).and_then(|f| {
                use std::io::Read;
                let mut data = Vec::new();
                f.take(131073).read_to_end(&mut data).map_err(|e| e.to_string())?;
                if data.len() > 131072 { return Err("清单超过 128 KB".to_string()); }
                serde_json::from_slice::<AdapterManifest>(&data).map_err(|e| e.to_string())
            });
            match parsed {
                Ok(m) => plugins.push(json!({"apiVersion":m.version,"name":m.name,
                    "description":m.description,"transport":m.transport,"command":m.command,"args":m.args,
                    "models":m.models,"permissions":m.permissions,"transcripts":m.transcripts})),
                Err(e) => errors.push(format!("{} · {e}",file.display())),
            }
        }
    }
    json!({"plugins":plugins,"errors":errors})
}

fn next_id() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    format!("ext-{}-{}", now_ms(), NEXT.fetch_add(1, Ordering::Relaxed))
}

async fn generate(state: &AppState, manifest: AdapterManifest) -> Result<CustomAgent, String> {
    let AdapterManifest { version, name, description, command, args, transport, models, permissions, transcripts } = manifest;
    if let Some(spec) = transcripts.as_ref() {
        if spec.format != "claude" || spec.root.trim().is_empty() || spec.root.chars().any(char::is_control) {
            return Err("transcripts 声明无效：format 仅支持 claude，root 不能为空且不含控制字符".into());
        }
    }
    if let Some(m) = models.as_ref() {
        let arr = m.as_array().ok_or("插件 adapter.models 必须是数组")?;
        if arr.is_empty() {
            return Err("插件 adapter.models 不能为空数组；不提供静态模型目录时请移除 models 字段".into());
        }
        let mut seen = std::collections::HashSet::new();
        for (i, entry) in arr.iter().enumerate() {
            let id = if let Some(s) = entry.as_str() {
                s.trim()
            } else if entry.is_object() {
                entry["id"].as_str().unwrap_or("").trim()
            } else {
                return Err(format!("插件 adapter.models[{i}] 必须是字符串或对象"));
            };
            if id.is_empty() || !seen.insert(id) {
                return Err(format!("插件 adapter.models[{i}] 的 id 为空或重复：{id}"));
            }
            if let Some(t) = entry.get("thinking") {
                if !t.as_array().is_some_and(|levels| levels.iter().all(|lv| lv.as_str().is_some_and(|s| !s.trim().is_empty()))) {
                    return Err(format!("插件模型 {id} 的 thinking 必须是非空字符串数组"));
                }
            }
        }
    }
    if let Some(p) = permissions.as_ref() {
        let arr = p.as_array().ok_or("插件 adapter.permissions 必须是数组")?;
        for (i, item) in arr.iter().enumerate() {
            if !item["value"].as_str().is_some_and(|s| !s.trim().is_empty())
                || !item["label"].as_str().is_some_and(|s| !s.trim().is_empty())
            {
                return Err(format!("插件 adapter.permissions[{i}] 必须包含非空字符串 value 和 label"));
            }
        }
    }
    if version != 1 || name.trim().is_empty() || name.encode_utf16().count() > 60
        || description.trim().is_empty() || description.encode_utf16().count() > 400
        || name.chars().chain(description.chars()).any(char::is_control)
        || command.chars().any(char::is_control) {
        return Err("插件清单版本、名称、描述或启动命令无效，请让目标 Agent 修复插件".into());
    }
    if !matches!(transport.as_str(), "acp" | "cli")
        || args.len() > 64
        || args.iter().any(|s| s.len() > 4096 || s.contains('\0'))
    {
        return Err("请检查协议及启动参数".into());
    }
    let program = command.trim();
    if program.is_empty() {
        return Err("插件缺少启动命令".into());
    }
    let path = if Path::new(program).is_absolute() {
        PathBuf::from(program)
    } else if Path::new(program).components().count() == 1 {
        PathBuf::from(
            catalog::command_on_path(program)
                .ok_or("未找到插件依赖的程序，请让目标 Agent 修复启动命令")?,
        )
    } else {
        return Err("请使用绝对路径".into());
    };
    if !path.is_absolute() || !path.is_file() {
        return Err("可执行文件不存在".into());
    }
    #[cfg(windows)]
    if !path
        .extension()
        .is_some_and(|x| x.eq_ignore_ascii_case("exe"))
    {
        return Err(
            "Windows 插件须使用 .exe 启动，请让目标 Agent 修复入口".into(),
        );
    }
    let id = next_id();
    let mut agent = CustomAgent {
        id: id.clone(),
        name: name.trim().to_owned(),
        command: path.to_string_lossy().into(),
        adapter: Some(AgentAdapterProfile {
            transport,
            args,
            description: description.trim().to_owned(),
            load_session: false,
            registry: None,
            models,
            permissions,
            transcripts,
        }),
    };
    if agent.adapter.as_ref().unwrap().transport == "acp" {
        let cwd = std::env::temp_dir().to_string_lossy().into_owned();
        let argv = argv_for_agent(&agent)?;
        let result = tokio::time::timeout(
            Duration::from_secs(20),
            acp::probe_and_auth(state, &id, &cwd, argv, None, None),
        )
        .await
        .map_err(|_| "ACP 握手超时，请让目标 Agent 检查启动方式")??;
        agent.adapter.as_mut().unwrap().load_session = result["load_session"] == true;
    }
    Ok(agent)
}

#[tauri::command]
pub async fn agent_adapter_generate(
    state: State<'_, AppState>,
    manifest: Value,
) -> Result<CustomAgent, String> {
    let manifest = serde_json::from_value(manifest).map_err(|e| format!("插件清单无效：{e}"))?;
    let agent = generate(&state, manifest).await?;
    let mut cfg = state.config.write().await;
    if cfg.custom_agents.iter().any(|a| {
        a.id == agent.id
            || (a.command == agent.command
                && a.adapter.as_ref().is_some_and(|p| {
                    agent
                        .adapter
                        .as_ref()
                        .is_some_and(|v| p.args == v.args && p.transport == v.transport)
                }))
    }) {
        return Err("该启动配置已安装，请在插件列表中管理".into());
    }
    let mut updated = cfg.clone();
    updated.custom_agents.push(agent.clone());
    crate::commands::persist_config(&state, &updated)?;
    *cfg = updated;
    Ok(agent)
}

pub(crate) fn custom_transcript_spec(custom: &CustomAgent) -> Result<Option<TranscriptStoreSpec>, String> {
    if let Some(spec) = custom.adapter.as_ref().and_then(|a| a.transcripts.clone()) {
        return Ok(Some(spec));
    }
    let dir = catalog::home_dir_path().join(".astrism").join("agents");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Ok(None);
    };
    let norm = |s: &str| s.replace('\\', "/").to_lowercase();
    let target_cmd = norm(&custom.command);
    for entry in entries.flatten() {
        let file = entry.path().join("agent.json");
        let Ok(bytes) = std::fs::read(&file) else { continue };
        let Ok(value) = serde_json::from_slice::<Value>(&bytes) else { continue };
        let Some(cmd) = value["command"].as_str() else { continue };
        if norm(cmd) != target_cmd {
            continue;
        }
        if let Some(profile) = custom.adapter.as_ref() {
            let args: Vec<&str> = value["args"].as_array().into_iter().flatten().filter_map(|v| v.as_str()).collect();
            if args.len() != profile.args.len()
                || !args.iter().zip(&profile.args).all(|(a, b)| *a == b.as_str())
            {
                continue;
            }
        }
        if value.get("transcripts").map_or(true, Value::is_null) {
            return Ok(None);
        }
        let spec: TranscriptStoreSpec = serde_json::from_value(value["transcripts"].clone())
            .map_err(|e| format!("{} 的 transcripts 声明无效: {e}", file.display()))?;
        return Ok(Some(spec));
    }
    Ok(None)
}

pub(super) fn is_generated_id(key: &str) -> bool {
    key.strip_prefix("ext-")
        .and_then(|s| s.split_once('-'))
        .is_some_and(|(time, n)| time.parse::<u64>().is_ok() && n.parse::<u64>().is_ok())
}

fn installed_profile<'a>(cfg: &'a crate::models::HubConfig, agent: &str) -> Option<&'a CustomAgent> {
    let key = normalize_agent_key(agent);
    if let Some(agent) = cfg.custom_agents.iter().find(|a| a.id == key) {
        return Some(agent);
    }
    if cfg.plugins.package_registry().and_then(|g|crate::plugins::packages::adapters::from_registry(&g,agent)).is_some(){
        // Installed packages own their interactive route; a similarly named ACP entry
        // must not shadow it. Embeddable ACP connections are selected by the transport.
        return None;
    }
    let needle = key.to_lowercase();
    if needle.is_empty() { return None; }
    let mut matches = cfg.custom_agents.iter().filter(|a| {
        a.adapter.is_some()
            && (a.name.eq_ignore_ascii_case(&needle)
                || a.name.to_lowercase().contains(&needle))
    });
    let first = matches.next()?;
    matches.next().is_none().then_some(first)
}

pub(crate) async fn installed(
    state: &AppState,
    agent: &str,
) -> Result<Option<CustomAgent>, String> {
    let key = normalize_agent_key(agent);
    let cfg = state.config.read().await;
    if let Some(plugin) = crate::plugins::agents::plugin_id_for(agent) {
        if !cfg.plugins.is_plugin_installed(plugin) && crate::plugins::packages::adapters::find(state,agent).is_none() {
            return Err(format!("适配器 {plugin} 未安装，请在插件市场下载"));
        }
    }
    let item = installed_profile(&cfg, agent);
    if let Some(plugin) = item.and_then(|a| cfg.registry_plugin(a)) {
        check_agent_dispatch_allowed_for(state,&cfg, &plugin, false)?;
    }
    if let Some(found) = item {
        check_agent_dispatch_allowed_for(state,&cfg, &found.id, true)?;
    } else if is_generated_id(&key) {
        check_agent_dispatch_allowed_for(state,&cfg, &key, false)?;
    }
    Ok(item.filter(|a| a.adapter.is_some()).cloned())
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn send(
    app: Option<&AppHandle>,
    state: &AppState,
    agent: &CustomAgent,
    session: &AgentChatSession,
    prompt: &str,
    model: Option<&str>,
    thinking: Option<&str>,
    permission_mode: Option<&str>,
    images: &[PathBuf],
    ephemeral: bool,
    trace: &crate::commands::agent_engine::TraceHandle,
) -> Result<Value, String> {
    let mut session = session.clone();
    if session.cwd.is_empty() {
        session.cwd = std::env::current_dir()
            .map_err(|e| e.to_string())?
            .to_string_lossy()
            .into();
    }
    if ephemeral {
        session.agent_session_id = None;
    }
    let transport = agent
        .adapter
        .as_ref()
        .map(|a| a.transport.as_str())
        .unwrap_or("");
    let (mut system, mut memory) = {
        let cfg=state.config.read().await.plugins.clone();
        let initial=ephemeral || session.agent_session_id.as_deref().is_none_or(|id|id.trim().is_empty() || id.starts_with("hub-"));
        let (system,mut memory)=crate::agent_hooks::build_turn_context_hooks(state,&cfg,&agent.id,transport=="acp" && state.mcp.is_some(),initial).await?;
        for (component, content) in [("Iris / MCP Bridge", system.as_deref()), ("Mirage", memory.as_deref())] {
            if let Some(content) = content.filter(|s| !s.trim().is_empty()) {
                trace.stage(component, "生成应用上下文", "injected", content.chars().count(), "", Some(content));
            }
        }
        if !ephemeral && !session.id.trim().is_empty() {
            if let Some(session_ctx)=crate::agent_hooks::package_context(state,"lumen","session.summary",json!({"session_id":session.id,"cwd":session.cwd})).await? {
                trace.stage("Lumen · 会话上下文", "生成应用上下文", "injected", session_ctx.chars().count(), "", Some(&session_ctx));
                memory = Some(match memory {
                    Some(existing) if !existing.trim().is_empty() => format!("{existing}\n\n{session_ctx}"),
                    _ => session_ctx,
                });
            }
        }
        (system, memory)
    };
    let mut wire_prompt = prompt.to_owned();
    let transform = crate::plugins::request_filter::external(state,&mut wire_prompt,&mut system,&mut memory,Some(trace)).await?;
    let prompt = wire_prompt.as_str();
    let result = match transport {
        "acp" => {
            let run = acp::custom_turn(
                app,
                state,
                agent,
                &session,
                prompt,
                model,
                thinking,
                permission_mode,
                images,
                system.as_deref(),
                memory.as_deref(),
                ephemeral,
                trace,
            );
            // Headless external adapters restore the filtered turn as a whole.
            // Do not expose intermediate transport placeholders as final text.
            if transform.is_some() {
                crate::commands::agent_engine::HEADLESS_PROGRESS.scope(None, run).await
            } else {
                run.await
            }
        }
        "cli" => {
            if !images.is_empty() {
                return Err("该 CLI Agent 插件暂仅支持文本消息".into());
            }
            let context = crate::plugins::context_envelope::combine_system_prompts(
                system.as_deref(),
                memory.as_deref(),
            );
            let text = crate::plugins::context_envelope::prepend_prompt_memory(prompt, context.as_deref());
            if let Some(app) = app {
                crate::commands::run_control::controlled(
                    app,
                    &session.id,
                    run_cli(agent, &session.cwd, &text),
                )
                .await
            } else {
                run_cli(agent, &session.cwd, &text).await
            }
        }
        _ => Err("不支持的 Agent 传输方式".into()),
    }?;
    match transform {Some(t)=>t.restore_external(result).await,None=>Ok(result)}
}
