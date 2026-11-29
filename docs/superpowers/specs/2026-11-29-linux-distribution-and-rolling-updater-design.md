# Desain Distribusi Linux Universal (`curl | sh`), Integrasi XDG Desktop, & In-App Rolling Self-Updater

**Tanggal:** 2026-11-29  
**Status:** Menunggu Persetujuan Pengguna (Sudah Lolos Builder Check)  
**Target Repo:** `budicuy/dolphin-launcher` (Brand publik: **Dolphin Launcher**)

---

## 1. Tujuan & Latar Belakang (*Intent & Why*)

Pengguna ingin merilis **Dolphin Launcher** ke publik di seluruh distro Linux tanpa beban memelihara banyak repositori paket spesifik distro (AUR, `.deb`, `.rpm`, COPR, PPA). Alur yang diharapkan:

1. **Instalasi 1 baris lintas distro (`curl | sh`):** berjalan tanpa `sudo` (sehingga bekerja baik di distro tradisional maupun *immutable* seperti SteamOS, Bazzite, Fedora Silverblue, dan NixOS).
2. **Integrasi menu desktop otomatis:** setelah instalasi, aplikasi otomatis terdaftar beserta ikonnya di app launcher & menu sistem pada **GNOME, KDE Plasma, Hyprland (rofi/wofi/walker/fuzzel), Niri, Sway, XFCE**, dan DE/WM lain yang mengikuti standar FreeDesktop (XDG).
3. **Rolling self-update langsung dari dalam aplikasi:** pengguna dapat memilih jalur `stable` atau `rolling` dan memperbarui aplikasi cukup 1 klik dari dalam UI, dengan proses build & publikasi rilis sepenuhnya otomatis lewat GitHub Actions.

Tahap ini dirancang untuk **ujicoba rilis end-to-end** menggunakan brand publik **Dolphin Launcher**, tanpa melakukan migrasi/rename penuh terhadap path data internal lama (`~/.config/dolphin-launcher`, `~/.local/share/dolphin-launcher`) agar data game/prefix pengguna yang sudah ada tetap aman.

---

## 2. Goals, Non-Goals, & Anti-Goals

### Goals
- **1 format distribusi universal (Linux `x86_64`):** arsip `.tar.gz` self-contained yang di-build di GitHub Actions pada **Ubuntu 22.04 LTS (`glibc 2.35`)** agar kompatibel ke depan dengan Ubuntu 22.04+, Debian 12+, Linux Mint, Pop!_OS, Fedora, SteamOS/Bazzite, dan Arch Linux.
- **Installer & Uninstaller bersih (`scripts/install.sh` + CLI `--uninstall`):** instalasi user-level penuh ke `$HOME`, registrasi `.desktop` + multi-size icon `hicolor` (`16×16` s.d. `512×512`), plus `--version` dan `--uninstall` yang aman (default tidak menghapus game/prefix/config).
- **2 Channel Rilis Otomatis:**
  - `stable`: dipicu oleh git tag `v*` → menghasilkan manifest `latest.json` di GitHub Releases.
  - `rolling`: dipicu otomatis oleh setiap push kode ke branch `main` (dan `workflow_dispatch`) → memperbarui prerelease bertag tetap `rolling` beserta manifest `rolling.json`.
- **In-App Self-Updater (Pure Rust, 0 dependency baru):** cek update non-intrusive saat startup + tombol manual di Classic Settings & Gamepad Settings, download dengan progress bar, verifikasi `SHA-256` wajib, atomic replace di filesystem yang sama + rollback backup, dan restart bersih lewat handoff ke supervisor `system-tray` (`exec()`).
- **Siap untuk rename repo/brand di masa depan:** URL repo rilis terpusat di 1 konstanta + dapat di-override lewat environment variable.

### Non-Goals
- Pembuatan paket AUR, `.deb`, `.rpm`, AppImage, atau manifest Flatpak/Flathub pada tahap ini (namun deteksi `FLATPAK_ID` sudah dibangun sejak awal agar nanti bisa hidup berdampingan dengan Flathub).
- Migrasi/rename direktori XDG data/config/cache/state dari `dolphin-launcher` ke `dolphin-launcher` (dikerjakan pada proyek terpisah setelah tahap ujicoba rilis selesai).
- Dukungan arsitektur `aarch64` / macOS / Windows.
- Penandatanganan kriptografi Ed25519/GPG (skema manifest disiapkan extensible, tetapi tahap ini memakai HTTPS + verifikasi `SHA-256` yang konsisten dengan `dolphin-proton`).

