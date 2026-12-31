use crate::{
    models::now_ms,
    plugins::{
        mirage::{self, MirageMemoryItem, MirageState},
        PluginConfig,
    },
};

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

#[tokio::test]
async fn mirror_stella_clear_wipes_memories_and_advances_watermark() {
    let (_dir, state) = super::test_state();
    {
        let mut guard = state.mirage_state.write().await;
        guard.items.push(sample_item("m1", "记住偏好", true));
        guard.summary_md = "旧摘要".to_string();
        guard.last_source_watermark_ms = 100;
    }

    mirage::mirror_stella_clear(&state).await;

    let guard = state.mirage_state.read().await;
    assert!(guard.items.is_empty(), "items must be cleared");
    assert!(guard.summary_md.is_empty(), "summary_md must be cleared");
    assert!(guard.reset_at_ms > 100, "reset_at_ms must advance");
    assert!(
        guard.last_source_watermark_ms >= guard.reset_at_ms,
        "watermark must advance past reset_at_ms so old chat never re-ingests"
    );

    // Reload from disk to verify persistence
    let reloaded = mirage::load_persisted_state(&state.mirage_state_path, &[]);
    assert!(reloaded.items.is_empty());
    assert!(reloaded.summary_md.is_empty());
    assert_eq!(reloaded.reset_at_ms, guard.reset_at_ms);
}

#[test]
fn mirage_search_and_prompt_injection_respect_state_and_config() {
    let mut ms = MirageState::default();
    ms.items.push(sample_item("m1", "用户偏好简洁中文汇报", false));
    ms.items.push(sample_item("m2", "工作目录在 D:/code/panel", false));
    ms.summary_md = "- 偏好简洁中文汇报".to_string();

    let hits = mirage::search_items(&ms, "中文", None, None, None, 5);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].item.id, "m1");

    let mut cfg = PluginConfig::default();
    let mut memory_cfg = cfg.mirage();
    memory_cfg.apply_agents.insert("codex".to_string(), false);
    cfg.set_mirage(memory_cfg.clone());
    assert!(mirage::context_index(&cfg, &ms, "codex").is_empty());

    memory_cfg.apply_agents.insert("codex".to_string(), true);
    cfg.set_mirage(memory_cfg);
    let prompt = mirage::context_index(&cfg, &ms, "codex");
    assert!(prompt.contains("简洁中文汇报"));
}

#[test]
fn mirage_sleep_consolidation_preserves_zero_loss() {
    let mut ms = MirageState::default();
    ms.items.push(sample_item("a", "习惯用 pwsh 7", false));
    ms.items.push(sample_item("b", "使用 Rust + Tauri", false));

    let plan = mirage::build_sleep_consolidation_plan(&ms, now_ms());
    let mut after = ms.clone();
    mirage::apply_sleep_consolidation_plan(&mut after, &plan, now_ms());
    let report = mirage::verify_consolidation_zero_loss(&ms, &after);
    assert!(report.verified, "consolidation lost items: {:?}", report.issues);
}
