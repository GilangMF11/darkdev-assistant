use crate::active_window::ActiveApp;
use crate::memory::{ChatRole, ChatTurn};

/// Lightweight Gemini chat client for answering Quick Prompt & voice questions.
/// `history` is a small bounded buffer supplied by `memory::ChatMemory`.
/// When `image_jpeg_b64` is `Some`, attaches a Level 4 on-demand screenshot as multimodal input.
pub async fn ask_gemini(
    prompt: &str,
    history: &[ChatTurn],
    active_app: Option<&ActiveApp>,
    image_jpeg_b64: Option<&str>,
) -> Result<String, String> {
    let api_key = std::env::var("GEMINI_API_KEY")
        .ok()
        .map(|k| k.trim().to_string())
        .filter(|k| !k.is_empty())
        .ok_or_else(|| "GEMINI_API_KEY belum diset di .env.".to_string())?;

    let model = std::env::var("GEMINI_MODEL")
        .ok()
        .map(|m| m.trim().to_string())
        .filter(|m| !m.is_empty())
        .unwrap_or_else(|| "gemini-3.8-flash".to_string());

    let url = format!(
        "https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent?key={api_key}"
    );

    let body = build_request_body(prompt, history, active_app, image_jpeg_b64);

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

fn build_request_body(
    prompt: &str,
    history: &[ChatTurn],
    active_app: Option<&ActiveApp>,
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

    let mut system_text = "Kamu adalah Darkdev, asisten desktop pet kucing cyber-developer yang ramah, cerdas, dan ringkas. Gunakan riwayat percakapan terakhir bila relevan agar jawaban nyambung, tetapi jangan mengarang. Jawab dalam Bahasa Indonesia natural dan singkat (maksimal 2-3 kalimat, tanpa markdown tebal/bullet) agar nyaman dibaca di speech bubble dan dibacakan dengan suara.".to_string();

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

    serde_json::json!({
        "system_instruction": {
            "parts": [{
                "text": system_text
            }]
        },
        "contents": contents
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::active_window::AppCategory;

    #[test]
    fn builds_single_turn_request_without_history() {
        let body = build_request_body("halo", &[], None, None);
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

        let body = build_request_body("siapa namaku?", &history, None, None);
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
    fn includes_active_app_context_in_system_instruction() {
        let app = ActiveApp {
            name: "Visual Studio Code".to_string(),
            bundle_id: Some("com.microsoft.VSCode".to_string()),
            pid: 1234,
            category: AppCategory::Coding,
            window_title: Some("active_window.rs — darkdev-assistant".to_string()),
            url: Some("github.com/GilangMF11/darkdev-assistant".to_string()),
            media_track: Some("Lofi Beats - Chillhop".to_string()),
        };
        let body = build_request_body("aku lagi buka apa?", &[], Some(&app), Some("ZmFrZWpwZw=="));
        let instruction = body["system_instruction"]["parts"][0]["text"]
            .as_str()
            .expect("system instruction text");

        assert!(instruction.contains("Visual Studio Code"));
        assert!(instruction.contains("coding"));
        assert!(instruction.contains("active_window.rs — darkdev-assistant"));
        assert!(instruction.contains("github.com/GilangMF11/darkdev-assistant"));
        assert!(instruction.contains("Lofi Beats - Chillhop"));

        let parts = body["contents"][0]["parts"]
            .as_array()
            .expect("user parts array");
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[1]["inline_data"]["mime_type"], "image/jpeg");
        assert_eq!(parts[1]["inline_data"]["data"], "ZmFrZWpwZw==");
    }
}
