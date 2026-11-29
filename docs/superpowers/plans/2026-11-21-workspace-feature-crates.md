# Rencana Implementasi Arsitektur Workspace Feature-MVC Crates

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Merombak struktur workspace `dolphin-launcher` dari 6 crate monolitik (`shared/domain`, `backend/*`, `frontend/*`) menjadi arsitektur **Feature-MVC** (`28` feature crates di `crates/`, komponen UI reusable di `components/`, view GPUI tipis di `ui/`, dan binary entrypoint di `app/`) lengkap dengan unit test *co-located* di setiap crate dan tanpa regresi perilaku maupun test (`208` test baseline wajib tetap lulus).

**Architecture:** Seluruh pekerjaan dijalankan secara terisolasi di worktree `.worktrees/workspace-feature-mvc` (branch `feat/workspace-feature-mvc`) agar branch `main` (`2bf38a9`) tetap utuh sebagai referensi. Migrasi dieksekusi bertahap mengikuti DAG dependensi (*Layer 0 → Layer 5*), menjaga `cargo check --workspace` tetap hijau pada setiap commit antara hingga folder legacy `shared/`, `backend/`, dan `frontend/` selesai dihapus bersih.

**Tech Stack:** Rust Edition `2024`, Cargo Workspace (`resolver = "2"`), `gpui-ce 0.3.0`, `gpui_ce_platform 0.3.0`, `tokio`, `reqwest`, `serde`/`serde_json`, `ksni`, `rust-embed`, `image`, `chrono`, `zstd`/`tar`/`flate2`/`xz2`, `sha2`/`md-5`.

**Spec:** `docs/superpowers/specs/2026-11-21-workspace-feature-crates-design.md`

## Global Constraints

- **Strict Acyclic Dependency Graph (DAG):** Tidak boleh ada *circular dependency* antar-crate; arah dependensi mutlak: Layer 0 (`crates/domain`) → Layer 1 (`crates/backend-api`, `crates/storage`) → Layer 2 Feature Crates → Layer 3 (`crates/backend-linux`, `components`) → Layer 4 (`ui`) → Layer 5 (`app`).
- **Zero GPUI in `crates/*`:** Tidak satu pun crate di bawah `crates/` boleh mengimpor `gpui` atau `gpui_platform` (termasuk di `[dev-dependencies]`).
- **MVC Separation:** `crates/<fitur>` hanya berisi Model/State, Controller/Service, dan co-located unit tests (`#[cfg(test)] mod tests` / submodule test); `components/` berisi primitives UI reusable GPUI; `ui/` hanya berisi render view GPUI tipis + `entities/` (`gpui::Entity`) + test GPUI/widget.
- **Zero Regression Contract:** Pertahankan 100% perilaku runtime dan skema JSON disk (`config.json`, `presets.json`, `.dolphin-manifest.json`, `downloads/*.json`, `profile.conf`, `startup-cache-state.json`).
- **Build Policy:** Jangan me-build rilis atau menginstal biner ke sistem (`~/.local/bin/dolphin-launcher`) tanpa perintah eksplisit pengguna.
- **Verification Gate:** Setiap task menguji crate barunya via `cargo test -p <crate>` & `cargo clippy -p <crate> --all-targets -- -D warnings`, dan task akhir memverifikasi `make clippy && make test`.

## Review Focus

- **Embedded Asset & Seed Paths Setelah Pindah Kedalaman Folder:** `crates/game-manifest` memakai `include_str!("../../../manifests/*.json")`, `crates/video-decoder` harus mengubah `../../../../assets/bin/ffmpeg-linux-x86_64.zst` menjadi `../../../assets/bin/ffmpeg-linux-x86_64.zst`, dan `ui/src/assets/mod.rs` mengubah `#[folder = "../../assets"]` menjadi `#[folder = "../assets"]` — kegagalan path menyebabkan error kompilasi atau asset/ffmpeg hilang saat runtime.
- **Re-export Simbol Publik di `crates/backend-linux`, `components`, dan `crates/app-state`:** Test E2E dan view memakai re-export dari crate agregator (mis. `default_http_client`, `ButtonTone`, `EnvPresetOption`, `PROGRESS_THROTTLE_MS`, `pick_game_icon_path`) — lupa me-re-export memutus kompilasi atau menciptakan duplikasi konstanta.
- **Eksklusi Struct GPUI dari Crate Headless (`LauncherWindowDeps`, `*Entity`, `DialogOverlay`):** Struct yang menyimpan `gpui::Entity` atau `Context` tidak boleh ikut terbawa ke `crates/system-tray` maupun `crates/app-state`; pastikan pemisahannya ke `app/src/window_lifecycle.rs` dan `ui/src/entities/`.
- **Penjagaan Kontrak Non-GPUI saat Relokasi Test (`#[cfg(test)]` & `Cargo.toml`):** Jika ada tes dari `frontend/ui_shell/tests/` yang ternyata masih menyentuh `TestAppContext` GPUI, pisahkan bagian GPUI-nya ke `ui/tests/` dan bagian logika murninya ke `crates/<fitur>` tanpa menambahkan `gpui_platform` ke `crates/*`.
- **Sinkronisasi `[workspace.dependencies]` dan `Makefile` Saat Swap Legacy Folders:** Saat memindahkan crate fondasi (`domain`, `backend-api`, `backend-linux`, `ui_kit`, `ui_shell`, `app`), `[workspace.dependencies]`, `WATCH_DIRS` di `Makefile`, dan test feature `test-helpers` harus serempak mengarah ke path baru agar tidak ada crate ganda atau path mati.

---

## Peta Struktur File Target & Urutan Task

1. **Task 1 (Layer 0 & 1a):** `crates/domain` (`shared/domain` + `ButtonTone`), `crates/backend-api` (`backend/api`)
2. **Task 2 (Layer 1b):** `crates/storage` (`paths`, `fs_ops`, `store`, `fast_startup`, `validate_safe_relative_path`, `DolphinManagedManifest`/`load_managed_manifest`, `default_http_client`)
3. **Task 3 (Layer 2 Backend — Manifest & CDN):** `crates/game-manifest`, `crates/cdn-kuro`, `crates/cdn-sophon`
4. **Task 4 (Layer 2 Backend — Queue, Runtime & Proton):** `crates/queue-engine`, `crates/steam-runtime`, `crates/proton-manager`
5. **Task 5 (Layer 2 Backend — Acquisition & Media):** `crates/game-downloader`, `crates/game-import`, `crates/media-cache`
6. **Task 6 (Layer 2 Backend — Prefix, Presets & Launcher):** `crates/wine-prefix` (termasuk helper prefix murni dari `runner_prefix_ops.rs`), `crates/presets` (termasuk helper dropdown/match preset UI), `crates/game-launcher`
7. **Task 7 (Layer 3 Backend):** `crates/backend-linux` (`lib.rs`, `state.rs`, `ops/*`, re-export, tests `linux_backend_e2e` & `startup_profile`), hapus `shared/` dan `backend/`
8. **Task 8 (Layer 2 Frontend):** `crates/notifications` (`ToastNotification`, `NotificationState`, `SessionFileLogger`), `crates/user-profile` (`UserProfile`, `UserProfileStore`, `image`)
9. **Task 9 (Layer 2 Frontend):** `crates/app-state` (`LibraryState`, `QueueState`, `RunnersState`, `SessionState`, `NavigationState`, `dispatcher`, `formatting`, shared helpers, `PROGRESS_THROTTLE_MS`), `crates/game-focus`, `crates/video-decoder` (`RawBgraFrame`, sidecar ffmpeg)
10. **Task 10 (Layer 2 Frontend):** `crates/setup-wizard`, `crates/launcher-settings`
11. **Task 11 (Layer 2 Frontend):** `crates/dynamic-island`, `crates/home-stage`
12. **Task 12 (Layer 2 Frontend & System):** `crates/download-wizard`, `crates/game-settings-ctrl`, `crates/system-tray` (`AfterLaunchController`, `ksni` supervisor tanpa `LauncherWindowDeps`)
13. **Task 13 (Layer 3 UI Kit):** `components/` (pengganti `frontend/ui_kit/` + ekstrak `card.rs` + re-export `ButtonTone`)
14. **Task 14 (Layer 4 UI Views):** `ui/` (pengganti `frontend/ui_shell/`, `assets/`, `entities/`, `root_shell/`, `setup_screen/`, `notifications/`, `dynamic_island/`, `home_stage/`, `popups/`, `tests/`)
15. **Task 15 (Layer 5 Binary & Final Cleanup):** `app/` (pengganti `frontend/app/`, `window_lifecycle.rs`), update final `Cargo.toml` & `Makefile`, hapus `frontend/`, dan verifikasi penuh `make clippy && make test`.

