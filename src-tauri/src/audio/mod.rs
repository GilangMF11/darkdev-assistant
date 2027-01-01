pub mod mic;
pub mod voice_fx;

use crate::audio::mic::MicRecorder;
use crate::audio::voice_fx::{
    build_cat_voice_samples, build_finish_notification_samples, build_sfx_samples,
    play_with_lipsync, CatSfx, CatVoiceConfig,
};
use crate::state::{PetState, SharedAppState, StateChangedPayload, EVENT_STATE_CHANGED};
use serde::Serialize;
use std::sync::Arc;
use tauri::{AppHandle, Emitter};

pub const EVENT_AUDIO_AMPLITUDE: &str = "darkdev://audio-amplitude";

#[derive(Debug, Clone, Serialize)]
pub struct AudioAmplitudePayload {
    pub level: f32,
}

pub struct AudioEngine {
    pub mic: MicRecorder,
    pub voice_config: CatVoiceConfig,
}

impl Default for AudioEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioEngine {
    pub fn new() -> Self {
        Self {
            mic: MicRecorder::new(),
            voice_config: CatVoiceConfig::default(),
        }
    }
}

pub type SharedAudioEngine = Arc<AudioEngine>;

pub fn new_shared_audio_engine() -> SharedAudioEngine {
    Arc::new(AudioEngine::new())
}

fn should_play_audio(silent: bool, force: bool) -> bool {
    force || !silent
}

/// Plays a short cat sound effect without TTS or state transitions.
/// Silent mode suppresses playback unless `force` is true.
pub fn play_cat_sfx_async(app: AppHandle, shared_state: SharedAppState, sfx: CatSfx, force: bool) {
    std::thread::spawn(move || {
        let silent = shared_state
            .lock()
            .map(|guard| guard.is_audio_suppressed())
            .unwrap_or(false);
        if !should_play_audio(silent, force) {
            return;
        }

        let (samples, sample_rate) = build_sfx_samples(sfx, "");
        if let Err(err) = play_with_lipsync(&app, samples, sample_rate) {
            eprintln!("Failed to play Darkdev SFX: {err}");
        }
    });
}

/// Plays the completion notification (`finish.wav`) when the active DND policy allows it.
pub fn play_finish_notification_async(app: AppHandle, shared_state: SharedAppState) {
    std::thread::spawn(move || {
        let allowed = shared_state
            .lock()
            .map(|guard| guard.allow_finish_notification())
            .unwrap_or(true);
        if !allowed {
            return;
        }

        let (samples, sample_rate) = build_finish_notification_samples();
        if let Err(err) = play_with_lipsync(&app, samples, sample_rate) {
            eprintln!("Failed to play Darkdev finish notification: {err}");
        }
    });
}

/// Spawns non-blocking Cute Cat TTS playback with live lip-sync amplitude events.
pub fn speak_with_cat_voice_async(
    app: AppHandle,
    shared_state: SharedAppState,
    text: String,
    sfx: CatSfx,
    config: CatVoiceConfig,
    force: bool,
) {
    std::thread::spawn(move || {
        let silent = shared_state
            .lock()
            .map(|guard| guard.is_audio_suppressed())
            .unwrap_or(false);
        if !should_play_audio(silent, force) {
            return;
        }

        // Transition to TALKING
        let changed = shared_state
            .lock()
            .map(|mut g| g.set_state(PetState::Talking))
            .unwrap_or(false);
        if changed {
            let _ = app.emit(
                EVENT_STATE_CHANGED,
                StateChangedPayload {
                    state: PetState::Talking,
                    reason: Some("tts-start".to_string()),
                },
            );
        }

        let (samples, sample_rate) = build_cat_voice_samples(&text, config, sfx);
        if let Err(err) = play_with_lipsync(&app, samples, sample_rate) {
            eprintln!("Failed to play Darkdev cat voice: {err}");
        }

        // Restore to IDLE if still TALKING
        let restored = shared_state
            .lock()
            .map(|mut g| {
                if g.current() == PetState::Talking {
                    g.set_state(PetState::Idle)
                } else {
                    false
                }
            })
            .unwrap_or(false);

        if restored {
            let _ = app.emit(
                EVENT_STATE_CHANGED,
                StateChangedPayload {
                    state: PetState::Idle,
                    reason: Some("tts-finished".to_string()),
                },
            );
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silent_mode_gates_audio_unless_forced() {
        assert!(!should_play_audio(true, false));
        assert!(should_play_audio(true, true));
        assert!(should_play_audio(false, false));
        assert!(should_play_audio(false, true));
    }
}
