# Changelog v0.8.0 — Gamepad Library Overlay & Gamepad/Classic UI Polish

- **Versi:** `v0.8.0` (BETA)
- **Tanggal:** 07-12-26
- **Tipe Perubahan:** MINOR
- **Referensi Perencanaan:** `docs/brains/design/2026-12-07-gamepad-library-overlay-design.md` & `docs/brains/plan/2026-12-07-gamepad-library-overlay-plan.md`

## Ringkasan

Menghadirkan akses halaman **Library** secara langsung di dalam **Mode Gamepad** dengan me-reuse UI `LibraryView` Desktop sebagai `GamepadSurface::LibraryOverlay` (lengkap dengan animasi buka/tutup *fade + slide-up*, navigasi gamepad 2D penuh, shortcut tombol **Select/Back** & keyboard **`L`**, prompt **`LIBRARY`** di Guide Bar, serta dukungan `AddLocalGameModal` pada Layer 3), digabung bersama serangkaian penyempurnaan visual fokus ring Neon Dolphin, highlight Settings, sidebar catalog, dan perbaikan fokus tab Launch/Appearance.

## Detail Perubahan (Keep a Changelog)

### Added (Ditambahkan)
- **Gamepad Library Overlay (`GamepadSurface::LibraryOverlay`):** State machine baru di `crates/gamepad-ui-ctrl/src/lib.rs` (`OpenLibraryOverlay`, `CloseLibraryOverlay`, `DelegateToLibrary`, `toggle_library_overlay`) dengan pola *sibling* terhadap 3 drawer `GlobalHud` dan trigger `GamepadCommand::OpenContextMenu` (`Select`/`Back`/`View`).
- **Navigasi Gamepad 2D di `LibraryView`:** `LibraryView::new_for_gamepad_overlay`, `LibraryFocusTarget`, `LibraryGamepadOutcome`, Two-Stage Edit + deteksi klik mouse di `is_capturing_back(window, cx)`, auto-scroll `ScrollHandle`, reset state saat overlay dibuka, serta pemilihan game yang langsung membuka Detail Game Mode Gamepad tanpa keluar ke Mode Desktop.
- **Animasi & Shortcut `L` di `GamepadShell`:** Animasi *fade + slide-up* 180ms (*ease-out cubic*), ruang bawah `gamepad_guide_bar_height()`, shortcut keyboard `L` (terproteksi saat mengetik), cabang `handle_escape()`, serta pengembalian fokus anti-*stale focus trap*.
- **Guide Bar `LIBRARY` & Aset SVG:** Menambahkan `assets/icons/input/key-l.svg` (bebas tag `<text>`, `currentColor`), `GuideIcon::GpSelect` (reuse `gp-back.svg`) & `GuideIcon::KeyL`, prompt `LIBRARY` pada `Home`/`Detail`, serta prompt `[NAVIGATE, SELECT, CLOSE]` pada `LibraryOverlay`.
- **Layer 3 `AddLocalGameModal` di Mode Gamepad:** Rendering Layer 3, guard `Escape` (`is_gamepad_top_modal`), dan intercept `GamepadCommand` (`Back` menutup modal, input lain tidak bocor ke belakang) pada `ui/src/root_shell/mod.rs`.
- **Uninstalled Catalog di Sidebar Classic Mode:** Menampilkan game katalog yang belum terinstal di sidebar dalam tampilan grayscale + transparan (`opacity(0.65)`, hover `0.95`).
- **4 Integration Test GPUI Headless Baru:** Cakupan penuh di `ui/tests/gamepad_mode_ui.rs` untuk seleksi game tanpa double-lease, `SearchInput` blocking `L`/`Back`, *stale focus trap* saat pindah drawer via mouse, dan intercept `AddLocalGameModal`.

### Changed (Diubah)
- **Focus Ring Global (Neon Dolphin Style):** Mengubah `border_focus` menjadi putih tajam (`RootPalette::INK_50`) dengan 2-layer magenta outer glow di `components/src/tokens.rs` dan `ui/src/gamepad.rs`.
- **Highlight Rail Settings Aktif:** Item aktif/terfokus di `ui/src/global_hud/settings_panel.rs` kini memakai background tema solid (`accent_primary`) + ikon & teks putih (`text_on_accent`).
- **Badge & Grid Responsif `LibraryView`:** Badge status berwarna tema solid + teks putih (`Local`, `Installed`/versi, `Catalog`) dan layout CSS Grid responsif (`compute_library_grid_layout`).

