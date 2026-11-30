# PRD: Fokus & Jadwal — Silent Hours, Pomodoro, Calendar DND

**Versi:** 1.0.0  
**Status:** Draft / Proposal  
**Tanggal:** 2026-11-30  
**Produk:** Darkdev Assistant (Tauri v2)  
**Terkait:** [INTEGRATION_SPEC.md](./INTEGRATION_SPEC.md), [ARCHITECTURE.md](./ARCHITECTURE.md), [ROADMAP.md](./ROADMAP.md)

---

## 1. Ringkasan

Fitur **Fokus & Jadwal** membuat Darkdev memahami waktu dan konteks kerja pengguna:

1. **Silent Hours** — jadwal otomatis untuk membungkam suara (dan opsional notifikasi visual) pada jam tertentu, misalnya `22:00–08:00`.
2. **Pomodoro** — sesi fokus dengan durasi kerja/istirahat, pengingat istirahat, dan statistik lokal.
3. **Calendar DND** — mendeteksi meeting dari kalender dan otomatis mengaktifkan Do Not Disturb selama meeting.

Tujuan utamanya: Darkdev tidak mengganggu saat pengguna sedang fokus, rapat, atau beristirahat, tanpa harus menekan toggle manual berulang kali.

---

## 2. Latar Belakang & Masalah

Saat ini Darkdev sudah punya:

- **Silent Mode manual** (`PetSettings.silentMode`) yang membungkam TTS/SFX otomatis, dengan pengecualian `finish.wav` saat task sukses.
- **Auto-sleep** setelah 15 menit idle.
- **System Tray & context menu** untuk toggle manual.
- **Hook Antigravity** yang mengirim status aktivitas/attention/result.

Masalah yang belum terselesaikan:

- Pengguna harus ingat menyalakan Silent Mode setiap malam atau sebelum meeting.
- Tidak ada pengingat istirahat saat sesi kerja panjang.
- Tidak ada cara otomatis mengetahui bahwa pengguna sedang meeting.
- Tidak ada riwayat fokus (berapa sesi, berapa lama).

---

## 3. Tujuan & Non-Tujuan

### 3.1 Tujuan

1. Silent Hours berjalan otomatis berdasarkan jadwal lokal, termasuk rentang lintas tengah malam.
2. Pomodoro dapat dijalankan/dihentikan dari tray/context menu, dengan pengingat istirahat yang menghormati mode senyap.
3. Calendar DND mendeteksi event yang sedang berlangsung dan membungkam Darkdev selama event (dengan buffer sebelum/sesudah).
4. Semua sumber DND dapat digabungkan dengan prioritas yang jelas dan dapat di-override manual.
5. Pengaturan persisten, aman, dan lintas platform (macOS, Windows, Linux).
6. Tidak melanggar target performa: CPU idle < 2%, tanpa busy loop.

### 3.2 Non-Tujuan (MVP)

- Membuat/mengubah event kalender.
- Join meeting otomatis (Zoom/Meet/Teams).
- Kalender bersama/tim atau multi-akun.
- Sinkronisasi pengaturan antar perangkat.
- Analitik produktivitas tingkat lanjut / laporan mingguan otomatis.
- Notifikasi OS native yang kompleks (boleh sebagai fase lanjutan).
- Mengubah konten audio Spotify atau media lain (di luar scope).

---

## 4. Persona & Use Case

### Persona
- **Developer solo** yang bekerja malam dan tidak ingin suara Darkdev membangunkan orang lain.
- **Remote worker** yang sering meeting dan ingin Darkdev senyap otomatis.
- **Pengguna Pomodoro** yang ingin pengingat istirahat tanpa aplikasi tambahan.

### Use Case Utama

