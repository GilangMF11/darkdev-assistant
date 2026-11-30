# Product Requirements Document (PRD): Darkdev Assistant

**Versi:** 1.0.0  
**Nama Proyek:** Darkdev Assistant  
**Target Platform:** macOS & Windows  
**Bahasa Pemrograman Utama:** Rust (Tauri v2)  
**Integrasi Utama:** Antigravity Agent  

---

## 1. Ringkasan Eksekutif
**Darkdev Assistant** adalah aplikasi *desktop pet* interaktif berbasis AI berbentuk karakter kucing *cyber-developer* bernama **Darkdev**. Aplikasi ini dirancang agar berjalan ringan di latar belakang (menggunakan Rust), melayang secara transparan di atas layar desktop, serta terhubung langsung dengan siklus kerja **Antigravity**. 

Darkdev tidak hanya menjadi pendamping visual yang bereaksi saat Antigravity sedang bekerja, tetapi juga memungkinkan pengguna berinteraksi dua arah menggunakan **teks** dan **suara** dengan karakter vokal kucing yang lucu dan ekspresif.

---

## 2. Tujuan Proyek
1. **Visualisasi Status Agen:** Memberikan umpan balik visual secara *real-time* saat Antigravity sedang *idle*, memproses kode/tugas, berbicara, atau membutuhkan persetujuan pengguna.
2. **Interaksi Natural & Menyenangkan:** Menyediakan antarmuka *voice* dan *text* yang cepat diakses langsung dari desktop tanpa harus berpindah jendela.
3. **Performa Ringan & Lintas Platform:** Memanfaatkan efisiensi memori Rust agar aplikasi tetap hemat RAM dan berjalan mulus di macOS maupun Windows.

---

## 3. Desain Karakter & Mode Animasi (State Machine)

**Identitas Visual Darkdev:** Kucing hitam bertema *dark developer* yang mengenakan *hoodie* gelap dengan logo sirkuit *cyan* menyala, monokel HUD holografis, *headset* mikrofon, dan *keyboard* virtual holografis.

Karakter menggunakan sistem *sprite sheet* dengan 5 status utama:

| State / Mode | Pemicu (Trigger) | Visual & Animasi |
| :--- | :--- | :--- |
| **`IDLE`** | Antigravity *standby* / tidak ada tugas aktif. | Mengambang santai, ekor bergoyang perlahan, mata berkedip natural, partikel biner mini melayang pelan. |
| **`WORKING`** | Antigravity sedang mengeksekusi *prompt*, menulis kode, atau menjalankan *tool*. | Mengetik cepat di *keyboard* holografis, lensa monokel *scrolling* data *cyan*, ekspresi fokus. |
| **`TALKING`** | Asisten sedang memutar respons suara (TTS) ke pengguna. | Mulut bergerak mengikuti amplitudo suara (*lip-sync* sederhana), muncul gelombang suara holografis di sekitar *headset*, gestur tangan/telinga ekspresif. |
| **`SLEEP`** | Asisten dinonaktifkan sementara atau *idle* terlalu lama (misal > 15 menit). | Meringkuk santai dengan efek napas pelan, *keyboard* meredup, muncul teks digital `"Zzz..."`. |
| **`DRAGGING`** | Pengguna mengklik dan menyeret (drag) karakter di layar. | Animasi pasrah/kaget dengan kaki sedikit berayun hingga dilepaskan (*drop*). |

---

## 4. Fitur Utama (Functional Requirements)

### 4.1. Jendela Desktop Pet & Fisika Layar
* **Frameless & Transparent:** Jendela aplikasi tidak memiliki *title bar*, *border*, atau latar belakang solid.
* **Always-on-Top:** Karakter selalu berada di lapisan paling atas layar.
* **Click-Through:** Area transparan di sekitar kucing harus meneruskan klik mouse ke aplikasi di belakangnya (`set_ignore_cursor_events`), sementara area tubuh kucing tetap merespons klik.
* **Drag & Drop:** Pengguna dapat memindahkan posisi Darkdev ke sudut layar mana saja.
* **Autonomous Movement (Opsional/Toggle):** Saat mode `IDLE`, Darkdev sesekali berjalan atau melayang pelan di sepanjang tepi bawah layar.

