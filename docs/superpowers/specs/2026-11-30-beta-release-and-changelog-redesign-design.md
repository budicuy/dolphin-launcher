# Desain Sistem Rilis Beta Berversi & Reset Changelog Dolphin Launcher

Tanggal: 2026-11-30  
Status: Disetujui  
Repositori: `budicuy/dolphin-launcher`

---

## 1. Tujuan & Latar Belakang

Dolphin Launcher saat ini masih memakai model rilis ganda **Stable + Rolling**, di mana rilis `rolling` memakai satu tag tetap (`rolling`) yang terus ditimpa otomatis setiap push ke `main` dengan nama arsip generik `dolphin-launcher-linux-x86_64.tar.gz`, serta memiliki `CHANGELOG.md` berisi catatan `[Unreleased]` dari masa pengembangan internal.

Pengguna ingin menyelaraskan sistem rilis, penamaan arsip, dan changelog Dolphin Launcher dengan pola **Dolphin Proton** (`budicuy/dolphin-proton`):
- Menghapus rilis GitHub lama (`rolling`) dan mereset total `CHANGELOG.md` menjadi changelog berversi per rilis mulai dari **`0.1.0` (`First Public Beta release`)**.
- Mengganti channel `Rolling` di seluruh kode, pengaturan UI, skrip instalasi, dan pipeline CI menjadi **`Beta`**.
- Menerapkan penamaan rilis & arsip berversi + bertanggal:
  - Tag Git / GitHub Release: `v0.1.0` (dan seterusnya `vX.Y.Z`)
  - Judul GitHub Release: `Dolphin Launcher v0.1.0 (Beta)` (berstatus `Pre-release` di GitHub)
  - Nama arsip: `Dolphin-Launcher-x86_64-v0.1.0-YYYYMMDD.tar.gz` + checksum `Dolphin-Launcher-x86_64-v0.1.0-YYYYMMDD.tar.gz.sha256` + manifest `beta.json`
- Menjaga kompatibilitas penuh tanpa dependensi `zstd` pada skrip instalasi (`.tar.gz`, sama universalnya dengan skrip `curl | sh` Zed).

---

## 2. Goals, Non-Goals, & Anti-Goals

### Goals
1. **Channel `Beta` & `Stable` yang bersih:** `UpdateChannel` menjadi `Beta` (default selama fase publik beta) dan `Stable`. Seluruh UI Pengaturan Desktop & Gamepad menampilkan `Beta` / `Stable` (tidak ada lagi label `Rolling`).
2. **Migrasi mulus dari instalasi `rolling` lama:** Nilai `"rolling"` di `config.json`, `meta.json`, build lama (`DOLPHIN_BUILD_CHANNEL=rolling`), dan argumen `--channel rolling` di `scripts/install.sh` otomatis dipetakan ke `Beta` tanpa error atau peringatan palsu *channel switch*.
3. **Deteksi update Beta yang deterministik & aman terhadap versi sama bertanggal lebih baru:**
   - Memilih rilis pre-release terbaru melalui GitHub Releases API berdasarkan **(SemVer tertinggi → `published_at` terbaru)**.
   - Memperbarui build lokal jika SemVer lebih baru **atau** SemVer sama tetapi tanggal/waktu rilis lebih baru (`release_date` / `published_at` lebih baru atau commit berbeda tanpa timestamp lebih lama), tanpa pernah melakukan downgrade tak sengaja atau *infinite self-update loop*.
4. **Penamaan arsip & pipeline CI setara Dolphin Proton:** `scripts/package-release.sh` menghasilkan `Dolphin-Launcher-x86_64-<TAG>-<YYYYMMDD>.tar.gz`, `<arsip>.sha256`, dan `beta.json` (atau `latest.json` untuk `stable`). `.github/workflows/release.yml` hanya berjalan saat push tag `v*` atau `workflow_dispatch`, otomatis mengekstrak blok `## [<ver>]` dari `CHANGELOG.md` sebagai body GitHub Release.
5. **Reset `CHANGELOG.md` & pembersihan rilis lama:** Menulis ulang `CHANGELOG.md` khusus untuk `## [0.1.0] - 2026-11-30` (bebas AI-slop, mengikuti *Keep a Changelog 1.1.0*) dan menghapus GitHub Release + tag `rolling` lama di `budicuy/dolphin-launcher`.

