use crate::plugins::lumen;
use serde_json::json;
use tempfile::TempDir;

#[test]
fn project_context_survives_git_refresh_and_requirement_updates() {
    let dir = TempDir::new().expect("tempdir");
    let cfg_path = dir.path().join("config.json");
    let project = dir.path().join("repo");
    std::fs::create_dir_all(&project).unwrap();
    let cwd = project.to_string_lossy().to_string();

    let res = lumen::apply_agent_update(
        &cfg_path,
        &json!({
            "cwd": cwd,
            "summary": "Astrism 桌面端核心架构",
            "requirements": [{"title": "精简 exe 体积", "status": "open"}]
        }),
        lumen::Config::default().max_trail_items,
    )
    .expect("apply_agent_update");
    assert_eq!(res["ok"], json!(true));

    let state = lumen::load_project_state(&cfg_path, &cwd);
    assert_eq!(state.project_status.summary, "Astrism 桌面端核心架构");
    assert!(state.user_requirements.iter().any(|r| r.title.contains("精简 exe 体积") || r.detail.contains("精简 exe 体积")));

    lumen::refresh_git_status(&cfg_path, &cwd).expect("refresh Git metadata");
    lumen::apply_agent_update(
        &cfg_path,
        &json!({"cwd": cwd, "summary": "", "requirements": [{"title": "精简 exe 体积", "status": "active"}]}),
        lumen::Config::default().max_trail_items,
    ).expect("update requirements");
    assert_eq!(lumen::load_project_state(&cfg_path, &cwd).project_status.summary, "Astrism 桌面端核心架构");
    let prompt = lumen::format_prompt_context(&cfg_path, &cwd, 2000);
    assert!(prompt.contains("Astrism 桌面端核心架构"));
    assert!(prompt.contains("精简 exe 体积"));
}

#[test]
fn session_lumen_state_roundtrip_is_isolated_per_session() {
    let dir = TempDir::new().expect("tempdir");
    let cfg_path = dir.path().join("config.json");
    let cwd = dir.path().to_string_lossy().to_string();

    let mut s1 = lumen::load_session_state(&cfg_path, "sess-alpha", &cwd);
    s1.summary = "Alpha 会话进展".to_string();
    lumen::save_session_state(&cfg_path, &s1).expect("save s1");

    let s1_loaded = lumen::load_session_state(&cfg_path, "sess-alpha", &cwd);
    let s2_loaded = lumen::load_session_state(&cfg_path, "sess-beta", &cwd);
    assert_eq!(s1_loaded.summary, "Alpha 会话进展");
    assert!(s2_loaded.summary.is_empty());
}
