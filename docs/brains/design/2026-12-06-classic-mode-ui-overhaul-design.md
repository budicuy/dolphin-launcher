# Desain Plan — Perombakan UI Classic Mode & Global Shared HUD (`dolphin-launcher`)

Tanggal: 2026-12-06
Status: Menunggu Code Review & Persetujuan User

---

## 1. Ringkasan Kebutuhan & Keputusan Brainstorming

### Intent & Why
Classic Mode pada `dolphin-launcher` saat ini masih mengandalkan Dynamic Island di tengah atas dan fitur Profile (Display Name & Avatar) yang tidak lagi dibutuhkan, sementara Gamepad Mode sudah memiliki pola HUD yang jauh lebih bersih (top scrim + badge ikon kanan atas + 3 overlay drawer terdedikasi). Perombakan ini menyatukan HUD global (Downloads, Settings, Notifications, Clock) dan efek suara UI (`ui-sfx`) untuk **kedua mode** melalui **satu komponen global *reusable* di level `RootShell`** (di luar Classic Mode dan Gamepad Mode), sekaligus menghapus tuntas seluruh kode zombie, animasi, token, dan crate yang tidak lagi terpakai.

### Goals, Non-Goals, & Anti-Goals
- **Goals:**
  1. Menghapus total fitur Profile (termasuk di first-run Setup Wizard) beserta crate `dolphin-user-profile` dan seluruh kode zombie-nya.
  2. Menghapus total Dynamic Island beserta crate `dolphin-dynamic-island`, animasi `island_morph`, token `island_*` mati, `GrabScrollContainer` (komponen zombie eksklusif Dynamic Island), serta *dead UI* floating toast (`Popup Notifications`, `Clear Active`, `active_toasts`).
  3. Memindahkan komponen HUD & 3 drawer (`DownloadsPanel`, `SettingsPanel`, `NotificationsPanel`, `top_bar`, `drawers`) ke modul global netral `ui/src/global_hud/` milik `RootShell` (di luar Classic Mode & Gamepad Mode) agar 100% *reusable* tanpa duplikasi state maupun panel.
  4. Memigrasikan input `SteamGridDB API Key` dari `IslandSettingsPanel` (yang dihapus) ke `SettingsPanel` shared (kategori `General & UI`).
  5. Mengaktifkan UI Sound (`UiSfxEngine`) di Classic Mode untuk seluruh interaksi utama, mematuhi toggle `ui_sound_effects`.
- **Non-Goals:**
  - Tidak mengubah tata letak Classic Mode untuk `LibraryView`, `AddLocalGameModal`, `Sidebar`, `GameSettingsModal`, `HomeOverlaysView`, `BackgroundStage`, maupun tombol Play / Check Update.
  - Tidak mengubah alur download/install/launch backend di luar penghapusan `dolphin-user-profile` dan `dolphin-dynamic-island`.
  - Tidak mengubah perilaku Gamepad Mode (carousel, detail view, guide bar, logo brand kiri, navigasi controller).
- **Anti-Goals:**
  - Dilarang menduplikasi komponen panel/drawer atau state animasi drawer antara Classic Mode dan Gamepad Mode.
  - Dilarang membuat Classic Mode bergantung langsung ke modul `ui/src/gamepad_mode/`.
  - Dilarang meninggalkan kode/animasi/token/test zombie pasca-perombakan.

### Pendekatan Terpilih & Trade-off
- **Pendekatan Terpilih:** *RootShell-Owned Shared Global HUD* (`ui/src/global_hud/`).
  - Satu entity `GlobalHud` dimiliki oleh `RootShell` dan berada di luar subtree `GamepadShell` maupun Classic Mode.
  - `GlobalHud` memegang satu-satunya instance `DownloadsPanel`, `SettingsPanel`, `NotificationsPanel`, state drawer aktif/tutup + animasi slide/backdrop, timer jam 1 menit, dan memicu `UiSfxEngine`.
  - **Trade-off:** Lebih banyak pemindahan/rename file lintas modul dibanding membiarkan panel di `gamepad_mode/`, namun menghasilkan *Single Source of Truth* murni (0 duplikasi entity, 0 ketergantungan Classic Mode → `gamepad_mode`, dan 100% sinkron saat berpindah mode).

### Keputusan User vs Usulan Agen
| Topik | Sumber | Keputusan Final |
|---|---|---|
| Arsitektur komponen HUD & 3 drawer | Keputusan User | Satu komponen di level `RootShell` di luar Classic Mode & Gamepad Mode agar *reusable* untuk keduanya. |
| Bagian Profile di Setup Wizard | Keputusan User | Ikut dihapus total; Setup Wizard fokus ke *Default Install Dir*, *Default Prefix Dir*, dan status *Dolphin Proton*. |
| Perilaku notifikasi Classic Mode | Keputusan User | Disamakan 100% dengan Gamepad Mode (badge lonceng kanan atas + Notifications drawer, tanpa floating toast pill). |
| `SteamGridDB API Key` | Usulan Builder → Disetujui User | Dimigrasikan ke `SettingsPanel` shared pada kategori `General & UI`. |
| Toggle `Popup Notifications`, `Clear Active`, `active_toasts` | Usulan Builder → Disetujui User | Dihapus total sebagai *dead UI* / kode zombie. |
| Z-order Global HUD vs Modal/Dialog | Usulan Builder → Disetujui User | Global HUD (badges + 3 drawer) di **bawah** modal blocking (`DownloadGameModal`, `GameSettingsModal`, `AddLocalGameModal`, `DialogOverlay`) pada kedua mode. |
| Kontras top-right badges di Classic Mode | Keputusan User | Menggunakan **top scrim gelap halus** seperti Gamepad Mode. |

