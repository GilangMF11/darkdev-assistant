pub mod actions;
pub mod ai;
pub mod audio;
pub mod platform;
pub mod server;
pub mod state;
pub mod tray;

use crate::audio::voice_fx::CatSfx;
use crate::audio::{new_shared_audio_engine, speak_with_cat_voice_async, SharedAudioEngine};
use crate::server::{ChatResponsePayload, ServerHub};
use crate::state::{
    new_shared_state, PetSettings, PetState, SharedAppState, StateChangedPayload,
    EVENT_CHAT_RESPONSE, EVENT_FACING_CHANGED, EVENT_SETTINGS_CHANGED, EVENT_STATE_CHANGED,
    EVENT_TOGGLE_PROMPT,
};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, State, WebviewWindow};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

const GLOBAL_PROMPT_SHORTCUT: &str = "CommandOrControl+Shift+D";

fn emit_state(app: &AppHandle, pet_state: PetState, reason: Option<String>) -> Result<(), String> {
    app.emit(
        EVENT_STATE_CHANGED,
        StateChangedPayload {
            state: pet_state,
            reason,
        },
    )
    .map_err(|err| format!("Gagal memancarkan event state: {err}"))
}

#[tauri::command]
fn get_current_state(shared: State<'_, SharedAppState>) -> Result<PetState, String> {
    let guard = shared
        .lock()
        .map_err(|_| "State lock poisoned".to_string())?;
    Ok(guard.current())
}

#[tauri::command]
fn get_settings(shared: State<'_, SharedAppState>) -> Result<PetSettings, String> {
    let guard = shared
        .lock()
        .map_err(|_| "State lock poisoned".to_string())?;
    Ok(guard.settings())
}

#[tauri::command]
fn get_ai_config() -> platform::AiConfig {
    platform::read_ai_config()
}

#[tauri::command]
fn save_ai_config(
    app: AppHandle,
    config: platform::AiConfig,
) -> Result<platform::AiConfig, String> {
    let saved = platform::save_ai_config(&app, &config)?;
    let _ = app.emit(
        EVENT_CHAT_RESPONSE,
        ChatResponsePayload {
            text: format!("Pengaturan AI disimpan! Model: {}", saved.gemini_model),
            duration_ms: 4000,
        },
    );
    Ok(saved)
}

#[tauri::command]
fn set_pet_state(
    app: AppHandle,
    shared: State<'_, SharedAppState>,
    new_state: PetState,
    reason: Option<String>,
) -> Result<PetState, String> {
    let (changed, current) = {
        let mut guard = shared
            .lock()
            .map_err(|_| "State lock poisoned".to_string())?;
        let changed = guard.set_state(new_state);
        (changed, guard.current())
    };

    if changed {
        emit_state(&app, current, reason)?;
    }
    Ok(current)
}

#[tauri::command]
fn set_autonomous_movement(
    app: AppHandle,
    shared: State<'_, SharedAppState>,
    enabled: bool,
) -> Result<PetSettings, String> {
    let (changed, settings) = {
        let mut guard = shared
            .lock()
            .map_err(|_| "State lock poisoned".to_string())?;
        let changed = guard.set_autonomous_movement(enabled);
        (changed, guard.settings())
    };

    if changed {
        platform::save_persisted_settings(&app, settings)?;
        app.emit(EVENT_SETTINGS_CHANGED, settings)
            .map_err(|err| format!("Gagal memancarkan event settings: {err}"))?;
    }
    Ok(settings)
}

#[tauri::command]
fn set_silent_mode(
    app: AppHandle,
    shared: State<'_, SharedAppState>,
    enabled: bool,
) -> Result<PetSettings, String> {
    let (changed, settings) = {
        let mut guard = shared
            .lock()
            .map_err(|_| "State lock poisoned".to_string())?;
        let changed = guard.set_silent_mode(enabled);
        (changed, guard.settings())
    };

    if changed {
        platform::save_persisted_settings(&app, settings)?;
        app.emit(EVENT_SETTINGS_CHANGED, settings)
            .map_err(|err| format!("Gagal memancarkan event settings: {err}"))?;
    }
    Ok(settings)
}

