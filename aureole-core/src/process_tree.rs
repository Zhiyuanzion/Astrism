use tokio::process::Child;
/// Process isolation mirrors Herdr's one-shot semantics: a Windows Job
/// (kill-on-close), or a new Unix process group. No shell prompt interpolation.
#[cfg(windows)]
pub struct Tree {
    _handle: std::os::windows::io::OwnedHandle,
}
#[cfg(windows)]
impl Tree {
    pub fn attach(child: &Child) -> Result<Self, String> {
        Self::attach_handle(child.raw_handle().ok_or("Agent 进程已退出")?)
    }

    pub fn attach_handle(handle: std::os::windows::io::RawHandle) -> Result<Self, String> {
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
pub struct Tree(i32);
#[cfg(unix)]
impl Tree {
    pub fn attach(child: &Child) -> Result<Self, String> {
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

pub const IDLE_LIMIT: std::time::Duration = std::time::Duration::from_secs(20 * 60);
