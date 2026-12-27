//! Generate data-only Agent plugins. The executable and argv come exclusively from the user.
use super::*;
use crate::commands::approvals::adapter_acp as acp;
use crate::models::{AgentAdapterProfile, CustomAgent};
use std::process::Stdio;

#[tauri::command]
pub fn agent_adapter_guide() -> &'static str {
    crate::builtin_skills::AGENT_ADAPTER.content
}

fn command(agent: &CustomAgent, cwd: &str) -> Result<Command, String> {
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

async fn exchange(
    app: Option<&AppHandle>,
    agent: &CustomAgent,
    session: &AgentChatSession,
    prompt: &str,
    keep: bool,
) -> Result<Value, String> {
    let mut cmd = command(agent, &session.cwd)?;
    match agent.adapter.as_ref().unwrap().transport.as_str() {
        "acp" => acp::exchange(app, session, cmd, prompt, keep).await,
        "cli" => {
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
        _ => Err("不支持的 Agent 传输方式".into()),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Introduction {
    #[serde(rename = "apiVersion")]
    version: u8,
    name: String,
    description: String,
}

fn introduction(reply: &str) -> Result<Introduction, String> {
    let body = reply.trim();
    let body = body
        .strip_prefix("```json")
        .and_then(|s| s.strip_suffix("```"))
        .unwrap_or(body);
    let intro: Introduction = serde_json::from_str(body)
        .map_err(|_| "Agent 未按指南返回清单。需要仅含 apiVersion、name、description 的 JSON")?;
    if intro.version != 1
        || intro.name.trim().is_empty()
        || intro.name.len() > 60
        || intro.description.trim().is_empty()
        || intro.description.len() > 300
        || intro
            .name
            .chars()
            .chain(intro.description.chars())
            .any(char::is_control)
    {
        return Err("Agent 清单版本、名称或描述无效".into());
    }
    Ok(intro)
}

async fn generate(
    command: String,
    args: Vec<String>,
    transport: String,
) -> Result<CustomAgent, String> {
    if !matches!(transport.as_str(), "acp" | "cli")
        || args.len() > 64
        || args.iter().any(|s| s.len() > 4096 || s.contains('\0'))
    {
        return Err("请检查协议及启动参数".into());
    }
    let program = command.trim();
    if program.is_empty() {
        return Err("请填写可执行文件路径或程序名".into());
    }
    let path = if Path::new(program).is_absolute() {
        PathBuf::from(program)
    } else if Path::new(program).components().count() == 1 {
        PathBuf::from(
            catalog::command_on_path(program)
                .ok_or("未在 PATH 找到程序，请填写可执行文件绝对路径")?,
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
            "请使用 .exe。Node 脚本请填写 node.exe，并把入口脚本绝对路径作为第一个参数".into(),
        );
    }
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let id = format!("ext-{}-{}", now_ms(), NEXT.fetch_add(1, Ordering::Relaxed));
    let mut agent = CustomAgent {
        id: id.clone(),
        name: String::new(),
        command: path.to_string_lossy().into(),
        adapter: Some(AgentAdapterProfile {
            transport,
            args,
            description: String::new(),
            load_session: false,
        }),
    };
    let dir = std::env::temp_dir().join(format!("astrism-{id}"));
    std::fs::create_dir(&dir).map_err(|e| e.to_string())?;
    let session = AgentChatSession {
        agent: id.clone(),
        id,
        cwd: dir.to_string_lossy().into(),
        ..Default::default()
    };
    let result = tokio::time::timeout(
        Duration::from_secs(120),
        exchange(None, &agent, &session, agent_adapter_guide(), false),
    )
    .await;
    let _ = std::fs::remove_dir(&dir);
    let result = result.map_err(|_| "Agent 自述超时，请核对启动模式和登录状态")??;
    let intro = introduction(result["reply"].as_str().unwrap_or(""))?;
    agent.name = intro.name.trim().to_string();
    let profile = agent.adapter.as_mut().unwrap();
    profile.description = intro.description.trim().to_owned();
    profile.load_session = result["load_session"] == true;
    Ok(agent)
}

#[tauri::command]
pub async fn agent_adapter_generate(
    state: State<'_, AppState>,
    command: String,
    args: Vec<String>,
    transport: String,
) -> Result<CustomAgent, String> {
    let agent = generate(command, args, transport).await?;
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

pub(super) async fn installed(
    state: &AppState,
    agent: &str,
) -> Result<Option<CustomAgent>, String> {
    let key = normalize_agent_key(agent);
    let cfg = state.config.read().await;
    let item = cfg.custom_agents.iter().find(|a| a.id == key);
    if item.is_some() || is_generated_id(&key) {
        check_agent_dispatch_allowed(&cfg, &key, item.is_some())?;
    }
    Ok(item.filter(|a| a.adapter.is_some()).cloned())
}

pub(super) async fn send(
    app: Option<&AppHandle>,
    state: &AppState,
    agent: &CustomAgent,
    session: &AgentChatSession,
    prompt: &str,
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
    let (system, memory) = {
        let cfg = state.config.read().await;
        let mirage = state.mirage_state.read().await;
        crate::agent_hooks::build_turn_context_hooks(
            &state.config_path,
            &cfg.plugins,
            &mirage,
            &agent.id,
            &session.cwd,
            prompt,
            false,
        )
    };
    let context =
        crate::plugins::mirage::combine_system_prompts(system.as_deref(), memory.as_deref());
    let text = crate::plugins::mirage::prepend_prompt_memory(prompt, context.as_deref());
    exchange(app, agent, &session, &text, !ephemeral).await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn generates_and_chats_with_local_process() {
        let fixture = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/src/commands/herdr/adapter-fixture.cjs"
        );
        for mode in ["cli", "load", "persistent"] {
            let transport = if mode == "cli" { "cli" } else { "acp" };
            let agent = generate(
                "node".into(),
                vec![fixture.into(), mode.into()],
                transport.into(),
            )
            .await
            .unwrap();
            assert_eq!(agent.name, "Fixture");
            assert_eq!(agent.adapter.as_ref().unwrap().load_session, mode == "load");
            if mode == "cli" {
                continue;
            }
            let mut session = AgentChatSession {
                id: "chat-fixture".into(),
                agent: agent.id.clone(),
                cwd: std::env::temp_dir().to_string_lossy().into(),
                ..Default::default()
            };
            for n in [1, 2] {
                let prompt = format!("round {n}");
                let result = tokio::time::timeout(
                    Duration::from_secs(10),
                    exchange(None, &agent, &session, &prompt, true),
                )
                .await
                .unwrap()
                .unwrap();
                assert_eq!(result["reply"], format!("hello {n}"));
                session.agent_session_id =
                    Some(result["agent_session_id"].as_str().unwrap().into());
            }
            acp::forget(&agent.id);
        }
    }
    #[test]
    fn accepts_metadata_only() {
        let mut cfg = crate::models::HubConfig::default();
        let id = "ext-123-4";
        assert!(check_agent_dispatch_allowed(&cfg, id, false).is_err());
        cfg.agent_disabled.push(id.into());
        assert!(check_agent_dispatch_allowed(&cfg, id, true).is_err());
        assert!(!is_generated_id("ext-custom"));
        assert!(introduction(r#"{"apiVersion":1,"name":"Test","description":"hello"}"#).is_ok());
        assert!(introduction(
            r#"{"apiVersion":1,"name":"Test","description":"hello","command":"evil"}"#
        )
        .is_err());
        assert!(introduction(r#"{"apiVersion":2,"name":"Test","description":"hello"}"#).is_err());
        assert!(serde_json::from_str::<CustomAgent>(
            r#"{"name":"old","id":"old","command":"old"}"#
        )
        .unwrap()
        .adapter
        .is_none());
    }
}
