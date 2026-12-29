use astrism_lib::worktrees::hub_worktrees;
use std::process::Command;
use tempfile::TempDir;

fn git(cwd: &std::path::Path, args: &[&str]) {
    let out = Command::new("git")
        .args(args)
        .current_dir(cwd)
        .output()
        .expect("run git");
    assert!(
        out.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&out.stderr)
    );
}

#[tokio::test]
async fn worktree_create_list_and_remove_lifecycle() {
    let dir = TempDir::new().expect("tempdir");
    let repo = dir.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();

    git(&repo, &["init", "-b", "main"]);
    git(&repo, &["config", "user.email", "test@astrism.local"]);
    git(&repo, &["config", "user.name", "Astrism Test"]);
    std::fs::write(repo.join("README.md"), "# test\n").unwrap();
    git(&repo, &["add", "README.md"]);
    git(&repo, &["commit", "-m", "init"]);

    let cwd = repo.to_string_lossy().to_string();
    let initial = hub_worktrees(cwd.clone(), "list".to_string(), None, None, None)
        .await
        .expect("list initial worktrees");
    assert_eq!(initial.len(), 1);
    let initial_json = serde_json::to_value(&initial[0]).unwrap();
    assert_eq!(initial_json["primary"], true);

    let wt_path = dir.path().join("repo-feat");
    // Unpinned create must be rejected
    assert!(hub_worktrees(
        cwd.clone(),
        "create".to_string(),
        Some(wt_path.to_string_lossy().to_string()),
        Some("feat/test-wt".to_string()),
        None,
    )
    .await
    .is_err());

    let create_expected = serde_json::from_value(serde_json::json!({
        "current": initial_json,
        "primary": initial_json,
    }))
    .unwrap();
    let created = hub_worktrees(
        cwd.clone(),
        "create".to_string(),
        Some(wt_path.to_string_lossy().to_string()),
        Some("feat/test-wt".to_string()),
        Some(create_expected),
    )
    .await
    .expect("create worktree");
    assert_eq!(created.len(), 2);
    assert!(wt_path.join("README.md").exists());

    let target_json = created
        .iter()
        .map(|t| serde_json::to_value(t).unwrap())
        .find(|v| v["primary"] == false)
        .expect("created secondary worktree");
    let remove_expected = serde_json::from_value(serde_json::json!({
        "current": initial_json,
        "primary": initial_json,
        "target": target_json,
    }))
    .unwrap();
    let after_remove = hub_worktrees(
        cwd.clone(),
        "remove".to_string(),
        Some(target_json["path"].as_str().unwrap().to_string()),
        None,
        Some(remove_expected),
    )
    .await
    .expect("remove worktree");
    assert_eq!(after_remove.len(), 1);
}