### Anti-Goals (Kegagalan Fatal Meski Secara Teknis Jalan)
- **Jangan pernah** merestart aplikasi ketika sesi game sedang berjalan (`RunningState != Idle`) atau ada antrean download game yang sedang aktif — restart wajib ditahan/diblokir dengan pesan jelas agar tidak memutus sesi pengguna.
- **Jangan pernah** menimpa binary aktif sebelum verifikasi `SHA-256` dan ekstraksi staging dinyatakan valid 100%.
- **Jangan pernah** meninggalkan proses supervisor `system-tray` versi lama berjalan di background setelah update.
- **Jangan pernah** gagal fatal atau menampilkan error izin membingungkan saat dijalankan dalam mode development (`cargo run`), binary sistem read-only (`/usr/local/bin`), atau sandbox Flatpak.
- **Jangan pernah** menghapus data game, Wine/Proton prefix, atau `config.json` pengguna saat menjalankan `--uninstall` standar.

---

## 3. Pendekatan yang Dipertimbangkan (*Approaches*)

| Pendekatan | Ringkasan | Trade-off | Status |
|---|---|---|---|
| **A. Pure-Rust `crates/self-updater` + Tarball + Supervisor `exec` Handoff** | Crate Rust mandiri memakai crate eksisting (`reqwest` rustls, `tar`, `flate2`, `sha2`, `tempfile`), arsip `.tar.gz` dibangun di Ubuntu 22.04 CI, `scripts/install.sh` POSIX `sh`, dan `EXIT_RESTART_FOR_UPDATE = 43` di `system-tray`. | Menulis ~500 baris logika updater sendiri, namun 0 dependency baru, 100% sinkron dengan pola `proton_ops.rs` & supervisor tray, tanpa FUSE, dan penuh kontrol atas dual-channel `stable`/`rolling`. | **Dipilih** |
| **B. `cargo-dist` + `axoupdater`** | Menggunakan `cargo-dist` untuk generate CI & installer dan crate `axoupdater` untuk self-update. | Mengurangi boilerplate CI, tetapi `cargo-dist` berorientasi CLI (tidak mengurus `.desktop` + multi-size icon XDG), berbasis tag (kaku untuk rolling per-commit `main`), menambah dependency, dan tidak terintegrasi dengan supervisor tray. | Ditolak |
| **C. AppImage + `zsync` Delta** | Build `.AppImage` + `.zsync` di Ubuntu 22.04 dengan script pembantu registrasi `.desktop`. | Hemat bandwidth delta update, tetapi rentan masalah `libfuse2` di Ubuntu 24.04+ (fallback extract-and-run memperlambat startup), tooling CI lebih kompleks, dan butuh membundel `appimageupdatetool`/FFI. | Ditolak |

### Catatan Keputusan Teknis Penting (Call oleh Desainer)
- **Kompresi arsip menggunakan `.tar.gz` (bukan `.tar.zst`):** Meskipun sebelumnya sempat dibahas `.tar.zst`, pengecekan realitas distro menunjukkan utilitas CLI `zstd` tidak selalu terpasang bawaan di Debian/Ubuntu/Mint minimal, yang akan merusak janji "1 command `curl | sh` tanpa `sudo`". Sebaliknya, `tar -xzf` (`gzip`) tersedia bawaan di 100% distro Linux, dan crate `flate2 = "1.0"` **sudah ada di `Cargo.toml`**. Selisih ukuran untuk binary ~60 MB (yang 14 MB-nya sudah berupa video/gambar terkompresi) hanya sekitar 4–6 MB — trade-off yang sangat sepadan demi kompatibilitas 100% tanpa dependensi ekstra.

---

## 4. Rancangan Arsitektur & Komponen

### 4.1 Tata Letak Instalasi User-Level (`$HOME`) & Integrasi Desktop XDG

Semua file instalasi dipasang di bawah direktori user tanpa hak `root`:

```text
$XDG_DATA_HOME/dolphin-launcher/              (default: ~/.local/share/dolphin-launcher/)
├── bin/
│   ├── dolphin-launcher                      (binary executable utama, mode 0755)
│   └── dolphin-launcher.prev                 (backup rollback otomatis saat self-update)
├── meta.json                                 (metadata instalasi: channel, version, commit, managed_by)
└── .staging-<pid>/                           (direktori sementara di filesystem yang sama, dihapus selesai update)

~/.local/bin/dolphin-launcher                 (symlink -> $XDG_DATA_HOME/dolphin-launcher/bin/dolphin-launcher)
$XDG_DATA_HOME/applications/dolphin-launcher.desktop
$XDG_DATA_HOME/icons/hicolor/{16x16,24x24,32x32,48x48,64x64,128x128,256x256,512x512}/apps/dolphin-launcher.png
```

