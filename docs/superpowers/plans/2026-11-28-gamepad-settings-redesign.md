# Rombakan UI Settings Gamepad Mode Implementation Plan

> **For agentic workers:** Mode eksekusi default proyek ini adalah **Swarm-driven (`gemini-4-hydrogen-medium` + verifier `gemini-4-neon-high`)** mengikuti `superpowers:test-driven-development`, `superpowers:requesting-code-review`, dan `superpowers:verification-before-completion`. Langkah menggunakan format checkbox (`- [ ]`).

**Goal:** Mengganti Settings Drawer Gamepad Mode (yang saat ini meminjam `IslandSettingsPanel` 1-kolom) dengan komponen khusus `GamepadSettingsPanel` berbentuk **Compact Split-Pane Left Sidebar (`760px`)**, navigasi 2-zona (`Rail` ↔ `Content`) ramah D-Pad/Keyboard, kontrol konsol-native auto-save, 100% ikon SVG vektor asli, dan kartu Overview *Shared Prefix* (hapus data khusus per-game).

**Architecture:** Pisahkan UI Settings Gamepad Mode ke modul baru `ui/src/gamepad_mode/settings_panel.rs` yang berbagi state & validasi pure Rust dari `crates/launcher-settings`, sehingga `IslandSettingsPanel` milik Classic Mode tetap utuh tanpa regresi. Layout 2-kolom (`Rail 205px` sticky + `Panel Kontrol 555px` scrollable) dirender langsung di dalam `render_settings_drawer` (`760px`) dengan `FocusBoundsMap`, `focus_glow_shadow`, dan `scroll_rect_into_view`.

**Tech Stack:** Rust 2024, GPUI (`gpui-ce 0.3.0`), `dolphin-launcher-settings`, `dolphin-components` (`DesignTokens`), `dolphin-gamepad-ui-ctrl`, `RustEmbed` SVG assets.

