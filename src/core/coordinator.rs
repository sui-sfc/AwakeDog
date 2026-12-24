use std::time::Duration;

use crate::core::discord::{
    DiscordTarget, NotificationKind, NotificationPayload, NotificationResult,
};
use crate::core::matcher;
use crate::core::settings::{AppSettings, DiscordMode};
use crate::core::time_fmt::now_epoch_secs;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AwakeState {
    Disabled,
    Idle,
    PreventingSleep,
}

#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunningProcessInfo {
    pub process_name: String,
    pub display_name: String,
    pub window_title: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonitorSnapshot {
    pub state: AwakeState,
    pub sleep_prevention_enabled: bool,
    pub prevent_display_sleep: bool,
    pub discord_mode: DiscordMode,
    pub discord_webhook_enabled: bool,
    pub is_webhook_configured: bool,
    pub matched_processes: Vec<String>,
    pub prevention_started_at_secs: Option<u64>,
    pub active_duration: Duration,
    pub last_checked_at_secs: Option<u64>,
    pub last_notification_sent_at_secs: Option<u64>,
    pub next_notification_at_secs: Option<u64>,
    pub last_notification_error: Option<String>,
}

impl MonitorSnapshot {
    pub fn initial(settings: &AppSettings) -> Self {
        Self {
            state: if settings.sleep_prevention_enabled {
                AwakeState::Idle
            } else {
                AwakeState::Disabled
            },
            sleep_prevention_enabled: settings.sleep_prevention_enabled,
            prevent_display_sleep: settings.prevent_display_sleep,
            discord_mode: settings.discord_mode,
            discord_webhook_enabled: settings.discord_webhook_enabled,
            is_webhook_configured: settings.is_discord_configured(),
            matched_processes: Vec::new(),
            prevention_started_at_secs: None,
            active_duration: Duration::ZERO,
            last_checked_at_secs: None,
            last_notification_sent_at_secs: None,
            next_notification_at_secs: None,
            last_notification_error: None,
        }
    }
}

pub trait Clock: Send + Sync {
    fn now_epoch_secs(&self) -> u64;
}

pub struct SystemClock;

impl Clock for SystemClock {
    fn now_epoch_secs(&self) -> u64 {
        now_epoch_secs()
    }
}

pub trait ProcessScanner: Send + Sync {
    fn get_running_process_names(&self) -> Vec<String>;
    #[cfg_attr(not(windows), allow(dead_code))]
    fn get_running_processes(&self) -> Vec<RunningProcessInfo>;
}

pub trait SleepPreventer: Send + Sync {
    fn is_preventing_sleep(&self) -> bool;
    fn is_preventing_display_sleep(&self) -> bool;
    fn set_sleep_prevention(&self, prevent_system: bool, prevent_display: bool);
}

pub trait WebhookNotifier: Send + Sync {
    fn send(&self, target: &DiscordTarget, payload: &NotificationPayload) -> NotificationResult;
}

pub struct AwakeCoordinator<P, S, W, C = SystemClock>
where
    P: ProcessScanner,
    S: SleepPreventer,
    W: WebhookNotifier,
    C: Clock,
{
    process_scanner: P,
    sleep_preventer: S,
    webhook_notifier: W,
    clock: C,

    settings: AppSettings,
    snapshot: MonitorSnapshot,
    prevention_started_at_secs: Option<u64>,
    last_checked_at_secs: Option<u64>,
    last_notification_sent_at_secs: Option<u64>,
    last_heartbeat_reference_secs: Option<u64>,
    next_notification_at_secs: Option<u64>,
    last_notification_error: Option<String>,
    last_matched_processes: Vec<String>,
}

