# Desain Plan — Per-Game Multi-Session Launch/End Session & Hapus Tombol Add Local Game di Sidebar

Tanggal: 2026-12-06 (Revisi 1 — Pasca Code Review)
Worktree / Branch: `.worktree/multi-game-session` (`feat/multi-game-session`, bercabang dari `fix/bugfix-and-optimization` `7652c5c`)
Status: Direvisi sesuai temuan Code Review — Menunggu Persetujuan User untuk `writing-plan`

---

## 1. Ringkasan Kebutuhan & Keputusan

### Intent & Why
1. **Per-Game Multi-Session (Hasil Investigasi `systematic-debugging` Jalur B):** Saat ini ketika user meluncurkan 1 game, tombol **End Session** aktif di **semua** game dan backend menolak meluncurkan game ke-2 karena status sesi (`running_state` & `active_launch_handle`) bersifat tunggal/global. User harus dapat meluncurkan dan mengakhiri sesi **per game secara independen** (mis. menjalankan 2 game sekaligus, dan tombol **End Session** hanya muncul pada game yang benar-benar sedang berjalan — termasuk saat berbagi Shared Wine Prefix).
2. **Hapus Tombol Add Local Game di Sidebar:** Tombol `+` (Add Local Game) di bagian kiri bawah `Sidebar` duplikat dengan tombol `+ Add Local Game` di halaman `Library`, sehingga harus dihapus bersih beserta divider, tooltip, dan import `ActivePopup` yang tidak terpakai.

### Goals, Non-Goals, & Anti-Goals
- **Goals:**
  1. Memetakan sesi proses game aktif per `InstallId` di `LinuxBackend` (`HashMap<InstallId, RunningState>` dan `HashMap<InstallId, RunningProcessSession>`), memungkinkan user menjalankan ≥ 2 game sekaligus secara independen.
  2. Memastikan isolasi proses ketat pada Shared Wine Prefix di `crates/game-launcher`: `environ_matches_session` menolak PID ber-`DOLPHIN_SESSION_ID` berbeda, `kill_tx: oneshot::Sender<bool>` meneruskan flag `kill_wineserver` secara aman tanpa bypass, `find_session_pids_scoped` tidak memakai fallback `WINEPREFIX` saat `kill_wineserver == false`, dan auto-teardown `TrackedChildExitMonitor` memakai `kill_wineserver = false`.
  3. Menyimpan file crash-recovery sesi secara terpisah per `InstallId` di **`data_dir/active-sessions/<sanitized_id>.json`** (sejajar dengan legacy `data_dir/active-session.json`), serta memperbarui `crates/system-tray` dan `app/src/window_lifecycle.rs` agar memakai helper pemindai multi-session (`load_all_live_sessions`).
  4. Mempertahankan *aggregate* `running_state` (`Running > Launching > Preparing > Idle`) pada `BootstrapSnapshot`, `BackendEvent::SessionChanged`, dan `SessionState` sehingga seluruh guard global (`GameFocusController`, glass tint `RootShell`, background auto-check update, Proton/App updater guards, tombol **Hide to Tray**) tetap bekerja otomatis, sementara tombol **Play / End Session** & **Check Update** per-game di `HomeOverlaysView` dan `GamepadShell` membaca `session.running_state_for(&install_id)`.
  5. Menghapus tombol `+` Add Local Game (`add_local_btn_tooltip`, `bottom_divider`, import `ActivePopup`) dari `ui/src/home_stage/sidebar.rs`.
- **Non-Goals:**
  - Tidak mengubah perilaku `+ Add Local Game` di `LibraryView` maupun `AddLocalGameModal`.
  - Tidak mengubah format struct `PersistedSessionInfo` maupun signature `BackendEvent::SessionChanged { connectivity, running }`.
- **Anti-Goals:**
  - Dilarang memanggil `wineserver -k` atau membunuh PID ber-`WINEPREFIX` sama ketika masih ada sesi game lain yang aktif di prefix tersebut.
  - Dilarang meneruskan raw `BackendEvent::SessionChanged { running: Idle }` dari callback `game-launcher` ke UI saat game lain masih berjalan.

