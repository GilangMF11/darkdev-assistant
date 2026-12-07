# Darkdev Assistant

**Darkdev Assistant** adalah aplikasi *desktop pet* & *AI developer workbench* interaktif berbentuk kucing *cyber-developer* yang dibangun dengan **Tauri v2 (Rust + TypeScript + HTML5 Canvas + Tailwind CSS)** dan terintegrasi langsung dengan **Antigravity**.

Dokumentasi arsitektur, spesifikasi, dan riwayat perubahan tersedia di [docs/README.md](./docs/README.md) dan [CHANGELOG.md](./CHANGELOG.md).

---

## Fitur Utama

### 1. Desktop Pet Transparan & Interaktif
* **Ringan & Always-on-Top:** Window transparan *frameless* yang tetap tampil di atas aplikasi (termasuk *macOS Fullscreen*), *click-through* presisi pada area transparan, *drag-and-drop*, dan *autonomous patrol* opsional.
* **5 Mode Animasi (State Machine):** `IDLE`, `WORKING`, `TALKING`, `SLEEP` (auto-sleep > 15 menit), dan `DRAGGING` — mendukung *sprite sheet* PNG (`assets/sprites/sprites.json`) dengan fallback animasi Canvas 2D.
* **Interaksi Cepat & Suara Kucing:**
  * *Quick Prompt* melayang via **double-click** pada Darkdev atau *Global Hotkey* **`Cmd/Ctrl + Shift + D`**.
  * *Push-to-Talk* mikrofon (`cpal`) + transkripsi suara (STT) via **Gemini** atau **OpenAI Whisper**.
  * Cute Cat TTS DSP (`rodio`, pitch `+16%`, voice Bahasa Indonesia `Damayanti` di macOS / `id-*` di Windows, overlay SFX `mew.wav` & `purr.wav`) dengan *lip-sync* amplitudo real-time.
* **Silent Mode & Silent Hours Otomatis:** Toggle dari System Tray / klik kanan untuk membungkam TTS & SFX otomatis (bubble tetap tampil, `assets/sfx/finish.wav` tetap diputar saat tugas selesai). Jadwal senyap (lintas tengah malam, pilih hari, Snooze 1 jam, Skip malam ini) dapat diatur lewat **Focus & Schedule...** dan disimpan di `focus.json`.
* **Reaksi Proaktif & Kustomisasi Visual:** Reaksi kontekstual otomatis saat macro build/test selesai atau gagal, meeting dimulai, serta pengingat istirahat setelah 50 menit coding terus-menerus. Tersedia **4 skin sprite kucing** dan **4 aksesoris kepala** yang sinkron secara live.

### 2. Darkdev Studio (Workbench Terpisah)
Dapat dibuka dari menu klik kanan pet (**Darkdev Studio**) atau System Tray (**Open Darkdev Studio...**) dalam jendela *resizable* terpisah (mendukung multi-window dengan sesi terminal terisolasi per jendela):
* **Darkdev Senior Squad (PM → UI/UX → Architect → Engineer → Reviewer → QA):** Pipeline kolaborasi multi-role profesional berbasis *Shared Context Hub* (`.darkdev/squad/<slug>/`), *Skill Discovery* (`SKILL.md` / `.agents/rules/`, mendukung `obra/superpowers`, `cloudflare/security-audit-skill`, `unslop`, dan `ponytail`), *Two-Stage Code Review*, *Evidence Before Claims*, diskusi lintas peran `@mention`, dan auto-handoff terkontrol.
* **Workspace, Editor & Global Search:** File explorer pohon direktori dengan filter, multi-tab editor dengan *syntax highlighting*, Find & Replace (`Cmd/Ctrl+F`), comment toggle (`Cmd/Ctrl+/`), Word Wrap, **Preview Markdown** live side-by-side (termasuk tabel GFM), **Split View**, **Global Search (`Cmd/Ctrl+Shift+F`)**, serta **Recent Workspaces Switcher**.
* **Terminal Interaktif:** Sesi shell CLI real-time terisolasi per window dengan streaming output, riwayat perintah (`ArrowUp`/`ArrowDown`), dan kontrol `Start/Restart`, `Stop`, `Clear`.
* **Git Workflow & AI Review:** Stage/Unstage/Discard, Branch Switcher, Commit, **AI Commit Message**, serta **AI Pre-Push Code Review** lengkap dengan tombol perbaikan otomatis menggunakan AI agent.
* **AI Inline Refactor & Chat Workspace:** Render Markdown, streaming response real-time, riwayat sesi chat persisten per proyek (`studio_chats.json`), **Slash Commands & Prompt Library** (`/review`, `/test`, `/explain`, `/security`, `/docs`, + prompt kustom), dan tab **Agent Log**.
* **Macro & Clipboard History:** Perintah rutin (`macros.json`, bawaan *Cargo Test*, *Frontend Build*, *Git Status*, *Git Push*) dengan pintasan `Cmd+Shift+1..4`, serta **Clipboard History** (maks. 30 item) dengan tombol 1-klik **Jelaskan Error** dan **Perbaiki**.
* **Auto-Updater In-App & Tema Studio:** Cek pembaruan langsung dari Top Bar Studio (**`v0.1.2 · Update`**), menu klik kanan pet, modal Settings, maupun System Tray (verifikasi tanda tangan Ed25519 + Safety Guard untuk Windows NSIS, macOS `.app`, & Linux `.AppImage`), ditambah 4 pilihan tema warna (`Cyber Cyan`, `Matrix Emerald`, `Synthwave Violet`, `Amber Forge`).

