# Desain NTE Background Launcher Bridge (OneSDK Official Runtime)

Tanggal: 2026-11-30  
Status: Siap Review Pengguna (sudah lolos Builder Check)  
Repositori: `budicuy/dolphin-launcher`  
Branch Eksekusi: `.worktrees/feat-nte-launcher-bridge` (`feat/nte-launcher-bridge`)

---

## 1. Tujuan & Latar Belakang

Saat meluncurkan *Neverness to Everness* (`nte`) langsung melalui `HTGame.exe` dari file hasil unduhan CDN `ResList.bin`, game berhasil membuka menu utama tetapi tombol **Login** tidak berfungsi dengan error:

```text
LogOneSDKUtil: Error: OneSDK init fail : init failed
LogHTGame: Error: TryLogin UHTOneSDKUtil is inited false!
```

Hasil investigasi biner dan *spike* langsung membuktikan akar masalahnya:
1. `WPGlobalSDK_64.dll` dan `WPLauncherSDK_64.dll` di folder game hanyalah proxy DLL yang membaca env var `ArcGameSDKSharePath` / shared memory `ArcGameSDKDLLPathShareMemory` lalu memuat `WPGameClientSDK_64.dll`.
2. `WPGameClientSDK_64.dll` sendiri adalah Named Pipe IPC client (`\\.\PIPE\*`, `Global\ArcGame_ShareMem_*`) tanpa kode HTTP maupun browser; saat tombol **Login** ditekan (`global_LoginBySdkView`), ia mengirim pesan `SendMessageToHost` ke proses host official launcher **`NTEGlobalGame.exe`** yang merender jendela login CEF (`NTEGlobalBrowser.exe` + `libcef.dll` + `GlobalLoginHelper.exe`) dan mengembalikan token sesi ke `HTGame.exe`.
3. *Spike* langsung membuktikan bahwa meluncurkan `NTEGlobalGame.exe /launcher /directly /autoplay` dari runtime resmi (`Version.ini` → `AllFiles.xml`) dengan symlink `Client -> <install_path>/Client` langsung mendeteksi 93 GB game tanpa unduh ulang, menyembunyikan jendela launcher resmi ke background (`hide launcher after game attached`), menyambungkan Named Pipe OneSDK (`sdkversion:2.0.9.0`), dan membuka jendela Login (Email / Facebook / Google) dengan normal di bawah Dolphin Proton.

Tujuan fitur ini adalah mengintegrasikan **NTE Background Launcher Bridge** secara bersih, aman, dan terkelola penuh ke Dolphin Launcher.

---

## 2. Goals, Non-Goals, & Anti-Goals

