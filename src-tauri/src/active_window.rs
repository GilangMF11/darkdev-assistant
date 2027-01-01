use crate::state::{SharedAppState, EVENT_ACTIVE_APP_CHANGED};
use serde::{Deserialize, Serialize};
use std::time::Duration;
use tauri::{AppHandle, Emitter};

/// Polling interval for lightweight frontmost-application checks.
pub const ACTIVE_APP_POLL_INTERVAL_MS: u64 = 1500;

/// Maximum characters kept from a window title before truncating for privacy & token budget.
pub const MAX_WINDOW_TITLE_CHARS: usize = 80;

/// Maximum characters kept from a sanitized URL (host + path, query/fragment stripped).
pub const MAX_URL_CONTEXT_CHARS: usize = 70;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AppCategory {
    Coding,
    Browser,
    Meeting,
    Communication,
    Design,
    Media,
    Other,
}

impl AppCategory {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Coding => "coding",
            Self::Browser => "browser",
            Self::Meeting => "meeting",
            Self::Communication => "communication",
            Self::Design => "design",
            Self::Media => "media",
            Self::Other => "other",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveApp {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bundle_id: Option<String>,
    pub pid: i32,
    pub category: AppCategory,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window_title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub media_track: Option<String>,
}

/// Returns true when the detected app is Darkdev Assistant itself so clicking
/// the pet or opening Quick Prompt does not overwrite the user's actual app.
pub fn is_self_app(name: &str, bundle_id: Option<&str>, pid: i32) -> bool {
    if pid > 0 && pid == std::process::id() as i32 {
        return true;
    }

    let name_lc = name.trim().to_ascii_lowercase();
    if name_lc == "darkdev-assistant" || name_lc == "darkdev assistant" {
        return true;
    }

    bundle_id
        .map(|id| id.to_ascii_lowercase().contains("darkdev"))
        .unwrap_or(false)
}

/// Returns true for sensitive apps (e.g., password managers) that should never
/// be tracked or forwarded as AI context.
pub fn is_sensitive_app(name: &str, bundle_id: Option<&str>) -> bool {
    let name_lc = name.trim().to_ascii_lowercase();
    let bundle_lc = bundle_id
        .map(|id| id.trim().to_ascii_lowercase())
        .unwrap_or_default();

    const SENSITIVE_NAMES: &[&str] = &[
        "1password",
        "bitwarden",
        "keychain access",
        "keepassxc",
        "dashlane",
        "lastpass",
        "passwords",
        "enpass",
    ];
    if SENSITIVE_NAMES
        .iter()
        .any(|needle| name_lc.contains(needle))
    {
        return true;
    }

    const SENSITIVE_BUNDLES: &[&str] = &[
        "com.1password",
        "com.agilebits.onepassword",
        "com.bitwarden",
        "com.apple.keychainaccess",
        "com.apple.passwords",
        "org.keepassxc",
        "com.dashlane",
        "com.lastpass",
    ];
    SENSITIVE_BUNDLES
        .iter()
        .any(|prefix| bundle_lc.starts_with(prefix))
}

/// Filters out privacy-sensitive window titles and truncates long titles.
pub fn sanitize_window_title(raw: &str) -> Option<String> {
    let trimmed = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if trimmed.is_empty() {
        return None;
    }

    let lc = trimmed.to_ascii_lowercase();
    const SENSITIVE_TITLE_KEYWORDS: &[&str] = &[
        "incognito",
        "inprivate",
        "private browsing",
        "sign in",
        "log in",
        "login",
        "password",
        "passkey",
        "verification code",
        "authenticator",
        "internet banking",
        "mobile banking",
        "credit card",
        "checkout",
        "api key",
        ".env",
    ];
    if SENSITIVE_TITLE_KEYWORDS
        .iter()
        .any(|needle| lc.contains(needle))
    {
        return None;
    }

    // Check standalone short tokens like "otp" or "2fa" on word boundaries.
    if lc
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|word| matches!(word, "otp" | "2fa" | "secret"))
    {
        return None;
    }

    let mut chars = trimmed.chars();
    let truncated: String = chars.by_ref().take(MAX_WINDOW_TITLE_CHARS).collect();
    if chars.next().is_some() {
        Some(format!("{}…", truncated.trim_end()))
    } else {
        Some(truncated)
    }
}

