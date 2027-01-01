//! Host for compiled plugins. These are the only plugin commands exposed to the
//! webview. The same capability check also covers tray actions and Stella jobs.
pub mod agents;
mod cli_synthesis;
pub mod lumen;
pub(crate) mod gateway;
pub(crate) mod request_filter;
pub(crate) mod context_envelope {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../packages/runtime/src/envelope.rs"));
}
pub(crate) mod request_snapshot;
pub mod trail;
pub mod packages;

use crate::models::AppState;
use futures_util::future::BoxFuture;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;
use tauri::{
    menu::{Menu, MenuItem},
    AppHandle, Emitter, Manager, State, Wry,
};
use tokio::sync::watch;

const API_VERSION: u32 = 2;
const PLUGINS: &[Plugin] = &[
    agents::aureole::PLUGIN,
];

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PluginConfig {
    #[serde(skip)]
    runtime_packages: std::sync::Arc<std::sync::OnceLock<std::sync::Weak<astrism_plugin_host::Registry>>>,

    pub agents: agents::AgentsConfig,
    pub(crate) enabled_plugins: BTreeSet<String>,
    pub(crate) disabled_plugins: BTreeSet<String>,
    pub(crate) installed_agent_packages: BTreeMap<String, Value>,
    /// Plugin-owned settings: nested under plugin key or original top-level flat keys.
    #[serde(flatten)]
    pub(crate) plugin_states: BTreeMap<String, Value>,
}

impl PluginConfig {
    pub(crate) fn bind_package_registry(&self, registry:&std::sync::Arc<astrism_plugin_host::Registry>) { let _=self.runtime_packages.set(std::sync::Arc::downgrade(registry)); }
    pub(crate) fn package_registry(&self)->Option<std::sync::Arc<astrism_plugin_host::Registry>> { self.runtime_packages.get()?.upgrade() }

    pub(crate) fn typed<T: serde::de::DeserializeOwned + Default>(&self, key: &str) -> T {
        self.typed_opt(key).unwrap_or_default()
    }
    pub(crate) fn typed_opt<T: serde::de::DeserializeOwned>(&self, key: &str) -> Option<T> {
        self.plugin_states.get(key).and_then(|v| serde_json::from_value(v.clone()).ok())
    }
    pub(crate) fn typed_alias<T: serde::de::DeserializeOwned + Default>(&self, key: &str, alias: &str) -> T {
        self.typed_opt(key).or_else(|| self.typed_opt(alias)).unwrap_or_default()
    }
    pub(crate) fn set_typed<T: Serialize>(&mut self, key: &str, value: &T) {
        if let Ok(v) = serde_json::to_value(value) {
            self.plugin_states.insert(key.to_string(), v);
        }
    }
    pub(crate) fn flat_typed<T: serde::de::DeserializeOwned + Default>(&self, keys: &[&str]) -> T {
        let map: serde_json::Map<String, Value> = self.plugin_states.iter()
            .filter(|(k, _)| keys.contains(&k.as_str()))
            .map(|(k, v)| (k.clone(), v.clone())).collect();
        serde_json::from_value(Value::Object(map)).unwrap_or_default()
    }
    pub(crate) fn set_flat_typed<T: Serialize>(&mut self, value: &T) {
        if let Ok(Value::Object(obj)) = serde_json::to_value(value) {
            for (k, v) in obj { self.plugin_states.insert(k, v); }
        }
    }

    pub(crate) fn agent_config(&self, agent: &str) -> agents::AgentPluginConfig {
        if let Some(r)=self.package_registry().and_then(|registry|packages::adapters::from_registry(&registry,agent)){
            if let Ok(cfg)=packages::adapters::config(&r){return cfg;}
        }
        self.agents.get(agent).cloned().unwrap_or_default()
    }

    pub(crate) fn is_plugin_installed(&self, id: &str) -> bool {
        if let Some(registry)=self.package_registry(){return PLUGINS.iter().any(|p|p.id==id)||registry.get(id).is_some()||registry.backend_installed(id);}
        PLUGINS.iter().any(|p|p.id==id)
    }

    pub(crate) fn plugin_default_disabled(id: &str) -> bool {
        PLUGINS.iter().any(|p| p.id == id && p.default_disabled)
    }
    pub(crate) fn is_plugin_disabled(&self, id: &str) -> bool {
        if let Some(registry)=self.package_registry(){
            if !PLUGINS.iter().any(|p|p.id==id){return registry.get(id).is_none();}
        }
        if !self.is_plugin_installed(id) { return true; }
        if Self::plugin_default_disabled(id) {
            !self.enabled_plugins.contains(id) || self.disabled_plugins.contains(id)
        } else {
            self.disabled_plugins.contains(id)
        }
    }

