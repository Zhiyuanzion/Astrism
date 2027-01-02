//! Astrism's multi-provider model transport. Magpie is an optional provider, not the transport owner.
mod usage;
pub(crate) use usage::{read_all_records, UsageRecord};
pub(crate) mod external_usage;

use crate::models::AppState;
pub use aureole_core::model::Protocol;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::time::Instant;
pub(crate) use aureole_core::model::{ChatCompletionTurn, ToolCallItem, TurnMetrics, ModelItem, context_window};
use aureole_core::model::{self, ensure_context_window, list_endpoint_models, protocols};
pub(crate) use aureole_core::model::catalog_at;

struct TransportSink<'a>(&'a dyn super::DeltaSink);
impl model::DeltaSink for TransportSink<'_> {
    fn request(&self,payload:&serde_json::Map<String,Value>){self.0.request(payload)}
    fn require_complete(&self)->bool{self.0.require_complete()}
    fn user_agent(&self)->String{
        let (agent,_)=self.0.source();
        match agent {
            "aureole"=>format!("aureole/{}",crate::AUREOLE_CORE_VERSION),
            ""=>format!("astrism/{}",env!("CARGO_PKG_VERSION")),
            other=>format!("{other}/{}",env!("CARGO_PKG_VERSION"))
        }
    }
    fn emit<'a>(&'a self,delta:&'a str,accumulated:&'a str)->futures_util::future::BoxFuture<'a,()>{self.0.emit(delta,accumulated)}
    fn emit_thinking<'a>(&'a self,delta:&'a str)->futures_util::future::BoxFuture<'a,()>{self.0.emit_thinking(delta)}
}
// Astrism owns the current context, model route, transforms and usage. The
// independent Aureole executable owns its HTTP connection for the whole turn.
tokio::task_local! {
    static AUREOLE_MODEL_PROCESS: std::sync::Arc<tokio::sync::Mutex<aureole_core::model_worker::ModelProcess>>;
}
pub(crate) async fn with_aureole_model_process<R>(
    process:aureole_core::model_worker::ModelProcess,
    turn:impl std::future::Future<Output=R>,
)->R{
    AUREOLE_MODEL_PROCESS.scope(std::sync::Arc::new(tokio::sync::Mutex::new(process)),turn).await
}
pub(crate) fn has_aureole_model_process()->bool{
    AUREOLE_MODEL_PROCESS.try_with(|_| ()).is_ok()
}
pub(super) async fn stream_chat_with_tools_metered(
    http:&reqwest::Client,cfg:&Endpoint,model_id:&str,effort:Option<&str>,messages:Vec<Value>,tools:Option<&[Value]>,timeout_secs:Option<u64>,sink:&dyn super::DeltaSink
)->Result<(ChatCompletionTurn,TurnMetrics),String>{
    let sink=TransportSink(sink);
    if let Ok(process)=AUREOLE_MODEL_PROCESS.try_with(Clone::clone){
        use model::DeltaSink;
        let request=aureole_core::model_worker::Request{
            endpoint:cfg.transport.clone(),model:model_id.into(),effort:effort.map(str::to_owned),
            messages,tools:tools.map(<[Value]>::to_vec),timeout_secs,
            require_complete:sink.require_complete(),user_agent:sink.user_agent(),
        };
        return process.lock().await.stream(request,&sink).await;
    }
    model::stream_chat_with_tools_metered(http,cfg,model_id,effort,messages,tools,timeout_secs,&sink).await
}
#[cfg(test)]
async fn stream_chat_with_tools(
    http:&reqwest::Client,cfg:&Endpoint,model_id:&str,effort:Option<&str>,messages:Vec<Value>,tools:Option<&[Value]>,timeout_secs:Option<u64>,sink:&dyn super::DeltaSink
)->Result<ChatCompletionTurn,String>{
    stream_chat_with_tools_metered(http,cfg,model_id,effort,messages,tools,timeout_secs,sink).await.map(|(turn,_)|turn)
}

fn default_true() -> bool {
    true
}

/// The direct endpoint supports OpenAI-compatible, Anthropic Messages, and Google Gemini protocols.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Config {
    providers: Vec<Provider>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
struct Provider {
    id: String,
    name: String,
    preset: String,
    protocol: Protocol,
    url: String,
    token: String,
    models: String,
    #[serde(default = "default_true")]
    enabled: bool,
}

impl Default for Provider {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            preset: String::new(),
            protocol: Protocol::Openai,
            url: String::new(),
            token: String::new(),
            models: String::new(),
            enabled: true,
        }
    }
}

// One-time read of the old single-endpoint config; subsequent saves use providers only.
// Preserve the direct/ model identifier used by existing sessions.
impl<'de> Deserialize<'de> for Config {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Default, Deserialize)]
        #[serde(default)]
        struct Stored {
            providers: Option<Vec<Provider>>,
            url: String,
            token: String,
            models: String,
        }
        let old = Stored::deserialize(d)?;
        Ok(Self { providers: old.providers.unwrap_or_else(|| {
            if old.url.is_empty() { vec![] } else {
                vec![Provider { id: "direct".into(), name: "直连".into(), preset: "custom".into(),
                    protocol: Protocol::Openai, url: old.url,
                    token: old.token, models: old.models, enabled: true }]
            }
        })})
    }
}

