use crate::active_window::is_sensitive_app;
use crate::state::SharedAppState;
use chrono::Local;
use serde::Serialize;
use std::collections::VecDeque;
use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter};

pub const EVENT_CLIPBOARD_CHANGED: &str = "darkdev://clipboard-changed";
const MAX_CLIPBOARD_ENTRIES: usize = 30;
const MAX_CLIPBOARD_CHARS: usize = 6000;
const CLIPBOARD_POLL_INTERVAL_MS: u64 = 2000;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ClipboardEntry {
    pub id: u64,
    pub text: String,
    pub preview: String,
    pub timestamp: String,
    pub kind: String,
}

#[derive(Default)]
pub struct ClipboardStore {
    next_id: AtomicU64,
    last_seen: Mutex<String>,
    entries: Mutex<VecDeque<ClipboardEntry>>,
}

pub type SharedClipboardStore = Arc<ClipboardStore>;

pub fn new_shared_clipboard_store() -> SharedClipboardStore {
    Arc::new(ClipboardStore::default())
}

/// Returns true if the clipboard text looks like a secret, password, OTP, JWT, private key, or card number.
pub fn is_sensitive_clipboard_text(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return true;
    }

    // 1. Standalone 4-8 digit OTP / PIN codes
    if (4..=8).contains(&trimmed.len()) && trimmed.chars().all(|c| c.is_ascii_digit()) {
        return true;
    }

    // 2. Credit/debit card number pattern (13-19 digits with optional spaces or dashes)
    let digits_only: String = trimmed.chars().filter(|c| c.is_ascii_digit()).collect();
    let non_card_chars = trimmed
        .chars()
        .any(|c| !c.is_ascii_digit() && c != ' ' && c != '-');
    if !non_card_chars && (13..=19).contains(&digits_only.len()) {
        return true;
    }

    let lc = trimmed.to_ascii_lowercase();

    // 3. Private keys, JWTs, known API key prefixes
    const SECRET_PREFIXES: &[&str] = &[
        "sk-",
        "sk-ant-",
        "aiza",
        "ghp_",
        "gho_",
        "ghu_",
        "ghs_",
        "github_pat_",
        "xoxb-",
        "xoxp-",
        "akia",
        "eyj",
        "bearer ",
        "-----begin ",
    ];
    if SECRET_PREFIXES.iter().any(|p| lc.starts_with(p)) {
        return true;
    }

    // 4. Inline secret assignments or explicit password/OTP lines
    const SENSITIVE_KEYWORDS: &[&str] = &[
        "private key-----",
        "api_key=",
        "apikey=",
        "password=",
        "passwd=",
        "secret_key=",
        "access_token=",
        "refresh_token=",
        "otp:",
        "kode otp",
        "verification code",
        "kode verifikasi",
    ];
    if SENSITIVE_KEYWORDS.iter().any(|kw| lc.contains(kw)) {
        return true;
    }

    false
}

/// Classifies clipboard text into `"error"`, `"code"`, or `"text"` for quick UI badges.
pub fn classify_clipboard_text(text: &str) -> &'static str {
    let lc = text.to_ascii_lowercase();
    const ERROR_MARKERS: &[&str] = &[
        "error[e",
        "error:",
        "exception",
        "traceback",
        "panicked at",
        "typeerror",
        "syntaxerror",
        "referenceerror",
        "cannot find",
        "failed to",
        "exit code:",
        "fatal:",
        "segmentation fault",
        "undefined is not",
        "stack trace",
    ];
    if ERROR_MARKERS.iter().any(|m| lc.contains(m)) {
        return "error";
    }

    const CODE_MARKERS: &[&str] = &[
        "fn ",
        "pub fn ",
        "function ",
        "const ",
        "import ",
        "export ",
        "class ",
        "struct ",
        "impl ",
        "=>",
        "def ",
        "SELECT ",
    ];
    if CODE_MARKERS.iter().any(|m| text.contains(m))
        || (text.contains('{') && text.contains('}') && text.contains('\n'))
    {
        return "code";
    }

    "text"
}

impl ClipboardStore {
    /// Records a newly observed clipboard string if it is non-empty, changed, and non-sensitive.
    pub fn observe(&self, raw: &str) -> Option<ClipboardEntry> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return None;
        }

        {
            let mut last = self.last_seen.lock().ok()?;
            if *last == trimmed {
                return None;
            }
            *last = trimmed.to_string();
        }

        if is_sensitive_clipboard_text(trimmed) {
            return None;
        }

        let capped: String = trimmed.chars().take(MAX_CLIPBOARD_CHARS).collect();
        let preview: String = trimmed
            .lines()
            .take(3)
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(180)
            .collect();
        let kind = classify_clipboard_text(&capped).to_string();

        let entry = ClipboardEntry {
            id: self.next_id.fetch_add(1, Ordering::SeqCst) + 1,
            text: capped.clone(),
            preview,
            timestamp: Local::now().format("%H:%M:%S").to_string(),
            kind,
        };

        if let Ok(mut guard) = self.entries.lock() {
            // Deduplicate: move identical text to the front
            guard.retain(|e| e.text != capped);
            if guard.len() >= MAX_CLIPBOARD_ENTRIES {
                guard.pop_back();
            }
            guard.push_front(entry.clone());
        }

        Some(entry)
    }

    pub fn list(&self) -> Vec<ClipboardEntry> {
        self.entries
            .lock()
            .map(|g| g.iter().cloned().collect())
            .unwrap_or_default()
    }

    pub fn delete(&self, id: u64) -> bool {
        self.entries
            .lock()
            .map(|mut g| {
                let before = g.len();
                g.retain(|e| e.id != id);
                g.len() != before
            })
            .unwrap_or(false)
    }

    pub fn clear(&self) {
        if let Ok(mut guard) = self.entries.lock() {
            guard.clear();
        }
    }
}

