# PRD: System Update — Auto-Updater In-App Darkdev Assistant

**Versi:** 1.0.0  
**Status:** Draft / Proposal  
**Tanggal:** 2026-12-03  
**Produk:** Darkdev Assistant (Tauri v2)  
**Terkait:** [ARCHITECTURE.md](./ARCHITECTURE.md), [CODING_RULES.md](./CODING_RULES.md), [ROADMAP.md](./ROADMAP.md), [FOCUS_SCHEDULE_PRD.md](./FOCUS_SCHEDULE_PRD.md)

---

## 1. Ringkasan

Fitur **System Update (Auto-Updater)** memungkinkan Darkdev Assistant memeriksa, mengunduh, memverifikasi, dan memasang pembaruan aplikasi secara langsung dari dalam aplikasi (**in-app**) tanpa pengguna harus mengunduh ulang installer secara manual atau menjalankan build dari source code.

Solusi ini memanfaatkan fitur native Tauri v2 (**`tauri-plugin-updater`** + **`tauri-plugin-process`**) dengan distribusi file manifest statis **`latest.json`** melalui **GitHub Releases** — tanpa memerlukan server backend khusus, dengan verifikasi tanda tangan kriptografi **Ed25519** secara wajib.

Tujuan utamanya: pengguna selalu mendapatkan perbaikan bug, peningkatan keamanan, dan fitur baru Darkdev Assistant (termasuk Darkdev Studio & AI Agent) secara aman, ringan, dan tidak mengganggu sesi kerja yang sedang berjalan.

---

## 2. Latar Belakang & Masalah

Kondisi saat ini pada Darkdev Assistant (`v0.1.0`):

- Belum ada mekanisme deteksi versi terbaru di dalam aplikasi maupun di System Tray.
- Pipeline CI saat ini baru mencakup build terpisah ([build-windows.yml](../.github/workflows/build-windows.yml) dan [build-linux.yml](../.github/workflows/build-linux.yml)), belum mencakup rilis macOS, penandatanganan artefak updater, maupun publikasi `latest.json`.
- Pengguna harus memantau repositori GitHub secara manual, mengunduh installer baru, atau menarik kode (`git pull`) dan membangun ulang secara manual.
- Risiko pengguna tertahan di versi lama yang masih memiliki bug (misalnya bug integrasi `agy`, sandbox, atau UI Studio).

---

## 3. Tujuan & Non-Tujuan

### 3.1 Tujuan

1. **Pengecekan Otomatis & Manual:** Cek pembaruan secara otomatis di latar belakang (tertunda setelah startup, maks. 1x per 24 jam) serta tombol manual **Cek Pembaruan** dari System Tray dan Darkdev Studio.
2. **Keamanan Terverifikasi:** Setiap paket pembaruan wajib lolos verifikasi tanda tangan kriptografi **Ed25519** (bawaan Tauri Updater) melalui HTTPS sebelum dipasang.
3. **Aman Terhadap Pekerjaan Pengguna:** Aplikasi **tidak pernah** melakukan force-restart saat AI Agent sedang berjalan atau saat masih ada tab editor Darkdev Studio yang belum disimpan (*dirty tabs*).
4. **Pengalaman Transparan & Ringan:** Menampilkan versi baru, ringkasan release notes, progress unduhan (`%` & ukuran), opsi **Nanti** / **Lewati Versi Ini**, dan mematuhi target performa (CPU idle < 2%, RAM overhead minimal).
5. **Lintas Platform & Zero Custom Server:** Mendukung macOS (`aarch64`/`x86_64`), Windows (`x64`), dan Linux (`AppImage`) menggunakan GitHub Releases statis.
6. **Graceful Degradation:** Tetap aman saat offline, terkena timeout jaringan, atau berjalan di mode development (`npm run tauri dev`).

### 3.2 Non-Tujuan (MVP)

