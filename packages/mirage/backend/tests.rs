use super::*;
fn sample_item(id: &str, content: &str, pinned: bool) -> MirageMemoryItem {
    let now = now_ms();
    MirageMemoryItem {
        id: id.to_string(),
        category: "preference".to_string(),
        content: content.to_string(),
        temporal_state: "active".to_string(),
        scope: "global".to_string(),
        pinned,
        confidence: 90,
        sources: vec!["stella".to_string()],
        created_at_ms: now,
        updated_at_ms: now,
        ..Default::default()
    }
}

#[test]
fn mirror_stella_clear_wipes_memories_and_advances_watermark() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mirage.json");
    engine::edit(&path, |s| {
        s.items.push(sample_item("m1", "记住偏好", true));
        s.summary_md = "旧摘要".into();
        s.last_source_watermark_ms = 100;
        Ok(())
    })
    .unwrap();
    stella_memory(&path, &json!({}), &json!({"op":"clear"})).unwrap();
    let s = read_memory(&path).unwrap();
    assert!(
        s.items.is_empty()
            && s.summary_md.is_empty()
            && s.reset_at_ms > 100
            && s.last_source_watermark_ms >= s.reset_at_ms
    );
}
#[test]
fn mirage_search_and_prompt_injection_respect_state_and_config() {
    let mut ms = MirageState::default();
    ms.items
        .push(sample_item("m1", "用户偏好简洁中文汇报", false));
    ms.items
        .push(sample_item("m2", "工作目录在 D:/code/panel", false));
    ms.summary_md = "- 偏好简洁中文汇报".to_string();

    let hits = search_items_filtered(&ms, "中文", None, None, None, false, 5);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].item.id, "m1");

    let prompt = index_for(&ms, "codex", 1600);
    assert!(prompt.contains("简洁中文汇报"));
}

#[test]
fn mirage_sleep_consolidation_preserves_zero_loss() {
    let mut ms = MirageState::default();
    ms.items.push(sample_item("a", "习惯用 pwsh 7", false));
    ms.items.push(sample_item("b", "使用 Rust + Tauri", false));

    let plan = build_sleep_consolidation_plan(&ms, now_ms());
    let after = apply_sleep_consolidation_plan(&ms, &plan, now_ms());
    let report = verify_consolidation_zero_loss(&ms, &after);
    assert!(
        report.verified,
        "consolidation lost items: {:?}",
        report.issues
    );
}

#[test]
fn invalid_durable_memory_is_not_replaced_by_an_edit() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("mirage.json");
    fs::write(&path, b"{invalid").unwrap();
    assert!(read_memory(&path).is_err());
    assert!(engine::edit(&path, |s| {
        s.items.clear();
        Ok(())
    })
    .is_err());
    assert_eq!(fs::read(&path).unwrap(), b"{invalid");
}
#[test]
fn only_new_user_turns_enter_dream_evidence() {
    let turns=vec![serde_json::from_value(json!({"role":"user","timestamp":"2026-01-01T00:00:00Z","blocks":[{"block_type":"text","text":"Confirmed user preference"}]})).unwrap(),
        serde_json::from_value(json!({"role":"assistant","blocks":[{"block_type":"text","text":"Unverified assistant theory"}]})).unwrap()];
    let mut out = vec![];
    user_snippets(&turns, "native", 0, 0, &mut out);
    assert_eq!(out.len(), 1);
    assert!(out[0].1.contains("Confirmed user preference"));
    let time = out[0].2;
    out.clear();
    user_snippets(&turns, "native", 0, time, &mut out);
    assert!(out.is_empty());
}
