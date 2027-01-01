use crate::state::EVENT_SQUAD_FIGCRAFT_UPDATED;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter};

pub const FIGCRAFT_INSTALL_URL: &str = "https://github.com/storytold/figcraft";
pub const FIGCRAFT_DESIGN_FILE: &str = "02_design.figcraft";
pub const FIGCRAFT_PREVIEW_SVG: &str = "02_design_preview.svg";
pub const FIGCRAFT_PREVIEW_PNG: &str = "02_design_preview.png";
pub const FIGCRAFT_SUMMARY_FILE: &str = "02_design_figcraft_summary.txt";

pub const DETECT_TIMEOUT_SECS: u64 = 3;
pub const RUN_TIMEOUT_SECS: u64 = 60;
pub const MAX_SVG_PREVIEW_BYTES: u64 = 512 * 1024;
pub const MAX_PNG_PREVIEW_BYTES: u64 = 1024 * 1024;
pub const MAX_DESIGN_FILE_BYTES: u64 = 10 * 1024 * 1024;
pub const MAX_FIGCRAFT_HANDOFF_CHARS: usize = 1_600;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FigcraftStatus {
    pub available: bool,
    pub binary_path: Option<String>,
    pub version: Option<String>,
    pub detail: String,
    pub install_url: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FigcraftArtifactsMeta {
    pub has_design_file: bool,
    pub preview_file: Option<String>,
    pub preview_mime: Option<String>,
    pub preview_oversized: bool,
    pub summary_ready: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FigcraftLiveEventPayload {
    pub slug: String,
    pub status: String, // "exporting" | "ready" | "error" | "paused" | "offline"
    pub artifacts: Option<FigcraftArtifactsMeta>,
    pub preview_file: Option<String>,
    pub preview_content: Option<String>,
    pub error: Option<String>,
    pub updated_at_ms: u64,
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Validates an optional local FigCraft preview URL (strictly `http://127.0.0.1:<port>` or `http://localhost:<port>`).
pub fn validate_figcraft_loopback_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("URL pratinjau lokal FigCraft tidak boleh kosong.".to_string());
    }
    if trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("URL pratinjau lokal FigCraft tidak boleh mengandung spasi atau karakter kontrol.".to_string());
    }
    let lower = trimmed.to_ascii_lowercase();
    let rest = lower
        .strip_prefix("http://")
        .ok_or_else(|| {
            "Hanya URL skema http://127.0.0.1:<port> atau http://localhost:<port> yang diizinkan."
                .to_string()
        })?;
    let authority = rest.split('/').next().unwrap_or_default();
    if authority.contains('@') {
        return Err("URL pratinjau lokal tidak boleh mengandung userinfo ('@').".to_string());
    }
    let (host, port_str) = authority.split_once(':').ok_or_else(|| {
        "URL pratinjau lokal wajib menyertakan port eksplisit (mis. http://127.0.0.1:4321)."
            .to_string()
    })?;
    if host != "127.0.0.1" && host != "localhost" {
        return Err(
            "Hanya host loopback 127.0.0.1 atau localhost yang diizinkan untuk pratinjau FigCraft."
                .to_string(),
        );
    }
    let port: u16 = port_str
        .parse()
        .map_err(|_| "Port pada URL pratinjau lokal tidak valid (harus 1-65535).".to_string())?;
    if port == 0 {
        return Err("Port pada URL pratinjau lokal harus antara 1 hingga 65535.".to_string());
    }
    Ok(trimmed.to_string())
}

/// Validates an optional user-supplied `figcraft-cli` binary path.
pub fn validate_custom_bin_path(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Path binary figcraft-cli tidak boleh kosong.".to_string());
    }
    if trimmed.chars().any(|c| c.is_control()) {
        return Err("Path binary figcraft-cli mengandung karakter kontrol tidak valid.".to_string());
    }
    let path = Path::new(trimmed);
    if !path.exists() {
        return Err(format!("Binary figcraft-cli tidak ditemukan: {trimmed}"));
    }
    if !path.is_file() {
        return Err(format!("Path figcraft-cli bukan file executable: {trimmed}"));
    }
    Ok(trimmed.to_string())
}

/// Validates a `.figcraft` design reference path against workspace sandboxing rules (AC-7).
/// Returns `Ok(None)` for non-`.figcraft` references (such as URLs or plain text notes).
pub fn validate_design_ref_path(workspace: &Path, raw_ref: &str) -> Result<Option<PathBuf>, String> {
    let trimmed = raw_ref.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return Ok(None);
    }
    if !lower.ends_with(".figcraft") {
        return Ok(None);
    }
    if trimmed.chars().any(|c| c.is_control()) {
        return Err("Referensi .figcraft mengandung karakter kontrol tidak valid.".to_string());
    }
    let resolved = crate::agent::resolve_workspace_path(workspace, trimmed)?;
    Ok(Some(resolved))
}