---

### Task 1: Migrasi Layer 0 (`crates/domain`) & Layer 1a (`crates/backend-api`) + `ButtonTone`

**Files:**
- Create: `crates/domain/Cargo.toml`, `crates/domain/src/{lib,catalog,events,library,navigation,queue,settings,button}.rs`, `crates/domain/tests/{button_state_machine,domain_models}.rs`
- Create: `crates/backend-api/Cargo.toml`, `crates/backend-api/src/lib.rs`
- Modify: `Cargo.toml` (`members`, `[workspace.dependencies]` untuk `dolphin-domain` & `dolphin-backend-api`)
- Modify: `frontend/ui_kit/src/button.rs` (sementara re-export `ButtonTone` dari `dolphin_domain` sambil menjaga `ButtonSize`, `Button` tetap jalan)
- Remove: `shared/domain/`, `backend/api/` (hanya setelah seluruh workspace member memakai path `crates/*`)

**Interfaces:**
- Produces: `dolphin_domain::{*, ButtonTone}` (nol dependensi workspace/eksternal; feature `test-helpers = []`), `dolphin_backend_api::{LauncherBackend, BackendFuture}`.

- [ ] **Step 1: Salin & siapkan struktur `crates/domain` dengan `ButtonTone` di `src/button.rs`**

Buat `crates/domain/Cargo.toml` (identik fitur `test-helpers = []`), pindahkan `shared/domain/src/*.rs` ke `crates/domain/src/`, pindahkan `pub enum ButtonTone` dari `frontend/ui_kit/src/button.rs` ke `crates/domain/src/button.rs`, lalu export `pub mod button; pub use button::*;` di `crates/domain/src/lib.rs`. Pindahkan juga `shared/domain/tests/*.rs` ke `crates/domain/tests/` dan pertahankan `#[cfg(test)] mod tests` di `library.rs`.

- [ ] **Step 2: Buat `crates/backend-api` dari `backend/api`**

Buat `crates/backend-api/Cargo.toml` (`dolphin-domain`, `async-channel`) dan salin `backend/api/src/lib.rs` ke `crates/backend-api/src/lib.rs`.

- [ ] **Step 3: Update root `Cargo.toml` dan sementara jaga kompabilitas `frontend/ui_kit`**

Ubah `dolphin-domain` dan `dolphin-backend-api` di `Cargo.toml` `[workspace.dependencies]` agar menunjuk ke `"crates/domain"` dan `"crates/backend-api"`, ganti entri member `"shared/domain"` & `"backend/api"` menjadi `"crates/domain"` & `"crates/backend-api"`, update `frontend/ui_kit/src/button.rs` agar memakai `pub use dolphin_domain::ButtonTone;` (tanpa duplikasi definisi enum), lalu hapus folder `shared/` dan `backend/api/`.

- [ ] **Step 4: Verifikasi tes crate & workspace**

Run: `cargo test -p dolphin-domain -p dolphin-backend-api && cargo check --workspace && cargo clippy -p dolphin-domain -p dolphin-backend-api --all-targets -- -D warnings`  
Expected: `11` tests pass di `dolphin-domain` (`1` inline + `5` + `5`), 0 error/warning di workspace.

- [ ] **Step 5: Commit**

```bash
git add -A
git commit -m "refactor(workspace): migrate domain (with ButtonTone) and backend-api to crates/"
```

---

### Task 2: Ekstraksi Layer 1b `crates/storage`

**Files:**
- Create: `crates/storage/Cargo.toml`, `crates/storage/src/{lib,paths,fs_ops,store,fast_startup,managed_manifest,http_client}.rs`
- Reference: `backend/linux/src/{paths,fs_ops,store,fast_startup}.rs`, `backend/linux/src/sophon.rs` (`validate_safe_relative_path`), `backend/linux/src/game_downloader/disk_and_hash.rs` (`DolphinManagedManifest`, `load_managed_manifest`), `backend/linux/src/runtime.rs:31-42` (`default_http_client`)
- Modify: `Cargo.toml` (tambahkan `"crates/storage"` ke `members` dan `dolphin-storage = { path = "crates/storage" }` ke `[workspace.dependencies]`)

**Interfaces:**
- Consumes: `dolphin_domain`, `serde`, `serde_json`, `reqwest`, `tempfile`
- Produces: `dolphin_storage::{LinuxDirs, LinuxBackendConfig, fs_ops::*, ConfigFileSchema, LinuxConfigStore, StartupSyncCache, StartupSyncState, METADATA_SYNC_TTL_SECS, MEDIA_SYNC_TTL_SECS, POST_RENDER_SYNC_DELAY, validate_safe_relative_path, DolphinManagedManifest, load_managed_manifest, save_managed_manifest, default_http_client}`.

- [ ] **Step 1: Buat `crates/storage/Cargo.toml` dan pindahkan modul penyimpanan**

Tambahkan dependencies: `dolphin-domain`, `serde`, `serde_json`, `reqwest`, `tempfile`. Salin logika dari `paths.rs`, `fs_ops.rs` (beserta `mod tests`), `store.rs`, dan `fast_startup.rs` (beserta `mod tests`) ke `crates/storage/src/`.

- [ ] **Step 2: Ekstrak `validate_safe_relative_path`, `DolphinManagedManifest`/`load_managed_manifest`, dan `default_http_client()` ke `crates/storage`**

Pindahkan `validate_safe_relative_path` dari `backend/linux/src/sophon.rs` ke `fs_ops.rs` (lengkapi unit test path traversal `../` dan absolute path), pindahkan `DolphinManagedManifest` & `load_managed_manifest` / `save_managed_manifest` dari `game_downloader/disk_and_hash.rs` ke `managed_manifest.rs` (+ unit tests), dan pindahkan `default_http_client()` dari `runtime.rs` ke `http_client.rs`. Expose semuanya via `crates/storage/src/lib.rs`.

- [ ] **Step 3: Daftarkan di root `Cargo.toml` dan jalankan tes `crates/storage`**

