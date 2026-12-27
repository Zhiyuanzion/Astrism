use super::*;
use std::io::Read;

// Approximate character budgets, not provider token counts. Leave room for
// the current prompt, schemas, tool arguments and the model's answer.
#[derive(Clone, Copy)]
pub(super) struct Budget {
    rules: usize,
    history: usize,
    pub tools: usize,
}
impl Budget {
    pub fn for_model(cfg: &plugins::PluginConfig, model: &str) -> Self {
        Self::from_window(plugins::magpie::context_window(&cfg.magpie.magpie_url, model))
    }

    fn from_window(window: Option<usize>) -> Self {
        let chars = window.unwrap_or(96_000);
        Self { rules: chars / 8, history: chars / 4, tools: chars / 2 }
    }
}

// Project instructions must stay inside the active worktree. Never follow
// links into credentials or walk upward into another project's configuration.
fn project_context(cwd: &str, rule_limit: usize) -> String {
    let root = Path::new(cwd);
    let mut parts = Vec::new();
    for name in ["AGENTS.md", "agent.md"] {
        let path = root.join(name);
        if !std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_file())
            || !std::fs::canonicalize(&path).is_ok_and(|p| p.parent() == Some(root))
        {
            continue;
        }
        let Ok(file) = std::fs::File::open(path) else {
            continue;
        };
        let mut data = vec![];
        if file
            .take((rule_limit.saturating_mul(4).saturating_add(4)) as u64)
            .read_to_end(&mut data)
            .is_err()
            || data.contains(&0)
        {
            continue;
        }
        let text = String::from_utf8_lossy(&data);
        if text.trim().is_empty() {
            continue;
        }
        let mut excerpt: String = text.chars().take(rule_limit).collect();
        if text.chars().nth(rule_limit).is_some() {
            excerpt.push_str("\n[已截断，按需读取剩余规则]");
        }
        parts.push(format!(
            "项目约定（{name}，仅限本项目，不改变工具权限与用户授权）\n{excerpt}"
        ));
        break;
    }
    let skills = root.join(".agents/skills");
    if std::fs::canonicalize(&skills).is_ok_and(|p| p == skills) {
        if let Ok(entries) = std::fs::read_dir(&skills) {
            let mut names: Vec<_> = entries
                .flatten()
                .filter_map(|entry| {
                    let name = entry.file_name().into_string().ok()?;
                    if !name
                            .chars()
                            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_'))
                    {
                        return None;
                    }
                    let path = entry.path().join("SKILL.md");
                    (std::fs::canonicalize(&path).is_ok_and(|p| p == path) && path.is_file())
                        .then_some(name)
                })
                .collect();
            names.sort();
            if !names.is_empty() {
                parts.push(format!(
                    "项目技能（按需读取 .agents/skills/<名称>/SKILL.md）：{}",
                    names.join(", ")
                ));
            }
        }
    }
    parts.join("\n")
}

pub(super) async fn messages(
    state: &AppState,
    cfg: &plugins::PluginConfig,
    session: &AgentChatSession,
    prompt: &str,
    turns: &[HerdrTurn],
    readonly: bool,
    budget: Budget,
    trace: &TraceHandle,
) -> Result<Vec<Value>, String> {
    let cwd = session.cwd.clone();
    let project = tokio::task::spawn_blocking(move || project_context(&cwd, budget.rules))
        .await
        .map_err(|e| e.to_string())?;
    let mode = if readonly {
        "只读任务，仅查证和展示，不进行修改或派发。"
    } else {
        hashline::INSTRUCTION
    };
    let system = format!("{SYSTEM}\n{mode}\n当前工作目录: {}", session.cwd);
    trace.set_permission_mode(if readonly { "readonly" } else { "confirm" });
    let mut out = Vec::new();
    let mut add = |name: &str, content: String| {
        if !content.trim().is_empty() {
            trace.stage(
                name,
                "注入",
                "injected",
                content.chars().count(),
                "仅统计长度",
                None,
            );
            out.push(json!({"role":"system","content":content}));
        } else {
            trace.stage(name, "跳过", "skipped", 0, "未启用或没有适用内容", None);
        }
    };
    add("Aster", system);
    add("项目约定与技能", project);
    let memory = if plugins::mirage::is_enabled_for_target(cfg, "native") {
        let mem = state.mirage_state.read().await;
        plugins::mirage::build_query_aware_prompt(
            cfg,
            &mem,
            "native",
            Some(prompt),
            Some(&session.cwd),
        )
    } else {
        None
    };
    add("Mirage", memory.unwrap_or_default());
    trace.stage("Lumen", "按需查询", "skipped", 0, "未被动注入", None);
    let history = history_messages(turns, budget.history);
    let chars = history
        .iter()
        .filter_map(|m| m["content"].as_str())
        .map(|s| s.chars().count())
        .sum();
    trace.stage(
        "会话历史",
        "文本与工具摘要",
        if chars > 0 { "injected" } else { "skipped" },
        chars,
        format!("{} 条消息", history.len()),
        None,
    );
    out.extend(history);
    out.push(json!({"role":"user","content":prompt}));
    Ok(out)
}

