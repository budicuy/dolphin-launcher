# Desain Fitur Direct Game Download, Version-Aware Update, & Cached Media Latar (Genshin, HSR, ZZZ, WuWa)

**Tanggal:** 2026-11-17  
**Status:** Siap untuk persetujuan final  
**Lingkup:** Arsitektur manifest konfigurasi stabil, resolver API resmi Global, mesin download streaming Pure Rust (minimal core + persistent resume + delta file/chunk update), aturan tombol `Update` wajib vs import fleksibel, serta cache gambar & video background terbaru dari sumber resmi.

---

## 1. Latar Belakang & Tujuan

Saat ini `dolphin-launcher` baru mendukung impor instalasi game yang sudah ada (`existing_install = true`) dengan versi placeholder `"Imported"`, data katalog & background masih statis (`dev_bg/...`), `add_install` menolak download baru, dan `add_repository`/`toggle_manifest` masih berupa stub.

Tujuan desain ini adalah menghadirkan fitur **Direct Game Download**, **Version-Aware Update**, dan **Cached Dynamic Background Media** yang lebih baik daripada pendekatan third-party launchers untuk **4 game utama server Global**:
1. **Genshin Impact** (`genshin`)
2. **Honkai: Star Rail** (`hsr`)
3. **Zenless Zone Zero** (`zzz`)
4. **Wuthering Waves** (`wuwa`)

### Target Utama (Goals)
- **Download Minimal + Paket Audio Opsional:** Saat mengunduh game baru, default hanya mengunduh komponen inti minimum (`matching_field = "game"` di HoYoverse; core `resource[]` di Wuthering Waves). Apabila sumber game menyediakan paket audio/voice-over terpisah (`en-us`, `ja-jp`, `zh-cn`, `ko-kr` pada Genshin/HSR/ZZZ), UI menampilkan daftar centang opsional agar user dapat memilih 0, 1, atau lebih bahasa; bila tidak ada (seperti WuWa), bagian tersebut tidak ditampilkan.
- **Zero-Maintenance saat Game Patch:** Manifest tidak menyimpan daftar file/URL versi statis yang basi tiap patch; backend menanyakan manifest rilis terbaru secara live ke API resmi.
- **Lebih Baik dari third-party launcher (Streaming Langsung & Hemat Disk 1×):** Menghindari keharusan memiliki 2× ruang disk akibat mengunduh & mengekstrak arsip ZIP raksasa. Data di-stream langsung per file / per chunk ke `<target>.hxpart` dengan verifikasi hash MD5 + atomic rename.
- **Pause / Resume / Cancel Persisten:** Terintegrasi penuh dengan `QueueCoordinator` & `JobControl`. Progres download bertahan meski aplikasi ditutup/crash dan dapat di-Resume dari titik terakhir.
- **Version-Aware Update (Wajib Update, Terkunci Walau Offline):** Jika versi lokal terbaca valid dan tertinggal dari `latest_version` resmi (`installed_version != latest_version`), tombol utama **wajib menjadi `Update`** (termasuk saat status `Offline`). Klik `Update` mengunduh hanya chunk/file yang berbeda/berubah (*full-manifest file/chunk diffing*, pure Rust).
- **Import Fleksibel dengan Opsi Verifikasi:** Saat mengimpor folder game yang sudah ada, launcher otomatis mencoba membaca penanda versi lokal (`config.ini` / metadata lokal), menyediakan **opsi centang opsional "Verify & Sync Version"** saat import, dan tetap mengizinkan **`Launch`** bila versi tidak terdeteksi (`"Imported"`) hingga user memverifikasi manual.
- **Background Gambar & Video Terbaru dengan Cache Ketat:** Mengambil aset background gambar & video resmi terbaru dari API publisher hanya saat **Import**, **Download/Update**, atau **Verify/Check Update**; menyimpannya di disk cache agar tidak pernah re-download berulang kali saat idle/pindah game; menyediakan pengaturan mode latar **Video / Image** (default **Video** saat import, otomatis fallback ke gambar cache jika sumber tidak punya video atau gagal decode).