Run: `cargo test -p dolphin-storage && cargo clippy -p dolphin-storage --all-targets -- -D warnings`  
Expected: Seluruh unit test `fs_ops`, `fast_startup`, `managed_manifest`, `validate_safe_relative_path` lulus, 0 warnings.

- [ ] **Step 4: Commit**

```bash
git add Cargo.toml crates/storage
git commit -m "refactor(storage): extract dolphin-storage crate (paths, fs_ops, store, fast_startup, http_client)"
```

---

### Task 3: Ekstraksi Layer 2 Backend — `crates/game-manifest`, `crates/cdn-kuro`, `crates/cdn-sophon`

**Files:**
- Create: `crates/game-manifest/{Cargo.toml,src/lib.rs,tests/game_manifest.rs}`
- Create: `crates/cdn-kuro/{Cargo.toml,src/lib.rs,tests/kuro_resolver.rs}`
- Create: `crates/cdn-sophon/{Cargo.toml,src/lib.rs,tests/sophon_resolver.rs}`
- Reference: `backend/linux/src/{game_manifest,kuro_cdn,sophon}.rs`, `backend/linux/tests/{game_manifest,kuro_resolver,sophon_resolver}.rs`
- Modify: `Cargo.toml` (`members` & `[workspace.dependencies]`)

**Interfaces:**
- `crates/game-manifest` consumes `dolphin_domain`, `serde`, `serde_json`, `reqwest`, `crates/storage` (`atomic_write_bytes` / dir helpers bila dipakai). Produces `GameManifestRegistry`, `sync_manifests_from_github`, `ManifestIndexFile`. *(Catatan: pastikan `include_str!("../../../manifests/...")` di `src/lib.rs` resolvenya valid dari `crates/game-manifest/src/lib.rs`).*
- `crates/cdn-kuro` & `crates/cdn-sophon` consume `dolphin_domain`, `dolphin_storage` (`validate_safe_relative_path`, `default_http_client`), `reqwest`, `serde`, `serde_json`, `zstd`, `tokio`.

- [ ] **Step 1: Buat `crates/game-manifest` dan pindahkan `tests/game_manifest.rs`**

Buat `Cargo.toml` + `src/lib.rs` dari `backend/linux/src/game_manifest.rs` + test dari `backend/linux/tests/game_manifest.rs` (sesuaikan path test ke `dolphin_game_manifest` + co-located unit test tambahan jika cocok).

- [ ] **Step 2: Buat `crates/cdn-kuro` & `crates/cdn-sophon` dan pindahkan tes resolver-nya**

Migrasi `kuro_cdn.rs` ke `crates/cdn-kuro/src/lib.rs` (+ `tests/kuro_resolver.rs`) dan `sophon.rs` ke `crates/cdn-sophon/src/lib.rs` (mengimpor `validate_safe_relative_path` dari `dolphin_storage` + `tests/sophon_resolver.rs`).

- [ ] **Step 3: Daftarkan ketiga crate di `Cargo.toml` dan verifikasi**

Run: `cargo test -p dolphin-game-manifest -p dolphin-cdn-kuro -p dolphin-cdn-sophon && cargo clippy -p dolphin-game-manifest -p dolphin-cdn-kuro -p dolphin-cdn-sophon --all-targets -- -D warnings`  
Expected: `2` + `4` + `4` tests pass, 0 warnings.

- [ ] **Step 4: Commit**

```bash
git add Cargo.toml crates/game-manifest crates/cdn-kuro crates/cdn-sophon
git commit -m "refactor(backend): extract game-manifest, cdn-kuro, and cdn-sophon crates"
```

---

### Task 4: Ekstraksi Layer 2 Backend — `crates/queue-engine`, `crates/steam-runtime`, `crates/proton-manager`

**Files:**
- Create: `crates/queue-engine/{Cargo.toml,src/lib.rs}`
- Create: `crates/steam-runtime/{Cargo.toml,src/lib.rs,tests/runtime_bootstrap.rs}`
- Create: `crates/proton-manager/{Cargo.toml,src/{lib,catalog,installer}.rs,tests/{proton_catalog,proton_installer}.rs}`
- Reference: `backend/linux/src/{queue,runtime,proton_catalog,proton_installer}.rs`, `backend/linux/tests/{runtime_bootstrap,proton_catalog,proton_installer}.rs`
- Modify: `Cargo.toml`

**Interfaces:**
- `crates/queue-engine` (`dolphin_domain`, `tokio`): `QueueCoordinator`, `JobControl`, dsb.
- `crates/steam-runtime` (`dolphin_domain`, `dolphin_storage`, `dolphin_queue_engine`, `reqwest`, `serde`, `serde_json`, `tar`, `flate2`, `xz2`, `zstd`, `tokio`): `RuntimeManager`, `RuntimeStatus`, dsb. *(pakai `default_http_client()` dari `dolphin_storage`)*.
- `crates/proton-manager` (`dolphin_domain`, `dolphin_storage`, `dolphin_queue_engine`, `reqwest`, `serde`, `serde_json`, `tar`, `flate2`, `xz2`, `zstd`, `sha2`, `tokio`): `ProtonCatalogService`, `RunnerInstallManager` (+ `mod tests` inline dari `proton_installer.rs` + memakai `dolphin_storage::default_http_client` di `proton_catalog.rs` & test).

- [ ] **Step 1: Buat `crates/queue-engine` + co-located unit tests state pause/resume/preempt**

Salin `backend/linux/src/queue.rs` ke `crates/queue-engine/src/lib.rs` dan tambahkan co-located `#[cfg(test)] mod tests` untuk skenario queue pause/resume/cancel/move.

- [ ] **Step 2: Buat `crates/steam-runtime` dan `crates/proton-manager` (memakai `dolphin_storage::default_http_client`)**

Migrasi `runtime.rs` ke `crates/steam-runtime`, serta `proton_catalog.rs` & `proton_installer.rs` ke `crates/proton-manager/src/{catalog,installer}.rs` (mengganti import `crate::runtime::default_http_client` menjadi `dolphin_storage::default_http_client`). Pindahkan ketiga file test resolver/bootstrap/installer.

- [ ] **Step 3: Daftarkan di `Cargo.toml` dan verifikasi**

Run: `cargo test -p dolphin-queue-engine -p dolphin-steam-runtime -p dolphin-proton-manager && cargo clippy -p dolphin-queue-engine -p dolphin-steam-runtime -p dolphin-proton-manager --all-targets -- -D warnings`  
Expected: `3` runtime tests + `6` proton_catalog tests + `14` proton_installer tests + unit tests `proton_installer` & `queue-engine` semuanya lulus, 0 warnings.

- [ ] **Step 4: Commit**

```bash
git add Cargo.toml crates/queue-engine crates/steam-runtime crates/proton-manager
git commit -m "refactor(backend): extract queue-engine, steam-runtime, and proton-manager crates"
```

---

### Task 5: Ekstraksi Layer 2 Backend — `crates/game-downloader`, `crates/game-import`, `crates/media-cache`

**Files:**
- Create: `crates/game-downloader/{Cargo.toml,src/{lib,disk_and_hash,kuro_worker,pool_and_limiter,sophon_worker}.rs,tests/game_downloader.rs}`
- Create: `crates/game-import/{Cargo.toml,src/lib.rs}`
- Create: `crates/media-cache/{Cargo.toml,src/lib.rs,tests/media_cache.rs}`
- Reference: `backend/linux/src/game_downloader/*`, `backend/linux/src/{game_import,media_cache}.rs`, `backend/linux/src/ops/download_ops.rs` (`detect_local_game_version`), `backend/linux/tests/{game_downloader,media_cache}.rs`
- Modify: `Cargo.toml`

