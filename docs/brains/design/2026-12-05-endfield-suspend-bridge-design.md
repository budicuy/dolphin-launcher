# Desain Plan — Integrasi Peluncuran Arknights: Endfield (Helper `#![no_std]` Internal + `Games.exe`)

- **Tanggal:** 2026-12-05
- **Topik:** `endfield-suspend-bridge`
- **Repo Target:** `/home/budicuy/Dokumen/PROJEK/PROJEK/dolphin-launcher`
- **Revisi:** v5 (Menyelaraskan seluruh temuan Code Review v4: konstruksi eksplisit `{raw_url}/Games.exe`, `validate_runtime_url` via `host_str()` + `std::net::IpAddr`, serta spesifikasi penuh 14 simbol `kernel32.def`, anti-`__chkstk`/CRT `/NODEFAULTLIB`, exit codes, `tempfile` dev-dep, dan durabilitas `.part`)

---

## 1. Ringkasan Kebutuhan & Keputusan Brainstorming (Diperbarui)

### Tujuan & Alasan (*Intent & Why*)
Arknights: Endfield (`game_id = "endfield"`, executable `Endfield.exe`) gagal berjalan bila diluncurkan langsung karena SDK `OneChannelLC` / `U8SDK` memverifikasi tanda tangan digital dan *fingerprint* proses induk (wajib launcher resmi Gryphline `Games.exe`). Pengujian langsung di mesin target memakai `dolphin-proton-0.1.3` membuktikan bahwa helper `#![no_std]` `#![no_main]` buatan kita sendiri (`dolphin-endfield-bridge.exe`, ukuran 5.5 KB, `kernel32.dll`-only, 0 heap allocation, 4.1 MiB RSS / `RssAnon: 0 kB` setelah 10 menit) yang men-spawn `Games.exe` dalam kondisi `CREATE_SUSPENDED` lalu meluncurkan `Endfield.exe` dengan `PROC_THREAD_ATTRIBUTE_PARENT_PROCESS` berhasil menembus pemeriksaan dan masuk ke game secara normal tanpa memory/handle leak.

### Tujuan (*Goals*), Non-Tujuan (*Non-Goals*), & Anti-Tujuan (*Anti-Goals*)
- **Goals:**
  - Membangun helper Win32 `#![no_std]` `#![no_main]` buatan sendiri dalam 1 crate baru **`crates/endfield-bridge`** (`dolphin-endfield-bridge`) di dalam workspace `dolphin-launcher`, dikompilasi otomatis oleh `build.rs` memakai `rustc --target x86_64-pc-windows-msvc` + `llvm-dlltool` + `lld-link` (tanpa `mingw-w64`, tanpa Windows SDK, tanpa commit `.exe` ke git) lalu di-embed via `include_bytes!()` (~5.5 KB).
  - Meluncurkan `Endfield.exe` secara otomatis melalui `dolphin-endfield-bridge.exe --parent <z:\...\Games.exe> --game <z:\...\Endfield.exe> [-- user_args...]` pada `dolphin-proton`.
  - Menyimpan aset runtime terisolasi di `<data_dir>/runtime/endfield-launcher/` (`dolphin-endfield-bridge.exe` hasil ekstraksi lokal + `Games.exe` hasil unduhan dari manifest `hgshim.json`).
  - Menyiapkan & memperbarui runtime saat `FreshInstall`, `Update`, `VerifyRepair`, dan `VerifyCoreOnly` untuk `endfield`.
  - Melakukan **verifikasi cepat di background saat klik Play**: bila `dolphin-endfield-bridge.exe` & `Games.exe` sudah siap, langsung launch secara instan (100% offline); bila salah satu hilang/berubah, langsung me-materialize `dolphin-endfield-bridge.exe` dari memory dan/atau mengunduh `Games.exe` + verifikasi SHA256 otomatis lalu melanjutkan peluncuran game.
  - Meneruskan argumen kustom user (`launch_args`) ke `Endfield.exe`.
- **Non-Goals:**
  - Tidak mengubah repo `dolphin-proton` maupun menginstal toolchain `mingw-w64`.
  - Tidak memodifikasi file binary game di folder instalasi Endfield.
  - Tidak mengunduh helper `.exe` dari rilis GitHub pihak ketiga (`TwintailTeam/suspend-shim` tidak dipakai).
  - Tidak menambah UI pengaturan baru untuk mengganti URL manifest `hgshim` atau flag internal bridge.
  - Tidak mengubah perilaku peluncuran game lain.
- **Anti-Goals:**
  - Tidak pernah me-resume `Games.exe` atau meninggalkan proses latar belakang/zombie setelah game keluar.
  - Tidak menyisakan file parsial/korup di `runtime/endfield-launcher/` (wajib atomic write + verifikasi SHA256 + RAII `PartFileGuard`).
  - Tidak memblokir UI thread GPUI saat verifikasi cepat maupun auto-download `Games.exe` ketika klik Play.
  - Tidak menggagalkan unduhan/verifikasi file game utama (70+ GB) bila host manifest `hgshim.json` sedang gangguan sementara.

### Pendekatan Terpilih & Perubahan dari Desain Awal
- **Terpilih — Crate Internal `crates/endfield-bridge` (`#![no_std]`, embedded ~5.5 KB) + Unduh `Games.exe` Dinamis dari `hgshim.json`:**
  - *Kelebihan:* 100% berada dalam 1 repo (`dolphin-launcher`), kode helper sepenuhnya milik sendiri (`#![no_std]`, `kernel32.dll`-only, zero heap, 0 memory/handle leak teruji 10 menit), nol ketergantungan ke release `.exe` GitHub pihak ketiga, tanpa `mingw-w64` (cukup `llvm-dlltool` + `lld-link` + target `x86_64-pc-windows-msvc`), binary utama hanya bertambah ~5.5 KB, dan logika parser argumen Win32 bisa diuji lewat `cargo test --workspace` di Linux.
  - *Trade-off:* Lingkungan build dari source (lokal & CI `release.yml`) membutuhkan `rustup target add x86_64-pc-windows-msvc` serta paket `llvm` + `lld`.

### Keputusan User vs Usulan Agen
- **Keputusan User:**
  - Menggunakan helper `#![no_std]` buatan sendiri yang digabung sebagai **crate baru di workspace `dolphin-launcher`** (teruji live di Arknights: Endfield dengan 3 peningkatan zero-heap / `kernel32.dll`-only / early resource drop).
  - Runtime disiapkan saat Install / Verify & Repair, **dan** saat klik Play ada verifikasi cepat di background yang langsung menyiapkan/mengunduh otomatis bila belum ada.