### Non-Goals & Anti-Goals
- **Non-Goals:**
  - Server region China (CN / Bilibili); fokus saat ini khusus **server Global**.
  - Binary patcher eksternal (`hdiff` / `krdiff` C FFI); fase ini menggunakan *pure Rust* full-manifest chunk & file diffing.
  - Direct download untuk `endfield` (tetap *Import Existing only* sampai API/provider resminya ditambahkan).
  - Pre-download patch sebelum rilis resmi.
- **Anti-Goals:**
  - Tidak menyimpan URL file/hash per versi di manifest yang harus diedit manual tiap patch.
  - Tidak menghapus file user/mod (XXMI, ReShade, screenshot) saat update atau cancel.
  - Tidak mendownload ulang gambar/video background di setiap startup atau perpindahan seleksi game.

---

## 2. Pilihan Pendekatan (Approaches)

Selama brainstorming, tiga alternatif dipertimbangkan:
1. **Pendekatan A — Built-in Direct API Resolver (Tanpa Repo Eksternal):** Semua endpoint & ID Global ditanam di kode Rust. Zero-maintenance untuk patch, tetapi perubahan endpoint/executable butuh rilis biner baru.
2. **Pendekatan B — Self-Hosted Manifest Repo Gaya third-party launcher + GitHub Actions:** Launcher bergantung pada repo JSON eksternal yang digenerate GitHub Actions tiap patch. Fleksibel tanpa rilis ulang launcher, tetapi memaksa pemeliharaan infrastruktur tambahan.
3. **Pendekatan C — Hybrid: Manifest Konfigurasi Stabil + Live Official Resolver *(Dipilih)*:**
   - Manifest menyimpan definisi konfigurasi yang jarang berubah (built-in JSON untuk 4 game Global, dapat dioverride/ditambah via **Repos** JSON HTTPS).
   - Versi, file/chunk, checksum, serta aset media gambar/video diambil live dari API resmi oleh resolver Rust.

---

## 3. Arsitektur Manifest & Repository (`Repos`)

### 3.1 Skema `GameManifestSpec`
Disimpan sebagai modul konfigurasi di `shared/domain` / `backend/linux`:

```rust
pub enum ManifestProviderKind {
    HoyoverseSophon,
    KuroCdn,
}

pub struct GameManifestSpec {
    pub game_id: String,               // "genshin" | "hsr" | "zzz" | "wuwa"
    pub title: String,
    pub description: Option<String>,   // Dipakai jika repo menambah game baru di luar catalog seed
    pub icon_url: Option<String>,
    pub banner_url: Option<String>,
    pub provider: ManifestProviderKind,
    pub global_app_id: String,         // HoYo game_id (gopR6Cufr3 / 4ziysqXOQ8 / U5hbdsT9W7) atau Kuro GID (G153)
    pub launcher_id: Option<String>,   // HoYoPlay launcher_id (mis. VYTpXlbWo8)
    pub endpoint_url: String,          // Base API game branches / Kuro index.json
    pub secondary_endpoint_url: Option<String>, // Sophon getBuild / getAllGameBasicInfo
    pub media_endpoint_url: Option<String>,     // Endpoint khusus background media (Kuro background index / HoYo getAllGameBasicInfo)
    pub extra_id: Option<String>,      // Tag branch utama ("main") atau appKey Kuro
    pub executable_rel_path: String,   // Target .exe relatif terhadap install_dir
    pub default_preset_id: String,     // ID preset env dari presets.rs
    pub minimal_components: Vec<String>, // HoYo: ["game"]; Kuro: kosong (unduh core resource.json)
    pub exclude_prefixes: Vec<String>, // Opsional filter pengecualian path
    pub version_marker_file: Option<String>, // Mis. "config.ini" untuk HoYoverse
}
```

