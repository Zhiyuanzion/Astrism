use astrism_adapter_runtime::*;
pub const READONLY_TOOLS: &str = "read,grep,glob,find";
pub(crate) const STANDARD_APPROVAL: &str = "--approval-mode=write";
pub(crate) const AUTO_APPROVE: &str = "--auto-approve";

pub fn extra_turn_args(plugin_cfg: &AgentPluginConfig) -> Vec<String> {
    let mut args = Vec::new();
    match resolve_permission_mode(None, plugin_cfg) {
        "readonly" => args.extend(["--tools".into(), READONLY_TOOLS.into()]),
        "standard" | "default" => args.push(STANDARD_APPROVAL.into()),
        "yolo" => args.push(AUTO_APPROVE.into()),
        _ => {}
    }
    if let Ok(extra) = split_extra_args(&plugin_cfg.extra_args) {
        args.extend(extra);
    }
    args
}