/// Resolves candidate `figcraft-cli` binary paths when no custom path is configured.
/// Includes common macOS/Unix install directories because GUI apps do not inherit shell PATH.
fn default_figcraft_bin_candidates() -> Vec<String> {
    let mut candidates = vec!["figcraft-cli".to_string()];
    #[cfg(unix)]
    {
        for p in ["/opt/homebrew/bin/figcraft-cli", "/usr/local/bin/figcraft-cli"] {
            if Path::new(p).is_file() {
                candidates.push(p.to_string());
            }
        }
        if let Some(home) = std::env::var_os("HOME") {
            let home_path = PathBuf::from(home);
            for rel in [".cargo/bin/figcraft-cli", ".local/bin/figcraft-cli"] {
                let p = home_path.join(rel);
                if p.is_file() {
                    candidates.push(p.to_string_lossy().to_string());
                }
            }
        }
    }
    #[cfg(windows)]
    {
        if let Some(profile) = std::env::var_os("USERPROFILE") {
            let p = PathBuf::from(profile).join(".cargo").join("bin").join("figcraft-cli.exe");
            if p.is_file() {
                candidates.push(p.to_string_lossy().to_string());
            }
        }
    }
    candidates
}

/// Non-blocking detection of `figcraft-cli` (timeout <= 3s, never fails with Err).
pub async fn detect_figcraft(custom_bin_path: Option<&str>) -> FigcraftStatus {
    let custom = custom_bin_path.map(str::trim).filter(|s| !s.is_empty());
    let candidates = match custom {
        Some(p) => match validate_custom_bin_path(p) {
            Ok(valid) => vec![valid],
            Err(err) => {
                return FigcraftStatus {
                    available: false,
                    binary_path: Some(p.to_string()),
                    version: None,
                    detail: format!("{err} Panduan pemasangan: {FIGCRAFT_INSTALL_URL}"),
                    install_url: FIGCRAFT_INSTALL_URL.to_string(),
                };
            }
        },
        None => default_figcraft_bin_candidates(),
    };

    let mut last_failure: Option<FigcraftStatus> = None;
    for bin in candidates {
        let mut cmd = tokio::process::Command::new(&bin);
        cmd.arg("--version")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);
        crate::platform::hide_console_window_tokio(&mut cmd);

        let timed =
            tokio::time::timeout(Duration::from_secs(DETECT_TIMEOUT_SECS), cmd.output()).await;
        match timed {
            Ok(Ok(output)) if output.status.success() => {
                let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
                let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
                let raw_ver = if !stdout.is_empty() { stdout } else { stderr };
                let version = raw_ver
                    .lines()
                    .next()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string);
                return FigcraftStatus {
                    available: true,
                    binary_path: Some(bin),
                    version: version.clone(),
                    detail: version
                        .map(|v| format!("FigCraft siap ({v})."))
                        .unwrap_or_else(|| "FigCraft CLI tersedia.".to_string()),
                    install_url: FIGCRAFT_INSTALL_URL.to_string(),
                };
            }
            Ok(Ok(output)) => {
                let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
                last_failure = Some(FigcraftStatus {
                    available: false,
                    binary_path: Some(bin),
                    version: None,
                    detail: format!(
                        "figcraft-cli keluar dengan status {} ({}). Fallback ke Local Canvas aktif.",
                        output.status,
                        if stderr.is_empty() { "tanpa pesan" } else { &stderr }
                    ),
                    install_url: FIGCRAFT_INSTALL_URL.to_string(),
                });
            }
            Ok(Err(_)) => {}
            Err(_) => {
                last_failure = Some(FigcraftStatus {
                    available: false,
                    binary_path: Some(bin),
                    version: None,
                    detail: format!(
                        "Deteksi figcraft-cli melewati batas {DETECT_TIMEOUT_SECS} detik. Fallback ke Local Canvas aktif."
                    ),
                    install_url: FIGCRAFT_INSTALL_URL.to_string(),
                });
            }
        }
    }

    last_failure.unwrap_or_else(|| FigcraftStatus {
        available: false,
        binary_path: None,
        version: None,
        detail: format!(
            "figcraft-cli belum terpasang di PATH. Tahap UI/UX tetap berjalan dengan Local Canvas. Pasang dari {FIGCRAFT_INSTALL_URL}"
        ),
        install_url: FIGCRAFT_INSTALL_URL.to_string(),
    })
}

/// Extracts a fenced ```` ```figcraft-json ... ``` ```` block from LLM output and cleans the Markdown.
pub fn extract_figcraft_json_block(raw_stdout: &str) -> (String, Option<String>) {
    let lower = raw_stdout.to_ascii_lowercase();
    let Some(start) = lower.find("```figcraft-json") else {
        return (raw_stdout.to_string(), None);
    };
    let after_fence = &raw_stdout[start..];
    let Some(nl_offset) = after_fence.find('\n') else {
        return (raw_stdout.to_string(), None);
    };
    let content_start = start + nl_offset + 1;
    let rest = &raw_stdout[content_start..];
    let Some(end_rel) = rest.find("```") else {
        return (raw_stdout.to_string(), None);
    };
    let extracted = rest[..end_rel].trim().to_string();
    let after_close = content_start + end_rel + 3;

    let mut cleaned = String::with_capacity(raw_stdout.len());
    cleaned.push_str(raw_stdout[..start].trim_end());
    if !cleaned.is_empty() {
        cleaned.push_str("\n\n");
    }
    cleaned.push_str("> Skrip desain FigCraft tersimpan ke artefak sesi (`02_design.figcraft`).");
    let tail = raw_stdout[after_close..].trim_start();
    if !tail.is_empty() {
        cleaned.push_str("\n\n");
        cleaned.push_str(tail);
    }

    let payload = (!extracted.is_empty()).then_some(extracted);
    (cleaned, payload)
}