**Detail file `dolphin-launcher.desktop`:**
```ini
[Desktop Entry]
Type=Application
Version=1.5
Name=Dolphin Launcher
GenericName=Linux Game Launcher
Comment=Launch and manage PC games on Linux with Proton
Exec=/abs/path/to/.local/share/dolphin-launcher/bin/dolphin-launcher %u
Icon=/abs/path/to/.local/share/icons/hicolor/512x512/apps/dolphin-launcher.png
Terminal=false
Categories=Game;Utility;
Keywords=game;launcher;proton;wine;dolphin;
StartupNotify=true
StartupWMClass=dolphin-launcher
```

- **`Exec=` dan `Icon=` memakai path absolut** (mengadopsi praktik terbaik dari installer resmi Zed): `Exec=` menunjuk langsung ke `$XDG_DATA_HOME/dolphin-launcher/bin/dolphin-launcher` sehingga shortcut jalan meski `~/.local/bin` belum masuk `$PATH` sesi desktop, sementara `Icon=` menunjuk langsung ke `$XDG_DATA_HOME/icons/hicolor/512x512/apps/dolphin-launcher.png` sehingga ikon langsung tampil instan di launcher minimal Hyprland/Niri (`wofi`, `rofi`, `fuzzel`, `walker`) tanpa harus relogin atau menunggu icon theme cache (seluruh 8 ukuran `16..512px` tetap dipasang ke `hicolor` untuk kompatibilitas DE GNOME/KDE).
- **Wayland `app_id` & judul jendela (`app/src/window_lifecycle.rs`):** ubah `WindowOptions.app_id` menjadi `Some("dolphin-launcher".to_string())` dan `TitlebarOptions.title` menjadi `Some("Dolphin Launcher".into())` agar dock, taskbar, dan window rules di GNOME, KDE, Hyprland, dan Niri langsung mencocokkan jendela dengan `dolphin-launcher.desktop` dan ikon `dolphin-launcher`.
- **Refresh cache desktop (best-effort):** `install.sh` dan self-updater menjalankan `update-desktop-database "$XDG_DATA_HOME/applications"` serta `gtk-update-icon-cache -f -t "$XDG_DATA_HOME/icons/hicolor"` jika binary tersebut tersedia di sistem, tanpa gagal bila tidak tersedia.
- **Preservasi data lama:** seluruh path runtime (`~/.config/dolphin-launcher`, `~/.local/share/dolphin-launcher`, `~/.cache/dolphin-launcher`, `~/.local/state/dolphin-launcher`) **tidak berubah**.

---

### 4.2 Metadata Build & Perbandingan Versi (`crates/self-updater/build.rs`)

Tambahkan `build.rs` di `crates/self-updater` yang memancarkan konstanta compile-time (menggunakan `option_env!` dengan fallback aman):
- `DOLPHIN_BUILD_COMMIT`: prioritas env `DOLPHIN_BUILD_COMMIT` / `GITHUB_SHA` (dipotong 12 karakter hex lowercase) → fallback `git rev-parse --short=12 HEAD` → fallback `"dev"`.
- `DOLPHIN_BUILD_CHANNEL`: prioritas env `DOLPHIN_BUILD_CHANNEL` (`"stable"` atau `"rolling"`) → fallback `"dev"`.
- `DOLPHIN_BUILD_VERSION`: prioritas env `DOLPHIN_BUILD_VERSION` (untuk `stable`: tag rilis tanpa awalan `v`, mis. `0.2.0`; untuk `rolling`: `<CARGO_PKG_VERSION>-rolling.<short_sha>`, mis. `0.1.0-rolling.e5bdc6b1a2c3`) → fallback `CARGO_PKG_VERSION`.
- `DOLPHIN_BUILD_TIMESTAMP`: prioritas env `DOLPHIN_BUILD_TIMESTAMP` (ISO-8601 UTC) → fallback `""`.

**Aturan deteksi `update_available` (termasuk perpindahan channel silang):**
- **Perpindahan channel (`current_channel` berbeda dari `target_channel`, mis. `rolling` → `stable` atau `stable` → `rolling`):**
  - Jika `current_channel` adalah `"rolling"` dan target adalah `Stable` (atau sebaliknya) dan manifest valid dengan `manifest.commit_sha != current_commit` atau `manifest.channel != current_channel`, maka `update_available = true` (mengizinkan perpindahan kembali dari `rolling` ke `stable` tanpa membuat pengguna terjebak di `rolling` sampai tag SemVer baru rilis).
