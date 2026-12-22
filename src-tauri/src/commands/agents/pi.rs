//! pi adapter: JSON event stream turns, node entry resolution, rich catalog.

use super::{CatalogModel, CatalogResult, TurnSpec};
use crate::commands::herdr::AgentTurnResult;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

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

fn block_text(block: &Value) -> String {
    match block {
        Value::String(s) => s.clone(),
        Value::Array(parts) => parts
            .iter()
            .filter_map(|p| {
                if p["type"].as_str() == Some("text") {
                    p["text"].as_str().map(str::to_string)
                } else {
                    None
                }
            })
            .collect::<Vec<_>>()
            .join(""),
        Value::Object(_) => block["text"].as_str().map(str::to_string).unwrap_or_default(),
        _ => String::new(),
    }
}

pub fn text_from_blocks(blocks: &Value) -> String {
    blocks
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter(|b| b["type"].as_str() == Some("text"))
                .map(|b| {
                    let t = b["text"].as_str().unwrap_or_default();
                    if t.is_empty() {
                        String::new()
                    } else {
                        format!("{t}\n")
                    }
                })
                .collect::<String>()
                .trim()
                .to_string()
        })
        .unwrap_or_default()
}

/// Parse `pi -p --mode json` stdout: one JSON event per line.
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
                result.agent_session_id = ev["id"].as_str().map(str::to_string);
            }
            Some("message_end") => {
                let msg = &ev["message"];
                if msg["role"].as_str() != Some("assistant") {
                    continue;
                }
                let mut text = String::new();
                if let Some(blocks) = msg["content"].as_array() {
                    for block in blocks {
                        match block["type"].as_str() {
                            Some("text") => {
                                if !text.is_empty() {
                                    text.push('\n');
                                }
                                text.push_str(&block_text(block));
                            }
                            Some(t) if t.contains("tool") => {
                                result.tools.push(json!({
                                    "name": block["name"].as_str().or(block["toolName"].as_str()).unwrap_or("tool"),
                                    "input": block.get("arguments").or(block.get("input")).cloned().unwrap_or(Value::Null),
                                    "output": Value::Null,
                                    "is_error": false,
                                }));
                            }
                            _ => {}
                        }
                    }
                }
                if !text.trim().is_empty() {
                    result.reply = text;
                }
                if !msg["model"].is_null() {
                    result.actual_model = msg["model"].as_str().map(str::to_string);
                }
                result.actual_thinking = msg["thinkingLevel"].as_str().map(str::to_string);
                result.cost_usd = msg["usage"]["cost"]["total"].as_f64();
                result.thinking_text = msg["content"]
                    .as_array()
                    .map(|blocks| {
                        blocks
                            .iter()
                            .filter(|b| b["type"].as_str() == Some("thinking"))
                            .map(|b| b["text"].as_str().unwrap_or_default())
                            .collect::<Vec<_>>()
                            .join("\n")
                    })
                    .unwrap_or_default();
            }
            Some("turn_end") => {
                if let Some(results) = ev["toolResults"].as_array() {
                    for tr in results {
                        result.tools.push(json!({
                            "name": tr["toolName"].as_str().or(tr["toolCallName"].as_str()).unwrap_or("tool"),
                            "input": Value::Null,
                            "output": block_text(&tr["content"]),
                            "is_error": tr["isError"].as_bool().unwrap_or(false),
                        }));
                    }
                }
            }
            _ => {}
        }
    }
    result
}

impl super::AgentAdapter for Pi {
    fn key(&self) -> &'static str {
        "pi"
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
        let extras = crate::plugins::agents::pi::extra_turn_args(plugin_cfg);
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

