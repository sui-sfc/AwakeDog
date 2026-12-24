#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

mod core;
mod platform;

#[cfg(windows)]
fn main() {
    use std::ptr::null;

    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS};
    use windows_sys::Win32::System::Threading::{
        CreateEventW, CreateMutexW, OpenEventW, SetEvent, EVENT_MODIFY_STATE,
    };

    use crate::platform::mcp_ipc;
    use crate::platform::tray::run_tray_app;
    use crate::platform::win_util::to_wide;

    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|arg| arg.eq_ignore_ascii_case("--mcp")) {
        mcp_ipc::run_mcp_stdio_server();
        return;
    }

    let mutex_name = to_wide(r"Local\AwakeDog_SingleInstance_Mutex");
    let event_name = to_wide(r"Local\AwakeDog_ShowWindow_Event");

    unsafe {
        let mutex = CreateMutexW(null(), 1, mutex_name.as_ptr());
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let existing = OpenEventW(EVENT_MODIFY_STATE, 0, event_name.as_ptr());
            if !existing.is_null() {
                SetEvent(existing);
                CloseHandle(existing);
            }
            if !mutex.is_null() {
                CloseHandle(mutex);
            }
            return;
        }

        let show_event = CreateEventW(null(), 0, 0, event_name.as_ptr());
        let start_minimized = std::env::args()
            .skip(1)
            .any(|arg| arg.eq_ignore_ascii_case("--minimized") || arg.eq_ignore_ascii_case("-m"));

        run_tray_app(start_minimized, show_event);

        if !show_event.is_null() {
            CloseHandle(show_event);
        }
        if !mutex.is_null() {
            CloseHandle(mutex);
        }
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("AwakeDog is a native Windows application. Run `cargo test` to execute core unit tests on this platform.");
}
