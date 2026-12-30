# Changelog

All notable changes to Dolphin Launcher are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.18.1] - 2026-12-31

### Changed
- **Lower memory usage during gameplay with instant game switching:** Automatically releases unused cached background artwork and frees memory when a game starts (while keeping the active wallpaper visible in **Keep Open** mode), tightens background worker usage, and keeps installed game wallpapers preloaded while browsing so switching games stays instant — cutting launcher memory usage roughly in half while playing.
- **On-demand UI sound effects:** UI audio now opens only when a sound plays and suspends automatically after 5 seconds of inactivity, while a game is running, or when the window loses focus, eliminating idle PipeWire/audio streams during gameplay.
- **Zero-wakeup gamepad & System Tray standby:** Disabled the unused background force-feedback polling loop, parked controller polling while a game is active or unfocused (discarding buffered in-game inputs on return), and switched **System Tray** standby to event-driven process monitoring so the supervisor uses 0% CPU and zero periodic wakeups while still reopening the launcher immediately when your game exits.
- **Deferred background checks during gameplay:** Background update checks, game rules refreshes, runtime metadata lookups, and cache housekeeping now pause or defer while a game is running and resume automatically once you finish playing, while cached update badges remain visible immediately on reopen.

### Fixed
- **Classic Mode Game Settings keyboard navigation:** Fixed arrow keys, `Enter`, `Space`, and `Esc` not working inside the per-game **Game Settings** modal in Classic Mode, made the **Close** footer button reachable from every tab (including **Overview**), kept focus in place after exiting text fields, and ensured `Esc` closes inline confirmation dialogs or artwork search before closing the modal.

## [0.18.0] - 2026-12-26

### Added
- **Isolated per-game prefixes:** Every game now runs in its own isolated prefix so you can launch multiple games simultaneously and switch Proton runners freely without cross-game conflicts. Old shared prefixes can still be removed safely from **Settings → Storage**.
- **Custom prefix & shader cache location:** Choose a custom folder to store a game's prefix and shader cache together when adding a local game, downloading or importing a catalog game, or changing it later in **Game Settings** (with the choice to **Create New Prefix** or **Move Existing Prefix**).
- **Automatic game compatibility rules:** Dolphin Launcher now checks for updated per-game compatibility rules and launch defaults in the background (with offline fallback), updating the **Launch** tab automatically while keeping your manual settings intact.
- **Full support for 20 languages:** Expanded built-in translations across East Asia, Southeast Asia, South Asia, Europe, and Latin America — including English, Indonesian, Malay, Filipino, Vietnamese, Thai, Simplified & Traditional Chinese, Japanese, Korean, Hindi, Bengali, German, French, Spanish, Brazilian Portuguese, Italian, Polish, Russian, and Turkish — with automatic system language detection.
- **Skip Official Launcher toggle for *Neverness to Everness*:** Added a **Skip Official Launcher** toggle in **Game Settings → Launch** (enabled by default). When enabled, the official launcher stays hidden in the background and automatically starts the game once ready. Turn it off whenever you want to open the official launcher directly, such as to change compatibility or account settings.
- **Unified Storage screen:** Combined Storage and Prefix Management into a single **Settings → Storage** page with two summary cards for installed games and prefixes, default folder paths, game icons, full prefix paths, and a `⋯` action menu for every item.
- **More consistent UI sound effects:** Added sound feedback across toggles, dropdowns, action menus, tabs, setup screens, and keyboard/controller controls, tuned to blend seamlessly with the existing launcher sounds.
- **Install folder Change button:** Added a **Change** button for the game installation directory in **Game Settings → Manage** so you can update moved game folders easily.
- **Full keyboard & controller navigation:** Added smooth keyboard and gamepad support inside **Storage** and **Game Settings**, including full access to per-game settings in Gamepad Mode.

