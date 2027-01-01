use crate::active_window::ActiveApp;
use crate::platform::normalize_workspace_key;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const EVENT_STATE_CHANGED: &str = "darkdev://state-changed";
pub const EVENT_SETTINGS_CHANGED: &str = "darkdev://settings-changed";
pub const EVENT_FACING_CHANGED: &str = "darkdev://facing-changed";
pub const EVENT_CHAT_RESPONSE: &str = "darkdev://chat-response";
pub const EVENT_TOGGLE_PROMPT: &str = "darkdev://toggle-prompt";
pub const EVENT_OPEN_EDITOR: &str = "darkdev://open-editor";
pub const EVENT_OPEN_SETTINGS: &str = "darkdev://open-settings";
pub const EVENT_ACTIVITY_CHANGED: &str = "darkdev://activity-changed";
pub const EVENT_ATTENTION: &str = "darkdev://attention";
pub const EVENT_AGENT_RESULT: &str = "darkdev://agent-result";
pub const EVENT_FOCUS_STATUS: &str = "darkdev://focus-status";
pub const EVENT_ACTIVE_APP_CHANGED: &str = "darkdev://active-app-changed";
pub const EVENT_AGENT_APPROVAL: &str = "darkdev://agent-approval";
pub const EVENT_AGENT_APPROVAL_RESOLVED: &str = "darkdev://agent-approval-resolved";
pub const EVENT_AI_CONFIG_CHANGED: &str = "darkdev://ai-config-changed";
pub const EVENT_CHAT_STREAM: &str = "darkdev://chat-stream";
pub const EVENT_UPDATER_STATUS: &str = "darkdev://updater-status";
pub const EVENT_UPDATER_PROGRESS: &str = "darkdev://updater-progress";
pub const EVENT_OPEN_UPDATER: &str = "darkdev://open-updater";
pub const EVENT_SQUAD_UPDATE: &str = "darkdev://squad-update";
pub const EVENT_SQUAD_STREAM: &str = "darkdev://squad-stream";
pub const EVENT_SQUAD_AVATAR_STATUS: &str = "darkdev://squad-avatar-status";
pub const EVENT_POSTMAN_UPDATED: &str = "darkdev://postman-updated";
pub const EVENT_SQUAD_FIGCRAFT_UPDATED: &str = "darkdev://squad-figcraft-updated";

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

fn default_true() -> bool {
    true
}

fn default_studio_theme() -> String {
    "cyber-cyan".to_string()
}

fn default_pet_skin() -> String {
    "classic".to_string()
}

fn default_pet_accessory() -> String {
    "none".to_string()
}

pub const MIN_PET_SCALE: u16 = 60;
pub const MAX_PET_SCALE: u16 = 150;
pub const DEFAULT_PET_SCALE: u16 = 100;

fn default_pet_scale() -> u16 {
    DEFAULT_PET_SCALE
}

