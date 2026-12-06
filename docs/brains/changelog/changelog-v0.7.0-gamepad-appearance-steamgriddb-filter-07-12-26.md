# Changelog v0.7.0 — Paritas Appearance Mode Gamepad, Filter Sumber Artwork HD, & Panduan SteamGridDB API Key

- **Versi:** `v0.7.0` (BETA)
- **Tanggal:** 07-12-26
- **Tipe Perubahan:** MINOR
- **Referensi Perencanaan:**
  - Desain Plan: `docs/brains/design/2026-12-06-gamepad-appearance-steamgriddb-filter-design.md`
  - Writing Plan: `docs/brains/plan/2026-12-06-gamepad-appearance-steamgriddb-filter-plan.md`

## Ringkasan

Menghadirkan paritas penuh tab **Appearance** (kustomisasi Icon & Background per-game beserta tombol Save embedded dan navigasi gamepad 2D) pada **Detail Game Mode Gamepad**, menambahkan **2 tombol filter sumber** (`Steam Store` default / `SteamGridDB`) di sub-panel pencarian gambar Appearance & Add Local Game, meningkatkan kualitas aset default Steam Store ke HD (Cover/Logo untuk Icon 1:1 dan `page_bg_raw.jpg` + `screenshots` 1920×1080 untuk Background 16:9), serta menambahkan panduan singkat & link klikable `https://www.steamgriddb.com/profile/preferences/api` di **Settings → General & UI → SteamGridDB API Key** yang otomatis hilang setelah API key disimpan (langsung aktif tanpa restart launcher).

## Detail Perubahan (Keep a Changelog)

### Added (Ditambahkan)
- Menambahkan varian `GamepadDetailTab::Appearance` (7 tab total: `Overview`, `Launch`, `Compatibility`, `Shader`, `Manage`, `Appearance`, `Uninstall`) di `crates/gamepad-ui-ctrl/src/lib.rs` dan memetakannya ke `GameSettingTab::Appearance` di `ui/src/gamepad_mode/mod.rs`.
- Menambahkan navigasi gamepad 2D lengkap (`focus_rows_for_active_tab`, 14 target fokus `SettingsFocusTarget`, `TwoStageEditState`, `is_capturing_back`/`dismiss_back_capture`) serta `render_embedded_save_row()` pada tab `Appearance` di `GameSettingsModal` (`ui/src/popups/game_settings/`).
- Menambahkan 2 tombol filter sumber gambar (**`Steam Store`** default dan **`SteamGridDB`**) di `GameSettingsModal` (Appearance) dan `AddLocalGameModal`, beserta tombol **`Add SteamGridDB API Key`** saat API key kosong yang mengarahkan langsung ke **Settings → General & UI → SteamGridDB API Key**.
- Menambahkan `search_artwork_images_by_provider()` di `crates/local-game/` dan `LauncherBackend::search_artwork_images_with_provider()` di `crates/backend-api/` + `crates/backend-linux/` dengan propagasi error eksplisit (`401`/`403` → `Validation`, `429`/network → `Network`) tanpa membocorkan nilai API key.
- Menambahkan panduan singkat dan link klikable `STEAMGRIDDB_API_PREFS_URL` (`https://www.steamgriddb.com/profile/preferences/api`, `xdg-open`, mendukung mouse dan D-Pad+`A` via `SettingsRow::SteamGridDbApiHelpLink`) di `ui/src/global_hud/settings_panel.rs` yang otomatis hilang begitu API key disimpan.
- Menambahkan deep-link one-shot `NavigationEntity::request_open_steamgriddb_settings()` / `take_open_steamgriddb_settings()` dengan `RootShell` sebagai single consumer untuk shared `GlobalHud` dan `GlobalHud::open_settings_at_steamgriddb()`.

