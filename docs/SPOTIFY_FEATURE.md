# Fitur Spotify — Desain & Rencana Implementasi

**Status:** Proposal  
**Tanggal:** 2026-11-30  
**Target:** Darkdev Assistant (Tauri v2 / Rust + TypeScript)  
**Referensi API:** Spotify Web API (Authorization Code + PKCE)

---

## 1. Ringkasan

Fitur ini membuat Darkdev bisa:

1. Menampilkan lagu yang sedang diputar di Spotify (judul, artis, progres).
2. Mengontrol playback dari Darkdev: play/pause, next/prev, volume, shuffle, repeat.
3. Bereaksi terhadap musik: bubble "Now playing", indikator musik, dan reaksi karakter.
4. Menerima perintah lokal/voice seperti `putar spotify`, `pause musik`, `lagu berikutnya`.
5. (Opsional) menjadi tool MCP agar Antigravity bisa membaca/mengontrol musik.

Contoh UX:

- Klik kanan Darkdev → **Spotify: Play / Pause / Next / Previous**.
- Track berubah → bubble: `♪ Nyanyian Hujan — Payung Teduh`.
- Quick Prompt: `pause musik` / `lagu berikutnya` / `volume 40`.
- Tray menu menampilkan status koneksi Spotify.

---

## 2. Apakah API Spotify “gratis” bisa dipakai?

**Bisa, tapi ada dua syarat penting (per kebijakan 2026):**

| Hal | Status | Catatan |
| :--- | :--- | :--- |
| Biaya memanggil Spotify Web API | **Gratis** | Tidak ada biaya per request. |
| Akun **pemilik app** (developer) | **Wajib Spotify Premium** | Sejak perubahan Development Mode Feb 2026. Jika Premium berhenti, app berhenti bekerja. |
| Akun **pengguna** untuk kontrol playback | **Wajib Premium** | Endpoint player (`/me/player/play`, `/pause`, `/next`, `/volume`, dll.) hanya untuk Premium. Web Playback SDK juga Premium. |
| Development Mode | **5 user per app** | Cukup untuk pemakaian pribadi. Tambahkan akun sendiri di dashboard Spotify. |
| Client ID per developer | **25** (sejak Juli 2026) | Kuota dihitung per akun developer, bukan per Client ID. |
| Refresh token | **Kedaluwarsa 6 bulan** | User harus login ulang setelah 6 bulan. |
| Extended Quota (banyak user) | **Tidak untuk app pribadi** | Diperuntukkan bagi organisasi/use case besar; perlu approval. |
| Rate limit | Rolling 30 detik | Tangani `429` + `Retry-After` dan `reason: "QUOTA_EXCEEDED"`. |

**Kesimpulan:** Untuk kebutuhan pribadi (1–5 akun) dengan akun Premium, Spotify Web API gratis dan layak dipakai. Tanpa Premium, fitur kontrol playback tidak akan bekerja; aplikasi harus mendegradasi ke mode read-only atau menampilkan pesan yang jelas.

### Batasan endpoint 2026 (penting)

Untuk **Development Mode** (setelah Feb 2026), hindari endpoint berikut karena dihapus/dibatasi:

- Batch fetch: `GET /tracks?ids=`, `GET /albums?ids=`, `GET /artists?ids=`.
- Browse: `GET /browse/new-releases`, `GET /browse/categories`, `GET /browse/categories/{id}`.
- `GET /artists/{id}/top-tracks`.
- Data user lain: `GET /users/{id}`, `GET /users/{id}/playlists`.
- Audio features / audio analysis / recommendations: **jangan diandalkan** untuk app baru.
- Playlist: gunakan `/playlists/{id}/items` (bukan `/tracks`); field `tracks` → `items`; isi playlist hanya untuk playlist milik/kolaborasi user.
- Search: `limit` maksimum **10** (default 5).

Endpoint yang tetap aman untuk fitur ini:

- `GET /me/player`, `GET /me/player/currently-playing`
- `GET /me/player/devices`, `PUT /me/player` (transfer)
- `POST /me/player/play`, `/pause`, `/next`, `/previous`, `/seek`, `/volume`, `/shuffle`, `/repeat`
- `GET /me/player/queue`, `POST /me/player/queue`
- `GET /search?type=track,artist,album` (limit ≤ 10)
- `GET /me`, `GET /me/playlists`, `GET /playlists/{id}/items` (playlist milik sendiri)

### Catatan kebijakan Spotify