### Goals
1. **Runtime terpusat & bersih:** Menyimpan runtime resmi launcher NTE Global di `$XDG_DATA_HOME/dolphin-launcher/runtime/nte-launcher/NTEGlobal/` (sudah tercakup dalam pembersihan `--uninstall --purge-data`), tanpa menaruh satu pun file tambahan di dalam folder game 93 GB milik pengguna maupun meng-commit binary proprietary ke repo GitHub.
2. **Sinkronisasi otomatis saat Install, Update, & Verify/Repair NTE (Fail-Fast sebelum payload 93 GB):** Pada setiap job `FreshInstall`, `Update`, `Verify`, atau `VerifyCoreOnly` untuk `game_id == "nte"`, Dolphin Launcher mengunduh & memverifikasi (size + MD5 penuh per-file) file runtime `NTEGlobal` dari `Version.ini` → `AllFiles.xml` (melewati `/screenrecord/` dan `/driver/`) **sebelum** menjalankan `run_game_download_job_with_shared`, lengkap dengan progres di Queue Engine & Dynamic Island serta dukungan pause/cancel yang bersih tanpa risiko file game 93 GB yatim (*orphan*) atau re-hash ulang 93 GB.
3. **Peluncuran pass-through di background:** Saat user meluncurkan NTE (`HTGame.exe`), Dolphin Launcher memverifikasi kesiapan `runtime/nte-launcher/NTEGlobal/NTEGlobalGame.exe`, memperbarui symlink `runtime/nte-launcher/Client -> <install_path>/Client`, lalu menjalankan `NTEGlobalGame.exe /launcher /directly /autoplay`.
4. **Pembersihan otomatis proses background launcher lintas mode (`KeepOpen`, `SystemTray`, & sesi pulihan):** Ketika proses anak `HTGame.exe` sudah terdeteksi hidup lalu keluar, Dolphin Launcher otomatis mematikan proses background `NTEGlobalGame.exe`, `NTEGlobalBrowser.exe`, dan `NTEGlobalWebBooster.exe` dalam sesi tersebut — baik saat jendela launcher tetap terbuka (`KeepOpen`), saat mengecil ke system tray (mode default `SystemTray`), maupun setelah user klik **Show Launcher** / restart launcher (`attach_persisted_session`) — sehingga status launcher langsung kembali `Idle` / jendela otomatis muncul kembali tanpa proses nyangkut dan tanpa toast error palsu.
5. **Pesan error informatif untuk instalasi lama:** Jika pengguna sudah memiliki instalasi NTE sebelum fitur ini (runtime `nte-launcher` belum terpasang) dan langsung menekan **Play**, backend mengembalikan error validasi yang jelas mengarahkan pengguna untuk menjalankan **Verify & Repair** pada NTE.

### Non-Goals
- **Tidak** menambahkan logika khusus Window Manager (seperti `hyprctl`, floating rule Hyprland, atau Wine Virtual Desktop) untuk mengatur posisi jendela popup Login `NTEGlobalGame` — menjaga kode tetap bersih dan netral WM (integrasi Gamescope akan ditangani di proyek terpisah).
- **Tidak** menambahkan daemon watchdog terpisah / mode CLI baru khusus untuk `AfterLaunchAction::ExitLauncher` (di mode `ExitLauncher` tidak ada proses Dolphin yang tersisa untuk mengawasi `HTGame.exe`; auto-teardown menjadi batasan terdokumentasi khusus mode `ExitLauncher`, sementara mode default `SystemTray` dan `KeepOpen` bekerja penuh).
- **Tidak** men-download runtime `nte-launcher` saat tombol **Play** ditekan (keputusan pengguna: khusus di alur Fresh Install / Update / Verify & Repair).
- **Tidak** mengubah cara peluncuran game lain (`genshin`, `hsr`, `zzz`, `wuwa`, `hi3`, `pgr`, `endfield`, maupun local games).
- **Tidak** merekayasa ulang atau memalsukan protokol Named Pipe / DLL OneSDK (tetap memakai binary resmi bertanda tangan digital Perfect World demi keamanan akun & AntiCheatExpert).

### Anti-Goals
- **Jangan** memindahkan, menyalin, atau memodifikasi isi folder `/mnt/hdd_data/games/nte/Client` — hanya gunakan symlink read-only `runtime/nte-launcher/Client -> <install_path>/Client`.
- **Jangan** membiarkan `NTEGlobalGame.exe` hidup selamanya di background setelah `HTGame.exe` ditutup, yang akan membuat tombol Play macet di status `Running`.
- **Jangan** menghapus file `UserData/` (cache sesi akun, `globalconfig.txt`, `cef_cache_0`) milik `NTEGlobal` ketika melakukan update atau repair runtime `NTEGlobal` (supaya user tidak dipaksa login ulang setiap kali Verify/Repair!).
- **Jangan** memicu toast error / crash palsu ketika `NTEGlobalGame.exe` dimatikan secara terencana oleh watcher setelah `HTGame.exe` keluar normal.

---

## 3. Batasan & Kendala (Constraints)

