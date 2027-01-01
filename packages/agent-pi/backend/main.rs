//! Standalone JSON-lines provider, launched from this installed package.
use astrism_adapter_runtime::*;
use serde_json::{json,Value};
mod adapter;
mod transcript;

mod discovery;
mod flags;

#[tokio::main(flavor="current_thread")]
async fn main(){astrism_runtime::run(handle).await}

async fn handle(method:String,p:Value)->Reply {
    match method.as_str(){
        "agent.transcript.usage"=>transcript::usage_reply(&p),
        method if method.starts_with("agent.transcript.") => astrism_adapter_runtime::transcript::dispatch(&transcript::SPEC,method,&p),
"agent.slash"=>astrism_adapter_runtime::discovery::discover(&p,crate::discovery::slash_commands),
"agent.mentions"=>astrism_adapter_runtime::discovery::discover(&p,discovery::mentions),
"agent.catalog"=>adapter::model_catalog::load().await,
"agent.executable"=>Ok(json!(adapter::cli_entry().map(|p|p.to_string_lossy().into_owned()).or_else(||find_agent_executable("pi")))),
        _=>dispatch(&adapter::Pi,&method,&p)
    }
}
