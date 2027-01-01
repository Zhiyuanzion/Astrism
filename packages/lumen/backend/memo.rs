use super::*;
pub fn requirement_lines(r: &[Requirement]) -> String {
    r.iter()
        .map(|r| format!("- [{}] {} ({}): {}", r.status, r.title, r.id, r.detail))
        .collect::<Vec<_>>()
        .join("\n")
}
pub fn render(s: &str, r: &[Requirement]) -> String {
    [s.to_owned(), requirement_lines(r)]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}
pub fn session_view(s: &SessionLumenState) -> Value {
    json!({"session_id":s.session_id,"cwd":s.cwd,"summary":s.summary,"requirements":s.requirements,"updated_at_ms":s.updated_at_ms,"revision":s.revision,"summarized_turns":s.summarized_turns})
}
pub fn project_view(p: &Project) -> Value {
    json!({"cwd":p.cwd,"project_status":p.project_status,"user_requirements":p.user_requirements,"updated_at_ms":p.updated_at_ms,"revision":p.revision})
}
pub fn project_list(path: &Path) -> Result<Vec<Value>, String> {
    let mut out = rows(lumen_dir(path))?
        .into_iter()
        .filter(|v| !text(v, "cwd").is_empty())
        .map(|v| json!({"cwd":v["cwd"],"updated_at_ms":v["updated_at_ms"]}))
        .collect::<Vec<_>>();
    for s in rows(sessions_dir(path))? {
        let cwd = text(&s, "cwd");
        if !cwd.is_empty()
            && !out
                .iter()
                .any(|v| normalize_cwd(text(v, "cwd")) == normalize_cwd(cwd))
        {
            out.push(json!({"cwd":cwd,"updated_at_ms":s["updated_at_ms"]}));
        }
    }
    out.sort_by_key(|v| std::cmp::Reverse(v["updated_at_ms"].as_u64().unwrap_or(0)));
    Ok(out)
}
pub fn session_scope(p: &Value) -> Result<bool, String> {
    match text(p, "scope") {
        "session" => Ok(true),
        "project" => Ok(false),
        "" => Ok(!text(p, "session_id").is_empty()),
        s => Err(format!("未知的 Lumen 粒度：{s}")),
    }
}
static NEXT: AtomicU64 = AtomicU64::new(0);
pub fn change_reqs(
    r: &mut Vec<Requirement>,
    op: &str,
    p: &Value,
    revision: u64,
) -> Result<bool, String> {
    if op.starts_with("delete") {
        let id = text(p, "id");
        let before = r.len();
        r.retain(|x| x.id != id);
        return Ok(r.len() != before);
    }
    let entries = if op.starts_with("upsert") {
        vec![p]
    } else {
        match p.get("requirements") {
            Some(v) => v
                .as_array()
                .ok_or("requirements must be an array")?
                .iter()
                .collect(),
            None => vec![],
        }
    };
    let mut changed = false;
    for v in entries {
        let id = text(v, "id");
        let index = r.iter().position(|r| !id.is_empty() && r.id == id);
        if index.is_none() && text(v, "title").is_empty() {
            return Err("新需求缺少标题".into());
        }
        let row = if let Some(i) = index {
            &mut r[i]
        } else {
            let id = if id.is_empty() {
                format!(
                    "req-{}-{}-{}",
                    now_ms(),
                    std::process::id(),
                    NEXT.fetch_add(1, Ordering::Relaxed)
                )
            } else {
                id.to_owned()
            };
            r.push(Requirement {
                id,
                status: "active".into(),
                ..Default::default()
            });
            changed = true;
            r.last_mut().unwrap()
        };
        let mut edit = false;
        for (k, f) in [
            ("title", &mut row.title),
            ("detail", &mut row.detail),
            ("status", &mut row.status),
        ] {
            if let Some(s) = v[k].as_str() {
                let s = s.trim();
                if s != f {
                    *f = s.into();
                    edit = true;
                }
            }
        }
        if edit {
            row.updated_at_ms = now_ms();
            row.revision = revision;
            row.from_session = None;
            changed = true
        }
    }
    Ok(changed)
}
pub fn write_memo(path: &Path, op: &str, p: &Value) -> Result<(bool, Value), String> {
    let ss = if op == "lumen_update_state" {
        session_scope(p)?
    } else {
        op.contains("Session")
    };
    let _l = io_lock(path)?;
    let cwd = text(p, "cwd");
    let stamp = now_ms();
    let summary = p.get("summary").and_then(Value::as_str).map(str::trim);
    if ss {
        let mut s = session(path, text(p, "session_id"), cwd)?;
        let mut changed = change_reqs(&mut s.requirements, op, p, s.revision + 1)?;
        if let Some(v) = summary {
            if v != s.summary {
                s.summary = v.into();
                s.summarized_turns = 0;
                changed = true
            }
        }
        if changed {
            s.revision += 1;
            s.updated_at_ms = stamp;
            save_session_state_unlocked(path, &s)?
        }
        Ok((true, session_view(&s)))
    } else {
        let mut s = project(path, cwd)?;
        let mut changed = change_reqs(&mut s.user_requirements, op, p, s.revision + 1)?;
        if let Some(v) = summary {
            if v != s.project_status.summary {
                s.project_status.summary = v.into();
                s.project_status.updated_at_ms = stamp;
                s.project_status.manual_summary = op == "setSummary";
                changed = true
            }
        }
        if changed {
            s.revision += 1;
            s.updated_at_ms = stamp;
            save_project(path, &s)?
        }
        Ok((false, project_view(&s)))
    }
}