- Integrasi streaming tidak boleh komersial tanpa izin.
- Jangan mengubah, merekam, menyinkronkan, atau menyiarkan ulang konten Spotify.
- Preview audio tidak boleh dijadikan layanan/produk terpisah.
- Gunakan scope seminimal mungkin dan jelaskan ke pengguna.

---

## 3. Arsitektur di Darkdev

Mengikuti prinsip proyek: **Rust = logika & jaringan**, **frontend = UI/animasi**.

```mermaid
flowchart LR
    UI["Frontend: Settings, Tray, Bubble"] -->|Tauri Commands| SP["Rust: spotify.rs"]
    SP -->|HTTPS| API["Spotify Web API"]
    SP -->|OAuth PKCE| AUTH["accounts.spotify.com"]
    SP -->|Token| KEY["OS Keychain"]
    SRV["Rust: server.rs (axum :49152)"] -->|callback /oauth/spotify/callback| SP
    SP -->|Events| UI
    SP -->|Poll Now Playing| API
```

### Modul baru

| File | Tanggung jawab |
| :--- | :--- |
| `src-tauri/src/spotify.rs` | OAuth PKCE, token refresh, API client, polling now-playing, error mapping. |
| `src-tauri/src/spotify_types.rs` (opsional) | Struct `SpotifyTokens`, `NowPlaying`, `SpotifyDevice`, `SpotifyError`. |
| `src-tauri/src/server.rs` | Route `GET /oauth/spotify/callback` di server axum `127.0.0.1:49152`. |
| `src-tauri/src/lib.rs` | Tauri commands + lifecycle (start/stop polling), simpan Client ID. |
| `src-tauri/src/tray.rs` | Menu Spotify: Connect/Disconnect, Play/Pause, Next, Previous. |
| `src-tauri/src/actions.rs` | Perintah lokal: `putar spotify`, `pause musik`, `lagu berikutnya`, `volume 40`. |
| `src-tauri/Cargo.toml` | Tambah `keyring` (token aman), `sha2`, `base64`, `rand` (PKCE), `url`. |
| `src/types.ts` | Tipe `SpotifyStatus`, `NowPlaying`, `SpotifyControl`. |
| `src/main.ts` | Listener event Spotify, bubble, indikator “Now playing”, kontrol di context menu. |
| `src/index.html` | Section Spotify di Settings + tombol kontrol di context menu. |

### Dependency Rust yang diusulkan

```toml
keyring = "3"          # simpan token di macOS Keychain / Windows Credential Manager / Linux Secret Service
sha2 = "0.10"          # PKCE code challenge (S256)
base64 = "0.22"        # sudah ada
rand = "0.8"           # code verifier + state
url = "2"              # bangun authorization URL
```

`reqwest` dan `serde` sudah tersedia.

---

## 4. Alur OAuth 2.0 + PKCE

Desktop app tidak boleh menyimpan **Client Secret**. Gunakan **Authorization Code with PKCE**.

### 4.1 Redirect URI

Daftarkan di Spotify Dashboard (Redirect URIs):

```text
http://127.0.0.1:49152/oauth/spotify/callback
```

Loopback HTTP diizinkan untuk aplikasi lokal. Jangan gunakan `localhost` jika ingin konsisten dengan aturan exact-match; gunakan `127.0.0.1`.

### 4.2 Scopes

Minimal:

```text
user-read-playback-state
user-read-currently-playing
user-modify-playback-state
```

Opsional (aktifkan hanya jika fitur dipakai):

```text
playlist-read-private
user-library-read
user-read-playback-position
```

### 4.3 Langkah

1. User membuka **Settings → Spotify** dan mengisi `Client ID`.
2. User klik **Connect**.
3. Backend:
   - Generate `code_verifier` (43–128 char) dan `state` acak.
   - Hitung `code_challenge = BASE64URL(SHA256(verifier))`.
   - Simpan `pending` (verifier, state, redirect_uri) di memori.
   - Buka browser ke:
     ```text
     https://accounts.spotify.com/authorize
       ?client_id=...
       &response_type=code
       &redirect_uri=http://127.0.0.1:49152/oauth/spotify/callback
       &scope=user-read-playback-state%20user-read-currently-playing%20user-modify-playback-state
       &code_challenge_method=S256
       &code_challenge=...
       &state=...
     ```
