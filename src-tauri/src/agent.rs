use crate::active_window::ActiveApp;
use crate::ai::LlmProvider;
use crate::browser;
use crate::memory::{ChatRole, ChatTurn};
use crate::server::ActivityChangedPayload;
use crate::state::{
    PetState, EVENT_ACTIVITY_CHANGED, EVENT_AGENT_APPROVAL, EVENT_AGENT_APPROVAL_RESOLVED,
};
use chrono::Local;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::oneshot;

pub const EVENT_AGENT_LOG: &str = "darkdev://agent-log";
const MAX_AGENT_LOG_ENTRIES: usize = 100;

/// Maximum tool-calling turns per user request to prevent runaway loops.
pub const MAX_AGENT_ITERATIONS: usize = 40;

/// Maximum bytes returned by a single tool result (supports larger files & build logs).
const MAX_TOOL_OUTPUT_BYTES: usize = 32_768;

/// Timeout while waiting for the user to approve/deny a mutating tool in the UI.
const APPROVAL_TIMEOUT_SECS: u64 = 120;

/// Timeout for a single `run_command` execution (supports longer builds/tests).
const COMMAND_TIMEOUT_SECS: u64 = 180;

/// Prompt byte limit for CLI agent providers (smaller on Windows due to CreateProcess arg limit).
#[cfg(target_os = "windows")]
const MAX_CLI_AGENT_PROMPT_BYTES: usize = 24_000;
#[cfg(not(target_os = "windows"))]
const MAX_CLI_AGENT_PROMPT_BYTES: usize = 200_000;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApprovalRequestPayload {
    pub id: String,
    pub tool: String,
    pub summary: String,
    pub detail: String,
    pub target_window: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context_label: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApprovalResolvedPayload {
    pub id: String,
}

#[derive(Debug)]
pub struct AgentTurnResult {
    pub answer: String,
    pub used_tools: usize,
    /// True when the final answer text was already streamed incrementally to the UI via `stream_id`.
    pub streamed: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentLogEntry {
    pub id: u64,
    pub timestamp: String,
    pub provider: String,
    pub tool: String,
    pub args_summary: String,
    pub status: String,
    pub output_preview: String,
}

#[derive(Default)]
pub struct AgentLogStore {
    next_id: AtomicU64,
    entries: Mutex<VecDeque<AgentLogEntry>>,
}

pub type SharedAgentLogStore = Arc<AgentLogStore>;

pub fn new_shared_agent_log_store() -> SharedAgentLogStore {
    Arc::new(AgentLogStore::default())
}

impl AgentLogStore {
    pub fn record(
        &self,
        provider: &str,
        tool: &str,
        args_summary: String,
        status: &str,
        output_preview: String,
    ) -> AgentLogEntry {
        let entry = AgentLogEntry {
            id: self.next_id.fetch_add(1, Ordering::SeqCst) + 1,
            timestamp: Local::now().format("%H:%M:%S").to_string(),
            provider: provider.to_string(),
            tool: tool.to_string(),
            args_summary,
            status: status.to_string(),
            output_preview,
        };
        if let Ok(mut guard) = self.entries.lock() {
            if guard.len() >= MAX_AGENT_LOG_ENTRIES {
                guard.pop_front();
            }
            guard.push_back(entry.clone());
        }
        entry
    }

    pub fn list(&self) -> Vec<AgentLogEntry> {
        self.entries
            .lock()
            .map(|g| g.iter().cloned().collect())
            .unwrap_or_default()
    }

    pub fn clear(&self) {
        if let Ok(mut guard) = self.entries.lock() {
            guard.clear();
        }
    }
}

fn record_tool_log(
    app: &AppHandle,
    provider: &str,
    tool: &str,
    args: &Value,
    result_text: &str,
) {
    let status = if result_text.starts_with("DENIED:") {
        "denied"
    } else if result_text.starts_with("ERROR:") {
        "error"
    } else if result_text == "running" {
        "running"
    } else {
        "ok"
    };
    let args_summary = truncate_bytes(args.to_string(), 160);
    let output_preview = truncate_bytes(result_text.to_string(), 240);

    if let Some(store) = app.try_state::<SharedAgentLogStore>() {
        let entry = store.record(provider, tool, args_summary, status, output_preview);
        let _ = app.emit(EVENT_AGENT_LOG, entry);
    }
}

/// Manages pending Allow/Deny confirmations, session auto-approve, and cancellation
/// (including killing any active child `agy` process) between the async agent loop and UI.
#[derive(Default)]
pub struct AgentApprovalHub {
    next_id: AtomicU64,
    cancelled: AtomicBool,
    auto_approve_session: AtomicBool,
    preserve_auto_approve: AtomicBool,
    preferred_window: Mutex<Option<String>>,
    context_label: Mutex<Option<String>>,
    active_child_pid: Mutex<Option<u32>>,
    pending: Mutex<HashMap<String, oneshot::Sender<bool>>>,
}

/// RAII scope for multi-stage flows (e.g. Senior Squad) so approval modals target the
/// initiating Studio window and "Allow All Session" persists across auto-handoff turns.
pub struct ApprovalSessionGuard<'a> {
    hub: &'a AgentApprovalHub,
}

impl Drop for ApprovalSessionGuard<'_> {
    fn drop(&mut self) {
        self.hub.preserve_auto_approve.store(false, Ordering::SeqCst);
        self.hub.auto_approve_session.store(false, Ordering::SeqCst);
        if let Ok(mut guard) = self.hub.preferred_window.lock() {
            *guard = None;
        }
        if let Ok(mut guard) = self.hub.context_label.lock() {
            *guard = None;
        }
    }
}

pub type SharedApprovalHub = Arc<AgentApprovalHub>;

pub fn new_shared_approval_hub() -> SharedApprovalHub {
    Arc::new(AgentApprovalHub::default())
}

impl AgentApprovalHub {
    pub fn reset_cancel(&self) {
        self.cancelled.store(false, Ordering::SeqCst);
        if !self.preserve_auto_approve.load(Ordering::SeqCst) {
            self.auto_approve_session.store(false, Ordering::SeqCst);
        }
    }

    pub fn begin_multi_step_session(&self, target_window: &str) -> ApprovalSessionGuard<'_> {
        self.cancelled.store(false, Ordering::SeqCst);
        self.auto_approve_session.store(false, Ordering::SeqCst);
        self.preserve_auto_approve.store(true, Ordering::SeqCst);
        if let Ok(mut guard) = self.preferred_window.lock() {
            let trimmed = target_window.trim();
            *guard = if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            };
        }
        ApprovalSessionGuard { hub: self }
    }

    pub fn preferred_window(&self) -> Option<String> {
        self.preferred_window.lock().ok().and_then(|g| g.clone())
    }

    pub fn set_context_label(&self, label: Option<String>) {
        if let Ok(mut guard) = self.context_label.lock() {
            *guard = label.filter(|s| !s.trim().is_empty());
        }
    }

    pub fn context_label(&self) -> Option<String> {
        self.context_label.lock().ok().and_then(|g| g.clone())
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    pub fn set_active_child_pid(&self, pid: Option<u32>) {
        if let Ok(mut guard) = self.active_child_pid.lock() {
            *guard = pid;
        }
    }

    pub fn clear_active_child_pid(&self, pid: u32) {
        if let Ok(mut guard) = self.active_child_pid.lock() {
            if *guard == Some(pid) {
                *guard = None;
            }
        }
    }

    /// True when an agent subprocess is running or an approval dialog is awaiting user input.
    pub fn has_active_work(&self) -> bool {
        let has_child = self
            .active_child_pid
            .lock()
            .map(|g| g.is_some())
            .unwrap_or(false);
        let has_pending = self
            .pending
            .lock()
            .map(|g| !g.is_empty())
            .unwrap_or(false);
        has_child || has_pending
    }

    pub fn cancel_all(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        self.auto_approve_session.store(false, Ordering::SeqCst);
        if let Ok(mut pid_guard) = self.active_child_pid.lock() {
            if let Some(pid) = pid_guard.take() {
                crate::ai::terminate_process_pid(pid);
            }
        }
        if let Ok(mut guard) = self.pending.lock() {
            for (_, tx) in guard.drain() {
                let _ = tx.send(false);
            }
        }
    }

    pub async fn request_approval(
        &self,
        app: &AppHandle,
        tool: &str,
        summary: String,
        detail: String,
    ) -> bool {
        if self.is_cancelled() {
            return false;
        }
        if self.auto_approve_session.load(Ordering::SeqCst)
            && tool != "copilot_agent"
        {
            return true;
        }

        let id = format!("appr-{}", self.next_id.fetch_add(1, Ordering::Relaxed) + 1);
        let (tx, rx) = oneshot::channel();

        if let Ok(mut guard) = self.pending.lock() {
            guard.insert(id.clone(), tx);
        } else {
            return false;
        }

        // Target only one window so the approval modal never appears twice:
        // prefer the explicit initiating window (e.g. Squad's Studio window), then last-focused
        // visible Studio window, then any visible Studio window, else "main".
        let target_label = self
            .preferred_window()
            .filter(|label| {
                app.get_webview_window(label)
                    .and_then(|w| w.is_visible().ok())
                    .unwrap_or(false)
            })
            .or_else(|| {
                app.try_state::<crate::state::SharedStudioWindows>()
                    .and_then(|sw| sw.last_focused())
                    .filter(|label| {
                        app.get_webview_window(label)
                            .and_then(|w| w.is_visible().ok())
                            .unwrap_or(false)
                    })
            })
            .or_else(|| {
                app.webview_windows()
                    .iter()
                    .find(|(label, w)| {
                        label.starts_with("studio") && w.is_visible().ok().unwrap_or(false)
                    })
                    .map(|(label, _)| label.clone())
            })
            .unwrap_or_else(|| "main".to_string());

        let context_label = self.context_label();
        let payload = ApprovalRequestPayload {
            id: id.clone(),
            tool: tool.to_string(),
            summary,
            detail,
            target_window: target_label.clone(),
            context_label,
        };

        let _ = app.emit_to(&target_label, EVENT_AGENT_APPROVAL, payload.clone());
        // Mirror approval to the always-on-top avatar window so Squad/Studio permissions can be handled from Avatar too.
        if target_label != "main" && app.get_webview_window("main").is_some() {
            let mut avatar_payload = payload;
            avatar_payload.target_window = "main".to_string();
            let _ = app.emit_to("main", EVENT_AGENT_APPROVAL, avatar_payload);
        }

        match tokio::time::timeout(Duration::from_secs(APPROVAL_TIMEOUT_SECS), rx).await {
            Ok(Ok(approved)) => approved,
            _ => {
                if let Ok(mut guard) = self.pending.lock() {
                    guard.remove(&id);
                }
                let _ = app.emit(
                    EVENT_AGENT_APPROVAL_RESOLVED,
                    ApprovalResolvedPayload { id },
                );
                false
            }
        }
    }

    pub fn respond(&self, id: &str, approved: bool) -> bool {
        self.respond_with_session(id, approved, false)
    }

    pub fn respond_with_session(&self, id: &str, approved: bool, allow_all_session: bool) -> bool {
        if approved && allow_all_session {
            self.auto_approve_session.store(true, Ordering::SeqCst);
        }
        let sender = self
            .pending
            .lock()
            .ok()
            .and_then(|mut guard| guard.remove(id));
        if let Some(tx) = sender {
            tx.send(approved).is_ok()
        } else {
            false
        }
    }
}

