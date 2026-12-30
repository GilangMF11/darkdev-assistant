use crate::state::EVENT_POSTMAN_UPDATED;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter};

pub const MAX_SCAN_DEPTH: usize = 3;
pub const MAX_FILE_BYTES: u64 = 5 * 1024 * 1024;
pub const MAX_REQUEST_BODY_PREVIEW_CHARS: usize = 8_000;
pub const REDACTED_PLACEHOLDER: &str = "[REDACTED]";

const SENSITIVE_SEGMENTS: &[&str] = &[
    "token",
    "tokens",
    "secret",
    "secrets",
    "password",
    "passwd",
    "pwd",
    "apikey",
    "authorization",
    "auth",
    "cookie",
    "cookies",
    "bearer",
    "credential",
    "credentials",
];

const SENSITIVE_PAIRS: &[(&str, &str)] = &[
    ("api", "key"),
    ("private", "key"),
    ("client", "secret"),
    ("access", "key"),
];

const SAFE_EXACT_KEYS: &[&str] = &[
    "max_tokens",
    "total_tokens",
    "prompt_tokens",
    "completion_tokens",
    "output_tokens",
    "input_tokens",
    "pagination_token",
    "page_token",
    "next_page_token",
    "prev_page_token",
    "cursor_token",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PostmanConnectionStatus {
    Unlinked,
    Missing,
    Empty,
    Ready,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PostmanKeyValue {
    pub key: String,
    pub value: String,
    pub disabled: bool,
    pub redacted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PostmanBodySummary {
    pub mode: String,
    pub language: Option<String>,
    pub raw: Option<String>,
    pub fields: Vec<PostmanKeyValue>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PostmanAuthSummary {
    pub auth_type: String,
    pub inherited: bool,
    pub details: Vec<PostmanKeyValue>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PostmanRequestItem {
    pub id: String,
    pub name: String,
    pub method: String,
    pub url: String,
    pub query_params: Vec<PostmanKeyValue>,
    pub headers: Vec<PostmanKeyValue>,
    pub body: PostmanBodySummary,
    pub source_rel_path: String,
    #[serde(default)]
    pub path_variables: Vec<PostmanKeyValue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth: Option<PostmanAuthSummary>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PostmanFolderNode {
    pub name: String,
    pub folders: Vec<PostmanFolderNode>,
    pub requests: Vec<PostmanRequestItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PostmanCollection {
    pub name: String,
    pub source_rel_path: String,
    pub folders: Vec<PostmanFolderNode>,
    pub requests: Vec<PostmanRequestItem>,
    pub request_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PostmanEnvironmentVar {
    pub key: String,
    pub value: String,
    pub enabled: bool,
    pub var_type: String,
    pub redacted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PostmanEnvironment {
    pub name: String,
    pub source_rel_path: String,
    pub values: Vec<PostmanEnvironmentVar>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PostmanFileIssue {
    pub source_rel_path: String,
    pub reason: String,
    pub can_open_in_editor: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PostmanWorkspaceData {
    pub workspace_root: String,
    pub linked_folder: Option<String>,
    pub status: PostmanConnectionStatus,
    pub error_message: Option<String>,
    pub collections: Vec<PostmanCollection>,
    pub environments: Vec<PostmanEnvironment>,
    pub issues: Vec<PostmanFileIssue>,
    pub scanned_at_ms: u64,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn unlinked_workspace_data(workspace_root: &str) -> PostmanWorkspaceData {
    PostmanWorkspaceData {
        workspace_root: workspace_root.to_string(),
        linked_folder: None,
        status: PostmanConnectionStatus::Unlinked,
        error_message: None,
        collections: Vec::new(),
        environments: Vec::new(),
        issues: Vec::new(),
        scanned_at_ms: now_ms(),
    }
}

fn missing_workspace_data(
    workspace_root: &str,
    linked_folder: &str,
    error_message: String,
) -> PostmanWorkspaceData {
    PostmanWorkspaceData {
        workspace_root: workspace_root.to_string(),
        linked_folder: Some(linked_folder.to_string()),
        status: PostmanConnectionStatus::Missing,
        error_message: Some(error_message),
        collections: Vec::new(),
        environments: Vec::new(),
        issues: Vec::new(),
        scanned_at_ms: now_ms(),
    }
}

fn tokenize_key_segments(key: &str) -> Vec<String> {
    let mut segments = Vec::new();
    let mut current = String::new();
    let chars: Vec<char> = key.chars().collect();
    for (idx, &ch) in chars.iter().enumerate() {
        if !ch.is_ascii_alphanumeric() {
            if !current.is_empty() {
                segments.push(std::mem::take(&mut current));
            }
            continue;
        }
        let prev_is_lower = idx > 0 && chars[idx - 1].is_ascii_lowercase();
        let next_is_lower = idx + 1 < chars.len() && chars[idx + 1].is_ascii_lowercase();
        let prev_is_upper = idx > 0 && chars[idx - 1].is_ascii_uppercase();
        if ch.is_ascii_uppercase() && !current.is_empty() && (prev_is_lower || (prev_is_upper && next_is_lower)) {
            segments.push(std::mem::take(&mut current));
        }
        current.push(ch.to_ascii_lowercase());
    }
    if !current.is_empty() {
        segments.push(current);
    }
    segments
}

pub fn is_sensitive_key(key: &str) -> bool {
    let segments = tokenize_key_segments(key);
    if segments.is_empty() {
        return false;
    }
    let snake = segments.join("_");
    if SAFE_EXACT_KEYS.iter().any(|safe| *safe == snake) {
        return false;
    }
    if segments
        .iter()
        .any(|seg| SENSITIVE_SEGMENTS.iter().any(|kw| seg == kw))
    {
        return true;
    }
    segments.windows(2).any(|pair| {
        SENSITIVE_PAIRS
            .iter()
            .any(|(a, b)| pair[0] == *a && pair[1] == *b)
    })
}

fn is_sensitive_value(value: &str) -> bool {
    value.trim_start().to_ascii_lowercase().starts_with("bearer ")
}

fn redact_if_needed(key: &str, raw_value: &str, force_secret: bool) -> (String, bool) {
    if force_secret || is_sensitive_key(key) || is_sensitive_value(raw_value) {
        (REDACTED_PLACEHOLDER.to_string(), true)
    } else {
        (raw_value.to_string(), false)
    }
}

fn is_collection_filename(name: &str) -> bool {
    name.to_ascii_lowercase().ends_with(".postman_collection.json")
}

fn is_environment_filename(name: &str) -> bool {
    name.to_ascii_lowercase().ends_with(".postman_environment.json")
}

fn is_allowed_postman_filename(name: &str) -> bool {
    is_collection_filename(name) || is_environment_filename(name)
}

fn normalize_rel_path(path: &Path) -> String {
    path.components()
        .filter_map(|c| match c {
            Component::Normal(os) => Some(os.to_string_lossy().to_string()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// Validates and normalizes a user-supplied folder path (expanding leading `~`).
pub fn validate_postman_folder(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Path folder Postman tidak boleh kosong.".to_string());
    }

    let expanded: PathBuf =
        if trimmed == "~" || trimmed.starts_with("~/") || trimmed.starts_with("~\\") {
            let home = std::env::var("HOME")
                .or_else(|_| std::env::var("USERPROFILE"))
                .map_err(|_| {
                    "Gagal membaca direktori home pengguna untuk ekspansi '~'.".to_string()
                })?;
            if trimmed == "~" {
                PathBuf::from(home)
            } else {
                PathBuf::from(home).join(&trimmed[2..])
            }
        } else {
            PathBuf::from(trimmed)
        };

    if !expanded.exists() {
        return Err(format!("Folder Postman tidak ditemukan: {}", expanded.display()));
    }
    if !expanded.is_dir() {
        return Err(format!("Path bukan folder direktori: {}", expanded.display()));
    }
    std::fs::read_dir(&expanded).map_err(|err| {
        format!(
            "Tidak dapat membaca folder Postman '{}' (periksa izin akses OS): {err}",
            expanded.display()
        )
    })?;

    let canonical = std::fs::canonicalize(&expanded)
        .map_err(|err| format!("Folder Postman tidak dapat diakses: {err}"))?;
    Ok(crate::platform::normalize_workspace_key(
        &canonical.to_string_lossy(),
    ))
}

#[derive(Clone, Copy)]
enum PostmanFileKind {
    Collection,
    Environment,
}

struct DiscoveredFile {
    abs_path: PathBuf,
    rel_path: String,
    kind: PostmanFileKind,
}

fn collect_postman_files(
    canonical_root: &Path,
    current_dir: &Path,
    depth: usize,
    out: &mut Vec<DiscoveredFile>,
) {
    // ponytail: manual std::fs::read_dir recursion capped at MAX_SCAN_DEPTH without walkdir crate
    let entries = match std::fs::read_dir(current_dir) {
        Ok(rd) => rd,
        Err(_) => return,
    };

    let mut sorted_paths: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|entry| entry.path()))
        .collect();
    sorted_paths.sort();

    for entry_path in sorted_paths {
        let Some(file_name) = entry_path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if file_name.starts_with('.') || file_name == "node_modules" {
            continue;
        }

        let meta = match std::fs::symlink_metadata(&entry_path) {
            Ok(m) => m,
            Err(_) => continue,
        };

        // AC-10: Reject symlinks pointing outside root or to non-Postman targets.
        let (effective_path, is_dir, is_file) = if meta.file_type().is_symlink() {
            let Ok(canonical_target) = std::fs::canonicalize(&entry_path) else {
                continue;
            };
            if !canonical_target.starts_with(canonical_root) {
                continue;
            }
            let Ok(target_meta) = std::fs::metadata(&canonical_target) else {
                continue;
            };
            if target_meta.is_file() {
                let target_name = canonical_target
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or_default();
                if !is_allowed_postman_filename(target_name) {
                    continue;
                }
            }
            (canonical_target, target_meta.is_dir(), target_meta.is_file())
        } else {
            (entry_path.clone(), meta.is_dir(), meta.is_file())
        };

        if is_dir {
            if depth < MAX_SCAN_DEPTH {
                collect_postman_files(canonical_root, &effective_path, depth + 1, out);
            }
            continue;
        }

        if !is_file {
            continue;
        }

        let kind = if is_collection_filename(file_name) {
            PostmanFileKind::Collection
        } else if is_environment_filename(file_name) {
            PostmanFileKind::Environment
        } else {
            continue;
        };

        let rel = entry_path
            .strip_prefix(canonical_root)
            .ok()
            .map(normalize_rel_path)
            .unwrap_or_else(|| file_name.to_string());

        out.push(DiscoveredFile {
            abs_path: effective_path,
            rel_path: rel,
            kind,
        });
    }
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    let mut iter = text.char_indices();
    if let Some((byte_idx, _)) = iter.nth(max_chars) {
        format!(
            "{}\n... [dipotong pada batas {} karakter]",
            &text[..byte_idx],
            max_chars
        )
    } else {
        text.to_string()
    }
}

fn value_as_string(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        _ => String::new(),
    }
}

fn parse_kv_array(val: Option<&Value>) -> Vec<PostmanKeyValue> {
    let Some(arr) = val.and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    arr.iter()
        .filter_map(|item| {
            let obj = item.as_object()?;
            let key = value_as_string(obj.get("key"));
            if key.is_empty() {
                return None;
            }
            let raw_val = value_as_string(obj.get("value"));
            let disabled = obj
                .get("disabled")
                .and_then(|d| d.as_bool())
                .unwrap_or(false);
            let (value, redacted) = redact_if_needed(&key, &raw_val, false);
            Some(PostmanKeyValue {
                key,
                value,
                disabled,
                redacted,
            })
        })
        .collect()
}

/// Sanitizes sensitive query parameters inside a URL string and returns extracted query items.
fn sanitize_url_and_extract_query(raw_url: &str) -> (String, Vec<PostmanKeyValue>) {
    let trimmed = raw_url.trim();
    let (without_frag, fragment) = match trimmed.split_once('#') {
        Some((before, frag)) => (before, Some(frag)),
        None => (trimmed, None),
    };
    let Some((base, query_str)) = without_frag.split_once('?') else {
        return (trimmed.to_string(), Vec::new());
    };

    let mut sanitized_pairs = Vec::new();
    let mut extracted = Vec::new();

    for part in query_str.split('&') {
        if part.is_empty() {
            continue;
        }
        match part.split_once('=') {
            Some((k, v)) => {
                let (safe_val, redacted) = redact_if_needed(k, v, false);
                sanitized_pairs.push(format!("{k}={safe_val}"));
                if !k.is_empty() {
                    extracted.push(PostmanKeyValue {
                        key: k.to_string(),
                        value: safe_val,
                        disabled: false,
                        redacted,
                    });
                }
            }
            None => {
                sanitized_pairs.push(part.to_string());
                extracted.push(PostmanKeyValue {
                    key: part.to_string(),
                    value: String::new(),
                    disabled: false,
                    redacted: false,
                });
            }
        }
    }

    let mut out = if sanitized_pairs.is_empty() {
        base.to_string()
    } else {
        format!("{base}?{}", sanitized_pairs.join("&"))
    };
    if let Some(frag) = fragment {
        out.push('#');
        out.push_str(frag);
    }
    (out, extracted)
}

fn extract_description(val: Option<&Value>) -> Option<String> {
    let text = match val? {
        Value::String(s) => s.trim().to_string(),
        Value::Object(map) => map
            .get("content")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or_default()
            .to_string(),
        _ => String::new(),
    };
    (!text.is_empty()).then(|| truncate_chars(&text, 600))
}

fn parse_auth(auth_val: Option<&Value>, inherited: bool) -> Option<PostmanAuthSummary> {
    let obj = auth_val?.as_object()?;
    let auth_type = obj
        .get("type")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())?;
    if auth_type == "noauth" {
        return Some(PostmanAuthSummary {
            auth_type,
            inherited,
            details: Vec::new(),
        });
    }
    let mut details = Vec::new();
    if let Some(entries) = obj.get(&auth_type).and_then(Value::as_array) {
        for entry in entries {
            let Some(eobj) = entry.as_object() else {
                continue;
            };
            let key = value_as_string(eobj.get("key"));
            if key.is_empty() {
                continue;
            }
            let raw_val = value_as_string(eobj.get("value"));
            // Metadata fields like `in` ("header"/"query") or `key` name for apikey stay visible;
            // all actual credential values are always redacted.
            let is_non_secret_meta =
                auth_type == "apikey" && matches!(key.as_str(), "key" | "in");
            let (value, redacted) = if is_non_secret_meta {
                (raw_val, false)
            } else {
                (REDACTED_PLACEHOLDER.to_string(), true)
            };
            details.push(PostmanKeyValue {
                key,
                value,
                disabled: false,
                redacted,
            });
        }
    }
    Some(PostmanAuthSummary {
        auth_type,
        inherited,
        details,
    })
}

fn parse_url_and_query(
    url_val: Option<&Value>,
) -> (String, Vec<PostmanKeyValue>, Vec<PostmanKeyValue>) {
    let Some(val) = url_val else {
        return (String::new(), Vec::new(), Vec::new());
    };

    if let Some(raw_str) = val.as_str() {
        let (url, query) = sanitize_url_and_extract_query(raw_str);
        return (url, query, Vec::new());
    }

    let Some(obj) = val.as_object() else {
        return (String::new(), Vec::new(), Vec::new());
    };

    let mut query_params = parse_kv_array(obj.get("query"));
    let path_variables = parse_kv_array(obj.get("variable"));

    if let Some(raw) = obj.get("raw").and_then(|r| r.as_str()) {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            let (sanitized_url, extracted) = sanitize_url_and_extract_query(trimmed);
            if query_params.is_empty() && !extracted.is_empty() {
                query_params = extracted;
            }
            return (sanitized_url, query_params, path_variables);
        }
    }

    let protocol = obj
        .get("protocol")
        .and_then(|p| p.as_str())
        .map(|p| format!("{p}://"))
        .unwrap_or_default();

    let host = match obj.get("host") {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(arr)) => arr
            .iter()
            .filter_map(|v| v.as_str())
            .collect::<Vec<_>>()
            .join("."),
        _ => String::new(),
    };

    let port = obj
        .get("port")
        .and_then(|p| p.as_str())
        .filter(|p| !p.is_empty())
        .map(|p| format!(":{p}"))
        .unwrap_or_default();

    let path = match obj.get("path") {
        Some(Value::String(s)) => s.trim_start_matches('/').to_string(),
        Some(Value::Array(arr)) => arr
            .iter()
            .filter_map(|v| v.as_str())
            .collect::<Vec<_>>()
            .join("/"),
        _ => String::new(),
    };

    let mut assembled = format!("{protocol}{host}{port}");
    if !path.is_empty() {
        if !assembled.is_empty() && !assembled.ends_with('/') {
            assembled.push('/');
        }
        assembled.push_str(&path);
    }

    let (sanitized_url, extracted) = sanitize_url_and_extract_query(&assembled);
    if query_params.is_empty() && !extracted.is_empty() {
        query_params = extracted;
    }
    (sanitized_url, query_params, path_variables)
}

fn redact_json_value(val: &mut Value) {
    match val {
        Value::Object(map) => {
            for (key, entry) in map.iter_mut() {
                match entry {
                    Value::Object(_) | Value::Array(_) => redact_json_value(entry),
                    Value::String(s) => {
                        if is_sensitive_key(key) || is_sensitive_value(s) {
                            *s = REDACTED_PLACEHOLDER.to_string();
                        }
                    }
                    Value::Number(_) | Value::Bool(_) => {
                        if is_sensitive_key(key) {
                            *entry = Value::String(REDACTED_PLACEHOLDER.to_string());
                        }
                    }
                    Value::Null => {}
                }
            }
        }
        Value::Array(arr) => {
            for item in arr.iter_mut() {
                match item {
                    Value::String(s) if is_sensitive_value(s) => {
                        *s = REDACTED_PLACEHOLDER.to_string();
                    }
                    _ => redact_json_value(item),
                }
            }
        }
        _ => {}
    }
}

fn redact_bearer_tokens_in_text(text: &str) -> String {
    // ponytail: simple case-insensitive Bearer token scrubber without regex crate
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(pos) = rest.to_ascii_lowercase().find("bearer ") {
        out.push_str(&rest[..pos]);
        out.push_str("Bearer ");
        out.push_str(REDACTED_PLACEHOLDER);
        let after_prefix = &rest[pos + 7..];
        let token_len = after_prefix
            .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ',' | '}' | ']'))
            .unwrap_or(after_prefix.len());
        rest = &after_prefix[token_len..];
    }
    out.push_str(rest);
    out
}

fn redact_raw_body(raw: &str) -> String {
    if let Ok(mut parsed) = serde_json::from_str::<Value>(raw) {
        redact_json_value(&mut parsed);
        if let Ok(pretty) = serde_json::to_string_pretty(&parsed) {
            return pretty;
        }
    }
    redact_bearer_tokens_in_text(raw)
}

fn parse_body(body_val: Option<&Value>) -> PostmanBodySummary {
    let Some(obj) = body_val.and_then(|b| b.as_object()) else {
        return PostmanBodySummary {
            mode: "none".to_string(),
            language: None,
            raw: None,
            fields: Vec::new(),
        };
    };

    let mode = obj
        .get("mode")
        .and_then(|m| m.as_str())
        .unwrap_or("none")
        .to_ascii_lowercase();

    match mode.as_str() {
        "raw" => {
            let language = obj
                .get("options")
                .and_then(|o| o.get("raw"))
                .and_then(|r| r.get("language"))
                .and_then(|l| l.as_str())
                .map(|s| s.to_string());
            let raw = obj
                .get("raw")
                .and_then(|r| r.as_str())
                .map(|s| truncate_chars(&redact_raw_body(s), MAX_REQUEST_BODY_PREVIEW_CHARS));
            PostmanBodySummary {
                mode: "raw".to_string(),
                language,
                raw,
                fields: Vec::new(),
            }
        }
        "graphql" => {
            let gql = obj.get("graphql").and_then(Value::as_object);
            let query = gql
                .and_then(|g| g.get("query"))
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or_default();
            let vars_raw = gql
                .and_then(|g| g.get("variables"))
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or_default();
            let mut combined = String::new();
            if !query.is_empty() {
                combined.push_str(&redact_bearer_tokens_in_text(query));
            }
            if !vars_raw.is_empty() {
                if !combined.is_empty() {
                    combined.push_str("\n\n# Variables\n");
                }
                combined.push_str(&redact_raw_body(vars_raw));
            }
            PostmanBodySummary {
                mode: "graphql".to_string(),
                language: Some("graphql".to_string()),
                raw: (!combined.is_empty())
                    .then(|| truncate_chars(&combined, MAX_REQUEST_BODY_PREVIEW_CHARS)),
                fields: Vec::new(),
            }
        }
        "formdata" | "urlencoded" => PostmanBodySummary {
            fields: parse_kv_array(obj.get(mode.as_str())),
            mode,
            language: None,
            raw: None,
        },
        "none" | "" => PostmanBodySummary {
            mode: "none".to_string(),
            language: None,
            raw: None,
            fields: Vec::new(),
        },
        _ => PostmanBodySummary {
            mode: "other".to_string(),
            language: None,
            raw: None,
            fields: Vec::new(),
        },
    }
}

fn parse_collection_items(
    items: &[Value],
    source_rel_path: &str,
    prefix: &str,
    inherited_auth: Option<&PostmanAuthSummary>,
    folders_out: &mut Vec<PostmanFolderNode>,
    requests_out: &mut Vec<PostmanRequestItem>,
) -> usize {
    let mut total_requests = 0;

    for (idx, item) in items.iter().enumerate() {
        let Some(obj) = item.as_object() else {
            continue;
        };
        let path_id = if prefix.is_empty() {
            idx.to_string()
        } else {
            format!("{prefix}.{idx}")
        };
        let name = obj
            .get("name")
            .and_then(|n| n.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("Item {}", idx + 1));

        if let Some(sub_items) = obj.get("item").and_then(|v| v.as_array()) {
            let folder_auth = parse_auth(obj.get("auth"), true)
                .or_else(|| inherited_auth.cloned());
            let mut sub_folders = Vec::new();
            let mut sub_requests = Vec::new();
            let count = parse_collection_items(
                sub_items,
                source_rel_path,
                &path_id,
                folder_auth.as_ref(),
                &mut sub_folders,
                &mut sub_requests,
            );
            total_requests += count;
            folders_out.push(PostmanFolderNode {
                name,
                folders: sub_folders,
                requests: sub_requests,
            });
            continue;
        }

        // Ignore `response` saved examples intentionally (R-4).
        if let Some(req_val) = obj.get("request") {
            let (method, url, query_params, path_variables, headers, body, description, req_auth) =
                if let Some(req_str) = req_val.as_str() {
                    let (sanitized_url, extracted_q) = sanitize_url_and_extract_query(req_str);
                    (
                        "GET".to_string(),
                        sanitized_url,
                        extracted_q,
                        Vec::new(),
                        Vec::new(),
                        PostmanBodySummary {
                            mode: "none".to_string(),
                            language: None,
                            raw: None,
                            fields: Vec::new(),
                        },
                        extract_description(obj.get("description")),
                        None,
                    )
                } else if let Some(req_obj) = req_val.as_object() {
                    let method = req_obj
                        .get("method")
                        .and_then(|m| m.as_str())
                        .map(|m| m.trim().to_ascii_uppercase())
                        .filter(|m| !m.is_empty())
                        .unwrap_or_else(|| "GET".to_string());
                    let (url, query_params, path_variables) = parse_url_and_query(req_obj.get("url"));
                    let headers = parse_kv_array(req_obj.get("header"));
                    let body = parse_body(req_obj.get("body"));
                    let description = extract_description(req_obj.get("description"))
                        .or_else(|| extract_description(obj.get("description")));
                    let req_auth = parse_auth(req_obj.get("auth"), false);
                    (
                        method,
                        url,
                        query_params,
                        path_variables,
                        headers,
                        body,
                        description,
                        req_auth,
                    )
                } else {
                    continue;
                };

            let effective_auth = req_auth.or_else(|| inherited_auth.cloned());

            total_requests += 1;
            requests_out.push(PostmanRequestItem {
                id: format!("{source_rel_path}::{path_id}"),
                name,
                method,
                url,
                query_params,
                headers,
                body,
                source_rel_path: source_rel_path.to_string(),
                path_variables,
                description,
                auth: effective_auth,
            });
        }
    }

    total_requests
}

fn parse_collection_value(val: &Value, source_rel_path: &str) -> Result<PostmanCollection, String> {
    // ponytail: parse defensif pakai serde_json::Value tanpa struct schema penuh v2.1
    let obj = val
        .as_object()
        .ok_or_else(|| "Root JSON koleksi bukan objek.".to_string())?;
    let info = obj
        .get("info")
        .and_then(|v| v.as_object())
        .ok_or_else(|| {
            "Format koleksi tidak didukung (properti 'info' v2.1 tidak ditemukan).".to_string()
        })?;
    let items = obj
        .get("item")
        .and_then(|v| v.as_array())
        .ok_or_else(|| {
            "Format koleksi tidak didukung (array 'item' v2.1 tidak ditemukan).".to_string()
        })?;

    let name = info
        .get("name")
        .and_then(|n| n.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| source_rel_path.to_string());

    let collection_auth = parse_auth(obj.get("auth"), true);
    let mut folders = Vec::new();
    let mut requests = Vec::new();
    let request_count = parse_collection_items(
        items,
        source_rel_path,
        "",
        collection_auth.as_ref(),
        &mut folders,
        &mut requests,
    );

    Ok(PostmanCollection {
        name,
        source_rel_path: source_rel_path.to_string(),
        folders,
        requests,
        request_count,
    })
}

fn parse_environment_value(
    val: &Value,
    source_rel_path: &str,
) -> Result<PostmanEnvironment, String> {
    let obj = val
        .as_object()
        .ok_or_else(|| "Root JSON environment bukan objek.".to_string())?;
    let name = obj
        .get("name")
        .and_then(|n| n.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            "Format environment tidak valid (properti 'name' tidak ditemukan).".to_string()
        })?;
    let raw_values = obj
        .get("values")
        .and_then(|v| v.as_array())
        .ok_or_else(|| {
            "Format environment tidak valid (array 'values' tidak ditemukan).".to_string()
        })?;

    let mut values = Vec::with_capacity(raw_values.len());
    for entry in raw_values {
        let Some(eobj) = entry.as_object() else {
            continue;
        };
        let key = value_as_string(eobj.get("key"));
        if key.is_empty() {
            continue;
        }
        let raw_val = value_as_string(eobj.get("value"));
        let enabled = eobj
            .get("enabled")
            .and_then(|e| e.as_bool())
            .unwrap_or(true);
        let var_type = eobj
            .get("type")
            .and_then(|t| t.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "default".to_string());
        let is_secret_type = var_type.eq_ignore_ascii_case("secret");
        let (value, redacted) = redact_if_needed(&key, &raw_val, is_secret_type);
        values.push(PostmanEnvironmentVar {
            key,
            value,
            enabled,
            var_type,
            redacted,
        });
    }

    Ok(PostmanEnvironment {
        name,
        source_rel_path: source_rel_path.to_string(),
        values,
    })
}

/// Scans a linked local Postman folder (read-only) up to `MAX_SCAN_DEPTH` levels deep.
pub fn scan_postman_folder(workspace_root: &str, linked_folder: &str) -> PostmanWorkspaceData {
    let folder_path = Path::new(linked_folder);
    let canonical_root = match std::fs::canonicalize(folder_path) {
        Ok(p) if p.is_dir() => p,
        Ok(_) => {
            return missing_workspace_data(
                workspace_root,
                linked_folder,
                format!("Path bukan folder direktori: {linked_folder}"),
            );
        }
        Err(err) => {
            return missing_workspace_data(
                workspace_root,
                linked_folder,
                format!("Folder Postman tidak ditemukan atau tidak dapat diakses: {err}"),
            );
        }
    };

    if let Err(err) = std::fs::read_dir(&canonical_root) {
        return missing_workspace_data(
            workspace_root,
            linked_folder,
            format!("Izin baca folder Postman ditolak: {err}"),
        );
    }

    let mut discovered = Vec::new();
    collect_postman_files(&canonical_root, &canonical_root, 0, &mut discovered);

    let mut collections = Vec::new();
    let mut environments = Vec::new();
    let mut issues = Vec::new();

    for file in discovered {
        let meta = match std::fs::metadata(&file.abs_path) {
            Ok(m) => m,
            Err(err) => {
                issues.push(PostmanFileIssue {
                    source_rel_path: file.rel_path,
                    reason: format!("Gagal membaca metadata file: {err}"),
                    can_open_in_editor: false,
                });
                continue;
            }
        };

        if meta.len() > MAX_FILE_BYTES {
            issues.push(PostmanFileIssue {
                source_rel_path: file.rel_path,
                reason: format!(
                    "Ukuran file ({:.1} MB) melebihi batas 5 MB sehingga dilewati.",
                    meta.len() as f64 / (1024.0 * 1024.0)
                ),
                can_open_in_editor: false,
            });
            continue;
        }

        let raw = match std::fs::read_to_string(&file.abs_path) {
            Ok(s) => s,
            Err(err) => {
                issues.push(PostmanFileIssue {
                    source_rel_path: file.rel_path,
                    reason: format!("Gagal membaca file UTF-8: {err}"),
                    can_open_in_editor: false,
                });
                continue;
            }
        };

        let parsed: Value = match serde_json::from_str(&raw) {
            Ok(v) => v,
            Err(err) => {
                issues.push(PostmanFileIssue {
                    source_rel_path: file.rel_path,
                    reason: format!("Format JSON tidak valid: {err}"),
                    can_open_in_editor: true,
                });
                continue;
            }
        };

        match file.kind {
            PostmanFileKind::Collection => match parse_collection_value(&parsed, &file.rel_path) {
                Ok(col) => collections.push(col),
                Err(reason) => issues.push(PostmanFileIssue {
                    source_rel_path: file.rel_path,
                    reason,
                    can_open_in_editor: true,
                }),
            },
            PostmanFileKind::Environment => {
                match parse_environment_value(&parsed, &file.rel_path) {
                    Ok(env) => environments.push(env),
                    Err(reason) => issues.push(PostmanFileIssue {
                        source_rel_path: file.rel_path,
                        reason,
                        can_open_in_editor: true,
                    }),
                }
            }
        }
    }

    let status = if !collections.is_empty() || !environments.is_empty() {
        PostmanConnectionStatus::Ready
    } else {
        PostmanConnectionStatus::Empty
    };

    PostmanWorkspaceData {
        workspace_root: workspace_root.to_string(),
        linked_folder: Some(linked_folder.to_string()),
        status,
        error_message: None,
        collections,
        environments,
        issues,
        scanned_at_ms: now_ms(),
    }
}

/// Reads a single Postman JSON source file inside `linked_folder` (strictly read-only & sandboxed).
pub fn read_postman_source_file(
    linked_folder: &str,
    source_rel_path: &str,
) -> Result<String, String> {
    let trimmed = source_rel_path.trim();
    if trimmed.is_empty() {
        return Err("Path file sumber Postman tidak boleh kosong.".to_string());
    }

    let rel = Path::new(trimmed);
    if rel.is_absolute() {
        return Err("Path file sumber Postman harus berupa path relatif.".to_string());
    }
    for comp in rel.components() {
        match comp {
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(
                    "Path traversal ('..') tidak diizinkan pada folder Postman.".to_string()
                );
            }
            _ => {}
        }
    }

    let file_name = rel
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| "Nama file sumber Postman tidak valid.".to_string())?;
    if !is_allowed_postman_filename(file_name) {
        return Err(
            "Hanya file *.postman_collection.json dan *.postman_environment.json yang dapat dibuka."
                .to_string(),
        );
    }

    let canonical_root = std::fs::canonicalize(linked_folder)
        .map_err(|err| format!("Folder Postman tidak ditemukan: {err}"))?;
    let candidate = canonical_root.join(rel);
    let canonical_target = std::fs::canonicalize(&candidate)
        .map_err(|err| format!("File sumber Postman tidak ditemukan: {err}"))?;

    if !canonical_target.starts_with(&canonical_root) {
        return Err("Akses ditolak: file berada di luar folder Postman terhubung.".to_string());
    }

    // AC-10: Re-validate canonical target filename to block internal symlinks to non-Postman files (e.g. .env).
    let canonical_name = canonical_target
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    if !is_allowed_postman_filename(canonical_name) {
        return Err(
            "Akses ditolak: target file bukan *.postman_collection.json atau *.postman_environment.json."
                .to_string(),
        );
    }

    let meta = std::fs::metadata(&canonical_target)
        .map_err(|err| format!("Gagal membaca metadata file: {err}"))?;
    if !meta.is_file() {
        return Err("Target bukan file reguler.".to_string());
    }
    if meta.len() > MAX_FILE_BYTES {
        return Err("File melebihi batas ukuran 5 MB dan tidak dapat dibuka di editor.".to_string());
    }

    std::fs::read_to_string(&canonical_target)
        .map_err(|err| format!("Gagal membaca file Postman: {err}"))
}

/// Computes a lightweight read-only fingerprint (path + len + mtime) for Postman files in `linked_folder`.
pub fn compute_folder_fingerprint(linked_folder: &str) -> String {
    let Ok(canonical_root) = std::fs::canonicalize(linked_folder) else {
        return "missing".to_string();
    };
    if !canonical_root.is_dir() {
        return "missing".to_string();
    }
    let mut discovered = Vec::new();
    collect_postman_files(&canonical_root, &canonical_root, 0, &mut discovered);
    discovered.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
    let mut out = String::new();
    for item in discovered {
        let (len, mtime) = std::fs::metadata(&item.abs_path)
            .ok()
            .map(|m| {
                let ts = m
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_nanos())
                    .unwrap_or(0);
                (m.len(), ts)
            })
            .unwrap_or((0, 0));
        out.push_str(&format!("{}:{len}:{mtime};", item.rel_path));
    }
    out
}

/// Manages per-window read-only Auto-Sync polling tasks for linked Postman folders (AC-4).
// ponytail: lightweight 500ms metadata polling via tokio::time::interval instead of adding `notify` crate
pub struct PostmanWatchManager {
    tasks: Mutex<HashMap<String, tauri::async_runtime::JoinHandle<()>>>,
}

pub type SharedPostmanWatchManager = Arc<PostmanWatchManager>;

pub fn new_shared_postman_watch_manager() -> SharedPostmanWatchManager {
    Arc::new(PostmanWatchManager {
        tasks: Mutex::new(HashMap::new()),
    })
}

impl PostmanWatchManager {
    pub fn start(
        &self,
        app: AppHandle,
        window_label: String,
        workspace_root: String,
        linked_folder: String,
    ) {
        self.stop(&window_label);
        let label_for_task = window_label.clone();
        let handle = tauri::async_runtime::spawn(async move {
            let mut last_emitted_fp =
                tokio::task::spawn_blocking({
                    let f = linked_folder.clone();
                    move || compute_folder_fingerprint(&f)
                })
                .await
                .unwrap_or_default();
            let mut pending_fp: Option<String> = None;
            let mut ticker = tokio::time::interval(Duration::from_millis(500));
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            // Skip immediate first tick
            ticker.tick().await;

            loop {
                ticker.tick().await;
                let current_fp = tokio::task::spawn_blocking({
                    let f = linked_folder.clone();
                    move || compute_folder_fingerprint(&f)
                })
                .await
                .unwrap_or_default();

                if current_fp == last_emitted_fp {
                    pending_fp = None;
                    continue;
                }

                // 500ms debounce: emit only when fingerprint stays stable across 2 consecutive ticks
                if pending_fp.as_deref() != Some(current_fp.as_str()) {
                    pending_fp = Some(current_fp);
                    continue;
                }

                last_emitted_fp = current_fp;
                pending_fp = None;

                let ws = workspace_root.clone();
                let folder = linked_folder.clone();
                if let Ok(data) =
                    tokio::task::spawn_blocking(move || scan_postman_folder(&ws, &folder)).await
                {
                    let _ = app.emit_to(&label_for_task, EVENT_POSTMAN_UPDATED, data);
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
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_COUNTER: AtomicU64 = AtomicU64::new(0);

    fn make_temp_dir(label: &str) -> PathBuf {
        let id = TEST_COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "darkdev_postman_test_{label}_{}_{}",
            std::process::id(),
            id
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp test dir");
        dir
    }

    #[test]
    fn scans_valid_collection_env_depth_limit_and_ignores_non_postman() {
        let root = make_temp_dir("valid_scan");
        let sub3 = root.join("a/b/c");
        let sub4 = root.join("a/b/c/d");
        fs::create_dir_all(&sub4).unwrap();

        fs::write(
            root.join("billing.postman_collection.json"),
            r#"{
              "info": { "name": "Billing API", "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json" },
              "item": [
                {
                  "name": "Invoices",
                  "item": [
                    {
                      "name": "List Invoices",
                      "request": {
                        "method": "GET",
                        "header": [
                          { "key": "Authorization", "value": "Bearer super-secret-jwt" },
                          { "key": "X-Api-Key", "value": "sk-live-123" },
                          { "key": "Accept", "value": "application/json" }
                        ],
                        "url": {
                          "raw": "{{baseUrl}}/v1/invoices?page=1&api_key=leak",
                          "query": [
                            { "key": "page", "value": "1" },
                            { "key": "api_key", "value": "leak" }
                          ]
                        }
                      },
                      "response": [{ "name": "Huge example", "body": "ignored" }]
                    }
                  ]
                },
                {
                  "name": "Health",
                  "request": {
                    "method": "post",
                    "url": "https://api.example.com/health?page=2&token=secret_tok",
                    "body": {
                      "mode": "raw",
                      "options": { "raw": { "language": "json" } },
                      "raw": "{\"email\":\"dev@example.com\",\"password\":\"s3cr3t\",\"nested\":{\"api_key\":\"k_123\"}}"
                    }
                  }
                }
              ]
            }"#,
        )
        .unwrap();

        fs::write(
            sub3.join("depth3.postman_collection.json"),
            r#"{ "info": { "name": "Depth3" }, "item": [] }"#,
        )
        .unwrap();

        fs::write(
            sub4.join("depth4.postman_collection.json"),
            r#"{ "info": { "name": "Depth4" }, "item": [] }"#,
        )
        .unwrap();

        fs::write(
            root.join("prod.postman_environment.json"),
            r#"{
              "name": "Production",
              "values": [
                { "key": "baseUrl", "value": "https://api.example.com", "enabled": true, "type": "default" },
                { "key": "API_TOKEN", "value": "tok_999", "enabled": true, "type": "default" },
                { "key": "CUSTOM_KEY", "value": "hidden_val", "enabled": true, "type": "secret" }
              ]
            }"#,
        )
        .unwrap();

        fs::write(root.join("notes.txt"), "hello").unwrap();
        fs::write(root.join("package.json"), "{}").unwrap();

        let data = scan_postman_folder("/ws/billing", root.to_str().unwrap());
        assert_eq!(data.status, PostmanConnectionStatus::Ready);
        assert_eq!(data.issues.len(), 0);
        assert_eq!(data.collections.len(), 2);
        assert!(data
            .collections
            .iter()
            .any(|c| c.name == "Billing API" && c.request_count == 2));
        assert!(data.collections.iter().any(|c| c.name == "Depth3"));
        assert!(!data.collections.iter().any(|c| c.name == "Depth4"));

        let billing = data
            .collections
            .iter()
            .find(|c| c.name == "Billing API")
            .unwrap();
        let list_req = &billing.folders[0].requests[0];
        assert!(!list_req.url.contains("leak"));
        assert!(list_req.url.contains("api_key=[REDACTED]"));
        assert_eq!(list_req.headers[0].value, REDACTED_PLACEHOLDER);
        assert!(list_req.headers[0].redacted);
        assert_eq!(list_req.headers[1].value, REDACTED_PLACEHOLDER);
        assert!(list_req.headers[1].redacted);
        assert_eq!(list_req.headers[2].value, "application/json");
        assert!(!list_req.headers[2].redacted);
        assert_eq!(list_req.query_params[1].value, REDACTED_PLACEHOLDER);

        let health_req = &billing.requests[0];
        assert_eq!(health_req.method, "POST");
        assert!(!health_req.url.contains("secret_tok"));
        assert!(health_req.url.contains("token=[REDACTED]"));
        assert_eq!(health_req.query_params.len(), 2);
        assert_eq!(health_req.query_params[0].key, "page");
        assert_eq!(health_req.query_params[0].value, "2");
        assert_eq!(health_req.query_params[1].key, "token");
        assert_eq!(health_req.query_params[1].value, REDACTED_PLACEHOLDER);

        let raw_body = health_req.body.raw.as_deref().unwrap();
        assert!(raw_body.contains("dev@example.com"));
        assert!(!raw_body.contains("s3cr3t"));
        assert!(!raw_body.contains("k_123"));
        assert!(raw_body.contains(REDACTED_PLACEHOLDER));

        assert_eq!(data.environments.len(), 1);
        let env = &data.environments[0];
        assert_eq!(env.values[0].value, "https://api.example.com");
        assert!(!env.values[0].redacted);
        assert_eq!(env.values[1].value, REDACTED_PLACEHOLDER);
        assert!(env.values[1].redacted);
        assert_eq!(env.values[2].value, REDACTED_PLACEHOLDER);
        assert!(env.values[2].redacted);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn isolates_malformed_json_and_legacy_v1_without_failing_valid_files() {
        let root = make_temp_dir("partial_error");
        fs::write(
            root.join("good.postman_collection.json"),
            r#"{ "info": { "name": "Good" }, "item": [] }"#,
        )
        .unwrap();
        fs::write(root.join("broken.postman_collection.json"), "{ not json").unwrap();
        fs::write(
            root.join("legacy-v1.postman_collection.json"),
            r#"{ "name": "Legacy", "requests": [] }"#,
        )
        .unwrap();

        let data = scan_postman_folder("/ws/test", root.to_str().unwrap());
        assert_eq!(data.status, PostmanConnectionStatus::Ready);
        assert_eq!(data.collections.len(), 1);
        assert_eq!(data.collections[0].name, "Good");
        assert_eq!(data.issues.len(), 2);
        assert!(data.issues.iter().all(|i| i.can_open_in_editor));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn rejects_path_traversal_oversized_and_internal_non_postman_symlink() {
        let root = make_temp_dir("security");
        let valid_file = root.join("ok.postman_collection.json");
        fs::write(&valid_file, r#"{ "info": { "name": "OK" }, "item": [] }"#).unwrap();

        let oversized_file = root.join("huge.postman_collection.json");
        let huge = vec![b' '; (MAX_FILE_BYTES as usize) + 128];
        fs::write(&oversized_file, huge).unwrap();

        #[cfg(unix)]
        {
            let env_secret = root.join("secret.env");
            fs::write(&env_secret, "DB_PASS=supersecret").unwrap();
            std::os::unix::fs::symlink(&env_secret, root.join("fake.postman_collection.json"))
                .unwrap();
        }

        let data = scan_postman_folder("/ws/sec", root.to_str().unwrap());
        assert_eq!(data.collections.len(), 1);
        assert_eq!(data.issues.len(), 1);
        assert_eq!(data.issues[0].source_rel_path, "huge.postman_collection.json");
        assert!(!data.issues[0].can_open_in_editor);

        let root_str = root.to_str().unwrap();
        assert!(read_postman_source_file(root_str, "../etc/passwd").is_err());
        assert!(read_postman_source_file(root_str, "/etc/passwd").is_err());
        assert!(read_postman_source_file(root_str, "secret.env").is_err());
        assert!(read_postman_source_file(root_str, "huge.postman_collection.json").is_err());
        #[cfg(unix)]
        assert!(read_postman_source_file(root_str, "fake.postman_collection.json").is_err());
        assert!(read_postman_source_file(root_str, "ok.postman_collection.json").is_ok());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn handles_missing_and_empty_folders() {
        let missing = scan_postman_folder("/ws/a", "/nonexistent/darkdev/postman/folder");
        assert_eq!(missing.status, PostmanConnectionStatus::Missing);
        assert!(missing.error_message.is_some());

        let empty_dir = make_temp_dir("empty");
        fs::write(empty_dir.join("readme.md"), "no postman files here").unwrap();
        let empty = scan_postman_folder("/ws/a", empty_dir.to_str().unwrap());
        assert_eq!(empty.status, PostmanConnectionStatus::Empty);
        assert!(empty.collections.is_empty());
        assert!(empty.environments.is_empty());

        let _ = fs::remove_dir_all(&empty_dir);
    }

    #[test]
    fn sensitive_key_redaction_avoids_false_positives_and_catches_real_secrets() {
        // Non-sensitive keys must NOT be redacted (AC-5 #3)
        for safe in [
            "author",
            "author_id",
            "authorName",
            "max_tokens",
            "total_tokens",
            "pagination_token",
            "next_page_token",
            "cursor_token",
            "X-Author-Id",
        ] {
            assert!(!is_sensitive_key(safe), "Expected '{safe}' NOT to be redacted");
        }

        // Sensitive keys MUST be redacted
        for secret in [
            "Authorization",
            "X-API-Key",
            "api_key",
            "apiKey",
            "access_token",
            "accessToken",
            "auth_token",
            "client_secret",
            "password",
            "userPwd",
            "private_key",
            "Cookie",
            "bearer",
        ] {
            assert!(is_sensitive_key(secret), "Expected '{secret}' TO be redacted");
        }
    }

    #[test]
    fn parses_v21_auth_inheritance_graphql_path_vars_and_description() {
        let root = make_temp_dir("v21_schema");
        fs::write(
            root.join("gql.postman_collection.json"),
            r#"{
              "info": { "name": "GraphQL & Auth API" },
              "auth": {
                "type": "bearer",
                "bearer": [{ "key": "token", "value": "col-secret-jwt" }]
              },
              "item": [
                {
                  "name": "Get Ledger",
                  "request": {
                    "method": "POST",
                    "description": { "content": "Ambil ledger tenant" },
                    "url": {
                      "raw": "{{baseUrl}}/tenants/:tenantId/graphql",
                      "variable": [{ "key": "tenantId", "value": "tnt_42" }]
                    },
                    "body": {
                      "mode": "graphql",
                      "graphql": {
                        "query": "query ($id: ID!) { ledger(id: $id) { author } }",
                        "variables": "{\"id\":\"tnt_42\",\"api_key\":\"leak\",\"author\":\"eko\"}"
                      }
                    }
                  }
                }
              ]
            }"#,
        )
        .unwrap();

        let data = scan_postman_folder("/ws/gql", root.to_str().unwrap());
        assert_eq!(data.collections.len(), 1);
        let req = &data.collections[0].requests[0];
        assert_eq!(req.description.as_deref(), Some("Ambil ledger tenant"));
        assert_eq!(req.path_variables.len(), 1);
        assert_eq!(req.path_variables[0].key, "tenantId");
        assert_eq!(req.path_variables[0].value, "tnt_42");
        let auth = req.auth.as_ref().expect("inherited auth");
        assert_eq!(auth.auth_type, "bearer");
        assert!(auth.inherited);
        assert_eq!(auth.details[0].value, REDACTED_PLACEHOLDER);

        assert_eq!(req.body.mode, "graphql");
        let raw = req.body.raw.as_deref().unwrap();
        assert!(raw.contains("ledger(id: $id)"));
        assert!(raw.contains("\"author\": \"eko\""));
        assert!(!raw.contains("leak"));
        assert!(raw.contains(REDACTED_PLACEHOLDER));

        let fp1 = compute_folder_fingerprint(root.to_str().unwrap());
        assert!(!fp1.is_empty());
        fs::write(
            root.join("env.postman_environment.json"),
            r#"{"name":"Dev","values":[]}"#,
        )
        .unwrap();
        let fp2 = compute_folder_fingerprint(root.to_str().unwrap());
        assert_ne!(fp1, fp2);

        let _ = fs::remove_dir_all(&root);
    }
}
