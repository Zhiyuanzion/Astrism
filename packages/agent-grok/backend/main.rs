use astrism_adapter_runtime::*;
use serde_json::{json, Value};

mod adapter;

#[tokio::main(flavor = "current_thread")]
async fn main() {
    astrism_runtime::run(handle).await
}

async fn handle(method: String, p: Value) -> Reply {
    match method.as_str() {
        "agent.acp" => {
            let cfg: AgentPluginConfig = decode(&p["config"])?;
            Ok(json!(adapter::acp_launch(&cfg, text(&p, "mode")?)))
        }
        "agent.executable" => Ok(json!(adapter::resolve_grok_cli(p["cli_path"].as_str().unwrap_or("")))),
        "agent.slash" | "agent.mentions" => Ok(json!([])),
        _ => dispatch(&adapter::Grok, &method, &p),
    }
}
