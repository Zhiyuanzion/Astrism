//! Installed packages share one on-disk registry across desktop and Aureole.
//! The desktop's live registry owns subprocess lifetimes, not the webview.
use crate::models::AppState;
use astrism_plugin_host::{Host, Installed, PackageBundle, Registration, Store};
use base64::{engine::general_purpose::STANDARD, Engine};
use sha2::{Digest, Sha256};
use serde_json::{json, Value};
use std::{fs, path::Path, sync::Arc};
use tauri::{AppHandle, Manager, State};
pub(crate) mod adapters;
mod callbacks;
mod collaboration;
mod prediction;
mod transcripts;
pub(crate) fn store(state: &AppState) -> Result<Store, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    Ok(Store {
        root: state
            .config_path
            .parent()
            .ok_or("找不到插件配置目录")?
            .join("plugins"),
        dist: exe.parent().ok_or("找不到插件分发目录")?.to_owned(),
    })
}
#[derive(Clone, Default)]
enum RuntimeHost {
    Desktop(AppHandle),
    Standalone(std::sync::Weak<AppState>),
    #[default]
    Disconnected,
}
fn registration(
    s: &Store,
    state: &AppState,
    cfg: &super::PluginConfig,
    context: RuntimeHost,
    item: &Installed,
) -> Result<Registration, String> {
    let manifest = item.manifest()?;
    let settings = settings(cfg, &manifest);
    let weak = Arc::downgrade(&state.package_registry);
    let desktop = matches!(context, RuntimeHost::Desktop(_));
    let host: Host = Arc::new(move |id, generation, method, params, progress| {
        let weak = weak.clone();
        let context = context.clone();
        Box::pin(async move {
            let registry = weak.upgrade().ok_or("插件宿主已退出")?;
            let owner = registry.callback_at(&id, generation)?;
            if !owner.provides("host", &method) {
                return Err(format!("插件 {id} 未声明宿主方法 {method}"));
            }
            if method == "plugin.service" {
                let target = params["id"]
                    .as_str()
                    .or_else(|| params["plugin"].as_str())
                    .ok_or("缺少服务提供者")?;
                let service = params["service"].as_str().ok_or("缺少服务名")?;
                let reg = registry
                    .get(target)
                    .filter(|r| r.provides("services", service))
                    .ok_or_else(|| format!("插件 {target} 未提供 {service}"))?;
                return reg
                    .call(
                        "service",
                        json!({"service":service,"params":params["params"]}),
                    )
                    .await;
            }
            match context {
                RuntimeHost::Desktop(app) => {
                    callbacks::dispatch(
                        Some(&app),
                        app.state::<AppState>().inner(),
                        &id,
                        &method,
                        params,
                        progress,
                    )
                    .await
                }
                RuntimeHost::Standalone(weak) => {
                    let state = weak.upgrade().ok_or("插件宿主已退出")?;
                    callbacks::dispatch(None, &state, &id, &method, params, progress).await
                }
                RuntimeHost::Disconnected => Err("插件宿主已退出".into()),
            }
        })
    });
    Registration::new(
        item,
        &s.root,
        settings,
        state.config_path.clone(),
        desktop,
        host,
    )
}
fn settings(cfg: &super::PluginConfig, m: &Value) -> Value {
    let mut settings = serde_json::Map::new();
    for f in m["fields"].as_array().into_iter().flatten() {
        if let (Some(k), Some(v)) = (f["key"].as_str(), f.get("default")) {
            settings.insert(k.into(), v.clone());
        }
    }
    if let Some(old) = m["agent"]["key"].as_str().and_then(|k| cfg.agents.get(k)) {
        if let Some(saved) = super::agents::settings_value(old).as_object() {
            settings.extend(saved.clone());
        }
    }
    for f in m["fields"].as_array().into_iter().flatten() {
        if let (Some(key), Some(value)) = (
            f["key"].as_str(),
            f["legacyKey"]
                .as_str()
                .and_then(|k| cfg.plugin_states.get(k)),
        ) {
            settings.insert(key.to_owned(), value.clone());
        }
    }
    if let Some(saved) = m["id"]
        .as_str()
        .and_then(|id| cfg.plugin_states.get(id))
        .and_then(Value::as_object)
    {
        settings.extend(saved.clone());
    }
    Value::Object(settings)
}
pub(crate) fn refresh(
    state: &AppState,
    cfg: &super::PluginConfig,
    app: Option<&AppHandle>,
) -> Result<(), String> {
    cfg.bind_package_registry(&state.package_registry);
    crate::commands::transcripts::bind_package_registry(&state.package_registry);
    let s = store(state)?;
    let context = app.cloned().map(RuntimeHost::Desktop).unwrap_or_default();
    let added = s.refresh_registry(&state.package_registry, |item| {
        registration(&s, state, cfg, context.clone(), item)
    })?;
    if app.is_some() {
        for reg in added
            .into_iter()
            .filter(|reg| reg.manifest["backend"]["background"] == true)
        {
            tauri::async_runtime::spawn(async move {
                if let Err(err) = reg.start().await {
                    eprintln!("启动后台插件 {} 失败: {err}", reg.id());
                }
            });
        }
    }
    Ok(())
}
pub(crate) fn refresh_standalone(
    state: &Arc<AppState>,
    cfg: &super::PluginConfig,
) -> Result<(), String> {
    cfg.bind_package_registry(&state.package_registry);
    crate::commands::transcripts::bind_package_registry(&state.package_registry);
    let s = store(state)?;
    let context = RuntimeHost::Standalone(Arc::downgrade(state));
    s.refresh_registry(&state.package_registry, |item| {
        registration(&s, state, cfg, context.clone(), item)
    })
    .map(drop)
}
fn public_record(item: &Installed) -> Value {
    let base = if cfg!(any(target_os = "windows", target_os = "android")) {
        "http://astrism-plugin.localhost"
    } else {
        "astrism-plugin://localhost"
    };
    json!({"id":item.id,"version":item.version,"enabled":item.enabled,"source":item.source,
        "installedAtMs":item.installed_at_ms,"baseUrl":format!("{base}/{}/{}/{}/",item.id,item.version,item.installed_at_ms)})
}
pub(super) fn info(item: &Installed, cfg: &super::PluginConfig) -> Result<Value, String> {
    let m = item.manifest()?;
    Ok(
        json!({"id":item.id,"apiVersion":m["apiVersion"],"enabled":item.enabled,"installed":true,"downloadable":true,
        "packageVersion":item.version,"agentCapabilities":m["agent"].is_object().then(||adapters::capabilities_for(&m,&settings(cfg,&m))),"settings":public_settings(cfg,&m),"commands":m["backend"]["commands"]}),
    )
}
pub(super) async fn patch_settings(
    state: &AppState,
    id: &str,
    patch: &Value,
) -> Result<(), String> {
    let patch = patch.as_object().ok_or("设置必须为 JSON 对象")?;
    let item = store(state)?
        .list()?
        .into_iter()
        .find(|p| p.id == id)
        .ok_or("插件未安装")?;
    let manifest = item.manifest()?;
    let mut current = state.config.write().await;
    let effective = settings(&current.plugins, &manifest);
    let mut next = current.clone();
    let entry = next
        .plugins
        .plugin_states
        .entry(id.to_string())
        .or_insert_with(|| json!({}));
    let map = entry.as_object_mut().ok_or("已有插件设置不是对象")?;
    for field in manifest["fields"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|f| f["type"] == "password")
    {
        let Some(key) = field["key"].as_str() else {
            continue;
        };
        if !patch.contains_key(key)
            && field["resetWhen"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .any(|k| patch.get(k).is_some_and(|v| v != &effective[k]))
        {
            map.insert(key.into(), json!(""));
        }
    }
    map.extend(patch.clone());
    crate::commands::persist_config(state, &next)?;
    *current = next;
    Ok(())
}
fn public_settings(cfg: &super::PluginConfig, m: &Value) -> Value {
    let mut out = settings(cfg, m);
    if let Some(obj) = out.as_object_mut() {
        for f in m["fields"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|f| f["type"] == "password")
        {
            if let Some(k) = f["key"].as_str() {
                let present = obj
                    .remove(k)
                    .is_some_and(|v| v.as_str().is_some_and(|s| !s.is_empty()));
                if let Some(flag) = f["presence"].as_str() {
                    obj.insert(flag.into(), json!(present));
                }
            }
        }
    }
    out
}
#[tauri::command]
pub async fn plugin_package_catalog(
    state: State<'_, AppState>,
    online: Option<bool>,
) -> Result<Vec<Value>, String> {
    // Keep offline startup local. The marketplace requests the independent
    // platform catalog only when it is opened or refreshed.
    if online.unwrap_or(false) {
        let platform = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);
        let url = format!(
            "https://raw.githubusercontent.com/Zhiyuanzion/Astrism-Plugins/refs/heads/main/catalog/{platform}.json"
        );
        let bytes = state.http.get(url).header("Cache-Control", "no-cache").send().await
            .and_then(|r| r.error_for_status()).map_err(|e| e.to_string())?.bytes().await.map_err(|e|e.to_string())?;
        let catalog: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
        if catalog["apiVersion"] != json!(2) {
            return Err("Unsupported marketplace catalog version".into());
        }
        return catalog["packages"].as_array().cloned()
            .ok_or_else(|| "Invalid marketplace catalog".into());
    }
    let path = store(&state)?.dist.join("plugins/catalog.json");
    let bytes = match tokio::fs::read(path).await {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(e.to_string()),
    };
    let v: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    let mut records = v
        .as_array()
        .or_else(|| v["packages"].as_array())
        .cloned()
        .ok_or("插件目录格式无效")?;
    // Restore packages the user had before the split. The shell keeps the
    // one-time install receipt, so uninstalling an old choice stays uninstalled.
    let cfg = state.config.read().await;
    for row in &mut records {
        if row["id"]
            .as_str()
            .is_some_and(|id| cfg.plugins.installed_agent_packages.contains_key(id))
        {
            row["firstInstall"] = true.into();
        }
    }
    Ok(records)
}
#[tauri::command]
pub async fn plugin_package_list(state: State<'_, AppState>) -> Result<Vec<Value>, String> {
    Ok(store(&state)?.list()?.iter().map(public_record).collect())
}
#[tauri::command]
pub async fn plugin_package_fetch(
    state: State<'_, AppState>,
    url: String,
) -> Result<String, String> {
    String::from_utf8(astrism_plugin_host::fetch(&state.http, &store(&state)?.dist, &url).await?)
        .map_err(|e| e.to_string())
}
async fn install_package(
    app: AppHandle, state: &AppState, source: String, bundle: Option<PackageBundle>,
) -> Result<Value, String> {
    let s = store(state)?;
    let cfg = state.config.read().await.plugins.clone();
    let parsed: Value = serde_json::from_str(&source).map_err(|e| e.to_string())?;
    let id = parsed["id"].as_str().unwrap_or("");
    let initially_enabled = if s.list()?.iter().any(|r| r.id == id) {
        None
    } else if cfg.disabled_plugins.contains(id) {
        Some(false)
    } else if cfg.enabled_plugins.contains(id) {
        Some(true)
    } else { None };
    let make = |item: &Installed| registration(&s, state, &cfg, RuntimeHost::Desktop(app.clone()), item);
    let item = match bundle {
        Some(bundle) => s.install_bundle_checked(bundle, initially_enabled, &state.package_registry, make).await?,
        None => s.install_checked(&state.http, &source, initially_enabled, &state.package_registry, make).await?,
    };
    if let Err(e) = s.clean(&item.id) { eprintln!("Plugin cleanup {}: {e}", item.id); }
    super::refresh_runtime_tray(&app, state).await;
    Ok(public_record(&item))
}

