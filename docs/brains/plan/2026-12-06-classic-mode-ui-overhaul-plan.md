# Perombakan UI Classic Mode & Global Shared HUD — Writing Plan

> **Untuk eksekutor:** Jalankan rencana ini menggunakan skill `swarm-executor` (Worker Neon Low, Verifier Neon Medium/High sesuai arahan user, terisolasi di `.worktree/classic-mode-ui-overhaul`). Jangan commit ke branch `main`/`master`.

**Tujuan:** Menghapus total fitur Profile (termasuk di Setup Wizard), Dynamic Island, dan seluruh kode/animasi/token zombie, memindahkan HUD kanan atas + 3 overlay drawer (Settings dari kiri + `SteamGridDB API Key`, Downloads dari atas, Notifications dari kanan atas) ke satu komponen `GlobalHud` milik `RootShell` yang *reusable* bagi Classic Mode & Gamepad Mode, serta mengaktifkan UI Sound (`UiSfxEngine`) di Classic Mode.
**Arsitektur:** *RootShell-Owned Shared Global HUD* (`ui/src/global_hud/`): `RootShell` memiliki satu entity `GlobalHud` (memegang 1x `DownloadsPanel`, `SettingsPanel`, `NotificationsPanel`, animasi drawer, timer jam, dan `UiSfxGlobal`), merendernya di atas konten mode aktif dan di bawah modal/dialog blocking pada kedua mode, sementara `GamepadShell` menyinkronkan `GamepadUiController` secara idempoten dengan `GlobalHud` tanpa menduplikasi panel/drawer.
**Tech Stack:** Rust workspace, GPUI (`dolphin-ui`, `dolphin-components`), `rodio` (`dolphin-ui-sfx`), `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`.
**Referensi Desain:** `docs/brains/design/2026-12-06-classic-mode-ui-overhaul-design.md`

## Batasan Global
- Semua perintah `cargo` pada host wajib memakai prefix `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld"` (karena `mold` tidak terpasang).
- Dilarang menduplikasi komponen panel/drawer atau state animasi drawer antara Classic Mode dan Gamepad Mode; Classic Mode dilarang mengimpor dari `crate::gamepad_mode`.
- Tata letak Classic Mode untuk `LibraryView`, `AddLocalGameModal`, `Sidebar`, `GameSettingsModal`, `HomeOverlaysView`, `BackgroundStage`, serta tombol Play / Check Update harus tetap identik.
- Z-order konsisten di kedua mode: `GlobalHud` (top scrim + floating badges + 3 drawer) dirender di **bawah** modal blocking (`DownloadGameModal`, `GameSettingsModal`, `AddLocalGameModal`, `DialogOverlay`).
- Saat drawer tertutup (`active_drawer.is_none() && closing_drawer.is_none()`), root `GlobalHud` dilarang memasang overlay `.inset_0()` yang menangkap pointer agar klik ke `HomeOverlaysView`/`LibraryView`/`Sidebar` selalu pass-through.
- `GlobalHud` adalah satu-satunya pemutar `UiSfxKind` untuk buka/tutup drawer (anti *double SFX* di `GamepadShell`).
- Worker di shared `.worktree` **dilarang** menjalankan `git commit` atau `changelog` (dikelola Koordinator).

