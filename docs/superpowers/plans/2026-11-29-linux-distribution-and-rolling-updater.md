# Linux Universal Distribution & In-App Rolling Self-Updater Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Gunakan workflow Swarm-driven default (`gemini-4-hydrogen-low` implementer + `gemini-4-neon-high` verifier) atau `superpowers:subagent-driven-development` / `superpowers:executing-plans` untuk mengeksekusi rencana ini task demi task. Langkah menggunakan sintaks checkbox (`- [ ]`).

**Goal:** Membangun sistem distribusi Linux universal 1 baris (`curl | sh` tanpa `sudo` dengan registrasi XDG `.desktop` + multi-size icon), pipeline rilis GitHub Actions Ubuntu 22.04 (`stable` + `rolling`), serta fitur in-app rolling self-updater pure-Rust lengkap dengan UI Classic & Gamepad dan handoff restart supervisor `system-tray`.

**Architecture:** Paket rilis `.tar.gz` dibangun di Ubuntu 22.04 LTS (`glibc <= 2.35`) bersama manifest `latest.json` (`stable`) dan `rolling.json` (`rolling`). Crate baru `crates/self-updater` menangani metadata build, pengecekan manifest (termasuk perpindahan channel `Rolling ↔ Stable`), streaming download dengan verifikasi `SHA-256`, ekstraksi staging anti-traversal, atomic replace + backup `.prev`, serta CLI `--uninstall`. `backend-linux` mengorkestrasi operasi update & proteksi sesi game/download aktif, `system-tray` menangani `EXIT_RESTART_FOR_UPDATE = 43` via `CommandExt::exec`, dan UI Classic + Gamepad menampilkan status/kontrol update secara konsisten dengan kartu Dolphin Proton.

**Tech Stack:** Rust (edition 2024, workspace eksisting: `reqwest` rustls, `tar`, `flate2`, `sha2`, `hex`, `tempfile`, `tokio`, `serde_json`, `gpui-ce 0.3.0`), POSIX `sh`, GitHub Actions (`ubuntu-22.04`, `gh` CLI).

**Spec:** `docs/superpowers/specs/2026-11-29-linux-distribution-and-rolling-updater-design.md`

## Global Constraints

- **Zero new external Cargo dependencies:** Seluruh kode Rust hanya memakai dependency yang sudah ada di root `Cargo.toml` (`reqwest` rustls, `tar`, `flate2`, `sha2`, `hex`, `tempfile`, `tokio`, `serde`, `serde_json`, `libc`).
- **Archive & POSIX portability:** Paket rilis memakai `.tar.gz` (bukan `.tar.zst`); `scripts/install.sh` wajib murni POSIX `sh` (`#!/usr/bin/env sh`, `set -eu`) tanpa `bash`, `jq`, `python`, `zstd`, atau `sudo`.
- **glibc floor:** Build rilis di `.github/workflows/release.yml` berjalan di `ubuntu-22.04` dan wajib lolos guard `readelf -V` dengan maksimum simbol `GLIBC <= 2.35`.
- **Public branding vs preserved data paths:** Menu desktop, CLI, install dir, dan Wayland `app_id` memakai **Dolphin Launcher** / `dolphin-launcher` (`$XDG_DATA_HOME/dolphin-launcher/`, `~/.local/bin/dolphin-launcher`, `dolphin-launcher.desktop` dengan `Exec=` dan `Icon=` absolut), sedangkan seluruh path runtime eksisting (`~/.config/dolphin-launcher`, `~/.local/share/dolphin-launcher`, `~/.cache/dolphin-launcher`, `~/.local/state/dolphin-launcher`) tetap utuh.
- **Release repo centralization:** Default repo rilis `DEFAULT_RELEASE_REPO = "budicuy/dolphin-launcher"`, dapat di-override lewat `DOLPHIN_UPDATE_REPO` / `DOLPHIN_UPDATE_MANIFEST_URL` (HTTPS wajib kecuali `http://127.0.0.1` / `http://localhost` saat override env aktif).
- **Safety invariants:** Wajib verifikasi `SHA-256` sebelum atomic replace; dilarang restart jika game (`RunningState != Idle`) atau download aktif; `--uninstall --purge-data` dilarang menghapus `games/` dan `prefixes/`.
- **Quality gate:** `cargo clippy --workspace --all-targets -- -D warnings` (0 warning) dan `cargo test --workspace` (semua lulus).

## Review Focus

1. **Perpindahan channel `Rolling → Stable` saat SemVer sama/lebih tinggi:** Binary `0.1.0-rolling.<sha>` yang pindah ke channel `Stable` dengan manifest `0.1.0` wajib melaporkan `update_available = true` agar user tidak terjebak di `rolling` (diuji di Task 3).
2. **Validasi `SHA-256` gagal & serangan path traversal/symlink pada arsip `.tar.gz`:** Download yang korup atau arsip berisi `../` / absolute path / symlink keluar staging wajib ditolak tanpa menimpa binary aktif dan tanpa meninggalkan direktori `.staging-*` (diuji di Task 2 & Task 3).
3. **Backward-compatibility `config.json` lama + fallback `meta.json`:** `config.json` eksisting tanpa `update_channel`/`auto_check_updates` wajib ter-deserialize bersih, dan jika `update_channel` belum tersimpan di `config.json`, backend mewarisi channel dari `meta.json` (diuji di Task 1 & Task 5).
4. **Blokir restart saat game atau download aktif:** `request_restart_for_update()` wajib mengembalikan `BackendError::Validation`, tidak memancarkan `BackendEvent::RestartForUpdateRequested`, dan mempertahankan state `ReadyToRestart` agar user dapat klik **Restart Now** setelah sesi selesai (diuji di Task 5).
5. **Keamanan `--uninstall --purge-data` non-interaktif:** Baik `scripts/install.sh --uninstall --purge-data` maupun `dolphin-launcher --uninstall --purge-data` wajib menghapus file instalasi & config/cache/runtime launcher sambil menjamin folder `games/` dan `prefixes/` tetap utuh serta mencetak lokasinya (diuji di Task 2 & Task 3).

---

## Ringkasan Wave & Kepemilikan File (Untuk Eksekusi Paralel)

