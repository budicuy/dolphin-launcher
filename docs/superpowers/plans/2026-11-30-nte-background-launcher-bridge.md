# NTE Background Launcher Bridge & Official HD Background Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Gunakan workflow Swarm-driven (`gemini-4-hydrogen-low` implementer per task/wave + `gemini-4-neon-high` verifier akhir) atau `superpowers:subagent-driven-development` / `superpowers:executing-plans` untuk mengeksekusi rencana ini task demi task di worktree terisolasi `.worktrees/feat-nte-launcher-bridge`. Setiap step memakai format checkbox (`- [ ]`).

**Goal:** Mengintegrasikan *NTE Background Launcher Bridge* (sinkronisasi runtime resmi `NTEGlobal` di alur Install/Update/Verify, peluncuran pass-through `NTEGlobalGame.exe /launcher /directly /autoplay` via symlink read-only, auto-teardown bersih lintas `KeepOpen`/`SystemTray`/pulihan) sekaligus mengganti background buram NTE dengan key art resmi `1920×1080` PNG dari CDN launcher Perfect World.

**Architecture:** Runtime resmi NTE Global disimpan terpusat di `$XDG_DATA_HOME/dolphin-launcher/runtime/nte-launcher/NTEGlobal/` dan disinkronkan *fail-fast* sebelum payload 93 GB pada job `FreshInstall`/`Update`/`Verify`/`VerifyCoreOnly` untuk `game_id == "nte"`. Saat Play `HTGame.exe`, `launch_ops` memperbarui symlink `Client -> <install_path>/Client` dan meluncurkan `NTEGlobalGame.exe` dengan `tracked_child_exe = Some("HTGame.exe")` yang dipersist di `active-session.json` lalu diawasi bersama oleh `TrackedChildExitMonitor` di `game-launcher` dan `system-tray`. Resolver manifest launcher yang sama (`Version.ini` → `AllFiles.xml`) juga dipakai `fetch_perfectworld_media` + dukungan ekstraksi `.zip` di `media-cache` untuk menyajikan background `bg_0.png` 1920×1080 terbaru secara otomatis.

**Tech Stack:** Rust 2024 workspace (`dolphin-storage`, `dolphin-wine-prefix`, `dolphin-game-cdn`, `dolphin-media-cache`, `dolphin-game-launcher`, `dolphin-system-tray`, `dolphin-backend-linux`), `tokio`, `reqwest`, `quick-xml`, `zip`, `md-5`, `hex`, `serde`.

