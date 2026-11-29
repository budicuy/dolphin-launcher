# Direct Game Download, Version-Aware Update, & Cached Media Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task inside an isolated git worktree (`superpowers:using-git-worktrees`). Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Mengimplementasikan sistem download game langsung (minimal core files, tanpa ekstrak ZIP 2× disk), delta update wajib (`Update` button lock), import fleksibel dengan opsi verifikasi, HTTPS JSON manifest repos, dan cache background gambar + video progresif untuk 4 game Global (`genshin`, `hsr`, `zzz`, `wuwa`).

**Architecture:** Arsitektur Hybrid memisahkan konfigurasi game stabil (`GameManifestSpec` built-in + override HTTPS via menu Repos) dari resolusi versi & daftar file/chunk real-time ke API resmi (`sg-hyp-api` / Sophon Zstd+Protobuf untuk HoYoverse Global; `prod-alicdn-gamestarter.kurogame.com` `G153` untuk Wuthering Waves). Unduhan dijalankan oleh streaming downloader Pure Rust berbasiskan `.hxpart` atomic write, verifikasi MD5, `.dolphin-manifest.json` untuk keamanan file mod, serta cache media `<cache_dir>/media/<game_id>/` dengan 4 tahap loading non-blocking di `BackgroundStage`.

**Tech Stack:** Rust (`tokio`, `reqwest` dengan fitur `gzip` & `stream`, `serde_json`, `zstd`, `md-5`, `hex`, `libc::statvfs`), GPUI (`gpui-ce 0.3.0`), `ffmpeg` pipe streaming untuk playback background video (dengan fallback otomatis ke gambar statis).