**Interfaces:**
- `crates/game-downloader` consumes `dolphin_domain`, `dolphin_storage` (`DolphinManagedManifest`, `load_managed_manifest`, `atomic_write_bytes`, `fs_ops`, `default_http_client`), `dolphin_queue_engine`, `dolphin_cdn_kuro`, `dolphin_cdn_sophon`, `tokio`, `reqwest`, `md-5`, `hex`, `zstd`.
- `crates/game-import` consumes `dolphin_domain`, `dolphin_storage` (`DolphinManagedManifest`, `load_managed_manifest`), `dolphin_cdn_kuro`, `dolphin_cdn_sophon`, `walkdir`. Exposes `inspect_existing_game_dir`, `detect_local_game_version`, dsb.
- `crates/media-cache` consumes `dolphin_domain`, `dolphin_storage`, `dolphin_cdn_kuro`, `dolphin_cdn_sophon`, `reqwest`, `tokio`.

- [ ] **Step 1: Buat `crates/game-downloader` tanpa menduplikasi `DolphinManagedManifest`**

Pindahkan `backend/linux/src/game_downloader/*` ke `crates/game-downloader/src/`, ganti definisi lokal `DolphinManagedManifest`/`load_managed_manifest` agar mengimpor & me-re-export dari `dolphin_storage`, lalu pindahkan `tests/game_downloader.rs`.

- [ ] **Step 2: Buat `crates/game-import` (beserta `detect_local_game_version`) dan `crates/media-cache`**

Migrasi `game_import.rs` + `detect_local_game_version` dari `ops/download_ops.rs` ke `crates/game-import/src/lib.rs` (tambahkan co-located `#[cfg(test)] mod tests` untuk folder-first normalization & version detection), dan migrasi `media_cache.rs` + `tests/media_cache.rs` ke `crates/media-cache`.

- [ ] **Step 3: Daftarkan di `Cargo.toml` dan verifikasi**

Run: `cargo test -p dolphin-game-downloader -p dolphin-game-import -p dolphin-media-cache && cargo clippy -p dolphin-game-downloader -p dolphin-game-import -p dolphin-media-cache --all-targets -- -D warnings`  
Expected: `11` downloader tests + `2` media_cache tests + unit tests `game-import` lulus, 0 warnings.

- [ ] **Step 4: Commit**

```bash
git add Cargo.toml crates/game-downloader crates/game-import crates/media-cache
git commit -m "refactor(backend): extract game-downloader, game-import, and media-cache crates"
```

---

### Task 6: Ekstraksi Layer 2 Backend — `crates/wine-prefix`, `crates/presets`, `crates/game-launcher`

**Files:**
- Create: `crates/wine-prefix/{Cargo.toml,src/lib.rs,tests/prefix_ops.rs}`
- Create: `crates/presets/{Cargo.toml,src/{lib,ui_options}.rs}`
- Create: `crates/game-launcher/{Cargo.toml,src/lib.rs,tests/launch_plan.rs}`
- Reference: `backend/linux/src/{prefix,presets,launcher}.rs`, `backend/linux/src/ops/runner_prefix_ops.rs:723-806` (`list_prefixes_for_schema`, `has_game_appdata_in_prefix`, `game_appdata_subpaths`), `frontend/ui_shell/src/popups/mod.rs:60-261` (`EnvPresetOption`, `build_preset_dropdown_options`, `match_preset_id_for_settings`), `backend/linux/tests/{store_and_prefix,launch_engine}.rs`
- Modify: `Cargo.toml`

**Interfaces:**
- `crates/wine-prefix` (`dolphin_domain`, `dolphin_storage`): `WinePrefixManager`, `list_prefixes_for_schema`, `has_game_appdata_in_prefix`, `game_appdata_subpaths`.
- `crates/presets` (`dolphin_domain`, `dolphin_storage`, `serde`, `serde_json`): `EnvPresetStore`, `seed_builtin_presets_v6`, plus `EnvPresetOption`, `build_preset_dropdown_options`, `match_preset_id_for_settings`.
- `crates/game-launcher` (`dolphin_domain`, `dolphin_wine_prefix`, `dolphin_storage`, `libc`, `shell-words`): `LauncherService`, `LaunchPlan`, `PersistedSessionInfo`, `find_primary_session_pid`, `is_pid_alive_non_zombie`, `is_session_alive`, `terminate_session_processes`.

- [ ] **Step 1: Buat `crates/wine-prefix` + helper `runner_prefix_ops.rs:723-806` & unit test prefix**

Migrasi `prefix.rs` + 3 fungsi prefix murni (`list_prefixes_for_schema`, `has_game_appdata_in_prefix`, `game_appdata_subpaths`) ke `crates/wine-prefix`, serta pisahkan unit test prefix dari `store_and_prefix.rs` ke `crates/wine-prefix`. (Sisakan unit test `store` ke `crates/storage` bila belum masuk Task 2).

- [ ] **Step 2: Buat `crates/presets` (backend store + helper dropdown preset non-GPUI)**

Migrasi `presets.rs` (beserta `mod tests`) dan pindahkan `EnvPresetOption`, `build_preset_dropdown_options`, `match_preset_id_for_settings` dari `frontend/ui_shell/src/popups/mod.rs` ke `crates/presets/src/ui_options.rs` (+ unit test pemilih preset).

- [ ] **Step 3: Buat `crates/game-launcher` + test `LaunchPlan`/PGID**

Migrasi `launcher.rs` ke `crates/game-launcher/src/lib.rs`, pindahkan test unit `LaunchPlan` / PGID / session tracking dari `backend/linux/tests/launch_engine.rs` ke `crates/game-launcher` (bagian E2E yang memanggil `LinuxBackend` tetap dipetakan ke `crates/backend-linux/tests/launch_engine.rs` di Task 7).

- [ ] **Step 4: Daftarkan di `Cargo.toml` dan verifikasi**

Run: `cargo test -p dolphin-wine-prefix -p dolphin-presets -p dolphin-game-launcher -p dolphin-storage && cargo clippy -p dolphin-wine-prefix -p dolphin-presets -p dolphin-game-launcher --all-targets -- -D warnings`  
Expected: Semua unit test prefix, store, presets v6, & launch plan lulus, 0 warnings.

- [ ] **Step 5: Commit**

```bash
git add Cargo.toml crates/wine-prefix crates/presets crates/game-launcher crates/storage
git commit -m "refactor(backend): extract wine-prefix, presets, and game-launcher crates"
```

---

### Task 7: Refactor `backend/linux` → `crates/backend-linux` & Hapus `backend/` Legacy

**Files:**
- Create: `crates/backend-linux/{Cargo.toml,src/{lib,state,ops/mod,ops/download_ops,ops/launch_ops,ops/library_ops,ops/runner_prefix_ops}.rs,tests/{linux_backend_e2e,launch_engine,startup_profile}.rs}`
- Modify: `Cargo.toml` (ganti `"backend/linux"` → `"crates/backend-linux"` dan update `[workspace.dependencies]` `dolphin-backend-linux = { path = "crates/backend-linux" }`)
- Remove: `backend/`

