use crate::agent::resolve_workspace_path;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::process::Command;

const MAX_EDITABLE_FILE_BYTES: u64 = 512 * 1024;
const MAX_CONTEXT_FILES: usize = 120;
const MAX_CONTEXT_CHARS: usize = 12_000;

const IGNORED_DIRS: &[&str] = &[
    ".git",
    "node_modules",
    "target",
    "dist",
    "build",
    ".next",
    ".svelte-kit",
    ".venv",
    "__pycache__",
];

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceInfo {
    pub root: String,
    pub git_branch: Option<String>,
    pub is_git_repo: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    pub extension: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitFileStatus {
    pub status: String,
    pub path: String,
    pub staged: bool,
    pub unstaged: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitBranchesInfo {
    pub current: String,
    pub branches: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchMatch {
    pub path: String,
    pub line: usize,
    pub column: usize,
    pub preview: String,
}

pub fn get_workspace_info(workspace: &Path) -> WorkspaceInfo {
    let root = workspace.to_string_lossy().to_string();
    let mut branch_cmd = Command::new("git");
    branch_cmd
        .args(["rev-parse", "--abbrev-ref", "HEAD"])
        .current_dir(workspace);
    let branch_out = crate::platform::hide_console_window(&mut branch_cmd).output();

    match branch_out {
        Ok(out) if out.status.success() => {
            let branch = String::from_utf8_lossy(&out.stdout).trim().to_string();
            WorkspaceInfo {
                root,
                git_branch: if branch.is_empty() {
                    None
                } else {
                    Some(branch)
                },
                is_git_repo: true,
            }
        }
        _ => WorkspaceInfo {
            root,
            git_branch: None,
            is_git_repo: false,
        },
    }
}

pub fn list_entries(workspace: &Path, rel_path: &str) -> Result<Vec<WorkspaceEntry>, String> {
    let target = resolve_workspace_path(workspace, rel_path)?;
    if !target.is_dir() {
        return Err(format!("'{}' bukan direktori.", rel_path));
    }

    let canonical_root = workspace
        .canonicalize()
        .map_err(|err| format!("Workspace tidak valid: {err}"))?;

    let read_dir = std::fs::read_dir(&target)
        .map_err(|err| format!("Gagal membaca folder '{}': {err}", rel_path))?;

    let mut entries: Vec<WorkspaceEntry> = Vec::new();
    for entry in read_dir.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name == ".DS_Store" || name == ".git" {
            continue;
        }
        let path = entry.path();
        let meta = entry.metadata().ok();
        let is_dir = meta.as_ref().map(|m| m.is_dir()).unwrap_or(false);
        let size = meta.as_ref().map(|m| m.len()).unwrap_or(0);
        let extension = if is_dir {
            None
        } else {
            path.extension()
                .and_then(|e| e.to_str())
                .map(|s| s.to_ascii_lowercase())
        };

        let rel = path
            .strip_prefix(&canonical_root)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");

        entries.push(WorkspaceEntry {
            name,
            path: rel,
            is_dir,
            size,
            extension,
        });
    }

    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
    });

    Ok(entries)
}

/// Lists all workspace files and folders recursively (ignoring build/VCS dirs) for `@mention` autocomplete.
pub fn list_all_paths(workspace: &Path, max_entries: usize) -> Result<Vec<WorkspaceEntry>, String> {
    let canonical_root = workspace
        .canonicalize()
        .map_err(|err| format!("Workspace tidak valid: {err}"))?;
    let limit = max_entries.clamp(1, 2000);
    let mut out: Vec<WorkspaceEntry> = Vec::new();

    fn walk(
        dir: &Path,
        root: &Path,
        depth: usize,
        limit: usize,
        out: &mut Vec<WorkspaceEntry>,
    ) {
        if depth > 6 || out.len() >= limit {
            return;
        }
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        let mut entries: Vec<_> = rd.flatten().collect();
        entries.sort_by_key(|e| e.file_name());

        for entry in entries {
            if out.len() >= limit {
                break;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            if name == ".DS_Store" || name == ".git" {
                continue;
            }
            let path = entry.path();
            let meta = entry.metadata().ok();
            let is_dir = meta.as_ref().map(|m| m.is_dir()).unwrap_or(false);
            if is_dir && IGNORED_DIRS.contains(&name.as_str()) {
                continue;
            }
            let size = meta.as_ref().map(|m| m.len()).unwrap_or(0);
            let extension = if is_dir {
                None
            } else {
                path.extension()
                    .and_then(|e| e.to_str())
                    .map(|s| s.to_ascii_lowercase())
            };
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");

            out.push(WorkspaceEntry {
                name,
                path: rel,
                is_dir,
                size,
                extension,
            });

            if is_dir {
                walk(&path, root, depth + 1, limit, out);
            }
        }
    }

    walk(&canonical_root, &canonical_root, 0, limit, &mut out);
    Ok(out)
}

pub fn read_workspace_file(workspace: &Path, rel_path: &str) -> Result<String, String> {
    let target = resolve_workspace_path(workspace, rel_path)?;
    if !target.is_file() {
        return Err(format!("File '{}' tidak ditemukan.", rel_path));
    }
    let meta = std::fs::metadata(&target)
        .map_err(|err| format!("Gagal membaca metadata '{}': {err}", rel_path))?;
    if meta.len() > MAX_EDITABLE_FILE_BYTES {
        return Err(format!(
            "File terlalu besar untuk dibuka di editor ({} KB > {} KB).",
            meta.len() / 1024,
            MAX_EDITABLE_FILE_BYTES / 1024
        ));
    }

    std::fs::read_to_string(&target)
        .map_err(|err| format!("Gagal membaca '{}' sebagai teks UTF-8: {err}", rel_path))
}

pub fn write_workspace_file(
    workspace: &Path,
    rel_path: &str,
    content: &str,
) -> Result<usize, String> {
    let target = resolve_workspace_path(workspace, rel_path)?;
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|err| format!("Gagal membuat direktori induk: {err}"))?;
    }
    std::fs::write(&target, content)
        .map_err(|err| format!("Gagal menyimpan '{}': {err}", rel_path))?;
    Ok(content.len())
}