### Changed
- **Faster installations with live extraction progress:** Proton builds, Steam Linux Runtime, add-ons, and launcher updates now extract faster and display live extraction progress bars.
- **Lighter release binary & daily diagnostic logs:** Reduced the release package size while keeping full performance and all built-in assets intact, and added automatic daily rotating launcher logs for easier troubleshooting.
- **Smarter launch defaults:** Your manual **Graphics API** (including **Auto**), **Wayland**, and launch argument choices always take priority over updated remote rules.
- **Simplified launch settings for *Neverness to Everness*:** Removed the **Graphics API** dropdown for *Neverness to Everness*, since DirectX compatibility is managed directly inside the game's official launcher settings.
- **Consistent dropdowns & menus:** Unified all dropdowns and `⋯` menus so they behave the same way — pressing `Esc` or clicking outside always closes them cleanly, and menus near the bottom flip upward instead of getting cut off.
- **Cleaner focus highlights & layout:** Updated keyboard/controller focus highlights so glows no longer bleed into card content, widened the **Graphics API** and **Shader Cache** dropdowns, and simplified prefix controls in **Game Settings → Manage** to **Open Folder** and **Change**.
- **Simpler `General & UI` settings:** Reorganized into three sections (**Interface**, **Display & Sound**, and **Behavior & Artwork**) with a compact 2×2 toggle grid, inline sliders, and cleaner rows without extra descriptions (keeping only the SteamGridDB API help note).
- **Streamlined `XXMI Mods` settings:** Grouped into **Core Runtime & Manager** and **Game Importers** with one row per game, inline confirmation prompts, and no duplicate update rows or disabled toggles for uninstalled packages. The original experimental warning banner remains.
- **Simplified `Configure Local Game` layout:** Reorganized into three flat tabs (**General**, **Proton**, and **Add-ons**) with a clear list of required components when setup is incomplete, plus **Download** buttons that jump straight to the right tab if Proton or SteamRT isn't installed yet.
- **Single-row update actions:** Placed **Check Update**, **Update**, and **Repair** buttons on one row in **Dolphin Proton**, **Dolphin HUD**, and **Launcher Updates**.
- **Unified navigation, auto-scrolling & UI sounds:** Reworked keyboard and controller navigation across the app so focus lands directly on controls (not outer cards), scrolls focused items into view automatically, and plays consistent sound cues across mouse, keyboard, and gamepad.
- **Consistent `Open Shader Folder` button:** Styled the **Open Shader Folder** button in **Game Settings → Shader** to match the other action buttons.

### Fixed
- **Proton-Wineland & runtime archive extraction:** Fixed installation failures on archives containing system symlinks (such as `/etc/drirc`) and resolved progress bars that stayed stalled while extracting.
- **Neverness to Everness (`NTE`) launch reliability & language:** Fixed quest resource download errors (**Error Code: 1,000**) and startup instability caused by launching before resource checks finished, ensured relaunching works even when the official launcher stays idle in the background, and ensured the game defaults to English instead of falling back to Chinese on unsupported system locales.
- **Dropdown scrolling & scrollbar:** Fixed scrolling inside dropdown menus from also scrolling the page behind them, added a visible scrollbar for long lists, and kept long option labels neatly truncated.
- **Uninstall prompts & cache notices:** Removed the duplicate confirmation question when uninstalling local runtime components (SteamRT, Proton, add-ons) and removed the stale offline/rate-limit notice banner.
- **GitHub rate-limit errors:** Fixed update check failures caused by rate limits in **XXMI Mods** and **Launcher Updates**.
- **Missing checking state on update buttons:** Fixed **Check Update** buttons in **Dolphin Proton**, **Dolphin HUD**, **Launcher Updates**, and **XXMI Mods** so they clearly show when a check is in progress.
- **XXMI downloads during GitHub rate limits:** Fixed **XXMI Mods** downloads failing when GitHub's request limit is reached by reusing cached release data when available and reducing redundant update checks.
- **Navigation & slider quirks:** Fixed vertical navigation skipping over nearby rows, fixed left/right keyboard adjustment on sliders, made **Release Changelog** rows focusable, allowed pressing **Left** from the Classic Mode top bar to jump back to the sidebar, and fixed unreachable controls in **Manage**, **Add-ons**, and **SteamRT**.
- **Gamepad Mode crash:** Fixed a crash when interacting with the Gamepad Mode carousel.

## [0.17.0] - 2026-12-23

### Added
- **Delta updates for Kuro Games (*Wuthering Waves* & *Punishing: Gray Raven*):** Updates now download compact `.krpdiff` patch bundles instead of re-downloading the entire game, including only the quality packs you have installed (`SD` / `HD` / `UHD`).
- **Pure-Rust `HDiffPatch` engine (`dolphin-hdiffpatch`):** Implemented a pure-Rust (`#![forbid(unsafe_code)]`) patcher with single-pass inline MD5 verification, real-time progress reporting, cooperative cancellation, and strict path allowlisting.
- **Disk-space preflight & safe cleanup:** Checks available disk space before starting an update, orders space-reclaiming patch groups first, and removes obsolete old files listed in the manifest as soon as each group finishes committing.

