pub fn meaningful_tokens(text: &str) -> BTreeSet<String> {
    let all = tokenize_mixed(text);
    let multi: BTreeSet<String> = all
        .iter()
        .filter(|t| t.chars().count() >= 2)
        .cloned()
        .collect();
    if multi.is_empty() {
        all.into_iter().collect()
    } else {
        multi
    }
}

pub fn items_similar_for_sleep(a: &MirageMemoryItem, b: &MirageMemoryItem) -> bool {
    if a.category != b.category || normalize_scope(&a.scope) != normalize_scope(&b.scope) {
        return false;
    }
    let na = normalized_key(&a.content);
    let nb = normalized_key(&b.content);
    if na.is_empty() || nb.is_empty() {
        return false;
    }
    if na == nb {
        return true;
    }
    let short_len = na.chars().count().min(nb.chars().count());
    if short_len >= 6 && (na.contains(&nb) || nb.contains(&na)) {
        return true;
    }
    let ta = meaningful_tokens(&a.content);
    let tb = meaningful_tokens(&b.content);
    if ta.is_empty() || tb.is_empty() {
        return false;
    }
    let inter = ta.intersection(&tb).count() as f64;
    let union = ta.union(&tb).count() as f64;
    union > 0.0 && (inter / union) >= SLEEP_CONSOLIDATION_JACCARD_THRESHOLD
}

pub fn merge_clause_text(target: &MirageMemoryItem, sources: &[&MirageMemoryItem]) -> String {
    if target.pinned {
        return target.content.clone();
    }
    let mut parts = vec![target.content.trim().to_string()];
    let mut seen = BTreeSet::new();
    seen.insert(normalized_key(&target.content));
    let target_norm = normalized_key(&target.content);
    for src in sources {
        let trimmed = src.content.trim();
        let src_norm = normalized_key(trimmed);
        if trimmed.is_empty() || seen.contains(&src_norm) {
            continue;
        }
        // Skip if target already contains the entire source text.
        if target_norm.contains(&src_norm) {
            continue;
        }
        // If the source contains the target text verbatim, upgrade the primary prefix.
        if src_norm.contains(&target_norm) && parts.len() == 1 {
            parts[0] = trimmed.to_string();
            seen.insert(src_norm);
            continue;
        }
        seen.insert(src_norm);
        parts.push(trimmed.to_string());
    }
    parts.join("；")
}