---

## 2. Ringkasan Arsitektur & Alur Data

### Hirarki Z-Stack `RootShell` (Kedua Mode)

```mermaid
flowchart TD
    RS["RootShell (Pemilik UiSfxGlobal & GlobalHud)"]
    L0["Layer 0: BackgroundStage + Session Running Glass Tint"]
    L1C["Classic Mode Content: HomeOverlaysView / LibraryView + Sidebar + InstallContextMenu"]
    L1G["Gamepad Mode Content: GamepadShell (Brand Logo Kiri, Carousel, Detail View, Guide Bar)"]
    L2["Layer Global HUD (GlobalHud): Top Scrim + Top-Right Badges + Active Drawer (Settings/Downloads/Notifications)"]
    L3["Layer Modal Blocking: DownloadGameModal / GameSettingsModal / AddLocalGameModal"]
    L4["Layer Dialog Blocking: DialogOverlay"]
    L5["Layer Hint & Video: GamepadHintBar (Classic) + VideoOverlayHost"]

    RS --> L0
    L0 --> L1C
    L0 --> L1G
    L1C --> L2
    L1G --> L2
    L2 --> L3
    L3 --> L4
    L4 --> L5
```

### Sinkronisasi Dua Arah `RootShell` ↔ `GlobalHud` ↔ `GamepadShell`

```mermaid
sequenceDiagram
    participant U as User (Mouse/Keyboard/Gamepad)
    participant RS as RootShell
    participant GH as GlobalHud (Shared)
    participant GS as GamepadShell (Gamepad Mode)

    Note over RS,GH: RootShell membuat 1x GlobalHud & meneruskan Entity<GlobalHud> ke GamepadShell
    U->>GH: Klik Floating Badge (Downloads / Settings / Notifications)
    GH->>GH: open_drawer / toggle_drawer + play_ui_sfx(Confirm/Back) + animasi slide
    GH-->>GS: cx.observe(&global_hud) menyinkronkan GamepadUiController surface
    U->>RS: Tekan Esc / Gamepad Back
    RS->>RS: 1) Cek VideoOverlay -> 2) Cek DialogOverlay -> 3) Cek ActivePopup Modal
    RS->>GH: 4) Jika drawer terbuka -> handle_escape / handle_gamepad_command
    GH-->>GS: Jika drawer tertutup -> GamepadUiController kembali ke Home/Detail
```

### Detail Pemisahan Tanggung Jawab
1. **`ui/src/global_hud/` (Netral, di luar Classic & Gamepad Mode):**
   - Tidak mengimpor apa pun dari `crate::gamepad_mode`, `crate::home_stage`, maupun `crate::library_view`.
   - `GlobalHud` merender:
     - **Top Scrim** (`render_top_scrim`): di Classic Mode dimulai dari `left(t.scale.sidebar_width())` agar ikon Sidebar kiri tidak tergelapkan; di Gamepad Mode `left_0()`. Scrim bersifat non-interaktif (tanpa `on_click`).
     - **Top-Right Floating Badges** (`render_top_right_badges`): tombol ikon Downloads (+ `CircularProgressRing` saat aktif), tombol ikon Settings (+ badge update `0/1/2` dari `total_settings_update_badge_count`), tombol ikon Notifications (+ badge jumlah unread/history), dan jam 12h AM/PM.
     - **Active Drawer Overlay** (`render_downloads_drawer`, `render_settings_drawer`, `render_notifications_drawer`): menerima `bottom_inset` dinamis (`t.scale.gamepad_guide_bar_height()` saat `displayed_gamepad_mode == true`, `px(0.0)` saat Classic Mode).
   - `GlobalHud` menyimpan `downloads_panel`, `settings_panel`, `notifications_panel`, `active_drawer`, `closing_drawer`, `drawer_anim_gen`, `drawer_timer_task`, dan `_clock_task` (tick tiap 1 menit).
   - Auto-check update (120 ms post-render + 15 menit periodic idle-only) tetap berjalan otomatis di dalam `SettingsPanel` yang dibuat sekali saat `GlobalHud::new` — sehingga badge update Settings otomatis hidup baik saat aplikasi dibuka di Classic Mode maupun Gamepad Mode!
