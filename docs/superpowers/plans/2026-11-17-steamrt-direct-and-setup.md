# Penghapusan `umu-run`, Manajemen Steam Runtime, Hapus Prefix, dan Setup Screen Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Menghapus ketergantungan `umu-run`, menjalankan game langsung via Steam Runtime (`_v2-entry-point`) + Proton, menyediakan manajemen Steam Runtime & Hapus Prefix di Settings Dynamic Island dengan validasi pra-launch, serta melengkapi `SetupScreen` dengan kustomisasi direktori install/prefix, toggle Shared Prefix (default aktif), dan tooltip `(i)`.

**Architecture:** Domain (`backend/core`) & API (`backend/api`) mendefinisikan `SteamRuntimeId`, `SteamRuntimeInfo`, `PrefixEntryInfo`, dan command manajemen runtime/prefix. Backend Linux (`backend/linux`) mengganti `RuntimeManager` menjadi downloader `steamrt3`/`steamrt4` langsung dari Valve repo dan mengubah `launcher.rs` untuk memanggil `_v2-entry-point --verb=waitforexitandrun -- <proton> waitforexitandrun` dengan validasi ketat pra-launch. Frontend (`frontend/ui_shell`) memperbarui `SettingsPanel` di Dynamic Island serta `SetupScreen`.

**Tech Stack:** Rust, Tokio, `gpui-ce`, `dolphin_domain`, `dolphin_backend_api`, `dolphin_backend_linux`, `dolphin_backend_mock`, `dolphin_ui_kit`, `dolphin_ui_shell`.

