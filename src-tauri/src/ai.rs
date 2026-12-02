use crate::active_window::ActiveApp;
use crate::memory::{ChatRole, ChatTurn};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LlmProvider {
    Gemini,
    OpenAi,
    Anthropic,
    Ollama,
    Antigravity,
}

impl LlmProvider {
    pub fn from_env() -> Self {
        let raw = std::env::var("DARKDEV_LLM_PROVIDER")
            .unwrap_or_else(|_| "gemini".to_string())
            .trim()
            .to_ascii_lowercase();
        Self::parse(&raw)
    }

    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "openai" => Self::OpenAi,
            "anthropic" | "claude" => Self::Anthropic,
            "ollama" | "local" => Self::Ollama,
            "antigravity" | "agy" => Self::Antigravity,
            _ => Self::Gemini,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Gemini => "gemini",
            Self::OpenAi => "openai",
            Self::Anthropic => "anthropic",
            Self::Ollama => "ollama",
            Self::Antigravity => "antigravity",
        }
    }
}

/// Resolves the local Antigravity CLI (`agy`) binary path, including `~/.local/bin/agy`
/// which may not be on `$PATH` when launched from a macOS `.app` bundle.
pub fn resolve_agy_binary() -> String {
    if let Ok(custom) = std::env::var("DARKDEV_AGY_BIN") {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }

    if let Ok(home) = std::env::var("HOME") {
        let candidate = std::path::PathBuf::from(home).join(".local/bin/agy");
        if candidate.is_file() {
            return candidate.to_string_lossy().to_string();
        }
    }

    for path in ["/usr/local/bin/agy", "/opt/homebrew/bin/agy"] {
        if std::path::Path::new(path).is_file() {
            return path.to_string();
        }
    }

    "agy".to_string()
}

/// Unified multi-provider chat entrypoint (Gemini, OpenAI, Anthropic, Ollama).
/// Supports optional Level 4 screenshot (`image_jpeg_b64`) and Studio workspace context.
pub async fn ask_llm(
    prompt: &str,
    history: &[ChatTurn],
    active_app: Option<&ActiveApp>,
    image_jpeg_b64: Option<&str>,
    workspace_context: Option<&str>,
    detailed_mode: bool,
    provider_override: Option<LlmProvider>,
) -> Result<String, String> {
    let provider = provider_override.unwrap_or_else(LlmProvider::from_env);
    let system_text = build_system_instruction(active_app, workspace_context, detailed_mode);

    match provider {
        LlmProvider::Gemini => {
            ask_gemini_internal(prompt, history, &system_text, image_jpeg_b64).await
        }
        LlmProvider::OpenAi => {
            ask_openai(prompt, history, &system_text, image_jpeg_b64).await
        }
        LlmProvider::Anthropic => {
            ask_anthropic(prompt, history, &system_text, image_jpeg_b64).await
        }
        LlmProvider::Ollama => {
            ask_ollama(prompt, history, &system_text, image_jpeg_b64).await
        }
        LlmProvider::Antigravity => {
            ask_antigravity(prompt, history, &system_text).await
        }
    }
}

/// Unified multi-provider streaming chat entrypoint (Gemini, OpenAI, Anthropic, Ollama).
/// Calls `on_chunk` for each text delta as it arrives and returns the full concatenated response.
pub async fn ask_llm_stream<F>(
    prompt: &str,
    history: &[ChatTurn],
    active_app: Option<&ActiveApp>,
    image_jpeg_b64: Option<&str>,
    workspace_context: Option<&str>,
    detailed_mode: bool,
    provider_override: Option<LlmProvider>,
    mut on_chunk: F,
) -> Result<String, String>
where
    F: FnMut(&str),
{
    let provider = provider_override.unwrap_or_else(LlmProvider::from_env);
    let system_text = build_system_instruction(active_app, workspace_context, detailed_mode);

    match provider {
        LlmProvider::Gemini => {
            stream_gemini(prompt, history, &system_text, image_jpeg_b64, &mut on_chunk).await
        }
        LlmProvider::OpenAi => {
            stream_openai(prompt, history, &system_text, image_jpeg_b64, &mut on_chunk).await
        }
        LlmProvider::Anthropic => {
            stream_anthropic(prompt, history, &system_text, image_jpeg_b64, &mut on_chunk).await
        }
        LlmProvider::Ollama => {
            stream_ollama(prompt, history, &system_text, image_jpeg_b64, &mut on_chunk).await
        }
        LlmProvider::Antigravity => {
            stream_antigravity(prompt, history, &system_text, &mut on_chunk).await
        }
    }
}

/// Backward-compatible Quick Prompt chat entrypoint (uses configured `DARKDEV_LLM_PROVIDER`, defaulting to Gemini).
pub async fn ask_gemini(
    prompt: &str,
    history: &[ChatTurn],
    active_app: Option<&ActiveApp>,
    image_jpeg_b64: Option<&str>,
) -> Result<String, String> {
    ask_llm(prompt, history, active_app, image_jpeg_b64, None, false, None).await
}