- **Sesama channel `stable` (`current_channel == "stable"` → `Stable`):** `true` jika `manifest.version` secara SemVer lebih baru dari `current_version` (perbandingan numerik `major.minor.patch` + dukungan pre-release; menormalisasi awalan `v`).
- **Sesama channel `rolling` (`current_channel == "rolling"` → `Rolling`):** `true` jika `manifest.commit_sha` tidak kosong dan berbeda (case-insensitive) dari `current_commit`.
- **Build lokal dev (`current_channel == "dev"`):** cek versi tetap melaporkan `update_available` secara informatif (berdasarkan perbandingan SemVer untuk `Stable` atau `commit_sha != current_commit` untuk `Rolling`), namun aksi install otomatis diblokir oleh `unmanaged_reason` kecuali override pengujian `DOLPHIN_SELF_UPDATE_ALLOW_CUSTOM_PATH=1` diset.

---

### 4.3 Skema Manifest JSON & Arsip Rilis

**Struktur arsip `dolphin-launcher-linux-x86_64.tar.gz`:**
```text
dolphin-launcher/
├── bin/
│   └── dolphin-launcher
├── share/
│   ├── applications/
│   │   └── dolphin-launcher.desktop.in
│   └── icons/
│       └── hicolor/
│           ├── 16x16/apps/dolphin-launcher.png
│           ├── 24x24/apps/dolphin-launcher.png
│           ├── 32x32/apps/dolphin-launcher.png
│           ├── 48x48/apps/dolphin-launcher.png
│           ├── 64x64/apps/dolphin-launcher.png
│           ├── 128x128/apps/dolphin-launcher.png
│           ├── 256x256/apps/dolphin-launcher.png
│           └── 512x512/apps/dolphin-launcher.png
└── VERSION.txt
```

**Skema manifest (`latest.json` untuk `stable`, `rolling.json` untuk `rolling`):**
```json
{
  "schema_version": 1,
  "channel": "stable",
  "version": "0.2.0",
  "tag": "v0.2.0",
  "commit_sha": "e5bdc6b1a2c3",
  "asset_name": "dolphin-launcher-linux-x86_64.tar.gz",
  "download_url": "https://github.com/budicuy/dolphin-launcher/releases/download/v0.2.0/dolphin-launcher-linux-x86_64.tar.gz",
  "sha256": "<64-char lowercase hex>",
  "size_bytes": 34567890,
  "min_glibc": "2.35",
  "published_at": "2026-11-29T05:30:00Z",
  "release_notes": "Ringkasan perubahan rilis..."
}
```

**Konfigurasi URL terpusat (di `crates/self-updater`):**
- `pub const DEFAULT_RELEASE_REPO: &str = "budicuy/dolphin-launcher";`
- Override environment (opsional, untuk migrasi repo/testing):
  - `DOLPHIN_UPDATE_REPO`: mengganti `owner/repo` default.
  - `DOLPHIN_UPDATE_MANIFEST_URL`: mengganti URL manifest penuh secara langsung (mengizinkan `http://127.0.0.1` / `http://localhost` hanya saat override ini diset, demi pengujian lokal end-to-end).
- Resolusi URL default:
  - `Stable` → `https://github.com/{repo}/releases/latest/download/latest.json`
  - `Rolling` → `https://github.com/{repo}/releases/download/rolling/rolling.json`

---

### 4.4 Script Packaging, Installer `curl | sh`, & CLI Flags

#### `scripts/package-release.sh`
- Dipakai bersama oleh GitHub Actions dan developer lokal.
- Menerima argumen/env: `--binary <path>`, `--channel stable|rolling`, `--version <ver>`, `--tag <tag>`, `--commit <sha>`, `--repo <owner/repo>`, `--notes <text>`, `--out-dir <dir>`.
- Mengemas binary + `assets/app_icons/*.png` + template `.desktop.in` menjadi `dolphin-launcher-linux-x86_64.tar.gz`, menghitung `SHA-256` & ukuran byte, dan menghasilkan `SHA256SUMS` + `latest.json` (atau `rolling.json`).

#### `scripts/install.sh` (POSIX `sh`, `#!/usr/bin/env sh`, `set -eu`)
- Contoh penggunaan publik:
  - Stable: `curl -fsSL https://raw.githubusercontent.com/budicuy/dolphin-launcher/main/scripts/install.sh | sh`
  - Rolling (CLI flag atau env var gaya Zed): `curl -fsSL ... | sh -s -- --channel rolling` atau `DOLPHIN_CHANNEL=rolling curl -fsSL ... | sh`
  - Uninstall: `curl -fsSL ... | sh -s -- --uninstall`
- Opsi & env var yang didukung:
  - CLI flags: `--channel stable|rolling` (default `stable`), `--repo <owner/repo>`, `--manifest-url <url>`, `--uninstall`, `--purge-data`.
  - Env vars: `DOLPHIN_CHANNEL`, `DOLPHIN_REPO`, `DOLPHIN_MANIFEST_URL`, `DOLPHIN_BUNDLE_PATH` (opsional untuk memasang langsung dari arsip `.tar.gz` lokal saat ujicoba offline).
