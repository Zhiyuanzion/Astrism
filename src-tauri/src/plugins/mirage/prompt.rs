use super::*;

pub fn prompt_items<'a>(
    state: &'a MirageState,
    target_key: &'a str,
) -> impl Iterator<Item = &'a MirageMemoryItem> + 'a {
    state.items.iter().filter(move |item| {
        let scope = normalize_scope(&item.scope);
        item.is_active_unmerged()
            && !item.content.trim().is_empty()
            && (scope == "global" || scope == target_key)
    })
}

/// A small memory brief and one-line index. Use in-memory state, without
/// BM25, cross-agent transcript loading, or full item content.
pub fn context_index(cfg:&PluginConfig,state:&MirageState,target:&str) -> String {
    if !is_enabled_for_target(cfg, target) { return String::new(); }
    let target = canonical_target_key(target);
    let mut budget = cfg.mirage().max_prompt_chars.min(1600);
    let mut lines = Vec::new();
    let summary = strip_injected_memory_blocks(&state.summary_md).split_whitespace().collect::<Vec<_>>().join(" ");
    if !summary.is_empty() && budget > 20 {
        let line = format!("稳定记忆摘要：{}",truncate_chars(&summary,budget.saturating_sub(10).min(650)));
        budget = budget.saturating_sub(line.chars().count()+1);
        lines.push(line);
    }
    let mut items: Vec<_> = prompt_items(state, &target).collect();
    items.sort_by(|a,b|b.pinned.cmp(&a.pinned).then_with(||b.updated_at_ms.cmp(&a.updated_at_ms)));
    for item in items.into_iter().take(10) {
        let content = strip_injected_memory_blocks(&item.content).split_whitespace().collect::<Vec<_>>().join(" ");
        if content.is_empty() { continue; }
        let line = format!("[{}{}] {}",if item.pinned {"置顶 · "} else {""},category_label(&item.category),
            truncate_chars(&content,if item.pinned {120} else {60}));
        let n = line.chars().count()+1;
        if n > budget { break; }
        budget-=n;
        lines.push(line);
    }
    lines.join("\n")
}

pub fn stella_context_index(cfg:&PluginConfig,state:&MirageState) -> String {
    context_index(cfg, state, STELLA_TARGET)
}

/// Apply the trusted recipient's visibility before ranking, so private items
/// cannot affect relevance or crowd out visible hits. Filters only narrow it.
pub fn recall_for_target(
    state: &MirageState,
    target: &str,
    query: &str,
    scope: Option<&str>,
    category: Option<&str>,
    limit: usize,
) -> Vec<MirageSearchHit> {
    let target = canonical_target_key(target);
    if target.is_empty() || query.trim().is_empty() {
        return Vec::new();
    }
    let scope = specific_filter(scope).map(normalize_scope);
    let category = specific_filter(category).map(normalize_category);
    let visible = prompt_items(state, &target).filter(|item| {
        scope.as_deref().is_none_or(|s| normalize_scope(&item.scope) == s)
            && category.as_deref().is_none_or(|c| item.category == c)
    });
    search_memories(visible, query, limit)
}

pub fn stella_recall(state: &MirageState, query: &str, limit: usize) -> Vec<MirageSearchHit> {
    recall_for_target(state, STELLA_TARGET, query, None, None, limit.max(1))
}

/// Render relevant and pinned memories for a target directly from in-memory Mirage state.
pub fn build_query_aware_prompt(
    cfg: &PluginConfig,
    state: &MirageState,
    target: &str,
    query: Option<&str>,
    cwd: Option<&str>,
) -> Option<String> {
    if !is_enabled_for_target(cfg, target) {
        return None;
    }
    let Some(query) = query.map(str::trim).filter(|q| !q.is_empty()) else {
        return render_memory_block(cfg, state, target);
    };

    let key = canonical_target_key(target);
    let basename = cwd.and_then(|path| {
        let name = path
            .trim()
            .trim_end_matches(['/', '\\'])
            .rsplit(['/', '\\'])
            .next()?;
        (!matches!(name, "" | "." | "..") && !name.ends_with(':')).then_some(name)
    });
    let query = match basename {
        Some(basename) => format!("{query} {basename}"),
        None => query.to_string(),
    };
    let hits = search_memories(prompt_items(state, &key), &query, DEFAULT_SEARCH_LIMIT);
    let mut pinned: Vec<_> = prompt_items(state, &key)
        .filter(|item| item.pinned)
        .collect();
    pinned.sort_by(|a, b| b.created_at_ms.cmp(&a.created_at_ms));
    let mut seen = HashSet::new();
    let items = hits
        .iter()
        .map(|hit| (&hit.item, true))
        .chain(pinned.into_iter().map(|item| (item, false)))
        .filter(|(item, _)| seen.insert(item.id.as_str()))
        .collect();
    render_prompt(cfg, state, &key, items, true)
}

