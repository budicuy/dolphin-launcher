# Integrasi Peluncuran Arknights: Endfield (Helper `#![no_std]` Internal + `Games.exe`) — Writing Plan

> **Untuk eksekutor:** Jalankan rencana ini menggunakan skill `swarm-executor` (Worker Neon Low, Verifier Neon High, terisolasi di `.worktree/endfield-suspend-bridge` yang di-branch dari `HEAD` agar perubahan lokal PGR yang belum di-commit di `main` tetap utuh). Pindahkan (`mv`) dokumen desain (`docs/brains/design/2026-12-05-endfield-suspend-bridge-design.md`) dan rencana ini (`docs/brains/plan/2026-12-05-endfield-suspend-bridge-plan.md`) ke `.worktree/endfield-suspend-bridge` sebelum commit awal. Jangan commit ke branch `main`/`master`.

**Tujuan:** Mengintegrasikan peluncuran permanen Arknights: Endfield di `dolphin-launcher` menggunakan crate internal `#![no_std]` Win32 PE (`crates/endfield-bridge`, ~5.5 KB embedded) ditambah unduhan dinamis `Games.exe` resmi dari `hgshim.json` dengan sinkronisasi non-fatal saat Install/Update/Verify dan fast-check + auto-materialize/download di background saat klik Play.
**Arsitektur:** Crate baru `crates/endfield-bridge` mengompilasi helper Win32 `kernel32.dll`-only tanpa heap melalui `build.rs` (`llvm-dlltool` + `rustc --target x86_64-pc-windows-msvc` + `lld-link /NODEFAULTLIB`) dan menyematkannya via `include_bytes!()`. `crates/game-cdn` mengelola parsing manifest `hgshim.json`, fast-check `< 1 ms` berbasis stamp lokal, dan streaming atomic `Games.exe` (SHA256 + RAII `PartFileGuard`), yang kemudian disambungkan ke `crates/backend-linux` (`download_ops.rs` non-fatal & `launch_ops.rs` fast-check + auto-prepare saat Play).
**Tech Stack:** Rust Edition 2024, Cargo Workspace (`dolphin-launcher`), `rustc --target x86_64-pc-windows-msvc`, `llvm-dlltool`, `lld-link`, `tokio` (tanpa fitur `fs`), `reqwest` (`rustls-tls`, `stream`), `sha2`, `hex`, `serde`/`serde_json`, `tempfile`, `cargo test` & `cargo clippy`.
**Referensi Desain:** `docs/brains/design/2026-12-05-endfield-suspend-bridge-design.md` (Revisi v5, Code Review `OKE`).

---

## Batasan Global
- **Lingkungan Linker Lokal:** Setiap perintah `cargo` di mesin host ini WAJIB diawali `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld"` (karena `.cargo/config.toml` memakai `-fuse-ld=mold` sedangkan host hanya memiliki `lld`).
- **Scope Repo:** Hanya ubah repo `/home/budicuy/Dokumen/PROJEK/PROJEK/dolphin-launcher`; **dilarang** mengubah `dolphin-proton`, `crates/game-launcher`, `crates/domain`, atau `ui/`.
- **Tanpa `mingw-w64` & Tanpa Commit `.exe`:** Binary `dolphin-endfield-bridge.exe` dibangun saat compile time oleh `crates/endfield-bridge/build.rs` ke `$OUT_DIR` menggunakan `llvm-dlltool` + `rustc --target x86_64-pc-windows-msvc` + `lld-link` dan di-embed via `include_bytes!()`. `build.rs` WAJIB memanggil `.env_remove("RUSTFLAGS").env_remove("CARGO_ENCODED_RUSTFLAGS")` pada child `rustc`.
- **Anti-`__chkstk`, Zero Heap, & Rust Edition 2024 `static_mut_refs`:** Di `crates/endfield-bridge/win32/main.rs`, seluruh buffer UTF-16 besar ditempatkan di `.bss` (`static mut`) dan WAJIB diakses melalui `&raw mut ...` / `core::ptr::addr_of_mut!` (tidak boleh membuat `&mut` referensi langsung ke `static mut`), memakai tepat 14 simbol `kernel32.def`, memakai `lstrlenW` (hindari `wcslen`), menyediakan 4 intrinsics C-compatible (`memset`, `memcpy`, `memmove`, `memcmp` bertipe `*mut c_void`/`*const c_void`), serta langsung `drop(game_thread)` dan `drop(attrs)` sebelum `WaitForSingleObject`.
- **Tanpa Fitur `tokio/fs`:** Root `Cargo.toml` tidak mengaktifkan fitur `tokio/fs`. Seluruh operasi disk blocking (`std::fs`, hashing 18 MB, `materialize_bridge_exe`, `atomic_write_bytes`, rename `.part`) di dalam kode async WAJIB dijalankan melalui `tokio::task::spawn_blocking`.
- **Konstruksi URL & Validasi Keamanan:**
  - `DEFAULT_HGSHIM_MANIFEST_URL = "https://launcher.gryphline.com/api/launcher/get_latest?appcode=TiaytKBUIEdoEwRT&channel=6&sub_channel=6"`.
  - `ENDFIELD_GAMES_EXE_NAME = "Games.exe"`, `ENDFIELD_BRIDGE_EXE_NAME = "dolphin-endfield-bridge.exe"`, `ENDFIELD_STAMP_FILENAME = ".endfield-launcher-version.json"`, `MAX_GAMES_EXE_DOWNLOAD_BYTES = 64 * 1024 * 1024`.
  - `HgShimManifest.games_exe_url` WAJIB dibentuk sebagai `format!("{}/{}", raw_url.trim_end_matches('/'), ENDFIELD_GAMES_EXE_NAME)` lalu divalidasi ulang.
  - `validate_runtime_url` memakai `reqwest::Url::parse` (tanpa menambah crate `url`), mengizinkan `https://` untuk host publik non-empty, dan `http://` HANYA untuk `localhost` atau `IpAddr::is_loopback()` (`127.0.0.1`, `::1`). WAJIB memvalidasi ulang `resp.url().as_str()` pasca `send().await` untuk mencegah redirect `https -> http` non-loopback.
- **Timeout & Durabilitas `.part`:**
  - `resolve_hgshim_manifest`: total timeout **15 detik** via `tokio::time::timeout`.
  - Streaming `Games.exe`: **30 detik** untuk `send().await` dan **30 detik per panggilan `resp.chunk().await`** (**DILARANG** `RequestBuilder::timeout(30s)` total).
  - Early-abort dengan `Err(BackendError::Validation)` jika akumulasi byte melebihi `manifest.games_exe_size` atau `MAX_GAMES_EXE_DOWNLOAD_BYTES`.
  - File `.part` unik (`<name>.<pid>-<atomic_seq>.part`) WAJIB dipegang RAII `PartFileGuard` pada scope async pemilik (drop-safe saat `tokio::select!` membatalkan future), dan WAJIB di-`flush()`, `sync_all()`, serta ditutup sebelum `std::fs::rename`.
