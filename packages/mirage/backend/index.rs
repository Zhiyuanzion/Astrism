pub fn index_for(state: &MirageState, target: &str, mut budget: usize) -> String {
    let mut lines = Vec::new();
    let summary = strip_injected_memory_blocks(&state.summary_md)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if !summary.is_empty() && budget > 20 {
        let line = format!(
            "稳定记忆摘要：{}",
            truncate_chars(&summary, budget.saturating_sub(10).min(650))
        );
        budget = budget.saturating_sub(line.chars().count() + 1);
        lines.push(line);
    }
    let mut items: Vec<_> = prompt_items(state, target).collect();
    items.sort_by(|a, b| {
        b.pinned
            .cmp(&a.pinned)
            .then_with(|| b.updated_at_ms.cmp(&a.updated_at_ms))
    });
    for item in items.into_iter().take(10) {
        let content = strip_injected_memory_blocks(&item.content)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if content.is_empty() {
            continue;
        }
        let line = format!(
            "[{}{}] {}",
            if item.pinned { "置顶 · " } else { "" },
            category_label(&item.category),
            truncate_chars(&content, if item.pinned { 120 } else { 60 })
        );
        let n = line.chars().count() + 1;
        if n > budget {
            break;
        }
        budget -= n;
        lines.push(line);
    }
    lines.join("\n")
}