### Pendekatan Terpilih & Trade-off
- **Per-Install Session Map + Scoped Process Isolation + Aggregate Global `RunningState` + Multi-Session Disk Helper (`data_dir/active-sessions/`):**
  - Menambah `running_installs: HashMap<InstallId, RunningState>` di `BootstrapSnapshot` & `SessionState`, plus varian `BackendEvent::InstallSessionsChanged(HashMap<InstallId, RunningState>)`.
  - **Trade-off:** Membutuhkan pembaruan terkoordinasi pada `crates/game-launcher`, `crates/storage`, `crates/system-tray`, `crates/backend-linux`, `app/`, dan `ui/`, namun menjamin 0 race condition, 100% aman di Shared Wine Prefix, 100% kompatibel dengan System Tray, dan 0 breaking change pada test eksisting.

---

## 2. Ringkasan Arsitektur & Alur Data

```mermaid
flowchart TD
    UI["UI Per-Game (HomeOverlaysView & GamepadShell): Play/End Session & Check Update"]
    HT["Global Controls: Hide to Tray, RootShell, GameFocus, Updater, Proton"]
    SS["SessionState (running_state: aggregate, running_installs: Map)"]
    EV["BackendEvent: InstallSessionsChanged(Map) + SessionChanged(aggregate)"]
    BL["LinuxBackendInner (running_installs Map, active_launch_handles Map, running_state aggregate)"]
    GL["dolphin-game-launcher (Scoped PID Match + oneshot<bool> kill_wineserver)"]
    FS["Disk: data_dir/active-sessions/<id>.json (+ legacy data_dir/active-session.json)"]
    TR["System Tray & app/window_lifecycle (load_all_live_sessions)"]

    UI -->|"Launch(id) / Cancel(id)"| BL
    BL -->|"per-install file & prefix check"| GL
    GL -->|"save/remove"| FS
    TR -->|"scan live sessions"| FS
    BL -->|"set_install_running_state()"| EV
    EV --> SS
    SS -->|"running_state_for(id)"| UI
    SS -->|"running_state (aggregate)"| HT
```

### Alur Kunci Multi-Session
1. **Launch Game A lalu Launch Game B:**
   - `trigger_game_action("game_a", Launch)` mengklaim `running_installs["game_a"] = Preparing` secara atomik (menolak hanya jika `"game_a"` sendiri bukan `Idle`).
   - Menyimpan file sesi ke `dirs.active_session_file_for("game_a")` (`data_dir/active-sessions/game_a.json`) dan log ke `cache_dir/game-session-game_a.log`.
   - Callback `on_event` **mencegat** `BackendEvent::SessionChanged`: memperbarui `inner.set_install_running_state("game_a", running)` (tidak pernah memancarkan event mentah!), dan saat `running == RunningState::Idle`, menghapus entry `"game_a"` dari `active_launch_handles` **hanya jika `session_token` handle cocok** (mencegah menghapus handle baru hasil relaunch cepat). Event non-`SessionChanged` (`Toast`, `ExitRequested`) diteruskan langsung ke `inner.emit(event)`.
2. **End Session pada Game A saat Game B masih berjalan (termasuk Shared Wine Prefix):**
   - `trigger_game_action("game_a", Cancel)` mengambil `active_launch_handles.remove("game_a")` (fallback: `active_session_file_for("game_a")` atau legacy `active_session_file()` bila `info.install_id == "game_a"`).
   - Cek `has_other_session_in_prefix("game_a", prefix)`:
     - Ada sesi lain di prefix sama → `session.terminate_with_wineserver(false)` → mengirim `false` melalui `kill_tx: oneshot::Sender<bool>` → hanya membunuh keturunan `pgid` + PID dengan `DOLPHIN_SESSION_ID == token_a` (tanpa fallback `WINEPREFIX`, tanpa `wineserver -k`). Game B 100% tetap berjalan!
     - Tidak ada sesi lain di prefix sama → `session.terminate_with_wineserver(true)` → mengirim `true` → terminasi penuh termasuk `wineserver -k`.
   - `inner.set_install_running_state("game_a", RunningState::Idle)` menghitung ulang aggregate (`Running` karena Game B aktif) dan memancarkan `InstallSessionsChanged` + `SessionChanged`.
3. **Startup Recovery, System Tray, & Window Lifecycle:**
   - Helper `load_all_live_sessions(dirs: &LinuxDirs) -> Vec<(PathBuf, PersistedSessionInfo)>` memindai semua `*.json` di `dirs.active_sessions_dir()` + legacy `dirs.active_session_file()`, menghapus file mati, dan mengembalikan semua sesi hidup.
   - `LinuxBackend::new` meng-attach seluruh sesi hidup ke `active_launch_handles` & `running_installs`.
   - `crates/system-tray/src/lib.rs` memakai `load_all_live_sessions`: tetap di tray selama masih ada ≥ 1 sesi hidup; aksi tray `StopGame`/`Quit` menghentikan seluruh sesi hidup (per-sesi `kill_wineserver = false` dulu, lalu `wineserver -k` sekali per prefix unik).
   - `app/src/window_lifecycle.rs` mengumpulkan seluruh `session_token` aktif (dipisah koma / dicek apakah semua sesi aktif saat ini termasuk dalam `ENV_SKIP_TRAY_SESSION_TOKEN`) agar "Show Launcher" dari tray tidak memicu *auto-hide loop*.