- Validasi, keamanan, & UX (menggabungkan kekuatan script Zed + keamanan tambahan):
  - Menghormati `${TMPDIR:-/tmp}` dengan `mktemp -d` dan `trap 'rm -rf "$temp"' EXIT` agar direktori temp selalu bersih meski gagal.
  - Cek OS `Linux` & arsitektur `x86_64` (error ramah jika bukan).
  - Cek utilitas minimal (`curl` atau `wget`, `tar`, `sha256sum` atau `shasum`); **tanpa butuh `jq`, `python`, `zstd`, atau `sudo`**.
  - Parse field JSON manifest (`download_url`, `sha256`, `version`, `commit_sha`) dengan POSIX `sed`/`awk` yang tahan whitespace/newline.
  - Verifikasi `SHA-256` wajib cocok sebelum mengekstrak ke staging dir lalu memindahkan file secara aman ke `$XDG_DATA_HOME/dolphin-launcher/` (tidak menghapus instalasi lama sebelum staging sukses, sehingga gagal unduh/ekstrak tidak merusak instalasi eksisting).
  - **Diagnostik shared library otomatis (`ldd`):** setelah binary terpasang, jalankan cek `ldd` (jika `ldd` tersedia) untuk mendeteksi library `=> not found` dan menampilkan peringatan spesifik nama `.so` yang kurang di sistem minimal.
  - Pasang icon `16..512px`, tulis `dolphin-launcher.desktop` dengan path `Exec=` dan `Icon=` absolut, buat symlink `~/.local/bin/dolphin-launcher`, tulis `meta.json`, dan refresh database desktop/ikon (best-effort).
  - Cek apakah `~/.local/bin` ada di `$PATH`; jika belum, deteksi `$SHELL` (`zsh`, `fish`, atau `bash`) dan cetak perintah tepat sesuai shell pengguna (sambil menekankan bahwa shortcut di menu desktop sudah langsung bisa diklik).

#### Subcommand CLI di `app/src/main.rs` (sebelum masuk `run_tray_supervisor()`)
- `--version` / `-V`: cetak `Dolphin Launcher <version> (<commit>, channel: <channel>)` ke stdout dan exit `0`.
- `--uninstall` (dan flag opsional `--purge-data`):
  - Menghapus `$XDG_DATA_HOME/dolphin-launcher`, symlink `~/.local/bin/dolphin-launcher` (hanya jika mengarah ke install dir Dolphin Launcher), `$XDG_DATA_HOME/applications/dolphin-launcher.desktop`, serta seluruh file `dolphin-launcher.png` di `$XDG_DATA_HOME/icons/hicolor/*/apps/`.
  - Jalankan `update-desktop-database` & `gtk-update-icon-cache` (best-effort).
  - **Cakupan aman `--purge-data` (berlaku identik di `scripts/install.sh --uninstall --purge-data` dan `dolphin-launcher --uninstall --purge-data`, non-interaktif karena `curl | sh` mem-pipe stdin):**
    - Tanpa `--purge-data`: tidak menyentuh data/config `dolphin-launcher` sama sekali.
    - Dengan `--purge-data`: hanya menghapus konfigurasi & cache/runtime launcher (`$XDG_CONFIG_HOME/dolphin-launcher`, `$XDG_CACHE_HOME/dolphin-launcher`, `$XDG_STATE_HOME/dolphin-launcher`, serta subdirektori `runners/`, `runtime/`, `downloads/`, `active-session.json` di `$XDG_DATA_HOME/dolphin-launcher`), **TIDAK PERNAH menghapus `games/` maupun `prefixes/`** (yang berisi instalasi game puluhan GB dan save data Wine/Proton), lalu mencetak lokasi kedua folder tersebut di stdout jika masih ada agar pengguna dapat menghapusnya manual bila benar-benar diinginkan.

---

### 4.5 GitHub Actions Release Workflow (`.github/workflows/release.yml`)

- **Runner:** `ubuntu-22.04` (`glibc 2.35`) — menjamin binary kompatibel lintas distro.
- **Triggers:**
  - `push` tag `v*` → jalur **Stable**.
  - `push` ke `main` dengan `paths-ignore: ['docs/**', '**.md']` → jalur **Rolling** (tidak memicu build berat saat hanya mengubah dokumentasi/spec).
  - `workflow_dispatch` dengan input:
    - `channel`: `rolling` | `stable` (default `rolling`)
    - `tag`: string opsional (wajib diisi dengan format `v*`, mis. `v0.1.0`, saat `channel == stable` dari branch non-tag; gagal cepat bila kosong atau tidak diawali `v`)
    - `overwrite_existing`: boolean (default `false`; hanya jika `true` rilis `stable` dengan tag yang sudah ada boleh ditimpa via `--clobber`, mencegah uji manual tidak sengaja menimpa rilis publik aktif).
