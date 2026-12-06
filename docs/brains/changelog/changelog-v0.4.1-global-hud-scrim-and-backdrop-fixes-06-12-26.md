# Changelog v0.4.1 — Perbaikan Z-Order Top Scrim & Occlusion Backdrop Drawer

- **Versi:** `v0.4.1` (BETA)
- **Tanggal:** 06-12-26
- **Tipe Perubahan:** PATCH
- **Referensi Perencanaan:** Tidak ada (Hotfix `systematic-debugging` Jalur A pasca-uji live `v0.4.0`)

## Ringkasan

Memperbaiki 3 masalah visual & interaksi pada `GlobalHud` hasil uji live: menyembunyikan top scrim gelap di `LibraryView`, memindahkan top scrim ke Layer 0.75 (di belakang logo horizontal kiri atas pada Classic Mode & Gamepad Mode), serta menambahkan `.occlude()` dan pemblokiran klik penuh pada backdrop ketiga drawer agar klik di luar panel langsung menutup drawer tanpa tembus ke UI belakang.

## Detail Perubahan (Keep a Changelog)

### Fixed (Diperbaiki)
- **Top scrim di `LibraryView` & Z-order logo horizontal (`ui/src/root_shell/mod.rs`, `ui/src/global_hud/mod.rs`):**
  - Memindahkan `render_top_scrim` dari Layer 2 (`GlobalHud`) ke Layer 0.75 di `RootShell` (di atas `BackgroundStage` dan di bawah Layer 1 logo horizontal kiri atas / `Sidebar` serta Layer 2 top-right badges).
  - Menambahkan `RootShell::should_render_top_scrim(cx)` agar top scrim disembunyikan saat Classic Mode membuka `MainView::Library` dan tetap tampil pada `MainView::GameStage` maupun Gamepad Mode.
- **Klik tembus & *double-toggle* pada backdrop drawer (`ui/src/global_hud/drawers.rs`, `ui/src/global_hud/mod.rs`):**
  - Menambahkan `.occlude()`, `.on_mouse_down(MouseButton::Left | Right)` + `cx.stop_propagation()`, guard `!closing`, dan `cx.stop_propagation()` pada `.on_click` untuk ketiga backdrop drawer (`Downloads`, `Settings`, `Notifications`) serta `.on_mouse_down` stop-propagation pada ketiga inner sheet.
  - Menambahkan guard *defense-in-depth* pada handler klik chip top-right di `GlobalHud::render` agar mengabaikan klik selama `active_drawer.is_some() || closing_drawer.is_some()`.
- **Regresi Test (`ui/tests/global_hud_classic.rs`):** Menambahkan `classic_mode_hides_top_scrim_in_library_view_and_restores_on_game_stage`.

## Lokasi Commit & File Berubah

- **Branch:** `feat/classic-mode-ui-overhaul`
- **Daftar Commit:**
  - `1cc75bc` — fix(global-hud): perbaiki Z-order top scrim dan occlusion backdrop drawer
- **File yang Berubah:**
  - `[M]` `ui/src/global_hud/drawers.rs`
  - `[M]` `ui/src/global_hud/mod.rs`
  - `[M]` `ui/src/root_shell/mod.rs`
  - `[M]` `ui/tests/global_hud_classic.rs`

## Catatan Dampak & Regresi (Untuk systematic-debugging)

- **Area / Fitur Terdampak:** `RootShell` Layer 0.75 top scrim (`should_render_top_scrim`), `GlobalHud` top-right badge guards, dan pointer occlusion pada ketiga overlay drawer (`Downloads`, `Settings`, `Notifications`) di Classic Mode & Gamepad Mode.
- **Verifikasi:** `cargo test -p dolphin-ui` 115/115 PASS (termasuk `global_hud_classic` 5/5, `gamepad_mode_ui` 19/19, `background_stage` 11/11) dan `cargo clippy --workspace --all-targets -- -D warnings` 0 warning.
