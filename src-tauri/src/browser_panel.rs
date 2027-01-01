use axum::body::Body;
use axum::extract::{Request, State as AxumState};
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Router;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use tauri::{AppHandle, WebviewUrl, WebviewWindowBuilder};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserProbeResult {
    pub url: String,
    pub reachable: bool,
    pub status: Option<u16>,
    pub frameable: bool,
    pub reason: Option<String>,
}

/// Normalizes and validates user input into an http/https URL.
pub fn normalize_http_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_whitespace) {
        return Err("URL is empty or contains whitespace.".to_string());
    }
    let locked_schemes = [
        "javascript:",
        "data:",
        "file:",
        "mailto:",
        "ftp:",
        "ftps:",
        "chrome:",
        "about:",
        "blob:",
        "ws:",
        "wss:",
    ];
    let lower = trimmed.to_ascii_lowercase();
    let with_scheme = if lower.starts_with("http://") || lower.starts_with("https://") {
        trimmed.to_string()
    } else if trimmed.contains("://") || locked_schemes.iter().any(|s| lower.starts_with(s)) {
        return Err("Only http:// or https:// URLs are allowed.".to_string());
    } else if lower.starts_with("localhost")
        || trimmed.starts_with("127.0.0.1")
        || trimmed.starts_with("0.0.0.0")
        || trimmed.starts_with("[::1]")
    {
        format!("http://{trimmed}")
    } else {
        format!("https://{trimmed}")
    };
    let parsed = tauri::Url::parse(&with_scheme).map_err(|err| format!("Invalid URL: {err}"))?;
    match parsed.scheme() {
        "http" | "https" => Ok(parsed.to_string()),
        _ => Err("Only http:// or https:// URLs are allowed.".to_string()),
    }
}

/// Returns a human-readable blocking reason when response headers prevent iframe embedding.
pub fn detect_frame_blocker(x_frame_options: Option<&str>, csp: Option<&str>) -> Option<String> {
    if let Some(xfo) = x_frame_options {
        let trimmed = xfo.trim();
        let upper = trimmed.to_ascii_uppercase();
        if upper.contains("DENY") || upper.contains("SAMEORIGIN") || upper.contains("ALLOW-FROM") {
            return Some(format!("X-Frame-Options: {trimmed}"));
        }
    }
    if let Some(csp) = csp {
        for directive in csp.split(';') {
            let trimmed = directive.trim();
            if trimmed.to_ascii_lowercase().starts_with("frame-ancestors") {
                if !trimmed.contains('*') {
                    return Some(format!("CSP {trimmed}"));
                }
                break;
            }
        }
    }
    None
}

fn friendly_transport_error(url: &str, err: &reqwest::Error) -> String {
    if err.is_timeout() {
        format!("Request to {url} timed out.")
    } else if err.is_connect() {
        format!("Cannot connect to {url} — is the server running?")
    } else {
        format!("Cannot reach {url}: {err}")
    }
}

pub async fn probe_url(raw: &str) -> BrowserProbeResult {
    let url = match normalize_http_url(raw) {
        Ok(url) => url,
        Err(err) => {
            return BrowserProbeResult {
                url: raw.to_string(),
                reachable: false,
                status: None,
                frameable: false,
                reason: Some(err),
            };
        }
    };

    let client = match reqwest::Client::builder()
        .timeout(Duration::from_secs(6))
        .redirect(reqwest::redirect::Policy::limited(8))
        .build()
    {
        Ok(client) => client,
        Err(err) => {
            return BrowserProbeResult {
                url,
                reachable: false,
                status: None,
                frameable: false,
                reason: Some(format!("HTTP client error: {err}")),
            };
        }
    };

    match client
        .get(&url)
        .header(
            "user-agent",
            "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 DarkdevStudioBrowser",
        )
        .send()
        .await
    {
        Ok(resp) => {
            let status = resp.status().as_u16();
            let xfo = resp
                .headers()
                .get("x-frame-options")
                .and_then(|v| v.to_str().ok());
            let csp = resp
                .headers()
                .get("content-security-policy")
                .and_then(|v| v.to_str().ok());
            let blocker = detect_frame_blocker(xfo, csp);
            BrowserProbeResult {
                url: resp.url().to_string(),
                reachable: true,
                status: Some(status),
                frameable: blocker.is_none(),
                reason: blocker,
            }
        }
        Err(err) => BrowserProbeResult {
            url: url.clone(),
            reachable: false,
            status: None,
            frameable: false,
            reason: Some(friendly_transport_error(&url, &err)),
        },
    }
}