/// Resolves a relative or workspace-contained path safely, preventing directory traversal.
pub fn resolve_workspace_path(workspace: &Path, raw_path: &str) -> Result<PathBuf, String> {
    let canonical_root = workspace
        .canonicalize()
        .map_err(|err| format!("Workspace tidak valid ({}): {err}", workspace.display()))?;

    let trimmed = raw_path.trim();
    let candidate = if trimmed.is_empty() || trimmed == "." {
        canonical_root.clone()
    } else {
        let p = Path::new(trimmed);
        if p.is_absolute() {
            p.to_path_buf()
        } else {
            canonical_root.join(p)
        }
    };

    // Normalize lexical components so `..` cannot escape root even for non-existent files.
    let mut normalized = PathBuf::new();
    for comp in candidate.components() {
        match comp {
            Component::ParentDir => {
                normalized.pop();
            }
            Component::CurDir => {}
            other => normalized.push(other.as_os_str()),
        }
    }

    if !normalized.starts_with(&canonical_root) {
        return Err(format!(
            "Akses ditolak: path '{}' berada di luar workspace.",
            raw_path
        ));
    }

    // If the target already exists, verify its canonical path (protects against symlinks).
    if normalized.exists() {
        let canonical_target = normalized
            .canonicalize()
            .map_err(|err| format!("Gagal memverifikasi path: {err}"))?;
        if !canonical_target.starts_with(&canonical_root) {
            return Err(format!(
                "Akses ditolak: symlink '{}' keluar dari workspace.",
                raw_path
            ));
        }
        return Ok(canonical_target);
    }

    // For non-existent targets, verify the nearest existing ancestor to block symlink directory escapes.
    let mut ancestor = normalized.parent();
    while let Some(dir) = ancestor {
        if dir.exists() {
            let canonical_dir = dir
                .canonicalize()
                .map_err(|err| format!("Gagal memverifikasi direktori parent: {err}"))?;
            if !canonical_dir.starts_with(&canonical_root) {
                return Err(format!(
                    "Akses ditolak: symlink parent pada '{}' keluar dari workspace.",
                    raw_path
                ));
            }
            break;
        }
        ancestor = dir.parent();
    }

    Ok(normalized)
}

fn truncate_bytes(text: String, max_bytes: usize) -> String {
    if text.len() <= max_bytes {
        return text;
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}\n... (terpotong)", &text[..end])
}

pub fn tool_list_dir(workspace: &Path, rel_path: &str) -> Result<String, String> {
    let target = resolve_workspace_path(workspace, rel_path)?;
    let entries = std::fs::read_dir(&target)
        .map_err(|err| format!("Gagal membaca direktori '{}': {err}", rel_path))?;

    let mut names = Vec::new();
    for entry in entries.flatten() {
        let file_name = entry.file_name().to_string_lossy().to_string();
        if matches!(file_name.as_str(), ".git" | "node_modules" | "target") {
            continue;
        }
        let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
        names.push(if is_dir {
            format!("{file_name}/")
        } else {
            file_name
        });
    }
    names.sort();
    if names.is_empty() {
        Ok("(direktori kosong)".to_string())
    } else {
        Ok(truncate_bytes(names.join("\n"), MAX_TOOL_OUTPUT_BYTES))
    }
}

pub fn tool_read_file(
    workspace: &Path,
    rel_path: &str,
    start_line: Option<usize>,
    end_line: Option<usize>,
) -> Result<String, String> {
    let target = resolve_workspace_path(workspace, rel_path)?;
    let content = std::fs::read_to_string(&target)
        .map_err(|err| format!("Gagal membaca file '{}': {err}", rel_path))?;

    let lines: Vec<&str> = content.lines().collect();
    let total = lines.len();
    let start = start_line.unwrap_or(1).max(1);
    let end = end_line.unwrap_or((start + 199).min(total)).min(total);

    if start > total && total > 0 {
        return Ok(format!("File hanya memiliki {total} baris."));
    }

    let mut out = String::new();
    for (idx, line) in lines
        .iter()
        .enumerate()
        .skip(start.saturating_sub(1))
        .take(end.saturating_sub(start) + 1)
    {
        out.push_str(&format!("{}: {line}\n", idx + 1));
    }
    Ok(truncate_bytes(out, MAX_TOOL_OUTPUT_BYTES))
}

pub fn tool_search_text(
    workspace: &Path,
    query: &str,
    rel_path: &str,
) -> Result<String, String> {
    let needle = query.trim();
    if needle.is_empty() {
        return Err("Query pencarian kosong.".to_string());
    }

    let root = resolve_workspace_path(workspace, rel_path)?;
    let canonical_ws = workspace
        .canonicalize()
        .unwrap_or_else(|_| workspace.to_path_buf());
    let needle_lc = needle.to_ascii_lowercase();
    let mut matches = Vec::new();

    fn walk(
        dir: &Path,
        ws_root: &Path,
        needle_lc: &str,
        matches: &mut Vec<String>,
        depth: usize,
    ) {
        if depth > 8 || matches.len() >= 40 {
            return;
        }
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            if matches.len() >= 40 {
                break;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            if matches!(
                name.as_str(),
                ".git" | "node_modules" | "target" | "dist" | ".DS_Store"
            ) {
                continue;
            }
            let path = entry.path();
            if path.is_dir() {
                walk(&path, ws_root, needle_lc, matches, depth + 1);
            } else if let Ok(meta) = entry.metadata() {
                if meta.len() > 256_000 {
                    continue;
                }
                if let Ok(text) = std::fs::read_to_string(&path) {
                    let rel = path
                        .strip_prefix(ws_root)
                        .unwrap_or(&path)
                        .to_string_lossy()
                        .to_string();
                    for (i, line) in text.lines().enumerate() {
                        if line.to_ascii_lowercase().contains(needle_lc) {
                            matches.push(format!("{rel}:{}: {}", i + 1, line.trim()));
                            if matches.len() >= 40 {
                                break;
                            }
                        }
                    }
                }
            }
        }
    }

    if root.is_file() {
        if let Ok(text) = std::fs::read_to_string(&root) {
            for (i, line) in text.lines().enumerate() {
                if line.to_ascii_lowercase().contains(&needle_lc) {
                    matches.push(format!("{rel_path}:{}: {}", i + 1, line.trim()));
                    if matches.len() >= 40 {
                        break;
                    }
                }
            }
        }
    } else {
        walk(&root, &canonical_ws, &needle_lc, &mut matches, 0);
    }

    if matches.is_empty() {
        Ok(format!("Tidak ditemukan kecocokan untuk '{needle}'."))
    } else {
        Ok(truncate_bytes(matches.join("\n"), MAX_TOOL_OUTPUT_BYTES))
    }
}

pub fn tool_write_file(workspace: &Path, rel_path: &str, content: &str) -> Result<String, String> {
    let target = resolve_workspace_path(workspace, rel_path)?;
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|err| format!("Gagal membuat direktori induk: {err}"))?;
    }
    std::fs::write(&target, content)
        .map_err(|err| format!("Gagal menulis file '{}': {err}", rel_path))?;
    Ok(format!("Berhasil menulis '{}' ({} byte).", rel_path, content.len()))
}

pub fn tool_edit_file(
    workspace: &Path,
    rel_path: &str,
    target_text: &str,
    replacement: &str,
) -> Result<String, String> {
    let target = resolve_workspace_path(workspace, rel_path)?;
    let existing = std::fs::read_to_string(&target)
        .map_err(|err| format!("Gagal membaca file '{}': {err}", rel_path))?;

    if target_text.is_empty() {
        return Err("Parameter 'target' tidak boleh kosong.".to_string());
    }
    let updated = if existing.contains(target_text) {
        existing.replacen(target_text, replacement, 1)
    } else {
        let norm_existing = existing.replace("\r\n", "\n");
        let norm_target = target_text.replace("\r\n", "\n");
        if norm_existing.contains(&norm_target) {
            norm_existing.replacen(&norm_target, &replacement.replace("\r\n", "\n"), 1)
        } else {
            return Err(format!(
                "Teks target tidak ditemukan di '{}'. Pastikan spasi/baris cocok persis.",
                rel_path
            ));
        }
    };
    std::fs::write(&target, updated)
        .map_err(|err| format!("Gagal menyimpan perubahan '{}': {err}", rel_path))?;
    Ok(format!("Berhasil mengedit '{}'.", rel_path))
}

pub async fn tool_run_command(workspace: &Path, command: &str) -> Result<String, String> {
    let cmd = command.trim();
    if cmd.is_empty() {
        return Err("Perintah kosong.".to_string());
    }

    let canonical_root = workspace
        .canonicalize()
        .map_err(|err| format!("Workspace tidak valid: {err}"))?;

    let fut = tokio::process::Command::new("/bin/sh")
        .arg("-c")
        .arg(cmd)
        .current_dir(&canonical_root)
        .output();

    let output = tokio::time::timeout(Duration::from_secs(COMMAND_TIMEOUT_SECS), fut)
        .await
        .map_err(|_| format!("Perintah timeout setelah {COMMAND_TIMEOUT_SECS} detik."))?
        .map_err(|err| format!("Gagal menjalankan perintah: {err}"))?;

    let code = output.status.code().unwrap_or(-1);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    let mut combined = format!("Exit code: {code}\n");
    if !stdout.trim().is_empty() {
        combined.push_str("STDOUT:\n");
        combined.push_str(stdout.trim());
        combined.push('\n');
    }
    if !stderr.trim().is_empty() {
        combined.push_str("STDERR:\n");
        combined.push_str(stderr.trim());
        combined.push('\n');
    }

    Ok(truncate_bytes(combined, MAX_TOOL_OUTPUT_BYTES))
}

/// Gemini function declarations exposed in Native Agent Mode.
pub fn tool_declarations() -> Value {
    json!([{
        "function_declarations": [
            {
                "name": "list_dir",
                "description": "Melihat daftar file dan folder di dalam workspace.",
                "parameters": {
                    "type": "OBJECT",
                    "properties": {
                        "path": { "type": "STRING", "description": "Path relatif dari workspace root (kosongkan atau '.' untuk root)." }
                    }
                }
            },
            {
                "name": "read_file",
                "description": "Membaca isi file teks di dalam workspace dengan nomor baris.",
                "parameters": {
                    "type": "OBJECT",
                    "properties": {
                        "path": { "type": "STRING", "description": "Path relatif file." },
                        "start_line": { "type": "INTEGER", "description": "Baris awal (1-based, opsional)." },
                        "end_line": { "type": "INTEGER", "description": "Baris akhir (inklusif, opsional)." }
                    },
                    "required": ["path"]
                }
            },
            {
                "name": "search_text",
                "description": "Mencari teks/symbol di seluruh file workspace (case-insensitive).",
                "parameters": {
                    "type": "OBJECT",
                    "properties": {
                        "query": { "type": "STRING", "description": "Teks yang dicari." },
                        "path": { "type": "STRING", "description": "Subfolder opsional untuk mempersempit pencarian." }
                    },
                    "required": ["query"]
                }
            },
            {
                "name": "write_file",
                "description": "Membuat atau menimpa file di dalam workspace (membutuhkan izin user).",
                "parameters": {
                    "type": "OBJECT",
                    "properties": {
                        "path": { "type": "STRING", "description": "Path relatif file." },
                        "content": { "type": "STRING", "description": "Isi lengkap file." }
                    },
                    "required": ["path", "content"]
                }
            },
            {
                "name": "edit_file",
                "description": "Mengganti potongan teks spesifik di dalam file workspace (membutuhkan izin user).",
                "parameters": {
                    "type": "OBJECT",
                    "properties": {
                        "path": { "type": "STRING", "description": "Path relatif file." },
                        "target": { "type": "STRING", "description": "Teks lama yang persis ada di file." },
                        "replacement": { "type": "STRING", "description": "Teks baru pengganti." }
                    },
                    "required": ["path", "target", "replacement"]
                }
            },
            {
                "name": "run_command",
                "description": "Menjalankan perintah shell/terminal di workspace seperti cargo test, npm run build, git status, git push (membutuhkan izin user).",
                "parameters": {
                    "type": "OBJECT",
                    "properties": {
                        "command": { "type": "STRING", "description": "Perintah shell yang akan dijalankan." }
                    },
                    "required": ["command"]
                }
            },
            {
                "name": "browser_list_tabs",
                "description": "Melihat daftar semua tab yang sedang terbuka di browser aktif (Chrome, Safari, Arc, Brave, Edge).",
                "parameters": {
                    "type": "OBJECT",
                    "properties": {
                        "browser": { "type": "STRING", "description": "Nama browser opsional (misal 'Google Chrome', 'Safari', 'Arc')." }
                    }
                }
            },
            {
                "name": "browser_read_page",
                "description": "Membaca judul, URL, isi teks, dan daftar tombol/link/input di tab browser aktif untuk memahami halaman sebelum berinteraksi.",
                "parameters": {
                    "type": "OBJECT",
                    "properties": {
                        "browser": { "type": "STRING", "description": "Nama browser opsional." }
                    }
                }
            },
            {
                "name": "browser_open_url",
                "description": "Membuka URL http/https di tab baru atau tab aktif browser (membutuhkan izin user).",
                "parameters": {
                    "type": "OBJECT",
                    "properties": {
                        "url": { "type": "STRING", "description": "URL tujuan (http/https)." },
                        "new_tab": { "type": "BOOLEAN", "description": "True untuk buka di tab baru (default true)." },
                        "browser": { "type": "STRING", "description": "Nama browser opsional." }
                    },
                    "required": ["url"]
                }
            },
            {
                "name": "browser_switch_tab",
                "description": "Berpindah ke tab tertentu (1-based index dari browser_list_tabs) di browser (membutuhkan izin user).",
                "parameters": {
                    "type": "OBJECT",
                    "properties": {
                        "tab_index": { "type": "INTEGER", "description": "Nomor urut tab (dimulai dari 1)." },
                        "browser": { "type": "STRING", "description": "Nama browser opsional." }
                    },
                    "required": ["tab_index"]
                }
            },
            {
                "name": "browser_run_js",
                "description": "Menjalankan JavaScript di tab browser aktif untuk klik tombol, mengisi form, scroll, atau kontrol video/web app (membutuhkan izin user).",
                "parameters": {
                    "type": "OBJECT",
                    "properties": {
                        "script": { "type": "STRING", "description": "Kode JavaScript yang akan dijalankan di tab aktif." },
                        "browser": { "type": "STRING", "description": "Nama browser opsional." }
                    },
                    "required": ["script"]
                }
            },
            {
                "name": "browser_play_youtube",
                "description": "Mencari dan langsung memutar lagu/video nyata pertama di tab YouTube yang sudah terbuka (tanpa mengarang video ID dan tanpa membuka tab baru berulang).",
                "parameters": {
                    "type": "OBJECT",
                    "properties": {
                        "query": { "type": "STRING", "description": "Judul lagu, artis, atau kata kunci video YouTube yang ingin diputar." }
                    },
                    "required": ["query"]
                }
            }
        ]
    }])
}

