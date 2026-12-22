//! claude adapter: `claude -p` one-shot turns, `--resume <session-id>` to
//! continue an existing conversation.

use super::{CatalogResult, TurnSpec};
use crate::commands::herdr::AgentTurnResult;
use std::path::Path;

pub struct Claude;

impl super::AgentAdapter for Claude {
    fn key(&self) -> &'static str {
        "claude"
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::agents::AgentAdapter;

    #[test]
    fn structured_reply_binds_session_and_ephemeral_turn_never_resumes() {
        let event = r#"{"type":"result","session_id":"session-42","result":"已核对","modelUsage":{"model-a":{}}}"#;
        let turn = Claude.parse_turn_output(event, None, &AgentTurnResult::default());
        assert_eq!(turn.reply, "已核对");
        assert_eq!(turn.agent_session_id.as_deref(), Some("session-42"));
        assert_eq!(turn.actual_model.as_deref(), Some("model-a"));
        let mut spec = TurnSpec {
            agent_session_id: turn.agent_session_id.as_deref(),
            model: None,
            thinking: None,
            ephemeral: false,
            prompt: "follow up",
        };
        let argv = Claude.turn_argv(&spec, None, None);
        assert!(argv.windows(2).any(|v| v == ["--resume", "session-42"]));
        assert!(argv.windows(2).any(|v| v == ["--output-format", "json"]));
        spec.ephemeral = true;
        let argv = Claude.turn_argv(&spec, None, None);
        assert!(argv.iter().any(|s| s == "--no-session-persistence"));
        assert!(!argv.iter().any(|s| s == "--resume"));
    }

    #[test]
    fn turn_argv_applies_plugin_permission_effort_and_tool_acl() {
        let cfg = crate::plugins::agents::AgentPluginConfig {
            permission_mode: "bypassPermissions".into(),
            default_thinking: "high".into(),
            allowed_tools: "Read,Edit".into(),
            disallowed_tools: "Bash(rm:*)".into(),
            extra_args: "--max-turns 4".into(),
            ..Default::default()
        };
        let spec = TurnSpec {
            agent_session_id: Some("session-99"),
            model: Some("claude-sonnet-4"),
            thinking: None,
            ephemeral: false,
            prompt: "audit",
        };
        let argv = Claude.turn_argv_with_config(&spec, None, None, &cfg).unwrap();
        assert!(argv.windows(2).any(|w| w == ["--permission-mode", "bypassPermissions"]));
        assert!(argv.iter().any(|s| s == "--dangerously-skip-permissions"));
        assert!(argv.windows(2).any(|w| w == ["--effort", "high"]));
        assert!(argv.windows(2).any(|w| w == ["--allowedTools", "Read,Edit"]));
        assert!(argv.windows(2).any(|w| w == ["--disallowedTools", "Bash(rm:*)"]));
        assert!(argv.windows(2).any(|w| w == ["--max-turns", "4"]));
        assert_eq!(argv.last().map(String::as_str), Some("audit"));
    }

    #[test]
    fn appends_system_prompt_only_when_requested() {
        let cfg = crate::plugins::agents::AgentPluginConfig::default();
        let req = TurnSpec {
            agent_session_id: None,
            model: None,
            thinking: None,
            ephemeral: true,
            prompt: "summarize",
        };
        let prompt = crate::mcp_bridge::intelligent_ui_system_prompt(true);

        let enabled = super::super::turn_argv_for_with_options(
            "claude",
            &req,
            None,
            None,
            &cfg,
            Some(prompt),
        )
        .unwrap();
        assert!(enabled
            .windows(2)
            .any(|w| w == ["--append-system-prompt", prompt]));
        assert_eq!(enabled.last().map(String::as_str), Some("summarize"));

        let disabled = super::super::turn_argv_for_with_options(
            "claude",
            &req,
            None,
            None,
            &cfg,
            None,
        )
        .unwrap();
        assert!(!disabled.iter().any(|s| s == "--append-system-prompt"));
    }
}