#[tauri::command]
pub async fn plugin_package_install(
    app: AppHandle, state: State<'_, AppState>, source: String,
) -> Result<Value, String> {
    install_package(app, &state, source, None).await
}

async fn load_bundle(state: &AppState, url: Option<String>, data: Option<String>, sha256: Option<String>) -> Result<PackageBundle, String> {
    let bytes = if let Some(url) = url {
        astrism_plugin_host::fetch(&state.http, &store(state)?.dist, &url).await?
    } else {
        STANDARD.decode(data.ok_or("Missing plugin package")?).map_err(|e| e.to_string())?
    };
    if let Some(expected) = sha256 {
        if !Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect::<String>().eq_ignore_ascii_case(&expected) {
            return Err("Plugin package SHA-256 mismatch".into());
        }
    }
    tokio::task::spawn_blocking(move || PackageBundle::read(bytes)).await.map_err(|e|e.to_string())?
}

#[tauri::command]
pub async fn plugin_package_bundle_manifest(
    state: State<'_, AppState>, url: Option<String>, data: Option<String>,
) -> Result<String, String> {
    Ok(load_bundle(&state, url, data, None).await?.source)
}

#[tauri::command]
pub async fn plugin_package_install_bundle(
    app: AppHandle, state: State<'_, AppState>, url: Option<String>, data: Option<String>,
    expected_id: Option<String>, sha256: Option<String>,
) -> Result<Value, String> {
    let bundle = load_bundle(&state, url, data, sha256).await?;
    if let Some(id) = expected_id {
        let manifest = astrism_plugin_host::validate(&bundle.source)?;
        if manifest["id"] != id { return Err("Downloaded package does not match the catalog".into()); }
    }
    install_package(app, &state, bundle.source.clone(), Some(bundle)).await
}

