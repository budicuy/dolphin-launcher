# Desain Unified Dynamic Island Menu Hub & Sidebar Murni

**Tanggal:** 2026-11-15  
**Branch Target:** `feat/dynamic-island`  
**Status:** Menunggu Persetujuan Desain

---

## 1. Latar Belakang & Tujuan

Saat ini navigasi manajemen aplikasi pada `HyperX Gaming Launcher` masih terbagi ke dua pola:
1. **Top-center Dynamic Island** (`NotificationIsland` di `frontend/ui_shell/src/views/notification_island.rs`) dengan tata letak idle `[ PROFILE | JAM | BELL ]`.
2. **Sidebar navigasi bawah** (`#sidebar_bottom_nav` di `frontend/ui_shell/src/views/sidebar.rs`) yang memicu perpindahan halaman penuh (`DownloadsPage`, `RunnersPage`, `SettingsPage`) lewat `Route::{Home, Downloads, Runners, Settings}`.

Perubahan ini menyatukan **Downloads (termasuk grafik metrik throughput & antrean)**, **Proton/Runner Manager**, dan **Settings (desain minimalis)** langsung ke dalam satu elemen morphing `#dynamic_island_shell`, sekaligus membersihkan Sidebar agar murni menjadi daftar ikon game sampai ke bawah dan menghapus seluruh warisan kode halaman lama tanpa sisa.

---

## 2. Tata Letak & Perilaku Visual Dynamic Island

### 2.1 Kondisi Idle / Minimize

Urutan komponen di dalam kapsul idle mengikuti struktur:

```text
Saat 0 unduhan berjalan/antre:
  ╭────────────────────────────────────────────╮
  │  (Profile)   9:05 PM   (≡)       (Bell)    │
  ╰────────────────────────────────────────────╯

Saat ada unduhan game (QueueUiEntity) dan/atau Proton (RunnersEntity):
  ╭─────────────────────────────────────────────────────────────────────╮
  │  (Profile)  9:05 PM  (≡)   (◌dl)[2]   (◌cpu)[1]          (Bell [3]) │
  ╰─────────────────────────────────────────────────────────────────────╯
```

Aturan penempatan & interaksi:
1. **`PROFILE` (kiri):** Avatar lingkaran (`t.scale.avatar_sm()` = `26px`) — klik membuka `ProfileExpanded`.
2. **`JAM` (tengah-kiri):** Jam format 12 jam tanpa detik (`9:05 PM`) beserta tooltip tanggal singkat (`16 Nov 2026`).
3. **`MENU` (tengah-kanan):** Tombol kapsul ikon-saja (`t.scale.control_height_sm()` = `32px`) memakai ikon baru `icons/menu.svg` + `TooltipWrapper` `"Menu"` (tanpa teks statis di dalam tombol agar lebar kapsul idle & toast tetap lapang tanpa terpotong). Klik membuka/toggle `MenuExpanded` ke tab terakhir yang digunakan (default `Unduhan`).
4. **Progress Badges (tepat di sebelah kiri `BELL`):**
   - **Game Download Badge:** Tampil dinamis hanya bila `active_game_count > 0` (`running.is_some()` + `queued.len()` pada `QueueUiEntity`). Merender `CircularProgressRing` berukuran `t.scale.island_idle_ring_size()` (`24px`) dengan `icons/download.svg` terpusat di dalam lingkaran + badge counter angka di samping kanan ring. Progres lingkaran mengambil `live_progress_for` job yang sedang berjalan (atau `0.0` bila hanya mengantre). Klik langsung membuka `MenuExpanded(IslandMenuTab::Downloads)`.
   - **Proton/Runner Download Badge:** Tampil dinamis hanya bila `active_runner_count > 0` (jumlah `RunnerVersion` dengan `downloading == true` pada `RunnersEntity`). Merender `CircularProgressRing` berukuran sama dengan `icons/cpu.svg` terpusat di dalam lingkaran + badge counter angka di samping kanan ring. Progres lingkaran adalah rata-rata progres dari seluruh runner yang sedang mengunduh. Klik langsung membuka `MenuExpanded(IslandMenuTab::Runners)`.
