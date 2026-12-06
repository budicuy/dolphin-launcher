# Changelog v0.6.0 — Persistent Per-Game Symlink Overlay Prefix

- **Versi:** `v0.6.0` (BETA)
- **Tanggal:** 06-12-26
- **Tipe Perubahan:** MINOR
- **Referensi Perencanaan:** `docs/brains/design/2026-12-06-persistent-symlink-overlay-prefix-design.md` dan `docs/brains/plan/2026-12-06-persistent-symlink-overlay-prefix-plan.md`

## Ringkasan

Mengisolasi instance `wineserver` setiap game menggunakan direktori *Persistent Per-Game Symlink Overlay* (`<prefixes_root>/overlays/<sanitized_id>/pfx`) dengan bootstrap eksplisit `prefixes/SHARED/pfx` di fase `Preparing`, sehingga beberapa game anti-cheat kernel (WuWa, HSR, ZZZ, NTE, PGR, Endfield, HI3) dapat berjalan bersamaan tanpa konflik `HoYoProtect`/`ACE-BASE` maupun duplikasi `drive_c` dan `shadercache`.

## Detail Perubahan (Keep a Changelog)

### Added (Ditambahkan)
- API Persistent Symlink Overlay & penghapusan *symlink-safe* di `crates/wine-prefix/src/lib.rs`: `OVERLAYS_DIR_NAME`, `OVERLAY_VERSION_MARKER_FILE`, `overlays_root_path`, `game_overlay_prefix_path`, `shared_prefix_needs_bootstrap`, `ensure_game_overlay_prefix`, `remove_dir_symlink_safe`, `remove_game_overlay_prefix`, dan `remove_all_overlay_prefixes`.
- `LaunchPlan.shader_cache_path: Option<PathBuf>`, `read_proton_version`, dan `bootstrap_shared_prefix` di `crates/game-launcher/src/lib.rs` (9 env vars Proton lengkap, timeout 120s + `SIGKILL -pgid` + `child.wait().await`, *best-effort* executable `wineserver -w`, serta fallback atomik `.dolphin-proton-version`).
- `LinuxBackendInner.shared_prefix_bootstrap_lock: tokio::sync::Mutex<()>` di `crates/backend-linux/src/state.rs` & `lib.rs` untuk serialisasi *double-checked locking* saat cold-start konkuren.
- Suite tes unit/integrasi baru di `crates/wine-prefix/tests/prefix_ops.rs`, `crates/game-launcher/tests/launch_plan.rs`, `crates/backend-linux/src/ops/{runner_prefix_ops,library_ops}.rs`, serta E2E lifecycle lengkap `persistent_symlink_overlay_bootstrap_concurrent_launch_and_cleanup` di `crates/backend-linux/tests/launch_engine.rs`.

### Changed (Diubah)
- `crates/backend-linux/src/ops/launch_ops.rs`: setiap peluncuran game menjalankan cek/bootstrap `SHARED` bila perlu (dengan toast `"Preparing shared Wine prefix..."`), membuat/menyegarkan overlay `<prefixes_root>/overlays/<sanitized_id>/pfx` (mempertahankan file `user.reg`/`userdef.reg` hasil CoW Wine dan menyegarkan `system.reg` saat versi Proton naik), menerapkan `ensure_wine_systray_hidden` pada overlay NTE, dan mengarahkan default `shader_cache_path` ke `SHARED/shadercache` sebelum `plan.env_pairs`.
- `crates/wine-prefix/src/lib.rs` (`list_prefixes_for_schema`): mengabaikan direktori `overlays` agar UI Prefix Manager tetap hanya menampilkan prefix utama (`SHARED`).
- `crates/backend-linux/src/ops/runner_prefix_ops.rs`: menolak `"overlays"` pada `delete_prefix_impl` & `delete_game_data_in_prefix_impl`, membersihkan seluruh `overlays/` saat `SHARED` dihapus, dan menggabungkan `removed_overlay` ke `removed_any` saat membersihkan data game di `SHARED`.
- `crates/backend-linux/src/ops/library_ops.rs`: membersihkan direktori overlay per-install secara *symlink-safe* pada `remove_install_impl` tanpa menyentuh `SHARED/pfx/drive_c`.
- `crates/backend-linux/tests/{linux_backend_e2e.rs, proton_updater_e2e.rs}`: disesuaikan dengan pre-seed `SHARED/pfx` dan asersi overlay `WINEPREFIX` + `STEAM_COMPAT_SHADER_PATH`.

## Lokasi Commit & File Berubah

- **Branch:** `feat/symlink-overlay-prefix`
- **Daftar Commit:**
  - `f9187b5` — docs(brains): simpan dokumen perencanaan persistent-symlink-overlay-prefix
  - `3ce45f3` — feat(wine-prefix): Task 1 - persistent per-game symlink overlay and symlink-safe removal API
  - `b4c6d9c` — feat(game-launcher): Task 2 - shader_cache_path override, read_proton_version, and bootstrap_shared_prefix
  - `5e37c59` — feat(backend-linux): Task 3 - double-checked shared prefix bootstrap lock and per-game overlay launch
  - `44375ad` — feat(backend-linux): Task 4 - guard overlays dir and clean overlays in Prefix Manager
  - `d59dbb0` — feat(backend-linux): Task 5 - symlink-safe overlay cleanup on remove_install
  - `3502791` — test(overlay-prefix): Task 6 - adapt E2E tests and add full persistent overlay lifecycle E2E
- **File yang Berubah:**
  - `[M] crates/backend-linux/src/lib.rs`
  - `[M] crates/backend-linux/src/ops/launch_ops.rs`
  - `[M] crates/backend-linux/src/ops/library_ops.rs`
  - `[M] crates/backend-linux/src/ops/runner_prefix_ops.rs`
  - `[M] crates/backend-linux/src/state.rs`
  - `[M] crates/backend-linux/tests/launch_engine.rs`
  - `[M] crates/backend-linux/tests/linux_backend_e2e.rs`
  - `[M] crates/backend-linux/tests/proton_updater_e2e.rs`
  - `[M] crates/game-launcher/src/lib.rs`
  - `[M] crates/game-launcher/tests/launch_plan.rs`
  - `[M] crates/wine-prefix/src/lib.rs`
  - `[M] crates/wine-prefix/tests/prefix_ops.rs`
  - `[A] docs/brains/design/2026-12-06-persistent-symlink-overlay-prefix-design.md`
  - `[A] docs/brains/plan/2026-12-06-persistent-symlink-overlay-prefix-plan.md`

## Catatan Dampak & Regresi (Untuk systematic-debugging)

- **Area / Fitur Terdampak:** `dolphin-wine-prefix`, `dolphin-game-launcher`, dan `dolphin-backend-linux` (`launch_ops`, `runner_prefix_ops`, `library_ops`, `state`).
- **Verifikasi:** `cargo test --workspace` (**615 passed**, 0 failed), `cargo clippy --workspace --all-targets -- -D warnings` (0 warning), serta live testing nyata menjalankan **HSR + WuWa + ZZZ** secara bersamaan (3 `wineserver` terisolasi, total `prefixes/overlays/` 528 KB, 0 error anti-cheat, 0 zombie pasca End Session).
