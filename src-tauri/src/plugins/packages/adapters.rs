//! Read provider claims from the installed generation. The host handles transports;
//! provider discovery, CLI flags, decoding and model preferences belong to the package.
use crate::models::AppState;
use astrism_plugin_host::Registration;
use serde_json::Value;
use std::sync::Arc;

fn matches(r: &Value, id: &str, agent: &str) -> bool {
    let spec = &r["agent"];
    spec["engine"] != "native"
        && spec["key"].is_string()
        && [spec["key"].as_str(), spec["dispatchKey"].as_str(), Some(id)]
            .into_iter()
            .flatten()
            .chain(
                spec["aliases"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str),
            )
            .any(|s| s.eq_ignore_ascii_case(agent.trim()))
}
pub(crate) fn find(state: &AppState, agent: &str) -> Option<Arc<Registration>> {
    from_registry(&state.package_registry, agent)
}
pub(crate) fn from_registry(
    registry: &astrism_plugin_host::Registry,
    agent: &str,
) -> Option<Arc<Registration>> {
    registry
        .all()
        .into_iter()
        .find(|r| matches(&r.manifest, r.id(), agent))
}
pub(crate) fn installed(
    state: &AppState,
    agent: &str,
) -> Result<Option<astrism_plugin_host::Installed>, String> {
    for item in super::store(state)?.list()? {
        if matches(&item.manifest()?, &item.id, agent) {
            return Ok(Some(item));
        }
    }
    Ok(None)
}
pub(crate) fn config(
    provider: &Registration,
) -> Result<crate::plugins::agents::AgentPluginConfig, String> {
    serde_json::from_value(provider.config.clone()).map_err(|e| format!("{}: {e}", provider.id()))
}
pub(crate) async fn request<T: serde::de::DeserializeOwned>(
    r: &Registration,
    method: &str,
    input: Value,
) -> Result<T, String> {
    serde_json::from_value(r.call(method, input).await?)
        .map_err(|e| format!("{} {method}: {e}", r.id()))
}

pub(crate) fn capabilities(r: &Registration) -> Value {
    capabilities_for(&r.manifest, &r.config)
}
pub(super) fn capabilities_for(manifest: &Value, settings: &Value) -> Value {
    let a = &manifest["agent"];
    let mut out = serde_json::Map::new();
    for (key, v) in a["definition"].as_object().into_iter().flatten() {
        let snake = key.chars().fold(String::new(), |mut dest, c| {
            if c.is_ascii_uppercase() {
                dest.push('_');
            }
            dest.push(c.to_ascii_lowercase());
            dest
        });
        out.insert(snake, v.clone());
    }
    for (key, to) in [
        ("key", "agent_key"),
        ("dispatchKey", "dispatch_key"),
        ("displayName", "display_name"),
        ("fullName", "full_name"),
        ("mcpTransport", "mcp_transport"),
        ("magpieId", "magpie_id"),
        ("aliases", "aliases"),
    ] {
        out.insert(to.into(), a[key].clone());
    }
    if let Ok(c) =
        serde_json::from_value::<crate::plugins::agents::AgentPluginConfig>(settings.clone())
    {
        out.insert(
            "default_permission".into(),
            serde_json::json!(c.permission_mode),
        );
        out.insert(
            "default_thinking".into(),
            serde_json::json!(c.default_thinking),
        );
    }
    Value::Object(out)
}
