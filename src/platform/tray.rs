use std::mem::size_of;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread::{self, JoinHandle};

use windows_sys::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::WaitForSingleObject;
use windows_sys::Win32::UI::Controls::{
    InitCommonControlsEx, ICC_STANDARD_CLASSES, INITCOMMONCONTROLSEX,
};
use windows_sys::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows_sys::Win32::UI::Shell::{
    ShellExecuteW, Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu,
    DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW, GetWindowLongPtrW, KillTimer,
    PostMessageW, PostQuitMessage, RegisterClassW, RegisterWindowMessageW, SetForegroundWindow,
    SetMenuDefaultItem, SetTimer, SetWindowLongPtrW, TrackPopupMenuEx, GWLP_USERDATA, HICON,
    MB_ICONWARNING, MB_OK, MF_CHECKED, MF_GRAYED, MF_SEPARATOR, MF_STRING, MF_UNCHECKED, MSG,
    SW_SHOWNORMAL, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RIGHTBUTTON, WM_APP, WM_COMMAND, WM_DESTROY,
    WM_ENDSESSION, WM_LBUTTONDBLCLK, WM_QUERYENDSESSION, WM_RBUTTONUP, WM_TIMER, WNDCLASSW,
};

use crate::core::bot_protocol::{
    build_ephemeral_text_response, build_shutdown_prompt_response,
    build_shutdown_scheduled_response, build_status_interaction_response,
    build_update_message_text_response, is_interaction_authorized, BotAction, DiscordInteraction,
};
use crate::core::coordinator::{AwakeCoordinator, AwakeState, MonitorSnapshot, SystemClock};
use crate::core::discord::{is_valid_bot_token, DiscordTarget, NotificationResult};
use crate::core::matcher;
use crate::core::mcp::{IpcRequest, IpcResponse, McpStatusPayload};
use crate::core::settings::{AppSettings, DiscordMode, SettingsStore};
use crate::core::time_fmt::{format_local_hms, now_epoch_secs};
use crate::platform::discord_bot::{BotConnectionState, BotGatewaySignal, DiscordBotRunner};
use crate::platform::icon::create_state_icon;
use crate::platform::mcp_ipc::{McpIpcRequestEnvelope, McpIpcServer};
use crate::platform::process::WindowsProcessScanner;
use crate::platform::settings_ui::{SettingsWindow, UiAction};
use crate::platform::shutdown;
use crate::platform::sleep::WindowsSleepPreventer;
use crate::platform::startup;
use crate::platform::win_util::{show_message, to_wide};
use crate::platform::winhttp::{self, WinHttpNotifier};

const TRAY_CLASS: &str = "AwakeDog_TrayHost";
const TRAY_ICON_ID: u32 = 1;
const POLL_TIMER_ID: usize = 1;
const SHUTDOWN_DELAY_SECS: u32 = 30;

const WM_TRAY_CALLBACK: u32 = WM_APP + 1;
const WM_APP_UI_ACTION: u32 = WM_APP + 2;
const WM_APP_WORKER_EVENT: u32 = WM_APP + 3;
const WM_APP_SHOW_SETTINGS: u32 = WM_APP + 4;
const WM_APP_BOT_SIGNAL: u32 = WM_APP + 5;
const WM_APP_MCP_REQUEST: u32 = WM_APP + 6;

const IDM_STATUS: usize = 1001;
const IDM_OPEN_SETTINGS: usize = 1002;
const IDM_TOGGLE_SLEEP: usize = 1003;
const IDM_TOGGLE_DISCORD: usize = 1004;
const IDM_CHECK_NOW: usize = 1005;
const IDM_EXIT: usize = 1006;

enum WorkerCommand {
    Poll {
        reply_mcp: Option<(Sender<IpcResponse>, AppSettings, String)>,
    },
    UpdateSettings {
        settings: AppSettings,
        stop_reason: Option<String>,
        suppress_state_notification: bool,
        reply_interaction: Option<(DiscordInteraction, String, bool)>,
        reply_mcp: Option<(Sender<IpcResponse>, String)>,
    },
    SendTest {
        target: DiscordTarget,
        device_name: String,
    },
    ReleaseSleep,
    Shutdown,
}

enum WorkerEvent {
    Snapshot(MonitorSnapshot),
    TestResult {
        result: NotificationResult,
        snapshot: MonitorSnapshot,
    },
}

struct TrayState {
    hwnd: HWND,
    taskbar_created_msg: u32,
    settings_store: SettingsStore,
    current_settings: AppSettings,
    current_snapshot: MonitorSnapshot,
    bot_state: BotConnectionState,