**Interfaces:**
- `crates/backend-linux` consumes `dolphin_domain`, `dolphin_backend_api`, `dolphin_storage`, serta seluruh 11 crate fitur backend (`game-manifest`, `cdn-kuro`, `cdn-sophon`, `game-downloader`, `game-import`, `game-launcher`, `wine-prefix`, `presets`, `proton-manager`, `steam-runtime`, `queue-engine`, `media-cache`).
- Produces: `LinuxBackend` (`impl LauncherBackend`) + re-export symbol publik yang dibutuhkan `crates/backend-linux/tests/*` & `app` (`LinuxDirs`, `LinuxBackendConfig`, `default_http_client`, `PersistedSessionInfo`, dll.).

- [ ] **Step 1: Siapkan `crates/backend-linux/Cargo.toml` dan pindahkan `lib.rs`, `state.rs`, `ops/*.rs`**

Ganti referensi internal `crate::<modul>` di `lib.rs`, `state.rs`, dan `ops/{download_ops,launch_ops,library_ops,runner_prefix_ops}.rs` agar memakai `dolphin_<feature>::*` dari crates fitur Layer 1 & 2, serta re-export simbol yang dibutuhkan `tests/` dan `app`. Pindahkan sisa `ops/download_ops` selain `detect_local_game_version` dan `ops/runner_prefix_ops` selain 3 fungsi prefix ke `crates/backend-linux/src/ops/`.

- [ ] **Step 2: Pindahkan `linux_backend_e2e.rs`, integrasi `launch_engine.rs`, dan `startup_profile.rs` ke `crates/backend-linux/tests/`**

Sesuaikan import di test files agar mengacu ke `dolphin_backend_linux` (dan crate fitur terkait bila perlu).

- [ ] **Step 3: Switch `Cargo.toml`, hapus folder `backend/`, lalu uji seluruh workspace**

Run: `cargo test -p dolphin-backend-linux && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`  
Expected: `24` E2E tests + startup/launch tests pass, dan seluruh workspace (`frontend/*` masih terhubung ke `crates/backend-linux`) lulus 100%.

- [ ] **Step 4: Commit**

```bash
git add -A
git commit -m "refactor(backend): convert backend/linux into slim adapter crate crates/backend-linux"
```

---

### Task 8: Ekstraksi Layer 2 Frontend — `crates/notifications` & `crates/user-profile`

**Files:**
- Create: `crates/notifications/{Cargo.toml,src/{lib,state,logger}.rs}`
- Create: `crates/user-profile/{Cargo.toml,src/lib.rs}`
- Reference: `frontend/ui_shell/src/state/session.rs` (logika toast/history/blur/auto-hide, `ToastNotification`), `frontend/ui_shell/src/state/logger.rs`, `frontend/ui_shell/src/state/profile.rs`, `frontend/ui_shell/tests/logger_and_profile.rs`, `frontend/ui_shell/tests/notification_island.rs` (logika non-GPUI toast stack/unread/clear)
- Modify: `Cargo.toml`

**Interfaces:**
- `crates/notifications` (`dolphin_domain`, `chrono`, ZERO GPUI): `ToastNotification`, `NotificationState` (`push`, `dismiss`, `clear_active`, `clear_history`, `mark_all_read`, `unread_has_error`, `expire_toasts_older_than`, `active_toasts`, `history`, batas max stack & promosi blur), `SessionFileLogger`, `SessionLogRecord`, `format_utc_iso`, `format_copyable_log`, `resolve_log_dir`, `MAX_LOG_FILE_BYTES`, `MAX_LOG_FILES`.
- `crates/user-profile` (`image`, ZERO workspace deps & ZERO GPUI): `UserProfile`, `ProfileAvatar`, `UserProfileStore`, `resolve_profile_dir`, `PRESET_AVATAR_PATHS`, `MAX_AVATAR_DIMENSION`, `import_custom_avatar`, `reset_avatar`.

- [ ] **Step 1: Buat `crates/notifications` + co-located unit tests**

Ekstrak struct/logika notifikasi & logger dari `session.rs` dan `logger.rs` ke `crates/notifications/src/{lib,state,logger}.rs`. Pindahkan unit test `SessionFileLogger` & `format_copyable_log` dari `logger_and_profile.rs` serta unit test non-GPUI toast stack/auto-hide/unread ke `#[cfg(test)] mod tests`.

- [ ] **Step 2: Buat `crates/user-profile` + co-located unit tests**

Salin `frontend/ui_shell/src/state/profile.rs` ke `crates/user-profile/src/lib.rs` dan pindahkan unit test `UserProfileStore` / preset / resize / corrupt-reject dari `logger_and_profile.rs` ke `#[cfg(test)] mod tests`.

- [ ] **Step 3: Daftarkan di `Cargo.toml` dan verifikasi nol `gpui`**

Run: `cargo test -p dolphin-notifications -p dolphin-user-profile && cargo clippy -p dolphin-notifications -p dolphin-user-profile --all-targets -- -D warnings`  
Expected: Semua unit test notifications, logger, & user-profile lulus, `Cargo.toml` keduanya bebas `gpui`.

- [ ] **Step 4: Commit**

```bash
git add Cargo.toml crates/notifications crates/user-profile
git commit -m "refactor(frontend-mvc): extract headless notifications and user-profile crates"
```

---

### Task 9: Ekstraksi Layer 2 Frontend — `crates/app-state`, `crates/game-focus`, `crates/video-decoder`

**Files:**
- Create: `crates/app-state/{Cargo.toml,src/{lib,library,queue,runners,navigation,session,dispatcher,formatting,helpers}.rs}`
- Create: `crates/game-focus/{Cargo.toml,src/lib.rs}`
- Create: `crates/video-decoder/{Cargo.toml,src/lib.rs}`
- Reference: `frontend/ui_shell/src/state/{library,queue,runners,navigation,session,dispatcher}.rs`, `frontend/ui_shell/src/formatting.rs`, `frontend/ui_shell/src/views/mod.rs:33-42` (`pick_game_icon_path`), `frontend/ui_shell/src/popups/mod.rs` (`extract_runner_options`, `sync_runner_selection_index`), `frontend/ui_shell/src/game_focus.rs`, `frontend/ui_shell/src/views/video_decoder.rs`
- Modify: `Cargo.toml`

**Interfaces:**
- `crates/app-state` (`dolphin_domain`, `dolphin_storage`, `dolphin_notifications`, `dolphin_user_profile`, `serde_json` jika perlu, ZERO GPUI): `LibraryState`, `QueueState` (memakai konstanta lokal `pub const PROGRESS_THROTTLE_MS: u64 = 80`), `reorder_queue_jobs`, `move_job_up`, `move_job_down`, `RunnersState`, `runner_filter_matches`, `runners_base_directory`, `resolve_runner_family_directory`, `NavigationState` (`DialogRequest`, `dismiss_top_layer`), `SessionState` (mengomposisi `NotificationState` + `UserProfile` + `SessionFileLogger`), `dispatch_backend_event_sync`, `formatting::*`, `pick_game_icon_path`, `extract_runner_options`, `sync_runner_selection_index`. *(Jangan masukkan `gpui::Entity` wrapper `*UiEntity`/`*Entity` ke sini—wrapper `gpui::Entity` masuk `ui/src/entities/` di Task 14).*
- `crates/game-focus` (`dolphin_domain`, ZERO GPUI): `GameFocusController`, helper policy jeda video/clock/queue.
- `crates/video-decoder` (`sha2`, `zstd`, ZERO GPUI): `RawBgraFrame { pub width: u32, pub height: u32, pub pixels: Vec<u8> }`, trait `VideoFrameSource`, `FfmpegSidecarDecoder`, `find_ffmpeg_binary` + embedded binary `include_bytes!("../../../assets/bin/ffmpeg-linux-x86_64.zst")`.

