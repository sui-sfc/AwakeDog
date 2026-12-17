use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use windows_sys::Win32::Foundation::{GetLastError, HWND};
use windows_sys::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpReceiveResponse,
    WinHttpSendRequest, WinHttpSetOption, WinHttpSetTimeouts, WinHttpWebSocketCompleteUpgrade,
    WinHttpWebSocketReceive, WinHttpWebSocketSend, WinHttpWebSocketShutdown,
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_ACCESS_TYPE_DEFAULT_PROXY, WINHTTP_FLAG_SECURE,
    WINHTTP_OPTION_UPGRADE_TO_WEB_SOCKET, WINHTTP_WEB_SOCKET_CLOSE_BUFFER_TYPE,
    WINHTTP_WEB_SOCKET_SUCCESS_CLOSE_STATUS, WINHTTP_WEB_SOCKET_UTF8_FRAGMENT_BUFFER_TYPE,
    WINHTTP_WEB_SOCKET_UTF8_MESSAGE_BUFFER_TYPE,
};
use windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::core::bot_protocol::{
    build_heartbeat_payload, build_identify_payload, parse_gateway_message, DiscordInteraction,
    GatewayEvent,
};
use crate::core::discord::normalize_bot_token;
use crate::platform::win_util::to_wide;
use crate::platform::winhttp;

const GATEWAY_HOST: &str = "gateway.discord.gg";
const GATEWAY_PORT: u16 = 443;
const GATEWAY_PATH: &str = "/?v=10&encoding=json";
const MAX_FRAME_BYTES: usize = 2 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BotConnectionState {
    Inactive,
    Connecting,
    Connected(String),
    Error(String),
}

#[derive(Debug, Clone)]
pub enum BotGatewaySignal {
    StateChanged(BotConnectionState),
    Interaction(DiscordInteraction),
}

pub struct DiscordBotRunner {
    token: String,
    allowed_guild_ids: Vec<String>,
    stop_flag: Arc<AtomicBool>,
    active_ws: Arc<AtomicIsize>,
    handle: Option<JoinHandle<()>>,
}

impl DiscordBotRunner {
    pub fn start(
        raw_token: &str,
        allowed_guild_ids: Vec<String>,
        tray_hwnd: HWND,
        notify_msg: u32,
        signal_tx: Sender<BotGatewaySignal>,
    ) -> Self {
        let token = normalize_bot_token(raw_token);
        let stop_flag = Arc::new(AtomicBool::new(false));
        let active_ws = Arc::new(AtomicIsize::new(0));

        let t_token = token.clone();
        let t_guilds = allowed_guild_ids.clone();
        let t_stop = Arc::clone(&stop_flag);
        let t_ws = Arc::clone(&active_ws);
        let hwnd_raw = tray_hwnd as isize;

        let handle = thread::Builder::new()
            .name("awakedog-bot-gw".to_string())
            .spawn(move || {
                gateway_loop(
                    &t_token,
                    &t_guilds,
                    hwnd_raw,
                    notify_msg,
                    &signal_tx,
                    &t_stop,
                    &t_ws,
                );
            })
            .expect("failed to spawn Discord Bot gateway thread");

        Self {
            token,
            allowed_guild_ids,
            stop_flag,
            active_ws,
            handle: Some(handle),
        }
    }

    pub fn token(&self) -> &str {
        &self.token
    }

    pub fn allowed_guild_ids(&self) -> &[String] {
        &self.allowed_guild_ids
    }

    pub fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::SeqCst);
        let ws_raw = self.active_ws.load(Ordering::SeqCst);
        if ws_raw != 0 {
            unsafe {
                let _ = WinHttpWebSocketShutdown(
                    ws_raw as *mut c_void,
                    WINHTTP_WEB_SOCKET_SUCCESS_CLOSE_STATUS as u16,
                    null(),
                    0,
                );
            }
        }
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for DiscordBotRunner {
    fn drop(&mut self) {
        self.stop();
    }
}

