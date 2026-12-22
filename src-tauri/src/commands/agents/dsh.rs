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
    fn key(&self) -> &'static str {
        "dsh"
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_session_and_final_events() {
        let raw = r#"{"type":"session","sessionId":"session-a","cwd":"D:\x"}
{"type":"status","phase":"turn_end","turn":1}
{"type":"final","sessionId":"session-a","reason":{"kind":"ok"},"text":"OK"}"#;
        let res = parse_json_output(raw);
        assert_eq!(res.reply, "OK");
        assert_eq!(res.agent_session_id.as_deref(), Some("session-a"));
    }

    #[test]
    fn surfaces_error_final_message() {
        let raw = r#"{"type":"session","sessionId":"session-b"}
{"type":"final","sessionId":"session-b","reason":{"kind":"error","error":{"message":"boom"}},"text":""}"#;
        let res = parse_json_output(raw);
        assert_eq!(res.reply, "boom");
    }
}