## Fokus Verifikasi
1. **Zero Zombie & Zero Dead-Code Warning:** `rg` memastikan 0 referensi tersisa ke `dolphin-user-profile`, `dolphin-dynamic-island`, `NotificationIsland`, `GrabScrollContainer`, `popup_notifications_enabled`, `active_toasts`, `is_toast_blurred`, serta token `island_*`/`avatar_*`/`toast_*` mati, dan `cargo clippy --workspace --all-targets -- -D warnings` lulus 0 warning.
2. **Z-Order & Prioritas `Esc` / `TextInput`:** Saat `DialogOverlay` atau modal blocking terbuka di atas drawer, `Esc` menutup modal/dialog dulu sebelum drawer; saat input `SteamGridDB API Key` di `SettingsPanel` sedang diedit, `Esc` keluar dari mode edit teks tanpa menutup drawer dan shortcut `GamepadShell::on_key_down` (`Tab`/`d`/`n`/`backspace`) tidak membajak ketikan.
3. **Sinkronisasi Idempoten `GlobalHud` ↔ `GamepadShell` & Morph Lock:** Klik chip kanan atas saat morphing Detail card diabaikan (`interactions_blocked`), tidak ada *double SFX* atau feedback loop `cx.observe`, dan 13+ test standalone `GamepadShell::new` di `gamepad_mode_ui.rs` & `background_stage.rs` lulus 100%.
4. **Classic Mode Global HUD & Top Scrim Pass-Through:** Di Classic Mode, top scrim mulai dari `left(sidebar_width)`, drawer pakai `bottom_inset = px(0.0)`, klik ke Sidebar/HomeOverlays/Library tetap bekerja saat drawer tertutup, dan 3 drawer (Settings kiri, Downloads atas, Notifications kanan atas) memakai panel tunggal yang sama dengan Gamepad Mode.
5. **UI Sound (`UiSfxGlobal`) & Setup Wizard Tanpa Profile:** `UiSfxGlobal` terpasang di `RootShell`, mengikuti toggle `ui_sound_effects`, aman no-op pada `cfg!(test)`, dan Setup Wizard menyelesaikan setup tanpa input Display Name / Avatar.

## Peta Gelombang (Wave)
- **Wave 1 (Paralel — 3 Task, 0 file overlap):**
  - Task 1 (`crates/notifications/`, `crates/app-state/`)
  - Task 2 (`crates/setup-wizard/`)
  - Task 3 (`components/`)
- **Wave 2 (Paralel — 2 Task, setelah Wave 1 selesai, 0 file overlap):**
  - Task 4 (`ui/src/global_hud/*` — buat seluruh modul Global HUD & 3 panel shared)
  - Task 5 (`ui/src/setup_screen/mod.rs`, `ui/src/gamepad.rs`, `ui/src/popups/download_wizard/view.rs`)
- **Wave 3 (Sekuensial — 1 Task, setelah Wave 2 selesai):**
  - Task 6 (Integrasi `RootShell`, `GamepadShell`, `ui/src/{lib.rs, entities/mod.rs}`, `app/src/*`, `Cargo.toml` workspace, & hapus semua crate/file zombie)
- **Wave 4 (Paralel — 2 Task, setelah Wave 3 selesai, 0 file overlap):**
  - Task 7 (Integrasi `play_ui_sfx` pada seluruh interaksi Classic Mode: `ui/src/home_stage/*`, `ui/src/library_view/mod.rs`, `ui/src/popups/*`)
  - Task 8 (Update test eksisting di `app/tests/*` & `ui/tests/*` + buat `ui/tests/global_hud_classic.rs` + verifikasi penuh workspace)

---

### Task 1: Bersihkan `active_toasts` di `crates/notifications` & `user_profile` di `crates/app-state` (Wave 1)

**Files (Kepemilikan Eksklusif):**
- Modify: `crates/notifications/src/state.rs`
- Modify: `crates/notifications/src/lib.rs`
- Modify: `crates/notifications/src/logger.rs`
- Modify: `crates/app-state/Cargo.toml`
- Modify: `crates/app-state/src/session.rs`
- Modify: `crates/app-state/src/dispatcher.rs`

**Kontrak Interface:**
- Mengonsumsi: `dolphin_domain::BackendEvent`.
- Menghasilkan:
  - `NotificationState` tanpa `active_toasts`, `popup_notifications_enabled`, `MAX_ACTIVE_TOASTS`, `MAX_SHARP_TOASTS`, `dismiss`, `clear_active`, `set_popup_notifications_enabled`, `expire_toasts_older_than`, `is_toast_blurred`.
  - `NotificationState::push(...)` melakukan deduplikasi error beruntun terhadap `self.notification_history.first_mut()` dan tetap memelihara `notification_history` (maks `MAX_NOTIFICATION_HISTORY = 200`), `unread_count`, dan forwarding `SessionFileLogger`.
  - `SessionState` tanpa `user_profile`, `with_user_profile`, `set_user_profile`, serta tanpa delegator `active_toasts` / `dismiss_active_toast` / `clear_active_toasts` / `set_popup_notifications_enabled` / `expire_toasts_older_than`.

