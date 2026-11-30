# Spesifikasi Integrasi Antigravity, Chat & Voice Pipeline

Dokumen ini mendefinisikan protokol komunikasi lokal dengan **Antigravity**, registrasi **MCP Server**, antarmuka **Chat Bubble**, serta pipeline **STT & Cute Cat TTS**.

---

## 1. Local Event Server (`src-tauri/src/server.rs`)

Backend Rust menjalankan server HTTP/WebSocket lokal menggunakan `axum` di:
* **Host:** `127.0.0.1` (khusus lokal, tidak terekspos ke jaringan eksternal)
* **Port Default:** `49152`

### Endpoint HTTP REST
| Method | Endpoint | Request Body (JSON) | Fungsi |
| :--- | :--- | :--- | :--- |
| `GET` | `/health` | — | Cek status server, state, `silent_mode`, `scheduled_silent`, `audio_suppressed`, dan `autonomous_movement` Darkdev. |
| `POST` | `/event/state` | `{ "state": "idle" \| "working" \| "talking" \| "sleep", "reason"?: string }` | Mengubah state Darkdev berdasarkan sinyal hook Antigravity. |
| `POST` | `/event/speak` | `{ "text": string, "voice"?: boolean, "sfx"?: "mew" \| "purr" \| "auto" }` | Menampilkan *speech bubble* dan (opsional) memutar suara Cute Cat TTS. |
| `POST` | `/event/notify` | `{ "message": string, "duration_ms"?: number }` | Menampilkan notifikasi singkat di atas kepala Darkdev tanpa mengubah state permanen. |
| `POST` | `/event/activity` | `{ "activity": string, "state"?: PetState }` | Menampilkan aktivitas granular agent (mis. `"Mengedit main.ts"`) dan opsional memindahkan state (default `working`). |
| `POST` | `/event/attention` | `{ "reason": string, "tool"?: string }` | Memunculkan bubble peringatan + SFX saat agent butuh perhatian pengguna. |
| `POST` | `/event/result` | `{ "status": "success" \| "error", "summary"?: string }` | Menampilkan hasil akhir tugas: `success` → bubble hijau + `finish.wav` (selalu berbunyi, termasuk Silent Mode); `error` → bubble merah + `purr`. |

### WebSocket (Opsional / Real-time Stream)
* Endpoint: `ws://127.0.0.1:49152/ws`
* Digunakan jika Antigravity atau MCP client membutuhkan aliran status dua arah secara persisten.

---

## 2. Integrasi Antigravity (Hooks & MCP)

### A. Antigravity Hooks
* **Saat Antigravity mulai bekerja** (eksekusi prompt, menulis kode, menjalankan tool) → kirim `POST /event/state` dengan `{ "state": "working" }`.
* **Saat Antigravity selesai / menunggu input pengguna** → kirim `POST /event/state` dengan `{ "state": "idle" }` atau `POST /event/speak` untuk membacakan ringkasan hasil.

### B. MCP (Model Context Protocol) Server
Darkdev mendukung integrasi sebagai **MCP Server** (`mcp/darkdev-mcp-server.mjs`, stdio bridge ke local server `127.0.0.1:49152`, terdaftar global di `~/.gemini/config/mcp_config.json`) dengan tools berikut:
* `darkdev_set_state(state, reason?)`: Mengubah ekspresi/mode Darkdev.
* `darkdev_say(text, with_voice?, duration_ms?)`: Menampilkan pesan pada *speech bubble* dan memutar suara kucing jika `with_voice: true`.
* `darkdev_notify(message, duration_ms?)`: Menampilkan notifikasi singkat tanpa mengubah state permanen.
* `darkdev_activity(activity, state?)`: Menampilkan aktivitas granular agent pada indikator aktivitas (default state `working`).
* `darkdev_attention(reason, tool?)`: Meminta perhatian pengguna (bubble peringatan + SFX) saat agent butuh persetujuan.
* `darkdev_agent_result(status, summary?)`: Melaporkan hasil akhir tugas (`success`/`error`) untuk reaksi bubble hijau/merah + SFX.

### D. Hook Lifecycle Granular (`scripts/antigravity-hook.sh`)
Script hook adalah wrapper tipis ke `scripts/antigravity-hook.mjs` (Node) agar payload JSON dari stdin bisa diparse dengan aman. Perintah yang tersedia:
* `working` / `idle` / `talking` / `sleep`: Mengubah state (dipakai pada `PreInvocation` & `Stop`).
* `activity <text>`: Menampilkan aktivitas manual.
* `attention <reason> [tool]`: Memicu alert perhatian.
* `result success|error [text]`: Melaporkan hasil tugas manual.
* `tool`: Untuk hook `PreToolUse`; membaca `toolCall` dari stdin, menampilkan aktivitas (mis. `Menjalankan: npm test`), lalu mengembalikan `{ "decision": "allow" }`.
* `tool-done`: Untuk hook `PostToolUse`; jika `error` tidak kosong, mengirim `/event/result` dengan status `error`.
* `stop`: Untuk hook `Stop`; membaca `terminationReason`/`error` dan mengirim hasil `success`/`error`.