### Non-Goals
- Menambahkan dukungan kompresi `.tar.zst` atau dependensi `zstd` pada `install.sh` maupun `crates/self-updater`.
- Mengubah repo terpisah `dolphin-web` pada proyek ini (dicatat sebagai tindak lanjut terpisah agar batas perubahan tetap fokus di `dolphin-launcher`).
- Mempublikasikan rilis Stable (`v1.0.0`) sekarang — jalur `Stable` (`latest.json`) tetap dirawat agar siap pakai saat `v1.0.0` tiba.
- Mengubah `Cargo.toml` package version ke selain `0.1.0` (sudah `0.1.0`).

### Anti-Goals
- **Jangan** membuat tag pointer tambahan (`beta-latest` / `beta`) yang mengotori halaman GitHub Releases.
- **Jangan** memicu auto-release pada setiap push commit biasa ke `main`.
- **Jangan** menyebabkan *self-update loop* akibat selisih waktu antara kompilasi binary (`DOLPHIN_BUILD_TIMESTAMP`) dan pengemasan (`PUBLISHED_AT`) pada build CI yang sama.
- **Jangan** mematahkan test offline / sandbox (`DOLPHIN_UPDATE_MANIFEST_URL`, `DOLPHIN_MANIFEST_URL`, `DOLPHIN_BUNDLE_PATH`).

---

## 3. Batasan & Kendala (Constraints)

1. **Format arsip wajib `.tar.gz`:** Tanpa `zstd`; `install.sh` hanya mengandalkan utilitas POSIX dasar (`sh`, `curl`/`wget`, `tar`, `sha256sum`/`shasum`, `awk`) dengan akselerasi opsional `python3` / `jq` untuk parsing JSON GitHub Releases API dan fallback POSIX `awk`.
2. **Keamanan URL:** `crates/self-updater` tetap mewajibkan HTTPS untuk seluruh endpoint (Releases API, manifest `beta.json`/`latest.json`, dan `download_url`), kecuali `http://127.0.0.1` / `http://localhost` ketika override env test aktif (`DOLPHIN_UPDATE_MANIFEST_URL` atau `DOLPHIN_UPDATE_RELEASES_API_URL`).
3. **Header GitHub API:** Setiap request ke `api.github.com` wajib menyertakan `User-Agent: dolphin-launcher/<version>` dan `Accept: application/vnd.github+json` agar tidak ditolak HTTP 403.
4. **Kompatibilitas GLIBC:** CI tetap build di `ubuntu-22.04` dan mempertahankan cek `GLIBC <= 2.35`.
5. **Konvensi dokumentasi:** `CHANGELOG.md` wajib mematuhi *Keep a Changelog 1.1.0* dan disiplin `no-ai-slop` (tanpa kata terlarang, tanpa em-dash, ringkas & faktual).
6. **Penghapusan rilis lama:** Penghapusan GitHub Release `rolling` dan tag `rolling` (remote & lokal) dilakukan hanya setelah konfirmasi eksplisit dalam rencana eksekusi, dan tidak menghapus tag `v*` lainnya.

---

## 4. Pendekatan yang Dipertimbangkan (Approaches)

