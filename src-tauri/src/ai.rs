use crate::active_window::ActiveApp;
use crate::memory::{ChatRole, ChatTurn};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LlmProvider {
    Gemini,
    OpenAi,
    Anthropic,
    Ollama,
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
            _ => Self::Gemini,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Gemini => "gemini",
            Self::OpenAi => "openai",
            Self::Anthropic => "anthropic",
            Self::Ollama => "ollama",
        }
    }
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
        "Kamu adalah Darkdev, asisten AI cyber-developer di dalam Darkdev Studio. Gunakan konteks struktur workspace, simbol kode, dan file aktif bila tersedia untuk memberikan analisis kode yang akurat, terstruktur, dan langsung bisa dipraktikkan dalam Bahasa Indonesia.".to_string()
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
}
