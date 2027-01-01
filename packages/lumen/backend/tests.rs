use super::*;
use serde_json::json;
use tempfile::TempDir;

#[test]
fn project_context_survives_git_refresh_and_requirement_updates() {
    let dir = TempDir::new().expect("tempdir");
    let cfg_path = dir.path().join("config.json");
    let project = dir.path().join("repo");
    std::fs::create_dir_all(&project).unwrap();
    let cwd = project.to_string_lossy().to_string();

    let res = apply_agent_update(
        &cfg_path,
        &json!({
            "cwd": cwd,
            "summary": "Astrism 桌面端核心架构",
            "requirements": [{"title": "精简 exe 体积", "status": "open"}]
        }),
        Config::default().max_trail_items,
    )
    .expect("apply_agent_update");
    assert_eq!(res["ok"], json!(true));

    let state = load_project_state(&cfg_path, &cwd);
    assert_eq!(state.project_status.summary, "Astrism 桌面端核心架构");
    assert!(state
        .user_requirements
        .iter()
        .any(|r| r.title.contains("精简 exe 体积") || r.detail.contains("精简 exe 体积")));

    refresh_git_status(&cfg_path, &cwd).expect("refresh Git metadata");
    apply_agent_update(
        &cfg_path,
        &json!({"cwd": cwd, "summary": "", "requirements": [{"title": "精简 exe 体积", "status": "active"}]}),
        Config::default().max_trail_items,
    ).expect("update requirements");
    assert_eq!(
        load_project_state(&cfg_path, &cwd).project_status.summary,
        "Astrism 桌面端核心架构"
    );
    let prompt = format_prompt_context(&cfg_path, &cwd, 2000);
    assert!(prompt.contains("Astrism 桌面端核心架构"));
    assert!(prompt.contains("精简 exe 体积"));
}

#[test]
fn session_lumen_state_roundtrip_is_isolated_per_session() {
    let dir = TempDir::new().expect("tempdir");
    let cfg_path = dir.path().join("config.json");
    let cwd = dir.path().to_string_lossy().to_string();

    let mut s1 = load_session_state(&cfg_path, "sess-alpha", &cwd);
    s1.summary = "Alpha 会话进展".to_string();
    save_session_state(&cfg_path, &s1).expect("save s1");

    let s1_loaded = load_session_state(&cfg_path, "sess-alpha", &cwd);
    let s2_loaded = load_session_state(&cfg_path, "sess-beta", &cwd);
    assert_eq!(s1_loaded.summary, "Alpha 会话进展");
    assert!(s2_loaded.summary.is_empty());
}

#[test]
fn long_session_compaction_retains_full_requirements_and_only_consumes_whole_turns() {
    let requirement = format!("{}\n保留末尾验收标准", "完整要求。".repeat(1200));
    let parsed = parse_session_synthesis(
        &json!({
            "decisions": requirement,
            "pending_requests": "仍需验证最终产物",
            "files_changed": (0..50).map(|i| format!("src/{i}.rs")).collect::<Vec<_>>()
        })
        .to_string(),
    )
    .unwrap();
    let saved = compose_session_summary(&parsed, &[]);
    assert!(saved.contains(&requirement));
    assert!(saved.contains("src/49.rs"));
    assert!(saved.contains("仍需验证最终产物"));
    let turn = |_id: &str, text: &str| HerdrTurn {
        role: "user".into(),
        blocks: vec![Block {
            text: Some(text.into()),
            ..Default::default()
        }],
    };
    let turns = [turn("first", &requirement), turn("second", "下次继续")];
    let (batch, consumed) = format_rolling_turns_digest(&turns, Some(100));
    assert!(batch.contains(&requirement));
    assert_eq!(consumed, 1);
    let (all, consumed) = format_rolling_turns_digest(&turns, None);
    assert!(all.contains("下次继续"));
    assert_eq!(consumed, 2);
}

#[cfg(test)]
mod corrupt_state_tests {
    #[test]
    fn corrupt_lumen_state_is_preserved_and_saves_fail_loudly() {
        let dir = std::env::temp_dir().join(format!("lumen-corrupt-{}", crate::now_ms()));
        let _ = std::fs::create_dir_all(&dir);
        let path = crate::project_file_path(&dir, "D:/proj").unwrap();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"{broken").unwrap();
        let state = crate::load_project_state(&dir, "D:/proj");
        assert!(!state.load_error.is_empty());
        assert!(crate::save_project_state(&dir, &state).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"{broken");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
