# Persistent Per-Game Symlink Overlay Prefix — Writing Plan

> **Untuk eksekutor:** Jalankan rencana ini menggunakan skill `swarm-executor` (terisolasi di `.worktree/symlink-overlay-prefix`, branch `feat/symlink-overlay-prefix`). Worker dilarang menjalankan `git commit` di shared `.worktree`; commit selektif per task dikelola Koordinator. Jangan commit ke `main`/`master`.

**Tujuan:** Mengisolasi `wineserver` setiap game menggunakan direktori Persistent Symlink Overlay (`<prefixes_root>/overlays/<sanitized_id>/pfx`) dengan bootstrap eksplisit `prefixes/SHARED/pfx` di fase `Preparing`, tanpa menduplikasi `drive_c` maupun `shadercache`.
**Arsitektur:** `dolphin-wine-prefix` menyediakan API pembuatan/refresh/penghapusan overlay *symlink-safe* dan deteksi kesiapan `SHARED`; `dolphin-game-launcher` menambahkan `LaunchPlan.shader_cache_path` (default sebelum `env_pairs`), `read_proton_version`, dan `bootstrap_shared_prefix`; `dolphin-backend-linux` mengorkestrasi *double-checked locking* bootstrap, pembuatan overlay, dan cleanup siklus hidup di Prefix Manager & Uninstall.
**Tech Stack:** Rust workspace (`cargo test`, `cargo clippy -- -D warnings`), Tokio async runtime, `tempfile`, linker `lld` (`CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld"`).
**Referensi Desain:** `docs/brains/design/2026-12-06-persistent-symlink-overlay-prefix-design.md`

## Batasan Global
- Semua perintah `cargo` wajib diawali `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld"`.
- Konstanta wajib di `crates/wine-prefix/src/lib.rs`: `OVERLAYS_DIR_NAME = "overlays"`, `OVERLAY_VERSION_MARKER_FILE = ".overlay-proton-version"` (ditempatkan di `<overlay_dir>/.overlay-proton-version`, di luar `pfx/`).
- Dilarang mem-follow symlink saat menghapus overlay: `remove_dir_symlink_safe` wajib memeriksa `fs::symlink_metadata` bahkan pada root path `target` itu sendiri dan seluruh turunannya.
- Prioritas `STEAM_COMPAT_SHADER_PATH` di `spawn_and_track_game_inner`: terapkan default `plan.shader_cache_path` (fallback `compat_data_path.join("shadercache")`) **sebelum** loop `plan.env_pairs`, agar `apply_shader_cache_env_vars` (`SHARED/shadercache/<slug>`) dan `inst.settings.env_vars` user tetap menang.
- Di `bootstrap_shared_prefix`: `wineserver -w` bersifat *best-effort* (hanya dijalankan bila binary ada **dan** memiliki bit executable `mode & 0o111 != 0`, timeout 15s, tidak boleh menggagalkan bootstrap); saat timeout 120s pada `proton`, kirim `SIGKILL` ke `-pgid` **dan** panggil `child.wait().await` agar tidak meninggalkan zombie.
- Di `ensure_game_overlay_prefix`: normalisasi `shared_pfx` ke path absolut (`std::path::absolute` + `dolphin_storage::normalize_path`); jangan buat *dangling symlink* bila `.update-timestamp`/`.dolphin-proton-version` tidak ada di `SHARED/pfx`; pertahankan file reguler `user.reg` & `userdef.reg` (CoW Wine); refresh `system.reg` ke symlink hanya bila versi Proton berubah (`marker != shared_version`); selalu kembalikan `.dolphin-proton-version` & `.update-timestamp` regular file menjadi symlink.
- `list_prefixes_for_schema` wajib mengabaikan `OVERLAYS_DIR_NAME`. Baik `delete_prefix_impl` maupun `delete_game_data_in_prefix_impl` wajib menolak `prefix_name.eq_ignore_ascii_case(OVERLAYS_DIR_NAME)` dengan `BackendError::Validation`.

