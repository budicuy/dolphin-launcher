# Desain Arsitektur Workspace Berbasis Feature Crates & MVC

**Tanggal:** 2026-11-21  
**Status:** Terverifikasi penuh oleh Builder Check — menunggu persetujuan pengguna (`<HARD-GATE>`)  
**Basis Referensi:** Branch `main` saat ini (`2bf38a9`), dieksekusi di git worktree terpisah agar `main` tetap utuh sebagai referensi selama migrasi.

---

## 1. Tujuan & Alasan (*Intent & Why*)

Workspace Dolphin Launcher saat ini memakai 6 crate (`shared/domain`, `backend/api`, `backend/linux`, `frontend/ui_kit`, `frontend/ui_shell`, `frontend/app`), di mana puluhan fitur menumpuk di dua crate besar (`backend/linux` dan `frontend/ui_shell`) dan seluruh tes tersimpan terpisah di folder `tests/` tingkat crate.

Perombakan ini bertujuan untuk:
1. **Isolasi per fitur menggunakan Cargo workspace crates (`crates/<fitur>`):** Saat ada bug di fitur tertentu (misalnya `game-focus`, `dynamic-island`, `game-import`, atau `game-downloader`), developer cukup membuka satu folder fitur terkait tanpa harus menelusuri puluhan modul yang tidak berhubungan.
2. **Penerapan pola MVC per fitur (ala Laravel yang disesuaikan ke Rust/GPUI):**
   - **Model & Controller/Service** berada di `crates/<fitur>` (murni Rust tanpa dependensi `gpui`),
   - **Reusable UI Components** berada di `components/` (`Button`, `Card`, `TextInput`, `Modal`, `SelectDropdown`, `ToggleSwitch`, `Charts`, `Tokens`, dll.),
   - **View** berada di `ui/` yang fokus me-render *ViewModel/State* hasil crate fitur memakai `components/` dan meneruskan aksi pengguna kembali ke Controller.
3. **Co-located Unit Testing:** Setiap fitur memiliki unit test (`#[cfg(test)] mod tests` di dalam file sumber atau `src/tests.rs`) langsung di dalam folder crate fitur tersebut, sedangkan tes integrasi lintasan antar-crate tetap terukur tanpa membebani setiap crate fitur dengan dependensi `gpui`.
4. **Worktree Terpisah sebagai Lingkungan Kerja:** Seluruh migrasi dijalankan di branch & git worktree baru (`.worktrees/workspace-feature-mvc`) supaya implementasi eksisting di `main` dapat langsung dijadikan referensi silang setiap saat.

---

## 2. Batasan, Non-Goals & Anti-Goals

### Constraints (Batasan Teknis)
- **Strict Acyclic Dependency Graph (DAG):** Cargo melarang *circular dependency* antar-crate. Seluruh dependensi di `crates/` wajib mengalir satu arah dari lapisan fondasi (`domain`, `storage`) → crate fitur → adapter/view (`backend-linux`, `ui`) → `app`.
- **No GPUI in `crates/*`:** Seluruh crate di bawah `crates/` **tidak boleh** bergantung pada `gpui` atau `gpui_platform`. Isolasi ini menjaga unit test tiap fitur berjalan cepat dan menghindari *rebuild cascade* ketika `components/` diubah.
- **Zero Regression Contract:** Perubahan ini adalah *structural refactoring*. Seluruh perilaku runtime (folder-first import, live progress telemetry, cold-start download resume, SteamRT + Proton launching, presets v6, Game Focus, zero-VRAM tray handoff, embedded assets & ffmpeg sidecar) dan seluruh test existing wajib tetap lulus 100%.

### Non-Goals
- Tidak mengubah skema persistensi JSON pengguna di disk (`config.json`, `presets.json`, `.dolphin-manifest.json`, `downloads/*.json`, `user_profile.json`).
- Tidak mengubah fitur fungsional, UX, atau desain visual aplikasi di tengah refaktor struktur.
- Tidak langsung me-build rilis atau menginstal ke sistem tanpa instruksi eksplisit pengguna setelah migrasi selesai.

### Anti-Goals
- Menyatukan kembali banyak fitur menjadi folder datar global (`models/`, `controllers/`, `views/`) yang menghilangkan isolasi antar-fitur.
- Memasukkan `gpui` ke `crates/*` untuk fitur visual sehingga memicu *linking cascade* berat pada setiap unit test.
- Memutus-mutus API kecil secara berlebihan (misalnya memecah `formatting` atau helper 30 baris menjadi crate terpisah jika lebih kohesif berada di crate fitur pemiliknya).