- **Langkah utama:**
  1. Checkout + Rust toolchain (`stable`) + cache Cargo (`Swatinem/rust-cache` atau `actions/cache`).
  2. Install dependensi build minimal Ubuntu 22.04 (`libfontconfig1-dev`, `libxcb1-dev`, `libxkbcommon-dev`, `libxkbcommon-x11-dev`, `libasound2-dev`, `libudev-dev`, `libvulkan-dev`, `pkg-config`).
  3. Tentukan metadata build:
     - `stable`: `DOLPHIN_BUILD_CHANNEL=stable`, `DOLPHIN_BUILD_VERSION=<tag tanpa awalan v>`.
     - `rolling`: `DOLPHIN_BUILD_CHANNEL=rolling`, `DOLPHIN_BUILD_VERSION=<CARGO_PKG_VERSION>-rolling.<short_sha>`, `tag=rolling`.
  4. Build binary dengan `DOLPHIN_BUILD_CHANNEL`, `DOLPHIN_BUILD_VERSION`, `DOLPHIN_BUILD_COMMIT`, `DOLPHIN_BUILD_TIMESTAMP` memakai `cargo build --release --bin dolphin-launcher`.
  5. Verifikasi otomatis batas simbol glibc pada binary hasil build (`readelf -V` memastikan max `GLIBC <= 2.35` — gagal cepat jika ada regresi).
  6. Jalankan `scripts/package-release.sh` untuk menghasilkan `.tar.gz`, `SHA256SUMS`, dan `latest.json` / `rolling.json`.
  7. Publish ke GitHub Releases (`permissions: contents: write`):
     - Jalur `stable`: buat release bertag `v*` (ditandai sebagai *Latest*; tolak jika tag sudah ada kecuali `overwrite_existing == true`).
     - Jalur `rolling`: buat/update prerelease bertag tetap `rolling` dengan `--clobber` (menimpa aset & `rolling.json` terbaru, tidak merebut status *Latest* milik rilis stable!).

---

### 4.6 Arsitektur In-App Self-Updater & Handoff Supervisor

#### A. Crate Baru: `crates/self-updater`
Dependensi: hanya memakai workspace dependencies yang sudah ada (`reqwest`, `serde`, `serde_json`, `sha2`, `hex`, `tar`, `flate2`, `tempfile`, `tokio`, `dolphin-domain`).

Tanggung jawab inti:
1. **`BuildInfo::current()`:** ekspos `version`, `commit`, `channel`, `built_at` dari `build.rs`.
2. **`detect_install_environment(current_exe: &Path)`:**
   - Cek `FLATPAK_ID` → `Unmanaged("Managed by Flatpak")`.
   - Cek apakah `DOLPHIN_SELF_UPDATE_ALLOW_CUSTOM_PATH=1` (khusus pengujian) atau apakah `current_exe` berada di direktori writable milik user (khususnya di bawah `$XDG_DATA_HOME/dolphin-launcher/bin/` atau writable install dir yang memiliki `meta.json`).
   - Jika berada di `/usr/local/bin`, `/usr/bin`, atau `target/{debug,release}` (dev build) → `Unmanaged("Installed outside user-managed directory (use your installer or rebuild)")`.
3. **`fetch_manifest(client, channel)`:** ambil & validasi JSON manifest (enforce HTTPS kecuali localhost override), cek `schema_version == 1`, validasi `sha256` 64-hex dan `download_url`.
4. **`download_and_apply_update(client, manifest, install_layout, on_progress)`:**
   - Guard atomik (anti concurrent update, pola sama dengan `AtomicFlagGuard` di `proton_ops.rs`).
   - Buat direktori staging `.staging-<pid>` di dalam install root (filesystem yang sama dengan `bin/dolphin-launcher`).
   - Stream download dengan callback progres (`bytes_downloaded`, `total_bytes`, `speed_bps`) sambil meng-update `Sha256` hasher.
   - Cocokkan hex digest SHA-256; jika mismatch → hapus staging dir & kembalikan error.
   - Ekstrak `.tar.gz` dengan proteksi path traversal (tolak `..`, absolute path, symlink/hardlink berbahaya).
   - Verifikasi `bin/dolphin-launcher` ada & non-empty, set permission `0o755`.
   - Salin binary aktif ke `bin/dolphin-launcher.prev` (backup rollback), lalu lakukan `std::fs::rename(staging_bin, active_bin)` secara atomik. Jika rename gagal, restore dari `.prev` jika perlu dan kembalikan error.
   - Refresh ikon `hicolor` dan `dolphin-launcher.desktop` dari tarball, update `meta.json`, lalu hapus direktori staging.