**Langkah Implementasi (TDD):**
- [ ] **Langkah 1 (RED):** Perbarui unit test di `crates/notifications/src/{state.rs, logger.rs}` dan `crates/app-state/src/{session.rs, dispatcher.rs}` agar menguji deduplikasi error di `notification_history`, batas `MAX_NOTIFICATION_HISTORY`, `unread_count`, dan `SessionState` tanpa `user_profile`/`active_toasts`.
- [ ] **Langkah 2 (Verifikasi RED):** Jalankan `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test -p dolphin-notifications -p dolphin-app-state` → Expected: FAIL pada test/referensi baru sebelum implementasi dibersihkan.
- [ ] **Langkah 3 (GREEN):** Hapus seluruh field/method/konstanta zombie di `crates/notifications` dan `crates/app-state` (termasuk dependensi `dolphin-user-profile` di `crates/app-state/Cargo.toml`) sesuai Kontrak Interface.
- [ ] **Langkah 4 (Verifikasi GREEN):** Jalankan `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test -p dolphin-notifications -p dolphin-app-state` → Expected: PASS (0 gagal, 0 warning).

**Kriteria Selesai:**
- `cargo test -p dolphin-notifications -p dolphin-app-state` lulus 100%.
- Tidak ada referensi tersisa ke `active_toasts`, `popup_notifications_enabled`, `is_toast_blurred`, atau `dolphin_user_profile` di kedua crate.

---

### Task 2: Hapus Bagian Profile dari `crates/setup-wizard` (Wave 1)

**Files (Kepemilikan Eksklusif):**
- Modify: `crates/setup-wizard/Cargo.toml`
- Modify: `crates/setup-wizard/src/lib.rs`

**Kontrak Interface:**
- Mengonsumsi: `dolphin_domain::GlobalSettingsPatch`.
- Menghasilkan:
  - `pub struct SetupSubmitInput { pub default_install_dir: String, pub default_prefix_dir: String }`
  - `pub struct SetupValidationResult { pub global_settings_patch: GlobalSettingsPatch }`
  - `pub fn validate_and_build_setup_patch(input: &SetupSubmitInput) -> Result<SetupValidationResult, String>` (selalu mengembalikan `Ok` dengan `setup_completed: Some(true)` dan path ter-trim bila tidak kosong).

**Langkah Implementasi (TDD):**
- [ ] **Langkah 1 (RED):** Perbarui unit test di `crates/setup-wizard/src/lib.rs`: hapus test `setup_validation_rejects_empty_display_name` & `setup_profile_persistence_helpers_work`; tambah test `setup_validation_allows_default_empty_paths` dan perbarui `setup_validation_builds_global_settings_patch` tanpa `display_name`.
- [ ] **Langkah 2 (Verifikasi RED):** Jalankan `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test -p dolphin-setup-wizard` → Expected: FAIL (field `display_name` masih ada / signature lama).
- [ ] **Langkah 3 (GREEN):** Hapus dependensi `dolphin-user-profile` dari `crates/setup-wizard/Cargo.toml`, hapus `display_name` serta helper `persist_profile_name`, `select_setup_preset_avatar`, `reset_setup_avatar` dari `crates/setup-wizard/src/lib.rs`.
- [ ] **Langkah 4 (Verifikasi GREEN):** Jalankan `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test -p dolphin-setup-wizard` → Expected: PASS (0 gagal, 0 warning).

**Kriteria Selesai:**
- `crates/setup-wizard` memiliki 0 referensi ke `dolphin-user-profile`.
- `cargo test -p dolphin-setup-wizard` lulus 100%.

---

### Task 3: Hapus `GrabScrollContainer` & Token/Animasi Zombie di `components/` (Wave 1)

**Files (Kepemilikan Eksklusif):**
- Delete: `components/src/grab_scroll.rs`
- Delete: `components/tests/grab_scroll.rs`
- Modify: `components/src/lib.rs`
- Modify: `components/src/tokens.rs`

