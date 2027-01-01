//! Standalone JSON-lines provider, launched from this installed package.
use astrism_adapter_runtime::*;
use serde_json::{json,Value};
mod adapter;
mod discovery;
mod flags;

#[tokio::main(flavor="current_thread")]
async fn main(){astrism_runtime::run(handle).await}

async fn handle(method:String,p:Value)->Reply {
    match method.as_str(){
"agent.slash"=>astrism_adapter_runtime::discovery::discover(&p,crate::discovery::slash_commands),
"agent.mentions"=>astrism_adapter_runtime::discovery::discover(&p,discovery::mentions),
        _=>dispatch(&adapter::Dsh,&method,&p)
    }
}