**Spec:** [2026-11-30-nte-background-launcher-bridge-design.md](file:///home/budicuy/Dokumen/PROJEK/dolphin-launcher/docs/superpowers/specs/2026-11-30-nte-background-launcher-bridge-design.md)

## Global Constraints

- Seluruh pekerjaan implementasi dilakukan di worktree terisolasi `.worktrees/feat-nte-launcher-bridge` (`feat/nte-launcher-bridge`); cabang `main` tidak disentuh selama pengujian.
- Runtime NTE Global wajib disimpan di `$XDG_DATA_HOME/dolphin-launcher/runtime/nte-launcher/NTEGlobal/` — nol file tambahan di dalam folder instalasi game 93 GB dan nol binary proprietary Perfect World di repo Git.
- Folder `NTEGlobal/UserData/` tidak boleh pernah dihapus atau ditimpa saat sync/update/repair runtime.
- Setiap path dari `AllFiles.xml` wajib melewati `dolphin_storage::validate_safe_relative_path` (menolak `..`, path absolut, dan symlink); entri `/screenrecord/` dan `/driver/` dilewati.
- Permintaan ke CDN launcher Perfect World wajib menyertakan header `Referer: https://nte.perfectworld.com/` dan failover mirror (`ntecdn2` ↔ `ntecdn1`).
- Sinkronisasi runtime NTE berjalan **hanya** pada `FreshInstall`, `Update`, `Verify`, dan `VerifyCoreOnly` **sebelum** `run_game_download_job_with_shared` — tidak pernah mengunduh runtime saat tombol **Play** ditekan.
- Tidak menambahkan logika khusus Window Manager (`hyprctl`, floating rule, Wine Virtual Desktop) maupun daemon watchdog CLI baru untuk `AfterLaunchAction::ExitLauncher`.
- Dilarang memodifikasi atau menghapus direktori `Client` nyata pada symlink `runtime/nte-launcher/Client`; bila `runtime/nte-launcher/Client` adalah direktori nyata bukan symlink, gagal aman dengan `BackendError::Validation`.

## Review Focus

1. **Path traversal & ZIP slip pada `AllFiles.xml` maupun gambar `.zip`:** Manifest/arsip berbahaya yang memuat `../evil.dll` atau path absolut harus ditolak oleh `parse_all_files_xml` dan `download_to_file_atomic` tanpa menulis file di luar direktori target (dipin di Task 2 & Task 3).
2. **Keamanan symlink `runtime/nte-launcher/Client` saat direktori nyata atau symlink usang ada:** Symlink lama ke path lain harus diganti atomik, symlink yang sudah cocok menjadi no-op, sedangkan direktori nyata harus gagal dengan `BackendError::Validation` tanpa pernah memanggil `remove_dir_all` (dipin di Task 6).
3. **Pelestarian `NTEGlobal/UserData/` dan verifikasi MD5 ulang saat sync/repair:** File di `NTEGlobal/UserData/` wajib tetap utuh lintas sync, file runtime yang sudah cocok size + MD5 tidak diunduh ulang, dan file korup (size sama, MD5 beda) wajib diunduh ulang (dipin di Task 2).
4. **Sesi `SystemTray` / pulihan saat `HTGame.exe` belum muncul vs sudah keluar:** `TrackedChildExitMonitor` tidak boleh melakukan teardown sebelum `HTGame.exe` teramati hidup (`saw_child == false`), tidak boleh teardown pada satu glitch/miss singkat (`absent_streak == 1`), dan wajib teardown setelah `absent_streak >= required_absent_ticks` serta tetap backward-compatible saat deserialisasi `active-session.json` lama tanpa field `tracked_child_exe` (dipin di Task 4).
5. **Pause / Cancel / Fail-fast sync runtime sebelum payload 93 GB:** Jika CDN launcher error atau job dibatalkan saat sync runtime NTE pada `FreshInstall`, job berhenti sebelum menyentuh `run_game_download_job_with_shared` dan tidak meninggalkan state rusak (dipin di Task 5).

## Pembagian Wave Eksekusi (Swarm)

- **Wave 1 (Paralel, 0 file overlap):** Task 1, Task 2, Task 3, Task 4
- **Wave 2 (Paralel setelah Wave 1 selesai, 0 file overlap):** Task 5, Task 6

---

### Task 1: Storage Runtime Paths & Wine Prefix NTE Cleanup

**Files:**
- Modify: `crates/storage/src/paths.rs:63-103`
- Modify: `crates/wine-prefix/src/lib.rs:278-311`

**Interfaces:**
- Consumes: (tidak ada)
- Produces:
  - `dolphin_storage::LinuxDirs::runtime_dir(&self) -> PathBuf`
  - `dolphin_storage::LinuxDirs::nte_launcher_dir(&self) -> PathBuf`
  - `dolphin_storage::LinuxDirs::ensure_base_directories(&self) -> io::Result<()>` (ikut membuat `runtime_dir()`)
  - `dolphin_wine_prefix::game_appdata_subpaths("nte")` mengembalikan `&["AppData/Local/HT", "AppData/Local/Temp/HT", "AppData/Local/NTEGlobalGame"]`

- [ ] **Step 1: Tulis unit test gagal di `crates/storage/src/paths.rs` dan `crates/wine-prefix/src/lib.rs`**

Tambahkan unit test di `crates/storage/src/paths.rs` (`#[cfg(test)] mod tests`):
```rust
#[test]
fn runtime_and_nte_launcher_dirs_created_by_ensure_base_directories() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let dirs = LinuxDirs {
        config_dir: tmp.path().join("config"),
        data_dir: tmp.path().join("data"),
        cache_dir: tmp.path().join("cache"),
    };
    assert_eq!(dirs.runtime_dir(), tmp.path().join("data/runtime"));
    assert_eq!(
        dirs.nte_launcher_dir(),
        tmp.path().join("data/runtime/nte-launcher")
    );
    dirs.ensure_base_directories().expect("ensure dirs");
    assert!(dirs.runtime_dir().is_dir());
}
```
Dan tambahkan unit test di `crates/wine-prefix/src/lib.rs` (`#[cfg(test)] mod tests`):
```rust
#[test]
fn nte_appdata_subpaths_include_nteglobalgame() {
    let paths = game_appdata_subpaths("nte");
    assert!(paths.contains(&"AppData/Local/HT"));
    assert!(paths.contains(&"AppData/Local/Temp/HT"));
    assert!(paths.contains(&"AppData/Local/NTEGlobalGame"));
}
```

- [ ] **Step 2: Jalankan test untuk memastikan gagal sebelum implementasi**

Run: `cargo test -p dolphin-storage -p dolphin-wine-prefix`
Expected: FAIL (method `runtime_dir` / `nte_launcher_dir` belum ada, assertion `AppData/Local/NTEGlobalGame` gagal).

- [ ] **Step 3: Implementasikan path runtime di `crates/storage/src/paths.rs` dan subpath di `crates/wine-prefix/src/lib.rs`**

- Di `crates/storage/src/paths.rs`:
  - Tambahkan `fs::create_dir_all(self.runtime_dir())?;` di dalam `LinuxDirs::ensure_base_directories`.
  - Tambahkan:
    ```rust
    pub fn runtime_dir(&self) -> PathBuf {
        self.data_dir.join("runtime")
    }

    pub fn nte_launcher_dir(&self) -> PathBuf {
        self.runtime_dir().join("nte-launcher")
    }
    ```
- Di `crates/wine-prefix/src/lib.rs:308`:
  - Perbarui cabang `"nte"` pada `game_appdata_subpaths` menjadi `&["AppData/Local/HT", "AppData/Local/Temp/HT", "AppData/Local/NTEGlobalGame"]`.

- [ ] **Step 4: Jalankan test untuk memverifikasi lulus**

Run: `cargo test -p dolphin-storage -p dolphin-wine-prefix`
Expected: PASS (0 failures).

- [ ] **Step 5: Commit**

```bash
git add crates/storage/src/paths.rs crates/wine-prefix/src/lib.rs
git commit -m "feat(storage,wine-prefix): add nte launcher runtime dir and prefix appdata cleanup"
```

---

### Task 2: NTE Official Launcher CDN Resolver, Syncer, & HD Media Resolution

**Files:**
- Modify: `crates/game-cdn/Cargo.toml`
- Create: `crates/game-cdn/src/perfectworld_launcher.rs`
- Modify: `crates/game-cdn/src/perfectworld.rs:482-490`
- Modify: `crates/game-cdn/src/lib.rs:1-20`
- Create: `crates/game-cdn/tests/perfectworld_launcher.rs`
- Modify: `manifests/nte.json:13-15`

**Interfaces:**
- Consumes: `dolphin_storage::validate_safe_relative_path`, `crate::http::fetch_bytes_with_retry`
- Produces (di-reexport dari `dolphin_game_cdn::perfectworld_launcher` dan `dolphin_game_cdn`):
  - `pub const DEFAULT_NTE_LAUNCHER_VERSION_URLS: &[&str]` (`ntecdn2` dulu, lalu `ntecdn1`)
  - `pub struct NteLauncherManifest { pub version: String, pub product_version: String, pub base_urls: Vec<String>, pub files: Vec<NteLauncherFileEntry> }`
  - `pub struct NteLauncherFileEntry { pub rel_path: String, pub size: u64, pub md5: String, pub zip_size: u64, pub zip_md5: String }`
  - `pub struct NteLauncherSyncReport { pub version: String, pub product_version: String, pub total_files: usize, pub downloaded_files: usize, pub skipped_files: usize, pub total_bytes: u64 }`
  - `pub enum NteLauncherSyncOutcome { Completed(NteLauncherSyncReport), Interrupted }`
  - `pub fn derive_launcher_version_urls(spec: &GameManifestSpec) -> Vec<String>`
  - `pub fn parse_version_ini(raw: &str) -> Result<(String, String), BackendError>`
  - `pub fn parse_all_files_xml(raw: &[u8], fallback_base_urls: &[String]) -> Result<NteLauncherManifest, BackendError>`
  - `pub fn resolve_nte_launcher_background_url(manifest: &NteLauncherManifest, app_id: &str) -> Option<String>`
  - `pub async fn resolve_nte_launcher_manifest(http: &reqwest::Client, version_urls: &[String]) -> Result<NteLauncherManifest, BackendError>`
  - `pub async fn sync_nte_launcher_runtime<F, P>(http: &reqwest::Client, manifest: &NteLauncherManifest, runtime_root: &Path, concurrency: usize, cancel_check: F, on_progress: P) -> Result<NteLauncherSyncOutcome, BackendError> where F: Fn() -> bool + Send + Sync + 'static, P: Fn(u64, u64) + Send + Sync + 'static`
  - `fetch_perfectworld_media(http, spec)` mengembalikan URL resmi `bg_0.png.zip` (1920×1080) dari `AllFiles.xml` dan fallback ke `spec.media_image_url` jika endpoint launcher tidak tersedia.

- [ ] **Step 1: Tambahkan dependency `md-5` dan `hex` ke `crates/game-cdn/Cargo.toml` dan tulis test integrasi gagal `crates/game-cdn/tests/perfectworld_launcher.rs`**

Di `crates/game-cdn/Cargo.toml`, tambahkan di `[dependencies]`:
```toml
hex = { workspace = true }
md-5 = { workspace = true }
```
Di `crates/game-cdn/tests/perfectworld_launcher.rs`, tulis test dengan mock HTTP server lokal (`TcpListener`) yang memverifikasi:
1. `parse_version_ini_and_all_files_xml_filters_optional_and_rejects_traversal`:
   - Memparsing `Version.ini` (termasuk CRLF) → `(version, file_list_url)`.
   - Memparsing `AllFiles.xml`: melewati `/screenrecord/...` dan `/driver/...`, menormalisasi path & lowercase MD5, serta menolak path traversal seperti `/../evil.dll` dengan `BackendError::Validation`.
2. `resolve_manifest_fails_over_between_mirrors_with_referer`:
   - Mirror pertama gagal (`500` atau connection close), mirror kedua sukses dengan verifikasi header `Referer: https://nte.perfectworld.com/`.
3. `sync_runtime_downloads_verifies_md5_skips_valid_repairs_corrupt_and_preserves_userdata`:
   - Sync pertama: mengunduh 2 file `.zip`, memverifikasi `zip_md5` & `md5` hasil ekstrak, menulis file ke `runtime_root/NTEGlobal/<rel_path>`, dan menulis `.nte-launcher-version.json`.
   - Buat file `runtime_root/NTEGlobal/UserData/globalconfig.txt` (simulasi sesi login user).
   - Sync kedua tanpa perubahan: `downloaded_files == 0`, `skipped_files == 2`, dan `UserData/globalconfig.txt` tetap utuh!
   - Rusak 1 file dengan ukuran sama tetapi isi byte berbeda (MD5 tidak cocok), lalu sync ketiga: `downloaded_files == 1`, `skipped_files == 1`, isi file pulih, `UserData/globalconfig.txt` tetap utuh!
4. `sync_runtime_honors_cancel_check_without_corrupting_existing_files`:
   - `cancel_check` mengembalikan `true` → mengembalikan `Ok(NteLauncherSyncOutcome::Interrupted)` dan tidak menulis `.nte-launcher-version.json`.
5. `fetch_perfectworld_media_resolves_official_hd_bg_and_falls_back_cleanly`:
   - Saat mock server menyajikan `/hd/publish_PC/launcher/Version.ini` & `AllFiles.xml` berisi `/ResFilesM/3000001/bgimgs/bg_0.png`, `resolve_media` mengembalikan `<base_url>/<product_version>/ResFilesM/3000001/bgimgs/bg_0.png.zip`.
   - Saat endpoint mengembalikan `404`, `resolve_media` fallback ke `spec.media_image_url`.

- [ ] **Step 2: Jalankan test untuk memastikan gagal sebelum implementasi**

Run: `cargo test -p dolphin-game-cdn --test perfectworld_launcher`
Expected: FAIL (modul `perfectworld_launcher` belum ada).

- [ ] **Step 3: Implementasikan `crates/game-cdn/src/perfectworld_launcher.rs`, wire `perfectworld.rs`, `lib.rs`, dan `manifests/nte.json`**

Detail penting yang dikunci oleh spec:
- `REFERER_VALUE = "https://nte.perfectworld.com/"`; semua HTTP GET memakai header `Referer`.
- `DEFAULT_NTE_LAUNCHER_VERSION_URLS = &["https://ntecdn2.perfectworld.com/hd/publish_PC/launcher/Version.ini", "https://ntecdn1.perfectworld.com/hd/publish_PC/launcher/Version.ini"]`.
- `derive_launcher_version_urls(spec)`:
  - Cek env var `DOLPHIN_NTE_LAUNCHER_VERSION_URL` jika non-kosong (override khusus test/debug).
  - Kumpulkan `spec.endpoint_url` dan `spec.secondary_endpoint_url`; jika ada URL berisi `/clientRes` ganti suffix `/clientRes` dengan `/hd/publish_PC/launcher/Version.ini`; jika tidak ada `/clientRes`, gabungkan `<trimmed_url>/hd/publish_PC/launcher/Version.ini`.
  - Urutkan URL yang memuat `ntecdn2` sebelum `ntecdn1` agar mirror stabil diprioritaskan.
- `build_mirror_urls(url: &str)` untuk failover otomatis: bila URL berisi `ntecdn1.perfectworld.com`, bangun cadangan `ntecdn2.perfectworld.com` (diprioritaskan duluan!) dan sebaliknya.
- `parse_all_files_xml`:
  - Gunakan `quick_xml::Reader`; ekstrak `ProductVersion/@Version`, semua `Url/@BaseUrl`, dan setiap `File` (`Path`, `Size`, `Checksum`, `ZipSize`, `ZipChecksum`).
  - Lewati entri yang path-nya (setelah trim leading `/` dan lowercase) berawalan `screenrecord/` atau `driver/`.
  - Validasi setiap `rel_path` via `validate_safe_relative_path`.
  - Gabungkan `base_urls` dari `<Url BaseUrl="..."/>` dengan `fallback_base_urls` + mirror sintetik `ntecdn2` ↔ `ntecdn1` (deduplikasi, prioritaskan `ntecdn2` bila ada).
- `resolve_nte_launcher_background_url(manifest, app_id)`:
  - Prioritas 1: entri dengan `rel_path` case-insensitive sama dengan `ResFilesM/{app_id}/bgimgs/bg_0.png`.
  - Prioritas 2: entri pertama dengan prefix `resfilesm/{app_id}/bgimgs/bg_` dan akhiran `.png` / `.jpg` / `.jpeg` / `.webp`.
  - Kembalikan `Some(format!("{}/{}/{}.zip", base_url, manifest.product_version, entry.rel_path))` memakai `manifest.base_urls.first()`.
- `sync_nte_launcher_runtime`:
  - Target direktori `runtime_root.join("NTEGlobal")`; buat direktori bila belum ada; **jangan pernah hapus `NTEGlobal/UserData`**.
  - Jalankan dengan bounded concurrency (`concurrency.clamp(1, 16)`, `tokio::sync::Semaphore` + `tokio::task::JoinSet`).
  - Tiap file: cek `cancel_check()` sebelum kerja; jika file tujuan ada, `metadata.len() == entry.size`, dan MD5 file cocok `entry.md5` → skip (`bytes_done += entry.size`, panggil `on_progress`).
  - Jika perlu unduh: unduh `<base>/<product_version>/<rel_path>.zip` lintas mirror dengan `fetch_bytes_with_retry` + header `Referer`; verifikasi `zip_md5` jika tidak kosong; ekstrak entri file reguler pertama via `zip::ZipArchive` (tolak arsip kosong); verifikasi MD5 hasil ekstrak jika `entry.md5` tidak kosong; tulis atomik ke `<dest>.tmp` lalu `rename` ke `<dest>` (pastikan parent dir dibuat); bersihkan `.tmp` jika gagal.
  - Setelah seluruh entri sukses tanpa cancel, tulis `runtime_root.join(".nte-launcher-version.json")` secara atomik (`dolphin_storage::atomic_write_bytes`).
- Di `crates/game-cdn/src/perfectworld.rs::fetch_perfectworld_media`:
  - Resolve `derive_launcher_version_urls(spec)` → `resolve_nte_launcher_manifest` → `resolve_nte_launcher_background_url(&manifest, &spec.global_app_id)`.
  - Jika berhasil `Some(url)` kembalikan itu; jika gagal atau `None`, fallback ke `spec.media_image_url.clone()`.
- Di `crates/game-cdn/src/lib.rs`: deklarasikan `pub mod perfectworld_launcher;` dan re-export tipe/fungsi utamanya.
- Di `manifests/nte.json`: ubah `"media": { "image": "https://ntecdn2.perfectworld.com/hd/publish_PC/launcher/1.0.8.1102_4/ResFilesM/3000001/bgimgs/bg_0.png.zip" }`.

- [ ] **Step 4: Jalankan seluruh test `dolphin-game-cdn` & `dolphin-game-manifest`**

Run: `cargo test -p dolphin-game-cdn -p dolphin-game-manifest`
Expected: PASS (termasuk `perfectworld_resolver` lama tetap hijau!).

- [ ] **Step 5: Commit**

```bash
git add crates/game-cdn/Cargo.toml crates/game-cdn/src/perfectworld_launcher.rs crates/game-cdn/src/perfectworld.rs crates/game-cdn/src/lib.rs crates/game-cdn/tests/perfectworld_launcher.rs manifests/nte.json
git commit -m "feat(game-cdn): add NTE official launcher manifest syncer and HD background resolver"
```

---

### Task 3: Media Cache `.zip` Image Extraction & Perfect World Referer

**Files:**
- Modify: `crates/media-cache/Cargo.toml`
- Modify: `crates/media-cache/src/lib.rs:150-255`
- Modify: `crates/media-cache/tests/media_cache.rs`

**Interfaces:**
- Consumes: `dolphin_game_cdn::resolve_media` (bisa mengembalikan URL `.png.zip` / `.jpg.zip` / `.webp.zip` dari Perfect World CDN)
- Produces:
  - `infer_ext(".../bg_0.png.zip", "webp") == "png"` (juga `.jpg.zip`, `.jpeg.zip`, `.webp.zip`)
  - `MediaCacheService::sync_media_staged` mengunduh & mengekstrak file gambar pertama dari URL `.zip` (batas 32 MiB, tolak arsip rusak/kosong), mengirim `Referer: https://nte.perfectworld.com/` untuk host `*.perfectworld.com`, menyimpan ke `background_image.<ext>` secara atomik, dan `prune_stale_files` otomatis membersihkan `background_image.jpg` buram lama.

- [ ] **Step 1: Tambahkan `zip = { workspace = true }` di `crates/media-cache/Cargo.toml` dan tulis test gagal di `crates/media-cache/tests/media_cache.rs`**

Tambahkan test baru di `crates/media-cache/tests/media_cache.rs`:
1. `sync_media_staged_extracts_zipped_png_and_prunes_old_jpg`:
   - Sajikan mock HTTP server dengan `/bg_0.png.zip` (berisi PNG valid berheader `\x89PNG\r\n\x1a\n...`).
   - Sebelumnya buat file lama `background_image.jpg` + `media.json` menunjuk URL lama di direktori cache `nte`.
   - Jalankan `sync_media_staged` dengan `spec.media_image_url = Some(format!("{base}/bg_0.png.zip"))`.
   - Assert: `cached.image_path` berakhir dengan `background_image.png`, isi file persis byte PNG asli (bukan ZIP!), dan `background_image.jpg` lama sudah terhapus oleh `prune_stale_files`.
2. `sync_media_staged_rejects_corrupt_zip_without_overwriting_existing_cache`:
   - Sajikan `/bad.png.zip` dengan byte sampah; pastikan `background_image.png` tidak ditulis korup dan tidak menyisakan file `.hxpart`.

- [ ] **Step 2: Jalankan test untuk memastikan gagal**

Run: `cargo test -p dolphin-media-cache`
Expected: FAIL (`.png.zip` tidak dikenali sebagai `png` dan tersimpan mentah sebagai zip).

- [ ] **Step 3: Implementasikan ekstraksi `.zip` & header Referer di `crates/media-cache/src/lib.rs`**

- Di `infer_ext(url: &str, default_ext: &str) -> &'static str`:
  - Strip query/fragment (`split(&['?', '#'][..])`), lowercase, lalu `strip_suffix(".zip").unwrap_or(...)` sebelum memeriksa `.png`, `.jpg`/`.jpeg`, `.webp`.
- Di `download_to_file_atomic`:
  - Bangun request `http.get(url)`; bila host URL berakhiran `.perfectworld.com` (atau sama dengan `perfectworld.com`), tambahkan header `Referer: https://nte.perfectworld.com/`.
  - Deteksi `is_zip = url.split(&['?', '#'][..]).next().unwrap_or(url).to_ascii_lowercase().ends_with(".zip")`.
  - Jika `is_zip`: kumpulkan byte response ke `Vec<u8>` dengan batas aman `MAX_ZIP_MEDIA_BYTES = 32 * 1024 * 1024`; ekstrak entri file reguler pertama via `zip::ZipArchive::new(Cursor::new(buf))` di dalam `tokio::task::spawn_blocking` (validasi tidak kosong dan ukuran ekstrak ≤ 32 MiB), tulis ke `.hxpart` lalu atomic rename ke `dest`.
  - Jika bukan `.zip`: pertahankan jalur streaming langsung yang sudah ada.

- [ ] **Step 4: Jalankan test untuk memverifikasi lulus**

Run: `cargo test -p dolphin-media-cache`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/media-cache/Cargo.toml crates/media-cache/src/lib.rs crates/media-cache/tests/media_cache.rs
git commit -m "feat(media-cache): extract zipped official background images with perfectworld referer"
```

---

### Task 4: Tracked Child Exit Monitor di Game Launcher & System Tray

**Files:**
- Modify: `crates/game-launcher/src/lib.rs:526-537, 660-680, 776-803, 1054-1096, 1235-1465`
- Modify: `crates/game-launcher/tests/launch_plan.rs`
- Modify: `crates/system-tray/src/lib.rs:1-35, 382-465`
- Modify: `crates/backend-linux/src/ops/launch_ops.rs:354-363` (hanya inisialisasi `tracked_child_exe: None` agar workspace tetap kompilasi di akhir Wave 1)
- Modify: `crates/backend-linux/tests/launch_engine.rs:31-39` (tambah `tracked_child_exe: None`)
- Modify: `crates/backend-linux/tests/app_updater_e2e.rs:319-327` (tambah `tracked_child_exe: None`)

**Interfaces:**
- Consumes: `find_session_pids`, `is_session_alive`, `terminate_session_processes` di `dolphin_game_launcher`
- Produces:
  - `LaunchPlan.tracked_child_exe: Option<String>`
  - `PersistedSessionInfo.tracked_child_exe: Option<String>` (`#[serde(default)]`)
  - `pub fn session_has_matching_process(cmdlines: &[String], needle: &str) -> bool`
  - `pub fn session_has_tracked_child(info: &PersistedSessionInfo, needle: &str) -> bool`
  - `pub struct TrackedChildExitMonitor` dengan:
    - `pub fn new(child_exe: impl Into<String>, required_absent_ticks: u8) -> Self`
    - `pub fn record_observation(&mut self, child_present: bool) -> bool`
    - `pub fn poll_session(&mut self, info: &PersistedSessionInfo) -> bool`
  - Auto-teardown aktif pada **ketiga** jalur watcher:
    1. `spawn_and_track_game_inner` (interval 1500 ms, `required_absent_ticks = 2`, tanpa toast error palsu)
    2. `attach_persisted_session` (interval 1000 ms, `required_absent_ticks = 3`)
    3. `crates/system-tray/src/lib.rs::wait_in_tray_until_restore` (interval 1000 ms, `required_absent_ticks = 3`, hanya aktif bila `initial_info.tracked_child_exe.is_some()` sehingga game lain tetap O(1)).

- [ ] **Step 1: Tulis unit & integration test gagal di `crates/game-launcher/tests/launch_plan.rs` dan `crates/system-tray/src/lib.rs`**

Di `crates/game-launcher/tests/launch_plan.rs`:
1. `session_has_matching_process_is_case_insensitive`:
   - Cocokkan `"HTGame.exe"` terhadap `["Z:\\games\\nte\\HT\\Binaries\\Win64\\htgame.exe /Game/Map"]` → `true`; terhadap `["NTEGlobalGame.exe /launcher"]` → `false`; needle kosong → `false`.
2. `tracked_child_exit_monitor_state_machine_requires_seen_and_consecutive_absences`:
   - `let mut mon = TrackedChildExitMonitor::new("HTGame.exe", 2);`
   - 5× `record_observation(false)` sebelum pernah terlihat → semua `false` (tidak teardown sebelum game spawn!).
   - `record_observation(true)` → `false`.
   - 1× `record_observation(false)` → `false` (1 miss/glitch belum cukup).
   - `record_observation(true)` → `false` (reset `absent_streak`).
   - 1× `record_observation(false)` → `false`.
   - 2× `record_observation(false)` → `true` (teardown!).
3. `persisted_session_info_backward_compatible_without_tracked_child_exe`:
   - Deserialisasi JSON `active-session.json` lama tanpa kunci `tracked_child_exe` → `info.tracked_child_exe == None`.
   - Serialisasi & deserialisasi dengan `Some("HTGame.exe")` → round-trip tepat.
4. `spawn_and_track_game_auto_teardowns_background_launcher_without_error_toast`:
   - Gunakan fake proton script yang spawn child berargumen `"HTGame.exe"` (tidur 0.4s lalu exit 0) sambil parent tidur 30s (simulasi `NTEGlobalGame.exe` tetap hidup di background).
   - Set `plan.tracked_child_exe = Some("HTGame.exe".to_string())`.
   - Assert: sesi otomatis kembali `RunningState::Idle` dalam <8 detik, `active-session.json` terhapus, dan **tidak ada** `BackendEvent::Toast { is_error: true, .. }` yang dipancarkan!

- [ ] **Step 2: Jalankan test untuk memastikan gagal**

Run: `cargo test -p dolphin-game-launcher -p dolphin-system-tray`
Expected: FAIL (`tracked_child_exe` & `TrackedChildExitMonitor` belum ada).

- [ ] **Step 3: Implementasikan `TrackedChildExitMonitor` dan integrasi di `game-launcher` + `system-tray`**

- Di `crates/game-launcher/src/lib.rs`:
  - Tambah `pub tracked_child_exe: Option<String>` pada `LaunchPlan` dan `#[serde(default)] pub tracked_child_exe: Option<String>` pada `PersistedSessionInfo`; teruskan dari `plan.tracked_child_exe.clone()` saat membuat `PersistedSessionInfo` di kedua cabang `spawn_and_track_game_inner` (dan set `None` pada `build_launch_plan`).
  - Implementasikan `session_has_matching_process`, `session_has_tracked_child` (baca `/proc/<pid>/cmdline` untuk setiap PID di `find_session_pids(info)`, ganti `\0` dengan spasi), dan `TrackedChildExitMonitor` (`required_absent_ticks.max(1)`).
  - Di `spawn_and_track_game_inner`: jika `info_for_kill.tracked_child_exe` adalah `Some(exe)`, tambahkan cabang `tokio::select!` yang polling `TrackedChildExitMonitor::new(exe, 2)` tiap 1500 ms via `spawn_blocking`; ketika `true`, panggil `child.start_kill()`, `terminate_session_processes(&info_kill)`, `child.wait().await`, lalu kembalikan `(res, true)` (perlakukan seperti `was_terminated = true` agar tidak memunculkan error toast / crash log palsu!).
  - Di `attach_persisted_session`: inisialisasi `let mut child_monitor = info_clone.tracked_child_exe.as_deref().map(|exe| TrackedChildExitMonitor::new(exe, 3));`; pada tick 1s jika `is_session_alive` adalah `true`, jalankan `child_monitor.poll_session(&check_info)` via `spawn_blocking` dan jika `true`, panggil `terminate_session_processes(&check_info)` lalu hapus `session_file` & pancarkan `RunningState::Idle`.
- Di `crates/system-tray/src/lib.rs`:
  - Import `TrackedChildExitMonitor` dari `dolphin_game_launcher`.
  - Di `wait_in_tray_until_restore`: inisialisasi `let mut child_monitor = initial_info.tracked_child_exe.as_deref().map(|exe| TrackedChildExitMonitor::new(exe, 3));`.
  - Di dalam `is_active_tick`: jika sesi masih hidup **dan** `let Some(ref mut mon) = child_monitor` dan `mon.poll_session(&initial_info)` mengembalikan `true` → panggil `terminate_session_processes(&initial_info)` dan kembalikan `false` (sehingga tray menghapus `session_file` dan me-respawn UI launcher!).
- Tambahkan `tracked_child_exe: None` pada literal struct di `crates/game-launcher/tests/launch_plan.rs`, `crates/backend-linux/src/ops/launch_ops.rs:354`, `crates/backend-linux/tests/launch_engine.rs:31`, dan `crates/backend-linux/tests/app_updater_e2e.rs:319`.

- [ ] **Step 4: Jalankan test untuk memverifikasi lulus**

Run: `cargo test -p dolphin-game-launcher -p dolphin-system-tray`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/game-launcher/src/lib.rs crates/game-launcher/tests/launch_plan.rs crates/system-tray/src/lib.rs crates/backend-linux/src/ops/launch_ops.rs crates/backend-linux/tests/launch_engine.rs crates/backend-linux/tests/app_updater_e2e.rs
git commit -m "feat(game-launcher,system-tray): add shared TrackedChildExitMonitor for background launcher teardown"
```

---

### Task 5: Pre-Download NTE Runtime Sync di `download_ops.rs`

**Files:**
- Modify: `crates/backend-linux/src/ops/download_ops.rs:785-875`
- Create: `crates/backend-linux/tests/nte_runtime_sync.rs`

**Interfaces:**
- Consumes:
  - `dolphin_storage::LinuxDirs::nte_launcher_dir(&self) -> PathBuf` (Task 1)
  - `dolphin_game_cdn::perfectworld_launcher::{NteLauncherSyncOutcome, derive_launcher_version_urls, resolve_nte_launcher_manifest, sync_nte_launcher_runtime}` (Task 2)
- Produces:
  - Helper `pub(crate) fn should_sync_nte_runtime(game_id: &str, mode: game_downloader::GameDownloadMode) -> bool` (`true` hanya untuk `game_id.eq_ignore_ascii_case("nte")` dan mode `FreshInstall | Update | Verify | VerifyCoreOnly`)
  - Helper `pub(crate) async fn run_nte_runtime_sync_step(...) -> Result<(), BackendError>` yang dijalankan di `spawn_game_download_task_with_control` **sebelum** `run_game_download_job_with_shared`, memancarkan `JobProgress`, menghormati `ctrl.is_cancelled()` / `ctrl.is_paused()`, dan gagal cepat (*fail-fast*) tanpa menyentuh payload 93 GB jika CDN launcher bermasalah.

- [ ] **Step 1: Tulis test gagal di `crates/backend-linux/tests/nte_runtime_sync.rs`**

Tulis test yang memverifikasi:
1. `nte_verify_syncs_runtime_before_game_files_and_writes_nteglobal`:
   - Sajikan mock HTTP server lokal untuk kedua endpoint:
     - `/hd/publish_PC/launcher/Version.ini` + `AllFiles.xml` + `.zip` (`NTEGlobalGame.exe`, `WPGameClientSDK_64.dll`)
     - `/PC_140/Version/Windows/config.xml` + `ResList.bin.zip` + 1 file game kecil `Client/WindowsNoEditor/HT/Binaries/Win64/HTGame.exe`
   - Jalankan job install/verify NTE melalui `LinuxBackend` (atau panggil fungsi sync terintegrasi dengan `LinuxDirs` di tempdir).
   - Assert: `dirs.nte_launcher_dir().join("NTEGlobal/NTEGlobalGame.exe")` dan `WPGameClientSDK_64.dll` terpasang dengan MD5 cocok, dan file game di `install_dir` juga terpasang tanpa menaruh file launcher apa pun di `install_dir`.
2. `nte_runtime_sync_failure_fails_fast_without_downloading_game_files`:
   - Mock server mengembalikan `500` untuk `/hd/publish_PC/launcher/Version.ini`, sambil mencatat counter request ke `/PC_140/Res/...`.
   - Assert: job gagal dengan toast error dan request download file game `/PC_140/Res/...` adalah `0` (benar-benar fail-fast sebelum payload 93 GB!).
3. `non_nte_games_and_pack_modes_skip_nte_runtime_sync`:
   - Unit test `should_sync_nte_runtime` untuk `("nte", FreshInstall | Update | Verify | VerifyCoreOnly) == true`, `("nte", PackInstall | PackRepair) == false`, `("genshin", FreshInstall | Verify) == false`.

- [ ] **Step 2: Jalankan test untuk memastikan gagal**

Run: `cargo test -p dolphin-backend-linux --test nte_runtime_sync`
Expected: FAIL (belum terintegrasi di `download_ops.rs`).

- [ ] **Step 3: Implementasikan pre-download sync di `crates/backend-linux/src/ops/download_ops.rs`**

- Tambahkan `should_sync_nte_runtime(game_id, mode)`.
- Di `spawn_game_download_task_with_control`, tepat sebelum `run_game_download_job_with_shared` (setelah `plan_res` berhasil atau sebelum `plan_res` — pilih tepat setelah `plan_res` berhasil agar metadata/error game manifest juga jelas, dan **sebelum** `run_game_download_job_with_shared` memulai I/O 93 GB!):
  - Jika `should_sync_nte_runtime(&spec.game_id, mode)`:
    - Resolusi manifest launcher: `let version_urls = crate::game_cdn::perfectworld_launcher::derive_launcher_version_urls(&spec);`
    - Jalankan `resolve_nte_launcher_manifest` dan `sync_nte_launcher_runtime` dalam `tokio::select!` terhadap `ctrl.cancelled()` (serta cek `ctrl.is_cancelled() || ctrl.is_paused()` di dalam `cancel_check` closure!).
    - Pancarkan `JobProgress` (via `inner.queue.update_progress`) dengan `progress`, `bytes_downloaded`, `bytes_total` dari callback `on_progress` (throttled agar tidak membanjiri channel).
    - Jika `ctrl.is_cancelled()`: panggil `cleanup_cancelled_install(&inner, &install_id, is_fresh)`, `fail_or_remove`, notify slot, return.
    - Jika `ctrl.is_paused()`: ikuti pola pause eksisting (`is_shutting_down`, `take_requeue_on_pause`, notify slot, `continue`).
    - Jika `Err(err)`: panggil `fail_or_remove`, notify slot, pancarkan `BackendEvent::error_toast(format!("Failed syncing login runtime for {}", spec.title), err.to_string())`, return (tidak masuk ke `run_game_download_job_with_shared`).

- [ ] **Step 4: Jalankan test untuk memverifikasi lulus**

Run: `cargo test -p dolphin-backend-linux --test nte_runtime_sync`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/backend-linux/src/ops/download_ops.rs crates/backend-linux/tests/nte_runtime_sync.rs
git commit -m "feat(backend-linux): sync NTE official login runtime fail-fast before game download/verify"
```

---

### Task 6: NTE Background Bridge Launch, Symlink, & `CHANGELOG.md`

**Files:**
- Modify: `crates/backend-linux/src/ops/launch_ops.rs:320-365, 480-711`
- Modify: `CHANGELOG.md`

**Interfaces:**
- Consumes:
  - `dolphin_storage::LinuxDirs::nte_launcher_dir(&self) -> PathBuf` (Task 1)
  - `dolphin_game_launcher::LaunchPlan.tracked_child_exe` (Task 4)
- Produces:
  - `pub(crate) struct NteBridgeLaunchTarget { pub executable: PathBuf, pub working_dir: PathBuf, pub args: Vec<String>, pub tracked_child_exe: String }`
  - `pub(crate) fn prepare_nte_launcher_bridge(nte_launcher_dir: &Path, install_dir: &Path, executable_path: &Path, user_args: &[String]) -> Result<Option<NteBridgeLaunchTarget>, BackendError>`
  - Integrasi di `launch_ops.rs` (`trigger_game_action_impl` / `GameAction::Play`): saat `inst.game_id.eq_ignore_ascii_case("nte")`, panggil `prepare_nte_launcher_bridge`; bila `Some(target)`, gunakan `target.executable`, `target.working_dir`, `target.args`, dan `tracked_child_exe: Some(target.tracked_child_exe)` (melewati `apply_dynamic_game_launch_args` karena `NTEGlobalGame.exe` meneruskan argumen Unreal ke `HTGame.exe` sendiri).

- [ ] **Step 1: Tulis unit test gagal di `crates/backend-linux/src/ops/launch_ops.rs`**

Tambahkan unit test di `#[cfg(test)] mod tests` pada `crates/backend-linux/src/ops/launch_ops.rs`:
1. `prepare_nte_bridge_errors_when_runtime_missing`:
   - `nte_launcher_dir` kosong, `executable_path = <install>/Client/WindowsNoEditor/HT/Binaries/Win64/HTGame.exe` → `Err(BackendError::Validation(msg))` yang mengandung `"Verify & Repair"`.
2. `prepare_nte_bridge_creates_and_updates_client_symlink_and_returns_autoplay_target`:
   - Buat file dummy `NTEGlobal/NTEGlobalGame.exe` & `NTEGlobal/WPGameClientSDK_64.dll` dan direktori `<install>/Client`.
   - Panggil dengan `user_args = &["-dx12".to_string()]` → `Ok(Some(target))`:
     - `target.executable == nte_launcher_dir.join("NTEGlobal/NTEGlobalGame.exe")`
     - `target.working_dir == nte_launcher_dir.join("NTEGlobal")`
     - `target.args == vec!["/launcher", "/directly", "/autoplay", "-dx12"]`
     - `target.tracked_child_exe == "HTGame.exe"`
     - `std::fs::read_link(nte_launcher_dir.join("Client")) == Ok(install_dir.join("Client"))`.
   - Panggil ulang dengan `install_dir_2/Client` → symlink diperbarui ke `install_dir_2/Client`.
   - Panggil ulang dengan `install_dir_2/Client` lagi → no-op sukses.
3. `prepare_nte_bridge_refuses_real_client_directory`:
   - Buat direktori nyata (bukan symlink) di `nte_launcher_dir/Client/sentinel.txt`.
   - Panggil `prepare_nte_launcher_bridge` → `Err(BackendError::Validation(_))`, dan `sentinel.txt` **masih ada** (tidak pernah `remove_dir_all`!).
4. `prepare_nte_bridge_returns_none_for_custom_non_htgame_executable`:
   - `executable_path = <install>/CustomTool.exe` → `Ok(None)`.

- [ ] **Step 2: Jalankan test untuk memastikan gagal**

Run: `cargo test -p dolphin-backend-linux --lib ops::launch_ops`
Expected: FAIL (`prepare_nte_launcher_bridge` belum ada).

- [ ] **Step 3: Implementasikan `prepare_nte_launcher_bridge`, wire ke `launch_ops.rs`, dan perbarui `CHANGELOG.md`**

- Di `crates/backend-linux/src/ops/launch_ops.rs`:
  - Cek basename `executable_path` case-insensitive `"htgame.exe"`; jika bukan → `Ok(None)`.
  - Cek keberadaan `nte_launcher_dir/NTEGlobal/NTEGlobalGame.exe` dan `nte_launcher_dir/NTEGlobal/WPGameClientSDK_64.dll`; jika salah satu tidak ada → `Err(BackendError::Validation("NTE login runtime is not installed yet. Run Verify & Repair on Neverness to Everness to download the required login runtime.".to_string()))`.
  - Resolusi `client_dir`: cek `install_dir.join("Client")`, fallback cari ancestor bernama `Client` dari `executable_path`; jika tidak ada → `Err(BackendError::Validation(...))`.
  - Perbarui symlink `let link_path = nte_launcher_dir.join("Client");` menggunakan `std::fs::symlink_metadata(&link_path)`:
    - `Ok(meta)` dengan `meta.file_type().is_symlink()`: jika `read_link(&link_path) == Ok(client_dir)` → no-op; else `std::fs::remove_file(&link_path)` lalu `std::os::unix::fs::symlink(&client_dir, &link_path)`.
    - `Ok(_)` (bukan symlink, mis. direktori nyata): kembalikan `Err(BackendError::Validation(...))` tanpa menghapus apa pun!
    - `Err(NotFound)`: buat `std::os::unix::fs::symlink(&client_dir, &link_path)`.
  - Bangun `args`: `["/launcher", "/directly", "/autoplay"]` diikuti `user_args.iter().cloned()`.
  - Di `trigger_game_action_impl` (baris ~320-362):
    - Parse `user_args = parse_launch_args(&inst.settings.launch_args)?`.
    - Pastikan `PathBuf::from(&inst.executable_path)` ada terlebih dahulu.
    - Jika `inst.game_id.eq_ignore_ascii_case("nte")`, panggil `prepare_nte_launcher_bridge(&inner.config.dirs.nte_launcher_dir(), Path::new(&inst.install_path), &executable, &user_args)?`.
    - Jika `Some(bridge)`: pakai `bridge.executable`, `bridge.working_dir`, `bridge.args`, `tracked_child_exe = Some(bridge.tracked_child_exe)`.
    - Jika `None` (atau game lain): pertahankan alur eksisting (`apply_dynamic_game_launch_args`, `tracked_child_exe = None`).
- Di `CHANGELOG.md`:
  - Tambahkan bagian `## [Unreleased]` di atas `## [0.1.0]` dengan catatan ringkas, faktual, dan bebas *AI slop* untuk NTE Background Launcher Bridge & HD background resmi NTE.

- [ ] **Step 4: Jalankan test `dolphin-backend-linux` untuk memverifikasi lulus**

Run: `cargo test -p dolphin-backend-linux`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/backend-linux/src/ops/launch_ops.rs CHANGELOG.md
git commit -m "feat(backend-linux): launch NTE via background official launcher bridge and update changelog"
```

---

## Verifikasi Akhir (Swarm Verifier `gemini-4-neon-high`)

Setelah Wave 1 dan Wave 2 selesai, verifier read-only (`gemini-4-neon-high`) wajib menjalankan audit `superpowers:requesting-code-review` + `superpowers:verification-before-completion`:
- `cargo test --workspace --no-fail-fast` → seluruh suite lulus (0 failures).
- `cargo clippy --workspace --all-targets -- -D warnings` → 0 warnings.
- Verifikasi `git diff main...HEAD` terhadap spec dan 5 poin *Review Focus*.