2. **`ui/src/gamepad_mode/` (`GamepadShell`):**
   - Menghapus duplikasi `downloads_panel`, `settings_panel`, `notifications_panel`, `drawer_anim_gen`, `closing_drawer`, `drawer_timer_task`, `_clock_task`, `drawers.rs`, `settings_panel.rs`, `notifications_panel.rs`, dan chip kanan atas dari `top_bar.rs`.
   - `GamepadShell` hanya merender logo brand kiri (saat Home & animasi morph) + carousel + detail view + controller guide bar.
   - `GamepadShell` menerima `global_hud: Entity<GlobalHud>` dan mendaftarkan `cx.observe(&global_hud, ...)` agar `GamepadUiController` tetap 100% sinkron dengan `GlobalHud::active_drawer()` (menjaga `GamepadShell::active_surface()`, guide bar hints dinamis, `detail_focus_active`, dan seluruh test `ui/tests/gamepad_mode_ui.rs` & `ui/tests/background_stage.rs` tetap hijau).
3. **UI Sound Global (`UiSfxGlobal`):**
   - `ui/src/lib.rs` mengekspos `UiSfxGlobal(pub Arc<UiSfxEngine>)` (implements `gpui::Global`) dan helper `pub fn play_ui_sfx(cx: &gpui::App, kind: UiSfxKind)`.
   - `RootShell::new_with_policies` memanggil `cx.set_global(UiSfxGlobal(Arc::clone(&sfx)))` dan menyinkronkan `sfx.set_enabled(ui_sfx)` saat `global_settings.ui_sound_effects` berubah.
   - Seluruh interaksi Classic Mode (`Sidebar`, `HomeOverlaysView`, `LibraryView`, `InstallContextMenu`, `GameSettingsModal`, `DownloadGameModal`, `AddLocalGameModal`, `DialogOverlay`) serta `GlobalHud` memanggil `crate::play_ui_sfx(cx, ...)`:
     - Navigasi / pindah game / pindah tab / hover-select keyboard: `UiSfxKind::Move`
     - Klik tombol aksi, buka drawer, buka modal, simpan/konfirmasi: `UiSfxKind::Confirm`
     - Tutup drawer, tutup modal, batal, `Esc` / `Back`: `UiSfxKind::Back`
     - Klik tombol **Play** untuk meluncurkan game: `UiSfxKind::Play`

---

## 3. Peta File (Delete / Create / Move / Modify / Test)

Dirancang agar setiap modul memiliki kepemilikan file eksklusif dan bersih untuk paralelisme Swarm:

### A. File & Direktori yang DIHAPUS (Kode Zombie)
| Jalur | Alasan Penghapusan |
|---|---|
| `crates/user-profile/` (seluruh direktori) | Fitur Profile dihapus total. |
| `crates/dynamic-island/` (seluruh direktori) | Fitur Dynamic Island dihapus total. |
| `ui/src/dynamic_island/` (seluruh direktori, setelah `downloads_panel.rs` dipindah) | Digantikan `ui/src/global_hud/`. |
| `ui/src/notifications/` (`mod.rs`, `toast_stack.rs`, `history_panel.rs`) | Eksklusif `impl NotificationIsland`, tidak terpakai lagi. |
| `ui/src/gamepad_mode/drawers.rs` | Dipindah ke `ui/src/global_hud/drawers.rs`. |
| `ui/src/gamepad_mode/settings_panel.rs` | Dipindah ke `ui/src/global_hud/settings_panel.rs`. |
| `ui/src/gamepad_mode/notifications_panel.rs` | Dipindah ke `ui/src/global_hud/notifications_panel.rs`. |
| `components/src/grab_scroll.rs` | Komponen zombie — hanya dipakai Dynamic Island & `history_panel.rs`. |
| `components/tests/grab_scroll.rs` | Test untuk komponen zombie `GrabScrollContainer`. |
| `ui/tests/notification_island.rs` | Test khusus Dynamic Island & Profile. |
| `ui/tests/island_panels.rs` | Test khusus `IslandSettingsPanel` & `IslandDownloadsPanel` di Dynamic Island. |

### B. File BARU / PINDAHAN (`ui/src/global_hud/`)
| Jalur | Tanggung Jawab Tunggal |
|---|---|
| `ui/src/global_hud/mod.rs` | Entity `GlobalHud`, enum `GlobalDrawer`, state drawer & animasi buka/tutup, timer jam, routing `Esc`/gamepad ke panel aktif, rendering layer Global HUD. |
| `ui/src/global_hud/top_bar.rs` | Fungsi reusable `render_top_scrim`, `render_top_right_badges`, `render_top_icon_chip`, `format_clock_12h`, `proton_update_badge_count`, `app_update_badge_count`, `total_settings_update_badge_count`, `pending_download_count`, `compute_download_ring_progress`. |
| `ui/src/global_hud/drawers.rs` | Fungsi reusable `render_downloads_drawer`, `render_settings_drawer`, `render_notifications_drawer` (dengan parameter `bottom_inset: Pixels`). |
| `ui/src/global_hud/downloads_panel.rs` | Pindahan & rename `IslandDownloadsPanel` → `DownloadsPanel` (pakai token `downloads_chart_height()`). |
| `ui/src/global_hud/settings_panel.rs` | Pindahan & rename `GamepadSettingsPanel` → `SettingsPanel`; tambah input `SteamGridDB API Key` (`TextInput` + Save/Clear + two-stage edit) di `SettingsCategory::General`; hapus row & handler `PopupNotifications`. |
| `ui/src/global_hud/notifications_panel.rs` | Pindahan & rename `GamepadNotificationsPanel` → `NotificationsPanel`; hapus tombol `Clear Active` & referensi `active_toasts`. |