async fn run_figcraft_cmd(bin: &str, args: &[&str]) -> Result<String, String> {
    let mut cmd = tokio::process::Command::new(bin);
    cmd.args(args)
        .env("FIGCRAFT_NO_SYSTEM_FONTS", "1")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    crate::platform::hide_console_window_tokio(&mut cmd);

    let output = tokio::time::timeout(Duration::from_secs(RUN_TIMEOUT_SECS), cmd.output())
        .await
        .map_err(|_| format!("Eksekusi figcraft-cli melewati batas {RUN_TIMEOUT_SECS} detik."))?
        .map_err(|err| format!("Gagal menjalankan figcraft-cli: {err}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(format!(
            "figcraft-cli gagal ({}): {}",
            output.status,
            if stderr.is_empty() { "tanpa pesan" } else { &stderr }
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).to_string())
}

fn pick_newest_exported_file(dir: &Path, ext: &str) -> Option<PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?;
    let mut best: Option<(std::time::SystemTime, PathBuf)> = None;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        if path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case(ext))
            .unwrap_or(false)
        {
            let mtime = entry
                .metadata()
                .ok()
                .and_then(|m| m.modified().ok())
                .unwrap_or(std::time::UNIX_EPOCH);
            if best.as_ref().map(|(t, _)| mtime > *t).unwrap_or(true) {
                best = Some((mtime, path));
            }
        }
    }
    best.map(|(_, p)| p)
}

static EXPORT_TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Atomically exports an existing `02_design.figcraft` into `02_design_preview.svg` (or `.png`)
/// and updates `02_design_figcraft_summary.txt`, retaining the last valid preview on error (AC-6, AC-7).
pub async fn export_existing_figcraft(
    bin: &str,
    session_dir: &Path,
) -> Result<FigcraftArtifactsMeta, String> {
    let design_path = session_dir.join(FIGCRAFT_DESIGN_FILE);
    let meta = std::fs::metadata(&design_path)
        .map_err(|_| "File 02_design.figcraft tidak ditemukan di direktori sesi.".to_string())?;
    if meta.len() == 0 {
        return Err("File 02_design.figcraft kosong.".to_string());
    }
    if meta.len() > MAX_DESIGN_FILE_BYTES {
        return Err("File 02_design.figcraft melebihi batas ukuran 10 MB.".to_string());
    }

    let seq = EXPORT_TMP_SEQ.fetch_add(1, Ordering::SeqCst);
    let tmp_dir = session_dir.join(format!(".figcraft_export_tmp_{}_{}", std::process::id(), seq));
    std::fs::create_dir_all(&tmp_dir)
        .map_err(|err| format!("Gagal membuat folder sementara ekspor FigCraft: {err}"))?;

    let design_str = design_path.to_string_lossy().to_string();
    let tmp_dir_str = tmp_dir.to_string_lossy().to_string();
    let svg_target = session_dir.join(FIGCRAFT_PREVIEW_SVG);
    let png_target = session_dir.join(FIGCRAFT_PREVIEW_PNG);

    let export_result: Result<(), String> = async {
        // 1. Try whole-page single-file SVG export first (crisp, covers all frames/nodes on page)
        let tmp_svg_file = tmp_dir.join("preview.svg");
        let tmp_svg_str = tmp_svg_file.to_string_lossy().to_string();
        let svg_file_res = run_figcraft_cmd(
            bin,
            &[
                "--no-system-fonts",
                "export",
                &design_str,
                "-o",
                &tmp_svg_str,
                "--format",
                "svg",
            ],
        )
        .await;
        if svg_file_res.is_ok() {
            if let Ok(m) = std::fs::metadata(&tmp_svg_file) {
                if m.len() > 0 && m.len() <= MAX_SVG_PREVIEW_BYTES {
                    std::fs::rename(&tmp_svg_file, &svg_target)
                        .map_err(|err| format!("Gagal menyimpan 02_design_preview.svg: {err}"))?;
                    let _ = std::fs::remove_file(&png_target);
                    return Ok(());
                }
            }
        }

        // 2. Try folder SVG export (per top-level frame) if single-file export failed or was empty
        let svg_dir_res = run_figcraft_cmd(
            bin,
            &[
                "--no-system-fonts",
                "export",
                &design_str,
                "-o",
                &tmp_dir_str,
                "--format",
                "svg",
            ],
        )
        .await;
        if svg_dir_res.is_ok() {
            if let Some(exported) = pick_newest_exported_file(&tmp_dir, "svg") {
                if let Ok(m) = std::fs::metadata(&exported) {
                    if m.len() > 0 && m.len() <= MAX_SVG_PREVIEW_BYTES {
                        std::fs::rename(&exported, &svg_target)
                            .map_err(|err| format!("Gagal menyimpan 02_design_preview.svg: {err}"))?;
                        let _ = std::fs::remove_file(&png_target);
                        return Ok(());
                    }
                }
            }
        }

        // 3. Fallback to whole-page PNG via `render` (handles backgrounds & oversized SVGs cleanly)
        let tmp_png_file = tmp_dir.join("preview.png");
        let tmp_png_str = tmp_png_file.to_string_lossy().to_string();
        let render_res = run_figcraft_cmd(
            bin,
            &["--no-system-fonts", "render", &design_str, "-o", &tmp_png_str],
        )
        .await;
        if render_res.is_ok()
            && std::fs::metadata(&tmp_png_file)
                .map(|m| m.len() > 0)
                .unwrap_or(false)
        {
            std::fs::rename(&tmp_png_file, &png_target)
                .map_err(|err| format!("Gagal menyimpan 02_design_preview.png: {err}"))?;
            let _ = std::fs::remove_file(&svg_target);
            return Ok(());
        }

        // 4. Final fallback: folder PNG export
        let png_res = run_figcraft_cmd(
            bin,
            &[
                "--no-system-fonts",
                "export",
                &design_str,
                "-o",
                &tmp_dir_str,
                "--format",
                "png",
            ],
        )
        .await;
        if let Err(err) = png_res {
            return Err(svg_file_res
                .err()
                .or_else(|| render_res.err())
                .unwrap_or(err));
        }
        if let Some(exported) = pick_newest_exported_file(&tmp_dir, "png") {
            if std::fs::metadata(&exported).map(|m| m.len() > 0).unwrap_or(false) {
                std::fs::rename(&exported, &png_target)
                    .map_err(|err| format!("Gagal menyimpan 02_design_preview.png: {err}"))?;
                let _ = std::fs::remove_file(&svg_target);
                return Ok(());
            }
        }
        Err("figcraft-cli export tidak menghasilkan file pratinjau SVG atau PNG yang valid.".to_string())
    }
    .await;

    let _ = std::fs::remove_dir_all(&tmp_dir);
    export_result?;

    let summary = summarize_figcraft_file_sync(&design_path, None, MAX_FIGCRAFT_HANDOFF_CHARS);
    if !summary.is_empty() {
        let _ = std::fs::write(session_dir.join(FIGCRAFT_SUMMARY_FILE), summary);
    }

    Ok(load_figcraft_artifacts(session_dir).0)
}

