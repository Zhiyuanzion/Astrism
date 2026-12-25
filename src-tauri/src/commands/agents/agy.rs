//! agy adapter: `--print=<prompt>` with `stream-json` direct child turns;
//! model ids embed the reasoning level (`gemini-4-neon-high`), so there is no
//! separate thinking control.

use super::{CatalogModel, CatalogResult, TurnSpec};
use crate::commands::herdr::AgentTurnResult;
use serde_json::Value;
use std::path::Path;

pub(crate) fn resolve_agy_binary() -> std::path::PathBuf {
    #[cfg(target_os = "windows")]
    {
        if let Ok(local_app) = std::env::var("LOCALAPPDATA") {
            let candidate = std::path::PathBuf::from(local_app)
                .join("agy")
                .join("bin")
                .join("agy.exe");
            if candidate.is_file() {
                return candidate;
            }
        }
        if let Ok(profile) = std::env::var("USERPROFILE") {
            let candidate = std::path::PathBuf::from(profile)
                .join(".local")
                .join("bin")
                .join("agy.exe");
            if candidate.is_file() {
                return candidate;
            }
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        if let Ok(home) = std::env::var("HOME") {
            let candidate = std::path::PathBuf::from(home)
                .join(".local")
                .join("bin")
                .join("agy");
            if candidate.is_file() {
                return candidate;
            }
        }
    }
    std::path::PathBuf::from("agy")
}

pub struct Agy;

impl super::AgentAdapter for Agy {
    fn key(&self) -> &'static str {
        "agy"
    }

    fn aliases(&self) -> &'static [&'static str] {
        &["antigravity"]
    }

    fn streams(&self) -> bool {
        true
    }

    fn terminal_launch(&self, model: Option<&str>) -> Vec<String> {
        let mut argv = vec!["agy".to_string()];
        if let Some(m) = model.map(str::trim).filter(|s| !s.is_empty()) {
            argv.push("--model".to_string());
            argv.push(m.to_string());
        }
        argv
    }

    fn turn_argv(&self, spec: &TurnSpec, _pi_entry: Option<&str>, _pi_ext: Option<&Path>) -> Vec<String> {
        let mut argv = vec![
            "agy".to_string(),
            "--disable-slash-commands".to_string(),
            "--output-format".to_string(),
            "stream-json".to_string(),
        ];
        if let Some(sid) = spec
            .agent_session_id
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.starts_with("hub-"))
        {
            argv.push("--conversation".to_string());
            argv.push(sid.to_string());
        }
        if let Some(m) = spec.model.map(str::trim).filter(|s| !s.is_empty()) {
            argv.push("--model".to_string());
            argv.push(m.to_string());
        }
        // Attach the prompt directly to `--print=...` and keep other flags before it
        // so `agy` does not misparse flags as the prompt value.
        argv.push(format!("--print={}", spec.prompt));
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
        let extras = crate::plugins::agents::agy::extra_turn_args(plugin_cfg);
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
        let trimmed = stdout.trim();
        if let Ok(val) = serde_json::from_str::<Value>(trimmed) {
            if let Some(resp) = val["response"].as_str() {
                return AgentTurnResult {
                    reply: resp.trim().to_string(),
                    agent_session_id: val["conversation_id"]
                        .as_str()
                        .filter(|s| !s.trim().is_empty())
                        .map(str::to_string)
                        .or_else(|| fallback_session.map(str::to_string)),
                    mode: "json".to_string(),
                    ..fallback.clone()
                };
            }
        }
        // Fallback: if stdout is NDJSON stream-json, inspect the final result event.
        for line in trimmed.lines().rev() {
            let Ok(ev) = serde_json::from_str::<Value>(line.trim()) else {
                continue;
            };
            if ev["event"] == "result" {
                let res = &ev["result"];
                let reply = res["response"].as_str().unwrap_or("").trim().to_string();
                let sid = res["conversation_id"]
                    .as_str()
                    .filter(|s| !s.trim().is_empty())
                    .map(str::to_string)
                    .or_else(|| fallback_session.map(str::to_string));
                return AgentTurnResult {
                    reply,
                    agent_session_id: sid,
                    mode: "json-stream".to_string(),
                    ..fallback.clone()
                };
            }
        }
        AgentTurnResult {
            reply: trimmed.to_string(),
            mode: "text".to_string(),
            ..fallback.clone()
        }
    }

    fn catalog_argv(&self) -> Option<Vec<String>> {
        Some(vec!["agy".to_string(), "models".to_string()])
    }

    fn parse_catalog(&self, stdout: &str) -> CatalogResult {
        let mut models = Vec::new();
        for line in stdout.lines() {
            let mut ansi = false;
            let clean: String = line.chars().filter(|&c| {
                if c == '\x1b' { ansi = true; }
                if !ansi { return true; }
                if c.is_ascii_alphabetic() { ansi = false; }
                false
            }).collect();
            let row = clean.trim_matches(|c: char| c.is_whitespace() || matches!(c, '│' | '|'));
            let Some((id, rest)) = row.split_once(char::is_whitespace) else { continue };
            let label = rest.trim_start_matches(|c: char| c.is_whitespace() || matches!(c, '│' | '|'));
            if (!id.contains('-') && !row.contains('\t')) || !id.starts_with(|c: char| c.is_ascii_alphabetic())
                || ["id", "model", "fetching"].contains(&id.to_ascii_lowercase().as_str())
                || !id.chars().all(|c| c.is_ascii_alphanumeric() || "-._/".contains(c))
                || label.is_empty() || models.iter().any(|m: &CatalogModel| m.id == id) {
                continue;
            }
            models.push(CatalogModel {
                id: id.to_string(),
                label: label.to_string(),
                sub: "Antigravity".to_string(),
                thinking: Vec::new(),
            });
        }
        CatalogResult {
            models,
            thinking_embedded: true,
            source: "agy models".to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{adapter_for, test_support::spec, AgentAdapter};

    #[test]
    fn padded_list() {
        let cat = super::Agy.parse_catalog("Model ID   Name\n\x1b[32mgemini-4-low\x1b[0m   Gemini 4 (Low)\ngemini-4-low\tDuplicate\nError: Please sign in");
        assert_eq!(cat.models.len(), 1);
        assert_eq!(cat.models[0].label, "Gemini 4 (Low)");
    }

    #[test]
    fn turn_argv_has_no_effort_flag() {
        let adapter = adapter_for("agy");
        let argv = adapter.turn_argv(
            &spec(None, Some("gemini-4-neon-high"), Some("high"), "hi"),
            None,
            None,
        );
        assert!(argv.windows(2).any(|w| w == ["--model", "gemini-4-neon-high"]));
        assert!(!argv.contains(&"--effort".to_string()));
        assert!(!argv.contains(&"--print".to_string()));
        assert_eq!(argv.last().map(String::as_str), Some("--print=hi"));
        let slash_idx = argv.iter().position(|a| a == "--disable-slash-commands").unwrap();
        let print_idx = argv.iter().position(|a| a == "--print=hi").unwrap();
        assert!(slash_idx < print_idx);
        assert!(adapter.streams());
    }

    #[test]
    fn turn_argv_skips_hub_placeholder_session() {
        let adapter = adapter_for("agy");
        let argv = adapter.turn_argv(
            &spec(Some("hub-local-1"), None, None, "hello"),
            None,
            None,
        );
        assert!(!argv.contains(&"--conversation".to_string()));
        assert_eq!(argv.last().map(String::as_str), Some("--print=hello"));
    }

    #[test]
    fn parses_json_and_stream_json_turn_output() {
        let adapter = adapter_for("agy");
        let fallback = crate::commands::herdr::AgentTurnResult::default();
        let json_out = r#"{"conversation_id":"cid-1","status":"SUCCESS","response":"ok\n"}"#;
        let parsed = adapter.parse_turn_output(json_out, None, &fallback);
        assert_eq!(parsed.reply, "ok");
        assert_eq!(parsed.agent_session_id.as_deref(), Some("cid-1"));
        assert_eq!(parsed.mode, "json");

        let stream_out = "{\"event\":\"init\",\"conversation_id\":\"cid-2\"}\n{\"event\":\"result\",\"result\":{\"conversation_id\":\"cid-2\",\"status\":\"SUCCESS\",\"response\":\"done\\n\"}}\n";
        let parsed2 = adapter.parse_turn_output(stream_out, None, &fallback);
        assert_eq!(parsed2.reply, "done");
        assert_eq!(parsed2.agent_session_id.as_deref(), Some("cid-2"));
        assert_eq!(parsed2.mode, "json-stream");
    }

    #[test]
    fn turn_argv_with_config_applies_real_agy_permission_modes() {
        let adapter = adapter_for("agy");
        let req = spec(None, None, None, "hi");
        for (mode, expected) in [
            ("auto", vec!["--mode", "auto"]),
            ("accept-edits", vec!["--mode", "accept-edits"]),
            ("plan", vec!["--mode", "plan"]),
            ("sandbox", vec!["--sandbox"]),
            ("turbo", vec!["--dangerously-skip-permissions"]),
        ] {
            let cfg = crate::plugins::agents::AgentPluginConfig {
                permission_mode: mode.into(),
                ..Default::default()
            };
            let argv = adapter.turn_argv_with_config(&req, None, None, &cfg).unwrap();
            for flag in expected {
                assert!(
                    argv.iter().any(|a| a == flag),
                    "mode {mode} missing flag {flag} in {argv:?}"
                );
            }
            assert_eq!(argv.last().map(String::as_str), Some("--print=hi"));
        }
    }

    #[test]
    fn parses_tsv_catalog() {
        let stdout = "Fetching available models...\ngemini-4-neon-high\tGemini 4 Neon (High)\nclaude-opus-5-5-low\tClaude Opus 5.5 (Low)\n";
        let cat = adapter_for("agy").parse_catalog(stdout);
        assert_eq!(cat.models.len(), 2);
        assert!(cat.thinking_embedded);
        assert_eq!(cat.source, "agy models");
    }
}
