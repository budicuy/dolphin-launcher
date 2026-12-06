# Per-Game Multi-Session Launch/End Session & Hapus Tombol Add Local Game di Sidebar — Writing Plan

> **Untuk eksekutor:** Jalankan rencana ini menggunakan skill `swarm-executor` pada worktree `.worktree/multi-game-session` (branch `feat/multi-game-session`). Jangan commit ke branch `main`/`master`.

**Tujuan:** Mengubah pelacakan sesi game dari tunggal/global menjadi per-install (`HashMap<InstallId, RunningState>` & `HashMap<InstallId, RunningProcessSession>`) dengan isolasi proses aman untuk Shared Wine Prefix serta integrasi penuh System Tray, dan menghapus tombol `+` Add Local Game di kiri bawah `Sidebar`.
**Arsitektur:** `LinuxBackendInner` memegang map `running_installs` dan `active_launch_handles` sambil memelihara *aggregate* `running_state` (`Running > Launching > Preparing > Idle`) untuk guard global (`GameFocusController`, `RootShell`, Updater, Proton, Hide to Tray), sementara tombol Play/End Session & Check Update di `HomeOverlaysView` dan `GamepadShell` membaca `session.running_state_for(&install_id)`. Sesi disimpan per-install di `data_dir/active-sessions/<sanitized_id>.json` dengan helper `load_all_live_sessions` (+ fallback legacy `active-session.json`) yang dipakai bersama oleh `LinuxBackend`, `crates/system-tray`, dan `app/src/window_lifecycle.rs`.
**Tech Stack:** Rust workspace, Tokio, GPUI, `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`.
**Referensi Desain:** `docs/brains/design/2026-12-06-multi-game-session-and-sidebar-cleanup-design.md`

## Batasan Global
- Semua perintah `cargo` pada host wajib memakai prefix `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld"`.
- Dilarang mengubah signature `BackendEvent::SessionChanged { connectivity, running }` maupun format struct `PersistedSessionInfo`.
- Dilarang memanggil `wineserver -k` atau mencocokkan PID ber-`WINEPREFIX` sama ketika masih ada sesi game lain yang aktif di prefix tersebut.
- Callback `on_event` di `launch_ops.rs` dan `lib.rs` dilarang memancarkan raw `BackendEvent::SessionChanged` dari `game-launcher` ke UI; wajib lewat `set_install_running_state` + `remove_launch_handle_if_token`.
- `active_sessions_dir()` wajib berada di `self.data_dir.join("active-sessions")` (bukan `cache_dir`).
- Tombol **Hide to Tray** tetap membaca `sess.running_state` (aggregate), sedangkan tombol **Play / End Session** & **Check Update** membaca `sess.running_state_for(&install_id)`.
- Worker di shared `.worktree` **dilarang** menjalankan `git commit` atau `changelog` (dikelola Koordinator).

## Fokus Verifikasi
1. **Isolasi Shared Wine Prefix:** Ketika Game A dan Game B berbagi `WINEPREFIX` yang sama dan Game A di-`Cancel` (`End Session`), PID OS milik Game B benar-benar tetap hidup (`is_session_alive == true`), tidak terkena `wineserver -k` maupun `WINEPREFIX` fallback match.
2. **Per-Game End Session di UI:** Saat Game A `Running`, hanya Game A yang menampilkan `"End Session"`; Game B tetap menampilkan `"Play"` dan bisa diluncurkan secara bersamaan di Classic Mode maupun Gamepad Mode.
3. **System Tray & Window Lifecycle Multi-Session:** `crates/system-tray` dan `app/src/window_lifecycle.rs` membaca semua sesi dari `data_dir/active-sessions/` + legacy `active-session.json` tanpa *auto-hide loop* atau gagal stop game.
4. **Anti *Stale Handle* & Raw `SessionChanged`:** Saat Game A keluar natural sementara Game B masih berjalan, handle Game A dibersihkan via `remove_launch_handle_if_token` dan UI tetap menerima aggregate `Running` (tidak pernah menerima `Idle` palsu).
5. **Sidebar Bersih:** `add_local_btn_tooltip`, `bottom_divider`, dan unused import `ActivePopup` terhapus dari `ui/src/home_stage/sidebar.rs` dengan 0 warning `clippy`.

