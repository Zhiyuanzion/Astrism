use astrism_adapter_runtime::*;


pub fn extra_turn_args(plugin_cfg: &AgentPluginConfig) -> Vec<String> {
    let mut args = Vec::new();
    match resolve_permission_mode(None, plugin_cfg) {
        "" | "inherit" | "standard" | "auto" => {
            args.push("--mode".into());
            args.push("auto".into());
        }
        "accept-edits" => {
            args.push("--mode".into());
            args.push("accept-edits".into());
        }
        "plan" | "readonly" => {
            args.push("--mode".into());
            args.push("plan".into());
        }
        "sandbox" => {
            args.push("--sandbox".into());
        }
        "turbo" | "yolo" => {
            args.push("--dangerously-skip-permissions".into());
        }
        _ => {}
    }
    if let Ok(extra) = split_extra_args(&plugin_cfg.extra_args) {
        args.extend(extra);
    }
    args
}
