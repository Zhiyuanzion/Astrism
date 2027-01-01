//! Git owns the worktree registry and all filesystem mutations.
use serde::{Deserialize, Serialize};
use std::{path::Path, process::Stdio};
use tokio::process::Command;

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
pub struct Tree {
    path: String,
    branch: String,
    head: String,
    locked: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    lock_reason: Option<String>,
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
                "HEAD" => row.head = value.into(),
                "locked" => {
                    row.locked = true;
                    row.lock_reason = Some(value.into());
                }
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

/// Only the coordinator can mint a candidate. The review surface returns
/// a boolean for this task, never a checkout path or a Git argument.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct TaskTree {
    pub base: Tree,
    pub branch: String,
    pub path: String,
}

pub(crate) async fn task_source(cwd: &str) -> Result<Tree, String> {
    let root = Path::new(cwd);
    if !root.is_absolute() || !root.is_dir() {
        return Err("需要本地 Git 仓库根目录".into());
    }
    let source = list(root)
        .await?
        .into_iter()
        .find(|r| r.current && !r.bare && !r.locked && !r.missing)
        .ok_or("当前工作树不可用或已锁定")?;
    if source.branch.is_empty() || source.head.is_empty() || source.head.bytes().all(|b| b == b'0')
    {
        return Err("请先在本地分支上提交基线".into());
    }
    if root.canonicalize().map_err(|e| e.to_string())?
        != Path::new(&source.path)
            .canonicalize()
            .map_err(|e| e.to_string())?
    {
        return Err("只可从仓库根目录创建隔离任务".into());
    }
    Ok(source)
}

impl TaskTree {
    pub(crate) fn candidate(base: &Tree, token: &str) -> Option<Self> {
        if token.is_empty()
            || !token
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return None;
        }
        let parent = Path::new(&base.path).parent()?;
        let target = parent.join(format!("astrism-{token}"));
        let path = target.to_str()?.to_owned();
        #[cfg(windows)]
        let path = path.replace('\\', "/");
        Some(Self {
            base: base.clone(),
            branch: format!("astrism/{token}"),
            path,
        })
    }

    fn lock_reason(&self) -> String {
        format!("Astrism task {}", self.branch)
    }

    pub(crate) async fn setup(&self, cwd: &str) -> Result<(), String> {
        let source = task_source(cwd).await?;
        let token = self.branch.strip_prefix("astrism/").ok_or("无效任务分支")?;
        if Self::candidate(&source, token).as_ref() != Some(self) {
            return Err("来源工作树或提交已变化，请重新确认".into());
        }
        // Claim a fresh sibling atomically. Git itself accepts existing empty
        // directories, including a path somebody else created after preview.
        std::fs::create_dir(&self.path).map_err(|e| format!("不能新建任务目录：{e}"))?;
        git(
            Path::new(cwd),
            &[
                "-c",
                "core.hooksPath=/dev/null",
                "worktree",
                "add",
                "--lock",
                "--reason",
                &self.lock_reason(),
                "-b",
                &self.branch,
                "--",
                &self.path,
                &source.head,
            ],
        )
        .await?;
        let row = self.owned_row(cwd).await?;
        if row.head != source.head {
            return Err("新工作树与确认的基线不一致，已保留供检查".into());
        }
        Ok(())
    }

    async fn owned_row(&self, cwd: &str) -> Result<Tree, String> {
        let reason = self.lock_reason();
        let want_path = crate::plugins::lumen::normalize_cwd(&self.path);
        list(Path::new(cwd))
            .await?
            .into_iter()
            .find(|r| {
                !r.primary
                    && !r.current
                    && !r.missing
                    && !r.bare
                    && crate::plugins::lumen::normalize_cwd(&r.path) == want_path
                    && r.branch == self.branch
                    && r.lock_reason.as_ref() == Some(&reason)
            })
            .ok_or_else(|| "任务工作树或锁已变化，请手动核对".into())
    }

    pub(crate) async fn release(&self, cwd: &str) -> Result<(), String> {
        self.owned_row(cwd).await?;
        git(Path::new(cwd), &["worktree", "unlock", "--", &self.path]).await?;
        Ok(())
    }
}
// Capture only the rows the user actually acted on. An unrelated
// worktree being added or updated must not invalidate this selection.
#[derive(Clone, Deserialize)]
pub struct Selection {
    current: Tree,
    primary: Tree,
    target: Option<Tree>,
}

