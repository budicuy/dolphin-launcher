# Desain Plan — Persistent Per-Game Symlink Overlay Prefix

- **Tanggal:** 2026-12-06 (Revisi pasca Code Review)
- **Topik:** `persistent-symlink-overlay-prefix`
- **Branch / Worktree Target:** `feat/symlink-overlay-prefix` (`.worktree/symlink-overlay-prefix`, bercabang dari `feat/multi-game-session` @ `0473cdf`)

---

## 1. Ringkasan Kebutuhan & Keputusan Brainstorming

### Tujuan & Alasan (*Intent & Why*)
Menghilangkan konflik driver anti-cheat kernel (`HoYoProtect` / `ACE-BASE`, `ZwLoadDriver ... c0000355`, `exit code 5`) saat pengguna menjalankan beberapa game Windows secara bersamaan di `dolphin-launcher` (WuWa, HSR, ZZZ, NTE, PGR, Endfield, HI3) **sambil tetap mempertahankan 1 Shared Wine Prefix permanen (`prefixes/SHARED`)** tanpa menduplikasi `drive_c` maupun `shadercache`, serta menjaga arsitektur sederhana tanpa siklus bikin-hapus direktori pada setiap sesi.

### Tujuan (*Goals*), Non-Tujuan (*Non-Goals*), & Anti-Tujuan (*Anti-Goals*)
- **Goals:**
  1. Setiap peluncuran game (termasuk Game #1) selalu menggunakan direktori **Persistent Symlink Overlay** per-install di `<prefixes_root>/overlays/<sanitized_id>/pfx`:
     - `drive_c` → symlink permanen ke `<prefixes_root>/SHARED/pfx/drive_c` (**0 byte** duplikasi).
     - `dosdevices/c:` → `../drive_c`, `dosdevices/z:` → `/`.
     - `system.reg`, `user.reg`, `userdef.reg`, `.update-timestamp`, `.dolphin-proton-version` → awal berupa symlink ke `SHARED/pfx/*` (hanya untuk file yang ada di `SHARED/pfx`).
     - Saat Wine melakukan *copy-on-write* (`rename`) pada file `.reg` ketika game selesai, file lokal `user.reg` / `userdef.reg` **dibiarkan tersimpan per-game** agar setting grafis/login registry per-game awet.
  2. Isolasi `wineserver` 100% permanen per-game melalui `inode` direktori overlay yang unik, sehingga `End Session` pada game mana pun aman menjalankan `wineserver -k` pada overlay-nya sendiri.
  3. **Bootstrap Eksplisit `SHARED` (Opsi 1):** Jika `SHARED/pfx` belum ada (fresh install / pasca Delete Prefix) atau `.dolphin-proton-version` tidak cocok dengan versi `Dolphin-Proton` aktif (pasca update Proton), launcher menjalankan bootstrap eksplisit langsung ke `SHARED` di fase `Preparing` (tersinkronisasi *async mutex*) sebelum membuat/menyegarkan overlay.
  4. `STEAM_COMPAT_SHADER_PATH` tetap diarahkan ke `SHARED/shadercache` (dan subdirektori per-game `SHARED/shadercache/<slug>` melalui `apply_shader_cache_env_vars` + override user) agar shader cache tidak terduplikasi di direktori overlay.
  5. Pembersihan overlay dilakukan secara *symlink-safe* hanya pada manajemen siklus hidup: **Delete Prefix (`SHARED`)**, **Delete Game Data in Prefix (`SHARED`)**, dan **Uninstall / Remove Install**.
- **Non-Goals:**
  - Tidak menambahkan UI pilihan prefix terpisah per-game di Settings.
  - Tidak membuat-menghapus folder overlay di tiap sesi launch/exit/tray/OOM.
  - Tidak memodifikasi atau mem-bypass anti-cheat game mana pun.
- **Anti-Goals:**
  - Dilarang mengikuti symlink (*follow symlink*) saat menghapus direktori overlay — isi `prefixes/SHARED/pfx/drive_c` tidak boleh pernah terhapus atau rusak.
  - Folder `overlays/` tidak boleh muncul sebagai entri prefix baru di UI Prefix Manager (`list_prefixes_for_schema`).

### Pendekatan Terpilih & Keputusan User vs Usulan Agen
- **Pendekatan Terpilih:** **Pendekatan B** (semua game selalu memakai Persistent Symlink Overlay) + **Opsi 1** (bootstrap eksplisit `SHARED` di fase `Preparing`) + **Opsi A** (biarkan file `user.reg` hasil CoW Wine tersimpan per-game).
- **Keputusan User:** Memilih Pendekatan B, Opsi 1 (bootstrap eksplisit), symlink permanen per-game (bukan ephemeral), dan Opsi A (persist CoW `user.reg`).
- **Usulan Agen:**
  - Lokasi overlay ditempatkan di `<prefixes_root>/overlays/<sanitized_id>` agar otomatis mengikuti perubahan `global.default_prefix_dir`, disembunyikan dari `list_prefixes_for_schema`, dan ditolak bila dipanggil langsung via `delete_prefix_impl("overlays")` maupun `delete_game_data_in_prefix_impl("overlays", ...)`.
  - Marker versi sinkronisasi disimpan di `<overlay_dir>/.overlay-proton-version` (di luar `pfx/`, sejajar `.dolphin-proton.lock` agar `WINEPREFIX` bersih). Saat versi Proton berubah, `.dolphin-proton-version`, `.update-timestamp`, dan `system.reg` di overlay disegarkan kembali ke symlink `SHARED/pfx/*`, sedangkan `user.reg` & `userdef.reg` lokal tetap dipertahankan.
  - `ensure_wine_systray_hidden` untuk NTE diterapkan langsung pada `overlay_wineprefix`.

---

## 2. Ringkasan Arsitektur & Alur Data

```mermaid
flowchart TD
    Launch["GameAction::Launch(install_id)"] --> Preparing["Claim Preparing + LaunchStateResetGuard"]
    Preparing --> Resolve["Resolve proton_path + native_proton_status.version"]
    Resolve --> CheckShared{"shared_prefix_needs_bootstrap<br/>(SHARED, proton_ver)?"}
    CheckShared -- Ya --> Lock["Acquire shared_prefix_bootstrap_lock<br/>(tokio::sync::Mutex) + double-check"]
    Lock --> Toast["Emit info_toast('Preparing shared Wine prefix...')"]
    Toast --> Boot["bootstrap_shared_prefix(SHARED, proton_path)<br/>proton waitforexitandrun cmd /c exit + best-effort wineserver -w"]
    Boot --> Overlay
    CheckShared -- Tidak --> Overlay["ensure_game_overlay_prefix<br/>(prefixes_root, SHARED, install_id)"]
    Overlay --> NteCheck{"tracked_child_exe.is_some()?"}
    NteCheck -- Ya --> Systray["ensure_wine_systray_hidden(overlay_pfx)"]
    NteCheck -- Tidak --> Plan
    Systray --> Plan["LaunchPlan {<br/>  wineprefix: overlays/<id>/pfx,<br/>  shader_cache_path: Some(SHARED/shadercache),<br/>  env_pairs: [...apply_shader_cache_env_vars(SHARED/shadercache/<slug>), ...user_env]<br/>}"]
    Plan --> Spawn["spawn_and_track_game_to_log<br/>WINEPREFIX=overlays/<id>/pfx (inode unik -> wineserver terisolasi)<br/>STEAM_COMPAT_SHADER_PATH default=SHARED/shadercache,<br/>overridden by env_pairs -> SHARED/shadercache/<slug> / user override"]
```

### Struktur Direktori di Disk
```text
<prefixes_root>/
├── SHARED/
│   ├── shadercache/                 # Root shader cache (per-game subdirs: <slug>/...)
│   └── pfx/
│       ├── drive_c/                 # 1-satunya Virtual C: drive (0 byte duplikasi)
│       ├── dosdevices/
│       ├── system.reg
│       ├── user.reg
│       ├── userdef.reg
│       ├── .update-timestamp
│       └── .dolphin-proton-version
└── overlays/                        # Disembunyikan dari Prefix Manager UI
    ├── hsr/
    │   ├── .overlay-proton-version  # Marker versi sinkronisasi terakhir (di luar pfx/)
    │   └── pfx/
    │       ├── drive_c -> <abs>/SHARED/pfx/drive_c
    │       ├── dosdevices/
    │       │   ├── c: -> ../drive_c
    │       │   └── z: -> /
    │       ├── .dolphin-proton-version -> <abs>/SHARED/pfx/.dolphin-proton-version
    │       ├── .update-timestamp -> <abs>/SHARED/pfx/.update-timestamp
    │       ├── system.reg -> <abs>/SHARED/pfx/system.reg
    │       ├── user.reg  (symlink awal; boleh menjadi file lokal via Wine CoW)
    │       └── userdef.reg (symlink awal; boleh menjadi file lokal via Wine CoW)
    ├── zzz/
    │   └── pfx/ ...
    └── wuwa/
        └── pfx/ ...
```

---

## 3. Peta File (Create / Modify / Test) & Pengelompokan Wave Swarm

Dirancang dengan batas kepemilikan file eksklusif agar bebas bentrok kompilasi saat eksekusi paralel:

### Wave 1 (Paralel Penuh — 2 Crate Fondasi, 0 File Overlap)
| File | Aksi | Tanggung Jawab Tunggal |
|---|---|---|
| `crates/wine-prefix/src/lib.rs` | Modify | Konstanta `OVERLAYS_DIR_NAME`, `OVERLAY_VERSION_MARKER_FILE`, `overlays_root_path`, `game_overlay_prefix_path`, `shared_prefix_needs_bootstrap`, `ensure_game_overlay_prefix`, `remove_dir_symlink_safe`, `remove_game_overlay_prefix`, `remove_all_overlay_prefixes`; filter `OVERLAYS_DIR_NAME` di `list_prefixes_for_schema`; unit tests. |
| `crates/wine-prefix/tests/prefix_ops.rs` | Modify | Integration tests: `shared_prefix_needs_bootstrap`, `ensure_game_overlay_prefix` (CoW `user.reg` preserved, Proton upgrade refresh `system.reg` via `.overlay-proton-version`, regular metadata file re-symlinked, optional metadata no dangling symlink, absolute path normalization), `list_prefixes_for_schema` skip `overlays`, dan `remove_game_overlay_prefix` / `remove_all_overlay_prefixes` tidak pernah menyentuh `SHARED/pfx/drive_c`. |
| `crates/game-launcher/src/lib.rs` | Modify | Tambah `pub shader_cache_path: Option<PathBuf>` pada `LaunchPlan`, terapkan **sebelum** loop `plan.env_pairs` di `spawn_and_track_game_inner`; ganti helper private `read_manifest_version_best_effort` dengan `pub fn read_proton_version(proton_path: &Path) -> Option<String>`; tambah `pub async fn bootstrap_shared_prefix(shared_prefix_dir: &Path, proton_path: &Path) -> Result<PathBuf, BackendError>`. |
| `crates/game-launcher/tests/launch_plan.rs` | Modify | Tambah `shader_cache_path: None` pada literal `LaunchPlan` eksisting; tambah test prioritas `STEAM_COMPAT_SHADER_PATH` (`shader_cache_path` vs `env_pairs` override) dan test `bootstrap_shared_prefix` (sukses, gagal exit non-zero, non-executable dummy `wineserver`, dan fallback `.dolphin-proton-version`). |

### Wave 2 (Paralel di `crates/backend-linux` — 3 Unit Independen, 0 File Overlap)
| Unit | File | Aksi | Tanggung Jawab Tunggal |
|---|---|---|---|
| **2A (Launch + State)** | `crates/backend-linux/src/state.rs`, `crates/backend-linux/src/lib.rs`, `crates/backend-linux/src/ops/launch_ops.rs` | Modify | Tambah & inisialisasi `shared_prefix_bootstrap_lock: tokio::sync::Mutex<()>`. Di `GameAction::Launch`: gunakan `native_proton_status.version` (dari `resolve_dolphin_proton_root_for_settings`), jalankan *double-checked locking* + toast `"Preparing shared Wine prefix..."` + `bootstrap_shared_prefix` bila diperlukan, lalu panggil `ensure_game_overlay_prefix` (via `spawn_blocking` untuk I/O disk), `ensure_wine_systray_hidden(&overlay_wineprefix)` bila `tracked_child_exe.is_some()`, dan bangun `LaunchPlan { wineprefix: overlay_wineprefix, shader_cache_path: Some(shared_prefix_dir.join("shadercache")), .. }`. |
| **2B (Prefix Ops)** | `crates/backend-linux/src/ops/runner_prefix_ops.rs` | Modify | Di `delete_prefix_impl`: tolak `prefix_name.eq_ignore_ascii_case(OVERLAYS_DIR_NAME)` dengan `BackendError::Validation`; saat `SHARED` dihapus, panggil `remove_all_overlay_prefixes(&prefixes_root)`. Di `delete_game_data_in_prefix_impl`: tolak `OVERLAYS_DIR_NAME`; saat `SHARED`, panggil `remove_game_overlay_prefix(&prefixes_root, &install_id)?` dan gabungkan `removed_any = removed_any || removed_overlay`. |
| **2C (Library Ops)** | `crates/backend-linux/src/ops/library_ops.rs` | Modify | Di `remove_install_impl`: selalu panggil `let _ = dolphin_wine_prefix::remove_game_overlay_prefix(&default_prefix_dir, &target.id);` secara *symlink-safe* (tanpa syarat `delete_prefix_data`, agar tidak ada direktori overlay yatim per-`install_id`, sementara AppData di `SHARED/pfx/drive_c` tetap menghormati `effective_opts.delete_prefix_data`). |

### Wave 3 (Integrasi & Regresi E2E Tests)
| File | Aksi | Tanggung Jawab Tunggal |
|---|---|---|
| `crates/backend-linux/tests/linux_backend_e2e.rs` | Modify | Sesuaikan `test_e2e_launch_game_with_native_dolphin_proton` (pre-seed `SHARED/pfx` atau perbarui mock `proton` agar kompatibel dengan bootstrap & memverifikasi `WINEPREFIX` menunjuk ke `overlays/<id>/pfx` + `STEAM_COMPAT_SHADER_PATH` menunjuk ke bawah `SHARED/shadercache/`). |
| `crates/backend-linux/tests/proton_updater_e2e.rs` | Modify | Sesuaikan test launch dengan mock `proton` (`sleep 1`) dengan pre-seed `SHARED/pfx` (`drive_c`, `*.reg`, `.dolphin-proton-version`) agar tetap memverifikasi guard updater saat game running tanpa gagal bootstrap. |
| `crates/backend-linux/tests/launch_engine.rs` | Modify | Tambah E2E test overlay lifecycle: bootstrap `SHARED` dengan mock proton → launch 2 game (`hsr` & `wuwa`) menghasilkan 2 `wineprefix` overlay berbeda (`overlays/hsr/pfx` & `overlays/wuwa/pfx`) yang symlink ke `SHARED/pfx/drive_c` dan `STEAM_COMPAT_SHADER_PATH` mengarah ke bawah `SHARED/shadercache/<slug>` (bukan `overlays/`), End Session `hsr` menjaga `wuwa` hidup, `delete_prefix("overlays")` ditolak, `delete_prefix("SHARED")` menghapus `SHARED` & `overlays/`, serta `delete_game_data_in_prefix` & `remove_install` menghapus overlay terkait secara *symlink-safe*. |

---

## 4. Kontrak Interface & Skema Data

### 4.1 `crates/wine-prefix/src/lib.rs`
```rust
/// Directory name under `<prefixes_root>` storing persistent per-game symlink overlays.
pub const OVERLAYS_DIR_NAME: &str = "overlays";

/// Regular file stored at `<overlay_dir>/.overlay-proton-version` (outside `pfx/`) tracking
/// the last Dolphin-Proton version synced into this overlay.
pub const OVERLAY_VERSION_MARKER_FILE: &str = ".overlay-proton-version";

/// Returns `<base_dir>/overlays`.
pub fn overlays_root_path(base_dir: &Path) -> PathBuf;

/// Returns `<base_dir>/overlays/<sanitized_install_id>` (compat data root; effective `WINEPREFIX` is `<dir>/pfx`).
pub fn game_overlay_prefix_path(base_dir: &Path, install_id: &str) -> PathBuf;

/// Returns `true` when `shared_prefix_dir` is missing its initialized `pfx` structure
/// (`drive_c` dir, `system.reg`, `user.reg`, `userdef.reg` files) or when `expected_proton_version`
/// is `Some(v)` (trimmed non-empty) and `<shared_pfx>/.dolphin-proton-version` is missing or differs from `v`.
pub fn shared_prefix_needs_bootstrap(
    shared_prefix_dir: &Path,
    expected_proton_version: Option<&str>,
) -> bool;

/// Ensures `<base_dir>/overlays/<sanitized_install_id>/pfx` exists with valid symlinks pointing
/// to normalized absolute paths under `<shared_pfx>`.
///
/// Rules:
/// - Resolves `shared_pfx` to an absolute normalized path (`std::path::absolute` + `dolphin_storage::normalize_path`)
///   and verifies `shared_pfx/drive_c` is a directory.
/// - `drive_c`, `dosdevices/c:` (`../drive_c`), `dosdevices/z:` (`/`): always created/repaired as symlinks.
/// - Optional metadata files (`.dolphin-proton-version`, `.update-timestamp`):
///   - Only symlinked if the source file exists in `shared_pfx` (never create dangling symlinks).
///   - If the overlay entry exists as a regular file (e.g. written by `sync_prefix_dlls`) or points to a
///     different target, replace it with a fresh symlink to `shared_pfx/<file>`.
/// - Upgrade detection: compares `<overlay_dir>/.overlay-proton-version` against trimmed
///   `shared_pfx/.dolphin-proton-version` (if present).
/// - Registry files (`system.reg`, `user.reg`, `userdef.reg`):
///   - If missing or existing symlink points elsewhere/dangling → create/refresh symlink to `shared_pfx/<file>` (if source exists).
///   - If existing regular file (Wine CoW):
///     - `user.reg` & `userdef.reg`: **always preserved** (per-game registry settings persist).
///     - `system.reg`: **preserved**, EXCEPT when Proton version upgraded (`marker != shared_version`),
///       in which case `system.reg` is replaced with a symlink to `shared_pfx/system.reg`.
/// - Updates `<overlay_dir>/.overlay-proton-version` atomically when `shared_version` is present.
///
/// Returns the effective overlay `WINEPREFIX` path (`<overlay_dir>/pfx`).
pub fn ensure_game_overlay_prefix(
    base_dir: &Path,
    shared_prefix_dir: &Path,
    install_id: &str,
) -> Result<PathBuf, BackendError>;

/// Recursively deletes `target` without ever following symlinks (inspects `fs::symlink_metadata`
/// on `target` itself and every descendant). Refuses removal unless `target` is either
/// `root_guard` itself (when `allow_root_itself == true`) or a direct child of `root_guard`,
/// and passes safe-path validation (non-root, depth >= 2, no `..`).
///
/// Returns `Ok(true)` if removed, `Ok(false)` if `target` did not exist.
pub fn remove_dir_symlink_safe(
    root_guard: &Path,
    target: &Path,
    allow_root_itself: bool,
) -> Result<bool, BackendError>;

/// Safely removes `<base_dir>/overlays/<sanitized_install_id>` without following symlinks.
pub fn remove_game_overlay_prefix(
    base_dir: &Path,
    install_id: &str,
) -> Result<bool, BackendError>;

/// Safely removes `<base_dir>/overlays` and all per-game overlays inside it without following symlinks.
pub fn remove_all_overlay_prefixes(base_dir: &Path) -> Result<bool, BackendError>;
```

### 4.2 `crates/game-launcher/src/lib.rs`
```rust
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchPlan {
    pub executable: PathBuf,
    pub working_dir: PathBuf,
    pub wineprefix: PathBuf,
    /// Optional override for the default `STEAM_COMPAT_SHADER_PATH` applied BEFORE `env_pairs`.
    /// When `None`, defaults to `<compat_data_path>/shadercache`.
    /// Per-game shader env vars (`apply_shader_cache_env_vars`) and user `env_vars` in `env_pairs`
    /// are applied afterward and therefore retain higher precedence.
    pub shader_cache_path: Option<PathBuf>,
    pub proton_path: PathBuf,
    pub args: Vec<String>,
    pub env_pairs: Vec<(String, String)>,
    pub exit_after_launch: bool,
    pub tracked_child_exe: Option<String>,
}

/// Reads the installed Dolphin-Proton version string from `dolphin-native.json` or `version`
/// (replaces internal `read_manifest_version_best_effort`).
pub fn read_proton_version(proton_path: &Path) -> Option<String>;

/// Explicitly initializes or upgrades `shared_prefix_dir/pfx` by invoking
/// `<proton_path>/proton waitforexitandrun cmd /c exit` with full Proton environment variables:
/// - `WINEARCH=win64`
/// - `WINEPREFIX=<shared_prefix_dir>/pfx`
/// - `STEAM_COMPAT_DATA_PATH=<shared_prefix_dir>`
/// - `STEAM_COMPAT_SHADER_PATH=<shared_prefix_dir>/shadercache`
/// - `STEAM_COMPAT_TOOL_PATHS=<proton_path>`
/// - `STEAM_COMPAT_INSTALL_PATH=<shared_prefix_dir>`
/// - `STEAM_COMPAT_APP_ID=0`, `SteamAppId=0`, `SteamGameId=0`
///
/// Timeout & cleanup contract:
/// - Runs with `process_group(0)`, `stdin/stdout/stderr` piped/null, and 120s timeout.
/// - On timeout: sends `SIGKILL` to `-pgid` AND awaits `child.wait().await` to prevent zombies.
/// - After `proton` exits with status 0: runs best-effort `wineserver -w` (only if
///   `files/bin/wineserver` or `dist/bin/wineserver` exists AND has executable permission `+x`,
///   with 15s timeout — errors/timeouts here are logged/ignored and never fail bootstrap).
/// - Validates that `shared_pfx = resolve_effective_wineprefix(shared_prefix_dir)` contains
///   `drive_c` (dir) and `system.reg`, `user.reg`, `userdef.reg` (files).
/// - If `read_proton_version(proton_path)` is `Some(ver)` and `shared_pfx/.dolphin-proton-version`
///   was not written by the runner (e.g. minimal mock/external runner), writes `ver` atomically
///   as fallback so subsequent launches do not re-bootstrap endlessly.
pub async fn bootstrap_shared_prefix(
    shared_prefix_dir: &Path,
    proton_path: &Path,
) -> Result<PathBuf, BackendError>;
```

### 4.3 `crates/backend-linux/src/state.rs`
```rust
pub(crate) shared_prefix_bootstrap_lock: tokio::sync::Mutex<()>,
```

---

## 5. Penanganan Error, Edge Case, & Keamanan

1. **Cold-Start Concurrent Launch Race (2 Game Diklik Bersamaan Saat `SHARED` Kosong):**
   - Pola *double-checked locking* pada `shared_prefix_bootstrap_lock.lock().await`: cek `shared_prefix_needs_bootstrap` sebelum dan sesudah memperoleh lock. Game #2 melewati bootstrap dan langsung membuat overlay-nya.
2. **Gagal / Timeout Bootstrap `SHARED` (Anti-Zombie):**
   - Timeout 120s untuk `proton waitforexitandrun cmd /c exit` dengan `process_group(0)`; saat timeout kirim `SIGKILL` ke `-pgid` **lalu panggil `child.wait().await`** agar tidak meninggalkan proses zombie.
   - `wineserver -w` bersifat *best-effort* (hanya dijalankan bila binary ada **dan** memiliki bit executable `mode & 0o111 != 0`, timeout 15s) agar mock runtime non-executable di test tidak menyebabkan error palsu.
   - Jika gagal, `LaunchStateResetGuard` di `launch_ops.rs` otomatis mengembalikan `running_installs[install_id]` ke `Idle` dan memancarkan error deskriptif (tail stderr) ke UI.
3. **Prioritas `STEAM_COMPAT_SHADER_PATH` (Zero Regresi Per-Game Shader Cache):**
   - Di `spawn_and_track_game_inner`:
     1. Default: `plan.shader_cache_path.as_deref()` (fallback `compat_data_path.join("shadercache")`) disetel **sebelum** loop `plan.env_pairs`.
     2. `plan.env_pairs` menerapkan `apply_shader_cache_env_vars` (`STEAM_COMPAT_SHADER_PATH=<SHARED>/shadercache/<slug>`) diikuti `inst.settings.env_vars` milik user.
   - Hasil akhir: shader cache selalu tersimpan di bawah `SHARED/shadercache/<slug>` (atau override user), tidak pernah membengkakkan direktori `overlays/<id>`.
4. **Upgrade `Dolphin-Proton` & Regular Metadata Files:**
   - Marker `<overlay_dir>/.overlay-proton-version` (di luar `pfx/`) mendeteksi kenaikan versi Proton secara deterministik meskipun `.dolphin-proton-version` di `pfx/` berupa symlink.
   - Saat versi berubah: `system.reg` di-refresh kembali ke symlink `SHARED/pfx/system.reg`, sementara `user.reg` & `userdef.reg` lokal dipertahankan.
   - Jika `.dolphin-proton-version` atau `.update-timestamp` di `overlay/pfx` sempat diubah menjadi file reguler oleh `sync_prefix_dlls`, `ensure_game_overlay_prefix` mengembalikannya menjadi symlink ke `SHARED/pfx/*` (dan tidak pernah membuat *dangling symlink* jika file sumber tidak ada).
5. **Symlink-Safe Deletion (`remove_dir_symlink_safe`):**
   - Memeriksa `fs::symlink_metadata` bahkan pada path teratas `target` (aman bila `overlays/` atau `overlays/<id>` berupa symlink atau *dangling symlink* — langsung `fs::remove_file` tanpa pernah masuk ke target!).
   - Validasi batas jalur: tidak pernah menghapus path di luar `root_guard`, dan memvalidasi komponen path (`..`, root `/`, kedalaman minimal).
6. **Prefix Manager & `delete_game_data_in_prefix_impl`:**
   - `list_prefixes_for_schema` skip `OVERLAYS_DIR_NAME` (`"overlays"`).
   - Baik `delete_prefix_impl` maupun `delete_game_data_in_prefix_impl` menolak nama `"overlays"` dengan `BackendError::Validation`.
   - `delete_prefix_impl("SHARED")` menghapus `SHARED` lalu `remove_all_overlay_prefixes(&prefixes_root)`.
   - `delete_game_data_in_prefix_impl("SHARED", install_id)` juga memanggil `remove_game_overlay_prefix(&prefixes_root, &install_id)?` dan menggabungkan ke `removed_any` agar game lokal tidak menampilkan toast palsu `"No AppData ... found"`.
7. **Uninstall / `remove_install_impl`:**
   - `remove_game_overlay_prefix(&default_prefix_dir, &target.id)` dipanggil tanpa syarat (baik `delete_prefix_data == true` maupun `false`) agar tidak meninggalkan direktori overlay yatim per-`install_id`, sementara AppData di `SHARED/pfx/drive_c` tetap menghormati `effective_opts.delete_prefix_data`.

---

## 6. Strategi Pengujian

1. **Unit & Integration Tests di `crates/wine-prefix` (`cargo test -p dolphin-wine-prefix`):**
   - `shared_prefix_needs_bootstrap`: kosong, missing `.reg`, versi mismatch → `true`; lengkap & cocok → `false`.
   - `ensure_game_overlay_prefix`: normalisasi path absolut, idempoten, tidak membuat *dangling symlink* bila `.update-timestamp` absen, mengembalikan `.dolphin-proton-version` regular file menjadi symlink.
   - **CoW Preservation & Proton Upgrade Refresh:** file reguler `user.reg` & `system.reg` dipertahankan pada launch biasa; ketika `SHARED/pfx/.dolphin-proton-version` naik versi (berbeda dari `<overlay_dir>/.overlay-proton-version`), `system.reg` kembali jadi symlink ke `SHARED/pfx/system.reg` sementara `user.reg` lokal tetap utuh!
   - **Symlink-Safe Removal:** sentinel di `SHARED/pfx/drive_c/sentinel.txt` tetap 100% utuh setelah `remove_game_overlay_prefix`, `remove_all_overlay_prefixes`, maupun saat `target` adalah symlink/dangling symlink.
   - **Prefix Manager Isolation:** `list_prefixes_for_schema` tidak menyertakan `"overlays"`.
2. **Unit & Integration Tests di `crates/game-launcher` (`cargo test -p dolphin-game-launcher`):**
   - `STEAM_COMPAT_SHADER_PATH`: `shader_cache_path: Some(...)` digunakan sebagai default dan tetap dapat di-override oleh `plan.env_pairs`.
   - `bootstrap_shared_prefix`: lulus dengan mock proton + non-executable dummy `wineserver` + fallback penulisan `.dolphin-proton-version`; mengembalikan error deskriptif saat exit non-zero atau `drive_c`/`*.reg` tidak terbentuk.
3. **E2E & Regresi Tests di `crates/backend-linux` (`cargo test -p dolphin-backend-linux`):**
   - `linux_backend_e2e.rs` (`test_e2e_launch_game_with_native_dolphin_proton`) & `proton_updater_e2e.rs`: disesuaikan agar tetap hijau dan memverifikasi overlay `WINEPREFIX` + `STEAM_COMPAT_SHADER_PATH` di bawah `SHARED/shadercache/<slug>`.
   - `launch_engine.rs`: E2E bootstrap `SHARED` 1x via lock + launch 2 game (`hsr` & `wuwa`) → 2 overlay unik (`overlays/hsr/pfx` & `overlays/wuwa/pfx`) dengan symlink ke `SHARED/pfx/drive_c` & `STEAM_COMPAT_SHADER_PATH` di bawah `SHARED/shadercache/<slug>`, End Session `hsr` menjaga `wuwa` hidup, `delete_prefix("overlays")` & `delete_game_data_in_prefix("overlays", ...)` ditolak, `delete_prefix("SHARED")` menghapus `SHARED` & `overlays/`, serta `delete_game_data_in_prefix` & `remove_install` menghapus overlay terkait secara *symlink-safe*.
4. **Full Workspace Verification (`lld`):**
   - `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test --workspace` → PASS 100%.
   - `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo clippy --workspace --all-targets -- -D warnings` → PASS (0 warning).

---

## 7. Risiko & Batasan Teknis

1. **Perubahan Registry Global (mis. `winetricks` manual) Pasca CoW:**
   - Karena `user.reg` lokal dipertahankan per-game (Opsi A), perubahan HKCU manual di `SHARED/pfx/user.reg` tidak otomatis menimpa game yang sudah memiliki `user.reg` lokal (user dapat mereset per-game lewat *Delete Game Data in Prefix*).
2. **Inisialisasi Awal Saat Cold-Start (~2–5 detik):**
   - Saat `prefixes/SHARED` masih kosong atau baru update `Dolphin-Proton`, launch pertama membutuhkan ~2–5 detik ekstra untuk `bootstrap_shared_prefix` di fase `Preparing` (dengan toast `"Preparing shared Wine prefix..."`).
3. **Batas RAM Fisik Saat Multi-Game:**
   - Isolasi `wineserver` menambah ~5–15 MB per game; jumlah game simultan yang stabil tetap dibatasi oleh kapasitas RAM/VRAM fisik sistem.