    #[cfg(test)]
    pub(crate) fn set_plugin_disabled_for_test(&mut self, id: &str) {
        self.enabled_plugins.remove(id);
        self.disabled_plugins.insert(id.to_string());
    }

    pub(crate) fn is_agent_plugin_disabled(&self, agent: &str) -> bool {
        agents::plugin_id_for(agent)
            .is_some_and(|plugin_id| self.is_plugin_disabled(plugin_id))
    }

    pub(crate) fn set_agent_plugin_enabled(&mut self, agent: &str, enabled: bool) {
        if let Some(plugin_id) = agents::plugin_id_for(agent) {
            if enabled {
                self.disabled_plugins.remove(plugin_id);
            } else {
                self.disabled_plugins.insert(plugin_id.to_string());
            }
        }
    }
}

type NativeCommand = for<'a> fn(
    &'a AppState,
    &'a PluginConfig,
    &'a str,
    Value,
) -> BoxFuture<'a, Result<Value, String>>;

pub(crate) struct Plugin {
    id: &'static str,
    default_disabled: bool,
    commands: &'static [&'static str],
    menu: &'static [(&'static str, &'static str)],
    settings: fn(&PluginConfig) -> Value,
    configure: fn(&mut PluginConfig, Value) -> Result<(), String>,
    invoke: NativeCommand,
    background: fn(AppHandle, PluginConfig) -> BoxFuture<'static, ()>,
    after_configure: Option<fn(&mut PluginConfig) -> Result<(), String>>,
    native_gateway: Option<NativeGatewayHandler>,
}

impl Plugin {
    fn enabled(&self, cfg: &PluginConfig) -> bool {
        !cfg.is_plugin_disabled(self.id)
    }
    fn info(&self, cfg: &PluginConfig) -> Value {
        json!({"id":self.id, "apiVersion":API_VERSION,"enabled":self.enabled(cfg),
               "installed":cfg.is_plugin_installed(self.id),
               "downloadable":false,"agentCapabilities":agents::ALL_SPECS.iter().find(|s|s.plugin_id==self.id).and_then(|s|agents::capabilities_for(s.agent_key,cfg)),
               "settings":(self.settings)(cfg), "commands":self.commands})
    }
    fn update(
        &self,
        cfg: &mut PluginConfig,
        enabled: Option<bool>,
        patch: Option<Value>,
    ) -> Result<(), String> {
        if let Some(patch) = patch {
            (self.configure)(cfg, patch)?;
        }
        match enabled {
            Some(false) => {
                cfg.enabled_plugins.remove(self.id);
                cfg.disabled_plugins.insert(self.id.to_string());
            }
            Some(true) => {
                cfg.disabled_plugins.remove(self.id);
                cfg.enabled_plugins.insert(self.id.to_string());
            }
            None => {}
        }
        Ok(())
    }
    fn check(&self, cfg: &PluginConfig, command: Option<&str>) -> Result<(), String> {
        if !cfg.is_plugin_installed(self.id) {
            return Err(format!("适配器 {} 未安装，请在插件市场下载", self.id));
        }
        if !self.enabled(cfg) {
            return Err(format!("插件 {} 已停用，请在插件面板启用", self.id));
        }
        if command.is_some_and(|name| !self.commands.contains(&name)) {
            return Err(format!("插件 {} 没有此命令", self.id));
        }
        Ok(())
    }
}

fn registered(id: &str) -> Result<&'static Plugin, String> {
    PLUGINS
        .iter()
        .find(|p| p.id == id)
        .ok_or_else(|| format!("未注册的插件 {id}"))
}

pub struct PluginEvents {
    revisions: BTreeMap<&'static str, watch::Sender<()>>,
    tips: Mutex<BTreeMap<String, String>>,
}
impl Default for PluginEvents {
    fn default() -> Self {
        Self {
            revisions: PLUGINS
                .iter()
                .map(|p| (p.id, watch::channel(()).0))
                .collect(),
            tips: Mutex::default(),
        }
    }
}

// Subscribe while holding the read lock: no disable or reconfiguration can
// slip between validating a permission and installing its cancellation hook.
async fn permit(
    state: &AppState,
    plugin: &Plugin,
    command: Option<&str>,
) -> Result<(PluginConfig, watch::Receiver<()>), String> {
    let cfg = state.config.read().await;
    plugin.check(&cfg.plugins, command)?;
    Ok((
        cfg.plugins.clone(),
        state.plugin_events.revisions[plugin.id].subscribe(),
    ))
}

