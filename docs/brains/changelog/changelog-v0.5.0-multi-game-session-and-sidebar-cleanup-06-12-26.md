# Changelog v0.5.0 — Per-Game Multi-Session Launch/End Session & Sidebar Cleanup

- **Versi:** `v0.5.0` (BETA)
- **Tanggal:** 06-12-26
- **Tipe Perubahan:** MINOR
- **Referensi Perencanaan:** `docs/brains/design/2026-12-06-multi-game-session-and-sidebar-cleanup-design.md` dan `docs/brains/plan/2026-12-06-multi-game-session-and-sidebar-cleanup-plan.md`

## Ringkasan

Memperbaiki keterbatasan sesi game tunggal sehingga pengguna dapat meluncurkan dan mengakhiri sesi beberapa game secara bersamaan secara independen per-game di Classic Mode maupun Gamepad Mode, sambil tetap menjaga isolasi proses di *Shared Wine Prefix*, serta menghapus tombol duplikat `+` Add Local Game dari Sidebar kiri bawah.

## Detail Perubahan (Keep a Changelog)

### Added (Ditambahkan)
- `BootstrapSnapshot.running_installs: HashMap<InstallId, RunningState>` dan event `BackendEvent::InstallSessionsChanged(HashMap<InstallId, RunningState>)` di `crates/domain/src/events.rs` untuk pelacakan status per-install sambil mempertahankan aggregate `running_state`.
- Direktori sesi crash-recovery per-install `data_dir/active-sessions/<sanitized_id>.json` (`LinuxDirs::active_sessions_dir()`, `active_session_file_for()`, dan `sanitize_session_filename()`) di `crates/storage/src/paths.rs`.
- `load_all_live_sessions`, `find_session_pids_scoped`, `terminate_session_processes_with_options`, `is_shared_wine_daemon_cmdline`, dan `PersistedSessionInfo::remove_file_if_token` di `crates/game-launcher/src/lib.rs`.
- `SessionState::running_state_for(&self, install_id: &str)` dan `set_running_installs` di `crates/app-state/src/session.rs`.
- E2E test `multi_game_concurrent_launch_and_per_game_end_session_preserves_sibling_in_shared_prefix` di `crates/backend-linux/tests/launch_engine.rs` serta UI test `end_session_button_only_active_for_running_game_not_siblings` di `ui/tests/global_hud_classic.rs`.

### Changed (Diubah)
- `crates/backend-linux/src/{state.rs, lib.rs, ops/launch_ops.rs, ops/library_ops.rs}`: beralih dari handle tunggal ke `active_launch_handles: HashMap<InstallId, RunningProcessSession>` & `running_installs`, agregasi prioritas `Running > Launching > Preparing > Idle`, guard `has_other_session_in_prefix`, serta log sesi per-game `game-session-<sanitized>.log`.
- `crates/system-tray/src/lib.rs` dan `app/src/window_lifecycle.rs`: pemantauan multi-sesi melalui `load_all_live_sessions`, dukungan daftar token `ENV_SKIP_TRAY_SESSION_TOKEN` dipisah koma, serta penghentian aman semua sesi di tray (`stop_all_live_sessions`).
- `ui/src/home_stage/home_overlays.rs` dan `ui/src/gamepad_mode/mod.rs`: mengganti `is_launch_pending: bool` menjadi `pending_launches: HashSet<InstallId>`, tombol **Play / End Session** & **Check Update** membaca `running_state_for(&id)`, sedangkan **Hide to Tray** tetap membaca aggregate `running_state`.

### Removed (Dihapus)
- Tombol duplikat `+` Add Local Game (`add_local_btn_tooltip`, `bottom_divider`, dan import `ActivePopup` tak terpakai) dari kiri bawah `Sidebar` (`ui/src/home_stage/sidebar.rs`).

