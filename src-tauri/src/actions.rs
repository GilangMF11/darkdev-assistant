use std::process::Command;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedApp {
    pub display_name: String,
    pub launch_target: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LocalAction {
    OpenUrl { display: String, url: String },
    OpenApp(String),
}

/// Parses natural Indonesian/English commands for opening URLs, searching the web,
/// or launching local applications.
pub fn parse_local_action(prompt: &str) -> Option<LocalAction> {
    let trimmed = prompt.trim();
    if trimmed.is_empty() {
        return None;
    }

    // 1. Direct URL pasted without prefix (e.g., "https://github.com")
    if let Some(url) = normalize_safe_url(trimmed) {
        return Some(LocalAction::OpenUrl {
            display: trimmed.to_string(),
            url,
        });
    }

    let lower = trimmed.to_ascii_lowercase();

    // 2. Quick web search ("cari ...", "search ...", "google ...")
    let search_prefixes = ["cari di google ", "cari ", "search ", "google "];
    for prefix in search_prefixes {
        if lower.starts_with(prefix) {
            let query = trimmed[prefix.len()..].trim();
            if !query.is_empty() {
                let encoded = percent_encode_query(query);
                return Some(LocalAction::OpenUrl {
                    display: format!("pencarian \"{query}\""),
                    url: format!("https://www.google.com/search?q={encoded}"),
                });
            }
        }
    }

    // 3. Open URL / site shortcut / application ("buka ...", "open ...")
    let open_prefixes = [
        "tolong buka aplikasi ",
        "tolong buka ",
        "buka aplikasi ",
        "buka url ",
        "buka web ",
        "buka situs ",
        "bukakan aplikasi ",
        "bukakan ",
        "buka ",
        "please open app ",
        "please open ",
        "open app ",
        "open url ",
        "open ",
        "launch ",
    ];

    for prefix in open_prefixes {
        if lower.starts_with(prefix) {
            let candidate = trimmed[prefix.len()..]
                .trim()
                .trim_matches(|c: char| matches!(c, '!' | '?' | '"' | '\''));
            if candidate.is_empty() {
                return None;
            }

            if let Some((display, url)) = resolve_site_shortcut(candidate) {
                return Some(LocalAction::OpenUrl { display, url });
            }

            if let Some(url) = normalize_safe_url(candidate) {
                return Some(LocalAction::OpenUrl {
                    display: candidate.to_string(),
                    url,
                });
            }

            return Some(LocalAction::OpenApp(candidate.to_string()));
        }
    }

    None
}

fn resolve_site_shortcut(candidate: &str) -> Option<(String, String)> {
    let key = candidate.trim().to_ascii_lowercase();
    let (display, url) = match key.as_str() {
        "youtube" | "yt" => ("YouTube", "https://www.youtube.com"),
        "github" => ("GitHub", "https://github.com"),
        "google" => ("Google", "https://www.google.com"),
        "gmail" => ("Gmail", "https://mail.google.com"),
        "chatgpt" => ("ChatGPT", "https://chatgpt.com"),
        "gemini" => ("Gemini", "https://gemini.google.com"),
        "linkedin" => ("LinkedIn", "https://www.linkedin.com"),
        "x" | "twitter" => ("X", "https://x.com"),
        _ => return None,
    };
    Some((display.to_string(), url.to_string()))
}

/// Validates and normalizes an http/https URL or bare domain (e.g. `github.com`, `localhost:3000`).
/// Strictly rejects non-http(s) schemes and whitespace/control characters.
pub fn normalize_safe_url(input: &str) -> Option<String> {
    let s = input.trim();
    if s.is_empty() || s.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }

    let lower = s.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        let rest = s.split_once("://").map(|(_, r)| r).unwrap_or("");
        if rest.is_empty() {
            return None;
        }
        return Some(s.to_string());
    }

    // Reject other explicit schemes like javascript:, file:, data:, mailto:
    if let Some((scheme, _)) = lower.split_once(':') {
        if scheme != "localhost" && scheme.chars().all(|c| c.is_ascii_alphabetic()) {
            return None;
        }
    }

    if lower.starts_with("localhost:") || lower == "localhost" {
        return Some(format!("http://{s}"));
    }

    // Bare domain heuristic: contains a dot, valid host chars, TLD >= 2 alpha chars
    let host = s.split('/').next().unwrap_or("");
    let host_without_port = host.split(':').next().unwrap_or("");
    if host_without_port.contains('.')
        && !host_without_port.starts_with('.')
        && !host_without_port.ends_with('.')
        && host_without_port
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))
    {
        let tld = host_without_port.rsplit('.').next().unwrap_or("");
        if tld.len() >= 2 && tld.chars().all(|c| c.is_ascii_alphabetic()) {
            return Some(format!("https://{s}"));
        }
    }

    None
}

