//! Backend integration for structured, completed edits. The package owns matching and persistence.
use crate::models::AppState;
use astrism_plugin_host::Registration;
use serde_json::{json,Value};
use std::{path::Path,sync::Arc};
pub(crate) type Owner=Arc<Registration>;
pub(crate) fn owner(state:&AppState)->Option<Owner>{state.package_registry.get("trail")}
pub(crate) fn enabled(state:&AppState)->bool{owner(state).is_some()}
fn service(owner:&Owner,name:&str,params:Value)->Option<Value>{
    match owner.call_sync("service",json!({"service":name,"params":params})) {
        Ok(v)=>Some(v), Err(err)=>{eprintln!("Trail {name}: {err}");None}
    }
}
fn hashes(owner:&Owner,name:&str,p:Value)->Vec<String>{
    service(owner,name,p).and_then(|v|serde_json::from_value(v).ok()).unwrap_or_default()
}
pub(crate) fn text_hunks(owner:&Owner,before:&str,after:&str)->Vec<String>{hashes(owner,"text_hunks",json!({"before":before,"after":after}))}
pub(crate) fn fingerprints(owner:&Owner,diff:&str)->Vec<String>{hashes(owner,"fingerprints",json!({"diff":diff}))}
pub(crate) fn project_events(state:&AppState,cwd:&Path,session:Option<&str>)->Value{
    owner(state).and_then(|r|service(&r,"project_events",json!({"cwd":cwd,"session_id":session}))).unwrap_or_else(||json!([]))
}
pub(crate) fn review(owner:Option<&Owner>,cwd:&Path,path:&str,diff:&str)->Value{
    owner.and_then(|r|service(r,"review",json!({"cwd":cwd,"path":path,"diff":diff}))).unwrap_or_else(||json!([]))
}
pub(crate) fn record(state:&AppState,cwd:&str,path:&str,agent:&str,actual:Option<String>,requested:Option<String>,session:&str,turn:Option<String>,tool:&str,hunks:Vec<String>,evidence:&str)->Option<Value>{
    service(&owner(state)?,"record",json!({"cwd":cwd,"path":path,"agent":agent,"actual_model":actual,"requested_model":requested,"session_id":session,"turn_id":turn,"tool_id":tool,"hunks":hunks,"evidence":evidence})).filter(|v|!v.is_null())
}

pub(crate) fn adapter_completion(state:&AppState,session:&crate::commands::herdr::AgentChatSession,raw:&mut Value){
    let Some(owner)=owner(state)else{return};
    let Some(tool)=raw["toolCallId"].as_str() else{return};
    let c=&raw["attributionContext"];
    let Some(files)=service(&owner,"record_changes",json!({"files":raw["files"],"session_id":session.id,"cwd":session.cwd,"agent":session.agent,
        "tool_id":tool,"turn_id":c["turn"],"actual_model":c["model"],"requested_model":c["requestedModel"].as_str().or(session.model.as_deref())})) else{return};
    if files.is_array() {raw["args"]["files"]=files.clone();raw["files"]=files;}
}