### 3. AI Multi-Provider & Native Agent Mode
* **6 Provider AI:** Mendukung **Gemini**, **Antigravity (`agy` CLI)** (streaming `stream-json`, `--resume` per proyek, & dropdown daftar model langsung dari `agy models`), **GitHub Copilot (`copilot` CLI)** (OAuth login resmi & cek status auth), **OpenAI**, **Anthropic (Claude)**, dan **Ollama (Lokal)**.
* **Native Agent Mode (12 Tools Bawaan):**
  * **6 Developer Tools** (terisolasi di dalam workspace): `list_dir`, `read_file`, `search_text`, `write_file`, `edit_file`, `run_command`.
  * **6 Browser Tools (macOS)** (Chrome, Arc, Brave, Edge, Safari): `browser_list_tabs`, `browser_read_page`, `browser_open_url`, `browser_switch_tab`, `browser_run_js`, `browser_play_youtube`.
* **Human-in-the-Loop Approval:** Aksi mutatif (`write_file`, `edit_file`, `run_command`, `browser_run_js`) meminta persetujuan interaktif (**Izinkan**, **Izinkan Semua Sesi Ini**, **Tolak**, atau **Stop Agent**) baik di jendela pet maupun di Darkdev Studio.

### 4. Aksi Lokal Cepat & Konteks Desktop Bertingkat (Level 1–4)
* **Aksi Lokal Cepat (Pet & Studio Chat):** Buka/tutup aplikasi (`buka/tutup <app>`), kontrol media global & spesifik aplikasi (**Spotify** & **Apple Music**), volume/mute sistem, serta kontrol tab browser & YouTube lintas tab (`ganti lagu ke <judul>`, `pause youtube`, `tutup tab`, `reload tab`).
* **Konteks Desktop Bertingkat (macOS):**
  * **Level 1 (Default):** Deteksi aplikasi aktif & kategori (`coding`, `browser`, `meeting`, `communication`, `design`, `media`).
  * **Level 2 (Opt-in, Accessibility API):** Judul window aktif & deteksi otomatis meeting (Google Meet, Zoom, Teams).
  * **Level 3 (Opt-in, On-Demand):** URL tab aktif browser & judul lagu Spotify/Apple Music saat prompt dikirim.
  * **Level 4 (Opt-in, Screen Recording):** *Screen Vision* multimodal hanya saat dipicu eksplisit oleh user (mis. `lihat layar`, `analisa error ini`).

### 5. Privasi & Keamanan
* **Workspace Sandboxing:** Normalisasi path leksikal untuk memblokir *directory traversal* (`../`) keluar dari direktori workspace.
* **Filter Aplikasi & Data Sensitif:** Mengabaikan password manager (`1Password`, `Bitwarden`, `Keychain Access`, dll.), menyaring judul window/URL sensitif (login, OAuth, banking, incognito, `.env`), serta memfilter otomatis OTP, JWT, private key, dan API key dari Clipboard History.
* **Screen Vision Sementara:** Tangkapan layar diproses on-demand (maks. `1280px`) dan berkas sementara langsung dihapus setelah dikirim.

---

## Prasyarat

