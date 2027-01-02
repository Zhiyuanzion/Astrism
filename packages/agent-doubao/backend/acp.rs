use astrism_adapter_runtime::Launch;

use super::adapter::resolve_launch;

pub(super) fn launch(cli_path: Option<&str>, mode: &str) -> Option<Launch> {
    let mode = match mode {
        "inherit" => None,
        "default" => Some("default"),
        "auto" => Some("auto"),
        "plan" => Some("plan"),
        "bypass_permissions" => Some("bypass_permissions"),
        _ => return None,
    };
    Some(Launch {
        argv: vec![resolve_launch(cli_path).ok()?, "acp".into(), "serve".into()],
        mode: mode.map(str::to_owned),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_native_modes_and_uses_acp_serve() {
        let file = tempfile::NamedTempFile::new().unwrap();
        let executable = file.path().to_str().unwrap();
        for (mode, expected) in [
            ("inherit", None),
            ("default", Some("default")),
            ("auto", Some("auto")),
            ("plan", Some("plan")),
            ("bypass_permissions", Some("bypass_permissions")),
        ] {
            let launch = launch(Some(executable), mode).unwrap();
            assert_eq!(launch.argv, [executable, "acp", "serve"]);
            assert_eq!(launch.mode.as_deref(), expected);
        }
        assert!(launch(Some(executable), "yolo").is_none());
    }
}