## Fokus Verifikasi
1. **Symlink-Safe Deletion:** Menghapus `overlays/<id>` atau `overlays/` (termasuk ketika target sendiri berupa symlink atau *dangling symlink*) tidak pernah menghapus atau memodifikasi file sentinel di `SHARED/pfx/drive_c`.
2. **CoW `user.reg` Preservation vs Proton Upgrade Refresh:** File reguler `user.reg` & `system.reg` tetap dipertahankan pada launch normal, namun saat `SHARED/pfx/.dolphin-proton-version` naik versi, `system.reg` di-re-symlink ke `SHARED/pfx/system.reg` sementara `user.reg` lokal tetap utuh.
3. **Prioritas `STEAM_COMPAT_SHADER_PATH`:** Default memakai `plan.shader_cache_path` (`SHARED/shadercache`), namun `apply_shader_cache_env_vars` (`SHARED/shadercache/<slug>`) dan user env var di `plan.env_pairs` tetap menang dan tidak pernah menulis shader cache ke bawah `overlays/<id>`.
4. **Cold-Start Bootstrap & Mock Runtime Safety:** `bootstrap_shared_prefix` sukses saat `files/bin/wineserver` adalah file dummy non-executable, menulis fallback `.dolphin-proton-version` bila runner tidak menulisnya, dan *double-checked locking* di `launch_ops.rs` memastikan 2 launch konkuren hanya mem-bootstrap `SHARED` satu kali.
5. **E2E Multi-Game Overlay Isolation & Zero Regresi:** 2 game konkuren berjalan pada 2 overlay berbeda (`overlays/hsr/pfx` & `overlays/wuwa/pfx`), End Session 1 game menjaga game lain hidup, dan seluruh tes eksisting termasuk `linux_backend_e2e.rs` & `proton_updater_e2e.rs` lulus 100%.

## Peta Gelombang (Wave)
- **Wave 1 (Paralel — 2 Worker, 0 File Overlap):**
  - **Task 1:** `crates/wine-prefix/src/lib.rs`, `crates/wine-prefix/tests/prefix_ops.rs`
  - **Task 2:** `crates/game-launcher/src/lib.rs`, `crates/game-launcher/tests/launch_plan.rs`
- **Wave 2 (Paralel — 3 Worker, Setelah Wave 1 Selesai & Ter-commit, 0 File Overlap):**
  - **Task 3:** `crates/backend-linux/src/state.rs`, `crates/backend-linux/src/lib.rs`, `crates/backend-linux/src/ops/launch_ops.rs`
  - **Task 4:** `crates/backend-linux/src/ops/runner_prefix_ops.rs`
  - **Task 5:** `crates/backend-linux/src/ops/library_ops.rs`
- **Wave 3 (1 Worker, Setelah Wave 2 Selesai & Ter-commit):**
  - **Task 6:** `crates/backend-linux/tests/linux_backend_e2e.rs`, `crates/backend-linux/tests/proton_updater_e2e.rs`, `crates/backend-linux/tests/launch_engine.rs` + Verifikasi Penuh Workspace

---

### Task 1: Persistent Symlink Overlay & Symlink-Safe API di `dolphin-wine-prefix` (Wave 1)

**Files (Kepemilikan Eksklusif):**
- Modify: `crates/wine-prefix/src/lib.rs`
- Modify: `crates/wine-prefix/tests/prefix_ops.rs`

**Kontrak Interface:**
- Mengonsumsi: `dolphin_storage::{atomic_write_bytes, normalize_path, sanitize_session_filename}` (sudah ada di dependensi `crates/wine-prefix`).
- Menghasilkan (publik di `crates/wine-prefix/src/lib.rs`):
  - `pub const OVERLAYS_DIR_NAME: &str = "overlays";`
  - `pub const OVERLAY_VERSION_MARKER_FILE: &str = ".overlay-proton-version";`
  - `pub fn overlays_root_path(base_dir: &Path) -> PathBuf`
  - `pub fn game_overlay_prefix_path(base_dir: &Path, install_id: &str) -> PathBuf`
  - `pub fn shared_prefix_needs_bootstrap(shared_prefix_dir: &Path, expected_proton_version: Option<&str>) -> bool`
  - `pub fn ensure_game_overlay_prefix(base_dir: &Path, shared_prefix_dir: &Path, install_id: &str) -> Result<PathBuf, BackendError>`
  - `pub fn remove_dir_symlink_safe(root_guard: &Path, target: &Path, allow_root_itself: bool) -> Result<bool, BackendError>`
  - `pub fn remove_game_overlay_prefix(base_dir: &Path, install_id: &str) -> Result<bool, BackendError>`
  - `pub fn remove_all_overlay_prefixes(base_dir: &Path) -> Result<bool, BackendError>`
  - `list_prefixes_for_schema`: melewati direktori dengan `name.eq_ignore_ascii_case(OVERLAYS_DIR_NAME)`.

