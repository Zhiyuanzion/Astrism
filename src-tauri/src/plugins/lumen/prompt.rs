use super::*;

pub fn format_active_work_section(
    next_action: &str,
    waiting_on: &str,
    key_identifiers: &[String],
    budget: usize,
) -> String {
    let next = normalize_anchor_text(next_action);
    let waiting = normalize_anchor_text(waiting_on);
    if next.is_empty() && waiting.is_empty() && key_identifiers.is_empty() {
        return String::new();
    }
    let header = "## Active work\n";
    if budget <= header.trim_end().chars().count() + 8 {
        return String::new();
    }
    let mut section = String::from(header);
    if !next.is_empty() {
        let prefix = "- 下一步：";
        let avail = budget.saturating_sub(section.chars().count() + prefix.chars().count() + 1);
        if avail >= 6 {
            section.push_str(prefix);
            section.push_str(&truncate_chars(&next, avail));
            section.push('\n');
        }
    }
    if !waiting.is_empty() {
        let prefix = "- 等待中：";
        let avail = budget.saturating_sub(section.chars().count() + prefix.chars().count() + 1);
        if avail >= 6 {
            section.push_str(prefix);
            section.push_str(&truncate_chars(&waiting, avail));
            section.push('\n');
        }
    }
    if !key_identifiers.is_empty() {
        let prefix = "- 关键标识：";
        let base_len = section.chars().count() + prefix.chars().count();
        if base_len < budget {
            let mut joined = String::new();
            for id in key_identifiers {
                let sep = if joined.is_empty() { "" } else { ", " };
                let needed = base_len + joined.chars().count() + sep.chars().count() + id.chars().count();
                if needed > budget {
                    break;
                }
                joined.push_str(sep);
                joined.push_str(id);
            }
            if !joined.is_empty() {
                section.push_str(prefix);
                section.push_str(&joined);
                section.push('\n');
            }
        }
    }
    let trimmed = section.trim_end();
    if trimmed.chars().count() > header.trim_end().chars().count() {
        trimmed.to_string()
    } else {
        String::new()
    }
}