## Peta Gelombang (Wave)
- **Wave 1 (Paralel — 3 Task, 0 file overlap):**
  - Task 1 (`crates/domain/src/events.rs`, `crates/storage/src/paths.rs`)
  - Task 2 (`crates/game-launcher/src/lib.rs`)
  - Task 3 (`ui/src/home_stage/sidebar.rs`)
- **Wave 2 (Paralel — 3 Task, setelah Wave 1 selesai, 0 file overlap):**
  - Task 4 (`crates/system-tray/src/lib.rs`, `app/src/window_lifecycle.rs`)
  - Task 5 (`crates/backend-linux/src/{state.rs, lib.rs, ops/launch_ops.rs, ops/library_ops.rs}`)
  - Task 6 (`crates/app-state/src/{session.rs, dispatcher.rs, library.rs}`, `ui/src/entities/dispatcher.rs`)
- **Wave 3 (Paralel — 2 Task, setelah Wave 2 selesai, 0 file overlap):**
  - Task 7 (`ui/src/home_stage/home_overlays.rs`, `ui/src/gamepad_mode/mod.rs`)
  - Task 8 (`ui/tests/common/mod.rs`, `app/tests/cli_and_startup.rs`, `crates/backend-linux/tests/launch_engine.rs`, `ui/tests/global_hud_classic.rs`)

---

### Task 1: Perluas Domain Events & Tambah `active_sessions_dir()` di Storage (Wave 1)

**Files (Kepemilikan Eksklusif):**
- Modify: `crates/domain/src/events.rs`
- Modify: `crates/storage/src/paths.rs`

**Kontrak Interface:**
- Menghasilkan di `crates/domain/src/events.rs`:
  - `BootstrapSnapshot { ..., pub running_state: RunningState, pub running_installs: HashMap<InstallId, RunningState> }`
  - `BackendEvent::InstallSessionsChanged(HashMap<InstallId, RunningState>)`
- Menghasilkan di `crates/storage/src/paths.rs`:
  - `pub fn sanitize_session_filename(install_id: &str) -> String` (hanya `[a-zA-Z0-9_-]`, karakter lain jadi `_`, kosong/`.`/`..` → `"session"`).
  - `LinuxDirs::active_sessions_dir(&self) -> PathBuf` (`self.data_dir.join("active-sessions")`, ikut dibuat di `ensure_base_directories()`).
  - `LinuxDirs::active_session_file_for(&self, install_id: &str) -> PathBuf`.

**Langkah Implementasi (TDD):**
- [ ] **Langkah 1 (RED):** Tambah unit test di `crates/storage/src/paths.rs` (`active_session_file_for_sanitizes_traversal_and_lives_in_data_dir`) yang memverifikasi `../evil/id` tetap berada di dalam `data_dir/active-sessions/`.
- [ ] **Langkah 2 (GREEN):** Implementasikan perubahan pada `crates/domain/src/events.rs` dan `crates/storage/src/paths.rs`.
- [ ] **Langkah 3 (Verifikasi):** `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test -p dolphin-domain -p dolphin-storage` → PASS (0 warning).

**Kriteria Selesai:**
- `cargo test -p dolphin-domain -p dolphin-storage` lulus 100%.

---

### Task 2: Isolasi Proses Shared Wine Prefix, `oneshot<bool>`, & `load_all_live_sessions` di `crates/game-launcher` (Wave 1)

**Files (Kepemilikan Eksklusif):**
- Modify: `crates/game-launcher/src/lib.rs`

**Kontrak Interface:**
- Menghasilkan di `crates/game-launcher/src/lib.rs`:
  - `environ_matches_session`: jika `/proc/<pid>/environ` memiliki `DOLPHIN_SESSION_ID=<other>` ≠ `info.session_token`, wajib return `false`.
  - `find_session_pids_scoped(info: &PersistedSessionInfo, include_prefix_fallback: bool) -> Vec<u32>`: bila `include_prefix_fallback == false`, hanya cocokkan keturunan `pgid` + `DOLPHIN_SESSION_ID == token` (tanpa fallback `WINEPREFIX`/`STEAM_COMPAT_DATA_PATH`).
  - `pub fn terminate_session_processes_with_options(info: &PersistedSessionInfo, kill_wineserver: bool)` (dan `terminate_session_processes(info)` memanggil `kill_wineserver = true`).
  - `pub fn load_all_live_sessions(sessions_dir: &Path, legacy_file: &Path) -> Vec<(PathBuf, PersistedSessionInfo)>` (scan `sessions_dir/*.json` + `legacy_file`, hapus file mati, kembalikan yang hidup).
  - `kill_tx: Option<tokio::sync::oneshot::Sender<bool>>` di `RunningProcessSession`; background task `spawn_and_track_game_inner` & `attach_persisted_session` menerima `kill_wineserver: bool` dari `kill_rx` dan memanggil `terminate_session_processes_with_options(&info, kill_wineserver)`. Auto-teardown `TrackedChildExitMonitor` memanggil `terminate_session_processes_with_options(&info, false)`.
  - `RunningProcessSession::{session_token(&self) -> Option<&str>, wineprefix(&self) -> Option<&str>, is_attached(&self) -> bool, terminate_with_wineserver(&mut self, kill_wineserver: bool), terminate_if_attached_with_wineserver(&mut self, kill_wineserver: bool)}`.

