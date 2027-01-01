use crate::platform::hide_console_window;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DockerContainer {
    pub id: String,
    pub name: String,
    pub image: String,
    pub state: String,
    pub status: String,
    pub ports: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DockerWorkspaceStatus {
    pub docker_available: bool,
    pub daemon_running: bool,
    pub has_dockerfile: bool,
    pub compose_file: Option<String>,
    pub containers: Vec<DockerContainer>,
    pub detail: String,
}

#[derive(Debug, Deserialize)]
struct RawDockerPsRow {
    #[serde(rename = "ID", default)]
    id: String,
    #[serde(rename = "Names", default)]
    names: String,
    #[serde(rename = "Image", default)]
    image: String,
    #[serde(rename = "State", default)]
    state: String,
    #[serde(rename = "Status", default)]
    status: String,
    #[serde(rename = "Ports", default)]
    ports: String,
}

pub fn detect_workspace_docker_files(workspace: &Path) -> (bool, Option<String>) {
    let has_dockerfile =
        workspace.join("Dockerfile").is_file() || workspace.join("dockerfile").is_file();
    let compose_candidates = [
        "compose.yaml",
        "compose.yml",
        "docker-compose.yml",
        "docker-compose.yaml",
    ];
    let compose_file = compose_candidates
        .iter()
        .find(|name| workspace.join(name).is_file())
        .map(|s| (*s).to_string());
    (has_dockerfile, compose_file)
}

pub fn is_safe_container_id(raw: &str) -> bool {
    let trimmed = raw.trim();
    !trimmed.is_empty()
        && trimmed.len() <= 128
        && !trimmed.starts_with('-')
        && trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

pub fn parse_docker_ps_json_lines(raw: &str) -> Vec<DockerContainer> {
    let mut out = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || !trimmed.starts_with('{') {
            continue;
        }
        if let Ok(row) = serde_json::from_str::<RawDockerPsRow>(trimmed) {
            if row.id.is_empty() {
                continue;
            }
            out.push(DockerContainer {
                id: row.id,
                name: row.names,
                image: row.image,
                state: row.state.to_ascii_lowercase(),
                status: row.status,
                ports: row.ports,
            });
        }
    }
    out
}

/// Resolves the Docker CLI binary beyond the GUI-inherited PATH (Docker Desktop app bundle,
/// Homebrew, and standard Windows installer locations).
pub fn resolve_docker_binary() -> String {
    if let Ok(custom) = std::env::var("DARKDEV_DOCKER_BIN") {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    let mut candidates: Vec<PathBuf> = Vec::new();
    #[cfg(target_os = "macos")]
    {
        for path in [
            "/usr/local/bin/docker",
            "/opt/homebrew/bin/docker",
            "/Applications/Docker.app/Contents/Resources/bin/docker",
        ] {
            candidates.push(PathBuf::from(path));
        }
        if let Some(home) = std::env::var_os("HOME") {
            candidates.push(PathBuf::from(home).join(".docker/bin/docker"));
        }
    }
    #[cfg(target_os = "windows")]
    {
        for base in ["C:\\Program Files", "C:\\Program Files (x86)"] {
            candidates.push(
                PathBuf::from(base)
                    .join("Docker")
                    .join("Docker")
                    .join("resources")
                    .join("bin")
                    .join("docker.exe"),
            );
        }
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            candidates.push(
                PathBuf::from(local)
                    .join("Docker")
                    .join("resources")
                    .join("bin")
                    .join("docker.exe"),
            );
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        for path in [
            "/usr/bin/docker",
            "/usr/local/bin/docker",
            "/snap/bin/docker",
        ] {
            candidates.push(PathBuf::from(path));
        }
    }
    for candidate in candidates {
        if candidate.is_file() {
            return candidate.to_string_lossy().to_string();
        }
    }
    "docker".to_string()
}

pub fn get_status(workspace: &Path) -> DockerWorkspaceStatus {
    get_status_with_binary(workspace, &resolve_docker_binary())
}

pub fn get_status_with_binary(workspace: &Path, docker_bin: &str) -> DockerWorkspaceStatus {
    let (has_dockerfile, compose_file) = detect_workspace_docker_files(workspace);

    let mut cmd = Command::new(docker_bin);
    cmd.args(["ps", "-a", "--format", "{{json .}}"]);
    let output = match hide_console_window(&mut cmd).output() {
        Ok(out) => out,
        Err(_) => {
            return DockerWorkspaceStatus {
                docker_available: false,
                daemon_running: false,
                has_dockerfile,
                compose_file,
                containers: Vec::new(),
                detail: "Docker CLI not found. Install Docker Desktop or Colima, then refresh."
                    .to_string(),
            };
        }
    };

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return DockerWorkspaceStatus {
            docker_available: true,
            daemon_running: false,
            has_dockerfile,
            compose_file,
            containers: Vec::new(),
            detail: if stderr.is_empty() {
                "Docker daemon is not running. Start Docker Desktop or Colima.".to_string()
            } else {
                stderr
            },
        };
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let containers = parse_docker_ps_json_lines(&stdout);
    let running_count = containers.iter().filter(|c| c.state == "running").count();

    DockerWorkspaceStatus {
        docker_available: true,
        daemon_running: true,
        has_dockerfile,
        compose_file,
        containers,
        detail: format!("{running_count} running"),
    }
}

pub fn container_action(id: &str, action: &str) -> Result<String, String> {
    if !is_safe_container_id(id) {
        return Err("Invalid container ID.".to_string());
    }
    let subcmd = match action.trim().to_ascii_lowercase().as_str() {
        "start" => "start",
        "stop" => "stop",
        "restart" => "restart",
        "remove" | "rm" => "rm",
        _ => return Err(format!("Unsupported Docker action '{action}'.")),
    };

    let mut cmd = Command::new(resolve_docker_binary());
    if subcmd == "rm" {
        cmd.args(["rm", "-f", id.trim()]);
    } else {
        cmd.args([subcmd, id.trim()]);
    }
    let output = hide_console_window(&mut cmd).output().map_err(|err| {
        format!("Failed to run docker {subcmd}: {err}. Is Docker installed and in PATH?")
    })?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            format!("docker {subcmd} failed.")
        } else {
            stderr
        });
    }
    Ok(format!("Container {subcmd} succeeded."))
}