    active_icon: HICON,
    idle_icon: HICON,
    disabled_icon: HICON,

    ui_action_tx: Sender<UiAction>,
    ui_action_rx: Receiver<UiAction>,
    worker_tx: Sender<WorkerCommand>,
    worker_event_rx: Receiver<WorkerEvent>,
    worker_handle: Option<JoinHandle<()>>,
    poll_in_flight: Arc<AtomicBool>,

    bot_signal_tx: Sender<BotGatewaySignal>,
    bot_signal_rx: Receiver<BotGatewaySignal>,
    bot_runner: Option<DiscordBotRunner>,

    mcp_req_tx: Sender<McpIpcRequestEnvelope>,
    mcp_req_rx: Receiver<McpIpcRequestEnvelope>,
    mcp_server: Option<McpIpcServer>,

    settings_window: Option<SettingsWindow>,
}

pub fn run_tray_app(start_minimized: bool, show_event: HANDLE) {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let icc = INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_STANDARD_CLASSES,
        };
        InitCommonControlsEx(&icc);
    }

    let settings_store = SettingsStore::new(None);
    let is_first_launch = !settings_store.exists();
    let mut initial_settings = settings_store.load();
    initial_settings.start_with_windows = startup::is_enabled();

    let initial_snapshot = MonitorSnapshot::initial(&initial_settings);

    let hinst = unsafe { GetModuleHandleW(null()) };
    let class_name = to_wide(TRAY_CLASS);

    unsafe {
        let wc = WNDCLASSW {
            style: 0,
            lpfnWndProc: Some(tray_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: null_mut(),
            hCursor: null_mut(),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: class_name.as_ptr(),
        };
        RegisterClassW(&wc);
    }

    let title = to_wide("AwakeDog");
    let hwnd = unsafe {
        CreateWindowExW(
            0,
            class_name.as_ptr(),
            title.as_ptr(),
            0,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            hinst,
            null(),
        )
    };
    if hwnd.is_null() {
        return;
    }

    let taskbar_created_msg = unsafe {
        let msg_name = to_wide("TaskbarCreated");
        RegisterWindowMessageW(msg_name.as_ptr())
    };

    let (ui_action_tx, ui_action_rx) = mpsc::channel();
    let (worker_tx, worker_rx) = mpsc::channel();
    let (worker_event_tx, worker_event_rx) = mpsc::channel();
    let (bot_signal_tx, bot_signal_rx) = mpsc::channel();
    let (mcp_req_tx, mcp_req_rx) = mpsc::channel();
    let poll_in_flight = Arc::new(AtomicBool::new(false));
    let shutting_down = Arc::new(AtomicBool::new(false));

    let worker_handle = spawn_worker(
        hwnd as isize,
        initial_settings.clone(),
        worker_rx,
        worker_event_tx,
        Arc::clone(&poll_in_flight),
    );

    let mut state = Box::new(TrayState {
        hwnd,
        taskbar_created_msg,
        settings_store,
        current_settings: initial_settings.clone(),
        current_snapshot: initial_snapshot,
        bot_state: BotConnectionState::Inactive,
        active_icon: create_state_icon(AwakeState::PreventingSleep),
        idle_icon: create_state_icon(AwakeState::Idle),
        disabled_icon: create_state_icon(AwakeState::Disabled),
        ui_action_tx,
        ui_action_rx,
        worker_tx,
        worker_event_rx,
        worker_handle: Some(worker_handle),
        poll_in_flight,
        bot_signal_tx,
        bot_signal_rx,
        bot_runner: None,
        mcp_req_tx,
        mcp_req_rx,
        mcp_server: None,
        settings_window: None,
    });

    let state_ptr: *mut TrayState = &mut *state;
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr as isize);
        add_or_update_tray_icon(&state, NIM_ADD);
        SetTimer(
            hwnd,
            POLL_TIMER_ID,
            state.current_settings.poll_interval_seconds * 1_000,
            None,
        );
    }

    // Start Discord Bot Gateway and MCP IPC server if configured.
    sync_bot_runner(&mut state);
    sync_mcp_server(&mut state);

    // Listen for second-instance activation signal.
    if !show_event.is_null() {
        let hwnd_raw = hwnd as isize;
        let event_raw = show_event as isize;
        let stop_flag = Arc::clone(&shutting_down);
        let _ = thread::Builder::new()
            .name("awakedog-activate".to_string())
            .spawn(move || {
                while !stop_flag.load(Ordering::SeqCst) {
                    let wait = unsafe { WaitForSingleObject(event_raw as HANDLE, 500) };
                    if wait == 0 && !stop_flag.load(Ordering::SeqCst) {
                        unsafe {
                            PostMessageW(hwnd_raw as HWND, WM_APP_SHOW_SETTINGS, 0, 0);
                        }
                    }
                }
            });
    }

    enqueue_poll(&state);

    let should_minimize = start_minimized || (!is_first_launch && initial_settings.start_minimized);
    if !should_minimize {
        open_settings_window(&mut state);
    }

    unsafe {
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            windows_sys::Win32::UI::WindowsAndMessaging::TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        // Clean shutdown
        shutting_down.store(true, Ordering::SeqCst);
        KillTimer(hwnd, POLL_TIMER_ID);
        remove_tray_icon(hwnd);
        if let Some(mut mcp) = state.mcp_server.take() {
            mcp.stop();
        }
        if let Some(mut bot) = state.bot_runner.take() {
            bot.stop();
        }
        if let Some(mut win) = state.settings_window.take() {
            win.destroy();
        }
        let _ = state.worker_tx.send(WorkerCommand::Shutdown);
        if let Some(handle) = state.worker_handle.take() {
            let _ = handle.join();
        }
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        DestroyWindow(hwnd);
        if !state.active_icon.is_null() {
            DestroyIcon(state.active_icon);
        }
        if !state.idle_icon.is_null() {
            DestroyIcon(state.idle_icon);
        }
        if !state.disabled_icon.is_null() {
            DestroyIcon(state.disabled_icon);
        }
    }
}

