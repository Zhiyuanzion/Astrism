use astrism_adapter_runtime::*;
pub fn launch(override_path: Option<&str>, mode: &str) -> Option<Launch> {
    let mut argv = crate::adapter::resolve_launch(override_path).ok()?;
    let mode = match mode {
        "inherit" => None,
        "default" => Some("default"),
        "plan" => Some("plan"),
        "yolo" => Some("yolo"),
        "auto" => Some("auto"),
        _ => return None,
    };
    argv.push("acp".into());
    Some(Launch {  argv, mode: mode.map(str::to_string) })
}