### 4.2. Integrasi dengan Antigravity
* **Local Event Server (Rust):** Aplikasi menjalankan server HTTP/WebSocket lokal (misalnya `localhost:49152` via `axum` atau `tokio-tungstenite`).
* **Antigravity Hooks / MCP:** 
  * Saat Antigravity mulai bekerja -> kirim sinyal `state: "working"`.
  * Saat Antigravity selesai / menunggu input -> kirim sinyal `state: "idle"` atau `state: "talking"`.
  * Mendukung registrasi sebagai **MCP (Model Context Protocol) Server** agar agen dapat memicu ekspresi atau pesan notifikasi tertentu pada Darkdev.

### 4.3. Interaksi Teks (Chat Bubble)
* **Quick Prompt:** Klik dua kali pada Darkdev atau tekan *Global Hotkey* (contoh: `Cmd/Ctrl + Shift + D`) untuk memunculkan *input box* melayang bergaya *dark cyber*.
* **Response Bubble:** Jawaban teks singkat dari Antigravity ditampilkan dalam gelembung dialog (*speech bubble*) di atas kepala Darkdev.

### 4.4. Interaksi Suara & Modulasi Suara Kucing
* **Input Suara (STT):**
  * Menangkap audio mikrofon lintas platform menggunakan crate `cpal`.
  * Menggunakan *Voice Activity Detection* (VAD) atau tombol *Push-to-Talk*.
  * Transkripsi suara ke teks via API (Gemini/Whisper) atau lokal (`whisper-rs`).
* **Output Suara Lucu (Cute Cat TTS Pipeline):**
  * Menerima audio dasar dari API TTS / model suara ekspresif.
  * **Real-time Audio DSP di Rust:** Memodifikasi audio sebelum diputar menggunakan `rodio` + pemrosesan *pitch/formant*:
    * *Pitch Shift:* +15% hingga +25% (menghasilkan nada imut dan kecil).
    * *Speed:* 1.05x – 1.1x (terkesan lincah).
    * *Sound Effect Overlay:* Sisipan acak efek suara lembut (`mew`, `purr`) di awal atau akhir kalimat tertentu.
  * **Audio-Reactive Animation:** Membaca level amplitudo audio secara *real-time* untuk menggerakkan animasi mulut pada mode `TALKING`.

### 4.5. Kesadaran Aktivitas & Reaksi Status Agent
* **Activity Awareness:** Selain `WORKING`/`IDLE`, Darkdev menampilkan aktivitas granular dari Antigravity (mis. "Mengedit `main.ts`", "Menjalankan: `npm test`") pada indikator aktivitas di bawah karakter. Dikirim via `POST /event/activity`, hook `PreToolUse`, atau MCP `darkdev_activity`.
* **Attention Alert:** Saat agent membutuhkan perhatian pengguna (menunggu persetujuan / tool berisiko), Darkdev menampilkan bubble peringatan bernada amber + SFX. Dikirim via `POST /event/attention`, MCP `darkdev_attention`, atau hook manual.
* **Result Reactions:** Akhir sesi tugas menghasilkan reaksi berbeda: sukses → bubble hijau + notifikasi `finish.wav`; gagal → bubble merah + `purr` beserta ringkasan error. Dikirim via `POST /event/result`, MCP `darkdev_agent_result`, atau hook `Stop`/`PostToolUse` yang membaca `error`/`terminationReason`.

### 4.6. Silent Mode & Notifikasi Penyelesaian
* **Silent Mode:** Toggle global (System Tray & context menu) yang membungkam seluruh TTS dan SFX otomatis (`mew`, `purr`, alert perhatian). Bubble visual tetap tampil. Status dipersist di `<app_config_dir>/settings.json`.
* **Finish Notification:** Ketika tugas berhasil diselesaikan (`status: "success"`), Darkdev selalu memutar `assets/sfx/finish.wav` — termasuk saat Silent Mode aktif — sebagai penanda bahwa pekerjaan sudah selesai.
* **Pengecualian:** Aksi eksplisit pengguna "Test Cat Voice" tetap bersuara meskipun Silent Mode aktif.

---

## 5. Arsitektur Teknis & Tech Stack

Pendekatan yang dipilih adalah **Tauri v2 (Rust Backend + Lightweight Web/Canvas Frontend)** untuk keseimbangan terbaik antara efisiensi RAM dan kemudahan animasi 2D.