pub fn compose_action(workspace: &Path, action: &str) -> Result<String, String> {
    let (_, compose_file) = detect_workspace_docker_files(workspace);
    if compose_file.is_none() {
        return Err("No docker-compose.yml or compose.yaml found in this workspace.".to_string());
    }
    let args: &[&str] = match action.trim().to_ascii_lowercase().as_str() {
        "up" => &["compose", "up", "-d"],
        "down" => &["compose", "down"],
        "restart" => &["compose", "restart"],
        _ => return Err(format!("Unsupported Compose action '{action}'.")),
    };

    let mut cmd = Command::new(resolve_docker_binary());
    cmd.args(args).current_dir(workspace);
    let output = hide_console_window(&mut cmd).output().map_err(|err| {
        format!("Failed to run docker compose: {err}. Is Docker installed and in PATH?")
    })?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            "docker compose command failed.".to_string()
        } else {
            stderr
        });
    }
    Ok(format!("docker compose {} completed.", action.trim()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    #[test]
    fn parses_docker_ps_ndjson_and_validates_container_ids() {
        let raw = r#"
{"ID":"a1b2c3d4e5f6","Names":"darkdev-postgres","Image":"postgres:16-alpine","State":"running","Status":"Up 3 hours","Ports":"0.0.0.0:5432->5432/tcp"}
{"ID":"f6e5d4c3b2a1","Names":"darkdev-redis","Image":"redis:7","State":"exited","Status":"Exited (0) 2 hours ago","Ports":""}
"#;
        let list = parse_docker_ps_json_lines(raw);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].name, "darkdev-postgres");
        assert_eq!(list[0].state, "running");
        assert_eq!(list[1].state, "exited");

        assert!(is_safe_container_id("a1b2c3d4e5f6"));
        assert!(is_safe_container_id("my_app-db.1"));
        assert!(!is_safe_container_id(""));
        assert!(!is_safe_container_id("-f"));
        assert!(!is_safe_container_id("abc;rm -rf /"));
    }

    #[test]
    fn detects_dockerfile_and_compose_in_workspace() {
        let dir: PathBuf =
            std::env::temp_dir().join(format!("darkdev-docker-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        assert_eq!(detect_workspace_docker_files(&dir), (false, None));

        fs::write(dir.join("Dockerfile"), "FROM alpine\n").unwrap();
        fs::write(dir.join("docker-compose.yml"), "services: {}\n").unwrap();
        assert_eq!(
            detect_workspace_docker_files(&dir),
            (true, Some("docker-compose.yml".to_string()))
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn reports_graceful_status_when_docker_cli_missing() {
        let dir: PathBuf =
            std::env::temp_dir().join(format!("darkdev-docker-missing-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let status = get_status_with_binary(&dir, "definitely-not-a-real-docker-cli");
        assert!(!status.docker_available);
        assert!(!status.daemon_running);
        assert!(status.containers.is_empty());
        assert!(status.detail.to_lowercase().contains("install"));

        let _ = fs::remove_dir_all(&dir);
    }
}
