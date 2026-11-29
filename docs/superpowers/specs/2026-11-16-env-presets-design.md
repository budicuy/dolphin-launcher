# Desain Fitur: Preset Environment Variable per Game (`presets.json`)

**Tanggal:** 2026-11-16  
**Pendekatan Terpilih:** Opsi C — File `presets.json` terpisah di direktori konfigurasi XDG + preset bawaan terkurasi.

---

## 1. Tujuan & Masalah yang Diselesaikan
- Game seperti **Wuthering Waves** (`Wuthering Waves.exe` / `Client-Win64-Shipping.exe`) gagal dijalankan di Linux/Proton dengan error `kuro: Use launcher to start game!` dan `ntoskrnl.exe.InbvAcquireDisplayOwnership` karena `umu-run` memakai `GAMEID=umu-default` tanpa flag environment yang dibutuhkan (seperti `SteamDeck=1`, `SteamOS=1`, atau `GAMEID` khusus).
- Menyediakan sistem preset terpisah di `presets.json` agar preset environment variable & launch arguments untuk tiap game mudah dikelola, di-share antar pengguna, serta otomatis diterapkan atau dipilih dari UI.

---

## 2. Penyimpanan `presets.json`
- **Lokasi:** `$XDG_CONFIG_HOME/dolphin-launcher/presets.json` (di sebelah `config.json`, tanpa mencampur struktur `config.json`).
- **Seeding Bawaan:** Jika `presets.json` belum ada saat inisialisasi `LinuxBackend`, file otomatis dibuat dengan preset bawaan terkurasi (tetap bisa diedit/ditambah oleh user):
  - **Universal Default (`universal-default`, `game_id: null`):** Preset universal aman jika deteksi game otomatis tidak cocok (`UMU_RUNTIME_UPDATE=0`, `STORE=none`, `GAMEID=umu-default`).
  - **Wuthering Waves** (`game_id: "wuwa"`): `SteamDeck=1`, `SteamOS=1`, `GAMEID=umu-3513350`, `STORE=none`
  - **Genshin Impact** (`game_id: "genshin"`): `GAMEID=umu-genshin`, `STORE=none`
  - **Honkai: Star Rail** (`game_id: "hsr"`): `GAMEID=umu-hsr`, `STORE=none`
  - **Zenless Zone Zero** (`game_id: "zzz"`): `GAMEID=umu-zzz`, `STORE=none`
  - **Arknights: Endfield** (`game_id: "endfield"`): `GAMEID=umu-endfield`, `STORE=none`
- **Keamanan Penulisan:** Menggunakan `atomic_write_bytes` (tulis temp + `fsync` + rename) dengan fallback `.bak` jika korup.

---

## 3. Model Domain & Kontrak Backend (`shared/domain` & `backend/api`)
- Tambah `EnvPreset` di `shared/domain` (`std` only):
  ```rust
  pub struct EnvPreset {
      pub id: String,
      pub name: String,
      pub game_id: Option<String>,
      pub description: String,
      pub env_vars: String,
      pub launch_args: String,
      pub builtin: bool,
  }
  ```
- Tambah `presets: Vec<EnvPreset>` pada `BootstrapSnapshot` dan event `BackendEvent::PresetsSynced(Vec<EnvPreset>)`.
- Tambah method pada `LauncherBackend`:
  - `save_env_preset(&self, preset: EnvPreset) -> BackendFuture<Result<(), BackendError>>`
  - `delete_env_preset(&self, preset_id: &str) -> BackendFuture<Result<(), BackendError>>`

---

## 4. Perilaku Backend & Launch Engine (`backend/linux`)
- **`LinuxPresetsStore` (`backend/linux/src/presets.rs`):** Memuat, memvalidasi, menyimpan, dan menyinkronkan `presets.json`.
- **Auto-apply + Fallback Manual saat Import Game (`add_install`):**
  - Jika user memilih preset secara manual saat import (mis. preset kustom atau **Universal Default**), backend memakai preset pilihan manual tersebut.
  - Jika user tidak memilih manual (`preset_id: None`), backend mencoba mendeteksi preset yang cocok dengan `req.game_id`; bila tidak ada yang cocok (deteksi gagal), backend otomatis jatuh ke **Universal Default** (`universal-default`) tanpa error. User tetap bebas mengubahnya kapan saja di *Game Settings*.
- **Urutan Environment di `launcher.rs`:** Pastikan `GAMEID=umu-default`, `UMU_RUNTIME_UPDATE=0`, dan `STORE=none` disetel **sebelum** iterasi `env_pairs` dari user/preset, sehingga nilai `GAMEID` atau `STORE` dari preset selalu menimpa nilai default.

---

## 5. Integrasi UI (`frontend/ui_shell`)
- **Popup Import Game (`DownloadGameModal`):**
  - Saat *Existing Install* aktif, tampilkan dropdown **Environment Preset (Opsional)** berisi: **Otomatis (Deteksi Game / Universal Default)**, **Universal Default**, preset game bawaan, dan seluruh **Preset Kustom** user. Jadi jika deteksi otomatis tidak cocok, user bisa langsung memilih preset kustom atau universal secara manual.
- **Tab `Launch` di `GameSettingsModal`:**
  - Menambahkan bagian **Environment Preset** di atas input `Launch Arguments` & `Environment Variables`:
    - Dropdown pemilih preset (memprioritaskan preset yang cocok dengan `game_id` game aktif, diikuti **Universal Default**, preset game lain, dan **Preset Kustom**).
    - Tombol **Terapkan Preset** untuk mengisi langsung `Environment Variables` & `Launch Arguments`.
    - Tombol **Simpan sebagai Preset** (menggunakan nama game/custom) untuk menyimpan konfigurasi `env_vars` + `launch_args` aktif ke `presets.json`, serta tombol **Hapus Preset** (untuk preset non-builtin / custom).
    - Tombol **Buka `presets.json`** (via `open_external`) agar user dapat dengan mudah melihat, mengedit, atau membagikan file JSON-nya.