---

## 3. Pendekatan yang Dipertimbangkan (*Approaches*)

1. **Pendekatan 1 *(Dipilih)* — Feature-MVC Workspace (`crates/` Headless Logic/Controller + `components/` + `ui/` Views + `app/`):**
   - Setiap fitur backend maupun frontend memiliki crate mandiri di `crates/<fitur>` (Model + Controller/Service + co-located unit tests, nol `gpui`), komponen reusable dipusatkan di `components/`, View GPUI tipis per fitur ditempatkan di `ui/`, dan wiring binary berada di `app/`.
   - **Trade-off:** Fitur visual seperti Dynamic Island memiliki dua folder simetris (`crates/dynamic-island` untuk logika/controller/state/test, `ui/src/dynamic_island/` untuk render GPUI). Sebagai gantinya, batas MVC tegas, kompilasi & unit test cepat, dan `components/` terisolasi dari `crates/*`.
2. **Pendekatan 2 — Vertical-Slice UI Crates (`crates/<fitur>` Memegang Logic + Render GPUI Sekaligus):**
   - Fitur visual mengimpor `components/` dan `gpui` langsung di dalam `crates/<fitur>`.
   - **Alasan tidak dipilih:** Setiap ubahan di `components/` memaksa re-compile dan re-link banyak crate fitur beserta biner test GPUI-nya, serta meniadakan pemisahan folder `ui/` khusus renderer yang diminta pengguna.
3. **Pendekatan 3 — Layered Modular Monolith (`core`, `backend`, `components`, `ui`, `app`):**
   - Fitur hanya berupa subfolder di dalam 1 crate `backend` dan 1 crate `ui` tanpa `Cargo.toml` masing-masing.
   - **Alasan tidak dipilih:** Batas antar-fitur tidak ditegakkan di tingkat Cargo crate, menyulitkan isolasi dependensi dan test per fitur.

---

## 4. Struktur Direktori Lengkap Target

