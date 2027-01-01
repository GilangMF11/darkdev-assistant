# DarkDev Studio — IDE Features Roadmap (Referensi Sokudo IDE)

Dokumen catatan rencana pengembangan fitur-fitur IDE untuk **DarkDev Studio**, dipetakan dari kemampuan saat ini serta prioritas implementasi mengikuti prinsip **Ponytail** (minimal, stdlib/native CLI first, tanpa dependensi berat) dan gaya UI **Unslop** (graphite, bahasa Inggris standar).

---

## Ringkasan Status & Prioritas

| # | Fitur | Status Saat Ini | Jarak Implementasi | Prioritas |
|---|-------|-----------------|--------------------|-----------|
| 1 | **Unlimited Workspaces** | **Selesai** (Multi-Window + Project Switcher + Pinned Workspaces) | Selesai | Quick Polish |
| 2 | **Design Canvas** | **Selesai** (Standalone tab + Squad Canvas + FigCraft CLI) | Selesai | Quick Polish |
| 3 | **Bring Your Own Agent** | **Selesai** (7 provider + Custom OpenAI-Compatible Base URL + `SKILL.md`) | Selesai | Quick Polish |
| 4 | **Kanban Board** | **Selesai** (`.darkdev/kanban.json` + Drag & Drop + Squad Import + Ask AI) | Selesai | **P1** |
| 5 | **Docker Engine** | **Selesai** (native `docker` CLI + Compose + Logs/Shell Terminal + Footer) | Selesai | **P1** |
| 6 | **Wiki Engine** | **Selesai** (`docs/` + `.darkdev/wiki/` + `[[wikilink]]` + AI Docs) | Selesai | **P2** |
| 7 | **Remote SSH Manager** | **Selesai** (`~/.ssh/config` + `.darkdev/ssh.json` + 1-klik Terminal) | Selesai | **P2** |
| 8 | **Multi Orchestrator** | **Selesai** (Parallel AI Workers + Isolated `git worktree` + Open Window) | Selesai | **P3** |
| 9 | **In-app Browser** | **Selesai** (URL bar + Back/Forward + localhost presets + Ask AI + External) | Selesai | **P3** |
| 10 | **Database Manager** | **Selesai** (SQLite, PostgreSQL, MySQL, Redis + AI Explain/Generate SQL) | Selesai | **P4** |
| 11 | **Unmetered AI Usage** | Di luar scope lokal (diganti Ollama + BYOK/CLI) | N/A (Model cloud berbayar) | — |

---

## 1. Sudah Ada Fondasinya (Quick Polish)

- [x] **Unlimited Workspaces**
  - *Sudah ada:* Multi-Window Studio (`StudioWindowsState`), Project Switcher, recent workspaces.
  - *Selesai:* Pin/favorite workspace di Project Switcher (tersimpan & otomatis diurutkan di atas).
- [x] **Design Canvas (Standalone)**
  - *Sudah ada:* Tab Canvas di Senior Squad (sandboxed iframe + strict CSP, viewport Desktop/Tablet/Mobile, Anti-AI-Slop gate, integrasi FigCraft CLI).
  - *Selesai:* Tab standalone **Design Canvas** untuk pratinjau file `.html`/`.svg` apa pun di workspace lengkap dengan viewport presets & Anti-AI-Slop gate.
- [x] **Bring Your Own Agent**
  - *Sudah ada:* Gemini, Antigravity CLI, GitHub Copilot CLI, Command Code CLI, OpenAI, Anthropic, Ollama, serta custom `SKILL.md`.
  - *Selesai:* Konfigurasi **OpenAI-Compatible Base URL** (`OPENAI_BASE_URL`) untuk OpenRouter, DeepSeek, Groq, LM Studio, vLLM, dll.

---

## 2. Quick Wins (Paling Dekat & Paling Cepat Dibangun)

### P1 — Kanban Board (Terhubung ke Senior Squad) ✅
- [x] Simpan board lokal di `.darkdev/kanban.json` (format JSON sederhana, bisa di-commit ke repo).
- [x] Kolom default: `Backlog`, `In Progress`, `Review`, `Done` dengan **HTML5 Drag & Drop native** (tanpa library eksternal).
- [x] Fitur kartu: judul, deskripsi, tag/prioritas, link file workspace, dan tombol **Send to AI Chat / Run in Senior Squad**.
- [x] Sinkronisasi opsional dengan `issues.json` dari sesi Senior Squad yang aktif (`Import Squad Issues`).

