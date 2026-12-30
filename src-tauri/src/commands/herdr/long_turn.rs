//! Owned local execution for collaboration. Herdr machine.exec has a hard 600s
//! process lifetime cap; a long collaboration uses independent local pipes.
use std::{future::Future, io, process::ExitStatus, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncReadExt},
    process::{Child, Command},
    time::Instant,
};

/// Long, silent model inference and tool calls are normal. Only a continuous
/// interval with no bytes on either pipe exhausts this watchdog, not turn age.
pub(crate) const IDLE_LIMIT: Duration = Duration::from_secs(20 * 60);
const EXIT_DRAIN: Duration = Duration::from_secs(5);
const MAX_STDOUT: usize = 64 * 1024 * 1024;
const MAX_STDERR: usize = 8 * 1024 * 1024;

#[derive(Debug)]
pub(super) struct Output {
    pub stdout: String,
    pub stderr: String,
    pub exit: i64,
}

async fn collect<O, E, W>(
    mut stdout: O,
    mut stderr: E,
    wait: W,
    idle_limit: Duration,
    mut on_exit: impl FnMut(),
) -> Result<(Vec<u8>, Vec<u8>, ExitStatus), String>
where
    O: AsyncRead + Unpin,
    E: AsyncRead + Unpin,
    W: Future<Output = io::Result<ExitStatus>>,
{
    let mut out = Vec::new();
    let mut err = Vec::new();
    let mut out_buf = [0; 8192];
    let mut err_buf = [0; 8192];
    let (mut out_closed, mut err_closed) = (false, false);
    let mut status = None;
    let mut deadline = Instant::now() + idle_limit;
    tokio::pin!(wait);
    loop {
        if let Some(status) = status {
            if out_closed && err_closed {
                return Ok((out, err, status));
            }
        }
        // A continuous stream of descendant output after the parent exited
        // must not starve its bounded drain deadline.
        if status.is_some() && Instant::now() >= deadline {
            return Err("Agent 已退出，但输出管道未关闭；本轮结果不完整，未自动重试".into());
        }
        tokio::select! {
            // The watchdog is based on observable progress, not whether the
            // task can emit an application heartbeat or the process exists.
            biased;
            result = &mut wait, if status.is_none() => {
                status = Some(result.map_err(|e| format!("等待 Agent 退出失败：{e}"))?);
                on_exit();
                deadline = Instant::now() + EXIT_DRAIN;
            }
            read = stdout.read(&mut out_buf), if !out_closed => {
                let n = read.map_err(|e| format!("读取 Agent stdout 失败：{e}"))?;
                out_closed = n == 0;
                if n > 0 {
                    if out.len() + n > MAX_STDOUT { return Err("Agent stdout 超出安全缓冲限制，未自动重试".into()); }
                    out.extend_from_slice(&out_buf[..n]);
                    if status.is_none() { deadline = Instant::now() + idle_limit; }
                }
            }
            read = stderr.read(&mut err_buf), if !err_closed => {
                let n = read.map_err(|e| format!("读取 Agent stderr 失败：{e}"))?;
                err_closed = n == 0;
                if n > 0 {
                    if err.len() + n > MAX_STDERR { return Err("Agent stderr 超出安全缓冲限制，未自动重试".into()); }
                    err.extend_from_slice(&err_buf[..n]);
                    if status.is_none() { deadline = Instant::now() + idle_limit; }
                }
            }
            _ = tokio::time::sleep_until(deadline) => {
                return Err(if status.is_some() {
                    "Agent 已退出，但输出管道未关闭；本轮结果不完整，未自动重试".into()
                } else {
                    format!("Agent 连续 {} 分钟没有可观测输出，已停止等待；已执行的操作不会撤销，未自动重试", idle_limit.as_secs() / 60)
                });
            }
        }
    }
}

/// Process isolation mirrors Herdr's one-shot semantics: a Windows Job
/// (kill-on-close), or a new Unix process group. No shell prompt interpolation.
#[cfg(windows)]
pub(crate) struct Tree {
    _handle: std::os::windows::io::OwnedHandle,
}
#[cfg(windows)]
impl Tree {
    pub(crate) fn attach(child: &Child) -> Result<Self, String> {
        Self::attach_handle(child.raw_handle().ok_or("Agent 进程已退出")?)
    }

    pub(crate) fn attach_handle(handle: std::os::windows::io::RawHandle) -> Result<Self, String> {
        use std::os::windows::io::FromRawHandle;
        use windows::Win32::{Foundation::HANDLE, System::JobObjects::*};
        unsafe {
            let raw = CreateJobObjectW(None, windows::core::PCWSTR::null())
                .map_err(|e| format!("创建 Agent 进程组失败：{e}"))?;
            let owned = std::os::windows::io::OwnedHandle::from_raw_handle(raw.0);
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(
                raw,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const _,
                std::mem::size_of_val(&info) as u32,
            )
            .map_err(|e| format!("配置 Agent 进程组失败：{e}"))?;
            AssignProcessToJobObject(raw, HANDLE(handle))
                .map_err(|e| format!("关联 Agent 进程组失败：{e}"))?;
            Ok(Self { _handle: owned })
        }
    }
}
#[cfg(unix)]
pub(crate) struct Tree(i32);
#[cfg(unix)]
impl Tree {
    pub(crate) fn attach(child: &Child) -> Result<Self, String> {
        Ok(Self(child.id().ok_or("Agent 进程已退出")? as i32))
    }
}
#[cfg(unix)]
impl Drop for Tree {
    fn drop(&mut self) {
        // The owned subprocess is the leader of a freshly created group.
        unsafe {
            libc::kill(-self.0, libc::SIGKILL);
        }
    }
}

pub(super) async fn run(mut cmd: Command) -> Result<Output, String> {
    cmd.stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    #[cfg(unix)]
    cmd.process_group(0);
    let mut child = cmd.spawn().map_err(|e| format!("启动 Agent 失败：{e}"))?;
    // Never run a second process when the first might have received a prompt.
    let mut tree = Some(Tree::attach(&child)?);
    let stdout = child.stdout.take().ok_or("缺少 Agent stdout")?;
    let stderr = child.stderr.take().ok_or("缺少 Agent stderr")?;
    let (out, err, status) = collect(stdout, stderr, child.wait(), IDLE_LIMIT, || {
        drop(tree.take());
    })
    .await?;
    Ok(Output {
        stdout: String::from_utf8_lossy(&out).into_owned(),
        stderr: String::from_utf8_lossy(&err).into_owned(),
        exit: status.code().map(i64::from).unwrap_or(-1),
    })
}
