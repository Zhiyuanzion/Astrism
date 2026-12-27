//! Git owns the worktree registry and all filesystem mutations.
use serde::Serialize;
use std::{path::Path, process::Stdio};
use tokio::process::Command;

#[derive(Default, Serialize)]
pub struct Tree {
    path: String,
    branch: String,
    head: String,
    locked: bool,
    missing: bool,
    primary: bool,
    current: bool,
    bare: bool,
}

async fn git(cwd: &Path, args: &[&str]) -> Result<String, String> {
    let mut cmd = Command::new("git");
    #[cfg(windows)]
    cmd.creation_flags(0x08000000);
    cmd.current_dir(cwd)
        .args(args)
        .kill_on_drop(true)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null());
    let out = cmd
        .output()
        .await
        .map_err(|e| format!("无法运行 Git：{e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr)
            .trim()
            .chars()
            .take(900)
            .collect());
    }
    String::from_utf8(out.stdout).map_err(|_| "Git 返回了非 UTF-8 路径".into())
}

async fn list(cwd: &Path) -> Result<Vec<Tree>, String> {
    let top = git(cwd, &["rev-parse", "--show-toplevel"]).await?;
    let root = Path::new(top.trim_end_matches(['\r', '\n']))
        .canonicalize()
        .map_err(|e| e.to_string())?;
    let data = git(cwd, &["worktree", "list", "--porcelain", "-z"]).await?;
    let mut rows = vec![];
    for block in data.split("\0\0").filter(|b| !b.is_empty()) {
        let mut row = Tree {
            primary: rows.is_empty(),
            ..Default::default()
        };
        for field in block.split('\0') {
            let (key, value) = field.split_once(' ').unwrap_or((field, ""));
            match key {
                "worktree" => row.path = value.into(),
                "branch" => row.branch = value.strip_prefix("refs/heads/").unwrap_or(value).into(),
                "HEAD" => row.head = value.chars().take(9).collect(),
                "locked" => row.locked = true,
                "bare" => row.bare = true,
                "prunable" => row.missing = true,
                _ => {}
            }
        }
        if row.path.is_empty() {
            return Err("工作树列表格式无效".into());
        }
        let path = Path::new(&row.path);
        row.missing |= !path.is_dir();
        row.current = path.canonicalize().is_ok_and(|p| p == root);
        rows.push(row);
    }
    Ok(rows)
}

#[tauri::command]
pub async fn hub_worktrees(
    cwd: String,
    action: String,
    path: Option<String>,
    branch: Option<String>,
) -> Result<Vec<Tree>, String> {
    let cwd = Path::new(&cwd);
    if !cwd.is_absolute() || !cwd.is_dir() {
        return Err("请选择本地 Git 仓库目录".into());
    }
    let rows = list(cwd).await?;
    if action == "list" {
        return Ok(rows);
    }
    let path = path.as_deref().unwrap_or("").trim();
    if !Path::new(path).is_absolute() {
        return Err("请填写工作树的绝对路径".into());
    }
    match action.as_str() {
        "create" | "checkout" => {
            let name = branch.as_deref().unwrap_or("").trim();
            if name.is_empty() || name.starts_with('-') || name == "HEAD" {
                return Err("请填写有效的本地分支名".into());
            }
            git(cwd, &["check-ref-format", &format!("refs/heads/{name}")]).await?;
            if action == "create" {
                git(cwd, &["worktree", "add", "-b", name, "--", path, "HEAD"]).await?;
            } else {
                git(
                    cwd,
                    &[
                        "show-ref",
                        "--verify",
                        "--quiet",
                        &format!("refs/heads/{name}"),
                    ],
                )
                .await
                .map_err(|_| "本地分支不存在")?;
                git(cwd, &["worktree", "add", "--", path, name]).await?;
            }
        }
        "remove" => {
            let row = rows
                .iter()
                .find(|r| r.path == path)
                .ok_or("工作树已变化，请刷新")?;
            if row.current || row.primary || row.locked || row.missing || row.bare {
                return Err("无法移除此工作树".into());
            }
            if !git(
                Path::new(path),
                &[
                    "status",
                    "--porcelain",
                    "--ignored",
                    "--untracked-files=all",
                ],
            )
            .await?
            .is_empty()
            {
                return Err("含有改动、未跟踪或忽略文件，已保留工作树".into());
            }
            let base = rows
                .iter()
                .find(|r| r.primary && !r.bare && !r.missing && !r.branch.is_empty())
                .ok_or("主工作树无可用分支")?;
            if row.branch.is_empty() {
                return Err("拒绝清理分离 HEAD 的工作树".into());
            }
            let head = git(Path::new(path), &["rev-parse", "HEAD"]).await?;
            git(
                Path::new(&base.path),
                &["merge-base", "--is-ancestor", head.trim(), "HEAD"],
            )
            .await
            .map_err(|_| "尚未合并至主工作树，已保留分支及工作目录")?;
            git(cwd, &["worktree", "remove", "--", path]).await?;
        }
        _ => return Err("未知工作树操作".into()),
    }
    list(cwd).await
}

