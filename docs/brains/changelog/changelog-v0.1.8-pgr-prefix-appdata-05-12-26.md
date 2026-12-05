# Changelog v0.1.8 — Perbaikan Jalur AppData Prefix Punishing: Gray Raven (`pgr`)

- **Versi:** `v0.1.8` (BETA)
- **Tanggal:** 05-12-26
- **Tipe Perubahan:** PATCH
- **Referensi Perencanaan:** `Tidak ada (Systematic Debugging — Jalur A)`

## Ringkasan

Memperbaiki jalur deteksi dan pembersihan AppData prefix untuk Punishing: Gray Raven (`pgr`) agar cocok dengan metadata Unity resmi (`kurogame/PGR`) serta direktori Kuro SDK (`KR_G143`).

## Detail Perubahan (Keep a Changelog)

### Fixed (Diperbaiki)
- Memperbarui `game_appdata_subpaths("pgr")` di `crates/wine-prefix/src/lib.rs` dari `KuroGame/Punishing Gray Raven` menjadi `AppData/LocalLow/kurogame/PGR`, `AppData/Local/Temp/kurogame/PGR`, dan `AppData/Roaming/KR_G143`.
- Menambahkan tes regresi deteksi, resolusi folder buka prefix, dan penghapusan data prefix untuk `pgr` di `crates/wine-prefix/tests/prefix_ops.rs`.

## Lokasi Commit & File Berubah

- **Branch:** `main`
- **Daftar Commit:**
  - `56592b3` — fix(wine-prefix): fix PGR prefix AppData paths (kurogame/PGR and KR_G143)
- **File yang Berubah:**
  - `[M] crates/wine-prefix/src/lib.rs`
  - `[M] crates/wine-prefix/tests/prefix_ops.rs`

## Catatan Dampak & Regresi (Untuk systematic-debugging)

- **Area / Fitur Terdampak:** Prefix Manager (`list_prefixes_for_schema`, `remove_game_data_in_prefix`) dan tombol buka folder data prefix (`resolve_game_prefix_data_path`) untuk `pgr`.
- **Verifikasi:**
  - `cargo clippy -p dolphin-wine-prefix --all-targets -- -D warnings` — lulus (0 warning).
  - `cargo test -p dolphin-wine-prefix` — 5/5 lulus (RED sebelum fix → GREEN setelah fix).
