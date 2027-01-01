use astrism_adapter_runtime::*;
pub fn launch(override_path: Option<&str>, mode: &str) -> Option<Launch> {
    let (program, mut args) = crate::adapter::resolve_launch(override_path);
    let program = resolve_native_exe("omp", program, override_path)?;
    let target = match mode {
        "inherit" => None,
        "standard" | "default" | "yolo" => Some("default"),
        "readonly" | "plan" => Some("plan"),
        _ => return None,
    };
    let mut argv = vec![program.to_str()?.to_string()];
    argv.append(&mut args);
    argv.push("acp".into());
    // OMP exposes default/plan over ACP. Approval policy belongs to the process.
    match mode {
        "standard" | "default" => argv.push(crate::flags::STANDARD_APPROVAL.into()),
        "yolo" => argv.push(crate::flags::AUTO_APPROVE.into()),
        _ => {}
    }
    Some(Launch {  argv, mode: target.map(str::to_string) })
}