- **Usulan Agen:**
  - Simpan di `LinuxDirs::endfield_launcher_dir()` (`<data_dir>/runtime/endfield-launcher/`).
  - Bridge aktif otomatis hanya ketika `game_id == "endfield"` dan nama executable `Endfield.exe` (case-insensitive); executable kustom lain dijalankan langsung.
  - Flag `-launcher_lang=en-us -launcher_sub_channel=6` disuntikkan secara internal oleh `dolphin-endfield-bridge.exe` (launcher tidak menduplikasinya).
  - `Games.exe` diverifikasi dinamis menggunakan `zip_sha256`, `size`, & `version` dari `hgshim.json` + stamp `.endfield-launcher-version.json`; `dolphin-endfield-bridge.exe` diverifikasi lokal terhadap byte embedded (`bridge_exe_sha256()`).
  - Sinkronisasi saat `FreshInstall`, `Update`, `VerifyRepair`, dan `VerifyCoreOnly` bersifat **non-fatal** (warning toast, proses game utama tetap jalan); saat klik **Play**, kegagalan auto-download membatalkan launch dengan `Err(BackendError::...)` tanpa *double error toast*.
  - `tracked_child_exe` diset `None` karena `dolphin-endfield-bridge.exe` menunggu `Endfield.exe` sampai keluar dan mematikan `Games.exe` via RAII + Job Object.

---

## 2. Ringkasan Arsitektur & Alur Data

```mermaid
flowchart TD
    subgraph BridgeCrate["crates/endfield-bridge (NEW — workspace member)"]
        Win32Src["win32/main.rs + win32/cmdline.rs + win32/kernel32.def<br/>(#![no_std], kernel32-only, zero heap)"]
        BuildRs["build.rs (llvm-dlltool + rustc --target x86_64-pc-windows-msvc + lld-link)"]
        Embed["src/lib.rs<br/>BRIDGE_EXE_BYTES (5.5 KB)<br/>materialize_bridge_exe(dir)"]
        Win32Src --> BuildRs --> Embed
    end

    subgraph Storage["crates/storage (paths.rs)"]
        Dir["LinuxDirs::endfield_launcher_dir()<br/>data_dir/runtime/endfield-launcher"]
    end

    subgraph CDN["crates/game-cdn (endfield_launcher.rs)"]
        FastCheck["is_endfield_runtime_ready(dir)"]
        Manifest["resolve_hgshim_manifest(http, url)"]
        Sync["sync_endfield_launcher_runtime(http, dir, sources, verify_existing_sha256, should_stop, on_progress)"]
        Stamp[".endfield-launcher-version.json"]
    end

    subgraph Backend["crates/backend-linux"]
        Lock["LinuxBackendInner::endfield_runtime_lock<br/>+ endfield_runtime_sources"]
        DL["download_ops.rs<br/>should_sync_endfield_runtime()<br/>run_endfield_runtime_sync_step()"]
        Launch["launch_ops.rs (trigger_game_action_impl)<br/>ensure_endfield_runtime_for_launch()<br/>prepare_endfield_launcher_bridge()"]
    end

    subgraph Runner["crates/game-launcher (unchanged)"]
        Proton["spawn_and_track_game_to_log()<br/>proton waitforexitandrun dolphin-endfield-bridge.exe<br/>--parent z:\...\Games.exe --game z:\...\Endfield.exe [-- user_args...]"]
    end

    Embed --> Sync
    Embed --> FastCheck
    DL -->|"FreshInstall / Update / Verify<br/>(non-fatal on network error)"| Lock
    Launch -->|"Klik Play (RunningState::Preparing)<br/>fast-check dulu"| FastCheck
    FastCheck -->|"Sudah siap (instan, 100% offline)"| Proton
    FastCheck -->|"Hilang / bridge ter-update"| Lock
    Lock --> Manifest --> Sync
    Sync --> Dir
    Sync --> Stamp
    Sync -->|"Sukses"| Proton
```

### Alur Eksekusi Klik **Play** (`LinuxBackend::trigger_game_action_impl` cabang `GameAction::Launch` di `launch_ops.rs`)
1. `trigger_game_action_impl` mengunci `RunningState::Idle -> RunningState::Preparing` (dengan RAII `LaunchStateResetGuard` eksisting) di dalam worker async `tokio` (`self.bridge(...)`), sehingga UI GPUI tidak pernah terblokir dan klik Play ganda otomatis ditolak.
2. Pada pemilihan bridge (`launch_ops.rs:361–395`), percabangan langsung memetakan ke tuple `(executable, working_dir, args, tracked_child_exe)`:
   - Jika `inst.game_id.eq_ignore_ascii_case("nte")` → panggil `prepare_nte_launcher_bridge(...)` (`tracked_child_exe = Some(bridge.tracked_child_exe)`).
   - Else jika `inst.game_id.eq_ignore_ascii_case("endfield")` dan `is_endfield_main_exe(&raw_executable)`:
     - Panggil `ensure_endfield_runtime_for_launch(&inner).await?`:
       - Fast-check `is_endfield_runtime_ready(&endfield_dir)` (cek regular file `dolphin-endfield-bridge.exe` & `Games.exe` + baca `.endfield-launcher-version.json` + cocokan ukuran kedua file & `bridge_exe_sha256` terhadap embedded bytes — **< 1 ms, nol hashing 18 MB, nol request jaringan**).
       - Jika `false`: kunci `inner.endfield_runtime_lock.lock().await`, jalankan double-check `is_endfield_runtime_ready(&endfield_dir)`. Bila masih `false`, emit `BackendEvent::info_toast("Preparing Arknights: Endfield launch runtime...")`, lalu panggil `sync_endfield_launcher_runtime(..., verify_existing_sha256 = false, ...)`.
       - Bila hanya `dolphin-endfield-bridge.exe` yang hilang/berubah (mis. pasca update Dolphin Launcher) sementara `Games.exe` & stamp valid: bridge langsung di-materialize dari RAM dalam < 1 ms **tanpa request jaringan sama sekali**!
       - Bila gagal: kembalikan `Err(BackendError::...)` **tanpa** memanggil `inner.emit(BackendEvent::error_toast(...))` — UI (`home_overlays.rs:861–866` dan `gamepad_mode/mod.rs:1164–1169`) otomatis menampilkan 1 error toast, dan `LaunchStateResetGuard` mereset `RunningState::Idle`.
     - Bangun `EndfieldBridgeLaunchTarget` via `prepare_endfield_launcher_bridge(&endfield_dir, &raw_executable, &user_args)?`:
       - `executable`: `<endfield_dir>/dolphin-endfield-bridge.exe`
       - `working_dir`: direktori induk `raw_executable` (folder `Endfield.exe`)
       - `args`: `["--parent", "<z:\\...\\Games.exe>", "--game", "<z:\\...\\Endfield.exe>"]` diikuti `["--", user_args...]` jika `user_args` tidak kosong.
       - `tracked_child_exe`: `None`.
   - Else (game lain atau Endfield dengan executable kustom selain `Endfield.exe`) → alur standar eksisting.