| ID | Skenario | Hasil |
| :--- | :--- | :--- |
| UC-1 | Pengguna tidur pukul 22:30; Silent Hours `22:00–08:00` aktif. | Semua suara otomatis mati; `finish.wav` juga mati (default). |
| UC-2 | Pukul 08:00, Silent Hours berakhir. | Audio kembali normal; tray menampilkan status. |
| UC-3 | Pengguna mulai Pomodoro 25 menit. | Timer berjalan; saat selesai muncul bubble “Istirahat 5 menit” + suara (jika tidak senyap). |
| UC-4 | Meeting “Sprint Planning” 10:00–10:30 di kalender. | Darkdev otomatis DND 10:00–10:30; bubble tidak berbunyi. |
| UC-5 | Pengguna sedang meeting tetapi ingin notifikasi task sukses tetap muncul. | Pengguna bisa override/allow finish sound untuk sumber meeting. |
| UC-6 | Pengguna ingin mematikan Silent Hours hanya untuk malam ini. | Tombol “Snooze 1 jam” / “Skip tonight”. |

---

## 5. Definisi & Prioritas DND

### 5.1 Sumber DND

| Sumber | Deskripsi | Persisten? |
| :--- | :--- | :--- |
| `ManualSilent` | Toggle Silent Mode manual (sudah ada). | Ya (`settings.json`) |
| `SilentHours` | Jadwal harian/mingguan. | Ya (`focus.json`) |
| `Meeting` | Event kalender yang sedang berlangsung. | Konfigurasi ya; status tidak |
| `PomodoroFocus` | Sesi fokus Pomodoro (opsional DND). | Konfigurasi ya; status tidak |

### 5.2 Prioritas Efektif

Audio dibungkam jika **salah satu** sumber aktif (logika OR).

Untuk **finish notification** (`finish.wav` saat task sukses), gunakan kebijakan per sumber:

| Sumber | Default `allowFinishSound` | Alasan |
| :--- | :--- | :--- |
| Manual Silent | **true** | Mempertahankan perilaku saat ini: user tetap ingin notifikasi sukses. |
| Silent Hours | **false** | Malam hari harus benar-benar senyap. |
| Meeting | **false** | Jangan mengganggu rapat. |
| Pomodoro | **false** | Menjaga fokus; bisa diaktifkan user. |

> Semua nilai di atas **configurable** di Settings. Jika beberapa sumber aktif, gunakan kebijakan paling ketat (finish hanya berbunyi jika **semua** sumber aktif mengizinkan).

### 5.3 Status Efektif

`DndStatus` yang diekspos ke UI/tray:

```json
{
  "active": true,
  "sources": ["silent_hours", "meeting"],
  "reason": "Meeting: Sprint Planning",
  "until": "2026-11-30T10:30:00+07:00",
  "allow_finish_sound": false
}
```

---

## 6. Functional Requirements

### 6.1 Silent Hours

**FR-SH-1** Pengguna dapat mengaktifkan/menonaktifkan Silent Hours.

**FR-SH-2** Pengguna dapat mengatur:
- `start` (HH:MM)
- `end` (HH:MM)
- hari aktif (`mon`..`sun`)
- `allowFinishSound`
- zona waktu mengikuti waktu lokal sistem.

**FR-SH-3** Mendukung rentang lintas tengah malam. Contoh `22:00–08:00`:
- Aktif pada hari yang dipilih berdasarkan **hari mulai**.
- Jika `fri` dipilih, aktif Jumat 22:00 hingga Sabtu 08:00.

**FR-SH-4** Jika `start == end`, fitur dianggap nonaktif (tampilkan validasi).

**FR-SH-5** Evaluasi dilakukan setiap 30 detik dan saat app start/resume dari sleep. Tidak boleh bergantung pada timer yang terlewat.

**FR-SH-6** Transisi masuk/keluar Silent Hours:
- Memperbarui tray/context menu.
- Tidak menampilkan bubble saat tengah malam (hindari gangguan).
- Opsional menampilkan bubble singkat saat keluar (mis. “Selamat pagi! Silent Hours selesai.”) — default off.

**FR-SH-7** Manual override:
- `Snooze 1 jam`
- `Skip tonight` (sampai pergantian hari)
- `Disable until tomorrow`
- Override disimpan di memori; opsional dipersist agar bertahan saat restart.

**FR-SH-8** Setelah override berakhir, jadwal normal kembali aktif.