### Changed
- **Faster resumable verification & unified update progress:** Local file verification now runs in parallel and caches verified `(size, mtime, md5)` fingerprints across resumes. Downloads and background patching now share one continuous progress bar without resetting per group, and `Applying patch` reports live progress and disk speed.

### Fixed
- **No full-file fallback on disk-full errors:** Out-of-space (`ENOSPC`) and disk I/O errors now fail fast with a clear error message instead of attempting to download full multi-gigabyte replacement files onto a full drive.

## [0.16.1] - 2026-12-21

### Fixed
- **DW-Proton downloads:** Automatically download DW-Proton builds from the official GitHub mirror when `dawn.wine` fails to serve files, and fall back to the mirror API if the primary release list is unreachable.

### Changed
- **Cleaner launch defaults for *Honkai: Star Rail* and *Petit Planet*:** Removed the legacy `STUB_WINTRUST=1` and `jsproxy=n,b` defaults since Dolphin Proton 0.2.3+ handles *Honkai: Star Rail* natively and *Petit Planet* only needs the Steam shim.

## [0.16.0] - 2026-12-21

### Added
- **Local Game Runtime (Experimental):** Added an isolated runtime manager so you can add and play your own Windows (`.exe`) games directly from Dolphin Launcher without affecting catalog games.
- **Step-by-step Local Game Setup Wizard:** Guided first-time setup when adding a local game, complete with download progress bars, version badges, and optional anti-cheat and voice add-ons.
- **Configure Local Game (`Settings → Configure Local Game`):** Manage Proton builds (GE-Proton, Proton-CachyOS, DW-Proton, Proton-Wineland), Steam Linux Runtime (`steamrt4` / `steamrt3`), optional add-ons, defaults, repair, and uninstall from one screen, including an illustrated setup guide.
- **Per-game Local Runtime tab:** Dedicated **LOCAL RUNTIME** tab in Game Settings for local games to pick a Proton build, Steam Runtime version, isolated prefix folder, controller preference, 32-bit compatibility, and optional add-ons.
- **Wayland toggle (`Game Settings → Launch`):** Added an **Enable Wayland** option for both catalog and local games (enabled by default for *Petit Planet* and *Girls' Frontline 2: Exilium* on Wayland sessions).

### Changed
- **Cleaner local game views & defaults:** Local games now open directly to the **LOCAL RUNTIME** tab, hide the catalog Overview tab, show the Dolphin emblem and setup wallpaper by default when no custom artwork is set, and clearly state that removing a local game leaves your game files untouched.
- **Clearer experimental notices:** Simplified the **Configure Local Game** and **Dolphin HUD** beta banners into beginner-friendly explanations, with inline `INSERT` and `ALT + INSERT` shortcut badges for Dolphin HUD.
- **Wider Settings layout & clearer Proton selector:** Widened the Settings drawer to fit translations cleanly and displayed the actual installed Proton name instead of a generic auto label.

### Fixed
- **Keyboard & controller navigation:** Fixed dropdown selection when opened via keyboard or gamepad, prevented focus loss after closing dropdowns in both Classic and Gamepad modes, and improved directional navigation across Settings tabs and the Setup Wizard.
- **Prefix safety & uninstall protection:** Protected local game prefixes from accidental removal in Prefix Management, prevented deleting prefixes that are running or shared with another local game, and ensured Proton uninstall always removes the exact build selected.

## [0.15.2] - 2026-12-20

### Added
- **Simplified Chinese (`zh_CN`) localization:** Added full Simplified Chinese UI translations (`crates/i18n/locales/zh_CN.json`) and a Simplified Chinese README (`README.zh-CN.md`) linked across English, Indonesian, and Chinese documentation (PR #2 — thanks to @Fuck-GH-Admin!).

### Fixed
- **Neverness to Everness (`NTE`) direct launch with Dolphin-Proton 0.2.2+:** Added `ensure_runtime_drive_symlink` in `crates/wine-prefix` and wired it into NTE bridge launch in `crates/backend-linux` to map a non-`Z:` drive (preferring `dosdevices/h:`) to `runtime/` (grandparent of `NTEGlobal/`). Automatically removes stale symlinks pointing directly to `NTEGlobal/` or `nte-launcher/` while preserving `c:`, `g:`, `z:`, and any unrelated user drive mappings, and refuses to map `/`. Fixes the official launcher displaying `安装游戏` (missing `Client/`), `initPatcherConfig err:-4`, and the disk-root warning dialog aborting `HTGame.exe` on attach.

### Security
- **Upgraded `zip` (`2.6.1` → `9.10.0`):** Resolves Dependabot alerts `CVE-2026-115905` (critical zip cloaking parser differential), `CVE-2026-115909` (high unbounded symlink-target handling), and `CVE-2026-115906` (medium AES HMAC bypass on premature EOF), updating `entry.name()` handling in `endfield_launcher`, `split_zip_worker`, and `xxmi_ops` to validate and propagate invalid UTF-8 entry name errors.

## [0.15.1] - 2026-12-19

### Added
- **Live CDN API health checks:** Added `#[ignore]` live API smoke tests covering all 14 games / 8 providers in `crates/game-cdn` and a daily GitHub Actions workflow (`.github/workflows/api-health.yml`).

### Fixed
- **Kuro Games update detection (`Punishing: Gray Raven` & `Wuthering Waves`):** Migrated both games exclusively to Kuro unified launcher v2 dynamic endpoints, removing legacy v1 fallback and hardcoded `3.8.0` URLs so update checks always use live release metadata.
- **Game drive symlink diagnostics:** Log a warning to `stderr` instead of silently ignoring errors when `ensure_game_drive_symlink` fails to map `dosdevices/g:` on Linux launch.

## [0.15.0] - 2026-12-19

### Added
- **Multi-language UI (`English` & `Bahasa Indonesia`):** Added `crates/i18n` with live language switching in **Settings → General & UI** across Desktop Mode, Gamepad Mode, Setup Screen, Library, Settings, and modals (leaving game titles, descriptions, and technical terms untranslated).
- **UI Scale & Font Size sliders (`50%`–`200%`):** Added persistent stepped sliders in **Settings → General & UI** with live display scaling across all typography, spacing, controls, and cards without restart (including touch drag support).
- **Linux touchscreen support (`Wayland` & `X11/XWayland`):** Added `wl_touch` and `XI_Touch*` support via patched `gpui_ce_linux` for native tap, touch scroll, slider scrubbing, carousel swipe, and **Drag to Move** window dragging on handheld devices (ROG Ally, Steam Deck, Legion Go).
- **Gamepad Mode carousel grab & swipe:** Added mouse grab-drag, touchscreen swipe, and wheel scrolling with continuous smooth card scaling on drag and soft release snap.
- **Setup Screen keyboard, controller & Guide Bar:** Added full keyboard (`↑/↓/←/→`, `Tab`, `Enter`, `Esc`) and controller navigation defaulting to **Continue**, plus a contextual bottom Navigation Guide Bar.
- **Frameless native window controls:** Replaced the OS titlebar with built-in minimalist Minimize, Maximize/Restore, and Close buttons, 8-way edge/corner resizing, an auto-hiding glass-blur **Drag to Move** top hint, and adaptive behavior across GNOME, KDE, Hyprland, Niri, and X11.
- **Desktop Overview tab & Gamepad Detail Back button:** Added the **Overview** tab to Classic Mode **Game Settings** and a minimalist `← Back` button to Gamepad Mode Detail View.
- **Library layout modes (`Grid`, `Table`, `List`):** Added persistent **Grid**, **Table**, and **List** layouts with blurred setup-wall background and shared slide-fade open/close animations across Desktop and Gamepad modes.
- **Classic Mode Import button & live Not Installed metadata:** Added an **Import** button next to **Download** for uninstalled games in Classic Mode and displayed live publisher, version, and download size inline.
- **Download size badges (`Settings`):** Display live download sizes next to status badges in **Dolphin HUD**, **Dolphin Proton**, and **Launcher Updates**.
- **Launcher repair (`Settings → Launcher Updates`):** Added a **Repair Launcher** action to re-download, SHA256-verify, and re-apply the current launcher binary and desktop assets even when up to date.
- **Prefix folder shortcuts (`Settings → Prefix Management`):** Added **Open Folder** buttons for the Shared Prefix, per-game prefix data rows, and legacy prefixes.
- **Per-game XXMI delete (`Settings → XXMI Mods`):** Added per-game **Delete** controls for GIMI, SRMI, ZZMI, WWMI, HIMI, and EFMI with **Delete Only** (keeps `Mods/`, `ShaderFixes/`, `d3dx_user.ini`) and **Clean Remove** modes.
- **Launcher Logo toggle (`Settings → General & UI`):** Added a toggle to hide or show the top-left horizontal Dolphin Launcher logo in Classic and Gamepad modes.
- **Dolphin HUD in About (`Settings → About`):** Added the `budicuy/dolphin-hud` repository link and included Dolphin HUD version in **Copy System Info**.

### Changed
- **Home brand logo sizing:** Slightly reduced the top-left horizontal Dolphin Launcher logo (`352×132` → `304×114`) for cleaner framing in Classic and Gamepad modes.
- **Modal hero headers & cleaner Download modal:** Replaced plain titlebars in **Game Settings** and **Download / Install** modals with blended game artwork banners, icons, and compact metadata; removed the redundant Wine/Proton Prefix row from the Download modal.
- **Classic Mode header, Overview layout & Library icon:** Simplified the Classic Mode game header into a single icon-aligned inline metadata row (publisher, version, size), stacked **Language & Audio Support** cards vertically in **Overview**, and replaced the sidebar Library dots with a clean `layout-grid` SVG icon.
- **Launcher icon:** Updated app icons, fallback logo, and System Tray icon to the new circular white-background Dolphin emblem.

### Fixed
- **Gamescope / SteamOS controller focus latch:** Allowed controller input on Gamescope startup before initial window activation while still blocking background input when Steam Overlay or Quick Access Menu takes focus.
- **Gamepad Detail View Back button:** Pinned the `← Back` button and slightly deeper top scrim above the scrollable Detail View sheet in brighter primary text so it stays visible while scrolling.
- **Kuro Games dynamic hero artwork & poster refresh:** Updated **Wuthering Waves** and **Punishing: Gray Raven** to the Kuro unified launcher v2 background API, auto-invalidated startup media TTL when manifest endpoints change, and keyed Gamepad poster cache by file size + `mtime` so carousel cards refresh immediately.
- **Library card rounded clipping:** Applied inner corner radius directly to Library card artwork and gradient overlays to prevent square image overflow.
- **System Tray close behavior:** Closing the launcher window (`X`) or clicking **Quit** in the System Tray while a game is running no longer terminates the game, and reopening the launcher manually opens the window directly in `Running` state.
- **Classic Mode keyboard focus:** Fixed keyboard navigation stopping until a mouse click after switching from Gamepad Mode back to Classic Mode.
- **Dolphin HUD preview lightbox (`Compatibility` tab):** Fixed controller **B** (`Back`) failing to close the HUD preview lightbox opened from per-game Compatibility settings.
- **HomeStage background switching:** Eliminated inconsistent delays when switching games via optimistic install selection, a 24-slot decoded image LRU cache, and sequential background prewarming.

## [0.14.0] - 2026-12-17

### Added
- **Dolphin HUD (`Settings → Dolphin HUD` & `Compatibility` tab):** Built-in download, update, repair, delete, and SHA256 verification for `budicuy/dolphin-hud`, plus a per-game toggle in the **Compatibility** tab with preview lightbox and direct Proton environment setup.
- **XXMI Mods delete & reinstall prompts (`Settings → XXMI Mods`):** Added a single **Delete XXMI** control with **Delete XXMI Only** (keeps `Mods/`, `ShaderFixes/`, and `d3dx_user.ini`) and **Clean Remove** modes, plus an inline **Use Existing Data** vs **Clean Install** prompt when reinstalling over saved mod data.
- **New catalog games:** Added **Petit Planet**, **Arknights**, **Stella Sora**, and **Girls' Frontline 2: Exilium** (Global) with full download, update, repair, existing installation import, dynamic official hero artwork, and Wine prefix AppData cleanup.
- **Two-phase delta update verification:** Added two-phase verification during delta updates to catch mismatched or incomplete patch files earlier.
- **Global Unity `Arial` font patch:** Automatically provisions an `Arial` TTF font into Wine prefixes on launch to fix missing text and input fields in Unity games under Proton.

### Changed
- **Live CDN install sizes:** Replaced static catalog size estimates with live CDN preflight sizes in Classic and Gamepad Overview views.
- **Dynamic hero artwork:** Updated **Silver Palace** and **Wuthering Waves** to fetch hero backgrounds dynamically from their official launcher APIs.

### Fixed
- **Import toggle layout:** Fixed alignment of the existing-installation import toggle in the download modal.
- **Silver Palace & Wuthering Waves manifest handling:** Fixed the broken Silver Palace launcher probe URL and added automatic failover to newer Kuro manifest endpoints for Wuthering Waves.

## [0.13.0] - 2026-12-16

### Added
- **Experimental XXMI Mod Loader (`Settings → XXMI Mods`):** Added opt-in (default OFF) 3DMigoto/XXMI mod loader management with official GitHub package downloads for **XXMI Core Libraries** (`SpectrumQT/XXMI-Libs-Package`) and 6 game importers (**GIMI**, **SRMI**, **ZZMI**, **WWMI**, **HIMI**, **EFMI**).
- **Single-Session Win32 GUI Wrapper (`XXMI Launcher.exe`):** Added an embedded `#![no_std]` Win32 PE64 wrapper (`crates/xxmi-bridge`) that injects XXMI inside the game's Proton session (`WH_CBT` `HookLibrary` for ZZZ, HSR, Genshin, HI3, and Wuthering Waves; `3dmloader.dll::Inject` for Arknights: Endfield) while keeping all game installation directories 100% untouched.
- **No Reload Mod Manager (NRMM) Integration:** Added Download, Launch, manual Update check, and an opt-in **Auto-launch NRMM with XXMI** toggle in **Settings → XXMI Mods** for `Aglglg/No-Reload-Mod-Manager` (Linux `.AppImage`).
- **Automatic NRMM Mods Path Sync:** Automatically merges installed XXMI `Mods/` directories into `~/.local/share/no_reload_mod_manager/shared_preferences.json` (`flutter.modsPathGenshin`, `flutter.modsPathHsr`, `flutter.modsPathZzz`, `flutter.modsPathWuwa`, `flutter.modsPathEndfield2`) without overwriting existing user preferences.
- **Manual XXMI & NRMM Update Checks:** Added a single manual **Check Update** action (no startup auto-check) that checks XXMI Core Libraries, NRMM, and all 6 game importers in parallel, activating per-item **Update** buttons only when a newer release exists while preserving `Mods/`, `ShaderFixes/`, and `d3dx_user.ini`.
- **Per-Game Graphics API Selector (`DirectX 11` / `DirectX 12`):** Added a conditional **Graphics API** dropdown under **Game Settings → Launch** for supported titles (**Wuthering Waves**, **Arknights: Endfield**, **Neverness to Everness**, **Silver Palace**, **Aniimo**) with automatic DirectX 11 enforcement when XXMI is active on Wuthering Waves or Arknights: Endfield.
- **Experimental Warning Banner:** Added a prominent **Experimental Feature** warning callout at the top of **Settings → XXMI Mods** informing users that XXMI on Linux/Proton is experimental and may encounter bugs or crashes.

### Fixed
- **Dolphin-Proton GameRule Forwarding under XXMI:** Forwarded per-game Dolphin-Proton environment variables and Steam Shim settings (`STUB_WINTRUST`, `jsproxy=n,b`, `WINE_DISABLE_VULKAN_OPWR`, `WINE_ENABLE_TIMEOUT_FIX`, `KRSDKExternal.exe=d`, `SteamGameId=3513350`, Steam Shim policy) when launching through `XXMI Launcher.exe` so anti-cheat and compatibility fixes remain active.
- **NRMM Wayland Compatibility & Process Hygiene:** Forced `GDK_BACKEND=x11` when `DISPLAY` is available so NRMM's System Tray unhide and `Alt+W` hotkey work on Wayland desktops, added single-instance socket detection to prevent duplicate spawns, and reaped child processes to avoid `<defunct>` zombies.
- **Graphics API Dropdown Re-Entrancy:** Fixed a GPUI entity re-entrancy panic when selecting an option from the **Graphics API** dropdown.

## [0.12.0] - 2026-12-15

### Added
- **Unified Desktop & Gamepad Navigation:** Replaced separate Classic Desktop navigation with the unified gamepad/keyboard navigation system across both interface modes.
- **2-Axis Classic Home Navigation:** Use `↑`/`↓` to switch games in the sidebar and `←`/`→` to navigate between **Settings**, **Check Update**, and **Play** actions.
- **Toggleable Navigation Guide Bar:** Added a bottom keyboard/gamepad prompt bar visible in both Classic Desktop and Gamepad Mode, toggleable under **Settings → General & UI**.
- **Settings → About & Support:** Added an **About & Support** tab displaying the horizontal Dolphin Launcher logo, author, GitHub repository, website, Dolphin Proton links, and direct **Bug Report** & **Game Request** GitHub issue buttons.
- **Top-Bar Website Icon:** Added a quick website link icon (`https://dolphinlauncher.vercel.app/`) to the top bar.
- **Automatic Session Log & Cache Cleanup:** Automatically trims `game-session-*.log` to the last 64 KiB on game exit and launcher startup, removes orphan/legacy logs older than 7 days, and prunes stale `media/_previews/` files (> 7 days or > 30 files).

### Changed
- **Redesigned First-Run Setup Screen:** Added a 3D game-wall background, Hero brand header, cleaner obsidian setup card with inline subtitle, and removed the redundant Dolphin Proton row.
- **Auto-Save Game Settings:** Removed manual **Save Settings** buttons in **Launch** and **Appearance** tabs so changes apply immediately.
- **Wuthering Waves Quality Priority:** Moved **Graphics Quality** to the top of the **Launch** tab for Wuthering Waves.
- **Executable Path Moved to Manage Tab:** Moved **Game Executable Path (.exe)** into the **Manage** tab and polished the **Launch** options card with `-dx11 -windowed -noborder` placeholder hints.
- **2-Column Appearance Artwork Cards:** Arranged Icon & Background pickers into a cleaner 2-column card layout.
- **Unified Full-Page Scroll in Gamepad Detail View:** Scrolling down now scrolls the entire game detail header and settings panel together for more viewing room.

### Fixed
- **Inline Prefix Delete Confirmation:** Moved the per-game prefix delete confirmation directly beneath the selected game card instead of at the bottom of the page.
- **Desktop, Library & Settings Focus Rings:** Fixed missing keyboard focus rings across Classic Desktop, Library, and Settings views, plus Escape handling when editing Library search.
- **Game Settings Modal Navigation:** Fixed double-focus on the **Launch** tab and broken arrow-key navigation inside **Game Settings**.
- **Manage Tab Executable & Browse Focus:** Preserved `PathInput` focus targets so **Game Executable Path** and **Browse** are no longer skipped when navigating downward.
- **Uninstall Tab Navigation:** Wrapped full **Uninstall** toggle cards with focus rings so keyboard/gamepad navigation starts from the top toggle instead of jumping to **Confirm Uninstall**.
- **Modal Auto-Scroll & Guide Bar Clearance:** Enabled automatic scrolling to follow focused elements inside **Game Settings** and positioned popup modals above the Navigation Guide Bar.

## [0.11.0] - 2026-12-15

### Added
- **In-app release changelog history:** Added an always-visible Release Changelog card in **Settings → Dolphin Proton** and **Settings → Launcher Updates** showing the last 5 GitHub Releases in an expandable accordion with formatted notes, a 15-minute local disk cache (refreshed immediately on **Check Update**), and direct links to each GitHub Release page.
- **Per-game prefix size display:** Added individual data size badges next to each game under **Settings → Prefix Management** (`PER-GAME PREFIX DATA`), summing each game's Wine AppData and non-symlink overlay files.

### Changed
- **Interface Mode card selector:** Replaced the `Gamepad Mode UI` toggle in **Settings → General & UI** with two icon cards (**Classic Mode** and **Gamepad Mode**) supporting mouse click as well as keyboard/gamepad Left/Right navigation.
- **Disabled `Stable` update channel:** Marked the `Stable` channel as `Stable · Coming Soon` and disabled switching to it until the first stable release is ready.

### Fixed
- **Shared prefix size accuracy:** Updated **Prefix Management** to measure only the active Wine prefix (`pfx/`) instead of including the adjacent `shadercache/` directory.

## [0.10.0] - 2026-12-14

### Added
- **Aniimo (Global) support:** Added Aniimo as a built-in catalog game with official icon, hero artwork, language metadata, official links, direct launch via Dolphin Proton, and Wine prefix AppData cleanup paths.
- **Native Aniimo download, update, and repair:** Added FunPlus CDN support with live version checks, primary/backup mirror failover, resumable HTTP Range downloads, MD5 verification, and built-in pure-Rust `.7z` extraction (no external `7z` CLI required) that preserves in-game downloaded assets during updates and repairs.
- **Existing Aniimo install import:** Added automatic executable discovery, version/marker detection, and helper-executable filtering when importing an existing Aniimo installation.

### Fixed
- **Free disk space detection on secondary drives:** Mapped each game's Wine overlay prefix `G:` drive directly to its install directory so games installed on secondary HDD/SSD partitions report the target partition's available space instead of the Linux root (`/`) filesystem.

## [0.9.0] - 2026-12-14

### Added
- **Silver Palace (Global) support:** Added Silver Palace as a built-in catalog game with official icon, hero artwork, language metadata, official links, and Wine prefix AppData cleanup paths.
- **Native Silver Palace download, update, and repair:** Added Elementa CDN support with live version checks, multi-mirror failover, integrity verification, and local `Version.txt` tracking.
- **Direct launch without the official launcher:** Added a lightweight embedded Win32 launch bridge that starts Silver Palace directly via Dolphin Proton without downloading or running the official Qt launcher.
- **Existing Silver Palace install import:** Added automatic game-root detection, version detection, and helper-executable filtering when importing an existing installation.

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

[Unreleased]: https://github.com/budicuy/dolphin-launcher/compare/v0.16.0...HEAD
[0.16.0]: https://github.com/budicuy/dolphin-launcher/compare/v0.15.2...v0.16.0
[0.15.2]: https://github.com/budicuy/dolphin-launcher/compare/v0.15.1...v0.15.2
[0.15.1]: https://github.com/budicuy/dolphin-launcher/compare/v0.15.0...v0.15.1
[0.15.0]: https://github.com/budicuy/dolphin-launcher/compare/v0.14.0...v0.15.0
[0.14.0]: https://github.com/budicuy/dolphin-launcher/compare/v0.13.0...v0.14.0
[0.13.0]: https://github.com/budicuy/dolphin-launcher/compare/v0.12.0...v0.13.0
[0.12.0]: https://github.com/budicuy/dolphin-launcher/compare/v0.11.0...v0.12.0
[0.11.0]: https://github.com/budicuy/dolphin-launcher/compare/v0.10.0...v0.11.0
[0.10.0]: https://github.com/budicuy/dolphin-launcher/compare/v0.9.0...v0.10.0
[0.9.0]: https://github.com/budicuy/dolphin-launcher/compare/v0.8.0...v0.9.0
[0.8.0]: https://github.com/budicuy/dolphin-launcher/compare/v0.7.0...v0.8.0
[0.7.0]: https://github.com/budicuy/dolphin-launcher/compare/v0.6.0...v0.7.0
[0.6.0]: https://github.com/budicuy/dolphin-launcher/compare/v0.5.0...v0.6.0
[0.5.0]: https://github.com/budicuy/dolphin-launcher/compare/v0.4.0...v0.5.0
[0.4.0]: https://github.com/budicuy/dolphin-launcher/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/budicuy/dolphin-launcher/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/budicuy/dolphin-launcher/compare/v0.1.7...v0.2.0
[0.1.7]: https://github.com/budicuy/dolphin-launcher/compare/v0.1.6...v0.1.7
[0.1.6]: https://github.com/budicuy/dolphin-launcher/compare/v0.1.5...v0.1.6
[0.1.5]: https://github.com/budicuy/dolphin-launcher/compare/v0.1.4...v0.1.5
[0.1.4]: https://github.com/budicuy/dolphin-launcher/compare/v0.1.3...v0.1.4
[0.1.3]: https://github.com/budicuy/dolphin-launcher/compare/v0.1.2...v0.1.3
[0.1.2]: https://github.com/budicuy/dolphin-launcher/compare/v0.1.1...v0.1.2
[0.1.1]: https://github.com/budicuy/dolphin-launcher/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/budicuy/dolphin-launcher/releases/tag/v0.1.0
