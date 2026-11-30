use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const EVENT_STATE_CHANGED: &str = "darkdev://state-changed";
pub const EVENT_SETTINGS_CHANGED: &str = "darkdev://settings-changed";
pub const EVENT_FACING_CHANGED: &str = "darkdev://facing-changed";
pub const EVENT_CHAT_RESPONSE: &str = "darkdev://chat-response";
pub const EVENT_TOGGLE_PROMPT: &str = "darkdev://toggle-prompt";
pub const EVENT_OPEN_SETTINGS: &str = "darkdev://open-settings";
pub const EVENT_ACTIVITY_CHANGED: &str = "darkdev://activity-changed";
pub const EVENT_ATTENTION: &str = "darkdev://attention";
pub const EVENT_AGENT_RESULT: &str = "darkdev://agent-result";

/// Default idle timeout before Darkdev falls asleep (15 minutes per PRD).
pub const DEFAULT_AUTO_SLEEP_SECS: u64 = 15 * 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum PetState {
    #[default]
    Idle,
    Working,
    Talking,
    Sleep,
    Dragging,
}

#[derive(Debug, Clone, Serialize)]
pub struct StateChangedPayload {
    pub state: PetState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PetSettings {
    #[serde(default)]
    pub autonomous_movement: bool,
    #[serde(default)]
    pub silent_mode: bool,
}

#[derive(Debug)]
pub struct AppState {
    current: PetState,
    previous_before_drag: Option<PetState>,
    last_activity: Instant,
    auto_sleep_timeout: Duration,
    autonomous_movement: bool,
    silent_mode: bool,
    ui_interactive: bool,
}

impl Default for AppState {
    fn default() -> Self {
        Self::new()
    }
}

impl AppState {
    pub fn new() -> Self {
        Self::with_auto_sleep(Duration::from_secs(DEFAULT_AUTO_SLEEP_SECS))
    }

    pub fn with_auto_sleep(auto_sleep_timeout: Duration) -> Self {
        Self {
            current: PetState::Idle,
            previous_before_drag: None,
            last_activity: Instant::now(),
            auto_sleep_timeout,
            autonomous_movement: false,
            silent_mode: false,
            ui_interactive: false,
        }
    }

    pub fn current(&self) -> PetState {
        self.current
    }

    pub fn settings(&self) -> PetSettings {
        PetSettings {
            autonomous_movement: self.autonomous_movement,
            silent_mode: self.silent_mode,
        }
    }

    pub fn set_autonomous_movement(&mut self, enabled: bool) -> bool {
        if self.autonomous_movement == enabled {
            return false;
        }
        self.autonomous_movement = enabled;
        true
    }

    pub fn set_silent_mode(&mut self, enabled: bool) -> bool {
        if self.silent_mode == enabled {
            return false;
        }
        self.silent_mode = enabled;
        true
    }

    pub fn is_silent(&self) -> bool {
        self.silent_mode
    }

    pub fn is_ui_interactive(&self) -> bool {
        self.ui_interactive
    }

    pub fn set_ui_interactive(&mut self, interactive: bool) {
        self.ui_interactive = interactive;
        if interactive {
            self.last_activity = Instant::now();
        }
    }

    /// Resets the idle timer. If Darkdev is sleeping, wakes it up to Idle.
    pub fn touch_activity(&mut self, now: Instant) -> bool {
        self.last_activity = now;
        if self.current == PetState::Sleep {
            self.current = PetState::Idle;
            return true;
        }
        false
    }

    /// Sets a new state. If currently dragging and another non-dragging state arrives,
    /// remember it so dropping restores the latest requested state.
    pub fn set_state(&mut self, next: PetState) -> bool {
        if next != PetState::Sleep {
            self.last_activity = Instant::now();
        }

        if self.current == PetState::Dragging && next != PetState::Dragging {
            self.previous_before_drag = Some(next);
            return false;
        }

        if self.current == next {
            return false;
        }

        self.current = next;
        true
    }