### Fixed (Diperbaiki)
- Mencegah stale `Idle` callback dan cleanup file sesi lama menimpa sesi relaunch baru (`remove_launch_handle_if_token -> bool` dan `remove_file_if_token`), serta membatasi `clear_up_to_date()` hanya pada game aktif.
- Mengeksklusikan daemon bersama Wine (`wineserver`, `services.exe`, `winedevice.exe`, `plugplay.exe`, `svchost.exe`, `lsass.exe`, `rpcss.exe`, `explorer.exe`, `conhost.exe`, `tabtip.exe`) saat `kill_wineserver == false` dan menggunakan `SIGKILL` langsung pada scoped stop agar signal handler `SIGTERM` milik Proton tidak memanggil `wineserver -k` ke seluruh Shared Prefix.
- Menambahkan `terminated_flag: Arc<AtomicBool>` di `RunningProcessSession` untuk menghilangkan *false error toast* (`Game process terminated abnormally` / `exit code 143`) saat user menekan **End Session**.

## Lokasi Commit & File Berubah

- **Branch:** `feat/multi-game-session`
- **Daftar Commit:**
  - `0407e9b` — docs(brains): simpan dokumen perencanaan multi-game-session
  - `dca3779` — feat(multi-session): Task 3 - hapus tombol Add Local Game dari Sidebar
  - `b9ce194` — feat(multi-session): Task 1 - perluas domain events dan active_sessions_dir di storage
  - `51aa137` — feat(multi-session): Task 2 - isolasi proses Shared Wine Prefix dan load_all_live_sessions di game-launcher
  - `7361ea7` — feat(tray): support multi-session monitoring and comma-separated skip tokens
  - `4999ca4` — feat(backend-linux): track concurrent per-install sessions with shared-prefix safety
  - `71c8d8d` — feat(app-state): track per-install running_installs map and event dispatch
  - `e45c754` — feat(ui): scope Play/End Session and Check Update actions per-game in Classic and Gamepad modes
  - `362fd8b` — test(multi-session): add shared-prefix E2E and per-game End Session UI tests
  - `fbca835` — fix(multi-session): guard stale Idle callbacks, token-checked session cleanup, and per-game up-to-date clear
  - `b9aa4f4` — fix(game-launcher): exclude shared Wine daemons on scoped session stop and eliminate false error toast
  - `49e10e0` — fix(game-launcher): use direct SIGKILL on scoped stop to avoid Proton SIGTERM wineserver -k
- **File yang Berubah:**
  - `[M] app/src/window_lifecycle.rs`
  - `[M] app/tests/cli_and_startup.rs`
  - `[M] crates/app-state/src/dispatcher.rs`
  - `[M] crates/app-state/src/library.rs`
  - `[M] crates/app-state/src/session.rs`
  - `[M] crates/backend-linux/src/lib.rs`
  - `[M] crates/backend-linux/src/ops/launch_ops.rs`
  - `[M] crates/backend-linux/src/ops/library_ops.rs`
  - `[M] crates/backend-linux/src/state.rs`
  - `[M] crates/backend-linux/tests/launch_engine.rs`
  - `[M] crates/domain/src/events.rs`
  - `[M] crates/game-launcher/src/lib.rs`
  - `[M] crates/storage/src/paths.rs`
  - `[M] crates/system-tray/src/lib.rs`
  - `[A] docs/brains/design/2026-12-06-multi-game-session-and-sidebar-cleanup-design.md`
  - `[A] docs/brains/plan/2026-12-06-multi-game-session-and-sidebar-cleanup-plan.md`
  - `[M] ui/src/entities/dispatcher.rs`
  - `[M] ui/src/gamepad_mode/mod.rs`
  - `[M] ui/src/home_stage/home_overlays.rs`
  - `[M] ui/src/home_stage/sidebar.rs`
  - `[M] ui/tests/common/mod.rs`
  - `[M] ui/tests/global_hud_classic.rs`

## Catatan Dampak & Regresi (Untuk systematic-debugging)

- **Area / Fitur Terdampak:** `dolphin-domain`, `dolphin-storage`, `dolphin-game-launcher`, `dolphin-backend-linux`, `dolphin-system-tray`, `dolphin-app-state`, `dolphin-ui` (`HomeOverlaysView`, `GamepadShell`, `Sidebar`), dan `dolphin-launcher` (`window_lifecycle`).
- **Verifikasi:** `cargo test --workspace` (604+ passed, 0 failed), `cargo clippy --workspace --all-targets -- -D warnings` (0 warning), dan live testing multi-game (PGR, WuWa, Endfield, NTE) lulus tanpa membunuh sibling game maupun meninggalkan zombie proses.