**Langkah Implementasi (TDD):**
- [ ] **Langkah 1 (RED):** Tambah unit test di `crates/game-launcher/src/lib.rs`: `environ_matches_session_rejects_sibling_session_in_same_wineprefix` (verifikasi `DOLPHIN_SESSION_ID=tok_b` + `WINEPREFIX=/shared` mengembalikan `false` terhadap `info_a` bertoken `tok_a`).
- [ ] **Langkah 2 (GREEN):** Implementasikan seluruh kontrak di `crates/game-launcher/src/lib.rs`.
- [ ] **Langkah 3 (Verifikasi):** `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test -p dolphin-game-launcher` → PASS (0 warning).

**Kriteria Selesai:**
- `cargo test -p dolphin-game-launcher` & `cargo clippy -p dolphin-game-launcher --all-targets -- -D warnings` lulus 100%.

---

### Task 3: Hapus Tombol Add Local Game dari Kiri Bawah `Sidebar` (Wave 1)

**Files (Kepemilikan Eksklusif):**
- Modify: `ui/src/home_stage/sidebar.rs`

**Kontrak Interface:**
- Menghapus `add_local_btn_tooltip`, `bottom_divider`, pembaruan tooltip di `cx.observe`, dan unused import `ActivePopup` dari `ui/src/home_stage/sidebar.rs` tanpa mengubah daftar game dock maupun tombol `Library` di atas sidebar.

**Langkah Implementasi:**
- [ ] **Langkah 1 (GREEN):** Bersihkan `ui/src/home_stage/sidebar.rs`.
- [ ] **Langkah 2 (Verifikasi):** `rg -n "add_local_btn_tooltip|sidebar_add_local_game_btn|ActivePopup" ui/src/home_stage/sidebar.rs` → 0 match.

**Kriteria Selesai:**
- Tidak ada lagi tombol Add Local Game, divider bawah, maupun dead import di `ui/src/home_stage/sidebar.rs`.

---

### Task 4: Perbarui `crates/system-tray` & `app/src/window_lifecycle.rs` untuk Multi-Session (Wave 2)

**Files (Kepemilikan Eksklusif):**
- Modify: `crates/system-tray/src/lib.rs`
- Modify: `app/src/window_lifecycle.rs`

**Kontrak Interface:**
- Mengonsumsi: `LinuxDirs::active_sessions_dir()` dari Task 1; `load_all_live_sessions`, `terminate_session_processes_with_options` dari Task 2.
- Menghasilkan:
  - `crates/system-tray/src/lib.rs`: `wait_in_tray_until_restore` tetap di tray selama `load_all_live_sessions(&dirs.active_sessions_dir(), &dirs.active_session_file())` tidak kosong; aksi `StopGame` / `Quit` menghentikan seluruh sesi hidup secara aman (per-sesi `kill_wineserver = false` dulu, lalu `wineserver -k` sekali per prefix unik & hapus seluruh file sesi).
  - `app/src/window_lifecycle.rs`: mengecek `load_all_live_sessions` untuk mendeteksi sesi aktif, dan menyimpan/memeriksa seluruh `session_token` aktif (dipisah koma) pada `ENV_SKIP_TRAY_SESSION_TOKEN` agar "Show Launcher" dari tray tidak memicu *auto-hide loop*.

