//! Managed-turn integration only. The downloaded Trail backend owns the watcher and the store.
pub(crate) mod provenance;
use crate::{commands::herdr::AgentChatSession,models::AppState};
use astrism_plugin_host::Registration;
use serde_json::{json,Value};
use std::sync::Arc;
use tauri::{AppHandle,Manager};
pub(crate) struct TurnWatch { owner:Arc<Registration>, id:Option<u64> }
impl TurnWatch {
    pub(crate) async fn start(app:&AppHandle,session:&AgentChatSession)->Option<Self>{
        let owner=app.state::<AppState>().package_registry.get("trail")?;
        let out=owner.call("service",json!({"service":"watch_start","params":{"cwd":session.cwd,"session_id":session.id,"agent":session.agent}})).await.ok()?;
        Some(Self{owner,id:Some(out.as_u64()?)})
    }
    pub(crate) async fn finish(mut self)->Vec<Value>{
        let result=self.owner.call("service",json!({"service":"watch_finish","params":{"watch_id":self.id}})).await;
        self.id=None;
        result.ok().and_then(|v|v.as_array().cloned()).unwrap_or_default()
    }
}
impl Drop for TurnWatch{
    fn drop(&mut self){if let Some(id)=self.id.take(){self.owner.notify("service",json!({"service":"watch_finish","params":{"watch_id":id}}));}}
}