### C. File yang DIMODIFIKASI
| Jalur | Perubahan Spesifik |
|---|---|
| `Cargo.toml` | Hapus `crates/user-profile` & `crates/dynamic-island` dari workspace members & `[workspace.dependencies]`. |
| `components/src/lib.rs` | Hapus `pub mod grab_scroll;` dan re-export `GrabScrollContainer` / `GrabDragState` / `clamp_scroll_y` / `exceeds_drag_threshold`. |
| `components/src/tokens.rs` | Hapus `ANIM_ISLAND_MORPH_MS`, `island_morph_ms`, `island_morph()`, `ANIM_TOAST_AUTO_HIDE_MS`, `toast_auto_hide_ms`, 7 token `island_*` mati (`island_idle_width`, `island_idle_badge_slot`, `island_pill_height`, `island_expanded_width`, `island_menu_width`, `island_menu_max_height`, `island_backdrop_blur`), 3 token avatar mati (`avatar_sm`, `avatar_preset`, `avatar_lg`), serta 2 token toast mati (`toast_card_max_height`, `toast_drag_threshold`); rename `island_idle_ring_size` → `top_bar_ring_size`, `island_chart_height` → `downloads_chart_height`, dan `island_history_max_height` → `modal_scroll_max_height`; update unit test token. |
| `ui/src/popups/download_wizard/view.rs` | Ganti pemanggilan `t.scale.island_history_max_height()` → `t.scale.modal_scroll_max_height()`. |
| `crates/notifications/src/state.rs` & `lib.rs` & `logger.rs` | Hapus `active_toasts`, `popup_notifications_enabled`, `MAX_ACTIVE_TOASTS`, `MAX_SHARP_TOASTS`, `dismiss`, `clear_active`, `set_popup_notifications_enabled`, `expire_toasts_older_than`, dan `is_toast_blurred`. Deduplikasi error beruntun dicek terhadap `notification_history.first_mut()`. Update unit test `crates/notifications`. |
| `crates/app-state/Cargo.toml` & `src/session.rs` & `src/dispatcher.rs` | Hapus dependensi `dolphin-user-profile`, field `user_profile`, `with_user_profile`, `set_user_profile`, serta delegator `active_toasts` / `dismiss_active_toast` / `clear_active_toasts` / `set_popup_notifications_enabled` / `expire_toasts_older_than`. Update unit test. |
| `crates/setup-wizard/Cargo.toml` & `src/lib.rs` | Hapus dependensi `dolphin-user-profile`, field `display_name` dari `SetupSubmitInput` & `SetupValidationResult`, serta helper `persist_profile_name`, `select_setup_preset_avatar`, `reset_setup_avatar`. Update unit test. |
| `ui/Cargo.toml` | Hapus dependensi `dolphin-user-profile` & `dolphin-dynamic-island`. |
| `ui/src/lib.rs` | Hapus `pub mod dynamic_island;` & `pub mod notifications;`; tambah `pub mod global_hud;`; tambah `UiSfxGlobal` & `pub fn play_ui_sfx(cx: &gpui::App, kind: UiSfxKind)`. |
| `ui/src/entities/mod.rs` | Hapus re-export `dolphin_user_profile::*` & konstanta `MAX_ACTIVE_TOASTS`/`MAX_SHARP_TOASTS`. |
| `ui/src/setup_screen/mod.rs` | Hapus `profile_store`, `name_input`, `info_profile`, `AvatarPreset`/`ChoosePhoto`/`ResetAvatar` focus targets, dan seluruh UI Profile/Avatar; fokus pada *Dolphin Proton*, *Default Install Dir*, *Default Prefix Dir*. |
| `ui/src/gamepad.rs` | Ganti `GamepadHintContext::DynamicIsland` → `GamepadHintContext::GlobalDrawer { editing_text: bool, has_inline_confirm: bool }` dan perbarui prompt hint-nya. |
| `ui/src/gamepad_mode/top_bar.rs` | Sederhanakan: hanya merender top-left brand logo + animasi morph (delegasikan helper badge/clock jika ada yang re-export ke `crate::global_hud::top_bar`). |
| `ui/src/gamepad_mode/mod.rs` | Terima `global_hud: Entity<GlobalHud>`, hapus kepemilikan panel/drawer/timer jam lokal, sinkronkan `GamepadUiController` dengan `global_hud` via `cx.observe(&global_hud, ...)`, dan delegasikan render drawer & top-right badges ke `RootShell`/`GlobalHud`. |
| `ui/src/root_shell/mod.rs` | Hapus `NotificationIsland` & `UserProfileStore`; buat `global_hud: Entity<GlobalHud>`, set `UiSfxGlobal`, teruskan `global_hud` ke `GamepadShell`; render `GlobalHud` di atas konten mode aktif & di bawah modal/dialog blocking pada kedua mode; perbarui `dispatch_gamepad_command`, `capture_key_down`/`on_key_down`, `build_hint_bar`, `focus_active_overlay`, dan constructor (`new`, `new_with_startup_policy` tanpa parameter `profile_store`). |
| `ui/src/home_stage/sidebar.rs` | Tambahkan `play_ui_sfx` pada seleksi game (`Move`/`Confirm`), buka Library (`Confirm`), buka Add Local Game (`Confirm`), buka context menu (`Confirm`). |
| `ui/src/home_stage/home_overlays.rs` | Tambahkan `play_ui_sfx` pada Play (`Play`), Stop/Kill (`Back`), Check Update (`Confirm`), Open Game Settings (`Confirm`), Download/Install (`Confirm`), Hide to Tray (`Back`). |
| `ui/src/home_stage/install_context_menu.rs` | Tambahkan `play_ui_sfx` pada aksi menu (`Confirm`) & dismiss (`Back`). |
| `ui/src/library_view/mod.rs` | Tambahkan `play_ui_sfx` pada klik kartu game (`Confirm`), filter/tab (`Move`), tombol Download/Add Local Game (`Confirm`). |
| `ui/src/popups/{game_settings/mod.rs, download_wizard/mod.rs, add_local_game/mod.rs, dialog_overlay.rs}` | Tambahkan `play_ui_sfx` pada ganti tab (`Move`), tombol simpan/konfirmasi/install (`Confirm`), dan tombol batal/tutup (`Back`). |
| `app/Cargo.toml` | Hapus dependensi `dolphin-user-profile = { workspace = true }`. |
| `app/src/lib.rs`, `app/src/main.rs`, `app/src/window_lifecycle.rs` | Hapus `UserProfileStore` & `resolve_profile_dir` dari `create_configured_session_state(log_dir, backend_label)` dan panggilan `RootShell::new_with_startup_policy`. |

