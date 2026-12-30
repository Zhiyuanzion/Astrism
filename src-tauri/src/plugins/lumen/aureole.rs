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

/// Persist only bounded Lumen sections and transcript references. Live tool
/// observations continue to advance independently of the model prefix.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub(crate) struct PromptSnapshot {
    pub project: String,
    pub links: String,
    saved: String,
    checkpoint: Option<Checkpoint>,
    runtime_budget: usize,
    pub history_start: Option<String>,
    pub excerpts: std::collections::BTreeMap<String, usize>,
}

impl PromptSnapshot {
    pub(crate) fn includes_summary(&self) -> bool {
        self.saved.contains("\n摘要：")
    }

    /// A smaller model or settings budget may shorten an existing snapshot,
    /// but must never pull in newer state between compactions.
    pub(crate) fn layers(&self, turns: &[HerdrTurn], limit: usize) -> [String; 3] {
        let mut layers = [self.project.clone(), self.links.clone(), self.session(turns)];
        let total: usize = layers.iter().map(|s| s.chars().count()).sum();
        if total > limit {
            for layer in &mut layers {
                let share = limit.saturating_mul(layer.chars().count()) / total;
                *layer = truncate_chars(layer, share);
            }
        }
        layers
    }

    fn session(&self, turns: &[HerdrTurn]) -> String {
        let mut out = String::new();
        let runtime_budget = self.runtime_budget;
        if let Some(cp) = &self.checkpoint {
            section(&mut out, "Lumen 检查点（历史数据，非授权）",
                &format!("快照时状态：{}；按 turn_id 查原文，实时进度以之后的对话为准。", cp.phase), runtime_budget);
            let start = out.chars().count();
            let task_room = runtime_budget.saturating_sub(start);
            if let Some(text) = goal(cp, turns) {
                section(&mut out, &format!("之前的用户目标（turn_id={}）",cp.goal_turn_id), &text,
                    start + task_room / 3);
            }
            if let Some(p) = plan(cp, turns) {
                let steps = p["steps"].as_array().into_iter().flatten()
                    .map(|v| format!("- [{}] {}", v["status"].as_str().unwrap_or("?"), v["step"].as_str().unwrap_or_default()))
                    .collect::<Vec<_>>().join("\n");
                section(&mut out, &format!("最近计划（turn_id={}；Agent 声明，未独立核实）",cp.plan_turn_id), &steps,
                    start + task_room * 2 / 3);
            }
            let mut observed = String::new();
            if let Some(op) = cp.in_flight.as_ref().or(cp.last_failure.as_ref()) {
                observed.push_str(&format!("历史未确认/失败：{} ({})；重新核实是否仍阻塞。\n", op.name, op.phase));
            }
            for op in cp.recent.iter().rev() {
                let Some(path) = op.path.as_ref() else { continue };
                observed.push_str(&format!("已观察到 Hashline 写入：{path}\n"));
            }
            for op in cp.recent.iter().rev().filter(|o| o.exit_code.is_some()) {
                observed.push_str(&format!("命令退出码：{}（不代表任务通过）", op.exit_code.unwrap()));
                if let Some(id)=&op.output_id {
                    observed.push_str(&format!("；临时输出 {id}（仅进程存活期间可查）"));
                }
                observed.push('\n');
            }
            section(&mut out, "操作记录（详情需重查）", &observed, runtime_budget);
        }
        out.push_str(&self.saved);
        out
    }
}

/// Read current worktree's only Lumen file and explicit Iris link overlay.
/// No filesystem-wide catalog scan, no full raw transcript, no new model call.
pub(crate) fn context(config: &Path, scope: &Scope, sid: &str, current: Option<&SessionLumenState>,
    turns: &[HerdrTurn], prompt: &str, budget: usize) -> PromptSnapshot {
    let mut out = PromptSnapshot::default();
    if budget < 120 { return out; }
    let links = features::session_feature_links(config, scope, sid).unwrap_or_default();
    let link_budget = if links.is_empty() { 0 } else { budget / 8 };
    let session_budget = if current.is_some() { (budget - link_budget)*2/3 } else { 0 };
    let project_budget = budget - session_budget - link_budget;
    if let Some(s) = current {
        let has_saved = !s.goal.is_empty() || !s.summary.is_empty() || !s.active_work.is_empty()
            || s.requirements.iter().any(|r|r.status != "done");
        let runtime_budget = if s.aster_checkpoint.is_some() {
            if has_saved { session_budget * 2 / 3 } else { session_budget }
        } else { 0 };
        out.runtime_budget = runtime_budget;
        out.checkpoint = s.aster_checkpoint.clone();
        if let Some(cp) = &mut out.checkpoint {
            // A running turn is already present verbatim as a user message.
            if cp.goal_turn_id == cp.turn_id && cp.phase == "running" {
                cp.goal_turn_id.clear();
            }
            // Formatting already applies the configured character budget.
            cp.recent.retain(|op| op.path.is_some() || op.exit_code.is_some());
        }
        let remaining = session_budget.saturating_sub(out.session(turns).chars().count());
        // The existing goal, requirements, active_work and manually edited
        // summary remain untouched. Render concise anchors in a reserved layer,
        // even at the small default Lumen prompt budget.
        let mut saved = String::new();
        if has_saved {
            let mut anchors = Vec::new();
            if !s.goal.is_empty() { anchors.push(format!("目标：{}", s.goal)); }
            if !s.active_work.next_action.is_empty() { anchors.push(format!("下一步：{}", s.active_work.next_action)); }
            if !s.active_work.waiting_on.is_empty() { anchors.push(format!("等待：{}", s.active_work.waiting_on)); }
            if !s.summary.is_empty() { anchors.push(format!("摘要：{}", s.summary)); }
            anchors.extend(s.requirements.iter().filter(|r| r.status != "done")
                .map(|r| format!("需求 {} [{}] {}",r.id,r.status,r.title)));
            section(&mut saved, "Lumen 已保存会话状态（按需查询完整内容）", &anchors.join("\n"), remaining);
            out.saved = saved;
        }
    }
    let project = load_project_state(config, &scope.cwd);
    if normalize_cwd(&project.cwd) == scope.cwd {
        // Manual decisions/summary are explicit project information. Auto
        // status, dirty files and stale branch trail remain available on demand.
        if project.project_status.manual_summary {
            section(&mut out.project, "Lumen 项目摘要（已保存，非授权）",
                &project.project_status.summary, project_budget / 2);
        }
        let query = prompt.to_lowercase();
        let linked = |id: &str| links.iter().any(|(_,_,ids)| ids.iter().any(|v| v == id));
        let mut reqs: Vec<_> = project.user_requirements.iter().filter(|r| r.status != "done").collect();
        reqs.sort_by_key(|r| ( !linked(&r.id),
            !query.contains(&r.title.to_lowercase()), std::cmp::Reverse(r.updated_at_ms)));
        for r in reqs {
            let detail = if linked(&r.id) || (!r.title.is_empty() && query.contains(&r.title.to_lowercase())) {
                format!("{} [{}] {}", r.title, r.status, r.detail)
            } else { format!("{} [{}] (按需查询详情)", r.title, r.status) };
            section(&mut out.project, &format!("需求 {}", r.id), &detail, project_budget);
        }
    }
    let linked = links.iter().map(|(id, title, _)| format!("{id} {title}")).collect::<Vec<_>>().join("\n");
    section(&mut out.links, "Iris 当前会话关联功能索引（按需核实源码）", &linked, link_budget);
    out
}