- Server backend updater khusus atau database analitik adopsi versi.
- Pembaruan parsial (*binary diff / delta patching*) buatan sendiri.
- Auto-restart paksa (*forced silent update*) tanpa persetujuan pengguna.
- Rollback otomatis ke versi sebelumnya secara in-app (dapat dilakukan manual via halaman GitHub Releases).
- Manajemen multi-channel kompleks (`nightly`/`canary`) di MVP — cukup `stable` terlebih dahulu, dengan struktur config yang siap diperluas ke `beta`.
- Update otomatis dependensi eksternal seperti CLI `agy` atau Ollama (di luar cakupan binary Darkdev Assistant).

---

## 4. Persona & Use Case

### Persona
- **Developer harian** yang menjalankan Darkdev Assistant sepanjang hari di background bersama IDE/terminal dan ingin update tanpa repot rebuild.
- **Pengguna non-teknis / end-user** yang menginstal Darkdev dari installer (`.dmg`/`.exe`/`.AppImage`) dan mengharapkan tombol "Update & Restart" satu klik.

### Use Case Utama

| ID | Skenario | Hasil yang Diharapkan |
| :--- | :--- | :--- |
| UC-1 | Pengguna membuka aplikasi; versi `v0.2.0` tersedia di GitHub Releases. | 15 detik setelah startup, pengecekan background selesai; muncul badge update di Studio & notifikasi ringan di Tray/Pet (menghormati Silent Mode). |
| UC-2 | Pengguna klik **Cek Pembaruan...** dari System Tray saat sudah di versi terbaru. | Menampilkan feedback singkat: *"Darkdev Assistant sudah versi terbaru (v0.1.0)"*. |
| UC-3 | Pengguna klik **Unduh & Pasang** di modal pembaruan. | Progress bar menampilkan `%` & MB terunduh secara real-time; setelah verifikasi signature sukses, muncul tombol **Restart Sekarang**. |
| UC-4 | Pengguna klik **Restart Sekarang** saat AI Agent masih aktif atau ada file belum disimpan di Studio. | Muncul konfirmasi pengaman (*Safety Guard*) agar pengguna menyimpan file / menunggu Agent selesai sebelum restart. |
| UC-5 | Pengguna belum ingin update ke `v0.2.0` dan memilih **Lewati Versi Ini**. | `v0.2.0` disimpan di `skippedVersion`; auto-check tidak lagi mengingatkan versi tersebut hingga `v0.2.1` atau cek manual. |
| UC-6 | Perangkat offline atau GitHub tidak dapat dijangkau saat auto-check. | Gagal secara senyap (log internal saja, tanpa popup error mengganggu). Jika dipicu manual, tampilkan pesan error ramah + tombol **Coba Lagi**. |
| UC-7 | Developer menjalankan `npm run tauri dev`. | Auto-check dilewati secara default (atau menampilkan status *"Mode Development — cek manual dinonaktifkan/simulasi"*) agar tidak mengganggu alur dev. |

---

## 5. Arsitektur & Alur Update

### 5.1 Prinsip Desain
Mengikuti prinsip arsitektur proyek dan **Ponytail Mode**:
- **Native Tauri Plugin First:** Gunakan `tauri-plugin-updater` dan `tauri-plugin-process` untuk mekanisme HTTP fetch, verifikasi Ed25519, ekstraksi, dan restart aplikasi. Jangan membangun downloader/installer kustom.
- **Rust sebagai Pemilik State:** Semua pemanggilan updater, manajemen state (`UpdaterState`), dan persistensi preferensi berada di `src-tauri/src/updater.rs`.
- **Frontend Hanya Menampilkan UI:** Baik jendela `main` (Pet/Tray) maupun `studio` (Darkdev Studio) berkomunikasi via Tauri IPC commands dan mendengarkan event status.

### 5.2 Diagram Alur