/// Layer 1 (dry-run preview): Analyze active memories and build a deterministic
/// sleep consolidation plan without mutating persisted state.
pub fn build_sleep_consolidation_plan(state: &MirageState, now: u64) -> ConsolidationPlan {
    let active: Vec<&MirageMemoryItem> = state
        .items
        .iter()
        .filter(|it| it.is_active_unmerged() && !it.content.trim().is_empty())
        .collect();
    let n = active.len();
    let mut parent: Vec<usize> = (0..n).collect();

    fn find(parent: &mut [usize], mut x: usize) -> usize {
        while parent[x] != x {
            parent[x] = parent[parent[x]];
            x = parent[x];
        }
        x
    }
    fn union(parent: &mut [usize], a: usize, b: usize) {
        let ra = find(parent, a);
        let rb = find(parent, b);
        if ra != rb {
            parent[rb] = ra;
        }
    }

    for i in 0..n {
        for j in (i + 1)..n {
            if items_similar_for_sleep(active[i], active[j]) {
                union(&mut parent, i, j);
            }
        }
    }

    let mut groups: BTreeMap<usize, Vec<&MirageMemoryItem>> = BTreeMap::new();
    for (idx, item) in active.iter().enumerate() {
        let root = find(&mut parent, idx);
        groups.entry(root).or_default().push(*item);
    }

    let mut clusters = Vec::new();
    let mut kept_ids = Vec::new();
    let mut total_merged_sources = 0usize;

    for mut members in groups.into_values() {
        if members.len() < 2 {
            kept_ids.push(members[0].id.clone());
            continue;
        }
        // Choose surviving target: pinned first, then highest confidence, longest content, oldest created_at_ms, id.
        members.sort_by(|a, b| {
            b.pinned
                .cmp(&a.pinned)
                .then_with(|| b.confidence.cmp(&a.confidence))
                .then_with(|| b.content.chars().count().cmp(&a.content.chars().count()))
                .then_with(|| a.created_at_ms.cmp(&b.created_at_ms))
                .then_with(|| a.id.cmp(&b.id))
        });
        let target = members[0];
        let mut sources = Vec::new();
        for m in &members[1..] {
            // Never auto-merge a pinned item into another item; preserve all pinned items intact.
            if m.pinned {
                kept_ids.push(m.id.clone());
            } else {
                sources.push(*m);
            }
        }
        if sources.is_empty() {
            kept_ids.push(target.id.clone());
            continue;
        }
        let proposed_content = merge_clause_text(target, &sources);
        let (earliest_sent_at, latest_sent_at) =
            sent_at_bounds(std::iter::once(target).chain(sources.iter().copied()));
        let merged_source_ids: Vec<String> = sources.iter().map(|s| s.id.clone()).collect();
        let merged_source_contents: Vec<String> =
            sources.iter().map(|s| s.content.clone()).collect();
        total_merged_sources += merged_source_ids.len();
        kept_ids.push(target.id.clone());
        let rationale = if target.pinned {
            format!(
                "同分类/作用域下发现 {} 条与置顶条目高度重合的记忆；保留置顶原文不动，并将重复项归档至 merged_into",
                merged_source_ids.len()
            )
        } else {
            format!(
                "同分类({})/作用域({})下内容重合度达到阈值，合并 {} 条来源并保留完整 provenance",
                category_label(&target.category),
                normalize_scope(&target.scope),
                merged_source_ids.len()
            )
        };
        clusters.push(ConsolidationCluster {
            target_id: target.id.clone(),
            target_content: target.content.clone(),
            target_pinned: target.pinned,
            category: target.category.clone(),
            scope: normalize_scope(&target.scope),
            merged_source_ids,
            merged_source_contents,
            proposed_content,
            earliest_sent_at,
            latest_sent_at,
            rationale,
        });
    }

    clusters.sort_by(|a, b| a.target_id.cmp(&b.target_id));
    kept_ids.sort();

    let total_active_before = n;
    let total_active_after = n.saturating_sub(total_merged_sources);
    let summary = if clusters.is_empty() {
        format!("干跑预览完成：{total_active_before} 条活跃记忆中未发现可安全合并的重复簇")
    } else {
        format!(
            "干跑预览完成：发现 {} 个可合并簇，预计归档 {} 条来源（活跃 {} → {}，零丢失）",
            clusters.len(),
            total_merged_sources,
            total_active_before,
            total_active_after
        )
    };

    ConsolidationPlan {
        dry_run: true,
        generated_at_ms: now,
        total_active_before,
        total_active_after,
        total_merged_sources,
        clusters,
        kept_ids,
        summary,
    }
}