### 6.2 Pomodoro

**FR-PM-1** Konfigurasi:
- `workMinutes` (default 25)
- `shortBreakMinutes` (default 5)
- `longBreakMinutes` (default 15)
- `cyclesBeforeLongBreak` (default 4)
- `autoStartNext` (default false)
- `dndDuringFocus` (default true)
- `allowFinishSound` (default false)
- `playSoundOnBreak` (default true)

**FR-PM-2** Kontrol: Start, Pause, Resume, Skip, Stop.

**FR-PM-3** Siklus:
`Idle → Focus → ShortBreak → Focus → ... → LongBreak → Idle/Next`

**FR-PM-4** Saat sesi fokus selesai:
- Bubble “Fokus selesai. Istirahat 5 menit.”
- Suara pengingat jika tidak dibungkam.
- Jika `dndDuringFocus` aktif, DND dilepas saat break dimulai (kecuali ada sumber DND lain).

**FR-PM-5** Saat break selesai:
- Bubble “Istirahat selesai. Mulai fokus lagi?”
- Jika `autoStartNext` true, mulai sesi berikutnya otomatis.
- Jika false, kembali ke `Idle`.

**FR-PM-6** Timer menggunakan **wall clock**, bukan hanya monotonic, agar tetap benar setelah sistem sleep. Setelah resume, hitung ulang sisa waktu; jika sudah lewat, tandai selesai.

**FR-PM-7** Status timer tampil di:
- Tray (label + sisa waktu).
- Activity pill (mis. `🍅 Fokus 18:42`).
- Context menu.

**FR-PM-8** Pomodoro **tidak memaksa** state karakter kecuali `IDLE`/`SLEEP`:
- Jika agent sedang `WORKING`/`TALKING`, hormati state agent.
- Jika `IDLE` dan sesi fokus aktif, boleh menampilkan `WORKING` (opsional, default on).
- Saat break, boleh menampilkan `IDLE` + bubble.

**FR-PM-9** Statistik lokal:
- Jumlah sesi selesai per hari.
- Total menit fokus.
- Disimpan di `focus_stats.json` (tanpa data sensitif).

**FR-PM-10** Jika app restart saat timer aktif:
- MVP: timer reset ke `Idle` (tidak ada resume otomatis).
- Fase lanjutan: resume berdasarkan `endsAt` jika masih di masa depan.

### 6.3 Calendar DND

**FR-CD-1** MVP menggunakan **satu URL ICS read-only** (feed rahasia dari Google Calendar/Outlook/CalDAV). Tidak perlu OAuth pada MVP.

**FR-CD-2** URL ICS disimpan di **OS keychain**, bukan `settings.json` atau log. Fetch hanya via HTTPS.

**FR-CD-3** Polling ICS setiap **5 menit**; hasil di-cache di memori. Evaluasi event aktif setiap 30 detik dari cache.

**FR-CD-4** Event dianggap memicu DND jika:
- Waktu sekarang berada di `[DTSTART - leadMinutes, DTEND + overrunMinutes]`.
- Event tidak `TRANSP:TRANSPARENT` (free).
- Event bukan all-day (default: abaikan; configurable).
- Event tidak dibatalkan (`STATUS:CANCELLED`) dan user tidak menolak (`PARTSTAT=DECLINED` bila tersedia).
- Jika `keywords` diisi, hanya event yang summary-nya cocok.

**FR-CD-5** Buffer:
- `leadMinutes` (default 0)
- `overrunMinutes` (default 0)

**FR-CD-6** Zona waktu:
- Parse `DTSTART;TZID=...` bila ada.
- Event tanpa TZID dianggap waktu lokal.
- DST harus ditangani dengan benar.

**FR-CD-7** Recurrence:
- Dukung RRULE umum (DAILY/WEEKLY/MONTHLY) via crate `rrule`.
- Jika RRULE tidak didukung, lewati event dan tampilkan peringatan sekali (jangan crash).

