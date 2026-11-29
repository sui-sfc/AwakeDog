use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Converts Unix epoch seconds into an ISO-8601 UTC string (`YYYY-MM-DDTHH:MM:SSZ`)
/// using Howard Hinnant's civil-from-days algorithm with zero external dependencies.
pub fn format_iso8601_utc(epoch_secs: u64) -> String {
    let days = (epoch_secs / 86_400) as i64;
    let secs_of_day = epoch_secs % 86_400;
    let hour = secs_of_day / 3_600;
    let minute = (secs_of_day % 3_600) / 60;
    let second = secs_of_day % 60;

    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };

    format!("{year:04}-{m:02}-{d:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// Formats a `Duration` as concise Japanese text (e.g. `1時間35分`, `2分5秒`, `45秒`).
pub fn format_duration_ja(duration: Duration) -> String {
    let total_secs = duration.as_secs();
    if total_secs >= 3_600 {
        let hours = total_secs / 3_600;
        let minutes = (total_secs % 3_600) / 60;
        format!("{hours}時間{minutes}分")
    } else if total_secs >= 60 {
        let minutes = total_secs / 60;
        let seconds = total_secs % 60;
        format!("{minutes}分{seconds}秒")
    } else {
        format!("{total_secs}秒")
    }
}

pub fn now_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or(Duration::ZERO)
        .as_secs()
}

/// Formats a Unix epoch timestamp as local `HH:MM:SS` on Windows, or UTC `HH:MM:SS` elsewhere.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn format_local_hms(epoch_secs: u64) -> String {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
        use windows_sys::Win32::System::Time::{
            FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime,
        };
        // Windows FILETIME epoch starts 1601-01-01 (11644473600 seconds before Unix epoch), in 100ns ticks.
        let ft_100ns = epoch_secs
            .saturating_add(11_644_473_600)
            .saturating_mul(10_000_000);
        let utc_ft = FILETIME {
            dwLowDateTime: (ft_100ns & 0xFFFF_FFFF) as u32,
            dwHighDateTime: (ft_100ns >> 32) as u32,
        };
        let mut utc_st: SYSTEMTIME = unsafe { std::mem::zeroed() };
        let mut local_st: SYSTEMTIME = unsafe { std::mem::zeroed() };
        unsafe {
            if FileTimeToSystemTime(&utc_ft, &mut utc_st) != 0
                && SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc_st, &mut local_st) != 0
            {
                return format!(
                    "{:02}:{:02}:{:02}",
                    local_st.wHour, local_st.wMinute, local_st.wSecond
                );
            }
        }
    }

    let secs_of_day = epoch_secs % 86_400;
    let h = secs_of_day / 3_600;
    let m = (secs_of_day % 3_600) / 60;
    let s = secs_of_day % 60;
    format!("{h:02}:{m:02}:{s:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_iso8601_utc_accurately() {
        assert_eq!(format_iso8601_utc(0), "1970-01-01T00:00:00Z");
        // 2026-11-29T10:15:30Z
        assert_eq!(format_iso8601_utc(1_795_947_330), "2026-11-29T10:15:30Z");
        // Leap day: 2024-02-29T23:59:59Z
        assert_eq!(format_iso8601_utc(1_709_251_199), "2024-02-29T23:59:59Z");
    }

    #[test]
    fn formats_japanese_duration() {
        assert_eq!(format_duration_ja(Duration::from_secs(0)), "0秒");
        assert_eq!(format_duration_ja(Duration::from_secs(45)), "45秒");
        assert_eq!(format_duration_ja(Duration::from_secs(125)), "2分5秒");
        assert_eq!(format_duration_ja(Duration::from_secs(5_700)), "1時間35分");
    }
}
