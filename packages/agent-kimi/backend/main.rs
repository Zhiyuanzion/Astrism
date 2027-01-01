//! Standalone JSON-lines provider, launched from this installed package.
use astrism_adapter_runtime::*;
use serde_json::{json,Value};
mod adapter;
mod transcript;

mod discovery;
mod acp;
mod kap;

#[tokio::main(flavor="current_thread")]
async fn main(){astrism_runtime::run(handle).await}

async fn handle(method:String,p:Value)->Reply {
    match method.as_str(){
        method if method.starts_with("agent.transcript.") => astrism_adapter_runtime::transcript::dispatch(&transcript::SPEC,method,&p),
"agent.slash"=>astrism_adapter_runtime::discovery::discover(&p,crate::discovery::slash_commands),
"agent.acp"=>{
let cfg: AgentPluginConfig=decode(&p["config"])?;
adapter::resolve_launch(Some(&cfg.cli_path))?;
Ok(json!(acp::launch(Some(cfg.cli_path.trim()).filter(|s|!s.is_empty()),text(&p,"mode")?)))
},
"agent.headless"=>kap::headless_turn(&p).await,
        _=>dispatch(&adapter::Kimi,&method,&p)
    }
}
