use crate::focus::{self, FocusManager};
use crate::memory::SharedChatMemory;
use crate::server::ChatResponsePayload;
use crate::state::{
    PetState, SharedAppState, StateChangedPayload, EVENT_CHAT_RESPONSE, EVENT_OPEN_SETTINGS,
    EVENT_OPEN_UPDATER, EVENT_SETTINGS_CHANGED, EVENT_STATE_CHANGED, EVENT_TOGGLE_PROMPT,
    EVENT_UPDATER_STATUS,
};
use crate::updater::{self, SharedUpdaterManager, UpdaterState, UpdaterStatusSnapshot};
use std::sync::Arc;
use std::time::Duration;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Emitter, Listener, Manager};

const ID_MODE_IDLE: &str = "mode_idle";
const ID_MODE_WORKING: &str = "mode_working";
const ID_MODE_TALKING: &str = "mode_talking";
const ID_MODE_SLEEP: &str = "mode_sleep";
const ID_TOGGLE_AUTONOMOUS: &str = "toggle_autonomous";
const ID_TOGGLE_SILENT: &str = "toggle_silent";
const ID_TOGGLE_SILENT_HOURS: &str = "toggle_silent_hours";
const ID_SNOOZE_SILENT_HOURS: &str = "snooze_silent_hours";
const ID_SKIP_SILENT_HOURS: &str = "skip_silent_hours";
const ID_OPEN_PROMPT: &str = "open_prompt";
const ID_OPEN_STUDIO: &str = "open_studio";
const ID_CLEAR_MEMORY: &str = "clear_memory";
const ID_OPEN_SETTINGS: &str = "open_settings";
const ID_CHECK_UPDATES: &str = "check_updates";
const ID_CENTER_WINDOW: &str = "center_window";
const ID_QUIT: &str = "quit_app";