**Kontrak Interface:**
- Menghasilkan:
  - `dolphin_components` tanpa `grab_scroll` / `GrabScrollContainer` / `GrabDragState`.
  - `DesignTokens::scale` merename 3 token aktif:
    - `island_idle_ring_size_px` / `island_idle_ring_size()` → `top_bar_ring_size_px` (`24.0`) / `top_bar_ring_size()`
    - `island_chart_height_px` / `island_chart_height()` → `downloads_chart_height_px` (`112.0`) / `downloads_chart_height()`
    - `island_history_max_height_px` / `island_history_max_height()` → `modal_scroll_max_height_px` (`420.0`) / `modal_scroll_max_height()`
  - Menghapus total 7 token `island_*` mati (`island_idle_width`, `island_idle_badge_slot`, `island_pill_height`, `island_expanded_width`, `island_menu_width`, `island_menu_max_height`, `island_backdrop_blur`), 3 token avatar mati (`avatar_sm`, `avatar_preset`, `avatar_lg`), 2 token toast mati (`toast_card_max_height`, `toast_drag_threshold`), serta 2 konstanta/durasi motion mati (`ANIM_ISLAND_MORPH_MS`/`island_morph_ms`/`island_morph()`, `ANIM_TOAST_AUTO_HIDE_MS`/`toast_auto_hide_ms`/`toast_auto_hide()`).

**Langkah Implementasi (TDD):**
- [ ] **Langkah 1 (RED):** Perbarui unit test di `components/src/tokens.rs` agar menguji 3 token hasil rename (`top_bar_ring_size()`, `downloads_chart_height()`, `modal_scroll_max_height()`) dan menghapus assertion token mati.
- [ ] **Langkah 2 (Verifikasi RED):** Jalankan `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test -p dolphin-components` → Expected: FAIL (method token baru belum ada).
- [ ] **Langkah 3 (GREEN):** Hapus `components/src/grab_scroll.rs` & `components/tests/grab_scroll.rs`, bersihkan `components/src/lib.rs`, dan terapkan penghapusan + rename token di `components/src/tokens.rs`.
- [ ] **Langkah 4 (Verifikasi GREEN):** Jalankan `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test -p dolphin-components` → Expected: PASS (0 gagal, 0 warning).

**Kriteria Selesai:**
- `cargo test -p dolphin-components` lulus 100%.
- Tidak ada lagi `island_`, `avatar_`, `toast_card_max_height`, `toast_drag_threshold`, `toast_auto_hide`, atau `GrabScrollContainer` di `components/`.

---

### Task 4: Bangun Modul Shared `ui/src/global_hud/` (Panels, Top Bar, Drawers, & `GlobalHud`) (Wave 2)

**Files (Kepemilikan Eksklusif):**
- Create: `ui/src/global_hud/top_bar.rs`
- Create: `ui/src/global_hud/drawers.rs`
- Create: `ui/src/global_hud/downloads_panel.rs`
- Create: `ui/src/global_hud/notifications_panel.rs`
- Create: `ui/src/global_hud/settings_panel.rs`
- Create: `ui/src/global_hud/mod.rs`

**Kontrak Interface:**
- Mengonsumsi: token `top_bar_ring_size()`, `downloads_chart_height()` dari Task 3; `NotificationState` bersih dari Task 1; `crate::play_ui_sfx` (akan dipasang di `ui/src/lib.rs` pada Wave 3 — sementara definisikan panggilan lewat `crate::play_ui_sfx` atau tunggu kompilasi penuh di Wave 3; pastikan semua modul `global_hud` bersih secara tipe terhadap kontrak Desain Plan Bagian 4.1–4.3).
- Menghasilkan:
  - `ui/src/global_hud/top_bar.rs`: `render_top_scrim(left_inset: Pixels, t: &DesignTokens) -> AnyElement`, `render_top_right_badges(active_download_count, download_progress, settings_update_count, notification_count, on_toggle_downloads, on_toggle_settings, on_toggle_notifications, t) -> AnyElement`, `format_clock_12h`, `proton_update_badge_count`, `app_update_badge_count`, `total_settings_update_badge_count`, `pending_download_count`, `compute_download_ring_progress`.
  - `ui/src/global_hud/drawers.rs`: `render_downloads_drawer(panel, anim_gen, closing, bottom_inset, on_close, t, cx)`, `render_settings_drawer(panel, anim_gen, closing, bottom_inset, on_close, t)`, `render_notifications_drawer(panel, anim_gen, closing, bottom_inset, on_close, t, cx)`.
  - `ui/src/global_hud/downloads_panel.rs`: `pub struct DownloadsPanel` (pindahan & rename dari `ui/src/dynamic_island/panels/downloads_panel.rs`, pakai `t.scale.downloads_chart_height()`).
  - `ui/src/global_hud/notifications_panel.rs`: `pub struct NotificationsPanel` (pindahan & rename dari `ui/src/gamepad_mode/notifications_panel.rs`; hapus tombol `Clear Active`, varian fokus `ClearActive`, dan seluruh referensi `active_toasts`; update unit test internalnya).
  - `ui/src/global_hud/settings_panel.rs`: `pub struct SettingsPanel` + `pub enum SettingsCategory` + `pub enum SettingsFocusZone` + `pub enum SettingsRow` (pindahan & rename dari `ui/src/gamepad_mode/settings_panel.rs`; hapus `PopupNotif`, `popup_notif_toggle`, `set_popup_notifications_enabled`; tambahkan `steamgriddb_api_key_input: Entity<TextInput>` + row `SettingsRow::SteamGridDbApiKey` + tombol `Save` & `Clear` di `SettingsCategory::General`, serta `is_editing_text(&self) -> bool`, `exit_text_edit(&mut self, window, cx) -> bool`, `text_input_focus_handles(&self, cx) -> Vec<FocusHandle>`, dan `save_steamgriddb_api_key(&mut self, clear: bool, cx)`).
  - `ui/src/global_hud/mod.rs`: `pub enum GlobalDrawer { Downloads, Settings, Notifications }` dan `pub struct GlobalHud` dengan kontrak penuh Desain Plan Bagian 4.2 (`new`, `set_mode_layout`, `set_interactions_blocked`, `active_drawer`, `is_drawer_open`, `open_drawer`, `toggle_drawer`, `close_drawer`, `reset_drawer_immediate`, `is_capturing_back`, `is_editing_text`, `has_inline_confirmation`, `stale_input_focus_handles`, `handle_escape`, `handle_gamepad_command`, accessors panel, `impl Render for GlobalHud` pass-through saat idle, pemilik tunggal `play_ui_sfx` untuk buka/tutup drawer).

