pub fn dream_checkpoint(
    current: MirageState,
    digest: &SourceDigest,
    llm_outcome: LlmSynthesisOutcome,
    started_at_ms: u64,
    finished_at_ms: u64,
) -> MirageState {
    let mut next = current;
    next.cross_agent_brief.clear();
    apply_extraction_health(&mut next.extraction_health, &llm_outcome, finished_at_ms);
    let has_unprocessed_messages = !digest.nexus_msgs.is_empty()
        || !digest.swarm_msgs.is_empty()
        || !digest.rollout_snippets.is_empty();
    let advance_watermark = llm_outcome.should_advance_watermark()
        && (!has_unprocessed_messages || llm_outcome.output.is_some());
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
            (
                "llm-synthesis".to_string(),
                llm_outcome.model_used,
                a,
                u,
                e,
                c,
                note,
            )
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
        next.last_native_watermark_ms = next
            .last_native_watermark_ms
            .max(digest.native_watermark_ms);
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

    next
}
