use std::collections::{HashMap, HashSet};
use std::mem::size_of;

use windows_sys::Win32::Foundation::{CloseHandle, BOOL, HWND, INVALID_HANDLE_VALUE, LPARAM};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible,
};

use crate::core::coordinator::{ProcessScanner, RunningProcessInfo};
use crate::core::matcher;
use crate::platform::win_util::from_wide;

const EXCLUDED_PICKER_PROCESSES: &[&str] = &[
    "idle",
    "system",
    "registry",
    "smss",
    "csrss",
    "wininit",
    "services",
    "lsass",
    "svchost",
    "memory compression",
    "dwm",
    "conhost",
    "fontdrvhost",
    "sihost",
    "ctfmon",
    "awakedog",
];

#[derive(Debug, Default, Clone, Copy)]
pub struct WindowsProcessScanner;

impl ProcessScanner for WindowsProcessScanner {
    fn get_running_process_names(&self) -> Vec<String> {
        let entries = enumerate_processes();
        let mut seen = HashSet::new();
        let mut names = Vec::new();
        for (_pid, exe) in entries {
            let key = matcher::normalize_key(&exe);
            if !key.is_empty() && seen.insert(key) {
                names.push(exe);
            }
        }
        names
    }

    fn get_running_processes(&self) -> Vec<RunningProcessInfo> {
        let entries = enumerate_processes();
        let titles_by_pid = collect_visible_window_titles();

        let mut by_key: HashMap<String, RunningProcessInfo> = HashMap::new();

        for (pid, exe_name) in entries {
            let key = matcher::normalize_key(&exe_name);
            if key.is_empty()
                || EXCLUDED_PICKER_PROCESSES
                    .iter()
                    .any(|ex| ex.eq_ignore_ascii_case(&key))
            {
                continue;
            }

            let title = titles_by_pid.get(&pid).cloned();
            let display = matcher::format_display_name(&exe_name);

            match by_key.get_mut(&key) {
                Some(existing) => {
                    if existing.window_title.is_none() && title.is_some() {
                        existing.window_title = title;
                    }
                }
                None => {
                    by_key.insert(
                        key,
                        RunningProcessInfo {
                            process_name: exe_name,
                            display_name: display,
                            window_title: title,
                        },
                    );
                }
            }
        }

        let mut list: Vec<RunningProcessInfo> = by_key.into_values().collect();
        list.sort_by(|a, b| {
            b.window_title
                .is_some()
                .cmp(&a.window_title.is_some())
                .then_with(|| {
                    a.display_name
                        .to_ascii_lowercase()
                        .cmp(&b.display_name.to_ascii_lowercase())
                })
        });
        list
    }
}

fn enumerate_processes() -> Vec<(u32, String)> {
    let mut results = Vec::new();
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE || snapshot.is_null() {
            return results;
        }

        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;

        if Process32FirstW(snapshot, &mut entry) != 0 {
            loop {
                let exe = from_wide(&entry.szExeFile);
                if !exe.is_empty() {
                    results.push((entry.th32ProcessID, exe));
                }
                if Process32NextW(snapshot, &mut entry) == 0 {
                    break;
                }
            }
        }

        CloseHandle(snapshot);
    }
    results
}

fn collect_visible_window_titles() -> HashMap<u32, String> {
    let mut map: HashMap<u32, String> = HashMap::new();
    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        if IsWindowVisible(hwnd) == 0 {
            return 1;
        }

        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return 1;
        }

        let mut buf = vec![0u16; (len as usize) + 1];
        let written = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        if written <= 0 {
            return 1;
        }

        let title = String::from_utf16_lossy(&buf[..written as usize])
            .trim()
            .to_string();
        if title.is_empty() {
            return 1;
        }

        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid != 0 {
            let map_ptr = lparam as *mut HashMap<u32, String>;
            if let Some(map_ref) = map_ptr.as_mut() {
                map_ref.entry(pid).or_insert(title);
            }
        }

        1
    }

    unsafe {
        EnumWindows(Some(enum_proc), (&mut map as *mut HashMap<u32, String>) as LPARAM);
    }
    map
}
