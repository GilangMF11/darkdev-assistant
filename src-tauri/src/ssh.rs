use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

const SSH_REL_PATH: &str = ".darkdev/ssh.json";
const MAX_PROFILES: usize = 100;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SshProfile {
    pub id: String,
    pub name: String,
    pub host: String,
    #[serde(default)]
    pub user: String,
    #[serde(default = "default_port")]
    pub port: u16,
    #[serde(default)]
    pub identity_file: Option<String>,
    #[serde(default = "default_source")]
    pub source: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SshProfileInput {
    pub id: Option<String>,
    pub name: String,
    pub host: String,
    #[serde(default)]
    pub user: String,
    #[serde(default = "default_port")]
    pub port: u16,
    #[serde(default)]
    pub identity_file: Option<String>,
}

fn default_port() -> u16 {
    22
}

fn default_source() -> String {
    "workspace".to_string()
}

fn is_safe_ssh_token(raw: &str) -> bool {
    !raw.is_empty()
        && raw.len() <= 128
        && !raw.starts_with('-')
        && raw
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | ':'))
}

fn is_safe_identity_path(raw: &str) -> bool {
    !raw.is_empty()
        && raw.len() <= 260
        && !raw.starts_with('-')
        && !raw
            .chars()
            .any(|c| matches!(c, ';' | '&' | '|' | '`' | '$' | '(' | ')' | '\n' | '\r' | '"' | '\''))
}

pub fn build_ssh_command(profile: &SshProfile) -> Result<String, String> {
    if !is_safe_ssh_token(&profile.host) {
        return Err("Invalid SSH host name.".to_string());
    }
    if !profile.user.is_empty() && !is_safe_ssh_token(&profile.user) {
        return Err("Invalid SSH username.".to_string());
    }
    let mut parts = vec!["ssh".to_string()];
    if profile.port != 0 && profile.port != 22 {
        parts.push("-p".to_string());
        parts.push(profile.port.to_string());
    }
    if let Some(id_file) = profile
        .identity_file
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if !is_safe_identity_path(id_file) {
            return Err("Invalid SSH identity file path.".to_string());
        }
        parts.push("-i".to_string());
        if id_file.contains(' ') {
            parts.push(format!("\"{id_file}\""));
        } else {
            parts.push(id_file.to_string());
        }
    }
    let target = if profile.user.is_empty() {
        profile.host.clone()
    } else {
        format!("{}@{}", profile.user, profile.host)
    };
    parts.push(target);
    Ok(parts.join(" "))
}

pub fn parse_ssh_config(raw: &str) -> Vec<SshProfile> {
    let mut profiles = Vec::new();
    let mut current: Option<SshProfile> = None;

    let flush = |slot: &mut Option<SshProfile>, out: &mut Vec<SshProfile>| {
        if let Some(mut p) = slot.take() {
            if p.host.is_empty() {
                p.host = p.name.clone();
            }
            if is_safe_ssh_token(&p.host) {
                out.push(p);
            }
        }
    };

    for line in raw.lines() {
        let trimmed = line.split('#').next().unwrap_or("").trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut iter = trimmed.splitn(2, |c: char| c.is_whitespace() || c == '=');
        let key = iter.next().unwrap_or("").trim().to_ascii_lowercase();
        let val = iter
            .next()
            .unwrap_or("")
            .trim()
            .trim_start_matches('=')
            .trim()
            .trim_matches('"')
            .to_string();
        if val.is_empty() {
            continue;
        }

        match key.as_str() {
            "host" => {
                flush(&mut current, &mut profiles);
                let alias = val.split_whitespace().next().unwrap_or("");
                if !alias.is_empty() && !alias.contains('*') && !alias.contains('?') {
                    current = Some(SshProfile {
                        id: format!("sshcfg-{alias}"),
                        name: alias.to_string(),
                        host: alias.to_string(),
                        user: String::new(),
                        port: 22,
                        identity_file: None,
                        source: "ssh_config".to_string(),
                    });
                }
            }
            "hostname" => {
                if let Some(ref mut p) = current {
                    p.host = val;
                }
            }
            "user" => {
                if let Some(ref mut p) = current {
                    p.user = val;
                }
            }
            "port" => {
                if let (Some(ref mut p), Ok(port)) = (current.as_mut(), val.parse::<u16>()) {
                    if port > 0 {
                        p.port = port;
                    }
                }
            }
            "identityfile" => {
                if let Some(ref mut p) = current {
                    p.identity_file = Some(val);
                }
            }
            _ => {}
        }
    }
    flush(&mut current, &mut profiles);
    profiles
}

