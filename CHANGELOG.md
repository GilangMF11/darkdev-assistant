# Changelog

Semua perubahan penting pada proyek **Darkdev Assistant** didokumentasikan di berkas ini.

Format mengikuti prinsip [Keep a Changelog](https://keepachangelog.com/id-ID/1.1.0/).

---

## [0.1.10] - 2027-01-01

### Ditambahkan
- **Database Manager Lanjutan (Semua Database, Edit/Hapus, Test Connection, & Input Terstruktur)** (`src-tauri/src/database.rs`, `src-tauri/src/lib.rs`, `src/studio/database.ts`, `src/studio.html`, `src/types.ts`):
  - Form koneksi terstruktur per engine: **SQLite** cukup path file; **PostgreSQL/MySQL/Redis** memakai field **Host, Port, Database/Kindeks, Username, Password** dengan default port otomatis (koneksi URL lama tetap kompatibel).
  - Tombol **Edit**, **Delete** (dengan konfirmasi; entri SQLite auto-discovered diabaikan lewat `.darkdev/databases.ignored.json` tanpa menghapus file), dan **Test Connection** (`db_test_connection`) yang mengeksekusi koneksi nyata.
  - Tree **semua database proyek** di sidebar (koneksi tersimpan + SQLite auto-discovery) yang bisa di-expand ke tabel/keys dengan filter database/tabel; klik tabel langsung preview.
  - Pemilih **Database di server** (`db_list_databases`) untuk PostgreSQL/MySQL/Redis agar bisa berpindah database tanpa membuat koneksi baru.
  - **Explain Query** & **Generate SQL** kini berjalan inline di panel Database (tidak mengalihkan ke tab AI Workspace Chat); hasil Generate SQL otomatis dimasukkan ke editor query.
- **In-app Browser Lebih Andal** (`src-tauri/src/browser_panel.rs`, `src-tauri/src/lib.rs`, `src/studio/browserPanel.ts`, `src/studio.html`):
  - Probe URL (`browser_probe_url`) mendeteksi server tidak reachable, `X-Frame-Options`, dan `CSP frame-ancestors`.
  - Local reverse proxy (`browser_start_proxy`) untuk dev server `localhost`/`127.0.0.1` yang memblokir iframe (strip header pemblokir + rewrite redirect).
  - Fallback **App Window** (`browser_open_window`) membuka URL di jendela webview Tauri native (tidak terkena aturan iframe).
- **Shortcut Global Editor** (`src-tauri/src/lib.rs`, `src-tauri/src/state.rs`, `src/studio.ts`, `src/studio/terminal.ts`, `src/studio.html`, `src/types.ts`):
  - Global OS shortcut **`Cmd/Ctrl + Shift + E`** (plus alias `Cmd/Ctrl + 1`) untuk membuka/fokus window Darkdev Studio dan langsung menuju tab **Editor**.
- **Drag & Drop File Explorer ke Design Canvas** (`src/studio/canvas.ts`, `src/studio/workspace.ts`, `src/studio/state.ts`, `src/studio.html`):
  - File `.html`/`.htm`/`.svg` di sidebar Explorer bisa di-drag ke tab/panel Design Canvas untuk langsung dipratinjau; item non-preview ditolak dengan toast.
- **Dropdown Status Cepat di Card Kanban** (`src/studio/kanban.ts`):
  - Setiap card punya dropdown **Status** (Backlog/In Progress/Review/Done) selain drag & drop antar kolom.
- **CLI Resolver Lintas Platform** (`src-tauri/src/database.rs`, `src-tauri/src/docker.rs`):
  - Deteksi binary `psql`, `mysql`, `redis-cli`, `sqlite3`, dan `docker` dari lokasi GUI yang PATH-nya tidak lengkap (Homebrew, keg-only `libpq`/`postgresql@*`, Postgres.app, Docker Desktop, lokasi Windows) plus override env `DARKDEV_PSQL_BIN`, `DARKDEV_MYSQL_BIN`, `DARKDEV_REDIS_CLI_BIN`, `DARKDEV_SQLITE3_BIN`, `DARKDEV_DOCKER_BIN`.

### Diperbaiki
- **Drag & Drop Kanban Tidak Memindahkan Progres** (`src/studio/kanban.ts`, `src/studio.html`):
  - Card kini punya `-webkit-user-drag: element` + `user-select: none` dan payload MIME khusus (`application/x-darkdev-kanban-card`) dengan fallback ID yang valid, sehingga drop antar kolom/card berjalan di WKWebView.
- **SSH Connect Gagal `invalid args 'input'`** (`src/studio/terminal.ts`):
  - `openTerminalAndRunCommand()` mengirim argumen `input` (bukan `data`) ke `terminal_write`; memperbaiki tombol Connect SSH, Docker Logs/Shell, dan perintah dari AI Chat.
- **Status Login GitHub Copilot CLI Selalu "Not logged in"** (`src-tauri/src/ai.rs`):
  - Parser `~/.copilot/config.json` kini mendukung JSONC (komentar `//` / `/* */`) dan key camelCase (`loggedInUsers`, `lastLoggedInUser`) maupun snake_case.
- **Audit Provider AI & Reaksi Avatar** (`src-tauri/src/lib.rs`, `src/studio/chat.ts`, `src/studio/database.ts`, `src/studio/orchestrator.ts`):
  - Chat avatar kini memakai provider yang aktif (bukan hardcoded Gemini), approval Agent dipatok ke window `main`, dan request AI Studio/Orchestrator memancarkan state `Working` + activity ke avatar untuk semua provider (bukan hanya Antigravity).
  - Request AI pada Orchestrator worker memakai argumen `studio_ai_chat` yang benar (`includeWorkspaceContext`, `provider`).
- **Multi Orchestrator Worktree** (`src-tauri/src/orchestrator.rs`):
  - Validasi workspace Git, re-attach branch `darkdev/<slug>` lama saat recreate, pengembalian HEAD asli, serta validasi path saat Remove (menolak worktree utama).
- **Docker Engine Aman Saat Docker Belum Terpasang** (`src-tauri/src/docker.rs`, `src/studio/docker.ts`):
  - Status offline yang jelas (banner + list + badge footer), bar Compose disembunyikan saat Docker/daemon tidak siap, dan resolusi binary `docker` di luar PATH GUI.
- **Sidebar Visibility Checkbox Tidak Berpengaruh** (`src/studio.html`):
  - Menambahkan `.studio-tab.hidden { display: none; }` yang mengalahkan `display: inline-flex` custom sehingga widget sidebar benar-benar menyembunyikan tab.
- **Editor Tertutup Saat Ganti Folder / Workspace Switch** (`src/studio/workspace.ts`, `src/studio/editor.ts`):
  - Sesuaikan sesi tab editor per workspace: tab + file aktif disimpan dan di-restore saat kembali ke workspace lama; file yang relatifnya ada di folder baru otomatis dibuka ulang dari disk; state polling realtime di-reset.
- **Layout Overlay Avatar Terlalu Jauh dari Karakter** (`src/main.ts`):
  - Speech bubble, quick prompt, activity pill, badge Squad (`Senior PM` dsb.), dan badge Silent Hours kini di-anchor relatif terhadap bounding box canvas avatar (bukan tepi window) dan dihitung ulang saat resize/fokus/perubahan skala.
- **Seluruh Alert/Pesan UI ke Bahasa Inggris** (`src/studio/*`, `src/main.ts`, `src/petPhysics.ts`, `src/markdownPreview.ts`, `src/index.html`, `src/studio.html`, `src-tauri/src/*`):
  - Toast, modal, status, label dinamis, dan error backend diterjemahkan ke bahasa Inggris standar; keyword perintah suara Indonesia dan prompt internal AI tetap dipertahankan.

---

## [0.1.9] - 2027-01-01

### Ditambahkan
- **3 Developer Coding CLI Populer: Claude Code (`claude`), OpenAI Codex (`codex`), & Gemini CLI (`gemini`)** (`src-tauri/src/ai.rs`, `src-tauri/src/agent.rs`, `src-tauri/src/squad.rs`, `src-tauri/src/lib.rs`, `src/studio.html`, `src/studio/chat.ts`, `src/studio/squad.ts`, `src/studio/squadChatHelpers.ts`):
  - Auto-deteksi binary di `PATH` dan lokasi instalasi umum (`~/.local/bin`, `/opt/homebrew/bin`, `/usr/local/bin`, `~/.npm-global/bin`, `~/.volta/bin`).
  - Bar autentikasi terpadu (`cli_auth_status`) dengan status live (`Logged in` / `Not logged in` / `CLI missing`) dan tombol **Login in Terminal** yang langsung menjalankan `claude auth login`, `codex login`, atau `gemini` di **Embedded PTY Terminal** (tanpa error izin OS/AppleScript).
  - Dukungan penuh untuk AI Chat, Agent Mode (Human-in-the-Loop approval + streaming), serta **Senior Squad** (semua 6 peran, MCP support, preset model, dan Provider Status Strip).

### Diperbaiki
- **Sinkronisasi Tema & Bahasa Inggris pada Panel Workspace Squad** (`src/studio.html`, `src/studio/squad.ts`):
  - Menyelaraskan seluruh area Canvas Squad, drawer Anti-Slop, banner, serta panel kanan **Squad Discussion & Activity** (header, bubble chat, handoff card, empty states) dari warna `slate-*` hardcoded ke palet tema dinamis Studio (`#0f0f10` / `#141415` / `#19191b`) dan bahasa Inggris standar (`unslop`).

---

## [0.1.8] - 2027-01-01

### Ditambahkan
- **Kanban Board Terintegrasi AI & Senior Squad** (`src-tauri/src/kanban.rs`, `src/studio/kanban.ts`, `src/studio.html`):
  - Papan tugas lokal per proyek (`.darkdev/kanban.json`) dengan 4 kolom (`Backlog`, `In Progress`, `Review`, `Done`), *HTML5 Drag & Drop* native, prioritas, tag, tautan file yang langsung membuka Editor, tombol **AI**, serta **Import Squad Issues** dengan deduplikasi otomatis.
- **Docker Engine Native CLI & Indikator Footer** (`src-tauri/src/docker.rs`, `src/studio/docker.ts`, `src/studio.html`):
  - Deteksi otomatis `Dockerfile` & `compose.yaml`/`docker-compose.yml`, daftar container (`docker ps -a`), aksi **Start / Stop / Restart / Remove**, bar **Compose Up / Restart / Down**, tombol **Logs** & **Shell (`docker exec -it`)** langsung di Terminal, dan indikator ringkas di footer status bar.
- **Wiki Engine Lokal (`[[wikilink]]` + AI Docs)** (`src-tauri/src/wiki.rs`, `src/studio/wiki.ts`, `src/studio.html`):
  - Browser & editor Markdown untuk `docs/`, `.darkdev/wiki/`, `README.md`, dan `CHANGELOG.md` dengan live preview, navigasi klik `[[wikilink]]`, serta tombol **Generate with AI**.
- **Remote SSH Manager** (`src-tauri/src/ssh.rs`, `src/studio/ssh.ts`, `src/studio/terminal.ts`, `src/studio.html`):
  - Membaca `~/.ssh/config` otomatis + profil host kustom (`.darkdev/ssh.json`) dengan validasi anti-injeksi dan tombol 1-klik **Connect** langsung di tab **Embedded PTY Terminal**.
- **Multi Orchestrator (Parallel AI Workers & Git Worktrees)** (`src-tauri/src/orchestrator.rs`, `src/studio/orchestrator.ts`, `src/studio.html`):
  - Menjalankan beberapa AI worker secara paralel dengan grid status & output Markdown live, plus manajemen **Isolated Git Worktrees** (`create`, `remove`, dan 1-klik **Open Window** khusus worktree).
- **Database Manager (SQLite, PostgreSQL, MySQL, Redis)** (`src-tauri/src/database.rs`, `src/studio/database.ts`, `src/studio.html`):
  - Auto-discovery file `.db`/`.sqlite`/`.sqlite3`, simpan profil koneksi (`.darkdev/databases.json`), browser tabel/key, editor query (`Cmd/Ctrl+Enter`), tabel hasil `tabular-nums` + durasi `ms`, serta aksi AI **Explain Query** & **Generate SQL**.
- **Design Canvas Standalone, In-app Browser, Custom OpenAI-Compatible Endpoint, & Pinned Workspaces** (`src/studio/canvas.ts`, `src/studio/browserPanel.ts`, `src/studio/workspace.ts`, `src-tauri/src/platform.rs`, `src-tauri/src/ai.rs`, `src/studio/chat.ts`):
  - Tab **Design Canvas** standalone (pratinjau `.html`/`.svg` + viewport Desktop/768px/390px + audit Anti-Slop), panel **In-app Browser** (preset `localhost`, Ask AI, External), konfigurasi **`OPENAI_BASE_URL`** untuk OpenRouter/DeepSeek/Groq/LM Studio/vLLM, serta **Pin/Favorite Workspaces** di Project Switcher.
- **Pengaturan Tampilan Menu Sidebar Kiri** (`src/studio/appearance.ts`, `src/studio.html`):
  - Menambahkan kartu **Sidebar Navigation** di tab Appearance/Settings untuk menyembunyikan/menampilkan ikon menu di Activity Bar kiri dengan tombol **Reset Defaults**.

### Diperbaiki
- **Tema Studio Unslop & Sinkron Penuh ke Editor** (`src/studio.html`, `src/styles.css`, `src/studio/appearance.ts`, `src/studio/terminalHelpers.ts`, `tests/terminalHelpers.test.mjs`):
  - Merombak 4 tema Studio menjadi palet gelap tenang (**Graphite**, **Evergreen**, **Midnight Ink**, **Warm Charcoal**) tanpa warna neon, serta menghubungkan seluruh permukaan Editor, Gutter, Selection, Caret, Terminal, Header, Sidebar, dan Footer ke variabel tema aktif secara live.
- **Pembaruan Dokumentasi** (`README.md`, `docs/IDE_FEATURES_ROADMAP.md`, `docs/LICENSE_SYSTEM.md`):
  - Memperbarui `README.md` agar mencerminkan seluruh fitur DarkDev Studio terbaru.

---

## [0.1.7] - 2027-01-01

### Diperbaiki
- **Auto-Publish Rilis GitHub & Deteksi Update Versi Lama** (`.github/workflows/release.yml`):
  - Memperbaiki ekspresi `releaseDraft` pada workflow rilis sehingga push tag `v*` otomatis memublikasikan rilis (bukan *Draft Release*), memastikan endpoint `releases/latest/download/latest.json` selalu terbarui dan terbaca oleh versi aplikasi sebelumnya.
- **Dialog Update Bahasa Inggris, Unslop, & Tampilan Progres** (`src/studio.html`, `src/styles.css`, `src/studio/updater.ts`, `src-tauri/src/updater.rs`):
  - Menyeragamkan seluruh teks dialog Update, tombol, guard dialog, toast, dan pesan error backend Rust ke bahasa Inggris standar dengan gaya graphite `unslop`.
  - Menampilkan indikator progres di seluruh tahap aktif (**Checking GitHub Releases**, **Downloading & verifying** dengan persentase & ukuran MB, serta **Verified & installed** `100%`).
- **Konsistensi Warna Header & Terminal** (`src/studio.html`, `src/studio/terminalHelpers.ts`, `tests/terminalHelpers.test.mjs`):
  - Menyamakan warna top header, `#terminal-resizer`, `--studio-bg`, dan kanvas xterm default dari biru navy (`#0b1120`/`#020617`) ke palet graphite seragam (`#141415` / `#0f0f10`).
- **Title Jendela & Header Terminal Lebih Bersih** (`src-tauri/src/lib.rs`, `src/studio/workspace.ts`, `src/studio/terminal.ts`, `src/studio.html`):
  - Menyederhanakan title jendela editor menjadi **`DarkDev Studio`** secara konsisten tanpa awalan nama proyek.
  - Menghapus label CWD dan badge status `Active (zsh)` yang dobel pada header terminal.

---

## [0.1.6] - 2027-01-01

### Ditambahkan
- **Footer Status Bar bergaya VS Code & Pemilih Emulator Android** (`src-tauri/src/workspace.rs`, `src-tauri/src/lib.rs`, `src/studio.html`, `src/studio/workspace.ts`, `src/types.ts`):
  - Menambahkan footer status bar global penuh di bagian bawah Darkdev Studio (Git branch, posisi kursor, jumlah baris, indentasi `Spaces: 2`, `UTF-8`, dan bahasa file).
  - Mendeteksi otomatis proyek Android (`android/build.gradle(.kts)`, `app/build.gradle(.kts)`, `AndroidManifest.xml`) dan menampilkan pemilih **Android Emulator** di footer untuk melihat perangkat aktif (`adb devices`), me-refresh daftar AVD, serta meluncurkan emulator langsung dari Studio.
- **Sinkronisasi File Editor Real-Time** (`src-tauri/src/workspace.rs`, `src-tauri/src/lib.rs`, `src/studio/editor.ts`, `src/studio/workspace.ts`, `src/studio.html`):
  - Menambahkan `workspace_files_signature` dan polling otomatis 1 detik + sinkronisasi saat jendela fokus agar perubahan file/folder dari luar langsung tampil di Explorer dan Editor tanpa konflik dengan tab yang belum disimpan, serta menghapus tombol refresh manual yang tidak lagi diperlukan.
- **Tema Avatar Kucing Realistis** (`src/spriteAnimator.ts`, `src-tauri/src/state.rs`, `src/studio.html`):
  - Menambahkan 4 pilihan skin kucing realistis (`Orange Tabby`, `British Shorthair`, `Calico`, `Tuxedo`) dengan detail telinga, bulu, kumis, mata, dan laptop aluminium realistis.
- **Header Custom Commands bergaya VS Code & Default Minimal** (`src-tauri/src/macros.rs`, `src/studio/macros.ts`, `src/studio.html`):
  - Menyederhanakan preset instalasi pertama menjadi 1 perintah umum minimal (`Git Status`) dan merapikan header macro menjadi tombol split Run/Commands dropdown bergaya VS Code.

### Diperbaiki
- **Gap & Click-Through Area Avatar** (`src/index.html`, `src/main.ts`, `src/styles.css`):
  - Memperbaiki jarak teks atas/bawah pada overlay Avatar agar responsif dan memastikan bubble/activity tidak lagi memblokir klik atau pengetikan di sekitar Avatar.
- **Alur Login CLI Command Code & Copilot** (`src/studio.html`, `src/studio/chat.ts`):
  - Menambahkan input **Web Token** dan tombol **Save Token** inline langsung di bar autentikasi Command Code CLI agar pengguna tidak bingung saat login via web, serta memperjelas status autentikasi GitHub Copilot.
- **Link Panduan Instalasi FigCraft** (`src/studio.html`, `src/studio/squad.ts`):
  - Memperbaiki tombol **Install guide** FigCraft agar membuka dokumentasi resmi langsung melalui browser OS native (`terminal_open_url`).
- **Audit Unslop Terminal & Konsistensi Bahasa Inggris Menyeluruh** (`src/studio.html`, `src/styles.css`, `src/studio/terminal.ts`, `src/studio/chat.ts`, `src/studio/clipboard.ts`, `src-tauri/src/clipboard.rs`, `src/studio/modals.ts`, `src/studio/workspace.ts`):
  - Memoles tampilan Terminal dengan palet graphite `unslop` dan menyeragamkan seluruh teks UI di Darkdev Studio — termasuk Left Activity Bar, Explorer, AI Chat welcome card, Terminal, Clipboard History & AI Quick Actions, Macros, dan Modals — ke bahasa Inggris standar.

---

## [0.1.5] - 2027-01-01

### Ditambahkan
- **Permission Squad via Avatar & Live Squad HUD** (`src-tauri/src/agent.rs`, `src-tauri/src/squad.rs`, `src-tauri/src/lib.rs`, `src-tauri/src/state.rs`, `src/index.html`, `src/main.ts`, `src/studio/chat.ts`, `src/types.ts`):
  - Permintaan izin eksekusi agent Squad kini diteruskan ke **Studio dan Avatar (`main`)** sekaligus, dilengkapi event sinkronisasi `darkdev://agent-approval-resolved` sehingga klik **Deny / Allow session / Allow** di salah satu jendela otomatis menutup modal di jendela lainnya.
  - Badge status ringkas (`#squad-status-badge`, 1 baris, `pointer-events-none`) di pojok kanan atas Avatar menampilkan peran Squad yang sedang berjalan (`Senior PM`, `Senior UI/UX`, `Senior Architect`, `Senior Engineer`, `Senior Reviewer`, `Senior QA`) tanpa mengganggu area klik pengguna.
- **Kontrol Ukuran Avatar (Memperbesar & Memperkecil)** (`src-tauri/src/state.rs`, `src-tauri/src/lib.rs`, `src/index.html`, `src/main.ts`, `src/styles.css`):
  - Menambahkan pengaturan persisten `petScale` (`60%–150%`, default `100%`) melalui kontrol **Size** (`−` / `100%` / `+`) pada menu klik kanan Avatar dengan penskalaan Retina DPI, ukuran jendela otomatis, serta area click-through elips yang menyesuaikan ukuran avatar.
- **Pemilih Model per Provider & Status Login/Konfigurasi Squad** (`src/studio/squad.ts`, `src/studio/squadChatHelpers.ts`, `src/studio.html`, `tests/squadChatHelpers.test.mjs`):
  - Tab **Model & Skill** Squad kini menampilkan **Provider Status Strip** (`Configured`, `Logged in`, `Local`, `No API key`, `Not logged in`, `CLI missing`) dan dropdown `<select>` model yang otomatis menyesuaikan provider yang dipilih (termasuk daftar dinamis CLI Antigravity & Command Code serta opsi `Custom model...`).
- **Status Stage Squad Ikon Saja & Reset Downstream saat Revisi** (`src/studio/squad.ts`, `src-tauri/src/squad.rs`):
  - Status stepper Squad diganti ke ikon SVG 16px (`stroke-width="1.5"`) dengan tooltip aksesibilitas lengkap.
  - Menambahkan `reset_downstream_for_revisit`: ketika pipeline sudah sampai QA lalu user men-tag peran lebih awal (mis. `@ui_ux`), seluruh stage di belakangnya (`Architect`, `Engineer`, `Reviewer`, `QA`) otomatis di-reset ke `Pending` beserta penghapusan verdict.

### Diperbaiki
- **FigCraft Open Editor & Revisi In-Place** (`src-tauri/src/figcraft.rs`, `src-tauri/src/squad.rs`, `src/studio/squad.ts`):
  - Menghapus flag `open -n` pada macOS dan menambahkan deteksi instance berjalan sehingga klik **Open in FigCraft** berulang kali memfokuskan jendela yang sudah ada (tidak membuka aplikasi/window duplikat), membersihkan prefix verbatim `\\?\` pada Windows, serta menambahkan guard klik ganda.
  - Konteks revisi UI/UX menyuntikkan artefak proyek saat ini (`02_design.figcraft`, `02_design_spec.md`, `02_design_preview.html`) agar revisi memperbarui proyek yang sedang aktif (dengan backup otomatis sebelum ekspor) dan bukan membuat proyek baru.
  - Penanganan error & validasi file pada tombol **Open in Editor** di tab Role Artifact, Canvas, Decisions, dan Issues.
- **Windows 11 Blank Hitam & Tanpa Dependensi Visual Studio** (`.cargo/config.toml`, `src-tauri/tauri.conf.json`, `src-tauri/src/platform.rs`, `src-tauri/src/lib.rs`):
  - Mengaktifkan static CRT (`+crt-static`) untuk target `windows-msvc` sehingga installer Windows tidak membutuhkan Visual Studio atau Visual C++ Redistributable (`vcruntime140.dll`).
  - Mengubah `bundle.windows.webviewInstallMode` ke `embedBootstrapper` agar WebView2 dibundel langsung di paket installer `.exe`/`.msi`, serta menyetel `set_background_color(Color(0, 0, 0, 0))` dan `show()` pada `configure_windows` untuk mencegah layar blank hitam pada Windows 11.
- **Konsistensi Unslop & Bahasa Inggris Standar** (`src/index.html`, `src/main.ts`, `src-tauri/src/tray.rs`, `src/studio.html`, `src/studio/squad.ts`):
  - Menyelaraskan seluruh overlay Avatar, menu klik kanan Avatar, menu bar macOS (`tray.rs`), serta toolbar Squad ke bahasa Inggris standar dengan palet graphite tenang (`unslop`).

---

## [0.1.4] - 2026-12-30

### Ditambahkan
- **Postman Workspace Panel — Read-Only per Proyek** (`src-tauri/src/postman.rs`, `src-tauri/src/lib.rs`, `src-tauri/src/platform.rs`, `src/studio/postman.ts`, `src/studio/postmanHelpers.ts`, `src/studio/editor.ts`, `src/studio.html`, `src/types.ts`, `tests/postmanHelpers.test.mjs`):
  - Tab **Postman** baru untuk menautkan folder lokal berisi ekspor v2.1 (`*.postman_collection.json`, `*.postman_environment.json`), pemindaian *read-only* dengan batas kedalaman/ukuran, laporan partial issue, serta **Auto-Sync** watcher per jendela Studio.
  - Browser koleksi & environment dengan pencarian/filter HTTP method, resolusi variabel environment (mode resolved/raw), inspector request, seleksi batch untuk konteks AI Chat/Squad, salin cURL, redaksi kunci sensitif (`token`, `password`, `api_key`, dll.), dan pembukaan source file di editor mode read-only.
- **FigCraft Engine & Live Sync pada Stage UI/UX Squad** (`src-tauri/src/figcraft.rs`, `src-tauri/src/squad.rs`, `src-tauri/src/lib.rs`, `src/studio/squad.ts`, `src/studio/squadCanvasHelpers.ts`, `src/studio.html`):
  - Pilihan engine UI/UX per sesi (**Auto / FigCraft / Local Canvas**), path `figcraft-cli` kustom, validasi loopback live URL, watcher & re-export FigCraft per jendela, pratinjau deterministik SVG/PNG di tab Canvas, tombol **Buka di FigCraft**, banner fallback/error non-destruktif, serta handoff ringkasan artefak FigCraft ke Architect/Engineer (termasuk ekstraksi blok `figcraft-json`).
- **Penyempurnaan Senior Squad & Skills Visibility** (`src-tauri/src/squad.rs`, `src-tauri/src/agent.rs`, `src/studio/squad.ts`, `src/studio.html`, `src/studio/chat.ts`):
  - Semua peran Squad dan `ask_role` kini memakai agent runtime (tools + modal izin) ketika provider CLI (`commandcode`, `antigravity`, `copilot`) aktif, sehingga Command Code tidak lagi terkunci mode `--plan` read-only; tombol **Izinkan Semua Sesi Ini** berlaku untuk Command Code seperti Antigravity.
  - Panel **Model & Skills** menampilkan skill aktif setiap peran (`Skills: x/y`, chip terpasang vs belum terpasang) dan daftar skill terdeteksi beserta `used by @role`; discovery diperluas ke `.commandcode/skills/`, `.agents/skills/`, `~/.commandcode/skills/`, `~/.agents/skills/`, `~/.gemini/config/skills/`, dan folder skill bersarang.
  - Label status stage menggunakan bahasa Inggris (`Pending`, `Running`, `Awaiting Approval`, `Changes Requested`, `Approved`, `Skipped`), indikator dot running diganti spinner loading SVG, dan status stream/bubble konsisten (`Running @role ...`, `Writing...`, `Failed`).
  - `attachFileMentionAutocomplete` diekstrak menjadi komponen reusable untuk input chat, brief Squad, instruksi stage, dan Postman.
- **Dialog Folder Lintas Platform & Sinkronisasi Workspace** (`src-tauri/src/platform.rs`, `src-tauri/src/workspace.rs`, `src/studio/workspace.ts`, `src/studio/editor.ts`):
  - `pick_folder_dialog_with_prompt` untuk judul dialog kustom (macOS/Windows/Linux) dan penghentian watcher Postman/FigCraft saat berpindah workspace; buffer edit read-only untuk file Postman dengan disable aksi mutasi/AI.

### Diperbaiki
- **Squad CLI Provider Read-Only & Approval:** routing agent runtime untuk provider CLI mengembalikan akses tool penuh setelah izin pengguna dan mencegah stage non-mutating jatuh ke stream `--plan`.
- **Skill Discovery & Status:** pemindaian skill Command Code/nested, dukungan `SKILL.md`/`skill.md`, akurasi jumlah slot aktif per peran, dan tampilan skill yang dipakai pada panel Model & Skills.
- **Keamanan Postman:** validasi path/symlink, sandbox folder, batas ukuran file/kedalaman scan, redaksi kredensial, dan editor read-only mencegah perubahan/refactor AI pada file Postman.

---

## [0.1.3] - 2026-12-15

### Ditambahkan
- **Konfigurasi Provider & Model AI per Peran di Senior Squad** (`src-tauri/src/squad.rs`, `src-tauri/src/ai.rs`, `src-tauri/src/agent.rs`, `src/studio/squad.ts`, `src/studio.html`):
  - Setiap peran (`pm`, `ui_ux`, `architect`, `engineer`, `reviewer`, `qa`) kini mendukung override provider dan model kustom secara independen dengan pewarisan runtime dari pengaturan global, validasi ketat saat simpan & runtime, preflight kredensial sebelum `Running`, aksi massal **Terapkan ke semua**, serta **Reset** per peran dan **Reset semua**.
- **Design MCP, Live Design Canvas, & Anti-AI-Slop Gate pada Stage `ui_ux`** (`src-tauri/src/squad.rs`, `src/studio/squadCanvasHelpers.ts`, `src/studio/squad.ts`, `src/studio.html`):
  - Dukungan referensi desain opsional (Figma / Google Stitch / MCP) dan routing agent MCP pada provider `antigravity`, `copilot`, dan `commandcode` dengan *graceful fallback* ke **Local Canvas**.
  - Tab **Canvas** baru untuk pratinjau `02_design_preview.html` di dalam `<iframe sandbox="allow-scripts">` dengan injeksi CSP ketat, preset viewport (`Desktop 100%`, `Tablet 768px`, `Mobile 390px`), `Reload`, `Buka di Editor`, serta pemeriksaan statis **Anti-AI-Slop** (*advisory*).
  - Handoff otomatis ringkasan struktur & token `02_design_preview.html` ke context pack `architect` dan `engineer`.
- **Dukungan Command Code CLI & Peningkatan Terminal Tersemat** (`src-tauri/src/ai.rs`, `src-tauri/src/agent.rs`, `package.json`, `src-tauri/Cargo.toml`):
  - Penambahan provider Command Code CLI, pembaruan dependensi `xterm` dan `portable-pty`, serta pengujian unit Rust & JS.

### Diperbaiki
- **Keamanan & Isolasi Request AI:** Memindahkan `GEMINI_API_KEY` dari query string URL ke header `x-goog-api-key`, validasi ketat `is_safe_model_id` terhadap injeksi URL/flag CLI, serta penghapusan komentar HTML sebelum injeksi CSP di Canvas.
- **Stabilitas Approval & Streaming Senior Squad:** Memperbaiki sesi approval multi-tahap/modal pada Squad, mencegah race `blur` saat klik aksi baris konfigurasi AI, dan validasi `streamId` berbasis `slug` + `role`.

---

## [0.1.2] - 2026-12-07

### Ditambahkan
- **Darkdev Senior Squad — Kolaborasi Multi-Role AI (PM → UI/UX → Architect → Engineer → Reviewer → QA)** (`src-tauri/src/squad.rs`, `src/studio/squad.ts`, `src/studio/squadChatHelpers.ts`, `docs/SENIOR_SQUAD_PRD.md`):
  - Pipeline kolaboratif berbasis **Shared Context Hub** (`.darkdev/squad/<slug>/`: `board.json`, `decisions.md`, `issues.json`, `01_prd.md` s/d `07_qa_report.md`) dengan preset alur (`Full Professional Squad`, `Backend / API Squad`, `Quick Bugfix`).
  - **Skill Discovery & Loader (`SKILL.md` & `.agents/rules/*.md`):** otomatis memuat skill dari workspace & global (`obra/superpowers`, `cloudflare/security-audit-skill` / `security-audit`, `unslop`, `ponytail`, `ponytail-review`, `ponytail-audit`, `ponytail-debt`) per peran dengan fallback aman.
  - **Closed-Loop Auto-Handoff & Diskusi `@mention`:** Two-Stage Review (*Spec Compliance* → *Code Quality & Security*), *Evidence Before Claims* di QA, auto-handoff lintas peran (dibatasi maks. 3 loop), live streaming per jendela, serta integrasi langsung **Buka di Editor**.
- **Akses Update Lebih Mudah & Hardening Auto-Updater Windows/Linux** (`src-tauri/src/updater.rs`, `src-tauri/tauri.conf.json`, `src/studio/updater.ts`, `src/index.html`, `src/main.ts`):
  - Tombol **`v0.1.2 · Update`** kini selalu terlihat di Top Bar Darkdev Studio, ditambah menu **`Cek Pembaruan...`** di klik kanan Pet dan tombol **`Cek Update`** di modal Pet Settings (tidak lagi bergantung pada System Tray yang tersembunyi di Windows/GNOME).
  - **Windows:** mode instalasi NSIS `passive`, Pre-Install Safety Guard untuk AI Agent aktif & tab belum disimpan, serta pembersihan child process sebelum installer menimpa file.
  - **Linux:** deteksi otomatis `.AppImage` vs `.deb`/`.rpm` (menampilkan panduan ramah & tombol **Unduh dari GitHub Releases ↗** via browser OS native `xdg-open` untuk paket non-AppImage).
- **Multi-Window Studio & GFM Table Markdown Preview** (`src-tauri/src/terminal.rs`, `src-tauri/src/state.rs`, `src/markdownPreview.ts`, `tests/`):
  - Isolasi sesi terminal interaktif dan event Squad per label jendela Studio (`window_label`), dukungan tabel GFM dengan alignment di preview Markdown, serta unit test frontend (`node --test tests/*`).

### Diperbaiki
- **Senior Squad Hand-Off & Artefak `.md` Engineer (`src-tauri/src/squad.rs`, `src/studio/squad.ts`):**
  - Forward handoff antar peran (mis. `PM → Architect`, `Architect → Engineer`, `Engineer → Reviewer`) kini otomatis menandai tahap asal sebagai **`Approved`** (tidak lagi tertahan di `Pending`), dan approval Reviewer/QA otomatis mempromosikan tahap **Engineer** menjadi **`Approved`**.
  - Menambahkan `persist_stage_artifact()` agar file `.md` detail yang sudah ditulis langsung oleh Engineer/QA (mis. `05_dev_handoff.md`) tidak tertimpa oleh ringkasan singkat/kosong, serta auto-refresh artefak real-time di UI saat `EVENT_SQUAD_UPDATE` diterima.
- **Keamanan & Isolasi Multi-Window (`src-tauri/src/agent.rs`, `src-tauri/src/lib.rs`):**
  - Memblokir symlink directory escape saat pembuatan file baru di agent, serta menyelaraskan seluruh command terminal & squad di `lib.rs` dengan `window.label()`.

---

## [0.1.1] - 2026-12-07

### Diperbaiki
- **Windows — Darkdev Studio Blank Putih (`src-tauri/src/lib.rs`, `src-tauri/src/tray.rs`):**
  - Mengubah Tauri command `open_studio_window` menjadi `async fn` dan menjalankan pembukaan window Studio dari system tray di dalam `tauri::async_runtime::spawn` agar tidak memicu *deadlock* inisialisasi WebView2 di main UI thread Windows.
  - Menyetel `background_color` gelap (`#020617`) pada `WebviewWindowBuilder` Studio untuk mencegah kilatan layar putih saat window pertama kali dimuat.
- **Windows — Spam Jendela Terminal/PowerShell (`src-tauri/src/platform.rs`, `active_window.rs`, `clipboard.rs`, `workspace.rs`, `terminal.rs`, `ai.rs`, `agent.rs`, `vision.rs`, `actions.rs`, `audio/voice_fx.rs`):**
  - Menambahkan helper `platform::hide_console_window` & `platform::hide_console_window_tokio` dengan flag `CREATE_NO_WINDOW` (`0x0800_0000`) pada `#[cfg(target_os = "windows")]` untuk seluruh subprocess latar belakang (polling jendela aktif, clipboard, git, terminal tersemat, TTS, screenshot, dan CLI AI), sehingga tidak lagi memunculkan spam jendela terminal hitam di Windows.
- **UI & Stabilitas Agent (`src/studio.html`, `src/main.ts`, `src/studio/chat.ts`, `src-tauri/src/agent.rs`, `src-tauri/src/ai.rs`):**
  - Menambahkan `-webkit-user-select: text` pada `studio.html` agar teks di AI Workspace bisa diblok dan disalin di WebKit/macOS.
  - Memperbaiki tombol **Stop** di pill aktivitas pet (`isActivityOpen` pada `syncUiInteractive`) agar tidak tembus klik, serta membuat loop cancel `run_antigravity_agent_turn` & `run_copilot_agent_turn` responsif (slice 250ms, `clear_active_child_pid`, `Stdio::null()`, dan hardening input CLI Copilot).

---

## [Unreleased] - 2026-12-01

### Ditambahkan

#### 1. Native Agent Mode & Developer Tool Calling (`src-tauri/src/agent.rs`, `src-tauri/src/lib.rs`, `src-tauri/src/platform.rs`)
- **Agent Loop Native Gemini:**
  - Menjalankan loop *function calling* hingga 25 iterasi (`MAX_AGENT_ITERATIONS`) dengan pembatasan ukuran output tool (`16 KB`) agar konteks tetap ringkas.
  - Menyediakan 6 *developer tools* bawaan yang terisolasi di dalam direktori workspace (`DARKDEV_WORKSPACE` / `workspaceRoot`): `list_dir`, `read_file`, `search_text`, `write_file`, `edit_file`, dan `run_command` (timeout 90 detik).
- **Human-in-the-Loop Approval & Kontrol Eksekusi:**
  - `AgentApprovalHub` mengelola konfirmasi **Izinkan / Tolak** (timeout 120 detik) melalui event `darkdev://agent-approval` untuk aksi mutatif (`write_file`, `edit_file`, `run_command`, dan `browser_run_js`).
  - Tauri command baru: `set_agent_mode`, `agent_respond_approval`, dan `agent_cancel` untuk menghentikan eksekusi agent yang sedang berjalan.
  - Memutar notifikasi suara akhir sesi (`assets/sfx/finish.wav`) secara otomatis saat agent selesai menggunakan tool.

#### 2. Kontrol Browser & Otomasi YouTube (`src-tauri/src/browser.rs`, `src-tauri/src/actions.rs`, `src-tauri/src/agent.rs`)
- **Modul Kontrol Browser macOS (`src-tauri/src/browser.rs`):**
  - Mendukung **Google Chrome**, **Arc**, **Brave Browser**, **Microsoft Edge**, dan **Safari** via AppleScript + JavaScript dari Apple Events.
  - Menambahkan 6 *browser tools* pada Native Agent Mode (total 12 tool): `browser_list_tabs`, `browser_read_page`, `browser_open_url`, `browser_switch_tab`, `browser_run_js`, dan `browser_play_youtube`.
- **Perintah Lokal Cepat Browser & YouTube (`LocalAction::Browser`):**
  - Mendukung perintah tab aktif: `tutup tab`, `close tab`, `reload tab`, `refresh halaman`, `muat ulang`.
  - Mendukung kontrol YouTube lintas tab: `ganti lagu` / `next youtube`, `prev youtube`, `pause/play youtube`, serta `ganti lagu ke <judul>` / `putar lagu <judul> di youtube` yang otomatis memakai ulang tab YouTube yang sudah terbuka dan memutar video hasil pencarian pertama yang valid.
- **Kontrol Media Terarah per Aplikasi (`MediaCommand::AppSpecific`):**
  - Mendukung perintah spesifik untuk **Spotify** dan **Apple Music** via AppleScript (`pause spotify`, `play spotify`, `next spotify`, `prev apple music`, dll.) tanpa memengaruhi pemutaran media di browser.

#### 3. Konteks Aplikasi Mendalam — Level 3 (`src-tauri/src/active_window.rs`, `src-tauri/src/state.rs`)
- **Enrichment On-Demand (`enrich_level3_context`):**
  - Membaca URL tab aktif browser (Chrome, Arc, Brave, Edge, Safari) dan judul lagu yang sedang diputar di Spotify / Apple Music secara *on-demand* saat prompt dikirim (tanpa polling background).
  - Deteksi otomatis `meet.google.com` untuk menaikkan kategori aplikasi menjadi `meeting`.
  - Setting persisten `deepAppContext` (default `false` / opt-in) dan Tauri command baru `set_deep_app_context`.

#### 4. Screen Vision On-Demand — Level 4 (`src-tauri/src/vision.rs`, `src-tauri/src/ai.rs`, `src-tauri/src/lib.rs`)
- **Analisis Layar Multimodal:**
  - Hanya aktif ketika dipicu secara eksplisit oleh user (`lihat layar`, `cek layar`, `baca layar`, `analisa layar`, `lihat error ini`, `look at screen`, `check screen`, dll.).
  - Mengambil tangkapan layar secara senyap, mengubah ukuran maksimal `1280px`, mengenkode sebagai JPEG base64 untuk input `inline_data` Gemini, dan langsung menghapus berkas sementara via RAII `TempFileGuard`.
  - Pengecekan izin macOS *Screen Recording* via `CGPreflightScreenCaptureAccess`, disertai Tauri command baru: `get_screen_recording_permission`, `open_screen_recording_settings`, dan `set_screen_vision_enabled`.

#### 5. Peningkatan UI Settings & Approval Panel (`src/index.html`, `src/main.ts`, `src/types.ts`)
- Menambahkan pengaturan baru pada modal **Darkdev AI Settings**: toggle *Deep App Context (Level 3)*, toggle *Screen Vision (Level 4)* beserta status izin *Screen Recording* & tombol **Buka Settings**, toggle *Native Agent Mode*, serta input **Workspace Root**.
- Menambahkan **Approval Panel** interaktif (badge tool, ringkasan, detail aksi, tombol **Izinkan** / **Tolak**) serta tombol **Stop Agent**.

#### 6. Darkdev Studio — Workbench Terpisah (`src/studio.html`, `src/studio.ts`, `src-tauri/src/terminal.rs`, `src-tauri/src/workspace.rs`, `src-tauri/src/macros.rs`)
- **Window Resizable Terpisah (`open_studio_window`):** Dapat dibuka dari menu klik kanan pet (**Darkdev Studio**) maupun system tray (**Open Darkdev Studio...**) agar window pet 340×360 tetap ringkas.
- **Integrasi Terminal Interaktif (`terminal.rs`):** Sesi shell CLI real-time dengan streaming output via event `darkdev://terminal-output` & `darkdev://terminal-exit`, riwayat perintah (`ArrowUp`/`ArrowDown`), tombol `Start / Restart`, `Stop`, dan `Clear`.
- **Manajemen Workspace, Editor & Git Workflow (`workspace.rs`, `syntaxHighlight.ts`, `markdownPreview.ts`):** File explorer pohon direktori dengan filter, *syntax highlighting* real-time, multi-tab editor (`Cmd/Ctrl+S`, `Cmd/Ctrl+F` Find & Replace, `Cmd/Ctrl+/`, auto-indent, Word Wrap, Rename, Reload, Hapus, **Preview MD** live side-by-side, & **Split View** referensi file), pembatas resize Terminal, **Global Search (`Cmd/Ctrl+Shift+F`)**, **Git Workflow lengkap** (Stage/Unstage/Discard, Branch Switcher, Commit, **AI Commit Message**, & **AI Pre-Push Code Review**), **AI Inline Refactor & Apply Code**, serta **Ganti Folder** native macOS Finder & **Recent Workspaces Switcher** yang sinkron real-time dengan Settings utama (`darkdev://ai-config-changed`).
- **AI Workspace Chat Multi-Provider, Streaming, Slash Prompts & Agent Log (`ai.rs`, `agent.rs`, `platform.rs`):** Mendukung **Gemini**, **Antigravity (`agy` CLI)**, **OpenAI**, **Anthropic (Claude)**, dan **Ollama (Lokal)** lengkap dengan **real-time streaming response** (`darkdev://chat-stream`, termasuk `agy --output-format stream-json`), **sesi berkelanjutan `agy` per proyek** (`agy_conversations.json` + `--resume`), **mode eksekusi kompleks (`--mode auto --sandbox`, timeout 10 menit, & `Stop Agent` yang langsung menghentikan proses child `agy`)**, **Slash Commands & Prompt Library** (`/review`, `/test`, `/explain`, `/security`, `/docs`, serta `+ Prompt` kustom), **riwayat sesi chat persisten per proyek** (`studio_chats.json`), **Multi-Provider Native Agent Mode** (maks. 40 iterasi, output tool 32 KB, timeout command 180 detik, tombol **Izinkan Semua Sesi Ini**, dan banner progres langkah live), serta tab **Agent Log** (`darkdev://agent-log`).
- **Ekosistem Macro & Shortcut Kustom (`macros.rs`):** Menyimpan perintah rutin (`macros.json`, bawaan: *Cargo Test*, *Frontend Build*, *Git Status*, *Git Push*) beserta pintasan keyboard (`Cmd+Shift+1..4`) yang langsung bisa dijalankan di terminal.
- **Clipboard History & AI Quick Action (`clipboard.rs`):** Memantau salinan teks/kode/error secara ringan (maks. 30 item terbaru, deduplikasi otomatis, event `darkdev://clipboard-changed`) dengan filter privasi otomatis untuk password manager, kode OTP 4–8 digit, nomor kartu, JWT, private key, dan API key/token; dilengkapi tab **Clipboard** di Studio dengan tombol 1-klik **Jelaskan Error**, **Perbaiki**, **Salin**, dan **Hapus**.
- **Reaksi Proaktif Desktop Pet, Tema Studio & Skin Kucing (`active_window.rs`, `spriteAnimator.ts`, `state.rs`):**
  - **Notifikasi Kontekstual Cerdas (`ProactiveTracker`):** Darkdev otomatis bereaksi (speech bubble, animasi singkat, & suara) saat macro build/test selesai atau gagal, saat meeting dimulai (cooldown 10 menit), dan pengingat istirahat setelah 50 menit coding terus-terusan (dapat diaktifkan/nonaktifkan via `proactiveReactions`).
  - **Tema Studio & Skin/Aksesoris Pet:** Tab **Tema & Skin** di Darkdev Studio untuk mengganti 4 tema warna Studio (`Cyber Cyan`, `Matrix Emerald`, `Synthwave Violet`, `Amber Forge`), 4 skin sprite kucing Darkdev (`Classic`, `Synthwave Neon Pink`, `Matrix Emerald Hacker`, `Amber Gold Dev`), serta 4 aksesoris kepala (`Cyber Visor Glasses`, `Golden Dev Crown`, `Lo-Fi Headphones`, `Neon Code Halo`) yang langsung tersinkronisasi secara live ke pet dan tersimpan persisten.

---

### Diubah

- **AI Chat Multimodal & Konteks Level 3 (`src-tauri/src/ai.rs`):**
  - `ask_gemini` kini menerima parameter `image_jpeg_b64` untuk input gambar multimodal (Level 4) serta menyertakan informasi `url` dan `mediaTrack` (Level 3) pada `system_instruction`.
- **Dependensi Async (`src-tauri/Cargo.toml`):**
  - Mengaktifkan fitur `process` pada crate `tokio` untuk mendukung eksekusi perintah shell agent secara asynchronous dengan timeout.

### Diperbaiki

- **Sinkronisasi Riwayat Chat per Proyek & Agent Log (`src-tauri/src/platform.rs`, `src/studio.ts`):**
  - Normalisasi key path workspace (`normalize_workspace_key`) di `studio_chats.json` agar path dengan/tanpa *trailing slash* tetap merujuk ke proyek yang sama.
  - Memperbaiki *race condition* pergantian workspace di Studio agar riwayat chat, file explorer, dan terminal selalu dimuat ulang saat proyek berubah.
  - Menambahkan auto-refresh saat tab **Agent Log** dibuka serta dukungan dialog persetujuan `darkdev://agent-approval` langsung di dalam Darkdev Studio.

---

### Privasi & Keamanan

- **Workspace Sandboxing (`src-tauri/src/agent.rs`):** `resolve_workspace_path` menormalisasi path secara leksikal dan memblokir *directory traversal* (`../`) keluar dari direktori workspace.
- **Sanitasi URL & Guard Tab Sensitif (`src-tauri/src/active_window.rs`, `src-tauri/src/browser.rs`):** Menghapus *query string* (`?...`) dan *fragment* (`#...`), menolak skema non-HTTP(S) (`javascript:`, `file:`), serta memblokir pembacaan konteks URL, DOM, dan eksekusi JS pada halaman login, OAuth, password manager, banking, maupun checkout.
- **Guard Privasi Screen Vision (`src-tauri/src/vision.rs`):** Menolak pengambilan tangkapan layar secara otomatis saat aplikasi aktif adalah password manager atau judul window mengandung kata kunci sensitif.

---

### Verifikasi

- `cargo test --manifest-path src-tauri/Cargo.toml`: **66/66 unit test lulus** (mencakup filter privasi & klasifikasi clipboard, proactive tracker, streaming delta 4 provider, multi-provider tool declarations, Agent Log store, workspace sandboxing, global search, code fence stripping, sanitasi URL, validasi browser, guard privasi vision, terminal, file explorer, macros, serta parsing perintah browser, media, dan aplikasi).
- `npm run build` (`tsc --noEmit && vite build`): kompilasi TypeScript dan bundling multi-page frontend (`index.html` & `studio.html`) sukses tanpa error.

---

## [2026-11-30]

### Ditambahkan

#### 1. Deteksi Aplikasi & Window Aktif (Level 1 & Level 2)
- **Level 1 — Aplikasi Aktif (`src-tauri/src/active_window.rs`):**
  - Mendeteksi aplikasi *frontmost* di macOS (`name`, `bundleId`, `pid`) secara native melalui `NSWorkspace.frontmostApplication` (`objc2-app-kit`) tanpa memerlukan izin OS khusus.
  - Klasifikasi kategori aplikasi otomatis: `coding`, `browser`, `meeting`, `communication`, `design`, `media`, dan `other`.
  - Background monitor ringan (interval 1,5 detik) yang memancarkan event Tauri `darkdev://active-app-changed` hanya ketika aplikasi/konteks berubah.
  - Tauri command baru `get_active_app` serta ekspos field `active_app` pada endpoint HTTP `GET /health` (`src-tauri/src/server.rs`).
- **Level 2 — Judul Window Aktif (Opt-in via macOS Accessibility API):**
  - Membaca judul jendela aktif (`AXFocusedWindow` → `AXTitle`) menggunakan `AXUIElement` (`ApplicationServices` & `CoreFoundation`) dengan *graceful fallback* ke Level 1 jika izin Accessibility belum diberikan atau fitur dinonaktifkan.
  - Deteksi otomatis meeting di browser (Google Meet, Zoom Meeting, Microsoft Teams) untuk menaikkan kategori browser menjadi `meeting`.
  - Setting persisten `windowTitleContext` (default `false` / opt-in) pada `PetSettings` (`src-tauri/src/state.rs`, `src/types.ts`).
  - Tauri command baru: `set_window_title_context`, `get_accessibility_permission`, dan `open_accessibility_settings`.
  - UI di modal **Darkdev AI Settings** (`src/index.html`, `src/main.ts`): checkbox *"Baca judul window aktif (Level 2)"*, indikator status izin Accessibility, dan tombol pintas **Buka Settings** menuju *System Settings → Privacy & Security → Accessibility*.
- **Konteks Desktop untuk AI Chat (`src-tauri/src/ai.rs`):**
  - `ask_gemini` kini menerima konteks aplikasi aktif (dan judul window jika Level 2 aktif) pada `system_instruction` agar jawaban Darkdev lebih relevan dengan aktivitas user saat itu.

#### 2. Kontrol Media, Volume Sistem, & Tutup Aplikasi (`src-tauri/src/actions.rs`, `src-tauri/src/lib.rs`)
- **Kontrol Media Global (`LocalAction::Media`):**
  - Mengirim *system media key* macOS (`Play/Pause`, `Next`, `Previous`) via `IOKit` (`IOHIDPostEvent`) yang bekerja lintas aplikasi (*Now Playing*: YouTube di browser, Spotify, Apple Music, Netflix, VLC, dll.).
  - Mendukung perintah natural Bahasa Indonesia & Inggris: `pause`, `pause youtube`, `jeda video`, `play`, `lanjutkan musik`, `stop musik`, `next`, `lagu selanjutnya`, `skip`, `previous`, `sebelumnya`.
- **Kontrol Volume & Mute Sistem:**
  - Mendukung perintah `mute`, `bisukan`, `unmute`, `nyalakan suara`, `volume naik`, `besarkan suara`, `volume turun`, `kecilkan volume` via `osascript`.
- **Tutup Aplikasi (`LocalAction::CloseApp`):**
  - Mendukung perintah `tutup <nama app>`, `close <nama app>`, dan `quit <nama app>` dengan *graceful quit* dan resolusi alias/typo yang sama seperti perintah buka aplikasi.

---

### Diubah

- **Notifikasi Suara Akhir Sesi (`src-tauri/src/server.rs`):**
  - `publish_agent_result` kini selalu memutar `assets/sfx/finish.wav` (mengikuti kebijakan Silent Mode / Silent Hours yang berlaku) saat sesi berakhir, menggantikan `assets/sfx/purr.wav` yang sebelumnya diputar saat status error atau *stop reason* non-`model_stop`.
- **Konfigurasi Dependensi macOS (`src-tauri/Cargo.toml`):**
  - Mengaktifkan fitur `NSWorkspace` dan `NSRunningApplication` pada `objc2-app-kit` tanpa menambah crate eksternal baru.

---

### Privasi & Keamanan

- **Self-Filter:** Darkdev Assistant mengabaikan dirinya sendiri saat diklik atau saat Quick Prompt dibuka agar konteks aplikasi aktif user sebelumnya tetap terjaga.
- **Filter Aplikasi Sensitif:** Password manager (`1Password`, `Bitwarden`, `Keychain Access`, `Apple Passwords`, `KeePassXC`, `Dashlane`, `LastPass`, `Enpass`) diabaikan dan tidak pernah disimpan atau dikirim ke AI.
- **Sanitasi Judul Window (Level 2):** Judul window yang mengandung kata kunci sensitif (`Incognito`, `Private Browsing`, `Sign in`, `Login`, `Password`, `OTP`, `2FA`, `Banking`, `Credit Card`, `API Key`, `.env`, dll.) otomatis disaring dan dibatasi maksimal 80 karakter.

---

### Verifikasi

- `cargo test --manifest-path src-tauri/Cargo.toml`: **47/47 unit test lulus** (mencakup deteksi & klasifikasi aplikasi, filter privasi, sanitasi judul window, injeksi konteks AI, serta parsing perintah media & tutup aplikasi).
- `npm run build` (`tsc --noEmit && vite build`): kompilasi TypeScript dan bundling frontend sukses tanpa error.
