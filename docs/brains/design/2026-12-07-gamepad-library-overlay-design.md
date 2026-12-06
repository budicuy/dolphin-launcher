# Desain Plan — Library Overlay di Mode Gamepad (Reuse `LibraryView`, Animasi, Navigasi 2D, & Guide Bar)

**Tanggal:** 2026-12-07  
**Proyek:** `dolphin-launcher` (`/home/budicuy/Dokumen/PROJEK/PROJEK/dolphin-launcher`)  
**Status:** Disetujui User (Revisi 1x pasca Code Review)

---

## 1. Ringkasan Kebutuhan & Keputusan Brainstorming

### Intent & Why
Menghadirkan akses halaman **Library** secara langsung di dalam **Mode Gamepad** dengan me-reuse UI **Library Desktop** (`LibraryView`), dilengkapi animasi buka/tutup halus (*fade + slide-up*), dukungan navigasi gamepad 2D penuh, shortcut tombol **Back/Select/View** di gamepad dan tombol **`L`** di keyboard, serta prompt **`LIBRARY`** di Guide Bar bawah — agar user dapat mencari, memfilter, menambah local game, dan membuka game tanpa keluar dari Mode Gamepad.

### Goals, Non-Goals, & Anti-Goals
- **Goals:**
  1. Menambahkan `GamepadSurface::LibraryOverlay` di `crates/gamepad-ui-ctrl` yang merender ulang `LibraryView` Desktop di dalam `GamepadShell` dengan animasi masuk/keluar (*fade + slide-up* ~180–200ms).
  2. Memetakan tombol gamepad **`Select / Back / View`** (`GamepadCommand::OpenContextMenu`) dan keyboard **`L`** untuk membuka/menutup `LibraryOverlay` dari `Home`, `Detail`, maupun 3 drawer `GlobalHud` (pola *sibling*).
  3. Menambahkan prompt **`LIBRARY`** pada Guide Bar bawah (`icons/input/gp-back.svg` yang sudah ada / `icons/input/key-l.svg` baru) pada surface `Home` & `Detail`, serta Guide Bar kontekstual (`NAVIGATE`, `SELECT`, `CLOSE`) saat `LibraryOverlay` terbuka.
  4. Menambahkan navigasi gamepad 2D penuh pada `LibraryView`: D-Pad antar `+ Add Local Game`, `Search games...` (`TwoStageEditState`), 4 filter pills (`All`, `Installed`, `Local`, `Catalog`), `Clear Search` (empty state), dan grid card responsif + auto-scroll.
  5. Memilih game di `LibraryOverlay` menutup overlay dan langsung membuka **Detail Game di Mode Gamepad** untuk game tersebut (tetap di Mode Gamepad).
  6. Merender `AddLocalGameModal` pada Layer 3 saat dibuka dari Mode Gamepad + memblokir input gamepad bocor ke belakang (`B`/`Esc` menutup modal; pengisian form tetap memakai mouse/keyboard).
- **Non-Goals:**
  - Tidak membuat desain tampilan Library terpisah khusus Mode Gamepad.
  - Tidak mengubah perilaku `LibraryView` pada Mode Desktop maupun mapping `OpenContextMenu` di Classic Mode.
  - Tidak membangun navigasi D-Pad penuh untuk seluruh form internal `AddLocalGameModal`.
- **Anti-Goals:**
  - Dilarang melempar user keluar dari Mode Gamepad ke Mode Desktop saat membuka Library atau memilih game dari Library.
  - Dilarang meng-commit perubahan UI polish yang ada di working tree sebelum seluruh fitur selesai (semua digabung nanti ke `v0.8.0`).

### Pendekatan Terpilih & Trade-off
- **Terpilih — Pendekatan A:** Reuse penuh `LibraryView` Desktop sebagai `GamepadSurface::LibraryOverlay` di dalam `GamepadShell` dengan animasi *fade + slide-up*, navigasi gamepad 2D penuh, shortcut `Select/Back` & `L`, dan Guide Bar kontekstual.
- **Trade-off:** Membutuhkan penambahan state fokus 2D & callback pemilihan game di `LibraryView` serta rendering `AddLocalGameModal` di cabang Mode Gamepad `RootShell`, tetapi menjamin 0 duplikasi UI dan pengalaman konsol yang konsisten.

