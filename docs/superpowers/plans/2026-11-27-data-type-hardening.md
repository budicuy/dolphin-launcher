# Data Type Hardening Implementation Plan

> **For agentic workers:** Mode eksekusi default adalah **Swarm-driven** (`gemini-4-hydrogen-low` untuk setiap implementer per wave + 1 verifier `gemini-4-neon-high` di akhir sesuai *Integrasi Workflow Superpowers + Swarm*).

**Goal:** Membereskan seluruh temuan presisi `u64 as f32`, batas prealokasi `Content-Length`, konversi varint aman, enum bertipe (`WuwaQualityTier`, `RunnerMode`), `PathBuf` untuk path internal, serta penyelarasan integer fixed-width (`u8`/`u16`/`libc::rlim_t`) di `dolphin-launcher` dan `dolphin-proton` tanpa merusak kompatibilitas JSON lama.

**Architecture:** Refactor dilakukan berlapis dalam 3 wave tanpa tumpang tindih file: Wave 1 memperbarui `dolphin-proton`, `components`/`cdn-sophon`, dan crate dasar (`domain`, `storage`, `notifications`, `app-state`); Wave 2 memperbarui crate menengah (`game-downloader`, `game-launcher`, `system-tray`, `game-settings-ctrl`, `launcher-settings`, `home-stage`); Wave 3 menyelaraskan `backend-linux` dan `ui`/`app`.

**Tech Stack:** Rust workspace (`dolphin-launcher` GPUI/Tokio/Serde, `dolphin-proton`).

**Spec:** `docs/superpowers/specs/2026-11-27-data-type-hardening-design.md`

## Global Constraints

- 100% kompatibilitas mundur terhadap `config.json`, `active-session.json`, `.state` download, dan `dolphin-native.json` di disk.
- Semua pembagian rasio byte `u64 / u64` yang dikonversi ke `f32` wajib dibagi dalam `f64` terlebih dahulu (`(a as f64 / b as f64).clamp(0.0, 1.0) as f32`).
- Prealokasi buffer `sophon_worker.rs` wajib dibatasi maksimal `MAX_PREALLOC_BYTES = 16 * 1024 * 1024` (16 MiB) dengan `usize::try_from`.
- Seluruh UI tetap mematuhi DesignTokens (0 literal `hsla`/`rgb`/`rgba`/`px` di luar `components/src/tokens.rs`).
- Semua `cargo clippy --all-targets -- -D warnings` dan `cargo test` wajib lulus bersih.

## Review Focus

- `config.json` lama dengan `"wuwa_quality": ""` atau `"sd"`/`"hd"`/`"uhd"`, `"download_workers": 6`, `"schema_version": 1`, `"sort_order": 0`: wajib deserialisasi mulus tanpa error (diuji di Task 3).
- Header `Content-Length: u64::MAX` di `sophon_worker.rs` dan varint korup (`> usize::MAX` atau melebihi panjang buffer) di `cdn-sophon`: wajib tidak pernah panic/OOM (diuji di Task 2 & Task 4).
- Rasio download > 16.7 MB (mis. 50 GB) dan grafik NVMe > 16.7 MB/s: wajib mempertahankan presisi penuh via `f64` (diuji di Task 2 & Task 4).
- Persentase `0.996` pada `downloads_panel.rs`: wajib dibulatkan ke `100%` (`pct: u8` + `.round()`), bukan terpotong jadi `99%` (diuji di Task 5 & Task 7).
- Exit code proses Wine di luar `0..=255` (mis. `258` atau `-1`) di `dolphin-proton/src/main.rs`: wajib menjaga 8-bit bawah `(code & 0xff) as u8` (diuji di Task 1).

---

### Task 1: Penguatan Tipe di `dolphin-proton`

**Files:**
- Modify: `/home/budicuy/Dokumen/PROJEK/dolphin-proton/src/config.rs`
- Modify: `/home/budicuy/Dokumen/PROJEK/dolphin-proton/src/rules.rs`
- Modify: `/home/budicuy/Dokumen/PROJEK/dolphin-proton/src/doctor.rs`
- Modify: `/home/budicuy/Dokumen/PROJEK/dolphin-proton/src/main.rs`
- Modify: `/home/budicuy/Dokumen/PROJEK/dolphin-proton/tests/*.rs` (jika merujuk field yang berubah)