4. Spotify redirect ke server lokal. Handler:
   - Validasi `state` (tolak jika tidak cocok).
   - Tukar `code` + `code_verifier` + `client_id` + `redirect_uri` ke:
     ```text
     POST https://accounts.spotify.com/api/token
     Content-Type: application/x-www-form-urlencoded
     grant_type=authorization_code
     ```
   - Simpan `access_token`, `refresh_token`, `expires_at` di **OS keychain**.
   - Emit event `darkdev://spotify-status` → UI menampilkan “Spotify terhubung”.
5. Refresh otomatis:
   - Jika `now >= expires_at - 60s`, panggil `grant_type=refresh_token`.
   - Ingat: refresh token **kedaluwarsa 6 bulan**; jika refresh gagal, minta user Connect ulang.
6. Disconnect: hapus token dari keychain, hentikan polling, emit status.

### 4.4 Keamanan

- Jangan pernah log access/refresh token.
- Jangan simpan token di `.env`, `settings.json`, atau `localStorage`.
- Gunakan `keyring`; sediakan fallback yang jelas jika Secret Service tidak tersedia di Linux.
- Validasi `state` dan exact-match `redirect_uri`.
- Hanya bind callback ke `127.0.0.1`.
- Scope minimal; jelaskan alasan tiap scope di UI.

---

## 5. API Client & Polling

### 5.1 Now Playing

```http
GET https://api.spotify.com/v1/me/player
Authorization: Bearer <access_token>
```

Mapping ke model:

```rust
pub struct NowPlaying {
    pub is_playing: bool,
    pub track: Option<String>,
    pub artists: Vec<String>,
    pub album: Option<String>,
    pub album_art_url: Option<String>,
    pub progress_ms: u64,
    pub duration_ms: u64,
    pub device_name: Option<String>,
    pub device_type: Option<String>,
}
```

- `204 No Content` → tidak ada playback aktif; kirim status idle.
- `401` → refresh token lalu retry sekali.
- `403` → tampilkan pesan Premium/permission.
- `429` → baca `Retry-After`, backoff, jangan spam.

### 5.2 Kontrol

| Aksi | Endpoint |
| :--- | :--- |
| Play/Resume | `PUT /me/player/play` |
| Pause | `PUT /me/player/pause` |
| Next | `POST /me/player/next` |
| Previous | `POST /me/player/previous` |
| Volume | `PUT /me/player/volume?volume_percent=0..100` |
| Seek | `PUT /me/player/seek?position_ms=...` |
| Shuffle | `PUT /me/player/shuffle?state=true|false` |
| Repeat | `PUT /me/player/repeat?state=track|context|off` |
| Devices | `GET /me/player/devices` |
| Transfer | `PUT /me/player` body `{ "device_ids": ["..."], "play": true }` |

Jika `404 Device not found` / tidak ada device aktif:

- Ambil daftar device, pilih device aktif atau device desktop terakhir.
- Transfer playback lalu ulangi aksi.
- Jika tetap gagal, bubble: “Buka Spotify di salah satu device dulu ya.”

### 5.3 Polling

- Interval **10–15 detik** saat fitur aktif; hentikan saat app sleep atau user disconnect.
- Emit `darkdev://spotify-now-playing` hanya saat data berubah (hindari render berulang).
- Jangan polling saat window tidak terlihat? Pet selalu terlihat; tetap batasi interval.
- Rate limit Development Mode dihitung per akun developer; jaga total request tetap rendah.

---

## 6. Kontrak IPC (Tauri)

### Commands

| Command | Parameter | Deskripsi |
| :--- | :--- | :--- |
| `spotify_get_status` | — | Status koneksi, user, Premium, device aktif. |
| `spotify_set_client_id` | `clientId: string` | Simpan Client ID (bukan secret). |
| `spotify_connect` | — | Mulai OAuth PKCE, buka browser. |
| `spotify_disconnect` | — | Hapus token & hentikan polling. |
| `spotify_now_playing` | — | Ambil data sekarang (manual refresh). |
| `spotify_control` | `action`, `value?` | `play`, `pause`, `next`, `previous`, `volume`, `seek`, `shuffle`, `repeat`. |

### Events

| Event | Payload | Deskripsi |
| :--- | :--- | :--- |
| `darkdev://spotify-status` | `{ connected, premium?, user?, error? }` | Perubahan status koneksi/auth. |
| `darkdev://spotify-now-playing` | `NowPlaying \| null` | Track berubah / playback berubah. |
| `darkdev://spotify-error` | `{ code, message }` | Error yang perlu ditampilkan ke user. |