fn sync_bot_runner(state: &mut TrayState) {
    let want_bot = state.current_settings.discord_mode == DiscordMode::Bot
        && is_valid_bot_token(&state.current_settings.discord_bot_token);

    if !want_bot {
        if let Some(mut runner) = state.bot_runner.take() {
            runner.stop();
        }
        state.bot_state = BotConnectionState::Inactive;
        if let Some(win) = &mut state.settings_window {
            win.update_bot_state(BotConnectionState::Inactive);
        }
        return;
    }

    let desired_token = state.current_settings.discord_bot_token.as_str();
    let desired_guilds = state.current_settings.discord_allowed_guild_ids.as_slice();
    let already_running_same_config = state
        .bot_runner
        .as_ref()
        .map(|r| r.token() == desired_token && r.allowed_guild_ids() == desired_guilds)
        .unwrap_or(false);

    if already_running_same_config {
        return;
    }

    if let Some(mut runner) = state.bot_runner.take() {
        runner.stop();
    }

    state.bot_state = BotConnectionState::Connecting;
    if let Some(win) = &mut state.settings_window {
        win.update_bot_state(BotConnectionState::Connecting);
    }

    state.bot_runner = Some(DiscordBotRunner::start(
        desired_token,
        desired_guilds.to_vec(),
        state.hwnd,
        WM_APP_BOT_SIGNAL,
        state.bot_signal_tx.clone(),
    ));
}

fn sync_mcp_server(state: &mut TrayState) {
    if state.current_settings.mcp_enabled {
        if state.mcp_server.is_none() {
            state.mcp_server = Some(McpIpcServer::start(
                state.hwnd,
                WM_APP_MCP_REQUEST,
                state.mcp_req_tx.clone(),
            ));
        }
    } else if let Some(mut server) = state.mcp_server.take() {
        server.stop();
    }
}