### 3.2 Built-in Manifest & Penyederhanaan `Repos`
- **Built-in:** Launcher menyertakan 4 `GameManifestSpec` Global (`genshin`, `hsr`, `zzz`, `wuwa`).
- **Menu `Repos` (`AddRepoModal`, `add_repository`, `toggle_manifest`):**
  - Menerima **URL HTTPS langsung ke file manifest JSON** (atau URL repository GitHub `https://github.com/<owner>/<repo>` + `branch` yang di-resolve menjadi URL raw HTTPS ke file `manifest.json`).
  - Menolak URL `git@` atau protokol non-HTTPS (kecuali `http://127.0.0.1` / `http://localhost` khusus test lokal).
  - Repo disimpan persisten (`config.json` / `repos.json`). Apabila beberapa repo aktif mendefinisikan `game_id` yang sama, repo dengan urutan/prioritas lebih akhir (yang aktif) meng-override `GameManifestSpec` built-in maupun repo sebelumnya.

---

## 4. Resolver Resmi & Pengambilan Media (Server Global)

### 4.1 HoYoverse Global (`hoyoverse_sophon`) — Genshin, HSR, ZZZ
1. **Versi & Build (`getGameBranches` → `getBuild`):**
   - Query `https://sg-hyp-api.hoyoverse.com/hyp/hyp-connect/api/getGameBranches?launcher_id=VYTpXlbWo8` untuk `game_ids[]` → memperoleh `main.tag` (`latest_version`), `package_id`, dan `password`.
   - Query Sophon `https://sg-public-api.hoyoverse.com/downloader/sophon_chunk/api/getBuild?branch=main&package_id=...&password=...&plat_app=ddxf6vlr1reo` → memilih kategori manifest yang `matching_field` berada di `minimal_components` (default `"game"`, melewati paket audio/quest opsional).
   - Unduh file manifest `.zstd` (`encryption: 0`, `compression: 1`), dekompresi dengan `zstd`, dan decode wire-format protobuf `SophonManifestProto` menjadi daftar `AssetInfo` (nama file relatif, `asset_size`, `asset_md5`, serta daftar `AssetChunk` lengkap dengan `chunk_name`, `chunk_offset`, `chunk_size`, `chunk_decompressed_md5`).
2. **Background Media (`getAllGameBasicInfo`):**
   - Query `https://sg-hyp-api.hoyoverse.com/hyp/hyp-connect/api/getAllGameBasicInfo?launcher_id=VYTpXlbWo8&language=en-us&game_id=<ID>`.
   - Mengambil `backgrounds[0].background.url` (WebP) dan `backgrounds[0].video.url` (WebM) serta `icon.url` bila ada.
3. **Versi Lokal (`config.ini`):**
   - Membaca & menulis `game_version=<ver>` di section `[General]` pada `<install_dir>/config.ini` (baik saat Import maupun setelah Download/Update/Verify).

### 4.2 Kuro Games Global (`kuro_cdn`) — Wuthering Waves (`G153`)
1. **Index & Daftar File (`index.json` → `indexFile.json`):**
   - Mengambil `https://prod-alicdn-gamestarter.kurogame.com/launcher/game/G153/50004_obOHXFrFanqsaIEOmuKroCcbZkQRBC7c/index.json` (mendukung dekode gzip jika server mengembalikan gzip bytes) → `default.version` (`latest_version`), `default.cdnList` (diurutkan berdasar bobot `P` tertinggi dengan fallback otomatis antar CDN), dan `default.config.indexFile` (`.../indexFile.json`).
   - Mem-parse `resource[]` (`dest`, `md5`, `size`). Untuk WuWa `indexFile.json` tidak memiliki tag kategori komponen seperti Sophon, sehingga seluruh file dalam `resource[]` (kecuali path yang cocok dengan `exclude_prefixes` jika diatur) diunduh sebagai client inti.
   - Setiap path `dest` wajib melewati validasi keamanan path (relatif, tanpa `..` atau prefix root, dan tidak keluar dari `install_dir`).
2. **Background Media (`launcher/index.json` → `background/<hash>/en.json`):**
   - Mengambil `functionCode.background` dari starter `https://prod-alicdn-gamestarter.kurogame.com/launcher/launcher/50004_obOHXFrFanqsaIEOmuKroCcbZkQRBC7c/G153/index.json`, lalu memuat `.../launcher/50004_obOHXFrFanqsaIEOmuKroCcbZkQRBC7c/G153/background/<hash>/en.json` untuk memperoleh `firstFrameImage` (WebP) dan `backgroundFile` (MP4 saat `backgroundFileType == 2`).
