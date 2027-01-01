use crate::agent::{self, SharedApprovalHub};
use crate::ai::{self, LlmProvider};
use crate::figcraft::{self, FigcraftArtifactsMeta};
use crate::state::{EVENT_SQUAD_AVATAR_STATUS, EVENT_SQUAD_STREAM, EVENT_SQUAD_UPDATE};
use crate::workspace;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use tauri::{AppHandle, Emitter};

// ponytail: per-window squad cancel deferred; single global cancel flag
static SQUAD_CANCEL_FLAG: AtomicBool = AtomicBool::new(false);

static SQUAD_CANCEL_NOTIFY: std::sync::OnceLock<tokio::sync::Notify> = std::sync::OnceLock::new();

fn cancel_notify() -> &'static tokio::sync::Notify {
    SQUAD_CANCEL_NOTIFY.get_or_init(tokio::sync::Notify::new)
}

pub fn request_cancel() {
    SQUAD_CANCEL_FLAG.store(true, Ordering::SeqCst);
    cancel_notify().notify_waiters();
}

pub fn clear_cancel() {
    SQUAD_CANCEL_FLAG.store(false, Ordering::SeqCst);
}

pub fn is_cancel_requested() -> bool {
    SQUAD_CANCEL_FLAG.load(Ordering::SeqCst)
}

async fn wait_for_cancel() {
    loop {
        if is_cancel_requested() {
            return;
        }
        let notified = cancel_notify().notified();
        if is_cancel_requested() {
            return;
        }
        notified.await;
    }
}

/// Detects when a mutating agent stage (Engineer/QA) was denied in the approval modal
/// or cancelled by the user so auto-handoff never marks it complete or advances.
pub fn is_agent_denied_or_aborted(output: &str, hub_cancelled: bool) -> bool {
    if hub_cancelled {
        return true;
    }
    let lc = output.trim().to_ascii_lowercase();
    lc.contains("eksekusi antigravity agent dibatalkan")
        || lc.contains("antigravity agent execution cancelled")
        || lc.contains("eksekusi github copilot agent dibatalkan")
        || lc.contains("github copilot agent execution cancelled")
        || lc.contains("eksekusi command code agent dibatalkan")
        || lc.contains("command code agent execution cancelled")
        || lc.contains("dihentikan oleh user")
        || lc.contains("stopped by user")
        || lc.contains("dibatalkan oleh user")
        || lc.contains("cancelled by user")
        || lc.contains("permission check failed")
        || lc.contains("terblokir oleh izin")
        || lc.contains("blocked by permission")
}

/// Default and bounded automatic revision loops (backward handoffs) before escalating to user.
pub const DEFAULT_MAX_REVISION_LOOPS: u8 = 5;
pub const MIN_REVISION_LOOPS: u8 = 1;
pub const MAX_REVISION_LOOPS: u8 = 10;

pub fn clamp_max_revision_loops(value: u8) -> u8 {
    value.clamp(MIN_REVISION_LOOPS, MAX_REVISION_LOOPS)
}