### Keputusan User vs Usulan Agen
- **Keputusan User:** Pendekatan A; shortcut gamepad `Select/Back` & keyboard `L`; prompt `LIBRARY` di Guide Bar; semua perubahan digabung nanti ke `v0.8.0` (termasuk 10 file UI polish yang belum di-commit di working tree).
- **Usulan Agen:** `AddLocalGameModal` di Mode Gamepad dirender di Layer 3 + intercept `B`/`Esc` (form tetap mouse/keyboard); interaksi dengan 3 drawer `GlobalHud` memakai pola *sibling*; `B`/`Esc` dari Detail Game yang dibuka lewat Library tetap kembali ke Home Carousel (memilih game yang sama di Detail cukup menutup overlay tanpa morph ulang); state search/filter/scroll di-reset tiap kali `LibraryOverlay` dibuka ulang.

---

## 2. Ringkasan Arsitektur & Alur Data

```mermaid
flowchart TD
    A["GamepadShell (Home / Detail / Drawer)"] -- "Gamepad Select (OpenContextMenu)\natau Keyboard L" --> B["GamepadUiController\nset_library_overlay_open(true)"]
    B --> C["GamepadUiEffect::OpenLibraryOverlay\n(jika dari Drawer, tutup GlobalHud dulu)"]
    C --> D["LibraryView::reset_for_overlay_open()\n+ mulai animasi fade+slide-up (~180ms)"]
    D --> E["GamepadSurface::LibraryOverlay\nGuide Bar: NAVIGATE | SELECT | CLOSE"]
    E -- "D-Pad / A / ScrollY / B(edit)" --> F["LibraryView::handle_gamepad_command()"]
    F -- "A pada Card Game" --> G["Callback on_game_selected(install_id, game_id)\n-> tutup LibraryOverlay\n-> fokus & buka Detail Game di GamepadShell"]
    F -- "A pada + Add Local Game" --> H["NavigationEntity::open_popup(AddLocalGame)\n-> RootShell Layer 3 render AddLocalGameModal\n(intercept B/Esc, blokir input ke belakang)"]
    E -- "B / Esc / Select / L\n(saat tidak editing)" --> I["GamepadUiEffect::CloseLibraryOverlay\n-> animasi tutup -> kembali ke Home/Detail"]
    E -- "Start/Tab, Y/D, X/N\natau klik badge GlobalHud" --> J["Tutup LibraryOverlay\n-> buka Drawer tujuan (pola sibling)"]
```

---

## 3. Peta File (Create / Modify / Test)

