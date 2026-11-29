# Desain GitHub Actions Release `dolphin-proton` & Auto-Download / Update / Repair di `dolphin-launcher`

**Tanggal:** 2026-11-26  
**Repositori Terkait:**
- `/home/budicuy/Dokumen/PROJEK/dolphin-proton` (GitHub target default: `budicuy/dolphin-proton`)
- `/home/budicuy/Dokumen/PROJEK/dolphin-launcher` (`budicuy/dolphin-launcher`)  
**Status:** Disetujui

---

## 1. Tujuan & Alasan (Intent & Why)

Pengguna `dolphin-launcher` di Linux (Debian 13+, Ubuntu 24.04+, Arch Linux, Fedora 39+) seharusnya tidak perlu mem-build atau mengekstrak `Dolphin Proton` secara manual. Ketika launcher dibuka:
1. Jika `Dolphin Proton` belum terpasang, launcher **otomatis mengunduh dan memasangnya** dari GitHub Releases `dolphin-proton` secara aman (verifikasi SHA256 + ekstraksi atomik).
2. Jika terjadi kendala saat unduh atau file Proton lokal rusak/hilang, launcher **menjelaskan penyebab spesifiknya** dan menyediakan tombol **Repair** di Settings.
3. Jika ada rilis `Dolphin Proton` baru di GitHub Releases, pengguna **langsung tahu** (via notifikasi toast + indikator/badge di Dynamic Island & panel Settings) dan dapat menekan tombol **Update** di Settings.
4. Lokasi penyimpanan `Dolphin Proton` diletakkan **di folder yang sama dengan `dolphin-launcher`** bila direktori binary writable (mode portable), dan jika tidak writable (mis. `/usr/local/bin` atau `/usr/bin`) otomatis jatuh **di sebelah `default_prefix_dir`** (`<parent_default_prefix_dir>/runners/Dolphin-Proton/`, yang secara default XDG adalah `~/.local/share/dolphin-launcher/runners/Dolphin-Proton/`).

---

## 2. Goals, Non-Goals, dan Anti-Goals

### Goals
- **GitHub Actions CI/Release di `dolphin-proton` (`.github/workflows/release.yml`):**
  - Berjalan pada `push` tag `v*` dan `workflow_dispatch` (manual) di runner **`ubuntu-24.04`** (`glibc <= 2.39`, universal `-march=x86-64 -mtune=generic`, stripped `~141 MB`).
  - Menjalankan `cargo test`, `./scripts/build.sh`, `./scripts/package-runner.sh`, `bash tests/packaging_smoke.sh`, dan audit ELF `readelf -d` (0 `libav*` / 0 `libunwind*`).
  - Mem-publish 3 aset ke GitHub Releases:
    1. `<DOLPHIN_PROTON_VERSION>.tar.zst`
    2. `<DOLPHIN_PROTON_VERSION>.tar.zst.sha256`
    3. `latest.json` (manifest ringan bebas rate-limit GitHub REST API).
- **Resolusi Lokasi Proton Fleksibel di `dolphin-launcher`:**
  - Urutan resolusi & target install terpadu:
    1. `DOLPHIN_PROTON_PATH` (env override, read-only untuk auto-update kecuali diarahkan ke target writable).
    2. `<exe_dir>/Dolphin-Proton/` jika direktori binary `dolphin-launcher` writable (mode portable — satu folder dengan binary).
    3. **Sebelah `default_prefix_dir`:**
       - Jika `global.default_prefix_dir` diisi user (mis. `/games/Dolphin/prefixes`), gunakan `<parent_dir>/runners/Dolphin-Proton/` (atau `<dir>/runners/Dolphin-Proton/` bila tidak punya parent).
       - Jika `global.default_prefix_dir` kosong (default), gunakan `<dirs.data_dir>/runners/Dolphin-Proton/` (`~/.local/share/dolphin-launcher/runners/Dolphin-Proton/`, tepat bersebelahan dengan `prefixes/`).
    4. `/usr/share/dolphin-proton` (fallback read-only sistem bila ketiga lokasi di atas belum terpasang).
