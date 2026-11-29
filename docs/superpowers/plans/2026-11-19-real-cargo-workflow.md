# Real Cargo Workflow, Debug Hot Reload, and Mock Removal Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Menghapus seluruh kode simulasi *mock* dan skrip `./dev.sh`, mengganti workflow pengembangan ke `cargo run` dan `cargo fresh` dengan supervisor *hot reload* berbasis `notify`, serta menjaga struktur test idiomatik Rust (`#[cfg(test)]` di `src/` dan modular di `tests/` per crate).

**Architecture:** Penghapusan *mock* dilakukan bertahap dari atas pohon dependensi ke bawah (`frontend/ui_shell/tests` → `frontend/app` & `SessionState` → `backend/mock` & `shared/domain`) sehingga setiap task tetap terkompilasi dan lulus verifikasi tes secara mandiri. Modul `fresh.rs` mengelola reset direktori XDG/UMU sekali sebelum start tanpa menyentuh folder game, dan modul `watch.rs` (`#[cfg(debug_assertions)]`) memakai crate `notify` untuk memantau perubahan file sumber/aset, menjaga proses anak tetap berjalan jika editan gagal dikompilasi, dan me-restart binary debug saat build sukses.

**Tech Stack:** Rust (Edition 2024), Cargo, GPUI (`gpui-ce 0.3.0`), `notify 8.2.2`, `async-channel`, `dolphin-domain`, `dolphin-backend-api`, `dolphin-backend-linux`, `dolphin-ui-shell`, `dolphin-launcher`.

**Spec:** `docs/superpowers/specs/2026-11-19-real-cargo-workflow-and-central-tests-design.md`

## Global Constraints

- **Test idiomatik per crate:** Unit test internal (`#[cfg(test)]`) tetap di `src/` dan integration test tetap di `tests/` masing-masing crate (`shared/domain/tests`, `backend/linux/tests`, `frontend/ui_kit/tests`, `frontend/ui_shell/tests`, `frontend/app/tests`).
- **Keamanan data game saat `--fresh`:** `reset_launcher_state` hanya boleh menghapus `$XDG_CONFIG_HOME/dolphin-launcher`, `$XDG_DATA_HOME/dolphin-launcher/{runners,prefixes,runtime,active-session.json}`, `$XDG_DATA_HOME/umu/{steamrt3,steamrt4}`, `$XDG_CACHE_HOME/dolphin-launcher`, dan `$XDG_STATE_HOME/dolphin-launcher` (tidak menyentuh folder instalasi game user).
- **Supervisor hanya di debug:** `watch` hanya aktif di `#[cfg(debug_assertions)]`, nonaktif jika `--no-watch`, `DOLPHIN_NO_WATCH=1`, `--help`/`-h`, atau jika root workspace (`Cargo.toml` + `frontend/app/Cargo.toml`) tidak ditemukan.
- **Standar audit token UI (`cli_and_startup.rs`):** Tidak boleh ada pemanggilan `hsla(`, `rgb(`, `rgba(`, atau `px(` berdiri sendiri di file `frontend/app/src/*.rs`.
- **Ketergantungan test jaringan E2E tetap:** HTTP test server lokal (`start_mock_server`) di `backend/linux/tests/` tidak disentuh.

## Review Focus

