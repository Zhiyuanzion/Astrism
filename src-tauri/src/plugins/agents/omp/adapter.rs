//! OMP print-mode turns and machine-readable model catalog.

use super::{CatalogModel, CatalogResult, TurnSpec};
use crate::commands::herdr::AgentTurnResult;
use std::path::Path;

#[path = "catalog.rs"]
mod model_catalog;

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
    fn escapes_positional_at_prompt(&self) -> bool { true }
    fn uses_rpc_streaming(&self) -> bool { true }
    fn rpc_strip_double_dash(&self) -> bool { true }
    fn groups_external_usage_by_session(&self) -> bool { true }
    fn refills_missing_usage_parts(&self) -> bool { true }


    fn resolve_launch_argv0(&self, configured_cli: Option<&str>, _argv0: &str) -> (std::path::PathBuf, Vec<String>) {
        resolve_launch(configured_cli)
    }

    fn configured_model(&self) -> (Option<String>, Option<String>) {
        model_catalog::configured_model()
    }
    fn model_catalog<'a>(&'a self, state: &'a crate::models::AppState) -> Option<futures_util::future::BoxFuture<'a, Result<serde_json::Value, String>>> {
        Some(Box::pin(model_catalog::load(state)))
    }

    fn key(&self) -> &'static str {
        "omp"
    }

    fn native_acp(&self) -> Option<&'static crate::commands::approvals::acp::NativeAcp> {
        Some(&crate::commands::approvals::acp::OMP_PROFILE)
    }

    fn terminal_launch_with_config(
        &self,
        model: Option<&str>,
        plugin_cfg: &crate::plugins::agents::AgentPluginConfig,
    ) -> Result<Vec<String>, String> {
        let override_path = Some(plugin_cfg.cli_path.trim()).filter(|s| !s.is_empty());
        let (program, mut args) = resolve_launch(override_path);
        let program = if program.is_absolute() {
            program
        } else if override_path.is_some() {
            return Err("OMP CLI 路径必须是绝对路径".into());
        } else {
            crate::commands::herdr::find_agent_executable("omp")
                .map(std::path::PathBuf::from)
                .ok_or_else(|| "未找到 omp 可执行文件".to_string())?
        };
        if !program.is_file() {
            return Err("未找到 omp 可执行文件".into());
        }
        let mut argv = vec![program.to_string_lossy().into_owned()];
        argv.append(&mut args);
        if let Some(m) = model.map(str::trim).filter(|s| !s.is_empty()) {
            argv.push("--model".to_string());
            argv.push(m.to_string());
        }
        Ok(argv)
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
