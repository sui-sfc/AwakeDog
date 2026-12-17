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
    build_bot_message_body, build_request_body, build_slash_command_definition,
    interpret_http_status, is_valid_bot_token, is_valid_snowflake, normalize_bot_token,
    parse_webhook_url, DiscordTarget, NotificationPayload, NotificationResult,
};
use crate::platform::win_util::to_wide;

const DISCORD_API_HOST: &str = "discord.com";
const DISCORD_API_PORT: u16 = 443;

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
    fn send(&self, target: &DiscordTarget, payload: &NotificationPayload) -> NotificationResult {
        match target {
            DiscordTarget::Webhook { url } => {
                let Some(parsed) = parse_webhook_url(url) else {
                    return NotificationResult::err(
                        "Discord Webhook URL の形式が正しくありません。",
                        None,
                    );
                };
                let json_body = build_request_body(payload);
                match post_json(&parsed.host, parsed.port, &parsed.path, None, &json_body) {
                    Ok((status, resp)) => interpret_http_status(status, &resp),
                    Err(msg) => NotificationResult::err(msg, None),
                }
            }
            DiscordTarget::Bot {
                token,
                channel_id,
                sleep_prevention_enabled,
                allow_remote_shutdown,
            } => {
                if !is_valid_bot_token(token) {
                    return NotificationResult::err("Discord Bot Token が正しくありません。", None);
                }
                if !is_valid_snowflake(channel_id) {
                    return NotificationResult::err(
                        "Discord チャンネル ID（数字 15〜22 桁）が正しくありません。",
                        None,
                    );
                }

                let normalized_token = normalize_bot_token(token);
                let auth = format!("Bot {normalized_token}");
                let path = format!("/api/v10/channels/{}/messages", channel_id.trim());
                let json_body = build_bot_message_body(
                    payload,
                    *sleep_prevention_enabled,
                    *allow_remote_shutdown,
                );

                match post_json(
                    DISCORD_API_HOST,
                    DISCORD_API_PORT,
                    &path,
                    Some(&auth),
                    &json_body,
                ) {
                    Ok((status, resp)) => interpret_http_status(status, &resp),
                    Err(msg) => NotificationResult::err(msg, None),
                }
            }
        }
    }
}

pub fn register_guild_slash_command(
    bot_token: &str,
    application_id: &str,
    guild_id: &str,
) -> Result<(), String> {
    if !is_valid_bot_token(bot_token)
        || !is_valid_snowflake(application_id)
        || !is_valid_snowflake(guild_id)
    {
        return Err("Bot Token / Application ID / サーバー ID が不正です。".to_string());
    }

    let auth = format!("Bot {}", normalize_bot_token(bot_token));
    let path = format!(
        "/api/v10/applications/{}/guilds/{}/commands",
        application_id.trim(),
        guild_id.trim()
    );
    let body = build_slash_command_definition();

    let (status, resp) = post_json(DISCORD_API_HOST, DISCORD_API_PORT, &path, Some(&auth), &body)?;
    if (200..300).contains(&status) {
        Ok(())
    } else {
        Err(format!(
            "スラッシュコマンド登録失敗 (HTTP {status}): {}",
            resp.chars().take(120).collect::<String>()
        ))
    }
}

pub fn respond_to_interaction(
    interaction_id: &str,
    interaction_token: &str,
    response_json: &str,
) -> Result<(), String> {
    let path = format!("/api/v10/interactions/{interaction_id}/{interaction_token}/callback");
    let (status, resp) = post_json(
        DISCORD_API_HOST,
        DISCORD_API_PORT,
        &path,
        None,
        response_json,
    )?;
    if (200..300).contains(&status) {
        Ok(())
    } else {
        Err(format!(
            "インタラクション応答失敗 (HTTP {status}): {}",
            resp.chars().take(120).collect::<String>()
        ))
    }
}

pub fn post_json(
    host: &str,
    port: u16,
    path: &str,
    authorization_header: Option<&str>,
    json_body: &str,
) -> Result<(u16, String), String> {
    let body_bytes = json_body.as_bytes();
    let user_agent = to_wide("AwakeDog/1.1");
    let host_w = to_wide(host);
    let path_w = to_wide(path);
    let verb_w = to_wide("POST");

    let mut headers = String::from("Content-Type: application/json; charset=utf-8\r\n");
    if let Some(auth) = authorization_header {
        headers.push_str("Authorization: ");
        headers.push_str(auth);
        headers.push_str("\r\n");
    }
    let headers_w = to_wide(&headers);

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
            return Err(format!(
                "WinHTTP の初期化に失敗しました (code {})。",
                GetLastError()
            ));
        }
        let _session_guard = WinHttpHandle(session);

        let _ = WinHttpSetTimeouts(session, 5_000, 10_000, 10_000, 15_000);

        let connect = WinHttpConnect(session, host_w.as_ptr(), port, 0);
        if connect.is_null() {
            return Err(format!(
                "Discord への接続準備に失敗しました (code {})。",
                GetLastError()
            ));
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
            return Err(format!(
                "HTTP リクエストの作成に失敗しました (code {})。",
                GetLastError()
            ));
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
            return Err(format!(
                "Discord への送信に失敗しました (WinHTTP error {})。",
                GetLastError()
            ));
        }

        if WinHttpReceiveResponse(request, null_mut()) == 0 {
            return Err(format!(
                "Discord からの応答受信に失敗しました (WinHTTP error {})。",
                GetLastError()
            ));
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
            return Err(format!(
                "HTTP ステータスの取得に失敗しました (code {})。",
                GetLastError()
            ));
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

        Ok((
            status_code as u16,
            String::from_utf8_lossy(&response_bytes).into_owned(),
        ))
    }
}