1. **Reset `--fresh` hanya berjalan sekali saat start awal, bukan saat auto-restart hot reload:** Jika `--fresh` ikut diteruskan ke argumen proses anak setelah rebuild, setiap penyimpanan file akan menghapus prefix/runner/config lagi. Task 2 dan Task 3 memastikan supervisor menjalankan reset sekali di awal lalu melepas `--fresh` serta menyisipkan `--no-watch` + `DOLPHIN_NO_WATCH=1` pada child args, dengan unit test khusus di `cli.rs` & `watch.rs`.
2. **Editan sementara yang gagal compile tidak membunuh jendela aktif, dan perubahan susulan di tengah compile tetap diproses:** Bila user menyimpan kode yang belum selesai sehingga `cargo build -p dolphin-launcher` gagal, proses anak yang sedang berjalan harus tetap dibiarkan hidup sampai editan berikutnya valid; jika event file datang lagi selama `cargo build` berlangsung, flag `pending_rebuild` memicu satu siklus rebuild lagi agar perubahan terakhir tidak tertinggal.
3. **File sementara editor dan artefak build/test tidak memicu rebuild loop:** File `.swp`, `.tmp`, akhiran `~`, dotfile temporer (`.#*`), serta path di bawah `target/`, `.git/`, atau `*/tests/` harus disaring oleh `is_watched_path`, sedangkan perubahan `.rs`, `.toml`, `.svg`, `.webp`, `.ttf`, `.png`, `.jpg` di `frontend/`, `backend/`, `shared/`, `assets/`, dan root `Cargo.toml` lolos filter setelah trailing debounce ~350ms.
4. **Penutupan normal jendela aplikasi oleh user vs restart oleh supervisor:** Ketika user menutup jendela UI sementara tidak ada rebuild aktif, supervisor harus ikut berhenti meneruskan exit code anak; sebaliknya ketika supervisor sengaja menghentikan child untuk me-restart binary baru, supervisor tidak boleh ikut keluar.
5. **Pengujian `reset_launcher_state` dan fallback CLI legacy tidak merusak lingkungan user:** Test `--fresh` wajib lewat `reset_launcher_state_for_dirs` memakai `tempfile::tempdir()` agar tidak pernah menyentuh `$HOME` nyata, dan parser CLI harus menolak flag warisan `--mock-preset` serta `--real` dengan error jelas.

---

### Task 1: Ganti `MockBackend` di `frontend/ui_shell/tests/` dengan `common::StubBackend`

**Files:**
- Create: `frontend/ui_shell/tests/common/mod.rs`
- Modify: `frontend/ui_shell/Cargo.toml:17-19`
- Modify: `frontend/ui_shell/tests/popups_validation.rs:170-174,257-261`
- Modify: `frontend/ui_shell/tests/island_panels.rs:11-14,59-61,228-230,312-314`
- Modify: `frontend/ui_shell/tests/reactive_gpui.rs:17-20,171-173`
- Modify: `frontend/ui_shell/tests/notification_island.rs:15-18,104,198,382,501,619,829-834,996-1001,1131,1234-1239`
- Modify: `frontend/ui_shell/tests/logger_and_profile.rs:28,57,76,119,220`

**Interfaces:**
- Produces: `common::StubBackend` (`frontend/ui_shell/tests/common/mod.rs`) mengimplementasikan `dolphin_backend_api::LauncherBackend` dengan:
  - `pub fn new() -> Self` dan `impl Default for StubBackend`
  - `bootstrap()` mengembalikan `BootstrapSnapshot` berisi minimal 2 `InstallCard` (`genshin` & `hsr`), `active_install_id: Some("genshin")`, 2 `RunnerGroup` (`Proton-GE` memuat versi `"Proton-GE-9-20"` sebagai grup 0, dan `"Proton-CachyOS"` sebagai grup 1), `catalog` dari `builtin_catalog_entries()`, serta `GlobalSettings::default()`.
  - `queue_command(QueueCommand::RemoveCompleted(job_id))` mengembalikan `Err(BackendError::NotFound(format!("Completed job '{job_id}' not found")))` jika `job_id` tidak ada.
  - `queue_command(QueueCommand::ClearCompleted)` mengirim event `BackendEvent::QueueUpdated(QueueSnapshot::default())` ke subscriber.
  - `open_external(...)` mengembalikan `Ok(())` tanpa mengirim `BackendEvent::Toast`.
  - Seluruh method mutasi lain mengembalikan `Ok(...)` / snapshot default secara sinkron dalam `Box::pin(async move { ... })` tanpa background ticker thread maupun simulasi progres.