**Spec:** [docs/superpowers/specs/2026-11-17-steamrt-direct-and-setup-design.md](file:///home/budicuy/Dokumen/PROJEK/dolphin-launcher/docs/superpowers/specs/2026-11-17-steamrt-direct-and-setup-design.md)

## Global Constraints
- Zero literal colors/radii/fonts outside `DesignTokens` (`cx.tokens()`).
- Semua perintah `cargo`/`git` dibungkus `timeout <detik>`.
- Jaga agar seluruh test di `dolphin-domain`, `dolphin-backend-linux`, `dolphin-backend-mock`, `dolphin-ui-kit`, `dolphin-ui-shell`, dan `dolphin-launcher` tetap lulus + `cargo clippy --workspace --all-targets --all-features -- -D warnings` bersih.

## Review Focus
- Validasi pra-launch ketika `_v2-entry-point` tidak ada atau tidak executable: wajib gagal cepat dengan pesan error yang jelas tanpa memodifikasi prefix atau masuk ke `Running`.
- Menghapus `shared` prefix atau prefix aktif saat `RunningState != Idle`: wajib ditolak di backend.
- Path traversal pada `delete_prefix(prefix_name)` (mis. `"../"`, `"/etc"`, `""`): wajib ditolak oleh `is_safe_user_subdir_for_removal`.
- `SetupScreen` dengan input kosong atau toggle `use_shared_prefix = false`: harus menggunakan default bawaan bila kosong dan menyimpan pilihan toggle dengan benar.
- Fallback deteksi `steamrt3`/`steamrt4` di `umu_data_dir` bila sudah ada di mesin user agar tidak memaksa unduh ulang tanpa perlu.

---

### Task 1: Domain Types, Backend API, dan Mock Backend Support

**Files:**
- Modify: `backend/core/src/lib.rs` (atau modul tipe domain terkait)
- Modify: `backend/api/src/lib.rs`
- Modify: `backend/mock/src/lib.rs`
- Modify: `backend/mock/src/fixtures.rs`

- [ ] Tambahkan `SteamRuntimeId` (`SteamRt3`, `SteamRt4`), `SteamRuntimeInfo`, `PrefixEntryInfo` di `backend/core`.
- [ ] Tambahkan `steam_runtimes: Vec<SteamRuntimeInfo>` dan `prefixes: Vec<PrefixEntryInfo>` pada `BootstrapSnapshot`, serta `BackendEvent::SteamRuntimesUpdated` dan `BackendEvent::PrefixesUpdated`.
- [ ] Perbarui `CompleteSetupRequest` agar membawa `default_install_dir: Option<String>`, `default_prefix_dir: Option<String>`, dan `use_shared_prefix: Option<bool>`.
- [ ] Tambahkan `install_steam_runtime`, `repair_steam_runtime`, `uninstall_steam_runtime`, dan `delete_prefix` ke trait `LauncherBackend` (`backend/api/src/lib.rs`) dan implementasinya di `MockBackend` (`backend/mock/src/lib.rs`).
- [ ] Verifikasi dengan `timeout 120s cargo test -p dolphin-domain -p dolphin-backend-api -p dolphin-backend-mock`.
- [ ] Commit perubahan Task 1.

---

### Task 2: Hapus `umu-run` dari `RuntimeManager` & Manajemen `steamrt3` / `steamrt4` + Validasi Pra-Launch

**Files:**
- Modify: `backend/linux/src/paths.rs`
- Modify: `backend/linux/src/runtime.rs`
- Modify: `backend/linux/src/launcher.rs`
- Modify: `backend/linux/src/lib.rs`
- Modify: `backend/linux/tests/runtime_bootstrap.rs`
- Modify: `backend/linux/tests/launch_engine.rs`
- Modify: `backend/linux/tests/linux_backend_e2e.rs`

- [ ] Tambah `steamrt_dir()` dan `steamrt_variant_dir(id)` di `paths.rs` (dengan deteksi fallback ke `umu_data_dir/{steamrt3,steamrt4}` bila belum ada di `steamrt_dir()`).
- [ ] Refaktor `runtime.rs`: hapus pengunduhan `umu-run` zipapp & cek `python3`; implementasikan `list_steam_runtimes()`, `install_runtime(id)`, `repair_runtime(id)`, `uninstall_runtime(id)` dengan download tarball `steamrt3` / `steamrt4` + progres `QueueCoordinator`.
- [ ] Refaktor `LaunchPlan` & `spawn_and_track_game` di `launcher.rs`: jalankan `"<_v2-entry-point>" --verb=waitforexitandrun -- "<proton>" waitforexitandrun "<executable>" <args>` dengan env kompatibilitas Proton lengkap (`WINEPREFIX`, `STEAM_COMPAT_DATA_PATH`, `STEAM_COMPAT_INSTALL_PATH`, `STEAM_COMPAT_TOOL_PATHS`, `STEAM_COMPAT_CLIENT_INSTALL_PATH`, `STEAM_COMPAT_SHADER_PATH`, `STEAM_COMPAT_MOUNTS`, `WINEARCH=win64`, `DOLPHIN_SESSION_ID`).
- [ ] Di `LinuxBackend` (`lib.rs`):
  - Implementasikan `install_steam_runtime`, `repair_steam_runtime`, `uninstall_steam_runtime`, dan `delete_prefix` (termasuk guard `RunningState::Idle` + `is_safe_user_subdir_for_removal`).
  - Terapkan validasi pra-launch di `GameAction::Launch` untuk memastikan `_v2-entry-point` ada dan executable.
  - Terapkan `default_install_dir`, `default_prefix_dir`, dan `use_shared_prefix` di `complete_setup`.
- [ ] Perbarui dan tambahkan unit/e2e tests di `runtime_bootstrap.rs`, `launch_engine.rs`, dan `linux_backend_e2e.rs`.
- [ ] Verifikasi dengan `timeout 240s cargo test -p dolphin-backend-linux`.
- [ ] Commit perubahan Task 2.

---

### Task 3: Frontend State, Commands, Dynamic Island Settings (Steam Runtime & Hapus Prefix)

**Files:**
- Modify: `frontend/ui_shell/src/state/session.rs`
- Modify: `frontend/ui_shell/src/state/dispatcher.rs`
- Modify: `frontend/ui_shell/src/state/commands.rs`
- Modify: `frontend/ui_shell/src/views/island_panels/settings_panel.rs`
- Modify: `frontend/ui_shell/src/views/root_shell.rs`
- Modify: `frontend/ui_shell/tests/island_panels.rs`

- [ ] Tambahkan `steam_runtimes` dan `prefixes` ke `SessionStore` & sinkronkan di `bootstrap` + `dispatcher.rs`.
- [ ] Tambahkan command `InstallSteamRuntime`, `RepairSteamRuntime`, `UninstallSteamRuntime`, `DeletePrefix` di `LauncherCommand` & `root_shell.rs`.
- [ ] Di `settings_panel.rs`, tambahkan seksi **Steam Runtime (`steamrt3` / `steamrt4`)** (status, ukuran, tombol Install/Repair/Uninstall) dan **Manajemen Prefix** (daftar prefix, ukuran, status `Shared` / `In Use` / `Orphaned`, tombol Hapus + dialog konfirmasi untuk `shared` / prefix aktif).
- [ ] Tambahkan/perbarui test di `frontend/ui_shell/tests/island_panels.rs`.
- [ ] Verifikasi dengan `timeout 240s cargo test -p dolphin-ui-shell`.
- [ ] Commit perubahan Task 3.

---

### Task 4: Setup Screen Kustomisasi Direktori, Shared Prefix Toggle (Default Aktif), dan Tooltip `(i)`

**Files:**
- Modify: `frontend/ui_shell/src/views/setup_screen.rs`
- Modify: `frontend/ui_shell/src/views/root_shell.rs`
- Modify: `frontend/app/tests/cli_and_startup.rs` (bila perlu update konstruktor `CompleteSetupRequest`)

- [ ] Tambahkan `PathInput` untuk **Direktori Instalasi Game** (default dari `global_settings.default_install_dir` / `games_dir()`) dan **Lokasi Prefix** (default dari `global_settings.default_prefix_dir` / `prefixes_dir()`).
- [ ] Tambahkan `ToggleSwitch` **Shared Prefix** dengan nilai default `checked = true`.
- [ ] Tambahkan badge/ikon `(i)` dengan `TooltipWrapper` di setiap fitur/input pada `SetupScreen` (Proton Runner, Direktori Instalasi, Lokasi Prefix, Shared Prefix).
- [ ] Kirim nilai `default_install_dir`, `default_prefix_dir`, dan `use_shared_prefix` lewat `CompleteSetupRequest` saat `Complete Setup` diklik.
- [ ] Verifikasi seluruh workspace dengan `timeout 240s cargo test --workspace && timeout 180s cargo clippy --workspace --all-targets --all-features -- -D warnings`.
- [ ] Commit perubahan Task 4.