/// Layer 2 (provenance-preserving apply): Apply a consolidation plan onto a cloned
/// state without deleting any source item; archived sources carry `merged_into`.
pub fn apply_sleep_consolidation_plan(
    before: &MirageState,
    plan: &ConsolidationPlan,
    now: u64,
) -> MirageState {
    let mut after = before.clone();
    let idx_by_id: HashMap<String, usize> = after
        .items
        .iter()
        .enumerate()
        .map(|(i, it)| (it.id.clone(), i))
        .collect();

    for cluster in &plan.clusters {
        let Some(&target_idx) = idx_by_id.get(&cluster.target_id) else {
            continue;
        };
        let mut combined_sources: Vec<String> = after.items[target_idx].sources.clone();
        let mut merged_from: BTreeSet<String> = after.items[target_idx]
            .merged_from
            .iter()
            .cloned()
            .collect();
        let mut max_conf = after.items[target_idx].confidence;
        let mut time_inputs: Vec<MirageMemoryItem> = vec![after.items[target_idx].clone()];

        for src_id in &cluster.merged_source_ids {
            if src_id == &cluster.target_id {
                continue;
            }
            let Some(&src_idx) = idx_by_id.get(src_id) else {
                continue;
            };
            // Double-guard: never archive a pinned item.
            if after.items[src_idx].pinned {
                continue;
            }
            let src_snapshot = after.items[src_idx].clone();
            time_inputs.push(src_snapshot.clone());
            max_conf = max_conf.max(src_snapshot.confidence);
            for s in src_snapshot.sources {
                if !combined_sources.contains(&s) {
                    combined_sources.push(s);
                }
            }
            merged_from.insert(src_id.clone());
            after.items[src_idx].merged_into = Some(cluster.target_id.clone());
            after.items[src_idx].updated_at_ms = now;
        }

        let (earliest, latest) = sent_at_bounds(time_inputs.iter());
        let target = &mut after.items[target_idx];
        if !target.pinned && !cluster.proposed_content.trim().is_empty() {
            target.content = cluster.proposed_content.trim().to_string();
        }
        target.sources = combined_sources;
        target.merged_from = merged_from.into_iter().collect();
        target.confidence = max_conf;
        if earliest.is_some() {
            target.earliest_sent_at = earliest;
        }
        if latest.is_some() {
            target.latest_sent_at = latest;
        }
        target.updated_at_ms = now;
    }

    sort_items(&mut after.items);
    after.refresh_summary();
    after
}