**FR-CD-8** Kegagalan fetch:
- Pertahankan cache terakhir.
- Tampilkan status “Calendar: gagal sinkron” di Settings/tray.
- Jangan mengaktifkan DND berdasarkan data kedaluwarsa > 24 jam.

**FR-CD-9** Privasi:
- Judul event hanya disimpan di memori dan ditampilkan lokal.
- Jangan kirim event ke API eksternal (termasuk Gemini).
- Jangan log URL ICS atau token.

**FR-CD-10** Manual override:
- `Ignore current meeting` (sampai event berakhir).
- `Test connection` di Settings.

**FR-CD-11** Fase lanjutan (opsional): Google Calendar OAuth (read-only) dengan `singleEvents=true` untuk recurrence yang lebih andal.

### 6.4 Interaksi dengan Agent & Audio

**FR-AG-1** Semua audio otomatis (TTS, `mew`, `purr`, attention, break reminder) harus memeriksa `DndStatus` efektif.

**FR-AG-2** `finish.wav` menggunakan kebijakan `allowFinishSound` per sumber (lihat §5.2).

**FR-AG-3** Event `attention` tetap menampilkan bubble visual saat DND, kecuali pengguna mengaktifkan “Visual DND” (fase lanjutan).

**FR-AG-4** Activity pill/status tidak boleh berkedip terus-menerus saat DND.

### 6.5 UI & Kontrol

**FR-UI-1 Settings → Focus & Schedule** berisi tiga section:
- Silent Hours
- Pomodoro
- Calendar

**FR-UI-2** Validasi input:
- Format jam `HH:MM`.
- Durasi > 0.
- URL ICS harus `https://`.
- Tampilkan error inline, bukan alert.

**FR-UI-3** Tray menu:
- `Silent Hours: ON (until 08:00)` / `OFF`
- `Focus: Start 25m` / `Pause` / `Resume` / `Stop`
- `Calendar DND: Meeting — Sprint Planning`
- `Snooze Silent Hours 1h`

**FR-UI-4** Context menu Darkdev memiliki item yang sama (ringkas).

**FR-UI-5** Bubble:
- Fokus mulai/selesai.
- Break mulai/selesai.
- Meeting DND mulai/selesai (opsional; default hanya tray).
- Silent Hours mulai/selesai (default hanya tray).

**FR-UI-6** Indikator alasan DND di tray:
`Silent: Manual`, `Silent: Hours`, `Silent: Meeting`, `Silent: Pomodoro`.

### 6.6 Otomasi & MCP (opsional)

**FR-MCP-1** Tool MCP:
- `darkdev_focus_status` → status Pomodoro + DND.
- `darkdev_focus_control(action)` → start/pause/resume/skip/stop.
- `darkdev_silent_hours` → status/override.

**FR-MCP-2** Endpoint HTTP lokal (opsional):
- `GET /focus/status`
- `POST /focus/control`

Berguna untuk integrasi dengan Antigravity atau skrip eksternal.

---

## 7. UX Flows

### 7.1 Silent Hours
1. Settings → Focus & Schedule → Silent Hours.
2. Aktifkan, atur `22:00–08:00`, pilih hari.
3. Simpan.
4. Tray menampilkan `Silent Hours: ON (until 08:00)` saat aktif.
5. Pukul 08:00 audio kembali normal.

### 7.2 Pomodoro
1. Tray → `Focus: Start 25m`.
2. Activity pill menampilkan timer.
3. Setelah 25 menit: bubble + suara “Istirahat 5 menit”.
4. Setelah 5 menit: bubble “Istirahat selesai”.
5. Pengguna bisa Pause/Skip/Stop kapan saja.

### 7.3 Calendar DND
1. Settings → Calendar → tempel URL ICS → Test.
2. Status “Tersambung. Sinkron terakhir: 09:55”.
3. Saat meeting berlangsung, tray menampilkan `Calendar DND: Sprint Planning`.
4. Setelah meeting selesai, DND dilepas otomatis.

---

## 8. Arsitektur Teknis

### 8.1 Modul Baru

