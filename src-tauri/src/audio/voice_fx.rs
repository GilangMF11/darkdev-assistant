use crate::audio::{AudioAmplitudePayload, EVENT_AUDIO_AMPLITUDE};
use rodio::{buffer::SamplesBuffer, OutputStream, Sink};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

const MEW_WAV_BYTES: &[u8] = include_bytes!("../../../assets/sfx/mew.wav");
const PURR_WAV_BYTES: &[u8] = include_bytes!("../../../assets/sfx/purr.wav");
const FINISH_WAV_BYTES: &[u8] = include_bytes!("../../../assets/sfx/finish.wav");

#[derive(Debug, Clone, Copy)]
pub struct CatVoiceConfig {
    /// Pitch shift multiplier (+15% to +25% per PRD -> 1.15..=1.25).
    pub pitch_factor: f32,
    /// Additional playback speed multiplier (1.05..=1.10 per PRD).
    pub speed_factor: f32,
    pub enable_sfx: bool,
}

impl Default for CatVoiceConfig {
    fn default() -> Self {
        Self {
            // +16% pitch with calibrated base rate keeps Indonesian natural while sounding cute
            pitch_factor: 1.16,
            speed_factor: 1.05,
            enable_sfx: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CatSfx {
    None,
    Mew,
    Purr,
    Auto,
}

impl CatSfx {
    pub fn from_opt_str(value: Option<&str>) -> Self {
        match value.map(|s| s.to_ascii_lowercase()).as_deref() {
            Some("mew") => Self::Mew,
            Some("purr") => Self::Purr,
            Some("none") | Some("off") => Self::None,
            _ => Self::Auto,
        }
    }
}

#[derive(Debug, Clone)]
pub struct DecodedAudio {
    pub samples: Vec<f32>,
    pub sample_rate: u32,
    pub channels: u16,
}

/// Decodes a standard 16-bit PCM RIFF/WAVE byte slice into normalized mono/interleaved f32 samples.
pub fn decode_wav_pcm16(bytes: &[u8]) -> Result<DecodedAudio, String> {
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("Header WAV tidak valid".to_string());
    }

    let mut offset = 12usize;
    let mut channels: u16 = 1;
    let mut sample_rate: u32 = 22050;
    let mut bits_per_sample: u16 = 16;
    let mut pcm_data: Option<&[u8]> = None;

    while offset + 8 <= bytes.len() {
        let chunk_id = &bytes[offset..offset + 4];
        let chunk_size = u32::from_le_bytes([
            bytes[offset + 4],
            bytes[offset + 5],
            bytes[offset + 6],
            bytes[offset + 7],
        ]) as usize;
        let data_start = offset + 8;
        let data_end = data_start.saturating_add(chunk_size).min(bytes.len());

        if chunk_id == b"fmt " && data_end - data_start >= 16 {
            channels = u16::from_le_bytes([bytes[data_start + 2], bytes[data_start + 3]]);
            sample_rate = u32::from_le_bytes([
                bytes[data_start + 4],
                bytes[data_start + 5],
                bytes[data_start + 6],
                bytes[data_start + 7],
            ]);
            bits_per_sample = u16::from_le_bytes([bytes[data_start + 14], bytes[data_start + 15]]);
        } else if chunk_id == b"data" {
            pcm_data = Some(&bytes[data_start..data_end]);
            break;
        }

        // WAV chunks are word-aligned (even byte boundary)
        offset = data_end + (chunk_size % 2);
    }

    if bits_per_sample != 16 {
        return Err(format!("Format PCM {bits_per_sample}-bit belum didukung"));
    }

    let raw = pcm_data.ok_or_else(|| "Chunk data WAV tidak ditemukan".to_string())?;
    let mut samples = Vec::with_capacity(raw.len() / 2);
    for pair in raw.chunks_exact(2) {
        let s = i16::from_le_bytes([pair[0], pair[1]]);
        samples.push(f32::from(s) / 32768.0);
    }

    Ok(DecodedAudio {
        samples,
        sample_rate: sample_rate.max(8000),
        channels: channels.max(1),
    })
}

/// Encodes mono f32 samples (-1.0..1.0) into a 16-bit PCM WAV byte buffer.
pub fn encode_wav_pcm16_mono(samples: &[f32], sample_rate: u32) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let riff_size = 36_u32.saturating_add(data_len);
    let byte_rate = sample_rate.saturating_mul(2);

    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_size.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16_u32.to_le_bytes()); // PCM fmt chunk size
    out.extend_from_slice(&1_u16.to_le_bytes()); // PCM format = 1
    out.extend_from_slice(&1_u16.to_le_bytes()); // Mono
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&2_u16.to_le_bytes()); // Block align
    out.extend_from_slice(&16_u16.to_le_bytes()); // Bits per sample
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());

    for &sample in samples {
        let clamped = sample.clamp(-1.0, 1.0);
        let quantized = (clamped * 32767.0) as i16;
        out.extend_from_slice(&quantized.to_le_bytes());
    }

    out
}

