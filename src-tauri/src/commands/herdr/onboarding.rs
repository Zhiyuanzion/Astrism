//! Discover local Agent plugins without executing them. All ACP plugins run
//! through the unified Herdr keep-alive + ACP transport engine.
use super::*;
use crate::commands::approvals::acp;
use crate::models::{AgentAdapterProfile, CustomAgent};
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
#[serde(deny_unknown_fields)]
struct AdapterManifest {
    #[serde(rename = "apiVersion")]
    version: u8,
    name: String,
    description: String,
    transport: String,
    command: String,
    #[serde(default)]
    args: Vec<String>,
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
                    "description":m.description,"transport":m.transport,"command":m.command,"args":m.args})),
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
    let AdapterManifest { version, name, description, command, args, transport } = manifest;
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

pub(super) fn is_generated_id(key: &str) -> bool {
    key.strip_prefix("ext-")
        .and_then(|s| s.split_once('-'))
        .is_some_and(|(time, n)| time.parse::<u64>().is_ok() && n.parse::<u64>().is_ok())
}

pub(crate) async fn installed(
    state: &AppState,
    agent: &str,
) -> Result<Option<CustomAgent>, String> {
    let key = normalize_agent_key(agent);
    let cfg = state.config.read().await;
    let item = cfg.custom_agents.iter().find(|a| a.id == key);
    if let Some(plugin) = item.and_then(|a| a.registry_plugin()) {
        check_agent_dispatch_allowed(&cfg, plugin.trim_start_matches("agent-"), false)?;
    }
    if item.is_some() || is_generated_id(&key) {
        check_agent_dispatch_allowed(&cfg, &key, item.is_some())?;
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
    images: &[PathBuf],
    ephemeral: bool,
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
    let (system, memory) = {
        let cfg = state.config.read().await;
        let mirage = state.mirage_state.read().await;
        let (system, mut memory) = crate::agent_hooks::build_turn_context_hooks(
            &state.config_path,
            &cfg.plugins,
            &mirage,
            &agent.id,
            &session.cwd,
            prompt,
            transport == "acp" && state.mcp.is_some(),
        );
        if !ephemeral && !cfg.plugins.is_plugin_disabled("lumen") && !session.id.trim().is_empty() {
            let session_ctx = crate::plugins::lumen::format_session_prompt_context(
                &state.config_path,
                &session.id,
                &session.cwd,
                cfg.plugins.lumen.max_prompt_chars.clamp(1200, 4000),
            );
            if !session_ctx.trim().is_empty() {
                memory = Some(match memory {
                    Some(existing) if !existing.trim().is_empty() => format!("{existing}\n\n{session_ctx}"),
                    _ => session_ctx,
                });
            }
        }
        (system, memory)
    };
    match transport {
        "acp" => {
            acp::custom_turn(
                app,
                state,
                agent,
                &session,
                prompt,
                model,
                thinking,
                images,
                system.as_deref(),
                memory.as_deref(),
                ephemeral,
            )
            .await
        }
        "cli" => {
            if !images.is_empty() {
                return Err("该 CLI Agent 插件暂仅支持文本消息".into());
            }
            let context = crate::plugins::mirage::combine_system_prompts(
                system.as_deref(),
                memory.as_deref(),
            );
            let text = crate::plugins::mirage::prepend_prompt_memory(prompt, context.as_deref());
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
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn generates_and_chats_with_local_cli_process() {
        let fixture = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/src/commands/herdr/adapter-fixture.cjs"
        );
        let dir = tempfile::tempdir().unwrap();
        let state = AppState {
            http: reqwest::Client::new(),
            config: tokio::sync::RwLock::new(crate::models::HubConfig::default()),
            config_path: dir.path().join("config.json"),
            plugin_events: crate::plugins::PluginEvents::default(),
            window_state_path: dir.path().join("window.json"),
            last_maximized: std::sync::atomic::AtomicBool::new(false),
            herdr: HerdClient::default(),
            agent_sessions_path: dir.path().join("sessions.json"),
            agent_sessions: tokio::sync::RwLock::new(Vec::new()),
            subagent_ext_path: dir.path().join("ext.ts"),
            stella_state_path: dir.path().join("nexus.json"),
            stella_state: tokio::sync::RwLock::new(Default::default()),
            mirage_state_path: dir.path().join("mirage.json"),
            mirage_state: tokio::sync::RwLock::new(Default::default()),
            mcp: None,
        };
        let agent = generate(
            &state,
            AdapterManifest {
                version: 1,
                name: "Fixture".into(),
                description: "Offline test".into(),
                command: "node".into(),
                args: vec![fixture.into(), "cli".into()],
                transport: "cli".into(),
            },
        )
        .await
        .unwrap();
        assert_eq!(agent.name, "Fixture");
        let cwd = std::env::temp_dir().to_string_lossy().into_owned();
        let text = "中文 \"quoted text\"";
        let result = run_cli(&agent, &cwd, text).await.unwrap();
        assert_eq!(result["reply"], text);
    }
    #[test]
    fn requires_launch_manifest_and_preserves_legacy_config() {
        let mut cfg = crate::models::HubConfig::default();
        let id = "ext-123-4";
        assert!(check_agent_dispatch_allowed(&cfg, id, false).is_err());
        cfg.agent_disabled.push(id.into());
        assert!(check_agent_dispatch_allowed(&cfg, id, true).is_err());
        assert!(!is_generated_id("ext-custom"));
        assert!(serde_json::from_str::<AdapterManifest>(
            r#"{"apiVersion":1,"name":"Test","description":"hello"}"#
        ).is_err());
        assert!(serde_json::from_str::<CustomAgent>(
            r#"{"name":"old","id":"old","command":"old"}"#
        )
        .unwrap()
        .adapter
        .is_none());
    }
}