fn emit_activity(app: &AppHandle, activity: impl Into<String>) {
    let _ = app.emit(
        EVENT_ACTIVITY_CHANGED,
        ActivityChangedPayload {
            activity: activity.into(),
            state: PetState::Working,
        },
    );
}

fn normalize_schema_types_lowercase(val: &Value) -> Value {
    match val {
        Value::Object(map) => {
            let mut next = serde_json::Map::new();
            for (k, v) in map {
                if k == "type" {
                    if let Some(s) = v.as_str() {
                        next.insert(k.clone(), Value::String(s.to_ascii_lowercase()));
                        continue;
                    }
                }
                next.insert(k.clone(), normalize_schema_types_lowercase(v));
            }
            Value::Object(next)
        }
        Value::Array(arr) => Value::Array(arr.iter().map(normalize_schema_types_lowercase).collect()),
        other => other.clone(),
    }
}

/// Converts the 12 core Gemini function declarations into OpenAI/Ollama `tools` format.
pub fn openai_tool_declarations() -> Vec<Value> {
    let decls = tool_declarations();
    decls[0]["function_declarations"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .map(|fd| {
            let params = fd
                .get("parameters")
                .map(normalize_schema_types_lowercase)
                .unwrap_or_else(|| json!({ "type": "object", "properties": {} }));
            json!({
                "type": "function",
                "function": {
                    "name": fd["name"],
                    "description": fd["description"],
                    "parameters": params
                }
            })
        })
        .collect()
}

/// Converts the 12 core Gemini function declarations into Anthropic `tools` format.
pub fn anthropic_tool_declarations() -> Vec<Value> {
    let decls = tool_declarations();
    decls[0]["function_declarations"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .map(|fd| {
            let input_schema = fd
                .get("parameters")
                .map(normalize_schema_types_lowercase)
                .unwrap_or_else(|| json!({ "type": "object", "properties": {} }));
            json!({
                "name": fd["name"],
                "description": fd["description"],
                "input_schema": input_schema
            })
        })
        .collect()
}

fn build_agent_system_prompt(workspace_root: &Path, active_app: Option<&ActiveApp>) -> String {
    let mut system_text = format!(
        "Kamu adalah Darkdev, agentic cyber-cat developer assistant lokal yang berjalan langsung di komputer user. Workspace aktif: {}. Gunakan tools workspace (list_dir, read_file, search_text, write_file, edit_file, run_command) untuk tugas coding/git, dan tools browser (browser_list_tabs, browser_read_page, browser_open_url, browser_switch_tab, browser_run_js, browser_play_youtube) untuk membaca halaman web, mengelola tab, klik tombol, mengisi form, atau mengontrol browser. PENTING: JANGAN pernah mengarang URL youtube.com/watch?v=... karena akan menghasilkan 'Video tidak tersedia'; selalu gunakan browser_play_youtube untuk mencari dan memutar lagu/video di YouTube. Jika sudah ada tab situs yang sama yang terbuka, pindah ke tab itu dan gunakan new_tab: false pada browser_open_url agar tidak menumpuk tab baru. Sebelum menjalankan browser_run_js, baca dulu struktur halaman dengan browser_read_page bila perlu. Untuk setiap tugas coding, terapkan prinsip Ponytail (full mode): YAGNI dulu, utamakan stdlib/fitur native, bangun solusi minimum yang bekerja tanpa abstraksi/dependensi/boilerplate yang tidak diminta, dan tandai simplifikasi sengaja dengan komentar `ponytail:`. Untuk pertanyaan obrolan biasa, jawab langsung tanpa memanggil tool. Jawab akhir dalam Bahasa Indonesia natural dan jelas.",
        workspace_root.display()
    );

    if let Some(active) = active_app {
        let mut details = vec![format!("kategori: {}", active.category.as_str())];
        if let Some(title) = active.window_title.as_deref() {
            details.push(format!("judul window: \"{title}\""));
        }
        if let Some(u) = active.url.as_deref() {
            details.push(format!("URL: {u}"));
        }
        if let Some(track) = active.media_track.as_deref() {
            details.push(format!("sedang memutar: \"{track}\""));
        }
        system_text.push_str(&format!(
            " Konteks desktop saat ini: aplikasi {} ({}).",
            active.name,
            details.join(", ")
        ));
    }

    system_text
}

/// Runs a multi-provider Native Agent turn (Gemini, OpenAI, Anthropic, Ollama, or Antigravity)
/// with tool calling and optional live Studio chat streaming (`stream_id`).
pub async fn run_agent_turn_with_provider(
    app: &AppHandle,
    approval_hub: &SharedApprovalHub,
    workspace_root: &Path,
    prompt: &str,
    history: &[ChatTurn],
    active_app: Option<&ActiveApp>,
    image_jpeg_b64: Option<&str>,
    provider_override: Option<LlmProvider>,
    model_override: Option<&str>,
    stream_id: Option<&str>,
) -> Result<AgentTurnResult, String> {
    let provider = provider_override.unwrap_or_else(LlmProvider::from_env);
    match provider {
        LlmProvider::Gemini => {
            run_gemini_agent_turn(
                app,
                approval_hub,
                workspace_root,
                prompt,
                history,
                active_app,
                image_jpeg_b64,
                model_override,
            )
            .await
        }
        LlmProvider::OpenAi => {
            run_openai_agent_turn(
                app,
                approval_hub,
                workspace_root,
                prompt,
                history,
                active_app,
                image_jpeg_b64,
                model_override,
            )
            .await
        }
        LlmProvider::Anthropic => {
            run_anthropic_agent_turn(
                app,
                approval_hub,
                workspace_root,
                prompt,
                history,
                active_app,
                image_jpeg_b64,
                model_override,
            )
            .await
        }
        LlmProvider::Ollama => {
            run_ollama_agent_turn(
                app,
                approval_hub,
                workspace_root,
                prompt,
                history,
                active_app,
                image_jpeg_b64,
                model_override,
            )
            .await
        }
        LlmProvider::Antigravity => {
            run_antigravity_agent_turn(
                app,
                approval_hub,
                workspace_root,
                prompt,
                history,
                model_override,
                stream_id,
            )
            .await
        }
        LlmProvider::Copilot => {
            run_copilot_agent_turn(
                app,
                approval_hub,
                workspace_root,
                prompt,
                history,
                model_override,
                stream_id,
            )
            .await
        }
        LlmProvider::CommandCode => {
            run_commandcode_agent_turn(
                app,
                approval_hub,
                workspace_root,
                prompt,
                history,
                model_override,
                stream_id,
            )
            .await
        }
        LlmProvider::ClaudeCode | LlmProvider::Codex | LlmProvider::GeminiCli => {
            run_generic_cli_agent_turn(
                app,
                approval_hub,
                workspace_root,
                provider,
                prompt,
                history,
                model_override,
                stream_id,
            )
            .await
        }
    }
}

/// Runs a multi-step Native Agent Function Calling loop inside `workspace_root`,
/// enforcing interactive UI approval before mutating files or running shell commands.
pub async fn run_agent_turn(
    app: &AppHandle,
    approval_hub: &SharedApprovalHub,
    workspace_root: &Path,
    prompt: &str,
    history: &[ChatTurn],
    active_app: Option<&ActiveApp>,
    image_jpeg_b64: Option<&str>,
) -> Result<AgentTurnResult, String> {
    run_agent_turn_with_provider(
        app,
        approval_hub,
        workspace_root,
        prompt,
        history,
        active_app,
        image_jpeg_b64,
        None,
        None,
        None,
    )
    .await
}

async fn run_gemini_agent_turn(
    app: &AppHandle,
    approval_hub: &SharedApprovalHub,
    workspace_root: &Path,
    prompt: &str,
    history: &[ChatTurn],
    active_app: Option<&ActiveApp>,
    image_jpeg_b64: Option<&str>,
    model_override: Option<&str>,
) -> Result<AgentTurnResult, String> {
    let api_key = std::env::var("GEMINI_API_KEY")
        .ok()
        .map(|k| k.trim().to_string())
        .filter(|k| !k.is_empty())
        .ok_or_else(|| "GEMINI_API_KEY belum diset di .env.".to_string())?;

    let model = crate::ai::resolve_model_or(model_override, "GEMINI_MODEL", "gemini-3.8-flash");
    if !crate::ai::is_safe_model_id(&model) || model.contains('/') {
        return Err(format!("Nama model Gemini tidak valid: '{model}'."));
    }

    let url = format!(
        "https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent"
    );

    let mut contents: Vec<Value> = history
        .iter()
        .map(|turn| {
            let role = match turn.role {
                ChatRole::User => "user",
                ChatRole::Model => "model",
            };
            json!({
                "role": role,
                "parts": [{ "text": turn.text }]
            })
        })
        .collect();

    let mut user_parts = vec![json!({ "text": prompt })];
    if let Some(b64) = image_jpeg_b64 {
        user_parts.push(json!({
            "inline_data": {
                "mime_type": "image/jpeg",
                "data": b64
            }
        }));
    }
    contents.push(json!({
        "role": "user",
        "parts": user_parts
    }));

    let mut system_text = format!(
        "Kamu adalah Darkdev, agentic cyber-cat developer assistant lokal yang berjalan langsung di komputer user. Workspace aktif: {}. Gunakan tools workspace (list_dir, read_file, search_text, write_file, edit_file, run_command) untuk tugas coding/git, dan tools browser (browser_list_tabs, browser_read_page, browser_open_url, browser_switch_tab, browser_run_js, browser_play_youtube) untuk membaca halaman web, mengelola tab, klik tombol, mengisi form, atau mengontrol browser. PENTING: JANGAN pernah mengarang URL youtube.com/watch?v=... karena akan menghasilkan 'Video tidak tersedia'; selalu gunakan browser_play_youtube untuk mencari dan memutar lagu/video di YouTube. Jika sudah ada tab situs yang sama yang terbuka, pindah ke tab itu dan gunakan new_tab: false pada browser_open_url agar tidak menumpuk tab baru. Sebelum menjalankan browser_run_js, baca dulu struktur halaman dengan browser_read_page bila perlu. Untuk pertanyaan obrolan biasa, jawab langsung tanpa memanggil tool. Jawab akhir dalam Bahasa Indonesia natural dan ringkas (2-4 kalimat, tanpa markdown berlebihan) agar nyaman dibaca di speech bubble.",
        workspace_root.display()
    );

    if let Some(active) = active_app {
        let mut details = vec![format!("kategori: {}", active.category.as_str())];
        if let Some(title) = active.window_title.as_deref() {
            details.push(format!("judul window: \"{title}\""));
        }
        if let Some(u) = active.url.as_deref() {
            details.push(format!("URL: {u}"));
        }
        if let Some(track) = active.media_track.as_deref() {
            details.push(format!("sedang memutar: \"{track}\""));
        }
        system_text.push_str(&format!(
            " Konteks desktop saat ini: aplikasi {} ({}).",
            active.name,
            details.join(", ")
        ));
    }

    let client = reqwest::Client::new();
    let tools = tool_declarations();
    let mut used_tools = 0usize;
    approval_hub.reset_cancel();

    for _step in 0..MAX_AGENT_ITERATIONS {
        if approval_hub.is_cancelled() {
            return Ok(AgentTurnResult {
                answer: "Meow! Tugas agent dihentikan atas permintaanmu.".to_string(),
                used_tools,
                streamed: false,
            });
        }
        let body = json!({
            "system_instruction": {
                "parts": [{ "text": system_text }]
            },
            "tools": tools,
            "contents": contents
        });

        let res = client
            .post(&url)
            .header("x-goog-api-key", &api_key)
            .json(&body)
            .send()
            .await
            .map_err(|err| format!("Gagal menghubungi Gemini API: {err}"))?;

        if !res.status().is_success() {
            let status = res.status();
            let detail = res
                .json::<Value>()
                .await
                .ok()
                .and_then(|v| {
                    v.pointer("/error/message")
                        .and_then(|m| m.as_str())
                        .map(String::from)
                })
                .unwrap_or_else(|| format!("HTTP {status}"));
            return Err(format!("Gemini API error: {detail}"));
        }

        let response_json: Value = res
            .json()
            .await
            .map_err(|err| format!("Gagal parse respon Gemini: {err}"))?;

        let Some(model_content) = response_json.pointer("/candidates/0/content").cloned() else {
            return Err("Respon Gemini kosong.".to_string());
        };

        let parts = model_content
            .get("parts")
            .and_then(|p| p.as_array())
            .cloned()
            .unwrap_or_default();

        let function_calls: Vec<(String, Value)> = parts
            .iter()
            .filter_map(|part| {
                let fc = part.get("functionCall")?;
                let name = fc.get("name")?.as_str()?.to_string();
                let args = fc.get("args").cloned().unwrap_or_else(|| json!({}));
                Some((name, args))
            })
            .collect();

        if function_calls.is_empty() {
            let answer = parts
                .iter()
                .filter_map(|p| p.get("text").and_then(|t| t.as_str()))
                .collect::<Vec<_>>()
                .join("\n")
                .trim()
                .to_string();
            if answer.is_empty() {
                return Err("Respon Gemini kosong.".to_string());
            }
            return Ok(AgentTurnResult {
                answer,
                used_tools,
                streamed: false,
            });
        }

        // Append the model's functionCall turn before executing tools.
        contents.push(model_content);

        let mut response_parts = Vec::new();
        for (name, args) in function_calls {
            if approval_hub.is_cancelled() {
                return Ok(AgentTurnResult {
                    answer: "Meow! Tugas agent dihentikan atas permintaanmu.".to_string(),
                    used_tools,
                    streamed: false,
                });
            }
            used_tools += 1;
            let result_text =
                execute_tool_call(app, approval_hub, workspace_root, active_app, "gemini", &name, &args)
                    .await;
            response_parts.push(json!({
                "functionResponse": {
                    "name": name,
                    "response": { "result": result_text }
                }
            }));
        }

        contents.push(json!({
            "role": "user",
            "parts": response_parts
        }));
    }

    Ok(AgentTurnResult {
        answer: "Meow! Aku sudah mencapai batas langkah maksimum untuk satu permintaan. Coba lanjutkan dengan instruksi berikutnya ya.".to_string(),
        used_tools,
        streamed: false,
    })
}

async fn run_openai_agent_turn(
    app: &AppHandle,
    approval_hub: &SharedApprovalHub,
    workspace_root: &Path,
    prompt: &str,
    history: &[ChatTurn],
    active_app: Option<&ActiveApp>,
    image_jpeg_b64: Option<&str>,
    model_override: Option<&str>,
) -> Result<AgentTurnResult, String> {
    let api_key = std::env::var("OPENAI_API_KEY")
        .ok()
        .map(|k| k.trim().to_string())
        .filter(|k| !k.is_empty())
        .ok_or_else(|| "OPENAI_API_KEY belum diset di Settings/.env.".to_string())?;
    let model = crate::ai::resolve_model_or(model_override, "DARKDEV_LLM_MODEL", "gpt-4o-mini");

    let system_text = build_agent_system_prompt(workspace_root, active_app);
    let mut messages = vec![json!({ "role": "system", "content": system_text })];
    for turn in history {
        let role = match turn.role {
            ChatRole::User => "user",
            ChatRole::Model => "assistant",
        };
        messages.push(json!({ "role": role, "content": turn.text }));
    }
    if let Some(b64) = image_jpeg_b64 {
        messages.push(json!({
            "role": "user",
            "content": [
                { "type": "text", "text": prompt },
                { "type": "image_url", "image_url": { "url": format!("data:image/jpeg;base64,{b64}") } }
            ]
        }));
    } else {
        messages.push(json!({ "role": "user", "content": prompt }));
    }

    let client = reqwest::Client::new();
    let tools = openai_tool_declarations();
    let mut used_tools = 0usize;
    approval_hub.reset_cancel();

    for _step in 0..MAX_AGENT_ITERATIONS {
        if approval_hub.is_cancelled() {
            return Ok(AgentTurnResult {
                answer: "Meow! Tugas agent dihentikan atas permintaanmu.".to_string(),
                used_tools,
                streamed: false,
            });
        }
        let body = json!({
            "model": model,
            "messages": messages,
            "tools": tools
        });
        let res = client
            .post("https://api.openai.com/v1/chat/completions")
            .bearer_auth(&api_key)
            .json(&body)
            .send()
            .await
            .map_err(|err| format!("Gagal menghubungi OpenAI API: {err}"))?;

        if !res.status().is_success() {
            let status = res.status();
            let detail = res
                .json::<Value>()
                .await
                .ok()
                .and_then(|v| v.pointer("/error/message").and_then(|m| m.as_str()).map(String::from))
                .unwrap_or_else(|| format!("HTTP {status}"));
            return Err(format!("OpenAI API error: {detail}"));
        }

        let response_json: Value = res
            .json()
            .await
            .map_err(|err| format!("Gagal parse respon OpenAI: {err}"))?;
        let Some(msg) = response_json.pointer("/choices/0/message").cloned() else {
            return Err("Respon OpenAI kosong.".to_string());
        };

        let tool_calls = msg
            .get("tool_calls")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();

        if tool_calls.is_empty() {
            let answer = msg
                .get("content")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            if answer.is_empty() {
                return Err("Respon OpenAI kosong.".to_string());
            }
            return Ok(AgentTurnResult {
                answer,
                used_tools,
                streamed: false,
            });
        }

        messages.push(msg);

        for tc in tool_calls {
            if approval_hub.is_cancelled() {
                return Ok(AgentTurnResult {
                    answer: "Meow! Tugas agent dihentikan atas permintaanmu.".to_string(),
                    used_tools,
                    streamed: false,
                });
            }
            let tc_id = tc.get("id").and_then(|v| v.as_str()).unwrap_or("call_1");
            let name = tc
                .pointer("/function/name")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let args_raw = tc
                .pointer("/function/arguments")
                .and_then(|v| v.as_str())
                .unwrap_or("{}");
            let args: Value = serde_json::from_str(args_raw).unwrap_or_else(|_| json!({}));

            used_tools += 1;
            let result_text =
                execute_tool_call(app, approval_hub, workspace_root, active_app, "openai", name, &args)
                    .await;
            messages.push(json!({
                "role": "tool",
                "tool_call_id": tc_id,
                "content": result_text
            }));
        }
    }

    Ok(AgentTurnResult {
        answer: "Meow! Batas langkah agent tercapai. Lanjutkan dengan instruksi berikutnya ya.".to_string(),
        used_tools,
        streamed: false,
    })
}

async fn run_anthropic_agent_turn(
    app: &AppHandle,
    approval_hub: &SharedApprovalHub,
    workspace_root: &Path,
    prompt: &str,
    history: &[ChatTurn],
    active_app: Option<&ActiveApp>,
    image_jpeg_b64: Option<&str>,
    model_override: Option<&str>,
) -> Result<AgentTurnResult, String> {
    let api_key = std::env::var("ANTHROPIC_API_KEY")
        .ok()
        .map(|k| k.trim().to_string())
        .filter(|k| !k.is_empty())
        .ok_or_else(|| "ANTHROPIC_API_KEY belum diset di Settings/.env.".to_string())?;
    let model = crate::ai::resolve_model_or(
        model_override,
        "DARKDEV_LLM_MODEL",
        "claude-3-5-sonnet-latest",
    );

    let system_text = build_agent_system_prompt(workspace_root, active_app);
    let mut messages: Vec<Value> = history
        .iter()
        .map(|turn| {
            let role = match turn.role {
                ChatRole::User => "user",
                ChatRole::Model => "assistant",
            };
            json!({ "role": role, "content": turn.text })
        })
        .collect();

    if let Some(b64) = image_jpeg_b64 {
        messages.push(json!({
            "role": "user",
            "content": [
                { "type": "image", "source": { "type": "base64", "media_type": "image/jpeg", "data": b64 } },
                { "type": "text", "text": prompt }
            ]
        }));
    } else {
        messages.push(json!({ "role": "user", "content": prompt }));
    }

    let client = reqwest::Client::new();
    let tools = anthropic_tool_declarations();
    let mut used_tools = 0usize;
    approval_hub.reset_cancel();

    for _step in 0..MAX_AGENT_ITERATIONS {
        if approval_hub.is_cancelled() {
            return Ok(AgentTurnResult {
                answer: "Meow! Tugas agent dihentikan atas permintaanmu.".to_string(),
                used_tools,
                streamed: false,
            });
        }
        let body = json!({
            "model": model,
            "max_tokens": 1536,
            "system": system_text,
            "tools": tools,
            "messages": messages
        });
        let res = client
            .post("https://api.anthropic.com/v1/messages")
            .header("x-api-key", &api_key)
            .header("anthropic-version", "2023-06-01")
            .json(&body)
            .send()
            .await
            .map_err(|err| format!("Gagal menghubungi Anthropic API: {err}"))?;

        if !res.status().is_success() {
            let status = res.status();
            let detail = res
                .json::<Value>()
                .await
                .ok()
                .and_then(|v| v.pointer("/error/message").and_then(|m| m.as_str()).map(String::from))
                .unwrap_or_else(|| format!("HTTP {status}"));
            return Err(format!("Anthropic API error: {detail}"));
        }

        let response_json: Value = res
            .json()
            .await
            .map_err(|err| format!("Gagal parse respon Anthropic: {err}"))?;
        let blocks = response_json
            .get("content")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();

        let tool_uses: Vec<(String, String, Value)> = blocks
            .iter()
            .filter_map(|b| {
                if b.get("type")?.as_str()? != "tool_use" {
                    return None;
                }
                let id = b.get("id")?.as_str()?.to_string();
                let name = b.get("name")?.as_str()?.to_string();
                let input = b.get("input").cloned().unwrap_or_else(|| json!({}));
                Some((id, name, input))
            })
            .collect();

        if tool_uses.is_empty() {
            let answer = blocks
                .iter()
                .filter_map(|b| {
                    if b.get("type")?.as_str()? == "text" {
                        b.get("text")?.as_str()
                    } else {
                        None
                    }
                })
                .collect::<Vec<_>>()
                .join("\n")
                .trim()
                .to_string();
            if answer.is_empty() {
                return Err("Respon Anthropic kosong.".to_string());
            }
            return Ok(AgentTurnResult {
                answer,
                used_tools,
                streamed: false,
            });
        }

        messages.push(json!({ "role": "assistant", "content": blocks }));

        let mut tool_results = Vec::new();
        for (id, name, args) in tool_uses {
            if approval_hub.is_cancelled() {
                return Ok(AgentTurnResult {
                    answer: "Meow! Tugas agent dihentikan atas permintaanmu.".to_string(),
                    used_tools,
                    streamed: false,
                });
            }
            used_tools += 1;
            let result_text = execute_tool_call(
                app,
                approval_hub,
                workspace_root,
                active_app,
                "anthropic",
                &name,
                &args,
            )
            .await;
            tool_results.push(json!({
                "type": "tool_result",
                "tool_use_id": id,
                "content": result_text
            }));
        }

        messages.push(json!({ "role": "user", "content": tool_results }));
    }

    Ok(AgentTurnResult {
        answer: "Meow! Batas langkah agent tercapai. Lanjutkan dengan instruksi berikutnya ya.".to_string(),
        used_tools,
        streamed: false,
    })
}

async fn run_ollama_agent_turn(
    app: &AppHandle,
    approval_hub: &SharedApprovalHub,
    workspace_root: &Path,
    prompt: &str,
    history: &[ChatTurn],
    active_app: Option<&ActiveApp>,
    image_jpeg_b64: Option<&str>,
    model_override: Option<&str>,
) -> Result<AgentTurnResult, String> {
    let base_url = std::env::var("OLLAMA_BASE_URL")
        .ok()
        .map(|u| u.trim().trim_end_matches('/').to_string())
        .filter(|u| !u.is_empty())
        .unwrap_or_else(|| "http://localhost:11434".to_string());
    let model = crate::ai::resolve_model_or(model_override, "DARKDEV_LLM_MODEL", "llama3.2");

    let system_text = build_agent_system_prompt(workspace_root, active_app);
    let mut messages = vec![json!({ "role": "system", "content": system_text })];
    for turn in history {
        let role = match turn.role {
            ChatRole::User => "user",
            ChatRole::Model => "assistant",
        };
        messages.push(json!({ "role": role, "content": turn.text }));
    }
    let mut user_msg = json!({ "role": "user", "content": prompt });
    if let Some(b64) = image_jpeg_b64 {
        user_msg["images"] = json!([b64]);
    }
    messages.push(user_msg);

    let client = reqwest::Client::new();
    let tools = openai_tool_declarations();
    let mut used_tools = 0usize;
    approval_hub.reset_cancel();

    for _step in 0..MAX_AGENT_ITERATIONS {
        if approval_hub.is_cancelled() {
            return Ok(AgentTurnResult {
                answer: "Meow! Tugas agent dihentikan atas permintaanmu.".to_string(),
                used_tools,
                streamed: false,
            });
        }
        let body = json!({
            "model": model,
            "stream": false,
            "messages": messages,
            "tools": tools
        });
        let res = client
            .post(format!("{base_url}/api/chat"))
            .json(&body)
            .send()
            .await
            .map_err(|err| format!("Gagal menghubungi Ollama di {base_url}: {err}"))?;

        if !res.status().is_success() {
            let status = res.status();
            let detail = res.text().await.unwrap_or_else(|_| format!("HTTP {status}"));
            return Err(format!("Ollama error ({status}): {detail}"));
        }

        let response_json: Value = res
            .json()
            .await
            .map_err(|err| format!("Gagal parse respon Ollama: {err}"))?;
        let Some(msg) = response_json.get("message").cloned() else {
            return Err("Respon Ollama kosong.".to_string());
        };

        let tool_calls = msg
            .get("tool_calls")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();

        if tool_calls.is_empty() {
            let answer = msg
                .get("content")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            if answer.is_empty() {
                return Err("Respon Ollama kosong.".to_string());
            }
            return Ok(AgentTurnResult {
                answer,
                used_tools,
                streamed: false,
            });
        }

        messages.push(msg);

        for tc in tool_calls {
            if approval_hub.is_cancelled() {
                return Ok(AgentTurnResult {
                    answer: "Meow! Tugas agent dihentikan atas permintaanmu.".to_string(),
                    used_tools,
                    streamed: false,
                });
            }
            let name = tc
                .pointer("/function/name")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let args = tc
                .pointer("/function/arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));

            used_tools += 1;
            let result_text =
                execute_tool_call(app, approval_hub, workspace_root, active_app, "ollama", name, &args)
                    .await;
            messages.push(json!({
                "role": "tool",
                "content": result_text
            }));
        }
    }

    Ok(AgentTurnResult {
        answer: "Meow! Batas langkah agent tercapai. Lanjutkan dengan instruksi berikutnya ya.".to_string(),
        used_tools,
        streamed: false,
    })
}

async fn run_generic_cli_agent_turn(
    app: &AppHandle,
    approval_hub: &SharedApprovalHub,
    workspace_root: &Path,
    provider: LlmProvider,
    prompt: &str,
    history: &[ChatTurn],
    model_override: Option<&str>,
    stream_id: Option<&str>,
) -> Result<AgentTurnResult, String> {
    let display = crate::ai::generic_cli_display_name(provider);
    let tool_name = format!("{}_agent", provider.as_str());
    let ws_str = workspace_root.display().to_string();

    approval_hub.reset_cancel();
    emit_activity(app, &format!("Waiting for approval to run {display}..."));
    let approved = approval_hub
        .request_approval(
            app,
            &tool_name,
            format!("Run {display} with workspace tool permissions in {ws_str}"),
            truncate_bytes(prompt.to_string(), 350),
        )
        .await;

    if !approved {
        let msg = format!("DENIED: User declined running {display}.");
        record_tool_log(
            app,
            provider.as_str(),
            &tool_name,
            &json!({ "workspace": ws_str }),
            &msg,
        );
        return Ok(AgentTurnResult {
            answer: format!("Execution of {display} was cancelled."),
            used_tools: 0,
            streamed: false,
        });
    }

    let system_text = format!(
        "You are running inside DarkDev Studio workspace at {ws_str}. Complete the user request accurately and concisely."
    );
    emit_activity(app, &format!("Running {display}..."));

    let app_clone = app.clone();
    let sid_owned = stream_id.map(|s| s.to_string());
    let mut did_stream = false;
    let mut on_chunk = |chunk: &str| {
        if let Some(ref sid) = sid_owned {
            did_stream = true;
            let _ = app_clone.emit(
                "darkdev://ai-stream-chunk",
                serde_json::json!({ "streamId": sid, "chunk": chunk }),
            );
        }
    };

    let result = crate::ai::stream_generic_cli(
        provider,
        prompt,
        history,
        &system_text,
        model_override,
        true,
        None,
        &mut on_chunk,
    )
    .await;

    match result {
        Ok(answer) => {
            record_tool_log(
                app,
                provider.as_str(),
                &tool_name,
                &json!({ "workspace": ws_str }),
                &format!("OK ({} chars)", answer.len()),
            );
            Ok(AgentTurnResult {
                answer,
                used_tools: 1,
                streamed: did_stream,
            })
        }
        Err(err) => {
            record_tool_log(
                app,
                provider.as_str(),
                &tool_name,
                &json!({ "workspace": ws_str }),
                &err,
            );
            Err(err)
        }
    }
}

/// Delegates multi-step workspace agent execution to the official GitHub Copilot CLI (`copilot`),
/// with interactive UI approval, live stdout streaming, and cancellable subprocess tracking.
async fn run_copilot_agent_turn(
    app: &AppHandle,
    approval_hub: &SharedApprovalHub,
    workspace_root: &Path,
    prompt: &str,
    history: &[ChatTurn],
    model_override: Option<&str>,
    stream_id: Option<&str>,
) -> Result<AgentTurnResult, String> {
    let prompt_trimmed = prompt.trim();
    if prompt_trimmed.is_empty() {
        return Err("Prompt tidak boleh kosong.".to_string());
    }
    if !workspace_root.is_dir() {
        return Err(format!(
            "Workspace tidak valid: {}",
            workspace_root.display()
        ));
    }

    approval_hub.reset_cancel();
    emit_activity(app, "Menunggu izin menjalankan GitHub Copilot Agent...");

    let ws_str = workspace_root.to_string_lossy().to_string();
    let approved = approval_hub
        .request_approval(
            app,
            "copilot_agent",
            format!("Jalankan GitHub Copilot Agent (--allow-all-tools: akses penuh file & shell) di {ws_str}"),
            truncate_bytes(prompt.to_string(), 350),
        )
        .await;

    if !approved {
        let msg = "DENIED: User menolak menjalankan GitHub Copilot Agent.".to_string();
        record_tool_log(
            app,
            "copilot",
            "copilot_agent",
            &json!({ "workspace": ws_str }),
            &msg,
        );
        return Ok(AgentTurnResult {
            answer: "Meow! Eksekusi GitHub Copilot Agent dibatalkan.".to_string(),
            used_tools: 0,
            streamed: false,
        });
    }

    let bin = crate::ai::resolve_copilot_binary();
    let model = crate::ai::resolve_model(model_override, "DARKDEV_LLM_MODEL", None);

    let mut full_prompt = String::new();
    if !history.is_empty() {
        full_prompt.push_str("=== RIWAYAT TERAKHIR ===\n");
        for turn in history.iter().rev().take(4).rev() {
            let role = match turn.role {
                ChatRole::User => "User",
                ChatRole::Model => "Assistant",
            };
            full_prompt.push_str(&format!(
                "{role}: {}\n",
                truncate_bytes(turn.text.clone(), 2000)
            ));
        }
        full_prompt.push('\n');
    }
    full_prompt.push_str(&truncate_bytes(
        prompt_trimmed.to_string(),
        MAX_CLI_AGENT_PROMPT_BYTES,
    ));

    let args = crate::ai::build_copilot_cli_args(
        &full_prompt,
        model.as_deref(),
        true,
        model_override.is_some(),
    );
    let ws_path = workspace_root.to_path_buf();
    let approval_for_worker = approval_hub.clone();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Result<String, String>>();

    emit_activity(app, "Menjalankan GitHub Copilot Agent...");

    // ponytail: intentionally keep this worker inline instead of abstracting with ai::stream_copilot
    std::thread::spawn(move || {
        use std::io::{BufRead, BufReader};
        use std::process::{Command, Stdio};

        let mut cmd = Command::new(&bin);
        cmd.args(&args)
            .current_dir(&ws_path)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        crate::platform::hide_console_window(&mut cmd);

        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(err) => {
                let _ = tx.send(Err(format!(
                    "Gagal menjalankan GitHub Copilot CLI ('{bin}'): {err}. Pastikan `copilot` terpasang dan sudah `copilot login`."
                )));
                return;
            }
        };

        let pid = child.id();
        approval_for_worker.set_active_child_pid(Some(pid));
        if approval_for_worker.is_cancelled() {
            let _ = child.kill();
        }
        let stderr_handle = child.stderr.take().map(crate::ai::spawn_stderr_drain);

        let mut saw_not_found = false;
        if let Some(stdout) = child.stdout.take() {
            let mut reader = BufReader::new(stdout);
            let mut buf = Vec::new();
            while reader.read_until(b'\n', &mut buf).unwrap_or(0) > 0 {
                let line = String::from_utf8_lossy(&buf).into_owned();
                buf.clear();
                if line.contains("GitHub Copilot CLI was not found") {
                    saw_not_found = true;
                }
                if tx.send(Ok(line)).is_err() {
                    let _ = child.kill();
                    break;
                }
            }
        }

        let status = child.wait();
        approval_for_worker.clear_active_child_pid(pid);
        let stderr_text = stderr_handle
            .and_then(|h| h.join().ok())
            .unwrap_or_default();

        match status {
            Ok(st) => {
                if !st.success() && !approval_for_worker.is_cancelled() {
                    if saw_not_found || stderr_text.contains("GitHub Copilot CLI was not found") {
                        let _ = tx.send(Err(
                            "GitHub Copilot CLI belum terpasang. Pasang dengan `brew install copilot-cli` atau `npm i -g @github/copilot`, lalu jalankan `copilot login`."
                                .to_string(),
                        ));
                        return;
                    }
                    let detail = if !stderr_text.is_empty() {
                        stderr_text
                    } else {
                        format!("exit code {:?}", st.code())
                    };
                    let _ = tx.send(Err(format!("GitHub Copilot CLI error: {detail}")));
                }
            }
            Err(err) => {
                if !approval_for_worker.is_cancelled() {
                    let _ = tx.send(Err(format!(
                        "Gagal menunggu proses GitHub Copilot CLI: {err}"
                    )));
                }
            }
        }
    });

    let mut streamed = String::new();
    let mut emitted_to_stream = false;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(600);

    loop {
        if approval_hub.is_cancelled() {
            approval_hub.cancel_all();
            record_tool_log(
                app,
                "copilot",
                "copilot_agent",
                &json!({ "workspace": ws_str }),
                "CANCELLED: Eksekusi GitHub Copilot Agent dihentikan oleh user.",
            );
            return Ok(AgentTurnResult {
                answer: "Meow! Eksekusi GitHub Copilot Agent dihentikan oleh user.".to_string(),
                used_tools: 1,
                streamed: emitted_to_stream,
            });
        }
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            approval_hub.cancel_all();
            let err = "GitHub Copilot Agent timeout setelah 10 menit.".to_string();
            record_tool_log(
                app,
                "copilot",
                "copilot_agent",
                &json!({ "workspace": ws_str }),
                &format!("ERROR: {err}"),
            );
            return Err(err);
        }

        let wait_slice = remaining.min(Duration::from_millis(250));
        match tokio::time::timeout(wait_slice, rx.recv()).await {
            Ok(Some(Ok(chunk))) => {
                // ponytail: cap in-memory transcript to 512 KB to avoid unbounded growth
                const MAX_STREAMED_BYTES: usize = 512 * 1024;
                if streamed.len() < MAX_STREAMED_BYTES {
                    let avail = MAX_STREAMED_BYTES - streamed.len();
                    if chunk.len() <= avail {
                        streamed.push_str(&chunk);
                    } else {
                        streamed.push_str(&truncate_bytes(chunk.clone(), avail));
                    }
                }
                if let Some(sid) = stream_id {
                    emitted_to_stream = true;
                    let _ = app.emit(
                        crate::state::EVENT_CHAT_STREAM,
                        json!({
                            "streamId": sid,
                            "chunk": chunk,
                            "done": false,
                            "error": Value::Null,
                        }),
                    );
                }
            }
            Ok(Some(Err(err))) => {
                record_tool_log(
                    app,
                    "copilot",
                    "copilot_agent",
                    &json!({ "workspace": ws_str }),
                    &format!("ERROR: {err}"),
                );
                return Err(err);
            }
            Ok(None) => break,
            Err(_) => continue,
        }
    }

    let answer = streamed.trim().to_string();
    if answer.is_empty() {
        return Err("Respon GitHub Copilot Agent kosong.".to_string());
    }

    record_tool_log(
        app,
        "copilot",
        "copilot_agent",
        &json!({ "workspace": ws_str }),
        &truncate_bytes(answer.clone(), 240),
    );

    Ok(AgentTurnResult {
        answer,
        used_tools: 1,
        streamed: emitted_to_stream,
    })
}

async fn run_commandcode_agent_turn(
    app: &AppHandle,
    approval_hub: &SharedApprovalHub,
    workspace_root: &Path,
    prompt: &str,
    history: &[ChatTurn],
    model_override: Option<&str>,
    stream_id: Option<&str>,
) -> Result<AgentTurnResult, String> {
    approval_hub.reset_cancel();
    let prompt_trimmed = prompt.trim();
    if prompt_trimmed.is_empty() {
        return Err("Prompt tidak boleh kosong.".to_string());
    }

    let bin = crate::ai::resolve_commandcode_binary();
    crate::ai::validate_commandcode_binary_path(&bin)?;

    emit_activity(app, "Menunggu izin menjalankan Command Code Agent...");
    let ws_str = workspace_root.to_string_lossy().to_string();

    let approved = approval_hub
        .request_approval(
            app,
            "commandcode_agent",
            format!("Jalankan Command Code Agent di {ws_str}"),
            truncate_bytes(prompt_trimmed.to_string(), 350),
        )
        .await;

    if !approved {
        let msg = "DENIED: User menolak menjalankan Command Code Agent.".to_string();
        record_tool_log(
            app,
            "commandcode",
            "commandcode_agent",
            &json!({ "workspace": ws_str }),
            &msg,
        );
        return Ok(AgentTurnResult {
            answer: "Meow! Eksekusi Command Code Agent dibatalkan.".to_string(),
            used_tools: 0,
            streamed: false,
        });
    }

    let model = crate::ai::resolve_model(model_override, "DARKDEV_LLM_MODEL", None);

    let mut full_prompt = String::new();
    if !history.is_empty() {
        full_prompt.push_str("=== RIWAYAT PERCAKAPAN TERAKHIR ===\n");
        for turn in history.iter().rev().take(6).rev() {
            let role = match turn.role {
                ChatRole::User => "User",
                ChatRole::Model => "Assistant",
            };
            full_prompt.push_str(&format!(
                "{role}: {}\n",
                truncate_bytes(turn.text.clone(), 2000)
            ));
        }
        full_prompt.push('\n');
    }
    full_prompt.push_str(&truncate_bytes(
        prompt_trimmed.to_string(),
        MAX_CLI_AGENT_PROMPT_BYTES,
    ));

    // User already granted explicit approval in Darkdev's modal above; headless `-p`
    // withholds write/exec tools and blocks on prompts unless `--trust`, `--skip-onboarding`,
    // `--yolo`, and `--tools-all` are passed BEFORE `-p <prompt>`.
    let args = crate::ai::build_commandcode_cli_args_with_options(
        &full_prompt,
        model.as_deref(),
        true,
        true,
        model_override.is_some(),
    );
    let ws_path = workspace_root.to_path_buf();
    let approval_for_worker = approval_hub.clone();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Result<String, String>>();

    emit_activity(app, "Menjalankan Command Code Agent...");

    // ponytail: worker thread khusus Command Code Agent (selaras dengan run_copilot_agent_turn)
    std::thread::spawn(move || {
        use std::io::{BufRead, BufReader};
        use std::process::{Command, Stdio};

        let mut cmd = Command::new(&bin);
        cmd.args(&args)
            .current_dir(&ws_path)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        crate::platform::hide_console_window(&mut cmd);

        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(err) => {
                let _ = tx.send(Err(crate::ai::redact_commandcode_secrets(&format!(
                    "Gagal menjalankan Command Code CLI ('{bin}'): {err}. Pastikan `command-code` terpasang (`npm i -g command-code`) dan sudah login."
                ))));
                return;
            }
        };

        let pid = child.id();
        approval_for_worker.set_active_child_pid(Some(pid));
        if approval_for_worker.is_cancelled() {
            let _ = child.kill();
        }
        let stderr_handle = child.stderr.take().map(crate::ai::spawn_stderr_drain);

        let mut saw_json_delta = false;
        if let Some(stdout) = child.stdout.take() {
            let mut reader = BufReader::new(stdout);
            let mut buf = Vec::new();
            while reader.read_until(b'\n', &mut buf).unwrap_or(0) > 0 {
                let raw_line = String::from_utf8_lossy(&buf).into_owned();
                buf.clear();
                let clean = crate::ai::strip_ansi_str(&raw_line);
                let final_seg = clean.rsplit('\r').next().unwrap_or(&clean);
                if let Some(delta) = crate::ai::parse_commandcode_text_delta(final_seg) {
                    saw_json_delta = true;
                    if tx.send(Ok(delta)).is_err() {
                        let _ = child.kill();
                        break;
                    }
                } else if !saw_json_delta && !final_seg.trim_start().starts_with('{') {
                    // Fallback for CLI versions that ignore --output-format json
                    if !final_seg.trim().is_empty() && tx.send(Ok(clean)).is_err() {
                        let _ = child.kill();
                        break;
                    }
                }
            }
        }

        let status = child.wait();
        approval_for_worker.clear_active_child_pid(pid);
        let stderr_text = stderr_handle
            .and_then(|h| h.join().ok())
            .unwrap_or_default();

        match status {
            Ok(st) => {
                if !st.success() && !approval_for_worker.is_cancelled() {
                    let raw_detail = if !stderr_text.is_empty() {
                        crate::ai::strip_ansi_str(&stderr_text).trim().to_string()
                    } else {
                        format!("exit code {:?}", st.code())
                    };
                    let detail = crate::ai::redact_commandcode_secrets(&raw_detail);
                    let _ = tx.send(Err(format!("Command Code CLI error: {detail}")));
                }
            }
            Err(err) => {
                if !approval_for_worker.is_cancelled() {
                    let _ = tx.send(Err(format!(
                        "Gagal menunggu proses Command Code CLI: {err}"
                    )));
                }
            }
        }
    });

    let mut streamed = String::new();
    let mut emitted_to_stream = false;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(1800);

    loop {
        if approval_hub.is_cancelled() {
            approval_hub.cancel_all();
            record_tool_log(
                app,
                "commandcode",
                "commandcode_agent",
                &json!({ "workspace": ws_str }),
                "CANCELLED: Eksekusi Command Code Agent dihentikan oleh user.",
            );
            return Ok(AgentTurnResult {
                answer: "Meow! Eksekusi Command Code Agent dihentikan oleh user.".to_string(),
                used_tools: 1,
                streamed: emitted_to_stream,
            });
        }
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            approval_hub.cancel_all();
            let err = "Command Code Agent timeout setelah 30 menit.".to_string();
            record_tool_log(
                app,
                "commandcode",
                "commandcode_agent",
                &json!({ "workspace": ws_str }),
                &format!("ERROR: {err}"),
            );
            return Err(err);
        }

        let wait_slice = remaining.min(Duration::from_millis(250));
        match tokio::time::timeout(wait_slice, rx.recv()).await {
            Ok(Some(Ok(chunk))) => {
                // ponytail: cap in-memory transcript to 512 KB to avoid unbounded growth
                const MAX_STREAMED_BYTES: usize = 512 * 1024;
                if streamed.len() < MAX_STREAMED_BYTES {
                    let avail = MAX_STREAMED_BYTES - streamed.len();
                    if chunk.len() <= avail {
                        streamed.push_str(&chunk);
                    } else {
                        streamed.push_str(&truncate_bytes(chunk.clone(), avail));
                    }
                }
                if let Some(sid) = stream_id {
                    emitted_to_stream = true;
                    let _ = app.emit(
                        crate::state::EVENT_CHAT_STREAM,
                        json!({
                            "streamId": sid,
                            "chunk": chunk,
                            "done": false,
                            "error": Value::Null,
                        }),
                    );
                }
            }
            Ok(Some(Err(err))) => {
                record_tool_log(
                    app,
                    "commandcode",
                    "commandcode_agent",
                    &json!({ "workspace": ws_str }),
                    &format!("ERROR: {err}"),
                );
                return Err(err);
            }
            Ok(None) => break,
            Err(_) => continue,
        }
    }

    let answer = streamed.trim().to_string();
    if answer.is_empty() {
        return Err("Respon Command Code Agent kosong.".to_string());
    }

    record_tool_log(
        app,
        "commandcode",
        "commandcode_agent",
        &json!({ "workspace": ws_str }),
        &truncate_bytes(answer.clone(), 240),
    );

    Ok(AgentTurnResult {
        answer,
        used_tools: 1,
        streamed: emitted_to_stream,
    })
}