```mermaid
flowchart TD
    A["App Startup / Manual Trigger"] --> B{"Mode Dev atau<br/>Auto-Check Off?"}
    B -- "Ya (Auto)" --> Z["Selesai (Idle)"]
    B -- "Tidak" --> C["Fetch latest.json via HTTPS<br/>(Timeout 15s)"]
    C --> D{"Versi Baru > Current<br/>& != skippedVersion?"}
    D -- "Tidak" --> E["Status: up_to_date"]
    D -- "Ya" --> F["Status: available<br/>(Tampilkan versi & release notes)"]
    F --> G{"Aksi Pengguna"}
    G -- "Lewati Versi" --> H["Simpan skippedVersion"]
    G -- "Nanti" --> Z
    G -- "Unduh & Pasang" --> I["Download + Emit Progress<br/>+ Verifikasi Signature Ed25519"]
    I --> J{"Verifikasi Valid?"}
    J -- "Gagal" --> K["Status: error<br/>(Tolak instalasi)"]
    J -- "Valid" --> L["Status: ready_to_restart"]
    L --> M{"Pre-Restart Safety Guard<br/>(Agent aktif / Tab dirty?)"}
    M -- "Ada Peringatan" --> N["Konfirmasi Pengguna"]
    M -- "Aman" --> O["tauri-plugin-process::restart()"]
    N -- "Lanjutkan" --> O
    N -- "Tunda" --> L
```

### 5.3 Sumber Manifest (`latest.json`)

Endpoint statis di GitHub Releases:
```text
https://github.com/GilangMF11/darkdev-assistant/releases/latest/download/latest.json
```

Contoh format standar Tauri v2 `latest.json`:
```json
{
  "version": "0.2.0",
  "notes": "- Integrasi Antigravity (agy) streaming & resume\n- Perbaikan perintah lokal OS di Studio\n- Clipboard History dengan filter privasi",
  "pub_date": "2026-12-10T08:00:00Z",
  "platforms": {
    "darwin-aarch64": {
      "signature": "<ed25519-signature>",
      "url": "https://github.com/GilangMF11/darkdev-assistant/releases/download/v0.2.0/Darkdev.Assistant_aarch64.app.tar.gz"
    },
    "darwin-x86_64": {
      "signature": "<ed25519-signature>",
      "url": "https://github.com/GilangMF11/darkdev-assistant/releases/download/v0.2.0/Darkdev.Assistant_x64.app.tar.gz"
    },
    "windows-x86_64": {
      "signature": "<ed25519-signature>",
      "url": "https://github.com/GilangMF11/darkdev-assistant/releases/download/v0.2.0/Darkdev.Assistant_0.2.0_x64-setup.exe"
    },
    "linux-x86_64": {
      "signature": "<ed25519-signature>",
      "url": "https://github.com/GilangMF11/darkdev-assistant/releases/download/v0.2.0/darkdev-assistant_0.2.0_amd64.AppImage"
    }
  }
}
```

---

## 6. Spesifikasi Fungsional & UI/UX

### 6.1 State Machine Updater

| State | Deskripsi | Aksi yang Tersedia |
| :--- | :--- | :--- |
| `idle` | Belum ada pengecekan atau dibatalkan | `Cek Pembaruan` |
| `checking` | Sedang mengambil `latest.json` | — (spinner ringan) |
| `up_to_date` | Versi terpasang sudah terbaru | `Cek Lagi` |
| `available` | Ditemukan versi lebih baru (`version`, `notes`, `pubDate`) | `Unduh & Pasang`, `Nanti`, `Lewati Versi Ini` |
| `downloading` | Mengunduh & memverifikasi artefak (`downloadedBytes`, `totalBytes`, `percent`) | — (progress bar non-blocking) |
| `ready_to_restart` | Paket terverifikasi & siap diterapkan | `Restart Sekarang`, `Nanti` |
| `error` | Gagal cek/unduh/verifikasi (`message`, `recoverable`) | `Coba Lagi`, `Buka GitHub Releases` |

### 6.2 Titik Masuk UI (Entry Points)

1. **System Tray Menu (`src-tauri/src/tray.rs`):**
   - Item menu baru: **`Cek Pembaruan...`** (saat idle/up-to-date) yang berubah label menjadi **`Update Tersedia (vX.Y.Z)`** saat ada versi baru.
   - Klik item tersebut membuka modal pembaruan di Darkdev Studio (atau memunculkan notifikasi ringkas jika Studio tertutup).
