use std::io::{BufRead, Write};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::core::coordinator::{AwakeState, MonitorSnapshot};
use crate::core::matcher;
use crate::core::settings::AppSettings;
use crate::core::time_fmt::format_duration_ja;

pub const DEFAULT_MCP_PROTOCOL_VERSION: &str = "2024-11-05";
const SUPPORTED_PROTOCOL_VERSIONS: &[&str] = &["2024-11-05", "2025-03-26", "2025-06-18"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum IpcRequest {
    GetStatus,
    SetSleepPrevention { enabled: bool },
    SetDiscordNotification { enabled: bool },
    AddTargetProcess { process_name: String },
    RemoveTargetProcess { process_name: String },
    CheckNow,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpStatusPayload {
    pub state: String,
    pub sleep_prevention_enabled: bool,
    pub discord_notification_enabled: bool,
    pub prevent_display_sleep: bool,
    pub target_processes: Vec<String>,
    pub matched_processes: Vec<String>,
    pub active_duration_seconds: u64,
    pub active_duration_label: String,
    pub device_name: String,
    pub mcp_enabled: bool,
}

impl McpStatusPayload {
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn from_snapshot(snapshot: &MonitorSnapshot, settings: &AppSettings) -> Self {
        let state = match snapshot.state {
            AwakeState::PreventingSleep => "preventing_sleep",
            AwakeState::Idle => "idle",
            AwakeState::Disabled => "disabled",
        }
        .to_string();

        Self {
            state,
            sleep_prevention_enabled: snapshot.sleep_prevention_enabled,
            discord_notification_enabled: snapshot.discord_webhook_enabled,
            prevent_display_sleep: snapshot.prevent_display_sleep,
            target_processes: settings.target_processes.clone(),
            matched_processes: snapshot.matched_processes.clone(),
            active_duration_seconds: snapshot.active_duration.as_secs(),
            active_duration_label: format_duration_ja(snapshot.active_duration),
            device_name: settings.effective_device_name(),
            mcp_enabled: settings.mcp_enabled,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IpcResponse {
    pub ok: bool,
    pub message: String,
    pub status: Option<McpStatusPayload>,
}

impl IpcResponse {
    pub fn ok(message: impl Into<String>, status: McpStatusPayload) -> Self {
        Self {
            ok: true,
            message: message.into(),
            status: Some(status),
        }
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn err(message: impl Into<String>) -> Self {
        Self {
            ok: false,
            message: message.into(),
            status: None,
        }
    }
}

pub trait McpBackend {
    fn execute(&self, request: IpcRequest) -> Result<IpcResponse, String>;
}

/// Builds a per-user local Windows Named Pipe path for AwakeDog MCP IPC.
pub fn build_pipe_name_for_user(username: &str) -> String {
    let sanitized: String = username
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .take(48)
        .collect();
    if sanitized.is_empty() {
        r"\\.\pipe\AwakeDog_MCP_IPC_v1".to_string()
    } else {
        format!(r"\\.\pipe\AwakeDog_MCP_IPC_v1_{sanitized}")
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
pub fn current_user_pipe_name() -> String {
    let user = std::env::var("USERNAME")
        .or_else(|_| std::env::var("USER"))
        .unwrap_or_default();
    build_pipe_name_for_user(&user)
}

pub fn tool_definitions() -> Value {
    json!([
        {
            "name": "get_status",
            "description": "AwakeDog の現在の状態（スリープ防止中 / 待機中 / オフ）、監視対象アプリ、検出中アプリ、連続防止時間、Discord 通知のオン/オフを取得します。",
            "inputSchema": {
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }
        },
        {
            "name": "set_sleep_prevention",
            "description": "AwakeDog のスリープ防止機能のオン/オフを切り替えます。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "enabled": {
                        "type": "boolean",
                        "description": "true でスリープ防止をオン、false でオフにします。"
                    }
                },
                "required": ["enabled"],
                "additionalProperties": false
            }
        },
        {
            "name": "set_discord_notification",
            "description": "AwakeDog の Discord 通知機能のオン/オフを切り替えます。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "enabled": {
                        "type": "boolean",
                        "description": "true で Discord 通知をオン、false でオフにします。"
                    }
                },
                "required": ["enabled"],
                "additionalProperties": false
            }
        },
        {
            "name": "add_target_process",
            "description": "スリープ防止の監視対象アプリ（例: python.exe, blender.exe）を一覧に追加します。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "process_name": {
                        "type": "string",
                        "description": "監視対象に追加する実行ファイル名（拡張子 .exe は省略可）。"
                    }
                },
                "required": ["process_name"],
                "additionalProperties": false
            }
        },
        {
            "name": "remove_target_process",
            "description": "スリープ防止の監視対象アプリ一覧から指定したアプリを削除します。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "process_name": {
                        "type": "string",
                        "description": "削除する実行ファイル名（拡張子 .exe は省略可）。"
                    }
                },
                "required": ["process_name"],
                "additionalProperties": false
            }
        },
        {
            "name": "check_now",
            "description": "実行中プロセスの監視を即座に再チェックし、最新のステータスを返します。",
            "inputSchema": {
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }
        }
    ])
}

