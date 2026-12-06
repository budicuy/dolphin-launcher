# Changelog

All notable changes to Dolphin Launcher are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.8.0] - 2026-12-07

### Added
- **Gamepad Library Overlay (`crates/gamepad-ui-ctrl`, `ui/src/library_view`, `ui/src/gamepad_mode`, `ui/src/root_shell`):** Added `GamepadSurface::LibraryOverlay` reusing the Desktop `LibraryView` inside `GamepadShell` with a smooth 180ms *fade + slide-up* open/close animation, full 2D gamepad/keyboard focus navigation (`LibraryFocusTarget`, Two-Stage Edit + mouse-focus detection on `Search games...`, auto-scroll `ScrollHandle`), `Select/Back` (`GamepadCommand::OpenContextMenu`) & keyboard `L` toggle shortcuts, sibling drawer transitions with `GlobalHud`, and game selection opening Gamepad Mode Detail View directly without leaving Gamepad Mode.
- **Guide Bar `LIBRARY` Prompt & Keycap SVG (`assets/icons/input/key-l.svg`, `ui/src/gamepad_mode/guide_bar.rs`):** Added `GuideIcon::GpSelect` (reusing `gp-back.svg`) and `GuideIcon::KeyL` (`key-l.svg`), displaying the **`LIBRARY`** prompt on `Home` & `Detail` surfaces and contextual `[NAVIGATE, SELECT, CLOSE]` prompts while `LibraryOverlay` is open.
- **Gamepad Mode `AddLocalGameModal` Layer 3 Support (`ui/src/root_shell/mod.rs`):** Rendered `AddLocalGameModal` on Layer 3 when opened from `LibraryOverlay`, added `ActivePopup::AddLocalGame` to the `Escape` `has_top_modal` guard, and intercepted gamepad inputs (`Back` closes the modal while consuming other commands so they never leak to the background).
- **Uninstalled Catalog Entries in Classic Sidebar (`ui/src/home_stage/sidebar.rs`):** Appended uninstalled catalog games to the Classic Mode sidebar dock rendered grayscale with subtle transparency (`opacity(0.65)`, hover `0.95`).

### Changed
- **Neon Dolphin Global Focus Ring (`components/src/tokens.rs`, `ui/src/gamepad.rs`):** Upgraded focus rings across gamepad/keyboard navigation to a crisp white border (`RootPalette::INK_50`) with a 2-layer magenta outer glow (`focus_glow_shadow()`).
- **Settings Active Rail Highlight (`ui/src/global_hud/settings_panel.rs`):** Styled the active/focused Settings category rail item with a solid theme accent background (`accent_primary`) and crisp white icon & text (`text_on_accent`).
- **Responsive `LibraryView` Grid & Solid Status Badges (`ui/src/library_view/mod.rs`):** Updated `LibraryView` to use responsive CSS Grid layout (`compute_library_grid_layout()`) and solid theme-colored status badges with white text (`Local`, version/`Installed`, `Catalog`).

### Fixed
- **Gamepad Appearance Search Auto-Scroll (`ui/src/popups/game_settings/tabs/appearance_tab.rs`):** Pressing **Search** in Gamepad Mode now automatically focuses and scrolls to the artwork search sub-panel, landing on `AppearanceSearchResult(0)` once results load.
- **Launch Tab `Game Executable Path (.exe)` Focus Ring (`components/src/text_input/path_input.rs`, `ui/src/popups/game_settings/`):** Fixed the missing focus ring on first D-Pad Down press by syncing `PathInput::focus_rings()` outside `render()` and removing clipping `overflow_hidden()`.
- **Classic Mode `"vLocal"` Label (`ui/src/home_stage/home_overlays.rs`):** Fixed local game badge text displaying `"vLocal"` instead of `"Local"`.

## [0.7.0] - 2026-12-07

