use serde_json::{json, Value};

use crate::core::coordinator::MonitorSnapshot;
use crate::core::discord::{
    build_control_action_row, build_status_embed, ActionRow, ButtonComponent, BTN_SHUTDOWN_ABORT,
    BTN_SHUTDOWN_ASK, BTN_SHUTDOWN_CANCEL_PROMPT, BTN_SHUTDOWN_CONFIRM, BTN_SLEEP_OFF,
    BTN_SLEEP_ON, BTN_STATUS,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BotAction {
    Status,
    SleepOff,
    SleepOn,
    ShutdownAsk,
    ShutdownConfirm,
    ShutdownCancelPrompt,
    ShutdownAbort,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscordInteraction {
    pub id: String,
    pub token: String,
    pub guild_id: Option<String>,
    pub user_id: String,
    pub username: String,
    pub action: BotAction,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GatewayEvent {
    Hello {
        heartbeat_interval_ms: u64,
    },
    HeartbeatRequest,
    HeartbeatAck,
    Reconnect,
    InvalidSession {
        resumable: bool,
    },
    Ready {
        application_id: String,
        bot_username: String,
        session_id: String,
    },
    Interaction(DiscordInteraction),
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedGatewayMessage {
    pub sequence: Option<u64>,
    pub event: GatewayEvent,
}

pub fn parse_gateway_message(raw_json: &str) -> Option<ParsedGatewayMessage> {
    let val: Value = serde_json::from_str(raw_json).ok()?;
    let op = val.get("op")?.as_u64()?;
    let sequence = val.get("s").and_then(Value::as_u64);

    let event = match op {
        10 => {
            let interval = val
                .get("d")
                .and_then(|d| d.get("heartbeat_interval"))
                .and_then(Value::as_u64)
                .unwrap_or(41_250);
            GatewayEvent::Hello {
                heartbeat_interval_ms: interval,
            }
        }
        1 => GatewayEvent::HeartbeatRequest,
        11 => GatewayEvent::HeartbeatAck,
        7 => GatewayEvent::Reconnect,
        9 => {
            let resumable = val.get("d").and_then(Value::as_bool).unwrap_or(false);
            GatewayEvent::InvalidSession { resumable }
        }
        0 => {
            let event_name = val.get("t").and_then(Value::as_str).unwrap_or("");
            let data = val.get("d")?;
            match event_name {
                "READY" => {
                    let app_id = data
                        .get("application")
                        .and_then(|a| a.get("id"))
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let bot_username = data
                        .get("user")
                        .and_then(|u| u.get("username"))
                        .and_then(Value::as_str)
                        .unwrap_or("AwakeDog")
                        .to_string();
                    let session_id = data
                        .get("session_id")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    GatewayEvent::Ready {
                        application_id: app_id,
                        bot_username,
                        session_id,
                    }
                }
                "INTERACTION_CREATE" => match parse_interaction(data) {
                    Some(interaction) => GatewayEvent::Interaction(interaction),
                    None => GatewayEvent::Other,
                },
                _ => GatewayEvent::Other,
            }
        }
        _ => GatewayEvent::Other,
    };

    Some(ParsedGatewayMessage { sequence, event })
}

pub fn build_identify_payload(bot_token: &str) -> String {
    // Intents = 0: INTERACTION_CREATE (slash commands & buttons) requires ZERO privileged intents!
    json!({
        "op": 2,
        "d": {
            "token": bot_token,
            "intents": 0,
            "properties": {
                "os": "windows",
                "browser": "AwakeDog",
                "device": "AwakeDog"
            }
        }
    })
    .to_string()
}

pub fn build_heartbeat_payload(last_sequence: Option<u64>) -> String {
    match last_sequence {
        Some(seq) => json!({ "op": 1, "d": seq }).to_string(),
        None => json!({ "op": 1, "d": Value::Null }).to_string(),
    }
}

/// Strictly authorizes a Discord interaction only when BOTH an allowed server (guild)
/// and an allowed user are configured and match. Empty allowlists or DMs (no guild_id)
/// are always rejected (fail-closed) so unauthorized operations are ignored.
pub fn is_interaction_authorized(
    guild_id: Option<&str>,
    user_id: &str,
    allowed_guild_ids: &[String],
    allowed_user_ids: &[String],
) -> bool {
    if allowed_guild_ids.is_empty() || allowed_user_ids.is_empty() {
        return false;
    }
    let Some(gid) = guild_id else {
        return false;
    };
    allowed_guild_ids.iter().any(|allowed| allowed == gid)
        && allowed_user_ids.iter().any(|allowed| allowed == user_id)
}

pub fn build_ephemeral_text_response(message: &str) -> String {
    json!({
        "type": 4,
        "data": {
            "content": message,
            "flags": 64
        }
    })
    .to_string()
}

pub fn build_status_interaction_response(
    snapshot: &MonitorSnapshot,
    device_name: &str,
    now_epoch_secs: u64,
    allow_remote_shutdown: bool,
    headline_override: Option<&str>,
) -> String {
    let embed = build_status_embed(snapshot, device_name, now_epoch_secs, headline_override);
    let row = build_control_action_row(snapshot.sleep_prevention_enabled, allow_remote_shutdown);
    json!({
        "type": 4,
        "data": {
            "embeds": [embed],
            "components": [row]
        }
    })
    .to_string()
}

pub fn build_shutdown_prompt_response(device_name: &str) -> String {
    let row = ActionRow {
        kind: 1,
        components: vec![
            ButtonComponent::danger("⚠️ シャットダウン実行（30秒後）", BTN_SHUTDOWN_CONFIRM),
            ButtonComponent::secondary("キャンセル", BTN_SHUTDOWN_CANCEL_PROMPT),
        ],
    };

    json!({
        "type": 4,
        "data": {
            "flags": 64,
            "embeds": [{
                "title": "⚠️ PC シャットダウンの確認",
                "description": format!(
                    "本当に **{device_name}** をシャットダウンしますか？\n実行を押すと 30 秒後にシャットダウンを開始します（開始前であれば中止できます）。"
                ),
                "color": 0xE74C3C
            }],
            "components": [row]
        }
    })
    .to_string()
}

pub fn build_shutdown_scheduled_response(device_name: &str, actor: &str, delay_secs: u32) -> String {
    let row = ActionRow {
        kind: 1,
        components: vec![ButtonComponent::primary(
            "🛑 シャットダウンを中止",
            BTN_SHUTDOWN_ABORT,
        )],
    };

    json!({
        "type": 4,
        "data": {
            "embeds": [{
                "title": "⏻ PC シャットダウンを予約しました",
                "description": format!(
                    "**{actor}** の操作により、**{device_name}** を **{delay_secs} 秒後** にシャットダウンします。\n取り消す場合は下のボタンを押してください。"
                ),
                "color": 0xE74C3C
            }],
            "components": [row]
        }
    })
    .to_string()
}

pub fn build_update_message_text_response(message: &str) -> String {
    json!({
        "type": 7,
        "data": {
            "content": message,
            "embeds": [],
            "components": []
        }
    })
    .to_string()
}

fn parse_interaction(data: &Value) -> Option<DiscordInteraction> {
    let id = data.get("id")?.as_str()?.to_string();
    let token = data.get("token")?.as_str()?.to_string();
    let guild_id = data
        .get("guild_id")
        .and_then(Value::as_str)
        .map(str::to_string);
    let kind = data.get("type")?.as_u64()?;

    let user_obj = data
        .get("member")
        .and_then(|m| m.get("user"))
        .or_else(|| data.get("user"))?;

    let user_id = user_obj.get("id")?.as_str()?.to_string();
    let username = user_obj
        .get("global_name")
        .and_then(Value::as_str)
        .or_else(|| user_obj.get("username").and_then(Value::as_str))
        .unwrap_or("unknown")
        .to_string();

    let payload = data.get("data")?;
    let action = match kind {
        // Application Command (/awakedog <subcommand>)
        2 => {
            let cmd_name = payload.get("name").and_then(Value::as_str)?;
            if !cmd_name.eq_ignore_ascii_case("awakedog") {
                return None;
            }
            let sub = payload
                .get("options")
                .and_then(Value::as_array)
                .and_then(|arr| arr.first())
                .and_then(|opt| opt.get("name"))
                .and_then(Value::as_str)
                .unwrap_or("status");

            match sub {
                "status" => BotAction::Status,
                "off" => BotAction::SleepOff,
                "on" => BotAction::SleepOn,
                "shutdown" => BotAction::ShutdownAsk,
                "cancel-shutdown" => BotAction::ShutdownAbort,
                _ => return None,
            }
        }
        // Message Component (Button)
        3 => {
            let custom_id = payload.get("custom_id").and_then(Value::as_str)?;
            match custom_id {
                BTN_STATUS => BotAction::Status,
                BTN_SLEEP_OFF => BotAction::SleepOff,
                BTN_SLEEP_ON => BotAction::SleepOn,
                BTN_SHUTDOWN_ASK => BotAction::ShutdownAsk,
                BTN_SHUTDOWN_CONFIRM => BotAction::ShutdownConfirm,
                BTN_SHUTDOWN_CANCEL_PROMPT => BotAction::ShutdownCancelPrompt,
                BTN_SHUTDOWN_ABORT => BotAction::ShutdownAbort,
                _ => return None,
            }
        }
        _ => return None,
    };

    Some(DiscordInteraction {
        id,
        token,
        guild_id,
        user_id,
        username,
        action,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hello_and_ready_gateway_messages() {
        let hello = parse_gateway_message(r#"{"op":10,"d":{"heartbeat_interval":41250}}"#).unwrap();
        assert_eq!(
            hello.event,
            GatewayEvent::Hello {
                heartbeat_interval_ms: 41250
            }
        );

        let ready = parse_gateway_message(
            r#"{"op":0,"s":1,"t":"READY","d":{"session_id":"sess-1","application":{"id":"999999999999999999"},"user":{"username":"AwakeDogBot"}}}"#,
        )
        .unwrap();
        assert_eq!(ready.sequence, Some(1));
        assert_eq!(
            ready.event,
            GatewayEvent::Ready {
                application_id: "999999999999999999".into(),
                bot_username: "AwakeDogBot".into(),
                session_id: "sess-1".into(),
            }
        );
    }

    #[test]
    fn parses_button_and_slash_command_interactions() {
        let button_raw = r#"{
            "op": 0,
            "s": 42,
            "t": "INTERACTION_CREATE",
            "d": {
                "id": "int-1",
                "token": "tok-1",
                "guild_id": "555555555555555555",
                "type": 3,
                "member": { "user": { "id": "123456789012345678", "username": "sui" } },
                "data": { "custom_id": "awakedog:sleep_off", "component_type": 2 }
            }
        }"#;
        let parsed = parse_gateway_message(button_raw).unwrap();
        assert_eq!(
            parsed.event,
            GatewayEvent::Interaction(DiscordInteraction {
                id: "int-1".into(),
                token: "tok-1".into(),
                guild_id: Some("555555555555555555".into()),
                user_id: "123456789012345678".into(),
                username: "sui".into(),
                action: BotAction::SleepOff,
            })
        );

        let slash_raw = r#"{
            "op": 0,
            "s": 43,
            "t": "INTERACTION_CREATE",
            "d": {
                "id": "int-2",
                "token": "tok-2",
                "type": 2,
                "user": { "id": "987654321098765432", "global_name": "SuiDisplay", "username": "sui" },
                "data": { "name": "awakedog", "options": [{ "name": "shutdown", "type": 1 }] }
            }
        }"#;
        let parsed_slash = parse_gateway_message(slash_raw).unwrap();
        assert_eq!(
            parsed_slash.event,
            GatewayEvent::Interaction(DiscordInteraction {
                id: "int-2".into(),
                token: "tok-2".into(),
                guild_id: None,
                user_id: "987654321098765432".into(),
                username: "SuiDisplay".into(),
                action: BotAction::ShutdownAsk,
            })
        );
    }

    #[test]
    fn enforces_strict_guild_and_user_authorization() {
        let guilds = vec!["555555555555555555".to_string()];
        let users = vec!["111111111111111111".to_string()];

        // Both guild and user match -> authorized
        assert!(is_interaction_authorized(
            Some("555555555555555555"),
            "111111111111111111",
            &guilds,
            &users
        ));

        // Empty allowlists -> fail-closed (ignored)
        assert!(!is_interaction_authorized(
            Some("555555555555555555"),
            "111111111111111111",
            &[],
            &users
        ));
        assert!(!is_interaction_authorized(
            Some("555555555555555555"),
            "111111111111111111",
            &guilds,
            &[]
        ));

        // DM (no guild_id) -> ignored
        assert!(!is_interaction_authorized(
            None,
            "111111111111111111",
            &guilds,
            &users
        ));

        // Wrong server -> ignored
        assert!(!is_interaction_authorized(
            Some("999999999999999999"),
            "111111111111111111",
            &guilds,
            &users
        ));

        // Wrong user -> ignored
        assert!(!is_interaction_authorized(
            Some("555555555555555555"),
            "222222222222222222",
            &guilds,
            &users
        ));
    }

    #[test]
    fn builds_shutdown_confirmation_and_scheduled_responses() {
        let prompt: Value = serde_json::from_str(&build_shutdown_prompt_response("MainPC")).unwrap();
        assert_eq!(prompt["type"], 4);
        assert_eq!(prompt["data"]["flags"], 64);
        let btns = prompt["data"]["components"][0]["components"]
            .as_array()
            .unwrap();
        assert_eq!(btns[0]["custom_id"], BTN_SHUTDOWN_CONFIRM);
        assert_eq!(btns[1]["custom_id"], BTN_SHUTDOWN_CANCEL_PROMPT);

        let sched: Value =
            serde_json::from_str(&build_shutdown_scheduled_response("MainPC", "sui", 30)).unwrap();
        assert_eq!(
            sched["data"]["components"][0]["components"][0]["custom_id"],
            BTN_SHUTDOWN_ABORT
        );
    }

    #[test]
    fn builds_gateway_and_interaction_payloads() {
        let id_json: Value = serde_json::from_str(&build_identify_payload("tok123")).unwrap();
        assert_eq!(id_json["op"], 2);
        assert_eq!(id_json["d"]["intents"], 0);

        let hb_null: Value = serde_json::from_str(&build_heartbeat_payload(None)).unwrap();
        assert_eq!(hb_null["op"], 1);
        assert!(hb_null["d"].is_null());

        let hb_seq: Value = serde_json::from_str(&build_heartbeat_payload(Some(7))).unwrap();
        assert_eq!(hb_seq["d"], 7);

        let eph: Value = serde_json::from_str(&build_ephemeral_text_response("ok")).unwrap();
        assert_eq!(eph["data"]["flags"], 64);

        let upd: Value = serde_json::from_str(&build_update_message_text_response("done")).unwrap();
        assert_eq!(upd["type"], 7);

        let snap = MonitorSnapshot::initial(&crate::core::settings::AppSettings::default());
        let status: Value = serde_json::from_str(&build_status_interaction_response(
            &snap,
            "WorkPC",
            1_795_947_330,
            true,
            None,
        ))
        .unwrap();
        assert_eq!(status["type"], 4);
        assert_eq!(status["data"]["embeds"][0]["fields"][0]["value"], "WorkPC");
    }
}