/// Resamples mono audio by `rate_multiplier` (>1.0 raises pitch and speeds up smoothly).
pub fn resample_mono(samples: &[f32], rate_multiplier: f32) -> Vec<f32> {
    if samples.is_empty() || rate_multiplier <= 0.05 {
        return Vec::new();
    }

    let out_len = ((samples.len() as f32) / rate_multiplier).max(1.0) as usize;
    let mut out = Vec::with_capacity(out_len);

    for i in 0..out_len {
        let pos = (i as f32) * rate_multiplier;
        let idx = pos as usize;
        let frac = pos - (idx as f32);

        let a = samples.get(idx).copied().unwrap_or(0.0);
        let b = samples.get(idx + 1).copied().unwrap_or(a);
        let interp = a + (b - a) * frac;
        out.push(interp.clamp(-0.98, 0.98));
    }

    out
}

/// Computes normalized RMS amplitude in range `0.0..=1.0` for lip-sync animation.
pub fn compute_rms_normalized(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum_sq: f32 = samples.iter().map(|s| s * s).sum();
    let rms = (sum_sq / (samples.len() as f32)).sqrt();
    // Boost typical speech RMS (~0.08..0.25) into a vivid 0..1 lip-sync curve
    (rms * 3.8).clamp(0.0, 1.0)
}

fn downmix_to_mono(audio: &DecodedAudio) -> Vec<f32> {
    if audio.channels <= 1 {
        return audio.samples.clone();
    }
    let ch = usize::from(audio.channels);
    audio
        .samples
        .chunks_exact(ch)
        .map(|frame| frame.iter().sum::<f32>() / (ch as f32))
        .collect()
}

fn load_wav_at_rate(bytes: &[u8], target_rate: u32) -> Option<Vec<f32>> {
    let decoded = decode_wav_pcm16(bytes).ok()?;
    let mono = downmix_to_mono(&decoded);
    let ratio = (decoded.sample_rate as f32) / (target_rate as f32);
    Some(resample_mono(&mono, ratio))
}

fn load_sfx_at_rate(sfx: CatSfx, target_rate: u32, text: &str) -> Option<Vec<f32>> {
    let chosen_bytes = match sfx {
        CatSfx::None => return None,
        CatSfx::Mew => MEW_WAV_BYTES,
        CatSfx::Purr => PURR_WAV_BYTES,
        CatSfx::Auto => {
            if text.len() % 2 == 0 {
                MEW_WAV_BYTES
            } else {
                PURR_WAV_BYTES
            }
        }
    };

    load_wav_at_rate(chosen_bytes, target_rate)
}