```text
dolphin-launcher/
├── Cargo.toml                         # Workspace root (members: crates/*, components, ui, app)
├── Makefile                           # WATCH_DIRS disesuaikan ke: crates components ui app assets Cargo.toml
├── assets/                            # Ikon SVG/PNG, font TTF, game_icons, bin/ffmpeg-linux-x86_64.zst
├── manifests/                         # Seed JSON manifest (index.json, genshin.json, hsr.json, zzz.json, wuwa.json)
│
├── crates/                            # Seluruh fitur independen (Model/State + Controller/Service + unit tests, ZERO GPUI)
│   ├── domain/                        # [dolphin-domain] Model data inti, BackendEvent, BackendError, Command, test-helpers
│   ├── backend-api/                   # [dolphin-backend-api] Trait LauncherBackend & BackendFuture
│   ├── storage/                       # [dolphin-storage] LinuxDirs/paths, fs_ops, atomic write, validate_safe_relative_path,
│   │                                  #   DolphinManagedManifest/load_managed_manifest, ConfigFileSchema, LinuxConfigStore, fast_startup
│   ├── game-manifest/                 # [dolphin-game-manifest] Embedded seeds, GameManifestRegistry, GitHub sync
│   ├── cdn-kuro/                      # [dolphin-cdn-kuro] Kuro CDN resolver (common + sd/hd/uhd), media & local version
│   ├── cdn-sophon/                    # [dolphin-cdn-sophon] HoYoverse HYP/Sophon protobuf+zstd resolver & config.ini version
│   ├── game-downloader/               # [dolphin-game-downloader] Streaming workers, .hxpart, MD5, FairWorkerPool, RateLimiter,
│   │                                  #   sliding-window ProgressTracker, penulisan .dolphin-manifest.json
│   ├── game-import/                   # [dolphin-game-import] Folder-first normalization, root/exe/version heuristics, detect_local_game_version
│   ├── game-launcher/                 # [dolphin-game-launcher] LaunchPlan, SteamRT + Proton spawn, PGID/environ session tracking
│   ├── wine-prefix/                   # [dolphin-wine-prefix] Shared/isolated prefix paths & appdata cleanup
│   ├── presets/                       # [dolphin-presets] EnvPreset store, v6 migration, resolve/dropdown/match helpers
│   ├── proton-manager/                # [dolphin-proton-manager] ProtonCatalogService & RunnerInstallManager
│   ├── steam-runtime/                 # [dolphin-steam-runtime] RuntimeManager untuk Valve Steam Linux Runtime
│   ├── queue-engine/                  # [dolphin-queue-engine] QueueCoordinator, JobControl, pause/resume/preempt
│   ├── media-cache/                   # [dolphin-media-cache] Staged media sync & background cache lookup
│   ├── backend-linux/                 # [dolphin-backend-linux] Adapter impl LauncherBackend (ops/* wiring seluruh crates fitur) + E2E tests
│   │
│   ├── notifications/                 # [dolphin-notifications] ToastNotification, NotificationState (push/dismiss/history/unread,
│   │                                  #   stack blur/promotion, auto-hide policy), SessionFileLogger, format_copyable_log, resolve_log_dir
│   ├── user-profile/                  # [dolphin-user-profile] UserProfile, ProfileAvatar, UserProfileStore, resolve_profile_dir,
│   │                                  #   PRESET_AVATAR_PATHS, import_custom_avatar (resize 256px via image), reset_avatar
│   ├── app-state/                     # [dolphin-app-state] Store murni non-GPUI (LibraryState, QueueState, RunnersState,
│   │                                  #   SessionState, NavigationState/DialogRequest/dismiss_top_layer, event dispatcher reducer,
│   │                                  #   formatting, pick_game_icon_path, extract_runner_options, sync_runner_selection_index)
│   ├── setup-wizard/                  # [dolphin-setup-wizard] Controller onboarding first-run (collect_setup_proton_options,
│   │                                  #   default_setup_proton_index, validasi nama/Proton/path, builder GlobalSettingsPatch setup)
│   ├── launcher-settings/             # [dolphin-launcher-settings] Controller Global Launcher Settings (validasi concurrency/workers/speed,
│   │                                  #   compute_settings_sync_diff, settings_runner_options, compute_runner_sync, AfterLaunch state, konfirmasi prefix)
│   ├── game-focus/                    # [dolphin-game-focus] GameFocusController & policy helper (pause video/clock/queue)
│   ├── dynamic-island/                # [dolphin-dynamic-island] Controller/ViewModel Dynamic Island (morph mode, clock/date format,
│   │                                  #   tab menu hub panel; memakai user-profile & notifications)
│   ├── home-stage/                    # [dolphin-home-stage] ActiveActionState, primary_button_presentation, map_button_tone,
│   │                                  #   sidebar reorder, context menu clamp/controller, background poster LRU state
│   ├── video-decoder/                 # [dolphin-video-decoder] Sidecar ffmpeg extractor + decoder frame BGRA mentah (non-GPUI)
│   ├── download-wizard/               # [dolphin-download-wizard] Controller modal Add/Import (import_rules, build_download_request, preflight, form validation)
│   ├── game-settings-ctrl/            # [dolphin-game-settings-ctrl] Controller 7 tab settings per game, next_focus_index, can_confirm_uninstall, validasi FPS/args, optional pack sync state
│   └── system-tray/                   # [dolphin-system-tray] AfterLaunchController, TrayCommand, supervisor zero-VRAM (ksni),
│                                      #   tray icon pixmap, spawn_ui_child & wait_in_tray_until_restore (+ unit tests, non-GPUI)
│
├── components/                        # [dolphin-components] Reusable UI kit berbasis GPUI (pengganti frontend/ui_kit)
│   ├── Cargo.toml
│   └── src/
│       ├── lib.rs
│       ├── tokens.rs                  # DesignTokens, theme & scale (+ #[cfg(test)])
│       ├── button.rs                  # Button + tones/sizes (+ #[cfg(test)])
│       ├── card.rs                    # Reusable Card/Surface container primitives (+ #[cfg(test)])
│       ├── charts.rs                  # Throughput dual-line chart & circular progress (+ #[cfg(test)])
│       ├── modal.rs                   # Framed modal shell & focus helpers (+ #[cfg(test)])
│       ├── text_input/                # text_buffer, TextInput, NumberInput, PathInput (+ #[cfg(test)])
│       ├── select_dropdown.rs         # SelectDropdown (+ #[cfg(test)])
│       ├── toggle_switch.rs           # ToggleSwitch (+ #[cfg(test)])
│       ├── tooltip.rs                 # TooltipWrapper (+ #[cfg(test)])
│       └── grab_scroll.rs             # GrabScrollContainer & drag state (+ #[cfg(test)])
│
├── ui/                                # [dolphin-ui] Views GPUI tipis yang merender hasil Controller crates/* pakai components/
│   ├── Cargo.toml
│   ├── src/
│   │   ├── lib.rs
│   │   ├── assets/                    # DolphinAssets (#[folder = "../assets"])
│   │   ├── entities/                  # Wrapper GPUI Entity + async_channel dispatcher untuk crates/app-state
│   │   ├── root_shell/                # Root layout shell & keystroke routing
│   │   ├── setup_screen/              # View setup awal SteamRT & Proton
│   │   ├── notifications/             # Render kartu toast, stack blur/promotion, copy audit log, panel history notifikasi
│   │   ├── dynamic_island/            # Render HUD island, morphing pill, clock, profile picker, dan panels (downloads/runners/settings)
│   │   ├── home_stage/                # Render background_stage, video_surface (wrap BGRA -> RenderImage),
│   │   │                              #   hero/action bar (home_overlays), sidebar, install_context_menu
│   │   └── popups/                    # Render dialog_overlay, download_wizard view, game_settings views (tabs/*)
│   └── tests/                         # Headless GPUI reactivity & widget integration tests
│
└── app/                               # [dolphin-launcher] Binary entrypoint, bootstrap hydration, GPUI window_lifecycle (delegasi ke crates/system-tray)
    ├── Cargo.toml
    ├── src/
    │   ├── main.rs
    │   ├── lib.rs
    │   └── window_lifecycle.rs        # init_after_launch_coordinator & open_launcher_window (memakai AfterLaunchController)
    └── tests/
```

