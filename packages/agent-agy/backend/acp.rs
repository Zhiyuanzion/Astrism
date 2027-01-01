use astrism_adapter_runtime::*;
use std::path::PathBuf;
pub fn launch(override_path: Option<&str>, mode: &str) -> Option<Launch> {
    let program = override_path
        .map(PathBuf::from)
        .unwrap_or_else(crate::adapter::resolve_agy_binary);
    let program = resolve_native_exe("agy", program, override_path)?;
    let (extra, target): (&[&str], Option<&'static str>) = match mode {
        "inherit" | "standard" | "auto" => (&[], Some("auto")),
        "default" => (&[], Some("default")),
        "accept-edits" => (&[], Some("accept-edits")),
        "plan" | "readonly" => (&[], Some("plan")),
        "sandbox" => (&["--sandbox"], None),
        "turbo" | "yolo" => (&["--dangerously-skip-permissions"], None),
        _ => return None,
    };
    let mut argv = vec![program.to_str()?.to_string(), "acp".into()];
    argv.extend(extra.iter().map(|s| (*s).to_string()));
    Some(Launch {  argv, mode: target.map(str::to_string) })
}
