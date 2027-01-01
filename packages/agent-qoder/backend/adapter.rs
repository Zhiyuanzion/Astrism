use astrism_adapter_runtime::*;
use serde_json::Value;
use std::path::{Path, PathBuf};

pub struct Qoder;

pub fn is_acp_mode(mode: &str) -> bool {
    matches!(mode, "default" | "acceptEdits" | "auto" | "dontAsk" | "yolo")
}

fn valid_exe(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    if cfg!(windows) {
        path.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe"))
    } else {
        true
    }
}

pub fn resolve_qoder_cli(configured: &str) -> Option<PathBuf> {
    let configured = configured.trim();
    if !configured.is_empty() {
        let p = PathBuf::from(configured);
        return valid_exe(&p).then(|| p);
    }
    if let Ok(env_path) = std::env::var("QODERCN_PATH") {
        if !env_path.trim().is_empty() {
            let p = PathBuf::from(env_path.trim());
            if valid_exe(&p) {
                return Some(p);
            }
        }
    }
    for name in ["qoderclicn", "qodercn"] {
        if let Some(found) = find_agent_executable(name) {
            let p = PathBuf::from(found);
            if valid_exe(&p) {
                return Some(p);
            }
        }
    }
    let home = home_dir_path();
    let fallback = home.join(".qoder-cn").join("bin").join("qoderclicn").join(if cfg!(windows) { "qoderclicn.exe" } else { "qoderclicn" });
    valid_exe(&fallback).then(|| fallback)
}

fn fallback_cli_flags(cfg: &AgentPluginConfig, thinking: Option<&str>) -> Result<Vec<String>, String> {
    let mut args = Vec::new();
    let mode = resolve_permission_mode(None, cfg);
    match mode {
        "inherit" | "standard" | "" => {}
        "default" => args.extend(["--permission-mode".into(), "default".into()]),
        "acceptEdits" => args.extend(["--permission-mode".into(), "accept_edits".into()]),
        "dontAsk" => args.extend(["--permission-mode".into(), "dont_ask".into()]),
        "auto" => args.extend(["--permission-mode".into(), "auto".into()]),
        "yolo" => args.extend(["--permission-mode".into(), "bypass_permissions".into()]),
        other => return Err(format!("Qoder CN 不支持权限模式 {other}")),
    }
    if let Some(level) = resolve_thinking(thinking, cfg) {
        if !matches!(level, "xhigh" | "high" | "low" | "none") {
            return Err(format!("Qoder CN 思考等级无效：{level}"));
        }
        args.push("--reasoning-effort".into());
        args.push(level.to_string());
    }
    for (raw, flag) in [(&cfg.allowed_tools, "--allowed-tools"), (&cfg.disallowed_tools, "--disallowed-tools")] {
        let list = csv_tools(raw)?;
        if !list.is_empty() {
            args.push(flag.into());
            args.push(list.join(","));
        }
    }
    args.extend(split_extra_args(&cfg.extra_args)?);
    Ok(args)
}

