//! Standalone JSON-lines provider, launched from this installed package.
use astrism_adapter_runtime::*;
use serde_json::{json,Value};
mod adapter;
mod transcript;

mod discovery;
mod flags;
mod protocol;

#[tokio::main(flavor="current_thread")]
async fn main(){astrism_runtime::run(handle).await}

async fn handle(method:String,p:Value)->Reply {
    match method.as_str(){
        method if method.starts_with("agent.transcript.") => astrism_adapter_runtime::transcript::dispatch(&transcript::SPEC,method,&p),
"agent.begin"=>protocol::begin_turn(&p).await,
"agent.receive"|"agent.close"|"agent.steer"=>interactive::handle(&method,&p),
"agent.fork"=>protocol::fork(&p).await,

"agent.slash"=>astrism_adapter_runtime::discovery::discover(&p,crate::discovery::slash_commands),
"agent.mentions"=>astrism_adapter_runtime::discovery::discover(&p,discovery::mentions),
"agent.catalog"=>adapter::model_catalog::load().await,
"agent.mcp"=>{
let mut argv:Vec<String>=decode(&p["argv"])?;
let index=argv.iter().position(|x|x=="--").unwrap_or_else(||argv.len().saturating_sub(1));
argv.splice(index..index,flags::mcp_args(text(&p,"url")?,text(&p,"session")?));
Ok(json!(argv))
},
        _=>dispatch(&adapter::Codex,&method,&p)
    }
}
