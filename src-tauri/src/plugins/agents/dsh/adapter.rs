//! dsh (DeepSeek Harness) adapter: `dsh --profile headless --json` turns.

use super::{CatalogResult, TurnSpec};
use crate::commands::herdr::AgentTurnResult;
use serde_json::Value;
use std::path::Path;

pub struct Dsh;

pub fn parse_json_output(stdout: &str) -> AgentTurnResult {
    let mut result = AgentTurnResult {
        mode: "json".to_string(),
        ..Default::default()
    };
    for line in stdout.lines() {
        let Ok(ev) = serde_json::from_str::<Value>(line.trim()) else {
            continue;
        };
        match ev["type"].as_str() {
            Some("session") => {
                if let Some(sid) = ev["sessionId"].as_str() {
                    result.agent_session_id = Some(sid.to_string());
                }
            }
            Some("final") => {
                if result.agent_session_id.is_none() {
                    result.agent_session_id = ev["sessionId"].as_str().map(str::to_string);
                }
                let text = ev["text"].as_str().unwrap_or("").trim().to_string();
                if !text.is_empty() {
                    result.reply = text;
                } else if let Some(message) = ev["reason"]["error"]["message"].as_str() {
                    if result.reply.is_empty() {
                        result.reply = message.to_string();
                    }
                }
            }
            _ => {}
        }
    }
    if result.reply.is_empty() {
        // Plain fallback if the harness printed a final message without events.
        let text = stdout.trim();
        if !text.starts_with('{') {
            result.reply = text.to_string();
        }
    }
    result
}

impl super::AgentAdapter for Dsh {

    fn windows_shim_script(&self) -> Option<&'static str> { Some("@deepseek-ai/dsh/lib/bin.js") }
    fn check_turn_stdout(&self, stdout: &str) -> Result<(), String> {
        if stdout.lines().filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .any(|ev| ev["type"] == "final" && ev["reason"]["error"].is_object()) {
            return Err("DSH 未完成回复，请检查本机配置与额度".into());
        }
        Ok(())
    }

    fn key(&self) -> &'static str {
        "dsh"
    }

    fn builtin_acp(&self) -> bool {
        true
    }

    fn acp_extension_launch(
        &self,
        cfg: &crate::plugins::agents::AgentPluginConfig,
        mode: &str,
    ) -> Option<crate::commands::approvals::acp::Launch> {
        if !matches!(mode, "inherit" | "standard") {
            return None;
        }
        let override_path = Some(cfg.cli_path.trim()).filter(|s| !s.is_empty());
        let cli = override_path
            .map(str::to_string)
            .or_else(|| crate::commands::herdr::find_agent_executable("dsh"))?;
        let cli = std::path::PathBuf::from(cli);
        #[cfg(windows)]
        if cli
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("cmd"))
        {
            let entry = cli
                .parent()?
                .join("node_modules/@deepseek-ai/dsh/lib/bin.js");
            let node = std::path::PathBuf::from(crate::commands::herdr::find_agent_executable("node")?);
            return (entry.is_file()
                && node.is_absolute()
                && node.is_file()
                && node.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")))
            .then(|| crate::commands::approvals::acp::Launch {
                registry: None,
                argv: vec![
                    node.to_string_lossy().into_owned(),
                    entry.to_string_lossy().into_owned(),
                    "--profile".into(),
                    "acp".into(),
                ],
                mode: None,
            });
        }
        if !cli.is_absolute() || !cli.is_file() {
            return None;
        }
        #[cfg(windows)]
        if !cli.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")) {
            return None;
        }
        Some(crate::commands::approvals::acp::Launch {
            registry: None,
            argv: vec![
                cli.to_string_lossy().into_owned(),
                "--profile".into(),
                "acp".into(),
            ],
            mode: None,
        })
    }

    fn terminal_launch(&self, _model: Option<&str>) -> Vec<String> {
        vec!["dsh".to_string(), "tui".to_string()]
    }

    fn turn_argv(&self, spec: &TurnSpec, _pi_entry: Option<&str>, _pi_ext: Option<&Path>) -> Vec<String> {
        let mut argv = vec![
            "dsh".to_string(),
            "--profile".to_string(),
            "headless".to_string(),
            "--json".to_string(),
        ];
        if !spec.ephemeral {
            if let Some(sid) = spec
                .agent_session_id
                .map(str::trim)
                .filter(|s| !s.is_empty() && s.starts_with("session-"))
            {
                argv.push("--session-id".to_string());
                argv.push(sid.to_string());
            }
        }
        argv.push(spec.prompt.to_string());
        argv
    }

    fn turn_argv_with_config(
        &self,
        spec: &TurnSpec,
        pi_entry: Option<&str>,
        pi_ext: Option<&Path>,
        plugin_cfg: &crate::plugins::agents::AgentPluginConfig,
    ) -> Result<Vec<String>, String> {
        let mut argv = self.turn_argv(spec, pi_entry, pi_ext);
        let extras = crate::plugins::agents::dsh::extra_turn_args(plugin_cfg);
        if !extras.is_empty() {
            let insert_at = argv.len().saturating_sub(1);
            argv.splice(insert_at..insert_at, extras);
        }
        Ok(argv)
    }

    fn parse_turn_output(
        &self,
        stdout: &str,
        fallback_session: Option<&str>,
        fallback: &AgentTurnResult,
    ) -> AgentTurnResult {
        let mut result = parse_json_output(stdout);
        if result.agent_session_id.is_none() {
            result.agent_session_id = fallback_session.map(str::to_string);
        }
        if result.reply.trim().is_empty() {
            result.reply = fallback.reply.clone();
        }
        result
    }

    fn catalog_static(&self) -> Option<CatalogResult> {
        None
    }
}