pub fn create_workspace_entry(
    workspace: &Path,
    rel_path: &str,
    is_dir: bool,
) -> Result<(), String> {
    let trimmed = rel_path.trim();
    if trimmed.is_empty() || trimmed == "." {
        return Err("Nama path tidak boleh kosong.".to_string());
    }
    let target = resolve_workspace_path(workspace, trimmed)?;
    if target.exists() {
        return Err(format!("'{}' sudah ada.", trimmed));
    }

    if is_dir {
        std::fs::create_dir_all(&target)
            .map_err(|err| format!("Gagal membuat folder '{}': {err}", trimmed))
    } else {
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|err| format!("Gagal membuat direktori induk: {err}"))?;
        }
        std::fs::write(&target, "")
            .map_err(|err| format!("Gagal membuat file '{}': {err}", trimmed))
    }
}

pub fn delete_workspace_entry(workspace: &Path, rel_path: &str) -> Result<(), String> {
    let trimmed = rel_path.trim();
    if trimmed.is_empty() || trimmed == "." || trimmed == "/" {
        return Err("Tidak diizinkan menghapus root workspace.".to_string());
    }
    let canonical_root = workspace
        .canonicalize()
        .map_err(|err| format!("Workspace tidak valid: {err}"))?;
    let target = resolve_workspace_path(workspace, trimmed)?;
    if target == canonical_root {
        return Err("Tidak diizinkan menghapus root workspace.".to_string());
    }
    if !target.exists() {
        return Err(format!("'{}' tidak ditemukan.", trimmed));
    }

    if target.is_dir() {
        std::fs::remove_dir_all(&target)
            .map_err(|err| format!("Gagal menghapus folder '{}': {err}", trimmed))
    } else {
        std::fs::remove_file(&target)
            .map_err(|err| format!("Gagal menghapus file '{}': {err}", trimmed))
    }
}

pub fn rename_workspace_entry(
    workspace: &Path,
    old_rel_path: &str,
    new_rel_path: &str,
) -> Result<(), String> {
    let old_trimmed = old_rel_path.trim();
    let new_trimmed = new_rel_path.trim();
    if old_trimmed.is_empty() || old_trimmed == "." || new_trimmed.is_empty() || new_trimmed == "."
    {
        return Err("Path asal dan tujuan tidak boleh kosong.".to_string());
    }

    let canonical_root = workspace
        .canonicalize()
        .map_err(|err| format!("Workspace tidak valid: {err}"))?;
    let src = resolve_workspace_path(workspace, old_trimmed)?;
    let dst = resolve_workspace_path(workspace, new_trimmed)?;

    if src == canonical_root || dst == canonical_root {
        return Err("Tidak diizinkan memindahkan root workspace.".to_string());
    }
    if !src.exists() {
        return Err(format!("'{}' tidak ditemukan.", old_trimmed));
    }
    if dst.exists() {
        return Err(format!("'{}' sudah ada.", new_trimmed));
    }
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|err| format!("Gagal membuat direktori tujuan: {err}"))?;
    }

    std::fs::rename(&src, &dst)
        .map_err(|err| format!("Gagal mengganti nama '{}' ke '{}': {err}", old_trimmed, new_trimmed))
}