/// The destination is always the primary checkout from Git's registry, never a
/// caller-provided path or inferred default branch. Resolve it again on every action.
#[tauri::command]
pub async fn hub_review(
    cwd: String,
    action: String,
    expected: Option<crate::review_git::Version>,
    scope: Option<String>,
    file: Option<String>,
    patch_id: Option<String>,
    paths: Option<Vec<String>>,
    message: Option<String>,
) -> Result<serde_json::Value, String> {
    use crate::review_git as review;
    let here = Path::new(&cwd);
    if !here.is_absolute() || !here.is_dir() {
        return Err("需要本地工作树目录".into());
    }
    let rows = list(here).await?;
    let source = rows
        .iter()
        .find(|r| r.current && !r.bare && !r.missing)
        .ok_or("未找到当前工作树")?;
    if here.canonicalize().map_err(|e| e.to_string())?
        != Path::new(&source.path)
            .canonicalize()
            .map_err(|e| e.to_string())?
    {
        return Err(
            "当前项目是工作树的子目录；为避免影响项目外的文件，请从 Worktree 页打开仓库根目录"
                .into(),
        );
    }
    let primary = rows
        .iter()
        .find(|r| r.primary && !r.bare && !r.missing)
        .ok_or("主工作树不可用")?;
    if source.locked && action != "state" && action != "diff" {
        return Err("工作树已锁定".into());
    }
    let c = std::path::PathBuf::from(&source.path);
    let b = std::path::PathBuf::from(&primary.path);
    tauri::async_runtime::spawn_blocking(move || {
        if action == "state" {
            return serde_json::to_value(review::state(&c, &b)?).map_err(|e| e.to_string());
        }
        let v = expected.ok_or("请先刷新审阅面板")?;
        let name = file.as_deref().unwrap_or("");
        if matches!(action.as_str(), "stage" | "unstage" | "stage_all") {
            return serde_json::to_value(review::update_index(
                &c,
                &v,
                &action,
                name,
                patch_id.as_deref().unwrap_or(""),
                paths.as_deref().unwrap_or_default(),
            )?)
            .map_err(|e| e.to_string());
        }
        if action == "diff" {
            if !review::matches(&c, &b, &v)? {
                return Err("工作树已变化，请刷新".into());
            }
            return serde_json::to_value(review::diff(
                &c,
                &v,
                scope.as_deref().unwrap_or("working"),
                name,
            )?)
            .map_err(|e| e.to_string());
        }
        review::apply(
            &c,
            &b,
            &v,
            &action,
            name,
            patch_id.as_deref().unwrap_or(""),
            message.as_deref().unwrap_or(""),
        )
        .map(serde_json::Value::String)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn create_open_and_only_remove_clean_linked_tree() {
        let dir = std::env::temp_dir().join(format!(
            "astrism-tree-{}-{}",
            std::process::id(),
            crate::models::now_ms()
        ));
        let root = dir.join("project");
        std::fs::create_dir_all(&root).unwrap();
        git(&root, &["init", "-b", "main"]).await.unwrap();
        git(
            &root,
            &[
                "-c",
                "user.name=fixture",
                "-c",
                "user.email=test@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "--allow-empty",
                "-m",
                "seed",
            ],
        )
        .await
        .unwrap();
        let cwd = root.to_str().unwrap().to_string();
        let dest = dir.join("新 工作树");
        let run = |action: &str, path: String| {
            hub_worktrees(
                cwd.clone(),
                action.into(),
                Some(path),
                Some("feature/test".into()),
            )
        };
        let rows = run("create", dest.to_str().unwrap().into()).await.unwrap();
        assert_eq!(rows.len(), 2);
        assert!(rows[0].current);
        let path = rows[1].path.clone();
        assert!(run("remove", rows[0].path.clone()).await.is_err());
        std::fs::write(dest.join("local"), "unsaved").unwrap();
        assert!(run("remove", path.clone()).await.is_err());
        std::fs::remove_file(dest.join("local")).unwrap();
        assert_eq!(run("remove", path.clone()).await.unwrap().len(), 1);
        assert_eq!(run("checkout", path.clone()).await.unwrap().len(), 2);
        run("remove", path).await.unwrap();
        std::fs::remove_dir_all(dir).unwrap();
    }
}
