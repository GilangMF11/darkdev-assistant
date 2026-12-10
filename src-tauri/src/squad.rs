use crate::agent::{self, SharedApprovalHub};
use crate::ai::{self, LlmProvider};
use crate::state::{EVENT_SQUAD_STREAM, EVENT_SQUAD_UPDATE};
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
        || lc.contains("eksekusi github copilot agent dibatalkan")
        || lc.contains("dihentikan oleh user")
        || lc.contains("dibatalkan oleh user")
        || lc.contains("permission check failed")
        || lc.contains("terblokir oleh izin")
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
    Pending,
    Running,
    WaitingApproval,
    ChangesRequested,
    Approved,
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
    pub role_models: HashMap<String, String>,
    #[serde(default)]
    pub role_skills: HashMap<String, Vec<String>>,
    #[serde(default)]
    pub auto_loop_count: u8,
    #[serde(default)]
    pub handoff_mode: HandoffMode,
    #[serde(default = "default_max_revision_loops")]
    pub max_revision_loops: u8,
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
        return Err("Judul/slug sesi Squad tidak valid (minimal 1 huruf/angka).".to_string());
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
    role_models: Option<HashMap<String, String>>,
    role_skills: Option<HashMap<String, Vec<String>>>,
    handoff_mode: Option<HandoffMode>,
    max_revision_loops: Option<u8>,
) -> Result<SquadBoard, String> {
    let title_trimmed = title.trim();
    if title_trimmed.is_empty() {
        return Err("Judul fitur tidak boleh kosong.".to_string());
    }
    let brief_trimmed = brief.trim();
    if brief_trimmed.is_empty() {
        return Err("Brief / deskripsi fitur tidak boleh kosong.".to_string());
    }

    let base_slug = sanitize_slug(title_trimmed)?;
    let mut slug = base_slug.clone();
    let mut suffix = 2u32;
    while session_dir(workspace, &slug)?.exists() {
        slug = format!("{base_slug}-{suffix}");
        suffix += 1;
    }

    let dir = session_dir(workspace, &slug)?;
    std::fs::create_dir_all(&dir)
        .map_err(|err| format!("Gagal membuat direktori sesi Squad: {err}"))?;

    let (active_stage, stages) = default_stages_for_preset(preset);
    let now = Utc::now().to_rfc3339();
    let board = SquadBoard {
        slug: slug.clone(),
        title: title_trimmed.to_string(),
        brief: brief_trimmed.to_string(),
        preset,
        active_stage,
        stages,
        role_models: role_models.unwrap_or_default(),
        role_skills: role_skills.unwrap_or_else(default_role_skills_map),
        auto_loop_count: 0,
        handoff_mode: handoff_mode.unwrap_or_default(),
        max_revision_loops: clamp_max_revision_loops(
            max_revision_loops.unwrap_or(DEFAULT_MAX_REVISION_LOOPS),
        ),
        created_at: now.clone(),
        updated_at: now,
    };

    save_board(&dir, &board)?;
    std::fs::write(
        dir.join("decisions.md"),
        format!("# Decisions Log — {title_trimmed}\n\n"),
    )
    .map_err(|err| format!("Gagal membuat decisions.md: {err}"))?;
    std::fs::write(dir.join("issues.json"), "[]\n")
        .map_err(|err| format!("Gagal membuat issues.json: {err}"))?;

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
        .map_err(|err| format!("Gagal serialisasi board.json: {err}"))?;
    std::fs::write(dir.join("board.json"), raw)
        .map_err(|err| format!("Gagal menulis board.json: {err}"))
}

fn load_board(dir: &Path) -> Result<SquadBoard, String> {
    let raw = std::fs::read_to_string(dir.join("board.json"))
        .map_err(|err| format!("Gagal membaca board.json: {err}"))?;
    let mut board: SquadBoard =
        serde_json::from_str(&raw).map_err(|err| format!("Format board.json tidak valid: {err}"))?;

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
        .map_err(|err| format!("Gagal serialisasi issues.json: {err}"))?;
    std::fs::write(dir.join("issues.json"), raw)
        .map_err(|err| format!("Gagal menulis issues.json: {err}"))
}

