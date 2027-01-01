//! Standalone JSON-lines provider, launched from this installed package.
use astrism_adapter_runtime::*;
use serde_json::{json,Value};
mod adapter;
mod transcript;

mod discovery;
mod flags;
mod acp;

#[tokio::main(flavor="current_thread")]
async fn main(){astrism_runtime::run(handle).await}

async fn handle(method:String,p:Value)->Reply {
    match method.as_str(){
        method if method.starts_with("agent.transcript.") => astrism_adapter_runtime::transcript::dispatch(&transcript::SPEC,method,&p),
"agent.slash"=>astrism_adapter_runtime::discovery::discover(&p,crate::discovery::slash_commands),
"agent.mentions"=>astrism_adapter_runtime::discovery::discover(&p,discovery::mentions),
"agent.acp"=>{
let cfg: AgentPluginConfig=decode(&p["config"])?;

Ok(json!(acp::launch(Some(cfg.cli_path.trim()).filter(|s|!s.is_empty()),text(&p,"mode")?)))
},
"agent.catalog"=>{
let path=p["config"]["cli_path"].as_str().map(str::trim).filter(|s|!s.is_empty());
adapter::model_catalog::load(path).await
},
"agent.executable"=>Ok(json!(find_agent_executable("agy").or_else(||{
let binary=adapter::resolve_agy_binary();
binary.is_file().then(||binary.to_string_lossy().into_owned())
}).or_else(||find_agent_executable("antigravity")))),
"agent.boost"=>{
let (_tx,rx)=tokio::sync::watch::channel(false);
let session=decode(&p["session"])?;
let reply=adapter::run_agy_btw_sample(&session,text(&p,"prompt")?,p["model"].as_str(),decode(&p["timeout"])? ,rx).await?;
Ok(json!(reply))
},
        _=>dispatch(&adapter::Agy,&method,&p)
    }
}