* **Node.js** (disarankan v20+) & **npm**
* **Rust** `>= 1.86` (via [rustup](https://rustup.rs/))
* **macOS:** Xcode Command Line Tools (`xcode-select --install`)
* **Linux:** Dependensi sistem WebKitGTK & AppIndicator (lihat bagian Build Linux di bawah)
* **Windows:** Microsoft C++ Build Tools & WebView2

---

## Menjalankan (Development)

1. Salin file environment contoh (opsional, pengaturan API key juga bisa diisi langsung melalui modal **AI Settings** di dalam aplikasi):
   ```bash
   cp .env.example .env
   ```
2. Pasang dependensi dan jalankan aplikasi dalam mode development:
   ```bash
   npm install
   npm run tauri dev
   ```

## Pengujian & Verifikasi

```bash
# Jalankan unit test backend Rust
cargo test --manifest-path src-tauri/Cargo.toml --all-targets

# Jalankan unit test frontend (Markdown & Squad helpers)
node --test tests/*

# Cek tipe TypeScript dan build frontend (index.html & studio.html)
npm run build
```

---

## Build Installer Produksi

* **macOS (`.app` & `.dmg`):**
  ```bash
  npm run tauri build
  ```
* **Windows (`.exe` & `.msi` — jalankan di mesin Windows):**
  ```bash
  npm run tauri build
  ```
  Output: `src-tauri/target/release/bundle/msi/*.msi` dan `src-tauri/target/release/bundle/nsis/*-setup.exe`.
* **Linux (`.deb`, `.rpm`, `.AppImage` — jalankan di mesin Linux):**
  ```bash
  sudo apt install libwebkit2gtk-4.1-dev build-essential curl wget file \
    libxdo-dev libssl-dev libayatana-appindicator3-dev librsvg2-dev libasound2-dev
  npm run tauri build
  ```
  Output: `src-tauri/target/release/bundle/deb/*.deb`, `.../rpm/*.rpm`, dan `.../appimage/*.AppImage`.
  Untuk ikon tray di GNOME, pastikan `libayatana-appindicator3-1` terpasang dan ekstensi **AppIndicator** aktif. Penempatan window absolut dan global shortcut hanya andal di sesi **X11**; Wayland membatasi keduanya.

> **Catatan:** Tauri tidak bisa membuat installer Windows/Linux dari macOS. `"targets": "all"` hanya menghasilkan format untuk OS host. Gunakan mesin sesuai OS, atau jalankan workflow **Build Windows Installer** / **Build Linux Installer** (`.github/workflows/`) dari tab **Actions** di GitHub — installer tersedia sebagai artifact `darkdev-windows-installers` / `darkdev-linux-installers`.

---

## Pintasan Keyboard

| Konteks | Pintasan | Fungsi |
| :--- | :--- | :--- |
| Global | `Cmd/Ctrl + Shift + D` | Buka / fokus *Quick Prompt* Darkdev |
| Pet | Double-click karakter | Buka *Quick Prompt* |
| Pet | Klik kanan / System Tray | Buka Darkdev Studio, Silent Mode, Focus & Schedule, AI Settings |
| Studio | `Cmd/Ctrl + S` | Simpan file aktif di editor |
| Studio | `Cmd/Ctrl + F` | Find & Replace di editor |
| Studio | `Cmd/Ctrl + Shift + F` | Global Search di seluruh workspace |
| Studio | `Cmd/Ctrl + /` | Toggle komentar baris |
| Studio | `Cmd + Shift + 1..4` | Jalankan Macro #1–#4 di terminal |

---

## Integrasi Antigravity

Darkdev menjalankan local HTTP/WebSocket server di `127.0.0.1:49152` (dapat diubah via `DARKDEV_PORT`).

### 1. Antigravity Hooks (CLI)
Tersedia bridge lintas platform `scripts/antigravity-hook.mjs` (mencetak JSON valid ke stdout untuk Antigravity) dan wrapper shell `scripts/antigravity-hook.sh`:

```bash
node ./scripts/antigravity-hook.mjs working
node ./scripts/antigravity-hook.mjs activity 'Mengedit src/main.ts'
node ./scripts/antigravity-hook.mjs attention 'Menunggu persetujuan tool'
node ./scripts/antigravity-hook.mjs result success 'Semua test sudah hijau'
node ./scripts/antigravity-hook.mjs say 'Meow! Semua test sudah hijau!'
node ./scripts/antigravity-hook.mjs idle
```

Hook granular (`PreToolUse`/`PostToolUse`/`Stop`) memakai subcommand `tool`, `tool-done`, dan `stop` yang membaca payload JSON dari stdin. Contoh konfigurasi lengkap tersedia di [docs/INTEGRATION_SPEC.md](./docs/INTEGRATION_SPEC.md).

### 2. Registrasi MCP Server
Tambahkan konfigurasi berikut pada konfigurasi MCP Antigravity Anda:

```json
{
  "mcpServers": {
    "darkdev": {
      "command": "node",
      "args": ["/path/ke/darkdev-assistant/mcp/darkdev-mcp-server.mjs"],
      "env": {
        "DARKDEV_PORT": "49152"
      }
    }
  }
}
```

Tools MCP yang tersedia: `darkdev_set_state`, `darkdev_say`, `darkdev_notify`, `darkdev_activity`, `darkdev_attention`, dan `darkdev_agent_result`.

### 3. Endpoint Local Server (`http://127.0.0.1:49152`)
* `GET /health` — Status server, state pet saat ini, dan informasi `active_app`.
* `POST /event/state` — Ubah state pet (`IDLE`, `WORKING`, `TALKING`, `SLEEP`).
* `POST /event/speak` — Tampilkan bubble dan ucapkan pesan via TTS.
* `POST /event/notify` — Tampilkan notifikasi singkat.
* `POST /event/activity` — Tampilkan aktivitas granular agen.
* `POST /event/attention` — Beri peringatan saat agen butuh perhatian/persetujuan.
* `POST /event/result` — Laporkan hasil akhir sesi agen (`success`/`error`) + SFX `finish.wav`.
* `GET /ws` — WebSocket event stream.

---

## Struktur Proyek

```text
darkdev-assistant/
├── src/                  # Frontend TypeScript (index.html untuk Pet, studio.html untuk Workbench)
├── src-tauri/src/        # Backend Rust (state, server, ai, agent, browser, terminal, workspace, audio, vision, clipboard, focus)
├── assets/               # Aset sprite sheet (sprites/) dan efek suara (sfx/)
├── mcp/                  # MCP Server stdio (darkdev-mcp-server.mjs)
├── scripts/              # Bridge CLI untuk Antigravity Hooks (.mjs & .sh)
├── docs/                 # Dokumentasi arsitektur, aturan coding, PRD, & spesifikasi integrasi
└── .github/workflows/    # CI build installer Windows & Linux
```

---

## Variabel Environment Opsional

Seluruh pengaturan AI juga dapat dikonfigurasi langsung melalui UI **AI Settings** di dalam aplikasi (tersimpan di direktori konfigurasi aplikasi). Variabel environment berikut dapat diatur di `.env` atau shell:

| Variable | Default | Fungsi |
| :--- | :--- | :--- |
| `DARKDEV_PORT` | `49152` | Port local HTTP/WebSocket server (`127.0.0.1`). |
| `DARKDEV_WORKSPACE` | direktori aktif | Path workspace default untuk Native Agent Mode & Darkdev Studio. |
| `DARKDEV_LLM_PROVIDER` | `gemini` | Provider AI default (`gemini`, `antigravity`, `openai`, `anthropic`, `ollama`). |
| `DARKDEV_LLM_MODEL` | sesuai provider | Override nama model untuk OpenAI, Anthropic, Ollama, atau Antigravity. |
| `DARKDEV_AGY_BIN` | auto-detect `agy` | Path binary CLI Antigravity (`agy`) kustom. |
| `GEMINI_API_KEY` | — | API key Google Gemini (untuk AI Chat, Agent Mode, Vision, & STT). |
| `GEMINI_MODEL` | `gemini-flash-lite-latest` | Nama model Gemini yang digunakan. |
| `OPENAI_API_KEY` | — | API key OpenAI (untuk AI Chat, Agent Mode, & STT Whisper). |
| `ANTHROPIC_API_KEY` | — | API key Anthropic (Claude). |
| `OLLAMA_BASE_URL` | `http://127.0.0.1:11434` | URL server Ollama lokal. |
| `DARKDEV_TTS_VOICE` | `Damayanti` (macOS) | Nama voice TTS macOS (`say -v '?'` untuk melihat daftar). |
