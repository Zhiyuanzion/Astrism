use aureole_cli::{TerminalRuntime,TurnRequest,TurnOutcome,Interrupt,PermissionInfo,ModelInfo};
use aureole_core::{model,runtime};
use serde::Deserialize;
use serde_json::Value;
use std::path::PathBuf;
use futures_util::future::BoxFuture;

#[derive(Default,Deserialize)]
#[serde(default)]
struct Config {
    base_url:String,
    api_key:String,
    protocol:model::Protocol,
    model:String,
    lsp_servers:String,
    permission:String,
    system_prompt:Option<String>,
}
struct Standalone {
    config_path:PathBuf,
    config:Config,
    endpoint:model::Endpoint,
    http:reqwest::Client,
}
fn env(name:&str)->Option<String>{std::env::var(name).ok().filter(|v|!v.trim().is_empty())}
impl TerminalRuntime for Standalone {
    fn open(config_path:PathBuf)->Result<Self,String>{
        let mut config=match std::fs::read(&config_path){
            Ok(raw)=>serde_json::from_slice::<Config>(&raw).map_err(|e|format!("Invalid Aureole configuration: {e}"))?,
            Err(e) if e.kind()==std::io::ErrorKind::NotFound=>Config::default(),
            Err(e)=>return Err(e.to_string()),
        };
        if let Some(v)=env("AUREOLE_BASE_URL"){config.base_url=v;}
        if let Some(v)=env("AUREOLE_API_KEY"){config.api_key=v;}
        if let Some(v)=env("AUREOLE_MODEL"){config.model=v;}
        if let Some(v)=env("AUREOLE_PROTOCOL"){config.protocol=serde_json::from_value(Value::String(v)).map_err(|_|"Expected openai, anthropic or gemini protocol")?;}
        if !config.base_url.is_empty(){model::validate_endpoint(&config.base_url)?;}
        let endpoint=model::Endpoint{base_url:config.base_url.trim_end_matches('/').into(),token:config.api_key.clone(),direct:true,protocol:config.protocol,models:config.model.clone(),id:"direct".into(),name:"Aureole".into()};
        Ok(Self{config_path,config,endpoint,http:model::http_client()})
    }
    async fn models(&self)->Result<Vec<ModelInfo>,String>{
        if self.endpoint.base_url.is_empty(){return Err("Configure base_url in Aureole config.json or set AUREOLE_BASE_URL.".into())}
        Ok(model::list_endpoint_models(&self.http,&self.endpoint).await?.into_iter().map(|m|ModelInfo{id:m.id,reasoning_levels:m.reasoning_levels}).collect())
    }
    async fn default_model(&self)->Result<Option<String>,String>{Ok((!self.config.model.is_empty()).then(||self.config.model.clone()))}
    async fn permissions(&self,configured:&str)->PermissionInfo{
        let mode=if configured=="inherit"{self.config.permission.as_str()}else{configured};
        let resolved=match mode {"auto"|"yolo"=>"auto","acceptEdits"=>"acceptEdits","readonly"=>"readonly",_=>"confirm"};
        PermissionInfo{resolved:resolved.into(),allowed:String::new(),disallowed:String::new()}
    }
    async fn run_turn(&self,request:TurnRequest<'_>,interrupt:Interrupt<'_>)->Result<TurnOutcome,String>{
        if self.endpoint.base_url.is_empty(){return Err("Configure base_url in Aureole config.json or set AUREOLE_BASE_URL.".into())}
        let model=request.session.model.as_deref().ok_or("Choose a model")?;
        let permission=self.permissions(request.mode).await.resolved;
        if request.hypernova {aureole_cli::write_output("Standalone Hypernova uses the highest advertised thinking tier; Galaxia and scheduled work require the Astrism host.\n");}
        let turn=runtime::Turn{config:&self.config_path,sid:&request.session.id,cwd:&request.session.cwd,prompt:request.prompt,system_prompt:self.config.system_prompt.as_deref(),model,thinking:request.thinking,permission:&permission,collaboration_mode:request.collaboration_mode,goal:request.goal,lsp_servers:&self.config.lsp_servers};
        tokio::select! {
            result=runtime::run_turn(&self.http,&self.endpoint,turn,&Terminal)=>result.map(TurnOutcome::Completed),
            _=interrupt=>Ok(TurnOutcome::Interrupted),
        }
    }
}
struct Terminal;
impl model::DeltaSink for Terminal {
    fn require_complete(&self)->bool{true}
    fn emit<'a>(&'a self,delta:&'a str,_:&'a str)->BoxFuture<'a,()>{Box::pin(async move{aureole_cli::write_output(delta)})}
}
impl runtime::Io for Terminal {
    fn confirm<'a>(&'a self,name:&'a str,detail:&'a str)->BoxFuture<'a,Result<bool,String>>{Box::pin(aureole_cli::confirm(name,detail))}
    fn ask<'a>(&'a self,args:&'a Value)->BoxFuture<'a,Result<String,String>>{Box::pin(aureole_cli::ask(args))}
    fn tool_started(&self,name:&str){aureole_cli::write_output(&format!("\n[tool] {name}\n"))}
    fn tool_finished(&self,name:&str,result:&str,error:bool){aureole_cli::tool_result(name,result,error)}
    fn plan(&self,plan:&Value){aureole_cli::show_plan(plan)}
}
fn main(){
    if let Err(e)=aureole_cli::run::<Standalone>(None){eprintln!("Aureole: {e}");std::process::exit(1)}
}