**Interfaces:**
- Produces:
  - `RunnerMode` enum (`#[serde(rename_all = "lowercase")] pub enum RunnerMode { Native }`)
  - `ProtonNativeManifest::{schema_version: u8, runner_mode: RunnerMode}`
  - `EnsureFileRule::{if_exists_rel: PathBuf, create_rel: PathBuf}`
  - `doctor::{MIN_GLIBC_VERSION: (u16, u16), parse_glibc_version(&str) -> Option<(u16, u16)>, find_host_lib(&str) -> Option<PathBuf>}`
  - `main.rs`: `TARGET_NOFILE_SOFT: libc::rlim_t`, `raise_nofile_limit(libc::rlim_t) -> Option<libc::rlim_t>`, `exit_code_from_i32(code: i32) -> ExitCode` memakai `(code & 0xff) as u8`.

- [ ] **Step 1:** Tulis/perbarui test di `dolphin-proton` untuk `RunnerMode` deserialization, `parse_glibc_version` `(u16, u16)`, dan `exit_code_from_i32(258) == ExitCode::from(2)` / `exit_code_from_i32(-1) == ExitCode::from(255)`.
- [ ] **Step 2:** Implementasikan perubahan di `src/{config,rules,doctor,main}.rs`.
- [ ] **Step 3:** Verifikasi `cd /home/budicuy/Dokumen/PROJEK/dolphin-proton && cargo clippy --all-targets -- -D warnings && cargo test`.

---

### Task 2: Fix Presisi `charts.rs` & Safe Varint di `cdn-sophon`

**Files:**
- Modify: `/home/budicuy/Dokumen/PROJEK/dolphin-launcher/components/src/charts.rs`
- Modify: `/home/budicuy/Dokumen/PROJEK/dolphin-launcher/crates/cdn-sophon/src/lib.rs`

**Interfaces:**
- Produces: Perhitungan `f64` ratio pada `ThroughputChartGeometry::compute` dan `usize::try_from` pada `skip_field` & `read_length_delimited`.

- [ ] **Step 1:** Tulis unit test untuk rasio NVMe > 16.7 MB/s di `components/src/charts.rs` dan test varint length overflow di `crates/cdn-sophon/src/lib.rs`.
- [ ] **Step 2:** Implementasikan perubahan di kedua file.
- [ ] **Step 3:** Verifikasi `cargo clippy -p dolphin-components -p dolphin-cdn-sophon --all-targets -- -D warnings && cargo test -p dolphin-components -p dolphin-cdn-sophon`.

---

### Task 3: Domain (`WuwaQualityTier`, `u8`/`u16`, `is_version_synced`), Storage, Notifications, & App-State

**Files:**
- Modify: `/home/budicuy/Dokumen/PROJEK/dolphin-launcher/crates/domain/src/settings.rs`
- Modify: `/home/budicuy/Dokumen/PROJEK/dolphin-launcher/crates/domain/src/library.rs`
- Modify: `/home/budicuy/Dokumen/PROJEK/dolphin-launcher/crates/domain/src/lib.rs`
- Modify: `/home/budicuy/Dokumen/PROJEK/dolphin-launcher/crates/storage/src/store.rs`
- Modify: `/home/budicuy/Dokumen/PROJEK/dolphin-launcher/crates/storage/src/fs_ops.rs`
- Modify: `/home/budicuy/Dokumen/PROJEK/dolphin-launcher/crates/notifications/src/state.rs`
- Modify: `/home/budicuy/Dokumen/PROJEK/dolphin-launcher/crates/app-state/src/session.rs`

**Interfaces:**
- Produces:
  - `WuwaQualityTier { Sd, Hd, Uhd }` (`ALL`, `as_str`, `label`, `from_str_lossy`, `Display`)
  - `InstallSettings::wuwa_quality: Option<WuwaQualityTier>`
  - `InstallSettingPatch::wuwa_quality: Option<Option<WuwaQualityTier>>`
  - `GlobalSettings::download_workers: u8`, `GlobalSettingsPatch::download_workers: Option<u8>`
  - `InstallCard::sort_order: u16`, `PersistedInstall::sort_order: u16`
  - `ConfigFileSchema::schema_version: u8`
  - `pub fn is_version_synced(version: &str) -> bool`
  - `NotificationState::unread_count: u16`, `unread_count(&self) -> u16`, `SessionStore::unread_count(&self) -> u16`.