#[tauri::command]
pub async fn plugin_list(state: State<'_, AppState>) -> Result<Vec<Value>, String> {
    let cfg = state.config.read().await;
    let packages=packages::store(&state)?.list()?;
    let mut result=packages.iter().map(|p|packages::info(p,&cfg.plugins)).collect::<Result<Vec<_>,_>>()?;
    result.extend(PLUGINS.iter().filter(|p|!packages.iter().any(|item|item.id==p.id)).map(|p|p.info(&cfg.plugins)));
    Ok(result)
}

#[tauri::command]
pub async fn plugin_configure(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    enabled: Option<bool>,
    settings: Option<Value>,
) -> Result<Value, String> {
    if let Some(mut item)=packages::store(&state)?.list()?.into_iter().find(|p|p.id==id) {
        if let Some(patch)=settings {
            packages::patch_settings(&state,&id,&patch).await?;
            packages::refresh(&state,&state.config.read().await.plugins,Some(&app))?;
        }
        let cfg=state.config.read().await.plugins.clone();
        if let Some(on)=enabled{
            packages::enable(&app,&state,&id,on,&cfg).await?;
            item.enabled=on;
        }
        return packages::info(&item,&cfg);
    }
    let plugin = registered(&id)?;
    let mut current = state.config.write().await;
    let mut next = current.clone();
    if !next.plugins.is_plugin_installed(&id) {
        return Err("请先在插件市场下载此适配器".into());
    }
    plugin.update(&mut next.plugins, enabled, settings)?;
    if let Some(hook) = plugin.after_configure {
        hook(&mut next.plugins)?;
    }
    if let Some(is_enabled) = enabled {
        if let Some(spec) = agents::ALL_SPECS.iter().find(|s| s.plugin_id == plugin.id) {
            next.agent_disabled.retain(|d| {
                agents::canonical_key(d) != Some(spec.agent_key)
            });
            if !is_enabled {
                next.agent_disabled.push(spec.agent_key.to_string());
            }
        }
    }
    crate::commands::persist_config(&state, &next)?;
    *current = next;
    let cfg = current.plugins.clone();
    state.plugin_events.revisions[plugin.id].send_replace(());
    drop(current);
    tooltip(&app, plugin.id, None);
    if let (Some(_), Some(tray), Ok(menu)) = (enabled, app.tray_by_id("hub-tray"), menu(&app, &cfg))
    {
        let _ = tray.set_menu(Some(menu));
    }
    Ok(plugin.info(&cfg))
}

pub(crate) async fn invoke(state: &AppState, id: &str, command: &str, params: Value) -> Result<Value, String> {
    if state.package_registry.backend_installed(id) {
        let reg=state.package_registry.get(id).ok_or_else(||format!("插件 {id} 已停用"))?;
        if !reg.provides("commands",command){return Err(format!("插件 {id} 未提供命令 {command}"))}
        return reg.call("command",json!({"command":command,"params":params})).await;
    }
    let plugin = registered(id)?;
    let (cfg, mut changed) = permit(state, plugin, Some(command)).await?;
    tokio::select! {
        biased;
        _=changed.changed()=>Err(format!("插件 {id} 已停用或配置已更新")),
        response=(plugin.invoke)(state,&cfg,command,params)=>response,
    }
}

#[tauri::command]
pub async fn plugin_invoke(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    command: String,
    params: Option<Value>,
) -> Result<Value, String> {
    let result = invoke(&state, &id, &command, params.unwrap_or_else(|| json!({}))).await?;
    Ok(result)
}

pub(crate) async fn require_model_gateway(state: &AppState) -> Result<(), String> {
    if gateway::available(&state.config.read().await.plugins) { Ok(()) }
    else { Err("请先配置 Astrism 模型网关，或启用 Magpie".into()) }
}
pub(crate) async fn require_downloads(state: &AppState) -> Result<(), String> {
    if state.package_registry.get("aria2").is_some() { Ok(()) } else { Err("请启用 aria2 下载插件".into()) }
}
pub(crate) fn require_agent(cfg: &PluginConfig, agent: &str) -> Result<(), String> {
    let Some(plugin_id) = agents::plugin_id_for(agent) else {
        return Ok(());
    };
    if !cfg.is_plugin_installed(plugin_id) {
        return Err(format!("适配器 {plugin_id} 未安装，请在插件市场下载"));
    }
    if cfg.is_plugin_disabled(plugin_id) {
        return Err(format!("插件 {plugin_id} 已停用，请在插件面板启用"));
    }
    Ok(())
}