fn percent_encode_query(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 2);
    for b in input.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(char::from(b));
            }
            b' ' => out.push('+'),
            other => {
                out.push_str(&format!("%{other:02X}"));
            }
        }
    }
    out
}

/// Opens a validated http/https URL in the user's default browser without shell execution.
pub fn open_url(url: &str) -> Result<(), String> {
    let normalized = normalize_safe_url(url)
        .ok_or_else(|| "URL tidak valid atau tidak diizinkan.".to_string())?;

    #[cfg(target_os = "macos")]
    let status = Command::new("/usr/bin/open")
        .arg(&normalized)
        .status()
        .map_err(|err| format!("Gagal membuka URL di browser: {err}"))?;

    #[cfg(target_os = "windows")]
    let status = Command::new("cmd")
        .args(["/C", "start", "", &normalized])
        .status()
        .map_err(|err| format!("Gagal membuka URL di browser: {err}"))?;

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let status = Command::new("xdg-open")
        .arg(&normalized)
        .status()
        .map_err(|err| format!("Gagal membuka URL di browser: {err}"))?;

    if status.success() {
        Ok(())
    } else {
        Err(format!("Gagal membuka URL '{normalized}'."))
    }
}

/// Resolves common app aliases to OS-appropriate application names.
/// Rejects unsafe characters so no shell/path injection is possible.
pub fn resolve_app_target(raw_name: &str) -> Result<ResolvedApp, String> {
    let cleaned = raw_name.trim();
    if cleaned.is_empty() {
        return Err("Nama aplikasi kosong.".to_string());
    }

    if !cleaned
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.'))
    {
        return Err("Nama aplikasi mengandung karakter yang tidak diizinkan.".to_string());
    }

    let key = cleaned.to_ascii_lowercase();

    #[cfg(target_os = "macos")]
    let mapped: Option<(&str, &str)> = match key.as_str() {
        "browser" | "safari" => Some(("Safari", "Safari")),
        "chrome" | "google chrome" => Some(("Google Chrome", "Google Chrome")),
        "firefox" => Some(("Firefox", "Firefox")),
        "arc" => Some(("Arc", "Arc")),
        "brave" => Some(("Brave Browser", "Brave Browser")),
        "edge" => Some(("Microsoft Edge", "Microsoft Edge")),
        "vscode" | "vs code" | "code" | "visual studio code" => {
            Some(("Visual Studio Code", "Visual Studio Code"))
        }
        "cursor" => Some(("Cursor", "Cursor")),
        "terminal" | "term" => Some(("Terminal", "Terminal")),
        "iterm" | "iterm2" => Some(("iTerm", "iTerm")),
        "warp" => Some(("Warp", "Warp")),
        "finder" | "file" | "files" => Some(("Finder", "Finder")),
        "notes" | "catatan" => Some(("Notes", "Notes")),
        "calculator" | "kalkulator" | "calc" => Some(("Calculator", "Calculator")),
        "calendar" | "kalender" => Some(("Calendar", "Calendar")),
        "settings" | "pengaturan" | "system settings" => {
            Some(("System Settings", "System Settings"))
        }
        "spotify" => Some(("Spotify", "Spotify")),
        "music" | "musik" => Some(("Music", "Music")),
        "slack" => Some(("Slack", "Slack")),
        "discord" => Some(("Discord", "Discord")),
        "figma" => Some(("Figma", "Figma")),
        "notion" => Some(("Notion", "Notion")),
        "whatsapp" | "wa" => Some(("WhatsApp", "WhatsApp")),
        "telegram" => Some(("Telegram", "Telegram")),
        "postman" => Some(("Postman", "Postman")),
        "xcode" => Some(("Xcode", "Xcode")),
        _ => None,
    };

    #[cfg(target_os = "windows")]
    let mapped: Option<(&str, &str)> = match key.as_str() {
        "browser" | "edge" => Some(("Microsoft Edge", "msedge")),
        "chrome" | "google chrome" => Some(("Google Chrome", "chrome")),
        "firefox" => Some(("Firefox", "firefox")),
        "vscode" | "vs code" | "code" | "visual studio code" => {
            Some(("Visual Studio Code", "code"))
        }
        "terminal" | "cmd" | "powershell" => Some(("Windows Terminal", "wt")),
        "explorer" | "finder" | "files" => Some(("File Explorer", "explorer")),
        "notepad" | "notes" | "catatan" => Some(("Notepad", "notepad")),
        "calculator" | "kalkulator" | "calc" => Some(("Calculator", "calc")),
        "spotify" => Some(("Spotify", "spotify")),
        "discord" => Some(("Discord", "discord")),
        _ => None,
    };

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let mapped: Option<(&str, &str)> = None;

    if let Some((display, target)) = mapped {
        return Ok(ResolvedApp {
            display_name: display.to_string(),
            launch_target: target.to_string(),
        });
    }

    #[cfg(target_os = "macos")]
    {
        Ok(ResolvedApp {
            display_name: cleaned.to_string(),
            launch_target: cleaned.to_string(),
        })
    }

    #[cfg(not(target_os = "macos"))]
    {
        Err(format!(
            "Aplikasi '{cleaned}' belum ada di daftar shortcut sistem ini."
        ))
    }
}