2. **Darkdev Studio Header (`src/studio.html` & `src/studio.ts`):**
   - Pill/badge kecil non-intrusive **`Update vX.Y.Z`** di top bar hanya muncul ketika state `available` atau `ready_to_restart`.
   - Klik badge membuka **Modal System Update** yang menampilkan:
     - Versi saat ini vs versi terbaru (`v0.1.0 → v0.2.0`) + tanggal rilis.
     - Release notes (dirender dengan `markdownPreview.ts` yang sudah ada).
     - Progress bar unduhan & indikator verifikasi.
     - Tombol aksi sesuai state + tautan *"Lihat di GitHub Releases"*.
3. **Settings Panel:**
   - Toggle **`Cek pembaruan otomatis`** (default: `true`).
   - Info versi terpasang & waktu pengecekan terakhir + tombol **`Cek Sekarang`**.
4. **Pet Character Feedback (Opsional & Ringan):**
   - Saat auto-check menemukan versi baru, pet dapat menampilkan bubble singkat satu kali: *"Ada update Darkdev v0.2.0! Cek di Tray atau Studio."* — **tidak** memutar suara jika Silent Mode aktif.

### 6.3 Pre-Restart Safety Guard

Sebelum memanggil `updater_restart_app`:
1. Backend memeriksa apakah ada sesi AI Agent yang masih berjalan (`agent.is_running()`) atau proses child CLI (`active_child_pid.is_some()`).
2. Frontend Darkdev Studio memeriksa apakah ada tab editor dengan perubahan belum disimpan (`dirtyTabs.length > 0`).
3. Jika salah satu kondisi benar, modal menampilkan peringatan spesifik:
   - *"AI Agent masih menjalankan tugas. Hentikan Agent atau tunggu selesai sebelum restart?"*
   - *"Ada N file belum disimpan di Darkdev Studio. Simpan dulu sebelum restart."*
4. Pengguna tetap memegang kendali penuh: **Simpan & Restart**, **Tunggu/Nanti**, atau **Paksa Restart**.

### 6.4 Pengaturan Persisten (`settings.json`)

Penambahan field pada `PetSettings` di [state.rs](../src-tauri/src/state.rs) dengan `#[serde(default)]` agar backward-compatible:

```json
{
  "autoCheckUpdates": true,
  "skippedVersion": null,
  "lastUpdateCheckAt": "2026-12-03T08:30:00Z"
}
```

---

## 7. Kontrak IPC (Tauri Commands & Events)

### 7.1 Tauri Commands (`src-tauri/src/updater.rs` → didaftarkan di `lib.rs`)

| Command | Parameter | Return | Deskripsi |
| :--- | :--- | :--- | :--- |
| `updater_get_status` | — | `UpdaterStatusSnapshot` | Mengembalikan versi aplikasi saat ini, state updater, info versi baru, dan progress terakhir. |
| `updater_check` | `manual: bool` | `Result<UpdaterStatusSnapshot, String>` | Memeriksa `latest.json`. Jika `manual = false`, menghormati `autoCheckUpdates`, cooldown 24 jam, dan `skippedVersion`. |
| `updater_download_and_install` | — | `Result<(), String>` | Mengunduh paket, memverifikasi signature Ed25519, memancarkan progress, lalu menginstal paket (siap restart). |
| `updater_skip_version` | `version: String` | `Result<(), String>` | Menyimpan versi ke `settings.skippedVersion` dan mengembalikan state ke `idle`. |
| `updater_restart_app` | `force: bool` | `Result<(), String>` | Memvalidasi Safety Guard (kecuali `force = true`), menutup server/child process secara bersih, lalu memanggil `app.restart()`. |

### 7.2 Tauri Events

- **`darkdev://updater-status`** — dipancarkan setiap transisi state:
  ```json
  {
    "state": "available",
    "currentVersion": "0.1.0",
    "latestVersion": "0.2.0",
    "notes": "- Ringkasan perubahan...",
    "pubDate": "2026-12-10T08:00:00Z",
    "error": null
  }
  ```
- **`darkdev://updater-progress`** — dipancarkan selama state `downloading` (di-throttle maks. tiap 150ms agar tidak membanjiri IPC):
  ```json
  {
    "downloadedBytes": 5242880,
    "totalBytes": 15728640,
    "percent": 33
  }
  ```

---

## 8. Keamanan & Integritas

