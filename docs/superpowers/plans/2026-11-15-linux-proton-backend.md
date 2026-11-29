# Rencana Implementasi Backend Linux, Proton Manager & Game Launcher (Fase 1)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Membangun backend Linux nyata (`dolphin-backend-linux`) beserta ekstensi domain/UI terfokus agar Dolphin Launcher dapat meng-import game `.exe` dari disk, mengunduh otomatis runtime `umu-run` (`steamrt3` & `steamrt4`), mengelola 4 sumber Proton terkini, mengatur isolated & shared prefix secara aman, dan menjalankan game via Proton dengan konfigurasi satu file `config.json`.

**Architecture:** `LinuxBackend` menjalankan runtime Tokio multi-thread internal dan menjembatani panggilan `LauncherBackend` melalui `async_channel` agar selalu kompatibel dengan eksekutor async GPUI. Konfigurasi user dan daftar instalasi disimpan atomik dalam satu file JSON XDG (`config.json` + `.bak`), sementara cache API rilis Proton + `ETag` dipisah di `$XDG_CACHE_HOME/dolphin-launcher/proton_releases.json`.

**Tech Stack:** Rust 2024 workspace, `dolphin-domain` (pure std), `dolphin-backend-api`, `tokio`, `reqwest` (`rustls-tls`, `stream`, `json`), `serde`/`serde_json`, `tar`, `flate2`, `xz2`, `sha2`, `hex`, `walkdir`, `rand`, `shell-words`, GPUI (`gpui-ce`).