/// Runs `figcraft-cli` deterministically to build `02_design.figcraft`, export SVG/PNG preview,
/// and cache a compact handoff summary (`02_design_figcraft_summary.txt`).
pub async fn run_and_export_figcraft(
    bin: &str,
    session_dir: &Path,
    script_json: &str,
) -> Result<FigcraftArtifactsMeta, String> {
    let _: Value = serde_json::from_str(script_json)
        .map_err(|err| format!("Blok figcraft-json tidak valid: {err}"))?;

    let tmp_script = session_dir.join(".figcraft_script.tmp.json");
    let design_out = session_dir.join(FIGCRAFT_DESIGN_FILE);
    let backup_path = session_dir.join(".figcraft_backup.tmp");
    let had_existing = design_out.is_file();
    if had_existing {
        let _ = std::fs::copy(&design_out, &backup_path);
    }
    std::fs::write(&tmp_script, script_json)
        .map_err(|err| format!("Failed to write temporary FigCraft script: {err}"))?;

    let tmp_str = tmp_script.to_string_lossy().to_string();
    let out_str = design_out.to_string_lossy().to_string();
    let run_res = run_figcraft_cmd(
        bin,
        &["--no-system-fonts", "run", &tmp_str, "--out", &out_str],
    )
    .await;
    let _ = std::fs::remove_file(&tmp_script);
    if let Err(err) = run_res {
        if had_existing && backup_path.is_file() {
            let _ = std::fs::rename(&backup_path, &design_out);
        }
        return Err(err);
    }
    let _ = std::fs::remove_file(&backup_path);

    let meta = std::fs::metadata(&design_out)
        .map_err(|_| "figcraft-cli tidak menghasilkan file 02_design.figcraft.".to_string())?;
    if meta.len() == 0 {
        return Err("File 02_design.figcraft yang dihasilkan kosong.".to_string());
    }
    if meta.len() > MAX_DESIGN_FILE_BYTES {
        return Err("File 02_design.figcraft melebihi batas ukuran 10 MB.".to_string());
    }

    // Export visual preview atomically; if export fails, still cache summary from script_json
    let _ = export_existing_figcraft(bin, session_dir).await;
    let summary =
        summarize_figcraft_file_sync(&design_out, Some(script_json), MAX_FIGCRAFT_HANDOFF_CHARS);
    if !summary.is_empty() {
        let _ = std::fs::write(session_dir.join(FIGCRAFT_SUMMARY_FILE), summary);
    }

    Ok(load_figcraft_artifacts(session_dir).0)
}

fn collect_names_from_json(val: &Value, names: &mut Vec<String>, limit: usize) {
    if names.len() >= limit {
        return;
    }
    match val {
        Value::Object(map) => {
            if let Some(name) = map.get("name").and_then(Value::as_str) {
                let clean = name.trim();
                if !clean.is_empty() && !names.iter().any(|n| n == clean) {
                    names.push(clean.to_string());
                }
            }
            for child in map.values() {
                collect_names_from_json(child, names, limit);
                if names.len() >= limit {
                    break;
                }
            }
        }
        Value::Array(arr) => {
            for child in arr {
                collect_names_from_json(child, names, limit);
                if names.len() >= limit {
                    break;
                }
            }
        }
        _ => {}
    }
}

