//! codex adapter: `codex exec` one-shot turns, config.toml catalog, effort via
//! `-c model_reasoning_effort`.

use super::{CatalogModel, CatalogResult, TurnSpec};
use crate::commands::herdr::AgentTurnResult;
use std::path::{Path, PathBuf};
use serde_json::{json, Value};

#[cfg(windows)]
fn find_codex_exe_under(dir: &Path, depth: u8) -> Option<PathBuf> {
    if depth == 0 || !dir.is_dir() { return None; }
    let entries = std::fs::read_dir(dir).ok()?;
    let mut subdirs = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() {
            if path.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.eq_ignore_ascii_case("codex.exe")) {
                return Some(path);
            }
        } else if path.is_dir() {
            let skip = path.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with('.'));
            if !skip { subdirs.push(path); }
        }
    }
    for sub in subdirs {
        if let Some(found) = find_codex_exe_under(&sub, depth - 1) { return Some(found); }
    }
    None
}

pub struct Codex;

fn model_flag(argv: &mut Vec<String>, model: Option<&str>) {
    // Routing ids (provider/model) are not valid codex model args.
    if let Some(m) = model.map(str::trim).filter(|s| !s.is_empty() && !s.contains('/')) {
        argv.push("-m".to_string());
        argv.push(m.to_string());
    }
}

pub fn config_path() -> Option<PathBuf> {
    let p = home()?.join("config.toml");
    p.is_file().then_some(p)
}

pub fn home() -> Option<PathBuf> {
    std::env::var_os("CODEX_HOME").filter(|v| !v.is_empty()).map(PathBuf::from)
        .or_else(|| std::env::var_os("USERPROFILE").map(|p| PathBuf::from(p).join(".codex")))
}

/// app-server model/list uses camelCase. Its local cache uses snake_case.
pub fn picker_models(rows: &[Value]) -> Vec<Value> {
    let mut seen = std::collections::HashSet::new();
    rows.iter().filter_map(|row| {
        if row["hidden"] == true || row["visibility"].as_str().is_some_and(|v| v != "list") {
            return None;
        }
        let id = row["model"].as_str().or(row["slug"].as_str()).or(row["id"].as_str())?;
        if id.trim().is_empty() || !seen.insert(id) { return None; }
        let efforts = row["supportedReasoningEfforts"].as_array()
            .or_else(|| row["supported_reasoning_levels"].as_array());
        let levels: Vec<_> = efforts.into_iter().flatten().filter_map(|val| {
            val["reasoningEffort"].as_str().or(val["effort"].as_str())
        }).collect();
        let default = row["defaultReasoningEffort"].as_str().or(row["default_reasoning_level"].as_str());
        Some(json!({"id":id,"label":id,"sub":"Codex","thinking":levels,
            "default_thinking":default,"is_default":row["isDefault"] == true}))
    }).collect()
}

pub fn parse_config_catalog(content: &str) -> CatalogResult {
    let mut models = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut in_profiles = false;
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            in_profiles = trimmed.starts_with("[profiles");
            continue;
        }
        let Some((k, v)) = trimmed.split_once('=') else {
            continue;
        };
        if k.trim() != "model" {
            continue;
        }
        let value = v.trim().trim_matches('"').trim().to_string();
        if value.is_empty() || !seen.insert(value.clone()) {
            continue;
        }
        models.push(CatalogModel {
            id: value.clone(),
            label: value,
            sub: if in_profiles {
                "codex profile".to_string()
            } else {
                "codex config".to_string()
            },
            thinking: Vec::new(),
        });
    }
    CatalogResult {
        models,
        thinking_embedded: false,
        source: "~/.codex/config.toml".to_string(),
    }
}

impl super::AgentAdapter for Codex {
    fn supports_native_fork(&self) -> bool { true }


    fn commit_context_on_turn_result(&self) -> bool { true }
    fn is_pending_history_chat(&self, chat: &crate::commands::herdr::AgentChatSession) -> bool {
        chat.id.starts_with("chat-") && chat.agent_session_id.as_deref().is_some_and(|id| id.starts_with("hub-"))
    }
    fn uses_native_project_exec(&self) -> bool { true }
    fn project_cwd_exec_flag(&self) -> Option<&'static str> { Some("--cd") }
    #[cfg(windows)]
    fn windows_native_program(&self, mut bin: PathBuf, modules: &Path) -> Result<(PathBuf, Option<PathBuf>), String> {
        let arch = if cfg!(target_arch = "aarch64") { "aarch64" } else { "x86_64" };
        let package = if arch == "aarch64" { "codex-win32-arm64" } else { "codex-win32-x64" };
        let vendor = format!("@openai/{package}/vendor/{arch}-pc-windows-msvc/codex/codex.exe");
        let vendor_bin = format!("@openai/{package}/vendor/{arch}-pc-windows-msvc/bin/codex.exe");
        let direct_vendor = format!("@openai/codex/vendor/{arch}-pc-windows-msvc/codex/codex.exe");
        let found_exe = [
            bin.with_extension("exe"),
            modules.join("@openai/codex/node_modules").join(&vendor_bin),
            modules.join("@openai/codex/node_modules").join(&vendor),
            modules.join(&vendor_bin),
            modules.join(&vendor),
            modules.join(&direct_vendor),
            modules.join(format!("@openai/{package}/bin/codex.exe")),
            modules.join("@openai/codex/bin/codex.exe"),
        ]
        .into_iter()
        .find(|p| p.is_file())
        .or_else(|| find_codex_exe_under(&modules.join("@openai"), 9));
        if let Some(exe) = found_exe {
            bin = exe;
            Ok((bin, None))
        } else {
            let js_entry = modules.join("@openai/codex/bin/codex.js");
            if js_entry.is_file() { Ok((bin, Some(js_entry))) }
            else { Err("未找到 Codex 原生程序，请安装支持 app-server 的 CLI。".into()) }
        }
    }
    fn inject_mcp_bridge_args(
        &self,
        bridge: &crate::mcp_bridge::McpBridge,
        session_id: &str,
        argv: &mut Vec<String>,
    ) -> Result<Option<crate::mcp_bridge::TempMcpConfig>, String> {
        let extra = bridge.codex_mcp_args(session_id);
        let insert_at = argv.iter().position(|a| a == "--").unwrap_or_else(|| argv.len().saturating_sub(1));
        argv.splice(insert_at..insert_at, extra);
        Ok(None)
    }