| File | Aksi | Tanggung Jawab Tunggal |
|---|---|---|
| `assets/icons/input/key-l.svg` | Create | Ikon SVG keycap keyboard huruf `L` (`<path>` murni bebas tag `<text>`, `currentColor`, mengikuti konvensi `key-*.svg`). Ikon gamepad Select/Back me-reuse `assets/icons/input/gp-back.svg` yang sudah ada. |
| `crates/gamepad-ui-ctrl/src/lib.rs` | Modify + Test | Tambah `GamepadSurface::LibraryOverlay`, `GamepadUiEffect::{OpenLibraryOverlay, CloseLibraryOverlay, DelegateToLibrary(GamepadCommand)}`, `toggle_library_overlay(&mut self, open: bool) -> GamepadActionResult`, transisi `OpenContextMenu` & pola *sibling* dengan 3 drawer, update 2 test eksisting (`home_ignores_legacy_context_menu_and_bumpers`, `uninstalled_game_detail_locks_tabs_to_overview_with_no_sfx`), serta tambah unit test transisi state. |
| `ui/src/gamepad_mode/guide_bar.rs` | Modify + Test | Tambah `GuideIcon::{GpBack, KeyL}` (atau `GpSelect` mengarah ke `"icons/input/gp-back.svg"` dan `KeyL` ke `"icons/input/key-l.svg"`), warna, prompt `LIBRARY` pada `Home` & `Detail`, prompt `LibraryOverlay`, serta update unit test `guide_prompts` & `all_input_svgs_are_embedded_valid_and_free_of_text_tags`. |
| `ui/src/library_view/mod.rs` | Modify + Test | Tambah `new_for_gamepad_overlay()`, `LibraryFocusTarget`, `TwoStageEditState`, `ScrollHandle`, `focus_bounds`, `reset_for_overlay_open()`, `clear_gamepad_focus()`, `is_capturing_back(&self, window: &Window, cx: &App) -> bool` (mencakup fokus `search_input` via gamepad maupun klik mouse), `handle_gamepad_command()`, auto-scroll fokus, penyesuaian padding bawah (`gamepad_guide_bar_height`) & `sidebar_w = 0.0` saat overlay Mode Gamepad, serta unit test navigasi 2D & reset. |
| `ui/src/gamepad_mode/mod.rs` | Modify + Test | Tanam `library_view: Entity<LibraryView>`, animasi *fade + slide-up* buka/tutup overlay (`library_anim_started_at`, `library_anim_opening`, `library_anim_visible`), tangani `OpenLibraryOverlay` / `CloseLibraryOverlay` / `DelegateToLibrary`, helper bersama `enter_detail_for_focused_card()` (termasuk `start_morph_timer(false, cx)`) untuk `EnterDetail` & callback `on_game_selected`, cabang `GamepadSurface::LibraryOverlay` di `handle_escape()`, pengembalian fokus ke `self.focus_handle` saat keluar edit/tutup overlay, shortcut keyboard `"l"`, sinkronisasi *sibling* dengan `sync_controller_from_global_hud()`, ruang bawah `t.scale.gamepad_guide_bar_height()`, serta unit test. |
| `ui/src/root_shell/mod.rs` | Modify | Di cabang Mode Gamepad (`displayed_gamepad_mode == true`): (1) render `self.add_local_game_modal.clone()` di Layer 3 saat `ActivePopup::AddLocalGame`, (2) tambahkan `ActivePopup::AddLocalGame` ke guard `has_top_modal` di `RootShell::on_key_down` agar tombol `Esc` menutup modal (bukan `LibraryOverlay` di belakang), dan (3) intercept `GamepadCommand` di `dispatch_gamepad_command` (`Back` menutup popup, command lain dikonsumsi agar tidak bocor ke `GamepadShell`). |

---

## 4. Kontrak Interface & Skema Data

### 4.1 `crates/gamepad-ui-ctrl/src/lib.rs`
```rust
pub enum GamepadSurface {
    #[default]
    Home,
    Detail,
    DownloadsDrawer,
    SettingsDrawer,
    NotificationsDrawer,
    LibraryOverlay,
}

pub enum GamepadUiEffect {
    // ... existing variants ...
    OpenLibraryOverlay,
    CloseLibraryOverlay,
    DelegateToLibrary(GamepadCommand),
}

impl GamepadUiController {
    /// Opens or closes `LibraryOverlay` while maintaining 1-level `return_surface` (`Home`/`Detail`),
    /// delegating to `toggle_drawer` to match `toggle_*_drawer` convention.
    pub fn toggle_library_overlay(&mut self, open: bool) -> GamepadActionResult;
}
```
- Di `handle_command(cmd, game_count, embedded_capturing_back)`:
  - `Home` / `Detail` (saat `!embedded_capturing_back`): `GamepadCommand::OpenContextMenu` → `self.set_library_overlay_open(true)` + `GamepadUiEffect::OpenLibraryOverlay` (SFX `UiSfxKind::Confirm`).
  - `DownloadsDrawer` / `SettingsDrawer` / `NotificationsDrawer` (saat `!embedded_capturing_back`): `GamepadCommand::OpenContextMenu` → `self.set_library_overlay_open(true)` + `GamepadUiEffect::OpenLibraryOverlay` (SFX `UiSfxKind::Confirm`).
  - `LibraryOverlay`:
    - `GamepadCommand::Back` saat `embedded_capturing_back` → `DelegateToLibrary(GamepadCommand::Back)`.
    - `GamepadCommand::Back` atau `GamepadCommand::OpenContextMenu` saat `!embedded_capturing_back` → `self.set_library_overlay_open(false)` + `CloseLibraryOverlay` (SFX `UiSfxKind::Back`).
    - `GamepadCommand::Submit` (`Start`) / `CheckUpdate` (`Y`) / `OpenSettings` (`X`) saat `!embedded_capturing_back` → pola *sibling*: langsung beralih ke `SettingsDrawer` / `DownloadsDrawer` / `NotificationsDrawer` (`OpenSettingsDrawer` / `OpenDownloadsDrawer` / `OpenNotificationsDrawer`).
    - `Navigate(_)` / `Confirm` / `ScrollY(_)` → `DelegateToLibrary(cmd)`.