**Langkah Implementasi (TDD):**
- [ ] **Langkah 1 (RED):** Tambahkan unit test di `ui/src/global_hud/{top_bar.rs, notifications_panel.rs, settings_panel.rs}`: verifikasi `total_settings_update_badge_count`, `format_clock_12h`, focus rows `NotificationsPanel` tanpa `ClearActive`, serta focus rows `SettingsPanel` kategori `General` memuat `SteamGridDbApiKey` dan tidak memuat `PopupNotif`.
- [ ] **Langkah 2 (GREEN):** Implementasikan seluruh 6 file di `ui/src/global_hud/` sesuai Kontrak Interface dan Batasan Global (tidak mengimpor dari `crate::gamepad_mode`, `crate::home_stage`, maupun `crate::library_view`).
- [ ] **Langkah 3 (Verifikasi Struktural):** Pastikan tidak ada import silang ke `crate::gamepad_mode` / `crate::dynamic_island` / `active_toasts` di `ui/src/global_hud/` via `rg -n "gamepad_mode|dynamic_island|active_toasts|popup_notif" ui/src/global_hud/` → Expected: 0 match. *(Kompilasi & eksekusi unit test `dolphin-ui` dijalankan segera setelah modul di-wire di Wave 3 Task 6.)*

**Kriteria Selesai:**
- Seluruh 6 file di `ui/src/global_hud/` lengkap, bersih dari ketergantungan ke `gamepad_mode`/`dynamic_island`, dan mematuhi seluruh kontrak Bagian 4.2 & 4.3 Desain Plan.

---

### Task 5: Bersihkan `SetupScreen`, `GamepadHintContext`, & Token `download_wizard/view.rs` (Wave 2)

**Files (Kepemilikan Eksklusif):**
- Modify: `ui/src/setup_screen/mod.rs`
- Modify: `ui/src/gamepad.rs`
- Modify: `ui/src/popups/download_wizard/view.rs`

**Kontrak Interface:**
- Mengonsumsi: `dolphin_setup_wizard::{SetupSubmitInput, validate_and_build_setup_patch}` dari Task 2; `t.scale.modal_scroll_max_height()` dari Task 3.
- Menghasilkan:
  - `SetupScreen::new(backend: Arc<dyn LauncherBackend>, session: Entity<SessionEntity>, cx: &mut Context<Self>) -> Self` (tanpa parameter `profile_store`, tanpa `name_input`/`info_profile`/avatar UI, fokus ke *Dolphin Proton*, *Default Install Dir*, *Default Prefix Dir*).
  - `GamepadHintContext::GlobalDrawer { editing_text: bool, has_inline_confirm: bool }` menggantikan `GamepadHintContext::DynamicIsland`.
  - `ui/src/popups/download_wizard/view.rs` memanggil `t.scale.modal_scroll_max_height()`.