fn load_workspace_profiles(workspace: &Path) -> Vec<SshProfile> {
    let path = workspace.join(SSH_REL_PATH);
    let Ok(raw) = fs::read_to_string(&path) else {
        return Vec::new();
    };
    let mut profiles: Vec<SshProfile> = serde_json::from_str(&raw).unwrap_or_default();
    for p in &mut profiles {
        p.source = "workspace".to_string();
        if p.port == 0 {
            p.port = 22;
        }
    }
    profiles
}

fn save_workspace_profiles(workspace: &Path, profiles: &[SshProfile]) -> Result<(), String> {
    let path = workspace.join(SSH_REL_PATH);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|err| format!("Failed to create .darkdev directory: {err}"))?;
    }
    let json = serde_json::to_string_pretty(profiles)
        .map_err(|err| format!("Failed to serialize SSH profiles: {err}"))?;
    fs::write(&path, json).map_err(|err| format!("Failed to write {}: {err}", path.display()))
}

fn user_ssh_config_path() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))?;
    Some(PathBuf::from(home).join(".ssh").join("config"))
}

pub fn list_profiles(workspace: &Path) -> Vec<SshProfile> {
    let mut out = load_workspace_profiles(workspace);
    if let Some(cfg_path) = user_ssh_config_path() {
        if let Ok(raw) = fs::read_to_string(&cfg_path) {
            for profile in parse_ssh_config(&raw) {
                if !out.iter().any(|p| p.name.eq_ignore_ascii_case(&profile.name)) {
                    out.push(profile);
                }
            }
        }
    }
    out
}

pub fn save_profile(workspace: &Path, input: SshProfileInput) -> Result<Vec<SshProfile>, String> {
    let name = input.name.trim().to_string();
    let host = input.host.trim().to_string();
    let user = input.user.trim().to_string();
    let port = if input.port == 0 { 22 } else { input.port };
    let identity_file = input
        .identity_file
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    if name.is_empty() {
        return Err("Profile name is required.".to_string());
    }
    if !is_safe_ssh_token(&host) {
        return Err("Invalid host name or IP address.".to_string());
    }
    if !user.is_empty() && !is_safe_ssh_token(&user) {
        return Err("Invalid SSH username.".to_string());
    }
    if let Some(ref id_file) = identity_file {
        if !is_safe_identity_path(id_file) {
            return Err("Invalid identity file path.".to_string());
        }
    }

    let mut saved = load_workspace_profiles(workspace);
    if let Some(existing_id) = input.id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(p) = saved.iter_mut().find(|p| p.id == existing_id) {
            p.name = name;
            p.host = host;
            p.user = user;
            p.port = port;
            p.identity_file = identity_file;
            save_workspace_profiles(workspace, &saved)?;
            return Ok(list_profiles(workspace));
        }
    }

    if saved.len() >= MAX_PROFILES {
        return Err(format!("SSH profile limit reached ({MAX_PROFILES})."));
    }

    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    saved.insert(
        0,
        SshProfile {
            id: format!("ssh-{:x}", nanos),
            name,
            host,
            user,
            port,
            identity_file,
            source: "workspace".to_string(),
        },
    );
    save_workspace_profiles(workspace, &saved)?;
    Ok(list_profiles(workspace))
}

pub fn delete_profile(workspace: &Path, id: &str) -> Result<Vec<SshProfile>, String> {
    let mut saved = load_workspace_profiles(workspace);
    let before = saved.len();
    saved.retain(|p| p.id != id);
    if saved.len() != before {
        save_workspace_profiles(workspace, &saved)?;
    }
    Ok(list_profiles(workspace))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ssh_config_and_skips_wildcards() {
        let cfg = r#"
# Global defaults
Host *
  ServerAliveInterval 60

Host prod-api
  HostName 10.0.1.42
  User deploy
  Port 2222
  IdentityFile ~/.ssh/prod_ed25519
"#;
        let parsed = parse_ssh_config(cfg);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].name, "prod-api");
        assert_eq!(parsed[0].host, "10.0.1.42");
        assert_eq!(parsed[0].user, "deploy");
        assert_eq!(parsed[0].port, 2222);
        assert_eq!(
            build_ssh_command(&parsed[0]).unwrap(),
            "ssh -p 2222 -i ~/.ssh/prod_ed25519 deploy@10.0.1.42"
        );
    }

    #[test]
    fn rejects_unsafe_ssh_command_injection() {
        let bad = SshProfile {
            id: "x".into(),
            name: "bad".into(),
            host: "10.0.0.1;rm -rf /".into(),
            user: "root".into(),
            port: 22,
            identity_file: None,
            source: "workspace".into(),
        };
        assert!(build_ssh_command(&bad).is_err());
    }
}