- [ ] **Step 1: Buat `crates/app-state` (murni non-GPUI) + co-located unit tests**

Pisahkan `LibraryState`, `QueueState`, `RunnersState`, `NavigationState`, `SessionState` (tanpa struct `*Entity` maupun `async_channel` spawn GPUI—simpan fungsi reducer sinkron `dispatch_backend_event_sync`), tambahkan `PROGRESS_THROTTLE_MS = 80`, `formatting.rs`, serta shared helpers (`pick_game_icon_path`, `extract_runner_options`, `sync_runner_selection_index`). Pindahkan unit test dari `formatting.rs`, `navigation_and_lru.rs`, dan non-GPUI parts di `store_and_assets.rs` / `pages_state.rs` (runner dir/filter & queue reorder).

- [ ] **Step 2: Buat `crates/game-focus` & `crates/video-decoder` + co-located unit tests**

Pindahkan logika murni `game_focus.rs` ke `crates/game-focus/src/lib.rs` (tambahkan unit test transisi fokus `Idle ↔ Running`). Ekstrak `video_decoder.rs` tanpa `gpui::RenderImage` ke `crates/video-decoder/src/lib.rs` (mengembalikan `RawBgraFrame` BGRA mentah, fix path `include_bytes!("../../../assets/bin/ffmpeg-linux-x86_64.zst")`, + unit test ekstraksi/decoding header BGRA).

- [ ] **Step 3: Daftarkan ketiga crate di `Cargo.toml` dan verifikasi**

Run: `cargo test -p dolphin-app-state -p dolphin-game-focus -p dolphin-video-decoder && cargo clippy -p dolphin-app-state -p dolphin-game-focus -p dolphin-video-decoder --all-targets -- -D warnings`  
Expected: Semua unit test di `app-state`, `game-focus`, `video-decoder` lulus tanpa dependensi GPUI.

- [ ] **Step 4: Commit**

```bash
git add Cargo.toml crates/app-state crates/game-focus crates/video-decoder
git commit -m "refactor(frontend-mvc): extract headless app-state, game-focus, and video-decoder crates"
```

---

### Task 10: Ekstraksi Layer 2 Frontend — `crates/setup-wizard` & `crates/launcher-settings`

**Files:**
- Create: `crates/setup-wizard/{Cargo.toml,src/lib.rs}`
- Create: `crates/launcher-settings/{Cargo.toml,src/lib.rs}`
- Reference: `frontend/ui_shell/src/views/setup_screen.rs` (baris `1–80` + validasi submit baris `275–360` + `mod tests` baris `807–842`), `frontend/ui_shell/src/state/settings_helpers.rs`, `frontend/ui_shell/src/views/island_panels/settings_panel/{mod,after_launch,sections}.rs`, `frontend/ui_shell/tests/{pages_state,popups_validation}.rs`
- Modify: `Cargo.toml`

**Interfaces:**
- `crates/setup-wizard` (`dolphin_domain`, `dolphin_user_profile`, ZERO GPUI): `collect_setup_proton_options`, `default_setup_proton_index`, `SetupSubmitInput`, `SetupValidationResult`, `validate_and_build_setup_patch` (validasi display name, cek apakah Proton sudah terpasang vs perlu diunduh, hasilkan `GlobalSettingsPatch`).
- `crates/launcher-settings` (`dolphin_domain`, `dolphin_app_state`, ZERO GPUI): `SettingsSyncDiff`, `compute_settings_sync_diff`, `validate_concurrent_downloads`, `validate_download_workers`, `validate_speed_limit_kbps`, `settings_runner_options`, `compute_runner_sync`, `RunnerSyncUpdate`, `LauncherSettingsState` (termasuk `AfterLaunchAction` & state konfirmasi hapus prefix/game appdata in prefix).

- [ ] **Step 1: Buat `crates/setup-wizard` dan pindahkan `mod tests` `setup_screen.rs`**

Ekstrak pure functions & form submission validation/patch builder dari `setup_screen.rs` beserta unit test-nya ke `crates/setup-wizard/src/lib.rs`.

- [ ] **Step 2: Buat `crates/launcher-settings` dan pindahkan test validasi & diff settings**

Migrasi `settings_helpers.rs` dan pure state/validation controller dari `settings_panel/` ke `crates/launcher-settings/src/lib.rs`, pindahkan test validasi & settings diff dari `pages_state.rs` dan runner sync dari `popups_validation.rs`.

- [ ] **Step 3: Daftarkan di `Cargo.toml` dan verifikasi**

Run: `cargo test -p dolphin-setup-wizard -p dolphin-launcher-settings && cargo clippy -p dolphin-setup-wizard -p dolphin-launcher-settings --all-targets -- -D warnings`  
Expected: Semua unit test setup & launcher settings lulus, 0 GPUI dependency.

- [ ] **Step 4: Commit**

```bash
git add Cargo.toml crates/setup-wizard crates/launcher-settings
git commit -m "refactor(frontend-mvc): extract headless setup-wizard and launcher-settings crates"
```

---

### Task 11: Ekstraksi Layer 2 Frontend — `crates/dynamic-island` & `crates/home-stage`

**Files:**
- Create: `crates/dynamic-island/{Cargo.toml,src/{lib,clock,mode,tabs}.rs}`
- Create: `crates/home-stage/{Cargo.toml,src/{lib,overlays,sidebar,context_menu,background}.rs}`
- Reference: `frontend/ui_shell/src/views/notification_island/{mod,morph_and_clock,profile_picker}.rs`, `frontend/ui_shell/src/views/island_panels/mod.rs` (`IslandMenuTab`), `frontend/ui_shell/src/views/home_overlays/presentation.rs`, `frontend/ui_shell/src/views/{sidebar,install_context_menu,background_stage}.rs`, `frontend/ui_shell/tests/{home_overlays_format,sidebar_reorder_state,background_stage,notification_island}.rs`
- Modify: `Cargo.toml`

**Interfaces:**
- `crates/dynamic-island` (`dolphin_domain`, `dolphin_notifications`, `dolphin_user_profile`, `dolphin_app_state`, `chrono`, ZERO GPUI): `IslandMode`, `IslandMenuTab`, `IslandMorphController`, `format_local_clock_12h`, `format_local_date_short`, helper state morph epoch & active badge computation.
- `crates/home-stage` (`dolphin_domain`, `dolphin_app_state`, ZERO GPUI): `ActiveActionState`, `PrimaryButtonPresentation`, `ConnectivityBannerInfo`, `primary_button_presentation`, `connectivity_banner_info`, `map_button_tone`, `resolve_active_action_state`, `should_show_hide_to_tray_button`, `format_install_version_badge`, `compute_reordered_ids`, `clamp_context_menu_y`, `MAX_VIDEO_POSTER_CACHE` & state LRU poster non-GPUI.

- [ ] **Step 1: Buat `crates/dynamic-island` + co-located unit tests**