- **Wave 1 (Paralel):** Task 1 (Domain, Storage, Backend-API, App-State, Launcher-Settings) || Task 2 (Packaging Script, POSIX Installer, GitHub Actions Workflow, Sandbox Test)
- **Wave 2 (Paralel):** Task 3 (`crates/self-updater` + root `Cargo.toml`) || Task 4 (`crates/system-tray` `EXIT_RESTART_FOR_UPDATE` & `exec`)
- **Wave 3 (Sekuensial):** Task 5 (`crates/backend-linux` ops + `app` CLI flags, `app_id`, & restart handoff)
- **Wave 4 (Paralel):** Task 6 (Startup check + Classic Settings UI) || Task 7 (Gamepad Settings UI)

---

### Task 1: Domain Models, Storage Persistence, Backend-API, App-State, & Launcher-Settings Contracts

**Files:**
- Modify: `crates/domain/src/settings.rs`
- Modify: `crates/domain/src/events.rs`
- Modify: `crates/backend-api/src/lib.rs`
- Modify: `crates/storage/src/store.rs`
- Modify: `crates/app-state/src/session.rs`
- Modify: `crates/app-state/src/dispatcher.rs`
- Modify: `crates/launcher-settings/src/lib.rs`
- Modify: `crates/backend-linux/src/lib.rs` (hanya field `app_update: AppUpdateStatus::default()` pada literal `BootstrapSnapshot` agar kompilasi hijau di Wave 1)
- Modify: `ui/src/entities/dispatcher.rs` (match arm `AppUpdateUpdated` & `RestartForUpdateRequested`)
- Modify: `app/src/lib.rs` (hydrating `app_update` dari `BootstrapSnapshot` ke `SessionEntity`)
- Modify: `ui/tests/common/mod.rs` dan test literal `BootstrapSnapshot` / `GlobalSettings` yang terdampak

**Interfaces:**
- Consumes: tipe eksisting `GlobalSettings`, `GlobalSettingsPatch`, `BootstrapSnapshot`, `BackendEvent`, `LauncherBackend`, `PersistedGlobalSettings`, `SessionState`.
- Produces:
  - `dolphin_domain::{UpdateChannel, AppUpdateOperationState, AppUpdateStatus}`:
    - `UpdateChannel`: `Stable` (default), `Rolling`, dengan `as_str(&self) -> &'static str`, `label(&self) -> &'static str`, `from_str_lossy(&str) -> Option<Self>`.
    - `AppUpdateOperationState`: `Idle` (default), `Checking`, `Downloading { bytes_downloaded: u64, total_bytes: u64, speed_bps: u64 }`, `Verifying`, `Applying`, `ReadyToRestart`, `Failed(String)`.
    - `AppUpdateStatus`: `current_version: String`, `current_commit: String`, `current_channel: String`, `channel: UpdateChannel`, `latest_version: Option<String>`, `latest_commit: Option<String>`, `update_available: bool`, `is_channel_switch: bool`, `release_notes: Option<String>`, `published_at: Option<String>`, `managed_install: bool`, `unmanaged_reason: Option<String>`, `operation: AppUpdateOperationState`.
  - `GlobalSettings` & `GlobalSettingsPatch`: field `update_channel: UpdateChannel` / `Option<UpdateChannel>` dan `auto_check_updates: bool` / `Option<bool>` (default `true`).
  - `PersistedGlobalSettings`: `update_channel: Option<PersistedUpdateChannel>` (default `None`, agar backend tahu kapan harus fallback ke `meta.json`, sementara `to_domain()` fallback ke `UpdateChannel::Stable`) dan `auto_check_updates: bool` (default `true`).
  - `BootstrapSnapshot::app_update: AppUpdateStatus`.
  - `BackendEvent::AppUpdateUpdated(AppUpdateStatus)` dan `BackendEvent::RestartForUpdateRequested`.
  - `LauncherBackend` trait methods (dengan default stub `Box::pin(std::future::ready(Ok(...)))` agar semua mock test tetap terkompilasi tanpa duplikasi):
    - `fn check_app_update(&self) -> BackendFuture<Result<AppUpdateStatus, BackendError>>`
    - `fn install_app_update(&self) -> BackendFuture<Result<AppUpdateStatus, BackendError>>`
    - `fn request_restart_for_update(&self) -> BackendFuture<Result<(), BackendError>>`
  - `SessionState::app_update: AppUpdateStatus` dan `SessionState::restart_for_update_nonce: u64`.
  - `LauncherSettingsState::update_channel(&self) -> UpdateChannel`, `set_update_channel(&mut self, channel: UpdateChannel) -> Option<GlobalSettingsPatch>`, `auto_check_updates(&self) -> bool`, `set_auto_check_updates(&mut self, enabled: bool) -> Option<GlobalSettingsPatch>`.

- [ ] **Step 1: Tulis unit test gagal untuk domain, storage backward-compat, app-state dispatcher, dan launcher-settings**

Tambahkan test di:
- `crates/domain/src/settings.rs`: `update_channel_parsing_and_global_defaults` memverifikasi `UpdateChannel::from_str_lossy("rolling") == Some(UpdateChannel::Rolling)`, `GlobalSettings::default().update_channel == UpdateChannel::Stable`, dan `GlobalSettings::default().auto_check_updates == true`.
- `crates/storage/src/store.rs` (atau `crates/storage/tests/storage_ops.rs`): `persisted_global_settings_legacy_json_defaults_update_fields` memverifikasi JSON `config.json` lama tanpa `update_channel` & `auto_check_updates` ter-deserialize dengan `update_channel == None`, `auto_check_updates == true`, dan `to_domain().update_channel == UpdateChannel::Stable`.
- `crates/app-state/src/dispatcher.rs`: `dispatch_app_update_and_restart_nonce_updates_session` memverifikasi `BackendEvent::AppUpdateUpdated(status)` memperbarui `session.app_update` dan mengembalikan `DispatchTarget::Session`, serta `BackendEvent::RestartForUpdateRequested` menaikkan `session.restart_for_update_nonce` sebesar `1` dan mengembalikan `DispatchTarget::Session`.
- `crates/launcher-settings/src/lib.rs`: `test_launcher_settings_update_channel_and_auto_check_patches` memverifikasi perubahan `set_update_channel(UpdateChannel::Rolling)` dan `set_auto_check_updates(false)` menghasilkan `GlobalSettingsPatch` yang tepat dan no-op saat nilainya sama.