- **Kebijakan Toast & Concurrency:**
  - `download_ops.rs`: sinkronisasi runtime Endfield bersifat **non-fatal** (emit 1 `BackendEvent::error_toast` peringatan lalu lanjutkan job game utama).
  - `launch_ops.rs`: `ensure_endfield_runtime_for_launch` **DILARANG** memanggil `inner.emit(BackendEvent::error_toast(...))` saat gagal (karena UI otomatis menampilkan 1 error toast dari `Err(BackendError)` — mencegah *double error toast*).
  - Semua jalur normalisasi path di `prepare_endfield_launcher_bridge` WAJIB melewati `std::path::absolute(...)` diikuti `dolphin_storage::normalize_path(...)` sebelum `unix_path_to_wine_z_drive(...)`.
- **Kebijakan Git:** Worker di shared `.worktree` **dilarang** menjalankan `git commit` atau `git push`. Commit per task dikelola Koordinator `swarm-executor` pasca-`[done]`.

---

## Fokus Verifikasi
1. **Validitas PE & Kemandirian Bridge `#![no_std]`:** `BRIDGE_EXE_BYTES` adalah PE x86-64 valid (`MZ`, `PE\0\0`, machine `0x8664`), tidak memerlukan `mingw-w64`, bebas warning `static_mut_refs`/`clippy`, dan parser `win32/cmdline.rs` lulus uji quoting, backslash escaping, overflow guard, dan isolasi argumen `--`.
2. **Keamanan URL, Redirect, & Integritas Streaming `Games.exe`:** `parse_hgshim_manifest` membentuk `{raw_url}/Games.exe`, menolak `http://` non-loopback/`file://` termasuk pasca-redirect (`resp.url()`), menghentikan stream oversize secara dini (*early-abort*), menolak SHA256 mismatch, dan tidak pernah menyisakan file `.part` ketika dibatalkan atau future di-drop.
3. **Offline Recovery Bridge & Fast-Path Klik Play:** Saat hanya `dolphin-endfield-bridge.exe` yang hilang sementara `Games.exe` + stamp utuh, sinkronisasi (`verify_existing_sha256 = false`) memulihkan bridge dari RAM dengan **0 request HTTP**; saat keduanya utuh, `ensure_endfield_runtime_for_launch` selesai instan 100% offline (`Ok(false)`).
4. **Ketiadaan *Double Error Toast* & Non-Fatal Sync:** Kegagalan `ensure_endfield_runtime_for_launch` saat Play mengembalikan `Err(...)` tanpa meng-emit `BackendEvent::Toast { is_error: true, .. }` dan tanpa file `.part`; kegagalan sinkronisasi saat `FreshInstall`/`VerifyRepair` hanya meng-emit 1 warning toast tanpa menggagalkan job file game utama.
5. **Konversi Path Wine & Isolasi Injeksi Argumen:** `unix_path_to_wine_z_drive` menolak path relatif, NUL byte, dan non-UTF-8; `prepare_endfield_launcher_bridge` mengolaps segmen `..` via `normalize_path` dan menempatkan seluruh `user_args` (termasuk `--parent evil.exe`) sesudah separator `"--"`.

---

## Peta Gelombang (Wave)

> **Catatan Isolasi Kompilasi Rust:** Dua task hanya dijalankan paralel jika menyentuh file berbeda **dan** berada pada crate (compilation unit) berbeda agar fase RED di satu crate tidak mematahkan kompilasi crate lain pada shared `.worktree`.

- **Wave 1:** Task 1 (`Cargo.toml` root + `crates/endfield-bridge/*`)
- **Wave 2 (Paralel lintas crate, setelah Wave 1 selesai):** Task 2 (`crates/storage/src/paths.rs`, `.github/workflows/release.yml`), Task 3 (`crates/game-cdn/*`)
- **Wave 3 (Setelah Wave 2 selesai):** Task 4 (`crates/backend-linux/src/state.rs`, `crates/backend-linux/src/lib.rs`)
- **Wave 4 (Setelah Wave 3 selesai):** Task 5 (`crates/backend-linux/src/ops/download_ops.rs`)
- **Wave 5 (Setelah Wave 4 selesai):** Task 6 (`crates/backend-linux/src/ops/launch_ops.rs`)
- **Wave 6 (Setelah Wave 5 selesai):** Task 7 (`crates/backend-linux/tests/endfield_runtime_sync.rs` + Verifikasi Akhir Workspace)

---

### Task 1: Crate `crates/endfield-bridge` (`#![no_std]` Win32 PE + `build.rs` + Host API) (Wave 1)

**Files (Kepemilikan Eksklusif):**
- Modify: `Cargo.toml`
- Create: `crates/endfield-bridge/Cargo.toml`
- Create: `crates/endfield-bridge/win32/kernel32.def`
- Create: `crates/endfield-bridge/win32/cmdline.rs`
- Create: `crates/endfield-bridge/win32/main.rs`
- Create: `crates/endfield-bridge/build.rs`
- Create: `crates/endfield-bridge/src/lib.rs`

**Kontrak Interface:**
- Mengonsumsi:
  - `dolphin_domain::BackendError`
  - `dolphin_storage::atomic_write_bytes(destination: &Path, content: &[u8]) -> std::io::Result<()>`
  - Workspace dependencies: `sha2`, `hex`, `tempfile` (dev-dep)
- Menghasilkan:
  - Workspace member `"crates/endfield-bridge"` dan `[workspace.dependencies]` entri `dolphin-endfield-bridge = { path = "crates/endfield-bridge" }` di root `Cargo.toml`.
  - API publik `dolphin_endfield_bridge`:
    - `pub const BRIDGE_EXE_NAME: &str = "dolphin-endfield-bridge.exe";`
    - `pub const BRIDGE_EXE_BYTES: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/dolphin-endfield-bridge.exe"));`
    - `pub const fn bridge_exe_size() -> u64`
    - `pub fn bridge_exe_sha256() -> &'static str` (64-char hex lowercase di-cache `OnceLock`)
    - `pub fn is_bridge_exe_valid(dir: &Path) -> bool` (cek regular file + ukuran + SHA256 terhadap `BRIDGE_EXE_BYTES`)
    - `pub fn materialize_bridge_exe(dir: &Path) -> Result<(PathBuf, bool), BackendError>` (menggunakan `dolphin_storage::atomic_write_bytes`; `Ok((path, false))` jika sudah valid, `Ok((path, true))` jika ditulis baru/diperbaiki)
  - Binary Win32 PE `$OUT_DIR/dolphin-endfield-bridge.exe` menerima CLI `--parent <Games.exe> --game <Endfield.exe> [-- <extra_args...>]`, menyuntikkan `-launcher_lang=en-us -launcher_sub_channel=6` sebelum `<extra_args...>`, memakai `CREATE_SUSPENDED` + `KillOnCloseJob` + `PROC_THREAD_ATTRIBUTE_PARENT_PROCESS`, early drop `game_thread` & `attrs` sebelum `WaitForSingleObject`, dan RAII cleanup sebelum `ExitProcess`.