### D. File TEST yang Dimodifikasi / Ditambahkan
| Jalur | Cakupan Tes |
|---|---|
| `app/tests/cli_and_startup.rs` | Hapus test `UserProfileStore` dan sesuaikan pemanggilan `create_configured_session_state`. |
| `app/tests/startup_profile.rs` | Hapus import `resolve_profile_dir` dan sesuaikan pemanggilan `create_configured_session_state(resolve_log_dir(), "LinuxBackend")`. |
| `ui/tests/store_and_assets.rs` | Sesuaikan assert `active_toasts()` → `notification_history()`. |
| `ui/tests/reactive_gpui.rs` | Hapus blok test `IslandMode::*` / `NotificationIsland` dan ganti dengan verifikasi `GlobalHud` di Classic Mode. |
| `ui/tests/video_transition_overlay.rs` | Sesuaikan pemanggilan `RootShell::new_with_startup_policy` (tanpa `UserProfileStore`). |
| `ui/tests/gamepad_mode_ui.rs` & `ui/tests/background_stage.rs` | Update path import (`crate::global_hud::*`) dan pastikan seluruh test Gamepad Mode & drawer tetap lulus 100%. |
| `ui/tests/global_hud_classic.rs` *(Baru)* | Integration test GPUI headless: Classic Mode floating badges kanan atas + open/close Settings/Downloads/Notifications drawer, Z-order modal blocking di atas drawer + prioritas `Esc`, input `SteamGridDB API Key` di `SettingsPanel`, Setup Wizard tanpa Profile, dan `UiSfxGlobal` dispatch. |

---

## 4. Kontrak Interface & Skema Data

### 4.1 `ui/src/lib.rs` — `UiSfxGlobal`
```rust
#[derive(Clone)]
pub struct UiSfxGlobal(pub std::sync::Arc<dolphin_ui_sfx::UiSfxEngine>);
impl gpui::Global for UiSfxGlobal {}

/// Memainkan efek suara UI jika `UiSfxGlobal` sudah terpasang dan diaktifkan.
/// Aman no-op pada unit test terisolasi tanpa `RootShell`.
pub fn play_ui_sfx(cx: &gpui::App, kind: dolphin_ui_sfx::UiSfxKind) {
    if let Some(global) = cx.try_global::<UiSfxGlobal>() {
        global.0.play(kind);
    }
}
```