**Spec:** [docs/superpowers/specs/2026-11-17-direct-game-download-design.md](file:///home/budicuy/Dokumen/PROJEK/dolphin-launcher/docs/superpowers/specs/2026-11-17-direct-game-download-design.md)

---

## Global Constraints

- Eksekusi dilakukan di git worktree terisolasi (`superpowers:using-git-worktrees`) setelah pengguna memberi izin eksekusi.
- Fokus **server Global** untuk 4 judul: `genshin` (`gopR6Cufr3`), `hsr` (`4ziysqXOQ8`), `zzz` (`U5hbdsT9W7`), dan `wuwa` (`G153`). Judul `endfield` tetap *Import Existing only* pada fase ini.
- Boundary `dolphin-domain` dan `dolphin-backend-api` tetap bebas dari `tokio` maupun `gpui`.
- Pure Rust full-manifest chunk & file diffing saja; tidak menggunakan binary patcher `hdiff`/`krdiff` C FFI.
- Antrean download menjaga kontrak 1 job aktif per waktu (`QueueSnapshot.running: Option<QueueJob>`); `global.max_concurrent_downloads` mengatur paralelisme worker chunk/file dalam 1 job (clamped `1..=8`).
- `determine_button_type`: instalasi dengan versi tervalidasi tertinggal (`installed_version != latest_version` dan bukan `"Imported"`) **wajib** menghasilkan `ButtonType::Update` termasuk saat `Offline`; instalasi berstatus `"Imported"` tetap menghasilkan `ButtonType::Launch`.
- Media gambar/video **hanya** diambil dari sumber resmi pada 3 momen: (1) selesai Import Existing Game, (2) Download / Update Game, (3) Verify / Check Update. Startup biasa & perpindahan kartu game wajib memakai cache lokal.
- Semua komponen UI baru mematuhi `DesignTokens` (zero literal hex color atau literal `px(...)`).
- Setiap perintah `cargo` / `git` dalam sesi implementasi dibungkus `timeout` agar tidak hang.

## Review Focus

1. **Path traversal / symlink escape pada `dest` / `asset_name` manifest:** Nama file dari JSON/Protobuf eksternal yang mengandung `..`, leading `/`, backslash Windows `\`, drive prefix, atau melewati symlink keluar dari `install_dir` harus ditolak (`BackendError::Validation`) sebelum menyentuh disk (uji di Task 3, Task 4, dan Task 5).
2. **Penghapusan file mod/user & folder non-empty saat Update/Cancel:** `Update` hanya boleh menghapus file usang yang tercatat di `.dolphin-manifest.json` sebelumnya (file mod seperti XXMI/ReShade tidak boleh terhapus), dan `FreshInstall` Cancel tidak boleh menghapus isi folder pre-existing user yang non-empty (uji di Task 5).
3. **Crash / restart recovery saat download berjalan:** Memastikan job yang sebelumnya `running` atau `paused` tersimpan di `<data_dir>/downloads/<install_id>.json` dan saat `bootstrap()` berikutnya otomatis dipulihkan ke `QueueSnapshot.paused_jobs` tanpa auto-download diam-diam (uji di Task 5 dan Task 6).
4. **Media cache tidak pernah me-request jaringan saat startup/switch & fallback aman saat video corrupt/tanpa `ffmpeg`:** Memastikan `bootstrap()` dan `select_install()` tidak menembak endpoint media ketika cache valid sudah ada, serta `BackgroundStage` tidak pernah menampilkan blank hitam bila video belum selesai diunduh atau gagal didekode (uji di Task 7).
5. **Respon gzip Kuro CDN & wire-tag Protobuf Sophon default value omitted:** Memastikan parser Kuro menangani payload JSON gzip dari AliCDN maupun plain JSON, dan decoder protobuf Sophon menangani `chunk_on_file_offset` (tag `3`) yang di-omit proto3 saat nilainya `0` serta field `4`/`5`/`7` exact `AssetChunk` (uji di Task 3 dan Task 4).

---

### Task 1: Domain Contracts, `determine_button_type` Rules, & Backend Trait Extensions

**Files:**
- Modify: `shared/domain/src/library.rs`
- Modify: `shared/domain/src/settings.rs`
- Modify: `shared/domain/src/events.rs`
- Modify: `shared/domain/src/lib.rs`
- Modify: `backend/api/src/lib.rs`
- Modify: `backend/mock/src/lib.rs`
- Test: `shared/domain/tests/button_state_machine.rs`
- Test: `shared/domain/tests/domain_models.rs`
- Test: `backend/mock/tests/mock_scenarios.rs`

**Interfaces:**
- Produces:
  - `ManifestProviderKind { HoyoverseSophon, KuroCdn }`
  - `BackgroundMediaMode { Video, Image }` (default `Video`)
  - `OptionalPackageInfo { id: String, label: String, download_size_bytes: u64, required_disk_bytes: u64 }`
  - `GameManifestSpec`, `GamePreflightInfo` (termasuk `optional_packages: Vec<OptionalPackageInfo>`), `MediaAssetInfo` di `dolphin_domain`
  - `CreateInstallRequest::{verify_on_import: bool, selected_optional_packages: Vec<String>}`
  - `InstallDetails::{background_video_path: Option<String>, media_mode: BackgroundMediaMode, version_synced: bool}`
  - `InstallCard.background_video_path: Option<String>`
  - `InstallSettings.background_media_mode: BackgroundMediaMode`, `InstallSettingPatch.background_media_mode: Option<BackgroundMediaMode>`
  - `GlobalSettings.default_background_mode: BackgroundMediaMode`, `GlobalSettingsPatch.default_background_mode: Option<BackgroundMediaMode>`
  - `BackendEvent::MediaCacheUpdated { game_id: String, image_path: Option<String>, video_path: Option<String> }`
  - `LauncherBackend::{resolve_game_preflight(&self, game_id: &str, install_dir: &str) -> BackendFuture<Result<GamePreflightInfo, BackendError>>, check_game_updates(&self) -> BackendFuture<Result<(), BackendError>>, verify_install(&self, install_id: &str) -> BackendFuture<Result<(), BackendError>>}`

- [ ] **Step 1: Write failing tests for `"Imported"` launch flexibility, strict `Update` lock, and manifest/media structs**
  Tambahkan test di `shared/domain/tests/button_state_machine.rs`:
  - `imported_unknown_version_allows_launch_even_with_latest`: `installed_version: Some("Imported")`, `latest_version: Some("3.7.1")` → `ButtonType::Launch`.
  - `validated_outdated_version_forces_update`: `installed_version: Some("3.7.0")`, `latest_version: Some("3.7.1")` → `ButtonType::Update`.
  Tambahkan test di `shared/domain/tests/domain_models.rs`:
  - `background_media_mode_defaults_to_video_and_preflight_constructs`.

- [ ] **Step 2: Run domain tests to verify failure**
  Run: `timeout 60s cargo test -p dolphin-domain`
  Expected: FAIL (`imported_unknown_version_allows_launch_even_with_latest` returns `Update` instead of `Launch`, new types missing).

- [ ] **Step 3: Implement domain model additions & update `determine_button_type`**
  Di `shared/domain/src/library.rs`: perbarui `determine_button_type` agar `"Imported"` dan `"Unknown"` (atau `installed.trim().is_empty()`) diperlakukan sebagai markerless import sehingga tetap mengembalikan `ButtonType::Launch`; tambahkan `verify_on_import: bool` dan `selected_optional_packages: Vec<String>` pada `CreateInstallRequest`, `background_video_path`/`version_synced`/`media_mode` pada `InstallDetails`/`InstallCard`, serta definisikan `ManifestProviderKind`, `OptionalPackageInfo`, `GameManifestSpec`, `GamePreflightInfo`, `BackgroundMediaMode`, `MediaAssetInfo`.
  Di `shared/domain/src/settings.rs` & `events.rs`: tambahkan `background_media_mode` / `default_background_mode` (default `BackgroundMediaMode::Video`) dan `BackendEvent::MediaCacheUpdated`.
  Di `backend/api/src/lib.rs`: tambahkan 3 method baru pada trait `LauncherBackend`.

- [ ] **Step 4: Implement matching updates in `backend/mock/src/lib.rs` & adjust mock/UI callers compiling against `CreateInstallRequest` / `InstallDetails` / `InstallCard`**
  Implementasikan `resolve_game_preflight`, `check_game_updates`, dan `verify_install` di `backend/mock/src/lib.rs`, serta update struct literal di workspace tests bila ada field baru tanpa `..Default::default()`.

- [ ] **Step 5: Run workspace compile + tests for domain & mock**
  Run: `timeout 120s cargo test -p dolphin-domain -p dolphin-backend-mock`
  Expected: PASS (all tests green).

- [ ] **Step 6: Commit Task 1**
  ```bash
  git add shared/domain backend/api backend/mock frontend/
  git commit -m "feat(domain,api): add manifest/media types, preflight API, and flexible import button rules"
  ```

---

### Task 2: Dependencies, Built-in Manifest Registry, & HTTPS `Repos` Sync (`backend/linux`)

**Files:**
- Modify: `Cargo.toml`
- Modify: `backend/linux/Cargo.toml`
- Create: `backend/linux/src/game_manifest.rs`
- Modify: `backend/linux/src/lib.rs`
- Modify: `backend/linux/src/store.rs`
- Test: `backend/linux/tests/game_manifest.rs`

**Interfaces:**
- Consumes: `GameManifestSpec`, `ManifestProviderKind`, `RepoEntry`, `RepoInfo`, `AddRepoRequest` from `dolphin_domain`
- Produces:
  - `GameManifestRegistry`: `builtin_game_manifests() -> Vec<GameManifestSpec>`, `merge_repositories(&[PersistedRepoSpec]) -> Vec<GameManifestSpec>`, `get(&self, game_id: &str) -> Option<&GameManifestSpec>`
  - `validate_repo_manifest_url(url: &str, branch: Option<&str>) -> Result<ResolvedRepoUrl, BackendError>`
  - `fetch_remote_manifest_repo(http: &reqwest::Client, url: &str, branch: Option<&str>) -> Result<Vec<GameManifestSpec>, BackendError>`

- [ ] **Step 1: Add dependencies to workspace `Cargo.toml` & `backend/linux/Cargo.toml`**
  Tambahkan `zstd = "0.13"`, `md-5 = "0.10"`, `libc = "0.2"`, dan aktifkan fitur `"gzip"` pada `reqwest` di root `Cargo.toml`, lalu referensikan di `backend/linux/Cargo.toml`.

- [ ] **Step 2: Write failing tests in `backend/linux/tests/game_manifest.rs`**
  - `test_builtin_manifests_cover_4_global_games`: memverifikasi `genshin` (`gopR6Cufr3`), `hsr` (`4ziysqXOQ8`), `zzz` (`U5hbdsT9W7`), dan `wuwa` (`G153`) ada dengan endpoint & executable tepat, dan `endfield` bernilai `None`.
  - `test_validate_repo_url_rejects_git_ssh_and_public_http`: `git@github.com:...` dan `http://example.com/m.json` gagal (`Validation`); `https://example.com/m.json`, `https://github.com/user/repo` (+ branch → raw `manifest.json`), dan `http://127.0.0.1:8080/m.json` valid.
  - `test_repo_override_precedence_and_toggle`: repo aktif lebih akhir meng-override `endpoint_url`/`executable_rel_path` built-in; ketika repo di-toggle nonaktif, kembali memakai built-in.

- [ ] **Step 3: Run tests to verify failure**
  Run: `timeout 60s cargo test -p dolphin-backend-linux --test game_manifest`
  Expected: FAIL (`game_manifest` module not found).

- [ ] **Step 4: Implement `backend/linux/src/game_manifest.rs` & wire `add_repository` / `toggle_manifest` in `backend/linux/src/lib.rs` and persistence in `store.rs`**
  Implementasikan skema serialisasi JSON built-in + persistensi `repositories` di `store.json` (beserta cache manifest repo lokal agar tetap offline-ready), dan ganti stub `add_repository`/`toggle_manifest` di `lib.rs` agar meng-fetch, memvalidasi, menyimpan, dan memancarkan `RepositoriesSynced` + `CatalogSynced`.

- [ ] **Step 5: Run tests to verify pass**
  Run: `timeout 60s cargo test -p dolphin-backend-linux --test game_manifest`
  Expected: PASS.

- [ ] **Step 6: Commit Task 2**
  ```bash
  git add Cargo.toml Cargo.lock backend/linux/Cargo.toml backend/linux/src/ backend/linux/tests/game_manifest.rs
  git commit -m "feat(linux): add built-in 4-game global manifest registry and HTTPS JSON repo override"
  ```

---

### Task 3: HoYoverse HYP / Sophon Resolver & Pure-Rust Protobuf Decoder (`backend/linux/src/sophon.rs`)

**Files:**
- Create: `backend/linux/src/sophon.rs`
- Modify: `backend/linux/src/lib.rs` (expose `pub mod sophon;`)
- Test: `backend/linux/tests/sophon_resolver.rs`

**Interfaces:**
- Consumes: `GameManifestSpec`, `MediaAssetInfo`, `md5`, `zstd`
- Produces:
  - `SophonResolvedRelease { version: String, download_size_bytes: u64, required_disk_bytes: u64, url_prefix: String, compressed: bool, assets: Vec<SophonAssetPlan>, optional_packages: Vec<OptionalPackageInfo> }`
  - `SophonAssetPlan { relative_path: String, asset_size: u64, asset_md5: String, is_dir: bool, chunks: Vec<SophonChunkPlan> }`
  - `SophonChunkPlan { chunk_name: String, chunk_decompressed_md5: String, chunk_compressed_md5: String, offset: u64, compressed_size: u64, uncompressed_size: u64 }`
  - `parse_sophon_manifest_protobuf(bytes: &[u8]) -> Result<Vec<SophonAssetPlan>, BackendError>`
  - `resolve_sophon_preflight(http: &reqwest::Client, spec: &GameManifestSpec) -> Result<SophonPreflightMetadata, BackendError>` (daftar ukuran core `"game"` + daftar `OptionalPackageInfo` untuk audio bahasa saja seperti `en-us`, `ja-jp`, `zh-cn`, `ko-kr`)
  - `resolve_sophon_release(http: &reqwest::Client, spec: &GameManifestSpec, selected_components: &[String]) -> Result<SophonResolvedRelease, BackendError>`
  - `fetch_hoyo_media(http: &reqwest::Client, spec: &GameManifestSpec) -> Result<MediaAssetInfo, BackendError>`
  - `read_hoyo_config_ini_version(install_dir: &Path) -> Option<String>`
  - `write_hoyo_config_ini_version(install_dir: &Path, version: &str) -> Result<(), BackendError>`
  - `validate_safe_relative_path(rel: &str) -> Result<PathBuf, BackendError>`

- [ ] **Step 1: Write failing tests in `backend/linux/tests/sophon_resolver.rs`**
  - `test_decode_real_wire_tags_and_default_zero_offset`: uji wire bytes `SophonManifestProto` dengan chunk pertama tidak punya field tag `3` (proto3 default offset `0`), field `4`/`5`/`6`/`7`, plus directory entry (`asset_type == 64`). Assert exact `offset == 0`, `compressed_size`, `uncompressed_size`, `chunk_decompressed_md5`.
  - `test_resolve_sophon_release_filters_core_and_selected_optional_audio`: mock `getGameBranches` + `getBuild` (berisi `game` + `en-us` + `ja-jp` + quest `10108`) + manifest `.zstd`; pastikan default hanya memuat `matching_field == "game"` sementara `en-us`/`ja-jp` hanya ikut jika dipilih di `selected_components`, dan manifest quest tetap terlewati.
  - `test_sophon_rejects_path_traversal_and_absolute_paths`: aset bernama `../evil.dll` atau `/etc/passwd` ditolak (`BackendError::Validation`).
  - `test_config_ini_roundtrip_preserves_other_keys`: membaca & memperbarui `game_version=...` di `[General]` tanpa merusak key lain.

- [ ] **Step 2: Run tests to verify failure**
  Run: `timeout 60s cargo test -p dolphin-backend-linux --test sophon_resolver`
  Expected: FAIL (`sophon` module not found).

- [ ] **Step 3: Implement `backend/linux/src/sophon.rs`**
  Implementasikan decoder wire protobuf Pure Rust (`read_varint`, `skip_unknown_field`), dekompresi `zstd`, query `getGameBranches` → `getBuild` (`plat_app=ddxf6vlr1reo`), query `getAllGameBasicInfo` (ekstrak `backgrounds[0].background.url`, `video.url`, `icon.url`), validasi path relatif ketat, serta parser/writer `config.ini`.

- [ ] **Step 4: Run tests to verify pass**
  Run: `timeout 60s cargo test -p dolphin-backend-linux --test sophon_resolver`
  Expected: PASS.

- [ ] **Step 5: Commit Task 3**
  ```bash
  git add backend/linux/src/sophon.rs backend/linux/src/lib.rs backend/linux/tests/sophon_resolver.rs
  git commit -m "feat(linux): implement HoYoverse Sophon protobuf resolver, media fetcher, and config.ini version sync"
  ```

---

### Task 4: Kuro CDN (`G153` Wuthering Waves) Resolver (`backend/linux/src/kuro_cdn.rs`)

**Files:**
- Create: `backend/linux/src/kuro_cdn.rs`
- Modify: `backend/linux/src/lib.rs` (expose `pub mod kuro_cdn;`)
- Test: `backend/linux/tests/kuro_resolver.rs`

**Interfaces:**
- Consumes: `GameManifestSpec`, `MediaAssetInfo`, `validate_safe_relative_path` (from `sophon.rs` or shared `fs_ops.rs`)
- Produces:
  - `KuroResolvedRelease { version: String, cdn_base_urls: Vec<String>, resources_base_path: String, total_size_bytes: u64, files: Vec<KuroFilePlan> }`
  - `KuroFilePlan { dest: String, md5: String, size: u64 }`
  - `resolve_kuro_release(http: &reqwest::Client, spec: &GameManifestSpec) -> Result<KuroResolvedRelease, BackendError>`
  - `fetch_kuro_media(http: &reqwest::Client, spec: &GameManifestSpec) -> Result<MediaAssetInfo, BackendError>`
  - `detect_kuro_local_version(install_dir: &Path) -> Option<String>`

- [ ] **Step 1: Write failing tests in `backend/linux/tests/kuro_resolver.rs`**
  - `test_kuro_cdn_priority_gzip_and_fallback`: mock `index.json` dikompresi gzip (`Content-Encoding: gzip` & raw gzip body) dengan 2 CDN (`P=100` dan `P=7276`); `P=7276` dipakai duluan dan fallback ke `P=100` bila `P=7276` return 502.
  - `test_kuro_rejects_path_traversal_dest`: entri `dest: "../../escape.exe"` ditolak (`BackendError::Validation`).
  - `test_kuro_media_extracts_first_frame_and_mp4`: mock `launcher/index.json` (`functionCode.background`) → `background/<hash>/en.json` → mengekstrak `firstFrameImage` dan `backgroundFile` (saat `backgroundFileType == 2`).

- [ ] **Step 2: Run tests to verify failure**
  Run: `timeout 60s cargo test -p dolphin-backend-linux --test kuro_resolver`
  Expected: FAIL.

- [ ] **Step 3: Implement `backend/linux/src/kuro_cdn.rs`**
  Implementasikan fetch & deteksi gzip JSON (`\x1f\x8b` check + `flate2::read::GzDecoder` bila raw gzip tidak ter-auto-decompress), sort `cdnList` descending by `P`, fallback antar CDN, validasi `dest` aman, fetch `functionCode.background` → `en.json`, serta deteksi versi lokal dari `.dolphin-manifest.json` / `launcherDownloadConfig.json`.

- [ ] **Step 4: Run tests to verify pass**
  Run: `timeout 60s cargo test -p dolphin-backend-linux --test kuro_resolver`
  Expected: PASS.

- [ ] **Step 5: Commit Task 4**
  ```bash
  git add backend/linux/src/kuro_cdn.rs backend/linux/src/lib.rs backend/linux/tests/kuro_resolver.rs
  git commit -m "feat(linux): implement Kuro G153 CDN resolver with gzip handling, CDN fallback, and media lookup"
  ```

---

### Task 5: Streaming Game Downloader, `.hxpart` Atomic Write, `.dolphin-manifest.json`, Delta Update, & Persistent Resume

**Files:**
- Create: `backend/linux/src/game_downloader.rs`
- Modify: `backend/linux/src/lib.rs` (expose `pub mod game_downloader;`)
- Test: `backend/linux/tests/game_downloader.rs`

**Interfaces:**
- Consumes: `SophonResolvedRelease`, `KuroResolvedRelease`, `JobControl`, `QueueCoordinator`, `BackendEvent`, `JobProgressSample`
- Produces:
  - `GameDownloadMode { FreshInstall, Update, VerifyRepair }`
  - `DownloadPlan { Sophon(SophonResolvedRelease), Kuro(KuroResolvedRelease) }`
  - `PersistedDownloadState { install_id, game_id, install_dir, target_version, mode, selected_components: Vec<String>, completed_keys: HashSet<String>, created_files: Vec<String> }` disimpan di `<data_dir>/downloads/<install_id>.json`
  - `DolphinManagedManifest { game_id, version, selected_components: Vec<String>, managed_files: Vec<String> }` disimpan di `<install_dir>/.dolphin-manifest.json`
  - `available_disk_bytes(path: &Path) -> Result<u64, BackendError>` (via `libc::statvfs`)
  - `run_game_download_job(http, state_dir, plan, mode, install_id, install_dir, concurrency, speed_limit_kbps, control, on_event) -> Result<DownloadJobOutcome, BackendError>` (`Completed { version, managed_files }` | `Paused` | `Cancelled`)
  - `load_incomplete_download_states(downloads_dir: &Path) -> Vec<PersistedDownloadState>`

- [ ] **Step 1: Write failing tests in `backend/linux/tests/game_downloader.rs`**
  - `test_sophon_fresh_download_reassembles_chunks_and_verifies_md5`: download 2 file multi-chunk terkompresi Zstd ke `.hxpart`, atomic rename ke file final, dan tulis `.dolphin-manifest.json`.
  - `test_delta_update_skips_matching_files_and_protects_user_mods`: instalasi punya file A (identik), file B (berubah), file C (usang, tercatat di `.dolphin-manifest.json`), dan `Mods/custom_xxmi.ini` (tidak di manifest). Setelah Update: hanya file B & file D baru yang diunduh dari server (assert HTTP hit count == 2!), file C dihapus, dan `Mods/custom_xxmi.ini` tetap utuh!
  - `test_persistent_pause_and_resume_across_restart`: pause di tengah download → verifikasi `<install_id>.json` ditulis dan `.hxpart` dipertahankan → jalankan job baru untuk Resume → pastikan item yang sudah selesai tidak di-HTTP GET ulang!
  - `test_cancel_fresh_install_keeps_preexisting_user_files`: folder install sudah punya `existing_note.txt`, lalu FreshInstall di-cancel → `.hxpart` & file buatan launcher dihapus, `existing_note.txt` tetap aman.
  - `test_preflight_disk_space_check_returns_real_bytes`: uji `available_disk_bytes` pada `tempdir`.

- [ ] **Step 2: Run tests to verify failure**
  Run: `timeout 60s cargo test -p dolphin-backend-linux --test game_downloader`
  Expected: FAIL.

- [ ] **Step 3: Implement `backend/linux/src/game_downloader.rs`**
  Implementasikan:
  - Worker pool paralel dengan `tokio::sync::Semaphore` (`concurrency.clamp(1, 8)`), `JobControl` check + `tokio::select!` pada HTTP read, shared speed-limit token bucket lintas worker, dan throttled `JobProgressSample`.
  - Untuk Sophon: alokasi/seek tulis chunk dekompresi `.hxpart`, cek MD5 per chunk & per file utuh; untuk Kuro: stream per file `.hxpart` (dengan dukungan HTTP `Range` resume bila `.hxpart` sudah ada), cek MD5 file.
  - Mode `Update` / `VerifyRepair`: pre-scan file lokal (cek size dahulu + MD5 paralel via `spawn_blocking` / async file read) agar hanya chunk/file yang berbeda/hilang/korup yang masuk daftar unduh!
  - Kelola `.dolphin-manifest.json` dan `<data_dir>/downloads/<install_id>.json` secara atomic (tulis ke `.tmp` lalu rename).

- [ ] **Step 4: Run tests to verify pass**
  Run: `timeout 60s cargo test -p dolphin-backend-linux --test game_downloader`
  Expected: PASS.

- [ ] **Step 5: Commit Task 5**
  ```bash
  git add backend/linux/src/game_downloader.rs backend/linux/src/lib.rs backend/linux/tests/game_downloader.rs
  git commit -m "feat(linux): implement streaming game downloader with MD5 verify, delta update, and crash-safe resume"
  ```

---

### Task 6: Disk Media Cache (`<cache_dir>/media/<game_id>/`) & Progressive Image/Video Fetch (`backend/linux/src/media_cache.rs`)

**Files:**
- Create: `backend/linux/src/media_cache.rs`
- Modify: `backend/linux/src/lib.rs`
- Test: `backend/linux/tests/media_cache.rs`

**Interfaces:**
- Consumes: `MediaAssetInfo`, `fetch_hoyo_media`, `fetch_kuro_media`
- Produces:
  - `CachedGameMedia { image_path: Option<PathBuf>, video_path: Option<PathBuf> }`
  - `MediaCacheService::read_cached(&self, game_id: &str) -> CachedGameMedia` (pure disk read, 0 network calls!)
  - `MediaCacheService::sync_media_staged(&self, http: &reqwest::Client, spec: &GameManifestSpec, on_update: impl Fn(CachedGameMedia) + Send + Sync + 'static)` — mengunduh gambar dulu ke `.hxpart` → atomic rename → panggil `on_update` (Stage 1), baru mengunduh video di background ke `.hxpart` → atomic rename → panggil `on_update` (Stage 3); skip download jika URL sama dengan `media.json` dan file cache masih ada!

- [ ] **Step 1: Write failing tests in `backend/linux/tests/media_cache.rs`**
  - `test_read_cached_never_hits_network_and_sync_skips_unchanged_urls`: memverifikasi `read_cached` pure disk, dan `sync_media_staged` memancarkan callback pertama setelah gambar selesai lalu callback kedua setelah video selesai, serta pada panggilan kedua dengan URL sama jumlah HTTP hit untuk asset == 0!
  - `test_sync_media_falls_back_cleanly_when_video_url_missing_or_404`: video gagal → gambar tetap tersedia valid & video `.hxpart` dibersihkan.

- [ ] **Step 2: Run tests to verify failure**
  Run: `timeout 60s cargo test -p dolphin-backend-linux --test media_cache`
  Expected: FAIL.

- [ ] **Step 3: Implement `backend/linux/src/media_cache.rs`**
  Implementasikan pembacaan `media.json`, download prioritas gambar dulu lalu video via `.hxpart` + atomic rename, serta penghindaran redownload jika URL match & file valid di disk.

- [ ] **Step 4: Run tests to verify pass**
  Run: `timeout 60s cargo test -p dolphin-backend-linux --test media_cache`
  Expected: PASS.

- [ ] **Step 5: Commit Task 6**
  ```bash
  git add backend/linux/src/media_cache.rs backend/linux/src/lib.rs backend/linux/tests/media_cache.rs
  git commit -m "feat(linux): implement staged media disk cache with image-first priority"
  ```

---

### Task 7: Integrasi End-to-End `LinuxBackend` (Download Baru, Update, Verify, Import Fleksibel, & Crash Recovery)

**Files:**
- Modify: `backend/linux/src/lib.rs`
- Modify: `backend/linux/src/store.rs`
- Modify: `backend/linux/tests/linux_backend_e2e.rs`

**Interfaces:**
- Consumes: `GameManifestRegistry`, `sophon`, `kuro_cdn`, `game_downloader`, `media_cache`
- Produces: Implementasi penuh pada `LinuxBackend` untuk `add_install` (`existing_install: false` & `true` + `verify_on_import`), `trigger_game_action` (`Download`, `Update`, `Pause`, `Resume`, `Cancel`, `Launch`), `resolve_game_preflight`, `check_game_updates`, `verify_install`, serta pemulihan `paused_jobs` saat `bootstrap()`.

- [ ] **Step 1: Write failing E2E tests in `backend/linux/tests/linux_backend_e2e.rs`**
  - Perbarui `test_e2e_add_install_rejects_download_fase_1` → menjadi `test_e2e_add_install_rejects_unsupported_game_download` (memastikan `endfield` ditolak jelas, sedangkan game dengan manifest berjalan).
  - `test_e2e_direct_download_installs_game_applies_preset_and_caches_media`: download penuh dari mock Kuro/Sophon → masuk library dengan `installed_version == latest_version`, preset otomatis terpasang, media cached, dan `background_path` / `background_video_path` terisi.
  - `test_e2e_import_detects_version_or_stays_flexible_and_verifies_on_opt_in`: import folder dengan `config.ini` `game_version=7.1.0` saat server `7.2.0` → status butuh `Update`; import folder tanpa marker & `verify_on_import=false` → versi `"Imported"` (`Launch` tetap bisa), plus sync media cache; import/panggil `verify_install` → sinkron ke `latest_version`.
  - `test_e2e_startup_crash_recovery_restores_paused_download`: letakkan state file `<install_id>.json` + `.hxpart` sebelum init `LinuxBackend` → `bootstrap()` memulihkan job ke `queue.paused_jobs`, tidak langsung mendownload di background.

- [ ] **Step 2: Run E2E tests to verify failure**
  Run: `timeout 60s cargo test -p dolphin-backend-linux --test linux_backend_e2e`
  Expected: FAIL.

- [ ] **Step 3: Wire everything inside `backend/linux/src/lib.rs` & `store.rs`**
  - Tambahkan field `latest_versions` / `cached_manifests` TTL 15 menit & `PersistedInstall.version_synced`.
  - Di `bootstrap()`: isi `background_path` & `background_video_path` dari `media_cache.read_cached(&game_id)` (0 network!), pulihkan job download dari `<data_dir>/downloads/*.json` ke `paused_jobs`, dan spawn background sync versi ringan (`check_game_updates_if_stale`) untuk memperbarui `latest_version` katalog & install.
  - Di `add_install(req)`:
    - Jika `!req.existing_install`: validasi `GameManifestSpec` ada; panggil preflight & cek ruang disk; daftarkan install draft (atau mulai download job di `QueueCoordinator` di background), terapkan preset default saat selesai, sync media cache bertahap.
    - Jika `req.existing_install`: deteksi versi lokal (`config.ini` / metadata Kuro); jika `req.verify_on_import`, antrekan job `VerifyRepair`; selalu picu `media_cache.sync_media_staged` secara async untuk mengambil gambar + video terbaru saat import.
  - Di `trigger_game_action`, `queue_command`, `resolve_game_preflight`, `check_game_updates`, dan `verify_install`: sambungkan pause/resume/cancel ke `game_downloader` & `QueueCoordinator`.

- [ ] **Step 4: Run all `dolphin-backend-linux` tests**
  Run: `timeout 120s cargo test -p dolphin-backend-linux`
  Expected: PASS.

- [ ] **Step 5: Commit Task 7**
  ```bash
  git add backend/linux/src/ backend/linux/tests/
  git commit -m "feat(linux): wire direct game download, update, verify, media sync, and crash recovery in LinuxBackend"
  ```

---

### Task 8: Frontend UI — Progressive Video/Image `BackgroundStage`, `DownloadGameModal`, `GameSettings`, `Repos`, & `HomeOverlays`

**Files:**
- Create: `scripts/build_minimal_ffmpeg.sh`
- Create: `frontend/ui_shell/src/views/video_decoder.rs`
- Modify: `frontend/ui_shell/src/views/background_stage.rs`
- Modify: `frontend/ui_shell/src/views/root_shell.rs`
- Modify: `frontend/ui_shell/src/views/home_overlays.rs`
- Modify: `frontend/ui_shell/src/views/settings_page.rs`
- Modify: `frontend/ui_shell/src/popups/download_game.rs`
- Modify: `frontend/ui_shell/src/popups/game_settings.rs`
- Modify: `frontend/ui_shell/src/popups/add_repo.rs`
- Modify: `frontend/ui_shell/src/popups/mod.rs`
- Modify: `frontend/ui_shell/src/state/library.rs`
- Modify: `frontend/ui_shell/src/state/session.rs`
- Test: `frontend/ui_shell/tests/popups_validation.rs`
- Test: `frontend/ui_shell/tests/home_overlays_format.rs`
- Test: `frontend/ui_shell/tests/reactive_gpui.rs`

**Interfaces:**
- Consumes: `LauncherBackend::{resolve_game_preflight, check_game_updates, verify_install}`, `BackendEvent::MediaCacheUpdated`, `BackgroundMediaMode`, `GamePreflightInfo`
- Produces:
  - Abstraksi `VideoFrameSource` + `FfmpegSidecarDecoder` (`video_decoder.rs`): meresolve binary `ffmpeg` dengan urutan prioritas `<exe_dir>/ffmpeg` → `<exe_dir>/bin/ffmpeg` → `<data_dir>/tools/ffmpeg` → `$PATH/ffmpeg` (memakai minimal build di proses anak terpisah sehingga memory Rust tetap terisolasi aman, dan mudah ditukar ke decoder Pure Rust bila siap).
  - `scripts/build_minimal_ffmpeg.sh`: skrip kompilasi minimal static `ffmpeg` (`--disable-everything --enable-demuxer=mov,mp4,matroska,webm --enable-decoder=vp9,vp8,h264,av1 --enable-parser=vp9,h264 --enable-filter=scale,fps --enable-protocol=file,pipe --enable-muxer=rawvideo --enable-encoder=rawvideo`) untuk di-bundle ke `<exe_dir>/ffmpeg` atau `<data_dir>/tools/ffmpeg`.
  - 4-tier `BackgroundStage`: blur placeholder (`dev_bg`) → cached local image → async video decode loop (`ffmpeg -stream_loop -1 -i <video> -vf scale=1920:-2,fps=24 -f rawvideo -pix_fmt bgra -` → GPUI `RenderImage`, berhenti otomatis saat tab/window idle atau mode diganti ke `Image`, fallback ke cached image jika binary `ffmpeg` tidak ditemukan / gagal).
  - UI `DownloadGameModal` terintegrasi `resolve_game_preflight`: tampilkan checklist paket audio opsional hanya jika `!optional_packages.is_empty()` (default tidak tercentang; hitung total `Required` secara dinamis), dan toggle `"Verify & Sync Version Now"` di mode Import.
  - UI `GameSettingsModal` & Settings: tombol **Check Updates**, **Verify / Repair Files**, dan dropdown/toggle **Background Media Mode (`Video` / `Image`)**.
  - Validasi HTTPS / GitHub shortcut di `AddRepoModal` & `validate_repo_form`.

- [ ] **Step 1: Write failing UI unit/integration tests**
  - Di `frontend/ui_shell/tests/home_overlays_format.rs`: tambah test `determine_button_state_for_imported_vs_outdated_version` & aksi `Update`/`Pause`/`Resume`/`Cancel`.
  - Di `frontend/ui_shell/tests/popups_validation.rs`: update `validate_repo_form` tests (tolak `git@`, terima `https://`), dan test state `DownloadGameModal` mode `Download New Game` (tampilkan `optional_packages` saat tersedia, sembunyikan saat kosong, kalkulasi ukuran dinamis) vs `Import Existing` (`verify_on_import`).
  - Di `frontend/ui_shell/tests/background_stage.rs` (atau di `reactive_gpui.rs`): uji `resolve_ffmpeg_binary` memprioritaskan binary bundled (`<exe_dir>/ffmpeg` / `<data_dir>/tools/ffmpeg`) di atas sistem `$PATH`, serta `BackgroundStage` memuat file gambar absolut dari disk temp, memicu fallback ke cached image saat video tidak ada/invalid, dan membedakan blur placeholder vs sharp cached image.

- [ ] **Step 2: Run UI tests to verify failure**
  Run: `timeout 120s cargo test -p dolphin-ui-shell`
  Expected: FAIL.

- [ ] **Step 3: Implement `video_decoder.rs` + `scripts/build_minimal_ffmpeg.sh` + `BackgroundStage` 4-tier media loader (`background_stage.rs`, `root_shell.rs`, `state/`)**
  Pastikan file `.png`/`.webp` lokal dibaca off-UI-thread via `decode_and_downscale_image`, placeholder saat loading diberi soft blur, resolver `ffmpeg` memprioritaskan binary minimal ter-bundle di `<exe_dir>/ffmpeg` → `<exe_dir>/bin/ffmpeg` → `<data_dir>/tools/ffmpeg` baru fallback `$PATH/ffmpeg`, dan child process `ffmpeg` selalu di-kill/cleanly dropped ketika game aktif berubah, mode diubah ke `Image`, atau view di-drop (`Drop` guard).

- [ ] **Step 4: Implement UI forms & actions (`download_game.rs`, `game_settings.rs`, `settings_page.rs`, `add_repo.rs`, `home_overlays.rs`, `popups/mod.rs`)**
  Gunakan `DesignTokens` sepenuhnya tanpa literal hex/px. Pastikan `DownloadGameModal` memanggil `resolve_game_preflight` saat mode Download aktif atau path install berubah (debounced/async), menampilkan checklist bahasa audio opsional hanya saat `!optional_packages.is_empty()` dengan kalkulasi total `Required` dinamis, menampilkan pesan jelas bila `supports_direct_download == false` (`endfield`), serta menyediakan toggle `Verify & Sync Version Now` pada mode Import.

- [ ] **Step 5: Run full workspace tests & strict clippy**
  Run: `timeout 240s cargo test --workspace && timeout 180s cargo clippy --workspace --all-targets --all-features -- -D warnings`
  Expected: PASS (`0` failures, `0` warnings).

- [ ] **Step 6: Commit Task 8**
  ```bash
  git add frontend/ui_shell/ shared/ backend/
  git commit -m "feat(ui): add 4-tier cached image/video background stage, download preflight UI, and verify/update controls"
  ```

---

## Self-Review Check Notes
- Semua bagian spec (`2026-11-17-direct-game-download-design.md` Section 1–9) terpetakan ke Task 1–8.
- Penamaan tipe konsisten di seluruh `Interfaces`: `GameManifestSpec`, `GamePreflightInfo`, `MediaAssetInfo`, `BackgroundMediaMode`, `resolve_game_preflight`, `check_game_updates`, `verify_install`, `BackendEvent::MediaCacheUpdated`.
- Semua 5 item `Review Focus` memiliki test eksplisit di task pemiliknya.