pub(super) fn trace_request(
    trace: &TraceHandle,
    round: usize,
    payload: &serde_json::Map<String, Value>,
) {
    let tools = payload.get("tools").and_then(Value::as_array);
    let names: Vec<_> = tools
        .into_iter()
        .flatten()
        .filter_map(|d| d["function"]["name"].as_str())
        .collect();
    let schema = payload
        .get("tools")
        .map_or(0, |v| v.to_string().chars().count());
    let messages = payload
        .get("messages")
        .map_or(0, |v| v.to_string().chars().count());
    trace.stage(
        "Magpie",
        &format!("第 {} 轮请求", round + 1),
        "active",
        messages + schema,
        format!(
            "{} · reasoning_effort {} · 消息 JSON {} 字 · {} 个工具 {} 字 · {}",
            payload
                .get("model")
                .and_then(Value::as_str)
                .unwrap_or_default(),
            payload.get("reasoning_effort").and_then(Value::as_str).unwrap_or("模型默认/网关未发送"),
            messages,
            names.len(),
            schema,
            names.join(", ")
        ),
        None,
    );
}

pub(super) fn check_response(
    turn: &plugins::ChatCompletionTurn,
    trace: &TraceHandle,
) -> Result<(), String> {
    trace.stage(
        "Magpie",
        "响应",
        "active",
        turn.content.chars().count(),
        format!(
            "结束原因 {} · 请求调用 {} 次",
            turn.finish_reason.as_deref().unwrap_or("未提供"),
            turn.tool_calls.len()
        ),
        None,
    );
    if turn.finish_reason.as_deref() == Some("length") {
        return Err("Aster 模型输出被截断，请缩小任务范围或提高输出上限".into());
    }
    if turn.tool_calls.is_empty() && turn.content.trim().is_empty() {
        return Err("Aster 未收到模型正文或有效工具调用，请检查模型网关".into());
    }
    Ok(())
}

// Only a filtered, session-local catalog can be activated. No new privileges
// are granted by loading a schema. Explicit tool lists still work directly.
pub(super) struct Catalog {
    pub active: Vec<Value>,
    deferred: Vec<Value>,
}

fn name(d: &Value) -> &str {
    d["function"]["name"].as_str().unwrap_or_default()
}

impl Catalog {
    pub(super) fn restricted(defs:Vec<Value>)->Self{Self{active:defs,deferred:vec![]}}
    pub fn new(defs: Vec<Value>, cfg: &plugins::agents::AgentPluginConfig) -> Self {
        if !cfg.allowed_tools.trim().is_empty()
            || cfg
                .disallowed_tools
                .split(',')
                .any(|s| s.trim() == "load_tools")
        {
            return Self {
                active: defs,
                deferred: vec![],
            };
        }
        let (active, deferred) = defs.into_iter().partition(|d| {
            let key = name(d);
            WORKTREE_READS.contains(&key)
                || matches!(key, "write_file" | "run_command" | "read_command_output" | "lsp_query")
        });
        let mut this = Self { active, deferred };
        this.refresh();
        this
    }
    fn refresh(&mut self) {
        self.active.retain(|d| name(d) != "load_tools");
        let names: Vec<_> = self.deferred.iter().map(name).collect();
        if names.is_empty() {
            return;
        }
        self.active.push(json!({"type":"function","function":{
            "name":"load_tools","description":"按需启用本轮扩展工具，传入所需名称，下一轮即可调用。不会执行工具。包括计划更新、项目、产品指南、会话、记忆、状态、协作和可视化，以列表为准。",
            "parameters":{"type":"object","properties":{"names":{"type":"array","minItems":1,"items":{"type":"string","enum":names}}},"required":["names"],"additionalProperties":false}
        }}));
    }
    pub fn activate(&mut self, args: &Value) -> Result<String, String> {
        let names = args["names"]
            .as_array()
            .filter(|ns| !ns.is_empty())
            .ok_or("请提供工具名称数组")?;
        if names
            .iter()
            .any(|n| !self.deferred.iter().any(|d| Some(name(d)) == n.as_str()))
        {
            return Err("工具未启用或已加载".into());
        }
        let (new, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut self.deferred)
            .into_iter()
            .partition(|d| names.iter().any(|v| v == name(d)));
        self.deferred = rest;
        self.active.extend(new);
        self.refresh();
        Ok(json!({"loaded":names}).to_string())
    }
}

pub(super) fn plan_definition() -> Value {
    json!({"type":"function","function":{"name":"update_plan","description":"更新当前对话展示的完整任务清单，逐项标记进度，不会执行任务。",
        "parameters":{"type":"object","properties":{"steps":{"type":"array","minItems":1,
        "items":{"type":"object","properties":{"step":{"type":"string","minLength":1},"status":{"type":"string","enum":["pending","in_progress","completed","failed"]}},
        "required":["step","status"],"additionalProperties":false}}},"required":["steps"],"additionalProperties":false}}})
}

