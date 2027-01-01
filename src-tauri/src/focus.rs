use crate::platform;
use crate::state::{SharedAppState, EVENT_FOCUS_STATUS};
use chrono::{
    DateTime, Datelike, Duration as ChronoDuration, Local, NaiveDateTime, NaiveTime, TimeZone,
};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter};

pub const FOCUS_ENGINE_INTERVAL_SECS: u64 = 30;
const TRAY_ID: &str = "darkdev-tray";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FocusConfig {
    #[serde(default)]
    pub silent_hours: SilentHoursConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SilentHoursConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_start")]
    pub start: String,
    #[serde(default = "default_end")]
    pub end: String,
    #[serde(default = "default_days")]
    pub days: Vec<u8>,
    #[serde(default)]
    pub allow_finish_sound: bool,
}

impl Default for SilentHoursConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            start: default_start(),
            end: default_end(),
            days: default_days(),
            allow_finish_sound: false,
        }
    }
}

fn default_start() -> String {
    "22:00".to_string()
}

fn default_end() -> String {
    "08:00".to_string()
}

fn default_days() -> Vec<u8> {
    (0..7).collect()
}

impl SilentHoursConfig {
    pub fn start_time(&self) -> Option<NaiveTime> {
        parse_time(&self.start)
    }

    pub fn end_time(&self) -> Option<NaiveTime> {
        parse_time(&self.end)
    }