**Spec:** [docs/superpowers/specs/2026-11-28-gamepad-settings-redesign-design.md](file:///home/budicuy/Dokumen/PROJEK/dolphin-launcher/docs/superpowers/specs/2026-11-28-gamepad-settings-redesign-design.md)

## Global Constraints

- Lebar Settings Sidebar Gamepad Mode adalah `760.0` px (`gamepad_settings_drawer_width_px`) dengan lebar Rail Kategori kiri `205.0` px (`gamepad_settings_rail_width_px`); tetap menempel tepi kiri (slide-in), bukan modal 84% atau layar penuh.
- ZERO emoji atau ikon teks (`<`, `>`, `-`, `+`, `✕`) pada UI Settings; seluruh ikon memakai SVG vektor murni di `assets/icons/` dengan ZERO tag `<text>`/`<tspan>`.
- Rail kategori kiri TIDAK memakai tanda chevron `>`, dan tidak ada teks `"Auto-save aktif"` maupun tombol `Save`/`Save Paths` manual.
- Folder picker wajib memakai `cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: false, .. })` bawaan GPUI — ZERO tambahan dependency crate baru (`rfd` dilarang).
- Prefix dengan `is_shared == true` wajib berupa kartu Overview read-only tanpa tombol Delete full prefix; aksi hapus hanya tersedia untuk data per-game (`DeleteGameInPrefix`) serta prefix legacy non-shared (`!is_shared`).
- Classic Mode (`IslandSettingsPanel` di `ui/src/dynamic_island/`) tidak boleh berubah perilaku atau mengalami regresi.
- ZERO raw `px(`, `hsla(`, `rgb(`, `rgba(` di luar `components/src/tokens.rs`, dan ZERO dead code / unused imports / unused assets (`cargo clippy --workspace --all-targets -- -D warnings` exit 0).

## Review Focus

1. **Nilai `Speed Limit` kustom non-preset dari Classic Mode (mis. `3000 KB/s`):** `format_speed_limit_label` menampilkan `"3000 KB/s"`, `step_speed_limit_kbps(3000, 1)` melompat ke `5120`, dan `step_speed_limit_kbps(3000, -1)` melompat ke `0` tanpa kehilangan/menimpa nilai sebelum user melangkah — dikunci di Task 1.
2. **Kategori tanpa baris fokus (mis. `Prefix Management` kosong):** Menekan `Right` / `Confirm` di `Rail` tetap menjaga `active_zone == Rail` sehingga pengguna tidak terjebak di zona kosong — dikunci di Task 2.
3. **`B`/`Esc` vs `Start`/`Tab` saat fokus di `Content` tanpa konfirmasi inline:** `B`/`Esc` mundur `Content -> Rail` lalu `Rail -> Close`, sedangkan `Start`/`Tab` langsung menutup `SettingsDrawer` — dikunci di Task 2 & Task 3.
4. **Banner konfirmasi hapus inline memblokir seluruh shortcut drawer:** `Start`/`Tab`/`X`/`N`/`Y`/`D` diblokir total saat `has_inline_confirmation() == true`, sementara `B`/`Esc` hanya membatalkan banner — dikunci di Task 2 & Task 3.
5. **Proteksi Shared Prefix (`is_shared == true`):** `focus_rows` tidak pernah mengandung target hapus full shared prefix, hanya `DeleteGameInPrefix` (dan `DeleteLegacyPrefix` bila `!is_shared`) — dikunci di Task 2.

---

### Task 1: Pure Stepper/Preset Helpers, Design Tokens, & Vector SVG Icons

**Files:**
- Modify: `crates/launcher-settings/src/lib.rs`
- Modify: `components/src/tokens.rs`
- Create: `assets/icons/minus.svg`
- Create: `assets/icons/chevron-left.svg`
- Create: `assets/icons/chevron-right.svg`

**Interfaces:**
- Consumes: `ScaleTokens` (`components/src/tokens.rs`)
- Produces:
  - `dolphin_launcher_settings::SPEED_LIMIT_PRESETS_KBPS: [u64; 6]` (`[0, 5_120, 10_240, 25_600, 51_200, 102_400]`)
  - `dolphin_launcher_settings::step_download_workers(current: u8, delta: i8) -> u8`
  - `dolphin_launcher_settings::step_speed_limit_kbps(current: u64, delta: i8) -> u64`
  - `dolphin_launcher_settings::format_speed_limit_label(kbps: u64) -> String`
  - `ScaleTokens::gamepad_settings_drawer_width_px = 760.0`
  - `ScaleTokens::gamepad_settings_rail_width_px = 205.0` & `ScaleTokens::gamepad_settings_rail_width(&self) -> Pixels`
  - Embedded assets: `"icons/minus.svg"`, `"icons/chevron-left.svg"`, `"icons/chevron-right.svg"`

- [ ] **Step 1: Tulis failing unit tests di `crates/launcher-settings/src/lib.rs` & `components/src/tokens.rs`**

Tambahkan test di `crates/launcher-settings/src/lib.rs`:
```rust
#[test]
fn step_download_workers_clamps_between_1_and_8() {
    assert_eq!(step_download_workers(1, -1), 1);
    assert_eq!(step_download_workers(6, 1), 7);
    assert_eq!(step_download_workers(8, 1), 8);
    assert_eq!(step_download_workers(0, 1), 2);
}

#[test]
fn step_and_format_speed_limit_handles_presets_and_custom_values() {
    assert_eq!(format_speed_limit_label(0), "Unlimited");
    assert_eq!(format_speed_limit_label(5_120), "5 MB/s");
    assert_eq!(format_speed_limit_label(102_400), "100 MB/s");
    assert_eq!(format_speed_limit_label(3_000), "3000 KB/s");

    assert_eq!(step_speed_limit_kbps(0, -1), 0);
    assert_eq!(step_speed_limit_kbps(0, 1), 5_120);
    assert_eq!(step_speed_limit_kbps(51_200, 1), 102_400);
    assert_eq!(step_speed_limit_kbps(102_400, 1), 102_400);
    // Custom Classic Mode value steps cleanly into neighboring presets
    assert_eq!(step_speed_limit_kbps(3_000, 1), 5_120);
    assert_eq!(step_speed_limit_kbps(3_000, -1), 0);
    assert_eq!(step_speed_limit_kbps(200_000, -1), 102_400);
    assert_eq!(step_speed_limit_kbps(200_000, 1), 102_400);
}
```
Di `components/src/tokens.rs`: perbarui assert `gamepad_settings_drawer_width_px == 760.0` dan tambahkan assert `gamepad_settings_rail_width_px == 205.0` serta `t.scale.gamepad_settings_rail_width() == px(205.0)`.

- [ ] **Step 2: Jalankan test untuk memastikan FAIL (TDD red)**

Run: `cargo test -p dolphin-launcher-settings -p dolphin-components`
Expected: FAIL (symbol `step_download_workers`, `step_speed_limit_kbps`, `format_speed_limit_label`, `gamepad_settings_rail_width` belum ada).

- [ ] **Step 3: Implementasikan helpers di `crates/launcher-settings/src/lib.rs`, tokens di `components/src/tokens.rs`, & buat 3 SVG vektor di `assets/icons/`**

1. Di `crates/launcher-settings/src/lib.rs`: implementasikan `SPEED_LIMIT_PRESETS_KBPS`, `step_download_workers`, `step_speed_limit_kbps`, dan `format_speed_limit_label`.
2. Di `components/src/tokens.rs`: ubah `gamepad_settings_drawer_width_px` menjadi `760.0`, tambah `pub gamepad_settings_rail_width_px: f32` (`205.0`) + `pub const fn gamepad_settings_rail_width(&self) -> Pixels`.
3. Buat `assets/icons/minus.svg`, `assets/icons/chevron-left.svg`, dan `assets/icons/chevron-right.svg` dengan `viewBox="0 0 24 24"`, `fill="none"`, `stroke="currentColor"`, `stroke-width="2"`, `stroke-linecap="round"`, `stroke-linejoin="round"` (ZERO `<text>`/`<tspan>`).

- [ ] **Step 4: Verifikasi test & clippy Task 1 PASS**

Run: `cargo test -p dolphin-launcher-settings -p dolphin-components && cargo clippy -p dolphin-launcher-settings -p dolphin-components --all-targets -- -D warnings`
Expected: PASS (exit 0, 0 warnings).

---

### Task 2: Komponen `GamepadSettingsPanel` (Split-Pane 2-Zona, Auto-Save, & Shared Prefix Overview)

**Files:**
- Create: `ui/src/gamepad_mode/settings_panel.rs`

**Interfaces:**
- Consumes:
  - Task 1: `SPEED_LIMIT_PRESETS_KBPS`, `step_download_workers`, `step_speed_limit_kbps`, `format_speed_limit_label`, `ScaleTokens::gamepad_settings_rail_width()`, `"icons/minus.svg"`, `"icons/chevron-left.svg"`, `"icons/chevron-right.svg"`
  - Existing: `LauncherSettingsState`, `after_launch_options`, `delete_game_in_prefix_warning_message`, `delete_prefix_warning_message`, `SessionEntity`, `LibraryEntity`, `LauncherBackend`, `crate::gamepad::{FocusBoundsMap, focus_glow_shadow, new_focus_bounds_map, record_focus_bounds, scroll_handle_by_gamepad, scroll_rect_into_view, should_show_focus_ring}`, `dolphin_components::{DesignTokens, ThemeExt, ToggleSwitch}`
- Produces:
  - `pub enum SettingsCategory { General, Downloads, Storage, Proton, Prefixes }` (`ALL: [Self; 5]`, `label()`, `description()`, `icon_path()`)
  - `pub enum SettingsFocusZone { Rail, Content }`
  - `pub enum GamepadSettingsRow { GamepadModeUi, UiSoundEffects, AccentTheme, AfterLaunch, PopupNotif, DownloadWorkers, SpeedLimit, AllowWhilePlaying, DefaultInstallDir, DefaultPrefixDir, ProtonCheckUpdate, ProtonInstallOrUpdate, ProtonRepair, DeleteGameInPrefix(String, String), DeleteLegacyPrefix(String) }`
  - `pub struct GamepadSettingsPanel` dengan method publik:
    - `pub fn new(backend: Arc<dyn LauncherBackend>, library: Entity<LibraryEntity>, session: Entity<SessionEntity>, cx: &mut Context<Self>) -> Self`
    - `pub fn active_category(&self) -> SettingsCategory`
    - `pub fn active_zone(&self) -> SettingsFocusZone`
    - `pub fn has_inline_confirmation(&self) -> bool`
    - `pub fn is_capturing_back(&self) -> bool` (`self.has_inline_confirmation() || self.active_zone == SettingsFocusZone::Content`)
    - `pub fn dismiss_back_capture(&mut self, cx: &mut Context<Self>) -> bool` (batalkan konfirmasi inline jika aktif, atau mundur `Content -> Rail` jika di `Content`)
    - `pub fn on_drawer_opened(&mut self, cx: &mut Context<Self>)` (set `active_zone = Rail`, `pending_scroll_to_focus = false`, reset scroll ke `0.0`)
    - `pub fn reset_state(&mut self)` (reset ke `General`, `Rail`, clear focus & inline confirmation)
    - `pub fn focus_rows(&self, cx: &App) -> Vec<GamepadSettingsRow>`
    - `pub fn handle_gamepad_command(&mut self, cmd: GamepadCommand, window: &mut Window, cx: &mut Context<Self>) -> bool`

- [ ] **Step 1: Implementasikan `GamepadSettingsPanel` di `ui/src/gamepad_mode/settings_panel.rs` beserta unit tests lengkap**

Rincian implementasi yang wajib dipenuhi sesuai Spec:
1. **Layout 2-Kolom di `Render::render`:**
   - Root `.size_full().flex().flex_row().min_h_0()`:
     - **Kiri (Sticky Rail):** `.w(t.scale.gamepad_settings_rail_width()).flex_shrink_0().h_full().border_r_1().border_color(t.colors.border_divider).p(t.scale.space_md()).flex().flex_col().gap(t.scale.space_xs())`. Tiap kategori merender `svg().path(cat.icon_path()).size(t.scale.icon_sm())` + label teks — **TANPA chevron `>`**. Item aktif memakai latar `t.colors.accent_soft` & border aksen; bila `should_show_focus_ring(cx) && active_zone == Rail && cat == active_category`, tambahkan `.border_2().border_color(t.colors.border_focus).shadow(focus_glow_shadow(&t))`.
     - **Kanan (Scrollable Category Content):** `.flex_1().min_w_0().h_full().overflow_y_scroll().track_scroll(&self.scroll_handle).p(t.scale.space_lg()).flex().flex_col().gap(t.scale.space_md())`. Header kategori memakai ikon SVG + judul + deskripsi singkat — **TANPA teks `"Auto-save aktif"`**.
2. **Kontrol Auto-Save Senyap per Kategori:**
   - *General & UI:* `GamepadModeUi` (`ToggleSwitch`), `UiSoundEffects` (`ToggleSwitch`), `AccentTheme` (5 swatch bulat klik & `←`/`→`), `AfterLaunch` (3 pill `System Tray`/`Keep Open`/`Exit Launcher`), `PopupNotif` (`ToggleSwitch`).
   - *Downloads:* `DownloadWorkers` (stepper `icons/minus.svg` · nilai · `icons/plus.svg`, auto-save via `backend.update_global_settings`), `SpeedLimit` (`icons/chevron-left.svg` · `format_speed_limit_label(...)` · `icons/chevron-right.svg`, auto-save), `AllowWhilePlaying` (`ToggleSwitch`).
   - *Paths & Storage:* `DefaultInstallDir` & `DefaultPrefixDir` — tampilkan path monospaced/clean + tombol `Browse` (`icons/folder.svg`); saat diklik atau `Confirm`, panggil `cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some(...) })`, lalu simpan otomatis ke backend via `LauncherSettingsState::build_file_paths_patch`.
   - *Dolphin Proton:* Kartu status runtime di atas (versi terpasang/latest, status badge, lokasi, progress bar jika operasi aktif) + baris aksi kondisional (`ProtonCheckUpdate`, `ProtonInstallOrUpdate`, `ProtonRepair`) + catatan bila game sedang berjalan.
   - *Prefix Management:*
     - Setiap `pfx` dengan `pfx.is_shared`: render **Kartu Overview read-only** (`icons/layers.svg`, nama prefix, badge `"{} Games · {}"`, path, deskripsi singkat) — **TANPA tombol Delete full prefix**!
     - Section `PER-GAME PREFIX DATA`: setiap `install_id` di `pfx.used_by_install_ids` dirender sebagai baris dengan nama game (lookup `library.read(cx).installs` berdasarkan `install_id`, fallback ke `install_id`) + tombol `Delete Data` (`icons/trash.svg`, tone `Danger`).
     - Jika ada prefix `!pfx.is_shared`, render section `LEGACY PREFIXES` dengan baris `DeleteLegacyPrefix(pfx.name)`.
     - Banner konfirmasi inline di bagian bawah dengan 2 tombol (`Cancel` | `Yes, Delete Data` / `Yes, Delete Prefix`) + `focus_glow_shadow` pada tombol terpilih.
3. **Navigasi 2-Zona (`Rail` ↔ `Content`) & Auto-Scroll:**
   - Evaluasi `pending_scroll_to_focus` sebelum `self.focus_bounds.borrow_mut().clear()` di awal `render`, dan reset `self.pending_scroll_to_focus = false` segera ketika `scroll_rect_into_view` mengembalikan `true` (anti double-scroll overshoot!).
   - Terapkan seluruh aturan input §4.5 Spec (termasuk: kategori kosong di `Rail` tidak masuk ke `Content`, `Left` di kontrol non-horizontal kembali ke `Rail`, `Left`/`Right` di kontrol horizontal ubah nilai + auto-save, `Back` di `Content` mundur ke `Rail`, `Back` saat konfirmasi inline membatalkan konfirmasi, `ScrollY` scroll konten kanan).
4. **Unit Tests di `settings_panel.rs`:**
   - `rail_navigation_switches_categories_and_blocks_entering_empty_prefix_content`
   - `content_back_returns_to_rail_and_inline_confirm_traps_navigation`
   - `shared_prefix_has_no_full_delete_target_only_per_game_delete`
   - `horizontal_controls_step_workers_and_speed_limit_and_persist`
   - `all_settings_svg_icons_exist_and_have_no_text_tags` (cek 3 ikon baru + semua ikon kategori di `DolphinAssets`!)

- [ ] **Step 2: Verifikasi syntax & zero raw tokens di `settings_panel.rs`**

Pastikan ZERO raw `px(`/`hsla(`/`rgb(`/`rgba(` dan ZERO emoji/karakter ikon teks di `ui/src/gamepad_mode/settings_panel.rs`. (Compile & test penuh menyatu bersama Task 3).

---

### Task 3: Wiring `drawers.rs`, `gamepad_mode/mod.rs`, & Integration Tests (`gamepad_mode_ui.rs`)

**Files:**
- Modify: `ui/src/gamepad_mode/drawers.rs`
- Modify: `ui/src/gamepad_mode/mod.rs`
- Modify: `ui/tests/gamepad_mode_ui.rs`

**Interfaces:**
- Consumes: Task 2 (`GamepadSettingsPanel`, `SettingsCategory`, `SettingsFocusZone`, `GamepadSettingsRow`)
- Produces:
  - `render_settings_drawer(panel: &Entity<GamepadSettingsPanel>, anim_gen: usize, closing: bool, on_close: ..., t: &DesignTokens)` (tanpa wrapper scroll luar agar Rail kiri sticky!)
  - `GamepadShell` memakai `settings_panel: Entity<GamepadSettingsPanel>`, membedakan `is_capturing_back()` (untuk `Back`/`Esc`) vs `has_inline_confirmation()` (untuk `Start`/`Tab`/`X`/`N`/`Y`/`D`), serta memanggil `on_drawer_opened` saat `SettingsDrawer` dibuka.

- [ ] **Step 1: Perbarui `ui/src/gamepad_mode/drawers.rs`**

1. Ganti tipe parameter `render_settings_drawer` dari `&Entity<IslandSettingsPanel>` menjadi `&Entity<GamepadSettingsPanel>` (hapus import `IslandSettingsPanel` yang tidak terpakai dan hapus parameter `cx` jika tidak dibutuhkan lagi!).
2. Pada `gamepad-settings-drawer-sheet`:
   - Tetap `.w(t.scale.gamepad_settings_drawer_width()).h_full()` (sekarang `760px`), dengan header `Settings` + tombol close (`icons/x.svg`) yang dipisahkan garis bawah `.border_b_1().border_color(t.colors.border_divider)` dan body `.flex_1().min_h_0().w_full().child(panel.clone())` (tanpa `.overflow_y_scroll()` luar agar Rail kategori kiri tetap diam saat Panel Kontrol kanan di-scroll!).

- [ ] **Step 2: Perbarui `ui/src/gamepad_mode/mod.rs`**

1. Export `pub mod settings_panel;` dan ganti `IslandSettingsPanel` → `GamepadSettingsPanel` pada `GamepadShell` (inisialisasi dengan `GamepadSettingsPanel::new(Arc::clone(&backend), library.clone(), session.clone(), cx)`).
2. Di `reset_overlays`: panggil `self.settings_panel.update(cx, |p, _| p.reset_state())`.
3. Saat `SettingsDrawer` dibuka (`OpenSettingsDrawer` dari gamepad, keyboard `Tab`, maupun klik Guide Bar): panggil `self.settings_panel.update(cx, |p, cx| p.on_drawer_opened(cx))` agar fokus awal rapi di Rail.
4. Di `handle_gamepad_command`:
   ```rust
   GamepadSurface::SettingsDrawer => {
       let panel = self.settings_panel.read(cx);
       if cmd == GamepadCommand::Back {
           panel.is_capturing_back()
       } else {
           panel.has_inline_confirmation()
       }
   }
   ```
   Sehingga `B` di zona `Content` mundur ke `Rail`, `B` di `Rail` menutup drawer, sedangkan `Start` / `Y` / `X` langsung menutup atau berpindah drawer (kecuali saat `has_inline_confirmation()` aktif!).
5. Di `on_key_down`: hapus pengecekan `self.settings_panel.read(cx).is_editing_text()` (karena `GamepadSettingsPanel` tidak punya text input 2-tahap!), pertahankan guard `settings_confirming = surface == SettingsDrawer && settings_panel.read(cx).has_inline_confirmation()` untuk `"tab"`, `"d"`, `"n"`, dan pertahankan `handle_escape` memakai `settings_panel.dismiss_back_capture(cx)` (mundur `Content -> Rail` dulu sebelum menutup drawer!).
6. Pastikan tidak ada import/field dead code tersisa di `gamepad_mode/mod.rs`.

- [ ] **Step 3: Tambah & perbarui integration tests di `ui/tests/gamepad_mode_ui.rs`**

Tambahkan integration tests menyeluruh:
1. `settings_drawer_two_zone_rail_content_navigation_and_back_vs_tab_close`:
   - Buka Settings dari Detail → fokus di `Rail` (`General`).
   - `Down` pindah kategori ke `Downloads` → `Right` masuk ke `Content` → `Back` (`B`/`Esc`) mundur ke `Rail` (surface tetap `SettingsDrawer`!) → `Right` masuk `Content` lagi → `Submit` (`Start`) atau `Tab` langsung menutup ke `Detail`!
   - Buka lagi → `Back` langsung dari `Rail` menutup kembali ke `Detail`!
2. `settings_drawer_shared_prefix_overview_only_allows_per_game_delete_and_blocks_shortcuts_on_confirm`:
   - Buka Settings → pindah ke `Prefixes` → pastikan tidak ada target hapus full `SHARED` prefix, hanya `DeleteGameInPrefix`.
   - Aktifkan `DeleteGameInPrefix` → `has_inline_confirmation() == true` → `Submit`/`Tab`/`D`/`N` diblokir → `Back` membatalkan konfirmasi tanpa keluar dari `SettingsDrawer`.

- [ ] **Step 4: Verifikasi Penuh Workspace (Clippy + Full Test Suite + Design Token Audit)**

Run:
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo test --workspace`
Expected: EXIT 0, 0 warnings, semua test lulus, ZERO raw `px(`/`hsla(`/`rgb(`/`rgba(` di file `ui/src/` yang dibuat/diubah.