/// Synthesizes base TTS speech to a WAV buffer using the host OS speech synthesizer.
pub fn synthesize_base_tts_wav(text: &str) -> Option<Vec<u8>> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }

    let tmp_path = std::env::temp_dir().join(format!(
        "darkdev_tts_{}.wav",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));

    #[cfg(target_os = "macos")]
    let ok = {
        // Default to Indonesian voice "Damayanti" (overridable via DARKDEV_TTS_VOICE).
        // Base rate 165 wpm compensates for pitch resampling so final tempo stays natural (~1.05x).
        let preferred_voice =
            std::env::var("DARKDEV_TTS_VOICE").unwrap_or_else(|_| "Damayanti".to_string());

        let with_voice = std::process::Command::new("/usr/bin/say")
            .arg("-v")
            .arg(&preferred_voice)
            .arg("-r")
            .arg("165")
            .arg("-o")
            .arg(&tmp_path)
            .arg("--data-format=LEI16@22050")
            .arg(trimmed)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);

        if with_voice {
            true
        } else {
            // Graceful fallback if preferred voice is not installed
            std::process::Command::new("/usr/bin/say")
                .arg("-r")
                .arg("165")
                .arg("-o")
                .arg(&tmp_path)
                .arg("--data-format=LEI16@22050")
                .arg(trimmed)
                .status()
                .map(|s| s.success())
                .unwrap_or(false)
        }
    };

    #[cfg(target_os = "windows")]
    let ok = {
        let escaped = trimmed.replace('\'', "''");
        let ps_script = format!(
            "Add-Type -AssemblyName System.Speech; $s = New-Object System.Speech.Synthesis.SpeechSynthesizer; $id = $s.GetInstalledVoices() | Where-Object {{ $_.VoiceInfo.Culture.Name -like 'id-*' }} | Select-Object -First 1; if ($id) {{ $s.SelectVoice($id.VoiceInfo.Name) }}; $s.Rate = -1; $s.SetOutputToWaveFile('{}'); $s.Speak('{}'); $s.Dispose()",
            tmp_path.display(),
            escaped
        );
        let mut cmd = std::process::Command::new("powershell");
        cmd.args(["-NoProfile", "-Command", &ps_script]);
        crate::platform::hide_console_window(&mut cmd)
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    };

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let ok = {
        // ponytail: pakai espeak-ng/espeak CLI bawaan Linux untuk TTS WAV tanpa crate eksternal
        let preferred_voice =
            std::env::var("DARKDEV_TTS_VOICE").unwrap_or_else(|_| "id".to_string());
        let mut synthesized = false;
        for bin in ["espeak-ng", "espeak"] {
            if std::process::Command::new(bin)
                .args(["-v", &preferred_voice, "-s", "160", "-w"])
                .arg(&tmp_path)
                .arg(trimmed)
                .status()
                .map(|s| s.success())
                .unwrap_or(false)
            {
                synthesized = true;
                break;
            }
            if std::process::Command::new(bin)
                .args(["-s", "160", "-w"])
                .arg(&tmp_path)
                .arg(trimmed)
                .status()
                .map(|s| s.success())
                .unwrap_or(false)
            {
                synthesized = true;
                break;
            }
        }
        synthesized
    };

    if !ok {
        let _ = std::fs::remove_file(&tmp_path);
        return None;
    }

    let bytes = std::fs::read(&tmp_path).ok();
    let _ = std::fs::remove_file(&tmp_path);
    bytes
}

/// Builds the modulated Cute Cat voice waveform (pitch +15..25%, speed 1.05..1.1x, optional SFX).
pub fn build_cat_voice_samples(text: &str, config: CatVoiceConfig, sfx: CatSfx) -> (Vec<f32>, u32) {
    let target_rate = 22_050_u32;
    let mut final_samples: Vec<f32> = Vec::new();

    // Optional soft cat SFX at the start of the utterance
    if config.enable_sfx {
        if let Some(sfx_samples) = load_sfx_at_rate(sfx, target_rate, text) {
            final_samples.extend_from_slice(&sfx_samples);
            // Tiny 50ms breath gap
            final_samples.resize(final_samples.len() + (target_rate as usize / 20), 0.0);
        }
    }

    if let Some(wav_bytes) = synthesize_base_tts_wav(text) {
        if let Ok(decoded) = decode_wav_pcm16(&wav_bytes) {
            let mono = downmix_to_mono(&decoded);
            let sr_ratio = (decoded.sample_rate as f32) / (target_rate as f32);
            // Apply pitch_factor (+15..+25%) directly; base TTS rate already keeps tempo natural
            let combined_factor = sr_ratio * config.pitch_factor.clamp(1.15, 1.25);
            let modulated = resample_mono(&mono, combined_factor);
            final_samples.extend_from_slice(&modulated);
        }
    }

    // Fallback: if OS TTS wasn't available, at least play the cute mew SFX
    if final_samples.is_empty() {
        if let Some(sfx_samples) = load_sfx_at_rate(CatSfx::Mew, target_rate, text) {
            final_samples = sfx_samples;
        }
    }

    (final_samples, target_rate)
}

