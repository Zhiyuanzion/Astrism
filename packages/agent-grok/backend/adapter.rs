use astrism_adapter_runtime::*;
use std::path::{Path, PathBuf};

pub struct Grok;

pub fn is_acp_mode(mode: &str) -> bool {
    matches!(mode, "default" | "plan" | "ask" | "yolo")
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

pub fn resolve_grok_cli(configured: &str) -> Option<PathBuf> {
    let configured = configured.trim();
    if !configured.is_empty() {
        let p = PathBuf::from(configured);
        return valid_exe(&p).then_some(p);
    }
    if let Ok(env_path) = std::env::var("GROK_BUILD_PATH") {
        if !env_path.trim().is_empty() {
            let p = PathBuf::from(env_path.trim());
            if valid_exe(&p) {
                return Some(p);
            }
        }
    }
    let home = home_dir_path();
    for rel in [
        [".grok", "bin", "grok.exe"],
        [".grok", "bin", "agent-host.exe"],
    ] {
        let candidate = home.join(rel[0]).join(rel[1]).join(rel[2]);
        if valid_exe(&candidate) {
            return Some(candidate);
        }
    }
    for name in ["grok", "cursor-agent"] {
        if let Some(found) = find_agent_executable(name) {
            let p = PathBuf::from(found);
            if valid_exe(&p) {
                return Some(p);
            }
        }
    }
    None
}

pub fn acp_launch(cfg: &AgentPluginConfig, mode: &str) -> Option<Launch> {
    let exe = resolve_grok_cli(&cfg.cli_path)?;
    let mut argv = vec![exe.to_string_lossy().into_owned(), "agent".to_string()];
    let mode = match mode.trim() {
        "" | "inherit" | "standard" => None,
        "default" => Some("default".to_string()),
        "plan" => Some("plan".to_string()),
        "ask" => Some("ask".to_string()),
        "yolo" => {
            argv.push("--always-approve".to_string());
            Some("default".to_string())
        }
        _ => return None,
    };
    argv.push("stdio".to_string());
    Some(Launch { argv, mode })
}

impl AgentAdapter for Grok {
    fn key(&self) -> &'static str {
        "grok"
    }

    fn acp_extension_launch(&self, cfg: &AgentPluginConfig, mode: &str) -> Option<Launch> {
        acp_launch(cfg, mode)
    }

    fn acp_registry_mode(&self, mode: &str) -> Option<Option<String>> {
        match mode.trim() {
            "" | "inherit" | "standard" => Some(None),
            m if is_acp_mode(m) => acp_launch(&AgentPluginConfig { permission_mode: m.to_string(), ..Default::default() }, m).map(|l| l.mode),
            _ => None,
        }
    }

    fn terminal_launch(&self, model: Option<&str>) -> Vec<String> {
        let mut argv = vec![resolve_grok_cli("").map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|| "grok".to_string())];
        if let Some(m) = model.map(str::trim).filter(|s| !s.is_empty()) {
            argv.push("--model".into());
            argv.push(m.to_string());
        }
        argv
    }

    fn terminal_launch_with_config(&self, model: Option<&str>, cfg: &AgentPluginConfig) -> Result<Vec<String>, String> {
        let exe = resolve_grok_cli(&cfg.cli_path).ok_or("未找到 grok.exe，请在插件设置中配置 cli_path")?;
        let mut argv = vec![exe.to_string_lossy().into_owned()];
        if let Some(m) = model.map(str::trim).filter(|s| !s.is_empty()) {
            argv.push("--model".into());
            argv.push(m.to_string());
        }
        Ok(argv)
    }

    fn turn_argv(&self, _spec: &TurnSpec, _entry: Option<&str>, _extension: Option<&Path>) -> Vec<String> {
        Vec::new()
    }

    fn turn_argv_with_config(&self, _spec: &TurnSpec, _entry: Option<&str>, _extension: Option<&Path>, _cfg: &AgentPluginConfig) -> Result<Vec<String>, String> {
        Err("Cursor 的 Astrism 会话使用原生 ACP".into())
    }

    fn parse_turn_output(&self, _stdout: &str, _fallback_session: Option<&str>, fallback: &AgentTurnResult) -> AgentTurnResult {
        fallback.clone()
    }
}
