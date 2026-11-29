# Desain Refactor: Penyelarasan & Penguatan Tipe Data (*Data Type Hardening*)

Tanggal: 2026-11-27
Repo terdampak:
- `dolphin-launcher` (`/home/budicuy/Dokumen/PROJEK/dolphin-launcher`)
- `dolphin-proton` (`/home/budicuy/Dokumen/PROJEK/dolphin-proton`)

## 1. Tujuan

Membereskan seluruh temuan ketidaksesuaian tipe data dari hasil audit Swarm di `dolphin-launcher` dan `dolphin-proton` dengan jaminan **100% kompatibilitas mundur** terhadap `config.json`, `active-session.json`, `.state` download, dan `dolphin-native.json` yang sudah ada di disk.

---

## 2. Perubahan Prioritas Tinggi (Presisi & Keamanan Memori)

### 2.1 Hilangkan Kehilangan Presisi `u64 as f32` (> 16.7 MB)
Semua pembagian rasio byte `u64 / u64` wajib dilakukan dalam **`f64`** terlebih dahulu, di-`clamp(0.0, 1.0)`, lalu dikonversi ke `f32` hanya pada rasio akhir:
1. `crates/game-downloader/src/lib.rs` (`ProgressTracker`): `(downloaded as f64 / self.total_bytes as f64).clamp(0.0, 1.0) as f32`.
2. `components/src/charts.rs` (`ThroughputChartGeometry::compute`): hitung `net_ratio` dan `disk_ratio` lewat `f64` sebelum cast ke `f32`.
3. `ui/src/dynamic_island/panels/settings_panel/sections.rs`: hitung `progress` Proton lewat `f64` (selaras dengan perhitungan persentase tepat di bawahnya).
4. `ui/src/popups/download_wizard/view.rs`: hitung `used_ratio` dan `req_ratio` kapasitas disk lewat `f64` sebelum cast ke `f32`.

### 2.2 Proteksi Alokasi & Konversi Ukuran Aman
1. `crates/game-downloader/src/sophon_worker.rs`: ganti `Vec::with_capacity(resp.content_length().unwrap_or(0) as usize)` dengan helper `capped_prealloc_capacity(content_length: Option<u64>) -> usize` yang memakai `usize::try_from` dan membatasi prealokasi maksimal `MAX_PREALLOC_BYTES = 16 * 1024 * 1024` (16 MiB) agar header `Content-Length` korup/raksasa tidak pernah memicu OOM panic (chunk sah yang lebih besar tetap bisa tumbuh normal saat streaming).
2. `crates/cdn-sophon/src/lib.rs`: ganti `read_varint(data, idx)? as usize` pada `skip_field` dan `read_length_delimited` dengan `usize::try_from(...).map_err(|_| BackendError::Validation(...))`.
3. `crates/storage/src/fs_ops.rs`: ganti `content.len() as u64` dengan `u64::try_from(content.len()).unwrap_or(u64::MAX)`.

---

## 3. Perubahan Prioritas Menengah (*Typed Enums* & `PathBuf`)

### 3.1 Enum `WuwaQualityTier` (Menggantikan String + Sentinel `""`)
- Di `crates/domain/src/settings.rs`:
  ```rust
  #[derive(Debug, Clone, Copy, PartialEq, Eq)]
  pub enum WuwaQualityTier {
      Sd,
      Hd,
      Uhd,
  }
  ```
  dengan `ALL: [Self; 3]`, `as_str(&self) -> &'static str` (`"sd"`, `"hd"`, `"uhd"`), `label(&self) -> &'static str` (`"SD"`, `"HD"`, `"UHD"`), `from_str_lossy(raw: &str) -> Option<Self>`.
- `InstallSettings::wuwa_quality: Option<WuwaQualityTier>`.
- `InstallSettingPatch::wuwa_quality: Option<Option<WuwaQualityTier>>` (membedakan "tidak mengubah field" vs "mengosongkan / mengatur tier").
- `PersistedInstallSettings::wuwa_quality: String` tetap mempertahankan format JSON string (`""`, `"sd"`, `"hd"`, `"uhd"`) untuk kompatibilitas mundur 100%, dan langsung dikonversi ke `Option<WuwaQualityTier>` di `to_domain()` / dari `Option<WuwaQualityTier>` di `from_domain()`.
- `crates/game-settings-ctrl`, `crates/backend-linux`, dan `ui` memakai `Option<WuwaQualityTier>` secara konsisten tanpa duplikasi normalisasi string.