#[derive(Clone)]
struct ProxyState {
    upstream_origin: String,
    upstream_host: String,
    proxy_origin: String,
    client: reqwest::Client,
}

fn proxy_registry() -> &'static Mutex<HashMap<String, String>> {
    static REGISTRY: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn is_loopback_host(host: &str) -> bool {
    let normalized = host.trim_start_matches('[').trim_end_matches(']');
    matches!(normalized, "localhost" | "127.0.0.1" | "0.0.0.0" | "::1")
}

pub fn strip_frame_ancestors(csp: &str) -> String {
    csp.split(';')
        .map(str::trim)
        .filter(|directive| {
            !directive.is_empty()
                && !directive
                    .to_ascii_lowercase()
                    .starts_with("frame-ancestors")
        })
        .collect::<Vec<_>>()
        .join("; ")
}

fn is_hop_by_hop_header(name: &str) -> bool {
    matches!(
        name,
        "connection"
            | "keep-alive"
            | "proxy-authenticate"
            | "proxy-authorization"
            | "te"
            | "trailer"
            | "transfer-encoding"
            | "upgrade"
            | "content-length"
    )
}

pub fn proxy_target_url(proxy_origin: &str, target: &tauri::Url) -> String {
    let mut out = format!("{proxy_origin}{}", target.path());
    if let Some(query) = target.query() {
        out.push('?');
        out.push_str(query);
    }
    if let Some(fragment) = target.fragment() {
        out.push('#');
        out.push_str(fragment);
    }
    out
}

fn proxy_response_text(status: StatusCode, message: &str) -> Response {
    (status, message.to_string()).into_response()
}

