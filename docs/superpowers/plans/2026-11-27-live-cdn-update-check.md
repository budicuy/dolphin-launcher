# Rencana Implementasi: Pure Live CDN Update Check (On-Play + Tombol Ikon Check Update)

> **For agentic workers:** Mode eksekusi default sesuai aturan global adalah **Swarm-driven (`gemini-4-hydrogen-low` paralel per wave + verifier akhir `gemini-4-neon-high`)**. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Menghapus seluruh manifest lokal di disk & cache versi lokal, memindahkan pengecekan versi otomatis ke saat user klik **Play** (Opsi 1 + *fail-open* 5 detik), dan menambahkan tombol ikon kecil `Check Update` dengan `TooltipWrapper` (`TooltipPlacement::Top`) di antara tombol Settings dan tombol Play.

**Architecture:** Spesifikasi endpoint CDN 4 game resmi dimuat sekali secara *pure built-in* di `LinuxBackendInner.manifest_registry` (`GameManifestRegistry::from_builtin()`, dengan `LinuxBackend::with_config_and_registry` khusus untuk injeksi mock test in-memory). Seluruh pembandingan versi disatukan di `dolphin_domain::is_update_available` (semver-aware), dan satu fungsi live CDN check (timeout 5 detik, tanpa cache disk) dipakai bersama oleh `GameAction::Launch` (Opsi 1 + fail-open) dan `GameAction::CheckUpdate` (tombol ikon `icons/refresh.svg` dengan `TooltipWrapper` + `TooltipPlacement::Top`).

**Tech Stack:** Rust workspace (`dolphin-domain`, `dolphin-game-manifest`, `dolphin-storage`, `dolphin-components`, `dolphin-backend-linux`, `dolphin-ui`), GPUI, Tokio, Reqwest.