### 4.2 `ui/src/global_hud/mod.rs` — `GlobalHud`, `GlobalDrawer`, & Kontrak Sinkronisasi `GamepadShell`
```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GlobalDrawer {
    Downloads,
    Settings,
    Notifications,
}

pub struct GlobalHud {
    session: Entity<SessionEntity>,
    queue: Entity<QueueUiEntity>,
    downloads_panel: Entity<DownloadsPanel>,
    settings_panel: Entity<SettingsPanel>,
    notifications_panel: Entity<NotificationsPanel>,
    active_drawer: Option<GlobalDrawer>,
    closing_drawer: Option<GlobalDrawer>,
    drawer_anim_gen: usize,
    drawer_timer_task: Option<Task<()>>,
    is_gamepad_mode: bool,
    interactions_blocked: bool, // true saat GamepadShell sedang morphing Detail card
    _clock_task: Task<()>,
}

impl GlobalHud {
    pub fn new(
        backend: Arc<dyn LauncherBackend>,
        library: Entity<LibraryEntity>,
        queue: Entity<QueueUiEntity>,
        session: Entity<SessionEntity>,
        cx: &mut Context<Self>,
    ) -> Self;

    /// Menentukan layout mode aktif (`left_inset` top scrim & `bottom_inset` drawer).
    pub fn set_mode_layout(&mut self, is_gamepad_mode: bool, cx: &mut Context<Self>);

    /// Memblokir klik chip top-right saat transisi morphing Gamepad Mode sedang berjalan.
    pub fn set_interactions_blocked(&mut self, blocked: bool, cx: &mut Context<Self>);

    pub fn active_drawer(&self) -> Option<GlobalDrawer>;
    pub fn is_drawer_open(&self) -> bool;
    pub fn open_drawer(&mut self, drawer: GlobalDrawer, cx: &mut Context<Self>);
    pub fn toggle_drawer(&mut self, drawer: GlobalDrawer, cx: &mut Context<Self>);
    pub fn close_drawer(&mut self, cx: &mut Context<Self>);
    pub fn reset_drawer_immediate(&mut self, cx: &mut Context<Self>);

    pub fn is_capturing_back(&self, cx: &App) -> bool;
    pub fn is_editing_text(&self, cx: &App) -> bool;
    pub fn has_inline_confirmation(&self, cx: &App) -> bool;
    pub fn stale_input_focus_handles(&self, cx: &App) -> Vec<FocusHandle>;

    pub fn handle_escape(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool;
    pub fn handle_gamepad_command(
        &mut self,
        cmd: GamepadCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool;

    // Accessors untuk test & sinkronisasi GamepadShell:
    pub fn downloads_panel(&self) -> &Entity<DownloadsPanel>;
    pub fn settings_panel(&self) -> &Entity<SettingsPanel>;
    pub fn notifications_panel(&self) -> &Entity<NotificationsPanel>;
}

impl gpui::Render for GlobalHud { /* merender top scrim + floating top-right badges + drawer aktif */ }
```

**Kontrak Rendering & Sinkronisasi Definitif (`GlobalHud` ↔ `GamepadShell`):**
1. **Satu Pola Render (`impl Render for GlobalHud`):** `RootShell` merender `self.global_hud.clone()` langsung di dalam Z-stack dan memanggil `set_mode_layout(self.displayed_gamepad_mode, cx)` setiap kali mode berubah. Saat `active_drawer.is_none() && closing_drawer.is_none()`, root element `GlobalHud` **dilarang** memasang overlay `.inset_0()` yang menangkap pointer (hanya merender top scrim non-interaktif + container badge kanan atas di sudut `top_0().right_0()`) agar klik ke `HomeOverlaysView`, `LibraryView`, dan `Sidebar` selalu pass-through.
2. **Pemilik Tunggal SFX Drawer (Anti Double SFX):** `GlobalHud` adalah satu-satunya pemilik yang memutar `play_ui_sfx(cx, Confirm)` saat membuka drawer dan `play_ui_sfx(cx, Back)` saat menutup drawer. Di `GamepadShell`, ketika `GamepadUiController` menghasilkan efek `Open*Drawer` / `Close*Drawer`, `GamepadShell` **tidak** memutar `res.sfx` secara terpisah — cukup mendelegasikan ke `global_hud.open_drawer(...)` / `global_hud.close_drawer(...)`.
3. **Morph Lock Guard:** Saat `GamepadShell` memulai atau menyelesaikan animasi morph kartu Detail (`CardMorphPhase::Expanding | Collapsing`), `GamepadShell` memperbarui `global_hud.set_interactions_blocked(is_morphing, cx)`. Jika `interactions_blocked == true`, klik pada badge kanan atas di `GlobalHud` diabaikan (no-op).
4. **Sinkronisasi Idempoten Tanpa Feedback Loop:**
   - `GamepadShell` mendaftarkan `cx.observe(&global_hud, ...)` untuk menyinkronkan `GamepadUiController` secara idempoten: hanya memanggil transisi controller apabila `hud.active_drawer()` berbeda dari drawer yang saat ini tercatat di `controller.surface()`.
   - Sebaliknya, `open_drawer`/`close_drawer` di `GlobalHud` bersifat idempoten (no-op & tidak memanggil `cx.notify()` bila `active_drawer` sudah sama dengan target).
5. **Kompatibilitas Constructor `GamepadShell` untuk Test Standalone:**
   - `GamepadShell::new(backend, navigation, library, queue, session, sfx, cx)` dipertahankan tanda tangannya (membuat `GlobalHud` internal default untuk test standalone di `gamepad_mode_ui.rs` & `background_stage.rs` dan ikut merendernya hanya jika `owns_local_hud == true`).
   - `GamepadShell::new_with_global_hud(backend, navigation, library, queue, session, sfx, global_hud, cx)` dipanggil oleh `RootShell` (`owns_local_hud == false`, sehingga render HUD dilakukan 1x oleh `RootShell`).

