use crate::active_window::ActiveApp;
use crate::memory::{ChatRole, ChatTurn};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LlmProvider {
    Gemini,
    OpenAi,
    Anthropic,
    Ollama,
    Antigravity,
    Copilot,
    CommandCode,
    ClaudeCode,
    Codex,
    GeminiCli,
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
        Self::parse_strict(raw).unwrap_or(Self::Gemini)
    }

    /// Strict variant used for user-supplied provider values: unknown input yields `None`
    /// instead of silently falling back to Gemini.
    pub fn parse_strict(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "gemini" => Some(Self::Gemini),
            "openai" => Some(Self::OpenAi),
            "anthropic" | "claude" => Some(Self::Anthropic),
            "ollama" | "local" => Some(Self::Ollama),
            "antigravity" | "agy" => Some(Self::Antigravity),
            "copilot" | "github-copilot" | "gh-copilot" => Some(Self::Copilot),
            "commandcode" | "command-code" | "cmdc" => Some(Self::CommandCode),
            "claude_code" | "claude-code" | "claudecode" => Some(Self::ClaudeCode),
            "codex" | "openai-codex" | "codex-cli" => Some(Self::Codex),
            "gemini_cli" | "gemini-cli" | "geminicli" => Some(Self::GeminiCli),
            _ => None,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Gemini => "gemini",
            Self::OpenAi => "openai",
            Self::Anthropic => "anthropic",
            Self::Ollama => "ollama",
            Self::Antigravity => "antigravity",
            Self::Copilot => "copilot",
            Self::CommandCode => "commandcode",
            Self::ClaudeCode => "claude_code",
            Self::Codex => "codex",
            Self::GeminiCli => "gemini_cli",
        }
    }
}

/// Validates a model identifier to prevent URL path/query injection and CLI flag injection.
pub(crate) fn is_safe_model_id(raw: &str) -> bool {
    !raw.is_empty()
        && raw.chars().count() <= 120
        && !raw.starts_with('-')
        && !raw.contains("..")
        && raw
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | ':' | '/' | '@' | '-'))
}

/// Resolves a model for a single request: explicit override → env → built-in default.
/// Returning `None` for CLI providers means "let the CLI use its own default".
pub(crate) fn resolve_model(
    model_override: Option<&str>,
    env_key: &str,
    default: Option<&str>,
) -> Option<String> {
    model_override
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .map(str::to_string)
        .or_else(|| {
            std::env::var(env_key)
                .ok()
                .map(|m| m.trim().to_string())
                .filter(|m| !m.is_empty())
        })
        .or_else(|| default.map(str::to_string))
}

pub(crate) fn resolve_model_or(
    model_override: Option<&str>,
    env_key: &str,
    default: &str,
) -> String {
    resolve_model(model_override, env_key, Some(default)).unwrap_or_else(|| default.to_string())
}

fn is_agy_foreign_model(m: &str) -> bool {
    let lc = m.to_ascii_lowercase();
    lc.starts_with("gpt-")
        || lc.starts_with("o1")
        || lc.starts_with("o3")
        || lc.starts_with("llama")
        || lc.starts_with("qwen")
        || lc.starts_with("mistral")
        || lc.starts_with("deepseek")
}

fn is_local_ollama_model(m: &str) -> bool {
    let lc = m.to_ascii_lowercase();
    lc.starts_with("llama")
        || lc.starts_with("qwen")
        || lc.starts_with("mistral")
        || lc.starts_with("deepseek")
        || lc.contains(':')
}

fn push_cli_model_arg(
    args: &mut Vec<String>,
    model: Option<&str>,
    explicit_model: bool,
    ignore_global: fn(&str) -> bool,
) {
    if let Some(m) = model.map(str::trim).filter(|m| is_safe_model_id(m)) {
        if explicit_model || !ignore_global(m) {
            args.push("--model".to_string());
            args.push(m.to_string());
        }
    }
}

/// Handle pembatalan ringan untuk chat streaming non-agent (HTTP & CLI child process).
#[derive(Default)]
pub struct StreamCancelHandle {
    cancelled: std::sync::atomic::AtomicBool,
    notify: tokio::sync::Notify,
    child_pid: std::sync::Mutex<Option<u32>>,
}

impl StreamCancelHandle {
    pub fn cancel(&self) {
        self.cancelled
            .store(true, std::sync::atomic::Ordering::SeqCst);
        if let Ok(mut guard) = self.child_pid.lock() {
            if let Some(pid) = guard.take() {
                terminate_process_pid(pid);
            }
        }
        self.notify.notify_waiters();
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(std::sync::atomic::Ordering::SeqCst)
    }

    pub fn set_child_pid(&self, pid: Option<u32>) {
        if let Some(p) = pid {
            if self.is_cancelled() {
                terminate_process_pid(p);
                return;
            }
        }
        if let Ok(mut guard) = self.child_pid.lock() {
            *guard = pid;
        }
        if let Some(p) = pid {
            if self.is_cancelled() {
                if let Ok(mut guard) = self.child_pid.lock() {
                    if *guard == Some(p) {
                        *guard = None;
                    }
                }
                terminate_process_pid(p);
            }
        }
    }

    pub fn clear_child_pid(&self, pid: u32) {
        if let Ok(mut guard) = self.child_pid.lock() {
            if *guard == Some(pid) {
                *guard = None;
            }
        }
    }

    pub async fn cancelled(&self) {
        if self.is_cancelled() {
            return;
        }
        let notified = self.notify.notified();
        if self.is_cancelled() {
            return;
        }
        notified.await;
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
        LlmProvider::OpenAi => ask_openai(prompt, history, &system_text, image_jpeg_b64).await,
        LlmProvider::Anthropic => {
            ask_anthropic(prompt, history, &system_text, image_jpeg_b64).await
        }
        LlmProvider::Ollama => ask_ollama(prompt, history, &system_text, image_jpeg_b64).await,
        LlmProvider::Antigravity => ask_antigravity(prompt, history, &system_text).await,
        LlmProvider::Copilot => ask_copilot(prompt, history, &system_text).await,
        LlmProvider::CommandCode => ask_commandcode(prompt, history, &system_text).await,
        LlmProvider::ClaudeCode | LlmProvider::Codex | LlmProvider::GeminiCli => {
            ask_generic_cli(provider, prompt, history, &system_text, None).await
        }
    }
}

/// Unified multi-provider streaming chat entrypoint (backward-compatible wrapper without cancel token).
pub async fn ask_llm_stream<F>(
    prompt: &str,
    history: &[ChatTurn],
    active_app: Option<&ActiveApp>,
    image_jpeg_b64: Option<&str>,
    workspace_context: Option<&str>,
    detailed_mode: bool,
    provider_override: Option<LlmProvider>,
    model_override: Option<&str>,
    on_chunk: F,
) -> Result<String, String>
where
    F: FnMut(&str),
{
    ask_llm_stream_cancellable(
        prompt,
        history,
        active_app,
        image_jpeg_b64,
        workspace_context,
        detailed_mode,
        provider_override,
        model_override,
        None,
        on_chunk,
    )
    .await
}

