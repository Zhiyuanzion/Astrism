pub fn sleep_result(
    before: &MirageState,
    started_at_ms: u64,
    dry_run: bool,
) -> Result<(MirageState, SleepConsolidationResult), String> {
    let mut plan = build_sleep_consolidation_plan(&before, started_at_ms);
    plan.dry_run = dry_run;
    let mut candidate = apply_sleep_consolidation_plan(&before, &plan, started_at_ms);
    let verification = verify_consolidation_zero_loss(&before, &candidate);
    if !verification.verified {
        return Err(format!(
            "睡眠整理零丢失校验失败，已中止且未改动状态：{}",
            verification.issues.join("；")
        ));
    }

    let applied = !dry_run && !plan.clusters.is_empty();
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
    }
    Ok((
        candidate,
        SleepConsolidationResult {
            applied,
            plan,
            verification,
        },
    ))
}