pub(crate) async fn download(state: &AppState, url: &str) -> Result<String, String> {
    let result = invoke(state, "aria2", "addUri", json!({"uri":url})).await?;
    result
        .as_str()
        .filter(|v| !v.is_empty())
        .map(str::to_owned)
        .ok_or("下载插件未返回任务编号".to_string())
}

pub(crate) trait DeltaSink: Sync {
    fn trace(&self) -> Option<&crate::commands::agent_engine::TraceHandle> { None }
    fn request(&self, _payload: &serde_json::Map<String, Value>) {}
    fn require_complete(&self) -> bool { false }
    fn source(&self) -> (&str, Option<&str>) { ("astrism", None) }
    fn emit<'a>(&'a self, delta: &'a str, accumulated: &'a str) -> BoxFuture<'a, ()>;
    fn emit_thinking<'a>(&'a self, _delta: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }
}

pub(crate) use gateway::ChatCompletionTurn;

// The compiled host selects registered native gateway request extensions.
// Magpie is dispatched separately by gateway; it does not travel this path.
type NativeGatewayHandler = for<'a> fn(
    &'a AppState, &'a gateway::Endpoint, &'a str, Option<&'a str>,
    Vec<Value>, Option<&'a [Value]>, &'a dyn DeltaSink,
) -> BoxFuture<'a, Result<(ChatCompletionTurn, gateway::TurnMetrics), String>>;



pub(super) async fn complete_native_request(
    state: &AppState, cfg: &PluginConfig, route: &gateway::Endpoint, model: &str,
    effort: Option<&str>, messages: Vec<Value>, tools: Option<&[Value]>, sink: &dyn DeltaSink,
) -> Result<(ChatCompletionTurn, gateway::TurnMetrics), String> {
    let _ = cfg;
    request_filter::direct(state, route, model, effort, messages, tools, sink).await
}


pub(crate) async fn chat(
    state: &AppState,
    model: &str,
    effort: Option<&str>,
    messages: Vec<Value>,
    sink: &dyn DeltaSink,
) -> Result<String, String> {
    Ok(gateway::complete(state,model,effort,messages,None,sink).await?.content)
}

pub(crate) async fn chat_with_tools(
    state: &AppState,
    model: &str,
    effort: Option<&str>,
    messages: Vec<Value>,
    tools: Option<&[Value]>,
    sink: &dyn DeltaSink,
) -> Result<ChatCompletionTurn, String> {
    gateway::complete(state,model,effort,messages,tools,sink).await
}

/// Collaboration uses the same gateway permission guard, but no total HTTP
/// response timeout. A separately configured client enforces connect and idle
/// read deadlines (including response headers).
pub(crate) async fn collaboration_chat(
    state: &AppState,
    model: &str,
    effort: Option<&str>,
    messages: Vec<Value>,
    sink: &dyn DeltaSink,
) -> Result<String, String> {
    let turn = collaboration_chat_with_tools(state, model, effort, messages, None, sink).await?;
    Ok(turn.content)
}

pub(crate) async fn collaboration_chat_with_tools(
    state: &AppState,
    model: &str,
    effort: Option<&str>,
    messages: Vec<Value>,
    tools: Option<&[Value]>,
    sink: &dyn DeltaSink,
) -> Result<ChatCompletionTurn, String> {
    gateway::complete(state,model,effort,messages,tools,sink).await
}

pub(super) fn collaboration_http_client() -> &'static reqwest::Client {
    static CLIENT: std::sync::LazyLock<reqwest::Client> = std::sync::LazyLock::new(|| {
        service_http_builder()
            .connect_timeout(std::time::Duration::from_secs(30))
            .read_timeout(crate::commands::herdr::COLLABORATION_IDLE_LIMIT)
            .build()
            .expect("failed to build collaboration HTTP client")
    });
    &CLIENT
}

pub(crate) fn http_client() -> reqwest::Client {
    service_http_builder()
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .expect("failed to build plugin HTTP client")
}

fn service_http_builder() -> reqwest::ClientBuilder {
    // A 307/308 can replay the entire JSON-RPC body (including its secret).
    // Follow redirects only within the service the user configured.
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() < 10
                && attempt
                    .previous()
                    .first()
                    .is_some_and(|first| first.origin() == attempt.url().origin())
            {
                attempt.follow()
            } else {
                attempt.stop()
            }
        }))
}

fn service_message(message: &str, secret: &str) -> String {
    let secret = secret.trim();
    let clean = if secret.is_empty() {
        message.to_string()
    } else {
        message.replace(secret, "[已隐藏]")
    };
    clean.chars().take(480).collect()
}