### Contoh payload kontrol

```json
{ "action": "volume", "value": 40 }
```

---

## 7. UI/UX

### Settings → Spotify

- Input **Client ID** (disimpan di `settings.json`, bukan rahasia).
- Tombol **Connect** / **Disconnect**.
- Status: `Terhubung sebagai <nama> (Premium)` atau `Butuh Premium untuk kontrol`.
- Tautan “Cara membuat Client ID” ke dashboard Spotify.
- Catatan: refresh token perlu diperbarui setiap 6 bulan.

### Context menu / tray

- `Spotify: Play/Pause`
- `Spotify: Next`
- `Spotify: Previous`
- `Spotify: Now Playing` → bubble
- `Spotify: Disconnect`

### Bubble & indikator

- Saat track berubah: `♪ <judul> — <artis>` (durasi 5–8 detik).
- Activity pill bisa menampilkan `♪ Now playing` saat ada musik.
- Opsional: album art kecil di samping bubble (hindari menambah beban canvas; gunakan `<img>` ringan).

### Reaksi karakter

- Jangan menambah state baru dulu; gunakan `IDLE` + indikator musik.
- Opsional nanti: state `VIBING` dengan sprite/animasi baru.

---

## 8. Integrasi Perintah Lokal & MCP

### `actions.rs`

Tambahkan pola sebelum AI fallback:

- `putar spotify` / `play spotify` → resume playback.
- `pause musik` / `stop musik` → pause.
- `lagu berikutnya` / `next song` → next.
- `lagu sebelumnya` / `previous song` → previous.
- `volume 40` / `volume 40%` → set volume.
- `lagu apa ini` / `what is playing` → bubble now playing.

Jika belum terhubung → bubble “Hubungkan Spotify dulu di Settings”.

### MCP (opsional)

Tambahkan tool:

- `darkdev_spotify_now` → sekarang diputar.
- `darkdev_spotify_control(action, value?)` → kontrol playback.

Berguna agar Antigravity bisa, misalnya, memutar playlist saat build selesai.

---

## 9. Model Data & Penyimpanan

### `SpotifySettings` (di `settings.json`)

```json
{
  "spotifyClientId": "",
  "spotifyEnabled": false
}
```

Client ID bukan secret. **Jangan** simpan token di sini.

### Token (OS keychain)

```text
service: com.darkdev.assistant.spotify
account: default
value:   { access_token, refresh_token, expires_at, scope }
```

### `SpotifyStatus`

```rust
pub struct SpotifyStatus {
    pub connected: bool,
    pub user_display_name: Option<String>,
    pub product: Option<String>, // "premium" / "free"
    pub active_device: Option<String>,
    pub error: Option<String>,
}
```

---

## 10. Error Handling

| Kondisi | Perilaku |
| :--- | :--- |
| Belum connect | Fitur dinonaktifkan; arahkan ke Settings. |
| `401 Unauthorized` | Refresh token; jika gagal → minta Connect ulang. |
| `403 Premium required` | Bubble: “Kontrol Spotify butuh akun Premium.” Mode read-only tetap jalan. |
| `404 NO_ACTIVE_DEVICE` | Coba transfer ke device yang tersedia; jika tidak ada, minta buka Spotify. |
| `429 Too Many Requests` | Hormati `Retry-After`; backoff eksponensial; hentikan polling sementara. |
| Refresh token 6 bulan habis | Hapus token, status disconnected, minta Connect ulang. |
| Device restricted | Tampilkan pesan; jangan retry berulang. |
| Offline | Tampilkan status offline; retry saat koneksi kembali. |

---

## 11. Rencana Implementasi

### Milestone 1 — Fondasi & Auth
- [ ] Tambah dependency (`keyring`, `sha2`, `rand`, `url`).
- [ ] Buat `spotify.rs`: PKCE, token exchange, refresh, keychain.
- [ ] Route callback di `server.rs` + validasi `state`.
- [ ] Command `spotify_set_client_id`, `spotify_connect`, `spotify_disconnect`, `spotify_get_status`.
- [ ] UI Settings: Client ID, Connect/Disconnect, status.
- [ ] DoD: bisa connect, token tersimpan aman, status muncul, disconnect bersih.

### Milestone 2 — Now Playing
- [ ] `GET /me/player` + mapping `NowPlaying`.
- [ ] Polling 10–15 detik + event perubahan.
- [ ] Bubble “Now playing” + indikator musik.
- [ ] DoD: track berubah → bubble muncul; tidak spam request.

