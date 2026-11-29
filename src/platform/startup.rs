use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ,
};

use crate::platform::win_util::to_wide;

const RUN_SUBKEY: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run";
const APP_VALUE_NAME: &str = "AwakeDog";

pub fn is_enabled() -> bool {
    let subkey = to_wide(RUN_SUBKEY);
    let value_name = to_wide(APP_VALUE_NAME);
    let mut hkey: HKEY = null_mut();

    unsafe {
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            KEY_QUERY_VALUE,
            &mut hkey,
        ) != ERROR_SUCCESS
        {
            return false;
        }

        let mut size: u32 = 0;
        let status = RegQueryValueExW(
            hkey,
            value_name.as_ptr(),
            null_mut(),
            null_mut(),
            null_mut(),
            &mut size,
        );
        RegCloseKey(hkey);

        status == ERROR_SUCCESS && size > 2
    }
}

pub fn set_enabled(enable: bool) -> Result<(), String> {
    let subkey = to_wide(RUN_SUBKEY);
    let value_name = to_wide(APP_VALUE_NAME);
    let mut hkey: HKEY = null_mut();

    unsafe {
        let open_status = RegCreateKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            null_mut(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            null_mut(),
            &mut hkey,
            null_mut(),
        );
        if open_status != ERROR_SUCCESS {
            return Err(format!(
                "スタートアップのレジストリキーを開けませんでした (code {open_status})。"
            ));
        }

        let result = if enable {
            let exe_path = std::env::current_exe()
                .map_err(|e| format!("実行ファイルのパスを取得できませんでした: {e}"))?;
            let command = format!("\"{}\" --minimized", exe_path.display());
            let wide = to_wide(&command);
            let byte_len = (wide.len() * std::mem::size_of::<u16>()) as u32;
            let status = RegSetValueExW(
                hkey,
                value_name.as_ptr(),
                0,
                REG_SZ,
                wide.as_ptr() as *const u8,
                byte_len,
            );
            if status == ERROR_SUCCESS {
                Ok(())
            } else {
                Err(format!("自動起動の登録に失敗しました (code {status})。"))
            }
        } else {
            let status = RegDeleteValueW(hkey, value_name.as_ptr());
            if status == ERROR_SUCCESS || status == ERROR_FILE_NOT_FOUND {
                Ok(())
            } else {
                Err(format!("自動起動の解除に失敗しました (code {status})。"))
            }
        };

        RegCloseKey(hkey);
        result
    }
}