- [ ] **Step 2: Jalankan test untuk memastikan gagal kompilasi/fail**

Run: `cargo test -p dolphin-domain -p dolphin-storage -p dolphin-app-state -p dolphin-launcher-settings`
Expected: FAIL karena `UpdateChannel`, `AppUpdateStatus`, dan method baru belum didefinisikan.

- [ ] **Step 3: Implementasikan kontrak domain, storage, backend-api, app-state, launcher-settings, dan sinkronkan call sites**

- Tambahkan `UpdateChannel`, `AppUpdateOperationState`, `AppUpdateStatus` serta field baru `GlobalSettings` & `GlobalSettingsPatch` di `crates/domain/src/settings.rs` dan re-export di `crates/domain/src/lib.rs`.
- Tambahkan `app_update: AppUpdateStatus` di `BootstrapSnapshot` dan varian `AppUpdateUpdated(AppUpdateStatus)` + `RestartForUpdateRequested` di `crates/domain/src/events.rs`.
- Tambahkan 3 method baru dengan default impl di `crates/backend-api/src/lib.rs`.
- Tambahkan `PersistedUpdateChannel` (`#[serde(rename_all = "snake_case")]`) dan field `update_channel: Option<PersistedUpdateChannel>` (`#[serde(default, skip_serializing_if = "Option::is_none")]`) + `auto_check_updates: bool` (`#[serde(default = "default_auto_check_updates")]`) di `crates/storage/src/store.rs`.
- Tambahkan `pub app_update: AppUpdateStatus` dan `pub restart_for_update_nonce: u64` di `crates/app-state/src/session.rs`, tangani event di `crates/app-state/src/dispatcher.rs` dan `ui/src/entities/dispatcher.rs`, serta hydrate `app_update` di `app/src/lib.rs`.
- Tambahkan diff, patch, dan accessor `update_channel` & `auto_check_updates` di `crates/launcher-settings/src/lib.rs`.
- Perbarui semua struct literal `BootstrapSnapshot` & `GlobalSettings` di workspace agar kompilasi bersih.

- [ ] **Step 4: Jalankan verifikasi test & clippy lintas crate terdampak**

Run: `cargo test -p dolphin-domain -p dolphin-backend-api -p dolphin-storage -p dolphin-app-state -p dolphin-launcher-settings && cargo check --workspace --all-targets`
Expected: Semua test PASS dan `cargo check --workspace --all-targets` exit 0.

- [ ] **Step 5: Commit**

```bash
git add crates/domain crates/backend-api crates/storage crates/app-state crates/launcher-settings crates/backend-linux/src/lib.rs ui/src/entities/dispatcher.rs app/src/lib.rs ui/tests
git commit -m "feat(domain): add app update status, channel settings, and backend contracts"
```

---

### Task 2: Packaging Script, POSIX `curl | sh` Installer, Ubuntu 22.04 Release Workflow, & Sandbox Tests

**Files:**
- Create: `scripts/package-release.sh`
- Create: `scripts/install.sh`
- Create: `scripts/test_install_sandbox.sh`
- Create: `.github/workflows/release.yml`

**Interfaces:**
- Consumes: `assets/app_icons/{16x16,24x24,32x32,48x48,64x64,128x128,256x256,512x512}.png`, binary `target/release/dolphin-launcher`.
- Produces:
  - `scripts/package-release.sh --binary <path> --channel <stable|rolling> --version <ver> --tag <tag> --commit <sha> --repo <owner/repo> --out-dir <dir> [--notes <text>]` menghasilkan `dolphin-launcher-linux-x86_64.tar.gz`, `SHA256SUMS`, dan `latest.json` (untuk `stable`) / `rolling.json` (untuk `rolling`).
  - `scripts/install.sh` mendukung CLI flags (`--channel`, `--repo`, `--manifest-url`, `--uninstall`, `--purge-data`) dan env vars (`DOLPHIN_CHANNEL`, `DOLPHIN_REPO`, `DOLPHIN_MANIFEST_URL`, `DOLPHIN_BUNDLE_PATH`).
  - `.github/workflows/release.yml` membangun & mempublikasikan rilis `stable` (`v*`) dan `rolling` (`main` & `workflow_dispatch`) di runner `ubuntu-22.04` dengan guard `GLIBC <= 2.35`.

- [ ] **Step 1: Tulis script uji sandbox end-to-end gagal (`scripts/test_install_sandbox.sh`)**

Buat `scripts/test_install_sandbox.sh` (executable) yang menguji dengan `HOME=<tmpdir>` + mock HTTP server lokal (`python3 -m http.server` di port ephemeral `127.0.0.1`):
1. Memanggil `scripts/package-release.sh` memakai dummy executable shell script sebagai binary, lalu memverifikasi isi `.tar.gz`, `SHA256SUMS`, dan field wajib pada `latest.json` (`schema_version`, `channel`, `version`, `tag`, `commit_sha`, `download_url`, `sha256`, `size_bytes`, `min_glibc`).
2. Menjalankan `scripts/install.sh --manifest-url http://127.0.0.1:<port>/latest.json` dan memverifikasi:
   - `$HOME/.local/share/dolphin-launcher/bin/dolphin-launcher` executable,
   - symlink `$HOME/.local/bin/dolphin-launcher` menunjuk ke binary tersebut,
   - `$HOME/.local/share/applications/dolphin-launcher.desktop` mengandung `Exec=$HOME/.local/share/dolphin-launcher/bin/dolphin-launcher %u`, `Icon=$HOME/.local/share/icons/hicolor/512x512/apps/dolphin-launcher.png`, dan `StartupWMClass=dolphin-launcher`,
   - ke-8 file icon `hicolor/{16..512}/apps/dolphin-launcher.png` ada,
   - `$HOME/.local/share/dolphin-launcher/meta.json` berisi `"channel": "stable"`.