5. **`BELL` (ujung paling kanan):** Selalu berada di sisi paling kanan kapsul, menampilkan `icons/bell.svg` dan pill `unread_count` (aksen merah bila ada error yang belum dibaca) — klik membuka `HistoryExpanded`.

### 2.2 Dimensi Kapsul & Animasi Morphing

Seluruh mode tetap berada **di dalam satu elemen `#dynamic_island_shell`** dengan animasi 2 tahap (`morph_progress`, `ANIM_ISLAND_MORPH_MS = 720ms`): melebar horizontal kiri-kanan terlebih dahulu lalu turun ke bawah saat membuka, serta menarik tinggi ke atas terlebih dahulu lalu menyempit ke lebar kapsul idle saat menutup.

Anggaran lebar via token (`ScaleTokens` di `frontend/ui_kit/src/tokens.rs`):
- **`IdlePill`:**
  - Lebar dasar (0 badge aktif): `island_idle_width_px = 316.0` (cukup untuk `PROFILE [26]` + `JAM [~60]` + `MENU [32]` + `BELL [32–66]` + padding & gap tanpa clipping).
  - Tambahan per active progress badge: `island_idle_badge_slot_px = 60.0` per badge aktif (`376.0` untuk 1 badge aktif, `436.0` untuk 2 badge aktif bersamaan).
- **`ActiveToasts`:** `island_toast_width_px = 460.0` (dinaikkan dari `420.0` agar tetap lebih lebar daripada `IdlePill` 2-badge `436.0` dan mampu menampung `PROFILE` + jam-detik-tanggal + `MENU` + `BELL` + `Clear All` tanpa clipping).
- **`HistoryExpanded` / `ProfileExpanded`:** `island_expanded_width_px = 500.0` (dinaikkan tipis dari `480.0` agar `ProfileExpanded` hero row `64px` avatar + jam-detik-tanggal + `MENU` + `BELL` punya ruang longgar).
- **`MenuExpanded(_)`:** `island_menu_width_px = 620.0` (ruang lega untuk grafik `SpeedChartCanvas`, kontrol antrean, daftar versi Proton, dan `PathInput` Settingan).

Manajemen transisi & tinggi (`NotificationIsland`):
- Tambahkan field `prev_shell_width_px: f32` (paralel dengan `prev_shell_height_px`) serta helper `target_shell_width_px(mode, active_badge_slots, &t)` sehingga animasi pelebaran/penyempitan selalu dimulai dari lebar aktual terakhir (baik saat idle 0, 1, maupun 2 badge).
- **Anti-jitter perpindahan tab Menu:** Di `sync_stack_and_mode_transitions`, ketika `last_mode` dan `next_mode` sama-sama `IslandMode::MenuExpanded(_)` (perpindahan antar tab `Unduhan ↔ Proton ↔ Settingan`), **jangan** menaikkan `mode_epoch` dan jangan menjalankan ulang morph 720ms; konten panel berganti mulus di tempat dengan dimensi `620 x <=520`.
- **Pembatasan tinggi `MenuExpanded` (`delta >= 0.995`):** `target_shell_height_px` untuk `MenuExpanded(_)` memakai `island_menu_max_height_px = 520.0`. Saat `mode` adalah `MenuExpanded(_)`, **baik saat animasi maupun setelah selesai (`delta >= 0.995`)**, `#dynamic_island_shell` mempertahankan `.max_h(t.scale.island_menu_max_height())` dengan `.flex().flex_col()`, dan kontainer isi (`GrabScrollContainer`) memakai `.flex_1().min_h_0().max_height(...)` yang dihitung bersih di bawah header & segmented tab bar sehingga daftar panjang dapat di-scroll dengan mulus tanpa melampaui `520px`.

