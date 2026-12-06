# Changelog v0.4.0 — Perombakan UI Classic Mode & Global Shared HUD

- **Versi:** `v0.4.0` (BETA)
- **Tanggal:** 06-12-26
- **Tipe Perubahan:** MINOR
- **Referensi Perencanaan:** `docs/brains/design/2026-12-06-classic-mode-ui-overhaul-design.md`, `docs/brains/plan/2026-12-06-classic-mode-ui-overhaul-plan.md`

## Ringkasan

Menyatukan HUD global (top scrim, floating top-right badges Downloads/Settings/Notifications/Clock, dan 3 overlay drawer) serta UI Sound (`UiSfxEngine`) untuk Classic Mode dan Gamepad Mode menggunakan satu komponen `GlobalHud` milik `RootShell`, sambil menghapus total fitur Profile (termasuk di Setup Wizard), Dynamic Island, dan seluruh crate/komponen/animasi/token zombie terkait.

## Detail Perubahan (Keep a Changelog)

### Added (Ditambahkan)
- Modul netral `ui/src/global_hud/` di level `RootShell` (di luar Classic Mode & Gamepad Mode):
  - `GlobalHud` & `GlobalDrawer` (`Downloads`, `Settings`, `Notifications`) sebagai pemilik tunggal state drawer, animasi buka/tutup, timer jam, `set_mode_layout`, `set_interactions_blocked` (*morph lock*), dan SFX transisi drawer.
  - `top_bar.rs` (`render_top_scrim`, `render_top_right_badges`, progress ring Downloads, update counter badge Settings `0/1/2`, counter badge Notifications, jam 12h AM/PM).
  - `drawers.rs` (Settings dari kiri, Downloads dari atas, Notifications dari kanan atas dengan parameter `bottom_inset` dinamis sesuai mode).
  - Migrasi input `SteamGridDB API Key` (`TextInput` + Save/Clear + two-stage edit + stale-focus guard) ke `SettingsPanel` (`SettingsCategory::General`).
- `UiSfxGlobal` dan helper `play_ui_sfx` di `ui/src/lib.rs`, serta integrasi SFX (`Move`, `Confirm`, `Back`, `Play`) ke seluruh interaksi Classic Mode (`Sidebar`, `HomeOverlaysView`, `InstallContextMenu`, `LibraryView`, `GameSettingsModal`, `DownloadGameModal`, `AddLocalGameModal`, `DialogOverlay`).
- Suite integration test GPUI headless baru `ui/tests/global_hud_classic.rs` (4 skenario) serta 2 regresi test stale focus `SteamGridDB API Key`.

### Changed (Diubah)
- `RootShell` merender 1x `GlobalHud` di atas konten mode aktif dan di **bawah** modal/dialog blocking (`DownloadGameModal`, `GameSettingsModal`, `AddLocalGameModal`, `DialogOverlay`) pada kedua mode, dengan prioritas `Esc` menutup modal/dialog terlebih dahulu sebelum drawer.
- `GamepadShell` disederhanakan agar tidak lagi menduplikasi 3 panel/drawer/timer jam lokal dan menyinkronkan `GamepadUiController` secara idempoten dengan `GlobalHud` (anti *double SFX*, *morph lock*, serta guard `is_editing_text` di `on_key_down`).
- `SetupWizard` (`crates/setup-wizard`) & `SetupScreen` (`ui/src/setup_screen/mod.rs`) difokuskan pada *Default Install Dir*, *Default Prefix Dir*, dan status *Dolphin Proton* tanpa bagian Profile.
- Token aktif pada `components/src/tokens.rs` direname ke nama netral (`top_bar_ring_size`, `downloads_chart_height`, `modal_scroll_max_height`).
- `GamepadHintContext::DynamicIsland` diganti menjadi `GamepadHintContext::GlobalDrawer`.

### Removed (Dihapus)
- Crate zombie `crates/user-profile` (`dolphin-user-profile`) dan `crates/dynamic-island` (`dolphin-dynamic-island`) beserta seluruh referensinya di workspace (`Cargo.toml`, `ui/Cargo.toml`, `app/Cargo.toml`, `crates/app-state`, `crates/setup-wizard`, `app/src/*`).
- Direktori `ui/src/dynamic_island/` (setelah `downloads_panel.rs` dipindah ke `ui/src/global_hud/`), `ui/src/notifications/` (`toast_stack.rs`, `history_panel.rs`), duplikasi panel/drawer di `ui/src/gamepad_mode/`, serta test khusus Dynamic Island (`ui/tests/notification_island.rs`, `ui/tests/island_panels.rs`).
- Komponen zombie `components/src/grab_scroll.rs` (`GrabScrollContainer`) & `components/tests/grab_scroll.rs`.
- Animasi & token zombie di `components/src/tokens.rs` (`ANIM_ISLAND_MORPH_MS`, `island_morph*`, `ANIM_TOAST_AUTO_HIDE_MS`, `toast_auto_hide*`, 7 token `island_*` mati, 3 token `avatar_*` mati, 2 token `toast_*` mati).
- *Dead UI* floating toast: toggle `PopupNotif` di `SettingsPanel`, tombol `Clear Active` di `NotificationsPanel`, serta state `active_toasts`, `popup_notifications_enabled`, `is_toast_blurred`, `MAX_ACTIVE_TOASTS`, `MAX_SHARP_TOASTS` di `crates/notifications` & `crates/app-state`.

