# DarkDev License & Plan System

DarkDev Studio mendukung dua mode lisensi **Pro** yang diverifikasi di Rust (`src-tauri/src/license.rs`):

1. **Offline Signed Key (Ed25519)** — format `DDPRO.<base64url(payload)>.<base64url(signature)>`
   - Ideal untuk **lisensi Lifetime pendiri/tim** atau distribusi offline tanpa server.
   - Tidak bisa dipalsukan tanpa *private key* Anda (verifikasi dilakukan di Rust via `ring::signature::ED25519`).
2. **Online Provider Validation** — **Polar.sh** atau **Lemon Squeezy** ($0/bulan, bayar per transaksi)
   - Validasi langsung ke API resmi provider, disertai **offline grace period 7 hari** dan penyimpanan lokal di `<app_data_dir>/license.json`.

---

## 1. Setup Ed25519 (Untuk Lisensi Lifetime Pembuat / Tim)

### Langkah A — Buat pasangan key Ed25519 (cukup 1x, simpan private key secara aman!)
Gunakan Node.js (>= 20) lokal di mesin Anda:

```bash
node -e '
const crypto = require("crypto");
const { publicKey, privateKey } = crypto.generateKeyPairSync("ed25519");
const pubRaw = publicKey.export({ format: "der", type: "spki" }).subarray(-32);
console.log("DARKDEV_LICENSE_PUBKEY_B64=" + pubRaw.toString("base64"));
console.log("\nPRIVATE KEY (SIMPAN RAHASIA, JANGAN COMMIT):\n" + privateKey.export({ format: "pem", type: "pkcs8" }));
'
```

### Langkah B — Pasang Public Key saat Build (GitHub Actions / lokal)
Tambahkan `DARKDEV_LICENSE_PUBKEY_B64` sebagai environment variable saat build Tauri (misalnya di GitHub Actions Secrets → `env:` pada step `tauri-action`).

### Langkah C — Generate Lifetime Pro Key untuk Anda Sendiri
```bash
node -e '
const fs = require("fs");
const crypto = require("crypto");
const privPem = fs.readFileSync("darkdev-license-private.pem", "utf8");
const payload = Buffer.from(JSON.stringify({
  email: "founder@darkdev.dev",
  plan: "pro",
  expiresAt: null,
  issuedAt: new Date().toISOString()
}));
const sig = crypto.sign(null, payload, privPem);
console.log("DDPRO." + payload.toString("base64url") + "." + sig.toString("base64url"));
'
```
Tempel hasil `DDPRO....` ke **Settings → License & Plan → Activate** di DarkDev Studio.

---

## 2. Setup Polar.sh / Lemon Squeezy (Untuk User Umum)

- **Polar.sh:**
  1. Buat produk + aktifkan **License Keys** di dashboard Polar.sh.
  2. Set `DARKDEV_POLAR_ORG_ID` di GitHub Actions Secrets (atau env lokal saat testing).
  3. User cukup tempel license key dari email pembelian di **Settings → License & Plan**.
- **Lemon Squeezy:**
  1. Buat produk + aktifkan **License Keys** di dashboard Lemon Squeezy.
  2. Pilih provider **Lemon Squeezy** (atau set `DARKDEV_LICENSE_PROVIDER=lemonsqueezy` saat build).