/// Builds a compact, token-budgeted summary (<= `max_chars`) from a `.figcraft` file or script.
pub fn summarize_figcraft_file_sync(
    file_path: &Path,
    script_fallback: Option<&str>,
    max_chars: usize,
) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let file_name = file_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(FIGCRAFT_DESIGN_FILE);
    let size_bytes = std::fs::metadata(file_path).map(|m| m.len()).unwrap_or(0);

    let mut lines = vec![format!("Artefak FigCraft: {file_name} ({size_bytes} byte)")];

    let parsed_source = if size_bytes <= MAX_DESIGN_FILE_BYTES {
        std::fs::read_to_string(file_path)
            .ok()
            .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
    } else {
        None
    }
    .or_else(|| script_fallback.and_then(|s| serde_json::from_str::<Value>(s).ok()));

    if let Some(val) = parsed_source {
        let mut names = Vec::new();
        collect_names_from_json(&val, &mut names, 24);
        if !names.is_empty() {
            lines.push(format!("Frame/Node terdeteksi: {}", names.join(", ")));
        }
    }

    let joined = lines.join("\n");
    if joined.chars().count() <= max_chars {
        joined
    } else {
        let mut cut: String = joined.chars().take(max_chars.saturating_sub(18)).collect();
        cut.push_str("\n...[dipotong]");
        cut
    }
}

/// ponytail: 15-line stdlib base64 encoder for PNG data URI without adding the `base64` crate.
pub fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
        out.push(if chunk.len() > 1 { TABLE[((n >> 6) & 0x3f) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[(n & 0x3f) as usize] as char } else { '=' });
    }
    out
}

/// Inspects `.darkdev/squad/<slug>/` for FigCraft artifacts and optionally loads the visual preview.
pub fn load_figcraft_artifacts(
    session_dir: &Path,
) -> (FigcraftArtifactsMeta, Option<(String, String)>) {
    let has_design_file = session_dir.join(FIGCRAFT_DESIGN_FILE).is_file();
    let summary_ready = session_dir.join(FIGCRAFT_SUMMARY_FILE).is_file();

    let candidates: &[(&str, &str, u64, bool)] = &[
        (FIGCRAFT_PREVIEW_SVG, "image/svg+xml", MAX_SVG_PREVIEW_BYTES, false),
        (FIGCRAFT_PREVIEW_PNG, "image/png", MAX_PNG_PREVIEW_BYTES, true),
    ];

    for &(file_name, mime, max_bytes, as_base64) in candidates {
        let path = session_dir.join(file_name);
        let Ok(meta) = std::fs::metadata(&path) else {
            continue;
        };
        if !meta.is_file() || meta.len() == 0 {
            continue;
        }
        if meta.len() > max_bytes {
            return (
                FigcraftArtifactsMeta {
                    has_design_file,
                    preview_file: Some(file_name.to_string()),
                    preview_mime: Some(mime.to_string()),
                    preview_oversized: true,
                    summary_ready,
                },
                None,
            );
        }
        let loaded = if as_base64 {
            std::fs::read(&path)
                .ok()
                .map(|bytes| format!("data:{mime};base64,{}", encode_base64(&bytes)))
        } else {
            std::fs::read_to_string(&path).ok()
        };
        if let Some(content) = loaded {
            return (
                FigcraftArtifactsMeta {
                    has_design_file,
                    preview_file: Some(file_name.to_string()),
                    preview_mime: Some(mime.to_string()),
                    preview_oversized: false,
                    summary_ready,
                },
                Some((file_name.to_string(), content)),
            );
        }
    }

    (
        FigcraftArtifactsMeta {
            has_design_file,
            preview_file: None,
            preview_mime: None,
            preview_oversized: false,
            summary_ready,
        },
        None,
    )
}

static LAST_OPENED_FIGCRAFT: OnceLock<Mutex<Option<PathBuf>>> = OnceLock::new();

fn last_opened_figcraft() -> &'static Mutex<Option<PathBuf>> {
    LAST_OPENED_FIGCRAFT.get_or_init(|| Mutex::new(None))
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn strip_windows_verbatim_prefix(path: &Path) -> PathBuf {
    let raw = path.to_string_lossy();
    if let Some(stripped) = raw.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{stripped}"));
    }
    if let Some(stripped) = raw.strip_prefix(r"\\?\") {
        return PathBuf::from(stripped);
    }
    path.to_path_buf()
}