- **Deep Health Check & Auto-Download / Update / Repair di `dolphin-launcher`:**
  - Pemeriksaan integritas mendalam: selain `proton` (+x) dan `dolphin-native.json` (v1 native, `requires_steamrt: false`), verifikasi keberadaan seluruh file kritis (`files/bin/wine`, `files/bin/wineserver`, `files/lib/dxvk/x86_64-windows/d3d11.dll`, `files/lib/dxvk/x86_64-windows/dxgi.dll`, `files/lib/vkd3d-proton/x86_64-windows/d3d12.dll`, `files/lib/vkd3d-proton/x86_64-windows/d3d12core.dll`, `files/lib/wine/icu/x86_64-windows/icuuc68.dll`).
  - Startup check non-blocking (di deferred task `bootstrap()`, tidak menghambat startup < 50 ms): cek integritas lokal + fetch `latest.json`.
  - Auto-download bila belum terpasang (opt-out env `DOLPHIN_PROTON_NO_AUTO_DOWNLOAD=1` untuk isolasi test/offline), dengan HTTP Range resume (`.part`), retry terbatas, progress live (bytes/total/%/kecepatan), verifikasi **SHA256**, dan **ekstraksi atomik** ke `.staging-<ver>` sebelum swap symlink `current` + pembersihan versi lama (menyisakan versi aktif).
  - Klasifikasi error yang jelas & actionable (Bahasa Indonesia): offline/DNS, timeout, HTTP status error, SHA256 mismatch, disk penuh (`ENOSPC`), izin tulis ditolak (`EACCES`), arsip korup, atau file lokal hilang/rusak.
- **Notifikasi Update & Kartu Manajemen di Settings UI (`dolphin-launcher`):**
  - Toast notifikasi saat update tersedia (`"Update Dolphin Proton tersedia: <lama> → <baru>"`), saat auto-download selesai, atau saat gagal dengan log detail.
  - Badge/indikator update di Dynamic Island menu/tab Settings + kartu **Dolphin Proton** di `settings_panel/sections.rs` menampilkan: status badge, versi terpasang, versi terbaru, path instalasi, progress bar saat mengunduh/mengekstrak, box error jika gagal/rusak, serta tombol **Cek Update**, **Install / Update**, dan **Repair**.
  - Operasi Install / Update / Repair **diblokir aman** bila `RunningState != Idle` (sedang main game) dan menggunakan guard concurrency agar tidak terjadi dua download Proton bersamaan.

### Non-Goals
- **Tidak** menempelkan tarball `141 MB` via `include_bytes!` ke dalam binary `dolphin-launcher`.
- **Tidak** menghapus atau menyentuh prefix/save game (`prefixes/`, `SHARED/pfx`) saat melakukan Update maupun Repair.
- **Tidak** mem-push otomatis ke remote GitHub tanpa izin pengguna (repo `dolphin-proton` belum punya remote; workflow dibuat dan siap dipush saat pengguna mengonfirmasi).

### Anti-Goals
- Meninggalkan folder `Dolphin-Proton/current` dalam kondisi rusak/setengah terekstrak ketika koneksi internet terputus di tengah download atau ekstraksi.
- Memblokir render awal UI `dolphin-launcher` karena menunggu request HTTP ke GitHub.
- Menabrak test existing di `dolphin-launcher` (`linux_backend_e2e`, `startup_profile`, `domain_models`, `reactive_gpui`) maupun `dolphin-proton` (32 test + `packaging_smoke.sh`).

---

## 3. Pendekatan yang Dipertimbangkan (Approaches)

1. **Pendekatan A — GitHub Releases + Manifest Statis `latest.json` + Native Rust Proton Manager *(Dipilih)***
   - `dolphin-proton` CI mem-publish `.tar.zst`, `.sha256`, dan `latest.json` ke GitHub Releases (`releases/latest/download/latest.json`).
   - `dolphin-launcher` membaca `latest.json` (bebas rate-limit 60 req/jam GitHub REST API), mengunduh dengan `reqwest` streaming + HTTP Range resume, memverifikasi `sha2`, mengekstrak atomik dengan `zstd` + `tar`, dan menampilkan status + tombol Update/Repair di Settings UI.
2. **Pendekatan B — Query GitHub REST API `/releases/latest` Langsung**
   - *Ditolak:* Terkena batas 60 request/jam per IP tanpa token (sering gagal `403` di jaringan NAT bersama) dan memerlukan 2 request terpisah untuk mendapatkan SHA256.
3. **Pendekatan C — Memanggil Shell `curl` + `tar`**
   - *Ditolak:* Tidak ada progress terstruktur, tidak mendukung resume yang rapi, bergantung pada binary CLI eksternal, padahal `dolphin-launcher` sudah membundle `reqwest`, `zstd`, `tar`, dan `sha2`.

