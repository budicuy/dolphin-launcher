# Changelog

All notable changes to Dolphin Launcher are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- Official Global game support (built-in manifests, catalog entries, embedded icons, Wine prefix AppData cleanup paths, and preset avatars) for Honkai Impact 3rd (`hi3`), Punishing: Gray Raven (`pgr`), Arknights: Endfield (`endfield`), and Neverness to Everness (`nte`).
- `gryphline` CDN provider in `crates/game-cdn` with tolerant string/integer sizing in `get_latest`, `batch_proxy` background resolution with static fallback, and split-zip release planning.
- `perfectworld` CDN provider and `PatcherXML0` (`AES-128-CBC` + PKCS7 + zlib) decoder in `crates/game-cdn`, supporting 3-hop `config.xml` `ResConfig.branchName` redirects, `ResList.bin` parsing (`<Res>`, `<Package><Pak><Entry>`, and `<BaseVersion>`), multi-CDN fallback, and `Referer` headers.
- Streaming `SplitZipArchive` worker (`split_zip_worker` with `MultiVolumeReader`) in `crates/game-downloader` to extract multi-part `.zip.001..NNN` archives without concatenating them on disk, rejecting symlink and path-traversal ZIP entries.
- Custom HTTP header forwarding and HTTP `Range` byte-slice (`source_offset`) support in `direct_file_worker` for Perfect World `PatcherPak` entries, with automatic mirror failover when a server ignores `Range` and replies with `200 OK`.
- Backward-compatible `file_sizes` tracking in `.dolphin-manifest.json` and automatic NTE `HTGame.exe` launch argument injection (`/Game/LoginAndCreate/Map/Updater/Updater_P`, `-SAVEWINPOS=1`) that preserves user flags and skips non-`HTGame.exe` overrides such as `NTEGlobalGame.exe`.
- Dedicated `crates/local-game` (`dolphin-local-game`) workspace crate handling local `.exe` game validation, title/slug derivation, Steam Store and optional SteamGridDB API v2 artwork search, content-hashed custom artwork storage (1:1 256x256 PNG icon cropping with `.ico` support and background fallback `library_hero.jpg` -> `page_bg_raw.jpg` -> `header.jpg`), and Library filtering.
- Library page (`LibraryView`) with real-time search, `All` / `Installed` / `Local` / `Catalog` filters, visual game cards, and automatic fallback to the Library view when no games are installed.
- `Add Local Game` modal supporting `.exe`-only import (deriving the install directory from the executable parent folder), debounced title autocomplete with thumbnail previews, and independent Search, Import File, and Clear controls for icons and backgrounds.
- `Appearance` tab in Desktop `GameSettingsModal` to rename games and customize or reset icons and backgrounds at any time, plus an optional `SteamGridDB API Key` field in Global Settings (`IslandSettingsPanel`).
- Gamepad Mode carousel and detail view display support for local games with their custom icons and backgrounds (keeping `GamepadDetailTab` at 6 tabs).

### Changed

- Consolidated `crates/cdn-sophon` and `crates/cdn-kuro` into a single `crates/game-cdn` (`dolphin-game-cdn`) crate exposing an 8-function provider dispatch interface, removing scattered `ManifestProviderKind` matches from `backend-linux`, `media-cache`, and `game-import`.
- Generalized `kuro_worker` into `direct_file_worker` shared across `wuwa`, `pgr`, and `nte`.
- Deduplicated Sophon asset entries across minimal components (such as HI3 `game` + `asb`) and replaced hardcoded 4-game catalog loops in backend tests and state with dynamic manifest iteration.
- Converted the left `Sidebar` into a Quick Dock showing only installed and local games, with pinned `Library` (top) and `+` (`Add Local Game`, bottom) buttons.
- Extended `render_game_icon_with_grayscale` to render both embedded asset paths and absolute filesystem icon paths, and enabled the `ico` feature on the workspace `image` crate.
- Automatically migrated per-game shader cache directories when renaming `display_name` while the launcher is idle.

### Fixed

- Removed the hardcoded Wuthering Waves app token fallback (`50004_...`) in the Kuro media resolver so other Kuro titles require their own manifest `branch` token.
- Normalized leading slashes in Kuro `indexFile.json` destination paths before relative-path safety validation while continuing to reject traversal segments.
- Cleaned up temporary `.dolphin-splitzip/` staging directories when cancelling split-zip downloads via `PersistedDownloadState.temp_dirs`.
- Blocked `delete_game_files` on uninstall for `is_local_game` entries so removing a local game only removes the launcher entry and cached custom artwork instead of deleting a shared parent directory.
- Prevented catalog `MediaCacheUpdated` events and `prune_stale_files` from overwriting or deleting per-install custom artwork overrides, and rotated content-hashed filenames (`custom_icon_<sha8>.png`, `custom_background_<sha8>.*`) to bust GPU/LRU image caches on update.
- Preserved paused download progress on launcher exit via `QueueCoordinator::pause_all_for_shutdown` instead of cancelling active jobs in `LinuxBackend::drop`, cleaned up orphan `0.0.0` installs without `.state.json` or active queue jobs during startup, and prevented duplicate catalog cards (`<id>-1`) when restarting a download.
- Serialized download workers behind a single-permit `execution_gate` semaphore with cancellation-aware wait handling, made `enqueue` and `Prioritize` transitions atomic (including cold-paused jobs via `resume_job_with_preempt`), preserved omitted jobs during stale `Reorder` payloads, guarded `IslandDownloadsPanel` against rapid queue-button spam, and added `game_id` fallback queue matching in `crates/home-stage` so active downloads no longer show a stale `Download` button.
- Unified cancelled fresh-install cleanup (`cleanup_cancelled_install` and `cancel_queue_job`) across running, paused, queued, cold-paused, execution-gate, and `GameAction::Cancel` paths, and treated `0.0.0` installs as not installed in Gamepad Mode and Library filters so cancelled downloads return to grayscale cards.
- Handled `GameAction::Download` in `HomeOverlaysView::execute_primary_action` so clicking `Download` always opens `DownloadGameModal` instead of bypassing directory selection and starting immediately.
- Rendered live queue CTA states (`Queued`, `Pause`, `Resume`) and hid `Import` in Gamepad Mode detail view (`detail_morph.rs`, `gamepad_mode/mod.rs`) and Desktop Mode hint/trigger helpers (`home_overlays.rs`) for queued, downloading, or paused fresh installs (`0.0.0`) instead of falling back to hardcoded `Install` / `Download` buttons.

### Removed

- Separate `crates/cdn-sophon` (`dolphin-cdn-sophon`) and `crates/cdn-kuro` (`dolphin-cdn-kuro`) workspace crates (superseded by `crates/game-cdn`).