3. Menguji penolakan `SHA-256` mismatch (manifest dengan hash salah) dan memastikan instalasi eksisting tetap utuh serta tidak ada folder temp tersisa.
4. Membuat file dummy di `$HOME/.config/dolphin-launcher/config.json`, `$HOME/.local/share/dolphin-launcher/games/test.bin`, dan `$HOME/.local/share/dolphin-launcher/prefixes/P1/save.dat`, menjalankan `scripts/install.sh --uninstall`, dan memverifikasi aplikasi terhapus sementara seluruh data `dolphin-launcher` utuh.
5. Menginstall ulang via `DOLPHIN_BUNDLE_PATH=...`, menjalankan `scripts/install.sh --uninstall --purge-data`, dan memverifikasi `config.json` terhapus namun `games/test.bin` dan `prefixes/P1/save.dat` **tetap utuh** serta stdout mencetak lokasi kedua folder tersebut.

- [ ] **Step 2: Jalankan sandbox test untuk memastikan gagal karena script belum dibuat**

Run: `sh scripts/test_install_sandbox.sh`
Expected: FAIL karena `scripts/package-release.sh` dan `scripts/install.sh` belum ada.

- [ ] **Step 3: Implementasikan `scripts/package-release.sh` dan `scripts/install.sh`**

- `scripts/package-release.sh` (POSIX `sh`, `set -eu`):
  - Menyusun staging `dolphin-launcher/{bin/dolphin-launcher,share/applications/dolphin-launcher.desktop.in,share/icons/hicolor/<size>/apps/dolphin-launcher.png,VERSION.txt}`.
  - Membungkus `tar -czf "$out_dir/dolphin-launcher-linux-x86_64.tar.gz" -C "$staging" dolphin-launcher`, menghitung `sha256` & `size_bytes`, menulis `SHA256SUMS` dan JSON manifest (`latest.json` atau `rolling.json`) dengan JSON string escaping aman untuk `release_notes`.
- `scripts/install.sh` (POSIX `sh`, `set -eu`):
  - Mengimplementasikan seluruh perilaku di Spec §4.4: `${TMPDIR:-/tmp}` + `trap` cleanup, cek `Linux` + `x86_64`, fallback `curl`/`wget` dan `sha256sum`/`shasum -a 256`, parser JSON POSIX tanpa `jq`/`python`, verifikasi `SHA-256` sebelum ekstrak staging, swap aman ke `$XDG_DATA_HOME/dolphin-launcher`, cek `ldd` untuk missing `.so`, pemasangan 8 icon `hicolor` + `dolphin-launcher.desktop` dengan `Exec=` dan `Icon=` absolut, symlink `~/.local/bin/dolphin-launcher`, `meta.json`, `update-desktop-database` & `gtk-update-icon-cache` best-effort, petunjuk `$PATH` sesuai `$SHELL` (`zsh`/`fish`/`bash`), serta `--uninstall` dan `--purge-data` aman (menjaga `games/` & `prefixes/`).

- [ ] **Step 4: Implementasikan `.github/workflows/release.yml`**

- Runner `ubuntu-22.04`, `permissions: contents: write`.
- Triggers: `push.tags: ['v*']`, `push.branches: ['main']` dengan `paths-ignore: ['docs/**', '**.md']`, dan `workflow_dispatch` dengan input `channel` (`rolling`/`stable`), `tag` (string opsional), dan `overwrite_existing` (boolean default `false`).
- Langkah: install apt deps GPUI (`libfontconfig1-dev`, `libxcb1-dev`, `libxkbcommon-dev`, `libxkbcommon-x11-dev`, `libasound2-dev`, `libudev-dev`, `libvulkan-dev`, `pkg-config`), resolve metadata (`stable`: tag `v*`, `DOLPHIN_BUILD_VERSION=${tag#v}`; `rolling`: `DOLPHIN_BUILD_VERSION=${pkg_ver}-rolling.${short_sha}`, `tag=rolling`), build `cargo build --release --bin dolphin-launcher`, verifikasi `readelf -V` max `GLIBC <= 2.35`, jalankan `scripts/package-release.sh`, lalu publish via `gh release`:
  - `stable`: tolak bila release untuk tag tersebut sudah ada dan `overwrite_existing != true`; buat/update release bertag `v*` dengan `--latest`.
  - `rolling`: buat/update prerelease bertag `rolling` dengan `--prerelease --clobber` (tidak merebut *Latest*).

- [ ] **Step 5: Verifikasi sintaks & jalankan sandbox test penuh**

Run: `sh -n scripts/package-release.sh && sh -n scripts/install.sh && sh scripts/test_install_sandbox.sh`
Expected: Semua skenario sandbox test PASS (exit 0).

- [ ] **Step 6: Commit**

```bash
git add scripts/package-release.sh scripts/install.sh scripts/test_install_sandbox.sh .github/workflows/release.yml
git commit -m "feat(dist): add release packager, POSIX curl installer, and Ubuntu 22.04 release workflow"
```

---

### Task 3: Pure-Rust `crates/self-updater` Crate

**Files:**
- Modify: `Cargo.toml` (tambah `"crates/self-updater"` ke `members` dan `dolphin-self-updater = { path = "crates/self-updater" }` ke `[workspace.dependencies]`)
- Create: `crates/self-updater/Cargo.toml`
- Create: `crates/self-updater/build.rs`
- Create: `crates/self-updater/src/lib.rs`
- Create: `crates/self-updater/src/version.rs`
- Create: `crates/self-updater/src/manifest.rs`
- Create: `crates/self-updater/src/apply.rs`
- Create: `crates/self-updater/src/uninstall.rs`
- Test: `crates/self-updater/tests/updater_integration.rs`