---

## 4. Spesifikasi Teknis

### 4.1. Manifest Rilis & GitHub Actions di `dolphin-proton`

#### Format `latest.json` (Schema v1)
```json
{
  "schema_version": 1,
  "version": "dolphin-proton-11.0-20261125",
  "tag": "v11.0-20261125",
  "asset_name": "dolphin-proton-11.0-20261125.tar.zst",
  "download_url": "https://github.com/budicuy/dolphin-proton/releases/download/v11.0-20261125/dolphin-proton-11.0-20261125.tar.zst",
  "sha256": "<64-char lowercase hex>",
  "size_bytes": 147849216,
  "min_glibc": "2.38",
  "published_at": "2026-11-26T05:00:00Z",
  "release_notes": "Universal x86-64 build with DXVK v3.1.1, DXVK-Sarek v1.14.1, VKD3D-Proton v3.1."
}
```

#### Skrip Generator Manifest & Workflow CI
- **`scripts/generate-release-manifest.sh`:** Menerima `--tarball`, `--tag`, `--repo` (default `budicuy/dolphin-proton`), `--out-dir` untuk menghasilkan `<asset>.sha256` dan `latest.json` secara deterministik (dapat diuji lokal lewat `tests/packaging_smoke.sh`).
- **`.github/workflows/release.yml` (keputusan desain — single source of truth `versions.env`):**
  - Trigger: `push.tags: ['v*']` dan `workflow_dispatch` (opsional input `tag_name`).
  - Validasi tag terhadap `versions.env`: tag kanonik diturunkan sebagai `v${DOLPHIN_PROTON_VERSION#dolphin-proton-}`. Pada `push` tag `v*`, CI **fail fast** jika tag tidak cocok dengan `versions.env` (mencegah rilis tag dan `dolphin-native.json` tidak sinkron). Pada `workflow_dispatch`, jika `tag_name` dikosongkan maka otomatis memakai tag kanonik dari `versions.env`; jika diisi namun tidak cocok, CI fail fast dengan pesan jelas.
  - Runner: `ubuntu-24.04` (menginstal build deps `mingw-w64`, `meson`, `ninja-build`, `glslang-tools`, `bison`, `flex`, `ccache`, `zstd`, `libvulkan-dev`, `libgnutls28-dev`, `libgstreamer1.0-dev`, `libgstreamer-plugins-base1.0-dev`, `libfreetype-dev`, `libfontconfig-dev`, `libpulse-dev`, `libudev-dev`, `libusb-1.0-0-dev`, `libx11-dev`, `libxext-dev`, `libwayland-dev`, `wayland-protocols`, `libxkbcommon-dev`, `libxkbregistry-dev`, `libsdl2-dev`, `libdrm-dev`, `rustup`/cargo).
  - Cache: `actions/cache` untuk `~/.cache/ccache` dan `target/` agar rebuild berikutnya jauh lebih cepat.
  - Steps: `cargo test` → `./scripts/build.sh` → `./scripts/package-runner.sh` → `bash tests/packaging_smoke.sh` → ELF audit (`! readelf -d ... | grep -E 'libav|libunwind'`) → `./scripts/generate-release-manifest.sh` → publish GitHub Release via `softprops/action-gh-release@v2` (dengan `permissions: contents: write`).

---

### 4.2. Model Domain & API Backend di `dolphin-launcher`

#### Perluasan `NativeProtonStatus` (`crates/domain/src/settings.rs`)
Pertahankan 3 field existing (`installed`, `version`, `path`) dan tambahkan field opsional/default agar kode & test existing tetap bersih:
```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ProtonHealth {
    #[default]
    NotInstalled,
    Healthy,
    Corrupted,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ProtonOperationState {
    #[default]
    Idle,
    Checking,
    Downloading {
        bytes_downloaded: u64,
        total_bytes: u64,
        speed_bps: u64,
    },
    Verifying,
    Extracting,
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NativeProtonStatus {
    pub installed: bool,
    pub version: Option<String>,
    pub path: Option<String>,
    pub health: ProtonHealth,
    pub issue_detail: Option<String>,
    pub latest_version: Option<String>,
    pub update_available: bool,
    pub release_notes: Option<String>,
    pub externally_managed: bool,
    pub operation: ProtonOperationState,
}
```
*(Semua field `NativeProtonStatus` bertipe integer/`String`/`bool`/enum sehingga `#[derive(PartialEq, Eq)]` tetap utuh!)*