---

## 3. Peta File (Modify / Test)

| Jalur | Aksi | Tanggung Jawab Spesifik |
|---|---|---|
| `crates/domain/src/events.rs` | Modify | Tambah `pub running_installs: HashMap<InstallId, RunningState>` pada `BootstrapSnapshot` dan `BackendEvent::InstallSessionsChanged(HashMap<InstallId, RunningState>)`. |
| `crates/storage/src/paths.rs` | Modify | Tambah `active_sessions_dir(&self) -> PathBuf` (`self.data_dir.join("active-sessions")`), `active_session_file_for(&self, install_id: &str) -> PathBuf` (dengan `sanitize_session_filename`), dan buat `active_sessions_dir()` di `ensure_base_directories()`. |
| `crates/game-launcher/src/lib.rs` | Modify | Perbaiki `environ_matches_session` (tolak jika `DOLPHIN_SESSION_ID` berbeda dari `info.session_token`); tambah `find_session_pids_scoped(info, include_prefix_fallback: bool)`, `terminate_session_processes_with_options(info, kill_wineserver: bool)`, `load_all_live_sessions(sessions_dir, legacy_file)`; ubah `kill_tx` menjadi `oneshot::Sender<bool>` (hilangkan bypass `wineserver -k` pada `kill_rx` & `TrackedChildExitMonitor`); tambah `RunningProcessSession::{session_token, wineprefix, is_attached, terminate_with_wineserver, terminate_if_attached_with_wineserver}`. |
| `crates/system-tray/src/lib.rs` | Modify | Gunakan `load_all_live_sessions` di `wait_in_tray_until_restore`, `StopGame`, dan `Quit` agar Hide to Tray & kontrol tray bekerja penuh pada multi-session. |
| `crates/backend-linux/src/state.rs` | Modify | Ganti `active_launch_handle` → `active_launch_handles: Mutex<HashMap<InstallId, RunningProcessSession>>`; tambah `running_installs: Mutex<HashMap<InstallId, RunningState>>`; tambah `aggregate_running_state`, `set_install_running_state`, `remove_launch_handle_if_token`, `has_other_session_in_prefix`. |
| `crates/backend-linux/src/lib.rs` | Modify | Update `Drop` (shutdown multi-session aman terhadap detached session di prefix sama) & startup recovery via `load_all_live_sessions` + pencegatan `SessionChanged` di `on_event`. |
| `crates/backend-linux/src/ops/launch_ops.rs` | Modify | Per-install `Launch` claim, per-install `Cancel` dengan `has_other_session_in_prefix`, per-install `active_session_file_for(&inst.id)` & `game-session-<sanitized>.log`, `LaunchStateResetGuard` per-install, serta pencegatan `SessionChanged` & cleanup `active_launch_handles` di `on_event`. |
| `crates/backend-linux/src/ops/library_ops.rs` | Modify | Isi `running_installs` pada `BootstrapSnapshot` di `bootstrap_impl`. |
| `crates/app-state/src/{session.rs, dispatcher.rs, library.rs}` | Modify | Tambah `running_installs`, `running_state_for(&self, install_id)`, `set_running_installs`; tangani `BackendEvent::InstallSessionsChanged` di `dispatcher.rs`; lengkapi `BootstrapSnapshot` di test `library.rs`. |
| `app/src/window_lifecycle.rs` | Modify | Gunakan `load_all_live_sessions` untuk mengecek sesi aktif & `ENV_SKIP_TRAY_SESSION_TOKEN` saat reopen dari system tray. |
| `ui/src/entities/dispatcher.rs` | Modify | Routing `BackendEvent::InstallSessionsChanged(..)` ke `session` entity. |
| `ui/src/home_stage/home_overlays.rs` | Modify | Ganti `is_launch_pending: bool` → `pending_launches: HashSet<InstallId>`; tombol Play/End Session & Check Update membaca `sess.running_state_for(&card.id)`; tombol Hide to Tray tetap membaca `sess.running_state` (aggregate). |
| `ui/src/gamepad_mode/mod.rs` | Modify | Ganti `is_launch_pending: bool` → `pending_launches: HashSet<InstallId>`; tombol Play/End Session & Check Update membaca `sess.running_state_for(&install.id)`; tombol Hide to Tray tetap membaca `sess.running_state` (aggregate — menjaga `gamepad_mode_ui.rs` 100% hijau). |
| `ui/src/home_stage/sidebar.rs` | Modify | Hapus `add_local_btn_tooltip`, `bottom_divider`, dan import `ActivePopup` yang tidak terpakai (tombol `+` sebelumnya dirender lewat 2 `div()` CSS). |
| `ui/tests/common/mod.rs` & `app/tests/cli_and_startup.rs` | Modify | Isi `running_installs: HashMap::new()` pada konstruksi `BootstrapSnapshot`. |
| `crates/backend-linux/tests/launch_engine.rs` & `ui/tests/global_hud_classic.rs` | Test | Tambah E2E multi-game concurrent launch + Shared Wine Prefix isolation (verifikasi PID OS Game B benar-benar masih hidup setelah Game A di-Cancel) + test UI tombol End Session hanya aktif per-game. |

