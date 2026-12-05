# Changelog v0.3.0 — Optimasi Notifikasi Update Proton & Launcher (UI Gamepad Mode + Cache 15 Menit)

- **Versi:** `v0.3.0` (BETA)
- **Tanggal:** 06-12-26
- **Tipe Perubahan:** MINOR
- **Referensi Perencanaan:** `docs/brains/design/2026-12-06-gamepad-update-notifications-design.md`, `docs/brains/plan/2026-12-06-gamepad-update-notifications-plan.md`

## Ringkasan

Menambahkan tombol ikon **Settings** beserta **badge counter** gabungan notifikasi pembaruan Dolphin Proton & Dolphin Launcher di Top Bar **UI Gamepad Mode**, penanda counter notif per kategori di left rail halaman Settings Gamepad Mode, serta optimasi auto-check update pasca Instant Startup dengan **cache TTL 15 menit**, pengecekan periodik **15 menit hanya saat Idle** (dilarang keras saat game berjalan), dan tombol **Check Update manual bypass cache 100%** (tanpa info/error toast otomatis).

## Detail Perubahan (Keep a Changelog)

### Added (Ditambahkan)
- Menambahkan tombol ikon Settings (`assets/icons/settings.svg`) tepat di kanan ikon Downloads pada Top Bar Gamepad Mode (`ui/src/gamepad_mode/top_bar.rs` & `mod.rs`) yang membuka/menutup `SettingsDrawer`, lengkap dengan helper badge (`proton_update_badge_count`, `app_update_badge_count`, `total_settings_update_badge_count`) untuk menampilkan counter `1` atau `2` (termasuk status `ReadyToRestart`).
- Menambahkan penanda badge counter (`1`) di ujung kanan item left rail `Dolphin Proton` dan `Launcher Updates` pada halaman Settings Gamepad Mode (`ui/src/gamepad_mode/settings_panel.rs`).
- Menambahkan `UPDATE_CHECK_CACHE_TTL_SECS = 15 * 60` (`900` detik), `CachedAppUpdateEntry`, field backward-compatible (`#[serde(default)]`) pada `StartupSyncState`, serta method `should_sync_app_update`, `mark_app_update_synced`, dan `cached_app_update` di `crates/storage/src/fast_startup.rs`.
- Menambahkan `sync_cache_lock` beserta helper sinkron `read_sync_cache` & `update_sync_cache` pada `LinuxBackendInner` (`crates/backend-linux/src/state.rs` & `lib.rs`) untuk mencegah *lost update* pada `startup-cache-state.json`.
- Menambahkan `run_background_app_update_sync` (`crates/backend-linux/src/ops/app_update_ops.rs`) dan `run_periodic_proton_update_check` (`crates/backend-linux/src/ops/proton_ops.rs`) yang berjalan pasca `POST_RENDER_SYNC_DELAY` (120 ms) dan pada loop periodik 15 menit khusus saat `RunningState::Idle` (tanpa info/error toast otomatis).
- Menambahkan unit tests dan integration tests E2E di `crates/storage/src/fast_startup.rs`, `ui/src/gamepad_mode/top_bar.rs`, `ui/src/gamepad_mode/settings_panel.rs`, `crates/backend-linux/tests/app_updater_e2e.rs`, dan `crates/backend-linux/tests/proton_updater_e2e.rs`.

### Changed (Diubah)
- Memperbarui TTL `StartupSyncCache::should_sync_proton` menjadi 15 menit (`UPDATE_CHECK_CACHE_TTL_SECS`) dan memigrasikan seluruh akses `StartupSyncCache` di `proton_ops.rs`, `app_update_ops.rs`, serta `(a2)` media sync di `library_ops.rs` melalui `read_sync_cache`/`update_sync_cache` pasca-`.await`.
- Menambahkan guard `RunningState::Idle` dan `AtomicFlagGuard` pada `run_startup_proton_sync`, `run_check_proton_update`, dan `run_background_app_update_sync` (termasuk guard operasi aktif sebelum cabang cache hit), sembari memastikan tombol Check Update manual selalu bypass cache 100% dan memperbarui cache pasca fetch sukses.

### Removed (Dihapus)
- Menghapus blok auto-check App Update lama beserta info toast startup di `ui/src/root_shell/mod.rs` (dimigrasikan sepenuhnya ke background post-render sync di `bootstrap_impl` tanpa menyentuh UI Classic Mode).

## Lokasi Commit & File Berubah

- **Branch:** `feat/gamepad-update-notifications`
- **Daftar Commit:**
  - `8bbb3ab` — docs(brains): simpan dokumen perencanaan gamepad-update-notifications
  - `ea385a4` — feat(gamepad-update-notifications): Task 1 - cache TTL 15 menit Proton dan App Update di fast_startup
  - `54d7137` — feat(gamepad-update-notifications): Task 2 - ikon Settings top bar, badge rail, dan hapus startup check lama
  - `838289b` — feat(gamepad-update-notifications): Task 3 - tambah sync_cache_lock dan helper read/update_sync_cache
  - `a853c90` — feat(gamepad-update-notifications): Task 4 - auto-check 15m idle-only dan manual bypass cache
  - `b1a8d28` — test(gamepad-update-notifications): Task 5 - E2E cache 15m, guard running, dan bypass manual
- **File yang Berubah:**
  - `[M]` `crates/backend-linux/src/lib.rs`
  - `[M]` `crates/backend-linux/src/ops/app_update_ops.rs`
  - `[M]` `crates/backend-linux/src/ops/library_ops.rs`
  - `[M]` `crates/backend-linux/src/ops/proton_ops.rs`
  - `[M]` `crates/backend-linux/src/state.rs`
  - `[M]` `crates/backend-linux/tests/app_updater_e2e.rs`
  - `[M]` `crates/backend-linux/tests/proton_updater_e2e.rs`
  - `[M]` `crates/storage/src/fast_startup.rs`
  - `[A]` `docs/brains/design/2026-12-06-gamepad-update-notifications-design.md`
  - `[A]` `docs/brains/plan/2026-12-06-gamepad-update-notifications-plan.md`
  - `[M]` `ui/src/gamepad_mode/mod.rs`
  - `[M]` `ui/src/gamepad_mode/settings_panel.rs`
  - `[M]` `ui/src/gamepad_mode/top_bar.rs`
  - `[M]` `ui/src/root_shell/mod.rs`

## Catatan Dampak & Regresi (Untuk systematic-debugging)

- **Area / Fitur Terdampak:** `crates/storage/src/fast_startup.rs` (`startup-cache-state.json`), `crates/backend-linux` (`state`, `lib`, `proton_ops`, `app_update_ops`, `library_ops`), `ui/src/root_shell/mod.rs`, dan `ui/src/gamepad_mode/` (`top_bar`, `mod`, `settings_panel`). Tidak mengubah UI Classic Mode (`ui/src/dynamic_island/`, `ui/src/home_stage/`).
- **Verifikasi:**
  - Audit Verifier (`Gemini 4 Neon (Medium)`) `[verified]`: `cargo clippy --workspace --all-targets -- -D warnings` (0 warning), `cargo test -p dolphin-storage -p dolphin-backend-linux -p dolphin-ui --quiet` (261/261 lulus, termasuk `app_updater_e2e` 9/9 dan `proton_updater_e2e` 8/8), dan `cargo test --workspace` (lulus penuh).
