use portable_pty::{native_pty_system, CommandBuilder, MasterPty, PtySize};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

pub const EVENT_TERMINAL_OUTPUT: &str = "darkdev://terminal-output";
pub const EVENT_TERMINAL_EXIT: &str = "darkdev://terminal-exit";
pub const MAX_SESSIONS_PER_WINDOW: usize = 6;

const DEFAULT_COLS: u16 = 80;
const DEFAULT_ROWS: u16 = 24;
const BATCH_FLUSH_MS: u64 = 16;
const BATCH_FLUSH_BYTES: usize = 16 * 1024;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalOutputPayload {
    pub session_id: u64,
    pub data: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalExitPayload {
    pub session_id: u64,
    pub code: Option<i32>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalStatus {
    pub running: bool,
    pub session_id: Option<u64>,
    pub cwd: String,
    pub shell: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ProjectScript {
    pub source: String,
    pub name: String,
    pub command: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TerminalAiAssistResult {
    pub command: String,
    pub explanation: String,
}

struct PtySession {
    session_id: u64,
    cwd: String,
    shell: String,
    writer: Box<dyn Write + Send>,
    master: Box<dyn MasterPty + Send>,
    child: Arc<Mutex<Box<dyn portable_pty::Child + Send + Sync>>>,
}

#[derive(Default)]
pub struct TerminalManager {
    next_id: AtomicU64,
    sessions: Mutex<HashMap<(String, u64), PtySession>>,
    active_by_window: Mutex<HashMap<String, u64>>,
}

pub type SharedTerminalManager = Arc<TerminalManager>;

pub fn new_shared_terminal_manager() -> SharedTerminalManager {
    Arc::new(TerminalManager::default())
}

pub fn clamp_pty_size(cols: Option<u16>, rows: Option<u16>) -> (u16, u16) {
    let c = cols.unwrap_or(DEFAULT_COLS).clamp(20, 500);
    let r = rows.unwrap_or(DEFAULT_ROWS).clamp(4, 200);
    (c, r)
}

pub fn check_session_capacity(active_count: usize) -> Result<(), String> {
    if active_count >= MAX_SESSIONS_PER_WINDOW {
        return Err(format!(
            "Batas maksimal {MAX_SESSIONS_PER_WINDOW} tab terminal per window tercapai."
        ));
    }
    Ok(())
}

/// Picks the default interactive shell for the host OS.
pub fn default_shell() -> (String, Vec<String>) {
    #[cfg(target_os = "windows")]
    {
        ("powershell.exe".to_string(), vec!["-NoLogo".to_string()])
    }
    #[cfg(not(target_os = "windows"))]
    {
        let shell = std::env::var("SHELL")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "/bin/zsh".to_string());
        (shell, vec![])
    }
}

impl TerminalManager {
    fn reap_window_sessions(
        sessions: &mut HashMap<(String, u64), PtySession>,
        active_by_window: &mut HashMap<String, u64>,
        window_label: &str,
    ) {
        let dead_keys: Vec<(String, u64)> = sessions
            .iter_mut()
            .filter(|((lbl, _), _)| lbl == window_label)
            .filter_map(|(k, s)| {
                let exited = s
                    .child
                    .lock()
                    .ok()
                    .and_then(|mut c| c.try_wait().ok())
                    .flatten()
                    .is_some();
                exited.then(|| k.clone())
            })
            .collect();
        for key in dead_keys {
            sessions.remove(&key);
        }
        if let Some(&active_id) = active_by_window.get(window_label) {
            if !sessions.contains_key(&(window_label.to_string(), active_id)) {
                let replacement = sessions
                    .keys()
                    .filter(|(lbl, _)| lbl == window_label)
                    .map(|(_, id)| *id)
                    .max();
                match replacement {
                    Some(id) => {
                        active_by_window.insert(window_label.to_string(), id);
                    }
                    None => {
                        active_by_window.remove(window_label);
                    }
                }
            }
        }
    }

    pub fn status(
        &self,
        window_label: &str,
        session_id: Option<u64>,
        fallback_cwd: &str,
    ) -> TerminalStatus {
        if let (Ok(mut sessions), Ok(mut active)) =
            (self.sessions.lock(), self.active_by_window.lock())
        {
            Self::reap_window_sessions(&mut sessions, &mut active, window_label);
            let target_id = session_id.or_else(|| active.get(window_label).copied());
            if let Some(id) = target_id {
                if let Some(s) = sessions.get(&(window_label.to_string(), id)) {
                    return TerminalStatus {
                        running: true,
                        session_id: Some(s.session_id),
                        cwd: s.cwd.clone(),
                        shell: s.shell.clone(),
                    };
                }
            }
        }
        let (shell, _) = default_shell();
        TerminalStatus {
            running: false,
            session_id: None,
            cwd: fallback_cwd.to_string(),
            shell,
        }
    }

    pub fn start(
        &self,
        app: AppHandle,
        window_label: &str,
        cwd: &str,
        cols: Option<u16>,
        rows: Option<u16>,
    ) -> Result<TerminalStatus, String> {
        let dir = PathBuf::from(cwd);
        if !dir.is_dir() {
            return Err(format!("Direktori terminal tidak ditemukan: {cwd}"));
        }

        {
            let mut sessions = self
                .sessions
                .lock()
                .map_err(|_| "Terminal lock poisoned".to_string())?;
            let mut active = self
                .active_by_window
                .lock()
                .map_err(|_| "Terminal active lock poisoned".to_string())?;
            Self::reap_window_sessions(&mut sessions, &mut active, window_label);
            let count = sessions
                .keys()
                .filter(|(lbl, _)| lbl == window_label)
                .count();
            check_session_capacity(count)?;
        }

        let (cols_u16, rows_u16) = clamp_pty_size(cols, rows);
        let pty_system = native_pty_system();
        let pair = pty_system
            .openpty(PtySize {
                rows: rows_u16,
                cols: cols_u16,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|err| format!("Gagal membuka PTY: {err}"))?;

        let (shell_bin, shell_args) = default_shell();
        let mut cmd = CommandBuilder::new(&shell_bin);
        for arg in &shell_args {
            cmd.arg(arg);
        }
        cmd.cwd(&dir);
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        cmd.env("CLICOLOR", "1");

        let child = pair
            .slave
            .spawn_command(cmd)
            .map_err(|err| format!("Gagal menjalankan shell '{shell_bin}': {err}"))?;
        // Drop slave handle in parent so EOF propagates cleanly when child exits
        drop(pair.slave);

        let child_arc = Arc::new(Mutex::new(child));
        let reader = pair
            .master
            .try_clone_reader()
            .map_err(|err| format!("Gagal mengambil reader PTY: {err}"))?;
        let writer = pair
            .master
            .take_writer()
            .map_err(|err| format!("Gagal mengambil writer PTY: {err}"))?;

        let session_id = self.next_id.fetch_add(1, Ordering::SeqCst) + 1;
        let cwd_str = dir.to_string_lossy().to_string();

        let status = TerminalStatus {
            running: true,
            session_id: Some(session_id),
            cwd: cwd_str.clone(),
            shell: shell_bin.clone(),
        };

        {
            let mut sessions = self
                .sessions
                .lock()
                .map_err(|_| "Terminal lock poisoned".to_string())?;
            let mut active = self
                .active_by_window
                .lock()
                .map_err(|_| "Terminal active lock poisoned".to_string())?;
            Self::reap_window_sessions(&mut sessions, &mut active, window_label);
            let count = sessions
                .keys()
                .filter(|(lbl, _)| lbl == window_label)
                .count();
            if let Err(err) = check_session_capacity(count) {
                drop(active);
                drop(sessions);
                terminate_child(&child_arc);
                return Err(err);
            }
            sessions.insert(
                (window_label.to_string(), session_id),
                PtySession {
                    session_id,
                    cwd: cwd_str,
                    shell: shell_bin,
                    writer,
                    master: pair.master,
                    child: child_arc.clone(),
                },
            );
            active.insert(window_label.to_string(), session_id);
        }

        spawn_pty_reader(app, window_label.to_string(), session_id, reader, child_arc);

        Ok(status)
    }

    pub fn write_input(
        &self,
        window_label: &str,
        session_id: Option<u64>,
        data: &str,
    ) -> Result<(), String> {
        let mut sessions = self
            .sessions
            .lock()
            .map_err(|_| "Terminal lock poisoned".to_string())?;
        let target_id = session_id.or_else(|| {
            self.active_by_window
                .lock()
                .ok()
                .and_then(|a| a.get(window_label).copied())
        });
        let Some(id) = target_id else {
            return Err("Sesi terminal belum berjalan.".to_string());
        };
        let session = sessions
            .get_mut(&(window_label.to_string(), id))
            .ok_or_else(|| "Sesi terminal belum berjalan.".to_string())?;
        if session_id.is_some() {
            if let Ok(mut active) = self.active_by_window.lock() {
                active.insert(window_label.to_string(), id);
            }
        }

        session
            .writer
            .write_all(data.as_bytes())
            .and_then(|_| session.writer.flush())
            .map_err(|err| format!("Gagal menulis ke terminal: {err}"))
    }

    pub fn resize(
        &self,
        window_label: &str,
        session_id: u64,
        cols: u16,
        rows: u16,
    ) -> Result<(), String> {
        let (cols_u16, rows_u16) = clamp_pty_size(Some(cols), Some(rows));
        let sessions = self
            .sessions
            .lock()
            .map_err(|_| "Terminal lock poisoned".to_string())?;
        let Some(session) = sessions.get(&(window_label.to_string(), session_id)) else {
            return Ok(());
        };
        if let Ok(mut active) = self.active_by_window.lock() {
            active.insert(window_label.to_string(), session_id);
        }
        session
            .master
            .resize(PtySize {
                rows: rows_u16,
                cols: cols_u16,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|err| format!("Gagal mengubah ukuran PTY: {err}"))
    }

    pub fn run_command(
        &self,
        app: AppHandle,
        window_label: &str,
        session_id: Option<u64>,
        cwd: &str,
        command: &str,
    ) -> Result<TerminalStatus, String> {
        let trimmed = command.trim();
        if trimmed.is_empty() {
            return Err("Perintah tidak boleh kosong.".to_string());
        }

        let current = self.status(window_label, session_id, cwd);
        let status = if current.running {
            current
        } else {
            self.start(app, window_label, cwd, None, None)?
        };

        self.write_input(window_label, status.session_id, &format!("{trimmed}\r"))?;
        Ok(status)
    }

    pub fn kill_session(&self, window_label: &str, session_id: u64) {
        let removed = if let (Ok(mut sessions), Ok(mut active)) =
            (self.sessions.lock(), self.active_by_window.lock())
        {
            let s = sessions.remove(&(window_label.to_string(), session_id));
            Self::reap_window_sessions(&mut sessions, &mut active, window_label);
            s
        } else {
            None
        };
        if let Some(s) = removed {
            terminate_child(&s.child);
        }
    }

    pub fn kill_window(&self, window_label: &str) {
        let removed: Vec<PtySession> = if let (Ok(mut sessions), Ok(mut active)) =
            (self.sessions.lock(), self.active_by_window.lock())
        {
            let keys: Vec<(String, u64)> = sessions
                .keys()
                .filter(|(lbl, _)| lbl == window_label)
                .cloned()
                .collect();
            let list = keys
                .into_iter()
                .filter_map(|key| sessions.remove(&key))
                .collect();
            active.remove(window_label);
            list
        } else {
            Vec::new()
        };
        for s in removed {
            terminate_child(&s.child);
        }
    }

    pub fn kill_all(&self) {
        let removed: Vec<PtySession> = if let (Ok(mut sessions), Ok(mut active)) =
            (self.sessions.lock(), self.active_by_window.lock())
        {
            active.clear();
            sessions.drain().map(|(_, s)| s).collect()
        } else {
            Vec::new()
        };
        for s in removed {
            terminate_child(&s.child);
        }
    }
}

fn terminate_child(child: &Arc<Mutex<Box<dyn portable_pty::Child + Send + Sync>>>) {
    if let Ok(mut c) = child.lock() {
        let _ = c.kill();
        let _ = c.wait();
    }
}

fn drain_valid_utf8(pending: &mut Vec<u8>, flush_all: bool) -> String {
    if pending.is_empty() {
        return String::new();
    }
    if flush_all {
        let out = String::from_utf8_lossy(pending).into_owned();
        pending.clear();
        return out;
    }
    let mut out = String::new();
    let mut offset = 0;
    while offset < pending.len() {
        match std::str::from_utf8(&pending[offset..]) {
            Ok(valid) => {
                out.push_str(valid);
                offset = pending.len();
                break;
            }
            Err(err) => {
                let valid_up_to = err.valid_up_to();
                if valid_up_to > 0 {
                    out.push_str(&String::from_utf8_lossy(
                        &pending[offset..offset + valid_up_to],
                    ));
                    offset += valid_up_to;
                }
                match err.error_len() {
                    Some(bad_len) => {
                        out.push('\u{FFFD}');
                        offset += bad_len;
                    }
                    None => break,
                }
            }
        }
    }
    pending.drain(..offset);
    out
}

// ponytail: 16ms / 16KB coalescing reader using std::sync::mpsc::recv_timeout (0 extra crates)
fn spawn_pty_reader<R: Read + Send + 'static>(
    app: AppHandle,
    window_label: String,
    session_id: u64,
    mut reader: R,
    child: Arc<Mutex<Box<dyn portable_pty::Child + Send + Sync>>>,
) {
    let (tx, rx) = std::sync::mpsc::channel::<Vec<u8>>();
    std::thread::spawn(move || {
        let mut buf = [0u8; 8192];
        loop {
            match reader.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if tx.send(buf[..n].to_vec()).is_err() {
                        break;
                    }
                }
            }
        }
    });

    std::thread::spawn(move || {
        let mut pending: Vec<u8> = Vec::with_capacity(8192);
        let mut last_flush = Instant::now();
        let flush_interval = Duration::from_millis(BATCH_FLUSH_MS);
        let mut awaiting_more_bytes = false;

        let emit = |data: String| {
            if !data.is_empty() {
                let _ = app.emit_to(
                    &window_label,
                    EVENT_TERMINAL_OUTPUT,
                    TerminalOutputPayload { session_id, data },
                );
            }
        };

        loop {
            let chunk = if pending.is_empty() || awaiting_more_bytes {
                match rx.recv() {
                    Ok(bytes) => Some(bytes),
                    Err(_) => break,
                }
            } else {
                let wait = flush_interval.saturating_sub(last_flush.elapsed());
                match rx.recv_timeout(wait) {
                    Ok(bytes) => Some(bytes),
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                        let data = drain_valid_utf8(&mut pending, false);
                        if data.is_empty() && !pending.is_empty() {
                            awaiting_more_bytes = true;
                        } else {
                            emit(data);
                        }
                        last_flush = Instant::now();
                        continue;
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                }
            };

            if let Some(bytes) = chunk {
                if pending.is_empty() {
                    last_flush = Instant::now();
                }
                awaiting_more_bytes = false;
                pending.extend_from_slice(&bytes);
                if pending.len() >= BATCH_FLUSH_BYTES || last_flush.elapsed() >= flush_interval {
                    let data = drain_valid_utf8(&mut pending, false);
                    if data.is_empty() && !pending.is_empty() {
                        awaiting_more_bytes = true;
                    } else {
                        emit(data);
                    }
                    last_flush = Instant::now();
                }
            }
        }

        if !pending.is_empty() {
            emit(drain_valid_utf8(&mut pending, true));
        }

        let exit_code = child
            .lock()
            .ok()
            .and_then(|mut c| c.try_wait().ok().flatten().or_else(|| c.wait().ok()))
            .map(|status| status.exit_code() as i32);

        let _ = app.emit_to(
            &window_label,
            EVENT_TERMINAL_EXIT,
            TerminalExitPayload {
                session_id,
                code: exit_code,
            },
        );
    });
}

fn is_safe_script_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('-')
        && !name.starts_with('.')
        && name.bytes().all(|b| {
            b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b':' | b'@' | b'/' | b'-')
        })
}