### Added
- **Gamepad Mode Appearance Parity (`crates/gamepad-ui-ctrl`, `ui/src/gamepad_mode`, `ui/src/popups/game_settings`):** Added `GamepadDetailTab::Appearance` (7 detail tabs: `Overview`, `Launch`, `Compatibility`, `Shader`, `Manage`, `Appearance`, `Uninstall`) reusing `GameSettingsModal::render_appearance_tab()` with full 2D gamepad focus navigation (`focus_rows_for_active_tab`, 14 `SettingsFocusTarget` entries, `TwoStageEditState` for text inputs, `B` closing the artwork search sub-panel before exiting Detail View) and embedded **Save** row (`render_embedded_save_row`).
- **Artwork Source Filter (`Steam Store` / `SteamGridDB`) (`crates/local-game`, `crates/backend-api`, `crates/backend-linux`, `ui/src/popups`):** Added two clean source filter buttons (**`Steam Store`** default and **`SteamGridDB`**) to the icon & background image search sub-panels in both **Appearance** (Desktop & Gamepad) and **Add Local Game**, backed by `search_artwork_images_by_provider()` and `LauncherBackend::search_artwork_images_with_provider()` with explicit `401`/`403` (`Validation`) and `429`/network error propagation without leaking API keys.
- **SteamGridDB API Key Onboarding & Hot-Reload (`ui/src/entities/navigation.rs`, `ui/src/global_hud/`):** Selecting **`SteamGridDB`** without an API key skips network calls and shows a clean **`Add SteamGridDB API Key`** button that deep-links directly to **Settings → General & UI → SteamGridDB API Key** via single-consumer `RootShell` routing (`NavigationEntity::request_open_steamgriddb_settings()` → `GlobalHud::open_settings_at_steamgriddb()`). Settings displays a concise HD artwork guide and clickable link (`https://www.steamgriddb.com/profile/preferences/api`, mouse + D-Pad `A` via `xdg-open`) that automatically hides once the API key is saved, with immediate hot-reload requiring no launcher restart.

### Changed
- **Official Gryphline API for Arknights: Endfield `Games.exe` Sync (`crates/game-cdn/src/endfield_launcher.rs`):** Migrated `Games.exe` metadata and binary sync to the official Gryphline API (`launcher.gryphline.com`) using HTTP Range ZIP extraction (`206 Partial Content`, EOCD → Central Directory CRC32 → DEFLATE + SHA-256 verification) with full-ZIP fallback and offline Play stamp compatibility.
- **Settings → Dolphin Proton Status & Update Button (`ui/src/global_hud/settings_panel.rs`):** Renamed the healthy, up-to-date runtime status badge from `"Active"` to `"Up to Date"` and disabled the **Update** button (mouse and keyboard/gamepad) whenever Dolphin Proton is already installed, healthy, and up to date.

### Fixed
- **HD Steam Store Artwork Search (`crates/local-game/src/artwork_search.rs`, `artwork_store.rs`):** Fixed cropped/low-resolution icons and zoomed/blurry backgrounds in Local Game & Appearance search by using `library_600x900_2x.jpg` & `logo.png` for icons (replacing `460×215` `header.jpg` and `231×87` `tiny_image`), prioritizing `page_bg_raw.jpg` & native `1920×1080` `16:9` Steam `appdetails` screenshots with per-item thumbnails for backgrounds (removing duplicate `header.jpg` thumbnails), and adding Steam HD URL fallback on both install and preview cache.
- **Add Local Game Image Search Error Handling (`ui/src/popups/add_local_game/mod.rs`):** Replaced silent `.unwrap_or_default()` error swallowing with explicit `image_search_error` display and an **`Open Settings`** shortcut when SteamGridDB authentication or network requests fail.

## [0.6.0] - 2026-12-06