### 4.3 `ui/src/global_hud/settings_panel.rs` — Migrasi `SteamGridDB API Key` & Hapus `PopupNotif`
- Hapus varian `GamepadSettingsRow::PopupNotif`, field `popup_notif_toggle`, serta method `set_popup_notifications_enabled`.
- Tambah pada `SettingsCategory::General`:
  - `steamgriddb_api_key_input: Entity<TextInput>` (disinkronkan dengan `session.global_settings.steamgriddb_api_key` saat bootstrap/perubahan session).
  - Varian row `SettingsRow::SteamGridDbApiKey` (untuk fokus gamepad/keyboard two-stage edit) + aksi tombol `Save` & `Clear` yang mengirim `GlobalSettingsPatch { steamgriddb_api_key: Some(trimmed), ..Default::default() }` ke `backend.update_global_settings(...)`.
  - Method `pub fn is_editing_text(&self) -> bool` dan `pub fn exit_text_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool` agar `Esc` / `GamepadCommand::Back` keluar dari mode ketik dulu sebelum keluar dari Content zone atau menutup Settings drawer.
  - Method `pub fn text_input_focus_handles(&self, cx: &App) -> Vec<FocusHandle>` untuk membersihkan fokus input saat drawer ditutup.

### 4.4 `crates/setup-wizard/src/lib.rs` — Penyederhanaan Setup Wizard
```rust
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SetupSubmitInput {
    pub default_install_dir: String,
    pub default_prefix_dir: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetupValidationResult {
    pub global_settings_patch: GlobalSettingsPatch,
}

pub fn validate_and_build_setup_patch(
    input: &SetupSubmitInput,
) -> Result<SetupValidationResult, String>;
```
*(Selalu valid saat kedua path kosong — artinya user memilih folder default; jika terisi, di-trim dan dimasukkan ke `GlobalSettingsPatch` dengan `setup_completed: Some(true)`.)*

### 4.5 `crates/notifications/src/state.rs` — Pembersihan `NotificationState`
- Field yang dipertahankan: `notification_history: Vec<ToastNotification>`, `unread_count: u16`, `log_dir_path: PathBuf`, `file_logger: Option<SessionFileLogger>`, `next_toast_id: u64`.
- Field, konstanta, & method yang dihapus: `active_toasts`, `popup_notifications_enabled`, `MAX_ACTIVE_TOASTS`, `MAX_SHARP_TOASTS`, `dismiss`, `clear_active`, `set_popup_notifications_enabled`, `expire_toasts_older_than`, `is_toast_blurred`.
- Deduplikasi error identik berturut-turut di `push(...)` membandingkan terhadap `self.notification_history.first_mut()` (tetap menjaga `unread_count` tidak spam untuk error identik berulang).

### 4.6 `ui/src/root_shell/mod.rs` — Penyederhanaan Constructor
- `RootShell::new(backend, navigation, library, queue, session, cx)` — tidak lagi membuat `UserProfileStore`.
- `RootShell::new_with_startup_policy(backend, navigation, library, queue, session, allow_startup_video, cx)` — parameter `profile_store` dihapus.
- Hapus `RootShell::new_with_profile_store` dan `RootShell::notification_island()`.
- Tambah `pub fn global_hud(&self) -> &Entity<GlobalHud>`.

---

## 5. Penanganan Error, Edge Case, & Keamanan

1. **Prioritas `Esc`, `GamepadCommand::Back`, & Guard `TextInput` (Z-order Konsisten Kedua Mode):**
   Urutan prioritas ketat di `RootShell`:
   1. `VideoOverlayHost` (skip video jika aktif)
   2. `DialogOverlay` (tutup dialog konfirmasi paling atas)
   3. Modal Blocking (`DownloadGameModal`, `GameSettingsModal`, `AddLocalGameModal`)
   4. `GlobalHud` active drawer:
      - Di `RootShell::capture_key_down`, `escape` **hanya** didelegasikan ke `GlobalHud` apabila `!has_dialog && active_popup == ActivePopup::None`, sehingga saat dialog/modal terbuka `escape` selalu mengalir ke dialog/modal terlebih dahulu (termasuk `TextInput`/dropdown di dalam modal).
      - Pertama: jika `SettingsPanel` sedang edit `TextInput` (`SteamGridDB API Key`) → keluar mode edit teks (tidak menutup drawer).
      - Kedua: jika panel aktif memiliki inline confirmation / dropdown terbuka / fokus di Content zone (mode gamepad) → delegasikan ke panel (tidak menutup drawer).
      - Ketiga: tutup drawer + mainkan `UiSfxKind::Back` + kembalikan fokus ke layer di bawahnya.
   5. Konten mode aktif (`GamepadShell` Detail → Home, atau Classic Mode `InstallContextMenu` / `LibraryView` → `HomeOverlaysView`).
   - **Guard `GamepadShell::on_key_down`:** selain mengecek `self.game_settings_modal.read(cx).is_editing_text()`, wajib juga mengecek `self.global_hud.read(cx).is_editing_text(cx)` agar shortcut keyboard (`Tab`, `d`, `n`, `backspace`, panah) tidak membajak ketikan di input `SteamGridDB API Key`.
2. **Stale Focus pada `TextInput` (`SteamGridDB API Key`):**
   Saat Settings drawer ditutup (baik lewat `Esc`, klik backdrop, tombol `Close`, maupun pindah mode Classic ↔ Gamepad), `RootShell` mendeteksi `global_hud.stale_input_focus_handles(cx)` dan segera mengembalikan fokus ke `RootShell` / `GamepadShell` agar ketikan keyboard tidak "nyangkut" di `TextInput` yang sudah tersembunyi.
