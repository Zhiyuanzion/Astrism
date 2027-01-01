use astrism_adapter_runtime::*;
use serde_json::{json, Value};

mod adapter;
mod transcript;

#[tokio::main(flavor = "current_thread")]
async fn main() {
    astrism_runtime::run(handle).await
}

async fn handle(method: String, p: Value) -> Reply {
    match method.as_str() {
        method if method.starts_with("agent.transcript.") => {
            astrism_adapter_runtime::transcript::dispatch(&transcript::SPEC, method, &p)
        }
        "agent.executable" => Ok(json!(adapter::resolve_qoder_cli(&p["cli_path"].as_str().unwrap_or("")))),
        "agent.slash" | "agent.mentions" => Ok(json!([])),
        _ => dispatch(&adapter::Qoder, &method, &p),
    }
}
