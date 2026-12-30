//! Kimi's native ACP launch and model discovery.
use super::*;

pub(crate) static PROFILE: NativeAcp = NativeAcp {
    launch,
    invalid_launch: |cfg| crate::plugins::agents::kimi::adapter::resolve_launch(Some(cfg.cli_path.trim()))
        .err().unwrap_or_else(|| "Kimi Code ACP 不支持当前插件参数，请使用 Kimi 原生配置".into()),
    prefer_resume: true,
    reuse_mode_changes: true,
    thinking_optional: true,
    auth_message: "请先在终端执行 kimi login，再继续 Kimi Code 对话。",
    busy_code: "turn.agent_busy",
    busy_message: "Kimi Code 正在执行后台任务，当前消息未提交；可在任务结束后继续。",
    required_message: "Kimi Code 的 Astrism 对话需要原生 ACP，请检查已安装的 CLI 和连接设置",
};

pub(super) fn launch(override_path: Option<&str>, mode: &str) -> Option<Launch> {
    let mut argv = crate::plugins::agents::kimi::adapter::resolve_launch(override_path).ok()?;
    let mode = match mode {
        "inherit" => None,
        "default" => Some("default"),
        "plan" => Some("plan"),
        "yolo" => Some("yolo"),
        "auto" => Some("auto"),
        _ => return None,
    };
    argv.push("acp".into());
    Some(Launch { registry: None, argv, mode })
}

/// Kimi models advertise different thinking choices, so only attach the
/// choices confirmed for each model. The probe never sends a user prompt.
async fn kimi_model_catalog(
    state: &AppState,
    cfg: &AgentPluginConfig,
) -> AcpResult<Value> {
    let mut argv = crate::commands::agents::kimi::resolve_launch(Some(cfg.cli_path.trim()))?;
    argv.push("acp".into());
    let launch = Launch { argv, mode: None, registry: None };
    let cwd = std::env::temp_dir().to_string_lossy().into_owned();
    let (mut conn, _) = Connection::open(state, launch, "kimi", &cwd, None, false).await?;
    let session = conn.rpc("session/new", json!({"cwd": cwd, "mcpServers": []})).await;
    let out = match session {
        Ok(res) => {
            conn.session = res["sessionId"].as_str().unwrap_or_default().to_owned();
            conn.config = res["configOptions"].clone();
            let (mut models, configured_model, configured_thinking) = model_catalog_from_session(&res);
            for m in &mut models {
                let levels = if m["id"] == configured_model {
                    thought_levels(&res["configOptions"]).0
                } else if let Some(id) = m["id"].as_str() {
                    match conn.select_config("model", id).await {
                        Ok(()) => thought_levels(&conn.config).0,
                        Err(_) => Vec::new(),
                    }
                } else { Vec::new() };
                m["thinking"] = json!(levels);
            }
            if let Some(orig) = configured_model.as_str() {
                let _ = conn.select_config("model", orig).await;
            }
            let empty = models.is_empty();
            Ok(json!({
                "models": models, "thinking_embedded": false,
                "configured_model": configured_model, "configured_thinking": configured_thinking,
                "source": "Kimi Code ACP", "problem": if empty { json!("empty") } else { Value::Null },
                "warning": if empty { json!("Kimi Code 未公开模型目录") } else { Value::Null },
            }))
        }
        Err(err) => Err(err),
    };
    if !conn.session.is_empty() {
        let sid = conn.session.clone();
        let _ = conn.rpc("session/delete", json!({"sessionId": sid})).await;
    }
    let _ = conn.relay.close(state).await;
    out
}


pub(in crate::commands) async fn catalog(state: &AppState) -> AcpResult<Value> {
    let cfg = state.config.read().await.plugins.agent_config("kimi");
    match kimi_model_catalog(state, &cfg).await {
        Ok(catalog) => Ok(catalog),
        Err(err) => Ok(json!({
            "models": [], "thinking_embedded": false,
            "configured_model": null, "configured_thinking": null,
            "source": "Kimi Code ACP", "problem": "failed", "warning": err,
        })),
    }
}