    fn configured_model(&self) -> (Option<String>, Option<String>) {
        let Some(path) = config_path() else { return (None, None) };
        let content = std::fs::read_to_string(path).unwrap_or_default();
        model_catalog::configured_default(&content)
    }
    fn model_catalog<'a>(&'a self, _state: &'a crate::models::AppState) -> Option<futures_util::future::BoxFuture<'a, Result<serde_json::Value, String>>> {
        Some(Box::pin(model_catalog::load()))
    }

    fn owns_input_prediction(&self) -> bool { true }
    fn key(&self) -> &'static str {
        "codex"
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
        if extension.is_empty() || !cfg.cli_path.trim().is_empty() || mode != "readonly" {
            return None;
        }
        crate::commands::approvals::acp::extension_launch(extension, Some("read-only".to_string()))
    }

    fn acp_registry_mode(&self, mode: &str) -> Option<Option<String>> {
        if mode == "readonly" { Some(Some("read-only".to_string())) } else { None }
    }

    fn terminal_launch(&self, model: Option<&str>) -> Vec<String> {
        let mut argv = vec!["codex".to_string()];
        model_flag(&mut argv, model);
        argv
    }

    fn turn_argv(&self, spec: &TurnSpec, _pi_entry: Option<&str>, _pi_ext: Option<&Path>) -> Vec<String> {
        let resume = spec.agent_session_id.map(str::trim)
            .filter(|id| !spec.ephemeral && !id.is_empty() && !id.starts_with("hub-"));
        let mut argv = vec!["codex".to_string(), "exec".to_string()];
        if resume.is_some() {
            argv.push("resume".into());
        }
        argv.extend(["--json".to_string(), "--skip-git-repo-check".to_string()]);
        if spec.ephemeral {
            argv.push("--ephemeral".into());
        }
        model_flag(&mut argv, spec.model);
        if let Some(t) = spec.thinking.map(str::trim).filter(|s| !s.is_empty()) {
            argv.push("-c".to_string());
            argv.push(format!("model_reasoning_effort=\"{t}\""));
        }
        argv.push("--".into());
        if let Some(id) = resume {
            argv.push(id.to_string());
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
        let extras = crate::plugins::agents::codex::exec_args(plugin_cfg);
        if !extras.is_empty() {
            if let Some(pos) = argv.iter().position(|s| s == "--") {
                argv.splice(pos..pos, extras);
            } else {
                let insert_at = argv.len().saturating_sub(1);
                argv.splice(insert_at..insert_at, extras);
            }
        }
        Ok(argv)
    }

    fn append_system_prompt(&self, argv: &mut Vec<String>, prompt: &str) {
        let flags = crate::plugins::agents::codex::developer_instructions_args(prompt);
        if flags.is_empty() {
            return;
        }
        if let Some(pos) = argv.iter().position(|s| s == "--") {
            argv.splice(pos..pos, flags);
        } else {
            let insert_at = argv.len().saturating_sub(1);
            argv.splice(insert_at..insert_at, flags);
        }
    }

    fn parse_turn_output(
        &self,
        stdout: &str,
        fallback_session: Option<&str>,
        fallback: &AgentTurnResult,
    ) -> AgentTurnResult {
        let mut result = AgentTurnResult {
            agent_session_id: fallback_session.map(str::to_string),
            mode: "json".into(),
            ..fallback.clone()
        };
        for line in stdout.lines() {
            let Ok(ev) = serde_json::from_str::<serde_json::Value>(line) else { continue };
            match ev["type"].as_str() {
                Some("thread.started") => {
                    result.agent_session_id = ev["thread_id"].as_str().map(str::to_string);
                }
                Some("item.completed") if ev["item"]["type"] == "agent_message" => {
                    result.reply = ev["item"]["text"].as_str().unwrap_or_default().to_string();
                }
                Some("turn.completed") => {
                    let usage = &ev["usage"];
                    result.turn_usage = serde_json::json!({"input": usage["input_tokens"], "cached": usage["cached_input_tokens"], "output": usage["output_tokens"]});
                }
                Some("turn.failed") => result.reply.clear(),
                _ => {}
            }
        }
        result
    }

    fn catalog_static(&self) -> Option<CatalogResult> {
        config_path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .map(|content| parse_config_catalog(&content))
    }
}

#[path = "catalog.rs"]
mod model_catalog;
