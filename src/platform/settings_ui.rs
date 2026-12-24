use std::ptr::{null, null_mut};
use std::sync::mpsc::Sender;
use std::sync::Once;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    CreatePen, CreateSolidBrush, DeleteObject, DrawFocusRect, DrawTextW, FillRect,
    GetSysColorBrush, InvalidateRect, RoundRect, SelectObject, SetBkMode, SetTextColor,
    COLOR_BTNFACE, DT_CENTER, DT_LEFT, DT_SINGLELINE, DT_VCENTER, HDC, HFONT, PS_SOLID,
    TRANSPARENT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::{
    DRAWITEMSTRUCT, EM_SETCUEBANNER, EM_SETPASSWORDCHAR, ODS_FOCUS, ODS_SELECTED,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetWindowLongPtrW, IsIconic, LoadCursorW,
    PostMessageW, RegisterClassW, SendMessageW, SetForegroundWindow, SetWindowLongPtrW, ShowWindow,
    BM_GETCHECK, BM_SETCHECK, BS_AUTOCHECKBOX, BS_AUTORADIOBUTTON, BS_DEFPUSHBUTTON, BS_GROUPBOX,
    BS_OWNERDRAW, BS_PUSHBUTTON, CS_HREDRAW, CS_VREDRAW, ES_AUTOHSCROLL, ES_NUMBER, ES_PASSWORD,
    GWLP_USERDATA, HICON, IDC_ARROW, LBS_EXTENDEDSEL, LBS_NOINTEGRALHEIGHT, LB_ADDSTRING,
    LB_DELETESTRING, LB_GETCOUNT, LB_GETSELCOUNT, LB_GETSELITEMS, LB_GETTEXT, LB_GETTEXTLEN,
    LB_RESETCONTENT, MB_ICONWARNING, MB_OK, SW_HIDE, SW_RESTORE, SW_SHOW, WM_CLOSE, WM_COMMAND,
    WM_CTLCOLORSTATIC, WM_DESTROY, WM_DRAWITEM, WM_SETFONT, WNDCLASSW, WS_BORDER, WS_CAPTION,
    WS_CHILD, WS_GROUP, WS_MINIMIZEBOX, WS_OVERLAPPED, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE,
    WS_VSCROLL,
};

use crate::core::coordinator::{AwakeState, MonitorSnapshot};
use crate::core::discord::{
    is_valid_bot_token, is_valid_snowflake, is_valid_webhook_url, normalize_bot_token,
    DiscordTarget,
};
use crate::core::matcher;
use crate::core::settings::{
    format_snowflake_list, parse_snowflake_list, AppSettings, DiscordMode,
};
use crate::core::time_fmt::{format_duration_ja, format_local_hms};
use crate::platform::discord_bot::BotConnectionState;
use crate::platform::picker::show_process_picker;
use crate::platform::win_util::{
    create_ui_font, get_window_text, scale_dpi, set_window_text, show_message, to_wide, window_dpi,
};

const SETTINGS_CLASS: &str = "AwakeDog_SettingsWindow";
const BST_UNCHECKED: usize = 0;
const BST_CHECKED: usize = 1;

const ID_SLEEP_TOGGLE_BTN: i32 = 301;
const ID_DISCORD_TOGGLE_BTN: i32 = 302;
const ID_PROC_LIST: i32 = 303;
const ID_PROC_INPUT: i32 = 304;
const ID_PROC_ADD_BTN: i32 = 305;
const ID_PROC_PICK_BTN: i32 = 306;
const ID_PROC_DEL_BTN: i32 = 307;
const ID_DISPLAY_CHK: i32 = 308;
const ID_STARTUP_CHK: i32 = 309;
const ID_MINIMIZED_CHK: i32 = 310;
const ID_POLL_EDIT: i32 = 311;

const ID_MODE_WEBHOOK: i32 = 312;
const ID_MODE_BOT: i32 = 313;
const ID_WEBHOOK_EDIT: i32 = 314;
const ID_WEBHOOK_REVEAL_BTN: i32 = 315;
const ID_BOT_TOKEN_EDIT: i32 = 316;
const ID_BOT_TOKEN_REVEAL_BTN: i32 = 317;
const ID_CHANNEL_ID_EDIT: i32 = 318;
const ID_ALLOWED_GUILDS_EDIT: i32 = 319;
const ID_ALLOWED_USERS_EDIT: i32 = 320;
const ID_ALLOW_SHUTDOWN_CHK: i32 = 321;
const ID_DISCORD_INTERVAL_EDIT: i32 = 322;
const ID_NOTIFY_STATE_CHK: i32 = 323;
const ID_DEVICE_EDIT: i32 = 324;
const ID_TEST_BTN: i32 = 325;

const ID_FOLDER_BTN: i32 = 326;
const ID_CHECK_NOW_BTN: i32 = 327;
const ID_SAVE_BTN: i32 = 328;
const ID_HIDE_BTN: i32 = 329;
const ID_MCP_ENABLED_CHK: i32 = 330;

static REGISTER_SETTINGS_CLASS: Once = Once::new();

#[derive(Debug, Clone)]
pub enum UiAction {
    SaveSettings(AppSettings),
    ToggleSleep(bool),
    ToggleDiscord(bool),
    SendTest {
        target: DiscordTarget,
        device_name: String,
    },
    CheckNow,
    OpenSettingsFolder,
}

struct SettingsWindowState {
    tray_hwnd: HWND,
    notify_msg: u32,
    action_tx: Sender<UiAction>,

    allow_destroy: bool,
    current_sleep_enabled: bool,
    current_discord_enabled: bool,
    webhook_masked: bool,
    bot_token_masked: bool,
    bot_state: BotConnectionState,
    last_snapshot: MonitorSnapshot,

    font_normal: HFONT,
    font_bold: HFONT,
    font_badge: HFONT,
    font_title: HFONT,

    // Status controls
    status_title_hwnd: HWND,
    status_detail_hwnd: HWND,
    webhook_status_hwnd: HWND,
    sleep_toggle_btn: HWND,
    discord_toggle_btn: HWND,

    // Target apps & sleep settings
    proc_list_hwnd: HWND,
    proc_input_hwnd: HWND,
    display_chk_hwnd: HWND,
    startup_chk_hwnd: HWND,
    minimized_chk_hwnd: HWND,
    mcp_enabled_chk_hwnd: HWND,
    poll_edit_hwnd: HWND,

