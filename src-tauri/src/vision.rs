use crate::active_window::{get_frontmost_app, is_self_app, is_sensitive_app, sanitize_window_title};
use base64::Engine;
use std::path::PathBuf;

/// Maximum image dimension (width or height) sent to Gemini for fast latency & low token usage.
pub const MAX_VISION_DIMENSION_PX: u32 = 1280;

/// Parses an explicit user prompt requesting on-demand Screen Vision (Level 4).
/// Returns `Some(cleaned_question)` only when the user explicitly asks Darkdev to look at the screen.
pub fn parse_vision_prompt(prompt: &str) -> Option<String> {
    let trimmed = prompt.trim();
    if trimmed.is_empty() {
        return None;
    }

    let lower = trimmed.to_ascii_lowercase();
    let mut working = trimmed;
    let mut working_lower = lower.as_str();

    for polite in ["tolong ", "please ", "coba "] {
        if let Some(rest_lc) = working_lower.strip_prefix(polite) {
            working = working[polite.len()..].trim();
            working_lower = rest_lc.trim();
            break;
        }
    }

    const EXACT_TRIGGERS: &[&str] = &[
        "lihat layar",
        "cek layar",
        "baca layar",
        "analisa layar",
        "analisis layar",
        "look at screen",
        "check screen",
        "lihat error ini",
        "cek error ini",
    ];
    if EXACT_TRIGGERS.contains(&working_lower) {
        return Some(
            "Jelaskan secara singkat apa yang sedang tampil di layar ini dan soroti jika ada error atau hal penting."
                .to_string(),
        );
    }

    const PREFIX_TRIGGERS: &[&str] = &[
        "lihat layar:",
        "lihat layar ",
        "cek layar:",
        "cek layar ",
        "baca layar:",
        "baca layar ",
        "analisa layar:",
        "analisa layar ",
        "analisis layar:",
        "analisis layar ",
        "look at screen:",
        "look at screen ",
        "check screen:",
        "check screen ",
        "lihat error ini:",
        "lihat error ini ",
        "cek error ini:",
        "cek error ini ",
    ];
    for prefix in PREFIX_TRIGGERS {
        if working_lower.starts_with(prefix) {
            let question = working[prefix.len()..].trim();
            if question.is_empty() {
                return Some(
                    "Jelaskan secara singkat apa yang sedang tampil di layar ini.".to_string(),
                );
            }
            return Some(question.to_string());
        }
    }

    None
}

#[cfg(target_os = "macos")]
mod macos_screen {
    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGPreflightScreenCaptureAccess() -> bool;
    }

    pub fn has_permission() -> bool {
        unsafe { CGPreflightScreenCaptureAccess() }
    }
}

/// Returns true when macOS Screen Recording permission is granted.
#[cfg(target_os = "macos")]
pub fn is_screen_recording_granted() -> bool {
    macos_screen::has_permission()
}

#[cfg(not(target_os = "macos"))]
pub fn is_screen_recording_granted() -> bool {
    // Windows & Linux (X11) tidak memakai gerbang izin TCC Screen Recording seperti macOS.
    true
}

/// Opens macOS System Settings → Privacy & Security → Screen Recording.
#[cfg(target_os = "macos")]
pub fn open_screen_recording_settings() -> Result<(), String> {
    std::process::Command::new("open")
        .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture")
        .spawn()
        .map(|_| ())
        .map_err(|err| format!("Failed to open System Settings Screen Recording: {err}"))
}

#[cfg(not(target_os = "macos"))]
pub fn open_screen_recording_settings() -> Result<(), String> {
    Err("Screen Recording permission settings are only available on macOS.".to_string())
}

struct TempFileGuard(PathBuf);

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Checks if the current frontmost app/window is privacy-sensitive and must not be screenshotted.
pub fn check_capture_privacy(
    app_name: Option<&str>,
    bundle_id: Option<&str>,
    window_title: Option<&str>,
) -> Result<(), String> {
    if let Some(name) = app_name {
        if is_sensitive_app(name, bundle_id) {
            return Err(
                "I won't capture the screen on sensitive apps to protect your privacy.".to_string(),
            );
        }
    }
    if let Some(title) = window_title {
        if sanitize_window_title(title).is_none() {
            return Err(
                "I won't capture the screen on sensitive pages/windows to protect your privacy."
                    .to_string(),
            );
        }
    }
    Ok(())
}

