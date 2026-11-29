# Gamepad & Handheld Support (`crates/gamepad`) Implementation Plan

> **For agentic workers:** Mode eksekusi default sesuai aturan workspace adalah **Swarm-driven (`gemini-4-hydrogen-low` workers per wave + `gemini-4-neon-high` final verifier)** dengan disiplin TDD (`superpowers:test-driven-development`), `superpowers:requesting-code-review`, dan `superpowers:verification-before-completion`. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Membangun crate headless baru `crates/gamepad` (`dolphin-gamepad`) berbasis `gilrs` (ABXY XPad mode untuk Legion Go, ROG Ally, Steam Deck, dan Xbox controller) serta mengintegrasikan navigasi handheld penuh, auto `InputMode` (`Gamepad` ↔ `Pointer`), `GamepadHintBar`, dan dual-layer *Game Focus + Window Focus Gate* ke seluruh permukaan UI `dolphin-launcher`.

**Architecture:** `crates/gamepad` menjalankan satu OS thread blocking (`gilrs` tanpa force-feedback) yang mengalirkan event `Copy` melalui `async_channel::bounded(64)` melewati pure-Rust `GamepadStateMachine` (deadzone `0.40`/`0.20`, axial dominance, repeat `400ms`/`120ms`, scroll `60ms`) dan `GamepadFocusGate`. Di lapisan UI, `RootShell` menerima `GamepadServiceEvent`, menjaga global `GamepadInputMode`, merutekan `GamepadCommand` berdasarkan prioritas Z-stack (Setup Screen → Dynamic Island 4 panel → Dialog → Game Settings → Download Wizard → Context Menu → Home Stage/Sidebar), dan merender `GamepadHintBar` berbasis `DesignTokens`.

**Tech Stack:** Rust 2024, `gilrs = "0.11.2"` (`default-features = false`, Linux `evdev` + `libudev 262`), `async-channel 2.5.0`, GPUI (`gpui-ce 0.3.0`).

