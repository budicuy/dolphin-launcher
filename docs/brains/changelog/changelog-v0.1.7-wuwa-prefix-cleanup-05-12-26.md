# Changelog v0.1.7 — Perbaikan Deteksi Prefix Wuthering Waves & Pembersihan Legacy `prefix_path`

- **Versi:** `v0.1.7` (BETA)
- **Tanggal:** 05-12-26
- **Tipe Perubahan:** INIT
- **Referensi Perencanaan:** `Tidak ada (Perbaikan Bug Terarah)`

## Ringkasan

Memperbaiki bug lokasi dan deteksi prefix Wuthering Waves pada Prefix Manager serta tombol buka folder data prefix dengan menambahkan jalur AppData aktual (`AppData/Roaming/KR_G153`), sekaligus menghapus seluruh field dan helper warisan `prefix_path` per-install dari era sebelum arsitektur single `SHARED` prefix.

## Detail Perubahan (Keep a Changelog)

### Fixed (Diperbaiki)
- Menambahkan `AppData/Roaming/KR_G153` sebagai jalur prioritas pertama pada `game_appdata_subpaths("wuwa")` di `crates/wine-prefix/src/lib.rs` sehingga Wuthering Waves terdeteksi di Prefix Manager, tombol buka data prefix langsung mengarah ke folder Kuro SDK/WebView, dan penghapusan data game di prefix ikut membersihkan `KR_G153`.
- Memperbaiki `list_prefixes_for_schema()` agar mendeteksi `used_by_install_ids` langsung dari keberadaan AppData game di prefix, bukan dari field warisan `inst.settings.prefix_path` yang sebelumnya tertimpa `""` saat Save Game Settings.

### Changed (Diubah)
- Refactor `has_game_appdata_in_prefix()` untuk menggunakan `prefix_user_dirs()` (mendukung semua direktori user Wine non-`Public`, bukan hardcode `steamuser`).
- Mengganti loop penghapusan manual di `delete_game_data_in_prefix_impl()` (`crates/backend-linux/src/ops/runner_prefix_ops.rs`) agar memanggil `dolphin_wine_prefix::remove_game_data_in_prefix()` secara langsung.
- Memperbarui test di `crates/wine-prefix/tests/prefix_ops.rs` dan `crates/storage/tests/storage_ops.rs` untuk mencakup deteksi/penghapusan `AppData/Roaming/KR_G153` dan kompatibilitas deserialisasi `config.json` lama.

### Removed (Dihapus)
- Menghapus field warisan `prefix_path` dari `InstallSettings`, `InstallSettingPatch`, `PersistedInstallSettings`, `build_install_setting_patch`, `default_install_settings`, `actions.rs`, dan `library_ops.rs`.
- Menghapus deadcode warisan di `crates/wine-prefix/src/lib.rs`: `WinePrefixManager`, `generate_unique_prefix_path`, `validate_prefix_removal`, dan `canonical_or_normalized`.

## Lokasi Commit & File Berubah

- **Branch:** `fix/wuwa-prefix-cleanup`
- **Daftar Commit:**
  - `a864433` — `fix(wine-prefix): detect WuWa KR_G153 AppData and remove legacy per-install prefix_path`
- **File yang Berubah:**
  - `[M] crates/backend-linux/src/ops/library_ops.rs`
  - `[M] crates/backend-linux/src/ops/runner_prefix_ops.rs`
  - `[M] crates/domain/src/settings.rs`
  - `[M] crates/game-settings-ctrl/src/lib.rs`
  - `[M] crates/storage/src/store.rs`
  - `[M] crates/storage/tests/storage_ops.rs`
  - `[M] crates/wine-prefix/src/lib.rs`
  - `[M] crates/wine-prefix/tests/prefix_ops.rs`
  - `[M] ui/src/popups/game_settings/actions.rs`
  - `[M] ui/tests/common/mod.rs`

## Catatan Dampak & Regresi (Untuk systematic-debugging)

- **Area / Fitur Terdampak:** Prefix Manager (`list_prefixes_for_schema`, `delete_game_data_in_prefix_impl`), Game Settings (`save_settings`, tombol buka folder data prefix `resolve_game_prefix_data_path`), serialisasi/deserialisasi `config.json` (`PersistedInstallSettings`).
- **Verifikasi:**
  - `cargo clippy --workspace --all-targets -- -D warnings` — lulus (0 warning, 0 error).
  - `cargo test --workspace` — seluruh unit, integration, dan doc test lulus.