/// Processes a single JSON-RPC 2.0 line for the MCP stdio transport.
/// Returns `None` for JSON-RPC notifications (messages without an `id`).
pub fn handle_mcp_message(raw_line: &str, backend: &dyn McpBackend) -> Option<String> {
    let trimmed = raw_line.trim();
    if trimmed.is_empty() {
        return None;
    }

    let msg: Value = match serde_json::from_str(trimmed) {
        Ok(v) => v,
        Err(err) => {
            return Some(
                jsonrpc_error(Value::Null, -32700, &format!("Parse error: {err}")).to_string(),
            );
        }
    };

    let id = msg.get("id").cloned();
    let method = match msg.get("method").and_then(Value::as_str) {
        Some(m) => m,
        None => {
            // Responses or malformed messages without method: only reply if an id was provided.
            return id.map(|req_id| {
                jsonrpc_error(req_id, -32600, "Invalid Request: missing method").to_string()
            });
        }
    };

    // Notifications do not have an `id` and must not receive a JSON-RPC response.
    let Some(req_id) = id else {
        return None;
    };

    let params = msg.get("params").cloned().unwrap_or_else(|| json!({}));

    let response = match method {
        "initialize" => {
            let requested_version = params
                .get("protocolVersion")
                .and_then(Value::as_str)
                .unwrap_or(DEFAULT_MCP_PROTOCOL_VERSION);
            let protocol_version = if SUPPORTED_PROTOCOL_VERSIONS.contains(&requested_version) {
                requested_version
            } else {
                DEFAULT_MCP_PROTOCOL_VERSION
            };

            jsonrpc_result(
                req_id,
                json!({
                    "protocolVersion": protocol_version,
                    "capabilities": {
                        "tools": {}
                    },
                    "serverInfo": {
                        "name": "awakedog",
                        "version": env!("CARGO_PKG_VERSION")
                    },
                    "instructions": "AwakeDog は指定したアプリが起動している間だけ Windows のスリープを防止する常駐ユーティリティです。get_status / set_sleep_prevention / set_discord_notification / add_target_process / remove_target_process / check_now で制御できます。"
                }),
            )
        }
        "ping" => jsonrpc_result(req_id, json!({})),
        "tools/list" => jsonrpc_result(req_id, json!({ "tools": tool_definitions() })),
        "tools/call" => handle_tool_call(req_id, &params, backend),
        "resources/list" => jsonrpc_result(req_id, json!({ "resources": [] })),
        "prompts/list" => jsonrpc_result(req_id, json!({ "prompts": [] })),
        _ => jsonrpc_error(req_id, -32601, &format!("Method not found: {method}")),
    };

    Some(response.to_string())
}