#[tauri::command]
fn set_ui_interactive(
    window: WebviewWindow,
    shared: State<'_, SharedAppState>,
    interactive: bool,
) -> Result<(), String> {
    {
        let mut guard = shared
            .lock()
            .map_err(|_| "State lock poisoned".to_string())?;
        guard.set_ui_interactive(interactive);
    }

    if interactive {
        window
            .set_ignore_cursor_events(false)
            .map_err(|err| format!("Gagal menonaktifkan click-through: {err}"))?;
    }
    Ok(())
}

#[tauri::command]
fn touch_activity(app: AppHandle, shared: State<'_, SharedAppState>) -> Result<PetState, String> {
    let (woke, current) = {
        let mut guard = shared
            .lock()
            .map_err(|_| "State lock poisoned".to_string())?;
        let woke = guard.touch_activity(Instant::now());
        (woke, guard.current())
    };

    if woke {
        emit_state(&app, current, Some("user-activity".to_string()))?;
    }
    Ok(current)
}

fn try_handle_local_action(
    app: &AppHandle,
    shared: &SharedAppState,
    audio: &SharedAudioEngine,
    text: &str,
) -> bool {
    let Some(action) = actions::parse_local_action(text) else {
        return false;
    };

    let (message, sfx) = match action {
        actions::LocalAction::OpenUrl { display, url } => match actions::open_url(&url) {
            Ok(()) => (format!("Meow! Membuka {display}..."), CatSfx::Mew),
            Err(err) => (format!("Meow? {err}"), CatSfx::Purr),
        },
        actions::LocalAction::OpenApp(app_name) => match actions::open_application(&app_name) {
            Ok(resolved) => (
                format!("Meow! Membuka {}...", resolved.display_name),
                CatSfx::Mew,
            ),
            Err(err) => (format!("Meow? {err}"), CatSfx::Purr),
        },
    };

    let _ = app.emit(
        EVENT_CHAT_RESPONSE,
        ChatResponsePayload {
            text: message.clone(),
            duration_ms: 4500,
        },
    );

    speak_with_cat_voice_async(
        app.clone(),
        shared.clone(),
        message,
        sfx,
        audio.voice_config,
        false,
    );
    true
}

#[tauri::command]
fn open_app(
    app: AppHandle,
    shared: State<'_, SharedAppState>,
    audio: State<'_, SharedAudioEngine>,
    name: String,
) -> Result<String, String> {
    let resolved = actions::open_application(&name)?;
    let message = format!("Meow! Membuka {}...", resolved.display_name);
    let _ = app.emit(
        EVENT_CHAT_RESPONSE,
        ChatResponsePayload {
            text: message.clone(),
            duration_ms: 4500,
        },
    );
    speak_with_cat_voice_async(
        app,
        shared.inner().clone(),
        message.clone(),
        CatSfx::Mew,
        audio.voice_config,
        false,
    );
    Ok(resolved.display_name)
}