/// Classifies an application into a coarse category using its name, bundle ID,
/// and (when Level 2 is enabled) optional window title.
pub fn classify_app(name: &str, bundle_id: Option<&str>, window_title: Option<&str>) -> AppCategory {
    let name_lc = name.trim().to_ascii_lowercase();
    let bundle_lc = bundle_id
        .map(|id| id.trim().to_ascii_lowercase())
        .unwrap_or_default();

    let matches_any = |patterns: &[&str]| {
        patterns
            .iter()
            .any(|p| name_lc.contains(p) || bundle_lc.contains(p))
    };

    if matches_any(&[
        "zoom.us",
        "zoom workplace",
        "us.zoom.xos",
        "facetime",
        "com.apple.facetime",
        "microsoft teams",
        "com.microsoft.teams",
        "webex",
        "google meet",
    ]) {
        return AppCategory::Meeting;
    }

    if name_lc == "code"
        || name_lc == "wt"
        || matches_any(&[
            "visual studio code",
            "com.microsoft.vscode",
            "cursor",
            "com.todesktop.230313mzl4w4u92",
            "xcode",
            "com.apple.dt.xcode",
            "jetbrains",
            "intellij",
            "webstorm",
            "pycharm",
            "goland",
            "rustrover",
            "android studio",
            "terminal",
            "com.apple.terminal",
            "windowsterminal",
            "powershell",
            "pwsh",
            "konsole",
            "gnome-terminal",
            "iterm",
            "com.googlecode.iterm2",
            "warp",
            "dev.warp.warp",
            "ghostty",
            "com.mitchellh.ghostty",
            "alacritty",
            "kitty",
            "wezterm",
            "zed",
            "dev.zed.zed",
            "antigravity",
            "windsurf",
            "sublime text",
            "neovide",
            "docker",
            "postman",
            "insomnia",
            "tableplus",
            "dbeaver",
        ])
    {
        return AppCategory::Coding;
    }

    if name_lc == "chrome"
        || name_lc == "msedge"
        || name_lc == "chromium"
        || matches_any(&[
            "google chrome",
            "com.google.chrome",
            "safari",
            "com.apple.safari",
            "firefox",
            "org.mozilla.firefox",
            "arc",
            "company.thebrowser.browser",
            "brave",
            "com.brave.browser",
            "microsoft edge",
            "com.microsoft.edgemac",
            "opera",
            "vivaldi",
            "zen browser",
            "dia",
        ])
    {
        // When Level 2 window title is available, detect browser-based meetings
        // (e.g. Google Meet, Zoom Web, Teams Web).
        if let Some(title) = window_title {
            let title_lc = title.to_ascii_lowercase();
            if title_lc.contains("google meet")
                || title_lc.starts_with("meet - ")
                || title_lc.contains("zoom meeting")
                || title_lc.contains("microsoft teams")
            {
                return AppCategory::Meeting;
            }
        }
        return AppCategory::Browser;
    }

    if matches_any(&[
        "slack",
        "com.tinyspeck.slackmacgap",
        "discord",
        "com.hnc.discord",
        "whatsapp",
        "telegram",
        "messages",
        "com.apple.mobilesms",
        "mail",
        "com.apple.mail",
        "spark",
        "thunderbird",
        "signal",
    ]) {
        return AppCategory::Communication;
    }

    if matches_any(&[
        "figma",
        "com.figma.desktop",
        "sketch",
        "blender",
        "photoshop",
        "illustrator",
        "affinity",
        "canva",
        "framer",
    ]) {
        return AppCategory::Design;
    }

    if matches_any(&[
        "spotify",
        "com.spotify.client",
        "apple music",
        "com.apple.music",
        "vlc",
        "rhythmbox",
        "iina",
        "quicktime",
        "youtube music",
    ]) {
        return AppCategory::Media;
    }

    AppCategory::Other
}

#[cfg(target_os = "macos")]
mod macos_ax {
    use std::ffi::{c_char, c_void, CStr};

    type CFTypeRef = *const c_void;
    type CFStringRef = *const c_void;
    type CFAllocatorRef = *const c_void;
    type AXUIElementRef = *const c_void;

    const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
    const K_AX_ERROR_SUCCESS: i32 = 0;

