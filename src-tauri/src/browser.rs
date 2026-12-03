#[cfg(target_os = "macos")]
use crate::active_window::sanitize_url_for_context;
use crate::active_window::ActiveApp;
#[cfg(target_os = "macos")]
use std::process::Command;

/// Supported macOS browsers for AppleScript + JavaScript takeover.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SupportedBrowser {
    pub app_name: &'static str,
    pub is_safari: bool,
}

const SUPPORTED_BROWSERS: &[SupportedBrowser] = &[
    SupportedBrowser {
        app_name: "Google Chrome",
        is_safari: false,
    },
    SupportedBrowser {
        app_name: "Arc",
        is_safari: false,
    },
    SupportedBrowser {
        app_name: "Brave Browser",
        is_safari: false,
    },
    SupportedBrowser {
        app_name: "Microsoft Edge",
        is_safari: false,
    },
    SupportedBrowser {
        app_name: "Safari",
        is_safari: true,
    },
];

/// Resolves a browser by explicit name, current active app, or currently running browser.
pub fn resolve_browser(
    explicit_name: Option<&str>,
    active_app: Option<&ActiveApp>,
) -> Result<SupportedBrowser, String> {
    if let Some(raw) = explicit_name.map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(found) = match_browser_name(raw, None) {
            return Ok(found);
        }
        return Err(format!(
            "Browser '{raw}' belum didukung. Gunakan Chrome, Safari, Arc, Brave, atau Edge."
        ));
    }

    if let Some(app) = active_app {
        if let Some(found) = match_browser_name(&app.name, app.bundle_id.as_deref()) {
            return Ok(found);
        }
    }

    #[cfg(target_os = "macos")]
    {
        for browser in SUPPORTED_BROWSERS {
            if is_app_running(browser.app_name) {
                return Ok(*browser);
            }
        }
    }

    Err(
        "Tidak ada browser yang didukung sedang berjalan. Buka Chrome, Safari, Arc, Brave, atau Edge terlebih dahulu."
            .to_string(),
    )
}

pub fn match_browser_name(name: &str, bundle_id: Option<&str>) -> Option<SupportedBrowser> {
    let n = name.trim().to_ascii_lowercase();
    let b = bundle_id.unwrap_or("").trim().to_ascii_lowercase();

    if n.contains("chrome") || b.contains("com.google.chrome") {
        return Some(SUPPORTED_BROWSERS[0]);
    }
    if n == "arc" || b.contains("company.thebrowser.browser") {
        return Some(SUPPORTED_BROWSERS[1]);
    }
    if n.contains("brave") || b.contains("com.brave.browser") {
        return Some(SUPPORTED_BROWSERS[2]);
    }
    if n.contains("edge") || b.contains("com.microsoft.edgemac") {
        return Some(SUPPORTED_BROWSERS[3]);
    }
    if n.contains("safari") || b.contains("com.apple.safari") {
        return Some(SUPPORTED_BROWSERS[4]);
    }
    None
}

#[cfg(target_os = "macos")]
fn is_app_running(app_name: &str) -> bool {
    let script = format!(
        "tell application \"System Events\" to (name of processes) contains \"{app_name}\""
    );
    run_osascript(&script, &[])
        .map(|out| out.trim().eq_ignore_ascii_case("true"))
        .unwrap_or(false)
}

#[cfg(target_os = "macos")]
fn run_osascript(script: &str, args: &[&str]) -> Result<String, String> {
    let mut cmd = Command::new("/usr/bin/osascript");
    cmd.arg("-e").arg(script);
    if !args.is_empty() {
        cmd.arg("--");
        for arg in args {
            cmd.arg(arg);
        }
    }

    let output = cmd
        .output()
        .map_err(|err| format!("Gagal menjalankan osascript: {err}"))?;

    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        if stderr.to_ascii_lowercase().contains("javascript")
            && stderr.to_ascii_lowercase().contains("apple events")
        {
            return Err(
                "Fitur JavaScript dari Apple Events belum aktif di browser. Di Chrome/Arc/Brave/Edge buka menu View -> Developer -> Allow JavaScript from Apple Events (di Safari: Develop -> Allow JavaScript from Apple Events)."
                    .to_string(),
            );
        }
        Err(if stderr.is_empty() {
            "Perintah AppleScript browser gagal dijalankan.".to_string()
        } else {
            stderr
        })
    }
}

