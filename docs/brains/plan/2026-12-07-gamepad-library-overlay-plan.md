# Gamepad Library Overlay — Writing Plan

> **Untuk eksekutor:** Jalankan rencana ini menggunakan skill `swarm-executor` (Worker Neon Low/Medium, Verifier Neon High, terisolasi di `.worktree/gamepad-library-overlay`). Jangan commit ke branch `main`/`master`. Seluruh 10 file UI polish yang belum di-commit di working tree `main` dibawa ke `.worktree/gamepad-library-overlay` sebagai commit awal agar `main` tetap bersih dan semua perubahan digabung ke `v0.8.0`.

**Tujuan:** Menghadirkan akses halaman Library di dalam Mode Gamepad dengan me-reuse `LibraryView` Desktop sebagai `GamepadSurface::LibraryOverlay`, lengkap dengan animasi buka/tutup *fade + slide-up*, navigasi gamepad 2D penuh, shortcut gamepad `Select/Back` (`OpenContextMenu`) & keyboard `L`, prompt `LIBRARY` di Guide Bar, serta dukungan `AddLocalGameModal` pada Layer 3.
**Arsitektur:** Menambahkan `GamepadSurface::LibraryOverlay` sebagai surface *sibling* setara 3 drawer `GlobalHud` di `crates/gamepad-ui-ctrl`, menanam `Entity<LibraryView>` ber-mode overlay di dalam `GamepadShell` dengan animasi 180ms (*ease-out cubic*) dan ruang bawah seukuran Guide Bar, serta menambahkan proteksi `ActivePopup::AddLocalGame` di `RootShell` cabang Mode Gamepad.
**Tech Stack:** Rust (`edition 2024`), GPUI (`gpui-ce 0.3.0`), `cargo test`, `cargo clippy`, linker `lld` (`CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld"`).
**Referensi Desain:** [2026-12-07-gamepad-library-overlay-design.md](file:///home/budicuy/Dokumen/PROJEK/PROJEK/dolphin-launcher/docs/brains/design/2026-12-07-gamepad-library-overlay-design.md)

## Batasan Global
- **Reuse UI Desktop (Pendekatan A):** Wajib me-reuse `LibraryView` eksisting; dilarang membuat desain tampilan Library terpisah khusus Mode Gamepad.
- **Tetap di Mode Gamepad:** Memilih game dari `LibraryOverlay` wajib menutup overlay dan membuka **Detail Game Mode Gamepad** — dilarang keluar ke Mode Desktop (`nav.show_game_stage()` tidak boleh dipanggil saat `gamepad_overlay_mode == true`).
- **Tidak Merusak Mode Desktop / Classic:** Perilaku `LibraryView` pada Mode Desktop dan mapping `OpenContextMenu` di Classic Mode tidak boleh berubah.
- **Konvensi Aset SVG:** Reuse `assets/icons/input/gp-back.svg` untuk tombol gamepad Select/Back (`GuideIcon::GpSelect`), dan buat `assets/icons/input/key-l.svg` baru dengan `<path>` murni bebas tag `<text>` dan warna `currentColor`.
- **Anti-Bocor Input & Fokus:** Saat `search_input` sedang diedit (baik via Two-Stage Edit gamepad maupun klik mouse), tombol `B`/`Esc` hanya keluar dari edit input dan mengembalikan fokus ke `GamepadShell::focus_handle`, serta tombol keyboard `"l"` tidak boleh men-toggle overlay saat user mengetik di input teks mana pun.
- **Anti-Macet Morph Timer:** Membuka Detail Game dari `LibraryOverlay` wajib memakai helper bersama dengan `EnterDetail` yang memanggil `start_morph_timer(false, cx)` agar `morph_phase` tidak macet di `CardMorphPhase::Expanding`.
- **Linker Wajib:** Semua perintah `cargo` di workspace ini wajib menyertakan `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld"`.
- **Kebijakan Git:** Worker di `.worktree` dilarang menjalankan `git commit` atau `changelog`; seluruh commit dikelola Koordinator secara sekuensial pasca-`[done]`.

## Fokus Verifikasi
1. **State Machine & Pola *Sibling*:** `OpenContextMenu` membuka `LibraryOverlay` dari `Home`, `Detail`, maupun 3 drawer `GlobalHud`; `Submit`/`CheckUpdate`/`OpenSettings` dari `LibraryOverlay` langsung beralih ke drawer tujuan; `Back` saat `embedded_capturing_back == true` mendelegasikan `DelegateToLibrary(Back)` tanpa menutup overlay.
2. **Pemilihan Game & Morph Timer:** Memilih game di `LibraryOverlay` (klik mouse maupun `A`/`Enter`) menutup overlay dan membuka Detail Game Mode Gamepad lengkap dengan `start_morph_timer(false, cx)` (input tidak macet setelahnya); memilih game yang sama saat `return_surface == Detail` hanya menutup overlay tanpa morph ulang.
3. **Edge Case `SearchInput` (Mouse & Gamepad) + Keyboard `"l"`:** Klik mouse maupun `A`/`Enter` pada `Search games...` membuat `is_capturing_back(window, cx) == true`; menekan `Esc`/`B` keluar dari edit tanpa menutup `LibraryOverlay` dan mengembalikan fokus ke `GamepadShell::focus_handle`; mengetik huruf `l` di dalam search input tidak menutup `LibraryOverlay`.
4. **Proteksi `AddLocalGameModal` Layer 3 di Mode Gamepad:** Saat `ActivePopup::AddLocalGame` terbuka di Mode Gamepad, modal ter-render di Layer 3, tombol `Esc` menutup modal (bukan `LibraryOverlay` di belakangnya), dan `GamepadCommand::Back` menutup modal sementara command gamepad lain dikonsumsi agar tidak bocor ke `GamepadShell`.
5. **Validasi SVG & Ruang Bawah Guide Bar:** `all_input_svgs_are_embedded_valid_and_free_of_text_tags` lulus untuk `gp-back.svg` & `key-l.svg`, prompt `LIBRARY` muncul di `Home`/`Detail`, prompt `CLOSE` muncul di `LibraryOverlay`, dan baris kartu bawah `LibraryOverlay` memiliki ruang bawah `gamepad_guide_bar_height()`.

## Peta Gelombang (Wave)
- **Wave 1 (Paralel — 3 Task, kepemilikan file eksklusif):**
  - Task 1 (`crates/gamepad-ui-ctrl/src/lib.rs`)
  - Task 2 (`assets/icons/input/key-l.svg`, `ui/src/library_view/mod.rs`)
  - Task 3 (`ui/src/root_shell/mod.rs`)
- **Wave 2 (Paralel setelah Wave 1 selesai — 2 Task, kepemilikan file eksklusif):**
  - Task 4 (`ui/src/gamepad_mode/guide_bar.rs`)
  - Task 5 (`ui/src/gamepad_mode/mod.rs`)

---

### Task 1: State Machine `LibraryOverlay` di `gamepad-ui-ctrl` (Wave 1)

**Files (Kepemilikan Eksklusif):**
- Modify: `crates/gamepad-ui-ctrl/src/lib.rs`
- Test: `crates/gamepad-ui-ctrl/src/lib.rs` (modul `#[cfg(test)] mod tests`)

**Kontrak Interface:**
- Mengonsumsi: `GamepadCommand`, `GamepadActionResult`, `UiSfxKind`, `toggle_drawer(...)` di `crates/gamepad-ui-ctrl/src/lib.rs`.
- Menghasilkan:
  - Variant baru `GamepadSurface::LibraryOverlay`.
  - Variant baru `GamepadUiEffect::OpenLibraryOverlay`, `GamepadUiEffect::CloseLibraryOverlay`, `GamepadUiEffect::DelegateToLibrary(GamepadCommand)`.
  - Method `pub fn toggle_library_overlay(&mut self, open: bool) -> GamepadActionResult` (mendelegasikan ke `self.toggle_drawer(GamepadSurface::LibraryOverlay, open, GamepadUiEffect::OpenLibraryOverlay, GamepadUiEffect::CloseLibraryOverlay)`).
  - Penanganan di `handle_command(&mut self, cmd: GamepadCommand, game_count: usize, embedded_capturing_back: bool) -> GamepadActionResult`:
    - Dari `Home`, `Detail` (saat `!embedded_capturing_back`), `DownloadsDrawer`, `SettingsDrawer` (saat `!embedded_capturing_back`), `NotificationsDrawer`: `GamepadCommand::OpenContextMenu` memanggil `self.toggle_library_overlay(true)`.
    - Dari `LibraryOverlay`:
      - `GamepadCommand::Back` jika `embedded_capturing_back` → `GamepadActionResult::none_sfx(GamepadUiEffect::DelegateToLibrary(GamepadCommand::Back))` (atau `GamepadActionResult::effect_only(...)` mengikuti pola `SettingsDrawer`).
      - `GamepadCommand::Back` atau `GamepadCommand::OpenContextMenu` jika `!embedded_capturing_back` → `self.toggle_library_overlay(false)`.
      - `GamepadCommand::Submit` / `CheckUpdate` / `OpenSettings` jika `!embedded_capturing_back` → pola *sibling* membuka `SettingsDrawer` / `DownloadsDrawer` / `NotificationsDrawer` lewat `toggle_*_drawer(true)`.
      - `GamepadCommand::Navigate(_)` / `Confirm` / `ScrollY(_)` → mendelegasikan `GamepadUiEffect::DelegateToLibrary(cmd)`.

**Langkah Implementasi (TDD):**
- [ ] **Langkah 1 (RED):** Tambah unit test di `crates/gamepad-ui-ctrl/src/lib.rs`:
  - `open_context_menu_opens_library_overlay_from_home_detail_and_drawers`
  - `library_overlay_back_and_select_close_to_return_surface`
  - `library_overlay_back_delegates_when_capturing_back`
  - `library_overlay_sibling_drawer_shortcuts_switch_directly`
  - `library_overlay_delegates_navigation_confirm_and_scroll`
  - Serta perbarui 2 test eksisting yang sebelumnya meng-assert `OpenContextMenu` menghasilkan `none()`: `home_ignores_legacy_context_menu_and_bumpers` dan `uninstalled_game_detail_locks_tabs_to_overview_with_no_sfx`.
- [ ] **Langkah 2 (Verifikasi RED):** Jalankan `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test -p dolphin-gamepad-ui-ctrl` → Expected: FAIL (kompilasi/assertion gagal karena variant `LibraryOverlay` belum ada).
- [ ] **Langkah 3 (GREEN):** Implementasikan `GamepadSurface::LibraryOverlay`, `GamepadUiEffect::{OpenLibraryOverlay, CloseLibraryOverlay, DelegateToLibrary}`, `toggle_library_overlay`, dan pembaruan `handle_command` + `is_detail_underlying()` / helper terkait di `crates/gamepad-ui-ctrl/src/lib.rs`.
- [ ] **Langkah 4 (Verifikasi GREEN):** Jalankan `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test -p dolphin-gamepad-ui-ctrl` → Expected: PASS (0 gagal).

**Kriteria Selesai:**
- Semua unit test di `dolphin-gamepad-ui-ctrl` lulus 100% termasuk 5 test baru dan 2 test eksisting yang diperbarui.
- `cargo clippy -p dolphin-gamepad-ui-ctrl --all-targets -- -D warnings` menghasilkan 0 warning.

---

### Task 2: Aset `key-l.svg` & Navigasi Gamepad 2D di `LibraryView` (Wave 1)

**Files (Kepemilikan Eksklusif):**
- Create: `assets/icons/input/key-l.svg`
- Modify: `ui/src/library_view/mod.rs`
- Test: `ui/src/library_view/mod.rs` (modul `#[cfg(test)] mod tests`)

**Kontrak Interface:**
- Mengonsumsi: `dolphin_gamepad::GamepadCommand`, `dolphin_gamepad::NavDir`, `crate::gamepad::{TwoStageEditState, apply_gamepad_focus_ring}`, `dolphin_components::theme::Theme`, `gpui::ScrollHandle`.
- Menghasilkan:
  - File SVG `assets/icons/input/key-l.svg` (ukuran/style konsisten dengan `assets/icons/input/key-d.svg` dan `key-n.svg`, keycap rounded rect + huruf `L` dari `<path>`, **tanpa tag `<text>`**, memakai `currentColor`).
  - Tipe publik di `ui/src/library_view/mod.rs`:
    ```rust
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub enum LibraryFocusTarget {
        AddLocalGame,
        SearchInput,
        Filter(LibraryFilter),
        ClearSearch,
        Card(usize),
    }

    pub type LibraryGameSelectCallback =
        Rc<dyn Fn(Option<InstallId>, String, &mut Window, &mut App)>;
    ```
  - Method publik di `LibraryView`:
    - `pub fn new_for_gamepad_overlay(backend: Arc<dyn LauncherBackend>, library: Entity<LibraryEntity>, navigation: Entity<NavigationEntity>, on_game_selected: LibraryGameSelectCallback, cx: &mut Context<Self>) -> Self`
    - `pub fn reset_for_overlay_open(&mut self, cx: &mut Context<Self>)` — mereset query search (`""`), filter ke `LibraryFilter::All`, `search_edit_state` keluar dari edit, scroll ke atas (`offset(point(px(0.0), px(0.0)))`), dan fokus awal ke `Card(0)` (jika ada item) atau `AddLocalGame` (jika kosong).
    - `pub fn clear_gamepad_focus(&mut self, cx: &mut Context<Self>)` — menghapus fokus gamepad & keluar dari edit state.
    - `pub fn is_capturing_back(&self, window: &Window, cx: &App) -> bool` — `true` jika `self.search_edit_state.is_editing()` ATAU `self.search_input.read(cx).focus_handle(cx).is_focused(window)` (menangkap fokus via gamepad maupun klik mouse).
    - `pub fn handle_gamepad_command(&mut self, cmd: GamepadCommand, window: &mut Window, cx: &mut Context<Self>) -> bool`:
      - Jika `cmd == GamepadCommand::Back` dan `self.is_capturing_back(window, cx)` → keluar dari `search_edit_state`, blur/lepas fokus `search_input`, return `true`.
      - Jika sedang editing `search_input` dan `cmd` bukan `Back` → return `true` (konsumsi agar tidak menggerakkan fokus di belakang).
      - `Navigate(dir)`: navigasi 2D antar baris `[AddLocalGame]`, `[SearchInput, Filter(All), Filter(Installed), Filter(Local), Filter(Catalog)]`, `[ClearSearch]` (bila empty state dengan query non-kosong), dan baris grid card sesuai `self.last_grid_cols`, diikuti auto-scroll via `ScrollHandle` + `focus_bounds`.
      - `Confirm`: mengeksekusi target fokus (`AddLocalGame` → `nav.open_popup(ActivePopup::AddLocalGame)`; `SearchInput` → masuk Two-Stage Edit & fokuskan `search_input`; `Filter(f)` → set filter & clamp fokus; `ClearSearch` → reset search & clamp fokus; `Card(idx)` → panggil `on_game_selected` bila `gamepad_overlay_mode == true`).
      - `ScrollY(delta)`: menggulir `ScrollHandle` vertikal.
  - Penyesuaian layout saat `gamepad_overlay_mode == true`:
    - `sidebar_w = 0.0` saat menghitung `compute_library_grid_layout`.
    - Klik mouse pada card game saat `gamepad_overlay_mode == true` juga memanggil `on_game_selected` (bukan `nav.show_game_stage()`).
    - Padding bawah konten scroll menyertakan ruang tambahan agar baris card paling bawah nyaman terlihat di atas Guide Bar.
    - Fokus visual menggunakan helper global (`apply_gamepad_focus_ring` / `border_focus` + `focus_glow_shadow`).

**Langkah Implementasi (TDD):**
- [ ] **Langkah 1 (RED):** Buat `assets/icons/input/key-l.svg` (mengikuti struktur `key-d.svg`), lalu tulis unit test murni di `ui/src/library_view/mod.rs`:
  - `library_focus_rows_include_header_filters_and_card_grid_rows`
  - `library_focus_2d_navigation_moves_across_rows_and_clamps_columns`
  - `library_focus_empty_state_with_query_exposes_clear_search_row`
  - `library_focus_clamps_out_of_bounds_card_index_on_filter_change`
- [ ] **Langkah 2 (Verifikasi RED):** Jalankan `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test -p dolphin-ui library_view --lib` → Expected: FAIL (helper navigasi 2D & `LibraryFocusTarget` belum ada).
- [ ] **Langkah 3 (GREEN):** Implementasikan `LibraryFocusTarget`, `LibraryGameSelectCallback`, helper navigasi 2D (`build_library_focus_rows`, `step_library_focus_2d`, `clamp_library_focus`), `new_for_gamepad_overlay`, `reset_for_overlay_open`, `clear_gamepad_focus`, `is_capturing_back`, `handle_gamepad_command`, auto-scroll, dan fokus visual pada `ui/src/library_view/mod.rs`.
- [ ] **Langkah 4 (Verifikasi GREEN):** Jalankan `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test -p dolphin-ui library_view --lib` → Expected: PASS (0 gagal).

**Kriteria Selesai:**
- `assets/icons/input/key-l.svg` valid, bebas `<text>`, memakai `currentColor`.
- Mode Desktop (`LibraryView::new`) tidak berubah perilakunya.
- Semua unit test `library_view` lulus dan `cargo clippy -p dolphin-ui --lib -- -D warnings` 0 warning.

---

### Task 3: Dukungan Layer 3, Guard `Escape`, & Intercept Gamepad `AddLocalGameModal` di `RootShell` (Wave 1)

**Files (Kepemilikan Eksklusif):**
- Modify: `ui/src/root_shell/mod.rs`
- Test: `ui/src/root_shell/mod.rs` (modul `#[cfg(test)] mod tests`)

**Kontrak Interface:**
- Mengonsumsi: `ActivePopup::AddLocalGame`, `self.add_local_game_modal`, `GamepadCommand`, `NavigationEntity::close_popup`.
- Menghasilkan:
  - Helper murni yang mudah diuji: `fn is_gamepad_top_modal(nav: &NavigationEntity) -> bool` (mengembalikan `true` jika `!nav.dialog_queue.is_empty() || matches!(nav.popup, ActivePopup::DownloadGame { .. } | ActivePopup::AddLocalGame)`).
  - Di `RootShell::on_key_down` (`event.keystroke.key == "escape"` cabang `this.is_gamepad_mode_ui(cx)`): gunakan `is_gamepad_top_modal(nav)` agar tombol `Esc` menutup `AddLocalGameModal` melalui `nav.dismiss_top_layer()`, bukan memanggil `gamepad_shell.handle_escape()`.
  - Di `RootShell::dispatch_gamepad_command` (cabang Mode Gamepad): jika `matches!(active_popup, ActivePopup::AddLocalGame)`:
    - `GamepadCommand::Back` → tutup popup (`nav.close_popup(); cx.notify();`) dan return `true`.
    - Command lainnya → return `true` (konsumsi agar tidak bocor ke `GamepadShell` / `LibraryOverlay` di belakangnya).
  - Di `RootShell::render` (cabang `if self.displayed_gamepad_mode`, Layer 3): selain `ActivePopup::DownloadGame { .. }`, render `self.add_local_game_modal.clone()` saat `matches!(&active_popup, ActivePopup::AddLocalGame)`.

**Langkah Implementasi (TDD):**
- [ ] **Langkah 1 (RED):** Tambah unit test di `ui/src/root_shell/mod.rs`:
  - `gamepad_top_modal_includes_add_local_game_popup` (memverifikasi `is_gamepad_top_modal` mengembalikan `true` untuk `ActivePopup::AddLocalGame`, `ActivePopup::DownloadGame`, dan dialog aktif, serta `false` saat `ActivePopup::None` & dialog kosong).
- [ ] **Langkah 2 (Verifikasi RED):** Jalankan `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test -p dolphin-ui root_shell --lib` → Expected: FAIL (`is_gamepad_top_modal` belum ada).
- [ ] **Langkah 3 (GREEN):** Implementasikan `is_gamepad_top_modal`, perbarui `on_key_down`, `dispatch_gamepad_command`, dan Layer 3 render pada `ui/src/root_shell/mod.rs`.
- [ ] **Langkah 4 (Verifikasi GREEN):** Jalankan `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test -p dolphin-ui root_shell --lib` → Expected: PASS (0 gagal).

**Kriteria Selesai:**
- `AddLocalGameModal` ter-render di Layer 3 saat `displayed_gamepad_mode == true`.
- `Esc` dan `GamepadCommand::Back` menutup `AddLocalGameModal` tanpa memengaruhi `LibraryOverlay` di belakang; command gamepad lain dikonsumsi.
- Unit test `root_shell` lulus dan `cargo clippy -p dolphin-ui --lib -- -D warnings` 0 warning.

---

### Task 4: Prompt `LIBRARY` & `LibraryOverlay` di Guide Bar (Wave 2 — setelah Wave 1)

**Files (Kepemilikan Eksklusif):**
- Modify: `ui/src/gamepad_mode/guide_bar.rs`
- Test: `ui/src/gamepad_mode/guide_bar.rs` (modul `#[cfg(test)] mod tests`)

**Kontrak Interface:**
- Mengonsumsi: `GamepadSurface::LibraryOverlay` (dari Task 1), `assets/icons/input/gp-back.svg` (eksisting), `assets/icons/input/key-l.svg` (dari Task 2).
- Menghasilkan:
  - Variant `GuideIcon::GpSelect` → `svg_path()` mengembalikan `"icons/input/gp-back.svg"`, warna netral (`t.colors.text_secondary` / konsisten dengan `GpStart`).
  - Variant `GuideIcon::KeyL` → `svg_path()` mengembalikan `"icons/input/key-l.svg"`, warna keycap konsisten dengan `KeyD`/`KeyN`.
  - Pembaruan `guide_prompts(surface: GamepadSurface, mode: InputMode) -> Vec<GuidePrompt>`:
    - `GamepadSurface::Home`: menambahkan `GuidePrompt::new(GuideIcon::GpSelect, "LIBRARY")` (Gamepad) / `GuidePrompt::new(GuideIcon::KeyL, "LIBRARY")` (Pointer/Keyboard).
    - `GamepadSurface::Detail`: menambahkan `GuidePrompt::new(GuideIcon::GpSelect, "LIBRARY")` (Gamepad) / `GuidePrompt::new(GuideIcon::KeyL, "LIBRARY")` (Pointer/Keyboard).
    - `GamepadSurface::LibraryOverlay`: mengembalikan `[NAVIGATE, SELECT, CLOSE]` (Gamepad: `GpDpad`, `GpA`, `GpB`; Pointer/Keyboard: `KeyArrows`, `KeyEnter`, `KeyEsc`).
  - Penambahan `GuideIcon::GpSelect` & `GuideIcon::KeyL` pada array `ALL` / list ikon yang diuji di `all_input_svgs_are_embedded_valid_and_free_of_text_tags`.

**Langkah Implementasi (TDD):**
- [ ] **Langkah 1 (RED):** Tambah & perbarui unit test di `ui/src/gamepad_mode/guide_bar.rs`:
  - Pastikan test `guide_prompts` memverifikasi prompt `"LIBRARY"` hadir pada `Home` & `Detail` untuk `InputMode::Gamepad` (`GpSelect`) dan `InputMode::Pointer` (`KeyL`).
  - Tambah test `library_overlay_guide_prompts_show_navigate_select_close` untuk kedua `InputMode`.
  - Pastikan `all_input_svgs_are_embedded_valid_and_free_of_text_tags` ikut memvalidasi `icons/input/gp-back.svg` dan `icons/input/key-l.svg`.
- [ ] **Langkah 2 (Verifikasi RED):** Jalankan `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test -p dolphin-ui guide_bar --lib` → Expected: FAIL (`GpSelect`, `KeyL`, dan cabang `LibraryOverlay` belum ada).
- [ ] **Langkah 3 (GREEN):** Implementasikan `GuideIcon::{GpSelect, KeyL}`, warna, `svg_path()`, dan cabang `guide_prompts` di `ui/src/gamepad_mode/guide_bar.rs`.
- [ ] **Langkah 4 (Verifikasi GREEN):** Jalankan `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test -p dolphin-ui guide_bar --lib` → Expected: PASS (0 gagal).

**Kriteria Selesai:**
- Seluruh test `guide_bar` termasuk `all_input_svgs_are_embedded_valid_and_free_of_text_tags` lulus.
- `cargo clippy -p dolphin-ui --lib -- -D warnings` 0 warning.

---

### Task 5: Integrasi `LibraryOverlay`, Animasi, Shortcut `L`, & Callback Pemilihan Game di `GamepadShell` (Wave 2 — setelah Wave 1)

**Files (Kepemilikan Eksklusif):**
- Modify: `ui/src/gamepad_mode/mod.rs`
- Test: `ui/src/gamepad_mode/mod.rs` (modul `#[cfg(test)] mod tests`)

**Kontrak Interface:**
- Mengonsumsi:
  - Dari Task 1: `GamepadSurface::LibraryOverlay`, `GamepadUiEffect::{OpenLibraryOverlay, CloseLibraryOverlay, DelegateToLibrary}`, `GamepadUiController::toggle_library_overlay(&mut self, open: bool) -> GamepadActionResult`, `GamepadUiController::enter_detail_for(&mut self, card_count: usize, is_installed: bool) -> GamepadActionResult`.
  - Dari Task 2: `LibraryView::new_for_gamepad_overlay`, `LibraryView::reset_for_overlay_open`, `LibraryView::clear_gamepad_focus`, `LibraryView::is_capturing_back(&self, window: &Window, cx: &App) -> bool`, `LibraryView::handle_gamepad_command`.
- Menghasilkan:
  - Field baru di `GamepadShell`:
    - `library_view: Entity<LibraryView>`
    - `library_anim_started_at: Option<Instant>`
    - `library_anim_opening: bool`
    - `library_anim_visible: bool`
    - `library_anim_gen: u64` (membatalkan frame loop lama saat toggle cepat)
  - Helper animasi murni: `fn compute_library_overlay_anim(elapsed_ms: f32, opening: bool) -> (f32, f32)` (durasi `180.0` ms, *ease-out cubic* `1.0 - (1.0 - t)^3`; mengembalikan `(opacity, translate_y_px)`: opening `0.0→1.0` & `24.0→0.0`, closing `1.0→0.0` & `0.0→24.0`).
  - Helper bersama `fn open_detail_for_card(&mut self, card: &GamepadCardRef, card_idx: usize, cx: &mut Context<Self>)` (atau `enter_detail_for_focused_card`): menyatukan logika cabang `GamepadUiEffect::EnterDetail` dan callback `on_game_selected` (set `opened_target`, `detail_focus`, `scroll_overview_to_top()`, `sync_selected_card()`, `game_settings_modal` sync, dan **`self.start_morph_timer(false, cx)`**).
  - Callback `on_game_selected(install_id, game_id, window, cx)`:
    1. Cari indeks game pada `build_card_refs(self.library.read(cx))` (cocokkan `install_id` dulu, lalu `game_id`).
    2. Tutup `LibraryOverlay` (`toggle_library_overlay(false)`, mulai animasi tutup, `clear_gamepad_focus`, kembalikan fokus ke `self.focus_handle.focus(window, cx)`).
    3. Jika `self.controller.surface() == GamepadSurface::Detail` dan `idx == self.controller.focused_index()` → tidak perlu morph ulang (selesai).
    4. Selain itu: `self.controller.set_focused_index(idx, cards.len())`, panggil `self.controller.enter_detail_for(cards.len(), card.is_installed)`, lalu jalankan helper bersama `open_detail_for_card(...)` termasuk `self.start_morph_timer(false, cx)`.
  - Penanganan di `GamepadShell::handle_gamepad_command`:
    - `embedded_capturing_back`: tambahkan cabang `GamepadSurface::LibraryOverlay => self.library_view.read(cx).is_capturing_back(window, cx)`.
    - `OpenLibraryOverlay`: tutup drawer `GlobalHud` bila ada (`self.global_hud.update(cx, |hud, cx| hud.close_drawer(cx))`), panggil `self.library_view.update(cx, |v, cx| v.reset_for_overlay_open(cx))`, mulai animasi buka (`180ms`).
    - `CloseLibraryOverlay`: panggil `self.library_view.update(cx, |v, cx| v.clear_gamepad_focus(cx))`, mulai animasi tutup (`180ms`), kembalikan fokus ke `self.focus_handle.focus(window, cx)`.
    - `DelegateToLibrary(cmd)`: panggil `self.library_view.update(cx, |v, cx| v.handle_gamepad_command(cmd, window, cx))`; jika `cmd == GamepadCommand::Back` dan setelahnya `!self.library_view.read(cx).is_capturing_back(window, cx)`, kembalikan fokus ke `self.focus_handle.focus(window, cx)`.
    - Saat beralih dari `LibraryOverlay` ke salah satu drawer `GlobalHud` (*sibling*): mulai animasi tutup `LibraryOverlay` + `clear_gamepad_focus`.
  - Cabang `GamepadSurface::LibraryOverlay` di `GamepadShell::handle_escape(window, cx)`:
    - Jika `self.library_view.read(cx).is_capturing_back(window, cx)` → delegasikan `GamepadCommand::Back` ke `library_view`, lalu fokuskan kembali `self.focus_handle.focus(window, cx)`.
    - Jika tidak → panggil `self.controller.toggle_library_overlay(false)`, mainkan SFX `Back`, mulai animasi tutup, `clear_gamepad_focus`, dan fokuskan `self.focus_handle.focus(window, cx)`.
  - Shortcut keyboard `"l"` (tanpa modifier `control`/`alt`/`platform`) di handler key-down `GamepadShell`:
    - Hanya aktif jika TIDAK sedang mengetik (`!library_view.is_capturing_back(window, cx)`, `!detail_capturing`, `!hud.is_editing_text(cx)`).
    - Memicu `self.handle_gamepad_command(GamepadCommand::OpenContextMenu, window, cx)`.
  - Sinkronisasi *sibling* di `sync_controller_from_global_hud(cx)`: jika `GlobalHud` membuka drawer via klik mouse saat `LibraryOverlay` terbuka, langsung mulai animasi tutup `LibraryOverlay` & `clear_gamepad_focus`.
  - Render overlay: saat `self.library_anim_visible`, render container `absolute top_0 left_0 right_0 bottom(t.scale.gamepad_guide_bar_height())` (di atas Carousel/Detail, di bawah Guide Bar) dengan `bg(t.colors.bg_base)` + `opacity(anim_opacity)` + `mt(px(translate_y))` membungkus `self.library_view.clone()`.

**Langkah Implementasi (TDD):**
- [ ] **Langkah 1 (RED):** Tambah unit test murni di `ui/src/gamepad_mode/mod.rs`:
  - `library_overlay_anim_opening_and_closing_bounds_and_easing` (memverifikasi `compute_library_overlay_anim` pada `0ms`, `90ms`, `180ms`, `250ms` untuk `opening: true` dan `opening: false`).
  - `find_card_index_for_library_selection_matches_install_id_then_game_id` (memverifikasi helper pencocokan kartu dari callback `on_game_selected`).
- [ ] **Langkah 2 (Verifikasi RED):** Jalankan `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test -p dolphin-ui gamepad_mode --lib` → Expected: FAIL (helper belum ada).
- [ ] **Langkah 3 (GREEN):** Implementasikan seluruh integrasi `LibraryOverlay`, animasi frame tick `180ms`, helper `open_detail_for_card`, `handle_escape`, shortcut `"l"`, sinkronisasi *sibling* `GlobalHud`, dan render overlay di `ui/src/gamepad_mode/mod.rs`.
- [ ] **Langkah 4 (Verifikasi GREEN):** Jalankan `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test --workspace` dan `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo clippy --workspace --all-targets -- -D warnings` → Expected: PASS (0 gagal, 0 warning).

**Kriteria Selesai:**
- Semua unit test & integration test workspace (`cargo test --workspace`) lulus 100%, termasuk `ui/tests/gamepad_mode_ui.rs`.
- `cargo clippy --workspace --all-targets -- -D warnings` bersih tanpa warning.
- Membuka/menutup Library dengan `Select/Back` atau `L`, navigasi 2D, memilih game (masuk Detail Gamepad tanpa macet morph), dan membuka `AddLocalGameModal` pada Layer 3 semuanya berfungsi sesuai Fokus Verifikasi.