    #[link(name = "ApplicationServices", kind = "framework")]
    extern "C" {
        fn AXIsProcessTrusted() -> bool;
        fn AXUIElementCreateApplication(pid: i32) -> AXUIElementRef;
        fn AXUIElementCopyAttributeValue(
            element: AXUIElementRef,
            attribute: CFStringRef,
            value: *mut CFTypeRef,
        ) -> i32;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFRelease(cf: CFTypeRef);
        fn CFGetTypeID(cf: CFTypeRef) -> usize;
        fn CFStringGetTypeID() -> usize;
        fn CFStringCreateWithBytes(
            alloc: CFAllocatorRef,
            bytes: *const u8,
            num_bytes: isize,
            encoding: u32,
            is_external_representation: bool,
        ) -> CFStringRef;
        fn CFStringGetLength(the_string: CFStringRef) -> isize;
        fn CFStringGetMaximumSizeForEncoding(length: isize, encoding: u32) -> isize;
        fn CFStringGetCString(
            the_string: CFStringRef,
            buffer: *mut c_char,
            buffer_size: isize,
            encoding: u32,
        ) -> bool;
    }

    struct OwnedCf(CFTypeRef);

    impl Drop for OwnedCf {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { CFRelease(self.0) };
            }
        }
    }

    fn cf_string(text: &str) -> Option<OwnedCf> {
        let ptr = unsafe {
            CFStringCreateWithBytes(
                std::ptr::null(),
                text.as_ptr(),
                text.len() as isize,
                K_CF_STRING_ENCODING_UTF8,
                false,
            )
        };
        if ptr.is_null() {
            None
        } else {
            Some(OwnedCf(ptr))
        }
    }

    fn cf_string_to_rust(value: CFTypeRef) -> Option<String> {
        if value.is_null() {
            return None;
        }
        unsafe {
            if CFGetTypeID(value) != CFStringGetTypeID() {
                return None;
            }
            let len = CFStringGetLength(value);
            if len <= 0 {
                return None;
            }
            let max_size = CFStringGetMaximumSizeForEncoding(len, K_CF_STRING_ENCODING_UTF8) + 1;
            if max_size <= 1 {
                return None;
            }
            let mut buf = vec![0u8; max_size as usize];
            if CFStringGetCString(
                value,
                buf.as_mut_ptr() as *mut c_char,
                max_size,
                K_CF_STRING_ENCODING_UTF8,
            ) {
                CStr::from_ptr(buf.as_ptr() as *const c_char)
                    .to_str()
                    .ok()
                    .map(|s| s.to_string())
            } else {
                None
            }
        }
    }

    pub fn is_trusted() -> bool {
        unsafe { AXIsProcessTrusted() }
    }

    pub fn focused_window_title(pid: i32) -> Option<String> {
        if pid <= 0 || !is_trusted() {
            return None;
        }

        let app_elem = unsafe { AXUIElementCreateApplication(pid) };
        if app_elem.is_null() {
            return None;
        }
        let _app_guard = OwnedCf(app_elem);

        let focused_attr = cf_string("AXFocusedWindow")?;
        let mut window_val: CFTypeRef = std::ptr::null();
        let status = unsafe {
            AXUIElementCopyAttributeValue(app_elem, focused_attr.0, &mut window_val)
        };
        if status != K_AX_ERROR_SUCCESS || window_val.is_null() {
            return None;
        }
        let _window_guard = OwnedCf(window_val);

        let title_attr = cf_string("AXTitle")?;
        let mut title_val: CFTypeRef = std::ptr::null();
        let title_status = unsafe {
            AXUIElementCopyAttributeValue(window_val, title_attr.0, &mut title_val)
        };
        if title_status != K_AX_ERROR_SUCCESS || title_val.is_null() {
            return None;
        }
        let _title_guard = OwnedCf(title_val);

        cf_string_to_rust(title_val)
    }
}

/// Returns true when OS Accessibility permission is granted for Level 2 window title reading.
#[cfg(target_os = "macos")]
pub fn is_accessibility_trusted() -> bool {
    macos_ax::is_trusted()
}

#[cfg(not(target_os = "macos"))]
pub fn is_accessibility_trusted() -> bool {
    // Windows & Linux tidak membutuhkan izin Accessibility khusus seperti macOS.
    true
}

/// Opens the macOS System Settings Accessibility privacy pane so the user can grant Level 2 permission.
#[cfg(target_os = "macos")]
pub fn open_accessibility_settings() -> Result<(), String> {
    std::process::Command::new("open")
        .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility")
        .spawn()
        .map(|_| ())
        .map_err(|err| format!("Failed to open System Settings Accessibility: {err}"))
}

