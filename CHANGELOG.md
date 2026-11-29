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

### Changed

- Consolidated `crates/cdn-sophon` and `crates/cdn-kuro` into a single `crates/game-cdn` (`dolphin-game-cdn`) crate exposing an 8-function provider dispatch interface, removing scattered `ManifestProviderKind` matches from `backend-linux`, `media-cache`, and `game-import`.
- Generalized `kuro_worker` into `direct_file_worker` shared across `wuwa`, `pgr`, and `nte`.
- Deduplicated Sophon asset entries across minimal components (such as HI3 `game` + `asb`) and replaced hardcoded 4-game catalog loops in backend tests and state with dynamic manifest iteration.

### Fixed

- Removed the hardcoded Wuthering Waves app token fallback (`50004_...`) in the Kuro media resolver so other Kuro titles require their own manifest `branch` token.
- Normalized leading slashes in Kuro `indexFile.json` destination paths before relative-path safety validation while continuing to reject traversal segments.
- Cleaned up temporary `.dolphin-splitzip/` staging directories when cancelling split-zip downloads via `PersistedDownloadState.temp_dirs`.

### Removed

- Separate `crates/cdn-sophon` (`dolphin-cdn-sophon`) and `crates/cdn-kuro` (`dolphin-cdn-kuro`) workspace crates (superseded by `crates/game-cdn`).
