//! Real WebView2 with a fresh profile, no tray, no regular app startup, and
//! only plugin/config IPC. Does not attach to the user's desktop instance.
use super::*;
use std::sync::mpsc;
use tauri::{WebviewUrl, WebviewWindowBuilder};

struct Probe(mpsc::Sender<String>);

#[tauri::command]
fn finish_plugin_probe(app: AppHandle, probe: State<'_, Probe>, result: String) {
    let _ = probe.0.send(result);
    app.exit(0);
}

#[test]
#[ignore = "Windows WebView2 desktop integration, isolated temporary profile and loopback only"]
fn packaged_plugin_panel() {
    // A WebView2 profile can stay locked until the hosting process exits.
    // Run in a fresh process so the parent can clean up even on test failure.
    const PROBE: &str = "HUB_PANEL_WEBVIEW_PROBE";
    if let Some(dir) = std::env::var_os(PROBE) {
        let sandbox = std::path::PathBuf::from(dir).join("sandbox");
        std::fs::create_dir(&sandbox).unwrap();
        run_probe(&sandbox);
        return;
    }
    let temp = std::env::temp_dir().join(format!(
        "hub-panel-webview-test-{}-{}",
        std::process::id(),
        crate::models::now_ms()
    ));
    std::fs::create_dir(&temp).unwrap();
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "plugins::webview_test::packaged_plugin_panel",
            "--ignored",
            "--nocapture",
        ])
        .env(PROBE, &temp)
        .status();
    let ran = temp.join("sandbox/config.json").is_file();
    assert!(temp.parent() == Some(std::env::temp_dir().as_path()) && !temp.is_symlink());
    for _ in 0..30 {
        if std::fs::remove_dir_all(&temp).is_ok() || !temp.exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert!(status.unwrap().success() && ran);
    assert!(!temp.exists(), "profile still in use: {}", temp.display());
}