3. `LaunchPlan` diteruskan ke `dolphin_game_launcher::spawn_and_track_game_to_log(...)` tanpa perubahan pada `crates/game-launcher`.

### Alur Eksekusi **Install / Update / Verify & Repair** (`download_ops.rs`)
1. Tepat setelah blok `if should_sync_nte_runtime(&spec.game_id, mode)` di `download_ops.rs`, tambahkan blok sejajar `if should_sync_endfield_runtime(&spec.game_id, mode)`:
   - Jalankan `run_endfield_runtime_sync_step(&inner, &job_id, &ctrl)` di dalam `tokio::select!` terhadap `ctrl.cancelled()`.
   - Di dalam `run_endfield_runtime_sync_step`, kunci `inner.endfield_runtime_lock.lock().await` dan panggil `sync_endfield_launcher_runtime(..., &inner.endfield_runtime_sources, verify_existing_sha256 = true, ...)`.
   - Bila dibatalkan (`ctrl.is_cancelled()`) atau dipause (`ctrl.is_paused()`): ikuti alur cancel/pause standar `download_ops.rs` (RAII `PartFileGuard` otomatis menghapus `.part` bila future di-drop oleh `tokio::select!`).
   - Bila terjadi error (`Err(err)`): **non-fatal** — kirim `BackendEvent::error_toast("Warning: failed syncing Arknights: Endfield launch runtime (will retry on Play)", err.to_string())` dan **lanjutkan** eksekusi job file game utama Gryphline.

---

## 3. Peta File (Create / Modify / Test)

| Aksi | Jalur File | Tanggung Jawab Tunggal |
|---|---|---|
| **Modify** | `Cargo.toml` | Menambahkan `"crates/endfield-bridge"` ke `[workspace].members` dan `dolphin-endfield-bridge = { path = "crates/endfield-bridge" }` ke `[workspace.dependencies]`. |
| **Modify** | `.github/workflows/release.yml` | Menambahkan `with: targets: x86_64-pc-windows-msvc` pada `dtolnay/rust-toolchain@stable` dan paket `llvm` (untuk `llvm-dlltool`) pada `apt-get install`. |
| **Create** | `crates/endfield-bridge/Cargo.toml` | Manifest crate baru `dolphin-endfield-bridge` (`[dependencies]`: `dolphin-domain`, `dolphin-storage`, `sha2`, `hex`; `[dev-dependencies]`: `tempfile = { workspace = true }`). |
| **Create** | `crates/endfield-bridge/win32/kernel32.def` | Daftar eksak 14 simbol import `kernel32.dll`. |
| **Create** | `crates/endfield-bridge/win32/cmdline.rs` | Modul `#![no_std]` murni: `WideBuf<N>`, `Win32CmdParser`, `wide_eq_ascii`, `parent_dir_slice` (di-`#[path]` baik oleh `win32/main.rs` maupun oleh unit test host Linux di `src/lib.rs`!). |
| **Create** | `crates/endfield-bridge/win32/main.rs` | Kode `#![no_std]` `#![no_main]` Win32 PE (`mainCRTStartup`, `OwnedHandle`, `SuspendedParent`, `KillOnCloseJob`, `ParentAttrList`, zero heap, early drop `attrs` & `game_thread`, `kernel32.dll`-only). |
| **Create** | `crates/endfield-bridge/build.rs` | Menjalankan `llvm-dlltool` + `rustc --target x86_64-pc-windows-msvc` + `lld-link /NODEFAULTLIB /SUBSYSTEM:WINDOWS /ENTRY:mainCRTStartup` ke `$OUT_DIR/dolphin-endfield-bridge.exe` dengan `cargo:rerun-if-changed` pada `win32/*`. |
| **Create** | `crates/endfield-bridge/src/lib.rs` | `BRIDGE_EXE_NAME`, `BRIDGE_EXE_BYTES` (`include_bytes!`), `bridge_exe_sha256()`, `bridge_exe_size()`, `is_bridge_exe_valid()`, `materialize_bridge_exe()`, + unit test Linux untuk PE header (`MZ`/`PE`), materialisasi idempoten/korupsi, dan unit test menyeluruh untuk `win32/cmdline.rs` (`Win32CmdParser`, `WideBuf`, quoting/escaping). |
| **Modify** | `crates/storage/src/paths.rs` | Menambah `LinuxDirs::endfield_launcher_dir(&self) -> PathBuf` (`runtime_dir().join("endfield-launcher")`) + unit test internal. |
| **Modify** | `crates/game-cdn/Cargo.toml` | Menambah `dolphin-endfield-bridge = { workspace = true }` dan `sha2 = { workspace = true }`. |
| **Create** | `crates/game-cdn/src/endfield_launcher.rs` | Parser skema aktual `hgshim.json`, validasi URL aman (`https://` + loopback IPv4/IPv6 `http://`), stamp `.endfield-launcher-version.json`, fast-check `is_endfield_runtime_ready()`, RAII `PartFileGuard`, streaming download `Games.exe` dengan timeout 30s *per-chunk* & early-abort batas ukuran, dan sinkronisasi terpadu `sync_endfield_launcher_runtime()` (`materialize_bridge_exe` + `Games.exe`) memakai `std::fs` + `tokio::task::spawn_blocking`. |
| **Modify** | `crates/game-cdn/src/lib.rs` | Mendeklarasikan `pub mod endfield_launcher;` dan re-export eksplisit (`pub use endfield_launcher::{...};`). |
| **Create (Test)** | `crates/game-cdn/tests/endfield_launcher.rs` | Integration tests mock HTTP lokal (`127.0.0.1`): parse `hgshim.json` (valid + reject kasus invalid & non-loopback HTTP), happy path materialize bridge + download `Games.exe` + stamp, idempotensi skip, recovery lokal bila hanya `dolphin-endfield-bridge.exe` hilang (0 request HTTP!), recovery stamp hilang, update versi `Games.exe`, korupsi ukuran sama pada Verify, SHA256 mismatch, early-abort oversize stream, dan cleanup `.part` pada cancel/drop future. |
| **Modify** | `crates/backend-linux/src/state.rs` | Menambah `pub(crate) endfield_runtime_lock: tokio::sync::Mutex<()>` dan `pub(crate) endfield_runtime_sources: crate::game_cdn::endfield_launcher::EndfieldRuntimeSources` pada `LinuxBackendInner`. |
| **Modify** | `crates/backend-linux/src/lib.rs` | Menginisialisasi kedua field baru pada `LinuxBackendInner`, serta menambah konstruktor `#[doc(hidden)] pub fn with_config_registry_and_endfield_sources(...)`. |
| **Modify** | `crates/backend-linux/src/ops/download_ops.rs` | Menambah `pub fn should_sync_endfield_runtime(...)`, `pub(crate) async fn run_endfield_runtime_sync_step(...)`, dan wiring non-fatal pada loop eksekusi download/verify. |
| **Modify** | `crates/backend-linux/src/ops/launch_ops.rs` | Menambah `unix_path_to_wine_z_drive()` (menolak path relatif, NUL byte, dan non-UTF-8), `is_endfield_main_exe()`, `EndfieldBridgeLaunchTarget`, `prepare_endfield_launcher_bridge()`, `pub(crate) async fn ensure_endfield_runtime_for_launch(...)`, helper `#[doc(hidden)] pub fn test_ensure_endfield_runtime_for_launch(&self)` pada `impl LinuxBackend`, dan wiring pada `trigger_game_action_impl` (cabang `GameAction::Launch`) + unit tests internal. |
| **Create (Test)** | `crates/backend-linux/tests/endfield_runtime_sync.rs` | Integration tests E2E via `LinuxBackend::with_config_registry_and_endfield_sources`: verifikasi `test_ensure_endfield_runtime_for_launch` (auto-download + info toast, fast-path offline setelah siap, gagal offline tanpa file parsial & tanpa double error toast) dan verifikasi non-fatal sync pada alur `download_ops`. |