- [ ] **Step 1: Buat `frontend/ui_shell/tests/common/mod.rs` berisi `StubBackend`**

Konstruksi `InstallCard` langsung via literal struct (`id`, `game_id`, `display_name`, `icon_path`, `background_video_path`, `installed_version`, `latest_version`, `sort_order`) sehingga `frontend/ui_shell/Cargo.toml` tidak perlu menambah feature tambahan apa pun. Implementasikan `StubBackend` minimal trait `LauncherBackend` memakai `async_channel::unbounded` untuk broadcast `BackendEvent` (tanpa thread ticker simulasi).

- [ ] **Step 2: Ganti `MockBackend` ke `common::StubBackend` pada 4 test GPUI dan perbarui label log di `logger_and_profile.rs`**

Pada `popups_validation.rs`, `island_panels.rs`, `reactive_gpui.rs`, dan `notification_island.rs`, tambahkan `mod common;`, hapus `use dolphin_backend_mock::MockBackend;` dan import `MockScenarioPreset`, lalu ganti `Arc::new(MockBackend::new(MockScenarioPreset::PopulatedIdle))` menjadi `Arc::new(common::StubBackend::new())`.
Pada `notification_island.rs` dan `logger_and_profile.rs`, ubah string label `"MockBackend"` pada `SessionFileLogger::init` / `init_with_limits` dan assertion `"Backend: MockBackend"` menjadi `"LinuxBackend"`.

- [ ] **Step 3: Hapus `dolphin-backend-mock` dari `frontend/ui_shell/Cargo.toml`**

Hapus baris `dolphin-backend-mock = { workspace = true }` di bagian `[dev-dependencies]` pada `frontend/ui_shell/Cargo.toml:19`.

- [ ] **Step 4: Jalankan seluruh test `dolphin-ui-shell` untuk verifikasi**

Run: `cargo test -p dolphin-ui-shell`
Expected: seluruh integration test (`background_stage`, `home_overlays_format`, `island_panels`, `logger_and_profile`, `navigation_and_lru`, `notification_island`, `pages_state`, `popups_validation`, `reactive_gpui`, `sidebar_reorder_state`, `store_and_assets`) terkompilasi dan `PASS` dengan `0 failed` tanpa `warning`.

- [ ] **Step 5: Commit**

```bash
git add frontend/ui_shell/Cargo.toml frontend/ui_shell/tests/
git commit -m "test(ui-shell): replace MockBackend with lightweight StubBackend"
```

---

### Task 2: Hapus `dev-mock` & `active_preset`, tambah `fresh.rs` dan CLI `--fresh` / `--no-watch` di `frontend/app`

**Files:**
- Create: `frontend/app/src/fresh.rs`
- Modify: `frontend/ui_shell/src/state/session.rs:7-10,49,70,253-256`
- Modify: `frontend/app/Cargo.toml:1-30`
- Modify: `frontend/app/src/cli.rs:1-149`
- Modify: `frontend/app/src/lib.rs:1-244`
- Modify: `frontend/app/src/main.rs:1-401`
- Modify: `frontend/app/tests/cli_and_startup.rs:1-447`