#[derive(Clone)]
pub(crate) struct Endpoint {
    transport: model::Endpoint,
    owner:Option<std::sync::Arc<astrism_plugin_host::Registration>>,
}

impl std::ops::Deref for Endpoint {type Target=model::Endpoint;fn deref(&self)->&Self::Target{&self.transport}}
impl std::ops::DerefMut for Endpoint {fn deref_mut(&mut self)->&mut Self::Target{&mut self.transport}}

fn installed_gateway(cfg:&super::PluginConfig) -> Option<std::sync::Arc<astrism_plugin_host::Registration>> {
    cfg.package_registry()?.all().into_iter().find(|r|r.manifest["backend"]["gateway"]==true)
}
fn runtime_route(cfg:&super::PluginConfig) -> Result<Option<Endpoint>,String> {
    let Some(owner)=installed_gateway(cfg) else{return Ok(None)};
    let value=owner.call_sync("gateway.endpoint",json!({}))?;
    let url=value["url"].as_str().ok_or("网关插件未提供接口地址")?;
    super::validate_endpoint(url)?;
    Ok(Some(Endpoint{transport:model::Endpoint{base_url:url.trim_end_matches('/').to_owned(),token:value["token"].as_str().unwrap_or_default().into(),
        direct:false,protocol:Protocol::Openai,models:String::new(),id:owner.id().into(),
        name:value["name"].as_str().unwrap_or(owner.id()).into()},owner:Some(owner)}))
}
impl Endpoint {
    fn native(cfg: &Provider) -> Self {
        Self { transport:model::Endpoint { base_url: cfg.url.clone(), token: cfg.token.clone(), direct: true,
            protocol: cfg.protocol,
            models: cfg.models.clone(), id: cfg.id.clone(), name: cfg.name.clone()},owner:None }
    }


}

pub(crate) fn available(cfg: &super::PluginConfig) -> bool {
    cfg.gateway().providers.iter().any(|p| p.enabled) || installed_gateway(cfg).is_some()
}

fn endpoint(cfg: &super::PluginConfig, model: &str) -> Result<Endpoint, String> {
    select_endpoint(cfg, model, runtime_route(cfg)?)
}
fn select_endpoint(cfg: &super::PluginConfig, model: &str,takeover:Option<Endpoint>) -> Result<Endpoint,String> {
    let native_id = model.strip_prefix("provider/").and_then(|s| s.split_once('/').map(|(id, _)| id))
        .or_else(|| model.starts_with("direct/").then_some("direct"));
    if let Some(route)=takeover {
        if native_id.is_some() || model.starts_with("provider/") { return Err(format!("{} 已接管模型网关，请重新选择模型",route.label())); }
        if model.trim().is_empty() { return Err(format!("请选择 {} 模型",route.label())); }
        return Ok(route);
    }
    if let Some(id) = native_id {
        let gw = cfg.gateway();
        let provider = gw.providers.iter().find(|p| p.id == id)
            .ok_or_else(|| format!("模型提供方 {id} 不存在，请重新选择模型"))?;
        if !provider.enabled {
            return Err(format!("模型提供方 {} 已停用，请先启用或切换模型", provider.name));
        }
        return Ok(Endpoint::native(provider));
    }
    if model.starts_with("magpie/") || model.starts_with("magpie:") {
        return Err("Magpie 已关闭，请重新选择原生网关模型".into());
    }
    // A sole enabled provider can still serve explicit raw model IDs in CLI calls.
    let gw = cfg.gateway();
    let enabled_providers: Vec<&Provider> = gw.providers.iter().filter(|p| p.enabled).collect();
    if enabled_providers.len() == 1 && !model.trim().is_empty() {
        return Ok(Endpoint::native(enabled_providers[0]));
    }
    Err("请在模型网关配置并启用提供方后选择模型".into())
}

pub(crate) fn selected_secret(cfg: &super::PluginConfig, model: &str) -> String {
    endpoint(cfg, model).map(|route|route.transport.token).unwrap_or_default()
}

// Only the selected destination matters to a live conversation. Changing an
// unrelated provider's display name or catalog must not discard the prefix.
pub(crate) fn context_route(cfg: &super::PluginConfig, model: &str) -> Option<impl Serialize> {
    endpoint(cfg, model).ok().map(|r| (r.transport.id, r.transport.base_url, r.transport.protocol, r.transport.token))
}

pub(crate) fn selected_context_window(cfg: &super::PluginConfig, model: &str) -> Option<usize> {
    let route = endpoint(cfg, model).ok()?;
    context_window(&route.base_url, route.model_id(model))
}

pub(crate) async fn warm_context_window(http: &reqwest::Client, cfg: &super::PluginConfig, model: &str) -> Option<usize> {
    let route = endpoint(cfg, model).ok()?;
    ensure_context_window(http, &route, route.model_id(model)).await
}

