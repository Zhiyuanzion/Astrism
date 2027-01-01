//! Aureole's only persisted runtime state is the active turn, frozen prompt and trusted
//! summary coverage. Tool history and file-attribution events belong to their owners.
use super::*;
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Scope {
    pub project_id: String,
    pub worktree_id: String,
    pub view_id: String,
    pub cwd: String,
    pub branch: String,
    pub head: String,
}

include!("../../runtime/src/context_wire.rs");

fn current(config: &Path, sid: &str, scope: &Scope) -> Result<SessionLumenState, String> {
    let mut s = session(config, sid, &scope.cwd)?;
    if s.aster_checkpoint
        .as_ref()
        .and_then(|cp| cp.scope.as_ref())
        .is_some_and(|old| old.view_id != scope.view_id)
    {
        if let Some(snapshot) = s.aureole_prompt.as_mut() {
            snapshot.memo_layout = false;
        }
    }
    Ok(s)
}
fn snapshot(
    config: &Path,
    scope: &Scope,
    current: Option<&SessionLumenState>,
    budget: usize,
) -> Result<PromptSnapshot, String> {
    let p = if scope.cwd.trim().is_empty() {
        Project::default()
    } else {
        project(config, &scope.cwd)?
    };
    let mut status = String::new();
    let mut tasks = String::new();
    if !p.project_status.summary.is_empty() {
        status.push_str(&format!("\nLumen 项目摘要：{}", p.project_status.summary));
    }
    if let Some(s) = current {
        if !s.summary.is_empty() {
            status.push_str(&format!("\nLumen 会话摘要：{}", s.summary));
        }
    }
    for (scope, rows) in [
        ("项目", &p.user_requirements),
        (
            "会话",
            current.map(|s| &s.requirements).unwrap_or(&Vec::new()),
        ),
    ] {
        if !rows.is_empty() {
            tasks.push_str(&format!(
                "\nLumen {scope}需求：\n{}",
                requirement_lines(rows)
            ));
        }
    }
    Ok(PromptSnapshot {
        grouped: true,
        full: budget == usize::MAX,
        memo_layout: true,
        status,
        tasks,
        ..Default::default()
    })
}

pub async fn service(path: &Path, method: &str, p: &Value) -> Reply {
    let scope: Scope = decode(p["scope"].clone())?;
    let sid = text(p, "session_id");
    if method == "context.render" {
        let s = if sid.is_empty() {
            None
        } else {
            Some(current(path, sid, &scope)?)
        };
        let limit = p["limit"]
            .as_u64()
            .map(|v| v as usize)
            .unwrap_or(usize::MAX);
        return Ok(json!(snapshot(path, &scope, s.as_ref(), limit)?));
    }
    if method == "context.read" {
        return Ok(json!(current(path, sid, &scope)?));
    }
    let turn = text(p, "turn_id");
    if turn.is_empty() {
        return Err("缺少 Aureole 回合 ID".into());
    }
    let _l = io_lock(path)?;
    let mut s = current(path, sid, &scope)?;
    let op = text(p, "op");
    let cp = s.aster_checkpoint.get_or_insert_with(Checkpoint::default);
    if op == "begin" {
        cp.turn_id = turn.into();
        cp.phase = "running".into();
        cp.scope = Some(scope);
    } else {
        if op == "interrupt" && (cp.turn_id != turn || cp.phase != "running") {
            return Ok(Value::Null);
        }
        if cp.turn_id != turn {
            return Err("当前回合已变化，未覆盖新检查点".into());
        }
        match op {
            "interrupt" => cp.phase = "interrupted".into(),
            "end" => cp.phase = p["phase"].as_str().ok_or("Missing phase")?.into(),
            "prompt" => s.aureole_prompt = Some(decode(p["snapshot"].clone())?),
            "summary_covered" => {
                let summary = text(p, "summary");
                if cp.phase != "running" || summary.is_empty() || s.summary != summary {
                    return Err("Lumen 摘要已变化，保留未压缩历史".into());
                }
                let n = usize::try_from(p["summarized_turns"].as_u64().ok_or("Missing coverage")?)
                    .map_err(|e| e.to_string())?;
                s.summarized_turns = n;
                if n > s.dream_turns {
                    s.dream_turns = n;
                    s.last_turn.clear();
                }
            }
            _ => return Err(format!("Unknown checkpoint operation: {op}")),
        }
    }
    cp.updated_at_ms = now_ms();
    save_session_state_unlocked(path, &s)?;
    Ok(Value::Null)
}