**Interfaces:**
- Consumes: `dolphin_domain::{UpdateChannel, AppUpdateOperationState, AppUpdateStatus, BackendError}`.
- Produces (`dolphin_self_updater`):
  - `pub const DEFAULT_RELEASE_REPO: &str = "budicuy/dolphin-launcher";`
  - `pub struct BuildInfo { pub version: &'static str, pub commit: &'static str, pub channel: &'static str, pub built_at: &'static str }` dengan `BuildInfo::current() -> Self` dan `format_cli_version(&self) -> String` (`"Dolphin Launcher <version> (<commit>, channel: <channel>)"`).
  - `pub struct InstallLayout { pub data_home: PathBuf, pub bin_dir: PathBuf, pub install_root: PathBuf, pub active_binary: PathBuf, pub backup_binary: PathBuf, pub meta_file: PathBuf, pub symlink_path: PathBuf, pub desktop_file: PathBuf, pub icons_hicolor_dir: PathBuf }` dengan `InstallLayout::resolve_from_env() -> Self` dan `InstallLayout::from_roots(data_home: PathBuf, bin_dir: PathBuf) -> Self`.
  - `pub struct InstallMeta { pub channel: UpdateChannel, pub version: String, pub commit_sha: String, pub managed_by: String, pub updated_at: String }` dengan `read_install_meta(&Path) -> Option<InstallMeta>` dan `write_install_meta(&Path, &InstallMeta) -> Result<(), BackendError>`.
  - `pub enum InstallManageability { Managed, Unmanaged(String) }` dengan `detect_install_manageability(current_exe: &Path, layout: &InstallLayout) -> InstallManageability`.
  - `pub struct ReleaseManifest` (schema_version, channel, version, tag, commit_sha, asset_name, download_url, sha256, size_bytes, min_glibc, published_at, release_notes).
  - `pub struct UpdateEvaluation { pub update_available: bool, pub is_channel_switch: bool }` dengan `evaluate_update(build: &BuildInfo, target_channel: UpdateChannel, manifest: &ReleaseManifest) -> UpdateEvaluation`.
  - `pub fn resolve_manifest_url(channel: UpdateChannel) -> Result<String, BackendError>` dan `pub async fn fetch_manifest(client: &reqwest::Client, channel: UpdateChannel) -> Result<ReleaseManifest, BackendError>`.
  - `pub async fn download_and_apply_update<F>(client: &reqwest::Client, manifest: &ReleaseManifest, layout: &InstallLayout, on_progress: F) -> Result<(), BackendError> where F: FnMut(AppUpdateOperationState) + Send`.
  - `pub struct UninstallReport { pub removed_paths: Vec<PathBuf>, pub preserved_games_dir: Option<PathBuf>, pub preserved_prefixes_dir: Option<PathBuf> }` dengan `pub fn perform_uninstall(layout: &InstallLayout, config_home: &Path, cache_home: &Path, state_home: &Path, purge_data: bool) -> Result<UninstallReport, BackendError>`.

- [ ] **Step 1: Scaffold crate `crates/self-updater` dan tulis test gagal (unit + integration)**

Buat `Cargo.toml` crate (hanya memakai workspace deps eksisting: `dolphin-domain`, `reqwest`, `serde`, `serde_json`, `sha2`, `hex`, `tar`, `flate2`, `tempfile`, `tokio`, `chrono`) dan `build.rs` (memancarkan `DOLPHIN_BUILD_VERSION`, `DOLPHIN_BUILD_COMMIT`, `DOLPHIN_BUILD_CHANNEL`, `DOLPHIN_BUILD_TIMESTAMP`).

Tulis test yang mem-pin seluruh perilaku kunci + Review Focus di `crates/self-updater/tests/updater_integration.rs` & unit tests:
1. `rolling_to_stable_cross_channel_offers_update_even_when_semver_matches`: `BuildInfo { version: "0.1.0-rolling.abc123456789", commit: "abc123456789", channel: "rolling" }` dengan target `UpdateChannel::Stable` dan manifest `version: "0.1.0"` → `update_available == true` dan `is_channel_switch == true`.
2. `stable_semver_and_rolling_commit_comparisons`: `0.1.0` vs `0.2.0` (`true`), `0.2.0` vs `0.2.0` (`false`), `rolling` commit beda (`true`), commit sama (`false`).
3. `rejects_non_https_manifest_and_download_urls_unless_localhost_override`: tolak `http://evil.example/latest.json`, izinkan `http://127.0.0.1:...` saat override.
4. `detect_install_manageability_flags_flatpak_and_system_paths`: cek `FLATPAK_ID` → `Unmanaged`, `/usr/local/bin/dolphin-launcher` → `Unmanaged`, `<layout.active_binary>` → `Managed`.
5. `end_to_end_download_verify_and_atomic_apply_with_rollback_backup`: jalankan `tokio::net::TcpListener` lokal di `127.0.0.1`, sajikan `latest.json` + arsip `.tar.gz` valid (binary baru + desktop template + icon `512x512`), jalankan `fetch_manifest` + `download_and_apply_update`, pastikan:
   - binary aktif terganti isi baru dengan mode `0o755`,
   - `dolphin-launcher.prev` menyimpan isi binary lama,
   - `dolphin-launcher.desktop` (dengan `Exec=` & `Icon=` absolut) dan icon ter-refresh,
   - `meta.json` ter-update,
   - tidak ada direktori `.staging-*` tersisa.
6. `sha256_mismatch_and_tar_path_traversal_leave_active_binary_untouched`: uji dua kasus terpisah (SHA-256 salah & arsip `.tar.gz` berisi entri `../../evil` serta symlink escape) → keduanya kembalikan `Err`, binary aktif tidak berubah, tidak ada `.staging-*` tersisa.
7. `perform_uninstall_and_purge_data_spares_games_and_prefixes`: uji `purge_data = false` (data `dolphin-launcher` utuh) dan `purge_data = true` (`config.json`, `cache`, `state`, `runners/`, `downloads/`, `runtime/` terhapus, sedangkan `games/` dan `prefixes/` tetap utuh dan tercatat di `UninstallReport`).

- [ ] **Step 2: Jalankan test untuk memastikan gagal**

Run: `cargo test -p dolphin-self-updater`
Expected: FAIL karena fungsi implementasi belum dibuat.

- [ ] **Step 3: Implementasikan `version.rs`, `manifest.rs`, `apply.rs`, `uninstall.rs`, dan `lib.rs`**