/// Unified multi-provider streaming chat entrypoint with optional cancellation handle.
pub async fn ask_llm_stream_cancellable<F>(
    prompt: &str,
    history: &[ChatTurn],
    active_app: Option<&ActiveApp>,
    image_jpeg_b64: Option<&str>,
    workspace_context: Option<&str>,
    detailed_mode: bool,
    provider_override: Option<LlmProvider>,
    model_override: Option<&str>,
    cancel: Option<std::sync::Arc<StreamCancelHandle>>,
    mut on_chunk: F,
) -> Result<String, String>
where
    F: FnMut(&str),
{
    let provider = provider_override.unwrap_or_else(LlmProvider::from_env);
    let system_text = build_system_instruction(active_app, workspace_context, detailed_mode);

    match provider {
        LlmProvider::Gemini => {
            stream_gemini(
                prompt,
                history,
                &system_text,
                model_override,
                image_jpeg_b64,
                cancel.as_deref(),
                &mut on_chunk,
            )
            .await
        }
        LlmProvider::OpenAi => {
            stream_openai(
                prompt,
                history,
                &system_text,
                model_override,
                image_jpeg_b64,
                cancel.as_deref(),
                &mut on_chunk,
            )
            .await
        }
        LlmProvider::Anthropic => {
            stream_anthropic(
                prompt,
                history,
                &system_text,
                model_override,
                image_jpeg_b64,
                cancel.as_deref(),
                &mut on_chunk,
            )
            .await
        }
        LlmProvider::Ollama => {
            stream_ollama(
                prompt,
                history,
                &system_text,
                model_override,
                image_jpeg_b64,
                cancel.as_deref(),
                &mut on_chunk,
            )
            .await
        }
        LlmProvider::Antigravity => {
            stream_antigravity(
                prompt,
                history,
                &system_text,
                model_override,
                cancel,
                &mut on_chunk,
            )
            .await
        }
        LlmProvider::Copilot => {
            stream_copilot(
                prompt,
                history,
                &system_text,
                model_override,
                cancel,
                &mut on_chunk,
            )
            .await
        }
        LlmProvider::CommandCode => {
            stream_commandcode(
                prompt,
                history,
                &system_text,
                model_override,
                cancel,
                &mut on_chunk,
            )
            .await
        }
        LlmProvider::ClaudeCode | LlmProvider::Codex | LlmProvider::GeminiCli => {
            stream_generic_cli(
                provider,
                prompt,
                history,
                &system_text,
                model_override,
                false,
                cancel,
                &mut on_chunk,
            )
            .await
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
    ask_llm(
        prompt,
        history,
        active_app,
        image_jpeg_b64,
        None,
        false,
        None,
    )
    .await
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
        .ok_or_else(|| "GEMINI_API_KEY is not set in Settings/.env.".to_string())?;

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
        .map_err(|err| format!("Failed to contact Gemini API: {err}"))?;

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
        .map_err(|err| format!("Failed to parse Gemini response: {err}"))?;

    json.pointer("/candidates/0/content/parts/0/text")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Empty Gemini response.".to_string())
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
        .ok_or_else(|| "OPENAI_API_KEY is not set in Settings/.env.".to_string())?;

    let model = std::env::var("DARKDEV_LLM_MODEL")
        .ok()
        .map(|m| m.trim().to_string())
        .filter(|m| !m.is_empty())
        .unwrap_or_else(|| "gpt-4o-mini".to_string());

    let body = build_openai_body(&model, prompt, history, system_text, image_jpeg_b64);

    let client = reqwest::Client::new();
    let res = client
        .post(openai_chat_completions_url())
        .bearer_auth(&api_key)
        .json(&body)
        .send()
        .await
        .map_err(|err| format!("Failed to contact OpenAI API: {err}"))?;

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
        .map_err(|err| format!("Failed to parse OpenAI response: {err}"))?;

    json.pointer("/choices/0/message/content")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Empty OpenAI response.".to_string())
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
        .ok_or_else(|| "ANTHROPIC_API_KEY is not set in Settings/.env.".to_string())?;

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
        .map_err(|err| format!("Failed to contact Anthropic API: {err}"))?;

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
        .map_err(|err| format!("Failed to parse Anthropic response: {err}"))?;

    json.pointer("/content/0/text")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Empty Anthropic response.".to_string())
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
        .map_err(|err| format!("Failed to contact Ollama at {base_url}: {err}"))?;

    if !res.status().is_success() {
        let status = res.status();
        let detail = res
            .text()
            .await
            .unwrap_or_else(|_| format!("HTTP {status}"));
        return Err(format!("Ollama error ({status}): {detail}"));
    }

    let json: serde_json::Value = res
        .json()
        .await
        .map_err(|err| format!("Failed to parse Ollama response: {err}"))?;

    json.pointer("/message/content")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Empty Ollama response.".to_string())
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

fn build_openai_chat_completions_url(base_url: Option<&str>) -> String {
    let trimmed = base_url
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("https://api.openai.com/v1")
        .trim_end_matches('/');
    if trimmed.ends_with("/chat/completions") {
        trimmed.to_string()
    } else {
        format!("{trimmed}/chat/completions")
    }
}

fn openai_chat_completions_url() -> String {
    let env_url = std::env::var("OPENAI_BASE_URL").ok();
    build_openai_chat_completions_url(env_url.as_deref())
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
        LlmProvider::Antigravity
        | LlmProvider::Copilot
        | LlmProvider::CommandCode
        | LlmProvider::ClaudeCode
        | LlmProvider::Codex
        | LlmProvider::GeminiCli => None,
    };

    delta.filter(|s| !s.is_empty()).map(String::from)
}

async fn consume_response_stream<F>(
    mut res: reqwest::Response,
    provider: LlmProvider,
    cancel: Option<&StreamCancelHandle>,
    on_chunk: &mut F,
) -> Result<String, String>
where
    F: FnMut(&str),
{
    let mut full = String::new();
    let mut buffer = String::new();

    loop {
        if cancel.is_some_and(StreamCancelHandle::is_cancelled) {
            return Ok(full.trim().to_string());
        }

        let next_chunk = if let Some(handle) = cancel {
            tokio::select! {
                _ = handle.cancelled() => {
                    return Ok(full.trim().to_string());
                }
                chunk = res.chunk() => chunk,
            }
        } else {
            res.chunk().await
        };

        let Some(bytes) = next_chunk
            .map_err(|err| format!("Failed to read {} stream: {err}", provider.as_str()))?
        else {
            break;
        };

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
        if cancel.is_some_and(StreamCancelHandle::is_cancelled) {
            Ok(String::new())
        } else {
            Err(format!("Empty {} stream response.", provider.as_str()))
        }
    } else {
        Ok(trimmed)
    }
}

async fn stream_gemini<F>(
    prompt: &str,
    history: &[ChatTurn],
    system_text: &str,
    model_override: Option<&str>,
    image_jpeg_b64: Option<&str>,
    cancel: Option<&StreamCancelHandle>,
    on_chunk: &mut F,
) -> Result<String, String>
where
    F: FnMut(&str),
{
    let api_key = std::env::var("GEMINI_API_KEY")
        .ok()
        .map(|k| k.trim().to_string())
        .filter(|k| !k.is_empty())
        .ok_or_else(|| "GEMINI_API_KEY is not set in Settings/.env.".to_string())?;
    let model = resolve_model_or(model_override, "GEMINI_MODEL", "gemini-3.8-flash");
    if !is_safe_model_id(&model) || model.contains('/') {
        return Err(format!("Invalid Gemini model name: '{model}'."));
    }

    let url = format!(
        "https://generativelanguage.googleapis.com/v1beta/models/{model}:streamGenerateContent?alt=sse"
    );
    let body = build_gemini_body(prompt, history, system_text, image_jpeg_b64);
    let res = reqwest::Client::new()
        .post(&url)
        .header("x-goog-api-key", &api_key)
        .json(&body)
        .send()
        .await
        .map_err(|err| format!("Failed to contact Gemini API: {err}"))?;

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

    consume_response_stream(res, LlmProvider::Gemini, cancel, on_chunk).await
}

async fn stream_openai<F>(
    prompt: &str,
    history: &[ChatTurn],
    system_text: &str,
    model_override: Option<&str>,
    image_jpeg_b64: Option<&str>,
    cancel: Option<&StreamCancelHandle>,
    on_chunk: &mut F,
) -> Result<String, String>
where
    F: FnMut(&str),
{
    let api_key = std::env::var("OPENAI_API_KEY")
        .ok()
        .map(|k| k.trim().to_string())
        .filter(|k| !k.is_empty())
        .ok_or_else(|| "OPENAI_API_KEY is not set in Settings/.env.".to_string())?;
    let model = resolve_model_or(model_override, "DARKDEV_LLM_MODEL", "gpt-4o-mini");

    let mut body = build_openai_body(&model, prompt, history, system_text, image_jpeg_b64);
    body["stream"] = serde_json::json!(true);

    let res = reqwest::Client::new()
        .post(openai_chat_completions_url())
        .bearer_auth(&api_key)
        .json(&body)
        .send()
        .await
        .map_err(|err| format!("Failed to contact OpenAI API: {err}"))?;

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

    consume_response_stream(res, LlmProvider::OpenAi, cancel, on_chunk).await
}

async fn stream_anthropic<F>(
    prompt: &str,
    history: &[ChatTurn],
    system_text: &str,
    model_override: Option<&str>,
    image_jpeg_b64: Option<&str>,
    cancel: Option<&StreamCancelHandle>,
    on_chunk: &mut F,
) -> Result<String, String>
where
    F: FnMut(&str),
{
    let api_key = std::env::var("ANTHROPIC_API_KEY")
        .ok()
        .map(|k| k.trim().to_string())
        .filter(|k| !k.is_empty())
        .ok_or_else(|| "ANTHROPIC_API_KEY is not set in Settings/.env.".to_string())?;
    let model = resolve_model_or(
        model_override,
        "DARKDEV_LLM_MODEL",
        "claude-3-5-sonnet-latest",
    );

    let mut body = build_anthropic_body(&model, prompt, history, system_text, image_jpeg_b64);
    body["stream"] = serde_json::json!(true);

    let res = reqwest::Client::new()
        .post("https://api.anthropic.com/v1/messages")
        .header("x-api-key", &api_key)
        .header("anthropic-version", "2023-06-01")
        .json(&body)
        .send()
        .await
        .map_err(|err| format!("Failed to contact Anthropic API: {err}"))?;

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

    consume_response_stream(res, LlmProvider::Anthropic, cancel, on_chunk).await
}

async fn stream_ollama<F>(
    prompt: &str,
    history: &[ChatTurn],
    system_text: &str,
    model_override: Option<&str>,
    image_jpeg_b64: Option<&str>,
    cancel: Option<&StreamCancelHandle>,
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
    let model = resolve_model_or(model_override, "DARKDEV_LLM_MODEL", "llama3.2");

    let mut body = build_ollama_body(&model, prompt, history, system_text, image_jpeg_b64);
    body["stream"] = serde_json::json!(true);

    let res = reqwest::Client::new()
        .post(format!("{base_url}/api/chat"))
        .json(&body)
        .send()
        .await
        .map_err(|err| format!("Failed to contact Ollama at {base_url}: {err}"))?;

    if !res.status().is_success() {
        let status = res.status();
        let detail = res
            .text()
            .await
            .unwrap_or_else(|_| format!("HTTP {status}"));
        return Err(format!("Ollama error ({status}): {detail}"));
    }

    consume_response_stream(res, LlmProvider::Ollama, cancel, on_chunk).await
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
        let mut cmd = std::process::Command::new("taskkill");
        cmd.args(["/PID", &pid.to_string(), "/T", "/F"]);
        let _ = crate::platform::hide_console_window(&mut cmd).status();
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
            if step_type == "agent_response" {
                if let Some(delta) = su
                    .get("text_delta")
                    .or_else(|| su.get("text"))
                    .and_then(|v| v.as_str())
                {
                    if !delta.is_empty() {
                        return Some(AgyStreamEvent::TextDelta(delta.to_string()));
                    }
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
                .or_else(|| res.get("text"))
                .or_else(|| res.get("error"))
                .or_else(|| res.get("message"))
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
        "error" => {
            let msg = val
                .get("error")
                .or_else(|| val.get("message"))
                .and_then(|v| v.as_str())
                .unwrap_or("Antigravity CLI error")
                .trim()
                .to_string();
            Some(AgyStreamEvent::FinalResult {
                conversation_id: None,
                response: msg,
                status: "ERROR".to_string(),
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
    skip_permissions: bool,
    explicit_model: bool,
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
    if skip_permissions {
        args.push("--dangerously-skip-permissions".to_string());
    }
    if let Some(cid) = resume_conversation_id
        .map(str::trim)
        .filter(|s| is_valid_agy_conversation_id(s))
    {
        args.push("--resume".to_string());
        args.push(cid.to_string());
    }
    push_cli_model_arg(&mut args, model, explicit_model, is_agy_foreign_model);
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

    // In headless `--print` mode with closed stdin, `agy` auto-denies even `read_file`
    // unless permissions are auto-approved; pair `--mode plan` + `--sandbox` to keep
    // chat/analysis read-only while allowing workspace inspection.
    let args = build_agy_cli_args(
        &full_prompt,
        model.as_deref(),
        Some("plan"),
        "text",
        None,
        true,
        true,
        false,
    );

    let mut cmd = tokio::process::Command::new(&agy_bin);
    cmd.args(&args).stdin(std::process::Stdio::null());
    crate::platform::hide_console_window_tokio(&mut cmd);

    let ws = crate::platform::default_workspace_root();
    if !ws.is_empty() && std::path::Path::new(&ws).is_dir() {
        cmd.current_dir(&ws);
    }

    let output = tokio::time::timeout(std::time::Duration::from_secs(600), cmd.output())
        .await
        .map_err(|_| "Antigravity CLI (agy) timed out after 600 seconds.".to_string())?
        .map_err(|err| {
            format!(
                "Failed to run Antigravity CLI ('{agy_bin}'): {err}. Make sure 'agy' is installed and logged in."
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
        Err("Empty Antigravity CLI response.".to_string())
    } else {
        Ok(text)
    }
}

async fn stream_antigravity<F>(
    prompt: &str,
    history: &[ChatTurn],
    system_text: &str,
    model_override: Option<&str>,
    cancel: Option<std::sync::Arc<StreamCancelHandle>>,
    on_chunk: &mut F,
) -> Result<String, String>
where
    F: FnMut(&str),
{
    let agy_bin = resolve_agy_binary();
    let full_prompt = build_antigravity_prompt(prompt, history, system_text);
    let model = resolve_model(model_override, "DARKDEV_LLM_MODEL", None);
    // In headless `--print` mode with closed stdin, `agy` auto-denies even `read_file`
    // unless permissions are auto-approved; pair `--mode plan` + `--sandbox` to keep
    // chat/analysis read-only while allowing workspace inspection.
    let args = build_agy_cli_args(
        &full_prompt,
        model.as_deref(),
        Some("plan"),
        "stream-json",
        None,
        true,
        true,
        model_override.is_some(),
    );
    let ws = crate::platform::default_workspace_root();

    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Result<AgyStreamEvent, String>>();
    let child_pid: std::sync::Arc<std::sync::Mutex<Option<u32>>> =
        std::sync::Arc::new(std::sync::Mutex::new(None));
    let child_pid_worker = child_pid.clone();
    let cancel_worker = cancel.clone();

    std::thread::spawn(move || {
        use std::io::{BufRead, BufReader};
        use std::process::{Command, Stdio};

        let mut cmd = Command::new(&agy_bin);
        cmd.args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        crate::platform::hide_console_window(&mut cmd);
        if !ws.is_empty() && std::path::Path::new(&ws).is_dir() {
            cmd.current_dir(&ws);
        }

        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(err) => {
                let _ = tx.send(Err(format!(
                    "Failed to run Antigravity CLI ('{agy_bin}'): {err}"
                )));
                return;
            }
        };

        let pid = child.id();
        if let Ok(mut guard) = child_pid_worker.lock() {
            *guard = Some(pid);
        }
        if let Some(ref handle) = cancel_worker {
            handle.set_child_pid(Some(pid));
        }

        let stderr_handle = child.stderr.take().map(spawn_stderr_drain);
        let mut saw_json_event = false;
        let mut plain_lines: Vec<String> = Vec::new();

        if let Some(stdout) = child.stdout.take() {
            let reader = BufReader::new(stdout);
            for line in reader.lines().map_while(Result::ok) {
                if let Some(ev) = parse_agy_stream_line(&line) {
                    saw_json_event = true;
                    if tx.send(Ok(ev)).is_err() {
                        let _ = child.kill();
                        break;
                    }
                } else {
                    let trimmed = line.trim();
                    if !trimmed.is_empty() && !trimmed.starts_with('{') {
                        plain_lines.push(line);
                    }
                }
            }
        }

        let status = child.wait();
        if let Ok(mut guard) = child_pid_worker.lock() {
            *guard = None;
        }
        if let Some(ref handle) = cancel_worker {
            handle.clear_child_pid(pid);
        }
        let stderr_tail = stderr_handle
            .and_then(|h| h.join().ok())
            .unwrap_or_default();

        let was_cancelled = cancel_worker
            .as_deref()
            .is_some_and(StreamCancelHandle::is_cancelled);
        if let Ok(st) = status {
            if !st.success() && !was_cancelled {
                let detail = if !stderr_tail.is_empty() {
                    stderr_tail
                } else if !plain_lines.is_empty() {
                    plain_lines.join("\n")
                } else {
                    format!("exit code {:?}", st.code())
                };
                let _ = tx.send(Err(format!("Antigravity CLI error: {detail}")));
            } else if !saw_json_event && !plain_lines.is_empty() {
                let _ = tx.send(Ok(AgyStreamEvent::FinalResult {
                    conversation_id: None,
                    response: plain_lines.join("\n").trim().to_string(),
                    status: "SUCCESS".to_string(),
                }));
            } else if !stderr_tail.is_empty() && !was_cancelled {
                let _ = tx.send(Ok(AgyStreamEvent::FinalResult {
                    conversation_id: None,
                    response: String::new(),
                    status: format!("EMPTY ({})", stderr_tail.lines().last().unwrap_or("")),
                }));
            }
        }
    });

    let mut streamed = String::new();
    let mut final_text = String::new();
    let mut final_status = String::new();
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(600);

    loop {
        if cancel
            .as_deref()
            .is_some_and(StreamCancelHandle::is_cancelled)
        {
            return Ok(streamed.trim().to_string());
        }
        let next_msg = if let Some(ref handle) = cancel {
            tokio::select! {
                _ = handle.cancelled() => {
                    return Ok(streamed.trim().to_string());
                }
                res = tokio::time::timeout_at(deadline, rx.recv()) => res,
            }
        } else {
            tokio::time::timeout_at(deadline, rx.recv()).await
        };
        match next_msg {
            Ok(Some(Ok(AgyStreamEvent::TextDelta(delta)))) => {
                on_chunk(&delta);
                streamed.push_str(&delta);
            }
            Ok(Some(Ok(AgyStreamEvent::FinalResult {
                response, status, ..
            }))) => {
                if !status.is_empty() {
                    final_status = status.clone();
                }
                if status.eq_ignore_ascii_case("ERROR") && !response.is_empty() {
                    return Err(format!("Antigravity CLI error: {response}"));
                }
                if !response.is_empty() {
                    final_text = response;
                }
            }
            Ok(Some(Ok(_))) => {}
            Ok(Some(Err(err))) => {
                if cancel
                    .as_deref()
                    .is_some_and(StreamCancelHandle::is_cancelled)
                {
                    return Ok(streamed.trim().to_string());
                }
                return Err(err);
            }
            Ok(None) => break,
            Err(_) => {
                if let Ok(mut guard) = child_pid.lock() {
                    if let Some(pid) = guard.take() {
                        terminate_process_pid(pid);
                    }
                }
                return Err("Antigravity CLI (agy) stream timed out after 600 seconds.".to_string());
            }
        }
    }

    let answer = if !streamed.trim().is_empty() {
        streamed.trim().to_string()
    } else if !final_text.is_empty() {
        on_chunk(&final_text);
        final_text
    } else if cancel
        .as_deref()
        .is_some_and(StreamCancelHandle::is_cancelled)
    {
        String::new()
    } else if !final_status.is_empty() {
        return Err(format!(
            "Empty Antigravity CLI stream response (status: {final_status})."
        ));
    } else {
        return Err("Empty Antigravity CLI stream response.".to_string());
    };

    Ok(answer)
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgyModelInfo {
    pub id: String,
    pub label: String,
}

/// Parses stdout from `agy models` (handling carriage-return spinner prefixes).
pub fn parse_agy_models_output(raw: &str) -> Vec<AgyModelInfo> {
    let mut models = Vec::new();
    let mut seen = std::collections::HashSet::new();

    for raw_line in raw.lines() {
        // Spinner frames overwrite using `\r`; keep the final segment after the last `\r`.
        let segment = raw_line.rsplit('\r').next().unwrap_or(raw_line).trim();
        if segment.is_empty()
            || segment.starts_with("Fetching ")
            || segment.contains("Fetching available models")
        {
            continue;
        }
        let mut parts = segment.splitn(2, char::is_whitespace);
        let id = parts.next().unwrap_or("").trim();
        let label = parts.next().unwrap_or("").trim();
        if id.is_empty()
            || id.starts_with('-')
            || !id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
            || !id.contains('-')
        {
            continue;
        }
        if seen.insert(id.to_string()) {
            models.push(AgyModelInfo {
                id: id.to_string(),
                label: if label.is_empty() {
                    id.to_string()
                } else {
                    label.to_string()
                },
            });
        }
    }
    models
}

/// Queries `agy models` to return all models currently available on the user's Antigravity account.
pub async fn list_agy_models() -> Result<Vec<AgyModelInfo>, String> {
    let agy_bin = resolve_agy_binary();
    let mut cmd = tokio::process::Command::new(&agy_bin);
    cmd.arg("models");
    crate::platform::hide_console_window_tokio(&mut cmd);
    let output = tokio::time::timeout(std::time::Duration::from_secs(20), cmd.output())
        .await
        .map_err(|_| "Timeout fetching Antigravity models (agy models).".to_string())?
        .map_err(|err| format!("Failed to run `{agy_bin} models`: {err}"))?;

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let parsed = parse_agy_models_output(&stdout);

    if !parsed.is_empty() {
        return Ok(parsed);
    }
    if !output.status.success() {
        let detail = stderr.trim();
        return Err(if detail.is_empty() {
            format!("`agy models` failed (exit {:?}).", output.status.code())
        } else {
            format!("`agy models` failed: {detail}")
        });
    }
    Err("No Antigravity models found from `agy models`.".to_string())
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CopilotAuthStatus {
    pub installed: bool,
    pub authenticated: bool,
    pub binary_path: String,
    pub version: Option<String>,
    pub account: Option<String>,
    pub detail: String,
}

/// Resolves the local GitHub Copilot CLI (`copilot`) binary path, including common Homebrew,
/// npm global, and `~/.local/bin` locations that may not be on `$PATH` inside a `.app` bundle.
pub fn resolve_copilot_binary() -> String {
    if let Ok(custom) = std::env::var("DARKDEV_COPILOT_BIN") {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }

    if let Ok(home) = std::env::var("HOME") {
        for rel in [".local/bin/copilot", ".npm-global/bin/copilot"] {
            let candidate = std::path::PathBuf::from(&home).join(rel);
            if candidate.is_file() {
                return candidate.to_string_lossy().to_string();
            }
        }
    }

    for path in ["/opt/homebrew/bin/copilot", "/usr/local/bin/copilot"] {
        if std::path::Path::new(path).is_file() {
            return path.to_string();
        }
    }

    "copilot".to_string()
}

/// Strips `//` and `/* */` comments from JSONC files (e.g. `~/.copilot/config.json`).
pub fn strip_json_comments(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.trim_start_matches('\u{feff}').chars().peekable();
    let mut in_string = false;
    let mut escape = false;
    while let Some(c) = chars.next() {
        if in_string {
            out.push(c);
            if escape {
                escape = false;
            } else if c == '\\' {
                escape = true;
            } else if c == '"' {
                in_string = false;
            }
            continue;
        }
        if c == '"' {
            in_string = true;
            out.push(c);
            continue;
        }
        if c == '/' {
            match chars.peek().copied() {
                Some('/') => {
                    chars.next();
                    while let Some(next) = chars.next() {
                        if next == '\n' {
                            out.push('\n');
                            break;
                        }
                    }
                    continue;
                }
                Some('*') => {
                    chars.next();
                    let mut prev = ' ';
                    while let Some(next) = chars.next() {
                        if prev == '*' && next == '/' {
                            break;
                        }
                        prev = next;
                    }
                    continue;
                }
                _ => {
                    out.push(c);
                    continue;
                }
            }
        }
        out.push(c);
    }
    out
}

/// Extracts the logged-in GitHub username from `~/.copilot/config.json` (if present).
/// The real file is JSONC (leading `//` comments) and uses camelCase keys (`loggedInUsers`).
pub fn parse_copilot_config_user(raw_json: &str) -> Option<String> {
    let cleaned = strip_json_comments(raw_json);
    let val: serde_json::Value = serde_json::from_str(&cleaned).ok()?;
    let extract_login = |entry: &serde_json::Value| {
        entry
            .get("login")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    for key in ["lastLoggedInUser", "last_logged_in_user"] {
        if let Some(login) = val.get(key).and_then(extract_login) {
            return Some(login);
        }
    }
    for key in ["loggedInUsers", "logged_in_users"] {
        if let Some(arr) = val.get(key).and_then(|v| v.as_array()) {
            for entry in arr {
                if let Some(login) = extract_login(entry) {
                    return Some(login);
                }
            }
        }
    }
    None
}

/// Checks whether the official GitHub Copilot CLI is installed and authenticated.
pub async fn check_copilot_auth_status() -> CopilotAuthStatus {
    let binary_path = resolve_copilot_binary();

    let mut ver_cmd = tokio::process::Command::new(&binary_path);
    ver_cmd.arg("--version");
    crate::platform::hide_console_window_tokio(&mut ver_cmd);
    let version_out =
        tokio::time::timeout(std::time::Duration::from_secs(5), ver_cmd.output()).await;

    let (installed, version, install_err) = match version_out {
        Ok(Ok(out)) => {
            let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            let combined = format!("{stdout}\n{stderr}");
            if combined.contains("GitHub Copilot CLI was not found") || !out.status.success() {
                (
                    false,
                    None,
                    "GitHub Copilot CLI is not installed. Install it with `brew install copilot-cli` or `npm i -g @github/copilot`."
                        .to_string(),
                )
            } else {
                let first_line = stdout.lines().next().unwrap_or("").trim().to_string();
                (
                    true,
                    if first_line.is_empty() {
                        None
                    } else {
                        Some(first_line)
                    },
                    String::new(),
                )
            }
        }
        Ok(Err(_)) | Err(_) => (
            false,
            None,
            "GitHub Copilot CLI not found. Install it with `brew install copilot-cli` or `npm i -g @github/copilot`."
                .to_string(),
        ),
    };

    if !installed {
        return CopilotAuthStatus {
            installed: false,
            authenticated: false,
            binary_path,
            version: None,
            account: None,
            detail: install_err,
        };
    }

    // 1. Token env var (official Copilot CLI auth)
    for var in ["COPILOT_GITHUB_TOKEN", "GH_TOKEN", "GITHUB_TOKEN"] {
        if let Ok(tok) = std::env::var(var) {
            if !tok.trim().is_empty() {
                return CopilotAuthStatus {
                    installed: true,
                    authenticated: true,
                    binary_path,
                    version,
                    account: Some(format!("env:{var}")),
                    detail: format!("Authenticated via {var}."),
                };
            }
        }
    }

    // 2. `~/.copilot/config.json` written by `copilot login`
    if let Ok(home) = std::env::var("HOME") {
        let cfg_path = std::path::PathBuf::from(home).join(".copilot/config.json");
        if let Ok(raw) = std::fs::read_to_string(&cfg_path) {
            if let Some(user) = parse_copilot_config_user(&raw) {
                return CopilotAuthStatus {
                    installed: true,
                    authenticated: true,
                    binary_path,
                    version,
                    account: Some(user.clone()),
                    detail: format!("Signed in as @{user}."),
                };
            }
        }
    }

    // 3. Fallback: `gh auth status`
    let mut gh_cmd = tokio::process::Command::new("gh");
    gh_cmd.args(["auth", "status"]);
    crate::platform::hide_console_window_tokio(&mut gh_cmd);
    if let Ok(Ok(gh_out)) =
        tokio::time::timeout(std::time::Duration::from_secs(4), gh_cmd.output()).await
    {
        if gh_out.status.success() {
            return CopilotAuthStatus {
                installed: true,
                authenticated: true,
                binary_path,
                version,
                account: Some("gh-cli".to_string()),
                detail: "Authenticated via GitHub CLI (`gh auth`).".to_string(),
            };
        }
    }

    CopilotAuthStatus {
        installed: true,
        authenticated: false,
        binary_path,
        version,
        account: None,
        detail: "Copilot CLI is installed but not logged in. Click 'Login Copilot' for official GitHub authentication."
            .to_string(),
    }
}

/// Launches the official interactive `copilot login` flow in a native terminal window.
pub fn start_copilot_login() -> Result<String, String> {
    let bin = resolve_copilot_binary();
    if bin.is_empty()
        || bin.chars().any(|c| {
            c.is_control()
                || matches!(
                    c,
                    '"' | '\'' | '&' | '|' | ';' | '`' | '$' | '%' | '^' | '<' | '>'
                )
        })
    {
        return Err(
            "GitHub Copilot CLI binary path is invalid or contains forbidden characters."
                .to_string(),
        );
    }
    let escaped = bin.replace('\'', "'\\''");
    let cmd_str = format!("'{escaped}' login");

    #[cfg(target_os = "macos")]
    {
        let script = format!(
            "tell application \"Terminal\"\nactivate\ndo script \"{}\"\nend tell",
            cmd_str.replace('\\', "\\\\").replace('"', "\\\"")
        );
        let status = std::process::Command::new("osascript")
            .args(["-e", &script])
            .status()
            .map_err(|err| format!("Failed to open Terminal for Copilot login: {err}"))?;
        if status.success() {
            return Ok(
                "Terminal opened to run `copilot login`. Finish GitHub login in the browser, then click 'Check Auth'."
                    .to_string(),
            );
        }
        return Err(
            "Failed to launch Terminal. Run `copilot login` manually in a terminal."
                .to_string(),
        );
    }

    #[cfg(target_os = "windows")]
    {
        let status = std::process::Command::new("cmd")
            .args(["/C", "start", "cmd", "/K", &format!("\"{bin}\" login")])
            .status()
            .map_err(|err| format!("Failed to open Command Prompt: {err}"))?;
        if status.success() {
            return Ok(
                "Command Prompt opened for `copilot login`. Finish GitHub login, then click 'Check Auth'."
                    .to_string(),
            );
        }
        return Err(
            "Failed to launch Command Prompt. Run `copilot login` manually.".to_string(),
        );
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let launched = std::process::Command::new("x-terminal-emulator")
            .args(["-e", "sh", "-c", &format!("{cmd_str}; exec sh")])
            .spawn()
            .or_else(|_| {
                std::process::Command::new("gnome-terminal")
                    .args(["--", "sh", "-c", &format!("{cmd_str}; exec sh")])
                    .spawn()
            });
        match launched {
            Ok(_) => Ok(
                "Terminal opened to run `copilot login`. Finish GitHub login, then click 'Check Auth'."
                    .to_string(),
            ),
            Err(_) => Err(
                "Cannot open a terminal automatically. Run `copilot login` manually in a terminal."
                    .to_string(),
            ),
        }
    }
}

/// Builds the official `copilot` CLI argument list for non-interactive chat or agent execution.
pub fn build_copilot_cli_args(
    full_prompt: &str,
    model: Option<&str>,
    allow_all_tools: bool,
    explicit_model: bool,
) -> Vec<String> {
    let mut args = Vec::new();
    if allow_all_tools {
        args.push("--allow-all-tools".to_string());
    }
    push_cli_model_arg(&mut args, model, explicit_model, is_local_ollama_model);
    let safe_prompt = if full_prompt.starts_with('-') {
        format!(" {full_prompt}")
    } else {
        full_prompt.to_string()
    };
    args.push("-p".to_string());
    args.push(safe_prompt);
    args
}

async fn ask_copilot(
    prompt: &str,
    history: &[ChatTurn],
    system_text: &str,
) -> Result<String, String> {
    let bin = resolve_copilot_binary();
    let full_prompt = build_antigravity_prompt(prompt, history, system_text);
    let model = std::env::var("DARKDEV_LLM_MODEL")
        .ok()
        .map(|m| m.trim().to_string())
        .filter(|m| !m.is_empty());
    let args = build_copilot_cli_args(&full_prompt, model.as_deref(), false, false);

    let mut cmd = tokio::process::Command::new(&bin);
    cmd.args(&args);
    crate::platform::hide_console_window_tokio(&mut cmd);

    let ws = crate::platform::default_workspace_root();
    if !ws.is_empty() && std::path::Path::new(&ws).is_dir() {
        cmd.current_dir(&ws);
    }

    let output = tokio::time::timeout(std::time::Duration::from_secs(180), cmd.output())
        .await
        .map_err(|_| "GitHub Copilot CLI timed out after 180 seconds.".to_string())?
        .map_err(|err| {
            format!(
                "Failed to run GitHub Copilot CLI ('{bin}'): {err}. Make sure `copilot` is installed and logged in (`copilot login`)."
            )
        })?;

    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();

    if !output.status.success() {
        if stdout.contains("GitHub Copilot CLI was not found")
            || stderr.contains("GitHub Copilot CLI was not found")
        {
            return Err(
                "GitHub Copilot CLI is not installed. Install it with `brew install copilot-cli` or `npm i -g @github/copilot`, then run `copilot login`."
                    .to_string(),
            );
        }
        let detail = if !stderr.is_empty() {
            stderr
        } else if !stdout.is_empty() {
            stdout
        } else {
            format!("exit code {:?}", output.status.code())
        };
        return Err(format!("GitHub Copilot CLI error: {detail}"));
    }

    if stdout.is_empty() {
        Err("Empty GitHub Copilot CLI response.".to_string())
    } else {
        Ok(stdout)
    }
}

async fn stream_copilot<F>(
    prompt: &str,
    history: &[ChatTurn],
    system_text: &str,
    model_override: Option<&str>,
    cancel: Option<std::sync::Arc<StreamCancelHandle>>,
    on_chunk: &mut F,
) -> Result<String, String>
where
    F: FnMut(&str),
{
    let bin = resolve_copilot_binary();
    let full_prompt = build_antigravity_prompt(prompt, history, system_text);
    let model = resolve_model(model_override, "DARKDEV_LLM_MODEL", None);
    let args = build_copilot_cli_args(
        &full_prompt,
        model.as_deref(),
        false,
        model_override.is_some(),
    );
    let ws = crate::platform::default_workspace_root();

    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Result<String, String>>();
    let child_pid: std::sync::Arc<std::sync::Mutex<Option<u32>>> =
        std::sync::Arc::new(std::sync::Mutex::new(None));
    let child_pid_worker = child_pid.clone();
    let cancel_worker = cancel.clone();

    // ponytail: intentionally keep this worker inline instead of abstracting with agent::run_copilot_agent_turn
    std::thread::spawn(move || {
        use std::io::{BufRead, BufReader};
        use std::process::{Command, Stdio};

        let mut cmd = Command::new(&bin);
        cmd.args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        crate::platform::hide_console_window(&mut cmd);
        if !ws.is_empty() && std::path::Path::new(&ws).is_dir() {
            cmd.current_dir(&ws);
        }

        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(err) => {
                let _ = tx.send(Err(format!(
                    "Failed to run GitHub Copilot CLI ('{bin}'): {err}. Make sure `copilot` is installed and logged in (`copilot login`)."
                )));
                return;
            }
        };

        let pid = child.id();
        if let Ok(mut guard) = child_pid_worker.lock() {
            *guard = Some(pid);
        }
        if let Some(ref handle) = cancel_worker {
            handle.set_child_pid(Some(pid));
        }

        let stderr_handle = child.stderr.take().map(spawn_stderr_drain);

        let mut saw_not_found = false;
        if let Some(stdout) = child.stdout.take() {
            let reader = BufReader::new(stdout);
            for line in reader.lines().map_while(Result::ok) {
                if line.contains("GitHub Copilot CLI was not found") {
                    saw_not_found = true;
                }
                if tx.send(Ok(format!("{line}\n"))).is_err() {
                    let _ = child.kill();
                    break;
                }
            }
        }

        let status = child.wait();
        if let Ok(mut guard) = child_pid_worker.lock() {
            *guard = None;
        }
        if let Some(ref handle) = cancel_worker {
            handle.clear_child_pid(pid);
        }
        let stderr_text = stderr_handle
            .and_then(|h| h.join().ok())
            .unwrap_or_default();

        let was_cancelled = cancel_worker
            .as_deref()
            .is_some_and(StreamCancelHandle::is_cancelled);
        if let Ok(st) = status {
            if !st.success() && !was_cancelled {
                if saw_not_found || stderr_text.contains("GitHub Copilot CLI was not found") {
                    let _ = tx.send(Err(
                        "GitHub Copilot CLI is not installed. Install it with `brew install copilot-cli` or `npm i -g @github/copilot`, then run `copilot login`."
                            .to_string(),
                    ));
                    return;
                }
                let detail = if !stderr_text.is_empty() {
                    stderr_text
                } else {
                    format!("exit code {:?}", st.code())
                };
                let _ = tx.send(Err(format!("GitHub Copilot CLI error: {detail}")));
            }
        }
    });

    let mut full = String::new();
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(180);

    loop {
        if cancel
            .as_deref()
            .is_some_and(StreamCancelHandle::is_cancelled)
        {
            return Ok(full.trim().to_string());
        }
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            if let Ok(mut guard) = child_pid.lock() {
                if let Some(pid) = guard.take() {
                    terminate_process_pid(pid);
                }
            }
            return Err("GitHub Copilot CLI stream timed out after 180 seconds.".to_string());
        }
        let next_msg = if let Some(ref handle) = cancel {
            tokio::select! {
                _ = handle.cancelled() => {
                    return Ok(full.trim().to_string());
                }
                res = tokio::time::timeout(remaining, rx.recv()) => res,
            }
        } else {
            tokio::time::timeout(remaining, rx.recv()).await
        };
        match next_msg {
            Ok(Some(Ok(chunk))) => {
                on_chunk(&chunk);
                full.push_str(&chunk);
            }
            Ok(Some(Err(err))) => {
                if cancel
                    .as_deref()
                    .is_some_and(StreamCancelHandle::is_cancelled)
                {
                    return Ok(full.trim().to_string());
                }
                return Err(err);
            }
            Ok(None) => break,
            Err(_) => {
                if let Ok(mut guard) = child_pid.lock() {
                    if let Some(pid) = guard.take() {
                        terminate_process_pid(pid);
                    }
                }
                return Err("GitHub Copilot CLI stream timed out after 180 seconds.".to_string());
            }
        }
    }

    let trimmed = full.trim().to_string();
    if trimmed.is_empty() {
        if cancel
            .as_deref()
            .is_some_and(StreamCancelHandle::is_cancelled)
        {
            Ok(String::new())
        } else {
            Err("Empty GitHub Copilot CLI stream response.".to_string())
        }
    } else {
        Ok(trimmed)
    }
}

// === Command Code CLI Integration ===

pub type CommandCodeModelInfo = AgyModelInfo;

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandCodeAuthStatus {
    pub installed: bool,
    pub authenticated: bool,
    pub binary_path: String,
    pub version: Option<String>,
    pub credential_source: Option<String>,
    pub detail: String,
}

/// Menghapus ANSI escape sequences (CSI/OSC) dan segmen spinner sebelum `\r`.
pub fn strip_ansi_str(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            match chars.peek().copied() {
                Some('[') => {
                    chars.next();
                    while let Some(ch) = chars.next() {
                        if ('@'..='~').contains(&ch) {
                            break;
                        }
                    }
                }
                Some(']') => {
                    chars.next();
                    while let Some(ch) = chars.next() {
                        if ch == '\x07' {
                            break;
                        }
                        if ch == '\x1b' && chars.peek() == Some(&'\\') {
                            chars.next();
                            break;
                        }
                    }
                }
                Some(_) => {
                    chars.next();
                }
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Resolves binary Command Code CLI lintas OS (`cmd` di macOS/Linux, `cmdc` di Windows)
/// serta lokasi umum agar tetap terdeteksi dari macOS `.app` bundle.
pub fn resolve_commandcode_binary() -> String {
    if let Ok(custom) = std::env::var("DARKDEV_COMMANDCODE_BIN") {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            return crate::platform::expand_tilde_path(trimmed);
        }
    }

    #[cfg(target_os = "windows")]
    let bin_name = "cmdc";
    #[cfg(not(target_os = "windows"))]
    let bin_name = "cmd";

    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
        let home_path = std::path::PathBuf::from(home);
        for rel in [
            format!(".local/bin/{bin_name}"),
            format!(".npm-global/bin/{bin_name}"),
        ] {
            let candidate = home_path.join(rel);
            if candidate.is_file() {
                return candidate.to_string_lossy().to_string();
            }
        }
    }

    #[cfg(not(target_os = "windows"))]
    for path in ["/opt/homebrew/bin/cmd", "/usr/local/bin/cmd"] {
        if std::path::Path::new(path).is_file() {
            return path.to_string();
        }
    }

    bin_name.to_string()
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn is_forbidden_windows_cmd_exe(bin: &str) -> bool {
    let trimmed = bin.trim();
    let base = trimmed
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(trimmed)
        .to_ascii_lowercase();
    base == "cmd" || base == "cmd.exe"
}

/// Parses a single NDJSON line from `cmd -p --output-format json` (`text_delta` events only).
pub fn parse_commandcode_text_delta(raw_line: &str) -> Option<String> {
    let trimmed = raw_line.trim();
    if !trimmed.starts_with('{') {
        return None;
    }
    let val: serde_json::Value = serde_json::from_str(trimmed).ok()?;
    let event = val.get("event")?;
    if event.get("type").and_then(|v| v.as_str()) != Some("text_delta") {
        return None;
    }
    event
        .get("delta")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(String::from)
}

/// Memvalidasi path binary Command Code CLI dari karakter kontrol/metakarakter shell.
pub fn validate_commandcode_binary_path(bin: &str) -> Result<(), String> {
    let trimmed = bin.trim();
    if trimmed.is_empty()
        || trimmed.chars().any(|c| {
            c.is_control()
                || matches!(
                    c,
                    '"' | '\'' | '&' | '|' | ';' | '`' | '$' | '%' | '^' | '<' | '>'
                )
        })
    {
        return Err(
            "Command Code CLI binary path is invalid or contains forbidden characters."
                .to_string(),
        );
    }

    #[cfg(target_os = "windows")]
    if is_forbidden_windows_cmd_exe(trimmed) {
        return Err(
            "On Windows, use the `cmdc` binary for Command Code CLI to avoid clashing with `cmd.exe`."
                .to_string(),
        );
    }

    Ok(())
}

pub(crate) fn redact_secret_value(text: &str, secret: &str) -> String {
    let key = secret.trim();
    if key.len() >= 6 && text.contains(key) {
        text.replace(key, "[REDACTED]")
    } else {
        text.to_string()
    }
}

/// Menghapus nilai `COMMAND_CODE_API_KEY` dari teks error/log agar tidak bocor ke UI.
pub fn redact_commandcode_secrets(text: &str) -> String {
    match std::env::var("COMMAND_CODE_API_KEY") {
        Ok(key) => redact_secret_value(text, &key),
        Err(_) => text.to_string(),
    }
}

/// Menyusun argumen CLI Command Code (`--trust`, `--skip-onboarding`, mode izin, `--output-format`,
/// `--model <id>` opsional, lalu `-p <prompt>` di akhir) sekaligus memblokir model lokal Ollama,
/// flag injection, dan prompt leading-dash.
pub fn build_commandcode_cli_args_with_options(
    full_prompt: &str,
    model: Option<&str>,
    allow_all_tools: bool,
    json_output: bool,
    explicit_model: bool,
) -> Vec<String> {
    let mut args = vec!["--trust".to_string(), "--skip-onboarding".to_string()];
    if allow_all_tools {
        // Headless `-p` mode withholds mutating tools and blocks on prompts unless both
        // `--yolo` (alias for `--dangerously-skip-permissions`) and `--tools-all` are passed.
        args.push("--yolo".to_string());
        args.push("--tools-all".to_string());
    } else {
        args.push("--plan".to_string());
    }
    if json_output {
        args.push("--output-format".to_string());
        args.push("json".to_string());
    }
    push_cli_model_arg(&mut args, model, explicit_model, is_local_ollama_model);
    let safe_prompt = if full_prompt.starts_with('-') {
        format!(" {full_prompt}")
    } else {
        full_prompt.to_string()
    };
    args.push("-p".to_string());
    args.push(safe_prompt);
    args
}

/// Mem-parse output `cmd --list-models` dengan sanitasi ANSI dan spinner `\r`.
pub fn parse_commandcode_models_output(raw: &str) -> Vec<CommandCodeModelInfo> {
    let cleaned = strip_ansi_str(raw);
    let mut models = Vec::new();
    let mut seen = std::collections::HashSet::new();

    for raw_line in cleaned.lines() {
        let segment = raw_line.rsplit('\r').next().unwrap_or(raw_line).trim();
        let segment = segment
            .trim_start_matches(|c: char| matches!(c, '•' | '*' | '▸' | '>' | '✓' | '✔'))
            .trim();
        if segment.is_empty() {
            continue;
        }
        let lc = segment.to_ascii_lowercase();
        if lc.starts_with("fetching")
            || lc.starts_with("loading")
            || lc.starts_with("available model")
            || lc.starts_with("models:")
            || lc.starts_with("model ")
            || lc.starts_with("usage:")
            || segment.chars().all(|c| matches!(c, '-' | '=' | '─' | ' '))
        {
            continue;
        }

        let mut parts = segment.splitn(2, char::is_whitespace);
        let raw_id = parts.next().unwrap_or("").trim().trim_end_matches(':');
        let label = parts
            .next()
            .unwrap_or("")
            .trim()
            .trim_start_matches(['-', '–', '—', ':'])
            .trim();

        if raw_id.is_empty()
            || raw_id.starts_with('-')
            || raw_id.len() < 3
            || !(raw_id.contains('-') || raw_id.contains('/') || raw_id.contains('.'))
            || !raw_id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '/' | '@'))
        {
            continue;
        }

        if seen.insert(raw_id.to_string()) {
            models.push(CommandCodeModelInfo {
                id: raw_id.to_string(),
                label: if label.is_empty() {
                    raw_id.to_string()
                } else {
                    label.to_string()
                },
            });
        }
    }

    models
}

fn has_valid_commandcode_auth_file() -> bool {
    let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) else {
        return false;
    };
    let auth_path = std::path::PathBuf::from(home).join(".commandcode/auth.json");
    let Ok(raw) = std::fs::read_to_string(&auth_path) else {
        return false;
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return false;
    };
    match val {
        serde_json::Value::Object(map) => !map.is_empty(),
        _ => false,
    }
}

/// Memeriksa status instalasi dan autentikasi Command Code CLI secara aman.
pub async fn check_commandcode_auth_status() -> CommandCodeAuthStatus {
    let binary_path = resolve_commandcode_binary();
    if let Err(err) = validate_commandcode_binary_path(&binary_path) {
        return CommandCodeAuthStatus {
            installed: false,
            authenticated: false,
            binary_path,
            version: None,
            credential_source: None,
            detail: err,
        };
    }

    let mut ver_cmd = tokio::process::Command::new(&binary_path);
    ver_cmd.arg("--version");
    crate::platform::hide_console_window_tokio(&mut ver_cmd);
    let version_out =
        tokio::time::timeout(std::time::Duration::from_secs(5), ver_cmd.output()).await;

    let (installed, version, install_err) = match version_out {
        Ok(Ok(out)) => {
            let stdout = strip_ansi_str(&String::from_utf8_lossy(&out.stdout))
                .trim()
                .to_string();
            let stderr = strip_ansi_str(&String::from_utf8_lossy(&out.stderr))
                .trim()
                .to_string();
            let combined_lc = format!("{stdout}\n{stderr}").to_ascii_lowercase();
            let looks_like_windows_cmd = combined_lc.contains("microsoft windows");
            if !out.status.success() || looks_like_windows_cmd {
                (
                    false,
                    None,
                    "Install with: npm i -g command-code (or set Command Code CLI Path in API Keys)."
                        .to_string(),
                )
            } else {
                let first_line = stdout.lines().next().unwrap_or("").trim().to_string();
                (
                    true,
                    if first_line.is_empty() {
                        None
                    } else {
                        Some(first_line)
                    },
                    String::new(),
                )
            }
        }
        Ok(Err(_)) | Err(_) => (
            false,
            None,
            "Install with: npm i -g command-code (or set Command Code CLI Path in API Keys)."
                .to_string(),
        ),
    };

    if !installed {
        return CommandCodeAuthStatus {
            installed: false,
            authenticated: false,
            binary_path,
            version: None,
            credential_source: None,
            detail: install_err,
        };
    }

    let ver_prefix = version
        .as_deref()
        .map(|v| format!("Command Code {v} · "))
        .unwrap_or_else(|| "Command Code CLI · ".to_string());

    // 1. Cek COMMAND_CODE_API_KEY
    if let Ok(key) = std::env::var("COMMAND_CODE_API_KEY") {
        if !key.trim().is_empty() {
            return CommandCodeAuthStatus {
                installed: true,
                authenticated: true,
                binary_path,
                version,
                credential_source: Some("COMMAND_CODE_API_KEY".to_string()),
                detail: format!("{ver_prefix}Credential: COMMAND_CODE_API_KEY"),
            };
        }
    }

    // 2. Cek ~/.commandcode/auth.json
    if has_valid_commandcode_auth_file() {
        return CommandCodeAuthStatus {
            installed: true,
            authenticated: true,
            binary_path,
            version,
            credential_source: Some("~/.commandcode/auth.json".to_string()),
            detail: format!("{ver_prefix}Credential: ~/.commandcode/auth.json"),
        };
    }

    // 3. Fallback: `<bin> status` (timeout 4s)
    let mut status_cmd = tokio::process::Command::new(&binary_path);
    status_cmd.arg("status");
    crate::platform::hide_console_window_tokio(&mut status_cmd);
    if let Ok(Ok(st_out)) =
        tokio::time::timeout(std::time::Duration::from_secs(4), status_cmd.output()).await
    {
        if st_out.status.success() {
            let combined_lc = format!(
                "{}\n{}",
                String::from_utf8_lossy(&st_out.stdout),
                String::from_utf8_lossy(&st_out.stderr)
            )
            .to_ascii_lowercase();
            let explicitly_logged_out = combined_lc.contains("not logged in")
                || combined_lc.contains("not authenticated")
                || combined_lc.contains("unauthenticated")
                || combined_lc.contains("belum login");
            if !explicitly_logged_out {
                return CommandCodeAuthStatus {
                    installed: true,
                    authenticated: true,
                    binary_path,
                    version,
                    credential_source: Some("cmd status".to_string()),
                    detail: format!("{ver_prefix}Credential: cmd status"),
                };
            }
        }
    }

    CommandCodeAuthStatus {
        installed: true,
        authenticated: false,
        binary_path,
        version,
        credential_source: None,
        detail: format!(
            "{ver_prefix}installed. Run login or enter the Command Code API Key in API Keys."
        ),
    }
}

/// Membuka terminal sistem native untuk menjalankan `<bin> login`.
pub fn start_commandcode_login() -> Result<String, String> {
    let bin = resolve_commandcode_binary();
    validate_commandcode_binary_path(&bin)?;

    let escaped = bin.replace('\'', "'\\''");
    let cmd_str = format!("'{escaped}' login");

    #[cfg(target_os = "macos")]
    {
        let script = format!(
            "tell application \"Terminal\"\nactivate\ndo script \"{}\"\nend tell",
            cmd_str.replace('\\', "\\\\").replace('"', "\\\"")
        );
        let status = std::process::Command::new("osascript")
            .args(["-e", &script])
            .status()
            .map_err(|err| format!("Failed to open Terminal for Command Code login: {err}"))?;
        if status.success() {
            return Ok(
                "Terminal opened to run Command Code CLI login. Finish login, then click 'Check Auth'."
                    .to_string(),
            );
        }
        return Err(
            "Failed to launch Terminal. Run `cmd login` manually in a terminal."
                .to_string(),
        );
    }

    #[cfg(target_os = "windows")]
    {
        let status = std::process::Command::new("cmd")
            .args(["/C", "start", "cmd", "/K", &format!("\"{bin}\" login")])
            .status()
            .map_err(|err| format!("Failed to open Command Prompt: {err}"))?;
        if status.success() {
            return Ok(
                "Command Prompt opened for Command Code CLI login (`cmdc login`). Finish login, then click 'Check Auth'."
                    .to_string(),
            );
        }
        return Err(
            "Failed to launch Command Prompt. Run `cmdc login` manually.".to_string(),
        );
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let launched = std::process::Command::new("x-terminal-emulator")
            .args(["-e", "sh", "-c", &format!("{cmd_str}; exec sh")])
            .spawn()
            .or_else(|_| {
                std::process::Command::new("gnome-terminal")
                    .args(["--", "sh", "-c", &format!("{cmd_str}; exec sh")])
                    .spawn()
            });
        match launched {
            Ok(_) => Ok(
                "Terminal opened to run Command Code CLI login. Finish login, then click 'Check Auth'."
                    .to_string(),
            ),
            Err(_) => Err(
                "Cannot open a terminal automatically. Run `cmd login` manually in a terminal."
                    .to_string(),
            ),
        }
    }
}

/// Mengambil daftar model dari `<bin> --list-models`.
pub async fn list_commandcode_models() -> Result<Vec<CommandCodeModelInfo>, String> {
    let bin = resolve_commandcode_binary();
    validate_commandcode_binary_path(&bin)?;

    let mut cmd = tokio::process::Command::new(&bin);
    cmd.arg("--list-models");
    crate::platform::hide_console_window_tokio(&mut cmd);

    let output = tokio::time::timeout(std::time::Duration::from_secs(20), cmd.output())
        .await
        .map_err(|_| {
            "Timeout fetching Command Code CLI models (--list-models).".to_string()
        })?
        .map_err(|err| {
            redact_commandcode_secrets(&format!(
                "Failed to run Command Code CLI ('{bin}' --list-models): {err}"
            ))
        })?;

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let parsed = parse_commandcode_models_output(&stdout);
    if !parsed.is_empty() {
        return Ok(parsed);
    }
    if !output.status.success() {
        let detail = redact_commandcode_secrets(strip_ansi_str(&stderr).trim());
        return Err(if detail.is_empty() {
            format!(
                "Command Code `--list-models` failed (exit {:?}).",
                output.status.code()
            )
        } else {
            format!("Command Code `--list-models` failed: {detail}")
        });
    }
    Err("No models found from `cmd --list-models`. You can still type a model ID manually.".to_string())
}

async fn ask_commandcode(
    prompt: &str,
    history: &[ChatTurn],
    system_text: &str,
) -> Result<String, String> {
    let bin = resolve_commandcode_binary();
    validate_commandcode_binary_path(&bin)?;
    let full_prompt = build_antigravity_prompt(prompt, history, system_text);
    let model = std::env::var("DARKDEV_LLM_MODEL")
        .ok()
        .map(|m| m.trim().to_string())
        .filter(|m| !m.is_empty());
    let args = build_commandcode_cli_args_with_options(
        &full_prompt,
        model.as_deref(),
        false,
        false,
        false,
    );

    let mut cmd = tokio::process::Command::new(&bin);
    cmd.args(&args).stdin(std::process::Stdio::null());
    crate::platform::hide_console_window_tokio(&mut cmd);

    let ws = crate::platform::default_workspace_root();
    if !ws.is_empty() && std::path::Path::new(&ws).is_dir() {
        cmd.current_dir(&ws);
    }

    let output = tokio::time::timeout(std::time::Duration::from_secs(600), cmd.output())
        .await
        .map_err(|_| "Command Code CLI timed out after 600 seconds.".to_string())?
        .map_err(|err| {
            redact_commandcode_secrets(&format!(
                "Failed to run Command Code CLI ('{bin}'): {err}. Make sure `command-code` is installed (`npm i -g command-code`) and logged in."
            ))
        })?;

    let stdout = strip_ansi_str(&String::from_utf8_lossy(&output.stdout))
        .trim()
        .to_string();
    let stderr = strip_ansi_str(&String::from_utf8_lossy(&output.stderr))
        .trim()
        .to_string();

    if !output.status.success() {
        let raw_detail = if !stderr.is_empty() {
            stderr
        } else if !stdout.is_empty() {
            stdout
        } else {
            format!("exit code {:?}", output.status.code())
        };
        let detail = redact_commandcode_secrets(&raw_detail);
        return Err(format!("Command Code CLI error: {detail}"));
    }

    if stdout.is_empty() {
        Err("Empty Command Code CLI response.".to_string())
    } else {
        Ok(stdout)
    }
}

async fn stream_commandcode<F>(
    prompt: &str,
    history: &[ChatTurn],
    system_text: &str,
    model_override: Option<&str>,
    cancel: Option<std::sync::Arc<StreamCancelHandle>>,
    on_chunk: &mut F,
) -> Result<String, String>
where
    F: FnMut(&str),
{
    let bin = resolve_commandcode_binary();
    validate_commandcode_binary_path(&bin)?;
    let full_prompt = build_antigravity_prompt(prompt, history, system_text);
    let model = resolve_model(model_override, "DARKDEV_LLM_MODEL", None);
    let args = build_commandcode_cli_args_with_options(
        &full_prompt,
        model.as_deref(),
        false,
        true,
        model_override.is_some(),
    );
    let ws = crate::platform::default_workspace_root();

    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Result<String, String>>();
    let child_pid: std::sync::Arc<std::sync::Mutex<Option<u32>>> =
        std::sync::Arc::new(std::sync::Mutex::new(None));
    let child_pid_worker = child_pid.clone();
    let cancel_worker = cancel.clone();

    // ponytail: worker thread khusus Command Code CLI (tanpa trait runner generik)
    std::thread::spawn(move || {
        use std::io::{BufRead, BufReader};
        use std::process::{Command, Stdio};

        let mut cmd = Command::new(&bin);
        cmd.args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        crate::platform::hide_console_window(&mut cmd);
        if !ws.is_empty() && std::path::Path::new(&ws).is_dir() {
            cmd.current_dir(&ws);
        }

        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(err) => {
                let _ = tx.send(Err(redact_commandcode_secrets(&format!(
                    "Failed to run Command Code CLI ('{bin}'): {err}. Make sure `command-code` is installed (`npm i -g command-code`) and logged in."
                ))));
                return;
            }
        };

        let pid = child.id();
        if let Ok(mut guard) = child_pid_worker.lock() {
            *guard = Some(pid);
        }
        if let Some(ref handle) = cancel_worker {
            handle.set_child_pid(Some(pid));
        }

        let stderr_handle = child.stderr.take().map(spawn_stderr_drain);

        let mut saw_json_delta = false;
        if let Some(stdout) = child.stdout.take() {
            let reader = BufReader::new(stdout);
            for line in reader.lines().map_while(Result::ok) {
                let clean = strip_ansi_str(&line);
                let final_seg = clean.rsplit('\r').next().unwrap_or(&clean);
                if let Some(delta) = parse_commandcode_text_delta(final_seg) {
                    saw_json_delta = true;
                    if tx.send(Ok(delta)).is_err() {
                        let _ = child.kill();
                        break;
                    }
                } else if !saw_json_delta && !final_seg.trim_start().starts_with('{') {
                    // Fallback for CLI versions that ignore --output-format json
                    if !final_seg.trim().is_empty()
                        && tx.send(Ok(format!("{final_seg}\n"))).is_err()
                    {
                        let _ = child.kill();
                        break;
                    }
                }
            }
        }

        let status = child.wait();
        if let Ok(mut guard) = child_pid_worker.lock() {
            *guard = None;
        }
        if let Some(ref handle) = cancel_worker {
            handle.clear_child_pid(pid);
        }
        let stderr_text = stderr_handle
            .and_then(|h| h.join().ok())
            .unwrap_or_default();

        let was_cancelled = cancel_worker
            .as_deref()
            .is_some_and(StreamCancelHandle::is_cancelled);
        if let Ok(st) = status {
            if !st.success() && !was_cancelled {
                let raw_detail = if !stderr_text.is_empty() {
                    strip_ansi_str(&stderr_text).trim().to_string()
                } else {
                    format!("exit code {:?}", st.code())
                };
                let detail = redact_commandcode_secrets(&raw_detail);
                let _ = tx.send(Err(format!("Command Code CLI error: {detail}")));
            }
        }
    });

    let mut full = String::new();
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(600);

    loop {
        if cancel
            .as_deref()
            .is_some_and(StreamCancelHandle::is_cancelled)
        {
            return Ok(full.trim().to_string());
        }
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            if let Ok(mut guard) = child_pid.lock() {
                if let Some(pid) = guard.take() {
                    terminate_process_pid(pid);
                }
            }
            return Err("Command Code CLI stream timed out after 600 seconds.".to_string());
        }
        let next_msg = if let Some(ref handle) = cancel {
            tokio::select! {
                _ = handle.cancelled() => {
                    return Ok(full.trim().to_string());
                }
                res = tokio::time::timeout(remaining, rx.recv()) => res,
            }
        } else {
            tokio::time::timeout(remaining, rx.recv()).await
        };
        match next_msg {
            Ok(Some(Ok(chunk))) => {
                on_chunk(&chunk);
                full.push_str(&chunk);
            }
            Ok(Some(Err(err))) => {
                if cancel
                    .as_deref()
                    .is_some_and(StreamCancelHandle::is_cancelled)
                {
                    return Ok(full.trim().to_string());
                }
                return Err(err);
            }
            Ok(None) => break,
            Err(_) => {
                if let Ok(mut guard) = child_pid.lock() {
                    if let Some(pid) = guard.take() {
                        terminate_process_pid(pid);
                    }
                }
                return Err("Command Code CLI stream timed out after 600 seconds.".to_string());
            }
        }
    }

    let trimmed = full.trim().to_string();
    if trimmed.is_empty() {
        if cancel
            .as_deref()
            .is_some_and(StreamCancelHandle::is_cancelled)
        {
            Ok(String::new())
        } else {
            Err("Empty Command Code CLI stream response.".to_string())
        }
    } else {
        Ok(trimmed)
    }
}

// =============================================================================
// Developer Coding CLIs: Claude Code (`claude`), OpenAI Codex (`codex`), Gemini CLI (`gemini`)
// ponytail: single shared runner + auth detector for all 3 standard developer CLIs
// =============================================================================

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GenericCliAuthStatus {
    pub provider: String,
    pub installed: bool,
    pub authenticated: bool,
    pub binary_path: String,
    pub version: Option<String>,
    pub login_command: String,
    pub detail: String,
}

pub fn generic_cli_display_name(provider: LlmProvider) -> &'static str {
    match provider {
        LlmProvider::ClaudeCode => "Claude Code CLI",
        LlmProvider::Codex => "OpenAI Codex CLI",
        LlmProvider::GeminiCli => "Gemini CLI",
        _ => provider.as_str(),
    }
}

pub fn generic_cli_login_command(provider: LlmProvider) -> &'static str {
    match provider {
        LlmProvider::ClaudeCode => "claude auth login",
        LlmProvider::Codex => "codex login",
        LlmProvider::GeminiCli => "gemini",
        _ => "",
    }
}

pub fn resolve_generic_cli_binary(provider: LlmProvider) -> String {
    let (env_var, bin_name) = match provider {
        LlmProvider::ClaudeCode => ("DARKDEV_CLAUDE_BIN", "claude"),
        LlmProvider::Codex => ("DARKDEV_CODEX_BIN", "codex"),
        LlmProvider::GeminiCli => ("DARKDEV_GEMINI_CLI_BIN", "gemini"),
        _ => return String::new(),
    };

    if let Ok(custom) = std::env::var(env_var) {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            return crate::platform::expand_tilde_path(trimmed);
        }
    }

    let mut candidates: Vec<std::path::PathBuf> = Vec::new();
    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
        let home_path = std::path::PathBuf::from(home);
        candidates.push(home_path.join(".local/bin").join(bin_name));
        candidates.push(home_path.join(".npm-global/bin").join(bin_name));
        candidates.push(home_path.join(".volta/bin").join(bin_name));
    }
    #[cfg(not(target_os = "windows"))]
    {
        candidates.push(std::path::PathBuf::from("/opt/homebrew/bin").join(bin_name));
        candidates.push(std::path::PathBuf::from("/usr/local/bin").join(bin_name));
    }
    for cand in candidates {
        if cand.is_file() {
            return cand.to_string_lossy().to_string();
        }
    }
    bin_name.to_string()
}

pub fn build_generic_cli_args(
    provider: LlmProvider,
    prompt: &str,
    model: Option<&str>,
    allow_agent_tools: bool,
) -> Vec<String> {
    let safe_model = model
        .map(str::trim)
        .filter(|m| !m.is_empty() && is_safe_model_id(m));

    match provider {
        LlmProvider::ClaudeCode => {
            let mut args = vec![
                "-p".to_string(),
                prompt.to_string(),
                "--output-format".to_string(),
                "text".to_string(),
            ];
            if let Some(m) = safe_model {
                args.push("--model".to_string());
                args.push(m.to_string());
            }
            if allow_agent_tools {
                args.push("--permission-mode".to_string());
                args.push("bypassPermissions".to_string());
            }
            args
        }
        LlmProvider::Codex => {
            let mut args = vec!["exec".to_string()];
            if allow_agent_tools {
                args.push("--full-auto".to_string());
            }
            if let Some(m) = safe_model {
                args.push("--model".to_string());
                args.push(m.to_string());
            }
            args.push(prompt.to_string());
            args
        }
        LlmProvider::GeminiCli => {
            let mut args = vec!["-p".to_string(), prompt.to_string()];
            if let Some(m) = safe_model {
                args.push("--model".to_string());
                args.push(m.to_string());
            }
            if allow_agent_tools {
                args.push("--yolo".to_string());
            }
            args
        }
        _ => Vec::new(),
    }
}

fn has_non_empty_file(rel_parts: &[&str]) -> bool {
    let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) else {
        return false;
    };
    let mut path = std::path::PathBuf::from(home);
    for p in rel_parts {
        path.push(p);
    }
    std::fs::metadata(&path)
        .map(|m| m.is_file() && m.len() > 2)
        .unwrap_or(false)
}

