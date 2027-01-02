//! Standalone JSON-lines provider, launched from this installed package.
use astrism_adapter_runtime::*;
use serde_json::{json,Value};
mod adapter;
mod discovery;
mod flags;

#[tokio::main(flavor="current_thread")]
async fn main(){astrism_runtime::run(handle).await}

async fn handle(method:String,p:Value)->Reply {
    if method == "command" {
        match p["command"].as_str() {
            Some("get_mode") => return Ok(json!({ "mode": adapter::read_dsh_mode() })),
            Some("set_mode") => {
                let mode = p["params"]["mode"].as_str().unwrap_or("");
                let saved = adapter::write_dsh_mode(mode)?;
                return Ok(json!({ "mode": saved }));
            }
            _ => {}
        }
    }
    match method.as_str(){
"agent.executable"=>Ok(json!(adapter::resolve_display_executable(p["cli_path"].as_str()).ok())),
"agent.slash"=>astrism_adapter_runtime::discovery::discover(&p,crate::discovery::slash_commands),
"agent.mentions"=>astrism_adapter_runtime::discovery::discover(&p,discovery::mentions),
        _=>dispatch(&adapter::Dsh,&method,&p)
    }
}