### Pendekatan 1 (Dipilih): GitHub Releases API dengan Pemilih Deterministik
- **Mekanisme:** Untuk `UpdateChannel::Beta`, `self-updater` dan `install.sh` memanggil `GET https://api.github.com/repos/{repo}/releases?per_page=20`, memfilter rilis `draft == false && prerelease == true` yang memiliki asset `beta.json`, memilih kandidat terbaik berdasarkan `(SemVer tertinggi, published_at terbaru)`, lalu mengambil `browser_download_url` dari `beta.json` tersebut.
- **Trade-off:** Memerlukan 1 request REST API GitHub per pengecekan update (batas unauthenticated 60 req/jam per IP, aman untuk check saat startup/manual). Imbalannya: halaman GitHub Releases 100% bersih (hanya rilis berversi `v0.1.0`, `v0.1.1`, dst.), identik dengan Dolphin Proton, dan mendukung tie-break tanggal pada versi sama.

### Pendekatan 2 (Ditolak): Rilis Berversi + Tag Pointer `beta-latest`
- **Mekanisme:** Setiap rilis `vX.Y.Z` juga menimpa satu rilis pointer `beta-latest` yang hanya memuat `beta.json` menuju tarball `vX.Y.Z`.
- **Alasan ditolak:** Menyisakan rilis pointer permanen di halaman GitHub Releases (mengulangi pola `rolling` yang justru ingin dibuang pengguna).

---

## 5. Rancangan Teknis Detail

### 5.1 Domain & Storage (`crates/domain`, `crates/storage`, `crates/launcher-settings`)
- **`crates/domain/src/settings.rs`:**
  - `UpdateChannel` menjadi:
    ```rust
    #[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
    pub enum UpdateChannel {
        #[default]
        Beta,
        Stable,
    }
    ```
  - `as_str()`: `Beta => "beta"`, `Stable => "stable"`.
  - `label()`: `Beta => "Beta"`, `Stable => "Stable"`.
  - `from_str_lossy()`: `"beta" | "rolling" => Some(Self::Beta)`, `"stable" => Some(Self::Stable)`.
  - `GlobalSettings::default().update_channel` menjadi `UpdateChannel::Beta` (keputusan desain sementara selama fase beta publik; nanti tinggal diubah ke `Stable` saat `v1.0.0` siap).
- **`crates/storage/src/store.rs`:**
  - `PersistedUpdateChannel` menjadi `Stable` dan `#[serde(alias = "rolling")] Beta`.
  - Saat `PersistedGlobalSettings.update_channel` bernilai `None` dan `meta.json` tidak ada, `to_domain()` mengembalikan `UpdateChannel::Beta`.
  - Config lama berisi `"update_channel": "rolling"` otomatis terbaca sebagai `Beta` dan tersimpan kembali sebagai `"beta"` saat penyimpanan berikutnya.
- **`crates/launcher-settings/src/lib.rs`:**
  - Default & unit test diselaraskan ke `UpdateChannel::Beta` / `UpdateChannel::Stable`.

### 5.2 Self-Updater (`crates/self-updater`)
- **Schema Manifest (`crates/self-updater/src/manifest.rs`):**
  - `ReleaseManifest` tetap `schema_version: 1` dan menambah field opsional:
    ```rust
    #[serde(default)]
    pub release_date: String, // format YYYYMMDD, mis. "20261130"
    ```
  - Menambah env override opsional `DOLPHIN_UPDATE_RELEASES_API_URL` (selain `DOLPHIN_UPDATE_MANIFEST_URL` yang sudah ada) untuk mengarahkan endpoint Releases API ke server mock loopback dalam test.
  - Menambah `resolve_releases_api_url() -> Result<String, BackendError>`:
    - Jika `DOLPHIN_UPDATE_RELEASES_API_URL` terisi, validasi URL (HTTPS atau loopback) dan pakai langsung.
    - Selain itu: `https://api.github.com/repos/{repo}/releases?per_page=20`.
  - `resolve_manifest_url(channel)`:
    - Jika `DOLPHIN_UPDATE_MANIFEST_URL` terisi → kembalikan URL tersebut (untuk kedua channel).
    - Untuk `UpdateChannel::Stable` → `https://github.com/{repo}/releases/latest/download/latest.json`.
    - Untuk `UpdateChannel::Beta` → mengembalikan URL endpoint Releases API (`resolve_releases_api_url()`) atau helper terpisah `fetch_beta_manifest_url(client)` yang memanggil API dengan header `User-Agent: dolphin-launcher/<version>` dan `Accept: application/vnd.github+json`, lalu menjalankan fungsi murni `select_latest_beta_manifest_url(releases: &[GitHubRelease]) -> Option<String>`:
      1. Filter `draft == false && prerelease == true`.
      2. Cari asset dengan `name == "beta.json"` dan `browser_download_url` tidak kosong.
      3. Urutkan kandidat dengan kunci: `(SemVer::parse(&release.tag_name), release.published_at.as_str())` secara menurun (jika `SemVer` sama, `published_at` RFC-3339 UTC paling baru menang; jika `SemVer` tidak valid, ditaruh di bawah kandidat valid).
      4. Validasi `browser_download_url` lewat `validate_url(..., allow_loopback_http, "Manifest URL")` sebelum mengambil JSON `beta.json`.
      5. Jika tidak ada rilis beta yang cocok → kembalikan `BackendError::Network("No beta release manifest found")` yang informatif.
  - `validate_manifest`: tetap memeriksa `schema_version == 1`, `version` tidak kosong, `sha256` 64 hex char, dan `download_url` HTTPS (atau loopback saat override env aktif).