#### Penambahan Method di `LauncherBackend` (`crates/backend-api/src/lib.rs`)
```rust
fn check_proton_update(&self) -> BackendFuture<Result<NativeProtonStatus, BackendError>>;
fn install_or_update_proton(&self) -> BackendFuture<Result<NativeProtonStatus, BackendError>>;
fn repair_proton(&self) -> BackendFuture<Result<NativeProtonStatus, BackendError>>;
```
Semua perubahan progres dan hasil tetap dipancarkan secara reaktif lewat `BackendEvent::NativeProtonUpdated(NativeProtonStatus)` yang **sudah** terhubung di `app-state` (`dispatcher.rs`) dan `ui/src/entities/dispatcher.rs`!

---

### 4.3. Lokasi Penyimpanan, Integrity Check, Versi, Cache, & Atomic Installer (`crates/game-launcher` + `crates/backend-linux` + `crates/storage`)

#### Resolusi Lokasi (`resolve_proton_install_base` & `resolve_dolphin_proton_root` — keputusan desain)
1. **Mode Portable Aman (`is_portable_exe_dir(exe_dir)`):**
   - Aktif **hanya** bila `exe_dir` dapat ditulis **dan bukan** direktori sistem/bin/build (`/usr/bin`, `/usr/local/bin`, `/bin`, `/sbin`, `$HOME/.local/bin`, `$HOME/.cargo/bin`, atau di dalam `*/target/debug*` / `*/target/release*`) **serta** memiliki marker `.portable` atau folder `<exe_dir>/Dolphin-Proton` yang sudah ada (atau env `DOLPHIN_PORTABLE=1`). Ini mencegah `cargo run`, `cargo test`, dan `~/.local/bin` ketumpahan folder Proton ratusan MB.
2. **Writable Install Target (`resolve_proton_install_base(dirs, default_prefix_dir, exe_dir)`):**
   - Jika `is_portable_exe_dir(exe_dir)` → `<exe_dir>/Dolphin-Proton`.
   - Selain itu → **di sebelah `default_prefix_dir`**:
     - Jika `default_prefix_dir` non-kosong: ambil `parent()`-nya lalu `.join("runners").join("Dolphin-Proton")` (fallback `<default_prefix_dir>/runners/Dolphin-Proton` bila tidak punya parent).
     - Jika `default_prefix_dir` kosong: `dirs.runners_dir().join("Dolphin-Proton")` (`~/.local/share/dolphin-launcher/runners/Dolphin-Proton`).
   - Saat user mengubah `default_prefix_dir` di Settings (`update_global_settings`), backend otomatis melakukan re-probe `NativeProtonStatus` dan memancarkan `NativeProtonUpdated`.
3. **Urutan Resolusi & Status `externally_managed`:**
   - `DOLPHIN_PROTON_PATH` env override → **strictly read-only (`externally_managed = true`)**; tombol Install/Update/Repair di UI dinonaktifkan dengan keterangan *"Dikelola manual via DOLPHIN_PROTON_PATH"*.
   - `<exe_dir>/Dolphin-Proton/current` (bila portable & ada) → `externally_managed = false`.
   - `<prefix_sibling>/runners/Dolphin-Proton/current` (bila ada) → `externally_managed = false`.
   - `<dirs.runners_dir()>/Dolphin-Proton/current` (bila berbeda & ada) → `externally_managed = false`.
   - `/usr/share/dolphin-proton` (fallback paket sistem bila lokasi user belum ada) → `externally_managed = true` untuk startup (tidak memicu auto-download/nag), tetapi bila user menekan **Update / Install Lokal** di Settings, installer memasang ke target writable user sehingga otomatis mengambil alih dengan prioritas lebih tinggi (`externally_managed = false`).

#### Perbandingan Versi Terurut (`is_version_newer` — keputusan desain)
- `is_version_newer(installed: &str, latest: &str) -> bool`: mengekstrak segmen angka setelah menghapus prefix `dolphin-proton-` atau `v` (memecah `.` dan `-` menjadi `Vec<u64>`, mis. `dolphin-proton-11.0-20261125` → `[11, 0, 20261125]`). `update_available = true` **hanya** bila `latest > installed` (mencegah build lokal/dev lebih baru diminta downgrade ke rilis lama). Fallback ke `installed != latest` hanya bila format tidak mengandung angka.