**Langkah Implementasi (TDD):**
- [ ] **Langkah 1 (GREEN):** Perbarui `crates/system-tray/src/lib.rs` dan `app/src/window_lifecycle.rs`.
- [ ] **Langkah 2 (Verifikasi):** `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test -p dolphin-system-tray` → PASS (0 warning).

**Kriteria Selesai:**
- `crates/system-tray` & `app/src/window_lifecycle.rs` 100% terintegrasi dengan `load_all_live_sessions` tanpa bergantung pada file tunggal saja.

---

### Task 5: Per-Install Multi-Session di `crates/backend-linux` (Wave 2)

**Files (Kepemilikan Eksklusif):**
- Modify: `crates/backend-linux/src/state.rs`
- Modify: `crates/backend-linux/src/lib.rs`
- Modify: `crates/backend-linux/src/ops/launch_ops.rs`
- Modify: `crates/backend-linux/src/ops/library_ops.rs`

**Kontrak Interface:**
- Mengonsumsi: Task 1 (`BootstrapSnapshot.running_installs`, `BackendEvent::InstallSessionsChanged`, `active_sessions_dir`, `active_session_file_for`) & Task 2 (`load_all_live_sessions`, `terminate_with_wineserver`, `terminate_if_attached_with_wineserver`, `session_token`, `wineprefix`, `is_attached`).
- Menghasilkan:
  - `LinuxBackendInner`: `running_installs: Mutex<HashMap<InstallId, RunningState>>`, `active_launch_handles: Mutex<HashMap<InstallId, RunningProcessSession>>`, `aggregate_running_state`, `set_install_running_state`, `remove_launch_handle_if_token`, `has_other_session_in_prefix`.
  - `LinuxBackend::new`: recover semua sesi hidup via `load_all_live_sessions`, attach ke `active_launch_handles` & `running_installs`, cegat `SessionChanged` di `on_event`.
  - `Drop for LinuxBackend`: hentikan semua attached session (`kill_wineserver = false` per-session jika ada detached session di prefix sama; `true` jika tidak ada).
  - `launch_ops.rs`: per-install `Launch` claim, per-install `Cancel` (hanya stop `install_id` target + prefix-safe `kill_wineserver`), `active_session_file_for(&inst.id)` & `game-session-<sanitized>.log`, `LaunchStateResetGuard` per-install, pencegatan `SessionChanged` & cleanup *stale handle* di `on_event`.
  - `library_ops.rs`: isi `running_installs` pada `BootstrapSnapshot`.

**Langkah Implementasi (TDD):**
- [ ] **Langkah 1 (RED):** Tambah unit test di `crates/backend-linux/src/state.rs` untuk `aggregate_running_state` (`Running > Launching > Preparing > Idle`).
- [ ] **Langkah 2 (GREEN):** Implementasikan perubahan pada keempat file di `crates/backend-linux/src/`.
- [ ] **Langkah 3 (Verifikasi):** `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test -p dolphin-backend-linux` → PASS (seluruh unit & E2E tests eksisting lulus 100%).

**Kriteria Selesai:**
- `cargo test -p dolphin-backend-linux` & `cargo clippy -p dolphin-backend-linux --all-targets -- -D warnings` lulus 100%.

---

### Task 6: State & Dispatcher Per-Install di `crates/app-state` & `ui/src/entities/dispatcher.rs` (Wave 2)

**Files (Kepemilikan Eksklusif):**
- Modify: `crates/app-state/src/session.rs`
- Modify: `crates/app-state/src/dispatcher.rs`
- Modify: `crates/app-state/src/library.rs`
- Modify: `ui/src/entities/dispatcher.rs`

**Kontrak Interface:**
- Mengonsumsi: Task 1 (`BootstrapSnapshot.running_installs`, `BackendEvent::InstallSessionsChanged`).
- Menghasilkan:
  - `SessionState`: `pub running_installs: HashMap<InstallId, RunningState>`, `pub fn running_state_for(&self, install_id: &str) -> RunningState`, `pub fn set_running_installs(&mut self, states: HashMap<InstallId, RunningState>)`, dan `apply_bootstrap` menyalin `snapshot.running_installs`.
  - `crates/app-state/src/dispatcher.rs` & `ui/src/entities/dispatcher.rs`: tangani `BackendEvent::InstallSessionsChanged(states)`.