/// Opens a native OS folder picker dialog with a custom prompt title. Returns `Ok(None)` if cancelled.
pub fn pick_folder_dialog_with_prompt(prompt: &str) -> Result<Option<String>, String> {
    let clean_prompt: String = prompt
        .chars()
        .filter(|c| !c.is_control() && *c != '"' && *c != '\'' && *c != '\\')
        .collect();
    let title = if clean_prompt.trim().is_empty() {
        "Pilih Folder"
    } else {
        clean_prompt.trim()
    };

    #[cfg(target_os = "macos")]
    {
        let script = format!("POSIX path of (choose folder with prompt \"{title}\")");
        let output = Command::new("/usr/bin/osascript")
            .args(["-e", &script])
            .output()
            .map_err(|err| format!("Gagal membuka dialog Finder: {err}"))?;

        if output.status.success() {
            let raw = String::from_utf8_lossy(&output.stdout).trim().to_string();
            let normalized = if raw.len() > 1 {
                raw.trim_end_matches('/').to_string()
            } else {
                raw
            };
            if normalized.is_empty() {
                Ok(None)
            } else {
                Ok(Some(normalized))
            }
        } else {
            let stderr = String::from_utf8_lossy(&output.stderr);
            if stderr.contains("-128") || stderr.to_ascii_lowercase().contains("cancel") {
                Ok(None)
            } else {
                Err(format!("Gagal memilih folder: {}", stderr.trim()))
            }
        }
    }

    #[cfg(target_os = "windows")]
    {
        // ponytail: pakai FolderBrowserDialog .NET bawaan Windows via PowerShell tanpa crate rfd
        let ps_script = format!(
            "Add-Type -AssemblyName System.Windows.Forms; $d = New-Object System.Windows.Forms.FolderBrowserDialog; $d.Description = '{title}'; if ($d.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) {{ Write-Output $d.SelectedPath }}"
        );
        let mut ps_cmd = Command::new("powershell");
        ps_cmd.args(["-NoProfile", "-STA", "-Command", &ps_script]);
        let output = crate::platform::hide_console_window(&mut ps_cmd)
            .output()
            .map_err(|err| format!("Gagal membuka dialog folder Windows: {err}"))?;

        if output.status.success() {
            let raw = String::from_utf8_lossy(&output.stdout).trim().to_string();
            if raw.is_empty() {
                Ok(None)
            } else {
                Ok(Some(raw))
            }
        } else {
            let stderr = String::from_utf8_lossy(&output.stderr);
            Err(format!("Gagal memilih folder: {}", stderr.trim()))
        }
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        // ponytail: fallback berantai zenity -> kdialog native Linux tanpa crate dialog
        let zenity_title = format!("--title={title}");
        let zenity_args = ["--file-selection", "--directory", zenity_title.as_str()];
        let kdialog_args = ["--getexistingdirectory", ".", "--title", title];
        let candidates: &[(&str, &[&str])] = &[
            ("zenity", &zenity_args),
            ("kdialog", &kdialog_args),
        ];

        for (bin, args) in candidates {
            match Command::new(bin).args(*args).output() {
                Ok(output) => {
                    if output.status.success() {
                        let raw = String::from_utf8_lossy(&output.stdout).trim().to_string();
                        let normalized = if raw.len() > 1 {
                            raw.trim_end_matches('/').to_string()
                        } else {
                            raw
                        };
                        return Ok((!normalized.is_empty()).then_some(normalized));
                    }
                    // Exit code 1 on zenity/kdialog means the user cancelled the dialog.
                    if output.status.code() == Some(1) {
                        return Ok(None);
                    }
                    let stderr = String::from_utf8_lossy(&output.stderr);
                    return Err(format!("Gagal memilih folder via {bin}: {}", stderr.trim()));
                }
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
                Err(err) => return Err(format!("Gagal menjalankan {bin}: {err}")),
            }
        }

        Err("Dialog pilih folder membutuhkan zenity atau kdialog di Linux.".to_string())
    }
}

/// Opens a native OS folder picker dialog. Returns `Ok(None)` if the user cancels.
pub fn pick_folder_dialog() -> Result<Option<String>, String> {
    pick_folder_dialog_with_prompt("Pilih Folder Workspace Darkdev")
}

pub fn git_status(workspace: &Path) -> Result<Vec<GitFileStatus>, String> {
    let mut cmd = Command::new("git");
    cmd.args(["status", "--porcelain"]).current_dir(workspace);
    let output = crate::platform::hide_console_window(&mut cmd)
        .output()
        .map_err(|err| format!("Gagal menjalankan git status: {err}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            "Workspace bukan repositori git.".to_string()
        } else {
            stderr
        });
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut items = Vec::new();
    for line in stdout.lines() {
        if line.len() < 4 {
            continue;
        }
        let bytes = line.as_bytes();
        let x = bytes[0] as char;
        let y = bytes[1] as char;
        let staged = x != ' ' && x != '?';
        let unstaged = y != ' ' || x == '?';
        let status = line[..2].trim().to_string();
        let path = line[3..].trim().to_string();
        if !path.is_empty() {
            items.push(GitFileStatus {
                status,
                path,
                staged,
                unstaged,
            });
        }
    }
    Ok(items)
}

pub fn git_stage(workspace: &Path, rel_path: Option<&str>) -> Result<(), String> {
    let mut cmd = Command::new("git");
    cmd.arg("add").current_dir(workspace);
    if let Some(p) = rel_path.map(str::trim).filter(|s| !s.is_empty()) {
        let _ = resolve_workspace_path(workspace, p)?;
        cmd.arg("--").arg(p);
    } else {
        cmd.arg("-A");
    }
    run_git_status_cmd(cmd, "Gagal melakukan git add")
}

pub fn git_unstage(workspace: &Path, rel_path: Option<&str>) -> Result<(), String> {
    let mut cmd = Command::new("git");
    cmd.args(["reset", "HEAD"]).current_dir(workspace);
    if let Some(p) = rel_path.map(str::trim).filter(|s| !s.is_empty()) {
        let _ = resolve_workspace_path(workspace, p)?;
        cmd.arg("--").arg(p);
    }
    run_git_status_cmd(cmd, "Gagal melakukan unstage")
}

pub fn git_discard(workspace: &Path, rel_path: &str) -> Result<(), String> {
    let p = rel_path.trim();
    if p.is_empty() {
        return Err("Path file tidak boleh kosong.".to_string());
    }
    let _ = resolve_workspace_path(workspace, p)?;
    let mut cmd = Command::new("git");
    cmd.args(["checkout", "--", p]).current_dir(workspace);
    run_git_status_cmd(cmd, "Gagal membatalkan perubahan file")
}

