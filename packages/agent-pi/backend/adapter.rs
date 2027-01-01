//! pi adapter: JSON event stream turns, node entry resolution, rich catalog.

use serde_json::{json, Value};
use astrism_adapter_runtime::*;
use std::path::{Path, PathBuf};

#[path = "catalog.rs"]
pub(crate) mod model_catalog;

pub struct Pi;

pub const THINKING_LEVELS: [&str; 7] = ["off", "minimal", "low", "medium", "high", "xhigh", "max"];

/// A null mapping explicitly disables a level. For example, off -> "none"
/// is a valid mapping and must stay selectable as "off" in Pi.
pub fn picker_models(mut catalog: CatalogResult, config: &Value, settings: &Value) -> Vec<Value> {
    let mut indices: std::collections::HashMap<_,_> = catalog.models.iter().enumerate()
        .map(|(index,m)| (m.id.clone(), index)).collect();
    for (provider, group) in config["providers"].as_object().into_iter().flatten() {
        for model in group["models"].as_array().into_iter().flatten() {
            let Some(name) = model["id"].as_str().filter(|v| !v.is_empty()) else { continue };
            let id = format!("{provider}/{name}");
            let index = *indices.entry(id.clone()).or_insert_with(|| {
                catalog.models.push(CatalogModel {
                    id, label:name.into(), sub:provider.clone(), thinking:Vec::new()
                });
                catalog.models.len() - 1
            });
            let entry = &mut catalog.models[index];
            if model["reasoning"] == false {
                entry.thinking.clear();
            } else if let Some(map) = model["thinkingLevelMap"].as_object() {
                entry.thinking = THINKING_LEVELS.iter().filter(|level| {
                    map.get(**level).is_some_and(|value| value.is_string())
                }).map(|v| v.to_string()).collect();
            }
        }
    }
    catalog.models.iter().map(|model| {
        let mut data = model.to_json();
        let level = settings["modelThinkingLevels"][&model.id].as_str()
            .or(settings["defaultThinkingLevel"].as_str());
        if let Some(level) = level.filter(|level| model.thinking.iter().any(|s| s == level)) {
            data["default_thinking"] = json!(level);
        }
        data
    }).collect()
}

/// Resolve pi's node entry (`%APPDATA%\npm\node_modules\...cli.js`). The npm
/// `pi` shim is a .cmd file, which machine.exec's raw spawn cannot execute.
pub fn cli_entry() -> Option<PathBuf> {
    let appdata = std::env::var("APPDATA").ok()?;
    let candidate = PathBuf::from(appdata)
        .join("npm")
        .join("node_modules")
        .join("@earendil-works")
        .join("pi-coding-agent")
        .join("dist")
        .join("bundle")
        .join("cli.js");
    candidate.is_file().then_some(candidate)
}

use astrism_adapter_runtime::rpc::parse_json_output;