fn default_max_revision_loops() -> u8 {
    DEFAULT_MAX_REVISION_LOOPS
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum HandoffMode {
    #[default]
    Auto,
    ManualGate,
}

/// Character budget for injected `SKILL.md` contents per role execution.
const MAX_SKILL_INJECTION_CHARS: usize = 12_000;

/// Character budget for `git diff` injected into Reviewer context.
const MAX_DIFF_CHARS: usize = 24_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SquadRole {
    Pm,
    UiUx,
    Architect,
    Engineer,
    Reviewer,
    Qa,
}

impl SquadRole {
    pub const ALL: [SquadRole; 6] = [
        SquadRole::Pm,
        SquadRole::UiUx,
        SquadRole::Architect,
        SquadRole::Engineer,
        SquadRole::Reviewer,
        SquadRole::Qa,
    ];

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Pm => "pm",
            Self::UiUx => "ui_ux",
            Self::Architect => "architect",
            Self::Engineer => "engineer",
            Self::Reviewer => "reviewer",
            Self::Qa => "qa",
        }
    }

    pub fn display_name(&self) -> &'static str {
        match self {
            Self::Pm => "Senior Product Manager",
            Self::UiUx => "Senior UI/UX Designer",
            Self::Architect => "Senior Software Architect",
            Self::Engineer => "Senior Engineer",
            Self::Reviewer => "Senior Security & Code Reviewer",
            Self::Qa => "Senior QA Engineer",
        }
    }

    pub fn short_display_name(&self) -> &'static str {
        match self {
            Self::Pm => "Senior PM",
            Self::UiUx => "Senior UI/UX",
            Self::Architect => "Senior Architect",
            Self::Engineer => "Senior Engineer",
            Self::Reviewer => "Senior Reviewer",
            Self::Qa => "Senior QA",
        }
    }

    pub fn artifact_file(&self) -> &'static str {
        match self {
            Self::Pm => "01_prd.md",
            Self::UiUx => "02_design_spec.md",
            Self::Architect => "03_architecture.md",
            Self::Engineer => "05_dev_handoff.md",
            Self::Reviewer => "06_code_review.md",
            Self::Qa => "07_qa_report.md",
        }
    }

    /// Default recommended skills (`obra/superpowers` + local `unslop`/`ponytail`).
    pub fn default_skills(&self) -> Vec<String> {
        match self {
            Self::Pm => vec!["brainstorming".to_string()],
            Self::UiUx => vec!["unslop".to_string()],
            Self::Architect => vec!["writing-plans".to_string(), "ponytail".to_string()],
            Self::Engineer => vec![
                "test-driven-development".to_string(),
                "systematic-debugging".to_string(),
                "ponytail".to_string(),
                "unslop".to_string(),
            ],
            Self::Reviewer => vec![
                "security-audit".to_string(),
                "requesting-code-review".to_string(),
                "ponytail-review".to_string(),
                "ponytail-audit".to_string(),
            ],
            Self::Qa => vec![
                "verification-before-completion".to_string(),
                "ponytail-debt".to_string(),
            ],
        }
    }

    pub fn is_mutating_agent(&self) -> bool {
        matches!(self, Self::Engineer | Self::Qa)
    }

    pub fn order(&self) -> u8 {
        match self {
            Self::Pm => 0,
            Self::UiUx => 1,
            Self::Architect => 2,
            Self::Engineer => 3,
            Self::Reviewer => 4,
            Self::Qa => 5,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StageStatus {
    #[serde(alias = "todo", alias = "idle")]
    Pending,
    #[serde(alias = "in_progress", alias = "active")]
    Running,
    #[serde(alias = "waiting", alias = "needs_approval", alias = "pending_approval")]
    WaitingApproval,
    #[serde(alias = "changes", alias = "rejected", alias = "failed")]
    ChangesRequested,
    #[serde(
        alias = "completed",
        alias = "complete",
        alias = "done",
        alias = "finished",
        alias = "passed",
        alias = "success"
    )]
    Approved,
    #[serde(alias = "skip")]
    Skipped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SquadPreset {
    #[default]
    Full,
    Backend,
    QuickBugfix,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SquadStageInfo {
    pub role: SquadRole,
    pub status: StageStatus,
    pub artifact_file: String,
    #[serde(default)]
    pub verdict: Option<String>,
    #[serde(default)]
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SquadIssue {
    pub id: String,
    pub reporter_role: SquadRole,
    pub severity: String,
    pub title: String,
    pub detail: String,
    pub status: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SquadSkillInfo {
    pub name: String,
    pub description: String,
    pub source: String,
    pub path: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoleAiProfile {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

#[derive(Debug, Clone)]
struct ResolvedRoleAi {
    provider_override: Option<LlmProvider>,
    model_override: Option<String>,
}

impl ResolvedRoleAi {
    /// Effective provider: explicit role override, else the global provider (env, defaults to Gemini).
    fn effective_provider(&self) -> LlmProvider {
        self.provider_override.unwrap_or_else(LlmProvider::from_env)
    }
}

fn resolve_role_ai(board: &SquadBoard, role: SquadRole) -> Result<ResolvedRoleAi, String> {
    let entry = board.role_ai.get(role.as_str());
    let provider_override = match entry.and_then(|e| e.provider.as_deref()) {
        Some(raw) if !raw.trim().is_empty() => Some(LlmProvider::parse_strict(raw).ok_or_else(
            || {
                format!(
                    "Unknown provider on @{}: '{}'. Choose one of: gemini, openai, anthropic, ollama, antigravity, copilot, commandcode, claude_code, codex, gemini_cli.",
                    role.as_str(),
                    raw.trim()
                )
            },
        )?),
        _ => None,
    };
    // Empty role model means "inherit global", which the provider stream functions resolve at runtime.
    let model_override = match entry.and_then(|e| e.model.as_deref()) {
        Some(raw) if !raw.trim().is_empty() => {
            let trimmed = raw.trim();
            if !crate::ai::is_safe_model_id(trimmed) {
                return Err(format!(
                    "Invalid model on @{}: '{}'.",
                    role.as_str(),
                    trimmed
                ));
            }
            Some(trimmed.to_string())
        }
        _ => None,
    };
    Ok(ResolvedRoleAi {
        provider_override,
        model_override,
    })
}

fn effective_model_label(resolved: &ResolvedRoleAi) -> String {
    let provider = resolved.effective_provider();
    let (env_key, default) = match provider {
        LlmProvider::Gemini => ("GEMINI_MODEL", Some("gemini-3.8-flash")),
        LlmProvider::OpenAi => ("DARKDEV_LLM_MODEL", Some("gpt-4o-mini")),
        LlmProvider::Anthropic => ("DARKDEV_LLM_MODEL", Some("claude-3-5-sonnet-latest")),
        LlmProvider::Ollama => ("DARKDEV_LLM_MODEL", Some("llama3.2")),
        _ => ("DARKDEV_LLM_MODEL", None),
    };
    crate::ai::resolve_model(resolved.model_override.as_deref(), env_key, default)
        .unwrap_or_else(|| "(default provider)".to_string())
}

fn env_missing(key: &str) -> bool {
    std::env::var(key)
        .map(|v| v.trim().is_empty())
        .unwrap_or(true)
}

/// Fails before any request is sent when the effective HTTP provider lacks credentials.
/// ponytail: Ollama defaults to localhost and CLI providers surface their own actionable errors.
fn preflight_role_ai(role: SquadRole, resolved: &ResolvedRoleAi) -> Result<(), String> {
    let provider = resolved.effective_provider();
    let missing = match provider {
        LlmProvider::Gemini if env_missing("GEMINI_API_KEY") => Some("GEMINI_API_KEY"),
        LlmProvider::OpenAi if env_missing("OPENAI_API_KEY") => Some("OPENAI_API_KEY"),
        LlmProvider::Anthropic if env_missing("ANTHROPIC_API_KEY") => Some("ANTHROPIC_API_KEY"),
        _ => None,
    };
    if let Some(key) = missing {
        return Err(format!(
            "AI configuration for @{} is incomplete: provider '{}' with model '{}' requires {}. Set it in AI Settings.",
            role.as_str(),
            provider.as_str(),
            effective_model_label(resolved),
            key
        ));
    }
    Ok(())
}

fn validate_role_ai(
    input: HashMap<String, RoleAiProfile>,
) -> Result<HashMap<String, RoleAiProfile>, String> {
    let mut cleaned = HashMap::new();
    for (role, profile) in input {
        if !SquadRole::ALL.iter().any(|r| r.as_str() == role) {
            continue;
        }
        let provider = match profile.provider.as_deref() {
            Some(raw) if !raw.trim().is_empty() => {
                let parsed = LlmProvider::parse_strict(raw).ok_or_else(|| {
                    format!(
                        "Unknown provider: {}. Choose one of: gemini, openai, anthropic, ollama, antigravity, copilot, commandcode, claude_code, codex, gemini_cli.",
                        raw.trim()
                    )
                })?;
                Some(parsed.as_str().to_string())
            }
            _ => None,
        };
        let model = match profile.model.as_deref() {
            Some(raw) => {
                let trimmed = raw.trim();
                if trimmed.is_empty() {
                    None
                } else if trimmed.chars().count() > 120 {
                    return Err("Model must be at most 120 characters.".to_string());
                } else if !crate::ai::is_safe_model_id(trimmed) {
                    return Err("Model contains disallowed characters.".to_string());
                } else {
                    Some(trimmed.to_string())
                }
            }
            None => None,
        };
        if provider.is_some() || model.is_some() {
            cleaned.insert(role, RoleAiProfile { provider, model });
        }
    }
    Ok(cleaned)
}

// ponytail: one-way read of legacy `roleModels` (provider-only) so old sessions keep working.
fn normalize_role_ai(board: &mut SquadBoard) {
    for (role, legacy_provider) in &board.role_models {
        if !SquadRole::ALL.iter().any(|r| r.as_str() == role.as_str()) {
            continue;
        }
        // Canonicalize aliases (`claude` -> `anthropic`) and drop unknown providers.
        let Some(provider) = LlmProvider::parse_strict(legacy_provider) else {
            continue;
        };
        let entry = board.role_ai.entry(role.clone()).or_default();
        let has_provider = entry
            .provider
            .as_deref()
            .map(str::trim)
            .is_some_and(|p| !p.is_empty());
        if !has_provider {
            entry.provider = Some(provider.as_str().to_string());
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum UiUxEngine {
    #[default]
    Auto,
    Figcraft,
    LocalCanvas,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SquadBoard {
    pub slug: String,
    pub title: String,
    pub brief: String,
    #[serde(default)]
    pub preset: SquadPreset,
    pub active_stage: SquadRole,
    pub stages: Vec<SquadStageInfo>,
    #[serde(default)]
    pub role_ai: HashMap<String, RoleAiProfile>,
    // ponytail: legacy read-only after migration; never written back.
    #[serde(default, skip_serializing)]
    pub role_models: HashMap<String, String>,
    #[serde(default)]
    pub role_skills: HashMap<String, Vec<String>>,
    #[serde(default)]
    pub auto_loop_count: u8,
    #[serde(default)]
    pub handoff_mode: HandoffMode,
    #[serde(default = "default_max_revision_loops")]
    pub max_revision_loops: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub design_ref: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ui_ux_exec_mode: Option<String>,
    #[serde(default)]
    pub ui_ux_engine: UiUxEngine,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub figcraft_bin_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub figcraft_live_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ui_ux_fallback_reason: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

impl SquadBoard {
    pub fn effective_max_loops(&self) -> u8 {
        clamp_max_revision_loops(if self.max_revision_loops == 0 {
            DEFAULT_MAX_REVISION_LOOPS
        } else {
            self.max_revision_loops
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SquadSessionDetail {
    pub board: SquadBoard,
    pub artifacts: HashMap<String, String>,
    pub decisions: String,
    pub issues: Vec<SquadIssue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub figcraft: Option<FigcraftArtifactsMeta>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SquadHandoffInfo {
    pub from_role: SquadRole,
    pub to_role: SquadRole,
    pub reason: String,
    pub issue_id: String,
    pub loop_count: u8,
    #[serde(default)]
    pub is_revision: bool,
    #[serde(default = "default_max_revision_loops")]
    pub max_loops: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engineer_output: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SquadStageResult {
    pub board: SquadBoard,
    pub role: SquadRole,
    pub output: String,
    pub verdict: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handoff: Option<SquadHandoffInfo>,
    #[serde(default)]
    pub loop_limit_reached: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SquadAskResult {
    pub board: SquadBoard,
    pub role: SquadRole,
    pub answer: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handoff: Option<SquadHandoffInfo>,
    #[serde(default)]
    pub loop_limit_reached: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SquadAvatarStatusPayload {
    pub active: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<SquadRole>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role_label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_title: Option<String>,
}

pub fn emit_avatar_status(app: &AppHandle, role: Option<SquadRole>, session_title: Option<&str>) {
    let payload = SquadAvatarStatusPayload {
        active: role.is_some(),
        role,
        role_label: role.map(|r| r.short_display_name().to_string()),
        session_title: session_title
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
    };
    let _ = app.emit_to("main", EVENT_SQUAD_AVATAR_STATUS, payload);
}

struct AvatarStatusGuard<'a> {
    app: &'a AppHandle,
}

impl Drop for AvatarStatusGuard<'_> {
    fn drop(&mut self) {
        emit_avatar_status(self.app, None, None);
    }
}

// ponytail: single stream channel carries ask/stage/handoff events
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SquadStreamPayload {
    pub slug: String,
    pub role: SquadRole,
    pub chunk: String,
    pub done: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_role: Option<SquadRole>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loop_count: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub direction: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_loops: Option<u8>,
}

/// Normalizes a feature title/slug into a safe directory name (`a-z0-9-`).
pub fn sanitize_slug(raw: &str) -> Result<String, String> {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in raw.trim().chars() {
        let lc = ch.to_ascii_lowercase();
        if lc.is_ascii_alphanumeric() {
            out.push(lc);
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
        if out.len() >= 48 {
            break;
        }
    }
    let cleaned = out.trim_matches('-').to_string();
    if cleaned.is_empty() {
        return Err("Invalid Squad session title/slug (at least 1 letter/digit).".to_string());
    }
    Ok(cleaned)
}

fn squad_root_dir(workspace: &Path) -> Result<PathBuf, String> {
    agent::resolve_workspace_path(workspace, ".darkdev/squad")
}

fn session_dir(workspace: &Path, slug: &str) -> Result<PathBuf, String> {
    let safe = sanitize_slug(slug)?;
    agent::resolve_workspace_path(workspace, &format!(".darkdev/squad/{safe}"))
}

fn default_stages_for_preset(preset: SquadPreset) -> (SquadRole, Vec<SquadStageInfo>) {
    let skipped: &[SquadRole] = match preset {
        SquadPreset::Full => &[],
        SquadPreset::Backend => &[SquadRole::UiUx],
        SquadPreset::QuickBugfix => &[SquadRole::Pm, SquadRole::UiUx],
    };

    let stages: Vec<SquadStageInfo> = SquadRole::ALL
        .iter()
        .map(|&role| SquadStageInfo {
            role,
            status: if skipped.contains(&role) {
                StageStatus::Skipped
            } else {
                StageStatus::Pending
            },
            artifact_file: role.artifact_file().to_string(),
            verdict: None,
            updated_at: None,
        })
        .collect();

    let first_active = stages
        .iter()
        .find(|s| s.status != StageStatus::Skipped)
        .map(|s| s.role)
        .unwrap_or(SquadRole::Pm);

    (first_active, stages)
}

fn default_role_skills_map() -> HashMap<String, Vec<String>> {
    SquadRole::ALL
        .iter()
        .map(|r| (r.as_str().to_string(), r.default_skills()))
        .collect()
}

pub fn create_session(
    workspace: &Path,
    title: &str,
    brief: &str,
    preset: SquadPreset,
    role_ai: Option<HashMap<String, RoleAiProfile>>,
    role_skills: Option<HashMap<String, Vec<String>>>,
    handoff_mode: Option<HandoffMode>,
    max_revision_loops: Option<u8>,
    design_ref: Option<String>,
) -> Result<SquadBoard, String> {
    let title_trimmed = title.trim();
    if title_trimmed.is_empty() {
        return Err("Feature title cannot be empty.".to_string());
    }
    let brief_trimmed = brief.trim();
    if brief_trimmed.is_empty() {
        return Err("Feature brief/description cannot be empty.".to_string());
    }
    let cleaned_design_ref = match design_ref.as_deref().map(str::trim) {
        Some("") | None => None,
        Some(raw) => {
            if raw.chars().count() > 500 {
                return Err("Design reference must be at most 500 characters.".to_string());
            }
            if raw.chars().any(char::is_control) {
                return Err("Design reference contains disallowed characters.".to_string());
            }
            figcraft::validate_design_ref_path(workspace, raw)?;
            Some(raw.to_string())
        }
    };

    let base_slug = sanitize_slug(title_trimmed)?;
    let mut slug = base_slug.clone();
    let mut suffix = 2u32;
    while session_dir(workspace, &slug)?.exists() {
        slug = format!("{base_slug}-{suffix}");
        suffix += 1;
    }

    let dir = session_dir(workspace, &slug)?;
    std::fs::create_dir_all(&dir)
        .map_err(|err| format!("Failed to create Squad session directory: {err}"))?;

    let (active_stage, stages) = default_stages_for_preset(preset);
    let now = Utc::now().to_rfc3339();
    let board = SquadBoard {
        slug: slug.clone(),
        title: title_trimmed.to_string(),
        brief: brief_trimmed.to_string(),
        preset,
        active_stage,
        stages,
        role_ai: role_ai
            .map(validate_role_ai)
            .transpose()?
            .unwrap_or_default(),
        role_models: HashMap::new(),
        role_skills: role_skills.unwrap_or_else(default_role_skills_map),
        auto_loop_count: 0,
        handoff_mode: handoff_mode.unwrap_or_default(),
        max_revision_loops: clamp_max_revision_loops(
            max_revision_loops.unwrap_or(DEFAULT_MAX_REVISION_LOOPS),
        ),
        design_ref: cleaned_design_ref,
        ui_ux_exec_mode: None,
        ui_ux_engine: UiUxEngine::default(),
        figcraft_bin_path: None,
        figcraft_live_url: None,
        ui_ux_fallback_reason: None,
        created_at: now.clone(),
        updated_at: now,
    };

    save_board(&dir, &board)?;
    std::fs::write(
        dir.join("decisions.md"),
        format!("# Decisions Log — {title_trimmed}\n\n"),
    )
    .map_err(|err| format!("Failed to create decisions.md: {err}"))?;
    std::fs::write(dir.join("issues.json"), "[]\n")
        .map_err(|err| format!("Failed to create issues.json: {err}"))?;

    Ok(board)
}

// ponytail: in-process active stage tracker to auto-recover stale `running` state after crash/restart
fn active_stages() -> &'static Mutex<HashSet<(String, SquadRole)>> {
    static ACTIVE: OnceLock<Mutex<HashSet<(String, SquadRole)>>> = OnceLock::new();
    ACTIVE.get_or_init(|| Mutex::new(HashSet::new()))
}

struct ActiveStageGuard {
    key: (String, SquadRole),
}

impl ActiveStageGuard {
    fn enter(slug: &str, role: SquadRole) -> Self {
        let key = (slug.to_string(), role);
        if let Ok(mut set) = active_stages().lock() {
            set.insert(key.clone());
        }
        Self { key }
    }
}

impl Drop for ActiveStageGuard {
    fn drop(&mut self) {
        if let Ok(mut set) = active_stages().lock() {
            set.remove(&self.key);
        }
    }
}

fn is_stage_actively_running(slug: &str, role: SquadRole) -> bool {
    active_stages()
        .lock()
        .map(|set| set.contains(&(slug.to_string(), role)))
        .unwrap_or(false)
}

fn save_board(dir: &Path, board: &SquadBoard) -> Result<(), String> {
    let raw = serde_json::to_string_pretty(board)
        .map_err(|err| format!("Failed to serialize board.json: {err}"))?;
    std::fs::write(dir.join("board.json"), raw)
        .map_err(|err| format!("Failed to write board.json: {err}"))
}

fn load_board(dir: &Path) -> Result<SquadBoard, String> {
    let raw = std::fs::read_to_string(dir.join("board.json"))
        .map_err(|err| format!("Failed to read board.json: {err}"))?;
    let mut board: SquadBoard =
        serde_json::from_str(&raw).map_err(|err| format!("Invalid board.json format: {err}"))?;

    normalize_role_ai(&mut board);

    let mut recovered = false;
    for stage in &mut board.stages {
        if stage.status == StageStatus::Running
            && !is_stage_actively_running(&board.slug, stage.role)
        {
            stage.status = StageStatus::Pending;
            stage.updated_at = Some(Utc::now().to_rfc3339());
            recovered = true;
        }
    }
    if recovered {
        board.updated_at = Utc::now().to_rfc3339();
        let _ = save_board(dir, &board);
    }

    Ok(board)
}

fn load_issues(dir: &Path) -> Vec<SquadIssue> {
    std::fs::read_to_string(dir.join("issues.json"))
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

fn save_issues(dir: &Path, issues: &[SquadIssue]) -> Result<(), String> {
    let raw = serde_json::to_string_pretty(issues)
        .map_err(|err| format!("Failed to serialize issues.json: {err}"))?;
    std::fs::write(dir.join("issues.json"), raw)
        .map_err(|err| format!("Failed to write issues.json: {err}"))
}

pub fn list_sessions(workspace: &Path) -> Result<Vec<SquadBoard>, String> {
    let root = squad_root_dir(workspace)?;
    if !root.is_dir() {
        return Ok(Vec::new());
    }
    let mut boards = Vec::new();
    let entries = std::fs::read_dir(&root)
        .map_err(|err| format!("Failed to read .darkdev/squad folder: {err}"))?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() && path.join("board.json").is_file() {
            if let Ok(board) = load_board(&path) {
                boards.push(board);
            }
        }
    }
    boards.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    Ok(boards)
}

pub fn get_session_detail(workspace: &Path, slug: &str) -> Result<SquadSessionDetail, String> {
    let dir = session_dir(workspace, slug)?;
    let board = load_board(&dir)?;
    let mut artifacts = HashMap::new();
    // ponytail: 02_design_preview.html dimuat bersama artifacts di squad_get_session tanpa IPC endpoint terpisah.
    for filename in [
        "01_prd.md",
        "02_design_spec.md",
        "02_design_preview.html",
        "03_architecture.md",
        "04_tasks.json",
        "05_dev_handoff.md",
        "06_code_review.md",
        "07_qa_report.md",
    ] {
        if let Ok(content) = std::fs::read_to_string(dir.join(filename)) {
            artifacts.insert(filename.to_string(), content);
        }
    }
    let (figcraft_meta, figcraft_preview) = figcraft::load_figcraft_artifacts(&dir);
    if let Some((preview_name, preview_data)) = figcraft_preview {
        artifacts.insert(preview_name, preview_data);
    }
    let decisions = std::fs::read_to_string(dir.join("decisions.md")).unwrap_or_default();
    let issues = load_issues(&dir);
    Ok(SquadSessionDetail {
        board,
        artifacts,
        decisions,
        issues,
        figcraft: Some(figcraft_meta),
    })
}

pub fn approve_stage(
    app: Option<&AppHandle>,
    target_window: Option<&str>,
    workspace: &Path,
    slug: &str,
    role: SquadRole,
) -> Result<SquadBoard, String> {
    let dir = session_dir(workspace, slug)?;
    let mut board = load_board(&dir)?;
    let now = Utc::now().to_rfc3339();

    if let Some(stage) = board.stages.iter_mut().find(|s| s.role == role) {
        stage.status = StageStatus::Approved;
        stage.updated_at = Some(now.clone());
    }

    // Advance active_stage to the next role after the approved one. Prefer a stage that
    // still needs work; otherwise move to the next non-skipped role in order so Approve &
    // Continue always switches when a next stage exists (even in re-run/legacy sessions).
    let next_role = board
        .stages
        .iter()
        .find(|s| {
            s.role.order() > role.order()
                && !matches!(s.status, StageStatus::Approved | StageStatus::Skipped)
        })
        .or_else(|| {
            board
                .stages
                .iter()
                .find(|s| s.role.order() > role.order() && s.status != StageStatus::Skipped)
        })
        .or_else(|| {
            board
                .stages
                .iter()
                .find(|s| !matches!(s.status, StageStatus::Approved | StageStatus::Skipped))
        })
        .map(|s| s.role);
    if let Some(next_role) = next_role {
        board.active_stage = next_role;
    }
    board.updated_at = now;
    save_board(&dir, &board)?;

    if let Some(app_handle) = app {
        if let Some(label) = target_window {
            let _ = app_handle.emit_to(label, EVENT_SQUAD_UPDATE, board.clone());
        } else {
            let _ = app_handle.emit(EVENT_SQUAD_UPDATE, board.clone());
        }
    }
    Ok(board)
}

pub fn update_session_settings(
    app: Option<&AppHandle>,
    target_window: Option<&str>,
    workspace: &Path,
    slug: &str,
    handoff_mode: Option<HandoffMode>,
    max_revision_loops: Option<u8>,
    reset_loop_count: Option<bool>,
    role_ai: Option<HashMap<String, RoleAiProfile>>,
) -> Result<SquadBoard, String> {
    let dir = session_dir(workspace, slug)?;
    let mut board = load_board(&dir)?;
    if SquadRole::ALL
        .iter()
        .any(|&r| is_stage_actively_running(&board.slug, r))
    {
        return Err("Session settings cannot be changed while a stage is running.".to_string());
    }
    let validated_role_ai = match role_ai {
        Some(raw) => Some(validate_role_ai(raw)?),
        None => None,
    };
    if let Some(mode) = handoff_mode {
        board.handoff_mode = mode;
    }
    if let Some(max_loops) = max_revision_loops {
        board.max_revision_loops = clamp_max_revision_loops(max_loops);
    }
    if reset_loop_count == Some(true) {
        board.auto_loop_count = 0;
    }
    if let Some(next_role_ai) = validated_role_ai {
        board.role_ai = next_role_ai;
    }
    board.updated_at = Utc::now().to_rfc3339();
    save_board(&dir, &board)?;

    if let Some(app_handle) = app {
        if let Some(label) = target_window {
            let _ = app_handle.emit_to(label, EVENT_SQUAD_UPDATE, board.clone());
        } else {
            let _ = app_handle.emit(EVENT_SQUAD_UPDATE, board.clone());
        }
    }
    Ok(board)
}

/// Updates FigCraft engine mode, optional custom binary path, optional `design_ref`, and optional loopback live URL.
pub fn update_figcraft_settings(
    app: Option<&AppHandle>,
    target_window: Option<&str>,
    workspace: &Path,
    slug: &str,
    ui_ux_engine: Option<UiUxEngine>,
    figcraft_bin_path: Option<String>,
    design_ref: Option<String>,
    figcraft_live_url: Option<String>,
) -> Result<SquadBoard, String> {
    let dir = session_dir(workspace, slug)?;
    let mut board = load_board(&dir)?;
    if SquadRole::ALL
        .iter()
        .any(|&r| is_stage_actively_running(&board.slug, r))
    {
        return Err("FigCraft settings cannot be changed while a stage is running.".to_string());
    }
    if let Some(engine) = ui_ux_engine {
        board.ui_ux_engine = engine;
    }
    if let Some(raw_bin) = figcraft_bin_path {
        let trimmed = raw_bin.trim();
        if trimmed.is_empty() {
            board.figcraft_bin_path = None;
        } else {
            if trimmed.chars().any(char::is_control) {
                return Err("figcraft-cli binary path contains invalid control characters.".to_string());
            }
            board.figcraft_bin_path = Some(trimmed.to_string());
        }
    }
    if let Some(raw_ref) = design_ref {
        let trimmed = raw_ref.trim();
        if trimmed.is_empty() {
            board.design_ref = None;
        } else {
            if trimmed.chars().count() > 500 {
                return Err("Design reference must be at most 500 characters.".to_string());
            }
            if trimmed.chars().any(char::is_control) {
                return Err("Design reference contains disallowed characters.".to_string());
            }
            figcraft::validate_design_ref_path(workspace, trimmed)?;
            board.design_ref = Some(trimmed.to_string());
        }
    }
    if let Some(raw_url) = figcraft_live_url {
        let trimmed = raw_url.trim();
        if trimmed.is_empty() {
            board.figcraft_live_url = None;
        } else {
            let valid = figcraft::validate_figcraft_loopback_url(trimmed)?;
            board.figcraft_live_url = Some(valid);
        }
    }
    board.updated_at = Utc::now().to_rfc3339();
    save_board(&dir, &board)?;

    if let Some(app_handle) = app {
        if let Some(label) = target_window {
            let _ = app_handle.emit_to(label, EVENT_SQUAD_UPDATE, board.clone());
        } else {
            let _ = app_handle.emit(EVENT_SQUAD_UPDATE, board.clone());
        }
    }
    Ok(board)
}

pub fn session_dir_and_figcraft_bin(
    workspace: &Path,
    slug: &str,
) -> Result<(PathBuf, Option<String>), String> {
    let dir = session_dir(workspace, slug)?;
    let board = load_board(&dir)?;
    Ok((dir, board.figcraft_bin_path))
}

pub fn open_session_figcraft_file(workspace: &Path, slug: &str) -> Result<(), String> {
    let clean_slug = sanitize_slug(slug)?;
    let rel_path = format!(".darkdev/squad/{clean_slug}/{}", figcraft::FIGCRAFT_DESIGN_FILE);
    figcraft::open_figcraft_with_os(workspace, &rel_path)
}

/// Parses `name` and `description` from a `SKILL.md` YAML frontmatter block (`--- ... ---`).
pub fn parse_skill_frontmatter(raw: &str) -> (Option<String>, Option<String>) {
    let mut lines = raw.lines();
    if lines.next().map(str::trim) != Some("---") {
        return (None, None);
    }
    let mut name = None;
    let mut description = None;
    for line in lines {
        let trimmed = line.trim();
        if trimmed == "---" {
            break;
        }
        if let Some(val) = trimmed.strip_prefix("name:") {
            let clean = val.trim().trim_matches(['"', '\'']).to_string();
            if !clean.is_empty() {
                name = Some(clean);
            }
        } else if let Some(val) = trimmed.strip_prefix("description:") {
            let clean = val.trim().trim_matches(['"', '\'']).to_string();
            if !clean.is_empty() {
                description = Some(clean);
            }
        }
    }
    (name, description)
}

fn collect_skills_in_dir(
    base_dir: &Path,
    source: &str,
    seen: &mut HashSet<String>,
    out: &mut Vec<SquadSkillInfo>,
) {
    collect_skills_recursive(base_dir, source, 0, seen, out);
}

fn collect_skills_recursive(
    base_dir: &Path,
    source: &str,
    depth: usize,
    seen: &mut HashSet<String>,
    out: &mut Vec<SquadSkillInfo>,
) {
    const MAX_SKILL_SCAN_DEPTH: usize = 6;
    if depth > MAX_SKILL_SCAN_DEPTH {
        return;
    }
    let Ok(entries) = std::fs::read_dir(base_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let skill_md = ["SKILL.md", "skill.md"]
            .iter()
            .map(|name| path.join(name))
            .find(|candidate| candidate.is_file());
        if let Some(skill_md) = skill_md {
            if let Ok(raw) = std::fs::read_to_string(&skill_md) {
                let (fm_name, fm_desc) = parse_skill_frontmatter(&raw);
                let fallback = entry.file_name().to_string_lossy().to_string();
                let name = fm_name.unwrap_or(fallback);
                let key = name.to_ascii_lowercase();
                if seen.insert(key) {
                    out.push(SquadSkillInfo {
                        name,
                        description: fm_desc.unwrap_or_default(),
                        source: source.to_string(),
                        path: skill_md.to_string_lossy().to_string(),
                    });
                }
            }
            // A skill's own subfolders (scripts/references/assets) never contain more skills.
            continue;
        }
        collect_skills_recursive(&path, source, depth + 1, seen, out);
    }
}

/// Discovers `SKILL.md` and `.agents/rules/*.md` from the workspace first, then global user dirs.
pub fn discover_skills(workspace: &Path) -> Vec<SquadSkillInfo> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();

    // 1. Workspace project-level skills: `.commandcode/skills` (highest priority) then `.agents/skills`
    collect_skills_in_dir(
        &workspace.join(".commandcode/skills"),
        "workspace",
        &mut seen,
        &mut out,
    );
    collect_skills_in_dir(&workspace.join(".agents/skills"), "workspace", &mut seen, &mut out);

    // 2. Workspace `.agents/rules/*.md` (e.g. `ponytail.md`)
    if let Ok(entries) = std::fs::read_dir(workspace.join(".agents/rules")) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file() && path.extension().and_then(|e| e.to_str()) == Some("md") {
                let stem = path
                    .file_stem()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_default();
                let key = stem.to_ascii_lowercase();
                if !stem.is_empty() && seen.insert(key) {
                    let first_heading = std::fs::read_to_string(&path)
                        .ok()
                        .and_then(|raw| {
                            raw.lines()
                                .find(|l| l.trim().starts_with('#'))
                                .map(|l| l.trim().trim_start_matches('#').trim().to_string())
                        })
                        .unwrap_or_else(|| "Workspace rule".to_string());
                    out.push(SquadSkillInfo {
                        name: stem,
                        description: first_heading,
                        source: "workspace".to_string(),
                        path: path.to_string_lossy().to_string(),
                    });
                }
            }
        }
    }

    // 3. Global user-level skills: `~/.commandcode/skills`, `~/.agents/skills`,
    // `~/.gemini/config/skills` and `~/.gemini/config/plugins/*/skills`
    if let Ok(home) = std::env::var("HOME") {
        let home_path = PathBuf::from(home);
        collect_skills_in_dir(
            &home_path.join(".commandcode/skills"),
            "global",
            &mut seen,
            &mut out,
        );
        collect_skills_in_dir(&home_path.join(".agents/skills"), "global", &mut seen, &mut out);
        collect_skills_in_dir(
            &home_path.join(".gemini/config/skills"),
            "global",
            &mut seen,
            &mut out,
        );
        if let Ok(plugins) = std::fs::read_dir(home_path.join(".gemini/config/plugins")) {
            for plugin in plugins.flatten() {
                let skills_dir = plugin.path().join("skills");
                if skills_dir.is_dir() {
                    collect_skills_in_dir(&skills_dir, "global", &mut seen, &mut out);
                }
            }
        }
    }

    out.sort_by(|a, b| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()));
    out
}

fn load_skill_snippets(workspace: &Path, requested: &[String]) -> String {
    if requested.is_empty() {
        return String::new();
    }
    let available = discover_skills(workspace);
    let mut out = String::new();
    let mut total_chars = 0usize;

    for req in requested {
        let req_lc = req.trim().to_ascii_lowercase();
        let Some(skill) = available
            .iter()
            .find(|s| s.name.to_ascii_lowercase() == req_lc)
        else {
            continue;
        };
        let Ok(raw) = std::fs::read_to_string(&skill.path) else {
            continue;
        };
        let remaining = MAX_SKILL_INJECTION_CHARS.saturating_sub(total_chars);
        if remaining < 200 {
            break;
        }
        let snippet: String = raw.chars().take(remaining).collect();
        total_chars += snippet.chars().count();
        out.push_str(&format!(
            "\n--- SKILL AKTIF: {} ({}) ---\n{}\n",
            skill.name, skill.source, snippet
        ));
    }
    out
}

/// Extracts structured verdict for Reviewer (`APPROVED` / `CHANGES_REQUESTED`) and QA (`PASS` / `FAIL`).
pub fn parse_stage_verdict(role: SquadRole, output: &str) -> Option<String> {
    let upper = output.to_ascii_uppercase();
    match role {
        SquadRole::Reviewer => {
            for line in upper.lines().rev() {
                let clean = line.replace(['*', '`', '#'], "");
                if clean.contains("VERDICT") || clean.contains("STATUS") {
                    if clean.contains("CHANGES_REQUESTED") || clean.contains("CHANGES REQUESTED") {
                        return Some("CHANGES_REQUESTED".to_string());
                    }
                    if clean.contains("APPROVED") {
                        return Some("APPROVED".to_string());
                    }
                }
            }
            None
        }
        SquadRole::Qa => {
            for line in upper.lines().rev() {
                let clean = line.replace(['*', '`', '#'], "");
                if clean.contains("VERDICT") || clean.contains("RELEASE GATE") || clean.contains("STATUS") {
                    if clean.contains("FAIL") {
                        return Some("FAIL".to_string());
                    }
                    if clean.contains("PASS") {
                        return Some("PASS".to_string());
                    }
                }
            }
            None
        }
        _ => None,
    }
}

/// Parses a role handle (`pm`, `ui_ux`, `design`, `architect`, `engineer`, `dev`, `reviewer`, `qa`).
fn parse_role_handle(token: &str) -> Option<SquadRole> {
    let cleaned = token
        .trim()
        .trim_start_matches('@')
        .trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .to_ascii_lowercase();
    match cleaned.as_str() {
        "pm" => Some(SquadRole::Pm),
        "ui_ux" | "uiux" | "design" => Some(SquadRole::UiUx),
        "architect" => Some(SquadRole::Architect),
        "engineer" | "dev" => Some(SquadRole::Engineer),
        "reviewer" => Some(SquadRole::Reviewer),
        "qa" => Some(SquadRole::Qa),
        _ => None,
    }
}

/// Detects an explicit auto-handoff directive (`HANDOFF: @<role>`) from any role (rejecting self-handoff),
/// plus verdict-based fallback for Reviewer (`CHANGES_REQUESTED`) and QA (`FAIL`) -> Engineer.
pub fn parse_ask_handoff(role: SquadRole, answer: &str) -> Option<(SquadRole, String)> {
    for line in answer.lines().rev() {
        let clean = line.replace(['*', '`', '#'], "");
        let trimmed = clean.trim();
        let upper = trimmed.to_ascii_uppercase();
        if let Some(rest) = upper.strip_prefix("HANDOFF:") {
            for tok in rest.split_whitespace() {
                if let Some(target) = parse_role_handle(tok) {
                    if target != role {
                        return Some((
                            target,
                            format!("HANDOFF_{}", target.as_str().to_ascii_uppercase()),
                        ));
                    }
                    return None;
                }
            }
        }
    }
    match (role, parse_stage_verdict(role, answer).as_deref()) {
        (SquadRole::Reviewer, Some("CHANGES_REQUESTED")) => {
            Some((SquadRole::Engineer, "CHANGES_REQUESTED".to_string()))
        }
        (SquadRole::Qa, Some("FAIL")) => Some((SquadRole::Engineer, "FAIL".to_string())),
        _ => None,
    }
}

const DESIGN_PREVIEW_FILE: &str = "02_design_preview.html";
const DESIGN_PREVIEW_START: &str = "<!-- DARKDEV_DESIGN_PREVIEW_START -->";
const DESIGN_PREVIEW_END: &str = "<!-- DARKDEV_DESIGN_PREVIEW_END -->";
const MAX_DESIGN_TOKENS_CHARS: usize = 3_000;
const MAX_PREVIEW_HANDOFF_CHARS: usize = 4_000;
const MAX_PREVIEW_HTML_BYTES: usize = 512 * 1024;

/// Returns true for CLI/agent providers that natively support MCP tool-calling (Figma, Google Stitch, etc.).
/// ponytail: MCP pada ui_ux memanfaatkan runtime CLI agent yang ada (antigravity/copilot/commandcode) tanpa Rust MCP client custom.
pub fn provider_supports_mcp(provider: LlmProvider) -> bool {
    matches!(
        provider,
        LlmProvider::Antigravity
            | LlmProvider::Copilot
            | LlmProvider::CommandCode
            | LlmProvider::ClaudeCode
            | LlmProvider::Codex
            | LlmProvider::GeminiCli
    )
}

/// True when a Squad role must run through the tool-calling agent runtime (with the
/// permission modal) instead of the plain LLM stream. CLI agent providers always use the
/// agent runtime so tools are available and headless `--plan` read-only mode is avoided;
/// HTTP providers keep the read-only gate except for mutating stages (Engineer/QA).
pub fn role_uses_agent_runtime(role: SquadRole, provider: LlmProvider) -> bool {
    role.is_mutating_agent() || provider_supports_mcp(provider)
}

fn strip_html_fence(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed
        .strip_prefix("```html")
        .or_else(|| trimmed.strip_prefix("```HTML"))
        .or_else(|| trimmed.strip_prefix("```"))
    {
        if let Some(inner) = rest.trim_start_matches(['\r', '\n']).strip_suffix("```") {
            return inner.trim().to_string();
        }
    }
    trimmed.to_string()
}

/// Extracts a standalone HTML design preview from `ui_ux` output, returning `(cleaned_markdown, Option<html>)`.
pub fn extract_design_preview_html(output: &str) -> (String, Option<String>) {
    // Priority 1: explicit marker delimiters
    if let Some(start_idx) = output.find(DESIGN_PREVIEW_START) {
        let after_start = start_idx + DESIGN_PREVIEW_START.len();
        if let Some(rel_end) = output[after_start..].find(DESIGN_PREVIEW_END) {
            let end_idx = after_start + rel_end;
            let raw_html = strip_html_fence(&output[after_start..end_idx]);
            if !raw_html.is_empty() {
                let mut cleaned = String::with_capacity(output.len());
                cleaned.push_str(output[..start_idx].trim_end());
                cleaned.push_str(
                    "\n\n> Interactive preview saved to `02_design_preview.html` (open the **Canvas** tab).\n",
                );
                let tail = output[end_idx + DESIGN_PREVIEW_END.len()..].trim_start();
                if !tail.is_empty() {
                    cleaned.push('\n');
                    cleaned.push_str(tail);
                }
                return (cleaned.trim().to_string(), Some(raw_html));
            }
        }
    }

    // Priority 2: fallback fenced ```html block containing <!doctype html or <html
    let lower = output.to_ascii_lowercase();
    let mut search_from = 0usize;
    while let Some(rel_open) = lower[search_from..].find("```html") {
        let open_idx = search_from + rel_open;
        let line_end = output[open_idx..]
            .find('\n')
            .map(|i| open_idx + i + 1)
            .unwrap_or(output.len());
        let Some(rel_close) = output[line_end..].find("\n```") else {
            break;
        };
        let close_idx = line_end + rel_close;
        let candidate = output[line_end..close_idx].trim();
        let cand_lc = candidate.to_ascii_lowercase();
        if cand_lc.contains("<!doctype html") || cand_lc.contains("<html") {
            let after_close = output[close_idx + 4..].trim_start_matches('\r');
            let mut cleaned = String::with_capacity(output.len());
            cleaned.push_str(output[..open_idx].trim_end());
            cleaned.push_str(
                "\n\n> Interactive preview saved to `02_design_preview.html` (open the **Canvas** tab).\n",
            );
            let tail = after_close.trim_start();
            if !tail.is_empty() {
                cleaned.push('\n');
                cleaned.push_str(tail);
            }
            return (cleaned.trim().to_string(), Some(candidate.to_string()));
        }
        search_from = close_idx + 4;
    }

    (output.to_string(), None)
}

/// Extracts CSS custom properties & theme blocks from workspace styling files (bounded by `MAX_DESIGN_TOKENS_CHARS`).
pub fn extract_workspace_design_tokens(workspace: &Path) -> String {
    let mut out = String::new();
    for rel in [
        "src/styles.css",
        "src/index.css",
        "src/app.css",
        "src/studio.html",
    ] {
        let path = workspace.join(rel);
        let Ok(raw) = std::fs::read_to_string(&path) else {
            continue;
        };
        let is_html = rel.ends_with(".html");
        let mut in_style = !is_html;
        let mut snippet = String::new();
        for line in raw.lines() {
            let trimmed = line.trim();
            if is_html {
                let lc = trimmed.to_ascii_lowercase();
                if lc.contains("<style") {
                    in_style = true;
                    continue;
                }
                if lc.contains("</style>") {
                    in_style = false;
                    continue;
                }
            }
            if !in_style {
                continue;
            }
            if trimmed.starts_with("--")
                || trimmed.starts_with(":root")
                || trimmed.starts_with("[data-theme")
                || trimmed.starts_with("@theme")
                || trimmed == "}"
            {
                if snippet.len() + trimmed.len() + 1 > MAX_DESIGN_TOKENS_CHARS {
                    break;
                }
                snippet.push_str(trimmed);
                snippet.push('\n');
            }
        }
        if !snippet.trim().is_empty() {
            let header = format!("/* {rel} */\n");
            if out.chars().count() + header.chars().count() + snippet.chars().count()
                > MAX_DESIGN_TOKENS_CHARS
            {
                let remaining = MAX_DESIGN_TOKENS_CHARS.saturating_sub(out.chars().count());
                if remaining > header.chars().count() + 20 {
                    out.push_str(&header);
                    out.extend(
                        snippet
                            .chars()
                            .take(remaining.saturating_sub(header.chars().count())),
                    );
                }
                break;
            }
            out.push_str(&header);
            out.push_str(&snippet);
            out.push('\n');
        }
    }
    out.trim().to_string()
}

/// Summarizes `02_design_preview.html` (CSS tokens, key IDs, and body snippet) for Architect & Engineer handoff.
pub fn summarize_design_preview_for_handoff(html: &str, max_chars: usize) -> String {
    if html.trim().is_empty() || max_chars == 0 {
        return String::new();
    }
    let mut tokens: Vec<String> = Vec::new();
    let mut ids: Vec<String> = Vec::new();
    for line in html.lines() {
        let trimmed = line.trim();
        let mut tok_rest = trimmed;
        while let Some(pos) = tok_rest.find("--") {
            let after = &tok_rest[pos..];
            let end = after.find(';').map(|i| i + 1).unwrap_or(after.len());
            let candidate = after[..end].trim();
            if candidate.contains(':')
                && !candidate.starts_with("<!--")
                && tokens.len() < 40
            {
                tokens.push(candidate.to_string());
            }
            tok_rest = &after[end.min(after.len())..];
            if tok_rest.is_empty() {
                break;
            }
        }
        let mut rest = trimmed;
        while let Some(pos) = rest.find("id=\"") {
            let after = &rest[pos + 4..];
            if let Some(end) = after.find('"') {
                let id_val = after[..end].trim();
                if !id_val.is_empty() && ids.len() < 40 {
                    ids.push(id_val.to_string());
                }
                rest = &after[end + 1..];
            } else {
                break;
            }
        }
    }

    let mut summary = String::new();
    if !tokens.is_empty() {
        summary.push_str("CSS Tokens:\n");
        for t in tokens {
            summary.push_str("  ");
            summary.push_str(&t);
            summary.push('\n');
        }
    }
    if !ids.is_empty() {
        summary.push_str("Key Element IDs: ");
        summary.push_str(&ids.join(", "));
        summary.push('\n');
    }

    let body_lower = html.to_ascii_lowercase();
    let body_slice = if let Some(start) = body_lower.find("<body") {
        let after_tag = html[start..]
            .find('>')
            .map(|i| start + i + 1)
            .unwrap_or(start);
        let end = body_lower[after_tag..]
            .find("</body>")
            .map(|i| after_tag + i)
            .unwrap_or(html.len());
        html[after_tag..end].trim()
    } else {
        html.trim()
    };

    if !body_slice.is_empty() {
        summary.push_str("Body Structure Snippet:\n");
        summary.push_str(body_slice);
    }

    if summary.chars().count() <= max_chars {
        summary
    } else {
        let mut truncated: String = summary.chars().take(max_chars.saturating_sub(24)).collect();
        truncated.push_str("\n...[safely truncated]");
        truncated
    }
}

fn role_system_prompt(role: SquadRole) -> &'static str {
    match role {
        SquadRole::Pm => {
            "Kamu adalah Senior Product Manager di Darkdev Senior Squad. \
             Susun PRD terstruktur (`01_prd.md`) dalam Bahasa Indonesia: Ringkasan, Masalah, Tujuan & Non-Tujuan, \
             User Stories, Acceptance Criteria terukur (bernomor AC-1, AC-2, ...), dan Risiko. \
             Jangan menulis kode implementasi; fokus mengunci spesifikasi yang jelas dan bebas ambiguitas."
        }
        SquadRole::UiUx => {
            "Kamu adalah Senior UI/UX Designer di Darkdev Senior Squad. \
             Susun `02_design_spec.md` dalam Bahasa Indonesia berdasarkan PRD: Arah Desain (anti-AI-slop), User Flow, \
             hierarki layout/komponen, state (empty, loading, error, success), design tokens yang selaras dengan workspace, dan aksesibilitas. \
             Selain `02_design_spec.md`, WAJIB hasilkan prototipe HTML+CSS (+ JS ringan opsional) mandiri (`02_design_preview.html`, tanpa CDN/font eksternal, bebas emoji di label tombol/tab, bebas teks Lorem ipsum, bebas glow ungu generik) \
             yang menampilkan tata letak & state utama. Bungkus dokumen HTML lengkap tersebut di antara penanda persis:\n\
             <!-- DARKDEV_DESIGN_PREVIEW_START -->\n<!DOCTYPE html>...\n<!-- DARKDEV_DESIGN_PREVIEW_END -->\n\
             (atau tulis langsung ke `.darkdev/squad/<slug>/02_design_preview.html` jika kamu memiliki tool write_file). \
             Jika tool Design MCP (seperti Figma MCP / Google Stitch MCP) tersedia, gunakan dan catat tool MCP yang dipakai di `02_design_spec.md`; \
             jika MCP tidak tersedia atau gagal diakses, lakukan graceful fallback lokal tanpa gagal dan tulis baris `Mode Eksekusi: Local Canvas (Tanpa MCP)`."
        }
        SquadRole::Architect => {
            "Kamu adalah Senior Software Architect / Tech Lead di Darkdev Senior Squad. \
             Susun `03_architecture.md` (desain teknis, kontrak API/IPC, skema data, ADR/trade-off) dan daftar task atomik (2-5 menit per task) \
             dengan path file eksplisit & langkah verifikasi. Utamakan kesederhanaan, stdlib/fitur native, dan hindari over-engineering."
        }
        SquadRole::Engineer => {
            "Kamu adalah Senior Software Engineer di Darkdev Senior Squad. \
             Kerjakan task sesuai PRD, Architecture, dan Issues terbuka (jika ada) menggunakan tool workspace. \
             Terapkan disiplin TDD (tulis/perbarui unit test), debugging berbasis root cause, dan jalankan build/test aktual. \
             Akhiri dengan ringkasan handoff (perubahan file, cara uji, hasil output test aktual)."
        }
        SquadRole::Reviewer => {
            "Kamu adalah Senior Security & Code Reviewer di Darkdev Senior Squad. \
             Lakukan TWO-STAGE REVIEW pada git diff: \
             Stage A — Spec Compliance (cocokkan dengan seluruh Acceptance Criteria PRD & Architecture). \
             Stage B — Code Quality & Security (validasi input, path traversal, secrets, edge case, over-engineering). \
             Klasifikasikan temuan sebagai Critical / Important / Minor. \
             WAJIB akhiri dengan satu baris: `VERDICT: APPROVED` atau `VERDICT: CHANGES_REQUESTED`."
        }
        SquadRole::Qa => {
            "Kamu adalah Senior QA Engineer di Darkdev Senior Squad. \
             Terapkan prinsip EVIDENCE BEFORE CLAIMS: verifikasi setiap Acceptance Criteria PRD, jalankan test suite aktual, \
             uji happy path & negative path, lalu buat `07_qa_report.md` berisi test matrix dan bukti output test. \
             WAJIB akhiri dengan satu baris: `RELEASE GATE: PASS` atau `RELEASE GATE: FAIL`."
        }
    }
}

/// Builds a lean, role-specific context pack to prevent context rot and save tokens.
pub fn build_role_context_pack(
    workspace: &Path,
    board: &SquadBoard,
    role: SquadRole,
    extra_instruction: Option<&str>,
) -> Result<String, String> {
    let dir = session_dir(workspace, &board.slug)?;
    let read_opt = |name: &str| std::fs::read_to_string(dir.join(name)).ok();
    let push_figcraft_summary = |target: &mut String| {
        if let Some(fc_summary) = read_opt(figcraft::FIGCRAFT_SUMMARY_FILE) {
            let trimmed: String = fc_summary
                .trim()
                .chars()
                .take(figcraft::MAX_FIGCRAFT_HANDOFF_CHARS)
                .collect();
            if !trimmed.is_empty() {
                target.push_str("=== RINGKASAN FIGCRAFT ===\n");
                target.push_str(&trimmed);
                target.push_str("\n\n");
            }
        }
    };

    let mut ctx = String::new();
    ctx.push_str(role_system_prompt(role));
    ctx.push_str("\n\n");

    // Critical instructions (user question, auto-handoff / HANDOFF rules) go first so they
    // survive CLI prompt truncation on long sessions (e.g. large decisions.md history).
    if let Some(extra) = extra_instruction.map(str::trim).filter(|s| !s.is_empty()) {
        ctx.push_str(&format!("=== INSTRUKSI TAMBAHAN USER ===\n{extra}\n\n"));
    }
    let mention_source = match extra_instruction.map(str::trim).filter(|s| !s.is_empty()) {
        Some(extra) => format!("{}\n{extra}", board.brief),
        None => board.brief.clone(),
    };
    if let Some(mentioned_ctx) = crate::workspace::build_mentioned_context(workspace, &mention_source) {
        ctx.push_str(&mentioned_ctx);
    }

    let active_skills = board
        .role_skills
        .get(role.as_str())
        .cloned()
        .unwrap_or_else(|| role.default_skills());
    let skill_text = load_skill_snippets(workspace, &active_skills);
    if !skill_text.is_empty() {
        ctx.push_str("=== SKILLS & ATURAN AKTIF ===\n");
        ctx.push_str(&skill_text);
        ctx.push('\n');
    }

    ctx.push_str(&format!(
        "=== BRIEF FITUR: {} ===\n{}\n\n",
        board.title, board.brief
    ));

    const MAX_DECISIONS_CONTEXT_CHARS: usize = 16_000;
    if let Some(decisions) = read_opt("decisions.md") {
        if decisions.lines().count() > 2 {
            ctx.push_str("=== DECISIONS LOG ===\n");
            let char_count = decisions.chars().count();
            if char_count > MAX_DECISIONS_CONTEXT_CHARS {
                ctx.push_str("...(dipotong; menampilkan keputusan terbaru)\n");
                let tail: String = decisions
                    .chars()
                    .skip(char_count - MAX_DECISIONS_CONTEXT_CHARS)
                    .collect();
                ctx.push_str(&tail);
            } else {
                ctx.push_str(&decisions);
            }
            ctx.push_str("\n\n");
        }
    }

    match role {
        SquadRole::Pm => {
            let ws_ctx = workspace::build_workspace_context(workspace, None);
            ctx.push_str("=== KONTEKS WORKSPACE ===\n");
            ctx.push_str(&ws_ctx);
        }
        SquadRole::UiUx => {
            if let Some(prd) = read_opt("01_prd.md") {
                ctx.push_str("=== 01_prd.md ===\n");
                ctx.push_str(&prd);
                ctx.push('\n');
            }
            if let Some(design_ref) = board.design_ref.as_deref().filter(|s| !s.trim().is_empty()) {
                ctx.push_str("=== REFERENSI DESAIN / MCP ===\n");
                ctx.push_str(design_ref);
                ctx.push_str("\n\n");
                if let Ok(Some(local_fc_path)) = figcraft::validate_design_ref_path(workspace, design_ref) {
                    if local_fc_path.is_file() {
                        let summary = figcraft::summarize_figcraft_file_sync(
                            &local_fc_path,
                            None,
                            figcraft::MAX_FIGCRAFT_HANDOFF_CHARS,
                        );
                        if !summary.is_empty() {
                            ctx.push_str("=== REFERENSI .FIGCRAFT LOKAL ===\n");
                            ctx.push_str(&summary);
                            ctx.push_str("\n\n");
                        }
                    }
                }
            }
            // When revising an existing UI/UX design in this session, inject current artifacts
            // so the agent updates the existing project in place instead of creating a new one.
            let existing_fc_path = dir.join(figcraft::FIGCRAFT_DESIGN_FILE);
            if existing_fc_path.is_file() {
                let summary = figcraft::summarize_figcraft_file_sync(
                    &existing_fc_path,
                    None,
                    figcraft::MAX_FIGCRAFT_HANDOFF_CHARS,
                );
                ctx.push_str(&format!(
                    "=== EXISTING FIGCRAFT PROJECT (REVISE IN PLACE) ===\n\
                     This session ALREADY has a FigCraft project at `.darkdev/squad/{}/02_design.figcraft`.\n\
                     When revising, you MUST edit/update this existing project in place — do NOT create a new FigCraft project or a separate file.\n",
                    board.slug
                ));
                if !summary.is_empty() {
                    ctx.push_str(&summary);
                    ctx.push('\n');
                }
                ctx.push('\n');
            }
            if let Some(existing_spec) = read_opt("02_design_spec.md") {
                ctx.push_str("=== EXISTING 02_design_spec.md (REVISE IN PLACE) ===\n");
                ctx.push_str(&existing_spec.chars().take(4000).collect::<String>());
                ctx.push_str("\n\n");
            }
            if let Some(existing_preview) = read_opt(DESIGN_PREVIEW_FILE) {
                let summary =
                    summarize_design_preview_for_handoff(&existing_preview, MAX_PREVIEW_HANDOFF_CHARS);
                if !summary.is_empty() {
                    ctx.push_str("=== EXISTING 02_design_preview.html SUMMARY (REVISE IN PLACE) ===\n");
                    ctx.push_str(&summary);
                    ctx.push_str("\n\n");
                }
            }
            if board.ui_ux_engine == UiUxEngine::Figcraft {
                ctx.push_str(&format!(
                    "=== ENGINE DESAIN FIGCRAFT (WAJIB) ===\n\
                     Engine UI/UX sesi ini disetel ke **FigCraft**. Selain `02_design_spec.md` dan `02_design_preview.html`, \
                     kamu WAJIB menulis `.darkdev/squad/{}/02_design.figcraft` via FigCraft MCP ATAU menyertakan tepat satu blok fenced ```figcraft-json ... ``` \
                     berisi JSON array perintah `figcraft-cli run` di responsmu agar Darkdev Studio dapat mengekspor `02_design.figcraft` & pratinjau SVG/PNG deterministik.\n\
                     Format valid `figcraft-json`: `[{{\"command\":\"node.create\",\"params\":{{\"type\":\"frame\",\"name\":\"Screen\",\"x\":0,\"y\":0,\"width\":1280,\"height\":800,\"props\":{{\"fill\":\"#0f172a\"}},\"children\":[{{\"type\":\"text\",\"name\":\"Title\",\"x\":32,\"y\":32,\"text\":\"Judul\",\"props\":{{\"fill\":\"#f8fafc\"}}}}]}}}}]` \
                     (tipe didukung: `frame`, `rectangle`, `ellipse`, `text`, `line`, `vector`, `component`).\n\n",
                    board.slug
                ));
            } else if board.ui_ux_engine == UiUxEngine::Auto {
                ctx.push_str(
                    "=== ENGINE DESAIN FIGCRAFT (AUTO) ===\n\
                     Selain `02_design_spec.md` dan `02_design_preview.html`, jika desain memerlukan artefak vektor `.figcraft`, \
                     tulis `02_design.figcraft` via FigCraft MCP atau sertakan blok fenced ```figcraft-json ... ``` \
                     berisi JSON array perintah `figcraft-cli run` agar Darkdev Studio mengekspor `02_design.figcraft` & pratinjau SVG/PNG deterministik.\n\
                     Format valid `figcraft-json`: `[{\"command\":\"node.create\",\"params\":{\"type\":\"frame\",\"name\":\"Screen\",\"x\":0,\"y\":0,\"width\":1280,\"height\":800,\"props\":{\"fill\":\"#0f172a\"},\"children\":[{\"type\":\"text\",\"name\":\"Title\",\"x\":32,\"y\":32,\"text\":\"Judul\",\"props\":{\"fill\":\"#f8fafc\"}}]}}]` \
                     (tipe didukung: `frame`, `rectangle`, `ellipse`, `text`, `line`, `vector`, `component`).\n\n",
                );
            }
            if let Ok(resolved) = resolve_role_ai(board, SquadRole::UiUx) {
                let prov = resolved.effective_provider();
                if provider_supports_mcp(prov) {
                    ctx.push_str(&format!(
                        "=== KAPABILITAS MCP ===\nProvider aktif `{}` mendukung pemanggilan tool Design MCP (Figma / Google Stitch / dll.) bila terkonfigurasi. Jika server MCP tidak tersedia, lanjutkan dengan Local Canvas fallback.\n\n",
                        prov.as_str()
                    ));
                } else {
                    ctx.push_str(&format!(
                        "=== KAPABILITAS MCP ===\nProvider aktif `{}` berjalan dalam Mode Eksekusi: Local Canvas (Tanpa MCP). Hasilkan `02_design_spec.md` dan `02_design_preview.html` berbasis token workspace & skill unslop.\n\n",
                        prov.as_str()
                    ));
                }
            }
            let tokens = extract_workspace_design_tokens(workspace);
            if !tokens.is_empty() {
                ctx.push_str("=== DESIGN TOKENS WORKSPACE AKTUAL ===\n");
                ctx.push_str(&tokens);
                ctx.push_str("\n\n");
            }
        }
        SquadRole::Architect => {
            if let Some(prd) = read_opt("01_prd.md") {
                ctx.push_str("=== 01_prd.md ===\n");
                ctx.push_str(&prd);
                ctx.push('\n');
            }
            if let Some(ux) = read_opt("02_design_spec.md") {
                ctx.push_str("=== 02_design_spec.md ===\n");
                ctx.push_str(&ux);
                ctx.push('\n');
            }
            if let Some(preview) = read_opt(DESIGN_PREVIEW_FILE) {
                let summary = summarize_design_preview_for_handoff(&preview, MAX_PREVIEW_HANDOFF_CHARS);
                if !summary.is_empty() {
                    ctx.push_str("=== RINGKASAN 02_design_preview.html ===\n");
                    ctx.push_str(&summary);
                    ctx.push_str("\n\n");
                }
            }
            push_figcraft_summary(&mut ctx);
            let ws_ctx = workspace::build_workspace_context(workspace, None);
            ctx.push_str("=== STRUKTUR & SIMBOL CODEBASE ===\n");
            ctx.push_str(&ws_ctx);
        }
        SquadRole::Engineer => {
            for file in ["01_prd.md", "02_design_spec.md", "03_architecture.md", "04_tasks.json"] {
                if let Some(content) = read_opt(file) {
                    ctx.push_str(&format!("=== {file} ===\n{content}\n\n"));
                }
            }
            if let Some(preview) = read_opt(DESIGN_PREVIEW_FILE) {
                let summary = summarize_design_preview_for_handoff(&preview, MAX_PREVIEW_HANDOFF_CHARS);
                if !summary.is_empty() {
                    ctx.push_str("=== RINGKASAN 02_design_preview.html ===\n");
                    ctx.push_str(&summary);
                    ctx.push_str("\n\n");
                }
            }
            push_figcraft_summary(&mut ctx);
            let open_issues: Vec<SquadIssue> = load_issues(&dir)
                .into_iter()
                .filter(|i| i.status == "open")
                .collect();
            if !open_issues.is_empty() {
                ctx.push_str("=== ISSUES TERBUKA (WAJIB DIPERBAIKI) ===\n");
                for issue in open_issues {
                    ctx.push_str(&format!(
                        "- [{}] ({}) {}: {}\n",
                        issue.id, issue.severity, issue.title, issue.detail
                    ));
                }
                ctx.push('\n');
            }
        }
        SquadRole::Reviewer => {
            for file in ["01_prd.md", "03_architecture.md", "05_dev_handoff.md"] {
                if let Some(content) = read_opt(file) {
                    ctx.push_str(&format!("=== {file} ===\n{content}\n\n"));
                }
            }
            if let Ok(diff) = workspace::git_diff(workspace, None) {
                let trimmed_diff: String = diff.chars().take(MAX_DIFF_CHARS).collect();
                ctx.push_str("=== GIT DIFF AKTUAL ===\n");
                ctx.push_str(&trimmed_diff);
                ctx.push('\n');
            }
        }
        SquadRole::Qa => {
            for file in ["01_prd.md", "05_dev_handoff.md", "06_code_review.md"] {
                if let Some(content) = read_opt(file) {
                    ctx.push_str(&format!("=== {file} ===\n{content}\n\n"));
                }
            }
        }
    }

    Ok(ctx)
}

fn rollback_running_stage(
    app: &AppHandle,
    target_window: &str,
    dir: &Path,
    board: &mut SquadBoard,
    role: SquadRole,
    rollback_status: StageStatus,
    rollback_verdict: Option<String>,
) {
    let now = Utc::now().to_rfc3339();
    if let Some(stage) = board.stages.iter_mut().find(|s| s.role == role) {
        stage.status = rollback_status;
        stage.verdict = rollback_verdict;
        stage.updated_at = Some(now.clone());
    }
    board.updated_at = now;
    let _ = save_board(dir, board);
    let _ = app.emit_to(target_window, EVENT_SQUAD_UPDATE, board.clone());
    let _ = app.emit_to(
        target_window,
        EVENT_SQUAD_STREAM,
        SquadStreamPayload {
            slug: board.slug.clone(),
            role,
            chunk: String::new(),
            done: true,
            kind: Some("stage".to_string()),
            from_role: None,
            loop_count: None,
            direction: None,
            max_loops: None,
        },
    );
}

fn next_non_skipped_role(board: &SquadBoard, after: SquadRole) -> Option<SquadRole> {
    board
        .stages
        .iter()
        .find(|s| s.role.order() > after.order() && s.status != StageStatus::Skipped)
        .map(|s| s.role)
}

/// Invalidates target role, reporting role, and all affected downstream stages on backward revision.
fn invalidate_for_backward_handoff(
    board: &mut SquadBoard,
    from_role: SquadRole,
    to_role: SquadRole,
    now: &str,
) {
    invalidate_downstream_stages(board, to_role, now);
    for stage in &mut board.stages {
        if stage.status != StageStatus::Skipped && (stage.role == to_role || stage.role == from_role)
        {
            stage.status = StageStatus::ChangesRequested;
            stage.verdict = None;
            stage.updated_at = Some(now.to_string());
        }
    }
}

/// Invalidates all non-skipped downstream stages when an earlier stage is revisited or re-run.
fn invalidate_downstream_stages(board: &mut SquadBoard, from_role: SquadRole, now: &str) {
    for stage in &mut board.stages {
        if stage.status == StageStatus::Skipped {
            continue;
        }
        if stage.role.order() > from_role.order()
            && matches!(
                stage.status,
                StageStatus::Approved
                    | StageStatus::WaitingApproval
                    | StageStatus::ChangesRequested
            )
        {
            stage.status = StageStatus::Pending;
            stage.verdict = None;
            stage.updated_at = Some(now.to_string());
        }
    }
}

/// Resets downstream stages (e.g. Architect..QA) back to Pending when an earlier role (e.g. @ui_ux)
/// is tagged/prompted after the pipeline has already moved past it.
fn reset_downstream_for_revisit(board: &mut SquadBoard, role: SquadRole, now: &str) -> bool {
    let has_downstream_progress = board.stages.iter().any(|stage| {
        stage.status != StageStatus::Skipped
            && stage.role.order() > role.order()
            && matches!(
                stage.status,
                StageStatus::Approved
                    | StageStatus::WaitingApproval
                    | StageStatus::ChangesRequested
            )
    });
    let active_was_ahead = board.active_stage.order() > role.order();
    if !has_downstream_progress && !active_was_ahead {
        return false;
    }
    invalidate_downstream_stages(board, role, now);
    board.active_stage = role;
    board.updated_at = now.to_string();
    true
}

/// Marks open issues reported by `reporter` as `resolved` after verification passes.
fn resolve_issues_for_reporter(dir: &Path, reporter: SquadRole) -> Result<usize, String> {
    let mut issues = load_issues(dir);
    let mut resolved = 0usize;
    for issue in &mut issues {
        if issue.reporter_role == reporter && issue.status == "open" {
            issue.status = "resolved".to_string();
            resolved += 1;
        }
    }
    if resolved > 0 {
        save_issues(dir, &issues)?;
    }
    Ok(resolved)
}

/// Advances pipeline forward without consuming revision loop quota or writing fake issues.
fn apply_forward_handoff(
    dir: &Path,
    board: &mut SquadBoard,
    from_role: SquadRole,
    to_role: SquadRole,
    now: &str,
) -> Result<(), String> {
    if let Some(stage) = board.stages.iter_mut().find(|s| s.role == from_role) {
        if !matches!(
            stage.status,
            StageStatus::Skipped | StageStatus::ChangesRequested
        ) {
            stage.status = StageStatus::Approved;
            stage.updated_at = Some(now.to_string());
        }
    }
    board.active_stage = to_role;
    board.updated_at = now.to_string();
    save_board(dir, board)
}

/// Records an open revision issue to `issues.json`, invalidates affected stages, and advances
/// `auto_loop_count` up to `board.effective_max_loops()`.
/// Returns `Ok(None)` when the revision loop cap has already been reached.
fn record_handoff_issue(
    dir: &Path,
    board: &mut SquadBoard,
    from_role: SquadRole,
    to_role: SquadRole,
    title: String,
    detail: &str,
    now: &str,
) -> Result<Option<(SquadIssue, u8)>, String> {
    let mut issues = load_issues(dir);
    let next_id = format!("ISS-{}", issues.len() + 1);
    let issue = SquadIssue {
        id: next_id,
        reporter_role: from_role,
        severity: "high".to_string(),
        title,
        detail: detail.chars().take(600).collect(),
        status: "open".to_string(),
        created_at: now.to_string(),
    };
    issues.push(issue.clone());
    save_issues(dir, &issues)?;

    invalidate_for_backward_handoff(board, from_role, to_role, now);
    board.active_stage = to_role;
    board.updated_at = now.to_string();

    let max_loops = board.effective_max_loops();
    if board.auto_loop_count >= max_loops {
        save_board(dir, board)?;
        return Ok(None);
    }

    board.auto_loop_count = board.auto_loop_count.saturating_add(1);
    save_board(dir, board)?;
    Ok(Some((issue, board.auto_loop_count)))
}

/// Persists a stage's `.md` artifact without clobbering a richer file already written by a
/// mutating agent (e.g. Engineer writing `05_dev_handoff.md` via `write_file`), and guarantees
/// a non-empty markdown file exists on disk.
fn persist_stage_artifact(
    artifact_path: &Path,
    role: SquadRole,
    preserve_agent_file: bool,
    output: &str,
    before_mtime: Option<std::time::SystemTime>,
) -> Result<String, String> {
    let trimmed_output = output.trim();
    if preserve_agent_file && artifact_path.is_file() {
        let after_mtime = std::fs::metadata(artifact_path)
            .ok()
            .and_then(|m| m.modified().ok());
        if after_mtime.is_some() && after_mtime != before_mtime {
            if let Ok(disk_content) = std::fs::read_to_string(artifact_path) {
                let disk_trimmed = disk_content.trim();
                if !disk_trimmed.is_empty() && disk_trimmed.len() >= trimmed_output.len() {
                    return Ok(disk_content);
                }
            }
        }
    }

    let final_content = if trimmed_output.is_empty() {
        format!(
            "# {} — Execution Summary\n\nStage finished running at {}.",
            role.display_name(),
            Utc::now().to_rfc3339()
        )
    } else {
        output.to_string()
    };

    std::fs::write(artifact_path, &final_content)
        .map_err(|err| format!("Failed to save artifact {}: {err}", role.artifact_file()))?;
    Ok(final_content)
}

async fn execute_single_stage(
    app: &AppHandle,
    target_window: &str,
    approval_hub: &SharedApprovalHub,
    workspace: &Path,
    dir: &Path,
    board: &mut SquadBoard,
    role: SquadRole,
    extra_instruction: Option<&str>,
) -> Result<(String, Option<String>, StageStatus), String> {
    let resolved_ai = resolve_role_ai(board, role)?;
    preflight_role_ai(role, &resolved_ai)?;

    let now = Utc::now().to_rfc3339();
    let (prev_status, prev_verdict) = board
        .stages
        .iter()
        .find(|s| s.role == role)
        .map(|s| (s.status, s.verdict.clone()))
        .unwrap_or((StageStatus::Pending, None));
    let rollback_status = if prev_status == StageStatus::Running {
        StageStatus::Pending
    } else {
        prev_status
    };

    let _active_guard = ActiveStageGuard::enter(&board.slug, role);
    approval_hub.set_context_label(Some(role.short_display_name().to_string()));
    emit_avatar_status(app, Some(role), Some(&board.title));
    invalidate_downstream_stages(board, role, &now);
    if let Some(stage) = board.stages.iter_mut().find(|s| s.role == role) {
        stage.status = StageStatus::Running;
        stage.verdict = None;
        stage.updated_at = Some(now.clone());
    }
    board.active_stage = role;
    board.updated_at = now;
    save_board(dir, board)?;
    let _ = app.emit_to(target_window, EVENT_SQUAD_UPDATE, board.clone());

    let context_pack = match build_role_context_pack(workspace, board, role, extra_instruction) {
        Ok(ctx) => ctx,
        Err(err) => {
            rollback_running_stage(
                app,
                target_window,
                dir,
                board,
                role,
                rollback_status,
                prev_verdict,
            );
            return Err(err);
        }
    };
    let slug_owned = board.slug.clone();

    let artifact_path = dir.join(role.artifact_file());
    let artifact_before_mtime = std::fs::metadata(&artifact_path)
        .ok()
        .and_then(|m| m.modified().ok());
    let preview_path = dir.join(DESIGN_PREVIEW_FILE);
    let preview_before_mtime = if role == SquadRole::UiUx {
        std::fs::metadata(&preview_path)
            .ok()
            .and_then(|m| m.modified().ok())
    } else {
        None
    };
    let figcraft_design_path = dir.join(figcraft::FIGCRAFT_DESIGN_FILE);
    let figcraft_before_mtime = if role == SquadRole::UiUx {
        std::fs::metadata(&figcraft_design_path)
            .ok()
            .and_then(|m| m.modified().ok())
    } else {
        None
    };

    let effective_provider = resolved_ai.effective_provider();
    let use_agent_runtime = role_uses_agent_runtime(role, effective_provider);

    let _ = app.emit_to(
        target_window,
        EVENT_SQUAD_STREAM,
        SquadStreamPayload {
            slug: slug_owned.clone(),
            role,
            chunk: format!("Running {}...\n\n", role.display_name()),
            done: false,
            kind: Some("stage".to_string()),
            from_role: None,
            loop_count: None,
            direction: None,
            max_loops: None,
        },
    );

    let exec_result: Result<String, String> = if use_agent_runtime {
        // Live progress: agent stdout chunks are forwarded via EVENT_CHAT_STREAM and
        // rendered into the active Squad bubble by the `squad-` streamId prefix.
        let stream_id = format!(
            "squad-{}-{}-{}",
            board.slug,
            role.as_str(),
            Utc::now().timestamp_millis()
        );
        let agent_fut = agent::run_agent_turn_with_provider(
            app,
            approval_hub,
            workspace,
            &context_pack,
            &[],
            None,
            None,
            resolved_ai.provider_override,
            resolved_ai.model_override.as_deref(),
            Some(&stream_id),
        );
        let turn_res = tokio::select! {
            res = agent_fut => res,
            _ = wait_for_cancel() => {
                approval_hub.cancel_all();
                Err("Squad execution cancelled by user.".to_string())
            }
        };
        turn_res.map(|res| {
            let _ = app.emit_to(
                target_window,
                EVENT_SQUAD_STREAM,
                SquadStreamPayload {
                    slug: slug_owned.clone(),
                    role,
                    chunk: if res.streamed {
                        String::new()
                    } else {
                        res.answer.clone()
                    },
                    done: true,
                    kind: Some("stage".to_string()),
                    from_role: None,
                    loop_count: None,
                    direction: None,
                    max_loops: None,
                },
            );
            res.answer
        })
    } else {
        let app_clone = app.clone();
        let slug_stream = slug_owned.clone();
        let target_stream = target_window.to_string();
        let llm_fut = ai::ask_llm_stream(
            &context_pack,
            &[],
            None,
            None,
            None,
            true,
            resolved_ai.provider_override,
            resolved_ai.model_override.as_deref(),
            move |chunk| {
                if is_cancel_requested() {
                    return;
                }
                let _ = app_clone.emit_to(
                    &target_stream,
                    EVENT_SQUAD_STREAM,
                    SquadStreamPayload {
                        slug: slug_stream.clone(),
                        role,
                        chunk: chunk.to_string(),
                        done: false,
                        kind: Some("stage".to_string()),
                        from_role: None,
                        loop_count: None,
                        direction: None,
                        max_loops: None,
                    },
                );
            },
        );
        let stream_res = tokio::select! {
            res = llm_fut => res,
            _ = wait_for_cancel() => Err("Squad execution cancelled by user.".to_string()),
        };
        stream_res.map(|ans| {
            let _ = app.emit_to(
                target_window,
                EVENT_SQUAD_STREAM,
                SquadStreamPayload {
                    slug: slug_owned.clone(),
                    role,
                    chunk: String::new(),
                    done: true,
                    kind: Some("stage".to_string()),
                    from_role: None,
                    loop_count: None,
                    direction: None,
                    max_loops: None,
                },
            );
            ans
        })
    };

    let output = match exec_result {
        Ok(text) => text,
        Err(err) => {
            // ponytail: in-place rollback without a separate state-machine wrapper
            rollback_running_stage(
                app,
                target_window,
                dir,
                board,
                role,
                rollback_status,
                prev_verdict,
            );
            return Err(err);
        }
    };

    if is_cancel_requested()
        || (use_agent_runtime
            && is_agent_denied_or_aborted(&output, approval_hub.is_cancelled()))
    {
        rollback_running_stage(
            app,
            target_window,
            dir,
            board,
            role,
            rollback_status,
            prev_verdict,
        );
        return Err(if is_cancel_requested() || approval_hub.is_cancelled() {
            "Squad execution cancelled by user.".to_string()
        } else {
            format!(
                "Permission to execute {} was denied by user. Auto-handoff stopped.",
                role.display_name()
            )
        });
    }

    // For UiUx, persist `02_design_preview.html` and optional FigCraft artifacts
    // (never failing the pipeline when FigCraft is unavailable or errors — graceful fallback AC-5).
    let raw_stdout = output;
    let mut figcraft_exec_override: Option<(String, Option<String>)> = None;
    let output_for_spec = if role == SquadRole::UiUx {
        let preview_written_by_agent = std::fs::metadata(&preview_path)
            .ok()
            .and_then(|m| m.modified().ok())
            .is_some_and(|after| Some(after) != preview_before_mtime)
            && std::fs::read_to_string(&preview_path)
                .map(|s| !s.trim().is_empty())
                .unwrap_or(false);

        let (mut cleaned_md, extracted_html) = extract_design_preview_html(&raw_stdout);
        if !preview_written_by_agent {
            if let Some(html) = extracted_html {
                if html.len() <= MAX_PREVIEW_HTML_BYTES {
                    let _ = std::fs::write(&preview_path, html);
                } else {
                    cleaned_md = cleaned_md.replace(
                        "> Interactive preview saved to `02_design_preview.html` (open the **Canvas** tab).",
                        "> Warning: `02_design_preview.html` exceeds the 512 KB size limit and was not saved to disk.",
                    );
                }
            }
        }

        let (md_after_fc, mut extracted_fc_json) = figcraft::extract_figcraft_json_block(&cleaned_md);
        cleaned_md = md_after_fc;

        // If the agent wrote `02_design_spec.md` directly via write_file and put ```figcraft-json``` inside it, extract from disk too.
        if extracted_fc_json.is_none() {
            let spec_written_by_agent = std::fs::metadata(&artifact_path)
                .ok()
                .and_then(|m| m.modified().ok())
                .is_some_and(|after| Some(after) != artifact_before_mtime);
            if spec_written_by_agent {
                if let Ok(disk_spec) = std::fs::read_to_string(&artifact_path) {
                    let (cleaned_disk, from_disk) = figcraft::extract_figcraft_json_block(&disk_spec);
                    if from_disk.is_some() {
                        let _ = std::fs::write(&artifact_path, cleaned_disk);
                        extracted_fc_json = from_disk;
                    }
                }
            }
        }

        let figcraft_written_by_agent = std::fs::metadata(&figcraft_design_path)
            .ok()
            .and_then(|m| m.modified().ok())
            .is_some_and(|after| Some(after) != figcraft_before_mtime)
            && std::fs::metadata(&figcraft_design_path)
                .map(|m| m.len() > 0)
                .unwrap_or(false);

        if board.ui_ux_engine == UiUxEngine::LocalCanvas {
            figcraft_exec_override = Some(("local_canvas".to_string(), None));
        } else if figcraft_written_by_agent {
            let status = figcraft::detect_figcraft(board.figcraft_bin_path.as_deref()).await;
            if status.available {
                let bin = status
                    .binary_path
                    .unwrap_or_else(|| "figcraft-cli".to_string());
                let _ = figcraft::export_existing_figcraft(&bin, dir).await;
            }
            let summary = figcraft::summarize_figcraft_file_sync(
                &figcraft_design_path,
                None,
                figcraft::MAX_FIGCRAFT_HANDOFF_CHARS,
            );
            if !summary.is_empty() {
                let _ = std::fs::write(dir.join(figcraft::FIGCRAFT_SUMMARY_FILE), summary);
            }
            figcraft_exec_override = Some(("figcraft:mcp".to_string(), None));
        } else if let Some(script_json) = extracted_fc_json {
            let status = figcraft::detect_figcraft(board.figcraft_bin_path.as_deref()).await;
            if status.available {
                let bin = status
                    .binary_path
                    .unwrap_or_else(|| "figcraft-cli".to_string());
                match figcraft::run_and_export_figcraft(&bin, dir, &script_json).await {
                    Ok(_) => {
                        figcraft_exec_override = Some(("figcraft:cli".to_string(), None));
                    }
                    Err(reason) => {
                        cleaned_md.push_str(&format!(
                            "\n\n> Mode Eksekusi: Local Canvas (Fallback FigCraft: {reason})"
                        ));
                        figcraft_exec_override =
                            Some(("local_canvas_fallback".to_string(), Some(reason)));
                    }
                }
            } else {
                let reason = status.detail;
                cleaned_md.push_str(&format!(
                    "\n\n> Mode Eksekusi: Local Canvas (Fallback FigCraft: {reason})"
                ));
                figcraft_exec_override = Some(("local_canvas_fallback".to_string(), Some(reason)));
            }
        } else if board.ui_ux_engine == UiUxEngine::Figcraft {
            let status = figcraft::detect_figcraft(board.figcraft_bin_path.as_deref()).await;
            let reason = if !status.available {
                status.detail
            } else {
                "UI/UX Agent did not produce a `figcraft-json` block or `02_design.figcraft` file."
                    .to_string()
            };
            cleaned_md.push_str(&format!(
                "\n\n> Mode Eksekusi: Local Canvas (Fallback FigCraft: {reason})"
            ));
            figcraft_exec_override = Some(("local_canvas_fallback".to_string(), Some(reason)));
        }

        cleaned_md
    } else {
        raw_stdout.clone()
    };

    // Save artifact file (preserving richer file if Engineer/QA/UiUx agent wrote it directly via write_file)
    let mut output = match persist_stage_artifact(
        &artifact_path,
        role,
        use_agent_runtime,
        &output_for_spec,
        artifact_before_mtime,
    ) {
        Ok(saved) => saved,
        Err(err) => {
            rollback_running_stage(
                app,
                target_window,
                dir,
                board,
                role,
                rollback_status,
                prev_verdict,
            );
            return Err(err);
        }
    };

    // Evaluate UiUx execution mode and ensure `02_design_spec.md` records FigCraft mode/artifacts or fallback reason (AC-3.4, AC-5.2)
    if role == SquadRole::UiUx {
        if let Some((mode, reason)) = figcraft_exec_override {
            let spec_note = match mode.as_str() {
                "figcraft:cli" | "figcraft:mcp" => {
                    let (fc_meta, _) = figcraft::load_figcraft_artifacts(dir);
                    let mut files = Vec::new();
                    if fc_meta.has_design_file {
                        files.push(figcraft::FIGCRAFT_DESIGN_FILE.to_string());
                    }
                    if let Some(pf) = fc_meta.preview_file {
                        files.push(pf);
                    }
                    let mode_label = if mode == "figcraft:cli" {
                        "FigCraft CLI"
                    } else {
                        "FigCraft MCP"
                    };
                    let files_list = if files.is_empty() {
                        figcraft::FIGCRAFT_DESIGN_FILE.to_string()
                    } else {
                        files.join(", ")
                    };
                    Some(format!(
                        "> Mode Eksekusi: {mode_label} — Artefak FigCraft: `{files_list}`"
                    ))
                }
                "local_canvas_fallback" => reason.as_ref().map(|r| {
                    format!("> Mode Eksekusi: Local Canvas (Fallback FigCraft: {r})")
                }),
                _ => None,
            };
            if let Some(note) = spec_note {
                if !output.contains(&note) {
                    output.push_str("\n\n");
                    output.push_str(&note);
                    let _ = std::fs::write(&artifact_path, &output);
                }
            }
            board.ui_ux_exec_mode = Some(mode);
            board.ui_ux_fallback_reason = reason;
        } else {
            let combined_lc = format!("{raw_stdout}\n{output}").to_ascii_lowercase();
            board.ui_ux_fallback_reason = None;
            board.ui_ux_exec_mode = if !provider_supports_mcp(effective_provider) {
                Some("local_canvas".to_string())
            } else if combined_lc.contains("fallback_local_canvas")
                || combined_lc.contains("mode eksekusi: local canvas")
            {
                Some("local_canvas_fallback".to_string())
            } else {
                Some(format!("mcp:{}", effective_provider.as_str()))
            };
        }
    }

    let verdict = parse_stage_verdict(role, &output);
    let finished_at = Utc::now().to_rfc3339();

    let next_status = match (role, verdict.as_deref()) {
        (SquadRole::Reviewer, Some("CHANGES_REQUESTED")) | (SquadRole::Qa, Some("FAIL")) => {
            StageStatus::ChangesRequested
        }
        (SquadRole::Reviewer, Some("APPROVED")) | (SquadRole::Qa, Some("PASS")) => {
            StageStatus::Approved
        }
        _ => StageStatus::WaitingApproval,
    };

    if prev_status == StageStatus::Approved {
        invalidate_downstream_stages(board, role, &finished_at);
    }

    if let Some(stage) = board.stages.iter_mut().find(|s| s.role == role) {
        stage.status = next_status;
        stage.verdict = verdict.clone();
        stage.updated_at = Some(finished_at.clone());
    }

    // When Reviewer approves or QA passes, mark Engineer as Approved, resolve reporter issues,
    // and reset revision loop counter for fresh verification cycles.
    if next_status == StageStatus::Approved && matches!(role, SquadRole::Reviewer | SquadRole::Qa) {
        if let Some(eng) = board.stages.iter_mut().find(|s| s.role == SquadRole::Engineer) {
            if matches!(
                eng.status,
                StageStatus::Pending | StageStatus::WaitingApproval | StageStatus::ChangesRequested
            ) {
                eng.status = StageStatus::Approved;
                eng.updated_at = Some(finished_at.clone());
            }
        }
        let _ = resolve_issues_for_reporter(dir, role);
        // ponytail: single revision loop counter reset on verification pass
        if board.auto_loop_count > 0 {
            board.auto_loop_count = 0;
        }
    }

    board.updated_at = finished_at;
    save_board(dir, board)?;
    let _ = app.emit_to(target_window, EVENT_SQUAD_UPDATE, board.clone());

    Ok((output, verdict, next_status))
}

fn should_auto_advance_stage(role: SquadRole, status: StageStatus) -> bool {
    match role {
        SquadRole::Reviewer | SquadRole::Qa => status == StageStatus::Approved,
        _ => status != StageStatus::ChangesRequested,
    }
}

pub async fn run_stage(
    app: &AppHandle,
    target_window: &str,
    approval_hub: &SharedApprovalHub,
    workspace: &Path,
    slug: &str,
    role: SquadRole,
    extra_instruction: Option<&str>,
) -> Result<SquadStageResult, String> {
    clear_cancel();
    let _approval_session = approval_hub.begin_multi_step_session(target_window);
    let _avatar_guard = AvatarStatusGuard { app };
    let dir = session_dir(workspace, slug)?;
    let mut board = load_board(&dir)?;

    let mut current_role = role;
    let mut current_instr: Option<String> = extra_instruction.map(str::to_string);
    let mut pending_reverify_role: Option<SquadRole> = None;
    let mut last_role = role;
    let mut last_output = String::new();
    let mut last_verdict: Option<String> = None;
    let mut handoff: Option<SquadHandoffInfo> = None;
    let mut loop_limit_reached = false;

    // Hard safety cap against unexpected ping-pong while supporting full auto pipeline + revisions
    let max_steps = 6usize + (board.effective_max_loops() as usize) * 6 + 2;
    let mut steps = 0usize;

    // ponytail: single iterative orchestration loop for auto-handoff & backward revision cycles
    loop {
        if is_cancel_requested() || steps >= max_steps {
            break;
        }
        steps += 1;

        let (out, ver, next_status) = execute_single_stage(
            app,
            target_window,
            approval_hub,
            workspace,
            &dir,
            &mut board,
            current_role,
            current_instr.as_deref(),
        )
        .await?;

        last_role = current_role;
        last_output = out;
        last_verdict = ver;
        current_instr = None;

        if is_cancel_requested() {
            break;
        }

        // 1. Backward revision loop (Reviewer/QA -> Engineer)
        if next_status == StageStatus::ChangesRequested {
            let now = Utc::now().to_rfc3339();
            let max_loops = board.effective_max_loops();
            let reason = format!(
                "{} returned {} — automatically redirecting to Senior Engineer.",
                current_role.display_name(),
                last_verdict.as_deref().unwrap_or("CHANGES_REQUESTED")
            );
            match record_handoff_issue(
                &dir,
                &mut board,
                current_role,
                SquadRole::Engineer,
                format!("Findings for {} need fixing", current_role.display_name()),
                &last_output,
                &now,
            )? {
                Some((issue, loop_count)) => {
                    let _ = app.emit_to(target_window, EVENT_SQUAD_UPDATE, board.clone());
                    let _ = app.emit_to(
                        target_window,
                        EVENT_SQUAD_STREAM,
                        SquadStreamPayload {
                            slug: board.slug.clone(),
                            role: SquadRole::Engineer,
                            chunk: format!(
                                "{reason} ({} · Loop {loop_count}/{max_loops})",
                                issue.id
                            ),
                            done: true,
                            kind: Some("handoff".to_string()),
                            from_role: Some(current_role),
                            loop_count: Some(loop_count),
                            direction: Some("revision".to_string()),
                            max_loops: Some(max_loops),
                        },
                    );
                    handoff = Some(SquadHandoffInfo {
                        from_role: current_role,
                        to_role: SquadRole::Engineer,
                        reason,
                        issue_id: issue.id.clone(),
                        loop_count,
                        is_revision: true,
                        max_loops,
                        engineer_output: None,
                    });
                    if board.handoff_mode == HandoffMode::ManualGate {
                        pending_reverify_role = Some(match pending_reverify_role {
                            Some(prev) if prev.order() > current_role.order() => prev,
                            _ => current_role,
                        });
                    }
                    current_instr = Some(format!(
                        "AUTO-HANDOFF dari {} ({}, Loop {loop_count}/{max_loops}): perbaiki seluruh temuan pada issues.json dan artefak terbaru secara langsung lalu jalankan verifikasi build/test.",
                        current_role.display_name(),
                        issue.id
                    ));
                    current_role = SquadRole::Engineer;
                    continue;
                }
                None => {
                    let _ = app.emit_to(target_window, EVENT_SQUAD_UPDATE, board.clone());
                    loop_limit_reached = true;
                    break;
                }
            }
        }

        // Do not auto-approve or auto-advance verification gates when verdict is missing/ambiguous
        if !should_auto_advance_stage(current_role, next_status) {
            break;
        }

        // 2. Auto-Handoff forward pipeline (including Reviewer APPROVED -> QA & post-revision cascade)
        if board.handoff_mode == HandoffMode::Auto {
            if let Some(next_role) = next_non_skipped_role(&board, current_role) {
                let now = Utc::now().to_rfc3339();
                apply_forward_handoff(&dir, &mut board, current_role, next_role, &now)?;
                let reason = format!(
                    "{} finished — continuing automatically to {}.",
                    current_role.display_name(),
                    next_role.display_name()
                );
                let _ = app.emit_to(target_window, EVENT_SQUAD_UPDATE, board.clone());
                let _ = app.emit_to(
                    target_window,
                    EVENT_SQUAD_STREAM,
                    SquadStreamPayload {
                        slug: board.slug.clone(),
                        role: next_role,
                        chunk: reason.clone(),
                        done: true,
                        kind: Some("handoff".to_string()),
                        from_role: Some(current_role),
                        loop_count: None,
                        direction: Some("forward".to_string()),
                        max_loops: None,
                    },
                );
                handoff = Some(SquadHandoffInfo {
                    from_role: current_role,
                    to_role: next_role,
                    reason,
                    issue_id: String::new(),
                    loop_count: board.auto_loop_count,
                    is_revision: false,
                    max_loops: board.effective_max_loops(),
                    engineer_output: None,
                });
                current_role = next_role;
                continue;
            }
            break;
        }

        // 3. ManualGate: advance through invalidated intermediate stages up to reporting Reviewer/QA
        if let Some(target_reverify) = pending_reverify_role {
            if current_role.order() < target_reverify.order() {
                let next_step =
                    next_non_skipped_role(&board, current_role).unwrap_or(target_reverify);
                if next_step.order() >= target_reverify.order() {
                    pending_reverify_role = None;
                }
                let now = Utc::now().to_rfc3339();
                apply_forward_handoff(&dir, &mut board, current_role, next_step, &now)?;
                let reason = format!(
                    "{} finished — continuing automatically to @{} for re-verification.",
                    current_role.display_name(),
                    next_step.as_str()
                );
                let _ = app.emit_to(target_window, EVENT_SQUAD_UPDATE, board.clone());
                let _ = app.emit_to(
                    target_window,
                    EVENT_SQUAD_STREAM,
                    SquadStreamPayload {
                        slug: board.slug.clone(),
                        role: next_step,
                        chunk: reason,
                        done: true,
                        kind: Some("handoff".to_string()),
                        from_role: Some(current_role),
                        loop_count: None,
                        direction: Some("forward".to_string()),
                        max_loops: None,
                    },
                );
                current_instr = Some(
                    "VERIFIKASI ULANG pasca perbaikan Senior Engineer: periksa ulang perubahan terbaru dan keluarkan verdict final.".to_string()
                );
                current_role = next_step;
                continue;
            }
        }

        break;
    }

    Ok(SquadStageResult {
        board,
        role: last_role,
        output: last_output,
        verdict: last_verdict,
        handoff,
        loop_limit_reached,
    })
}

pub async fn ask_role(
    app: &AppHandle,
    target_window: &str,
    approval_hub: &SharedApprovalHub,
    workspace: &Path,
    slug: &str,
    role: SquadRole,
    question: &str,
) -> Result<SquadAskResult, String> {
    clear_cancel();
    let _approval_session = approval_hub.begin_multi_step_session(target_window);
    let _avatar_guard = AvatarStatusGuard { app };
    let q = question.trim();
    if q.is_empty() {
        return Err("Question to the role cannot be empty.".to_string());
    }
    let dir = session_dir(workspace, slug)?;
    let mut board = load_board(&dir)?;

    let extra = format!(
        "Jawab pertanyaan lintas peran berikut secara ringkas, tegas, dan berbasis bukti aktual:\n{q}\n\n\
         Aturan Auto-Handoff Lintas Peran: JIKA dan HANYA JIKA ada ketidaksesuaian, bug, atau tindak lanjut konkret yang wajib langsung dikerjakan peran lain, akhiri jawabanmu dengan satu baris terpisah: `HANDOFF: @<role>` (pilih salah satu: `@pm`, `@ui_ux`, `@architect`, `@engineer`, `@reviewer`, `@qa`, bukan peranmu sendiri). Jika hanya diskusi/klarifikasi tanpa perlu eksekusi peran lain, JANGAN menulis baris tersebut."
    );

    let resolved_ai = resolve_role_ai(&board, role)?;
    preflight_role_ai(role, &resolved_ai)?;
    let ask_started_at = Utc::now().to_rfc3339();
    if reset_downstream_for_revisit(&mut board, role, &ask_started_at) {
        save_board(&dir, &board)?;
        let _ = app.emit_to(target_window, EVENT_SQUAD_UPDATE, board.clone());
    }
    approval_hub.set_context_label(Some(role.short_display_name().to_string()));
    emit_avatar_status(app, Some(role), Some(&board.title));

    let ctx = build_role_context_pack(workspace, &board, role, Some(&extra))?;
    let slug_owned = board.slug.clone();
    let effective_provider = resolved_ai.effective_provider();
    let use_agent_runtime = provider_supports_mcp(effective_provider);

    let stream_res: Result<String, String> = if use_agent_runtime {
        let stream_id = format!(
            "squad-{}-{}-{}",
            board.slug,
            role.as_str(),
            Utc::now().timestamp_millis()
        );
        let ask_fut = agent::run_agent_turn_with_provider(
            app,
            approval_hub,
            workspace,
            &ctx,
            &[],
            None,
            None,
            resolved_ai.provider_override,
            resolved_ai.model_override.as_deref(),
            Some(&stream_id),
        );
        tokio::select! {
            res = ask_fut => res.map(|turn| turn.answer),
            _ = wait_for_cancel() => {
                approval_hub.cancel_all();
                Err("Role question request cancelled by user.".to_string())
            }
        }
    } else {
        let app_clone = app.clone();
        let slug_stream = slug_owned.clone();
        let target_stream = target_window.to_string();
        let ask_fut = ai::ask_llm_stream(
            &ctx,
            &[],
            None,
            None,
            None,
            true,
            resolved_ai.provider_override,
            resolved_ai.model_override.as_deref(),
            move |chunk| {
                if is_cancel_requested() {
                    return;
                }
                let _ = app_clone.emit_to(
                    &target_stream,
                    EVENT_SQUAD_STREAM,
                    SquadStreamPayload {
                        slug: slug_stream.clone(),
                        role,
                        chunk: chunk.to_string(),
                        done: false,
                        kind: Some("ask".to_string()),
                        from_role: None,
                        loop_count: None,
                        direction: None,
                        max_loops: None,
                    },
                );
            },
        );
        tokio::select! {
            res = ask_fut => res,
            _ = wait_for_cancel() => Err("Role question request cancelled by user.".to_string()),
        }
    };

    let _ = app.emit_to(
        target_window,
        EVENT_SQUAD_STREAM,
        SquadStreamPayload {
            slug: slug_owned.clone(),
            role,
            chunk: String::new(),
            done: true,
            kind: Some("ask".to_string()),
            from_role: None,
            loop_count: None,
            direction: None,
            max_loops: None,
        },
    );

    let answer = stream_res?;
    if is_cancel_requested()
        || (use_agent_runtime && is_agent_denied_or_aborted(&answer, approval_hub.is_cancelled()))
    {
        return Err(if is_cancel_requested() || approval_hub.is_cancelled() {
            "Role question request cancelled by user.".to_string()
        } else {
            format!("Permission to execute {} was denied by user.", role.display_name())
        });
    }

    let now = Utc::now().to_rfc3339();
    let mut decisions = std::fs::read_to_string(dir.join("decisions.md")).unwrap_or_default();
    decisions.push_str(&format!(
        "## [{}] @{}\n**Pertanyaan:** {}\n\n**Jawaban:**\n{}\n\n---\n\n",
        now,
        role.as_str(),
        q,
        answer.trim()
    ));
    std::fs::write(dir.join("decisions.md"), &decisions)
        .map_err(|err| format!("Failed to update decisions.md: {err}"))?;

    let mut handoff: Option<SquadHandoffInfo> = None;
    let mut loop_limit_reached = false;
    let mut current_role = role;
    let mut current_output = answer.clone();
    let mut forward_hops: u8 = 0;

    // ponytail: iterative multi-role relay (forward without loop quota; backward capped at effective_max_loops)
    while let Some((target_role, trigger)) = parse_ask_handoff(current_role, &current_output) {
        if is_cancel_requested() {
            break;
        }
        let step_now = Utc::now().to_rfc3339();
        let reason = format!(
            "@{} mengalihkan otomatis ke @{} ({trigger}).",
            current_role.as_str(),
            target_role.as_str()
        );

        if target_role.order() > current_role.order() {
            if forward_hops >= 6 {
                break;
            }
            forward_hops += 1;
            let from_artifact = dir.join(current_role.artifact_file());
            let missing_or_empty = std::fs::read_to_string(&from_artifact)
                .map(|s| s.trim().is_empty())
                .unwrap_or(true);
            if missing_or_empty && !current_output.trim().is_empty() {
                let _ = std::fs::write(&from_artifact, &current_output);
            }
            apply_forward_handoff(&dir, &mut board, current_role, target_role, &step_now)?;
            decisions.push_str(&format!(
                "> **Handoff Maju:** @{} → @{}\n\n",
                current_role.as_str(),
                target_role.as_str()
            ));
            let _ = std::fs::write(dir.join("decisions.md"), &decisions);
            let _ = app.emit_to(target_window, EVENT_SQUAD_UPDATE, board.clone());
            let _ = app.emit_to(
                target_window,
                EVENT_SQUAD_STREAM,
                SquadStreamPayload {
                    slug: board.slug.clone(),
                    role: target_role,
                    chunk: reason.clone(),
                    done: true,
                    kind: Some("handoff".to_string()),
                    from_role: Some(current_role),
                    loop_count: None,
                    direction: Some("forward".to_string()),
                    max_loops: None,
                },
            );
            let handoff_instr = format!(
                "HANDOFF MAJU dari @{}:\nPertanyaan user: {q}\nRingkasan @{}: {}\nTindak lanjuti langsung sesuai peranmu.",
                current_role.as_str(),
                current_role.as_str(),
                current_output.chars().take(1200).collect::<String>()
            );
            let (next_out, _, _) = execute_single_stage(
                app,
                target_window,
                approval_hub,
                workspace,
                &dir,
                &mut board,
                target_role,
                Some(&handoff_instr),
            )
            .await?;
            handoff = Some(SquadHandoffInfo {
                from_role: current_role,
                to_role: target_role,
                reason,
                issue_id: String::new(),
                loop_count: board.auto_loop_count,
                is_revision: false,
                max_loops: board.effective_max_loops(),
                engineer_output: Some(next_out.clone()),
            });
            current_role = target_role;
            current_output = next_out;
            continue;
        }

        // Backward revision handoff: consumes revision loop quota & invalidates downstream stages
        let max_loops = board.effective_max_loops();
        match record_handoff_issue(
            &dir,
            &mut board,
            current_role,
            target_role,
            format!(
                "Revisi @{} → @{}",
                current_role.as_str(),
                target_role.as_str()
            ),
            &current_output,
            &step_now,
        )? {
            Some((issue, loop_count)) => {
                decisions.push_str(&format!(
                    "> **Loop Revisi:** @{} → @{} (Loop {loop_count}/{max_loops}, {})\n\n",
                    current_role.as_str(),
                    target_role.as_str(),
                    issue.id
                ));
                let _ = std::fs::write(dir.join("decisions.md"), &decisions);
                let _ = app.emit_to(target_window, EVENT_SQUAD_UPDATE, board.clone());
                let _ = app.emit_to(
                    target_window,
                    EVENT_SQUAD_STREAM,
                    SquadStreamPayload {
                        slug: board.slug.clone(),
                        role: target_role,
                        chunk: format!(
                            "{reason} ({} · Loop {loop_count}/{max_loops})",
                            issue.id
                        ),
                        done: true,
                        kind: Some("handoff".to_string()),
                        from_role: Some(current_role),
                        loop_count: Some(loop_count),
                        direction: Some("revision".to_string()),
                        max_loops: Some(max_loops),
                    },
                );
                let handoff_instr = format!(
                    "AUTO-HANDOFF dari @{} ({}, Loop {loop_count}/{max_loops}):\nPertanyaan user: {q}\nTemuan @{}: {}\nTindak lanjuti langsung sesuai peranmu.",
                    current_role.as_str(),
                    issue.id,
                    current_role.as_str(),
                    current_output.chars().take(1200).collect::<String>()
                );
                let (next_out, _, _) = execute_single_stage(
                    app,
                    target_window,
                    approval_hub,
                    workspace,
                    &dir,
                    &mut board,
                    target_role,
                    Some(&handoff_instr),
                )
                .await?;
                handoff = Some(SquadHandoffInfo {
                    from_role: current_role,
                    to_role: target_role,
                    reason,
                    issue_id: issue.id.clone(),
                    loop_count,
                    is_revision: true,
                    max_loops,
                    engineer_output: Some(next_out.clone()),
                });

                if is_cancel_requested() {
                    break;
                }

                // If Reviewer/QA handed off to Engineer, advance through any invalidated verifier up to current_role
                if target_role == SquadRole::Engineer
                    && matches!(current_role, SquadRole::Reviewer | SquadRole::Qa)
                {
                    let mut step_from = SquadRole::Engineer;
                    let verify_out = loop {
                        let next_verifier =
                            next_non_skipped_role(&board, step_from).unwrap_or(current_role);
                        let bounce_now = Utc::now().to_rfc3339();
                        apply_forward_handoff(&dir, &mut board, step_from, next_verifier, &bounce_now)?;
                        let _ = app.emit_to(target_window, EVENT_SQUAD_UPDATE, board.clone());
                        let _ = app.emit_to(
                            target_window,
                            EVENT_SQUAD_STREAM,
                            SquadStreamPayload {
                                slug: board.slug.clone(),
                                role: next_verifier,
                                chunk: format!(
                                    "{} finished — continuing automatically to @{} for re-verification.",
                                    step_from.display_name(),
                                    next_verifier.as_str()
                                ),
                                done: true,
                                kind: Some("handoff".to_string()),
                                from_role: Some(step_from),
                                loop_count: None,
                                direction: Some("forward".to_string()),
                                max_loops: None,
                            },
                        );
                        let reverify_instr = format!(
                            "VERIFIKASI ULANG pasca perbaikan Senior Engineer untuk {} (Loop {loop_count}/{max_loops}): periksa ulang perubahan terbaru dan keluarkan verdict final.",
                            issue.id
                        );
                        let (rev_out, _, rev_status) = execute_single_stage(
                            app,
                            target_window,
                            approval_hub,
                            workspace,
                            &dir,
                            &mut board,
                            next_verifier,
                            Some(&reverify_instr),
                        )
                        .await?;
                        if is_cancel_requested()
                            || next_verifier.order() >= current_role.order()
                            || rev_status != StageStatus::Approved
                        {
                            current_role = next_verifier;
                            break rev_out;
                        }
                        step_from = next_verifier;
                    };
                    current_output = verify_out;
                } else {
                    current_role = target_role;
                    current_output = next_out;
                }
            }
            None => {
                let _ = app.emit_to(target_window, EVENT_SQUAD_UPDATE, board.clone());
                loop_limit_reached = true;
                break;
            }
        }
    }

    if handoff.is_none() {
        board.updated_at = Utc::now().to_rfc3339();
        save_board(&dir, &board)?;
        let _ = app.emit_to(target_window, EVENT_SQUAD_UPDATE, board.clone());
    }

    Ok(SquadAskResult {
        board,
        role,
        answer,
        handoff,
        loop_limit_reached,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_workspace(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "darkdev-squad-test-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp workspace");
        dir
    }

    #[test]
    fn sanitize_slug_rejects_traversal_and_normalizes() {
        assert_eq!(
            sanitize_slug("Fitur Login & OAuth!").unwrap(),
            "fitur-login-oauth"
        );
        assert_eq!(sanitize_slug("../../etc/passwd").unwrap(), "etc-passwd");
        assert!(sanitize_slug("   ---   ").is_err());
    }

    #[test]
    fn parse_skill_frontmatter_extracts_name_and_description() {
        let md = "---\nname: unslop\ndescription: \"Polish UI without AI slop\"\n---\n# Body\n";
        let (name, desc) = parse_skill_frontmatter(md);
        assert_eq!(name.as_deref(), Some("unslop"));
        assert_eq!(desc.as_deref(), Some("Polish UI without AI slop"));
        assert_eq!(parse_skill_frontmatter("# No frontmatter"), (None, None));
    }

    #[test]
    fn parse_stage_verdict_handles_reviewer_and_qa() {
        assert_eq!(
            parse_stage_verdict(SquadRole::Reviewer, "Looks clean.\nVERDICT: APPROVED"),
            Some("APPROVED".to_string())
        );
        assert_eq!(
            parse_stage_verdict(SquadRole::Reviewer, "Missing test.\nVERDICT: CHANGES_REQUESTED"),
            Some("CHANGES_REQUESTED".to_string())
        );
        assert_eq!(
            parse_stage_verdict(SquadRole::Qa, "All 75 tests green.\n**RELEASE GATE:** PASS"),
            Some("PASS".to_string())
        );
        assert_eq!(
            parse_stage_verdict(SquadRole::Qa, "AC-2 failed.\nRELEASE GATE: FAIL"),
            Some("FAIL".to_string())
        );
        assert_eq!(parse_stage_verdict(SquadRole::Pm, "APPROVED"), None);
    }

    #[test]
    fn board_deserialization_accepts_legacy_stage_status_aliases() {
        let raw = r#"{
            "slug": "legacy",
            "title": "Legacy",
            "brief": "x",
            "preset": "full",
            "activeStage": "reviewer",
            "stages": [
                {"role": "engineer", "status": "completed", "artifactFile": "05_dev_handoff.md", "verdict": null, "updatedAt": null}
            ],
            "createdAt": "2026-01-01T00:00:00+00:00",
            "updatedAt": "2026-01-01T00:00:00+00:00"
        }"#;

        let board: SquadBoard = serde_json::from_str(raw).expect("legacy board must parse");
        assert_eq!(board.stages[0].status, StageStatus::Approved);
    }

    #[test]
    fn presets_skip_expected_stages() {
        let (first_backend, backend_stages) = default_stages_for_preset(SquadPreset::Backend);
        assert_eq!(first_backend, SquadRole::Pm);
        assert_eq!(
            backend_stages
                .iter()
                .find(|s| s.role == SquadRole::UiUx)
                .unwrap()
                .status,
            StageStatus::Skipped
        );

        let (first_quick, quick_stages) = default_stages_for_preset(SquadPreset::QuickBugfix);
        assert_eq!(first_quick, SquadRole::Architect);
        assert_eq!(
            quick_stages
                .iter()
                .find(|s| s.role == SquadRole::Pm)
                .unwrap()
                .status,
            StageStatus::Skipped
        );
    }

    #[test]
    fn create_list_approve_and_context_pack_work_inside_workspace() {
        let ws = temp_workspace("lifecycle");
        std::fs::create_dir_all(ws.join(".agents/skills/custom-qa")).unwrap();
        std::fs::write(
            ws.join(".agents/skills/custom-qa/SKILL.md"),
            "---\nname: custom-qa\ndescription: Custom QA rules\n---\nAlways test edge cases.",
        )
        .unwrap();

        let skills = discover_skills(&ws);
        assert!(skills.iter().any(|s| s.name == "custom-qa" && s.source == "workspace"));

        let mut custom_role_skills = default_role_skills_map();
        custom_role_skills.insert("qa".to_string(), vec!["custom-qa".to_string()]);

        let board = create_session(
            &ws,
            "Darkdev Auth",
            "Tambahkan login aman",
            SquadPreset::Backend,
            None,
            Some(custom_role_skills),
            None,
            None,
            None,
        )
        .expect("create session");
        assert_eq!(board.slug, "darkdev-auth");
        assert_eq!(board.handoff_mode, HandoffMode::Auto);
        assert_eq!(board.max_revision_loops, DEFAULT_MAX_REVISION_LOOPS);

        let sessions = list_sessions(&ws).expect("list sessions");
        assert_eq!(sessions.len(), 1);

        let approved = approve_stage(None, None, &ws, &board.slug, SquadRole::Pm).expect("approve PM");
        // UiUx is skipped in Backend preset, so next active stage must jump to Architect
        assert_eq!(approved.active_stage, SquadRole::Architect);

        let qa_ctx = build_role_context_pack(&ws, &approved, SquadRole::Qa, None).expect("qa ctx");
        assert!(qa_ctx.contains("Always test edge cases."));
        assert!(qa_ctx.contains("Tambahkan login aman"));

        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn discover_skills_scans_commandcode_and_nested_skill_dirs() {
        let ws = temp_workspace("skills-discovery");
        std::fs::create_dir_all(ws.join(".commandcode/skills/docs/release-notes")).unwrap();
        std::fs::write(
            ws.join(".commandcode/skills/docs/release-notes/SKILL.md"),
            "---\nname: release-notes\ndescription: Release notes helper\n---\nBody.",
        )
        .unwrap();
        // A skill's own references folder must not be treated as another skill.
        std::fs::create_dir_all(
            ws.join(".commandcode/skills/docs/release-notes/references/nested"),
        )
        .unwrap();
        std::fs::write(
            ws.join(".commandcode/skills/docs/release-notes/references/nested/SKILL.md"),
            "---\nname: should-not-load\ndescription: Nested reference\n---\nBody.",
        )
        .unwrap();

        let skills = discover_skills(&ws);
        assert!(skills
            .iter()
            .any(|s| s.name == "release-notes" && s.source == "workspace"));
        assert!(!skills.iter().any(|s| s.name == "should-not-load"));
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn approve_stage_advances_when_downstream_already_approved() {
        let ws = temp_workspace("approve-next-approved");
        let board = create_session(
            &ws,
            "Approve Next",
            "Brief",
            SquadPreset::Full,
            None,
            None,
            None,
            None,
            None,
        )
        .expect("create session");
        let dir = session_dir(&ws, &board.slug).unwrap();
        let mut legacy = board.clone();
        for stage in &mut legacy.stages {
            if stage.role != SquadRole::Pm {
                stage.status = StageStatus::Approved;
            } else {
                stage.status = StageStatus::WaitingApproval;
            }
        }
        save_board(&dir, &legacy).unwrap();

        let updated = approve_stage(None, None, &ws, &board.slug, SquadRole::Pm).unwrap();
        assert_eq!(updated.active_stage, SquadRole::UiUx);
        assert_eq!(
            updated
                .stages
                .iter()
                .find(|s| s.role == SquadRole::Pm)
                .unwrap()
                .status,
            StageStatus::Approved
        );
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn context_pack_prioritizes_extra_instruction_and_caps_decisions() {
        let ws = temp_workspace("ctx-extra-order");
        let board = create_session(
            &ws,
            "Extra Order",
            "Brief",
            SquadPreset::Full,
            None,
            None,
            None,
            None,
            None,
        )
        .expect("create session");
        let dir = session_dir(&ws, &board.slug).unwrap();
        let big_decisions = format!("intro\n\n{}\n## Latest decision marker", "x".repeat(40_000));
        std::fs::write(dir.join("decisions.md"), &big_decisions).unwrap();

        let ctx = build_role_context_pack(
            &ws,
            &board,
            SquadRole::Pm,
            Some("HANDOFF: @architect\nQuestion marker"),
        )
        .unwrap();
        let extra_pos = ctx.find("Question marker").expect("extra instruction");
        let decisions_pos = ctx.find("=== DECISIONS LOG ===").expect("decisions log");
        assert!(extra_pos < decisions_pos);
        assert!(ctx.contains("HANDOFF: @architect"));
        assert!(ctx.contains("Latest decision marker"));
        assert!(ctx.contains("dipotong; menampilkan keputusan terbaru"));
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn reviewer_verdict_parser_uses_verdict_lines_only() {
        // Mentions CHANGES_REQUESTED in body prose, but actual VERDICT line is APPROVED
        let report_ok = "Semua temuan selesai. Tidak ada CHANGES_REQUESTED lagi.\n**VERDICT: APPROVED**";
        assert_eq!(
            parse_stage_verdict(SquadRole::Reviewer, report_ok).as_deref(),
            Some("APPROVED")
        );

        let report_changes = "Review selesai.\nStatus: `CHANGES_REQUESTED`";
        assert_eq!(
            parse_stage_verdict(SquadRole::Reviewer, report_changes).as_deref(),
            Some("CHANGES_REQUESTED")
        );

        // Unstructured text without VERDICT/STATUS line falls back safely to None (WaitingApproval)
        let unstructured = "Catatan umum saja: APPROVED atau CHANGES_REQUESTED belum diputuskan.";
        assert_eq!(parse_stage_verdict(SquadRole::Reviewer, unstructured), None);
    }

    #[test]
    fn load_board_recovers_stale_running_stage_but_keeps_active_stage() {
        let ws = temp_workspace("stale-running");
        let mut board = create_session(
            &ws,
            "Stale Recovery",
            "Pastikan stage running pulih setelah restart",
            SquadPreset::Full,
            None,
            None,
            None,
            None,
            None,
        )
        .expect("create session");
        let dir = session_dir(&ws, &board.slug).expect("session dir");

        board
            .stages
            .iter_mut()
            .find(|s| s.role == SquadRole::Engineer)
            .unwrap()
            .status = StageStatus::Running;
        save_board(&dir, &board).expect("save running board");

        // While guard is held, stage is actively running and must NOT be reset.
        {
            let _guard = ActiveStageGuard::enter(&board.slug, SquadRole::Engineer);
            let live = load_board(&dir).expect("load live board");
            assert_eq!(
                live.stages
                    .iter()
                    .find(|s| s.role == SquadRole::Engineer)
                    .unwrap()
                    .status,
                StageStatus::Running
            );
        }

        // After guard drops (simulating backend restart/crash), stale `running` auto-recovers to `pending`.
        let recovered = get_session_detail(&ws, &board.slug).expect("get recovered session");
        assert_eq!(
            recovered
                .board
                .stages
                .iter()
                .find(|s| s.role == SquadRole::Engineer)
                .unwrap()
                .status,
            StageStatus::Pending
        );

        // Persisted board.json must also be updated.
        let persisted = std::fs::read_to_string(dir.join("board.json")).unwrap();
        assert!(!persisted.contains("\"status\": \"running\""));

        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn parse_ask_handoff_supports_multi_role_and_rejects_self_handoff() {
        assert_eq!(
            parse_ask_handoff(
                SquadRole::Reviewer,
                "Ada bug pada validasi auth.\nHANDOFF: @engineer"
            ),
            Some((SquadRole::Engineer, "HANDOFF_ENGINEER".to_string()))
        );
        assert_eq!(
            parse_ask_handoff(
                SquadRole::Pm,
                "Perlu penyesuaian layout toolbar.\nHANDOFF: @design"
            ),
            Some((SquadRole::UiUx, "HANDOFF_UI_UX".to_string()))
        );
        assert_eq!(
            parse_ask_handoff(
                SquadRole::Engineer,
                "Sudah diperbaiki, silakan review ulang.\nHANDOFF: @reviewer"
            ),
            Some((SquadRole::Reviewer, "HANDOFF_REVIEWER".to_string()))
        );
        assert_eq!(
            parse_ask_handoff(SquadRole::Reviewer, "Perlu perbaikan.\nVERDICT: CHANGES_REQUESTED"),
            Some((SquadRole::Engineer, "CHANGES_REQUESTED".to_string()))
        );
        assert_eq!(
            parse_ask_handoff(SquadRole::Qa, "Test gagal.\nRELEASE GATE: FAIL"),
            Some((SquadRole::Engineer, "FAIL".to_string()))
        );
        // Self-handoff must be rejected
        assert_eq!(
            parse_ask_handoff(SquadRole::Engineer, "HANDOFF: @engineer"),
            None
        );
        assert_eq!(
            parse_ask_handoff(SquadRole::Reviewer, "HANDOFF: @reviewer"),
            None
        );
        // Normal discussion without directive must NOT trigger false positive
        assert_eq!(
            parse_ask_handoff(
                SquadRole::Reviewer,
                "Secara teori kalau ada bug kita bisa minta engineer memperbaiki."
            ),
            None
        );
    }

    #[test]
    fn record_handoff_issue_enforces_configurable_max_revision_loops_and_invalidates_stages() {
        let ws = temp_workspace("handoff-cap");
        let mut board = create_session(
            &ws,
            "Handoff Cap",
            "Uji batas loop revisi otomatis & invalidation",
            SquadPreset::Full,
            None,
            None,
            Some(HandoffMode::Auto),
            Some(2),
            None,
        )
        .expect("create session");
        let dir = session_dir(&ws, &board.slug).expect("session dir");

        // Simulate Engineer, Reviewer, and QA previously approved
        for stage in &mut board.stages {
            if matches!(
                stage.role,
                SquadRole::Engineer | SquadRole::Reviewer | SquadRole::Qa
            ) {
                stage.status = StageStatus::Approved;
                stage.verdict = Some("APPROVED".to_string());
            }
        }

        // Loop 1: QA -> Engineer must invalidate Engineer (ChangesRequested), Reviewer (Pending, verdict=None), QA (ChangesRequested, verdict=None)
        let first = record_handoff_issue(
            &dir,
            &mut board,
            SquadRole::Qa,
            SquadRole::Engineer,
            "Bug QA #1".to_string(),
            "Detail temuan #1",
            "2026-12-08T08:00:00Z",
        )
        .expect("record handoff #1")
        .expect("must allow loop 1/2");
        assert_eq!(first.1, 1);
        assert_eq!(board.active_stage, SquadRole::Engineer);
        let eng = board.stages.iter().find(|s| s.role == SquadRole::Engineer).unwrap();
        let rev = board.stages.iter().find(|s| s.role == SquadRole::Reviewer).unwrap();
        let qa = board.stages.iter().find(|s| s.role == SquadRole::Qa).unwrap();
        assert_eq!(eng.status, StageStatus::ChangesRequested);
        assert!(eng.verdict.is_none());
        assert_eq!(rev.status, StageStatus::Pending);
        assert!(rev.verdict.is_none());
        assert_eq!(qa.status, StageStatus::ChangesRequested);
        assert!(qa.verdict.is_none());

        // Loop 2/2 allowed
        let second = record_handoff_issue(
            &dir,
            &mut board,
            SquadRole::Reviewer,
            SquadRole::Engineer,
            "Temuan #2".to_string(),
            "Detail temuan #2",
            "2026-12-08T08:01:00Z",
        )
        .expect("record handoff #2")
        .expect("must allow loop 2/2");
        assert_eq!(second.1, 2);

        // Re-approve Engineer/Reviewer/QA to verify cap-hitting attempt STILL invalidates & sets active_stage
        for stage in &mut board.stages {
            if matches!(
                stage.role,
                SquadRole::Engineer | SquadRole::Reviewer | SquadRole::Qa
            ) {
                stage.status = StageStatus::Approved;
                stage.verdict = Some("APPROVED".to_string());
            }
        }
        board.active_stage = SquadRole::Qa;

        // 3rd attempt must hit cap (2/2) and return None while STILL invalidating stages & pointing active_stage to Engineer
        let third = record_handoff_issue(
            &dir,
            &mut board,
            SquadRole::Qa,
            SquadRole::Engineer,
            "Temuan #3".to_string(),
            "Detail temuan #3",
            "2026-12-08T08:02:00Z",
        )
        .expect("record 3rd issue");
        assert!(third.is_none());
        assert_eq!(board.auto_loop_count, 2);
        assert_eq!(board.active_stage, SquadRole::Engineer);
        assert_eq!(
            board.stages.iter().find(|s| s.role == SquadRole::Engineer).unwrap().status,
            StageStatus::ChangesRequested
        );
        let rev_after_cap = board.stages.iter().find(|s| s.role == SquadRole::Reviewer).unwrap();
        assert_eq!(rev_after_cap.status, StageStatus::Pending);
        assert!(rev_after_cap.verdict.is_none());
        let qa_after_cap = board.stages.iter().find(|s| s.role == SquadRole::Qa).unwrap();
        assert_eq!(qa_after_cap.status, StageStatus::ChangesRequested);
        assert!(qa_after_cap.verdict.is_none());
        assert_eq!(load_issues(&dir).len(), 3);

        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn forward_handoff_marks_source_approved_without_consuming_loop_quota() {
        let ws = temp_workspace("forward-handoff");
        let mut board = create_session(
            &ws,
            "Handoff Status",
            "Pastikan status Approved saat forward handoff tanpa kurangi kuota loop",
            SquadPreset::Full,
            None,
            None,
            Some(HandoffMode::Auto),
            Some(1),
            None,
        )
        .expect("create session");
        let dir = session_dir(&ws, &board.slug).expect("session dir");

        apply_forward_handoff(
            &dir,
            &mut board,
            SquadRole::Pm,
            SquadRole::UiUx,
            "2026-12-08T08:00:00Z",
        )
        .expect("forward handoff 1");
        apply_forward_handoff(
            &dir,
            &mut board,
            SquadRole::UiUx,
            SquadRole::Architect,
            "2026-12-08T08:01:00Z",
        )
        .expect("forward handoff 2");

        assert_eq!(board.active_stage, SquadRole::Architect);
        assert_eq!(board.auto_loop_count, 0);
        assert!(load_issues(&dir).is_empty());
        assert_eq!(
            board.stages.iter().find(|s| s.role == SquadRole::Pm).unwrap().status,
            StageStatus::Approved
        );
        assert_eq!(
            board.stages.iter().find(|s| s.role == SquadRole::UiUx).unwrap().status,
            StageStatus::Approved
        );

        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn invalidate_downstream_and_resolve_issues_and_update_settings_work() {
        let ws = temp_workspace("settings-and-invalidate");
        let mut board = create_session(
            &ws,
            "Settings Test",
            "Uji invalidation downstream, resolve issues, dan update settings",
            SquadPreset::Backend,
            None,
            None,
            Some(HandoffMode::ManualGate),
            Some(25), // clamped to 10
            None,
        )
        .expect("create session");
        assert_eq!(board.max_revision_loops, MAX_REVISION_LOOPS);
        assert_eq!(board.handoff_mode, HandoffMode::ManualGate);
        let dir = session_dir(&ws, &board.slug).expect("session dir");

        // Next non-skipped role after PM in Backend preset must skip UiUx -> Architect
        assert_eq!(next_non_skipped_role(&board, SquadRole::Pm), Some(SquadRole::Architect));

        // Mark Architect, Engineer, Reviewer Approved; re-running Architect must invalidate Engineer & Reviewer
        for stage in &mut board.stages {
            if matches!(
                stage.role,
                SquadRole::Architect | SquadRole::Engineer | SquadRole::Reviewer
            ) {
                stage.status = StageStatus::Approved;
                stage.verdict = Some("APPROVED".to_string());
            }
        }
        invalidate_downstream_stages(&mut board, SquadRole::Architect, "2026-12-08T08:05:00Z");
        assert_eq!(
            board.stages.iter().find(|s| s.role == SquadRole::Architect).unwrap().status,
            StageStatus::Approved
        );
        assert_eq!(
            board.stages.iter().find(|s| s.role == SquadRole::Engineer).unwrap().status,
            StageStatus::Pending
        );
        let rev = board.stages.iter().find(|s| s.role == SquadRole::Reviewer).unwrap();
        assert_eq!(rev.status, StageStatus::Pending);
        assert!(rev.verdict.is_none());

        // Tagging/revisiting @ui_ux after pipeline reached QA must reset Architect..QA to Pending
        let mut full_board = create_session(
            &ws,
            "Full Revisit Test",
            "Uji reset status di belakang saat tag @ui_ux setelah QA",
            SquadPreset::Full,
            None,
            None,
            Some(HandoffMode::Auto),
            None,
            None,
        )
        .expect("create full session");
        for stage in &mut full_board.stages {
            stage.status = StageStatus::Approved;
            if matches!(stage.role, SquadRole::Reviewer | SquadRole::Qa) {
                stage.verdict = Some("PASS".to_string());
            }
        }
        full_board.active_stage = SquadRole::Qa;

        assert!(reset_downstream_for_revisit(
            &mut full_board,
            SquadRole::UiUx,
            "2026-12-08T08:10:00Z"
        ));
        assert_eq!(full_board.active_stage, SquadRole::UiUx);
        assert_eq!(
            full_board.stages.iter().find(|s| s.role == SquadRole::Pm).unwrap().status,
            StageStatus::Approved
        );
        assert_eq!(
            full_board.stages.iter().find(|s| s.role == SquadRole::UiUx).unwrap().status,
            StageStatus::Approved
        );
        for downstream in [
            SquadRole::Architect,
            SquadRole::Engineer,
            SquadRole::Reviewer,
            SquadRole::Qa,
        ] {
            let st = full_board.stages.iter().find(|s| s.role == downstream).unwrap();
            assert_eq!(st.status, StageStatus::Pending, "downstream {downstream:?} must reset");
            assert!(st.verdict.is_none(), "downstream {downstream:?} verdict must clear");
        }
        // Prompting the last stage (QA) when nothing is ahead must be a no-op
        assert!(!reset_downstream_for_revisit(
            &mut full_board,
            SquadRole::Qa,
            "2026-12-08T08:11:00Z"
        ));

        // Record issues from Reviewer & QA, then resolve only Reviewer issues
        record_handoff_issue(
            &dir,
            &mut board,
            SquadRole::Reviewer,
            SquadRole::Engineer,
            "Rev Issue".to_string(),
            "Detail",
            "2026-12-08T08:06:00Z",
        )
        .unwrap();
        record_handoff_issue(
            &dir,
            &mut board,
            SquadRole::Qa,
            SquadRole::Engineer,
            "QA Issue".to_string(),
            "Detail",
            "2026-12-08T08:07:00Z",
        )
        .unwrap();
        assert_eq!(resolve_issues_for_reporter(&dir, SquadRole::Reviewer).unwrap(), 1);
        let issues = load_issues(&dir);
        assert_eq!(issues[0].status, "resolved");
        assert_eq!(issues[1].status, "open");

        // Update settings: switch to Auto, set max=7, reset loop count
        let updated = update_session_settings(
            None,
            None,
            &ws,
            &board.slug,
            Some(HandoffMode::Auto),
            Some(7),
            Some(true),
            None,
        )
        .expect("update settings");
        assert_eq!(updated.handoff_mode, HandoffMode::Auto);
        assert_eq!(updated.max_revision_loops, 7);
        assert_eq!(updated.auto_loop_count, 0);

        // Reject settings update while a stage in this session is actively running
        {
            let _guard = ActiveStageGuard::enter(&board.slug, SquadRole::Engineer);
            let blocked = update_session_settings(
                None,
                None,
                &ws,
                &board.slug,
                Some(HandoffMode::ManualGate),
                None,
                None,
                None,
            );
            assert!(blocked.is_err());
        }

        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn verification_gates_require_explicit_approved_status_to_auto_advance() {
        assert!(!should_auto_advance_stage(
            SquadRole::Reviewer,
            StageStatus::WaitingApproval
        ));
        assert!(!should_auto_advance_stage(
            SquadRole::Qa,
            StageStatus::WaitingApproval
        ));
        assert!(!should_auto_advance_stage(
            SquadRole::Reviewer,
            StageStatus::ChangesRequested
        ));
        assert!(should_auto_advance_stage(
            SquadRole::Reviewer,
            StageStatus::Approved
        ));
        assert!(should_auto_advance_stage(
            SquadRole::Qa,
            StageStatus::Approved
        ));
        assert!(should_auto_advance_stage(
            SquadRole::Pm,
            StageStatus::WaitingApproval
        ));
        assert!(should_auto_advance_stage(
            SquadRole::Engineer,
            StageStatus::WaitingApproval
        ));
    }

    #[test]
    fn legacy_board_json_deserializes_with_safe_defaults() {
        let legacy_json = r#"{
            "slug": "legacy-session",
            "title": "Legacy",
            "brief": "Old session without handoffMode or maxRevisionLoops",
            "preset": "full",
            "activeStage": "pm",
            "stages": [],
            "autoLoopCount": 2,
            "createdAt": "2026-01-01T00:00:00Z",
            "updatedAt": "2026-01-01T00:00:00Z"
        }"#;
        let board: SquadBoard = serde_json::from_str(legacy_json).expect("deserialize legacy board");
        assert_eq!(board.handoff_mode, HandoffMode::Auto);
        assert_eq!(board.max_revision_loops, DEFAULT_MAX_REVISION_LOOPS);
        assert_eq!(board.effective_max_loops(), DEFAULT_MAX_REVISION_LOOPS);
        assert_eq!(board.auto_loop_count, 2);
    }

    #[test]
    fn persist_stage_artifact_preserves_engineer_written_file_and_avoids_empty() {
        let ws = temp_workspace("engineer-artifact");
        let handoff_path = ws.join("05_dev_handoff.md");

        // 1. Agent wrote detailed file directly via write_file, then returned short summary
        let detailed = "# Dev Handoff\n\n- Edit `src/lib.rs`\n- 86/86 tests passed\n";
        std::fs::write(&handoff_path, detailed).expect("agent write");
        let kept =
            persist_stage_artifact(&handoff_path, SquadRole::Engineer, true, "Selesai.", None)
                .expect("preserve detailed file");
        assert_eq!(kept, detailed);
        assert_eq!(std::fs::read_to_string(&handoff_path).unwrap(), detailed);

        // 1b. UiUx MCP agent writing `02_design_spec.md` directly via write_file is also preserved
        let spec_path = ws.join("02_design_spec.md");
        let detailed_spec = "# Design Spec\n\nMode Eksekusi: Local Canvas (Tanpa MCP)\n- Layout detail\n";
        std::fs::write(&spec_path, detailed_spec).expect("ui_ux agent write");
        let kept_spec =
            persist_stage_artifact(&spec_path, SquadRole::UiUx, true, "Spec selesai.", None)
                .expect("preserve ui_ux spec file");
        assert_eq!(kept_spec, detailed_spec);
        assert_eq!(std::fs::read_to_string(&spec_path).unwrap(), detailed_spec);

        // 2. Empty output when no file exists must still create a non-empty .md file
        let empty_path = ws.join("05_empty_handoff.md");
        let fallback =
            persist_stage_artifact(&empty_path, SquadRole::Engineer, true, "   ", None)
                .expect("write fallback");
        assert!(!fallback.trim().is_empty());
        assert!(empty_path.is_file());

        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn agent_denial_and_cancel_stop_auto_handoff() {
        assert!(is_agent_denied_or_aborted("ok", true));
        assert!(is_agent_denied_or_aborted(
            "Meow! Antigravity Agent execution cancelled.",
            false
        ));
        assert!(is_agent_denied_or_aborted(
            "Meow! GitHub Copilot Agent execution cancelled.",
            false
        ));
        assert!(is_agent_denied_or_aborted(
            "Meow! Agent execution stopped by user.",
            false
        ));
        assert!(!is_agent_denied_or_aborted(
            "# Dev Handoff\nSemua 98 test lulus.",
            false
        ));
    }

    #[test]
    fn validate_role_ai_canonicalizes_and_rejects_invalid_inputs() {
        let mut raw = HashMap::new();
        raw.insert(
            "pm".to_string(),
            RoleAiProfile {
                provider: Some("  Anthropic ".to_string()),
                model: Some(" claude-sonnet-4-5 ".to_string()),
            },
        );
        raw.insert(
            "engineer".to_string(),
            RoleAiProfile {
                provider: Some("command-code".to_string()),
                model: Some("  ".to_string()),
            },
        );
        raw.insert(
            "qa".to_string(),
            RoleAiProfile {
                provider: Some("".to_string()),
                model: None,
            },
        );
        raw.insert(
            "unknown_role".to_string(),
            RoleAiProfile {
                provider: Some("openai".to_string()),
                model: Some("gpt-4o".to_string()),
            },
        );

        let cleaned = validate_role_ai(raw).expect("valid role_ai");
        assert_eq!(cleaned.len(), 2);
        assert_eq!(cleaned["pm"].provider.as_deref(), Some("anthropic"));
        assert_eq!(cleaned["pm"].model.as_deref(), Some("claude-sonnet-4-5"));
        assert_eq!(cleaned["engineer"].provider.as_deref(), Some("commandcode"));
        assert_eq!(cleaned["engineer"].model, None);
        assert!(!cleaned.contains_key("qa"));
        assert!(!cleaned.contains_key("unknown_role"));

        // Unknown provider rejected
        let mut bad_provider = HashMap::new();
        bad_provider.insert(
            "pm".to_string(),
            RoleAiProfile {
                provider: Some("deepseek-typo".to_string()),
                model: None,
            },
        );
        let err = validate_role_ai(bad_provider).unwrap_err();
        assert!(err.contains("deepseek-typo"));

        // Model > 120 chars rejected
        let mut too_long = HashMap::new();
        too_long.insert(
            "architect".to_string(),
            RoleAiProfile {
                provider: Some("openai".to_string()),
                model: Some("a".repeat(121)),
            },
        );
        assert!(validate_role_ai(too_long).is_err());

        // Control chars, URL injection chars, whitespace, path traversal, and leading dash rejected
        for bad_model in [
            "gemini-2.5\n--evil",
            "gemini-2.5?key=evil",
            "gemini-2.5#frag",
            "gemini-2.5&foo=bar",
            "../other-model",
            "--danger-flag",
            "model with space",
        ] {
            let mut bad = HashMap::new();
            bad.insert(
                "reviewer".to_string(),
                RoleAiProfile {
                    provider: Some("gemini".to_string()),
                    model: Some(bad_model.to_string()),
                },
            );
            assert!(
                validate_role_ai(bad).is_err(),
                "expected invalid model '{bad_model}' to be rejected"
            );
        }
    }

    #[test]
    fn legacy_role_models_migrates_without_overwriting_role_ai() {
        let ws = temp_workspace("role-ai-migration");
        let dir = ws.join(".darkdev/squad/legacy-role-models");
        std::fs::create_dir_all(&dir).unwrap();
        let legacy_json = r#"{
            "slug": "legacy-role-models",
            "title": "Legacy Role Models",
            "brief": "Test migration",
            "preset": "full",
            "activeStage": "pm",
            "stages": [],
            "roleModels": {
                "pm": "openai",
                "engineer": "anthropic",
                "qa": "invalid-legacy"
            },
            "roleAi": {
                "pm": { "provider": "gemini", "model": "gemini-2.5-pro" }
            },
            "autoLoopCount": 0,
            "createdAt": "2026-01-01T00:00:00Z",
            "updatedAt": "2026-01-01T00:00:00Z"
        }"#;
        std::fs::write(dir.join("board.json"), legacy_json).unwrap();

        let board = load_board(&dir).expect("load and migrate board");
        assert_eq!(
            board.role_ai.get("pm").and_then(|p| p.provider.as_deref()),
            Some("gemini")
        );
        assert_eq!(
            board.role_ai.get("pm").and_then(|p| p.model.as_deref()),
            Some("gemini-2.5-pro")
        );
        assert_eq!(
            board
                .role_ai
                .get("engineer")
                .and_then(|p| p.provider.as_deref()),
            Some("anthropic")
        );
        assert_eq!(board.role_ai.get("engineer").and_then(|p| p.model.as_deref()), None);
        assert!(!board.role_ai.contains_key("qa"));

        // load_board stays read-only on legacy files; saving migrates cleanly without roleModels
        let before_save = std::fs::read_to_string(dir.join("board.json")).unwrap();
        assert!(before_save.contains("roleModels"));
        save_board(&dir, &board).expect("save migrated board");
        let saved = std::fs::read_to_string(dir.join("board.json")).unwrap();
        assert!(!saved.contains("roleModels"));
        assert!(saved.contains("roleAi"));

        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn resolve_and_preflight_role_ai_rules() {
        let ws = temp_workspace("role-ai-resolve");
        let mut role_ai = HashMap::new();
        role_ai.insert(
            "pm".to_string(),
            RoleAiProfile {
                provider: Some("openai".to_string()),
                model: Some("o3-mini".to_string()),
            },
        );
        role_ai.insert(
            "architect".to_string(),
            RoleAiProfile {
                provider: None,
                model: Some("custom-arch-model".to_string()),
            },
        );
        role_ai.insert(
            "engineer".to_string(),
            RoleAiProfile {
                provider: Some("ollama".to_string()),
                model: None,
            },
        );
        let board = create_session(
            &ws,
            "Resolve Test",
            "Brief",
            SquadPreset::Full,
            Some(role_ai),
            None,
            None,
            None,
            None,
        )
        .expect("create session");

        let pm = resolve_role_ai(&board, SquadRole::Pm).expect("resolve pm");
        assert_eq!(pm.provider_override, Some(LlmProvider::OpenAi));
        assert_eq!(pm.model_override.as_deref(), Some("o3-mini"));

        let arch = resolve_role_ai(&board, SquadRole::Architect).expect("resolve arch");
        assert_eq!(arch.provider_override, None);
        assert_eq!(arch.model_override.as_deref(), Some("custom-arch-model"));

        let eng = resolve_role_ai(&board, SquadRole::Engineer).expect("resolve eng");
        assert_eq!(eng.provider_override, Some(LlmProvider::Ollama));
        assert_eq!(eng.model_override, None);
        assert!(preflight_role_ai(SquadRole::Engineer, &eng).is_ok());

        let qa = resolve_role_ai(&board, SquadRole::Qa).expect("resolve qa");
        assert_eq!(qa.provider_override, None);
        assert_eq!(qa.model_override, None);

        // Runtime validation rejects tampered board.json provider or unsafe model (PRD R-2)
        let mut tampered = board.clone();
        tampered.role_ai.insert(
            "qa".to_string(),
            RoleAiProfile {
                provider: Some("typo-provider".to_string()),
                model: None,
            },
        );
        assert!(resolve_role_ai(&tampered, SquadRole::Qa).is_err());

        tampered.role_ai.insert(
            "qa".to_string(),
            RoleAiProfile {
                provider: Some("gemini".to_string()),
                model: Some("../evil?x=1".to_string()),
            },
        );
        assert!(resolve_role_ai(&tampered, SquadRole::Qa).is_err());

        // If OPENAI_API_KEY is unset, preflight must fail with actionable error naming role, provider, model, key
        if env_missing("OPENAI_API_KEY") {
            let err = preflight_role_ai(SquadRole::Pm, &pm).unwrap_err();
            assert!(err.contains("@pm"));
            assert!(err.contains("openai"));
            assert!(err.contains("o3-mini"));
            assert!(err.contains("OPENAI_API_KEY"));
        }

        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn update_session_settings_persists_validates_and_resets_role_ai() {
        let ws = temp_workspace("role-ai-settings");
        let board = create_session(
            &ws,
            "Settings Role AI",
            "Brief",
            SquadPreset::Full,
            None,
            None,
            None,
            None,
            None,
        )
        .expect("create session");

        // Persist valid role_ai
        let mut next = HashMap::new();
        next.insert(
            "reviewer".to_string(),
            RoleAiProfile {
                provider: Some("anthropic".to_string()),
                model: Some("claude-sonnet-4-5".to_string()),
            },
        );
        let updated = update_session_settings(
            None,
            None,
            &ws,
            &board.slug,
            None,
            None,
            None,
            Some(next),
        )
        .expect("save role_ai");
        assert_eq!(
            updated.role_ai.get("reviewer").and_then(|p| p.provider.as_deref()),
            Some("anthropic")
        );
        assert_eq!(
            updated.role_ai.get("reviewer").and_then(|p| p.model.as_deref()),
            Some("claude-sonnet-4-5")
        );

        // Invalid role_ai rejected and board.json remains unchanged
        let mut invalid = HashMap::new();
        invalid.insert(
            "pm".to_string(),
            RoleAiProfile {
                provider: Some("unknown-provider".to_string()),
                model: None,
            },
        );
        assert!(update_session_settings(
            None,
            None,
            &ws,
            &board.slug,
            Some(HandoffMode::ManualGate),
            None,
            None,
            Some(invalid),
        )
        .is_err());

        let reloaded = load_board(&session_dir(&ws, &board.slug).unwrap()).unwrap();
        assert_eq!(reloaded.handoff_mode, HandoffMode::Auto);
        assert_eq!(
            reloaded.role_ai.get("reviewer").and_then(|p| p.model.as_deref()),
            Some("claude-sonnet-4-5")
        );

        // Reset all by passing empty map
        let reset = update_session_settings(
            None,
            None,
            &ws,
            &board.slug,
            None,
            None,
            None,
            Some(HashMap::new()),
        )
        .expect("reset role_ai");
        assert!(reset.role_ai.is_empty());

        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn create_session_persists_design_ref_rejects_oversize_and_loads_preview_artifact() {
        let ws = temp_workspace("design-ref-preview");

        // Reject > 500 chars
        let too_long = "x".repeat(501);
        assert!(create_session(
            &ws,
            "Too Long Ref",
            "Brief",
            SquadPreset::Full,
            None,
            None,
            None,
            None,
            Some(too_long),
        )
        .is_err());

        // Accept valid design_ref and persist it
        let board = create_session(
            &ws,
            "Canvas Session",
            "Brief UI/UX",
            SquadPreset::Full,
            None,
            None,
            None,
            None,
            Some("  https://figma.com/design/abc/App?node-id=1-2  ".to_string()),
        )
        .expect("create session with design_ref");
        assert_eq!(
            board.design_ref.as_deref(),
            Some("https://figma.com/design/abc/App?node-id=1-2")
        );

        let dir = session_dir(&ws, &board.slug).unwrap();
        std::fs::write(
            dir.join(DESIGN_PREVIEW_FILE),
            "<!DOCTYPE html><html><body><main id=\"canvas-app\">Hello</main></body></html>",
        )
        .unwrap();

        let detail = get_session_detail(&ws, &board.slug).expect("get detail");
        assert!(detail.artifacts.contains_key(DESIGN_PREVIEW_FILE));
        assert!(detail.artifacts[DESIGN_PREVIEW_FILE].contains("canvas-app"));

        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn cli_agent_providers_run_all_squad_roles_through_agent_runtime() {
        for role in [SquadRole::Pm, SquadRole::UiUx, SquadRole::Architect, SquadRole::Engineer, SquadRole::Reviewer, SquadRole::Qa] {
            assert!(role_uses_agent_runtime(role, LlmProvider::CommandCode));
            assert!(role_uses_agent_runtime(role, LlmProvider::Antigravity));
            assert!(role_uses_agent_runtime(role, LlmProvider::Copilot));
        }
        assert!(!role_uses_agent_runtime(SquadRole::Pm, LlmProvider::Gemini));
        assert!(!role_uses_agent_runtime(SquadRole::Architect, LlmProvider::OpenAi));
        assert!(role_uses_agent_runtime(SquadRole::Engineer, LlmProvider::Gemini));
        assert!(role_uses_agent_runtime(SquadRole::Qa, LlmProvider::Ollama));
    }

    #[test]
    fn design_preview_helpers_extract_tokens_preview_and_handoff_summary() {
        assert!(provider_supports_mcp(LlmProvider::Antigravity));
        assert!(provider_supports_mcp(LlmProvider::Copilot));
        assert!(provider_supports_mcp(LlmProvider::CommandCode));
        assert!(!provider_supports_mcp(LlmProvider::Gemini));
        assert!(!provider_supports_mcp(LlmProvider::OpenAi));
        assert!(!provider_supports_mcp(LlmProvider::Anthropic));
        assert!(!provider_supports_mcp(LlmProvider::Ollama));

        // Explicit markers
        let marked = "# Design Spec\n\n<!-- DARKDEV_DESIGN_PREVIEW_START -->\n<!DOCTYPE html><html><body><h1>OK</h1></body></html>\n<!-- DARKDEV_DESIGN_PREVIEW_END -->\n\n## Notes";
        let (md, html) = extract_design_preview_html(marked);
        assert!(html.as_deref().unwrap().starts_with("<!DOCTYPE html>"));
        assert!(md.contains("02_design_preview.html"));
        assert!(!md.contains("<h1>OK</h1>"));

        // Fallback fenced ```html
        let fenced = "# Spec\n\n```html\n<!doctype html>\n<html><body><div id=\"root\">Hi</div></body></html>\n```\n";
        let (md2, html2) = extract_design_preview_html(fenced);
        assert!(html2.as_deref().unwrap().contains("id=\"root\""));
        assert!(md2.contains("02_design_preview.html"));

        // No HTML
        let (md3, html3) = extract_design_preview_html("# Spec only");
        assert!(html3.is_none());
        assert_eq!(md3, "# Spec only");

        // Workspace CSS token extraction & handoff summary budget
        let ws = temp_workspace("design-tokens");
        std::fs::create_dir_all(ws.join("src")).unwrap();
        std::fs::write(
            ws.join("src/styles.css"),
            ":root {\n  --studio-bg: #020617;\n  --studio-primary: #0891b2;\n}\nbody { color: white; }\n",
        )
        .unwrap();
        let tokens = extract_workspace_design_tokens(&ws);
        assert!(tokens.contains("--studio-bg: #020617;"));
        assert!(tokens.contains("--studio-primary: #0891b2;"));

        let big_html = format!(
            "<!DOCTYPE html><html><head><style>:root {{ --accent: #22d3ee; }}</style></head><body><section id=\"hero\">{}</section></body></html>",
            "a".repeat(5000)
        );
        let summary = summarize_design_preview_for_handoff(&big_html, 400);
        assert!(summary.contains("--accent: #22d3ee;"));
        assert!(summary.contains("hero"));
        assert!(summary.chars().count() <= 400);

        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn build_role_context_pack_injects_design_tokens_and_handoff_summary() {
        let ws = temp_workspace("design-handoff-ctx");
        std::fs::create_dir_all(ws.join("src")).unwrap();
        std::fs::write(
            ws.join("src/styles.css"),
            ":root {\n  --studio-primary: #0891b2;\n}\n",
        )
        .unwrap();

        let board = create_session(
            &ws,
            "Design Handoff",
            "Build Canvas",
            SquadPreset::Full,
            None,
            None,
            None,
            None,
            Some("Google Stitch project: stitch-99".to_string()),
        )
        .expect("create session");
        let dir = session_dir(&ws, &board.slug).unwrap();
        std::fs::write(dir.join("01_prd.md"), "# PRD\nAC-1").unwrap();
        std::fs::write(dir.join("02_design_spec.md"), "# Design Spec").unwrap();
        std::fs::write(
            dir.join(DESIGN_PREVIEW_FILE),
            "<!DOCTYPE html><html><head><style>:root {\n  --panel: #0f172a;\n}</style></head><body><main id=\"preview-main\">Preview</main></body></html>",
        )
        .unwrap();

        let ui_ctx = build_role_context_pack(&ws, &board, SquadRole::UiUx, None).unwrap();
        assert!(ui_ctx.contains("Google Stitch project: stitch-99"));
        assert!(ui_ctx.contains("--studio-primary: #0891b2;"));
        assert!(ui_ctx.contains("=== KAPABILITAS MCP ==="));

        let arch_ctx = build_role_context_pack(&ws, &board, SquadRole::Architect, None).unwrap();
        assert!(arch_ctx.contains("=== RINGKASAN 02_design_preview.html ==="));
        assert!(arch_ctx.contains("preview-main"));

        let eng_ctx = build_role_context_pack(&ws, &board, SquadRole::Engineer, None).unwrap();
        assert!(eng_ctx.contains("=== RINGKASAN 02_design_preview.html ==="));
        assert!(eng_ctx.contains("--panel: #0f172a;"));

        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn figcraft_settings_handoff_and_legacy_board_compat_work() {
        let ws = std::env::temp_dir().join(format!(
            "darkdev_squad_figcraft_handoff_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&ws);
        std::fs::create_dir_all(&ws).unwrap();
        let local_fc = ws.join("design/base.figcraft");
        std::fs::create_dir_all(local_fc.parent().unwrap()).unwrap();
        std::fs::write(&local_fc, r#"{"frames":[{"name":"LoginScreen"}]}"#).unwrap();

        let board = create_session(
            &ws,
            "FigCraft Feature",
            "Integrasi FigCraft",
            SquadPreset::Full,
            None,
            None,
            None,
            None,
            Some("design/base.figcraft".to_string()),
        )
        .expect("create session with local .figcraft ref");

        let updated = update_figcraft_settings(
            None,
            None,
            &ws,
            &board.slug,
            Some(UiUxEngine::Figcraft),
            Some("/usr/local/bin/figcraft-cli".to_string()),
            None,
            Some("http://127.0.0.1:4321".to_string()),
        )
        .expect("update figcraft settings");
        assert_eq!(updated.ui_ux_engine, UiUxEngine::Figcraft);
        assert_eq!(
            updated.figcraft_live_url.as_deref(),
            Some("http://127.0.0.1:4321")
        );
        assert_eq!(
            updated.figcraft_bin_path.as_deref(),
            Some("/usr/local/bin/figcraft-cli")
        );

        let dir = session_dir(&ws, &board.slug).unwrap();
        std::fs::write(
            dir.join(figcraft::FIGCRAFT_SUMMARY_FILE),
            "Artefak FigCraft: 02_design.figcraft\nFrame/Node terdeteksi: LoginScreen",
        )
        .unwrap();

        let ui_ctx = build_role_context_pack(&ws, &updated, SquadRole::UiUx, None).unwrap();
        assert!(ui_ctx.contains("=== REFERENSI .FIGCRAFT LOKAL ==="));
        assert!(ui_ctx.contains("LoginScreen"));

        let arch_ctx = build_role_context_pack(&ws, &updated, SquadRole::Architect, None).unwrap();
        assert!(arch_ctx.contains("=== RINGKASAN FIGCRAFT ==="));
        assert!(arch_ctx.contains("LoginScreen"));

        let eng_ctx = build_role_context_pack(&ws, &updated, SquadRole::Engineer, None).unwrap();
        assert!(eng_ctx.contains("=== RINGKASAN FIGCRAFT ==="));

        // @file mention in session brief & extra instruction resolves workspace file context
        std::fs::write(ws.join("README.md"), "# Squad Tag Target\n").unwrap();
        let mention_ctx = build_role_context_pack(
            &ws,
            &updated,
            SquadRole::Pm,
            Some("Perhatikan @README.md untuk konteks."),
        )
        .unwrap();
        assert!(mention_ctx.contains("Squad Tag Target"));

        // Reject path traversal in .figcraft design_ref
        assert!(update_figcraft_settings(
            None,
            None,
            &ws,
            &board.slug,
            None,
            None,
            Some("../../escape.figcraft".to_string()),
            None,
        )
        .is_err());

        let _ = std::fs::remove_dir_all(&ws);
    }
}