fn build_system_instruction(
    active_app: Option<&ActiveApp>,
    workspace_context: Option<&str>,
    detailed_mode: bool,
) -> String {
    let mut system_text = if detailed_mode {
        "Kamu adalah Darkdev, asisten AI cyber-developer di dalam Darkdev Studio. Gunakan konteks struktur workspace, simbol kode, dan file aktif bila tersedia untuk memberikan analisis kode yang akurat, terstruktur, dan langsung bisa dipraktikkan dalam Bahasa Indonesia. Terapkan prinsip Ponytail (full mode) untuk setiap solusi kode: YAGNI dulu, utamakan stdlib/fitur native, pilih solusi paling ringkas dan minimum yang bekerja, hindari abstraksi/dependensi/boilerplate yang tidak diminta, dan tandai simplifikasi sengaja dengan komentar `ponytail:`.".to_string()
    } else {
        "Kamu adalah Darkdev, asisten desktop pet kucing cyber-developer yang ramah, cerdas, dan ringkas. Gunakan riwayat percakapan terakhir bila relevan agar jawaban nyambung, tetapi jangan mengarang. Jawab dalam Bahasa Indonesia natural dan singkat (maksimal 2-3 kalimat, tanpa markdown tebal/bullet) agar nyaman dibaca di speech bubble dan dibacakan dengan suara.".to_string()
    };

    if let Some(app) = active_app {
        let mut details = vec![format!("kategori: {}", app.category.as_str())];
        if let Some(title) = app.window_title.as_deref() {
            details.push(format!("judul window: \"{title}\""));
        }
        if let Some(url) = app.url.as_deref() {
            details.push(format!("URL: {url}"));
        }
        if let Some(track) = app.media_track.as_deref() {
            details.push(format!("sedang memutar: \"{track}\""));
        }
        system_text.push_str(&format!(
            " Konteks desktop saat ini: user sedang membuka aplikasi {} ({}). Gunakan konteks ini hanya bila relevan dengan pertanyaan user.",
            app.name,
            details.join(", ")
        ));
    }

    if let Some(ws_ctx) = workspace_context.map(str::trim).filter(|s| !s.is_empty()) {
        system_text.push_str("\n\n=== KONTEKS WORKSPACE ===\n");
        system_text.push_str(ws_ctx);
    }

    system_text
}

async fn ask_gemini_internal(
    prompt: &str,
    history: &[ChatTurn],
    system_text: &str,
    image_jpeg_b64: Option<&str>,
) -> Result<String, String> {
    let api_key = std::env::var("GEMINI_API_KEY")
        .ok()
        .map(|k| k.trim().to_string())
        .filter(|k| !k.is_empty())
        .ok_or_else(|| "GEMINI_API_KEY belum diset di Settings/.env.".to_string())?;

    let model = std::env::var("GEMINI_MODEL")
        .ok()
        .map(|m| m.trim().to_string())
        .filter(|m| !m.is_empty())
        .unwrap_or_else(|| "gemini-3.8-flash".to_string());

    let url = format!(
        "https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent?key={api_key}"
    );

    let body = build_gemini_body(prompt, history, system_text, image_jpeg_b64);

    let client = reqwest::Client::new();
    let res = client
        .post(&url)
        .json(&body)
        .send()
        .await
        .map_err(|err| format!("Gagal menghubungi Gemini API: {err}"))?;

    if !res.status().is_success() {
        let status = res.status();
        let detail = res
            .json::<serde_json::Value>()
            .await
            .ok()
            .and_then(|v| {
                v.pointer("/error/message")
                    .and_then(|m| m.as_str())
                    .map(String::from)
            })
            .unwrap_or_else(|| format!("HTTP {status}"));
        return Err(format!("Gemini API error: {detail}"));
    }

    let json: serde_json::Value = res
        .json()
        .await
        .map_err(|err| format!("Gagal parse respon Gemini: {err}"))?;

    json.pointer("/candidates/0/content/parts/0/text")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Respon Gemini kosong.".to_string())
}

async fn ask_openai(
    prompt: &str,
    history: &[ChatTurn],
    system_text: &str,
    image_jpeg_b64: Option<&str>,
) -> Result<String, String> {
    let api_key = std::env::var("OPENAI_API_KEY")
        .ok()
        .map(|k| k.trim().to_string())
        .filter(|k| !k.is_empty())
        .ok_or_else(|| "OPENAI_API_KEY belum diset di Settings/.env.".to_string())?;

    let model = std::env::var("DARKDEV_LLM_MODEL")
        .ok()
        .map(|m| m.trim().to_string())
        .filter(|m| !m.is_empty())
        .unwrap_or_else(|| "gpt-4o-mini".to_string());

    let body = build_openai_body(&model, prompt, history, system_text, image_jpeg_b64);

    let client = reqwest::Client::new();
    let res = client
        .post("https://api.openai.com/v1/chat/completions")
        .bearer_auth(&api_key)
        .json(&body)
        .send()
        .await
        .map_err(|err| format!("Gagal menghubungi OpenAI API: {err}"))?;

    if !res.status().is_success() {
        let status = res.status();
        let detail = res
            .json::<serde_json::Value>()
            .await
            .ok()
            .and_then(|v| {
                v.pointer("/error/message")
                    .and_then(|m| m.as_str())
                    .map(String::from)
            })
            .unwrap_or_else(|| format!("HTTP {status}"));
        return Err(format!("OpenAI API error: {detail}"));
    }

    let json: serde_json::Value = res
        .json()
        .await
        .map_err(|err| format!("Gagal parse respon OpenAI: {err}"))?;

    json.pointer("/choices/0/message/content")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Respon OpenAI kosong.".to_string())
}

