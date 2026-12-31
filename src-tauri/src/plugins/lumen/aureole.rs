//! Aureole's deterministic context checkpoint in the existing Lumen session file.
//! References point into the existing transcript; neither raw prompts nor tool
//! arguments/results are copied into Lumen. A checkpoint cannot grant authority.
use super::*;
use crate::commands::project_arch::features::{self, Scope};
use crate::models::HerdrTurn;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Checkpoint {
    pub scope: Option<Scope>,
    pub turn_id: String,
    pub goal_turn_id: String,
    pub plan_turn_id: String,
    pub plan_call_id: String,
    pub phase: String,
    pub in_flight: Option<ObservedTool>,
    pub last_failure: Option<ObservedTool>,
    pub recent: Vec<ObservedTool>,
    pub updated_at_ms: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct ObservedTool {
    pub turn_id: String,
    pub call_id: String,
    pub name: String,
    pub phase: String,
    pub path: Option<String>,
    pub exit_code: Option<i64>,
    pub output_id: Option<String>,
}

fn matching(s: &SessionLumenState, sid: &str, scope: &Scope) -> bool {
    s.session_id == sid && normalize_cwd(&s.cwd) == scope.cwd
        && s.aster_checkpoint.as_ref().is_none_or(|c|
            c.scope.as_ref().is_some_and(|old| old.view_id == scope.view_id))
}

/// Do not silently reuse a checkpoint or transcript from another directory,
/// branch or detached HEAD. A new session gives the user an explicit boundary.
pub(crate) fn checked_state(config: &Path, sid: &str, scope: &Scope) -> Result<SessionLumenState, String> {
    let _lock=io_lock(config)?;
    checked_state_unlocked(config,sid,scope)
}

fn checked_state_unlocked(config:&Path,sid:&str,scope:&Scope)->Result<SessionLumenState,String> {
    let path=session_file_path(config,sid).ok_or("无效的 Lumen 会话编号")?;
    let s=match fs::read(path) {
        Ok(raw) => serde_json::from_slice::<SessionLumenState>(&raw).map_err(|_|"Lumen 会话检查点无法解析；未载入旧上下文")?,
        Err(e) if e.kind()==std::io::ErrorKind::NotFound => SessionLumenState{
            session_id:sid.into(),cwd:scope.cwd.clone(),..Default::default()
        },
        Err(e)=>return Err(format!("读取 Lumen 会话状态失败：{e}")),
    };
    if !matching(&s,sid,scope) {
        return Err("Aureole 会话的项目、工作树或分支已变化；请开启新的 Aureole 会话，旧上下文未载入".into());
    }
    Ok(s)
}

/// Guard owns only checkpoint fields. Every update reloads the canonical
/// session under Lumen's existing IO lock to preserve concurrent user edits.
pub(crate) struct TurnCheckpoint {
    config: PathBuf,
    sid: String,
    scope: Scope,
    turn_id: String,
    limit: usize,
    finished: bool,
}

impl TurnCheckpoint {
    pub(crate) fn begin(config: &Path, sid: &str, scope: Scope, turn_id: &str,
        limit: usize, prior: &SessionLumenState, turns: &[HerdrTurn]) -> Result<Self, String> {
        let mut this = Self { config: config.to_owned(), sid: sid.to_owned(), scope,
            turn_id: turn_id.to_owned(), limit, finished: true };
        this.update(true, |cp, _| {
            // A short follow-up after interruption must not erase the original
            // task. Preserve the preceding task anchor while unfinished.
            if cp.goal_turn_id.is_empty() || (cp.phase == "reply_recorded"
                && !plan_pending(cp, turns)) {
                cp.goal_turn_id = turn_id.to_owned();
            }
            // A prior unavailable goal is not invented.
            if !turns.iter().any(|t| t.id == cp.goal_turn_id) {
                cp.goal_turn_id = turn_id.to_owned();
            }
            if let Some(mut inflight) = cp.in_flight.take() {
                inflight.phase = "unconfirmed".into();
                cp.last_failure = Some(inflight.clone());
                cp.recent.push(inflight);
            }
            if prior.aster_checkpoint.is_none() {
                cp.goal_turn_id = turn_id.to_owned();
            }
            cp.turn_id = turn_id.to_owned();
            cp.phase = "running".into();
        })?;
        this.finished = false;
        Ok(this)
    }
    fn update(&self, start: bool, f: impl FnOnce(&mut Checkpoint, &mut SessionLumenState)) -> Result<(), String> {
        let _lock = io_lock(&self.config)?;
        let mut s=checked_state_unlocked(&self.config,&self.sid,&self.scope)?;
        let mut cp = s.aster_checkpoint.take().unwrap_or_default();
        if !start && cp.turn_id != self.turn_id {
            return Err("Lumen 检查点已被另一个回合更新".into());
        }
        cp.scope = Some(self.scope.clone());
        f(&mut cp, &mut s);
        if cp.recent.len() > self.limit {
            cp.recent.drain(..cp.recent.len() - self.limit);
        }
        let now = now_ms();
        cp.updated_at_ms = now;
        s.updated_at_ms = now;
        s.aster_checkpoint = Some(cp);
        save_session_state_unlocked(&self.config, &s)
    }
    pub(crate) fn save_prompt(&self, snapshot: PromptSnapshot) -> Result<(), String> {
        self.update(false, |_, s| s.aureole_prompt = Some(snapshot))
    }

    pub(crate) fn tool_started(&self, id: &str, name: &str) -> Result<(), String> {
        // Do not retain arbitrary model-controlled names/arguments.
        let name = if name.len() <= 64 && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
            name.to_owned()
        } else { "unknown_tool".into() };
        self.update(false, |cp, _| cp.in_flight = Some(ObservedTool {
            turn_id: self.turn_id.clone(), call_id: id.to_owned(), name,
            phase: "running".into(), ..Default::default()
        }))
    }
    pub(crate) fn tool_finished(&self, id: &str, name: &str, success: bool,
        result: Option<&Value>, path: Option<String>) -> Result<(), String> {
        self.update(false, |cp, s| {
            let Some(mut op) = cp.in_flight.take().filter(|o| o.call_id == id) else { return };
            op.phase = if success { "returned" } else { "failed_or_not_executed" }.into();
            if name == "run_command" {
                op.exit_code = result.and_then(|v| v["exit_code"].as_i64());
                op.output_id = result.and_then(|v| v["output_id"].as_str())
                    .filter(|s| s.strip_prefix("cmd-").is_some_and(|n| n.bytes().all(|b|b.is_ascii_digit())))
                    .map(str::to_owned);
            }
            if name == "write_file" && success {
                // The path comes exclusively from the checked atomic write result,
                // never model-proposed arguments or failed/denied writes.
                op.path = path;
                if let Some(p) = &op.path {
                    if !s.files.contains(p) { s.files.push(p.clone()); }
                }
            }
            if name == "update_plan" && success {
                cp.plan_turn_id = format!("{}-assistant", self.turn_id);
                cp.plan_call_id = id.to_owned();
            }
            if !success {
                cp.last_failure = Some(op.clone());
            }
            // Dynamic schema loads do not represent project work.
            if !success || matches!(name,"write_file"|"run_command") {
                cp.recent.push(op);
            }
        })
    }
    pub(crate) fn suspend(&mut self) { self.finished = true; }
    pub(crate) fn finish(&mut self, phase: &str) -> Result<(), String> {
        self.update(false, |cp, _| {
            if let Some(mut op) = cp.in_flight.take() {
                op.phase = "unconfirmed".into();
                cp.last_failure = Some(op.clone());
                cp.recent.push(op);
            }
            cp.phase = phase.into();
        })?;
        self.finished = true;
        Ok(())
    }
}

