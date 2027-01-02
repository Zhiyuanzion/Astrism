//! Standalone JSON-lines provider for CodeBuddy CLI.
use astrism_adapter_runtime::{
    decode, dispatch, discovery::discover, text, transcript as rt_transcript, AgentPluginConfig,
    Reply,
};
use serde_json::{json, Value};

mod accounts;
mod acp;
mod adapter;
mod discovery;
mod transcript;

#[tokio::main(flavor = "current_thread")]
async fn main() {
    astrism_runtime::run(handle).await
}

async fn handle(method: String, params: Value) -> Reply {
    if method.starts_with("agent.transcript.") {
        return rt_transcript::dispatch(&transcript::SPEC, &method, &params);
    }
    if method == "command" {
        if let Some(cmd) = params["command"].as_str() {
            if let Some(reply) = accounts::handle_command(cmd, &params["params"]).await {
                return reply;
            }
        }
    }
    match method.as_str() {
        "agent.executable" => Ok(json!(adapter::resolve_display_executable(
            params["cli_path"].as_str()
        )
        .ok())),
        "agent.acp" => {
            let cfg: AgentPluginConfig = decode(&params["config"])?;
            Ok(json!(acp::launch(&cfg, text(&params, "mode")?, None)?))
        }
        "agent.slash" => discover(&params, discovery::slash_commands),
        _ => dispatch(&adapter::CodeBuddy, &method, &params),
    }
}