fn emit_signal(
    hwnd_raw: isize,
    notify_msg: u32,
    tx: &Sender<BotGatewaySignal>,
    signal: BotGatewaySignal,
) {
    let _ = tx.send(signal);
    unsafe {
        PostMessageW(hwnd_raw as HWND, notify_msg, 0, 0);
    }
}

fn gateway_loop(
    token: &str,
    allowed_guild_ids: &[String],
    hwnd_raw: isize,
    notify_msg: u32,
    signal_tx: &Sender<BotGatewaySignal>,
    stop_flag: &Arc<AtomicBool>,
    active_ws: &Arc<AtomicIsize>,
) {
    let mut backoff_secs: u64 = 3;
    let mut commands_registered = false;

    while !stop_flag.load(Ordering::SeqCst) {
        emit_signal(
            hwnd_raw,
            notify_msg,
            signal_tx,
            BotGatewaySignal::StateChanged(BotConnectionState::Connecting),
        );

        match run_single_session(
            token,
            allowed_guild_ids,
            hwnd_raw,
            notify_msg,
            signal_tx,
            stop_flag,
            active_ws,
            &mut commands_registered,
        ) {
            Ok(()) => {
                backoff_secs = 3;
            }
            Err(err) => {
                if !stop_flag.load(Ordering::SeqCst) {
                    emit_signal(
                        hwnd_raw,
                        notify_msg,
                        signal_tx,
                        BotGatewaySignal::StateChanged(BotConnectionState::Error(err)),
                    );
                }
            }
        }

        if stop_flag.load(Ordering::SeqCst) {
            break;
        }

        // Sleep with interruptible 250ms ticks before reconnecting.
        let ticks = backoff_secs * 4;
        for _ in 0..ticks {
            if stop_flag.load(Ordering::SeqCst) {
                break;
            }
            thread::sleep(Duration::from_millis(250));
        }
        backoff_secs = (backoff_secs * 2).min(30);
    }

    emit_signal(
        hwnd_raw,
        notify_msg,
        signal_tx,
        BotGatewaySignal::StateChanged(BotConnectionState::Inactive),
    );
}

struct HandleGuard(*mut c_void);

impl Drop for HandleGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                WinHttpCloseHandle(self.0);
            }
        }
    }
}