### 2.3 Header Expanded, Prioritas Toast, Fokus & Penutupan

Header pada kondisi `Expanded`:
- Bar atas mempertahankan urutan **`PROFILE` | `JAM (dengan detik + · 16 Nov 2026)` | `MENU` | `BELL`** (+ `Clear All` saat toast aktif ada di `ActiveToasts`/`HistoryExpanded`).
- Pada `ProfileExpanded`, Hero Avatar `26px -> 64px` + input `Display Name` tetap dipertahankan di kiri/tengah, dan tombol ikon `MENU` berada tepat di sebelah kiri `BELL` pada baris kanan atas.
- Pada `MenuExpanded`, tepat di bawah header bar terdapat **Segmented Tab Switcher** 3 pill:
  - `Unduhan` (menampilkan counter jika `active_game_count > 0`)
  - `Proton` (menampilkan counter jika `active_runner_count > 0`)
  - `Settingan`

Prioritas toast, penutupan (`Esc` / klik luar), dan fokus:
- **Prioritas toast:** Saat `expanded_panel.is_some()` (termasuk `HistoryExpanded`, `ProfileExpanded`, atau `MenuExpanded`), toast baru yang datang **tidak menutup paksa** panel aktif; toast tetap dicatat ke `SessionEntity` dan memperbarui badge `BELL`.
- **`collapse_if_expanded(cx)`:** Konsisten dengan perilaku yang sudah ada dan test persistent toast: menutup `expanded_panel` lalu kembali ke `ActiveToasts` jika `active_toasts` masih ada, atau kembali ke `IdlePill` jika `active_toasts` kosong.
- **Menjaga `SelectDropdown` di dalam `#dynamic_island_shell` (`Default Runner`):**
  - Tambahkan `pub fn is_open(&self) -> bool` dan `pub fn menu_bounds(&self) -> Option<Bounds<Pixels>>` (diisi saat `on_prepaint` di `select_dropdown_menu`) pada `SelectDropdown<T>` (`frontend/ui_kit/src/select_dropdown.rs`).
  - Saat `Esc` ditekan (`RootShell::capture_key_down`), periksa terlebih dahulu apakah ada `SelectDropdown` yang sedang terbuka di `IslandSettingsPanel`; jika ada, tutup dropdown itu dulu (`close(cx)`) + `stop_propagation()` **tanpa** menutup seluruh Dynamic Island. Menekan `Esc` kedua kalinya baru memanggil `island.collapse_if_expanded(cx)`.
  - Pada `#dynamic_island_shell.on_mouse_down_out`, jika ada `SelectDropdown` terbuka dan klik mendarat di dalam `menu_bounds`, **jangan** menutup Dynamic Island (biarkan pilihan dropdown terpilih); klik di luar keduanya baru menutup dropdown dan memanggil `collapse_if_expanded`.
  - Setiap perpindahan tab di `MenuExpanded`, scroll kontainer Menu, atau `collapse_if_expanded` wajib memanggil `close_open_popups(cx)` pada panel Settings.
- **Pembersihan fokus usang (`stale focus`):** `RootShell::render` dan transisi tab di `NotificationIsland` memantau seluruh focus handle input/dropdown di dalam `ProfileExpanded` maupun `IslandRunnersPanel` & `IslandSettingsPanel`; bila panel/tab tidak lagi aktif, fokus dikembalikan ke `RootShell` / overlay aktif agar tidak tertahan pada elemen yang tidak ter-mount.
- **Observasi `DesignTokens` global:** `NotificationIsland`, `TooltipWrapper` (atau pembaruan `clock_tooltip` saat `DesignTokens` berubah), dan ketiga `island_panels` wajib mendaftarkan `cx.observe_global::<DesignTokens>(...)` agar perubahan tema aksen dari panel Settingan langsung mewarnai seluruh Dynamic Island.

---

## 3. Arsitektur Komponen (Pendekatan A — Sub-View Modular)

