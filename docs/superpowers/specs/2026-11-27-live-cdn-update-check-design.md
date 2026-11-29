# Desain: Pure Live CDN Update Check (On-Play + Manual Icon Button) & Penghapusan Manifest/Cache Versi Lokal

## Ukuran Pekerjaan
Proyek kecil–menengah lintas 7 crate (`game-manifest`, `storage`, `domain`, `backend-linux`, `components`, `home-stage`, `ui`): menghapus seluruh mekanisme manifest lokal di disk & cache versi lokal, memindahkan pengecekan versi otomatis ke saat user klik **Play**, dan menambahkan tombol ikon kecil **Check Update** dengan komponen `TooltipWrapper` (`TooltipPlacement::Top`).

## Maksud & Alasan
- Mekanisme lama menyimpan file manifest lokal di `~/.local/share/dolphin-launcher/manifests/` (dengan placeholder GitHub `<YOUR_GITHUB_USER>`), menyimpan cache `latest_versions` di `config.json`, dan mengunci pengecekan versi startup dengan TTL 6 jam (`startup-cache-state.json`). Akibatnya, saat game merilis patch baru, launcher bisa tidak menyadarinya hingga 6 jam meski sudah di-restart.
- Pengguna menginginkan arsitektur yang **pure live langsung ke CDN resmi** tanpa file manifest lokal maupun cache versi, dengan verifikasi versi cepat terjadi **saat user menekan `Play`**, ditambah satu tombol ikon kecil dengan tooltip `"Check Update"` di sebelah kanan tombol Settings (kiri tombol Play) untuk pengecekan manual kapan saja.

