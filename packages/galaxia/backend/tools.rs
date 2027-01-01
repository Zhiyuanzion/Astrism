use super::*;

fn opt_str_vec(args:&Value,key:&str)->Vec<String>{
    args[key].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::trim)
        .filter(|v|!v.is_empty()).map(str::to_owned).collect()
}

pub async fn dispatch(store:&Store,mut request:Value)->Reply {
    let args=request["arguments"].take();
    let meta=&request["context"];
    match request["name"].as_str().unwrap_or("") {
        "galaxia_list_agents"=>{
            let catalog=Catalog::load().await?;
            let agents=catalog.enabled().map(|a|json!({
                "agent_type":a.agent_type,"plugin_id":a.plugin_id,"name":a.name,
                "installed":a.available,"capabilities":a.capabilities
            })).collect::<Vec<_>>();
            Ok(json!({"agents":agents}))
        }
        "galaxia_disperse"=>handle_galaxia_disperse(store,args,meta).await,
        "galaxia_handoff"=>handle_galaxia_handoff(store,args,meta).await,
        _=>Err("未知 Galaxia 工具".into())
    }
}

async fn handle_galaxia_disperse(
    store:&Store,
    args: Value,
    meta: &Value,
) -> Reply {
    let Some(raw_tasks) = args.get("tasks").and_then(Value::as_array) else {
        return Err(String::from(
            "galaxia_disperse 需要提供 tasks 数组",
        ));
    };
    if raw_tasks.is_empty() {
        return Err("galaxia_disperse 的 tasks 不能为空".to_string());
    }
    let mut tasks = Vec::with_capacity(raw_tasks.len());
    for (idx, item) in raw_tasks.iter().enumerate() {
        let agent = opt_str(item, "agent")
            .ok_or_else(|| format!("tasks[{idx}] 缺少 agent"))?;
        let task = opt_str(item, "task")
            .ok_or_else(|| format!("tasks[{idx}] 缺少 task"))?;
        tasks.push(McpDelegateTask {
            id: opt_str(item, "id").unwrap_or_else(|| format!("t{}", idx + 1)),
            agent,
            role: opt_str(item, "role").unwrap_or_else(|| "子任务执行".into()),
            task,
            files_boundary: opt_str_vec(item, "files_boundary"),
            thinking: opt_str(item, "thinking"),
            model: opt_str(item, "model"),
            permission_mode: opt_str(item, "permission_mode"),
            cwd: opt_str(item, "cwd"),
        });
    }

    let preview_only = args
        .get("preview_only")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let session_id = opt_str(meta,"sessionId").or_else(||opt_str(&args,"session_id"));
    let sess_cwd=opt_str(meta,"cwd");
    let sess_agent=opt_str(meta,"agent");
    let sess_title=opt_str(meta,"title");
    let cwd = opt_str(&args, "cwd").or(sess_cwd).unwrap_or_default();
    let goal = opt_str(&args, "goal");

    if preview_only {
        let preview_tasks: Vec<Value> = tasks
            .iter()
            .map(|t| {
                json!({
                    "id": t.id,
                    "agent": t.agent,
                    "role": t.role,
                    "task": t.task,
                    "files_boundary": t.files_boundary,
                    "thinking": t.thinking,
                    "model": t.model,
                    "permission_mode": t.permission_mode,
                    "cwd": t.cwd,
                })
            })
            .collect();
        return Ok(json!({
            "ok": true,
            "preview_only": true,
            "goal": goal,
            "cwd": cwd,
            "session_id": session_id.unwrap_or_default(),
            "tasks": preview_tasks,
        }));
    }

    let req = McpDelegateRequest {
        goal,
        session_id,
        source_title: sess_title,
        caller_agent: sess_agent,
        cwd,
        tasks,
    };

    delegate_via_mcp(store,req)
        .await
}

async fn handle_galaxia_handoff(
    store:&Store,
    args: Value,
    meta: &Value,
) -> Reply {
    let target_agent = opt_str(&args, "target_agent")
        .ok_or_else(|| "galaxia_handoff 缺少 target_agent".to_string())?;
    let context = opt_str(&args, "context")
        .ok_or_else(|| "galaxia_handoff 缺少 context".to_string())?;
    let session_id = opt_str(meta,"sessionId").or_else(||opt_str(&args,"session_id"));
    let sess_cwd=opt_str(meta,"cwd");
    let sess_agent=opt_str(meta,"agent");
    let sess_title=opt_str(meta,"title");
    let cwd = opt_str(&args, "cwd").or(sess_cwd).unwrap_or_default();
    let req = McpHandoffRequest {
        target_agent,
        role: opt_str(&args, "role").unwrap_or_else(|| "接管协作".into()),
        reason: opt_str(&args, "reason").unwrap_or_else(|| "主代理发起移交".into()),
        context,
        thinking: opt_str(&args, "thinking"),
        permission_mode: opt_str(&args, "permission_mode"),
        session_id,
        source_title: sess_title,
        caller_agent: sess_agent,
        cwd,
    };

    handoff_via_mcp(store,req)
        .await
}