**Interfaces:**
- Consumes: `SessionState` (`frontend/ui_shell/src/state/session.rs`), `CliArgs` / `CliCommand` (`frontend/app/src/cli.rs`).
- Produces:
  - `frontend/app/src/fresh.rs`:
    - `pub fn reset_launcher_state() -> std::io::Result<()>`
    - `pub fn reset_launcher_state_for_dirs(config_home: Option<&Path>, data_home: Option<&Path>, cache_home: Option<&Path>, state_home: Option<&Path>, home_dir: Option<&Path>) -> std::io::Result<()>`
  - `frontend/app/src/cli.rs`:
    - `pub struct CliArgs { pub install_id: Option<String>, pub fresh: bool, pub no_watch: bool }`
    - `pub enum CliCommand { Run(CliArgs), Help }`
    - `parse_cli_command`, `parse_cli_args`, `resolve_initial_install_focus`, `usage_text` (tanpa `mock_preset`, `parse_mock_preset`, `next_mock_preset`, maupun `--real`).
  - `frontend/app/src/lib.rs`:
    - `pub fn hydrate_session_state(session: &mut SessionState, snapshot: &BootstrapSnapshot)`
    - `pub fn hydrate_store_states(snapshot: &BootstrapSnapshot, catalog: Vec<GameEntry>, install_settings: HashMap<InstallId, InstallSettings>, library: &mut LibraryState, queue: &mut QueueState, runners: &mut RunnersState, session: &mut SessionState)`
    - `pub fn hydrate_stores_from_snapshot<C: AppContext>(snapshot: &BootstrapSnapshot, catalog: Vec<GameEntry>, install_settings: HashMap<InstallId, InstallSettings>, library: &Entity<LibraryEntity>, queue: &Entity<QueueUiEntity>, runners: &Entity<RunnersEntity>, session: &Entity<SessionEntity>, cx: &mut C)`

- [ ] **Step 1: Tulis unit test untuk `fresh.rs` dan perbarui test CLI di `frontend/app/tests/cli_and_startup.rs` (TDD)**

Tambahkan skenario uji di `frontend/app/tests/cli_and_startup.rs`:
```rust
#[test]
fn cli_args_parse_defaults_fresh_no_watch_and_reject_legacy_mock_flags() {
    let defaults = parse_cli_args(["dolphin-launcher".to_string()]).unwrap();
    assert_eq!(
        defaults,
        CliArgs {
            install_id: None,
            fresh: false,
            no_watch: false,
        }
    );

    let parsed = parse_cli_args([
        "dolphin-launcher".into(),
        "--fresh".into(),
        "--no-watch".into(),
        "--install=hsr".into(),
    ])
    .unwrap();
    assert!(parsed.fresh);
    assert!(parsed.no_watch);
    assert_eq!(parsed.install_id.as_deref(), Some("hsr"));

    for legacy in ["--mock-preset", "--real"] {
        assert!(
            parse_cli_args(["dolphin-launcher".into(), legacy.into()]).is_err(),
            "legacy flag {legacy} must be rejected"
        );
    }
}
```
Pada `cli_and_startup.rs`, hapus import/test `next_mock_preset`, `MockScenarioPreset`, `mock_preset_cycle_visits_all_five_variants`, ubah panggilan `hydrate_store_states` di baris 348 agar tanpa argumen preset, hapus assertion `session.active_preset` di baris 377, dan ubah label `"MockBackend"` di baris 418/432 menjadi `"LinuxBackend"`.

- [ ] **Step 2: Verifikasi test baru gagal sebelum implementasi**

Run: `cargo test -p dolphin-launcher --test cli_and_startup`
Expected: FAIL compile karena `CliArgs` masih memiliki `mock_preset` dan belum ada `fresh` / `no_watch`.

- [ ] **Step 3: Implementasikan `frontend/app/src/fresh.rs` beserta unit test-nya**

Tambahkan `tempfile = { workspace = true }` ke `[dev-dependencies]` di `frontend/app/Cargo.toml` (dan hapus `[features] dev-mock` serta dependency opsional `dolphin-backend-mock`).
Di `frontend/app/src/fresh.rs`:
- `launcher_state_paths(...) -> Vec<PathBuf>` membangun jalur target persis seperti `dev.sh --fresh`:
  - `config_home` (atau `home/.config`) -> `dolphin-launcher`
  - `data_home` (atau `home/.local/share`) -> `dolphin-launcher/{runners, prefixes, runtime, active-session.json}` dan `umu/{steamrt3, steamrt4}`
  - `cache_home` (atau `home/.cache`) -> `dolphin-launcher`
  - `state_home` (atau `home/.local/state`) -> `dolphin-launcher`