### Fixed (Diperbaiki)
- Memperbaiki kualitas pencarian artwork Steam Store di `crates/local-game/src/artwork_search.rs` & `artwork_store.rs`: menggunakan `library_600x900_2x.jpg` & `logo.png` untuk Icon (menggantikan `header.jpg` 460×215 / `tiny_image` 231×87), menggunakan `page_bg_raw.jpg` & `screenshots` 1920×1080 dari Steam `appdetails` untuk Background 16:9 dengan thumbnail masing-masing (tanpa duplikasi `header.jpg`), serta fallback Steam HD pada install & preview cache.
- Menambahkan state & tampilan `image_search_error` pada `AddLocalGameModal` (menggantikan `.unwrap_or_default()`) beserta tombol pintas `Open Settings`.

## Lokasi Commit & File Berubah

- **Branch:** `feat/gamepad-appearance-steamgriddb-filter`
- **Daftar Commit:**
  - `4c6c0de` — fix(local-game): prioritize HD Steam cover/logo and 16:9 screenshots/page_bg_raw
  - `ec071df` — docs(brains): simpan dokumen perencanaan gamepad-appearance-steamgriddb-filter
  - `c86b792` — feat(gamepad-appearance-steamgriddb-filter): Task 2 - add GamepadDetailTab::Appearance
  - `f450f01` — feat(gamepad-appearance-steamgriddb-filter): Task 1 - add artwork provider filter and strict SGDB errors
  - `42f7811` — feat(gamepad-appearance-steamgriddb-filter): Task 3 - add Settings SteamGridDB guide, help link, and NavigationEntity deep-link
  - `6481780` — feat(gamepad-appearance-steamgriddb-filter): Task 5 - add provider filter, error UI, and Settings redirect in AddLocalGameModal
  - `b3bc6e8` — feat(gamepad-appearance-steamgriddb-filter): Task 4 - add Gamepad Appearance parity, 2D focus, embedded Save, and provider filter
  - `e887038` — feat(gamepad-appearance-steamgriddb-filter): Task 6 - wire single-consumer RootShell deep-link and GamepadShell Appearance tab
- **File yang Berubah:**
  - `[M] crates/backend-api/src/lib.rs`
  - `[M] crates/backend-linux/src/lib.rs`
  - `[M] crates/gamepad-ui-ctrl/src/lib.rs`
  - `[M] crates/local-game/src/artwork_search.rs`
  - `[M] crates/local-game/src/artwork_store.rs`
  - `[M] crates/local-game/src/lib.rs`
  - `[M] crates/local-game/tests/local_game.rs`
  - `[A] docs/brains/design/2026-12-06-gamepad-appearance-steamgriddb-filter-design.md`
  - `[A] docs/brains/plan/2026-12-06-gamepad-appearance-steamgriddb-filter-plan.md`
  - `[M] ui/src/entities/navigation.rs`
  - `[M] ui/src/gamepad_mode/mod.rs`
  - `[M] ui/src/global_hud/mod.rs`
  - `[M] ui/src/global_hud/settings_panel.rs`
  - `[M] ui/src/popups/add_local_game/mod.rs`
  - `[M] ui/src/popups/game_settings/actions.rs`
  - `[M] ui/src/popups/game_settings/mod.rs`
  - `[M] ui/src/popups/game_settings/tabs/appearance_tab.rs`
  - `[M] ui/src/root_shell/mod.rs`
  - `[M] ui/tests/gamepad_mode_ui.rs`

## Catatan Dampak & Regresi (Untuk systematic-debugging)

- **Area / Fitur Terdampak:** Detail Game Mode Gamepad (`GamepadDetailTab` & `GameSettingsModal` embedded), Appearance tab (Desktop & Gamepad), Add Local Game artwork search, Settings → General & UI (`SteamGridDbApiKey` & `SteamGridDbApiHelpLink`), serta `crates/local-game` Steam Store & SteamGridDB search.
- **Verifikasi:**
  - Verifier `Gemini 4 Neon (High)` (`#117`): **`[verified]`**.
  - `cargo test --workspace`: **PASS** (0 failed).
  - `cargo clippy --workspace --all-targets -- -D warnings`: **PASS** (0 warnings).
  - Uji live binary `dolphin-launcher` oleh user: disetujui ("sudah cukup oke").