async fn catalog_report(http: &reqwest::Client, cfg: &super::PluginConfig) -> (Vec<ModelItem>, Vec<String>) {
    let routes = match runtime_route(cfg){Ok(Some(route))=> vec![route], Ok(None)=>cfg.gateway().providers.iter().filter(|p|p.enabled).map(Endpoint::native).collect(),Err(error)=>return (vec![],vec![error])};
    catalog_routes(http,routes).await
}
async fn catalog_routes(http:&reqwest::Client,routes:Vec<Endpoint>)->(Vec<ModelItem>,Vec<String>){
    let results = futures_util::future::join_all(routes.iter().map(|route| async move {
        let mut models = list_endpoint_models(http, route).await?;
        for item in &mut models {
            item.id = route.catalog_id(&item.id);
            if route.direct { item.owned_by = route.name.clone(); }
        }
        Ok::<_, String>(models)
    })).await;
    let mut models = vec![];
    let mut errors = vec![];
    for (route, result) in routes.iter().zip(results) {
        match result {
            Ok(mut rows) => models.append(&mut rows),
            Err(err) => errors.push(format!("{}: {err}", route.label())),
        }
    }
    (models, errors)
}

async fn catalogs(http: &reqwest::Client, cfg: &super::PluginConfig) -> Result<Vec<ModelItem>, String> {
    let (models, errors) = catalog_report(http, cfg).await;
    if models.is_empty() && !errors.is_empty() { Err(errors.join("\n")) } else { Ok(models) }
}

pub(crate) async fn models(state: &AppState) -> Result<Vec<ModelItem>, String> {
    let cfg = state.config.read().await.plugins.clone();
    catalogs(&state.http, &cfg).await
}

pub(crate) async fn complete(
    state: &AppState, model: &str, effort: Option<&str>, messages: Vec<Value>,
    tools: Option<&[Value]>, sink: &dyn super::DeltaSink,
) -> Result<ChatCompletionTurn, String> {
    let (route, plugins) = {
        let cfg = state.config.read().await;
        (endpoint(&cfg.plugins, model)?, cfg.plugins.clone())
    };
    let started_at = Instant::now();
    let (agent, session) = sink.source();
    let wire_model = route.model_id(model).to_string();
    if let Some(trace) = sink.trace() {
        trace.begin_model_request(route.label(), &wire_model, context_window(&route.base_url, &wire_model));
    }
    let result = if route.direct {
        super::complete_native_request(state, &plugins, &route, &wire_model, effort, messages, tools, sink).await
    } else {
        let mut revoked = route.owner.as_ref().ok_or("网关插件已退出")?.on_revoke();
        tokio::select! {
            biased;
            _=revoked.wait_for(|v|*v)=>Err(format!("{} 已停用或重新配置", route.label())),
            response=stream_chat_with_tools_metered(&state.http,&route,&wire_model,effort,messages,tools,None,sink)=>response,
        }
    };
    match result {
        Ok((turn, metrics)) => {
            if let Some(trace) = sink.trace() {
                trace.finish_model_request(Some(&turn), metrics.duration_ms, metrics.ttft_ms,
                    Some(metrics.retried), context_window(&route.base_url, &turn.model));
            }
            if let Err(e) = record_usage_full(
                &usage_path(state),
                &route,
                &turn,
                &metrics,
                agent,
                session.unwrap_or(""),
            ) {
                eprintln!("保存本地模型用量失败: {e}");
            }
            Ok(turn)
        }
        Err(err) => {
            if let Some(trace) = sink.trace() {
                trace.finish_model_request(None, started_at.elapsed().as_millis() as u64, None, None,
                    context_window(&route.base_url, &wire_model));
            }
            let entry = usage::UsageRecord {
                time_ms: crate::models::now_ms(),
                route: route.label().into(),
                provider_id: route.id.clone(),
                model: wire_model,
                agent: agent.to_string(),
                session: session.unwrap_or("").to_string(),
                status: "error".into(),
                error: Some(super::service_message(&err, &route.token)),
                retried: 0,
                ttft_ms: None,
                duration_ms: Some(started_at.elapsed().as_millis() as u64),
                cost: None,
                cost_reported: false,
                input: None,
                output: None,
                cached: None,
            };
            if let Err(e) = usage::append_record(&usage_path(state), &entry) {
                eprintln!("保存本地模型错误日志失败: {e}");
            }
            Err(err)
        }
    }
}

pub(crate) fn usage_path(state: &AppState) -> std::path::PathBuf {
    state.config_path.with_file_name("model-usage.jsonl")
}

fn record_usage_full(
    path: &std::path::Path,
    route: &Endpoint,
    turn: &ChatCompletionTurn,
    metrics: &TurnMetrics,
    agent: &str,
    session: &str,
) -> Result<(), String> {
    let entry = usage::UsageRecord {
        time_ms: crate::models::now_ms(),
        route: route.label().into(),
        provider_id: route.id.clone(),
        model: turn.model.clone(),
        agent: agent.to_string(),
        session: session.to_string(),
        status: "ok".into(),
        error: None,
        retried: metrics.retried,
        ttft_ms: metrics.ttft_ms,
        duration_ms: Some(metrics.duration_ms),
        cost: turn.reported_cost,
        cost_reported: turn.reported_cost.is_some(),
        input: turn.prompt_tokens,
        output: turn.completion_tokens,
        cached: turn.cached_tokens,
    };
    usage::append_record(path, &entry)
}