- `remove_path_if_exists(path)` memakai `fs::remove_dir_all` untuk direktori dan `fs::remove_file` untuk berkas/symlink (mengabaikan `ErrorKind::NotFound`).
- Sertakan `#[cfg(test)] mod tests` di `fresh.rs` dengan test `reset_launcher_state_clears_xdg_and_umu_targets_without_touching_game_dirs` memakai `tempfile::tempdir()` (memastikan `games/WutheringWaves/game.exe` di luar subdir state tidak tersentuh, sedangkan config/runners/prefixes/steamrt3/cache/state terhapus).

- [ ] **Step 4: Hapus `active_preset` di `SessionState`, lalu perbarui `cli.rs`, `lib.rs`, dan `main.rs`**

1. `frontend/ui_shell/src/state/session.rs`: hapus import `MockScenarioPreset`, field `pub active_preset: MockScenarioPreset`, nilai defaultnya di `Default`, dan method `set_preset`.
2. `frontend/app/src/cli.rs`: hapus `MockScenarioPreset`, `mock_preset`, `parse_mock_preset`, `next_mock_preset`, dan branch `"--real"`; tambah `fresh: bool` dan `no_watch: bool`; perbarui `HELP_TEXT` mencantumkan `--install <ID>`, `--fresh`, `--no-watch`, `-h, --help`.
3. `frontend/app/src/lib.rs`: export `pub mod fresh;`, hapus parameter `preset: MockScenarioPreset` dari `hydrate_session_state`, `hydrate_store_states`, `hydrate_stores_from_snapshot`, serta pembacaan `active_preset` di `spawn_bootstrap_sync`.
4. `frontend/app/src/main.rs`:
   - Hapus `LaunchBackendMode`, `parse_cli_mode`, blok `#[cfg(feature = "dev-mock")]`, `MockBackend`, `next_mock_preset`, dan shortcut `Ctrl+Shift+B`.
   - Parse langsung via `parse_cli_command(raw_args)`.
   - Bila `cli.fresh` bernilai `true`, panggil `dolphin_app::fresh::reset_launcher_state()` (cetak warning ke stderr bila gagal lalu lanjut atau exit; cetak pesan ringkas sukses bila berhasil) sebelum `LinuxBackend::new()`.
   - Jalankan `LinuxBackend::new()` dengan label `"LinuxBackend"`.
   - Perbarui unit test di `main.rs` (ganti test `parse_cli_mode_*` dengan test parsing/validasi di `cli.rs` atau verifikasi integrasi argumen di `main.rs`).

- [ ] **Step 5: Jalankan test dan pastikan lulus**

Run: `cargo test -p dolphin-ui-shell -p dolphin-launcher`
Expected: seluruh unit test `fresh::tests`, unit test `main.rs`, dan integration test `cli_and_startup`, `startup_profile`, serta `dolphin-ui-shell` `PASS` dengan `0 failed`.

- [ ] **Step 6: Commit**

```bash
git add frontend/ui_shell/src/state/session.rs frontend/app/
git commit -m "feat(app): remove dev-mock mode and add native --fresh state reset"
```

---

### Task 3: Tambah supervisor *hot reload* berbasis `notify`, buat `.cargo/config.toml`, hapus `dev.sh`, dan perbarui `README.md`

**Files:**
- Create: `.cargo/config.toml`
- Create: `frontend/app/src/watch.rs`
- Modify: `Cargo.toml:18-47`
- Modify: `frontend/app/Cargo.toml:11-28`
- Modify: `frontend/app/src/lib.rs:1-5`
- Modify: `frontend/app/src/main.rs:20-56`
- Delete: `dev.sh`
- Modify: `README.md:59-103`