async fn ask_anthropic(
    prompt: &str,
    history: &[ChatTurn],
    system_text: &str,
    image_jpeg_b64: Option<&str>,
) -> Result<String, String> {
    let api_key = std::env::var("ANTHROPIC_API_KEY")
        .ok()
        .map(|k| k.trim().to_string())
        .filter(|k| !k.is_empty())
        .ok_or_else(|| "ANTHROPIC_API_KEY belum diset di Settings/.env.".to_string())?;

    let model = std::env::var("DARKDEV_LLM_MODEL")
        .ok()
        .map(|m| m.trim().to_string())
        .filter(|m| !m.is_empty())
        .unwrap_or_else(|| "claude-3-5-sonnet-latest".to_string());

    let body = build_anthropic_body(&model, prompt, history, system_text, image_jpeg_b64);

    let client = reqwest::Client::new();
    let res = client
        .post("https://api.anthropic.com/v1/messages")
        .header("x-api-key", &api_key)
        .header("anthropic-version", "2023-06-01")
        .json(&body)
        .send()
        .await
        .map_err(|err| format!("Gagal menghubungi Anthropic API: {err}"))?;

    if !res.status().is_success() {
        let status = res.status();
        let detail = res
            .json::<serde_json::Value>()
            .await
            .ok()
            .and_then(|v| {
                v.pointer("/error/message")
                    .and_then(|m| m.as_str())
                    .map(String::from)
            })
            .unwrap_or_else(|| format!("HTTP {status}"));
        return Err(format!("Anthropic API error: {detail}"));
    }

    let json: serde_json::Value = res
        .json()
        .await
        .map_err(|err| format!("Gagal parse respon Anthropic: {err}"))?;

    json.pointer("/content/0/text")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Respon Anthropic kosong.".to_string())
}

async fn ask_ollama(
    prompt: &str,
    history: &[ChatTurn],
    system_text: &str,
    image_jpeg_b64: Option<&str>,
) -> Result<String, String> {
    let base_url = std::env::var("OLLAMA_BASE_URL")
        .ok()
        .map(|u| u.trim().trim_end_matches('/').to_string())
        .filter(|u| !u.is_empty())
        .unwrap_or_else(|| "http://localhost:11434".to_string());

    let model = std::env::var("DARKDEV_LLM_MODEL")
        .ok()
        .map(|m| m.trim().to_string())
        .filter(|m| !m.is_empty())
        .unwrap_or_else(|| "llama3.2".to_string());

    let body = build_ollama_body(&model, prompt, history, system_text, image_jpeg_b64);

    let client = reqwest::Client::new();
    let res = client
        .post(format!("{base_url}/api/chat"))
        .json(&body)
        .send()
        .await
        .map_err(|err| format!("Gagal menghubungi Ollama di {base_url}: {err}"))?;

    if !res.status().is_success() {
        let status = res.status();
        let detail = res.text().await.unwrap_or_else(|_| format!("HTTP {status}"));
        return Err(format!("Ollama error ({status}): {detail}"));
    }

    let json: serde_json::Value = res
        .json()
        .await
        .map_err(|err| format!("Gagal parse respon Ollama: {err}"))?;

    json.pointer("/message/content")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Respon Ollama kosong.".to_string())
}

fn build_gemini_body(
    prompt: &str,
    history: &[ChatTurn],
    system_text: &str,
    image_jpeg_b64: Option<&str>,
) -> serde_json::Value {
    let mut contents: Vec<serde_json::Value> = history
        .iter()
        .map(|turn| {
            let role = match turn.role {
                ChatRole::User => "user",
                ChatRole::Model => "model",
            };
            serde_json::json!({
                "role": role,
                "parts": [{ "text": turn.text }]
            })
        })
        .collect();

    let mut user_parts = vec![serde_json::json!({ "text": prompt })];
    if let Some(b64) = image_jpeg_b64 {
        user_parts.push(serde_json::json!({
            "inline_data": {
                "mime_type": "image/jpeg",
                "data": b64
            }
        }));
    }

    contents.push(serde_json::json!({
        "role": "user",
        "parts": user_parts
    }));

    serde_json::json!({
        "system_instruction": {
            "parts": [{
                "text": system_text
            }]
        },
        "contents": contents
    })
}

fn build_openai_body(
    model: &str,
    prompt: &str,
    history: &[ChatTurn],
    system_text: &str,
    image_jpeg_b64: Option<&str>,
) -> serde_json::Value {
    let mut messages = vec![serde_json::json!({
        "role": "system",
        "content": system_text
    })];

    for turn in history {
        let role = match turn.role {
            ChatRole::User => "user",
            ChatRole::Model => "assistant",
        };
        messages.push(serde_json::json!({
            "role": role,
            "content": turn.text
        }));
    }

    if let Some(b64) = image_jpeg_b64 {
        messages.push(serde_json::json!({
            "role": "user",
            "content": [
                { "type": "text", "text": prompt },
                {
                    "type": "image_url",
                    "image_url": { "url": format!("data:image/jpeg;base64,{b64}") }
                }
            ]
        }));
    } else {
        messages.push(serde_json::json!({
            "role": "user",
            "content": prompt
        }));
    }

    serde_json::json!({
        "model": model,
        "messages": messages
    })
}

fn build_anthropic_body(
    model: &str,
    prompt: &str,
    history: &[ChatTurn],
    system_text: &str,
    image_jpeg_b64: Option<&str>,
) -> serde_json::Value {
    let mut messages: Vec<serde_json::Value> = history
        .iter()
        .map(|turn| {
            let role = match turn.role {
                ChatRole::User => "user",
                ChatRole::Model => "assistant",
            };
            serde_json::json!({
                "role": role,
                "content": turn.text
            })
        })
        .collect();

    if let Some(b64) = image_jpeg_b64 {
        messages.push(serde_json::json!({
            "role": "user",
            "content": [
                {
                    "type": "image",
                    "source": {
                        "type": "base64",
                        "media_type": "image/jpeg",
                        "data": b64
                    }
                },
                { "type": "text", "text": prompt }
            ]
        }));
    } else {
        messages.push(serde_json::json!({
            "role": "user",
            "content": prompt
        }));
    }

    serde_json::json!({
        "model": model,
        "max_tokens": 1024,
        "system": system_text,
        "messages": messages
    })
}