pub fn clamp_pet_scale(scale: u16) -> u16 {
    scale.clamp(MIN_PET_SCALE, MAX_PET_SCALE)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PetSettings {
    #[serde(default)]
    pub autonomous_movement: bool,
    #[serde(default)]
    pub silent_mode: bool,
    #[serde(default)]
    pub window_title_context: bool,
    #[serde(default)]
    pub deep_app_context: bool,
    #[serde(default)]
    pub screen_vision_enabled: bool,
    #[serde(default)]
    pub agent_mode: bool,
    #[serde(default = "default_true")]
    pub proactive_reactions: bool,
    #[serde(default = "default_studio_theme")]
    pub studio_theme: String,
    #[serde(default = "default_pet_skin")]
    pub pet_skin: String,
    #[serde(default = "default_pet_accessory")]
    pub pet_accessory: String,
    #[serde(default = "default_pet_scale")]
    pub pet_scale: u16,
    #[serde(default = "default_true")]
    pub auto_check_updates: bool,
    #[serde(default)]
    pub skipped_version: Option<String>,
    #[serde(default)]
    pub last_update_check_at: Option<String>,
}

#[derive(Debug)]
pub struct AppState {
    current: PetState,
    previous_before_drag: Option<PetState>,
    last_activity: Instant,
    auto_sleep_timeout: Duration,
    autonomous_movement: bool,
    silent_mode: bool,
    window_title_context: bool,
    deep_app_context: bool,
    screen_vision_enabled: bool,
    agent_mode: bool,
    proactive_reactions: bool,
    studio_theme: String,
    pet_skin: String,
    pet_accessory: String,
    pet_scale: u16,
    auto_check_updates: bool,
    skipped_version: Option<String>,
    last_update_check_at: Option<String>,
    scheduled_silent: bool,
    scheduled_allow_finish: bool,
    ui_interactive: bool,
    active_app: Option<ActiveApp>,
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
            window_title_context: false,
            deep_app_context: false,
            screen_vision_enabled: false,
            agent_mode: false,
            proactive_reactions: true,
            studio_theme: default_studio_theme(),
            pet_skin: default_pet_skin(),
            pet_accessory: default_pet_accessory(),
            pet_scale: default_pet_scale(),
            auto_check_updates: true,
            skipped_version: None,
            last_update_check_at: None,
            scheduled_silent: false,
            scheduled_allow_finish: false,
            ui_interactive: false,
            active_app: None,
        }
    }

    pub fn active_app(&self) -> Option<ActiveApp> {
        self.active_app.clone()
    }

    pub fn set_active_app(&mut self, next: Option<ActiveApp>) -> bool {
        if self.active_app == next {
            return false;
        }
        self.active_app = next;
        true
    }

    pub fn current(&self) -> PetState {
        self.current
    }

    pub fn settings(&self) -> PetSettings {
        PetSettings {
            autonomous_movement: self.autonomous_movement,
            silent_mode: self.silent_mode,
            window_title_context: self.window_title_context,
            deep_app_context: self.deep_app_context,
            screen_vision_enabled: self.screen_vision_enabled,
            agent_mode: self.agent_mode,
            proactive_reactions: self.proactive_reactions,
            studio_theme: self.studio_theme.clone(),
            pet_skin: self.pet_skin.clone(),
            pet_accessory: self.pet_accessory.clone(),
            pet_scale: self.pet_scale,
            auto_check_updates: self.auto_check_updates,
            skipped_version: self.skipped_version.clone(),
            last_update_check_at: self.last_update_check_at.clone(),
        }
    }

    pub fn set_auto_check_updates(&mut self, enabled: bool) -> bool {
        if self.auto_check_updates == enabled {
            return false;
        }
        self.auto_check_updates = enabled;
        true
    }

    pub fn set_skipped_version(&mut self, version: Option<String>) -> bool {
        let normalized = version
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());
        if self.skipped_version == normalized {
            return false;
        }
        self.skipped_version = normalized;
        true
    }

    pub fn set_last_update_check_at(&mut self, timestamp: Option<String>) -> bool {
        let normalized = timestamp
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty());
        if self.last_update_check_at == normalized {
            return false;
        }
        self.last_update_check_at = normalized;
        true
    }

    pub fn set_proactive_reactions(&mut self, enabled: bool) -> bool {
        if self.proactive_reactions == enabled {
            return false;
        }
        self.proactive_reactions = enabled;
        true
    }

    pub fn set_appearance(
        &mut self,
        studio_theme: &str,
        pet_skin: &str,
        pet_accessory: &str,
    ) -> bool {
        let theme = match studio_theme.trim() {
            "matrix-emerald" => "matrix-emerald",
            "synthwave-violet" => "synthwave-violet",
            "amber-forge" => "amber-forge",
            _ => "cyber-cyan",
        };
        let skin = match pet_skin.trim() {
            "neon-pink" => "neon-pink",
            "emerald-hacker" => "emerald-hacker",
            "gold-dev" => "gold-dev",
            "orange-tabby" => "orange-tabby",
            "british-shorthair" => "british-shorthair",
            "calico" => "calico",
            "tuxedo" => "tuxedo",
            _ => "classic",
        };
        let acc = match pet_accessory.trim() {
            "glasses" => "glasses",
            "crown" => "crown",
            "headphones" => "headphones",
            "halo" => "halo",
            _ => "none",
        };
        let changed = self.studio_theme != theme
            || self.pet_skin != skin
            || self.pet_accessory != acc;
        self.studio_theme = theme.to_string();
        self.pet_skin = skin.to_string();
        self.pet_accessory = acc.to_string();
        changed
    }

    pub fn pet_scale(&self) -> u16 {
        self.pet_scale
    }

    pub fn set_pet_scale(&mut self, scale: u16) -> bool {
        let clamped = clamp_pet_scale(scale);
        if self.pet_scale == clamped {
            return false;
        }
        self.pet_scale = clamped;
        true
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

    pub fn set_window_title_context(&mut self, enabled: bool) -> bool {
        if self.window_title_context == enabled {
            return false;
        }
        self.window_title_context = enabled;
        if !enabled {
            if let Some(app) = self.active_app.as_mut() {
                app.window_title = None;
            }
        }
        true
    }

    pub fn set_deep_app_context(&mut self, enabled: bool) -> bool {
        if self.deep_app_context == enabled {
            return false;
        }
        self.deep_app_context = enabled;
        if !enabled {
            if let Some(app) = self.active_app.as_mut() {
                app.url = None;
                app.media_track = None;
            }
        }
        true
    }

    pub fn set_screen_vision_enabled(&mut self, enabled: bool) -> bool {
        if self.screen_vision_enabled == enabled {
            return false;
        }
        self.screen_vision_enabled = enabled;
        true
    }

    pub fn set_agent_mode(&mut self, enabled: bool) -> bool {
        if self.agent_mode == enabled {
            return false;
        }
        self.agent_mode = enabled;
        true
    }

    pub fn is_silent(&self) -> bool {
        self.silent_mode
    }

    /// True when any DND source (manual or scheduled) should mute automatic audio.
    pub fn is_audio_suppressed(&self) -> bool {
        self.silent_mode || self.scheduled_silent
    }

    /// Finish notifications stay allowed for manual silent mode, and follow the
    /// scheduled Silent Hours policy when that source is active.
    pub fn allow_finish_notification(&self) -> bool {
        !self.scheduled_silent || self.scheduled_allow_finish
    }

    pub fn is_scheduled_silent(&self) -> bool {
        self.scheduled_silent
    }

    /// Updates the scheduled DND state. Returns true when anything changed.
    pub fn set_scheduled_silent(&mut self, active: bool, allow_finish: bool) -> bool {
        if self.scheduled_silent == active && self.scheduled_allow_finish == allow_finish {
            return false;
        }
        self.scheduled_silent = active;
        self.scheduled_allow_finish = allow_finish;
        true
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

#[derive(Default)]
pub struct StudioWindowsState {
    next_id: AtomicU64,
    /// Maps studio window label ("studio-1", ...) -> normalized workspace root path
    workspaces: Mutex<HashMap<String, String>>,
    /// Last focused studio window label (for Tray / Pet focus behavior)
    last_focused: Mutex<Option<String>>,
}

impl StudioWindowsState {
    pub fn next_label(&self) -> String {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst) + 1;
        format!("studio-{id}")
    }

    pub fn set_workspace(&self, label: &str, root: String) {
        let normalized = normalize_workspace_key(&root);
        if let Ok(mut map) = self.workspaces.lock() {
            map.insert(label.to_string(), normalized);
        }
    }

    pub fn get_workspace(&self, label: &str) -> Option<String> {
        self.workspaces
            .lock()
            .ok()
            .and_then(|map| map.get(label).cloned())
    }

    pub fn remove(&self, label: &str) {
        if let Ok(mut map) = self.workspaces.lock() {
            map.remove(label);
        }
        if let Ok(mut focused) = self.last_focused.lock() {
            if focused.as_deref() == Some(label) {
                *focused = None;
            }
        }
    }

    pub fn set_last_focused(&self, label: &str) {
        if let Ok(mut focused) = self.last_focused.lock() {
            *focused = Some(label.to_string());
        }
    }

    pub fn last_focused(&self) -> Option<String> {
        self.last_focused.lock().ok().and_then(|g| g.clone())
    }

    pub fn find_by_workspace(&self, root: &str) -> Option<String> {
        let target = normalize_workspace_key(root);
        if target.is_empty() {
            return None;
        }
        self.workspaces.lock().ok().and_then(|map| {
            map.iter()
                .find(|(_, v)| {
                    #[cfg(target_os = "windows")]
                    {
                        v.eq_ignore_ascii_case(&target)
                    }
                    #[cfg(not(target_os = "windows"))]
                    {
                        *v == &target
                    }
                })
                .map(|(k, _)| k.clone())
        })
    }

    pub fn snapshot(&self) -> Vec<(String, String)> {
        let mut items: Vec<(String, String)> = self
            .workspaces
            .lock()
            .map(|map| map.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
            .unwrap_or_default();
        items.sort_by(|a, b| a.0.cmp(&b.0));
        items
    }
}

pub type SharedStudioWindows = Arc<StudioWindowsState>;

pub fn new_shared_studio_windows() -> SharedStudioWindows {
    Arc::new(StudioWindowsState::default())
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
    fn audio_gating_combines_manual_and_scheduled_silent() {
        let mut state = AppState::new();
        assert!(!state.is_audio_suppressed());
        assert!(state.allow_finish_notification());

        assert!(state.set_scheduled_silent(true, false));
        assert!(state.is_audio_suppressed());
        assert!(!state.allow_finish_notification());

        assert!(state.set_scheduled_silent(true, true));
        assert!(state.is_audio_suppressed());
        assert!(state.allow_finish_notification());

        assert!(state.set_scheduled_silent(false, false));
        assert!(!state.is_audio_suppressed());

        assert!(state.set_silent_mode(true));
        assert!(state.is_audio_suppressed());
        assert!(state.allow_finish_notification());
    }

    #[test]
    fn pet_settings_deserializes_missing_fields_as_false() {
        let parsed: PetSettings = serde_json::from_str("{}").expect("settings should deserialize");
        assert!(!parsed.autonomous_movement);
        assert!(!parsed.silent_mode);
    }

    #[test]
    fn realistic_cat_skins_are_accepted_in_set_appearance() {
        let mut state = AppState::new();
        for skin in ["orange-tabby", "british-shorthair", "calico", "tuxedo"] {
            assert!(state.set_appearance("cyber-cyan", skin, "none"));
            assert_eq!(state.settings().pet_skin, skin);
        }
    }

    #[test]
    fn pet_scale_clamps_and_defaults_to_100() {
        let mut state = AppState::new();
        assert_eq!(state.pet_scale(), 100);
        assert!(state.set_pet_scale(40));
        assert_eq!(state.pet_scale(), MIN_PET_SCALE);
        assert!(!state.set_pet_scale(MIN_PET_SCALE));
        assert!(state.set_pet_scale(220));
        assert_eq!(state.pet_scale(), MAX_PET_SCALE);
        let parsed: PetSettings = serde_json::from_str("{}").expect("settings should deserialize");
        assert_eq!(parsed.pet_scale, DEFAULT_PET_SCALE);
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

    #[test]
    fn studio_windows_state_tracks_labels_dedup_and_cleanup() {
        let sw = StudioWindowsState::default();
        assert_eq!(sw.next_label(), "studio-1");
        assert_eq!(sw.next_label(), "studio-2");

        sw.set_workspace("studio-1", "/tmp/proj-a/".to_string());
        sw.set_workspace("studio-2", "/tmp/proj-b".to_string());
        assert_eq!(sw.get_workspace("studio-1").as_deref(), Some("/tmp/proj-a"));
        assert_eq!(
            sw.find_by_workspace("/tmp/proj-a/").as_deref(),
            Some("studio-1")
        );
        assert_eq!(
            sw.find_by_workspace("/tmp/proj-b").as_deref(),
            Some("studio-2")
        );
        assert_eq!(sw.find_by_workspace("/tmp/proj-c"), None);

        sw.set_last_focused("studio-2");
        assert_eq!(sw.last_focused().as_deref(), Some("studio-2"));
        assert_eq!(sw.snapshot().len(), 2);

        sw.remove("studio-2");
        assert_eq!(sw.get_workspace("studio-2"), None);
        assert_eq!(sw.last_focused(), None);
        assert_eq!(sw.snapshot().len(), 1);
    }
}