1. **Endpoint resmi & Mirror Failover:**
   - Primary `Version.ini`: `https://ntecdn2.perfectworld.com/hd/publish_PC/launcher/Version.ini`
   - Secondary `Version.ini`: `https://ntecdn1.perfectworld.com/hd/publish_PC/launcher/Version.ini`
   - Wajib menyertakan header `Referer: https://nte.perfectworld.com/` dan failover antar mirror (`ntecdn2` ↔ `ntecdn1`) ketika terjadi TLS reset / error jaringan (terbukti saat *spike*, `ntecdn1` sesekali mereset koneksi).
2. **Keamanan path & ekstraksi ZIP:** Setiap path dari `AllFiles.xml` wajib melewati `dolphin_storage::validate_safe_relative_path` (menolak `..`, path absolut, dan symlink) sebelum diekstrak ke `runtime/nte-launcher/NTEGlobal/`.
3. **Verifikasi integritas & skip file terpasang:** Hanya mengunduh ulang file yang belum ada, ukurannya tidak cocok, atau MD5-nya tidak cocok dengan atribut `Checksum` pada `AllFiles.xml` (jadi Verify/Repair kedua hanya memakan ~1 detik jika runtime sudah up-to-date!).
4. **Filter komponen opsional yang tidak dibutuhkan di Linux:** Melewati entri `AllFiles.xml` dengan prefix `/screenrecord/` (~35 MB fitur perekam layar Qt6/FFmpeg) dan `/driver/` (driver kernel `.sys` Windows).
5. **Kompatibilitas override executable:** Jika user mengganti `executable_path` NTE ke binary selain `HTGame.exe` (misal custom exe), jembatan `NTEGlobalGame.exe` dilewati dan executable pilihan user dijalankan apa adanya.

---

## 4. Pendekatan yang Dipertimbangkan (Approaches)

### Pendekatan 1 (Dipilih): Runtime Terpusat di `runtime/nte-launcher/` + Pre-Download Sync & Shared Child-Exit Monitor
- **Mekanisme:**
  - `crates/storage/src/paths.rs` mengekspos `runtime_dir()` (`$XDG_DATA_HOME/dolphin-launcher/runtime`) dan `nte_launcher_dir()` (`.../runtime/nte-launcher`).
  - Modul baru `crates/game-cdn/src/perfectworld_launcher.rs` menyelesaikan `Version.ini` → `AllFiles.xml` dan menyinkronkan file runtime ke `nte_launcher_dir()/NTEGlobal/` secara paralel dengan verifikasi size + MD5 penuh per-file, progress callback, dan support pause/cancel (`JobControl`).
  - `crates/backend-linux/src/ops/download_ops.rs` menjalankan sinkronisasi runtime ini **sebelum** `run_game_download_job_with_shared` pada job `FreshInstall`, `Update`, `Verify`, dan `VerifyCoreOnly` khusus `game_id == "nte"` (fail-fast ~220 MB, nol perubahan skema `PersistedDownloadState`, pause/cancel/resume bersih tanpa risiko orphan 93 GB maupun re-hash 93 GB).
  - `crates/backend-linux/src/ops/launch_ops.rs` memeriksa keberadaan `NTEGlobalGame.exe` + `WPGameClientSDK_64.dll`, memperbarui symlink `Client -> <install_path>/Client` secara atomik, dan menjalankan `NTEGlobalGame.exe /launcher /directly /autoplay` dengan `LaunchPlan.tracked_child_exe = Some("HTGame.exe")`.
  - `crates/game-launcher/src/lib.rs` menyimpan `tracked_child_exe` pada `PersistedSessionInfo` (`active-session.json`) dan mengekspos state machine bersama `TrackedChildExitMonitor`, yang dipakai oleh ketiga watcher hidup: `spawn_and_track_game_inner` (`KeepOpen`), `attach_persisted_session` (pulihan / "Show Launcher"), dan `crates/system-tray/src/lib.rs::wait_in_tray_until_restore` (mode default `SystemTray`).