#[cfg(not(target_os = "macos"))]
pub fn open_accessibility_settings() -> Result<(), String> {
    Err("Accessibility permission settings are only available on macOS.".to_string())
}

/// Reads the current OS frontmost application.
/// When `include_window_title` is true and Accessibility permission is granted,
/// also reads & sanitizes the focused window title (Level 2), falling back gracefully to Level 1.
#[cfg(target_os = "macos")]
pub fn get_frontmost_app(include_window_title: bool) -> Option<ActiveApp> {
    use objc2_app_kit::NSWorkspace;

    let workspace = NSWorkspace::sharedWorkspace();
    let app = workspace.frontmostApplication()?;
    let pid = app.processIdentifier();
    let name = app.localizedName()?.to_string();
    if name.trim().is_empty() {
        return None;
    }
    let bundle_id = app.bundleIdentifier().map(|id| id.to_string());

    let window_title = if include_window_title {
        macos_ax::focused_window_title(pid).and_then(|raw| sanitize_window_title(&raw))
    } else {
        None
    };

    let category = classify_app(&name, bundle_id.as_deref(), window_title.as_deref());

    Some(ActiveApp {
        name,
        bundle_id,
        pid,
        category,
        window_title,
        url: None,
        media_track: None,
    })
}

/// Sanitizes a browser URL for Level 3 AI context:
/// - Only allows `http://` or `https://`
/// - Strips query strings (`?...`) and fragments (`#...`) so tokens/IDs never leak
/// - Filters out sensitive auth/banking/password-manager hosts
/// - Truncates long paths to `MAX_URL_CONTEXT_CHARS`
pub fn sanitize_url_for_context(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let without_scheme = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))?;

    let without_fragment = without_scheme.split('#').next().unwrap_or(without_scheme);
    let without_query = without_fragment.split('?').next().unwrap_or(without_fragment);
    let cleaned = without_query.trim_end_matches('/');
    if cleaned.is_empty() {
        return None;
    }

    let lc = cleaned.to_ascii_lowercase();
    let host = lc.split('/').next().unwrap_or("");
    if host.is_empty() {
        return None;
    }

    const SENSITIVE_HOST_PATTERNS: &[&str] = &[
        "accounts.google.com",
        "login.",
        "signin.",
        "auth.",
        "sso.",
        "oauth",
        "1password",
        "bitwarden",
        "klikbca",
        "mybca",
        "ibank",
        "brimo",
        "livin",
        "paypal.com",
    ];
    if SENSITIVE_HOST_PATTERNS
        .iter()
        .any(|needle| host.contains(needle))
    {
        return None;
    }

    const SENSITIVE_PATH_PATTERNS: &[&str] = &["/login", "/signin", "/oauth", "/checkout", "/reset-password"];
    if SENSITIVE_PATH_PATTERNS
        .iter()
        .any(|needle| lc.contains(needle))
    {
        return None;
    }

    let mut chars = cleaned.chars();
    let truncated: String = chars.by_ref().take(MAX_URL_CONTEXT_CHARS).collect();
    if chars.next().is_some() {
        Some(format!("{}…", truncated.trim_end_matches('/')))
    } else {
        Some(truncated)
    }
}