fn spawn_worker(
    tray_hwnd_raw: isize,
    initial_settings: AppSettings,
    rx: Receiver<WorkerCommand>,
    event_tx: Sender<WorkerEvent>,
    poll_in_flight: Arc<AtomicBool>,
) -> JoinHandle<()> {
    thread::Builder::new()
        .name("awakedog-worker".to_string())
        .spawn(move || {
            let mut coordinator = AwakeCoordinator::new(
                initial_settings,
                WindowsProcessScanner,
                WindowsSleepPreventer::new(),
                WinHttpNotifier,
                SystemClock,
            );

            for cmd in rx {
                match cmd {
                    WorkerCommand::Poll { reply_mcp } => {
                        let snap = coordinator.poll();
                        if reply_mcp.is_none() {
                            poll_in_flight.store(false, Ordering::SeqCst);
                        }
                        if let Some((tx, settings_snapshot, message)) = reply_mcp {
                            let payload = McpStatusPayload::from_snapshot(&snap, &settings_snapshot);
                            let _ = tx.send(IpcResponse::ok(message, payload));
                        }
                        let _ = event_tx.send(WorkerEvent::Snapshot(snap));
                        unsafe {
                            PostMessageW(tray_hwnd_raw as HWND, WM_APP_WORKER_EVENT, 0, 0);
                        }
                    }
                    WorkerCommand::UpdateSettings {
                        settings,
                        stop_reason,
                        suppress_state_notification,
                        reply_interaction,
                        reply_mcp,
                    } => {
                        let device_name = settings.effective_device_name();
                        let allow_shutdown = settings.allow_remote_shutdown;
                        let settings_for_mcp = settings.clone();
                        let snap = coordinator.update_settings_with_options(
                            settings,
                            stop_reason.as_deref(),
                            suppress_state_notification,
                        );
                        if let Some((interaction, headline, _)) = reply_interaction {
                            let body = build_status_interaction_response(
                                &snap,
                                &device_name,
                                now_epoch_secs(),
                                allow_shutdown,
                                Some(&headline),
                            );
                            let _ = winhttp::respond_to_interaction(
                                &interaction.id,
                                &interaction.token,
                                &body,
                            );
                        }
                        if let Some((tx, message)) = reply_mcp {
                            let payload = McpStatusPayload::from_snapshot(&snap, &settings_for_mcp);
                            let _ = tx.send(IpcResponse::ok(message, payload));
                        }
                        let _ = event_tx.send(WorkerEvent::Snapshot(snap));
                        unsafe {
                            PostMessageW(tray_hwnd_raw as HWND, WM_APP_WORKER_EVENT, 0, 0);
                        }
                    }
                    WorkerCommand::SendTest {
                        target,
                        device_name,
                    } => {
                        let result =
                            coordinator.send_test_notification(Some(target), Some(&device_name));
                        let snap = coordinator.current_snapshot();
                        let _ = event_tx.send(WorkerEvent::TestResult {
                            result,
                            snapshot: snap,
                        });
                        unsafe {
                            PostMessageW(tray_hwnd_raw as HWND, WM_APP_WORKER_EVENT, 0, 0);
                        }
                    }
                    WorkerCommand::ReleaseSleep => {
                        coordinator.release_sleep();
                    }
                    WorkerCommand::Shutdown => {
                        coordinator.release_sleep();
                        break;
                    }
                }
            }
        })
        .expect("failed to spawn worker thread")
}

fn enqueue_poll(state: &TrayState) {
    if state
        .poll_in_flight
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_ok()
    {
        if state
            .worker_tx
            .send(WorkerCommand::Poll { reply_mcp: None })
            .is_err()
        {
            state.poll_in_flight.store(false, Ordering::SeqCst);
        }
    }
}

fn open_settings_window(state: &mut TrayState) {
    if state.settings_window.is_none() {
        state.settings_window = SettingsWindow::create(
            state.hwnd,
            WM_APP_UI_ACTION,
            state.ui_action_tx.clone(),
            state.active_icon,
            &state.current_settings,
            &state.current_snapshot,
            state.bot_state.clone(),
        );
    }
    if let Some(win) = &state.settings_window {
        win.show();
    }
}

