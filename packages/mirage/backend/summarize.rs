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
