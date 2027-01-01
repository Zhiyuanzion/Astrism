pub fn project_messages(cwd: &str, current: &LumenState, session_lines: &[String]) -> Vec<Value> {
    let existing_reqs = current
        .user_requirements
        .iter()
        .map(|r| format!("- [{}] {}: {}", r.status, r.title, r.detail))
        .collect::<Vec<_>>()
        .join("\n");
    let trail_text = current
        .work_trail
        .iter()
        .take(20)
        .map(|t| {
            format!(
                "- [{}|{}] {} {}",
                t.kind,
                t.actor,
                t.title,
                truncate_chars(&t.detail, 80)
            )
        })
        .collect::<Vec<_>>()
        .join("\n");

    let system_prompt = r#"你是 Lumen 项目级上下文压缩器。summary 是跨会话持续积累、可供下一位 Agent 直接接续的项目上下文，不是近况日报。以前一份项目摘要为基础滚动合并：保留项目目的、已实现的主要功能及其实现方式/入口、关键架构和接口、重要决策与约定、已确认的缺口。只更新本次证据确实改变的内容，未改变的模块和长期约定照常保留。Git 状态、近期会话与工作轨迹是增量证据，不要将其原样复述为项目现状。旧摘要若只有 Git 状态或近期流水账，以已经掌握的真实项目内容建立摘要。若没有足够证据更新项目摘要，summary 留空；不要猜测未了解的模块。
严格输出如下 JSON（不要附加任何多余解释或 Markdown 代码块）：
{
  "summary": "完整而精炼的滚动项目上下文，可分段；没有实质变化时留空",
  "next_action": "最优先的下一步具体动作（没有可留空）",
  "waiting_on": "当前阻塞或等待事项（没有留空）",
  "requirements": [
    { "title": "需求标题", "detail": "简要说明", "status": "active|done|paused" }
  ]
}
规则：
1. status 只能是 active、done 或 paused。
2. 只返回新增或明确变化的需求，沿用原有标题；只有实际验证满足原需求时才标为 done。未验证或部分完成仍为 active；未提到的旧需求保留。
3. 严禁虚构不存在的改动或任务。"#;

    let user_prompt = format!(
                    "项目目录: {cwd}\nGit 分支: {}\n未提交文件 ({}):\n{}\n最近提交:\n{}\n\n已有 Active work:\n- 下一步: {}\n- 等待中: {}\n- 关键标识: {}\n\n上一份完整项目压缩上下文（必须滚动合并）:\n{}\n\n已有需求:\n{}\n\n近期工作轨迹:\n{}\n\n近期会话:\n{}",
                    current.project_status.branch,
                    current.project_status.dirty_files.len(),
                    current.project_status.dirty_files.iter().take(25).cloned().collect::<Vec<_>>().join("\n"),
                    current.project_status.recent_commits.join("\n"),
                    truncate_chars(&current.active_work.next_action, 120),
                    truncate_chars(&current.active_work.waiting_on, 80),
                    current.active_work.key_identifiers.join(", "),
                    current.project_status.summary,
                    existing_reqs,
                    truncate_chars(&trail_text, 1600),
                    truncate_chars(&session_lines.join("\n"), 1800),
                );

    vec![
        json!({ "role": "system", "content": system_prompt }),
        json!({ "role": "user", "content": user_prompt }),
    ]
}
pub fn session_messages(
    cwd: &str,
    session_id: &str,
    title_hint: &str,
    current: &SessionLumenState,
    digest: &str,
) -> Vec<Value> {
    let existing_reqs = current
        .requirements
        .iter()
        .map(|r| format!("- [{}] {}: {}", r.status, r.title, r.detail))
        .collect::<Vec<_>>()
        .join("\n");
    let trail_text = current
        .trail
        .iter()
        .map(|t| format!("- [{}|{}] {} {}", t.kind, t.actor, t.title, t.detail))
        .collect::<Vec<_>>()
        .join("\n");
    let system_prompt = r#"你是 Lumen 的长任务会话上下文压缩摘要器，作用类似编程助手的 context compaction / 任务交接摘要：当对话变长时，用结构化摘要保留继续工作所需的全部关键信息。
输入包含：上一份摘要（若有）、尚未压缩的新增对话及已记录的工作轨迹。
请把新增信息合并进上一份摘要，淘汰已被推翻的临时状态，但绝不能遗忘或篡改仍然有效的关键事实。

严格输出如下 JSON（不要附加解释或 Markdown 代码块）：
{
  "goal": "核心目标与验收标准",
  "decisions": "关键决策、架构选择、用户明确约束与禁忌（多条用换行分隔，可用 '- ' 列表）",
  "completed": "已完成的具体工作、验证结论与结果（含测试/编译是否通过，多条用换行分隔）",
  "files_changed": ["本次涉及或改动的相对文件路径（只列真实提到的，没有则 []）"],
  "current_progress": "当前进行到哪一步、正在修改或排查什么",
  "pending_requests": "用户尚未被满足的要求、待回答问题或明确的后续事项（没有则空字符串）",
  "summary": "一句话补充备注（可选，没有留空）",
  "next_action": "最优先的下一步具体动作",
  "waiting_on": "当前阻塞或等待事项（没有留空）",
  "requirements": [
    { "title": "需求标题", "detail": "简要说明", "status": "active|done|paused" }
  ]
}
规则：
1. 保留具体标识符：文件路径、函数/模块名、命令行、分支/commit/PR/issue 编号、精确报错文本、模型名；不要泛泛概括成"修复了问题"。
2. 上一份摘要中的关键决策、已完成工作、文件改动与未处理要求必须继承并更新，除非新对话明确推翻；不要从零重写导致遗忘。
3. 严格区分"已验证完成"与"计划做/未验证"；严禁虚构结论、测试通过或文件改动。
4. 保留接续必需的信息，精炼表达，不写流水账；不要为控制字数省略仍有效的目标、约束、证据或待办，无内容字段留空。
5. status 只能是 active、done 或 paused；只返回新增或明确变化的需求，沿用原有标题。实际验证满足验收条件才标为 done，未验证或部分完成仍为 active；未提到的旧需求保留。"#;

    let prev_summary = if current.summary.trim().is_empty() {
        String::from("（尚无摘要，请根据对话与轨迹建立第一份完整结构化摘要）")
    } else {
        current.summary.trim().to_string()
    };
    let user_prompt = |digest: &str| {
        format!(
                    "会话 ID: {session_id}\n会话标题: {title_hint}\n项目目录: {cwd}\n\n【上一份压缩摘要（必须在其基础上滚动合并）】\n{prev_summary}\n\n【已有目标】\n{}\n【已有 Active work】\n- 下一步: {}\n- 等待中: {}\n- 关键标识: {}\n【已有需求】\n{}\n【相关工作轨迹】\n{}\n\n【尚未压缩的新增对话】\n{digest}",
                    current.goal,
                    current.active_work.next_action,
                    current.active_work.waiting_on,
                    current.active_work.key_identifiers.join(", "),
                    existing_reqs,
                    trail_text
                )
    };
    vec![
        json!({ "role": "system", "content": system_prompt }),
        json!({ "role": "user", "content": user_prompt(digest) }),
    ]
}
pub fn commit_project(
    path: &Path,
    cwd: String,
    current: &LumenState,
    parsed: ProjectSynthesisOutput,
    force: bool,
    snapshot_started_at_ms: u64,
) -> Result<LumenState, String> {
    let now = now_ms();
    let _guard = io_lock(path)?;
    let mut data = load_project_state_unlocked(path, &cwd);
    data.cwd = cwd;
    let summary_hint = parsed.summary.clone();
    // Do not replace a newer project checkpoint that arrived during synthesis.
    if data.project_status.summary == current.project_status.summary && !parsed.summary.is_empty() {
        data.project_status.summary = parsed.summary;
        data.project_status.manual_summary = false;
        data.project_status.updated_at_ms = now;
    }
    if !parsed.requirements.is_empty() || force {
        merge_requirements(
            &mut data.user_requirements,
            &data.requirement_tombstones,
            parsed.requirements,
            "req",
            force,
            snapshot_started_at_ms,
            now,
        );
    }
    merge_project_active_work(
        &mut data,
        &parsed.next_action,
        &parsed.waiting_on,
        force,
        &[&summary_hint],
    );
    data.updated_at_ms = now;
    save_project_state_unlocked(path, &data)?;
    Ok(data)
}
pub fn commit_session(
    path: &Path,
    cwd: String,
    session_id: String,
    current: &SessionLumenState,
    parsed: SessionSynthesisOutput,
    force: bool,
    snapshot_started_at_ms: u64,
    batch: Option<(usize, usize, usize)>,
    agent_hint: &str,
    trail_limit: usize,
) -> Result<SessionLumenState, String> {
    let now = now_ms();
    let _guard = io_lock(path)?;
    let mut data = load_session_state_unlocked(path, &session_id, &cwd);
    data.session_id = session_id;
    if !cwd.is_empty() {
        data.cwd = cwd;
    }
    for f in &parsed.files_changed {
        let f = f.trim().replace('\\', "/");
        if !f.is_empty() && !data.files.contains(&f) {
            data.files.push(f);
        }
    }
    let composed = compose_session_summary(&parsed, &data.files);
    let mut summary_updated = false;
    if !composed.trim().is_empty() && data.summary == current.summary {
        data.summary = composed;
        data.manual_summary = false;
        summary_updated = true;
    }
    if let Some((start_idx, consumed, total_turns)) =
        batch.filter(|_| summary_updated && data.summarized_turns == current.summarized_turns)
    {
        data.summarized_turns = (start_idx + consumed).min(total_turns);
    }
    let goal_hint = parsed.goal.clone();
    if (data.goal.trim().is_empty() || force) && !parsed.goal.is_empty() {
        data.goal = parsed.goal;
    }
    if !parsed.requirements.is_empty() || force {
        merge_requirements(
            &mut data.requirements,
            &data.requirement_tombstones,
            parsed.requirements,
            "sreq",
            force,
            snapshot_started_at_ms,
            now,
        );
    }
    merge_session_active_work(
        &mut data,
        &parsed.next_action,
        &parsed.waiting_on,
        true,
        &[&goal_hint],
    );
    data.updated_at_ms = now;
    if let Some(ev) = build_session_summary_trail_event(&data.session_id, agent_hint, &data) {
        upsert_edit_trail_vec(&mut data.trail, ev, trail_limit);
    }
    save_session_state_unlocked(path, &data)?;
    if !data.cwd.trim().is_empty() {
        let _ = upsert_session_summary_trail_unlocked(
            path,
            &data.cwd,
            &data.session_id,
            agent_hint,
            &data,
            trail_limit,
        );
    }
    Ok(data)
}