---

## 4. Kontrak Interface & Skema Data

### 4.1 `crates/domain/src/events.rs`
```rust
pub struct BootstrapSnapshot {
    // ... field eksisting ...
    pub running_state: RunningState, // aggregate
    pub running_installs: HashMap<InstallId, RunningState>,
}

pub enum BackendEvent {
    // ... varian eksisting ...
    SessionChanged {
        connectivity: ConnectivityStatus,
        running: RunningState, // aggregate
    },
    InstallSessionsChanged(HashMap<InstallId, RunningState>),
}
```

### 4.2 `crates/storage/src/paths.rs`
```rust
impl LinuxDirs {
    pub fn active_sessions_dir(&self) -> PathBuf {
        self.data_dir.join("active-sessions")
    }

    /// Returns a path-traversal-safe per-install session file under `data_dir/active-sessions/`.
    pub fn active_session_file_for(&self, install_id: &str) -> PathBuf {
        let sanitized = sanitize_session_filename(install_id);
        self.active_sessions_dir().join(format!("{sanitized}.json"))
    }
}
```

### 4.3 `crates/game-launcher/src/lib.rs`
```rust
/// Scans `sessions_dir/*.json` plus `legacy_file`, removing dead session files and returning live ones.
pub fn load_all_live_sessions(
    sessions_dir: &Path,
    legacy_file: &Path,
) -> Vec<(PathBuf, PersistedSessionInfo)>;

/// Terminates processes for `info`. When `kill_wineserver == false`, only terminates
/// PIDs matching `info.pgid` or `DOLPHIN_SESSION_ID == info.session_token` (no `WINEPREFIX` fallback,
/// no `wineserver -k`), keeping sibling games in the same Shared Wine Prefix alive.
pub fn terminate_session_processes_with_options(
    info: &PersistedSessionInfo,
    kill_wineserver: bool,
);

impl RunningProcessSession {
    pub fn session_token(&self) -> Option<&str>;
    pub fn wineprefix(&self) -> Option<&str>;
    pub fn is_attached(&self) -> bool;
    pub fn terminate_with_wineserver(&mut self, kill_wineserver: bool);
    pub fn terminate_if_attached_with_wineserver(&mut self, kill_wineserver: bool);
}
```

### 4.4 `crates/backend-linux/src/state.rs` & `crates/app-state/src/session.rs`
- `aggregate_running_state(&HashMap<InstallId, RunningState>) -> RunningState` (`Running > Launching > Preparing > Idle`).
- `LinuxBackendInner::set_install_running_state(&self, install_id: &str, state: RunningState)` — atomik memperbarui `running_installs`, menghitung `aggregate`, memperbarui `running_state`, lalu memancarkan `InstallSessionsChanged` + `SessionChanged`.
- `LinuxBackendInner::remove_launch_handle_if_token(&self, install_id: &str, token: &str)` — membersihkan *stale handle* hanya jika token cocok.
- `SessionState::running_state_for(&self, install_id: &str) -> RunningState`.

---

## 5. Penanganan Error, Edge Case, & Keamanan

1. **Isolasi Proses pada Shared Wine Prefix:**
   - `environ_matches_session`: jika PID memiliki `DOLPHIN_SESSION_ID=<other>` dan `<other> != info.session_token`, langsung return `false` (tidak pernah mencocokkan proses milik game lain).
   - `find_session_pids_scoped(info, include_prefix_fallback)`: saat `kill_wineserver == false`, `include_prefix_fallback = false` sehingga hanya PID dengan `DOLPHIN_SESSION_ID == token` dan keturunan `pgid` yang diterminasi.
   - `kill_tx: oneshot::Sender<bool>`: background task menerima `kill_wineserver` secara eksplisit (tidak lagi memanggil `terminate_session_processes` yang memaksa `wineserver -k`).
   - `TrackedChildExitMonitor` auto-teardown memanggil `terminate_session_processes_with_options(&info, false)`.
2. **Pencegatan Raw `SessionChanged` & Anti *Stale Handle*:**
   - Callback `on_event` di `launch_ops.rs` dan `lib.rs` tidak pernah memancarkan raw `BackendEvent::SessionChanged` dari `game-launcher`; selalu lewat `set_install_running_state` + `remove_launch_handle_if_token` saat `Idle`.
3. **Double-Launch & Cancel Safety:**
   - Klaim `Preparing` atomik per `install_id`; `LaunchStateResetGuard` hanya me-reset `install_id` terkait.
   - `GameAction::Cancel` pada game yang tidak sedang berjalan mengembalikan `BackendError::Validation("No active game session to end")` tanpa mengganggu game lain.
4. **System Tray & Reopen Loop Prevention:**
   - `load_all_live_sessions` dipakai seragam di `LinuxBackend::new`, `crates/system-tray`, dan `app/src/window_lifecycle.rs`.
   - `ENV_SKIP_TRAY_SESSION_TOKEN` menyimpan daftar token sesi aktif saat user klik "Show Launcher" (dipisah koma) agar tidak langsung hide ulang untuk sesi yang sudah aktif.
5. **Path Traversal:** `sanitize_session_filename` hanya mengizinkan `[a-zA-Z0-9_-]`.

---

## 6. Strategi Pengujian

```bash
CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test --workspace
CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo clippy --workspace --all-targets -- -D warnings
```

Verifikasi objektif:
1. **Unit tests (`crates/storage`, `crates/game-launcher`, `crates/backend-linux`, `crates/app-state`):**
   - `sanitize_session_filename` menolak path traversal (`../foo/bar`).
   - `environ_matches_session` menolak PID dengan `DOLPHIN_SESSION_ID` milik sesi lain meskipun `WINEPREFIX` identik.
   - `aggregate_running_state` & `SessionState::running_state_for`.
2. **Backend E2E (`crates/backend-linux/tests/launch_engine.rs`):**
   - Luncurkan 2 mock game (`game_a` & `game_b`) berbagi `WINEPREFIX` yang sama secara bersamaan → verifikasi keduanya `Running` di `running_installs` dan kedua PID OS hidup (`is_session_alive`).
   - Panggil `GameAction::Cancel` pada `game_a` → verifikasi `game_a` kembali `Idle`, **PID OS milik `game_b` benar-benar masih hidup**, dan `running_installs` masih berisi `game_b = Running` (aggregate `Running`).
   - Panggil `GameAction::Cancel` pada `game_b` → verifikasi `running_installs` kosong & `running_state == Idle`.
3. **UI Integration Test (`ui/tests/global_hud_classic.rs`):**
   - Saat `SessionState.running_installs` hanya berisi `("game_a", RunningState::Running)`, tombol CTA `game_a` menampilkan `"End Session"` sementara tombol CTA `game_b` tetap `"Play"`.
4. **Sidebar Cleanliness:** `rg -n "add_local_btn_tooltip|sidebar_add_local_game_btn" ui/src/home_stage/sidebar.rs` → 0 match & `clippy` 0 warning.

---

## 7. Risiko & Batasan Teknis

| Risiko | Mitigasi |
|---|---|
| **Konflik file paralel saat eksekusi Swarm.** | Pembagian Wave tegas di `writing-plan`: Wave 1 (`domain`, `storage`, `game-launcher`, `sidebar.rs`); Wave 2 (`system-tray`, `backend-linux`, `app-state`); Wave 3 (`app/window_lifecycle.rs`, `ui/entities`, `home_overlays.rs`, `gamepad_mode/mod.rs`); Wave 4 (E2E & UI integration tests). |
| **Test lama menulis legacy `active-session.json`.** | `load_all_live_sessions` memindai `data_dir/active-sessions/*.json` **plus** legacy `data_dir/active-session.json`. |
| **Linker host (`lld`).** | Semua perintah `cargo` memakai prefix `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld"`. |
