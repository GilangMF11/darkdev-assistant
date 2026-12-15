# PRD: Darkdev Senior Squad — Kolaborasi Multi-Role AI (PM hingga QA) di Darkdev Studio

**Versi:** 1.0.0  
**Status:** Draft / Proposal  
**Tanggal:** 2026-12-07  
**Produk:** Darkdev Studio (Darkdev Assistant — Tauri v2)  
**Terkait:** [ARCHITECTURE.md](./ARCHITECTURE.md), [CODING_RULES.md](./CODING_RULES.md), [ROADMAP.md](./ROADMAP.md), [SYSTEM_UPDATE_PRD.md](./SYSTEM_UPDATE_PRD.md)

---

## 1. Ringkasan

**Darkdev Senior Squad** adalah fitur kolaborasi multi-peran (*multi-role engineering pipeline*) di dalam **Darkdev Studio** yang menghadirkan tim AI berstandar senior — mulai dari **Product Manager (PM)**, **UI/UX Designer**, **Software Architect**, **Senior Engineer**, **Security & Code Reviewer**, hingga **QA Engineer** — yang **saling berbagi informasi melalui Shared Context Board** di dalam workspace proyek.

Alih-alih meminta satu prompt AI langsung menulis kode tanpa spesifikasi yang matang, setiap peran menghasilkan dokumen/artefak terstruktur, saling memverifikasi (*handoff & feedback loop*), dan mematuhi **Quality Gate** sehingga aplikasi yang dihasilkan konsisten dengan spesifikasi, teruji, aman, dan berstandar profesional.

---

## 2. Latar Belakang & Masalah

Saat ini Darkdev Studio sudah memiliki **AI Workspace Chat**, **Agent Mode (Tools)**, **Git Workflow & AI Review Diff**, serta dukungan multi-provider (`Gemini`, `OpenAI`, `Anthropic`, `Ollama`, `Antigravity (agy)`, `GitHub Copilot`).

Namun, untuk membangun fitur atau aplikasi kompleks secara profesional, pendekatan *single-chat* masih memiliki kelemahan:

- **Loncat langsung ke kode:** Tanpa PRD dan desain teknis yang jelas, AI sering membuat asumsi sendiri, melewatkan *edge case*, atau mengalami *scope creep*.
- **Konteks terputus antar tahap:** Keputusan produk (kenapa fitur dibuat seperti itu) tidak tersambung ke tahap implementasi, code review, dan pengujian QA.
- **Tidak ada pemisahan sudut pandang (*separation of concerns*):** Satu sesi chat yang menulis kode cenderung bias saat diminta mereview atau menguji kodenya sendiri.
- **Tidak ada jejak keputusan (*audit trail*):** User sulit melacak spesifikasi mana yang sudah terpenuhi, bug apa yang ditemukan QA, dan keputusan arsitektur apa yang disepakati.

---

## 3. Tujuan & Non-Tujuan

### 3.1 Tujuan

1. **Alur SDLC End-to-End Terstruktur:** Menyediakan pipeline kolaboratif `PM → UI/UX → Architect → Engineer → Code Reviewer → QA` di dalam Darkdev Studio (dengan tahap opsional yang bisa dilewati untuk tugas kecil).
2. **Shared Information Hub (Single Source of Truth):** Semua peran membaca dan memperbarui ruang konteks bersama di `.darkdev/squad/<feature-slug>/` (Markdown & JSON) sehingga informasi selalu sinkron tanpa *copy-paste* manual.
3. **Closed-Loop Feedback Antar Peran:** Temuan dari Reviewer (`CHANGES_REQUESTED`) atau bug dari QA (`FAIL`) otomatis diteruskan kembali ke Engineer beserta konteks spesifikasi aslinya untuk diperbaiki dan diverifikasi ulang.
4. **Human-in-the-Loop Quality Gates:** Pengguna bertindak sebagai *Engineering Director* — bisa meninjau, mengedit langsung di Editor Darkdev Studio, menyetujui, atau meminta revisi sebelum pipeline lanjut ke tahap berikutnya.
5. **Multi-Provider & Per-Role Model:** Memanfaatkan seluruh provider yang sudah ada di Darkdev Studio, dengan opsi memilih provider/model berbeda per peran (misalnya model *reasoning* untuk PM/Architect/Reviewer, dan model cepat untuk implementasi/QA).
6. **Ringan & Transparan (Ponytail Mode):** Tanpa database eksternal atau framework orkestrasi berat; seluruh state disimpan sebagai file lokal yang bersih dan *Git-friendly*.