    fn streams(&self) -> bool {
        true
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

#[cfg(test)]
mod tests {
    use super::super::{adapter_for, test_support::spec};
    use super::*;

    #[test]
    fn turn_argv_uses_node_entry_session_and_flags() {
        let adapter = adapter_for("pi");
        let argv = adapter.turn_argv(
            &spec(Some("hub-1"), Some("magpie/workbuddy/minimax-m3.1-flash"), Some("low"), "你好"),
            Some("C:/x/cli.js"),
            Some(Path::new("C:/ext.ts")),
        );
        assert_eq!(
            argv[..7],
            ["node", "C:/x/cli.js", "-p", "--mode", "json", "--session-id", "hub-1"]
        );
        assert!(argv.windows(2).any(|w| w[0] == "--model" && w[1] == "magpie/workbuddy/minimax-m3.1-flash"));
        assert!(argv.windows(2).any(|w| w[0] == "--thinking" && w[1] == "low"));
        assert!(argv.windows(2).any(|w| w[0] == "-e" && w[1] == "C:/ext.ts"));
        assert_eq!(argv.last().unwrap(), "你好");
        assert!(adapter.streams());
    }

    #[test]
    fn ephemeral_turn_skips_session_id() {
        let adapter = adapter_for("pi");
        let s = TurnSpec {
            agent_session_id: Some("hub-1"),
            model: None,
            thinking: None,
            ephemeral: true,
            prompt: "hi",
        };
        let argv = adapter.turn_argv(&s, None, None);
        assert!(argv.contains(&"--no-session".to_string()));
        assert!(!argv.contains(&"--session-id".to_string()));
    }

    #[test]
    fn picker_respects_disabled_levels_and_saved_defaults() {
        let models = picker_models(Default::default(), &json!({"providers":{"p":{"models":[
            {"id":"a","reasoning":true,"thinkingLevelMap":{"off":"none","low":null,"high":"high","max":"max"}},
            {"id":"b","reasoning":false,"thinkingLevelMap":{"medium":"medium"}}
        ]}}}), &json!({"modelThinkingLevels":{"p/a":"max"}}));
        assert_eq!(models[0]["thinking"],json!(["off","high","max"]));
        assert_eq!(models[0]["default_thinking"],"max");
        assert_eq!(models[1]["thinking"],json!([]));
    }

    #[test]
    fn parses_json_stream_with_thinking() {
        let stdout = concat!(
            r#"{"type":"session","id":"s-9"}"#, "\n",
            r#"{"type":"message_end","message":{"role":"assistant","model":"workbuddy/minimax-m3.1-flash","thinkingLevel":"low","usage":{"cost":{"total":0.003}},"content":[{"type":"thinking","text":"想一下"},{"type":"text","text":"好的"}]}}"#, "\n",
        );
        let res = parse_json_output(stdout);
        assert_eq!(res.agent_session_id.as_deref(), Some("s-9"));
        assert_eq!(res.actual_model.as_deref(), Some("workbuddy/minimax-m3.1-flash"));
        assert_eq!(res.actual_thinking.as_deref(), Some("low"));
        assert_eq!(res.cost_usd, Some(0.003));
        assert_eq!(res.reply, "好的");
        assert_eq!(res.thinking_text, "想一下");
    }

    #[test]
    fn parses_catalog_table() {
        let stdout = "provider  model  context  max-out  thinking  images\nmagpie  workbuddy/minimax-m3.1-flash  1M  524.3K  yes  yes\nmagpie  glm/no-think  1M  64K  no  no\n";
        let cat = adapter_for("pi").parse_catalog(stdout);
        assert_eq!(cat.models.len(), 2);
        assert_eq!(cat.models[0].id, "magpie/workbuddy/minimax-m3.1-flash");
        assert!(cat.models[0].thinking.is_empty());
        assert!(cat.models[1].thinking.is_empty());
        assert_eq!(cat.source, "pi --list-models");
    }

    #[test]
    fn appends_system_prompt_only_when_requested() {
        let cfg = crate::plugins::agents::AgentPluginConfig::default();
        let req = spec(Some("hub-1"), None, None, "render metrics");
        let prompt = crate::mcp_bridge::intelligent_ui_system_prompt(true);

        let enabled = super::super::turn_argv_for_with_options(
            "pi",
            &req,
            Some("C:/x/cli.js"),
            Some(Path::new("C:/ext.ts")),
            &cfg,
            Some(prompt),
        )
        .unwrap();
        assert!(enabled
            .windows(2)
            .any(|w| w == ["--append-system-prompt", prompt]));
        assert_eq!(enabled.last().map(String::as_str), Some("render metrics"));

        let disabled = super::super::turn_argv_for_with_options(
            "pi",
            &req,
            Some("C:/x/cli.js"),
            Some(Path::new("C:/ext.ts")),
            &cfg,
            None,
        )
        .unwrap();
        assert!(!disabled.iter().any(|s| s == "--append-system-prompt"));
    }
}