*(Catatan: `crates/game-launcher`, `crates/domain`, dan `ui/` tidak diubah.)*

---

## 4. Kontrak Interface & Skema Data

### 4.1 `crates/endfield-bridge` (`dolphin-endfield-bridge`)

#### Kontrak `build.rs`
1. Bangun seluruh path argumen `llvm-dlltool` dan `rustc` memakai `PathBuf` berbasis `std::env::var_os("CARGO_MANIFEST_DIR")` dan `std::env::var_os("OUT_DIR")` (aman terhadap path yang mengandung spasi).
2. Emit `cargo:rerun-if-changed=win32/main.rs`, `cargo:rerun-if-changed=win32/cmdline.rs`, `cargo:rerun-if-changed=win32/kernel32.def`, `cargo:rerun-if-changed=build.rs`.
3. Jalankan `llvm-dlltool -m i386:x86-64 -d <manifest_dir>/win32/kernel32.def -l <out_dir>/kernel32.lib`.
   - Jika `llvm-dlltool` tidak ditemukan atau gagal, teruskan `stderr` child process dengan pesan jelas (`sudo apt install llvm` / paket `llvm`).
4. Jalankan `rustc` (dari `std::env::var_os("RUSTC")` agar selalu cocok dengan toolchain aktif):
   - `<manifest_dir>/win32/main.rs --edition 2024 --target x86_64-pc-windows-msvc -C opt-level=z -C lto=fat -C codegen-units=1 -C panic=abort -C strip=symbols -C linker=lld-link -C link-arg=/NODEFAULTLIB -C link-arg=/SUBSYSTEM:WINDOWS -C link-arg=/ENTRY:mainCRTStartup -C link-arg=/OPT:REF -C link-arg=/OPT:ICF -L native=<out_dir> -o <out_dir>/dolphin-endfield-bridge.exe`
   - **PENTING:** bersihkan `CARGO_ENCODED_RUSTFLAGS` / `RUSTFLAGS` host Linux (seperti `-fuse-ld=lld` / `-fuse-ld=mold`) pada `Command::new(&rustc)` melalui `.env_remove("RUSTFLAGS").env_remove("CARGO_ENCODED_RUSTFLAGS")` agar `lld-link` tidak gagal karena flag linker GCC/Clang.
   - Jika gagal, teruskan `stderr` child process secara penuh dan sertakan instruksi: `Ensure target & linker are installed: rustup target add x86_64-pc-windows-msvc (plus llvm/lld)`.

#### Kontrak Internal `win32/kernel32.def`, `win32/cmdline.rs`, & `win32/main.rs` (`/NODEFAULTLIB`)
- **Daftar eksak 14 simbol `win32/kernel32.def`** (`LIBRARY kernel32.dll`, `EXPORTS`):
  `AssignProcessToJobObject`, `CloseHandle`, `CreateJobObjectW`, `CreateProcessW`, `DeleteProcThreadAttributeList`, `ExitProcess`, `GetCommandLineW`, `GetExitCodeProcess`, `InitializeProcThreadAttributeList`, `SetInformationJobObject`, `TerminateProcess`, `UpdateProcThreadAttribute`, `WaitForSingleObject`, `lstrlenW`.
- **Strategi anti-`__chkstk` & zero CRT (`/NODEFAULTLIB` pada `x86_64-pc-windows-msvc`):**
  - Seluruh buffer UTF-16 besar (`ARG_SCRATCH: WideBuf<1024>`, `PARENT_EXE_BUF: WideBuf<1024>`, `PARENT_DIR_BUF: WideBuf<1024>`, `GAME_EXE_BUF: WideBuf<1024>`, `GAME_DIR_BUF: WideBuf<1024>`, `CMD_LINE_BUF: WideBuf<8192>`) ditempatkan di `.bss` (`static mut`, diakses single-threaded di fase startup sebelum spawn child) sehingga ukuran stack frame tiap fungsi selalu `< 4096` byte dan LLVM **tidak pernah** meng-emit `call __chkstk`.
  - Menggunakan `lstrlenW` dari `kernel32.dll` (mencegah LLVM mengoptimasi loop panjang string menjadi simbol CRT `wcslen`).
  - Menyediakan 4 freestanding intrinsics minimal dengan signature C-compatible (`*mut c_void` / `*const c_void`, bebas warning `suspicious_runtime_symbol_definitions`): `memset`, `memcpy`, `memmove`, `memcmp`.
- **Daftar eksak konstanta exit code (`win32/cmdline.rs` & `win32/main.rs`):**
  - `ERR_BAD_ARGS = 2`, `ERR_BUFFER_OVERFLOW = 3`, `ERR_SPAWN_PARENT = 4`, `ERR_JOB_OBJECT = 5`, `ERR_ATTR_LIST = 6`, `ERR_SPAWN_GAME = 7`, panic handler = `101`.