/// A killed worker cannot run its checkpoint guard's destructor.
pub(crate) fn interrupt_worker(config:&Path,sid:&str, scope:&Scope,turn_id:&str) -> Result<(),String> {
    let _lock=io_lock(config)?;
    let mut state=checked_state_unlocked(config,sid,scope)?;
    let Some(cp)=state.aster_checkpoint.as_mut() else{return Ok(());};
    if cp.turn_id!=turn_id || cp.phase!="running" {return Ok(());}
    if let Some(mut op)=cp.in_flight.take() {
        op.phase="unconfirmed".into();
        cp.last_failure=Some(op.clone());
        cp.recent.push(op);
    }
    cp.phase="interrupted".into();
    cp.updated_at_ms=now_ms();
    state.updated_at_ms=cp.updated_at_ms;
    save_session_state_unlocked(config,&state)
}

impl Drop for TurnCheckpoint {
    fn drop(&mut self) {
        if !self.finished {
            // Cancellation can drop an await; a crash can leave "running".
            // Neither is evidence that a pending command/write succeeded.
            let _ = self.finish("interrupted");
        }
    }
}

fn plan(cp: &Checkpoint, turns: &[HerdrTurn]) -> Option<Value> {
    let t = turns.iter().find(|t| t.id == cp.plan_turn_id && t.role == "assistant")?;
    if !t.blocks.iter().any(|b| b.block_type == "tool_result" && !b.is_error
        && b.tool_use_id.as_deref() == Some(&cp.plan_call_id)) { return None; }
    let b = t.blocks.iter().find(|b| b.block_type == "tool_use" && b.tool_name.as_deref() == Some("update_plan")
        && b.tool_use_id.as_deref() == Some(&cp.plan_call_id))?;
    serde_json::from_str(b.input_preview.as_deref()?).ok()
}
fn plan_pending(cp: &Checkpoint, turns: &[HerdrTurn]) -> bool {
    plan(cp, turns).and_then(|p| p["steps"].as_array().cloned())
        .is_some_and(|steps| steps.iter().any(|s| s["status"] != "completed"))
}

