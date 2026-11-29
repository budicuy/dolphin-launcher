# Desain Arsitektur: Unified `game-cdn` & Penambahan 4 Game Baru (`hi3`, `pgr`, `endfield`, `nte`)

Tanggal: 2026-11-30  
Status: Siap Review User (Lulus Builder Check & Verifikasi API Live)  
Repositori: `dolphin-launcher`

---

## 1. Tujuan & Konteks

Menambahkan dukungan resmi untuk 4 game global baru di `dolphin-launcher` — **Honkai Impact 3rd (`hi3`)**, **Punishing: Gray Raven (`pgr`)**, **Arknights: Endfield (`endfield`)**, dan **Neverness to Everness (`nte`)** — sekaligus menyatukan lapisan resolusi CDN yang sebelumnya terpisah (`crates/cdn-sophon` dan `crates/cdn-kuro`) ke dalam satu crate terpadu `crates/game-cdn`.

Saat ini workspace `dolphin-launcher` memiliki 32 crate, dan setiap penambahan publisher CDN baru memaksa pembuatan crate baru serta cabang `match spec.provider` berulang di `backend-linux`, `game-downloader`, `media-cache`, dan `game-import`. Penyatuan CDN ke satu crate dengan kontrak seragam dan tiga model download generik (`SophonChunks`, `DirectFiles`, `SplitZipArchive`) menghilangkan duplikasi infrastruktur sambil tetap menghormati perbedaan protokol asli tiap publisher.

---

## 2. Goals, Non-Goals, & Anti-Goals

### Goals
1. **Satu Crate CDN Terpadu (`crates/game-cdn`):** Menggabungkan provider `sophon`, `kuro`, `gryphline`, dan `perfectworld` di balik satu kontrak dispatch lengkap (8 fungsi publik) sehingga tidak ada lagi `match spec.provider` tersebar di `backend-linux`, `media-cache`, dan `game-import`.
2. **Model Download Generik di `game-downloader`:**
   - `SophonChunks` untuk game HoYoverse (`genshin`, `hsr`, `zzz`, `hi3`).
   - `DirectFiles` (generalisasi `kuro_worker` → `direct_file_worker`) untuk game berbasis daftar file + MD5 + multi-CDN fallback (`wuwa`, `pgr`, `nte`), mendukung custom HTTP headers (mis. `Referer`) dan byte-range slicing (`source_offset: Option<u64>`) untuk `PatcherPak` milik Perfect World.
   - `SplitZipArchive` (`split_zip_worker`) untuk game berbasis multi-part zip (`.zip.001..NNN`) dengan verifikasi MD5 per-part, resume `.hxpart`, dan ekstraksi streaming via `MultiVolumeReader` tanpa menggabungkan file arsip secara fisik di disk (`endfield`).
3. **4 Game Baru Terintegrasi Penuh:** Manifest JSON tertanam (`manifests/{hi3,pgr,endfield,nte}.json`), seed katalog di `crates/domain/src/catalog.rs`, ikon lokal (`assets/game_icons/{hi3,pgr,endfield,nte}.png`), deteksi import/versi lokal di `game-import`, pembersihan AppData prefix di `wine-prefix`, preset avatar di `user-profile`, sinkronisasi media, dan argumen launch yang tepat di `launch_ops.rs`.
4. **Eksekusi Bertahap (4 Milestone Terverifikasi):** Milestone 1 (`game-cdn` + `hi3` + `pgr`), Milestone 2 (`endfield`), Milestone 3 (`nte`), Milestone 4 (`CHANGELOG.md` + verifikasi penuh).
5. **Dokumentasi Perubahan Formal:** Menambahkan `CHANGELOG.md` di root repositori `dolphin-launcher` mengikuti *Keep a Changelog 1.1.0* yang lugas, formal, dan bebas pola tulisan AI generik (`no-ai-slop`).