- **Jaminan urutan `Drop` sebelum `ExitProcess`:**
  - `#[unsafe(no_mangle)] pub extern "system" fn mainCRTStartup() -> !` memanggil fungsi inner `fn run() -> Result<u32, u32>`, lalu meneruskan hasil `Ok(c) => c | Err(e) => e` ke `unsafe { ExitProcess(code) }`. Karena `run()` sudah return sebelum `ExitProcess`, seluruh RAII guard (`SuspendedParent`, `KillOnCloseJob`, `OwnedHandle`) pasti tereksekusi `Drop`-nya pada semua jalur (sukses maupun error).
- **Kepatuhan Clippy host Linux untuk `win32/cmdline.rs`:**
  - Di `src/lib.rs`, `win32/cmdline.rs` dimuat hanya di `#[cfg(test)] #[path = "../win32/cmdline.rs"] mod cmdline;` dan seluruh fungsi/struct publiknya diuji langsung oleh unit test Linux (sehingga 0 warning `dead_code` di `cargo clippy --workspace --all-targets -- -D warnings`).

#### Kontrak Publik `crates/endfield-bridge/src/lib.rs`
```rust
pub const BRIDGE_EXE_NAME: &str = "dolphin-endfield-bridge.exe";

/// Binary Win32 PE `#![no_std]` buatan sendiri (~5.5 KB), dibangun saat compile time oleh `build.rs`.
pub const BRIDGE_EXE_BYTES: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/dolphin-endfield-bridge.exe"));

/// Ukuran eksak byte `BRIDGE_EXE_BYTES` (dijamin > 0).
pub const fn bridge_exe_size() -> u64 {
    BRIDGE_EXE_BYTES.len() as u64
}

/// SHA256 hex lowercase 64 karakter dari `BRIDGE_EXE_BYTES` (di-cache via `OnceLock`).
pub fn bridge_exe_sha256() -> &'static str;

/// Memeriksa apakah `<dir>/dolphin-endfield-bridge.exe` ada dan cocok persis byte-nya
/// (cek ukuran + SHA256 terhadap `BRIDGE_EXE_BYTES`).
pub fn is_bridge_exe_valid(dir: &Path) -> bool;

/// Memastikan `<dir>/dolphin-endfield-bridge.exe` ter-materialize secara atomic
/// via `dolphin_storage::atomic_write_bytes`.
/// Mengembalikan `Ok((exe_path, written))` di mana `written == true` jika file baru ditulis/diperbaiki
/// dan `written == false` jika sudah cocok persis.
pub fn materialize_bridge_exe(dir: &Path) -> Result<(PathBuf, bool), BackendError>;
```

#### Kontrak CLI Binary Win32 `dolphin-endfield-bridge.exe`
- Format wajib:
  `dolphin-endfield-bridge.exe --parent <Games.exe> --game <Endfield.exe> [-- <extra_args...>]`
- Perilaku:
  - Mem-parse `GetCommandLineW()` dengan `Win32CmdParser` (zero heap, zero `shell32.dll`).
  - Mem-spawn `<Games.exe>` dengan `CREATE_SUSPENDED` dan memasang `KillOnCloseJob` (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK`).
  - Mem-spawn `<Endfield.exe>` dengan `PROC_THREAD_ATTRIBUTE_PARENT_PROCESS` menunjuk handle `<Games.exe>`, working directory = parent directory `<Endfield.exe>`, command line = `"<Endfield.exe>" -launcher_lang=en-us -launcher_sub_channel=6 [<extra_args...>]`.
  - Langsung `drop(game_thread)` dan `drop(attrs)` sebelum `WaitForSingleObject(game_proc, INFINITE)`.
  - Meneruskan exit code `<Endfield.exe>`, lalu RAII `Drop` otomatis menutup job & memanggil `TerminateProcess` + `CloseHandle` pada `<Games.exe>` sebelum `ExitProcess(code)`.

### 4.2 `crates/storage/src/paths.rs`
```rust
impl LinuxDirs {
    pub fn endfield_launcher_dir(&self) -> PathBuf {
        self.runtime_dir().join("endfield-launcher")
    }
}
```

### 4.3 `crates/game-cdn/src/endfield_launcher.rs`

#### Konstanta & Tipe
```rust
pub const DEFAULT_HGSHIM_MANIFEST_URL: &str =
    "https://dl-public.twintaillauncher.app/launcher_app/manifests/hgshim.json";
pub const ENDFIELD_GAMES_EXE_NAME: &str = "Games.exe";
pub const ENDFIELD_BRIDGE_EXE_NAME: &str = dolphin_endfield_bridge::BRIDGE_EXE_NAME;
pub const ENDFIELD_STAMP_FILENAME: &str = ".endfield-launcher-version.json";
/// Batas atas aman ukuran download `Games.exe` bila manifest bermasalah (64 MiB).
pub const MAX_GAMES_EXE_DOWNLOAD_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EndfieldRuntimeSources {
    pub hgshim_manifest_url: String,
}

impl Default for EndfieldRuntimeSources {
    fn default() -> Self {
        Self {
            hgshim_manifest_url: DEFAULT_HGSHIM_MANIFEST_URL.to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HgShimManifest {
    pub version: String,
    pub games_exe_url: String,
    pub games_exe_sha256: String,
    pub games_exe_size: u64,
}

/// Metadata stamp lokal disimpan di `<runtime_dir>/.endfield-launcher-version.json`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct EndfieldRuntimeStamp {
    pub hgshim_version: String,
    pub games_exe_sha256: String,
    pub games_exe_size: u64,
    pub bridge_exe_sha256: String,
    pub bridge_exe_size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EndfieldRuntimeSyncReport {
    pub hgshim_version: String,
    pub games_exe_downloaded: bool,
    pub bridge_exe_updated: bool,
    pub bytes_downloaded: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EndfieldRuntimeSyncOutcome {
    Completed(EndfieldRuntimeSyncReport),
    Interrupted,
}
```