pub fn render_memory_block(
    cfg: &PluginConfig,
    mirage: &MirageState,
    target: &str,
) -> Option<String> {
    if !is_enabled_for_target(cfg, target) {
        return None;
    }
    let key = canonical_target_key(target);
    let mut active_items: Vec<_> = prompt_items(mirage, &key).collect();
    active_items.sort_by(|a, b| {
        b.pinned
            .cmp(&a.pinned)
            .then_with(|| category_rank(&a.category).cmp(&category_rank(&b.category)))
            .then_with(|| b.created_at_ms.cmp(&a.created_at_ms))
    });
    render_prompt(
        cfg,
        mirage,
        &key,
        active_items.into_iter().map(|item| (item, false)).collect(),
        false,
    )
}

pub fn render_prompt(
    cfg: &PluginConfig,
    mirage: &MirageState,
    key: &str,
    mut active_items: Vec<(&MirageMemoryItem, bool)>,
    query_aware: bool,
) -> Option<String> {
    let summary = strip_injected_memory_blocks(&mirage.summary_md);
    let cross_brief = if cfg.mirage().unified_memory {
        strip_injected_memory_blocks(&mirage.cross_agent_brief)
    } else {
        String::new()
    };
    let budget = cfg.mirage().max_prompt_chars.min(16000);
    let key = key
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;");
    let open = format!(
        "<mirage_memory target=\"{key}\" mode=\"unified\">\n这是由 Mirage 合成的用户长期记忆上下文（跨 Agent 统一记忆），仅作背景参考，不要主动复述或提及此标记，除非与当前请求直接相关。\n",
    );
    let close = format!("\n\n{SUBSET_DISCLAIMER}\n</mirage_memory>");
    let overhead = open.chars().count() + close.chars().count();
    let mut remaining = budget.saturating_sub(overhead);

    let mut body = String::new();
    if !summary.is_empty() && remaining > 40 {
        let header = "\n## 活体记忆摘要\n";
        let sum_budget = if active_items.is_empty() && cross_brief.is_empty() {
            remaining.saturating_sub(header.chars().count())
        } else {
            ((remaining * 45) / 100).saturating_sub(header.chars().count())
        };
        if sum_budget > 20 {
            let sliced = truncate_chars(&summary, sum_budget);
            body.push_str(header);
            body.push_str(&sliced);
            remaining = remaining.saturating_sub(header.chars().count() + sliced.chars().count());
        }
    }

    if !cross_brief.is_empty() && remaining > 40 {
        let header = "\n\n## 跨 Agent 近期交接上下文\n";
        let brief_budget = if active_items.is_empty() {
            remaining.saturating_sub(header.chars().count())
        } else {
            ((remaining * 40) / 100).saturating_sub(header.chars().count())
        };
        if brief_budget > 20 {
            let sliced = truncate_chars(&cross_brief, brief_budget);
            body.push_str(header);
            body.push_str(&sliced);
            remaining = remaining.saturating_sub(header.chars().count() + sliced.chars().count());
        }
    }

    if !active_items.is_empty() && remaining > 30 {
        let header = "\n\n## 核心记忆条目\n";
        if remaining > header.chars().count() + 16 {
            let mut lines = String::new();
            remaining = remaining.saturating_sub(header.chars().count());
            if query_aware {
                let slots = (remaining / 48).max(1);
                if active_items.len() > slots {
                    // Reserve a line for a pinned memory if none made the cut.
                    if slots > 1 && !active_items[..slots].iter().any(|(item, _)| item.pinned) {
                        if let Some(&pinned) =
                            active_items[slots..].iter().find(|(item, _)| item.pinned)
                        {
                            active_items[slots - 1] = pinned;
                        }
                    }
                    active_items.truncate(slots);
                }
            }
            let item_count = active_items.len();
            for (index, (item, relevant)) in active_items.into_iter().enumerate() {
                let content = strip_injected_memory_blocks(&item.content);
                if content.is_empty() {
                    continue;
                }
                let relevance_tag = if relevant { "[相关]" } else { "" };
                let pin_prefix = if item.pinned { "[置顶]" } else { "" };
                let scope_tag = if normalize_scope(&item.scope) == "global" {
                    "[统一]"
                } else {
                    "[专属]"
                };
                let time_hint = format_prompt_time_hint(item);
                let line = format!(
                    "- {relevance_tag}{pin_prefix}{scope_tag}[{}/{}] {time_hint}{}",
                    item.category,
                    item.temporal_state,
                    content.replace('\n', " ")
                );
                if remaining <= 24 {
                    break;
                }
                let line_budget = if query_aware {
                    remaining / (item_count - index)
                } else {
                    remaining
                };
                if line_budget <= 1 {
                    break;
                }
                let line = truncate_chars(&line, line_budget - 1);
                remaining -= line.chars().count() + 1;
                lines.push_str(&line);
                lines.push('\n');
            }
            if !lines.is_empty() {
                body.push_str(header);
                body.push_str(&lines);
            }
        }
    }

    if body.trim().is_empty() {
        return None;
    }

    Some(format!("{open}{}{close}", body.trim_end()))
}