| File | Tanggung jawab |
| :--- | :--- |
| `src-tauri/src/focus.rs` | `FocusEngine`: Silent Hours, Pomodoro state machine, DND status. |
| `src-tauri/src/calendar.rs` | Fetch/parse ICS, cache event, evaluasi event aktif. |
| `src-tauri/src/platform.rs` | Persist `focus.json`, keychain helper untuk URL ICS. |
| `src-tauri/src/state.rs` | Tambah field DND efektif (`manual_silent`, `silent_hours`, `meeting`, `pomodoro`). |
| `src-tauri/src/audio/mod.rs` | Gating audio memakai `DndStatus` + `SoundKind` (TTS/SFX/Finish/Break). |
| `src-tauri/src/lib.rs` | Manage `FocusEngine`, commands, lifecycle loop. |
| `src-tauri/src/tray.rs` | Menu status/start/stop/snooze. |
| `src/types.ts` | Tipe `DndStatus`, `PomodoroStatus`, `FocusConfig`. |
| `src/main.ts` | Listener status, timer pill, settings UI. |
| `src/index.html` | Section Focus & Schedule di Settings. |

### 8.2 Dependency Rust

```toml
chrono = { version = "0.4", features = ["clock"] }
chrono-tz = "0.10"      # TZID pada ICS
ical = "0.11"           # parsing ICS
rrule = "0.14"          # recurrence (MVP terbatas)
keyring = "3"           # URL ICS (jika belum ditambahkan untuk Spotify)
```

> Jika `rrule` terlalu berat/rumit, MVP dapat membatasi ke event non-recurring dan menandai keterbatasan di UI.

### 8.3 Data Model

```rust
#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct FocusConfig {
    pub silent_hours: SilentHoursConfig,
    pub pomodoro: PomodoroConfig,
    pub calendar: CalendarConfig,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct SilentHoursConfig {
    pub enabled: bool,
    pub start: String,          // "22:00"
    pub end: String,            // "08:00"
    pub days: Vec<Weekday>,     // hari mulai
    pub allow_finish_sound: bool,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct PomodoroConfig {
    pub work_minutes: u32,
    pub short_break_minutes: u32,
    pub long_break_minutes: u32,
    pub cycles_before_long_break: u32,
    pub auto_start_next: bool,
    pub dnd_during_focus: bool,
    pub allow_finish_sound: bool,
    pub play_sound_on_break: bool,
    pub show_working_while_focus: bool,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct CalendarConfig {
    pub enabled: bool,
    pub lead_minutes: i32,
    pub overrun_minutes: i32,
    pub ignore_all_day: bool,
    pub keywords: Vec<String>,
    pub allow_finish_sound: bool,
}
```

### 8.4 Persistensi

- `focus.json` di `<app_config_dir>` untuk konfigurasi.
- `focus_stats.json` untuk statistik Pomodoro.
- URL ICS di keychain:
  - service: `com.darkdev.assistant.calendar`
  - account: `ics-url`
- Jangan menyimpan token/URL ICS di file biasa atau log.

### 8.5 Tauri Commands

| Command | Parameter | Deskripsi |
| :--- | :--- | :--- |
| `focus_get_config` | — | Baca konfigurasi fokus. |
| `focus_save_config` | `config: FocusConfig` | Simpan konfigurasi. |
| `focus_get_status` | — | Status DND + Pomodoro. |
| `focus_pomodoro` | `action`, `value?` | `start`, `pause`, `resume`, `skip`, `stop`. |
| `focus_snooze_silent_hours` | `minutes: u32` | Snooze Silent Hours. |
| `focus_skip_silent_hours_today` | — | Lewati malam ini. |
| `calendar_set_ics_url` | `url: String` | Simpan URL ke keychain. |
| `calendar_test_connection` | — | Uji fetch/parse. |
| `calendar_refresh` | — | Fetch ulang manual. |

### 8.6 Events