**Detail Teknis Kritis:**
- `crates/endfield-bridge/win32/kernel32.def` wajib mengekspor tepat 14 simbol: `AssignProcessToJobObject`, `CloseHandle`, `CreateJobObjectW`, `CreateProcessW`, `DeleteProcThreadAttributeList`, `ExitProcess`, `GetCommandLineW`, `GetExitCodeProcess`, `InitializeProcThreadAttributeList`, `SetInformationJobObject`, `TerminateProcess`, `UpdateProcThreadAttribute`, `WaitForSingleObject`, `lstrlenW`.
- `crates/endfield-bridge/win32/cmdline.rs` tidak menaruh `#![no_std]` di baris atas agar bisa di-`#[path]` oleh `win32/main.rs` (`#![no_std]`) sekaligus `#[cfg(test)] #[path = "../win32/cmdline.rs"] mod cmdline;` di `src/lib.rs` (host Linux). Menyediakan `ERR_BAD_ARGS = 2`, `ERR_BUFFER_OVERFLOW = 3`, `WideBuf<N>`, `Win32CmdParser`, `wide_eq_ascii`, `parent_dir_slice`.
- `crates/endfield-bridge/win32/main.rs`:
  - Exit codes: `ERR_SPAWN_PARENT = 4`, `ERR_JOB_OBJECT = 5`, `ERR_ATTR_LIST = 6`, `ERR_SPAWN_GAME = 7`, panic handler = `101`.
  - Seluruh akses buffer `.bss` `static mut` (`ARG_SCRATCH`, `PARENT_EXE_BUF`, `PARENT_DIR_BUF`, `GAME_EXE_BUF`, `GAME_DIR_BUF`, `CMD_LINE_BUF`) wajib menggunakan `&raw mut ...` / `core::ptr::addr_of_mut!` sesuai Rust Edition 2024 `static_mut_refs`.
  - `mainCRTStartup() -> !` memanggil `fn run() -> Result<u32, u32>` lalu `ExitProcess(code)` agar seluruh `Drop` tereksekusi sebelum exit.
- `crates/endfield-bridge/build.rs`:
  - Bangun seluruh path dengan `PathBuf` dari `CARGO_MANIFEST_DIR` dan `OUT_DIR`.
  - Emit `cargo:rerun-if-changed` untuk `win32/main.rs`, `win32/cmdline.rs`, `win32/kernel32.def`, `build.rs`.
  - Jalankan `llvm-dlltool -m i386:x86-64 -d <def> -l <out_dir>/kernel32.lib`.
  - Jalankan `rustc` (`std::env::var_os("RUSTC")`) dengan `.env_remove("RUSTFLAGS").env_remove("CARGO_ENCODED_RUSTFLAGS")` dan argumen: `--edition 2024 --target x86_64-pc-windows-msvc -C opt-level=z -C lto=fat -C codegen-units=1 -C panic=abort -C strip=symbols -C linker=lld-link -C link-arg=/NODEFAULTLIB -C link-arg=/SUBSYSTEM:WINDOWS -C link-arg=/ENTRY:mainCRTStartup -C link-arg=/OPT:REF -C link-arg=/OPT:ICF -L native=<out_dir> -o <out_dir>/dolphin-endfield-bridge.exe`.

**Langkah Implementasi (TDD):**
- [ ] **Langkah 1 (RED):** Daftarkan `crates/endfield-bridge` di root `Cargo.toml`, buat `crates/endfield-bridge/Cargo.toml`, `win32/kernel32.def`, `win32/cmdline.rs`, `win32/main.rs`, dan `build.rs`, lalu buat `crates/endfield-bridge/src/lib.rs` dengan stub `todo!()` pada `bridge_exe_sha256`, `is_bridge_exe_valid`, dan `materialize_bridge_exe` beserta unit tests:
  - `embedded_bridge_is_valid_x86_64_pe` (cek `BRIDGE_EXE_BYTES` non-empty, signature `"MZ"`, offset `e_lfanew` → `"PE\0\0"`, machine `0x8664`, `bridge_exe_size() == BRIDGE_EXE_BYTES.len() as u64`, dan `bridge_exe_sha256()` panjang 64 lowercase hex).
  - `materialize_bridge_exe_writes_skips_and_recovers_from_corruption` (panggilan 1 `written == true`, panggilan 2 `written == false`, balik 1 byte di file disk → `is_bridge_exe_valid == false` → panggilan 3 `written == true` & byte kembali identik).
  - `cmdline_parser_handles_quoted_paths_escapes_and_separator` (parsing `--parent "z:\My Games\Games.exe" --game "z:\a\"b\\Endfield.exe" -- -popupwindow --parent evil.exe`).
  - `wide_buf_push_quoted_arg_roundtrips_and_guards_overflow` (roundtrip melalui `Win32CmdParser` + cek `Err(ERR_BUFFER_OVERFLOW)` saat kapasitas penuh, plus uji `wide_eq_ascii` dan `parent_dir_slice`).
- [ ] **Langkah 2 (Verifikasi RED):** Jalankan:
  `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test -p dolphin-endfield-bridge`
  → Expected: Kompilasi `build.rs` (Win32 PE) berhasil, tetapi tes gagal (FAIL) pada stub `todo!()`.
- [ ] **Langkah 3 (GREEN):** Implementasikan `bridge_exe_sha256()`, `is_bridge_exe_valid()`, dan `materialize_bridge_exe()` di `crates/endfield-bridge/src/lib.rs` (pakai `OnceLock`, `sha2::Sha256`, `hex::encode`, `dolphin_storage::atomic_write_bytes`).
- [ ] **Langkah 4 (Verifikasi GREEN):** Jalankan:
  - `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test -p dolphin-endfield-bridge` → Expected: PASS (0 gagal).
  - `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo clippy -p dolphin-endfield-bridge --all-targets -- -D warnings` → Expected: PASS (0 warning).

**Kriteria Selesai:**
- File `$OUT_DIR/dolphin-endfield-bridge.exe` terbangun bersih tanpa `mingw-w64`, berukuran ~5–8 KB, dan lolos verifikasi header PE x86-64.
- Seluruh unit test PE, materialisasi/korupsi, dan `win32/cmdline.rs` lulus 100%, serta `cargo clippy -p dolphin-endfield-bridge --all-targets -- -D warnings` bersih.

