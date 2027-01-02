//! Desktop LSP UI adapter.
use serde_json::{json,Value};
use std::path::PathBuf;
use aureole_core::{command::command_cwd,lsp::query_document};
pub(crate) use aureole_core::lsp::{normalize_config,in_path,definition,available,query};
/// Stella's diagnostic uses the same launcher discovery and initialize
/// request as the project's one-click LSP configuration interface.
pub(crate) async fn inspect_status(
    state: &crate::models::AppState,
    root: PathBuf,
    probe_extension: Option<String>,
) -> Result<Value, String> {
    let config = state.config.read().await.plugins.agent_config("native").setting_str("lsp_servers").to_string();
    let scan_root = root.clone();
    let scan_config = config.clone();
    let report = tokio::task::spawn_blocking(move || aureole_core::lsp::discovery::report(&scan_root, &scan_config))
        .await.map_err(|e| e.to_string())??;
    let mut result = json!({
        "project": command_cwd(&root.to_string_lossy()),
        "rows": report["rows"],
        "other": report["other"],
        "partial": report["partial"],
    });
    if let Some(ext) = probe_extension.filter(|s| !s.trim().is_empty()) {
        let cwd = root.to_str().ok_or("无效的工作目录")?;
        let extension = ext.trim().trim_start_matches('.');
        let probe = aureole_core::lsp::initialize(cwd,&config,extension).await;
        result["probe"] = match probe {
            Ok(value) => json!({"extension": extension, "result": value}),
            Err(err) => json!({"extension": extension, "error": err}),
        };
    }
    Ok(result)
}

#[tauri::command]
pub async fn project_lsp_discover(state: tauri::State<'_,crate::models::AppState>,token:String)->Result<Value,String>{
    let config=state.config.read().await.plugins.agent_config("native").setting_str("lsp_servers").to_string();
    tokio::task::spawn_blocking(move||{
        let root=crate::commands::project_files::project_path(&token,"")?;
        aureole_core::lsp::discovery::report(&root,&config)
    }).await.map_err(|e|e.to_string())?
}

#[tauri::command]
pub async fn project_lsp_query(state: tauri::State<'_,crate::models::AppState>,token:String,mut args:Value)->Result<Value,String>{
    let config=state.config.read().await.plugins.agent_config("native").setting_str("lsp_servers").to_string();
    let root=crate::commands::project_files::project_path(&token,"")?;
    let cwd=root.to_str().ok_or("无效的工作目录")?;
    if args["operation"]=="initialize" {
        let ext=args["extension"].as_str().ok_or("缺少扩展名")?;
        return aureole_core::lsp::initialize(cwd,&config,ext).await;
    }
    let relative=args["path"].as_str().ok_or("请指定源码文件")?;
    let path=crate::commands::project_files::project_path(&token,relative)?;
    if !path.is_file(){return Err("请选择项目内的源码文件".into());}
    let buffer=args.as_object_mut().and_then(|obj|obj.remove("text")).and_then(|value|match value {
        Value::String(s)=>Some(s),_=>None,
    });
    query_document(cwd,&config,args,buffer).await
}