impl<P, S, W, C> AwakeCoordinator<P, S, W, C>
where
    P: ProcessScanner,
    S: SleepPreventer,
    W: WebhookNotifier,
    C: Clock,
{
    pub fn new(
        initial_settings: AppSettings,
        process_scanner: P,
        sleep_preventer: S,
        webhook_notifier: W,
        clock: C,
    ) -> Self {
        let settings = initial_settings.normalized();
        let snapshot = MonitorSnapshot::initial(&settings);
        Self {
            process_scanner,
            sleep_preventer,
            webhook_notifier,
            clock,
            settings,
            snapshot,
            prevention_started_at_secs: None,
            last_checked_at_secs: None,
            last_notification_sent_at_secs: None,
            last_heartbeat_reference_secs: None,
            next_notification_at_secs: None,
            last_notification_error: None,
            last_matched_processes: Vec::new(),
        }
    }

    pub fn current_snapshot(&self) -> MonitorSnapshot {
        self.snapshot.clone()
    }

    pub fn poll(&mut self) -> MonitorSnapshot {
        self.evaluate(None, false)
    }

    #[cfg(test)]
    pub fn update_settings(&mut self, new_settings: AppSettings) -> MonitorSnapshot {
        self.update_settings_with_options(new_settings, None, false)
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn update_settings_with_options(
        &mut self,
        new_settings: AppSettings,
        manual_stop_reason: Option<&str>,
        suppress_state_notification: bool,
    ) -> MonitorSnapshot {
        let previous = self.settings.clone();
        let normalized = new_settings.normalized();
        self.settings = normalized.clone();

        let stop_reason = if previous.sleep_prevention_enabled && !normalized.sleep_prevention_enabled
        {
            Some(manual_stop_reason.unwrap_or("スリープ防止機能が手動でオフにされました。"))
        } else {
            None
        };

        if let Some(started_at) = self.prevention_started_at_secs {
            if normalized.sleep_prevention_enabled {
                let discord_ready =
                    normalized.discord_webhook_enabled && normalized.is_discord_configured();
                if !discord_ready {
                    self.next_notification_at_secs = None;
                } else if !previous.discord_webhook_enabled
                    || previous.discord_interval_minutes != normalized.discord_interval_minutes
                    || self.next_notification_at_secs.is_none()
                {
                    let now = self.clock.now_epoch_secs();
                    let interval = u64::from(normalized.discord_interval_minutes) * 60;
                    let reference = self.last_heartbeat_reference_secs.unwrap_or(started_at);
                    let candidate = reference.saturating_add(interval);
                    self.next_notification_at_secs = Some(if candidate <= now {
                        now.saturating_add(interval)
                    } else {
                        candidate
                    });
                }
            }
        }

        self.evaluate(stop_reason, suppress_state_notification)
    }

    pub fn send_test_notification(
        &mut self,
        target_override: Option<DiscordTarget>,
        device_name_override: Option<&str>,
    ) -> NotificationResult {
        let now = self.clock.now_epoch_secs();
        let target = target_override.unwrap_or_else(|| self.current_discord_target());

        let device_name = device_name_override
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| self.settings.effective_device_name());

        let active_duration = self
            .prevention_started_at_secs
            .map(|start| Duration::from_secs(now.saturating_sub(start)))
            .unwrap_or(Duration::ZERO);

        let payload = NotificationPayload {
            kind: NotificationKind::Test,
            device_name,
            active_processes: self.last_matched_processes.clone(),
            active_duration,
            prevent_display_sleep: self.settings.prevent_display_sleep,
            heartbeat_interval_minutes: self.settings.discord_interval_minutes,
            timestamp_epoch_secs: now,
            reason: None,
        };

        let result = self.webhook_notifier.send(&target, &payload);
        if result.success {
            self.last_notification_sent_at_secs = Some(now);
            self.last_notification_error = None;
        } else {
            self.last_notification_error = result.error_message.clone();
        }

        self.build_snapshot(now);
        result
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn release_sleep(&self) {
        self.sleep_preventer.set_sleep_prevention(false, false);
    }

    fn current_discord_target(&self) -> DiscordTarget {
        match self.settings.discord_mode {
            DiscordMode::Webhook => DiscordTarget::Webhook {
                url: self.settings.discord_webhook_url.clone(),
            },
            DiscordMode::Bot => DiscordTarget::Bot {
                token: self.settings.discord_bot_token.clone(),
                channel_id: self.settings.discord_channel_id.clone(),
                sleep_prevention_enabled: self.settings.sleep_prevention_enabled,
                allow_remote_shutdown: self.settings.allow_remote_shutdown,
            },
        }
    }

    fn evaluate(
        &mut self,
        stop_reason_override: Option<&str>,
        suppress_state_notification: bool,
    ) -> MonitorSnapshot {
        let now = self.clock.now_epoch_secs();
        self.last_checked_at_secs = Some(now);

        let was_preventing = self.prevention_started_at_secs.is_some();
        let previous_matched = self.last_matched_processes.clone();
        let discord_configured = self.settings.is_discord_configured();
        let can_send_discord = self.settings.discord_webhook_enabled && discord_configured;
        let interval_secs = u64::from(self.settings.discord_interval_minutes) * 60;

        if !self.settings.sleep_prevention_enabled {
            if was_preventing || self.sleep_preventer.is_preventing_sleep() {
                let duration = self
                    .prevention_started_at_secs
                    .map(|start| Duration::from_secs(now.saturating_sub(start)))
                    .unwrap_or(Duration::ZERO);

                self.sleep_preventer.set_sleep_prevention(false, false);
                self.prevention_started_at_secs = None;
                self.last_heartbeat_reference_secs = None;
                self.next_notification_at_secs = None;
                self.last_matched_processes.clear();

                if was_preventing
                    && can_send_discord
                    && self.settings.notify_on_state_change
                    && !suppress_state_notification
                {
                    let payload = NotificationPayload {
                        kind: NotificationKind::PreventionStopped,
                        device_name: self.settings.effective_device_name(),
                        active_processes: previous_matched,
                        active_duration: duration,
                        prevent_display_sleep: self.settings.prevent_display_sleep,
                        heartbeat_interval_minutes: self.settings.discord_interval_minutes,
                        timestamp_epoch_secs: now,
                        reason: Some(
                            stop_reason_override
                                .unwrap_or("スリープ防止機能がオフになりました。")
                                .to_string(),
                        ),
                    };
                    self.send_and_record(&payload, now);
                }
            } else {
                self.last_matched_processes.clear();
                self.next_notification_at_secs = None;
            }

            return self.build_snapshot(now);
        }

        let running = self.process_scanner.get_running_process_names();
        let matched = matcher::find_matches(&self.settings.target_processes, &running);

        if !matched.is_empty() {
            self.last_matched_processes = matched.clone();

            if !was_preventing {
                self.sleep_preventer
                    .set_sleep_prevention(true, self.settings.prevent_display_sleep);
                self.prevention_started_at_secs = Some(now);
                self.last_heartbeat_reference_secs = Some(now);
                self.next_notification_at_secs = if can_send_discord {
                    Some(now.saturating_add(interval_secs))
                } else {
                    None
                };

                if can_send_discord
                    && self.settings.notify_on_state_change
                    && !suppress_state_notification
                {
                    let payload = NotificationPayload {
                        kind: NotificationKind::PreventionStarted,
                        device_name: self.settings.effective_device_name(),
                        active_processes: matched,
                        active_duration: Duration::ZERO,
                        prevent_display_sleep: self.settings.prevent_display_sleep,
                        heartbeat_interval_minutes: self.settings.discord_interval_minutes,
                        timestamp_epoch_secs: now,
                        reason: None,
                    };
                    self.send_and_record(&payload, now);
                }
            } else {
                if !self.sleep_preventer.is_preventing_sleep()
                    || self.sleep_preventer.is_preventing_display_sleep()
                        != self.settings.prevent_display_sleep
                {
                    self.sleep_preventer
                        .set_sleep_prevention(true, self.settings.prevent_display_sleep);
                }

                if !can_send_discord {
                    self.next_notification_at_secs = None;
                } else {
                    let next = self
                        .next_notification_at_secs
                        .unwrap_or_else(|| now.saturating_add(interval_secs));
                    self.next_notification_at_secs = Some(next);

                    if now >= next {
                        let duration = self
                            .prevention_started_at_secs
                            .map(|start| Duration::from_secs(now.saturating_sub(start)))
                            .unwrap_or(Duration::ZERO);

                        self.last_heartbeat_reference_secs = Some(now);
                        self.next_notification_at_secs = Some(now.saturating_add(interval_secs));

                        let payload = NotificationPayload {
                            kind: NotificationKind::Heartbeat,
                            device_name: self.settings.effective_device_name(),
                            active_processes: matched,
                            active_duration: duration,
                            prevent_display_sleep: self.settings.prevent_display_sleep,
                            heartbeat_interval_minutes: self.settings.discord_interval_minutes,
                            timestamp_epoch_secs: now,
                            reason: None,
                        };
                        self.send_and_record(&payload, now);
                    }
                }
            }
        } else if was_preventing || self.sleep_preventer.is_preventing_sleep() {
            let duration = self
                .prevention_started_at_secs
                .map(|start| Duration::from_secs(now.saturating_sub(start)))
                .unwrap_or(Duration::ZERO);

            self.sleep_preventer.set_sleep_prevention(false, false);
            self.prevention_started_at_secs = None;
            self.last_heartbeat_reference_secs = None;
            self.next_notification_at_secs = None;
            self.last_matched_processes.clear();

            if was_preventing && can_send_discord && self.settings.notify_on_state_change {
                let payload = NotificationPayload {
                    kind: NotificationKind::PreventionStopped,
                    device_name: self.settings.effective_device_name(),
                    active_processes: previous_matched,
                    active_duration: duration,
                    prevent_display_sleep: self.settings.prevent_display_sleep,
                    heartbeat_interval_minutes: self.settings.discord_interval_minutes,
                    timestamp_epoch_secs: now,
                    reason: Some("監視対象アプリが終了しました。".to_string()),
                };
                self.send_and_record(&payload, now);
            }
        } else {
            self.last_matched_processes.clear();
            self.next_notification_at_secs = None;
        }

        self.build_snapshot(now)
    }

    fn send_and_record(&mut self, payload: &NotificationPayload, now: u64) {
        let target = self.current_discord_target();
        let result = self.webhook_notifier.send(&target, payload);
        if result.success {
            self.last_notification_sent_at_secs = Some(now);
            self.last_notification_error = None;
        } else {
            self.last_notification_error = result.error_message;
        }
    }

    fn build_snapshot(&mut self, now: u64) -> MonitorSnapshot {
        let state = if !self.settings.sleep_prevention_enabled {
            AwakeState::Disabled
        } else if self.prevention_started_at_secs.is_some() {
            AwakeState::PreventingSleep
        } else {
            AwakeState::Idle
        };

        let active_duration = self
            .prevention_started_at_secs
            .map(|start| Duration::from_secs(now.saturating_sub(start)))
            .unwrap_or(Duration::ZERO);

        let snapshot = MonitorSnapshot {
            state,
            sleep_prevention_enabled: self.settings.sleep_prevention_enabled,
            prevent_display_sleep: self.settings.prevent_display_sleep,
            discord_mode: self.settings.discord_mode,
            discord_webhook_enabled: self.settings.discord_webhook_enabled,
            is_webhook_configured: self.settings.is_discord_configured(),
            matched_processes: self.last_matched_processes.clone(),
            prevention_started_at_secs: self.prevention_started_at_secs,
            active_duration,
            last_checked_at_secs: self.last_checked_at_secs,
            last_notification_sent_at_secs: self.last_notification_sent_at_secs,
            next_notification_at_secs: self.next_notification_at_secs,
            last_notification_error: self.last_notification_error.clone(),
        };

        self.snapshot = snapshot.clone();
        snapshot
    }
}

impl<P, S, W, C> Drop for AwakeCoordinator<P, S, W, C>
where
    P: ProcessScanner,
    S: SleepPreventer,
    W: WebhookNotifier,
    C: Clock,
{
    fn drop(&mut self) {
        self.sleep_preventer.set_sleep_prevention(false, false);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use crate::core::discord::{is_valid_bot_token, is_valid_snowflake, is_valid_webhook_url};

    use super::*;

    const WEBHOOK_URL: &str = "https://discord.com/api/webhooks/111111/token";
    const BOT_TOKEN: &str = "MTIzNDU2Nzg5MDEyMzQ1Njc4.abcdef.1234567890";
    const CHANNEL_ID: &str = "123456789012345678";

    #[derive(Clone)]
    struct FakeClock(Arc<Mutex<u64>>);

    impl FakeClock {
        fn new(initial: u64) -> Self {
            Self(Arc::new(Mutex::new(initial)))
        }
        fn advance(&self, secs: u64) {
            *self.0.lock().unwrap() += secs;
        }
    }

    impl Clock for FakeClock {
        fn now_epoch_secs(&self) -> u64 {
            *self.0.lock().unwrap()
        }
    }

    #[derive(Clone)]
    struct FakeScanner(Arc<Mutex<Vec<String>>>);

    impl FakeScanner {
        fn new(initial: &[&str]) -> Self {
            Self(Arc::new(Mutex::new(
                initial.iter().map(|s| (*s).to_string()).collect(),
            )))
        }
        fn set(&self, running: &[&str]) {
            *self.0.lock().unwrap() = running.iter().map(|s| (*s).to_string()).collect();
        }
    }

    impl ProcessScanner for FakeScanner {
        fn get_running_process_names(&self) -> Vec<String> {
            self.0.lock().unwrap().clone()
        }
        fn get_running_processes(&self) -> Vec<RunningProcessInfo> {
            self.0
                .lock()
                .unwrap()
                .iter()
                .map(|p| RunningProcessInfo {
                    process_name: p.clone(),
                    display_name: format!("{p}.exe"),
                    window_title: None,
                })
                .collect()
        }
    }

    #[derive(Clone, Default)]
    struct FakeSleep(Arc<Mutex<(bool, bool)>>);

    impl SleepPreventer for FakeSleep {
        fn is_preventing_sleep(&self) -> bool {
            self.0.lock().unwrap().0
        }
        fn is_preventing_display_sleep(&self) -> bool {
            self.0.lock().unwrap().1
        }
        fn set_sleep_prevention(&self, prevent_system: bool, prevent_display: bool) {
            *self.0.lock().unwrap() = (prevent_system, prevent_system && prevent_display);
        }
    }

    #[derive(Clone, Default)]
    struct FakeNotifier(Arc<Mutex<Vec<(DiscordTarget, NotificationPayload)>>>);

    impl FakeNotifier {
        fn sent(&self) -> Vec<NotificationPayload> {
            self.0.lock().unwrap().iter().map(|(_, p)| p.clone()).collect()
        }
        fn sent_targets(&self) -> Vec<DiscordTarget> {
            self.0.lock().unwrap().iter().map(|(t, _)| t.clone()).collect()
        }
    }

    impl WebhookNotifier for FakeNotifier {
        fn send(&self, target: &DiscordTarget, payload: &NotificationPayload) -> NotificationResult {
            let valid = match target {
                DiscordTarget::Webhook { url } => is_valid_webhook_url(url),
                DiscordTarget::Bot {
                    token, channel_id, ..
                } => is_valid_bot_token(token) && is_valid_snowflake(channel_id),
            };
            if !valid {
                return NotificationResult::err("Invalid target", None);
            }
            self.0.lock().unwrap().push((target.clone(), payload.clone()));
            NotificationResult::ok(204)
        }
    }

    fn base_settings(targets: &[&str], interval_minutes: u32) -> AppSettings {
        AppSettings {
            target_processes: targets.iter().map(|s| (*s).to_string()).collect(),
            sleep_prevention_enabled: true,
            prevent_display_sleep: false,
            poll_interval_seconds: 5,
            discord_mode: DiscordMode::Webhook,
            discord_webhook_enabled: true,
            discord_webhook_url: WEBHOOK_URL.to_string(),
            discord_bot_token: String::new(),
            discord_channel_id: String::new(),
            discord_allowed_guild_ids: Vec::new(),
            discord_allowed_user_ids: Vec::new(),
            allow_remote_shutdown: false,
            discord_interval_minutes: interval_minutes,
            notify_on_state_change: true,
            device_name: "TestPC".to_string(),
            start_with_windows: false,
            start_minimized: false,
            mcp_enabled: false,
        }
    }

    #[test]
    fn idle_when_no_target_running_sends_nothing() {
        let clock = FakeClock::new(1_000_000);
        let scanner = FakeScanner::new(&["explorer", "chrome"]);
        let sleep = FakeSleep::default();
        let webhook = FakeNotifier::default();

        let mut coord = AwakeCoordinator::new(
            base_settings(&["blender.exe"], 30),
            scanner,
            sleep.clone(),
            webhook.clone(),
            clock.clone(),
        );

        let snap = coord.poll();
        assert_eq!(snap.state, AwakeState::Idle);
        assert!(!sleep.is_preventing_sleep());
        assert!(webhook.sent().is_empty());

        clock.advance(7_200);
        let snap2 = coord.poll();
        assert_eq!(snap2.state, AwakeState::Idle);
        assert!(webhook.sent().is_empty());
    }

    #[test]
    fn prevents_sleep_and_sends_heartbeats_only_while_target_running() {
        let clock = FakeClock::new(1_000_000);
        let scanner = FakeScanner::new(&["explorer"]);
        let sleep = FakeSleep::default();
        let webhook = FakeNotifier::default();

        let mut coord = AwakeCoordinator::new(
            base_settings(&["blender.exe"], 30),
            scanner.clone(),
            sleep.clone(),
            webhook.clone(),
            clock.clone(),
        );

        scanner.set(&["explorer", "Blender.exe"]);
        let s1 = coord.poll();
        assert_eq!(s1.state, AwakeState::PreventingSleep);
        assert!(sleep.is_preventing_sleep());
        assert_eq!(s1.matched_processes, vec!["blender.exe"]);
        assert_eq!(webhook.sent().len(), 1);
        assert_eq!(webhook.sent()[0].kind, NotificationKind::PreventionStarted);
        assert_eq!(s1.next_notification_at_secs, Some(1_000_000 + 1_800));

        clock.advance(900);
        coord.poll();
        assert_eq!(webhook.sent().len(), 1);

        clock.advance(900);
        let s2 = coord.poll();
        assert_eq!(webhook.sent().len(), 2);
        assert_eq!(webhook.sent()[1].kind, NotificationKind::Heartbeat);
        assert_eq!(webhook.sent()[1].active_duration, Duration::from_secs(1_800));
        assert_eq!(s2.next_notification_at_secs, Some(1_000_000 + 3_600));

        clock.advance(600);
        scanner.set(&["explorer"]);
        let s3 = coord.poll();
        assert_eq!(s3.state, AwakeState::Idle);
        assert!(!sleep.is_preventing_sleep());
        assert_eq!(s3.next_notification_at_secs, None);
        assert_eq!(webhook.sent().len(), 3);
        assert_eq!(webhook.sent()[2].kind, NotificationKind::PreventionStopped);
        assert_eq!(webhook.sent()[2].active_duration, Duration::from_secs(2_400));
    }

    #[test]
    fn bot_mode_sends_channel_messages_with_control_flags() {
        let clock = FakeClock::new(1_500_000);
        let scanner = FakeScanner::new(&["blender"]);
        let sleep = FakeSleep::default();
        let notifier = FakeNotifier::default();

        let mut settings = base_settings(&["blender.exe"], 15);
        settings.discord_mode = DiscordMode::Bot;
        settings.discord_bot_token = BOT_TOKEN.to_string();
        settings.discord_channel_id = CHANNEL_ID.to_string();
        settings.allow_remote_shutdown = true;

        let mut coord = AwakeCoordinator::new(
            settings,
            scanner,
            sleep.clone(),
            notifier.clone(),
            clock,
        );

        let snap = coord.poll();
        assert_eq!(snap.discord_mode, DiscordMode::Bot);
        assert!(snap.is_webhook_configured);
        assert!(sleep.is_preventing_sleep());

        let targets = notifier.sent_targets();
        assert_eq!(targets.len(), 1);
        assert_eq!(
            targets[0],
            DiscordTarget::Bot {
                token: BOT_TOKEN.to_string(),
                channel_id: CHANNEL_ID.to_string(),
                sleep_prevention_enabled: true,
                allow_remote_shutdown: true,
            }
        );
    }

    #[test]
    fn mid_run_toggle_disabling_discord_keeps_sleep_prevention_active() {
        let clock = FakeClock::new(2_000_000);
        let scanner = FakeScanner::new(&["obs64"]);
        let sleep = FakeSleep::default();
        let webhook = FakeNotifier::default();
        let mut settings = base_settings(&["obs64.exe"], 10);

        let mut coord = AwakeCoordinator::new(
            settings.clone(),
            scanner,
            sleep.clone(),
            webhook.clone(),
            clock.clone(),
        );

        coord.poll();
        assert!(sleep.is_preventing_sleep());
        assert_eq!(webhook.sent().len(), 1);

        settings.discord_webhook_enabled = false;
        let s_off = coord.update_settings(settings.clone());
        assert_eq!(s_off.state, AwakeState::PreventingSleep);
        assert!(sleep.is_preventing_sleep());
        assert_eq!(s_off.next_notification_at_secs, None);

        clock.advance(2_700);
        coord.poll();
        assert!(sleep.is_preventing_sleep());
        assert_eq!(webhook.sent().len(), 1);

        settings.discord_webhook_enabled = true;
        let s_on = coord.update_settings(settings);
        assert_eq!(
            s_on.next_notification_at_secs,
            Some(clock.now_epoch_secs() + 600)
        );

        clock.advance(600);
        coord.poll();
        assert_eq!(webhook.sent().len(), 2);
        assert_eq!(webhook.sent()[1].kind, NotificationKind::Heartbeat);
    }

    #[test]
    fn mid_run_toggle_disabling_sleep_prevention_immediately_releases_sleep() {
        let clock = FakeClock::new(3_000_000);
        let scanner = FakeScanner::new(&["blender"]);
        let sleep = FakeSleep::default();
        let webhook = FakeNotifier::default();
        let mut settings = base_settings(&["blender.exe"], 15);

        let mut coord = AwakeCoordinator::new(
            settings.clone(),
            scanner,
            sleep.clone(),
            webhook.clone(),
            clock.clone(),
        );

        coord.poll();
        assert!(sleep.is_preventing_sleep());
        assert_eq!(webhook.sent().len(), 1);

        clock.advance(300);
        settings.sleep_prevention_enabled = false;
        let s_off = coord.update_settings(settings.clone());
        assert_eq!(s_off.state, AwakeState::Disabled);
        assert!(!sleep.is_preventing_sleep());
        assert_eq!(webhook.sent().len(), 2);
        assert_eq!(webhook.sent()[1].kind, NotificationKind::PreventionStopped);
        assert!(webhook.sent()[1].reason.as_deref().unwrap().contains("手動"));

        clock.advance(1_800);
        coord.poll();
        assert!(!sleep.is_preventing_sleep());
        assert_eq!(webhook.sent().len(), 2);

        settings.sleep_prevention_enabled = true;
        let s_on = coord.update_settings(settings);
        assert_eq!(s_on.state, AwakeState::PreventingSleep);
        assert!(sleep.is_preventing_sleep());
        assert_eq!(webhook.sent().len(), 3);
    }

    #[test]
    fn test_notification_records_error_and_success() {
        let clock = FakeClock::new(4_000_000);
        let scanner = FakeScanner::new(&[]);
        let sleep = FakeSleep::default();
        let webhook = FakeNotifier::default();

        let mut coord = AwakeCoordinator::new(
            base_settings(&["blender.exe"], 30),
            scanner,
            sleep,
            webhook.clone(),
            clock.clone(),
        );

        let failed = coord.send_test_notification(
            Some(DiscordTarget::Webhook {
                url: "https://invalid.example/hook".into(),
            }),
            Some("MyPC"),
        );
        assert!(!failed.success);
        assert!(coord.current_snapshot().last_notification_error.is_some());

        clock.advance(10);
        let ok = coord.send_test_notification(
            Some(DiscordTarget::Webhook {
                url: WEBHOOK_URL.into(),
            }),
            Some("MyPC"),
        );
        assert!(ok.success);
        assert!(coord.current_snapshot().last_notification_error.is_none());
        assert_eq!(
            coord.current_snapshot().last_notification_sent_at_secs,
            Some(4_000_010)
        );
        assert_eq!(webhook.sent().len(), 1);
        assert_eq!(webhook.sent()[0].kind, NotificationKind::Test);
    }

    #[test]
    fn drop_always_releases_sleep_prevention() {
        let clock = FakeClock::new(5_000_000);
        let scanner = FakeScanner::new(&["blender"]);
        let sleep = FakeSleep::default();
        let webhook = FakeNotifier::default();

        {
            let mut coord = AwakeCoordinator::new(
                base_settings(&["blender.exe"], 30),
                scanner,
                sleep.clone(),
                webhook,
                clock,
            );
            coord.poll();
            assert!(sleep.is_preventing_sleep());
        }

        assert!(!sleep.is_preventing_sleep());
    }
}
