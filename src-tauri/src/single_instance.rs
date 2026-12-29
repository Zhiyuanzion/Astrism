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
    open_or_signal(w!("Local\\local.astrism.activate"))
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