- **Evaluasi Versi & Tie-Break Tanggal (`crates/self-updater/src/version.rs`):**
  - `BuildInfo` tetap membaca `DOLPHIN_BUILD_VERSION`, `DOLPHIN_BUILD_COMMIT`, `DOLPHIN_BUILD_CHANNEL`, `DOLPHIN_BUILD_TIMESTAMP`, dan menambah `release_date: &'static str` dari `option_env!("DOLPHIN_BUILD_DATE").unwrap_or("")` (format `YYYYMMDD`, fallback: 8 digit pertama `YYYYMMDD` yang diekstrak dari `built_at` jika `release_date` kosong).
  - Normalisasi channel saat evaluasi:
    - `normalize_managed_channel(raw)`: `"stable" => Some("stable")`, `"beta" | "rolling" => Some("beta")`, selain itu `None` (mis. `"dev"`).
    - Binary lama dengan `DOLPHIN_BUILD_CHANNEL="rolling"` dianggap sudah berada di channel `"beta"`, sehingga `is_channel_switch` bernilai `false` ketika target channel `UpdateChannel::Beta`.
  - Aturan `evaluate_update(build, target_channel, manifest)`:
    - Jika `is_channel_switch`: sama seperti sebelumnya (`commits_differ || manifest_channel != normalized_build_channel`).
    - Jika `target_channel == UpdateChannel::Stable`: `is_newer_semver(build.version, &manifest.version)`.
    - Jika `target_channel == UpdateChannel::Beta`:
      1. Parse `SemVer(build.version)` dan `SemVer(&manifest.version)`:
         - `cand > cur` → `true`
         - `cand < cur` → `false` (cegah downgrade)
         - `cand == cur` → evaluasi recency versi sama:
           - Ekstrak `cur_date` (`YYYYMMDD` dari `build.release_date` atau `build.built_at`) dan `cand_date` (`YYYYMMDD` dari `manifest.release_date` atau `manifest.published_at`).
           - Jika kedua tanggal valid:
             - `cand_date > cur_date` → `true` (versi sama, tanggal lebih baru → ambil yang lebih baru).
             - `cand_date < cur_date` → `false` (tanggal lebih lama → jangan downgrade).
           - Jika tanggal sama (atau tidak tersedia):
             - Jika `!commits_differ(build.commit, &manifest.commit_sha)` → `false` (build & commit identik pada hari sama → anti *self-update loop*).
             - Jika `commits_differ`: cek timestamp ISO-8601 (`published_at` vs `built_at`); jika keduanya terisi dan `published_at < built_at` → `false` (hindari mundur ke build lebih lama di hari sama), selain itu → `true`.
         - Jika salah satu bukan SemVer valid → fallback `commits_differ`.

