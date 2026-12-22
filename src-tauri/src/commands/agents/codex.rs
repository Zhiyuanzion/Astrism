//! codex adapter: `codex exec` one-shot turns, config.toml catalog, effort via
//! `-c model_reasoning_effort`.

use super::{CatalogModel, CatalogResult, TurnSpec};
use crate::commands::herdr::AgentTurnResult;
use std::path::{Path, PathBuf};
use serde_json::{json, Value};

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
    fn key(&self) -> &'static str {
        "codex"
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

#[cfg(test)]
mod tests {
    use super::super::{adapter_for, test_support::spec};
    use super::*;

    #[test]
    fn turn_argv_carries_effort_and_skips_routing_model() {
        let adapter = adapter_for("codex");
        let argv = adapter.turn_argv(
            &spec(Some("s"), Some("gpt-6.2-astra"), Some("high"), "hi"),
            None,
            None,
        );
        assert!(argv.windows(2).any(|w| w == ["-m", "gpt-6.2-astra"]));
        assert!(argv.windows(2).any(|w| w == ["-c", "model_reasoning_effort=\"high\""]));
        // routing ids stay off the CLI flags
        let argv2 = adapter.turn_argv(&spec(None, Some("magpie/gpt"), None, "hi"), None, None);
        assert!(!argv2.contains(&"-m".to_string()));
    }

    #[test]
    fn new_chat_never_resumes_an_unrelated_thread() {
        let adapter = adapter_for("codex");
        let argv = adapter.turn_argv(&spec(Some("hub-1"), None, None, "hi"), None, None);
        assert_eq!(argv, ["codex", "exec", "--json", "--skip-git-repo-check", "--", "hi"]);
        let events = r#"{"type":"thread.started","thread_id":"thread-123"}
{"type":"item.completed","item":{"type":"agent_message","text":"answer"}}
{"type":"item.completed","item":{"type":"command_execution","text":"internal"}}"#;
        let result = adapter.parse_turn_output(events, None, &Default::default());
        assert_eq!(result.reply, "answer");
        let argv = adapter.turn_argv(&spec(result.agent_session_id.as_deref(), None, None, "follow up"), None, None);
        assert_eq!(argv, ["codex", "exec", "resume", "--json", "--skip-git-repo-check", "--", "thread-123", "follow up"]);
    }

    #[test]
    fn picker_preserves_native_efforts_and_skips_hidden_rows() {
        let models = picker_models(&[
            json!({"slug":"a","visibility":"list","default_reasoning_level":"medium",
                "supported_reasoning_levels":[{"effort":"max"},{"effort":"ultra"},{"effort":"persistent"}]}),
            json!({"id":"alias","model":"b","supportedReasoningEfforts":[{"reasoningEffort":"high"}]}),
            json!({"slug":"internal","visibility":"hide"}),json!({"model":"hidden","hidden":true}),
            json!({"model":"b"})
        ]);
        assert_eq!(models.len(), 2);
        assert_eq!(models[0]["thinking"],json!(["max","ultra","persistent"]));
        assert_eq!(models[1]["thinking"],json!(["high"]));
        assert_eq!(models[1]["id"],"b");
    }

    #[test]
    fn parses_config_catalog_with_profiles() {
        let cat = parse_config_catalog("model = \"gpt-6.2-astra\"\n[profiles.fast]\nmodel = \"gpt-6.1-sol\"\n");
        assert_eq!(cat.models.len(), 2);
        assert_eq!(cat.models[0].sub, "codex config");
        assert_eq!(cat.models[1].sub, "codex profile");
        assert_eq!(cat.source, "~/.codex/config.toml");
    }

    #[test]
    fn injects_developer_instructions_only_when_requested() {
        let cfg = crate::plugins::agents::AgentPluginConfig::default();
        let req = spec(None, None, None, "compare");
        let prompt = crate::mcp_bridge::intelligent_ui_system_prompt(true);

        let enabled = super::super::turn_argv_for_with_options(
            "codex",
            &req,
            None,
            None,
            &cfg,
            Some(prompt),
        )
        .unwrap();
        let dev_idx = enabled
            .windows(2)
            .position(|w| w[0] == "-c" && w[1].starts_with("developer_instructions=\""))
            .expect("expected developer_instructions override");
        let val = &enabled[dev_idx + 1];
        assert!(val.ends_with('"'));
        assert!(val.contains("hub_ui_render"));
        assert!(val.contains("\\n"));
        assert!(!val.contains('\n'));
        assert!(dev_idx < enabled.iter().position(|s| s == "--").unwrap());

        let disabled = super::super::turn_argv_for_with_options(
            "codex",
            &req,
            None,
            None,
            &cfg,
            None,
        )
        .unwrap();
        assert!(!disabled
            .iter()
            .any(|s| s.starts_with("developer_instructions=")));
    }
}