---

### Task 2: Path Runtime Storage & CI Toolchain `release.yml` (Wave 2 — Paralel dengan Task 3)

**Files (Kepemilikan Eksklusif):**
- Modify: `crates/storage/src/paths.rs`
- Modify: `.github/workflows/release.yml`

**Kontrak Interface:**
- Mengonsumsi: `LinuxDirs::runtime_dir(&self) -> PathBuf` (eksisting di `crates/storage/src/paths.rs`).
- Menghasilkan:
  - `impl LinuxDirs { pub fn endfield_launcher_dir(&self) -> PathBuf }` mengembalikan `self.runtime_dir().join("endfield-launcher")`.
  - `.github/workflows/release.yml` memasang target Rust `x86_64-pc-windows-msvc` dan paket apt `llvm`.

**Langkah Implementasi (TDD):**
- [ ] **Langkah 1 (RED):** Tambahkan unit test `endfield_launcher_dir_resolves_under_runtime_dir` pada `mod tests` di `crates/storage/src/paths.rs` yang memverifikasi `dirs.endfield_launcher_dir() == tmp.path().join("data/runtime/endfield-launcher")`.
- [ ] **Langkah 2 (Verifikasi RED):** Jalankan:
  `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test -p dolphin-storage endfield_launcher_dir_resolves_under_runtime_dir`
  → Expected: FAIL karena method `endfield_launcher_dir` belum ada.
- [ ] **Langkah 3 (GREEN):**
  - Tambahkan `pub fn endfield_launcher_dir(&self) -> PathBuf { self.runtime_dir().join("endfield-launcher") }` tepat setelah `nte_launcher_dir()` di `crates/storage/src/paths.rs`.
  - Perbarui `.github/workflows/release.yml`:
    - Tambahkan `with: { targets: x86_64-pc-windows-msvc }` pada step `Install Rust toolchain` (`dtolnay/rust-toolchain@stable`).
    - Tambahkan paket `llvm` pada perintah `sudo apt-get install` di step `Install Linux build dependencies`.
- [ ] **Langkah 4 (Verifikasi GREEN):** Jalankan:
  - `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test -p dolphin-storage` → Expected: PASS (0 gagal).
  - `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo clippy -p dolphin-storage --all-targets -- -D warnings` → Expected: PASS (0 warning).
  - Validasi sintaks YAML `.github/workflows/release.yml` dengan `python3 -c 'import yaml, pathlib; yaml.safe_load(pathlib.Path(".github/workflows/release.yml").read_text())'` (atau inspeksi langsung) dan pastikan `targets: x86_64-pc-windows-msvc` serta `llvm` tercantum.

**Kriteria Selesai:**
- `LinuxDirs::endfield_launcher_dir()` lulus unit test dan `cargo clippy -p dolphin-storage`.
- `.github/workflows/release.yml` valid YAML serta memiliki `targets: x86_64-pc-windows-msvc` dan paket `llvm`.

---

### Task 3: Modul CDN & Sinkronisasi Runtime Endfield di `crates/game-cdn` (Wave 2 — Paralel dengan Task 2)

**Files (Kepemilikan Eksklusif):**
- Modify: `crates/game-cdn/Cargo.toml`
- Create: `crates/game-cdn/src/endfield_launcher.rs`
- Modify: `crates/game-cdn/src/lib.rs`
- Test (Create): `crates/game-cdn/tests/endfield_launcher.rs`

**Kontrak Interface:**
- Mengonsumsi:
  - `dolphin_endfield_bridge::{BRIDGE_EXE_NAME, bridge_exe_sha256, bridge_exe_size, materialize_bridge_exe}` (dari Task 1)
  - `dolphin_domain::BackendError`
  - `dolphin_storage::atomic_write_bytes`
- Menghasilkan (di `crates/game-cdn/src/endfield_launcher.rs` & re-export eksplisit di `crates/game-cdn/src/lib.rs`):
  - Konstanta: `DEFAULT_HGSHIM_MANIFEST_URL`, `ENDFIELD_GAMES_EXE_NAME`, `ENDFIELD_BRIDGE_EXE_NAME`, `ENDFIELD_STAMP_FILENAME`, `MAX_GAMES_EXE_DOWNLOAD_BYTES`
  - Tipe: `EndfieldRuntimeSources` (dengan `Default`), `HgShimManifest`, `EndfieldRuntimeStamp` (`Serialize`, `Deserialize`), `EndfieldRuntimeSyncReport`, `EndfieldRuntimeSyncOutcome`
  - Fungsi publik:
    - `pub fn is_endfield_runtime_ready(runtime_dir: &Path) -> bool`
    - `pub fn parse_hgshim_manifest(raw_json: &str) -> Result<HgShimManifest, BackendError>`
    - `pub async fn resolve_hgshim_manifest(http: &reqwest::Client, manifest_url: &str) -> Result<HgShimManifest, BackendError>`
    - `pub async fn sync_endfield_launcher_runtime<FStop, FProgress>(http: &reqwest::Client, runtime_dir: &Path, sources: &EndfieldRuntimeSources, verify_existing_sha256: bool, should_stop: FStop, on_progress: FProgress) -> Result<EndfieldRuntimeSyncOutcome, BackendError>`

**Detail Algoritma & Kontrak Kritis:**
1. **`validate_runtime_url(url: &str, label: &str) -> Result<reqwest::Url, BackendError>`:**
   - Parse dengan `reqwest::Url::parse(url)`.
   - Ambil `host = parsed.host_str().ok_or_else(...)` (tolak jika kosong).
   - Terima `scheme == "https"`.
   - Untuk `scheme == "http"`, izinkan HANYA jika `host.eq_ignore_ascii_case("localhost")` atau `host.trim_start_matches('[').trim_end_matches(']').parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback())`.
   - Tolak semua kasus lain dengan `Err(BackendError::Validation(...))`.
   - Panggil ulang `validate_runtime_url(resp.url().as_str(), ...)` segera setelah `send().await` (baik pada `resolve_hgshim_manifest` maupun download `Games.exe`) untuk mencegah redirect `https -> http` non-loopback.
2. **`parse_hgshim_manifest(raw_json: &str)`:**
   - Deserialize `retcode`, `message`, `data.packages` (`package_name`, `version`, `zip_sha256`, `size`, `raw_url`, `file_list`).
   - Wajib: `retcode == 0`, `data.is_some()`, ada package dengan `package_name.eq_ignore_ascii_case("hgshim")` yang memuat `"Games.exe"` pada `file_list` (case-insensitive), `version.trim()` non-empty, `raw_url` lolos `validate_runtime_url`, `zip_sha256` tepat 64 hex valid (normalisasi lowercase), `0 < size <= MAX_GAMES_EXE_DOWNLOAD_BYTES`.
   - Bentuk `games_exe_url = format!("{}/{}", raw_url.trim_end_matches('/'), ENDFIELD_GAMES_EXE_NAME)` dan validasi ulang dengan `validate_runtime_url`.
