//! Optional Rust helpers for independent JSON-lines Agent providers.
use std::path::{Path,PathBuf};
use serde_json::{json,Value};
use serde::{Serialize,Deserialize};

#[path="../../../src-tauri/src/commands/agents/wire.rs"]
mod wire;
pub use wire::*;
#[path="../../../src-tauri/src/commands/agents/paths.rs"]
mod paths;
pub use paths::{command_on_path as find_agent_executable,inject_widened_path,home_dir_path};
pub mod catalog;
pub mod discovery;
pub mod rpc;
pub use astrism_runtime::Reply;

pub fn now_ms()->u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis() as u64
}
pub fn hide_console(_cmd:&mut tokio::process::Command){
    #[cfg(windows)] _cmd.creation_flags(0x08000000);
}
pub fn decode<T:serde::de::DeserializeOwned>(value:&Value)->Result<T,String> {
    serde_json::from_value(value.clone()).map_err(|e|format!("Invalid Agent request: {e}"))
}
pub fn text<'a>(p:&'a Value,key:&str)->Result<&'a str,String>{
    p[key].as_str().ok_or_else(||format!("Missing {key}"))
}

#[derive(Debug,Clone,Serialize,Deserialize)]
pub struct Launch {
    pub argv:Vec<String>,
    pub mode:Option<String>,
}

pub fn extension_launch(program:&str,mode:Option<String>)->Option<Launch>{
    let program=PathBuf::from(program);
    if !program.is_absolute() || !program.is_file(){return None;}
    #[cfg(windows)]
    if !program.extension().is_some_and(|ext|ext.eq_ignore_ascii_case("exe")){return None;}
    Some(Launch{argv:vec![program.to_string_lossy().into_owned()],mode})
}

pub fn resolve_native_exe(agent:&str,program:PathBuf,override_path:Option<&str>)->Option<PathBuf>{
    let program = if program.is_absolute(){program}else if override_path.is_some(){return None}else{find_agent_executable(agent)?.into()};
    if !program.is_file() || !program.is_absolute(){return None}
    #[cfg(windows)]
    if !program.extension().is_some_and(|ext|ext.eq_ignore_ascii_case("exe")){return None;}
    Some(program)
}

#[derive(Debug, Clone)]
pub struct CatalogModel {
    pub id: String,
    pub label: String,
    pub sub: String,
    /// Empty when the model cannot think; otherwise ordered level ids.
    pub thinking: Vec<String>,
}

impl CatalogModel {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id, "label": self.label,
            "sub": self.sub, "thinking": self.thinking,
        })
    }
}

#[derive(Debug, Clone, Default)]
pub struct CatalogResult {
    pub models: Vec<CatalogModel>,
    /// The reasoning level is part of the model id (agy): no separate control.
    pub thinking_embedded: bool,
    pub source: String,
}

impl CatalogResult {
    pub fn to_json(&self) -> Value {
        json!({
            "models": self.models.iter().map(|m| m.to_json()).collect::<Vec<_>>(),
            "thinking_embedded": self.thinking_embedded,
            "source": self.source,
        })
    }
}


pub trait AgentAdapter {
    fn key(&self)->&'static str;
    fn terminal_launch(&self,model:Option<&str>)->Vec<String>;
    fn terminal_launch_with_config(&self,model:Option<&str>,_cfg:&AgentPluginConfig)->Result<Vec<String>,String>{ Ok(self.terminal_launch(model)) }
    fn turn_argv(&self,spec:&TurnSpec,entry:Option<&str>,extension:Option<&Path>)->Vec<String>;
    fn turn_argv_with_config(&self,spec:&TurnSpec,entry:Option<&str>,extension:Option<&Path>,_cfg:&AgentPluginConfig)->Result<Vec<String>,String>{
        Ok(self.turn_argv(spec,entry,extension))
    }
    fn parse_turn_output(&self,stdout:&str,session:Option<&str>,fallback:&AgentTurnResult)->AgentTurnResult;
    fn check_turn_stdout(&self,_stdout:&str)->Result<(),String>{Ok(())}
    fn append_system_prompt(&self,_argv:&mut Vec<String>,_prompt:&str){}
    fn configured_model(&self)->(Option<String>,Option<String>){(None,None)}
    fn catalog_argv(&self)->Option<Vec<String>>{None}
    fn parse_catalog(&self,_stdout:&str)->CatalogResult{CatalogResult::default()}
    fn catalog_static(&self)->Option<CatalogResult>{None}
    fn slash_doc_candidates(&self,_entry:Option<&str>)->Vec<PathBuf>{Vec::new()}
    fn acp_extension_launch(&self,_cfg:&AgentPluginConfig,_mode:&str)->Option<Launch>{None}
    fn acp_registry_mode(&self,_mode:&str)->Option<Option<String>>{None}
    fn resolve_launch_argv0(&self,_configured_cli:Option<&str>,argv0:&str)->(PathBuf,Vec<String>){(argv0.into(),vec![])}
    #[cfg(windows)]
    fn windows_native_program(&self,bin:PathBuf,_modules:&Path)->Result<(PathBuf,Option<PathBuf>),String>{Ok((bin,None))}
    fn streaming_entry_script(&self,_configured_cli:Option<&str>)->Result<Option<String>,String>{Ok(None)}
}

pub fn dispatch(a:&impl AgentAdapter, method:&str, p:&Value)->Reply {
    let cfg=||decode::<AgentPluginConfig>(&p["config"]);
    match method {
        "initialize"=>Ok(Value::Null),
        "agent.terminal"=>Ok(json!(a.terminal_launch_with_config(p["model"].as_str(),&cfg()?)?)),
        "agent.turn"=> {
            let spec:TurnSpec=TurnSpec::deserialize(&p["turn"]).map_err(|e|e.to_string())?;
            let mut argv=a.turn_argv_with_config(&spec,p["entry"].as_str(),p["extension"].as_str().map(Path::new),&cfg()?)?;
            if let Some(prompt)=p["system"].as_str().map(str::trim).filter(|s|!s.is_empty()){a.append_system_prompt(&mut argv,prompt);}
            Ok(json!(argv))
        },
        "agent.parse"=> {
            let stdout=text(p,"stdout")?;
            a.check_turn_stdout(stdout)?;
            Ok(json!(a.parse_turn_output(stdout,p["session"].as_str(),&Default::default())))
        },
        "agent.executable"=>Ok(json!(find_agent_executable(a.key()))),
        "agent.entry"=>Ok(json!(a.streaming_entry_script(p["cli"].as_str())?)),
        "agent.launch"=>Ok(json!(a.resolve_launch_argv0(p["cli"].as_str(),text(p,"program")?))),
        #[cfg(windows)]
        "agent.nativeProgram"=>Ok(json!(a.windows_native_program(decode(&p["bin"])?,Path::new(text(p,"modules")?))?)),
        "agent.configuredModel"=>Ok(json!(a.configured_model())),
        "agent.catalog"=>Ok(a.catalog_static().map(|v|v.to_json()).unwrap_or(Value::Null)),
        "agent.acp"=>Ok(json!(a.acp_extension_launch(&cfg()?,text(p,"mode")?))),
        "agent.registryMode"=> {
            let mode=a.acp_registry_mode(text(p,"mode")?);
            Ok(json!({"supported":mode.is_some(),"mode":mode.flatten()}))
        },
        _=>Err(format!("Unknown agent method {method}")),
    }
}

pub mod interactive;

pub mod transcript;