unsafe extern "system" fn tray_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let state_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut TrayState;

    if let Some(state) = state_ptr.as_mut() {
        if state.taskbar_created_msg != 0 && msg == state.taskbar_created_msg {
            add_or_update_tray_icon(state, NIM_ADD);
            return 0;
        }

        match msg {
            WM_TIMER if wparam == POLL_TIMER_ID => {
                enqueue_poll(state);
                return 0;
            }
            WM_TRAY_CALLBACK => {
                let mouse_msg = (lparam & 0xFFFF) as u32;
                if mouse_msg == WM_LBUTTONDBLCLK {
                    open_settings_window(state);
                } else if mouse_msg == WM_RBUTTONUP {
                    show_tray_context_menu(state);
                }
                return 0;
            }
            WM_COMMAND => {
                let cmd_id = wparam & 0xFFFF;
                match cmd_id {
                    IDM_OPEN_SETTINGS => open_settings_window(state),
                    IDM_TOGGLE_SLEEP => {
                        let next = !state.current_settings.sleep_prevention_enabled;
                        apply_toggle_sleep(state, next);
                    }
                    IDM_TOGGLE_DISCORD => {
                        let next = !state.current_settings.discord_webhook_enabled;
                        apply_toggle_discord(state, next);
                    }
                    IDM_CHECK_NOW => enqueue_poll(state),
                    IDM_EXIT => {
                        PostQuitMessage(0);
                    }
                    _ => {}
                }
                return 0;
            }
            WM_APP_UI_ACTION => {
                while let Ok(action) = state.ui_action_rx.try_recv() {
                    handle_ui_action(state, action);
                }
                return 0;
            }
            WM_APP_WORKER_EVENT => {
                while let Ok(ev) = state.worker_event_rx.try_recv() {
                    match ev {
                        WorkerEvent::Snapshot(snap) => {
                            state.current_snapshot = snap.clone();
                            add_or_update_tray_icon(state, NIM_MODIFY);
                            if let Some(win) = &mut state.settings_window {
                                win.update_snapshot(&snap);
                            }
                        }
                        WorkerEvent::TestResult { result, snapshot } => {
                            state.current_snapshot = snapshot.clone();
                            add_or_update_tray_icon(state, NIM_MODIFY);
                            if let Some(win) = &mut state.settings_window {
                                win.update_snapshot(&snapshot);
                                if result.success {
                                    win.set_test_result(&format!(
                                        "送信成功 ({})",
                                        format_local_hms(now_epoch_secs())
                                    ));
                                } else {
                                    win.set_test_result(
                                        result
                                            .error_message
                                            .as_deref()
                                            .unwrap_or("送信に失敗しました。"),
                                    );
                                }
                            }
                        }
                    }
                }
                return 0;
            }
            WM_APP_BOT_SIGNAL => {
                while let Ok(sig) = state.bot_signal_rx.try_recv() {
                    match sig {
                        BotGatewaySignal::StateChanged(bot_state) => {
                            state.bot_state = bot_state.clone();
                            if let Some(win) = &mut state.settings_window {
                                win.update_bot_state(bot_state);
                            }
                        }
                        BotGatewaySignal::Interaction(interaction) => {
                            handle_bot_interaction(state, interaction);
                        }
                    }
                }
                return 0;
            }
            WM_APP_MCP_REQUEST => {
                while let Ok(env) = state.mcp_req_rx.try_recv() {
                    handle_mcp_request(state, env);
                }
                return 0;
            }
            WM_APP_SHOW_SETTINGS => {
                open_settings_window(state);
                return 0;
            }
            WM_QUERYENDSESSION | WM_ENDSESSION => {
                let _ = state.worker_tx.send(WorkerCommand::ReleaseSleep);
                return 1;
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                return 0;
            }
            _ => {}
        }
    }

    DefWindowProcW(hwnd, msg, wparam, lparam)
}

fn handle_mcp_request(state: &mut TrayState, env: McpIpcRequestEnvelope) {
    if !state.current_settings.mcp_enabled {
        let _ = env
            .reply_tx
            .send(IpcResponse::err("MCP サーバー連携は設定で無効になっています。"));
        return;
    }

    match env.request {
        IpcRequest::GetStatus => {
            let payload =
                McpStatusPayload::from_snapshot(&state.current_snapshot, &state.current_settings);
            let _ = env
                .reply_tx
                .send(IpcResponse::ok("現在のステータスを取得しました。", payload));
        }
        IpcRequest::SetSleepPrevention { enabled } => {
            state.current_settings.sleep_prevention_enabled = enabled;
            let _ = state.settings_store.save(&state.current_settings);
            if let Some(win) = &mut state.settings_window {
                win.load_settings(&state.current_settings);
            }
            let msg = if enabled {
                "スリープ防止をオンにしました。".to_string()
            } else {
                "スリープ防止をオフにしました。".to_string()
            };
            let _ = state.worker_tx.send(WorkerCommand::UpdateSettings {
                settings: state.current_settings.clone(),
                stop_reason: if enabled { None } else { Some(msg.clone()) },
                suppress_state_notification: false,
                reply_interaction: None,
                reply_mcp: Some((env.reply_tx, msg)),
            });
        }
        IpcRequest::SetDiscordNotification { enabled } => {
            state.current_settings.discord_webhook_enabled = enabled;
            let _ = state.settings_store.save(&state.current_settings);
            if let Some(win) = &mut state.settings_window {
                win.load_settings(&state.current_settings);
            }
            let msg = if enabled {
                "Discord 通知をオンにしました。".to_string()
            } else {
                "Discord 通知をオフにしました。".to_string()
            };
            let _ = state.worker_tx.send(WorkerCommand::UpdateSettings {
                settings: state.current_settings.clone(),
                stop_reason: None,
                suppress_state_notification: false,
                reply_interaction: None,
                reply_mcp: Some((env.reply_tx, msg)),
            });
        }
        IpcRequest::AddTargetProcess { process_name } => {
            let formatted = matcher::format_display_name(&process_name);
            let key = matcher::normalize_key(&formatted);
            if key.is_empty() {
                let _ = env
                    .reply_tx
                    .send(IpcResponse::err("有効なプロセス名を指定してください。"));
                return;
            }
            let already_exists = state
                .current_settings
                .target_processes
                .iter()
                .any(|p| matcher::normalize_key(p).eq_ignore_ascii_case(&key));
            if !already_exists {
                state.current_settings.target_processes.push(formatted.clone());
                state.current_settings = state.current_settings.normalized();
                let _ = state.settings_store.save(&state.current_settings);
                if let Some(win) = &mut state.settings_window {
                    win.load_settings(&state.current_settings);
                }
            }
            let msg = if already_exists {
                format!("{formatted} はすでに監視対象に登録されています。")
            } else {
                format!("{formatted} を監視対象に追加しました。")
            };
            let _ = state.worker_tx.send(WorkerCommand::UpdateSettings {
                settings: state.current_settings.clone(),
                stop_reason: None,
                suppress_state_notification: false,
                reply_interaction: None,
                reply_mcp: Some((env.reply_tx, msg)),
            });
        }
        IpcRequest::RemoveTargetProcess { process_name } => {
            let formatted = matcher::format_display_name(&process_name);
            let key = matcher::normalize_key(&formatted);
            let before = state.current_settings.target_processes.len();
            state
                .current_settings
                .target_processes
                .retain(|p| !matcher::normalize_key(p).eq_ignore_ascii_case(&key));
            let removed = state.current_settings.target_processes.len() < before;
            if removed {
                let _ = state.settings_store.save(&state.current_settings);
                if let Some(win) = &mut state.settings_window {
                    win.load_settings(&state.current_settings);
                }
            }
            let msg = if removed {
                format!("{formatted} を監視対象から削除しました。")
            } else {
                format!("{formatted} は監視対象に登録されていませんでした。")
            };
            let _ = state.worker_tx.send(WorkerCommand::UpdateSettings {
                settings: state.current_settings.clone(),
                stop_reason: None,
                suppress_state_notification: false,
                reply_interaction: None,
                reply_mcp: Some((env.reply_tx, msg)),
            });
        }
        IpcRequest::CheckNow => {
            let _ = state.worker_tx.send(WorkerCommand::Poll {
                reply_mcp: Some((
                    env.reply_tx,
                    state.current_settings.clone(),
                    "最新状態を再チェックしました。".to_string(),
                )),
            });
        }
    }
}

