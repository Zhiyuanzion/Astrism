use super::*;
pub const AUREOLE_COMPACTED: &str = "AureoleCompacted";
pub fn on_lifecycle_hook(
    app: &AppHandle,
    event: &str,
    sid: &str,
    agent: &str,
    cwd: &str,
    tool: &str,
    result: &str,
) {
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    let Some(reg) = state.package_registry.get("lumen") else {
        return;
    };
    let p = json!({"event":event,"session_id":sid,"agent":agent,"cwd":cwd,"tool":tool,"result":result,"native":crate::commands::agents::adapter_for(agent).in_process_runtime()});
    tauri::async_runtime::spawn(async move {
        if let Err(err) = reg
            .call("service", json!({"service":"lifecycle","params":p}))
            .await
        {
            eprintln!("Lumen lifecycle: {err}");
        }
    });
}