#### B. Kontrak Domain, Storage, & Backend
- **`crates/domain/src/settings.rs`:**
  - `pub enum UpdateChannel { Stable, Rolling }` (default `Stable`).
  - `pub enum AppUpdateOperationState { Idle, Checking, Downloading { bytes_downloaded: u64, total_bytes: u64, speed_bps: u64 }, Verifying, Applying, ReadyToRestart, Failed(String) }`.
  - `pub struct AppUpdateStatus` (versi/commit aktif, channel, versi/commit terbaru, `update_available`, `release_notes`, `published_at`, `managed_install`, `unmanaged_reason`, `operation`).
  - Tambah ke `GlobalSettings` & `GlobalSettingsPatch`: `update_channel: UpdateChannel`, `auto_check_updates: bool` (default `true`).
- **`crates/storage/src/store.rs`:**
  - Persist `update_channel` (default `"stable"`, backward-compatible via `#[serde(default)]`) dan `auto_check_updates` (default `true`).
  - Jika `config.json` belum pernah menyimpan `update_channel`, baca default awal dari `$XDG_DATA_HOME/dolphin-launcher/meta.json` jika ada (sehingga user yang install lewat `--channel rolling` otomatis langsung berada di channel `Rolling` di dalam UI!).
- **`crates/domain/src/events.rs` & `crates/backend-api/src/lib.rs`:**
  - `BootstrapSnapshot` menyertakan `app_update: AppUpdateStatus`.
  - `BackendEvent::AppUpdateUpdated(AppUpdateStatus)` dan `BackendEvent::RestartForUpdateRequested`.
  - `LauncherBackend` menambah 3 method:
    - `check_app_update(&self) -> BackendFuture<Result<AppUpdateStatus, BackendError>>`
    - `install_app_update(&self) -> BackendFuture<Result<AppUpdateStatus, BackendError>>`
    - `request_restart_for_update(&self) -> BackendFuture<Result<(), BackendError>>`
- **`crates/backend-linux` (`ops/app_update_ops.rs`):**
  - Implementasi ketiga method di atas, memancarkan `BackendEvent::AppUpdateUpdated(...)` secara real-time saat `Checking` → `Downloading` → `Verifying` → `Applying` → `ReadyToRestart` / `Failed`.
  - Sebelum memancarkan `BackendEvent::RestartForUpdateRequested`, cek `running_state == RunningState::Idle` **dan** tidak ada job download aktif/queued di `queue-engine`. Jika masih ada game/download aktif, kembalikan `BackendError::Validation("Close running games and wait for active downloads before restarting to apply the update.")` sementara status tetap bertahan di `ReadyToRestart` agar user bisa klik **Restart Now** setelah selesai bermain/download.
  - Saat `update_global_settings` mengubah `update_channel`, simpan ke config + perbarui `meta.json` (best-effort) dan reset state `update_available` agar UI bisa cek ulang sesuai channel baru.

#### C. Handoff Supervisor (`crates/system-tray/src/lib.rs` & `app/src/window_lifecycle.rs`)
- Tambah konstanta `pub const EXIT_RESTART_FOR_UPDATE: i32 = 43;` di `crates/system-tray`.
- Di `app/src/window_lifecycle.rs`: saat menerima `BackendEvent::RestartForUpdateRequested`, flush file logger, tutup window GPUI secara bersih, dan panggil `std::process::exit(EXIT_RESTART_FOR_UPDATE)`.
- Di `crates/system-tray/src/lib.rs` (`run_tray_supervisor`):
  - Simpan path executable stabil (`exe_path`) saat awal supervisor hidup (strip suffix `" (deleted)"` sebagai pengaman ekstra bila terjadi edge case).
  - Saat `status.code() == Some(EXIT_RESTART_FOR_UPDATE)`: panggil helper `exec_updated_binary(&exe_path)` memakai `std::os::unix::process::CommandExt::exec` dengan argumen asli, menghapus `ENV_UI_CHILD`, `ENV_TRAY_REOPEN`, dan `ENV_SKIP_TRAY_SESSION_TOKEN` sehingga supervisor baru + UI child baru 100% memuat binary versi baru secara in-place tanpa menyisakan proses lama.

---

### 4.7 Desain Pengalaman Pengguna (UI Classic & Gamepad)

1. **Pengecekan Otomatis Saat Startup (Non-Intrusive):**
   - Setelah UI selesai bootstrap (dan `auto_check_updates == true` serta `connectivity != Offline`), UI memicu `check_app_update()` di background sekali per sesi.
   - Jika ditemukan update baru, munculkan toast/notifikasi informatif (memakai sistem toast/notification eksisting): *"Dolphin Launcher `<version>` is available. Open Settings to update."*
   - Gagal jaringan saat startup check **tidak** menampilkan error toast mengganggu (silent log saja); error hanya ditampilkan sebagai toast/status saat user memicu cek manual.