### Added
- **Persistent Per-Game Symlink Overlay Prefix (`crates/wine-prefix`, `crates/game-launcher`, `crates/backend-linux`):** Every game launch now runs inside its own lightweight persistent symlink overlay (`<prefixes_root>/overlays/<sanitized_id>/pfx`) pointing to the single shared `<prefixes_root>/SHARED/pfx/drive_c` (0-byte `drive_c` duplication) and `<prefixes_root>/SHARED/shadercache`, giving each game an isolated `wineserver` instance so multiple kernel anti-cheat games (e.g., Honkai: Star Rail, Zenless Zone Zero, Wuthering Waves, Neverness to Everness, Punishing: Gray Raven, and Arknights: Endfield) can run concurrently without `HoYoProtect` or `ACE-BASE` driver conflicts (`c0000355` / exit code 5).
- **Explicit `SHARED` Prefix Bootstrap (`bootstrap_shared_prefix`):** Automatically initializes or upgrades `prefixes/SHARED/pfx` during `Preparing` (serialized via `shared_prefix_bootstrap_lock` double-checked locking with `"Preparing shared Wine prefix..."` status toast) when the prefix is missing or after a `Dolphin-Proton` upgrade, while preserving Wine copy-on-write per-game `user.reg`/`userdef.reg` settings and refreshing `system.reg` on Proton version bumps via `<overlay_dir>/.overlay-proton-version`.
- Added unit, integration, and E2E tests covering persistent symlink overlays, symlink-safe deletion, `STEAM_COMPAT_SHADER_PATH` precedence, and concurrent cold-start bootstrap (`615 passed`, 0 warnings).

### Changed
- **Prefix Manager & Uninstall Lifecycle (`crates/wine-prefix`, `crates/backend-linux`):** Hidden the internal `overlays/` directory from Prefix Manager (`list_prefixes_for_schema`), rejected direct deletion of `"overlays"`, and wired symlink-safe overlay cleanup into `delete_prefix("SHARED")`, `delete_game_data_in_prefix("SHARED", ...)`, and `remove_install` without ever following symlinks into `SHARED/pfx/drive_c`.

## [0.5.0] - 2026-12-06

### Added
- **Per-Game Multi-Session Launch & End Session (`crates/domain`, `crates/storage`, `crates/game-launcher`, `crates/backend-linux`, `crates/system-tray`, `crates/app-state`, `ui`, `app`):** Added per-install `running_installs: HashMap<InstallId, RunningState>`, `BackendEvent::InstallSessionsChanged`, and per-install crash-recovery session files (`data_dir/active-sessions/<sanitized_id>.json`) so launching one game no longer turns every other game's **Play** button into **End Session** and users can launch or end sessions independently per game in both Classic Mode and Gamepad Mode.
- **Unified Shared Action Bar (`ui/src/shared_actions/mod.rs`):** Consolidated **Play / Install / Update / End Session**, **Check Update** (with 3-second `"Up to Date"` feedback in both Classic and Gamepad modes), and silent **Hide to Tray** controls into a single shared module.
- **GitHub Repository Button (`assets/icons/github.svg`, `ui/src/global_hud/top_bar.rs`):** Added a GitHub icon button to the right of the Notifications icon in the shared top bar that opens `https://github.com/budicuy/dolphin-launcher`.

### Changed
- **Single Brand Accent & Static Action Palette (`components/src/tokens.rs`, `ui`):** Standardized the global brand accent (`RootPalette::ACCENT_PRIMARY`) to logo magenta `#F038E8`, set the primary **Play / Install** CTA to static blue (`ButtonTone::Blue`), and preserved static tones for Download, Update, End Session, and Hide to Tray buttons.
- **System Tray & Window Lifecycle (`crates/system-tray`, `app/src/window_lifecycle.rs`):** Updated multi-session monitoring via `load_all_live_sessions` and comma-separated `ENV_SKIP_TRAY_SESSION_TOKEN` handling.

### Removed
- Removed the duplicate bottom-left `+` **Add Local Game** button (`add_local_btn_tooltip`, `bottom_divider`, and unused `ActivePopup` import) from `Sidebar` (`ui/src/home_stage/sidebar.rs`), as Add Local Game is already provided in `LibraryView`.
- Removed the unused **Accent Theme** customization setting and dead palette tokens (`PRESET_ACCENTS`, `with_accent`, `set_accent`, `color_swatch_size`, `action_play*`).