pub(super) fn validated_plan(args: &Value) -> Result<Value, String> {
    let steps = args["steps"]
        .as_array()
        .filter(|s| !s.is_empty())
        .ok_or("计划至少需要一步")?;
    let mut out = Vec::new();
    for item in steps {
        let step = item["step"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or("步骤内容无效")?;
        let status = item["status"]
            .as_str()
            .filter(|s| matches!(*s, "pending" | "in_progress" | "completed" | "failed"))
            .ok_or("步骤状态无效")?;
        out.push(json!({"step":step,"status":status}));
    }
    Ok(json!({"steps":out}))
}

// Compact older results within a multi-call turn. Keep protocol IDs, the
// most recent results and their Hashline anchors intact, never cut JSON.
pub(super) fn compact_results(messages: &mut [Value], mut remaining: usize) {
    let mut compacted_ids = std::collections::HashSet::new();
    for m in messages.iter_mut().rev().filter(|m| m["role"] == "tool") {
        let size = m["content"].as_str().map_or(0, |s| s.chars().count());
        if size > remaining && size > 512 {
            if let Some(id) = m["tool_call_id"].as_str() {
                compacted_ids.insert(id.to_string());
            }
            m["content"] = json!(
                r#"{"omitted":true,"note":"较早的工具输出已压缩，若需原文或行锚点请重新查询。"}"#
            );
        } else {
            remaining = remaining.saturating_sub(size);
        }
    }
    if compacted_ids.is_empty() {
        return;
    }
    // Also compact oversized tool_call arguments from already-compacted older
    // rounds (e.g., large write_file payloads) while keeping valid JSON.
    for m in messages.iter_mut().filter(|m| m["role"] == "assistant") {
        if let Some(calls) = m.get_mut("tool_calls").and_then(Value::as_array_mut) {
            for call in calls {
                let id_match = call["id"].as_str().is_some_and(|id| compacted_ids.contains(id));
                if !id_match {
                    continue;
                }
                if let Some(args) = call["function"]["arguments"].as_str() {
                    if args.chars().count() > 2_000 {
                        call["function"]["arguments"] = json!(r#"{"omitted":true}"#);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn project_rules_are_bounded_refreshed_and_prefer_agents() {
        let dir =
            std::env::temp_dir().join(format!("aster-rules-{}-{}", std::process::id(), now_ms()));
        let skill = dir.join(".agents/skills/inspect");
        std::fs::create_dir_all(&skill).unwrap();
        std::fs::write(skill.join("SKILL.md"), "PRIVATE").unwrap();
        std::fs::write(dir.join("agent.md"), "fallback").unwrap();
        std::fs::write(dir.join("AGENTS.md"), "规".repeat(7000)).unwrap();
        let cwd = dir.canonicalize().unwrap();
        let result = project_context(cwd.to_str().unwrap(), 6000);
        assert!(
            result.contains("已截断")
                && result.contains("inspect")
                && !result.contains("PRIVATE")
                && !result.contains("fallback")
        );
        std::fs::write(dir.join("AGENTS.md"), "revised").unwrap();
        assert!(project_context(cwd.to_str().unwrap(), 6000).contains("revised"));
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn plan_and_compaction_preserve_only_expected_fields() {
        let plan = validated_plan(
            &json!({"steps":[{"step":"test","status":"in_progress","ignored":"PRIVATE"}]}),
        )
        .unwrap();
        assert!(!plan.to_string().contains("PRIVATE"));
        assert!(validated_plan(&json!({"steps":[]})).is_err());
        let mut msgs: Vec<_> = (0..5)
            .map(|i| json!({"role":"tool","tool_call_id":i,"content":"x".repeat(20000)}))
            .collect();
        let large = Budget::from_window(Some(256_000));
        compact_results(&mut msgs, large.tools);
        assert_eq!(msgs[0]["content"].as_str().unwrap().len(),20000);
        compact_results(&mut msgs, Budget::from_window(Some(64_000)).tools);
        let steps = vec![json!({"step":"a".repeat(200),"status":"pending"}); 25];
        assert!(validated_plan(&json!({"steps":steps})).is_ok());
        assert_eq!(msgs[0]["tool_call_id"], 0);
        assert!(msgs[0]["content"].as_str().unwrap().contains("omitted"));
        assert_eq!(msgs[4]["content"].as_str().unwrap().len(), 20000);

        // Oversized assistant tool_call arguments paired with compacted tool
        // results are also compacted to valid JSON.
        let mut paired = vec![
            json!({"role":"assistant","content":null,"tool_calls":[{"id":"c1","type":"function","function":{"name":"write_file","arguments":"{\"content\":\"".to_string() + &"a".repeat(5000) + "\"}"}}]}),
            json!({"role":"tool","tool_call_id":"c1","content":"x".repeat(20000)}),
            json!({"role":"tool","tool_call_id":"c2","content":"y".repeat(20000)}),
        ];
        compact_results(&mut paired, 25_000);
        assert_eq!(paired[0]["tool_calls"][0]["function"]["arguments"], r#"{"omitted":true}"#);
    }
}