### Fixed (Diperbaiki)
- **Auto-Scroll Search Artwork di Tab Appearance (Gamepad Mode):** Menekan Search pada tab Appearance kini otomatis memindahkan fokus & auto-scroll ke sub-panel hasil pencarian artwork (`AppearanceSearchResult(0)`).
- **Fokus Border `Game Executable Path (.exe)` di Tab Launch:** Menambahkan `PathInput::focus_rings()`, sinkronisasi fokus di luar `render()` (`sync_executable_path_focus_rings`), dan menghapus `overflow_hidden()` agar border fokus langsung muncul pada tekanan D-Pad Down pertama.
- **Label `"vLocal"` di Classic Mode:** Memperbaiki tampilan `"vLocal"` menjadi `"Local"` pada halaman game Classic Mode (`ui/src/home_stage/home_overlays.rs`).
- **Static Token Audit:** Menghilangkan seluruh literal `px(...)` di luar `tokens.rs` pada `ui/src/gamepad.rs` dan `ui/src/library_view/mod.rs`.

## Lokasi Commit & File Berubah

- **Branch:** `feat/gamepad-library-overlay`
- **Daftar Commit:**
  - `b09d991` — `feat(ui): gamepad focus ring, settings highlight, and library polish`
  - `bab0825` — `docs(brains): simpan dokumen perencanaan gamepad-library-overlay`
  - `3cd0361` — `feat(gamepad-library-overlay): Task 1 - state machine LibraryOverlay di gamepad-ui-ctrl`
  - `9492b5a` — `feat(gamepad-library-overlay): Task 3 - Layer 3, guard Escape, & intercept AddLocalGameModal di RootShell`
  - `5ad5040` — `feat(gamepad-library-overlay): Task 2 - aset key-l.svg & navigasi gamepad 2D LibraryView`
  - `1374a22` — `feat(gamepad-library-overlay): Task 4 - prompt LIBRARY & LibraryOverlay di Guide Bar`
  - `1dafabc` — `feat(gamepad-library-overlay): Task 5 - integrasi LibraryOverlay, animasi, shortcut L, & callback di GamepadShell`
  - `34262bf` — `fix(gamepad-library-overlay): Task 6 - update integration test gamepad_mode_ui & bersihkan literal px()`
  - `36852cb` — `fix(gamepad-library-overlay): perbaikan verifikasi #133 (double-lease, stale focus, & headless tests)`
- **File yang Berubah:**
  - `[A] assets/icons/input/key-l.svg`
  - `[M] components/src/text_input/path_input.rs`
  - `[M] components/src/tokens.rs`
  - `[M] crates/gamepad-ui-ctrl/src/lib.rs`
  - `[A] docs/brains/design/2026-12-07-gamepad-library-overlay-design.md`
  - `[A] docs/brains/plan/2026-12-07-gamepad-library-overlay-plan.md`
  - `[M] ui/src/gamepad.rs`
  - `[M] ui/src/gamepad_mode/guide_bar.rs`
  - `[M] ui/src/gamepad_mode/mod.rs`
  - `[M] ui/src/global_hud/settings_panel.rs`
  - `[M] ui/src/home_stage/home_overlays.rs`
  - `[M] ui/src/home_stage/sidebar.rs`
  - `[M] ui/src/library_view/mod.rs`
  - `[M] ui/src/popups/game_settings/actions.rs`
  - `[M] ui/src/popups/game_settings/tabs/appearance_tab.rs`
  - `[M] ui/src/popups/game_settings/tabs/launch_and_tweaks.rs`
  - `[M] ui/src/root_shell/mod.rs`
  - `[M] ui/tests/gamepad_mode_ui.rs`

## Catatan Dampak & Regresi (Untuk systematic-debugging)

- **Area / Fitur Terdampak:** `dolphin-gamepad-ui-ctrl` (`GamepadSurface`, `GamepadUiEffect`, `handle_command`), `ui/src/library_view`, `ui/src/gamepad_mode` (`GamepadShell`, `guide_bar`), `ui/src/root_shell` (Layer 3 popup & `Escape` guard), `ui/src/global_hud/settings_panel.rs`, `ui/src/home_stage`, `ui/src/popups/game_settings`, dan `components` (`tokens`, `path_input`).
- **Verifikasi:** Diaudit & disetujui `[verified]` oleh Verifier `Gemini 4 Neon High` (`#137`): `cargo test --workspace` **PASS** (0 gagal, termasuk 23/23 `gamepad_mode_ui` & `static_token_audit`) dan `cargo clippy --workspace --all-targets -- -D warnings` **PASS** (0 warning), serta diverifikasi live lewat rebuild binary debug.