/// Discovers runnable project scripts from `package.json`, `Cargo.toml`, and `Makefile`.
pub fn list_project_scripts(cwd: &Path) -> Vec<ProjectScript> {
    let mut out = Vec::new();

    // 1. package.json scripts
    if let Ok(raw) = std::fs::read_to_string(cwd.join("package.json")) {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) {
            if let Some(obj) = val.get("scripts").and_then(|v| v.as_object()) {
                let mut names: Vec<&String> = obj.keys().collect();
                names.sort();
                for name in names {
                    if !is_safe_script_name(name) {
                        continue;
                    }
                    out.push(ProjectScript {
                        source: "package.json".to_string(),
                        name: name.clone(),
                        command: format!("npm run {name}"),
                    });
                }
            }
        }
    }

    // 2. Cargo.toml (root or src-tauri)
    let root_cargo = cwd.join("Cargo.toml");
    let tauri_cargo = cwd.join("src-tauri").join("Cargo.toml");
    if root_cargo.is_file() {
        for (name, cmd) in [
            ("check", "cargo check"),
            ("test", "cargo test"),
            ("build", "cargo build"),
        ] {
            out.push(ProjectScript {
                source: "Cargo.toml".to_string(),
                name: name.to_string(),
                command: cmd.to_string(),
            });
        }
    } else if tauri_cargo.is_file() {
        for (name, cmd) in [
            ("check", "cargo check --manifest-path src-tauri/Cargo.toml"),
            ("test", "cargo test --manifest-path src-tauri/Cargo.toml"),
            ("build", "cargo build --manifest-path src-tauri/Cargo.toml"),
        ] {
            out.push(ProjectScript {
                source: "src-tauri/Cargo.toml".to_string(),
                name: name.to_string(),
                command: cmd.to_string(),
            });
        }
    }

    // 3. Makefile targets
    if let Ok(raw) = std::fs::read_to_string(cwd.join("Makefile")) {
        let mut targets = Vec::new();
        for line in raw.lines() {
            if line.starts_with('\t') || line.starts_with(' ') || line.starts_with('#') {
                continue;
            }
            if let Some((head, _)) = line.split_once(':') {
                let name = head.trim();
                if is_safe_script_name(name) && !targets.iter().any(|t| t == name) {
                    targets.push(name.to_string());
                }
            }
        }
        for name in targets.into_iter().take(20) {
            out.push(ProjectScript {
                source: "Makefile".to_string(),
                name: name.clone(),
                command: format!("make {name}"),
            });
        }
    }

    out
}

