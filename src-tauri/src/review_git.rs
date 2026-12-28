//! Git review actions. Caller resolves both paths from Git's worktree registry.
//! Inputs are argv, never shell commands. No implicit add, push, PR or cleanup.
mod pr_status;
pub use pr_status::pr_status;
use serde::{Deserialize, Serialize};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    io::Read,
    path::Path,
    process::{Command, Stdio},
};

type R<T> = Result<T, String>;
const CAP: usize = 2 * 1024 * 1024;
fn run(cwd: &Path, program: &str, args: &[&str], accept_one: bool) -> R<String> {
    #[cfg(test)]
    if let Some(answer) = tests::intercept(program, args) {
        return answer;
    }
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    cmd.current_dir(cwd)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GCM_INTERACTIVE", "Never")
        .env("GH_PROMPT_DISABLED", "1")
        .env_remove("GH_REPO")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("无法运行 {program}：{e}"))?;
    let stderr = child.stderr.take().ok_or("无法读取错误信息")?;
    let err = std::thread::spawn(move || {
        let mut msg = Vec::new();
        let mut stream = stderr;
        let _ = (&mut stream).take(4096).read_to_end(&mut msg);
        let _ = std::io::copy(&mut stream, &mut std::io::sink());
        msg
    });
    let mut bytes = Vec::new();
    let result = child
        .stdout
        .take()
        .ok_or("无法读取输出")?
        .take(CAP as u64 + 1)
        .read_to_end(&mut bytes);
    if result.is_err() || bytes.len() > CAP {
        let _ = child.kill();
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    let msg = err.join().unwrap_or_default();
    result.map_err(|e| e.to_string())?;
    if bytes.len() > CAP {
        return Err("输出超过 2 MiB，未显示或处理部分结果".into());
    }
    if !status.success() && !(accept_one && status.code() == Some(1)) {
        let detail = String::from_utf8_lossy(&msg);
        return Err(if detail.trim().is_empty() {
            format!("{program} 操作失败 ({status})")
        } else {
            detail.trim().chars().take(700).collect()
        });
    }
    String::from_utf8(bytes).map_err(|_| "非 UTF-8 内容，不能作为文本审阅".into())
}
fn git(c: &Path, a: &[&str]) -> R<String> {
    let mut args = vec!["--literal-pathspecs"];
    args.extend_from_slice(a);
    run(c, "git", &args, false)
}
fn token(s: &str) -> String {
    let mut h = DefaultHasher::new();
    s.hash(&mut h);
    format!("{:016x}", h.finish())
}
fn head(c: &Path) -> R<String> {
    Ok(git(c, &["rev-parse", "--verify", "HEAD"])?.trim().into())
}
fn branch(c: &Path) -> R<String> {
    Ok(git(c, &["symbolic-ref", "--quiet", "--short", "HEAD"])
        .map_err(|_| "分离 HEAD 或主工作树没有分支")?
        .trim()
        .into())
}
fn safe_file(s: &str) -> bool {
    !s.is_empty()
        && !s.contains(['\\', ':'])
        && !s.chars().any(char::is_control)
        && s.split('/')
            .all(|p| !p.is_empty() && p != "." && p != ".." && !p.eq_ignore_ascii_case(".git"))
}
fn gh_slug(url: &str) -> Option<String> {
    let rest = url
        .strip_prefix("https://github.com/")
        .or_else(|| url.strip_prefix("git@github.com:"))
        .or_else(|| url.strip_prefix("ssh://git@github.com/"))?;
    let slug = rest.strip_suffix(".git").unwrap_or(rest);
    let (owner, repo) = slug.split_once('/')?;
    let ok = |s: &str| {
        !s.is_empty()
            && !s.starts_with(['.', '-'])
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
    };
    (ok(owner) && ok(repo)).then(|| slug.to_string())
}
fn remote(c: &Path) -> Option<(String, String)> {
    let names = git(c, &["remote"]).ok()?;
    let name = if names.lines().any(|s| s == "origin") {
        "origin"
    } else {
        let mut iter = names.lines();
        let only = iter.next()?;
        if iter.next().is_some()
            || only.starts_with('-')
            || !only
                .bytes()
                .all(|x| x.is_ascii_alphanumeric() || b"._-".contains(&x))
        {
            return None;
        }
        only
    };
    let first = git(c, &["remote", "get-url", "--all", name]).ok()?;
    let push = git(c, &["remote", "get-url", "--push", "--all", name]).ok()?;
    let slug = gh_slug(first.trim())?;
    if first.lines().count() != 1
        || push.lines().count() != 1
        || gh_slug(push.trim())?.to_lowercase() != slug.to_lowercase()
    {
        return None;
    }
    // A mirror configuration can turn an ordinary push into a multi-ref push.
    if git(
        c,
        &[
            "config",
            "--bool",
            "--get",
            &format!("remote.{name}.mirror"),
        ],
    )
    .unwrap_or_default()
    .trim()
        == "true"
    {
        return None;
    }
    Some((name.to_owned(), slug))
}
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Version {
    pub source_path: String,
    pub base_path: String,
    pub branch: String,
    pub head: String,
    pub base: String,
    pub base_head: String,
    pub staged_id: String,
    pub remote: Option<String>,
    pub remote_name: Option<String>,
}
#[derive(Serialize, Debug)]
pub struct State {
    pub version: Version,
    pub linked: bool,
    pub working: Vec<String>,
    pub staged: Vec<String>,
    pub committed: Vec<String>,
}
fn names(c: &Path, args: &[&str]) -> R<Vec<String>> {
    Ok(git(c, args)?
        .split('\0')
        .filter(|s| !s.is_empty())
        .map(String::from)
        .collect())
}
// One porcelain snapshot supplies branch, HEAD, index identity and both file lists.
// Never include the worktree mode or Y column in the index fingerprint.
#[derive(Serialize)]
pub struct IndexState {
    branch: String,
    head: String,
    staged_id: String,
    staged: Vec<String>,
    working: Vec<String>,
}

