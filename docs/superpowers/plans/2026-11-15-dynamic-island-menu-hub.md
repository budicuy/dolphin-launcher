# Unified Dynamic Island Menu Hub & Sidebar Murni Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Menyatukan Downloads (beserta grafik metrik `SpeedChartCanvas` & manajemen antrean), Proton/Runner Manager, dan Settings minimalis ke dalam satu elemen morphing `#dynamic_island_shell` berstruktur `PROFILE | JAM | MENU | [2 Progress Badge] | BELL`, menjadikan `Sidebar` murni daftar ikon game sampai bawah, dan membersihkan tuntas seluruh halaman/routing lama (`DownloadsPage`, `RunnersPage`, `SettingsPage`, `Route`).

**Architecture:** Menggunakan pendekatan sub-view modular: `NotificationIsland` mempertahankan satu elemen morphing `#dynamic_island_shell` (`prev_shell_width_px`/`prev_shell_height_px`, animasi 2 tahap 720ms, jam 12h+detik, avatar hero, notifikasi, serta 2 chip `CircularProgressRing` idle di antara `MENU` dan `BELL`), sementara konten menu dipecah menjadi 3 child entity persisten (`IslandDownloadsPanel`, `IslandRunnersPanel`, `IslandSettingsPanel`) di `frontend/ui_shell/src/views/island_panels/` yang disambungkan via builder `IslandHubDeps`. Penghapusan warisan kode (`pages/`, `Route`, dan token yatim) dilakukan pada tahap akhir setelah seluruh fungsionalitas baru terpasang dan diuji agar workspace selalu terkompilasi bersih pada setiap task.

**Tech Stack:** Rust (edition 2024), GPUI (`gpui-ce 0.3.0`), `chrono`, `dolphin-domain`, `dolphin-backend-api`, `dolphin-backend-mock`, `dolphin-ui-kit`, `dolphin-ui-shell`, `dolphin-launcher`.

