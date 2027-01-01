use super::*;
#[test]
fn session_memo_does_not_edit_project_or_transcript() {
    let temp = tempfile::tempdir().unwrap();
    let cfg = temp.path().join("config.json");
    write_memo(&cfg,"lumen_update_state",&json!({"session_id":"a","cwd":"project","summary":"first","requirements":[{"title":"verify"}]})).unwrap();
    let s = session(&cfg, "a", "project").unwrap();
    assert_eq!(s.summary, "first");
    assert_eq!(s.requirements[0].status, "active");
    assert_eq!(s.revision, 1);
    let p = project(&cfg, "project").unwrap();
    assert!(p.project_status.summary.is_empty());
    assert!(p.user_requirements.is_empty());
    write_memo(&cfg,"lumen_update_state",&json!({"session_id":"a","cwd":"project","requirements":[{"id":s.requirements[0].id,"status":"done"}]})).unwrap();
    let s = session(&cfg, "a", "project").unwrap();
    assert_eq!(s.requirements.len(), 1);
    assert_eq!(s.requirements[0].status, "done");
}
#[test]
fn migrating_retains_original_notes_and_unmodified_legacy_bytes() {
    let d = tempfile::tempdir().unwrap();
    let cfg = d.path().join("cfg.json");
    let target = session_file_path(&cfg, "s").unwrap();
    fs::create_dir_all(target.parent().unwrap()).unwrap();
    let old=br#"{"session_id":"s","cwd":"test","summary":"old","goal":"goal","active_work":{"next_action":"old notes"}}"#;
    fs::write(&target, old).unwrap();
    assert!(session(&cfg, "s", "test").unwrap().summary.contains("goal"));
    write_memo(
        &cfg,
        "setSessionSummary",
        &json!({"session_id":"s","cwd":"test","summary":"new"}),
    )
    .unwrap();
    assert_eq!(fs::read(target.with_extension("v1.backup")).unwrap(), old);
    assert!(!fs::read_to_string(target).unwrap().contains("active_work"));
}

#[test]
fn runtime_context_selects_own_session_for_native_and_external_agents() {
    for native in [true, false] {
        let mut p = json!({"summary":"resume this conversation"});
        inherit_context(
            &mut p,
            &json!({"native":native,"sessionId":"s","cwd":"project"}),
        );
        assert_eq!(p["session_id"], "s");
        assert!(session_scope(&p).unwrap());
    }
}

#[test]
fn dream_batches_complete_exchanges_and_retains_unanswered_user_message() {
    let turns: Vec<_> = [
        "user",
        "assistant",
        "assistant",
        "user",
        "assistant",
        "user",
    ]
    .into_iter()
    .map(|role| json!({"role":role}))
    .collect();
    assert_eq!(dream::completed_exchanges(&turns, 0), vec![0..3, 3..5]);
    assert_eq!(dream::completed_exchanges(&turns, 3), vec![3..5]);
    assert!(dream::completed_exchanges(&turns, 5).is_empty());
}
