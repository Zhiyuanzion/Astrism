//! Stella is a global coordinator. Owns its conversation, profile and plans;
//! installed providers and project tools are resolved for each new request.
use astrism_collaboration::{
    store::{edit_state, update_state, write_atomic},
    *,
};
use astrism_runtime::{emit, host, host_stream, Reply};
use serde_json::{json, Value};
mod interruption;
mod missions;
mod profile;
mod prompt;
mod turn;
use missions::*;
use profile::*;
fn target_agent(target: &str, fallback: &str) -> String {
    let key = if target.trim().is_empty() {
        fallback
    } else {
        target
    };
    agents::agent_name(key)
}
async fn memory_changed(store: &Store, change: Value) -> Result<(), String> {
    // Build the derivative from the latest transaction, not a stale snapshot.
    {
        let tx = store.transaction()?;
        sync_memory_md(&orchestrator_docs_dir(&store.path), &tx.current.memories)?;
    }
    // Mirage is optional; Stella's own data is authoritative when it is absent.
    let _ = service("mirage", "stella.memory", change).await;
    Ok(())
}

#[tokio::main]
async fn main() {
    astrism_runtime::run(handle).await
}
async fn handle(method: String, r: Value) -> Reply {
    if method == "initialize" {
        initialize(&r)?;
        return Ok(Value::Null);
    }
    let s = state()?;
    if method == "activate" {
        static ACTIVATED: tokio::sync::OnceCell<()> = tokio::sync::OnceCell::const_new();
        ACTIVATED
            .get_or_try_init(|| async {
                let mut tx = s.transaction()?;
                let mut current=tx.current.clone();
                migrate_chief_avatar(&mut current);
                tx.commit(&current)?;
                ensure_orchestrator_docs_seeded(&orchestrator_docs_dir(&s.path), &tx.current)?;
                drop(tx);
                if s.desktop {
                    missions::recover_interrupted(s).await?;
                    missions::start_scheduler(s);
                }
                Ok::<(), String>(())
            })
            .await?;
        return Ok(Value::Null);
    }
    if method == "service" {
        return match r["service"].as_str() {
            Some("collaboration.snapshot") => snapshot(s, &r["params"]),
            Some("memory.document") => {
                let markdown: String = arg(&r["params"], "markdown")?;
                let tx = s.transaction()?;
                let dir = orchestrator_docs_dir(&s.path);
                ensure_orchestrator_docs_seeded(&dir, &tx.current)?;
                write_atomic(&dir.join("MEMORY.md"), markdown.as_bytes())
                    .map_err(|e| e.to_string())?;
                Ok(Value::Null)
            }
            Some("memory.manage") => missions::manage_memory(s, r["params"].clone()).await,
            Some("memory.recall") => missions::recall(s, &r["params"]).await,
            _ => Err("未知 Stella 服务".into()),
        };
    }
    if method != "command" {
        return Err(format!("未知 Stella 方法：{method}"));
    }
    let p = &r["params"];
    match r["command"].as_str().unwrap_or("") {
        "stella_load_state" => return reply(s.read()?),
        "stella_ask_brain" => return turn::ask(s, p).await,
        "stella_interrupt_brain" => {
            return reply(interruption::stella_interrupt_brain(arg(p, "turnId")?))
        }
        "stella_read_docs" | "stella_write_doc" => {
            let tx = s.transaction()?;
            let dir = orchestrator_docs_dir(&s.path);
            if r["command"] == "stella_write_doc" {
                let name: String = arg(p, "docName")?;
                if !matches!(
                    name.as_str(),
                    "SOUL.md" | "AGENTS.md" | "USER.md" | "MEMORY.md"
                ) {
                    return Err(format!("未知 Stella 文档：{name}"));
                }
                let contents: String = arg(p, "content")?;
                write_atomic(&dir.join(name), contents.as_bytes()).map_err(|e| e.to_string())?;
            }
            return reply(ensure_orchestrator_docs_seeded(&dir, &tx.current)?);
        }
        "stella_update_profile" => {
            edit_state(s, |st| {
                let name: String = arg(p, "name")?;
                if name.trim().is_empty() {
                    return Err("Stella 名称不能为空".into());
                }
                st.chief_name = name.trim().into();
                if let Some(v) = p["avatar"].as_str() {
                    st.chief_avatar = v.trim().into();
                }
                Ok(())
            })
            .await?
        }
        "stella_set_brain" => {
            edit_state(s, |st| {
                if let Some(v) = p["brainModel"].as_str() {
                    st.brain_model = v.trim().into();
                    if v.trim().is_empty() {
                        st.brain_reasoning_effort = None;
                    }
                }
                if p["brainReasoningEffort"].is_string() {
                    st.brain_reasoning_effort = opt_str(p, "brainReasoningEffort");
                }
                if let Some(v) = p["brainMode"].as_str() {
                    st.brain_mode = if v.eq_ignore_ascii_case("chat") {
                        "chat"
                    } else {
                        "work"
                    }
                    .into();
                }
                if let Some(v) = opt_str(p, "brainAgent") {
                    st.brain_agent = v;
                }
                if p["brainTerminalId"].is_string() {
                    st.brain_terminal_id = opt_str(p, "brainTerminalId");
                }
                Ok(())
            })
            .await?
        }
        "stella_clear_chat" => {
            edit_state(s, |st| {
                st.messages.clear();
                Ok(())
            })
            .await?
        }
        "stella_add_memory" => {
            stella_add_memory(s, arg(p, "tag")?, arg(p, "content")?, arg(p, "pinned")?).await?
        }
        "stella_delete_memory" => stella_delete_memory(s, arg(p, "id")?).await?,
        "stella_clear_memories" => stella_clear_memories(s).await?,
        "stella_toggle_memory_pin" => stella_toggle_memory_pin(s, arg(p, "id")?).await?,
        "stella_upsert_schedule" => {
            stella_upsert_schedule(
                s,
                arg(p, "id")?,
                arg(p, "name")?,
                arg(p, "kind")?,
                arg(p, "target")?,
                arg(p, "payload")?,
                arg(p, "intervalMinutes")?,
                arg(p, "enabled")?,
            )
            .await?
        }
        "stella_delete_schedule" => stella_delete_schedule(s, arg(p, "id")?).await?,
        "stella_toggle_schedule" => {
            stella_toggle_schedule(s, arg(p, "id")?, arg(p, "enabled")?).await?
        }
        "stella_run_schedule_now" => run_schedule(s, &arg::<String>(p, "id")?, true).await?,
        "stella_dispatch_plan" => {
            dispatch(s, &arg::<String>(p, "messageId")?, arg(p, "plan")?).await?
        }
        "stella_cancel_plan" => stella_cancel_plan(s, arg(p, "messageId")?).await?,
        c => return Err(format!("未知 Stella 命令：{c}")),
    };
    reply(s.emit_update()?)
}