pub fn read_system_clipboard() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        let out = Command::new("/usr/bin/pbpaste").output().ok()?;
        if out.status.success() {
            return String::from_utf8(out.stdout).ok();
        }
        None
    }

    #[cfg(target_os = "windows")]
    {
        let mut cmd = Command::new("powershell");
        cmd.args(["-NoProfile", "-Command", "Get-Clipboard"]);
        let out = crate::platform::hide_console_window(&mut cmd)
            .output()
            .ok()?;
        if out.status.success() {
            return String::from_utf8(out.stdout).ok();
        }
        None
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        for (bin, args) in [
            ("wl-paste", vec!["--no-newline"]),
            ("xclip", vec!["-selection", "clipboard", "-o"]),
            ("xsel", vec!["--clipboard", "--output"]),
        ] {
            if let Ok(out) = Command::new(bin).args(args).output() {
                if out.status.success() {
                    return String::from_utf8(out.stdout).ok();
                }
            }
        }
        None
    }
}

pub fn write_system_clipboard(text: &str) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        pipe_to_command("/usr/bin/pbcopy", &[], text)
    }

    #[cfg(target_os = "windows")]
    {
        // ponytail: pakai PowerShell Set-Clipboard bawaan Windows daripada tambah crate clipboard
        pipe_to_command(
            "powershell",
            &[
                "-NoProfile",
                "-Command",
                "[Console]::InputEncoding = [System.Text.Encoding]::UTF8; Set-Clipboard -Value ([Console]::In.ReadToEnd())",
            ],
            text,
        )
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        // ponytail: fallback berantai CLI clipboard native Wayland/X11 tanpa dependensi tambahan
        let mut last_err = String::new();
        for (bin, args) in [
            ("wl-copy", &[][..]),
            ("xclip", &["-selection", "clipboard"][..]),
            ("xsel", &["--clipboard", "--input"][..]),
        ] {
            match pipe_to_command(bin, args, text) {
                Ok(()) => return Ok(()),
                Err(err) => last_err = err,
            }
        }
        Err(format!(
            "Failed to copy to clipboard (install wl-copy, xclip, or xsel): {last_err}"
        ))
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows", unix)))]
    {
        let _ = text;
        Err("Clipboard copy is not supported on this OS.".to_string())
    }
}

fn pipe_to_command(bin: &str, args: &[&str], text: &str) -> Result<(), String> {
    let mut cmd = Command::new(bin);
    cmd.args(args).stdin(Stdio::piped());
    let mut child = crate::platform::hide_console_window(&mut cmd)
        .spawn()
        .map_err(|err| format!("Failed to run {bin}: {err}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(text.as_bytes())
            .map_err(|err| format!("Failed to write clipboard via {bin}: {err}"))?;
    }
    let status = child
        .wait()
        .map_err(|err| format!("Failed waiting for {bin}: {err}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{bin} failed to copy text."))
    }
}

pub fn spawn_clipboard_monitor(
    app: AppHandle,
    shared_state: SharedAppState,
    store: SharedClipboardStore,
) {
    std::thread::spawn(move || {
        // Seed initial clipboard so startup content isn't emitted as a brand-new copy event
        if let Some(initial) = read_system_clipboard() {
            let _ = store.observe(&initial);
        }

        loop {
            std::thread::sleep(Duration::from_millis(CLIPBOARD_POLL_INTERVAL_MS));

            let is_sensitive_active = shared_state
                .lock()
                .ok()
                .and_then(|g| g.active_app())
                .map(|a| is_sensitive_app(&a.name, a.bundle_id.as_deref()))
                .unwrap_or(false);

            if is_sensitive_active {
                continue;
            }

            if let Some(text) = read_system_clipboard() {
                if let Some(entry) = store.observe(&text) {
                    let _ = app.emit(EVENT_CLIPBOARD_CHANGED, entry);
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_sensitive_passwords_otps_and_tokens() {
        assert!(is_sensitive_clipboard_text("482910"));
        assert!(is_sensitive_clipboard_text("sk-proj-abc123456"));
        assert!(is_sensitive_clipboard_text("sk-ant-api03-xyz"));
        assert!(is_sensitive_clipboard_text("AIzaSyDummyKey12345"));
        assert!(is_sensitive_clipboard_text("eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.abc"));
        assert!(is_sensitive_clipboard_text("4111 1111 1111 1111"));
        assert!(is_sensitive_clipboard_text("GEMINI_API_KEY=secret123"));
        assert!(!is_sensitive_clipboard_text(
            "error[E0596]: cannot borrow `g` as mutable"
        ));
    }

    #[test]
    fn classifies_and_deduplicates_clipboard_entries() {
        let store = ClipboardStore::default();
        let e1 = store
            .observe("error[E0425]: cannot find value `foo`")
            .expect("error should be recorded");
        assert_eq!(e1.kind, "error");

        // Duplicate consecutive copy is ignored
        assert!(store
            .observe("error[E0425]: cannot find value `foo`")
            .is_none());

        let e2 = store
            .observe("pub fn hello() {\n  println!(\"hi\");\n}")
            .expect("code should be recorded");
        assert_eq!(e2.kind, "code");

        // Sensitive OTP is never stored
        assert!(store.observe("123456").is_none());

        let list = store.list();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].id, e2.id);

        assert!(store.delete(e1.id));
        assert_eq!(store.list().len(), 1);
        store.clear();
        assert!(store.list().is_empty());
    }
}