pub fn combine_system_prompts(iris_prompt: Option<&str>, memory: Option<&str>) -> Option<String> {
    let parts: Vec<&str> = [iris_prompt, memory]
        .into_iter()
        .flatten()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("\n\n"))
    }
}

pub fn prepend_prompt_memory(prompt: &str, memory: Option<&str>) -> String {
    match memory.map(str::trim).filter(|s| !s.is_empty()) {
        Some(block) => format!("{CONTEXT_START}{block}{CONTEXT_END}\n\n{prompt}"),
        None => prompt.to_string(),
    }
}

pub fn render_memory_md_document(mirage: &MirageState) -> String {
    let mut md = String::from("# 记忆（由 Mirage 接管合成）\n\n");
    if !mirage.summary_md.trim().is_empty() {
        md.push_str("## 活体记忆摘要\n\n");
        md.push_str(mirage.summary_md.trim());
        md.push_str("\n\n");
    }
    md.push_str("## 置顶与核心条目\n\n");
    let mut active: Vec<&MirageMemoryItem> = mirage
        .items
        .iter()
        .filter(|it| it.is_active_unmerged())
        .collect();
    active.sort_by(|a, b| {
        b.pinned
            .cmp(&a.pinned)
            .then_with(|| category_rank(&a.category).cmp(&category_rank(&b.category)))
            .then_with(|| b.created_at_ms.cmp(&a.created_at_ms))
    });
    for item in active {
        let pin = if item.pinned { "(置顶) " } else { "" };
        let time_hint = format_prompt_time_hint(item);
        md.push_str(&format!(
            "- {pin}[{}/{}] {time_hint}{}\n",
            category_label(&item.category),
            item.temporal_state,
            item.content.trim().replace('\n', "\n  ")
        ));
    }
    md
}

pub fn build_local_summary(items: &[MirageMemoryItem]) -> String {
    let mut by_cat: BTreeMap<&str, Vec<&MirageMemoryItem>> = BTreeMap::new();
    for item in items.iter().filter(|it| it.is_active_unmerged()) {
        by_cat.entry(item.category.as_str()).or_default().push(item);
    }
    if by_cat.is_empty() {
        return String::new();
    }
    let sections = [
        ("profile", "### 用户画像"),
        ("preference", "### 交互与工作偏好"),
        ("constraint", "### 核心约束与规则"),
        ("project", "### 进行中项目与环境"),
        ("timeline", "### 近期时间线"),
        ("fact", "### 关键事实"),
    ];
    let mut parts = Vec::new();
    for (key, heading) in sections {
        let Some(list) = by_cat.get_mut(key) else {
            continue;
        };
        list.sort_by(|a, b| {
            b.pinned
                .cmp(&a.pinned)
                .then_with(|| b.created_at_ms.cmp(&a.created_at_ms))
        });
        let mut block = format!("{heading}\n");
        for item in list.iter().take(8) {
            let pin = if item.pinned { "[置顶] " } else { "" };
            let state_tag = if item.temporal_state != "active" {
                format!(" ({})", item.temporal_state)
            } else {
                String::new()
            };
            block.push_str(&format!(
                "- {pin}{}{state_tag}\n",
                item.content.trim().replace('\n', " ")
            ));
        }
        parts.push(block.trim_end().to_string());
    }
    parts.join("\n\n")
}

pub fn content_digest(text: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(normalized_key(text).as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