---

## 5. Peta Migrasi Modul Lama → Baru & Grafik Dependensi

### 5.1 Aturan Pemetaan Modul Saat Ini
- `shared/domain` + `ButtonTone` (enum murni dari `ui_kit/src/button.rs`) → `crates/domain` (`dolphin-domain`), dan `ButtonTone` di-re-export oleh `components::button` *(keputusan desain agar `crates/home-stage` bebas GPUI tanpa mengubah signature `PrimaryButtonPresentation`)*.
- `backend/api` → `crates/backend-api` (`dolphin-backend-api`)
- `backend/linux/src/{paths,fs_ops,store,fast_startup}.rs` + `validate_safe_relative_path` (dari `sophon.rs`) + `DolphinManagedManifest` / `load_managed_manifest` (dari `game_downloader/disk_and_hash.rs`) + `default_http_client()` (dari `runtime.rs`) → `crates/storage` *(keputusan desain: persistensi `.dolphin-manifest.json` dan `default_http_client()` berada di `storage` agar `game-import`, `game-downloader`, `steam-runtime`, dan `proton-manager` tetap sejajar tanpa saling bergantung; `backend-linux` me-re-export `default_http_client` jika diperlukan)*.
- `backend/linux/src/game_manifest.rs` → `crates/game-manifest`
- `backend/linux/src/kuro_cdn.rs` → `crates/cdn-kuro`
- `backend/linux/src/sophon.rs` → `crates/cdn-sophon`
- `backend/linux/src/game_downloader/` → `crates/game-downloader`
- `backend/linux/src/game_import.rs` + `detect_local_game_version` (dari `ops/download_ops.rs`) → `crates/game-import` *(keputusan desain: `detect_local_game_version` pindah ke `game-import` karena sudah bergantung pada `storage`, `cdn-kuro`, dan `cdn-sophon`)*.
- `backend/linux/src/launcher.rs` → `crates/game-launcher`
- `backend/linux/src/prefix.rs` + helper prefix murni (`list_prefixes_for_schema`, `has_game_appdata_in_prefix`, `game_appdata_subpaths` dari `ops/runner_prefix_ops.rs`) → `crates/wine-prefix`
- `backend/linux/src/presets.rs` + helper preset UI dari `popups/mod.rs` (`EnvPresetOption`, `build_preset_dropdown_options`, `match_preset_id_for_settings`) → `crates/presets`
- `backend/linux/src/{proton_catalog,proton_installer}.rs` → `crates/proton-manager`
- `backend/linux/src/runtime.rs` → `crates/steam-runtime`
- `backend/linux/src/queue.rs` → `crates/queue-engine`
- `backend/linux/src/media_cache.rs` → `crates/media-cache`
- `backend/linux/src/{lib,state,ops/*}.rs` (wiring async `LauncherBackend`, MangoHud/Gamemode/Gamescope/FPS/XXMI env builder, `copy_authkey`, `open_external`/`xdg-open`, `library_ops`, `download_ops`, `runner_prefix_ops`) → `crates/backend-linux`
- `ToastNotification`, logika/limit toast & history (`NotificationState`, push/dismiss/clear/unread, stack blur/promotion, auto-hide), plus `frontend/ui_shell/src/state/logger.rs` (`SessionFileLogger`, `format_copyable_log`, `resolve_log_dir`) → `crates/notifications` (`dolphin-notifications`)
- `frontend/ui_shell/src/state/profile.rs` (`UserProfile`, `ProfileAvatar`, `UserProfileStore`, `resolve_profile_dir`, `PRESET_AVATAR_PATHS`, `import_custom_avatar`, `reset_avatar`) → `crates/user-profile` (`dolphin-user-profile`)
- `frontend/ui_shell/src/state/{library,queue,runners,navigation,dispatcher}.rs` + sisa session non-notifikasi di `session.rs` + `formatting.rs` + `DialogRequest`/Escape stack `dismiss_top_layer` + helper bersama (`pick_game_icon_path`, `extract_runner_options`, `sync_runner_selection_index`) → `crates/app-state` *(keputusan desain: `SessionState` memegang `NotificationState` dan `UserProfile`; `LibraryEntity`/`QueueUiEntity` dll. yang memakai `gpui::Entity` dipisah ke `ui/src/entities/`; konstanta `PROGRESS_THROTTLE_MS = 80` didefinisikan di `crates/app-state` agar `QueueState` tidak mengimpor `RootPalette` dari `components`)*
- Logika onboarding non-GPUI & `mod tests` dari `frontend/ui_shell/src/views/setup_screen.rs` (`collect_setup_proton_options`, `default_setup_proton_index`, validasi submit profil/Proton/path, penyusunan `GlobalSettingsPatch` setup) → `crates/setup-wizard` (`dolphin-setup-wizard`)
- `frontend/ui_shell/src/state/settings_helpers.rs` + logika controller & validasi non-GPUI dari `views/island_panels/settings_panel/{mod,sections,after_launch}.rs` (`SettingsSyncDiff`, `compute_settings_sync_diff`, `validate_*`, `settings_runner_options`, `compute_runner_sync`, state konfirmasi hapus prefix/appdata & `AfterLaunchAction`) → `crates/launcher-settings` (`dolphin-launcher-settings`)
- `frontend/ui_shell/src/game_focus.rs` → `crates/game-focus`
- Logika non-GPUI di `frontend/ui_shell/src/views/notification_island/{mod,morph_and_clock,profile_picker}.rs` & `island_panels/{mod,downloads_panel,runners_panel}.rs` (`IslandMenuTab`, morph mode, clock/date format, tab orchestration) → `crates/dynamic-island` *(sedangkan render kartu toast, blur stack, history, copy log, dan open log dir di `history_and_toasts.rs` dipisah ke `crates/notifications` + `ui/src/notifications/`)*
- Logika non-GPUI di `frontend/ui_shell/src/views/{home_overlays/presentation.rs,sidebar.rs,install_context_menu.rs,background_stage.rs}` (`ActiveActionState`, `PrimaryButtonPresentation`, `ConnectivityBannerInfo`, `compute_reordered_ids`, `clamp_context_menu_y`, `MAX_VIDEO_POSTER_CACHE` poster LRU state) → `crates/home-stage`
- Ekstraksi & decoder BGRA mentah di `frontend/ui_shell/src/views/video_decoder.rs` → `crates/video-decoder` *(trait `VideoFrameSource` menghasilkan `RawBgraFrame { width, height, pixels: Vec<u8> }`, lalu `ui/src/home_stage/video_surface.rs` membungkusnya menjadi `gpui::RenderImage`)*
- `frontend/ui_shell/src/popups/download_game/import_rules.rs` + `build_download_request` + state validasi wizard → `crates/download-wizard`
- Helper murni tab settings di `frontend/ui_shell/src/popups/{mod.rs,game_settings/*}` (`GAME_SETTING_TABS`, `can_confirm_uninstall`, `next_focus_index`, validasi tab) → `crates/game-settings-ctrl` *(sementara `cycle_modal_focus`, `focusable_toggle`, `focusable_button`, dan render `DialogOverlay` tetap berada di `ui/src/popups/`)*.
- `frontend/ui_kit/` → `components/` *(ditambah `card.rs` yang mengekstrak pola kartu/surface berulang dari `ui`, serta re-export `ButtonTone` dari `crates/domain`)*
- `frontend/ui_shell/` render GPUI + `assets/` → `ui/` *(meliputi `root_shell`, `setup_screen`, `notifications`, `dynamic_island` termasuk tab `downloads_panel`/`runners_panel`/`settings_panel`, `home_stage` termasuk `background_stage`/`video_surface`/`home_overlays`/`sidebar`/`install_context_menu`, dan `popups` termasuk `dialog_overlay`/`download_wizard`/`game_settings`)*
- `AfterLaunchController`, `AfterLaunchEffect`, `TrayCommand`, `EXIT_HIDE_TO_TRAY`, `ENV_UI_CHILD`, `ENV_SKIP_TRAY_SESSION_TOKEN`, `is_ui_child_process`, `DolphinTray` (`ksni`), `build_tray_icon_pixmap`, dan `run_tray_supervisor` (dari `frontend/app/src/after_launch.rs` baris `1–243` dan `255–539`) → `crates/system-tray` (`dolphin-system-tray`, bebas GPUI)
- `frontend/app/src/{main,lib}.rs` (`collect_embedded_fonts`, `create_configured_session_state`, `hydrate_*`, `hydrate_initial_bootstrap_blocking`) + `LauncherWindowDeps` (`after_launch.rs` baris `244–253`) & `init_after_launch_coordinator`/`open_launcher_window` (dari `after_launch.rs` baris `541–746`) → `app/` (`dolphin-launcher`, memakai `crates/system-tray`)