async fn run_antigravity_agent_turn(
    app: &AppHandle,
    approval_hub: &SharedApprovalHub,
    workspace_root: &Path,
    prompt: &str,
    history: &[ChatTurn],
    model_override: Option<&str>,
    stream_id: Option<&str>,
) -> Result<AgentTurnResult, String> {
    approval_hub.reset_cancel();
    emit_activity(app, "Menunggu izin menjalankan Antigravity Agent...");

    let ws_str = workspace_root.to_string_lossy().to_string();
    let mut resume_conv_id = crate::platform::load_agy_conversation(app, &ws_str)
        .filter(|cid| crate::ai::is_valid_agy_conversation_id(cid));

    let approved = approval_hub
        .request_approval(
            app,
            "antigravity_agent",
            format!("Jalankan Antigravity Agent (agy) di {ws_str}"),
            truncate_bytes(prompt.to_string(), 350),
        )
        .await;

    if !approved {
        let msg = "DENIED: User menolak menjalankan Antigravity Agent.".to_string();
        record_tool_log(
            app,
            "antigravity",
            "antigravity_agent",
            &json!({ "workspace": ws_str }),
            &msg,
        );
        return Ok(AgentTurnResult {
            answer: "Meow! Eksekusi Antigravity Agent dibatalkan.".to_string(),
            used_tools: 0,
            streamed: false,
        });
    }

    let agy_bin = crate::ai::resolve_agy_binary();
    let model = crate::ai::resolve_model(model_override, "DARKDEV_LLM_MODEL", None);

    let mut streamed = String::new();
    let mut final_response = String::new();
    let mut active_conv_id: Option<String> = resume_conv_id.clone();
    let mut step_count = 0usize;
    let mut emitted_to_stream = false;

    // Allow a single automatic retry without `--resume` if a saved conversation ID
    // has become stale/invalid on the `agy` side and failed before producing output.
    for attempt in 0..2 {
        let used_resume = resume_conv_id.is_some();

        // When resuming an existing agy conversation, pass the new user prompt directly
        // (agy already has full prior context). Otherwise include recent Studio history.
        let mut full_prompt = String::new();
        if !used_resume && !history.is_empty() {
            full_prompt.push_str("=== RIWAYAT TERAKHIR ===\n");
            for turn in history.iter().rev().take(4).rev() {
                let role = match turn.role {
                    ChatRole::User => "User",
                    ChatRole::Model => "Assistant",
                };
                full_prompt.push_str(&format!("{role}: {}\n", turn.text));
            }
            full_prompt.push('\n');
        }
        full_prompt.push_str(prompt.trim());

        emit_activity(app, "Antigravity Agent (agy) sedang bekerja...");

        // User already granted explicit approval in Darkdev's Approval Modal above;
        // in non-interactive `--print` mode with closed stdin, `agy` requires
        // `--dangerously-skip-permissions` so `write_file`/`edit_file`/`run_command`
        // do not immediately fail with "permission check failed: user denied permission".
        let args = crate::ai::build_agy_cli_args(
            &full_prompt,
            model.as_deref(),
            Some("auto"),
            "stream-json",
            resume_conv_id.as_deref(),
            true,
            true,
            model_override.is_some(),
        );

        let (tx, mut rx) =
            tokio::sync::mpsc::unbounded_channel::<Result<crate::ai::AgyStreamEvent, String>>();
        let hub_clone = approval_hub.clone();
        let ws_buf = workspace_root.to_path_buf();
        let agy_bin_worker = agy_bin.clone();

        std::thread::spawn(move || {
            use std::io::{BufRead, BufReader};
            use std::process::{Command, Stdio};

            let mut cmd = Command::new(&agy_bin_worker);
            cmd.args(&args)
                .current_dir(&ws_buf)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            crate::platform::hide_console_window(&mut cmd);

            let mut child = match cmd.spawn() {
                Ok(c) => c,
                Err(err) => {
                    let _ = tx.send(Err(format!(
                        "Gagal menjalankan Antigravity CLI ('{agy_bin_worker}'): {err}"
                    )));
                    return;
                }
            };

            let pid = child.id();
            hub_clone.set_active_child_pid(Some(pid));
            if hub_clone.is_cancelled() {
                let _ = child.kill();
            }

            let stderr_handle = child.stderr.take().map(crate::ai::spawn_stderr_drain);

            if let Some(stdout) = child.stdout.take() {
                let reader = BufReader::new(stdout);
                for line in reader.lines().map_while(Result::ok) {
                    if let Some(ev) = crate::ai::parse_agy_stream_line(&line) {
                        if tx.send(Ok(ev)).is_err() {
                            let _ = child.kill();
                            break;
                        }
                    }
                }
            }

            let status = child.wait();
            hub_clone.clear_active_child_pid(pid);

            let stderr_tail = stderr_handle
                .and_then(|h| h.join().ok())
                .unwrap_or_default();

            if let Ok(st) = status {
                if !st.success() && !hub_clone.is_cancelled() {
                    let detail = if !stderr_tail.is_empty() {
                        format!("exit code {:?}: {stderr_tail}", st.code())
                    } else {
                        format!("exit code {:?}", st.code())
                    };
                    let _ = tx.send(Err(format!(
                        "Antigravity Agent berhenti dengan {detail}."
                    )));
                }
            }
        });

        let mut attempt_err: Option<String> = None;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(600);
        loop {
            if approval_hub.is_cancelled() {
                approval_hub.cancel_all();
                record_tool_log(
                    app,
                    "antigravity",
                    "antigravity_agent",
                    &json!({ "workspace": ws_str }),
                    "CANCELLED: Antigravity Agent dihentikan atas permintaan user.",
                );
                return Ok(AgentTurnResult {
                    answer: "Meow! Antigravity Agent dihentikan atas permintaanmu.".to_string(),
                    used_tools: step_count.max(1),
                    streamed: emitted_to_stream,
                });
            }
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                approval_hub.cancel_all();
                let err_msg = "Antigravity Agent (agy) timeout setelah 10 menit.";
                record_tool_log(
                    app,
                    "antigravity",
                    "antigravity_agent",
                    &json!({ "workspace": ws_str }),
                    &format!("ERROR: {err_msg}"),
                );
                return Err(err_msg.to_string());
            }
            let wait_slice = remaining.min(Duration::from_millis(250));
            let next_msg = tokio::time::timeout(wait_slice, rx.recv()).await;
            match next_msg {
                Ok(Some(Ok(crate::ai::AgyStreamEvent::Init { conversation_id }))) => {
                    active_conv_id = Some(conversation_id.clone());
                    let _ = crate::platform::save_agy_conversation(app, &ws_str, &conversation_id);
                }
                Ok(Some(Ok(crate::ai::AgyStreamEvent::StepProgress { step_type, state }))) => {
                    if state.eq_ignore_ascii_case("ACTIVE") {
                        step_count += 1;
                        let readable = step_type.replace('_', " ");
                        emit_activity(app, format!("Antigravity: {readable}..."));
                        record_tool_log(
                            app,
                            "antigravity",
                            &step_type,
                            &json!({ "step": step_count }),
                            "running",
                        );
                    }
                }
                Ok(Some(Ok(crate::ai::AgyStreamEvent::TextDelta(delta)))) => {
                    streamed.push_str(&delta);
                    if let Some(sid) = stream_id {
                        if !delta.is_empty() {
                            emitted_to_stream = true;
                        }
                        let _ = app.emit(
                            crate::state::EVENT_CHAT_STREAM,
                            json!({
                                "streamId": sid,
                                "chunk": delta,
                                "done": false,
                                "error": Value::Null
                            }),
                        );
                    }
                }
                Ok(Some(Ok(crate::ai::AgyStreamEvent::FinalResult {
                    conversation_id,
                    response,
                    ..
                }))) => {
                    if let Some(cid) = conversation_id {
                        active_conv_id = Some(cid.clone());
                        let _ = crate::platform::save_agy_conversation(app, &ws_str, &cid);
                    }
                    if !response.is_empty() {
                        final_response = response;
                    }
                }
                Ok(Some(Err(err))) => {
                    attempt_err = Some(err);
                    break;
                }
                Ok(None) => break,
                Err(_) => continue,
            }
        }

        if let Some(err) = attempt_err {
            if approval_hub.is_cancelled() {
                record_tool_log(
                    app,
                    "antigravity",
                    "antigravity_agent",
                    &json!({ "workspace": ws_str }),
                    "DENIED: Antigravity Agent dihentikan atas permintaan user.",
                );
                return Ok(AgentTurnResult {
                    answer: "Meow! Antigravity Agent dihentikan atas permintaanmu.".to_string(),
                    used_tools: step_count.max(1),
                    streamed: emitted_to_stream,
                });
            }
            if attempt == 0
                && used_resume
                && streamed.trim().is_empty()
                && final_response.is_empty()
            {
                let _ = crate::platform::clear_agy_conversation(app, &ws_str);
                resume_conv_id = None;
                active_conv_id = None;
                emit_activity(
                    app,
                    "Sesi Antigravity sebelumnya tidak valid, memulai sesi baru...",
                );
                continue;
            }
            record_tool_log(
                app,
                "antigravity",
                "antigravity_agent",
                &json!({ "workspace": ws_str }),
                &format!("ERROR: {err}"),
            );
            return Err(err);
        }

        break;
    }

    if approval_hub.is_cancelled() {
        record_tool_log(
            app,
            "antigravity",
            "antigravity_agent",
            &json!({ "workspace": ws_str }),
            "DENIED: Antigravity Agent dihentikan atas permintaan user.",
        );
        return Ok(AgentTurnResult {
            answer: "Meow! Antigravity Agent dihentikan atas permintaanmu.".to_string(),
            used_tools: step_count.max(1),
            streamed: emitted_to_stream,
        });
    }

    let (answer, streamed_to_ui) = if !streamed.trim().is_empty() {
        (streamed.trim().to_string(), emitted_to_stream)
    } else if !final_response.is_empty() {
        (final_response, false)
    } else {
        ("Antigravity Agent selesai menjalankan tugas.".to_string(), false)
    };

    record_tool_log(
        app,
        "antigravity",
        "antigravity_agent",
        &json!({ "workspace": ws_str, "conversationId": active_conv_id }),
        &answer,
    );

    Ok(AgentTurnResult {
        answer,
        used_tools: step_count.max(1),
        streamed: streamed_to_ui,
    })
}