fn handle_tool_call(req_id: Value, params: &Value, backend: &dyn McpBackend) -> Value {
    let Some(tool_name) = params.get("name").and_then(Value::as_str) else {
        return jsonrpc_error(req_id, -32602, "Invalid params: missing tool name");
    };
    let args = params
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));

    let ipc_req = match tool_name {
        "get_status" => IpcRequest::GetStatus,
        "check_now" => IpcRequest::CheckNow,
        "set_sleep_prevention" => match args.get("enabled").and_then(Value::as_bool) {
            Some(enabled) => IpcRequest::SetSleepPrevention { enabled },
            None => {
                return tool_error_result(
                    req_id,
                    "パラメータ `enabled` (boolean) を指定してください。",
                );
            }
        },
        "set_discord_notification" => match args.get("enabled").and_then(Value::as_bool) {
            Some(enabled) => IpcRequest::SetDiscordNotification { enabled },
            None => {
                return tool_error_result(
                    req_id,
                    "パラメータ `enabled` (boolean) を指定してください。",
                );
            }
        },
        "add_target_process" => match args.get("process_name").and_then(Value::as_str) {
            Some(raw) => {
                let formatted = matcher::format_display_name(raw);
                if formatted.is_empty() {
                    return tool_error_result(
                        req_id,
                        "有効なプロセス名（例: python.exe）を指定してください。",
                    );
                }
                IpcRequest::AddTargetProcess {
                    process_name: formatted,
                }
            }
            None => {
                return tool_error_result(
                    req_id,
                    "パラメータ `process_name` (string) を指定してください。",
                );
            }
        },
        "remove_target_process" => match args.get("process_name").and_then(Value::as_str) {
            Some(raw) => {
                let formatted = matcher::format_display_name(raw);
                if formatted.is_empty() {
                    return tool_error_result(
                        req_id,
                        "有効なプロセス名（例: python.exe）を指定してください。",
                    );
                }
                IpcRequest::RemoveTargetProcess {
                    process_name: formatted,
                }
            }
            None => {
                return tool_error_result(
                    req_id,
                    "パラメータ `process_name` (string) を指定してください。",
                );
            }
        },
        other => {
            return jsonrpc_error(req_id, -32602, &format!("Unknown tool: {other}"));
        }
    };

    match backend.execute(ipc_req) {
        Ok(ipc_resp) => {
            let text = serde_json::to_string_pretty(&ipc_resp)
                .unwrap_or_else(|_| ipc_resp.message.clone());
            jsonrpc_result(
                req_id,
                json!({
                    "content": [
                        {
                            "type": "text",
                            "text": text
                        }
                    ],
                    "isError": !ipc_resp.ok
                }),
            )
        }
        Err(err) => tool_error_result(req_id, &err),
    }
}

fn tool_error_result(req_id: Value, message: &str) -> Value {
    jsonrpc_result(
        req_id,
        json!({
            "content": [
                {
                    "type": "text",
                    "text": message
                }
            ],
            "isError": true
        }),
    )
}

fn jsonrpc_result(id: Value, result: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result
    })
}

fn jsonrpc_error(id: Value, code: i32, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": code,
            "message": message
        }
    })
}

