//! A read-only inventory of authorized transcript sources. Plugins receive opaque
//! references to listed sessions, never a command for opening arbitrary paths.
use crate::{
    commands::{aureole_agent, transcripts},
    models::AppState,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex},
};

#[derive(Clone)]
enum Source {
    Native(String),
    External(PathBuf),
}
type Index = HashMap<PathBuf, HashMap<String, Source>>;
static INDEX: LazyLock<Mutex<Index>> = LazyLock::new(Mutex::default);
fn key(kind: &str, id: &str) -> String {
    let mut h = Sha256::new();
    h.update(kind.as_bytes());
    h.update([0]);
    h.update(id.as_bytes());
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}
pub(super) async fn dispatch(state: &AppState, method: &str, p: &Value) -> Result<Value, String> {
    let cfg = state.config_path.clone();
    match method {
        "transcript.list" => {
            let native_only = p["nativeOnly"] == true;
            let mut native = state.agent_sessions.read().await.clone();
            tokio::task::spawn_blocking(move||{
                let mut refs=HashMap::new();let mut items=Vec::new();
                let mut seen=HashSet::new();
                if let Some(parent)=cfg.parent(){
                    let tui=parent.join("tui_sessions");if tui.is_dir(){native.extend(aureole_agent::tui::sessions(&tui)?);}
                }
                for s in native.into_iter().filter(|s|aureole_agent::is_native(&s.agent)&&seen.insert(s.id.clone())){
                    let Some(ms)=aureole_agent::transcript_modified_ms(&cfg,&s.id)else{continue};
                    let id=key("native",&s.id);refs.insert(id.clone(),Source::Native(s.id));
                    items.push(json!({"id":id,"agent":s.agent,"title":s.title,"cwd":s.cwd,"updated_ms":ms,"native":true}));
                }
                for s in if native_only{vec![]}else{transcripts::list_history_sessions(None,0)} {
                    // Native transcripts from the panel and TUI were already listed from their owner.
                    if aureole_agent::is_native(&s.agent){continue}
                    let id=key("cli",&s.path);if refs.contains_key(&id){continue}
                    refs.insert(id.clone(),Source::External(Path::new(&s.path).to_owned()));
                    items.push(json!({"id":id,"agent":s.agent,"title":s.title,"cwd":s.cwd,"updated_ms":s.updated_at,"native":false}));
                }
                let mut index=INDEX.lock().map_err(|e|e.to_string())?;
                let slot=index.entry(cfg).or_default();
                if native_only { slot.retain(|_, source| matches!(source, Source::External(_))); } else { slot.clear(); }
                slot.extend(refs);
                Ok(Value::Array(items))
            }).await.map_err(|e|e.to_string())?
        }
        "transcript.read" => {
            let id = p["id"].as_str().ok_or("Missing transcript reference")?;
            let source = INDEX
                .lock()
                .map_err(|e| e.to_string())?
                .get(&cfg)
                .and_then(|r| r.get(id))
                .cloned()
                .ok_or("Transcript reference expired or not listed")?;
            tokio::task::spawn_blocking(move || match source {
                Source::Native(sid) => {
                    Ok(json!({"turns":aureole_agent::load(&cfg,&sid)?,"byte_clipped":false}))
                }
                Source::External(path) => {
                    let (transcript, page) = transcripts::load_session_path(&path, None, None)
                        .ok_or("Transcript unavailable")?;
                    Ok(json!({"turns":transcript.detail.turns,"byte_clipped":page.byte_clipped}))
                }
            })
            .await
            .map_err(|e| e.to_string())?
        }
        _ => Err("Unknown transcript method".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::herdr::AgentChatSession;
    #[tokio::test]
    async fn panel_and_tui_transcripts_can_be_discovered_and_read_by_reference() {
        let (dir, state) = crate::regression_tests::test_state();
        let root = dir.path();
        let panel = AgentChatSession {
            id: "chat-native-fixture".into(),
            agent: "native".into(),
            cwd: root.to_string_lossy().into_owned(),
            title: "Panel".into(),
            ..Default::default()
        };
        let tui = AgentChatSession {
            id: "chat-tui-fixture".into(),
            title: "TUI".into(),
            ..panel.clone()
        };
        std::fs::create_dir_all(root.join("tui_sessions")).unwrap();
        std::fs::create_dir_all(root.join("native_sessions")).unwrap();
        std::fs::write(
            root.join("tui_sessions").join(format!("{}.json", tui.id)),
            serde_json::to_vec(&tui).unwrap(),
        )
        .unwrap();
        for s in [&tui, &panel] {
            std::fs::write(root.join("native_sessions").join(format!("{}.json",s.id)),serde_json::to_vec(&json!([{"id":"u","role":"user","blocks":[{"block_type":"text","text":s.title,"is_error":false}]}])).unwrap()).unwrap();
        }
        state.agent_sessions.write().await.push(panel);
        let rows = dispatch(&state, "transcript.list", &json!({"nativeOnly":true}))
            .await
            .unwrap();
        let rows = rows.as_array().unwrap();
        assert_eq!(rows.len(), 2);
        for row in rows {
            let data = dispatch(&state, "transcript.read", &json!({"id":row["id"]}))
                .await
                .unwrap();
            assert_eq!(data["turns"][0]["blocks"][0]["text"], row["title"]);
        }
    }
}
