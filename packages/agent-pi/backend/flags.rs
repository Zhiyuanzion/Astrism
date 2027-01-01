use astrism_adapter_runtime::*;
pub const READONLY_TOOLS: &str = "read,grep,find,ls";

pub fn extra_turn_args(plugin_cfg: &AgentPluginConfig) -> Vec<String> {
    let mut args = Vec::new();
    match resolve_permission_mode(None, plugin_cfg) {
        "readonly" => {
            args.push("--tools".into());
            args.push(READONLY_TOOLS.into());
        }
        "inherit" | "standard" => {
            if let Ok(allowed) = csv_tools(&plugin_cfg.allowed_tools) {
                if !allowed.is_empty() {
                    args.push("--tools".into());
                    args.push(allowed.join(","));
                }
            }
        }
        "yolo" => {}
        _ => {}
    }
    if let Ok(extra) = split_extra_args(&plugin_cfg.extra_args) {
        args.extend(extra);
    }
    args
}
