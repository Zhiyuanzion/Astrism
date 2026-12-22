//! A session-local auto-reset event doubles as the launch lock and wake signal.
//! A second click during startup stays signalled until the window is ready.
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use windows::{
    core::{w, Result, PCWSTR},
    Win32::{
        Foundation::{GetLastError, ERROR_ALREADY_EXISTS, HANDLE, WAIT_OBJECT_0},
        System::Threading::{CreateEventW, SetEvent, WaitForSingleObject, INFINITE},
    },
};

pub fn claim() -> Result<Option<OwnedHandle>> {
    open_or_signal(w!("Local\\local.hub.panel.activate"))
}

fn open_or_signal(name: PCWSTR) -> Result<Option<OwnedHandle>> {
    // SAFETY: name is a static, nul-terminated string. CreateEvent returns a
    // fresh handle even for an existing event. OwnedHandle closes it once.
    unsafe {
        let event = CreateEventW(None, false, false, name)?;
        let existing = GetLastError() == ERROR_ALREADY_EXISTS;
        let owner = OwnedHandle::from_raw_handle(event.0);
        if existing {
            SetEvent(event)?;
            return Ok(None);
        }
        Ok(Some(owner))
    }
}

pub fn listen(event: OwnedHandle, app: tauri::AppHandle) -> std::io::Result<()> {
    std::thread::Builder::new()
        .name("panel-activate".into())
        .spawn(move || {
            // SAFETY: this thread owns the event throughout the wait.
            while unsafe { WaitForSingleObject(HANDLE(event.as_raw_handle()), INFINITE) }
                == WAIT_OBJECT_0
            {
                let handle = app.clone();
                if app
                    .run_on_main_thread(move || super::show_main_window(&handle))
                    .is_err()
                {
                    break;
                }
            }
        })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn second_process_signals_first_and_exit_releases_lock() {
        let name = w!("Local\\local.hub.panel.test.activate");
        if std::env::var_os("PANEL_TEST_SECOND_LAUNCH").is_some() {
            assert!(open_or_signal(name).unwrap().is_none());
            return;
        }
        let first = open_or_signal(name).unwrap().unwrap();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "single_instance::tests::second_process_signals_first_and_exit_releases_lock",
            ])
            .env("PANEL_TEST_SECOND_LAUNCH", "1")
            .status()
            .unwrap();
        assert!(status.success());
        let handle = HANDLE(first.as_raw_handle());
        assert_eq!(unsafe { WaitForSingleObject(handle, 1000) }, WAIT_OBJECT_0);
        assert_ne!(unsafe { WaitForSingleObject(handle, 0) }, WAIT_OBJECT_0);
        drop(first);
        assert!(open_or_signal(name).unwrap().is_some());
    }
}