**Spec:** [docs/superpowers/specs/2026-11-15-dynamic-island-menu-hub-design.md](file:///home/budicuy/Dokumen/PROJEK/dolphin-launcher/.worktrees/dynamic-island/docs/superpowers/specs/2026-11-15-dynamic-island-menu-hub-design.md)

## Global Constraints

- Bekerja strictly di worktree `/home/budicuy/Dokumen/PROJEK/dolphin-launcher/.worktrees/dynamic-island` pada branch `feat/dynamic-island`.
- Zero literal `px(...)`, warna (`hsla`/`rgb`/`rgba`), radius, atau durasi di luar `frontend/ui_kit/src/tokens.rs` (`static_token_audit_has_no_literal_colors_or_standalone_px_outside_tokens` wajib tetap hijau).
- Seluruh animasi Dynamic Island berlangsung pada satu kontainer `#dynamic_island_shell` (`ANIM_ISLAND_MORPH_MS = 720`, horizontal kiri-kanan dulu lalu turun saat membuka).
- Semua tombol menu idle/expanded `MENU` memakai ikon-saja (`icons/menu.svg`) tanpa label teks agar lebar `316px`/`460px`/`500px` aman dari clipping, dan `BELL` selalu berada paling kanan.
- Input persisten (`TextInput`, `PathInput`, `SelectDropdown`) di ketiga panel Menu dibuat sekali pada inisialisasi sub-entity sehingga tidak kehilangan ketikan saat berpindah tab maupun tutup-buka Dynamic Island.
- Semua perubahan wajib disertai uji GPUI headless/unit yang relevan dan lulus `cargo test --workspace` serta `cargo clippy --workspace --all-targets -- -D warnings`.

## Review Focus

- Klik opsi pada `SelectDropdown` (`Default Runner`) yang merender menu deferred di luar batas `#dynamic_island_shell` (`520px`) tidak boleh dianggap klik luar yang menutup Dynamic Island, dan `Esc` pertama saat dropdown terbuka wajib menutup dropdown lebih dahulu sebelum menutup island (diuji di Task 1, Task 4, Task 5).
- Transisi dari `IdlePill` saat ada 1 atau 2 progress badge (`376px` / `436px`) menuju `MenuExpanded` (`620px`) maupun `ActiveToasts` (`460px`) harus berawal dari lebar aktual terakhir (`prev_shell_width_px`), dan perpindahan tab `Unduhan ↔ Proton ↔ Settingan` tidak boleh memicu ulang animasi morph 720ms (diuji di Task 4).
- Pada akhir animasi (`delta >= 0.995`) di `MenuExpanded`, tinggi maksimum `#dynamic_island_shell` wajib tetap terkunci oleh `island_menu_max_height()` (`520.0`) dan konten panjang bergulir bersih via `GrabScrollContainer` (diuji di Task 4).
- Penghapusan item riwayat unduhan selesai wajib mengirim `QueueCommand::RemoveCompleted` (bukan `Cancel`), serta klik preset warna aksen pada `IslandSettingsPanel` harus menyebar ke `NotificationIsland`, `clock_tooltip`, dan ketiga panel melalui `DesignTokens` global observer (diuji di Task 3 & Task 4).
- Menutup `MenuExpanded` via `Esc` atau berpindah tab ketika `filter_input` / `concurrent_downloads_input` / `default_runner_dropdown` terfokus wajib mengembalikan fokus window secara aman agar `Esc` berikutnya tetap menutup modal di lapisan bawah (diuji di Task 5).

---

### Task 1: Token Skala Dynamic Island, Bounds `SelectDropdown`, dan Aset `menu.svg`

**Files:**
- Create: `assets/icons/menu.svg`
- Modify: `frontend/ui_kit/src/tokens.rs:280-376,540-635,905-928`
- Modify: `frontend/ui_kit/src/select_dropdown.rs:35-120,315-355`

**Interfaces:**
- Produces (`dolphin-ui-kit`):
  - `ScaleTokens` fields & `const fn -> Pixels`:
    - `island_idle_width_px: 316.0` / `island_idle_width(&self) -> Pixels`
    - `island_toast_width_px: 460.0` / `island_toast_width(&self) -> Pixels`
    - `island_expanded_width_px: 500.0` / `island_expanded_width(&self) -> Pixels`
    - `island_idle_badge_slot_px: 60.0` / `island_idle_badge_slot(&self) -> Pixels`
    - `island_idle_ring_size_px: 24.0` / `island_idle_ring_size(&self) -> Pixels`
    - `island_menu_width_px: 620.0` / `island_menu_width(&self) -> Pixels`
    - `island_menu_max_height_px: 520.0` / `island_menu_max_height(&self) -> Pixels`
    - `island_chart_height_px: 112.0` / `island_chart_height(&self) -> Pixels`
  - `SelectDropdown<T>`:
    - `pub fn is_open(&self) -> bool`
    - `pub fn menu_bounds(&self) -> Option<Bounds<Pixels>>`
- Produces (asset): `assets/icons/menu.svg` (stroke `2`, `24x24`, `currentColor`).

- [ ] **Step 1: Tulis test gagal di `frontend/ui_kit/src/tokens.rs` dan `frontend/ui_kit/src/select_dropdown.rs`**

Perbarui `derived_scales_radii_and_motion_durations_are_consistent` di `frontend/ui_kit/src/tokens.rs:908-921` dan tambah test baru untuk token hub & method baru `SelectDropdown`:

```rust
// Di frontend/ui_kit/src/tokens.rs (dalam mod tests):
assert_eq!(t.scale.island_idle_width_px, 316.0);
assert_eq!(t.scale.island_idle_badge_slot_px, 60.0);
assert_eq!(t.scale.island_idle_ring_size_px, 24.0);
assert_eq!(t.scale.island_toast_width_px, 460.0);
assert_eq!(t.scale.island_expanded_width_px, 500.0);
assert_eq!(t.scale.island_menu_width_px, 620.0);
assert_eq!(t.scale.island_menu_max_height_px, 520.0);
assert_eq!(t.scale.island_chart_height_px, 112.0);
assert!(
    t.scale.island_idle_width_px + 2.0 * t.scale.island_idle_badge_slot_px
        < t.scale.island_toast_width_px
);
assert_eq!(t.scale.island_idle_width(), px(316.0));
assert_eq!(t.scale.island_idle_badge_slot(), px(60.0));
assert_eq!(t.scale.island_idle_ring_size(), px(24.0));
assert_eq!(t.scale.island_menu_width(), px(620.0));
assert_eq!(t.scale.island_menu_max_height(), px(520.0));
assert_eq!(t.scale.island_chart_height(), px(112.0));

// Di frontend/ui_kit/src/select_dropdown.rs (#[cfg(test)] mod tests):
#[test]
fn select_dropdown_exposes_open_state_and_menu_bounds_getter() {
    // Verifikasi dropdown baru tertutup dan menu_bounds awalnya None,
    // serta is_open() menjadi true sesudah toggle_open dan kembali false sesudah close().
}
```

- [ ] **Step 2: Jalankan test untuk memastikan gagal**

Run: `cargo test -p dolphin-ui-kit`
Expected: FAIL karena token baru & `is_open`/`menu_bounds` belum ada serta assertion lama masih mengharapkan `260.0`.

- [ ] **Step 3: Implementasi token di `tokens.rs`, `is_open` & `menu_bounds` di `select_dropdown.rs`, dan buat `assets/icons/menu.svg`**

- Buat `assets/icons/menu.svg` (`width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"`) berisi 3 garis horizontal simetris (atau grid/menu 3-bar yang jelas).
- Di `frontend/ui_kit/src/tokens.rs`: tambahkan 5 field baru beserta default spec dan 5 method `const fn -> Pixels`, serta perbarui nilai `island_idle_width_px = 316.0`, `island_toast_width_px = 460.0`, `island_expanded_width_px = 500.0` (catatan: pertahankan `page_sidebar_width_px` & `chart_height_px` sementara hingga Task 6 agar tidak memutus kompilasi `pages/` & `pages_state.rs`).
- Di `frontend/ui_kit/src/select_dropdown.rs`: tambah field `menu_bounds: Rc<Cell<Option<Bounds<Pixels>>>>` (diisi melalui `.on_prepaint(...)` pada `div().id("select_dropdown_menu")`, dan direset ke `None` dalam `close` serta saat `!self.open`), plus `pub fn is_open(&self) -> bool` dan `pub fn menu_bounds(&self) -> Option<Bounds<Pixels>>`.

- [ ] **Step 4: Verifikasi test & audit token lulus**

Run: `cargo test -p dolphin-ui-kit && cargo test -p dolphin-launcher --test cli_and_startup static_token_audit`
Expected: PASS (semua unit test `dolphin-ui-kit` & `static_token_audit` hijau).

- [ ] **Step 5: Commit**

```bash
git add assets/icons/menu.svg frontend/ui_kit/src/tokens.rs frontend/ui_kit/src/select_dropdown.rs
git commit -m "feat(ui_kit): add Dynamic Island hub tokens, menu icon svg, and dropdown bounds"
```

---

### Task 2: Relokasi Helper Murni ke `dolphin-ui-shell::state` & Update Test Helper

**Files:**
- Create: `frontend/ui_shell/src/state/settings_helpers.rs`
- Modify: `frontend/ui_shell/src/state/mod.rs:1-19`
- Modify: `frontend/ui_shell/src/state/queue.rs:1-15,100-136`
- Modify: `frontend/ui_shell/src/state/runners.rs:1-60`
- Modify: `frontend/ui_shell/src/pages/mod.rs:1-155` (re-export sementara dari `crate::state` tanpa duplikasi)
- Modify: `frontend/ui_shell/src/pages/settings_page.rs:1-125` (re-export sementara `settings_helpers` dari `crate::state` tanpa duplikasi)
- Modify: `frontend/ui_shell/tests/pages_state.rs:1-42,128-146`

**Interfaces:**
- Produces (`dolphin_ui_shell::state`):
  - `queue.rs`:
    - `pub fn reorder_queue_jobs(jobs: &[QueueJob], from_index: usize, to_index: usize) -> Vec<JobId>`
    - `pub fn move_job_up(jobs: &[QueueJob], index: usize) -> Vec<JobId>`
    - `pub fn move_job_down(jobs: &[QueueJob], index: usize) -> Vec<JobId>`
  - `runners.rs`:
    - `pub fn runner_filter_matches(version: &RunnerVersion, query: &str) -> bool`
    - `pub fn runners_base_directory(default_install_dir: &str) -> String`
    - `pub fn runner_family_directory(default_install_dir: &str, group_name: &str) -> String`
    - `pub fn runner_version_directory(default_install_dir: &str, group_name: &str, version: &str) -> String`
    - `pub fn collect_runner_names(groups: &[RunnerGroup]) -> Vec<String>`
  - `settings_helpers.rs`:
    - `pub fn validate_concurrent_downloads(val: &str) -> Result<u32, &'static str>`
    - `pub fn validate_speed_limit_kbps(val: &str) -> Result<u64, &'static str>`
    - `pub struct SettingsSyncDiff { ... }` & `pub fn compute_settings_sync_diff(prev: &GlobalSettings, next: &GlobalSettings) -> SettingsSyncDiff`
    - `pub struct RunnerSyncUpdate { ... }` & `pub fn settings_runner_options(groups: &[RunnerGroup]) -> Vec<String>` & `pub fn compute_runner_sync(prev_names: &[String], groups: &[RunnerGroup], default_runner: &str) -> Option<RunnerSyncUpdate>`

- [ ] **Step 1: Perbarui `frontend/ui_shell/tests/pages_state.rs` agar mengimpor helper dari `formatting` & `state`**

Ubah baris `use` di `frontend/ui_shell/tests/pages_state.rs` agar mengambil `format_bytes, format_eta, format_speed` dari `dolphin_ui_shell::formatting` dan seluruh helper queue, runner directory, runner filter, validasi, serta settings diff/sync dari `dolphin_ui_shell::state` (dan hapus ketergantungan pada `SettingsCategory` yang akan dipensiunkan di Task 6, serta tambahkan cek token `t.scale.island_menu_width_px > 0.0` dan `t.scale.island_chart_height_px > 0.0`).

- [ ] **Step 2: Jalankan test untuk memastikan gagal**

Run: `cargo test -p dolphin-ui-shell --test pages_state`
Expected: FAIL karena symbol helper belum ada di `dolphin_ui_shell::state`.

- [ ] **Step 3: Pindahkan seluruh fungsi murni ke `state/{queue.rs, runners.rs, settings_helpers.rs}` & ekspor di `state/mod.rs`**

- Pindahkan implementasi tunggal fungsi queue reorder (`reorder_queue_jobs`, `move_job_up`, `move_job_down`) ke `frontend/ui_shell/src/state/queue.rs`.
- Pindahkan fungsi filter & direktori runner + `collect_runner_names` ke `frontend/ui_shell/src/state/runners.rs`.
- Buat `frontend/ui_shell/src/state/settings_helpers.rs` memindahkan fungsi validasi + `SettingsSyncDiff` + `RunnerSyncUpdate` + `compute_settings_sync_diff` + `settings_runner_options` (memanggil `crate::state::collect_runner_names`) + `compute_runner_sync` (memanggil `crate::popups::sync_runner_selection_index` & `crate::state::collect_runner_names`).
- Tambahkan `pub mod settings_helpers; pub use settings_helpers::*;` di `frontend/ui_shell/src/state/mod.rs`.
- Di `pages/mod.rs` & `pages/settings_page.rs`: ganti definisi lama dengan `pub use crate::state::*;` agar tidak ada kode duplikat dan halaman lama masih terkompilasi hingga Task 6.

- [ ] **Step 4: Jalankan test `pages_state` dan `ui_shell` tests**

Run: `cargo test -p dolphin-ui-shell --test pages_state && cargo test -p dolphin-ui-shell --lib`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add frontend/ui_shell/src/state frontend/ui_shell/src/pages frontend/ui_shell/tests/pages_state.rs
git commit -m "refactor(ui_shell): relocate pure queue, runner, and settings helpers to state module"
```

---

### Task 3: Sub-View Panel Menu Modular (`IslandDownloadsPanel`, `IslandRunnersPanel`, `IslandSettingsPanel`)

**Files:**
- Create: `frontend/ui_shell/src/views/island_panels/mod.rs`
- Create: `frontend/ui_shell/src/views/island_panels/downloads_panel.rs`
- Create: `frontend/ui_shell/src/views/island_panels/runners_panel.rs`
- Create: `frontend/ui_shell/src/views/island_panels/settings_panel.rs`
- Modify: `frontend/ui_shell/src/views/mod.rs:1-25`
- Test Create: `frontend/ui_shell/tests/island_panels.rs`

**Interfaces:**
- Consumes (`Task 1 & Task 2`): `DesignTokens` (`island_chart_height()`, dll.), `SelectDropdown::{is_open, menu_bounds, close}`, `dolphin_ui_shell::formatting::*`, `dolphin_ui_shell::state::*`.
- Produces (`dolphin_ui_shell::views::island_panels`):
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)] pub enum IslandMenuTab { #[default] Downloads, Runners, Settings }`
  - `IslandDownloadsPanel`:
    - `pub fn new(backend: Arc<dyn LauncherBackend>, queue: Entity<QueueUiEntity>, library: Entity<LibraryEntity>, session: Entity<SessionEntity>, cx: &mut Context<Self>) -> Self`
    - Observe `queue`, `library`, `session`, & `DesignTokens`.
    - Merender `SpeedChartCanvas` (`t.scale.island_chart_height()`, Net & Disk live readout + `on_hover`), job aktif (`Pause`/`Cancel`), queued (`move_job_up`/`move_job_down`/`Prioritize`/`Pause`/`Cancel`), paused (`Resume`/`Cancel`), completed (`Clear History` -> `QueueCommand::ClearCompleted` & `Remove` -> `QueueCommand::RemoveCompleted(job.id)`), serta empty state ringkas.
  - `IslandRunnersPanel`:
    - `pub fn new(backend: Arc<dyn LauncherBackend>, runners: Entity<RunnersEntity>, session: Entity<SessionEntity>, cx: &mut Context<Self>) -> Self`
    - Observe `runners`, `session`, & `DesignTokens`.
    - `pub fn filter_input(&self) -> &Entity<TextInput>`
    - `pub fn select_group(&mut self, index: usize, cx: &mut Context<Self>)`
    - `pub fn open_runner_directory(&self, dir_path: String, cx: &mut Context<Self>)`
    - `pub fn active_focus_handles(&self, cx: &App) -> Vec<FocusHandle>`
    - Merender group pills, `filter_input`, `Open Dir`, dan daftar versi runner langsung di dalam kontainer parent `GrabScrollContainer` (tanpa nested `uniform_list`).
  - `IslandSettingsPanel`:
    - `pub type OpenRunnersTabCallback = Rc<dyn Fn(&mut App) + 'static>;`
    - `pub fn new(backend: Arc<dyn LauncherBackend>, session: Entity<SessionEntity>, runners: Entity<RunnersEntity>, on_open_runners: OpenRunnersTabCallback, cx: &mut Context<Self>) -> Self`
    - Observe `session`, `runners`, & `DesignTokens`.
    - 4 kartu minimalis:
      1. `Appearance & Lifecycle`: 5 accent swatches + **2-pill segmented toggle** (`Keep Open` | `Exit Launcher`, `#settings_lifecycle_keep_open` / `#settings_lifecycle_exit`).
      2. `Downloads`: `concurrent_downloads_input`, `speed_limit_input`, tombol `Save`, inline error state (`downloads_error: Option<SharedString>`).
      3. `Folders`: `default_install_dir_input`, `default_prefix_dir_input`, tombol `Save Paths`.
      4. `Compatibility`: `default_runner_dropdown: Entity<SelectDropdown<String>>` + tombol `Manage Proton →` (`#settings_open_runners_btn`) yang memanggil `on_open_runners`.
    - Accessors & lifecycle helpers:
      - `pub fn set_exit_after_launch(&mut self, exit_after_launch: bool, cx: &mut Context<Self>)`
      - `pub fn save_download_settings(&mut self, cx: &mut Context<Self>)`
      - `pub fn save_file_paths(&mut self, cx: &mut Context<Self>)`
      - `pub fn concurrent_downloads_input(&self) -> &Entity<TextInput>`
      - `pub fn speed_limit_input(&self) -> &Entity<TextInput>`
      - `pub fn default_install_dir_input(&self) -> &Entity<PathInput>`
      - `pub fn default_prefix_dir_input(&self) -> &Entity<PathInput>`
      - `pub fn default_runner_dropdown(&self) -> &Entity<SelectDropdown<String>>`
      - `pub fn downloads_error(&self) -> Option<&SharedString>`
      - `pub fn has_open_dropdown(&self, cx: &App) -> bool`
      - `pub fn open_dropdown_menu_bounds(&self, cx: &App) -> Option<Bounds<Pixels>>`
      - `pub fn close_open_popups(&self, cx: &mut App)`
      - `pub fn active_focus_handles(&self, cx: &App) -> Vec<FocusHandle>`

- [ ] **Step 1: Tulis failing test suite `frontend/ui_shell/tests/island_panels.rs`**

Uji ketiga panel dalam headless GPUI window:
1. `downloads_panel_renders_chart_and_dispatches_remove_completed_and_reorder`: pasang snapshot running/queued/paused/completed + telemetry samples, draw, panggil `RemoveCompleted(job.id)` untuk job selesai (pastikan backend tidak menerima error `NotFound` seperti jika mengirim `Cancel`), serta uji `DesignTokens` accent observation.
2. `runners_panel_filters_versions_switches_groups_and_opens_directory`: verifikasi `filter_input`, `select_group`, `open_runner_directory` menghasilkan `BackendEvent::Toast` sukses dari `MockBackend`.
3. `settings_panel_validates_downloads_saves_lifecycle_and_invokes_open_runners_callback`: verifikasi `save_download_settings` dengan `"99"` mengisi `downloads_error().is_some()`, dengan `"4"` mem-patch `GlobalSettings`, `set_exit_after_launch(true)` langsung mem-patch `exit_after_launch = true`, `DesignTokens` accent update memicu re-render panel, `default_runner_dropdown` membuka/mengembalikan `has_open_dropdown`/`close_open_popups`, dan trigger `on_open_runners` terpanggil.

- [ ] **Step 2: Jalankan test untuk memastikan gagal**

Run: `cargo test -p dolphin-ui-shell --test island_panels`
Expected: FAIL karena modul `island_panels` belum ada.

- [ ] **Step 3: Implementasikan `views/island_panels/{mod.rs, downloads_panel.rs, runners_panel.rs, settings_panel.rs}` & ekspor di `views/mod.rs`**

- Pastikan seluruh styling memakai `DesignTokens` (`t.scale.*`, `t.colors.*`, `t.radius.*`, `t.typography.*`) tanpa literal `px(...)` atau warna.
- Pada `IslandSettingsPanel`, pastikan `downloads_error` bersih saat validasi berikutnya sukses, dan gunakan `sync_settings_from_session` + `sync_runner_options_from_runners` memakai `compute_settings_sync_diff` / `compute_runner_sync` agar update asinkron tidak menimpa ketikan user.
- Tambahkan `cx.observe_global::<DesignTokens>(|_, cx| cx.notify()).detach()` di ketiga panel.

- [ ] **Step 4: Jalankan test `island_panels` dan audit token**

Run: `cargo test -p dolphin-ui-shell --test island_panels && cargo test -p dolphin-launcher --test cli_and_startup static_token_audit`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add frontend/ui_shell/src/views/island_panels frontend/ui_shell/src/views/mod.rs frontend/ui_shell/tests/island_panels.rs
git commit -m "feat(ui_shell): add modular Dynamic Island Downloads, Runners, and minimalist Settings panels"
```

---

### Task 4: Integrasi `NotificationIsland` Hub (`PROFILE | JAM | MENU | [2 Badges] | BELL`, Morphing & Guard Dropdown)

**Files:**
- Modify: `frontend/ui_shell/src/views/notification_island.rs:1-60,143-320,355-585,712-962,1020-1120,1661-1858`
- Modify: `frontend/ui_shell/src/views/mod.rs:15-21`
- Modify: `frontend/ui_shell/tests/notification_island.rs` (update idle layout + tambah test lengkap 2 progress badges, tab switching, `SelectDropdown` guard, height cap)

**Interfaces:**
- Consumes (`Task 1 & Task 3`): `IslandMenuTab`, `IslandDownloadsPanel`, `IslandRunnersPanel`, `IslandSettingsPanel`, `ScaleTokens::{island_menu_width, island_menu_max_height, island_idle_badge_slot, island_idle_ring_size, island_chart_height}`, `icons/menu.svg`.
- Produces (`dolphin_ui_shell::views::notification_island`):
  - `pub struct IslandHubDeps { pub backend: Arc<dyn LauncherBackend>, pub library: Entity<LibraryEntity>, pub queue: Entity<QueueUiEntity>, pub runners: Entity<RunnersEntity> }`
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum IslandMode { IdlePill, ActiveToasts, HistoryExpanded, ProfileExpanded, MenuExpanded(IslandMenuTab) }`
  - Methods pada `NotificationIsland`:
    - `pub fn with_hub_deps(mut self, deps: IslandHubDeps, cx: &mut Context<Self>) -> Self`
    - `pub fn open_menu(&mut self, tab: Option<IslandMenuTab>, cx: &mut Context<Self>)`
    - `pub fn select_menu_tab(&mut self, tab: IslandMenuTab, cx: &mut Context<Self>)`
    - `pub fn active_menu_tab(&self) -> IslandMenuTab`
    - `pub fn downloads_panel(&self) -> Option<&Entity<IslandDownloadsPanel>>`
    - `pub fn runners_panel(&self) -> Option<&Entity<IslandRunnersPanel>>`
    - `pub fn settings_panel(&self) -> Option<&Entity<IslandSettingsPanel>>`
    - `pub fn dismiss_open_dropdown(&self, cx: &mut App) -> bool`
    - `pub fn active_inactive_input_focus_handles(&self, cx: &App) -> Vec<FocusHandle>`
    - `pub fn debug_idle_menu_bounds(&self) -> Option<Bounds<Pixels>>`
    - `pub fn debug_idle_game_badge_bounds(&self) -> Option<Bounds<Pixels>>`
    - `pub fn debug_idle_runner_badge_bounds(&self) -> Option<Bounds<Pixels>>`
    - `pub fn debug_mode_epoch(&self) -> u64`

- [ ] **Step 1: Perbarui & tambah failing tests di `frontend/ui_shell/tests/notification_island.rs`**

- Perbarui test `idle_mode_renders_avatar_clock_and_notification_bell_without_overlap`: verifikasi urutan posisi kiri ke kanan **`avatar <= clock <= menu <= bell`** tanpa tumpang tindih (`debug_idle_bounds()` + `debug_idle_menu_bounds()`), serta badge game/runner adalah `None` saat 0 unduhan.
- Tambahkan test baru:
  1. `idle_mode_shows_active_game_and_runner_progress_badges_between_menu_and_bell`: isi `QueueUiEntity` (1 running + 1 queued) dan `RunnersEntity` (1 downloading `0.45`), gambar frame, pastikan **`menu.right() <= game_badge.left() && game_badge.right() <= runner_badge.left() && runner_badge.right() <= bell.left()`** (`BELL` tetap paling kanan), pastikan kedua badge muncul saat aktif dan menghilang ketika queue kosong & runner `installed = true`. Verifikasi klik badge (atau pemanggilan `open_menu`) membuka `IslandMode::MenuExpanded(IslandMenuTab::Downloads)` / `IslandMenuTab::Runners`.
  2. `menu_tab_switching_does_not_replay_morph_epoch_and_preserves_width_transition`: verifikasi masuk `MenuExpanded(Downloads)` dari `IdlePill` 2-badge menaikkan `mode_epoch` sekali, sedangkan pindah tab `Downloads -> Runners -> Settings` **tidak** mengubah `debug_mode_epoch()`, dan `target_shell_width_px` tidak menyusut mendadak saat membuka dari 2-badge idle.
  3. `menu_expanded_keeps_max_height_cap_and_protects_select_dropdown_outside_clicks_and_esc`: verifikasi setelah morph selesai shell bounds tinggi `<= 520px` saat isi panjang, simulasi `on_mouse_down` di dalam `default_runner_dropdown().menu_bounds()` tidak memicu `collapse_if_expanded` sementara klik di luar bounds keduanya menutup dropdown & island, serta `dismiss_open_dropdown` memproses dropdown terbuka dulu sebelum `collapse_if_expanded`.

- [ ] **Step 2: Jalankan test `notification_island` untuk memastikan gagal**

Run: `cargo test -p dolphin-ui-shell --test notification_island`
Expected: FAIL karena `IslandHubDeps`, `MenuExpanded`, badge bounds, dan method baru belum ada.

- [ ] **Step 3: Implementasikan perubahan pada `frontend/ui_shell/src/views/notification_island.rs` & ekspor di `views/mod.rs`**

Rincian implementasi kritis yang wajib akurat:
- **Observer `DesignTokens` global:** di `NotificationIsland::new`, daftarkan `cx.observe_global::<DesignTokens>(|this, cx| { this.clock_tooltip.update(cx, |_, cx| cx.notify()); cx.notify(); }).detach();`.
- **Progress counts helper:**
  - `active_game_download_stats(cx) -> Option<(usize, f32)>`: bila `running.is_some()` atau `!queued.is_empty()`, kembalikan `Some((count, progress))` di mana `count = usize::from(snap.running.is_some()) + snap.queued.len()` dan `progress` diambil via `q.live_progress_for(&job.id, job.progress)` pada `running` atau `0.0`.
  - `active_runner_download_stats(cx) -> Option<(usize, f32)>`: kumpulkan semua `RunnerVersion` dengan `rv.downloading` across `runner_groups`, bila tidak kosong kembalikan `Some((items.len(), sum_progress / items.len() as f32))`.
- **Idle pill & expanded header:**
  - `render_menu_button`: kapsul `h(t.scale.control_height_sm()).w(t.scale.control_height_sm())` berisi `svg().path("icons/menu.svg").size(t.scale.icon_sm())` (highlight `bg_surface_elevated` saat `MenuExpanded(_)`, capturing `debug_idle_menu_bounds`), klik memanggil `open_menu(None, cx)`.
  - `render_idle_progress_badge`: kontainer clickable berisi `div().relative().size(t.scale.island_idle_ring_size())` dengan `CircularProgressRing::new(progress).size(t.scale.island_idle_ring_size())` + ikon SVG terpusat (`"icons/download.svg"` atau `"icons/cpu.svg"` berukuran `t.scale.icon_sm()`) + badge pill angka di kanan ring, capturing `debug_idle_game_badge_bounds` / `debug_idle_runner_badge_bounds`; klik memanggil `open_menu(Some(tab), cx)`.
  - Susunan `IdlePill`: `[avatar] [clock_tooltip] [menu_btn] [game_badge?] [runner_badge?] [bell_btn]`.
  - Susunan `render_expanded_top_bar` & `ProfileExpanded` `hero_row`: tempatkan `render_menu_button` tepat di sebelah kiri `render_bell_button` (+ `Clear All` jika ada toast di bar).
- **Lebar/tinggi & anti-jitter morph:**
  - Track `prev_shell_width_px: f32`.
  - `sync_stack_and_mode_transitions`: cek `let same_menu_family = matches!((self.last_mode, next_mode), (IslandMode::MenuExpanded(_), IslandMode::MenuExpanded(_)));`. Hanya bump `mode_epoch` dan update `prev_mode`/`prev_shell_width_px`/`prev_shell_height_px` bila `next_mode != self.last_mode && !same_menu_family`! Selalu perbarui `self.last_mode = next_mode`.
  - Pada `render`: ketika `mode` adalah `IslandMode::MenuExpanded(_)`, **selalu** set `.max_h(t.scale.island_menu_max_height()).flex().flex_col()` baik saat `delta < 0.995` (melalui `cur_h.min(...)`) maupun ketika animasi selesai (`delta >= 0.995`), dan bungkus body panel aktif dalam `GrabScrollContainer` dengan `.flex_1().min_h_0()` + `.max_height(...)` yang muat di dalam `520px` di bawah header + segmented tab bar.
- **`SelectDropdown` & popup hygiene:**
  - Pada `#dynamic_island_shell.on_mouse_down_out`: cek `if let Some(menu_bounds) = self.open_dropdown_menu_bounds(cx) { if menu_bounds.contains(&event.position) { return; } }`, lalu panggil `self.close_open_child_popups(cx); self.collapse_if_expanded(cx);`.
  - Pada `select_menu_tab`, `open_menu`, `open_history`, `open_profile`, dan `collapse_if_expanded`: panggil `self.close_open_child_popups(cx);`.
  - Jangan lupa `collapse_if_expanded` hanya `self.expanded_panel.take()` agar `ActiveToasts` tidak terhapus.
- Ekspor `IslandHubDeps`, `IslandMenuTab` (dan helper relevan) di `frontend/ui_shell/src/views/mod.rs`.

- [ ] **Step 4: Jalankan test `notification_island` dan audit token**

Run: `cargo test -p dolphin-ui-shell --test notification_island && cargo test -p dolphin-launcher --test cli_and_startup static_token_audit`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add frontend/ui_shell/src/views/notification_island.rs frontend/ui_shell/src/views/mod.rs frontend/ui_shell/tests/notification_island.rs
git commit -m "feat(ui_shell): unify Dynamic Island bar, progress badges, and MenuExpanded transitions"
```

---

### Task 5: Sidebar Murni & Integrasi Penuh di `RootShell` + Reactive Tests

**Files:**
- Modify: `frontend/ui_shell/src/views/sidebar.rs:1-145,165-420,490-515,610-715`
- Modify: `frontend/ui_shell/src/views/root_shell.rs:1-215,370-575`
- Modify: `frontend/ui_shell/tests/reactive_gpui.rs:200-325,365-415,565-605,950-1240`

**Interfaces:**
- Consumes (`Task 4`): `IslandHubDeps`, `IslandMode::MenuExpanded`, `NotificationIsland::{with_hub_deps, dismiss_open_dropdown, active_inactive_input_focus_handles, downloads_panel, runners_panel, settings_panel}`.
- Changes (`Sidebar`):
  - `pub fn new(backend: Arc<dyn LauncherBackend>, library: Entity<LibraryEntity>, navigation: Entity<NavigationEntity>, cx: &mut Context<Self>) -> Self` (tanpa parameter `queue: Entity<QueueUiEntity>`!).
- Changes (`RootShell`):
  - Hapus field & getter `downloads_page`, `runners_page`, `settings_page`.
  - `NotificationIsland` dipasang `.with_hub_deps(IslandHubDeps { backend, library, queue, runners }, cx)`.

- [ ] **Step 1: Perbarui `frontend/ui_shell/tests/reactive_gpui.rs` ke arsitektur baru**

- Hapus seluruh observasi & assertion ke `settings_page`, `downloads_page`, `runners_page`, serta navigasi `Route::Downloads`/`Route::Runners`/`Route::Home` (ganti dengan `island.open_menu(Some(IslandMenuTab::Downloads | Runners | Settings), cx)`).
- Arahkan test observasi `DesignTokens` ke `island`, `downloads_panel`, `runners_panel`, dan `settings_panel` (menggantikan 3 page lama).
- Arahkan test `Downloads` & `Runners` (rendering job aktif/queued/paused/completed, `SpeedChartCanvas` + `QueueUiEntity`/`LibraryEntity` observation, `runner_family_directory` / `runner_version_directory` dari `dolphin_ui_shell::state`, filter runner + `select_group` + `open_runner_directory`) melalui `island.read(cx).downloads_panel()` & `runners_panel()`.
- Uji `Sidebar` tidak lagi memiliki ketergantungan `QueueUiEntity` & tidak merender `#sidebar_bottom_nav` (klik game card + brand logo tetap bekerja normal).
- Tambah test `Esc` bertingkat & pemulihan stale focus pada `MenuExpanded(Settings)`: buka `GameSettings` modal, buka `MenuExpanded(Settings)`, buka `default_runner_dropdown` dan fokuskan `concurrent_downloads_input`:
  - `Esc` ke-1 -> menutup dropdown sementara `MenuExpanded` masih terbuka!
  - `Esc` ke-2 -> menutup `MenuExpanded` tanpa me-dismiss `GameSettings` modal dan window tetap terfokus (`win.focused(app).is_some()`),
  - `Esc` ke-3 -> menutup `GameSettings` modal!

- [ ] **Step 2: Jalankan test `reactive_gpui` untuk memastikan gagal**

Run: `cargo test -p dolphin-ui-shell --test reactive_gpui`
Expected: FAIL karena `RootShell` & `NotificationIsland` akses/sidebar lama masih berbeda.

- [ ] **Step 3: Bersihkan `Sidebar` & sambungkan `RootShell`**

- Di `frontend/ui_shell/src/views/sidebar.rs`:
  - Hapus field `queue`, `downloads_tooltip`, `runners_tooltip`, `settings_tooltip`; hapus argumen `queue` dari `Sidebar::new(...)`; hapus detached observer `queue` di `new`; hapus `build_downloads_tooltip`, `build_nav_icon_tooltip`, dan `#sidebar_bottom_nav` di `render()`.
  - Sederhanakan `sync_nav_tooltips` agar hanya memperbarui `add_tooltip`.
  - Hapus `nav.navigate_to(Route::Home)` dari klik logo & kartu game (`left_click`).
  - Pastikan `sidebar_game_list` `flex_1()` mengisi penuh sampai paling bawah rail.
- Di `frontend/ui_shell/src/views/root_shell.rs`:
  - Hapus `downloads_page`, `runners_page`, `settings_page` beserta inisialisasi, getter, dan cabang `Route::{Downloads, Runners, Settings}` di `render()` Layer 1 (selalu render `home_stage`).
  - Pass `IslandHubDeps` ke `NotificationIsland::new(...).with_hub_deps(..., cx)`.
  - Sesuaikan `Sidebar::new(...)` tanpa `queue`.
  - Di `capture_key_down("escape")`: coba `island.update(cx, |i, cx| i.dismiss_open_dropdown(cx))` terlebih dahulu (`stop_propagation()` jika `true`), baru `collapse_if_expanded(cx)` (+ pulihkan fokus active overlay + `stop_propagation()`).
  - Di pemeriksaan stale focus dalam `RootShell::render`: cek `active_inactive_input_focus_handles(cx)` dari `NotificationIsland` (selain `profile_name_input`) agar fokus pada input/dropdown panel atau tab yang sudah ditutup/diganti langsung dialihkan kembali ke active overlay (`focus_active_overlay`).

- [ ] **Step 4: Jalankan test `reactive_gpui` & `notification_island` & `island_panels`**

Run: `cargo test -p dolphin-ui-shell --test reactive_gpui --test notification_island --test island_panels`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add frontend/ui_shell/src/views/sidebar.rs frontend/ui_shell/src/views/root_shell.rs frontend/ui_shell/tests/reactive_gpui.rs
git commit -m "refactor(ui_shell): wire Menu hub into RootShell and make Sidebar a pure game list"
```

---

### Task 6: Penghapusan Total Kode Warisan (`pages/`, `Route`, Token Yatim) & Verifikasi Akhir Workspace

**Files:**
- Delete: `frontend/ui_shell/src/pages/downloads_page.rs`
- Delete: `frontend/ui_shell/src/pages/runners_page.rs`
- Delete: `frontend/ui_shell/src/pages/settings_page.rs`
- Delete: `frontend/ui_shell/src/pages/mod.rs`
- Modify: `frontend/ui_shell/src/lib.rs:1-12` (hapus `pub mod pages;`)
- Modify: `shared/domain/src/navigation.rs:1-18` (hapus `pub enum Route`)
- Modify: `frontend/ui_shell/src/state/navigation.rs:1-85` (hapus `route`, `navigate_to`, dan cabang ke-5 pada `dismiss_top_layer`)
- Modify: `frontend/ui_kit/src/tokens.rs:302-380,623-632` (hapus `page_sidebar_width_px`/`page_sidebar_width()` dan `chart_height_px`/`chart_height()`)
- Modify: `frontend/ui_shell/tests/pages_state.rs:127-146` (hapus assertion `page_sidebar_width_px`/`chart_height_px` lama, uji `island_menu_*` tokens)
- Modify: `frontend/ui_shell/tests/navigation_and_lru.rs:1-35` (hapus `Route` & update test 4-layer `dismiss_top_layer`)

- [ ] **Step 1: Perbarui `tests/navigation_and_lru.rs` & `tests/pages_state.rs` (hapus referensi `Route` & token yatim)**

- Di `frontend/ui_shell/tests/navigation_and_lru.rs:1-33`: hapus import `Route`, hapus field `route` pada struct literal `NavigationState`, dan akhiri assertion setelah `!nav.manifests_drawer_open` bahwa `assert!(!nav.dismiss_top_layer())`.
- Di `frontend/ui_shell/tests/pages_state.rs:132-133`: ganti assertion `page_sidebar_width_px` & `chart_height_px` dengan assertion token aktif (`island_menu_width_px`, `island_menu_max_height_px`, `island_chart_height_px`).

- [ ] **Step 2: Jalankan test untuk memastikan error bila `NavigationState` masih punya `route`**

Run: `cargo test -p dolphin-ui-shell --test navigation_and_lru`
Expected: FAIL compile (`NavigationState` struct literal tidak lagi menerima field yang tidak lengkap / masih mewajibkan `route`).

- [ ] **Step 3: Hapus tuntas `pages/`, `Route`, `NavigationState.route`, dan token yatim**

- Hapus direktori/file `frontend/ui_shell/src/pages/{downloads_page.rs, runners_page.rs, settings_page.rs, mod.rs}` dan hapus `pub mod pages;` di `frontend/ui_shell/src/lib.rs`.
- Hapus `pub enum Route` di `shared/domain/src/navigation.rs`.
- Hapus `route: Route` & `navigate_to()` serta update `dismiss_top_layer()` doc + body di `frontend/ui_shell/src/state/navigation.rs`.
- Hapus `page_sidebar_width_px` + `page_sidebar_width()` dan `chart_height_px` + `chart_height()` di `frontend/ui_kit/src/tokens.rs`.

- [ ] **Step 4: Verifikasi tidak ada sisa warisan kode & seluruh suite workspace hijau**

Run:
```bash
! rg -n "\b(DownloadsPage|RunnersPage|SettingsPage|SettingsCategory|sidebar_bottom_nav|nav_downloads_button|nav_runners_button|nav_settings_button|page_sidebar_width|chart_height_px|Route::|enum Route|pub mod pages|pages::)\b" shared/ backend/ frontend/ --glob '!target/*'
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```
Expected: Command `rg` tidak menemukan sisa apa pun (exit 1 yang dibalik `!`), `cargo test --workspace` semua PASS termasuk `static_token_audit_has_no_literal_colors_or_standalone_px_outside_tokens`, dan `cargo clippy` PASS dengan 0 warning!

- [ ] **Step 5: Commit**

```bash
git add -A
git commit -m "chore(ui_shell): remove legacy Downloads, Runners, Settings pages and Route enum"
```

---

## Self-Review Checklist (Terverifikasi Sebelum Handoff)

1. **Cakupan Spec (`docs/superpowers/specs/2026-11-15-dynamic-island-menu-hub-design.md`):**
   - Bar idle `PROFILE | JAM | MENU | [2 Badges] | BELL` dengan `BELL` paling kanan → Task 1 & Task 4.
   - Dynamic width + non-jitter tab switching + max height `<= 520px` post-morph + `SelectDropdown` bounds/Esc protection → Task 1, Task 3, Task 4, Task 5.
   - Panel `Unduhan` (`SpeedChartCanvas` + `QueueCommand::RemoveCompleted`), `Proton`, dan `Settingan` minimalis (5 accent, 2-pill segmented lifecycle, Downloads + inline error, Folders, Default Runner + `Manage Proton →`) → Task 3.
   - `Sidebar` murni deretan game sampai bawah + `RootShell` always `HomeStage` + penghapusan total `pages/`, `Route`, dan token yatim → Task 5 & Task 6.
2. **Konsistensi Tipe & Simbol:** Seluruh nama file, tipe (`Arc<dyn LauncherBackend>`, `IslandHubDeps`, `IslandMenuTab`, `IslandDownloadsPanel`, `IslandRunnersPanel`, `IslandSettingsPanel`), token (`ScaleTokens`), dan enum (`QueueCommand::RemoveCompleted`) sinkron antartask.
3. **Proporsi & TDD:** Setiap task memiliki langkah Test -> Fail -> Minimal Code -> Pass -> Commit tanpa placeholder `"TBD"`.