Ekstrak seluruh state machine non-GPUI Dynamic Island (mode morphing, clock/date 12h formatting, badge/menu tabs) beserta unit test non-GPUI-nya ke `crates/dynamic-island`.

- [ ] **Step 2: Buat `crates/home-stage` + co-located unit tests**

Migrasi `home_overlays/presentation.rs` dan pure logic dari `sidebar.rs` (`compute_reordered_ids`), `install_context_menu.rs` (`clamp_context_menu_y`), & `background_stage.rs` (`MAX_VIDEO_POSTER_CACHE`, state poster/transition non-GPUI) ke `crates/home-stage`. Pindahkan unit test `home_overlays_format.rs` dan `sidebar_reorder_state.rs` (selain helper GPUI `inner_corner_radius` berbasis `Pixels` jika tetap di `ui`) ke `crates/home-stage`.

- [ ] **Step 3: Daftarkan di `Cargo.toml` dan verifikasi**

Run: `cargo test -p dolphin-dynamic-island -p dolphin-home-stage && cargo clippy -p dolphin-dynamic-island -p dolphin-home-stage --all-targets -- -D warnings`  
Expected: Semua unit test island & home-stage lulus, 0 GPUI dependency.

- [ ] **Step 4: Commit**

```bash
git add Cargo.toml crates/dynamic-island crates/home-stage
git commit -m "refactor(frontend-mvc): extract headless dynamic-island and home-stage crates"
```

---

### Task 12: Ekstraksi Layer 2 Frontend & System — `crates/download-wizard`, `crates/game-settings-ctrl`, & `crates/system-tray`

**Files:**
- Create: `crates/download-wizard/{Cargo.toml,src/lib.rs}`
- Create: `crates/game-settings-ctrl/{Cargo.toml,src/lib.rs}`
- Create: `crates/system-tray/{Cargo.toml,src/lib.rs}`
- Reference: `frontend/ui_shell/src/popups/download_game/import_rules.rs`, `frontend/ui_shell/src/popups/mod.rs` (`build_download_request`, `GAME_SETTING_TABS`, `next_focus_index`, `can_confirm_uninstall`), `frontend/ui_shell/src/popups/game_settings/mod.rs:792-828` (`mod tests`), `frontend/app/src/after_launch.rs` baris `1–243` dan `255–539` (KECUALI `LauncherWindowDeps` baris `244–253`), `frontend/app/tests/cli_and_startup.rs` (unit test `AfterLaunchController`)
- Modify: `Cargo.toml`

**Interfaces:**
- `crates/download-wizard` (`dolphin_domain`, `dolphin_presets`, `dolphin_app_state`, ZERO GPUI): `ImportFormState`, `import_rules::*`, `build_download_request`, state preflight & validasi wizard.
- `crates/game-settings-ctrl` (`dolphin_domain`, `dolphin_presets`, `dolphin_app_state`, ZERO GPUI): `GAME_SETTING_TABS`, `can_confirm_uninstall`, `next_focus_index`, validasi tab/FPS/args/optional packages.
- `crates/system-tray` (`dolphin_domain`, `dolphin_storage`, `dolphin_game_launcher`, `ksni`, `libc`, ZERO GPUI): `AfterLaunchController`, `AfterLaunchEffect`, `TrayCommand`, `EXIT_HIDE_TO_TRAY`, `ENV_UI_CHILD`, `ENV_SKIP_TRAY_SESSION_TOKEN`, `is_ui_child_process`, `DolphinTray`, `build_tray_icon_pixmap`, `run_tray_supervisor`.

- [ ] **Step 1: Buat `crates/download-wizard` dan `crates/game-settings-ctrl` + co-located unit tests**

Migrasi logika wizard import/download & controller 7 tab game settings, pindahkan unit test non-GPUI dari `popups_validation.rs` dan `game_settings/mod.rs` `mod tests` ke masing-masing crate.

- [ ] **Step 2: Buat `crates/system-tray` (tanpa `LauncherWindowDeps`) + co-located unit tests**

Pindahkan `after_launch.rs` baris `1–243` dan `255–539` ke `crates/system-tray/src/lib.rs`, pastikan struct GPUI `LauncherWindowDeps` TIDAK ikut masuk ke `crates/system-tray`. Pindahkan unit test `AfterLaunchController` dari `frontend/app/tests/cli_and_startup.rs` ke `crates/system-tray`.

- [ ] **Step 3: Daftarkan di `Cargo.toml` dan verifikasi**

Run: `cargo test -p dolphin-download-wizard -p dolphin-game-settings-ctrl -p dolphin-system-tray && cargo clippy -p dolphin-download-wizard -p dolphin-game-settings-ctrl -p dolphin-system-tray --all-targets -- -D warnings`  
Expected: Semua unit test ketiga crate lulus, nol `gpui`/`gpui_platform` di ketiganya.

- [ ] **Step 4: Commit**

```bash
git add Cargo.toml crates/download-wizard crates/game-settings-ctrl crates/system-tray
git commit -m "refactor(frontend-mvc): extract download-wizard, game-settings-ctrl, and system-tray crates"
```

---

### Task 13: Migrasi Reusable UI Kit → `components/` (+ `card.rs`)

**Files:**
- Create: `components/Cargo.toml`, `components/src/{lib,button,card,charts,grab_scroll,modal,select_dropdown,text_buffer,text_input/mod,text_input/number_input,text_input/path_input,toggle_switch,tokens,tooltip}.rs`, `components/tests/{chart_geometry,grab_scroll,interactive_primitives,text_buffer_utf8}.rs`
- Modify: `Cargo.toml` (ganti `"frontend/ui_kit"` → `"components"`, `[workspace.dependencies]` tambahkan `dolphin-components = { path = "components" }` dan hapus `dolphin-ui-kit` atau update consumer sementara `frontend/ui_shell`/`app` sampai Task 14-15)

**Interfaces:**
- `dolphin_components` consumes `dolphin_domain`, `gpui`, (`[dev-dependencies] gpui_platform`).
- Re-exports `dolphin_domain::ButtonTone` di `components::button` & `components::lib`. Menambah `card.rs` (`SurfaceCard` / container surface reusable yang memfaktorkan gaya border/bg/radius berulang).

- [ ] **Step 1: Salin `frontend/ui_kit/src/` dan `tests/` ke `components/` + tambahkan `src/card.rs`**

Buat `components/Cargo.toml` dengan `[package] name = "dolphin-components"` dan `[lib] name = "dolphin_components"`. Salin semua file UI kit (`button.rs` re-export `ButtonTone`), ekstrak pola surface card berulang menjadi `components/src/card.rs` (`pub mod card;`), dan pindahkan seluruh `mod tests` & `tests/*` dari `frontend/ui_kit/`.

- [ ] **Step 2: Daftarkan `components` dan update `frontend/ui_shell` + `frontend/app` sementara memakai `dolphin_components`**

Update `Cargo.toml` mengganti member `"frontend/ui_kit"` → `"components"` (hapus `frontend/ui_kit/`), arahkan dependency di `frontend/ui_shell` & `frontend/app` ke `dolphin-components` sementara hingga Task 14 & 15.

- [ ] **Step 3: Verifikasi seluruh test components & workspace**

Run: `cargo test -p dolphin-components && cargo clippy -p dolphin-components --all-targets -- -D warnings && cargo check --workspace`  
Expected: `26` tests (`5` inline + `6` + `3` + `5` + `7`) + test `card` lulus, `cargo check --workspace` bersih.