#### Deep Integrity Check (`validate_dolphin_proton_root_deep`)
Memeriksa:
- `proton` (file + executable bit `0o111`)
- `dolphin-native.json` (`schema_version == 1`, `runner_mode == "native"`, `requires_steamrt == false`)
- File runtime wajib:
  - `files/bin/wine`
  - `files/bin/wineserver`
  - `files/lib/dxvk/x86_64-windows/d3d11.dll`
  - `files/lib/dxvk/x86_64-windows/dxgi.dll`
  - `files/lib/vkd3d-proton/x86_64-windows/d3d12.dll`
  - `files/lib/vkd3d-proton/x86_64-windows/d3d12core.dll`
  - `files/lib/wine/icu/x86_64-windows/icuuc68.dll`

#### Atomic Download, Resume, SHA256, & Swap (`crates/backend-linux/src/ops/proton_ops.rs`)
- Manifest URL default: `https://github.com/budicuy/dolphin-proton/releases/latest/download/latest.json` (override env: `DOLPHIN_PROTON_MANIFEST_URL`).
- **Concurrency Guard:** `AtomicBool` (`proton_op_in_progress`) mencegah 2 operasi install/update/repair jalan bersamaan.
- **Game Running Guard:** Menolak `install_or_update_proton` dan `repair_proton` bila `RunningState != Idle`.
- **Download & Resume:**
  - Simpan unduhan ke `<cache_dir>/tmp/<asset_name>.part`.
  - Jika file `.part` sudah ada dan ukurannya `< manifest.size_bytes`, kirim header `Range: bytes=<existing>-` (terima `206 Partial Content` untuk append, atau `200 OK` untuk mulai ulang dari 0).
  - Pada mode `repair_proton()`, hapus file `.part` lama terlebih dahulu agar unduhan benar-benar bersih dari nol!
  - Emit `NativeProtonUpdated` dengan `ProtonOperationState::Downloading { bytes_downloaded, total_bytes, speed_bps }` yang di-throttle (~200 ms) agar UI mulus.
  - Retry otomatis hingga 2× pada error jaringan transien (backoff singkat).
- **Verifikasi SHA256:**
  - Emit `ProtonOperationState::Verifying`, hitung SHA256 streaming file `.part`, bandingkan case-insensitive terhadap `manifest.sha256`.
  - Jika tidak cocok → hapus `.part`, set `ProtonOperationState::Failed("Verifikasi SHA256 gagal — file unduhan rusak, silakan klik Repair/Coba Lagi.")`.
- **Ekstraksi Atomik & Swap:**
  - Emit `ProtonOperationState::Extracting`.
  - Ekstrak `.tar.zst` (via `zstd::stream::read::Decoder` + `tar::Archive`) ke `<install_base>/.staging-<version>-<ts>/` dengan proteksi path traversal (`tar` menolak `..` dan path absolut).
  - Temukan root direktori yang mengandung `dolphin-native.json` & `proton`, jalankan `validate_dolphin_proton_root_deep` pada hasil ekstraksi sebelum menyentuh instalasi aktif!
  - Pindahkan ke `<install_base>/<version>` (ganti bila folder versi sama pada mode Repair), lalu perbarui symlink `<install_base>/current` secara atomik (buat `.current.tmp` → `rename` ke `current`).
  - Hapus `.part` dan bersihkan direktori versi lama (sisakan hanya versi aktif agar hemat disk).
  - Emit `NativeProtonUpdated` (status `Healthy`, `update_available = false`, `externally_managed = false`, `operation = Idle`) + `BackendEvent::info_toast("Dolphin Proton <version> berhasil dipasang")`.

#### Startup Auto-Check, First-Run `SetupScreen`, & `StartupSyncCache` 6h TTL (keputusan desain)
1. **First-Run (`setup_completed == false`):**
   - Jangan auto-download sebelum user menyelesaikan `SetupScreen` (supaya user bisa memilih `default_prefix_dir` dulu!).
   - Begitu `update_global_settings` mentransisikan `setup_completed: false → true`, jika `health == NotInstalled` (dan `DOLPHIN_PROTON_NO_AUTO_DOWNLOAD != "1"`), langsung picu auto-download ke lokasi sebelah `default_prefix_dir` pilihan user!
