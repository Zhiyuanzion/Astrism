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
        scope
            .as_deref()
            .is_none_or(|s| normalize_scope(&item.scope) == s)
            && category.as_deref().is_none_or(|c| item.category == c)
    });
    search_memories(visible, query, limit)
}
