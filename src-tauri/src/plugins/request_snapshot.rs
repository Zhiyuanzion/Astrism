//! Negotiate the optional logical request snapshot before a remote worker runs.
//! Complete on the same package generation only after the turn succeeds.
use crate::models::AppState;
use astrism_plugin_host::Registration;
use serde_json::{json, Value};
use std::sync::Arc;
pub(crate) struct Ticket {
    reg: Arc<Registration>,
    agent: String,
    session: String,
}
pub(crate) async fn begin(s: &AppState, agent: &str, session: &str) -> Option<Ticket> {
    let reg = s.package_registry.service("request.snapshot")?;
    let ok=reg.call("service",json!({"service":"request.snapshot","params":{"op":"begin","session_id":session,"agent":agent}})).await.ok()?;
    (ok == true).then(|| Ticket {
        reg,
        agent: agent.into(),
        session: session.into(),
    })
}
impl Ticket {
    pub(crate) async fn complete(self, context: Value) {
        let _=self.reg.call("service",json!({"service":"request.snapshot","params":{"op":"complete","session_id":self.session,"agent":self.agent,"context":context}})).await;
    }
}
