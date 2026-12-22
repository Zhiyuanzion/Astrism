//! agy adapter: `--print` one-shot turns; model ids embed the reasoning level
//! (`gemini-4-neon-high`), so there is no separate thinking control.

use super::{CatalogModel, CatalogResult, TurnSpec};
use crate::commands::herdr::AgentTurnResult;
use std::path::Path;

pub(crate) fn resolve_agy_binary() -> std::path::PathBuf {
    #[cfg(target_os = "windows")]
    {
        if let Ok(local_app) = std::env::var("LOCALAPPDATA") {
            let candidate = std::path::PathBuf::from(local_app)
                .join("agy")
                .join("bin")
                .join("agy.EXE");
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
        ];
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
        _fallback_session: Option<&str>,
        fallback: &AgentTurnResult,
    ) -> AgentTurnResult {
        AgentTurnResult {
            reply: stdout.trim().to_string(),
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
        assert!(!adapter.streams());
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