**Spec:** [docs/superpowers/specs/2026-11-27-gamepad-handheld-design.md](file:///home/budicuy/Dokumen/PROJEK/dolphin-launcher/docs/superpowers/specs/2026-11-27-gamepad-handheld-design.md)

## Global Constraints

- `crates/gamepad` wajib memakai `#![forbid(unsafe_code)]` dan 100% headless (nol dependency `gpui`, `dolphin-components`, atau `dolphin-ui`).
- Dependency `gilrs` dideklarasikan di root `Cargo.toml` sebagai `gilrs = { version = "0.11.2", default-features = false }` dan tidak memanggil API force-feedback/rumble.
- Channel komunikasi worker → UI wajib bounded (`async_channel::bounded(64)`) dengan `try_send`; seluruh tipe event & command (`GamepadButton`, `GamepadAxis`, `Direction`, `GamepadCommand`, `GamepadServiceEvent`, `InputMode`) wajib `Copy` tanpa alokasi heap.
- `GamepadServiceHandle::Drop` wajib menyetel `stop_flag` dan men-`join()` thread worker secara deterministik; kegagalan `Gilrs::new()` wajib terdegradasi menjadi no-op tanpa panic.
- Input gamepad wajib diblokir total (`GamepadFocusGate::is_input_allowed() == false`) jika `game_focus_active == true` (`running_state != RunningState::Idle`) atau `window_active == false`, dan transisi ke blocked wajib membersihkan held inputs.
- Seluruh UI strings (termasuk label pada `GamepadHintBar`) wajib Bahasa Inggris profesional.
- Zero literal `hsla(`, `rgb(`, `rgba(`, atau standalone `px(` di luar `components/src/tokens.rs` (`static_token_audit_has_no_literal_colors_or_standalone_px_outside_tokens` wajib lulus).
- Konstruktor publik eksisting (`RootShell::new`, `RootShell::new_with_profile_store`, modal/panel `new(...)`) wajib tetap kompatibel agar seluruh test eksisting tetap lulus.
- Verifikasi wajib lulus `cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` sebelum build release.

## Review Focus

1. **Stuck key-repeat saat Alt+Tab atau game mulai berjalan:** Jika user sedang menahan `D-Pad Down` / `LeftStick` tepat ketika game masuk `RunningState::Launching`/`Running` atau window kehilangan fokus, worker harus men-drain event `gilrs`, menghentikan repeat, dan memanggil `reset_held_inputs()` agar saat kembali ke launcher tidak terjadi repeat liar. *(Test di Task 1 & Task 8)*
2. **Jitter mikro touchpad/mouse membuyarkan `GamepadHintBar`:** Gerakan mouse kecil `< 8.0px` tidak boleh mengubah `InputMode::Gamepad` kembali ke `InputMode::Pointer`; hanya gerak `>= 8.0px` atau klik mouse yang boleh mengembalikan ke `Pointer`. *(Test di Task 3 & Task 8)*
3. **Menekan `B` saat sedang mengedit `TextInput` membuang perubahan modal secara tidak sengaja:** Di `GameSettingsModal`, `DownloadGameModal`, `SetupScreen`, `IslandSettingsPanel`, dan `ProfileExpanded`, tombol `B` saat `editing_text == true` wajib keluar dari mode edit dulu (`editing_text = false`) tanpa menutup modal atau meng-collapse Dynamic Island. *(Test di Task 5, Task 6, Task 7)*
4. **Menekan `B` di `IslandSettingsPanel` saat inline destructive confirmation Prefix Management terbuka:** Wajib membatalkan `confirm_delete_prefix` / `confirm_delete_game_in_prefix` terlebih dahulu sebelum meng-collapse Dynamic Island. *(Test di Task 7)*
5. **Menekan `B` di Home Stage atau `X`/`Y`/`View` pada game catalog yang belum terinstal:** `B` di Home Stage tidak boleh menutup aplikasi; `X`/`Y`/`View` pada game yang belum terinstal tidak boleh panic atau membuka settings dengan `install_id` kosong. *(Test di Task 4 & Task 8)*

## Wave Parallelism & File Ownership Map

- **Wave 1 (Paralel — 0 overlap):**
  - `Task 1`: `Cargo.toml`, `crates/gamepad/*`
  - `Task 2`: `components/src/{tokens.rs, lib.rs, gamepad_hint_bar.rs, text_input/path_input.rs}`
- **Wave 2 (Sequenced — shared UI primitives):**
  - `Task 3`: `ui/Cargo.toml`, `ui/src/lib.rs`, `ui/src/gamepad.rs`
- **Wave 3 (Paralel 4 workers — 0 overlap):**
  - `Task 4`: `ui/src/home_stage/{sidebar.rs, home_overlays.rs, install_context_menu.rs}`, `ui/src/popups/dialog_overlay.rs`, `ui/src/setup_screen/mod.rs`
  - `Task 5`: `ui/src/popups/game_settings/{mod.rs, actions.rs, tabs.rs}`
  - `Task 6`: `ui/src/popups/download_wizard/{mod.rs, view.rs}`
  - `Task 7`: `ui/src/dynamic_island/{mod.rs, profile_picker.rs, panels/downloads_panel.rs, panels/settings_panel/mod.rs, panels/settings_panel/sections.rs}`, `ui/src/notifications/history_panel.rs`
- **Wave 4 (Final wiring & integration tests):**
  - `Task 8`: `ui/src/root_shell/mod.rs`, `app/Cargo.toml`, `app/src/main.rs`, `app/src/window_lifecycle.rs`, `app/tests/gamepad_integration.rs`

---

### Task 1: Headless `crates/gamepad` (`dolphin-gamepad`) — State Machine, Focus Gate & `gilrs` Worker

**Files:**
- Modify: `Cargo.toml` (tambahkan `"crates/gamepad"` ke `[workspace.members]`, `dolphin-gamepad = { path = "crates/gamepad" }` dan `gilrs = { version = "0.11.2", default-features = false }` ke `[workspace.dependencies]`)
- Create: `crates/gamepad/Cargo.toml`
- Create: `crates/gamepad/src/types.rs`
- Create: `crates/gamepad/src/config.rs`
- Create: `crates/gamepad/src/state_machine.rs`
- Create: `crates/gamepad/src/gilrs_worker.rs`
- Create: `crates/gamepad/src/lib.rs`

**Interfaces:**
- Consumes: `async-channel`, `gilrs` (workspace deps)
- Produces:
  - `pub enum Direction { Up, Down, Left, Right }`
  - `pub enum GamepadButton { South, East, West, North, LeftBumper, RightBumper, Select, Start, DPadUp, DPadDown, DPadLeft, DPadRight }`
  - `pub enum GamepadAxis { LeftStickX, LeftStickY, RightStickY }`
  - `pub enum GamepadCommand { Navigate(Direction), Confirm, Back, OpenSettings, CheckUpdate, PrevTab, NextTab, OpenContextMenu, Submit, ScrollY(i8) }`
  - `pub enum GamepadServiceEvent { Command(GamepadCommand), Connected { count: usize }, Disconnected { count: usize } }`
  - `pub enum InputMode { Pointer, Gamepad }` (`Default` = `Pointer`)
  - `pub struct GamepadConfig` (`Default`: trigger `0.40`, release `0.20`, scroll trigger `0.35`, scroll release `0.15`, repeat initial `400ms`, repeat interval `120ms`, scroll repeat `60ms`, idle wait `250ms`)
  - `pub struct GamepadFocusGate` with `pub fn new(window_active: bool, game_focus_active: bool) -> Self`, `pub fn set_window_active(&self, active: bool)`, `pub fn set_game_focus_active(&self, active: bool)`, `pub fn is_input_allowed(&self) -> bool`
  - `pub struct GamepadStateMachine` with `pub fn new(config: GamepadConfig) -> Self`, `pub fn handle_button_pressed(&mut self, button: GamepadButton, now: Instant) -> Option<GamepadCommand>`, `pub fn handle_button_released(&mut self, button: GamepadButton, now: Instant)`, `pub fn handle_axis_changed(&mut self, axis: GamepadAxis, value: f32, now: Instant) -> Option<GamepadCommand>`, `pub fn tick_repeats(&mut self, now: Instant) -> [Option<GamepadCommand>; 2]`, `pub fn next_repeat_deadline(&self) -> Option<Instant>`, `pub fn reset_held_inputs(&mut self)`
  - `pub struct GamepadServiceHandle` (implements `Drop`: sets `stop_flag` and joins worker thread)
  - `pub struct GamepadService;` with `pub fn start(config: GamepadConfig) -> (GamepadServiceHandle, async_channel::Receiver<GamepadServiceEvent>, Arc<GamepadFocusGate>)`

- [ ] **Step 1: Scaffold `crates/gamepad/Cargo.toml` dan daftarkan di root `Cargo.toml`**
  - Tambahkan `"crates/gamepad"` ke `workspace.members` serta `dolphin-gamepad` dan `gilrs = { version = "0.11.2", default-features = false }` ke `workspace.dependencies`.
  - Di `crates/gamepad/Cargo.toml`, dependensi hanya `async-channel = { workspace = true }` dan `gilrs = { workspace = true }`.

- [ ] **Step 2: Write failing unit tests di `crates/gamepad/src/state_machine.rs` dan `crates/gamepad/src/lib.rs`**
  - Tulis test deterministik menggunakan `Instant` eksplisit:
    - `abxy_xpad_buttons_map_to_expected_commands` (memeriksa seluruh 12 `GamepadButton`).
    - `left_stick_deadzone_and_hysteresis_prevent_chatter` (`0.39` → `None`, `0.40` → `Some(Navigate(Right))`, `0.25` → `None` & tidak release, `0.19` → release, `0.45` → `Some(Navigate(Right))`).
    - `left_stick_axial_dominance_and_y_axis_normalization` (`LeftStickY +0.6` → `Navigate(Up)`, `-0.6` → `Navigate(Down)`; diagonal `(0.8, 0.45)` → `Navigate(Right)` saja).
    - `dpad_and_stick_key_repeat_timings` (`+399ms` belum repeat, `+400ms` repeat pertama, `+520ms` repeat kedua; release menghentikan repeat).
    - `right_stick_scroll_normalization_and_60ms_repeat` (`+0.5` → `ScrollY(-1)`, `-0.5` → `ScrollY(1)`, `+60ms` repeat, `< 0.15` release).
    - `focus_gate_blocks_when_game_running_or_window_inactive_and_resets_repeats` (verifikasi `GamepadFocusGate` + skenario Review Focus #1: `reset_held_inputs()` menghentikan repeat saat gate tertutup).
    - `service_handle_drops_cleanly_and_channel_is_bounded_64` (start → drop tidak hang; bounded capacity 64 tidak panic saat `try_send` penuh).

- [ ] **Step 3: Run `cargo test -p dolphin-gamepad` untuk memastikan merah (compile fail / test fail)**
  - Run: `cargo test -p dolphin-gamepad`
  - Expected: FAIL karena implementasi belum ditulis.

- [ ] **Step 4: Implementasikan `types.rs`, `config.rs`, `state_machine.rs`, `gilrs_worker.rs`, dan `lib.rs`**
  - Tambahkan `#![forbid(unsafe_code)]` di baris teratas `crates/gamepad/src/lib.rs`.
  - Di `gilrs_worker.rs`:
    - Inisialisasi `gilrs::Gilrs::new()` di dalam worker thread (atau sebelum spawn); bila `Err(err)`, log ke `eprintln!` lalu keluar bersih tanpa panic (graceful no-op).
    - Loop memakai `gilrs.next_event_blocking(Some(wait_timeout))` di mana `wait_timeout` adalah `min(config.idle_wait_timeout, remaining_until_next_repeat)`.
    - Selalu drain event `gilrs` bahkan saat `!gate.is_input_allowed()` agar antrean kernel tidak menumpuk lalu meledak saat launcher kembali fokus; saat gate berubah dari allowed → blocked, panggil `sm.reset_held_inputs()`.
    - Saat `EventType::Connected` / `EventType::Disconnected`: hitung ulang connected count (`gilrs.gamepads().filter(|(_, g)| g.is_connected()).count()`), reset held inputs pada disconnect, dan `try_send` event status ke channel `bounded(64)`.
    - Map `gilrs::Button` → `GamepadButton` dan `gilrs::Axis` → `GamepadAxis` (abaikan tombol/axis lain).

- [ ] **Step 5: Verify `crates/gamepad`**
  - Run: `cargo clippy -p dolphin-gamepad --all-targets -- -D warnings && cargo test -p dolphin-gamepad`
  - Expected: 0 warnings, seluruh unit test PASS.

---

### Task 2: Design Tokens, `PathInput` Browse Focus & `GamepadHintBar` Component

**Files:**
- Modify: `components/src/tokens.rs`
- Modify: `components/src/text_input/path_input.rs`
- Create: `components/src/gamepad_hint_bar.rs`
- Modify: `components/src/lib.rs`

**Interfaces:**
- Consumes: `DesignTokens`, `ThemeExt`, `Button`, `TextInput`
- Produces:
  - `ColorTokens::{success_soft, info_soft}`
  - `ScaleTokens::{gamepad_badge_height_px, gamepad_badge_min_width_px, gamepad_hint_bar_bottom_px, gamepad_scroll_step_px, gamepad_pointer_move_threshold_px}` + metode `Pixels` (`gamepad_badge_height()`, `gamepad_badge_min_width()`, `gamepad_hint_bar_bottom()`, `gamepad_scroll_step()`)
  - `PathInput::browse_focus_handle(&self) -> &FocusHandle` + visual focus ring saat `browse_focus_handle.is_focused(window)` + aktivasi `enter`/`space` pada tombol `Browse`
  - `pub enum GamepadGlyph { ButtonA, ButtonB, ButtonX, ButtonY, DPad, RightStick, Bumpers, View, Menu }` with `pub const fn label(self) -> &'static str`
  - `pub struct GamepadHint { pub glyph: GamepadGlyph, pub label: SharedString }` + `pub fn new(glyph: GamepadGlyph, label: impl Into<SharedString>) -> Self`
  - `pub struct GamepadHintBar` with `pub fn new(hints: Vec<GamepadHint>) -> Self` implementing `IntoElement` (100% menggunakan `DesignTokens`)

- [ ] **Step 1: Write failing unit tests di `components/src/gamepad_hint_bar.rs` dan `components/src/tokens.rs`**
  - `gamepad_glyph_labels_match_abxy_xpad_spec` (`ButtonA` → `"A"`, `ButtonB` → `"B"`, `ButtonX` → `"X"`, `ButtonY` → `"Y"`, `DPad` → `"D-Pad"`, `RightStick` → `"R-Stick"`, `Bumpers` → `"LB/RB"`, `View` → `"View"`, `Menu` → `"Menu"`).
  - `gamepad_tokens_define_positive_scales_and_soft_semantic_colors` (memastikan `success_soft`, `info_soft`, `gamepad_badge_height_px > 0.0`, `gamepad_scroll_step_px >= 48.0`, `gamepad_pointer_move_threshold_px == 8.0`).

- [ ] **Step 2: Run `cargo test -p dolphin-components` untuk verifikasi merah**
  - Run: `cargo test -p dolphin-components`
  - Expected: FAIL sebelum implementasi.

- [ ] **Step 3: Tambahkan token gamepad di `components/src/tokens.rs`**
  - Tambahkan `pub success_soft: Hsla` (`with_alpha(RootPalette::GREEN_500, 0.16)`) dan `pub info_soft: Hsla` (`with_alpha(RootPalette::BLUE_500, 0.16)`) di `ColorTokens`.
  - Tambahkan field scale: `gamepad_badge_height_px: 22.0`, `gamepad_badge_min_width_px: 22.0`, `gamepad_hint_bar_bottom_px: 14.0`, `gamepad_scroll_step_px: 56.0`, `gamepad_pointer_move_threshold_px: 8.0` serta getter `Pixels` masing-masing.

- [ ] **Step 4: Perluas `PathInput` di `components/src/text_input/path_input.rs`**
  - Tambahkan field `browse_focus_handle: FocusHandle` yang dialokasikan di `PathInput::new`.
  - Ekspos `pub fn browse_focus_handle(&self) -> &FocusHandle`.
  - Bungkus tombol `Browse` dalam `div().id(...).track_focus(&self.browse_focus_handle)` dengan border focus ring `t.colors.border_focus` saat `self.browse_focus_handle.is_focused(window)` dan handler `on_key_down` (`enter`/`space` memanggil `this.browse(cx)`).

- [ ] **Step 5: Implementasikan `GamepadHintBar` di `components/src/gamepad_hint_bar.rs` dan ekspor di `components/src/lib.rs`**
  - Render floating pill horizontal (`flex_wrap`, `bg(t.colors.bg_hud_pill)`, `border_1()`, `border_color(t.colors.border_subtle)`, `rounded(t.radius.full)`) dengan badge semantik (`A`=`success`/`success_soft`, `B`=`danger`/`danger_soft`, `X`=`info`/`info_soft`, `Y`=`warning`/`warning_soft`, sisanya netral `bg_surface_elevated`).
  - Zero literal `px(` atau `hsla(`/`rgb(`/`rgba(`.

- [ ] **Step 6: Verify `components` + static token audit**
  - Run: `cargo clippy -p dolphin-components --all-targets -- -D warnings && cargo test -p dolphin-components && cargo test -p dolphin-launcher --test cli_and_startup static_token_audit`
  - Expected: 0 warnings, seluruh test PASS.

---

### Task 3: UI Gamepad Primitives (`ui/src/gamepad.rs`)

**Files:**
- Modify: `ui/Cargo.toml` (tambahkan `dolphin-gamepad = { workspace = true }`)
- Modify: `ui/src/lib.rs` (ekspor `pub mod gamepad;`)
- Create: `ui/src/gamepad.rs`

**Interfaces:**
- Consumes: `dolphin_gamepad::{Direction, GamepadCommand, InputMode}`, `dolphin_components::{GamepadGlyph, GamepadHint, ThemeExt}`
- Produces:
  - `pub struct GamepadInputMode { pub mode: InputMode, pub last_gamepad_pointer_pos: Option<gpui::Point<gpui::Pixels>> }` implementing `gpui::Global`
  - `pub fn init_gamepad_input_mode(cx: &mut App)`
  - `pub fn current_input_mode(cx: &App) -> InputMode` (gunakan `cx.try_global::<GamepadInputMode>()` dengan fallback `InputMode::Pointer` agar test UI eksisting yang belum memanggil `init_gamepad_input_mode` tidak pernah panic)
  - `pub fn set_input_mode(mode: InputMode, pointer_pos: Option<gpui::Point<gpui::Pixels>>, cx: &mut App) -> bool` (auto-init global bila belum terdaftar)
  - `pub fn should_switch_to_pointer(last_pos: Option<gpui::Point<gpui::Pixels>>, next_pos: gpui::Point<gpui::Pixels>, threshold_px: f32) -> bool`
  - `pub struct TwoStageEditState { editing: bool }` (`is_editing()`, `enter()`, `exit() -> bool`, `reset()`)
  - `pub fn scroll_handle_by_gamepad(handle: &gpui::ScrollHandle, delta_y: i8, step_px: gpui::Pixels)`
  - `pub fn cycle_index(current: Option<usize>, len: usize, delta: isize) -> Option<usize>`
  - `pub enum GamepadHintContext<'a> { SetupScreen { editing_text: bool }, DynamicIsland { editing_text: bool, has_inline_confirm: bool }, DialogOverlay, GameSettingsConfirm, GameSettings { editing_text: bool }, DownloadWizard { editing_text: bool }, ContextMenu, HomeStage { has_installed_game: bool, primary_label: &'a str } }`
  - `pub fn build_gamepad_hints(ctx: GamepadHintContext<'_>) -> Vec<GamepadHint>`

- [ ] **Step 1: Write failing unit tests di `ui/src/gamepad.rs`**
  - `pointer_move_threshold_ignores_micro_jitter_under_8px_and_switches_at_8px` (Review Focus #2).
  - `two_stage_edit_state_exits_editing_before_closing`.
  - `cycle_index_wraps_forward_and_backward_and_handles_empty`.
  - `build_gamepad_hints_matches_each_surface_context` (cek HomeStage installed vs catalog, GameSettings normal vs editing vs confirm, DynamicIsland normal vs inline confirm, SetupScreen, DialogOverlay, ContextMenu).

- [ ] **Step 2: Run `cargo test -p dolphin-ui gamepad` untuk verifikasi merah**
  - Expected: FAIL sebelum implementasi.

- [ ] **Step 3: Implementasikan `ui/src/gamepad.rs`, tambahkan dep di `ui/Cargo.toml`, dan ekspor di `ui/src/lib.rs`**
  - `scroll_handle_by_gamepad`: baca `handle.offset()`, kurangi `y` sebesar `step_px * delta_y as f32` (ingat di GPUI `ScrollHandle` offset `y <= 0.0` berarti scroll ke bawah; clamp `y <= 0.0` dan bila `max_offset().height > Pixels::ZERO`, clamp `y >= -max_offset().height`), lalu panggil `handle.set_offset(...)`.
  - `should_switch_to_pointer`: hitung jarak Euclidean/squared antara `last_pos` dan `next_pos`; kembalikan `true` hanya jika `>= threshold_px` (jika `last_pos` adalah `None`, simpan posisi awal dulu dan kembalikan `false` agar frame pertama mouse move setelah mode gamepad tidak langsung memicu reset!).

- [ ] **Step 4: Verify `ui/src/gamepad.rs`**
  - Run: `cargo clippy -p dolphin-ui --all-targets -- -D warnings && cargo test -p dolphin-ui gamepad`
  - Expected: 0 warnings, seluruh test PASS.

---

### Task 4: Home Stage, Sidebar, Install Context Menu, Dialog Overlay & Setup Screen Gamepad Support

**Files:**
- Modify: `ui/src/home_stage/sidebar.rs`
- Modify: `ui/src/home_stage/home_overlays.rs`
- Modify: `ui/src/home_stage/install_context_menu.rs`
- Modify: `ui/src/popups/dialog_overlay.rs`
- Modify: `ui/src/setup_screen/mod.rs`

**Interfaces:**
- Consumes: `dolphin_gamepad::{Direction, GamepadCommand}`, `crate::gamepad::{TwoStageEditState, current_input_mode, cycle_index, scroll_handle_by_gamepad}`, `PathInput::browse_focus_handle`
- Produces:
  - `Sidebar::select_adjacent_game(&self, delta: isize, cx: &mut Context<Self>) -> bool` (wrap-around mengikuti urutan visual: semua `installs`, dilanjutkan `catalog` yang belum terinstal)
  - `HomeOverlaysView::trigger_primary_action(&mut self, cx: &mut Context<Self>) -> bool`
  - `HomeOverlaysView::trigger_check_update(&mut self, cx: &mut Context<Self>) -> bool`
  - `HomeOverlaysView::open_active_game_settings(&self, cx: &mut Context<Self>) -> bool` (no-op return `false` jika game aktif belum terinstal — Review Focus #5)
  - `HomeOverlaysView::primary_cta_label(&self, cx: &App) -> SharedString` (untuk `GamepadHintBar`)
  - `InstallContextMenu::handle_gamepad_command(&mut self, cmd: GamepadCommand, window: &mut Window, cx: &mut Context<Self>) -> bool` (navigasi `Up`/`Down` antar 5 item menu dengan visual highlight + `Confirm` eksekusi + `Back`/`OpenContextMenu` tutup)
  - `DialogOverlay::handle_gamepad_command(&mut self, cmd: GamepadCommand, window: &mut Window, cx: &mut Context<Self>) -> bool` (`Left`/`Right`/`Up`/`Down` cycle `Cancel`↔`Confirm`, `Confirm` eksekusi tombol fokus, `Back` cancel)
  - `SetupScreen::handle_gamepad_command(&mut self, cmd: GamepadCommand, window: &mut Window, cx: &mut Context<Self>) -> bool` & `SetupScreen::is_editing_text(&self) -> bool` (navigasi seluruh kontrol: `name_input` two-stage, preset avatars, custom/reset avatar, 2× `PathInput` text + `Browse`, `Complete Setup`; `Submit` panggil `submit_setup`; `ScrollY` scroll container utama).

- [ ] **Step 1: Write failing unit tests untuk logika navigasi surface di file-file terkait**
  - Test di `sidebar.rs`: urutan item gabungan (`installs` + uninstalled `catalog`) dan wrap-around `delta = +1` / `-1` (termasuk daftar kosong & 1 item).
  - Test di `install_context_menu.rs`: navigasi indeks menu siklik (0..5) dan reset `selected_idx = 0` saat `set_target`.
  - Test di `setup_screen/mod.rs`: `SetupFocusTarget` siklus navigasi + two-stage `B` keluar edit sebelum no-op.
  - Test di `home_overlays.rs`: guard saat tidak ada installed game (`open_active_game_settings` & `trigger_check_update` aman mengembalikan `false` tanpa panic — Review Focus #5).

- [ ] **Step 2: Implementasikan method gamepad pada kelima file**
  - `Sidebar::select_adjacent_game`: resolve daftar target `SidebarEntry::Install(InstallId)` lalu `SidebarEntry::Catalog(String)` identik dengan `render()`, cari posisi aktif saat ini, geser dengan `cycle_index`, lalu panggil `backend.select_install` (spawn) atau `library.select_catalog_game`.
  - `HomeOverlaysView`: ekstrak logic klik tombol Primary CTA dan Check Update menjadi method helper yang dipakai bersama oleh `.on_click(...)` dan `trigger_primary_action`/`trigger_check_update` (DRY, nol duplikasi logika!).
  - `InstallContextMenu`: tambah `selected_idx: usize`, reset ke `0` di `set_target`, sorot item terpilih saat `current_input_mode(cx) == InputMode::Gamepad` dengan `bg_surface_hover` + `border_focus`, dan panggil aksi item yang sama dengan klik mouse saat `Confirm`.
  - `DialogOverlay`: di `handle_gamepad_command`, `Navigate(_)` panggil `cycle_focus`, `Confirm` eksekusi `cancel` (idx 0) atau `confirm` (idx 1), `Back` panggil `cancel`.
  - `SetupScreen`: bungkus konten card dengan `ScrollHandle` (vertical scroll), kelola `focused_target_idx: Option<usize>` + `edit_state: TwoStageEditState`, tampilkan focus ring `t.colors.border_focus` pada kontrol terfokus saat gamepad aktif, `A` pada `TextInput` masuk edit & fokus handle, `A` pada `Browse` panggil `path_input.update(cx, |p, cx| p.browse(cx))`, `B` keluar edit dulu.

- [ ] **Step 3: Verify Task 4**
  - Run: `cargo clippy -p dolphin-ui --all-targets -- -D warnings && cargo test -p dolphin-ui`
  - Expected: 0 warnings, seluruh test PASS.

---

### Task 5: `GameSettingsModal` Full Gamepad Support (4 Tabs + Confirm Overlays + Two-Stage Edit + Scroll)

**Files:**
- Modify: `ui/src/popups/game_settings/mod.rs`
- Modify: `ui/src/popups/game_settings/actions.rs`
- Modify: `ui/src/popups/game_settings/tabs.rs`

**Interfaces:**
- Consumes: `dolphin_gamepad::{Direction, GamepadCommand}`, `crate::gamepad::{TwoStageEditState, current_input_mode, cycle_index, scroll_handle_by_gamepad}`, `PathInput::browse_focus_handle`
- Produces:
  - `GameSettingsModal::handle_gamepad_command(&mut self, cmd: GamepadCommand, window: &mut Window, cx: &mut Context<Self>) -> bool`
  - `GameSettingsModal::is_editing_text(&self) -> bool`
  - `GameSettingsModal::has_confirmation_overlay(&self) -> bool`

- [ ] **Step 1: Write failing unit tests di `ui/src/popups/game_settings/mod.rs`**
  - `gamepad_tab_switching_cycles_all_four_tabs_and_resets_edit_state`.
  - `gamepad_back_exits_text_edit_before_closing_modal` (Review Focus #3).
  - `gamepad_confirm_overlay_captures_back_and_left_right_before_modal`.
  - `gamepad_focus_targets_include_dynamic_wuwa_radios_and_manage_packs`.

- [ ] **Step 2: Tambahkan `ScrollHandle`, `TwoStageEditState`, `confirm_overlay_confirm_selected: bool`, dan enum `SettingsFocusTarget`**
  - `SettingsFocusTarget` mencakup seluruh kontrol dinamis & statis per tab:
    - Tab bar (`Tab(GameSettingTab)`)
    - `Launch`: `ExecutableText`, `ExecutableBrowse`, `LaunchArgs`, `EnvVars`, `WuwaQuality(usize)` (untuk SD/HD/UHD saat game WuWa), `Close`, `Save`.
    - `Compatibility`: `Mangohud`, `Gamemode`, `Gamescope`, `GamescopeArgs`, `Close`, `Save`.
    - `Manage`: `RepairCoreOnly`, `RepairAll`, `PreflightRetry` (bila error), `PackInstall(usize)` / `PackRepair(usize)` / `PackRemove(usize)` untuk tiap optional pack sesuai status instalasinya, `OpenInstallDir`, `OpenPrefixDir`, `Close`, `Save`.
    - `Uninstall`: `DeleteGameFiles`, `DeletePrefix`, `AckToggle`, `ConfirmUninstall`, `Close`, `Save`.
  - Saat `pending_quality_download.is_some()` atau `pending_pack_removal.is_some()`:
    - `Navigate(Left/Right/Up/Down)` toggle `confirm_overlay_confirm_selected` antara `Cancel` (default aman) dan `Confirm`.
    - `Confirm` (`A`) jalankan `Cancel` atau `Confirm` overlay.
    - `Back` (`B`) batalkan overlay tanpa menutup modal.
  - Saat mode normal:
    - `PrevTab`/`NextTab` (`LB`/`RB`) pindah tab siklik (`GAME_SETTING_TABS`), keluar dari `edit_state`, reset scroll ke top, dan fokus ke item pertama tab.
    - `Navigate(Up/Down)` pindah `SettingsFocusTarget`; `Navigate(Left/Right)` pindah tab jika sedang di tab bar, atau pindah pasangan horizontal (`ExecutableText`↔`ExecutableBrowse`, `RepairCoreOnly`↔`RepairAll`, `PackRepair(i)`↔`PackRemove(i)`, `Close`↔`Save`), selain itu fallback ke `cycle_index`.
    - `Confirm` (`A`): aktivasi target (untuk `TextInput` masuk `edit_state` + fokus handle; untuk `Browse` panggil `browse(cx)`; untuk toggle/radio/button panggil handler aksi yang sama dengan klik mouse).
    - `Submit` (`Menu`): panggil `save_settings(cx)`.
    - `Back` (`B`): jika `edit_state.exit()` mengembalikan `true`, kembalikan fokus ke `self.focus_handle` tanpa menutup modal; jika tidak, panggil `close_modal(cx)`.
    - `ScrollY(delta)`: panggil `scroll_handle_by_gamepad(&self.body_scroll, delta, t.scale.gamepad_scroll_step())`.
  - Render focus ring `t.colors.border_focus` pada target yang sedang dipilih gamepad (dan tombol Cancel/Confirm pada confirmation overlay).

- [ ] **Step 3: Verify Task 5**
  - Run: `cargo clippy -p dolphin-ui --all-targets -- -D warnings && cargo test -p dolphin-ui game_settings`
  - Expected: 0 warnings, seluruh test PASS.

---

### Task 6: `DownloadGameModal` Full Gamepad Support (Two-Stage Edit + Browse + Optional Packs + Scroll)

**Files:**
- Modify: `ui/src/popups/download_wizard/mod.rs`
- Modify: `ui/src/popups/download_wizard/view.rs`

**Interfaces:**
- Consumes: `dolphin_gamepad::{Direction, GamepadCommand}`, `crate::gamepad::{TwoStageEditState, current_input_mode, cycle_index, scroll_handle_by_gamepad}`, `PathInput::browse_focus_handle`
- Produces:
  - `DownloadGameModal::handle_gamepad_command(&mut self, cmd: GamepadCommand, window: &mut Window, cx: &mut Context<Self>) -> bool`
  - `DownloadGameModal::is_editing_text(&self) -> bool`

- [ ] **Step 1: Write failing unit tests di `ui/src/popups/download_wizard/mod.rs`**
  - `gamepad_focus_targets_cover_download_and_import_modes_plus_optional_packs`.
  - `gamepad_back_exits_text_edit_before_closing_download_modal` (Review Focus #3).
  - `gamepad_confirm_toggles_optional_pack_and_triggers_retry_when_preflight_failed`.

- [ ] **Step 2: Tambahkan `body_scroll: ScrollHandle`, `edit_state: TwoStageEditState`, dan enum `DownloadFocusTarget`**
  - `DownloadFocusTarget`: `ExistingInstallToggle`, `InstallDirText`, `InstallDirBrowse`, `ExeOverrideToggle` (saat import mode), `ExePathText` + `ExePathBrowse` (saat exe override terbuka), `PrefixDirText`, `PrefixDirBrowse`, `SkipHashToggle` (mode download), `VerifyOnImportToggle` (mode import), `PreflightRetry` (bila `preflight_error.is_some()`), `OptionalPack(usize)` (untuk tiap pack di `preflight`), `Cancel`, `Submit`.
  - Implementasikan `handle_gamepad_command`:
    - `Navigate(Up/Down/Left/Right)`: geser `DownloadFocusTarget` dengan pasangan horizontal untuk `*Text`↔`*Browse` dan `Cancel`↔`Submit`.
    - `Confirm` (`A`): masuk edit pada `*Text`, panggil `browse(cx)` pada `*Browse`, toggle `ToggleSwitch` atau `toggle_optional_package`, `fetch_preflight` pada `PreflightRetry`, atau `close`/`submit`.
    - `Submit` (`Menu`): panggil `submit(cx)`.
    - `Back` (`B`): jika `edit_state.exit()`, blur ke `self.focus_handle` tanpa menutup modal; selain itu tutup modal.
    - `ScrollY(delta)`: panggil `scroll_handle_by_gamepad(&self.body_scroll, delta, t.scale.gamepad_scroll_step())`.
  - Di `view.rs`: pasang `track_scroll(&self.body_scroll)` pada container scrollable modal dan render focus ring `t.colors.border_focus` pada elemen terfokus.

- [ ] **Step 3: Verify Task 6**
  - Run: `cargo clippy -p dolphin-ui --all-targets -- -D warnings && cargo test -p dolphin-ui download`
  - Expected: 0 warnings, seluruh test PASS.

---

### Task 7: Dynamic Island Full Gamepad Support (4-Panel `LB`/`RB` Cycle + All 4 Panels + Prefix Confirm Cancel)

**Files:**
- Modify: `ui/src/dynamic_island/mod.rs`
- Modify: `ui/src/dynamic_island/profile_picker.rs`
- Modify: `ui/src/dynamic_island/panels/downloads_panel.rs`
- Modify: `ui/src/dynamic_island/panels/settings_panel/mod.rs`
- Modify: `ui/src/dynamic_island/panels/settings_panel/sections.rs`
- Modify: `ui/src/notifications/history_panel.rs`

**Interfaces:**
- Consumes: `dolphin_gamepad::{Direction, GamepadCommand}`, `crate::gamepad::{TwoStageEditState, current_input_mode, cycle_index, scroll_handle_by_gamepad}`, `PathInput::browse_focus_handle`
- Produces:
  - `NotificationIsland::is_expanded(&self) -> bool`
  - `NotificationIsland::is_editing_text(&self, cx: &App) -> bool`
  - `NotificationIsland::has_inline_confirmation(&self, cx: &App) -> bool`
  - `NotificationIsland::cycle_panel(&mut self, delta: isize, cx: &mut Context<Self>)` (mensiklus 4 panel penuh: `Menu(Downloads)` ↔ `Menu(Settings)` ↔ `History` ↔ `Profile`)
  - `NotificationIsland::handle_gamepad_command(&mut self, cmd: GamepadCommand, window: &mut Window, cx: &mut Context<Self>) -> bool`
  - `IslandDownloadsPanel::handle_gamepad_command(&mut self, cmd: GamepadCommand, window: &mut Window, cx: &mut Context<Self>) -> bool`
  - `IslandSettingsPanel::handle_gamepad_command(&mut self, cmd: GamepadCommand, window: &mut Window, cx: &mut Context<Self>) -> bool`
  - `IslandSettingsPanel::is_editing_text(&self) -> bool`
  - `IslandSettingsPanel::has_inline_confirmation(&self) -> bool`
  - `IslandSettingsPanel::cancel_inline_confirmation(&mut self, cx: &mut Context<Self>) -> bool`

- [ ] **Step 1: Write failing unit tests untuk Dynamic Island & panel-panelnya**
  - `island_cycle_panel_wraps_across_all_four_expanded_panels` (`Downloads` → `Settings` → `History` → `Profile` → `Downloads`, dan arah sebaliknya).
  - `island_back_cancels_prefix_inline_confirmation_before_collapsing` (Review Focus #4).
  - `island_back_exits_text_edit_in_settings_and_profile_before_collapsing` (Review Focus #3).
  - `island_downloads_panel_focus_targets_cover_running_queued_paused_and_completed_controls`.

- [ ] **Step 2: Implementasikan navigasi penuh di `IslandDownloadsPanel`**
  - Enum `DownloadsFocusTarget`: Running (`Pause(JobId)`, `Cancel(JobId)`), Queued (`MoveUp(JobId)`, `MoveDown(JobId)`, `StartNow(JobId)`, `Pause(JobId)`, `Cancel(JobId)`), Paused (`Resume(JobId)`, `Cancel(JobId)`), Completed (`ClearHistory`, `RemoveCompleted(JobId)`).
  - Highlight tombol terfokus saat gamepad aktif; `Navigate` pindah target; `Confirm` kirim `QueueCommand` yang identik dengan klik mouse.

- [ ] **Step 3: Implementasikan navigasi penuh di `IslandSettingsPanel`**
  - Enum `SettingsPanelFocusTarget` mencakup semua seksi nyata di `sections.rs`:
    - `Appearance`: preset accent swatches
    - `After Launch`: opsi `KeepOpen` / `SystemTray` / `Minimize` (atau opsi yang ada di `after_launch.rs`)
    - `Popup Notif`: `On` / `Off`
    - `Downloads`: `WorkersText`, `SpeedLimitText`, `SaveDownloads`, `AllowWhilePlayingToggle`
    - `Paths & Storage`: `InstallDirText`, `InstallDirBrowse`, `PrefixDirText`, `PrefixDirBrowse`, `SavePaths`
    - `Dolphin Proton`: tombol aksi Proton yang sedang aktif/enabled (install/update/verify/reinstall)
    - `Prefix Management`: jika `confirm_delete_prefix` atau `confirm_delete_game_in_prefix` aktif, trap fokus pada pasangan `[Cancel, Confirm]` inline banner; selain itu per-prefix `Delete` dan per-game `Delete Data`.
  - Integrasikan `TwoStageEditState` untuk `WorkersText`, `SpeedLimitText`, `InstallDirText`, `PrefixDirText` sehingga `B` keluar edit dulu.
  - `cancel_inline_confirmation`: membatalkan `confirm_delete_prefix` atau `confirm_delete_game_in_prefix` dan mengembalikan `true`.

- [ ] **Step 4: Implementasikan navigasi di `HistoryExpanded` (`history_panel.rs`) dan `ProfileExpanded` (`profile_picker.rs`) serta orkestrasi di `NotificationIsland` (`mod.rs`)**
  - `HistoryExpanded`: fokus target meliputi tombol `Copy` tiap item history, `Open Log Dir`, `Clear Active` (bila ada active toasts), dan `Clear History` (bila tidak disabled).
  - `ProfileExpanded`: fokus target meliputi `profile_name_input` (two-stage edit), tiap preset avatar, `Choose Photo`, dan `Reset Avatar`.
  - `NotificationIsland::handle_gamepad_command`:
    - `PrevTab`/`NextTab` → `cycle_panel(-1/+1)` dan reset indeks fokus panel target.
    - `ScrollY(delta)` → scroll `menu_scroll` (saat `Menu`) atau `history_scroll` (saat `History`).
    - `Back`: rantai prioritas persis sesuai spec → (1) keluar edit teks aktif → (2) `cancel_inline_confirmation` di `IslandSettingsPanel` → (3) `dismiss_open_dropdown` → (4) `collapse_if_expanded`.
    - `Navigate` / `Confirm` → delegasikan ke panel aktif (`Downloads`, `Settings`, `History`, `Profile`).

- [ ] **Step 5: Verify Task 7**
  - Run: `cargo clippy -p dolphin-ui --all-targets -- -D warnings && cargo test -p dolphin-ui`
  - Expected: 0 warnings, seluruh test PASS.

---

### Task 8: `RootShell` Gamepad Dispatcher, Focus Gate, Auto `InputMode`, `GamepadHintBar` Overlay & App Wiring

**Files:**
- Modify: `ui/src/root_shell/mod.rs`
- Modify: `app/Cargo.toml` (tambahkan `dolphin-gamepad = { workspace = true }` & `async-channel = { workspace = true }`)
- Modify: `app/src/window_lifecycle.rs`
- Modify: `app/src/main.rs`
- Create: `app/tests/gamepad_integration.rs`

**Interfaces:**
- Consumes: `dolphin_gamepad::{GamepadCommand, GamepadConfig, GamepadFocusGate, GamepadService, GamepadServiceEvent, GamepadServiceHandle, InputMode}`, `dolphin_components::{GamepadHintBar}`, `crate::gamepad::{GamepadHintContext, build_gamepad_hints, current_input_mode, init_gamepad_input_mode, set_input_mode, should_switch_to_pointer}`, seluruh handler gamepad dari Tasks 4–7
- Produces:
  - `RootShell::attach_gamepad_channel(&mut self, rx: async_channel::Receiver<GamepadServiceEvent>, gate: Arc<GamepadFocusGate>, window: &mut Window, cx: &mut Context<Self>)` (tanpa mengubah signature `RootShell::new(...)` / `RootShell::new_with_profile_store(...)`)
  - `RootShell::dispatch_gamepad_command(&mut self, cmd: GamepadCommand, window: &mut Window, cx: &mut Context<Self>) -> bool` (publik agar bisa diuji langsung secara deterministik di integration test!)
  - `RootShell::gamepad_focus_gate(&self) -> &Arc<GamepadFocusGate>`
  - `LauncherWindowDeps` menerima `gamepad_rx: Option<async_channel::Receiver<GamepadServiceEvent>>` dan `gamepad_gate: Arc<GamepadFocusGate>` (atau struct global `GamepadRuntimeGlobal(GamepadServiceHandle)` agar handle hidup sepanjang `App` dan ter-drop bersih saat `cx.quit()`)

- [ ] **Step 1: Write failing integration tests di `app/tests/gamepad_integration.rs`**
  - `focus_gate_blocks_dispatch_when_game_running_and_allows_when_idle` (Review Focus #1).
  - `input_mode_switches_to_gamepad_on_command_and_ignores_micro_mouse_jitter` (Review Focus #2).
  - `home_stage_gamepad_shortcuts_safe_on_uninstalled_catalog_and_b_never_quits` (Review Focus #5).
  - `z_stack_routing_respects_priority_island_over_dialog_over_modals_over_context_menu_over_home`.
  - `static_token_audit` tetap lulus untuk seluruh file baru di `components/src`, `ui/src`, `app/src`.

- [ ] **Step 2: Implementasikan dispatcher, Focus Gate sync, Auto `InputMode`, dan `GamepadHintBar` di `ui/src/root_shell/mod.rs`**
  - Simpan `gamepad_gate: Arc<GamepadFocusGate>` dan `gamepad_task: Option<Task<()>>` di `RootShell`.
  - Sinkronkan `gamepad_gate.set_game_focus_active(focus_active)` bersamaan dengan `GameFocusController` pada inisialisasi dan observer `session`.
  - Sinkronkan `gamepad_gate.set_window_active(window.is_window_active())` menggunakan `cx.observe_window_activation(window, ...)` dan inisialisasi saat `attach_gamepad_channel` / first render.
  - Pada task `cx.spawn_in(window, ...)` yang menerima `GamepadServiceEvent::Command(cmd)`:
    - Periksa `this.gamepad_gate.is_input_allowed() && window.is_window_active()`. Jika false, abaikan.
    - Panggil `this.dispatch_gamepad_command(cmd, window, cx)`.
  - Pada `dispatch_gamepad_command`:
    - Periksa `self.gamepad_gate.is_input_allowed()` (pertahanan lapis kedua!).
    - Set `InputMode::Gamepad` via `set_input_mode(InputMode::Gamepad, None, cx)`.
    - Terapkan prioritas Z-stack persis sesuai spec Bagian 6:
      1. `!setup_completed` → `setup_screen.handle_gamepad_command`
      2. `notification_island.is_expanded()` → `notification_island.handle_gamepad_command` (jika collapse, pulihkan `focus_active_overlay`)
      3. `!dialog_queue.is_empty()` → `dialog_overlay.handle_gamepad_command`
      4. `ActivePopup::GameSettings` → `game_settings_modal.handle_gamepad_command`; `ActivePopup::DownloadGame` → `download_game_modal.handle_gamepad_command`
      5. `context_menu_open` → `install_context_menu.handle_gamepad_command`
      6. Home Stage + Sidebar: `Navigate(Up/Down)` → `sidebar.select_adjacent_game(-1/+1)`, `Confirm` → `home_overlays.trigger_primary_action`, `OpenSettings` → `home_overlays.open_active_game_settings`, `CheckUpdate` → `home_overlays.trigger_check_update`, `PrevTab` → `notification_island.open_menu(Some(Downloads))`, `NextTab` → `notification_island.open_menu(Some(Settings))`, `OpenContextMenu` → buka `InstallContextMenu` untuk active installed game (no-op jika belum terinstal), `Back` → `notification_island.dismiss_download_peek`.
  - Pasang `on_mouse_down` (langsung set `InputMode::Pointer`) dan `on_mouse_move` (cek `should_switch_to_pointer(..., t.scale.gamepad_pointer_move_threshold_px)`) pada container root (baik setup shell maupun main shell!).
  - Render `GamepadHintBar` sebagai overlay `bottom-center` (`bottom(t.scale.gamepad_hint_bar_bottom())`) hanya saat `current_input_mode(cx) == InputMode::Gamepad` dengan konteks dari `build_gamepad_hints(...)`.

- [ ] **Step 3: Wire `GamepadService` di `app/src/main.rs` dan `app/src/window_lifecycle.rs`**
  - Di `app/src/main.rs`: panggil `init_gamepad_input_mode(cx)`, lalu `let (handle, rx, gate) = GamepadService::start(GamepadConfig::default());`, simpan `handle` di GPUI `Global` (`struct GamepadServiceGlobal(#[allow(dead_code)] GamepadServiceHandle)`) agar hidup sepanjang `App` dan ter-drop bersih saat exit.
  - Di `app/src/window_lifecycle.rs`: teruskan `gamepad_rx` dan `gamepad_gate` ke `RootShell::attach_gamepad_channel(...)` saat window dibuka.

- [ ] **Step 4: Full Workspace Verification**
  - Run: `cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`
  - Expected: 0 warnings, seluruh unit & integration tests (termasuk `static_token_audit` & `gamepad_integration`) PASS.