pub async fn check_generic_cli_auth_status(provider: LlmProvider) -> GenericCliAuthStatus {
    let bin = resolve_generic_cli_binary(provider);
    let login_cmd = generic_cli_login_command(provider).to_string();
    let display = generic_cli_display_name(provider);

    let bin_for_ver = bin.clone();
    let ver_output = tokio::task::spawn_blocking(move || {
        let mut cmd = std::process::Command::new(&bin_for_ver);
        cmd.arg("--version");
        crate::platform::hide_console_window(&mut cmd).output()
    })
    .await;

    let version = match ver_output {
        Ok(Ok(out)) if out.status.success() => {
            let line = String::from_utf8_lossy(&out.stdout)
                .lines()
                .next()
                .unwrap_or("")
                .trim()
                .to_string();
            Some(if line.is_empty() {
                "installed".to_string()
            } else {
                line
            })
        }
        _ => {
            return GenericCliAuthStatus {
                provider: provider.as_str().to_string(),
                installed: false,
                authenticated: false,
                binary_path: bin,
                version: None,
                login_command: login_cmd,
                detail: format!("{display} not found in PATH."),
            };
        }
    };

    let (authenticated, source_hint) = match provider {
        LlmProvider::ClaudeCode => {
            if std::env::var("ANTHROPIC_API_KEY")
                .map(|v| !v.trim().is_empty())
                .unwrap_or(false)
            {
                (true, "ANTHROPIC_API_KEY")
            } else if has_non_empty_file(&[".claude", ".credentials.json"])
                || has_non_empty_file(&[".claude.json"])
            {
                (true, "~/.claude")
            } else {
                let bin_chk = bin.clone();
                let ok = tokio::task::spawn_blocking(move || {
                    let mut cmd = std::process::Command::new(&bin_chk);
                    cmd.args(["auth", "status"]);
                    crate::platform::hide_console_window(&mut cmd)
                        .output()
                        .map(|o| o.status.success())
                        .unwrap_or(false)
                })
                .await
                .unwrap_or(false);
                (ok, "claude auth")
            }
        }
        LlmProvider::Codex => {
            if std::env::var("OPENAI_API_KEY")
                .map(|v| !v.trim().is_empty())
                .unwrap_or(false)
            {
                (true, "OPENAI_API_KEY")
            } else if has_non_empty_file(&[".codex", "auth.json"]) {
                (true, "~/.codex/auth.json")
            } else {
                let bin_chk = bin.clone();
                let ok = tokio::task::spawn_blocking(move || {
                    let mut cmd = std::process::Command::new(&bin_chk);
                    cmd.args(["login", "status"]);
                    crate::platform::hide_console_window(&mut cmd)
                        .output()
                        .map(|o| o.status.success())
                        .unwrap_or(false)
                })
                .await
                .unwrap_or(false);
                (ok, "codex login")
            }
        }
        LlmProvider::GeminiCli => {
            if std::env::var("GEMINI_API_KEY")
                .or_else(|_| std::env::var("GOOGLE_API_KEY"))
                .map(|v| !v.trim().is_empty())
                .unwrap_or(false)
            {
                (true, "GEMINI_API_KEY")
            } else if has_non_empty_file(&[".gemini", "oauth_creds.json"])
                || has_non_empty_file(&[".gemini", "google_accounts.json"])
            {
                (true, "~/.gemini OAuth")
            } else {
                (false, "")
            }
        }
        _ => (false, ""),
    };

    let detail = if authenticated {
        format!(
            "{} · Logged in ({source_hint})",
            version.as_deref().unwrap_or("installed")
        )
    } else {
        format!(
            "{} · Not logged in — click Login in Terminal (`{login_cmd}`)",
            version.as_deref().unwrap_or("installed")
        )
    };

    GenericCliAuthStatus {
        provider: provider.as_str().to_string(),
        installed: true,
        authenticated,
        binary_path: bin,
        version,
        login_command: login_cmd,
        detail,
    }
}

