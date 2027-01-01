//! Provider-owned JSON-line state machine over the same desktop process/approval driver.
use super::*;
use crate::commands::agents::wire::{Effect, SteerAction as WireSteer};
use crate::models::AppState;
use crate::plugins::packages::adapters;
use astrism_plugin_host::Registration;
use std::sync::Arc;
struct PackageProtocol {
    provider: Arc<Registration>,
    handle: u64,
    native: String,
}
impl Drop for PackageProtocol {
    fn drop(&mut self) {
        self.provider
            .notify("agent.close", json!({"handle":self.handle}));
    }
}
impl Protocol for PackageProtocol {
    fn native_id(&self) -> &str {
        &self.native
    }
    fn steer(&self, text: &str, id: u64) -> Result<SteerAction, String> {
        let v = self.provider.call_sync(
            "agent.steer",
            json!({"handle":self.handle,"text":text,"id":id}),
        )?;
        match serde_json::from_value(v).map_err(|e| e.to_string())? {
            WireSteer::AwaitTurnId {
                packet,
                expected_turn_id,
            } => Ok(SteerAction::AwaitTurnId {
                packet,
                expected_turn_id,
            }),
            WireSteer::Immediate(v) => Ok(SteerAction::Immediate(v)),
        }
    }
    fn receive(&mut self, turn: &mut Turn<'_>, event: &Value) -> Result<Option<Value>, String> {
        let value = self.provider.call_sync(
            "agent.receive",
            json!({"handle":self.handle,"packet":event,"declined":turn.declined}),
        )?;
        self.native = value["nativeId"].as_str().unwrap_or("").to_owned();
        let effects: Vec<Effect> =
            serde_json::from_value(value["effects"].clone()).map_err(|e| e.to_string())?;
        for e in effects {
            match e {
                Effect::Log { kind, content, raw } => turn.log(&kind, &content, raw),
                Effect::Approval(r) => turn.request(r)?,
                Effect::Cancel(id) => turn.cancel(&id),
            }
        }
        if let Some(packets) = value["outbox"].as_array() {
            turn.outbox.extend(packets.iter().cloned());
        }
        Ok(value.get("result").filter(|v| !v.is_null()).cloned())
    }
}
#[allow(clippy::too_many_arguments)]
pub(in crate::commands) async fn interactive(
    app: &AppHandle,
    state: &AppState,
    session: &AgentChatSession,
    provider: Arc<Registration>,
    prompt: &str,
    model: Option<&str>,
    thinking: Option<&str>,
    images: &[PathBuf],
    mode: Option<&str>,
    cfg: &crate::plugins::agents::AgentPluginConfig,
    system: Option<&str>,
    memory: Option<&str>,
) -> Result<Value, String> {
    let handle = NEXT.fetch_add(1, Ordering::Relaxed);
    let proto = PackageProtocol {
        provider: provider.clone(),
        handle,
        native: String::new(),
    };
    let mcp = state.mcp.as_deref();
    let file = if provider.manifest["agent"]["mcpTransport"] == "config_file" {
        mcp.map(|b| b.write_claude_mcp_config(&session.id))
            .transpose()?
    } else {
        None
    };
    let prompt = crate::plugins::context_envelope::prepend_prompt_memory(prompt, memory);
    let start=provider.call("agent.begin",json!({"handle":handle,"session":session,"config":cfg,"prompt":prompt,"model":model,"thinking":thinking,
      "images":images,"mode":mode,"system":system,"file":file.as_ref().map(|f|f.path()),"url":mcp.map(|b|b.url())})).await?;
    let bin = if cfg.cli_path.trim().is_empty() {
        adapters::request::<Option<PathBuf>>(&provider, "agent.executable", json!({}))
            .await?
            .ok_or("找不到 CLI 可执行文件")?
    } else {
        PathBuf::from(cfg.cli_path.trim())
    };
    #[cfg(windows)]
    let (bin, node_script) = if !bin
        .extension()
        .is_some_and(|x| x.eq_ignore_ascii_case("exe"))
    {
        let modules = bin
            .parent()
            .ok_or("找不到代理安装目录")?
            .join("node_modules");
        adapters::request::<(PathBuf, Option<PathBuf>)>(
            &provider,
            "agent.nativeProgram",
            json!({"bin":bin,"modules":modules}),
        )
        .await?
    } else {
        (bin, None)
    };
    let mut cmd = Command::new(bin);
    #[cfg(windows)]
    {
        if let Some(script) = node_script {
            cmd = Command::new("node");
            cmd.arg(script);
        }
        cmd.creation_flags(0x08000000);
    }
    let argv: Vec<String> =
        serde_json::from_value(start["args"].clone()).map_err(|e| e.to_string())?;
    let env: HashMap<String, String> =
        serde_json::from_value(start["env"].clone()).map_err(|e| e.to_string())?;
    cmd.args(argv)
        .envs(env)
        .current_dir(&session.cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if let Some(b) = mcp {
        b.apply_env(&mut cmd, &session.id);
    }
    super::super::herdr::inject_widened_path(&mut cmd);
    super::super::run_control::controlled(
        app,
        &session.id,
        run(app, session, cmd, proto, start["first"].clone()),
    )
    .await
}
