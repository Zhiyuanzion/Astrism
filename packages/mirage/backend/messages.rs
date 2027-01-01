pub fn dream_messages(
    current: &MirageState,
    digest: &SourceDigest,
    secret: &str,
) -> Result<Vec<Value>, String> {
    let tz_fallback = if digest.time_zone.trim().is_empty() {
        local_time_zone_offset()
    } else {
        digest.time_zone.trim().to_string()
    };
    let mut raw_logs = String::new();
    if !digest.legacy_memories.is_empty() {
        raw_logs.push_str("### Stella 历史静态记忆\n");
        for m in &digest.legacy_memories {
            let anchor = format_ts_with_tz(m.created_at_ms, Some(&tz_fallback))
                .map(|t| format!("[事件:{t} {tz_fallback}] "))
                .unwrap_or_default();
            raw_logs.push_str(&format!(
                "- [{}]{} {anchor}{}\n",
                m.tag,
                if m.pinned { "(置顶)" } else { "" },
                m.content
            ));
        }
    }
    if !digest.nexus_msgs.is_empty() {
        raw_logs.push_str("\n### Stella 近期对话\n");
        for (role, text, ts) in &digest.nexus_msgs {
            let anchor = format_ts_with_tz(*ts, Some(&tz_fallback))
                .map(|t| format!("[事件:{t} {tz_fallback}] "))
                .unwrap_or_default();
            raw_logs.push_str(&format!("- [{role}] {anchor}{text}\n"));
        }
    }
    if !digest.swarm_msgs.is_empty() {
        raw_logs.push_str("\n### Galaxia 群聊摘录\n");
        for (src, text, ts) in &digest.swarm_msgs {
            let anchor = format_ts_with_tz(*ts, Some(&tz_fallback))
                .map(|t| format!("[事件:{t} {tz_fallback}] "))
                .unwrap_or_default();
            raw_logs.push_str(&format!("- [{src}] {anchor}{text}\n"));
        }
    }
    if !digest.rollout_snippets.is_empty() {
        raw_logs.push_str("\n### Agent 会话日志摘录\n");
        for (src, text, ts) in &digest.rollout_snippets {
            let anchor = format_ts_with_tz(*ts, Some(&tz_fallback))
                .map(|t| format!("[事件:{t} {tz_fallback}] "))
                .unwrap_or_default();
            raw_logs.push_str(&format!("- [{src}] {anchor}{text}\n"));
        }
    }

    // Send only whole records. Omitted records stay untouched by the delta merge.
    let mut records = Vec::new();
    let mut remaining = 4000usize;
    for item in &current.items {
        if item.is_merged() {
            continue;
        }
        let record = serde_json::to_string(item).map_err(|e| {
            sanitize_extraction_error_with_secret(&format!("序列化已有记忆失败: {e}"), &secret)
        })?;
        let size = record.chars().count() + 1;
        if size <= remaining {
            records.push(record);
            remaining -= size;
        }
    }
    let existing_items_json = format!("[{}]", records.join(","));
    let system_prompt = r#"你是 Mirage 长期记忆整理引擎。
请阅读已有记忆与最新用户发言，只提炼真正值得跨会话长期保留的信息，输出严格 JSON（不要附加多余解释）：
{
  "summary_md": "精炼中文 Markdown 用户背景与长期偏好（<=400字，只写稳定偏好、常用环境与核心长期项目，不写流水账）",
  "items": [
    {
      "id": "可选，沿用已有 id",
      "category": "profile|preference|project|fact",
      "content": "简洁明确的中文长期记忆陈述",
      "temporal_state": "active|planned|completed|expired",
      "confidence": 90,
      "sources": ["nexus", "codex"],
      "sent_at": "源消息事件时间 ISO-8601（与保存时间 created_at_ms/updated_at_ms 区分）",
      "time_zone": "源事件时区，如 +08:00"
    }
  ],
  "conflicts_resolved": 0,
  "note": "一句话总结本轮整理变更"
}
严格规则：
1. items 只返回新增或修改的条目，修改必须沿用原 id，未列出的条目自动保留；不要改动已有置顶条目，也不要自行置顶任何条目。
2. 宁缺毋滥：只沉淀跨会话长期稳定的用户偏好、常用技术栈/环境、核心长期项目背景。没有新的长期信息时，items 返回空数组。
3. 不要把用户一次性的纠错、催促、情绪吐槽或针对单次任务的指令包装成永久「约束/规则」。
4. 严禁记录任何瞬态状态与流水账：包括但不限于 Agent/Stella 的工具清单、能力缺失、模式开关、会话挂载、进程 PID、构建/测试条数、临时 bug 排查过程、单次命令结果。若已有摘要或条目包含此类内容，必须从 summary_md 删除并将对应条目 temporal_state 设为 expired。
5. 若旧计划已完成或过时，将 temporal_state 更新为 completed 或 expired。
6. 严格区分「事件/源消息时间 (sent_at + time_zone)」与「保存时间 (created_at_ms / updated_at_ms)」，尽量保留原始日志中的事件时间锚点。"#;

    let user_prompt = format!(
        "当前保存时间戳(ms): {}（时区: {}）\n\n已有摘要:\n{}\n\n已有条目 JSON:\n{}\n\n待巩固多源日志:\n{}",
        now_ms(),
        tz_fallback,
        truncate_chars(&current.summary_md, 1600),
        truncate_chars(&existing_items_json, 4000),
        raw_logs,
    );

    let messages = vec![
        json!({ "role": "system", "content": system_prompt }),
        json!({ "role": "user", "content": user_prompt }),
    ];

    Ok(messages)
}