**Langkah Implementasi (TDD):**
- [ ] **Langkah 1 (RED):** Perbarui unit test di `ui/src/gamepad.rs` (ganti `GamepadHintContext::DynamicIsland` → `GamepadHintContext::GlobalDrawer`) dan unit test di `ui/src/setup_screen/mod.rs` (bila ada) untuk `setup_focus_targets()` tanpa target profile/avatar.
- [ ] **Langkah 2 (GREEN):** Terapkan pembersihan pada `ui/src/setup_screen/mod.rs`, `ui/src/gamepad.rs`, dan ganti pemanggilan token di `ui/src/popups/download_wizard/view.rs:786`.
- [ ] **Langkah 3 (Verifikasi Struktural):** Jalankan `rg -n "UserProfile|PRESET_AVATAR|render_avatar_circle|DynamicIsland|island_history_max_height" ui/src/setup_screen/mod.rs ui/src/gamepad.rs ui/src/popups/download_wizard/view.rs` → Expected: 0 match.

**Kriteria Selesai:**
- `SetupScreen` tidak lagi mengimpor `dynamic_island` maupun `dolphin_user_profile`.
- `GamepadHintContext::GlobalDrawer` terdefinisi bersih dan `download_wizard/view.rs` memakai `modal_scroll_max_height()`.

---

### Task 6: Integrasi `RootShell`, `GamepadShell`, `app/`, & Hapus Total Crate/File Zombie (Wave 3)

**Files (Kepemilikan Eksklusif):**
- Delete: `crates/user-profile/` (seluruh direktori)
- Delete: `crates/dynamic-island/` (seluruh direktori)
- Delete: `ui/src/dynamic_island/` (seluruh direktori)
- Delete: `ui/src/notifications/` (seluruh direktori)
- Delete: `ui/src/gamepad_mode/drawers.rs`
- Delete: `ui/src/gamepad_mode/settings_panel.rs`
- Delete: `ui/src/gamepad_mode/notifications_panel.rs`
- Delete: `ui/tests/notification_island.rs`
- Delete: `ui/tests/island_panels.rs`
- Modify: `Cargo.toml`
- Modify: `ui/Cargo.toml`
- Modify: `app/Cargo.toml`
- Modify: `ui/src/lib.rs`
- Modify: `ui/src/entities/mod.rs`
- Modify: `ui/src/gamepad_mode/top_bar.rs`
- Modify: `ui/src/gamepad_mode/mod.rs`
- Modify: `ui/src/root_shell/mod.rs`
- Modify: `app/src/lib.rs`
- Modify: `app/src/main.rs`
- Modify: `app/src/window_lifecycle.rs`

**Kontrak Interface:**
- Mengonsumsi: seluruh modul `ui/src/global_hud/*` dari Task 4 dan `SetupScreen::new` / `GamepadHintContext::GlobalDrawer` dari Task 5.
- Menghasilkan:
  - `ui/src/lib.rs`: `pub mod global_hud;`, `pub struct UiSfxGlobal(pub Arc<UiSfxEngine>);`, `pub fn play_ui_sfx(cx: &gpui::App, kind: UiSfxKind)`.
  - `GamepadShell::new(...)` (standalone untuk test, `owns_local_hud = true`) dan `GamepadShell::new_with_global_hud(..., global_hud: Entity<GlobalHud>, cx)` (dipanggil `RootShell`, `owns_local_hud = false`).
  - `RootShell::new(backend, navigation, library, queue, session, cx)` & `RootShell::new_with_startup_policy(..., allow_startup_video, cx)` tanpa `profile_store`; `RootShell::global_hud(&self) -> &Entity<GlobalHud>`.
  - `dolphin_app::create_configured_session_state(log_dir: PathBuf, backend_label: &str) -> SessionState`.