fn run_single_session(
    token: &str,
    allowed_guild_ids: &[String],
    hwnd_raw: isize,
    notify_msg: u32,
    signal_tx: &Sender<BotGatewaySignal>,
    stop_flag: &Arc<AtomicBool>,
    active_ws: &Arc<AtomicIsize>,
    commands_registered: &mut bool,
) -> Result<(), String> {
    let user_agent = to_wide("AwakeDog/1.1");
    let host_w = to_wide(GATEWAY_HOST);
    let path_w = to_wide(GATEWAY_PATH);
    let verb_w = to_wide("GET");

    let (_session, _connect, ws) = unsafe {
        let mut session = WinHttpOpen(
            user_agent.as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            null(),
            null(),
            0,
        );
        if session.is_null() {
            session = WinHttpOpen(
                user_agent.as_ptr(),
                WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
                null(),
                null(),
                0,
            );
        }
        if session.is_null() {
            return Err(format!(
                "WinHTTP 初期化失敗 (code {})",
                GetLastError()
            ));
        }
        let session_guard = HandleGuard(session);
        let _ = WinHttpSetTimeouts(session, 5_000, 10_000, 10_000, 0);

        let connect = WinHttpConnect(session, host_w.as_ptr(), GATEWAY_PORT, 0);
        if connect.is_null() {
            return Err(format!("Gateway 接続失敗 (code {})", GetLastError()));
        }
        let connect_guard = HandleGuard(connect);

        let request = WinHttpOpenRequest(
            connect,
            verb_w.as_ptr(),
            path_w.as_ptr(),
            null(),
            null(),
            null(),
            WINHTTP_FLAG_SECURE,
        );
        if request.is_null() {
            return Err(format!(
                "WebSocket リクエスト作成失敗 (code {})",
                GetLastError()
            ));
        }
        let request_guard = HandleGuard(request);

        if WinHttpSetOption(
            request,
            WINHTTP_OPTION_UPGRADE_TO_WEB_SOCKET,
            null(),
            0,
        ) == 0
        {
            return Err(format!(
                "WebSocket アップグレード設定失敗 (code {})",
                GetLastError()
            ));
        }

        if WinHttpSendRequest(request, null(), 0, null_mut(), 0, 0, 0) == 0 {
            return Err(format!(
                "Gateway ハンドシェイク送信失敗 (code {})",
                GetLastError()
            ));
        }

        if WinHttpReceiveResponse(request, null_mut()) == 0 {
            return Err(format!(
                "Gateway ハンドシェイク応答失敗 (code {})",
                GetLastError()
            ));
        }

        let ws = WinHttpWebSocketCompleteUpgrade(request, 0);
        if ws.is_null() {
            return Err(format!(
                "WebSocket 接続確立失敗 (code {})",
                GetLastError()
            ));
        }

        drop(request_guard);
        (session_guard, connect_guard, HandleGuard(ws))
    };

    let ws_raw = ws.0 as isize;
    active_ws.store(ws_raw, Ordering::SeqCst);

    let session_stop = Arc::new(AtomicBool::new(false));
    let seq_num = Arc::new(AtomicU64::new(0));
    let has_seq = Arc::new(AtomicBool::new(false));
    let mut heartbeat_handle: Option<JoinHandle<()>> = None;

    let result = loop {
        if stop_flag.load(Ordering::SeqCst) {
            break Ok(());
        }

        let frame_text = match receive_utf8_message(ws.0) {
            Ok(Some(text)) => text,
            Ok(None) => break Ok(()),
            Err(err) => break Err(err),
        };

        let Some(parsed) = parse_gateway_message(&frame_text) else {
            continue;
        };

        if let Some(s) = parsed.sequence {
            seq_num.store(s, Ordering::SeqCst);
            has_seq.store(true, Ordering::SeqCst);
        }

        match parsed.event {
            GatewayEvent::Hello {
                heartbeat_interval_ms,
            } => {
                // Start heartbeat thread for this session.
                if heartbeat_handle.is_none() {
                    let hb_stop = Arc::clone(&session_stop);
                    let global_stop = Arc::clone(stop_flag);
                    let hb_seq = Arc::clone(&seq_num);
                    let hb_has_seq = Arc::clone(&has_seq);
                    let interval_ms = heartbeat_interval_ms.clamp(5_000, 120_000);

                    heartbeat_handle = thread::Builder::new()
                        .name("awakedog-bot-hb".to_string())
                        .spawn(move || {
                            let mut elapsed_ms: u64 = 0;
                            while !hb_stop.load(Ordering::SeqCst)
                                && !global_stop.load(Ordering::SeqCst)
                            {
                                thread::sleep(Duration::from_millis(250));
                                elapsed_ms += 250;
                                if elapsed_ms >= interval_ms {
                                    elapsed_ms = 0;
                                    let seq = if hb_has_seq.load(Ordering::SeqCst) {
                                        Some(hb_seq.load(Ordering::SeqCst))
                                    } else {
                                        None
                                    };
                                    let payload = build_heartbeat_payload(seq);
                                    if send_utf8_message(ws_raw as *mut c_void, &payload).is_err() {
                                        break;
                                    }
                                }
                            }
                        })
                        .ok();
                }

                let identify = build_identify_payload(token);
                if let Err(err) = send_utf8_message(ws.0, &identify) {
                    break Err(err);
                }
            }
            GatewayEvent::HeartbeatRequest => {
                let seq = if has_seq.load(Ordering::SeqCst) {
                    Some(seq_num.load(Ordering::SeqCst))
                } else {
                    None
                };
                let payload = build_heartbeat_payload(seq);
                if let Err(err) = send_utf8_message(ws.0, &payload) {
                    break Err(err);
                }
            }
            GatewayEvent::Ready {
                application_id,
                bot_username,
                ..
            } => {
                if !*commands_registered && !application_id.is_empty() && !allowed_guild_ids.is_empty() {
                    let reg_token = token.to_string();
                    let reg_app_id = application_id.clone();
                    let reg_guilds = allowed_guild_ids.to_vec();
                    let _ = thread::Builder::new()
                        .name("awakedog-slash-reg".to_string())
                        .spawn(move || {
                            for guild_id in reg_guilds {
                                let _ = winhttp::register_guild_slash_command(
                                    &reg_token,
                                    &reg_app_id,
                                    &guild_id,
                                );
                            }
                        });
                    *commands_registered = true;
                }

                emit_signal(
                    hwnd_raw,
                    notify_msg,
                    signal_tx,
                    BotGatewaySignal::StateChanged(BotConnectionState::Connected(bot_username)),
                );
            }
            GatewayEvent::Interaction(interaction) => {
                emit_signal(
                    hwnd_raw,
                    notify_msg,
                    signal_tx,
                    BotGatewaySignal::Interaction(interaction),
                );
            }
            GatewayEvent::Reconnect => {
                break Ok(());
            }
            GatewayEvent::InvalidSession { .. } => {
                break Err("Discord セッションが無効になりました（再接続します）。".to_string());
            }
            GatewayEvent::HeartbeatAck | GatewayEvent::Other => {}
        }
    };

    session_stop.store(true, Ordering::SeqCst);
    active_ws.store(0, Ordering::SeqCst);

    unsafe {
        let _ = WinHttpWebSocketShutdown(
            ws.0,
            WINHTTP_WEB_SOCKET_SUCCESS_CLOSE_STATUS as u16,
            null(),
            0,
        );
    }

    if let Some(hb) = heartbeat_handle {
        let _ = hb.join();
    }

    result
}