Contoh registrasi di `~/.gemini/config/hooks.json` (atau `.agents/hooks.json`):
```json
{
  "darkdev-assistant": {
    "PreInvocation": [
      { "type": "command", "command": "/path/ke/scripts/antigravity-hook.sh working", "timeout": 3 }
    ],
    "PreToolUse": [
      {
        "matcher": "run_command|write_to_file|replace_file_content|multi_replace_file_content|search_web",
        "hooks": [
          { "type": "command", "command": "/path/ke/scripts/antigravity-hook.sh tool", "timeout": 3 }
        ]
      }
    ],
    "PostToolUse": [
      {
        "matcher": "run_command|write_to_file|replace_file_content|multi_replace_file_content",
        "hooks": [
          { "type": "command", "command": "/path/ke/scripts/antigravity-hook.sh tool-done", "timeout": 3 }
        ]
      }
    ],
    "Stop": [
      { "type": "command", "command": "/path/ke/scripts/antigravity-hook.sh stop", "timeout": 5 }
    ]
  }
}
```

### C. Local OS Actions (`src-tauri/src/actions.rs`)
Melalui *Quick Prompt* atau *Push-to-Talk*, Darkdev juga mengenali perintah lokal yang aman (tanpa eksekusi shell) secara langsung:
* **Buka Aplikasi:** `buka <aplikasi>` / `open <app>` (misal `buka safari`, `buka chrome`, `buka vscode`, `buka notes`).
* **Buka URL & Shortcut Situs:** `buka https://...`, `buka github.com`, `buka localhost:3000`, `buka youtube` (hanya mengizinkan skema `http://` & `https://`).
* **Pencarian Web Cepat:** `cari <kata kunci>` / `search <query>` (membuka pencarian Google di browser default).

---

## 3. Interaksi Teks (Chat Bubble & Quick Prompt)

1. **Pemicu Quick Prompt:**
   * Klik dua kali (*double-click*) pada tubuh Darkdev, **atau**
   * Tekan *Global Hotkey*: `Cmd + Shift + D` (macOS) / `Ctrl + Shift + D` (Windows).
2. **Perilaku UI:**
   * Memunculkan *input box* melayang bergaya *dark cyber* di dekat Darkdev.
   * Tekan `Enter` untuk mengirim pesan ke Antigravity, `Esc` untuk menutup.
   * Saat *Quick Prompt* terbuka, *click-through* pada area input dinonaktifkan agar pengguna bisa mengetik normal.
3. **Response Bubble (*Speech Bubble*):**
   * Jawaban teks singkat ditampilkan di atas kepala Darkdev.
   * Hilang otomatis setelah durasi tertentu (default proporsional terhadap panjang teks, misal 5–10 detik) atau saat pengguna mengklik untuk menutupnya.

---

## 4. Pipeline Suara & Modulasi Kucing (`src-tauri/src/audio/`)

### A. Input Suara — STT (`mic.rs`)
1. **Capture:** Menggunakan crate `cpal` lintas platform.
2. **Aktivasi:** Mendukung **Push-to-Talk** (prioritas awal) dan **VAD (Voice Activity Detection)** (opsional/toggle).
3. **Transkripsi:**
   * Mode API: Kirim buffer audio ke API Gemini / Whisper via `reqwest`.
   * Mode Lokal (opsional): Integrasi `whisper-rs`.
4. **Output:** Teks hasil transkripsi diteruskan ke pipeline prompt yang sama dengan *Quick Prompt*.

### B. Output Suara — Cute Cat TTS & DSP (`voice_fx.rs`)
Alur pemrosesan audio sebelum diputar ke speaker via `rodio`:

```mermaid
flowchart LR
    TTS["TTS Audio Source (API / Lokal)"] --> DSP["Rust Audio DSP"]
    DSP -->|Pitch +15%..+25% & Speed 1.05x..1.1x| MIX["SFX Overlay (mew / purr)"]
    MIX --> PLAY["rodio Speaker Playback"]
    PLAY -->|RMS Amplitude Loop| LIP["IPC: darkdev://audio-amplitude"]
```

1. **Parameter Modulasi Suara Kucing:**
   * **Pitch Shift:** `+15%` hingga `+25%` (nada imut dan kecil).
   * **Playback Speed:** `1.05x` – `1.1x` (terkesan lincah).
   * **SFX Overlay:** Sisipan acak efek suara lembut (`mew.wav`, `purr.wav`) di awal atau akhir kalimat tertentu (dapat dimatikan di pengaturan).
2. **Audio-Reactive Lip-Sync:**
   * Selama audio diputar, state otomatis berada pada `TALKING`.
   * Backend menghitung nilai amplitudo (RMS) secara berkala (misal setiap 30–50 ms), menormalisasinya ke rentang `0.0` – `1.0`, lalu memancarkannya ke frontend via event `darkdev://audio-amplitude`.
   * Frontend memetakan nilai amplitudo ke frame mulut pada sprite `TALKING` dan intensitas gelombang suara holografis.
   * Setelah pemutaran selesai, state otomatis kembali ke `IDLE` (atau `WORKING` jika Antigravity masih aktif).
