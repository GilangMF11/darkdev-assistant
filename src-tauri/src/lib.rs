pub mod actions;
pub mod active_window;
pub mod agent;
pub mod ai;
pub mod audio;
pub mod browser;
pub mod browser_panel;
pub mod clipboard;
pub mod database;
pub mod docker;
pub mod figcraft;
pub mod focus;
pub mod kanban;
pub mod macros;
pub mod memory;
pub mod orchestrator;
pub mod platform;
pub mod postman;
pub mod server;
pub mod squad;
pub mod ssh;
pub mod state;
pub mod terminal;
pub mod tray;
pub mod updater;
pub mod vision;
pub mod wiki;
pub mod workspace;

use crate::agent::{
    new_shared_agent_log_store, new_shared_approval_hub, AgentLogEntry, SharedAgentLogStore,
    SharedApprovalHub,
};
use crate::audio::voice_fx::CatSfx;
use crate::audio::{new_shared_audio_engine, speak_with_cat_voice_async, SharedAudioEngine};
use crate::clipboard::{new_shared_clipboard_store, ClipboardEntry, SharedClipboardStore};
use crate::figcraft::{new_shared_figcraft_watch_manager, SharedFigcraftWatchManager};
use crate::focus::{FocusConfig, FocusManager};
use crate::macros::{CustomMacro, MacroRunResult};
use crate::memory::{new_shared_chat_memory, SharedChatMemory};
use crate::platform::StudioChatMessage;
use crate::postman::{new_shared_postman_watch_manager, SharedPostmanWatchManager};
use crate::server::{ActivityChangedPayload, ChatResponsePayload, ServerHub};
use crate::state::{
    new_shared_state, new_shared_studio_windows, PetSettings, PetState, SharedAppState,
    SharedStudioWindows, StateChangedPayload, EVENT_ACTIVITY_CHANGED, EVENT_AI_CONFIG_CHANGED,
    EVENT_CHAT_RESPONSE, EVENT_CHAT_STREAM, EVENT_FACING_CHANGED, EVENT_OPEN_EDITOR,
    EVENT_SETTINGS_CHANGED, EVENT_STATE_CHANGED, EVENT_TOGGLE_PROMPT,
};
use crate::terminal::{
    new_shared_terminal_manager, ProjectScript, SharedTerminalManager, TerminalAiAssistResult,
    TerminalStatus,
};
use crate::updater::{
    new_shared_updater_manager, SharedUpdaterManager, UpdaterStatusSnapshot,
};
use crate::workspace::{GitBranchesInfo, GitFileStatus, SearchMatch, WorkspaceEntry, WorkspaceInfo};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::{
    AppHandle, Emitter, Manager, PhysicalPosition, State, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder, WindowEvent,
};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

const GLOBAL_PROMPT_SHORTCUT: &str = "CommandOrControl+Shift+D";
const GLOBAL_EDITOR_SHORTCUT: &str = "CommandOrControl+Shift+E";

fn focus_or_open_studio_editor(app: &AppHandle) {
    let Some(sw) = app.try_state::<SharedStudioWindows>() else {
        return;
    };
    if let Some(label) = find_live_studio_window_label(app, sw.inner()) {
        if let Some(win) = app.get_webview_window(&label) {
            let _ = win.unminimize();
            let _ = win.show();
            let _ = win.set_focus();
            sw.set_last_focused(&label);
            let _ = app.emit_to(&label, EVENT_OPEN_EDITOR, ());
            return;
        }
    }
    // No Studio window is open yet: spawn one (editor is the default tab).
    let _ = spawn_studio_window(app, sw.inner(), platform::default_workspace_root());
}

fn emit_state(app: &AppHandle, pet_state: PetState, reason: Option<String>) -> Result<(), String> {
    app.emit(
        EVENT_STATE_CHANGED,
        StateChangedPayload {
            state: pet_state,
            reason,
        },
    )
    .map_err(|err| format!("Failed to emit state event: {err}"))
}

struct StudioChatPetGuard {
    app: AppHandle,
    shared: SharedAppState,
}

impl Drop for StudioChatPetGuard {
    fn drop(&mut self) {
        let restored = self
            .shared
            .lock()
            .map(|mut guard| {
                if guard.current() == PetState::Working || guard.current() == PetState::Talking {
                    guard.set_state(PetState::Idle)
                } else {
                    false
                }
            })
            .unwrap_or(false);
        if restored {
            let _ = emit_state(&self.app, PetState::Idle, Some("studio-ai-chat".to_string()));
        }
    }
}

fn begin_studio_chat_pet_activity(
    app: &AppHandle,
    shared: &SharedAppState,
    activity: String,
) -> StudioChatPetGuard {
    let working = shared
        .lock()
        .map(|mut guard| guard.set_state(PetState::Working))
        .unwrap_or(false);
    if working {
        let _ = emit_state(app, PetState::Working, Some("studio-ai-chat".to_string()));
    }
    let _ = app.emit(
        EVENT_ACTIVITY_CHANGED,
        ActivityChangedPayload {
            activity,
            state: PetState::Working,
        },
    );
    StudioChatPetGuard {
        app: app.clone(),
        shared: shared.clone(),
    }
}

#[tauri::command]
fn get_current_state(shared: State<'_, SharedAppState>) -> Result<PetState, String> {
    let guard = shared
        .lock()
        .map_err(|_| "State lock poisoned".to_string())?;
    Ok(guard.current())
}

#[tauri::command]
fn get_active_app(
    shared: State<'_, SharedAppState>,
) -> Result<Option<active_window::ActiveApp>, String> {
    let guard = shared
        .lock()
        .map_err(|_| "State lock poisoned".to_string())?;
    Ok(guard.active_app())
}

#[tauri::command]
fn get_accessibility_permission() -> bool {
    active_window::is_accessibility_trusted()
}

#[tauri::command]
fn open_accessibility_settings() -> Result<(), String> {
    active_window::open_accessibility_settings()
}

#[tauri::command]
fn get_screen_recording_permission() -> bool {
    vision::is_screen_recording_granted()
}

#[tauri::command]
fn open_screen_recording_settings() -> Result<(), String> {
    vision::open_screen_recording_settings()
}

#[tauri::command]
fn set_screen_vision_enabled(
    app: AppHandle,
    shared: State<'_, SharedAppState>,
    enabled: bool,
) -> Result<PetSettings, String> {
    let (changed, settings) = {
        let mut guard = shared
            .lock()
            .map_err(|_| "State lock poisoned".to_string())?;
        let changed = guard.set_screen_vision_enabled(enabled);
        (changed, guard.settings())
    };

    if changed {
        platform::save_persisted_settings(&app, &settings)?;
        app.emit(EVENT_SETTINGS_CHANGED, settings.clone())
            .map_err(|err| format!("Failed to emit settings event: {err}"))?;
    }
    Ok(settings)
}

#[tauri::command]
fn set_agent_mode(
    app: AppHandle,
    shared: State<'_, SharedAppState>,
    enabled: bool,
) -> Result<PetSettings, String> {
    let (changed, settings) = {
        let mut guard = shared
            .lock()
            .map_err(|_| "State lock poisoned".to_string())?;
        let changed = guard.set_agent_mode(enabled);
        (changed, guard.settings())
    };

    if changed {
        platform::save_persisted_settings(&app, &settings)?;
        app.emit(EVENT_SETTINGS_CHANGED, settings.clone())
            .map_err(|err| format!("Failed to emit settings event: {err}"))?;
    }
    Ok(settings)
}

#[tauri::command]
fn agent_respond_approval(
    app: AppHandle,
    approvals: State<'_, SharedApprovalHub>,
    id: String,
    approved: bool,
    allow_all_session: Option<bool>,
) -> bool {
    let handled = approvals.respond_with_session(&id, approved, allow_all_session.unwrap_or(false));
    let _ = app.emit(
        state::EVENT_AGENT_APPROVAL_RESOLVED,
        agent::ApprovalResolvedPayload { id },
    );
    handled
}

#[tauri::command]
fn agent_cancel(app: AppHandle, approvals: State<'_, SharedApprovalHub>) {
    approvals.cancel_all();
    let _ = app.emit(
        state::EVENT_AGENT_APPROVAL_RESOLVED,
        agent::ApprovalResolvedPayload {
            id: "*".to_string(),
        },
    );
}

const BASE_AVATAR_WINDOW_W: f64 = 340.0;
const BASE_AVATAR_WINDOW_H: f64 = 360.0;

fn apply_avatar_window_scale(window: &WebviewWindow, scale_pct: u16) {
    let factor = (f64::from(state::clamp_pet_scale(scale_pct)) / 100.0).max(1.0);
    let target_w = (BASE_AVATAR_WINDOW_W * factor).round();
    let target_h = (BASE_AVATAR_WINDOW_H * factor).round();
    let _ = window.set_size(tauri::Size::Logical(tauri::LogicalSize::new(target_w, target_h)));
}

#[tauri::command]
fn set_pet_scale(
    app: AppHandle,
    shared: State<'_, SharedAppState>,
    scale: u16,
) -> Result<PetSettings, String> {
    let (changed, settings) = {
        let mut guard = shared
            .lock()
            .map_err(|_| "State lock poisoned".to_string())?;
        let changed = guard.set_pet_scale(scale);
        (changed, guard.settings())
    };

    if let Some(win) = app.get_webview_window("main") {
        apply_avatar_window_scale(&win, settings.pet_scale);
    }
    if changed {
        platform::save_persisted_settings(&app, &settings)?;
        app.emit(EVENT_SETTINGS_CHANGED, settings.clone())
            .map_err(|err| format!("Failed to emit settings event: {err}"))?;
    }
    Ok(settings)
}

#[tauri::command]
fn set_window_title_context(
    app: AppHandle,
    shared: State<'_, SharedAppState>,
    enabled: bool,
) -> Result<PetSettings, String> {
    let (changed, settings) = {
        let mut guard = shared
            .lock()
            .map_err(|_| "State lock poisoned".to_string())?;
        let changed = guard.set_window_title_context(enabled);
        (changed, guard.settings())
    };

    if changed {
        platform::save_persisted_settings(&app, &settings)?;
        app.emit(EVENT_SETTINGS_CHANGED, settings.clone())
            .map_err(|err| format!("Failed to emit settings event: {err}"))?;
    }
    Ok(settings)
}

