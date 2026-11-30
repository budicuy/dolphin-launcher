# Changelog

All notable changes to Dolphin Launcher are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added
- Neverness to Everness (`nte`) background launcher bridge: syncs the official `NTEGlobal` login runtime into `$XDG_DATA_HOME/dolphin-launcher/runtime/nte-launcher/NTEGlobal/` during install, update, and verify/repair jobs (preserving `UserData/`), links `Client` read-only via symlink, and launches `NTEGlobalGame.exe /launcher /directly /autoplay` while tracking `HTGame.exe` for session lifecycle and Wine prefix cleanup.

### Changed
- Neverness to Everness (`nte`) background artwork now resolves the latest 1920x1080 official key art (`bg_0.png`) from the Perfect World launcher manifest, with `.zip` image extraction support in `crates/media-cache`.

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
