use crate::platform::hide_console_window;
use serde::Serialize;
use std::path::Path;
use std::process::Command;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeInfo {
    pub path: String,
    pub head: String,
    pub branch: String,
    pub is_main: bool,
}

pub fn sanitize_worktree_slug(raw: &str) -> Result<String, String> {
    let mut slug = String::new();
    for ch in raw.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
        } else if matches!(ch, '-' | '_' | ' ' | '/') && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let clean = slug.trim_matches('-').to_string();
    if clean.is_empty() || clean.len() > 48 {
        return Err("Task slug must be 1–48 alphanumeric characters.".to_string());
    }
    Ok(clean)
}

pub fn parse_worktree_porcelain(raw: &str) -> Vec<WorktreeInfo> {
    let mut out = Vec::new();
    let mut path = String::new();
    let mut head = String::new();
    let mut branch = String::new();

    let flush = |out: &mut Vec<WorktreeInfo>, p: &mut String, h: &mut String, b: &mut String| {
        if !p.is_empty() {
            let is_main = out.is_empty();
            out.push(WorktreeInfo {
                path: std::mem::take(p),
                head: std::mem::take(h),
                branch: if b.is_empty() {
                    "detached".to_string()
                } else {
                    std::mem::take(b)
                },
                is_main,
            });
        }
    };

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            flush(&mut out, &mut path, &mut head, &mut branch);
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("worktree ") {
            path = rest.trim().to_string();
        } else if let Some(rest) = trimmed.strip_prefix("HEAD ") {
            head = rest.trim().chars().take(8).collect();
        } else if let Some(rest) = trimmed.strip_prefix("branch ") {
            branch = rest
                .trim()
                .strip_prefix("refs/heads/")
                .unwrap_or(rest.trim())
                .to_string();
        }
    }
    flush(&mut out, &mut path, &mut head, &mut branch);
    out
}

pub fn list_worktrees(workspace: &Path) -> Result<Vec<WorktreeInfo>, String> {
    let mut cmd = Command::new("git");
    cmd.args(["worktree", "list", "--porcelain"])
        .current_dir(workspace);
    let output = hide_console_window(&mut cmd)
        .output()
        .map_err(|err| format!("Failed to run git worktree: {err}"))?;
    if !output.status.success() {
        return Ok(Vec::new());
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    Ok(parse_worktree_porcelain(&stdout))
}

pub fn create_worktree(workspace: &Path, task_name: &str) -> Result<WorktreeInfo, String> {
    let slug = sanitize_worktree_slug(task_name)?;
    let wt_root = workspace.join(".darkdev").join("worktrees");
    std::fs::create_dir_all(&wt_root)
        .map_err(|err| format!("Failed to create worktrees directory: {err}"))?;
    let target_dir = wt_root.join(&slug);
    let branch_name = format!("darkdev/{slug}");

    let mut cmd = Command::new("git");
    cmd.args([
        "worktree",
        "add",
        "-b",
        &branch_name,
        &target_dir.to_string_lossy(),
    ])
    .current_dir(workspace);
    let output = hide_console_window(&mut cmd)
        .output()
        .map_err(|err| format!("Failed to create git worktree: {err}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            "git worktree add failed.".to_string()
        } else {
            stderr
        });
    }

    Ok(WorktreeInfo {
        path: target_dir.to_string_lossy().to_string(),
        head: "HEAD".to_string(),
        branch: branch_name,
        is_main: false,
    })
}

pub fn remove_worktree(workspace: &Path, worktree_path: &str) -> Result<String, String> {
    let trimmed = worktree_path.trim();
    if trimmed.is_empty() {
        return Err("Worktree path cannot be empty.".to_string());
    }
    let mut cmd = Command::new("git");
    cmd.args(["worktree", "remove", "--force", trimmed])
        .current_dir(workspace);
    let output = hide_console_window(&mut cmd)
        .output()
        .map_err(|err| format!("Failed to remove git worktree: {err}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            "git worktree remove failed.".to_string()
        } else {
            stderr
        });
    }
    Ok("Worktree removed.".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_slugs_and_parses_worktree_porcelain() {
        assert_eq!(sanitize_worktree_slug("Fix Auth Flow!").unwrap(), "fix-auth-flow");
        assert!(sanitize_worktree_slug("   ").is_err());

        let porcelain = "\
worktree /Users/dev/app
HEAD 1234567890abcdef
branch refs/heads/main

worktree /Users/dev/app/.darkdev/worktrees/api-refactor
HEAD fedcba0987654321
branch refs/heads/darkdev/api-refactor
";
        let list = parse_worktree_porcelain(porcelain);
        assert_eq!(list.len(), 2);
        assert!(list[0].is_main);
        assert_eq!(list[0].branch, "main");
        assert!(!list[1].is_main);
        assert_eq!(list[1].branch, "darkdev/api-refactor");
        assert_eq!(list[1].head, "fedcba09");
    }
}
