//! CodeBuddy CLI executable resolution and adapter wiring.
use astrism_adapter_runtime::{
    find_agent_executable, home_dir_path, AgentAdapter, AgentPluginConfig, AgentTurnResult,
    Launch, TurnSpec,
};
use std::path::{Path, PathBuf};

pub(super) struct CodeBuddy;

fn native_executable() -> Option<PathBuf> {
    let home = home_dir_path();
    let candidates = if cfg!(windows) {
        vec![
            home.join(".codebuddy").join("bin").join("codebuddy.exe"),
            home.join(".local").join("bin").join("codebuddy.exe"),
        ]
    } else {
        vec![
            home.join(".codebuddy").join("bin").join("codebuddy"),
            home.join(".local").join("bin").join("codebuddy"),
        ]
    };
    candidates.into_iter().find(|p| p.is_file())
}

#[cfg(windows)]
fn unwrap_npm_cmd(cmd_path: &Path) -> Option<Vec<String>> {
    let ext = cmd_path.extension()?.to_str()?;
    if !ext.eq_ignore_ascii_case("cmd") && !ext.eq_ignore_ascii_case("bat") {
        return None;
    }
    let dir = cmd_path.parent()?;
    let script = dir
        .join("node_modules")
        .join("@tencent-ai")
        .join("codebuddy-code")
        .join("bin")
        .join("codebuddy");
    if !script.is_file() {
        return None;
    }
    let local_node = dir.join("node.exe");
    let node = if local_node.is_file() {
        local_node.to_string_lossy().into_owned()
    } else {
        find_agent_executable("node")?
    };
    Some(vec![node, script.to_string_lossy().into_owned()])
}

#[cfg(not(windows))]
fn unwrap_npm_cmd(_cmd_path: &Path) -> Option<Vec<String>> {
    None
}

pub(super) fn resolve_display_executable(cli_path: Option<&str>) -> Result<String, String> {
    if let Some(path) = cli_path.map(str::trim).filter(|p| !p.is_empty()) {
        let p = Path::new(path);
        if !p.is_absolute() || !p.is_file() {
            return Err("CodeBuddy CLI 路径必须是指向现有文件的绝对路径".into());
        }
        return Ok(p.to_string_lossy().into_owned());
    }
    if let Ok(env_path) = std::env::var("CODEBUDDY_PATH") {
        let trimmed = env_path.trim();
        if !trimmed.is_empty() && Path::new(trimmed).is_file() {
            return Ok(trimmed.to_owned());
        }
    }
    if let Some(native) = native_executable() {
        return Ok(native.to_string_lossy().into_owned());
    }
    for name in ["codebuddy", "cbc"] {
        if let Some(found) = find_agent_executable(name) {
            return Ok(found);
        }
    }
    Err("未找到 CodeBuddy CLI，请先安装 @tencent-ai/codebuddy-code".into())
}

pub(super) fn resolve_launch_argv(cli_path: Option<&str>) -> Result<Vec<String>, String> {
    let exe = resolve_display_executable(cli_path)?;
    if let Some(unwrapped) = unwrap_npm_cmd(Path::new(&exe)) {
        return Ok(unwrapped);
    }
    Ok(vec![exe])
}

fn terminal_argv(mut base: Vec<String>, model: Option<&str>) -> Vec<String> {
    if let Some(model) = model.map(str::trim).filter(|m| !m.is_empty()) {
        base.extend(["--model".into(), model.to_owned()]);
    }
    base
}

impl AgentAdapter for CodeBuddy {
    fn key(&self) -> &'static str {
        "codebuddy"
    }

    fn terminal_launch(&self, model: Option<&str>) -> Vec<String> {
        let base = resolve_display_executable(None)
            .map(|exe| vec![exe])
            .unwrap_or_else(|_| vec!["codebuddy".into()]);
        terminal_argv(base, model)
    }

    fn terminal_launch_with_config(
        &self,
        model: Option<&str>,
        config: &AgentPluginConfig,
    ) -> Result<Vec<String>, String> {
        let override_path = Some(config.cli_path.trim()).filter(|s| !s.is_empty());
        Ok(terminal_argv(
            vec![resolve_display_executable(override_path)?],
            model,
        ))
    }

    fn turn_argv(&self, _: &TurnSpec, _: Option<&str>, _: Option<&Path>) -> Vec<String> {
        Vec::new()
    }

    fn turn_argv_with_config(
        &self,
        _: &TurnSpec,
        _: Option<&str>,
        _: Option<&Path>,
        _: &AgentPluginConfig,
    ) -> Result<Vec<String>, String> {
        Err("CodeBuddy 的 Astrism 会话使用原生 ACP".into())
    }

    fn parse_turn_output(
        &self,
        _: &str,
        _: Option<&str>,
        fallback: &AgentTurnResult,
    ) -> AgentTurnResult {
        fallback.clone()
    }

    fn acp_extension_launch(&self, config: &AgentPluginConfig, mode: &str) -> Option<Launch> {
        let override_path = Some(config.cli_path.trim()).filter(|s| !s.is_empty());
        super::acp::launch(override_path, mode, None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_relative_missing_and_directory_overrides() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing.exe");
        for path in [Path::new("Cargo.toml"), &missing, dir.path()] {
            assert_eq!(
                resolve_display_executable(path.to_str()).unwrap_err(),
                "CodeBuddy CLI 路径必须是指向现有文件的绝对路径"
            );
        }
    }

    #[test]
    fn terminal_launch_uses_override_and_optional_model() {
        let file = tempfile::NamedTempFile::new().unwrap();
        let executable = file.path().to_str().unwrap();
        let config = AgentPluginConfig {
            cli_path: executable.to_owned(),
            ..Default::default()
        };
        assert_eq!(
            CodeBuddy.terminal_launch_with_config(None, &config).unwrap(),
            [executable]
        );
        assert_eq!(
            CodeBuddy
                .terminal_launch_with_config(Some("hy4std"), &config)
                .unwrap(),
            [executable, "--model", "hy4std"]
        );
    }
}