### 5.3 Packaging & Installer (`scripts/package-release.sh`, `scripts/install.sh`, `scripts/test_install_sandbox.sh`)
- **`scripts/package-release.sh`:**
  - `--channel` menerima `beta` atau `stable` (`beta` menghasilkan `beta.json`, `stable` menghasilkan `latest.json`).
  - Menambah argumen opsional `--date <YYYYMMDD>` (default `date -u +%Y%m%d`) dan `--published-at <ISO8601>` (default `date -u +"%Y-%m-%dT%H:%M:%SZ"`).
  - Nama arsip: `Dolphin-Launcher-x86_64-${TAG}-${RELEASE_DATE}.tar.gz` (memvalidasi `--tag` tidak kosong).
  - Checksum file: `${ASSET_NAME}.sha256` berisi `<sha256>  <ASSET_NAME>` (menggantikan `SHA256SUMS` agar seragam dengan Dolphin Proton).
  - `VERSION.txt` di dalam tarball memuat `version`, `channel`, `commit`, `tag`, `release_date`, `published_at`.
  - Manifest JSON (`beta.json` / `latest.json`) memuat `"release_date": "<YYYYMMDD>"` dan `"published_at": "<PUBLISHED_AT>"`.
- **`scripts/install.sh`:**
  - Default `CHANNEL="${DOLPHIN_CHANNEL:-beta}"`.
  - Menerima `--channel beta|stable`, serta memetakan `--channel rolling` secara otomatis ke `beta` dengan pesan info.
  - Untuk `beta` (tanpa `DOLPHIN_MANIFEST_URL` / `DOLPHIN_BUNDLE_PATH`):
    - Fetch daftar rilis dari `${DOLPHIN_RELEASES_API_URL:-https://api.github.com/repos/${REPO}/releases?per_page=20}` dengan header `User-Agent: dolphin-launcher-installer` dan `Accept: application/vnd.github+json`.
    - Pilih `browser_download_url` untuk asset `beta.json` dari rilis non-draft `prerelease == true` dengan `(SemVer tertinggi, published_at terbaru)` memakai `python3` jika tersedia, fallback `jq`, lalu fallback POSIX `awk`.
    - Jika tidak ditemukan rilis beta, cetak pesan error yang jelas dan keluar dengan kode non-zero.
  - Untuk `stable`: tetap fetch `https://github.com/${REPO}/releases/latest/download/latest.json`.
  - Ekstraksi tetap `tar -xzf` (`.tar.gz`, nol dependensi `zstd`), verifikasi SHA-256 wajib lolos, `meta.json` menulis `"channel": "$CHANNEL"` (`beta` atau `stable`).
- **`scripts/test_install_sandbox.sh`:**
  - Diperbarui untuk menguji channel `beta` (termasuk alias `--channel rolling`, penamaan `Dolphin-Launcher-x86_64-v0.1.0-YYYYMMDD.tar.gz`, `.sha256`, dan simulasi pemilihan rilis beta via `DOLPHIN_RELEASES_API_URL` dengan server HTTP lokal atau file mock).

### 5.4 GitHub Actions Workflow (`.github/workflows/release.yml`)
- **Trigger:**
  - `push: tags: ['v*']`
  - `workflow_dispatch` dengan input:
    - `channel`: choice `beta` (default) / `stable`
    - `tag`: string opsional berawalan `v` (mis. `v0.1.0`; *keputusan penyusun:* jika dikosongkan pada `workflow_dispatch`, otomatis memakai `v<workspace.package.version>` dari `Cargo.toml`)
    - `release_date`: string opsional `YYYYMMDD` (default `date -u +%Y%m%d`)
    - `overwrite_existing`: boolean (default `false`, mengizinkan rilis ulang tag yang sama dengan commit/tanggal baru)
  - **Hapus** `push: branches: [main]` agar commit biasa ke `main` tidak membuat rilis otomatis.