pub fn format_state_prompt(state: &LumenState, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let ps = &state.project_status;
    let has_status = !ps.branch.trim().is_empty()
        || !ps.dirty_files.is_empty()
        || !ps.recent_commits.is_empty()
        || !ps.summary.trim().is_empty();
    let has_reqs = !state.user_requirements.is_empty();
    let has_trail = !state.work_trail.is_empty();
    let key_identifiers = collect_project_key_identifiers(state, &[]);
    let has_active_work = !state.active_work.next_action.trim().is_empty()
        || !state.active_work.waiting_on.trim().is_empty()
        || !key_identifiers.is_empty();
    if !has_active_work && !has_status && !has_reqs && !has_trail {
        return String::new();
    }

    let open = format!("<lumen_state cwd=\"{}\">\n", state.cwd.trim());
    let close = "\n</lumen_state>";
    let overhead = open.chars().count() + close.chars().count();
    if max_chars <= overhead + 16 {
        return truncate_chars(&open, max_chars);
    }
    let mut remaining = max_chars.saturating_sub(overhead);
    let mut body = String::new();

    if has_active_work && remaining > 24 {
        let budget = if has_status || has_reqs || has_trail {
            remaining.min((max_chars * 35) / 100).max(remaining.min(80))
        } else {
            remaining
        };
        let active_section = format_active_work_section(
            &state.active_work.next_action,
            &state.active_work.waiting_on,
            &key_identifiers,
            budget,
        );
        if !active_section.is_empty() {
            let len = active_section.chars().count();
            body.push_str(&active_section);
            remaining = remaining.saturating_sub(len);
        }
    }

    if has_status && remaining > 24 {
        let header = if body.is_empty() {
            "## 项目现状\n"
        } else {
            "\n\n## 项目现状\n"
        };
        let mut section = String::from(header);
        if !ps.branch.trim().is_empty() {
            section.push_str(&format!("- 分支：{}\n", ps.branch.trim()));
        }
        if !ps.summary.trim().is_empty() {
            section.push_str(&format!(
                "- 摘要：{}\n",
                ps.summary.trim().replace('\n', " ")
            ));
        }
        if !ps.dirty_files.is_empty() {
            let preview = ps
                .dirty_files
                .iter()
                .take(8)
                .cloned()
                .collect::<Vec<_>>()
                .join(", ");
            let extra = ps.dirty_files.len().saturating_sub(8);
            if extra > 0 {
                section.push_str(&format!(
                    "- 未提交改动（{}）：{} 等\n",
                    ps.dirty_files.len(),
                    preview
                ));
            } else {
                section.push_str(&format!(
                    "- 未提交改动（{}）：{}\n",
                    ps.dirty_files.len(),
                    preview
                ));
            }
        }
        if !ps.recent_commits.is_empty() {
            section.push_str("- 最近提交：");
            let commits = ps
                .recent_commits
                .iter()
                .take(3)
                .cloned()
                .collect::<Vec<_>>()
                .join(" | ");
            section.push_str(&commits);
            section.push('\n');
        }
        let budget = if has_reqs || has_trail {
            let share = (remaining * 55) / 100;
            remaining
                .min((max_chars * 40) / 100)
                .min(share)
                .max(remaining.min(60))
        } else {
            remaining
        };
        let sliced = truncate_chars(section.trim_end(), budget);
        let len = sliced.chars().count();
        if len > header.trim().chars().count() {
            body.push_str(&sliced);
            remaining = remaining.saturating_sub(len);
        }
    }

    if has_reqs && remaining > 24 {
        let mut active: Vec<&UserRequirement> = state
            .user_requirements
            .iter()
            .filter(|r| r.status != "done")
            .collect();
        active.sort_by_key(|r| match r.status.as_str() {
            "active" => 0,
            "paused" => 1,
            _ => 2,
        });
        let done_count = state
            .user_requirements
            .iter()
            .filter(|r| r.status == "done")
            .count();

        let header = if body.is_empty() {
            "## 用户需求\n"
        } else {
            "\n\n## 用户需求\n"
        };
        if remaining > header.chars().count() + 12 {
            let mut section = String::from(header);
            for req in active.iter().take(12) {
                let tag = if req.status == "paused" {
                    "暂停"
                } else {
                    "进行中"
                };
                let detail = req.detail.trim().replace('\n', " ");
                let line = if detail.is_empty() {
                    format!("- [{tag}] {}\n", req.title.trim())
                } else {
                    format!(
                        "- [{tag}] {}：{}\n",
                        req.title.trim(),
                        truncate_chars(&detail, 80)
                    )
                };
                if section.chars().count() + line.chars().count() > remaining {
                    break;
                }
                section.push_str(&line);
            }
            if done_count > 0 {
                let line = format!("- （已完成 {done_count} 项需求）\n");
                if section.chars().count() + line.chars().count() <= remaining {
                    section.push_str(&line);
                }
            }
            let trimmed_section = section.trim_end();
            if trimmed_section.chars().count() > header.trim().chars().count() {
                let len = trimmed_section.chars().count();
                body.push_str(trimmed_section);
                remaining = remaining.saturating_sub(len);
            }
        }
    }

    if has_trail && remaining > 24 {
        let header = if body.is_empty() {
            "## 近期工作轨迹\n"
        } else {
            "\n\n## 近期工作轨迹\n"
        };
        if remaining > header.chars().count() + 12 {
            let mut section = String::from(header);
            for ev in state.work_trail.iter().take(8) {
                let files = if ev.files.is_empty() {
                    String::new()
                } else {
                    format!(" [{}]", ev.files.iter().take(3).cloned().collect::<Vec<_>>().join(", "))
                };
                let line = format!(
                    "- [{}|{}] {}{}\n",
                    ev.kind,
                    ev.actor,
                    ev.title.trim().replace('\n', " "),
                    files
                );
                if section.chars().count() + line.chars().count() > remaining {
                    break;
                }
                section.push_str(&line);
            }
            let trimmed_section = section.trim_end();
            if trimmed_section.chars().count() > header.trim().chars().count() {
                body.push_str(trimmed_section);
            }
        }
    }

    if body.trim().is_empty() {
        return String::new();
    }
    format!("{open}{}{close}", body.trim_end())
}

/// Format a project's Lumen state into a compact prompt context block,
/// strictly bounded by `max_chars`.
pub fn format_prompt_context(config_path: &Path, cwd: &str, max_chars: usize) -> String {
    if cwd.trim().is_empty() || max_chars == 0 {
        return String::new();
    }
    let state = load_project_state(config_path, cwd);
    format_state_prompt(&state, max_chars)
}

/// Format a session's rolling summary and current anchor into a context block
/// injected into the session's agent turns, strictly bounded by `max_chars`.
pub fn format_session_prompt_context(
    config_path: &Path,
    session_id: &str,
    cwd: &str,
    max_chars: usize,
) -> String {
    let sid = session_id.trim();
    if sid.is_empty() || max_chars < 120 {
        return String::new();
    }
    let state = load_session_state(config_path, sid, cwd);
    format_session_prompt_block(&state, max_chars)
}

