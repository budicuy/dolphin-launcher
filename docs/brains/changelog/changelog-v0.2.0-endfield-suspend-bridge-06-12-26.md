# Changelog v0.2.0 — Integrasi Peluncuran Arknights: Endfield (Helper `#![no_std]` Internal + `Games.exe`)

- **Versi:** `v0.2.0` (BETA)
- **Tanggal:** 06-12-26
- **Tipe Perubahan:** MINOR
- **Referensi Perencanaan:** `docs/brains/design/2026-12-05-endfield-suspend-bridge-design.md`, `docs/brains/plan/2026-12-05-endfield-suspend-bridge-plan.md`

## Ringkasan

Menambahkan dukungan peluncuran permanen untuk **Arknights: Endfield** (`Endfield.exe`) pada `dolphin-launcher` melalui crate workspace baru `crates/endfield-bridge` (helper Win32 PE `#![no_std]` `#![no_main]` buatan internal ~6 KB yang disematkan via `include_bytes!()`) bersama unduhan dinamis `Games.exe` resmi dari manifest `hgshim.json`. Sinkronisasi runtime berjalan otomatis secara non-fatal saat Install/Update/Verify & Repair dan diverifikasi cepat di background saat klik Play (instan offline bila sudah siap, atau otomatis ekstrak/unduh bila belum ada).

## Detail Perubahan (Keep a Changelog)

### Added (Ditambahkan)
- Menambahkan crate workspace baru `crates/endfield-bridge` (`dolphin-endfield-bridge`) berisi helper Win32 `#![no_std]` `#![no_main]` (`win32/main.rs`, `win32/cmdline.rs`, `win32/kernel32.def` dengan tepat 14 simbol `kernel32.dll`, zero heap, 8-byte aligned `ParentAttrList`, early drop handle sebelum `WaitForSingleObject`, dan RAII `KillOnCloseJob` + `SuspendedParent`), dikompilasi saat build time oleh `build.rs` (`llvm-dlltool` + `rustc --target x86_64-pc-windows-msvc` + `lld-link /NODEFAULTLIB`) tanpa `mingw-w64` dan disematkan via `include_bytes!()`.
- Menambahkan `LinuxDirs::endfield_launcher_dir()` (`<data_dir>/runtime/endfield-launcher`) di `crates/storage/src/paths.rs`.
- Menambahkan modul `crates/game-cdn/src/endfield_launcher.rs` (beserta re-export di `crates/game-cdn/src/lib.rs`) untuk parsing `hgshim.json` (`{raw_url}/Games.exe`), fast-check `< 1 ms` berbasis `.endfield-launcher-version.json`, offline recovery bridge dari RAM, serta streaming atomic `Games.exe` (timeout 15s manifest, 30s connect & per-chunk, early-abort oversize, RAII `PartFileGuard`, `flush()` + `sync_all()` sebelum rename, verifikasi SHA-256 penuh).
- Menambahkan `endfield_runtime_lock`, `endfield_runtime_sources`, dan konstruktor pengujian `with_config_registry_and_endfield_sources` pada `crates/backend-linux`.
- Menambahkan sinkronisasi runtime Endfield non-fatal di `crates/backend-linux/src/ops/download_ops.rs` (`should_sync_endfield_runtime`, `run_endfield_runtime_sync_step`).
- Menambahkan fast-check & auto-prepare background saat klik Play serta peluncuran bridge `--parent`/`--game`/`--` di `crates/backend-linux/src/ops/launch_ops.rs` (`is_endfield_main_exe`, `unix_path_to_wine_z_drive`, `prepare_endfield_launcher_bridge`, `ensure_endfield_runtime_for_launch`).
- Menambahkan suite pengujian unit & E2E di `crates/endfield-bridge/src/lib.rs`, `crates/game-cdn/tests/endfield_launcher.rs`, `crates/backend-linux/src/ops/launch_ops.rs`, dan `crates/backend-linux/tests/endfield_runtime_sync.rs`.

### Changed (Diubah)
- Memperbarui `.github/workflows/release.yml` untuk memasang target Rust `x86_64-pc-windows-msvc` dan paket `llvm` pada CI release Linux.

### Security (Keamanan)
- Menerapkan validasi URL ketat (`validate_runtime_url`) sebelum dan pasca-redirect (`resp.url()`) untuk mencegah redirect `https -> http` non-loopback.
- Mengisolasi argumen kustom user (`launch_args`) sesudah separator `"--"` pada CLI `dolphin-endfield-bridge.exe` serta menolak path relatif, NUL byte, dan non-UTF-8 pada `unix_path_to_wine_z_drive` setelah normalisasi `std::path::absolute` + `dolphin_storage::normalize_path`.