#### Validasi URL Aman (Seragam untuk `manifest_url`, `raw_url`, & `games_exe_url`)
```rust
/// Mem-parse URL memakai `reqwest::Url::parse(url)` (tanpa menambah dependency crate `url`).
/// Menerima `https://` untuk host publik non-empty mana pun, dan mengizinkan `http://` HANYA
/// untuk host loopback berdasarkan `parsed.host_str()`:
/// - `host.eq_ignore_ascii_case("localhost")`, atau
/// - `host.trim_start_matches('[').trim_end_matches(']').parse::<std::net::IpAddr>()`
///   dengan `ip.is_loopback()` (`127.0.0.1`, `::1`).
/// Menolak skema lain (`file://`, dll.), host kosong, atau `http://` ke host non-loopback.
pub(crate) fn validate_runtime_url(url: &str, label: &str) -> Result<reqwest::Url, BackendError>;
```

#### Skema JSON Aktual `hgshim.json` & Kontrak Fungsi Publik
```json
{
  "retcode": 0,
  "message": "OK",
  "data": {
    "packages": [
      {
        "package_name": "hgshim",
        "version": "1.0.0",
        "zip_sha256": "afb026c3d72ead08c53d83e29e50a0f1c2a6d709867a2ee90679cbb4a6584fa3",
        "size": 17998728,
        "raw_url": "https://dl-public.twintaillauncher.app/launcher_app/packages/hgshim-latest/hgshim",
        "default_download_mode": "DOWNLOAD_MODE_RAW",
        "file_list": ["Games.exe"]
      }
    ]
  }
}
```
Struct deserialize internal:
```rust
#[derive(serde::Deserialize)]
struct HgShimManifestResponse {
    retcode: i32,
    #[serde(default)]
    message: String,
    data: Option<HgShimManifestData>,
}
#[derive(serde::Deserialize)]
struct HgShimManifestData {
    #[serde(default)]
    packages: Vec<HgShimPackageJson>,
}
#[derive(serde::Deserialize)]
struct HgShimPackageJson {
    package_name: String,
    version: String,
    zip_sha256: String,
    size: u64,
    raw_url: String,
    #[serde(default)]
    file_list: Vec<String>,
}
```
Kontrak fungsi publik:
```rust
/// Fast-check non-network (< 1 ms) untuk tombol Play.
/// Mengembalikan `true` HANYA jika:
/// 1. `<runtime_dir>/Games.exe` dan `<runtime_dir>/dolphin-endfield-bridge.exe` keduanya regular file,
/// 2. `<runtime_dir>/.endfield-launcher-version.json` terbaca valid sebagai `EndfieldRuntimeStamp`,
/// 3. `stamp.hgshim_version.trim()` non-empty, `stamp.games_exe_sha256` valid 64-hex,
///    `stamp.games_exe_size > 0` dan cocok dengan ukuran file `Games.exe` aktual,
/// 4. `stamp.bridge_exe_sha256` cocok dengan `dolphin_endfield_bridge::bridge_exe_sha256()`
///    dan `stamp.bridge_exe_size == dolphin_endfield_bridge::bridge_exe_size()` cocok ukuran aktual file bridge.
pub fn is_endfield_runtime_ready(runtime_dir: &Path) -> bool;

/// Parse & validasi ketat `hgshim.json`:
/// - `retcode == 0` dan `data` ada (`Some`),
/// - menemukan entri pada `data.packages` dengan `package_name.eq_ignore_ascii_case("hgshim")`
///   yang memuat `"Games.exe"` pada `file_list` (case-insensitive),
/// - `version.trim()` non-empty,
/// - `raw_url` (base directory) lolos `validate_runtime_url`,
/// - `zip_sha256` valid 64-char hex,
/// - `0 < size <= MAX_GAMES_EXE_DOWNLOAD_BYTES`.
/// **Konstruksi URL file aktual (WAJIB):** karena `raw_url` pada endpoint produksi adalah base directory
/// (`.../packages/hgshim-latest/hgshim` yang mengembalikan HTTP 400 jika di-GET langsung),
/// `HgShimManifest.games_exe_url` WAJIB dibentuk sebagai:
/// `format!("{}/{}", raw_url.trim_end_matches('/'), ENDFIELD_GAMES_EXE_NAME)`
/// (mis. `https://dl-public.twintaillauncher.app/launcher_app/packages/hgshim-latest/hgshim/Games.exe`)
/// lalu divalidasi ulang dengan `validate_runtime_url`.
pub fn parse_hgshim_manifest(raw_json: &str) -> Result<HgShimManifest, BackendError>;

/// Mengambil & mem-parse `hgshim.json` (validasi URL + total timeout 15 detik via `tokio::time::timeout`).
pub async fn resolve_hgshim_manifest(
    http: &reqwest::Client,
    manifest_url: &str,
) -> Result<HgShimManifest, BackendError>;

/// Menyinkronkan `dolphin-endfield-bridge.exe` (lokal dari embedded bytes) dan `Games.exe` (via `hgshim.json`):
/// - `should_stop()` dicek di awal fungsi (sebelum materialisasi/fetch manifest) dan pada setiap chunk streaming.
/// - Operasi disk blocking (`std::fs`, hashing 18 MB, `materialize_bridge_exe`, `atomic_write_bytes`)
///   WAJIB dijalankan lewat `tokio::task::spawn_blocking` (tanpa fitur `tokio/fs`).
/// - Timeout unduhan `Games.exe`:
///   - **30 detik** untuk `req.send().await` (connect + response headers),
///   - **30 detik** per panggilan `resp.chunk().await` (per-chunk read timeout),
///   - **DILARANG** memasang `RequestBuilder::timeout(30s)` total untuk seluruh body 18 MB.
/// - **Early-abort oversize:** bila akumulasi byte streaming melebihi `manifest.games_exe_size`
///   (atau `MAX_GAMES_EXE_DOWNLOAD_BYTES`), hentikan stream segera dengan `Err(BackendError::Validation)`.
/// - File `.part` unik dibuat sebelum loop streaming dan dipegang RAII `PartFileGuard` pada scope async pemilik;
///   sebelum `std::fs::rename` ke `Games.exe`, file handle `.part` WAJIB di-`flush()`, `sync_all()`, dan ditutup.
pub async fn sync_endfield_launcher_runtime<FStop, FProgress>(
    http: &reqwest::Client,
    runtime_dir: &Path,
    sources: &EndfieldRuntimeSources,
    verify_existing_sha256: bool,
    should_stop: FStop,
    on_progress: FProgress,
) -> Result<EndfieldRuntimeSyncOutcome, BackendError>
where
    FStop: Fn() -> bool + Send + Sync + 'static,
    FProgress: Fn(u64, u64) + Send + Sync + 'static;