- `version.rs`: parser SemVer (`major.minor.patch` + pre-release) & `evaluate_update()` mengikuti aturan Spec §4.2 secara persis.
- `manifest.rs`: resolusi URL dari `DEFAULT_RELEASE_REPO` / `DOLPHIN_UPDATE_REPO` / `DOLPHIN_UPDATE_MANIFEST_URL`, validasi HTTPS vs localhost override, validasi `schema_version == 1` dan 64-hex `sha256`.
- `apply.rs`: streaming download `reqwest` dengan progres throttled (`Downloading { bytes_downloaded, total_bytes, speed_bps }`) + incremental `Sha256`, verifikasi hash, ekstraksi tar dengan validasi `Component::Normal` & penolakan symlink/hardlink, staging di dalam `layout.install_root` (filesystem sama, anti `EXDEV`), RAII cleanup staging dir pada error/drop, backup ke `.prev`, atomic `std::fs::rename`, refresh `.desktop` (path `Exec=` & `Icon=` absolut) & icon `hicolor`, `meta.json`, dan best-effort `update-desktop-database` / `gtk-update-icon-cache`.
- `uninstall.rs`: penghapusan file instalasi Dolphin Launcher (cek symlink target sebelum hapus `~/.local/bin/dolphin-launcher`) dan `--purge-data` selektif yang secara eksplisit melewatkan `games/` & `prefixes/`.

- [ ] **Step 4: Jalankan verifikasi test & clippy crate**

Run: `cargo test -p dolphin-self-updater && cargo clippy -p dolphin-self-updater --all-targets -- -D warnings`
Expected: Semua unit & integration test PASS, 0 warning.

- [ ] **Step 5: Commit**

```bash
git add Cargo.toml crates/self-updater
git commit -m "feat(self-updater): implement pure-Rust manifest, atomic apply, and safe uninstall crate"
```

---

### Task 4: Tray Supervisor `EXIT_RESTART_FOR_UPDATE` (`43`) & `exec()` Handoff

**Files:**
- Modify: `crates/system-tray/src/lib.rs`

**Interfaces:**
- Consumes: `run_tray_supervisor()`, `ENV_UI_CHILD`, `ENV_TRAY_REOPEN`, `ENV_SKIP_TRAY_SESSION_TOKEN`.
- Produces:
  - `pub const EXIT_RESTART_FOR_UPDATE: i32 = 43;`
  - `pub fn sanitize_executable_path(path: &Path) -> PathBuf` (menghapus suffix `" (deleted)"` dari `/proc/self/exe` bila terjadi setelah atomic replace).
  - Penanganan `status.code() == Some(EXIT_RESTART_FOR_UPDATE)` di `run_tray_supervisor()` yang memanggil `exec()` ke binary baru dengan argumen asli sambil menghapus `ENV_UI_CHILD`, `ENV_TRAY_REOPEN`, dan `ENV_SKIP_TRAY_SESSION_TOKEN`.

- [ ] **Step 1: Tulis unit test gagal di `crates/system-tray/src/lib.rs`**

Tambahkan test:
- `exit_restart_for_update_constant_and_exe_path_sanitization`: pastikan `EXIT_RESTART_FOR_UPDATE == 43`, `EXIT_RESTART_FOR_UPDATE != EXIT_HIDE_TO_TRAY`, `sanitize_executable_path(Path::new("/home/u/.local/share/dolphin-launcher/bin/dolphin-launcher (deleted)")) == PathBuf::from("/home/u/.local/share/dolphin-launcher/bin/dolphin-launcher")`, dan path normal tidak berubah.
- `build_restart_exec_command_clears_child_env_flags`: pastikan helper `build_restart_exec_command(&exe, &args)` menghasilkan `Command` yang menargetkan `exe` dan menghapus `ENV_UI_CHILD`, `ENV_TRAY_REOPEN`, `ENV_SKIP_TRAY_SESSION_TOKEN` (verifikasi via `cmd.get_envs()`).

- [ ] **Step 2: Jalankan test untuk memastikan gagal**

Run: `cargo test -p dolphin-system-tray`
Expected: FAIL karena `EXIT_RESTART_FOR_UPDATE`, `sanitize_executable_path`, dan `build_restart_exec_command` belum ada.

- [ ] **Step 3: Implementasikan `EXIT_RESTART_FOR_UPDATE`, `sanitize_executable_path`, `build_restart_exec_command`, dan cabang `exec()` di `run_tray_supervisor()`**

- Simpan `let exe = sanitize_executable_path(&std::env::current_exe()?)` di awal `run_tray_supervisor()`.
- Saat `status.code() == Some(EXIT_RESTART_FOR_UPDATE)`: panggil `let err = build_restart_exec_command(&exe, &orig_args).exec();` (pada `#[cfg(unix)]`), cetak error ke stderr dan return `1` hanya jika `exec()` gagal.

- [ ] **Step 4: Jalankan test & clippy**

Run: `cargo test -p dolphin-system-tray && cargo clippy -p dolphin-system-tray --all-targets -- -D warnings`
Expected: PASS, 0 warning.

- [ ] **Step 5: Commit**

```bash
git add crates/system-tray/src/lib.rs
git commit -m "feat(system-tray): handle EXIT_RESTART_FOR_UPDATE via in-place supervisor exec"
```

---

### Task 5: `backend-linux` Self-Update Ops, `app` CLI Flags (`--version`, `--uninstall`), Window `app_id`, & Restart Handoff

**Files:**
- Modify: `crates/backend-linux/Cargo.toml` (tambah `dolphin-self-updater`)
- Modify: `crates/backend-linux/src/state.rs` (tambah `app_update_op_in_progress: AtomicBool`, `app_update_status: Mutex<AppUpdateStatus>`)
- Modify: `crates/backend-linux/src/ops/mod.rs`
- Create: `crates/backend-linux/src/ops/app_update_ops.rs`
- Modify: `crates/backend-linux/src/ops/runner_prefix_ops.rs` (terapkan patch `update_channel` & `auto_check_updates`, sinkron `meta.json` best-effort, reset `update_available` saat channel berubah)
- Modify: `crates/backend-linux/src/lib.rs` (inisialisasi `app_update_status` + fallback channel awal dari `meta.json`, implementasikan 3 method `LauncherBackend`)
- Create: `crates/backend-linux/tests/app_updater_e2e.rs`
- Modify: `app/Cargo.toml` (tambah `dolphin-self-updater`)
- Modify: `app/src/main.rs` (tangani `--version`/`-V` dan `--uninstall` `[--purge-data]` sebelum `run_tray_supervisor()`)
- Modify: `app/src/window_lifecycle.rs` (`app_id: Some("dolphin-launcher".to_string())`, `title: Some("Dolphin Launcher".into())`, observe `restart_for_update_nonce` → flush logger, tutup window, `std::process::exit(EXIT_RESTART_FOR_UPDATE)`)