### 4.2 `ui/src/gamepad_mode/guide_bar.rs`
```rust
pub enum GuideIcon {
    // ... existing variants ...
    GpSelect, // "icons/input/gp-back.svg" (reuse aset eksisting)
    KeyL,     // "icons/input/key-l.svg"
}
```
- `guide_prompts(GamepadSurface::Home, InputMode::Gamepad)` menambahkan `GuidePrompt::new(GuideIcon::GpSelect, "LIBRARY")`.
- `guide_prompts(GamepadSurface::Detail, InputMode::Gamepad)` menambahkan `GuidePrompt::new(GuideIcon::GpSelect, "LIBRARY")`.
- `guide_prompts(GamepadSurface::Home | Detail, InputMode::Pointer)` menambahkan `GuidePrompt::new(GuideIcon::KeyL, "LIBRARY")`.
- `guide_prompts(GamepadSurface::LibraryOverlay, ...)` mengembalikan `[NAVIGATE, SELECT, CLOSE]`.

### 4.3 `ui/src/library_view/mod.rs`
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

impl LibraryView {
    pub fn new_for_gamepad_overlay(
        backend: Arc<dyn LauncherBackend>,
        library: Entity<LibraryEntity>,
        navigation: Entity<NavigationEntity>,
        on_game_selected: LibraryGameSelectCallback,
        cx: &mut Context<Self>,
    ) -> Self;