- **Trade-off:** Folder game tetap 100% steril, `UserData/` login awet lintas reinstall/pindah folder game, auto-teardown bekerja konsisten di mode default `SystemTray` & `KeepOpen`, dan nol logika WM-spesifik maupun daemon CLI tambahan.

### Pendekatan 2 (Ditolak): Menyimpan Runtime di Dalam Folder Game (`<install_path>/NTEGlobal/`)
- **Alasan ditolak:** Mengotori direktori game (harus dikecualikan dari manifest repair & penghitungan ukuran), hilang saat uninstall/pindah folder, dan tidak memanfaatkan direktori `runtime/` yang sudah disiapkan di `install.sh` & `self-updater/uninstall.rs`.

### Pendekatan 3 (Ditolak): Custom Reverse-Engineered Named Pipe Helper / DLL Pengganti
- **Alasan ditolak:** Form login tidak ada di dalam `HTGame.exe` (tetap butuh webview & protokol auth tertutup Perfect World), melanggar cek tanda tangan digital `WINTRUST.dll`, rapuh tiap update SDK, dan berisiko memicu AntiCheatExpert (`ACE`).

---

## 5. Rancangan Teknis Detail

### 5.1 Storage Paths (`crates/storage/src/paths.rs`)
- Tambahkan helper pada `LinuxDirs`:
  - `pub fn runtime_dir(&self) -> PathBuf` → `self.data_dir.join("runtime")`
  - `pub fn nte_launcher_dir(&self) -> PathBuf` → `self.runtime_dir().join("nte-launcher")`
- Tambahkan `fs::create_dir_all(self.runtime_dir())?;` pada `LinuxDirs::ensure_base_directories()`.

### 5.2 Resolver & Syncer Runtime NTE (`crates/game-cdn/src/perfectworld_launcher.rs`)
- **Konstanta & Override Test:**
  - `DEFAULT_NTE_LAUNCHER_VERSION_URLS`: `["https://ntecdn2.perfectworld.com/hd/publish_PC/launcher/Version.ini", "https://ntecdn1.perfectworld.com/hd/publish_PC/launcher/Version.ini"]`.
  - Mendukung env override `DOLPHIN_NTE_LAUNCHER_VERSION_URL` (hanya untuk test offline/mock HTTP) atau injeksi parameter `version_urls: &[String]` pada fungsi inti agar mudah diuji unit & integrasi tanpa jaringan nyata.