```

**Aturan Keputusan Deterministik di dalam `sync_endfield_launcher_runtime`:**
1. **`dolphin-endfield-bridge.exe` (~5.5 KB, 100% lokal dari RAM):**
   - Panggil `dolphin_endfield_bridge::materialize_bridge_exe(runtime_dir)` di dalam `spawn_blocking` (< 1 ms, 0 jaringan). Jika belum ada atau hash berbeda (mis. pasca upgrade Dolphin Launcher), ditulis ulang secara atomic (`bridge_exe_updated = true`); jika sudah identik (`bridge_exe_updated = false`).
2. **`Games.exe` (~18 MB):**
   - **Jalur fast-skip parsial** (hanya bila `verify_existing_sha256 == false`):
     - Jika `Games.exe` ada (`meta.len() > 0`) **DAN** stamp lokal valid (`hgshim_version.trim()` non-empty, `games_exe_sha256` 64-hex valid, `games_exe_size == meta.len()`):
       - **Skip fetch `hgshim.json` & skip download `Games.exe`** (pakai metadata `Games.exe` dari stamp lokal). Ini menjamin update binary `dolphin-endfield-bridge.exe` tetap **100% offline & instan** tanpa mengunduh ulang `Games.exe`!
   - **Jalur verifikasi/unduh** (bila `verify_existing_sha256 == true`, ATAU `Games.exe` hilang, ATAU ukuran beda, ATAU stamp lokal hilang/korup):
     - Panggil `resolve_hgshim_manifest(http, &sources.hgshim_manifest_url).await?`.
     - Jika `Games.exe` sudah ada dengan ukuran `== manifest.games_exe_size`, hitung SHA256 lokal via `spawn_blocking`:
       - Jika cocok `manifest.games_exe_sha256` → **skip download** (`games_exe_downloaded = false`), perbarui stamp.
     - Selain itu → unduh `manifest.games_exe_url` ke `.part` (dengan `PartFileGuard`, per-chunk timeout 30s, early-abort bila `> manifest.games_exe_size`), verifikasi ukuran eksak & SHA256 penuh, lalu atomic `std::fs::rename` ke `Games.exe` (`games_exe_downloaded = true`).
3. **Finalisasi Stamp:**
   - Tulis `EndfieldRuntimeStamp` ke `.endfield-launcher-version.json` via `dolphin_storage::atomic_write_bytes` di dalam `spawn_blocking` HANYA setelah kedua file valid.

#### Re-export Eksplisit di `crates/game-cdn/src/lib.rs`
```rust
pub mod endfield_launcher;

pub use endfield_launcher::{
    DEFAULT_HGSHIM_MANIFEST_URL, ENDFIELD_BRIDGE_EXE_NAME, ENDFIELD_GAMES_EXE_NAME,
    ENDFIELD_STAMP_FILENAME, EndfieldRuntimeSources, EndfieldRuntimeStamp,
    EndfieldRuntimeSyncOutcome, EndfieldRuntimeSyncReport, HgShimManifest,
    MAX_GAMES_EXE_DOWNLOAD_BYTES, is_endfield_runtime_ready, parse_hgshim_manifest,
    resolve_hgshim_manifest, sync_endfield_launcher_runtime,
};
```

### 4.4 `crates/backend-linux/src/state.rs`, `lib.rs`, `ops/download_ops.rs`, & `ops/launch_ops.rs`
- `state.rs`: `LinuxBackendInner` menambah `endfield_runtime_lock: tokio::sync::Mutex<()>` dan `endfield_runtime_sources: EndfieldRuntimeSources`.
- `lib.rs`: menambah `#[doc(hidden)] pub fn with_config_registry_and_endfield_sources(...)`.
- `download_ops.rs`:
  - `pub fn should_sync_endfield_runtime(game_id: &str, mode: GameDownloadMode) -> bool` (aktif pada `FreshInstall`, `Update`, `VerifyRepair`, `VerifyCoreOnly`).
  - `pub(crate) async fn run_endfield_runtime_sync_step(...)` (di bawah `endfield_runtime_lock`, `verify_existing_sha256 = true`, **non-fatal** pada kegagalan host runtime dengan 1 warning toast).
- `launch_ops.rs`:
  - `pub(crate) fn is_endfield_main_exe(executable_path: &Path) -> bool` (`Endfield.exe`, case-insensitive).
  - `pub(crate) fn unix_path_to_wine_z_drive(path: &Path) -> Result<String, BackendError>` — menolak path relatif, NUL byte, dan path non-UTF-8 secara eksplisit (`Err(BackendError::Validation)`).
  - `pub(crate) async fn ensure_endfield_runtime_for_launch(inner: &Arc<LinuxBackendInner>) -> Result<bool, BackendError>`:
    - Fast-check `is_endfield_runtime_ready(&dir)` → `Ok(false)`.
    - Double-check di bawah `endfield_runtime_lock` → bila perlu download `Games.exe` atau materialize bridge, emit `BackendEvent::info_toast("Preparing Arknights: Endfield launch runtime...")`, panggil `sync_endfield_launcher_runtime(..., verify_existing_sha256 = false, ...)`:
      - `Completed(report)` → `Ok(report.games_exe_downloaded || report.bridge_exe_updated)`
      - `Interrupted` → `Err(BackendError::Runtime("Endfield runtime preparation was interrupted".to_string()))`
      - `Err(e)` → teruskan `Err(e)` tanpa `error_toast` manual (mencegah double toast).
  - `#[doc(hidden)] pub fn test_ensure_endfield_runtime_for_launch(&self) -> BackendFuture<Result<bool, BackendError>>` pada `impl LinuxBackend` di `launch_ops.rs`.
  - `pub(crate) fn prepare_endfield_launcher_bridge(endfield_launcher_dir: &Path, executable_path: &Path, user_args: &[String]) -> Result<Option<EndfieldBridgeLaunchTarget>, BackendError>`:
    - Normalisasi `games_exe` dan `executable_path` dengan `std::path::absolute`.
    - `executable` = `<endfield_launcher_dir>/dolphin-endfield-bridge.exe`
    - `working_dir` = parent directory `executable_path`
    - `args` = `["--parent", z_games_exe, "--game", z_endfield_exe]` + jika `!user_args.is_empty()` → `["--", user_args...]`.

---

## 5. Penanganan Error, Edge Case, & Keamanan

1. **Integritas & Keamanan:**
   - `dolphin-endfield-bridge.exe` berasal 100% dari source `#![no_std]` internal kita (nol risiko supply-chain `.exe` pihak ketiga).
   - `Games.exe` divalidasi lewat URL aman (`https://` publik + loopback IPv4/IPv6 `http://`), batas ukuran streaming (`early-abort` bila `> manifest.games_exe_size` atau `> 64 MiB`), dan verifikasi SHA256 penuh sebelum atomic rename.
2. **Keamanan Injeksi Argumen:**
   - CLI eksplisit `--parent <Games.exe> --game <Endfield.exe>` diikuti separator `"--"` sebelum `user_args`, sehingga `launch_args` user tidak pernah dapat memanipulasi `--parent` atau `--game`.