**Langkah Implementasi (TDD):**
- [ ] **Langkah 1 (Wiring & Penghapusan Zombie):**
  - Hapus seluruh direktori & file zombie sesuai daftar Delete di atas.
  - Hapus `crates/user-profile` & `crates/dynamic-island` dari `Cargo.toml`, `ui/Cargo.toml`, dan `app/Cargo.toml`.
  - Perbarui `ui/src/lib.rs` (tambah `pub mod global_hud;`, `UiSfxGlobal`, `play_ui_sfx`; hapus `dynamic_island` & `notifications`) dan `ui/src/entities/mod.rs`.
  - Sederhanakan `ui/src/gamepad_mode/top_bar.rs` (hanya top-left brand logo + morph; re-export helper badge/clock dari `crate::global_hud::top_bar`).
  - Integrasikan `GamepadShell` di `ui/src/gamepad_mode/mod.rs` dengan `GlobalHud`: sinkronisasi idempoten `cx.observe(&global_hud, ...)`, anti *double SFX* pada transisi drawer, `set_interactions_blocked(is_morphing)`, dan guard `self.global_hud.read(cx).is_editing_text(cx)` di `on_key_down`.
  - Integrasikan `RootShell` di `ui/src/root_shell/mod.rs`: pasang `UiSfxGlobal`, buat 1x `GlobalHud`, panggil `GamepadShell::new_with_global_hud`, render `GlobalHud` di atas konten mode aktif & di bawah modal/dialog blocking pada kedua mode, pastikan `capture_key_down` hanya mendelegasikan `escape` ke `GlobalHud` saat `!has_dialog && active_popup == ActivePopup::None`, perbarui `dispatch_gamepad_command` (`PrevTab`→Downloads drawer, `NextTab`→Settings drawer, `GlobalHud` aktif), `build_hint_bar` (`GlobalDrawer`), `focus_active_overlay`, dan `stale_input_focus_handles`.
  - Perbarui `app/src/{lib.rs, main.rs, window_lifecycle.rs}` untuk menghapus `UserProfileStore` & `resolve_profile_dir`.
- [ ] **Langkah 2 (Verifikasi Kompilasi & Unit Tests):** Jalankan `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test --workspace --lib` → Expected: PASS (0 error, semua unit test crate + `ui` + `app` lulus).

**Kriteria Selesai:**
- `cargo test --workspace --lib` lulus 100%.
- Seluruh crate & file zombie terhapus permanen dari workspace.

---

### Task 7: Aktifkan UI Sound (`play_ui_sfx`) pada Seluruh Interaksi Classic Mode (Wave 4)

**Files (Kepemilikan Eksklusif):**
- Modify: `ui/src/home_stage/sidebar.rs`
- Modify: `ui/src/home_stage/home_overlays.rs`
- Modify: `ui/src/home_stage/install_context_menu.rs`
- Modify: `ui/src/library_view/mod.rs`
- Modify: `ui/src/popups/game_settings/mod.rs`
- Modify: `ui/src/popups/download_wizard/mod.rs`
- Modify: `ui/src/popups/add_local_game/mod.rs`
- Modify: `ui/src/popups/dialog_overlay.rs`

**Kontrak Interface:**
- Mengonsumsi: `crate::play_ui_sfx(cx, dolphin_ui_sfx::UiSfxKind)` dari Task 6.
- Pemetaan SFX konsisten dengan Gamepad Mode:
  - `Sidebar`: pilih game (`Move`), buka Library / Add Local Game / context menu (`Confirm`).
  - `HomeOverlaysView`: tombol Play (`Play`), Stop/Kill/Hide to Tray (`Back`), Check Update / Open Game Settings / Download / Install (`Confirm`).
  - `InstallContextMenu`: klik aksi item (`Confirm`), dismiss (`Back`).
  - `LibraryView`: klik kartu game / Download / Add Local Game (`Confirm`), pindah tab/filter (`Move`).
  - Modals (`GameSettingsModal`, `DownloadGameModal`, `AddLocalGameModal`, `DialogOverlay`): ganti tab (`Move`), simpan/konfirmasi/install (`Confirm`), batal/tutup (`Back`).

**Langkah Implementasi (TDD):**
- [ ] **Langkah 1 (GREEN):** Tambahkan panggilan `crate::play_ui_sfx(cx, UiSfxKind::...)` pada seluruh handler aksi/klik/navigasi Classic Mode di 8 file di atas tanpa mengubah tata letak UI maupun signature constructor.
- [ ] **Langkah 2 (Verifikasi):** Jalankan `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo clippy -p dolphin-ui --lib -- -D warnings` → Expected: PASS (0 warning).

