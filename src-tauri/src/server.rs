use crate::active_window::ActiveApp;
use crate::audio::speak_with_cat_voice_async;
use crate::audio::voice_fx::{CatSfx, CatVoiceConfig};
use crate::state::{
    PetState, SharedAppState, StateChangedPayload, EVENT_ACTIVITY_CHANGED, EVENT_AGENT_RESULT,
    EVENT_ATTENTION, EVENT_CHAT_RESPONSE, EVENT_STATE_CHANGED,
};
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, Emitter};
use tokio::sync::broadcast;

pub const DEFAULT_SERVER_PORT: u16 = 49152;

#[derive(Debug, Clone, Serialize)]
pub struct ChatResponsePayload {
    pub text: String,
    pub duration_ms: u64,
}

#[derive(Debug, Deserialize)]
pub struct StateEventRequest {
    pub state: PetState,
    pub reason: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct SpeakEventRequest {
    pub text: String,
    #[serde(default)]
    pub voice: bool,
    pub sfx: Option<String>,
    pub duration_ms: Option<u64>,
}

#[derive(Debug, Deserialize)]
pub struct NotifyEventRequest {
    pub message: String,
    pub duration_ms: Option<u64>,
}

#[derive(Debug, Deserialize)]
pub struct ActivityEventRequest {
    pub activity: String,
    pub state: Option<PetState>,
}

#[derive(Debug, Deserialize)]
pub struct AttentionEventRequest {
    pub reason: String,
    pub tool: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct AgentResultRequest {
    pub status: String,
    pub summary: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ActivityChangedPayload {
    pub activity: String,
    pub state: PetState,
}

#[derive(Debug, Clone, Serialize)]
pub struct AttentionPayload {
    pub reason: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AgentResultPayload {
    pub status: &'static str,
    pub summary: String,
    pub duration_ms: u64,
}

#[derive(Debug, Serialize)]
struct HealthResponse {
    status: &'static str,
    state: PetState,
    port: u16,
    silent_mode: bool,
    scheduled_silent: bool,
    audio_suppressed: bool,
    autonomous_movement: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    active_app: Option<ActiveApp>,
}

#[derive(Debug, Serialize)]
struct AckResponse {
    ok: bool,
    state: PetState,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum IncomingWsMessage {
    State {
        state: PetState,
        reason: Option<String>,
    },
    Speak {
        text: String,
        #[serde(default)]
        voice: bool,
        duration_ms: Option<u64>,
    },
    Notify {
        message: String,
        duration_ms: Option<u64>,
    },
    Activity {
        activity: String,
        state: Option<PetState>,
    },
    Attention {
        reason: String,
        tool: Option<String>,
    },
    Result {
        status: String,
        summary: Option<String>,
    },
}

#[derive(Clone)]
pub struct ServerHub {
    app: AppHandle,
    shared_state: SharedAppState,
    tx: broadcast::Sender<String>,
    port: u16,
}

impl ServerHub {
    pub fn broadcast_user_prompt(&self, text: &str) {
        let payload = serde_json::json!({
            "type": "user_prompt",
            "text": text,
        });
        let _ = self.tx.send(payload.to_string());
    }

    pub fn broadcast_state(&self, state: PetState, reason: Option<&str>) {
        let payload = serde_json::json!({
            "type": "state_changed",
            "state": state,
            "reason": reason,
        });
        let _ = self.tx.send(payload.to_string());
    }

    pub fn broadcast_activity(&self, activity: &str, state: PetState) {
        let payload = serde_json::json!({
            "type": "activity_changed",
            "activity": activity,
            "state": state,
        });
        let _ = self.tx.send(payload.to_string());
    }

    pub fn broadcast_attention(&self, reason: &str, tool: Option<&str>) {
        let payload = serde_json::json!({
            "type": "attention",
            "reason": reason,
            "tool": tool,
        });
        let _ = self.tx.send(payload.to_string());
    }

    pub fn broadcast_agent_result(&self, status: &str, summary: &str) {
        let payload = serde_json::json!({
            "type": "agent_result",
            "status": status,
            "summary": summary,
        });
        let _ = self.tx.send(payload.to_string());
    }
}

pub fn compute_bubble_duration_ms(text: &str, requested: Option<u64>) -> u64 {
    if let Some(ms) = requested {
        return ms.clamp(1500, 30_000);
    }
    // Proportional reading time: 5s base + 45ms per char, capped at 10s
    let calculated = 5000_u64.saturating_add((text.chars().count() as u64).saturating_mul(45));
    calculated.clamp(5000, 10_000)
}

pub fn resolve_port() -> u16 {
    std::env::var("DARKDEV_PORT")
        .ok()
        .and_then(|v| v.parse::<u16>().ok())
        .unwrap_or(DEFAULT_SERVER_PORT)
}

pub fn start_local_server(app: AppHandle, shared_state: SharedAppState) -> Arc<ServerHub> {
    let port = resolve_port();
    let (tx, _rx) = broadcast::channel::<String>(64);
    let hub = Arc::new(ServerHub {
        app,
        shared_state,
        tx,
        port,
    });

    let server_hub = hub.clone();
    std::thread::spawn(move || {
        let runtime = match tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
        {
            Ok(rt) => rt,
            Err(err) => {
                eprintln!("Failed to create Tokio runtime for local server: {err}");
                return;
            }
        };

        runtime.block_on(async move {
            let router = Router::new()
                .route("/health", get(handle_health))
                .route("/event/state", post(handle_state_event))
                .route("/event/speak", post(handle_speak_event))
                .route("/event/notify", post(handle_notify_event))
                .route("/event/activity", post(handle_activity_event))
                .route("/event/attention", post(handle_attention_event))
                .route("/event/result", post(handle_agent_result_event))
                .route("/ws", get(handle_ws_upgrade))
                .with_state(server_hub.clone());

            let addr = SocketAddr::from(([127, 0, 0, 1], server_hub.port));
            match tokio::net::TcpListener::bind(addr).await {
                Ok(listener) => {
                    eprintln!("Darkdev local server active at http://{addr}");
                    if let Err(err) = axum::serve(listener, router).await {
                        eprintln!("Darkdev local server stopped with error: {err}");
                    }
                }
                Err(err) => {
                    eprintln!(
                        "Failed to bind Darkdev local server at {addr} (port may be in use): {err}"
                    );
                }
            }
        });
    });

    hub
}

async fn handle_health(State(hub): State<Arc<ServerHub>>) -> impl IntoResponse {
    let (current, silent_mode, scheduled_silent, audio_suppressed, autonomous_movement, active_app) =
        hub.shared_state
            .lock()
            .map(|guard| {
                let settings = guard.settings();
                (
                    guard.current(),
                    settings.silent_mode,
                    guard.is_scheduled_silent(),
                    guard.is_audio_suppressed(),
                    settings.autonomous_movement,
                    guard.active_app(),
                )
            })
            .unwrap_or((PetState::Idle, false, false, false, false, None));

    Json(HealthResponse {
        status: "ok",
        state: current,
        port: hub.port,
        silent_mode,
        scheduled_silent,
        audio_suppressed,
        autonomous_movement,
        active_app,
    })
}

fn apply_state_update(hub: &ServerHub, next: PetState, reason: Option<String>) -> PetState {
    let (changed, current) = match hub.shared_state.lock() {
        Ok(mut guard) => {
            let changed = guard.set_state(next);
            (changed, guard.current())
        }
        Err(_) => (false, PetState::Idle),
    };

    if changed {
        let _ = hub.app.emit(
            EVENT_STATE_CHANGED,
            StateChangedPayload {
                state: current,
                reason: reason.clone(),
            },
        );
        hub.broadcast_state(current, reason.as_deref());
    }
    current
}

fn emit_chat_bubble(hub: &ServerHub, text: String, duration_ms: u64) {
    let _ = hub.app.emit(
        EVENT_CHAT_RESPONSE,
        ChatResponsePayload { text, duration_ms },
    );
}

fn current_state(hub: &ServerHub) -> PetState {
    hub.shared_state
        .lock()
        .map(|guard| guard.current())
        .unwrap_or(PetState::Idle)
}

/// Trims and shortens free-form agent text so speech bubbles and logs stay readable.
pub fn truncate_chars(value: &str, max: usize) -> String {
    let mut out: String = value.chars().take(max).collect();
    if value.chars().count() > max {
        out.push('…');
    }
    out
}

fn publish_activity(hub: &ServerHub, raw_activity: &str, next: Option<PetState>) -> Option<String> {
    let activity = truncate_chars(raw_activity.trim(), 120);
    if activity.is_empty() {
        return None;
    }

    apply_state_update(
        hub,
        next.unwrap_or(PetState::Working),
        Some("activity".to_string()),
    );
    let state = current_state(hub);
    let _ = hub.app.emit(
        EVENT_ACTIVITY_CHANGED,
        ActivityChangedPayload {
            activity: activity.clone(),
            state,
        },
    );
    hub.broadcast_activity(&activity, state);
    Some(activity)
}

fn publish_attention(
    hub: &ServerHub,
    raw_reason: &str,
    raw_tool: Option<String>,
) -> Option<String> {
    let reason = truncate_chars(raw_reason.trim(), 140);
    if reason.is_empty() {
        return None;
    }

    let tool = raw_tool
        .map(|value| truncate_chars(value.trim(), 60))
        .filter(|value| !value.is_empty());

    let _ = hub.app.emit(
        EVENT_ATTENTION,
        AttentionPayload {
            reason: reason.clone(),
            tool: tool.clone(),
        },
    );
    hub.broadcast_attention(&reason, tool.as_deref());
    crate::audio::play_cat_sfx_async(
        hub.app.clone(),
        hub.shared_state.clone(),
        CatSfx::Mew,
        false,
    );
    Some(reason)
}

fn normalize_agent_result(status: &str, raw_summary: Option<String>) -> (bool, String) {
    let normalized = status.trim().to_ascii_lowercase();
    let mut is_error = matches!(normalized.as_str(), "error" | "failed" | "failure");

    let cleaned = raw_summary
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty());

    // Translate raw Antigravity termination enums (e.g. NOT_TO_CALL / NO_TOOL_CALL / END_TURN)
    // into clear, user-friendly completion messages.
    if let Some(ref text) = cleaned {
        let lc = text.to_ascii_lowercase();
        if lc.contains("not_to_call")
            || lc.contains("no_tool_call")
            || lc.contains("end_turn")
            || lc == "model_stop"
            || lc == "sesi berhenti: model_stop" || lc == "session stopped: model_stop"
        {
            return (
                false,
                "Meow! Task complete, all steps succeeded.".to_string(),
            );
        }
        if lc.contains("user_cancelled") || lc.contains("cancelled") {
            is_error = false;
            return (is_error, "Task stopped at your request.".to_string());
        }
        if lc.contains("max_turns") || lc.contains("max_iterations") {
            return (
                true,
                "Session stopped: maximum step limit reached.".to_string(),
            );
        }
    }

    let default_summary = if is_error {
        "Meow... some step failed. Check the Antigravity log."
    } else {
        "Meow! Task complete, all steps succeeded."
    };

    let summary = cleaned
        .map(|value| truncate_chars(&value, 180))
        .unwrap_or_else(|| default_summary.to_string());

    (is_error, summary)
}

fn publish_agent_result(hub: &ServerHub, status: &str, raw_summary: Option<String>) {
    let (is_error, summary) = normalize_agent_result(status, raw_summary);
    let status = if is_error { "error" } else { "success" };
    let duration_ms = compute_bubble_duration_ms(&summary, None);

    let _ = hub.app.emit(
        EVENT_AGENT_RESULT,
        AgentResultPayload {
            status,
            summary: summary.clone(),
            duration_ms,
        },
    );
    hub.broadcast_agent_result(status, &summary);

    // Always play finish.wav when a session/task ends (follows active DND policy:
    // manual silent allows it, scheduled Silent Hours makes it configurable).
    crate::audio::play_finish_notification_async(hub.app.clone(), hub.shared_state.clone());
}

fn trigger_speak(
    hub: Arc<ServerHub>,
    text: String,
    duration_ms: u64,
    with_voice: bool,
    sfx: CatSfx,
) {
    emit_chat_bubble(&hub, text.clone(), duration_ms);

    if with_voice {
        speak_with_cat_voice_async(
            hub.app.clone(),
            hub.shared_state.clone(),
            text,
            sfx,
            CatVoiceConfig::default(),
            false,
        );
    } else if !text.trim().is_empty() {
        apply_state_update(&hub, PetState::Talking, Some("speak-event".to_string()));
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(duration_ms.min(6000))).await;
            let is_still_talking = hub
                .shared_state
                .lock()
                .map(|g| g.current() == PetState::Talking)
                .unwrap_or(false);
            if is_still_talking {
                apply_state_update(&hub, PetState::Idle, Some("speak-finished".to_string()));
            }
        });
    }
}

async fn handle_state_event(
    State(hub): State<Arc<ServerHub>>,
    Json(payload): Json<StateEventRequest>,
) -> impl IntoResponse {
    let reason = payload.reason.or_else(|| Some("http-hook".to_string()));
    let current = apply_state_update(&hub, payload.state, reason);
    (
        StatusCode::OK,
        Json(AckResponse {
            ok: true,
            state: current,
        }),
    )
}

async fn handle_speak_event(
    State(hub): State<Arc<ServerHub>>,
    Json(payload): Json<SpeakEventRequest>,
) -> impl IntoResponse {
    let duration_ms = compute_bubble_duration_ms(&payload.text, payload.duration_ms);
    let sfx = CatSfx::from_opt_str(payload.sfx.as_deref());
    trigger_speak(hub.clone(), payload.text, duration_ms, payload.voice, sfx);

    let current = hub
        .shared_state
        .lock()
        .map(|g| g.current())
        .unwrap_or(PetState::Idle);
    (
        StatusCode::OK,
        Json(AckResponse {
            ok: true,
            state: current,
        }),
    )
}

async fn handle_notify_event(
    State(hub): State<Arc<ServerHub>>,
    Json(payload): Json<NotifyEventRequest>,
) -> impl IntoResponse {
    let duration_ms = compute_bubble_duration_ms(&payload.message, payload.duration_ms);
    emit_chat_bubble(&hub, payload.message, duration_ms);

    let current = hub
        .shared_state
        .lock()
        .map(|g| g.current())
        .unwrap_or(PetState::Idle);
    (
        StatusCode::OK,
        Json(AckResponse {
            ok: true,
            state: current,
        }),
    )
}

async fn handle_activity_event(
    State(hub): State<Arc<ServerHub>>,
    Json(payload): Json<ActivityEventRequest>,
) -> impl IntoResponse {
    let published = publish_activity(&hub, &payload.activity, payload.state);
    let current = current_state(&hub);

    if published.is_none() {
        return (
            StatusCode::BAD_REQUEST,
            Json(AckResponse {
                ok: false,
                state: current,
            }),
        );
    }
    (
        StatusCode::OK,
        Json(AckResponse {
            ok: true,
            state: current,
        }),
    )
}

async fn handle_attention_event(
    State(hub): State<Arc<ServerHub>>,
    Json(payload): Json<AttentionEventRequest>,
) -> impl IntoResponse {
    let published = publish_attention(&hub, &payload.reason, payload.tool);
    let current = current_state(&hub);

    if published.is_none() {
        return (
            StatusCode::BAD_REQUEST,
            Json(AckResponse {
                ok: false,
                state: current,
            }),
        );
    }
    (
        StatusCode::OK,
        Json(AckResponse {
            ok: true,
            state: current,
        }),
    )
}

async fn handle_agent_result_event(
    State(hub): State<Arc<ServerHub>>,
    Json(payload): Json<AgentResultRequest>,
) -> impl IntoResponse {
    publish_agent_result(&hub, &payload.status, payload.summary);
    let current = current_state(&hub);
    (
        StatusCode::OK,
        Json(AckResponse {
            ok: true,
            state: current,
        }),
    )
}

async fn handle_ws_upgrade(
    ws: WebSocketUpgrade,
    State(hub): State<Arc<ServerHub>>,
) -> impl IntoResponse {
    ws.on_upgrade(move |socket| handle_ws_connection(socket, hub))
}

async fn handle_ws_connection(mut socket: WebSocket, hub: Arc<ServerHub>) {
    let mut rx = hub.tx.subscribe();

    loop {
        tokio::select! {
            outbound = rx.recv() => {
                match outbound {
                    Ok(msg) => {
                        if socket.send(Message::Text(msg)).await.is_err() {
                            break;
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
            inbound = socket.recv() => {
                match inbound {
                    Some(Ok(Message::Text(text))) => {
                        if let Ok(parsed) = serde_json::from_str::<IncomingWsMessage>(&text) {
                            match parsed {
                                IncomingWsMessage::State { state, reason } => {
                                    apply_state_update(&hub, state, reason.or_else(|| Some("ws".to_string())));
                                }
                                IncomingWsMessage::Speak { text, voice, duration_ms } => {
                                    let ms = compute_bubble_duration_ms(&text, duration_ms);
                                    trigger_speak(hub.clone(), text, ms, voice, CatSfx::Auto);
                                }
                                IncomingWsMessage::Notify { message, duration_ms } => {
                                    let ms = compute_bubble_duration_ms(&message, duration_ms);
                                    emit_chat_bubble(&hub, message, ms);
                                }
                                IncomingWsMessage::Activity { activity, state } => {
                                    let _ = publish_activity(&hub, &activity, state);
                                }
                                IncomingWsMessage::Attention { reason, tool } => {
                                    let _ = publish_attention(&hub, &reason, tool);
                                }
                                IncomingWsMessage::Result { status, summary } => {
                                    publish_agent_result(&hub, &status, summary);
                                }
                            }
                        }
                    }
                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                    _ => {}
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bubble_duration_respects_bounds_and_explicit_value() {
        assert_eq!(compute_bubble_duration_ms("Halo!", None), 5225);
        assert_eq!(compute_bubble_duration_ms("Halo!", Some(3000)), 3000);
        assert_eq!(compute_bubble_duration_ms("Halo!", Some(500)), 1500);
        assert_eq!(compute_bubble_duration_ms(&"a".repeat(500), None), 10_000);
    }

    #[test]
    fn parses_ws_state_message() {
        let raw = r#"{"type":"state","state":"working","reason":"agent-tool"}"#;
        let parsed: IncomingWsMessage = serde_json::from_str(raw).expect("valid ws state payload");
        match parsed {
            IncomingWsMessage::State { state, reason } => {
                assert_eq!(state, PetState::Working);
                assert_eq!(reason.as_deref(), Some("agent-tool"));
            }
            _ => panic!("expected State variant"),
        }
    }

    #[test]
    fn parses_ws_activity_attention_and_result_messages() {
        let activity: IncomingWsMessage =
            serde_json::from_str(r#"{"type":"activity","activity":"Mengedit main.ts"}"#)
                .expect("valid ws activity payload");
        match activity {
            IncomingWsMessage::Activity { activity, state } => {
                assert_eq!(activity, "Mengedit main.ts");
                assert_eq!(state, None);
            }
            _ => panic!("expected Activity variant"),
        }

        let attention: IncomingWsMessage = serde_json::from_str(
            r#"{"type":"attention","reason":"Butuh izin","tool":"run_command"}"#,
        )
        .expect("valid ws attention payload");
        match attention {
            IncomingWsMessage::Attention { reason, tool } => {
                assert_eq!(reason, "Butuh izin");
                assert_eq!(tool.as_deref(), Some("run_command"));
            }
            _ => panic!("expected Attention variant"),
        }

        let result: IncomingWsMessage =
            serde_json::from_str(r#"{"type":"result","status":"error","summary":"test gagal"}"#)
                .expect("valid ws result payload");
        match result {
            IncomingWsMessage::Result { status, summary } => {
                assert_eq!(status, "error");
                assert_eq!(summary.as_deref(), Some("test gagal"));
            }
            _ => panic!("expected Result variant"),
        }
    }

    #[test]
    fn truncate_chars_limits_and_marks_overflow() {
        assert_eq!(truncate_chars("halo", 10), "halo");
        assert_eq!(truncate_chars("halo dunia", 4), "halo…");
        assert_eq!(truncate_chars("", 4), "");
    }

    #[test]
    fn normalize_agent_result_fills_defaults_and_detects_error() {
        let (is_error, summary) = normalize_agent_result("error", None);
        assert!(is_error);
        assert!(summary.contains("failed"));

        let (is_error, summary) = normalize_agent_result("success", Some("   ".to_string()));
        assert!(!is_error);
        assert!(summary.contains("succeeded"));

        let (is_error, summary) =
            normalize_agent_result("failed", Some("unit test merah".to_string()));
        assert!(is_error);
        assert_eq!(summary, "unit test merah");

        let (is_error, summary) =
            normalize_agent_result("error", Some("Sesi berhenti: NOT_TO_CALL".to_string()));
        assert!(!is_error);
        assert!(summary.contains("Task complete"));
    }
}
