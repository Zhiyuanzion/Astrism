//! Standalone JSON-lines provider, launched from this installed package.
use astrism_adapter_runtime::*;
use serde_json::{json,Value};
mod adapter;
mod transcript;
#[path="../../agent-pi/backend/transcript.rs"] mod pi_transcript;

mod discovery;
mod flags;
mod acp;

#[tokio::main(flavor="current_thread")]
async fn main(){astrism_runtime::run(handle).await}

async fn handle(method:String,p:Value)->Reply {
    match method.as_str(){
        "agent.transcript.usage"=>pi_transcript::usage_reply(&p),
        method if method.starts_with("agent.transcript.") => astrism_adapter_runtime::transcript::dispatch(&transcript::SPEC,method,&p),
"agent.slash"=>astrism_adapter_runtime::discovery::discover(&p,crate::discovery::slash_commands),
"agent.mentions"=>astrism_adapter_runtime::discovery::discover(&p,discovery::mentions),
"agent.acp"=>{
let cfg: AgentPluginConfig=decode(&p["config"])?;

Ok(json!(acp::launch(Some(cfg.cli_path.trim()).filter(|s|!s.is_empty()),text(&p,"mode")?)))
},
"agent.catalog"=>adapter::model_catalog::load().await,
        _=>dispatch(&adapter::Omp,&method,&p)
    }
}
