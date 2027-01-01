//! Common implementation for the model-assisted project and session commands.
//! The only history operation is session.history (read). Commit advances the
//! derived cursor only after a successful response and a current checkpoint.
use super::*;
use astrism_runtime::host;
fn part<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    v[k].as_str().map(str::trim).filter(|s| !s.is_empty())
}
async fn complete(
    settings: &Value,
    model: &str,
    cwd: &str,
    messages: Vec<Value>,
) -> Result<String, String> {
    let provider = part(settings, "synthesis_provider").unwrap_or(DEFAULT_SYNTHESIS_PROVIDER);
    let response = if provider == DEFAULT_SYNTHESIS_PROVIDER {
        if model.is_empty() {
            return Err("请先配置 Lumen 合成模型或选择会话模型".into());
        }
        host("model.chat", json!({"model":model,"messages":messages})).await?
    } else {
        host("model.synthesize",json!({"provider":provider,"cli_path":settings["synthesis_cli_path"].as_str().unwrap_or(""),"model":settings["synthesis_cli_model"].as_str().unwrap_or(""),"scope":format!("lumen:{}",normalize_cwd(cwd)),"messages":messages})).await?
    };
    response["content"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| "合成模型没有返回正文".into())
}

pub(super) async fn synthesize(
    path: &Path,
    settings: &Value,
    cfg: &Config,
    command: &str,
    p: &Value,
) -> Reply {
    let began = now_ms();
    let project = command == "synthesizeProject";
    let force = p["force"].as_bool().unwrap_or(false);
    let mut sessions: Vec<Value> = decode(
        host(
            "session.list",
            if let Some(cwd) = part(p, "cwd") {
                json!({"cwd":cwd})
            } else {
                json!({})
            },
        )
        .await?,
    )?;
    sessions.sort_by_key(|v| std::cmp::Reverse(v["updated_ms"].as_u64().unwrap_or_default()));
    let sid = part(p, "session_id").unwrap_or("");
    let meta = if project {
        sessions.first()
    } else {
        sessions.iter().find(|v| v["id"] == sid)
    };
    let cwd = part(p, "cwd")
        .or_else(|| meta.and_then(|m| part(m, "cwd")))
        .unwrap_or("");
    let model = part(settings, "synthesis_model")
        .or_else(|| meta.and_then(|m| part(m, "model")))
        .or_else(|| part(p, "model"))
        .unwrap_or("");
    if project {
        if cwd.is_empty() {
            return Err("请选择项目".into());
        }
        let current = refresh_git_status(path, cwd)?;
        let rows = sessions
            .iter()
            .filter(|v| {
                v["cwd"]
                    .as_str()
                    .is_some_and(|s| normalize_cwd(s) == normalize_cwd(cwd))
            })
            .map(|v| {
                let s = load_session_state(path, v["id"].as_str().unwrap_or(""), cwd);
                format!(
                    "- [{}|{}] {} | 目标: {} | 摘要: {}",
                    v["agent"].as_str().unwrap_or(""),
                    s.session_id,
                    v["title"].as_str().unwrap_or(""),
                    s.goal,
                    s.summary
                )
            })
            .collect::<Vec<_>>();
        let raw = complete(settings, model, cwd, project_messages(cwd, &current, &rows)).await?;
        let data = commit_project(
            path,
            cwd.into(),
            &current,
            parse_project_synthesis(&raw)?,
            force,
            began,
        )?;
        return Ok(with_trail(project_snapshot(path, cfg, settings.clone(), &data)).await);
    }
    let sid = require_session_id(sid)?;
    let current = load_session_state(path, &sid, cwd);
    if !current.load_error.is_empty() {
        return Err(current.load_error);
    }
    let title = meta.and_then(|m| part(m, "title")).unwrap_or("");
    let agent = meta.and_then(|m| part(m, "agent")).unwrap_or("");
    let (digest, batch) = if let Some(parts) = p["messages"].as_array().filter(|s| !s.is_empty()) {
        (format_messages_digest(parts), None)
    } else {
        let turns: Vec<HerdrTurn> =
            decode(host("session.history", json!({"session_id":sid})).await?)?;
        let start = current.summarized_turns;
        if start > turns.len() {
            return Err("原会话记录比已压缩记录短，保留现有摘要与游标".into());
        }
        if start == turns.len() {
            return Ok(with_trail(session_snapshot(&current)).await);
        }
        let n = if part(settings, "synthesis_provider").unwrap_or(DEFAULT_SYNTHESIS_PROVIDER)
            == DEFAULT_SYNTHESIS_PROVIDER
            && !model.is_empty()
        {
            let info = host("model.info", json!({"model":model})).await?;
            let overhead = serde_json::to_vec(
                &json!({"model":model,"messages":session_messages(cwd,&sid,title,&current,"")}),
            )
            .map_err(|e| e.to_string())?
            .len();
            info["contextWindow"].as_u64().map(|w| {
                (w as usize)
                    .saturating_mul(3)
                    .saturating_mul(cfg.aster_compaction_percent)
                    .saturating_div(100)
                    .saturating_sub(overhead)
            })
        } else {
            None
        };
        let (digest, used) = format_rolling_turns_digest(&turns[start..], n);
        (digest, Some((start, used, turns.len())))
    };
    let raw = complete(
        settings,
        model,
        cwd,
        session_messages(cwd, &sid, title, &current, &digest),
    )
    .await?;
    let data = commit_session(
        path,
        cwd.into(),
        sid,
        &current,
        parse_session_synthesis(&raw)?,
        force,
        began,
        batch,
        agent,
        cfg.max_trail_items,
    )?;
    Ok(with_trail(session_snapshot(&data)).await)
}