- **Validasi Tag vs `Cargo.toml` (*keputusan penyusun*):**
  - Tag wajib berawalan `v` diikuti SemVer valid (`vX.Y.Z` atau `vX.Y.Z-<pre>`).
  - Base versi `X.Y.Z` (bagian sebelum `-` setelah menghapus awalan `v`) wajib cocok dengan `[workspace.package].version` di `Cargo.toml` agar tidak pernah terjadi mismatch versi antara tag rilis dan crate workspace (selaras dengan validasi `versions.env` pada Dolphin Proton).
- **Aturan penentuan channel saat `push: tags: ['v*']` (*keputusan penyusun*):**
  - Selama fase beta (`0.x.y`), tag `v0.*` otomatis dirilis di channel `beta` (`Pre-release`, judul `Dolphin Launcher <TAG> (Beta)`, manifest `beta.json`).
  - Tag `v1.*` ke atas tanpa suffix `-beta`/`-alpha`/`-rc` otomatis dirilis di channel `stable` (`Latest`, judul `Dolphin Launcher <TAG>`, manifest `latest.json`); jika mengandung suffix pre-release (mis. `v1.0.0-beta.1`), tetap masuk channel `beta` (`Pre-release`).
- **Sinkronisasi timestamp & tanggal build:**
  - Step `Resolve release metadata` menetapkan `RELEASE_DATE` (`YYYYMMDD`), `BUILD_TIMESTAMP` (`YYYY-MM-DDTHH:MM:SSZ`), dan mengekspor `DOLPHIN_BUILD_CHANNEL`, `DOLPHIN_BUILD_VERSION` (`${TAG#v}`), `DOLPHIN_BUILD_COMMIT` (short 12-char SHA), `DOLPHIN_BUILD_DATE` (`$RELEASE_DATE`), serta `DOLPHIN_BUILD_TIMESTAMP` (`$BUILD_TIMESTAMP`) ke `$GITHUB_ENV` sebelum `cargo build --release`.
  - Step `Package` meneruskan `--date "$RELEASE_DATE"` dan `--published-at "$BUILD_TIMESTAMP"` yang identik ke `scripts/package-release.sh` sehingga binary dan manifest memiliki tanggal & timestamp yang persis sama.
- **Ekstraksi Release Notes dari `CHANGELOG.md`:**
  - Mengadopsi pola Python dari `dolphin-proton/.github/workflows/release.yml`: mengekstrak blok `## [<ver>]` dari `CHANGELOG.md` ke `dist/RELEASE_NOTES.md`, meneruskan isi ke `--notes-file dist/RELEASE_NOTES.md` pada `gh release create` / `gh release edit`.
- **Upload aset & perilaku `overwrite_existing: true` (keputusan pengguna: Opsi A):**
  - Mengunggah tepat 3 file per rilis:
    1. `dist/Dolphin-Launcher-x86_64-<TAG>-<RELEASE_DATE>.tar.gz`
    2. `dist/Dolphin-Launcher-x86_64-<TAG>-<RELEASE_DATE>.tar.gz.sha256`
    3. `dist/beta.json` (untuk `beta`) atau `dist/latest.json` (untuk `stable`)
  - Ketika rilis tag sudah ada dan `overwrite_existing: false` → gagal cepat (*fail fast*) untuk mencegah penimpaan tak sengaja.
  - Ketika rilis tag sudah ada dan `overwrite_existing: true` → CI melakukan `git tag -f "$TAG" "$GITHUB_SHA"` + `git push --force origin "refs/tags/$TAG"` agar Git tag dan source archive GitHub berpindah ke commit terbaru, menghapus aset lama (`.tar.gz`, `.sha256`, `.json`) pada rilis tersebut via `gh release delete-asset`, lalu mengunggah 3 aset baru dan memperbarui judul, flag `--prerelease` / `--latest`, serta `--notes-file dist/RELEASE_NOTES.md` via `gh release edit`.