pub async fn stream_generic_cli<F>(
    provider: LlmProvider,
    prompt: &str,
    history: &[ChatTurn],
    system_text: &str,
    model_override: Option<&str>,
    allow_agent_tools: bool,
    cancel: Option<std::sync::Arc<StreamCancelHandle>>,
    on_chunk: &mut F,
) -> Result<String, String>
where
    F: FnMut(&str),
{
    let bin = resolve_generic_cli_binary(provider);
    let display = generic_cli_display_name(provider);
    let login_cmd = generic_cli_login_command(provider);

    let full_prompt = build_cli_prompt(prompt, history, system_text);
    let model = model_override
        .map(str::trim)
        .filter(|m| !m.is_empty() && is_safe_model_id(m))
        .map(|s| s.to_string())
        .or_else(|| {
            std::env::var("DARKDEV_LLM_MODEL")
                .ok()
                .map(|m| m.trim().to_string())
                .filter(|m| !m.is_empty() && is_safe_model_id(m))
        });
    let args = build_generic_cli_args(provider, &full_prompt, model.as_deref(), allow_agent_tools);
    let workspace_dir = crate::platform::default_workspace_root();

    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Result<String, String>>();
    let child_pid: std::sync::Arc<std::sync::Mutex<Option<u32>>> =
        std::sync::Arc::new(std::sync::Mutex::new(None));
    let worker_pid = child_pid.clone();

    if let Some(ref handle) = cancel {
        let cancel_pid = child_pid.clone();
        let cancel_clone = handle.clone();
        tokio::spawn(async move {
            cancel_clone.cancelled().await;
            if let Ok(mut guard) = cancel_pid.lock() {
                if let Some(pid) = guard.take() {
                    terminate_process_pid(pid);
                }
            }
        });
    }

    std::thread::spawn(move || {
        use std::io::{BufRead, BufReader};
        let mut cmd = std::process::Command::new(&bin);
        cmd.args(&args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        if !workspace_dir.is_empty() && std::path::Path::new(&workspace_dir).is_dir() {
            cmd.current_dir(&workspace_dir);
        }
        let mut child = match crate::platform::hide_console_window(&mut cmd).spawn() {
            Ok(c) => c,
            Err(err) => {
                let _ = tx.send(Err(format!(
                    "Failed to launch {display} ('{bin}'): {err}. Make sure it is installed and run `{login_cmd}`."
                )));
                return;
            }
        };

        if let Ok(mut guard) = worker_pid.lock() {
            *guard = Some(child.id());
        }

        let stderr_handle = child.stderr.take().map(|stderr| {
            std::thread::spawn(move || {
                let mut buf = String::new();
                let mut reader = BufReader::new(stderr);
                let _ = std::io::Read::read_to_string(&mut reader, &mut buf);
                buf
            })
        });

        if let Some(stdout) = child.stdout.take() {
            let reader = BufReader::new(stdout);
            for line_res in reader.lines() {
                if let Ok(line) = line_res {
                    let clean = strip_ansi_str(&line);
                    let _ = tx.send(Ok(format!("{clean}\n")));
                }
            }
        }

        let status = child.wait();
        if let Ok(mut guard) = worker_pid.lock() {
            *guard = None;
        }
        let stderr_text = stderr_handle
            .and_then(|h| h.join().ok())
            .unwrap_or_default();

        match status {
            Ok(s) if s.success() => {}
            Ok(s) => {
                let detail = redact_commandcode_secrets(strip_ansi_str(&stderr_text).trim());
                let msg = if detail.is_empty() {
                    format!(
                        "{display} exited with status {s}. Try running `{login_cmd}` in Terminal."
                    )
                } else {
                    format!("{display} error: {detail}")
                };
                let _ = tx.send(Err(msg));
            }
            Err(err) => {
                let _ = tx.send(Err(format!("Failed waiting for {display}: {err}")));
            }
        }
    });

    let mut full = String::new();
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(600);
    loop {
        if cancel
            .as_deref()
            .is_some_and(StreamCancelHandle::is_cancelled)
        {
            return Ok(full.trim().to_string());
        }
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            if let Ok(mut guard) = child_pid.lock() {
                if let Some(pid) = guard.take() {
                    terminate_process_pid(pid);
                }
            }
            return Err(format!("{display} timed out after 600 seconds."));
        }
        let next_msg = if let Some(ref handle) = cancel {
            tokio::select! {
                _ = handle.cancelled() => return Ok(full.trim().to_string()),
                res = tokio::time::timeout(remaining, rx.recv()) => res,
            }
        } else {
            tokio::time::timeout(remaining, rx.recv()).await
        };
        match next_msg {
            Ok(Some(Ok(chunk))) => {
                full.push_str(&chunk);
                on_chunk(&chunk);
            }
            Ok(Some(Err(err))) => return Err(err),
            Ok(None) => break,
            Err(_) => return Err(format!("{display} timed out after 600 seconds.")),
        }
    }

    let trimmed = full.trim().to_string();
    if trimmed.is_empty() {
        return Err(format!("{display} returned an empty response."));
    }
    Ok(trimmed)
}

