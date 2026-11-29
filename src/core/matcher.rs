use std::collections::HashSet;

/// Normalizes a process name or full executable path into a lowercase comparison key
/// without directory segments or a trailing `.exe` extension.
pub fn normalize_key(raw: &str) -> String {
    let mut trimmed = raw.trim().trim_matches(|c| c == '"' || c == '\'').trim();
    if trimmed.is_empty() {
        return String::new();
    }

    if let Some(pos) = trimmed.rfind(['\\', '/']) {
        if pos + 1 < trimmed.len() {
            trimmed = &trimmed[pos + 1..];
        }
    }

    let trimmed = strip_exe_suffix(trimmed).trim();
    trimmed.to_ascii_lowercase()
}

/// Formats a user-entered process name into a consistent display form ending with `.exe`.
pub fn format_display_name(raw: &str) -> String {
    let mut trimmed = raw.trim().trim_matches(|c| c == '"' || c == '\'').trim();
    if trimmed.is_empty() {
        return String::new();
    }

    if let Some(pos) = trimmed.rfind(['\\', '/']) {
        if pos + 1 < trimmed.len() {
            trimmed = &trimmed[pos + 1..];
        }
    }

    let base = strip_exe_suffix(trimmed).trim();
    if base.is_empty() {
        return String::new();
    }

    format!("{base}.exe")
}

/// Returns deduplicated, sorted target display names that match currently running processes.
pub fn find_matches<S1, S2>(configured_targets: &[S1], running_processes: &[S2]) -> Vec<String>
where
    S1: AsRef<str>,
    S2: AsRef<str>,
{
    let running_keys: HashSet<String> = running_processes
        .iter()
        .map(|p| normalize_key(p.as_ref()))
        .filter(|k| !k.is_empty())
        .collect();

    if running_keys.is_empty() {
        return Vec::new();
    }

    let mut seen = HashSet::new();
    let mut matched = Vec::new();

    for target in configured_targets {
        let key = normalize_key(target.as_ref());
        if !key.is_empty() && running_keys.contains(&key) && seen.insert(key) {
            matched.push(format_display_name(target.as_ref()));
        }
    }

    matched.sort_by_key(|s| s.to_ascii_lowercase());
    matched
}

fn strip_exe_suffix(s: &str) -> &str {
    if s.len() >= 4 && s[s.len() - 4..].eq_ignore_ascii_case(".exe") {
        &s[..s.len() - 4]
    } else {
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_key_handles_paths_quotes_and_case() {
        assert_eq!(normalize_key("blender.exe"), "blender");
        assert_eq!(normalize_key("BLENDER.EXE"), "blender");
        assert_eq!(normalize_key("blender"), "blender");
        assert_eq!(
            normalize_key("  \"C:\\Program Files\\Blender Foundation\\Blender.exe\"  "),
            "blender"
        );
        assert_eq!(normalize_key("/usr/bin/ffmpeg"), "ffmpeg");
        assert_eq!(normalize_key("   "), "");
    }

    #[test]
    fn format_display_name_adds_exe_suffix() {
        assert_eq!(format_display_name("obs64"), "obs64.exe");
        assert_eq!(format_display_name("OBS64.EXE"), "OBS64.exe");
        assert_eq!(format_display_name("C:\\Tools\\ffmpeg.exe"), "ffmpeg.exe");
        assert_eq!(format_display_name("   "), "");
    }

    #[test]
    fn find_matches_case_insensitive_and_deduplicated() {
        let targets = ["blender.exe", "BLENDER", "obs64", "notepad.exe"];
        let running = ["explorer", "Blender.exe", "OBS64", "chrome.exe"];
        let matched = find_matches(&targets, &running);
        assert_eq!(matched, vec!["blender.exe", "obs64.exe"]);
    }

    #[test]
    fn find_matches_empty_when_none_running() {
        let targets = ["blender.exe", "obs64.exe"];
        let running = ["explorer.exe", "chrome.exe"];
        assert!(find_matches(&targets, &running).is_empty());
    }
}