/// Layer 3 (deterministic zero-loss verifier): Verify before committing that:
/// (a) Every pre-consolidation active unmerged item is either still active or
///     archived with a valid, acyclic `merged_into` pointing to an active target.
/// (b) Pinned items are never dropped, unpinned, expired, archived, or silently altered.
/// (c) Every surviving target records provenance (`merged_from`) for all items
///     pointing to it via `merged_into`, keeps non-empty content, and preserves
///     `earliest_sent_at`/`latest_sent_at` time anchor bounds.
pub fn verify_consolidation_zero_loss(before: &MirageState, after: &MirageState) -> ZeroLossReport {
    let mut issues = Vec::new();
    let after_by_id: HashMap<&str, &MirageMemoryItem> =
        after.items.iter().map(|it| (it.id.as_str(), it)).collect();

    let before_active: Vec<&MirageMemoryItem> = before
        .items
        .iter()
        .filter(|it| it.is_active_unmerged())
        .collect();
    let mut still_active_count = 0usize;
    let mut archived_with_provenance_count = 0usize;

    // (a) Complete accounting for every pre-consolidation active item.
    for old in &before_active {
        let Some(new_item) = after_by_id.get(old.id.as_str()).copied() else {
            issues.push(format!(
                "条目丢失：原活跃条目 {} 未在整理后状态中找到",
                old.id
            ));
            continue;
        };
        if new_item.is_active_unmerged() {
            still_active_count += 1;
            continue;
        }
        if let Some(target_id) = new_item
            .merged_into
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            // Follow merged_into chain checking for self-loops, cycles, dangling or inactive targets.
            let mut visited = HashSet::new();
            visited.insert(new_item.id.as_str());
            let mut cur_target = target_id;
            let mut valid = true;
            loop {
                if !visited.insert(cur_target) {
                    issues.push(format!(
                        "引用成环：条目 {} 的 merged_into 链存在循环（涉及 {cur_target}）",
                        old.id
                    ));
                    valid = false;
                    break;
                }
                let Some(target_item) = after_by_id.get(cur_target).copied() else {
                    issues.push(format!(
                        "悬空引用：条目 {} 的 merged_into 指向不存在的目标 {cur_target}",
                        old.id
                    ));
                    valid = false;
                    break;
                };
                if let Some(next_tid) = target_item
                    .merged_into
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    cur_target = next_tid;
                    continue;
                }
                if !target_item.is_active_unmerged() {
                    issues.push(format!(
                        "目标失效：条目 {} 的 merged_into 目标 {cur_target} 已过期或非活跃",
                        old.id
                    ));
                    valid = false;
                }
                break;
            }
            if valid {
                archived_with_provenance_count += 1;
            }
        } else {
            issues.push(format!(
                "条目异常失活：原活跃条目 {} 不再活跃且缺少 merged_into 溯源",
                old.id
            ));
        }
    }

    // (b) Pinned items must never be dropped, unpinned, archived, expired, or altered.
    let mut pinned_preserved_count = 0usize;
    for old in before.items.iter().filter(|it| it.pinned) {
        let Some(new_item) = after_by_id.get(old.id.as_str()).copied() else {
            issues.push(format!("置顶丢失：置顶条目 {} 被删除", old.id));
            continue;
        };
        let mut ok = true;
        if !new_item.pinned {
            issues.push(format!("置顶丢失：条目 {} 的置顶状态被取消", old.id));
            ok = false;
        }
        if new_item.is_merged() {
            issues.push(format!(
                "置顶被合并归档：置顶条目 {} 不得被 merged_into 归档",
                old.id
            ));
            ok = false;
        }
        if old.temporal_state != "expired" && new_item.temporal_state == "expired" {
            issues.push(format!("置顶被过期：置顶条目 {} 被标记为 expired", old.id));
            ok = false;
        }
        if new_item.content != old.content {
            issues.push(format!("置顶被改动：置顶条目 {} 的内容发生变化", old.id));
            ok = false;
        }
        if ok {
            pinned_preserved_count += 1;
        }
    }

    // (c) Inbound provenance references, non-empty target content, and time anchor bounds.
    let mut inbound: HashMap<&str, Vec<&MirageMemoryItem>> = HashMap::new();
    for item in &after.items {
        if let Some(tid) = item
            .merged_into
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            inbound.entry(tid).or_default().push(item);
        }
    }
    for (tid, sources) in inbound {
        let Some(target) = after_by_id.get(tid).copied() else {
            issues.push(format!("悬空目标：存在来源指向不存在的目标 {tid}"));
            continue;
        };
        if target.content.trim().is_empty() {
            issues.push(format!("目标内容为空：存活目标 {tid} 内容为空"));
        }
        let recorded: HashSet<&str> = target.merged_from.iter().map(String::as_str).collect();
        for src in &sources {
            if !recorded.contains(src.id.as_str()) {
                issues.push(format!(
                    "溯源缺失：目标 {tid} 的 merged_from 未记录来源 {}",
                    src.id
                ));
            }
        }
        let (expected_earliest, expected_latest) =
            sent_at_bounds(std::iter::once(target).chain(sources.iter().copied()));
        if let Some(exp_e) = expected_earliest.as_deref() {
            match target.earliest_sent_at.as_deref().map(str::trim) {
                Some(got) if !got.is_empty() && compare_time_anchor(got, exp_e).is_le() => {}
                _ => issues.push(format!(
                    "时间锚点丢失：目标 {tid} 缺少覆盖 {exp_e} 的 earliest_sent_at"
                )),
            }
        }
        if let Some(exp_l) = expected_latest.as_deref() {
            match target.latest_sent_at.as_deref().map(str::trim) {
                Some(got) if !got.is_empty() && compare_time_anchor(got, exp_l).is_ge() => {}
                _ => issues.push(format!(
                    "时间锚点丢失：目标 {tid} 缺少覆盖 {exp_l} 的 latest_sent_at"
                )),
            }
        }
    }

    ZeroLossReport {
        verified: issues.is_empty(),
        checked_active_before: before_active.len(),
        still_active_count,
        archived_with_provenance_count,
        pinned_preserved_count,
        issues,
    }
}