pub fn git_commit(workspace: &Path, message: &str) -> Result<String, String> {
    let msg = message.trim();
    if msg.is_empty() {
        return Err("Pesan commit tidak boleh kosong.".to_string());
    }
    let mut cmd = Command::new("git");
    cmd.args(["commit", "-m", msg]).current_dir(workspace);
    let output = crate::platform::hide_console_window(&mut cmd)
        .output()
        .map_err(|err| format!("Gagal menjalankan git commit: {err}"))?;

    if output.status.success() {
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        Ok(if stdout.is_empty() {
            "Commit berhasil dibuat.".to_string()
        } else {
            stdout
        })
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        Err(if !stderr.is_empty() {
            stderr
        } else if !stdout.is_empty() {
            stdout
        } else {
            "Commit gagal. Pastikan ada file yang sudah di-stage.".to_string()
        })
    }
}

pub fn git_branches(workspace: &Path) -> Result<GitBranchesInfo, String> {
    let mut cmd = Command::new("git");
    cmd.args(["branch", "--format=%(HEAD)|%(refname:short)"])
        .current_dir(workspace);
    let output = crate::platform::hide_console_window(&mut cmd)
        .output()
        .map_err(|err| format!("Gagal membaca daftar branch: {err}"))?;

    if !output.status.success() {
        return Err("Workspace bukan repositori git.".to_string());
    }

    let mut current = String::new();
    let mut branches = Vec::new();
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        if let Some((head, name)) = line.split_once('|') {
            let clean = name.trim().to_string();
            if !clean.is_empty() {
                if head.trim() == "*" {
                    current = clean.clone();
                }
                branches.push(clean);
            }
        }
    }
    Ok(GitBranchesInfo { current, branches })
}

pub fn git_checkout(workspace: &Path, branch: &str) -> Result<String, String> {
    let b = branch.trim();
    if b.is_empty() || b.starts_with('-') {
        return Err("Nama branch tidak valid.".to_string());
    }
    let mut cmd = Command::new("git");
    cmd.args(["checkout", b]).current_dir(workspace);
    run_git_status_cmd(cmd, &format!("Gagal pindah ke branch '{b}'"))?;
    Ok(format!("Berpindah ke branch '{b}'."))
}

/// Returns staged diff if present, otherwise falls back to working tree diff (capped for LLM prompt).
pub fn git_diff_for_commit(workspace: &Path) -> Result<String, String> {
    let mut staged_cmd = Command::new("git");
    staged_cmd.args(["diff", "--cached"]).current_dir(workspace);
    let staged = crate::platform::hide_console_window(&mut staged_cmd)
        .output()
        .map_err(|err| format!("Gagal membaca staged diff: {err}"))?;
    let staged_text = String::from_utf8_lossy(&staged.stdout).to_string();
    let raw = if !staged_text.trim().is_empty() {
        staged_text
    } else {
        let mut unstaged_cmd = Command::new("git");
        unstaged_cmd.args(["diff"]).current_dir(workspace);
        let unstaged = crate::platform::hide_console_window(&mut unstaged_cmd)
            .output()
            .map_err(|err| format!("Gagal membaca git diff: {err}"))?;
        String::from_utf8_lossy(&unstaged.stdout).to_string()
    };

    if raw.trim().is_empty() {
        return Err("Tidak ada perubahan diff untuk dibuatkan pesan commit.".to_string());
    }
    Ok(raw.chars().take(8000).collect())
}

fn run_git_status_cmd(mut cmd: Command, fallback_err: &str) -> Result<(), String> {
    let output = crate::platform::hide_console_window(&mut cmd)
        .output()
        .map_err(|err| format!("{fallback_err}: {err}"))?;
    if output.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        Err(if stderr.is_empty() {
            fallback_err.to_string()
        } else {
            stderr
        })
    }
}

