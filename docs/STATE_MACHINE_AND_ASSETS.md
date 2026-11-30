# Spesifikasi Karakter, State Machine & Fisika Desktop Pet

Dokumen ini menjadi acuan tunggal untuk perilaku visual karakter **Darkdev**, transisi state, pengelolaan aset, serta fisika jendela desktop pet.

---

## 1. Identitas Visual Darkdev

* **Karakter:** Kucing hitam bertema *dark cyber-developer*.
* **Atribut Wajib:**
  * *Hoodie* gelap dengan logo sirkuit berwarna **cyan menyala**.
  * Monokel HUD holografis.
  * *Headset* mikrofon.
  * *Keyboard* virtual holografis.

---

## 2. State Machine (5 State Utama)

| State | Enum Value | Pemicu (Trigger) | Visual & Animasi |
| :--- | :--- | :--- | :--- |
| **IDLE** | `"idle"` | Default; Antigravity *standby* / tidak ada tugas aktif. | Mengambang santai, ekor bergoyang perlahan, mata berkedip natural, partikel biner mini melayang pelan. |
| **WORKING** | `"working"` | Antigravity mulai mengeksekusi *prompt*, menulis kode, atau menjalankan *tool*. | Mengetik cepat di *keyboard* holografis, lensa monokel *scrolling* data *cyan*, ekspresi fokus. |
| **TALKING** | `"talking"` | Asisten memutar respons suara (TTS) ke pengguna. | Mulut bergerak mengikuti amplitudo audio (*lip-sync*), gelombang suara holografis di sekitar *headset*, gestur tangan/telinga ekspresif. |
| **SLEEP** | `"sleep"` | Dinonaktifkan sementara oleh pengguna, atau *idle* terlalu lama (**> 15 menit**). | Meringkuk santai dengan efek napas pelan, *keyboard* meredup, muncul teks digital `"Zzz..."`. |
| **DRAGGING** | `"dragging"` | Pengguna mengklik dan menyeret karakter di layar. | Animasi pasrah/kaget dengan kaki sedikit berayun hingga dilepaskan (*drop*). |

### Aturan Transisi & Prioritas State

```mermaid
stateDiagram-v2
    [*] --> IDLE
    IDLE --> WORKING : Event Antigravity start
    IDLE --> TALKING : TTS playback start
    IDLE --> SLEEP : Idle > 15 menit / manual sleep
    IDLE --> DRAGGING : Mouse drag start

    WORKING --> IDLE : Event Antigravity done
    WORKING --> TALKING : TTS playback start
    WORKING --> DRAGGING : Mouse drag start

    TALKING --> IDLE : TTS playback end (jika agen idle)
    TALKING --> WORKING : TTS playback end (jika agen masih bekerja)
    TALKING --> DRAGGING : Mouse drag start

    SLEEP --> IDLE : Klik / Hotkey / Event Antigravity baru
    SLEEP --> WORKING : Event Antigravity start
    SLEEP --> DRAGGING : Mouse drag start

    DRAGGING --> IDLE : Mouse drop (kembalikan ke previous_state)
```

1. **Prioritas Tertinggi (`DRAGGING`):** Saat pengguna menyeret Darkdev, visual langsung beralih ke `DRAGGING` dan menyimpan `previous_state`. Saat dilepas (*drop*), kembali ke `previous_state` (kecuali jika ada event baru dari Antigravity saat sedang di-drag).
2. **Auto-Sleep Timer:** Timer 15 menit berjalan hanya saat state `IDLE`. Setiap interaksi pengguna (klik, drag, hotkey, suara) atau event Antigravity mereset timer ke 0.
3. **Manual Override (Debug/Tray):** Menu klik kanan / System Tray dapat memaksa perubahan state untuk keperluan testing (Fase 2).

---

## 3. Spesifikasi Aset (`assets/`)

### Sprite Sheet (`assets/sprites/`)
* **Format:** PNG 32-bit dengan *alpha channel* (latar belakang transparan penuh).
* **Konvensi Penamaan:**
  * `darkdev_idle.png`
  * `darkdev_working.png`
  * `darkdev_talking.png` (mendukung frame mulut tertutup, setengah terbuka, terbuka penuh untuk *lip-sync*)
  * `darkdev_sleep.png`
  * `darkdev_dragging.png`
* **Metadata Sprite:** Disarankan menyediakan file `assets/sprites/sprites.json` yang mendefinisikan `frameWidth`, `frameHeight`, `frameCount`, dan `fps` untuk setiap state agar kode frontend tidak meng-hardcode dimensi piksel.

### Efek Suara (`assets/sfx/`)
* **Format:** WAV (16-bit PCM, 44.1kHz atau 48kHz, mono/stereo ringan) agar mudah didekode cepat oleh `rodio`.
* **File Minimal:** `mew.wav`, `purr.wav`.

---

## 4. Fisika Jendela & Interaksi Layar

1. **Frameless & Transparent:**
   * `decorations: false`, `transparent: true`, `shadow: false`, `alwaysOnTop: true`, `resizable: false`.
2. **Click-Through Presisi (`set_ignore_cursor_events`):**
   * Area transparan di sekitar tubuh kucing **harus** meneruskan klik mouse ke aplikasi di belakangnya.
   * Area tubuh kucing (berdasarkan *bounding box* atau pembacaan *alpha pixel* pada canvas) serta area *chat bubble* / *quick prompt* yang sedang aktif **harus** menangkap klik (`ignore = false`).
3. **Drag & Drop:**
   * Pengguna dapat memindahkan posisi jendela Darkdev ke sudut layar mana saja.
   * Simpan posisi terakhir (koordinat X, Y) agar tidak selalu reset jika diinginkan, dan pastikan posisi tetap berada di dalam batas layar monitor aktif (*screen bounds clamping*).
4. **Autonomous Movement (Opsional / Toggle):**
   * Dapat diaktifkan/nonaktifkan dari System Tray / menu pengaturan.
   * Hanya aktif saat state `IDLE` dan *chat prompt* sedang tertutup.
   * Darkdev berjalan/melayang pelan di sepanjang tepi bawah layar tanpa keluar dari area kerja monitor (*work area*).
