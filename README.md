<p align="center">
  <img src="assets/logo/logo-horizontal.png" alt="Dolphin Launcher" width="340" />
</p>

<p align="center">
  <strong>🇺🇸 English</strong> · <a href="README.id.md">🇮🇩 Bahasa Indonesia</a> · <a href="README.zh-CN.md">🇨🇳 简体中文</a>
</p>

<p align="center">
  <a href="https://github.com/budicuy/dolphin-launcher/releases"><img src="https://img.shields.io/github/v/release/budicuy/dolphin-launcher?include_prereleases&label=release&color=f33ce9" alt="Latest Release" /></a>
  <a href="https://dolphinlauncher.vercel.app"><img src="https://img.shields.io/badge/website-dolphinlauncher.vercel.app-7c3aed" alt="Website" /></a>
  <a href="https://github.com/budicuy/dolphin-proton"><img src="https://img.shields.io/badge/runtime-Dolphin%20Proton-2563eb?logo=github" alt="Dolphin Proton" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/budicuy/dolphin-launcher?color=22c55e" alt="MIT License" /></a>
</p>

# Dolphin Launcher

Dolphin Launcher is a native desktop game launcher for Linux written in Rust and [GPUI](https://www.gpui.rs/). It lets you download, update, repair, and run Windows PC games directly through Dolphin Launcher without installing each game's official launcher.

| Classic Mode | Gamepad Mode |
| :---: | :---: |
| ![Classic Mode](.github/assets/classic-mode.webp) | ![Gamepad Mode](.github/assets/gamepad-mode.webp) |

## Installation

### System Requirements

- 64-bit Linux distribution with `glibc >= 2.35` (Ubuntu 22.04+, Debian 12+, Fedora 39+, Arch Linux, openSUSE Tumbleweed, SteamOS 3.6+)
- Wayland or X11 desktop session

### Quick Install

Run the command below to install the latest release (currently only the `beta` channel is available; `stable` is coming soon):

```sh
curl -fsSL https://dolphinlauncher.vercel.app/install.sh | sh -s -- --channel beta
```

If you prefer a manual install, grab the `Dolphin-Launcher-x86_64-*.tar.gz` archive from [GitHub Releases](https://github.com/budicuy/dolphin-launcher/releases).

### Uninstall

```sh
dolphin-launcher --uninstall
```

## Supported Games

Dolphin Launcher includes 14 built-in games with native download, update, repair, and existing-install import support:

- Genshin Impact
- Honkai: Star Rail
- Zenless Zone Zero
- Honkai Impact 3rd
- Wuthering Waves
- Punishing: Gray Raven
- Arknights: Endfield
- Neverness to Everness
- Silver Palace
- Aniimo
- Petit Planet
- Arknights
- Stella Sora
- Girls' Frontline 2: Exilium

You can also add other Windows games manually via **Add Local Game** (experimental: some games may not run because Dolphin Proton trims many components outside the supported titles).

## Bug Reports & Game Requests

Found a bug or want to suggest a game? Open an issue directly on GitHub:

- [Report a Bug](https://github.com/budicuy/dolphin-launcher/issues/new?template=bug_report.yml)
- [Request a Game](https://github.com/budicuy/dolphin-launcher/issues/new?template=game_request.yml)

## Build from Source & Development

You need a current Rust toolchain (Edition 2024) along with the Wayland/X11 and Vulkan development libraries required by GPUI on Linux.

For hot-reload development (`make dev` and `make fresh`), install `watchexec` first:

```sh
cargo install watchexec-cli
```

Available `Makefile` targets from the repository root:

```sh
make dev               # Run with auto-restart when files change
make fresh             # Reset launcher XDG/runtime state (game folders stay untouched), then run dev
make test              # Run all workspace tests
make clippy            # Run Clippy with -D warnings
make build             # Build debug binaries
make build-production  # Build release binaries (--release)
```

## Credits & License

Dolphin Launcher is built with [gpui-ce](https://crates.io/crates/gpui-ce), [tokio](https://tokio.rs/), [reqwest](https://github.com/seanmonstar/reqwest), [sevenz-rust2](https://crates.io/crates/sevenz-rust2), [Lucide Icons](https://github.com/lucide-icons/lucide) (ISC), [Inter](https://github.com/rsms/inter) (SIL OFL 1.1), and [JetBrains Mono](https://github.com/JetBrains/JetBrainsMono) (SIL OFL 1.1).

Released under the [MIT License](LICENSE).