fn handle_bot_interaction(state: &mut TrayState, interaction: DiscordInteraction) {
    if !is_interaction_authorized(
        interaction.guild_id.as_deref(),
        &interaction.user_id,
        &state.current_settings.discord_allowed_guild_ids,
        &state.current_settings.discord_allowed_user_ids,
    ) {
        // Silently ignore operations from non-allowed servers, DMs, or non-allowed users.
        return;
    }

    let device_name = state.current_settings.effective_device_name();
    let allow_shutdown = state.current_settings.allow_remote_shutdown;

    match interaction.action {
        BotAction::Status => {
            let body = build_status_interaction_response(
                &state.current_snapshot,
                &device_name,
                now_epoch_secs(),
                allow_shutdown,
                None,
            );
            spawn_interaction_reply(interaction, body);
        }
        BotAction::SleepOff => {
            state.current_settings.sleep_prevention_enabled = false;
            let _ = state.settings_store.save(&state.current_settings);
            let headline = format!(
                "🛑 {} の操作によりスリープ防止をオフにしました",
                interaction.username
            );
            let _ = state.worker_tx.send(WorkerCommand::UpdateSettings {
                settings: state.current_settings.clone(),
                stop_reason: Some(headline.clone()),
                suppress_state_notification: true,
                reply_interaction: Some((interaction, headline, allow_shutdown)),
                reply_mcp: None,
            });
        }
        BotAction::SleepOn => {
            state.current_settings.sleep_prevention_enabled = true;
            let _ = state.settings_store.save(&state.current_settings);
            let headline = format!(
                "▶️ {} の操作によりスリープ防止をオンにしました",
                interaction.username
            );
            let _ = state.worker_tx.send(WorkerCommand::UpdateSettings {
                settings: state.current_settings.clone(),
                stop_reason: None,
                suppress_state_notification: true,
                reply_interaction: Some((interaction, headline, allow_shutdown)),
                reply_mcp: None,
            });
        }
        BotAction::ShutdownAsk => {
            if !allow_shutdown {
                let body = build_ephemeral_text_response(
                    "⛔ Discord からの PC シャットダウンは現在オフになっています。\nPC 側の AwakeDog 設定画面で「PC シャットダウンを許可する」を有効にしてください。",
                );
                spawn_interaction_reply(interaction, body);
            } else {
                let body = build_shutdown_prompt_response(&device_name);
                spawn_interaction_reply(interaction, body);
            }
        }
        BotAction::ShutdownConfirm => {
            if !allow_shutdown {
                let body = build_ephemeral_text_response(
                    "⛔ PC シャットダウンは設定で無効になっています。",
                );
                spawn_interaction_reply(interaction, body);
                return;
            }

            let actor = interaction.username.clone();
            let _ = thread::Builder::new()
                .name("awakedog-shutdown".to_string())
                .spawn(move || {
                    let body = match shutdown::schedule_shutdown(SHUTDOWN_DELAY_SECS) {
                        Ok(()) => build_shutdown_scheduled_response(
                            &device_name,
                            &actor,
                            SHUTDOWN_DELAY_SECS,
                        ),
                        Err(err) => build_ephemeral_text_response(&format!("⚠️ {err}")),
                    };
                    let _ = winhttp::respond_to_interaction(
                        &interaction.id,
                        &interaction.token,
                        &body,
                    );
                });
        }
        BotAction::ShutdownCancelPrompt => {
            let body = build_update_message_text_response("PC シャットダウンをキャンセルしました。");
            spawn_interaction_reply(interaction, body);
        }
        BotAction::ShutdownAbort => {
            let _ = thread::Builder::new()
                .name("awakedog-shutdown-abort".to_string())
                .spawn(move || {
                    let body = match shutdown::abort_shutdown() {
                        Ok(()) => build_ephemeral_text_response(
                            "✅ 予約中の PC シャットダウンを中止しました。",
                        ),
                        Err(err) => build_ephemeral_text_response(&format!("ℹ️ {err}")),
                    };
                    let _ = winhttp::respond_to_interaction(
                        &interaction.id,
                        &interaction.token,
                        &body,
                    );
                });
        }
    }
}