- [ ] **Step 4: Commit**

```bash
git add -A
git commit -m "refactor(ui-kit): migrate frontend/ui_kit to components/ with reusable card module"
```

---

### Task 14: Migrasi Views GPUI Tipis → `ui/` (`dolphin-ui`)

**Files:**
- Create: `ui/Cargo.toml`, `ui/src/lib.rs`, `ui/src/assets/mod.rs` (`#[folder = "../assets"]`), `ui/src/entities/{mod,library,queue,runners,session,navigation,dispatcher}.rs`, `ui/src/root_shell/mod.rs`, `ui/src/setup_screen/mod.rs`, `ui/src/notifications/{mod,toast_stack,history_panel}.rs`, `ui/src/dynamic_island/{mod,morph_and_clock,profile_picker,panels/mod,panels/downloads_panel,panels/runners_panel,panels/settings_panel/mod,panels/settings_panel/after_launch,panels/settings_panel/sections}.rs`, `ui/src/home_stage/{mod,background_stage,video_surface,home_overlays,sidebar,install_context_menu}.rs`, `ui/src/popups/{mod,dialog_overlay,download_wizard,game_settings/mod,game_settings/actions,game_settings/tabs/*}.rs`
- Create: `ui/tests/{common/mod,background_stage,island_panels,notification_island,reactive_gpui,store_and_assets}.rs` (khusus uji GPUI/widget/assets)
- Modify: `Cargo.toml`, `frontend/app/Cargo.toml` (sementara pakai `dolphin-ui`)

**Interfaces:**
- `dolphin_ui` consumes `dolphin_domain`, `dolphin_backend_api`, `dolphin_components`, `gpui`, `async-channel`, `rust-embed`, serta seluruh 11 controller crate frontend + `dolphin_presets`.
- `ui/src/entities/` memegang wrapper `gpui::Entity` (`LibraryEntity`, `QueueUiEntity`, `RunnersEntity`, `SessionEntity`, `NavigationEntity`) + `spawn_event_dispatcher` yang memakai fungsi murni dari `dolphin_app_state`.
- `ui/src/home_stage/video_surface.rs` mengonversi `RawBgraFrame` dari `dolphin_video_decoder` menjadi `gpui::RenderImage`.

- [ ] **Step 1: Buat `ui/Cargo.toml` & `ui/src/assets/mod.rs` (fix `#[folder = "../assets"]`)**

Buat crate `dolphin-ui` dan sesuaikan path `#[folder = "../assets"]` pada `DolphinAssetSource`.

- [ ] **Step 2: Pindahkan wrapper `gpui::Entity` ke `ui/src/entities/` dan rapikan seluruh Views tipis**

Pindahkan view GPUI dari `frontend/ui_shell/src/{views,popups}/` ke struktur target `ui/src/{root_shell,setup_screen,notifications,dynamic_island,home_stage,popups}/` sehingga setiap view memanggil controller di `crates/<fitur>` dan merender primitives `dolphin_components` (gunakan `card` di tempat pola surface card berulang). Pisahkan `history_and_toasts` (`notification_island`) menjadi `ui/src/notifications/`.

- [ ] **Step 3: Pindahkan test GPUI/widget + `common/mod.rs` ke `ui/tests/` dan switch member `Cargo.toml`**

Ganti `"frontend/ui_shell"` dengan `"ui"` di `Cargo.toml`, arahkan `frontend/app` sementara ke `dolphin-ui`, dan hapus `frontend/ui_shell/`.

- [ ] **Step 4: Verifikasi seluruh test `dolphin-ui` & workspace**

Run: `cargo test -p dolphin-ui && cargo clippy -p dolphin-ui --all-targets -- -D warnings && cargo check --workspace`  
Expected: Seluruh GPUI reactivity, widget, dan asset embedding tests di `ui/tests/` lulus, 0 warnings.

- [ ] **Step 5: Commit**

```bash
git add -A
git commit -m "refactor(ui): migrate frontend/ui_shell into thin feature views crate ui/"
```

---

### Task 15: Migrasi Entrypoint → `app/`, Cleanup Total, Update `Makefile` & Verifikasi Penuh

**Files:**
- Create: `app/{Cargo.toml,src/{main,lib,window_lifecycle}.rs,tests/{cli_and_startup,startup_profile}.rs}`
- Reference: `frontend/app/src/{main,lib}.rs`, `frontend/app/src/after_launch.rs:244-253` (`LauncherWindowDeps`) & `541-746` (`init_after_launch_coordinator`, `open_launcher_window`), `frontend/app/tests/{cli_and_startup,startup_profile}.rs`
- Modify: `Cargo.toml` (hapus `"frontend/app"`, tambah `"app"`, bersihkan `[workspace.dependencies]` dari alias `dolphin-ui-kit` / `dolphin-ui-shell` jika tak lagi dipakai)
- Modify: `Makefile` (`WATCH_DIRS := -w crates -w components -w ui -w app -w assets -w Cargo.toml`)
- Remove: `frontend/`

**Interfaces:**
- `app` (`[[bin]] name = "dolphin-launcher"`, `[lib] name = "dolphin_app"`) consumes `dolphin_domain`, `dolphin_backend_api`, `dolphin_backend_linux`, `dolphin_system_tray`, `dolphin_notifications`, `dolphin_user_profile`, `dolphin_app_state`, `dolphin_components`, `dolphin_ui`, `gpui`, `gpui_platform`.

- [ ] **Step 1: Buat `app/` dan pindahkan `main.rs`, `lib.rs`, & `window_lifecycle.rs`**

Salin `frontend/app/src/{main,lib}.rs` ke `app/src/`, pindahkan `LauncherWindowDeps` (`244–253`) + `init_after_launch_coordinator` / `open_launcher_window` (`541–746`) ke `app/src/window_lifecycle.rs` yang mendelegasikan state machine & tray supervisor ke `dolphin_system_tray`. Pindahkan `startup_profile.rs` dan CLI/profile parts dari `cli_and_startup.rs` ke `app/tests/`.

- [ ] **Step 2: Hapus `frontend/` dan perbarui `Cargo.toml` + `Makefile`**

Hapus seluruh direktori legacy `frontend/`, pastikan `Cargo.toml` hanya memuat `crates/*`, `components`, `ui`, `app` di `[workspace.members]`, dan update `WATCH_DIRS` di `Makefile` line 3 menjadi:
`WATCH_DIRS := -w crates -w components -w ui -w app -w assets -w Cargo.toml`.

- [ ] **Step 3: Audit Zero-GPUI invariant di seluruh `crates/*`**

Run:
```bash
rg -n "gpui" crates/*/Cargo.toml crates/*/src/ || echo "CLEAN_ZERO_GPUI"
```
Expected: Output `CLEAN_ZERO_GPUI` (tidak ada kecocokan `gpui` / `gpui_platform` satu pun di seluruh `crates/`).

- [ ] **Step 4: Verifikasi penuh `make clippy` & `make test` (Zero Regression Check)**

Run:
```bash
make clippy && make test
```
Expected: `cargo clippy --workspace --all-targets -- -D warnings` exited `0`, `cargo test --workspace` exited `0` dengan **>= 208 tests passing, 0 failed**.

- [ ] **Step 5: Commit**

```bash
git add -A
git commit -m "refactor(app): complete Feature-MVC workspace migration and remove legacy frontend/"
```
