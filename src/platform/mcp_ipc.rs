use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_FILE_NOT_FOUND, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED,
    GENERIC_READ, GENERIC_WRITE, HANDLE, HWND, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FlushFileBuffers, ReadFile, WriteFile, FILE_ATTRIBUTE_NORMAL, OPEN_EXISTING,
    PIPE_ACCESS_DUPLEX,
};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, WaitNamedPipeW, PIPE_READMODE_BYTE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::core::mcp::{
    current_user_pipe_name, run_mcp_stdio_loop, IpcRequest, IpcResponse, McpBackend,
};
use crate::platform::win_util::to_wide;

const MAX_IPC_LINE_BYTES: usize = 64 * 1024;
const IPC_BUFFER_BYTES: u32 = 64 * 1024;

pub struct McpIpcRequestEnvelope {
    pub request: IpcRequest,
    pub reply_tx: Sender<IpcResponse>,
}

pub struct McpIpcServer {
    stop_flag: Arc<AtomicBool>,
    pipe_name: String,
    handle: Option<JoinHandle<()>>,
}

impl McpIpcServer {
    pub fn start(
        tray_hwnd: HWND,
        notify_msg: u32,
        req_tx: Sender<McpIpcRequestEnvelope>,
    ) -> Self {
        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_clone = Arc::clone(&stop_flag);
        let pipe_name = current_user_pipe_name();
        let pipe_name_clone = pipe_name.clone();
        let hwnd_raw = tray_hwnd as isize;

        let handle = thread::Builder::new()
            .name("awakedog-mcp-ipc".to_string())
            .spawn(move || {
                run_pipe_server_loop(pipe_name_clone, hwnd_raw, notify_msg, req_tx, stop_clone);
            })
            .ok();

        Self {
            stop_flag,
            pipe_name,
            handle,
        }
    }