fn dispatch_ai_prompt(
    app: AppHandle,
    shared: SharedAppState,
    hub: Arc<ServerHub>,
    audio: SharedAudioEngine,
    prompt: String,
) {
    hub.broadcast_user_prompt(&prompt);

    let (changed, current) = match shared.lock() {
        Ok(mut guard) => {
            let changed = guard.set_state(PetState::Working);
            (changed, guard.current())
        }
        Err(_) => (false, PetState::Idle),
    };
    if changed {
        let _ = emit_state(&app, current, Some("user-prompt".to_string()));
    }

    let _ = app.emit(
        EVENT_CHAT_RESPONSE,
        ChatResponsePayload {
            text: "Meow... sebentar, aku pikirkan dulu ya!".to_string(),
            duration_ms: 8000,
        },
    );

    tauri::async_runtime::spawn(async move {
        match ai::ask_gemini(&prompt).await {
            Ok(answer) => {
                let duration_ms = server::compute_bubble_duration_ms(&answer, None);
                let _ = app.emit(
                    EVENT_CHAT_RESPONSE,
                    ChatResponsePayload {
                        text: answer.clone(),
                        duration_ms,
                    },
                );
                speak_with_cat_voice_async(
                    app,
                    shared,
                    answer,
                    CatSfx::Auto,
                    audio.voice_config,
                    false,
                );
            }
            Err(err) => {
                let _ = app.emit(
                    EVENT_CHAT_RESPONSE,
                    ChatResponsePayload {
                        text: format!("Meow? {err}"),
                        duration_ms: 6000,
                    },
                );
                let restored = shared
                    .lock()
                    .map(|mut g| g.set_state(PetState::Idle))
                    .unwrap_or(false);
                if restored {
                    let _ = emit_state(&app, PetState::Idle, Some("ai-error".to_string()));
                }
            }
        }
    });
}

#[tauri::command]
fn send_user_prompt(
    app: AppHandle,
    shared: State<'_, SharedAppState>,
    hub: State<'_, Arc<ServerHub>>,
    audio: State<'_, SharedAudioEngine>,
    text: String,
) -> Result<(), String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(());
    }

    // Handle direct local OS actions like "buka chrome", "buka youtube", "cari ..."
    if try_handle_local_action(&app, shared.inner(), audio.inner(), trimmed) {
        return Ok(());
    }

    dispatch_ai_prompt(
        app,
        shared.inner().clone(),
        hub.inner().clone(),
        audio.inner().clone(),
        trimmed.to_string(),
    );
    Ok(())
}

#[tauri::command]
fn start_voice_capture(audio: State<'_, SharedAudioEngine>) -> Result<(), String> {
    audio.mic.start()
}

#[tauri::command]
async fn stop_voice_capture(
    app: AppHandle,
    shared: State<'_, SharedAppState>,
    hub: State<'_, Arc<ServerHub>>,
    audio: State<'_, SharedAudioEngine>,
) -> Result<String, String> {
    let clip = audio.mic.stop()?;
    match audio::mic::transcribe_wav(&clip).await {
        Ok(transcript) => {
            if try_handle_local_action(&app, shared.inner(), audio.inner(), &transcript) {
                return Ok(transcript);
            }
            dispatch_ai_prompt(
                app,
                shared.inner().clone(),
                hub.inner().clone(),
                audio.inner().clone(),
                transcript.clone(),
            );
            Ok(transcript)
        }
        Err(msg) => {
            let _ = app.emit(
                EVENT_CHAT_RESPONSE,
                ChatResponsePayload {
                    text: msg.clone(),
                    duration_ms: 5500,
                },
            );
            Err(msg)
        }
    }
}

#[tauri::command]
fn test_cat_voice(
    app: AppHandle,
    shared: State<'_, SharedAppState>,
    audio: State<'_, SharedAudioEngine>,
    text: Option<String>,
) -> Result<(), String> {
    let message = text
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "Meow! Darkdev siap membantu ngoding hari ini!".to_string());

    let _ = app.emit(
        EVENT_CHAT_RESPONSE,
        ChatResponsePayload {
            text: message.clone(),
            duration_ms: 5500,
        },
    );

    // Explicit "Test Cat Voice" bypasses silent mode so users can verify audio.
    speak_with_cat_voice_async(
        app,
        shared.inner().clone(),
        message,
        CatSfx::Mew,
        audio.voice_config,
        true,
    );
    Ok(())
}

#[tauri::command]
fn set_dragging(
    app: AppHandle,
    shared: State<'_, SharedAppState>,
    dragging: bool,
) -> Result<PetState, String> {
    let (changed, current) = {
        let mut guard = shared
            .lock()
            .map_err(|_| "State lock poisoned".to_string())?;
        let changed = if dragging {
            guard.start_drag()
        } else {
            guard.end_drag()
        };
        (changed, guard.current())
    };

    if changed {
        let reason = if dragging {
            Some("user-drag-start".to_string())
        } else {
            Some("user-drag-end".to_string())
        };
        emit_state(&app, current, reason)?;
    }
    Ok(current)
}