- **Tipe & Fungsi Publik (di-reexport dari `crates/game-cdn/src/lib.rs`):**
  ```rust
  pub struct NteLauncherManifest {
      pub version: String,
      pub product_version: String,
      pub base_urls: Vec<String>,
      pub files: Vec<NteLauncherFileEntry>,
  }

  pub struct NteLauncherFileEntry {
      pub rel_path: String,     // path relatif tervalidasi (tanpa leading '/')
      pub size: u64,
      pub md5: String,          // lowercase hex
      pub zip_size: u64,
      pub zip_md5: String,      // lowercase hex
  }
  ```
  - `parse_version_ini(raw: &str) -> Result<(String, String), BackendError>`: mengekstrak `Version=` dan `FileListURL=` dari `Version.ini`.
  - `parse_all_files_xml(raw: &[u8], fallback_base_urls: &[String]) -> Result<NteLauncherManifest, BackendError>`: memparsing `<ProductVersion Version="..."/>`, `<Url BaseUrl="..."/>`, dan seluruh `<File Checksum="..." Path="..." Size="..." ZipChecksum="..." ZipSize="..."/>`, menyaring keluar prefix `/screenrecord/` dan `/driver/`, serta memvalidasi setiap `Path` lewat `validate_safe_relative_path`.
  - `resolve_nte_launcher_manifest(http: &reqwest::Client, version_urls: &[String]) -> Result<NteLauncherManifest, BackendError>`: mengambil `Version.ini` (failover mirror + `Referer`), lalu `AllFiles.xml` (dengan mirror failover: jika `FileListURL` pakai `ntecdn1`, bangun mirror cadangan `ntecdn2` dengan path sama).
  - `sync_nte_launcher_runtime(http: &reqwest::Client, manifest: &NteLauncherManifest, runtime_root: &Path, concurrency: usize, cancel_check: impl Fn() -> bool + Send + Sync, on_progress: impl Fn(u64, u64) + Send + Sync) -> Result<NteLauncherSyncReport, BackendError>`:
    - Target direktori: `runtime_root.join("NTEGlobal")`.
    - Selalu lakukan verifikasi size + MD5 per-file untuk seluruh entri manifest (bukan fast-path stamp semata, agar Verify & Repair benar-benar mendeteksi file korup; karena ukuran total hanya ~220 MB, verifikasi paralel memakan <1 detik saat semua file cocok).
    - Untuk setiap `NteLauncherFileEntry`: jika file di disk sudah ada dengan ukuran sama dan MD5 cocok → skip (hitung sebagai `bytes_completed` langsung).
    - Untuk file yang belum ada / MD5 beda: unduh `<base_url>/<product_version>/<rel_path>.zip` dengan retry + mirror failover (`ntecdn2` ↔ `ntecdn1`), verifikasi `zip_md5` (jika non-kosong), ekstrak entri file pertama dari ZIP secara memori/streaming, verifikasi `md5` hasil ekstrak, lalu tulis secara atomik (`.tmp` → rename) ke `NTEGlobal/<rel_path>`.
    - **Pertahankan `NTEGlobal/UserData/`** — jangan pernah menghapus folder `UserData/` saat sync/update!
    - Tulis metadata versi `runtime_root.join(".nte-launcher-version.json")` hanya setelah seluruh file sukses (sebagai catatan diagnostik/audit versi terpasang).
    - Hormati `cancel_check()` (jika dibatalkan/di-pause, hentikan loop segera tanpa merusak file yang sudah ditulis atomik).

### 5.3 Integrasi ke Alur Download & Verify NTE (`crates/backend-linux/src/ops/download_ops.rs`)
- Pada `spawn_game_download_task_with_control`, **sebelum** memanggil `run_game_download_job_with_shared`, ketika `spec.game_id.eq_ignore_ascii_case("nte")` dan `mode` adalah salah satu dari `FreshInstall`, `Update`, `Verify`, atau `VerifyCoreOnly`:
  - Jalankan `resolve_nte_launcher_manifest` + `sync_nte_launcher_runtime` ke `inner.config.dirs.nte_launcher_dir()` menggunakan `inner.http` dan `ctrl` (`is_cancelled()` / `is_paused()`), sambil memancarkan `JobProgress` (fase/progres tetap mengalir ke Queue & Dynamic Island).
  - **Alasan urutan "sebelum `run_game_download_job_with_shared`" (temuan Builder Check):**
    - `run_game_download_job_with_shared` menghapus file state `<downloads_state_dir>/<install_id>.json` saat selesai, sementara `FreshInstall` masih berstatus `installed_version == "0.0.0"`. Jika runtime sync diletakkan sesudahnya dan gagal/pause/cancel, 93 GB file game bisa jadi orphan saat restart, resume memicu re-hash MD5 93 GB dari nol, dan cancel tidak menghapus 93 GB tersebut.
    - Dengan meletakkan runtime sync **sebelum** `run_game_download_job_with_shared`: kegagalan CDN launcher terjadi cepat (*fail-fast*) sebelum menyentuh 93 GB, pause/cancel tidak meninggalkan 93 GB yatim, resume langsung melewati file runtime yang MD5-nya sudah valid dalam <1 detik lalu masuk ke download/verify game utama, dan tidak perlu mengubah skema `PersistedDownloadState` sama sekali.
  - Jika `ctrl.is_cancelled()` saat sync runtime: jalankan alur cancel identik (`cleanup_cancelled_install`, `fail_or_remove`, notify slot, return).
  - Jika `ctrl.is_paused()` saat sync runtime: jalankan alur pause identik (hentikan jika shutdown, cek `take_requeue_on_pause`, notify slot, `continue` ke loop tunggu resume).
  - Jika jaringan/manifest gagal saat sync runtime: gagalkan job dengan pesan error toast yang jelas (tidak melanjut ke 93 GB dan tidak menandai NTE siap tanpa runtime login!).