fn spawn_interaction_reply(interaction: DiscordInteraction, response_json: String) {
    let _ = thread::Builder::new()
        .name("awakedog-bot-reply".to_string())
        .spawn(move || {
            let _ = winhttp::respond_to_interaction(
                &interaction.id,
                &interaction.token,
                &response_json,
            );
        });
}

unsafe fn handle_ui_action(state: &mut TrayState, action: UiAction) {
    match action {
        UiAction::SaveSettings(mut new_settings) => {
            new_settings = new_settings.normalized();
            if let Err(err) = startup::set_enabled(new_settings.start_with_windows) {
                show_message(state.hwnd, "AwakeDog", &err, MB_OK | MB_ICONWARNING);
                new_settings.start_with_windows = startup::is_enabled();
            }

            if let Err(err) = state.settings_store.save(&new_settings) {
                show_message(state.hwnd, "AwakeDog", &err, MB_OK | MB_ICONWARNING);
                if let Some(win) = &state.settings_window {
                    win.set_save_feedback("保存に失敗しました");
                }
                return;
            }

            state.current_settings = new_settings.clone();
            SetTimer(
                state.hwnd,
                POLL_TIMER_ID,
                new_settings.poll_interval_seconds * 1_000,
                None,
            );

            sync_bot_runner(state);
            sync_mcp_server(state);

            let _ = state.worker_tx.send(WorkerCommand::UpdateSettings {
                settings: new_settings.clone(),
                stop_reason: None,
                suppress_state_notification: false,
                reply_interaction: None,
                reply_mcp: None,
            });

            if let Some(win) = &mut state.settings_window {
                win.load_settings(&new_settings);
                win.set_save_feedback(&format!(
                    "保存しました ({})",
                    format_local_hms(now_epoch_secs())
                ));
            }
        }
        UiAction::ToggleSleep(enabled) => apply_toggle_sleep(state, enabled),
        UiAction::ToggleDiscord(enabled) => apply_toggle_discord(state, enabled),
        UiAction::SendTest {
            target,
            device_name,
        } => {
            let _ = state.worker_tx.send(WorkerCommand::SendTest {
                target,
                device_name,
            });
        }
        UiAction::CheckNow => enqueue_poll(state),
        UiAction::OpenSettingsFolder => {
            if let Some(dir) = state.settings_store.path().parent() {
                let _ = std::fs::create_dir_all(dir);
                let verb = to_wide("open");
                let path = to_wide(&dir.to_string_lossy());
                ShellExecuteW(
                    state.hwnd,
                    verb.as_ptr(),
                    path.as_ptr(),
                    null(),
                    null(),
                    SW_SHOWNORMAL,
                );
            }
        }
    }
}

fn apply_toggle_sleep(state: &mut TrayState, enabled: bool) {
    state.current_settings.sleep_prevention_enabled = enabled;
    let _ = state.settings_store.save(&state.current_settings);
    let _ = state.worker_tx.send(WorkerCommand::UpdateSettings {
        settings: state.current_settings.clone(),
        stop_reason: None,
        suppress_state_notification: false,
        reply_interaction: None,
        reply_mcp: None,
    });
}