1. **Verifikasi Signature Wajib (Ed25519):**
   - Keypair dibuat sekali dengan `npx tauri signer generate -w ~/.tauri/darkdev-assistant.key`.
   - **Public key** ditanam di `src-tauri/tauri.conf.json` (`plugins.updater.pubkey`).
   - **Private key** dan **password** **DILARANG** di-commit ke repositori; hanya disimpan di GitHub Actions Secrets (`TAURI_SIGNING_PRIVATE_KEY` & `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`).
2. **Transport Aman:** Endpoint `latest.json` dan URL binary wajib **HTTPS**.
3. **Capabilities Minimal:** Tambahkan permission `updater:default` dan `process:allow-restart` secara eksplisit di [default.json](../src-tauri/capabilities/default.json) sesuai cakupan jendela yang membutuhkan.
4. **Privasi:** Proses cek update **tidak** mengirimkan telemetry, ID perangkat, API key, atau data workspace pengguna; hanya HTTP `GET` biasa ke manifest statis GitHub Releases.

---

## 9. Konfigurasi & Pipeline Rilis CI/CD

### 9.1 Perubahan Konfigurasi Proyek
- **`src-tauri/Cargo.toml`**: tambah `tauri-plugin-updater = "2"` dan `tauri-plugin-process = "2"`.
- **`src-tauri/tauri.conf.json`**:
  - Aktifkan `"bundle": { "createUpdaterArtifacts": true }`.
  - Tambahkan blok `"plugins": { "updater": { "pubkey": "<PUBLIC_KEY>", "endpoints": ["https://github.com/GilangMF11/darkdev-assistant/releases/latest/download/latest.json"] } }`.
- **Sinkronisasi Versi:** Setiap rilis wajib menyamakan versi pada 3 file:
  1. [package.json](../package.json)
  2. [src-tauri/Cargo.toml](../src-tauri/Cargo.toml)
  3. [src-tauri/tauri.conf.json](../src-tauri/tauri.conf.json)

### 9.2 Workflow Rilis (`.github/workflows/release.yml`)
- **Trigger:** Push git tag berformat `v*.*.*` (misalnya `v0.2.0`) atau `workflow_dispatch`.
- **Build Matrix:**
  - `macos-latest` (`aarch64-apple-darwin` & `x86_64-apple-darwin`)
  - `windows-latest` (`x86_64-pc-windows-msvc`, NSIS installer)
  - `ubuntu-22.04` (`x86_64-unknown-linux-gnu`, AppImage)
- **Aksi:** Menggunakan `tauri-apps/tauri-action` untuk membangun binary, menandatangani artefak updater dengan `TAURI_SIGNING_PRIVATE_KEY`, membuat Draft/Published GitHub Release, dan mengunggah `latest.json` secara otomatis.

---

## 10. Kompatibilitas Lintas Platform & Batasan

| Platform | Format Artefak Updater | Catatan Penting |
| :--- | :--- | :--- |
| **macOS** | `.app.tar.gz` + `.sig` | Penggantian bundle aplikasi dilakukan di lokasi `.app` saat ini lalu restart. Untuk distribusi publik tanpa peringatan Gatekeeper, disarankan signing & notarization Apple Developer (opsional di fase awal; tanpa itu pengguna pertama kali tetap perlu izin Gatekeeper). |
| **Windows** | `*-setup.exe` (NSIS) + `.sig` | Pada Windows, installer NSIS menutup aplikasi secara otomatis saat proses instalasi dimulai — oleh karena itu **Pre-Restart Safety Guard** harus dijalankan **sebelum** memulai instalasi pada Windows (`beforeInstall`), bukan hanya sebelum restart! |
| **Linux** | `.AppImage` + `.sig` | Auto-update native Tauri didukung pada distribusi **AppImage** (bukan `.deb`/`.rpm` yang dikelola package manager OS). Untuk instalasi non-AppImage, tampilkan tombol *"Buka Halaman Rilis"*. |
| **Dev Mode** | — | Saat `cfg!(debug_assertions)`, auto-check saat startup dilewati agar tidak mengganggu pengembangan lokal. |

---

## 11. Target Performa & Reliabilitas