#[tauri::command]
fn set_ignore_cursor_events(window: WebviewWindow, ignore: bool) -> Result<(), String> {
    window
        .set_ignore_cursor_events(ignore)
        .map_err(|err| format!("Gagal mengatur click-through: {err}"))
}

#[tauri::command]
fn clamp_window_to_screen(app: AppHandle, window: WebviewWindow) -> Result<(), String> {
    let Some(monitor) = window
        .current_monitor()
        .map_err(|err| format!("Gagal membaca monitor aktif: {err}"))?
    else {
        return Ok(());
    };

    let pos = window
        .outer_position()
        .map_err(|err| format!("Gagal membaca posisi jendela: {err}"))?;
    let size = window
        .outer_size()
        .map_err(|err| format!("Gagal membaca ukuran jendela: {err}"))?;

    let work_area = monitor.work_area();
    let min_x = work_area.position.x;
    let min_y = work_area.position.y;
    let max_x = (work_area.position.x + work_area.size.width as i32 - size.width as i32).max(min_x);
    let max_y =
        (work_area.position.y + work_area.size.height as i32 - size.height as i32).max(min_y);

    let clamped_x = pos.x.clamp(min_x, max_x);
    let clamped_y = pos.y.clamp(min_y, max_y);

    if clamped_x != pos.x || clamped_y != pos.y {
        window
            .set_position(PhysicalPosition::new(clamped_x, clamped_y))
            .map_err(|err| format!("Gagal mengatur posisi jendela: {err}"))?;
    }

    platform::save_window_position(&app, &window);
    Ok(())
}

fn spawn_click_through_monitor(window: WebviewWindow, shared_state: SharedAppState) {
    std::thread::spawn(move || {
        let mut last_ignored: Option<bool> = None;

        loop {
            std::thread::sleep(Duration::from_millis(50));

            let force_interactive = shared_state
                .lock()
                .map(|guard| guard.current() == PetState::Dragging || guard.is_ui_interactive())
                .unwrap_or(false);

            let should_ignore = if force_interactive {
                false
            } else {
                match (
                    window.cursor_position(),
                    window.outer_position(),
                    window.outer_size(),
                ) {
                    (Ok(cursor), Ok(pos), Ok(size)) if size.width > 0 && size.height > 0 => {
                        let nx = (cursor.x - f64::from(pos.x)) / f64::from(size.width);
                        let ny = (cursor.y - f64::from(pos.y)) / f64::from(size.height);

                        // Elliptical hit region matching Darkdev's body centered in 340x360 window
                        let dx = (nx - 0.50) / 0.22;
                        let dy = (ny - 0.57) / 0.25;
                        let inside_pet = (dx * dx + dy * dy) <= 1.0;
                        !inside_pet
                    }
                    _ => false,
                }
            };

            if last_ignored != Some(should_ignore)
                && window.set_ignore_cursor_events(should_ignore).is_ok()
            {
                last_ignored = Some(should_ignore);
            }
        }
    });
}

fn spawn_auto_sleep_monitor(app: AppHandle, shared_state: SharedAppState) {
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(15));

        let slept = shared_state
            .lock()
            .map(|mut guard| guard.check_auto_sleep(Instant::now()))
            .unwrap_or(false);

        if slept {
            let _ = emit_state(
                &app,
                PetState::Sleep,
                Some("auto-sleep-timeout".to_string()),
            );
        }
    });
}