fn index_state(c: &Path) -> R<IndexState> {
    let raw = git(
        c,
        &[
            "--no-optional-locks",
            "status",
            "--porcelain=v2",
            "--branch",
            "--no-ahead-behind",
            "--no-renames",
            "-uall",
            "-z",
        ],
    )?;
    let mut branch = None;
    let mut head = None;
    let mut staged = Vec::new();
    let mut working = Vec::new();
    let mut identity = String::new();
    for record in raw.split_terminator('\0') {
        if let Some(value) = record.strip_prefix("# branch.oid ") {
            head = Some(value.to_owned());
        } else if let Some(value) = record.strip_prefix("# branch.head ") {
            branch = Some(value.to_owned());
        } else if let Some(path) = record.strip_prefix("? ") {
            working.push(path.to_owned());
        } else if record.starts_with("1 ") {
            let f: Vec<_> = record.splitn(9, ' ').collect();
            if f.len() != 9 || f[1].len() != 2 {
                return Err("无法解析 Git 文件状态".into());
            }
            if !f[1].starts_with('.') {
                staged.push(f[8].to_owned());
                identity.push_str(&format!("{} {} {}\0", f[4], f[7], f[8]));
            }
            if !f[1].ends_with('.') {
                working.push(f[8].to_owned());
            }
        } else if record.starts_with("u ") {
            return Err("存在未解决的 Git 冲突，请先解决冲突".into());
        } else if !record.starts_with("# ") {
            return Err("未知 Git 文件状态".into());
        }
    }
    staged.sort();
    working.sort();
    let branch = branch
        .filter(|s| s != "(detached)")
        .ok_or("当前为分离 HEAD")?;
    let head = head
        .filter(|s| s != "(initial)")
        .ok_or("请先创建初始提交")?;
    Ok(IndexState {
        branch,
        head,
        staged,
        working,
        staged_id: token(&identity),
    })
}

fn verify_index(c: &Path, v: &Version) -> R<IndexState> {
    // These paths are Git registry entries. Two independent checkouts can
    // have identical HEAD, branch name, and staged contents.
    if c.to_str() != Some(v.source_path.as_str()) {
        return Err("审阅来源工作树已变化，请重新打开".into());
    }
    let idx = index_state(c)?;
    if idx.branch != v.branch || idx.head != v.head || idx.staged_id != v.staged_id {
        return Err("分支或暂存区已变化，请刷新再确认".into());
    }
    Ok(idx)
}