3. **`is_endfield_runtime_ready(runtime_dir: &Path) -> bool`:**
   - Cek metadata regular file (`is_file()`) `Games.exe` & `dolphin-endfield-bridge.exe`.
   - Baca & parse `.endfield-launcher-version.json` sebagai `EndfieldRuntimeStamp`.
   - Verifikasi: `stamp.hgshim_version.trim()` non-empty, `stamp.games_exe_sha256` 64-hex valid, `stamp.games_exe_size > 0 && stamp.games_exe_size == games_meta.len()`, `stamp.bridge_exe_sha256.eq_ignore_ascii_case(bridge_exe_sha256())`, `stamp.bridge_exe_size == bridge_exe_size() && stamp.bridge_exe_size == bridge_meta.len()`.
4. **`sync_endfield_launcher_runtime` (tanpa `tokio/fs`, semua I/O disk di `spawn_blocking`):**
   - Cek `should_stop()` di awal → `Ok(Interrupted)`.
   - Materialisasi `dolphin-endfield-bridge.exe` via `spawn_blocking(|| materialize_bridge_exe(&dir))` → `bridge_exe_updated`.
   - Jalur fast-skip parsial (`!verify_existing_sha256`): bila `Games.exe` regular file (`len > 0`) DAN stamp valid dengan `stamp.games_exe_size == len`, skip `resolve_hgshim_manifest` & download, langsung perbarui stamp di `spawn_blocking` lalu kembalikan `Completed` (`games_exe_downloaded: false`, `bytes_downloaded: 0`).
   - Jalur verifikasi/unduh: panggil `resolve_hgshim_manifest` (total timeout 15s). Bila `Games.exe` ada dengan ukuran `== manifest.games_exe_size`, hitung SHA256 via `spawn_blocking`; jika cocok → skip download.
   - Jika perlu download:
     - `tokio::time::timeout(Duration::from_secs(30), http.get(&manifest.games_exe_url).send()).await`.
     - Validasi `resp.url().as_str()` pasca-redirect & `resp.status().is_success()`, cek `content_length()` tidak melebihi `manifest.games_exe_size` / `MAX_GAMES_EXE_DOWNLOAD_BYTES`.
     - Buat file `.part` unik (`Games.exe.<pid>-<atomic_seq>.part`) dalam `spawn_blocking`, bungkus path di RAII `PartFileGuard` pada scope async pemilik.
     - Loop `tokio::time::timeout(Duration::from_secs(30), resp.chunk()).await`: cek `should_stop()`, cek `total_written > manifest.games_exe_size || total_written > MAX_GAMES_EXE_DOWNLOAD_BYTES` (early-abort `Err(BackendError::Validation)`), tulis chunk via `spawn_blocking` + update SHA256 hasher, panggil `on_progress(total_written, manifest.games_exe_size)`.
     - Verifikasi `total_written == manifest.games_exe_size` dan digest SHA256 cocok persis `manifest.games_exe_sha256`.
     - Di dalam `spawn_blocking`: `flush()`, `sync_all()`, `drop(file)`, `std::fs::rename(&part_path, &games_exe_path)`.
     - Panggil `part_guard.disarm()` pasca rename sukses.
   - Tulis `EndfieldRuntimeStamp` ke `.endfield-launcher-version.json` via `spawn_blocking(|| atomic_write_bytes(...))` hanya setelah kedua file valid.

**Langkah Implementasi (TDD):**
- [ ] **Langkah 1 (RED):**
  - Tambahkan `dolphin-endfield-bridge = { workspace = true }` dan `sha2 = { workspace = true }` ke `crates/game-cdn/Cargo.toml`.
  - Buat skeleton `crates/game-cdn/src/endfield_launcher.rs` dengan seluruh konstanta, struct/enum, dan stub fungsi publik `todo!()`, lalu ekspos di `crates/game-cdn/src/lib.rs` (modul + re-export eksplisit).
  - Buat `crates/game-cdn/tests/endfield_launcher.rs` berisi integration tests mock HTTP loopback (`127.0.0.1`) untuk:
    1. `parse_hgshim_manifest_builds_games_exe_url_and_rejects_invalid_cases` (valid → `{raw_url}/Games.exe`, reject `retcode != 0`, `version` kosong, `file_list` tanpa `Games.exe`, `zip_sha256` invalid, `size == 0`, `size > MAX_GAMES_EXE_DOWNLOAD_BYTES`, `http://` non-loopback, `file://`).
    2. `sync_happy_path_idempotency_and_offline_bridge_recovery` (materialize bridge + unduh `Games.exe` + tulis stamp → `is_endfield_runtime_ready == true`; panggilan ke-2 `verify_existing_sha256 = true` → 0 unduhan ulang; hapus hanya `dolphin-endfield-bridge.exe` lalu matikan mock server & panggil `verify_existing_sha256 = false` → `Ok(Completed)` dengan `bridge_exe_updated == true`, `games_exe_downloaded == false`, 0 request HTTP).
    3. `sync_recovers_missing_stamp_without_redownloading_valid_games_exe` (hapus `.endfield-launcher-version.json` → cocokkan SHA256 lokal, `games_exe_downloaded == false`, stamp ditulis ulang).
    4. `sync_handles_version_update_and_same_size_corruption_on_verify` (update versi `1.0.0 -> 1.1.0` mengunduh ulang; ubah 1 byte pada `Games.exe` tanpa mengubah panjang lalu jalankan `verify_existing_sha256 = true` → pulih).
    5. `sync_rejects_sha256_mismatch_oversize_stream_and_non_loopback_redirect` (SHA256 mismatch gagal tanpa menimpa file/stamp; stream melebihi `manifest.games_exe_size` berhenti early-abort; redirect `302 -> http://example.com/Games.exe` ditolak oleh validasi pasca-redirect).
    6. `sync_cleans_up_part_file_on_cancel_and_future_drop` (saat `should_stop()` jadi `true` di tengah streaming DAN saat future di-drop paksa oleh `tokio::select!`, 0 file `.part` tersisa di `runtime_dir`).
- [ ] **Langkah 2 (Verifikasi RED):** Jalankan:
  `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test -p dolphin-game-cdn --test endfield_launcher`
  → Expected: FAIL pada stub `todo!()`.