async fn proxy_handler(AxumState(state): AxumState<ProxyState>, req: Request) -> Response {
    let (parts, body) = req.into_parts();
    let path_and_query = parts
        .uri
        .path_and_query()
        .map(|pq| pq.as_str().to_string())
        .unwrap_or_else(|| "/".to_string());
    let upstream_url = format!("{}{}", state.upstream_origin, path_and_query);
    let method = match reqwest::Method::from_bytes(parts.method.as_str().as_bytes()) {
        Ok(method) => method,
        Err(_) => return proxy_response_text(StatusCode::METHOD_NOT_ALLOWED, "Unsupported method"),
    };
    let body_bytes = match axum::body::to_bytes(body, usize::MAX).await {
        Ok(bytes) => bytes,
        Err(err) => {
            return proxy_response_text(
                StatusCode::BAD_REQUEST,
                &format!("Failed to read request body: {err}"),
            )
        }
    };

    let mut builder = state.client.request(method, &upstream_url);
    for (name, value) in parts.headers.iter() {
        let lower = name.as_str().to_ascii_lowercase();
        if is_hop_by_hop_header(&lower)
            || lower == "host"
            || lower == "origin"
            || lower == "referer"
        {
            continue;
        }
        builder = builder.header(name.as_str(), value.as_bytes());
    }
    if let Some(origin) = parts.headers.get("origin").and_then(|v| v.to_str().ok()) {
        if origin == state.proxy_origin {
            builder = builder.header("origin", &state.upstream_origin);
        } else {
            builder = builder.header("origin", origin);
        }
    }
    if let Some(referer) = parts.headers.get("referer").and_then(|v| v.to_str().ok()) {
        builder = builder.header(
            "referer",
            referer.replacen(&state.proxy_origin, &state.upstream_origin, 1),
        );
    }
    builder = builder.header("host", &state.upstream_host);
    if !body_bytes.is_empty() {
        builder = builder.body(body_bytes.to_vec());
    }

    let upstream = match builder.send().await {
        Ok(resp) => resp,
        Err(err) => {
            return proxy_response_text(
                StatusCode::BAD_GATEWAY,
                &format!("Local proxy could not reach upstream: {err}"),
            )
        }
    };

    let status =
        StatusCode::from_u16(upstream.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
    let mut headers = axum::http::HeaderMap::new();
    for (name, value) in upstream.headers().iter() {
        let lower = name.as_str().to_ascii_lowercase();
        if is_hop_by_hop_header(&lower) || lower == "x-frame-options" {
            continue;
        }
        if lower == "content-security-policy" || lower == "content-security-policy-report-only" {
            if let Ok(raw) = value.to_str() {
                let cleaned = strip_frame_ancestors(raw);
                if !cleaned.is_empty() {
                    if let Ok(header_value) = HeaderValue::from_str(&cleaned) {
                        headers.append(name.clone(), header_value);
                    }
                }
            }
            continue;
        }
        if lower == "location" {
            if let Ok(raw) = value.to_str() {
                let rewritten = raw.replacen(&state.upstream_origin, &state.proxy_origin, 1);
                if let Ok(header_value) = HeaderValue::from_str(&rewritten) {
                    headers.append(header::LOCATION, header_value);
                }
                continue;
            }
        }
        headers.append(name.clone(), value.clone());
    }

    let bytes = match upstream.bytes().await {
        Ok(bytes) => bytes,
        Err(err) => {
            return proxy_response_text(
                StatusCode::BAD_GATEWAY,
                &format!("Local proxy failed to read upstream body: {err}"),
            )
        }
    };

    let mut response = Response::new(Body::from(bytes));
    *response.status_mut() = status;
    *response.headers_mut() = headers;
    response
}

/// Starts (or reuses) a local reverse proxy for a loopback dev server that strips
/// frame-blocking headers so it can be embedded in the In-app Browser panel.
pub async fn start_local_proxy(raw: &str) -> Result<String, String> {
    let normalized = normalize_http_url(raw)?;
    let parsed = tauri::Url::parse(&normalized).map_err(|err| format!("Invalid URL: {err}"))?;
    let host = parsed.host_str().unwrap_or("");
    if !is_loopback_host(host) {
        return Err("Local proxy only supports localhost / 127.0.0.1 dev servers.".to_string());
    }
    let upstream_origin = parsed.origin().ascii_serialization();

    let cached = {
        let registry = proxy_registry()
            .lock()
            .map_err(|_| "Proxy registry lock poisoned".to_string())?;
        registry.get(&upstream_origin).cloned()
    };

    let proxy_origin = if let Some(existing) = cached {
        existing
    } else {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .map_err(|err| format!("Failed to bind local proxy: {err}"))?;
        let addr = listener
            .local_addr()
            .map_err(|err| format!("Failed to read proxy address: {err}"))?;
        let proxy_origin = format!("http://127.0.0.1:{}", addr.port());
        let upstream_host = match parsed.port() {
            Some(port) => format!("{host}:{port}"),
            None => host.to_string(),
        };
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(60))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|err| format!("Failed to build proxy client: {err}"))?;
        let state = ProxyState {
            upstream_origin: upstream_origin.clone(),
            upstream_host,
            proxy_origin: proxy_origin.clone(),
            client,
        };
        let router = Router::new().fallback(proxy_handler).with_state(state);
        tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });
        let mut registry = proxy_registry()
            .lock()
            .map_err(|_| "Proxy registry lock poisoned".to_string())?;
        registry
            .entry(upstream_origin)
            .or_insert_with(|| proxy_origin.clone())
            .clone()
    };

    Ok(proxy_target_url(&proxy_origin, &parsed))
}