fn version(c: &Path, b: &Path) -> R<Version> {
    version_for(c, b, &index_state(c)?)
}
fn version_for(c: &Path, b: &Path, idx: &IndexState) -> R<Version> {
    let (remote_name, remote) = remote(c).unzip();
    let (mut base, mut base_head) = if c == b {
        (idx.branch.clone(), idx.head.clone())
    } else {
        (branch(b)?, head(b)?)
    };
    // On the primary worktree compare a topic branch to the local
    // remote HEAD. Linked worktrees keep their actual merge target.
    if c == b {
        if let Some(name) = &remote_name {
            let prefix = format!("refs/remotes/{name}/");
            let reference = format!("{prefix}HEAD");
            if let Ok(target) = git(c, &["symbolic-ref", "--quiet", &reference]) {
                if let Some(branch) = target.trim().strip_prefix(&prefix) {
                    if let Ok(oid) = git(c, &["rev-parse", "--verify", target.trim()]) {
                        base = branch.to_string();
                        base_head = oid.trim().to_string();
                    }
                }
            }
        }
    }
    Ok(Version {
        source_path: c.to_str().ok_or("无效工作树路径")?.into(),
        base_path: b.to_str().ok_or("无效主工作树路径")?.into(),
        branch: idx.branch.clone(),
        head: idx.head.clone(),
        base,
        base_head,
        staged_id: idx.staged_id.clone(),
        remote,
        remote_name,
    })
}
pub fn matches(c: &Path, b: &Path, expected: &Version) -> R<bool> {
    if b.to_str() != Some(expected.base_path.as_str())
        || (c != b && (head(b)? != expected.base_head || branch(b)? != expected.base))
    {
        return Ok(false);
    }
    verify_index(c, expected).map(|_| true)
}
fn fork(c: &Path, v: &Version) -> R<String> {
    Ok(git(c, &["merge-base", &v.head, &v.base_head])?
        .trim()
        .into())
}
fn files(c: &Path, v: &Version, scope: &str) -> R<Vec<String>> {
    let mut rows = match scope {
        "working" => {
            let mut r = names(c, &["diff", "--name-only", "--no-renames", "-z", "--"])?;
            r.extend(names(
                c,
                &["ls-files", "--others", "--exclude-standard", "-z"],
            )?);
            r
        }
        "staged" => names(
            c,
            &[
                "diff",
                "--cached",
                "--name-only",
                "--no-renames",
                "-z",
                &v.head,
                "--",
            ],
        )?,
        "committed" => names(
            c,
            &[
                "diff",
                "--name-only",
                "--no-renames",
                "-z",
                &fork(c, v)?,
                &v.head,
                "--",
            ],
        )?,
        _ => return Err("未知差异类型".into()),
    };
    rows.sort();
    rows.dedup();
    Ok(rows)
}
pub fn state(c: &Path, b: &Path) -> R<State> {
    let idx = index_state(c)?;
    let v = version_for(c, b, &idx)?;
    Ok(State {
        working: idx.working,
        staged: idx.staged,
        committed: files(c, &v, "committed")?,
        linked: c.canonicalize().ok() != b.canonicalize().ok(),
        version: v,
    })
}
#[derive(Serialize, Debug)]
pub struct Patch {
    pub text: String,
    pub id: String,
}
pub fn diff(c: &Path, v: &Version, scope: &str, file: &str) -> R<Patch> {
    if !safe_file(file) || !files(c, v, scope)?.iter().any(|p| p == file) {
        return Err("文件不在该差异列表，请刷新".into());
    }
    let origin = if scope == "committed" {
        fork(c, v)?
    } else {
        String::new()
    };
    let mut a = vec![
        "--literal-pathspecs",
        "diff",
        "--no-ext-diff",
        "--no-textconv",
        "--no-color",
        "--no-renames",
        "--unified=3",
    ];
    let untracked = scope == "working"
        && names(
            c,
            &[
                "ls-files",
                "--others",
                "--exclude-standard",
                "-z",
                "--",
                file,
            ],
        )?
        .iter()
        .any(|p| p == file);
    match scope {
        "working" if untracked => a.extend(["--no-index", "--", "/dev/null", file]),
        "working" => a.extend(["--", file]),
        "staged" => a.extend(["--cached", v.head.as_str(), "--", file]),
        "committed" => a.extend([origin.as_str(), v.head.as_str(), "--", file]),
        _ => return Err("未知差异类型".into()),
    }
    if untracked
        && std::fs::symlink_metadata(c.join(file))
            .map_err(|e| e.to_string())?
            .is_dir()
    {
        return Err("不审阅嵌套仓库目录".into());
    }
    let raw = run(c, "git", &a, untracked)?;
    Ok(Patch {
        id: token(&raw),
        text: raw,
    })
}
fn clean(c: &Path, ignored: bool) -> R<()> {
    let mut a = vec![
        "status",
        "--porcelain=v1",
        "--untracked-files=all",
        "--ignore-submodules=none",
    ];
    if ignored {
        a.push("--ignored")
    }
    if !git(c, &a)?.is_empty() {
        return Err("工作树内有改动或本地文件，操作已停止".into());
    }
    Ok(())
}
pub(crate) fn idle(c: &Path) -> R<()> {
    let dir = git(c, &["rev-parse", "--absolute-git-dir"])?;
    for mark in [
        "MERGE_HEAD",
        "CHERRY_PICK_HEAD",
        "REVERT_HEAD",
        "BISECT_LOG",
        "rebase-merge",
        "rebase-apply",
        "sequencer",
    ] {
        if Path::new(dir.trim_end()).join(mark).exists() {
            return Err("Git 操作尚未结束，请先处理冲突、合并或变基".into());
        }
    }
    Ok(())
}
/// Both removal entry points use the same guards. Resolve the two live
/// checkouts once more after the (potentially slow) cleanliness check.
pub(crate) fn remove_linked(
    c: &Path,
    b: &Path,
    source_branch: &str,
    source_head: &str,
    base_branch: &str,
    base_head: &str,
) -> R<()> {
    if source_branch.is_empty()
        || base_branch.is_empty()
        || source_branch == base_branch
        || c.canonicalize().map_err(|e| e.to_string())?
            == b.canonicalize().map_err(|e| e.to_string())?
    {
        return Err("需要独立且有分支的工作树".into());
    }
    idle(c)?;
    idle(b)?;
    git(b, &["merge-base", "--is-ancestor", source_head, base_head])
        .map_err(|_| "分支尚未合并；工作树已保留")?;
    clean(c, true)?;
    if branch(c)? != source_branch
        || head(c)? != source_head
        || branch(b)? != base_branch
        || head(b)? != base_head
    {
        return Err("工作树或合并目标已变化，请刷新再确认".into());
    }
    git(
        b,
        &[
            "worktree",
            "remove",
            "--",
            c.to_str().ok_or("无效工作树路径")?,
        ],
    )?;
    Ok(())
}