    pub fn reset_for_overlay_open(&mut self, cx: &mut Context<Self>);
    pub fn clear_gamepad_focus(&mut self, cx: &mut Context<Self>);
    /// True jika `search_input` sedang dalam mode edit gamepad ATAU sedang terfokus via klik mouse.
    pub fn is_capturing_back(&self, window: &Window, cx: &App) -> bool;
    pub fn handle_gamepad_command(
        &mut self,
        cmd: GamepadCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool;
}
```
- **Baris fokus 2D (`focus_rows_for_current_view`):**
  1. `[AddLocalGame]`
  2. `[SearchInput, Filter(All), Filter(Installed), Filter(Local), Filter(Catalog)]`
  3. Jika `items.is_empty()` dan query non-kosong: `[ClearSearch]`.
  4. Jika `!items.is_empty()`: baris grid card dikelompokkan sesuai `self.last_grid_cols` (mis. `[Card(0)..Card(cols-1)]`, `[Card(cols)..]`).
- **Two-Stage Edit & Fokus Mouse (`SearchInput`):**
  - Tekan `A`/`Enter` pada `SearchInput` masuk mode edit (`search_edit_state.enter_edit()`) & fokuskan `search_input`.
  - Jika user mengklik `search_input` dengan mouse, `is_capturing_back(window, cx)` mendeteksi `self.search_input.read(cx).focus_handle(cx).is_focused(window)` sehingga `B`/`Esc` memanggil `exit_edit()` & melepaskan fokus input (tanpa menutup `LibraryOverlay`), lalu `GamepadShell` mengembalikan fokus ke `GamepadShell::focus_handle`.
- **Pemilihan Game (`on_game_selected`):** baik klik mouse maupun tekan `A`/`Enter` pada `Card(idx)` saat `gamepad_overlay_mode == true` memanggil `on_game_selected(item.install_id, item.game_id, window, cx)` alih-alih `nav.show_game_stage()`.

### 4.4 Animasi, `handle_escape`, & Sinkronisasi `GamepadShell` (`ui/src/gamepad_mode/mod.rs`)
- **Animasi Overlay & Ruang Bawah:** `library_anim_started_at: Option<Instant>`, `library_anim_opening: bool`, `library_anim_visible: bool`, durasi `180ms` (*ease-out cubic*):
  - Opening: opacity `0.0 → 1.0`, offset `translate_y` `24px → 0px`.
  - Closing: opacity `1.0 → 0.0`, offset `translate_y` `0px → 24px`, setelah selesai `library_anim_visible = false` dan fokus dikembalikan ke `self.focus_handle`.
  - Container overlay menyisakan ruang bawah `t.scale.gamepad_guide_bar_height()` (mis. `bottom(t.scale.gamepad_guide_bar_height())`) agar baris kartu paling bawah tidak tertutup Guide Bar (`absolute bottom_0`).
- **Cabang `GamepadShell::handle_escape()`:**
  - Saat `surface == GamepadSurface::LibraryOverlay`:
    - Jika `library_view.is_capturing_back(window, cx)` → delegasikan `GamepadCommand::Back` ke `library_view`, lalu fokuskan kembali `self.focus_handle.focus(window, cx)`.
    - Jika tidak → tutup `LibraryOverlay` (`controller.toggle_library_overlay(false)` + animasi tutup + fokuskan `self.focus_handle`).
- **Callback `on_game_selected(install_id, game_id)` & Helper `enter_detail_for_focused_card()`:**
  1. Cari indeks card yang cocok di `self.build_card_refs(cx)` berdasarkan `install_id` atau `game_id`.
  2. Tutup `LibraryOverlay` (`controller.toggle_library_overlay(false)` + animasi tutup + kembalikan fokus ke `self.focus_handle`).
  3. Jika `return_surface == Detail` dan indeks game yang dipilih **sama** dengan `controller.focused_index()` → selesai (tanpa morph ulang).
  4. Selain itu: panggil `controller.set_focused_index(idx, card_count)`, lalu jalankan helper bersama `enter_detail_for_focused_card()` (yang dipakai juga oleh cabang `GamepadUiEffect::EnterDetail`): memanggil `controller.enter_detail_for(card_count, is_installed)`, mengatur `opened_target`, `detail_focus`, `scroll_overview_to_top()`, `sync_selected_card()`, sinkronisasi `game_settings_modal`, dan **`self.start_morph_timer(false, cx)`** agar `morph_phase` tidak macet di `Expanding`.

---

## 5. Penanganan Error, Edge Case, & Keamanan

1. **Keyboard `"l"` saat Mengetik di Input Text:**
   - Saat user sedang mengetik di `Search games...` (`library_view.is_capturing_back()`), di input `GameSettingsModal` (`detail_capturing`), di `SettingsPanel` (`is_editing_text`), atau di `AddLocalGameModal`, tombol `"l"` **TIDAK boleh** men-toggle `LibraryOverlay` — huruf `l` harus masuk ke input text!
2. **Transisi *Sibling* dengan `GlobalHud`:**
   - Saat `LibraryOverlay` terbuka lalu user menekan `Start`/`Tab`, `Y`/`D`, `X`/`N`, atau mengklik badge top-right `GlobalHud` via mouse: `sync_controller_from_global_hud()` mendeteksi drawer `GlobalHud` aktif, langsung memulai animasi tutup `LibraryOverlay`, dan beralih ke surface drawer tersebut.
   - Sebaliknya, saat salah satu drawer `GlobalHud` terbuka lalu user menekan `Select`/`L`: `GamepadShell` memanggil `self.global_hud.update(cx, |hud, cx| hud.close_drawer(cx))` lalu membuka `LibraryOverlay`.
3. **Add Local Game Baru dari `LibraryOverlay`:**
   - Karena `LibraryView` meng-observe `&library`, begitu user selesai menambahkan local game di `AddLocalGameModal` (Layer 3), card game baru otomatis muncul di `LibraryOverlay` di belakangnya tanpa perlu menutup/membuka ulang!
4. **Empty State & Scroll Reset:**
   - Saat filter atau search menghasilkan 0 game, fokus otomatis pindah ke `ClearSearch` (bila query non-kosong) atau tetap pada filter aktif agar tidak pernah menunjuk `Card(idx)` out-of-bounds.
5. **Validasi SVG Asset:**
   - SVG baru (`key-l.svg`) dibuat tanpa tag `<text>`, dan `GuideIcon::GpSelect` me-reuse `assets/icons/input/gp-back.svg` eksisting; keduanya diuji langsung oleh `all_input_svgs_are_embedded_valid_and_free_of_text_tags`.
6. **Guard `Escape` pada `AddLocalGameModal` di Mode Gamepad:**
   - `RootShell::on_key_down` menyertakan `ActivePopup::AddLocalGame` dalam `has_top_modal` sehingga menekan `Esc` saat `AddLocalGameModal` terbuka menutup modal tersebut, bukan `LibraryOverlay` di belakangnya.

---

## 6. Strategi Pengujian

1. **`crates/gamepad-ui-ctrl` (`cargo test -p dolphin-gamepad-ui-ctrl`):**
   - Test `OpenContextMenu` dari `Home`, `Detail`, dan `SettingsDrawer` membuka `GamepadSurface::LibraryOverlay` (`OpenLibraryOverlay`) dengan `return_surface` terjaga.
   - Test `Back` & `OpenContextMenu` dari `LibraryOverlay` menutup kembali ke `return_surface` (`Home`/`Detail`), sedangkan `Back` saat `embedded_capturing_back == true` mendelegasikan `DelegateToLibrary(Back)`.
   - Test pola *sibling*: `Submit`/`CheckUpdate`/`OpenSettings` dari `LibraryOverlay` langsung beralih ke drawer tujuan.
   - Update 2 test eksisting (`home_ignores_legacy_context_menu_and_bumpers` & `uninstalled_game_detail_locks_tabs_to_overview_with_no_sfx`) mengikuti perilaku baru `OpenContextMenu`.
2. **`ui` — `guide_bar.rs` (`cargo test -p dolphin-ui guide_bar`):**
   - Test `guide_prompts` pada `Home` & `Detail` menyertakan `LIBRARY` (`GpSelect` / `KeyL`), `LibraryOverlay` menyertakan `CLOSE`, dan `all_input_svgs_are_embedded_valid_and_free_of_text_tags` lulus untuk `gp-back.svg` & `key-l.svg`.
3. **`ui` — `library_view/mod.rs` (`cargo test -p dolphin-ui library_view`):**
   - Test `reset_for_overlay_open()` mereset search, filter ke `All`, dan fokus ke `Card(0)` / `AddLocalGame`.
   - Test navigasi D-Pad 2D antar header, filter pills, dan grid multi-kolom, serta `TwoStageEditState` pada `SearchInput` (`is_capturing_back()`).
4. **Workspace Penuh:**
   - `cargo test --workspace` & `cargo clippy --workspace --all-targets -- -D warnings`.

---

## 7. Risiko & Batasan Teknis

- **Working Tree Kotor yang Disengaja:** 10 file perbaikan UI polish (`components/src/tokens.rs`, `components/src/text_input/path_input.rs`, `ui/src/gamepad.rs`, `ui/src/library_view/mod.rs`, `ui/src/home_stage/sidebar.rs`, `ui/src/home_stage/home_overlays.rs`, `ui/src/global_hud/settings_panel.rs`, `ui/src/popups/game_settings/tabs/appearance_tab.rs`, `ui/src/popups/game_settings/tabs/launch_and_tweaks.rs`, `ui/src/popups/game_settings/actions.rs`) masih berada di working tree `main` atas permintaan user agar semuanya digabung ke `v0.8.0`. Saat masuk tahap `swarm-executor`, seluruh perubahan working tree tersebut akan dibawa masuk ke `.worktree/gamepad-library-overlay` sebagai commit awal agar `main` tetap bersih.
- **Animasi Frame Loop GPUI:** Animasi 180ms di `GamepadShell` memakai pola `cx.spawn` frame tick (`~16ms`) yang berhenti otomatis saat `progress >= 1.0` agar tidak mengonsumsi CPU saat idle.