fn build_ollama_body(
    model: &str,
    prompt: &str,
    history: &[ChatTurn],
    system_text: &str,
    image_jpeg_b64: Option<&str>,
) -> serde_json::Value {
    let mut messages = vec![serde_json::json!({
        "role": "system",
        "content": system_text
    })];

    for turn in history {
        let role = match turn.role {
            ChatRole::User => "user",
            ChatRole::Model => "assistant",
        };
        messages.push(serde_json::json!({
            "role": role,
            "content": turn.text
        }));
    }

    let mut user_msg = serde_json::json!({
        "role": "user",
        "content": prompt
    });
    if let Some(b64) = image_jpeg_b64 {
        user_msg["images"] = serde_json::json!([b64]);
    }
    messages.push(user_msg);

    serde_json::json!({
        "model": model,
        "stream": false,
        "messages": messages
    })
}

/// Extracts a text delta from a single SSE `data:` JSON line or Ollama NDJSON line.
pub fn extract_stream_delta(provider: LlmProvider, raw_line: &str) -> Option<String> {
    let trimmed = raw_line.trim();
    if trimmed.is_empty() {
        return None;
    }

    let json_str = if provider == LlmProvider::Ollama {
        trimmed
    } else {
        let data = trimmed.strip_prefix("data:")?.trim();
        if data.is_empty() || data == "[DONE]" {
            return None;
        }
        data
    };

    let val: serde_json::Value = serde_json::from_str(json_str).ok()?;
    let delta = match provider {
        LlmProvider::Gemini => val
            .pointer("/candidates/0/content/parts/0/text")
            .and_then(|v| v.as_str()),
        LlmProvider::OpenAi => val
            .pointer("/choices/0/delta/content")
            .and_then(|v| v.as_str()),
        LlmProvider::Anthropic => {
            if val.get("type").and_then(|v| v.as_str()) == Some("content_block_delta") {
                val.pointer("/delta/text").and_then(|v| v.as_str())
            } else {
                None
            }
        }
        LlmProvider::Ollama => val.pointer("/message/content").and_then(|v| v.as_str()),
        LlmProvider::Antigravity => None,
    };

    delta.filter(|s| !s.is_empty()).map(String::from)
}

async fn consume_response_stream<F>(
    mut res: reqwest::Response,
    provider: LlmProvider,
    on_chunk: &mut F,
) -> Result<String, String>
where
    F: FnMut(&str),
{
    let mut full = String::new();
    let mut buffer = String::new();

    while let Some(bytes) = res
        .chunk()
        .await
        .map_err(|err| format!("Gagal membaca stream {}: {err}", provider.as_str()))?
    {
        buffer.push_str(&String::from_utf8_lossy(&bytes));
        while let Some(nl_idx) = buffer.find('\n') {
            let line = buffer[..nl_idx].to_string();
            buffer.drain(..=nl_idx);
            if let Some(delta) = extract_stream_delta(provider, &line) {
                on_chunk(&delta);
                full.push_str(&delta);
            }
        }
    }

    if !buffer.trim().is_empty() {
        if let Some(delta) = extract_stream_delta(provider, &buffer) {
            on_chunk(&delta);
            full.push_str(&delta);
        }
    }

    let trimmed = full.trim().to_string();
    if trimmed.is_empty() {
        Err(format!("Respon stream {} kosong.", provider.as_str()))
    } else {
        Ok(trimmed)
    }
}

async fn stream_gemini<F>(
    prompt: &str,
    history: &[ChatTurn],
    system_text: &str,
    image_jpeg_b64: Option<&str>,
    on_chunk: &mut F,
) -> Result<String, String>
where
    F: FnMut(&str),
{
    let api_key = std::env::var("GEMINI_API_KEY")
        .ok()
        .map(|k| k.trim().to_string())
        .filter(|k| !k.is_empty())
        .ok_or_else(|| "GEMINI_API_KEY belum diset di Settings/.env.".to_string())?;
    let model = std::env::var("GEMINI_MODEL")
        .ok()
        .map(|m| m.trim().to_string())
        .filter(|m| !m.is_empty())
        .unwrap_or_else(|| "gemini-3.8-flash".to_string());

    let url = format!(
        "https://generativelanguage.googleapis.com/v1beta/models/{model}:streamGenerateContent?alt=sse&key={api_key}"
    );
    let body = build_gemini_body(prompt, history, system_text, image_jpeg_b64);
    let res = reqwest::Client::new()
        .post(&url)
        .json(&body)
        .send()
        .await
        .map_err(|err| format!("Gagal menghubungi Gemini API: {err}"))?;

    if !res.status().is_success() {
        let status = res.status();
        let detail = res
            .json::<serde_json::Value>()
            .await
            .ok()
            .and_then(|v| v.pointer("/error/message").and_then(|m| m.as_str()).map(String::from))
            .unwrap_or_else(|| format!("HTTP {status}"));
        return Err(format!("Gemini API error: {detail}"));
    }

    consume_response_stream(res, LlmProvider::Gemini, on_chunk).await
}