### 5.2 DAG Dependensi Antar-Crate (Anti-Circular)
- **Layer 0:** `crates/domain` *(0 workspace deps)*
- **Layer 1:** `crates/backend-api` (`domain`), `crates/storage` (`domain`)
- **Layer 2 (Backend Feature Crates):**
  - `crates/game-manifest` (`domain`)
  - `crates/cdn-kuro` (`domain`, `storage`)
  - `crates/cdn-sophon` (`domain`, `storage`)
  - `crates/queue-engine` (`domain`)
  - `crates/wine-prefix` (`domain`, `storage`)
  - `crates/presets` (`domain`, `storage`)
  - `crates/media-cache` (`domain`, `storage`, `cdn-kuro`, `cdn-sophon`) *(keputusan desain: sesuai pemanggilan langsung `fetch_kuro_media` dan `fetch_hoyo_media` di `MediaCacheService::sync_media_staged`)*
  - `crates/steam-runtime` (`domain`, `storage`, `queue-engine`)
  - `crates/proton-manager` (`domain`, `storage`, `queue-engine`)
  - `crates/game-import` (`domain`, `storage`, `cdn-kuro`, `cdn-sophon`)
  - `crates/game-downloader` (`domain`, `storage`, `queue-engine`, `cdn-kuro`, `cdn-sophon`)
  - `crates/game-launcher` (`domain`, `wine-prefix`)
  - `crates/system-tray` (`domain`, `storage`, `game-launcher`, `ksni`, `libc`) *(pure Rust supervisor & tray state machine, bebas GPUI)*
