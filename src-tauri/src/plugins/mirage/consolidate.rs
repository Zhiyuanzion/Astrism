use super::*;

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
        let mut merged_from: BTreeSet<String> =
            after.items[target_idx].merged_from.iter().cloned().collect();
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
pub fn verify_consolidation_zero_loss(
    before: &MirageState,
    after: &MirageState,
) -> ZeroLossReport {
    let mut issues = Vec::new();
    let after_by_id: HashMap<&str, &MirageMemoryItem> = after
        .items
        .iter()
        .map(|it| (it.id.as_str(), it))
        .collect();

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
            issues.push(format!("条目丢失：原活跃条目 {} 未在整理后状态中找到", old.id));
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

pub async fn run_sleep_consolidation(
    state: &AppState,
    dry_run: bool,
) -> Result<SleepConsolidationResult, String> {
    let started_at_ms = now_ms();
    if dry_run {
        let current = state.mirage_state.read().await.clone();
        let plan = build_sleep_consolidation_plan(&current, started_at_ms);
        let candidate = apply_sleep_consolidation_plan(&current, &plan, started_at_ms);
        let verification = verify_consolidation_zero_loss(&current, &candidate);
        return Ok(SleepConsolidationResult {
            applied: false,
            plan,
            verification,
        });
    }

    let cfg = state.config.read().await.plugins.clone();
    if cfg.is_plugin_disabled(PLUGIN_ID) {
        return Err(format!("插件 {PLUGIN_ID} 已停用，请在插件面板启用"));
    }
    let mut guard = state.mirage_state.write().await;
    let before = guard.clone();
    let mut plan = build_sleep_consolidation_plan(&before, started_at_ms);
    plan.dry_run = false;
    let mut candidate = apply_sleep_consolidation_plan(&before, &plan, started_at_ms);
    let verification = verify_consolidation_zero_loss(&before, &candidate);
    if !verification.verified {
        return Err(format!(
            "睡眠整理零丢失校验失败，已中止且未改动状态：{}",
            verification.issues.join("；")
        ));
    }

    let applied = !plan.clusters.is_empty();
    if applied {
        let finished_at_ms = now_ms();
        candidate.runs.insert(
            0,
            MirageRunRecord {
                id: next_id("sleep"),
                started_at_ms,
                finished_at_ms,
                mode: "sleep-consolidation".to_string(),
                model: "local-3tier".to_string(),
                scanned_nexus_msgs: 0,
                scanned_swarm_msgs: 0,
                scanned_rollout_sessions: 0,
                added: 0,
                updated: plan.clusters.len(),
                expired: 0,
                conflicts_resolved: plan.total_merged_sources,
                note: format!(
                    "三层睡眠整理完成：合并 {} 簇、归档 {} 条来源，零丢失校验通过（置顶保留 {} 条）",
                    plan.clusters.len(),
                    plan.total_merged_sources,
                    verification.pinned_preserved_count
                ),
            },
        );
        candidate.runs.truncate(MAX_RUNS);
        persist_mirage_state(&state.mirage_state_path, &candidate)?;
        maybe_sync_memory_md(state, &cfg, &candidate)?;
        *guard = candidate;
    }

    Ok(SleepConsolidationResult {
        applied,
        plan,
        verification,
    })
}

pub async fn run_consolidation_cycle(
    state: &AppState,
    force: bool,
    prefer_llm: bool,
) -> Result<bool, String> {
    let started_at_ms = now_ms();
    let cfg = state.config.read().await.plugins.clone();
    if cfg.is_plugin_disabled(PLUGIN_ID) {
        return Err(format!("插件 {PLUGIN_ID} 已停用，请在插件面板启用"));
    }
    let current = state.mirage_state.read().await.clone();
    let mut digest = collect_source_digest(state, &cfg, &current, force).await;
    let cutoff = current.reset_at_ms;
    let allowed = |text: &str, ts: u64| {
        (cutoff == 0 || ts > cutoff) && !current.deleted_content.contains(&content_digest(text))
    };
    digest.legacy_memories.retain(|m| {
        !current.deleted_legacy_ids.contains(&m.id) && allowed(&m.content, m.created_at_ms)
    });
    digest.nexus_msgs.retain(|(_, text, ts)| allowed(text, *ts));
    digest.swarm_msgs.retain(|(_, text, ts)| allowed(text, *ts));
    digest
        .rollout_snippets
        .retain(|(_, text, ts)| allowed(text, *ts));
    digest
        .agent_signals
        .retain(|signal| allowed(&signal.excerpt, signal.latest_at_ms));

    if !force
        && current.last_dream_at_ms > 0
        && digest.watermark_ms <= current.last_source_watermark_ms
        && digest.native_watermark_ms <= current.last_native_watermark_ms
    {
        return Ok(false);
    }

    let target_model = if cfg.mirage().synthesis_provider != "magpie" {
        crate::plugins::cli_synthesis::model_label(&cfg.mirage().synthesis_provider, &cfg.mirage().synthesis_cli_model)
    } else if !cfg.mirage().synthesis_model.trim().is_empty() {
        cfg.mirage().synthesis_model.trim().to_string()
    } else {
        digest.brain_model.clone()
    };

    let secret = crate::plugins::gateway::selected_secret(&cfg, &target_model);
    let cli_selected = cfg.mirage().synthesis_provider != "magpie";
    let new_evidence = force || !digest.nexus_msgs.is_empty() || !digest.swarm_msgs.is_empty()
        || !digest.rollout_snippets.is_empty() || !digest.legacy_memories.is_empty();
    let llm_outcome = if new_evidence && prefer_llm && (cli_selected || crate::plugins::gateway::available(&cfg)) {
        let current_ref = &current;
        let digest_ref = &digest;
        let config_ref = &cfg.mirage();
        // Explicit CLI choice never silently sends the private digest to the model gateway.
        let fallback = if cli_selected { "" } else { digest.brain_model.as_str() };
        run_llm_with_fallback(&target_model, fallback, &secret, |model| async move {
            try_llm_synthesis(state, &model, current_ref, digest_ref, config_ref).await
        })
        .await
    } else {
        LlmSynthesisOutcome::skipped()
    };

    let finished_at_ms = now_ms();
    // Compare under the write lock after inference. An edit or reset always wins.
    let live = state.config.read().await;
    if live.plugins.is_plugin_disabled(PLUGIN_ID) || live.plugins.mirage() != cfg.mirage() {
        return Err("记忆配置已改变，已丢弃本轮旧结果".into());
    }
    let mut guard = state.mirage_state.write().await;
    if *guard != current {
        return Err("记忆已更新，已保留最新编辑。请重新运行巩固".into());
    }
    let mut next = current;
    next.cross_agent_brief.clear();
    apply_extraction_health(&mut next.extraction_health, &llm_outcome, finished_at_ms);
    let has_unprocessed_messages = !digest.nexus_msgs.is_empty() || !digest.swarm_msgs.is_empty() || !digest.rollout_snippets.is_empty();
    let advance_watermark = llm_outcome.should_advance_watermark() && (!has_unprocessed_messages || llm_outcome.output.is_some());
    let (mode, model_used, added, updated, expired, conflicts_resolved, note) =
        if let Some(llm) = llm_outcome.output {
            let (a, u, e, c, n) = apply_llm_output(&mut next, llm, finished_at_ms);
            let note = if let Some(primary_err) = llm_outcome.error {
                format!(
                    "主合成模型 {} 失败，已回退 {}（{}）；{n}",
                    llm_outcome.primary_model, llm_outcome.model_used, primary_err
                )
            } else {
                n
            };
            ("llm-synthesis".to_string(), llm_outcome.model_used, a, u, e, c, note)
        } else {
            let (a, u, e, c, n) =
                apply_local_heuristic_consolidation(&mut next, &digest, finished_at_ms);
            let note = if let Some(err) = llm_outcome.error {
                format!("LLM 合成失败（已回退本地启发归纳，未推进水位线：{err}）；{n}")
            } else {
                n
            };
            (
                "local-heuristic".to_string(),
                "local".to_string(),
                a,
                u,
                e,
                c,
                note,
            )
        };

    next.agent_signals = digest.agent_signals.clone();
    let local_brief = build_cross_agent_brief(&digest);
    if mode != "llm-synthesis" || next.cross_agent_brief.trim().is_empty() {
        next.cross_agent_brief = local_brief;
    }

    next.last_dream_at_ms = finished_at_ms;
    if advance_watermark {
        if !digest.incomplete_rollout {
            next.last_source_watermark_ms = next.last_source_watermark_ms.max(digest.watermark_ms);
        }
        next.last_native_watermark_ms = next.last_native_watermark_ms.max(digest.native_watermark_ms);
    }
    next.runs.insert(
        0,
        MirageRunRecord {
            id: next_id("run"),
            started_at_ms,
            finished_at_ms,
            mode,
            model: model_used,
            scanned_nexus_msgs: digest.nexus_msgs.len(),
            scanned_swarm_msgs: digest.swarm_msgs.len(),
            scanned_rollout_sessions: digest.scanned_rollout_sessions,
            added,
            updated,
            expired,
            conflicts_resolved,
            note,
        },
    );
    next.runs.truncate(MAX_RUNS);

    persist_mirage_state(&state.mirage_state_path, &next)?;
    maybe_sync_memory_md(state, &cfg, &next)?;
    *guard = next;
    Ok(true)
}