impl AgentAdapter for Qoder {
    fn key(&self) -> &'static str {
        "qoder"
    }

    fn acp_extension_launch(&self, cfg: &AgentPluginConfig, mode: &str) -> Option<Launch> {
        let exe = resolve_qoder_cli(&cfg.cli_path)?;
        let mode = match mode.trim() {
            "" | "inherit" | "standard" => None,
            m if is_acp_mode(m) => Some(m.to_string()),
            _ => return None,
        };
        Some(Launch {
            argv: vec![exe.to_string_lossy().into_owned(), "--acp".to_string()],
            mode,
        })
    }

    fn acp_registry_mode(&self, mode: &str) -> Option<Option<String>> {
        match mode.trim() {
            "" | "inherit" | "standard" => Some(None),
            m if is_acp_mode(m) => Some(Some(m.to_string())),
            _ => None,
        }
    }

    fn terminal_launch(&self, model: Option<&str>) -> Vec<String> {
        let mut argv = vec![resolve_qoder_cli("").map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|| "qoderclicn".to_string())];
        if let Some(m) = model.map(str::trim).filter(|s| !s.is_empty()) {
            argv.push("--model".into());
            argv.push(m.to_string());
        }
        argv
    }

    fn terminal_launch_with_config(&self, model: Option<&str>, cfg: &AgentPluginConfig) -> Result<Vec<String>, String> {
        let exe = resolve_qoder_cli(&cfg.cli_path).ok_or("未找到 qoderclicn.exe，请在插件设置中配置 cli_path")?;
        let mut argv = vec![exe.to_string_lossy().into_owned()];
        if let Some(m) = model.map(str::trim).filter(|s| !s.is_empty()) {
            argv.push("--model".into());
            argv.push(m.to_string());
        }
        Ok(argv)
    }

    fn turn_argv(&self, spec: &TurnSpec, entry: Option<&str>, extension: Option<&Path>) -> Vec<String> {
        self.turn_argv_with_config(spec, entry, extension, &AgentPluginConfig::default()).unwrap_or_default()
    }

    fn turn_argv_with_config(
        &self,
        spec: &TurnSpec,
        _entry: Option<&str>,
        _extension: Option<&Path>,
        plugin_cfg: &AgentPluginConfig,
    ) -> Result<Vec<String>, String> {
        let exe = resolve_qoder_cli(&plugin_cfg.cli_path).ok_or("未找到 qoderclicn.exe，请在插件设置中配置 cli_path")?;
        let mut argv = vec![exe.to_string_lossy().into_owned(), "-p".into(), "--output-format".into(), "json".into()];
        if spec.ephemeral {
            argv.push("--no-session-persistence".into());
        } else if let Some(sid) = spec.agent_session_id.map(str::trim).filter(|s| !s.is_empty() && !s.starts_with("hub-")) {
            argv.push("--resume".into());
            argv.push(sid.to_string());
        }
        if let Some(m) = spec.model.map(str::trim).filter(|s| !s.is_empty()) {
            argv.push("--model".into());
            argv.push(m.to_string());
        }
        argv.extend(fallback_cli_flags(plugin_cfg, spec.thinking)?);
        argv.push(spec.prompt.to_string());
        Ok(argv)
    }

    fn append_system_prompt(&self, argv: &mut Vec<String>, prompt: &str) {
        let insert_at = argv.len().saturating_sub(1);
        argv.splice(insert_at..insert_at, ["--append-system-prompt".to_string(), prompt.to_string()]);
    }

    fn check_turn_stdout(&self, stdout: &str) -> Result<(), String> {
        for line in stdout.lines() {
            if let Ok(ev) = serde_json::from_str::<Value>(line.trim()) {
                if ev["is_error"] == true || ev["type"] == "error" {
                    let msg = ev["error"]["message"].as_str().or_else(|| ev["message"].as_str()).or_else(|| ev["result"].as_str()).unwrap_or("Qoder CN 未完成回复");
                    return Err(msg.to_string());
                }
            }
        }
        Ok(())
    }

    fn parse_turn_output(&self, stdout: &str, fallback_session: Option<&str>, fallback: &AgentTurnResult) -> AgentTurnResult {
        let mut result = AgentTurnResult { mode: "json".to_string(), ..Default::default() };
        for line in stdout.lines() {
            let Ok(ev) = serde_json::from_str::<Value>(line.trim()) else { continue };
            if let Some(sid) = ev["session_id"].as_str().or_else(|| ev["sessionId"].as_str()) {
                result.agent_session_id = Some(sid.to_string());
            }
            if let Some(text) = ev["result"].as_str() {
                result.reply = text.to_string();
            } else if ev["type"] == "assistant" {
                if let Some(text) = ev["message"]["content"].as_str() {
                    result.reply = text.to_string();
                }
            }
            if let Some(m) = ev["model"].as_str().or_else(|| ev["message"]["model"].as_str()) {
                result.actual_model = Some(m.to_string());
            }
        }
        if result.reply.is_empty() {
            let text = stdout.trim();
            if !text.starts_with('{') {
                result.reply = text.to_string();
            } else {
                result.reply = fallback.reply.clone();
            }
        }
        if result.agent_session_id.is_none() {
            result.agent_session_id = fallback_session.map(str::to_string);
        }
        result
    }
}