/// Validates that a `.figcraft` artifact resides inside `workspace` (no symlink escape)
/// and opens it using the OS native handler without shell interpolation (AC-7),
/// reusing any running FigCraft instance instead of spawning duplicate windows.
pub fn open_figcraft_with_os(workspace: &Path, rel_path: &str) -> Result<(), String> {
    let resolved = crate::agent::resolve_workspace_path(workspace, rel_path)?;
    let canonical_ws = std::fs::canonicalize(workspace)
        .map_err(|err| format!("Workspace not accessible: {err}"))?;
    let canonical_target = std::fs::canonicalize(&resolved)
        .map_err(|_| "File 02_design.figcraft not found in this session.".to_string())?;
    if !canonical_target.starts_with(&canonical_ws) {
        return Err("Access denied: .figcraft file points outside workspace.".to_string());
    }
    if !canonical_target.is_file() {
        return Err("File 02_design.figcraft not found in this session.".to_string());
    }
    let is_figcraft = canonical_target
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("figcraft"))
        .unwrap_or(false);
    if !is_figcraft {
        return Err("Only .figcraft files can be opened.".to_string());
    }

    let same_as_last = last_opened_figcraft()
        .lock()
        .ok()
        .and_then(|g| g.clone())
        .is_some_and(|prev| prev == canonical_target);

    #[cfg(target_os = "macos")]
    {
        let mut candidates = vec![
            PathBuf::from("/Applications/FigCraft.app"),
            PathBuf::from("/Applications/FigCraft Nightly.app"),
        ];
        if let Some(home) = std::env::var_os("HOME") {
            let user_apps = PathBuf::from(home).join("Applications");
            candidates.push(user_apps.join("FigCraft.app"));
            candidates.push(user_apps.join("FigCraft Nightly.app"));
        }

        let target_str = canonical_target.to_string_lossy().to_string();
        let figcraft_running = std::process::Command::new("pgrep")
            .args(["-i", "-f", "FigCraft"])
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        let already_open_with_target = figcraft_running
            && (same_as_last
                || std::process::Command::new("pgrep")
                    .args(["-f", &target_str])
                    .output()
                    .map(|o| o.status.success())
                    .unwrap_or(false));

        let mut cmd = std::process::Command::new("open");
        if let Some(app_bundle) = candidates.into_iter().find(|p| p.exists()) {
            if already_open_with_target {
                // Focus the existing FigCraft window instead of spawning a duplicate instance
                cmd.arg("-a").arg(app_bundle);
            } else if figcraft_running {
                // Reuse the running FigCraft instance for the requested file (no `-n`)
                cmd.arg("-a").arg(app_bundle).arg(&canonical_target);
            } else {
                // Cold launch: pass file via --args without `-n`
                cmd.arg("-a")
                    .arg(app_bundle)
                    .arg("--args")
                    .arg(&canonical_target);
            }
        } else {
            cmd.arg(&canonical_target);
        }

        let output = cmd
            .output()
            .map_err(|err| format!("Failed to open .figcraft file on macOS: {err}"))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            return Err(format!(
                "Failed to open .figcraft file on macOS: {}",
                if stderr.is_empty() {
                    format!("exit status {}", output.status)
                } else {
                    stderr
                }
            ));
        }
        if let Ok(mut guard) = last_opened_figcraft().lock() {
            *guard = Some(canonical_target);
        }
        Ok(())
    }

    #[cfg(target_os = "windows")]
    {
        let _ = same_as_last;
        let clean_target = strip_windows_verbatim_prefix(&canonical_target);
        // Avoid `cmd /C start` shell interpolation; invoke rundll32 FileProtocolHandler directly
        // with a standard drive path (without `\\?\` verbatim prefix).
        let mut cmd = std::process::Command::new("rundll32");
        cmd.arg("url.dll,FileProtocolHandler").arg(&clean_target);
        crate::platform::hide_console_window(&mut cmd)
            .spawn()
            .map_err(|err| format!("Failed to open .figcraft file on Windows: {err}"))?;
        if let Ok(mut guard) = last_opened_figcraft().lock() {
            *guard = Some(canonical_target);
        }
        Ok(())
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = same_as_last;
        std::process::Command::new("xdg-open")
            .arg(&canonical_target)
            .spawn()
            .map_err(|err| format!("Failed to open .figcraft file on Linux: {err}"))?;
        if let Ok(mut guard) = last_opened_figcraft().lock() {
            *guard = Some(canonical_target);
        }
        Ok(())
    }
}

fn design_file_signature(session_dir: &Path) -> Option<(u64, u128)> {
    let meta = std::fs::metadata(session_dir.join(FIGCRAFT_DESIGN_FILE)).ok()?;
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    Some((meta.len(), mtime))
}

/// Manages per-window FigCraft Live Sync polling tasks (250ms poll, 500ms debounce, single-flight coalescing).
// ponytail: lightweight 250ms metadata polling via tokio::time::interval instead of adding `notify` crate
pub struct FigcraftWatchManager {
    tasks: Mutex<HashMap<String, tauri::async_runtime::JoinHandle<()>>>,
}

pub type SharedFigcraftWatchManager = Arc<FigcraftWatchManager>;

pub fn new_shared_figcraft_watch_manager() -> SharedFigcraftWatchManager {
    Arc::new(FigcraftWatchManager {
        tasks: Mutex::new(HashMap::new()),
    })
}

impl FigcraftWatchManager {
    pub fn start(
        &self,
        app: AppHandle,
        window_label: String,
        slug: String,
        session_dir: PathBuf,
        bin: String,
    ) {
        self.stop(&window_label);
        let label_for_task = window_label.clone();
        let handle = tauri::async_runtime::spawn(async move {
            let mut last_exported_sig = design_file_signature(&session_dir);
            let mut pending_sig: Option<Option<(u64, u128)>> = None;
            let mut stable_ticks: u8 = 0;

            let mut ticker = tokio::time::interval(Duration::from_millis(250));
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            ticker.tick().await;

            loop {
                ticker.tick().await;
                let current_sig = design_file_signature(&session_dir);
                if current_sig == last_exported_sig || current_sig.is_none() {
                    pending_sig = None;
                    stable_ticks = 0;
                    continue;
                }

                // 500ms debounce (2 consecutive 250ms ticks with same signature)
                if pending_sig.as_ref() != Some(&current_sig) {
                    pending_sig = Some(current_sig);
                    stable_ticks = 1;
                    continue;
                }
                stable_ticks = stable_ticks.saturating_add(1);
                if stable_ticks < 2 {
                    continue;
                }

                // Single-flight coalescing: run export and re-check signature right after
                loop {
                    let target_sig = design_file_signature(&session_dir);
                    last_exported_sig = target_sig;
                    pending_sig = None;
                    stable_ticks = 0;

                    let _ = app.emit_to(
                        &label_for_task,
                        EVENT_SQUAD_FIGCRAFT_UPDATED,
                        FigcraftLiveEventPayload {
                            slug: slug.clone(),
                            status: "exporting".to_string(),
                            artifacts: None,
                            preview_file: None,
                            preview_content: None,
                            error: None,
                            updated_at_ms: now_ms(),
                        },
                    );

                    match export_existing_figcraft(&bin, &session_dir).await {
                        Ok(_) => {
                            let (meta, preview) = load_figcraft_artifacts(&session_dir);
                            let (preview_file, preview_content) = match preview {
                                Some((f, c)) => (Some(f), Some(c)),
                                None => (meta.preview_file.clone(), None),
                            };
                            let _ = app.emit_to(
                                &label_for_task,
                                EVENT_SQUAD_FIGCRAFT_UPDATED,
                                FigcraftLiveEventPayload {
                                    slug: slug.clone(),
                                    status: "ready".to_string(),
                                    artifacts: Some(meta),
                                    preview_file,
                                    preview_content,
                                    error: None,
                                    updated_at_ms: now_ms(),
                                },
                            );
                        }
                        Err(err) => {
                            let _ = app.emit_to(
                                &label_for_task,
                                EVENT_SQUAD_FIGCRAFT_UPDATED,
                                FigcraftLiveEventPayload {
                                    slug: slug.clone(),
                                    status: "error".to_string(),
                                    artifacts: None,
                                    preview_file: None,
                                    preview_content: None,
                                    error: Some(err),
                                    updated_at_ms: now_ms(),
                                },
                            );
                        }
                    }

                    // If file changed again while exporting, coalesce 1 more export pass
                    let after_sig = design_file_signature(&session_dir);
                    if after_sig.is_none() || after_sig == last_exported_sig {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(400)).await;
                }
            }
        });

        if let Ok(mut map) = self.tasks.lock() {
            map.insert(window_label, handle);
        }
    }