### 5.4 Peluncuran Pass-Through & Symlink (`crates/backend-linux/src/ops/launch_ops.rs`)
- Tambah helper murni `prepare_nte_launcher_bridge(nte_launcher_dir: &Path, install_dir: &Path, executable_path: &Path) -> Result<NteBridgeLaunchTarget, BackendError>`:
  - Hanya aktif ketika `game_id == "nte"` **dan** basename `executable_path` adalah `HTGame.exe` (case-insensitive).
  - Cek keberadaan `nte_launcher_dir/NTEGlobal/NTEGlobalGame.exe` dan `nte_launcher_dir/NTEGlobal/WPGameClientSDK_64.dll`. Jika tidak ada → kembalikan `BackendError::Validation("NTE login runtime is not installed yet. Run Verify & Repair on Neverness to Everness to download the required login runtime.")`.
  - Cek keberadaan `install_dir/Client` (atau parent `Client` dari `executable_path`).
  - Buat/perbarui symlink `nte_launcher_dir/Client -> <client_dir>` secara aman:
    - Jika `nte_launcher_dir/Client` sudah symlink ke target yang sama → no-op.
    - Jika `nte_launcher_dir/Client` adalah symlink lama ke path lain → hapus symlink lama lalu buat symlink baru.
    - Jika `nte_launcher_dir/Client` adalah direktori nyata (bukan symlink) → gagal aman dengan `BackendError::Validation` (jangan pernah `remove_dir_all`!).
  - Kembalikan target peluncuran:
    - `executable`: `nte_launcher_dir/NTEGlobal/NTEGlobalGame.exe`
    - `working_dir`: `nte_launcher_dir/NTEGlobal`
    - `args`: `vec!["/launcher", "/directly", "/autoplay"]`
    - `tracked_child_exe`: `Some("HTGame.exe".to_string())`
- *Catatan tentang `apply_dynamic_game_launch_args`:* Saat bridge aktif, `NTEGlobalGame.exe` sendiri yang meneruskan `/Game/LoginAndCreate/Map/Updater/Updater_P --saveddirsuffix=Global -SAVEWINPOS=1` ke `HTGame.exe`, sehingga `args` untuk `NTEGlobalGame.exe` adalah `["/launcher", "/directly", "/autoplay"]` (ditambah `user_launch_args` hanya jika user mengisinya secara eksplisit). Fungsi `apply_dynamic_game_launch_args` untuk jalur langsung tetap dipertahankan tidak rusak untuk backward-compatibility / unit test.

### 5.5 Auto-Teardown Proses Background Launcher (`crates/game-launcher/src/lib.rs` & `crates/system-tray/src/lib.rs`)
- Tambahkan field pada `LaunchPlan` **dan** `PersistedSessionInfo` (wajib dipersist ke `active-session.json` dengan `#[serde(default)]` agar 100% backward-compatible dengan file sesi lama):
  ```rust
  #[serde(default)]
  pub tracked_child_exe: Option<String>,
  ```