2. **Classic Mode Settings (`ui/src/dynamic_island/panels/settings_panel/`):**
   - Tambahkan bagian **"Launcher Updates"** sejajar dengan kartu Dolphin Proton:
     - Header menampilkan versi & commit aktif (`v0.1.0 · abc1234`) + status pill (`Up to Date`, `Update Available`, `Checking`, `Downloading 45%`, `Verifying`, `Applying`, `Ready to Restart`, `Managed Externally`, `Failed`).
     - Kontrol **Update Channel** (`Stable` / `Rolling` segmented control) dan toggle **Check on Startup**.
     - Jika ada update: tampilkan target versi/commit + ringkasan `release_notes` singkat (max 2–3 baris).
     - Tombol aksi:
       - **Check for Updates** (nonaktif saat operasi sedang berjalan).
       - **Update & Restart** (atau **Switch to Stable/Rolling & Restart** ketika berpindah channel, saat `update_available && managed_install`): menjalankan `install_app_update()`; jika selesai dan tidak ada game/download aktif, langsung panggil `request_restart_for_update()`. Jika ada game/download aktif, tetap aman di status `Ready to Restart` dan tampilkan tombol **Restart Now** dengan catatan bahwa update siap diterapkan setelah game/download selesai.
       - Jika `!managed_install`: tombol install dinonaktifkan dengan keterangan singkat dari `unmanaged_reason`.
3. **Gamepad Mode Settings (`ui/src/gamepad_mode/settings_panel.rs`):**
   - Tambahkan grup **"Launcher Updates"** di panel Settings Gamepad dengan navigasi D-pad/stick penuh (fokus target konsisten untuk Cycle Channel, Toggle Auto-Check, Check for Updates, dan Update & Restart / Restart Now) + progress & status badge yang selaras dengan gaya UI Gamepad.

---

## 5. Strategi Pengujian & Verifikasi

- **`crates/self-updater` unit & integration tests (100% offline):**
  - Parsing manifest `stable` & `rolling`, penolakan HTTP non-localhost, perbandingan SemVer & `commit_sha`.
  - Verifikasi SHA-256 valid vs mismatch (memastikan binary lama tak tersentuh saat mismatch).
  - Proteksi path traversal arsip tar (`../`, absolute path, symlink escape).
  - Atomic replace + pembuatan `dolphin-launcher.prev` rollback backup di `TempDir`.
  - Deteksi `FLATPAK_ID` dan direktori read-only / non-managed.
  - End-to-end test dengan mock HTTP server lokal (`tokio::net::TcpListener` di `127.0.0.1`) untuk siklus penuh check → download → verify → extract → atomic apply → `meta.json` update.
- **`crates/domain`, `crates/storage`, `crates/launcher-settings` tests:**
  - Backward-compatibility deserialisasi `config.json` lama tanpa `update_channel` / `auto_check_updates`.
  - Fallback pembacaan channel awal dari `meta.json`.
  - Diff & patch `GlobalSettingsPatch` untuk `update_channel` dan `auto_check_updates`.
- **`crates/system-tray` tests:**
  - Verifikasi konstanta `EXIT_RESTART_FOR_UPDATE == 43` dan sanitasi path executable.
- **Script & Packaging tests:**
  - `sh -n scripts/install.sh` dan `sh -n scripts/package-release.sh`.
  - Uji sandbox `scripts/install.sh` menggunakan `HOME=<tmpdir>` + mock local HTTP server untuk memastikan file binary, symlink, `.desktop` (path absolut), 8 ukuran icon `hicolor`, `meta.json`, dan `--uninstall` (termasuk preservasi `~/.config/dolphin-launcher`) bekerja sesuai spesifikasi.
- **Verifikasi workspace penuh:** `cargo clippy --workspace --all-targets -- -D warnings` dan `cargo test --workspace`.

---

## 6. Hal yang Diserahkan ke Implementer (*Left to the Builder*)

- Detail visual minor (spacing, warna pill, penempatan persis kartu di dalam scroll list Settings Classic & urutan tab di Gamepad Settings) selama konsisten dengan design tokens GPUI (`dolphin-components`) dan kartu Dolphin Proton eksisting.
- Detil pembungkusan HTTP retry/timeout standar (`reqwest` timeout & user-agent).
- Struktur internal helper parsing JSON di `scripts/install.sh` selama murni POSIX `sh` tanpa dependency eksternal (`jq`/`python`).
- Opsi caching Cargo yang paling cepat di `.github/workflows/release.yml`.