/// Searches across all text/code files in the workspace (case-insensitive) for Global Search.
pub fn search_workspace(
    workspace: &Path,
    query: &str,
    max_results: usize,
) -> Result<Vec<SearchMatch>, String> {
    let needle = query.trim();
    if needle.is_empty() {
        return Ok(Vec::new());
    }
    let canonical_root = workspace
        .canonicalize()
        .map_err(|err| format!("Workspace tidak valid: {err}"))?;
    let needle_lc = needle.to_ascii_lowercase();
    let limit = max_results.clamp(1, 300);
    let mut matches = Vec::new();

    fn walk(
        dir: &Path,
        root: &Path,
        needle_lc: &str,
        limit: usize,
        depth: usize,
        out: &mut Vec<SearchMatch>,
    ) {
        if depth > 6 || out.len() >= limit {
            return;
        }
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        let mut entries: Vec<_> = rd.flatten().collect();
        entries.sort_by_key(|e| e.file_name());

        for entry in entries {
            if out.len() >= limit {
                break;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            let path = entry.path();
            if path.is_dir() {
                if IGNORED_DIRS.contains(&name.as_str()) {
                    continue;
                }
                walk(&path, root, needle_lc, limit, depth + 1, out);
            } else {
                let Ok(meta) = entry.metadata() else {
                    continue;
                };
                if meta.len() > MAX_EDITABLE_FILE_BYTES {
                    continue;
                }
                let Ok(content) = std::fs::read_to_string(&path) else {
                    continue;
                };
                let rel = path
                    .strip_prefix(root)
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .replace('\\', "/");

                for (idx, line) in content.lines().enumerate() {
                    if let Some(col_byte) = line.to_ascii_lowercase().find(needle_lc) {
                        let preview: String = line.trim().chars().take(140).collect();
                        out.push(SearchMatch {
                            path: rel.clone(),
                            line: idx + 1,
                            column: col_byte + 1,
                            preview,
                        });
                        if out.len() >= limit {
                            break;
                        }
                    }
                }
            }
        }
    }

    walk(&canonical_root, &canonical_root, &needle_lc, limit, 0, &mut matches);
    Ok(matches)
}

/// Strips surrounding ```lang ... ``` markdown code fences from AI refactor responses.
pub fn strip_markdown_code_fence(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(after_open) = trimmed.strip_prefix("```") {
        let body = match after_open.find('\n') {
            Some(nl) => &after_open[nl + 1..],
            None => after_open,
        };
        if let Some(stripped) = body.trim_end().strip_suffix("```") {
            return stripped.trim_end_matches('\n').to_string();
        }
    }
    trimmed.to_string()
}

pub fn git_diff(workspace: &Path, rel_path: Option<&str>) -> Result<String, String> {
    let mut cmd = Command::new("git");
    cmd.arg("diff").current_dir(workspace);

    if let Some(p) = rel_path.map(str::trim).filter(|s| !s.is_empty()) {
        // Validate path stays inside workspace before passing to git
        let _ = resolve_workspace_path(workspace, p)?;
        cmd.arg("--").arg(p);
    }

    let output = crate::platform::hide_console_window(&mut cmd)
        .output()
        .map_err(|err| format!("Gagal menjalankan git diff: {err}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            "Gagal membaca git diff.".to_string()
        } else {
            stderr
        });
    }

    let diff = String::from_utf8_lossy(&output.stdout).to_string();
    if diff.trim().is_empty() {
        Ok("Tidak ada perubahan (working tree bersih atau file belum dilacak git).".to_string())
    } else {
        Ok(diff)
    }
}

