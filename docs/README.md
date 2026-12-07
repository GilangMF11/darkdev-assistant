# Dokumentasi & Panduan Konteks — Darkdev Assistant

Folder `/docs` ini berisi aturan, spesifikasi teknis, dan batasan arsitektur yang diturunkan dari [darkdev_assistant_prd.md](../darkdev_assistant_prd.md). Seluruh pengembangan fitur dan eksekusi oleh agen AI **wajib** mengacu pada dokumen di sini agar implementasi tetap konsisten, ringan, dan sesuai spesifikasi.

---

## Peta Dokumen (Context Map)

Untuk mengoptimalkan konteks saat mengerjakan tugas tertentu, baca dokumen sesuai relevansinya:

| Dokumen | Fokus Utama | Kapan Harus Dibaca |
| :--- | :--- | :--- |
| [ARCHITECTURE.md](./ARCHITECTURE.md) | Tech stack Tauri v2, struktur folder, batas modul, kontrak IPC (Commands/Events), dan target performa. | Sebelum membuat file baru, menambah dependency, atau menghubungkan Rust ↔ Frontend. |
| [CODING_RULES.md](./CODING_RULES.md) | Standar coding Rust & TypeScript, aturan error handling, UI/CSS, serta aturan khusus macOS & Windows. | Selalu jadikan acuan saat menulis atau mereview kode. |
| [STATE_MACHINE_AND_ASSETS.md](./STATE_MACHINE_AND_ASSETS.md) | 5 state karakter (`IDLE`, `WORKING`, `TALKING`, `SLEEP`, `DRAGGING`), transisi, fisika jendela transparan, sprite & SFX. | Saat mengerjakan animasi Canvas, fisika desktop pet, *click-through*, atau manajemen aset. |
| [INTEGRATION_SPEC.md](./INTEGRATION_SPEC.md) | Kontrak Local HTTP/WS Server (`localhost:49152`), Antigravity Hooks, MCP Server, Chat Bubble, STT & Cute Cat TTS DSP. | Saat mengerjakan server lokal, integrasi Antigravity/MCP, chat UI, atau modul audio. |
| [ROADMAP.md](./ROADMAP.md) | Rencana kerja bertahap (Fase 1–6) lengkap dengan *Definition of Done* (DoD). | Saat memulai fase baru atau memverifikasi progres implementasi. |
| [SPOTIFY_FEATURE.md](./SPOTIFY_FEATURE.md) | Desain fitur Spotify: kelayakan API gratis, batasan Dev Mode 2026, OAuth PKCE, kontrak IPC, UI, dan milestone. | Saat mengerjakan integrasi Spotify atau fitur musik. |
| [FOCUS_SCHEDULE_PRD.md](./FOCUS_SCHEDULE_PRD.md) | PRD Fokus & Jadwal: Silent Hours otomatis, Pomodoro + pengingat istirahat, Calendar DND, prioritas DND, dan arsitektur. | Saat mengerjakan fitur fokus, jadwal, atau integrasi kalender. |
| [SYSTEM_UPDATE_PRD.md](./SYSTEM_UPDATE_PRD.md) | PRD System Update / Auto-Updater in-app: `tauri-plugin-updater`, verifikasi Ed25519, Safety Guard, IPC, dan CI/CD GitHub Releases. | Saat mengerjakan fitur auto-update, mekanisme rilis, atau pipeline CI/CD. |
| [SENIOR_SQUAD_PRD.md](./SENIOR_SQUAD_PRD.md) | PRD Darkdev Senior Squad: kolaborasi multi-role AI (`PM → UI/UX → Architect → Engineer → Reviewer → QA`) berbasis Shared Context Board `.darkdev/squad/`. | Saat mengerjakan fitur kolaborasi multi-role, pipeline SDLC, atau shared context antar agen di Darkdev Studio. |

---

## Ringkasan Prinsip Inti Proyek

1. **Ringan & Efisien:** Target RAM **< 80–120 MB** saat *idle* dan CPU **< 2%** saat tidak memproses audio.
2. **Lintas Platform (macOS & Windows):** Setiap fitur jendela, DPI scaling, audio, dan system tray wajib mempertimbangkan perilaku kedua OS sejak awal.
3. **Pemisahan Tanggung Jawab yang Tegas:**
   * **Rust (`src-tauri/`)** menangani state utama, server lokal, integrasi Antigravity/MCP, global shortcut, dan seluruh pemrosesan audio (STT/TTS/DSP).
   * **Frontend (`src/`)** menangani rendering Canvas/sprite, fisika visual/drag, *hit-testing* area transparan, serta UI *chat bubble* & pengaturan.
4. **Spec-Driven:** Jangan menambahkan fitur di luar cakupan [darkdev_assistant_prd.md](../darkdev_assistant_prd.md) tanpa pembaruan spesifikasi terlebih dahulu.