- [ ] **Step 1:** Tulis unit test untuk `WuwaQualityTier`, backward-compat JSON `config.json` (`wuwa_quality`, `download_workers: u8`, `schema_version: u8`, `sort_order: u16`), `is_version_synced`, dan `unread_count: u16`.
- [ ] **Step 2:** Implementasikan seluruh perubahan di 4 crate tersebut.
- [ ] **Step 3:** Verifikasi `cargo clippy -p dolphin-domain -p dolphin-storage -p dolphin-notifications -p dolphin-app-state --all-targets -- -D warnings && cargo test -p dolphin-domain -p dolphin-storage -p dolphin-notifications -p dolphin-app-state`.

---

### Task 4: Downloader (`f64` ratio, `Content-Length` cap, `u8` workers, `PathBuf`) & Launcher/Tray/Prefix

**Files:**
- Modify: `/home/budicuy/Dokumen/PROJEK/dolphin-launcher/crates/game-downloader/src/lib.rs`
- Modify: `/home/budicuy/Dokumen/PROJEK/dolphin-launcher/crates/game-downloader/src/sophon_worker.rs`
- Modify: `/home/budicuy/Dokumen/PROJEK/dolphin-launcher/crates/game-downloader/src/pool_and_limiter.rs`
- Modify: `/home/budicuy/Dokumen/PROJEK/dolphin-launcher/crates/game-downloader/src/disk_and_hash.rs`
- Modify: `/home/budicuy/Dokumen/PROJEK/dolphin-launcher/crates/game-launcher/src/lib.rs`
- Modify: `/home/budicuy/Dokumen/PROJEK/dolphin-launcher/crates/game-launcher/tests/launch_plan.rs`
- Modify: `/home/budicuy/Dokumen/PROJEK/dolphin-launcher/crates/system-tray/src/lib.rs`
- Modify: `/home/budicuy/Dokumen/PROJEK/dolphin-launcher/crates/wine-prefix/tests/prefix_ops.rs`

**Interfaces:**
- Consumes: Task 3 (`sort_order: u16`, `download_workers: u8`).
- Produces:
  - `ProgressTracker` progress ratio via `f64`
  - `sophon_worker::MAX_PREALLOC_BYTES = 16 * 1024 * 1024` + `capped_prealloc_capacity(Option<u64>) -> usize`
  - `SharedWorkerPool::{new(u8), set_total_workers(u8)}`
  - `PersistedDownloadState::{install_dir: PathBuf, created_files: Vec<PathBuf>}`
  - `PersistedSessionInfo::{wineprefix: PathBuf, proton_path: PathBuf, executable: PathBuf}`
  - `ProtonNativeManifest::schema_version: u8`.

- [ ] **Step 1:** Tulis unit test untuk `capped_prealloc_capacity(Some(u64::MAX)) == 16 * 1024 * 1024`, presisi progress 50 GB, dan JSON round-trip `PersistedSessionInfo` / `PersistedDownloadState` dengan `PathBuf`.
- [ ] **Step 2:** Implementasikan seluruh perubahan di crate-crate tersebut.
- [ ] **Step 3:** Verifikasi `cargo clippy -p dolphin-game-downloader -p dolphin-game-launcher -p dolphin-system-tray -p dolphin-wine-prefix --all-targets -- -D warnings && cargo test -p dolphin-game-downloader -p dolphin-game-launcher -p dolphin-system-tray -p dolphin-wine-prefix`.

---

### Task 5: Headless Controllers (`game-settings-ctrl`, `launcher-settings`, `home-stage`)

**Files:**
- Modify: `/home/budicuy/Dokumen/PROJEK/dolphin-launcher/crates/game-settings-ctrl/src/lib.rs`
- Modify: `/home/budicuy/Dokumen/PROJEK/dolphin-launcher/crates/launcher-settings/src/lib.rs`
- Modify: `/home/budicuy/Dokumen/PROJEK/dolphin-launcher/crates/home-stage/src/overlays.rs`

**Interfaces:**
- Consumes: Task 3 (`WuwaQualityTier`, `download_workers: u8`, `sort_order: u16`).
- Produces:
  - `resolve_active_wuwa_quality(Option<WuwaQualityTier>, &HashSet<String>) -> Option<WuwaQualityTier>`
  - `GameSettingsController::{active_wuwa_quality: Option<WuwaQualityTier>, pending_quality_download: Option<WuwaQualityTier>}`
  - `build_install_setting_patch(..., wuwa_quality: Option<WuwaQualityTier>, shader_cache_size_gb: u8)`
  - `validate_download_workers(&str) -> Result<u8, &'static str>`, `SettingsInputDiff::download_workers: Option<u8>`
  - `home-stage/src/overlays.rs`: `pct: u8` + `.round()`.