- **Layer 2 (Frontend Controller Crates — semuanya bebas GPUI):**
  - `crates/notifications` (`domain`)
  - `crates/user-profile` (`image`) *(pure XDG profile & custom avatar resize store, 0 deps GPUI)*
  - `crates/app-state` (`domain`, `storage`, `notifications`, `user-profile`)
  - `crates/setup-wizard` (`domain`, `user-profile`)
  - `crates/launcher-settings` (`domain`, `app-state`)
  - `crates/game-focus` (`domain`)
  - `crates/video-decoder` *(pure Rust sidecar decoder, tanpa deps UI)*
  - `crates/dynamic-island` (`domain`, `notifications`, `user-profile`, `app-state`)
  - `crates/home-stage` (`domain`, `app-state`)
  - `crates/download-wizard` (`domain`, `presets`, `app-state`)
  - `crates/game-settings-ctrl` (`domain`, `presets`, `app-state`)
- **Layer 3 (Backend Adapter & Components):**
  - `crates/backend-linux` (`domain`, `backend-api`, `storage`, dan seluruh Layer 2 Backend Feature Crates selain `system-tray`)
  - `components` (`domain`, `gpui`, `chrono`) *(memakai & me-re-export `ButtonTone` dari `domain`)*
- **Layer 4 (UI Views GPUI):**
  - `ui` (`domain`, `backend-api`, `presets`, `notifications`, `user-profile`, `app-state`, `setup-wizard`, `launcher-settings`, `game-focus`, `dynamic-island`, `home-stage`, `video-decoder`, `download-wizard`, `game-settings-ctrl`, `components`, `gpui`, `rust-embed`)
