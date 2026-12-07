use std::process::Command;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedApp {
    pub display_name: String,
    pub launch_target: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppMediaAction {
    Play,
    Pause,
    Next,
    Previous,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BrowserCommand {
    CloseTab,
    ReloadTab,
    NextTrack,
    PreviousTrack,
    PlayPause,
    SearchYouTube(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaCommand {
    PlayPause,
    Next,
    Previous,
    Mute,
    Unmute,
    VolumeUp,
    VolumeDown,
    AppSpecific {
        app: &'static str,
        action: AppMediaAction,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LocalAction {
    OpenUrl {
        display: String,
        url: String,
    },
    OpenApp(String),
    CloseApp(String),
    Media(MediaCommand),
    Browser(BrowserCommand),
    Suggest {
        input: String,
        suggestions: Vec<String>,
    },
}

const SITE_SHORTCUTS: &[(&str, &str, &str)] = &[
    ("youtube", "YouTube", "https://www.youtube.com"),
    ("yt", "YouTube", "https://www.youtube.com"),
    ("github", "GitHub", "https://github.com"),
    ("gh", "GitHub", "https://github.com"),
    ("google", "Google", "https://www.google.com"),
    ("gmail", "Gmail", "https://mail.google.com"),
    ("mail", "Gmail", "https://mail.google.com"),
    ("chatgpt", "ChatGPT", "https://chatgpt.com"),
    ("gpt", "ChatGPT", "https://chatgpt.com"),
    ("claude", "Claude", "https://claude.ai"),
    ("gemini", "Gemini", "https://gemini.google.com"),
    ("linkedin", "LinkedIn", "https://www.linkedin.com"),
    ("li", "LinkedIn", "https://www.linkedin.com"),
    ("x", "X", "https://x.com"),
    ("twitter", "X", "https://x.com"),
    ("tw", "X", "https://x.com"),
    ("facebook", "Facebook", "https://www.facebook.com"),
    ("fb", "Facebook", "https://www.facebook.com"),
    ("instagram", "Instagram", "https://www.instagram.com"),
    ("ig", "Instagram", "https://www.instagram.com"),
    ("reddit", "Reddit", "https://www.reddit.com"),
    ("netflix", "Netflix", "https://www.netflix.com"),
    (
        "stackoverflow",
        "Stack Overflow",
        "https://stackoverflow.com",
    ),
    ("so", "Stack Overflow", "https://stackoverflow.com"),
    ("gdocs", "Google Docs", "https://docs.google.com"),
    ("docs", "Google Docs", "https://docs.google.com"),
    ("gmaps", "Google Maps", "https://maps.google.com"),
    ("maps", "Google Maps", "https://maps.google.com"),
    ("gdrive", "Google Drive", "https://drive.google.com"),
    ("drive", "Google Drive", "https://drive.google.com"),
    ("gmeet", "Google Meet", "https://meet.google.com"),
    ("meet", "Google Meet", "https://meet.google.com"),
    ("gcal", "Google Calendar", "https://calendar.google.com"),
    ("sheets", "Google Sheets", "https://sheets.google.com"),
    ("slides", "Google Slides", "https://slides.google.com"),
    (
        "translate",
        "Google Translate",
        "https://translate.google.com",
    ),
    ("tiktok", "TikTok", "https://www.tiktok.com"),
];

const APP_ALIASES: &[&str] = &[
    "safari",
    "chrome",
    "google chrome",
    "firefox",
    "arc",
    "brave",
    "edge",
    "vscode",
    "vs code",
    "vsc",
    "code",
    "visual studio code",
    "cursor",
    "terminal",
    "term",
    "iterm",
    "iterm2",
    "warp",
    "finder",
    "file",
    "files",
    "notes",
    "catatan",
    "calculator",
    "kalkulator",
    "kalku",
    "calc",
    "calendar",
    "kalender",
    "settings",
    "pengaturan",
    "system settings",
    "spotify",
    "music",
    "musik",
    "slack",
    "discord",
    "figma",
    "notion",
    "whatsapp",
    "wa",
    "telegram",
    "postman",
    "xcode",
    "explorer",
    "notepad",
    "cmd",
    "powershell",
];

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

    // 2. Active browser / YouTube tab controls ("ganti lagu", "putar lagu X di youtube", "tutup tab", "reload")
    if let Some(browser_cmd) = parse_browser_command(&lower) {
        return Some(LocalAction::Browser(browser_cmd));
    }

    // 2b. Media & system volume controls ("pause youtube", "pause spotify", "play", "next", "mute", ...)
    if let Some(media) = parse_media_command(&lower) {
        return Some(LocalAction::Media(media));
    }

    // 3. Close application ("tutup chrome", "close spotify", "quit slack")
    let close_prefixes = [
        "tolong tutup aplikasi ",
        "tolong tutup ",
        "tutup aplikasi ",
        "tutup ",
        "please close app ",
        "please close ",
        "close app ",
        "close ",
        "quit ",
    ];
    for prefix in close_prefixes {
        if lower.starts_with(prefix) {
            let candidate = trimmed[prefix.len()..]
                .trim()
                .trim_matches(|c: char| matches!(c, '!' | '?' | '"' | '\''));
            if !candidate.is_empty() {
                if let Some(alias) = fuzzy_app_alias(candidate) {
                    return Some(LocalAction::CloseApp(alias.to_string()));
                }
                return Some(LocalAction::CloseApp(candidate.to_string()));
            }
        }
    }

    // 4. Quick web search ("cari ...", "search ...", "google ...")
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

            if let Some(alias) = fuzzy_app_alias(candidate) {
                return Some(LocalAction::OpenApp(alias.to_string()));
            }

            let suggestions = suggest_targets(candidate);
            if !suggestions.is_empty() {
                return Some(LocalAction::Suggest {
                    input: candidate.to_string(),
                    suggestions,
                });
            }

            return Some(LocalAction::OpenApp(candidate.to_string()));
        }
    }

    None
}

fn parse_media_command(lower: &str) -> Option<MediaCommand> {
    let mut cleaned = lower
        .trim()
        .trim_matches(|c: char| matches!(c, '!' | '?' | '.' | '"' | '\''))
        .trim();

    // Strip optional polite prefixes.
    for polite in ["tolong ", "please ", "coba "] {
        if let Some(rest) = cleaned.strip_prefix(polite) {
            cleaned = rest.trim();
            break;
        }
    }

    // Strip trailing filler words.
    for suffix in [" dong", " ya", " dulu", " sekarang"] {
        if let Some(rest) = cleaned.strip_suffix(suffix) {
            cleaned = rest.trim();
        }
    }

    // Targeted Spotify / Apple Music commands (Level 3 AppleScript control without touching YouTube)
    for (target_phrase, app_name) in [
        ("spotify", "Spotify"),
        ("apple music", "Music"),
    ] {
        if let Some(prefix) = cleaned.strip_suffix(target_phrase) {
            let verb = prefix.trim();
            if matches!(verb, "pause" | "jeda" | "stop" | "berhenti" | "hentikan") {
                return Some(MediaCommand::AppSpecific {
                    app: app_name,
                    action: AppMediaAction::Pause,
                });
            }
            if matches!(verb, "play" | "resume" | "lanjutkan" | "putar") {
                return Some(MediaCommand::AppSpecific {
                    app: app_name,
                    action: AppMediaAction::Play,
                });
            }
            if matches!(verb, "next" | "skip" | "selanjutnya") {
                return Some(MediaCommand::AppSpecific {
                    app: app_name,
                    action: AppMediaAction::Next,
                });
            }
            if matches!(verb, "prev" | "previous" | "sebelumnya") {
                return Some(MediaCommand::AppSpecific {
                    app: app_name,
                    action: AppMediaAction::Previous,
                });
            }
        }
    }

    if matches!(
        cleaned,
        "mute" | "bisukan" | "matikan suara" | "senyapkan" | "mute suara" | "mute volume"
    ) {
        return Some(MediaCommand::Mute);
    }

    if matches!(
        cleaned,
        "unmute" | "nyalakan suara" | "aktifkan suara" | "bunyikan" | "unmute suara"
    ) {
        return Some(MediaCommand::Unmute);
    }

    if matches!(
        cleaned,
        "volume up"
            | "volume naik"
            | "naikkan volume"
            | "besarkan volume"
            | "besarkan suara"
            | "keraskan suara"
            | "keraskan volume"
            | "tambah volume"
    ) {
        return Some(MediaCommand::VolumeUp);
    }

    if matches!(
        cleaned,
        "volume down"
            | "volume turun"
            | "turunkan volume"
            | "kecilkan volume"
            | "kecilkan suara"
            | "pelankan suara"
            | "pelankan volume"
            | "kurangi volume"
    ) {
        return Some(MediaCommand::VolumeDown);
    }

    if matches!(
        cleaned,
        "next"
            | "next track"
            | "next song"
            | "next video"
            | "lagu selanjutnya"
            | "video selanjutnya"
            | "selanjutnya"
            | "skip"
            | "skip lagu"
            | "skip video"
            | "lewatkan"
    ) {
        return Some(MediaCommand::Next);
    }

    if matches!(
        cleaned,
        "prev"
            | "previous"
            | "previous track"
            | "previous song"
            | "lagu sebelumnya"
            | "video sebelumnya"
            | "sebelumnya"
    ) {
        return Some(MediaCommand::Previous);
    }

    let is_media_target = |rest: &str| {
        let target = rest.trim();
        target.is_empty()
            || matches!(
                target,
                "youtube"
                    | "yt"
                    | "video"
                    | "videonya"
                    | "musik"
                    | "musiknya"
                    | "music"
                    | "lagu"
                    | "lagunya"
                    | "spotify"
                    | "media"
                    | "netflix"
                    | "audio"
                    | "podcast"
                    | "ini"
            )
    };

    for verb in ["pause", "jeda", "play", "resume", "lanjutkan", "putar"] {
        if cleaned == verb {
            return Some(MediaCommand::PlayPause);
        }
        if let Some(rest) = cleaned.strip_prefix(verb) {
            if rest.starts_with(' ') && is_media_target(rest) {
                return Some(MediaCommand::PlayPause);
            }
        }
    }

    for stop_verb in ["stop ", "berhenti ", "hentikan "] {
        if let Some(rest) = cleaned.strip_prefix(stop_verb) {
            if !rest.trim().is_empty() && is_media_target(rest) {
                return Some(MediaCommand::PlayPause);
            }
        }
    }

    None
}

fn parse_browser_command(lower: &str) -> Option<BrowserCommand> {
    let mut cleaned = lower
        .trim()
        .trim_matches(|c: char| matches!(c, '!' | '?' | '.' | '"' | '\''))
        .trim();

    for polite in ["tolong ", "please ", "coba "] {
        if let Some(rest) = cleaned.strip_prefix(polite) {
            cleaned = rest.trim();
            break;
        }
    }

    for suffix in [" dong", " ya", " ini", " sekarang"] {
        if let Some(rest) = cleaned.strip_suffix(suffix) {
            cleaned = rest.trim();
        }
    }

    if matches!(cleaned, "tutup tab" | "close tab") {
        return Some(BrowserCommand::CloseTab);
    }

    if matches!(
        cleaned,
        "reload"
            | "reload tab"
            | "reload halaman"
            | "refresh"
            | "refresh tab"
            | "refresh halaman"
            | "muat ulang"
    ) {
        return Some(BrowserCommand::ReloadTab);
    }

    if matches!(
        cleaned,
        "ganti lagu"
            | "ganti lagu youtube"
            | "ganti lagu di youtube"
            | "ganti lagu dari youtube"
            | "ganti video"
            | "ganti video youtube"
            | "ganti video di youtube"
            | "next youtube"
            | "skip youtube"
            | "next video youtube"
            | "lagu berikutnya di youtube"
            | "lagu selanjutnya di youtube"
    ) {
        return Some(BrowserCommand::NextTrack);
    }

    if matches!(
        cleaned,
        "prev youtube"
            | "previous youtube"
            | "lagu sebelumnya di youtube"
            | "video sebelumnya di youtube"
    ) {
        return Some(BrowserCommand::PreviousTrack);
    }

    if matches!(
        cleaned,
        "pause youtube" | "jeda youtube" | "play youtube" | "lanjutkan youtube"
    ) {
        return Some(BrowserCommand::PlayPause);
    }

    // Direct YouTube song/video switch: "ganti lagu ke <judul>", "putar lagu <judul> di youtube"
    for prefix in [
        "ganti lagu youtube ke ",
        "ganti lagu di youtube ke ",
        "ganti lagu dari youtube ke ",
        "ganti lagu ke ",
        "putar lagu ",
        "play lagu ",
        "cari lagu ",
    ] {
        if let Some(rest) = cleaned.strip_prefix(prefix) {
            let query = rest
                .trim()
                .trim_end_matches(" di youtube")
                .trim_end_matches(" dari youtube")
                .trim_end_matches(" youtube")
                .trim();
            if !query.is_empty() {
                return Some(BrowserCommand::SearchYouTube(query.to_string()));
            }
        }
    }

    None
}

fn normalize_word(value: &str) -> String {
    value
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

fn max_auto_distance(len: usize) -> usize {
    match len {
        0..=3 => 0,
        4..=7 => 1,
        8..=12 => 2,
        _ => 3,
    }
}

fn max_suggest_distance(len: usize) -> usize {
    max_auto_distance(len) + 1
}

fn shares_initial(input: &str, candidate: &str) -> bool {
    input.chars().next() == candidate.chars().next()
}

fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    if a.is_empty() {
        return b.len();
    }
    if b.is_empty() {
        return a.len();
    }

    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut curr = vec![0; b.len() + 1];

    for (i, ca) in a.iter().enumerate() {
        curr[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let cost = if ca == cb { 0 } else { 1 };
            curr[j + 1] = (prev[j + 1] + 1).min(curr[j] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut curr);
    }

    prev[b.len()]
}

fn resolve_site_shortcut(candidate: &str) -> Option<(String, String)> {
    let input = normalize_word(candidate);
    if input.is_empty() {
        return None;
    }

    let threshold = max_auto_distance(input.chars().count());
    let mut best: Option<(usize, &(&str, &str, &str))> = None;

    for entry in SITE_SHORTCUTS {
        let key = normalize_word(entry.0);
        let distance = edit_distance(&input, &key);
        if distance <= threshold
            && shares_initial(&input, &key)
            && best.is_none_or(|(best_distance, _)| distance < best_distance)
        {
            best = Some((distance, entry));
        }
    }

    best.map(|(_, entry)| (entry.1.to_string(), entry.2.to_string()))
}

fn fuzzy_app_alias(candidate: &str) -> Option<&'static str> {
    let input = normalize_word(candidate);
    if input.is_empty() {
        return None;
    }

    let threshold = max_auto_distance(input.chars().count());
    APP_ALIASES
        .iter()
        .filter_map(|alias| {
            let key = normalize_word(alias);
            let distance = edit_distance(&input, &key);
            (distance <= threshold && shares_initial(&input, &key)).then_some((distance, *alias))
        })
        .min_by_key(|(distance, _)| *distance)
        .map(|(_, alias)| alias)
}

fn suggest_targets(candidate: &str) -> Vec<String> {
    let input = normalize_word(candidate);
    if input.is_empty() {
        return Vec::new();
    }

    let threshold = max_suggest_distance(input.chars().count());
    let mut scored: Vec<(usize, String)> = Vec::new();

    for entry in SITE_SHORTCUTS {
        let key = normalize_word(entry.0);
        let distance = edit_distance(&input, &key);
        if distance <= threshold && shares_initial(&input, &key) {
            scored.push((distance, entry.1.to_string()));
        }
    }

    for alias in APP_ALIASES {
        let key = normalize_word(alias);
        let distance = edit_distance(&input, &key);
        if distance <= threshold && shares_initial(&input, &key) {
            scored.push((distance, alias.to_string()));
        }
    }

    scored.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.len().cmp(&b.1.len())));

    let mut suggestions: Vec<String> = Vec::new();
    for (_, label) in scored {
        if suggestions
            .iter()
            .any(|existing| existing.eq_ignore_ascii_case(&label))
        {
            continue;
        }
        suggestions.push(label);
        if suggestions.len() == 3 {
            break;
        }
    }
    suggestions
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

pub(crate) fn percent_encode_query(input: &str) -> String {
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
    let status = {
        let mut cmd = Command::new("cmd");
        cmd.args(["/C", "start", "", &normalized]);
        crate::platform::hide_console_window(&mut cmd)
            .status()
            .map_err(|err| format!("Gagal membuka URL di browser: {err}"))?
    };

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

    if cleaned.starts_with('-')
        || cleaned.starts_with('.')
        || cleaned.ends_with('.')
        || cleaned.contains("..")
        || cleaned.chars().all(|c| c == '.' || c == ' ')
        || !cleaned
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
        "vscode" | "vs code" | "vsc" | "code" | "visual studio code" => {
            Some(("Visual Studio Code", "Visual Studio Code"))
        }
        "cursor" => Some(("Cursor", "Cursor")),
        "terminal" | "term" => Some(("Terminal", "Terminal")),
        "iterm" | "iterm2" => Some(("iTerm", "iTerm")),
        "warp" => Some(("Warp", "Warp")),
        "finder" | "file" | "files" => Some(("Finder", "Finder")),
        "notes" | "catatan" => Some(("Notes", "Notes")),
        "calculator" | "kalkulator" | "kalku" | "calc" => Some(("Calculator", "Calculator")),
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
        "brave" => Some(("Brave Browser", "brave")),
        "vscode" | "vs code" | "vsc" | "code" | "visual studio code" => {
            Some(("Visual Studio Code", "code"))
        }
        "cursor" => Some(("Cursor", "cursor")),
        "terminal" | "term" | "cmd" | "powershell" => Some(("Windows Terminal", "wt")),
        "explorer" | "finder" | "file" | "files" => Some(("File Explorer", "explorer")),
        "notepad" | "notes" | "catatan" => Some(("Notepad", "notepad")),
        "calculator" | "kalkulator" | "kalku" | "calc" => Some(("Calculator", "calc")),
        "settings" | "pengaturan" | "system settings" => Some(("Settings", "ms-settings:")),
        "spotify" => Some(("Spotify", "spotify")),
        "discord" => Some(("Discord", "discord")),
        "slack" => Some(("Slack", "slack")),
        "figma" => Some(("Figma", "figma")),
        "notion" => Some(("Notion", "notion")),
        "whatsapp" | "wa" => Some(("WhatsApp", "whatsapp:")),
        "telegram" => Some(("Telegram", "telegram")),
        "postman" => Some(("Postman", "postman")),
        _ => None,
    };

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let mapped: Option<(&str, &str)> = match key.as_str() {
        "browser" | "firefox" => Some(("Firefox", "firefox")),
        "chrome" | "google chrome" => Some(("Google Chrome", "google-chrome")),
        "brave" => Some(("Brave Browser", "brave-browser")),
        "edge" => Some(("Microsoft Edge", "microsoft-edge")),
        "vscode" | "vs code" | "vsc" | "code" | "visual studio code" => {
            Some(("Visual Studio Code", "code"))
        }
        "cursor" => Some(("Cursor", "cursor")),
        "terminal" | "term" => Some(("Terminal", "x-terminal-emulator")),
        "finder" | "file" | "files" | "nautilus" => Some(("Files", "nautilus")),
        "calculator" | "kalkulator" | "kalku" | "calc" => {
            Some(("Calculator", "gnome-calculator"))
        }
        "settings" | "pengaturan" | "system settings" => {
            Some(("Settings", "gnome-control-center"))
        }
        "spotify" => Some(("Spotify", "spotify")),
        "discord" => Some(("Discord", "discord")),
        "slack" => Some(("Slack", "slack")),
        "telegram" => Some(("Telegram", "telegram-desktop")),
        "postman" => Some(("Postman", "postman")),
        _ => None,
    };

    if let Some((display, target)) = mapped {
        return Ok(ResolvedApp {
            display_name: display.to_string(),
            launch_target: target.to_string(),
        });
    }

    // On non-macOS, disallow spaces in unmapped passthrough names so extra CLI args cannot be injected.
    #[cfg(not(target_os = "macos"))]
    if cleaned.contains(' ') {
        return Err(format!(
            "Aplikasi '{cleaned}' tidak dikenali. Gunakan nama executable tunggal atau alias bawaan."
        ));
    }

    // On Windows, block local script/installer extensions on passthrough so `cmd /C start` won't execute them.
    #[cfg(target_os = "windows")]
    if matches!(
        std::path::Path::new(&key)
            .extension()
            .and_then(|e| e.to_str()),
        Some("bat" | "cmd" | "ps1" | "vbs" | "js" | "msi" | "scr")
    ) {
        return Err(format!(
            "Ekstensi skrip/installer '{cleaned}' tidak diizinkan untuk dijalankan."
        ));
    }

    Ok(ResolvedApp {
        display_name: cleaned.to_string(),
        launch_target: cleaned.to_string(),
    })
}

/// Launches the resolved application using OS-native commands.
pub fn open_application(raw_name: &str) -> Result<ResolvedApp, String> {
    let resolved = resolve_app_target(raw_name)?;

    #[cfg(target_os = "macos")]
    {
        let status = Command::new("/usr/bin/open")
            .arg("-a")
            .arg(&resolved.launch_target)
            .status()
            .map_err(|err| format!("Gagal menjalankan perintah open: {err}"))?;
        if status.success() {
            return Ok(resolved);
        }
    }

    #[cfg(target_os = "windows")]
    {
        let mut cmd = Command::new("cmd");
        cmd.args(["/C", "start", "", &resolved.launch_target]);
        let status = crate::platform::hide_console_window(&mut cmd)
            .status()
            .map_err(|err| format!("Gagal membuka aplikasi: {err}"))?;
        if status.success() {
            return Ok(resolved);
        }
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        // ponytail: spawn langsung binary Linux (reap di thread terpisah agar tidak zombie) lalu fallback gtk-launch
        if let Ok(mut child) = Command::new(&resolved.launch_target)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
        {
            std::thread::spawn(move || {
                let _ = child.wait();
            });
            return Ok(resolved);
        }
        if Command::new("gtk-launch")
            .args(["--", &resolved.launch_target])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
        {
            return Ok(resolved);
        }
    }

    Err(format!(
        "Aplikasi '{}' tidak ditemukan atau gagal dibuka.",
        resolved.display_name
    ))
}

/// Gracefully quits the resolved application.
pub fn close_application(raw_name: &str) -> Result<ResolvedApp, String> {
    let resolved = resolve_app_target(raw_name)?;
    let lower = resolved.launch_target.to_ascii_lowercase();
    if lower.starts_with("darkdev-assista") || lower == "darkdev assistant" {
        return Err("Gunakan menu System Tray untuk keluar dari Darkdev Assistant.".to_string());
    }

    #[cfg(target_os = "macos")]
    {
        let escaped = resolved.launch_target.replace('"', "\\\"");
        let script = format!("tell application \"{escaped}\" to quit");
        let status = Command::new("/usr/bin/osascript")
            .args(["-e", &script])
            .status()
            .map_err(|err| format!("Gagal menutup aplikasi: {err}"))?;
        if status.success() {
            Ok(resolved)
        } else {
            Err(format!("Gagal menutup aplikasi '{}'.", resolved.display_name))
        }
    }

    #[cfg(target_os = "windows")]
    {
        // ponytail: pakai taskkill /IM native Windows tanpa FFI EnumWindows
        let target = resolved.launch_target.trim_end_matches(':');
        let image = match target.to_ascii_lowercase().as_str() {
            "explorer" | "explorer.exe" => {
                return Err(
                    "Menutup File Explorer tidak didukung agar shell Windows tidak berhenti."
                        .to_string(),
                );
            }
            "ms-settings" => "SystemSettings.exe".to_string(),
            "wt" => "WindowsTerminal.exe".to_string(),
            "calc" => "CalculatorApp.exe".to_string(),
            "whatsapp" => "WhatsApp.exe".to_string(),
            lower if lower.ends_with(".exe") => target.to_string(),
            _ => format!("{target}.exe"),
        };
        let mut cmd = Command::new("taskkill");
        cmd.args(["/IM", &image]);
        let status = crate::platform::hide_console_window(&mut cmd)
            .status()
            .map_err(|err| format!("Gagal menutup aplikasi: {err}"))?;
        if status.success() {
            Ok(resolved)
        } else {
            Err(format!("Gagal menutup aplikasi '{}'.", resolved.display_name))
        }
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        // ponytail: map wrapper Linux ke comm aktual, maks 15 char, & escape '.' agar tidak jadi wildcard regex pkill
        let comm = match resolved.launch_target.as_str() {
            "google-chrome" => "chrome",
            "brave-browser" => "brave",
            "microsoft-edge" => "msedge",
            other => other,
        };
        let pattern = comm
            .chars()
            .take(15)
            .collect::<String>()
            .replace('.', "\\.");
        let status = Command::new("pkill")
            .args(["-TERM", "-i", "-x", "--", &pattern])
            .status()
            .map_err(|err| format!("Gagal menutup aplikasi: {err}"))?;
        if status.success() {
            Ok(resolved)
        } else {
            Err(format!("Gagal menutup aplikasi '{}'.", resolved.display_name))
        }
    }
}

#[cfg(target_os = "macos")]
mod macos_media {
    use std::ffi::{c_char, c_void};

    const NX_SYSDEFINED: u32 = 14;
    const NX_SUBTYPE_AUX_CONTROL_BUTTONS: i16 = 8;
    const K_IO_HID_PARAM_CONNECT_TYPE: u32 = 1;
    const K_NX_EVENT_DATA_VERSION: u32 = 2;

    pub const NX_KEYTYPE_PLAY: i32 = 16;
    pub const NX_KEYTYPE_NEXT: i32 = 17;
    pub const NX_KEYTYPE_PREVIOUS: i32 = 18;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct IOGPoint {
        x: i16,
        y: i16,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct NXCompoundEvent {
        reserved: i16,
        sub_type: i16,
        data: [i32; 11],
    }

    #[link(name = "IOKit", kind = "framework")]
    extern "C" {
        fn IOServiceMatching(name: *const c_char) -> *mut c_void;
        fn IOServiceGetMatchingService(main_port: u32, matching: *mut c_void) -> u32;
        fn IOServiceOpen(
            service: u32,
            owning_task: u32,
            conn_type: u32,
            connect: *mut u32,
        ) -> i32;
        fn IOServiceClose(connect: u32) -> i32;
        fn IOObjectRelease(object: u32) -> i32;
        fn IOHIDPostEvent(
            connect: u32,
            event_type: u32,
            location: IOGPoint,
            event_data: *const NXCompoundEvent,
            event_data_version: u32,
            event_flags: u32,
            options: u32,
        ) -> i32;
    }

    extern "C" {
        static mach_task_self_: u32;
    }

    pub fn post_aux_key(key_code: i32) -> Result<(), String> {
        unsafe {
            let matching = IOServiceMatching(b"IOHIDSystem\0".as_ptr() as *const c_char);
            if matching.is_null() {
                return Err("Gagal membuat matching dict IOHIDSystem.".to_string());
            }

            let service = IOServiceGetMatchingService(0, matching);
            if service == 0 {
                return Err("Service IOHIDSystem tidak ditemukan.".to_string());
            }

            let mut connect: u32 = 0;
            let open_res = IOServiceOpen(
                service,
                mach_task_self_,
                K_IO_HID_PARAM_CONNECT_TYPE,
                &mut connect,
            );
            IOObjectRelease(service);

            if open_res != 0 || connect == 0 {
                return Err(format!(
                    "Gagal membuka koneksi HID (kode {open_res}). Pastikan izin Accessibility aktif."
                ));
            }

            let loc = IOGPoint { x: 0, y: 0 };
            let mut down = NXCompoundEvent {
                reserved: 0,
                sub_type: NX_SUBTYPE_AUX_CONTROL_BUTTONS,
                data: [0; 11],
            };
            down.data[0] = (key_code << 16) | (0x0A << 8);

            let mut up = down;
            up.data[0] = (key_code << 16) | (0x0B << 8);

            let r1 = IOHIDPostEvent(
                connect,
                NX_SYSDEFINED,
                loc,
                &down,
                K_NX_EVENT_DATA_VERSION,
                0,
                0,
            );
            let r2 = IOHIDPostEvent(
                connect,
                NX_SYSDEFINED,
                loc,
                &up,
                K_NX_EVENT_DATA_VERSION,
                0,
                0,
            );
            IOServiceClose(connect);

            if r1 == 0 && r2 == 0 {
                Ok(())
            } else {
                Err("Gagal mengirim tombol media ke sistem.".to_string())
            }
        }
    }
}

/// Executes a global media or system volume command (works with YouTube, Spotify, Apple Music, etc.).
pub fn execute_media_command(cmd: MediaCommand) -> Result<&'static str, String> {
    #[cfg(target_os = "macos")]
    {
        match cmd {
            MediaCommand::PlayPause => {
                macos_media::post_aux_key(macos_media::NX_KEYTYPE_PLAY)?;
                Ok("Meow! Play/Pause media dikirim.")
            }
            MediaCommand::Next => {
                macos_media::post_aux_key(macos_media::NX_KEYTYPE_NEXT)?;
                Ok("Meow! Lanjut ke media berikutnya.")
            }
            MediaCommand::Previous => {
                macos_media::post_aux_key(macos_media::NX_KEYTYPE_PREVIOUS)?;
                Ok("Meow! Kembali ke media sebelumnya.")
            }
            MediaCommand::Mute => run_osascript("set volume output muted true")
                .map(|_| "Meow! Suara sistem dimute."),
            MediaCommand::Unmute => run_osascript("set volume output muted false")
                .map(|_| "Meow! Suara sistem di-unmute."),
            MediaCommand::VolumeUp => run_osascript(
                "set volume output volume ((output volume of (get volume settings)) + 10)",
            )
            .map(|_| "Meow! Volume dinaikkan."),
            MediaCommand::VolumeDown => run_osascript(
                "set volume output volume ((output volume of (get volume settings)) - 10)",
            )
            .map(|_| "Meow! Volume diturunkan."),
            MediaCommand::AppSpecific { app, action } => {
                let verb = match action {
                    AppMediaAction::Play => "play",
                    AppMediaAction::Pause => "pause",
                    AppMediaAction::Next => "next track",
                    AppMediaAction::Previous => "previous track",
                };
                let script = format!("tell application \"{app}\" to {verb}");
                run_osascript(&script)?;
                Ok(match action {
                    AppMediaAction::Play => "Meow! Melanjutkan pemutaran.",
                    AppMediaAction::Pause => "Meow! Pemutaran dijeda.",
                    AppMediaAction::Next => "Meow! Lanjut ke lagu berikutnya.",
                    AppMediaAction::Previous => "Meow! Kembali ke lagu sebelumnya.",
                })
            }
        }
    }

    #[cfg(target_os = "windows")]
    {
        // ponytail: FFI langsung ke user32.dll keybd_event tanpa crate winapi & tanpa spawn powershell
        #[link(name = "user32")]
        extern "system" {
            fn keybd_event(b_vk: u8, b_scan: u8, dw_flags: u32, dw_extra_info: usize);
        }
        const KEYEVENTF_KEYUP: u32 = 0x0002;
        const VK_VOLUME_MUTE: u8 = 0xAD;
        const VK_VOLUME_DOWN: u8 = 0xAE;
        const VK_VOLUME_UP: u8 = 0xAF;
        const VK_MEDIA_NEXT_TRACK: u8 = 0xB0;
        const VK_MEDIA_PREV_TRACK: u8 = 0xB1;
        const VK_MEDIA_PLAY_PAUSE: u8 = 0xB3;

        let (vk, msg) = match cmd {
            MediaCommand::PlayPause => (VK_MEDIA_PLAY_PAUSE, "Meow! Play/Pause media dikirim."),
            MediaCommand::Next => (VK_MEDIA_NEXT_TRACK, "Meow! Lanjut ke media berikutnya."),
            MediaCommand::Previous => (VK_MEDIA_PREV_TRACK, "Meow! Kembali ke media sebelumnya."),
            MediaCommand::Mute | MediaCommand::Unmute => {
                (VK_VOLUME_MUTE, "Meow! Toggle mute suara sistem dikirim.")
            }
            MediaCommand::VolumeUp => (VK_VOLUME_UP, "Meow! Volume dinaikkan."),
            MediaCommand::VolumeDown => (VK_VOLUME_DOWN, "Meow! Volume diturunkan."),
            MediaCommand::AppSpecific { action, .. } => match action {
                AppMediaAction::Play | AppMediaAction::Pause => {
                    (VK_MEDIA_PLAY_PAUSE, "Meow! Toggle Play/Pause media dikirim.")
                }
                AppMediaAction::Next => (VK_MEDIA_NEXT_TRACK, "Meow! Lanjut ke lagu berikutnya."),
                AppMediaAction::Previous => {
                    (VK_MEDIA_PREV_TRACK, "Meow! Kembali ke lagu sebelumnya.")
                }
            },
        };
        unsafe {
            keybd_event(vk, 0, 0, 0);
            keybd_event(vk, 0, KEYEVENTF_KEYUP, 0);
        }
        Ok(msg)
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        // ponytail: pakai playerctl (MPRIS) & wpctl/pactl/amixer native Linux tanpa crate DBus
        let run_any = |candidates: &[(&str, &[&str])]| -> Result<(), String> {
            for (bin, args) in candidates {
                if Command::new(bin)
                    .args(*args)
                    .status()
                    .map(|s| s.success())
                    .unwrap_or(false)
                {
                    return Ok(());
                }
            }
            Err("Tool kontrol media/audio Linux (playerctl / wpctl / pactl / amixer) tidak tersedia.".to_string())
        };

        match cmd {
            MediaCommand::PlayPause => {
                run_any(&[("playerctl", &["play-pause"])])?;
                Ok("Meow! Play/Pause media dikirim.")
            }
            MediaCommand::Next => {
                run_any(&[("playerctl", &["next"])])?;
                Ok("Meow! Lanjut ke media berikutnya.")
            }
            MediaCommand::Previous => {
                run_any(&[("playerctl", &["previous"])])?;
                Ok("Meow! Kembali ke media sebelumnya.")
            }
            MediaCommand::Mute => {
                run_any(&[
                    ("wpctl", &["set-mute", "@DEFAULT_AUDIO_SINK@", "1"]),
                    ("pactl", &["set-sink-mute", "@DEFAULT_SINK@", "1"]),
                    ("amixer", &["sset", "Master", "mute"]),
                ])?;
                Ok("Meow! Suara sistem dimute.")
            }
            MediaCommand::Unmute => {
                run_any(&[
                    ("wpctl", &["set-mute", "@DEFAULT_AUDIO_SINK@", "0"]),
                    ("pactl", &["set-sink-mute", "@DEFAULT_SINK@", "0"]),
                    ("amixer", &["sset", "Master", "unmute"]),
                ])?;
                Ok("Meow! Suara sistem di-unmute.")
            }
            MediaCommand::VolumeUp => {
                run_any(&[
                    ("wpctl", &["set-volume", "@DEFAULT_AUDIO_SINK@", "10%+"]),
                    ("pactl", &["set-sink-volume", "@DEFAULT_SINK@", "+10%"]),
                    ("amixer", &["sset", "Master", "10%+"]),
                ])?;
                Ok("Meow! Volume dinaikkan.")
            }
            MediaCommand::VolumeDown => {
                run_any(&[
                    ("wpctl", &["set-volume", "@DEFAULT_AUDIO_SINK@", "10%-"]),
                    ("pactl", &["set-sink-volume", "@DEFAULT_SINK@", "-10%"]),
                    ("amixer", &["sset", "Master", "10%-"]),
                ])?;
                Ok("Meow! Volume diturunkan.")
            }
            MediaCommand::AppSpecific { app, action } => {
                let verb = match action {
                    AppMediaAction::Play => "play",
                    AppMediaAction::Pause => "pause",
                    AppMediaAction::Next => "next",
                    AppMediaAction::Previous => "previous",
                };
                let player = app.to_ascii_lowercase();
                let ok = Command::new("playerctl")
                    .args(["-p", &player, verb])
                    .status()
                    .map(|s| s.success())
                    .unwrap_or(false)
                    || Command::new("playerctl")
                        .arg(verb)
                        .status()
                        .map(|s| s.success())
                        .unwrap_or(false);
                if !ok {
                    return Err("Gagal mengontrol pemutar media via playerctl.".to_string());
                }
                Ok(match action {
                    AppMediaAction::Play => "Meow! Melanjutkan pemutaran.",
                    AppMediaAction::Pause => "Meow! Pemutaran dijeda.",
                    AppMediaAction::Next => "Meow! Lanjut ke lagu berikutnya.",
                    AppMediaAction::Previous => "Meow! Kembali ke lagu sebelumnya.",
                })
            }
        }
    }
}

/// Executes a targeted Level 3 tab command on the currently active or running browser.
pub fn execute_browser_command(
    cmd: BrowserCommand,
    active_app: Option<&crate::active_window::ActiveApp>,
) -> Result<String, String> {
    #[cfg(target_os = "macos")]
    {
        match cmd {
            BrowserCommand::PlayPause => {
                let js = "var v=document.querySelector('video,audio'); if(v){v.paused?v.play():v.pause();}";
                if crate::browser::browser_run_js_on_youtube_tab(js, active_app).is_ok() {
                    return Ok("Meow! Play/Pause YouTube dijalankan.".to_string());
                }
                crate::browser::browser_run_js(js, None, active_app)?;
                return Ok("Meow! Play/Pause media di browser dijalankan.".to_string());
            }
            BrowserCommand::NextTrack => {
                let js = "var b=document.querySelector('.ytp-next-button,[aria-label*=\"Next\"],[aria-label*=\"Berikutnya\"]'); if(b){b.click();}";
                if crate::browser::browser_run_js_on_youtube_tab(js, active_app).is_ok() {
                    return Ok("Meow! Lagu YouTube diganti ke berikutnya.".to_string());
                }
                crate::browser::browser_run_js(js, None, active_app)?;
                return Ok("Meow! Lanjut ke video/lagu berikutnya di browser.".to_string());
            }
            BrowserCommand::PreviousTrack => {
                let js = "var b=document.querySelector('.ytp-prev-button,[aria-label*=\"Previous\"],[aria-label*=\"Sebelumnya\"]'); if(b){b.click();} else {history.back();}";
                if crate::browser::browser_run_js_on_youtube_tab(js, active_app).is_ok() {
                    return Ok("Meow! Kembali ke lagu YouTube sebelumnya.".to_string());
                }
                crate::browser::browser_run_js(js, None, active_app)?;
                return Ok("Meow! Kembali ke video/lagu sebelumnya di browser.".to_string());
            }
            BrowserCommand::SearchYouTube(query) => {
                let encoded = percent_encode_query(&query);
                let msg =
                    crate::browser::browser_play_youtube_search(&query, &encoded, active_app)?;
                return Ok(format!("Meow! {msg}"));
            }
            BrowserCommand::CloseTab | BrowserCommand::ReloadTab => {}
        }

        let browser = crate::browser::resolve_browser(None, active_app)?;
        let browser_name = browser.app_name;
        let is_safari = browser.is_safari;

        let script = match (&cmd, is_safari) {
            (BrowserCommand::CloseTab, false) => {
                format!("tell application \"{browser_name}\" to close active tab of front window")
            }
            (BrowserCommand::CloseTab, true) => {
                format!("tell application \"{browser_name}\" to close current tab of front window")
            }
            (BrowserCommand::ReloadTab, false) => {
                format!("tell application \"{browser_name}\" to reload active tab of front window")
            }
            (BrowserCommand::ReloadTab, true) => {
                format!(
                    "tell application \"{browser_name}\" to do JavaScript \"location.reload()\" in current tab of front window"
                )
            }
            _ => unreachable!(),
        };

        run_osascript(&script)?;
        Ok(match cmd {
            BrowserCommand::CloseTab => "Meow! Tab aktif ditutup.".to_string(),
            BrowserCommand::ReloadTab => "Meow! Halaman dimuat ulang.".to_string(),
            _ => "Meow! Selesai.".to_string(),
        })
    }

    #[cfg(not(target_os = "macos"))]
    {
        // ponytail: pada Windows/Linux, delegasikan kontrol media ke tombol media OS & shortcut tab native
        match cmd {
            BrowserCommand::PlayPause => {
                execute_media_command(MediaCommand::PlayPause).map(|s| s.to_string())
            }
            BrowserCommand::NextTrack => {
                execute_media_command(MediaCommand::Next).map(|s| s.to_string())
            }
            BrowserCommand::PreviousTrack => {
                execute_media_command(MediaCommand::Previous).map(|s| s.to_string())
            }
            BrowserCommand::SearchYouTube(query) => {
                let encoded = percent_encode_query(&query);
                let msg =
                    crate::browser::browser_play_youtube_search(&query, &encoded, active_app)?;
                Ok(format!("Meow! {msg}"))
            }
            BrowserCommand::CloseTab | BrowserCommand::ReloadTab => {
                #[cfg(target_os = "windows")]
                let ok = {
                    let key = if matches!(cmd, BrowserCommand::CloseTab) {
                        "^w"
                    } else {
                        "^r"
                    };
                    let ps = format!("(New-Object -ComObject WScript.Shell).SendKeys('{key}')");
                    let mut ps_cmd = Command::new("powershell");
                    ps_cmd.args(["-NoProfile", "-Command", &ps]);
                    crate::platform::hide_console_window(&mut ps_cmd)
                        .status()
                        .map(|s| s.success())
                        .unwrap_or(false)
                };

                #[cfg(not(target_os = "windows"))]
                let ok = {
                    let key = if matches!(cmd, BrowserCommand::CloseTab) {
                        "ctrl+w"
                    } else {
                        "ctrl+r"
                    };
                    Command::new("xdotool")
                        .args(["key", key])
                        .status()
                        .map(|s| s.success())
                        .unwrap_or(false)
                };

                if ok {
                    Ok(match cmd {
                        BrowserCommand::CloseTab => "Meow! Tab aktif ditutup.".to_string(),
                        BrowserCommand::ReloadTab => "Meow! Halaman dimuat ulang.".to_string(),
                        _ => "Meow! Selesai.".to_string(),
                    })
                } else {
                    Err("Gagal mengirim shortcut tab browser ke sistem.".to_string())
                }
            }
        }
    }
}

#[cfg(target_os = "macos")]
fn run_osascript(script: &str) -> Result<(), String> {
    let status = Command::new("/usr/bin/osascript")
        .args(["-e", script])
        .status()
        .map_err(|err| format!("Gagal menjalankan kontrol sistem: {err}"))?;
    if status.success() {
        Ok(())
    } else {
        Err("Perintah kontrol sistem gagal dijalankan.".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_media_and_close_app_commands() {
        assert_eq!(
            parse_local_action("pause youtube"),
            Some(LocalAction::Browser(BrowserCommand::PlayPause))
        );
        assert_eq!(
            parse_local_action("ganti lagu di youtube"),
            Some(LocalAction::Browser(BrowserCommand::NextTrack))
        );
        assert_eq!(
            parse_local_action("ganti lagu ke lofi beats di youtube"),
            Some(LocalAction::Browser(BrowserCommand::SearchYouTube(
                "lofi beats".to_string()
            )))
        );
        assert_eq!(
            parse_local_action("Tolong jeda video dong!"),
            Some(LocalAction::Media(MediaCommand::PlayPause))
        );
        assert_eq!(
            parse_local_action("play"),
            Some(LocalAction::Media(MediaCommand::PlayPause))
        );
        assert_eq!(
            parse_local_action("lagu selanjutnya"),
            Some(LocalAction::Media(MediaCommand::Next))
        );
        assert_eq!(
            parse_local_action("sebelumnya"),
            Some(LocalAction::Media(MediaCommand::Previous))
        );
        assert_eq!(
            parse_local_action("mute"),
            Some(LocalAction::Media(MediaCommand::Mute))
        );
        assert_eq!(
            parse_local_action("kecilkan volume"),
            Some(LocalAction::Media(MediaCommand::VolumeDown))
        );
        assert_eq!(
            parse_local_action("tutup chrome"),
            Some(LocalAction::CloseApp("chrome".to_string()))
        );
        assert_eq!(
            parse_local_action("pause spotify"),
            Some(LocalAction::Media(MediaCommand::AppSpecific {
                app: "Spotify",
                action: AppMediaAction::Pause,
            }))
        );
        assert_eq!(
            parse_local_action("tutup tab ini"),
            Some(LocalAction::Browser(BrowserCommand::CloseTab))
        );
        assert_eq!(
            parse_local_action("reload halaman"),
            Some(LocalAction::Browser(BrowserCommand::ReloadTab))
        );
        // Normal questions must still fall through to Gemini chat.
        assert_eq!(
            parse_local_action("kenapa youtube tidak bisa dipause?"),
            None
        );
    }

    #[test]
    fn parses_open_app_commands() {
        assert_eq!(
            parse_local_action("buka chrome"),
            Some(LocalAction::OpenApp("chrome".to_string()))
        );
        assert_eq!(
            parse_local_action("Tolong buka aplikasi VS Code!"),
            Some(LocalAction::OpenApp("vscode".to_string()))
        );
        assert_eq!(parse_local_action("halo darkdev"), None);
    }

    #[test]
    fn corrects_common_typos_and_abbreviations() {
        assert_eq!(
            parse_local_action("buka yotube"),
            Some(LocalAction::OpenUrl {
                display: "YouTube".to_string(),
                url: "https://www.youtube.com".to_string(),
            })
        );
        assert_eq!(
            parse_local_action("buka gh"),
            Some(LocalAction::OpenUrl {
                display: "GitHub".to_string(),
                url: "https://github.com".to_string(),
            })
        );
        assert_eq!(
            parse_local_action("buka githb"),
            Some(LocalAction::OpenUrl {
                display: "GitHub".to_string(),
                url: "https://github.com".to_string(),
            })
        );
        assert_eq!(
            parse_local_action("buka crome"),
            Some(LocalAction::OpenApp("chrome".to_string()))
        );
        assert_eq!(
            parse_local_action("buka spotfy"),
            Some(LocalAction::OpenApp("spotify".to_string()))
        );
        assert_eq!(
            parse_local_action("buka kalku"),
            Some(LocalAction::OpenApp("kalku".to_string()))
        );
    }

    #[test]
    fn suggests_near_misses_without_opening() {
        assert_eq!(
            parse_local_action("buka youtb"),
            Some(LocalAction::Suggest {
                input: "youtb".to_string(),
                suggestions: vec!["YouTube".to_string()],
            })
        );
        assert_eq!(
            parse_local_action("buka crom"),
            Some(LocalAction::Suggest {
                input: "crom".to_string(),
                suggestions: vec!["chrome".to_string()],
            })
        );
        assert_eq!(
            parse_local_action("buka steam"),
            Some(LocalAction::OpenApp("steam".to_string()))
        );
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
        assert!(resolve_app_target("-9").is_err());
        assert!(resolve_app_target("-f firefox").is_err());
        assert!(resolve_app_target(".").is_err());
        assert!(resolve_app_target("..").is_err());
        assert!(resolve_app_target("foo.").is_err());
        assert!(resolve_app_target(".hidden").is_err());
        assert!(resolve_app_target("a..b").is_err());
    }

    #[test]
    fn resolves_common_aliases() {
        let resolved = resolve_app_target("vscode").expect("vscode alias should resolve");
        assert_eq!(resolved.display_name, "Visual Studio Code");
    }
}