### Fixed (Diperbaiki)
- Menghapus literal `px(0.0)` di `ui/src/global_hud/mod.rs` menjadi `Pixels::ZERO` agar lulus `static_token_audit_has_no_literal_colors_or_standalone_px_outside_tokens`.
- Memperbaiki stale focus & state `text_edit` nyangkut pada input `SteamGridDB API Key` saat berpindah kategori Settings atau mengklik tombol `Save`/`Clear` (temuan Verifier `#54`).

## Lokasi Commit & File Berubah

- **Branch:** `feat/classic-mode-ui-overhaul`
- **Daftar Commit:**
  - `4aac2da` — docs(brains): simpan dokumen perencanaan classic-mode-ui-overhaul
  - `f6347a6` — feat(classic-ui): Task 2 - hapus bagian profile dari setup-wizard
  - `b0e6602` — feat(classic-ui): Task 3 - hapus GrabScrollContainer dan token/animasi zombie di components
  - `47e4a02` — feat(classic-ui): Task 1 - bersihkan active_toasts di notifications dan user_profile di app-state
  - `82765d5` — feat(classic-ui): Task 5 - bersihkan SetupScreen, GamepadHintContext, dan token download_wizard
  - `cda2cee` — feat(classic-ui): Task 4 - bangun modul shared ui/src/global_hud
  - `99271de` — feat(classic-ui): Task 6 - integrasi GlobalHud di RootShell dan GamepadShell serta hapus crate zombie
  - `7fafd31` — feat(classic-ui): Task 7 - aktifkan UI sound play_ui_sfx pada seluruh interaksi Classic Mode
  - `7c2c8ed` — fix(classic-ui): ganti px(0.0) menjadi Pixels::ZERO di global_hud/mod.rs
  - `073d7a0` — test(classic-ui): Task 8 - perbarui integration tests dan tambah global_hud_classic
  - `3d2f242` — fix(classic-ui): perbaikan verifikasi Task 4 - stale focus SteamGridDB API Key
- **File yang Berubah:**
  - `[M]` `Cargo.toml`, `Cargo.lock`, `app/Cargo.toml`, `ui/Cargo.toml`, `crates/app-state/Cargo.toml`, `crates/setup-wizard/Cargo.toml`
  - `[M]` `app/src/{lib.rs, main.rs, window_lifecycle.rs}`, `app/tests/{cli_and_startup.rs, gamepad_integration.rs, startup_profile.rs}`
  - `[D]` `components/src/grab_scroll.rs`, `components/tests/grab_scroll.rs`
  - `[M]` `components/src/{lib.rs, tokens.rs}`
  - `[D]` `crates/dynamic-island/*`, `crates/user-profile/*`
  - `[M]` `crates/app-state/src/{dispatcher.rs, session.rs}`, `crates/notifications/src/{lib.rs, logger.rs, state.rs}`, `crates/setup-wizard/src/lib.rs`
  - `[A]` `docs/brains/design/2026-12-06-classic-mode-ui-overhaul-design.md`, `docs/brains/plan/2026-12-06-classic-mode-ui-overhaul-plan.md`
  - `[D]` `ui/src/dynamic_island/*` (kecuali `downloads_panel.rs`), `ui/src/notifications/*`, `ui/tests/{island_panels.rs, notification_island.rs}`
  - `[R]` `ui/src/dynamic_island/panels/downloads_panel.rs -> ui/src/global_hud/downloads_panel.rs`
  - `[R]` `ui/src/gamepad_mode/drawers.rs -> ui/src/global_hud/drawers.rs`
  - `[R]` `ui/src/gamepad_mode/notifications_panel.rs -> ui/src/global_hud/notifications_panel.rs`
  - `[R]` `ui/src/gamepad_mode/settings_panel.rs -> ui/src/global_hud/settings_panel.rs`
  - `[A]` `ui/src/global_hud/{mod.rs, top_bar.rs}`, `ui/tests/global_hud_classic.rs`
  - `[M]` `ui/src/{lib.rs, entities/mod.rs, gamepad.rs, setup_screen/mod.rs, root_shell/mod.rs}`
  - `[M]` `ui/src/gamepad_mode/{mod.rs, top_bar.rs}`, `ui/src/home_stage/{home_overlays.rs, install_context_menu.rs, sidebar.rs}`, `ui/src/library_view/mod.rs`, `ui/src/popups/{add_local_game/mod.rs, dialog_overlay.rs, download_wizard/mod.rs, download_wizard/view.rs, game_settings/mod.rs}`
  - `[M]` `ui/tests/{gamepad_mode_ui.rs, reactive_gpui.rs, store_and_assets.rs, video_transition_overlay.rs}`

## Catatan Dampak & Regresi (Untuk systematic-debugging)

- **Area / Fitur Terdampak:** `RootShell` Z-stack & `Esc` routing, `GlobalHud` (top scrim, top-right floating badges, Settings/Downloads/Notifications drawers), `GamepadShell` controller sync & morph lock, `SettingsPanel` (`SteamGridDB API Key` two-stage edit & stale focus), `SetupScreen` / `setup-wizard`, `NotificationState`, `UiSfxGlobal` Classic Mode SFX, dan `DesignTokens`.
- **Verifikasi:** `cargo test --workspace` 100% PASS (termasuk `global_hud_classic` 4/4, `gamepad_mode_ui` 19/19, `background_stage` 11/11, dan 2 regresi test perbaikan `#54`), `cargo clippy --workspace --all-targets -- -D warnings` 0 warning, dan `rg` zero-zombie check 0 match. Audit awal dilakukan oleh Verifier `Neon High` (`#54`); perbaikan Temuan 1 (`3d2f242`) diverifikasi lewat bukti tes worker & disetujui user (Pilihan 2) tanpa audit ulang Verifier.