fn apply_toggle_discord(state: &mut TrayState, enabled: bool) {
    state.current_settings.discord_webhook_enabled = enabled;
    let _ = state.settings_store.save(&state.current_settings);
    let _ = state.worker_tx.send(WorkerCommand::UpdateSettings {
        settings: state.current_settings.clone(),
        stop_reason: None,
        suppress_state_notification: false,
        reply_interaction: None,
        reply_mcp: None,
    });
}

unsafe fn show_tray_context_menu(state: &TrayState) {
    let menu = CreatePopupMenu();
    if menu.is_null() {
        return;
    }

    let status_text = format_status_summary(&state.current_snapshot);
    let w_status = to_wide(&status_text);
    let w_open = to_wide("設定・ステータスを開く...");
    let w_sleep = to_wide("スリープ防止を有効にする");
    let w_discord = to_wide("Discord 通知を有効にする");
    let w_check = to_wide("今すぐチェック");
    let w_exit = to_wide("終了");

    AppendMenuW(menu, MF_STRING | MF_GRAYED, IDM_STATUS, w_status.as_ptr());
    AppendMenuW(menu, MF_SEPARATOR, 0, null());
    AppendMenuW(menu, MF_STRING, IDM_OPEN_SETTINGS, w_open.as_ptr());
    SetMenuDefaultItem(menu, IDM_OPEN_SETTINGS as u32, 0);
    AppendMenuW(menu, MF_SEPARATOR, 0, null());

    let sleep_flag = if state.current_snapshot.sleep_prevention_enabled {
        MF_CHECKED
    } else {
        MF_UNCHECKED
    };
    AppendMenuW(menu, MF_STRING | sleep_flag, IDM_TOGGLE_SLEEP, w_sleep.as_ptr());

    let discord_flag = if state.current_snapshot.discord_webhook_enabled {
        MF_CHECKED
    } else {
        MF_UNCHECKED
    };
    AppendMenuW(
        menu,
        MF_STRING | discord_flag,
        IDM_TOGGLE_DISCORD,
        w_discord.as_ptr(),
    );

    AppendMenuW(menu, MF_STRING, IDM_CHECK_NOW, w_check.as_ptr());
    AppendMenuW(menu, MF_SEPARATOR, 0, null());
    AppendMenuW(menu, MF_STRING, IDM_EXIT, w_exit.as_ptr());

    let mut pt = POINT { x: 0, y: 0 };
    GetCursorPos(&mut pt);
    SetForegroundWindow(state.hwnd);
    TrackPopupMenuEx(
        menu,
        TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RIGHTBUTTON,
        pt.x,
        pt.y,
        state.hwnd,
        null(),
    );
    DestroyMenu(menu);
}

fn format_status_summary(snapshot: &MonitorSnapshot) -> String {
    match snapshot.state {
        AwakeState::PreventingSleep => {
            let apps = snapshot
                .matched_processes
                .iter()
                .take(2)
                .cloned()
                .collect::<Vec<_>>()
                .join(", ");
            format!("🐕 スリープ防止中 ({apps})")
        }
        AwakeState::Idle => "👀 監視中（待機）".to_string(),
        AwakeState::Disabled => "💤 スリープ防止オフ".to_string(),
    }
}

unsafe fn add_or_update_tray_icon(state: &TrayState, action: u32) {
    let icon = match state.current_snapshot.state {
        AwakeState::PreventingSleep => state.active_icon,
        AwakeState::Idle => state.idle_icon,
        AwakeState::Disabled => state.disabled_icon,
    };

    let discord_flag = if state.current_snapshot.discord_webhook_enabled {
        "Discord:ON"
    } else {
        "Discord:OFF"
    };
    let tooltip = format!(
        "{} | {}",
        format_status_summary(&state.current_snapshot),
        discord_flag
    );

    let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
    nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = state.hwnd;
    nid.uID = TRAY_ICON_ID;
    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    nid.uCallbackMessage = WM_TRAY_CALLBACK;
    nid.hIcon = icon;

    let wide_tip = to_wide(&tooltip);
    let max_len = nid.szTip.len() - 1;
    let copy_len = (wide_tip.len().saturating_sub(1)).min(max_len);
    nid.szTip[..copy_len].copy_from_slice(&wide_tip[..copy_len]);
    nid.szTip[copy_len] = 0;

    Shell_NotifyIconW(action, &nid);
}

unsafe fn remove_tray_icon(hwnd: HWND) {
    let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
    nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = TRAY_ICON_ID;
    Shell_NotifyIconW(NIM_DELETE, &nid);
}