**Langkah Implementasi (TDD):**
- [ ] **Langkah 1 (RED):** Tambah integration tests di `crates/wine-prefix/tests/prefix_ops.rs`:
  - `shared_prefix_needs_bootstrap_detects_missing_files_and_version_mismatch`
  - `ensure_game_overlay_prefix_creates_symlinks_preserves_cow_user_reg_and_refreshes_system_reg_on_proton_upgrade` (termasuk cek normalisasi path relatif -> absolut, tidak membuat dangling symlink saat `.update-timestamp` absen, mengembalikan `.dolphin-proton-version` regular file menjadi symlink, dan lokasi marker `<overlay_dir>/.overlay-proton-version` di luar `pfx/`)
  - `remove_overlay_prefixes_is_symlink_safe_and_preserves_shared_drive_c` (termasuk sentinel file di `SHARED/pfx/drive_c/sentinel.txt`, hapus 1 game overlay, hapus semua overlays, dan target berupa symlink / dangling symlink)
  - `list_prefixes_for_schema_excludes_overlays_directory`
- [ ] **Langkah 2 (Verifikasi RED):** Jalankan `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test -p dolphin-wine-prefix` → Expected: FAIL (fungsi baru belum didefinisikan).
- [ ] **Langkah 3 (GREEN):** Implementasikan seluruh fungsi & filter `OVERLAYS_DIR_NAME` di `crates/wine-prefix/src/lib.rs` sesuai Batasan Global dan Kontrak Interface. Pastikan `remove_dir_symlink_safe` memvalidasi path safety (non-root, kedalaman >= 2, tanpa `..`, `target == root_guard` hanya bila `allow_root_itself`, selain itu `target.parent() == Some(root_guard)`) dan memeriksa `fs::symlink_metadata` di level teratas serta seluruh anak rekursif.
- [ ] **Langkah 4 (Verifikasi GREEN):** Jalankan `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test -p dolphin-wine-prefix` dan `cargo clippy -p dolphin-wine-prefix --all-targets -- -D warnings` → Expected: PASS (0 gagal, 0 warning).

**Kriteria Selesai:**
- Semua fungsi publik & konstanta cocok 100% dengan Kontrak Interface, `cargo test -p dolphin-wine-prefix` dan `clippy` lulus 100% (0 warning).

---

### Task 2: `LaunchPlan.shader_cache_path`, `read_proton_version`, & `bootstrap_shared_prefix` di `dolphin-game-launcher` (Wave 1)

**Files (Kepemilikan Eksklusif):**
- Modify: `crates/game-launcher/src/lib.rs`
- Modify: `crates/game-launcher/tests/launch_plan.rs`

**Kontrak Interface:**
- Mengonsumsi: `dolphin_wine_prefix::resolve_effective_wineprefix` (atau cek `pfx/drive_c` vs `drive_c` — catatan: cek `crates/game-launcher/Cargo.toml` terlebih dahulu apakah sudah depend pada `dolphin-wine-prefix`; jika belum, gunakan helper lokal `resolve_effective_wineprefix` agar tidak menambah dependensi baru tanpa perlu).
- Menghasilkan (publik di `crates/game-launcher/src/lib.rs`):
  - `LaunchPlan.shader_cache_path: Option<PathBuf>` (di `prepare_launch_plan`: default `None`; di `spawn_and_track_game_inner`: diterapkan sebagai `STEAM_COMPAT_SHADER_PATH` **sebelum** loop `for (k, v) in &plan.env_pairs`).
  - `pub fn read_proton_version(proton_path: &Path) -> Option<String>` (menggantikan helper private `read_manifest_version_best_effort`, tidak ada duplikasi).
  - `pub async fn bootstrap_shared_prefix(shared_prefix_dir: &Path, proton_path: &Path) -> Result<PathBuf, BackendError>` dengan env vars lengkap (`WINEARCH=win64`, `WINEPREFIX=<shared_prefix_dir>/pfx`, `STEAM_COMPAT_DATA_PATH=<shared_prefix_dir>`, `STEAM_COMPAT_SHADER_PATH=<shared_prefix_dir>/shadercache`, `STEAM_COMPAT_TOOL_PATHS=<proton_path>`, `STEAM_COMPAT_INSTALL_PATH=<shared_prefix_dir>`, `STEAM_COMPAT_APP_ID=0`, `SteamAppId=0`, `SteamGameId=0`), timeout 120s + `SIGKILL -pgid` + `child.wait().await`, *best-effort* `wineserver -w` (hanya jika `exists()` **dan** executable `mode & 0o111 != 0`, timeout 15s), validasi `drive_c` + `system.reg` + `user.reg` + `userdef.reg`, serta fallback tulis atomic `.dolphin-proton-version` dari `read_proton_version(proton_path)` jika belum ditulis oleh runner.