## Tujuan, Non-Tujuan, & Anti-Tujuan
- **Tujuan:**
  1. **Hapus manifest lokal & sync GitHub:** hapus `ensure_local_manifests_seeded`, `load_manifests_from_dir`, `sync_manifests_from_github`, `manifests_dir()`, `ManifestIndexFile`, `LocalManifestFile`, `last_manifests_sync_epoch_s`, `should_sync_manifests`, `mark_manifests_synced`, serta folder `manifests/` di disk. Spesifikasi endpoint CDN untuk 4 game resmi (Genshin, HSR, ZZZ, WuWa) cukup dimuat **pure built-in** di binary (`GameManifestRegistry::from_builtin()`), dengan `GameManifestRegistry::from_specs(...)` / `LinuxBackendConfig.manifest_registry_override` khusus untuk injeksi mock server di test in-memory.
  2. **Hapus cache versi lokal:** hapus `latest_version_sync_epoch_s`, `should_sync_latest_version`, `mark_latest_version_synced` dari `StartupSyncCache` (`crates/storage/src/fast_startup.rs`) dan hapus field `latest_versions` dari `BackendSchema` (`crates/storage/src/store.rs`, tetap kompatibel membaca `config.json` lama yang masih memiliki key tersebut karena serde mengabaikan unknown fields). Hapus juga blok cek `latest_version` & `sync_manifests_from_github` saat startup di `bootstrap_impl` (`crates/backend-linux/src/ops/library_ops.rs`).
  3. **Live CDN version check saat klik `Play` (Opsi 1 + fail-open):**
     - Pada `GameAction::Launch` (`crates/backend-linux/src/ops/launch_ops.rs`), sebelum memulai Proton, lakukan pengecekan versi cepat langsung ke CDN resmi (`resolve_latest_version_for_spec` dengan timeout singkat 5 detik).
     - Jika CDN mengembalikan versi yang lebih baru (`is_update_available == true`): batalkan launch (kembalikan `RunningState::Idle`), simpan versi terbaru di `inner.latest_versions` (in-memory sesi aktif saja, tidak ditulis ke disk), lalu emit `LibrarySynced` + `InstallSelected` agar tombol utama berubah dari **`Play`** menjadi **`Update`** dan pill `"Update vX.Y.Z ready"` tampil.
     - Jika versi sudah sama **atau** CDN gagal/timeout (*fail-open*): lanjutkan launch Proton seperti biasa tanpa memblokir user.
     - Untuk game non-katalog (tidak ada `GameManifestSpec`): lewati cek CDN dan langsung launch.
  4. **Tombol ikon kecil `Check Update` + Tooltip reusable:**
     - Gunakan komponen `TooltipWrapper` yang **sudah ada** di `components/src/tooltip.rs`, dan tambahkan varian **`TooltipPlacement::Top`** (dengan `Anchor::BottomLeft` / posisi di atas target + `.snap_to_window()`) agar tooltip pada action bar pojok kanan bawah tidak terpotong tepi layar.
     - Di `ui/src/home_stage/home_overlays.rs`, tambahkan tombol ikon kecil (`icons/refresh.svg`) di antara `[Settings Gear]` dan `[Primary Action Button]` (sebelah kanan Settings / sebelah kiri Play), dibungkus `TooltipWrapper` dengan teks `"Check Update"` dan `TooltipPlacement::Top`.
     - Klik tombol ini memicu `GameAction::CheckUpdate` (live ke CDN tanpa cache, timeout 5 detik):
       - Jika ada update → perbarui `inner.latest_versions` in-memory + emit `LibrarySynced` + `InstallSelected` (tombol berubah jadi **`Update`** + pill `"Update vX.Y.Z ready"`).
       - Jika sudah terbaru → perbarui `inner.latest_versions` in-memory ke versi tersebut + emit `LibrarySynced` + `InstallSelected` (menjamin tombol tetap `Play` & pill update hilang) dan kirim log info `"Game is already up to date"`.
       - Jika gagal/offline → kirim error toast `"Failed to check for updates: ..."`.
     - Tombol `Check Update` hanya ditampilkan ketika game terpasang memiliki `GameManifestSpec` (atau dinonaktifkan saat sedang download/antre/launching agar tidak terjadi race).
  5. **Satu sumber kebenaran `is_update_available` & perbaikan fallback `Update`:**
     - Tambahkan helper terpusat `dolphin_domain::is_update_available(installed: &str, latest: &str) -> bool` yang menolak markerless (`""`, `"imported"`, `"unknown"`, `"0.0.0"`), menolak `latest` kosong, dan membandingkan segmen versi numerik (semver/dot-separated, fallback string `!=` hanya bila non-numerik) sehingga `determine_button_type` dan badge `"Update v... ready"` di `home_overlays.rs` 100% sinkron.
     - Perbaiki `GameAction::Update` di `launch_ops.rs` agar jika `.dolphin-manifest.json` belum ada, `selected_components` fallback ke `normalize_optional_packages(&inst.game_id, &inst.selected_optional_packages)` (konsisten dengan `verify_install_impl`).
- **Non-Tujuan:**
  - Tidak menghapus `<folder-game>/.dolphin-manifest.json` (`DolphinManagedManifest`) karena itu adalah daftar file terkelola `game-downloader` untuk delta update & perlindungan file mod/user, bukan cache versi CDN.
  - Tidak menghapus cache media video/gambar (`media_cache` + `media_sync_epoch_s`) maupun cache status update Dolphin Proton (`StartupSyncCache` tetap dipakai untuk media & Proton).
  - Tidak membuat komponen tooltip baru dari nol karena `TooltipWrapper` sudah tersedia di `components/src/tooltip.rs`.
- **Anti-Tujuan:**
  - Startup masih menulis folder `~/.local/share/dolphin-launcher/manifests/` atau menembak GitHub / CDN untuk cek versi game.
  - Menyisakan *dead code* dari `ensure_local_manifests_seeded`, `sync_manifests_from_github`, `should_sync_latest_version`, atau `schema.latest_versions`.
  - Launch game gagal/terkunci permanen ketika internet sedang mati atau CDN sedang lambat.