#[cfg(test)]
fn record_usage(path: &std::path::Path, route: &Endpoint, turn: &ChatCompletionTurn) -> Result<(), String> {
    record_usage_full(
        path,
        route,
        turn,
        &TurnMetrics { ttft_ms: None, duration_ms: 0, retried: 0 },
        "astrism",
        "",
    )
}

fn usage_totals(path: &std::path::Path) -> Result<Value, String> {
    usage::legacy_usage_totals(path)
}

#[derive(Deserialize)]
struct Patch {
    id: String,
    name: String,
    #[serde(default)]
    preset: String,
    #[serde(default)]
    protocol: Protocol,
    url: String,
    token: Option<String>,
    #[serde(default)]
    models: String,
    #[serde(default = "default_true")]
    enabled: bool,
}

fn apply(config: &mut Config, patch: Patch) -> Result<Provider, String> {
    let name = patch.name.trim();
    let url = patch.url.trim().trim_end_matches('/');
    if name.is_empty() || url.is_empty() { return Err("请填写提供方名称和 API 地址".into()); }
    // Stable route identifiers cannot contain a path separator.
    if patch.id.is_empty() || !patch.id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err("无效的提供方 ID".into());
    }
    super::validate_endpoint(url)?;
    let parsed = url::Url::parse(url).map_err(|e| e.to_string())?;
    if parsed.query().is_some() || parsed.fragment().is_some() || !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("API 地址请勿包含用户信息、查询参数或片段".into());
    }
    let normalized = if parsed.path() == "/" {
        match patch.protocol {
            Protocol::Gemini => format!("{url}/v1beta"),
            Protocol::Openai | Protocol::Anthropic => format!("{url}/v1"),
        }
    } else {
        url.into()
    };
    let old = config.providers.iter().find(|p| p.id == patch.id);
    let token = patch.token.unwrap_or_else(|| old.filter(|p| p.url == normalized).map(|p| p.token.clone()).unwrap_or_default());
    let provider = Provider {
        id: patch.id,
        name: name.into(),
        preset: patch.preset.trim().to_string(),
        protocol: patch.protocol,
        url: normalized,
        token,
        models: patch.models,
        enabled: patch.enabled,
    };
    if let Some(existing) = config.providers.iter_mut().find(|p| p.id == provider.id) {
        *existing = provider.clone();
    } else { config.providers.push(provider.clone()); }
    Ok(provider)
}

fn public_settings(cfg: &super::PluginConfig) -> Value {
    json!({
        "magpieEnabled": installed_gateway(cfg).is_some(),
        "nativeDefaultThinking": cfg.agent_config("native").default_thinking,
        "presets": protocols::provider_presets(),
        "providers": cfg.gateway().providers.iter().map(|p| json!({
            "id": p.id,
            "name": p.name,
            "preset": p.preset,
            "protocol": p.protocol.as_str(),
            "url": p.url,
            "hasToken": !p.token.is_empty(),
            "models": p.models,
            "enabled": p.enabled,
        })).collect::<Vec<_>>()
    })
}

