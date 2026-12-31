//! Kimi Code uses its installed CLI and existing login/configuration.
use crate::commands::agents::{AgentAdapter, TurnSpec};
use crate::commands::herdr::{find_agent_executable, AgentTurnResult};
use std::path::{Path, PathBuf};

pub struct Kimi;

/// npm's Windows command shim is not an ACP executable. Launch the official
/// package entry with Node instead of passing a JSON-RPC pipe through cmd.exe.
pub(crate) fn resolve_launch(configured_path: Option<&str>) -> Result<Vec<String>, String> {
    let path = configured_path
        .filter(|s| !s.trim().is_empty()).map(PathBuf::from)
        .or_else(|| find_agent_executable("kimi").map(PathBuf::from))
        .ok_or("未找到 Kimi Code CLI，请先安装 @moonshot-ai/kimi-code")?;
    if !path.is_absolute() || !path.is_file() {
        return Err("Kimi Code CLI 路径不可用".into());
    }
    #[cfg(windows)]
    {
        let extension = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        if extension.eq_ignore_ascii_case("cmd") || extension.eq_ignore_ascii_case("bat") {
            let entry = path.parent().ok_or("Kimi Code CLI 路径不可用")?
                .join("node_modules/@moonshot-ai/kimi-code/dist/main.mjs");
            if !entry.is_file() {
                return Err("没有找到 Kimi Code 的 npm 入口；请配置 kimi.exe 或 dist/main.mjs".into());
            }
            return node_launch(&entry);
        }
    }
    if path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("mjs")) {
        return node_launch(&path);
    }
    Ok(vec![path.to_string_lossy().into_owned()])
}

fn node_launch(entry: &Path) -> Result<Vec<String>, String> {
    let node = find_agent_executable("node").ok_or("Kimi Code npm 安装需要 Node.js")?;
    let node_path = Path::new(&node);
    if !node_path.is_absolute() || !node_path.is_file() {
        return Err("Kimi Code 的 Node.js 路径不可用".into());
    }
    #[cfg(windows)]
    if !node_path.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")) {
        return Err("Kimi Code npm 安装需要 node.exe".into());
    }
    Ok(vec![node, entry.to_string_lossy().into_owned()])
}

impl AgentAdapter for Kimi {
    fn model_catalog<'a>(&'a self, state: &'a crate::models::AppState) -> Option<futures_util::future::BoxFuture<'a, Result<serde_json::Value, String>>> {
        Some(Box::pin(crate::commands::approvals::acp::kimi_catalog(state)))
    }

    fn key(&self) -> &'static str { "kimi" }
    fn aliases(&self) -> &'static [&'static str] { &["kimi-code"] }
    fn terminal_launch(&self, model: Option<&str>) -> Vec<String> {
        let mut argv = resolve_launch(None).unwrap_or_else(|_| vec!["kimi".into()]);
        append_model(&mut argv, model);
        argv
    }
    fn terminal_launch_with_config(&self, model: Option<&str>, cfg: &crate::plugins::agents::AgentPluginConfig) -> Result<Vec<String>, String> {
        let mut argv = resolve_launch(Some(cfg.cli_path.trim()))?;
        append_model(&mut argv, model);
        Ok(argv)
    }
    fn native_acp(&self) -> Option<&'static crate::commands::approvals::acp::NativeAcp> {
        Some(&crate::commands::approvals::acp::KIMI_PROFILE)
    }
    fn turn_argv(&self, _spec: &TurnSpec, _pi_entry: Option<&str>, _pi_ext: Option<&Path>) -> Vec<String> {
        // Managed Kimi turns use ACP or KAP. Print mode has implicit auto approval,
        // so it is not a compatible fallback.
        Vec::new()
    }
    fn turn_argv_with_config(&self, _spec: &TurnSpec, _pi_entry: Option<&str>, _pi_ext: Option<&Path>, _cfg: &crate::plugins::agents::AgentPluginConfig) -> Result<Vec<String>, String> {
        Err("Kimi Code 的 Astrism 会话使用原生 ACP".into())
    }
    fn headless_transport(&self) -> Option<&'static str> { Some("kimi-kap") }
    fn headless_injected_mcp(&self) -> bool { false }
    fn headless_turn<'a>(
        &self,
        state: &'a crate::models::AppState,
        cwd: Option<&'a str>,
        native_session: Option<&'a str>,
        model: Option<&'a str>,
        thinking: Option<&'a str>,
        ephemeral: bool,
        prompt: &'a str,
        prepared: &'a crate::commands::agent_engine::PreparedTurnContext,
    ) -> Option<futures_util::future::BoxFuture<'a, Result<AgentTurnResult, String>>> {
        Some(Box::pin(super::kap::headless_turn(state, cwd, native_session, model, thinking, ephemeral, prompt, prepared)))
    }

    fn parse_turn_output(&self, _stdout: &str, _fallback_session: Option<&str>, fallback: &AgentTurnResult) -> AgentTurnResult {
        fallback.clone()
    }
}

pub(crate) fn append_model(argv: &mut Vec<String>, model: Option<&str>) {
    if let Some(model) = model.filter(|m| !m.trim().is_empty()) {
        argv.extend(["--model".to_string(), model.to_owned()]);
    }
}