pub fn format_session_prompt_block(state: &SessionLumenState, max_chars: usize) -> String {
    let active_reqs: Vec<&UserRequirement> = state
        .requirements
        .iter()
        .filter(|r| r.status != "done" && !r.title.trim().is_empty())
        .collect();
    if state.summary.trim().is_empty()
        && state.goal.trim().is_empty()
        && state.active_work.is_empty()
        && active_reqs.is_empty()
    {
        return String::new();
    }
    let open = "<lumen_session_summary>\n以下是该会话较早对话的滚动压缩摘要，请结合近期未压缩消息从中断处继续工作，不要向用户复述本摘要。\n";
    let close = "\n</lumen_session_summary>";
    let overhead = open.chars().count() + close.chars().count();
    if max_chars <= overhead + 40 {
        return String::new();
    }
    let budget = max_chars - overhead;
    let used = |secs: &[String]| -> usize {
        if secs.is_empty() {
            0
        } else {
            secs.iter().map(|s| s.chars().count()).sum::<usize>() + 2 * (secs.len() - 1)
        }
    };
    let mut sections: Vec<String> = Vec::new();

    if !state.goal.trim().is_empty() {
        let avail = budget.saturating_sub(used(&sections) + 16);
        if avail >= 20 {
            sections.push(format!("## 会话目标\n{}", truncate_chars(state.goal.trim(), avail.min(240))));
        }
    }
    if !state.active_work.is_empty() {
        let remaining = budget.saturating_sub(used(&sections) + 2);
        let aw_budget = remaining.min(400);
        if aw_budget >= 80 {
            let aw = format_active_work_section(
                &state.active_work.next_action,
                &state.active_work.waiting_on,
                &state.active_work.key_identifiers,
                aw_budget,
            );
            if !aw.trim().is_empty() {
                sections.push(aw.trim_end().to_string());
            }
        }
    }
    if !state.summary.trim().is_empty() {
        let header = "## 会话压缩摘要\n";
        let remaining = budget.saturating_sub(used(&sections) + 2 + header.chars().count());
        if remaining >= 60 {
            sections.push(format!(
                "{header}{}",
                truncate_chars(state.summary.trim(), remaining)
            ));
        }
    }
    if !active_reqs.is_empty() {
        let header = "## 会话需求";
        let remaining = budget.saturating_sub(used(&sections) + 2 + header.chars().count());
        if remaining >= 24 {
            let mut sec = String::from(header);
            for r in active_reqs.iter().take(8) {
                let line = format!("\n- [{}] {}", r.status, truncate_chars(r.title.trim(), 60));
                if sec.chars().count() + line.chars().count() > remaining + header.chars().count() {
                    break;
                }
                sec.push_str(&line);
            }
            if sec.chars().count() > header.chars().count() {
                sections.push(sec);
            }
        }
    }
    let body = sections.join("\n\n");
    format!("{open}{body}{close}")
}

/// Mark the cached project architecture map as dirty so Iris knows to rebuild.
pub fn mark_arch_dirty(config_path: &Path, cwd: &str) {
    let trimmed = cwd.trim();
    if trimmed.is_empty() {
        return;
    }
    let Ok(_guard) = io_lock(config_path) else { return; };
    let mut state = load_project_state_unlocked(config_path, trimmed);
    state.cwd = trimmed.to_string();
    let now = now_ms();
    match &mut state.arch_cache {
        Some(Value::Object(map)) => {
            map.insert("dirty".to_string(), Value::Bool(true));
            map.insert("dirty_at_ms".to_string(), json!(now));
        }
        _ => {
            state.arch_cache = Some(json!({ "dirty": true, "dirty_at_ms": now }));
        }
    }
    state.updated_at_ms = now;
    let _ = save_project_state_unlocked(config_path, &state);
}

/// Save a freshly computed architecture graph into Lumen's project cache.
pub fn save_arch_cache(config_path: &Path, cwd: &str, mut arch: Value) -> Result<(), String> {
    let trimmed = cwd.trim();
    if trimmed.is_empty() {
        return Err("项目路径不能为空".to_string());
    }
    let now = now_ms();
    if let Some(map) = arch.as_object_mut() {
        map.entry("dirty".to_string())
            .or_insert_with(|| Value::Bool(false));
        map.entry("cached_at_ms".to_string())
            .or_insert_with(|| json!(now));
    }
    let _guard = io_lock(config_path)?;
    let mut state = load_project_state_unlocked(config_path, trimmed);
    state.cwd = trimmed.to_string();
    state.arch_cache = Some(arch);
    state.updated_at_ms = now;
    save_project_state_unlocked(config_path, &state)
}

/// Emit the `"lumen-updated"` Tauri event with the updated state snapshot.
pub fn emit_updated(app: &AppHandle, state: &LumenState) {
    let _ = app.emit(EVENT_UPDATED, state);
}

