# Changelog v0.6.2 — Badge `Up to Date` & Disable Tombol Update Dolphin Proton di Settings

- **Versi:** `v0.6.2` (BETA)
- **Tanggal:** 06-12-26
- **Tipe Perubahan:** PATCH
- **Referensi Perencanaan:** `Tidak ada (Jalur Cepat — 1 file)`

## Ringkasan

Memperbaiki tampilan dan perilaku tab **Settings → Dolphin Proton** agar status badge runtime yang sehat & sudah terbaru menampilkan **`Up to Date`** (menggantikan `Active`), serta menonaktifkan (`disabled`) tombol **Update** ketika versi Dolphin Proton sudah terbaru dan sehat (baik melalui klik mouse maupun navigasi keyboard/gamepad).

## Detail Perubahan (Keep a Changelog)

### Changed (Diubah)
- Mengubah teks badge status `ProtonHealth::Healthy` (tanpa update tersedia) di `ui/src/global_hud/settings_panel.rs` dari `"Active"` menjadi `"Up to Date"`.

### Fixed (Diperbaiki)
- Menambahkan helper `proton_update_disabled()` di `ui/src/global_hud/settings_panel.rs` (`installed && health == ProtonHealth::Healthy && !update_available`) dan memasang `.disabled(update_disabled)` pada tombol `gp_set_proton_update_btn` (beserta warna ikon `text_muted`).
- Menambahkan guard yang sama pada handler aktivasi keyboard/gamepad `SettingsRow::ProtonInstallOrUpdate` agar aksi update tidak terpicu saat versi sudah terbaru.

## Lokasi Commit & File Berubah

- **Branch:** `main`
- **Daftar Commit:**
  - `991da60` — fix(ui): rename healthy proton badge to Up to Date and disable Update button when up to date
- **File yang Berubah:**
  - `[M] ui/src/global_hud/settings_panel.rs`

## Catatan Dampak & Regresi (Untuk systematic-debugging)

- **Area / Fitur Terdampak:** Tab Settings → Dolphin Proton (mouse & gamepad/keyboard). Tombol tetap aktif saat runtime belum terpasang (`Install`), saat ada pembaruan (`update_available`), atau saat runtime rusak (`Corrupted`).
- **Verifikasi:**
  - `cargo test -p dolphin-ui` — seluruh unit & integration test lulus (0 failed).
  - `cargo clippy -p dolphin-ui --all-targets -- -D warnings` — lulus (0 warning).