#[cfg(target_os = "macos")]
fn get_active_tab_url(browser: SupportedBrowser) -> Result<String, String> {
    let script = if browser.is_safari {
        format!(
            "tell application \"{}\" to get URL of current tab of front window",
            browser.app_name
        )
    } else {
        format!(
            "tell application \"{}\" to get URL of active tab of front window",
            browser.app_name
        )
    };
    run_osascript(&script, &[])
}

/// Ensures the active tab is not a sensitive banking/login/password page before reading DOM or running JS.
#[cfg(target_os = "macos")]
fn guard_active_tab_privacy(browser: SupportedBrowser) -> Result<String, String> {
    let raw_url = get_active_tab_url(browser)?;
    if raw_url.starts_with("http://") || raw_url.starts_with("https://") {
        if sanitize_url_for_context(&raw_url).is_none() {
            return Err(
                "Akses diblokir: tab aktif terdeteksi sebagai halaman sensitif (login/banking/checkout/password)."
                    .to_string(),
            );
        }
    }
    Ok(raw_url)
}

/// Lists all open tabs in the browser's front window.
pub fn browser_list_tabs(
    explicit_browser: Option<&str>,
    active_app: Option<&ActiveApp>,
) -> Result<String, String> {
    #[cfg(target_os = "macos")]
    {
        let browser = resolve_browser(explicit_browser, active_app)?;
        let script = if browser.is_safari {
            format!(
                r#"tell application "{}"
    set outList to {{}}
    set idx to 1
    repeat with t in tabs of front window
        set end of outList to (idx as string) & ". " & (name of t) & " — " & (URL of t)
        set idx to idx + 1
    end repeat
    set AppleScript's text item delimiters to linefeed
    return outList as string
end tell"#,
                browser.app_name
            )
        } else {
            format!(
                r#"tell application "{}"
    set outList to {{}}
    set idx to 1
    repeat with t in tabs of front window
        set end of outList to (idx as string) & ". " & (title of t) & " — " & (URL of t)
        set idx to idx + 1
    end repeat
    set AppleScript's text item delimiters to linefeed
    return outList as string
end tell"#,
                browser.app_name
            )
        };

        let out = run_osascript(&script, &[])?;
        if out.is_empty() {
            Ok(format!("Tidak ada tab terbuka di {}.", browser.app_name))
        } else {
            Ok(format!("Tab di {}:\n{}", browser.app_name, out))
        }
    }

    #[cfg(not(target_os = "macos"))]
    {
        let _ = (explicit_browser, active_app);
        Err("Kontrol browser saat ini baru didukung di macOS.".to_string())
    }
}

/// Switches to a 1-based tab index in the browser's front window and activates the browser.
pub fn browser_switch_tab(
    tab_index: usize,
    explicit_browser: Option<&str>,
    active_app: Option<&ActiveApp>,
) -> Result<String, String> {
    if tab_index == 0 {
        return Err("tab_index harus >= 1.".to_string());
    }

    #[cfg(target_os = "macos")]
    {
        let browser = resolve_browser(explicit_browser, active_app)?;
        let script = if browser.is_safari {
            format!(
                r#"tell application "{}"
    set current tab of front window to tab {} of front window
    activate
end tell"#,
                browser.app_name, tab_index
            )
        } else {
            format!(
                r#"tell application "{}"
    set active tab index of front window to {}
    activate
end tell"#,
                browser.app_name, tab_index
            )
        };

        run_osascript(&script, &[])?;
        Ok(format!(
            "Berhasil pindah ke tab #{tab_index} di {}.",
            browser.app_name
        ))
    }

    #[cfg(not(target_os = "macos"))]
    {
        let _ = (tab_index, explicit_browser, active_app);
        Err("Kontrol browser saat ini baru didukung di macOS.".to_string())
    }
}