    // Discord settings
    mode_webhook_radio: HWND,
    mode_bot_radio: HWND,
    webhook_edit_hwnd: HWND,
    reveal_webhook_btn: HWND,
    bot_token_edit_hwnd: HWND,
    reveal_token_btn: HWND,
    channel_id_edit_hwnd: HWND,
    allowed_guilds_edit_hwnd: HWND,
    allowed_users_edit_hwnd: HWND,
    allow_shutdown_chk_hwnd: HWND,
    discord_interval_edit_hwnd: HWND,
    notify_state_chk_hwnd: HWND,
    device_edit_hwnd: HWND,
    test_result_hwnd: HWND,

    save_feedback_hwnd: HWND,
}

pub struct SettingsWindow {
    hwnd: HWND,
    state: Box<SettingsWindowState>,
}

impl SettingsWindow {
    pub fn create(
        tray_hwnd: HWND,
        notify_msg: u32,
        action_tx: Sender<UiAction>,
        app_icon: HICON,
        initial_settings: &AppSettings,
        initial_snapshot: &MonitorSnapshot,
        initial_bot_state: BotConnectionState,
    ) -> Option<Self> {
        let hinstance = unsafe { GetModuleHandleW(null()) };
        let class_name = to_wide(SETTINGS_CLASS);

        REGISTER_SETTINGS_CLASS.call_once(|| unsafe {
            let wc = WNDCLASSW {
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(settings_wnd_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinstance,
                hIcon: app_icon,
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                hbrBackground: (COLOR_BTNFACE + 1) as _,
                lpszMenuName: null(),
                lpszClassName: class_name.as_ptr(),
            };
            RegisterClassW(&wc);
        });

        let mut state = Box::new(SettingsWindowState {
            tray_hwnd,
            notify_msg,
            action_tx,
            allow_destroy: false,
            current_sleep_enabled: initial_settings.sleep_prevention_enabled,
            current_discord_enabled: initial_settings.discord_webhook_enabled,
            webhook_masked: true,
            bot_token_masked: true,
            bot_state: initial_bot_state,
            last_snapshot: initial_snapshot.clone(),
            font_normal: null_mut(),
            font_bold: null_mut(),
            font_badge: null_mut(),
            font_title: null_mut(),
            status_title_hwnd: null_mut(),
            status_detail_hwnd: null_mut(),
            webhook_status_hwnd: null_mut(),
            sleep_toggle_btn: null_mut(),
            discord_toggle_btn: null_mut(),
            proc_list_hwnd: null_mut(),
            proc_input_hwnd: null_mut(),
            display_chk_hwnd: null_mut(),
            startup_chk_hwnd: null_mut(),
            minimized_chk_hwnd: null_mut(),
            mcp_enabled_chk_hwnd: null_mut(),
            poll_edit_hwnd: null_mut(),
            mode_webhook_radio: null_mut(),
            mode_bot_radio: null_mut(),
            webhook_edit_hwnd: null_mut(),
            reveal_webhook_btn: null_mut(),
            bot_token_edit_hwnd: null_mut(),
            reveal_token_btn: null_mut(),
            channel_id_edit_hwnd: null_mut(),
            allowed_guilds_edit_hwnd: null_mut(),
            allowed_users_edit_hwnd: null_mut(),
            allow_shutdown_chk_hwnd: null_mut(),
            discord_interval_edit_hwnd: null_mut(),
            notify_state_chk_hwnd: null_mut(),
            device_edit_hwnd: null_mut(),
            test_result_hwnd: null_mut(),
            save_feedback_hwnd: null_mut(),
        });

        let dpi = window_dpi(tray_hwnd);
        let width = scale_dpi(660, dpi);
        let height = scale_dpi(828, dpi);
        let title = to_wide("AwakeDog — スリープ防止 & Discord 通知 / Bot 遠隔操作");

        let state_ptr: *mut SettingsWindowState = &mut *state;

        let hwnd = unsafe {
            CreateWindowExW(
                0,
                class_name.as_ptr(),
                title.as_ptr(),
                WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX,
                140,
                60,
                width,
                height,
                null_mut(),
                null_mut(),
                hinstance,
                state_ptr as *const _,
            )
        };

        if hwnd.is_null() {
            return None;
        }

        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr as isize);
            build_settings_controls(hwnd, &mut state);
        }

