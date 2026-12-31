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

fn resolve_agy_effort_arg(raw: &str) -> Option<&'static str> {
    let trimmed = raw.trim();
    let normalize = |v: &str| match v.trim().to_ascii_lowercase().as_str() {
        "none" | "off" => Some("none"),
        "low" => Some("low"),
        "medium" => Some("medium"),
        "high" => Some("high"),
        "xhigh" => Some("xhigh"),
        "max" => Some("max"),
        _ => None,
    };
    if let Some(direct) = normalize(trimmed) {
        return Some(direct);
    }
    // Dual Orchestrator spec: "plan=<model>:<effort>;exec=<model>:<effort>"
    for part in trimmed.split(';') {
        if let Some(rest) = part.trim().strip_prefix("plan=") {
            if let Some((_, effort)) = rest.rsplit_once(':') {
                if let Some(level) = normalize(effort) {
                    return Some(level);
                }
            }
        }
    }
    None
}

#[path = "catalog.rs"]
mod model_catalog;

pub struct Agy;

impl super::AgentAdapter for Agy {
    fn keeps_image_path_in_receipt(&self) -> bool { true }
    fn custom_streaming_loop(&self) -> bool { true }

    fn configured_model(&self) -> (Option<String>, Option<String>) {
        model_catalog::configured_model()
    }
    fn model_catalog<'a>(&'a self, state: &'a crate::models::AppState) -> Option<futures_util::future::BoxFuture<'a, Result<serde_json::Value, String>>> {
        Some(Box::pin(model_catalog::load(state)))
    }

    fn boost_strategy(&self) -> Option<(&'static str, &'static str)> {
        Some(("agy-side-query", "Boost · 原生旁聊（可用时）"))
    }
    fn boost_sample<'a>(&self, sample: super::PredictionSample<'a>) -> Option<futures_util::future::BoxFuture<'a, Result<String, String>>> {
        Some(Box::pin(run_agy_btw_sample(sample.session, sample.prompt, sample.model, sample.timeout_secs, sample.cancel_rx)))
    }
    fn key(&self) -> &'static str {
        "agy"
    }

    fn native_acp(&self) -> Option<&'static crate::commands::approvals::acp::NativeAcp> {
        Some(&crate::commands::approvals::acp::AGY_PROFILE)
    }

    fn acp_registry_mode(&self, mode: &str) -> Option<Option<String>> {
        match mode {
            "plan" | "readonly" => Some(Some("plan".to_string())),
            "auto" | "standard" => Some(Some("auto".to_string())),
            "accept-edits" => Some(Some("accept-edits".to_string())),
            _ => None,
        }
    }

    fn terminal_launch_with_config(
        &self,
        model: Option<&str>,
        plugin_cfg: &crate::plugins::agents::AgentPluginConfig,
    ) -> Result<Vec<String>, String> {
        let override_path = Some(plugin_cfg.cli_path.trim()).filter(|s| !s.is_empty());
        let program = override_path
            .map(std::path::PathBuf::from)
            .unwrap_or_else(resolve_agy_binary);
        let program = if program.is_absolute() {
            program
        } else if override_path.is_some() {
            return Err("Antigravity CLI 路径必须是绝对路径".into());
        } else {
            crate::commands::herdr::find_agent_executable("agy")
                .map(std::path::PathBuf::from)
                .ok_or_else(|| "未找到 agy 可执行文件".to_string())?
        };
        if !program.is_file() {
            return Err("未找到 agy 可执行文件".into());
        }
        let mut argv = vec![program.to_string_lossy().into_owned()];
        if let Some(m) = model.map(str::trim).filter(|s| !s.is_empty()) {
            argv.push("--model".to_string());
            argv.push(m.to_string());
        }
        Ok(argv)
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
        if let Some(effort) = spec.thinking.and_then(resolve_agy_effort_arg) {
            argv.push("--effort".to_string());
            argv.push(effort.to_string());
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
                    turn_usage: serde_json::json!({"output": val["usage"]["output_tokens"]}),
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
                    turn_usage: serde_json::json!({"output": res["usage"]["output_tokens"]}),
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

async fn run_agy_btw_sample(
    session: &crate::commands::herdr::AgentChatSession,
    prompt: &str,
    main_model: Option<&str>,
    timeout_secs: u64,
    mut cancel_rx: tokio::sync::watch::Receiver<bool>,
) -> Result<String, String> {
    use crate::commands::agents::{agy::Agy, AgentAdapter};
    let bin = crate::commands::agents::agy::resolve_agy_binary();
    let mut cmd = tokio::process::Command::new(&bin);
    #[cfg(windows)]
    cmd.creation_flags(0x08000000);
    cmd.arg("--output-format").arg("stream-json");
    if let Some(sid) = session
        .agent_session_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.starts_with("hub-"))
    {
        cmd.arg("--conversation").arg(sid);
    }
    if let Some(m) = main_model.map(str::trim).filter(|s| !s.is_empty()) {
        cmd.arg("--model").arg(m);
    }
    cmd.arg(format!("--print=/btw {prompt}"));
    if !session.cwd.trim().is_empty() {
        cmd.current_dir(session.cwd.trim());
    }
    cmd.stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);

    let child = cmd
        .spawn()
        .map_err(|e| format!("启动 agy /btw 预测失败: {e}"))?;

    let output = tokio::select! {
        _ = cancel_rx.changed() => {
            return Err("cancelled".into());
        }
        res = tokio::time::timeout(
            std::time::Duration::from_secs(timeout_secs),
            child.wait_with_output(),
        ) => {
            match res {
                Ok(Ok(out)) => out,
                Ok(Err(e)) => return Err(format!("agy /btw 执行失败: {e}")),
                Err(_) => return Err("agy /btw 预测超时".into()),
            }
        }
    };
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let fallback = crate::commands::herdr::AgentTurnResult::default();
    let parsed = Agy.parse_turn_output(&stdout, session.agent_session_id.as_deref(), &fallback);
    if !parsed.reply.trim().is_empty() {
        Ok(parsed.reply)
    } else if !stdout.trim().is_empty() {
        Ok(stdout)
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        Err(format!("agy /btw 返回为空: {}", stderr.trim()))
    }
}