#[tauri::command]
pub async fn plugin_package_remove(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<(), String> {
    let s = store(&state)?;
    let agent = state
        .package_registry
        .get(&id)
        .and_then(|r| r.manifest["agent"]["key"].as_str().map(str::to_owned));
    s.remove_checked(&id, &state.package_registry).await?;
    if let Some(agent) = agent {
        crate::commands::approvals::acp::forget_agent(&state, &agent).await;
    }
    super::tooltip(&app, &id, None);
    super::refresh_runtime_tray(&app, &state).await;
    s.clean(&id)
}
pub(crate) async fn enable(
    app: &AppHandle,
    state: &AppState,
    id: &str,
    enabled: bool,
    cfg: &super::PluginConfig,
) -> Result<(), String> {
    let s = store(state)?;
    let agent = state
        .package_registry
        .get(id)
        .and_then(|r| r.manifest["agent"]["key"].as_str().map(str::to_owned));
    s.enable_checked(id, enabled, &state.package_registry, |item| {
        registration(&s, state, cfg, RuntimeHost::Desktop(app.clone()), item)
    })
    .await?;
    if !enabled {
        super::tooltip(app, id, None);
        if let Some(agent) = agent {
            crate::commands::approvals::acp::forget_agent(state, &agent).await;
        }
    }
    super::refresh_runtime_tray(app, state).await;
    Ok(())
}
#[tauri::command]
pub async fn plugin_package_set_enabled(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    enabled: bool,
) -> Result<(), String> {
    let cfg = state.config.read().await.plugins.clone();
    enable(&app, &state, &id, enabled, &cfg).await
}
pub fn serve_asset(app: &AppHandle, uri_path: &str) -> tauri::http::Response<Vec<u8>> {
    let fail = || {
        tauri::http::Response::builder()
            .status(404)
            .header("Access-Control-Allow-Origin", "*")
            .body(vec![])
            .unwrap()
    };
    let mut parts = uri_path.trim_start_matches('/').splitn(4, '/');
    let (Some(id), Some(version), Some(generation), Some(file)) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return fail();
    };
    if !astrism_plugin_host::valid_id(id)
        || semver::Version::parse(version).is_err()
        || generation.parse::<u64>().is_err()
        || !astrism_plugin_host::web_asset(file)
    {
        return fail();
    }
    let Ok(dir) = app.path().app_config_dir() else {
        return fail();
    };
    let base = dir.join("plugins").join(id).join(version).join(generation);
    let (Ok(base), Ok(path)) = (base.canonicalize(), base.join(file).canonicalize()) else {
        return fail();
    };
    if !path.starts_with(base) {
        return fail();
    }
    let Ok(bytes) = fs::read(&path) else {
        return fail();
    };
    let mime = match Path::new(file)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
    {
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "html" => "text/html; charset=utf-8",
        "json" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "ico" => "image/x-icon",
        "wasm" => "application/wasm",
        _ => "text/plain; charset=utf-8",
    };
    tauri::http::Response::builder()
        .header("Content-Type", mime)
        .header("Access-Control-Allow-Origin", "*")
        .body(bytes)
        .unwrap()
}

