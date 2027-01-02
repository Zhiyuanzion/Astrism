//! Doubao CLI uses its installed executable and existing login/configuration.
use astrism_adapter_runtime::{
    find_agent_executable, AgentAdapter, AgentPluginConfig, AgentTurnResult, Launch, TurnSpec,
};
use std::path::{Path, PathBuf};

pub(super) struct Doubao;

#[cfg(windows)]
fn native_executable() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .map(|local| local.join("doubao_cli").join("app").join("current").join("doubao.exe"))
}

#[cfg(target_os = "macos")]
fn native_executable() -> Option<PathBuf> {
    Some(
        astrism_adapter_runtime::home_dir_path()
            .join("Library")
            .join("Application Support")
            .join("doubao_cli")
            .join("app")
            .join("current")
            .join("doubao"),
    )
}

#[cfg(target_os = "linux")]
fn native_executable() -> Option<PathBuf> {
    let data_home = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| astrism_adapter_runtime::home_dir_path().join(".local").join("share"));
    Some(data_home.join("doubao_cli").join("app").join("current").join("doubao"))
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
fn native_executable() -> Option<PathBuf> {
    None
}

pub(super) fn resolve_launch(cli_path: Option<&str>) -> Result<String, String> {
    if let Some(path) = cli_path.map(str::trim).filter(|path| !path.is_empty()) {
        let path = Path::new(path);
        if !path.is_absolute() || !path.is_file() {
            return Err("豆包 CLI 路径必须是指向现有文件的绝对路径".into());
        }
        return Ok(path.to_string_lossy().into_owned());
    }

    // The native launcher takes precedence over npm shims on PATH.
    native_executable()
        .filter(|path| path.is_absolute() && path.is_file())
        .map(|path| path.to_string_lossy().into_owned())
        .or_else(|| find_agent_executable("doubao"))
        .ok_or_else(|| "未找到豆包 CLI，请先安装 @bytedance/doubao-cli".into())
}

fn terminal_argv(executable: String, model: Option<&str>) -> Vec<String> {
    let mut argv = vec![executable];
    if let Some(model) = model.filter(|model| !model.trim().is_empty()) {
        argv.extend(["--model".into(), model.to_owned()]);
    }
    argv
}

impl AgentAdapter for Doubao {
    fn key(&self) -> &'static str {
        "doubao"
    }

    fn terminal_launch(&self, model: Option<&str>) -> Vec<String> {
        terminal_argv(resolve_launch(None).unwrap_or_else(|_| "doubao".into()), model)
    }

    fn terminal_launch_with_config(
        &self,
        model: Option<&str>,
        config: &AgentPluginConfig,
    ) -> Result<Vec<String>, String> {
        Ok(terminal_argv(resolve_launch(Some(&config.cli_path))?, model))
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
        Err("豆包 CLI 的 Astrism 会话使用原生 ACP".into())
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
        super::acp::launch(Some(&config.cli_path), mode)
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
                resolve_launch(path.to_str()).unwrap_err(),
                "豆包 CLI 路径必须是指向现有文件的绝对路径"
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
        assert_eq!(Doubao.terminal_launch_with_config(None, &config).unwrap(), [executable]);
        assert_eq!(Doubao.terminal_launch_with_config(Some("  "), &config).unwrap(), [executable]);
        assert_eq!(
            Doubao.terminal_launch_with_config(Some("seed-2-2-preview"), &config).unwrap(),
            [executable, "--model", "seed-2-2-preview"]
        );
    }
}