fn goal(cp: &Checkpoint, turns: &[HerdrTurn]) -> Option<String> {
    let t = turns.iter().find(|t| t.id == cp.goal_turn_id && t.role == "user")?;
    Some(t.blocks.iter().filter(|b| b.block_type == "text")
        .filter_map(|b| b.text.as_deref()).collect::<Vec<_>>().join("\n"))
}
/// Append a whole bounded section; never slice serialized JSON or allow
/// one large section to consume the next section's reserved budget.
fn section(out: &mut String, heading: &str, data: &str, limit: usize) {
    let remaining = limit.saturating_sub(out.chars().count());
    let header = format!("\n{heading}\n");
    let available = remaining.saturating_sub(header.chars().count());
    if available < 8 || data.trim().is_empty() { return; }
    out.push_str(&header);
    out.push_str(&truncate_chars(data, available));
}

/// Frozen, rendered Lumen context. Runtime checkpoint and project/session
/// state continue to update independently of these three prompt blocks.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub(crate) struct PromptSnapshot {
    pub(crate) grouped: bool,
    pub(crate) full: bool,
    status: String,
    tasks: String,
    trail: String,
    pub history_start: Option<String>,
    pub excerpts: std::collections::BTreeMap<String, usize>,
}

impl PromptSnapshot {
    pub(crate) fn includes_summary(&self) -> bool {
        self.status.contains("会话摘要：")
    }

    /// Keep the complete snapshot on disk, and fit whole lines in the actual
    /// model budget. Prioritize current goals and requirements over old trail.
    pub(crate) fn layers(&self, limit: usize) -> [String; 3] {
        let mut layers = [String::new(), String::new(), String::new()];
        let mut remaining = limit;
        let mut omitted = false;
        for (i, source) in [(1, &self.tasks), (0, &self.status), (2, &self.trail)] {
            for line in source.split_inclusive('\n') {
                let n = line.chars().count();
                if n > remaining {
                    omitted = true;
                    continue;
                }
                remaining -= n;
                layers[i].push_str(line);
            }
        }
        if omitted {
            let note = "\nLumen 部分条目未装入模型窗口，按需调用 lumen_get_state 查看完整记录。";
            // Reserve space for the readback affordance, not partial entries.
            while remaining < note.chars().count() && !layers[2].is_empty() {
                let end = layers[2].trim_end_matches('\n').rfind('\n').map_or(0, |i| i+1);
                remaining += layers[2][end..].chars().count();
                layers[2].truncate(end);
            }
            if remaining >= note.chars().count() { layers[2].push_str(note); }
        }
        layers
    }

    pub(crate) fn legacy_layers(&self, limit: usize) -> [String; 3] {
        let mut layers = [self.status.clone(), self.tasks.clone(), self.trail.clone()];
        let total: usize = layers.iter().map(|s| s.chars().count()).sum();
        if total > limit {
            for layer in &mut layers {
                let share = limit.saturating_mul(layer.chars().count()) / total;
                *layer = truncate_chars(layer, share);
            }
        }
        layers
    }
}

fn field(lines: &mut Vec<String>, label: &str, value: &str) {
    if !value.trim().is_empty() { lines.push(format!("{label}：{}", value.trim())); }
}

fn active_work(lines: &mut Vec<String>, label: &str, work: &ActiveWork) {
    field(lines, &format!("{label}下一步"), &work.next_action);
    field(lines, &format!("{label}等待"), &work.waiting_on);
    field(lines, &format!("{label}关键标识"), &work.key_identifiers.join("、"));
}

fn trail_lines(lines: &mut Vec<String>, entries: &[WorkTrailEvent]) {
    for event in entries {
        let detail = event.detail.trim();
        lines.push(if detail.is_empty() { event.title.clone() }
            else { format!("{}：{detail}", event.title) });
    }
}