async fn stream_openai<F>(
    prompt: &str,
    history: &[ChatTurn],
    system_text: &str,
    image_jpeg_b64: Option<&str>,
    on_chunk: &mut F,
) -> Result<String, String>
where
    F: FnMut(&str),
{
    let api_key = std::env::var("OPENAI_API_KEY")
        .ok()
        .map(|k| k.trim().to_string())
        .filter(|k| !k.is_empty())
        .ok_or_else(|| "OPENAI_API_KEY belum diset di Settings/.env.".to_string())?;
    let model = std::env::var("DARKDEV_LLM_MODEL")
        .ok()
        .map(|m| m.trim().to_string())
        .filter(|m| !m.is_empty())
        .unwrap_or_else(|| "gpt-4o-mini".to_string());

    let mut body = build_openai_body(&model, prompt, history, system_text, image_jpeg_b64);
    body["stream"] = serde_json::json!(true);

    let res = reqwest::Client::new()
        .post("https://api.openai.com/v1/chat/completions")
        .bearer_auth(&api_key)
        .json(&body)
        .send()
        .await
        .map_err(|err| format!("Gagal menghubungi OpenAI API: {err}"))?;

    if !res.status().is_success() {
        let status = res.status();
        let detail = res
            .json::<serde_json::Value>()
            .await
            .ok()
            .and_then(|v| v.pointer("/error/message").and_then(|m| m.as_str()).map(String::from))
            .unwrap_or_else(|| format!("HTTP {status}"));
        return Err(format!("OpenAI API error: {detail}"));
    }

    consume_response_stream(res, LlmProvider::OpenAi, on_chunk).await
}

async fn stream_anthropic<F>(
    prompt: &str,
    history: &[ChatTurn],
    system_text: &str,
    image_jpeg_b64: Option<&str>,
    on_chunk: &mut F,
) -> Result<String, String>
where
    F: FnMut(&str),
{
    let api_key = std::env::var("ANTHROPIC_API_KEY")
        .ok()
        .map(|k| k.trim().to_string())
        .filter(|k| !k.is_empty())
        .ok_or_else(|| "ANTHROPIC_API_KEY belum diset di Settings/.env.".to_string())?;
    let model = std::env::var("DARKDEV_LLM_MODEL")
        .ok()
        .map(|m| m.trim().to_string())
        .filter(|m| !m.is_empty())
        .unwrap_or_else(|| "claude-3-5-sonnet-latest".to_string());

    let mut body = build_anthropic_body(&model, prompt, history, system_text, image_jpeg_b64);
    body["stream"] = serde_json::json!(true);

    let res = reqwest::Client::new()
        .post("https://api.anthropic.com/v1/messages")
        .header("x-api-key", &api_key)
        .header("anthropic-version", "2023-06-01")
        .json(&body)
        .send()
        .await
        .map_err(|err| format!("Gagal menghubungi Anthropic API: {err}"))?;

    if !res.status().is_success() {
        let status = res.status();
        let detail = res
            .json::<serde_json::Value>()
            .await
            .ok()
            .and_then(|v| v.pointer("/error/message").and_then(|m| m.as_str()).map(String::from))
            .unwrap_or_else(|| format!("HTTP {status}"));
        return Err(format!("Anthropic API error: {detail}"));
    }

    consume_response_stream(res, LlmProvider::Anthropic, on_chunk).await
}

async fn stream_ollama<F>(
    prompt: &str,
    history: &[ChatTurn],
    system_text: &str,
    image_jpeg_b64: Option<&str>,
    on_chunk: &mut F,
) -> Result<String, String>
where
    F: FnMut(&str),
{
    let base_url = std::env::var("OLLAMA_BASE_URL")
        .ok()
        .map(|u| u.trim().trim_end_matches('/').to_string())
        .filter(|u| !u.is_empty())
        .unwrap_or_else(|| "http://localhost:11434".to_string());
    let model = std::env::var("DARKDEV_LLM_MODEL")
        .ok()
        .map(|m| m.trim().to_string())
        .filter(|m| !m.is_empty())
        .unwrap_or_else(|| "llama3.2".to_string());

    let mut body = build_ollama_body(&model, prompt, history, system_text, image_jpeg_b64);
    body["stream"] = serde_json::json!(true);

    let res = reqwest::Client::new()
        .post(format!("{base_url}/api/chat"))
        .json(&body)
        .send()
        .await
        .map_err(|err| format!("Gagal menghubungi Ollama di {base_url}: {err}"))?;

    if !res.status().is_success() {
        let status = res.status();
        let detail = res.text().await.unwrap_or_else(|_| format!("HTTP {status}"));
        return Err(format!("Ollama error ({status}): {detail}"));
    }

    consume_response_stream(res, LlmProvider::Ollama, on_chunk).await
}