async fn ask_generic_cli(
    provider: LlmProvider,
    prompt: &str,
    history: &[ChatTurn],
    system_text: &str,
    model_override: Option<&str>,
) -> Result<String, String> {
    let mut noop = |_chunk: &str| {};
    stream_generic_cli(
        provider,
        prompt,
        history,
        system_text,
        model_override,
        false,
        None,
        &mut noop,
    )
    .await
}

fn build_cli_prompt(prompt: &str, history: &[ChatTurn], system_text: &str) -> String {
    let mut parts = Vec::new();
    if !system_text.trim().is_empty() {
        parts.push(format!("System instructions:\n{}\n", system_text.trim()));
    }
    if !history.is_empty() {
        let mut hist = String::from("Conversation history:\n");
        for turn in history.iter().rev().take(8).rev() {
            let role = match turn.role {
                ChatRole::User => "User",
                ChatRole::Model => "Assistant",
            };
            hist.push_str(&format!("{role}: {}\n", turn.text));
        }
        parts.push(hist);
    }
    parts.push(format!("User request:\n{prompt}"));
    parts.join("\n")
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
        assert_eq!(
            gemini["contents"][0]["parts"][1]["inline_data"]["mime_type"],
            "image/jpeg"
        );

        let openai = build_openai_body("gpt-4o-mini", "cek", &[], &sys, Some("ZmFrZWpwZw=="));
        assert_eq!(openai["messages"][1]["content"][1]["type"], "image_url");

        let anthropic =
            build_anthropic_body("claude-3-5-sonnet", "cek", &[], &sys, Some("ZmFrZWpwZw=="));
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
            true,
            false,
        );
        let print_idx = args
            .iter()
            .position(|a| a == "--print")
            .expect("--print flag");
        assert_eq!(args.get(print_idx + 1).map(String::as_str), Some("halo"));
        assert!(args.contains(&"auto".to_string()));
        assert!(args.contains(&"--sandbox".to_string()));
        assert!(args.contains(&"--dangerously-skip-permissions".to_string()));
        assert!(args.contains(&"conv-123".to_string()));

        // Foreign OpenAI/Ollama model names are skipped cleanly
        let skipped = build_agy_cli_args(
            "halo",
            Some("gpt-4o-mini"),
            None,
            "text",
            None,
            false,
            false,
            false,
        );
        assert!(!skipped.contains(&"--model".to_string()));
        assert!(!skipped.contains(&"--dangerously-skip-permissions".to_string()));

        // Flag-like resume conversation IDs are rejected to prevent argument injection
        let injected = build_agy_cli_args(
            "halo",
            None,
            None,
            "text",
            Some("--evil"),
            false,
            false,
            false,
        );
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

        // GitHub Copilot CLI provider, args, and config parser tests
        assert_eq!(LlmProvider::parse("copilot"), LlmProvider::Copilot);
        assert_eq!(LlmProvider::parse("github-copilot"), LlmProvider::Copilot);
        assert_eq!(LlmProvider::Copilot.as_str(), "copilot");

        let copilot_args =
            build_copilot_cli_args("ringkas kode ini", Some("claude-sonnet-4.5"), true, false);
        assert!(copilot_args.contains(&"--allow-all-tools".to_string()));
        assert!(copilot_args.contains(&"--model".to_string()));
        assert!(copilot_args.contains(&"claude-sonnet-4.5".to_string()));
        let p_idx = copilot_args
            .iter()
            .position(|a| a == "-p")
            .expect("-p flag");
        assert_eq!(
            copilot_args.get(p_idx + 1).map(String::as_str),
            Some("ringkas kode ini")
        );

        // Local Ollama model names and flag-like/whitespace model names are skipped
        let copilot_no_ollama =
            build_copilot_cli_args("halo", Some("llama3.2:latest"), false, false);
        assert!(!copilot_no_ollama.contains(&"--model".to_string()));
        assert!(!copilot_no_ollama.contains(&"--allow-all-tools".to_string()));

        let copilot_injected_model = build_copilot_cli_args("halo", Some("--evil"), false, false);
        assert!(!copilot_injected_model.contains(&"--model".to_string()));
        let copilot_space_model = build_copilot_cli_args("halo", Some("gpt 4"), false, false);
        assert!(!copilot_space_model.contains(&"--model".to_string()));

        // Prompt starting with '-' is prefixed with a space so it isn't parsed as a CLI flag
        let copilot_dash_prompt = build_copilot_cli_args("--help", None, false, false);
        let dash_p_idx = copilot_dash_prompt
            .iter()
            .position(|a| a == "-p")
            .expect("-p flag");
        assert_eq!(
            copilot_dash_prompt.get(dash_p_idx + 1).map(String::as_str),
            Some(" --help")
        );

        assert_eq!(
            parse_copilot_config_user(r#"{"last_logged_in_user":{"login":"GilangMF11"}}"#),
            Some("GilangMF11".to_string())
        );
        assert_eq!(
            parse_copilot_config_user(r#"{"logged_in_users":[{"login":"ekopurwanto"}]}"#),
            Some("ekopurwanto".to_string())
        );
        // Real ~/.copilot/config.json is JSONC with leading comments and camelCase keys.
        let copilot_jsonc = r#"// User settings belong in settings.json.
// This file is managed automatically.
{
  "firstLaunchAt": "2026-07-27T03:12:56.160Z",
  "loggedInUsers": [
    {
      "host": "https://github.com",
      "login": "GilangMF11",
      "kind": "githubDotCom"
    }
  ],
  "lastLoggedInUser": {
    "host": "https://github.com",
    "login": "GilangMF11"
  }
}"#;
        assert_eq!(
            parse_copilot_config_user(copilot_jsonc),
            Some("GilangMF11".to_string())
        );
        assert_eq!(parse_copilot_config_user(r#"{}"#), None);

        // Antigravity `agy models` parser test (with \r spinner prefix)
        let agy_models_raw = "\r⠋ Fetching available models...\rgemini-4-neon-high             Gemini 4 Neon (High)\nclaude-sonnet-5-5-medium       Claude Sonnet 5.5 (Medium)\n";
        let agy_models = parse_agy_models_output(agy_models_raw);
        assert_eq!(agy_models.len(), 2);
        assert_eq!(agy_models[0].id, "gemini-4-neon-high");
        assert_eq!(agy_models[0].label, "Gemini 4 Neon (High)");
        assert_eq!(agy_models[1].id, "claude-sonnet-5-5-medium");
    }

    #[test]
    fn commandcode_provider_validation_args_parser_and_redaction() {
        // 1. LlmProvider parse & as_str
        assert_eq!(LlmProvider::parse("commandcode"), LlmProvider::CommandCode);
        assert_eq!(LlmProvider::parse("command-code"), LlmProvider::CommandCode);
        assert_eq!(LlmProvider::parse("cmdc"), LlmProvider::CommandCode);
        assert_eq!(LlmProvider::CommandCode.as_str(), "commandcode");

        // 2. Binary path validation & Windows cmd.exe guard
        assert!(validate_commandcode_binary_path("/usr/local/bin/cmd").is_ok());
        assert!(validate_commandcode_binary_path("cmdc").is_ok());
        assert!(validate_commandcode_binary_path("").is_err());
        assert!(validate_commandcode_binary_path("cmd; rm -rf /").is_err());
        assert!(validate_commandcode_binary_path("cmd | cat").is_err());
        assert!(validate_commandcode_binary_path("cmd\n--evil").is_err());
        assert!(is_forbidden_windows_cmd_exe("cmd"));
        assert!(is_forbidden_windows_cmd_exe(
            "C:\\Windows\\System32\\CMD.EXE"
        ));
        assert!(!is_forbidden_windows_cmd_exe("cmdc"));
        assert!(!is_forbidden_windows_cmd_exe("C:\\Users\\dev\\cmdc.exe"));

        // 3. CLI args builder (model filter + flag injection + leading dash prompt + agent flags)
        let valid_args = build_commandcode_cli_args_with_options(
            "ringkas file ini",
            Some("claude-sonnet-5"),
            false,
            false,
            false,
        );
        assert_eq!(
            valid_args,
            vec![
                "--trust",
                "--skip-onboarding",
                "--plan",
                "--model",
                "claude-sonnet-5",
                "-p",
                "ringkas file ini"
            ]
        );

        let agent_args = build_commandcode_cli_args_with_options(
            "kerjakan fase A",
            Some("claude-sonnet-5"),
            true,
            true,
            true,
        );
        assert_eq!(
            agent_args,
            vec![
                "--trust",
                "--skip-onboarding",
                "--yolo",
                "--tools-all",
                "--output-format",
                "json",
                "--model",
                "claude-sonnet-5",
                "-p",
                "kerjakan fase A"
            ]
        );

        let no_ollama = build_commandcode_cli_args_with_options(
            "halo",
            Some("llama3.2:latest"),
            false,
            false,
            false,
        );
        assert_eq!(
            no_ollama,
            vec!["--trust", "--skip-onboarding", "--plan", "-p", "halo"]
        );

        // Explicit role model override bypasses global cross-provider heuristic (AC-10)
        // while still blocking CLI flag injection.
        let explicit_custom = build_commandcode_cli_args_with_options(
            "halo",
            Some("deepseek-r1:14b"),
            false,
            false,
            true,
        );
        assert!(explicit_custom.contains(&"--model".to_string()));
        assert!(explicit_custom.contains(&"deepseek-r1:14b".to_string()));

        let agy_explicit = build_agy_cli_args(
            "halo",
            Some("gpt-5"),
            Some("plan"),
            "text",
            None,
            true,
            true,
            true,
        );
        assert!(agy_explicit.contains(&"gpt-5".to_string()));
        let agy_flag_blocked = build_agy_cli_args(
            "halo",
            Some("--evil-flag"),
            Some("plan"),
            "text",
            None,
            true,
            true,
            true,
        );
        assert!(!agy_flag_blocked.contains(&"--evil-flag".to_string()));

        let copilot_explicit = build_copilot_cli_args("halo", Some("qwen2.5:14b"), false, true);
        assert!(copilot_explicit.contains(&"qwen2.5:14b".to_string()));

        let no_flag_model =
            build_commandcode_cli_args_with_options("halo", Some("--danger"), false, false, false);
        assert_eq!(
            no_flag_model,
            vec!["--trust", "--skip-onboarding", "--plan", "-p", "halo"]
        );

        let no_space_model = build_commandcode_cli_args_with_options(
            "halo",
            Some("claude sonnet"),
            false,
            false,
            false,
        );
        assert_eq!(
            no_space_model,
            vec!["--trust", "--skip-onboarding", "--plan", "-p", "halo"]
        );

        let leading_dash_prompt =
            build_commandcode_cli_args_with_options("--version", None, false, false, false);
        assert_eq!(
            leading_dash_prompt,
            vec!["--trust", "--skip-onboarding", "--plan", "-p", " --version"]
        );

        // 4. ANSI strip & `--list-models` parser
        let raw_models = "\x1b[36mAvailable models:\x1b[0m\n---\n\r⠋ Fetching...\r\x1b[32mclaude-sonnet-5\x1b[0m   Claude Sonnet 5\n• kimi-k2.5 - Kimi K2.5\nclaude-sonnet-5   Duplicate Should Skip\n";
        let models = parse_commandcode_models_output(raw_models);
        assert_eq!(models.len(), 2);
        assert_eq!(models[0].id, "claude-sonnet-5");
        assert_eq!(models[0].label, "Claude Sonnet 5");
        assert_eq!(models[1].id, "kimi-k2.5");
        assert_eq!(models[1].label, "Kimi K2.5");

        // 5. NDJSON `text_delta` parser
        assert_eq!(
            parse_commandcode_text_delta(
                r#"{"type":"event","event":{"type":"text_delta","delta":"Halo"}}"#
            ),
            Some("Halo".to_string())
        );
        assert_eq!(
            parse_commandcode_text_delta(
                r#"{"type":"event","event":{"type":"model_request_start","model":"x"}}"#
            ),
            None
        );
        assert_eq!(parse_commandcode_text_delta("plain text"), None);
        assert_eq!(
            parse_commandcode_text_delta(r#"{"event":{"delta":""}}"#),
            None
        );

        // 6. Secret redaction
        assert_eq!(
            redact_secret_value(
                "Auth failed for key cc_live_secret12345!",
                "cc_live_secret12345"
            ),
            "Auth failed for key [REDACTED]!"
        );
        assert_eq!(
            redact_secret_value("short key abc stays", "abc"),
            "short key abc stays"
        );
    }

    #[tokio::test]
    async fn stream_cancel_handle_notifies_and_sets_flag() {
        let handle = std::sync::Arc::new(StreamCancelHandle::default());
        assert!(!handle.is_cancelled());

        let waiter = handle.clone();
        let task = tokio::spawn(async move {
            waiter.cancelled().await;
            waiter.is_cancelled()
        });

        tokio::task::yield_now().await;
        handle.cancel();
        assert!(handle.is_cancelled());
        let observed = tokio::time::timeout(std::time::Duration::from_secs(1), task)
            .await
            .expect("cancelled waiter should resolve")
            .expect("task should join");
        assert!(observed);
    }

    #[test]
    fn developer_cli_providers_parse_and_build_safe_args() {
        assert_eq!(
            LlmProvider::parse_strict("claude_code"),
            Some(LlmProvider::ClaudeCode)
        );
        assert_eq!(
            LlmProvider::parse_strict("claude-code"),
            Some(LlmProvider::ClaudeCode)
        );
        assert_eq!(LlmProvider::parse_strict("codex"), Some(LlmProvider::Codex));
        assert_eq!(
            LlmProvider::parse_strict("gemini_cli"),
            Some(LlmProvider::GeminiCli)
        );
        assert_eq!(
            LlmProvider::parse_strict("gemini-cli"),
            Some(LlmProvider::GeminiCli)
        );

        let claude_args = build_generic_cli_args(
            LlmProvider::ClaudeCode,
            "Fix bug",
            Some("claude-sonnet-4-6"),
            true,
        );
        assert!(claude_args.contains(&"-p".to_string()));
        assert!(claude_args.contains(&"--permission-mode".to_string()));
        assert!(claude_args.contains(&"claude-sonnet-4-6".to_string()));

        let codex_args =
            build_generic_cli_args(LlmProvider::Codex, "Write tests", Some("o4-mini"), true);
        assert_eq!(codex_args[0], "exec");
        assert!(codex_args.contains(&"--full-auto".to_string()));
        assert!(codex_args.contains(&"o4-mini".to_string()));

        let gemini_args = build_generic_cli_args(
            LlmProvider::GeminiCli,
            "Audit SQL",
            Some("gemini-2.5-pro"),
            true,
        );
        assert!(gemini_args.contains(&"-p".to_string()));
        assert!(gemini_args.contains(&"--yolo".to_string()));
        assert!(gemini_args.contains(&"gemini-2.5-pro".to_string()));

        assert_eq!(
            build_openai_chat_completions_url(Some("https://openrouter.ai/api/v1/")),
            "https://openrouter.ai/api/v1/chat/completions"
        );
        assert_eq!(
            build_openai_chat_completions_url(None),
            "https://api.openai.com/v1/chat/completions"
        );
    }
}