/// Scans the workspace structure and key code symbols (functions, structs, classes, interfaces)
/// to inject rich codebase awareness into AI Chat prompts.
pub fn build_workspace_context(workspace: &Path, active_file: Option<&str>) -> String {
    let Ok(canonical_root) = workspace.canonicalize() else {
        return String::new();
    };

    let mut files: Vec<String> = Vec::new();
    let mut symbols: Vec<String> = Vec::new();

    fn walk(
        dir: &Path,
        root: &Path,
        depth: usize,
        files: &mut Vec<String>,
        symbols: &mut Vec<String>,
    ) {
        if depth > 4 || files.len() >= MAX_CONTEXT_FILES {
            return;
        }
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        let mut entries: Vec<_> = rd.flatten().collect();
        entries.sort_by_key(|e| e.file_name());

        for entry in entries {
            if files.len() >= MAX_CONTEXT_FILES {
                break;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            let path = entry.path();
            if path.is_dir() {
                if IGNORED_DIRS.contains(&name.as_str()) {
                    continue;
                }
                walk(&path, root, depth + 1, files, symbols);
            } else {
                if is_ignored_context_file(&name, &path) {
                    continue;
                }
                let rel = path
                    .strip_prefix(root)
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .replace('\\', "/");
                files.push(rel.clone());

                if symbols.len() < 80 && is_code_file(&path) {
                    if let Ok(text) = std::fs::read_to_string(&path) {
                        let extracted = extract_top_symbols(&text, 6);
                        if !extracted.is_empty() {
                            symbols.push(format!("{rel}: {}", extracted.join(", ")));
                        }
                    }
                }
            }
        }
    }

    walk(&canonical_root, &canonical_root, 0, &mut files, &mut symbols);

    // Reserve guaranteed space for the active file so file lists/symbols never truncate it.
    let active_section = active_file
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .and_then(|rel| {
            read_workspace_file(workspace, rel).ok().map(|content| {
                let snippet: String = content.chars().take(4_500).collect();
                let suffix = if content.chars().count() > 4_500 {
                    "\n... [file dipotong]"
                } else {
                    ""
                };
                format!("\nFile yang sedang dibuka ({rel}):\n```\n{snippet}{suffix}\n```\n")
            })
        })
        .unwrap_or_default();

    let mut header = format!(
        "Workspace root: {}\nDaftar file ({}):\n{}\n",
        canonical_root.display(),
        files.len(),
        files.join("\n")
    );

    if !symbols.is_empty() {
        header.push_str("\nRingkasan simbol kode utama:\n");
        header.push_str(&symbols.join("\n"));
        header.push('\n');
    }

    let active_len = active_section.chars().count();
    let header_budget = MAX_CONTEXT_CHARS.saturating_sub(active_len);
    if header.chars().count() > header_budget {
        let truncated: String = header.chars().take(header_budget).collect();
        format!("{truncated}\n... [daftar dipotong]{active_section}")
    } else {
        format!("{header}{active_section}")
    }
}

/// Extracts unique `@path` mentions from a chat prompt (ignoring email-like `a@b` tokens).
pub fn extract_mentions(prompt: &str) -> Vec<String> {
    const MAX_MENTIONS: usize = 8;
    let bytes = prompt.as_bytes();
    let mut mentions = Vec::new();
    let mut i = 0;

    while i < bytes.len() && mentions.len() < MAX_MENTIONS {
        if bytes[i] == b'@' {
            let valid_boundary = i == 0
                || matches!(
                    bytes[i - 1],
                    b' ' | b'\t' | b'\n' | b'\r' | b'(' | b'[' | b'"' | b'\''
                );
            if valid_boundary {
                let start = i + 1;
                let mut end = start;
                while end < bytes.len() {
                    let b = bytes[end];
                    if b.is_ascii_whitespace()
                        || matches!(b, b',' | b';' | b')' | b']' | b'}' | b'"' | b'\'' | b'`')
                    {
                        break;
                    }
                    end += 1;
                }
                let raw = &prompt[start..end];
                let cleaned = raw
                    .trim_end_matches(['.', ':', '?', '!'])
                    .trim_end_matches('/');
                if !cleaned.is_empty() && !mentions.iter().any(|m| m == cleaned) {
                    mentions.push(cleaned.to_string());
                }
                i = end;
                continue;
            }
        }
        i += 1;
    }

    mentions
}

/// Resolves `@file` / `@folder` mentions in a prompt into a bounded context block for the LLM.
// ponytail: reuse resolve_workspace_path + extract_top_symbols without extra indexing infrastructure
pub fn build_mentioned_context(workspace: &Path, prompt: &str) -> Option<String> {
    let mentions = extract_mentions(prompt);
    if mentions.is_empty() {
        return None;
    }

    const MAX_MENTION_TOTAL_CHARS: usize = 12_000;
    const MAX_MENTION_FILE_CHARS: usize = 4_500;

    let canonical_root = workspace.canonicalize().ok()?;
    let mut sections: Vec<String> = Vec::new();
    let mut used_chars = 0usize;

    for rel in mentions {
        if used_chars >= MAX_MENTION_TOTAL_CHARS {
            break;
        }
        let Ok(target) = resolve_workspace_path(workspace, &rel) else {
            continue;
        };
        if !target.exists() {
            continue;
        }

        let norm_rel = target
            .strip_prefix(&canonical_root)
            .unwrap_or(&target)
            .to_string_lossy()
            .replace('\\', "/");

        if target.is_file() {
            let Ok(content) = read_workspace_file(workspace, &rel) else {
                continue;
            };
            let remaining = MAX_MENTION_TOTAL_CHARS.saturating_sub(used_chars);
            let cap = remaining.min(MAX_MENTION_FILE_CHARS);
            let snippet: String = content.chars().take(cap).collect();
            let suffix = if content.chars().count() > cap {
                "\n... [file dipotong]"
            } else {
                ""
            };
            let block = format!(
                "\nFile yang di-tag (@{norm_rel}):\n```\n{snippet}{suffix}\n```\n"
            );
            used_chars += block.chars().count();
            sections.push(block);
        } else if target.is_dir() {
            let mut dir_files = Vec::new();
            let mut dir_symbols = Vec::new();

            fn walk_dir_mention(
                dir: &Path,
                root: &Path,
                depth: usize,
                files: &mut Vec<String>,
                symbols: &mut Vec<String>,
            ) {
                if depth > 2 || files.len() >= 60 {
                    return;
                }
                let Ok(rd) = std::fs::read_dir(dir) else {
                    return;
                };
                let mut entries: Vec<_> = rd.flatten().collect();
                entries.sort_by_key(|e| e.file_name());
                for entry in entries {
                    if files.len() >= 60 {
                        break;
                    }
                    let name = entry.file_name().to_string_lossy().to_string();
                    if name == ".DS_Store" || name == ".git" {
                        continue;
                    }
                    let path = entry.path();
                    if path.is_dir() {
                        if IGNORED_DIRS.contains(&name.as_str()) {
                            continue;
                        }
                        let sub_rel = path
                            .strip_prefix(root)
                            .unwrap_or(&path)
                            .to_string_lossy()
                            .replace('\\', "/");
                        files.push(format!("{sub_rel}/"));
                        walk_dir_mention(&path, root, depth + 1, files, symbols);
                    } else {
                        if is_ignored_context_file(&name, &path) {
                            continue;
                        }
                        let file_rel = path
                            .strip_prefix(root)
                            .unwrap_or(&path)
                            .to_string_lossy()
                            .replace('\\', "/");
                        files.push(file_rel.clone());
                        if symbols.len() < 15 && is_code_file(&path) {
                            if let Ok(text) = std::fs::read_to_string(&path) {
                                let extracted = extract_top_symbols(&text, 6);
                                if !extracted.is_empty() {
                                    symbols.push(format!("{file_rel}: {}", extracted.join(", ")));
                                }
                            }
                        }
                    }
                }
            }

            walk_dir_mention(&target, &canonical_root, 0, &mut dir_files, &mut dir_symbols);
            let mut block = format!(
                "\nFolder yang di-tag (@{norm_rel}/, {} item):\n{}\n",
                dir_files.len(),
                if dir_files.is_empty() {
                    "(kosong)".to_string()
                } else {
                    dir_files.join("\n")
                }
            );
            if !dir_symbols.is_empty() {
                block.push_str("Simbol utama di folder ini:\n");
                block.push_str(&dir_symbols.join("\n"));
                block.push('\n');
            }
            used_chars += block.chars().count();
            sections.push(block);
        }
    }

    if sections.is_empty() {
        None
    } else {
        Some(sections.join(""))
    }
}

fn is_ignored_context_file(name: &str, path: &Path) -> bool {
    if matches!(name, ".DS_Store" | "Cargo.lock" | "package-lock.json") {
        return true;
    }
    matches!(
        path.extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .as_deref(),
        Some("png" | "jpg" | "jpeg" | "gif" | "webp" | "ico" | "icns" | "wav" | "mp3" | "ogg")
    )
}

fn is_code_file(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|e| e.to_str()),
        Some("rs" | "ts" | "tsx" | "js" | "jsx" | "py" | "go" | "java" | "mjs" | "css" | "html")
    )
}