### 5.5 Pengaturan UI Desktop & Gamepad (`ui/`)
- **`ui/src/dynamic_island/panels/settings_panel/mod.rs` & `sections.rs`:**
  - Rename `SettingsPanelFocusTarget::UpdateChannelRolling` → `UpdateChannelBeta`.
  - Teks tombol channel: `"Beta"` dan `"Stable"` (urutannya `Beta` | `Stable` atau `Stable` | `Beta`, konsisten dengan fokus 2D).
  - Teks aksi channel switch: `"Switch to Beta & Restart"` / `"Switch to Stable & Restart"`.
- **`ui/src/gamepad_mode/settings_panel.rs`, `notifications_panel.rs`, `ui/src/gamepad.rs`:**
  - Seluruh label `Rolling` diganti `Beta` (`"Beta"`, `"Switch to Beta & Restart"`).
- Seluruh test di `ui/`, `crates/app-state/`, `crates/backend-linux/tests/app_updater_e2e.rs`, dan `crates/self-updater/tests/updater_integration.rs` diperbarui dan ditambah kasus baru (tie-break tanggal pada versi sama, alias `"rolling"` → `Beta`, seleksi pre-release dari mock GitHub Releases API, anti-self-update-loop).

### 5.6 Reset `CHANGELOG.md` & Pembersihan GitHub Releases Lama
- **`CHANGELOG.md`:**
  - Dihapus seluruh riwayat `[Unreleased]` lama dan diganti dengan changelog perdana **`## [0.1.0] - 2026-11-30`** bergaya identik dengan [dolphin-proton/CHANGELOG.md](file:///home/budicuy/Dokumen/PROJEK/dolphin-proton/CHANGELOG.md):
    - Paragraf pembuka: `First public beta release of Dolphin Launcher, a native Linux desktop and gamepad-first game launcher built in Rust and GPUI.`
    - Sub-bagian terstruktur di bawah `### Added`:
      - `#### Core Launcher and UI` (Desktop Home Stage + Quick Dock + Dynamic Island, Library page, Gamepad Mode + morph detail + virtual keyboard/D-pad, theme & sound effects, setup wizard, system tray)
      - `#### Supported Official Games and Unified CDN` (`genshin`, `hsr`, `zzz`, `wuwa`, `hi3`, `pgr`, `endfield`, `nte`; unified `crates/game-cdn` Sophon/Kuro/Gryphline/Perfect World; streaming `split_zip_worker` & HTTP Range `direct_file_worker`; resumable queue engine with pause-on-exit preservation)
      - `#### Local Games and Custom Artwork` (`crates/local-game`, `.exe`-only import, Steam Store & optional SteamGridDB artwork search, Appearance tab, safe uninstall guard)
      - `#### Proton, Wine Prefixes, and Self-Updater` (Dolphin Proton auto-download/verify/repair, isolated/shared Wine prefixes, per-game shader cache & env/launch overrides, Beta/Stable self-updater & `install.sh`)
    - `### Requirements` (64-bit Linux `glibc >= 2.35`, Vulkan-capable GPU, Wayland/X11 desktop).
- **Pembersihan GitHub Releases lama:**
  - Menghapus GitHub Release `rolling` (`gh release delete rolling -R budicuy/dolphin-launcher --yes --cleanup-tag`) dan membersihkan tag `rolling` lokal jika ada.

---

## 6. Yang Diserahkan ke Implementer / Builder
- Urutan tombol channel di UI (`Beta` | `Stable` vs `Stable` | `Beta`), selama fokus D-pad/keyboard dan label konsisten di Desktop & Gamepad Mode.
- Detail helper parsing JSON POSIX `awk` fallback di `scripts/install.sh` (selama diuji pada payload GitHub Releases API dengan minimal 3 rilis termasuk draft, stable, dan dua pre-release berversi sama dengan tanggal berbeda).
- Organisasi test helper mock HTTP untuk GitHub Releases API di `crates/self-updater/tests/updater_integration.rs` dan `crates/backend-linux/tests/app_updater_e2e.rs`.