**Interfaces:**
- Consumes: `dolphin_app::cli::CliArgs`, `dolphin_app::fresh::reset_launcher_state`.
- Produces:
  - `.cargo/config.toml`:
    ```toml
    [alias]
    fresh = "run -- --fresh"
    ```
  - `frontend/app/src/watch.rs` (seluruh supervisor eksekusi dapat dibungkus `#[cfg(debug_assertions)]`, sementara helper murni `is_watched_path`, `build_child_args`, `should_enter_watch_mode` tetap dapat diuji di `#[cfg(test)]`):
    - `pub fn is_watched_path(root: &Path, path: &Path) -> bool`
    - `pub fn build_child_args(raw_args: &[String]) -> Vec<String>` (menyaring argumen program `args[0]`, membuang `--fresh`, mempertahankan `--install ...`, menambahkan `--no-watch`)
    - `pub fn should_enter_watch_mode(debug_build: bool, cli: &CliArgs, no_watch_env: Option<&str>, workspace_root: Option<&Path>) -> bool`
    - `#[cfg(debug_assertions)] pub fn run_watch_supervisor(workspace_root: &Path, child_args: &[String]) -> i32`

- [ ] **Step 1: Tambah crate `notify = "8.2.2"` ke `Cargo.toml` dan `frontend/app/Cargo.toml`, lalu buat `.cargo/config.toml`**

Di root `Cargo.toml` `[workspace.dependencies]`: tambahkan `notify = "8.2.2"`.
Di `frontend/app/Cargo.toml` `[dependencies]`: tambahkan `notify = { workspace = true }`.
Buat `.cargo/config.toml` di root repository dengan isi `[alias]` `fresh = "run -- --fresh"`.

- [ ] **Step 2: Tulis helper & unit test untuk `frontend/app/src/watch.rs` (TDD)**

Buat `frontend/app/src/watch.rs` dimulai dari signature publik (`is_watched_path`, `build_child_args`, `should_enter_watch_mode`, `resolve_workspace_root`) beserta `#[cfg(test)] mod tests`:
```rust
#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn watched_path_filter_accepts_sources_and_rejects_editor_temps_and_tests() {
        let root = Path::new("/repo");
        assert!(is_watched_path(root, Path::new("/repo/frontend/app/src/main.rs")));
        assert!(is_watched_path(root, Path::new("/repo/assets/icons/play.svg")));
        assert!(is_watched_path(root, Path::new("/repo/Cargo.toml")));
        assert!(!is_watched_path(root, Path::new("/repo/target/debug/dolphin-launcher")));
        assert!(!is_watched_path(root, Path::new("/repo/frontend/app/src/.main.rs.swp")));
        assert!(!is_watched_path(root, Path::new("/repo/frontend/app/src/main.rs~")));
        assert!(!is_watched_path(root, Path::new("/repo/frontend/ui_shell/tests/reactive_gpui.rs")));
        assert!(!is_watched_path(root, Path::new("/repo/README.md")));
    }

    #[test]
    fn child_args_strip_fresh_preserve_install_and_append_no_watch() {
        let args = vec![
            "dolphin-launcher".to_string(),
            "--fresh".to_string(),
            "--install=hsr".to_string(),
        ];
        assert_eq!(
            build_child_args(&args),
            vec!["--install=hsr".to_string(), "--no-watch".to_string()]
        );
    }

    #[test]
    fn watch_mode_respects_debug_flag_env_and_workspace_presence() {
        let root = Path::new("/repo");
        let base = CliArgs::default();
        assert!(should_enter_watch_mode(true, &base, None, Some(root)));
        assert!(!should_enter_watch_mode(false, &base, None, Some(root)));
        assert!(!should_enter_watch_mode(true, &base, Some("1"), Some(root)));
        assert!(!should_enter_watch_mode(true, &base, None, None));

        let no_watch = CliArgs { no_watch: true, ..Default::default() };
        assert!(!should_enter_watch_mode(true, &no_watch, None, Some(root)));
    }
}
```
Run: `cargo test -p dolphin-launcher --lib watch`
Expected: FAIL karena implementasi fungsi masih stub / `todo!()`.

