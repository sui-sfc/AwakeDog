use std::os::windows::process::CommandExt;
use std::process::Command;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Schedules a Windows shutdown after `delay_secs` seconds without flashing a console window.
pub fn schedule_shutdown(delay_secs: u32) -> Result<(), String> {
    let comment = format!(
        "AwakeDog: Discord からの操作により {} 秒後にシャットダウンします。",
        delay_secs
    );
    let output = Command::new("shutdown.exe")
        .args(["/s", "/t", &delay_secs.to_string(), "/c", &comment])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("shutdown.exe の起動に失敗しました: {e}"))?;

    if output.status.success() {
        Ok(())
    } else {
        let code = output.status.code().unwrap_or(-1);
        if code == 1190 {
            Err("すでにシャットダウンが予約されています。".to_string())
        } else {
            Err(format!(
                "シャットダウンの予約に失敗しました (exit code {code})。"
            ))
        }
    }
}

/// Aborts a previously scheduled Windows shutdown (`shutdown.exe /a`).
pub fn abort_shutdown() -> Result<(), String> {
    let output = Command::new("shutdown.exe")
        .arg("/a")
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("shutdown.exe の起動に失敗しました: {e}"))?;

    if output.status.success() {
        Ok(())
    } else {
        let code = output.status.code().unwrap_or(-1);
        if code == 1116 {
            Err("現在予約されているシャットダウンはありません。".to_string())
        } else {
            Err(format!(
                "シャットダウンの中止に失敗しました (exit code {code})。"
            ))
        }
    }
}
