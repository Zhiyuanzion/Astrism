//! claude adapter: `claude -p` one-shot turns, `--resume <session-id>` to
//! continue an existing conversation.

use super::{CatalogResult, TurnSpec};
use crate::commands::herdr::AgentTurnResult;
use std::path::{Path, PathBuf};

#[path = "catalog.rs"]
mod model_catalog;

pub struct Claude;

impl super::AgentAdapter for Claude {

    fn commit_context_on_turn_result(&self) -> bool { true }
    fn uses_native_project_exec(&self) -> bool { true }
    fn windows_shim_exe(&self) -> Option<&'static str> { Some("@anthropic-ai/claude-code/bin/claude.exe") }
    #[cfg(windows)]
    fn windows_native_program(&self, mut bin: PathBuf, modules: &Path) -> Result<(PathBuf, Option<PathBuf>), String> {
        let found_claude = [
            bin.with_extension("exe"),
            modules.join("@anthropic-ai/claude-code/bin/claude.exe"),
        ]
        .into_iter()
        .find(|p| p.is_file());
        if let Some(exe) = found_claude {
            bin = exe;
            Ok((bin, None))
        } else {
            let js_entry = modules.join("@anthropic-ai/claude-code/cli.js");
            if js_entry.is_file() { Ok((bin, Some(js_entry))) }
            else { Ok((modules.join("@anthropic-ai/claude-code/bin/claude.exe"), None)) }
        }
    }
    fn inject_mcp_bridge_args(
        &self,
        bridge: &crate::mcp_bridge::McpBridge,
        session_id: &str,
        argv: &mut Vec<String>,
    ) -> Result<Option<crate::mcp_bridge::TempMcpConfig>, String> {
        let guard = bridge.write_claude_mcp_config(session_id)?;
        let extra = crate::plugins::agents::claude::mcp_args(guard.path());
        let insert_at = argv.len().saturating_sub(1);
        argv.splice(insert_at..insert_at, extra);
        Ok(Some(guard))
    }

    fn configured_model(&self) -> (Option<String>, Option<String>) {
        model_catalog::configured_model()
    }
    fn model_catalog<'a>(&'a self, state: &'a crate::models::AppState) -> Option<futures_util::future::BoxFuture<'a, Result<serde_json::Value, String>>> {
        Some(Box::pin(model_catalog::load(state)))
    }

    fn boost_strategy(&self) -> Option<(&'static str, &'static str)> {
        Some(("claude-fork-session", "Boost · 原生 --resume --fork-session 临时分支（完整上下文、MCP 工具与系统提示词前缀）"))
    }
    fn boost_sample<'a>(&self, sample: super::PredictionSample<'a>) -> Option<futures_util::future::BoxFuture<'a, Result<String, String>>> {
        Some(Box::pin(crate::commands::approvals::claude_sample(sample.session, sample.prompt, sample.model,
            sample.thinking, sample.permission_mode, sample.plugin_cfg, sample.mcp,
            sample.static_system_prompt, sample.timeout_secs, sample.cancel_rx)))
    }
    fn key(&self) -> &'static str {
        "claude"
    }

    fn supports_acp_extension(&self) -> bool {
        true
    }

    fn acp_extension_launch(
        &self,
        cfg: &crate::plugins::agents::AgentPluginConfig,
        mode: &str,
    ) -> Option<crate::commands::approvals::acp::Launch> {
        let extension = cfg.acp_adapter_path.trim();
        if extension.is_empty() || !cfg.cli_path.trim().is_empty() {
            return None;
        }
        let target = match mode {
            "default" | "plan" | "acceptEdits" => mode,
            _ => return None,
        };
        crate::commands::approvals::acp::extension_launch(extension, Some(target.to_string()))
    }

    fn acp_registry_mode(&self, mode: &str) -> Option<Option<String>> {
        match mode {
            "default" | "acceptEdits" | "plan" => Some(Some(mode.to_string())),
            _ => None,
        }
    }

    fn terminal_launch(&self, model: Option<&str>) -> Vec<String> {
        let mut argv = vec!["claude".to_string()];
        if let Some(m) = model.map(str::trim).filter(|s| !s.is_empty()) {
            argv.push("--model".to_string());
            argv.push(m.to_string());
        }
        argv
    }

    fn turn_argv(
        &self,
        spec: &TurnSpec,
        pi_entry: Option<&str>,
        pi_ext: Option<&Path>,
    ) -> Vec<String> {
        self.turn_argv_with_config(
            spec,
            pi_entry,
            pi_ext,
            &crate::plugins::agents::AgentPluginConfig::default(),
        )
        .unwrap_or_default()
    }

    fn turn_argv_with_config(
        &self,
        spec: &TurnSpec,
        _pi_entry: Option<&str>,
        _pi_ext: Option<&Path>,
        plugin_cfg: &crate::plugins::agents::AgentPluginConfig,
    ) -> Result<Vec<String>, String> {
        let mut argv = vec!["claude".to_string(), "-p".to_string()];
        argv.extend(["--output-format".to_string(), "json".to_string()]);
        if spec.ephemeral {
            argv.push("--no-session-persistence".to_string());
        } else if let Some(sid) = spec
            .agent_session_id
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.starts_with("hub-"))
        {
            argv.push("--resume".to_string());
            argv.push(sid.to_string());
        }
        if let Some(m) = spec.model.map(str::trim).filter(|s| !s.is_empty()) {
            argv.push("--model".to_string());
            argv.push(m.to_string());
        }
        let (flags, _envs) =
            crate::plugins::agents::claude::build_cli_flags(None, spec.thinking, plugin_cfg)?;
        argv.extend(flags);
        argv.push(spec.prompt.to_string());
        Ok(argv)
    }

    fn append_system_prompt(&self, argv: &mut Vec<String>, prompt: &str) {
        let insert_at = argv.len().saturating_sub(1);
        argv.splice(
            insert_at..insert_at,
            ["--append-system-prompt".to_string(), prompt.to_string()],
        );
    }

    fn parse_turn_output(
        &self,
        stdout: &str,
        fallback_session: Option<&str>,
        fallback: &AgentTurnResult,
    ) -> AgentTurnResult {
        if let Ok(event) = serde_json::from_str::<serde_json::Value>(stdout.trim()) {
            if event["type"] == "result" {
                return AgentTurnResult {
                    reply: if event["is_error"] == true {
                        String::new()
                    } else {
                        event["result"]
                            .as_str()
                            .unwrap_or_default()
                            .trim()
                            .to_owned()
                    },
                    agent_session_id: event["session_id"]
                        .as_str()
                        .or(fallback_session)
                        .map(str::to_owned),
                    cost_usd: event["total_cost_usd"].as_f64(),
                    turn_usage: crate::plugins::gateway::external_usage::claude_usage(&event["usage"], &event["total_cost_usd"]),
                    actual_model: event["modelUsage"]
                        .as_object()
                        .filter(|m| m.len() == 1)
                        .and_then(|m| m.keys().next().cloned()),
                    mode: "json".into(),
                    ..fallback.clone()
                };
            }
        }
        AgentTurnResult {
            reply: stdout.trim().to_string(),
            mode: "text".to_string(),
            ..fallback.clone()
        }
    }

    fn catalog_static(&self) -> Option<CatalogResult> {
        None
    }
}
