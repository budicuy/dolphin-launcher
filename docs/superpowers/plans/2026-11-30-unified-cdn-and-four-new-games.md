# Unified `game-cdn` & 4 Game Baru (`hi3`, `pgr`, `endfield`, `nte`) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Mode eksekusi default proyek ini adalah **Swarm-driven** (worker implementer `gemini-4-hydrogen-low` + verifier akhir `gemini-4-neon-high` sesuai aturan global *Integrasi Workflow Superpowers + Swarm*), atau `superpowers:subagent-driven-development` / `superpowers:executing-plans` bila dipilih lain oleh user. Gunakan sintaks checkbox (`- [ ]`) untuk pelacakan progres.

**Goal:** Menyatukan seluruh provider CDN (`sophon`, `kuro`, `gryphline`, `perfectworld`) ke dalam satu crate `crates/game-cdn`, menggeneralisasi downloader menjadi tiga model (`SophonChunks`, `DirectFiles`, `SplitZipArchive`), menambahkan 4 game global baru (`hi3`, `pgr`, `endfield`, `nte`) beserta aset/katalog/launch/prefix/test, serta membuat `CHANGELOG.md` formal yang bebas AI slop.

**Architecture:** `crates/cdn-sophon` dan `crates/cdn-kuro` dilebur ke `crates/game-cdn` dengan kontrak 8 fungsi publik sehingga tidak ada lagi `match spec.provider` di luar `game-cdn`. `game-downloader` menggeneralisasi `kuro_worker` menjadi `direct_file_worker` (mendukung header kustom + byte-range `source_offset` untuk `PatcherPak` NTE) dan menambah `split_zip_worker` berbasis `MultiVolumeReader` (`Read + Seek`) untuk ekstraksi streaming Endfield. Pekerjaan dibagi dalam 4 milestone bertahap agar tiap tahap terverifikasi bersih.

**Tech Stack:** Rust 2024 Workspace, `reqwest` (`rustls-tls`), `tokio`, `serde`/`serde_json`, `md-5`, `flate2`, `zstd`, `zip` (fitur `deflate`), `aes`, `cbc`, `quick-xml`, `base64`.

