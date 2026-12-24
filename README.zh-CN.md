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
  <a href="https://hits.sh/github.com/budicuy/dolphin-launcher/"><img src="https://hits.sh/github.com/budicuy/dolphin-launcher.svg?label=views&color=0e75b6" alt="仓库访问量" /></a>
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

你还可以通过 **添加本地游戏**（Add Local Game）手动添加其他 Windows 游戏（实验阶段：使用独立的 **Local Game Runtime**，支持 GE-Proton、Proton-CachyOS、DW-Proton、Proton-Wineland 以及 Steam Linux Runtime）。

## 问题反馈与游戏支持申请

如果遇到问题，或希望启动器支持更多游戏，可以在 GitHub 上选择相应的表单。

- [报告问题](https://github.com/budicuy/dolphin-launcher/issues/new?template=bug_report.yml)
- [申请支持新游戏](https://github.com/budicuy/dolphin-launcher/issues/new?template=game_request.yml)

## 从源码构建与开发

请安装支持 Rust 2024 版的工具链，以及 GPUI 在 Linux 上所需的 Wayland、X11 和 Vulkan 开发库。

在仓库根目录中常用的 `cargo` 命令：

```sh
cargo run                                            # 启动开发模式
cargo test --workspace                               # 运行工作区的全部测试
cargo clippy --workspace --all-targets -- -D warnings # 运行 Clippy，将警告视为错误
cargo build --workspace                              # 构建调试版
cargo build --workspace --release                    # 构建发布版
```

## 免责声明

Dolphin Launcher 是非官方社区项目，与任何游戏发行商或开发者均无关联、未获其认可或赞助。所有游戏名称、徽标和美术素材均归其各自权利人所有。通过第三方启动器或兼容层运行游戏风险自负，请自行查看各游戏关于反作弊与非官方工具的服务条款。

## 致谢与许可

Dolphin Launcher 使用了 [gpui-ce](https://crates.io/crates/gpui-ce)（Apache-2.0）、[Tokio](https://tokio.rs/)（MIT）、[reqwest](https://github.com/seanmonstar/reqwest)（MIT/Apache-2.0）、[sevenz-rust2](https://crates.io/crates/sevenz-rust2)（Apache-2.0）、[Lucide Icons](https://github.com/lucide-icons/lucide)（ISC 许可证）、[Inter](https://github.com/rsms/inter) 和 [JetBrains Mono](https://github.com/JetBrains/JetBrainsMono)（两款字体均采用 SIL OFL 1.1 许可证）。

更多第三方依赖说明见 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)。本项目采用 [MIT 许可证](LICENSE)。