### P1 — Docker Engine (Native CLI) ✅
- [x] Deteksi otomatis `docker` CLI + `docker-compose.yml` / `compose.yaml` / `Dockerfile` di workspace.
- [x] Backend Rust via `Command::new("docker")` (pola sama seperti Android Emulator Picker, tanpa crate tambahan):
  - List containers (`docker ps -a --format '{{json .}}'`) & status running/exited.
  - Aksi cepat: **Start**, **Stop**, **Restart**, **Remove**, **Compose Up / Restart / Down**.
  - Tombol **Logs** & **Shell (`docker exec -it`)** langsung membuka tab baru di Embedded Terminal.
- [x] Indikator ringkas di footer status bar saat workspace memiliki konfigurasi Docker atau container aktif.

### P2 — Wiki Engine ✅
- [x] Panel Wiki lokal yang membaca folder `docs/` atau `.darkdev/wiki/` (plus `README.md`/`CHANGELOG.md`).
- [x] Navigasi tree dokumen, live preview menggunakan `src/markdownPreview.ts` (GFM table, XSS-safe), editor inline, dan pencarian cepat.
- [x] Dukungan `[[wikilink]]` antar dokumen dan tombol AI **Generate with AI** untuk menyusun/memperbarui dokumentasi dari codebase.

### P2 — Remote SSH Manager ✅
- [x] Membaca host otomatis dari `~/.ssh/config` + menyimpan profil host kustom di `.darkdev/ssh.json` (tanpa menyimpan password plaintext).
- [x] Tombol 1-klik **Connect** yang langsung menjalankan sesi `ssh user@host -p port` di tab **Embedded PTY Terminal**.
- [ ] *(Tahap lanjut)* Port forwarding helper (`-L` / `-R`) dan remote file browser ringan via `sftp`/`scp`.

---

## 3. Effort Menengah – Besar

### P3 — Multi Orchestrator (Parallel Agents) ✅
- [x] Menjalankan beberapa task/agent secara paralel pada sesi berbeda dengan dashboard live status & output per worker.
- [x] Isolasi otomatis berbasis `git worktree` (`orchestrator.rs`) lengkap dengan tombol **Open Window** (buka jendela Studio terpisah di worktree tersebut) & **Remove**.

### P3 — In-app Browser ✅
- [x] Panel In-app Browser dengan URL bar, Back/Forward/Reload, preset `localhost` dev server (`:3000`, `:5173`, `:8080`, `:1420`), tombol **Ask AI**, dan fallback **External** (browser OS native untuk situs yang memblokir iframe).
- [x] **Sidebar Navigation Customization** di Appearance / Settings untuk menyembunyikan/menampilkan ikon menu di sidebar kiri.

### P4 — Database Manager ✅
- [x] Tahap 1 (ringan): **SQLite** & **PostgreSQL** via CLI native (`sqlite3` / `psql`) — auto-discovery file `.db`/`.sqlite`, connection profile (`.darkdev/databases.json`), daftar tabel/skema, SQL query editor (`Cmd/Ctrl+Enter`), dan tabel hasil query.
- [x] Tahap 2: Dukungan **MySQL** (`mysql`) & **Redis** (`redis-cli`), serta aksi AI **Explain Query** dan **Generate SQL** langsung dari skema aktif.

---

## 4. Catatan: Unmetered AI Usage
- Fitur *Unmetered Jev AI Usage* pada Sokudo IDE adalah model layanan cloud/langganan proxy AI tersendiri.
- Di DarkDev Studio, kebutuhan penggunaan tanpa batas lokal sudah terakomodasi melalui **Ollama (lokal/gratis)** serta **BYOK & CLI Login** (GitHub Copilot, Antigravity, Command Code, OpenAI, Anthropic, Gemini).

---

## Urutan Eksekusi yang Direkomendasikan
1. **Kanban Board** (terhubung ke Senior Squad)
2. **Docker Engine** (panel + integrasi terminal + indikator footer)
3. **Wiki Engine** (berbasis `docs/` + `markdownPreview.ts`)
4. **Remote SSH Manager** (`~/.ssh/config` + 1-klik Embedded Terminal)
5. **Custom OpenAI/CLI Agent** & **Design Canvas Standalone**
6. **Multi Orchestrator (Parallel + Worktree)** → **In-app Browser** → **Database Manager**