/// Validates and opens an HTTP/HTTPS URL in a new tab or the active tab.
pub fn browser_open_url(
    raw_url: &str,
    new_tab: bool,
    explicit_browser: Option<&str>,
    active_app: Option<&ActiveApp>,
) -> Result<String, String> {
    let url = validate_http_url(raw_url)?;

    #[cfg(target_os = "macos")]
    {
        let browser = resolve_browser(explicit_browser, active_app)?;
        let script = if browser.is_safari {
            if new_tab {
                format!(
                    r#"on run argv
    set targetUrl to item 1 of argv
    tell application "{}"
        tell front window
            set current tab to (make new tab with properties {{URL:targetUrl}})
        end tell
        activate
    end tell
end run"#,
                    browser.app_name
                )
            } else {
                format!(
                    r#"on run argv
    set targetUrl to item 1 of argv
    tell application "{}"
        set URL of current tab of front window to targetUrl
        activate
    end tell
end run"#,
                    browser.app_name
                )
            }
        } else if new_tab {
            format!(
                r#"on run argv
    set targetUrl to item 1 of argv
    tell application "{}"
        tell front window
            make new tab with properties {{URL:targetUrl}}
        end tell
        activate
    end tell
end run"#,
                browser.app_name
            )
        } else {
            format!(
                r#"on run argv
    set targetUrl to item 1 of argv
    tell application "{}"
        set URL of active tab of front window to targetUrl
        activate
    end tell
end run"#,
                browser.app_name
            )
        };

        run_osascript(&script, &[&url])?;
        Ok(format!("Berhasil membuka {url} di {}.", browser.app_name))
    }

    #[cfg(not(target_os = "macos"))]
    {
        // ponytail: pada Windows/Linux buka URL di browser default OS tanpa CDP/extension
        let _ = (new_tab, explicit_browser, active_app);
        crate::actions::open_url(&url)?;
        Ok(format!("Berhasil membuka {url} di browser default."))
    }
}

/// Reads the active tab's title, URL, visible text snippet, and interactive elements (buttons/links/inputs).
pub fn browser_read_page(
    explicit_browser: Option<&str>,
    active_app: Option<&ActiveApp>,
) -> Result<String, String> {
    #[cfg(target_os = "macos")]
    {
        let browser = resolve_browser(explicit_browser, active_app)?;
        let raw_url = guard_active_tab_privacy(browser)?;

        let js = r#"(function(){
  const title = document.title || '';
  const text = (document.body ? document.body.innerText : '').replace(/\s+/g, ' ').trim().slice(0, 3500);
  const els = Array.from(document.querySelectorAll('a, button, input, textarea, select, [role="button"]'))
    .filter(el => {
      const r = el.getBoundingClientRect();
      return r.width > 0 && r.height > 0;
    })
    .slice(0, 40)
    .map((el, i) => {
      const tag = el.tagName.toLowerCase();
      const id = el.id ? '#' + el.id : '';
      const label = (el.innerText || el.getAttribute('aria-label') || el.getAttribute('placeholder') || el.getAttribute('name') || '').replace(/\s+/g, ' ').trim().slice(0, 60);
      return `[${i+1}] <${tag}${id}> ${label}`;
    });
  return JSON.stringify({ title, interactive: els, text });
})()"#;

        let raw_result = execute_js_in_browser(browser, js)?;
        Ok(format!(
            "Browser: {}\nURL: {}\nPage Data:\n{}",
            browser.app_name, raw_url, raw_result
        ))
    }

    #[cfg(not(target_os = "macos"))]
    {
        let _ = (explicit_browser, active_app);
        Err("Kontrol browser saat ini baru didukung di macOS.".to_string())
    }
}

/// Executes JavaScript in the browser's active tab (after privacy guard & user approval).
pub fn browser_run_js(
    js_code: &str,
    explicit_browser: Option<&str>,
    active_app: Option<&ActiveApp>,
) -> Result<String, String> {
    let trimmed = js_code.trim();
    if trimmed.is_empty() {
        return Err("Script JavaScript tidak boleh kosong.".to_string());
    }

    #[cfg(target_os = "macos")]
    {
        let browser = resolve_browser(explicit_browser, active_app)?;
        let _ = guard_active_tab_privacy(browser)?;
        let out = execute_js_in_browser(browser, trimmed)?;
        if out.is_empty() {
            Ok(format!(
                "JavaScript berhasil dijalankan di {}.",
                browser.app_name
            ))
        } else {
            Ok(out)
        }
    }

    #[cfg(not(target_os = "macos"))]
    {
        let _ = (trimmed, explicit_browser, active_app);
        Err("Kontrol browser saat ini baru didukung di macOS.".to_string())
    }
}