3. **Versi Lokal WuWa:**
   - Membaca marker versi lokal di folder game bila tersedia (mis. `launcherDownloadConfig.json` atau `.dolphin-manifest.json`), dan menulis `.dolphin-manifest.json` setelah Download/Update/Verify berhasil.

---

## 5. Mesin Download Streaming, Resume Persisten, & Keamanan File

Modul `backend/linux/src/game_downloader.rs` mengelola eksekusi unduhan untuk mode `FreshInstall`, `Update`, dan `VerifyRepair`.

### 5.1 Konkurensi & Preflight
- **Antrean 1 Job Aktif (`QueueSnapshot.running: Option<QueueJob>`):** Menjaga kontrak domain & UI tetap konsisten (1 game/runner aktif berjalan pada satu waktu, sisanya mengantre di `queued`). Nilai `global.max_concurrent_downloads` digunakan untuk menentukan jumlah worker paralel (chunk/file) dalam satu job (mis. 4–8 koneksi).
- **Preflight Disk (`statvfs`):** Menghitung kebutuhan ruang aktual dari manifest (`required_bytes`) dan sisa ruang filesystem target `install_dir` sebelum memulai job; menolak bila ruang tidak memadai (kecuali pada `Update`/`Verify` yang hanya butuh ruang delta file berubah + buffer aman).

### 5.2 Streaming Atomic & `.dolphin-manifest.json`
- Tidak ada download arsip ZIP raksasa yang butuh 2× ruang disk.
- Setiap chunk (Sophon) atau file (Kuro) diunduh melalui file temporer `<dest>.hxpart` (untuk Kuro juga mendukung HTTP `Range` resume bila didukung CDN), diverifikasi MD5-nya, lalu dilakukan **atomic rename** ke `<dest>`.
- Mematuhi `global.max_download_speed_kbps` dan memancarkan `JobProgressSample` + `TelemetrySample` ke `QueueCoordinator`.
- Setiap selesai `FreshInstall` / `Update` / `VerifyRepair`, launcher menulis **`.dolphin-manifest.json`** di `<install_dir>` berisi daftar path relatif file resmi yang dikelola launcher + versi terpasang.
  - **Saat `Update`:** File usang yang ada di `.dolphin-manifest.json` sebelumnya tetapi tidak ada di manifest baru dapat dihapus dengan aman. File di luar manifest (mis. mod XXMI, shader preset, screenshot user) **tidak pernah disentuh**.
  - **Saat `FreshInstall` di-Cancel:** Hanya file `.hxpart`, file yang sudah terbuat dan tercatat di state download launcher, serta folder kosong yang dibuat launcher yang dibersihkan—tanpa menghapus folder existing user yang non-empty.

### 5.3 Persistent Pause, Resume, & Crash Recovery
- State unduhan disimpan persisten ke `<data_dir>/downloads/<install_id>.json` (`install_id`, `game_id`, `target_version`, `mode`, daftar chunk/file selesai).
- **Pause:** Menghentikan worker lewat `JobControl`, menjaga `.hxpart` & state JSON, dan memindahkan job ke `paused_jobs`.
- **Crash / App Exit Recovery:** Jika launcher ditutup saat ada job yang statusnya `running` ataupun `paused`, pada `bootstrap()` berikutnya job dipulihkan ke **`paused_jobs`** (status menunggu user klik **Resume** secara eksplisit, tidak auto-download diam-diam saat startup).
- **Resume:** Memeriksa ulang file/chunk valid di disk dan melanjutkan hanya sisa yang belum selesai.

---

## 6. Aturan Versi, Update Wajib (Termasuk Offline), & Import Fleksibel

### 6.1 `determine_button_type` & Penanganan `"Imported"`
Aturan state machine tombol utama pada `shared/domain/src/library.rs` diperjelas agar memenuhi kedua kebutuhan user:
1. Jika `is_downloading` → `Pause`.
2. Jika `is_queued` → `Queued`.
3. Jika `!has_install` → `Download`.
4. Jika `has_resume_state || is_updating_resume` → `Resume`.
5. **Kunci Update Ketat (Termasuk Saat Offline):**
   - Jika `installed_version` bernilai versi valid (bukan kosong dan bukan `"Imported"`/`"Unknown"`) **DAN** `latest_version` tersedia **DAN** `installed_version != latest_version` → tombol **wajib `Update`** (meski launcher dalam kondisi **Offline**).