#[cfg_attr(not(windows), allow(dead_code))]
pub fn run_mcp_stdio_loop<R: BufRead, W: Write>(
    mut reader: R,
    mut writer: W,
    backend: &dyn McpBackend,
) -> std::io::Result<()> {
    let mut line = String::new();
    loop {
        line.clear();
        let bytes = reader.read_line(&mut line)?;
        if bytes == 0 {
            break;
        }
        if let Some(reply) = handle_mcp_message(&line, backend) {
            writer.write_all(reply.as_bytes())?;
            writer.write_all(b"\n")?;
            writer.flush()?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::io::Cursor;
    use std::time::Duration;

    use super::*;

    struct MockBackend {
        requests: RefCell<Vec<IpcRequest>>,
        response: IpcResponse,
    }

    impl MockBackend {
        fn with_status(state: &str, sleep_enabled: bool) -> Self {
            Self {
                requests: RefCell::new(Vec::new()),
                response: IpcResponse::ok(
                    "ok",
                    McpStatusPayload {
                        state: state.to_string(),
                        sleep_prevention_enabled: sleep_enabled,
                        discord_notification_enabled: true,
                        prevent_display_sleep: false,
                        target_processes: vec!["python.exe".to_string()],
                        matched_processes: vec!["python.exe".to_string()],
                        active_duration_seconds: 125,
                        active_duration_label: format_duration_ja(Duration::from_secs(125)),
                        device_name: "TEST-PC".to_string(),
                        mcp_enabled: true,
                    },
                ),
            }
        }
    }

    impl McpBackend for MockBackend {
        fn execute(&self, request: IpcRequest) -> Result<IpcResponse, String> {
            self.requests.borrow_mut().push(request);
            Ok(self.response.clone())
        }
    }

    #[test]
    fn handles_initialize_notification_and_tools_list() {
        let backend = MockBackend::with_status("idle", true);

        let init_reply = handle_mcp_message(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}}"#,
            &backend,
        )
        .expect("initialize should respond");
        let v: Value = serde_json::from_str(&init_reply).unwrap();
        assert_eq!(v["id"], 1);
        assert_eq!(v["result"]["protocolVersion"], "2025-03-26");
        assert_eq!(v["result"]["serverInfo"]["name"], "awakedog");

        // Notification must not produce a reply.
        assert!(handle_mcp_message(
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            &backend
        )
        .is_none());

        let list_reply =
            handle_mcp_message(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#, &backend)
                .expect("tools/list should respond");
        let list_v: Value = serde_json::from_str(&list_reply).unwrap();
        let tools = list_v["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 6);
        assert!(tools.iter().any(|t| t["name"] == "set_sleep_prevention"));
        assert!(tools.iter().any(|t| t["name"] == "get_status"));
    }

    #[test]
    fn dispatches_tool_calls_to_ipc_requests() {
        let backend = MockBackend::with_status("disabled", false);

        let reply = handle_mcp_message(
            r#"{"jsonrpc":"2.0","id":"req-1","method":"tools/call","params":{"name":"set_sleep_prevention","arguments":{"enabled":false}}}"#,
            &backend,
        )
        .expect("tools/call should respond");
        let v: Value = serde_json::from_str(&reply).unwrap();
        assert_eq!(v["id"], "req-1");
        assert_eq!(v["result"]["isError"], false);

        let add_reply = handle_mcp_message(
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"add_target_process","arguments":{"process_name":"blender"}}}"#,
            &backend,
        )
        .expect("add_target_process should respond");
        let add_v: Value = serde_json::from_str(&add_reply).unwrap();
        assert_eq!(add_v["result"]["isError"], false);

        let reqs = backend.requests.borrow();
        assert_eq!(
            reqs.as_slice(),
            &[
                IpcRequest::SetSleepPrevention { enabled: false },
                IpcRequest::AddTargetProcess {
                    process_name: "blender.exe".to_string()
                },
            ]
        );
    }

    #[test]
    fn returns_tool_error_for_missing_arguments() {
        let backend = MockBackend::with_status("idle", true);
        let reply = handle_mcp_message(
            r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"set_sleep_prevention","arguments":{}}}"#,
            &backend,
        )
        .unwrap();
        let v: Value = serde_json::from_str(&reply).unwrap();
        assert_eq!(v["result"]["isError"], true);
        assert!(backend.requests.borrow().is_empty());
    }

    #[test]
    fn stdio_loop_handles_multiple_lines() {
        let backend = MockBackend::with_status("preventing_sleep", true);
        let input = concat!(
            "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}\n",
            "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/call\",\"params\":{\"name\":\"get_status\"}}\n"
        );
        let mut out = Vec::new();
        run_mcp_stdio_loop(Cursor::new(input.as_bytes()), &mut out, &backend).unwrap();

        let text = String::from_utf8(out).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(serde_json::from_str::<Value>(lines[0]).unwrap()["id"], 1);
        assert_eq!(serde_json::from_str::<Value>(lines[1]).unwrap()["id"], 2);
    }

    #[test]
    fn sanitizes_pipe_name_per_user() {
        assert_eq!(
            build_pipe_name_for_user("sui_pc"),
            r"\\.\pipe\AwakeDog_MCP_IPC_v1_sui_pc"
        );
        assert_eq!(
            build_pipe_name_for_user("..\\evil/user!"),
            r"\\.\pipe\AwakeDog_MCP_IPC_v1_eviluser"
        );
        assert_eq!(
            build_pipe_name_for_user(""),
            r"\\.\pipe\AwakeDog_MCP_IPC_v1"
        );
    }
}
