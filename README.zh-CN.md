<p align="center">
  <img src="assets/logo/logo-horizontal.png" alt="Dolphin Launcher" width="340" />
</p>

<p align="center">
  <a href="README.md">🇺🇸 English</a> · <a href="README.id.md">🇮🇩 Bahasa Indonesia</a> · <strong>🇨🇳 简体中文</strong>
</p>

<p align="center">
  <a href="https://github.com/budicuy/dolphin-launcher/releases"><img src="https://img.shields.io/github/v/release/budicuy/dolphin-launcher?include_prereleases&label=release&color=f33ce9" alt="最新版本" /></a>
  <a href="https://dolphinlauncher.vercel.app"><img src="https://img.shields.io/badge/website-dolphinlauncher.vercel.app-7c3aed" alt="项目官网" /></a>
  <a href="https://github.com/budicuy/dolphin-proton"><img src="https://img.shields.io/badge/runtime-Dolphin%20Proton-2563eb?logo=github" alt="Dolphin Proton" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/budicuy/dolphin-launcher?color=22c55e" alt="MIT 许可证" /></a>
</p>

# Dolphin Launcher

Dolphin Launcher 是一款用 Rust 和 [GPUI](https://www.gpui.rs/) 编写的 Linux 原生桌面游戏启动器。你可以直接在 Dolphin Launcher 中下载、更新、修复和运行受支持的 Windows 游戏，无需为每款游戏单独安装官方启动器。

| 经典模式 | 手柄模式 |
| :---: | :---: |
| ![经典模式](.github/assets/classic-mode.webp) | ![手柄模式](.github/assets/gamepad-mode.webp) |

## 安装

### 系统要求

- 64 位 Linux 发行版，`glibc >= 2.35`，例如 Ubuntu 22.04+、Debian 12+、Fedora 39+、Arch Linux、openSUSE Tumbleweed 或 SteamOS 3.6+。
- Wayland 或 X11 桌面环境。

### 快速安装

运行以下命令安装最新测试版。目前仅开放 `beta` 渠道，后续将提供 `stable` 稳定版渠道。

```sh
curl -fsSL https://dolphinlauncher.vercel.app/install.sh | sh -s -- --channel beta
```

如需手动安装，可前往 [GitHub Releases](https://github.com/budicuy/dolphin-launcher/releases) 下载 `Dolphin-Launcher-x86_64-*.tar.gz` 压缩包。

### 切换到简体中文

在支持简体中文的版本中，打开 **Settings → General & UI → Language**（设置 → 常规与界面 → 语言），选择 **简体中文**。切换后立即生效，无需重启启动器。

### 卸载

```sh
dolphin-launcher --uninstall
```

## 支持的游戏

Dolphin Launcher 内置 14 款游戏，支持直接下载、更新、修复和导入已有安装。下表列出了对应的游戏库名称，方便查找。

| 游戏 | 游戏库中的名称 |
| --- | --- |
| 原神 | Genshin Impact |
| 崩坏：星穹铁道 | Honkai: Star Rail |
| 绝区零 | Zenless Zone Zero |
| 崩坏3 | Honkai Impact 3rd |
| 鸣潮 | Wuthering Waves |
| 战双帕弥什 | Punishing: Gray Raven |
| 明日方舟：终末地 | Arknights: Endfield |
| 异环 | Neverness to Everness |
| 白银之城 | Silver Palace |
| 伊莫 | Aniimo |
| 星布谷地 | Petit Planet |
| 明日方舟 | Arknights |
| 星塔旅人 | Stella Sora |
| 少女前线2：追放 | Girls' Frontline 2: Exilium |

你还可以通过 **添加本地游戏**（Add Local Game）手动添加其他 Windows 游戏。这项功能仍处于实验阶段。Dolphin Proton 精简了许多内置游戏用不到的组件，因此部分游戏可能无法运行。

## 问题反馈与游戏支持申请

如果遇到问题，或希望启动器支持更多游戏，可以在 GitHub 上选择相应的表单。

- [报告问题](https://github.com/budicuy/dolphin-launcher/issues/new?template=bug_report.yml)
- [申请支持新游戏](https://github.com/budicuy/dolphin-launcher/issues/new?template=game_request.yml)

## 从源码构建与开发

请安装支持 Rust 2024 版的工具链，以及 GPUI 在 Linux 上所需的 Wayland、X11 和 Vulkan 开发库。

如果希望修改文件后自动重启启动器，请先安装 `watchexec`，供 `make dev` 和 `make fresh` 使用。

```sh
cargo install watchexec-cli
```

在仓库根目录中可以运行以下 `Makefile` 命令。

```sh
make dev               # 启动开发模式，文件变化时自动重启
make fresh             # 清除启动器配置和运行环境后启动开发模式
make test              # 运行工作区的全部测试
make clippy            # 运行 Clippy，将警告视为错误
make build             # 构建调试版
make build-production  # 构建发布版（--release）
```

> **注意**　`make fresh` 会保留游戏安装目录，但会删除启动器配置、缓存、下载状态、Wine / Proton 前缀和部分运行环境。请先备份前缀中的本地存档等重要数据。

## 致谢与许可

Dolphin Launcher 使用了 [gpui-ce](https://crates.io/crates/gpui-ce)、[Tokio](https://tokio.rs/)、[reqwest](https://github.com/seanmonstar/reqwest)、[sevenz-rust2](https://crates.io/crates/sevenz-rust2)、[Lucide Icons](https://github.com/lucide-icons/lucide)（ISC 许可证）、[Inter](https://github.com/rsms/inter) 和 [JetBrains Mono](https://github.com/JetBrains/JetBrainsMono)（两款字体均采用 SIL OFL 1.1 许可证）。

本项目采用 [MIT 许可证](LICENSE)。