pub fn setup_tray(
    app: &AppHandle,
    shared_state: SharedAppState,
    focus_manager: Arc<FocusManager>,
) -> tauri::Result<()> {
    let mode_idle = MenuItem::with_id(app, ID_MODE_IDLE, "Mode: Idle", true, None::<&str>)?;
    let mode_working =
        MenuItem::with_id(app, ID_MODE_WORKING, "Mode: Working", true, None::<&str>)?;
    let mode_talking =
        MenuItem::with_id(app, ID_MODE_TALKING, "Mode: Talking", true, None::<&str>)?;
    let mode_sleep = MenuItem::with_id(app, ID_MODE_SLEEP, "Mode: Sleep", true, None::<&str>)?;

    let open_prompt = MenuItem::with_id(
        app,
        ID_OPEN_PROMPT,
        "Quick Prompt (Ctrl/Cmd+Shift+D)",
        true,
        None::<&str>,
    )?;
    let open_studio = MenuItem::with_id(
        app,
        ID_OPEN_STUDIO,
        "Open Darkdev Studio...",
        true,
        None::<&str>,
    )?;
    let clear_memory = MenuItem::with_id(
        app,
        ID_CLEAR_MEMORY,
        "Clear Chat Memory",
        true,
        None::<&str>,
    )?;

    let autonomous_enabled = shared_state
        .lock()
        .map(|guard| guard.settings().autonomous_movement)
        .unwrap_or(false);

    let toggle_autonomous = CheckMenuItem::with_id(
        app,
        ID_TOGGLE_AUTONOMOUS,
        "Autonomous Movement",
        true,
        autonomous_enabled,
        None::<&str>,
    )?;

    let silent_enabled = shared_state
        .lock()
        .map(|guard| guard.settings().silent_mode)
        .unwrap_or(false);

    let toggle_silent = CheckMenuItem::with_id(
        app,
        ID_TOGGLE_SILENT,
        "Silent Mode",
        true,
        silent_enabled,
        None::<&str>,
    )?;

    let silent_hours_enabled = focus_manager.config().silent_hours.enabled;
    let toggle_silent_hours = CheckMenuItem::with_id(
        app,
        ID_TOGGLE_SILENT_HOURS,
        "Silent Hours Schedule",
        true,
        silent_hours_enabled,
        None::<&str>,
    )?;
    let snooze_silent_hours = MenuItem::with_id(
        app,
        ID_SNOOZE_SILENT_HOURS,
        "Snooze Silent Hours 1h",
        true,
        None::<&str>,
    )?;
    let skip_silent_hours = MenuItem::with_id(
        app,
        ID_SKIP_SILENT_HOURS,
        "Skip Silent Hours Tonight",
        true,
        None::<&str>,
    )?;

    let open_settings = MenuItem::with_id(
        app,
        ID_OPEN_SETTINGS,
        "Settings (AI & API Key)...",
        true,
        None::<&str>,
    )?;
    let check_updates = MenuItem::with_id(
        app,
        ID_CHECK_UPDATES,
        "Cek Pembaruan...",
        true,
        None::<&str>,
    )?;
    let center_window = MenuItem::with_id(
        app,
        ID_CENTER_WINDOW,
        "Reset Position (Center)",
        true,
        None::<&str>,
    )?;
    let quit = MenuItem::with_id(app, ID_QUIT, "Quit Darkdev", true, None::<&str>)?;

    let sep1 = PredefinedMenuItem::separator(app)?;
    let sep2 = PredefinedMenuItem::separator(app)?;

    let menu = Menu::with_items(
        app,
        &[
            &mode_idle,
            &mode_working,
            &mode_talking,
            &mode_sleep,
            &sep1,
            &open_prompt,
            &open_studio,
            &clear_memory,
            &toggle_autonomous,
            &toggle_silent,
            &toggle_silent_hours,
            &snooze_silent_hours,
            &skip_silent_hours,
            &open_settings,
            &check_updates,
            &center_window,
            &sep2,
            &quit,
        ],
    )?;

    let mut builder = TrayIconBuilder::with_id("darkdev-tray")
        .tooltip("Darkdev Assistant")
        .menu(&menu)
        .on_menu_event(move |app, event| {
            let id = event.id().as_ref();
            match id {
                ID_MODE_IDLE => apply_manual_state(app, &shared_state, PetState::Idle),
                ID_MODE_WORKING => apply_manual_state(app, &shared_state, PetState::Working),
                ID_MODE_TALKING => apply_manual_state(app, &shared_state, PetState::Talking),
                ID_MODE_SLEEP => apply_manual_state(app, &shared_state, PetState::Sleep),
                ID_TOGGLE_AUTONOMOUS => {
                    if let Ok(mut guard) = shared_state.lock() {
                        let next = !guard.settings().autonomous_movement;
                        if guard.set_autonomous_movement(next) {
                            let settings = guard.settings();
                            drop(guard);
                            let _ = toggle_autonomous.set_checked(next);
                            let _ = app.emit(EVENT_SETTINGS_CHANGED, settings.clone());
                            let _ = crate::platform::save_persisted_settings(app, &settings);
                        }
                    }
                }
                ID_TOGGLE_SILENT => {
                    if let Ok(mut guard) = shared_state.lock() {
                        let next = !guard.settings().silent_mode;
                        if guard.set_silent_mode(next) {
                            let settings = guard.settings();
                            drop(guard);
                            let _ = toggle_silent.set_checked(next);
                            let _ = app.emit(EVENT_SETTINGS_CHANGED, settings.clone());
                            let _ = crate::platform::save_persisted_settings(app, &settings);
                        }
                    }
                }
                ID_TOGGLE_SILENT_HOURS => {
                    let next = !focus_manager.config().silent_hours.enabled;
                    match focus::set_enabled(app, &shared_state, &focus_manager, next) {
                        Ok(status) => {
                            let _ = toggle_silent_hours.set_checked(status.silent_hours_enabled);
                        }
                        Err(err) => {
                            eprintln!("Gagal menyimpan Silent Hours: {err}");
                            let actual = focus_manager.config().silent_hours.enabled;
                            let _ = toggle_silent_hours.set_checked(actual);
                        }
                    }
                }
                ID_SNOOZE_SILENT_HOURS => {
                    if let Err(err) = focus::snooze(app, &shared_state, &focus_manager, 60) {
                        eprintln!("Gagal snooze Silent Hours: {err}");
                    }
                }
                ID_SKIP_SILENT_HOURS => {
                    if let Err(err) = focus::skip_tonight(app, &shared_state, &focus_manager) {
                        eprintln!("Gagal skip Silent Hours: {err}");
                    }
                }
                ID_OPEN_PROMPT => {
                    if let Some(window) = app.get_webview_window("main") {
                        let _ = window.set_ignore_cursor_events(false);
                        let _ = window.set_focus();
                    }
                    let _ = app.emit(EVENT_TOGGLE_PROMPT, ());
                }
                ID_OPEN_STUDIO => {
                    let app_clone = app.clone();
                    tauri::async_runtime::spawn(async move {
                        if let Err(err) = crate::open_studio_window_internal(&app_clone) {
                            eprintln!("Gagal membuka Darkdev Studio: {err}");
                        }
                    });
                }
                ID_CLEAR_MEMORY => {
                    if let Some(memory) = app.try_state::<SharedChatMemory>() {
                        if let Ok(mut guard) = memory.lock() {
                            guard.clear();
                        }
                    }
                    let _ = app.emit(
                        EVENT_CHAT_RESPONSE,
                        ChatResponsePayload {
                            text: "Memori chat dibersihkan.".to_string(),
                            duration_ms: 3000,
                        },
                    );
                }
                ID_OPEN_SETTINGS => {
                    if let Some(window) = app.get_webview_window("main") {
                        let _ = window.set_ignore_cursor_events(false);
                        let _ = window.set_focus();
                    }
                    let _ = app.emit(EVENT_OPEN_SETTINGS, ());
                }
                ID_CHECK_UPDATES => {
                    let was_open = app
                        .webview_windows()
                        .keys()
                        .any(|label| label.starts_with("studio"));
                    let app_clone = app.clone();
                    let state_clone = shared_state.clone();
                    tauri::async_runtime::spawn(async move {
                        if let Err(err) = crate::open_studio_window_internal(&app_clone) {
                            eprintln!("Gagal membuka Darkdev Studio untuk pembaruan: {err}");
                            return;
                        }
                        if !was_open {
                            tokio::time::sleep(Duration::from_millis(550)).await;
                        }
                        let _ = app_clone.emit(EVENT_OPEN_UPDATER, ());
                        if let Some(mgr) = app_clone.try_state::<SharedUpdaterManager>() {
                            if !matches!(
                                mgr.snapshot().state,
                                UpdaterState::Available
                                    | UpdaterState::Downloading
                                    | UpdaterState::ReadyToRestart
                            ) {
                                let _ = updater::check_for_updates(
                                    &app_clone,
                                    &state_clone,
                                    mgr.inner(),
                                    true,
                                )
                                .await;
                            }
                        }
                    });
                }
                ID_CENTER_WINDOW => {
                    if let Some(window) = app.get_webview_window("main") {
                        crate::platform::center_on_primary_monitor(&window);
                        crate::platform::save_window_position(app, &window);
                    }
                }
                ID_QUIT => {
                    app.exit(0);
                }
                _ => {}
            }
        });

    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }

    builder.build(app)?;

    // Keep the Tray item label synced with live updater status.
    let check_updates_for_event = check_updates.clone();
    app.listen(EVENT_UPDATER_STATUS, move |event| {
        if let Ok(snap) = serde_json::from_str::<UpdaterStatusSnapshot>(event.payload()) {
            let label = match snap.state {
                UpdaterState::Available => match snap.latest_version {
                    Some(v) => format!("Update Tersedia (v{v})"),
                    None => "Update Tersedia!".to_string(),
                },
                UpdaterState::ReadyToRestart => "Restart untuk Update...".to_string(),
                UpdaterState::Downloading => "Mengunduh Pembaruan...".to_string(),
                _ => "Cek Pembaruan...".to_string(),
            };
            let _ = check_updates_for_event.set_text(label);
        }
    });

    Ok(())
}

fn apply_manual_state(app: &AppHandle, shared_state: &SharedAppState, next: PetState) {
    let changed = shared_state
        .lock()
        .map(|mut guard| guard.set_state(next))
        .unwrap_or(false);

    if changed {
        let _ = app.emit(
            EVENT_STATE_CHANGED,
            StateChangedPayload {
                state: next,
                reason: Some("tray-manual".to_string()),
            },
        );
    }
}
