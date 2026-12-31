use super::Plugin;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub const PLUGIN_ID: &str = "iris";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub tier: String,
    pub enable_in_chat: bool,
    pub allow_json_fence: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            tier: "standard".to_string(),
            enable_in_chat: true,
            allow_json_fence: true,
        }
    }
}

fn settings(cfg: &crate::plugins::PluginConfig) -> Value {
    let c = &cfg.iris();
    json!({
        "tier": c.tier,
        "enableInChat": c.enable_in_chat,
        "allowJsonFence": c.allow_json_fence,
    })
}

fn configure(cfg: &mut crate::plugins::PluginConfig, patch: Value) -> Result<(), String> {
    for (key, value) in patch.as_object().ok_or("Iris 设置必须是对象")? {
        match key.as_str() {
            "tier" => {
                let tier = value.as_str().ok_or("Iris tier 必须是字符串")?;
                if !matches!(tier, "light" | "standard" | "boost") {
                    return Err(format!("Iris 不支持的档位：{tier}"));
                }
                { let mut val = cfg.iris(); val.tier = tier.to_string(); cfg.set_iris(val); }
            }
            "enableInChat" => {
                { let mut val = cfg.iris(); val.enable_in_chat = value.as_bool().ok_or("Iris enableInChat 必须是布尔值")?; cfg.set_iris(val); }
            }
            "allowJsonFence" => {
                { let mut val = cfg.iris(); val.allow_json_fence = value.as_bool().ok_or("Iris allowJsonFence 必须是布尔值")?; cfg.set_iris(val); }
            }
            _ => return Err(format!("Iris 不支持设置项 {key}")),
        }
    }
    Ok(())
}

pub(super) const PLUGIN: Plugin = Plugin {
    after_configure: None,
    native_gateway: None,
    default_disabled: false,
    id: PLUGIN_ID,
    commands: &[],
    menu: &[],
    settings,
    configure,
    invoke: |_, _, _, _| Box::pin(async { Err("Iris 不提供可调用命令".into()) }),
    background: |_, _| Box::pin(async {}),
};

#[cfg(test)]
mod tests {
    #[test]
    fn iris_settings_and_enablement_sync_to_plugin_config() {
        let mut cfg = crate::plugins::PluginConfig::default();
        assert_eq!(super::settings(&cfg)["tier"], "standard");
        super::configure(&mut cfg, serde_json::json!({"tier": "boost", "enableInChat": false})).unwrap();
        assert_eq!(cfg.iris().tier, "boost");
        assert!(!cfg.iris().enable_in_chat);
        assert!(super::configure(&mut cfg, serde_json::json!({"tier": "turbo"})).is_err());
        assert!(super::configure(&mut cfg, serde_json::json!({"enableInChat": "yes"})).is_err());
        assert!(super::configure(&mut cfg, serde_json::json!({"unknown": 1})).is_err());
        assert!(super::PLUGIN.update(&mut cfg, Some(false), None).is_ok());
        assert!(cfg.is_plugin_disabled(super::PLUGIN_ID));
        assert!(super::PLUGIN.update(&mut cfg, Some(true), None).is_ok());
        assert!(!cfg.is_plugin_disabled(super::PLUGIN_ID));
    }
}

impl crate::plugins::PluginConfig {
    pub(crate) fn iris(&self) -> Config { self.typed("iris") }
    pub(crate) fn set_iris(&mut self, v: Config) { self.set_typed("iris", &v); }
}
