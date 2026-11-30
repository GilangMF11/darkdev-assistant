/// Lightweight Gemini chat client for answering general Quick Prompt & voice questions directly.
pub async fn ask_gemini(prompt: &str) -> Result<String, String> {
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

    let body = serde_json::json!({
        "system_instruction": {
            "parts": [{
                "text": "Kamu adalah Darkdev, asisten desktop pet kucing cyber-developer yang ramah, cerdas, dan ringkas. Jawab pertanyaan pengguna dalam Bahasa Indonesia yang natural dan singkat (maksimal 2-3 kalimat, tanpa markdown tebal/bullet) agar nyaman dibaca di speech bubble dan dibacakan dengan suara."
            }]
        },
        "contents": [{
            "parts": [{ "text": prompt }]
        }]
    });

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