3. **Mode Switch (Classic ↔ Gamepad) Saat Drawer Terbuka:**
   Saat user men-toggle `Gamepad Mode UI` di dalam Settings drawer, `RootShell` memanggil `global_hud.reset_drawer_immediate(cx)` bersamaan dengan `gamepad_shell.reset_overlays(cx)` pada titik swap transisi video (atau langsung bila video nonaktif), sehingga tidak ada animasi drawer menggantung melintasi pergantian mode.
4. **Kompatibilitas Data User Eksisting:**
   - File `profile.conf` / `profile.json` lama atau avatar lama di direktori config user cukup diabaikan (tidak dibaca, tidak dihapus paksa secara diam-diam agar aman dari kegagalan I/O).
   - Field tak dikenal pada JSON settings lama (bila ada) diabaikan aman oleh `serde` default tanpa error deserialisasi.
5. **Keamanan `SteamGridDB API Key`:**
   Input API key di-trim sebelum dikirim lewat `GlobalSettingsPatch`; tidak dicetak ke log maupun notifikasi.
6. **Determinisme Test Headless (`UiSfxEngine`):**
   Saat `cfg!(test)`, `RootShell` tetap memasang `UiSfxEngine::noop()` ke `UiSfxGlobal`, sehingga test tidak pernah menyentuh device audio ALSA/PipeWire dan berjalan 100% deterministik.

---

## 6. Strategi Pengujian

Perintah wajib (dengan linker `lld` sesuai lingkungan host):
```bash
CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test --workspace
CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo clippy --workspace --all-targets -- -D warnings
```

Verifikasi objektif per kebutuhan:
1. **Penghapusan Zombie & Profile:**
   - `rg -n "dolphin-user-profile|dolphin_user_profile|dolphin-dynamic-island|dolphin_dynamic_island|NotificationIsland|GrabScrollContainer|popup_notifications_enabled|active_toasts" Cargo.toml crates/ ui/ components/ app/` menghasilkan **0 match**.
   - Unit test `crates/setup-wizard` memverifikasi `validate_and_build_setup_patch` bekerja tanpa `display_name` dan mengembalikan `setup_completed: Some(true)`.
   - Unit test `crates/notifications` memverifikasi `NotificationState` deduplikasi error, batas `MAX_NOTIFICATION_HISTORY`, `unread_count`, dan `SessionFileLogger`.
2. **Classic Mode Global HUD & Shared Drawers (`ui/tests/global_hud_classic.rs`):**
   - Membuka & menutup Settings, Downloads, dan Notifications drawer di Classic Mode via `GlobalHud` + verifikasi `active_drawer()`.
   - Verifikasi Z-order & prioritas `Esc`: saat `DialogOverlay` atau `GameSettingsModal` terbuka di atas drawer, `Esc` menutup modal/dialog lebih dulu sebelum drawer.
   - Verifikasi `SteamGridDB API Key` di `SettingsPanel` (`SettingsCategory::General`): simpan & clear mengirim `GlobalSettingsPatch` yang benar ke backend, dan `Esc` saat editing teks keluar dari mode edit tanpa menutup drawer.
   - Verifikasi `NotificationsPanel`: tidak ada tombol `Clear Active`, riwayat + `Clear All` + `Open Logs` berfungsi normal.
3. **Gamepad Mode Regresi Nol (`ui/tests/gamepad_mode_ui.rs` & `ui/tests/background_stage.rs`):**
   - Seluruh test navigasi controller, shortcut `Tab`/`n`/`d`/`Submit`/`X`, `active_surface()`, guide bar prompts, dan `detail_focus_active` lulus 100%.
4. **UI Sound (`UiSfxGlobal`):**
   - Verifikasi `UiSfxGlobal` terpasang saat `RootShell::new`, menyinkronkan `is_enabled()` saat `global_settings.ui_sound_effects` ditoggle, dan `play_ui_sfx` aman no-op bila global tidak ada.

---

## 7. Risiko & Batasan Teknis

| Risiko | Mitigasi |
|---|---|
| **Konflik kepemilikan file saat eksekusi Swarm paralel** karena `root_shell/mod.rs`, `gamepad_mode/mod.rs`, dan `global_hud/` saling terhubung. | Bagi eksekusi menjadi gelombang (Wave) yang tegas di `writing-plan`: Wave 1 hapus crate/token zombie & bersihkan `crates/` + `components/`; Wave 2 bangun `ui/src/global_hud/` + migrasi `SteamGridDB API Key`; Wave 3 integrasi `RootShell` + `GamepadShell` + `SetupScreen` + `app/`; Wave 4 pasang `play_ui_sfx` ke Classic Mode views & update seluruh integration tests. |
| **Test `gamepad_mode_ui.rs` menguji `GamepadShell` secara terisolasi** (tanpa `RootShell`). | Pastikan `GamepadShell::new` dapat menerima `global_hud` atau membuat default `GlobalHud` sendiri di helper constructor test (atau `GamepadShell::new_standalone` untuk test terisolasi), sehingga tidak mematahkan harness test eksisting. |
| **Linker host tidak punya `mold`.** | Semua perintah `cargo` wajib menggunakan prefix `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld"`. |