- [ ] **Step 3: Implementasikan filter, arg builder, dan `run_watch_supervisor` berbasis `notify` di `watch.rs` serta hubungkan ke `main.rs`**

1. Di `watch.rs`:
   - `resolve_workspace_root()`: cek current working dir atau `option_env!("CARGO_MANIFEST_DIR")` lalu naik `../..` dan pastikan memiliki `Cargo.toml` + `frontend/app/Cargo.toml`.
   - `is_watched_path(root, path)`: strip prefix `root`, abaikan komponen yang diawali `.`, `target`, atau `tests`; terima `Cargo.toml` di root, atau file di bawah `frontend/`, `backend/`, `shared/`, `assets/` dengan nama file tidak berakhir `~`/`.tmp`/`.swp`/`.swx` dan tidak berawalan `.` serta berekstensi dalam `["rs", "toml", "svg", "webp", "ttf", "png", "jpg"]`.
   - `run_watch_supervisor(workspace_root, child_args)`:
     - Buat `mpsc::channel` untuk menerima `notify::Result<notify::Event>`.
     - Inisialisasi `notify::recommended_watcher` ke channel tersebut; watch rekursif pada `frontend`, `backend`, `shared`, `assets`, dan non-rekursif pada `Cargo.toml` (hanya yang `.exists()`).
     - Spawn child initial (`current_exe()` + `child_args` + env `DOLPHIN_NO_WATCH=1`), bungkus `Child` dengan struct `ChildGuard(Option<Child>)` yang memanggil `kill()` + `wait()` di `Drop`.
     - Loop utama dengan timeout poll ~150ms:
       - Cek `child.try_wait()`: bila anak keluar sendiri ketika tidak ada rebuild, keluar dengan `status.code().unwrap_or(0)`.
       - Cek event `notify` relevan (`Create`, `Modify`, `Remove`, dan `is_watched_path`): terapkan trailing debounce ~350ms agar multi-save editor selesai lebih dulu.
       - Saat timer debounce terlampaui: jalankan `cargo build -p dolphin-launcher` (loop `while rebuild_requested`):
         - Selama `cargo build` (pakai spawn + loop `try_wait` singkat), tetap baca channel `notify` — jika muncul event relevan baru lagi saat build berjalan, set `pending_rebuild = true`.
         - Bila `cargo build` sukses: `kill_and_wait(&mut child_guard)` lalu spawn `current_exe()` baru (`DOLPHIN_NO_WATCH=1`) dengan `child_args`.
         - Bila `cargo build` gagal: cetak `[watch] Build gagal; mempertahankan aplikasi berjalan sampai perubahan berikutnya...` ke `stderr`, biarkan `child_guard` tetap hidup.
         - Ulangi loop jika `pending_rebuild` bernilai `true`.
2. Di `frontend/app/src/lib.rs`: tambahkan `pub mod watch;`.
3. Di `frontend/app/src/main.rs`:
   - Sebelum membuka window GPUI, cek `cli.fresh`: panggil `reset_launcher_state()` sekali bila `true`.
   - Di bawah `#[cfg(debug_assertions)]`: jika `should_enter_watch_mode(true, &cli, std::env::var("DOLPHIN_NO_WATCH").ok().as_deref(), watch::resolve_workspace_root().as_deref())`, jalankan `std::process::exit(watch::run_watch_supervisor(&ws_root, &watch::build_child_args(&raw_args)))`.

- [ ] **Step 4: Hapus `./dev.sh` dan perbarui `README.md`**

- Hapus file `dev.sh`.
- Di `README.md` (sekitar baris 59-103): hapus seluruh referensi `./dev.sh`, `--mock-preset`, `--features dev-mock`, dan `--real`; dokumentasikan `cargo run` (mode Linux nyata sekaligus *hot reload* debug), `cargo fresh` (reset state launcher ke Setup Screen + *hot reload*, alias dari `cargo run -- --fresh`), opsi `--no-watch`, dan `cargo test --workspace`.