- **Layer 5 (Binary App):**
  - `app` (`domain`, `backend-api`, `backend-linux`, `system-tray`, `notifications`, `user-profile`, `app-state`, `components`, `ui`, `gpui`, `gpui_platform`)

> **Pemutus Siklus Kunci:**
> 1. `validate_safe_relative_path` dan `DolphinManagedManifest`/`load_managed_manifest` berada di `crates/storage` serta `detect_local_game_version` berada di `crates/game-import`, sehingga `cdn-kuro`, `cdn-sophon`, `game-import`, dan `game-downloader` tetap bebas siklus.
> 2. `ButtonTone` berada di `crates/domain` (dan di-re-export `components`), sehingga `crates/home-stage` tidak bergantung pada `components`/`gpui`.
> 3. Helper murni bersama (`pick_game_icon_path`, `extract_runner_options`, `sync_runner_selection_index`) berada di `crates/app-state`, `EnvPresetOption`/`build_preset_dropdown_options`/`match_preset_id_for_settings` berada di `crates/presets`, dan `UserProfileStore` berada di `crates/user-profile`, sehingga `user-profile`, `app-state`, `setup-wizard`, `launcher-settings`, `home-stage`, `dynamic-island`, `download-wizard`, dan `game-settings-ctrl` membentuk DAG satu arah yang ketat.

---

## 6. Kebijakan Testing & Co-located Unit Tests

### 6.1 Prinsip Penempatan Test
1. **Co-located Unit Tests di Setiap Crate Fitur & Komponen:**
   - Setiap modul di `crates/<fitur>/src/*.rs` dan `components/src/*.rs` wajib menempatkan unit test-nya di dalam folder crate tersebut (`#[cfg(test)] mod tests` di modul terkait atau `tests.rs` submodule pada crate fitur itu).
   - Crate `crates/<fitur>` tidak mengimpor `gpui_platform` di `[dev-dependencies]`, sehingga menjalankan `cargo test -p dolphin-dynamic-island` atau `cargo test -p dolphin-game-focus` cepat dan terfokus pada logika & state machine fitur itu saja.
2. **Test Integrasi & Headless GPUI:**
   - Kontrak E2E backend lengkap (`LauncherBackend` + mock HTTP server + filesystem) berada di `crates/backend-linux/tests/`.
   - Tes reaktivitas widget GPUI, layout shell, fokus modal, dan asset embedding tetap berada di `ui/tests/` dan `components/tests/`.
   - Tes supervisor tray & CLI handoff tetap berada di `app/tests/`.

### 6.2 Peta Relokasi Test Existing (Semua 31 File Test + 11 Inline `mod tests`)
1. **Shared & Backend (`14` file test + `5` inline `mod tests`):**
   - `shared/domain/tests/{button_state_machine,domain_models}.rs` & `library.rs` inline tests → `crates/domain/`
   - `backend/linux/tests/game_manifest.rs` → `crates/game-manifest/`
   - `backend/linux/tests/kuro_resolver.rs` → `crates/cdn-kuro/`
   - `backend/linux/tests/sophon_resolver.rs` → `crates/cdn-sophon/`
   - `backend/linux/tests/game_downloader.rs` → `crates/game-downloader/`
   - `backend/linux/tests/{proton_catalog,proton_installer}.rs` & `proton_installer.rs` inline tests → `crates/proton-manager/`
   - `backend/linux/tests/runtime_bootstrap.rs` → `crates/steam-runtime/`
   - `backend/linux/tests/media_cache.rs` → `crates/media-cache/`
   - `backend/linux/tests/launch_engine.rs` → dipecah: unit `LaunchPlan`/PGID ke `crates/game-launcher/`, tes integrasi ke `crates/backend-linux/tests/`
   - `backend/linux/tests/store_and_prefix.rs`, `fs_ops.rs` & `fast_startup.rs` inline tests → dipecah ke `crates/storage/` & `crates/wine-prefix/`
   - `backend/linux/tests/startup_profile.rs` & `presets.rs` inline tests → `crates/presets/` + `crates/backend-linux/tests/startup_profile.rs`
   - `backend/linux/tests/linux_backend_e2e.rs` → `crates/backend-linux/tests/linux_backend_e2e.rs`
