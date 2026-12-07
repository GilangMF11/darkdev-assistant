use crate::agent::SharedApprovalHub;
use crate::platform;
use crate::state::{
    PetState, SharedAppState, EVENT_SETTINGS_CHANGED, EVENT_UPDATER_PROGRESS, EVENT_UPDATER_STATUS,
};
use crate::terminal::SharedTerminalManager;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};
use tauri_plugin_updater::{Update, UpdaterExt};

/// Delay after startup before running background auto-check so app boot stays instant.
pub const STARTUP_AUTO_CHECK_DELAY_SECS: u64 = 15;

/// Cooldown between automatic background checks (24 hours).
pub const AUTO_CHECK_COOLDOWN_SECS: i64 = 24 * 60 * 60;

/// Network timeout when fetching `latest.json`.
const CHECK_TIMEOUT_SECS: u64 = 15;

/// Minimum interval between progress IPC events while downloading.
const PROGRESS_EMIT_INTERVAL_MS: u64 = 150;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdaterState {
    Idle,
    Checking,
    UpToDate,
    Available,
    Downloading,
    ReadyToRestart,
    Error,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdaterStatusSnapshot {
    pub state: UpdaterState,
    pub current_version: String,
    pub latest_version: Option<String>,
    pub notes: Option<String>,
    pub pub_date: Option<String>,
    pub error: Option<String>,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub percent: Option<u8>,
    pub dev_mode: bool,
    pub can_auto_install: bool,
    pub platform_hint: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdaterProgressPayload {
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub percent: Option<u8>,
}

pub struct UpdaterManager {
    status: Mutex<UpdaterStatusSnapshot>,
    pending_update: tokio::sync::Mutex<Option<Update>>,
}

pub type SharedUpdaterManager = Arc<UpdaterManager>;

pub fn new_shared_updater_manager() -> SharedUpdaterManager {
    Arc::new(UpdaterManager::new(env!("CARGO_PKG_VERSION").to_string()))
}

/// Determines whether in-app binary replacement is supported on the current runtime.
/// On Linux, `tauri-plugin-updater` only supports AppImage (`APPIMAGE` env var set);
/// `.deb`/`.rpm` installs are managed by OS package managers and should open GitHub Releases.
pub fn detect_auto_install_support(
    is_linux: bool,
    has_appimage_env: bool,
) -> (bool, Option<String>) {
    if is_linux && !has_appimage_env {
        (
            false,
            Some(
                "Instalasi Linux via .deb/.rpm tidak mendukung auto-replace in-app. Gunakan tombol 'Unduh dari GitHub Releases' atau jalankan versi .AppImage untuk auto-update otomatis."
                    .to_string(),
            ),
        )
    } else {
        (true, None)
    }
}

fn current_auto_install_support() -> (bool, Option<String>) {
    detect_auto_install_support(
        cfg!(target_os = "linux"),
        std::env::var_os("APPIMAGE").is_some(),
    )
}

impl UpdaterManager {
    pub fn new(current_version: String) -> Self {
        let (can_auto_install, platform_hint) = current_auto_install_support();
        Self {
            status: Mutex::new(UpdaterStatusSnapshot {
                state: UpdaterState::Idle,
                current_version,
                latest_version: None,
                notes: None,
                pub_date: None,
                error: None,
                downloaded_bytes: 0,
                total_bytes: None,
                percent: None,
                dev_mode: cfg!(debug_assertions),
                can_auto_install,
                platform_hint,
            }),
            pending_update: tokio::sync::Mutex::new(None),
        }
    }

    pub fn snapshot(&self) -> UpdaterStatusSnapshot {
        self.status
            .lock()
            .map(|g| g.clone())
            .unwrap_or_else(|_| {
                let (can_auto_install, platform_hint) = current_auto_install_support();
                UpdaterStatusSnapshot {
                    state: UpdaterState::Error,
                    current_version: env!("CARGO_PKG_VERSION").to_string(),
                    latest_version: None,
                    notes: None,
                    pub_date: None,
                    error: Some("Updater state lock poisoned".to_string()),
                    downloaded_bytes: 0,
                    total_bytes: None,
                    percent: None,
                    dev_mode: cfg!(debug_assertions),
                    can_auto_install,
                    platform_hint,
                }
            })
    }

    fn update_and_emit<F>(&self, app: &AppHandle, mutate: F) -> UpdaterStatusSnapshot
    where
        F: FnOnce(&mut UpdaterStatusSnapshot),
    {
        let snap = {
            if let Ok(mut guard) = self.status.lock() {
                mutate(&mut guard);
                guard.clone()
            } else {
                self.snapshot()
            }
        };
        let _ = app.emit(EVENT_UPDATER_STATUS, snap.clone());
        snap
    }
}

/// Returns true when the last automatic check is still within `cooldown_secs`.
pub fn is_within_auto_check_cooldown(
    last_check_rfc3339: Option<&str>,
    now: DateTime<Utc>,
    cooldown_secs: i64,
) -> bool {
    let Some(raw) = last_check_rfc3339.map(str::trim).filter(|s| !s.is_empty()) else {
        return false;
    };
    let Ok(last) = DateTime::parse_from_rfc3339(raw) else {
        return false;
    };
    let elapsed = now.signed_duration_since(last.with_timezone(&Utc)).num_seconds();
    elapsed >= 0 && elapsed < cooldown_secs
}

/// Normalizes leading `v`/`V` and compares whether `candidate` matches the skipped version.
pub fn should_skip_version(candidate: &str, skipped: Option<&str>) -> bool {
    fn norm(s: &str) -> &str {
        s.trim().trim_start_matches(['v', 'V'])
    }
    let Some(skip) = skipped else {
        return false;
    };
    let c = norm(candidate);
    let s = norm(skip);
    !c.is_empty() && c == s
}

/// Computes download progress percentage clamped to `0..=100`.
pub fn compute_progress_percent(downloaded: u64, total: Option<u64>) -> Option<u8> {
    let total = total.filter(|&t| t > 0)?;
    let pct = ((downloaded.saturating_mul(100)) / total).min(100) as u8;
    Some(pct)
}

fn persist_last_check(app: &AppHandle, shared_state: &SharedAppState) {
    let now_rfc3339 = Utc::now().to_rfc3339();
    let updated_settings = shared_state.lock().ok().and_then(|mut guard| {
        if guard.set_last_update_check_at(Some(now_rfc3339)) {
            Some(guard.settings())
        } else {
            None
        }
    });
    if let Some(settings) = updated_settings {
        let _ = platform::save_persisted_settings(app, &settings);
        let _ = app.emit(EVENT_SETTINGS_CHANGED, settings);
    }
}

pub async fn check_for_updates(
    app: &AppHandle,
    shared_state: &SharedAppState,
    manager: &SharedUpdaterManager,
    manual: bool,
) -> Result<UpdaterStatusSnapshot, String> {
    let settings = shared_state
        .lock()
        .map_err(|_| "State lock poisoned".to_string())?
        .settings();

    if !manual {
        if cfg!(debug_assertions) || !settings.auto_check_updates {
            return Ok(manager.snapshot());
        }
        if is_within_auto_check_cooldown(
            settings.last_update_check_at.as_deref(),
            Utc::now(),
            AUTO_CHECK_COOLDOWN_SECS,
        ) {
            return Ok(manager.snapshot());
        }
    }

    // Atomically check and transition to Checking in a single lock (prevents TOCTOU & preserves ReadyToRestart).
    let entered_checking = {
        let mut guard = manager
            .status
            .lock()
            .map_err(|_| "Updater state lock poisoned".to_string())?;
        if matches!(
            guard.state,
            UpdaterState::Checking | UpdaterState::Downloading | UpdaterState::ReadyToRestart
        ) {
            return Ok(guard.clone());
        }
        guard.state = UpdaterState::Checking;
        guard.error = None;
        guard.clone()
    };
    let _ = app.emit(EVENT_UPDATER_STATUS, entered_checking);

    let updater = match app
        .updater_builder()
        .timeout(Duration::from_secs(CHECK_TIMEOUT_SECS))
        .build()
    {
        Ok(u) => u,
        Err(err) => {
            let msg = format!("Gagal menginisialisasi updater: {err}");
            if manual {
                let snap = manager.update_and_emit(app, |s| {
                    s.state = UpdaterState::Error;
                    s.error = Some(msg.clone());
                });
                return Ok(snap);
            }
            eprintln!("Auto-update init gagal: {msg}");
            return Ok(manager.update_and_emit(app, |s| {
                s.state = UpdaterState::Idle;
                s.error = None;
            }));
        }
    };

    match updater.check().await {
        Ok(Some(update)) => {
            persist_last_check(app, shared_state);

            if !manual
                && should_skip_version(&update.version, settings.skipped_version.as_deref())
            {
                let mut pending = manager.pending_update.lock().await;
                *pending = None;
                return Ok(manager.update_and_emit(app, |s| {
                    s.state = UpdaterState::Idle;
                    s.latest_version = None;
                    s.notes = None;
                    s.pub_date = None;
                    s.error = None;
                }));
            }

            let latest_version = update.version.clone();
            let notes = update.body.clone();
            let pub_date = update.date.map(|d| d.to_string());

            {
                let mut pending = manager.pending_update.lock().await;
                *pending = Some(update);
            }

            let snap = manager.update_and_emit(app, |s| {
                s.state = UpdaterState::Available;
                s.latest_version = Some(latest_version);
                s.notes = notes;
                s.pub_date = pub_date;
                s.error = None;
                s.downloaded_bytes = 0;
                s.total_bytes = None;
                s.percent = None;
            });
            Ok(snap)
        }
        Ok(None) => {
            persist_last_check(app, shared_state);
            {
                let mut pending = manager.pending_update.lock().await;
                *pending = None;
            }
            let snap = manager.update_and_emit(app, |s| {
                s.state = UpdaterState::UpToDate;
                s.latest_version = None;
                s.notes = None;
                s.pub_date = None;
                s.error = None;
            });
            Ok(snap)
        }
        Err(err) => {
            let msg = format!("Gagal memeriksa pembaruan: {err}");
            if manual {
                let snap = manager.update_and_emit(app, |s| {
                    s.state = UpdaterState::Error;
                    s.error = Some(msg.clone());
                });
                Ok(snap)
            } else {
                // Silent failure for background checks (UC-6)
                eprintln!("Auto-update check gagal (senyap): {msg}");
                Ok(manager.update_and_emit(app, |s| {
                    s.state = UpdaterState::Idle;
                    s.error = None;
                }))
            }
        }
    }
}

pub async fn download_and_install(
    app: &AppHandle,
    shared_state: &SharedAppState,
    approval_hub: &SharedApprovalHub,
    terminal: &SharedTerminalManager,
    manager: &SharedUpdaterManager,
    force: bool,
) -> Result<(), String> {
    let (can_auto_install, platform_hint) = current_auto_install_support();
    if !can_auto_install {
        let msg = platform_hint.unwrap_or_else(|| {
            "Auto-update in-app tidak didukung pada paket instalasi ini. Unduh dari GitHub Releases."
                .to_string()
        });
        return Err(msg);
    }

    // On Windows, NSIS terminates the running process automatically during installation,
    // so enforce the active-agent Safety Guard before downloading/installing.
    #[cfg(target_os = "windows")]
    if !force {
        let pet_working = shared_state
            .lock()
            .map(|g| g.current() == PetState::Working)
            .unwrap_or(false);
        if approval_hub.has_active_work() || pet_working {
            return Err(
                "AI Agent masih aktif menjalankan tugas. Hentikan Agent atau tunggu selesai sebelum memasang pembaruan di Windows."
                    .to_string(),
            );
        }
    }
    #[cfg(not(target_os = "windows"))]
    let _ = (shared_state, force);

    // Atomically guard against concurrent downloads or re-downloading when already ReadyToRestart.
    let entered_downloading = {
        let mut guard = manager
            .status
            .lock()
            .map_err(|_| "Updater state lock poisoned".to_string())?;
        if matches!(
            guard.state,
            UpdaterState::Checking | UpdaterState::Downloading | UpdaterState::ReadyToRestart
        ) {
            return Ok(());
        }
        guard.state = UpdaterState::Downloading;
        guard.error = None;
        guard.downloaded_bytes = 0;
        guard.total_bytes = None;
        guard.percent = Some(0);
        guard.clone()
    };
    let _ = app.emit(EVENT_UPDATER_STATUS, entered_downloading);

    let update = {
        let mut pending = manager.pending_update.lock().await;
        pending.take()
    };

    let update = match update {
        Some(u) => u,
        None => {
            let updater = match app
                .updater_builder()
                .timeout(Duration::from_secs(CHECK_TIMEOUT_SECS))
                .build()
            {
                Ok(u) => u,
                Err(err) => {
                    let msg = format!("Gagal menginisialisasi updater: {err}");
                    manager.update_and_emit(app, |s| {
                        s.state = UpdaterState::Error;
                        s.error = Some(msg.clone());
                    });
                    return Err(msg);
                }
            };
            match updater.check().await {
                Ok(Some(u)) => u,
                Ok(None) => {
                    manager.update_and_emit(app, |s| {
                        s.state = UpdaterState::UpToDate;
                        s.error = None;
                    });
                    return Err("Tidak ada pembaruan yang tersedia.".to_string());
                }
                Err(err) => {
                    let msg = format!("Gagal mengambil info pembaruan: {err}");
                    manager.update_and_emit(app, |s| {
                        s.state = UpdaterState::Error;
                        s.error = Some(msg.clone());
                    });
                    return Err(msg);
                }
            }
        }
    };

    let app_for_chunk = app.clone();
    let manager_for_chunk = manager.clone();
    let approval_for_finish = approval_hub.clone();
    let terminal_for_finish = terminal.clone();
    let mut downloaded: u64 = 0;
    let mut last_emit = Instant::now() - Duration::from_millis(PROGRESS_EMIT_INTERVAL_MS);

    let install_result = update
        .download_and_install(
            move |chunk_len, content_len| {
                downloaded = downloaded.saturating_add(chunk_len as u64);
                let percent = compute_progress_percent(downloaded, content_len);
                if let Ok(mut guard) = manager_for_chunk.status.lock() {
                    guard.downloaded_bytes = downloaded;
                    guard.total_bytes = content_len;
                    guard.percent = percent;
                }
                if last_emit.elapsed() >= Duration::from_millis(PROGRESS_EMIT_INTERVAL_MS) {
                    last_emit = Instant::now();
                    let _ = app_for_chunk.emit(
                        EVENT_UPDATER_PROGRESS,
                        UpdaterProgressPayload {
                            downloaded_bytes: downloaded,
                            total_bytes: content_len,
                            percent,
                        },
                    );
                }
            },
            move || {
                // On Windows, NSIS starts immediately after download verification; terminate child
                // processes first so nothing holds file locks on the install directory.
                #[cfg(target_os = "windows")]
                {
                    approval_for_finish.cancel_all();
                    terminal_for_finish.kill_all();
                }
                #[cfg(not(target_os = "windows"))]
                let _ = (&approval_for_finish, &terminal_for_finish);
            },
        )
        .await;

    match install_result {
        Ok(()) => {
            let snap = manager.snapshot();
            let _ = app.emit(
                EVENT_UPDATER_PROGRESS,
                UpdaterProgressPayload {
                    downloaded_bytes: snap.downloaded_bytes,
                    total_bytes: snap.total_bytes,
                    percent: Some(100),
                },
            );
            manager.update_and_emit(app, |s| {
                s.state = UpdaterState::ReadyToRestart;
                s.percent = Some(100);
                s.error = None;
            });
            Ok(())
        }
        Err(err) => {
            let msg = format!("Gagal mengunduh/memasang pembaruan: {err}");
            manager.update_and_emit(app, |s| {
                s.state = UpdaterState::Error;
                s.error = Some(msg.clone());
            });
            Err(msg)
        }
    }
}

pub async fn skip_version(
    app: &AppHandle,
    shared_state: &SharedAppState,
    manager: &SharedUpdaterManager,
    version: String,
) -> Result<(), String> {
    let trimmed = version.trim().to_string();
    if trimmed.is_empty() {
        return Err("Versi yang dilewati tidak boleh kosong.".to_string());
    }

    let settings = {
        let mut guard = shared_state
            .lock()
            .map_err(|_| "State lock poisoned".to_string())?;
        guard.set_skipped_version(Some(trimmed));
        guard.settings()
    };
    platform::save_persisted_settings(app, &settings)?;
    let _ = app.emit(EVENT_SETTINGS_CHANGED, settings);

    {
        let mut pending = manager.pending_update.lock().await;
        *pending = None;
    }

    manager.update_and_emit(app, |s| {
        s.state = UpdaterState::Idle;
        s.latest_version = None;
        s.notes = None;
        s.pub_date = None;
        s.error = None;
    });
    Ok(())
}

pub fn restart_app(
    app: &AppHandle,
    shared_state: &SharedAppState,
    approval_hub: &SharedApprovalHub,
    terminal: &SharedTerminalManager,
    force: bool,
) -> Result<(), String> {
    if !force {
        let pet_working = shared_state
            .lock()
            .map(|g| g.current() == PetState::Working)
            .unwrap_or(false);
        if approval_hub.has_active_work() || pet_working {
            return Err(
                "AI Agent masih aktif menjalankan tugas. Hentikan Agent atau tunggu selesai sebelum restart."
                    .to_string(),
            );
        }
    }

    // Graceful cleanup before restarting the process.
    approval_hub.cancel_all();
    terminal.kill_all();
    app.restart();
}

/// Schedules a single background update check after startup delay (release builds only).
pub fn spawn_startup_auto_check(
    app: AppHandle,
    shared_state: SharedAppState,
    manager: SharedUpdaterManager,
) {
    if cfg!(debug_assertions) {
        return;
    }
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(STARTUP_AUTO_CHECK_DELAY_SECS)).await;
        let _ = check_for_updates(&app, &shared_state, &manager, false).await;
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration as ChronoDuration;

    #[test]
    fn cooldown_allows_check_when_never_checked_or_invalid() {
        let now = Utc::now();
        assert!(!is_within_auto_check_cooldown(None, now, AUTO_CHECK_COOLDOWN_SECS));
        assert!(!is_within_auto_check_cooldown(
            Some("not-a-timestamp"),
            now,
            AUTO_CHECK_COOLDOWN_SECS
        ));
    }

    #[test]
    fn cooldown_blocks_recent_and_allows_expired_check() {
        let now = Utc::now();
        let two_hours_ago = (now - ChronoDuration::hours(2)).to_rfc3339();
        let two_days_ago = (now - ChronoDuration::hours(48)).to_rfc3339();

        assert!(is_within_auto_check_cooldown(
            Some(&two_hours_ago),
            now,
            AUTO_CHECK_COOLDOWN_SECS
        ));
        assert!(!is_within_auto_check_cooldown(
            Some(&two_days_ago),
            now,
            AUTO_CHECK_COOLDOWN_SECS
        ));
    }

    #[test]
    fn skip_version_normalizes_leading_v() {
        assert!(should_skip_version("0.2.0", Some("v0.2.0")));
        assert!(should_skip_version("v0.2.0", Some("0.2.0")));
        assert!(should_skip_version(" V0.2.0 ", Some("0.2.0")));
        assert!(!should_skip_version("0.2.1", Some("0.2.0")));
        assert!(!should_skip_version("0.2.0", None));
    }

    #[test]
    fn progress_percent_clamps_and_handles_zero_total() {
        assert_eq!(compute_progress_percent(0, None), None);
        assert_eq!(compute_progress_percent(500, Some(0)), None);
        assert_eq!(compute_progress_percent(250, Some(1000)), Some(25));
        assert_eq!(compute_progress_percent(1500, Some(1000)), Some(100));
    }

    #[test]
    fn updater_manager_starts_idle_with_current_version() {
        let mgr = UpdaterManager::new("0.1.0".to_string());
        let snap = mgr.snapshot();
        assert_eq!(snap.state, UpdaterState::Idle);
        assert_eq!(snap.current_version, "0.1.0");
        assert!(snap.latest_version.is_none());
    }

    #[test]
    fn linux_non_appimage_disables_in_app_auto_install_with_hint() {
        let (deb_ok, deb_hint) = detect_auto_install_support(true, false);
        assert!(!deb_ok);
        assert!(deb_hint.is_some());

        let (appimage_ok, appimage_hint) = detect_auto_install_support(true, true);
        assert!(appimage_ok);
        assert!(appimage_hint.is_none());

        let (win_mac_ok, win_mac_hint) = detect_auto_install_support(false, false);
        assert!(win_mac_ok);
        assert!(win_mac_hint.is_none());
    }
}