- [ ] **Langkah 3 (GREEN):** Implementasikan penuh `crates/game-cdn/src/endfield_launcher.rs` sesuai kontrak & detail algoritma di atas.
- [ ] **Langkah 4 (Verifikasi GREEN):** Jalankan:
  - `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test -p dolphin-game-cdn` → Expected: PASS (0 gagal).
  - `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo clippy -p dolphin-game-cdn --all-targets -- -D warnings` → Expected: PASS (0 warning).

**Kriteria Selesai:**
- Semua 6 kelompok tes di `crates/game-cdn/tests/endfield_launcher.rs` lulus 100%, tidak ada penggunaan `tokio::fs`, tidak ada `RequestBuilder::timeout`, dan `cargo clippy -p dolphin-game-cdn --all-targets -- -D warnings` bersih.

---

### Task 4: State Lock, Runtime Sources, & Konstruktor Uji `crates/backend-linux` (Wave 3)

**Files (Kepemilikan Eksklusif):**
- Modify: `crates/backend-linux/src/state.rs`
- Modify: `crates/backend-linux/src/lib.rs`

**Kontrak Interface:**
- Mengonsumsi: `crate::game_cdn::endfield_launcher::EndfieldRuntimeSources` (dari Task 3).
- Menghasilkan:
  - Field baru pada `LinuxBackendInner` (`crates/backend-linux/src/state.rs`):
    - `pub(crate) endfield_runtime_lock: tokio::sync::Mutex<()>`
    - `pub(crate) endfield_runtime_sources: crate::game_cdn::endfield_launcher::EndfieldRuntimeSources`
  - Konstruktor baru pada `impl LinuxBackend` (`crates/backend-linux/src/lib.rs`):
    ```rust
    #[doc(hidden)]
    pub fn with_config_registry_and_endfield_sources(
        config: LinuxBackendConfig,
        manifest_registry: game_manifest::GameManifestRegistry,
        endfield_runtime_sources: game_cdn::endfield_launcher::EndfieldRuntimeSources,
    ) -> Result<Self, BackendError>
    ```
  - `with_config_and_registry` mendelegasikan langsung ke `with_config_registry_and_endfield_sources(..., EndfieldRuntimeSources::default())`.

**Langkah Implementasi (TDD):**
- [ ] **Langkah 1 (RED):** Tambahkan unit test di `crates/backend-linux/src/lib.rs` (`#[cfg(test)] mod endfield_state_tests`) yang membangun `LinuxBackend::with_config_registry_and_endfield_sources(...)` dengan URL custom dan memverifikasi `backend.inner.endfield_runtime_sources.hgshim_manifest_url` cocok serta `endfield_runtime_lock.try_lock().is_ok()`.
- [ ] **Langkah 2 (Verifikasi RED):** Jalankan:
  `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test -p dolphin-backend-linux --lib endfield_state_tests`
  → Expected: FAIL karena field & konstruktor belum ada.
- [ ] **Langkah 3 (GREEN):** Tambahkan kedua field di `crates/backend-linux/src/state.rs` dan implementasikan `with_config_registry_and_endfield_sources` + delegasi `with_config_and_registry` di `crates/backend-linux/src/lib.rs`.
- [ ] **Langkah 4 (Verifikasi GREEN):** Jalankan:
  - `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test -p dolphin-backend-linux --lib endfield_state_tests` → Expected: PASS (0 gagal).
  - `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo clippy -p dolphin-backend-linux --all-targets -- -D warnings` → Expected: PASS (0 warning).

**Kriteria Selesai:**
- `LinuxBackendInner` memiliki `endfield_runtime_lock` & `endfield_runtime_sources`, konstruktor baru berfungsi, dan tidak ada regresi kompilasi/clippy di `dolphin-backend-linux`.

---

### Task 5: Sinkronisasi Non-Fatal Runtime Endfield pada Install / Update / Verify (`download_ops.rs`) (Wave 4)

**Files (Kepemilikan Eksklusif):**
- Modify: `crates/backend-linux/src/ops/download_ops.rs`

**Kontrak Interface:**
- Mengonsumsi:
  - `LinuxDirs::endfield_launcher_dir()` (Task 2)
  - `crate::game_cdn::endfield_launcher::{EndfieldRuntimeSyncOutcome, sync_endfield_launcher_runtime}` (Task 3)
  - `LinuxBackendInner::{endfield_runtime_lock, endfield_runtime_sources}` (Task 4)
- Menghasilkan:
  - `pub fn should_sync_endfield_runtime(game_id: &str, mode: game_downloader::GameDownloadMode) -> bool`
    - Mengembalikan `true` HANYA jika `game_id.eq_ignore_ascii_case("endfield")` dan `mode` adalah salah satu dari `FreshInstall`, `Update`, `VerifyRepair`, atau `VerifyCoreOnly`.
  - `pub(crate) async fn run_endfield_runtime_sync_step(inner: &Arc<LinuxBackendInner>, job_id: &JobId, ctrl: &Arc<dolphin_queue_engine::JobControl>) -> Result<crate::game_cdn::endfield_launcher::EndfieldRuntimeSyncOutcome, BackendError>`
    - Mengunci `let _guard = inner.endfield_runtime_lock.lock().await;`.
    - Memanggil `sync_endfield_launcher_runtime(&inner.http, &runtime_dir, &inner.endfield_runtime_sources, true, ...)` dengan `should_stop` memeriksa `ctrl.is_cancelled() || ctrl.is_paused()` dan progress throttled `>= 100 ms` ke `inner.queue.update_progress(...)`.
  - Wiring di `spawn_game_download_task_with_control` tepat setelah blok `if should_sync_nte_runtime(&spec.game_id, mode)`:
    - Jalankan `run_endfield_runtime_sync_step` di dalam `tokio::select!` terhadap `ctrl.cancelled()`.
    - Jika `ctrl.is_cancelled()` atau `ctrl.is_paused()`, tangani sama persis seperti cabang NTE eksisting.
    - `Ok(EndfieldRuntimeSyncOutcome::Completed(_))` → lanjut ke job game utama.
    - `Ok(EndfieldRuntimeSyncOutcome::Interrupted)` → `inner.download_slots.notify.notify_waiters(); continue;`.
    - `Err(err)` → **NON-FATAL**: `inner.emit(BackendEvent::error_toast("Warning: failed syncing Arknights: Endfield launch runtime (will retry on Play)".to_string(), err.to_string()));` lalu **LANJUT** ke `run_game_download_job_with_shared(...)` tanpa `return` dan tanpa `fail_or_remove`.

**Langkah Implementasi (TDD):**
- [ ] **Langkah 1 (RED):** Tambahkan `#[cfg(test)] mod endfield_download_ops_tests` di `crates/backend-linux/src/ops/download_ops.rs` untuk menguji `should_sync_endfield_runtime`:
  - `true` untuk `("endfield", FreshInstall | Update | VerifyRepair | VerifyCoreOnly)` dan `("ENDFIELD", FreshInstall)`.
  - `false` untuk `("endfield", PackInstall | PackRepair)` serta untuk game lain (`"wuwa"`, `"nte"`, `"genshin"` pada `FreshInstall`).
