use std::time::Duration;

use serde::Serialize;

use crate::core::time_fmt::{format_duration_ja, format_iso8601_utc};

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

    if !ALLOWED_HOSTS.iter().any(|allowed| allowed.eq_ignore_ascii_case(host)) {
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

#[derive(Serialize)]
struct WebhookBody<'a> {
    username: &'a str,
    embeds: [WebhookEmbed; 1],
}

#[derive(Serialize)]
struct WebhookEmbed {
    title: String,
    description: String,
    color: u32,
    fields: Vec<EmbedField>,
    timestamp: String,
    footer: EmbedFooter,
}

#[derive(Serialize)]
struct EmbedField {
    name: &'static str,
    value: String,
    inline: bool,
}

#[derive(Serialize)]
struct EmbedFooter {
    text: String,
}

pub fn build_request_body(payload: &NotificationPayload) -> String {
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
            "Discord Webhook との接続テストに成功しました。".to_string(),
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
            format!("AwakeDog • 次回定期通知: 約 {} 分後", payload.heartbeat_interval_minutes)
        }
        _ => "AwakeDog".to_string(),
    };

    let body = WebhookBody {
        username: "AwakeDog",
        embeds: [WebhookEmbed {
            title,
            description,
            color,
            fields,
            timestamp: format_iso8601_utc(payload.timestamp_epoch_secs),
            footer: EmbedFooter { text: footer_text },
        }],
    };

    serde_json::to_string(&body).unwrap_or_else(|_| "{}".to_string())
}

pub fn interpret_http_status(status: u16, response_body: &str) -> NotificationResult {
    if (200..300).contains(&status) {
        return NotificationResult::ok(status);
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
            format!("Discord Webhook 送信に失敗しました (HTTP {status})。"),
            Some(status),
        )
    } else {
        NotificationResult::err(
            format!("Discord Webhook 送信に失敗しました (HTTP {status}): {snippet}"),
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
        assert!(is_valid_webhook_url(
            "https://ptb.discord.com/api/webhooks/12345/token"
        ));
        assert!(is_valid_webhook_url(
            "https://discordapp.com/api/webhooks/12345/token"
        ));

        assert!(!is_valid_webhook_url(
            "http://discord.com/api/webhooks/12345/token"
        ));
        assert!(!is_valid_webhook_url(
            "https://example.com/api/webhooks/12345/token"
        ));
        assert!(!is_valid_webhook_url("https://discord.com/channels/1/2"));
        assert!(!is_valid_webhook_url(""));
    }

    #[test]
    fn builds_valid_japanese_embed_json() {
        let payload = NotificationPayload {
            kind: NotificationKind::Heartbeat,
            device_name: "MyGamingPC".into(),
            active_processes: vec!["blender.exe".into(), "obs64.exe".into()],
            active_duration: Duration::from_secs(95 * 60),
            prevent_display_sleep: false,
            heartbeat_interval_minutes: 30,
            timestamp_epoch_secs: 1_795_947_330,
            reason: None,
        };

        let body = build_request_body(&payload);
        let parsed: serde_json::Value = serde_json::from_str(&body).expect("valid JSON");

        assert_eq!(parsed["username"], "AwakeDog");
        let embed = &parsed["embeds"][0];
        assert!(embed["title"].as_str().unwrap().contains("起動中レポート"));
        assert_eq!(embed["timestamp"], "2026-11-29T10:15:30Z");
        assert!(embed["footer"]["text"]
            .as_str()
            .unwrap()
            .contains("30 分後"));

        let fields = embed["fields"].as_array().unwrap();
        assert!(fields
            .iter()
            .any(|f| f["name"] == "PC" && f["value"] == "MyGamingPC"));
        assert!(fields
            .iter()
            .any(|f| f["name"] == "連続防止時間" && f["value"] == "1時間35分"));
        assert!(fields.iter().any(|f| f["name"] == "検出中のアプリ"
            && f["value"].as_str().unwrap().contains("blender.exe")));
    }

    #[test]
    fn interprets_http_status_codes() {
        assert!(interpret_http_status(204, "").success);
        let rate_limited = interpret_http_status(429, "");
        assert!(!rate_limited.success);
        assert!(rate_limited.error_message.unwrap().contains("429"));

        let not_found = interpret_http_status(404, "Unknown Webhook");
        assert!(!not_found.success);
        assert!(not_found.error_message.unwrap().contains("Unknown Webhook"));
    }
}
