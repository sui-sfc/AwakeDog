use std::collections::HashSet;
use std::ptr::{null, null_mut};
use std::sync::Once;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{DeleteObject, HFONT, COLOR_BTNFACE};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, GetWindowLongPtrW,
    GetWindowRect, LoadCursorW, PostMessageW, RegisterClassW, SendMessageW,
    SetForegroundWindow, SetWindowLongPtrW, ShowWindow, TranslateMessage, BS_DEFPUSHBUTTON,
    BS_PUSHBUTTON, CS_HREDRAW, CS_VREDRAW, EN_CHANGE, ES_AUTOHSCROLL, GWLP_USERDATA, IDC_ARROW,
    LBS_EXTENDEDSEL, LBS_MULTIPLESEL, LBS_NOINTEGRALHEIGHT, LB_ADDSTRING, LB_GETSELCOUNT,
    LB_GETSELITEMS, LB_RESETCONTENT, MSG, SW_SHOW, WM_CLOSE, WM_COMMAND, WM_CREATE, WM_DESTROY,
    WM_KEYDOWN, WM_SETFONT, WNDCLASSW, WS_BORDER, WS_CAPTION, WS_CHILD, WS_EX_DLGMODALFRAME,
    WS_POPUP, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE, WS_VSCROLL,
};

use crate::core::coordinator::{ProcessScanner, RunningProcessInfo};
use crate::core::matcher;
use crate::platform::process::WindowsProcessScanner;
use crate::platform::win_util::{create_ui_font, get_window_text, scale_dpi, to_wide, window_dpi};

const PICKER_CLASS: &str = "AwakeDog_ProcessPicker";
const ID_SEARCH_EDIT: i32 = 201;
const ID_REFRESH_BTN: i32 = 202;
const ID_LISTBOX: i32 = 203;
const ID_OK_BTN: i32 = 204;
const ID_CANCEL_BTN: i32 = 205;
const VK_ESCAPE: usize = 0x1B;

static REGISTER_CLASS: Once = Once::new();

struct PickerState {
    already_configured: HashSet<String>,
    all_processes: Vec<RunningProcessInfo>,
    visible_processes: Vec<String>,
    selected: Vec<String>,
    accepted: bool,
    closed: bool,
    search_hwnd: HWND,
    list_hwnd: HWND,
    font: HFONT,
}