fn build_antigravity_prompt(prompt: &str, history: &[ChatTurn], system_text: &str) -> String {
    let mut combined = String::new();
    if !system_text.trim().is_empty() {
        combined.push_str(system_text.trim());
        combined.push_str("\n\n");
    }
    if !history.is_empty() {
        combined.push_str("=== RIWAYAT PERCAKAPAN TERAKHIR ===\n");
        for turn in history.iter().rev().take(6).rev() {
            let role = match turn.role {
                ChatRole::User => "User",
                ChatRole::Model => "Assistant",
            };
            combined.push_str(&format!("{role}: {}\n", turn.text));
        }
        combined.push('\n');
    }
    combined.push_str("Permintaan user:\n");
    combined.push_str(prompt.trim());
    combined
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgyStreamEvent {
    Init {
        conversation_id: String,
    },
    TextDelta(String),
    StepProgress {
        step_type: String,
        state: String,
    },
    FinalResult {
        conversation_id: Option<String>,
        response: String,
        status: String,
    },
}

/// Validates an Antigravity conversation ID before saving or passing to `--resume`.
/// Rejects empty strings, leading `-` (CLI flag injection), and whitespace/control characters.
pub fn is_valid_agy_conversation_id(cid: &str) -> bool {
    let trimmed = cid.trim();
    !trimmed.is_empty()
        && !trimmed.starts_with('-')
        && !trimmed.chars().any(|c| c.is_control() || c.is_whitespace())
}

/// Drains a child process `stderr` pipe in a background thread so the OS pipe buffer
/// can never fill up and deadlock the child, returning at most the last 4 KB.
pub(crate) fn spawn_stderr_drain(
    mut stderr: std::process::ChildStderr,
) -> std::thread::JoinHandle<String> {
    std::thread::spawn(move || {
        use std::io::Read;
        const MAX_STDERR_BYTES: usize = 4096;
        let mut buf = Vec::new();
        let mut chunk = [0u8; 1024];
        while let Ok(n) = stderr.read(&mut chunk) {
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&chunk[..n]);
            if buf.len() > MAX_STDERR_BYTES * 2 {
                let drain_len = buf.len() - MAX_STDERR_BYTES;
                buf.drain(..drain_len);
            }
        }
        if buf.len() > MAX_STDERR_BYTES {
            let drain_len = buf.len() - MAX_STDERR_BYTES;
            buf.drain(..drain_len);
        }
        String::from_utf8_lossy(&buf).trim().to_string()
    })
}

/// Terminates a child process by PID (best-effort, cross-platform).
pub(crate) fn terminate_process_pid(pid: u32) {
    #[cfg(unix)]
    {
        let _ = std::process::Command::new("kill")
            .args(["-TERM", &pid.to_string()])
            .status();
    }
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .status();
    }
}

/// Parses a single NDJSON line from `agy --output-format stream-json`.
pub fn parse_agy_stream_line(raw_line: &str) -> Option<AgyStreamEvent> {
    let trimmed = raw_line.trim();
    if !trimmed.starts_with('{') {
        return None;
    }
    let val: serde_json::Value = serde_json::from_str(trimmed).ok()?;
    let event = val.get("event").and_then(|v| v.as_str())?;

    match event {
        "init" => {
            let cid = val.get("conversation_id").and_then(|v| v.as_str())?.trim();
            if !is_valid_agy_conversation_id(cid) {
                return None;
            }
            Some(AgyStreamEvent::Init {
                conversation_id: cid.to_string(),
            })
        }
        "step_update" => {
            let su = val.get("step_update")?;
            let step_type = su.get("step_type").and_then(|v| v.as_str()).unwrap_or("");
            if let Some(delta) = su.get("text_delta").and_then(|v| v.as_str()) {
                if !delta.is_empty() && step_type == "agent_response" {
                    return Some(AgyStreamEvent::TextDelta(delta.to_string()));
                }
            }
            let state = su.get("state").and_then(|v| v.as_str()).unwrap_or("");
            if !step_type.is_empty() && step_type != "user_input" && step_type != "agent_response" {
                return Some(AgyStreamEvent::StepProgress {
                    step_type: step_type.to_string(),
                    state: state.to_string(),
                });
            }
            None
        }
        "result" => {
            let res = val.get("result")?;
            let cid = res
                .get("conversation_id")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| is_valid_agy_conversation_id(s))
                .map(String::from);
            let response = res
                .get("response")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let status = res
                .get("status")
                .and_then(|v| v.as_str())
                .unwrap_or("SUCCESS")
                .to_string();
            Some(AgyStreamEvent::FinalResult {
                conversation_id: cid,
                response,
                status,
            })
        }
        _ => None,
    }
}

/// Builds the exact `agy` CLI argument list (`--print` takes the prompt value directly).
pub fn build_agy_cli_args(
    full_prompt: &str,
    model: Option<&str>,
    mode: Option<&str>,
    output_format: &str,
    resume_conversation_id: Option<&str>,
    sandbox: bool,
) -> Vec<String> {
    let mut args = vec![
        "--disable-slash-commands".to_string(),
        "--output-format".to_string(),
        output_format.to_string(),
    ];
    if let Some(m) = mode.map(str::trim).filter(|s| !s.is_empty()) {
        args.push("--mode".to_string());
        args.push(m.to_string());
    }
    if sandbox {
        args.push("--sandbox".to_string());
    }
    if let Some(cid) = resume_conversation_id
        .map(str::trim)
        .filter(|s| is_valid_agy_conversation_id(s))
    {
        args.push("--resume".to_string());
        args.push(cid.to_string());
    }
    if let Some(m) = model.map(str::trim).filter(|m| !m.is_empty()) {
        // Ignore leftover OpenAI/Ollama model names when switching to Antigravity
        let lc = m.to_ascii_lowercase();
        let looks_foreign = lc.starts_with("gpt-")
            || lc.starts_with("o1")
            || lc.starts_with("o3")
            || lc.starts_with("llama")
            || lc.starts_with("qwen")
            || lc.starts_with("mistral")
            || lc.starts_with("deepseek");
        if !looks_foreign {
            args.push("--model".to_string());
            args.push(m.to_string());
        }
    }
    args.push("--print".to_string());
    args.push(full_prompt.to_string());
    args
}

