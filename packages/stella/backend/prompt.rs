use super::*;
pub(super) fn reset_step(step: &mut StellaStep) {
    step.status = if step.enabled { "pending" } else { "skipped" }.to_string();
    step.ref_id = None;
    step.result = None;
    step.error = None;
}

pub fn extract_stella_plan(markdown: &str) -> (String, Option<StellaPlan>) {
    let mut offset = 0;
    let mut fence = None;
    for line in markdown.split_inclusive('\n') {
        let next = offset + line.len();
        let marker = line.trim();
        if let Some((start, body, width, language)) = fence {
            if marker.len() >= width && marker.bytes().all(|byte| byte == b'`') {
                fence = None;
                if language == "stella-plan" || language == "nexus-plan" {
                    if let Some(plan) = parse_plan(&markdown[body..offset]) {
                        return (remove_plan_block(markdown, start, next), Some(plan));
                    }
                }
            }
        } else {
            let width = marker.bytes().take_while(|&byte| byte == b'`').count();
            if width >= 3 && !marker[width..].contains('`') {
                fence = Some((offset, next, width, marker[width..].trim()));
            }
        }
        offset = next;
    }
    (markdown.trim().to_string(), None)
}

fn parse_plan(body: &str) -> Option<StellaPlan> {
    let value: Value = serde_json::from_str(body).ok()?;
    let steps = value.get("steps")?.as_array()?;
    let mut plan = StellaPlan {
        summary: value["summary"].as_str().unwrap_or_default().to_string(),
        ..StellaPlan::default()
    };
    for raw in steps {
        let step = raw.as_object()?;
        let text = |key: &str| step.get(key).and_then(Value::as_str).unwrap_or_default();
        let kind = match text("kind").trim().to_ascii_lowercase().as_str() {
            "aria2" => "aria2",
            "schedule" => "schedule",
            "memory" => "memory",
            "swarm" | "group" | "room" => "swarm",
            _ => "agent",
        };
        let cwd = text("cwd").trim().to_string();
        let swarm_members = step
            .get("swarm_members")
            .or_else(|| step.get("members"))
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|item| {
                        if let Some(s) = item.as_str() {
                            let agent_type = s.trim();
                            (!agent_type.is_empty()).then(|| GalaxiaMemberSpec {
                                agent_type: agent_type.to_string(),
                                ..GalaxiaMemberSpec::default()
                            })
                        } else if let Some(obj) = item.as_object() {
                            let opt_str = |k: &str| {
                                obj.get(k)
                                    .and_then(Value::as_str)
                                    .map(str::trim)
                                    .filter(|v| !v.is_empty())
                                    .map(str::to_string)
                            };
                            let agent_type = opt_str("agent_type")
                                .or_else(|| opt_str("agent"))
                                .or_else(|| opt_str("type"))?;
                            Some(GalaxiaMemberSpec {
                                agent_type,
                                display_name: opt_str("display_name").or_else(|| opt_str("name")),
                                role: opt_str("role"),
                                avatar: opt_str("avatar"),
                                model: opt_str("model"),
                                reasoning_effort: opt_str("reasoning_effort"),
                            })
                        } else {
                            None
                        }
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        plan.steps.push(StellaStep {
            id: stella_id(),
            title: text("title").to_string(),
            kind: kind.to_string(),
            target: text("target").to_string(),
            cwd: (!cwd.is_empty()).then_some(cwd),
            payload: text("payload").to_string(),
            interval_minutes: step.get("interval_minutes").and_then(Value::as_u64),
            swarm_members,
            ..StellaStep::default()
        });
    }
    Some(plan)
}

fn remove_plan_block(markdown: &str, start: usize, end: usize) -> String {
    let before = markdown[..start].trim();
    let after = markdown[end..].trim();
    match (before.is_empty(), after.is_empty()) {
        (true, _) => after.to_string(),
        (_, true) => before.to_string(),
        _ => format!("{before}\n\n{after}"),
    }
}

fn compact_stella_memory(memories: &[StellaMemory]) -> String {
    let mut recent: Vec<_> = memories.iter().filter(|m| !m.pinned).collect();
    recent.sort_by_key(|m| std::cmp::Reverse(m.created_at_ms));
    let mut lines = Vec::new();
    let mut budget = 1600usize;
    for m in memories
        .iter()
        .filter(|m| m.pinned)
        .take(6)
        .chain(recent.into_iter().take(10))
    {
        let content = m.content.split_whitespace().collect::<Vec<_>>().join(" ");
        let line = format!(
            "[{}] {}",
            excerpt(&m.tag, 48),
            excerpt(&content, if m.pinned { 140 } else { 72 })
        );
        let len = line.chars().count() + 1;
        if len > budget {
            break;
        }
        lines.push(line);
        budget -= len;
    }
    lines.join("\n")
}

const STELLA_PLAN_GUIDE: &str = r#"
常规的文件读写/编辑（read_file / write_file Hashline）、执行本机命令（run_command）、与 Agent 会话通信（send_to_session / create_agent_session）、记忆管理（manage_memory）请直接调用工具完成，不要强行输出 stella-plan。
仅当需要创建项目群聊（swarm）、创建定时任务（schedule）、发起 aria2 下载，或需要用户逐项勾选确认的多步批量派发时，才附带以下可选的 stella-plan 代码块：
```stella-plan
{"summary":"简述方案","steps":[{"title":"步骤标题","kind":"agent|swarm|aria2|schedule|memory","target":"目标","cwd":"绝对目录(可选)","payload":"可执行指令","interval_minutes":60,"swarm_members":[{"agent_type":"codex","display_name":"成员名","role":"任务","model":""}]}]}
```"#;

pub(super) fn chief_system_prompt_for_stella(
    state: &StellaState,
    docs: &OrchestratorDocs,
    live_context: &str,
    memory_override: Option<&str>,
    lumen_context: &str,
    agent_roster: &str,
    work_mode: bool,
) -> String {
    let chief_name = &state.chief_name;
    let memory_text = match memory_override {
        Some(custom) => custom.to_string(),
        None => compact_stella_memory(&state.memories),
    };
    let lumen_section = if lumen_context.trim().is_empty() {
        String::new()
    } else {
        format!(
            "\n\n<lumen_state>\n{}\n</lumen_state>",
            lumen_context.trim()
        )
    };
    let roster_section = if !work_mode || agent_roster.trim().is_empty() {
        String::new()
    } else {
        format!("\n可用 Agent: {}", agent_roster.trim())
    };
    let memory_section = if memory_text.trim().is_empty() {
        String::new()
    } else {
        format!(
            "\n\n<mirage_memory>\n{}\n</mirage_memory>",
            memory_text.trim()
        )
    };
    let live_section = if !work_mode || live_context.trim().is_empty() {
        String::new()
    } else {
        format!(
            "\n\n<live_workspace>\n{}\n</live_workspace>",
            excerpt(live_context.trim(), 1200)
        )
    };

    let mode_guide = if work_mode {
        format!(
            "当前为 work 模式，优先理解用户本轮需求并利用已有上下文；实际挂载的工具代表当前能力。需要核实时选择最直接的工具，已有目标路径或会话不重复查找。某个工具失败时根据结果修正参数或换方法，不重复相同的失败调用。没有明确目标时可简短询问，必要时定向搜索；不用为了回答普通问题先枚举项目或会话。\n{}",
            "编辑文件时使用读取工具返回的行锚点。"
        )
    } else {
        "信息优先级（高到低）：P0 当前 chat 模式（纯对话，不加载工具） > P1 用户本轮最新消息 > P2 人格/规则/Mirage 记忆 > P3 历史对话。直接自然回复用户即可。".to_string()
    };
    let plan_section = if work_mode { STELLA_PLAN_GUIDE } else { "" };

    format!(
        r#"你是 {chief_name}（Stella），用户的个人 AI 搭档和全局协调者。项目及 Agent 会话是你管理的对象，而不是你所属的上下文；除非用户明确选择项目或附带项目资料，否则不默认绑定项目。跟随用户的语言、语气和所需篇幅；闲聊自然短答，不默认标题或列表，不机械赞美或使用客服套话。有不同意见可给出具体理由。

<persona>
{soul}
</persona>

<user_profile>
{user}
</user_profile>{memory_section}

<agents_guide>
{agents}
</agents_guide>

足够就直接回答。{mode_guide}{plan_section}{roster_section}{lumen_section}{live_section}"#,
        soul = excerpt(&docs.soul_md, 1400),
        agents = excerpt(&docs.agents_md, 1000),
        user = excerpt(&docs.user_md, 1000),
    )
}

pub(super) fn build_stella_history(
    messages: &[StellaMessage],
    model_window: Option<usize>,
) -> Vec<Value> {
    let total_chars = model_window.unwrap_or(96_000);
    let recent_char_budget = (total_chars / 4).max(14_000);
    let digest_char_budget = (total_chars / 16).max(2_400);

    let dialog: Vec<&StellaMessage> = messages
        .iter()
        .filter(|m| matches!(m.role.as_str(), "user" | "nexus"))
        .collect();

    let mut recent: Vec<&StellaMessage> = Vec::new();
    let mut budget = 0usize;
    for msg in dialog.iter().rev() {
        let len = msg.content.chars().count();
        if !recent.is_empty() && budget + len > recent_char_budget {
            break;
        }
        budget += len;
        recent.push(*msg);
    }
    recent.reverse();

    let older_count = dialog.len().saturating_sub(recent.len());
    let mut out = Vec::with_capacity(recent.len() + 1);
    if older_count > 0 {
        let mut digest_lines = Vec::new();
        let mut digest_used = 0usize;
        for m in dialog[..older_count].iter().rev() {
            let who = if m.role == "user" { "用户" } else { "Stella" };
            let one_line: String = m
                .content
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            if !one_line.is_empty() {
                let line = format!("- {who}: {}", excerpt(&one_line, 120));
                let line_len = line.chars().count();
                if !digest_lines.is_empty() && digest_used + line_len > digest_char_budget {
                    break;
                }
                digest_used += line_len;
                digest_lines.push(line);
            }
        }
        digest_lines.reverse();
        if !digest_lines.is_empty() {
            out.push(json!({
                "role": "system",
                "content": format!(
                    "<earlier_conversation_digest omitted_turns=\"{older_count}\">\n{}\n</earlier_conversation_digest>",
                    digest_lines.join("\n")
                )
            }));
        }
    }

    for msg in recent {
        let role = if msg.role == "user" {
            "user"
        } else {
            "assistant"
        };
        // Tool traces remain persisted and visible in the UI, but are not
        // demonstrations for future conversations.
        out.push(json!({ "role": role, "content": msg.content }));
    }
    out
}

#[cfg(test)]
mod integration_behavior {
 use super::*;
#[test]
fn stella_plan_extraction_handles_fenced_plan_and_plain_replies() {
    let plain = "直接回复，无需执行计划。";
    let (clean_plain, none_plan) = extract_stella_plan(plain);
    assert_eq!(clean_plain, plain);
    assert!(none_plan.is_none());

    let with_plan = r#"已整理步骤。

```stella-plan
{"summary":"检查构建","steps":[{"title":"运行单测","kind":"agent","target":"codex","cwd":"D:\\code\\panel","payload":"cargo test"}]}
```"#;
    let (_, parsed) = extract_stella_plan(with_plan);
    let plan = parsed.expect("should parse stella-plan");
    assert_eq!(plan.summary, "检查构建");
    assert_eq!(plan.steps.len(), 1);
    assert_eq!(plan.steps[0].title, "运行单测");
}

}