**Langkah Implementasi (TDD):**
- [ ] **Langkah 1 (RED):** Perbarui 11 literal `LaunchPlan` di `crates/game-launcher/tests/launch_plan.rs` (tambah `shader_cache_path: None`) dan tambah tes baru:
  - `spawn_respects_shader_cache_path_default_and_allows_env_pairs_override` (verifikasi `STEAM_COMPAT_SHADER_PATH` memakai `Some(custom_root)` ketika tidak ada di `env_pairs`, dan tetap di-override oleh `STEAM_COMPAT_SHADER_PATH` dari `env_pairs` ketika keduanya ada).
  - `bootstrap_shared_prefix_succeeds_with_non_executable_dummy_wineserver_and_writes_fallback_version`
  - `bootstrap_shared_prefix_fails_when_proton_exits_nonzero_or_prefix_incomplete`
- [ ] **Langkah 2 (Verifikasi RED):** Jalankan `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test -p dolphin-game-launcher` → Expected: FAIL.
- [ ] **Langkah 3 (GREEN):** Implementasikan `LaunchPlan.shader_cache_path`, `read_proton_version`, dan `bootstrap_shared_prefix` di `crates/game-launcher/src/lib.rs`.
- [ ] **Langkah 4 (Verifikasi GREEN):** Jalankan `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test -p dolphin-game-launcher` dan `cargo clippy -p dolphin-game-launcher --all-targets -- -D warnings` → Expected: PASS (0 gagal, 0 warning).

**Kriteria Selesai:**
- Semua tes `dolphin-game-launcher` (eksisting + baru) dan `clippy` lulus 100% tanpa warning.

---

### Task 3: Bootstrap Lock & Overlay Launch Integration di `backend-linux` (Wave 2)

**Files (Kepemilikan Eksklusif):**
- Modify: `crates/backend-linux/src/state.rs`
- Modify: `crates/backend-linux/src/lib.rs`
- Modify: `crates/backend-linux/src/ops/launch_ops.rs`

**Kontrak Interface:**
- Mengonsumsi:
  - `dolphin_wine_prefix::{shared_prefix_path, shared_prefix_needs_bootstrap, ensure_game_overlay_prefix, ensure_wine_systray_hidden}` (Task 1)
  - `dolphin_game_launcher::{bootstrap_shared_prefix, LaunchPlan { shader_cache_path, .. }}` (Task 2)
- Menghasilkan:
  - `LinuxBackendInner.shared_prefix_bootstrap_lock: tokio::sync::Mutex<()>` di `state.rs` & diinisialisasi di `lib.rs`.
  - Di `launch_ops.rs` (`GameAction::Launch`):
    1. Ambil `(proton_path, native_proton_status)` dari `resolve_dolphin_proton_root_for_settings` (gunakan `native_proton_status.version.as_deref()` langsung — tanpa pembacaan ulang manifest).
    2. Resolve `prefixes_base` dan `shared_prefix_dir = dolphin_wine_prefix::shared_prefix_path(&prefixes_base)`.
    3. Jika `shared_prefix_needs_bootstrap(&shared_prefix_dir, expected_ver)`:
       - Kunci `let _bootstrap_guard = inner.shared_prefix_bootstrap_lock.lock().await;`
       - *Double-check* `shared_prefix_needs_bootstrap(&shared_prefix_dir, expected_ver)`.
       - Jika masih perlu: `inner.emit(BackendEvent::info_toast("Preparing shared Wine prefix..."));` lalu `dolphin_game_launcher::bootstrap_shared_prefix(&shared_prefix_dir, &proton_path).await?;`.
    4. Buat/refresh overlay via `tokio::task::spawn_blocking`: `dolphin_wine_prefix::ensure_game_overlay_prefix(&prefixes_base, &shared_prefix_dir, &inst.id)`.
    5. Jika `tracked_child_exe.is_some()`: jalankan `let _ = dolphin_wine_prefix::ensure_wine_systray_hidden(&overlay_wineprefix);` (di `spawn_blocking` atau langsung pasca overlay).
    6. Bangun `LaunchPlan` dengan `wineprefix: overlay_wineprefix` dan `shader_cache_path: Some(shared_prefix_dir.join("shadercache"))`.