    pub fn start_drag(&mut self) -> bool {
        self.last_activity = Instant::now();
        if self.current == PetState::Dragging {
            return false;
        }

        // Waking from sleep via drag should restore to Idle on drop.
        let restore_target = if self.current == PetState::Sleep {
            PetState::Idle
        } else {
            self.current
        };
        self.previous_before_drag = Some(restore_target);
        self.current = PetState::Dragging;
        true
    }

    pub fn end_drag(&mut self) -> bool {
        self.last_activity = Instant::now();
        if self.current != PetState::Dragging {
            return false;
        }

        let restored = self.previous_before_drag.take().unwrap_or(PetState::Idle);
        self.current = restored;
        true
    }

    /// Transitions Idle -> Sleep if inactivity exceeds `auto_sleep_timeout`.
    pub fn check_auto_sleep(&mut self, now: Instant) -> bool {
        if self.current != PetState::Idle || self.ui_interactive {
            return false;
        }

        if now.saturating_duration_since(self.last_activity) >= self.auto_sleep_timeout {
            self.current = PetState::Sleep;
            return true;
        }

        false
    }
}

pub type SharedAppState = Arc<Mutex<AppState>>;

pub fn new_shared_state() -> SharedAppState {
    Arc::new(Mutex::new(AppState::new()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_state_is_idle() {
        let state = AppState::new();
        assert_eq!(state.current(), PetState::Idle);
        assert!(!state.settings().autonomous_movement);
        assert!(!state.settings().silent_mode);
    }

    #[test]
    fn dragging_preserves_and_restores_previous_state() {
        let mut state = AppState::new();
        assert!(state.set_state(PetState::Working));
        assert!(state.start_drag());
        assert_eq!(state.current(), PetState::Dragging);

        assert!(state.end_drag());
        assert_eq!(state.current(), PetState::Working);
    }

    #[test]
    fn external_event_during_drag_updates_restore_target() {
        let mut state = AppState::new();
        assert!(state.start_drag());
        assert!(!state.set_state(PetState::Working));
        assert_eq!(state.current(), PetState::Dragging);

        assert!(state.end_drag());
        assert_eq!(state.current(), PetState::Working);
    }

    #[test]
    fn auto_sleep_triggers_after_timeout_and_wakes_on_activity() {
        let mut state = AppState::with_auto_sleep(Duration::from_secs(900));
        let start = state.last_activity;

        assert!(!state.check_auto_sleep(start + Duration::from_secs(899)));
        assert_eq!(state.current(), PetState::Idle);

        assert!(state.check_auto_sleep(start + Duration::from_secs(900)));
        assert_eq!(state.current(), PetState::Sleep);

        // Activity wakes Darkdev back to Idle
        assert!(state.touch_activity(start + Duration::from_secs(905)));
        assert_eq!(state.current(), PetState::Idle);
    }

    #[test]
    fn auto_sleep_does_not_trigger_while_working() {
        let mut state = AppState::with_auto_sleep(Duration::from_secs(60));
        assert!(state.set_state(PetState::Working));
        let start = state.last_activity;

        assert!(!state.check_auto_sleep(start + Duration::from_secs(120)));
        assert_eq!(state.current(), PetState::Working);
    }

    #[test]
    fn silent_mode_toggle_works() {
        let mut state = AppState::new();
        assert!(!state.is_silent());

        assert!(state.set_silent_mode(true));
        assert!(state.settings().silent_mode);
        assert!(state.is_silent());
        assert!(!state.set_silent_mode(true));
        assert!(state.set_silent_mode(false));
        assert!(!state.is_silent());
    }

    #[test]
    fn pet_settings_deserializes_missing_fields_as_false() {
        let parsed: PetSettings = serde_json::from_str("{}").expect("settings should deserialize");
        assert!(!parsed.autonomous_movement);
        assert!(!parsed.silent_mode);
    }

    #[test]
    fn autonomous_movement_toggle_works() {
        let mut state = AppState::new();
        assert!(state.set_autonomous_movement(true));
        assert!(state.settings().autonomous_movement);
        assert!(!state.set_autonomous_movement(true));
        assert!(state.set_autonomous_movement(false));
        assert!(!state.settings().autonomous_movement);
    }
}