        let mut win = Self { hwnd, state };
        win.load_settings(initial_settings);
        win.update_snapshot(initial_snapshot);
        Some(win)
    }

    pub fn show(&self) {
        unsafe {
            if IsIconic(self.hwnd) != 0 {
                ShowWindow(self.hwnd, SW_RESTORE);
            } else {
                ShowWindow(self.hwnd, SW_SHOW);
            }
            SetForegroundWindow(self.hwnd);
        }
    }

    pub fn load_settings(&mut self, settings: &AppSettings) {
        let s = settings.normalized();
        self.state.current_sleep_enabled = s.sleep_prevention_enabled;
        self.state.current_discord_enabled = s.discord_webhook_enabled;

        unsafe {
            SendMessageW(self.state.proc_list_hwnd, LB_RESETCONTENT, 0, 0);
            for proc in &s.target_processes {
                let w = to_wide(proc);
                SendMessageW(
                    self.state.proc_list_hwnd,
                    LB_ADDSTRING,
                    0,
                    w.as_ptr() as LPARAM,
                );
            }

            set_checked(self.state.display_chk_hwnd, s.prevent_display_sleep);
            set_checked(self.state.startup_chk_hwnd, s.start_with_windows);
            set_checked(self.state.minimized_chk_hwnd, s.start_minimized);
            set_checked(self.state.mcp_enabled_chk_hwnd, s.mcp_enabled);
            set_window_text(
                self.state.poll_edit_hwnd,
                &s.poll_interval_seconds.to_string(),
            );

            set_checked(
                self.state.mode_webhook_radio,
                s.discord_mode == DiscordMode::Webhook,
            );
            set_checked(self.state.mode_bot_radio, s.discord_mode == DiscordMode::Bot);

            set_window_text(self.state.webhook_edit_hwnd, &s.discord_webhook_url);
            set_window_text(self.state.bot_token_edit_hwnd, &s.discord_bot_token);
            set_window_text(self.state.channel_id_edit_hwnd, &s.discord_channel_id);
            set_window_text(
                self.state.allowed_guilds_edit_hwnd,
                &format_snowflake_list(&s.discord_allowed_guild_ids),
            );
            set_window_text(
                self.state.allowed_users_edit_hwnd,
                &format_snowflake_list(&s.discord_allowed_user_ids),
            );
            set_checked(self.state.allow_shutdown_chk_hwnd, s.allow_remote_shutdown);

            set_window_text(
                self.state.discord_interval_edit_hwnd,
                &s.discord_interval_minutes.to_string(),
            );
            set_checked(self.state.notify_state_chk_hwnd, s.notify_on_state_change);
            set_window_text(self.state.device_edit_hwnd, &s.device_name);

            update_mode_control_enablement(&self.state);
        }

        update_toggle_labels(&self.state);
    }

    pub fn update_bot_state(&mut self, bot_state: BotConnectionState) {
        self.state.bot_state = bot_state;
        let snap = self.state.last_snapshot.clone();
        self.update_snapshot(&snap);
    }

    pub fn update_snapshot(&mut self, snapshot: &MonitorSnapshot) {
        self.state.last_snapshot = snapshot.clone();
        self.state.current_sleep_enabled = snapshot.sleep_prevention_enabled;
        self.state.current_discord_enabled = snapshot.discord_webhook_enabled;
        update_toggle_labels(&self.state);

        let (title, detail) = match snapshot.state {
            AwakeState::PreventingSleep => {
                let apps = snapshot.matched_processes.join(", ");
                let dur = format_duration_ja(snapshot.active_duration);
                let mode = if snapshot.prevent_display_sleep {
                    "システム＋画面"
                } else {
                    "システムのみ"
                };
                (
                    "🐕 スリープ防止中".to_string(),
                    format!("検出中: {apps}  |  連続防止: {dur}  |  モード: {mode}"),
                )
            }
            AwakeState::Idle => {
                let count = unsafe { SendMessageW(self.state.proc_list_hwnd, LB_GETCOUNT, 0, 0) };
                let detail = if count <= 0 {
                    "監視対象アプリが未登録です。下からアプリを追加して「保存して適用」を押してください。"
                        .to_string()
                } else {
                    "現在、監視対象アプリは起動していません（通常の省電力設定で動作中）。".to_string()
                };
                ("👀 待機中（対象アプリを監視しています）".to_string(), detail)
            }
            AwakeState::Disabled => (
                "💤 スリープ防止オフ（一時停止中）".to_string(),
                "スリープ防止機能は現在オフです。必要なときにオンへ戻せます。".to_string(),
            ),
        };

        let mode_prefix = match snapshot.discord_mode {
            DiscordMode::Webhook => "Discord (Webhook)".to_string(),
            DiscordMode::Bot => match &self.state.bot_state {
                BotConnectionState::Connected(name) => format!("Discord Bot (@{name} 接続済)"),
                BotConnectionState::Connecting => "Discord Bot (接続中...)".to_string(),
                BotConnectionState::Error(err) => format!("Discord Bot (接続エラー: {err})"),
                BotConnectionState::Inactive => "Discord Bot (待機)".to_string(),
            },
        };

        let webhook_line = if let Some(err) = &snapshot.last_notification_error {
            format!("{mode_prefix} エラー: {err}")
        } else if !snapshot.discord_webhook_enabled {
            format!("{mode_prefix}  |  定期通知: オフ（途中停止中）")
        } else if !snapshot.is_webhook_configured {
            match snapshot.discord_mode {
                DiscordMode::Webhook => "Discord (Webhook): Webhook URL が未設定です".to_string(),
                DiscordMode::Bot => {
                    "Discord Bot: Bot Token またはチャンネル ID が未設定です".to_string()
                }
            }
        } else {
            let last = snapshot
                .last_notification_sent_at_secs
                .map(format_local_hms)
                .unwrap_or_else(|| "なし".to_string());
            let next = snapshot
                .next_notification_at_secs
                .map(format_local_hms)
                .unwrap_or_else(|| "対象アプリ起動時に予定".to_string());
            format!("{mode_prefix}  |  最終送信: {last}  |  次回定期: {next}")
        };

        set_window_text(self.state.status_title_hwnd, &title);
        set_window_text(self.state.status_detail_hwnd, &detail);
        set_window_text(self.state.webhook_status_hwnd, &webhook_line);
        unsafe {
            InvalidateRect(self.state.status_title_hwnd, null(), 1);
            InvalidateRect(self.state.webhook_status_hwnd, null(), 1);
        }
    }

    pub fn set_save_feedback(&self, text: &str) {
        set_window_text(self.state.save_feedback_hwnd, text);
    }

    pub fn set_test_result(&self, text: &str) {
        set_window_text(self.state.test_result_hwnd, text);
    }

    pub fn destroy(&mut self) {
        self.state.allow_destroy = true;
        unsafe {
            if !self.hwnd.is_null() {
                DestroyWindow(self.hwnd);
                self.hwnd = null_mut();
            }
        }
    }
}

impl Drop for SettingsWindow {
    fn drop(&mut self) {
        self.destroy();
    }
}