**Langkah Implementasi:**
- [ ] **Langkah 1 (GREEN):** Terapkan perubahan di `state.rs`, `lib.rs`, dan `ops/launch_ops.rs`.
- [ ] **Langkah 2 (Verifikasi):** Jalankan `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test -p dolphin-backend-linux --lib` dan `cargo clippy -p dolphin-backend-linux --lib -- -D warnings` → Expected: PASS (0 gagal, 0 warning).

**Kriteria Selesai:**
- `cargo test -p dolphin-backend-linux --lib` dan `clippy --lib` lulus 100%, tidak ada literal `LaunchPlan` yang patah di `src/`.

---

### Task 4: Prefix Manager Guards & Overlay Cleanup di `runner_prefix_ops.rs` (Wave 2)

**Files (Kepemilikan Eksklusif):**
- Modify: `crates/backend-linux/src/ops/runner_prefix_ops.rs`

**Kontrak Interface:**
- Mengonsumsi: `dolphin_wine_prefix::{OVERLAYS_DIR_NAME, remove_all_overlay_prefixes, remove_game_overlay_prefix}` (Task 1).
- Menghasilkan:
  - `delete_prefix_impl`: menolak `prefix_name.eq_ignore_ascii_case(OVERLAYS_DIR_NAME)` dengan `BackendError::Validation(format!("Invalid prefix name '{prefix_name}'"))`; setelah `SHARED` (`prefix_name.eq_ignore_ascii_case("shared")`) berhasil dihapus, panggil `dolphin_wine_prefix::remove_all_overlay_prefixes(&prefixes_root)?`.
  - `delete_game_data_in_prefix_impl`: menolak `prefix_name.eq_ignore_ascii_case(OVERLAYS_DIR_NAME)` dengan `BackendError::Validation`; saat `prefix_name.eq_ignore_ascii_case("shared")`, panggil `let removed_overlay = dolphin_wine_prefix::remove_game_overlay_prefix(&prefixes_root, &install_id)?;` dan gabungkan `removed_any = removed_any || removed_overlay`.

**Langkah Implementasi:**
- [ ] **Langkah 1 (GREEN):** Terapkan validasi dan cleanup overlay pada `delete_prefix_impl` dan `delete_game_data_in_prefix_impl` di `crates/backend-linux/src/ops/runner_prefix_ops.rs`.
- [ ] **Langkah 2 (Verifikasi):** Jalankan `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test -p dolphin-backend-linux --lib` dan `cargo clippy -p dolphin-backend-linux --lib -- -D warnings` → Expected: PASS (0 warning).

**Kriteria Selesai:**
- Kedua endpoint Prefix Manager menolak `"overlays"` dan membersihkan overlay terkait secara *symlink-safe* dengan status `removed_any` yang akurat.

---

### Task 5: Symlink-Safe Overlay Cleanup saat Uninstall di `library_ops.rs` (Wave 2)

**Files (Kepemilikan Eksklusif):**
- Modify: `crates/backend-linux/src/ops/library_ops.rs`

**Kontrak Interface:**
- Mengonsumsi: `dolphin_wine_prefix::remove_game_overlay_prefix` (Task 1).
- Menghasilkan:
  - Di `remove_install_impl`: selalu panggil `let _ = dolphin_wine_prefix::remove_game_overlay_prefix(&default_prefix_dir, &target.id);` (tanpa syarat `effective_opts.delete_prefix_data`, agar tidak meninggalkan direktori overlay yatim per-`install_id`), sementara `remove_game_data_in_prefix(&shared_prefix, &target.game_id)` tetap di-guard oleh `if effective_opts.delete_prefix_data`.

**Langkah Implementasi:**
- [ ] **Langkah 1 (GREEN):** Tambahkan pemanggilan `remove_game_overlay_prefix` pada `remove_install_impl` di `crates/backend-linux/src/ops/library_ops.rs`.
- [ ] **Langkah 2 (Verifikasi):** Jalankan `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test -p dolphin-backend-linux --lib` dan `cargo clippy -p dolphin-backend-linux --lib -- -D warnings` → Expected: PASS (0 warning).