### Non-Goals
- Tidak membangun ulang antarmuka login OAuth/WebView milik launcher vendor (seperti `NTE LoginHost` berbasis Avalonia/C#); untuk `nte`, launcher menyediakan direct download + launch `HTGame.exe` dengan argumen wajib dan mengizinkan user mengganti executable ke `NTEGlobalGame.exe` di pengaturan game.
- Tidak menambahkan dukungan server CN/TW/JP/Bilibili pada fase ini (seluruh 4 game baru fokus ke region **Global**, konsisten dengan 4 game lama).
- Tidak memodifikasi skema `config.json` user secara breaking.

### Anti-Goals
- **Regresi pada 4 game existing (`genshin`, `hsr`, `zzz`, `wuwa`):** Seluruh preflight, download, resume `.hxpart`, optional pack install/remove, verify/repair, import, dan launch game lama harus tetap lulus tanpa perubahan perilaku yang merusak.
- **Kerentanan Path Traversal / Symlink pada Ekstraksi & Download:** Baik `DirectFiles` maupun `SplitZipArchive` wajib menormalisasi separator `\` → `/`, memvalidasi setiap path relatif via `validate_safe_relative_path`, dan menolak entry ZIP bertipe symlink (`S_IFLNK`).
- **Double Disk Footprint pada Split-Zip:** `SplitZipArchive` tidak boleh menyalin/menggabungkan 62+ GiB `.zip.001..NNN` menjadi satu file `.zip` baru sebelum ekstraksi.

---

## 3. Batasan Teknis (Constraints)

1. **Kompatibilitas Workspace & Rust Edition 2024:** Mengikuti standar `Cargo.toml` workspace (`reqwest` `rustls-tls`, `tokio`, `md-5`, `flate2`, `zstd`, `serde`/`serde_json`). Penambahan crate eksternal minimal: `zip` (ekstraksi split-zip, fitur `deflate` saja), `aes` + `cbc` (dekripsi `PatcherXML0` AES-128-CBC), dan `quick-xml` (parsing aman `config.xml` & `ResList.bin`).
2. **Offline Deterministic Tests:** Semua unit/integration test CDN dan downloader wajib berjalan offline memakai mock HTTP server lokal.
3. **Kualitas Dokumentasi:** `CHANGELOG.md` wajib mengikuti standar *Keep a Changelog 1.1.0* dan bebas kata/pola AI slop.

---

## 4. Pendekatan yang Dipertimbangkan

| Pendekatan | Ringkasan | Trade-off | Keputusan |
| :--- | :--- | :--- | :--- |
| **Pendekatan A (Dipilih)** | Satukan `cdn-sophon` + `cdn-kuro` + `gryphline` + `perfectworld` ke **1 crate terpadu `crates/game-cdn`** dengan kontrak seragam dan worker `DirectFiles` yang dipakai bersama, dikerjakan dalam **4 milestone bertahap**. | Memerlukan refactor awal pemindahan `cdn-sophon` & `cdn-kuro`, tetapi memotong duplikasi jangka panjang, menghilangkan exhaustive `match spec.provider` di luar `game-cdn`, dan menjaga risiko debug per game terisolasi. | **Dipilih oleh user** |
| **Pendekatan B** | Sama seperti A (1 crate `crates/game-cdn`), tetapi seluruh 4 game dikerjakan sekaligus dalam satu gelombang besar. | Risiko debugging menumpuk terutama pada `PatcherXML0` dan mekanisme split-zip. | Ditolak |
| **Pendekatan C** | Mempertahankan `crates/cdn-sophon` dan `crates/cdn-kuro` terpisah lalu menambah 2 crate baru (`cdn-gryphline`, `cdn-perfectworld`). | Menambah jumlah crate workspace (32 → 34) dan memperbanyak cabang `match` serta duplikasi HTTP/retry. | Ditolak |

---

## 5. Rancangan Arsitektur Detail

### 5.1 Unified Crate: `crates/game-cdn` (`dolphin-game-cdn`)

Crate `crates/cdn-sophon` dan `crates/cdn-kuro` dilebur menjadi `crates/game-cdn`:

```text
crates/game-cdn/
  Cargo.toml
  src/
    lib.rs            # Unified dispatch (8 public functions) & shared release/preflight types
    http.rs           # Shared retry helper, gzip-aware JSON fetch, custom headers (Referer / UA)
    sophon.rs         # HoYoverse Global HYP + Sophon Protobuf/Zstd (genshin, hsr, zzz, hi3)
    kuro.rs           # Kuro Games Global CDN index.json + indexFile.json + multi-pack (wuwa, pgr)
    gryphline.rs      # Gryphline API get_latest + batch_proxy media + split-zip plan (endfield)
    patcher_xml0.rs   # Perfect World PatcherXML0 AES-128-CBC + PKCS7 + zlib codec
    perfectworld.rs   # Perfect World pw_sdk: config.xml (branch redirect) + ResList.bin XML parser (nte)
  tests/
    sophon_resolver.rs
    kuro_resolver.rs
    gryphline_resolver.rs
    perfectworld_resolver.rs
```

#### Pembaruan Domain (`crates/domain/src/library.rs`)
Memperluas `ManifestProviderKind`:
- `HoyoverseSophon` (`"sophon"` / `"hoyoverse"`)
- `KuroCdn` (`"kuro"` / `"kuro_cdn"`)
- `GryphlineCdn` (`"gryphline"` / `"gryphline_cdn"`)
- `PerfectWorldCdn` (`"perfectworld"` / `"perfect_world"` / `"pw_sdk"`)

#### Pembaruan Skema Manifest (`crates/game-manifest/src/lib.rs`)
Menambahkan alias/field opsional di `LocalManifestFile`:
- `fallback_endpoint: Option<String>` (dipetakan ke `secondary_endpoint_url` bersama `sophon_build`, dengan prioritas `sophon_build.or(fallback_endpoint)`).
- Field `"branch"` yang sudah ada tetap dipetakan ke `extra_id` (dipakai WuWa/PGR untuk app token `50004_...`/`50015_...`, dan dipakai NTE untuk seed branch `"PC_140"`).

#### Kontrak Dispatch Terpadu (8 Fungsi Publik di `dolphin-game-cdn`)
Seluruh call site di `backend-linux` (`download_ops.rs`), `media-cache`, dan `game-import` memanggil fungsi berikut (menghapus semua `match spec.provider` eksternal):
1. `resolve_preflight(http, spec) -> Result<UnifiedPreflightMetadata, BackendError>`
2. `resolve_release(http, spec, selected_components: &[String]) -> Result<UnifiedResolvedRelease, BackendError>`
3. `resolve_pack_only(http, spec, pack_id: &str) -> Result<UnifiedResolvedRelease, BackendError>` — mendukung `HoyoverseSophon` & `KuroCdn` (multi-pack); mengembalikan `BackendError::Validation` untuk provider tanpa optional pack (`GryphlineCdn`, `PerfectWorldCdn`, atau `KuroCdn` single-index seperti PGR).
4. `resolve_latest_version(http, spec) -> Result<String, BackendError>`
5. `fetch_latest_patch_date(http, spec) -> Result<Option<String>, BackendError>` — mengembalikan `Ok(None)` untuk provider yang tidak menyediakan tanggal patch di API launcher.
6. `resolve_media(http, spec) -> Result<MediaAssetInfo, BackendError>` — selaras langsung dengan tipe `MediaAssetInfo` yang dipakai `media-cache` (`image_url: Option<String>`).
7. `detect_local_version(spec, install_dir: &Path) -> Option<String>`
8. `write_local_version(spec, install_dir: &Path, version: &str) -> Result<(), BackendError>` — menulis `config.ini` untuk `HoyoverseSophon` (termasuk `hi3`); no-op `Ok(())` untuk provider lain karena versi dicatat di `.dolphin-manifest.json`.

#### Model `UnifiedResolvedRelease`
1. `UnifiedResolvedRelease::Sophon(SophonResolvedRelease)` — tetap memakai format chunk HoYoverse.
2. `UnifiedResolvedRelease::DirectFiles(DirectFileRelease)`:
   - `version: String`
   - `cdn_base_urls: Vec<String>`
   - `total_size_bytes: u64`
   - `headers: Vec<(String, String)>` (opsional, mis. `("Referer", "https://nte.perfectworld.com/")`)
   - `files: Vec<DirectFileEntry>`:
     - `dest: String` (path relatif aman di `install_dir`)
     - `url_rel_path: String` (path relatif setelah `cdn_base_url`)
     - `source_offset: Option<u64>` (`None` untuk file penuh Kuro & `<Res>` NTE; `Some(offset)` untuk `<Entry>` dalam `PatcherPak` NTE yang diunduh via HTTP `Range: bytes={offset + resumed}-{offset + size - 1}`)
     - `md5: String`
     - `size: u64`
3. `UnifiedResolvedRelease::SplitZip(SplitZipRelease)`:
   - `version: String`
   - `download_size_bytes: u64` (jumlah seluruh `package_size` part `.zip.001..NNN`, mis. ~66.70 GB / 62.12 GiB)
   - `unpacked_size_bytes: u64` (`pkg.total_size.saturating_sub(download_size_bytes)` jika `pkg.total_size > download_size_bytes`, mis. ~72.92 GB / 67.91 GiB ukuran game terpasang — terverifikasi langsung dari ZIP64 Central Directory)
   - `required_disk_bytes: u64` (`pkg.total_size.max(download_size_bytes)` — di API Gryphline, `pkg.total_size` sudah mencakup `download_size + unpacked_size` = ~139.62 GB / 130.03 GiB ruang disk puncak selama ekstraksi sebelum `.dolphin-splitzip/` dihapus)
   - `parts: Vec<SplitZipPart>` (`filename`, `url`, `md5`, `size`)

---

### 5.2 Spesifikasi Detail 4 Game Baru (Terverifikasi API Live 30 Nov 2026)

| Field | Honkai Impact 3rd (`hi3`) | Punishing: Gray Raven (`pgr`) | Arknights: Endfield (`endfield`) | Neverness to Everness (`nte`) |
| :--- | :--- | :--- | :--- | :--- |
| **`id`** | `hi3` | `pgr` | `endfield` | `nte` |
| **`title`** | `Honkai Impact 3rd` | `Punishing: Gray Raven` | `Arknights: Endfield` | `Neverness to Everness` |
| **`provider`** | `sophon` | `kuro` | `gryphline` | `perfectworld` |
| **`app_id`** | `5TIVvvcwtM` (`launcher_id: VYTpXlbWo8`) | `G143` | `YDUTE5gscDZ229CW` | `3000001` |
| **`branch` (`extra_id`)** | *(kosong)* | `50015_LWdk9D2Ep9mpJmqBZZkcPBU2YNraEWBQ` | *(kosong)* | `PC_140` (seed branch) |
| **`executable`** | `BH3.exe` | `PGR.exe` | `Endfield.exe` | `Client/WindowsNoEditor/HT/Binaries/Win64/HTGame.exe` |
| **Live Version** | `9.1.0` | `4.9.0` (~68.4 GB) | `1.7.2` (66.7 GB dl / 72.9 GB installed / 139.6 GB peak) | `1.5.5` (~94 GB full + tag paks) |
| **`endpoint`** | `https://sg-hyp-api.hoyoverse.com/hyp/hyp-connect/api/getGameBranches` | `https://prod-alicdn-gamestarter.kurogame.com/launcher/game/G143/50015_LWdk9D2Ep9mpJmqBZZkcPBU2YNraEWBQ/index.json` | `https://launcher.gryphline.com/api/game/get_latest?appcode=YDUTE5gscDZ229CW&channel=6&sub_channel=6` | `https://ntecdn1.perfectworld.com/clientRes` |
| **`sophon_build` / `fallback_endpoint`** | `https://sg-public-api.hoyoverse.com/downloader/sophon_chunk/api/getBuild` | *(kosong)* | *(kosong)* | `https://ntecdn2.perfectworld.com/clientRes` |
| **`media_api`** | `https://sg-hyp-api.hoyoverse.com/hyp/hyp-connect/api/getAllGameBasicInfo?launcher_id=VYTpXlbWo8&language=en-us` | `https://prod-alicdn-gamestarter.kurogame.com/launcher/launcher/50015_LWdk9D2Ep9mpJmqBZZkcPBU2YNraEWBQ/G143/index.json` | `https://launcher.gryphline.com/api/proxy/web/batch_proxy` | *(kosong — pakai `media_image_url` fallback resmi)* |
| **Launch Args Default** | *(kosong)* | *(kosong)* | *(kosong)* | `/Game/LoginAndCreate/Map/Updater/Updater_P -SAVEWINPOS=1` (hanya jika executable `HTGame.exe`) |

---

### 5.3 Detail Teknis Per Provider & Worker

#### A. HI3 (`sophon.rs`)
- `minimal_components: ["game", "asb"]` (HI3 tidak memiliki kategori voice pack terpisah `en-us`/`ja-jp`; `sophon.rs` sudah menangani `optional_packages` kosong secara aman).
- **Deduplikasi aset:** Di `resolve_sophon_release`, tambahkan deduplikasi berbasis `relative_path` saat menggabungkan aset dari beberapa `minimal_components` (`game` + `asb`) agar dua worker tidak pernah menulis `.hxpart` ke target file yang sama secara bersamaan.
- `write_local_version` tetap menulis `config.ini` untuk `hi3` sama seperti `genshin`/`hsr`/`zzz`.

#### B. PGR (`kuro.rs`)
- Mode single-index (`packs` kosong di `manifests/pgr.json`): memakai `spec.endpoint_url` langsung untuk fetch `index.json` dan `default.resourcesBasePath` + `dest` untuk membentuk `url_rel_path` (terverifikasi HTTP 200 pada `.../zip/PGR.exe`).
- **Media API:** `fetch_kuro_media` mengambil `app_token` wajib dari `spec.extra_id` (`50015_LWdk9D2Ep9mpJmqBZZkcPBU2YNraEWBQ` untuk PGR, `50004_...` untuk WuWa) dan **menghapus fallback hardcoded WuWa** (`50004_obOHXFrFanqsaIEOmuKroCcbZkQRBC7c`). URL background PGR terverifikasi HTTP 200 dengan pola yang sama persis:
  `{base_prefix}/launcher/{app_token}/{gid}/background/{bg_hash}/en.json` → mengambil `firstFrameImage` (atau `backgroundFile` jika gambar).
- **Normalisasi `dest`:** Sebelum `validate_safe_relative_path`, pangkas leading `/` jika ada (`dest.trim_start_matches('/')`) sambil tetap menolak `..`, `\`, dan path kosong.

#### C. Endfield (`gryphline.rs` & `split_zip_worker.rs`)
1. **Schema API `get_latest` (Terverifikasi Live + ZIP64 Central Directory):**
   - `pkg.total_size` dan `pkg.packs[].package_size` berbentuk **string numerik** (`"139623810121"`, `"1073741824"`). Gunakan deserializer serde toleran string-atau-u64.
   - Terverifikasi langsung dari ZIP64 Central Directory part `.063` (1.724 file, `disk=0` single-stream binary split): ukuran terkompresi = `66.70 GB` (`62.12 GiB`), ukuran terekstrak = `72.92 GB` (`67.91 GiB`), dan `pkg.total_size` Gryphline (`139.62 GB` / `130.03 GiB`) **sudah merupakan `download_size + unpacked_size`**. Jadi `required_disk_bytes = pkg.total_size.max(download_size_bytes)` (~139.6 GB peak, lalu turun ke ~72.9 GB setelah `.dolphin-splitzip/` dihapus).
2. **Schema Media `batch_proxy` (Terverifikasi Live):**
   - Request `POST` dengan header `User-Agent` desktop (`Mozilla/5.0 (Windows NT 6.2; Win64; x64) ...`) dan body JSON:
     ```json
     {"proxy_reqs":[{"kind":"get_main_bg_image","get_main_bg_image_req":{"appcode":"YDUTE5gscDZ229CW","language":"en-us","channel":"6","sub_channel":"6","platform":"Windows","source":"launcher"}}]}
     ```
   - Response: ambil `proxy_rsps[kind == "get_main_bg_image"].get_main_bg_image_rsp.main_bg_image.url`.
   - **Urutan Fallback:** `gryphline.rs` WAJIB memanggil `batch_proxy` terlebih dahulu, dan baru fallback ke `spec.media_image_url` jika request gagal atau `url` kosong (tidak boleh short-circuit ke `media_image_url` sebelum API dipanggil).
3. **`split_zip_worker.rs`:**
   - **Tahap 1 (Download Parts):** Unduh seluruh part `.zip.001..NNN` ke `<install_dir>/.dolphin-splitzip/` dengan worker pool paralel, rate limiter, `.hxpart` resume, dan verifikasi MD5 tiap part. Daftarkan `<install_dir>/.dolphin-splitzip/` ke `CancelCleanupState.temp_dirs` agar `cleanup_on_cancel` menghapus direktori staging beserta seluruh part sementara jika user membatalkan download.
   - **Tahap 2 (Streaming Extract via `MultiVolumeReader`):** Implementasi `Read + Seek` atas slice file part berurutan (offset global → part `i`, offset lokal) tanpa menggabungkan file. Di dalam loop ekstraksi (`spawn_blocking`):
     - Cek `ctrl.is_paused()` / `ctrl.is_cancelled()` secara berkala per entry / per blok copy.
     - Normalisasi `\` → `/` dan validasi via `validate_safe_relative_path`.
     - Tolak entry ZIP yang merupakan symlink (`unix_mode() & 0o170000 == 0o120000`).
     - Catat setiap path & ukuran file terekstrak ke `DolphinManagedManifest` (`managed_files` + field opsional baru `file_sizes: HashMap<String, u64>` dengan `#[serde(default, skip_serializing_if = "HashMap::is_empty")]` agar 100% backward-compatible).
     - Hapus `<install_dir>/.dolphin-splitzip/` setelah ekstraksi selesai 100%.
   - **Progress Accounting 2 Tahap:** `total_bytes = download_size_bytes + total_unpacked_bytes` agar progres bergerak mulus dari download ke ekstraksi tanpa mentok di 100% sebelum ekstraksi mulai.
   - **Semantik `VerifyRepair` / `VerifyCoreOnly` pada `SplitZipArchive`:**
     - Jika `.dolphin-manifest.json` ada: periksa seluruh file pada `managed_files` (keberadaan + cocok ukuran dari `file_sizes` bila tersedia). Jika semua utuh dan versi cocok → selesai cepat tanpa re-download; jika ada yang hilang/ukuran rusak → jalankan re-install/ekstraksi bersih.
     - Jika `.dolphin-manifest.json` belum ada saat **import** (`VerifyCoreOnly` pada `verify_on_import`): cukup verifikasi keberadaan executable utama (`Endfield.exe`) non-kosong tanpa memicu re-download 62 GB. Hanya explicit `VerifyRepair` (atau executable hilang) yang memicu download penuh.

#### D. NTE (`patcher_xml0.rs`, `perfectworld.rs`, `direct_file_worker.rs`, `launch_ops.rs`)
1. **Header & Retry Multi-CDN:** Seluruh request ke `ntecdn1` / `ntecdn2` wajib mengirim `Referer: https://nte.perfectworld.com/` dan melakukan retry + fallback antar-CDN (karena TLS edge Perfect World sesekali mengembalikan `Connection reset by peer`).
2. **Alur Resolusi `config.xml` & Branch Redirect (Terverifikasi Live):**
   - URL `config.xml`: `{cdn}/{branch}/Version/Windows/config.xml`.
   - Format `config.xml`:
     ```xml
     <config>
       <ResVersion>1.5.5</ResVersion>
       <ResSize>85886465762</ResSize>
       <ResConfig>BASE64_JSON...</ResConfig>
     </config>
     ```
   - Jika `<ResConfig>` ada, decode base64 → JSON `{"branchName": "PC_150", "gameResUrl": [...]}`. Jika `branchName` berbeda dari branch saat ini, ulangi fetch ke branch baru (maksimal **3 hop** untuk mencegah loop tak terbatas) dan prioritaskan `gameResUrl` yang dikembalikan bersama fallback CDN dari manifest.
3. **Dekripsi `PatcherXML0` & Parsing `ResList.bin` (Terverifikasi Live):**
   - URL manifest: `{cdn}/{branch}/Version/Windows/version/{ResVersion}/ResList.bin.zip` → ekstrak entry `"ResList.bin"` via crate `zip`.
   - Format biner `PatcherXML0`:
     - Byte `0..12`: magic literal `b"PatcherXML0\0"`.
     - Byte `12..16`: `u32` little-endian `expected_decompressed_size`.
     - Byte `16..`: ciphertext `AES-128-CBC` dengan key `pad16("{appId}@Patcher", b'0')` (`b"3000001@Patcher0"`) dan IV `pad16("PatcherSDK", b'0')` (`b"PatcherSDK000000"`), padding PKCS7, diikuti payload zlib (`flate2::read::ZlibDecoder`). Validasi panjang output UTF-8 XML sama dengan `expected_decompressed_size`.
   - Schema XML `ResList.bin` aktual (seluruh field berupa **atribut XML**, `md5` **lowercase hex**):
     ```xml
     <ResList version="1.5.5" tag="baseTag">
       <Res filename="Client/WindowsNoEditor/HT/Binaries/Win64/HTGame.exe" filesize="282389352" md5="475d5fcb60fa064b1e557ef112dd86cc"/>
       <Package>
         <Pak md5="85118bc8b0d52945df65bb5914686c6a" filesize="187628905">
           <Entry name="Client/WindowsNoEditor/HT/Content/PatchPaks/global.utoc" start="5562" offset="5694" size="2054" md5="904b989becabe42a52c07fcd386357ae"/>
         </Pak>
       </Package>
       <BaseVersion version="0.104.5" tag="pakchunk104">
         <ResList>
           <Res .../>
           <Package><Pak ...><Entry .../></Pak></Package>
         </ResList>
       </BaseVersion>
     </ResList>
     ```
   - Mapping ke `DirectFileEntry` (mencakup root `<Res>`, root `<Package><Pak><Entry>`, serta `<Res>` & `<Package><Pak><Entry>` di dalam `<BaseVersion><ResList>` agar klien terpasang utuh):
     - Untuk `<Res>`: `dest = normalize(filename)`, `url_rel_path = format!("{branch}/Res/{}/{}.{}", &md5[..1], md5, filesize)`, `source_offset = None`, `md5 = md5.to_ascii_lowercase()`, `size = filesize`.
     - Untuk `<Pak><Entry>`: `dest = normalize(entry.name)`, `url_rel_path = format!("{branch}/Res/{}/{}.{}", &pak_md5[..1], pak_md5, pak_filesize)`, `source_offset = Some(entry.offset)`, `md5 = entry.md5.to_ascii_lowercase()`, `size = entry.size`. (Terverifikasi live HTTP 200 dengan `Range: bytes={offset}-{offset + size - 1}` menghasilkan MD5 cocok 100% tanpa perlu mengunduh/membongkar bundel `.pak`!)
4. **`direct_file_worker.rs`:**
   - Menambahkan dukungan `headers: &[(String, String)]` pada setiap request HTTP.
   - Mendukung `source_offset: Option<u64>`:
     - Jika `None`: perilaku sama seperti `kuro_worker` lama (`Range: bytes={resumed}-` bila resume, verifikasi MD5 + `size`).
     - Jika `Some(base_offset)`: kirim `Range: bytes={base_offset + resumed}-{base_offset + size - 1}`, pastikan respons `206 Partial Content`, baca tepat `size - resumed` byte, verifikasi MD5 + `size`.
5. **Launch Args & Import NTE:**
   - Di `crates/backend-linux/src/ops/launch_ops.rs`: hanya ketika `game_id == "nte"` **dan** nama file executable berakhir dengan `htgame.exe` (case-insensitive), injeksikan masing-masing token secara independen jika belum ada di argumen user:
     - `/Game/LoginAndCreate/Map/Updater/Updater_P` (jika belum ada argumen yang mengandung `/Game/`).
     - `-SAVEWINPOS=1` (jika belum ada argumen yang diawali `-SAVEWINPOS`).
     Dengan aturan ini, user yang menambah flag seperti `-dx12` tetap mendapat argumen map wajib, sedangkan user yang mengganti executable ke `NTEGlobalGame.exe` tidak dipaksa menerima argumen `HTGame.exe`.
   - Di `crates/game-import/src/lib.rs`: tambahkan kandidat fallback `NTEGlobalGame.exe` untuk `nte` (selain `spec.executable` `Client/WindowsNoEditor/HT/Binaries/Win64/HTGame.exe`).

---

### 5.4 Pembaruan Katalog, Aset, Prefix, & Test Existing (4 → 8 Game)

Daftar seluruh titik kode yang sebelumnya meng-hardcode 4 game dan wajib diperbarui secara sinkron:
1. `crates/domain/src/catalog.rs` & `crates/domain/tests/domain_models.rs`: `BUILTIN_CATALOG_SEEDS` (4 → 8 game).
2. `crates/game-manifest/src/lib.rs` & `crates/game-manifest/tests/game_manifest.rs`: `EMBEDDED_GAME_FILES` (4 → 8), melengkapi metadata `overview` pada 4 manifest baru, dan mengganti assertion lama `endfield is import-only` menjadi verifikasi manifest resmi `endfield`.
3. `crates/backend-linux/src/state.rs`: mengganti array hardcoded `["wuwa", "genshin", "hsr", "zzz"]` menjadi iterasi dinamis dari manifest registry/catalog, serta update `crates/backend-linux/tests/linux_backend_e2e.rs` (4 → 8).
4. `crates/wine-prefix/src/lib.rs`: menambahkan subpath AppData untuk `"hi3"`, `"pgr"`, `"nte"` di `game_appdata_subpaths` (bersama `"endfield"` yang sudah ada).
5. `assets/game_icons/{hi3,pgr,endfield,nte}.png` + `ui/tests/store_and_assets.rs`: menambahkan ikon PNG untuk 4 game baru (otomatis ter-embed via `rust-embed`) dan memverifikasi ke-8 ikon di tes UI.
6. `crates/user-profile/src/lib.rs`: memperluas `PRESET_AVATAR_PATHS` menjadi 8 ikon game dan memperbarui tes unit terkait.

---

## 6. Rencana Milestone (Bertahap)

- **Milestone 1 — Unified `crates/game-cdn` + HI3 & PGR:**
  - Buat `crates/game-cdn` (8 fungsi kontrak), pindahkan `sophon` (dengan dedup aset) & `kuro` (hapus fallback WuWa hardcoded, normalisasi leading `/`), hapus `crates/cdn-sophon` & `crates/cdn-kuro` dari workspace.
  - Generalisasi `kuro_worker` → `direct_file_worker` di `game-downloader` (dengan dukungan `headers` & `source_offset`), rapikan semua call site di `backend-linux`, `media-cache`, dan `game-import`.
  - Tambahkan manifest, katalog seed, ikon, prefix subpath, preset avatar, dan test untuk **Honkai Impact 3rd (`hi3`)** & **Punishing: Gray Raven (`pgr`)**.
- **Milestone 2 — Provider `gryphline` + Arknights: Endfield (`endfield`):**
  - Implementasi `crates/game-cdn/src/gryphline.rs` (`get_latest` string/u64 parser, `batch_proxy` dulu lalu fallback `media_image_url`, split-zip plan dengan peak disk `download + unpacked`) + mock HTTP tests.
  - Implementasi `crates/game-downloader/src/split_zip_worker.rs` (`MultiVolumeReader`, safe zip extract anti-symlink, `temp_dirs` cancel cleanup, `file_sizes` di `.dolphin-manifest.json`, 2-stage progress) + integration tests.
  - Tambahkan manifest, katalog seed, ikon, preset avatar, dan test untuk **Arknights: Endfield (`endfield`)**.
- **Milestone 3 — Provider `perfectworld` + Neverness to Everness (`nte`):**
  - Implementasi `crates/game-cdn/src/patcher_xml0.rs` (AES-128-CBC + PKCS7 + zlib) dan `crates/game-cdn/src/perfectworld.rs` (`config.xml` 3-hop branch redirect, `ResList.bin` `<Res>` + `<Package><Pak><Entry>` + `<BaseVersion>` parser, multi-CDN fallback + `Referer`) + mock HTTP tests.
  - Tambahkan injeksi argumen `HTGame.exe` di `launch_ops.rs`, fallback `NTEGlobalGame.exe` di `game-import`, manifest, katalog seed, ikon, prefix subpath, preset avatar, dan test untuk **Neverness to Everness (`nte`)**.
- **Milestone 4 — `CHANGELOG.md` & Verifikasi Akhir:**
  - Buat `CHANGELOG.md` di root `dolphin-launcher` mengikuti *Keep a Changelog 1.1.0* dan lolos audit `no-ai-slop`.
  - Jalankan full workspace `cargo test`, `cargo clippy --workspace --all-targets`, dan audit `git diff`.