## Pendekatan yang Dipertimbangkan
1. **Pure Built-in Registry + Unified `GameAction::CheckUpdate` & Pre-Launch Live Check + `TooltipPlacement::Top` *(Dipilih)***
   - *Cara kerja:* Seluruh endpoint CDN 4 game ditanam langsung sebagai `GameManifestRegistry::from_builtin()` (dengan override in-memory di `LinuxBackendConfig` khusus untuk E2E test), seluruh kode manifest disk & cache versi dihapus bersih, fungsi `check_live_version_for_install` dipakai bersama oleh `GameAction::Launch` (Opsi 1 + fail-open 5s) dan `GameAction::CheckUpdate` (tombol ikon `icons/refresh.svg` dengan `TooltipWrapper` + `TooltipPlacement::Top`).
   - *Trade-off:* Arsitektur sangat ramping, nol file manifest/cache versi di disk, nol duplikasi logika antara klik `Play` dan klik ikon `Check Update`, dan tetap mudah diuji dengan mock HTTP server lokal tanpa menyentuh disk.
2. **Menambah Method Baru di Trait `LauncherBackend` (`check_install_update`)**
   - *Trade-off:* Memerlukan penambahan boilerplate trait, impl, dan mock di `backend-api`, `backend-linux`, dan `ui/tests/common/mod.rs`, padahal `GameAction` + `trigger_game_action` sudah ada dan memang dirancang untuk aksi per-install di Home Stage.

## Rincian Perubahan per Area
1. **`crates/domain`:**
   - Tambahkan `GameAction::CheckUpdate` pada enum `GameAction`.
   - Tambahkan `pub fn is_update_available(installed_version: &str, latest_version: &str) -> bool` dengan unit tests (semver `7.1.0` < `7.2.0`, `7.10.0` > `7.2.0`, equal `false`, downgrade `false`, markerless `"Imported"`/`"unknown"`/`""`/`"0.0.0"` → `false`, `latest` kosong → `false`).
   - Gunakan `is_update_available` di `determine_button_type`.
2. **`crates/game-manifest`:**
   - Hapus `ensure_local_manifests_seeded`, `load_manifests_from_dir`, `sync_manifests_from_github`, `ManifestIndexFile`, `LocalManifestFile`, `LocalManifestMedia`, dan `EMBEDDED_INDEX_JSON` (atau parse langsung dari `builtin_game_manifests()` / embedded JSON tanpa menyentuh filesystem).
   - Pertahankan `GameManifestRegistry::from_builtin()`, `GameManifestRegistry::from_specs(Vec<GameManifestSpec>)`, `get`, `all`, dan perbarui `crates/game-manifest/tests/game_manifest.rs`.
   - Hapus folder `manifests/index.json` (dan jika `builtin_game_manifests()` murni Rust struct/const tanpa `include_str!`, hapus juga `manifests/*.json` bila tidak lagi direferensikan di mana pun).
3. **`crates/storage`:**
   - `paths.rs`: hapus `manifests_dir()` dan `fs::create_dir_all(self.manifests_dir())`.
   - `store.rs`: hapus `latest_versions` dari `BackendSchema` (tambah/pertahankan unit test backward-compat deserialisasi `config.json` lama yang masih mengandung `"latest_versions"`).
   - `fast_startup.rs`: hapus `last_manifests_sync_epoch_s`, `latest_version_sync_epoch_s`, `should_sync_manifests`, `mark_manifests_synced`, `should_sync_latest_version`, `mark_latest_version_synced`, dan perbarui unit tests (pertahankan media & Proton sync TTL + backward-compat deserialisasi JSON lama).