6. **Fleksibel untuk Import Tanpa Marker Versi:**
   - Jika `installed_version` bernilai `"Imported"` (tidak ada file marker versi seperti `config.ini` di folder impor) → tombol tetap **`Launch`** (tidak mengunci game lama yang sudah bisa jalan), disertai indikator di detail/settings bahwa versi belum tersinkron dan dapat diverifikasi kapan saja via **Verify & Sync Version**.

### 6.2 Alur Import Existing & Verify/Sync Opsional
1. Pada `DownloadGameModal` (saat `existing_install == true`):
   - Tambahkan toggle/checkbox opsional **"Verify & Sync Version Now"** (default `false` agar import cepat; user bebas mencentangnya bila ingin langsung cek integritas & menyinkronkan versi).
   - **Selalu coba deteksi versi lokal otomatis** saat import (baca `config.ini` HoYoverse atau metadata Kuro):
     - Jika terbaca, simpan sebagai `installed_version` (mis. `3.8.0`). Jika sudah ada versi baru di API resmi (`3.9.0`), tombol langsung berubah ke `Update`.
     - Jika tidak terbaca dan user tidak mencentang Verify, simpan sebagai `"Imported"` (tetap bisa `Launch`).
     - Jika user mencentang Verify saat import: jalankan job `VerifyRepair` terhadap manifest resmi `latest_version` (skip file yang size + MD5 sudah cocok, unduh hanya yang kurang/rusak) lalu setel `installed_version = latest_version`.
2. **Delta Update & Verify/Repair (Pure Rust):**
   - Mode `Update` dan `VerifyRepair` membandingkan setiap file di `<install_dir>` terhadap manifest resmi `latest_version` (per file size + MD5, dan untuk Sophon per chunk MD5 pada file yang ukurannya/hash-nya berbeda) dan **hanya mengunduh chunk/file yang berbeda, hilang, atau rusak**.

---

## 7. Background Gambar & Video Terbaru dengan Cache Ketat

### 7.1 Aturan Pengambilan & Caching Media (`<cache_dir>/media/<game_id>/`)
Agar tampilan launcher segar (bukan gambar statis `dev_bg` saja) tanpa pernah memboroskan bandwidth:
- Backend menyimpan cache lokal per game di `<cache_dir>/media/<game_id>/`:
  - `background.webp` (gambar statis terbaru)
  - `background_video.webm` / `.mp4` (video loop terbaru, jika sumber memilikinya)
  - `media.json` (berisi URL terakhir + timestamp sinkronisasi sehingga tidak mengunduh ulang file yang sama jika URL tidak berubah).
- **Kapan Media Diambil dari Sumber Resmi (Hanya 3 Momen):**
  1. Saat **Import Existing Game** selesai dilakukan (langsung mengambil gambar & video terbaru untuk game tersebut).
  2. Saat **Download Baru / Update Game** dijalankan.
  3. Saat user secara eksplisit menekan **Verify / Check for Updates**.
- **Saat Startup / Pindah Game:** UI **wajib membaca dari disk cache lokal** dan **dilarang** melakukan request download gambar/video ke server saat user sekadar membuka aplikasi atau berpindah kartu game.

### 7.2 Progressive Media Loading, Video vs Image, & Auto-Fallback
Untuk menjamin latar belakang **tidak pernah blank hitam atau error** meskipun file gambar/video dari CDN berukuran besar atau masih diunduh di background:

1. **Progressive Visual Pipeline (4 Tahap Mulus di `BackgroundStage`):**
   - **Tahap 0 — Instan / Embedded Blur Placeholder (0 ms):** Saat pertama kali dibuka atau sementara cache gambar baru masih diunduh, tampilkan gambar bawaan yang sudah di-embed ringan (`dev_bg/preview_01..05.webp` sesuai game, atau frame buram/beresolusi rendah yang di-downscale) dengan efek blur lembut/halus. Tidak ada layar hitam atau spinner kosong.
   - **Tahap 1 — Unduh Gambar Statis Dahulu (Prioritas Utama):** `media_cache.rs` selalu mengunduh gambar statis (`background.webp` / `firstFrameImage`) **lebih dulu** ke file sementara `.hxpart` lalu atomic rename setelah lengkap. Begitu selesai dan `BackendEvent` memberi tahu media ter-update, `BackgroundStage` langsung melakukan crossfade dari placeholder blur ke gambar statis tajam beresolusi penuh.
   - **Tahap 2 — Unduh Video di Background (Sambil Tetap Tampilkan Gambar):** Jika mode **Video** aktif dan sumber game memiliki video (`.webm`/`.mp4`), video diunduh secara asinkron ke `.hxpart` di background sementara layar tetap menampilkan gambar statis tajam (Tahap 1) tanpa freeze.
   - **Tahap 3 — Transisi Mulus ke Video Ter-Cache:** Begitu file video selesai diunduh + atomic rename ke disk cache (`background_video.webm` / `.mp4`) dan frame awal berhasil didekode oleh worker background, `BackgroundStage` melakukan crossfade halus ke video loop.

