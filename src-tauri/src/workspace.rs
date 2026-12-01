use crate::agent::resolve_workspace_path;
use serde::Serialize;
use std::path::Path;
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
}

pub fn get_workspace_info(workspace: &Path) -> WorkspaceInfo {
    let root = workspace.to_string_lossy().to_string();
    let branch_out = Command::new("git")
        .args(["rev-parse", "--abbrev-ref", "HEAD"])
        .current_dir(workspace)
        .output();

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

pub fn git_status(workspace: &Path) -> Result<Vec<GitFileStatus>, String> {
    let output = Command::new("git")
        .args(["status", "--porcelain"])
        .current_dir(workspace)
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
        let status = line[..2].trim().to_string();
        let path = line[3..].trim().to_string();
        if !path.is_empty() {
            items.push(GitFileStatus { status, path });
        }
    }
    Ok(items)
}

pub fn git_diff(workspace: &Path, rel_path: Option<&str>) -> Result<String, String> {
    let mut cmd = Command::new("git");
    cmd.arg("diff").current_dir(workspace);

    if let Some(p) = rel_path.map(str::trim).filter(|s| !s.is_empty()) {
        // Validate path stays inside workspace before passing to git
        let _ = resolve_workspace_path(workspace, p)?;
        cmd.arg("--").arg(p);
    }

    let output = cmd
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

    let mut ctx = format!(
        "Workspace root: {}\nDaftar file ({}):\n{}\n",
        canonical_root.display(),
        files.len(),
        files.join("\n")
    );

    if !symbols.is_empty() {
        ctx.push_str("\nRingkasan simbol kode utama:\n");
        ctx.push_str(&symbols.join("\n"));
        ctx.push('\n');
    }

    if let Some(rel) = active_file.map(str::trim).filter(|s| !s.is_empty()) {
        if let Ok(content) = read_workspace_file(workspace, rel) {
            let snippet: String = content.chars().take(4000).collect();
            ctx.push_str(&format!("\nFile yang sedang dibuka ({rel}):\n```\n{snippet}\n```\n"));
        }
    }

    if ctx.chars().count() > MAX_CONTEXT_CHARS {
        let truncated: String = ctx.chars().take(MAX_CONTEXT_CHARS).collect();
        format!("{truncated}\n... [konteks dipotong]")
    } else {
        ctx
    }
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
}
