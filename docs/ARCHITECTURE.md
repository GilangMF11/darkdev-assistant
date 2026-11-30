# Arsitektur Sistem — Darkdev Assistant

Dokumen ini mendefinisikan arsitektur teknis, pemilihan *tech stack*, struktur direktori, serta kontrak komunikasi antara backend Rust dan frontend web pada **Tauri v2**.

---

## 1. Tech Stack Resmi

### Backend (Rust / `src-tauri`)
| Komponen | Crate / Teknologi | Fungsi |
| :--- | :--- | :--- |
| Desktop Framework | `tauri` (v2) | Manajemen jendela transparan, IPC, System Tray, packaging lintas OS. |
| Async Runtime | `tokio` | Menjalankan server lokal, event loop async, dan task audio secara non-blocking. |
| Local Server | `axum` (+ WebSocket / `tokio-tungstenite` jika diperlukan) | Menerima event/hook dari Antigravity di `localhost:49152`. |
| Audio Input (STT) | `cpal` | Menangkap audio mikrofon lintas platform (macOS & Windows). |
| Audio Output & DSP | `rodio` | Pemutaran audio TTS, *pitch/speed shifting*, dan overlay SFX kucing. |
| HTTP Client | `reqwest` | Komunikasi ke API STT/TTS (Gemini/Whisper) jika mode cloud aktif. |
| Global Shortcut | `tauri-plugin-global-shortcut` | Hotkey global (contoh: `Cmd/Ctrl + Shift + D`) untuk Quick Prompt. |
| Serialization | `serde`, `serde_json` | Serialisasi payload IPC, REST/WS, dan konfigurasi. |

### Frontend (`src`)
| Komponen | Teknologi | Fungsi |
| :--- | :--- | :--- |
| Rendering Animasi | HTML5 `<canvas>` / CSS Sprite Animation | Rendering *sprite sheet* 2D dengan overhead memori seminimal mungkin. |
| Bahasa | TypeScript (Vanilla TS atau Svelte/React ringan) | Logika animasi, listener event Tauri, dan interaksi UI. |
| Styling | Tailwind CSS | Styling *chat bubble*, *quick prompt*, dan menu pengaturan bergaya *dark cyber*. |

> **Aturan Dependency:** Hindari library frontend berat (seperti game engine besar atau UI kit penuh) demi menjaga penggunaan RAM tetap di bawah batas 80–120 MB saat *idle*.

---

## 2. Struktur Folder Standar

Semua file kode dan aset harus mengikuti struktur berikut (mengacu pada PRD Bagian 6):

```text
darkdev-assistant/
├── darkdev_assistant_prd.md     # PRD utama
├── README.md                    # Panduan penggunaan, build, Hooks & MCP
├── docs/                        # Dokumentasi aturan & spesifikasi (folder ini)
├── mcp/
│   └── darkdev-mcp-server.mjs   # Stdio MCP Server (darkdev_set_state, darkdev_say, darkdev_notify)
├── scripts/
│   └── antigravity-hook.sh      # Helper CLI untuk Antigravity lifecycle hooks
├── assets/
│   ├── sprites/                 # Metadata sprites.json & sprite sheet PNG transparan
│   └── sfx/                     # Efek suara kucing (mew.wav, purr.wav)
├── src/                         # Frontend (Canvas Animator & Chat Bubble UI)
│   ├── index.html
│   ├── main.ts                  # Entry point, loop animasi, UI bubble/prompt & listener Tauri
│   ├── petPhysics.ts            # Logika drag-and-drop, alpha hit-test & bounds clamping
│   ├── spriteAnimator.ts        # Sprite sheet player + fallback prosedural 5 state
│   ├── types.ts                 # Definisi TypeScript bersama untuk IPC & sprite manifest
│   └── styles.css               # Konfigurasi Tailwind v4 & style dark cyber
└── src-tauri/                   # Backend Rust
    ├── Cargo.toml               # Daftar dependencies Rust (MSRV 1.86)
    ├── Info.plist               # Izin mikrofon macOS (NSMicrophoneUsageDescription)
    ├── tauri.conf.json          # Konfigurasi jendela transparan, always-on-top & packaging
    └── src/
        ├── main.rs              # Binary entry point Tauri
        ├── lib.rs               # Orchestrator Tauri, IPC commands, monitors & shortcut
        ├── actions.rs           # Local OS Actions aman (buka aplikasi, buka URL, pencarian)
        ├── platform.rs          # Optimasi macOS AppKit fullscreen, Windows & persistensi posisi
        ├── server.rs            # Local HTTP/WS server (127.0.0.1:49152) untuk hook Antigravity
        ├── state.rs             # Manajemen state Darkdev (Idle/Working/Talking/Sleep/Dragging)
        ├── tray.rs              # Native System Tray & kontrol mode manual
        └── audio/
            ├── mod.rs           # Orchestrator audio & lip-sync amplitude emitter
            ├── mic.rs           # Rekam suara (cpal + RMS VAD + STT Whisper/Gemini)
            └── voice_fx.rs      # Pitch shifter (+16%), SFX overlay & playback (rodio)
```