**Interfaces:**
- Consumes: `dolphin_self_updater::*` (Task 3), `dolphin_system_tray::EXIT_RESTART_FOR_UPDATE` (Task 4), `dolphin_domain::{AppUpdateStatus, UpdateChannel, BackendEvent}` (Task 1).
- Produces:
  - Implementasi penuh `LinuxBackend::{check_app_update, install_app_update, request_restart_for_update}`.
  - CLI `dolphin-launcher --version` / `-V` dan `dolphin-launcher --uninstall [--purge-data]`.
  - Window Wayland `app_id = "dolphin-launcher"`, `title = "Dolphin Launcher"`, serta observer restart otomatis di `app/src/window_lifecycle.rs`.

- [ ] **Step 1: Tulis integration test gagal di `crates/backend-linux/tests/app_updater_e2e.rs`**

Uji skenario berikut memakai `LinuxBackend::with_config(...)` pada `TempDir` + mock HTTP server lokal `127.0.0.1`:
1. `bootstrap_inherits_channel_from_meta_json_when_config_unset`: tulis `meta.json` berchannel `rolling` tanpa `update_channel` di `config.json`, jalankan `bootstrap()`, verifikasi `global_settings.update_channel == UpdateChannel::Rolling` dan `app_update.channel == UpdateChannel::Rolling`.
2. `check_and_install_app_update_emits_lifecycle_events_and_swaps_binary`: jalankan `check_app_update()` → verifikasi `update_available == true`, lalu `install_app_update()` → verifikasi urutan event `AppUpdateUpdated` berakhir di `ReadyToRestart` dan binary aktif terganti.
3. `request_restart_blocked_when_game_running_or_download_active`: set `running_state = RunningState::Running` (dan skenario kedua dengan job aktif di `queue`) → `request_restart_for_update()` mengembalikan `Err(BackendError::Validation(_))`, tidak ada event `RestartForUpdateRequested` yang terkirim, dan status tetap `ReadyToRestart`.
4. `request_restart_emits_event_when_idle_and_ready`: setelah idle & `ReadyToRestart`, `request_restart_for_update()` mengembalikan `Ok(())` dan memancarkan `BackendEvent::RestartForUpdateRequested`.
5. `switching_channel_persists_and_resets_stale_update_state`: `update_global_settings` mengubah `update_channel` → tersimpan ke `config.json`, `app_update.channel` diperbarui, dan `update_available` direset ke `false` sampai cek baru dijalankan.

- [ ] **Step 2: Jalankan test untuk memastikan gagal**

Run: `cargo test -p dolphin-backend-linux --test app_updater_e2e`
Expected: FAIL karena `app_update_ops` belum diimplementasikan.

- [ ] **Step 3: Implementasikan `app_update_ops.rs`, wiring `backend-linux`, dan update `app/src/main.rs` + `app/src/window_lifecycle.rs`**

- Di `crates/backend-linux/src/ops/app_update_ops.rs`: ikuti pola `AtomicFlagGuard` seperti `proton_ops.rs`; simpan manifest hasil check terakhir (atau fetch ulang jika belum ada) untuk `install_app_update()`; cek `running_state == RunningState::Idle` dan `!inner.queue.has_active_or_queued()` sebelum memancarkan `BackendEvent::RestartForUpdateRequested`.
- Di `crates/backend-linux/src/lib.rs`: saat init, jika `schema.global.update_channel.is_none()`, baca `read_install_meta(&layout.meta_file)` untuk menetapkan channel efektif awal.
- Di `app/src/main.rs`: parse argumen CLI sederhana (`--version` / `-V`, `--uninstall` dengan opsional `--purge-data`) **sebelum** `if !is_ui_child_process() { std::process::exit(run_tray_supervisor()); }` sehingga tidak memicu supervisor atau GPUI.
- Di `app/src/window_lifecycle.rs`: ubah `app_id` → `"dolphin-launcher"` dan `title` → `"Dolphin Launcher"`, serta tangani perubahan `sess.restart_for_update_nonce` di observer `deps.session` (flush logger, `remove_window()`, `std::process::exit(EXIT_RESTART_FOR_UPDATE)`).

- [ ] **Step 4: Jalankan verifikasi test & clippy**

Run: `cargo test -p dolphin-backend-linux -p dolphin-app && cargo clippy -p dolphin-backend-linux -p dolphin-app --all-targets -- -D warnings`
Expected: Semua test PASS, 0 warning.

- [ ] **Step 5: Commit**

```bash
git add crates/backend-linux app
git commit -m "feat(backend,app): wire self-updater ops, CLI flags, dolphin-launcher app_id, and restart handoff"
```

---

### Task 6: Startup Background Update Check & Classic Settings "Launcher Updates" UI

**Files:**
- Modify: `ui/src/root_shell/mod.rs`
- Modify: `ui/src/dynamic_island/panels/settings_panel/mod.rs`
- Modify: `ui/src/dynamic_island/panels/settings_panel/sections.rs`