### Fixed
- Fixed scoped multi-game session termination (`crates/game-launcher/src/lib.rs`) by excluding shared Wine system daemons (`wineserver`, `services.exe`, `winedevice.exe`, `plugplay.exe`, `svchost.exe`, `lsass.exe`, `rpcss.exe`, `explorer.exe`, `conhost.exe`, `tabtip.exe`) and using direct `SIGKILL` when `kill_wineserver == false` so Proton's `SIGTERM` handler never invokes `wineserver -k` across sibling sessions.
- Fixed false `"Game process terminated abnormally"` / exit code `143` error toasts on **End Session** via a shared `terminated_flag: Arc<AtomicBool>` in `RunningProcessSession`.
- Fixed stale `Idle` exit callbacks and session file cleanup races during rapid End Session → relaunch via `remove_launch_handle_if_token -> bool` and `PersistedSessionInfo::remove_file_if_token`, and scoped `clear_up_to_date()` to the active game only.

## [0.4.0] - 2026-12-06

### Added
- Added a unified `RootShell`-owned shared HUD module (`ui/src/global_hud/`) shared across both **Classic Mode** and **Gamepad Mode**, providing floating top-right status badges (Downloads with circular progress ring, Settings with combined `0/1/2` update badge, Notifications counter, and 12-hour AM/PM clock) plus the three reusable overlay drawers: **Settings** (left slide-in), **Downloads** (top slide-down), and **Notifications** (top-right slide-down).
- Migrated the **SteamGridDB API Key** configuration (`TextInput` with Save/Clear actions, two-stage edit mode, and stale-focus cleanup) into the shared `SettingsPanel` (`General & UI` category).
- Enabled **UI Sound Effects** (`UiSfxGlobal` & `play_ui_sfx`) across Classic Mode interactions (`Sidebar`, `HomeOverlaysView`, `InstallContextMenu`, `LibraryView`, `GameSettingsModal`, `DownloadGameModal`, `AddLocalGameModal`, `DialogOverlay`, and `GlobalHud`) honoring the `ui_sound_effects` toggle.
- Added headless GPUI integration tests in `ui/tests/global_hud_classic.rs` covering Classic Mode drawers, modal-before-drawer `Esc` priority, `SteamGridDB API Key` edit/save/clear, top-scrim visibility in `LibraryView`, Setup Wizard without profile, and `UiSfxGlobal` synchronization.

### Changed
- Standardized Z-order across Classic Mode and Gamepad Mode: `top_scrim` renders at Layer 0.75 (above `BackgroundStage`, below top-left horizontal logos and `Sidebar`, and hidden on Classic `LibraryView`), `GlobalHud` renders at Layer 2 above mode content, and blocking modals/dialogs (`DownloadGameModal`, `GameSettingsModal`, `AddLocalGameModal`, `DialogOverlay`) always render above drawers and handle `Esc` first.
- Simplified `GamepadShell` to delegate top-right badges, drawers, and clock ticks to the shared `GlobalHud` via idempotent synchronization (`cx.observe`), morph-lock guards, and single-owner drawer SFX.
- Simplified the first-run Setup Wizard (`crates/setup-wizard`, `ui/src/setup_screen/mod.rs`) to focus strictly on default install/prefix directories and Dolphin Proton status without user profile fields.
- Renamed remaining active design tokens (`top_bar_ring_size`, `downloads_chart_height`, `modal_scroll_max_height`) and replaced `GamepadHintContext::DynamicIsland` with `GamepadHintContext::GlobalDrawer`.

### Removed
- Permanently removed the User Profile and Dynamic Island features along with all dead/zombie crates, components, animations, tokens, and tests: `crates/user-profile`, `crates/dynamic-island`, `ui/src/dynamic_island/` (after moving `DownloadsPanel` to `ui/src/global_hud/`), `ui/src/notifications/`, `components/src/grab_scroll.rs` (`GrabScrollContainer`), dead `island_*`/`avatar_*`/`toast_*` tokens and `island_morph` animation, plus floating-toast dead UI (`PopupNotif`, `Clear Active`, `active_toasts`, `popup_notifications_enabled`, `is_toast_blurred`).

### Fixed
- Fixed drawer backdrop pointer occlusion in `ui/src/global_hud/drawers.rs` (`.occlude()`, left/right `on_mouse_down` & `on_click` propagation blocking, and `!closing` / active-drawer chip guards) so clicking anywhere on the blurred background closes the open drawer cleanly without clicking through to underlying UI or re-toggling the top-right icons.
- Fixed stale `TextInput` focus and `text_edit` state persistence on `SteamGridDB API Key` when switching Settings categories or clicking Save/Clear.