```text
frontend/ui_shell/src/views/
├── notification_island.rs          # Shell morphing #dynamic_island_shell, header bar,
│                                   # clock, 2 progress badges, toasts, history, profile
└── island_panels/
    ├── mod.rs                      # Re-export panel + enum IslandMenuTab
    ├── downloads_panel.rs          # IslandDownloadsPanel (SpeedChartCanvas + queue)
    ├── runners_panel.rs            # IslandRunnersPanel (Proton/Wine groups + filter)
    └── settings_panel.rs           # IslandSettingsPanel (Minimalist 4-section settings)
```

### 3.1 Kontrak `IslandHubDeps` & API Panel

Untuk menjaga test HUD fokus (`tests/notification_island.rs`) tetap sederhana tanpa wajib memasang mock backend penuh, `NotificationIsland::new(session, profile_store, cx)` dipertahankan dan dilengkapi builder:

```rust
pub struct IslandHubDeps {
    pub backend: Arc<dyn LauncherBackend>,
    pub library: Entity<LibraryEntity>,
    pub queue: Entity<QueueUiEntity>,
    pub runners: Entity<RunnersEntity>,
}

impl NotificationIsland {
    pub fn with_hub_deps(mut self, deps: IslandHubDeps, cx: &mut Context<Self>) -> Self
}
```

Saat `with_hub_deps` dipanggil (oleh `RootShell` & integration tests penuh):
- `NotificationIsland` membuat sekali ketiga sub-entity (`IslandDownloadsPanel`, `IslandRunnersPanel`, `IslandSettingsPanel`) sehingga seluruh state input persisten terjaga lintas perpindahan tab dan tutup-buka Dynamic Island.
- `NotificationIsland` meng-observe `deps.queue` dan `deps.runners` untuk memperbarui hitungan & progres 2 idle badge (`(◌dl)` dan `(◌cpu)`).
- `NotificationIsland` mengekspos method navigasi & inspeksi bersih untuk interaksi panel maupun test:
  - `pub fn open_menu(&mut self, tab: Option<IslandMenuTab>, cx: &mut Context<Self>)` / `pub fn select_menu_tab(&mut self, tab: IslandMenuTab, cx: &mut Context<Self>)`
  - `pub fn active_menu_tab(&self) -> IslandMenuTab`
  - `pub fn downloads_panel(&self) -> Option<&Entity<IslandDownloadsPanel>>`
  - `pub fn runners_panel(&self) -> Option<&Entity<IslandRunnersPanel>>`
  - `pub fn settings_panel(&self) -> Option<&Entity<IslandSettingsPanel>>`
  - `pub fn debug_idle_slot_bounds(&self)` / `debug_idle_bounds(&self)` (pertahankan `debug_idle_bounds()` untuk kompatibilitas `avatar/clock/bell`, ditambah `debug_idle_menu_bounds()`, `debug_idle_game_badge_bounds()`, `debug_idle_runner_badge_bounds()`).
- `IslandSettingsPanel` menerima callback internal `on_open_runners: Rc<dyn Fn(&mut App)>` (memanggil `island_weak.update(cx, |this, cx| this.select_menu_tab(IslandMenuTab::Runners, cx))`) untuk tombol cepat `Manage Proton →`.
- Jika `hub_deps` bernilai `None`, kedua progress badge tetap tersembunyi saat idle dan panel Menu merender status kosong yang aman.

---

## 4. Rincian 3 Panel di Dalam Menu Dynamic Island

### 4.1 `IslandDownloadsPanel` (Unduhan & Metrik UI)
Menggantikan `DownloadsPage` dalam tata letak kompak berkolom tunggal `620px` di dalam `GrabScrollContainer`:
1. **Ringkasan Status & Kartu Metrik Throughput (`SpeedChartCanvas`):**
   - Pill angka ringkas: **Active**, **Queued**, **Paused**, **Completed**.
   - Bacaan langsung **Net** (`format_speed_bps(latest.net_bps)`) dan **Disk** (`format_speed_bps(latest.disk_bps)`) yang ikut berubah saat grafik di-hover (`hover_sample_idx`).
   - Grafik `SpeedChartCanvas` memakai tinggi token `t.scale.island_chart_height()` (`112px`), `show_grid(true)`, `show_fill(true)`, dan `on_hover(...)`.