/// Parses JSON `{ "command": "...", "explanation": "..." }` from LLM response (supports fenced blocks).
pub fn parse_ai_command_json(raw: &str) -> Result<TerminalAiAssistResult, String> {
    let stripped = crate::workspace::strip_markdown_code_fence(raw);
    let candidate = if let (Some(start), Some(end)) = (stripped.find('{'), stripped.rfind('}')) {
        &stripped[start..=end]
    } else {
        stripped.trim()
    };

    let mut parsed: TerminalAiAssistResult = serde_json::from_str(candidate)
        .map_err(|err| format!("Format respons AI tidak valid: {err}"))?;
    parsed.command = parsed.command.trim().to_string();
    parsed.explanation = parsed.explanation.trim().to_string();
    if parsed.command.is_empty() {
        return Err("AI tidak mengembalikan perintah shell yang valid.".to_string());
    }
    if parsed.command.contains('\n') || parsed.command.contains('\r') {
        return Err(
            "Perintah AI tidak boleh mengandung baris baru demi keamanan eksekusi.".to_string(),
        );
    }
    Ok(parsed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_shell_is_non_empty() {
        let (shell, _) = default_shell();
        assert!(!shell.trim().is_empty());
    }

    #[test]
    fn clamp_pty_size_enforces_safe_bounds() {
        assert_eq!(clamp_pty_size(None, None), (80, 24));
        assert_eq!(clamp_pty_size(Some(5), Some(1)), (20, 4));
        assert_eq!(clamp_pty_size(Some(999), Some(500)), (500, 200));
        assert_eq!(clamp_pty_size(Some(120), Some(36)), (120, 36));
    }

    #[test]
    fn initial_status_is_not_running_and_isolated_per_window() {
        let mgr = TerminalManager::default();
        let status_a = mgr.status("studio-1", None, "/tmp/a");
        let status_b = mgr.status("studio-2", None, "/tmp/b");
        assert!(!status_a.running);
        assert_eq!(status_a.cwd, "/tmp/a");
        assert!(status_a.session_id.is_none());
        assert!(!status_b.running);
        assert_eq!(status_b.cwd, "/tmp/b");
        assert!(status_b.session_id.is_none());

        assert!(mgr.write_input("studio-1", None, "echo hi\r").is_err());
        mgr.kill_session("studio-1", 1);
        mgr.kill_window("studio-1");
        mgr.kill_all();
    }

    #[test]
    fn list_project_scripts_parses_package_json_cargo_and_makefile() {
        let dir = std::env::temp_dir().join(format!(
            "darkdev-term-scripts-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        std::fs::write(
            dir.join("package.json"),
            r#"{"scripts":{"build":"vite build","dev":"vite"}}"#,
        )
        .unwrap();
        std::fs::write(dir.join("Cargo.toml"), "[package]\nname = \"demo\"\n").unwrap();
        std::fs::write(
            dir.join("Makefile"),
            ".PHONY: clean\n# comment\nlint:\n\techo lint\nclean:\n\trm -rf dist\n",
        )
        .unwrap();

        let scripts = list_project_scripts(&dir);
        assert!(scripts
            .iter()
            .any(|s| s.source == "package.json" && s.name == "build" && s.command == "npm run build"));
        assert!(scripts
            .iter()
            .any(|s| s.source == "package.json" && s.name == "dev" && s.command == "npm run dev"));
        assert!(scripts
            .iter()
            .any(|s| s.source == "Cargo.toml" && s.name == "test" && s.command == "cargo test"));
        assert!(scripts
            .iter()
            .any(|s| s.source == "Makefile" && s.name == "lint" && s.command == "make lint"));
        assert!(!scripts.iter().any(|s| s.name == ".PHONY"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parse_ai_command_json_handles_raw_and_fenced_json() {
        let fenced = "```json\n{\"command\":\"lsof -i :3000\",\"explanation\":\"Cek proses di port 3000.\"}\n```";
        let res = parse_ai_command_json(fenced).expect("should parse fenced JSON");
        assert_eq!(res.command, "lsof -i :3000");
        assert_eq!(res.explanation, "Cek proses di port 3000.");

        assert!(parse_ai_command_json(r#"{"command":"   ","explanation":"empty"}"#).is_err());
        assert!(parse_ai_command_json(
            r#"{"command":"rm -rf /\necho ok","explanation":"multiline injection"}"#
        )
        .is_err());
        assert!(parse_ai_command_json("not json").is_err());
    }

    #[test]
    fn list_project_scripts_rejects_shell_injection_names() {
        let dir = std::env::temp_dir().join(format!(
            "darkdev-term-scripts-sec-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        std::fs::write(
            dir.join("package.json"),
            r#"{"scripts":{"dev":"vite","test:unit":"node --test","evil;curl x|sh":"echo","bad$(id)":"echo","--flag":"echo"}}"#,
        )
        .unwrap();
        std::fs::write(
            dir.join("Makefile"),
            "build:\n\techo ok\nevil;id:\n\techo pwn\npipe|sh:\n\techo pwn\n-bad:\n\techo pwn\n",
        )
        .unwrap();

        let scripts = list_project_scripts(&dir);
        assert!(scripts.iter().any(|s| s.name == "dev"));
        assert!(scripts.iter().any(|s| s.name == "test:unit"));
        assert!(scripts.iter().any(|s| s.name == "build"));
        assert!(!scripts.iter().any(|s| s.name.contains(';')));
        assert!(!scripts.iter().any(|s| s.name.contains('|')));
        assert!(!scripts.iter().any(|s| s.name.contains('$')));
        assert!(!scripts.iter().any(|s| s.name.starts_with('-')));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn drain_valid_utf8_preserves_split_multibyte_sequences() {
        // '─' (U+2500) is [0xE2, 0x94, 0x80]
        let mut buf = vec![b'a', 0xE2, 0x94];
        assert_eq!(drain_valid_utf8(&mut buf, false), "a");
        assert_eq!(buf, vec![0xE2, 0x94]);

        buf.extend_from_slice(&[0x80, b'b']);
        assert_eq!(drain_valid_utf8(&mut buf, false), "─b");
        assert!(buf.is_empty());

        // Invalid byte in middle is replaced while valid trailing text is emitted
        let mut bad = vec![b'x', 0xFF, b'y'];
        assert_eq!(drain_valid_utf8(&mut bad, false), "x\u{FFFD}y");
        assert!(bad.is_empty());

        // Trailing incomplete sequence flushed on EOF
        let mut eof = vec![0xE2, 0x94];
        assert_eq!(drain_valid_utf8(&mut eof, true), "\u{FFFD}");
        assert!(eof.is_empty());
    }

    #[test]
    fn check_session_capacity_enforces_max_sessions_per_window() {
        for count in 0..MAX_SESSIONS_PER_WINDOW {
            assert!(check_session_capacity(count).is_ok());
        }
        assert!(check_session_capacity(MAX_SESSIONS_PER_WINDOW).is_err());
        assert!(check_session_capacity(MAX_SESSIONS_PER_WINDOW + 1).is_err());
    }
}
