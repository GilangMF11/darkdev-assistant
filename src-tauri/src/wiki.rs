use crate::agent::resolve_workspace_path;
use serde::Serialize;
use std::fs;
use std::path::Path;

const MAX_WIKI_PAGES: usize = 200;
const MAX_WIKI_BYTES: u64 = 512 * 1024;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WikiPageSummary {
    pub rel_path: String,
    pub title: String,
    pub folder: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WikiPageContent {
    pub rel_path: String,
    pub title: String,
    pub content: String,
}

fn extract_markdown_title(rel_path: &str, content: &str) -> String {
    for line in content.lines().take(20) {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("# ") {
            let clean = rest.trim();
            if !clean.is_empty() {
                return clean.to_string();
            }
        }
    }
    Path::new(rel_path)
        .file_stem()
        .map(|s| s.to_string_lossy().replace(['-', '_'], " "))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| rel_path.to_string())
}

fn scan_markdown_dir(
    workspace: &Path,
    dir: &Path,
    depth: usize,
    out: &mut Vec<WikiPageSummary>,
) {
    if depth > 4 || out.len() >= MAX_WIKI_PAGES || !dir.is_dir() {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<_> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();

    for path in paths {
        if out.len() >= MAX_WIKI_PAGES {
            break;
        }
        if path.is_dir() {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if name.starts_with('.') || name == "node_modules" || name == "target" {
                continue;
            }
            scan_markdown_dir(workspace, &path, depth + 1, out);
        } else if path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("md"))
            .unwrap_or(false)
        {
            if let Ok(rel) = path.strip_prefix(workspace) {
                let rel_path = rel.to_string_lossy().replace('\\', "/");
                let content = fs::read_to_string(&path).unwrap_or_default();
                let title = extract_markdown_title(&rel_path, &content);
                let folder = rel
                    .parent()
                    .map(|p| p.to_string_lossy().replace('\\', "/"))
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "Root".to_string());
                out.push(WikiPageSummary {
                    rel_path,
                    title,
                    folder,
                });
            }
        }
    }
}

pub fn list_pages(workspace: &Path) -> Result<Vec<WikiPageSummary>, String> {
    let mut out = Vec::new();

    for root_doc in ["README.md", "CHANGELOG.md"] {
        let path = workspace.join(root_doc);
        if path.is_file() {
            let content = fs::read_to_string(&path).unwrap_or_default();
            out.push(WikiPageSummary {
                rel_path: root_doc.to_string(),
                title: extract_markdown_title(root_doc, &content),
                folder: "Root".to_string(),
            });
        }
    }

    scan_markdown_dir(workspace, &workspace.join("docs"), 0, &mut out);
    scan_markdown_dir(workspace, &workspace.join(".darkdev/wiki"), 0, &mut out);
    Ok(out)
}

pub fn read_page(workspace: &Path, rel_path: &str) -> Result<WikiPageContent, String> {
    let resolved = resolve_workspace_path(workspace, rel_path)?;
    if !resolved.is_file() {
        return Err(format!("Wiki page '{rel_path}' not found."));
    }
    let meta = fs::metadata(&resolved)
        .map_err(|err| format!("Failed to read metadata for '{rel_path}': {err}"))?;
    if meta.len() > MAX_WIKI_BYTES {
        return Err(format!("Wiki page '{rel_path}' exceeds 512 KB limit."));
    }
    let content = fs::read_to_string(&resolved)
        .map_err(|err| format!("Failed to read '{rel_path}': {err}"))?;
    let clean_rel = rel_path.trim().replace('\\', "/");
    let title = extract_markdown_title(&clean_rel, &content);
    Ok(WikiPageContent {
        rel_path: clean_rel,
        title,
        content,
    })
}

pub fn save_page(
    workspace: &Path,
    rel_path: &str,
    content: &str,
) -> Result<WikiPageContent, String> {
    let mut clean = rel_path.trim().replace('\\', "/");
    if clean.is_empty() {
        return Err("Wiki page path cannot be empty.".to_string());
    }
    if !clean.contains('/') {
        clean = format!("docs/{clean}");
    }
    if !clean.to_ascii_lowercase().ends_with(".md") {
        clean.push_str(".md");
    }
    let resolved = resolve_workspace_path(workspace, &clean)?;
    if let Some(parent) = resolved.parent() {
        fs::create_dir_all(parent)
            .map_err(|err| format!("Failed to create wiki directory: {err}"))?;
    }
    fs::write(&resolved, content)
        .map_err(|err| format!("Failed to write '{clean}': {err}"))?;
    Ok(WikiPageContent {
        title: extract_markdown_title(&clean, content),
        rel_path: clean,
        content: content.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("darkdev-wiki-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn saves_lists_and_reads_wiki_pages_with_h1_titles() {
        let ws = temp_dir("basic");
        let saved = save_page(&ws, "architecture-notes", "# System Overview\n\nSee [[API]].").unwrap();
        assert_eq!(saved.rel_path, "docs/architecture-notes.md");
        assert_eq!(saved.title, "System Overview");

        let pages = list_pages(&ws).unwrap();
        assert_eq!(pages.len(), 1);
        assert_eq!(pages[0].title, "System Overview");
        assert_eq!(pages[0].folder, "docs");

        let loaded = read_page(&ws, "docs/architecture-notes.md").unwrap();
        assert_eq!(loaded.content, "# System Overview\n\nSee [[API]].");

        let _ = fs::remove_dir_all(&ws);
    }
}