pub fn update_index(
    c: &Path,
    v: &Version,
    action: &str,
    file: &str,
    patch_id: &str,
    paths: &[String],
) -> R<IndexState> {
    use std::io::Write;
    let idx = verify_index(c, v)?;
    idle(c)?;
    match action {
        "stage_all" => {
            if paths.is_empty() || paths != idx.working {
                return Err("未暂存列表已变化，请刷新后再全部暂存".into());
            }
            // One index transaction, even beyond the Windows argv length limit.
            let mut list = tempfile::NamedTempFile::new().map_err(|e| e.to_string())?;
            for path in paths {
                if !safe_file(path) || c.join(path).is_dir() {
                    return Err(format!("请单独处理目录或不支持的路径 {path}"));
                }
                write!(list, "{path}\0").map_err(|e| e.to_string())?;
            }
            list.flush().map_err(|e| e.to_string())?;
            let arg = format!(
                "--pathspec-from-file={}",
                list.path().to_str().ok_or("无效临时路径")?
            );
            git(c, &["add", "-A", "--pathspec-file-nul", &arg])?;
        }
        "unstage" => {
            if !safe_file(file) || !idx.staged.iter().any(|p| p == file) {
                return Err("文件不在暂存区，请刷新".into());
            }
            git(c, &["restore", "--staged", "--source", &v.head, "--", file])?;
        }
        "stage" => {
            let patch = diff(c, &v, "working", file)?;
            if patch
                .text
                .lines()
                .any(|s| s.starts_with("Binary files ") || s.starts_with("GIT binary patch"))
                || patch.text.chars().count() > 96000
            {
                return Err("二进制或被截断的差异不可由面板暂存".into());
            }
            if !patch_id.is_empty() && patch.id != patch_id {
                return Err("文件在预览后已变化".into());
            }
            git(c, &["add", "--", file])?;
        }
        _ => return Err("未知暂存操作".into()),
    }
    let next = index_state(c).map_err(|e| format!("索引已更新，请刷新以核对结果。{e}"))?;
    if next.branch != v.branch || next.head != v.head {
        return Err("暂存期间分支已变化，请刷新".into());
    }
    Ok(next)
}
pub fn apply(
    c: &Path,
    b: &Path,
    expected: &Version,
    action: &str,
    file: &str,
    patch_id: &str,
    message: &str,
) -> R<String> {
    if matches!(action, "stage" | "unstage") {
        update_index(c, expected, action, file, patch_id, &[])?;
        return Ok("暂存区已更新".into());
    }
    let v = version(c, b)?;
    if &v != expected {
        return Err("分支、暂存区或远端已变化；请刷新再确认".into());
    }
    idle(c)?;
    let src = format!("refs/heads/{}", v.branch);
    let dst = format!("refs/heads/{}", v.base);
    match action {
        "branch" => {
            let name = message.trim();
            if name.is_empty()
                || name.starts_with('-')
                || name.starts_with('@')
                || git(c, &["check-ref-format", "--branch", name]).is_err()
            {
                return Err("请填写有效的分支名称".into());
            }
            git(c, &["switch", "-c", name])?;
            Ok(format!("已切换至 {name}"))
        }
        "commit" => {
            if message.trim().is_empty() || message.len() > 4000 {
                return Err("请输入提交说明（最多 4000 字节）".into());
            }
            if files(c, &v, "staged")?.is_empty() {
                return Err("暂存区为空".into());
            }
            git(c, &["commit", "-m", message.trim()])?;
            Ok(format!("已提交 {}", head(c)?))
        }
        "publish" => {
            let name = v.remote_name.as_deref().ok_or("需要有效的 GitHub 远端")?;
            let slug = v.remote.as_deref().ok_or("需要有效的 GitHub 远端")?;
            if src == dst || message.trim().is_empty() || message.len() > 256 {
                return Err("需要功能分支和有效标题（最多 256 字节）".into());
            }
            // Fail before any commit or push when credentials or the base are
            // unavailable. Never guess which unstaged files belong to the user.
            run(
                c,
                "gh",
                &["auth", "status", "--hostname", "github.com"],
                false,
            )
            .map_err(|_| "gh 未安装或未登录；未执行任何步骤")?;
            git(c, &["ls-remote", "--exit-code", "--heads", name, &dst])
                .map_err(|_| "无法验证远端目标分支；未执行任何步骤")?;
            apply(c, b, &v, "commit", "", "", message)?;
            let next = version(c, b)?;
            if next.branch != v.branch
                || next.base != v.base
                || next.base_head != v.base_head
                || next.remote_name != v.remote_name
                || next.remote.as_deref() != Some(slug)
            {
                return Err("已提交；目标变化，未推送或开 PR".into());
            }
            apply(c, b, &next, "push", "", "", "")
                .map_err(|e| format!("已提交；推送未获确认，未开 PR：{e}"))?;
            apply(c, b, &next, "pr", "", "", message)
                .map_err(|e| format!("已提交并推送；PR 未获确认，请先查看远端再重试：{e}"))
        }
        "push" | "pr" => {
            let name = v.remote_name.as_deref().ok_or("需要有效的 GitHub 远端")?;
            let slug = v
                .remote
                .as_ref()
                .ok_or("需要唯一、方向一致的 GitHub 远端，且不能为镜像")?;
            // Push pins the confirmed commit. Neither push nor PR reads
            // the worktree or includes any uncommitted index changes.
            if action == "push" {
                git(
                    c,
                    &[
                        "-c",
                        "push.followTags=false",
                        "push",
                        "--no-force",
                        "--recurse-submodules=no",
                        name,
                        &format!("{}:{src}", v.head),
                    ],
                )?;
                return Ok(format!("已推送至 {slug}:{}", v.branch));
            }
            if src == dst {
                return Err("请从独立功能分支创建 PR".into());
            }
            run(
                c,
                "gh",
                &["auth", "status", "--hostname", "github.com"],
                false,
            )
            .map_err(|_| "需要已安装且登录 github.com 的 gh；未创建 PR")?;
            let tip = git(c, &["ls-remote", "--exit-code", "--heads", name, &src])?;
            if tip.split_whitespace().next() != Some(&v.head) {
                return Err("请先推送当前提交；未创建 PR".into());
            }
            let title = message.trim();
            if title.is_empty() || title.len() > 256 {
                return Err("请输入 PR 标题（最多 256 字节）".into());
            }
            run(
                c,
                "gh",
                &[
                    "pr",
                    "create",
                    "--repo",
                    &format!("github.com/{slug}"),
                    "--base",
                    &v.base,
                    "--head",
                    &v.branch,
                    "--title",
                    title,
                    "--body",
                    "",
                ],
                false,
            )
        }
        "merge" | "cleanup" => {
            if src == dst
                || c.canonicalize().map_err(|e| e.to_string())?
                    == b.canonicalize().map_err(|e| e.to_string())?
            {
                return Err("需要独立的功能工作树".into());
            }
            clean(b, false)?;
            if action == "merge" {
                idle(b)?;
                clean(c, false)?;
                git(b, &["merge", "--ff-only", "--no-overwrite-ignore", &v.head])?;
                return Ok(format!("已快进合并 {} → {}", v.branch, v.base));
            }
            remove_linked(c, b, &v.branch, &v.head, &v.base, &v.base_head)?;
            Ok(format!("已移除工作树；保留分支 {}", v.branch))
        }
        _ => Err("未知 Git 操作".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        cell::RefCell,
        fs,
        path::PathBuf,
        time::{SystemTime, UNIX_EPOCH},
    };
    struct Fake {
        auth: bool,
        push: bool,
        calls: Vec<Vec<String>>,
        tip: String,
        status: Option<R<String>>,
    }
    thread_local! {static REMOTE:RefCell<Option<Fake>>= const { RefCell::new(None) };}
    pub(super) fn intercept(program: &str, args: &[&str]) -> Option<R<String>> {
        if program != "gh" && !args.contains(&"push") && !args.contains(&"ls-remote") {
            return None;
        }
        Some(REMOTE.with(|m| {
            let mut s = m.borrow_mut();
            let f = s.as_mut().ok_or("fixture rejects any network command")?;
            f.calls.push(args.iter().map(|a| a.to_string()).collect());
            if program == "gh" && args.first() == Some(&"api") {
                assert_eq!(&args[..4], &["api", "graphql", "--hostname", "github.com"]);
                assert!(args[5].starts_with("query=query AstrismReview("));
                assert_eq!(
                    &args[6..],
                    &[
                        "-f",
                        "owner=example",
                        "-f",
                        "name=project",
                        "-f",
                        "head=topic",
                        "-f",
                        "base=main"
                    ]
                );
                return f.status.take().expect("unexpected lookup or retry");
            }
            if args.contains(&"push") {
                if !f.push {
                    return Err("fake push rejected".into());
                }
                assert!(args.contains(&"--no-force"));
                let (oid, dest) = args.last().unwrap().split_once(':').unwrap();
                assert_eq!(dest, "refs/heads/topic");
                f.tip = oid.into();
                return Ok(String::new());
            }
            if args.contains(&"ls-remote") {
                return Ok(format!("{}\t{}\n", f.tip, args.last().unwrap()));
            }
            if args.first() == Some(&"auth") {
                return if f.auth {
                    Ok(String::new())
                } else {
                    Err("fake logged out".into())
                };
            }
            assert_eq!(
                &args[..8],
                &[
                    "pr",
                    "create",
                    "--repo",
                    "github.com/example/project",
                    "--base",
                    "main",
                    "--head",
                    "topic"
                ]
            );
            Ok("https://github.com/example/project/pull/42".into())
        }))
    }
    struct Fixture {
        dir: PathBuf,
        root: PathBuf,
        tree: PathBuf,
    }
    impl Fixture {
        fn new() -> Self {
            let id = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let dir = std::env::temp_dir()
                .join(format!("astrism-git-review-{}-{id}", std::process::id()));
            let root = dir.join("main tree");
            let tree = dir.join("topic tree");
            fs::create_dir_all(&root).unwrap();
            git(&root, &["init", "-b", "main"]).unwrap();
            git(&root, &["config", "user.name", "Fixture"]).unwrap();
            git(&root, &["config", "user.email", "fixture@example.invalid"]).unwrap();
            git(&root, &["config", "commit.gpgSign", "false"]).unwrap();
            fs::write(root.join("kept"), "one\ntwo\n").unwrap();
            fs::write(root.join(".gitignore"), "ignored\n").unwrap();
            git(&root, &["add", "."]).unwrap();
            git(&root, &["commit", "-m", "seed"]).unwrap();
            git(
                &root,
                &[
                    "worktree",
                    "add",
                    "-b",
                    "topic",
                    "--",
                    tree.to_str().unwrap(),
                ],
            )
            .unwrap();
            Self { dir, root, tree }
        }
        fn state(&self) -> State {
            state(&self.tree, &self.root).unwrap()
        }
        fn act(&self, a: &str, msg: &str) -> R<String> {
            apply(
                &self.tree,
                &self.root,
                &self.state().version,
                a,
                "",
                "",
                msg,
            )
        }
        fn stage(&self, name: &str) -> R<String> {
            let v = self.state().version;
            let p = diff(&self.tree, &v, "working", name)?;
            apply(&self.tree, &self.root, &v, "stage", name, &p.id, "")
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.dir);
            REMOTE.with(|f| *f.borrow_mut() = None);
        }
    }
    #[test]
    fn review_stage_ff_cleanup_guards() {
        let f = Fixture::new();
        let name = "新 file.txt";
        fs::write(f.tree.join(name), "a\nb\n").unwrap();
        let v = f.state().version;
        let patch = diff(&f.tree, &v, "working", name).unwrap();
        assert!(patch.text.contains("+a"));
        fs::write(f.tree.join(name), "a\nnew\n").unwrap();
        assert!(apply(&f.tree, &f.root, &v, "stage", name, &patch.id, "").is_err());
        assert!(f.stage("../kept").is_err());
        f.stage(name).unwrap();
        assert_eq!(f.state().staged, [name]);
        assert!(f.act("commit", "").is_err());
        f.act("commit", "feature").unwrap();
        assert_eq!(f.state().committed, [name]);
        assert!(diff(&f.tree, &f.state().version, "committed", name)
            .unwrap()
            .text
            .contains("+new"));
        assert!(f.act("cleanup", "").is_err());
        fs::write(f.root.join("draft"), "keep").unwrap();
        assert!(f.act("merge", "").is_err());
        fs::remove_file(f.root.join("draft")).unwrap();
        f.act("merge", "").unwrap();
        assert_eq!(head(&f.root).unwrap(), head(&f.tree).unwrap());
        fs::write(f.tree.join("ignored"), "keep").unwrap();
        assert!(f.act("cleanup", "").is_err());
        fs::remove_file(f.tree.join("ignored")).unwrap();
        f.act("cleanup", "").unwrap();
        assert!(!f.tree.exists());
        git(&f.root, &["show-ref", "--verify", "refs/heads/topic"]).unwrap();
    }
    #[test]
    fn divergent_branches_cannot_be_merged_or_removed() {
        let f = Fixture::new();
        git(&f.tree, &["commit", "--allow-empty", "-m", "topic"]).unwrap();
        git(&f.root, &["commit", "--allow-empty", "-m", "base"]).unwrap();
        let original = head(&f.root).unwrap();
        assert!(f.act("merge", "").is_err());
        assert!(f.act("cleanup", "").is_err());
        assert_eq!(original, head(&f.root).unwrap());
        assert!(f.tree.exists());
    }
    #[test]
    fn batch_stages_exact_visible_paths_and_preserves_ignored_files() {
        let f = Fixture::new();
        let c = &f.tree;
        fs::write(c.join("ignored"), "local").unwrap();
        fs::write(c.join("新 [file].txt"), "one").unwrap();
        fs::remove_file(c.join("kept")).unwrap();
        let state = f.state();
        fs::write(c.join("late"), "two").unwrap();
        assert!(update_index(c, &state.version, "stage_all", "", "", &state.working).is_err());
        assert!(index_state(c).unwrap().staged.is_empty());
        let now = f.state();
        let next = update_index(c, &now.version, "stage_all", "", "", &now.working).unwrap();
        assert_eq!(next.staged, now.working);
        assert_eq!(next.staged.len(), 3);
        assert!(next.working.is_empty());
        assert!(verify_index(c, &now.version).is_err());
    }
    #[test]
    fn primary_branch_and_unstage_keep_local_edits() {
        let f = Fixture::new();
        let c = &f.root;
        git(
            c,
            &[
                "remote",
                "add",
                "astrism",
                "https://github.com/example/project.git",
            ],
        )
        .unwrap();
        git(c, &["update-ref", "refs/remotes/astrism/main", "HEAD"]).unwrap();
        git(
            c,
            &[
                "symbolic-ref",
                "refs/remotes/astrism/HEAD",
                "refs/remotes/astrism/main",
            ],
        )
        .unwrap();
        fs::write(c.join("kept"), "draft").unwrap();
        apply(c, c, &version(c, c).unwrap(), "branch", "", "", "new-topic").unwrap();
        let v = version(c, c).unwrap();
        assert_eq!((&*v.branch, &*v.base), ("new-topic", "main"));
        let patch = diff(c, &v, "working", "kept").unwrap();
        apply(c, c, &v, "stage", "kept", &patch.id, "").unwrap();
        assert!(state(c, c).unwrap().working.is_empty());
        fs::write(c.join("kept"), "later").unwrap();
        let v = version(c, c).unwrap();
        assert!(diff(c, &v, "working", "kept")
            .unwrap()
            .text
            .contains("-draft"));
        apply(c, c, &v, "unstage", "kept", "", "").unwrap();
        assert!(state(c, c).unwrap().staged.is_empty());
        assert_eq!(fs::read_to_string(c.join("kept")).unwrap(), "later");
    }
    #[test]
    fn sole_named_remote_and_ambiguous_targets() {
        let f = Fixture::new();
        let url = "https://github.com/example/project.git";
        git(&f.root, &["remote", "add", "astrism", url]).unwrap();
        assert_eq!(
            remote(&f.tree),
            Some(("astrism".into(), "example/project".into()))
        );
        git(&f.root, &["remote", "add", "other", url]).unwrap();
        assert!(remote(&f.tree).is_none());
        git(&f.root, &["remote", "add", "origin", url]).unwrap();
        assert_eq!(remote(&f.tree).unwrap().0, "origin");
    }
    #[test]
    fn staged_only_and_remote_pipeline() {
        let f = Fixture::new();
        git(
            &f.root,
            &[
                "remote",
                "add",
                "origin",
                "https://github.com/example/project.git",
            ],
        )
        .unwrap();
        fs::write(f.tree.join("kept"), "one\nnew\n").unwrap();
        f.stage("kept").unwrap();
        fs::write(f.tree.join("unrelated"), "keep").unwrap();
        REMOTE.with(|m| {
            *m.borrow_mut() = Some(Fake {
                auth: false,
                push: true,
                tip: "seed".into(),
                status: None,
                calls: vec![],
            })
        });
        let old = head(&f.tree).unwrap();
        assert!(f.act("publish", "topic").is_err());
        assert_eq!(head(&f.tree).unwrap(), old);
        REMOTE.with(|m| m.borrow_mut().as_mut().unwrap().auth = true);
        f.act("push", "").unwrap();
        assert_eq!(
            REMOTE.with(|m| m.borrow().as_ref().unwrap().tip.clone()),
            old
        );
        assert_eq!(f.state().working, ["unrelated"]);
        assert_eq!(f.state().staged, ["kept"]);
        f.act("commit", "only staged").unwrap();
        assert!(
            !names(&f.tree, &["ls-tree", "-r", "--name-only", "-z", "HEAD"])
                .unwrap()
                .contains(&"unrelated".into())
        );
        f.stage("unrelated").unwrap();
        REMOTE.with(|m| m.borrow_mut().as_mut().unwrap().push = false);
        let e = f.act("publish", "part").unwrap_err();
        assert!(e.contains("已提交"));
        assert!(f.state().staged.is_empty());
        REMOTE.with(|m| {
            assert!(!m
                .borrow()
                .as_ref()
                .unwrap()
                .calls
                .iter()
                .any(|a| a.first().map(String::as_str) == Some("pr")))
        });
        fs::write(f.tree.join("kept"), "final\n").unwrap();
        f.stage("kept").unwrap();
        REMOTE.with(|m| m.borrow_mut().as_mut().unwrap().push = true);
        assert!(f.act("publish", "last").unwrap().ends_with("/pull/42"));
        git(
            &f.root,
            &[
                "config",
                "remote.origin.pushurl",
                "https://github.com/example/other.git",
            ],
        )
        .unwrap();
        assert!(f.act("push", "").is_err());
    }

    #[test]
    fn status_scopes_pr_and_checks_to_real_remote_branch_and_commit() {
        use serde_json::json;
        let f = Fixture::new();
        git(
            &f.root,
            &[
                "remote",
                "add",
                "origin",
                "https://github.com/example/project.git",
            ],
        )
        .unwrap();
        let v = f.state().version;
        let seed = |status| {
            REMOTE.with(|m| {
                *m.borrow_mut() = Some(Fake {
                    auth: false,
                    push: false,
                    calls: vec![],
                    tip: String::new(),
                    status: Some(status),
                })
            })
        };
        let query = |nodes: serde_json::Value| {
            seed(Ok(
                json!({"data":{"repository":{"nameWithOwner":"Example/project",
                "pullRequests":{"pageInfo":{"hasNextPage":false},"nodes":nodes}}}})
                .to_string(),
            ));
            let result = pr_status(&f.tree, &f.root, &v);
            REMOTE.with(|m| assert_eq!(m.borrow().as_ref().unwrap().calls.len(), 1));
            result
        };
        let mut pr = json!({"number":42,"state":"OPEN","isDraft":true,"reviewDecision":"CHANGES_REQUESTED",
            "mergeStateStatus":"BLOCKED","headRefName":"topic","baseRefName":"main","headRefOid":v.head,
            "headRepository":{"nameWithOwner":"example/project"},
            "commits":{"nodes":[{"commit":{"oid":v.head,"statusCheckRollup":{
                "state":"FAILURE","contexts":{"totalCount":4,"nodes":[
                    {"name":"Windows","status":"COMPLETED","conclusion":"FAILURE"},
                    {"name":"Linux","status":"IN_PROGRESS","conclusion":null},
                    {"context":"lint","state":"SUCCESS"}]}}}}]}});
        let mut fork = pr.clone();
        fork["headRepository"]["nameWithOwner"] = json!("other/project");
        assert!(query(json!([fork])).unwrap()["pr"].is_null());
        let actual = query(json!([fork, pr])).unwrap();
        let p = &actual["pr"];
        assert_eq!(p["number"], 42);
        assert_eq!(p["current"], true);
        assert_eq!(p["ci"], "FAILURE");
        assert_eq!(p["total"], 4);
        assert_eq!(p["checks"][0]["state"], "FAILURE");
        assert_eq!(p["checks"][1]["state"], "IN_PROGRESS");
        assert_eq!(p["checks"][2]["name"], "lint");
        pr["commits"]["nodes"][0]["commit"]["statusCheckRollup"] = serde_json::Value::Null;
        pr["state"] = json!("MERGED");
        let merged = query(json!([pr])).unwrap();
        assert_eq!(merged["pr"]["state"], "MERGED");
        assert!(merged["pr"]["ci"].is_null());
        pr["state"] = json!("OPEN");
        pr["headRefOid"] = json!("b".repeat(40));
        assert!(query(json!([pr])).is_err());
        pr["commits"]["nodes"][0]["commit"]["oid"] = pr["headRefOid"].clone();
        assert_eq!(query(json!([pr])).unwrap()["pr"]["current"], false);
        seed(Err("offline".into()));
        assert!(pr_status(&f.tree, &f.root, &v)
            .unwrap_err()
            .contains("offline"));
        git(
            &f.root,
            &[
                "remote",
                "set-url",
                "origin",
                "https://github.com/example/other.git",
            ],
        )
        .unwrap();
        assert!(pr_status(&f.tree, &f.root, &v).is_err());
        REMOTE.with(|m| assert_eq!(m.borrow().as_ref().unwrap().calls.len(), 1));
        assert_eq!(head(&f.tree).unwrap(), v.head);
        assert!(git(&f.tree, &["status", "--porcelain"]).unwrap().is_empty());
    }
}
