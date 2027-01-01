use super::*;
/// Invalidate project architecture on observed filesystem changes, not tool intent.
pub(crate) fn file_changed(state: &AppState, cwd: &str, sid: &str, path: &str) {
    if let Some(owner) = state.package_registry.get("lumen") {
        if let Err(err) = owner.call_sync("service", json!({"service":"lifecycle","params":{
            "event":"FileWritten","cwd":cwd,"session_id":sid,"result":path
        }})) {
            eprintln!("Lumen architecture invalidation: {err}");
        }
    }
}
