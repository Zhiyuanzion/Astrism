//! Standalone JSON-lines provider for Doubao CLI.
use astrism_adapter_runtime::{decode, dispatch, discovery::discover, text, AgentPluginConfig, Reply};
use serde_json::{json, Value};

mod acp;
mod adapter;
mod catalog;
mod discovery;

#[tokio::main(flavor = "current_thread")]
async fn main() {
    astrism_runtime::run(handle).await
}

async fn handle(method: String, params: Value) -> Reply {
    match method.as_str() {
        "agent.executable" => Ok(json!(adapter::resolve_launch(params["cli_path"].as_str()).ok())),
        "agent.acp" => {
            let cfg: AgentPluginConfig = decode(&params["config"])?;
            let override_path = Some(cfg.cli_path.trim()).filter(|s| !s.is_empty());
            adapter::resolve_launch(override_path)?;
            Ok(json!(acp::launch(override_path, text(&params, "mode")?)))
        }
        "agent.catalog" => catalog::load(params["config"]["cli_path"].as_str()).await,
        "agent.slash" => discover(&params, discovery::slash_commands),
        _ => dispatch(&adapter::Doubao, &method, &params),
    }
}