pub fn list_sessions(workspace: &Path) -> Result<Vec<SquadBoard>, String> {
    let root = squad_root_dir(workspace)?;
    if !root.is_dir() {
        return Ok(Vec::new());
    }
    let mut boards = Vec::new();
    let entries = std::fs::read_dir(&root)
        .map_err(|err| format!("Gagal membaca folder .darkdev/squad: {err}"))?;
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
    for filename in [
        "01_prd.md",
        "02_design_spec.md",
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
    let decisions = std::fs::read_to_string(dir.join("decisions.md")).unwrap_or_default();
    let issues = load_issues(&dir);
    Ok(SquadSessionDetail {
        board,
        artifacts,
        decisions,
        issues,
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

    // Advance active_stage to the next non-skipped, non-approved role if any.
    if let Some(next_role) = board
        .stages
        .iter()
        .find(|s| !matches!(s.status, StageStatus::Approved | StageStatus::Skipped))
        .map(|s| s.role)
    {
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
) -> Result<SquadBoard, String> {
    let dir = session_dir(workspace, slug)?;
    let mut board = load_board(&dir)?;
    if SquadRole::ALL
        .iter()
        .any(|&r| is_stage_actively_running(&board.slug, r))
    {
        return Err("Pengaturan sesi tidak dapat diubah saat tahap sedang berjalan.".to_string());
    }
    if let Some(mode) = handoff_mode {
        board.handoff_mode = mode;
    }
    if let Some(max_loops) = max_revision_loops {
        board.max_revision_loops = clamp_max_revision_loops(max_loops);
    }
    if reset_loop_count == Some(true) {
        board.auto_loop_count = 0;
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
    let Ok(entries) = std::fs::read_dir(base_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            let skill_md = path.join("SKILL.md");
            if skill_md.is_file() {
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
            }
        }
    }
}

/// Discovers `SKILL.md` and `.agents/rules/*.md` from the workspace first, then global user dirs.
pub fn discover_skills(workspace: &Path) -> Vec<SquadSkillInfo> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();

    // 1. Workspace `.agents/skills/*/SKILL.md`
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

    // 3. Global `~/.gemini/config/skills/` and `~/.gemini/config/plugins/*/skills/`
    if let Ok(home) = std::env::var("HOME") {
        let home_path = PathBuf::from(home);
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
             Susun `02_design_spec.md` dalam Bahasa Indonesia berdasarkan PRD: User Flow, hierarki layout/komponen, \
             state (empty, loading, error, success), tipografi/warna/spacing yang selaras dengan produk (anti-AI-slop), dan aksesibilitas."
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

    let mut ctx = String::new();
    ctx.push_str(role_system_prompt(role));
    ctx.push_str("\n\n");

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

    if let Some(decisions) = read_opt("decisions.md") {
        if decisions.lines().count() > 2 {
            ctx.push_str("=== DECISIONS LOG ===\n");
            ctx.push_str(&decisions);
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

    if let Some(extra) = extra_instruction.map(str::trim).filter(|s| !s.is_empty()) {
        ctx.push_str(&format!("\n=== INSTRUKSI TAMBAHAN USER ===\n{extra}\n"));
    }

    Ok(ctx)
}

fn resolve_provider_for_role(board: &SquadBoard, role: SquadRole) -> Option<LlmProvider> {
    board
        .role_models
        .get(role.as_str())
        .map(String::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(LlmProvider::parse)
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

/// Invalidates all non-skipped downstream stages when an already-approved stage is re-run.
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
    output: &str,
    before_mtime: Option<std::time::SystemTime>,
) -> Result<String, String> {
    let trimmed_output = output.trim();
    if role.is_mutating_agent() && artifact_path.is_file() {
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
            "# {} — Ringkasan Eksekusi\n\nTahap selesai dijalankan pada {}.",
            role.display_name(),
            Utc::now().to_rfc3339()
        )
    } else {
        output.to_string()
    };

    std::fs::write(artifact_path, &final_content)
        .map_err(|err| format!("Gagal menyimpan artefak {}: {err}", role.artifact_file()))?;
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
    let provider_override = resolve_provider_for_role(board, role);
    let slug_owned = board.slug.clone();

    let artifact_path = dir.join(role.artifact_file());
    let artifact_before_mtime = std::fs::metadata(&artifact_path)
        .ok()
        .and_then(|m| m.modified().ok());

    let exec_result: Result<String, String> = if role.is_mutating_agent() {
        let agent_fut = agent::run_agent_turn_with_provider(
            app,
            approval_hub,
            workspace,
            &context_pack,
            &[],
            None,
            None,
            provider_override,
            None,
        );
        let turn_res = tokio::select! {
            res = agent_fut => res,
            _ = wait_for_cancel() => {
                approval_hub.cancel_all();
                Err("Eksekusi Squad dibatalkan oleh pengguna.".to_string())
            }
        };
        turn_res.map(|res| {
            let _ = app.emit_to(
                target_window,
                EVENT_SQUAD_STREAM,
                SquadStreamPayload {
                    slug: slug_owned.clone(),
                    role,
                    chunk: res.answer.clone(),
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
            provider_override,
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
            _ = wait_for_cancel() => Err("Eksekusi Squad dibatalkan oleh pengguna.".to_string()),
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
        || (role.is_mutating_agent()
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
            "Eksekusi Squad dibatalkan oleh pengguna.".to_string()
        } else {
            format!(
                "Izin eksekusi {} ditolak oleh pengguna. Auto-handoff dihentikan.",
                role.display_name()
            )
        });
    }

    // Save artifact file (preserving richer file if Engineer/QA wrote it directly via write_file)
    let output = match persist_stage_artifact(&artifact_path, role, &output, artifact_before_mtime) {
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
                "{} mengembalikan {} — mengalihkan otomatis ke Senior Engineer.",
                current_role.display_name(),
                last_verdict.as_deref().unwrap_or("CHANGES_REQUESTED")
            );
            match record_handoff_issue(
                &dir,
                &mut board,
                current_role,
                SquadRole::Engineer,
                format!("Temuan {} perlu diperbaiki", current_role.display_name()),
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
                    "{} selesai — melanjutkan otomatis ke {}.",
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
                    "{} selesai — melanjutkan otomatis ke @{} untuk verifikasi ulang.",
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
    let q = question.trim();
    if q.is_empty() {
        return Err("Pertanyaan ke peran tidak boleh kosong.".to_string());
    }
    let dir = session_dir(workspace, slug)?;
    let mut board = load_board(&dir)?;

    let extra = format!(
        "Jawab pertanyaan lintas peran berikut secara ringkas, tegas, dan berbasis bukti aktual:\n{q}\n\n\
         Aturan Auto-Handoff Lintas Peran: JIKA dan HANYA JIKA ada ketidaksesuaian, bug, atau tindak lanjut konkret yang wajib langsung dikerjakan peran lain, akhiri jawabanmu dengan satu baris terpisah: `HANDOFF: @<role>` (pilih salah satu: `@pm`, `@ui_ux`, `@architect`, `@engineer`, `@reviewer`, `@qa`, bukan peranmu sendiri). Jika hanya diskusi/klarifikasi tanpa perlu eksekusi peran lain, JANGAN menulis baris tersebut."
    );

    let ctx = build_role_context_pack(workspace, &board, role, Some(&extra))?;
    let provider_override = resolve_provider_for_role(&board, role);
    let slug_owned = board.slug.clone();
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
        provider_override,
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
    let stream_res = tokio::select! {
        res = ask_fut => res,
        _ = wait_for_cancel() => Err("Permintaan tanya peran dibatalkan oleh pengguna.".to_string()),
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
    if is_cancel_requested() {
        return Err("Permintaan tanya peran dibatalkan oleh pengguna.".to_string());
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
        .map_err(|err| format!("Gagal memperbarui decisions.md: {err}"))?;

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
                                    "{} selesai — melanjutkan otomatis ke @{} untuk verifikasi ulang.",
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
        let kept = persist_stage_artifact(&handoff_path, SquadRole::Engineer, "Selesai.", None)
            .expect("preserve detailed file");
        assert_eq!(kept, detailed);
        assert_eq!(std::fs::read_to_string(&handoff_path).unwrap(), detailed);

        // 2. Empty output when no file exists must still create a non-empty .md file
        let empty_path = ws.join("05_empty_handoff.md");
        let fallback = persist_stage_artifact(&empty_path, SquadRole::Engineer, "   ", None)
            .expect("write fallback");
        assert!(!fallback.trim().is_empty());
        assert!(empty_path.is_file());

        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn agent_denial_and_cancel_stop_auto_handoff() {
        assert!(is_agent_denied_or_aborted("ok", true));
        assert!(is_agent_denied_or_aborted(
            "Meow! Eksekusi Antigravity Agent dibatalkan.",
            false
        ));
        assert!(is_agent_denied_or_aborted(
            "Meow! Eksekusi GitHub Copilot Agent dibatalkan.",
            false
        ));
        assert!(is_agent_denied_or_aborted(
            "Meow! Eksekusi Agent dihentikan oleh user.",
            false
        ));
        assert!(!is_agent_denied_or_aborted(
            "# Dev Handoff\nSemua 98 test lulus.",
            false
        ));
    }
}