**Langkah Implementasi (TDD):**
- [ ] **Langkah 1 (RED):** Tambah unit test di `crates/app-state/src/session.rs` (`running_state_for_returns_per_install_state_without_affecting_siblings`).
- [ ] **Langkah 2 (GREEN):** Implementasikan pada keempat file di atas.
- [ ] **Langkah 3 (Verifikasi):** `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test -p dolphin-app-state` → PASS (0 warning).

**Kriteria Selesai:**
- `cargo test -p dolphin-app-state` lulus 100%.

---

### Task 7: Per-Game Running State di `HomeOverlaysView` & `GamepadShell` (Wave 3)

**Files (Kepemilikan Eksklusif):**
- Modify: `ui/src/home_stage/home_overlays.rs`
- Modify: `ui/src/gamepad_mode/mod.rs`

**Kontrak Interface:**
- Mengonsumsi: `SessionState::running_state_for(&self, install_id: &str)` dari Task 6.
- Menghasilkan:
  - Ganti `is_launch_pending: bool` → `pending_launches: HashSet<InstallId>` pada `HomeOverlaysView` dan `GamepadShell`.
  - Tombol **Play / End Session** & **Check Update** pada game `id` membaca `sess.running_state_for(&id)` dan `self.pending_launches.contains(&id)`.
  - Tombol **Hide to Tray** tetap membaca `sess.running_state` (aggregate) agar menyembunyikan launcher selama ada game berjalan dan menjaga `ui/tests/gamepad_mode_ui.rs` 100% hijau.

**Langkah Implementasi:**
- [ ] **Langkah 1 (GREEN):** Terapkan perubahan pada `ui/src/home_stage/home_overlays.rs` dan `ui/src/gamepad_mode/mod.rs`.
- [ ] **Langkah 2 (Verifikasi):** `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test -p dolphin-ui --lib` & `cargo clippy -p dolphin-ui --lib -- -D warnings` → PASS (0 warning).

**Kriteria Selesai:**
- Tombol End Session hanya muncul pada game yang sedang berjalan di kedua mode, dan meluncurkan Game A tidak membekukan tombol Play Game B.

---

### Task 8: Perbarui Harness Test & Tambah E2E + UI Multi-Session Tests (Wave 3)

**Files (Kepemilikan Eksklusif):**
- Modify: `ui/tests/common/mod.rs`
- Modify: `app/tests/cli_and_startup.rs`
- Modify: `crates/backend-linux/tests/launch_engine.rs`
- Modify: `ui/tests/global_hud_classic.rs`

**Langkah Implementasi (TDD):**
- [ ] **Langkah 1 (Update Harness):** Tambah `running_installs: HashMap::new()` di `ui/tests/common/mod.rs` dan `app/tests/cli_and_startup.rs`.
- [ ] **Langkah 2 (E2E Shared Wine Prefix Isolation di `crates/backend-linux/tests/launch_engine.rs`):**
  Tambah test `multi_game_concurrent_launch_and_per_game_end_session_preserves_sibling_in_shared_prefix`:
  - Luncurkan 2 mock game (`hsr` & `wuwa`) dengan `WINEPREFIX` sama.
  - Verifikasi keduanya `Running` di `bootstrap().running_installs` dan kedua file sesi hidup (`is_session_alive`).
  - Panggil `trigger_game_action("hsr", GameAction::Cancel)` → verifikasi `hsr` = `Idle`, **`wuwa` tetap `Running` & PID OS-nya benar-benar masih hidup**, dan aggregate `running_state == Running`.
  - Panggil `trigger_game_action("wuwa", GameAction::Cancel)` → verifikasi `running_installs` kosong & `running_state == Idle`.
- [ ] **Langkah 3 (UI Test Per-Game End Session di `ui/tests/global_hud_classic.rs`):**
  Tambah test `end_session_button_only_active_for_running_game_not_siblings`:
  - Set `session.running_installs` hanya berisi `("hsr", RunningState::Running)` + `running_state = RunningState::Running`.
  - Verifikasi `HomeOverlaysView` menampilkan `"End Session"` saat `hsr` aktif dan tetap `"Play"` saat berpindah ke `wuwa`.
- [ ] **Langkah 4 (Verifikasi Penuh Workspace):**
  - `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test --workspace` → PASS 100%.
  - `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo clippy --workspace --all-targets -- -D warnings` → PASS (0 warning).

**Kriteria Selesai:**
- Seluruh test workspace dan `clippy` lulus 100% tanpa warning.