- [ ] **Step 1:** Perbarui/tulis unit test di ketiga crate untuk `Option<WuwaQualityTier>`, `download_workers: u8`, dan `pct: u8`.
- [ ] **Step 2:** Implementasikan perubahan di ketiga crate.
- [ ] **Step 3:** Verifikasi `cargo clippy -p dolphin-game-settings-ctrl -p dolphin-launcher-settings -p dolphin-home-stage --all-targets -- -D warnings && cargo test -p dolphin-game-settings-ctrl -p dolphin-launcher-settings -p dolphin-home-stage`.

---

### Task 6: Penyelarasan `crates/backend-linux`

**Files:**
- Modify: `/home/budicuy/Dokumen/PROJEK/dolphin-launcher/crates/backend-linux/src/lib.rs`
- Modify: `/home/budicuy/Dokumen/PROJEK/dolphin-launcher/crates/backend-linux/src/ops/proton_ops.rs`
- Modify: `/home/budicuy/Dokumen/PROJEK/dolphin-launcher/crates/backend-linux/src/ops/download_ops.rs`
- Modify: `/home/budicuy/Dokumen/PROJEK/dolphin-launcher/crates/backend-linux/src/ops/launch_ops.rs`
- Modify: `/home/budicuy/Dokumen/PROJEK/dolphin-launcher/crates/backend-linux/src/ops/library_ops.rs`
- Modify: `/home/budicuy/Dokumen/PROJEK/dolphin-launcher/crates/backend-linux/src/ops/runner_prefix_ops.rs`
- Modify: `/home/budicuy/Dokumen/PROJEK/dolphin-launcher/crates/backend-linux/tests/*.rs`

**Interfaces:**
- Consumes: Task 3 & Task 4.
- Produces: `ProtonReleaseManifest::schema_version: u8`, `WuwaQualityTier` pada launch/download/library ops, `download_workers: u8`, `sort_order: u16`, dan `PathBuf` untuk `PersistedDownloadState` / `PersistedSessionInfo`.

- [ ] **Step 1:** Selaraskan seluruh ops dan integration tests di `crates/backend-linux`.
- [ ] **Step 2:** Verifikasi `cargo clippy -p dolphin-backend-linux --all-targets -- -D warnings && cargo test -p dolphin-backend-linux`.

---

### Task 7: Penyelarasan `ui/` & `app/` (`f64` ratios, `pct: u8`, `unread_count: u16`, `WuwaQualityTier`)

**Files:**
- Modify: `/home/budicuy/Dokumen/PROJEK/dolphin-launcher/ui/src/dynamic_island/mod.rs`
- Modify: `/home/budicuy/Dokumen/PROJEK/dolphin-launcher/ui/src/dynamic_island/panels/settings_panel/sections.rs`
- Modify: `/home/budicuy/Dokumen/PROJEK/dolphin-launcher/ui/src/dynamic_island/panels/downloads_panel.rs`
- Modify: `/home/budicuy/Dokumen/PROJEK/dolphin-launcher/ui/src/popups/download_wizard/view.rs`
- Modify: `/home/budicuy/Dokumen/PROJEK/dolphin-launcher/ui/src/popups/game_settings/mod.rs`
- Modify: `/home/budicuy/Dokumen/PROJEK/dolphin-launcher/ui/src/popups/game_settings/actions.rs`
- Modify: `/home/budicuy/Dokumen/PROJEK/dolphin-launcher/ui/src/popups/game_settings/tabs/launch_and_tweaks.rs`
- Modify: `/home/budicuy/Dokumen/PROJEK/dolphin-launcher/ui/tests/*.rs`
- Modify: `/home/budicuy/Dokumen/PROJEK/dolphin-launcher/app/` (jika ada test/caller yang terdampak)

**Interfaces:**
- Consumes: Task 3 & Task 5.
- Produces: UI & app tests terkompilasi bersih dengan `f64` ratios pada Proton progress & disk bar, `pct: u8` dengan `.round()`, `unread_count: u16`, dan `Option<WuwaQualityTier>`.

- [ ] **Step 1:** Perbarui seluruh file UI dan test di `ui/` & `app/`.
- [ ] **Step 2:** Verifikasi `cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` + audit raw design tokens.
