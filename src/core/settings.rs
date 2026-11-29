use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::core::matcher;

pub const MIN_POLL_INTERVAL_SECONDS: u32 = 1;
pub const MAX_POLL_INTERVAL_SECONDS: u32 = 300;
pub const DEFAULT_POLL_INTERVAL_SECONDS: u32 = 5;

pub const MIN_DISCORD_INTERVAL_MINUTES: u32 = 1;
pub const MAX_DISCORD_INTERVAL_MINUTES: u32 = 1_440;
pub const DEFAULT_DISCORD_INTERVAL_MINUTES: u32 = 30;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub target_processes: Vec<String>,
    pub sleep_prevention_enabled: bool,
    pub prevent_display_sleep: bool,
    pub poll_interval_seconds: u32,
    pub discord_webhook_enabled: bool,
    pub discord_webhook_url: String,
    pub discord_interval_minutes: u32,
    pub notify_on_state_change: bool,
    pub device_name: String,
    pub start_with_windows: bool,
    pub start_minimized: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            target_processes: Vec::new(),
            sleep_prevention_enabled: true,
            prevent_display_sleep: false,
            poll_interval_seconds: DEFAULT_POLL_INTERVAL_SECONDS,
            discord_webhook_enabled: true,
            discord_webhook_url: String::new(),
            discord_interval_minutes: DEFAULT_DISCORD_INTERVAL_MINUTES,
            notify_on_state_change: true,
            device_name: String::new(),
            start_with_windows: false,
            start_minimized: false,
        }
    }
}

impl AppSettings {
    pub fn normalized(&self) -> Self {
        let mut seen = HashSet::new();
        let mut targets = Vec::new();
        for raw in &self.target_processes {
            let key = matcher::normalize_key(raw);
            if !key.is_empty() && seen.insert(key) {
                targets.push(matcher::format_display_name(raw));
            }
        }

        Self {
            target_processes: targets,
            sleep_prevention_enabled: self.sleep_prevention_enabled,
            prevent_display_sleep: self.prevent_display_sleep,
            poll_interval_seconds: self
                .poll_interval_seconds
                .clamp(MIN_POLL_INTERVAL_SECONDS, MAX_POLL_INTERVAL_SECONDS),
            discord_webhook_enabled: self.discord_webhook_enabled,
            discord_webhook_url: self.discord_webhook_url.trim().to_string(),
            discord_interval_minutes: self
                .discord_interval_minutes
                .clamp(MIN_DISCORD_INTERVAL_MINUTES, MAX_DISCORD_INTERVAL_MINUTES),
            notify_on_state_change: self.notify_on_state_change,
            device_name: self.device_name.trim().to_string(),
            start_with_windows: self.start_with_windows,
            start_minimized: self.start_minimized,
        }
    }

    pub fn effective_device_name(&self) -> String {
        let trimmed = self.device_name.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
        std::env::var("COMPUTERNAME")
            .or_else(|_| std::env::var("HOSTNAME"))
            .unwrap_or_else(|_| "Windows-PC".to_string())
    }
}

#[derive(Debug, Clone)]
pub struct SettingsStore {
    file_path: PathBuf,
}

impl SettingsStore {
    pub fn new(custom_path: Option<PathBuf>) -> Self {
        let file_path = custom_path.unwrap_or_else(default_settings_path);
        Self { file_path }
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn path(&self) -> &Path {
        &self.file_path
    }

    pub fn exists(&self) -> bool {
        self.file_path.exists()
    }

    pub fn load(&self) -> AppSettings {
        match fs::read_to_string(&self.file_path) {
            Ok(content) => serde_json::from_str::<AppSettings>(&content)
                .map(|s| s.normalized())
                .unwrap_or_default(),
            Err(_) => AppSettings::default(),
        }
    }

    pub fn save(&self, settings: &AppSettings) -> Result<(), String> {
        let normalized = settings.normalized();
        if let Some(parent) = self.file_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("設定ディレクトリの作成に失敗しました: {e}"))?;
        }

        let json = serde_json::to_string_pretty(&normalized)
            .map_err(|e| format!("設定のシリアライズに失敗しました: {e}"))?;

