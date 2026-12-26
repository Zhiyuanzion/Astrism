//! Git review actions. Caller resolves both paths from Git's worktree registry.
//! Inputs are argv, never shell commands. No implicit add, push, PR or cleanup.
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
fn remote(c: &Path) -> Option<String> {
    let first = git(c, &["remote", "get-url", "--all", "origin"]).ok()?;
    let push = git(c, &["remote", "get-url", "--push", "--all", "origin"]).ok()?;
    let slug = gh_slug(first.trim())?;
    if first.lines().count() != 1
        || push.lines().count() != 1
        || gh_slug(push.trim())?.to_lowercase() != slug.to_lowercase()
    {
        return None;
    }
    // A mirror configuration can turn an ordinary push into a multi-ref push.
    if git(c, &["config", "--bool", "--get", "remote.origin.mirror"])
        .unwrap_or_default()
        .trim()
        == "true"
    {
        return None;
    }
    Some(slug)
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
fn version(c: &Path, b: &Path) -> R<Version> {
    Ok(Version {
        source_path: c.to_str().ok_or("无效工作树路径")?.into(),
        base_path: b.to_str().ok_or("无效主工作树路径")?.into(),
        branch: branch(c)?,
        head: head(c)?,
        base: branch(b)?,
        base_head: head(b)?,
        staged_id: token(&git(
            c,
            &[
                "diff",
                "--cached",
                "--raw",
                "--no-renames",
                "--abbrev=64",
                "-z",
                "HEAD",
                "--",
            ],
        )?),
        remote: remote(c),
    })
}
pub fn matches(c: &Path, b: &Path, expected: &Version) -> R<bool> {
    Ok(version(c, b)? == *expected)
}
fn fork(c: &Path, v: &Version) -> R<String> {
    Ok(git(c, &["merge-base", &v.head, &v.base_head])?
        .trim()
        .into())
}
fn files(c: &Path, v: &Version, scope: &str) -> R<Vec<String>> {
    let mut rows = match scope {
        "working" => {
            let mut r = names(
                c,
                &["diff", "--name-only", "--no-renames", "-z", &v.head, "--"],
            )?;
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
    let v = version(c, b)?;
    Ok(State {
        working: files(c, &v, "working")?,
        staged: files(c, &v, "staged")?,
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
    let origin = fork(c, v)?;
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
        "working" => a.extend([v.head.as_str(), "--", file]),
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
fn idle(c: &Path) -> R<()> {
    for mark in [
        "MERGE_HEAD",
        "CHERRY_PICK_HEAD",
        "REVERT_HEAD",
        "BISECT_LOG",
        "rebase-merge",
        "rebase-apply",
        "sequencer",
    ] {
        let p = git(c, &["rev-parse", "--git-path", mark])?;
        if c.join(p.trim_end()).exists() {
            return Err("Git 操作尚未结束，请先处理冲突、合并或变基".into());
        }
    }
    Ok(())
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
    let v = version(c, b)?;
    if &v != expected {
        return Err("分支、暂存区或远端已变化；请刷新再确认".into());
    }
    idle(c)?;
    let src = format!("refs/heads/{}", v.branch);
    let dst = format!("refs/heads/{}", v.base);
    match action {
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
            if patch.id != patch_id {
                return Err("文件在预览后已变化".into());
            }
            git(c, &["add", "--", file])?;
            Ok("已暂存所选文件".into())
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
            let slug = v.remote.as_deref().ok_or("需要已配置 GitHub origin")?;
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
            git(c, &["ls-remote", "--exit-code", "--heads", "origin", &dst])
                .map_err(|_| "无法验证远端目标分支；未执行任何步骤")?;
            git(c, &["diff", "--quiet", "--ignore-submodules=none", "--"])
                .map_err(|_| "还有未暂存改动，请先审阅并暂存")?;
            if !names(c, &["ls-files", "--others", "--exclude-standard", "-z"])?.is_empty() {
                return Err("还有未暂存文件；未提交或推送".into());
            }
            apply(c, b, &v, "commit", "", "", message)?;
            let next = version(c, b)?;
            if next.branch != v.branch
                || next.base != v.base
                || next.base_head != v.base_head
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
            let slug = v
                .remote
                .as_ref()
                .ok_or("需要唯一、方向一致的 GitHub origin，且不能为镜像")?;
            clean(c, false)?;
            if action == "push" {
                git(
                    c,
                    &[
                        "-c",
                        "push.followTags=false",
                        "push",
                        "--no-force",
                        "--recurse-submodules=no",
                        "origin",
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
            let tip = git(c, &["ls-remote", "--exit-code", "--heads", "origin", &src])?;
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
            idle(b)?;
            clean(c, action == "cleanup")?;
            clean(b, false)?;
            if action == "merge" {
                git(b, &["merge", "--ff-only", "--no-overwrite-ignore", &v.head])?;
                return Ok(format!("已快进合并 {} → {}", v.branch, v.base));
            }
            git(b, &["merge-base", "--is-ancestor", &v.head, &v.base_head])
                .map_err(|_| "分支尚未合并；工作树已保留")?;
            git(
                b,
                &[
                    "worktree",
                    "remove",
                    "--",
                    c.to_str().ok_or("无效工作树路径")?,
                ],
            )?;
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
                calls: vec![],
            })
        });
        let old = head(&f.tree).unwrap();
        assert!(f.act("publish", "topic").is_err());
        assert_eq!(head(&f.tree).unwrap(), old);
        REMOTE.with(|m| m.borrow_mut().as_mut().unwrap().auth = true);
        assert!(f.act("publish", "topic").is_err());
        assert_eq!(head(&f.tree).unwrap(), old);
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
}
