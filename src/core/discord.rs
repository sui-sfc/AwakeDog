use std::time::Duration;

use serde::Serialize;

use crate::core::coordinator::{AwakeState, MonitorSnapshot};
use crate::core::time_fmt::{format_duration_ja, format_iso8601_utc, format_local_hms};

pub const BTN_SLEEP_OFF: &str = "awakedog:sleep_off";
pub const BTN_SLEEP_ON: &str = "awakedog:sleep_on";
pub const BTN_STATUS: &str = "awakedog:status";
pub const BTN_SHUTDOWN_ASK: &str = "awakedog:shutdown_ask";
pub const BTN_SHUTDOWN_CONFIRM: &str = "awakedog:shutdown_confirm";
pub const BTN_SHUTDOWN_CANCEL_PROMPT: &str = "awakedog:shutdown_cancel_prompt";
pub const BTN_SHUTDOWN_ABORT: &str = "awakedog:shutdown_abort";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiscordTarget {
    Webhook {
        url: String,
    },
    Bot {
        token: String,
        channel_id: String,
        sleep_prevention_enabled: bool,
        allow_remote_shutdown: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotificationKind {
    Heartbeat,
    PreventionStarted,
    PreventionStopped,
    Test,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotificationPayload {
    pub kind: NotificationKind,
    pub device_name: String,
    pub active_processes: Vec<String>,
    pub active_duration: Duration,
    pub prevent_display_sleep: bool,
    pub heartbeat_interval_minutes: u32,
    pub timestamp_epoch_secs: u64,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotificationResult {
    pub success: bool,
    pub error_message: Option<String>,
    pub status_code: Option<u16>,
}

impl NotificationResult {
    pub fn ok(status_code: u16) -> Self {
        Self {
            success: true,
            error_message: None,
            status_code: Some(status_code),
        }
    }

    pub fn err(message: impl Into<String>, status_code: Option<u16>) -> Self {
        Self {
            success: false,
            error_message: Some(message.into()),
            status_code,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedWebhookUrl {
    pub host: String,
    pub port: u16,
    pub path: String,
}

const ALLOWED_HOSTS: &[&str] = &[
    "discord.com",
    "www.discord.com",
    "canary.discord.com",
    "ptb.discord.com",
    "discordapp.com",
    "www.discordapp.com",
];

pub fn parse_webhook_url(raw: &str) -> Option<ParsedWebhookUrl> {
    let trimmed = raw.trim();
    let rest = trimmed.strip_prefix("https://")?;
    let slash_idx = rest.find('/')?;
    let host_port = &rest[..slash_idx];
    let path = &rest[slash_idx..];

    if host_port.is_empty() || path.contains(char::is_whitespace) {
        return None;
    }

    let (host, port) = if let Some((h, p)) = host_port.split_once(':') {
        let port = p.parse::<u16>().ok()?;
        (h, port)
    } else {
        (host_port, 443)
    };

    if !ALLOWED_HOSTS
        .iter()
        .any(|allowed| allowed.eq_ignore_ascii_case(host))
    {
        return None;
    }

    let lower_path = path.to_ascii_lowercase();
    if !lower_path.starts_with("/api/webhooks/") || path.len() <= "/api/webhooks/".len() {
        return None;
    }

    Some(ParsedWebhookUrl {
        host: host.to_ascii_lowercase(),
        port,
        path: path.to_string(),
    })
}

pub fn is_valid_webhook_url(raw: &str) -> bool {
    parse_webhook_url(raw).is_some()
}

pub fn normalize_bot_token(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("Bot ") {
        rest.trim().to_string()
    } else if let Some(rest) = trimmed.strip_prefix("bot ") {
        rest.trim().to_string()
    } else {
        trimmed.to_string()
    }
}

pub fn is_valid_bot_token(raw: &str) -> bool {
    let token = normalize_bot_token(raw);
    token.len() >= 20 && !token.chars().any(char::is_whitespace)
}

pub fn is_valid_snowflake(raw: &str) -> bool {
    let s = raw.trim();
    (15..=22).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit())
}

#[derive(Serialize)]
struct WebhookBody<'a> {
    username: &'a str,
    embeds: [WebhookEmbed; 1],
}

#[derive(Serialize)]
struct BotMessageBody {
    embeds: [WebhookEmbed; 1],
    components: Vec<ActionRow>,
}

#[derive(Serialize)]
pub struct WebhookEmbed {
    pub title: String,
    pub description: String,
    pub color: u32,
    pub fields: Vec<EmbedField>,
    pub timestamp: String,
    pub footer: EmbedFooter,
}

#[derive(Serialize)]
pub struct EmbedField {
    pub name: &'static str,
    pub value: String,
    pub inline: bool,
}

#[derive(Serialize)]
pub struct EmbedFooter {
    pub text: String,
}

#[derive(Serialize)]
pub struct ActionRow {
    #[serde(rename = "type")]
    pub kind: u8,
    pub components: Vec<ButtonComponent>,
}

#[derive(Serialize)]
pub struct ButtonComponent {
    #[serde(rename = "type")]
    pub kind: u8,
    pub style: u8,
    pub label: String,
    pub custom_id: String,
}

impl ButtonComponent {
    pub fn primary(label: &str, custom_id: &str) -> Self {
        Self::new(1, label, custom_id)
    }
    pub fn secondary(label: &str, custom_id: &str) -> Self {
        Self::new(2, label, custom_id)
    }
    pub fn success(label: &str, custom_id: &str) -> Self {
        Self::new(3, label, custom_id)
    }
    pub fn danger(label: &str, custom_id: &str) -> Self {
        Self::new(4, label, custom_id)
    }
    fn new(style: u8, label: &str, custom_id: &str) -> Self {
        Self {
            kind: 2,
            style,
            label: label.to_string(),
            custom_id: custom_id.to_string(),
        }
    }
}

pub fn build_control_action_row(
    sleep_prevention_enabled: bool,
    allow_remote_shutdown: bool,
) -> ActionRow {
    let mut buttons = Vec::new();
    if sleep_prevention_enabled {
        buttons.push(ButtonComponent::danger(
            "🛑 スリープ防止をオフ",
            BTN_SLEEP_OFF,
        ));
    } else {
        buttons.push(ButtonComponent::success(
            "▶️ スリープ防止をオン",
            BTN_SLEEP_ON,
        ));
    }
    buttons.push(ButtonComponent::secondary("📊 状態を確認", BTN_STATUS));
    if allow_remote_shutdown {
        buttons.push(ButtonComponent::danger(
            "⏻ PCシャットダウン",
            BTN_SHUTDOWN_ASK,
        ));
    }

    ActionRow {
        kind: 1,
        components: buttons,
    }
}

pub fn build_notification_embed(payload: &NotificationPayload) -> WebhookEmbed {
    let (title, description, color) = match payload.kind {
        NotificationKind::PreventionStarted => (
            "🐕 AwakeDog — スリープ防止を開始しました".to_string(),
            "監視対象アプリの起動を検知したため、PC のスリープを防止しています。".to_string(),
            0x3498DB,
        ),
        NotificationKind::PreventionStopped => (
            "💤 AwakeDog — スリープ防止を終了しました".to_string(),
            payload
                .reason
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or("スリープ防止を解除し、通常のスリープ設定に戻しました。")
                .to_string(),
            0x95A5A6,
        ),
        NotificationKind::Test => (
            "✅ AwakeDog — テスト通知".to_string(),
            "Discord との接続テストに成功しました。".to_string(),
            0xF1C40F,
        ),
        NotificationKind::Heartbeat => (
            "🐕 AwakeDog — 起動中レポート（スリープ防止中）".to_string(),
            "監視対象アプリが動作中のため、PC のスリープ防止を継続しています。".to_string(),
            0x2ECC71,
        ),
    };

    let apps_text = if payload.active_processes.is_empty() {
        "なし".to_string()
    } else {
        payload
            .active_processes
            .iter()
            .map(|p| format!("`{p}`"))
            .collect::<Vec<_>>()
            .join(", ")
    };

    let mode_text = if payload.prevent_display_sleep {
        "システム＋画面消灯を防止"
    } else {
        "システムのスリープを防止（画面は消灯可）"
    };

    let mut fields = vec![
        EmbedField {
            name: "PC",
            value: payload.device_name.clone(),
            inline: true,
        },
        EmbedField {
            name: "検出中のアプリ",
            value: apps_text,
            inline: true,
        },
    ];

    if matches!(
        payload.kind,
        NotificationKind::Heartbeat | NotificationKind::PreventionStopped
    ) {
        fields.push(EmbedField {
            name: "連続防止時間",
            value: format_duration_ja(payload.active_duration),
            inline: true,
        });
    }

    if matches!(
        payload.kind,
        NotificationKind::Heartbeat | NotificationKind::PreventionStarted
    ) {
        fields.push(EmbedField {
            name: "動作モード",
            value: mode_text.to_string(),
            inline: false,
        });
    }

    let footer_text = match payload.kind {
        NotificationKind::Heartbeat | NotificationKind::PreventionStarted => {
            format!(
                "AwakeDog • 次回定期通知: 約 {} 分後",
                payload.heartbeat_interval_minutes
            )
        }
        _ => "AwakeDog".to_string(),
    };

    WebhookEmbed {
        title,
        description,
        color,
        fields,
        timestamp: format_iso8601_utc(payload.timestamp_epoch_secs),
        footer: EmbedFooter { text: footer_text },
    }
}

pub fn build_status_embed(
    snapshot: &MonitorSnapshot,
    device_name: &str,
    now_epoch_secs: u64,
    headline_override: Option<&str>,
) -> WebhookEmbed {
    let (default_title, description, color) = match snapshot.state {
        AwakeState::PreventingSleep => (
            "🐕 AwakeDog — スリープ防止中",
            "監視対象アプリが動作中のため、PC のスリープを防止しています。",
            0x2ECC71,
        ),
        AwakeState::Idle => (
            "👀 AwakeDog — 待機中（監視中）",
            "現在、監視対象アプリは起動していません（通常の省電力設定）。",
            0x3498DB,
        ),
        AwakeState::Disabled => (
            "💤 AwakeDog — スリープ防止オフ（一時停止中）",
            "スリープ防止機能は現在オフになっています。",
            0x95A5A6,
        ),
    };

    let apps_text = if snapshot.matched_processes.is_empty() {
        "なし".to_string()
    } else {
        snapshot
            .matched_processes
            .iter()
            .map(|p| format!("`{p}`"))
            .collect::<Vec<_>>()
            .join(", ")
    };

    let next_notify = snapshot
        .next_notification_at_secs
        .map(format_local_hms)
        .unwrap_or_else(|| "予定なし".to_string());

    let fields = vec![
        EmbedField {
            name: "PC",
            value: device_name.to_string(),
            inline: true,
        },
        EmbedField {
            name: "検出中のアプリ",
            value: apps_text,
            inline: true,
        },
        EmbedField {
            name: "連続防止時間",
            value: format_duration_ja(snapshot.active_duration),
            inline: true,
        },
        EmbedField {
            name: "次回定期通知",
            value: next_notify,
            inline: true,
        },
    ];

    WebhookEmbed {
        title: headline_override.unwrap_or(default_title).to_string(),
        description: description.to_string(),
        color,
        fields,
        timestamp: format_iso8601_utc(now_epoch_secs),
        footer: EmbedFooter {
            text: "AwakeDog • ボタンまたは /awakedog で操作できます".to_string(),
        },
    }
}

pub fn build_request_body(payload: &NotificationPayload) -> String {
    let body = WebhookBody {
        username: "AwakeDog",
        embeds: [build_notification_embed(payload)],
    };
    serde_json::to_string(&body).unwrap_or_else(|_| "{}".to_string())
}

pub fn build_bot_message_body(
    payload: &NotificationPayload,
    sleep_prevention_enabled: bool,
    allow_remote_shutdown: bool,
) -> String {
    let body = BotMessageBody {
        embeds: [build_notification_embed(payload)],
        components: vec![build_control_action_row(
            sleep_prevention_enabled,
            allow_remote_shutdown,
        )],
    };
    serde_json::to_string(&body).unwrap_or_else(|_| "{}".to_string())
}

/// Builds the Discord global Slash Command JSON for `/awakedog`.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn build_slash_command_definition() -> String {
    serde_json::json!({
        "name": "awakedog",
        "description": "AwakeDog の状態確認やスリープ防止・シャットダウン操作を行います",
        "options": [
            {
                "type": 1,
                "name": "status",
                "description": "現在の状態（検出中のアプリ・連続防止時間など）を確認します"
            },
            {
                "type": 1,
                "name": "off",
                "description": "スリープ防止をオフ（一時停止）にします"
            },
            {
                "type": 1,
                "name": "on",
                "description": "スリープ防止をオン（再開）にします"
            },
            {
                "type": 1,
                "name": "shutdown",
                "description": "PC シャットダウンの確認メニューを表示します（設定で許可時のみ）"
            },
            {
                "type": 1,
                "name": "cancel-shutdown",
                "description": "予約中の PC シャットダウンを中止します"
            }
        ]
    })
    .to_string()
}

pub fn interpret_http_status(status: u16, response_body: &str) -> NotificationResult {
    if (200..300).contains(&status) {
        return NotificationResult::ok(status);
    }

    if status == 401 {
        return NotificationResult::err(
            "Discord 認証エラー (HTTP 401)。Bot Token を確認してください。",
            Some(status),
        );
    }

    if status == 403 {
        return NotificationResult::err(
            "Discord 権限エラー (HTTP 403)。Bot にチャンネル送信権限があるか確認してください。",
            Some(status),
        );
    }

    if status == 429 {
        return NotificationResult::err(
            "Discord のレート制限 (HTTP 429) に達しました。送信間隔を広げてください。",
            Some(status),
        );
    }

    let trimmed = response_body.trim();
    let snippet: String = trimmed.chars().take(160).collect();
    if snippet.is_empty() {
        NotificationResult::err(
            format!("Discord 送信に失敗しました (HTTP {status})。"),
            Some(status),
        )
    } else {
        NotificationResult::err(
            format!("Discord 送信に失敗しました (HTTP {status}): {snippet}"),
            Some(status),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_discord_webhook_urls() {
        assert!(is_valid_webhook_url(
            "https://discord.com/api/webhooks/12345/token"
        ));
        assert!(is_valid_webhook_url(
            "https://canary.discord.com/api/webhooks/12345/token"
        ));
        assert!(!is_valid_webhook_url(
            "http://discord.com/api/webhooks/12345/token"
        ));
        assert!(!is_valid_webhook_url("https://example.com/api/webhooks/1/2"));
    }

    #[test]
    fn validates_bot_token_and_snowflake() {
        assert!(is_valid_bot_token(
            "Bot MTIzNDU2Nzg5MDEyMzQ1Njc4.abcdef.1234567890"
        ));
        assert_eq!(
            normalize_bot_token("Bot abcdefghijklmnopqrst"),
            "abcdefghijklmnopqrst"
        );
        assert!(!is_valid_bot_token("short"));
        assert!(!is_valid_bot_token("has space inside token 1234567890"));

        assert!(is_valid_snowflake("123456789012345678"));
        assert!(!is_valid_snowflake("12345"));
        assert!(!is_valid_snowflake("12345678901234567a"));
    }

    #[test]
    fn builds_bot_message_with_interactive_buttons() {
        let payload = NotificationPayload {
            kind: NotificationKind::Heartbeat,
            device_name: "MyGamingPC".into(),
            active_processes: vec!["blender.exe".into()],
            active_duration: Duration::from_secs(95 * 60),
            prevent_display_sleep: false,
            heartbeat_interval_minutes: 30,
            timestamp_epoch_secs: 1_795_947_330,
            reason: None,
        };

        let body = build_bot_message_body(&payload, true, true);
        let parsed: serde_json::Value = serde_json::from_str(&body).expect("valid JSON");

        let buttons = parsed["components"][0]["components"].as_array().unwrap();
        assert_eq!(buttons.len(), 3);
        assert_eq!(buttons[0]["custom_id"], BTN_SLEEP_OFF);
        assert_eq!(buttons[1]["custom_id"], BTN_STATUS);
        assert_eq!(buttons[2]["custom_id"], BTN_SHUTDOWN_ASK);

        // When shutdown is disallowed, shutdown button is omitted
        let body_no_shutdown = build_bot_message_body(&payload, false, false);
        let parsed2: serde_json::Value = serde_json::from_str(&body_no_shutdown).unwrap();
        let buttons2 = parsed2["components"][0]["components"].as_array().unwrap();
        assert_eq!(buttons2.len(), 2);
        assert_eq!(buttons2[0]["custom_id"], BTN_SLEEP_ON);
    }

    #[test]
    fn builds_slash_command_definition() {
        let json = build_slash_command_definition();
        let parsed: serde_json::Value = serde_json::from_str(&json).expect("valid JSON");
        assert_eq!(parsed["name"], "awakedog");
        let opts = parsed["options"].as_array().unwrap();
        assert_eq!(opts.len(), 5);
    }

    #[test]
    fn builds_webhook_body_and_interprets_http_statuses() {
        let payload = NotificationPayload {
            kind: NotificationKind::Heartbeat,
            device_name: "TestPC".into(),
            active_processes: vec!["obs64.exe".into()],
            active_duration: Duration::from_secs(125),
            prevent_display_sleep: true,
            heartbeat_interval_minutes: 15,
            timestamp_epoch_secs: 1_795_947_330,
            reason: None,
        };
        let body = build_request_body(&payload);
        let parsed: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(parsed["username"], "AwakeDog");
        assert!(parsed["embeds"][0]["title"]
            .as_str()
            .unwrap()
            .contains("起動中レポート"));

        assert!(interpret_http_status(204, "").success);
        assert!(!interpret_http_status(401, "").success);
        assert!(!interpret_http_status(403, "").success);
        assert!(!interpret_http_status(429, "").success);
        assert!(interpret_http_status(404, "Unknown").error_message.unwrap().contains("Unknown"));
    }
}