### 3.2 Non-Tujuan (MVP)

- Integrasi real-time dengan Jira, Linear, Confluence, atau Slack (dapat menjadi fase lanjutan via MCP).
- Eksekusi paralel puluhan agen sekaligus pada branch Git terpisah (MVP berjalan sekuensial/terkontrol pada workspace aktif agar aman dan hemat kuota).
- Penggantian penuh manusia pada keputusan bisnis atau *production deployment* otomatis.
- Pengujian E2E visual berbasis browser headless kompleks di luar test runner proyek yang sudah ada (MVP menggunakan unit/integration test + checklist verifikasi QA).

---

## 4. Peran Senior & Tanggung Jawab (Squad Roster)

Mengadopsi pola metodologi [`obra/superpowers`](https://github.com/obra/superpowers) yang dipadukan dengan **`unslop`** dan **`ponytail`**:

| Urutan | Peran | Fokus & Standar Senior | Skills Bawaan (`superpowers` + Lokal) | Artefak Output | Quality Gate |
| :---: | :--- | :--- | :--- | :--- | :--- |
| 1 | **Senior Product Manager (PM)** | Mengklarifikasi masalah secara Socratic, user persona, *user stories*, **Acceptance Criteria** terukur, prioritas (MoSCoW), dan *non-goals*. | **`brainstorming`** + aturan produk proyek (`.agents/rules/`) | `01_prd.md` | User menyetujui scope & AC sebelum desain/kode dimulai. |
| 2 | **Senior UI/UX Designer** *(opsional)* | Merancang alur pengguna (*user flow*), struktur layar/komponen, state (`empty`, `loading`, `error`, `success`), responsivitas, dan aksesibilitas. | **`unslop`** (anti-AI-slop UI: spacing, tipografi, warna, ikon, copy, layout, motion) | `02_design_spec.md` | Desain selaras dengan PRD, bebas pola generik, & sesuai design system. |
| 3 | **Senior Software Architect** | Mengaudit codebase aktual, merancang arsitektur, kontrak API/IPC, skema data, ADR, dan memecah pekerjaan menjadi task atomik (2–5 menit) lengkap dengan path file & verifikasi. | **`writing-plans`** + **`ponytail`** (`.agents/rules/ponytail.md`) + `ARCHITECTURE.md` | `03_architecture.md`<br>`04_tasks.json` | Rencana teknis ringkas, bebas *over-engineering*, & siap dieksekusi. |
| 4 | **Senior Engineer (Dev)** | Mengeksekusi task dari `04_tasks.json` dengan konteks bersih per task, menerapkan TDD (RED-GREEN-REFACTOR), debugging berbasis *root cause*, dan menyusun catatan handoff. | **`test-driven-development`**, **`systematic-debugging`**, **`ponytail`**, + **`unslop`** (UI) | Kode di workspace +<br>`05_dev_handoff.md` | Build hijau & seluruh unit test lulus (*fresh output*). |
| 5 | **Senior Security & Code Reviewer** | Menjalankan **Two-Stage Review** pada `git diff`: **(A) Spec Compliance** terhadap `01_prd.md`/`03_architecture.md`, lalu **(B) Code Quality & Security** (validasi input, path traversal, secrets, *over-engineering*, *evidence-first vulnerability audit*). | **`security-audit`** ([`cloudflare/security-audit-skill`](https://github.com/cloudflare/security-audit-skill)), **`requesting-code-review`**, **`ponytail-review`**, **`ponytail-audit`**, + `CODING_RULES.md` | `06_code_review.md` | Verdict **`APPROVED`** pada kedua tahap (jika `CHANGES_REQUESTED`, kembali ke Engineer). |
| 6 | **Senior QA Engineer** | Memverifikasi seluruh Acceptance Criteria PM dengan prinsip **Evidence Before Claims** (wajib menjalankan build/test aktual), menguji *negative path*, dan mencatat bug/tech debt. | **`verification-before-completion`**, **`ponytail-debt`**, + checklist QA proyek | `07_qa_report.md`<br>`issues.json` | Verdict **`PASS`** dengan bukti log test (jika `FAIL`, bug masuk `issues.json` & kembali ke Engineer). |

---

## 5. Mekanisme Berbagi Informasi (Shared Context Protocol)

Agar seluruh peran benar-benar saling berbagi informasi tanpa kehilangan konteks atau memboroskan token:

### 5.1 Struktur Direktori Shared Workspace

Setiap inisiatif fitur/aplikasi disimpan rapi di workspace aktif:

```text
<workspace-root>/
└── .darkdev/
    └── squad/
        └── <feature-slug>/
            ├── board.json           # State pipeline, verdict tiap stage, konfigurasi model per role
            ├── decisions.md         # Log keputusan lintas peran (ADR & klarifikasi Q&A)
            ├── issues.json          # Daftar temuan review / bug QA (id, severity, status, owner)
            ├── 01_prd.md            # Output Senior PM
            ├── 02_design_spec.md    # Output Senior UI/UX (opsional)
            ├── 03_architecture.md   # Output Senior Architect
            ├── 04_tasks.json        # Daftar task implementasi terstruktur
            ├── 05_dev_handoff.md    # Ringkasan perubahan file, cara uji, catatan trade-off
            ├── 06_code_review.md    # Laporan review & security audit
            └── 07_qa_report.md      # Test matrix, hasil eksekusi test, & Release Gate
```

### 5.2 Konteks yang Dibaca Setiap Peran (Context Injection)

Alih-alih mengirim seluruh riwayat obrolan mentah, backend Rust menyusun *context pack* yang tepat sasaran untuk setiap peran:

- **PM:** Brief pengguna + ringkasan struktur workspace (`README.md`, daftar folder utama).
- **UI/UX:** `01_prd.md` + `decisions.md` + daftar file UI/CSS yang ada di proyek.
- **Architect:** `01_prd.md` + `02_design_spec.md` (jika ada) + `decisions.md` + indeks simbol & struktur codebase.
- **Engineer:** `01_prd.md` + `03_architecture.md` + `04_tasks.json` + `decisions.md` + `issues.json` (jika sedang dalam siklus perbaikan).
- **Code Reviewer:** `01_prd.md` + `03_architecture.md` + `05_dev_handoff.md` + `git diff` aktual.
- **QA Engineer:** `01_prd.md` (fokus Acceptance Criteria) + `05_dev_handoff.md` + `06_code_review.md` + output build/test.

### 5.3 Komunikasi Lintas Peran (`@mention` & Klarifikasi)

- Pengguna maupun peran yang sedang berjalan dapat melakukan *cross-role query* menggunakan mention: `@pm`, `@design`, `@architect`, `@dev`, `@reviewer`, `@qa`.
- Contoh: saat tahap **Engineer**, jika ada syarat yang ambigu di PRD, user/agent dapat menanyakan `@pm: apakah tombol export perlu mendukung CSV selain JSON?`. Jawaban PM otomatis ditambahkan ke `decisions.md` sehingga **Architect, Reviewer, dan QA** langsung mengetahui keputusan terbaru tersebut.

### 5.4 Diagram Alur Kolaborasi & Feedback Loop

```mermaid
flowchart TD
    U["User Brief / Ide Fitur"] --> PM["1. Senior PM<br/>(01_prd.md)"]
    PM --> G1{"Gate 1:<br/>User Approve PRD?"}
    G1 -- "Revisi" --> PM
    G1 -- "Approve" --> UX["2. Senior UI/UX (Opsional)<br/>(02_design_spec.md)"]
    UX --> ARC["3. Senior Architect<br/>(03_architecture.md + 04_tasks.json)"]
    ARC --> G2{"Gate 2:<br/>User Approve TDD?"}
    G2 -- "Revisi" --> ARC
    G2 -- "Approve" --> DEV["4. Senior Engineer (Agent)<br/>(Kode + Unit Test + 05_dev_handoff.md)"]
    DEV --> REV["5. Senior Reviewer & Security<br/>(Audit git diff → 06_code_review.md)"]
    REV --> G3{"Verdict Review"}
    G3 -- "CHANGES_REQUESTED<br/>(catat ke issues.json)" --> DEV
    G3 -- "APPROVED" --> QA["6. Senior QA Engineer<br/>(Verifikasi AC + Test Suite → 07_qa_report.md)"]
    QA --> G4{"Release Gate QA"}
    G4 -- "FAIL / Bug Ditemukan<br/>(catat ke issues.json)" --> DEV
    G4 -- "PASS" --> DONE["Siap Commit / PR<br/>(Integrasi Git Panel Studio)"]
```

### 5.5 Integrasi Agent Skills (`SKILL.md`) per Peran

Setiap peran senior secara otomatis memanfaatkan ekosistem **Agent Skills (`SKILL.md`)** dan **Rules** yang sudah ada di workspace maupun mesin pengguna:

1. **Penemuan Otomatis (*Skill Discovery*):** Backend Rust memindai secara *read-only* dengan urutan prioritas:
   - Workspace lokal: `<workspace>/.agents/skills/*/SKILL.md` dan `<workspace>/.agents/rules/*.md`
   - Global pengguna: `~/.gemini/config/skills/*/SKILL.md` dan `~/.gemini/config/plugins/*/skills/*/SKILL.md`
2. **Pemetaan Otomatis & Override per Peran (`role_skills` di `board.json`):**
   - Setiap peran memiliki daftar skill bawaan yang relevan dari [`obra/superpowers`](https://github.com/obra/superpowers) (`brainstorming`, `writing-plans`, `test-driven-development`, `systematic-debugging`, `requesting-code-review`, `verification-before-completion`), [`cloudflare/security-audit-skill`](https://github.com/cloudflare/security-audit-skill) (`security-audit` — defensive, evidence-first security review), dipadukan dengan skill lokal (`unslop`, `ponytail`, `ponytail-review`, `ponytail-audit`, `ponytail-debt`).
   - Pengguna dapat memasang paket skill opsional lewat `npx skills add obra/superpowers` dan `npx skills add cloudflare/security-audit-skill`, atau menambah/melepas centang skill kustom apa pun per peran di UI Darkdev Studio.
3. **Disiplin Eksekusi ala `superpowers`:**
   - **Two-Stage Review:** Senior Reviewer wajib memverifikasi *Spec Compliance* (apakah seluruh Acceptance Criteria PRD & rencana Architect terpenuhi) **terlebih dahulu**, baru melanjutkan ke *Code Quality & Security* (*Critical / Important / Minor*).
   - **Evidence Before Claims:** Engineer dan QA tidak boleh menandai tahap selesai/`PASS` tanpa melampirkan bukti eksekusi build & test aktual di `05_dev_handoff.md` / `07_qa_report.md`.
   - **Anti Context Rot:** Setiap peran dijalankan dengan *context pack* bersih yang hanya berisi artefak terstruktur relevan, bukan riwayat chat mentah yang panjang.
4. **Injeksi Hemat Token & Fallback Aman:**
   - Saat daftar skill ditampilkan, hanya YAML frontmatter (`name`, `description`) yang dibaca.
   - Isi penuh `SKILL.md` hanya disuntikkan ke *context pack* milik peran yang sedang berjalan (dibatasi anggaran karakter aman).
   - Jika sebuah skill belum terpasang di perangkat pengguna, peran tetap berjalan dengan standar senior bawaan tanpa error.

---

## 6. Spesifikasi UI/UX di Darkdev Studio

Penambahan tab baru **`Senior Squad`** di top tab bar Darkdev Studio (`src/studio.html` & `src/studio/squad.ts`):

1. **Header Sesi & Preset Alur:**
   - Selector sesi fitur (buat sesi baru / lanjutkan sesi yang ada di `.darkdev/squad/`).
   - Pilihan preset alur:
     - **Full Professional Squad** (`PM → UI/UX → Architect → Dev → Review → QA`)
     - **Backend / API Squad** (`PM → Architect → Dev → Review → QA`)
     - **Quick Bugfix Squad** (`Architect → Dev → Review → QA`)
2. **Pipeline Stepper Bar:**
   - Menampilkan 6 kartu peran berurutan dengan indikator status warna: `Pending`, `Running` (live streaming), `Waiting Approval`, `Changes Requested`, `Approved / Pass`.
   - Klik peran mana saja untuk melihat artefaknya (`01_prd.md` s/d `07_qa_report.md`).
3. **Panel Utama (2 Kolom):**
   - **Kiri — Artifact Viewer & Shared Board:** Render Markdown rapi (memakai `renderMarkdownToHtml`), daftar task dari `04_tasks.json` (checkbox progres), tab `Decisions` (`decisions.md`), dan tab `Issues` (`issues.json`). Dilengkapi tombol **"Buka di Editor"** agar user bisa mengedit PRD/TDD langsung lalu klik **"Approve & Lanjut"**.
   - **Kanan — Squad Activity & Cross-Role Chat:** Menampilkan streaming output peran yang sedang aktif, log handoff antar peran, serta kotak input `@pm` / `@architect` / `@dev` / `@reviewer` / `@qa` untuk diskusi/revisi terarah.
4. **Konfigurasi Model & Skills per Role (Collapsible):**
   - Default memakai provider/model aktif Darkdev Studio serta *default skills* yang terdeteksi otomatis.
   - Opsional override provider/model per peran (misal: PM & Architect → `Antigravity (Claude Opus 5.5)`, Dev → `Antigravity (Gemini 4 Neon)`, QA → `Copilot / Gemini`).
   - Checklist **Skills Aktif per Peran** (menampilkan skill dari `.agents/skills/` & `~/.gemini/config/skills/` seperti `unslop`, `ponytail-review`, `ponytail-audit`, `ponytail-debt`, dll.) agar user tahu persis standar apa yang dipakai setiap peran.
5. **Reaksi Desktop Pet (Opsional, Menghormati Silent Mode):**
   - Saat sebuah Quality Gate menunggu persetujuan user atau saat QA menyatakan `PASS`, desktop pet Darkdev menampilkan bubble singkat (mis. *"Meow! Senior QA menyatakan fitur lolos semua Acceptance Criteria!"*).

---

## 7. Arsitektur Teknis & Kontrak IPC

### 7.1 Modul Backend Baru (`src-tauri/src/squad.rs`)

- **Data Structures:**
  - `SquadRole`: `Pm`, `UiUx`, `Architect`, `Engineer`, `Reviewer`, `Qa`
  - `StageStatus`: `Pending`, `Running`, `WaitingApproval`, `ChangesRequested`, `Approved`, `Skipped`
  - `RoleAiProfile`: `{ provider?: string, model?: string }` (kosong/absent berarti mewarisi pengaturan global saat runtime)
  - `SquadBoard`: metadata sesi (`slug`, `title`, `preset`, `active_stage`, `stages`, `role_ai` [migrasi otomatis dari `role_models` lama], `role_skills`, `handoff_mode`, `max_revision_loops`, `created_at`, `updated_at`)
  - `SquadSkillInfo`: `{ name, description, source: "workspace" | "global", path }`
  - `SquadIssue`: `{ id, reporter_role, severity, title, detail, status: "open" | "fixed" | "verified" }`
- **Eksekusi Peran:**
  - Peran non-mutating (`PM`, `UI/UX`, `Architect`, `Reviewer`) memanggil `ai::ask_llm_stream(...)` (cepat, aman, hanya menulis artefak ke `.darkdev/squad/<slug>/`).
  - Peran mutating/verifikasi (`Engineer`, `QA`) memanggil `agent::run_agent_turn_with_provider(...)` dengan approval guard yang sudah ada di Darkdev Studio (mendukung *Stop Agent*, *Allow All Session*, dan reload tab otomatis).
- **Batas Loop Otomatis:** Siklus perbaikan otomatis (`Review/QA → Engineer`) dibatasi maksimal **3 iterasi** sebelum meminta keputusan user agar tidak terjadi *infinite loop* atau boros kuota API.

### 7.2 Tauri Commands & Events

| Command | Parameter | Return | Deskripsi |
| :--- | :--- | :--- | :--- |
| `squad_list_sessions` | — | `Vec<SquadBoard>` | Membaca seluruh sesi di `.darkdev/squad/`. |
| `squad_list_skills` | — | `Vec<SquadSkillInfo>` | Memindai `SKILL.md` & rules dari `.agents/` dan `~/.gemini/config/` (YAML frontmatter). |
| `squad_create_session` | `title, brief, preset, role_ai?, role_skills?, handoff_mode?, max_revision_loops?` | `SquadBoard` | Membuat folder sesi baru & menginisialisasi `board.json` (tetap menerima `role_models` legacy). |
| `squad_update_session_settings` | `slug, handoff_mode?, max_revision_loops?, reset_loop_count?, role_ai?` | `SquadBoard` | Memperbarui mode handoff, batas loop revisi, atau konfigurasi AI per peran (`roleAi`) dengan validasi ketat & penguncian saat stage berjalan. |
| `squad_get_session` | `slug` | `SquadSessionDetail` | Memuat `board.json`, isi seluruh artefak, `decisions.md`, dan `issues.json`. |
| `squad_run_stage` | `slug, role, instruction?` | `SquadStageResult` | Menjalankan peran tertentu dengan context pack otomatis & streaming live. |
| `squad_approve_stage` | `slug, role` | `SquadBoard` | Menyetujui Quality Gate & membuka tahap berikutnya. |
| `squad_ask_role` | `slug, role, question` | `String` | Bertanya / meminta revisi ke satu peran dan mencatat hasil ke `decisions.md`. |
| `squad_cancel` | — | `()` | Menghentikan peran/agent yang sedang berjalan. |

- **Events:**
  - `darkdev://squad-update` — dipancarkan setiap perubahan status stage/board/issues.
  - `darkdev://squad-stream` — streaming chunk teks real-time untuk peran yang sedang aktif.

---

## 8. Keamanan & Kontrol Kualitas

1. **Path Sandboxing:** Seluruh pembacaan/penulisan artefak `.darkdev/squad/` wajib melewati validasi `resolve_workspace_path` agar tidak bisa keluar dari workspace aktif.
2. **Approval Guard Tetap Berlaku:** Tahap `Engineer` dan `QA` yang mengedit file atau menjalankan perintah shell tetap melewati mekanisme persetujuan tool di Darkdev Studio.
3. **Verdict Parsing yang Aman:** Jika output Reviewer/QA tidak menyertakan blok verdict terstruktur (`APPROVED`/`CHANGES_REQUESTED` atau `PASS`/`FAIL`), sistem menandainya sebagai `WaitingApproval` agar user tetap memegang kendali.
4. **Opsional `.gitignore`:** Menyediakan toggle apakah `.darkdev/squad/` ingin di-commit sebagai dokumentasi proyek atau ditambahkan ke `.gitignore`.

---

## 9. Milestone Implementasi & Definition of Done (DoD)

### Fase 1: Fondasi Shared Context, Skill Loader & Backend (`src-tauri/src/squad.rs`)
- [x] Definisikan struktur `SquadBoard`, `SquadRole`, `SquadSkillInfo`, `SquadIssue`, dan persistensi file `.darkdev/squad/<slug>/`.
- [x] Implementasikan *Skill Discovery & Loader* (`SKILL.md` & `.agents/rules/*.md`) lengkap dengan pemetaan skill default per peran (`unslop`, `ponytail`, `ponytail-review`, `ponytail-audit`, `ponytail-debt`, dll.).
- [x] Buat *system prompt* standar senior untuk 6 peran (`PM`, `UI/UX`, `Architect`, `Engineer`, `Reviewer`, `QA`) beserta *context pack builder* lintas peran.
- [x] Daftarkan 8 Tauri commands (`squad_*`) dan 2 event (`darkdev://squad-update`, `darkdev://squad-stream`) di `lib.rs`.
- [x] Tulis unit test untuk state transition, verdict parser, skill frontmatter parser, context builder, dan path sandboxing.

### Fase 2: UI Tab `Senior Squad` di Darkdev Studio
- [x] Tambah tab `Senior Squad` di `src/studio.html` dan modul `src/studio/squad.ts`.
- [x] Implementasikan Pipeline Stepper, Artifact Markdown Viewer, tombol *Buka di Editor*, *Approve & Lanjut*, serta panel *Decisions* & *Issues*.
- [x] Implementasikan input lintas peran (`@pm`, `@architect`, `@dev`, `@reviewer`, `@qa`) dan live streaming output.
- [x] Tambah panel *Skills & Model* (menampilkan skill terdeteksi dari `.agents/` & global beserta skill aktif per peran).

### Fase 3: Closed-Loop Review/QA & Verifikasi End-to-End
- [ ] Hubungkan `Code Reviewer` dengan `git diff` otomatis dan feedback loop `CHANGES_REQUESTED → Engineer` (maks. 3 iterasi).
- [ ] Hubungkan `QA Engineer` dengan verifikasi Acceptance Criteria + eksekusi test suite + pelacakan bug di `issues.json`.
- [ ] Uji end-to-end membuat 1 fitur nyata dari brief → PRD → TDD → Kode → Review → QA `PASS`, serta verifikasi `npm run build` & `cargo test` lulus tanpa warning.

---

## 10. Risiko & Mitigasi

| Risiko | Dampak | Mitigasi |
| :--- | :--- | :--- |
| Konsumsi token tinggi jika semua artefak dikirim penuh | Lambat & boros kuota API | Kirim hanya artefak relevan per peran + batasi ukuran diff/konteks dengan ringkasan terstruktur. |
| Loop revisi tak berujung antara Reviewer/QA dan Engineer | Pipeline macet | Batasi auto-loop maksimal 3 iterasi, lalu eskalasi ke user (*Human-in-the-Loop*). |
| User ingin perubahan kecil tapi terhambat 6 tahap | UX terasa lambat/birokratis | Sediakan preset **Quick Bugfix Squad** dan tombol *Skip Stage* pada tahap opsional (seperti UI/UX). |
| Perbedaan kemampuan antar provider LLM | Format output `04_tasks.json` / verdict tidak konsisten | Gunakan parser toleran (JSON + fallback Markdown) dan izinkan override model terbaik khusus untuk Architect/Reviewer. |