unsafe extern "system" fn settings_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_COMMAND => {
            let id = (wparam & 0xFFFF) as i32;
            let state_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut SettingsWindowState;
            if let Some(state) = state_ptr.as_mut() {
                handle_command(hwnd, state, id);
            }
            0
        }
        WM_DRAWITEM => {
            let state_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut SettingsWindowState;
            if let Some(state) = state_ptr.as_ref() {
                if lparam != 0 {
                    let dis = &*(lparam as *const DRAWITEMSTRUCT);
                    if draw_toggle_button(hwnd, dis, state) {
                        return 1;
                    }
                }
            }
            0
        }
        WM_CTLCOLORSTATIC => {
            let state_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut SettingsWindowState;
            if let Some(state) = state_ptr.as_ref() {
                let ctrl = lparam as HWND;
                let hdc = wparam as HDC;
                if ctrl == state.status_title_hwnd {
                    let color = match state.last_snapshot.state {
                        AwakeState::PreventingSleep => rgb(21, 128, 61), // Deep emerald green
                        AwakeState::Idle => rgb(29, 78, 216),            // Calm blue
                        AwakeState::Disabled => rgb(185, 28, 28),        // Clear red
                    };
                    SetTextColor(hdc, color);
                    SetBkMode(hdc, TRANSPARENT as i32);
                    return GetSysColorBrush(COLOR_BTNFACE) as LRESULT;
                } else if ctrl == state.webhook_status_hwnd {
                    let color = if state.last_snapshot.last_notification_error.is_some() {
                        rgb(185, 28, 28) // Red on error
                    } else if !state.last_snapshot.discord_webhook_enabled {
                        rgb(185, 28, 28) // Red when notifications are OFF
                    } else if !state.last_snapshot.is_webhook_configured {
                        rgb(100, 116, 139) // Slate when not yet configured
                    } else {
                        rgb(21, 128, 61) // Green when notifications are ON and configured
                    };
                    SetTextColor(hdc, color);
                    SetBkMode(hdc, TRANSPARENT as i32);
                    return GetSysColorBrush(COLOR_BTNFACE) as LRESULT;
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_CLOSE => {
            let state_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut SettingsWindowState;
            if let Some(state) = state_ptr.as_ref() {
                if !state.allow_destroy {
                    ShowWindow(hwnd, SW_HIDE);
                    return 0;
                }
            }
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            let state_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut SettingsWindowState;
            if let Some(state) = state_ptr.as_mut() {
                if !state.font_normal.is_null() {
                    DeleteObject(state.font_normal as _);
                    state.font_normal = null_mut();
                }
                if !state.font_bold.is_null() {
                    DeleteObject(state.font_bold as _);
                    state.font_bold = null_mut();
                }
                if !state.font_badge.is_null() {
                    DeleteObject(state.font_badge as _);
                    state.font_badge = null_mut();
                }
                if !state.font_title.is_null() {
                    DeleteObject(state.font_title as _);
                    state.font_title = null_mut();
                }
            }
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe fn handle_command(hwnd: HWND, state: &mut SettingsWindowState, id: i32) {
    match id {
        ID_SLEEP_TOGGLE_BTN => {
            send_action(state, UiAction::ToggleSleep(!state.current_sleep_enabled));
        }
        ID_DISCORD_TOGGLE_BTN => {
            send_action(
                state,
                UiAction::ToggleDiscord(!state.current_discord_enabled),
            );
        }
        ID_PROC_ADD_BTN => {
            let raw = get_window_text(state.proc_input_hwnd);
            let formatted = matcher::format_display_name(&raw);
            if !formatted.is_empty() {
                add_process_if_missing(state.proc_list_hwnd, &formatted);
                set_window_text(state.proc_input_hwnd, "");
            }
        }
        ID_PROC_PICK_BTN => {
            let existing = collect_listbox_items(state.proc_list_hwnd);
            let chosen = show_process_picker(hwnd, &existing);
            for proc in chosen {
                add_process_if_missing(state.proc_list_hwnd, &proc);
            }
        }
        ID_PROC_DEL_BTN => {
            let count = SendMessageW(state.proc_list_hwnd, LB_GETSELCOUNT, 0, 0);
            if count > 0 {
                let mut indices = vec![0i32; count as usize];
                let got = SendMessageW(
                    state.proc_list_hwnd,
                    LB_GETSELITEMS,
                    count as WPARAM,
                    indices.as_mut_ptr() as LPARAM,
                );
                if got > 0 {
                    indices.truncate(got as usize);
                    indices.sort_unstable_by(|a, b| b.cmp(a));
                    for idx in indices {
                        SendMessageW(state.proc_list_hwnd, LB_DELETESTRING, idx as WPARAM, 0);
                    }
                }
            }
        }
        ID_MODE_WEBHOOK | ID_MODE_BOT => {
            update_mode_control_enablement(state);
        }
        ID_WEBHOOK_REVEAL_BTN => {
            state.webhook_masked = !state.webhook_masked;
            let ch = if state.webhook_masked { '*' as usize } else { 0 };
            SendMessageW(state.webhook_edit_hwnd, EM_SETPASSWORDCHAR, ch, 0);
            InvalidateRect(state.webhook_edit_hwnd, null(), 1);
            set_window_text(
                state.reveal_webhook_btn,
                if state.webhook_masked { "表示" } else { "隠す" },
            );
        }
        ID_BOT_TOKEN_REVEAL_BTN => {
            state.bot_token_masked = !state.bot_token_masked;
            let ch = if state.bot_token_masked { '*' as usize } else { 0 };
            SendMessageW(state.bot_token_edit_hwnd, EM_SETPASSWORDCHAR, ch, 0);
            InvalidateRect(state.bot_token_edit_hwnd, null(), 1);
            set_window_text(
                state.reveal_token_btn,
                if state.bot_token_masked { "表示" } else { "隠す" },
            );
        }
        ID_TEST_BTN => {
            let target = if is_checked(state.mode_bot_radio) {
                DiscordTarget::Bot {
                    token: normalize_bot_token(&get_window_text(state.bot_token_edit_hwnd)),
                    channel_id: get_window_text(state.channel_id_edit_hwnd)
                        .trim()
                        .to_string(),
                    sleep_prevention_enabled: state.current_sleep_enabled,
                    allow_remote_shutdown: is_checked(state.allow_shutdown_chk_hwnd),
                }
            } else {
                DiscordTarget::Webhook {
                    url: get_window_text(state.webhook_edit_hwnd).trim().to_string(),
                }
            };
            let device = get_window_text(state.device_edit_hwnd).trim().to_string();
            set_window_text(state.test_result_hwnd, "送信中...");
            send_action(
                state,
                UiAction::SendTest {
                    target,
                    device_name: device,
                },
            );
        }
        ID_FOLDER_BTN => {
            send_action(state, UiAction::OpenSettingsFolder);
        }
        ID_CHECK_NOW_BTN => {
            send_action(state, UiAction::CheckNow);
        }
        ID_SAVE_BTN => {
            let settings = collect_settings(state);
            match settings.discord_mode {
                DiscordMode::Webhook => {
                    if !settings.discord_webhook_url.is_empty()
                        && !is_valid_webhook_url(&settings.discord_webhook_url)
                    {
                        show_message(
                            hwnd,
                            "AwakeDog",
                            "入力された Discord Webhook URL の形式が正しくありません。\nhttps://discord.com/api/webhooks/... の形式で入力してください。",
                            MB_OK | MB_ICONWARNING,
                        );
                        return;
                    }
                }
                DiscordMode::Bot => {
                    if !settings.discord_bot_token.is_empty()
                        || !settings.discord_channel_id.is_empty()
                    {
                        if !is_valid_bot_token(&settings.discord_bot_token)
                            || !is_valid_snowflake(&settings.discord_channel_id)
                        {
                            show_message(
                                hwnd,
                                "AwakeDog",
                                "Bot モードでは有効な Bot Token と チャンネル ID（数字 15〜22 桁）の両方を入力してください。",
                                MB_OK | MB_ICONWARNING,
                            );
                            return;
                        }
                        if settings.discord_allowed_guild_ids.is_empty()
                            || settings.discord_allowed_user_ids.is_empty()
                        {
                            show_message(
                                hwnd,
                                "AwakeDog",
                                "安全のため、Bot モードでは「許可サーバー ID」と「許可ユーザー ID」の両方を設定してください。\n指定されたサーバー・ユーザー以外からの操作はすべて無視されます。",
                                MB_OK | MB_ICONWARNING,
                            );
                            return;
                        }
                    }
                }
            }

            set_window_text(state.save_feedback_hwnd, "保存中...");
            send_action(state, UiAction::SaveSettings(settings));
        }
        ID_HIDE_BTN => {
            ShowWindow(hwnd, SW_HIDE);
        }
        _ => {}
    }
}

unsafe fn update_mode_control_enablement(state: &SettingsWindowState) {
    let is_bot = is_checked(state.mode_bot_radio);
    let webhook_en = if is_bot { 0 } else { 1 };
    let bot_en = if is_bot { 1 } else { 0 };

    EnableWindow(state.webhook_edit_hwnd, webhook_en);
    EnableWindow(state.reveal_webhook_btn, webhook_en);

    EnableWindow(state.bot_token_edit_hwnd, bot_en);
    EnableWindow(state.reveal_token_btn, bot_en);
    EnableWindow(state.channel_id_edit_hwnd, bot_en);
    EnableWindow(state.allowed_guilds_edit_hwnd, bot_en);
    EnableWindow(state.allowed_users_edit_hwnd, bot_en);
    EnableWindow(state.allow_shutdown_chk_hwnd, bot_en);
}

unsafe fn send_action(state: &SettingsWindowState, action: UiAction) {
    let _ = state.action_tx.send(action);
    PostMessageW(state.tray_hwnd, state.notify_msg, 0, 0);
}

unsafe fn collect_settings(state: &SettingsWindowState) -> AppSettings {
    let poll_secs = get_window_text(state.poll_edit_hwnd)
        .trim()
        .parse::<u32>()
        .unwrap_or(crate::core::settings::DEFAULT_POLL_INTERVAL_SECONDS);

    let discord_mins = get_window_text(state.discord_interval_edit_hwnd)
        .trim()
        .parse::<u32>()
        .unwrap_or(crate::core::settings::DEFAULT_DISCORD_INTERVAL_MINUTES);

    let mode = if is_checked(state.mode_bot_radio) {
        DiscordMode::Bot
    } else {
        DiscordMode::Webhook
    };

    AppSettings {
        target_processes: collect_listbox_items(state.proc_list_hwnd),
        sleep_prevention_enabled: state.current_sleep_enabled,
        prevent_display_sleep: is_checked(state.display_chk_hwnd),
        poll_interval_seconds: poll_secs,
        discord_mode: mode,
        discord_webhook_enabled: state.current_discord_enabled,
        discord_webhook_url: get_window_text(state.webhook_edit_hwnd).trim().to_string(),
        discord_bot_token: normalize_bot_token(&get_window_text(state.bot_token_edit_hwnd)),
        discord_channel_id: get_window_text(state.channel_id_edit_hwnd)
            .trim()
            .to_string(),
        discord_allowed_guild_ids: parse_snowflake_list(&get_window_text(
            state.allowed_guilds_edit_hwnd,
        )),
        discord_allowed_user_ids: parse_snowflake_list(&get_window_text(
            state.allowed_users_edit_hwnd,
        )),
        allow_remote_shutdown: is_checked(state.allow_shutdown_chk_hwnd),
        discord_interval_minutes: discord_mins,
        notify_on_state_change: is_checked(state.notify_state_chk_hwnd),
        device_name: get_window_text(state.device_edit_hwnd).trim().to_string(),
        start_with_windows: is_checked(state.startup_chk_hwnd),
        start_minimized: is_checked(state.minimized_chk_hwnd),
        mcp_enabled: is_checked(state.mcp_enabled_chk_hwnd),
    }
    .normalized()
}

const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}

fn update_toggle_labels(state: &SettingsWindowState) {
    let sleep_text = if state.current_sleep_enabled {
        "ON スリープ防止（クリックでオフ）"
    } else {
        "OFF スリープ防止（クリックでオン）"
    };
    let discord_text = if state.current_discord_enabled {
        "ON Discord 通知（クリックでオフ）"
    } else {
        "OFF Discord 通知（クリックでオン）"
    };
    set_window_text(state.sleep_toggle_btn, sleep_text);
    set_window_text(state.discord_toggle_btn, discord_text);
    unsafe {
        InvalidateRect(state.sleep_toggle_btn, null(), 1);
        InvalidateRect(state.discord_toggle_btn, null(), 1);
    }
}

unsafe fn draw_toggle_button(
    hwnd: HWND,
    dis: &DRAWITEMSTRUCT,
    state: &SettingsWindowState,
) -> bool {
    let (enabled, label) = match dis.CtlID as i32 {
        ID_SLEEP_TOGGLE_BTN => (
            state.current_sleep_enabled,
            if state.current_sleep_enabled {
                "スリープ防止（クリックでオフ）"
            } else {
                "スリープ防止（クリックでオン）"
            },
        ),
        ID_DISCORD_TOGGLE_BTN => (
            state.current_discord_enabled,
            if state.current_discord_enabled {
                "Discord 通知（クリックでオフ）"
            } else {
                "Discord 通知（クリックでオン）"
            },
        ),
        _ => return false,
    };

    let hdc = dis.hDC;
    let rc = dis.rcItem;
    let pressed = (dis.itemState & ODS_SELECTED) != 0;
    let focused = (dis.itemState & ODS_FOCUS) != 0;
    let dpi = window_dpi(hwnd);
    let s = |v: i32| scale_dpi(v, dpi);

    // Clear corners outside the rounded rectangle using the dialog background color
    FillRect(hdc, &rc, GetSysColorBrush(COLOR_BTNFACE));

    let (bg_color, border_color, badge_bg, badge_fg, text_fg, badge_text) = if enabled {
        (
            if pressed {
                rgb(21, 128, 61)
            } else {
                rgb(22, 163, 74)
            },
            rgb(21, 128, 61),
            rgb(255, 255, 255),
            rgb(21, 128, 61),
            rgb(255, 255, 255),
            "ON",
        )
    } else {
        (
            if pressed {
                rgb(254, 202, 202)
            } else {
                rgb(254, 226, 226)
            },
            rgb(220, 38, 38),
            rgb(220, 38, 38),
            rgb(255, 255, 255),
            rgb(153, 27, 27),
            "OFF",
        )
    };

    let bg_brush = CreateSolidBrush(bg_color);
    let border_pen = CreatePen(PS_SOLID as i32, 1, border_color);
    let old_brush = SelectObject(hdc, bg_brush as _);
    let old_pen = SelectObject(hdc, border_pen as _);

    let radius = s(8);
    RoundRect(hdc, rc.left, rc.top, rc.right, rc.bottom, radius, radius);

    // Draw ON/OFF pill badge on the left
    let pad_x = s(8);
    let badge_w = s(38);
    let badge_h = s(18);
    let badge_x = rc.left + pad_x;
    let badge_y = rc.top + ((rc.bottom - rc.top) - badge_h) / 2;
    let mut badge_rc = RECT {
        left: badge_x,
        top: badge_y,
        right: badge_x + badge_w,
        bottom: badge_y + badge_h,
    };

    let badge_brush = CreateSolidBrush(badge_bg);
    let badge_pen = CreatePen(PS_SOLID as i32, 1, badge_bg);
    SelectObject(hdc, badge_brush as _);
    SelectObject(hdc, badge_pen as _);
    let badge_radius = s(6);
    RoundRect(
        hdc,
        badge_rc.left,
        badge_rc.top,
        badge_rc.right,
        badge_rc.bottom,
        badge_radius,
        badge_radius,
    );

    SetBkMode(hdc, TRANSPARENT as i32);

    let old_font = SelectObject(hdc, state.font_badge as _);
    SetTextColor(hdc, badge_fg);
    let w_badge = to_wide(badge_text);
    DrawTextW(
        hdc,
        w_badge.as_ptr(),
        -1,
        &mut badge_rc,
        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
    );

    SelectObject(hdc, state.font_bold as _);
    SetTextColor(hdc, text_fg);
    let mut text_rc = RECT {
        left: badge_rc.right + s(8),
        top: rc.top,
        right: rc.right - pad_x,
        bottom: rc.bottom,
    };
    let w_label = to_wide(label);
    DrawTextW(
        hdc,
        w_label.as_ptr(),
        -1,
        &mut text_rc,
        DT_LEFT | DT_VCENTER | DT_SINGLELINE,
    );

    SelectObject(hdc, old_font);
    SelectObject(hdc, old_brush);
    SelectObject(hdc, old_pen);
    DeleteObject(badge_brush as _);
    DeleteObject(badge_pen as _);
    DeleteObject(bg_brush as _);
    DeleteObject(border_pen as _);

    if focused {
        let focus_rc = RECT {
            left: rc.left + s(3),
            top: rc.top + s(3),
            right: rc.right - s(3),
            bottom: rc.bottom - s(3),
        };
        DrawFocusRect(hdc, &focus_rc);
    }

    true
}

unsafe fn add_process_if_missing(list_hwnd: HWND, process_name: &str) {
    let new_key = matcher::normalize_key(process_name);
    if new_key.is_empty() {
        return;
    }
    let existing = collect_listbox_items(list_hwnd);
    if existing
        .iter()
        .any(|e| matcher::normalize_key(e).eq_ignore_ascii_case(&new_key))
    {
        return;
    }
    let formatted = matcher::format_display_name(process_name);
    let w = to_wide(&formatted);
    SendMessageW(list_hwnd, LB_ADDSTRING, 0, w.as_ptr() as LPARAM);
}

unsafe fn collect_listbox_items(list_hwnd: HWND) -> Vec<String> {
    let count = SendMessageW(list_hwnd, LB_GETCOUNT, 0, 0);
    if count <= 0 {
        return Vec::new();
    }
    let mut items = Vec::with_capacity(count as usize);
    for i in 0..count {
        let len = SendMessageW(list_hwnd, LB_GETTEXTLEN, i as WPARAM, 0);
        if len > 0 {
            let mut buf = vec![0u16; (len as usize) + 1];
            let written = SendMessageW(
                list_hwnd,
                LB_GETTEXT,
                i as WPARAM,
                buf.as_mut_ptr() as LPARAM,
            );
            if written > 0 {
                items.push(String::from_utf16_lossy(&buf[..written as usize]));
            }
        }
    }
    items
}

unsafe fn set_checked(hwnd: HWND, checked: bool) {
    SendMessageW(
        hwnd,
        BM_SETCHECK,
        if checked { BST_CHECKED } else { BST_UNCHECKED },
        0,
    );
}

unsafe fn is_checked(hwnd: HWND) -> bool {
    SendMessageW(hwnd, BM_GETCHECK, 0, 0) as usize == BST_CHECKED
}

unsafe fn set_cue_banner(edit_hwnd: HWND, hint: &str) {
    let w = to_wide(hint);
    SendMessageW(edit_hwnd, EM_SETCUEBANNER, 1, w.as_ptr() as LPARAM);
}

unsafe fn build_settings_controls(hwnd: HWND, st: &mut SettingsWindowState) {
    let hinst = GetModuleHandleW(null());
    let dpi = window_dpi(hwnd);
    let s = |v: i32| scale_dpi(v, dpi);

    st.font_normal = create_ui_font(dpi, 9, false);
    st.font_bold = create_ui_font(dpi, 9, true);
    st.font_badge = create_ui_font(dpi, 8, true);
    st.font_title = create_ui_font(dpi, 12, true);

    let c_static = to_wide("STATIC");
    let c_button = to_wide("BUTTON");
    let c_edit = to_wide("EDIT");
    let c_list = to_wide("LISTBOX");
    let empty = to_wide("");

    let mk = |cls: &[u16],
              text: &str,
              style: u32,
              x: i32,
              y: i32,
              w: i32,
              h: i32,
              id: i32,
              font: HFONT| {
        let wt = to_wide(text);
        let ctrl = CreateWindowExW(
            0,
            cls.as_ptr(),
            wt.as_ptr(),
            WS_CHILD | WS_VISIBLE | style,
            s(x),
            s(y),
            s(w),
            s(h),
            hwnd,
            id as _,
            hinst,
            null(),
        );
        SendMessageW(ctrl, WM_SETFONT, font as WPARAM, 1);
        ctrl
    };

    // --- Group 1: Live Status & Quick Toggles ---
    mk(
        &c_button,
        "現在のステータス / クイック切替",
        BS_GROUPBOX as u32,
        14,
        10,
        616,
        126,
        0,
        st.font_bold,
    );

    st.status_title_hwnd = mk(&c_static, "", 0, 28, 30, 588, 24, 0, st.font_title);
    st.status_detail_hwnd = mk(&c_static, "", 0, 28, 56, 588, 20, 0, st.font_normal);
    st.webhook_status_hwnd = mk(&c_static, "", 0, 28, 76, 588, 20, 0, st.font_normal);

    st.sleep_toggle_btn = mk(
        &c_button,
        "",
        WS_TABSTOP | BS_OWNERDRAW as u32,
        28,
        100,
        278,
        28,
        ID_SLEEP_TOGGLE_BTN,
        st.font_bold,
    );
    st.discord_toggle_btn = mk(
        &c_button,
        "",
        WS_TABSTOP | BS_OWNERDRAW as u32,
        318,
        100,
        278,
        28,
        ID_DISCORD_TOGGLE_BTN,
        st.font_bold,
    );

    // --- Group 2: Target Apps & Sleep Settings ---
    mk(
        &c_button,
        "監視対象アプリ・スリープ設定",
        BS_GROUPBOX as u32,
        14,
        144,
        616,
        258,
        0,
        st.font_bold,
    );

    mk(
        &c_static,
        "以下のアプリが起動している間だけ PC のスリープを防止します:",
        0,
        28,
        164,
        580,
        18,
        0,
        st.font_normal,
    );

    st.proc_list_hwnd = CreateWindowExW(
        0,
        c_list.as_ptr(),
        empty.as_ptr(),
        WS_CHILD
            | WS_VISIBLE
            | WS_BORDER
            | WS_VSCROLL
            | WS_TABSTOP
            | (LBS_EXTENDEDSEL | LBS_NOINTEGRALHEIGHT) as u32,
        s(28),
        s(184),
        s(586),
        s(70),
        hwnd,
        ID_PROC_LIST as _,
        hinst,
        null(),
    );
    SendMessageW(st.proc_list_hwnd, WM_SETFONT, st.font_normal as WPARAM, 1);

    st.proc_input_hwnd = mk(
        &c_edit,
        "",
        WS_BORDER | WS_TABSTOP | ES_AUTOHSCROLL as u32,
        28,
        261,
        260,
        24,
        ID_PROC_INPUT,
        st.font_normal,
    );
    set_cue_banner(st.proc_input_hwnd, "例: blender.exe または obs64");

    mk(
        &c_button,
        "追加",
        WS_TABSTOP | BS_PUSHBUTTON as u32,
        294,
        260,
        68,
        26,
        ID_PROC_ADD_BTN,
        st.font_normal,
    );
    mk(
        &c_button,
        "実行中から選択...",
        WS_TABSTOP | BS_PUSHBUTTON as u32,
        368,
        260,
        164,
        26,
        ID_PROC_PICK_BTN,
        st.font_normal,
    );
    mk(
        &c_button,
        "削除",
        WS_TABSTOP | BS_PUSHBUTTON as u32,
        538,
        260,
        76,
        26,
        ID_PROC_DEL_BTN,
        st.font_normal,
    );

    st.display_chk_hwnd = mk(
        &c_button,
        "ディスプレイの消灯も防止する（画面オン維持）",
        WS_TABSTOP | BS_AUTOCHECKBOX as u32,
        28,
        293,
        360,
        22,
        ID_DISPLAY_CHK,
        st.font_normal,
    );

    mk(&c_static, "監視間隔:", 0, 424, 296, 64, 20, 0, st.font_normal);
    st.poll_edit_hwnd = mk(
        &c_edit,
        "5",
        WS_BORDER | WS_TABSTOP | ES_NUMBER as u32,
        490,
        293,
        56,
        22,
        ID_POLL_EDIT,
        st.font_normal,
    );
    mk(&c_static, "秒ごと", 0, 552, 296, 54, 20, 0, st.font_normal);

    st.startup_chk_hwnd = mk(
        &c_button,
        "Windows 起動時に AwakeDog を自動起動する（トレイ常駐）",
        WS_TABSTOP | BS_AUTOCHECKBOX as u32,
        28,
        319,
        560,
        22,
        ID_STARTUP_CHK,
        st.font_normal,
    );

    st.minimized_chk_hwnd = mk(
        &c_button,
        "手動起動時もウィンドウを開かずタスクトレイに常駐する",
        WS_TABSTOP | BS_AUTOCHECKBOX as u32,
        28,
        345,
        560,
        22,
        ID_MINIMIZED_CHK,
        st.font_normal,
    );

    st.mcp_enabled_chk_hwnd = mk(
        &c_button,
        "MCP サーバー連携を有効にする（AI から状態確認・ON/OFF 制御を許可）",
        WS_TABSTOP | BS_AUTOCHECKBOX as u32,
        28,
        371,
        560,
        22,
        ID_MCP_ENABLED_CHK,
        st.font_normal,
    );

    // --- Group 3: Discord Webhook / Bot Settings ---
    mk(
        &c_button,
        "Discord 通知・Bot 遠隔操作設定（対象アプリ起動中のみ定期送信）",
        BS_GROUPBOX as u32,
        14,
        410,
        616,
        328,
        0,
        st.font_bold,
    );

    st.mode_webhook_radio = mk(
        &c_button,
        "Webhook モード（通知のみ）",
        WS_GROUP | WS_TABSTOP | BS_AUTORADIOBUTTON as u32,
        28,
        432,
        214,
        22,
        ID_MODE_WEBHOOK,
        st.font_bold,
    );
    st.mode_bot_radio = mk(
        &c_button,
        "Bot モード（ボタン & /awakedog で Discord から遠隔操作）",
        WS_TABSTOP | BS_AUTORADIOBUTTON as u32,
        248,
        432,
        366,
        22,
        ID_MODE_BOT,
        st.font_bold,
    );

    mk(
        &c_static,
        "Webhook URL:",
        0,
        28,
        463,
        96,
        20,
        0,
        st.font_normal,
    );
    st.webhook_edit_hwnd = mk(
        &c_edit,
        "",
        WS_BORDER | WS_TABSTOP | ES_AUTOHSCROLL as u32 | ES_PASSWORD as u32,
        126,
        460,
        412,
        24,
        ID_WEBHOOK_EDIT,
        st.font_normal,
    );
    set_cue_banner(
        st.webhook_edit_hwnd,
        "https://discord.com/api/webhooks/...",
    );
    st.reveal_webhook_btn = mk(
        &c_button,
        "表示",
        WS_TABSTOP | BS_PUSHBUTTON as u32,
        544,
        459,
        70,
        26,
        ID_WEBHOOK_REVEAL_BTN,
        st.font_normal,
    );

    mk(&c_static, "Bot Token:", 0, 28, 493, 96, 20, 0, st.font_normal);
    st.bot_token_edit_hwnd = mk(
        &c_edit,
        "",
        WS_BORDER | WS_TABSTOP | ES_AUTOHSCROLL as u32 | ES_PASSWORD as u32,
        126,
        490,
        412,
        24,
        ID_BOT_TOKEN_EDIT,
        st.font_normal,
    );
    set_cue_banner(
        st.bot_token_edit_hwnd,
        "Discord Developer Portal の Bot Token",
    );
    st.reveal_token_btn = mk(
        &c_button,
        "表示",
        WS_TABSTOP | BS_PUSHBUTTON as u32,
        544,
        489,
        70,
        26,
        ID_BOT_TOKEN_REVEAL_BTN,
        st.font_normal,
    );

    mk(
        &c_static,
        "チャンネル ID:",
        0,
        28,
        523,
        96,
        20,
        0,
        st.font_normal,
    );
    st.channel_id_edit_hwnd = mk(
        &c_edit,
        "",
        WS_BORDER | WS_TABSTOP | ES_AUTOHSCROLL as u32,
        126,
        520,
        214,
        24,
        ID_CHANNEL_ID_EDIT,
        st.font_normal,
    );
    set_cue_banner(st.channel_id_edit_hwnd, "通知先チャンネル ID (数字)");

    mk(
        &c_static,
        "※ 許可サーバー・ユーザー以外は全て無視",
        0,
        348,
        523,
        266,
        20,
        0,
        st.font_normal,
    );

    mk(
        &c_static,
        "許可サーバーID:",
        0,
        28,
        553,
        96,
        20,
        0,
        st.font_normal,
    );
    st.allowed_guilds_edit_hwnd = mk(
        &c_edit,
        "",
        WS_BORDER | WS_TABSTOP | ES_AUTOHSCROLL as u32,
        126,
        550,
        186,
        24,
        ID_ALLOWED_GUILDS_EDIT,
        st.font_normal,
    );
    set_cue_banner(st.allowed_guilds_edit_hwnd, "必須 / カンマ区切りで複数可");

    mk(
        &c_static,
        "許可ユーザーID:",
        0,
        320,
        553,
        100,
        20,
        0,
        st.font_normal,
    );
    st.allowed_users_edit_hwnd = mk(
        &c_edit,
        "",
        WS_BORDER | WS_TABSTOP | ES_AUTOHSCROLL as u32,
        422,
        550,
        192,
        24,
        ID_ALLOWED_USERS_EDIT,
        st.font_normal,
    );
    set_cue_banner(st.allowed_users_edit_hwnd, "必須 / カンマ区切りで複数可");

    st.allow_shutdown_chk_hwnd = mk(
        &c_button,
        "Discord からの PC シャットダウンを許可する（確認ボタン＋30秒猶予付き）",
        WS_TABSTOP | BS_AUTOCHECKBOX as u32,
        28,
        582,
        586,
        22,
        ID_ALLOW_SHUTDOWN_CHK,
        st.font_normal,
    );

    mk(
        &c_static,
        "定期通知間隔:",
        0,
        28,
        613,
        96,
        20,
        0,
        st.font_normal,
    );
    st.discord_interval_edit_hwnd = mk(
        &c_edit,
        "30",
        WS_BORDER | WS_TABSTOP | ES_NUMBER as u32,
        126,
        610,
        64,
        22,
        ID_DISCORD_INTERVAL_EDIT,
        st.font_normal,
    );
    mk(&c_static, "分ごと", 0, 196, 613, 56, 20, 0, st.font_normal);

    st.notify_state_chk_hwnd = mk(
        &c_button,
        "スリープ防止の開始・終了時にも通知する",
        WS_TABSTOP | BS_AUTOCHECKBOX as u32,
        264,
        610,
        348,
        22,
        ID_NOTIFY_STATE_CHK,
        st.font_normal,
    );

    mk(
        &c_static,
        "表示する PC 名:",
        0,
        28,
        643,
        96,
        20,
        0,
        st.font_normal,
    );
    st.device_edit_hwnd = mk(
        &c_edit,
        "",
        WS_BORDER | WS_TABSTOP | ES_AUTOHSCROLL as u32,
        126,
        640,
        488,
        24,
        ID_DEVICE_EDIT,
        st.font_normal,
    );
    set_cue_banner(st.device_edit_hwnd, "空欄の場合は Windows の PC 名を使用");

    mk(
        &c_button,
        "テスト通知を送信",
        WS_TABSTOP | BS_PUSHBUTTON as u32,
        28,
        674,
        142,
        28,
        ID_TEST_BTN,
        st.font_normal,
    );
    st.test_result_hwnd = mk(&c_static, "", 0, 180, 678, 434, 48, 0, st.font_normal);

    // --- Footer ---
    mk(
        &c_button,
        "設定フォルダ",
        WS_TABSTOP | BS_PUSHBUTTON as u32,
        14,
        748,
        104,
        30,
        ID_FOLDER_BTN,
        st.font_normal,
    );
    mk(
        &c_button,
        "今すぐチェック",
        WS_TABSTOP | BS_PUSHBUTTON as u32,
        124,
        748,
        110,
        30,
        ID_CHECK_NOW_BTN,
        st.font_normal,
    );

    st.save_feedback_hwnd = mk(&c_static, "", 0, 242, 754, 152, 22, 0, st.font_normal);

    mk(
        &c_button,
        "保存して適用",
        WS_TABSTOP | BS_DEFPUSHBUTTON as u32,
        400,
        748,
        118,
        30,
        ID_SAVE_BTN,
        st.font_bold,
    );
    mk(
        &c_button,
        "トレイにしまう",
        WS_TABSTOP | BS_PUSHBUTTON as u32,
        524,
        748,
        106,
        30,
        ID_HIDE_BTN,
        st.font_normal,
    );
}
