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