/// Build three blocks from the existing Lumen state, only when a new prompt
/// snapshot is needed. No live status injection or extra model call.
pub(crate) fn context(config: &Path, scope: &Scope, sid: &str, current: Option<&SessionLumenState>,
    turns: &[HerdrTurn], prompt: &str, budget: usize) -> PromptSnapshot {
    let mut out = PromptSnapshot { grouped: true, full: budget == usize::MAX, ..Default::default() };
    let mut status = Vec::new();
    let mut tasks = Vec::new();
    let mut trail = Vec::new();
    if let Some(s) = current {
        field(&mut status, "会话摘要", &s.summary);
        field(&mut tasks, "会话目标", &s.goal);
        active_work(&mut tasks, "会话", &s.active_work);
        for r in s.requirements.iter().filter(|r| r.status != "done") {
            tasks.push(format!("会话需求 {} [{}] {} {}", r.id, r.status, r.title, r.detail));
        }
        if let Some(cp) = &s.aster_checkpoint {
            if cp.goal_turn_id != cp.turn_id || cp.phase != "running" {
                if let Some(text) = goal(cp, turns) {
                    field(&mut tasks, "此前用户目标", &text);
                }
            }
            if let Some(p) = plan(cp, turns) {
                for v in p["steps"].as_array().into_iter().flatten() {
                    tasks.push(format!("计划 [{}] {}", v["status"].as_str().unwrap_or("?"),
                        v["step"].as_str().unwrap_or_default()));
                }
            }
            if let Some(op) = cp.in_flight.as_ref().or(cp.last_failure.as_ref()) {
                trail.push(format!("历史未确认/失败：{} ({})", op.name, op.phase));
            }
            for op in cp.recent.iter().rev() {
                if let Some(path) = &op.path { trail.push(format!("已观察到写入：{path}")); }
                if let Some(code) = op.exit_code {
                    trail.push(format!("命令退出码：{code}（不代表任务通过）"));
                }
            }
        }
        trail_lines(&mut trail, &s.trail);
    }
    let links = features::session_feature_links(config, scope, sid).unwrap_or_default();
    let project = load_project_state(config, &scope.cwd);
    if normalize_cwd(&project.cwd) == scope.cwd {
        field(&mut status, "项目摘要", &project.project_status.summary);
        field(&mut status, "分支", &project.project_status.branch);
        if !project.project_status.dirty_files.is_empty() {
            status.push(format!("未提交文件：{} 个", project.project_status.dirty_files.len()));
        }
        active_work(&mut tasks, "项目", &project.active_work);
        let query = prompt.to_lowercase();
        let linked = |id: &str| links.iter().any(|(_,_,ids)| ids.iter().any(|v| v == id));
        let mut reqs: Vec<_> = project.user_requirements.iter().filter(|r| r.status != "done").collect();
        reqs.sort_by_key(|r| (!linked(&r.id), !query.contains(&r.title.to_lowercase()), std::cmp::Reverse(r.updated_at_ms)));
        for r in reqs {
            tasks.push(format!("项目需求 {} [{}] {} {}", r.id, r.status, r.title, r.detail));
        }
        trail_lines(&mut trail, &project.work_trail);
    }
    let linked = links.iter().map(|(id, title, _)| format!("{id} {title}")).collect::<Vec<_>>().join("、");
    field(&mut status, "Iris 关联功能", &linked);
    section(&mut out.status, "Lumen 现状（快照）", &status.join("\n"), budget);
    section(&mut out.tasks, "Lumen 任务（快照）", &tasks.join("\n"), budget);
    section(&mut out.trail, "Lumen 轨迹（已记录的历史信息）", &trail.join("\n"), budget);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agent_updates_render_into_three_frozen_lumen_blocks() {
        let dir = tempfile::tempdir().unwrap();
        let cwd = std::fs::canonicalize(dir.path()).unwrap();
        let scope = features::scope(&cwd);
        let config = dir.path().join("config.json");
        let sid = "chat-native-lumen";
        apply_agent_update(&config, &serde_json::json!({
            "scope":"session", "session_id":sid, "cwd":scope.cwd,
            "summary":"Current verified state", "goal":"Finish build",
            "active_work":{"next_action":"Run tests","waiting_on":"CI","key_identifiers":["PR 42"]},
            "trail_entry":{"title":"Build completed","detail":"Exit code 0"}
        }), DEFAULT_MAX_TRAIL_ITEMS).unwrap();
        let state = load_session_state(&config, sid, &scope.cwd);
        assert_eq!(state.active_work.next_action, "Run tests");
        let snapshot = context(&config, &scope, sid, Some(&state), &[], "", 1500);
        let [status, tasks, trail] = snapshot.layers(1500);
        assert!(status.contains("Current verified state"));
        assert!(tasks.contains("Finish build") && tasks.contains("Run tests") && tasks.contains("PR 42"));
        assert!(trail.contains("Build completed") && trail.contains("Exit code 0"));
        apply_agent_update(&config, &serde_json::json!({
            "scope":"session", "session_id":sid,"cwd":scope.cwd,
            "active_work":{"waiting_on":""}
        }), DEFAULT_MAX_TRAIL_ITEMS).unwrap();
        assert!(load_session_state(&config, sid, &scope.cwd).active_work.waiting_on.is_empty());
        assert_eq!(snapshot.layers(1500), [status,tasks,trail]);
    }
}