/// Launches the resolved application directly without invoking a shell.
pub fn open_application(raw_name: &str) -> Result<ResolvedApp, String> {
    let resolved = resolve_app_target(raw_name)?;

    #[cfg(target_os = "macos")]
    let status = Command::new("/usr/bin/open")
        .arg("-a")
        .arg(&resolved.launch_target)
        .status()
        .map_err(|err| format!("Gagal menjalankan perintah open: {err}"))?;

    #[cfg(target_os = "windows")]
    let status = Command::new("cmd")
        .args(["/C", "start", "", &resolved.launch_target])
        .status()
        .map_err(|err| format!("Gagal membuka aplikasi: {err}"))?;

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let status = Command::new("xdg-open")
        .arg(&resolved.launch_target)
        .status()
        .map_err(|err| format!("Gagal membuka aplikasi: {err}"))?;

    if status.success() {
        Ok(resolved)
    } else {
        Err(format!(
            "Aplikasi '{}' tidak ditemukan atau gagal dibuka.",
            resolved.display_name
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_open_app_commands() {
        assert_eq!(
            parse_local_action("buka chrome"),
            Some(LocalAction::OpenApp("chrome".to_string()))
        );
        assert_eq!(
            parse_local_action("Tolong buka aplikasi VS Code!"),
            Some(LocalAction::OpenApp("VS Code".to_string()))
        );
        assert_eq!(parse_local_action("halo darkdev"), None);
    }

    #[test]
    fn parses_urls_site_shortcuts_and_search() {
        assert_eq!(
            parse_local_action("buka https://rust-lang.org"),
            Some(LocalAction::OpenUrl {
                display: "https://rust-lang.org".to_string(),
                url: "https://rust-lang.org".to_string(),
            })
        );
        assert_eq!(
            parse_local_action("buka github.com/tauri-apps"),
            Some(LocalAction::OpenUrl {
                display: "github.com/tauri-apps".to_string(),
                url: "https://github.com/tauri-apps".to_string(),
            })
        );
        assert_eq!(
            parse_local_action("buka youtube"),
            Some(LocalAction::OpenUrl {
                display: "YouTube".to_string(),
                url: "https://www.youtube.com".to_string(),
            })
        );
        assert_eq!(
            parse_local_action("buka localhost:3000"),
            Some(LocalAction::OpenUrl {
                display: "localhost:3000".to_string(),
                url: "http://localhost:3000".to_string(),
            })
        );
        assert_eq!(
            parse_local_action("cari rust tauri"),
            Some(LocalAction::OpenUrl {
                display: "pencarian \"rust tauri\"".to_string(),
                url: "https://www.google.com/search?q=rust+tauri".to_string(),
            })
        );
    }

    #[test]
    fn rejects_unsafe_urls_and_app_names() {
        assert_eq!(normalize_safe_url("javascript:alert(1)"), None);
        assert_eq!(normalize_safe_url("file:///etc/passwd"), None);
        assert!(resolve_app_target("chrome; rm -rf /").is_err());
        assert!(resolve_app_target("$(whoami)").is_err());
    }

    #[test]
    fn resolves_common_aliases() {
        let resolved = resolve_app_target("vscode").expect("vscode alias should resolve");
        assert_eq!(resolved.display_name, "Visual Studio Code");
    }
}
