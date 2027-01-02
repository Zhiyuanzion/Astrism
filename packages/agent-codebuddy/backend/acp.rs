use astrism_adapter_runtime::Launch;

use super::adapter::resolve_launch_argv;

pub(super) fn launch(
    cli_path: Option<&str>,
    mode: &str,
    context_window: Option<&str>,
) -> Option<Launch> {
    let mode = match mode.trim() {
        "" | "inherit" => None,
        "default" => Some("default"),
        "acceptEdits" => Some("acceptEdits"),
        "auto" => Some("auto"),
        "plan" => Some("plan"),
        "dontAsk" => Some("dontAsk"),
        "bypassPermissions" => Some("bypassPermissions"),
        "fullAccess" => Some("fullAccess"),
        _ => return None,
    };
    let mut argv = resolve_launch_argv(cli_path).ok()?;
    argv.push("--acp".into());
    if let Some(cw) = context_window.map(str::trim).filter(|s| !s.is_empty()) {
        argv.push("--context-window".into());
        argv.push(cw.to_owned());
    }
    Some(Launch {
        argv,
        mode: mode.map(str::to_owned),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_native_modes_and_uses_acp_flag() {
        let file = tempfile::NamedTempFile::new().unwrap();
        let executable = file.path().to_str().unwrap();
        for (mode, expected) in [
            ("inherit", None),
            ("default", Some("default")),
            ("acceptEdits", Some("acceptEdits")),
            ("auto", Some("auto")),
            ("plan", Some("plan")),
            ("dontAsk", Some("dontAsk")),
            ("bypassPermissions", Some("bypassPermissions")),
            ("fullAccess", Some("fullAccess")),
        ] {
            let launch = launch(Some(executable), mode, None).unwrap();
            assert_eq!(launch.argv, [executable, "--acp"]);
            assert_eq!(launch.mode.as_deref(), expected);
        }
        let with_cw = launch(Some(executable), "default", Some("1m")).unwrap();
        assert_eq!(with_cw.argv, [executable, "--acp", "--context-window", "1m"]);
        assert!(launch(Some(executable), "invalid-mode", None).is_none());
    }
}