3. **Cleanup `.part` Anti-Bocor (`tokio::select!` Drop-Safe) & Tanpa `tokio/fs`:**
   - File `.part` unik (`<name>.<pid>-<atomic_seq>.part`) dibuat sebelum loop streaming dan dipegang RAII `PartFileGuard` pada scope async pemilik (`disarm()` hanya pasca atomic `std::fs::rename`). Semua I/O disk menggunakan `std::fs` + `tokio::task::spawn_blocking`.
4. **Concurrency & Tanpa *Double Error Toast*:**
   - Klik Play ganda dicegah oleh `RunningState::Preparing` + `LaunchStateResetGuard`; benturan antara job background dan Play diserialisasi lewat `endfield_runtime_lock` + *double-checked* `is_endfield_runtime_ready()`.
   - Gagal auto-download saat Play cukup return `Err(BackendError::...)` (UI menampilkan 1 error toast otomatis).
5. **Timeout Unduhan:**
   - `resolve_hgshim_manifest`: total timeout **15 detik**.
   - `Games.exe` streaming: **30 detik** untuk `send().await` dan **30 detik per panggilan `resp.chunk().await`** (bukan `RequestBuilder::timeout(30s)` total).
6. **Build Cross-Compile Bersih di `build.rs`:**
   - `build.rs` membersihkan `RUSTFLAGS` & `CARGO_ENCODED_RUSTFLAGS` host Linux sebelum memanggil `rustc --target x86_64-pc-windows-msvc` agar konfigurasi linker Linux (`.cargo/config.toml` `-fuse-ld=mold` / `-fuse-ld=lld`) tidak bocor ke `lld-link`.

---

## 6. Strategi Pengujian

1. **`crates/endfield-bridge` (`cargo test -p dolphin-endfield-bridge`):**
   - Verifikasi `BRIDGE_EXE_BYTES` non-empty, header PE valid (`MZ` + offset `PE\0\0` + machine `0x8664` x86-64), dan `bridge_exe_sha256()` adalah 64-hex valid.
   - `materialize_bridge_exe`: tulis baru (`written == true`), panggilan kedua idempoten (`written == false`), korupsi 1 byte di disk → otomatis tulis ulang (`written == true`) dan pulih.
   - Unit tests `win32/cmdline.rs` langsung di host Linux: `Win32CmdParser` (quoted path dengan spasi, backslash escaping `\"`, `\\`, flag `--parent`/`--game`/`--`), `WideBuf::push_quoted_arg` roundtrip, dan `WideBuf` overflow guard (`Err(ERR_BUFFER_OVERFLOW)`).
2. **`crates/storage` (`paths.rs`):**
   - `LinuxDirs::endfield_launcher_dir()` == `<data_dir>/runtime/endfield-launcher`.
3. **`crates/game-cdn/tests/endfield_launcher.rs` (Mock HTTP loopback `127.0.0.1`):**
   - `parse_hgshim_manifest`: valid, reject `retcode != 0`, `version` kosong, `file_list` tanpa `Games.exe`, `zip_sha256` invalid, `size == 0` atau `> MAX_GAMES_EXE_DOWNLOAD_BYTES`, dan `http://` non-loopback / `file://`.
   - Happy path `sync_endfield_launcher_runtime`: materialize bridge + unduh `Games.exe` + tulis stamp, `is_endfield_runtime_ready` `false -> true`.
   - Idempotensi: panggilan kedua `verify_existing_sha256 = true` → 0 download ulang.
   - Recovery offline bridge (`verify_existing_sha256 = false`): hapus hanya `dolphin-endfield-bridge.exe` saat `Games.exe` + stamp utuh & mock server dimatikan → tetap sukses 100% offline (`bridge_exe_updated == true`, `games_exe_downloaded == false`).
   - Recovery stamp hilang (`verify_existing_sha256 = false`): hapus `.endfield-launcher-version.json` → cocokkan SHA256 lokal, skip download, tulis ulang stamp.
   - Update versi `Games.exe`, korupsi ukuran sama pada Verify, SHA256 mismatch, early-abort oversize stream, dan cleanup `.part` pada cancel/drop future.
4. **`crates/backend-linux` (`launch_ops.rs` unit tests + `tests/endfield_runtime_sync.rs`):**
   - `unix_path_to_wine_z_drive`: path standar, spasi, tolak relatif, NUL byte, dan non-UTF-8.
   - `prepare_endfield_launcher_bridge`: `--parent`/`--game` tanpa `user_args`, dengan `user_args` mengandung `--parent evil.exe` (terisolasi sesudah `"--"`), executable kustom (`Ok(None)`), dan runtime hilang (`Err(Validation)`).
   - Integration test `tests/endfield_runtime_sync.rs`: `should_sync_endfield_runtime`, `test_ensure_endfield_runtime_for_launch` (auto-download + info toast, fast-path offline, gagal offline tanpa `.part` & tanpa double error toast), serta non-fatal sync pada job `FreshInstall`/`VerifyRepair`.
5. **Verifikasi Akhir Workspace:**
   - `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo clippy --workspace --all-targets -- -D warnings`
   - `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test --workspace`

---

## 7. Risiko & Batasan Teknis

| Risiko | Dampak | Mitigasi |
|---|---|---|
| Developer build lokal belum menginstal `x86_64-pc-windows-msvc` / `llvm-dlltool` / `lld-link` | `crates/endfield-bridge/build.rs` gagal | `build.rs` menampilkan pesan instruksi eksplisit 1 baris (`rustup target add x86_64-pc-windows-msvc`, `llvm`, `lld`); CI `release.yml` otomatis memasang keduanya. |
| Flag linker Linux (`-fuse-ld=mold`/`lld`) dari `.cargo/config.toml` terbawa ke `rustc --target x86_64-pc-windows-msvc` | Linker `lld-link` menolak flag GCC/Clang | `build.rs` eksplisit menghapus `RUSTFLAGS` & `CARGO_ENCODED_RUSTFLAGS` pada child `rustc` dan tidak mengeksekusi cargo sub-invocation. |
| Host `dl-public.twintaillauncher.app` down sementara | `Games.exe` tidak bisa diunduh pertama kali | Non-fatal pada Install/Update/Verify (game utama tetap aman); sekali terunduh, 100% lokal & offline; `dolphin-endfield-bridge.exe` sendiri 100% embedded tanpa internet. |
| Perubahan lokal PGR belum di-commit di `main` | Risiko tercampur saat implementasi | Eksekusi dilakukan di `.worktree/endfield-suspend-bridge` dari `HEAD` sehingga terisolasi penuh. |
