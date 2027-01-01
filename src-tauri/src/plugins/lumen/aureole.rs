//! Aureole owns how to trim/replay model messages. The installed Lumen package owns checkpoint storage.
use super::*;
use crate::commands::project_arch::features::Scope;
use astrism_plugin_host::Registration;
use std::sync::Arc;
include!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../packages/runtime/src/context_wire.rs"
));
fn current(state: &AppState) -> Result<Arc<Registration>, String> {
    state
        .package_registry
        .get("lumen")
        .ok_or_else(|| "Lumen 已停用".into())
}
fn request(r: &Arc<Registration>, name: &str, p: Value) -> Result<Value, String> {
    r.call_sync("service", json!({"service":name,"params":p}))
}
pub(crate) fn checked_state(
    state: &AppState,
    sid: &str,
    scope: &Scope,
) -> Result<SessionLumenState, String> {
    serde_json::from_value(request(
        &current(state)?,
        "context.read",
        json!({"scope":scope,"session_id":sid}),
    )?)
    .map_err(|e| e.to_string())
}
pub(crate) fn context(
    state: &AppState,
    scope: &Scope,
    sid: &str,
    prompt: &str,
    limit: usize,
) -> Result<PromptSnapshot, String> {
    serde_json::from_value(request(
        &current(state)?,
        "context.render",
        json!({"scope":scope,"session_id":sid,"prompt":prompt,"limit":limit}),
    )?)
    .map_err(|e| e.to_string())
}
pub(crate) fn interrupt_worker(
    reg: &Arc<Registration>,
    sid: &str,
    scope: &Scope,
    turn: &str,
) -> Result<(), String> {
    request(
        reg,
        "checkpoint",
        json!({"op":"interrupt","session_id":sid,"scope":scope,"turn_id":turn}),
    )
    .map(|_| ())
}
pub(crate) struct TurnCheckpoint {
    reg: Arc<Registration>,
    common: Value,
    finished: bool,
}
impl TurnCheckpoint {
    pub(crate) fn begin(
        state: &AppState,
        sid: &str,
        scope: Scope,
        id: &str,
        limit: usize,
    ) -> Result<Self, String> {
        let mut t = Self {
            reg: current(state)?,
            common: json!({"session_id":sid,"scope":scope,"turn_id":id,"limit":limit}),
            finished: true,
        };
        t.send(json!({"op":"begin"}))?;
        t.finished = false;
        Ok(t)
    }
    fn send(&self, extra: Value) -> Result<(), String> {
        let mut p = self.common.clone();
        p.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        request(&self.reg, "checkpoint", p).map(|_| ())
    }
    pub(crate) fn save_prompt(&self, s: PromptSnapshot) -> Result<(), String> {
        self.send(json!({"op":"prompt","snapshot":s}))
    }
    pub(crate) fn tool_started(&self, id: &str, name: &str) -> Result<(), String> {
        self.send(json!({"op":"started","id":id,"name":name}))
    }
    pub(crate) fn tool_finished(
        &self,
        id: &str,
        name: &str,
        success: bool,
        result: Option<&Value>,
        path: Option<String>,
    ) -> Result<(), String> {
        let observation =
            result.map(|r| json!({"exit_code":r["exit_code"],"output_id":r["output_id"]}));
        self.send(json!({"op":"finished","id":id,"name":name,"success":success,"result":observation,"path":path}))
    }
    pub(crate) fn suspend(&mut self) {
        self.finished = true;
    }
    pub(crate) fn finish(&mut self, phase: &str) -> Result<(), String> {
        self.send(json!({"op":"end","phase":phase}))?;
        self.finished = true;
        Ok(())
    }
}
impl Drop for TurnCheckpoint {
    fn drop(&mut self) {
        if !self.finished {
            let _ = self.send(json!({"op":"interrupt"}));
        }
    }
}