| Event | Payload | Deskripsi |
| :--- | :--- | :--- |
| `darkdev://focus-status` | `{ dnd: DndStatus, pomodoro: PomodoroStatus }` | Setiap perubahan status/timer. |
| `darkdev://focus-reminder` | `{ kind: "focus_end" \| "break_end" \| "meeting_start" }` | Pemicu bubble/suara. |
| `darkdev://calendar-status` | `{ connected, lastSync, error? }` | Status sinkronisasi. |

Polling timer UI: frontend boleh menghitung mundur dari `endsAt` tanpa event tiap detik; kirim event hanya saat transisi status.

---

## 9. Edge Cases

| Kasus | Perilaku |
| :--- | :--- |
| `start == end` | Validasi gagal; fitur nonaktif. |
| Lintas tengah malam | Evaluasi berdasarkan hari mulai. |
| DST | Gunakan waktu lokal + `chrono-tz`; jangan asumsikan offset tetap. |
| App tidur melewati batas waktu | Evaluasi saat start/resume; tidak perlu memutar semua reminder yang terlewat. |
| Sistem sleep saat Pomodoro | Hitung ulang dengan wall clock; jika lewat, tandai selesai sekali. |
| Restart app | Timer Pomodoro reset (MVP); konfigurasi tetap. |
| ICS invalid/401/404 | Tampilkan error; pertahankan cache; jangan aktifkan DND dari cache > 24 jam. |
| Event all-day | Default diabaikan; configurable. |
| Event declined/cancelled | Tidak memicu DND. |
| Multi-event overlap | DND aktif jika salah satu busy; tampilkan event terdekat/terpanjang. |
| URL ICS bocor | Keychain + redaksi log; tidak pernah ditampilkan penuh di UI (mask). |
| Wayland/Linux | Tidak relevan untuk timer; tetap jalan. |
| Silent Mode manual + Silent Hours | OR; alasan ditampilkan di tray. |
| Finish saat DND | Ikuti tabel §5.2; default manual=true, sumber lain=false. |

---

## 10. Non-Functional Requirements

- **Performa:** tick 30 detik; fetch kalender 5 menit; CPU idle tetap < 2%.
- **Memori:** cache event dibatasi (mis. maksimum 500 event / 7 hari ke depan).
- **Privasi:** tidak ada telemetri; URL ICS rahasia; data event tidak dikirim ke Gemini atau server lain.
- **Keamanan:** HTTPS-only untuk ICS; keychain; validasi input; tidak log token.
- **Cross-platform:** macOS/Windows/Linux; perbedaan tray/notification ditangani.
- **Reliabilitas:** offline-tolerant; tidak crash saat fetch gagal; DST-safe.
- **Aksesibilitas:** form bisa dioperasikan keyboard; hormati `prefers-reduced-motion` untuk animasi pengingat.
- **Lokalisasi:** label UI Bahasa Indonesia; siap untuk i18n.

---

## 11. Milestones & Definition of Done

### Milestone 1 — Silent Hours
- [x] `FocusConfig` + persistensi `focus.json`.
- [x] Engine evaluasi jadwal (overnight, hari, DST).
- [x] Integrasi `DndStatus` ke gating audio.
- [x] Settings UI + tray status.
- [x] Snooze/Skip.
- [x] Unit test batas waktu.
- **DoD:** audio mati otomatis 22:00–08:00, kembali normal 08:00, override bekerja, test lulus. ✅

### Milestone 2 — Pomodoro
- [ ] State machine + wall-clock timer.
- [ ] Tray/context menu + activity pill.
- [ ] Reminder bubble + suara (menghormati DND).
- [ ] Statistik lokal.
- [ ] Unit test transisi & sleep.
- **DoD:** sesi 25/5/15 berjalan, pause/resume/skip/stop benar, tidak ada drift setelah sleep.

### Milestone 3 — Calendar DND
- [ ] Simpan URL ICS di keychain + test connection.
- [ ] Fetch/parse ICS + cache.
- [ ] Deteksi event aktif + buffer + keyword.
- [ ] DND efektif + status tray.
- [ ] Manual ignore.
- [ ] Unit test parsing/timezone/recurrence.
- **DoD:** meeting memicu DND tepat waktu dan berhenti tepat waktu; error kalender tidak mengganggu app.