**Kriteria Selesai:**
- Seluruh interaksi Classic Mode memanggil `play_ui_sfx` sesuai pemetaan tanpa warning dan tanpa mengubah tata letak Classic Mode.

---

### Task 8: Perbarui Integration Tests & Tambah `ui/tests/global_hud_classic.rs` (Wave 4)

**Files (Kepemilikan Eksklusif):**
- Modify: `app/tests/cli_and_startup.rs`
- Modify: `app/tests/startup_profile.rs`
- Modify: `ui/tests/store_and_assets.rs`
- Modify: `ui/tests/reactive_gpui.rs`
- Modify: `ui/tests/video_transition_overlay.rs`
- Modify: `ui/tests/gamepad_mode_ui.rs`
- Modify: `ui/tests/background_stage.rs`
- Create: `ui/tests/global_hud_classic.rs`

**Kontrak Interface:**
- Mengonsumsi: seluruh API publik hasil Task 1–6 (`GlobalHud`, `GlobalDrawer`, `SettingsPanel`, `NotificationsPanel`, `DownloadsPanel`, `RootShell`, `GamepadShell`, `SetupScreen`, `UiSfxGlobal`, `create_configured_session_state`).

**Langkah Implementasi (TDD):**
- [ ] **Langkah 1 (Update Test Eksisting):**
  - Perbarui `app/tests/{cli_and_startup.rs, startup_profile.rs}` (hapus `UserProfileStore` & `resolve_profile_dir`, sesuaikan signature `create_configured_session_state`).
  - Perbarui `ui/tests/store_and_assets.rs` (ganti `active_toasts()` → `notification_history()`).
  - Perbarui `ui/tests/reactive_gpui.rs` (hapus blok test `IslandMode`/`NotificationIsland`).
  - Perbarui `ui/tests/video_transition_overlay.rs` (hapus `UserProfileStore` dari `RootShell::new_with_startup_policy`).
  - Perbarui import `ui/tests/{gamepad_mode_ui.rs, background_stage.rs}` ke `dolphin_ui::global_hud::*` bila perlu dan pastikan 100% test Gamepad Mode lulus tanpa perubahan perilaku.
- [ ] **Langkah 2 (Buat `ui/tests/global_hud_classic.rs`):**
  Tulis integration test GPUI headless yang memverifikasi:
  1. `classic_mode_global_hud_opens_and_closes_all_three_drawers`: buka & tutup `GlobalDrawer::Settings`, `Downloads`, dan `Notifications` pada `RootShell` dalam Classic Mode (`displayed_gamepad_mode() == false`).
  2. `escape_closes_blocking_modal_and_dialog_before_global_drawer`: saat `GameSettingsModal` atau `DialogOverlay` terbuka di atas `Settings` drawer, `Esc` menutup modal/dialog lebih dulu sementara drawer tetap terbuka, lalu `Esc` berikutnya menutup drawer.
  3. `settings_panel_steamgriddb_api_key_save_clear_and_escape_exits_text_edit`: mengisi, menyimpan, dan menghapus `steamgriddb_api_key` di `SettingsPanel` (`SettingsCategory::General`), serta `Esc` saat `is_editing_text()` keluar mode edit tanpa menutup drawer.
  4. `setup_wizard_completes_without_profile_and_ui_sfx_global_syncs_toggle`: `SetupScreen` menyelesaikan setup tanpa profile, dan `UiSfxGlobal` terpasang di `RootShell` serta menyinkronkan `is_enabled()` saat `ui_sound_effects` berubah.
- [ ] **Langkah 3 (Verifikasi Penuh Workspace & Zero-Zombie Check):**
  1. `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test --workspace` → Expected: PASS (0 gagal).
  2. `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo clippy --workspace --all-targets -- -D warnings` → Expected: PASS (0 warning).
  3. `rg -n "dolphin-user-profile|dolphin_user_profile|dolphin-dynamic-island|dolphin_dynamic_island|NotificationIsland|GrabScrollContainer|popup_notifications_enabled|active_toasts|is_toast_blurred" Cargo.toml crates/ ui/ components/ app/` → Expected: 0 match.

**Kriteria Selesai:**
- Seluruh test workspace (`cargo test --workspace`) dan `cargo clippy --workspace --all-targets -- -D warnings` lulus 100%.
- Zero match untuk seluruh simbol zombie di codebase.