**Spec:** [2026-11-30-unified-cdn-and-four-new-games-design.md](file:///home/budicuy/Dokumen/PROJEK/dolphin-launcher/docs/superpowers/specs/2026-11-30-unified-cdn-and-four-new-games-design.md)

## Global Constraints

- Rust Edition 2024, kompatibel penuh dengan workspace `dolphin-launcher` (`cargo test --workspace` dan `cargo clippy --workspace --all-targets` wajib lulus dengan 0 warning).
- Crate eksternal tambahan dibatasi hanya `zip` (`default-features = false, features = ["deflate"]`), `aes`, `cbc`, `quick-xml`, dan `base64`.
- Nol regresi pada 4 game existing (`genshin`, `hsr`, `zzz`, `wuwa`) untuk preflight, download, `.hxpart` resume, optional pack, verify/repair, import, dan launch.
- Seluruh unit/integration test CDN dan downloader wajib berjalan offline memakai mock HTTP server lokal (`tokio::net::TcpListener`).
- Tidak mengubah skema `config.json` user secara breaking; field baru pada `.dolphin-manifest.json` (`file_sizes`) dan `PersistedDownloadState` (`temp_dirs`) wajib `#[serde(default)]`.
- `CHANGELOG.md` mengikuti *Keep a Changelog 1.1.0* dan wajib lolos aturan `no-ai-slop`.

## Review Focus

1. **ZIP symlink & path traversal (`../`, `\`) pada `SplitZipArchive`:** Entry ZIP bertipe symlink (`S_IFLNK`) atau path berbahaya wajib ditolak sebelum menulis file apa pun, sementara separator `\` dinormalisasi aman ke `/` (diuji di Task 5).
2. **Loop redirect tak terbatas pada `config.xml` NTE:** Siklus `ResConfig.branchName` (`A -> B -> A`) wajib berhenti setelah maksimal 3 hop dengan `BackendError::Validation` (diuji di Task 6).
3. **CDN mengabaikan header `Range` (mengembalikan `200 OK`) saat `source_offset: Some(_)`:** `direct_file_worker` wajib menolak `200 OK` untuk entri slice `PatcherPak` dan beralih ke CDN cadangan agar tidak menulis byte salah dari offset 0 (diuji di Task 7).
4. **Endfield `VerifyCoreOnly` pada folder import tanpa `.dolphin-manifest.json`:** Tidak boleh memicu re-download 66.7 GB; cukup validasi `Endfield.exe` ada dan tidak kosong (diuji di Task 5).
5. **Kuro PGR tanpa `branch` (`extra_id`) dan leading `/` pada `dest`:** `kuro.rs` dilarang diam-diam memakai fallback token WuWa `50004_...`, dan wajib memangkas leading `/` secara aman sebelum `validate_safe_relative_path` sambil tetap menolak `..` (diuji di Task 1).

---

## Milestone 1 — Unified `crates/game-cdn`, `direct_file_worker`, + HI3 & PGR

### Task 1: Fondasi Domain, Storage, Manifest Schema, & Crate `crates/game-cdn` (Sophon + Kuro)

**Files:**
- Modify: `Cargo.toml` (tambah `crates/game-cdn` ke `members` & deps workspace: `dolphin-game-cdn`, `zip`, `aes`, `cbc`, `quick-xml`, `base64`; belum hapus `cdn-kuro`/`cdn-sophon` hingga Task 2 agar build antar-task tetap bersih)
- Modify: `crates/domain/src/library.rs:219-225`
- Modify: `crates/storage/src/managed_manifest.rs:10-20`
- Modify: `crates/game-manifest/src/lib.rs:54-148`
- Create: `crates/game-cdn/Cargo.toml`
- Create: `crates/game-cdn/src/lib.rs`
- Create: `crates/game-cdn/src/http.rs`
- Create: `crates/game-cdn/src/sophon.rs`
- Create: `crates/game-cdn/src/kuro.rs`
- Create: `crates/game-cdn/tests/sophon_resolver.rs`
- Create: `crates/game-cdn/tests/kuro_resolver.rs`

**Interfaces:**
- Consumes: `dolphin_domain::{BackendError, GameManifestSpec, ManifestProviderKind, MediaAssetInfo, OptionalPackageInfo}`, `dolphin_storage::validate_safe_relative_path`.
- Produces:
  - `ManifestProviderKind::{HoyoverseSophon, KuroCdn, GryphlineCdn, PerfectWorldCdn}` di `dolphin-domain`.
  - `DolphinManagedManifest.file_sizes: HashMap<String, u64>` (`#[serde(default, skip_serializing_if = "HashMap::is_empty")]`) di `dolphin-storage`.
  - `LocalManifestFile.fallback_endpoint: Option<String>` dan parser provider `"gryphline"|"gryphline_cdn"`, `"perfectworld"|"perfect_world"|"pw_sdk"` di `dolphin-game-manifest`.
  - Kontrak publik `dolphin-game-cdn` (8 fungsi + tipe):
    - `UnifiedPreflightMetadata { latest_version, download_size_bytes, required_disk_bytes, optional_packages }`
    - `DirectFileEntry { dest, url_rel_path, source_offset: Option<u64>, md5, size }`
    - `DirectFileRelease { version, cdn_base_urls, total_size_bytes, headers: Vec<(String, String)>, files: Vec<DirectFileEntry> }`
    - `SplitZipPart { filename, url, md5, size }`
    - `SplitZipRelease { version, download_size_bytes, unpacked_size_bytes, required_disk_bytes, parts: Vec<SplitZipPart> }`
    - `UnifiedResolvedRelease::{Sophon(SophonResolvedRelease), DirectFiles(DirectFileRelease), SplitZip(SplitZipRelease)}`
    - `pub async fn resolve_preflight(http: &reqwest::Client, spec: &GameManifestSpec) -> Result<UnifiedPreflightMetadata, BackendError>`
    - `pub async fn resolve_release(http: &reqwest::Client, spec: &GameManifestSpec, selected_components: &[String]) -> Result<UnifiedResolvedRelease, BackendError>`
    - `pub async fn resolve_pack_only(http: &reqwest::Client, spec: &GameManifestSpec, pack_id: &str) -> Result<UnifiedResolvedRelease, BackendError>`
    - `pub async fn resolve_latest_version(http: &reqwest::Client, spec: &GameManifestSpec) -> Result<String, BackendError>`
    - `pub async fn fetch_latest_patch_date(http: &reqwest::Client, spec: &GameManifestSpec) -> Result<Option<String>, BackendError>`
    - `pub async fn resolve_media(http: &reqwest::Client, spec: &GameManifestSpec) -> Result<MediaAssetInfo, BackendError>`
    - `pub fn detect_local_version(spec: Option<&GameManifestSpec>, install_dir: &Path) -> Option<String>`
    - `pub fn write_local_version(spec: &GameManifestSpec, install_dir: &Path, version: &str) -> Result<(), BackendError>`

- [ ] **Step 1: Tulis failing tests**
  - Di `crates/storage/src/managed_manifest.rs`: uji round-trip `file_sizes` dan backward-compatibility JSON lama tanpa `file_sizes`.
  - Di `crates/game-manifest/src/lib.rs`: uji parsing `provider: "gryphline"` dan `provider: "perfectworld"` + `fallback_endpoint` → `secondary_endpoint_url`.
  - Di `crates/game-cdn/tests/sophon_resolver.rs`: pindahkan tes dari `crates/cdn-sophon/tests/sophon_resolver.rs` + tambah tes `test_sophon_dedups_overlapping_minimal_components_and_handles_missing_audio` (mensimulasikan HI3 `["game", "asb"]` tanpa voice pack dan 1 path tumpang-tindih).
  - Di `crates/game-cdn/tests/kuro_resolver.rs`: pindahkan tes dari `crates/cdn-kuro/tests/kuro_resolver.rs` + tambah tes `test_kuro_single_index_normalizes_leading_slash_and_rejects_missing_media_token` (Review Focus #5: `dest: "/PGR.exe"` → `"PGR.exe"`, `dest: "../evil"` ditolak, dan `media_api` tanpa `extra_id` tidak memakai token WuWa `50004_...`).

- [ ] **Step 2: Jalankan test untuk verifikasi gagal**
  - Run: `cargo test -p dolphin-storage -p dolphin-game-manifest`
  - Expected: FAIL karena field/variant baru belum ada.

- [ ] **Step 3: Implementasi perubahan di `domain`, `storage`, `game-manifest`, dan `crates/game-cdn`**
  - Perluas `ManifestProviderKind`, `DolphinManagedManifest`, dan `LocalManifestFile`.
  - Buat `crates/game-cdn/src/http.rs` (retry eksponensial 3x dengan dukungan custom headers & gzip decode).
  - Pindahkan logika `cdn-sophon` → `crates/game-cdn/src/sophon.rs` dengan deduplikasi `relative_path` di `resolve_sophon_release`.
  - Pindahkan logika `cdn-kuro` → `crates/game-cdn/src/kuro.rs` dengan output `DirectFileRelease` (`url_rel_path` digabung dari `resourcesBasePath` + `dest.trim_start_matches('/')`, `source_offset: None`), normalisasi leading `/` aman sebelum `validate_safe_relative_path`, dan hapus fallback hardcoded token WuWa di `fetch_kuro_media`.
  - Implementasikan 8 fungsi dispatch di `crates/game-cdn/src/lib.rs` (untuk `GryphlineCdn` & `PerfectWorldCdn` sementara kembalikan `BackendError::Validation("provider not yet wired")` hingga Task 4 & Task 6).

- [ ] **Step 4: Jalankan test & clippy untuk verifikasi lulus**
  - Run: `cargo test -p dolphin-domain -p dolphin-storage -p dolphin-game-manifest -p dolphin-game-cdn && cargo clippy -p dolphin-game-cdn --all-targets -- -D warnings`
  - Expected: Semua test PASS, 0 clippy warnings.

- [ ] **Step 5: Commit**
  - `git commit -m "feat(game-cdn): unify sophon and kuro resolvers into dolphin-game-cdn"`

---

### Task 2: Migrasi Konsumen (`game-downloader`, `media-cache`, `game-import`, `backend-linux`) & Hapus Crate CDN Lama

**Files:**
- Modify: `Cargo.toml` (hapus `crates/cdn-kuro` & `crates/cdn-sophon` dari `members` dan `workspace.dependencies`)
- Delete: `crates/cdn-kuro/` dan `crates/cdn-sophon/`
- Modify: `crates/game-downloader/Cargo.toml`
- Create: `crates/game-downloader/src/direct_file_worker.rs` (generalisasi dari `kuro_worker.rs`)
- Delete: `crates/game-downloader/src/kuro_worker.rs`
- Modify: `crates/game-downloader/src/lib.rs` (`DownloadPlan::{Sophon, DirectFiles, SplitZip}`, `PersistedDownloadState.temp_dirs: Vec<PathBuf>` dengan `#[serde(default)]`, `cleanup_on_cancel` menghapus `temp_dirs`)
- Modify: `crates/game-downloader/src/sophon_worker.rs` (ganti import ke `dolphin_game_cdn`)
- Modify: `crates/game-downloader/tests/game_downloader.rs` (migrasi `KuroResolvedRelease` → `DirectFileRelease`)
- Modify: `crates/media-cache/Cargo.toml`, `crates/media-cache/src/lib.rs:1-150` (ganti `match spec.provider` ke `dolphin_game_cdn::resolve_media`)
- Modify: `crates/game-import/Cargo.toml`, `crates/game-import/src/lib.rs:1-55,199-216` (ganti ke `dolphin_game_cdn::detect_local_version`, tambah fallback `NTEGlobalGame.exe` untuk `nte`)
- Modify: `crates/backend-linux/Cargo.toml`, `crates/backend-linux/src/lib.rs:1-15`, `crates/backend-linux/src/ops/download_ops.rs:215-260,425-475,590-606,730-825`

**Interfaces:**
- Consumes: 8 fungsi publik & tipe `dolphin-game-cdn` dari Task 1.
- Produces:
  - `DownloadPlan::from_unified(release: UnifiedResolvedRelease) -> DownloadPlan` di `dolphin-game-downloader`.
  - `direct_file_worker::process_direct_file` mendukung `release.headers` dan `file_plan.source_offset: Option<u64>` (ketika `Some(offset)`: kirim `Range: bytes={offset + existing}-{offset + size - 1}`, tolak status != `206 Partial Content`, dan baca tepat `size - existing` byte).
  - `PersistedDownloadState.temp_dirs: Vec<PathBuf>` dibersihkan saat `cleanup_on_cancel`.

- [ ] **Step 1: Tulis failing tests**
  - Di `crates/game-downloader/src/lib.rs` (unit test): uji `cleanup_on_cancel` menghapus direktori terdaftar di `state.temp_dirs`.
  - Di `crates/game-import/src/lib.rs` (unit test): uji `resolve_existing_install` untuk `nte` mendeteksi `Client/WindowsNoEditor/HT/Binaries/Win64/HTGame.exe` dan fallback `NTEGlobalGame.exe`.

- [ ] **Step 2: Implementasi migrasi di 4 crate konsumen & hapus `crates/cdn-kuro` + `crates/cdn-sophon`**
  - Ubah `kuro_worker.rs` → `direct_file_worker.rs` dengan dukungan `headers` & `source_offset` (`206 Partial Content` wajib saat `source_offset.is_some()`).
  - Update `media-cache`, `game-import`, dan `backend-linux` memakai `dolphin_game_cdn` (hilangkan seluruh `match spec.provider` di ketiga crate).
  - Hapus direktori `crates/cdn-kuro` & `crates/cdn-sophon` serta referensinya dari `Cargo.toml` root.

- [ ] **Step 3: Verifikasi seluruh workspace kompilasi dan test lulus**
  - Run: `cargo test -p dolphin-game-downloader -p dolphin-media-cache -p dolphin-game-import -p dolphin-backend-linux && cargo clippy --workspace --all-targets -- -D warnings`
  - Expected: PASS tanpa error/warning.

- [ ] **Step 4: Commit**
  - `git commit -m "refactor: migrate consumers to dolphin-game-cdn and generalize direct_file_worker"`

---

### Task 3: Integrasi Game Baru Milestone 1 — Honkai Impact 3rd (`hi3`) & Punishing: Gray Raven (`pgr`)

**Files:**
- Create: `manifests/hi3.json`
- Create: `manifests/pgr.json`
- Create: `assets/game_icons/hi3.png` (diunduh dari URL ikon resmi HoYoverse, di-verify format PNG valid)
- Create: `assets/game_icons/pgr.png` (diunduh dari URL ikon PGR, di-verify format PNG valid)
- Modify: `crates/domain/src/catalog.rs` (tambah seed `hi3` & `pgr`)
- Modify: `crates/domain/tests/domain_models.rs` (perbarui assertion jumlah seed 4 → 6)
- Modify: `crates/game-manifest/src/lib.rs` (tambah `hi3.json` & `pgr.json` ke `EMBEDDED_GAME_FILES`, cek semua ID di `test_builtin_manifests_include_overview_metadata`)
- Modify: `crates/game-manifest/tests/game_manifest.rs` (perbarui jumlah manifest 4 → 6 + assert `hi3` & `pgr`)
- Modify: `crates/backend-linux/src/state.rs:170-188` (ubah loop hardcoded 4 game menjadi iterasi semua manifest di `reg.all()`)
- Modify: `crates/backend-linux/tests/linux_backend_e2e.rs:105` (perbarui 4 → 6)
- Modify: `crates/wine-prefix/src/lib.rs:278-302` (tambah subpath AppData `"hi3"` dan `"pgr"`)
- Modify: `crates/user-profile/src/lib.rs:13-18,470` (tambah `hi3.png`, `pgr.png` ke `PRESET_AVATAR_PATHS` & update test)
- Modify: `ui/tests/store_and_assets.rs:37-42` (tambah cek embed `hi3.png` & `pgr.png`)

**Interfaces:**
- Consumes: `dolphin-game-cdn` (`sophon` & `kuro` resolvers) dari Task 1–2.
- Produces: Dukungan penuh end-to-end untuk `hi3` & `pgr` di katalog, manifest, ikon, prefix, dan avatar.

- [ ] **Step 1: Siapkan aset ikon PNG (`hi3.png`, `pgr.png`) & manifest JSON (`manifests/hi3.json`, `manifests/pgr.json`)**
  - Nilai wajib dari spec:
    - `hi3`: `provider: "sophon"`, `app_id: "5TIVvvcwtM"`, `launcher_id: "VYTpXlbWo8"`, `executable: "BH3.exe"`, `minimal_components: ["game", "asb"]`, `version_file: "config.ini"`, `version: "9.1.0"`, `overview` lengkap.
    - `pgr`: `provider: "kuro"`, `app_id: "G143"`, `branch: "50015_LWdk9D2Ep9mpJmqBZZkcPBU2YNraEWBQ"`, `executable: "PGR.exe"`, `endpoint: "https://prod-alicdn-gamestarter.kurogame.com/launcher/game/G143/50015_LWdk9D2Ep9mpJmqBZZkcPBU2YNraEWBQ/index.json"`, `media_api: "https://prod-alicdn-gamestarter.kurogame.com/launcher/launcher/50015_LWdk9D2Ep9mpJmqBZZkcPBU2YNraEWBQ/G143/index.json"`, `version: "4.9.0"`, `packs: []`, `overview` lengkap.

- [ ] **Step 2: Perbarui katalog, manifest registry, wine-prefix, user-profile, dan semua tes**
  - Pastikan `crates/backend-linux/src/state.rs` iterasi dinamis `for spec in reg.all()`.
  - Tambahkan subpath AppData di `crates/wine-prefix/src/lib.rs`:
    - `"hi3"`: `&["AppData/LocalLow/miHoYo/Honkai Impact 3rd", "AppData/Local/Temp/miHoYo/Honkai Impact 3rd"]`
    - `"pgr"`: `&["AppData/LocalLow/KuroGame/Punishing Gray Raven", "AppData/Local/Temp/KuroGame/Punishing Gray Raven"]`

- [ ] **Step 3: Verifikasi Milestone 1 penuh**
  - Run: `cargo test --workspace`
  - Expected: Seluruh test workspace PASS (6 game aktif).

- [ ] **Step 4: Commit**
  - `git commit -m "feat: add Honkai Impact 3rd (hi3) and Punishing: Gray Raven (pgr)"`

---

## Milestone 2 — Provider `gryphline`, `split_zip_worker`, & Arknights: Endfield (`endfield`)

### Task 4: Provider `gryphline` di `crates/game-cdn`

**Files:**
- Create: `crates/game-cdn/src/gryphline.rs`
- Modify: `crates/game-cdn/src/lib.rs` (wire cabang `ManifestProviderKind::GryphlineCdn`)
- Create: `crates/game-cdn/tests/gryphline_resolver.rs`

**Interfaces:**
- Consumes: `crates/game-cdn/src/http.rs`, `SplitZipRelease`, `SplitZipPart`, `UnifiedPreflightMetadata`.
- Produces: `gryphline::{resolve_gryphline_preflight, resolve_gryphline_release, resolve_gryphline_latest_version, fetch_gryphline_media}`.

- [ ] **Step 1: Tulis failing tests di `crates/game-cdn/tests/gryphline_resolver.rs`**
  - `test_gryphline_parses_string_and_integer_sizes_and_computes_peak_disk`: mock `get_latest` dengan `total_size: "139623810121"` dan 2 part (`"1073741824"`, `"500000000"`) → verifikasi `download_size_bytes == 1573741824`, `required_disk_bytes == 139623810121`, `unpacked_size_bytes == 139623810121 - 1573741824`.
  - `test_gryphline_media_calls_batch_proxy_before_static_fallback`: mock `POST /batch_proxy` mengembalikan `main_bg_image.url` meskipun `spec.media_image_url` terisi → hasil wajib memakai URL dari `batch_proxy`; ketika `batch_proxy` HTTP 500 → fallback ke `spec.media_image_url`.

- [ ] **Step 2: Jalankan test untuk verifikasi gagal**
  - Run: `cargo test -p dolphin-game-cdn --test gryphline_resolver`
  - Expected: FAIL.

- [ ] **Step 3: Implementasi `crates/game-cdn/src/gryphline.rs` dan wire di `lib.rs`**
  - Deserializer custom `deserialize_u64_from_str_or_int`.
  - `fetch_gryphline_media`: kirim `POST` ke `spec.media_endpoint_url` dengan `User-Agent` desktop dan body `get_main_bg_image` memakai `spec.global_app_id`; fallback ke `spec.media_image_url` hanya jika API gagal atau kosong.
  - `resolve_pack_only` untuk `GryphlineCdn` mengembalikan `BackendError::Validation`.

- [ ] **Step 4: Jalankan test & clippy**
  - Run: `cargo test -p dolphin-game-cdn && cargo clippy -p dolphin-game-cdn --all-targets -- -D warnings`
  - Expected: PASS.

- [ ] **Step 5: Commit**
  - `git commit -m "feat(game-cdn): add Gryphline provider for Arknights: Endfield"`

---

### Task 5: Worker `SplitZipArchive` (`MultiVolumeReader`) & Integrasi Endfield (`endfield`)

**Files:**
- Create: `crates/game-downloader/src/split_zip_worker.rs`
- Modify: `crates/game-downloader/Cargo.toml` (tambah `zip = { workspace = true }`)
- Modify: `crates/game-downloader/src/lib.rs` (wire `DownloadPlan::SplitZip`, simpan `file_sizes` ke `DolphinManagedManifest`)
- Create: `crates/game-downloader/tests/split_zip_worker.rs`
- Create: `manifests/endfield.json`
- Create: `assets/game_icons/endfield.png`
- Modify: `crates/domain/src/catalog.rs`, `crates/domain/tests/domain_models.rs` (6 → 7)
- Modify: `crates/game-manifest/src/lib.rs`, `crates/game-manifest/tests/game_manifest.rs` (6 → 7, hapus assertion lama `endfield is import-only`)
- Modify: `crates/backend-linux/tests/linux_backend_e2e.rs` (6 → 7)
- Modify: `crates/user-profile/src/lib.rs` (tambah `endfield.png` ke preset avatar)
- Modify: `ui/tests/store_and_assets.rs` (tambah cek `endfield.png`)

**Interfaces:**
- Consumes: `SplitZipRelease`, `SplitZipPart` dari `dolphin-game-cdn`; `DolphinManagedManifest.file_sizes` dari `dolphin-storage`.
- Produces: `split_zip_worker::{MultiVolumeReader, run_split_zip_job}` di `dolphin-game-downloader` + dukungan penuh `endfield`.

- [ ] **Step 1: Tulis failing tests di `crates/game-downloader/tests/split_zip_worker.rs`**
  - `test_split_zip_downloads_extracts_streaming_records_sizes_and_cleans_staging`: buat arsip ZIP asli dalam memory yang dipecah menjadi 3 part `.zip.001..003`, sajikan via mock HTTP server → verifikasi file terekstrak cocok byte-per-byte, `.dolphin-manifest.json` mencatat `managed_files` & `file_sizes`, dan `.dolphin-splitzip/` terhapus setelah selesai.
  - `test_split_zip_rejects_symlink_and_path_traversal_entries` (Review Focus #1): ZIP berisi entry `../escape.txt` dan entry symlink (`unix_mode = 0o120777`) → wajib gagal dengan `BackendError::Validation` tanpa menulis file di luar `install_dir`, sementara entry `Sub\Nested.bin` dinormalisasi ke `Sub/Nested.bin`.
  - `test_split_zip_cancel_removes_staging_dir`: batalkan job di tengah download → verifikasi `.dolphin-splitzip/` terhapus.
  - `test_split_zip_verify_core_only_skips_redownload_on_unmanaged_import` (Review Focus #4): folder memiliki `Endfield.exe` non-kosong tanpa `.dolphin-manifest.json`, jalankan `VerifyCoreOnly` → lulus tanpa melakukan HTTP GET ke part server.
  - `test_split_zip_verify_detects_size_mismatch_and_repairs`: rusak ukuran salah satu file di `file_sizes` → `VerifyRepair` mengunduh ulang dan memulihkan ukuran & isi yang benar.

- [ ] **Step 2: Jalankan test untuk verifikasi gagal**
  - Run: `cargo test -p dolphin-game-downloader --test split_zip_worker`
  - Expected: FAIL.

- [ ] **Step 3: Implementasi `split_zip_worker.rs` + integrasi `endfield`**
  - Implementasi `MultiVolumeReader` (`Read + Seek` atas daftar `File` + cumulative offsets tanpa konkatenasi file).
  - Tahap 1: unduh part `.zip.001..NNN` ke `<install_dir>/.dolphin-splitzip/` memakai `worker_pool`, `rate_limiter`, `.hxpart` resume, dan MD5 check; daftarkan staging dir di `state.temp_dirs`.
  - Tahap 2: `spawn_blocking` membuka `zip::ZipArchive::new(MultiVolumeReader::open(...))`, cek `ctrl.is_paused()/is_cancelled()`, tolak symlink (`mode & 0o170000 == 0o120000`), normalisasi `\` → `/` + `validate_safe_relative_path`, catat `file_sizes`, update `ProgressTracker` 2 tahap (`download_size_bytes + unpacked_size_bytes`), hapus `.dolphin-splitzip/`.
  - Tambahkan `manifests/endfield.json`, `assets/game_icons/endfield.png`, catalog seed, preset avatar, dan update tes ke 7 game.

- [ ] **Step 4: Verifikasi Milestone 2 penuh**
  - Run: `cargo test --workspace && cargo clippy --workspace --all-targets -- -D warnings`
  - Expected: PASS, 0 warnings.

- [ ] **Step 5: Commit**
  - `git commit -m "feat: add split-zip streaming worker and Arknights: Endfield (endfield)"`

---

## Milestone 3 — Provider `perfectworld` & Neverness to Everness (`nte`)

### Task 6: Codec `PatcherXML0` & Provider `perfectworld` di `crates/game-cdn`

**Files:**
- Create: `crates/game-cdn/src/patcher_xml0.rs`
- Create: `crates/game-cdn/src/perfectworld.rs`
- Modify: `crates/game-cdn/src/lib.rs` (wire cabang `ManifestProviderKind::PerfectWorldCdn`)
- Create: `crates/game-cdn/tests/perfectworld_resolver.rs`

**Interfaces:**
- Consumes: `crates/game-cdn/src/http.rs`, `DirectFileRelease`, `DirectFileEntry`, `UnifiedPreflightMetadata`.
- Produces:
  - `patcher_xml0::decrypt_patcher_xml0(raw: &[u8], app_id: &str) -> Result<Vec<u8>, BackendError>`
  - `perfectworld::{resolve_perfectworld_preflight, resolve_perfectworld_release, resolve_perfectworld_latest_version, fetch_perfectworld_media}`

- [ ] **Step 1: Tulis failing tests di `crates/game-cdn/tests/perfectworld_resolver.rs`**
  - `test_patcher_xml0_decrypts_valid_payload_and_rejects_bad_magic_or_length`: enkripsi XML dengan `AES-128-CBC` (key `b"3000001@Patcher0"`, IV `b"PatcherSDK000000"`, PKCS7 + zlib + header `"PatcherXML0\0"` + u32 LE length) → verifikasi round-trip identik dan penolakan magic/length rusak.
  - `test_perfectworld_follows_branch_redirect_parses_res_paks_and_base_version`: mock `PC_140/Version/Windows/config.xml` dengan `<ResConfig>` base64 `{"branchName":"PC_150"}` → mock `PC_150/Version/Windows/config.xml` (`<ResVersion>1.5.5</ResVersion>`) → mock `ResList.bin.zip` berisi `<Res>`, `<Package><Pak><Entry offset="5694" size="2054" .../>`, dan `<BaseVersion><ResList>` → verifikasi:
    - Semua request mengirim `Referer: https://nte.perfectworld.com/`.
    - `<Res>` menghasilkan `source_offset: None` dan `url_rel_path: "PC_150/Res/{md5[0]}/{md5}.{size}"`.
    - `<Pak><Entry>` menghasilkan `source_offset: Some(5694)`, `size: 2054`, `url_rel_path: "PC_150/Res/{pak_md5[0]}/{pak_md5}.{pak_size}"`.
    - `headers` di `DirectFileRelease` berisi `("Referer", "https://nte.perfectworld.com/")`.
  - `test_perfectworld_aborts_branch_redirect_cycle_after_three_hops` (Review Focus #2): `PC_A -> PC_B -> PC_A` wajib gagal dengan `BackendError::Validation`.
  - `test_perfectworld_falls_back_to_secondary_cdn_on_primary_failure`: primary CDN mati/HTTP 502 → fallback ke `secondary_endpoint_url` sukses.

- [ ] **Step 2: Jalankan test untuk verifikasi gagal**
  - Run: `cargo test -p dolphin-game-cdn --test perfectworld_resolver`
  - Expected: FAIL.

- [ ] **Step 3: Implementasi `patcher_xml0.rs` dan `perfectworld.rs` + wire di `lib.rs`**
  - `patcher_xml0.rs`: `pad16("{app_id}@Patcher", b'0')`, `pad16("PatcherSDK", b'0')`, `cbc::Decryptor::<aes::Aes128>::new_from_slices`, PKCS7 unpad, `flate2::read::ZlibDecoder`, validasi panjang hasil == `expected_decompressed_size`.
  - `perfectworld.rs`: parse `config.xml` pakai `quick-xml`, decode `<ResConfig>` base64 JSON, ikuti `branchName` maks 3 hop, ekstrak `"ResList.bin"` dari `ResList.bin.zip` via `zip`, parse `<Res>`, `<Package><Pak><Entry>`, dan `<BaseVersion><ResList>` dengan `quick-xml`, lowercase semua `md5`, normalisasi `\` → `/` + `validate_safe_relative_path`.

- [ ] **Step 4: Jalankan test & clippy**
  - Run: `cargo test -p dolphin-game-cdn && cargo clippy -p dolphin-game-cdn --all-targets -- -D warnings`
  - Expected: PASS.

- [ ] **Step 5: Commit**
  - `git commit -m "feat(game-cdn): add Perfect World PatcherXML0 codec and NTE provider"`

---

### Task 7: DirectFiles Range/Header Tests, NTE Launch Args, & Integrasi NTE (`nte`)

**Files:**
- Create: `crates/game-downloader/tests/direct_file_range.rs`
- Modify: `crates/backend-linux/src/ops/launch_ops.rs` (perluas `apply_dynamic_game_launch_args` menerima `executable_path: &str` untuk injeksi argumen `nte` pada `HTGame.exe`)
- Create: `manifests/nte.json`
- Create: `assets/game_icons/nte.png`
- Modify: `crates/domain/src/catalog.rs`, `crates/domain/tests/domain_models.rs` (7 → 8)
- Modify: `crates/game-manifest/src/lib.rs`, `crates/game-manifest/tests/game_manifest.rs` (7 → 8)
- Modify: `crates/backend-linux/tests/linux_backend_e2e.rs` (7 → 8)
- Modify: `crates/wine-prefix/src/lib.rs:278-302` (tambah subpath AppData `"nte"`)
- Modify: `crates/user-profile/src/lib.rs` (tambah `nte.png` ke preset avatar, 7 → 8)
- Modify: `ui/tests/store_and_assets.rs` (verifikasi 8 ikon ter-embed)

**Interfaces:**
- Consumes: `DirectFileRelease` + `source_offset` + `headers` dari Task 1–2; `perfectworld` provider dari Task 6.
- Produces: Dukungan penuh end-to-end 8 game global termasuk `nte` dengan injeksi launch args aman dan verifikasi HTTP `Range` slice.

- [ ] **Step 1: Tulis failing tests**
  - Di `crates/game-downloader/tests/direct_file_range.rs`:
    - `test_direct_file_sends_custom_headers_and_downloads_pak_byte_range`: mock HTTP server wajib menolak request tanpa `Referer: https://nte.perfectworld.com/` (403) dan melayani `Range: bytes=100-163` dengan `206 Partial Content` → verifikasi file terekstrak cocok 64 byte + MD5.
    - `test_direct_file_rejects_200_ok_for_source_offset_and_falls_back_to_next_cdn` (Review Focus #3): CDN #1 membalas `200 OK` (abaikan `Range`) → worker beralih ke CDN #2 yang membalas `206 Partial Content` dan sukses.
  - Di `crates/backend-linux/src/ops/launch_ops.rs` (unit tests):
    - `test_nte_launch_args_injected_for_htgame_preserves_custom_flags`: `args = ["-dx12"]` dengan `HTGame.exe` → berisi `-dx12`, `/Game/LoginAndCreate/Map/Updater/Updater_P`, `-SAVEWINPOS=1`.
    - `test_nte_launch_args_skipped_for_nteglobalgame_and_existing_map_override`: executable `NTEGlobalGame.exe` tidak diinjeksi; `args = ["/Game/CustomMap"]` hanya ditambah `-SAVEWINPOS=1`.

- [ ] **Step 2: Jalankan test untuk verifikasi gagal**
  - Run: `cargo test -p dolphin-backend-linux launch_ops`
  - Expected: FAIL.

- [ ] **Step 3: Implementasi `launch_ops.rs`, manifest & aset `nte`, serta update katalog/prefix/avatar/test ke 8 game**
  - Nilai wajib `manifests/nte.json`: `id: "nte"`, `provider: "perfectworld"`, `app_id: "3000001"`, `branch: "PC_140"`, `executable: "Client/WindowsNoEditor/HT/Binaries/Win64/HTGame.exe"`, `endpoint: "https://ntecdn1.perfectworld.com/clientRes"`, `fallback_endpoint: "https://ntecdn2.perfectworld.com/clientRes"`, `version: "1.5.5"`, `overview` lengkap.
  - Tambah subpath AppData `"nte"` di `crates/wine-prefix/src/lib.rs`: `&["AppData/Local/HT", "AppData/Local/Temp/HT"]`.

- [ ] **Step 4: Verifikasi Milestone 3 penuh**
  - Run: `cargo test --workspace && cargo clippy --workspace --all-targets -- -D warnings`
  - Expected: Seluruh workspace test PASS (8 game aktif), 0 warnings.

- [ ] **Step 5: Commit**
  - `git commit -m "feat: add Neverness to Everness (nte) launch args, manifest, and range tests"`

---

## Milestone 4 — `CHANGELOG.md` & Verifikasi Akhir

### Task 8: Tulis `CHANGELOG.md` Formal (*Keep a Changelog*, bebas AI slop)

**Files:**
- Create: `CHANGELOG.md` (root repositori `dolphin-launcher`)

**Interfaces:**
- Consumes: Riwayat commit dan daftar perubahan aktual Milestone 1–3 (`git log`, `git diff`).
- Produces: `CHANGELOG.md` mengikuti *Keep a Changelog 1.1.0* dalam Bahasa Inggris teknis yang lugas (konsisten dengan konvensi dokumentasi open-source repositori & `dolphin-proton`), lulus cek `no-ai-slop`.

- [ ] **Step 1: Susun `CHANGELOG.md`**
  - Struktur: Header *Keep a Changelog 1.1.0* + `[Unreleased]` dengan bagian `Added`, `Changed`, `Fixed`, `Removed`.
  - Catat faktual:
    - `Added`: dukungan 4 game global baru (`hi3`, `pgr`, `endfield`, `nte`), provider `gryphline` & `perfectworld` (`PatcherXML0` AES-128-CBC/zlib + `ResList.bin`), `split_zip_worker` (`MultiVolumeReader`), custom HTTP headers & `Range` byte-slice di `direct_file_worker`, `file_sizes` pada `.dolphin-manifest.json`, injeksi argumen launch `HTGame.exe` untuk NTE, ikon & preset avatar baru.
    - `Changed`: peleburan `cdn-sophon` dan `cdn-kuro` ke `crates/game-cdn` (8 fungsi publik terpadu), generalisasi `kuro_worker` → `direct_file_worker`, iterasi katalog dinamis, dedup aset Sophon lintas komponen minimal.
    - `Fixed`: penghapusan fallback token WuWa hardcoded pada resolver media Kuro, normalisasi aman leading `/` di Kuro `indexFile.json`, cleanup direktori staging `.dolphin-splitzip/` saat pembatalan.
    - `Removed`: crate terpisah `crates/cdn-sophon` dan `crates/cdn-kuro`.
  - Audit ketat `no-ai-slop`: nol kata terlarang (`seamless`, `robust`, `comprehensive`, `leverage`, `streamline`, `enhance`, `elevate`, dll.), nol kalimat pembuka basa-basi, nol em-dash sebagai penyangga, setiap poin padat dan langsung merujuk perilaku atau nama komponen nyata.

- [ ] **Step 2: Commit**
  - `git add CHANGELOG.md && git commit -m "docs: add Keep a Changelog CHANGELOG.md for unified game-cdn and 4 new games"`

---

## Verifikasi Akhir (Swarm Verifier `gemini-4-neon-high`)

Setelah Task 1–8 selesai:
- Jalankan 1 worker verifier via `swarm{action:"add", model:"gemini-4-neon-high"}` (read-only, dilarang mengedit file) untuk:
  1. Audit *spec compliance* + *code quality* terhadap spec, plan, dan `git diff` (termasuk audit `no-ai-slop` pada `CHANGELOG.md`).
  2. Menjalankan verifikasi segar penuh:
     - `cargo test --workspace`
     - `cargo clippy --workspace --all-targets -- -D warnings`
  3. Melaporkan bukti output nyata. Jika ada temuan `Critical`/`Important`/`spec ❌`, kembalikan ke implementer `gemini-4-hydrogen-low` lalu lakukan *scoped re-review* (maks 2 putaran).