/// On-demand Level 3 enrichment: reads browser active tab URL or Spotify/Music track
/// via macOS AppleScript only when explicitly requested (e.g. when the user sends a chat prompt),
/// avoiding background Automation polling overhead.
#[cfg(target_os = "macos")]
pub fn enrich_level3_context(app: &mut ActiveApp) {
    let name_lc = app.name.to_ascii_lowercase();
    let bundle_lc = app
        .bundle_id
        .as_deref()
        .unwrap_or("")
        .to_ascii_lowercase();

    let browser_script: Option<&str> = if name_lc.contains("google chrome")
        || bundle_lc.contains("com.google.chrome")
    {
        Some(r#"tell application "Google Chrome" to get URL of active tab of front window"#)
    } else if name_lc == "arc" || bundle_lc.contains("company.thebrowser.browser") {
        Some(r#"tell application "Arc" to get URL of active tab of front window"#)
    } else if name_lc.contains("brave") || bundle_lc.contains("com.brave.browser") {
        Some(r#"tell application "Brave Browser" to get URL of active tab of front window"#)
    } else if name_lc.contains("microsoft edge") || bundle_lc.contains("com.microsoft.edgemac") {
        Some(r#"tell application "Microsoft Edge" to get URL of active tab of front window"#)
    } else if name_lc == "safari" || bundle_lc.contains("com.apple.safari") {
        Some(r#"tell application "Safari" to get URL of current tab of front window"#)
    } else {
        None
    };

    if let Some(script) = browser_script {
        if let Some(raw_url) = run_osascript_output(script) {
            if let Some(clean_url) = sanitize_url_for_context(&raw_url) {
                if clean_url.to_ascii_lowercase().starts_with("meet.google.com") {
                    app.category = AppCategory::Meeting;
                }
                app.url = Some(clean_url);
            }
        }
        return;
    }

    if name_lc.contains("spotify") || bundle_lc.contains("com.spotify.client") {
        let script = r#"tell application "Spotify" to if player state is playing then (name of current track & " - " & artist of current track)"#;
        if let Some(track) = run_osascript_output(script).and_then(|t| sanitize_window_title(&t)) {
            app.media_track = Some(track);
        }
    } else if name_lc == "music"
        || name_lc.contains("apple music")
        || bundle_lc.contains("com.apple.music")
    {
        let script = r#"tell application "Music" to if player state is playing then (name of current track & " - " & artist of current track)"#;
        if let Some(track) = run_osascript_output(script).and_then(|t| sanitize_window_title(&t)) {
            app.media_track = Some(track);
        }
    }
}

#[cfg(target_os = "windows")]
pub fn enrich_level3_context(app: &mut ActiveApp) {
    // ponytail: Spotify Windows menampilkan "Artist - Track" langsung di judul window saat memutar
    if app.name.to_ascii_lowercase().contains("spotify") {
        if let Some(title) = app.window_title.as_deref() {
            if title.contains(" - ") {
                app.media_track = sanitize_window_title(title);
            }
        }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub fn enrich_level3_context(app: &mut ActiveApp) {
    let name_lc = app.name.to_ascii_lowercase();
    if !(name_lc.contains("spotify")
        || name_lc.contains("vlc")
        || name_lc.contains("rhythmbox")
        || name_lc.contains("music"))
    {
        return;
    }
    // ponytail: baca metadata lagu aktif Linux via playerctl (MPRIS) tanpa crate DBus
    let is_playing = std::process::Command::new("playerctl")
        .arg("status")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().eq_ignore_ascii_case("playing"))
        .unwrap_or(false);
    if !is_playing {
        return;
    }
    if let Ok(out) = std::process::Command::new("playerctl")
        .args(["metadata", "--format", "{{title}} - {{artist}}"])
        .output()
    {
        if out.status.success() {
            let raw = String::from_utf8_lossy(&out.stdout);
            if let Some(track) = sanitize_window_title(raw.trim()) {
                app.media_track = Some(track);
            }
        }
    }
}

#[cfg(target_os = "macos")]
fn run_osascript_output(script: &str) -> Option<String> {
    let output = std::process::Command::new("/usr/bin/osascript")
        .args(["-e", script])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8(output.stdout).ok()?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

/// Parses a `pid\tprocess_name\twindow_title` line into an `ActiveApp` (used on Windows).
pub fn parse_frontmost_tsv(raw: &str, include_window_title: bool) -> Option<ActiveApp> {
    let mut parts = raw.trim().splitn(3, '\t');
    let pid: i32 = parts.next()?.trim().parse().ok()?;
    let name = parts.next()?.trim().to_string();
    if name.is_empty() {
        return None;
    }
    let window_title = if include_window_title {
        parts
            .next()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .and_then(sanitize_window_title)
    } else {
        None
    };
    let category = classify_app(&name, None, window_title.as_deref());
    Some(ActiveApp {
        name,
        bundle_id: None,
        pid,
        category,
        window_title,
        url: None,
        media_track: None,
    })
}

#[cfg(target_os = "windows")]
pub fn get_frontmost_app(include_window_title: bool) -> Option<ActiveApp> {
    // ponytail: baca foreground window Windows via PowerShell user32 P/Invoke tanpa crate winapi
    let ps = r#"Add-Type -Name DDWin -Namespace Darkdev -MemberDefinition '[DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow(); [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint pid); [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowText(IntPtr hWnd, System.Text.StringBuilder text, int count);'
$h = [Darkdev.DDWin]::GetForegroundWindow()
if ($h -eq [IntPtr]::Zero) { exit 1 }
$p = [uint32]0
[void][Darkdev.DDWin]::GetWindowThreadProcessId($h, [ref]$p)
$sb = New-Object System.Text.StringBuilder 512
[void][Darkdev.DDWin]::GetWindowText($h, $sb, 512)
$proc = Get-Process -Id $p -ErrorAction SilentlyContinue
if (-not $proc) { exit 1 }
$title = $sb.ToString() -replace "[\r\n\t]+", " "
Write-Output "$p`t$($proc.ProcessName)`t$title""#;

    let mut cmd = std::process::Command::new("powershell");
    cmd.args(["-NoProfile", "-Command", ps]);
    let output = crate::platform::hide_console_window(&mut cmd)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8(output.stdout).ok()?;
    parse_frontmost_tsv(&text, include_window_title)
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub fn get_frontmost_app(include_window_title: bool) -> Option<ActiveApp> {
    // ponytail: baca active window Linux X11 via xdotool + /proc/<pid>/comm tanpa crate x11rb
    let wid_out = std::process::Command::new("xdotool")
        .arg("getactivewindow")
        .output()
        .ok()?;
    if !wid_out.status.success() {
        return None;
    }
    let wid = String::from_utf8(wid_out.stdout).ok()?.trim().to_string();
    if wid.is_empty() {
        return None;
    }

    let pid_out = std::process::Command::new("xdotool")
        .args(["getwindowpid", &wid])
        .output()
        .ok()?;
    let pid: i32 = if pid_out.status.success() {
        String::from_utf8_lossy(&pid_out.stdout)
            .trim()
            .parse()
            .unwrap_or(0)
    } else {
        0
    };

    let proc_name = if pid > 0 {
        std::fs::read_to_string(format!("/proc/{pid}/comm"))
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    } else {
        None
    };

    let window_title_raw = std::process::Command::new("xdotool")
        .args(["getwindowname", &wid])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty());

    let name = proc_name.or_else(|| window_title_raw.clone())?;
    let window_title = if include_window_title {
        window_title_raw.as_deref().and_then(sanitize_window_title)
    } else {
        None
    };
    let category = classify_app(&name, None, window_title.as_deref());

    Some(ActiveApp {
        name,
        bundle_id: None,
        pid,
        category,
        window_title,
        url: None,
        media_track: None,
    })
}

/// Continuous coding duration before Darkdev suggests a short eye/water break (50 minutes).
pub const CODING_BREAK_REMINDER_SECS: u64 = 50 * 60;
/// Non-coding gap that resets the continuous coding timer (3 minutes).
const CODING_BREAK_RESET_SECS: u64 = 3 * 60;
/// Minimum cooldown between meeting-start proactive reactions (10 minutes).
const MEETING_REACTION_COOLDOWN_SECS: u64 = 10 * 60;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProactiveReaction {
    MeetingStarted(String),
    CodingBreakReminder,
}

/// Tracks desktop activity transitions for proactive pet notifications.
pub struct ProactiveTracker {
    last_category: Option<AppCategory>,
    last_meeting_alert: Option<std::time::Instant>,
    coding_started_at: Option<std::time::Instant>,
    coding_paused_at: Option<std::time::Instant>,
    last_break_alert: Option<std::time::Instant>,
}

impl Default for ProactiveTracker {
    fn default() -> Self {
        Self {
            last_category: None,
            last_meeting_alert: None,
            coding_started_at: None,
            coding_paused_at: None,
            last_break_alert: None,
        }
    }
}

impl ProactiveTracker {
    pub fn observe(
        &mut self,
        now: std::time::Instant,
        app: Option<&ActiveApp>,
    ) -> Option<ProactiveReaction> {
        let category = app.map(|a| a.category);
        let prev = self.last_category;
        self.last_category = category;

        // 1. Meeting started transition
        if category == Some(AppCategory::Meeting) && prev != Some(AppCategory::Meeting) {
            let cooled_down = self
                .last_meeting_alert
                .map(|t| now.duration_since(t) >= Duration::from_secs(MEETING_REACTION_COOLDOWN_SECS))
                .unwrap_or(true);
            if cooled_down {
                self.last_meeting_alert = Some(now);
                let name = app.map(|a| a.name.clone()).unwrap_or_else(|| "Meeting".to_string());
                return Some(ProactiveReaction::MeetingStarted(name));
            }
        }

        // 2. Continuous coding break reminder
        if category == Some(AppCategory::Coding) {
            self.coding_paused_at = None;
            let start = *self.coding_started_at.get_or_insert(now);
            let elapsed = now.duration_since(start);
            let cooled_down = self
                .last_break_alert
                .map(|t| now.duration_since(t) >= Duration::from_secs(CODING_BREAK_REMINDER_SECS))
                .unwrap_or(true);

            if elapsed >= Duration::from_secs(CODING_BREAK_REMINDER_SECS) && cooled_down {
                self.last_break_alert = Some(now);
                self.coding_started_at = Some(now);
                return Some(ProactiveReaction::CodingBreakReminder);
            }
        } else if self.coding_started_at.is_some() {
            let paused = *self.coding_paused_at.get_or_insert(now);
            if now.duration_since(paused) >= Duration::from_secs(CODING_BREAK_RESET_SECS) {
                self.coding_started_at = None;
                self.coding_paused_at = None;
            }
        }

        None
    }
}

/// Spawns a lightweight background thread that tracks the active desktop application
/// and emits `darkdev://active-app-changed` whenever the user switches apps or (in Level 2) window titles,
/// plus triggers proactive contextual reactions when enabled.
pub fn spawn_active_window_monitor(app: AppHandle, shared_state: SharedAppState) {
    std::thread::spawn(move || {
        let mut tracker = ProactiveTracker::default();
        loop {
            let (include_title, proactive_enabled) = shared_state
                .lock()
                .map(|guard| {
                    let s = guard.settings();
                    (s.window_title_context, s.proactive_reactions)
                })
                .unwrap_or((false, true));

            if let Some(detected) = get_frontmost_app(include_title) {
                if !is_self_app(&detected.name, detected.bundle_id.as_deref(), detected.pid) {
                    let next = if is_sensitive_app(&detected.name, detected.bundle_id.as_deref()) {
                        None
                    } else {
                        Some(detected)
                    };

                    let changed = shared_state
                        .lock()
                        .map(|mut guard| guard.set_active_app(next.clone()))
                        .unwrap_or(false);

                    if changed {
                        let _ = app.emit(EVENT_ACTIVE_APP_CHANGED, next.clone());
                    }

                    if proactive_enabled {
                        if let Some(reaction) =
                            tracker.observe(std::time::Instant::now(), next.as_ref())
                        {
                            let (msg, sfx) = match reaction {
                                ProactiveReaction::MeetingStarted(app_name) => (
                                    format!(
                                        "Meow! Meeting started in {app_name} — I'll stay quiet for now. Good luck!"
                                    ),
                                    crate::audio::voice_fx::CatSfx::Purr,
                                ),
                                ProactiveReaction::CodingBreakReminder => (
                                    "Meow! You've been coding for 50 minutes straight. Take an eye break and drink some water!"
                                        .to_string(),
                                    crate::audio::voice_fx::CatSfx::Mew,
                                ),
                            };
                            crate::trigger_proactive_reaction(
                                &app,
                                &shared_state,
                                msg,
                                sfx,
                                false,
                            );
                        }
                    }
                }
            }

            std::thread::sleep(Duration::from_millis(ACTIVE_APP_POLL_INTERVAL_MS));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_common_apps_accurately() {
        assert_eq!(
            classify_app("Visual Studio Code", Some("com.microsoft.VSCode"), None),
            AppCategory::Coding
        );
        assert_eq!(
            classify_app("Google Chrome", Some("com.google.Chrome"), None),
            AppCategory::Browser
        );
        assert_eq!(
            classify_app(
                "Google Chrome",
                Some("com.google.Chrome"),
                Some("Meet - Daily Standup")
            ),
            AppCategory::Meeting
        );
        assert_eq!(
            classify_app("zoom.us", Some("us.zoom.xos"), None),
            AppCategory::Meeting
        );
        assert_eq!(
            classify_app("Slack", Some("com.tinyspeck.slackmacgap"), None),
            AppCategory::Communication
        );
        assert_eq!(
            classify_app("Figma", Some("com.figma.Desktop"), None),
            AppCategory::Design
        );
        assert_eq!(
            classify_app("Spotify", Some("com.spotify.client"), None),
            AppCategory::Media
        );
        assert_eq!(
            classify_app("Notes", Some("com.apple.Notes"), None),
            AppCategory::Other
        );
    }

    #[test]
    fn detects_self_app_by_pid_name_or_bundle() {
        let my_pid = std::process::id() as i32;
        assert!(is_self_app("Anything", None, my_pid));
        assert!(is_self_app("Darkdev Assistant", None, 999999));
        assert!(is_self_app("App", Some("com.darkdev.assistant"), 999999));
        assert!(!is_self_app("Safari", Some("com.apple.Safari"), 999999));
    }

    #[test]
    fn filters_sensitive_password_managers() {
        assert!(is_sensitive_app("1Password", Some("com.1password.1password")));
        assert!(is_sensitive_app("Passwords", Some("com.apple.Passwords")));
        assert!(is_sensitive_app("Keychain Access", None));
        assert!(!is_sensitive_app("Terminal", Some("com.apple.Terminal")));
    }

    #[test]
    fn sanitizes_sensitive_and_long_window_titles() {
        assert_eq!(sanitize_window_title("   "), None);
        assert_eq!(sanitize_window_title("Google Chrome - Incognito"), None);
        assert_eq!(sanitize_window_title("Sign in - Google Accounts"), None);
        assert_eq!(sanitize_window_title("Enter OTP code"), None);
        assert_eq!(sanitize_window_title(".env — darkdev-assistant"), None);
        assert_eq!(
            sanitize_window_title("active_window.rs — darkdev-assistant"),
            Some("active_window.rs — darkdev-assistant".to_string())
        );

        let long_title = "a".repeat(120);
        let sanitized = sanitize_window_title(&long_title).expect("should keep truncated title");
        assert!(sanitized.ends_with('…'));
        assert!(sanitized.chars().count() <= MAX_WINDOW_TITLE_CHARS + 1);
    }

    #[test]
    fn sanitizes_browser_urls_and_strips_queries() {
        assert_eq!(
            sanitize_url_for_context("https://github.com/GilangMF11/darkdev-assistant?tab=readme#top"),
            Some("github.com/GilangMF11/darkdev-assistant".to_string())
        );
        assert_eq!(
            sanitize_url_for_context("https://accounts.google.com/signin/v2"),
            None
        );
        assert_eq!(
            sanitize_url_for_context("https://example.com/checkout?card=123"),
            None
        );
        assert_eq!(sanitize_url_for_context("chrome://settings"), None);
    }

    #[test]
    fn proactive_tracker_detects_meeting_and_coding_break() {
        let mut tracker = ProactiveTracker::default();
        let t0 = std::time::Instant::now();
        let coding_app = ActiveApp {
            name: "Visual Studio Code".to_string(),
            bundle_id: None,
            pid: 1,
            category: AppCategory::Coding,
            window_title: None,
            url: None,
            media_track: None,
        };
        let meeting_app = ActiveApp {
            name: "Zoom".to_string(),
            bundle_id: None,
            pid: 2,
            category: AppCategory::Meeting,
            window_title: None,
            url: None,
            media_track: None,
        };

        assert_eq!(tracker.observe(t0, Some(&coding_app)), None);
        assert_eq!(
            tracker.observe(t0 + Duration::from_secs(CODING_BREAK_REMINDER_SECS + 1), Some(&coding_app)),
            Some(ProactiveReaction::CodingBreakReminder)
        );
        assert_eq!(
            tracker.observe(t0 + Duration::from_secs(CODING_BREAK_REMINDER_SECS + 5), Some(&meeting_app)),
            Some(ProactiveReaction::MeetingStarted("Zoom".to_string()))
        );
        // Cooldown prevents duplicate meeting spam immediately after
        assert_eq!(
            tracker.observe(t0 + Duration::from_secs(CODING_BREAK_REMINDER_SECS + 10), Some(&meeting_app)),
            None
        );
    }

    #[test]
    fn parses_windows_frontmost_tsv_safely() {
        let app = parse_frontmost_tsv("4242\tCode\tmain.rs - darkdev-assistant\n", true)
            .expect("should parse valid TSV");
        assert_eq!(app.pid, 4242);
        assert_eq!(app.name, "Code");
        assert_eq!(app.category, AppCategory::Coding);
        assert_eq!(
            app.window_title.as_deref(),
            Some("main.rs - darkdev-assistant")
        );

        let no_title = parse_frontmost_tsv("100\tfirefox\tGitHub - Mozilla Firefox", false)
            .expect("should parse without title");
        assert_eq!(no_title.window_title, None);
        assert_eq!(parse_frontmost_tsv("invalid", true), None);
    }
}