**Interfaces:**
- Consumes: `LauncherBackend::{check_app_update, install_app_update, request_restart_for_update, update_global_settings}`, `SessionState::{app_update, global_settings, running_state}`, `LauncherSettingsState::{update_channel, set_update_channel, auto_check_updates, set_auto_check_updates}`.
- Produces:
  - Cek update background non-intrusive sekali per sesi saat startup di `RootShell` (hanya bila `auto_check_updates && connectivity != Offline`; toast informatif hanya bila `update_available == true`, silent saat error jaringan).
  - Seksi **"Launcher Updates"** di Classic Settings (`settings_panel/sections.rs`) + focus targets & action handlers di `settings_panel/mod.rs`:
    - Versi & commit aktif (`v<version> · <commit>`) + status pill (`Up to Date`, `Update Available`, `Checking`, `Downloading XX%`, `Verifying`, `Applying`, `Ready to Restart`, `Managed Externally`, `Failed`).
    - Channel segmented control (`Stable` / `Rolling`) + toggle `Check on Startup`.
    - Preview `release_notes` singkat saat `update_available`.
    - Tombol **Check for Updates**, **Update & Restart** (atau **Switch to Stable/Rolling & Restart** saat `is_channel_switch`), dan **Restart Now** (saat `ReadyToRestart`), plus keterangan `unmanaged_reason` jika `!managed_install`.

- [ ] **Step 1: Tulis unit test gagal di `ui/src/dynamic_island/panels/settings_panel/mod.rs`**

Tambahkan test (memperluas `MockIslandSettingsBackend` untuk mencatat panggilan `check_app_update`, `install_app_update`, `request_restart_for_update`):
1. `launcher_update_action_label_and_disable_rules`: verifikasi label tombol untuk `update_available && !is_channel_switch` (`"Update & Restart"`), `update_available && is_channel_switch` (`"Switch to Stable & Restart"` / `"Switch to Rolling & Restart"`), `ReadyToRestart` (`"Restart Now"`), serta disabled saat `!managed_install` atau operasi sedang berjalan.
2. `launcher_update_channel_and_auto_check_trigger_global_settings_patch`: verifikasi perubahan channel & toggle `auto_check_updates` di state menghasilkan patch ke backend.

- [ ] **Step 2: Jalankan test untuk memastikan gagal**

Run: `cargo test -p dolphin-ui --lib dynamic_island::panels::settings_panel`
Expected: FAIL karena helper/target baru belum ada.

- [ ] **Step 3: Implementasikan startup check di `RootShell` & seksi "Launcher Updates" di Classic Settings**

- Di `ui/src/root_shell/mod.rs`: tambahkan flag `startup_update_checked: bool`; setelah init/bootstrap jika `auto_check_updates && connectivity != Offline`, spawn 1 async task `backend.check_app_update()`. Bila `Ok(status)` dengan `status.update_available`, push info toast `"Dolphin Launcher <latest_version> is available. Open Settings to update."`. Bila `Err(_)`, abaikan diam-diam tanpa error toast.
- Di `ui/src/dynamic_island/panels/settings_panel/{mod.rs,sections.rs}`: tambahkan `SettingsPanelFocusTarget` untuk kontrol update (`UpdateChannelStable`, `UpdateChannelRolling`, `AutoCheckUpdatesToggle`, `AppCheckUpdate`, `AppInstallOrRestart`), handler klik/Enter untuk **Check for Updates** dan **Update & Restart** (setelah `install_app_update()` selesai `ReadyToRestart`, otomatis panggil `request_restart_for_update()` jika tidak ada game/download aktif; bila tertahan, tampilkan toast ramah dan biarkan tombol berubah jadi **Restart Now**).

- [ ] **Step 4: Jalankan test & clippy**

Run: `cargo test -p dolphin-ui --lib dynamic_island::panels::settings_panel && cargo clippy -p dolphin-ui --all-targets -- -D warnings`
Expected: PASS, 0 warning.

- [ ] **Step 5: Commit**

```bash
git add ui/src/root_shell/mod.rs ui/src/dynamic_island/panels/settings_panel
git commit -m "feat(ui): add startup background update check and Classic Settings Launcher Updates card"
```

---

### Task 7: Gamepad Settings "Launcher Updates" UI

**Files:**
- Modify: `ui/src/gamepad_mode/settings_panel.rs`

**Interfaces:**
- Consumes: `LauncherBackend::{check_app_update, install_app_update, request_restart_for_update, update_global_settings}`, `SessionState::{app_update, global_settings, running_state}`.
- Produces:
  - Grup **"Launcher Updates"** di Gamepad Settings dengan navigasi D-pad/stick penuh:
    - Baris **Update Channel** (cycle `Stable` ↔ `Rolling` lewat A/Left/Right)
    - Baris **Check on Startup** (toggle ON/OFF)
    - Baris **Check for Updates** (aksi manual)
    - Baris **Update & Restart** / **Switch to Stable/Rolling & Restart** / **Restart Now** (dengan progress bar & status badge/unmanaged info).

- [ ] **Step 1: Tulis unit test gagal di `ui/src/gamepad_mode/settings_panel.rs`**

Tambahkan test pada module test eksisting (`MockSettingsBackend`):
1. `gamepad_settings_launcher_updates_rows_and_action_labels`: verifikasi baris/item fokus untuk `UpdateChannel`, `AutoCheckUpdates`, `CheckForUpdates`, dan `InstallOrRestart` tersedia di urutan navigasi Gamepad Settings serta menampilkan label yang tepat untuk `Stable`/`Rolling`/channel-switch/`ReadyToRestart`/`Unmanaged`.

- [ ] **Step 2: Jalankan test untuk memastikan gagal**

Run: `cargo test -p dolphin-ui --lib gamepad_mode::settings_panel`
Expected: FAIL karena item/baris fokus Launcher Updates belum ada.

- [ ] **Step 3: Implementasikan grup "Launcher Updates" di `ui/src/gamepad_mode/settings_panel.rs`**

- Tambahkan item/fokus navigasi yang konsisten dengan grup Dolphin Proton & General yang sudah ada di `settings_panel.rs` (mengikuti gaya focus ring, badge status, dan input D-pad/A/B yang sama persis).
- Hubungkan aksi ke `update_global_settings`, `check_app_update`, `install_app_update`, dan `request_restart_for_update` (dengan pola aman yang sama saat game/download aktif).

- [ ] **Step 4: Jalankan verifikasi penuh workspace**

Run: `cargo test -p dolphin-ui --lib gamepad_mode::settings_panel && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`
Expected: Semua test & clippy PASS (0 warning, 0 failure).

- [ ] **Step 5: Commit**

```bash
git add ui/src/gamepad_mode/settings_panel.rs
git commit -m "feat(ui): add Launcher Updates section to Gamepad Settings"
```
