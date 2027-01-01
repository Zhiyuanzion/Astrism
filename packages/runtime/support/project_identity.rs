use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    path::Path,
    process::{Command, Stdio},
};
include!("../src/workspace_path.rs");
fn hex_digest(digest: &[u8]) -> String {
    digest.iter().map(|b| format!("{b:02x}")).collect()
}
fn hash(bytes: impl AsRef<[u8]>) -> String {
    hex_digest(&Sha256::digest(bytes.as_ref()))
}

fn git(root: &Path, args: &[&str]) -> Option<String> {
    let mut c = Command::new("git");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    let res = c
        .current_dir(root)
        .args(["--no-optional-locks", "rev-parse"])
        .args(args)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_COMMON_DIR")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    res.status
        .success()
        .then(|| String::from_utf8_lossy(&res.stdout).trim_end().to_owned())
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Scope {
    pub project_id: String,
    pub worktree_id: String,
    pub view_id: String,
    pub cwd: String,
    pub branch: String,
    pub head: String,
}
pub(crate) fn scope(root: &Path) -> Scope {
    let cwd = normalize_cwd(&root.to_string_lossy());
    let worktree_id = hash(&cwd);
    let git_root = git(root, &["--path-format=absolute", "--git-common-dir"]);
    let project_id = git_root
        .as_ref()
        .map(|d| {
            hash(format!(
                "{}\0{}",
                normalize_cwd(d),
                git(root, &["--show-prefix"]).unwrap_or_default()
            ))
        })
        .unwrap_or_else(|| worktree_id.clone());
    let head = git_root
        .as_ref()
        .and_then(|_| git(root, &["--verify", "HEAD"]))
        .unwrap_or_default();
    let branch = git_root
        .as_ref()
        .and_then(|_| git(root, &["--abbrev-ref", "HEAD"]))
        .unwrap_or_default();
    let branch_key = if branch == "HEAD" || branch.is_empty() {
        &head
    } else {
        &branch
    };
    let view_id = hash(format!("{project_id}\0{worktree_id}\0{branch_key}"));
    Scope {
        project_id,
        worktree_id,
        view_id,
        cwd,
        branch,
        head,
    }
}
