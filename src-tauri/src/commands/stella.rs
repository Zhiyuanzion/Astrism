//! Shared desktop tools and a read-only view of the active collaboration package.
pub mod tools;
use crate::models::{AppState,StellaState};
use serde_json::json;
/// Read through the active collaboration package, including in Aureole's own
/// process. Never republish a startup cache over the package-owned state.
pub(crate) async fn collaboration_snapshot(state:&AppState,fields:&[&str])->Result<StellaState,String>{
    if let Some(owner) = state.package_registry.service("collaboration.snapshot") {
        let result=owner.call("service",json!({"service":"collaboration.snapshot","params":{"fields":fields}})).await?;
        return serde_json::from_value(result).map_err(|e|format!("读取协作快照失败: {e}"));
    }
    Ok(StellaState::default())
}

/// Optional display/model defaults should not make the core unusable when no
/// provider is available; callers with a required read propagate the error.
pub(crate) async fn optional_snapshot(state:&AppState,fields:&[&str])->StellaState{
    match collaboration_snapshot(state,fields).await{
        Ok(snapshot)=>snapshot,
        Err(e)=>{eprintln!("协作快照不可用: {e}");StellaState::default()}
    }
}