    pub fn stop(&self, window_label: &str) {
        if let Ok(mut map) = self.tasks.lock() {
            if let Some(handle) = map.remove(window_label) {
                handle.abort();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_COUNTER: AtomicU64 = AtomicU64::new(0);

    fn make_temp_dir(label: &str) -> PathBuf {
        let id = TEST_COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "darkdev_figcraft_test_{label}_{}_{}",
            std::process::id(),
            id
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp test dir");
        dir
    }

    #[tokio::test]
    async fn detect_figcraft_missing_custom_binary_returns_unavailable_status() {
        let status = detect_figcraft(Some("/nonexistent/path/to/figcraft-cli")).await;
        assert!(!status.available);
        assert_eq!(status.install_url, FIGCRAFT_INSTALL_URL);
        assert!(status.detail.contains("storytold/figcraft"));
    }

    #[test]
    fn validates_custom_bin_and_blocks_design_ref_path_traversal() {
        let ws = make_temp_dir("paths");
        assert!(validate_custom_bin_path("bad\npath").is_err());
        assert!(validate_custom_bin_path(ws.to_str().unwrap()).is_err());

        // URLs & plain text are accepted as non-.figcraft refs
        assert_eq!(
            validate_design_ref_path(&ws, "https://figma.com/file/abc").unwrap(),
            None
        );

        // Traversal .figcraft path is rejected
        assert!(validate_design_ref_path(&ws, "../outside.figcraft").is_err());

        // Valid workspace-relative .figcraft path is accepted
        let local_ref = ws.join("design/app.figcraft");
        std::fs::create_dir_all(local_ref.parent().unwrap()).unwrap();
        std::fs::write(&local_ref, "{}").unwrap();
        assert!(validate_design_ref_path(&ws, "design/app.figcraft")
            .unwrap()
            .is_some());

        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn extracts_figcraft_json_block_and_cleans_markdown() {
        let raw = "# Spec\n\n```figcraft-json\n[{\"op\":\"create_frame\",\"name\":\"Hero\"}]\n```\n\nSelesai.";
        let (cleaned, extracted) = extract_figcraft_json_block(raw);
        assert_eq!(
            extracted.as_deref(),
            Some("[{\"op\":\"create_frame\",\"name\":\"Hero\"}]")
        );
        assert!(!cleaned.contains("figcraft-json"));
        assert!(cleaned.contains("02_design.figcraft"));
        assert!(cleaned.contains("Selesai."));
    }

    #[test]
    fn loads_figcraft_artifacts_respects_size_limits_and_caps_handoff_summary() {
        let dir = make_temp_dir("artifacts");
        std::fs::write(
            dir.join(FIGCRAFT_DESIGN_FILE),
            r#"{"frames":[{"name":"Dashboard"},{"name":"Toolbar"}]}"#,
        )
        .unwrap();
        std::fs::write(dir.join(FIGCRAFT_PREVIEW_SVG), "<svg><rect/></svg>").unwrap();

        let (meta, preview) = load_figcraft_artifacts(&dir);
        assert!(meta.has_design_file);
        assert_eq!(meta.preview_file.as_deref(), Some(FIGCRAFT_PREVIEW_SVG));
        assert_eq!(meta.preview_mime.as_deref(), Some("image/svg+xml"));
        assert!(!meta.preview_oversized);
        assert_eq!(
            preview,
            Some((FIGCRAFT_PREVIEW_SVG.to_string(), "<svg><rect/></svg>".to_string()))
        );

        // Oversized SVG must NOT be loaded into memory
        let huge_svg = vec![b'a'; (MAX_SVG_PREVIEW_BYTES as usize) + 64];
        std::fs::write(dir.join(FIGCRAFT_PREVIEW_SVG), huge_svg).unwrap();
        let (meta_big, preview_big) = load_figcraft_artifacts(&dir);
        assert!(meta_big.preview_oversized);
        assert!(preview_big.is_none());

        // Summary stays capped
        let summary = summarize_figcraft_file_sync(&dir.join(FIGCRAFT_DESIGN_FILE), None, 60);
        assert!(summary.chars().count() <= 60);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn encodes_base64_cleanly() {
        assert_eq!(encode_base64(b""), "");
        assert_eq!(encode_base64(b"f"), "Zg==");
        assert_eq!(encode_base64(b"fo"), "Zm8=");
        assert_eq!(encode_base64(b"foo"), "Zm9v");
        assert_eq!(encode_base64(b"darkdev"), "ZGFya2Rldg==");
    }

    #[cfg(unix)]
    #[test]
    fn open_figcraft_rejects_symlink_escape_and_non_figcraft_target() {
        let ws = make_temp_dir("open_ws");
        let outside = make_temp_dir("open_outside");
        let outside_fc = outside.join("secret.figcraft");
        std::fs::write(&outside_fc, "{}").unwrap();
        let session_dir = ws.join(".darkdev/squad/demo");
        std::fs::create_dir_all(&session_dir).unwrap();
        std::os::unix::fs::symlink(&outside_fc, session_dir.join(FIGCRAFT_DESIGN_FILE)).unwrap();

        assert!(open_figcraft_with_os(&ws, ".darkdev/squad/demo/02_design.figcraft").is_err());

        let _ = std::fs::remove_dir_all(&ws);
        let _ = std::fs::remove_dir_all(&outside);
    }

    #[test]
    fn validates_loopback_urls_strictly() {
        assert_eq!(
            validate_figcraft_loopback_url("http://127.0.0.1:4321").unwrap(),
            "http://127.0.0.1:4321"
        );
        assert_eq!(
            validate_figcraft_loopback_url("http://localhost:8080/preview").unwrap(),
            "http://localhost:8080/preview"
        );
        for bad in [
            "https://localhost:4321",
            "http://192.168.1.5:4321",
            "http://example.com:80",
            "http://localhost",
            "http://127.0.0.1:0",
            "http://localhost@evil.com:80",
            "file:///etc/passwd",
            "javascript:alert(1)",
        ] {
            assert!(
                validate_figcraft_loopback_url(bad).is_err(),
                "Expected '{bad}' to be rejected"
            );
        }
    }

    #[tokio::test]
    async fn export_existing_figcraft_retains_last_valid_preview_on_failure() {
        let dir = make_temp_dir("atomic_retain");
        std::fs::write(dir.join(FIGCRAFT_DESIGN_FILE), r#"{"frames":[]}"#).unwrap();
        std::fs::write(dir.join(FIGCRAFT_PREVIEW_SVG), "<svg>last-valid</svg>").unwrap();

        let err = export_existing_figcraft("/nonexistent/figcraft-cli-xyz", &dir).await;
        assert!(err.is_err());

        // Last valid preview must remain intact (AC-7)
        let kept = std::fs::read_to_string(dir.join(FIGCRAFT_PREVIEW_SVG)).unwrap();
        assert_eq!(kept, "<svg>last-valid</svg>");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn end_to_end_detect_run_reexport_and_load_with_installed_cli() {
        let status = detect_figcraft(None).await;
        if !status.available {
            return;
        }
        let bin = status.binary_path.expect("resolved binary path");
        let dir = make_temp_dir("e2e_cli");
        let script = r##"[
            {
                "command": "node.create",
                "params": {
                    "type": "frame",
                    "name": "Dashboard",
                    "x": 0, "y": 0, "width": 640, "height": 400,
                    "props": {"fill": "#0f172a"},
                    "children": [
                        {"type": "text", "name": "Heading", "x": 24, "y": 24, "text": "DarkDev Live Sync", "props": {"fill": "#f8fafc"}}
                    ]
                }
            }
        ]"##;

        let meta = run_and_export_figcraft(&bin, &dir, script)
            .await
            .expect("run_and_export_figcraft should succeed");
        assert!(meta.has_design_file);
        assert!(meta.preview_file.is_some());
        assert!(meta.summary_ready);

        // Re-export existing .figcraft (same codepath as Ekspor Ulang & Live Sync)
        let reexported = export_existing_figcraft(&bin, &dir)
            .await
            .expect("export_existing_figcraft should succeed");
        assert!(reexported.has_design_file);
        assert!(reexported.preview_file.is_some());

        let (loaded_meta, loaded_preview) = load_figcraft_artifacts(&dir);
        assert!(loaded_meta.has_design_file);
        let (fname, content) = loaded_preview.expect("preview content loaded");
        assert!(fname.ends_with(".svg") || fname.ends_with(".png"));
        assert!(!content.is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn strip_windows_verbatim_prefix_handles_drive_and_unc_paths() {
        assert_eq!(
            strip_windows_verbatim_prefix(Path::new(r"\\?\C:\Users\dev\02_design.figcraft")),
            PathBuf::from(r"C:\Users\dev\02_design.figcraft")
        );
        assert_eq!(
            strip_windows_verbatim_prefix(Path::new(r"\\?\UNC\server\share\design.figcraft")),
            PathBuf::from(r"\\server\share\design.figcraft")
        );
        assert_eq!(
            strip_windows_verbatim_prefix(Path::new("/Users/dev/02_design.figcraft")),
            PathBuf::from("/Users/dev/02_design.figcraft")
        );
    }
}