- **Startup Impact:** Auto-check dijadwalkan **15 detik setelah startup** pada task async terpisah (`tokio::spawn`), tidak memblokir render jendela pet maupun Studio.
- **Frekuensi:** Cooldown minimal **24 jam** untuk pengecekan otomatis (berdasarkan `lastUpdateCheckAt`).
- **Timeout Jaringan:** Maksimal **15 detik** untuk fetch `latest.json`.
- **Idle Overhead:** 0% CPU saat tidak sedang memeriksa/mengunduh; tidak ada polling timer agresif.
- **Graceful Shutdown:** Sebelum `app.restart()`, hentikan child process aktif (terminal/agent) dan flush pengaturan agar tidak ada file korup.

---

## 12. Milestone Implementasi & Definition of Done (DoD)

### Fase 1: Fondasi Plugin & Backend Rust
- [x] Generate Ed25519 keypair (tersimpan lokal di `~/.tauri/darkdev-assistant.key`; tinggal unggah isi private key ke GitHub Actions Secret `TAURI_SIGNING_PRIVATE_KEY`).
- [x] Tambahkan `tauri-plugin-updater`, `tauri-plugin-process`, konfigurasi `tauri.conf.json`, dan permissions di `capabilities/default.json`.
- [x] Buat modul `src-tauri/src/updater.rs` (state machine, commands, throttled progress emitter, cooldown 24 jam, `skippedVersion`, dan unit test).
- [x] Tambah field konfigurasi updater pada `PetSettings` di `src-tauri/src/state.rs`.

### Fase 2: UI Tray, Studio Modal & Safety Guard
- [x] Tambah item menu **Cek Pembaruan... / Update Tersedia** di System Tray.
- [x] Tambah badge update non-intrusive & **Modal System Update** di Darkdev Studio (release notes Markdown, progress bar, skip version, retry, fallback link GitHub).
- [x] Implementasikan **Pre-Restart / Pre-Install Safety Guard** (cek AI Agent aktif + tab editor belum disimpan).
- [x] Tambah toggle auto-check & tombol cek manual di Settings.

### Fase 3: CI/CD Release Pipeline & Verifikasi End-to-End
- [x] Buat `.github/workflows/release.yml` untuk macOS, Windows, dan Linux yang menghasilkan `latest.json` + `.sig` (dilengkapi validasi sinkronisasi versi 3 file).
- [ ] Uji end-to-end dengan rilis test (`v0.1.0` → `v0.1.1`) setelah `TAURI_SIGNING_PRIVATE_KEY` dipasang di GitHub Secrets:
  - Cek manual & otomatis.
  - Verifikasi signature gagal (simulasi file diubah) → instalasi ditolak.
  - Kondisi offline → gagal senyap saat auto-check, pesan ramah saat manual.
  - Safety Guard saat tab dirty & saat AI Agent aktif.
  - `cargo test` dan `npm run build` lulus tanpa error/warning.

---

## 13. Risiko & Mitigasi

| Risiko | Dampak | Mitigasi |
| :--- | :--- | :--- |
| Private key signing hilang atau bocor | Tidak bisa merilis update valid / potensi supply-chain attack | Simpan backup terenkripsi offline; rotasi keypair segera jika bocor; jangan pernah commit ke git. |
| Restart memutus tugas AI Agent / hilangkan editan belum disimpan | Kehilangan pekerjaan pengguna | Terapkan **Pre-Restart / Pre-Install Safety Guard** wajib sebelum instalasi (Windows) dan sebelum restart (macOS/Linux). |
| Pengguna macOS terkena Gatekeeper pada build unsigned | Aplikasi gagal dibuka ulang setelah update | Dokumentasikan syarat signing/notarization Apple untuk rilis publik; sediakan tautan fallback GitHub Releases. |
| Versi `package.json`, `Cargo.toml`, dan `tauri.conf.json` tidak sinkron | Manifest `latest.json` tidak cocok dengan versi binary | Tambahkan pengecekan sinkronisasi versi di workflow CI `release.yml` sebelum build. |
| Kegagalan jaringan di tengah download | File unduhan tidak lengkap | `tauri-plugin-updater` mengunduh ke lokasi sementara dan memverifikasi signature penuh sebelum mengganti binary aktif. |