#[cfg(target_os = "macos")]
fn execute_js_in_browser(browser: SupportedBrowser, js_code: &str) -> Result<String, String> {
    let script = if browser.is_safari {
        format!(
            r#"on run argv
    set jsCode to item 1 of argv
    tell application "{}"
        return do JavaScript jsCode in current tab of front window
    end tell
end run"#,
            browser.app_name
        )
    } else {
        format!(
            r#"on run argv
    set jsCode to item 1 of argv
    tell application "{}"
        return execute active tab of front window javascript jsCode
    end tell
end run"#,
            browser.app_name
        )
    };
    run_osascript(&script, &[js_code])
}

/// Runs JavaScript directly inside an already-open YouTube tab (even if another tab/app is focused),
/// without opening a new tab.
pub fn browser_run_js_on_youtube_tab(
    js_code: &str,
    active_app: Option<&ActiveApp>,
) -> Result<String, String> {
    #[cfg(target_os = "macos")]
    {
        let browser = resolve_browser(None, active_app)?;
        let script = if browser.is_safari {
            format!(
                r#"on run argv
    set jsCode to item 1 of argv
    tell application "{}"
        repeat with w in windows
            repeat with t in tabs of w
                if (URL of t) contains "youtube.com" then
                    return do JavaScript jsCode in t
                end if
            end repeat
        end repeat
        return "__NO_YT_TAB__"
    end tell
end run"#,
                browser.app_name
            )
        } else {
            format!(
                r#"on run argv
    set jsCode to item 1 of argv
    tell application "{}"
        repeat with w in windows
            repeat with t in tabs of w
                if (URL of t) contains "youtube.com" then
                    return execute t javascript jsCode
                end if
            end repeat
        end repeat
        return "__NO_YT_TAB__"
    end tell
end run"#,
                browser.app_name
            )
        };

        let out = run_osascript(&script, &[js_code])?;
        if out == "__NO_YT_TAB__" {
            Err(format!("Tidak ada tab YouTube yang terbuka di {}.", browser.app_name))
        } else {
            Ok(out)
        }
    }

    #[cfg(not(target_os = "macos"))]
    {
        let _ = (js_code, active_app);
        Err("Kontrol tab YouTube saat ini baru didukung di macOS.".to_string())
    }
}

/// Navigates an existing YouTube tab to `raw_url` (reusing it instead of opening duplicate tabs),
/// or opens a new tab only if no YouTube tab exists.
pub fn browser_open_or_reuse_youtube(
    raw_url: &str,
    active_app: Option<&ActiveApp>,
) -> Result<String, String> {
    let url = validate_http_url(raw_url)?;

    #[cfg(target_os = "macos")]
    {
        let browser = resolve_browser(None, active_app)?;
        let script = if browser.is_safari {
            format!(
                r#"on run argv
    set targetUrl to item 1 of argv
    tell application "{}"
        repeat with w in windows
            repeat with t in tabs of w
                if (URL of t) contains "youtube.com" then
                    set URL of t to targetUrl
                    set current tab of w to t
                    activate
                    return "reused"
                end if
            end repeat
        end repeat
        tell front window
            set current tab to (make new tab with properties {{URL:targetUrl}})
        end tell
        activate
        return "opened"
    end tell
end run"#,
                browser.app_name
            )
        } else {
            format!(
                r#"on run argv
    set targetUrl to item 1 of argv
    tell application "{}"
        repeat with w in windows
            set idx to 1
            repeat with t in tabs of w
                if (URL of t) contains "youtube.com" then
                    set URL of t to targetUrl
                    set active tab index of w to idx
                    activate
                    return "reused"
                end if
                set idx to idx + 1
            end repeat
        end repeat
        tell front window
            make new tab with properties {{URL:targetUrl}}
        end tell
        activate
        return "opened"
    end tell
end run"#,
                browser.app_name
            )
        };

        run_osascript(&script, &[&url])?;
        Ok(format!("YouTube diperbarui di {}.", browser.app_name))
    }

    #[cfg(not(target_os = "macos"))]
    {
        // ponytail: buka URL YouTube langsung di browser default Windows/Linux tanpa CDP
        let _ = active_app;
        crate::actions::open_url(&url)?;
        Ok("Membuka YouTube di browser default.".to_string())
    }
}