4. **`crates/backend-linux`:**
   - `lib.rs` & `state.rs`: hapus pemanggilan `ensure_local_manifests_seeded`; `inner.latest_versions` mulai kosong (`Mutex::new(HashMap::new())`); tambahkan `manifest_registry_override: Option<GameManifestRegistry>` di `LinuxBackendConfig` + helper `inner.manifest_registry()` yang mengembalikan override atau `GameManifestRegistry::from_builtin()`.
   - `ops/library_ops.rs`: hapus blok `sync_manifests_from_github` dan cek `latest_version` saat startup di `bootstrap_impl` (tetap pertahankan `spawn_media_sync_task` dan Proton check); ganti seluruh `GameManifestRegistry::load_from_dir(...)` dengan `inner.manifest_registry()`.
   - `ops/download_ops.rs`: ganti `load_from_dir` → `inner.manifest_registry()`; hapus penulisan `guard.latest_versions` ke `config.json` (hanya update `inner.latest_versions` in-memory).
   - `ops/launch_ops.rs`:
     - Tambahkan helper `resolve_live_version_with_timeout(&http, spec, Duration::from_secs(5))`.
     - Pada `GameAction::Launch`: jalankan cek live CDN cepat sebelum spawn Proton; jika `is_update_available(&inst.installed_version, &live_ver)` → update `inner.latest_versions` in-memory, emit `LibrarySynced` + `InstallSelected`, kembalikan `RunningState::Idle` & `Ok(())` (tahan launch); jika sama atau timeout/error → lanjut launch (*fail-open*).
     - Pada `GameAction::CheckUpdate`: jalankan cek live CDN cepat untuk `install_id`; jika sukses → update `inner.latest_versions` in-memory, emit `LibrarySynced` + `InstallSelected` (plus info log jika sudah up-to-date); jika error/offline → emit error toast / return `Err`.
     - Pada `GameAction::Update`: gunakan `normalize_optional_packages(&inst.game_id, &inst.selected_optional_packages)` sebagai fallback saat `.dolphin-manifest.json` belum ada.
   - `tests/linux_backend_e2e.rs` & `tests/startup_profile.rs`: migrasi setup mock manifest dari `manifests_dir` ke `config.manifest_registry_override`, perbarui test yang dulu mengandalkan `schema.latest_versions` / `should_sync_manifests`, dan tambah E2E tests baru untuk:
     - `GameAction::Launch` menahan launch & menaikkan tombol jadi `Update` ketika CDN melaporkan versi baru.
     - `GameAction::Launch` tetap *fail-open* meluncurkan game ketika CDN offline/error.
     - `GameAction::CheckUpdate` mendeteksi update secara live ke CDN tanpa cache lokal.
5. **`components` & `ui`:**
   - `components/src/tooltip.rs` & `components/tests/interactive_primitives.rs`: tambahkan `TooltipPlacement::Top` (diposisikan di atas `target_bounds.top() - tooltip_offset()` dengan `Anchor::BottomLeft` + `.snap_to_window()`).
   - `ui/src/home_stage/home_overlays.rs`:
     - Ganti logika `has_update` lokal menjadi `dolphin_domain::is_update_available(&installed_ver, &latest_ver)` agar 100% sinkron dengan tombol `Update`.
     - Simpan `check_update_tooltip: Entity<TooltipWrapper>` (dengan `TooltipPlacement::Top` dan teks `"Check Update"`), merender tombol ikon kecil (`icons/refresh.svg`, ukuran seragam `control_height_lg()`) tepat di antara `[Settings Gear]` dan `[Primary Action Button]` (`[Settings] [Check Update] [Play]`), mengirim `GameAction::CheckUpdate` saat diklik (disabled saat sedang download/launching/checking).
     - Pastikan semua teks UI pure English.

## Yang Diserahkan ke Builder
- Penentuan exact padding/offset visual untuk `TooltipPlacement::Top` menggunakan design tokens (`t.scale.tooltip_offset()`) dan penanganan klik berulang (*in-flight guard*) pada tombol `Check Update`.
- Pembersihan semua import dan test usang sehingga `cargo clippy --workspace --all-targets -- -D warnings` menghasilkan 0 warning dan seluruh `cargo test --workspace` lulus.