- [ ] **Step 5: Jalankan unit test & clippy untuk verifikasi Task 3**

Run: `cargo test -p dolphin-launcher && cargo clippy -p dolphin-launcher --all-targets -- -D warnings`
Expected: semua unit test (`watch::tests`, `fresh::tests`, `main.rs`) dan `cli_and_startup`, `startup_profile` `PASS` dengan `0 failed` dan tanpa warning.

- [ ] **Step 6: Commit**

```bash
git add Cargo.toml Cargo.lock .cargo/config.toml frontend/app/ README.md
git rm dev.sh
git commit -m "feat(app): add notify-based debug hot reload, cargo fresh alias, and remove dev.sh"
```

---

### Task 4: Hapus `backend/mock`, `MockScenarioPreset`, `BackendError::MockFailure`, dan verifikasi bersih seluruh workspace

**Files:**
- Delete: `backend/mock/` (seluruh direktori crate `dolphin-backend-mock`)
- Modify: `Cargo.toml:1-25`
- Modify: `shared/domain/src/events.rs:93-128`
- Modify: `shared/domain/tests/domain_models.rs:1-60`

**Interfaces:**
- Menghapus simbol warisan dari `dolphin_domain`: `MockScenarioPreset`, `BackendError::MockFailure(String)`.
- Menghapus crate workspace `dolphin-backend-mock`.

- [ ] **Step 1: Hapus direktori `backend/mock/` dan keluarkan dari root `Cargo.toml`**

- Hapus folder `backend/mock/`.
- Di root `Cargo.toml`: hapus `"backend/mock"` dari `[workspace.members]` dan `dolphin-backend-mock = { path = "backend/mock" }` dari `[workspace.dependencies]`.

- [ ] **Step 2: Hapus `MockScenarioPreset` dan `BackendError::MockFailure` dari `shared/domain`**

- Di `shared/domain/src/events.rs`: hapus enum `MockScenarioPreset` (baris 93-102), hapus varian `MockFailure(String),` (baris 109), dan hapus arm `Self::MockFailure(msg) => ...` (baris 120).
- Di `shared/domain/tests/domain_models.rs`: hapus `MockScenarioPreset` dari import (baris 4), serta hapus assertion `err_mock` / `BackendError::MockFailure` (baris 50-51) dan `MockScenarioPreset::default()` (baris 55).

- [ ] **Step 3: Audit grep tidak ada sisa referensi mock atau `dev.sh` di kode/konfigurasi**

Run: `rg -n 'MockBackend|dolphin-backend-mock|dolphin_backend_mock|MockScenarioPreset|MockFailure|dev-mock|--mock-preset|dev\.sh' Cargo.toml shared backend frontend README.md AGENTS.md .cargo`
Expected: tidak ada match (exit code 1 / output kosong).

- [ ] **Step 4: Jalankan verifikasi final penuh (`clippy`, `test`, `Cargo.lock` sync, CLI smoke check)**

Run:
```bash
cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace && cargo run -- --help && cargo fresh --help
```
(Catatan: alias `fresh = "run -- --fresh"` meneruskan argumen tambahan setelah `--`, sehingga `cargo fresh --help` diekspansikan Cargo menjadi `cargo run -- --fresh --help` yang langsung menampilkan bantuan CLI tanpa menjalankan loop watcher).
Expected:
- `cargo clippy --workspace --all-targets -- -D warnings` → exit code 0 tanpa warning.
- `cargo test --workspace` → seluruh test di semua crate `PASS`, `0 failed`.
- `cargo run -- --help` → mencetak usage terbaru dengan `--fresh` dan `--no-watch`, exit code 0.

- [ ] **Step 5: Commit**

```bash
git add -A
git commit -m "chore: remove backend/mock and MockScenarioPreset legacy code"
```