- [ ] **Langkah 2 (Verifikasi RED):** Jalankan:
  `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test -p dolphin-backend-linux --lib endfield_download_ops_tests`
  → Expected: FAIL karena `should_sync_endfield_runtime` belum ada.
- [ ] **Langkah 3 (GREEN):** Implementasikan `should_sync_endfield_runtime`, `run_endfield_runtime_sync_step`, dan wiring non-fatal di `spawn_game_download_task_with_control` pada `crates/backend-linux/src/ops/download_ops.rs`.
- [ ] **Langkah 4 (Verifikasi GREEN):** Jalankan:
  - `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test -p dolphin-backend-linux --lib endfield_download_ops_tests` → Expected: PASS (0 gagal).
  - `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo clippy -p dolphin-backend-linux --all-targets -- -D warnings` → Expected: PASS (0 warning).

**Kriteria Selesai:**
- `should_sync_endfield_runtime` dan `run_endfield_runtime_sync_step` terpasang bersih, cabang error bersifat non-fatal (tidak membatalkan job game utama), dan clippy bersih.

---

### Task 6: Fast-Check, Auto-Prepare Background, & Bridge Launch Wiring (`launch_ops.rs`) (Wave 5)

**Files (Kepemilikan Eksklusif):**
- Modify: `crates/backend-linux/src/ops/launch_ops.rs`

**Kontrak Interface:**
- Mengonsumsi:
  - `LinuxDirs::endfield_launcher_dir()` (Task 2)
  - `dolphin_storage::normalize_path` (eksisting)
  - `crate::game_cdn::endfield_launcher::{ENDFIELD_BRIDGE_EXE_NAME, ENDFIELD_GAMES_EXE_NAME, EndfieldRuntimeSyncOutcome, is_endfield_runtime_ready, sync_endfield_launcher_runtime}` (Task 3)
  - `LinuxBackendInner::{endfield_runtime_lock, endfield_runtime_sources}` (Task 4)
- Menghasilkan:
  - `pub(crate) fn is_endfield_main_exe(executable_path: &Path) -> bool` (`file_name()` == `"endfield.exe"`, case-insensitive).
  - `pub(crate) fn unix_path_to_wine_z_drive(path: &Path) -> Result<String, BackendError>`:
    - Tolak path non-UTF-8, NUL byte (`'\0'`), dan path relatif (`!raw.starts_with('/')`) dengan `Err(BackendError::Validation(...))`.
    - Konversi `/` menjadi `\` dengan awalan `z:` (contoh: `/games/Endfield.exe` → `z:\games\Endfield.exe`).
  - `pub(crate) struct EndfieldBridgeLaunchTarget { pub executable: PathBuf, pub working_dir: PathBuf, pub args: Vec<String> }`.
  - `pub(crate) fn prepare_endfield_launcher_bridge(endfield_launcher_dir: &Path, executable_path: &Path, user_args: &[String]) -> Result<Option<EndfieldBridgeLaunchTarget>, BackendError>`:
    - Jika `!is_endfield_main_exe(executable_path)` → `Ok(None)`.
    - Cek regular file `dolphin-endfield-bridge.exe` & `Games.exe` di `endfield_launcher_dir`; bila hilang → `Err(BackendError::Validation(...))`.
    - Normalisasi `games_exe` dan `executable_path`: `std::path::absolute(...)` → `dolphin_storage::normalize_path(...)` → `unix_path_to_wine_z_drive(...)`.
    - Bangun `args`: `["--parent", z_games_exe, "--game", z_endfield_exe]` + jika `!user_args.is_empty()` → `["--", user_args...]`.
    - `working_dir` = `executable_path.parent().unwrap_or_else(|| Path::new(".")).to_path_buf()`.
    - Kembalikan `Ok(Some(EndfieldBridgeLaunchTarget { executable: bridge_exe, working_dir, args }))`.
  - `pub(crate) async fn ensure_endfield_runtime_for_launch(inner: &Arc<LinuxBackendInner>) -> Result<bool, BackendError>`:
    - Fast-check `is_endfield_runtime_ready` di dalam `tokio::task::spawn_blocking` → jika `true`, return `Ok(false)`.
    - Kunci `let _guard = inner.endfield_runtime_lock.lock().await;` lalu double-check `is_endfield_runtime_ready` di dalam `spawn_blocking` → jika `true`, return `Ok(false)`.
    - Emit `BackendEvent::info_toast("Preparing Arknights: Endfield launch runtime...".to_string())`.
    - Panggil `sync_endfield_launcher_runtime(&inner.http, &endfield_dir, &inner.endfield_runtime_sources, false, || false, |_, _| {}).await`:
      - `Ok(Completed(report))` → `Ok(report.games_exe_downloaded || report.bridge_exe_updated)`
      - `Ok(Interrupted)` → `Err(BackendError::Runtime("Endfield runtime preparation was interrupted".to_string()))`
      - `Err(err)` → return `Err(err)` **tanpa** `inner.emit(BackendEvent::error_toast(...))`!
  - `#[doc(hidden)] pub fn test_ensure_endfield_runtime_for_launch(&self) -> BackendFuture<Result<bool, BackendError>>` pada `impl LinuxBackend` (membungkus `self.bridge(|inner| async move { ensure_endfield_runtime_for_launch(&inner).await })`).
  - Wiring di `trigger_game_action_impl` (cabang `GameAction::Launch`):
    - Jika `inst.game_id.eq_ignore_ascii_case("nte")` → alur NTE eksisting (`tracked_child_exe = Some(...)`).
    - Else jika `inst.game_id.eq_ignore_ascii_case("endfield") && is_endfield_main_exe(&raw_executable)`:
      - `ensure_endfield_runtime_for_launch(&inner).await?;`
      - Panggil `prepare_endfield_launcher_bridge(&inner.config.dirs.endfield_launcher_dir(), &raw_executable, &user_args)?` → gunakan `(bridge.executable, bridge.working_dir, bridge.args, None)`.
    - Else → alur standar eksisting (tidak berubah).