## Lokasi Commit & File Berubah

- **Branch:** `feat/endfield-suspend-bridge`
- **Daftar Commit:**
  - `fdd9494` — docs(brains): simpan dokumen perencanaan endfield-suspend-bridge
  - `85c2a12` — feat(endfield-suspend-bridge): Task 1 - tambah crate dolphin-endfield-bridge no_std Win32 PE
  - `1ef5513` — feat(endfield-suspend-bridge): Task 2 - tambah LinuxDirs::endfield_launcher_dir dan toolchain CI
  - `96ca4d8` — feat(endfield-suspend-bridge): Task 3 - modul endfield_launcher di game-cdn dan integration tests
  - `1ebeac0` — feat(endfield-suspend-bridge): Task 4 - tambah endfield_runtime_lock dan sources pada backend-linux
  - `6ca5801` — feat(endfield-suspend-bridge): Task 5 - sinkronisasi non-fatal runtime Endfield di download_ops
  - `7c63c29` — feat(endfield-suspend-bridge): Task 6 - fast-check auto-prepare dan bridge launch Endfield di launch_ops
  - `881173d` — test(endfield-suspend-bridge): Task 7 - integration tests E2E backend-linux
  - `9c589a8` — fix(endfield-suspend-bridge): perbaikan verifikasi Task 1
  - `838beae` — fix(endfield-suspend-bridge): perbaikan verifikasi Task 3
- **File yang Berubah:**
  - `[M]` `.github/workflows/release.yml`
  - `[M]` `Cargo.lock`
  - `[M]` `Cargo.toml`
  - `[M]` `crates/backend-linux/src/lib.rs`
  - `[M]` `crates/backend-linux/src/ops/download_ops.rs`
  - `[M]` `crates/backend-linux/src/ops/launch_ops.rs`
  - `[M]` `crates/backend-linux/src/state.rs`
  - `[A]` `crates/backend-linux/tests/endfield_runtime_sync.rs`
  - `[A]` `crates/endfield-bridge/Cargo.toml`
  - `[A]` `crates/endfield-bridge/build.rs`
  - `[A]` `crates/endfield-bridge/src/lib.rs`
  - `[A]` `crates/endfield-bridge/win32/cmdline.rs`
  - `[A]` `crates/endfield-bridge/win32/kernel32.def`
  - `[A]` `crates/endfield-bridge/win32/main.rs`
  - `[M]` `crates/game-cdn/Cargo.toml`
  - `[A]` `crates/game-cdn/src/endfield_launcher.rs`
  - `[M]` `crates/game-cdn/src/lib.rs`
  - `[A]` `crates/game-cdn/tests/endfield_launcher.rs`
  - `[M]` `crates/storage/src/paths.rs`
  - `[A]` `docs/brains/design/2026-12-05-endfield-suspend-bridge-design.md`
  - `[A]` `docs/brains/plan/2026-12-05-endfield-suspend-bridge-plan.md`

## Catatan Dampak & Regresi (Untuk systematic-debugging)

- **Area / Fitur Terdampak:** `crates/endfield-bridge`, `crates/storage` (`LinuxDirs`), `crates/game-cdn` (`endfield_launcher`), `crates/backend-linux` (`state`, `download_ops`, `launch_ops`), dan CI `.github/workflows/release.yml`. Tidak mengubah `crates/game-launcher`, `crates/domain`, `ui/`, maupun perilaku peluncuran game non-Endfield.
- **Verifikasi:**
  - Audit Verifier (`Gemini 4 Neon (High)`) `[verified]`: `cargo clippy --workspace --all-targets -- -D warnings` (0 warning), `cargo test -p dolphin-endfield-bridge -p dolphin-storage -p dolphin-game-cdn -p dolphin-backend-linux` (176/176 lulus), `cargo test --workspace --quiet` (lulus penuh), dan `llvm-readobj --coff-imports` mengonfirmasi PE x86-64 `6.0K` dengan 1 DLL (`kernel32.dll`, 14 simbol).
  - Pasca perbaikan 3 catatan minor (`9c589a8` & `838beae`): `cargo clippy --workspace --all-targets -- -D warnings` (0 warning) dan `cargo test -p dolphin-endfield-bridge -p dolphin-game-cdn -p dolphin-backend-linux --quiet` (144/144 lulus), plus uji coba live langsung di mesin target dari kondisi folder `runtime/endfield-launcher/` kosong berhasil.
