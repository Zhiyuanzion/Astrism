//! Astrism adapter for the independent Aureole CLI controller.
use super::{run_inner_policy,RunPolicy};
use crate::{agent_hooks::Hooks, commands::{agent_engine::TraceHandle,herdr::{self,AgentChatSession}},models::AppState, native_plugin_tools::Backend, plugins};
use aureole_cli::{TerminalRuntime,ModelInfo,PermissionInfo,TurnRequest,Interrupt,TurnOutcome,Session};
use std::{path::{Path,PathBuf},sync::{Arc,atomic::AtomicBool}};
use tokio::sync::RwLock;
pub(super) use aureole_cli::{write_output,tool_result,show_plan,ask,confirm};
pub(super) fn state(config_path: PathBuf) -> Result<Arc<AppState>, String> {
    let dir = config_path.parent().ok_or("Missing configuration directory")?;
    // Do not silently replace invalid existing credentials/settings with defaults.
    let raw = std::fs::read_to_string(&config_path).map_err(|e|
        format!("Cannot read Astrism configuration {}: {e}. Configure the model gateway in Astrism or pass --config FILE.", config_path.display()))?;
    let mut cfg = serde_json::from_str::<crate::models::HubConfig>(&raw)
        .map_err(|e| format!("Invalid Astrism configuration: {e}"))?;
    crate::migrate_legacy_plugin_ids(&mut cfg);
    let agent_sessions_path = dir.join("agent_sessions.json");
    let runtime_cfg = cfg.plugins.clone();
    let state = Arc::new(AppState {
        http: plugins::http_client(),
        config: RwLock::new(cfg),
        config_path: config_path.clone(),
        package_registry: Default::default(),
                plugin_events: Default::default(),
        window_state_path: dir.join("window-state.json"),
        last_maximized: AtomicBool::new(false),
        herdr: herdr::HerdClient::default(),
        agent_sessions: RwLock::new(herdr::load_agent_sessions(&agent_sessions_path)),
        agent_sessions_path,
        subagent_ext_path: dir.join("herdr/herdr-subagent.ts"),
        mcp: None,
    });
    plugins::packages::refresh_standalone(&state, &runtime_cfg)?;
    Ok(state)
}


fn convert_session(session:Session)->Result<AgentChatSession,String>{
    serde_json::from_value(serde_json::to_value(session).map_err(|e|e.to_string())?).map_err(|e|e.to_string())
}
pub(crate) fn sessions(dir:&Path)->Result<Vec<AgentChatSession>,String>{
    aureole_cli::sessions(dir)?.into_iter().map(convert_session).collect()
}
struct DesktopRuntime {state:Arc<AppState>,hooks:Arc<Hooks>}
impl TerminalRuntime for DesktopRuntime {
    fn default_config()->Result<PathBuf,String>{Ok(aureole_cli::config_root()?.join("local.astrism/config.json"))}
    fn open(config_path:PathBuf)->Result<Self,String>{
        let state=state(config_path)?;
        let hooks=Arc::new(Hooks::new(state.config_path.parent().ok_or("Missing configuration directory")?.join("agent-hooks.json")));
        Ok(Self{state,hooks})
    }
    async fn models(&self)->Result<Vec<ModelInfo>,String>{
        Ok(plugins::gateway::models(&self.state).await?.into_iter().map(|m|ModelInfo{id:m.id,reasoning_levels:m.reasoning_levels}).collect())
    }
    async fn default_model(&self)->Result<Option<String>,String>{
        let model=crate::commands::stella::collaboration_snapshot(&self.state,&["brain_model"]).await?.brain_model.trim().to_owned();
        Ok((!model.is_empty()).then_some(model))
    }
    async fn permissions(&self,configured:&str)->PermissionInfo{
        let cfg=self.state.config.read().await;
        let plugin=cfg.plugins.agent_config("native");
        PermissionInfo{resolved:super::permission_mode(plugins::agents::resolve_permission_mode(Some(configured),&plugin)).to_owned(),allowed:plugin.allowed_tools.trim().to_owned(),disallowed:plugin.disallowed_tools.trim().to_owned()}
    }
    async fn run_turn(&self,req:TurnRequest<'_>,interrupt:Interrupt<'_>)->Result<TurnOutcome,String>{
        let session=convert_session(req.session.clone())?;
        let state=&self.state;let hooks=&self.hooks;
        let policy=if req.hypernova{RunPolicy::TerminalHypernova}else{RunPolicy::Normal};
        let trace=TraceHandle::start("terminal","native","native",&session.cwd,&session.id,session.model.as_deref(),req.thinking,req.prompt);
        trace.set_transport("native-tui",None);
        let turn=async {
            {let cfg=state.config.read().await;herdr::check_agent_dispatch_allowed(&cfg,"native",false)?;}
            hooks.eval_event_async("TurnStart",&session.id,"native",&session.cwd,"","").await?;
            run_inner_policy(None,state,&session,req.prompt,session.model.as_deref(),req.thinking,Some(req.mode),req.collaboration_mode,req.goal,&trace,Backend::terminal(state.clone(),hooks.clone()),policy).await
        };
        let result=tokio::select!{
            result=turn=>result,
            _=interrupt=>{
                trace.finish_cancelled();
                let _=hooks.eval_event_async("TurnEnd",&session.id,"native",&session.cwd,"","cancelled").await;
                return Ok(TurnOutcome::Interrupted)
            }
        };
        match result{
            Ok(reply)=>{
                let text=reply["reply"].as_str().unwrap_or_default().to_owned();
                trace.finish_ok(text.chars().count());
                let _=hooks.eval_event_async("TurnEnd",&session.id,"native",&session.cwd,"","ok").await;
                Ok(TurnOutcome::Completed(text))
            },
            Err(e)=>{trace.finish_err(&e);let _=hooks.eval_event_async("TurnEnd",&session.id,"native",&session.cwd,"","failed").await;Err(e)}
        }
    }
}
pub(crate) fn run()->Result<(),String>{
    aureole_cli::run::<DesktopRuntime>(Some(include_bytes!("../../../icons/aureole.ico")))
}