2. **Components (`4` file test + `3` inline `mod tests`):**
   - `frontend/ui_kit/tests/{chart_geometry,grab_scroll,interactive_primitives,text_buffer_utf8}.rs` + inline `tokens`, `text_input`, `select_dropdown` → `components/`
3. **Frontend Fitur & UI Views (`11` file test + `3` inline `mod tests`):**
   - `frontend/ui_shell/src/views/setup_screen.rs` inline tests → `crates/setup-wizard/`
   - `frontend/ui_shell/src/formatting.rs` inline tests & `store_and_assets.rs` (store/dispatcher/formatting) → `crates/app-state/` + asset tests di `ui/tests/`
   - `frontend/ui_shell/tests/logger_and_profile.rs` → `SessionFileLogger` ke `crates/notifications/`, `UserProfileStore` ke `crates/user-profile/`
   - `frontend/ui_shell/tests/{home_overlays_format,sidebar_reorder_state}.rs` → `crates/home-stage/`
   - `frontend/ui_shell/tests/navigation_and_lru.rs` → `NavigationState` & `QueueState` (telemetry LRU cap 120 sample) ke `crates/app-state/`
   - `frontend/ui_shell/tests/{pages_state,popups_validation}.rs` → `crates/launcher-settings/`, `crates/app-state/`, `crates/download-wizard/`, `crates/game-settings-ctrl/` (+ inline `game_settings/mod.rs` tests ke `crates/game-settings-ctrl/` & `crates/presets/`)
   - `frontend/ui_shell/tests/{background_stage,island_panels,notification_island,reactive_gpui}.rs` + helper `tests/common/mod.rs` (`StubBackend`) → logika murni (`MAX_VIDEO_POSTER_CACHE` / `notifications` / `dynamic-island` / `video-decoder`) ke crate fitur masing-masing, sedangkan uji render/fokus GPUI & `common/mod.rs` ke `ui/tests/`
4. **App & System Tray (`2` file test):**
   - `frontend/app/tests/cli_and_startup.rs` → state machine `AfterLaunchController`/tray ke `crates/system-tray/`, CLI/profile startup ke `app/tests/`
   - `frontend/app/tests/startup_profile.rs` → `app/tests/startup_profile.rs`

### 6.3 Verifikasi Migrasi
- Di akhir refaktor di worktree, seluruh tes existing yang dipindahkan ke crate masing-masing wajib tetap ada dan lulus dengan `cargo clippy --workspace --all-targets -- -D warnings` (`make clippy`) dan `cargo test --workspace` (`make test`).

---

## 7. Keputusan Desain untuk Builder *(Left to the Builder)*

Hal-hal implementasi berikut dapat diputuskan langsung saat menyusun rencana & eksekusi di worktree tanpa mengubah desain arsitektur:
- Penamaan persis fungsi/struct helper internal saat memecah file besar (misalnya memecah fungsi murni `notification_island` ke `crates/dynamic-island`) sepanjang tetap mengikuti konvensi penamaan Rust & docstring.
- Apakah pemindahan test dari `backend/linux/tests/*` dan `frontend/ui_shell/tests/*` ditaruh sebagai `#[cfg(test)] mod tests` di `src/` atau sebagian sebagai `crates/<fitur>/tests/` jika memakai test helper lintas file di dalam crate yang sama (misalnya mock HTTP server untuk `cdn-kuro` / `cdn-sophon` / `game-downloader`).
- Penyesuaian path relatif pada `#[folder = ...]` (`rust-embed`), `include_bytes!`, `manifests/`, `Makefile`, serta `[patch]` / `[workspace.dependencies]` di `Cargo.toml`.
- Urutan migrasi bertahap di dalam worktree (mis. fondasi & backend crates dulu, lalu frontend controller crates & `components/`, kemudian `ui/` & `app/` dengan `cargo check` di tiap fase).