pub fn extract_top_symbols(source: &str, max_items: usize) -> Vec<String> {
    let mut found = Vec::new();
    for line in source.lines() {
        let trimmed = line.trim();
        let sig = if trimmed.starts_with("pub fn ")
            || trimmed.starts_with("pub async fn ")
            || trimmed.starts_with("pub struct ")
            || trimmed.starts_with("pub enum ")
            || trimmed.starts_with("export function ")
            || trimmed.starts_with("export async function ")
            || trimmed.starts_with("export interface ")
            || trimmed.starts_with("export class ")
            || trimmed.starts_with("def ")
            || trimmed.starts_with("class ")
        {
            trimmed
                .split(['{', '(', ':'])
                .next()
                .map(|s| s.trim().to_string())
        } else {
            None
        };

        if let Some(s) = sig.filter(|s| !s.is_empty()) {
            found.push(s);
            if found.len() >= max_items {
                break;
            }
        }
    }
    found
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AndroidEmulatorInfo {
    pub is_android_project: bool,
    pub sdk_available: bool,
    pub avds: Vec<String>,
    pub running_devices: Vec<String>,
}

/// Detects whether `workspace` is an Android project (native Gradle/Kotlin, Flutter, React Native, etc.).
pub fn is_android_project(workspace: &Path) -> bool {
    const MARKERS: &[&str] = &[
        "android/build.gradle",
        "android/build.gradle.kts",
        "android/settings.gradle",
        "android/settings.gradle.kts",
        "app/build.gradle",
        "app/build.gradle.kts",
        "app/src/main/AndroidManifest.xml",
        "src/main/AndroidManifest.xml",
        "AndroidManifest.xml",
    ];
    MARKERS.iter().any(|rel| workspace.join(rel).is_file())
}

pub fn is_safe_avd_name(name: &str) -> bool {
    let trimmed = name.trim();
    !trimmed.is_empty()
        && trimmed.len() <= 128
        && !trimmed.starts_with('-')
        && trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

fn find_android_sdk_tool(subdir: &str, tool_name: &str) -> Option<PathBuf> {
    let bin_name = if cfg!(windows) {
        format!("{tool_name}.exe")
    } else {
        tool_name.to_string()
    };

    let mut sdk_roots: Vec<PathBuf> = Vec::new();
    for env_key in ["ANDROID_HOME", "ANDROID_SDK_ROOT"] {
        if let Some(val) = std::env::var_os(env_key) {
            if !val.is_empty() {
                sdk_roots.push(PathBuf::from(val));
            }
        }
    }
    #[cfg(target_os = "macos")]
    if let Some(home) = std::env::var_os("HOME") {
        sdk_roots.push(PathBuf::from(home).join("Library/Android/sdk"));
    }
    #[cfg(target_os = "linux")]
    if let Some(home) = std::env::var_os("HOME") {
        sdk_roots.push(PathBuf::from(home).join("Android/Sdk"));
    }
    #[cfg(target_os = "windows")]
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        sdk_roots.push(PathBuf::from(local).join("Android\\Sdk"));
    }

    for root in sdk_roots {
        let candidate = root.join(subdir).join(&bin_name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }

    // Fallback to PATH
    let mut probe = Command::new(&bin_name);
    probe.arg("--version");
    if crate::platform::hide_console_window(&mut probe).output().is_ok() {
        return Some(PathBuf::from(bin_name));
    }
    None
}

pub fn list_android_emulators(workspace: &Path) -> AndroidEmulatorInfo {
    if !is_android_project(workspace) {
        return AndroidEmulatorInfo {
            is_android_project: false,
            sdk_available: false,
            avds: Vec::new(),
            running_devices: Vec::new(),
        };
    }

    let emulator_bin = find_android_sdk_tool("emulator", "emulator");
    let adb_bin = find_android_sdk_tool("platform-tools", "adb");
    let sdk_available = emulator_bin.is_some() || adb_bin.is_some();

    let mut avds = Vec::new();
    if let Some(ref emu) = emulator_bin {
        let mut cmd = Command::new(emu);
        cmd.arg("-list-avds");
        if let Ok(out) = crate::platform::hide_console_window(&mut cmd).output() {
            if out.status.success() {
                for line in String::from_utf8_lossy(&out.stdout).lines() {
                    let clean = line.trim();
                    if is_safe_avd_name(clean) && !avds.iter().any(|a| a == clean) {
                        avds.push(clean.to_string());
                    }
                }
            }
        }
    }

    let mut running_devices = Vec::new();
    if let Some(ref adb) = adb_bin {
        let mut cmd = Command::new(adb);
        cmd.arg("devices");
        if let Ok(out) = crate::platform::hide_console_window(&mut cmd).output() {
            if out.status.success() {
                for line in String::from_utf8_lossy(&out.stdout).lines().skip(1) {
                    let parts: Vec<&str> = line.split_whitespace().collect();
                    if parts.len() >= 2 && parts[1] == "device" {
                        running_devices.push(parts[0].to_string());
                    }
                }
            }
        }
    }

    AndroidEmulatorInfo {
        is_android_project: true,
        sdk_available,
        avds,
        running_devices,
    }
}

pub fn launch_android_emulator(avd_name: &str) -> Result<String, String> {
    let clean = avd_name.trim();
    if !is_safe_avd_name(clean) {
        return Err("Invalid Android AVD name.".to_string());
    }
    let emulator_bin = find_android_sdk_tool("emulator", "emulator").ok_or_else(|| {
        "Android Emulator binary not found. Set ANDROID_HOME or install Android SDK Emulator."
            .to_string()
    })?;
    let mut cmd = Command::new(emulator_bin);
    cmd.args(["-avd", clean])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    crate::platform::hide_console_window(&mut cmd)
        .spawn()
        .map_err(|err| format!("Failed to launch Android emulator '{clean}': {err}"))?;
    Ok(format!("Launching emulator: {clean}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_rust_and_ts_symbols() {
        let sample = r#"
pub struct Demo {}
pub async fn run_demo(x: i32) {}
export interface Config { a: string; }
export function initStudio() {}
"#;
        let syms = extract_top_symbols(sample, 10);
        assert_eq!(
            syms,
            vec![
                "pub struct Demo",
                "pub async fn run_demo",
                "export interface Config",
                "export function initStudio"
            ]
        );
    }

    #[test]
    fn creates_reads_writes_and_deletes_inside_workspace() {
        let tmp = std::env::temp_dir().join(format!("darkdev_ws_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        create_workspace_entry(&tmp, "notes/todo.txt", false).unwrap();
        write_workspace_file(&tmp, "notes/todo.txt", "halo darkdev").unwrap();
        assert_eq!(read_workspace_file(&tmp, "notes/todo.txt").unwrap(), "halo darkdev");

        let entries = list_entries(&tmp, ".").unwrap();
        assert_eq!(entries.len(), 1);
        assert!(entries[0].is_dir);
        assert_eq!(entries[0].name, "notes");

        assert!(delete_workspace_entry(&tmp, ".").is_err());
        rename_workspace_entry(&tmp, "notes/todo.txt", "notes/done.txt").unwrap();
        assert_eq!(read_workspace_file(&tmp, "notes/done.txt").unwrap(), "halo darkdev");
        delete_workspace_entry(&tmp, "notes/done.txt").unwrap();
        assert!(read_workspace_file(&tmp, "notes/done.txt").is_err());

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn searches_across_workspace_and_strips_code_fences() {
        let tmp = std::env::temp_dir().join(format!("darkdev_search_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(tmp.join("src")).unwrap();
        std::fs::write(tmp.join("src/app.ts"), "const greeting = 'Halo Darkdev';\n").unwrap();

        let hits = search_workspace(&tmp, "darkdev", 50).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].path, "src/app.ts");
        assert_eq!(hits[0].line, 1);

        let cleaned = strip_markdown_code_fence("```rust\nfn hello() {}\n```");
        assert_eq!(cleaned, "fn hello() {}");

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn extracts_and_resolves_file_and_folder_mentions() {
        let mentions = extract_mentions(
            "Tolong cek @src/app.ts, @src/utils/ dan email dev@example.com serta (@README.md).",
        );
        assert_eq!(mentions, vec!["src/app.ts", "src/utils", "README.md"]);

        let tmp = std::env::temp_dir().join(format!("darkdev_mention_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(tmp.join("src/utils")).unwrap();
        std::fs::write(tmp.join("src/app.ts"), "export function main() {}\n").unwrap();
        std::fs::write(tmp.join("src/utils/helper.ts"), "export function help() {}\n").unwrap();

        let all_paths = list_all_paths(&tmp, 100).unwrap();
        assert!(all_paths.iter().any(|e| e.is_dir && e.path == "src/utils"));
        assert!(all_paths.iter().any(|e| !e.is_dir && e.path == "src/app.ts"));

        let ctx = build_mentioned_context(&tmp, "Jelaskan @src/app.ts dan @src/utils/ serta @../../etc/passwd")
            .unwrap();
        assert!(ctx.contains("File yang di-tag (@src/app.ts)"));
        assert!(ctx.contains("export function main()"));
        assert!(ctx.contains("Folder yang di-tag (@src/utils/"));
        assert!(ctx.contains("src/utils/helper.ts"));
        assert!(!ctx.contains("passwd"));

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn detects_android_project_and_validates_avd_names() {
        let tmp = std::env::temp_dir().join(format!("darkdev_android_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        assert!(!is_android_project(&tmp));

        std::fs::create_dir_all(tmp.join("android")).unwrap();
        std::fs::write(tmp.join("android/build.gradle.kts"), "// android").unwrap();
        assert!(is_android_project(&tmp));

        assert!(is_safe_avd_name("Pixel_8_API_34"));
        assert!(!is_safe_avd_name(""));
        assert!(!is_safe_avd_name("-flag"));
        assert!(!is_safe_avd_name("avd; rm -rf /"));

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
