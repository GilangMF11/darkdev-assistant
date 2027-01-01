use crate::audio::voice_fx::{compute_rms_normalized, encode_wav_pcm16_mono, resample_mono};
use base64::Engine;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};

const TARGET_STT_SAMPLE_RATE: u32 = 16_000;
const VAD_SILENCE_THRESHOLD: f32 = 0.025;

#[derive(Debug, Clone)]
pub struct RecordedClip {
    pub wav_bytes: Vec<u8>,
    pub duration_secs: f32,
    pub rms_level: f32,
    pub has_speech: bool,
}

enum MicCommand {
    Stop(Sender<Result<RecordedClip, String>>),
}

pub struct MicRecorder {
    active_tx: Mutex<Option<Sender<MicCommand>>>,
}

impl Default for MicRecorder {
    fn default() -> Self {
        Self::new()
    }
}

impl MicRecorder {
    pub fn new() -> Self {
        Self {
            active_tx: Mutex::new(None),
        }
    }

    pub fn start(&self) -> Result<(), String> {
        let mut guard = self
            .active_tx
            .lock()
            .map_err(|_| "Mic lock poisoned".to_string())?;
        if guard.is_some() {
            return Ok(());
        }

        let (cmd_tx, cmd_rx) = mpsc::channel::<MicCommand>();
        let (ready_tx, ready_rx) = mpsc::channel::<Result<(), String>>();

        std::thread::spawn(move || {
            let host = cpal::default_host();
            let Some(device) = host.default_input_device() else {
                let _ =
                    ready_tx.send(Err("Default microphone device not found".to_string()));
                return;
            };

            let supported_config = match device.default_input_config() {
                Ok(cfg) => cfg,
                Err(err) => {
                    let _ = ready_tx.send(Err(format!("Failed to read mic configuration: {err}")));
                    return;
                }
            };

            let sample_rate = supported_config.sample_rate().0;
            let channels = usize::from(supported_config.channels()).max(1);
            let sample_format = supported_config.sample_format();
            let config: cpal::StreamConfig = supported_config.into();

            let buffer: Arc<Mutex<Vec<f32>>> = Arc::new(Mutex::new(Vec::new()));
            let capture_buf = buffer.clone();

            let err_fn = |err| {
                eprintln!("Error stream mikrofon cpal: {err}");
            };

            let stream_result = match sample_format {
                cpal::SampleFormat::F32 => device.build_input_stream(
                    &config,
                    move |data: &[f32], _| push_interleaved_f32(&capture_buf, data, channels),
                    err_fn,
                    None,
                ),
                cpal::SampleFormat::I16 => device.build_input_stream(
                    &config,
                    move |data: &[i16], _| {
                        let converted: Vec<f32> =
                            data.iter().map(|&s| f32::from(s) / 32768.0).collect();
                        push_interleaved_f32(&capture_buf, &converted, channels);
                    },
                    err_fn,
                    None,
                ),
                cpal::SampleFormat::U16 => device.build_input_stream(
                    &config,
                    move |data: &[u16], _| {
                        let converted: Vec<f32> = data
                            .iter()
                            .map(|&s| (f32::from(s) - 32768.0) / 32768.0)
                            .collect();
                        push_interleaved_f32(&capture_buf, &converted, channels);
                    },
                    err_fn,
                    None,
                ),
                _ => Err(cpal::BuildStreamError::StreamConfigNotSupported),
            };

            let stream = match stream_result {
                Ok(s) => s,
                Err(err) => {
                    let _ = ready_tx.send(Err(format!("Failed to create mic input stream: {err}")));
                    return;
                }
            };

            if let Err(err) = stream.play() {
                let _ = ready_tx.send(Err(format!("Failed to start mic recording: {err}")));
                return;
            }

            let _ = ready_tx.send(Ok(()));

            // Keep `stream` alive on this thread until Stop command arrives
            if let Ok(MicCommand::Stop(reply_tx)) = cmd_rx.recv() {
                drop(stream);
                let mono_samples = buffer.lock().map(|g| g.clone()).unwrap_or_default();

                let ratio = (sample_rate as f32) / (TARGET_STT_SAMPLE_RATE as f32);
                let resampled = resample_mono(&mono_samples, ratio);
                let duration_secs = (resampled.len() as f32) / (TARGET_STT_SAMPLE_RATE as f32);
                let rms_level = compute_rms_normalized(&resampled);
                let wav_bytes = encode_wav_pcm16_mono(&resampled, TARGET_STT_SAMPLE_RATE);

                let _ = reply_tx.send(Ok(RecordedClip {
                    wav_bytes,
                    duration_secs,
                    rms_level,
                    has_speech: rms_level >= VAD_SILENCE_THRESHOLD && duration_secs >= 0.2,
                }));
            }
        });

        match ready_rx.recv() {
            Ok(Ok(())) => {
                *guard = Some(cmd_tx);
                Ok(())
            }
            Ok(Err(err)) => Err(err),
            Err(_) => Err("Microphone thread stopped before becoming ready".to_string()),
        }
    }