async fn ask_antigravity(
    prompt: &str,
    history: &[ChatTurn],
    system_text: &str,
) -> Result<String, String> {
    let agy_bin = resolve_agy_binary();
    let full_prompt = build_antigravity_prompt(prompt, history, system_text);
    let model = std::env::var("DARKDEV_LLM_MODEL")
        .ok()
        .map(|m| m.trim().to_string())
        .filter(|m| !m.is_empty());

    let args = build_agy_cli_args(&full_prompt, model.as_deref(), None, "text", None, false);

    let mut cmd = tokio::process::Command::new(&agy_bin);
    cmd.args(&args);

    let ws = crate::platform::default_workspace_root();
    if !ws.is_empty() && std::path::Path::new(&ws).is_dir() {
        cmd.current_dir(&ws);
    }

    let output = tokio::time::timeout(std::time::Duration::from_secs(180), cmd.output())
        .await
        .map_err(|_| "Antigravity CLI (agy) timeout setelah 180 detik.".to_string())?
        .map_err(|err| {
            format!(
                "Gagal menjalankan Antigravity CLI ('{agy_bin}'): {err}. Pastikan 'agy' terpasang dan sudah login."
            )
        })?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let detail = if !stderr.is_empty() {
            stderr
        } else if !stdout.is_empty() {
            stdout
        } else {
            format!("exit code {:?}", output.status.code())
        };
        return Err(format!("Antigravity CLI error: {detail}"));
    }

    let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if text.is_empty() {
        Err("Respon Antigravity CLI kosong.".to_string())
    } else {
        Ok(text)
    }
}