**Spec:** [docs/superpowers/specs/2026-11-15-linux-proton-backend-design.md](file:///home/budicuy/Dokumen/PROJEK/dolphin-launcher/docs/superpowers/specs/2026-11-15-linux-proton-backend-design.md)

## Global Constraints
- `shared/domain` dan `dolphin-backend-api` harus tetap nol dependensi eksternal (`std` only di domain; `async-channel` saja di `backend/api`).
- Tidak memakai `Proton Official` maupun `Proton-ThirdParty`; 4 grup runner wajib: `UMU-Proton`, `Proton-GE`, `Proton-CachyOS`, `DW-Proton` (primer `dawn.wine` + fallback mirror GitHub `dawn-winery/dwproton-mirror`).
- Pemilihan `.exe` saat import murni manual via native file manager (`PathInput::new(false, cx)` / `cx.prompt_for_paths`), tanpa pemindaian heuristik otomatis.
- Penamaan folder isolated prefix wajib `<NAMA_GAME_KAPITAL><10_DIGIT_ACAK>` (contoh `HSR4829103847`); mode shared prefix memakai `<default_prefix_dir>/SHARED` dan mengunci mati penghapusan prefix di UI & backend.
- Seluruh setinggan user & instalasi disimpan dalam 1 file JSON utama `$XDG_CONFIG_HOME/dolphin-launcher/config.json` (`schema_version = 1`), terpisah dari cache API `~/.cache/dolphin-launcher/proton_releases.json`.
- HTTP client wajib `reqwest` dengan `rustls-tls` (tanpa bergantung `libssl` sistem), selalu mengirim `User-Agent`, serta memakai `ETag` (`If-None-Match`).
- Ditunda dari Fase 1: `gamemode`, `mangohud`, `gamescope`, `fps_unlock`, `xxmi_enabled`, full game archive downloader, `copy_authkey` (kembalikan `BackendError::Validation`), dan tombol `Import Another` pada `ManifestsDrawer`.
- Seluruh task wajib lolos `cargo test` terisolasi (`TempDir` + mock HTTP lokal `127.0.0.1:0`, tanpa koneksi internet nyata) dan `cargo clippy --workspace --all-targets --all-features -- -D warnings`.

## Review Focus
- `env_vars` berisi nilai kutipan berspasi, baris komentar `#`, dan baris kosong (mis. `WINEDLLOVERRIDES="d3d11=n,b"\n# comment\nPROTON_LOG=1`), serta penolakan token tanpa `=` lewat `BackendError::Validation` (diuji di Task 7).
- Symlink berulang (`dosdevices/z:` atau symlink memutar) dan error izin baca direktori saat menghitung `installed_size_bytes` tidak menyebabkan infinite loop atau menggagalkan import (diuji di Task 3).
- Toggle `use_shared_prefix` dimatikan belakangan ketika dua instalasi sudah terlanjur memakai path kanonik yang sama, lalu user mencoba `remove_install(..., UninstallOptions { delete_prefix: true, .. })` — hard guard backend tetap menolak penghapusan folder bersama tersebut (diuji di Task 3 & Task 8).
- Arsip tar Proton berbahaya (`../evil`, path absolut, symlink keluar root target) ditolak sebelum menulis ke luar staging, dan arsip tanpa/dengan satu root wrapper dir diratakan ke `<runners_dir>/<GroupName>/<version>/proton` (diuji di Task 6).
- `config.json` korup namun `config.json.bak` sehat dipulihkan ke `config.json` sementara file rusak dipindah ke `config.json.corrupt`; dan error GitHub API `403`/jaringan mati tidak menggagalkan `bootstrap()` selama cache atau runner lokal tersedia (diuji di Task 3, Task 5, & Task 8).

---

### Task 1: Perluasan Kontrak `shared/domain` & Penyesuaian `backend/mock`

**Files:**
- Create: `shared/domain/src/catalog.rs`
- Modify: `shared/domain/src/lib.rs`, `shared/domain/src/library.rs`, `shared/domain/src/settings.rs`, `shared/domain/src/events.rs`, `shared/domain/tests/domain_models.rs`
- Modify: `backend/mock/src/fixtures.rs`, `backend/mock/src/lib.rs`, `backend/mock/tests/mock_scenarios.rs`

**Interfaces:**
- Consumes: struct/enum domain eksisting di `shared/domain`
- Produces:
  - `CreateInstallRequest::executable_path: String`
  - `InstallSettings::executable_path: String`, `InstallSettingPatch::executable_path: Option<String>`
  - `GlobalSettings { ..., pub use_shared_prefix: bool, pub runners_dir: String }`, `GlobalSettingsPatch::use_shared_prefix: Option<bool>`
  - `BackendError::{Io(String), Network(String), Runtime(String)}`
  - `BackendEvent::{RunnersSynced(Vec<RunnerGroup>), GlobalSettingsUpdated(GlobalSettings), ExitRequested}`
  - `dolphin_domain::catalog::{CatalogSeed, BUILTIN_CATALOG_SEEDS, builtin_catalog_entries() -> Vec<GameEntry>}`
  - `dolphin_domain::settings::format_prefix_folder_name(game_id_or_name: &str, random_10_digits: u64) -> String`

- [ ] **Step 1: Tulis unit test gagal di `shared/domain/tests/domain_models.rs`**
  Tambahkan test `prefix_folder_naming_and_imported_button_type()` dan `builtin_catalog_and_new_events_work()`:
  - Assert `format_prefix_folder_name("hsr", 4829103847)` == `"HSR4829103847"`
  - Assert `format_prefix_folder_name("Honkai: Star Rail!", 42)` == `"HONKAISTARRAIL0000000042"`
  - Assert `format_prefix_folder_name("---", 123)` == `"GAME0000000123"`
  - Assert `format_prefix_folder_name("genshin", 10_000_000_000)` memotong tepat `mod 10^10` (`"GENSHIN0000000000"`)
  - Assert `determine_button_type` dengan `has_install: true, installed_version: Some("Imported"), latest_version: Some("Imported"), ignore_updates: false` menghasilkan `ButtonType::Launch`
  - Assert `builtin_catalog_entries()` mengembalikan 5 game (`genshin`, `hsr`, `zzz`, `wuwa`, `endfield`) dan varian `BackendError::Io`, `Network`, `Runtime` serta `BackendEvent::{RunnersSynced, GlobalSettingsUpdated, ExitRequested}` dapat dibentuk dan dibandingkan.

- [ ] **Step 2: Jalankan test untuk memverifikasi gagal**
  Run: `cargo test -p dolphin-domain --test domain_models`
  Expected: FAIL dengan error kompilasi fungsi/field belum ada.

- [ ] **Step 3: Implementasikan perluasan domain & katalog bersama di `shared/domain`**
  - Buat `shared/domain/src/catalog.rs` berisi `BUILTIN_CATALOG_SEEDS: &[CatalogSeed]` (5 game dengan ID, title, description, asset path `game_icons/*.png` dan `dev_bg/preview_0*.webp`, default version/size metadata) dan `pub fn builtin_catalog_entries() -> Vec<GameEntry>` (semua `installed: false` sebagai baseline); re-export di `shared/domain/src/lib.rs`.
  - Perbarui `shared/domain/src/library.rs`: tambah `pub executable_path: String` pada `CreateInstallRequest`.
  - Perbarui `shared/domain/src/settings.rs`: tambah `executable_path` pada `InstallSettings` & `InstallSettingPatch`; tambah `use_shared_prefix: bool` (`false`), `runners_dir: String` (`String::new()`) pada `GlobalSettings` & `use_shared_prefix: Option<bool>` pada `GlobalSettingsPatch`; implementasikan `format_prefix_folder_name`.
  - Perbarui `shared/domain/src/events.rs`: tambah `BackendError::{Io(String), Network(String), Runtime(String)}` dengan `Display` rapi, serta 3 varian `BackendEvent` baru.

- [ ] **Step 4: Perbarui `backend/mock` memakai `BUILTIN_CATALOG_SEEDS` & struct fields baru**
  - Refaktor `backend/mock/src/fixtures.rs` agar memakai `BUILTIN_CATALOG_SEEDS` dari `dolphin-domain` (hilangkan duplikasi seed), isi field baru `executable_path`, `use_shared_prefix`, `runners_dir`.
  - Di `backend/mock/src/lib.rs`: simpan `executable_path` saat `add_install`/`update_install_setting`, emit `BackendEvent::GlobalSettingsUpdated(state.global_settings.clone())` di `update_global_settings`.
  - Perbarui struct literals di `backend/mock/tests/mock_scenarios.rs`.

- [ ] **Step 5: Jalankan test domain & mock**
  Run: `cargo test -p dolphin-domain -p dolphin-backend-mock`
  Expected: PASS seluruh test tanpa warning.

- [ ] **Step 6: Commit**
  ```bash
  git add shared/domain backend/mock
  git commit -m "feat(domain): perluas kontrak executable, prefix bersama, katalog, dan event sinkronisasi"
  ```

---

### Task 2: Penyesuaian UI `ui_kit` & `ui_shell` untuk Import `.exe`, Prefix, Runners & Dispatcher

**Files:**
- Modify: `frontend/ui_kit/src/toggle_switch.rs`
- Modify: `frontend/ui_shell/src/state/runners.rs`, `frontend/ui_shell/src/state/settings_helpers.rs`, `frontend/ui_shell/src/state/dispatcher.rs`
- Modify: `frontend/ui_shell/src/popups/mod.rs`, `frontend/ui_shell/src/popups/download_game.rs`, `frontend/ui_shell/src/popups/game_settings.rs`
- Modify: `frontend/ui_shell/src/views/root_shell.rs`, `frontend/ui_shell/src/views/home_overlays.rs`, `frontend/ui_shell/src/views/island_panels/settings_panel.rs`, `frontend/ui_shell/src/views/island_panels/runners_panel.rs`
- Modify: `frontend/ui_shell/tests/store_and_assets.rs`, `frontend/ui_shell/tests/pages_state.rs`, `frontend/ui_shell/tests/home_overlays_format.rs`, `frontend/ui_shell/tests/island_panels.rs`

**Interfaces:**
- Consumes: Task 1 types (`CreateInstallRequest::executable_path`, `GlobalSettings::{use_shared_prefix, runners_dir}`, `BackendEvent::{RunnersSynced, GlobalSettingsUpdated, ExitRequested}`, `format_prefix_folder_name`)
- Produces:
  - `ToggleSwitch::set_disabled(&mut self, disabled: bool, cx: &mut Context<Self>)`
  - `RunnersState::set_groups(&mut self, groups: Vec<RunnerGroup>)`
  - `resolve_runner_family_directory(runners_dir: &str, default_install_dir: &str, group_name: &str) -> String`
  - `DispatchTarget::Exit` + `spawn_event_dispatcher` memanggil `cx.quit()` pada `BackendEvent::ExitRequested`
  - `DownloadGameModal::set_game(..., use_shared_prefix: bool, cx: &mut Context<Self>)`

- [ ] **Step 1: Tulis unit test gagal di `frontend/ui_shell/tests/`**
  - Di `pages_state.rs`: tambah `resolve_runner_family_directory_prefers_runners_dir_over_install_dir()` (memastikan saat `runners_dir` diisi `"/home/user/.local/share/dolphin-launcher/runners"` dan `default_install_dir` diset ke `"/mnt/nvme/Games"`, hasilnya `"/home/user/.local/share/dolphin-launcher/runners/Proton-GE"`, serta fallback ke `runner_family_directory` saat `runners_dir` kosong); perbarui `SettingsSyncDiff` test untuk `use_shared_prefix`.
  - Di `store_and_assets.rs`: tambah test `dispatch_backend_event_sync` untuk `RunnersSynced`, `GlobalSettingsUpdated`, dan `ExitRequested -> DispatchTarget::Exit`.
  - Di `home_overlays_format.rs`: tambah helper formatter versi `format_install_version_badge(ver: &str) -> String` dan uji `"Imported"` -> `"Imported"` (tanpa awalan `"v"`), `"7.2.0"` -> `"v7.2.0"`.

- [ ] **Step 2: Jalankan test UI shell untuk memverifikasi gagal**
  Run: `cargo test -p dolphin-ui-shell --tests`
  Expected: FAIL dengan missing functions/fields.

- [ ] **Step 3: Perbarui state helpers & dispatcher di `frontend/ui_shell`**
  - Tambah `ToggleSwitch::set_disabled` di `frontend/ui_kit/src/toggle_switch.rs`.
  - Tambah `RunnersState::set_groups` dan `resolve_runner_family_directory` di `frontend/ui_shell/src/state/runners.rs`.
  - Tambah `use_shared_prefix: Option<bool>` di `SettingsSyncDiff` & `compute_settings_sync_diff` (`settings_helpers.rs`).
  - Tangani `RunnersSynced`, `GlobalSettingsUpdated`, dan `ExitRequested` (`DispatchTarget::Exit` di pure handler, dan `cx.quit()` di `spawn_event_dispatcher`) pada `dispatcher.rs`.

- [ ] **Step 4: Perbarui komponen UI (`DownloadGameModal`, `GameSettingsModal`, `IslandSettingsPanel`, `IslandRunnersPanel`, `HomeOverlaysView`, `RootShell`)**
  - `download_game.rs` & `popups/mod.rs`: tambah `executable_path_input: Entity<PathInput>` (`PathInput::new(false, cx)`), tampil saat `existing_install` aktif; observe perubahan teks `executable_path_input` agar bila user memilih `.exe` sementara `install_dir_input` masih sama dengan auto-default atau kosong, otomatis mengisi parent dir `.exe`; di `set_game(...)` pakai `use_shared_prefix` untuk pre-fill `<default_prefix_dir>/SHARED` vs `<default_prefix_dir>/<GAME><10DIGITS>` memakai generator acak 10-digit berbasis `std::time::SystemTime` (`UNIX_EPOCH` nanos XOR counter/address tanpa menambah crate baru ke `ui_shell`); masukkan `executable_path` ke `CreateInstallRequest`.
  - `root_shell.rs`: kirim `sess.global_settings.use_shared_prefix` ke `modal.set_game(...)`.
  - `settings_panel.rs`: tambah toggle `use_shared_prefix_toggle` + banner peringatan/info trade-off saat aktif di kartu *Paths & Storage*, serta emit `GlobalSettingsPatch { use_shared_prefix: Some(val), ..Default::default() }`.
  - `game_settings.rs`: tambah `executable_path_input: Entity<PathInput>` (`PathInput::new(false, cx)`) di tab Launch -> simpan ke `InstallSettingPatch::executable_path`; di tab Uninstall paksa `delete_prefix_toggle` `checked = false` dan `set_disabled(true)` plus info teks saat `session.read(cx).global_settings.use_shared_prefix` aktif.
  - `runners_panel.rs`: pakai `resolve_runner_family_directory(&global.runners_dir, &global.default_install_dir, &g.name)`.
  - `home_overlays.rs`: pakai `format_install_version_badge(installed_ver)`.

- [ ] **Step 5: Perbarui literal struct pada file test `ui_shell/tests/` & verifikasi semua test + clippy lolos**
  Run: `cargo test -p dolphin-ui-shell && cargo clippy -p dolphin-ui-shell --all-targets -- -D warnings`
  Expected: PASS 100%, 0 warnings.

- [ ] **Step 6: Commit**
  ```bash
  git add frontend/ui_kit frontend/ui_shell
  git commit -m "feat(ui): tambah picker .exe, toggle shared prefix, pengaman uninstall, dan sinkronisasi global settings"
  ```

---

### Task 3: Crate `backend/linux` Scaffolding, XDG Store `config.json` & Prefix Lifecycle

**Files:**
- Modify: `Cargo.toml` (tambah member `"backend/linux"` & workspace dependencies: `serde`, `serde_json`, `tokio`, `reqwest`, `tar`, `flate2`, `xz2`, `sha2`, `hex`, `walkdir`, `rand`, `shell-words`, `tempfile`)
- Create: `backend/linux/Cargo.toml`, `backend/linux/src/paths.rs`, `backend/linux/src/fs_ops.rs`, `backend/linux/src/store.rs`, `backend/linux/src/prefix.rs`, `backend/linux/src/lib.rs`
- Test: unit tests tersemat / `backend/linux/tests/store_and_prefix.rs`

**Interfaces:**
- Consumes: `dolphin-domain`, `dolphin-backend-api`
- Produces:
  - `LinuxDirs { pub config_dir: PathBuf, pub data_dir: PathBuf, pub cache_dir: PathBuf, pub umu_data_dir: PathBuf }` (`resolve_from_env()`, `ensure_base_directories(&self) -> std::io::Result<()>`)
  - `LinuxBackendConfig { pub dirs: LinuxDirs, pub umu_releases_url: String, pub umu_proton_releases_url: String, pub proton_ge_releases_url: String, pub proton_cachyos_releases_url: String, pub dwproton_releases_url: String, pub dwproton_mirror_url: String, pub runner_cache_ttl: Duration }`
  - `fs_ops::{atomic_write_bytes, calculate_dir_size_bytes, is_safe_user_subdir_for_removal}`
  - `store::{ConfigFileSchema, PersistedInstall, LinuxConfigStore}` (`load_or_init`, `save_atomic`)
  - `prefix::{generate_unique_prefix_path, resolve_effective_wineprefix, validate_prefix_removal}`

- [ ] **Step 1: Siapkan member `backend/linux/Cargo.toml` & workspace deps, lalu tulis failing tests di `backend/linux/tests/store_and_prefix.rs`**
  - Uji `config.json` round-trip `schema_version = 1` + pembuatan `config.json.bak` pada save kedua.
  - Uji **Review Focus #5 (corrupt recovery)**: tulis teks JSON rusak ke `config.json` sementara `config.json.bak` valid -> `LinuxConfigStore::load_or_init` memulihkan config dari `.bak`, memindahkan file rusak ke `config.json.corrupt`, dan mengembalikan warning flag `recovered_from_backup = true`.
  - Uji **Review Focus #2 (symlink loop)**: buat direktori game di `TempDir` berisi 2 file reguler (`100` + `250` bytes) dan 1 symlink memutar ke parent folder -> `calculate_dir_size_bytes` kembali cepat tanpa infinite loop dengan total `350`.
  - Uji prefix helper: `generate_unique_prefix_path` memakai `SHARED` bila `use_shared_prefix = true`, memakai `<GAME><10DIGITS>` bila `false`, dan menghindar tabrakan bila folder sudah ada di disk; `resolve_effective_wineprefix` mengembalikan `<dir>/pfx` bila `<dir>/pfx/drive_c` ada dan `<dir>/drive_c` tidak ada, selain itu mengembalikan `<dir>`.
  - Uji **Review Focus #3 (hard guard uninstall shared prefix)**: `validate_prefix_removal` menolak (`Err`/`false`) bila `use_shared_prefix == true`, **atau** ada install lain dengan path kanonik sama (meskipun `use_shared_prefix == false`), **atau** path mengarah ke `/`, `$HOME`, atau `default_prefix_dir`; dan mengizinkan bila terisolasi unik.

- [ ] **Step 2: Jalankan test crate baru untuk memverifikasi gagal**
  Run: `cargo test -p dolphin-backend-linux --test store_and_prefix`
  Expected: FAIL (`unresolved module` / fungsi belum diimplementasikan).

- [ ] **Step 3: Implementasikan `paths.rs`, `fs_ops.rs`, `store.rs`, dan `prefix.rs`**
  - Daftarkan `dolphin-backend-linux = { path = "backend/linux" }` pada `[workspace.dependencies]` root `Cargo.toml`.
  - Di `paths.rs`, implementasikan `ensure_base_directories` untuk membuat `config_dir`, `data_dir/games`, `data_dir/prefixes`, `data_dir/runners/{UMU-Proton,Proton-GE,Proton-CachyOS,DW-Proton}`, serta `cache_dir/tmp` agar tombol **Open Folder** di panel Runners langsung bekerja meski belum ada versi terpasang.
  - Pastikan semua write memakai pola temp-file -> `sync_all()` -> backup `.bak` -> `rename` (fallback ke `create_dir_all` di parent).
  - `calculate_dir_size_bytes` menggunakan `walkdir::WalkDir::new(root).follow_links(false)` dengan mengabaikan `Err` izin akses per entry (`filter_map(Result::ok)`) agar izin error sebagian tidak menggagalkan kalkulasi seluruh folder.
  - Pastikan `serde` hanya dipakai di DTO `store.rs` (`ConfigFileSchema`), bukan di `shared/domain`.

- [ ] **Step 4: Jalankan test & verifikasi pass**
  Run: `cargo test -p dolphin-backend-linux --test store_and_prefix`
  Expected: PASS seluruh test.

- [ ] **Step 5: Commit**
  ```bash
  git add Cargo.toml Cargo.lock backend/linux
  git commit -m "feat(backend-linux): tambah crate scaffolding, config.json store atomik, dan siklus prefix"
  ```

---

### Task 4: Self-Contained Runtime Bootstrapper (`umu-run` Zipapp + `steamrt3` & `steamrt4`)

**Files:**
- Create: `backend/linux/src/runtime.rs`
- Test: `backend/linux/tests/runtime_bootstrap.rs`

**Interfaces:**
- Consumes: Task 3 (`LinuxDirs`), `reqwest` (`rustls-tls`), `tar`
- Produces:
  - `RuntimeStatus { Ready { umu_run_path: PathBuf }, NotReadyOffline(String), Failed(String) }`
  - `RuntimeManager::new(dirs: LinuxDirs, releases_url: String, http: reqwest::Client)`
  - `RuntimeManager::ensure_ready(&self, notify: impl Fn(BackendEvent) + Send + Sync) -> Result<PathBuf, BackendError>`
  - `RuntimeManager::umu_run_path(&self) -> PathBuf` (`<data_dir>/runtime/umu/umu-run`)

- [ ] **Step 1: Tulis failing tests di `backend/linux/tests/runtime_bootstrap.rs`**
  - Bangun HTTP mock server lokal (`tokio::net::TcpListener` pada `127.0.0.1:0`) yang melayani JSON rilis GitHub tiruan berisi asset `"umu-launcher-1.2.6-zipapp.tar"`, beserta payload tarball berisi file executable stub `umu-run` (skrip `#!/usr/bin/env sh` yang saat dipanggil bersama `PROTONPATH=umu-sniper` membuat direktori marker di `$XDG_DATA_HOME/umu/steamrt3/platform` dan saat `PROTONPATH=umu-steamrt4` membuat direktori marker di `$XDG_DATA_HOME/umu/steamrt4/platform`).
  - Assert `ensure_ready` mengunduh zipapp tar, mengekstrak `umu-run` dengan mode eksekusi (`0o100`), memanggil pre-warm `steamrt3` dan `steamrt4` secara berurutan, dan memancarkan event `Toast` informatif.
  - Uji idempotensi: panggilan kedua `ensure_ready` ketika `umu-run` + kedua folder `steamrt3` & `steamrt4` sudah ada **tidak** melakukan HTTP request tambahan (`hit_count == 1`).
  - Uji arsip `umu-launcher` tanpa binary `umu-run` atau arsip dengan entry `../escape` -> ditolak bersih tanpa file bocor keluar staging.

- [ ] **Step 2: Jalankan test untuk memverifikasi gagal**
  Run: `cargo test -p dolphin-backend-linux --test runtime_bootstrap`
  Expected: FAIL (`runtime` modul belum ada).

- [ ] **Step 3: Implementasikan `backend/linux/src/runtime.rs`**
  - Cek `python3 --version` via `tokio::process::Command` (bisa di-skip/mock via test helper atau pakai `/usr/bin/env python3` — catatan: pada test unit stub, pastikan host test memiliki `python3` atau izinkan opsi `skip_python_check: bool` di internal config test hanya bila CI container minimalis).
  - Fetch rilis zipapp terbaru (`User-Agent: dolphin-launcher/0.1`), pilih asset `*-zipapp.tar` (atau `.tar.gz`/`.tar.xz` yang mengandung `zipapp`), ekstrak aman ke staging temp dir (tolak `..`, absolut, symlink keluar root), temukan file `umu-run`, `chmod 0o755`, pindah atomik ke `<data_dir>/runtime/umu/umu-run`.
  - Pre-warm `steamrt3` (`UMU_NO_PROTON=1`, `PROTONPATH=umu-sniper`, `XDG_DATA_HOME=<umu_parent>`) jika `<umu_data_dir>/steamrt3` kosong/belum ada, diikuti `steamrt4` (`UMU_NO_PROTON=1`, `PROTONPATH=umu-steamrt4`). Lindungi dengan `tokio::sync::OnceCell` / `Mutex` agar panggilan bootstrap & play serentak menunggu proses yang sama tanpa mengunduh dua kali.

- [ ] **Step 4: Jalankan test & verifikasi pass**
  Run: `cargo test -p dolphin-backend-linux --test runtime_bootstrap`
  Expected: PASS seluruh test.

- [ ] **Step 5: Commit**
  ```bash
  git add backend/linux/src/runtime.rs backend/linux/tests/runtime_bootstrap.rs backend/linux/src/lib.rs
  git commit -m "feat(backend-linux): tambah bootstrap runtime mandiri umu-run, steamrt3, dan steamrt4"
  ```

---

### Task 5: Indekser Rilis Proton 4 Sumber & Cache `ETag`

**Files:**
- Create: `backend/linux/src/proton_catalog.rs`
- Test: `backend/linux/tests/proton_catalog.rs`

**Interfaces:**
- Consumes: Task 3 (`LinuxDirs`, `LinuxBackendConfig`), `reqwest`
- Produces:
  - `ProtonSourceKind { UmuProton, ProtonGe, ProtonCachyOs, DwProton }` (`group_name() -> &'static str`)
  - `RunnerArtifactMeta { pub group: String, pub version: String, pub download_url: String, pub checksum_url: Option<String>, pub sha256_hex: Option<String>, pub archive_ext: ArchiveKind }`
  - `ProtonCatalogCache` (membaca/menulis `<cache_dir>/proton_releases.json`)
  - `ProtonCatalogService::load_cached_with_disk(&self) -> (Vec<RunnerGroup>, HashMap<String, RunnerArtifactMeta>)`
  - `ProtonCatalogService::refresh_remote(&self, force: bool) -> Result<(Vec<RunnerGroup>, HashMap<String, RunnerArtifactMeta>, ConnectivityStatus), BackendError>`

- [ ] **Step 1: Tulis failing tests di `backend/linux/tests/proton_catalog.rs`**
  - Mock HTTP lokal yang melayani 4 endpoint: `UMU-Proton` (`.tar.gz` + `.sha256sum`), `Proton-GE` (`GE-Proton*.tar.gz` + `.sha512sum`), `Proton-CachyOS` (mengandung varian `arm64`, `_v3`, non-`slr`, dan `*-slr-x86_64.tar.xz` -> wajib memilih `*-slr-x86_64.tar.xz`), dan `DW-Proton` (`dawn.wine` Forgejo schema `assets[].browser_download_url` + `.tar.xz`).
  - Assert output terurut sesuai 4 grup wajib (`UMU-Proton`, `Proton-GE`, `Proton-CachyOS`, `DW-Proton`) tanpa `Proton Official` atau `Proton-ThirdParty`.
  - Uji `ETag`: request ke-2 saat TTL habis mengirimkan header `If-None-Match`, menerima `304 Not Modified`, dan mempertahankan daftar rilis dari `<cache_dir>/proton_releases.json`.
  - Uji fallback `DW-Proton` mirror: saat URL primer Forgejo mengembalikan `500`/connection refused, service otomatis fallback ke `dwproton_mirror_url` dan tetap mengisi grup `DW-Proton`.
  - Uji **Review Focus #5 (GitHub 403 rate-limit / offline + scan runner lokal)**: siapkan 1 runner ter-install manual di disk `<data_dir>/runners/Proton-GE/GE-Custom-Local/proton` yang tidak ada di API + endpoint GitHub mengembalikan `403` sementara cache tersedia -> `load_cached_with_disk` dan `refresh_remote` tidak panic, menandai `ConnectivityStatus::Limited`/`Offline`, dan `GE-Custom-Local` tetap muncul `installed: true`.

- [ ] **Step 2: Jalankan test untuk memverifikasi gagal**
  Run: `cargo test -p dolphin-backend-linux --test proton_catalog`
  Expected: FAIL (`proton_catalog` belum ada).

- [ ] **Step 3: Implementasikan `backend/linux/src/proton_catalog.rs`**
  - Parser JSON fleksibel yang kompatibel dengan skema GitHub Releases (`tag_name`, `assets[].name`, `assets[].browser_download_url`, `assets[].digest` opsional `"sha256:..."`) maupun skema Forgejo `dawn.wine` (`tag_name`, `assets[].name`, `assets[].browser_download_url`).
  - Pemindai disk `<data_dir>/runners/<GroupName>/<Version>/` yang memvalidasi adanya file `proton` di dalamnya, lalu men-merge hasil disk dengan cache API agar runner terpasang selalu bertanda `installed = true`.

- [ ] **Step 4: Jalankan test & verifikasi pass**
  Run: `cargo test -p dolphin-backend-linux --test proton_catalog`
  Expected: PASS seluruh test.

- [ ] **Step 5: Commit**
  ```bash
  git add backend/linux/src/proton_catalog.rs backend/linux/tests/proton_catalog.rs backend/linux/src/lib.rs
  git commit -m "feat(backend-linux): tambah indekser 4 sumber proton dengan cache etag dan mirror dwproton"
  ```

---

### Task 6: Downloader & Ekstraktor Runner Proton Aman (`RunnerProgress`, SHA, & Unpack)

**Files:**
- Create: `backend/linux/src/proton_installer.rs`
- Test: `backend/linux/tests/proton_installer.rs`

**Interfaces:**
- Consumes: Task 3 (`LinuxDirs`), Task 5 (`RunnerArtifactMeta`, `ArchiveKind`)
- Produces:
  - `RunnerInstallManager::install(&self, meta: &RunnerArtifactMeta, speed_limit_kbps: u64, on_progress: impl Fn(BackendEvent) + Send + Sync) -> Result<PathBuf, BackendError>`
  - `RunnerInstallManager::remove(&self, group_dir_name: &str, version: &str) -> Result<(), BackendError>`
  - `RunnerInstallManager::is_active(&self, version: &str) -> bool`

- [ ] **Step 1: Tulis failing tests di `backend/linux/tests/proton_installer.rs`**
  - Buat arsip `.tar.gz` dan `.tar.xz` valid secara programatik di memory/tempdir berisi wrapper dir `<version>/proton` dan beberapa file library; sediakan di mock HTTP lokal beserta file `.sha256sum` & `.sha512sum`.
  - Assert streaming download memancarkan progres `RunnerProgress` naik dari `0.0` hingga `1.0, installed: true`, dan file `proton` terpasang langsung di `<data_dir>/runners/<GroupName>/<version>/proton` (bukan `<version>/<version>/proton`).
  - Uji checksum mismatch: ubah 1 byte hash pada `.sha256sum` mock -> `install` gagal dengan error validasi/integritas, menghapus file `.part`, dan tidak menciptakan folder di `<data_dir>/runners/`.
  - Uji **Review Focus #4 (path traversal / symlink escape & root layout)**:
    - Arsip `.tar.gz` berisi entry `../evil.txt` -> ditolak bersih (`Err`).
    - Arsip `.tar.gz` berisi symlink ke `/etc/passwd` -> ditolak bersih (`Err`).
    - Arsip yang meletakkan `proton` langsung di root tanpa wrapper subdir juga terpasang rapi di `<data_dir>/runners/<GroupName>/<version>/proton`.
  - Uji `remove`: menghapus `<data_dir>/runners/<GroupName>/<version>/` dengan bersih.

- [ ] **Step 2: Jalankan test untuk memverifikasi gagal**
  Run: `cargo test -p dolphin-backend-linux --test proton_installer`
  Expected: FAIL (`proton_installer` belum ada).

- [ ] **Step 3: Implementasikan `backend/linux/src/proton_installer.rs`**
  - Track active download set (`Mutex<HashSet<String>>`) untuk mencegah dua download bersamaan pada `version` yang sama.
  - Streaming download via `bytes_stream()`, throttle emisi `RunnerProgress` (`0.0..=0.90`, min delta 1% atau 150ms), plus rate limiter sederhana (sleep interval chunk saat `speed_limit_kbps > 0`).
  - Verifikasi SHA256/SHA512 bila tersedia (`sha2` + `hex`).
  - Ekstraksi `.tar.gz` (`flate2::read::GzDecoder`) dan `.tar.xz` (`xz2::read::XzDecoder`) di `tokio::task::spawn_blocking`: inspeksi tiap `entry.path()` dan `link_name()` dari segala komponen `Component::ParentDir` (`..`), `Component::RootDir`, maupun symlink keluar dir tujuan sebelum mengekstrak; flatten bila hanya terdapat 1 direktori induk tunggal yang berisi `proton`, lalu `rename` / move ke `<data_dir>/runners/<GroupName>/<version>/`.

- [ ] **Step 4: Jalankan test & verifikasi pass**
  Run: `cargo test -p dolphin-backend-linux --test proton_installer`
  Expected: PASS seluruh test.

- [ ] **Step 5: Commit**
  ```bash
  git add backend/linux/src/proton_installer.rs backend/linux/tests/proton_installer.rs backend/linux/src/lib.rs
  git commit -m "feat(backend-linux): tambah downloader streaming, verifikasi sha, dan ekstraksi aman proton"
  ```

---

### Task 7: Execution Engine (`umu-run`), Parsing Env/Args, Detach & Monitor Proses

**Files:**
- Create: `backend/linux/src/launcher.rs`
- Test: `backend/linux/tests/launch_engine.rs`

**Interfaces:**
- Consumes: Task 3 (`prefix::resolve_effective_wineprefix`), `shell_words`
- Produces:
  - `LaunchPlan { pub umu_run: PathBuf, pub executable: PathBuf, pub working_dir: PathBuf, pub wineprefix: PathBuf, pub proton_path: PathBuf, pub args: Vec<String>, pub env_pairs: Vec<(String, String)>, pub exit_after_launch: bool }`
  - `parse_env_vars(raw: &str) -> Result<Vec<(String, String)>, BackendError>`
  - `parse_launch_args(raw: &str) -> Result<Vec<String>, BackendError>`
  - `prepare_launch_plan(...) -> Result<LaunchPlan, BackendError>`
  - `spawn_and_track_game(plan: LaunchPlan, connectivity: ConnectivityStatus, on_event: impl Fn(BackendEvent) + Send + Sync + 'static) -> Result<tokio::task::JoinHandle<()>, BackendError>`

- [ ] **Step 1: Tulis failing tests di `backend/linux/tests/launch_engine.rs`**
  - Uji **Review Focus #1 (`parse_env_vars` & `parse_launch_args`)**:
    - Multiline + komentar `#` + kutipan berspasi (`# debug\nWINEDLLOVERRIDES="d3d11=n,b"\nFOO="bar baz" PROTON_LOG=1`) -> menghasilkan `[("WINEDLLOVERRIDES", "d3d11=n,b"), ("FOO", "bar baz"), ("PROTON_LOG", "1")]`.
    - Token rusak tanpa `=` (`INVALID_ENV_TOKEN`) dan kutipan tidak tertutup pada `launch_args` (`--windowed "unclosed`) -> keduanya mengembalikan `Err(BackendError::Validation(_))`.
  - Buat skrip shell stub `fake-umu-run` yang mencatat seluruh argumen CLI, `PWD`, `WINEPREFIX`, `PROTONPATH`, `GAMEID`, serta custom env ke file output JSON/teks di `TempDir`, lalu tunggu ~50ms atau exit sesuai argumen (`--fail` keluar dengan kode `1` + menulis teks ke `stderr`).
  - Uji `spawn_and_track_game` dengan `exit_after_launch = false` (sukses): memancarkan urutan `RunningState::Preparing` → `Launching` → `Running` → `Idle`, dan memverifikasi `WINEPREFIX`, `PROTONPATH`, `GAMEID=umu-default`, `current_dir`, serta argumen tersampaikan utuh.
  - Uji `exit_after_launch = false` + `--fail`: kembali ke `Idle` dan memancarkan `BackendEvent::Toast { is_error: true, detail_log: Some(_), .. }` berisi isi `stderr` dari `fake-umu-run`.
  - Uji `exit_after_launch = true`: memancarkan `RunningState::Running` lalu segera memancarkan `BackendEvent::ExitRequested` (sebelum launcher menutup proses game yang di-detach).

- [ ] **Step 2: Jalankan test untuk memverifikasi gagal**
  Run: `cargo test -p dolphin-backend-linux --test launch_engine`
  Expected: FAIL (`launcher` modul belum ada).

- [ ] **Step 3: Implementasikan `backend/linux/src/launcher.rs`**
  - Parsing `env_vars` per baris (skip baris kosong & `# comment`, split baris memakai `shell_words::split`, validasi tiap token `split_once('=')` dengan key non-empty) sehingga multiline & token spasi keduanya berjalan mulus.
  - Spawn lewat `tokio::process::Command`, `.stdin(Stdio::null())`, tangkap stdout/stderr terbatas ke ring buffer 64 KiB / 200 baris terakhir bila `exit_after_launch == false`; saat `exit_after_launch == true`, set `.stdin/.stdout/.stderr(Stdio::null())` dan `.process_group(0)` (`std::os::unix::process::CommandExt` aman tanpa `unsafe`) agar child terisolasi dan tidak menerima sinyal keluar dari launcher.

- [ ] **Step 4: Jalankan test & verifikasi pass**
  Run: `cargo test -p dolphin-backend-linux --test launch_engine`
  Expected: PASS seluruh test.

- [ ] **Step 5: Commit**
  ```bash
  git add backend/linux/src/launcher.rs backend/linux/tests/launch_engine.rs backend/linux/src/lib.rs
  git commit -m "feat(backend-linux): tambah execution engine umu-run, parser env/args, dan pelacak proses"
  ```

---

### Task 8: Wiring Penuh `LinuxBackend` (`LauncherBackend`) & Uji Integrasi End-to-End

**Files:**
- Modify: `backend/linux/src/lib.rs`
- Test: `backend/linux/tests/linux_backend_e2e.rs`

**Interfaces:**
- Consumes: Semua modul internal Tasks 3–7 (`paths`, `fs_ops`, `store`, `prefix`, `runtime`, `proton_catalog`, `proton_installer`, `launcher`)
- Produces:
  - `pub struct LinuxBackend` (`new() -> Result<Self, BackendError>`, `with_config(config: LinuxBackendConfig) -> Result<Self, BackendError>`) mengimplementasikan penuh trait `LauncherBackend` (`dolphin_backend_api::LauncherBackend`).

- [ ] **Step 1: Tulis failing integration tests di `backend/linux/tests/linux_backend_e2e.rs`**
  - Setup `TempDir` + mock HTTP lokal + fake `umu-run` tarball + fake `Proton-GE` tarball.
  - `bootstrap()` mengembalikan 5 game katalog awal (`builtin_catalog_entries()`), `global_settings.runners_dir == <data_dir>/runners`, `default_prefix_dir == <data_dir>/prefixes`.
  - Panggil `add_install` dengan `existing_install: false` -> ditolak `BackendError::Validation`.
  - Panggil `add_install` dengan `existing_install: true` menunjuk file `.exe` tiruan di disk -> menyetel `installed_version: "Imported"`, `latest_version: "Imported"`, menghitung `installed_size_bytes` dari isi folder game, membuat prefix bernama `<GAME><10DIGITS>`, dan bertahan saat `LinuxBackend::with_config` dikonstruksi ulang (persistensi `config.json`).
  - Uji `install_runner("GE-Proton10-20")`, ubah settings launch (`update_install_setting` untuk `env_vars`, `launch_args`, `executable_path`), lalu panggil `trigger_game_action(&id, GameAction::Launch)` -> verifikasi `RunningState` bertransisi hingga `Idle` dan fake `umu-run` berjalan dengan argumen/env lengkap.
  - Uji **Review Focus #3** end-to-end: aktifkan `use_shared_prefix = true`, import 2 game (`genshin`, `hsr`) ke prefix `SHARED`, matikan `use_shared_prefix = false`, lalu `remove_install` game ke-1 dengan `UninstallOptions { delete_prefix: true, acknowledged: true, delete_game_files: false }` -> folder `SHARED` **tetap utuh** di disk.
  - Uji `copy_authkey` mengembalikan `Err(BackendError::Validation(_))`.

- [ ] **Step 2: Jalankan test end-to-end untuk memverifikasi gagal**
  Run: `cargo test -p dolphin-backend-linux --test linux_backend_e2e`
  Expected: FAIL (`LinuxBackend` trait methods masih stub/unimplemented).

- [ ] **Step 3: Implementasikan penuh `LinuxBackend` dan `impl LauncherBackend for LinuxBackend`**
  - Panggil `config.dirs.ensure_base_directories()` saat konstruksi/startup dan jalankan `tokio::runtime::Builder::new_multi_thread().enable_all().build()` internal, membungkus eksekusi tiap method trait lewat `spawn_bridge` (`async_channel::bounded(1)`) agar pemanggil di GPUI executor tidak pernah menyentuh Tokio reactor langsung.
  - Saat `bootstrap()`, langsung kembalikan snapshot lokal + spawn task background non-blocking: (a) hitung ulang `installed_size_bytes` game yang terpasang bila berubah dan emit `LibrarySynced`/`InstallSelected`, (b) jalankan `RuntimeManager::ensure_ready`, (c) panggil `ProtonCatalogService::refresh_remote(false)` dan emit `RunnersSynced`.
  - Implementasikan seluruh sisa method trait secara bersih: `select_install`, `reorder_installs`, `update_install_setting`, `remove_install` (validasi `acknowledged` + hard guard prefix + jaga konsistensi `selected_install_id`), `trigger_game_action` (hanya `Launch` aktif; lainnya kembalikan `BackendError::Validation` Fase 1), `install_runner`, `remove_runner` (cek tidak dipakai launch aktif), `update_global_settings` (emit `GlobalSettingsUpdated` + `Toast`), `open_external` (`xdg-open` detached pada URL/OpenDir), `copy_authkey` / `queue_command` / `add_repository` / `toggle_manifest` (Fase 1 `Validation` jelas), `subscribe_events`.

- [ ] **Step 4: Jalankan seluruh test `backend/linux` & clippy**
  Run: `cargo test -p dolphin-backend-linux && cargo clippy -p dolphin-backend-linux --all-targets -- -D warnings`
  Expected: PASS seluruh test dan 0 warnings.

- [ ] **Step 5: Commit**
  ```bash
  git add backend/linux
  git commit -m "feat(backend-linux): implementasi penuh trait LauncherBackend dan verifikasi e2e"
  ```

---

### Task 9: Wiring `frontend/app` ke `LinuxBackend` Nyata, `dev.sh`, & Verifikasi Release Workspace

**Files:**
- Modify: `frontend/app/Cargo.toml`, `frontend/app/src/main.rs`, `dev.sh`
- Read/Update if needed: `README.md` (opsional: 1-2 baris catatan flag `--mock-preset` vs default real backend bila diperlukan — cek agar tetap akurat dengan script `dev.sh`)

**Interfaces:**
- Consumes: Task 8 (`dolphin_backend_linux::LinuxBackend`), Task 2 (`frontend/ui_shell`)
- Produces: Binary produksi `dolphin-launcher` memakai `LinuxBackend::new()` secara default; mode development `dev-mock` tetap tersedia lewat `--features dev-mock` dan `./dev.sh`.

- [ ] **Step 1: Tulis/verifikasi test unit seleksi mode CLI di `frontend/app/src/main.rs`**
  Tambahkan unit test kecil untuk parser argumen CLI di `main.rs` (`parse_cli_mode`):
  - Tanpa argumen -> `LaunchBackendMode::LinuxReal`.
  - Dengan `--mock-preset populated` saat fitur `dev-mock` aktif -> `LaunchBackendMode::Mock(MockScenarioPreset::PopulatedIdle)`.
  - Dengan `--help` -> menampilkan bantuan pemakaian tanpa panic.

- [ ] **Step 2: Jalankan test `frontend/app` sebelum perubahan untuk verifikasi baseline / failing test**
  Run: `cargo test -p dolphin-launcher`
  Expected: FAIL pada fungsi `parse_cli_mode` yang baru ditambahkan di test.

- [ ] **Step 3: Implementasikan switch `LinuxBackend` vs `MockBackend` di `frontend/app` dan `dev.sh`**
  - Di `frontend/app/Cargo.toml`: tambahkan `dolphin-backend-linux = { workspace = true }`, ubah `default = []`, `dev-mock = ["dep:dolphin-backend-mock"]`, `dolphin-backend-mock = { workspace = true, optional = true }`.
  - Di `frontend/app/src/main.rs`: konstruksi `Arc::new(LinuxBackend::new()...)` secara default; hanya konstruksi `MockBackend` saat `#[cfg(feature = "dev-mock")]` dan flag `--mock-preset` diberikan; jika `--mock-preset` dilewatkan tanpa feature `dev-mock`, cetak error CLI yang jelas dan exit non-zero.
  - Perbarui `dev.sh`: saat berjalan default (mock mode), jalankan `cargo run -p dolphin-launcher --features dev-mock -- "${APP_ARGS[@]}"`; dukung `./dev.sh --real` untuk menjalankan backend Linux nyata tanpa `--features dev-mock`.

- [ ] **Step 4: Verifikasi seluruh workspace (debug, `--all-features`, clippy, dan release binary)**
  Run:
  1. `cargo clippy --workspace --all-targets -- -D warnings`
  2. `cargo clippy --workspace --all-targets --all-features -- -D warnings`
  3. `cargo test --workspace`
  4. `cargo test --workspace --all-features`
  5. `cargo build --release -p dolphin-launcher`
  6. `./dev.sh --help`
  Expected: SEMUA perintah EXIT 0, nol test terlewati/gagal, nol warning clippy, binary `target/release/dolphin-launcher` terbentuk tanpa error.

- [ ] **Step 5: Commit**
  ```bash
  git add Cargo.toml frontend/app dev.sh
  git commit -m "feat(app): hubungkan dolphin-backend-linux sebagai backend default produksi"
  ```

---

## Ringkasan Verifikasi Akhir Rencana
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo clippy --workspace --all-targets --all-features -- -D warnings`
- `cargo test --workspace --all-features`
- `cargo build --release -p dolphin-launcher`