    pub fn stop(&self) -> Result<RecordedClip, String> {
        let tx = {
            let mut guard = self
                .active_tx
                .lock()
                .map_err(|_| "Mic lock poisoned".to_string())?;
            guard
                .take()
                .ok_or_else(|| "Microphone recording is not active".to_string())?
        };

        let (reply_tx, reply_rx) = mpsc::channel();
        tx.send(MicCommand::Stop(reply_tx))
            .map_err(|_| "Failed to send stop signal to microphone thread".to_string())?;

        reply_rx
            .recv()
            .map_err(|_| "Failed to receive microphone recording result".to_string())?
    }
}

fn push_interleaved_f32(target: &Arc<Mutex<Vec<f32>>>, data: &[f32], channels: usize) {
    if let Ok(mut buf) = target.lock() {
        if channels <= 1 {
            buf.extend_from_slice(data);
        } else {
            for frame in data.chunks_exact(channels) {
                let sum: f32 = frame.iter().sum();
                buf.push(sum / (channels as f32));
            }
        }
    }
}

/// Transcribes a recorded 16kHz WAV clip using OpenAI Whisper or Gemini API when configured.
pub async fn transcribe_wav(clip: &RecordedClip) -> Result<String, String> {
    if !clip.has_speech {
        return Err("No speech detected (too short or silent).".to_string());
    }

    if let Ok(api_key) = std::env::var("OPENAI_API_KEY") {
        if !api_key.trim().is_empty() {
            return transcribe_with_whisper(&clip.wav_bytes, api_key.trim()).await;
        }
    }

    if let Ok(api_key) = std::env::var("GEMINI_API_KEY") {
        if !api_key.trim().is_empty() {
            return transcribe_with_gemini(&clip.wav_bytes, api_key.trim()).await;
        }
    }

    Err(format!(
        "Audio recorded ({:.1}s), but GEMINI_API_KEY / OPENAI_API_KEY is not set for STT.",
        clip.duration_secs
    ))
}

async fn transcribe_with_whisper(wav_bytes: &[u8], api_key: &str) -> Result<String, String> {
    let client = reqwest::Client::new();
    let part = reqwest::multipart::Part::bytes(wav_bytes.to_vec())
        .file_name("darkdev_voice.wav")
        .mime_str("audio/wav")
        .map_err(|err| format!("Failed to prepare audio payload: {err}"))?;

    let form = reqwest::multipart::Form::new()
        .text("model", "whisper-1")
        .part("file", part);

    let res = client
        .post("https://api.openai.com/v1/audio/transcriptions")
        .bearer_auth(api_key)
        .multipart(form)
        .send()
        .await
        .map_err(|err| format!("Failed to contact Whisper API: {err}"))?;

    if !res.status().is_success() {
        return Err(format!("Whisper API error HTTP {}", res.status()));
    }

    let json: serde_json::Value = res
        .json()
        .await
        .map_err(|err| format!("Failed to parse Whisper response: {err}"))?;

    json.get("text")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Empty Whisper transcription".to_string())
}

async fn transcribe_with_gemini(wav_bytes: &[u8], api_key: &str) -> Result<String, String> {
    let encoded = base64::engine::general_purpose::STANDARD.encode(wav_bytes);
    let model = std::env::var("GEMINI_MODEL")
        .ok()
        .filter(|m| !m.trim().is_empty())
        .unwrap_or_else(|| "gemini-3.8-flash".to_string());
    let url = format!(
        "https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent?key={api_key}"
    );

    let body = serde_json::json!({
        "contents": [{
            "parts": [
                { "text": "Transkripsikan audio ini secara akurat dalam bahasa yang diucapkan. Jawab hanya teks transkripsinya tanpa tambahan lain." },
                { "inline_data": { "mime_type": "audio/wav", "data": encoded } }
            ]
        }]
    });

    let client = reqwest::Client::new();
    let res = client
        .post(&url)
        .json(&body)
        .send()
        .await
        .map_err(|err| format!("Failed to contact Gemini STT API: {err}"))?;

    if !res.status().is_success() {
        return Err(format!("Gemini STT API error HTTP {}", res.status()));
    }

    let json: serde_json::Value = res
        .json()
        .await
        .map_err(|err| format!("Failed to parse Gemini STT response: {err}"))?;

    json.pointer("/candidates/0/content/parts/0/text")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Empty Gemini transcription".to_string())
}