async fn stream_antigravity<F>(
    prompt: &str,
    history: &[ChatTurn],
    system_text: &str,
    on_chunk: &mut F,
) -> Result<String, String>
where
    F: FnMut(&str),
{
    let agy_bin = resolve_agy_binary();
    let full_prompt = build_antigravity_prompt(prompt, history, system_text);
    let model = std::env::var("DARKDEV_LLM_MODEL")
        .ok()
        .map(|m| m.trim().to_string())
        .filter(|m| !m.is_empty());
    let args = build_agy_cli_args(&full_prompt, model.as_deref(), None, "stream-json", None, false);
    let ws = crate::platform::default_workspace_root();

    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Result<AgyStreamEvent, String>>();
    let child_pid: std::sync::Arc<std::sync::Mutex<Option<u32>>> =
        std::sync::Arc::new(std::sync::Mutex::new(None));
    let child_pid_worker = child_pid.clone();

    std::thread::spawn(move || {
        use std::io::{BufRead, BufReader};
        use std::process::{Command, Stdio};

        let mut cmd = Command::new(&agy_bin);
        cmd.args(&args).stdout(Stdio::piped()).stderr(Stdio::piped());
        if !ws.is_empty() && std::path::Path::new(&ws).is_dir() {
            cmd.current_dir(&ws);
        }

        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(err) => {
                let _ = tx.send(Err(format!(
                    "Gagal menjalankan Antigravity CLI ('{agy_bin}'): {err}"
                )));
                return;
            }
        };

        if let Ok(mut guard) = child_pid_worker.lock() {
            *guard = Some(child.id());
        }

        let stderr_handle = child.stderr.take().map(spawn_stderr_drain);

        if let Some(stdout) = child.stdout.take() {
            let reader = BufReader::new(stdout);
            for line in reader.lines().map_while(Result::ok) {
                if let Some(ev) = parse_agy_stream_line(&line) {
                    let _ = tx.send(Ok(ev));
                }
            }
        }

        let status = child.wait();
        if let Ok(mut guard) = child_pid_worker.lock() {
            *guard = None;
        }
        let stderr_tail = stderr_handle
            .and_then(|h| h.join().ok())
            .unwrap_or_default();

        if let Ok(st) = status {
            if !st.success() {
                let detail = if !stderr_tail.is_empty() {
                    stderr_tail
                } else {
                    format!("exit code {:?}", st.code())
                };
                let _ = tx.send(Err(format!("Antigravity CLI error: {detail}")));
            }
        }
    });

    let mut streamed = String::new();
    let mut final_text = String::new();
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(180);

    loop {
        match tokio::time::timeout_at(deadline, rx.recv()).await {
            Ok(Some(Ok(AgyStreamEvent::TextDelta(delta)))) => {
                on_chunk(&delta);
                streamed.push_str(&delta);
            }
            Ok(Some(Ok(AgyStreamEvent::FinalResult { response, .. }))) => {
                if !response.is_empty() {
                    final_text = response;
                }
            }
            Ok(Some(Ok(_))) => {}
            Ok(Some(Err(err))) => return Err(err),
            Ok(None) => break,
            Err(_) => {
                if let Ok(mut guard) = child_pid.lock() {
                    if let Some(pid) = guard.take() {
                        terminate_process_pid(pid);
                    }
                }
                return Err("Antigravity CLI (agy) stream timeout setelah 180 detik.".to_string());
            }
        }
    }

    let answer = if !streamed.trim().is_empty() {
        streamed.trim().to_string()
    } else if !final_text.is_empty() {
        on_chunk(&final_text);
        final_text
    } else {
        return Err("Respon stream Antigravity CLI kosong.".to_string());
    };

    Ok(answer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::active_window::AppCategory;

    #[test]
    fn builds_single_turn_request_without_history() {
        let sys = build_system_instruction(None, None, false);
        let body = build_gemini_body("halo", &[], &sys, None);
        let contents = body["contents"]
            .as_array()
            .expect("contents should be an array");

        assert_eq!(contents.len(), 1);
        assert_eq!(contents[0]["role"], "user");
        assert_eq!(contents[0]["parts"][0]["text"], "halo");
    }

    #[test]
    fn builds_multi_turn_request_with_history() {
        let history = vec![
            ChatTurn {
                role: ChatRole::User,
                text: "namaku Eko".to_string(),
            },
            ChatTurn {
                role: ChatRole::Model,
                text: "Halo Eko!".to_string(),
            },
        ];

        let sys = build_system_instruction(None, None, false);
        let body = build_gemini_body("siapa namaku?", &history, &sys, None);
        let contents = body["contents"]
            .as_array()
            .expect("contents should be an array");

        assert_eq!(contents.len(), 3);
        assert_eq!(contents[0]["role"], "user");
        assert_eq!(contents[1]["role"], "model");
        assert_eq!(contents[2]["role"], "user");
        assert_eq!(contents[2]["parts"][0]["text"], "siapa namaku?");
    }

    #[test]
    fn includes_active_app_and_workspace_context_across_providers() {
        let app = ActiveApp {
            name: "Visual Studio Code".to_string(),
            bundle_id: Some("com.microsoft.VSCode".to_string()),
            pid: 1234,
            category: AppCategory::Coding,
            window_title: Some("active_window.rs — darkdev-assistant".to_string()),
            url: Some("github.com/GilangMF11/darkdev-assistant".to_string()),
            media_track: Some("Lofi Beats - Chillhop".to_string()),
        };
        let sys = build_system_instruction(Some(&app), Some("src/main.ts: init()"), true);
        assert!(sys.contains("Visual Studio Code"));
        assert!(sys.contains("KONTEKS WORKSPACE"));
        assert!(sys.contains("src/main.ts: init()"));

        let gemini = build_gemini_body("cek", &[], &sys, Some("ZmFrZWpwZw=="));
        assert_eq!(gemini["contents"][0]["parts"][1]["inline_data"]["mime_type"], "image/jpeg");

        let openai = build_openai_body("gpt-4o-mini", "cek", &[], &sys, Some("ZmFrZWpwZw=="));
        assert_eq!(openai["messages"][1]["content"][1]["type"], "image_url");

        let anthropic = build_anthropic_body("claude-3-5-sonnet", "cek", &[], &sys, Some("ZmFrZWpwZw=="));
        assert_eq!(anthropic["messages"][0]["content"][0]["type"], "image");

        let ollama = build_ollama_body("llama3.2", "cek", &[], &sys, Some("ZmFrZWpwZw=="));
        assert_eq!(ollama["messages"][1]["images"][0], "ZmFrZWpwZw==");
    }

    #[test]
    fn extracts_streaming_deltas_for_all_four_providers() {
        assert_eq!(
            extract_stream_delta(
                LlmProvider::Gemini,
                r#"data: {"candidates":[{"content":{"parts":[{"text":"Halo "}]}}]}"#
            ),
            Some("Halo ".to_string())
        );
        assert_eq!(
            extract_stream_delta(
                LlmProvider::OpenAi,
                r#"data: {"choices":[{"delta":{"content":"dunia"}}]}"#
            ),
            Some("dunia".to_string())
        );
        assert_eq!(
            extract_stream_delta(LlmProvider::OpenAi, "data: [DONE]"),
            None
        );
        assert_eq!(
            extract_stream_delta(
                LlmProvider::Anthropic,
                r#"data: {"type":"content_block_delta","delta":{"type":"text_delta","text":"Claude!"}}"#
            ),
            Some("Claude!".to_string())
        );
        assert_eq!(
            extract_stream_delta(
                LlmProvider::Ollama,
                r#"{"message":{"role":"assistant","content":"lokal"},"done":false}"#
            ),
            Some("lokal".to_string())
        );
        assert_eq!(LlmProvider::parse("antigravity"), LlmProvider::Antigravity);
        assert_eq!(LlmProvider::parse("agy"), LlmProvider::Antigravity);
        assert_eq!(LlmProvider::Antigravity.as_str(), "antigravity");

        let args = build_agy_cli_args(
            "halo",
            Some("gemini-4-neon-medium"),
            Some("auto"),
            "stream-json",
            Some("conv-123"),
            true,
        );
        let print_idx = args.iter().position(|a| a == "--print").expect("--print flag");
        assert_eq!(args.get(print_idx + 1).map(String::as_str), Some("halo"));
        assert!(args.contains(&"auto".to_string()));
        assert!(args.contains(&"--sandbox".to_string()));
        assert!(args.contains(&"conv-123".to_string()));

        // Foreign OpenAI/Ollama model names are skipped cleanly
        let skipped = build_agy_cli_args("halo", Some("gpt-4o-mini"), None, "text", None, false);
        assert!(!skipped.contains(&"--model".to_string()));

        // Flag-like resume conversation IDs are rejected to prevent argument injection
        let injected = build_agy_cli_args("halo", None, None, "text", Some("--evil"), false);
        assert!(!injected.contains(&"--resume".to_string()));
        assert!(!is_valid_agy_conversation_id("--evil"));
        assert!(!is_valid_agy_conversation_id("has space"));
        assert!(is_valid_agy_conversation_id("conv_123-abc"));

        // Stream-JSON parser test
        assert_eq!(
            parse_agy_stream_line(r#"{"event":"init","conversation_id":"abc-1"}"#),
            Some(AgyStreamEvent::Init {
                conversation_id: "abc-1".to_string()
            })
        );
        assert_eq!(
            parse_agy_stream_line(r#"{"event":"init","conversation_id":"--flag"}"#),
            None
        );
        assert_eq!(
            parse_agy_stream_line(
                r#"{"event":"step_update","step_update":{"step_type":"agent_response","text_delta":"Halo"}}"#
            ),
            Some(AgyStreamEvent::TextDelta("Halo".to_string()))
        );
    }
}
