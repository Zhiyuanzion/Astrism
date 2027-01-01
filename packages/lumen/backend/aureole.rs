//! Aureole's deterministic context checkpoint in the existing Lumen session file.
//! References point into the existing transcript; neither raw prompts nor tool
//! arguments/results are copied into Lumen. A checkpoint cannot grant authority.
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
fn matching(s: &SessionLumenState, sid: &str, scope: &Scope) -> bool {
    s.session_id == sid && normalize_cwd(&s.cwd) == scope.cwd
}

/// A branch change in the same worktree is ordinary development. Preserve
/// the session and refresh branch-specific snapshots at the next turn.
pub(crate) fn checked_state(
    config: &Path,
    sid: &str,
    scope: &Scope,
) -> Result<SessionLumenState, String> {
    let _lock = io_lock(config)?;
    checked_state_unlocked(config, sid, scope)
}

fn checked_state_unlocked(
    config: &Path,
    sid: &str,
    scope: &Scope,
) -> Result<SessionLumenState, String> {
    let path = session_file_path(config, sid).ok_or("无效的 Lumen 会话编号")?;
    let mut s = match fs::read(path) {
        Ok(raw) => serde_json::from_slice::<SessionLumenState>(&raw)
            .map_err(|_| "Lumen 会话检查点无法解析；未载入旧上下文")?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => SessionLumenState {
            session_id: sid.into(),
            cwd: scope.cwd.clone(),
            ..Default::default()
        },
        Err(e) => return Err(format!("读取 Lumen 会话状态失败：{e}")),
    };
    if !matching(&s, sid, scope) {
        return Err("Lumen 会话工作目录不匹配".into());
    }
    if s.aster_checkpoint
        .as_ref()
        .and_then(|c| c.scope.as_ref())
        .is_some_and(|old| old.view_id != scope.view_id)
    {
        if let Some(snapshot) = s.aureole_prompt.as_mut() {
            snapshot.task_state_only = false;
        }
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
    pub(crate) fn begin(
        config: &Path,
        sid: &str,
        scope: Scope,
        turn_id: &str,
        limit: usize,
    ) -> Result<Self, String> {
        let mut this = Self {
            config: config.to_owned(),
            sid: sid.to_owned(),
            scope,
            turn_id: turn_id.to_owned(),
            limit,
            finished: true,
        };
        this.update(true, |cp, _| {
            if let Some(mut inflight) = cp.in_flight.take() {
                inflight.phase = "unconfirmed".into();
                cp.last_failure = Some(inflight.clone());
                cp.recent.push(inflight);
            }
            cp.turn_id = turn_id.to_owned();
            cp.phase = "running".into();
        })?;
        this.finished = false;
        Ok(this)
    }
    fn update(
        &self,
        start: bool,
        f: impl FnOnce(&mut Checkpoint, &mut SessionLumenState),
    ) -> Result<(), String> {
        let _lock = io_lock(&self.config)?;
        let mut s = checked_state_unlocked(&self.config, &self.sid, &self.scope)?;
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
        let name =
            if name.len() <= 64 && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                name.to_owned()
            } else {
                "unknown_tool".into()
            };
        self.update(false, |cp, _| {
            cp.in_flight = Some(ObservedTool {
                turn_id: self.turn_id.clone(),
                call_id: id.to_owned(),
                name,
                phase: "running".into(),
                ..Default::default()
            })
        })
    }
    pub(crate) fn tool_finished(
        &self,
        id: &str,
        name: &str,
        success: bool,
        result: Option<&Value>,
        path: Option<String>,
    ) -> Result<(), String> {
        self.update(false, |cp, s| {
            let Some(mut op) = cp.in_flight.take().filter(|o| o.call_id == id) else {
                return;
            };
            op.phase = if success {
                "returned"
            } else {
                "failed_or_not_executed"
            }
            .into();
            if name == "run_command" {
                op.exit_code = result.and_then(|v| v["exit_code"].as_i64());
                op.output_id = result
                    .and_then(|v| v["output_id"].as_str())
                    .filter(|s| {
                        s.strip_prefix("cmd-")
                            .is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()))
                    })
                    .map(str::to_owned);
            }
            if name == "write_file" && success {
                // The path comes exclusively from the checked atomic write result,
                // never model-proposed arguments or failed/denied writes.
                op.path = path;
                if let Some(p) = &op.path {
                    if !s.files.contains(p) {
                        s.files.push(p.clone());
                    }
                }
            }
            if !success {
                cp.last_failure = Some(op.clone());
            }
            // Dynamic schema loads do not represent project work.
            if !success || matches!(name, "write_file" | "run_command") {
                cp.recent.push(op);
            }
        })
    }
    pub(crate) fn suspend(&mut self) {
        self.finished = true;
    }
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
pub(crate) fn interrupt_worker(
    config: &Path,
    sid: &str,
    scope: &Scope,
    turn_id: &str,
) -> Result<(), String> {
    let _lock = io_lock(config)?;
    let mut state = checked_state_unlocked(config, sid, scope)?;
    let Some(cp) = state.aster_checkpoint.as_mut() else {
        return Ok(());
    };
    if cp.turn_id != turn_id || cp.phase != "running" {
        return Ok(());
    }
    if let Some(mut op) = cp.in_flight.take() {
        op.phase = "unconfirmed".into();
        cp.last_failure = Some(op.clone());
        cp.recent.push(op);
    }
    cp.phase = "interrupted".into();
    cp.updated_at_ms = now_ms();
    state.updated_at_ms = cp.updated_at_ms;
    save_session_state_unlocked(config, &state)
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

/// Append a whole bounded section; never slice serialized JSON or allow
/// one large section to consume the next section's reserved budget.
fn section(out: &mut String, heading: &str, data: &str, limit: usize) {
    let remaining = limit.saturating_sub(out.chars().count());
    let header = format!("\n{heading}\n");
    let available = remaining.saturating_sub(header.chars().count());
    if available < 8 || data.trim().is_empty() {
        return;
    }
    out.push_str(&header);
    out.push_str(&truncate_chars(data, available));
}

fn field(lines: &mut Vec<String>, label: &str, value: &str) {
    if !value.trim().is_empty() {
        lines.push(format!("{label}：{}", value.trim()));
    }
}

fn active_work(lines: &mut Vec<String>, label: &str, work: &ActiveWork) {
    field(lines, &format!("{label}下一步"), &work.next_action);
    field(lines, &format!("{label}等待"), &work.waiting_on);
    field(
        lines,
        &format!("{label}关键标识"),
        &work.key_identifiers.join("、"),
    );
}

fn trail_lines(lines: &mut Vec<String>, entries: &[WorkTrailEvent]) {
    for event in entries {
        let detail = event.detail.trim();
        lines.push(if detail.is_empty() {
            event.title.clone()
        } else {
            format!("{}：{detail}", event.title)
        });
    }
}

/// Build three blocks from the existing Lumen state, only when a new prompt
/// snapshot is needed. Explicit Goal and execution plan are Aureole-owned;
/// Lumen renders only its project/session state and observed work.
pub(crate) fn context(
    config: &Path,
    scope: &Scope,
    _sid: &str,
    current: Option<&SessionLumenState>,
    prompt: &str,
    budget: usize,
    links: &[(String, String, Vec<String>)],
) -> PromptSnapshot {
    let mut out = PromptSnapshot {
        grouped: true,
        full: budget == usize::MAX,
        task_state_only: true,
        ..Default::default()
    };
    let mut status = Vec::new();
    let mut tasks = Vec::new();
    let mut trail = Vec::new();
    let project = load_project_state(config, &scope.cwd);
    if normalize_cwd(&project.cwd) == scope.cwd {
        field(
            &mut status,
            "项目压缩上下文",
            &project.project_status.summary,
        );
    }
    if let Some(s) = current {
        field(&mut status, "会话摘要", &s.summary);
        field(&mut tasks, "Lumen 会话目标", &s.goal);
        active_work(&mut tasks, "会话", &s.active_work);
        for r in s.requirements.iter().filter(|r| r.status != "done") {
            tasks.push(format!(
                "会话需求 {} [{}] {} {}",
                r.id, r.status, r.title, r.detail
            ));
        }
        if let Some(cp) = &s.aster_checkpoint {
            if let Some(op) = cp.in_flight.as_ref().or(cp.last_failure.as_ref()) {
                trail.push(format!("历史未确认/失败：{} ({})", op.name, op.phase));
            }
            for op in cp.recent.iter().rev() {
                if let Some(path) = &op.path {
                    trail.push(format!("已观察到写入：{path}"));
                }
                if let Some(code) = op.exit_code {
                    trail.push(format!("命令退出码：{code}（不代表任务通过）"));
                }
            }
        }
        trail_lines(&mut trail, &s.trail);
    }

    if normalize_cwd(&project.cwd) == scope.cwd {
        field(&mut status, "分支", &project.project_status.branch);
        if !project.project_status.dirty_files.is_empty() {
            status.push(format!(
                "未提交文件：{} 个",
                project.project_status.dirty_files.len()
            ));
        }
        active_work(&mut tasks, "项目", &project.active_work);
        let query = prompt.to_lowercase();
        let linked = |id: &str| links.iter().any(|(_, _, ids)| ids.iter().any(|v| v == id));
        let mut reqs: Vec<_> = project
            .user_requirements
            .iter()
            .filter(|r| r.status != "done")
            .collect();
        reqs.sort_by_key(|r| {
            (
                !linked(&r.id),
                !query.contains(&r.title.to_lowercase()),
                std::cmp::Reverse(r.updated_at_ms),
            )
        });
        for r in reqs {
            tasks.push(format!(
                "项目需求 {} [{}] {} {}",
                r.id, r.status, r.title, r.detail
            ));
        }
        trail_lines(&mut trail, &project.work_trail);
    }
    let linked = links
        .iter()
        .map(|(id, title, _)| format!("{id} {title}"))
        .collect::<Vec<_>>()
        .join("、");
    field(&mut status, "Iris 关联功能", &linked);
    section(
        &mut out.status,
        "Lumen 现状（快照）",
        &status.join("\n"),
        budget,
    );
    section(
        &mut out.tasks,
        "Lumen 任务（快照）",
        &tasks.join("\n"),
        budget,
    );
    section(
        &mut out.trail,
        "Lumen 轨迹（已记录的历史信息）",
        &trail.join("\n"),
        budget,
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agent_updates_render_into_three_frozen_lumen_blocks() {
        let dir = tempfile::tempdir().unwrap();
        let cwd = std::fs::canonicalize(dir.path()).unwrap();
        let scope = Scope {
            cwd: normalize_cwd(&cwd.to_string_lossy()),
            ..Default::default()
        };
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
        let snapshot = context(&config, &scope, sid, Some(&state), "", 1500, &[]);
        let [status, tasks, trail] = snapshot.layers(1500);
        assert!(status.contains("Current verified state"));
        assert!(
            tasks.contains("Finish build")
                && tasks.contains("Run tests")
                && tasks.contains("PR 42")
        );
        assert!(trail.contains("Build completed") && trail.contains("Exit code 0"));
        apply_agent_update(
            &config,
            &serde_json::json!({
                "scope":"session", "session_id":sid,"cwd":scope.cwd,
                "active_work":{"waiting_on":""}
            }),
            DEFAULT_MAX_TRAIL_ITEMS,
        )
        .unwrap();
        assert!(load_session_state(&config, sid, &scope.cwd)
            .active_work
            .waiting_on
            .is_empty());
        assert_eq!(snapshot.layers(1500), [status, tasks, trail]);
    }
}

pub(super) async fn service(config: &Path, method: &str, p: &Value) -> Reply {
    let scope: Scope = decode(p["scope"].clone())?;
    let sid = p["session_id"].as_str().unwrap_or("");
    let turn = p["turn_id"].as_str().unwrap_or("");
    let limit = p["limit"]
        .as_u64()
        .map(|x| x as usize)
        .unwrap_or(DEFAULT_MAX_TRAIL_ITEMS);
    match method {
        "context.read" => Ok(json!(checked_state(config, sid, &scope)?)),
        "context.render" => {
            let current = if sid.is_empty() {
                None
            } else {
                Some(checked_state(config, sid, &scope)?)
            };
            let links=astrism_runtime::host("plugin.service",json!({"id":"iris","service":"session.featureLinks","params":{"scope":scope,"session_id":sid}})).await.ok().and_then(|v|serde_json::from_value::<Vec<(String,String,Vec<String>)>>(v).ok()).unwrap_or_default();
            Ok(json!(context(
                config,
                &scope,
                sid,
                current.as_ref(),
                p["prompt"].as_str().unwrap_or(""),
                limit,
                &links
            )))
        }
        "checkpoint" => {
            let op = p["op"].as_str().ok_or("Missing checkpoint operation")?;
            if op == "begin" {
                let mut ck = TurnCheckpoint::begin(config, sid, scope, turn, limit)?;
                ck.suspend();
                return Ok(Value::Null);
            }
            if op == "interrupt" {
                interrupt_worker(config, sid, &scope, turn)?;
                return Ok(Value::Null);
            }
            // Each invocation reloads the latest canonical state. The owner, not this temporary handle, owns cancellation.
            let mut ck = TurnCheckpoint {
                config: config.to_owned(),
                sid: sid.into(),
                scope,
                turn_id: turn.into(),
                limit,
                finished: true,
            };
            let id = p["id"].as_str().unwrap_or("");
            let name = p["name"].as_str().unwrap_or("");
            match op {
                "prompt" => ck.save_prompt(decode(p["snapshot"].clone())?)?,
                "started" => ck.tool_started(id, name)?,
                "finished" => ck.tool_finished(
                    id,
                    name,
                    p["success"] == true,
                    p.get("result"),
                    p["path"].as_str().map(str::to_string),
                )?,
                "end" => ck.finish(p["phase"].as_str().ok_or("Missing phase")?)?,
                _ => return Err(format!("Unknown checkpoint operation: {op}")),
            }
            Ok(Value::Null)
        }
        _ => Err("Unknown context operation".into()),
    }
}