- Ekstrak fungsi murni dan state machine bersama di `crates/game-launcher/src/lib.rs`:
  - `pub fn session_has_matching_process(cmdlines: &[String], needle: &str) -> bool` (case-insensitive substring match agar mudah diuji unit test).
  - `pub fn session_has_tracked_child(info: &PersistedSessionInfo, needle: &str) -> bool` (memindai `find_session_pids(info)` dan membaca `/proc/<pid>/cmdline`).
  - `pub struct TrackedChildExitMonitor`:
    - Menyimpan `child_exe: String`, `saw_child: bool`, `absent_streak: u8`, `required_absent_ticks: u8`.
    - `record_observation(&mut self, child_present: bool) -> bool`: jika `child_present` → `saw_child = true; absent_streak = 0; false`. Jika `saw_child && !child_present` → `absent_streak += 1; absent_streak >= required_absent_ticks`. Jika `!saw_child` → `false`.
    - `poll_session(&mut self, info: &PersistedSessionInfo) -> bool`: memanggil `session_has_tracked_child(info, &self.child_exe)` lalu `record_observation`.
- Integrasikan `TrackedChildExitMonitor` ke **ketiga** watcher sesi aktif (temuan kritis Builder Check karena default `after_launch` adalah `AfterLaunchAction::SystemTray`):
  1. **`spawn_and_track_game_inner` (`KeepOpen` / sebelum keluar ke tray):**
     - Jika `plan.tracked_child_exe` terisi, jalankan branch watcher di `tokio::select!` (interval 1500 ms, `required_absent_ticks = 2` ≈ 3 detik) bersama `child.wait()` dan `&mut kill_rx`.
     - Ketika `poll_session` mengembalikan `true`: panggil `child.start_kill()`, `terminate_session_processes(&info_kill)`, `child.wait().await`, dan tandai `auto_teardown = true` sehingga sesi langsung menghapus `active-session.json`, memancarkan `RunningState::Idle`, dan **tidak** memunculkan toast error / crash log palsu.
  2. **`attach_persisted_session` (saat user klik "Show Launcher" di tengah game atau restart launcher):**
     - Jika `info.tracked_child_exe` terisi, inisialisasi `TrackedChildExitMonitor::new(exe, 3)` (interval 1000 ms × 3 ≈ 3 detik).
     - Pada setiap tick setelah `is_session_alive(&info)` bernilai `true`, panggil `monitor.poll_session(&info)`. Jika `true` → panggil `terminate_session_processes(&info)`, hapus `session_file`, pancarkan `RunningState::Idle`, lalu keluar dengan bersih.
  3. **`crates/system-tray/src/lib.rs::wait_in_tray_until_restore` (mode default `AfterLaunchAction::SystemTray`):**
     - Jika `initial_info.tracked_child_exe` terisi, inisialisasi `TrackedChildExitMonitor::new(exe, 3)` (interval 1000 ms × 3 ≈ 3 detik).
     - Di dalam `is_active_tick()`: setelah jalur cepat memastikan proses sesi masih hidup, jika `monitor` aktif dan `monitor.poll_session(&initial_info)` mengembalikan `true`, panggil `terminate_session_processes(&initial_info)` lalu kembalikan `false` — sehingga tray otomatis menghapus `active-session.json` dan memunculkan kembali jendela Dolphin Launcher!
     - Untuk semua game lain (`tracked_child_exe == None`), tray tetap memakai jalur O(1) tanpa scan `/proc` tambahan.
- **Perilaku `Stop / Cancel` & `AfterLaunchAction::ExitLauncher`:**
  - Jika user menekan **Stop / Cancel** dari UI atau tray (`TrayCommand::StopGame` / `TrayCommand::Quit`): perilaku tetap mematikan seluruh proses sesi (`NTEGlobalGame.exe` + `HTGame.exe`).
  - Pada mode `AfterLaunchAction::ExitLauncher`: karena tidak ada proses Dolphin yang tersisa berjalan, auto-teardown background `NTEGlobalGame.exe` merupakan batasan terdokumentasi (tidak menambah daemon watchdog / argumen CLI baru).