### Milestone 4 — Polish & Otomasi
- [ ] MCP tools + `/focus/status` (opsional).
- [ ] Visual DND (opsional).
- [ ] Statistik fokus di UI.
- [ ] Dokumentasi pengguna.
- **DoD:** fitur stabil dipakai harian; dokumentasi lengkap; tidak ada regresi performa.

---

## 12. Testing Plan

### Unit
- Silent Hours: dalam/luar rentang, overnight, hari berbeda, `start == end`, DST.
- Pomodoro: semua transisi, pause/resume, skip, stop, autoStart, sleep melewati durasi.
- Calendar: parsing ICS valid/invalid, TZID, all-day, cancelled/declined, overlap, keyword.
- Precedence DND dan `allowFinishSound`.
- Snooze/override expiry.

### Integrasi
- Fake clock (injectable `Clock` trait) agar test deterministik.
- Mock HTTP untuk ICS.
- Simulasi 401/404/429/timeout.

### Manual
- Ganti jam sistem melewati batas Silent Hours.
- Sleep/wake saat Pomodoro berjalan.
- Meeting nyata di kalender.
- Offline saat fetch kalender.
- macOS/Windows/Linux.

### Keamanan
- URL ICS tidak muncul di log/bubble/file.
- Keychain dipakai; tidak ada fallback plaintext.
- Input divalidasi (HTTPS).

---

## 13. Risiko & Mitigasi

| Risiko | Mitigasi |
| :--- | :--- |
| Konflik dengan Silent Mode manual | OR + tampilkan alasan; jangan menimpa setting manual. |
| Timer drift setelah sleep | Wall clock + evaluasi ulang saat resume. |
| ICS recurrence rumit | Batasi MVP; tandai event yang tidak didukung; fase 2 OAuth. |
| URL ICS bocor | Keychain, redaksi log, mask di UI. |
| Terlalu banyak notifikasi | Default visual only untuk boundary; suara mengikuti DND. |
| Performa turun | Tick 30s, fetch 5m, cache terbatas. |
| DST/timezone | Gunakan `chrono-tz`, unit test dengan tanggal DST. |
| User bingung sumber DND | Tray menampilkan alasan yang jelas. |

---

## 14. Pertanyaan Terbuka

1. Kalender MVP: **ICS feed** vs **Google OAuth**? (Rekomendasi: ICS dulu.)
2. Apakah `finish.wav` harus tetap berbunyi saat Silent Hours? (Rekomendasi default: tidak.)
3. Apakah Visual DND (menyembunyikan bubble non-kritis) masuk MVP atau fase lanjutan?
4. Timer Pomodoro perlu resume setelah restart, atau reset?
5. Dukungan lebih dari satu kalender/ICS feed?
6. Perlu integrasi kalender OS (EventKit) di macOS selain ICS?

---

## 15. Out of Scope

- Membuat/mengedit event kalender.
- Join meeting otomatis.
- Sinkronisasi tim/multi-user.
- Analitik lintas perangkat.
- Integrasi jam pintar/perangkat eksternal.
- Notifikasi push jarak jauh.

---

## 16. Metrik Keberhasilan

- 0 suara otomatis keluar selama Silent Hours/meeting (kecuali diizinkan).
- Transisi jadwal akurat dalam ±30 detik.
- Pomodoro tidak drift > 1 detik setelah resume dari sleep.
- DND meeting aktif/berhenti dalam ±30 detik dari waktu event.
- CPU idle tetap < 2%; tidak ada peningkatan RAM signifikan.
- Tidak ada URL ICS/token di log atau file biasa.

---

## 17. Referensi

- [ARCHITECTURE.md](./ARCHITECTURE.md) — kontrak IPC, event, state.
- [INTEGRATION_SPEC.md](./INTEGRATION_SPEC.md) — server lokal, hook, MCP.
- [ROADMAP.md](./ROADMAP.md) — fase pengembangan.
- [SPOTIFY_FEATURE.md](./SPOTIFY_FEATURE.md) — contoh desain fitur eksternal & keychain.