#[tauri::command]
fn set_deep_app_context(
    app: AppHandle,
    shared: State<'_, SharedAppState>,
    enabled: bool,
) -> Result<PetSettings, String> {
    let (changed, settings) = {
        let mut guard = shared
            .lock()
            .map_err(|_| "State lock poisoned".to_string())?;
        let changed = guard.set_deep_app_context(enabled);
        (changed, guard.settings())
    };

    if changed {
        platform::save_persisted_settings(&app, &settings)?;
        app.emit(EVENT_SETTINGS_CHANGED, settings.clone())
            .map_err(|err| format!("Failed to emit settings event: {err}"))?;
    }
    Ok(settings)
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
    let _ = app.emit(EVENT_AI_CONFIG_CHANGED, saved.clone());
    let active_model = if saved.llm_provider == "gemini" {
        saved.gemini_model.as_str()
    } else if !saved.llm_model.is_empty() {
        saved.llm_model.as_str()
    } else {
        saved.llm_provider.as_str()
    };
    let _ = app.emit(
        EVENT_CHAT_RESPONSE,
        ChatResponsePayload {
            text: format!(
                "AI settings saved! ({} · {})",
                saved.llm_provider, active_model
            ),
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
        platform::save_persisted_settings(&app, &settings)?;
        app.emit(EVENT_SETTINGS_CHANGED, settings.clone())
            .map_err(|err| format!("Failed to emit settings event: {err}"))?;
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
        platform::save_persisted_settings(&app, &settings)?;
        app.emit(EVENT_SETTINGS_CHANGED, settings.clone())
            .map_err(|err| format!("Failed to emit settings event: {err}"))?;
    }
    Ok(settings)
}

#[tauri::command]
fn focus_get_config(focus_state: State<'_, Arc<FocusManager>>) -> FocusConfig {
    focus_state.config()
}

#[tauri::command]
fn focus_get_status(focus_state: State<'_, Arc<FocusManager>>) -> focus::FocusStatus {
    focus_state.status()
}

#[tauri::command]
fn focus_save_config(
    app: AppHandle,
    shared: State<'_, SharedAppState>,
    focus_state: State<'_, Arc<FocusManager>>,
    config: FocusConfig,
) -> Result<focus::FocusStatus, String> {
    focus::apply_config(&app, shared.inner(), focus_state.inner(), config)
}

#[tauri::command]
fn focus_snooze(
    app: AppHandle,
    shared: State<'_, SharedAppState>,
    focus_state: State<'_, Arc<FocusManager>>,
    minutes: Option<u32>,
) -> Result<focus::FocusStatus, String> {
    focus::snooze(
        &app,
        shared.inner(),
        focus_state.inner(),
        minutes.unwrap_or(60),
    )
}

#[tauri::command]
fn focus_skip_today(
    app: AppHandle,
    shared: State<'_, SharedAppState>,
    focus_state: State<'_, Arc<FocusManager>>,
) -> Result<focus::FocusStatus, String> {
    focus::skip_tonight(&app, shared.inner(), focus_state.inner())
}

#[tauri::command]
fn chat_clear_memory(app: AppHandle, memory: State<'_, SharedChatMemory>) -> Result<(), String> {
    let mut guard = memory
        .lock()
        .map_err(|_| "Memory lock poisoned".to_string())?;
    guard.clear();
    drop(guard);

    let _ = app.emit(
        EVENT_CHAT_RESPONSE,
        ChatResponsePayload {
            text: "Memori chat dibersihkan.".to_string(),
            duration_ms: 3000,
        },
    );
    Ok(())
}

#[tauri::command]
fn chat_memory_status(
    memory: State<'_, SharedChatMemory>,
) -> Result<memory::ChatMemoryStatus, String> {
    memory
        .lock()
        .map(|guard| guard.status())
        .map_err(|_| "Memory lock poisoned".to_string())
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
            .map_err(|err| format!("Failed to disable click-through: {err}"))?;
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

fn execute_local_action(shared: &SharedAppState, action: actions::LocalAction) -> (String, CatSfx) {
    match action {
        actions::LocalAction::OpenUrl { display, url } => match actions::open_url(&url) {
            Ok(()) => (format!("Meow! Opening {display}..."), CatSfx::Mew),
            Err(err) => (format!("Meow? {err}"), CatSfx::Purr),
        },
        actions::LocalAction::OpenApp(app_name) => match actions::open_application(&app_name) {
            Ok(resolved) => (
                format!("Meow! Opening {}...", resolved.display_name),
                CatSfx::Mew,
            ),
            Err(err) => (format!("Meow? {err}"), CatSfx::Purr),
        },
        actions::LocalAction::CloseApp(app_name) => match actions::close_application(&app_name) {
            Ok(resolved) => (
                format!("Meow! Closing {}...", resolved.display_name),
                CatSfx::Mew,
            ),
            Err(err) => (format!("Meow? {err}"), CatSfx::Purr),
        },
        actions::LocalAction::Media(cmd) => match actions::execute_media_command(cmd) {
            Ok(msg) => (msg.to_string(), CatSfx::Mew),
            Err(err) => (format!("Meow? {err}"), CatSfx::Purr),
        },
        actions::LocalAction::Browser(cmd) => {
            let active = shared.lock().ok().and_then(|guard| guard.active_app());
            match actions::execute_browser_command(cmd, active.as_ref()) {
                Ok(msg) => (msg.to_string(), CatSfx::Mew),
                Err(err) => (format!("Meow? {err}"), CatSfx::Purr),
            }
        }
        actions::LocalAction::Suggest { input, suggestions } => {
            let message = if suggestions.is_empty() {
                format!(
                    "Meow? I don't recognize '{input}' yet. Try 'buka <app name>' or 'buka <url>'."
                )
            } else {
                format!("Meow? Did you mean: {}?", suggestions.join(" / "))
            };
            (message, CatSfx::Purr)
        }
    }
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
    let (message, sfx) = execute_local_action(shared, action);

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
    let message = format!("Meow! Opening {}...", resolved.display_name);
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
    memory: SharedChatMemory,
    approvals: SharedApprovalHub,
    prompt: String,
) {
    hub.broadcast_user_prompt(&prompt);

    let history = memory
        .lock()
        .map(|mut guard| guard.snapshot())
        .unwrap_or_default();

    let vision_question = vision::parse_vision_prompt(&prompt);

    let (changed, current, mut active_app, deep_context_enabled, vision_enabled, agent_mode) =
        match shared.lock() {
            Ok(mut guard) => {
                let settings = guard.settings();
                let changed = guard.set_state(PetState::Working);
                (
                    changed,
                    guard.current(),
                    guard.active_app(),
                    settings.deep_app_context,
                    settings.screen_vision_enabled,
                    settings.agent_mode,
                )
            }
            Err(_) => (false, PetState::Idle, None, false, false, false),
        };
    if changed {
        let _ = emit_state(&app, current, Some("user-prompt".to_string()));
    }

    let thinking_msg = if vision_question.is_some() {
        "Meow... one second, let me check your screen first!"
    } else {
        "Meow... one second, let me think first!"
    };
    let _ = app.emit(
        EVENT_CHAT_RESPONSE,
        ChatResponsePayload {
            text: thinking_msg.to_string(),
            duration_ms: 8000,
        },
    );

    tauri::async_runtime::spawn(async move {
        let mut effective_prompt = prompt.clone();
        let mut image_b64: Option<String> = None;

        if let Some(question) = vision_question {
            if !vision_enabled {
                let msg = "Meow! Screen Vision (Level 4) is still disabled. Enable it first in Darkdev Settings!".to_string();
                let _ = app.emit(
                    EVENT_CHAT_RESPONSE,
                    ChatResponsePayload {
                        text: msg,
                        duration_ms: 6000,
                    },
                );
                let restored = shared
                    .lock()
                    .map(|mut g| g.set_state(PetState::Idle))
                    .unwrap_or(false);
                if restored {
                    let _ = emit_state(&app, PetState::Idle, Some("vision-disabled".to_string()));
                }
                return;
            }

            if let Some(ref app_ctx) = active_app {
                if let Err(err) = vision::check_capture_privacy(
                    Some(&app_ctx.name),
                    app_ctx.bundle_id.as_deref(),
                    app_ctx.window_title.as_deref(),
                ) {
                    let _ = app.emit(
                        EVENT_CHAT_RESPONSE,
                        ChatResponsePayload {
                            text: format!("Meow! {err}"),
                            duration_ms: 6000,
                        },
                    );
                    let restored = shared
                        .lock()
                        .map(|mut g| g.set_state(PetState::Idle))
                        .unwrap_or(false);
                    if restored {
                        let _ =
                            emit_state(&app, PetState::Idle, Some("vision-privacy-block".to_string()));
                    }
                    return;
                }
            }

            match vision::capture_screen_jpeg_base64() {
                Ok(encoded) => {
                    effective_prompt = question;
                    image_b64 = Some(encoded);
                }
                Err(err) => {
                    let _ = app.emit(
                        EVENT_CHAT_RESPONSE,
                        ChatResponsePayload {
                            text: format!("Meow? {err}"),
                            duration_ms: 6500,
                        },
                    );
                    let restored = shared
                        .lock()
                        .map(|mut g| g.set_state(PetState::Idle))
                        .unwrap_or(false);
                    if restored {
                        let _ = emit_state(&app, PetState::Idle, Some("vision-error".to_string()));
                    }
                    return;
                }
            }
        }

        if deep_context_enabled {
            if let Some(ref mut app_ctx) = active_app {
                active_window::enrich_level3_context(app_ctx);
            }
        }

        let ai_result: Result<(String, bool), String> = if agent_mode {
            let ws_path = std::path::PathBuf::from(platform::default_workspace_root());
            let _approval_session = approvals.begin_multi_step_session("main");
            agent::run_agent_turn(
                &app,
                &approvals,
                &ws_path,
                &effective_prompt,
                &history,
                active_app.as_ref(),
                image_b64.as_deref(),
            )
            .await
            .map(|r| (r.answer, r.used_tools > 0))
        } else {
            // Respect the configured provider (Gemini/OpenAI/Anthropic/Ollama/agy/Copilot/...)
            // instead of hardcoding Gemini for avatar/desktop-pet chat.
            ai::ask_llm(
                &effective_prompt,
                &history,
                active_app.as_ref(),
                image_b64.as_deref(),
                None,
                true,
                None,
            )
            .await
            .map(|ans| (ans, false))
        };

        match ai_result {
            Ok((answer, used_tools)) => {
                if let Ok(mut guard) = memory.lock() {
                    guard.push_exchange(&prompt, &answer);
                }

                if used_tools {
                    crate::audio::play_finish_notification_async(app.clone(), shared.clone());
                }

                let duration_ms = server::compute_bubble_duration_ms(&answer, None);
                let _ = app.emit(
                    EVENT_CHAT_RESPONSE,
                    ChatResponsePayload {
                        text: answer.clone(),
                        duration_ms,
                    },
                );

                // When audio is muted, the TTS thread returns early and never
                // transitions back to Idle. Restore the state explicitly so the
                // pet does not stay in WORKING after answering.
                let muted = shared
                    .lock()
                    .map(|guard| guard.is_audio_suppressed())
                    .unwrap_or(false);

                if muted {
                    let restored = shared
                        .lock()
                        .map(|mut guard| {
                            if guard.current() == PetState::Working {
                                guard.set_state(PetState::Idle)
                            } else {
                                false
                            }
                        })
                        .unwrap_or(false);
                    if restored {
                        let _ =
                            emit_state(&app, PetState::Idle, Some("ai-answer-silent".to_string()));
                    }
                } else {
                    speak_with_cat_voice_async(
                        app,
                        shared,
                        answer,
                        CatSfx::Auto,
                        audio.voice_config,
                        false,
                    );
                }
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
    memory: State<'_, SharedChatMemory>,
    approvals: State<'_, SharedApprovalHub>,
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
        memory.inner().clone(),
        approvals.inner().clone(),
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
    memory: State<'_, SharedChatMemory>,
    approvals: State<'_, SharedApprovalHub>,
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
                memory.inner().clone(),
                approvals.inner().clone(),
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
        .unwrap_or_else(|| "Meow! Darkdev is ready to help you code today!".to_string());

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
        .map_err(|err| format!("Failed to configure click-through: {err}"))
}

#[tauri::command]
fn clamp_window_to_screen(app: AppHandle, window: WebviewWindow) -> Result<(), String> {
    let Some(monitor) = window
        .current_monitor()
        .map_err(|err| format!("Failed to read active monitor: {err}"))?
    else {
        return Ok(());
    };

    let pos = window
        .outer_position()
        .map_err(|err| format!("Failed to read window position: {err}"))?;
    let size = window
        .outer_size()
        .map_err(|err| format!("Failed to read window size: {err}"))?;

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
            .map_err(|err| format!("Failed to set window position: {err}"))?;
    }

    platform::save_window_position(&app, &window);
    Ok(())
}

fn spawn_click_through_monitor(window: WebviewWindow, shared_state: SharedAppState) {
    std::thread::spawn(move || {
        let mut last_ignored: Option<bool> = None;

        loop {
            std::thread::sleep(Duration::from_millis(16));

            let (force_interactive, pet_scale_pct) = shared_state
                .lock()
                .map(|guard| {
                    (
                        guard.current() == PetState::Dragging || guard.is_ui_interactive(),
                        guard.pet_scale(),
                    )
                })
                .unwrap_or((false, state::DEFAULT_PET_SCALE));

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

                        // When shrunk (< 100%), window stays at base size so modals fit while canvas shrinks;
                        // scale the hit ellipse down proportionally so desktop around the smaller pet stays click-through.
                        let hit_scale = (f64::from(pet_scale_pct) / 100.0).min(1.0);
                        let rx = 0.34 * hit_scale;
                        let ry = 0.36 * hit_scale;
                        let dx = (nx - 0.50) / rx;
                        let dy = (ny - 0.54) / ry;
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

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StudioWindowInfo {
    pub label: String,
    pub workspace_root: String,
    pub project_name: String,
    pub is_current: bool,
    pub focused_existing: bool,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecentProjectInfo {
    pub path: String,
    pub name: String,
    pub exists: bool,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectSwitcherData {
    pub current_window_label: String,
    pub current_workspace_root: String,
    pub open_windows: Vec<StudioWindowInfo>,
    pub recent_projects: Vec<RecentProjectInfo>,
}

fn project_name_from_root(root: &str) -> String {
    let trimmed = root.trim();
    if trimmed.is_empty() {
        return "Workspace".to_string();
    }
    Path::new(trimmed)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| trimmed.to_string())
}

const STUDIO_WINDOW_TITLE: &str = "DarkDev Studio";

fn resolve_window_workspace(window: &WebviewWindow, studio_windows: &SharedStudioWindows) -> String {
    studio_windows
        .get_workspace(window.label())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(platform::default_workspace_root)
}

fn spawn_studio_window(
    app: &AppHandle,
    studio_windows: &SharedStudioWindows,
    workspace_root: String,
) -> Result<StudioWindowInfo, String> {
    let normalized = platform::normalize_workspace_key(&workspace_root);
    let label = studio_windows.next_label();
    studio_windows.set_workspace(&label, normalized.clone());
    studio_windows.set_last_focused(&label);

    let win = match WebviewWindowBuilder::new(app, &label, WebviewUrl::App("studio.html".into()))
        .title(STUDIO_WINDOW_TITLE)
        .inner_size(1140.0, 740.0)
        .min_inner_size(780.0, 520.0)
        .resizable(true)
        .decorations(true)
        .transparent(false)
        .background_color(tauri::window::Color(20, 20, 21, 255))
        .center()
        .build()
    {
        Ok(win) => win,
        Err(err) => {
            studio_windows.remove(&label);
            return Err(format!("Failed to open Darkdev Studio window: {err}"));
        }
    };

    let _ = win.show();
    let _ = win.set_focus();
    Ok(StudioWindowInfo {
        label,
        project_name: project_name_from_root(&normalized),
        workspace_root: normalized,
        is_current: false,
        focused_existing: false,
    })
}

fn find_live_studio_window_label(
    app: &AppHandle,
    studio_windows: &SharedStudioWindows,
) -> Option<String> {
    if let Some(last) = studio_windows.last_focused() {
        if app.get_webview_window(&last).is_some() {
            return Some(last);
        }
    }
    app.webview_windows()
        .keys()
        .find(|label| label.starts_with("studio"))
        .cloned()
}

pub fn open_studio_window_internal(app: &AppHandle) -> Result<(), String> {
    let studio_windows = app
        .try_state::<SharedStudioWindows>()
        .map(|s| s.inner().clone())
        .unwrap_or_else(new_shared_studio_windows);

    if let Some(label) = find_live_studio_window_label(app, &studio_windows) {
        if let Some(win) = app.get_webview_window(&label) {
            let _ = win.unminimize();
            let _ = win.show();
            let _ = win.set_focus();
            studio_windows.set_last_focused(&label);
            return Ok(());
        }
    }

    let root = platform::default_workspace_root();
    spawn_studio_window(app, &studio_windows, root)?;
    Ok(())
}

/// Triggers a proactive contextual reaction on the desktop pet (speech bubble, brief animation, and sound).
pub fn trigger_proactive_reaction(
    app: &AppHandle,
    shared: &SharedAppState,
    message: String,
    sfx: CatSfx,
    play_finish_sound: bool,
) {
    let duration_ms = server::compute_bubble_duration_ms(&message, None);
    let _ = app.emit(
        EVENT_CHAT_RESPONSE,
        ChatResponsePayload {
            text: message,
            duration_ms,
        },
    );

    if play_finish_sound {
        crate::audio::play_finish_notification_async(app.clone(), shared.clone());
    } else {
        crate::audio::play_cat_sfx_async(app.clone(), shared.clone(), sfx, false);
    }

    let should_animate = shared
        .lock()
        .map(|mut guard| {
            if guard.current() == PetState::Idle {
                guard.set_state(PetState::Talking)
            } else {
                false
            }
        })
        .unwrap_or(false);

    if should_animate {
        let _ = emit_state(app, PetState::Talking, Some("proactive-reaction".to_string()));
        let app_clone = app.clone();
        let shared_clone = shared.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(Duration::from_millis(3200)).await;
            let restored = shared_clone
                .lock()
                .map(|mut guard| {
                    if guard.current() == PetState::Talking {
                        guard.set_state(PetState::Idle)
                    } else {
                        false
                    }
                })
                .unwrap_or(false);
            if restored {
                let _ = emit_state(&app_clone, PetState::Idle, Some("proactive-done".to_string()));
            }
        });
    }
}

#[tauri::command]
fn set_appearance_and_proactive(
    app: AppHandle,
    shared: State<'_, SharedAppState>,
    studio_theme: String,
    pet_skin: String,
    pet_accessory: String,
    proactive_reactions: bool,
) -> Result<PetSettings, String> {
    let (changed, settings) = {
        let mut guard = shared
            .lock()
            .map_err(|_| "State lock poisoned".to_string())?;
        let c1 = guard.set_appearance(&studio_theme, &pet_skin, &pet_accessory);
        let c2 = guard.set_proactive_reactions(proactive_reactions);
        (c1 || c2, guard.settings())
    };

    if changed {
        platform::save_persisted_settings(&app, &settings)?;
        app.emit(EVENT_SETTINGS_CHANGED, settings.clone())
            .map_err(|err| format!("Failed to emit settings event: {err}"))?;
    }
    Ok(settings)
}

#[tauri::command]
async fn open_studio_window(
    app: AppHandle,
    window: WebviewWindow,
    studio_windows: State<'_, SharedStudioWindows>,
    workspace_path: Option<String>,
    force_new: Option<bool>,
) -> Result<StudioWindowInfo, String> {
    let force = force_new.unwrap_or(false);
    let trimmed_path = workspace_path
        .map(|s| platform::expand_tilde_path(&s))
        .filter(|s| !s.is_empty());

    if let Some(target_root) = trimmed_path {
        if !PathBuf::from(&target_root).is_dir() {
            return Err(format!("Workspace folder not found: '{target_root}'"));
        }
        if !force {
            if let Some(existing_label) = studio_windows.find_by_workspace(&target_root) {
                if let Some(existing_win) = app.get_webview_window(&existing_label) {
                    let _ = existing_win.unminimize();
                    let _ = existing_win.show();
                    let _ = existing_win.set_focus();
                    studio_windows.set_last_focused(&existing_label);
                    let normalized = platform::normalize_workspace_key(&target_root);
                    return Ok(StudioWindowInfo {
                        is_current: existing_label == window.label(),
                        label: existing_label,
                        project_name: project_name_from_root(&normalized),
                        workspace_root: normalized,
                        focused_existing: true,
                    });
                } else {
                    studio_windows.remove(&existing_label);
                }
            }
        }
        let _ = platform::record_recent_workspace(&app, &target_root);
        return spawn_studio_window(&app, studio_windows.inner(), target_root);
    }

    if force {
        let initial_root = resolve_window_workspace(&window, studio_windows.inner());
        return spawn_studio_window(&app, studio_windows.inner(), initial_root);
    }

    if let Some(label) = find_live_studio_window_label(&app, studio_windows.inner()) {
        if let Some(win) = app.get_webview_window(&label) {
            let _ = win.unminimize();
            let _ = win.show();
            let _ = win.set_focus();
            studio_windows.set_last_focused(&label);
            let root = studio_windows
                .get_workspace(&label)
                .unwrap_or_else(platform::default_workspace_root);
            return Ok(StudioWindowInfo {
                is_current: label == window.label(),
                label,
                project_name: project_name_from_root(&root),
                workspace_root: root,
                focused_existing: true,
            });
        }
    }

    let root = platform::default_workspace_root();
    spawn_studio_window(&app, studio_windows.inner(), root)
}

#[tauri::command]
fn workspace_list_projects(
    app: AppHandle,
    window: WebviewWindow,
    studio_windows: State<'_, SharedStudioWindows>,
) -> ProjectSwitcherData {
    let current_label = window.label().to_string();
    let current_root = resolve_window_workspace(&window, studio_windows.inner());

    let mut open_windows = Vec::new();
    for (label, root) in studio_windows.snapshot() {
        if app.get_webview_window(&label).is_some() {
            open_windows.push(StudioWindowInfo {
                is_current: label == current_label,
                project_name: project_name_from_root(&root),
                label,
                workspace_root: root,
                focused_existing: false,
            });
        } else {
            studio_windows.remove(&label);
        }
    }

    let recent_projects = platform::load_recent_workspaces(&app)
        .into_iter()
        .map(|p| RecentProjectInfo {
            name: project_name_from_root(&p),
            exists: Path::new(&p).is_dir(),
            path: p,
        })
        .collect();

    ProjectSwitcherData {
        current_window_label: current_label,
        current_workspace_root: current_root,
        open_windows,
        recent_projects,
    }
}

#[tauri::command]
fn studio_focus_window(
    app: AppHandle,
    studio_windows: State<'_, SharedStudioWindows>,
    label: String,
) -> Result<(), String> {
    let Some(win) = app.get_webview_window(&label) else {
        studio_windows.remove(&label);
        return Err(format!("Window '{label}' is no longer active."));
    };
    let _ = win.unminimize();
    let _ = win.show();
    win.set_focus()
        .map_err(|err| format!("Failed to focus window: {err}"))?;
    studio_windows.set_last_focused(&label);
    Ok(())
}

#[tauri::command]
fn workspace_remove_recent(app: AppHandle, path: String) -> Result<Vec<String>, String> {
    platform::remove_recent_workspace(&app, &path)
}

#[tauri::command]
fn terminal_status(
    window: WebviewWindow,
    studio_windows: State<'_, SharedStudioWindows>,
    term: State<'_, SharedTerminalManager>,
    session_id: Option<u64>,
) -> TerminalStatus {
    let cwd = resolve_window_workspace(&window, studio_windows.inner());
    term.status(window.label(), session_id, &cwd)
}

#[tauri::command]
fn terminal_start(
    app: AppHandle,
    window: WebviewWindow,
    studio_windows: State<'_, SharedStudioWindows>,
    term: State<'_, SharedTerminalManager>,
    cwd: Option<String>,
    cols: Option<u16>,
    rows: Option<u16>,
) -> Result<TerminalStatus, String> {
    let dir = cwd
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| resolve_window_workspace(&window, studio_windows.inner()));
    term.start(app, window.label(), &dir, cols, rows)
}

#[tauri::command]
fn terminal_write(
    window: WebviewWindow,
    term: State<'_, SharedTerminalManager>,
    session_id: Option<u64>,
    input: String,
) -> Result<(), String> {
    term.write_input(window.label(), session_id, &input)
}

#[tauri::command]
fn terminal_resize(
    window: WebviewWindow,
    term: State<'_, SharedTerminalManager>,
    session_id: u64,
    cols: u16,
    rows: u16,
) -> Result<(), String> {
    term.resize(window.label(), session_id, cols, rows)
}

#[tauri::command]
fn terminal_run_command(
    app: AppHandle,
    window: WebviewWindow,
    studio_windows: State<'_, SharedStudioWindows>,
    term: State<'_, SharedTerminalManager>,
    session_id: Option<u64>,
    command: String,
) -> Result<TerminalStatus, String> {
    let cwd = resolve_window_workspace(&window, studio_windows.inner());
    term.run_command(app, window.label(), session_id, &cwd, &command)
}

#[tauri::command]
fn terminal_kill(
    window: WebviewWindow,
    term: State<'_, SharedTerminalManager>,
    session_id: Option<u64>,
) {
    match session_id {
        Some(id) => term.kill_session(window.label(), id),
        None => term.kill_window(window.label()),
    }
}

#[tauri::command]
fn terminal_project_scripts(
    window: WebviewWindow,
    studio_windows: State<'_, SharedStudioWindows>,
) -> Vec<ProjectScript> {
    let ws = PathBuf::from(resolve_window_workspace(&window, studio_windows.inner()));
    terminal::list_project_scripts(&ws)
}

#[tauri::command]
async fn terminal_ai_assist(
    window: WebviewWindow,
    studio_windows: State<'_, SharedStudioWindows>,
    instruction: String,
    cwd: String,
    shell: String,
    provider: Option<String>,
) -> Result<TerminalAiAssistResult, String> {
    let inst = instruction.trim();
    if inst.is_empty() {
        return Err("AI Command Assist instruction cannot be empty.".to_string());
    }
    if inst.chars().count() > 1000 {
        return Err("AI Command Assist instruction must be at most 1000 characters.".to_string());
    }
    let ws_root = resolve_window_workspace(&window, studio_windows.inner());
    let project_name = project_name_from_root(&ws_root);
    let os_name = std::env::consts::OS;
    let effective_cwd = if cwd.trim().is_empty() {
        ws_root.as_str()
    } else {
        cwd.trim()
    };
    let effective_shell = if shell.trim().is_empty() {
        "shell"
    } else {
        shell.trim()
    };

    let prompt = format!(
        "Kamu adalah asisten CLI Darkdev Studio. Ubah instruksi pengguna menjadi SATU perintah shell yang aman, akurat, dan siap dijalankan.\n\
         Konteks:\n- OS: {os_name}\n- Shell: {effective_shell}\n- Proyek: {project_name}\n- CWD: {effective_cwd}\n\n\
         Instruksi pengguna: {inst}\n\n\
         Kembalikan HANYA JSON valid tanpa teks tambahan dengan format persis:\n\
         {{\"command\": \"<satu perintah shell>\", \"explanation\": \"<penjelasan singkat 1-2 kalimat dalam Bahasa Indonesia>\"}}"
    );

    let provider_override = provider
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ai::LlmProvider::parse);

    let raw = ai::ask_llm(&prompt, &[], None, None, None, true, provider_override).await?;
    terminal::parse_ai_command_json(&raw)
}

#[tauri::command]
async fn browser_probe_url(url: String) -> browser_panel::BrowserProbeResult {
    browser_panel::probe_url(&url).await
}

#[tauri::command]
async fn browser_start_proxy(url: String) -> Result<String, String> {
    browser_panel::start_local_proxy(&url).await
}

#[tauri::command]
fn browser_open_window(app: AppHandle, url: String) -> Result<(), String> {
    browser_panel::open_in_app_window(&app, &url)
}

#[tauri::command]
fn terminal_open_url(url: String) -> Result<(), String> {
    let trimmed = url.trim();
    if !trimmed.starts_with("http://") && !trimmed.starts_with("https://") {
        return Err("Only http:// or https:// URLs are allowed.".to_string());
    }
    actions::open_url(trimmed)
}

#[tauri::command]
fn workspace_get_info(
    window: WebviewWindow,
    studio_windows: State<'_, SharedStudioWindows>,
) -> WorkspaceInfo {
    let ws = PathBuf::from(resolve_window_workspace(&window, studio_windows.inner()));
    workspace::get_workspace_info(&ws)
}

#[tauri::command]
fn workspace_list_tree(
    window: WebviewWindow,
    studio_windows: State<'_, SharedStudioWindows>,
    rel_path: Option<String>,
) -> Result<Vec<WorkspaceEntry>, String> {
    let ws = PathBuf::from(resolve_window_workspace(&window, studio_windows.inner()));
    let path = rel_path.unwrap_or_else(|| ".".to_string());
    workspace::list_entries(&ws, &path)
}

#[tauri::command]
fn workspace_list_all_paths(
    window: WebviewWindow,
    studio_windows: State<'_, SharedStudioWindows>,
    max_entries: Option<usize>,
) -> Result<Vec<WorkspaceEntry>, String> {
    let ws = PathBuf::from(resolve_window_workspace(&window, studio_windows.inner()));
    workspace::list_all_paths(&ws, max_entries.unwrap_or(600))
}

#[tauri::command]
fn workspace_android_emulators(
    window: WebviewWindow,
    studio_windows: State<'_, SharedStudioWindows>,
) -> workspace::AndroidEmulatorInfo {
    let ws = PathBuf::from(resolve_window_workspace(&window, studio_windows.inner()));
    workspace::list_android_emulators(&ws)
}

#[tauri::command]
fn workspace_launch_android_emulator(avd_name: String) -> Result<String, String> {
    workspace::launch_android_emulator(&avd_name)
}

#[tauri::command]
fn workspace_read_file(
    window: WebviewWindow,
    studio_windows: State<'_, SharedStudioWindows>,
    rel_path: String,
) -> Result<String, String> {
    let ws = PathBuf::from(resolve_window_workspace(&window, studio_windows.inner()));
    workspace::read_workspace_file(&ws, &rel_path)
}

#[tauri::command]
fn workspace_files_signature(
    window: WebviewWindow,
    studio_windows: State<'_, SharedStudioWindows>,
    rel_paths: Vec<String>,
) -> Vec<(String, String)> {
    let ws = PathBuf::from(resolve_window_workspace(&window, studio_windows.inner()));
    rel_paths
        .into_iter()
        .take(32)
        .filter_map(|rel| {
            let resolved = agent::resolve_workspace_path(&ws, &rel).ok()?;
            let sig = match std::fs::metadata(&resolved) {
                Ok(meta) if meta.is_file() => {
                    let mtime = meta
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| d.as_nanos())
                        .unwrap_or(0);
                    format!("{}:{mtime}", meta.len())
                }
                _ => "missing".to_string(),
            };
            Some((rel, sig))
        })
        .collect()
}

#[tauri::command]
fn workspace_write_file(
    window: WebviewWindow,
    studio_windows: State<'_, SharedStudioWindows>,
    rel_path: String,
    content: String,
) -> Result<usize, String> {
    let ws = PathBuf::from(resolve_window_workspace(&window, studio_windows.inner()));
    workspace::write_workspace_file(&ws, &rel_path, &content)
}

#[tauri::command]
fn workspace_create_entry(
    window: WebviewWindow,
    studio_windows: State<'_, SharedStudioWindows>,
    rel_path: String,
    is_dir: bool,
) -> Result<(), String> {
    let ws = PathBuf::from(resolve_window_workspace(&window, studio_windows.inner()));
    workspace::create_workspace_entry(&ws, &rel_path, is_dir)
}

#[tauri::command]
fn workspace_delete_entry(
    window: WebviewWindow,
    studio_windows: State<'_, SharedStudioWindows>,
    rel_path: String,
) -> Result<(), String> {
    let ws = PathBuf::from(resolve_window_workspace(&window, studio_windows.inner()));
    workspace::delete_workspace_entry(&ws, &rel_path)
}

#[tauri::command]
fn workspace_rename_entry(
    window: WebviewWindow,
    studio_windows: State<'_, SharedStudioWindows>,
    old_rel_path: String,
    new_rel_path: String,
) -> Result<(), String> {
    let ws = PathBuf::from(resolve_window_workspace(&window, studio_windows.inner()));
    workspace::rename_workspace_entry(&ws, &old_rel_path, &new_rel_path)
}

#[tauri::command]
async fn workspace_pick_folder(
    app: AppHandle,
    window: WebviewWindow,
    studio_windows: State<'_, SharedStudioWindows>,
) -> Result<Option<platform::AiConfig>, String> {
    let picked = tokio::task::spawn_blocking(workspace::pick_folder_dialog)
        .await
        .map_err(|err| format!("Failed to run folder picker dialog: {err}"))??;

    let Some(folder) = picked else {
        return Ok(None);
    };

    studio_windows.set_workspace(window.label(), folder.clone());
    let _ = window.set_title(STUDIO_WINDOW_TITLE);

    let mut cfg = platform::read_ai_config();
    cfg.workspace_root = folder;
    let saved = platform::save_ai_config(&app, &cfg)?;
    Ok(Some(saved))
}

#[tauri::command]
fn workspace_git_status(
    window: WebviewWindow,
    studio_windows: State<'_, SharedStudioWindows>,
) -> Result<Vec<GitFileStatus>, String> {
    let ws = PathBuf::from(resolve_window_workspace(&window, studio_windows.inner()));
    workspace::git_status(&ws)
}

#[tauri::command]
fn workspace_git_diff(
    window: WebviewWindow,
    studio_windows: State<'_, SharedStudioWindows>,
    rel_path: Option<String>,
) -> Result<String, String> {
    let ws = PathBuf::from(resolve_window_workspace(&window, studio_windows.inner()));
    workspace::git_diff(&ws, rel_path.as_deref())
}

#[tauri::command]
fn workspace_search(
    window: WebviewWindow,
    studio_windows: State<'_, SharedStudioWindows>,
    query: String,
    max_results: Option<usize>,
) -> Result<Vec<SearchMatch>, String> {
    let ws = PathBuf::from(resolve_window_workspace(&window, studio_windows.inner()));
    workspace::search_workspace(&ws, &query, max_results.unwrap_or(150))
}

#[tauri::command]
fn workspace_git_stage(
    window: WebviewWindow,
    studio_windows: State<'_, SharedStudioWindows>,
    rel_path: Option<String>,
) -> Result<(), String> {
    let ws = PathBuf::from(resolve_window_workspace(&window, studio_windows.inner()));
    workspace::git_stage(&ws, rel_path.as_deref())
}

#[tauri::command]
fn workspace_git_unstage(
    window: WebviewWindow,
    studio_windows: State<'_, SharedStudioWindows>,
    rel_path: Option<String>,
) -> Result<(), String> {
    let ws = PathBuf::from(resolve_window_workspace(&window, studio_windows.inner()));
    workspace::git_unstage(&ws, rel_path.as_deref())
}

#[tauri::command]
fn workspace_git_discard(
    window: WebviewWindow,
    studio_windows: State<'_, SharedStudioWindows>,
    rel_path: String,
) -> Result<(), String> {
    let ws = PathBuf::from(resolve_window_workspace(&window, studio_windows.inner()));
    workspace::git_discard(&ws, &rel_path)
}

#[tauri::command]
fn workspace_git_commit(
    window: WebviewWindow,
    studio_windows: State<'_, SharedStudioWindows>,
    message: String,
) -> Result<String, String> {
    let ws = PathBuf::from(resolve_window_workspace(&window, studio_windows.inner()));
    workspace::git_commit(&ws, &message)
}

#[tauri::command]
fn workspace_git_branches(
    window: WebviewWindow,
    studio_windows: State<'_, SharedStudioWindows>,
) -> Result<GitBranchesInfo, String> {
    let ws = PathBuf::from(resolve_window_workspace(&window, studio_windows.inner()));
    workspace::git_branches(&ws)
}

#[tauri::command]
fn workspace_git_checkout(
    window: WebviewWindow,
    studio_windows: State<'_, SharedStudioWindows>,
    branch: String,
) -> Result<String, String> {
    let ws = PathBuf::from(resolve_window_workspace(&window, studio_windows.inner()));
    workspace::git_checkout(&ws, &branch)
}

#[tauri::command]
async fn workspace_git_generate_commit_message(
    window: WebviewWindow,
    studio_windows: State<'_, SharedStudioWindows>,
    provider: Option<String>,
) -> Result<String, String> {
    let ws = PathBuf::from(resolve_window_workspace(&window, studio_windows.inner()));
    let diff = tokio::task::spawn_blocking(move || workspace::git_diff_for_commit(&ws))
        .await
        .map_err(|err| format!("Failed to read diff: {err}"))??;

    let prompt = format!(
        "Berdasarkan git diff berikut, buatkan SATU baris pesan commit singkat bergaya Conventional Commits (contoh: 'feat: tambah fitur pencarian global' atau 'fix: perbaiki sinkronisasi settings'). Kembalikan HANYA teks pesan commit tanpa tanda kutip, tanpa backtick, dan tanpa penjelasan tambahan:\n\n{diff}"
    );

    let provider_override = provider
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ai::LlmProvider::parse);

    let raw = ai::ask_llm(&prompt, &[], None, None, None, true, provider_override).await?;
    let cleaned = raw
        .lines()
        .next()
        .unwrap_or(&raw)
        .trim()
        .trim_matches('`')
        .trim_matches('"')
        .trim_matches('\'')
        .to_string();
    Ok(cleaned)
}

#[tauri::command]
async fn workspace_git_review_diff(
    window: WebviewWindow,
    studio_windows: State<'_, SharedStudioWindows>,
    provider: Option<String>,
) -> Result<String, String> {
    let ws = PathBuf::from(resolve_window_workspace(&window, studio_windows.inner()));
    let diff = tokio::task::spawn_blocking(move || workspace::git_diff_for_commit(&ws))
        .await
        .map_err(|err| format!("Failed to read diff: {err}"))??;

    let prompt = format!(
        "Lakukan Pre-Push Code Review yang ringkas, tajam, dan terstruktur dalam Bahasa Indonesia terhadap git diff berikut.\nSoroti:\n1. Potensi bug atau edge case\n2. Keamanan (kebocoran API key/rahasia, validasi input, path traversal)\n3. Saran perbaikan singkat yang paling berdampak\nJika perubahan sudah bersih dan aman untuk di-push, nyatakan secara singkat.\n\n```diff\n{diff}\n```"
    );

    let provider_override = provider
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ai::LlmProvider::parse);

    ai::ask_llm(&prompt, &[], None, None, None, true, provider_override).await
}

#[tauri::command]
async fn studio_ai_refactor(
    file_path: String,
    code: String,
    instruction: String,
    provider: Option<String>,
) -> Result<String, String> {
    let inst = instruction.trim();
    if inst.is_empty() {
        return Err("Refactor instruction cannot be empty.".to_string());
    }
    if code.trim().is_empty() {
        return Err("Code to refactor is empty.".to_string());
    }

    let prompt = format!(
        "Kamu adalah asisten refactor kode presisi untuk file '{file_path}'.\nInstruksi user: {inst}\n\nKembalikan HANYA kode hasil perbaikan/refactor secara utuh (tanpa penjelasan sebelum/sesudah). Jika menggunakan code fence, cukup satu blok kode.\n\nKode asli:\n```\n{code}\n```"
    );

    let provider_override = provider
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ai::LlmProvider::parse);

    let raw = ai::ask_llm(&prompt, &[], None, None, None, true, provider_override).await?;
    Ok(workspace::strip_markdown_code_fence(&raw))
}

#[tauri::command]
fn workspace_get_recent(app: AppHandle) -> Vec<String> {
    platform::load_recent_workspaces(&app)
}

#[tauri::command]
fn workspace_switch_to(
    app: AppHandle,
    window: WebviewWindow,
    studio_windows: State<'_, SharedStudioWindows>,
    path: String,
) -> Result<platform::AiConfig, String> {
    let expanded = platform::expand_tilde_path(&path);
    if expanded.is_empty() || !PathBuf::from(&expanded).is_dir() {
        return Err(format!("Workspace folder not found: '{expanded}'"));
    }
    studio_windows.set_workspace(window.label(), expanded.clone());
    let _ = window.set_title(STUDIO_WINDOW_TITLE);

    let mut cfg = platform::read_ai_config();
    cfg.workspace_root = expanded;
    let saved = platform::save_ai_config(&app, &cfg)?;
    Ok(saved)
}

#[tauri::command]
async fn studio_ai_chat(
    window: WebviewWindow,
    studio_windows: State<'_, SharedStudioWindows>,
    shared: State<'_, SharedAppState>,
    memory: State<'_, SharedChatMemory>,
    prompt: String,
    include_workspace_context: bool,
    active_file_path: Option<String>,
    provider: Option<String>,
) -> Result<String, String> {
    let trimmed = prompt.trim();
    if trimmed.is_empty() {
        return Err("Prompt cannot be empty.".to_string());
    }

    let active_app = shared.lock().ok().and_then(|g| g.active_app());
    let history = memory
        .lock()
        .map(|mut g| g.snapshot())
        .unwrap_or_default();

    let ws = PathBuf::from(resolve_window_workspace(&window, studio_windows.inner()));
    let mentioned_ctx = workspace::build_mentioned_context(&ws, trimmed);
    let ws_ctx = match (
        include_workspace_context
            .then(|| workspace::build_workspace_context(&ws, active_file_path.as_deref())),
        mentioned_ctx,
    ) {
        (Some(base), Some(mentions)) => Some(format!("{base}{mentions}")),
        (Some(base), None) => Some(base),
        (None, Some(mentions)) => Some(mentions),
        (None, None) => None,
    };

    let provider_override = provider
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ai::LlmProvider::parse);

    let answer = ai::ask_llm(
        trimmed,
        &history,
        active_app.as_ref(),
        None,
        ws_ctx.as_deref(),
        true,
        provider_override,
    )
    .await?;

    if let Ok(mut guard) = memory.lock() {
        guard.push_exchange(trimmed, &answer);
    }

    Ok(answer)
}

type SharedStreamHub = Arc<std::sync::Mutex<std::collections::HashMap<String, Arc<ai::StreamCancelHandle>>>>;

fn new_shared_stream_hub() -> SharedStreamHub {
    Arc::new(std::sync::Mutex::new(std::collections::HashMap::new()))
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct ChatStreamPayload {
    stream_id: String,
    chunk: String,
    done: bool,
    cancelled: bool,
    error: Option<String>,
}

#[tauri::command]
fn studio_ai_chat_cancel(
    streams: State<'_, SharedStreamHub>,
    stream_id: String,
) -> Result<bool, String> {
    let handle = streams
        .lock()
        .map_err(|_| "Stream hub lock poisoned".to_string())?
        .get(&stream_id)
        .cloned();
    if let Some(h) = handle {
        h.cancel();
        Ok(true)
    } else {
        Ok(false)
    }
}

#[tauri::command]
async fn studio_ai_chat_stream(
    app: AppHandle,
    window: WebviewWindow,
    studio_windows: State<'_, SharedStudioWindows>,
    shared: State<'_, SharedAppState>,
    memory: State<'_, SharedChatMemory>,
    approvals: State<'_, SharedApprovalHub>,
    streams: State<'_, SharedStreamHub>,
    stream_id: String,
    prompt: String,
    include_workspace_context: bool,
    active_file_path: Option<String>,
    provider: Option<String>,
    use_agent: Option<bool>,
) -> Result<String, String> {
    let trimmed = prompt.trim();
    if trimmed.is_empty() {
        return Err("Prompt cannot be empty.".to_string());
    }

    let provider_override = provider
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ai::LlmProvider::parse);
    let active_provider = provider_override.unwrap_or_else(ai::LlmProvider::from_env);
    let provider_label = match active_provider {
        ai::LlmProvider::Antigravity => "Antigravity (agy)",
        ai::LlmProvider::Copilot => "GitHub Copilot",
        ai::LlmProvider::CommandCode => "Command Code",
        ai::LlmProvider::ClaudeCode => "Claude Code",
        ai::LlmProvider::Codex => "OpenAI Codex",
        ai::LlmProvider::GeminiCli => "Gemini CLI",
        ai::LlmProvider::Gemini => "Gemini",
        ai::LlmProvider::OpenAi => "OpenAI",
        ai::LlmProvider::Anthropic => "Anthropic",
        ai::LlmProvider::Ollama => "Ollama",
    };

    let window_label = window.label().to_string();
    let ws_root_str = resolve_window_workspace(&window, studio_windows.inner());

    // ponytail: guard ringan agar prompt coding panjang/multi-baris, web-search (`cari`),
    // path file (`buka src/lib.rs`), kalimat panjang (`tutup modal ...`), dan `Suggest` tetap
    // diteruskan ke LLM di Studio Chat (tidak membajak prompt atau membocorkan snippet ke Google).
    let studio_local_action = if !trimmed.contains('\n') && trimmed.len() <= 80 {
        actions::parse_local_action(trimmed).filter(|act| match act {
            actions::LocalAction::Suggest { .. } => false,
            actions::LocalAction::OpenUrl { url, .. } => {
                !url.starts_with("https://www.google.com/search?q=")
            }
            actions::LocalAction::OpenApp(name) => {
                name.split_whitespace().count() <= 2 && !name.contains('/') && !name.contains('.')
            }
            actions::LocalAction::CloseApp(name) => name.split_whitespace().count() <= 2,
            actions::LocalAction::Media(_) | actions::LocalAction::Browser(_) => true,
        })
    } else {
        None
    };

    if let Some(action) = studio_local_action {
        let shared_clone = shared.inner().clone();
        // ponytail: Studio Chat sengaja hening (_sfx diabaikan); jalankan di spawn_blocking agar osascript tidak memblokir Tokio
        let local_reply = tokio::task::spawn_blocking(move || {
            let (reply, _sfx) = execute_local_action(&shared_clone, action);
            reply
        })
        .await
        .map_err(|err| format!("Failed to run local action: {err}"))?;

        let _ = app.emit_to(
            &window_label,
            EVENT_CHAT_STREAM,
            ChatStreamPayload {
                stream_id: stream_id.clone(),
                chunk: local_reply.clone(),
                done: true,
                cancelled: false,
                error: None,
            },
        );
        let _ = platform::append_studio_chat_exchange(&app, &ws_root_str, trimmed, &local_reply);
        return Ok(local_reply);
    }

    let ws = PathBuf::from(&ws_root_str);
    let active_app = shared.lock().ok().and_then(|g| g.active_app());

    // Reflect AI work on the desktop pet/avatar for every provider (not just Antigravity hooks).
    let _pet_guard = begin_studio_chat_pet_activity(
        &app,
        shared.inner(),
        format!("{provider_label} is processing in Studio..."),
    );

    // Build compacted history from persisted per-workspace Studio chat
    let persisted = platform::load_studio_chat_history(&app, &ws_root_str);
    let raw_turns: Vec<memory::ChatTurn> = persisted
        .into_iter()
        .map(|m| memory::ChatTurn {
            role: if m.role == "user" {
                memory::ChatRole::User
            } else {
                memory::ChatRole::Model
            },
            text: m.text,
        })
        .collect();
    let history = memory::build_compacted_history(&raw_turns, 10, 1_800, 8_000);

    let mentioned_ctx = workspace::build_mentioned_context(&ws, trimmed);

    let answer = if use_agent.unwrap_or(false) {
        let agent_prompt = match mentioned_ctx {
            Some(ref ctx) => format!("{trimmed}\n\n=== KONTEKS TAG @FILE/FOLDER ==={ctx}"),
            None => trimmed.to_string(),
        };
        let res = agent::run_agent_turn_with_provider(
            &app,
            approvals.inner(),
            &ws,
            &agent_prompt,
            &history,
            active_app.as_ref(),
            None,
            provider_override,
            None,
            Some(&stream_id),
        )
        .await?;
        let final_chunk = if res.streamed {
            String::new()
        } else {
            res.answer.clone()
        };
        let _ = app.emit_to(
            &window_label,
            EVENT_CHAT_STREAM,
            ChatStreamPayload {
                stream_id: stream_id.clone(),
                chunk: final_chunk,
                done: true,
                cancelled: false,
                error: None,
            },
        );
        res.answer
    } else {
        let ws_ctx = match (
            include_workspace_context
                .then(|| workspace::build_workspace_context(&ws, active_file_path.as_deref())),
            mentioned_ctx,
        ) {
            (Some(base), Some(mentions)) => Some(format!("{base}{mentions}")),
            (Some(base), None) => Some(base),
            (None, Some(mentions)) => Some(mentions),
            (None, None) => None,
        };

        let cancel_handle = Arc::new(ai::StreamCancelHandle::default());
        if let Ok(mut guard) = streams.lock() {
            guard.insert(stream_id.clone(), cancel_handle.clone());
        }

        let emit_app = app.clone();
        let emit_id = stream_id.clone();
        let emit_target = window_label.clone();
        let res = ai::ask_llm_stream_cancellable(
            trimmed,
            &history,
            active_app.as_ref(),
            None,
            ws_ctx.as_deref(),
            true,
            provider_override,
            None,
            Some(cancel_handle.clone()),
            |delta| {
                let _ = emit_app.emit_to(
                    &emit_target,
                    EVENT_CHAT_STREAM,
                    ChatStreamPayload {
                        stream_id: emit_id.clone(),
                        chunk: delta.to_string(),
                        done: false,
                        cancelled: false,
                        error: None,
                    },
                );
            },
        )
        .await;

        if let Ok(mut guard) = streams.lock() {
            guard.remove(&stream_id);
        }

        if cancel_handle.is_cancelled() {
            let partial = res.unwrap_or_default();
            let _ = app.emit_to(
                &window_label,
                EVENT_CHAT_STREAM,
                ChatStreamPayload {
                    stream_id: stream_id.clone(),
                    chunk: String::new(),
                    done: true,
                    cancelled: true,
                    error: None,
                },
            );
            if !partial.trim().is_empty() {
                if let Ok(mut guard) = memory.lock() {
                    guard.push_exchange(trimmed, &partial);
                }
                let _ = platform::append_studio_chat_exchange(&app, &ws_root_str, trimmed, &partial);
            }
            return Ok(partial);
        }

        match res {
            Ok(full) => {
                let _ = app.emit_to(
                    &window_label,
                    EVENT_CHAT_STREAM,
                    ChatStreamPayload {
                        stream_id: stream_id.clone(),
                        chunk: String::new(),
                        done: true,
                        cancelled: false,
                        error: None,
                    },
                );
                full
            }
            Err(err) => {
                let _ = app.emit_to(
                    &window_label,
                    EVENT_CHAT_STREAM,
                    ChatStreamPayload {
                        stream_id: stream_id.clone(),
                        chunk: String::new(),
                        done: true,
                        cancelled: false,
                        error: Some(err.clone()),
                    },
                );
                return Err(err);
            }
        }
    };

    if let Ok(mut guard) = memory.lock() {
        guard.push_exchange(trimmed, &answer);
    }
    let _ = platform::append_studio_chat_exchange(&app, &ws_root_str, trimmed, &answer);

    Ok(answer)
}

#[tauri::command]
fn studio_chat_history(
    app: AppHandle,
    window: WebviewWindow,
    studio_windows: State<'_, SharedStudioWindows>,
) -> Vec<StudioChatMessage> {
    let ws_root = resolve_window_workspace(&window, studio_windows.inner());
    platform::load_studio_chat_history(&app, &ws_root)
}

#[tauri::command]
fn studio_chat_clear(
    app: AppHandle,
    window: WebviewWindow,
    studio_windows: State<'_, SharedStudioWindows>,
    memory: State<'_, SharedChatMemory>,
) -> Result<(), String> {
    if let Ok(mut guard) = memory.lock() {
        guard.clear();
    }
    let ws_root = resolve_window_workspace(&window, studio_windows.inner());
    platform::clear_studio_chat_history(&app, &ws_root)
}

#[tauri::command]
fn agent_get_logs(logs: State<'_, SharedAgentLogStore>) -> Vec<AgentLogEntry> {
    logs.list()
}

#[tauri::command]
fn agent_clear_logs(logs: State<'_, SharedAgentLogStore>) {
    logs.clear();
}

#[tauri::command]
fn clipboard_list(store: State<'_, SharedClipboardStore>) -> Vec<ClipboardEntry> {
    store.list()
}

#[tauri::command]
fn clipboard_clear(store: State<'_, SharedClipboardStore>) {
    store.clear();
}

#[tauri::command]
fn clipboard_delete(store: State<'_, SharedClipboardStore>, id: u64) -> Vec<ClipboardEntry> {
    store.delete(id);
    store.list()
}

#[tauri::command]
fn clipboard_copy(text: String) -> Result<(), String> {
    clipboard::write_system_clipboard(&text)
}

#[tauri::command]
fn macros_list(app: AppHandle) -> Vec<CustomMacro> {
    macros::load_macros(&app)
}

#[tauri::command]
fn macros_save(app: AppHandle, item: CustomMacro) -> Result<Vec<CustomMacro>, String> {
    let mut items = macros::load_macros(&app);
    macros::upsert_macro(&mut items, item)?;
    macros::save_all_macros(&app, &items)?;
    Ok(items)
}

#[tauri::command]
fn macros_delete(app: AppHandle, id: String) -> Result<Vec<CustomMacro>, String> {
    let mut items = macros::load_macros(&app);
    macros::delete_macro_by_id(&mut items, &id);
    macros::save_all_macros(&app, &items)?;
    Ok(items)
}

#[tauri::command]
async fn macros_run(
    app: AppHandle,
    window: WebviewWindow,
    studio_windows: State<'_, SharedStudioWindows>,
    shared: State<'_, SharedAppState>,
    term: State<'_, SharedTerminalManager>,
    id: String,
) -> Result<MacroRunResult, String> {
    let items = macros::load_macros(&app);
    let item = items
        .into_iter()
        .find(|m| m.id == id)
        .ok_or_else(|| format!("Macro '{id}' not found."))?;

    let proactive_enabled = shared
        .lock()
        .map(|g| g.settings().proactive_reactions)
        .unwrap_or(true);

    let cwd = resolve_window_workspace(&window, studio_windows.inner());
    if item.run_in_terminal {
        term.run_command(app.clone(), window.label(), None, &cwd, &item.command)?;
        if proactive_enabled {
            trigger_proactive_reaction(
                &app,
                shared.inner(),
                format!("Meow! Running macro '{}' in Terminal...", item.name),
                CatSfx::Mew,
                false,
            );
        }
        return Ok(MacroRunResult {
            id: item.id,
            name: item.name,
            exit_code: 0,
            output: format!("Command '{}' sent to Darkdev Terminal.", item.command),
            sent_to_terminal: true,
        });
    }

    let ws = PathBuf::from(cwd);
    let res = tokio::task::spawn_blocking(move || macros::execute_macro_capture(&ws, &item))
        .await
        .map_err(|err| format!("Failed to run macro: {err}"))??;

    if proactive_enabled {
        if res.exit_code == 0 {
            trigger_proactive_reaction(
                &app,
                shared.inner(),
                format!("Meow! Macro '{}' completed successfully!", res.name),
                CatSfx::Mew,
                true,
            );
        } else {
            trigger_proactive_reaction(
                &app,
                shared.inner(),
                format!(
                    "Meow! Macro '{}' failed (exit {}). Check its output!",
                    res.name, res.exit_code
                ),
                CatSfx::Purr,
                false,
            );
        }
    }

    Ok(res)
}

#[tauri::command]
async fn agy_list_models() -> Result<Vec<ai::AgyModelInfo>, String> {
    ai::list_agy_models().await
}

#[tauri::command]
async fn copilot_auth_status() -> Result<ai::CopilotAuthStatus, String> {
    Ok(ai::check_copilot_auth_status().await)
}

#[tauri::command]
fn copilot_start_login() -> Result<String, String> {
    ai::start_copilot_login()
}

#[tauri::command]
async fn cli_auth_status(provider: String) -> Result<ai::GenericCliAuthStatus, String> {
    let parsed = ai::LlmProvider::parse_strict(&provider)
        .ok_or_else(|| format!("Unknown CLI provider '{provider}'."))?;
    Ok(ai::check_generic_cli_auth_status(parsed).await)
}

#[tauri::command]
async fn commandcode_auth_status() -> Result<ai::CommandCodeAuthStatus, String> {
    Ok(ai::check_commandcode_auth_status().await)
}

#[tauri::command]
fn commandcode_start_login() -> Result<String, String> {
    ai::start_commandcode_login()
}

#[tauri::command]
async fn commandcode_list_models() -> Result<Vec<ai::CommandCodeModelInfo>, String> {
    ai::list_commandcode_models().await
}

#[tauri::command]
fn set_auto_check_updates(
    app: AppHandle,
    shared: State<'_, SharedAppState>,
    enabled: bool,
) -> Result<PetSettings, String> {
    let (changed, settings) = {
        let mut guard = shared
            .lock()
            .map_err(|_| "State lock poisoned".to_string())?;
        let changed = guard.set_auto_check_updates(enabled);
        (changed, guard.settings())
    };
    if changed {
        platform::save_persisted_settings(&app, &settings)?;
        app.emit(EVENT_SETTINGS_CHANGED, settings.clone())
            .map_err(|err| format!("Failed to emit settings event: {err}"))?;
    }
    Ok(settings)
}

#[tauri::command]
fn open_updater_modal(
    app: AppHandle,
    shared: State<'_, SharedAppState>,
    manager: State<'_, SharedUpdaterManager>,
) -> Result<(), String> {
    let was_open = app
        .webview_windows()
        .keys()
        .any(|label| label.starts_with("studio"));
    open_studio_window_internal(&app)?;
    let app_clone = app.clone();
    let state_clone = shared.inner().clone();
    let mgr_clone = manager.inner().clone();
    tauri::async_runtime::spawn(async move {
        if !was_open {
            tokio::time::sleep(Duration::from_millis(550)).await;
        }
        let _ = app_clone.emit(state::EVENT_OPEN_UPDATER, ());
        let _ = updater::check_for_updates(&app_clone, &state_clone, &mgr_clone, true).await;
    });
    Ok(())
}

#[tauri::command]
fn updater_get_status(
    manager: State<'_, SharedUpdaterManager>,
) -> Result<UpdaterStatusSnapshot, String> {
    Ok(manager.snapshot())
}

#[tauri::command]
async fn updater_check(
    app: AppHandle,
    shared: State<'_, SharedAppState>,
    manager: State<'_, SharedUpdaterManager>,
    manual: bool,
) -> Result<UpdaterStatusSnapshot, String> {
    updater::check_for_updates(&app, shared.inner(), manager.inner(), manual).await
}

#[tauri::command]
async fn updater_download_and_install(
    app: AppHandle,
    shared: State<'_, SharedAppState>,
    approval_hub: State<'_, SharedApprovalHub>,
    terminal: State<'_, SharedTerminalManager>,
    manager: State<'_, SharedUpdaterManager>,
    force: Option<bool>,
) -> Result<(), String> {
    updater::download_and_install(
        &app,
        shared.inner(),
        approval_hub.inner(),
        terminal.inner(),
        manager.inner(),
        force.unwrap_or(false),
    )
    .await
}

#[tauri::command]
fn updater_open_releases() -> Result<(), String> {
    actions::open_url("https://github.com/GilangMF11/darkdev-assistant/releases/latest")
}

#[tauri::command]
fn squad_list_sessions(
    window: WebviewWindow,
    studio_windows: State<'_, SharedStudioWindows>,
) -> Result<Vec<squad::SquadBoard>, String> {
    let ws = PathBuf::from(resolve_window_workspace(&window, studio_windows.inner()));
    squad::list_sessions(&ws)
}

#[tauri::command]
fn squad_list_skills(
    window: WebviewWindow,
    studio_windows: State<'_, SharedStudioWindows>,
) -> Result<Vec<squad::SquadSkillInfo>, String> {
    let ws = PathBuf::from(resolve_window_workspace(&window, studio_windows.inner()));
    Ok(squad::discover_skills(&ws))
}

#[tauri::command]
fn squad_create_session(
    window: WebviewWindow,
    studio_windows: State<'_, SharedStudioWindows>,
    title: String,
    brief: String,
    preset: Option<squad::SquadPreset>,
    role_ai: Option<std::collections::HashMap<String, squad::RoleAiProfile>>,
    role_models: Option<std::collections::HashMap<String, String>>,
    role_skills: Option<std::collections::HashMap<String, Vec<String>>>,
    handoff_mode: Option<squad::HandoffMode>,
    max_revision_loops: Option<u8>,
    design_ref: Option<String>,
    ui_ux_engine: Option<squad::UiUxEngine>,
    figcraft_bin_path: Option<String>,
) -> Result<squad::SquadBoard, String> {
    let ws = PathBuf::from(resolve_window_workspace(&window, studio_windows.inner()));
    let effective_role_ai = role_ai.or_else(|| {
        role_models.map(|legacy| {
            legacy
                .into_iter()
                .map(|(k, v)| {
                    (
                        k,
                        squad::RoleAiProfile {
                            provider: Some(v),
                            model: None,
                        },
                    )
                })
                .collect()
        })
    });
    let board = squad::create_session(
        &ws,
        &title,
        &brief,
        preset.unwrap_or_default(),
        effective_role_ai,
        role_skills,
        handoff_mode,
        max_revision_loops,
        design_ref,
    )?;
    if ui_ux_engine.is_some() || figcraft_bin_path.is_some() {
        squad::update_figcraft_settings(
            None,
            None,
            &ws,
            &board.slug,
            ui_ux_engine,
            figcraft_bin_path,
            None,
            None,
        )
    } else {
        Ok(board)
    }
}

#[tauri::command]
fn squad_update_session_settings(
    app: AppHandle,
    window: WebviewWindow,
    studio_windows: State<'_, SharedStudioWindows>,
    slug: String,
    handoff_mode: Option<squad::HandoffMode>,
    max_revision_loops: Option<u8>,
    reset_loop_count: Option<bool>,
    role_ai: Option<std::collections::HashMap<String, squad::RoleAiProfile>>,
    ui_ux_engine: Option<squad::UiUxEngine>,
    figcraft_bin_path: Option<String>,
    design_ref: Option<String>,
    figcraft_live_url: Option<String>,
) -> Result<squad::SquadBoard, String> {
    let ws = PathBuf::from(resolve_window_workspace(&window, studio_windows.inner()));
    let board = squad::update_session_settings(
        Some(&app),
        Some(window.label()),
        &ws,
        &slug,
        handoff_mode,
        max_revision_loops,
        reset_loop_count,
        role_ai,
    )?;
    if ui_ux_engine.is_some()
        || figcraft_bin_path.is_some()
        || design_ref.is_some()
        || figcraft_live_url.is_some()
    {
        squad::update_figcraft_settings(
            Some(&app),
            Some(window.label()),
            &ws,
            &slug,
            ui_ux_engine,
            figcraft_bin_path,
            design_ref,
            figcraft_live_url,
        )
    } else {
        Ok(board)
    }
}

#[tauri::command]
async fn squad_check_figcraft(
    custom_bin_path: Option<String>,
) -> figcraft::FigcraftStatus {
    figcraft::detect_figcraft(custom_bin_path.as_deref()).await
}

#[tauri::command]
fn squad_open_figcraft_file(
    window: WebviewWindow,
    studio_windows: State<'_, SharedStudioWindows>,
    slug: String,
) -> Result<(), String> {
    let ws = PathBuf::from(resolve_window_workspace(&window, studio_windows.inner()));
    squad::open_session_figcraft_file(&ws, &slug)
}

#[tauri::command]
async fn squad_figcraft_reexport(
    app: AppHandle,
    window: WebviewWindow,
    studio_windows: State<'_, SharedStudioWindows>,
    slug: String,
) -> Result<figcraft::FigcraftLiveEventPayload, String> {
    let ws = PathBuf::from(resolve_window_workspace(&window, studio_windows.inner()));
    let (session_dir, custom_bin) = squad::session_dir_and_figcraft_bin(&ws, &slug)?;
    let status = figcraft::detect_figcraft(custom_bin.as_deref()).await;
    if !status.available {
        let payload = figcraft::FigcraftLiveEventPayload {
            slug: slug.clone(),
            status: "offline".to_string(),
            artifacts: None,
            preview_file: None,
            preview_content: None,
            error: Some(status.detail),
            updated_at_ms: figcraft::now_ms(),
        };
        let _ = app.emit_to(
            window.label(),
            crate::state::EVENT_SQUAD_FIGCRAFT_UPDATED,
            payload.clone(),
        );
        return Ok(payload);
    }

    let _ = app.emit_to(
        window.label(),
        crate::state::EVENT_SQUAD_FIGCRAFT_UPDATED,
        figcraft::FigcraftLiveEventPayload {
            slug: slug.clone(),
            status: "exporting".to_string(),
            artifacts: None,
            preview_file: None,
            preview_content: None,
            error: None,
            updated_at_ms: figcraft::now_ms(),
        },
    );

    let bin = status
        .binary_path
        .unwrap_or_else(|| "figcraft-cli".to_string());
    let payload = match figcraft::export_existing_figcraft(&bin, &session_dir).await {
        Ok(_) => {
            let (meta, preview) = figcraft::load_figcraft_artifacts(&session_dir);
            let (preview_file, preview_content) = match preview {
                Some((f, c)) => (Some(f), Some(c)),
                None => (meta.preview_file.clone(), None),
            };
            figcraft::FigcraftLiveEventPayload {
                slug,
                status: "ready".to_string(),
                artifacts: Some(meta),
                preview_file,
                preview_content,
                error: None,
                updated_at_ms: figcraft::now_ms(),
            }
        }
        Err(err) => figcraft::FigcraftLiveEventPayload {
            slug,
            status: "error".to_string(),
            artifacts: None,
            preview_file: None,
            preview_content: None,
            error: Some(err),
            updated_at_ms: figcraft::now_ms(),
        },
    };
    let _ = app.emit_to(
        window.label(),
        crate::state::EVENT_SQUAD_FIGCRAFT_UPDATED,
        payload.clone(),
    );
    Ok(payload)
}

#[tauri::command]
async fn squad_figcraft_watch_start(
    app: AppHandle,
    window: WebviewWindow,
    studio_windows: State<'_, SharedStudioWindows>,
    figcraft_watcher: State<'_, SharedFigcraftWatchManager>,
    slug: String,
) -> Result<figcraft::FigcraftLiveEventPayload, String> {
    let ws = PathBuf::from(resolve_window_workspace(&window, studio_windows.inner()));
    let (session_dir, custom_bin) = squad::session_dir_and_figcraft_bin(&ws, &slug)?;
    let status = figcraft::detect_figcraft(custom_bin.as_deref()).await;
    if !status.available {
        figcraft_watcher.stop(window.label());
        return Ok(figcraft::FigcraftLiveEventPayload {
            slug,
            status: "offline".to_string(),
            artifacts: None,
            preview_file: None,
            preview_content: None,
            error: Some(status.detail),
            updated_at_ms: figcraft::now_ms(),
        });
    }
    let bin = status
        .binary_path
        .unwrap_or_else(|| "figcraft-cli".to_string());
    figcraft_watcher.start(
        app,
        window.label().to_string(),
        slug.clone(),
        session_dir.clone(),
        bin,
    );
    let (meta, _) = figcraft::load_figcraft_artifacts(&session_dir);
    Ok(figcraft::FigcraftLiveEventPayload {
        slug,
        status: "ready".to_string(),
        artifacts: Some(meta),
        preview_file: None,
        preview_content: None,
        error: None,
        updated_at_ms: figcraft::now_ms(),
    })
}

#[tauri::command]
fn squad_figcraft_watch_stop(
    window: WebviewWindow,
    figcraft_watcher: State<'_, SharedFigcraftWatchManager>,
) -> Result<(), String> {
    figcraft_watcher.stop(window.label());
    Ok(())
}

#[tauri::command]
fn squad_get_session(
    window: WebviewWindow,
    studio_windows: State<'_, SharedStudioWindows>,
    slug: String,
) -> Result<squad::SquadSessionDetail, String> {
    let ws = PathBuf::from(resolve_window_workspace(&window, studio_windows.inner()));
    squad::get_session_detail(&ws, &slug)
}

#[tauri::command]
async fn squad_run_stage(
    app: AppHandle,
    window: WebviewWindow,
    studio_windows: State<'_, SharedStudioWindows>,
    approval_hub: State<'_, SharedApprovalHub>,
    shared: State<'_, SharedAppState>,
    slug: String,
    role: squad::SquadRole,
    instruction: Option<String>,
) -> Result<squad::SquadStageResult, String> {
    let ws = PathBuf::from(resolve_window_workspace(&window, studio_windows.inner()));
    let working = shared
        .lock()
        .map(|mut guard| guard.set_state(PetState::Working))
        .unwrap_or(false);
    if working {
        let _ = emit_state(&app, PetState::Working, Some("squad-stage".to_string()));
    }
    let result = squad::run_stage(
        &app,
        window.label(),
        approval_hub.inner(),
        &ws,
        &slug,
        role,
        instruction.as_deref(),
    )
    .await;
    let idle = shared
        .lock()
        .map(|mut guard| guard.set_state(PetState::Idle))
        .unwrap_or(false);
    if idle {
        let _ = emit_state(&app, PetState::Idle, Some("squad-stage".to_string()));
    }
    result
}

#[tauri::command]
fn squad_approve_stage(
    app: AppHandle,
    window: WebviewWindow,
    studio_windows: State<'_, SharedStudioWindows>,
    slug: String,
    role: squad::SquadRole,
) -> Result<squad::SquadBoard, String> {
    let ws = PathBuf::from(resolve_window_workspace(&window, studio_windows.inner()));
    squad::approve_stage(Some(&app), Some(window.label()), &ws, &slug, role)
}

#[tauri::command]
async fn squad_ask_role(
    app: AppHandle,
    window: WebviewWindow,
    studio_windows: State<'_, SharedStudioWindows>,
    approval_hub: State<'_, SharedApprovalHub>,
    shared: State<'_, SharedAppState>,
    slug: String,
    role: squad::SquadRole,
    question: String,
) -> Result<squad::SquadAskResult, String> {
    let ws = PathBuf::from(resolve_window_workspace(&window, studio_windows.inner()));
    let working = shared
        .lock()
        .map(|mut guard| guard.set_state(PetState::Working))
        .unwrap_or(false);
    if working {
        let _ = emit_state(&app, PetState::Working, Some("squad-ask".to_string()));
    }
    let result = squad::ask_role(
        &app,
        window.label(),
        approval_hub.inner(),
        &ws,
        &slug,
        role,
        &question,
    )
    .await;
    let idle = shared
        .lock()
        .map(|mut guard| guard.set_state(PetState::Idle))
        .unwrap_or(false);
    if idle {
        let _ = emit_state(&app, PetState::Idle, Some("squad-ask".to_string()));
    }
    result
}

#[tauri::command]
fn squad_cancel(app: AppHandle, approvals: State<'_, SharedApprovalHub>) -> Result<(), String> {
    squad::request_cancel();
    approvals.cancel_all();
    squad::emit_avatar_status(&app, None, None);
    let _ = app.emit(
        state::EVENT_AGENT_APPROVAL_RESOLVED,
        agent::ApprovalResolvedPayload {
            id: "*".to_string(),
        },
    );
    Ok(())
}

#[tauri::command]
fn kanban_load(
    window: WebviewWindow,
    studio_windows: tauri::State<'_, SharedStudioWindows>,
) -> Result<kanban::KanbanBoard, String> {
    let root = resolve_window_workspace(&window, &studio_windows);
    kanban::load_board(Path::new(&root))
}

#[tauri::command]
fn kanban_upsert_card(
    window: WebviewWindow,
    studio_windows: tauri::State<'_, SharedStudioWindows>,
    input: kanban::KanbanCardInput,
) -> Result<kanban::KanbanBoard, String> {
    let root = resolve_window_workspace(&window, &studio_windows);
    kanban::upsert_card(Path::new(&root), input)
}

#[tauri::command]
fn kanban_move_card(
    window: WebviewWindow,
    studio_windows: tauri::State<'_, SharedStudioWindows>,
    id: String,
    column: String,
) -> Result<kanban::KanbanBoard, String> {
    let root = resolve_window_workspace(&window, &studio_windows);
    kanban::move_card(Path::new(&root), &id, &column)
}

#[tauri::command]
fn kanban_delete_card(
    window: WebviewWindow,
    studio_windows: tauri::State<'_, SharedStudioWindows>,
    id: String,
) -> Result<kanban::KanbanBoard, String> {
    let root = resolve_window_workspace(&window, &studio_windows);
    kanban::delete_card(Path::new(&root), &id)
}

#[tauri::command]
fn kanban_import_squad_issues(
    window: WebviewWindow,
    studio_windows: tauri::State<'_, SharedStudioWindows>,
) -> Result<kanban::KanbanImportResult, String> {
    let root = resolve_window_workspace(&window, &studio_windows);
    kanban::import_squad_issues(Path::new(&root))
}

#[tauri::command]
fn wiki_list_pages(
    window: WebviewWindow,
    studio_windows: tauri::State<'_, SharedStudioWindows>,
) -> Result<Vec<wiki::WikiPageSummary>, String> {
    let root = resolve_window_workspace(&window, &studio_windows);
    wiki::list_pages(Path::new(&root))
}

#[tauri::command]
fn wiki_read_page(
    window: WebviewWindow,
    studio_windows: tauri::State<'_, SharedStudioWindows>,
    rel_path: String,
) -> Result<wiki::WikiPageContent, String> {
    let root = resolve_window_workspace(&window, &studio_windows);
    wiki::read_page(Path::new(&root), &rel_path)
}

#[tauri::command]
fn wiki_save_page(
    window: WebviewWindow,
    studio_windows: tauri::State<'_, SharedStudioWindows>,
    rel_path: String,
    content: String,
) -> Result<wiki::WikiPageContent, String> {
    let root = resolve_window_workspace(&window, &studio_windows);
    wiki::save_page(Path::new(&root), &rel_path, &content)
}

#[tauri::command]
fn ssh_list_profiles(
    window: WebviewWindow,
    studio_windows: tauri::State<'_, SharedStudioWindows>,
) -> Vec<ssh::SshProfile> {
    let root = resolve_window_workspace(&window, &studio_windows);
    ssh::list_profiles(Path::new(&root))
}

#[tauri::command]
fn ssh_save_profile(
    window: WebviewWindow,
    studio_windows: tauri::State<'_, SharedStudioWindows>,
    input: ssh::SshProfileInput,
) -> Result<Vec<ssh::SshProfile>, String> {
    let root = resolve_window_workspace(&window, &studio_windows);
    ssh::save_profile(Path::new(&root), input)
}

#[tauri::command]
fn ssh_delete_profile(
    window: WebviewWindow,
    studio_windows: tauri::State<'_, SharedStudioWindows>,
    id: String,
) -> Result<Vec<ssh::SshProfile>, String> {
    let root = resolve_window_workspace(&window, &studio_windows);
    ssh::delete_profile(Path::new(&root), &id)
}

#[tauri::command]
fn ssh_build_command(profile: ssh::SshProfile) -> Result<String, String> {
    ssh::build_ssh_command(&profile)
}

#[tauri::command]
fn docker_get_status(
    window: WebviewWindow,
    studio_windows: tauri::State<'_, SharedStudioWindows>,
) -> docker::DockerWorkspaceStatus {
    let root = resolve_window_workspace(&window, &studio_windows);
    docker::get_status(Path::new(&root))
}

#[tauri::command]
fn docker_container_action(id: String, action: String) -> Result<String, String> {
    docker::container_action(&id, &action)
}

#[tauri::command]
fn docker_compose_action(
    window: WebviewWindow,
    studio_windows: tauri::State<'_, SharedStudioWindows>,
    action: String,
) -> Result<String, String> {
    let root = resolve_window_workspace(&window, &studio_windows);
    docker::compose_action(Path::new(&root), &action)
}

#[tauri::command]
fn orchestrator_list_worktrees(
    window: WebviewWindow,
    studio_windows: tauri::State<'_, SharedStudioWindows>,
) -> Result<Vec<orchestrator::WorktreeInfo>, String> {
    let root = resolve_window_workspace(&window, &studio_windows);
    orchestrator::list_worktrees(Path::new(&root))
}

#[tauri::command]
fn orchestrator_create_worktree(
    window: WebviewWindow,
    studio_windows: tauri::State<'_, SharedStudioWindows>,
    task_name: String,
) -> Result<orchestrator::WorktreeInfo, String> {
    let root = resolve_window_workspace(&window, &studio_windows);
    orchestrator::create_worktree(Path::new(&root), &task_name)
}

#[tauri::command]
fn orchestrator_remove_worktree(
    window: WebviewWindow,
    studio_windows: tauri::State<'_, SharedStudioWindows>,
    worktree_path: String,
) -> Result<String, String> {
    let root = resolve_window_workspace(&window, &studio_windows);
    orchestrator::remove_worktree(Path::new(&root), &worktree_path)
}

#[tauri::command]
fn db_list_connections(
    window: WebviewWindow,
    studio_windows: tauri::State<'_, SharedStudioWindows>,
) -> Vec<database::DbConnection> {
    let root = resolve_window_workspace(&window, &studio_windows);
    database::list_connections(Path::new(&root))
}

#[tauri::command]
fn db_save_connection(
    window: WebviewWindow,
    studio_windows: tauri::State<'_, SharedStudioWindows>,
    input: database::DbConnectionInput,
) -> Result<Vec<database::DbConnection>, String> {
    let root = resolve_window_workspace(&window, &studio_windows);
    database::save_connection(Path::new(&root), input)
}

#[tauri::command]
fn db_delete_connection(
    window: WebviewWindow,
    studio_windows: tauri::State<'_, SharedStudioWindows>,
    id: String,
) -> Result<Vec<database::DbConnection>, String> {
    let root = resolve_window_workspace(&window, &studio_windows);
    database::delete_connection(Path::new(&root), &id)
}

#[tauri::command]
fn db_list_tables(
    window: WebviewWindow,
    studio_windows: tauri::State<'_, SharedStudioWindows>,
    connection: database::DbConnection,
) -> Result<Vec<String>, String> {
    let root = resolve_window_workspace(&window, &studio_windows);
    database::list_tables(Path::new(&root), &connection)
}

#[tauri::command]
fn db_run_query(
    window: WebviewWindow,
    studio_windows: tauri::State<'_, SharedStudioWindows>,
    connection: database::DbConnection,
    query: String,
) -> Result<database::DbQueryResult, String> {
    let root = resolve_window_workspace(&window, &studio_windows);
    database::run_query(Path::new(&root), &connection, &query)
}

#[tauri::command]
fn db_list_databases(
    window: WebviewWindow,
    studio_windows: tauri::State<'_, SharedStudioWindows>,
    connection: database::DbConnection,
) -> Result<Vec<String>, String> {
    let root = resolve_window_workspace(&window, &studio_windows);
    database::list_databases(Path::new(&root), &connection)
}

#[tauri::command]
fn db_test_connection(
    window: WebviewWindow,
    studio_windows: tauri::State<'_, SharedStudioWindows>,
    connection: database::DbConnection,
) -> Result<String, String> {
    let root = resolve_window_workspace(&window, &studio_windows);
    database::test_connection(Path::new(&root), &connection)
}

#[tauri::command]
async fn postman_get_workspace_data(
    app: AppHandle,
    window: WebviewWindow,
    studio_windows: State<'_, SharedStudioWindows>,
) -> Result<postman::PostmanWorkspaceData, String> {
    let ws = resolve_window_workspace(&window, studio_windows.inner());
    let linked = platform::load_postman_folder(&app, &ws);
    match linked {
        None => Ok(postman::unlinked_workspace_data(&ws)),
        Some(folder) => tokio::task::spawn_blocking(move || postman::scan_postman_folder(&ws, &folder))
            .await
            .map_err(|err| format!("Failed to scan Postman folder: {err}")),
    }
}

#[tauri::command]
async fn postman_pick_and_link_folder(
    app: AppHandle,
    window: WebviewWindow,
    studio_windows: State<'_, SharedStudioWindows>,
) -> Result<Option<postman::PostmanWorkspaceData>, String> {
    let ws = resolve_window_workspace(&window, studio_windows.inner());
    let picked = tokio::task::spawn_blocking(|| {
        workspace::pick_folder_dialog_with_prompt("Select Project Postman Folder")
    })
    .await
    .map_err(|err| format!("Failed to open Postman folder dialog: {err}"))??;

    let Some(folder) = picked else {
        return Ok(None);
    };
    let validated = postman::validate_postman_folder(&folder)?;
    platform::save_postman_folder(&app, &ws, &validated)?;
    let scanned = tokio::task::spawn_blocking(move || postman::scan_postman_folder(&ws, &validated))
        .await
        .map_err(|err| format!("Failed to scan Postman folder: {err}"))?;
    Ok(Some(scanned))
}

#[tauri::command]
async fn postman_link_folder(
    app: AppHandle,
    window: WebviewWindow,
    studio_windows: State<'_, SharedStudioWindows>,
    folder_path: String,
) -> Result<postman::PostmanWorkspaceData, String> {
    let ws = resolve_window_workspace(&window, studio_windows.inner());
    let validated = postman::validate_postman_folder(&folder_path)?;
    platform::save_postman_folder(&app, &ws, &validated)?;
    tokio::task::spawn_blocking(move || postman::scan_postman_folder(&ws, &validated))
        .await
        .map_err(|err| format!("Failed to scan Postman folder: {err}"))
}

#[tauri::command]
async fn postman_unlink_folder(
    app: AppHandle,
    window: WebviewWindow,
    studio_windows: State<'_, SharedStudioWindows>,
    postman_watcher: State<'_, SharedPostmanWatchManager>,
) -> Result<postman::PostmanWorkspaceData, String> {
    let ws = resolve_window_workspace(&window, studio_windows.inner());
    postman_watcher.stop(window.label());
    platform::remove_postman_folder(&app, &ws)?;
    Ok(postman::unlinked_workspace_data(&ws))
}

#[tauri::command]
fn postman_watch_start(
    app: AppHandle,
    window: WebviewWindow,
    studio_windows: State<'_, SharedStudioWindows>,
    postman_watcher: State<'_, SharedPostmanWatchManager>,
) -> Result<bool, String> {
    let ws = resolve_window_workspace(&window, studio_windows.inner());
    let Some(linked) = platform::load_postman_folder(&app, &ws) else {
        postman_watcher.stop(window.label());
        return Ok(false);
    };
    postman_watcher.start(app, window.label().to_string(), ws, linked);
    Ok(true)
}

#[tauri::command]
fn postman_watch_stop(
    window: WebviewWindow,
    postman_watcher: State<'_, SharedPostmanWatchManager>,
) -> Result<(), String> {
    postman_watcher.stop(window.label());
    Ok(())
}

#[tauri::command]
async fn postman_read_source_file(
    app: AppHandle,
    window: WebviewWindow,
    studio_windows: State<'_, SharedStudioWindows>,
    source_rel_path: String,
) -> Result<String, String> {
    let ws = resolve_window_workspace(&window, studio_windows.inner());
    let linked = platform::load_postman_folder(&app, &ws)
        .ok_or_else(|| "Postman folder is not linked for this project yet.".to_string())?;
    tokio::task::spawn_blocking(move || postman::read_postman_source_file(&linked, &source_rel_path))
        .await
        .map_err(|err| format!("Failed to read Postman file: {err}"))?
}

#[tauri::command]
async fn updater_skip_version(
    app: AppHandle,
    shared: State<'_, SharedAppState>,
    manager: State<'_, SharedUpdaterManager>,
    version: String,
) -> Result<(), String> {
    updater::skip_version(&app, shared.inner(), manager.inner(), version).await
}

#[tauri::command]
fn updater_restart_app(
    app: AppHandle,
    shared: State<'_, SharedAppState>,
    approval_hub: State<'_, SharedApprovalHub>,
    terminal: State<'_, SharedTerminalManager>,
    force: bool,
) -> Result<(), String> {
    updater::restart_app(&app, shared.inner(), approval_hub.inner(), terminal.inner(), force)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    platform::load_dotenv(None);
    let shared_state = new_shared_state();
    let audio_engine = new_shared_audio_engine();
    let clipboard_store = new_shared_clipboard_store();
    let updater_manager = new_shared_updater_manager();
    let setup_state = shared_state.clone();
    let setup_clipboard = clipboard_store.clone();
    let setup_updater = updater_manager.clone();

    let prompt_shortcut_id = GLOBAL_PROMPT_SHORTCUT
        .parse::<Shortcut>()
        .ok()
        .map(|s| s.id());
    let editor_shortcut_id = GLOBAL_EDITOR_SHORTCUT
        .parse::<Shortcut>()
        .ok()
        .map(|s| s.id());

    let result = tauri::Builder::default()
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(move |app, shortcut, event| {
                    if event.state() != ShortcutState::Pressed {
                        return;
                    }
                    let pressed_id = shortcut.id();
                    if Some(pressed_id) == prompt_shortcut_id {
                        if let Some(window) = app.get_webview_window("main") {
                            let _ = window.set_ignore_cursor_events(false);
                            let _ = window.set_focus();
                        }
                        let _ = app.emit(EVENT_TOGGLE_PROMPT, ());
                    } else if Some(pressed_id) == editor_shortcut_id {
                        focus_or_open_studio_editor(app);
                    }
                })
                .build(),
        )
        .manage(shared_state)
        .manage(new_shared_studio_windows())
        .manage(audio_engine)
        .manage(new_shared_chat_memory())
        .manage(new_shared_approval_hub())
        .manage(new_shared_stream_hub())
        .manage(new_shared_agent_log_store())
        .manage(clipboard_store)
        .manage(new_shared_terminal_manager())
        .manage(new_shared_postman_watch_manager())
        .manage(new_shared_figcraft_watch_manager())
        .manage(updater_manager)
        .on_window_event(|window, event| {
            let label = window.label();
            if !label.starts_with("studio") {
                return;
            }
            match event {
                WindowEvent::Focused(true) => {
                    if let Some(sw) = window.app_handle().try_state::<SharedStudioWindows>() {
                        sw.set_last_focused(label);
                    }
                }
                WindowEvent::Destroyed => {
                    if let Some(term) = window.app_handle().try_state::<SharedTerminalManager>() {
                        term.kill_window(label);
                    }
                    if let Some(pw) = window.app_handle().try_state::<SharedPostmanWatchManager>() {
                        pw.stop(label);
                    }
                    if let Some(fw) = window.app_handle().try_state::<SharedFigcraftWatchManager>() {
                        fw.stop(label);
                    }
                    if let Some(sw) = window.app_handle().try_state::<SharedStudioWindows>() {
                        sw.remove(label);
                    }
                }
                _ => {}
            }
        })
        .setup(move |app| {
            let handle = app.handle().clone();
            platform::load_dotenv(Some(&handle));

            if let Some(saved) = platform::load_persisted_settings(&handle) {
                if let Ok(mut guard) = setup_state.lock() {
                    guard.set_autonomous_movement(saved.autonomous_movement);
                    guard.set_silent_mode(saved.silent_mode);
                    guard.set_window_title_context(saved.window_title_context);
                    guard.set_deep_app_context(saved.deep_app_context);
                    guard.set_screen_vision_enabled(saved.screen_vision_enabled);
                    guard.set_agent_mode(saved.agent_mode);
                    guard.set_proactive_reactions(saved.proactive_reactions);
                    guard.set_appearance(&saved.studio_theme, &saved.pet_skin, &saved.pet_accessory);
                    guard.set_pet_scale(saved.pet_scale);
                    guard.set_auto_check_updates(saved.auto_check_updates);
                    guard.set_skipped_version(saved.skipped_version);
                    guard.set_last_update_check_at(saved.last_update_check_at);
                }
            }

            let focus_config = platform::load_focus_config(&handle).unwrap_or_default();
            let focus_manager = Arc::new(focus::FocusManager::new(focus_config));
            app.manage(focus_manager.clone());

            if let Err(err) =
                tray::setup_tray(&handle, setup_state.clone(), focus_manager.clone())
            {
                // Keep the pet running even when the tray backend is unavailable.
                eprintln!(
                    "Warning: failed to create tray icon: {err}. On Linux make sure libayatana-appindicator3 is installed and the AppIndicator extension is enabled (GNOME)."
                );
            }

            focus::start_focus_engine(handle.clone(), setup_state.clone(), focus_manager.clone());

            // Start local HTTP/WebSocket event server for Antigravity hooks & MCP
            let hub = server::start_local_server(handle.clone(), setup_state.clone());
            app.manage(hub);

            // Register global shortcuts (Quick Prompt + Editor)
            for shortcut in [GLOBAL_PROMPT_SHORTCUT, GLOBAL_EDITOR_SHORTCUT] {
                if let Err(err) = app.global_shortcut().register(shortcut) {
                    eprintln!(
                        "Warning: failed to register global shortcut {shortcut}: {err}. It may already be used by another app. On Linux, global shortcuts only work under X11."
                    );
                }
            }

            if let Some(window) = app.get_webview_window("main") {
                let initial_scale = setup_state
                    .lock()
                    .map(|g| g.pet_scale())
                    .unwrap_or(state::DEFAULT_PET_SCALE);
                apply_avatar_window_scale(&window, initial_scale);
                platform::configure_app_and_window(app, &window);
                spawn_click_through_monitor(window.clone(), setup_state.clone());
                spawn_autonomous_movement_loop(handle.clone(), window, setup_state.clone());
            }

            active_window::spawn_active_window_monitor(handle.clone(), setup_state.clone());
            clipboard::spawn_clipboard_monitor(
                handle.clone(),
                setup_state.clone(),
                setup_clipboard.clone(),
            );
            updater::spawn_startup_auto_check(
                handle.clone(),
                setup_state.clone(),
                setup_updater.clone(),
            );
            spawn_auto_sleep_monitor(handle, setup_state.clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_current_state,
            get_active_app,
            get_accessibility_permission,
            open_accessibility_settings,
            get_screen_recording_permission,
            open_screen_recording_settings,
            get_settings,
            get_ai_config,
            save_ai_config,
            set_pet_state,
            set_autonomous_movement,
            set_silent_mode,
            set_pet_scale,
            set_window_title_context,
            set_deep_app_context,
            set_screen_vision_enabled,
            set_agent_mode,
            set_appearance_and_proactive,
            agent_respond_approval,
            agent_cancel,
            focus_get_config,
            focus_get_status,
            focus_save_config,
            focus_snooze,
            focus_skip_today,
            chat_clear_memory,
            chat_memory_status,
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
            open_studio_window,
            workspace_list_projects,
            studio_focus_window,
            workspace_remove_recent,
            terminal_status,
            terminal_start,
            terminal_write,
            terminal_resize,
            terminal_run_command,
            terminal_kill,
            terminal_project_scripts,
            terminal_ai_assist,
            browser_probe_url,
            browser_start_proxy,
            browser_open_window,
            terminal_open_url,
            workspace_get_info,
            workspace_list_tree,
            workspace_list_all_paths,
            workspace_read_file,
            workspace_files_signature,
            workspace_android_emulators,
            workspace_launch_android_emulator,
            workspace_write_file,
            workspace_create_entry,
            workspace_delete_entry,
            workspace_rename_entry,
            workspace_pick_folder,
            workspace_get_recent,
            workspace_switch_to,
            workspace_search,
            workspace_git_status,
            workspace_git_diff,
            workspace_git_stage,
            workspace_git_unstage,
            workspace_git_discard,
            workspace_git_commit,
            workspace_git_branches,
            workspace_git_checkout,
            workspace_git_generate_commit_message,
            workspace_git_review_diff,
            studio_ai_chat,
            studio_ai_chat_stream,
            studio_ai_chat_cancel,
            studio_chat_history,
            studio_chat_clear,
            studio_ai_refactor,
            agent_get_logs,
            agent_clear_logs,
            clipboard_list,
            clipboard_clear,
            clipboard_delete,
            clipboard_copy,
            macros_list,
            macros_save,
            macros_delete,
            macros_run,
            agy_list_models,
            copilot_auth_status,
            copilot_start_login,
            commandcode_auth_status,
            commandcode_start_login,
            commandcode_list_models,
            cli_auth_status,
            set_auto_check_updates,
            open_updater_modal,
            updater_get_status,
            updater_check,
            updater_download_and_install,
            updater_open_releases,
            updater_skip_version,
            updater_restart_app,
            squad_list_sessions,
            squad_list_skills,
            squad_create_session,
            squad_update_session_settings,
            squad_get_session,
            squad_run_stage,
            squad_approve_stage,
            squad_ask_role,
            squad_cancel,
            squad_check_figcraft,
            squad_open_figcraft_file,
            squad_figcraft_reexport,
            squad_figcraft_watch_start,
            squad_figcraft_watch_stop,
            kanban_load,
            kanban_upsert_card,
            kanban_move_card,
            kanban_delete_card,
            kanban_import_squad_issues,
            wiki_list_pages,
            wiki_read_page,
            wiki_save_page,
            ssh_list_profiles,
            ssh_save_profile,
            ssh_delete_profile,
            ssh_build_command,
            docker_get_status,
            docker_container_action,
            docker_compose_action,
            orchestrator_list_worktrees,
            orchestrator_create_worktree,
            orchestrator_remove_worktree,
            db_list_connections,
            db_save_connection,
            db_delete_connection,
            db_list_tables,
            db_list_databases,
            db_run_query,
            db_test_connection,
            postman_get_workspace_data,
            postman_pick_and_link_folder,
            postman_link_folder,
            postman_unlink_folder,
            postman_read_source_file,
            postman_watch_start,
            postman_watch_stop,
        ])
        .run(tauri::generate_context!());

    if let Err(err) = result {
        eprintln!("Error running Darkdev Assistant: {err}");
    }
}