### 5.6 Pembaruan `wine-prefix` AppData Cleanup & `CHANGELOG.md`
- `crates/wine-prefix/src/lib.rs` sudah membersihkan `AppData/Local/HT` (yang otomatis mencakup `Saved_Global` di dalamnya!) dan `AppData/Local/Temp/HT`. Tambahkan `AppData/Local/NTEGlobalGame` pada daftar cleanup prefix `nte` jika user menghapus data NTE dari prefix.
- Catatan perubahan ditambahkan ke `CHANGELOG.md` pada bagian `[Unreleased]` atau versi berikutnya sesuai konvensi *Keep a Changelog* & `no-ai-slop`.

### 5.7 Official HD Background NTE (`1920×1080` dari Launcher CDN)
- **Akar masalah:** `manifests/nte.json` sebelumnya memakai thumbnail Steam `header.jpg` (460×215, 64 KB) sehingga background NTE di UI terlihat buram/pecah dan bukan key art terbaru launcher resmi.
- **Sumber resmi:** Di dalam `AllFiles.xml` milik launcher resmi NTE terdapat asset background resolusi penuh `/ResFilesM/<app_id>/bgimgs/bg_0.png` (1920×1080 lossless PNG, ~3,3 MB) yang disajikan terkompresi sebagai `<base_url>/<product_version>/ResFilesM/<app_id>/bgimgs/bg_0.png.zip`.
- **Integrasi:**
  1. `crates/game-cdn/src/perfectworld_launcher.rs` mengekspos `derive_launcher_version_urls(spec)` dan `resolve_nte_launcher_background_url(manifest, app_id) -> Option<String>` (mencari `ResFilesM/<app_id>/bgimgs/bg_0.png`, fallback `bg_*.png|jpg|webp`, memilih mirror `ntecdn2` terlebih dulu).
  2. `crates/game-cdn/src/perfectworld.rs::fetch_perfectworld_media` memanggil resolver `Version.ini` → `AllFiles.xml` secara dinamis sehingga saat launcher resmi merilis key art patch baru, Dolphin Launcher otomatis memperbarui background NTE. Jika endpoint tidak terjangkau (atau pada test offline mock yang tidak menyediakan `/hd/publish_PC/launcher/Version.ini`), fallback ke `spec.media_image_url`.
  3. `crates/media-cache/src/lib.rs` mendukung URL gambar terkompresi `.png.zip` / `.jpg.zip` / `.webp.zip`:
     - `infer_ext` mengupas akhiran `.zip` sebelum membaca ekstensi gambar (`bg_0.png.zip` → `background_image.png`).
     - `download_to_file_atomic` mengirim header `Referer: https://nte.perfectworld.com/` untuk host `*.perfectworld.com`, dan jika path URL berakhir `.zip`, mengunduh payload ke memori (batas aman 32 MiB), mengekstrak entri file reguler pertama lewat `zip::ZipArchive`, lalu menulis atomik ke `background_image.<ext>`.
     - Saat URL berubah dari `header.jpg` lama ke `bg_0.png.zip`, `MediaCacheService::sync_media_staged` otomatis menulis `background_image.png` dan `prune_stale_files("nte")` menghapus `background_image.jpg` buram yang lama.
  4. `manifests/nte.json` memperbarui fallback `media.image` dari Steam `header.jpg` ke URL resmi `https://ntecdn2.perfectworld.com/hd/publish_PC/launcher/1.0.8.1102_4/ResFilesM/3000001/bgimgs/bg_0.png.zip`.

---

## 6. Yang Diserahkan ke Implementer / Builder
- Detail penamaan struct/report internal di `perfectworld_launcher.rs` (seperti `NteLauncherSyncReport` field counts).
- Jumlah worker paralel default saat sync 659 file kecil `AllFiles.xml` (disarankan `worker_pool` concurrency atau capped `8`, tetap menghormati `SharedRateLimiter` jika terpasang).
- Detail pesan status/progress title di Queue saat fase sinkronisasi runtime NTE (mis. `"Neverness to Everness (Syncing Login Runtime)"`).
