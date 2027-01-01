//! Mirage owns the clock, model and source settings. Only derived memo files are written.
//! A model response is committed against the exact memo revision that produced its prompt.
use super::*;
use astrism_runtime::host;
use std::collections::BTreeMap;
const SESSION:&str="为这一次会话更新压缩摘要，接手者只读它也能继续工作。结合原摘要和新增对话，以用户需求、决定、可核实结果、未完事项为主。不要把尝试写成结论，不要代替用户勾选需求。返回 JSON：{\"summary\":\"新的完整会话摘要\",\"requirements\":[{\"title\":\"用户实际提出的需求\",\"detail\":\"验收条件\",\"status\":\"active\"}]}。requirements 仅列新增或有变化的用户需求，原有需求请带原 id；只在用户或执行者明确核实完成后才填 done，否则保留原状态，不确定就省略该条。";
const PROJECT:&str="更新一个项目跨会话的总体摘要，不是最近操作流水。以原项目摘要为底，保留仍有效的长期事实和用户决定，把有实际变化的会话结论合并进去。区分已实现、已验证和尚未解决的事情，勿因未再提及删除旧内容；不要猜测同一需求跨会话的关系。只返回完整的项目摘要，不生成任务清单。";
struct Model<'a> {
    settings: &'a Value,
    model: &'a str,
}
impl Model<'_> {
    fn provider(&self) -> &str {
        self.settings["synthesis_provider"]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or("magpie")
    }
    async fn generate(&self, scope: &str, system: &str, data: &Value) -> Result<String, String> {
        let msgs =
            json!([{"role":"system","content":system},{"role":"user","content":data.to_string()}]);
        let answer = if self.provider() == "magpie" {
            if self.model.is_empty() {
                return Err("Mirage 未选定合成模型".into());
            }
            host("model.chat", json!({"model":self.model,"messages":msgs})).await?
        } else {
            host("model.synthesize",json!({"provider":self.provider(),"cli_path":text(self.settings,"synthesis_cli_path"),"model":text(self.settings,"synthesis_cli_model"),"scope":scope,"messages":msgs})).await?
        };
        let content = text(&answer, "content");
        if content.is_empty() {
            Err("Mirage 模型未返回摘要".into())
        } else {
            Ok(content.into())
        }
    }
    async fn window_bytes(&self) -> Option<usize> {
        if self.model.is_empty() || self.provider() != "magpie" {
            return None;
        }
        let tokens = host("model.info", json!({"model":self.model})).await.ok()?["contextWindow"]
            .as_u64()?;
        // Conservative UTF-8 bound: one byte per token, leaving the other half for output.
        usize::try_from(tokens / 2).ok().filter(|n| *n > 0)
    }
}
fn flag(settings: &Value, k: &str) -> bool {
    settings[k]
        .as_bool()
        .or_else(|| settings[k].as_str()?.parse().ok())
        .unwrap_or(true)
}
fn cursor_start(s: &SessionLumenState, turns: &[Value]) -> Result<usize, String> {
    let n = s.dream_turns;
    if n > turns.len()
        || (n > 0 && !s.last_turn.is_empty() && text(&turns[n - 1], "id") != s.last_turn)
    {
        return Err("转录记录与上次游标不一致，未覆盖已有摘要".into());
    }
    Ok(n)
}
fn evidence(t: &Value) -> Value {
    let blocks = t["blocks"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|b| !matches!(text(b, "block_type"), "thinking" | "reasoning"))
        .map(|b| {
            let mut v = serde_json::Map::new();
            for k in ["text", "tool_name", "input_preview", "output_preview"] {
                if let Some(s) = b[k].as_str().filter(|s| !s.is_empty()) {
                    v.insert(k.to_string(), json!(s));
                }
            }
            Value::Object(v)
        })
        .filter(|v| v.as_object().is_some_and(|o| !o.is_empty()))
        .collect::<Vec<_>>();
    json!({"role":t["role"],"blocks":blocks})
}
fn chunk(rows: &[Value], budget: Option<usize>, overhead: usize) -> usize {
    let Some(b) = budget else { return rows.len() };
    let mut size = overhead;
    let mut n = 0;
    for row in rows {
        let next = size.saturating_add(row.to_string().len() + 1);
        if n > 0 && next > b {
            break;
        }
        n += 1;
        size = next;
    }
    n
}
fn session_result(raw: &str) -> Result<(String, Value), String> {
    let body = raw
        .trim()
        .strip_prefix("```json")
        .or_else(|| raw.trim().strip_prefix("```"))
        .unwrap_or(raw)
        .trim()
        .trim_end_matches("```")
        .trim();
    if body.starts_with('{') {
        let v: Value = serde_json::from_str(body).map_err(|e| format!("会话摘要尚未生成：{e}"))?;
        let summary = text(&v, "summary");
        if summary.is_empty() {
            return Err("模型没有生成会话摘要".into());
        }
        Ok((summary.into(), v))
    } else {
        Ok((body.into(), json!({})))
    }
}
// Desktop has a live process registry. TUI runs independently, so its
// checkpoint is the best known running signal; avoid consuming a partial turn.
fn busy(s: &SessionLumenState, meta: &Value) -> bool {
    if let Some(running) = meta["running"].as_bool() {
        return running;
    }

    s.aster_checkpoint
        .as_ref()
        .is_some_and(|cp| cp.phase == "running")
}
fn roll_up_requirements(p: &mut Project, s: &SessionLumenState) {
    let before = p.synced_sessions.get(&s.session_id).copied().unwrap_or(0);
    let linked_id = |id: &str| format!("session:{}:{}:{}", s.session_id.len(), s.session_id, id);
    p.user_requirements.retain(|r| {
        r.from_session.as_deref() != Some(&s.session_id)
            || s.requirements.iter().any(|sr| linked_id(&sr.id) == r.id)
    });
    for r in &s.requirements {
        if before > 0 && r.revision <= before {
            continue;
        } // locally removed or edited copies stay local
        let id = linked_id(&r.id);
        let index = p
            .user_requirements
            .iter()
            .position(|existing| existing.id == id);
        if index
            .is_some_and(|i| p.user_requirements[i].from_session.as_deref() != Some(&s.session_id))
        {
            continue;
        }
        let mut copy = r.clone();
        copy.id = id;
        copy.from_session = Some(s.session_id.clone());
        match index {
            Some(i) => p.user_requirements[i] = copy,
            None => p.user_requirements.push(copy),
        }
    }
}
pub(crate) fn completed_exchanges(turns: &[Value], start: usize) -> Vec<std::ops::Range<usize>> {
    let mut parts = Vec::new();
    let mut first = start;
    let mut answered = false;
    for (i, turn) in turns.iter().enumerate().skip(start) {
        match turn["role"].as_str() {
            Some("user") if answered => {
                parts.push(first..i);
                first = i;
                answered = false;
            }
            Some("assistant") => answered = true,
            _ => (),
        }
    }
    if answered {
        parts.push(first..turns.len())
    }
    parts
}
async fn backfill(path: &Path, model: &Model<'_>, meta: &Value) -> Result<bool, String> {
    let sid = text(meta, "id");
    let cwd = text(meta, "cwd");
    let stamp = meta["updated_ms"].as_u64().unwrap_or_default();
    let mut s = session(path, sid, cwd)?;
    if busy(&s, meta) || (stamp > 0 && s.observed_history_ms == stamp) {
        return Ok(false);
    }
    let turns: Vec<Value> = decode(
        host(
            "session.history",
            json!({"session_id":sid,"completed_only":true}),
        )
        .await?,
    )?;
    let mut start = cursor_start(&s, &turns)?;
    // The last user message may have no finished assistant exchange.
    // Preserve whole exchanges when packing a model request.
    let ranges = completed_exchanges(&turns, start);
    let mut remaining = ranges.into_iter().peekable();
    let budget = if remaining.peek().is_some() {
        model.window_bytes().await
    } else {
        None
    };
    let mut updated = false;
    while remaining.peek().is_some() {
        let mut data = json!({"session":sid,"title":meta["title"],"previous_summary":s.summary,"requirements":s.requirements});
        let mut batch = Vec::new();
        let mut bytes = data.to_string().len() + SESSION.len();
        let mut end = start;
        while let Some(range) = remaining.peek() {
            let rows = turns[range.clone()]
                .iter()
                .map(evidence)
                .collect::<Vec<_>>();
            let next = rows.iter().fold(bytes, |size, row| {
                size.saturating_add(row.to_string().len() + 1)
            });
            if !batch.is_empty() && budget.is_some_and(|n| next > n) {
                break;
            }
            bytes = next;
            batch.extend(rows);
            end = range.end;
            remaining.next();
        }
        data["new_turns"] = Value::Array(batch);
        let raw = model
            .generate(
                &format!("lumen:{}:{}", project_hash(cwd), sid),
                SESSION,
                &data,
            )
            .await?;
        let (next, updates) = session_result(&raw)?;
        let _l = io_lock(path)?;
        let mut fresh = session(path, sid, cwd)?;
        if fresh.aster_checkpoint != s.aster_checkpoint
            || fresh.revision != s.revision
            || fresh.dream_turns != s.dream_turns
        {
            return Err("会话备忘录已更新，下一次 Dream 继续".into());
        }
        let changed = change_reqs(
            &mut fresh.requirements,
            "lumen_update_state",
            &updates,
            fresh.revision + 1,
        )?;
        if fresh.summary != next || changed {
            if fresh.summary != next {
                fresh.summarized_turns = 0;
            }
            fresh.summary = next;
            fresh.revision += 1;
            fresh.updated_at_ms = now_ms();
        }
        fresh.dream_turns = end;
        fresh.last_turn = text(&turns[end - 1], "id").into();
        if remaining.peek().is_none() {
            fresh.observed_history_ms = stamp
        }
        save_session_state_unlocked(path, &fresh)?;
        s = fresh;
        start = end;
        updated = true;
    }
    if !updated && stamp != s.observed_history_ms {
        let _l = io_lock(path)?;
        let mut f = session(path, sid, cwd)?;
        if f.dream_turns == s.dream_turns
            && f.revision == s.revision
            && f.aster_checkpoint == s.aster_checkpoint
        {
            f.observed_history_ms = stamp;
            save_session_state_unlocked(path, &f)?
        }
    }
    Ok(updated)
}
async fn merge(
    path: &Path,
    model: &Model<'_>,
    cwd: &str,
    rows: &[SessionLumenState],
) -> Result<bool, String> {
    let mut current = project(path, cwd)?;
    let changed = rows
        .iter()
        .filter(|s| {
            s.revision
                > current
                    .synced_sessions
                    .get(&s.session_id)
                    .copied()
                    .unwrap_or(0)
        })
        .collect::<Vec<_>>();
    if changed.is_empty() {
        return Ok(false);
    }
    let budget = model.window_bytes().await;
    let evidence: Vec<_> = changed
        .iter()
        .map(|s| json!({"session":s.session_id,"summary":s.summary,"requirements":s.requirements}))
        .collect();
    let mut start = 0;
    while start < changed.len() {
        let mut data = json!({"project":cwd,"previous_summary":current.project_status.summary,"project_requirements":current.user_requirements});
        let n = chunk(
            &evidence[start..],
            budget,
            data.to_string().len() + PROJECT.len(),
        );
        let end = start + n;
        data["updated_session_memos"] = json!(&evidence[start..end]);
        let next = model
            .generate(
                &format!("lumen:{}:project", project_hash(cwd)),
                PROJECT,
                &data,
            )
            .await?;
        let _l = io_lock(path)?;
        let mut fresh = project(path, cwd)?;
        if fresh.revision != current.revision || fresh.synced_sessions != current.synced_sessions {
            return Err("项目摘要已更新，下一次 Dream 继续".into());
        }
        // Revisions that change during the call remain pending next time.
        for s in &changed[start..end] {
            roll_up_requirements(&mut fresh, s);
            fresh
                .synced_sessions
                .insert(s.session_id.clone(), s.revision);
        }
        fresh.project_status.summary = next;
        fresh.project_status.manual_summary = false;
        fresh.revision += 1;
        fresh.updated_at_ms = now_ms();
        fresh.project_status.updated_at_ms = fresh.updated_at_ms;
        save_project(path, &fresh)?;
        current = fresh;
        start = end
    }
    Ok(true)
}
pub async fn sync(path: &Path, settings: &Value, model: &str) -> Reply {
    let model = Model { settings, model };
    let mut sessions = 0;
    let mut projects = 0;
    let mut errors = vec![];
    let mut blocked = std::collections::BTreeSet::new();
    if flag(settings, "scan_agent_logs") {
        let metas: Vec<Value> = decode(host("session.list", json!({"include_tui":true})).await?)?;
        for meta in metas {
            let cwd = text(&meta, "cwd");
            let id = text(&meta, "id");
            if cwd.is_empty() || id.is_empty() {
                continue;
            }
            if !flag(&settings["source_agents"], text(&meta, "agent")) {
                blocked.insert(id.to_owned());
                continue;
            }
            match backfill(path, &model, &meta).await {
                Ok(true) => sessions += 1,
                Ok(false) => (),
                Err(e) => errors.push(json!({"session_id":id,"error":e})),
            }
        }
    }
    let mut by_project: BTreeMap<String, (String, Vec<SessionLumenState>)> = BTreeMap::new();
    for v in rows(sessions_dir(path))? {
        let sid = text(&v, "session_id");
        let cwd = text(&v, "cwd");
        if cwd.is_empty() || sid.is_empty() || blocked.contains(sid) {
            continue;
        }
        let s = session(path, sid, cwd)?;
        if s.revision > 0 {
            by_project
                .entry(normalize_cwd(cwd))
                .or_insert_with(|| (cwd.into(), vec![]))
                .1
                .push(s)
        }
    }
    for (_, (cwd, mut items)) in by_project {
        items.sort_by_key(|s| (s.updated_at_ms, s.session_id.clone()));
        match merge(path, &model, &cwd, &items).await {
            Ok(true) => projects += 1,
            Ok(false) => (),
            Err(e) => errors.push(json!({"cwd":cwd,"error":e})),
        }
    }
    if projects + sessions > 0 {
        let _ = astrism_runtime::emit("lumen-updated", json!({}));
    }
    Ok(json!({"sessions_updated":sessions,"projects_updated":projects,"errors":errors}))
}