/// Project-supplied HTML runs on a separate opaque, sandboxed origin.
pub fn serve_frame(app: &AppHandle, uri_path: &str) -> tauri::http::Response<Vec<u8>> {
    if !uri_path.ends_with(".html") {
        return tauri::http::Response::builder()
            .status(404)
            .body(Vec::new())
            .unwrap();
    }
    let mut response = serve_asset(app, uri_path);
    response.headers_mut().insert("Content-Security-Policy",tauri::http::HeaderValue::from_static(
        "sandbox allow-scripts; default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data: blob:; font-src data:; base-uri 'none'; form-action 'none'"
    ));
    response.headers_mut().insert(
        "X-Content-Type-Options",
        tauri::http::HeaderValue::from_static("nosniff"),
    );
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native_plugin_tools::{Backend, NativeScope};

    // Exercises the package store, the real loopback MCP listener and the
    // same native tool transport used by Aureole. No model/provider needed.
    #[tokio::test]
    async fn installed_tool_is_callable_without_rebuilding_the_desktop() {
        let (_dir, state) = crate::regression_tests::test_state();
        let state = Arc::new(state);
        let store = store(&state).unwrap();
        let cfg = state.config.read().await.plugins.clone();
        let script = r#"const readline=require('node:readline');
readline.createInterface({input:process.stdin}).on('line', l=>{
 const req=JSON.parse(l);if(!req.id)return;
 const r=req.method==='initialize'?{}:{echo:req.params.arguments.value,session:req.params.context.sessionId};
 process.stdout.write(JSON.stringify({id:req.id,result:r})+'\n');
});"#;
        let src = json!({"apiVersion":2,"id":"independent-echo","name":"Echo","description":"Echo fixture","version":"1.0.0",
            "backend":{"program":"echo.cjs","runtime":"node"},"files":{"echo.cjs":script},
            "tools":[{"name":"test_runtime_echo","description":"Echo a value","readOnly":true,"inputSchema":{"type":"object","properties":{"value":{"type":"string"}}}}]});
        let (bridge, events) = crate::mcp_bridge::McpBridge::start_for_test(state.clone())
            .await
            .unwrap();
        let rpc = |method: &'static str, params: Value| {
            let req = state
                .http
                .post(bridge.url())
                .bearer_auth(bridge.token())
                .header("X-Hub-Session-Id", "via-mcp")
                .json(&json!({"jsonrpc":"2.0","id":1,"method":method,"params":params}));
            async move { req.send().await.unwrap().json::<Value>().await.unwrap() }
        };
        let listed = |v: &Value| {
            v["result"]["tools"]
                .as_array()
                .unwrap()
                .iter()
                .any(|d| d["name"] == "test_runtime_echo")
        };
        assert!(!listed(&rpc("tools/list", json!({})).await));
        store
            .install_checked(
                &state.http,
                &src.to_string(),
                None,
                &state.package_registry,
                |item| {
                    registration(
                        &store,
                        &state,
                        &cfg,
                        RuntimeHost::Standalone(Arc::downgrade(&state)),
                        item,
                    )
                },
            )
            .await
            .unwrap();
        assert!(listed(&rpc("tools/list", json!({})).await));
        let params = json!({"name":"test_runtime_echo","arguments":{"value":"hello"}});
        assert_eq!(
            rpc("tools/call", params.clone()).await["result"]["structuredContent"],
            json!({"echo":"hello","session":"via-mcp"})
        );
        let native =
            Backend::test(state.clone(), events).native(NativeScope::new(None, "aureole-session"));
        let out = native
            .native_call("test_runtime_echo", json!({"value":"world"}), false)
            .await
            .unwrap();
        assert!(
            matches!(out,crate::native_plugin_tools::NativeCall::Executed(v) if v==json!({"echo":"world","session":"aureole-session"}))
        );
        store
            .enable_checked("independent-echo", false, &state.package_registry, |item| {
                registration(
                    &store,
                    &state,
                    &cfg,
                    RuntimeHost::Standalone(Arc::downgrade(&state)),
                    item,
                )
            })
            .await
            .unwrap();
        assert!(!listed(&rpc("tools/list", json!({})).await));
        assert_eq!(rpc("tools/call", params).await["error"]["code"], -32601);
    }
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn installed_adapter_passes_selected_model_to_real_child_and_parses_its_result() {
        let (_dir, state) = crate::regression_tests::test_state();
        let state = Arc::new(state);
        let store = store(&state).unwrap();
        let cfg = state.config.read().await.plugins.clone();
        let script = r#"const rl=require('node:readline').createInterface({input:process.stdin});
rl.on('line',l=>{const {id,method,params:p}=JSON.parse(l);if(!id)return;
 let result=null;
 if(method==='agent.turn')result=[process.execPath,'-e','console.log(JSON.stringify(process.argv.slice(1)))','--',p.turn.model,p.turn.prompt];
 if(method==='agent.launch')result=[p.program,[]];
 if(method==='agent.parse'){let [model,prompt]=JSON.parse(p.stdout);result={reply:prompt,actual_model:model,turn_usage:null,tools:[],thinking_text:'',mode:'fixture',tokens_out:0,duration_ms:0,tok_per_sec:0};}
 process.stdout.write(JSON.stringify({id,result})+'\n');});"#;
        let source = json!({"apiVersion":2,"id":"observatory-adapter","name":"Observatory","description":"Independent agent adapter fixture","version":"1.0.0",
          "agent":{"key":"observatory","aliases":["observatory-cli"],"runtime":{}},"backend":{"program":"provider.cjs","runtime":"node"},"files":{"provider.cjs":script}});
        store
            .install_checked(
                &state.http,
                &source.to_string(),
                None,
                &state.package_registry,
                |item| {
                    registration(
                        &store,
                        &state,
                        &cfg,
                        RuntimeHost::Standalone(Arc::downgrade(&state)),
                        item,
                    )
                },
            )
            .await
            .unwrap();
        use crate::commands::{
            agent_engine::PreparedTurnContext,
            herdr::{run_prepared_headless_turn, TurnLimit},
        };
        let run = run_prepared_headless_turn(
            &state,
            "observatory-cli",
            None,
            None,
            Some("exact-model-31-high"),
            None,
            true,
            "same prompt",
            TurnLimit::Collaboration,
            None,
            PreparedTurnContext {
                custom_cmd: None,
                plugin_cfg: Default::default(),
                system_prompt: None,
                memory_block: None,
                is_resumed: false,
            },
            None,
        )
        .await
        .unwrap();
        assert_eq!(run.actual_model.as_deref(), Some("exact-model-31-high"));
        assert_eq!(run.reply, "same prompt");
    }
}