## [0.3.0] - 2026-12-06

### Added
- Added a **Settings** icon button (`icons/settings.svg`) next to the Downloads button on the Gamepad Mode top bar (`ui/src/gamepad_mode/top_bar.rs` & `mod.rs`) with a combined update notification counter badge (`1` or `2`, including `ReadyToRestart`) for Dolphin Proton and Dolphin Launcher updates.
- Added per-category update notification counter badges (`1`) on the Gamepad Mode Settings left rail (`ui/src/gamepad_mode/settings_panel.rs`) for **Dolphin Proton** and **Launcher Updates**.
- Added post-render Instant Startup (`120 ms` deferred) and 15-minute idle-only periodic background auto-checks for both Dolphin Proton and Dolphin Launcher backed by a 15-minute persistent TTL cache (`UPDATE_CHECK_CACHE_TTL_SECS = 900s`) in `crates/storage/src/fast_startup.rs` (invalidated automatically on channel or build version/commit changes, fully backward-compatible with existing `startup-cache-state.json`).
- Serialized all `StartupSyncCache` reads and writes in `crates/backend-linux` through `sync_cache_lock` (`read_sync_cache`/`update_sync_cache` after `.await`) to prevent lost updates across concurrent background sync tasks.

### Changed
- Blocked all background update network fetches (startup post-render and 15-minute periodic loop) whenever a game is preparing or running (`RunningState != Idle`), while keeping manual **Check Update** buttons in Settings 100% live (bypassing cache and refreshing the 15-minute cache on success) and suppressing automatic info/error toasts during background checks.

### Removed
- Removed the duplicate eager startup launcher update check and startup info toast from `ui/src/root_shell/mod.rs` (migrated to deferred post-render backend sync without touching Classic Mode UI).

## [0.2.0] - 2026-12-06

### Added
- Added permanent **Arknights: Endfield** launch integration powered by a new internal `#![no_std]` Win32 PE helper crate (`crates/endfield-bridge`, ~6 KB, `kernel32.dll`-only, zero heap allocation, compiled at build time via `llvm-dlltool` + `rustc --target x86_64-pc-windows-msvc` + `lld-link` and embedded with `include_bytes!()`).
- Added dynamic manifest resolution and SHA-256 verified atomic streaming download of the official Gryphline `Games.exe` launcher binary (`crates/game-cdn/src/endfield_launcher.rs`) stored in `<data_dir>/runtime/endfield-launcher/` (`LinuxDirs::endfield_launcher_dir()`).
- Added fast background runtime verification (`< 1 ms`, fully offline when ready) and automatic on-demand bridge extraction / `Games.exe` download when clicking **Play** on Arknights: Endfield (`crates/backend-linux/src/ops/launch_ops.rs`).
- Added non-fatal Endfield runtime synchronization during **Install**, **Update**, and **Verify & Repair** jobs (`crates/backend-linux/src/ops/download_ops.rs`) so temporary runtime host outages never block main game downloads.
- Added comprehensive unit and mock-HTTP E2E integration tests across `crates/endfield-bridge`, `crates/storage`, `crates/game-cdn`, and `crates/backend-linux`.

### Changed
- Updated `.github/workflows/release.yml` to install the `x86_64-pc-windows-msvc` Rust target and `llvm` (`llvm-dlltool`) package for building the embedded Win32 bridge during Linux releases.

### Fixed
- Fixed Punishing: Gray Raven (`pgr`) prefix AppData detection, **Open Prefix** target resolution, and per-game prefix cleanup in `crates/wine-prefix` by updating `game_appdata_subpaths("pgr")` to `AppData/LocalLow/kurogame/PGR`, `AppData/Local/Temp/kurogame/PGR`, and `AppData/Roaming/KR_G143`.