2. **Pengaturan Mode Latar & Arsitektur Video Decoder Aman (`BackgroundStage`):**
   - Tambahkan preferensi `BackgroundMediaMode` (`Video` | `Image`) pada konfigurasi (default **Video** ketika user mengimpor atau mendownload game; dapat diubah di Pengaturan UI antara **Video** atau **Image**).
   - Upgrade `BackgroundStage` ([background_stage.rs](file:///home/budicuy/Dokumen/PROJEK/dolphin-launcher/frontend/ui_shell/src/views/background_stage.rs)) agar mendukung pemuatan file gambar dari path disk absolut (`<cache_dir>/media/<game_id>/...`), efek blur lembut untuk placeholder saat media remote sedang diambil, serta abstraksi `VideoFrameSource` untuk memutar loop frame video (`~24–30 fps`, downscaled ke maksimal `1920x1080`) ke `RenderImage` tanpa memblokir UI thread.
   - **Isolasi Decoder & Strategi Bundle Minimal FFmpeg:** Video asli ke-4 game menggunakan **VP9 1080p** (HoYoverse `.webm`) dan **H.264 3840×2280** (Wuthering Waves `.mp4`). Agar keamanan memori aplikasi Rust tidak tercemar unsafe C FFI namun tetap kompatibel di seluruh distribusi Linux meski OS user belum memasang FFmpeg:
     - Backend decoder dijalankan di **proses anak terpisah (*sandboxed child sidecar*)** — memori Rust tetap 100% aman dari C memory bugs.
     - Resolver sidecar memprioritaskan binary **FFmpeg minimal ter-bundle** (`<exe_dir>/ffmpeg` → `<exe_dir>/bin/ffmpeg` → `<data_dir>/tools/ffmpeg`) baru fallback ke `ffmpeg` di `$PATH` sistem (bukan sebaliknya: binary bundled yang ringkas diutamakan bila tersedia).
     - Disediakan skrip bundling/kompilasi `scripts/build_minimal_ffmpeg.sh` yang hanya mengaktifkan demuxer `mov,mp4,matroska,webm` dan decoder `vp9,vp8,h264,av1` + filter `scale,fps` (tanpa encoder, audio, atau lib eksternal) agar ukurannya minimal (~3–8 MB). *(Catatan: implementasi dibungkus di balik trait `VideoFrameSource` sehingga bila di masa depan decoder Pure Rust seperti `rusty_h264`/`vp9dec` sudah matang penuh, backend decoder dapat ditukar tanpa mengubah `BackgroundStage`).*
   - **Fallback Otomatis:** Jika sumber resmi tidak menyediakan video, cache video gagal diunduh/korup, atau binary sidecar decoder belum tersedia, tampilan tetap aman pada gambar ter-cache (`background.webp`); dan jika cache gambar juga belum tersedia, fallback ke aset embedded `dev_bg/...`.

---

## 8. Ringkasan Perubahan Kode & Dependensi

- **`Cargo.toml` / `backend/linux/Cargo.toml`:** Tambah `zstd`, `md-5` (dan `prost` atau parser protobuf minimal internal tanpa butuh `protoc` sistem), serta cek ruang disk via `libc::statvfs` / crate filesystem ringan.
- **`shared/domain`:**
  - Tambah `GameManifestSpec`, `ManifestProviderKind`, `OptionalPackageInfo` (`id`, `label`, `size_bytes`), `GamePreflightInfo` (`download_size_bytes`, `required_disk_bytes`, `available_disk_bytes`, `supports_direct_download`, `optional_packages`), `BackgroundMediaMode` (`Video` / `Image`), `CreateInstallRequest.selected_optional_packages`, `CreateInstallRequest.verify_on_import`, dan penyesuaian aturan `determine_button_type` untuk `"Imported"` vs versi tervalidasi (tetap kunci `Update` saat offline).
- **`backend/api` & `backend/mock`:**
  - Tambah method preflight ukuran & sinkronisasi/verifikasi (`resolve_install_plan`, `check_game_updates`, `verify_install`, atau perluasan `GameAction`) serta dukungan media cache path pada `InstallDetails`/`InstallCard`.
- **`backend/linux`:**
  - Modul baru: `game_manifest.rs` (built-in + HTTPS JSON repo override), `sophon.rs` (`getGameBranches` + `getBuild` + `getAllGameBasicInfo` + protobuf `.zstd` parser), `kuro_cdn.rs` (`index.json` + `resource.json` + media `en.json`), `media_cache.rs` (fetch & disk cache gambar/video hanya pada 3 momen pemicu), dan `game_downloader.rs` (preflight `statvfs`, pool worker, `.hxpart` atomic write, `.dolphin-manifest.json`, resume persisten, delta diff update & verify).
- **`frontend/ui_shell`:**
  - [download_game.rs](file:///home/budicuy/Dokumen/PROJEK/dolphin-launcher/frontend/ui_shell/src/popups/download_game.rs): mode `Download New Game` tampilkan ukuran riil dari `resolve_install_plan` & disk tersedia plus daftar centang **Optional Voice-Over Packs** (hanya muncul bila `optional_packages` tidak kosong; memengaruhi estimasi `Required`); mode `Import Existing` tambah toggle opsional **"Verify & Sync Version Now"**.
  - [game_settings.rs](file:///home/budicuy/Dokumen/PROJEK/dolphin-launcher/frontend/ui_shell/src/popups/game_settings.rs) & Global Settings: tombol **Check Updates**, **Verify / Repair Files**, serta opsi **Background Mode (`Video` / `Image`)**.
  - [background_stage.rs](file:///home/budicuy/Dokumen/PROJEK/dolphin-launcher/frontend/ui_shell/src/views/background_stage.rs): dukung path cache disk lokal + loop player frame video dengan fallback otomatis ke gambar statis cache.
  - [repos_panel.rs](file:///home/budicuy/Dokumen/PROJEK/dolphin-launcher/frontend/ui_shell/src/views/island_panels/repos_panel.rs) & [mod.rs](file:///home/budicuy/Dokumen/PROJEK/dolphin-launcher/frontend/ui_shell/src/popups/mod.rs): sesuaikan validasi & alur URL HTTPS manifest JSON.

---

## 9. Hal yang Diserahkan ke Implementer / Builder

Detail berikut ditentukan mandiri pada tahap perencanaan & implementasi tanpa mengubah kontrak di atas:
- Implementasi parser protobuf Sophon (apakah memakai crate `prost` dengan struct manual atau decoder wire-format internal tanpa `protoc`).
- Jumlah pasti worker konkuren default (mis. 4–8 worker), ukuran chunk buffer I/O, dan interval throttling progress event.
- Detil implementasi video frame reader (`ffmpeg` CLI pipe vs library decoder yang tersedia di Linux) selama memenuhi batas CPU/RAM rendah dan fallback otomatis ke gambar cache.
- Penataan visual persis komponen UI baru selama tetap mematuhi `DesignTokens`.