fn run_probe(temp: &std::path::Path) {
    let mut state = super::tests::state();
    state.config_path = temp.join("config.json");
    let cfg = &mut state.config.get_mut().plugins;
    magpie::PLUGIN
        .update(
            cfg,
            Some(false),
            Some(json!({"token":"demo-webview-gateway","url":"http://127.0.0.1:1"})),
        )
        .unwrap();
    aria2::PLUGIN
        .update(
            cfg,
            Some(false),
            Some(json!({"secret":"demo-webview-rpc","url":"http://127.0.0.1:1/jsonrpc"})),
        )
        .unwrap();
    let (url, server) = tauri::async_runtime::block_on(super::tests::server(json!({
        "id":"hub-panel","jsonrpc":"2.0","result":[[{"downloadSpeed":"65536","numActive":"1"}],[[]],[[]],[[]]]
    })));
    let profile = temp.join("profile");
    let (tx, rx) = mpsc::channel();
    let mut context = tauri::generate_context!();
    context.config_mut().app.windows.clear();
    context.config_mut().identifier = "local.hub.panel.test".into();
    let probe=r###"
      const errors=[];
      window.addEventListener("error",event=>errors.push(String(event.message)));
      window.addEventListener("unhandledrejection",event=>errors.push(String(event.reason)));
      window.addEventListener("DOMContentLoaded",async()=>{
        const call=window.__TAURI__.core.invoke;
        const q=sel=>document.querySelector(sel);
        const assert=(ok,stage)=>{if(!ok) throw Error(stage)};
        const wait=async(sel)=>{
          for (let i=0;i<100;i++){
            if (q(sel)) return q(sel);
            await new Promise(done=>setTimeout(done,50));
          }
          throw Error("Missing "+sel+" "+errors.join(" | ")+" "+q("#view-plugins")?.className+" "+(q("[data-error]")?.textContent||""));
        };
        try {
          const all=await call("plugin_list");
          assert(all.length===8 && all.filter(p=>p.id==="aria2"||p.id==="magpie").every(p=>!p.enabled),"native startup state");
          assert(!JSON.stringify([all,await call("hub_load_config")]).includes("demo-webview-"),"public config leaked a test secret");
          await wait("#hub-search-input");
          (await wait(".rail [data-view=plugins]")).click();
          (await wait("[data-select=aria2]")).click();
          const toggle=await wait("[data-action=toggle]");
          assert(toggle.getAttribute("aria-checked")==="false","UI not disabled");
          toggle.click();
          await wait("#plugin-nav [data-view=aria2]");
          await wait("#view-aria2 #aria2-add-btn");
          assert(!q("#view-magpie"),"unexpected gateway activation");
          const result=await call("plugin_invoke",{id:"aria2",command:"test",params:{url:"__RPC__/jsonrpc"}});
          assert(result.stat.download_speed===65536,"wrong RPC response");
          await call("plugin_configure",{id:"aria2",settings:{split:9}});
          await call("hub_save_config",{config:{herdr_hc_path:"D:/demo/hc.exe"}});
          const shell=await call("hub_save_config",{config:{theme:"dark",disabled_plugins:["aria2"],aria2_secret:""}});
          assert(shell.herdr_hc_path==="D:/demo/hc.exe" && shell.theme==="dark","partial shell settings lost");
          let settings=(await call("plugin_list")).find(p=>p.id==="aria2").settings;
          assert(settings.hasSecret && settings.split===9,"settings lost on general save");
          (await wait("[data-action=toggle]:enabled[aria-checked=true]")).click();
          await wait("[data-action=toggle]:enabled[aria-checked=false]");
          assert(!q("#view-aria2") && !q("#aria2-confirm-modal"),"plugin view leaked");
          let blocked=false;
          try{await call("plugin_invoke",{id:"aria2",command:"overview"})}catch(e){blocked=String(e).includes("停用")}
          assert(blocked,"disabled native command was accepted");
          (await wait("[data-select=magpie]")).click();
          (await wait("[data-action=toggle]:enabled[aria-checked=false]")).click();
          await wait("#plugin-nav [data-view=magpie]");
          await wait("#view-magpie #magpie-cfg-toggle-btn");
          (await wait("[data-action=toggle]:enabled[aria-checked=true]")).click();
          await wait("[data-action=toggle]:enabled[aria-checked=false]");
          assert(!q("#view-magpie") && !q("#plugin-nav button"),"gateway view leaked");
          assert(!errors.length,errors.join(" | "));
          await call("finish_plugin_probe",{result:"PASS"});
        } catch(error) {
          await call("finish_plugin_probe",{result:String(error)});
        }
      },{once:true});
    "###.replace("__RPC__",&url);
    let handler: fn(tauri::ipc::Invoke<tauri::Wry>) -> bool = tauri::generate_handler![
        plugin_list,
        plugin_configure,
        plugin_invoke,
        crate::commands::hub_load_config,
        crate::commands::hub_save_config,
        finish_plugin_probe
    ];
    let app = tauri::Builder::default()
        .any_thread()
        .manage(state)
        .manage(Probe(tx))
        .invoke_handler(move |invoke| {
            if matches!(
                invoke.message.command(),
                "plugin_list"
                    | "plugin_configure"
                    | "plugin_invoke"
                    | "hub_load_config"
                    | "hub_save_config"
                    | "finish_plugin_probe"
            ) {
                handler(invoke)
            } else {
                invoke.resolver.resolve(json!([]));
                true
            }
        })
        .setup(move |app| {
            WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
                .visible(false)
                .focused(false)
                .skip_taskbar(true)
                .data_directory(profile)
                .initialization_script(probe)
                .build()?;
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_secs(40)).await;
                handle.exit(1);
            });
            Ok(())
        })
        .build(context)
        .unwrap();
    let code = app.run_return(|_, _| {});
    let result = rx
        .try_recv()
        .unwrap_or_else(|_| format!("timeout, exit {code}"));
    let saved = std::fs::read_to_string(temp.join("config.json")).unwrap_or_default();
    assert_eq!(result, "PASS");
    assert!(saved.contains("demo-webview-rpc") && saved.contains("demo-webview-gateway"));
    let request = tauri::async_runtime::block_on(server).unwrap();
    assert!(!request.contains("demo-webview-rpc"));
}
