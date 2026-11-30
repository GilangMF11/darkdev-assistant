# Darkdev Assistant

**Darkdev Assistant** adalah aplikasi *desktop pet* interaktif berbasis AI berbentuk kucing *cyber-developer* yang dibangun dengan **Tauri v2 (Rust + TypeScript + HTML5 Canvas + Tailwind CSS)** dan terintegrasi langsung dengan **Antigravity**.

Dokumentasi aturan, arsitektur, dan spesifikasi lengkap tersedia di folder [docs/README.md](./docs/README.md).

---

## Fitur Utama

* **Desktop Pet Transparan & Ringan:** Frameless, *always-on-top* (termasuk di atas aplikasi *macOS Fullscreen*), *click-through* presisi pada area transparan, *drag-and-drop*, dan *autonomous patrol* opsional.
* **5 Mode Animasi (State Machine):** `IDLE`, `WORKING`, `TALKING`, `SLEEP` (auto-sleep > 15 menit), dan `DRAGGING` — mendukung *sprite sheet* PNG (`assets/sprites/sprites.json`) dengan fallback animasi Canvas 2D.
* **Integrasi Antigravity:**
  * Local HTTP/WebSocket server (`127.0.0.1:49152`) via `axum`.
  * Helper CLI untuk Antigravity Hooks (`scripts/antigravity-hook.sh`).
  * MCP Server stdio (`mcp/darkdev-mcp-server.mjs`) dengan tools `darkdev_set_state`, `darkdev_say`, `darkdev_notify`, `darkdev_activity`, `darkdev_attention`, dan `darkdev_agent_result`.
* **Silent Mode & Finish Notification:** Toggle dari System Tray / klik kanan untuk membungkam TTS & SFX otomatis (bubble tetap tampil). Saat tugas berhasil, `assets/sfx/finish.wav` tetap diputar sebagai notifikasi penyelesaian.
* **Interaksi Teks & Suara Kucing:**
  * *Quick Prompt* melayang via **double-click** pada Darkdev atau *Global Hotkey* **`Cmd/Ctrl + Shift + D`**.
  * *Push-to-Talk* mikrofon (`cpal`) + STT cloud (Gemini / OpenAI Whisper).
  * Cute Cat TTS DSP (`rodio`, pitch `+16%`, voice Bahasa Indonesia `Damayanti` di macOS / `id-*` di Windows, overlay SFX `mew.wav` & `purr.wav`) dengan *lip-sync* amplitudo real-time.

---

## Menjalankan (Development)

```bash
npm install
npm run tauri dev
```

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

> **Catatan:** Tauri tidak bisa membuat installer Windows dari macOS/Linux. `"targets": "all"` hanya menghasilkan format untuk OS host. Gunakan mesin Windows, atau jalankan workflow **Build Windows Installer** (`.github/workflows/build-windows.yml`) dari tab **Actions** di GitHub — installer akan tersedia sebagai artifact `darkdev-windows-installers`.

---

## Integrasi Antigravity

### 1. Antigravity Hooks (CLI)
```bash
./scripts/antigravity-hook.sh working
./scripts/antigravity-hook.sh activity 'Mengedit src/main.ts'
./scripts/antigravity-hook.sh attention 'Menunggu persetujuan tool'
./scripts/antigravity-hook.sh result success 'Semua test sudah hijau'
./scripts/antigravity-hook.sh say 'Meow! Semua test sudah hijau!'
./scripts/antigravity-hook.sh idle
```

Hook granular (`PreToolUse`/`PostToolUse`/`Stop`) memakai subcommand `tool`, `tool-done`, dan `stop` yang membaca payload JSON dari stdin. Contoh konfigurasi lengkap ada di [docs/INTEGRATION_SPEC.md](./docs/INTEGRATION_SPEC.md).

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

---

## Variabel Environment Opsional

| Variable | Default | Fungsi |
| :--- | :--- | :--- |
| `DARKDEV_PORT` | `49152` | Port local HTTP/WebSocket server (`127.0.0.1`). |
| `DARKDEV_TTS_VOICE` | `Damayanti` (macOS) | Nama voice TTS macOS (`say -v '?'` untuk melihat daftar). |
| `GEMINI_API_KEY` | — | Mengaktifkan transkripsi suara (STT) via Gemini API. |
| `OPENAI_API_KEY` | — | Mengaktifkan transkripsi suara (STT) via OpenAI Whisper API. |
