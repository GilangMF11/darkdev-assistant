# Aturan Coding & Standar Lintas Platform — Darkdev Assistant

Dokumen ini menetapkan aturan penulisan kode untuk backend Rust, frontend TypeScript, serta penanganan khusus sistem operasi macOS dan Windows.

---

## 1. Aturan Backend Rust (`src-tauri/`)

1. **Dilarang Panic di Jalur Produksi:**
   * Hindari `.unwrap()` dan `.expect()` pada kode runtime (server, audio, IPC, file I/O). Gunakan propagasi `Result<T, E>` atau fallback yang aman.
   * Konversi error Tauri command ke tipe error yang serializable (`String` atau enum custom dengan `serde::Serialize`).
2. **Non-Blocking Async:**
   * Jangan pernah menjalankan operasi blocking (I/O berat, pemrosesan DSP audio, rekaman mikrofon) di thread utama Tauri atau langsung di worker async Tokio tanpa `tokio::task::spawn_blocking` atau dedicated OS thread (khususnya untuk `cpal`/`rodio` yang tidak `Send`).
3. **Konfigurasi Port & Resource:**
   * Port default local server adalah `49152` (bisa dioverride via config/env). Jika port sedang dipakai, tangani error secara graceful dan log pesan yang jelas.
   * Pastikan semua server lokal hanya *bind* ke `127.0.0.1` (loopback), **bukan** `0.0.0.0`, demi keamanan.
4. **Kualitas Kode & Formatting:**
   * Jalankan `cargo fmt` dan `cargo clippy` sebelum menyelesaikan setiap fase.
   * Pisahkan logika domain (state machine, DSP audio, parser hook) dari wrapper `#[tauri::command]` agar mudah diuji dengan unit test (`cargo test`).

---

## 2. Aturan Frontend (`src/`)

1. **TypeScript Ketat (`strict: true`):**
   * Definisikan interface/type bersama untuk seluruh payload Tauri Event dan Command (misal di `src/types.ts`).
   * Hindari penggunaan `any`.
2. **Efisiensi Rendering Canvas:**
   * Gunakan `requestAnimationFrame` dengan perhitungan `deltaTime` agar kecepatan animasi konsisten di monitor 60Hz, 120Hz (ProMotion), maupun 144Hz.
   * Hentikan atau perlambat redraw ketika animasi tidak berubah (khususnya saat `SLEEP`).
   * Preload semua *sprite sheet* sebelum loop animasi dimulai.
3. **UI Dark Cyber (Tailwind CSS):**
   * Pastikan `html`, `body`, dan container utama memiliki `background: transparent` dan `user-select: none` agar tidak ada latar belakang solid atau seleksi teks yang mengganggu.
   * *Chat bubble* dan *Quick Prompt* menggunakan palet gelap transparan (*glassmorphism* gelap) dengan aksen **cyan menyala** sesuai identitas visual Darkdev.
   * Komponen UI melayang tidak boleh memblokir *click-through* saat sedang tersembunyi.

---

## 3. Aturan Khusus Lintas OS (Cross-Platform)

Gunakan `#[cfg(target_os = "macos")]` dan `#[cfg(target_os = "windows")]` untuk kode spesifik OS, dan dokumentasikan setiap perbedaan perilaku.

### macOS
* **Izin Mikrofon:** Wajib menyertakan key `NSMicrophoneUsageDescription` di `src-tauri/Info.plist` dengan penjelasan yang jelas untuk pengguna.
* **Fullscreen Overlay:** Atur *window level* menggunakan AppKit (`NSWindow` collection behavior / level) agar Darkdev tetap dapat tampil di atas aplikasi yang berjalan dalam mode *macOS Fullscreen* dan lintas *Spaces*.
* **Retina / Logical Pixels:** Semua kalkulasi posisi jendela dan hit-testing kursor harus memperhitungkan `devicePixelRatio` / *logical pixels* agar drag-and-drop dan *click-through* akurat di layar Retina.
* **Transparansi macOS:** Aktifkan `macOSPrivateApi: true` di `tauri.conf.json` jika dibutuhkan Tauri v2 untuk jendela transparan tanpa bayangan jendela standar (`shadow: false`).

### Windows
* **DPI Scaling & Physical Pixels:** Tangani *physical pixels* dan perubahan DPI antar monitor (multi-monitor dengan scaling berbeda seperti 100% dan 150%).
* **Taskbar & System Tray:** Sembunyikan ikon aplikasi dari Windows Taskbar (`skipTaskbar: true`) dan letakkan kontrol aplikasi (ganti mode, pengaturan, keluar) di **System Tray**.
* **Always-on-Top & Click-Through:** Pastikan `set_ignore_cursor_events(true)` meneruskan klik secara presisi tanpa mengambil fokus jendela aktif milik pengguna.

---

## 4. Aturan Verifikasi & Kebersihan Proyek

* **Tidak Ada Secret Hardcoded:** API key (Gemini/Whisper/TTS) tidak boleh di-hardcode di kode sumber. Gunakan environment variable atau penyimpanan konfigurasi lokal yang aman (diabaikan oleh `.gitignore`).
* **Verifikasi Per Fase:** Setiap perubahan pada backend wajib lulus `cargo check` / `cargo test`, dan frontend wajib lulus build TypeScript tanpa error sebelum lanjut ke tugas berikutnya.