/// Opens the URL in a standalone Tauri webview window, which is not subject to
/// X-Frame-Options / CSP frame-ancestors restrictions.
pub fn open_in_app_window(app: &AppHandle, raw: &str) -> Result<(), String> {
    let url = normalize_http_url(raw)?;
    let parsed = tauri::Url::parse(&url).map_err(|err| format!("Invalid URL: {err}"))?;
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let label = format!("browser-{:x}", nanos);
    let win = WebviewWindowBuilder::new(app, &label, WebviewUrl::External(parsed))
        .title(format!("Darkdev Browser — {url}"))
        .inner_size(1160.0, 780.0)
        .min_inner_size(640.0, 480.0)
        .resizable(true)
        .decorations(true)
        .center()
        .build()
        .map_err(|err| format!("Failed to open browser window: {err}"))?;
    let _ = win.set_focus();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_localhost_and_domains() {
        assert_eq!(
            normalize_http_url("localhost:5173"),
            Ok("http://localhost:5173/".to_string())
        );
        assert_eq!(
            normalize_http_url("127.0.0.1:3000/app"),
            Ok("http://127.0.0.1:3000/app".to_string())
        );
        assert_eq!(
            normalize_http_url("example.com"),
            Ok("https://example.com/".to_string())
        );
        assert!(normalize_http_url("javascript:alert(1)").is_err());
        assert!(normalize_http_url("file:///etc/passwd").is_err());
        assert!(normalize_http_url("mailto:user@example.com").is_err());
        assert!(normalize_http_url("").is_err());
    }

    #[test]
    fn detects_iframe_blocking_headers() {
        assert!(detect_frame_blocker(Some("DENY"), None).is_some());
        assert!(detect_frame_blocker(Some("SAMEORIGIN"), None).is_some());
        assert!(
            detect_frame_blocker(None, Some("frame-ancestors 'self' https://a.test")).is_some()
        );
        assert!(
            detect_frame_blocker(None, Some("default-src 'self'; frame-ancestors *")).is_none()
        );
        assert!(detect_frame_blocker(None, Some("default-src 'self'")).is_none());
        assert!(detect_frame_blocker(None, None).is_none());
    }

    #[test]
    fn strips_frame_ancestors_from_csp() {
        assert_eq!(
            strip_frame_ancestors("default-src 'self'; frame-ancestors 'none'; script-src 'self'"),
            "default-src 'self'; script-src 'self'"
        );
        assert_eq!(strip_frame_ancestors("frame-ancestors 'self'"), "");
    }

    #[test]
    fn detects_loopback_hosts_and_builds_proxy_targets() {
        assert!(is_loopback_host("localhost"));
        assert!(is_loopback_host("127.0.0.1"));
        assert!(is_loopback_host("::1"));
        assert!(is_loopback_host("[::1]"));
        assert!(!is_loopback_host("example.com"));

        let target = tauri::Url::parse("http://localhost:5173/app?x=1#top").unwrap();
        assert_eq!(
            proxy_target_url("http://127.0.0.1:41000", &target),
            "http://127.0.0.1:41000/app?x=1#top"
        );
    }

    #[tokio::test]
    async fn local_proxy_strips_frame_headers() {
        let upstream = Router::new().fallback(|| async {
            let mut headers = axum::http::HeaderMap::new();
            headers.insert(
                axum::http::header::X_FRAME_OPTIONS,
                HeaderValue::from_static("SAMEORIGIN"),
            );
            headers.insert(
                axum::http::header::CONTENT_SECURITY_POLICY,
                HeaderValue::from_static("default-src 'self'; frame-ancestors 'none'"),
            );
            (headers, "hello from upstream")
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, upstream).await;
        });

        let target = format!("http://127.0.0.1:{}/", addr.port());
        let proxied = start_local_proxy(&target).await.unwrap();
        assert!(proxied.starts_with("http://127.0.0.1:"));

        let client = reqwest::Client::new();
        let response = client.get(&proxied).send().await.unwrap();
        assert_eq!(response.status().as_u16(), 200);
        assert!(response.headers().get("x-frame-options").is_none());
        let csp = response
            .headers()
            .get("content-security-policy")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        assert!(!csp.to_ascii_lowercase().contains("frame-ancestors"));
        assert_eq!(response.text().await.unwrap(), "hello from upstream");
    }
}