---

## 3. Alur Data & Batas Tanggung Jawab

```mermaid
flowchart LR
    AG["Antigravity Agent / MCP / Hooks"] -->|HTTP / WS :49152| SRV["Rust: server.rs"]
    SRV --> ST["Rust: state.rs"]
    MIC["Mikrofon (cpal)"] --> AUD["Rust: audio/"]
    AUD -->|Amplitudo Real-time| IPC["Tauri IPC Events"]
    ST -->|State Change Event| IPC
    IPC --> FE["Frontend: Canvas & Chat UI"]
    FE -->|Tauri Commands| ST
    FE -->|User Prompt / Drag| AUD
```

* **Single Source of Truth untuk State:** State utama Darkdev (`IDLE`, `WORKING`, `TALKING`, `SLEEP`, `DRAGGING`) dikelola di backend Rust (`state.rs`) menggunakan `Arc<Mutex<AppState>>` atau `RwLock`, lalu dipancarkan ke frontend melalui Tauri Event.
* **Frontend Bersifat Reaktif:** Frontend merender animasi sesuai event dari Rust dan mengirimkan aksi pengguna (drag start/end, klik, input teks, toggle mode) ke Rust via Tauri Commands.

---

## 4. Kontrak IPC (Tauri Commands & Events)

### Rust → Frontend (Events)
| Event Name | Payload JSON | Deskripsi |
| :--- | :--- | :--- |
| `darkdev://state-changed` | `{ "state": "idle" \| "working" \| "talking" \| "sleep" \| "dragging", "reason"?: string }` | Dipancarkan setiap kali state Darkdev berubah. |
| `darkdev://chat-response` | `{ "text": string, "duration_ms"?: number }` | Menampilkan teks balasan pada *speech bubble*. |
| `darkdev://activity-changed` | `{ "activity": string, "state": PetState }` | Menampilkan aktivitas granular agent pada indikator aktivitas bawah karakter. |
| `darkdev://attention` | `{ "reason": string, "tool"?: string }` | Menampilkan bubble peringatan saat agent butuh perhatian pengguna. |
| `darkdev://agent-result` | `{ "status": "success" \| "error", "summary": string, "duration_ms": number }` | Menampilkan hasil akhir tugas agent (bubble hijau/merah + SFX). |
| `darkdev://focus-status` | `{ "silentHoursActive": bool, "silentHoursEnabled": bool, "allowFinishSound": bool, "until"?: string, "snoozeUntil"?: string, "reason"?: string }` | Status Silent Hours / DND terjadwal. |
| `darkdev://audio-amplitude` | `{ "level": number }` (`0.0` – `1.0`) | Dipancarkan saat mode `TALKING` untuk menggerakkan animasi mulut (*lip-sync*). |
| `darkdev://toggle-prompt` | `{}` | Dipicu oleh Global Shortcut untuk membuka/menutup *Quick Prompt*. |

### Frontend → Rust (Commands)
| Command | Parameter | Deskripsi |
| :--- | :--- | :--- |
| `set_pet_state` | `state: PetState` | Mengubah state secara manual (misal dari drag atau context menu). |
| `set_ignore_cursor_events` | `ignore: bool` | Mengatur mode *click-through* jendela berdasarkan posisi kursor. |
| `send_user_prompt` | `text: String` | Mengirim teks dari *Quick Prompt* ke pipeline Antigravity. |
| `start_voice_capture` / `stop_voice_capture` | — | Memulai/menghentikan rekaman *Push-to-Talk*. |
| `get_current_state` | — | Mengambil state awal saat frontend selesai dimuat. |
| `get_settings` / `set_autonomous_movement` | `enabled?: bool` | Membaca/mengubah pengaturan pet (auto-walk). |
| `set_silent_mode` | `enabled: bool` | Mengaktifkan/menonaktifkan Silent Mode (membungkam TTS & SFX otomatis). Dipersist ke `settings.json`. |
| `focus_get_config` / `focus_save_config` | `config?: FocusConfig` | Membaca/menyimpan jadwal Silent Hours (`focus.json`). |
| `focus_get_status` | — | Status Silent Hours aktif, `until`, dan snooze. |
| `focus_snooze` / `focus_skip_today` | `minutes?: u32` | Override sementara Silent Hours. |

---

## 5. Anggaran Performa (Resource Budgets)

* **RAM (Idle):** Maksimal **80–120 MB** (gabungan proses Rust + WebView).
* **CPU (Idle):** Maksimal **< 2%** saat tidak ada pemrosesan audio/STT/TTS.
* **Frame Rate Animasi:** Gunakan *frame throttling* pada loop `<canvas>` sesuai FPS sprite (misal 12–24 FPS saat `IDLE`/`SLEEP`, hingga 30–60 FPS saat `DRAGGING`/`TALKING`) agar tidak membebani GPU/CPU secara sia-sia.