### Milestone 3 — Kontrol Playback
- [ ] Endpoint play/pause/next/prev/volume/seek/shuffle/repeat.
- [ ] Deteksi & transfer device aktif.
- [ ] Context menu + tray Spotify.
- [ ] DoD: semua kontrol bekerja dari Darkdev; error Premium/device ditangani.

### Milestone 4 — Perintah Lokal & Voice
- [ ] Parser `actions.rs` untuk perintah Spotify.
- [ ] Integrasi STT (perintah suara yang sudah ada).
- [ ] DoD: `pause musik`, `lagu berikutnya`, `volume 40` bekerja.

### Milestone 5 — Polish & MCP
- [ ] Tool MCP `darkdev_spotify_now` / `darkdev_spotify_control`.
- [ ] Rate-limit/backoff, logging aman, dokumentasi.
- [ ] DoD: stabil dipakai harian; tidak ada token di log.

---

## 12. Testing

### Unit test (Rust)
- PKCE: panjang verifier, `code_challenge` S256 valid.
- State mismatch ditolak.
- Refresh token: sukses, `invalid_grant` → disconnect.
- Mapping error HTTP → pesan UI.
- 429 backoff menghormati `Retry-After`.
- Parsing `NowPlaying` dengan item null/episode.

### Manual test matrix
- Akun Premium + device aktif.
- Akun free: kontrol → 403; pastikan pesan jelas.
- Tidak ada device aktif.
- Token dicabut dari dashboard Spotify.
- Refresh token 6 bulan (simulasi `expires_at`).
- Offline / DNS gagal.
- Rate limit (panggil berulang).

### Keamanan
- Token tidak muncul di log, bubble, atau file biasa.
- Callback menolak `state` salah.
- Hanya loopback `127.0.0.1`.

---

## 13. Risiko & Mitigasi

| Risiko | Mitigasi |
| :--- | :--- |
| Kebijakan Spotify berubah lagi | Isolasi di `spotify.rs`; dokumentasikan versi API; pantau changelog. |
| User tidak punya Premium | Mode read-only + pesan jelas; jangan crash. |
| Refresh token kedaluwarsa | Deteksi `invalid_grant`; minta Connect ulang. |
| Rate limit | Polling lambat, cache, backoff, tombol refresh manual. |
| Token bocor | Keychain, nunca log, scope minimal. |
| Linux tanpa Secret Service | Deteksi dan tampilkan panduan; fallback aman (jangan plaintext). |
| Endpoint dihapus | Gunakan hanya endpoint 2026-safe di dokumen ini. |

---

## 14. Keputusan yang Disarankan

1. **Gunakan PKCE**, bukan Client Secret.
2. **Reuse server axum `49152`** untuk callback OAuth.
3. **Keychain** untuk token; `settings.json` hanya Client ID.
4. **Polling 10–15 detik**, bukan streaming audio sendiri.
5. **Jangan pakai Web Playback SDK** di iterasi pertama: Darkdev cukup mengontrol Spotify yang sudah berjalan di device user. SDK menambah kompleksitas dan tetap butuh Premium.
6. **Degradasi anggun** untuk akun free: tampilkan now playing (jika tersedia), nonaktifkan kontrol dengan pesan jelas.

---

## 15. Referensi

- [Spotify Web API — Authorization Code with PKCE](https://developer.spotify.com/documentation/web-api/tutorials/code-pkce-flow)
- [Spotify Web API — Refreshing tokens](https://developer.spotify.com/documentation/web-api/tutorials/refreshing-tokens)
- [February 2026 Dev Mode Migration Guide](https://developer.spotify.com/documentation/web-api/tutorials/february-2026-migration-guide)
- [July 2026 Web API quota updates](https://developer.spotify.com/blog/2026-07-23-web-api-quota-updates)
- [Refresh token expiration](https://developer.spotify.com/blog/2026-06-18-refresh-token-expiration)
- [Player: Get Playback State](https://developer.spotify.com/documentation/web-api/reference/get-information-about-the-users-current-playback)
- [Start/Resume Playback (Premium)](https://developer.spotify.com/documentation/web-api/reference/start-a-users-playback)
- [Web Playback SDK (Premium)](https://developer.spotify.com/documentation/web-playback-sdk)
- [Spotify Developer Policy](https://developer.spotify.com/policy)