### 3.2 `PathBuf` untuk Path Filesystem Internal & Helper Versi
- `PersistedSessionInfo` (`crates/game-launcher/src/lib.rs`): ubah `wineprefix`, `proton_path`, `executable` dari `String` → `PathBuf` (serialisasi JSON tetap string identik).
- `PersistedDownloadState` (`crates/game-downloader/src/lib.rs`): ubah `install_dir: PathBuf` dan `created_files: Vec<PathBuf>` (serialisasi JSON tetap identik).
- `crates/domain`: tambah helper terpusat `pub fn is_version_synced(version: &str) -> bool` agar logika pengecekan sentinel `""` / `"imported"` / `"unknown"` tidak tersebar di `storage` dan `ui`.
- `dolphin-proton`:
  - `src/config.rs`: ubah `ProtonNativeManifest::runner_mode` dari `String` → enum `RunnerMode` (`#[serde(rename_all = "lowercase")] pub enum RunnerMode { Native }`), yang otomatis menolak mode invalid saat deserialisasi JSON.
  - `src/rules.rs`: ubah `EnsureFileRule::{if_exists_rel, create_rel}` dari `String` → `PathBuf`.
  - `src/doctor.rs`: ubah `find_host_lib(...)` mengembalikan `Option<PathBuf>`.

---

## 4. Perubahan Prioritas Rendah (*Right-Sized Fixed-Width Integers* & Konsistensi)

Semua perubahan di bawah ini **100% kompatibel** dengan file JSON lama di disk:
1. **`download_workers: u8`** (`1..=8`, default `6`) pada `PersistedGlobalSettings`, `GlobalSettings`, `GlobalSettingsPatch`, `launcher-settings`, `game-downloader/pool_and_limiter.rs`, `backend-linux`, dan `ui`.
2. **`schema_version: u8`** pada `ConfigFileSchema` (`crates/storage/src/store.rs`), `ProtonReleaseManifest` (`crates/backend-linux/src/ops/proton_ops.rs`), `ProtonNativeManifest` (`crates/game-launcher/src/lib.rs` dan `dolphin-proton/src/config.rs`).
3. **`sort_order: u16`** pada `PersistedInstall` (`crates/storage/src/store.rs`) dan `InstallCard` (`crates/domain/src/library.rs`) — integer fixed-width untuk JSON alih-alih `usize`.
4. **`unread_count: u16`** pada `NotificationState` (`crates/notifications/src/state.rs`), `SessionStore` (`crates/app-state/src/session.rs`), dan `ui/src/dynamic_island/mod.rs` (dibatasi `MAX_NOTIFICATION_HISTORY = 200`).
5. **Persentase `pct: u8` + `.round()`** di `crates/home-stage/src/overlays.rs`, `ui/src/dynamic_island/mod.rs`, `ui/src/dynamic_island/panels/settings_panel/sections.rs`, dan `ui/src/dynamic_island/panels/downloads_panel.rs` (memperbaiki bug truncation di `downloads_panel.rs`).
6. **`dolphin-proton` (`src/main.rs`, `src/doctor.rs`):**
   - `TARGET_NOFILE_SOFT: libc::rlim_t` dan `raise_nofile_limit(target_soft: libc::rlim_t) -> Option<libc::rlim_t>`.
   - Konversi exit code: `(code & 0xff) as u8` agar bit bawah exit code POSIX tidak terlumati menjadi `1`.
   - `MIN_GLIBC_VERSION: (u16, u16)` dan `parse_glibc_version -> Option<(u16, u16)>`.

---

## 5. Pengecualian Sengaja (*Out of Scope* agar Tidak Over-Churn)

1. **`NumberInput` (`components/src/text_input/number_input.rs`) tetap `f64`:** widget ini dipakai untuk input angka besar seperti `max_download_speed_kbps: u64` — mengubahnya ke `f32` justru akan menurunkan presisi.
2. **Nama field `max_download_speed_kbps: u64` tetap dipertahankan:** mencegah breaking change pada `config.json` pengguna yang sudah ada.
3. **Field form teks UI (`default_install_dir`, `executable_path`, `launch_args`, `env_vars`, `locale`) tetap `String`:** terikat langsung ke widget `TextInput`/`PathInput` GPUI; mengubah ke `Option<PathBuf>` hanya menambah konversi bolak-balik tanpa manfaat keamanan nyata.
4. **`InstallDetails::icon_url` tetap konsisten dengan `CatalogEntry::icon_url`:** menghindari churn besar lintas crate UI/test.

---

## 6. Rencana Verifikasi

1. Unit test baru & diperbarui untuk setiap perbaikan:
   - Presisi rasio `u64 -> f64 -> f32` untuk angka > 16.7 MB (mis. 50 GB download, 500 MB/s NVMe chart).
   - `capped_prealloc_capacity` menahan `Content-Length` raksasa (`u64::MAX` → `16 MiB`), dan varint overflow di `cdn-sophon` menghasilkan `BackendError::Validation`.
   - `WuwaQualityTier` parsing/serialization backward-compat (`""` → `None`, `"sd"`/`"hd"`/`"uhd"` → `Some(...)`).
   - `download_workers: u8`, `schema_version: u8`, `sort_order: u16`, `unread_count: u16`, `pct: u8` rounding, `RunnerMode::Native`, `PathBuf` round-trip JSON, dan exit code `(code & 0xff) as u8` di `dolphin-proton`.
2. Full clippy (`-D warnings`) + full test suite di kedua repo (`dolphin-launcher` & `dolphin-proton`), audit verifier `gemini-4-neon-high`, lalu build release + install lokal + commit lokal.