2. **Job Berjalan (`running`):**
   - Nama game + ikon jika tersedia dari `LibraryEntity`, progress bar, byte (`format_bytes`), kecepatan (`format_speed`), ETA (`format_eta`), serta aksi `Pause` (`QueueCommand::Pause`) dan `Cancel` (`QueueCommand::Cancel`).
3. **Antrean (`queued`):**
   - Daftar item berurutan lengkap dengan aksi `↑` (`move_job_up` + `QueueCommand::Reorder`), `↓` (`move_job_down` + `QueueCommand::Reorder`), `Prioritize` (`QueueCommand::Prioritize`), `Pause`, dan `Cancel`.
4. **Dijeda (`paused_jobs`) & Selesai (`completed`):**
   - Paused: tombol `Resume` (`QueueCommand::Resume`) & `Cancel` (`QueueCommand::Cancel`).
   - Completed: tombol `Clear History` (`QueueCommand::ClearCompleted`) & `Remove` (`QueueCommand::RemoveCompleted(job.id)`).
5. **Empty State:** Pesan ringkas saat belum ada antrean/riwayat unduhan (tanpa tombol navigasi `Route::Home`).

### 4.2 `IslandRunnersPanel` (Proton / Runner Manager)
Menggantikan `RunnersPage` dalam tata letak kompak `620px`:
1. **Header Filter & Aksi Direktori:**
   - Deretan tombol grup (`Proton-GE`, `Wine-GE`, dll.) dari `RunnersEntity`.
   - `TextInput` filter versi persisten (`runner_filter_matches`) + tombol `Open Dir` (`ExternalTarget::OpenDir(runner_family_directory(...))`).
2. **Daftar Versi Runner (Langsung di `GrabScrollContainer` Menu, tanpa nested `uniform_list`):**
   - Setiap item `RunnerVersion` menampilkan nama versi, badge status (`Installed` / persentase unduhan), progress bar saat `rv.downloading == true`, dan tombol aksi kontekstual: `Install` (`backend.install_runner`), indikator `Downloading...`, `Open Folder`, dan `Remove` (`backend.remove_runner`).

### 4.3 `IslandSettingsPanel` (Settingan Minimalis)
Menggantikan `SettingsPage` tanpa sidebar kategori `220px` dan tanpa tab `About HyperX`. Disajikan dalam satu daftar kartu minimalis (`GrabScrollContainer` + `DesignTokens`):
1. **Appearance & Lifecycle:**
   - 5 color swatch `DesignTokens::PRESET_ACCENTS` (langsung memanggil `cx.set_global(cx.tokens().with_accent(accent))`).
   - **Segmented Pill 2-pilihan (`Keep Open` | `Exit Launcher`)** untuk aksi setelah game diluncurkan — satu klik langsung mengirim `GlobalSettingsPatch { exit_after_launch: Some(val), .. }` tanpa perlu dropdown terpisah.
2. **Downloads:**
   - Dua input sejajar: `Max Concurrent (1–10)` (`concurrent_downloads_input`) dan `Speed Limit (KB/s, 0 = Unlimited)` (`speed_limit_input`) + tombol `Save` serta state pesan error inline lokal hasil `validate_concurrent_downloads` & `validate_speed_limit_kbps`.
3. **Folders:**
   - `Default Install Directory` (`PathInput`) & `Default Prefix Directory` (`PathInput`) + tombol `Save Paths` yang mengirim `GlobalSettingsPatch`.