pub fn show_process_picker(owner: HWND, already_configured: &[String]) -> Vec<String> {
    let hinstance = unsafe { GetModuleHandleW(null()) };
    let class_name = to_wide(PICKER_CLASS);

    REGISTER_CLASS.call_once(|| unsafe {
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(picker_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: null_mut(),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: (COLOR_BTNFACE + 1) as _,
            lpszMenuName: null(),
            lpszClassName: class_name.as_ptr(),
        };
        RegisterClassW(&wc);
    });

    let configured_keys: HashSet<String> = already_configured
        .iter()
        .map(|s| matcher::normalize_key(s))
        .filter(|k| !k.is_empty())
        .collect();

    let mut state = Box::new(PickerState {
        already_configured: configured_keys,
        all_processes: WindowsProcessScanner.get_running_processes(),
        visible_processes: Vec::new(),
        selected: Vec::new(),
        accepted: false,
        closed: false,
        search_hwnd: null_mut(),
        list_hwnd: null_mut(),
        font: null_mut(),
    });

    let dpi = window_dpi(owner);
    let width = scale_dpi(580, dpi);
    let height = scale_dpi(460, dpi);

    let (x, y) = unsafe {
        let mut rect = RECT {
            left: 100,
            top: 100,
            right: 700,
            bottom: 600,
        };
        if !owner.is_null() && GetWindowRect(owner, &mut rect) != 0 {
            let ox = rect.left + ((rect.right - rect.left) - width) / 2;
            let oy = rect.top + ((rect.bottom - rect.top) - height) / 2;
            (ox.max(20), oy.max(20))
        } else {
            (180, 140)
        }
    };

    let title = to_wide("実行中のアプリから選択");
    let state_ptr: *mut PickerState = &mut *state;

    unsafe {
        if !owner.is_null() {
            EnableWindow(owner, 0);
        }

        let hwnd = CreateWindowExW(
            WS_EX_DLGMODALFRAME,
            class_name.as_ptr(),
            title.as_ptr(),
            WS_POPUP | WS_CAPTION | WS_SYSMENU | WS_VISIBLE,
            x,
            y,
            width,
            height,
            owner,
            null_mut(),
            hinstance,
            state_ptr as *const _,
        );

        if !hwnd.is_null() {
            ShowWindow(hwnd, SW_SHOW);
            SetForegroundWindow(hwnd);
            SetFocus(state.search_hwnd);

            let mut msg: MSG = std::mem::zeroed();
            while !state.closed && GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                if msg.message == WM_KEYDOWN && msg.wParam == VK_ESCAPE {
                    PostMessageW(hwnd, WM_CLOSE, 0, 0);
                    continue;
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }

        if !owner.is_null() {
            EnableWindow(owner, 1);
            SetForegroundWindow(owner);
        }
    }

    if state.accepted {
        state.selected
    } else {
        Vec::new()
    }
}

unsafe extern "system" fn picker_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CREATE => {
            let cs = &*(lparam as *const windows_sys::Win32::UI::WindowsAndMessaging::CREATESTRUCTW);
            let state_ptr = cs.lpCreateParams as *mut PickerState;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr as isize);

            if let Some(state) = state_ptr.as_mut() {
                build_controls(hwnd, state);
                populate_listbox(state, "");
            }
            0
        }
        WM_COMMAND => {
            let id = (wparam & 0xFFFF) as i32;
            let code = ((wparam >> 16) & 0xFFFF) as u32;
            let state_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut PickerState;

            if let Some(state) = state_ptr.as_mut() {
                if id == ID_SEARCH_EDIT && code == EN_CHANGE {
                    let filter = get_window_text(state.search_hwnd);
                    populate_listbox(state, &filter);
                } else if id == ID_REFRESH_BTN {
                    state.all_processes = WindowsProcessScanner.get_running_processes();
                    let filter = get_window_text(state.search_hwnd);
                    populate_listbox(state, &filter);
                } else if id == ID_OK_BTN {
                    state.selected = collect_selected(state);
                    state.accepted = true;
                    DestroyWindow(hwnd);
                } else if id == ID_CANCEL_BTN {
                    state.accepted = false;
                    DestroyWindow(hwnd);
                }
            }
            0
        }
        WM_CLOSE => {
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            let state_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut PickerState;
            if let Some(state) = state_ptr.as_mut() {
                if !state.font.is_null() {
                    DeleteObject(state.font as _);
                    state.font = null_mut();
                }
                state.closed = true;
            }
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe fn build_controls(hwnd: HWND, state: &mut PickerState) {
    let hinstance = GetModuleHandleW(null());
    let dpi = window_dpi(hwnd);
    let s = |v: i32| scale_dpi(v, dpi);
    let font = create_ui_font(dpi, 9, false);
    state.font = font;

    let set_font = |ctrl: HWND| {
        SendMessageW(ctrl, WM_SETFONT, font as WPARAM, 1);
    };

    let hint_cls = to_wide("STATIC");
    let hint_txt = to_wide("追加したいアプリを選択してください（Ctrl / クリックで複数選択可）。");
    let hint = CreateWindowExW(
        0,
        hint_cls.as_ptr(),
        hint_txt.as_ptr(),
        WS_CHILD | WS_VISIBLE,
        s(14),
        s(12),
        s(536),
        s(20),
        hwnd,
        null_mut(),
        hinstance,
        null(),
    );
    set_font(hint);

    let edit_cls = to_wide("EDIT");
    let empty = to_wide("");
    state.search_hwnd = CreateWindowExW(
        0,
        edit_cls.as_ptr(),
        empty.as_ptr(),
        WS_CHILD | WS_VISIBLE | WS_BORDER | WS_TABSTOP | ES_AUTOHSCROLL as u32,
        s(14),
        s(38),
        s(428),
        s(26),
        hwnd,
        ID_SEARCH_EDIT as _,
        hinstance,
        null(),
    );
    set_font(state.search_hwnd);

    let btn_cls = to_wide("BUTTON");
    let refresh_txt = to_wide("更新");
    let refresh_btn = CreateWindowExW(
        0,
        btn_cls.as_ptr(),
        refresh_txt.as_ptr(),
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_PUSHBUTTON as u32,
        s(450),
        s(38),
        s(100),
        s(26),
        hwnd,
        ID_REFRESH_BTN as _,
        hinstance,
        null(),
    );
    set_font(refresh_btn);

    let list_cls = to_wide("LISTBOX");
    state.list_hwnd = CreateWindowExW(
        0,
        list_cls.as_ptr(),
        empty.as_ptr(),
        WS_CHILD
            | WS_VISIBLE
            | WS_BORDER
            | WS_VSCROLL
            | WS_TABSTOP
            | (LBS_MULTIPLESEL | LBS_EXTENDEDSEL | LBS_NOINTEGRALHEIGHT) as u32,
        s(14),
        s(72),
        s(536),
        s(298),
        hwnd,
        ID_LISTBOX as _,
        hinstance,
        null(),
    );
    set_font(state.list_hwnd);

    let ok_txt = to_wide("選択したアプリを追加");
    let ok_btn = CreateWindowExW(
        0,
        btn_cls.as_ptr(),
        ok_txt.as_ptr(),
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_DEFPUSHBUTTON as u32,
        s(280),
        s(382),
        s(164),
        s(30),
        hwnd,
        ID_OK_BTN as _,
        hinstance,
        null(),
    );
    set_font(ok_btn);

    let cancel_txt = to_wide("キャンセル");
    let cancel_btn = CreateWindowExW(
        0,
        btn_cls.as_ptr(),
        cancel_txt.as_ptr(),
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_PUSHBUTTON as u32,
        s(452),
        s(382),
        s(98),
        s(30),
        hwnd,
        ID_CANCEL_BTN as _,
        hinstance,
        null(),
    );
    set_font(cancel_btn);
}

unsafe fn populate_listbox(state: &mut PickerState, filter: &str) {
    SendMessageW(state.list_hwnd, LB_RESETCONTENT, 0, 0);
    state.visible_processes.clear();

    let filter_lower = filter.trim().to_ascii_lowercase();

    for proc in &state.all_processes {
        if !filter_lower.is_empty() {
            let name_match = proc
                .display_name
                .to_ascii_lowercase()
                .contains(&filter_lower);
            let title_match = proc
                .window_title
                .as_deref()
                .map(|t| t.to_ascii_lowercase().contains(&filter_lower))
                .unwrap_or(false);
            if !name_match && !title_match {
                continue;
            }
        }

        let key = matcher::normalize_key(&proc.display_name);
        let registered = if state.already_configured.contains(&key) {
            " [登録済み]"
        } else {
            ""
        };

        let label = match &proc.window_title {
            Some(title) => format!("{}  —  {}{}", proc.display_name, title, registered),
            None => format!("{}{}", proc.display_name, registered),
        };

        let wide = to_wide(&label);
        SendMessageW(state.list_hwnd, LB_ADDSTRING, 0, wide.as_ptr() as LPARAM);
        state.visible_processes.push(proc.display_name.clone());
    }
}

unsafe fn collect_selected(state: &PickerState) -> Vec<String> {
    let count = SendMessageW(state.list_hwnd, LB_GETSELCOUNT, 0, 0);
    if count <= 0 {
        return Vec::new();
    }

    let mut indices = vec![0i32; count as usize];
    let got = SendMessageW(
        state.list_hwnd,
        LB_GETSELITEMS,
        count as WPARAM,
        indices.as_mut_ptr() as LPARAM,
    );
    if got <= 0 {
        return Vec::new();
    }

    let mut chosen = Vec::new();
    for idx in indices.into_iter().take(got as usize) {
        if let Some(name) = state.visible_processes.get(idx as usize) {
            chosen.push(name.clone());
        }
    }
    chosen
}