fn validate_endpoint(url: &str) -> Result<(), String> {
    if let Ok(parsed) = url::Url::parse(url) {
        if matches!(parsed.scheme(), "http" | "https")
            && parsed.has_host()
            && parsed.username().is_empty()
            && parsed.password().is_none()
        {
            return Ok(());
        }
    }
    Err("服务地址应为 http 或 https 地址，请在密钥字段中填写认证信息".to_string())
}

fn decode<T: serde::de::DeserializeOwned>(params: Value) -> Result<T, String> {
    serde_json::from_value(params).map_err(|_| "插件参数或设置格式不正确".into())
}

pub(crate) fn menu(app: &AppHandle, cfg: &PluginConfig) -> tauri::Result<Menu<Wry>> {
    let menu = Menu::new(app)?;
    menu.append(&MenuItem::with_id(
        app,
        "show",
        "显示主窗口",
        true,
        None::<&str>,
    )?)?;
    let state = app.try_state::<AppState>();
    for plugin in PLUGINS.iter().filter(|p| p.enabled(cfg) && !state.as_ref().is_some_and(|s|s.package_registry.backend_installed(p.id))) {
        for &(key, label) in plugin.menu {
            menu.append(&MenuItem::with_id(
                app,
                format!("plugin:{}:{key}", plugin.id),
                label,
                true,
                None::<&str>,
            )?)?;
        }
    }
    if let Some(state)=state {
        for reg in state.package_registry.all() {
            for item in reg.manifest["menu"].as_array().into_iter().flatten() {
                let (Some(key),Some(label))=(item["command"].as_str(),item["label"].as_str()) else {continue};
                if reg.provides("commands",key) {
                    menu.append(&MenuItem::with_id(app,format!("plugin:{}:{key}",reg.id()),label,true,None::<&str>)?)?;
                }
            }
        }
    }
    menu.append(&MenuItem::with_id(
        app,
        "quit",
        "彻底退出",
        true,
        None::<&str>,
    )?)?;
    Ok(menu)
}

pub(crate) fn menu_action(app: &AppHandle, action: &str) {
    let Some((id, command)) = action
        .strip_prefix("plugin:")
        .and_then(|s| s.split_once(':'))
    else {
        return;
    };
    let state=app.state::<AppState>();
    let allowed=if state.package_registry.backend_installed(id) {
        state.package_registry.get(id).is_some_and(|reg|reg.provides("commands",command) && reg.manifest["menu"].as_array().is_some_and(|rows|rows.iter().any(|row|row["command"]==command)))
    } else {registered(id).is_ok_and(|plugin|plugin.menu.iter().any(|(key,_)|*key==command))};
    if !allowed {return;}
    let id=id.to_owned(); let command=command.to_owned();
    let app=app.clone();
    tauri::async_runtime::spawn(async move {let _=invoke(&app.state::<AppState>(),&id,&command,json!({})).await;});
}

pub(super) async fn refresh_runtime_tray(app:&AppHandle,state:&AppState) {
    let cfg=state.config.read().await.plugins.clone();
    if let (Some(tray),Ok(new_menu))=(app.tray_by_id("hub-tray"),menu(app,&cfg)){let _=tray.set_menu(Some(new_menu));}
}

pub(super) fn tooltip(app: &AppHandle, id: &str, text: Option<String>) {
    let state = app.state::<AppState>();
    let Ok(mut tips) = state.plugin_events.tips.lock() else {
        return;
    };
    if let Some(text) = text {
        tips.insert(id.to_owned(), text);
    } else {
        tips.remove(id);
    }
    let tip = std::iter::once("Astrism")
        .chain(tips.values().map(String::as_str))
        .collect::<Vec<_>>()
        .join("\n");
    drop(tips);
    if let Some(tray) = app.tray_by_id("hub-tray") {
        let _ = tray.set_tooltip(Some(tip));
    }
}

// A single supervisor owns each plugin's long-lived futures. Dropping the
// worker on a revision closes WebSockets, stops timers and cancels child I/O.
pub(crate) fn start(app: &AppHandle) {
    for plugin in PLUGINS {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            let state = app.state::<AppState>();
            let mut revisions = state.plugin_events.revisions[plugin.id].subscribe();
            loop {
                let cfg = {
                    let cfg = state.config.read().await;
                    revisions.borrow_and_update();
                    cfg.plugins.clone()
                };
                if plugin.enabled(&cfg) {
                    tokio::select! {
                        biased;
                        _=revisions.changed()=>{},
                        _=(plugin.background)(app.clone(),cfg)=>{if revisions.changed().await.is_err(){return;}},
                    }
                } else if revisions.changed().await.is_err() {
                    return;
                }
                tooltip(&app, plugin.id, None);
            }
        });
    }
}