### Security
- Added strict URL validation (before and after HTTP redirects) rejecting non-loopback `http://` and non-HTTP schemes, early-abort streaming size caps, RAII `.part` cleanup guards, strict Wine `z:\` path validation, and `--` CLI argument isolation for custom user launch flags on Endfield.

## [0.1.7] - 2026-12-05

### Fixed
- Fixed Wuthering Waves not being detected in Prefix Manager and **Open Prefix** falling back to the `SHARED` root by adding `AppData/Roaming/KR_G153` as the primary AppData path for `wuwa` in `crates/wine-prefix`.
- Fixed `list_prefixes_for_schema()` failing to list games after saving Game Settings by detecting per-prefix game usage directly from actual AppData directories instead of the removed per-install `prefix_path` field.

### Changed
- Refactored `has_game_appdata_in_prefix()` to scan all non-`Public` Wine user directories via `prefix_user_dirs()` instead of hardcoding `steamuser`.
- Deduplicated per-game prefix data removal in `delete_game_data_in_prefix_impl()` (`crates/backend-linux`) by delegating directly to `dolphin_wine_prefix::remove_game_data_in_prefix()`.

### Removed
- Removed the legacy per-install `prefix_path` field from `InstallSettings`, `InstallSettingPatch`, `PersistedInstallSettings`, `build_install_setting_patch`, and Game Settings UI (`config.json` files containing the old key remain backward-compatible on load and are cleaned on save).
- Removed unused legacy helpers (`WinePrefixManager`, `generate_unique_prefix_path`, `validate_prefix_removal`) from `crates/wine-prefix`.

## [0.1.6] - 2026-12-04

### Added
- Added periodic background game version checks (every 15 minutes while idle) alongside startup checks so newly released patches are detected automatically without restarting Dolphin Launcher.
- Added anti-cache HTTP headers (`Cache-Control: no-cache, no-store, max-age=0` and `Pragma: no-cache`) across all game CDN resolvers (`sophon`, `kuro`, `gryphline`, `perfectworld`) to prevent stale edge-cached version responses.

### Changed
- Removed static `manifests/*.json` files and migrated all 8 official game API endpoint definitions into a pure Rust built-in registry (`crates/game-manifest`) with no hardcoded version strings, ensuring every update check queries the live official game API directly.
- Optimized HoYoverse Sophon live version checks to use a single lightweight `getGameBranches` request instead of a two-step preflight request, and increased the startup version check timeout from 5 seconds to 10 seconds.
- Updated Wuthering Waves live version resolution to query Kuro Games's dynamic `index.json` endpoint while preserving multi-pack `SD`/`HD`/`UHD` quality pack support and preventing false downgrades.
- Manual **Check Update** now re-scans local game version markers on disk (such as `config.ini`) before comparing against the live API version.

### Fixed
- Fixed the **Update** button and version badge failing to appear on the game detail view after clicking **Check Update** or after background sync, caused by `LibraryState::update_installs` not syncing cached `details.latest_version` when `LibrarySynced` arrived.
- Fixed non-selected games not updating their detail view after **Check Update** or background refresh by emitting `BackendEvent::InstallDetailsUpdated` for the checked installation.
- Fixed a race condition in Desktop Mode where clicking **Check Update** could briefly display a false "Up to Date" button state before the asynchronous `LibrarySynced` event was applied.
- Fixed Gamepad Mode detail views reading an empty catalog `latest_version` instead of the installed game's resolved live `latest_version`.

### Removed
- Removed the `manifests/` directory (`genshin.json`, `hsr.json`, `zzz.json`, `wuwa.json`, `hi3.json`, `pgr.json`, `endfield.json`, `nte.json`) and unused `serde`/`serde_json` dependencies from `crates/game-manifest`.

## [0.1.5] - 2026-12-01

### Changed
- Simplified the wide card to hero banner transition in Gamepad Mode by removing extra zoom and overscan effects on the hero artwork, keeping the image transition synchronized with the detail view opening and closing animation.
- Removed the blur overlay from the top-left brand logo animation when entering or leaving a game detail view in Gamepad Mode.

### Fixed
- Fixed wide card slide and focus animations stopping when navigating left or right on the Gamepad Mode Home carousel.

## [0.1.4] - 2026-12-01

### Added
- Added a circular progress ring around the top-right Downloads icon in Gamepad Mode when downloads are queued or running.
- Added zoom and blur animations to the top-left brand logo when opening or closing a game detail view in Gamepad Mode.

### Changed
- Sorted installed games in the Gamepad Mode carousel by most recently played, placing the latest launched game on the left while keeping catalog games on the right.
- Removed outer glow from keyboard and gamepad focus rings in favor of crisp focus borders.

### Fixed
- Fixed subtle background jitter on the Home screen by keeping the ambient artwork static until you switch games or open a detail view.
- Fixed hero artwork snapping abruptly during the wide card to detail transition by delaying the crossfade and unifying the morph container.
- Fixed the Home background falling out of sync with the selected game after switching games, closing, and reopening Gamepad Mode.
- Fixed wide cards briefly sliding out of place when returning from a game detail view to the Home carousel.
- Fixed game titles, icons, and descriptions flickering when entering or exiting a game detail view in Gamepad Mode.

## [0.1.3] - 2026-11-30

### Fixed
- Fixed split-zip fresh installs (such as Arknights: Endfield) showing combined download and extraction totals (130.03 GB) in the Downloads & Queue panel. The queue now displays the actual archive download size (62.12 GB) while downloading, then switches to the unpacked size (67.91 GB) once extraction starts.
- Fixed Gamepad Mode showing `0.0.0` for `VERSION` and `INSTALLED VERSION` while a fresh install is queued, downloading, or paused, and showing the latest catalog version under `INSTALLED VERSION` before the game is installed. Both views now keep `VERSION` on the latest catalog version and display `Not Installed` under `INSTALLED VERSION` until installation finishes.
- Fixed `INSTALL SIZE` in Gamepad Mode jumping between download size and installed size (or showing partial download files after a pause and restart) when queuing a fresh install, and updated Arknights: Endfield catalog estimates to 62 GB download / 68 GB installed to match the live Gryphline API.

## [0.1.2] - 2026-11-30

### Fixed
- Fixed Neverness to Everness login runtime sync failing with an MD5 mismatch on the 0-byte manifest entry `qml/QtQuick/Controls/Styles/Flat/plugins.qmltypes`. Dolphin Launcher now verifies the archive `ZipChecksum` and exact extracted file size, skips raw-content MD5 comparison on 0-byte files, and reuses existing 0-byte files during Verify & Repair.
- Fixed Wine's floating 160x20 system tray bar appearing in the top-left corner when launching Neverness to Everness in background bridge mode. Dolphin Launcher now writes standard `NoTrayItemsDisplay` and `ShowSystray` registry policy values to the prefix's `user.reg` before launch.

## [0.1.1] - 2026-11-30

### Fixed
- Fixed Neverness to Everness login failing to open (`OneSDK init fail`) when launched directly through `HTGame.exe`. Dolphin Launcher now downloads and verifies the official `NTEGlobal` login runtime into `$XDG_DATA_HOME/dolphin-launcher/runtime/nte-launcher/` during install, update, and Verify & Repair jobs (keeping the game folder untouched and preserving `UserData/` sessions), symlinks `Client` read-only, and launches `NTEGlobalGame.exe` in background autoplay mode.
- Fixed background `NTEGlobalGame.exe` processes staying alive after closing Neverness to Everness. Dolphin Launcher now tracks `HTGame.exe` across Keep Open, System Tray, and restored sessions, shuts down leftover launcher processes when the game exits, and suppresses false crash toasts.
- Replaced the blurry 460x215 Steam thumbnail for Neverness to Everness with the latest 1920x1080 official PNG background from the Perfect World launcher manifest, and removed older cached `.jpg` files during media sync.

### Changed
- Pressing Play on Neverness to Everness before the login runtime is installed now prompts you to run Verify & Repair first.
- Wine prefix cleanup for Neverness to Everness now also removes `AppData/Local/NTEGlobalGame`.

## [0.1.0] - 2026-11-30

First public beta release of Dolphin Launcher, a native Linux desktop and gamepad-first game launcher built in Rust and GPUI.

### Added

#### Core Launcher and UI
- Desktop Mode featuring a full-bleed Home Stage, a left Quick Dock for installed and local games, and a top Dynamic Island for downloads, notifications, user profile, and global settings.
- Library page (`LibraryView`) with real-time search, `All` / `Installed` / `Local` / `Catalog` filters, visual game cards, and automatic fallback to the Library view when no games are installed.
- Gamepad Mode with carousel navigation, morphing detail view across 6 tabs, an on-screen virtual keyboard, and controller/D-pad input support.
- First-run Setup Wizard, theme and UI sound effects (`crates/ui-sfx`), background video playback (`crates/video-player`), and Linux system tray integration (`crates/system-tray`).

#### Supported Official Games and Unified CDN
- Official Global catalog support (built-in manifests, icons, Wine prefix cleanup paths, and preset avatars) for 8 titles: Genshin Impact (`genshin`), Honkai: Star Rail (`hsr`), Zenless Zone Zero (`zzz`), Wuthering Waves (`wuwa`), Honkai Impact 3rd (`hi3`), Punishing: Gray Raven (`pgr`), Arknights: Endfield (`endfield`), and Neverness to Everness (`nte`).
- Unified CDN crate (`crates/game-cdn`) dispatching Sophon, Kuro, Gryphline, and Perfect World (`PatcherXML0` AES-128-CBC + zlib) providers through a single 8-function interface.
- Streaming `split_zip_worker` (`MultiVolumeReader`) for multi-part `.zip.001..NNN` archives without full-disk concatenation, and `direct_file_worker` with HTTP `Range` byte-slice support and mirror failover, both enforcing symlink and path-traversal rejection.
- Resumable download queue (`crates/queue-engine`) with single-permit execution gating, atomic prioritization, live CTA state sync, and pause-on-exit progress preservation.

#### Local Games and Custom Artwork
- Dedicated `crates/local-game` crate supporting `.exe`-only import, title/slug derivation, and safe uninstall guards that remove only launcher metadata and cached artwork without deleting shared parent directories.
- Custom artwork search via Steam Store and optional SteamGridDB API v2, with local file import, 1:1 256x256 PNG icon cropping (including `.ico` files), and content-hashed artwork storage (`custom_icon_<sha8>.png`, `custom_background_<sha8>.*`).
- `Appearance` tab in Desktop `GameSettingsModal` to rename games and customize or reset icons and backgrounds at any time.

#### Proton, Wine Prefixes, and Self-Updater
- Automatic Dolphin Proton runner management (download, SHA-256 verification, and repair) alongside isolated or shared Wine prefix management (`crates/wine-prefix`).
- Per-game shader cache directories (migrated automatically on game rename) and custom environment variable and launch argument overrides.
- Self-updater (`crates/self-updater`) and POSIX `install.sh` supporting `Beta` and `Stable` channels (with backward-compatible `"rolling"` mapping to `Beta`), dated `.tar.gz` release archives (`Dolphin-Launcher-x86_64-<TAG>-<YYYYMMDD>.tar.gz`), and SHA-256 verification.

### Requirements

- 64-bit Linux distribution with `glibc >= 2.35` (Ubuntu 22.04+, Debian 12+, Fedora 39+, Arch Linux, openSUSE Tumbleweed, SteamOS 3.6+)
- Vulkan-capable GPU
- Wayland or X11 desktop session

[Unreleased]: https://github.com/budicuy/dolphin-launcher/compare/v0.1.6...HEAD
[0.1.6]: https://github.com/budicuy/dolphin-launcher/compare/v0.1.5...v0.1.6
[0.1.5]: https://github.com/budicuy/dolphin-launcher/compare/v0.1.4...v0.1.5
[0.1.4]: https://github.com/budicuy/dolphin-launcher/compare/v0.1.3...v0.1.4
[0.1.3]: https://github.com/budicuy/dolphin-launcher/compare/v0.1.2...v0.1.3
[0.1.2]: https://github.com/budicuy/dolphin-launcher/compare/v0.1.1...v0.1.2
[0.1.1]: https://github.com/budicuy/dolphin-launcher/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/budicuy/dolphin-launcher/releases/tag/v0.1.0