4. **Compatibility:**
   - `Default Runner` (`SelectDropdown<String>`) yang sinkron otomatis terhadap `RunnersEntity` & `SessionEntity` via `compute_runner_sync` (dengan proteksi `is_open()` + `menu_bounds()` sebagaimana bagian 2.3) + tombol `Manage Proton →` yang memanggil `select_menu_tab(IslandMenuTab::Runners)`.

---

## 5. Sidebar Murni & Penghapusan Total Kode Warisan

1. **`Sidebar` (`frontend/ui_shell/src/views/sidebar.rs`):**
   - Hapus `#sidebar_bottom_nav`, `downloads_tooltip`, `runners_tooltip`, `settings_tooltip`, `build_downloads_tooltip`, `build_nav_icon_tooltip`, detached queue observer di `Sidebar::new`, serta field & parameter `queue: Entity<QueueUiEntity>` (juga perbarui pemanggil `Sidebar::new` di `RootShell::new` & `tests/reactive_gpui.rs`).
   - Sederhanakan `sync_nav_tooltips` agar hanya menyinkronkan `add_tooltip` (`manifests_drawer_open`).
   - Hapus pemanggilan `nav.navigate_to(Route::Home)` dari klik logo brand maupun klik kartu game.
   - `sidebar_game_list` (`flex_1`, `overflow_y_scroll`) mengisi penuh hingga bagian paling bawah rail sidebar.

2. **Penghapusan Halaman Penuh Lama & Relokasi Helper:**
   - Hapus total:
     - `frontend/ui_shell/src/pages/downloads_page.rs`
     - `frontend/ui_shell/src/pages/runners_page.rs`
     - `frontend/ui_shell/src/pages/settings_page.rs`
     - `frontend/ui_shell/src/pages/mod.rs` (serta hapus `pub mod pages;` dari `frontend/ui_shell/src/lib.rs`)
   - Pindahkan fungsi murni yang masih dipakai (zero duplicated logic):
     - `reorder_queue_jobs`, `move_job_up`, `move_job_down` → `frontend/ui_shell/src/state/queue.rs`
     - `runner_filter_matches`, `runners_base_directory`, `runner_family_directory`, `runner_version_directory`, `collect_runner_names` → `frontend/ui_shell/src/state/runners.rs`
     - `validate_concurrent_downloads`, `validate_speed_limit_kbps`, `SettingsSyncDiff`, `RunnerSyncUpdate`, `compute_settings_sync_diff`, `settings_runner_options` (memanggil `crate::state::collect_runner_names`), `compute_runner_sync` (memanggil `crate::popups::sync_runner_selection_index` & `crate::state::collect_runner_names`) → modul baru `frontend/ui_shell/src/state/settings_helpers.rs` (di-reexport lewat `state/mod.rs`).
     - *(Catatan: `format_bytes*`, `format_eta`, `format_speed*` sudah berada di `frontend/ui_shell/src/formatting.rs`.)*

3. **Penghapusan `Route` Lama:**
   - Hasil pencarian di seluruh workspace (`shared/`, `backend/`, `frontend/app/`, `frontend/ui_shell/`) memastikan `Route` tidak dipakai di luar navigasi 3 halaman lama.
   - Hapus `pub enum Route` dari `shared/domain/src/navigation.rs`.
   - Hapus field `route` dan `navigate_to(...)` dari `NavigationState` (`frontend/ui_shell/src/state/navigation.rs`), sehingga `dismiss_top_layer()` mempop tepat 4 lapisan: `dialog_queue` → `context_menu_open` → `popup` (`AddRepo` → `RepoManager` → `None`) → `manifests_drawer_open`.

4. **`RootShell` (`frontend/ui_shell/src/views/root_shell.rs`):**
   - Hapus `downloads_page`, `runners_page`, `settings_page` beserta getter-nya.
   - Layer 1 selalu merender `home_stage` (`home_overlays`) tanpa percabangan `Route`.
   - Layer 7 memasang `NotificationIsland::new(...).with_hub_deps(IslandHubDeps { backend, library, queue, runners }, cx)`.
   - Tangani `Esc` pada `SelectDropdown` sebelum `collapse_if_expanded`, serta sinkronkan pemeriksaan `stale focus` bagi input & dropdown panel Menu.

