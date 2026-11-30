# Roadmap & Checklist Implementasi — Darkdev Assistant

Roadmap ini memecah pengembangan menjadi 5 fase berurutan sesuai PRD Bagian 8. Setiap fase memiliki **Definition of Done (DoD)** yang wajib terpenuhi sebelum melanjutkan ke fase berikutnya.

---

## Fase 1: Fondasi & Jendela Transparan (MVP)
- [x] Inisialisasi proyek **Tauri v2 + Rust + TypeScript + Tailwind CSS** sesuai struktur di [ARCHITECTURE.md](./ARCHITECTURE.md).
- [x] Konfigurasi jendela: *frameless*, *transparent*, *always-on-top*, tanpa bayangan jendela bawaan.
- [x] Implementasi *click-through* (`set_ignore_cursor_events`) agar area transparan meneruskan klik ke aplikasi di belakangnya, sementara tubuh Darkdev tetap merespons klik.
- [x] Menampilkan karakter Darkdev statis di `<canvas>` dan mendukung *drag-and-drop* dengan *screen bounds clamping*.
- [ ] **DoD Fase 1:** Aplikasi berjalan lancar di desktop tanpa border/background, dapat diseret bebas, area transparan tembus klik, dan RAM idle < 120 MB *(verifikasi visual/runtime oleh pengguna melalui `npm run tauri dev`)*.

---

## Fase 2: Sistem Animasi & State Machine
- [x] Menyiapkan metadata `sprites.json` di `assets/sprites/` + `SpriteAnimator` yang mendukung *sprite sheet* PNG transparan (`IDLE`, `WORKING`, `TALKING`, `SLEEP`, `DRAGGING`) dengan animasi 5-state prosedural sebagai fallback otomatis.
- [x] Implementasi `src-tauri/src/state.rs` dengan aturan transisi, prioritas `DRAGGING`, dan timer auto-sleep (> 15 menit *idle*).
- [x] Implementasi loop animasi `<canvas>` berbasis `deltaTime` yang reaktif terhadap event `darkdev://state-changed`, `darkdev://facing-changed`, dan `darkdev://audio-amplitude`.
- [x] Menambahkan **System Tray** & *context menu* klik kanan untuk tes ganti mode manual dan toggle *autonomous movement*.
- [ ] **DoD Fase 2:** Semua 5 state dapat bertransisi mulus tanpa *flicker*, CPU idle < 2%, dan menu tray berfungsi *(verifikasi visual/runtime via `npm run tauri dev`)*.

---

## Fase 3: Integrasi Antigravity & Interaksi Teks
- [x] Implementasi local HTTP/WS server di `src-tauri/src/server.rs` (`127.0.0.1:49152` via `axum`).
- [x] Menghubungkan *hook* Antigravity ke endpoint `/event/state` (`scripts/antigravity-hook.sh`) agar Darkdev otomatis masuk ke mode `WORKING` saat agen aktif dan kembali `IDLE` saat selesai.
- [x] Implementasi registrasi/bridge **MCP Server** (`mcp/darkdev-mcp-server.mjs`: `darkdev_set_state`, `darkdev_say`, `darkdev_notify`).
- [x] Implementasi *Global Hotkey* (`Cmd/Ctrl + Shift + D`) & *double-click* untuk memunculkan *Quick Prompt* melayang.
- [x] Implementasi *Speech Bubble* bergaya *dark cyber* untuk menampilkan balasan teks.
- [ ] **DoD Fase 3:** Sinyal dari Antigravity/curl lokal langsung mengubah state & menampilkan chat bubble; pengguna dapat mengirim prompt dari desktop *(verifikasi visual/runtime via `npm run tauri dev`)*.

---

## Fase 4: Fitur Suara & Modulasi Kucing
- [x] Menambahkan izin mikrofon (`NSMicrophoneUsageDescription` di `Info.plist` macOS).
- [x] Implementasi `src-tauri/src/audio/mic.rs` menggunakan `cpal` dengan mode *Push-to-Talk* dan deteksi keheningan (RMS VAD).
- [x] Integrasi STT cloud (OpenAI Whisper / Gemini Audio via `reqwest` ketika `OPENAI_API_KEY` atau `GEMINI_API_KEY` diset).
- [x] Implementasi `src-tauri/src/audio/voice_fx.rs` menggunakan `rodio`: TTS + *pitch shift* (+15%–25%) + *speed* (1.05x–1.1x) + overlay SFX (`assets/sfx/mew.wav`, `assets/sfx/purr.wav`).
- [x] Implementasi streaming amplitudo RMS (`darkdev://audio-amplitude`) untuk *lip-sync* real-time pada mode `TALKING`.
- [ ] **DoD Fase 4:** Pengguna dapat berbicara ke Darkdev, menerima balasan suara kucing yang ekspresif, dan mulut Darkdev bergerak sinkron dengan suara *(verifikasi audio/mic runtime via `npm run tauri dev`)*.