#[tauri::command]
pub async fn model_gateway(state: tauri::State<'_, AppState>, action: String, params: Option<Value>) -> Result<Value, String> {
    let params = params.unwrap_or_else(|| json!({}));
    match action.as_str() {
        "settings" => Ok(public_settings(&state.config.read().await.plugins)),
        "catalog" => {
            let cfg = state.config.read().await.plugins.clone();
            let (models, errors) = catalog_report(&state.http, &cfg).await;
            Ok(json!({"models": models, "errors": errors}))
        },
        "usage" => usage_totals(&usage_path(&state)),
        "usage_summary" => {
            let period = params["period"].as_str().unwrap_or("30d");
            usage::usage_summary(&usage_path(&state), period)
        }
        "clear_usage" => {
            usage::clear_records(&usage_path(&state))?;
            usage::usage_summary(&usage_path(&state), "30d")
        }
        "save" | "remove" | "toggle" => {
            let mut current = state.config.write().await;
            let mut next = current.clone();
            if action == "save" {
                let mut cfg = next.plugins.gateway();
                apply(&mut cfg, super::decode(params)?)?;
                next.plugins.set_gateway(cfg);
            } else if action == "toggle" {
                let id = params["id"].as_str().ok_or("缺少提供方 ID")?;
                let enabled = params["enabled"].as_bool().ok_or("缺少启用状态")?;
                let mut cfg = next.plugins.gateway();
                let provider = cfg.providers.iter_mut().find(|p| p.id == id)
                    .ok_or_else(|| format!("提供方 {id} 不存在"))?;
                provider.enabled = enabled;
                next.plugins.set_gateway(cfg);
            } else {
                let id = params["id"].as_str().ok_or("缺少提供方 ID")?;
                let mut cfg = next.plugins.gateway();
                cfg.providers.retain(|p| p.id != id);
                next.plugins.set_gateway(cfg);
            }
            crate::commands::persist_config(&state, &next)?;
            *current = next;
            Ok(public_settings(&current.plugins))
        }
        "test" => {
            let cfg = state.config.read().await.plugins.clone();
            if let Some(reg)=installed_gateway(&cfg) {
                return Err(format!("{} 已接管模型网关",reg.id()));
            }
            let mut config = cfg.gateway();
            let provider = apply(&mut config, super::decode(params)?)?;
            let mut route = Endpoint::native(&provider);
            route.models.clear();
            let started = Instant::now();
            let models = list_endpoint_models(&state.http, &route).await?;
            Ok(json!({
                "models": models,
                "latency_ms": started.elapsed().as_millis() as u64,
            }))
        }
        _ => Err("未知模型网关命令".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    struct Sink;
    impl super::super::DeltaSink for Sink {
        fn emit<'a>(&'a self, _: &'a str, _: &'a str) -> futures_util::future::BoxFuture<'a, ()> {
            Box::pin(async {})
        }
    }

    #[test]
    fn named_routes_preserve_identity_and_keys() {
        let mut cfg = super::super::PluginConfig::default();
        cfg.set_gateway(serde_json::from_value(json!({
            "url":"http://localhost:8080/v1","token":"legacy","models":"same-model"
        })).unwrap());
        assert_eq!(endpoint(&cfg, "direct/same-model").unwrap().token, "legacy");
        { let mut g = cfg.gateway(); apply(&mut g, Patch { id:"other".into(), name:"Other".into(),
            preset: String::new(), protocol: Protocol::Openai,
            url:"http://localhost:9090/v1".into(), token:Some("other-key".into()),
            models:"same-model".into(), enabled: true }).unwrap(); cfg.set_gateway(g); }
        let a = endpoint(&cfg,"direct/same-model").unwrap();
        let b = endpoint(&cfg,"provider/other/same-model").unwrap();
        assert_eq!((a.model_id("direct/same-model"),b.model_id("provider/other/same-model")),("same-model","same-model"));
        assert_eq!((a.base_url.as_str(), b.base_url.as_str()), ("http://localhost:8080/v1","http://localhost:9090/v1"));
        assert_eq!((a.token.as_str(),b.token.as_str()),("legacy","other-key"));
        assert!(endpoint(&cfg,"provider/missing/same-model").is_err());
        assert!(endpoint(&cfg,"same-model").is_err());
        assert!(!public_settings(&cfg).to_string().contains("other-key"));
        let migrated = serde_json::to_value(&cfg.gateway()).unwrap();
        assert!(migrated.get("url").is_none());
        assert_eq!(migrated["providers"].as_array().unwrap().len(),2);
        // URL changes must not carry credentials to a different host.
        let changed = { let mut g = cfg.gateway(); let r = apply(&mut g,Patch{id:"other".into(),name:"Other".into(),
            preset: String::new(), protocol: Protocol::Openai,
            url:"https://example.org/v1".into(),token:None,models:"same-model".into(), enabled: true}).unwrap(); cfg.set_gateway(g); r };
        assert!(changed.token.is_empty());
        // Disabled provider cannot be routed.
        { let mut g = cfg.gateway(); apply(&mut g,Patch{id:"other".into(),name:"Other".into(),
            preset: String::new(), protocol: Protocol::Openai,
            url:"https://example.org/v1".into(),token:None,models:"same-model".into(), enabled: false}).unwrap(); cfg.set_gateway(g); }
        assert!(endpoint(&cfg,"provider/other/same-model").is_err());
    }

    #[tokio::test]
    async fn magpie_takeover_keeps_native_configuration_and_routes_exclusive() {
        async fn provider(key: &'static str, model: &'static str, requests: usize)
            -> (String, tokio::task::JoinHandle<()>) {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = format!("http://{}", listener.local_addr().unwrap());
            let task = tokio::spawn(async move {
                for _ in 0..requests {
                    let (mut stream, _) = listener.accept().await.unwrap();
                    let mut request = Vec::new();
                    let mut buf = [0; 1024];
                    let headers_end = loop {
                        let n = stream.read(&mut buf).await.unwrap();
                        assert!(n > 0);
                        request.extend_from_slice(&buf[..n]);
                        if let Some(end) = request.windows(4).position(|w| w == b"\r\n\r\n") { break end + 4; }
                    };
                    let head = String::from_utf8_lossy(&request[..headers_end]).to_ascii_lowercase();
                    assert!(head.contains(&format!("authorization: bearer {key}")));
                    let body = if head.starts_with("get /v1/models ") {
                        json!({"data":[{"id":model}]})
                    } else {
                        assert!(head.starts_with("post /v1/chat/completions "));
                        let len: usize = head.lines().find_map(|l| l.strip_prefix("content-length: "))
                            .unwrap().parse().unwrap();
                        while request.len() < headers_end + len {
                            let n = stream.read(&mut buf).await.unwrap();
                            assert!(n > 0);
                            request.extend_from_slice(&buf[..n]);
                        }
                        let payload: Value = serde_json::from_slice(&request[headers_end..]).unwrap();
                        assert_eq!(payload["model"], model);
                        assert_eq!(payload["stream_options"]["include_usage"], true);
                        json!({"choices":[{"message":{"reasoning_content":"single JSON","content":"OK"},"finish_reason":"stop"}],
                            "usage":{"prompt_tokens":5,"completion_tokens":2}})
                    }.to_string();
                    let header = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                    stream.write_all(header.as_bytes()).await.unwrap();
                    stream.write_all(body.as_bytes()).await.unwrap();
                }
            });
            (url, task)
        }
        let (native_url, native_server) = provider("native-key", "native-model", 2).await;
        let (magpie_url, magpie_server) = provider("magpie-key", "same-model", 2).await;
        let mut cfg = super::super::PluginConfig::default();
        { let mut g = cfg.gateway(); apply(&mut g, Patch { id:"native-one".into(), name:"Native".into(),
            preset: String::new(), protocol: Protocol::Openai,
            url:native_url.clone(), token:Some("native-key".into()), models:String::new(), enabled: true }).unwrap(); cfg.set_gateway(g); }
        // Install a separate process supplying a gateway descriptor; a source
        // selected by an old checkbox must never remain active after disable.
        let tmp = tempfile::tempdir().unwrap();
        let registry=std::sync::Arc::new(astrism_plugin_host::Registry::default()); cfg.bind_package_registry(&registry);
        let store=astrism_plugin_host::Store{root:tmp.path().join("plugins"),dist:tmp.path().to_owned()};
        let fixture=r#"const readline=require('readline');let settings;
readline.createInterface({input:process.stdin}).on('line',l=>{let r=JSON.parse(l);
if(r.method==='initialize')settings=r.params.settings;
let result=r.method==='gateway.endpoint'?settings:null;
process.stdout.write(JSON.stringify({id:r.id,result})+'\n');});"#;
        let src=json!({"apiVersion":2,"id":"magpie","name":"Test gateway","description":"local fixture","version":"1.0.0","defaultDisabled":true,
          "backend":{"gateway":true,"program":"gateway.cjs","runtime":"node"},"files":{"gateway.cjs":fixture}});
        let registration=|item:&astrism_plugin_host::Installed|{
          let empty:astrism_plugin_host::Host=std::sync::Arc::new(|_,_,_,_,_|Box::pin(async{Err("unexpected callback".into())}));
          astrism_plugin_host::Registration::new(item,&store.root,json!({"url":format!("{magpie_url}/v1"),"token":"magpie-key","name":"Magpie"}),tmp.path().join("config.json"),false,empty)
        };
        let before = serde_json::to_value(&cfg.gateway()).unwrap();
        let http = super::super::http_client();
        let model_ids = |rows: Vec<ModelItem>| rows.into_iter().map(|m| m.id).collect::<Vec<_>>();
        assert_eq!(model_ids(catalogs(&http, &cfg).await.unwrap()), ["provider/native-one/native-model"]);
        store.install_checked(&http,&src.to_string(),None,&registry,&registration).await.unwrap();
        assert!(installed_gateway(&cfg).is_none());
        store.enable_checked("magpie",true,&registry,&registration).await.unwrap();
        let ids = model_ids(catalogs(&http,&cfg).await.unwrap());
        assert_eq!(ids, ["magpie:same-model"]);
        let chosen = &ids[0];
        let route = endpoint(&cfg, chosen).unwrap();
        assert_eq!(route.model_id("magpie/model"), "magpie/model");
        for wire in ["magpie/model", "provider/some/model", "magpie:upstream", "same-model"] {
            assert_eq!(route.model_id(&route.catalog_id(wire)), wire);
        }
        let turn = stream_chat_with_tools(&http, &route, route.model_id(chosen), None,
            vec![json!({"role":"user","content":"hello"})], None, None, &Sink).await.unwrap();
        assert_eq!((turn.content.as_str(),turn.prompt_tokens),("OK",Some(5)));
        assert_eq!(turn.reasoning_content, "single JSON");
        assert!(endpoint(&cfg, "provider/native-one/native-model").is_err());
        assert!(endpoint(&cfg, "direct/legacy").is_err());
        assert_eq!(endpoint(&cfg, "magpie/model").unwrap().token, "magpie-key");
        assert!(!endpoint(&cfg, "magpie/model").unwrap().direct);
        store.enable_checked("magpie",false,&registry,&registration).await.unwrap();
        assert_eq!(model_ids(catalogs(&http, &cfg).await.unwrap()), ["provider/native-one/native-model"]);
        assert_eq!(endpoint(&cfg, "provider/native-one/native-model").unwrap().token, "native-key");
        assert!(endpoint(&cfg, chosen).is_err());
        // CLI can still explicitly choose a raw model at the active sole provider.
        assert_eq!(endpoint(&cfg, "same-model").unwrap().token, "native-key");
        assert_eq!(before, serde_json::to_value(&cfg.gateway()).unwrap());
        native_server.await.unwrap();
        magpie_server.await.unwrap();
    }

    #[tokio::test]
    async fn direct_catalog_stream_and_metering_without_magpie() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut cfg = super::super::PluginConfig::default();
        assert!(installed_gateway(&cfg).is_none());
        assert!(!available(&cfg));
        { let mut g = cfg.gateway(); apply(&mut g, Patch {
            id: "direct".into(), name: "Fixture".into(), preset: String::new(), protocol: Protocol::Openai,
            url: format!("http://{}",listener.local_addr().unwrap()),
            token: Some("fixture-key".into()), models: String::new(), enabled: true,
        }).unwrap(); cfg.set_gateway(g); }
        let route = endpoint(&cfg,"direct/fixture-model").unwrap();
        assert!(route.direct);
        let server = tokio::spawn(async move {
            for i in 0..2 {
                let (mut s, _) = listener.accept().await.unwrap();
                let mut request = Vec::new();
                let mut buf = [0; 2048];
                loop {
                    let n = s.read(&mut buf).await.unwrap();
                    assert!(n > 0);
                    request.extend_from_slice(&buf[..n]);
                    let Some(end) = request.windows(4).position(|x| x == b"\r\n\r\n") else { continue; };
                    let header = String::from_utf8_lossy(&request[..end]);
                    let len = header.lines().find_map(|line| line.to_ascii_lowercase().strip_prefix("content-length:").and_then(|x| x.trim().parse::<usize>().ok())).unwrap_or(0);
                    if request.len() >= end+4+len { break; }
                }
                let req = String::from_utf8(request).unwrap();
                assert!(req.to_ascii_lowercase().contains("authorization: bearer fixture-key"));
                let (typ, body) = if i == 0 {
                    assert!(req.starts_with("GET /v1/models "));
                    ("application/json", r#"{"data":[{"id":"fixture-model","context_length":32000}]}"#)
                } else {
                    assert!(req.starts_with("POST /v1/chat/completions "));
                    let body: Value = serde_json::from_str(req.split_once("\r\n\r\n").unwrap().1).unwrap();
                    assert_eq!(body["model"], "fixture-model");
                    assert_eq!(body["stream_options"]["include_usage"], true);
                    ("text/event-stream", concat!(
                        "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\" 片段一\\n\"}}]}\n\n",
                        "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"\",\"reasoning\":\"片段二 \"}}]}\n\n",
                        "data: {\"choices\":[{\"delta\":{\"content\":\"你好\"},\"finish_reason\":null}]}\n\n",
                        "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
                        "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":12,\"completion_tokens\":3,\"prompt_tokens_details\":{\"cached_tokens\":4}}}\n\n",
                        "data: [DONE]\n\n"))
                };
                let header = format!("HTTP/1.1 200 OK\r\nContent-Type: {typ}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",body.len());
                s.write_all(header.as_bytes()).await.unwrap();
                s.write_all(body.as_bytes()).await.unwrap();
            }
        });
        let http = super::super::http_client();
        let models = catalogs(&http,&cfg).await.unwrap();
        assert_eq!(models[0].id,"direct/fixture-model");
        assert_eq!(selected_context_window(&cfg,&models[0].id),Some(32000));
        let turn = stream_chat_with_tools(&http,&route,route.model_id(&models[0].id),None,
            vec![json!({"role":"user","content":"hello"})],None,None,&Sink).await.unwrap();
        server.await.unwrap();
        assert_eq!(turn.content,"你好");
        assert_eq!(turn.reasoning_content, " 片段一\n片段二 ");
        assert_eq!((turn.prompt_tokens,turn.completion_tokens,turn.cached_tokens),(Some(12),Some(3),Some(4)));
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("usage.jsonl");
        record_usage(&path,&route,&turn).unwrap();
        record_usage(&path,&route,&ChatCompletionTurn { model: "fixture-model".into(), ..Default::default() }).unwrap();
        let stats = usage_totals(&path).unwrap();
        assert_eq!(stats[0]["usage"],json!({"requests":2,"input_reports":1,"output_reports":1,"cache_reports":1,"input":12,"output":3,"cached":4}));
        assert!(!std::fs::read_to_string(&path).unwrap().contains("fixture-key"));

        let summary = usage::usage_summary(&path, "30d").unwrap();
        assert_eq!(summary["calls"], 2);
        assert_eq!(summary["errors"], 0);
        assert_eq!(summary["input_tokens"], 12);
        assert_eq!(summary["output_tokens"], 3);
        assert_eq!(summary["cache_read_tokens"], 4);
        assert_eq!(summary["models"].as_array().unwrap().len(), 1);
        assert_eq!(summary["providers"].as_array().unwrap().len(), 1);
        assert_eq!(summary["series"].as_array().unwrap().len(), 1);
        assert_eq!(summary["recent"].as_array().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn anthropic_and_gemini_protocols_list_and_stream() {
        let anth_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let anth_url = format!("http://{}", anth_listener.local_addr().unwrap());
        let anth_server = tokio::spawn(async move {
            for i in 0..2 {
                let (mut s, _) = anth_listener.accept().await.unwrap();
                let mut req = Vec::new();
                let mut buf = [0; 2048];
                loop {
                    let n = s.read(&mut buf).await.unwrap();
                    req.extend_from_slice(&buf[..n]);
                    let Some(end) = req.windows(4).position(|x| x == b"\r\n\r\n") else { continue; };
                    let head = String::from_utf8_lossy(&req[..end]);
                    let len = head.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").and_then(|x| x.trim().parse::<usize>().ok())).unwrap_or(0);
                    if req.len() >= end + 4 + len { break; }
                }
                let text = String::from_utf8(req).unwrap();
                assert!(text.to_ascii_lowercase().contains("x-api-key: anth-secret"));
                assert!(text.to_ascii_lowercase().contains("anthropic-version: 2023-06-01"));
                let (typ, body) = if i == 0 {
                    assert!(text.starts_with("GET /v1/models "));
                    ("application/json", r#"{"data":[{"id":"claude-sonnet-4-6","display_name":"Claude Sonnet 4.6"}]}"#)
                } else {
                    assert!(text.starts_with("POST /v1/messages "));
                    ("text/event-stream", concat!(
                        "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":100,\"cache_read_input_tokens\":40}}}\n\n",
                        "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"Hello Claude\"}}\n\n",
                        "event: message_delta\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"},\"usage\":{\"output_tokens\":25}}\n\n",
                        "event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n"
                    ))
                };
                let hdr = format!("HTTP/1.1 200 OK\r\nContent-Type: {typ}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                s.write_all(hdr.as_bytes()).await.unwrap();
                s.write_all(body.as_bytes()).await.unwrap();
            }
        });

        let gem_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let gem_url = format!("http://{}", gem_listener.local_addr().unwrap());
        let gem_server = tokio::spawn(async move {
            for i in 0..2 {
                let (mut s, _) = gem_listener.accept().await.unwrap();
                let mut req = Vec::new();
                let mut buf = [0; 2048];
                loop {
                    let n = s.read(&mut buf).await.unwrap();
                    req.extend_from_slice(&buf[..n]);
                    let Some(end) = req.windows(4).position(|x| x == b"\r\n\r\n") else { continue; };
                    let head = String::from_utf8_lossy(&req[..end]);
                    let len = head.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").and_then(|x| x.trim().parse::<usize>().ok())).unwrap_or(0);
                    if req.len() >= end + 4 + len { break; }
                }
                let text = String::from_utf8(req).unwrap();
                assert!(text.to_ascii_lowercase().contains("x-goog-api-key: gem-secret"));
                let (typ, body) = if i == 0 {
                    assert!(text.starts_with("GET /v1beta/models "));
                    ("application/json", r#"{"models":[{"name":"models/gemini-2.5-pro","displayName":"Gemini 2.5 Pro","inputTokenLimit":1048576,"supportedGenerationMethods":["generateContent"]}]}"#)
                } else {
                    assert!(text.starts_with("POST /v1beta/models/gemini-2.5-pro:streamGenerateContent?alt=sse "));
                    ("text/event-stream", concat!(
                        "data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"Hello Gemini\"}]},\"finishReason\":\"STOP\"}],\"usageMetadata\":{\"promptTokenCount\":80,\"candidatesTokenCount\":15,\"cachedContentTokenCount\":20}}\n\n"
                    ))
                };
                let hdr = format!("HTTP/1.1 200 OK\r\nContent-Type: {typ}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                s.write_all(hdr.as_bytes()).await.unwrap();
                s.write_all(body.as_bytes()).await.unwrap();
            }
        });

        let mut cfg = super::super::PluginConfig::default();
        { let mut g = cfg.gateway(); apply(&mut g, Patch {
            id: "anth".into(), name: "Anthropic".into(), preset: "anthropic".into(),
            protocol: Protocol::Anthropic, url: anth_url, token: Some("anth-secret".into()),
            models: String::new(), enabled: true,
        }).unwrap(); cfg.set_gateway(g); }
        { let mut g = cfg.gateway(); apply(&mut g, Patch {
            id: "gem".into(), name: "Gemini".into(), preset: "gemini".into(),
            protocol: Protocol::Gemini, url: gem_url, token: Some("gem-secret".into()),
            models: String::new(), enabled: true,
        }).unwrap(); cfg.set_gateway(g); }

        let http = super::super::http_client();
        let all_models = catalogs(&http, &cfg).await.unwrap();
        assert!(all_models.iter().any(|m| m.id == "provider/anth/claude-sonnet-4-6"));
        assert!(all_models.iter().any(|m| m.id == "provider/gem/gemini-2.5-pro" && m.context_length == Some(1048576)));

        let anth_route = endpoint(&cfg, "provider/anth/claude-sonnet-4-6").unwrap();
        let anth_turn = stream_chat_with_tools(&http, &anth_route, "claude-sonnet-4-6", None,
            vec![json!({"role":"user","content":"hi"})], None, None, &Sink).await.unwrap();
        assert_eq!(anth_turn.content, "Hello Claude");
        assert_eq!((anth_turn.prompt_tokens, anth_turn.cached_tokens, anth_turn.completion_tokens), (Some(140), Some(40), Some(25)));

        let gem_route = endpoint(&cfg, "provider/gem/gemini-2.5-pro").unwrap();
        let gem_turn = stream_chat_with_tools(&http, &gem_route, "gemini-2.5-pro", None,
            vec![json!({"role":"user","content":"hi"})], None, None, &Sink).await.unwrap();
        assert_eq!(gem_turn.content, "Hello Gemini");
        assert_eq!((gem_turn.prompt_tokens, gem_turn.cached_tokens, gem_turn.completion_tokens), (Some(80), Some(20), Some(15)));

        anth_server.await.unwrap();
        gem_server.await.unwrap();
    }
}

impl crate::plugins::PluginConfig {
    pub(crate) fn gateway(&self) -> Config { self.typed("gateway") }
    pub(crate) fn set_gateway(&mut self, v: Config) { self.set_typed("gateway", &v); }
}
