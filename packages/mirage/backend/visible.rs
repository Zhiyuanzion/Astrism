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