    pub fn normalized_days(&self) -> Vec<u8> {
        self.days.iter().copied().filter(|day| *day < 7).collect()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FocusStatus {
    pub silent_hours_active: bool,
    pub silent_hours_enabled: bool,
    pub allow_finish_sound: bool,
    pub until: Option<String>,
    pub snooze_until: Option<String>,
    pub reason: Option<String>,
}

impl FocusStatus {
    fn inactive(config: &FocusConfig) -> Self {
        Self {
            silent_hours_active: false,
            silent_hours_enabled: config.silent_hours.enabled,
            allow_finish_sound: config.silent_hours.allow_finish_sound,
            until: None,
            snooze_until: None,
            reason: None,
        }
    }
}

pub struct FocusManager {
    config: Mutex<FocusConfig>,
    override_until: Mutex<Option<DateTime<Local>>>,
    last_status: Mutex<FocusStatus>,
}

impl FocusManager {
    pub fn new(config: FocusConfig) -> Self {
        let status = FocusStatus::inactive(&config);
        Self {
            config: Mutex::new(config),
            override_until: Mutex::new(None),
            last_status: Mutex::new(status),
        }
    }

    pub fn config(&self) -> FocusConfig {
        self.config
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }

    pub fn set_config(&self, config: FocusConfig) {
        if let Ok(mut guard) = self.config.lock() {
            *guard = config;
        }
    }

    pub fn override_until(&self) -> Option<DateTime<Local>> {
        self.override_until.lock().ok().and_then(|guard| *guard)
    }

    pub fn set_override(&self, until: Option<DateTime<Local>>) {
        if let Ok(mut guard) = self.override_until.lock() {
            *guard = until;
        }
    }

    pub fn status(&self) -> FocusStatus {
        self.last_status
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }

    fn store_status(&self, status: &FocusStatus) {
        if let Ok(mut guard) = self.last_status.lock() {
            *guard = status.clone();
        }
    }
}

fn parse_time(value: &str) -> Option<NaiveTime> {
    let trimmed = value.trim();
    NaiveTime::parse_from_str(trimmed, "%H:%M")
        .or_else(|_| NaiveTime::parse_from_str(trimmed, "%H:%M:%S"))
        .ok()
}

fn format_hm(value: &DateTime<Local>) -> String {
    value.format("%H:%M").to_string()
}

/// Evaluates Silent Hours against local time, including ranges that cross midnight.
pub fn is_active_at(
    now: DateTime<Local>,
    config: &SilentHoursConfig,
    override_until: Option<DateTime<Local>>,
) -> bool {
    is_active_naive(
        now.naive_local(),
        config,
        override_until.map(|value| value.naive_local()),
    )
}

fn is_active_naive(
    now: NaiveDateTime,
    config: &SilentHoursConfig,
    override_until: Option<NaiveDateTime>,
) -> bool {
    if !config.enabled {
        return false;
    }
    if let Some(until) = override_until {
        if now < until {
            return false;
        }
    }

    let (Some(start), Some(end)) = (config.start_time(), config.end_time()) else {
        return false;
    };
    if start == end {
        return false;
    }

    let days = config.normalized_days();
    if days.is_empty() {
        return false;
    }

    let today = now.weekday().num_days_from_monday() as u8;
    let yesterday = (today + 6) % 7;
    let time = now.time();

    if start < end {
        days.contains(&today) && time >= start && time < end
    } else {
        (days.contains(&today) && time >= start) || (days.contains(&yesterday) && time < end)
    }
}

fn active_window_end_naive(
    now: NaiveDateTime,
    config: &SilentHoursConfig,
) -> Option<NaiveDateTime> {
    if !is_active_naive(now, config, None) {
        return None;
    }

    let start = config.start_time()?;
    let end = config.end_time()?;

    if start < end {
        Some(now.date().and_time(end))
    } else if now.time() >= start {
        Some((now.date() + ChronoDuration::days(1)).and_time(end))
    } else {
        Some(now.date().and_time(end))
    }
}

fn active_window_end(now: DateTime<Local>, config: &SilentHoursConfig) -> Option<DateTime<Local>> {
    active_window_end_naive(now.naive_local(), config)
        .and_then(|value| Local.from_local_datetime(&value).earliest())
}

fn next_window_end_naive(now: NaiveDateTime, config: &SilentHoursConfig) -> Option<NaiveDateTime> {
    if !config.enabled {
        return None;
    }

    let start = config.start_time()?;
    let end = config.end_time()?;
    if start == end {
        return None;
    }

    let days = config.normalized_days();
    if days.is_empty() {
        return None;
    }

    if is_active_naive(now, config, None) {
        return active_window_end_naive(now, config);
    }

    for offset in 0..=7 {
        let date = now.date() + ChronoDuration::days(offset);
        let weekday = date.weekday().num_days_from_monday() as u8;
        if !days.contains(&weekday) {
            continue;
        }

        let start_dt = date.and_time(start);
        if start_dt > now {
            let end_date = if end > start {
                date
            } else {
                date + ChronoDuration::days(1)
            };
            return Some(end_date.and_time(end));
        }
    }

    None
}

fn normalized(config: FocusConfig) -> FocusConfig {
    let mut config = config;
    let mut days: Vec<u8> = config
        .silent_hours
        .days
        .into_iter()
        .filter(|day| *day < 7)
        .collect();
    days.sort_unstable();
    days.dedup();
    config.silent_hours.days = days;
    config
}

pub fn validate_config(config: &FocusConfig) -> Result<(), String> {
    let start = parse_time(&config.silent_hours.start)
        .ok_or_else(|| "Start time must be in HH:MM format.".to_string())?;
    let end = parse_time(&config.silent_hours.end)
        .ok_or_else(|| "End time must be in HH:MM format.".to_string())?;

    if config.silent_hours.enabled && start == end {
        return Err("Start and end times cannot be the same.".to_string());
    }
    if config.silent_hours.enabled && config.silent_hours.normalized_days().is_empty() {
        return Err("Select at least one day for Silent Hours.".to_string());
    }
    Ok(())
}

fn evaluate(manager: &FocusManager, shared: &SharedAppState) -> FocusStatus {
    let config = manager.config();
    let override_until = manager.override_until();
    let now = Local::now();

    let active = is_active_at(now, &config.silent_hours, override_until);
    let until = if active {
        active_window_end(now, &config.silent_hours)
            .as_ref()
            .map(format_hm)
    } else {
        None
    };
    let snooze_until = override_until
        .as_ref()
        .filter(|value| **value > now)
        .map(format_hm);

    let status = FocusStatus {
        silent_hours_active: active,
        silent_hours_enabled: config.silent_hours.enabled,
        allow_finish_sound: config.silent_hours.allow_finish_sound,
        until,
        snooze_until,
        reason: if active {
            Some("silent_hours".to_string())
        } else {
            None
        },
    };

    if let Ok(mut guard) = shared.lock() {
        guard.set_scheduled_silent(active, config.silent_hours.allow_finish_sound);
    }
    manager.store_status(&status);
    status
}

fn update_tray_tooltip(app: &AppHandle, status: &FocusStatus) {
    let Some(tray) = app.tray_by_id(TRAY_ID) else {
        return;
    };

    let tooltip = if status.silent_hours_active {
        match &status.until {
            Some(until) => format!("Darkdev Assistant — Silent Hours (sampai {until})"),
            None => "Darkdev Assistant — Silent Hours".to_string(),
        }
    } else {
        "Darkdev Assistant".to_string()
    };

    let _ = tray.set_tooltip(Some(tooltip));
}

pub fn evaluate_and_emit(
    app: &AppHandle,
    shared: &SharedAppState,
    manager: &Arc<FocusManager>,
    force: bool,
) -> FocusStatus {
    let previous = manager.status();
    let status = evaluate(manager, shared);

    if force || previous != status {
        update_tray_tooltip(app, &status);
        let _ = app.emit(EVENT_FOCUS_STATUS, &status);
    }
    status
}

pub fn start_focus_engine(app: AppHandle, shared: SharedAppState, manager: Arc<FocusManager>) {
    evaluate_and_emit(&app, &shared, &manager, true);

    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(FOCUS_ENGINE_INTERVAL_SECS));
        evaluate_and_emit(&app, &shared, &manager, false);
    });
}

pub fn apply_config(
    app: &AppHandle,
    shared: &SharedAppState,
    manager: &Arc<FocusManager>,
    config: FocusConfig,
) -> Result<FocusStatus, String> {
    validate_config(&config)?;
    let config = normalized(config);
    platform::save_focus_config(app, &config)?;
    manager.set_config(config);
    Ok(evaluate_and_emit(app, shared, manager, true))
}

