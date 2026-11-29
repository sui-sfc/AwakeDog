use std::ffi::c_void;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::GetLastError;
use windows_sys::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable,
    WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
    WinHttpSetTimeouts, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
    WINHTTP_FLAG_SECURE, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
};

use crate::core::coordinator::WebhookNotifier;
use crate::core::discord::{
    build_request_body, interpret_http_status, parse_webhook_url, NotificationPayload,
    NotificationResult,
};
use crate::platform::win_util::to_wide;

#[derive(Debug, Default, Clone, Copy)]
pub struct WinHttpNotifier;

struct WinHttpHandle(*mut c_void);

impl Drop for WinHttpHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                WinHttpCloseHandle(self.0);
            }
        }
    }
}

impl WebhookNotifier for WinHttpNotifier {
    fn send(&self, webhook_url: &str, payload: &NotificationPayload) -> NotificationResult {
        let Some(parsed) = parse_webhook_url(webhook_url) else {
            return NotificationResult::err("Discord Webhook URL の形式が正しくありません。", None);
        };

        let json_body = build_request_body(payload);
        let body_bytes = json_body.as_bytes();

        let user_agent = to_wide("AwakeDog/1.0");
        let host_w = to_wide(&parsed.host);
        let path_w = to_wide(&parsed.path);
        let verb_w = to_wide("POST");
        let headers_w = to_wide("Content-Type: application/json; charset=utf-8\r\n");

        unsafe {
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
                return NotificationResult::err(
                    format!("WinHTTP の初期化に失敗しました (code {})。", GetLastError()),
                    None,
                );
            }
            let _session_guard = WinHttpHandle(session);

            let _ = WinHttpSetTimeouts(session, 5_000, 10_000, 10_000, 15_000);

            let connect = WinHttpConnect(session, host_w.as_ptr(), parsed.port, 0);
            if connect.is_null() {
                return NotificationResult::err(
                    format!("Discord への接続準備に失敗しました (code {})。", GetLastError()),
                    None,
                );
            }
            let _connect_guard = WinHttpHandle(connect);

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
                return NotificationResult::err(
                    format!("HTTP リクエストの作成に失敗しました (code {})。", GetLastError()),
                    None,
                );
            }
            let _request_guard = WinHttpHandle(request);

            let sent = WinHttpSendRequest(
                request,
                headers_w.as_ptr(),
                (headers_w.len() - 1) as u32,
                body_bytes.as_ptr() as *mut c_void,
                body_bytes.len() as u32,
                body_bytes.len() as u32,
                0,
            );
            if sent == 0 {
                return NotificationResult::err(
                    format!("Discord Webhook への送信に失敗しました (WinHTTP error {})。", GetLastError()),
                    None,
                );
            }

            if WinHttpReceiveResponse(request, null_mut()) == 0 {
                return NotificationResult::err(
                    format!("Discord からの応答受信に失敗しました (WinHTTP error {})。", GetLastError()),
                    None,
                );
            }

            let mut status_code: u32 = 0;
            let mut status_size: u32 = std::mem::size_of::<u32>() as u32;
            let queried = WinHttpQueryHeaders(
                request,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                null(),
                (&mut status_code as *mut u32) as *mut c_void,
                &mut status_size,
                null_mut(),
            );
            if queried == 0 {
                return NotificationResult::err(
                    format!("HTTP ステータスの取得に失敗しました (code {})。", GetLastError()),
                    None,
                );
            }

            let mut response_bytes = Vec::new();
            if !(200..300).contains(&status_code) {
                loop {
                    let mut available: u32 = 0;
                    if WinHttpQueryDataAvailable(request, &mut available) == 0 || available == 0 {
                        break;
                    }
                    let to_read = available.min(4096 - response_bytes.len().min(4096) as u32);
                    if to_read == 0 {
                        break;
                    }
                    let mut chunk = vec![0u8; to_read as usize];
                    let mut read: u32 = 0;
                    if WinHttpReadData(
                        request,
                        chunk.as_mut_ptr() as *mut c_void,
                        to_read,
                        &mut read,
                    ) == 0
                        || read == 0
                    {
                        break;
                    }
                    response_bytes.extend_from_slice(&chunk[..read as usize]);
                    if response_bytes.len() >= 4096 {
                        break;
                    }
                }
            }

            let response_text = String::from_utf8_lossy(&response_bytes);
            interpret_http_status(status_code as u16, &response_text)
        }
    }
}