/// Searches YouTube for `query` in an existing YouTube tab (reusing it) and automatically clicks
/// the first real playable video (`ytd-video-renderer a#video-title[href*="/watch?v="]`),
/// preventing "Video unavailable" errors from guessed/hallucinated video IDs.
pub fn browser_play_youtube_search(
    query: &str,
    encoded_query: &str,
    active_app: Option<&ActiveApp>,
) -> Result<String, String> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Err("Judul lagu/video tidak boleh kosong.".to_string());
    }

    let search_url = format!("https://www.youtube.com/results?search_query={encoded_query}");
    let _ = browser_open_or_reuse_youtube(&search_url, active_app)?;

    #[cfg(target_os = "macos")]
    {
        let click_js = r#"(function(){
  if (!location.pathname.startsWith('/results')) return 'WAIT';
  const links = Array.from(document.querySelectorAll('ytd-video-renderer a#video-title[href*="/watch?v="]'));
  const valid = links.find(a => {
    const href = a.getAttribute('href') || '';
    const r = a.getBoundingClientRect();
    return href.includes('/watch?v=') && r.width > 0 && r.height > 0;
  });
  if (!valid) return 'WAIT';
  const title = (valid.getAttribute('title') || valid.textContent || '').replace(/\s+/g, ' ').trim();
  valid.click();
  return 'CLICKED:' + title;
})()"#;

        // Give YouTube a moment to start navigating to the new search URL, then poll for the first real video result.
        std::thread::sleep(std::time::Duration::from_millis(900));

        for _ in 0..12 {
            match browser_run_js_on_youtube_tab(click_js, active_app) {
                Ok(res) if res.starts_with("CLICKED:") => {
                    let title = res.trim_start_matches("CLICKED:").trim();
                    if title.is_empty() {
                        return Ok(format!("Memutar hasil pertama untuk \"{trimmed}\" di YouTube."));
                    }
                    return Ok(format!("Memutar \"{title}\" di YouTube."));
                }
                Ok(_) => {
                    std::thread::sleep(std::time::Duration::from_millis(350));
                }
                Err(err) => {
                    // If JS from Apple Events is not enabled, we still opened the search page cleanly.
                    return Err(err);
                }
            }
        }

        Ok(format!(
            "Hasil pencarian \"{trimmed}\" sudah dibuka di YouTube, silakan pilih videonya."
        ))
    }

    #[cfg(not(target_os = "macos"))]
    {
        Ok(format!("Membuka pencarian \"{trimmed}\" di YouTube."))
    }
}

pub fn validate_http_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_whitespace) {
        return Err("URL tidak valid.".to_string());
    }
    if trimmed.starts_with("https://") || trimmed.starts_with("http://") {
        Ok(trimmed.to_string())
    } else if trimmed.contains('.') && !trimmed.contains("://") {
        Ok(format!("https://{trimmed}"))
    } else {
        Err("Hanya URL http:// atau https:// yang diizinkan.".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_supported_browsers_by_name_or_bundle() {
        assert_eq!(
            match_browser_name("Google Chrome", None).map(|b| b.app_name),
            Some("Google Chrome")
        );
        assert_eq!(
            match_browser_name("Arc", None).map(|b| b.app_name),
            Some("Arc")
        );
        assert_eq!(
            match_browser_name("Safari", None).map(|b| b.is_safari),
            Some(true)
        );
        assert_eq!(
            match_browser_name("Anything", Some("com.brave.Browser")).map(|b| b.app_name),
            Some("Brave Browser")
        );
        assert!(match_browser_name("Firefox", None).is_none());
    }

    #[test]
    fn validates_http_and_https_urls_only() {
        assert_eq!(
            validate_http_url("https://youtube.com"),
            Ok("https://youtube.com".to_string())
        );
        assert_eq!(
            validate_http_url("github.com/GilangMF11"),
            Ok("https://github.com/GilangMF11".to_string())
        );
        assert!(validate_http_url("javascript:alert(1)").is_err());
        assert!(validate_http_url("file:///etc/passwd").is_err());
    }
}