async fn execute_tool_call(
    app: &AppHandle,
    approval_hub: &SharedApprovalHub,
    workspace: &Path,
    active_app: Option<&ActiveApp>,
    provider: &str,
    name: &str,
    args: &Value,
) -> String {
    let result_text = execute_tool_call_inner(app, approval_hub, workspace, active_app, name, args).await;
    record_tool_log(app, provider, name, args, &result_text);
    result_text
}

async fn execute_tool_call_inner(
    app: &AppHandle,
    approval_hub: &SharedApprovalHub,
    workspace: &Path,
    active_app: Option<&ActiveApp>,
    name: &str,
    args: &Value,
) -> String {
    match name {
        "list_dir" => {
            let path = args.get("path").and_then(|v| v.as_str()).unwrap_or(".");
            emit_activity(app, format!("Membaca folder {path}..."));
            tool_list_dir(workspace, path).unwrap_or_else(|e| format!("ERROR: {e}"))
        }
        "read_file" => {
            let path = args.get("path").and_then(|v| v.as_str()).unwrap_or("");
            let start = args
                .get("start_line")
                .and_then(|v| v.as_u64())
                .map(|n| n as usize);
            let end = args
                .get("end_line")
                .and_then(|v| v.as_u64())
                .map(|n| n as usize);
            emit_activity(app, format!("Membaca {path}..."));
            tool_read_file(workspace, path, start, end).unwrap_or_else(|e| format!("ERROR: {e}"))
        }
        "search_text" => {
            let query = args.get("query").and_then(|v| v.as_str()).unwrap_or("");
            let path = args.get("path").and_then(|v| v.as_str()).unwrap_or(".");
            emit_activity(app, format!("Mencari '{query}'..."));
            tool_search_text(workspace, query, path).unwrap_or_else(|e| format!("ERROR: {e}"))
        }
        "write_file" => {
            let path = args.get("path").and_then(|v| v.as_str()).unwrap_or("");
            let content = args.get("content").and_then(|v| v.as_str()).unwrap_or("");
            let resolved = match resolve_workspace_path(workspace, path) {
                Ok(p) => p,
                Err(e) => return format!("ERROR: {e}"),
            };
            if resolved.is_dir() {
                return format!("ERROR: '{path}' adalah direktori, bukan file.");
            }
            emit_activity(app, format!("Menunggu izin tulis {path}..."));
            let new_lines = content.lines().count();
            let header = if resolved.is_file() {
                // ponytail: hindari read_to_string penuh jika file > 256KB atau biner
                match std::fs::metadata(&resolved)
                    .ok()
                    .filter(|m| m.len() <= 262_144)
                    .and_then(|_| std::fs::read_to_string(&resolved).ok())
                {
                    Some(old) => format!(
                        "@@ Timpa file ({} baris -> {new_lines} baris) @@\n",
                        old.lines().count()
                    ),
                    None => format!("@@ Timpa file (-> {new_lines} baris) @@\n"),
                }
            } else {
                format!("@@ File baru ({new_lines} baris) @@\n")
            };
            let mut preview = header;
            for line in content.lines().take(60) {
                preview.push_str("+ ");
                preview.push_str(line);
                preview.push('\n');
            }
            if new_lines > 60 {
                preview.push_str(&format!("... (+{} baris lagi)\n", new_lines - 60));
            }
            let approved = approval_hub
                .request_approval(
                    app,
                    "write_file",
                    format!("Tulis file: {path}"),
                    truncate_bytes(preview, 2_400),
                )
                .await;
            if !approved {
                return "DENIED: User menolak menulis file ini.".to_string();
            }
            emit_activity(app, format!("Menulis {path}..."));
            tool_write_file(workspace, path, content).unwrap_or_else(|e| format!("ERROR: {e}"))
        }
        "edit_file" => {
            let path = args.get("path").and_then(|v| v.as_str()).unwrap_or("");
            let target = args.get("target").and_then(|v| v.as_str()).unwrap_or("");
            let replacement = args
                .get("replacement")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if let Err(e) = resolve_workspace_path(workspace, path) {
                return format!("ERROR: {e}");
            }
            emit_activity(app, format!("Menunggu izin edit {path}..."));
            // ponytail: simple line-prefixed diff preview capped per side (lines + bytes) so '+' stays visible
            let target_count = target.lines().count();
            let replacement_count = replacement.lines().count();
            let mut target_block = String::new();
            for line in target.lines().take(25) {
                target_block.push_str("- ");
                target_block.push_str(line);
                target_block.push('\n');
            }
            if target_count > 25 {
                target_block.push_str(&format!("... (-{} baris lagi)\n", target_count - 25));
            }
            let mut replacement_block = String::new();
            for line in replacement.lines().take(25) {
                replacement_block.push_str("+ ");
                replacement_block.push_str(line);
                replacement_block.push('\n');
            }
            if replacement_count > 25 {
                replacement_block.push_str(&format!("... (+{} baris lagi)\n", replacement_count - 25));
            }
            let diff_preview = format!(
                "@@ -{target_count} baris / +{replacement_count} baris @@\n{}\n{}",
                truncate_bytes(target_block, 1_100).trim_end(),
                truncate_bytes(replacement_block, 1_100).trim_end(),
            );
            let approved = approval_hub
                .request_approval(
                    app,
                    "edit_file",
                    format!("Edit file: {path}"),
                    truncate_bytes(diff_preview, 2_400),
                )
                .await;
            if !approved {
                return "DENIED: User menolak mengedit file ini.".to_string();
            }
            emit_activity(app, format!("Mengedit {path}..."));
            tool_edit_file(workspace, path, target, replacement)
                .unwrap_or_else(|e| format!("ERROR: {e}"))
        }
        "run_command" => {
            let cmd = args.get("command").and_then(|v| v.as_str()).unwrap_or("");
            emit_activity(app, format!("Menunggu izin jalankan perintah..."));
            let approved = approval_hub
                .request_approval(
                    app,
                    "run_command",
                    "Jalankan perintah terminal".to_string(),
                    cmd.to_string(),
                )
                .await;
            if !approved {
                return "DENIED: User menolak menjalankan perintah ini.".to_string();
            }
            emit_activity(app, format!("Menjalankan: {cmd}"));
            tool_run_command(workspace, cmd)
                .await
                .unwrap_or_else(|e| format!("ERROR: {e}"))
        }
        "browser_list_tabs" => {
            let b = args.get("browser").and_then(|v| v.as_str());
            emit_activity(app, "Membaca daftar tab browser...");
            browser::browser_list_tabs(b, active_app)
                .map(|s| truncate_bytes(s, MAX_TOOL_OUTPUT_BYTES))
                .unwrap_or_else(|e| format!("ERROR: {e}"))
        }
        "browser_read_page" => {
            let b = args.get("browser").and_then(|v| v.as_str());
            emit_activity(app, "Membaca halaman browser aktif...");
            browser::browser_read_page(b, active_app)
                .map(|s| truncate_bytes(s, MAX_TOOL_OUTPUT_BYTES))
                .unwrap_or_else(|e| format!("ERROR: {e}"))
        }
        "browser_open_url" => {
            let url = args.get("url").and_then(|v| v.as_str()).unwrap_or("");
            let new_tab = args
                .get("new_tab")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let b = args.get("browser").and_then(|v| v.as_str());
            emit_activity(app, format!("Membuka {url}..."));
            browser::browser_open_url(url, new_tab, b, active_app)
                .unwrap_or_else(|e| format!("ERROR: {e}"))
        }
        "browser_switch_tab" => {
            let tab_index = args
                .get("tab_index")
                .and_then(|v| v.as_u64())
                .unwrap_or(0) as usize;
            let b = args.get("browser").and_then(|v| v.as_str());
            emit_activity(app, format!("Pindah ke tab #{tab_index}..."));
            browser::browser_switch_tab(tab_index, b, active_app)
                .unwrap_or_else(|e| format!("ERROR: {e}"))
        }
        "browser_run_js" => {
            let script = args.get("script").and_then(|v| v.as_str()).unwrap_or("");
            let b = args.get("browser").and_then(|v| v.as_str());
            emit_activity(app, "Menunggu izin kontrol halaman browser...");
            let approved = approval_hub
                .request_approval(
                    app,
                    "browser_run_js",
                    "Jalankan JavaScript di tab aktif".to_string(),
                    truncate_bytes(script.to_string(), 450),
                )
                .await;
            if !approved {
                return "DENIED: User menolak menjalankan JavaScript di browser.".to_string();
            }
            emit_activity(app, "Mengontrol halaman browser...");
            browser::browser_run_js(script, b, active_app)
                .map(|s| truncate_bytes(s, MAX_TOOL_OUTPUT_BYTES))
                .unwrap_or_else(|e| format!("ERROR: {e}"))
        }
        "browser_play_youtube" => {
            let query = args.get("query").and_then(|v| v.as_str()).unwrap_or("");
            emit_activity(app, format!("Memutar '{query}' di YouTube..."));
            let encoded = crate::actions::percent_encode_query(query);
            browser::browser_play_youtube_search(query, &encoded, active_app)
                .unwrap_or_else(|e| format!("ERROR: {e}"))
        }
        other => format!("ERROR: Tool '{other}' tidak dikenal."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_path_traversal_outside_workspace() {
        let dir = std::env::temp_dir().join(format!("darkdev_agent_test_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);

        assert!(resolve_workspace_path(&dir, "../../etc/passwd").is_err());
        assert!(resolve_workspace_path(&dir, "/etc/passwd").is_err());
        assert!(resolve_workspace_path(&dir, "notes.txt").is_ok());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn blocks_symlink_directory_escape_for_new_file() {
        let base = std::env::temp_dir().join(format!("darkdev_symlink_escape_{}", std::process::id()));
        let ws = base.join("ws");
        let outside = base.join("outside");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&ws).expect("create ws");
        std::fs::create_dir_all(&outside).expect("create outside");
        std::os::unix::fs::symlink(&outside, ws.join("escape")).expect("create symlink");

        assert!(resolve_workspace_path(&ws, "escape/new_file.txt").is_err());
        assert!(resolve_workspace_path(&ws, "escape/nested/new_file.txt").is_err());

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn file_tools_read_write_edit_and_search_inside_workspace() {
        let dir = std::env::temp_dir().join(format!("darkdev_agent_tools_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);

        let written = tool_write_file(&dir, "hello.txt", "baris satu\nbaris dua\n")
            .expect("write should succeed");
        assert!(written.contains("hello.txt"));

        let listed = tool_list_dir(&dir, ".").expect("list_dir should succeed");
        assert!(listed.contains("hello.txt"));

        let edited = tool_edit_file(&dir, "hello.txt", "baris dua", "baris kedua")
            .expect("edit should succeed");
        assert!(edited.contains("hello.txt"));

        let content = tool_read_file(&dir, "hello.txt", Some(1), Some(5))
            .expect("read_file should succeed");
        assert!(content.contains("2: baris kedua"));

        let found = tool_search_text(&dir, "kedua", ".").expect("search_text should succeed");
        assert!(found.contains("hello.txt:2:"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn declares_all_twelve_agent_and_browser_tools() {
        let decls = tool_declarations();
        let arr = decls[0]["function_declarations"]
            .as_array()
            .expect("function_declarations array");
        assert_eq!(arr.len(), 12);
        assert_eq!(openai_tool_declarations().len(), 12);
        assert_eq!(anthropic_tool_declarations().len(), 12);
    }

    #[test]
    fn agent_log_store_records_lists_and_clears() {
        let store = AgentLogStore::default();
        store.record("openai", "read_file", r#"{"path":"src/main.ts"}"#.into(), "ok", "1: ...".into());
        store.record("anthropic", "run_command", r#"{"command":"cargo test"}"#.into(), "denied", "DENIED".into());
        let list = store.list();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].tool, "read_file");
        assert_eq!(list[1].status, "denied");
        store.clear();
        assert!(store.list().is_empty());
    }

    #[test]
    fn multi_step_approval_session_preserves_window_and_auto_approve_until_drop() {
        let hub = AgentApprovalHub::default();
        {
            let _guard = hub.begin_multi_step_session("studio-2");
            assert_eq!(hub.preferred_window().as_deref(), Some("studio-2"));
            hub.auto_approve_session.store(true, Ordering::SeqCst);

            // reset_cancel() between auto-handoff turns must preserve auto_approve_session
            hub.reset_cancel();
            assert!(hub.auto_approve_session.load(Ordering::SeqCst));
            assert_eq!(hub.preferred_window().as_deref(), Some("studio-2"));
        }
        // Dropping the guard resets both preferred_window and auto_approve_session
        assert!(hub.preferred_window().is_none());
        assert!(!hub.auto_approve_session.load(Ordering::SeqCst));
    }
}
