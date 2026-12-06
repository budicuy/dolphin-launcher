# Changelog v0.4.2 — Shared Action Buttons, Single Brand Accent `#F038E8`, & Tombol GitHub

- **Versi:** `v0.4.2` (BETA)
- **Tanggal:** 06-12-26
- **Tipe Perubahan:** PATCH
- **Referensi Perencanaan:** Tidak ada (Pengerjaan langsung di `.worktree/bugfix-and-optimization`)

## Ringkasan

Menyatukan komponen tombol **Play / Primary CTA**, **Check Update**, dan **Hide to Tray** antara Classic Mode dan Gamepad Mode ke modul shared `ui/src/shared_actions/`, memfokuskan palet accent ke warna tunggal logo `#F038E8` dengan tombol Play biru statis sambil menghapus setting & token zombie Accent Theme, serta menambahkan tombol ikon GitHub di kanan tombol Notifications.

## Detail Perubahan (Keep a Changelog)

### Added (Ditambahkan)
- Modul shared `ui/src/shared_actions/mod.rs` yang menyatukan `render_primary_action_button`, `render_check_update_button`, `render_hide_to_tray_button`, `CheckUpdateTracker`, `is_check_update_disabled`, `spawn_check_update`, dan `trigger_hide_to_tray` untuk Classic Mode & Gamepad Mode (termasuk feedback `"Up to Date"` 3-detik di kedua mode).
- Ikon vektor `assets/icons/github.svg` dan tombol `global-hud-github-chip` di sebelah kanan tombol Notifications pada `ui/src/global_hud/top_bar.rs` & `mod.rs` yang membuka `https://github.com/budicuy/dolphin-launcher` via `xdg-open`.

### Changed (Diubah)
- `RootPalette::ACCENT_PRIMARY` di `components/src/tokens.rs` diubah ke warna logo **`#F038E8`** (`hsla(0.841, 0.86, 0.58, 1.0)`).
- `map_button_tone(ButtonType::Launch)` di `crates/home-stage/src/overlays.rs` dan tombol `Install` di `ui/src/gamepad_mode/detail_view.rs` diubah menjadi **`ButtonTone::Blue`** (biru statis), sementara warna statis Download, Update, End Session, Hide to Tray, Pause, Resume, dan Queued tetap dipertahankan.
- `HomeOverlaysView`, `GamepadShell`, dan `detail_view.rs` dimigrasikan ke `ui/src/shared_actions/`.
- Tombol **Hide to Tray** kini bebas UI SFX di kedua mode.

### Removed (Dihapus)
- Setting **Accent Theme** (`SettingsRow::AccentTheme`, swatch warna, dan handler navigasinya) di `ui/src/global_hud/settings_panel.rs`.
- Token & API zombie palet warna di `components/src/tokens.rs`: `DesignTokens::PRESET_ACCENTS`, `DesignTokens::with_accent`, `ThemeEntity::set_accent`, `ScaleTokens::color_swatch_size_px` / `color_swatch_size()`, dan `ColorTokens::{action_play, action_play_hover}`.

## Lokasi Commit & File Berubah

- **Branch:** `fix/bugfix-and-optimization`
- **Daftar Commit:**
  - `4dc2184` — feat(ui): satukan shared_actions, single accent #F038E8, Play biru statis, dan tombol GitHub
- **File yang Berubah:**
  - `[A]` `assets/icons/github.svg`
  - `[A]` `ui/src/shared_actions/mod.rs`
  - `[M]` `components/src/tokens.rs`, `crates/home-stage/src/overlays.rs`
  - `[M]` `ui/src/lib.rs`, `ui/src/home_stage/home_overlays.rs`, `ui/src/gamepad_mode/{detail_view.rs, mod.rs}`, `ui/src/global_hud/{top_bar.rs, mod.rs, settings_panel.rs}`, `ui/tests/reactive_gpui.rs`

## Catatan Dampak & Regresi (Untuk systematic-debugging)

- **Area / Fitur Terdampak:** `ui/src/shared_actions`, `HomeOverlaysView`, `GamepadShell` / `detail_view`, `GlobalHud` top bar, `SettingsPanel` kategori General, `DesignTokens` (`ACCENT_PRIMARY` `#F038E8`), dan `dolphin_home_stage::map_button_tone`.
- **Verifikasi:** `cargo test -p dolphin-components -p dolphin-home-stage -p dolphin-ui` 100% PASS (termasuk 72 unit tests `dolphin-ui`, 5 `global_hud_classic`, 4 `store_and_assets`, 19 `gamepad_mode_ui`, 11 `background_stage`) dan `cargo clippy --workspace --all-targets -- -D warnings` 0 warning.