#[tauri::command]
pub async fn hub_worktrees(
    cwd: String,
    action: String,
    path: Option<String>,
    branch: Option<String>,
    expected: Option<Selection>,
) -> Result<Vec<Tree>, String> {
    let cwd = Path::new(&cwd);
    if !cwd.is_absolute() || !cwd.is_dir() {
        return Err("请选择本地 Git 仓库目录".into());
    }
    let rows = list(cwd).await?;
    if action == "list" {
        return Ok(rows);
    }
    let expected = expected.ok_or("请先刷新工作树再操作")?;
    let current = rows
        .iter()
        .find(|r| r.current && !r.missing && !r.bare)
        .ok_or("未找到当前工作树")?;
    let primary = rows.iter().find(|r| r.primary).ok_or("主工作树不可用")?;
    if current != &expected.current || primary != &expected.primary {
        return Err("来源工作树或主工作树已变化，请刷新再确认".into());
    }
    let path = path.as_deref().unwrap_or("");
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
                // Always start from the exact commit shown in the form.
                git(
                    cwd,
                    &["worktree", "add", "-b", name, "--", path, &current.head],
                )
                .await?;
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
        "open" | "remove" => {
            let row = rows
                .iter()
                .find(|r| r.path == path)
                .filter(|r| Some(*r) == expected.target.as_ref() && !r.missing && !r.bare)
                .ok_or("工作树已变化，请刷新再确认")?;
            if action == "open" {
                return Ok(rows);
            }
            if row.current
                || row.primary
                || row.locked
                || primary.missing
                || primary.bare
                || primary.locked
            {
                return Err("无法移除此工作树".into());
            }
            let row = row.clone();
            let base = primary.clone();
            tauri::async_runtime::spawn_blocking(move || {
                crate::review_git::remove_linked(
                    Path::new(&row.path),
                    Path::new(&base.path),
                    &row.branch,
                    &row.head,
                    &base.branch,
                    &base.head,
                )
            })
            .await
            .map_err(|e| e.to_string())??;
        }
        _ => return Err("未知工作树操作".into()),
    }
    list(cwd).await
}

/// The destination is always the primary checkout from Git's registry, never a
/// caller-provided path or inferred default branch. Resolve it again on every action.
#[tauri::command]
pub async fn hub_review(
    state: tauri::State<'_, crate::models::AppState>,
    cwd: String,
    action: String,
    expected: Option<crate::review_git::Version>,
    selection: Option<crate::review_git::GithubSelection>,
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
    let github = matches!(action.as_str(), "pr_status" | "actions_log" | "pr_comments");
    let read_only = github || matches!(action.as_str(), "state" | "diff");
    // Read review data using Git's actual worktree root even if a project
    // or Agent works in a subdirectory. Mutations still require the caller
    // to explicitly select that repository root.
    if !read_only && here.canonicalize().map_err(|e| e.to_string())?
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
    if source.locked && !read_only {
        return Err("工作树已锁定".into());
    }
    let c = std::path::PathBuf::from(&source.path);
    let b = std::path::PathBuf::from(&primary.path);
    let trail=crate::plugins::trail::provenance::owner(&state);
    tauri::async_runtime::spawn_blocking(move || {
        if action == "state" {
            return serde_json::to_value(review::state(&c, &b)?).map_err(|e| e.to_string());
        }
        let v = expected.ok_or("请先刷新审阅面板")?;
        if github {
            return review::github_read(&c, &b, &v, &action, selection);
        }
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
            let patch = review::diff(&c, &v, scope.as_deref().unwrap_or("working"), name)?;
            let attribution = crate::plugins::trail::provenance::review(trail.as_ref(), &c, name, &patch.text);
            let mut payload = serde_json::to_value(patch).map_err(|e|e.to_string())?;
            payload["attribution"] = attribution;
            return Ok(payload);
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