/// Captures the main screen silently, resizes to `MAX_VISION_DIMENSION_PX`, encodes as base64 JPEG,
/// and immediately deletes the temporary file.
pub fn capture_screen_jpeg_base64() -> Result<String, String> {
    if !is_screen_recording_granted() {
        return Err(
            "Screen Recording permission is required in System Settings (open Darkdev Settings → Open Settings), then restart the app."
                .to_string(),
        );
    }

    // Re-check live frontmost app before taking a screenshot to protect password managers.
    if let Some(front) = get_frontmost_app(true) {
        if !is_self_app(&front.name, front.bundle_id.as_deref(), front.pid) {
            check_capture_privacy(
                Some(&front.name),
                front.bundle_id.as_deref(),
                front.window_title.as_deref(),
            )?;
        }
    }

    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let temp_path = std::env::temp_dir().join(format!(
        "darkdev_vision_{}_{}.jpg",
        std::process::id(),
        ts
    ));
    let _guard = TempFileGuard(temp_path.clone());

    #[cfg(target_os = "macos")]
    {
        let status = std::process::Command::new("/usr/sbin/screencapture")
            .args(["-x", "-t", "jpg"])
            .arg(&temp_path)
            .status()
            .map_err(|err| format!("Failed to run screencapture: {err}"))?;

        if !status.success() {
            return Err(
                "Failed to capture the screen. Make sure Screen Recording permission is enabled.".to_string(),
            );
        }

        // Downscale and compress via built-in macOS `sips` for fast upload & lower token usage.
        let _ = std::process::Command::new("/usr/bin/sips")
            .args([
                "-Z",
                &MAX_VISION_DIMENSION_PX.to_string(),
                "-s",
                "format",
                "jpeg",
                "-s",
                "formatOptions",
                "75",
            ])
            .arg(&temp_path)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }

    #[cfg(target_os = "windows")]
    {
        // ponytail: tangkap & resize layar via .NET System.Drawing bawaan Windows tanpa crate xcap/image
        let escaped_path = temp_path.display().to_string().replace('\'', "''");
        let ps = format!(
            "Add-Type -AssemblyName System.Windows.Forms,System.Drawing; \
             $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds; \
             $bmp = New-Object System.Drawing.Bitmap($b.Width, $b.Height); \
             $g = [System.Drawing.Graphics]::FromImage($bmp); \
             $g.CopyFromScreen($b.Location, [System.Drawing.Point]::Empty, $b.Size); \
             $max = {max}; \
             if ($b.Width -gt $max -or $b.Height -gt $max) {{ \
               $scale = [Math]::Min($max / $b.Width, $max / $b.Height); \
               $nw = [int]($b.Width * $scale); $nh = [int]($b.Height * $scale); \
               $res = New-Object System.Drawing.Bitmap($bmp, $nw, $nh); \
               $res.Save('{path}', [System.Drawing.Imaging.ImageFormat]::Jpeg); \
               $res.Dispose(); \
             }} else {{ \
               $bmp.Save('{path}', [System.Drawing.Imaging.ImageFormat]::Jpeg); \
             }}; \
             $g.Dispose(); $bmp.Dispose()",
            max = MAX_VISION_DIMENSION_PX,
            path = escaped_path
        );
        let mut cmd = std::process::Command::new("powershell");
        cmd.args(["-NoProfile", "-Command", &ps]);
        let status = crate::platform::hide_console_window(&mut cmd)
            .status()
            .map_err(|err| format!("Failed to capture screen on Windows: {err}"))?;
        if !status.success() {
            return Err("Failed to capture screen on Windows via PowerShell.".to_string());
        }
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        // ponytail: tangkap layar Linux via grim (Wayland) -> scrot (X11) -> import (ImageMagick)
        let path_str = temp_path.to_string_lossy().to_string();
        let captured = [
            ("grim", vec!["-t", "jpeg", "-q", "75", &path_str]),
            ("scrot", vec!["-q", "75", &path_str]),
            ("import", vec!["-window", "root", "-quality", "75", &path_str]),
        ]
        .iter()
        .any(|(bin, args)| {
            std::process::Command::new(bin)
                .args(args)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false)
        });

        if !captured {
            return Err(
                "Failed to capture screen on Linux. Install grim (Wayland), scrot, or imagemagick (import)."
                    .to_string(),
            );
        }

        // Optional downscale with ImageMagick `convert` if installed.
        let _ = std::process::Command::new("convert")
            .arg(&temp_path)
            .args([
                "-resize",
                &format!("{0}x{0}>", MAX_VISION_DIMENSION_PX),
                "-quality",
                "75",
            ])
            .arg(&temp_path)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }

    let bytes = std::fs::read(&temp_path)
        .map_err(|err| format!("Failed to read screenshot result: {err}"))?;
    if bytes.is_empty() {
        return Err("Screenshot result is empty.".to_string());
    }

    Ok(base64::engine::general_purpose::STANDARD.encode(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_explicit_vision_triggers_only() {
        assert!(parse_vision_prompt("lihat layar").is_some());
        assert_eq!(
            parse_vision_prompt("Tolong lihat layar: error ini kenapa?"),
            Some("error ini kenapa?".to_string())
        );
        assert_eq!(
            parse_vision_prompt("cek layar rangkum halaman ini"),
            Some("rangkum halaman ini".to_string())
        );
        assert!(parse_vision_prompt("cek error ini").is_some());
        // Normal prompts must NEVER trigger screen capture automatically.
        assert_eq!(parse_vision_prompt("halo darkdev"), None);
        assert_eq!(parse_vision_prompt("jelaskan rust borrow checker"), None);
        assert_eq!(parse_vision_prompt("aku lagi buka apa?"), None);
    }

    #[test]
    fn blocks_capture_on_sensitive_apps_and_titles() {
        assert!(check_capture_privacy(
            Some("1Password"),
            Some("com.1password.1password"),
            None
        )
        .is_err());
        assert!(check_capture_privacy(
            Some("Google Chrome"),
            Some("com.google.Chrome"),
            Some("Sign in - Google Accounts")
        )
        .is_err());
        assert!(check_capture_privacy(
            Some("Visual Studio Code"),
            Some("com.microsoft.VSCode"),
            Some("main.rs — darkdev-assistant")
        )
        .is_ok());
    }
}