pub fn set_enabled(
    app: &AppHandle,
    shared: &SharedAppState,
    manager: &Arc<FocusManager>,
    enabled: bool,
) -> Result<FocusStatus, String> {
    let mut config = manager.config();
    config.silent_hours.enabled = enabled;
    apply_config(app, shared, manager, config)
}

pub fn snooze(
    app: &AppHandle,
    shared: &SharedAppState,
    manager: &Arc<FocusManager>,
    minutes: u32,
) -> Result<FocusStatus, String> {
    let minutes = minutes.clamp(1, 24 * 60);
    let until = Local::now() + ChronoDuration::minutes(i64::from(minutes));
    manager.set_override(Some(until));
    Ok(evaluate_and_emit(app, shared, manager, true))
}

pub fn skip_tonight(
    app: &AppHandle,
    shared: &SharedAppState,
    manager: &Arc<FocusManager>,
) -> Result<FocusStatus, String> {
    let config = manager.config();
    let now = Local::now();
    let until = next_window_end_naive(now.naive_local(), &config.silent_hours)
        .and_then(|value| Local.from_local_datetime(&value).earliest())
        .unwrap_or_else(|| now + ChronoDuration::hours(12));

    manager.set_override(Some(until));
    Ok(evaluate_and_emit(app, shared, manager, true))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(enabled: bool, start: &str, end: &str, days: Vec<u8>) -> SilentHoursConfig {
        SilentHoursConfig {
            enabled,
            start: start.to_string(),
            end: end.to_string(),
            days,
            allow_finish_sound: false,
        }
    }

    fn at(value: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(value, "%Y-%m-%d %H:%M").expect("test datetime should parse")
    }

    #[test]
    fn same_day_window_is_active_inside_range() {
        let cfg = config(true, "09:00", "17:00", (0..7).collect());

        assert!(!is_active_naive(at("2026-11-30 08:59"), &cfg, None));
        assert!(is_active_naive(at("2026-11-30 09:00"), &cfg, None));
        assert!(is_active_naive(at("2026-11-30 16:59"), &cfg, None));
        assert!(!is_active_naive(at("2026-11-30 17:00"), &cfg, None));
    }

    #[test]
    fn overnight_window_crosses_midnight() {
        let cfg = config(true, "22:00", "08:00", (0..7).collect());

        assert!(is_active_naive(at("2026-11-30 22:00"), &cfg, None));
        assert!(is_active_naive(at("2026-12-01 01:30"), &cfg, None));
        assert!(!is_active_naive(at("2026-12-01 08:00"), &cfg, None));
        assert!(!is_active_naive(at("2026-12-01 12:00"), &cfg, None));
    }

    #[test]
    fn day_filter_uses_the_start_day_for_overnight_ranges() {
        let friday = at("2026-12-04 23:00");
        let friday_index = friday.weekday().num_days_from_monday() as u8;
        let cfg = config(true, "22:00", "08:00", vec![friday_index]);

        assert!(is_active_naive(at("2026-12-04 23:00"), &cfg, None));
        assert!(is_active_naive(at("2026-12-05 01:00"), &cfg, None));
        assert!(!is_active_naive(at("2026-12-05 23:00"), &cfg, None));
    }

    #[test]
    fn disabled_or_equal_times_are_inactive() {
        let disabled = config(false, "22:00", "08:00", (0..7).collect());
        let equal = config(true, "08:00", "08:00", (0..7).collect());

        assert!(!is_active_naive(at("2026-11-30 23:00"), &disabled, None));
        assert!(!is_active_naive(at("2026-11-30 08:00"), &equal, None));
    }

    #[test]
    fn override_suppresses_the_active_window() {
        let cfg = config(true, "22:00", "08:00", (0..7).collect());
        let now = at("2026-11-30 23:00");

        assert!(is_active_naive(now, &cfg, None));
        assert!(!is_active_naive(now, &cfg, Some(at("2026-12-01 00:00"))));
        assert!(is_active_naive(now, &cfg, Some(at("2026-11-30 22:30"))));
    }

    #[test]
    fn next_window_end_supports_skip_tonight() {
        let cfg = config(true, "22:00", "08:00", (0..7).collect());

        assert_eq!(
            next_window_end_naive(at("2026-11-30 20:00"), &cfg),
            Some(at("2026-12-01 08:00"))
        );
        assert_eq!(
            next_window_end_naive(at("2026-11-30 23:00"), &cfg),
            Some(at("2026-12-01 08:00"))
        );
    }

    #[test]
    fn active_window_end_handles_same_day_and_overnight() {
        let same_day = config(true, "09:00", "17:00", (0..7).collect());
        let overnight = config(true, "22:00", "08:00", (0..7).collect());

        assert_eq!(
            active_window_end_naive(at("2026-11-30 10:00"), &same_day),
            Some(at("2026-11-30 17:00"))
        );
        assert_eq!(
            active_window_end_naive(at("2026-11-30 23:00"), &overnight),
            Some(at("2026-12-01 08:00"))
        );
        assert_eq!(
            active_window_end_naive(at("2026-12-01 01:00"), &overnight),
            Some(at("2026-12-01 08:00"))
        );
    }
}