fn spawn_autonomous_movement_loop(
    app: AppHandle,
    window: WebviewWindow,
    shared_state: SharedAppState,
) {
    std::thread::spawn(move || {
        let mut direction: i32 = 1; // 1 = right, -1 = left
        let mut last_facing = "right";

        loop {
            std::thread::sleep(Duration::from_millis(40));

            let should_move = shared_state
                .lock()
                .map(|guard| {
                    guard.settings().autonomous_movement
                        && guard.current() == PetState::Idle
                        && !guard.is_ui_interactive()
                })
                .unwrap_or(false);

            if !should_move {
                continue;
            }

            let (Ok(Some(monitor)), Ok(pos), Ok(size)) = (
                window.current_monitor(),
                window.outer_position(),
                window.outer_size(),
            ) else {
                continue;
            };

            let work_area = monitor.work_area();
            let min_x = work_area.position.x;
            let max_x =
                (work_area.position.x + work_area.size.width as i32 - size.width as i32).max(min_x);
            let bottom_y = (work_area.position.y + work_area.size.height as i32
                - size.height as i32)
                .max(work_area.position.y);

            let step_px = (2.0 * monitor.scale_factor()).round().max(1.0) as i32;
            let mut next_x = pos.x + direction * step_px;

            if next_x >= max_x {
                next_x = max_x;
                direction = -1;
            } else if next_x <= min_x {
                next_x = min_x;
                direction = 1;
            }

            let next_y = if pos.y < bottom_y {
                (pos.y + step_px).min(bottom_y)
            } else {
                bottom_y
            };

            let facing = if direction >= 0 { "right" } else { "left" };
            if facing != last_facing {
                last_facing = facing;
                let _ = app.emit(EVENT_FACING_CHANGED, facing);
            }

            let _ = window.set_position(PhysicalPosition::new(next_x, next_y));
        }
    });
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    platform::load_dotenv(None);
    let shared_state = new_shared_state();
    let audio_engine = new_shared_audio_engine();
    let setup_state = shared_state.clone();

    let result = tauri::Builder::default()
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, _shortcut, event| {
                    if event.state() == ShortcutState::Pressed {
                        if let Some(window) = app.get_webview_window("main") {
                            let _ = window.set_ignore_cursor_events(false);
                            let _ = window.set_focus();
                        }
                        let _ = app.emit(EVENT_TOGGLE_PROMPT, ());
                    }
                })
                .build(),
        )
        .manage(shared_state)
        .manage(audio_engine)
        .setup(move |app| {
            let handle = app.handle().clone();
            platform::load_dotenv(Some(&handle));

            if let Some(saved) = platform::load_persisted_settings(&handle) {
                if let Ok(mut guard) = setup_state.lock() {
                    guard.set_autonomous_movement(saved.autonomous_movement);
                    guard.set_silent_mode(saved.silent_mode);
                }
            }

            tray::setup_tray(&handle, setup_state.clone())?;

            // Start local HTTP/WebSocket event server for Antigravity hooks & MCP
            let hub = server::start_local_server(handle.clone(), setup_state.clone());
            app.manage(hub);

            // Register global shortcut (Cmd/Ctrl + Shift + D) for Quick Prompt
            if let Err(err) = app.global_shortcut().register(GLOBAL_PROMPT_SHORTCUT) {
                eprintln!(
                    "Peringatan: gagal mendaftarkan global shortcut {GLOBAL_PROMPT_SHORTCUT}: {err}"
                );
            }

            if let Some(window) = app.get_webview_window("main") {
                platform::configure_app_and_window(app, &window);
                spawn_click_through_monitor(window.clone(), setup_state.clone());
                spawn_autonomous_movement_loop(handle.clone(), window, setup_state.clone());
            }

            spawn_auto_sleep_monitor(handle, setup_state.clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_current_state,
            get_settings,
            get_ai_config,
            save_ai_config,
            set_pet_state,
            set_autonomous_movement,
            set_silent_mode,
            set_ui_interactive,
            touch_activity,
            open_app,
            send_user_prompt,
            start_voice_capture,
            stop_voice_capture,
            test_cat_voice,
            set_dragging,
            set_ignore_cursor_events,
            clamp_window_to_screen,
        ])
        .run(tauri::generate_context!());

    if let Err(err) = result {
        eprintln!("Error menjalankan Darkdev Assistant: {err}");
    }
}
