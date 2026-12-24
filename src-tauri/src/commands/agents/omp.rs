//! OMP print-mode turns and machine-readable model catalog.

use super::{CatalogModel, CatalogResult, TurnSpec};
use crate::commands::herdr::AgentTurnResult;
use std::path::Path;

pub struct Omp;

pub fn executable() -> std::path::PathBuf {
    if let Some(local) = std::env::var_os("LOCALAPPDATA")
        .map(std::path::PathBuf::from)
        .map(|p| p.join("Tern/omp/bin/omp.exe"))
        .filter(|p| p.is_file())
    {
        return local;
    }
    crate::commands::herdr::find_agent_executable("omp")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| "omp".into())
}

#[cfg(windows)]
fn resolve_bun_exe(shim_dir: Option<&Path>) -> Option<std::path::PathBuf> {
    if let Some(dir) = shim_dir {
        for candidate in [
            dir.join("bun.exe"),
            dir.join("node_modules/bun/bin/bun.exe"),
        ] {
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    if let Some(appdata) = std::env::var_os("APPDATA").map(std::path::PathBuf::from) {
        for candidate in [
            appdata.join("npm/bun.exe"),
            appdata.join("npm/node_modules/bun/bin/bun.exe"),
        ] {
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    if let Some(profile) = std::env::var_os("USERPROFILE").map(std::path::PathBuf::from) {
        let candidate = profile.join(".bun/bin/bun.exe");
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    crate::commands::herdr::find_agent_executable("bun")
        .map(std::path::PathBuf::from)
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")))
}

/// Resolve OMP's real executable + prefix args. On Windows, npm's `omp.cmd`
/// shim rejects multiline args (`batch file arguments are invalid`), so we
/// unwrap it to `bun.exe <.../@oh-my-pi/pi-coding-agent/dist/cli.js>`.
pub fn resolve_launch(configured_cli: Option<&str>) -> (std::path::PathBuf, Vec<String>) {
    let bin = configured_cli
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(std::path::PathBuf::from)
        .unwrap_or_else(executable);
    #[cfg(windows)]
    {
        let is_exe = bin
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("exe"));
        if !is_exe {
            let shim_dir = bin.parent();
            let cli_js = shim_dir
                .map(|d| d.join("node_modules/@oh-my-pi/pi-coding-agent/dist/cli.js"))
                .filter(|p| p.is_file())
                .or_else(|| {
                    std::env::var_os("APPDATA")
                        .map(std::path::PathBuf::from)
                        .map(|p| p.join("npm/node_modules/@oh-my-pi/pi-coding-agent/dist/cli.js"))
                        .filter(|p| p.is_file())
                });
            if let (Some(bun), Some(entry)) = (resolve_bun_exe(shim_dir), cli_js) {
                return (bun, vec![entry.to_string_lossy().into_owned()]);
            }
        }
    }
    (bin, Vec::new())
}

fn parse_models(stdout: &str) -> CatalogResult {
    let mut models = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let data = serde_json::from_str::<serde_json::Value>(stdout.trim()).unwrap_or_default();
    for row in data["models"].as_array().into_iter().flatten() {
        let Some(id) = row["selector"].as_str().filter(|s| !s.is_empty()) else {
            continue;
        };
        if row["kind"].as_str().unwrap_or("chat") != "chat" || !seen.insert(id) {
            continue;
        }
        let label = row["id"].as_str().unwrap_or(id);
        let provider = row["provider"].as_str().unwrap_or("");
        let sub = match row["contextWindow"].as_u64() {
            Some(n) if n >= 1000 => format!("{provider} · {}K", n / 1000),
            _ => provider.to_string(),
        };
        let thinking = row["thinking"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect();
        models.push(CatalogModel {
            id: id.to_string(),
            label: label.to_string(),
            sub,
            thinking,
        });
    }
    CatalogResult {
        models,
        thinking_embedded: false,
        source: "omp models --json".into(),
    }
}

impl super::AgentAdapter for Omp {
    fn key(&self) -> &'static str {
        "omp"
    }

    fn terminal_launch(&self, model: Option<&str>) -> Vec<String> {
        let mut argv = vec!["omp".to_string()];
        if let Some(m) = model.map(str::trim).filter(|s| !s.is_empty()) {
            argv.push("--model".to_string());
            argv.push(m.to_string());
        }
        argv
    }

    fn turn_argv(
        &self,
        spec: &TurnSpec,
        _pi_entry: Option<&str>,
        _pi_ext: Option<&Path>,
    ) -> Vec<String> {
        let mut argv = vec!["omp".into(), "-p".into(), "--mode".into(), "json".into()];
        if let Some(m) = spec.model.map(str::trim).filter(|s| !s.is_empty()) {
            argv.push("--model".to_string());
            argv.push(m.to_string());
        }
        if let Some(level) = spec.thinking.map(str::trim).filter(|s| !s.is_empty()) {
            argv.extend(["--thinking".to_string(), level.to_string()]);
        }
        if spec.ephemeral {
            argv.push("--no-session".into());
        } else {
            if let Some(sid) = spec
                .agent_session_id
                .map(str::trim)
                .filter(|s| !s.is_empty() && !s.starts_with("hub-"))
            {
                argv.push("--resume".to_string());
                argv.push(sid.to_string());
            }
        }
        argv.extend(["--".to_string(), spec.prompt.to_string()]);
        argv
    }

    fn turn_argv_with_config(
        &self,
        spec: &TurnSpec,
        pi_entry: Option<&str>,
        pi_ext: Option<&Path>,
        plugin_cfg: &crate::plugins::agents::AgentPluginConfig,
    ) -> Result<Vec<String>, String> {
        let effective_thinking =
            crate::plugins::agents::resolve_thinking(spec.thinking, plugin_cfg);
        let merged = TurnSpec {
            agent_session_id: spec.agent_session_id,
            model: spec.model,
            thinking: effective_thinking,
            ephemeral: spec.ephemeral,
            prompt: spec.prompt,
        };
        let mut argv = self.turn_argv(&merged, pi_entry, pi_ext);
        let extras = crate::plugins::agents::omp::extra_turn_args(plugin_cfg);
        if !extras.is_empty() {
            if let Some(pos) = argv.iter().position(|s| s == "--") {
                argv.splice(pos..pos, extras);
            }
        }
        Ok(argv)
    }

    fn append_system_prompt(&self, argv: &mut Vec<String>, prompt: &str) {
        let flag = ["--append-system-prompt".to_string(), prompt.to_string()];
        if let Some(pos) = argv.iter().position(|s| s == "--") {
            argv.splice(pos..pos, flag);
        } else {
            let insert_at = argv.len().saturating_sub(1);
            argv.splice(insert_at..insert_at, flag);
        }
    }

    fn streams(&self) -> bool {
        true
    }

    fn parse_turn_output(
        &self,
        stdout: &str,
        fallback_session: Option<&str>,
        fallback: &AgentTurnResult,
    ) -> AgentTurnResult {
        super::adapter_for("pi").parse_turn_output(stdout, fallback_session, fallback)
    }

    fn catalog_argv(&self) -> Option<Vec<String>> {
        Some(vec!["omp".into(), "models".into(), "--json".into()])
    }

    fn parse_catalog(&self, stdout: &str) -> CatalogResult {
        parse_models(stdout)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{adapter_for, test_support::spec};

    #[test]
    fn reads_exact_selectors_and_per_model_thinking_from_json() {
        let adapter = adapter_for("omp");
        assert_eq!(adapter.catalog_argv().unwrap(), ["omp", "models", "--json"]);
        let cat = adapter.parse_catalog(r#"{"models":[
            {"provider":"local","selector":"local/demo","id":"demo","thinking":null},
            {"provider":"magpie","selector":"magpie/route/demo","id":"route/demo","thinking":["low","high"]},
            {"selector":"magpie/route/demo"},{"selector":"local/embed","kind":"embedding"}
        ]}"#);
        assert_eq!(cat.models.len(), 2);
        assert!(cat.models[0].thinking.is_empty());
        assert_eq!(cat.models[1].id, "magpie/route/demo");
        assert_eq!(cat.models[1].thinking, ["low", "high"]);
    }

    #[test]
    fn new_and_resumed_turns_use_print_protocol() {
        let adapter = adapter_for("omp");
        assert!(adapter.streams());
        let mut request = spec(Some("hub-1"), Some("glm"), Some("high"), "--hello\n世界");
        let argv = adapter.turn_argv(&request, None, None);
        assert_eq!(
            argv,
            [
                "omp",
                "-p",
                "--mode",
                "json",
                "--model",
                "glm",
                "--thinking",
                "high",
                "--",
                "--hello\n世界"
            ]
        );
        let output = r#"{"type":"session","id":"real"}
{"type":"message_end","message":{"role":"assistant","content":[{"type":"text","text":"ok"}]}}"#;
        let result = adapter.parse_turn_output(output, None, &Default::default());
        assert_eq!(result.reply, "ok");
        request.agent_session_id = result.agent_session_id.as_deref();
        assert!(adapter
            .turn_argv(&request, None, None)
            .windows(2)
            .any(|w| w == ["--resume", "real"]));
        request.ephemeral = true;
        let argv = adapter.turn_argv(&request, None, None);
        assert!(argv.iter().any(|s| s == "--no-session"));
        assert!(!argv.iter().any(|s| s == "--resume"));
    }

    #[test]
    fn readonly_mode_and_system_prompt_injection() {
        let cfg = crate::plugins::agents::AgentPluginConfig {
            permission_mode: "readonly".into(),
            ..Default::default()
        };
        let req = spec(None, Some("glm"), None, "show dashboard");
        let prompt = crate::mcp_bridge::intelligent_ui_system_prompt(false);

        let enabled = super::super::turn_argv_for_with_options(
            "omp",
            &req,
            None,
            None,
            &cfg,
            Some(prompt),
        )
        .unwrap();
        assert!(enabled
            .windows(2)
            .any(|w| w == ["--tools", "read,grep,glob,find"]));
        assert!(enabled
            .windows(2)
            .any(|w| w == ["--append-system-prompt", prompt]));
        let sep = enabled.iter().position(|s| s == "--").unwrap();
        let sys_pos = enabled
            .iter()
            .position(|s| s == "--append-system-prompt")
            .unwrap();
        assert!(sys_pos < sep);
        assert_eq!(enabled.last().map(String::as_str), Some("show dashboard"));

        let disabled = super::super::turn_argv_for_with_options(
            "omp",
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
