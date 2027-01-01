use astrism_adapter_runtime::*;


pub fn extra_turn_args(plugin_cfg: &AgentPluginConfig) -> Vec<String> {
    split_extra_args(&plugin_cfg.extra_args).unwrap_or_default()
}