impl AgentAdapter for Pi {
    fn streaming_entry_script(&self, configured_cli: Option<&str>) -> Result<Option<String>, String> {
        if let Some(cli) = configured_cli { return Ok(Some(cli.to_string())); }
        cli_entry().map(|p| Some(p.to_string_lossy().into_owned())).ok_or_else(|| "未找到 pi（node 入口缺失）".to_string())
    }
    fn configured_model(&self) -> (Option<String>, Option<String>) {
        model_catalog::configured_model()
    }
    fn key(&self) -> &'static str {
        "pi"
    }

    fn acp_extension_launch(
        &self,
        cfg: &astrism_adapter_runtime::AgentPluginConfig,
        mode: &str,
    ) -> Option<astrism_adapter_runtime::Launch> {
        if !matches!(mode, "inherit" | "standard") {
            return None;
        }
        let extension = cfg.acp_adapter_path.trim();
        if extension.is_empty() || !cfg.cli_path.trim().is_empty() {
            return None;
        }
        astrism_adapter_runtime::extension_launch(extension, None)
    }

    fn acp_registry_mode(&self, mode: &str) -> Option<Option<String>> {
        if mode == "standard" { Some(None) } else { None }
    }

    fn terminal_launch(&self, model: Option<&str>) -> Vec<String> {
        let mut argv = vec!["pi".to_string()];
        if let Some(m) = model.map(str::trim).filter(|s| !s.is_empty()) {
            argv.push("--model".to_string());
            argv.push(m.to_string());
        }
        argv
    }

    fn turn_argv(&self, spec: &TurnSpec, pi_entry: Option<&str>, pi_ext: Option<&Path>) -> Vec<String> {
        let mut argv = match pi_entry {
            Some(entry) => vec!["node".to_string(), entry.to_string()],
            None => vec!["pi".to_string()],
        };
        argv.push("-p".to_string());
        argv.push("--mode".to_string());
        argv.push("json".to_string());
        if spec.ephemeral {
            argv.push("--no-session".to_string());
        } else if let Some(sid) = spec.agent_session_id {
            argv.push("--session-id".to_string());
            argv.push(sid.to_string());
        }
        if let Some(m) = spec.model.map(str::trim).filter(|s| !s.is_empty()) {
            argv.push("--model".to_string());
            argv.push(m.to_string());
        }
        if let Some(t) = spec.thinking.map(str::trim).filter(|s| !s.is_empty()) {
            argv.push("--thinking".to_string());
            argv.push(t.to_string());
        }
        if let Some(ext) = pi_ext {
            argv.push("-e".to_string());
            argv.push(ext.to_string_lossy().into_owned());
        }
        argv.push(spec.prompt.to_string());
        argv
    }

    fn turn_argv_with_config(
        &self,
        spec: &TurnSpec,
        pi_entry: Option<&str>,
        pi_ext: Option<&Path>,
        plugin_cfg: &astrism_adapter_runtime::AgentPluginConfig,
    ) -> Result<Vec<String>, String> {
        let effective_thinking =
            astrism_adapter_runtime::resolve_thinking(spec.thinking, plugin_cfg);
        let merged = TurnSpec {
            agent_session_id: spec.agent_session_id,
            model: spec.model,
            thinking: effective_thinking,
            ephemeral: spec.ephemeral,
            prompt: spec.prompt,
        };
        let mut argv = self.turn_argv(&merged, pi_entry, pi_ext);
        let extras = crate::flags::extra_turn_args(plugin_cfg);
        if !extras.is_empty() {
            let insert_at = argv.len().saturating_sub(1);
            argv.splice(insert_at..insert_at, extras);
        }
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
        let mut result = parse_json_output(stdout);
        if result.agent_session_id.is_none() {
            result.agent_session_id = fallback_session.map(str::to_string);
        }
        if result.reply.trim().is_empty() {
            result.reply = fallback.reply.clone();
        }
        result
    }

    fn catalog_argv(&self) -> Option<Vec<String>> {
        let mut argv = match cli_entry() {
            Some(entry) => vec!["node".to_string(), entry.to_string_lossy().into_owned()],
            None => vec!["pi".to_string()],
        };
        argv.push("--list-models".to_string());
        Some(argv)
    }

    fn parse_catalog(&self, stdout: &str) -> CatalogResult {
        let mut models = Vec::new();
        for line in stdout.lines() {
            let columns: Vec<_> = line.split_whitespace().collect();
            let [provider, model, ctx, _max_out, thinking, images, ..] = columns.as_slice() else {
                continue;
            };
            if *provider == "provider" || !matches!(*images, "yes" | "no" | "-") {
                continue;
            }
            // A boolean "yes" does not specify which efforts are supported.
            // The per-model map, when present, is applied in picker_models.
            let levels = thinking.split(',').filter(|v| THINKING_LEVELS.contains(v))
                .map(str::to_owned).collect();
            models.push(CatalogModel {
                id: format!("{provider}/{model}"),
                label: model.to_string(),
                sub: format!("{provider} · {ctx}"),
                thinking: levels,
            });
        }
        CatalogResult {
            models,
            thinking_embedded: false,
            source: "pi --list-models".to_string(),
        }
    }

    fn slash_doc_candidates(&self, pi_entry: Option<&str>) -> Vec<PathBuf> {
        let Some(entry) = pi_entry else {
            return Vec::new();
        };
        let bundle_dir = match Path::new(&entry).parent() {
            Some(d) => d.to_path_buf(),
            None => return Vec::new(),
        };
        let mut out = vec![bundle_dir.join("slash-commands.md")];
        if let Some(pkg) = bundle_dir.parent().and_then(|d| d.parent()) {
            out.push(pkg.join("docs").join("slash-commands.md"));
        }
        out
    }
}
