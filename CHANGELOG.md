# Changelog

Semua perubahan penting pada proyek **Darkdev Assistant** didokumentasikan di berkas ini.

Format mengikuti prinsip [Keep a Changelog](https://keepachangelog.com/id-ID/1.1.0/).

---

## [Unreleased] - 2026-11-30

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