2. **Normal Startup (`setup_completed == true`, di deferred task `bootstrap()`):**
   - Perluas `StartupSyncState` di `crates/storage/src/fast_startup.rs` (semua field `#[serde(default)]` agar cache lama kompatibel): `last_proton_check_unix: u64`, `cached_proton_latest_version: Option<String>`, `cached_proton_release_notes: Option<String>`, `last_notified_proton_version: Option<String>`.
   - Jika `health == Healthy` dan cache masih dalam TTL 6 jam (`METADATA_SYNC_TTL_SECS`), langsung isi `latest_version` & `update_available` dari cache tanpa request HTTP berulang; jika TTL lewat, fetch `latest.json` dan perbarui cache.
   - Toast `"Update Dolphin Proton tersedia: <lama> → <baru>"` hanya dipancarkan **sekali per versi `latest_version` baru** (`last_notified_proton_version`), sementara badge update di Settings/Dynamic Island tetap menyala sampai user update.
   - Tombol manual **Cek Update** selalu melewati cache 6 jam dan mem-fetch `latest.json` langsung.
   - Jika `health == NotInstalled` (dan `!externally_managed`, `DOLPHIN_PROTON_NO_AUTO_DOWNLOAD != "1"`): lewati cache, langsung fetch `latest.json` dan jalankan auto-download + toast `"Mengunduh Dolphin Proton otomatis..."`.
   - Jika `health == Corrupted`: kirim error toast dengan detail file yang hilang/rusak dan arahkan ke tombol **Repair** di Settings.

---

### 4.4. UI Settings & Notifikasi (`ui/src/dynamic_island/`)

- **Kartu `Dolphin Proton` di `ui/src/dynamic_island/panels/settings_panel/sections.rs`:**
  - Diletakkan di bagian atas/tengah panel Settings (sebelum/bersamaan dengan manajemen Prefix) dengan tampilan serasi `DesignTokens` launcher:
    - **Header:** Judul `Dolphin Proton` + Status Pill (`Aktif`, `Update Tersedia`, `Mengunduh`, `Perlu Repair`, `Belum Terpasang`).
    - **Detail:** Versi terpasang (`v...`), versi terbaru (jika tersedia), dan lokasi folder instalasi.
    - **Progress Bar:** Muncul otomatis saat `Downloading` (persentase + `XX MB / YY MB` + kecepatan `MB/s`), `Verifying`, atau `Extracting`.
    - **Banner Kendala (Error/Corrupted):** Muncul saat `health == Corrupted` atau `operation == Failed(msg)` dengan teks penyebab spesifik.
    - **Tombol Aksi:**
      - `Cek Update` (selalu tersedia saat `Idle`)
      - `Install` / `Update ke <ver>` (muncul/highlight Primary saat belum terpasang atau `update_available`)
      - `Repair` (selalu tersedia saat terpasang / rusak / gagal; nonaktif saat sedang berjalan atau game aktif)
- **Indikator Update di Dynamic Island (`ui/src/dynamic_island/mod.rs` / menu tab):**
  - Menampilkan titik aksen kecil pada ikon/tab **Settings** saat `session.native_proton.update_available || session.native_proton.health == Corrupted || matches!(operation, Failed(_))` sehingga pengguna langsung sadar ada update atau masalah Proton bahkan sebelum membuka Settings.

---

## 5. Batasan & Hal yang Diserahkan ke Builder

### Batasan Wajib
- Tidak menambah crate besar baru di `dolphin-launcher` (gunakan `reqwest`, `zstd`, `tar`, `sha2`, `tokio` yang sudah ada di workspace).
- Tidak merusak `SHARED/pfx` atau prefix game apa pun selama Install, Update, maupun Repair.
- Seluruh alur download/resume/SHA256-fail/atomic-swap/update-check wajib diuji dengan mock HTTP server lokal (`tokio::net::TcpListener`) agar test 100% deterministik dan berjalan offline.
- `dolphin-proton` CI workflow & `generate-release-manifest.sh` wajib lolos validasi sintaks (`bash -n`, YAML valid, dan smoke test lokal).

### Diserahkan ke Builder
- Penamaan persis helper internal HTTP/tar-extract dan format layout JSX/GPUI detail (warna token, spacing, ikon) selama konsisten dengan `DesignTokens` & elemen `settings_panel/sections.rs` yang sudah ada.
- Pembaruan stub mock `LauncherBackend` di test UI/app-state untuk 3 method baru (`check_proton_update`, `install_or_update_proton`, `repair_proton`).