        let temp_path = self.file_path.with_extension("json.tmp");
        fs::write(&temp_path, json)
            .map_err(|e| format!("設定ファイルの一時書き込みに失敗しました: {e}"))?;

        if fs::rename(&temp_path, &self.file_path).is_err() {
            // Windows fs::rename fails if destination exists; remove and rename as fallback.
            let _ = fs::remove_file(&self.file_path);
            fs::rename(&temp_path, &self.file_path)
                .map_err(|e| format!("設定ファイルの保存に失敗しました: {e}"))?;
        }

        Ok(())
    }
}

fn default_settings_path() -> PathBuf {
    if let Ok(appdata) = std::env::var("APPDATA") {
        if !appdata.trim().is_empty() {
            return PathBuf::from(appdata).join("AwakeDog").join("settings.json");
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        if !home.trim().is_empty() {
            return PathBuf::from(home)
                .join(".config")
                .join("AwakeDog")
                .join("settings.json");
        }
    }
    PathBuf::from("settings.json")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_settings_path(tag: &str) -> PathBuf {
        std::env::temp_dir()
            .join(format!("awakedog_test_{tag}_{}", std::process::id()))
            .join("settings.json")
    }

    #[test]
    fn load_returns_defaults_when_missing() {
        let path = temp_settings_path("missing");
        let _ = fs::remove_file(&path);
        let store = SettingsStore::new(Some(path));
        assert!(!store.exists());
        let s = store.load();
        assert!(s.sleep_prevention_enabled);
        assert!(s.discord_webhook_enabled);
        assert_eq!(s.poll_interval_seconds, DEFAULT_POLL_INTERVAL_SECONDS);
        assert_eq!(s.discord_interval_minutes, DEFAULT_DISCORD_INTERVAL_MINUTES);
    }

    #[test]
    fn save_and_load_round_trips_normalized_values() {
        let path = temp_settings_path("roundtrip");
        let store = SettingsStore::new(Some(path.clone()));

        let input = AppSettings {
            target_processes: vec![
                "blender".into(),
                "BLENDER.EXE".into(),
                "  obs64.exe  ".into(),
            ],
            sleep_prevention_enabled: false,
            prevent_display_sleep: true,
            poll_interval_seconds: 9999,
            discord_webhook_enabled: false,
            discord_webhook_url: "  https://discord.com/api/webhooks/123/abc  ".into(),
            discord_interval_minutes: 0,
            notify_on_state_change: false,
            device_name: "  Workstation-01  ".into(),
            start_with_windows: true,
            start_minimized: true,
        };

        store.save(&input).expect("save succeeds");
        assert!(store.exists());

        let loaded = store.load();
        assert_eq!(loaded.target_processes, vec!["blender.exe", "obs64.exe"]);
        assert!(!loaded.sleep_prevention_enabled);
        assert!(loaded.prevent_display_sleep);
        assert_eq!(loaded.poll_interval_seconds, MAX_POLL_INTERVAL_SECONDS);
        assert!(!loaded.discord_webhook_enabled);
        assert_eq!(
            loaded.discord_webhook_url,
            "https://discord.com/api/webhooks/123/abc"
        );
        assert_eq!(loaded.discord_interval_minutes, MIN_DISCORD_INTERVAL_MINUTES);
        assert!(!loaded.notify_on_state_change);
        assert_eq!(loaded.device_name, "Workstation-01");
        assert!(loaded.start_with_windows);
        assert!(loaded.start_minimized);

        if let Some(dir) = path.parent() {
            let _ = fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn load_falls_back_on_corrupt_json() {
        let path = temp_settings_path("corrupt");
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).unwrap();
        }
        fs::write(&path, "{ invalid json !!!").unwrap();

        let store = SettingsStore::new(Some(path.clone()));
        let loaded = store.load();
        assert!(loaded.sleep_prevention_enabled);
        assert_eq!(loaded.discord_interval_minutes, DEFAULT_DISCORD_INTERVAL_MINUTES);

        if let Some(dir) = path.parent() {
            let _ = fs::remove_dir_all(dir);
        }
    }
}
