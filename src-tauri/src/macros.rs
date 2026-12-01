use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Command;
use tauri::{AppHandle, Manager};

const MACROS_FILE_NAME: &str = "macros.json";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CustomMacro {
    pub id: String,
    pub name: String,
    pub command: String,
    #[serde(default)]
    pub shortcut: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_run_in_terminal")]
    pub run_in_terminal: bool,
}

fn default_run_in_terminal() -> bool {
    true
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MacroRunResult {
    pub id: String,
    pub name: String,
    pub exit_code: i32,
    pub output: String,
    pub sent_to_terminal: bool,
}

pub fn default_macros() -> Vec<CustomMacro> {
    vec![
        CustomMacro {
            id: "cargo-test".to_string(),
            name: "Cargo Test".to_string(),
            command: "cargo test --manifest-path src-tauri/Cargo.toml".to_string(),
            shortcut: "Cmd+Shift+1".to_string(),
            description: "Jalankan seluruh unit test Rust backend".to_string(),
            run_in_terminal: true,
        },
        CustomMacro {
            id: "npm-build".to_string(),
            name: "Frontend Build".to_string(),
            command: "npm run build".to_string(),
            shortcut: "Cmd+Shift+2".to_string(),
            description: "Kompilasi TypeScript dan bundle Vite frontend".to_string(),
            run_in_terminal: true,
        },
        CustomMacro {
            id: "git-status".to_string(),
            name: "Git Status".to_string(),
            command: "git status -sb".to_string(),
            shortcut: "Cmd+Shift+3".to_string(),
            description: "Lihat status branch dan file yang berubah".to_string(),
            run_in_terminal: true,
        },
        CustomMacro {
            id: "git-push".to_string(),
            name: "Git Push".to_string(),
            command: "git push origin HEAD".to_string(),
            shortcut: "Cmd+Shift+4".to_string(),
            description: "Push commit lokal ke remote branch aktif".to_string(),
            run_in_terminal: true,
        },
    ]
}

fn macros_file_path(app: &AppHandle) -> Option<PathBuf> {
    app.path()
        .app_config_dir()
        .ok()
        .map(|dir| dir.join(MACROS_FILE_NAME))
}

pub fn load_macros(app: &AppHandle) -> Vec<CustomMacro> {
    let Some(path) = macros_file_path(app) else {
        return default_macros();
    };
    let Ok(raw) = std::fs::read_to_string(path) else {
        return default_macros();
    };
    serde_json::from_str::<Vec<CustomMacro>>(&raw).unwrap_or_else(|_| default_macros())
}

pub fn save_all_macros(app: &AppHandle, items: &[CustomMacro]) -> Result<(), String> {
    let path = macros_file_path(app)
        .ok_or_else(|| "Gagal menentukan direktori konfigurasi.".to_string())?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|err| format!("Gagal membuat direktori konfigurasi: {err}"))?;
    }
    let json = serde_json::to_string_pretty(items)
        .map_err(|err| format!("Gagal serialisasi macros: {err}"))?;
    std::fs::write(path, json).map_err(|err| format!("Gagal menyimpan macros: {err}"))
}

pub fn upsert_macro(
    items: &mut Vec<CustomMacro>,
    mut item: CustomMacro,
) -> Result<CustomMacro, String> {
    item.name = item.name.trim().to_string();
    item.command = item.command.trim().to_string();
    item.shortcut = item.shortcut.trim().to_string();
    item.description = item.description.trim().to_string();

    if item.name.is_empty() {
        return Err("Nama macro tidak boleh kosong.".to_string());
    }
    if item.command.is_empty() {
        return Err("Perintah macro tidak boleh kosong.".to_string());
    }
    if item.id.trim().is_empty() {
        item.id = slugify_id(&item.name);
    }

    if let Some(existing) = items.iter_mut().find(|m| m.id == item.id) {
        *existing = item.clone();
    } else {
        items.push(item.clone());
    }
    Ok(item)
}

pub fn delete_macro_by_id(items: &mut Vec<CustomMacro>, id: &str) -> bool {
    let before = items.len();
    items.retain(|m| m.id != id);
    items.len() != before
}

pub fn find_macro_by_query<'a>(items: &'a [CustomMacro], query: &str) -> Option<&'a CustomMacro> {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return None;
    }
    items
        .iter()
        .find(|m| m.id.eq_ignore_ascii_case(&q) || m.name.to_ascii_lowercase() == q)
        .or_else(|| {
            items
                .iter()
                .find(|m| m.name.to_ascii_lowercase().contains(&q))
        })
}

pub fn execute_macro_capture(workspace: &Path, item: &CustomMacro) -> Result<MacroRunResult, String> {
    let output = Command::new("/bin/sh")
        .arg("-c")
        .arg(&item.command)
        .current_dir(workspace)
        .output()
        .map_err(|err| format!("Gagal menjalankan macro '{}': {err}", item.name))?;

    let exit_code = output.status.code().unwrap_or(-1);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let mut combined = String::new();
    if !stdout.trim().is_empty() {
        combined.push_str(stdout.trim());
    }
    if !stderr.trim().is_empty() {
        if !combined.is_empty() {
            combined.push('\n');
        }
        combined.push_str(stderr.trim());
    }
    if combined.is_empty() {
        combined = format!("Selesai dengan exit code {exit_code}.");
    }

    Ok(MacroRunResult {
        id: item.id.clone(),
        name: item.name.clone(),
        exit_code,
        output: combined,
        sent_to_terminal: false,
    })
}

fn slugify_id(name: &str) -> String {
    let slug: String = name
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let trimmed = slug.trim_matches('-').to_string();
    if trimmed.is_empty() {
        "custom-macro".to_string()
    } else {
        trimmed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upserts_finds_and_deletes_macros() {
        let mut list = default_macros();
        let added = upsert_macro(
            &mut list,
            CustomMacro {
                id: String::new(),
                name: "Lint Check".to_string(),
                command: "cargo clippy".to_string(),
                shortcut: "Cmd+Shift+5".to_string(),
                description: "Jalankan clippy".to_string(),
                run_in_terminal: true,
            },
        )
        .unwrap();

        assert_eq!(added.id, "lint-check");
        assert!(find_macro_by_query(&list, "lint check").is_some());
        assert!(delete_macro_by_id(&mut list, "lint-check"));
        assert!(find_macro_by_query(&list, "lint-check").is_none());
    }
}