    pub fn stop(&mut self) {
        if self.stop_flag.swap(true, Ordering::SeqCst) {
            return;
        }
        // Wake any pending ConnectNamedPipe by briefly connecting to our own pipe.
        let wide_name = to_wide(&self.pipe_name);
        unsafe {
            let h = CreateFileW(
                wide_name.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                0,
                null(),
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                null_mut(),
            );
            if h != INVALID_HANDLE_VALUE && !h.is_null() {
                CloseHandle(h);
            }
        }
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for McpIpcServer {
    fn drop(&mut self) {
        self.stop();
    }
}

fn run_pipe_server_loop(
    pipe_name: String,
    hwnd_raw: isize,
    notify_msg: u32,
    req_tx: Sender<McpIpcRequestEnvelope>,
    stop_flag: Arc<AtomicBool>,
) {
    let wide_name = to_wide(&pipe_name);

    while !stop_flag.load(Ordering::SeqCst) {
        let pipe = unsafe {
            CreateNamedPipeW(
                wide_name.as_ptr(),
                PIPE_ACCESS_DUPLEX,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                4,
                IPC_BUFFER_BYTES,
                IPC_BUFFER_BYTES,
                5_000,
                null(),
            )
        };

        if pipe == INVALID_HANDLE_VALUE || pipe.is_null() {
            thread::sleep(Duration::from_millis(500));
            continue;
        }

        let connected = unsafe {
            let ok = ConnectNamedPipe(pipe, null_mut());
            ok != 0 || GetLastError() == ERROR_PIPE_CONNECTED
        };

        if stop_flag.load(Ordering::SeqCst) {
            unsafe {
                DisconnectNamedPipe(pipe);
                CloseHandle(pipe);
            }
            break;
        }

        if connected {
            handle_pipe_client(pipe, hwnd_raw, notify_msg, &req_tx);
        }

        unsafe {
            FlushFileBuffers(pipe);
            DisconnectNamedPipe(pipe);
            CloseHandle(pipe);
        }
    }
}

fn handle_pipe_client(
    pipe: HANDLE,
    hwnd_raw: isize,
    notify_msg: u32,
    req_tx: &Sender<McpIpcRequestEnvelope>,
) {
    let line = match read_line_from_handle(pipe, MAX_IPC_LINE_BYTES) {
        Ok(s) if !s.trim().is_empty() => s,
        _ => return,
    };

    let response = match serde_json::from_str::<IpcRequest>(&line) {
        Ok(request) => {
            let (reply_tx, reply_rx) = mpsc::channel();
            if req_tx
                .send(McpIpcRequestEnvelope { request, reply_tx })
                .is_err()
            {
                IpcResponse::err("AwakeDog 本体が終了処理中です。")
            } else {
                unsafe {
                    PostMessageW(hwnd_raw as HWND, notify_msg, 0, 0);
                }
                match reply_rx.recv_timeout(Duration::from_secs(10)) {
                    Ok(resp) => resp,
                    Err(_) => IpcResponse::err("AwakeDog 本体からの応答がタイムアウトしました。"),
                }
            }
        }
        Err(err) => IpcResponse::err(format!("不正な IPC リクエストです: {err}")),
    };

    if let Ok(mut json) = serde_json::to_string(&response) {
        json.push('\n');
        let _ = write_all_to_handle(pipe, json.as_bytes());
    }
}

pub struct NamedPipeMcpBackend {
    pipe_name: String,
}

impl NamedPipeMcpBackend {
    pub fn new() -> Self {
        Self {
            pipe_name: current_user_pipe_name(),
        }
    }

    fn connect(&self) -> Result<HANDLE, String> {
        let wide_name = to_wide(&self.pipe_name);

        for attempt in 0..3 {
            let handle = unsafe {
                CreateFileW(
                    wide_name.as_ptr(),
                    GENERIC_READ | GENERIC_WRITE,
                    0,
                    null(),
                    OPEN_EXISTING,
                    FILE_ATTRIBUTE_NORMAL,
                    null_mut(),
                )
            };

            if handle != INVALID_HANDLE_VALUE && !handle.is_null() {
                return Ok(handle);
            }

            let err = unsafe { GetLastError() };
            if err == ERROR_PIPE_BUSY && attempt < 2 {
                unsafe {
                    WaitNamedPipeW(wide_name.as_ptr(), 3_000);
                }
                continue;
            }
            if err == ERROR_FILE_NOT_FOUND {
                return Err(
                    "AwakeDog が起動していないか、設定画面で「MCP サーバー連携を有効にする」がオフになっています。AwakeDog を起動し、設定画面で MCP 連携を有効にして「保存して適用」を押してください。"
                        .to_string(),
                );
            }
            return Err(format!(
                "AwakeDog のローカル IPC パイプへの接続に失敗しました (Win32 error {err})。"
            ));
        }

        Err("AwakeDog のローカル IPC パイプがビジー状態です。しばらくしてから再試行してください。".to_string())
    }
}

impl McpBackend for NamedPipeMcpBackend {
    fn execute(&self, request: IpcRequest) -> Result<IpcResponse, String> {
        let handle = self.connect()?;

        let mut payload = serde_json::to_string(&request)
            .map_err(|e| format!("リクエストのシリアライズに失敗しました: {e}"))?;
        payload.push('\n');

        let result = (|| {
            write_all_to_handle(handle, payload.as_bytes())?;
            unsafe {
                FlushFileBuffers(handle);
            }
            let reply_line = read_line_from_handle(handle, MAX_IPC_LINE_BYTES)?;
            serde_json::from_str::<IpcResponse>(&reply_line)
                .map_err(|e| format!("AwakeDog からの応答解析に失敗しました: {e}"))
        })();

        unsafe {
            CloseHandle(handle);
        }

        result
    }
}

pub fn run_mcp_stdio_server() {
    let backend = NamedPipeMcpBackend::new();
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let _ = run_mcp_stdio_loop(stdin.lock(), stdout.lock(), &backend);
}

fn write_all_to_handle(handle: HANDLE, data: &[u8]) -> Result<(), String> {
    let mut offset = 0;
    while offset < data.len() {
        let mut written = 0u32;
        let ok = unsafe {
            WriteFile(
                handle,
                data[offset..].as_ptr(),
                (data.len() - offset) as u32,
                &mut written,
                null_mut(),
            )
        };
        if ok == 0 || written == 0 {
            let err = unsafe { GetLastError() };
            return Err(format!("パイプへの書き込みに失敗しました (Win32 error {err})。"));
        }
        offset += written as usize;
    }
    Ok(())
}

fn read_line_from_handle(handle: HANDLE, max_bytes: usize) -> Result<String, String> {
    let mut out = Vec::with_capacity(256);
    let mut buf = [0u8; 512];

    loop {
        let mut read = 0u32;
        let ok = unsafe {
            ReadFile(
                handle,
                buf.as_mut_ptr(),
                buf.len() as u32,
                &mut read,
                null_mut(),
            )
        };
        if ok == 0 || read == 0 {
            break;
        }
        let slice = &buf[..read as usize];
        if let Some(pos) = slice.iter().position(|&b| b == b'\n') {
            out.extend_from_slice(&slice[..pos]);
            break;
        }
        out.extend_from_slice(slice);
        if out.len() >= max_bytes {
            return Err("IPC メッセージが最大サイズを超えました。".to_string());
        }
    }

    String::from_utf8(out).map_err(|e| format!("IPC メッセージの UTF-8 変換に失敗しました: {e}"))
}