fn send_utf8_message(ws: *mut c_void, text: &str) -> Result<(), String> {
    let bytes = text.as_bytes();
    let err = unsafe {
        WinHttpWebSocketSend(
            ws,
            WINHTTP_WEB_SOCKET_UTF8_MESSAGE_BUFFER_TYPE,
            bytes.as_ptr() as *const c_void,
            bytes.len() as u32,
        )
    };
    if err == 0 {
        Ok(())
    } else {
        Err(format!("WebSocket 送信エラー (code {err})"))
    }
}

fn receive_utf8_message(ws: *mut c_void) -> Result<Option<String>, String> {
    let mut full = Vec::new();
    let mut chunk = [0u8; 8192];

    loop {
        let mut bytes_read: u32 = 0;
        let mut buf_type: i32 = 0;

        let err = unsafe {
            WinHttpWebSocketReceive(
                ws,
                chunk.as_mut_ptr() as *mut c_void,
                chunk.len() as u32,
                &mut bytes_read,
                &mut buf_type,
            )
        };

        if err != 0 {
            return Err(format!("WebSocket 受信エラー (code {err})"));
        }

        if buf_type == WINHTTP_WEB_SOCKET_CLOSE_BUFFER_TYPE {
            return Ok(None);
        }

        if bytes_read > 0 {
            if full.len() + (bytes_read as usize) > MAX_FRAME_BYTES {
                return Err("受信メッセージが上限サイズを超えました。".to_string());
            }
            full.extend_from_slice(&chunk[..bytes_read as usize]);
        }

        if buf_type == WINHTTP_WEB_SOCKET_UTF8_MESSAGE_BUFFER_TYPE {
            return Ok(Some(String::from_utf8_lossy(&full).into_owned()));
        }

        if buf_type != WINHTTP_WEB_SOCKET_UTF8_FRAGMENT_BUFFER_TYPE {
            // Skip non-UTF8 frames safely.
            full.clear();
        }
    }
}