**Langkah Implementasi (TDD):**
- [ ] **Langkah 1 (RED):** Tambahkan unit tests di `mod tests` pada `crates/backend-linux/src/ops/launch_ops.rs`:
  - `unix_path_to_wine_z_drive_converts_and_rejects_invalid_paths` (path standar, path dengan spasi, tolak relatif `"games/Endfield.exe"`, tolak NUL byte `"/games/\0Endfield.exe"`, dan tolak non-UTF-8 via `OsStrExt::from_bytes(b"/games/\xff/Endfield.exe")`).
  - `prepare_endfield_bridge_builds_args_normalizes_dotdot_and_isolates_user_args` (tanpa `user_args`; dengan `user_args = ["-popupwindow", "--parent", "evil.exe"]` → semua berada sesudah `"--"`; path dengan segmen `..` seperti `dir/sub/../Endfield.exe` terkolaps bersih tanpa `..` di `z:\...`).
  - `prepare_endfield_bridge_skips_custom_exe_and_errors_when_runtime_missing` (executable kustom `CustomTool.exe` → `Ok(None)`; runtime hilang → `Err(BackendError::Validation(_))`).
- [ ] **Langkah 2 (Verifikasi RED):** Jalankan:
  `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test -p dolphin-backend-linux --lib endfield`
  → Expected: FAIL karena fungsi helper & `EndfieldBridgeLaunchTarget` belum ada.
- [ ] **Langkah 3 (GREEN):** Implementasikan seluruh fungsi helper, `ensure_endfield_runtime_for_launch`, `test_ensure_endfield_runtime_for_launch`, dan wiring pada `trigger_game_action_impl` di `crates/backend-linux/src/ops/launch_ops.rs`.
- [ ] **Langkah 4 (Verifikasi GREEN):** Jalankan:
  - `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test -p dolphin-backend-linux --lib` → Expected: PASS (0 gagal).
  - `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo clippy -p dolphin-backend-linux --all-targets -- -D warnings` → Expected: PASS (0 warning).

**Kriteria Selesai:**
- Semua unit test `launch_ops.rs` (termasuk tes NTE & WuWa eksisting) lulus 100%, `ensure_endfield_runtime_for_launch` tidak memancarkan error toast manual, dan `tracked_child_exe` bernilai `None` untuk Endfield.

---

### Task 7: Integration Tests E2E `backend-linux` & Verifikasi Akhir Workspace (Wave 6)

**Files (Kepemilikan Eksklusif):**
- Test (Create): `crates/backend-linux/tests/endfield_runtime_sync.rs`

**Kontrak Interface:**
- Mengonsumsi:
  - `LinuxBackend::with_config_registry_and_endfield_sources` (Task 4)
  - `LinuxBackend::test_ensure_endfield_runtime_for_launch` (Task 6)
  - `dolphin_backend_linux::ops::download_ops::should_sync_endfield_runtime` (Task 5)
  - `dolphin_backend_linux::game_cdn::endfield_launcher::{ENDFIELD_BRIDGE_EXE_NAME, ENDFIELD_GAMES_EXE_NAME, ENDFIELD_STAMP_FILENAME, EndfieldRuntimeSources, is_endfield_runtime_ready}` (Task 3)
  - `dolphin_backend_api::LauncherBackend` (`subscribe_events`, `add_install`, `verify_install`)
- Menghasilkan:
  - Suite integration test E2E di `crates/backend-linux/tests/endfield_runtime_sync.rs` dan bukti lulus bersih penuh seluruh workspace.

**Langkah Implementasi (TDD):**
- [ ] **Langkah 1 (RED / Tulis Suite E2E):** Buat `crates/backend-linux/tests/endfield_runtime_sync.rs` dengan mock HTTP server lokal (`127.0.0.1`) yang mencakup 4 skenario E2E:
  1. `ensure_runtime_on_play_auto_downloads_then_uses_offline_fast_path`:
     - Saat `endfield-launcher/` kosong, `backend.test_ensure_endfield_runtime_for_launch().await` → `Ok(true)`, file `dolphin-endfield-bridge.exe`, `Games.exe`, dan `.endfield-launcher-version.json` tercipta valid (`is_endfield_runtime_ready == true`), serta tepat 1 `BackendEvent::Toast { is_error: false, .. }` ter-emit.
     - Matikan mock server, panggil lagi `test_ensure_endfield_runtime_for_launch().await` → `Ok(false)` (100% offline fast-path) dan 0 toast baru.
  2. `ensure_runtime_on_play_offline_failure_leaves_no_part_and_no_error_toast`:
     - Arahkan `EndfieldRuntimeSources` ke port loopback yang tidak melayani / mengembalikan HTTP 500 saat `Games.exe` belum ada.
     - `test_ensure_endfield_runtime_for_launch().await` → `Err(_)`, tidak ada file `*.part` di `endfield_launcher_dir()`, dan **0 `BackendEvent::Toast { is_error: true, .. }`** di channel subscriber (verifikasi bebas *double error toast*).
  3. `fresh_install_syncs_endfield_runtime_alongside_game_files`:
     - Registrasikan mock `GameManifestRegistry` untuk `"endfield"` (`ManifestProviderKind::GryphlineCdn`, 1 zip store valid berisi `Endfield.exe`) dan mock `hgshim.json` + `Games.exe`.
     - Jalankan `add_install` (`CreateInstallRequest` dengan `download_now: true`, mengikuti pola `crates/backend-linux/tests/nte_runtime_sync.rs`) hingga job selesai (`QueueUpdated` idle) → verifikasi `is_endfield_runtime_ready(&dirs.endfield_launcher_dir()) == true` dan `Endfield.exe` terpasang.
  4. `fresh_install_treats_hgshim_failure_as_non_fatal_and_completes_game_job`:
     - Mock Gryphline game zip sukses 200 OK, tetapi mock `hgshim.json` mengembalikan HTTP 500.
     - Jalankan `add_install` (`download_now: true`) hingga job selesai → verifikasi ada 1 `BackendEvent::Toast { is_error: true, message, .. }` dengan `message` memuat `"Warning: failed syncing Arknights: Endfield launch runtime"`, **DAN** instalasi game utama tetap selesai sukses (`Endfield.exe` ada di disk).
- [ ] **Langkah 2 (Verifikasi Suite E2E):** Jalankan:
  `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test -p dolphin-backend-linux --test endfield_runtime_sync`
  → Expected: PASS (4/4 lulus, 0 gagal). Jika ada perilaku aktual yang menyimpang dari spesifikasi, perbaiki sebelum lanjut ke Langkah 3.
- [ ] **Langkah 3 (Verifikasi Penuh Workspace):** Jalankan:
  - `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo clippy --workspace --all-targets -- -D warnings` → Expected: PASS (0 warning).
  - `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test --workspace` → Expected: PASS (seluruh crate workspace 0 gagal).

**Kriteria Selesai:**
- Keempat skenario E2E di `crates/backend-linux/tests/endfield_runtime_sync.rs` lulus 100%.
- Seluruh workspace `dolphin-launcher` bersih pada `cargo clippy --workspace --all-targets -- -D warnings` dan lulus 100% pada `cargo test --workspace`.