/// Builds a short SFX-only waveform (no TTS) for lightweight success/alert cues.
pub fn build_sfx_samples(sfx: CatSfx, seed: &str) -> (Vec<f32>, u32) {
    let target_rate = 22_050_u32;
    let samples = load_sfx_at_rate(sfx, target_rate, seed).unwrap_or_default();
    (samples, target_rate)
}

/// Builds the completion notification waveform from `assets/sfx/finish.wav`.
pub fn build_finish_notification_samples() -> (Vec<f32>, u32) {
    let target_rate = 22_050_u32;
    let samples = load_wav_at_rate(FINISH_WAV_BYTES, target_rate).unwrap_or_default();
    (samples, target_rate)
}

/// Plays samples on the default audio output via `rodio` while emitting real-time lip-sync amplitude.
pub fn play_with_lipsync(
    app: &AppHandle,
    samples: Vec<f32>,
    sample_rate: u32,
) -> Result<(), String> {
    if samples.is_empty() {
        return Ok(());
    }

    let (_stream, stream_handle) =
        OutputStream::try_default().map_err(|err| format!("Gagal membuka output audio: {err}"))?;
    let sink =
        Sink::try_new(&stream_handle).map_err(|err| format!("Gagal membuat rodio Sink: {err}"))?;

    let total_samples = samples.len();
    let buffer = SamplesBuffer::new(1, sample_rate, samples.clone());
    sink.append(buffer);

    let start = Instant::now();
    let window_samples = ((sample_rate as usize) / 25).max(1); // 40ms analysis window

    while !sink.empty() {
        let elapsed_secs = start.elapsed().as_secs_f32();
        let center = (elapsed_secs * (sample_rate as f32)) as usize;
        if center >= total_samples {
            break;
        }
        let end = (center + window_samples).min(total_samples);
        let level = compute_rms_normalized(&samples[center..end]);

        let _ = app.emit(EVENT_AUDIO_AMPLITUDE, AudioAmplitudePayload { level });
        std::thread::sleep(Duration::from_millis(40));
    }

    sink.sleep_until_end();
    let _ = app.emit(EVENT_AUDIO_AMPLITUDE, AudioAmplitudePayload { level: 0.0 });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wav_roundtrip_preserves_samples() {
        let input = vec![0.0, 0.5, -0.5, 0.25, -0.25];
        let encoded = encode_wav_pcm16_mono(&input, 16_000);
        let decoded = decode_wav_pcm16(&encoded).expect("should decode generated wav");

        assert_eq!(decoded.sample_rate, 16_000);
        assert_eq!(decoded.channels, 1);
        assert_eq!(decoded.samples.len(), input.len());
        for (a, b) in input.iter().zip(decoded.samples.iter()) {
            assert!((a - b).abs() < 0.002);
        }
    }

    #[test]
    fn embedded_cat_sfx_decode_cleanly() {
        let mew = decode_wav_pcm16(MEW_WAV_BYTES).expect("mew.wav should decode");
        let purr = decode_wav_pcm16(PURR_WAV_BYTES).expect("purr.wav should decode");
        assert!(!mew.samples.is_empty());
        assert!(!purr.samples.is_empty());
    }

    #[test]
    fn embedded_finish_notification_decodes_cleanly() {
        let (samples, rate) = build_finish_notification_samples();
        assert_eq!(rate, 22_050);
        assert!(!samples.is_empty());

        let duration_secs = samples.len() as f32 / rate as f32;
        assert!((1.5..=3.0).contains(&duration_secs));
    }

    #[test]
    fn resample_raises_pitch_and_shortens_buffer() {
        let input = vec![0.5_f32; 1000];
        let out = resample_mono(&input, 1.25);
        assert_eq!(out.len(), 800);
    }

    #[test]
    fn rms_is_zero_for_silence_and_bounded_for_signal() {
        assert_eq!(compute_rms_normalized(&[0.0; 128]), 0.0);
        let loud = compute_rms_normalized(&[0.9; 128]);
        assert!((0.9..=1.0).contains(&loud));
    }
}