**Spec:** [2026-11-27-live-cdn-update-check-design.md](file:///home/budicuy/Dokumen/PROJEK/dolphin-launcher/docs/superpowers/specs/2026-11-27-live-cdn-update-check-design.md)

## Global Constraints

- Nol file manifest lokal di disk (`~/.local/share/dolphin-launcher/manifests/` tidak lagi dibuat/di-seed/dibaca, `sync_manifests_from_github` dihapus total).
- Nol cache versi game lokal (`latest_version_sync_epoch_s` di `startup-cache-state.json` dan `latest_versions` di `config.json` dihapus; `config.json` dan `startup-cache-state.json` lama yang masih mengandung field tersebut tetap harus ter-deserialize tanpa error).
- `<folder-game>/.dolphin-manifest.json` (`DolphinManagedManifest`) **TIDAK** dihapus karena digunakan oleh `game-downloader` untuk delta update & perlindungan file mod/user.
- `StartupSyncCache` tetap mempertahankan cache media (`media_sync_epoch_s`) dan cache update Dolphin Proton.
- Timeout live CDN version check persis `5` detik (`Duration::from_secs(5)`).
- Saat klik **Play**: jika CDN melaporkan update (`is_update_available == true`), batalkan launch (`RunningState::Idle`), perbarui `inner.latest_versions` in-memory, emit `LibrarySynced` + `InstallSelected`; jika up-to-date atau timeout/offline (*fail-open*), lanjutkan launch Proton.
- Tombol ikon `Check Update` wajib memakai `TooltipWrapper` yang sudah ada di `components/src/tooltip.rs` (diperluas dengan `TooltipPlacement::Top`) dengan teks persis `"Check Update"` dan ikon `icons/refresh.svg`, ditempatkan di antara `[Settings Gear]` dan `[Primary Action Button]`.
- Seluruh teks UI wajib pure English.
- `cargo clippy --workspace --all-targets -- -D warnings` = 0 warning dan seluruh `cargo test --workspace` wajib lulus sebelum build release.

## Review Focus

- **Perbandingan versi numerik vs string:** `"7.10.0"` vs `"7.2.0"` harus dianggap update (`7.10.0 > 7.2.0`), sedangkan `"7.2.0"` vs `"7.1.0"` (downgrade/rollback) atau `"7.2.0"` vs `"7.2.0"` harus `false`, dan markerless (`""`, `"Imported"`, `"unknown"`, `"0.0.0"`) serta `latest == ""` harus selalu `false` baik di tombol CTA maupun di pill hero overlay.
- **State `RunningState::Preparing` tidak boleh nyangkut saat launch ditahan:** ketika `GameAction::Launch` menahan peluncuran karena ada update, `RunningState` harus kembali ke `RunningState::Idle` (dan `SessionChanged` ter-emit jika sempat berubah) agar user bisa langsung klik `Update` atau meluncurkan game lain tanpa error `"A game is already running or preparing to launch"`.
- **Fail-open & timeout pendek pada `Play`:** saat CDN offline, mengembalikan HTTP 500, atau lambat > 5 detik, `GameAction::Launch` harus tetap lanjut menjalankan Proton tanpa menggantung UI atau memblokir launch.
- **Kompatibilitas mundur file JSON lama di disk:** pengguna eksisting masih memiliki key `"latest_versions"` di `config.json` dan `"last_manifests_sync_epoch_s"` / `"latest_version_sync_epoch_s"` di `startup-cache-state.json`; keduanya wajib tetap ter-load mulus tanpa error atau reset config.
- **Tooltip `TooltipPlacement::Top` tidak terpotong & tombol `Check Update` anti double-click:** tooltip harus tampil di atas tombol (`Anchor::BottomLeft` + `.snap_to_window()`), dan tombol `Check Update` harus menonaktifkan klik ganda saat request sedang berjalan atau saat game sedang downloading/launching.

---

### Task 1: Domain `is_update_available` & `GameAction::CheckUpdate`, plus Pure Built-in `game-manifest` (Wave 1)

**Files:**
- Modify: `crates/domain/src/library.rs`
- Modify: `crates/domain/src/lib.rs`
- Modify: `crates/game-manifest/src/lib.rs`
- Modify: `crates/game-manifest/Cargo.toml`
- Modify: `crates/game-manifest/tests/game_manifest.rs`
- Delete: `manifests/index.json`

**Interfaces:**
- Consumes: `GameManifestSpec`, `ManifestProviderKind`, `ButtonDetermineInput`, `ButtonType`, `GameAction`.
- Produces:
  - `dolphin_domain::GameAction::CheckUpdate`
  - `pub fn dolphin_domain::is_update_available(installed_version: &str, latest_version: &str) -> bool`
  - `dolphin_game_manifest::GameManifestRegistry::from_builtin() -> Self`
  - `dolphin_game_manifest::GameManifestRegistry::from_specs(specs: Vec<GameManifestSpec>) -> Self`
  - Menghapus `ensure_local_manifests_seeded`, `load_manifests_from_dir`, `sync_manifests_from_github`, `ManifestIndexFile`.

- [ ] **Step 1: Write failing unit tests for `is_update_available` & `determine_button_type` in `crates/domain/src/library.rs`**

Tambahkan test yang memverifikasi:
- `is_update_available("7.1.0", "7.2.0") == true`
- `is_update_available("7.2.0", "7.10.0") == true`
- `is_update_available("7.2.0", "7.2.0") == false`
- `is_update_available("7.2.0", "7.1.0") == false` (no downgrade)
- `is_update_available("Imported", "7.2.0") == false`, `is_update_available("unknown", "7.2.0") == false`, `is_update_available("0.0.0", "7.2.0") == false`, `is_update_available("", "7.2.0") == false`
- `is_update_available("7.1.0", "") == false`
- `determine_button_type` dengan `latest_version: Some("")` atau `Some("7.1.0")` (downgrade dari `"7.2.0"`) mengembalikan `ButtonType::Launch`.

- [ ] **Step 2: Run domain tests to verify failure**

Run: `cargo test -p dolphin-domain`
Expected: FAIL karena `is_update_available` belum didefinisikan.

- [ ] **Step 3: Implement `GameAction::CheckUpdate` & `is_update_available` in `crates/domain/src/library.rs` and re-export in `crates/domain/src/lib.rs`**

Implementasi `is_update_available(installed_version: &str, latest_version: &str) -> bool`:
- Trim kedua string; kembalikan `false` jika `installed` kosong, `"imported"`, `"unknown"`, `"0.0.0"` (case-insensitive), atau `latest` kosong.
- Parse segmen dot-separated (strip prefix `v`/`V` jika ada) sebagai `Vec<u64>`: jika kedua sisi valid sebagai segmen numerik (minimal 1 segmen), bandingkan secara leksikografis dengan padding `0` di akhir dan kembalikan `latest_nums > installed_nums`.
- Jika salah satu bukan numerik murni, fallback `installed != latest`.
- Gunakan `is_update_available` di `determine_button_type` (tetap pertahankan `(None, Some(latest)) => !input.has_resume_state && !latest.trim().is_empty()`).

- [ ] **Step 4: Refactor `crates/game-manifest` to pure built-in registry (zero filesystem / GitHub sync)**

- Di `crates/game-manifest/src/lib.rs`:
  - Hapus `EMBEDDED_INDEX_JSON`, `ManifestIndexFile`, `ensure_local_manifests_seeded`, `load_manifests_from_dir`, `sync_manifests_from_github`, `GameManifestRegistry::load_from_dir`.
  - Tambahkan `pub fn from_specs(specs: Vec<GameManifestSpec>) -> Self` pada `GameManifestRegistry`.
  - Jadikan `LocalManifestFile` & `LocalManifestMedia` private (`struct`) bila hanya dipakai internal untuk mem-parse `EMBEDDED_GAME_FILES` via `include_str!`.
- Hapus file `manifests/index.json` (yang berisi `<YOUR_GITHUB_USER>`).
- Periksa `crates/game-manifest/Cargo.toml`: hapus dependency yang tidak lagi dipakai (`reqwest`, `dolphin-storage`, `tokio` dev-dep jika tidak dipakai) agar tidak ada unused deps.
- Perbarui `crates/game-manifest/tests/game_manifest.rs` untuk menguji `GameManifestRegistry::from_builtin()` (4 game resmi) dan `GameManifestRegistry::from_specs(...)`.

- [ ] **Step 5: Run tests & clippy for Task 1 crates**

Run: `cargo test -p dolphin-domain -p dolphin-game-manifest && cargo clippy -p dolphin-domain -p dolphin-game-manifest --all-targets -- -D warnings`
Expected: PASS, 0 warnings.

---

### Task 2: Remove Local Manifest Paths & Version Caches in `crates/storage` (Wave 1)

**Files:**
- Modify: `crates/storage/src/paths.rs`
- Modify: `crates/storage/src/store.rs`
- Modify: `crates/storage/src/fast_startup.rs`
- Modify: `crates/storage/tests/storage_ops.rs`

**Interfaces:**
- Consumes: `LinuxDirs`, `BackendSchema`, `StartupSyncState`, `StartupSyncCache`.
- Produces:
  - `LinuxDirs` tanpa `manifests_dir()`.
  - `BackendSchema` tanpa field `latest_versions`.
  - `StartupSyncCache` tanpa `should_sync_manifests`, `mark_manifests_synced`, `should_sync_latest_version`, `mark_latest_version_synced` (media & Proton TTL tetap utuh).

- [ ] **Step 1: Write/update failing tests in `crates/storage/tests/storage_ops.rs` and `crates/storage/src/fast_startup.rs`**

- Pastikan `storage_ops.rs` memiliki test backward-compat bahwa `config.json` lama yang masih menyimpan `"latest_versions": {"wuwa": "3.8.0"}` tetap ter-deserialize bersih ke `BackendSchema` tanpa error.
- Pastikan `fast_startup.rs` memiliki test backward-compat bahwa `startup-cache-state.json` lama dengan `"last_manifests_sync_epoch_s"` dan `"latest_version_sync_epoch_s"` tetap ter-load bersih tanpa error, dan test media + Proton TTL tetap lulus.

- [ ] **Step 2: Remove local manifest & version cache fields/methods in `crates/storage`**

- `crates/storage/src/paths.rs`: hapus `manifests_dir()` dan `fs::create_dir_all(self.manifests_dir())?;` di `ensure_base_directories`.
- `crates/storage/src/store.rs`: hapus `pub latest_versions: std::collections::HashMap<String, String>` dari `BackendSchema` dan inisialisasinya.
- `crates/storage/src/fast_startup.rs`: hapus `last_manifests_sync_epoch_s`, `latest_version_sync_epoch_s`, `should_sync_manifests`, `mark_manifests_synced`, `should_sync_latest_version`, `mark_latest_version_synced`; perbarui komentar modul & unit test.

- [ ] **Step 3: Run tests & clippy for `dolphin-storage`**

Run: `cargo test -p dolphin-storage && cargo clippy -p dolphin-storage --all-targets -- -D warnings`
Expected: PASS, 0 warnings.

---

### Task 3: Add `TooltipPlacement::Top` to Reusable `TooltipWrapper` (Wave 1)

**Files:**
- Modify: `components/src/tooltip.rs`
- Modify: `components/tests/interactive_primitives.rs`

**Interfaces:**
- Consumes: `TooltipWrapper`, `TooltipPlacement`, `DesignTokens`.
- Produces: `dolphin_components::TooltipPlacement::Top` untuk menampilkan floating tooltip di atas target element.

- [ ] **Step 1: Write failing test for `TooltipPlacement::Top` in `components/tests/interactive_primitives.rs`**

Tambahkan assertion `TooltipWrapper::new(|_, _| gpui::div(), "Check Update").placement(TooltipPlacement::Top)` menghasilkan `wrapper.placement_mode() == TooltipPlacement::Top`.

- [ ] **Step 2: Run component test to verify failure**

Run: `cargo test -p dolphin-components`
Expected: FAIL karena `TooltipPlacement::Top` belum ada.

- [ ] **Step 3: Implement `TooltipPlacement::Top` in `components/src/tooltip.rs`**

Tambahkan varian `Top` pada `TooltipPlacement` dan match arm-nya di `TooltipWrapper::render`:
- Jika `self.target_bounds.get()` ada `Some(bounds)`: gunakan `anchored().anchor(Anchor::BottomLeft).position(point(bounds.left(), bounds.top() - t.scale.tooltip_offset())).snap_to_window().child(bubble)`.
- Fallback jika `None`: `anchored().anchor(Anchor::BottomLeft).position_mode(AnchoredPositionMode::Local).offset(point(px(0.0), -t.scale.tooltip_offset())).snap_to_window().child(bubble)`.

- [ ] **Step 4: Run tests & clippy for `dolphin-components`**

Run: `cargo test -p dolphin-components && cargo clippy -p dolphin-components --all-targets -- -D warnings`
Expected: PASS, 0 warnings.

---

### Task 4: Backend Live CDN Check on `Launch` & `CheckUpdate`, Remove Startup Sync/Cache (Wave 2)

**Files:**
- Modify: `crates/backend-linux/src/state.rs`
- Modify: `crates/backend-linux/src/lib.rs`
- Modify: `crates/backend-linux/src/ops/library_ops.rs`
- Modify: `crates/backend-linux/src/ops/download_ops.rs`
- Modify: `crates/backend-linux/src/ops/launch_ops.rs`
- Modify: `crates/backend-linux/tests/linux_backend_e2e.rs`
- Modify: `crates/backend-linux/tests/startup_profile.rs`

**Interfaces:**
- Consumes:
  - `dolphin_domain::{GameAction::CheckUpdate, is_update_available}` (Task 1)
  - `dolphin_game_manifest::GameManifestRegistry::{from_builtin, from_specs}` (Task 1)
  - Updated `LinuxDirs`, `BackendSchema`, `StartupSyncCache` (Task 2)
- Produces:
  - `LinuxBackend::with_config_and_registry(config: LinuxBackendConfig, manifest_registry: game_manifest::GameManifestRegistry) -> Result<Self, BackendError>`
  - `LinuxBackendInner.manifest_registry: game_manifest::GameManifestRegistry`
  - `GameAction::Launch` melakukan verifikasi versi live cepat (timeout 5 detik), menahan launch + update tombol jadi `Update` jika ada versi baru (Opsi 1), *fail-open* jika offline/timeout.
  - `GameAction::CheckUpdate` melakukan verifikasi versi live cepat (timeout 5 detik) per-install tanpa cache disk.

- [ ] **Step 1: Wire built-in `manifest_registry` and remove local manifest/version cache persistence**

- `crates/backend-linux/src/state.rs`: tambah `pub(crate) manifest_registry: game_manifest::GameManifestRegistry` di `LinuxBackendInner`; di `build_install_cards` / `build_install_details`, baca `latest_versions` hanya dari `inner.latest_versions` in-memory (tidak lagi dari `guard.latest_versions`); pakai `inner.manifest_registry` daripada `from_builtin()` berulang.
- `crates/backend-linux/src/lib.rs`: hapus `ensure_local_manifests_seeded`; buat `pub fn with_config_and_registry(config: LinuxBackendConfig, manifest_registry: game_manifest::GameManifestRegistry) -> Result<Self, BackendError>` dan delegasikan `with_config` ke `from_builtin()`; inisialisasi `latest_versions: Mutex::new(HashMap::new())`.
- `crates/backend-linux/src/ops/library_ops.rs`: hapus blok `sync_manifests_from_github` dan cek `latest_version` saat startup di `bootstrap_impl` (tetap pertahankan `spawn_media_sync_task` dan Proton check); ganti seluruh `load_from_dir(...)` → `&inner.manifest_registry`.
- `crates/backend-linux/src/ops/download_ops.rs`: ganti seluruh `load_from_dir(...)` → `&inner.manifest_registry`; hapus penulisan `guard.latest_versions` ke `config.json`; tambahkan `pub(crate) const LIVE_VERSION_CHECK_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5)` dan `pub(crate) async fn resolve_live_version_with_timeout(http: &reqwest::Client, spec: &GameManifestSpec, timeout: std::time::Duration) -> Result<String, BackendError>`.

- [ ] **Step 2: Implement live CDN check in `GameAction::Launch`, `GameAction::CheckUpdate`, and fix `GameAction::Update` optional-pack fallback in `crates/backend-linux/src/ops/launch_ops.rs`**

- Pada `GameAction::Update`: ubah fallback `selected` saat `.dolphin-manifest.json` belum ada dari `.unwrap_or_default()` menjadi `normalize_optional_packages(&inst.game_id, &inst.selected_optional_packages)`.
- Tambahkan handler `GameAction::CheckUpdate`:
  - Cari `inst` dan `spec` di `inner.manifest_registry`; jika game non-katalog, kembalikan `BackendError::Validation("Update check is not supported for this game.".into())`.
  - Panggil `resolve_live_version_with_timeout(&inner.http, &spec, LIVE_VERSION_CHECK_TIMEOUT).await`.
  - Jika `Ok(live_ver)`: perbarui `inner.latest_versions` in-memory (`lv.insert(inst.game_id.clone(), live_ver.clone())`), ambil `(cards, selected_details)` dan emit `LibrarySynced(cards)` + `InstallSelected(details)`. Jika `!is_update_available(&inst.installed_version, &live_ver)`, emit `BackendEvent::info_toast(format!("{} is up to date ({}).", inst.display_name, inst.installed_version))`.
  - Jika `Err(err)`: kembalikan `Err(BackendError::Network(format!("Failed to check for updates: {err}")))`.
- Pada `GameAction::Launch` (setelah klaim `RunningState::Preparing` dan mengaktifkan `launch_reset_guard`, sebelum spawn Proton):
  - Ambil `inst` dan cek apakah `inner.manifest_registry.get(&inst.game_id)` ada `Some(spec)`.
  - Jika ada `spec`, panggil `resolve_live_version_with_timeout(&inner.http, &spec, LIVE_VERSION_CHECK_TIMEOUT).await`.
  - Jika `Ok(live_ver)` dan `is_update_available(&inst.installed_version, &live_ver)`:
    - Perbarui `inner.latest_versions` in-memory (`lv.insert(inst.game_id.clone(), live_ver.clone())`), emit `LibrarySynced` + `InstallSelected`.
    - Biarkan `launch_reset_guard` mengembalikan `RunningState::Idle` (dan emit `SessionChanged` bila sempat mengirim `Preparing`), lalu `return Ok(())` (launch ditahan, tombol berubah menjadi `Update`!).
  - Jika up-to-date atau `Err(_)` (offline/timeout): lanjutkan proses launch Proton secara normal (*fail-open*).

- [ ] **Step 3: Migrate existing tests and add 3 new E2E tests**

- `crates/backend-linux/tests/startup_profile.rs`: hapus panggilan `mark_manifests_synced` / `mark_latest_version_synced` / `should_sync_manifests`, tetap uji media/size fast-startup.
- `crates/backend-linux/tests/linux_backend_e2e.rs`:
  - Migrasi 3 test yang sebelumnya menulis ke `config.dirs.manifests_dir()` agar menggunakan `LinuxBackend::with_config_and_registry(config, GameManifestRegistry::from_specs(vec![...]))`.
  - Sesuaikan test `test_e2e_reorder_and_update_setting_preserve_latest_version_on_cards` agar menguji preservasi `latest_versions` in-memory (mis. setelah `GameAction::CheckUpdate`), bukan dari `schema.latest_versions`.
  - Tambah 3 E2E test baru:
    1. `test_e2e_launch_holds_and_switches_to_update_when_live_cdn_has_newer_version`
    2. `test_e2e_launch_fails_open_when_live_cdn_is_unreachable`
    3. `test_e2e_check_update_action_fetches_live_cdn_without_local_cache`

- [ ] **Step 4: Run tests & clippy for `dolphin-backend-linux`**

Run: `cargo test -p dolphin-backend-linux && cargo clippy -p dolphin-backend-linux --all-targets -- -D warnings`
Expected: PASS, 0 warnings.

---

### Task 5: Home Action Bar `Check Update` Icon Button + `TooltipWrapper` + Synced `is_update_available` (Wave 2)

**Files:**
- Modify: `ui/src/home_stage/home_overlays.rs`
- Modify: `ui/tests/common/mod.rs`

**Interfaces:**
- Consumes:
  - `dolphin_domain::{GameAction::CheckUpdate, is_update_available}` (Task 1)
  - `dolphin_components::{TooltipPlacement::Top, TooltipWrapper}` (Task 3)
- Produces:
  - Tombol ikon kecil `Check Update` (`icons/refresh.svg`) di antara `[Settings Gear]` dan `[Primary Action Button]` dengan tooltip `"Check Update"` (`TooltipPlacement::Top`) dan guard anti double-click.
  - Badge `"Update v{latest_ver} ready"` di hero overlay memakai `is_update_available` agar 100% sinkron dengan tombol `Update`.

- [ ] **Step 1: Update `HomeOverlaysView` in `ui/src/home_stage/home_overlays.rs`**

- Ganti baris 177 `let has_update = installed_ver != latest_ver && installed_ver != "0.0.0";` menjadi `let has_update = dolphin_domain::is_update_available(&installed_ver, &latest_ver);`.
- Tambahkan state di `HomeOverlaysView`:
  - `check_update_tooltip: Entity<TooltipWrapper>` (diinisialisasi di `HomeOverlaysView::new` dengan `TooltipPlacement::Top` dan teks `"Check Update"`).
  - `is_checking_update: bool` (in-flight guard supaya tidak bisa double-click saat request CDN masih berjalan).
- Di `render_action_bar`:
  - Setelah `settings_gear_btn` dan sebelum `primary_btn` (`[Settings Gear] [Check Update] [Primary Action Button]`):
    - Perbarui content builder `check_update_tooltip` (atau simpan state yang dibaca builder) untuk merender tombol kotak ikon ukuran `t.scale.control_height_lg()` (seragam dengan `settings_gear_btn`) dengan ikon `svg().path("icons/refresh.svg").size(t.scale.icon_md())`, `id("action_bar_check_update_btn")`.
    - Tombol dinonaktifkan (muted + `cursor_default` + no-op on click) ketika `self.is_checking_update || is_downloading || is_queued || running != RunningState::Idle`.
    - Saat diklik: set `this.is_checking_update = true`, `cx.notify()`, jalankan `this.backend.trigger_game_action(&target_id, GameAction::CheckUpdate)` di `cx.background_executor()`, lalu reset `this.is_checking_update = false` + tampilkan error toast bila `Err(err)` dan `cx.notify()`.
  - Tampilkan tombol `Check Update` pada action bar game terpasang (sebelah kanan Settings, sebelah kiri Play).
- Di `ui/tests/common/mod.rs`: pastikan mock `trigger_game_action` menerima `GameAction::CheckUpdate` dengan bersih (`Ok(())`).

- [ ] **Step 2: Run UI clippy & tests**

Run: `cargo clippy -p dolphin-ui --all-targets -- -D warnings && cargo test -p dolphin-ui`
Expected: PASS, 0 warnings.

---

### Task 6: Final Verification (`gemini-4-neon-high` Verifier), Release Build, Commit, & Install (Wave 3)

**Files:**
- Read-only audit across entire workspace (`git diff`, dead-code grep).

- [ ] **Step 1: Superpowers Code Review & Dead-Code Audit**
  - Verifikasi 0 sisa referensi ke `ensure_local_manifests_seeded`, `load_manifests_from_dir`, `sync_manifests_from_github`, `should_sync_manifests`, `should_sync_latest_version`, `manifests_dir`, `ManifestIndexFile`, `manifests/index.json`, `schema.latest_versions` di `app/ crates/ ui/ components/`.
  - Audit *spec compliance* + *code quality* terhadap seluruh poin di spec & Review Focus.
- [ ] **Step 2: Fresh Full Workspace Verification**
  - Run: `cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`
  - Expected: 0 warnings, 0 failures.
- [ ] **Step 3: Release Build, Commit, & Install**
  - Run: `cargo build --release -p dolphin-launcher`
  - Commit bersih di `main` (termasuk spec & plan, **JANGAN `git push`**).
  - Install ke `/usr/local/bin/dolphin-launcher` dan verifikasi `sha256sum` identik.