**Kriteria Selesai:**
- `remove_install_impl` membersihkan direktori overlay per-`install_id` tanpa menyentuh `SHARED/pfx/drive_c`.

---

### Task 6: Penyesuaian Regresi E2E & E2E Overlay Lifecycle + Verifikasi Penuh Workspace (Wave 3)

**Files (Kepemilikan Eksklusif):**
- Modify: `crates/backend-linux/tests/linux_backend_e2e.rs`
- Modify: `crates/backend-linux/tests/proton_updater_e2e.rs`
- Modify: `crates/backend-linux/tests/launch_engine.rs`

**Langkah Implementasi (TDD):**
- [ ] **Langkah 1 (Sesuaikan 2 Tes E2E Eksisting):**
  - `crates/backend-linux/tests/linux_backend_e2e.rs`: pada `test_e2e_launch_game_with_native_dolphin_proton`, pre-seed `prefixes/SHARED/pfx` (`drive_c`, `system.reg`, `user.reg`, `userdef.reg`, `.dolphin-proton-version` sesuai versi mock proton) sehingga mock `proton` tetap mencatat tepat 1 peluncuran game, dan perbarui/verifikasi bahwa `WINEPREFIX` menunjuk ke `prefixes/overlays/<id>/pfx` serta `STEAM_COMPAT_SHADER_PATH` menunjuk ke bawah `prefixes/SHARED/shadercache/` (bukan `overlays/`).
  - `crates/backend-linux/tests/proton_updater_e2e.rs`: pada test launch dengan mock `proton` (`sleep 1`), pre-seed `prefixes/SHARED/pfx` (`drive_c`, `*.reg`, `.dolphin-proton-version`) agar guard updater saat game berjalan lulus tanpa terhalang mock bootstrap.
- [ ] **Langkah 2 (Tambah E2E Overlay Lifecycle di `crates/backend-linux/tests/launch_engine.rs`):**
  Tambah test `persistent_symlink_overlay_bootstrap_concurrent_launch_and_cleanup`:
  - Siapkan mock `Dolphin-Proton` yang pada argumen `cmd /c exit` membuat `SHARED/pfx/{drive_c,system.reg,user.reg,userdef.reg}` dan menghitung jumlah panggilan bootstrap ke file counter, dan pada argumen game mencatat `WINEPREFIX` & `STEAM_COMPAT_SHADER_PATH` lalu `sleep 30`.
  - Luncurkan 2 game (`hsr` & `wuwa`) secara konkuren saat `SHARED` masih kosong (`tokio::join!`) → verifikasi bootstrap hanya berjalan **1x** (`counter == 1`), keduanya `Running`, `WINEPREFIX` berbeda (`overlays/hsr/pfx` vs `overlays/wuwa/pfx`), keduanya memiliki symlink `drive_c -> .../SHARED/pfx/drive_c`, dan `STEAM_COMPAT_SHADER_PATH` keduanya di bawah `SHARED/shadercache/<slug>` (bukan `overlays/`).
  - End Session `hsr` → verifikasi `hsr` = `Idle`, `wuwa` tetap `Running` & PID OS hidup.
  - End Session `wuwa` → semua `Idle`.
  - Verifikasi `delete_prefix("overlays")` & `delete_game_data_in_prefix("overlays", "hsr")` ditolak (`Validation`).
  - Verifikasi `delete_game_data_in_prefix("SHARED", "hsr")` menghapus `overlays/hsr` sementara sentinel di `SHARED/pfx/drive_c` & `overlays/wuwa` tetap utuh.
  - Verifikasi `remove_install("wuwa", ...)` menghapus `overlays/wuwa` tanpa menyentuh `SHARED/pfx/drive_c`.
  - Buat ulang overlay dummy lalu panggil `delete_prefix("SHARED")` → verifikasi `SHARED` dan `overlays/` terhapus bersih.
- [ ] **Langkah 3 (Verifikasi Penuh Workspace):**
  - `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test --workspace` → PASS 100%.
  - `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo clippy --workspace --all-targets -- -D warnings` → PASS (0 warning).

**Kriteria Selesai:**
- Seluruh test workspace dan `clippy --workspace --all-targets -- -D warnings` lulus 100% tanpa warning.