---

## Fase 5: Polish & Packaging Lintas OS
- [x] Optimasi khusus macOS: AppKit *window level* (`NSStatusWindowLevel` + `FullScreenAuxiliary` + `CanJoinAllSpaces` + `ActivationPolicy::Accessory` di `src-tauri/src/platform.rs`) untuk tampil di atas aplikasi *fullscreen* dan presisi Retina scaling.
- [x] Optimasi khusus Windows: penanganan multi-monitor DPI scaling (`devicePixelRatio` listener & `PhysicalPosition` clamping) dan penyembunyian dari Taskbar (`skipTaskbar: true`, *System Tray only*).
- [x] Audit performa akhir (`cargo clippy -- -D warnings` bersih, `12/12` unit test lulus, frontend bundle ~14 KB gzip).
- [x] Packaging installer produksi: ikon lintas OS (`.icns`, `.ico`, PNG) + konfigurasi bundle macOS & Windows di `tauri.conf.json`, serta verifikasi build `Darkdev Assistant.app`.
- [x] **DoD Fase 5:** Bundle produksi macOS (`Darkdev Assistant.app`) berhasil dibangun tanpa error/warning dan siap untuk packaging `.dmg` maupun build Windows `.exe` / `.msi`.

---

## Fase 6: Agent Activity Awareness & Status Reactions
- [x] Endpoint baru `/event/activity`, `/event/attention`, `/event/result` + pesan WebSocket `activity`/`attention`/`result` di `src-tauri/src/server.rs`.
- [x] Event IPC baru `darkdev://activity-changed`, `darkdev://attention`, `darkdev://agent-result` beserta indikator aktivitas dan bubble bertone (info/success/warning/error) di frontend.
- [x] SFX-only playback (`play_cat_sfx_async`) untuk reaksi sukses/gagal tanpa menunggu TTS.
- [x] Tool MCP baru: `darkdev_activity`, `darkdev_attention`, `darkdev_agent_result`.
- [x] Hook granular (`PreToolUse`/`PostToolUse`/`Stop`) via `scripts/antigravity-hook.mjs` dengan wrapper `antigravity-hook.sh`.
- [x] Silent Mode (System Tray + context menu) yang membungkam TTS/SFX otomatis, dipersist ke `settings.json`.
- [x] Notifikasi penyelesaian `assets/sfx/finish.wav` yang selalu diputar saat `status: "success"`, termasuk di Silent Mode.
- [ ] **DoD Fase 6:** Aktivitas agent tampil real-time, sesi sukses/gagal memicu bubble + SFX yang berbeda, dan alert perhatian muncul saat agent menunggu persetujuan *(verifikasi runtime via `npm run tauri dev` + `agy`)*.

---

## Fase 7: Fokus & Jadwal (Milestone 1 — Silent Hours)
- [x] `FocusConfig` + persistensi `focus.json` (`src-tauri/src/focus.rs`, `platform.rs`).
- [x] Evaluasi jadwal lokal: rentang lintas tengah malam, filter hari, DST-safe, evaluasi saat start/resume.
- [x] Integrasi DND terjadwal ke gating audio (`AppState::is_audio_suppressed`, `allow_finish_notification`) + kebijakan `finish.wav`.
- [x] Tray: toggle jadwal, Snooze 1 jam, Skip malam ini; tooltip status (macOS/Windows).
- [x] Settings UI **Focus & Schedule** + badge bulan di jendela + event `darkdev://focus-status`.
- [x] Unit test batas waktu (same-day, overnight, filter hari, override, skip).
- [x] **DoD Fase 7:** Audio otomatis mati sesuai jadwal, kembali normal di batas akhir, snooze/skip bekerja, dan unit test lulus *(terverifikasi: `/health` menunjukkan `scheduled_silent`/`audio_suppressed` aktif & nonaktif sesuai jadwal)*.