5. **Token & Aset Baru (`tokens.rs` & `assets/icons/menu.svg`):**
   - Tambahkan `assets/icons/menu.svg` (`24x24`, `stroke="currentColor"`, `stroke-width="2"`).
   - Di `frontend/ui_kit/src/tokens.rs`:
     - Update `island_idle_width_px = 316.0`, `island_toast_width_px = 460.0`, `island_expanded_width_px = 500.0`.
     - Tambah field + getter `const fn -> Pixels`:
       - `island_idle_badge_slot_px = 60.0` → `island_idle_badge_slot()`
       - `island_idle_ring_size_px = 24.0` → `island_idle_ring_size()`
       - `island_menu_width_px = 620.0` → `island_menu_width()`
       - `island_menu_max_height_px = 520.0` → `island_menu_max_height()`
       - `island_chart_height_px = 112.0` → `island_chart_height()`
     - Hapus token yatim `page_sidebar_width_px` + `page_sidebar_width()` dan `chart_height_px` + `chart_height()` (keduanya tidak lagi dipakai setelah penghapusan halaman penuh).
   - Zero literal `px(...)` atau `hsla`/`rgb` di luar `tokens.rs` (lolos `static_token_audit`).

---

## 6. Strategi Pengujian & Verifikasi

1. **`frontend/ui_kit/src/tokens.rs`:** Perbarui assertion ukuran token Dynamic Island (`316.0`, `460.0`, `500.0`, `620.0`, `520.0`, `112.0`, `60.0`, `24.0`) dan hapus test untuk token yang dibuang.
2. **`frontend/ui_shell/tests/notification_island.rs`:**
   - Perbarui test layout idle: verifikasi `PROFILE | JAM | MENU | BELL` tersusun kiri-ke-kanan tanpa overlap dan `BELL` di ujung kanan.
   - Uji 2 progress badge saat idle: saat `QueueUiEntity` & `RunnersEntity` memiliki unduhan aktif, verifikasi keduanya tampil di antara `MENU` dan `BELL`, klik membuka masing-masing `IslandMenuTab::Downloads` / `IslandMenuTab::Runners`, perpindahan tab tidak memicu ulang animasi morph 720ms, dan badge menghilang saat selesai.
   - Uji `MenuExpanded` panel (`Unduhan` dengan `SpeedChartCanvas` + reorder/pause/`RemoveCompleted`, `Proton` filter/install/remove, `Settingan` ubah aksen + Segmented Lifecycle + validasi/simpan + `Default Runner` `SelectDropdown` klik opsi di luar bounds & `Esc` bertingkat + `Manage Proton →`).
3. **`frontend/ui_shell/tests/reactive_gpui.rs`:**
   - Update pemanggilan `Sidebar::new` tanpa `queue`; verifikasi sidebar tidak lagi merender `#sidebar_bottom_nav`.
   - Update import `runner_*_directory` ke `hyperx_ui_shell::state`; arahkan tes observasi `DesignTokens`, `QueueUiEntity`, `RunnersEntity`, dan `LibraryEntity` ke `NotificationIsland` + `downloads_panel()` / `runners_panel()` / `settings_panel()`.
4. **`frontend/ui_shell/tests/pages_state.rs` & `tests/navigation_and_lru.rs`:**
   - Arahkan import helper ke `hyperx_ui_shell::formatting` dan `hyperx_ui_shell::state`; ganti cek token lama dengan token baru (`island_menu_width_px`, `island_chart_height_px`, dll.) dan hapus `SettingsCategory`; perbarui struct literal & test `NavigationState::dismiss_top_layer` tanpa `Route`.
5. **Verifikasi akhir:** `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, dan `static_token_audit_has_no_literal_colors_or_standalone_px_outside_tokens` wajib lulus bersih.