### Backend (Rust)
* **Framework:** `tauri` (v2)
* **Async Runtime & Local Server:** `tokio`, `axum` (untuk menerima *event* dari Antigravity)
* **Audio Capture & Playback:** `cpal` (mic), `rodio` (speaker), `reqwest` (API calls)
* **Global Shortcut:** `tauri-plugin-global-shortcut`
* **Serialization:** `serde`, `serde_json`

### Frontend (UI & Animasi)
* **Engine Rendering:** HTML5 `<canvas>` / CSS Sprite Animation (TypeScript/Vanilla JS atau Svelte/React ringan)
* **Styling:** Tailwind CSS (untuk *chat bubble* dan menu pengaturan transparan)

---

## 6. Struktur Folder Proyek yang Disarankan

```text
darkdev-assistant/
├── PRD_Darkdev_Assistant.md     # Dokumen PRD ini
├── assets/
│   ├── sprites/                 # Sprite sheet PNG transparan (idle, work, talk, sleep)
│   └── sfx/                     # Efek suara kucing (mew.wav, purr.wav)
├── src/                         # Frontend (Canvas Animator & Chat Bubble UI)
│   ├── index.html
│   ├── main.ts                  # Loop animasi & listener event Tauri
│   ├── petPhysics.ts            # Logika gerak & drag-and-drop
│   └── styles.css
└── src-tauri/                   # Backend Rust
    ├── Cargo.toml               # Daftar dependencies Rust
    ├── tauri.conf.json          # Konfigurasi jendela transparan & always-on-top
    └── src/
        ├── main.rs              # Entry point Tauri
        ├── server.rs            # Local HTTP/WS server untuk hook Antigravity
        ├── audio/
        │   ├── mod.rs
        │   ├── mic.rs           # Rekam suara (cpal + VAD)
        │   └── voice_fx.rs      # Pitch shifter & playback (rodio)
        └── state.rs             # Manajemen state Darkdev (Idle/Work/Talk/Sleep)
```

---

## 7. Kebutuhan Non-Fungsional & Catatan Lintas OS

1. **Konsumsi Resource:** Target penggunaan RAM di bawah 80–120 MB saat *idle* dan penggunaan CPU < 2% saat tidak sedang memproses audio.
2. **Khusus macOS:**
   * Wajib menambahkan `NSMicrophoneUsageDescription` pada `Info.plist` untuk izin akses mikrofon.
   * Penyesuaian *window level* (AppKit) agar tetap bisa muncul di atas aplikasi *fullscreen*.
   * Menangani *logical pixels* (Retina display scaling).
3. **Khusus Windows:**
   * Menangani *physical pixels* dan DPI scaling.
   * Menyembunyikan ikon aplikasi dari *Taskbar* dan meletakkannya di *System Tray* agar rapi.

---

## 8. Roadmap Pengembangan (Milestones)

* **Fase 1: Fondasi & Jendela Transparan (MVP)**
  * Inisialisasi proyek Tauri v2 + Rust.
  * Konfigurasi jendela *frameless*, transparan, *always-on-top*, dan *click-through*.
  * Menampilkan karakter Darkdev statis dan mendukung *drag-and-drop*.
* **Fase 2: Sistem Animasi & State Machine**
  * Memotong dan mengintegrasikan *sprite sheet* (`IDLE`, `WORKING`, `TALKING`, `SLEEP`).
  * Membuat menu klik kanan (*context menu* / *system tray*) untuk tes ganti mode manual.
* **Fase 3: Integrasi Antigravity**
  * Membangun server lokal di Rust (`axum`).
  * Menghubungkan *hook* Antigravity sehingga Darkdev otomatis berubah ke mode `WORKING` saat agen berjalan.
  * Menambahkan *chat bubble* untuk interaksi teks.
* **Fase 4: Fitur Suara & Modulasi Kucing**
  * Implementasi rekam suara (*Push-to-Talk* / VAD) dan STT.
  * Implementasi TTS + *pitch shifter* Rust + *lip-sync* amplitudo untuk mode `TALKING`.
* **Fase 5: Polish & Packaging**
  * Optimasi perilaku lintas OS (macOS `.dmg`/`.app` dan Windows `.exe`/`.msi`).