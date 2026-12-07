use serde::Serialize;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter};

pub const EVENT_TERMINAL_OUTPUT: &str = "darkdev://terminal-output";
pub const EVENT_TERMINAL_EXIT: &str = "darkdev://terminal-exit";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalOutputPayload {
    pub session_id: u64,
    pub stream: String,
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

struct ActiveShell {
    session_id: u64,
    cwd: String,
    shell: String,
    stdin: ChildStdin,
    child: Child,
}

#[derive(Default)]
pub struct TerminalManager {
    next_id: AtomicU64,
    sessions: Mutex<HashMap<String, ActiveShell>>,
}

pub type SharedTerminalManager = Arc<TerminalManager>;

pub fn new_shared_terminal_manager() -> SharedTerminalManager {
    Arc::new(TerminalManager::default())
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
        // Spawn a clean login-less interactive shell with stdout/stderr piped
        (shell, vec![])
    }
}

impl TerminalManager {
    pub fn status(&self, window_label: &str, fallback_cwd: &str) -> TerminalStatus {
        if let Ok(mut guard) = self.sessions.lock() {
            if let Some(shell) = guard.get_mut(window_label) {
                if let Ok(None) = shell.child.try_wait() {
                    return TerminalStatus {
                        running: true,
                        session_id: Some(shell.session_id),
                        cwd: shell.cwd.clone(),
                        shell: shell.shell.clone(),
                    };
                }
                // Process already exited
                guard.remove(window_label);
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
    ) -> Result<TerminalStatus, String> {
        self.kill(window_label);

        let dir = PathBuf::from(cwd);
        if !dir.is_dir() {
            return Err(format!("Direktori terminal tidak ditemukan: {cwd}"));
        }

        let (shell_bin, shell_args) = default_shell();
        let mut cmd = Command::new(&shell_bin);
        cmd.args(&shell_args)
            .current_dir(&dir)
            .env("TERM", "xterm-256color")
            .env("CLICOLOR", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        crate::platform::hide_console_window(&mut cmd);

        let mut child = cmd
            .spawn()
            .map_err(|err| format!("Gagal menjalankan shell '{shell_bin}': {err}"))?;

        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| "Gagal mengambil stdin shell.".to_string())?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "Gagal mengambil stdout shell.".to_string())?;
        let stderr = child
            .stderr
            .take()
            .ok_or_else(|| "Gagal mengambil stderr shell.".to_string())?;

        let session_id = self.next_id.fetch_add(1, Ordering::SeqCst) + 1;

        spawn_stream_reader(
            app.clone(),
            window_label.to_string(),
            session_id,
            "stdout",
            stdout,
        );
        spawn_stream_reader(
            app.clone(),
            window_label.to_string(),
            session_id,
            "stderr",
            stderr,
        );

        let cwd_str = dir.to_string_lossy().to_string();
        let status = TerminalStatus {
            running: true,
            session_id: Some(session_id),
            cwd: cwd_str.clone(),
            shell: shell_bin.clone(),
        };

        if let Ok(mut guard) = self.sessions.lock() {
            guard.insert(
                window_label.to_string(),
                ActiveShell {
                    session_id,
                    cwd: cwd_str,
                    shell: shell_bin,
                    stdin,
                    child,
                },
            );
        }

        // Send an initial greeting banner so the terminal shows the active directory immediately
        let _ = app.emit_to(
            window_label,
            EVENT_TERMINAL_OUTPUT,
            TerminalOutputPayload {
                session_id,
                stream: "system".to_string(),
                data: format!("Darkdev Terminal siap di {}\n", status.cwd),
            },
        );

        Ok(status)
    }

    pub fn write_input(&self, window_label: &str, data: &str) -> Result<(), String> {
        let mut guard = self
            .sessions
            .lock()
            .map_err(|_| "Terminal lock poisoned".to_string())?;
        let shell = guard
            .get_mut(window_label)
            .ok_or_else(|| "Sesi terminal belum berjalan.".to_string())?;

        shell
            .stdin
            .write_all(data.as_bytes())
            .and_then(|_| shell.stdin.flush())
            .map_err(|err| format!("Gagal menulis ke terminal: {err}"))
    }

    pub fn run_command(
        &self,
        app: AppHandle,
        window_label: &str,
        cwd: &str,
        command: &str,
    ) -> Result<TerminalStatus, String> {
        let trimmed = command.trim();
        if trimmed.is_empty() {
            return Err("Perintah tidak boleh kosong.".to_string());
        }

        let current = self.status(window_label, cwd);
        let status = if current.running {
            current
        } else {
            self.start(app.clone(), window_label, cwd)?
        };

        if let Some(session_id) = status.session_id {
            let _ = app.emit_to(
                window_label,
                EVENT_TERMINAL_OUTPUT,
                TerminalOutputPayload {
                    session_id,
                    stream: "input".to_string(),
                    data: format!("$ {trimmed}\n"),
                },
            );
        }

        self.write_input(window_label, &format!("{trimmed}\n"))?;
        Ok(status)
    }

    pub fn kill(&self, window_label: &str) {
        if let Ok(mut guard) = self.sessions.lock() {
            if let Some(mut shell) = guard.remove(window_label) {
                let _ = shell.child.kill();
                let _ = shell.child.wait();
            }
        }
    }

    pub fn kill_all(&self) {
        if let Ok(mut guard) = self.sessions.lock() {
            for (_, mut shell) in guard.drain() {
                let _ = shell.child.kill();
                let _ = shell.child.wait();
            }
        }
    }
}

fn spawn_stream_reader<R: Read + Send + 'static>(
    app: AppHandle,
    window_label: String,
    session_id: u64,
    stream: &'static str,
    mut reader: R,
) {
    std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        loop {
            match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    let chunk = String::from_utf8_lossy(&buf[..n]).to_string();
                    let _ = app.emit_to(
                        &window_label,
                        EVENT_TERMINAL_OUTPUT,
                        TerminalOutputPayload {
                            session_id,
                            stream: stream.to_string(),
                            data: chunk,
                        },
                    );
                }
                Err(_) => break,
            }
        }
        if stream == "stdout" {
            let _ = app.emit_to(
                &window_label,
                EVENT_TERMINAL_EXIT,
                TerminalExitPayload {
                    session_id,
                    code: None,
                },
            );
        }
    });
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
    fn initial_status_is_not_running_and_isolated_per_window() {
        let mgr = TerminalManager::default();
        let status_a = mgr.status("studio-1", "/tmp/a");
        let status_b = mgr.status("studio-2", "/tmp/b");
        assert!(!status_a.running);
        assert_eq!(status_a.cwd, "/tmp/a");
        assert!(status_a.session_id.is_none());
        assert!(!status_b.running);
        assert_eq!(status_b.cwd, "/tmp/b");
        assert!(status_b.session_id.is_none());

        assert!(mgr.write_input("studio-1", "echo hi\n").is_err());
        mgr.kill("studio-1");
        mgr.kill_all();
    }
}
