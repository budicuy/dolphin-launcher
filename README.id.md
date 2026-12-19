<p align="center">
  <img src="assets/logo/logo-horizontal.png" alt="Dolphin Launcher" width="340" />
</p>

<p align="center">
  <a href="README.md">🇺🇸 English</a> · <strong>🇮🇩 Bahasa Indonesia</strong> · <a href="README.zh-CN.md">🇨🇳 简体中文</a>
</p>

<p align="center">
  <a href="https://github.com/budicuy/dolphin-launcher/releases"><img src="https://img.shields.io/github/v/release/budicuy/dolphin-launcher?include_prereleases&label=release&color=f33ce9" alt="Rilis Terbaru" /></a>
  <a href="https://dolphinlauncher.vercel.app"><img src="https://img.shields.io/badge/website-dolphinlauncher.vercel.app-7c3aed" alt="Website" /></a>
  <a href="https://github.com/budicuy/dolphin-proton"><img src="https://img.shields.io/badge/runtime-Dolphin%20Proton-2563eb?logo=github" alt="Dolphin Proton" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/budicuy/dolphin-launcher?color=22c55e" alt="Lisensi MIT" /></a>
</p>

# Dolphin Launcher

Dolphin Launcher adalah launcher game desktop native untuk Linux yang ditulis dengan Rust dan [GPUI](https://www.gpui.rs/). Kamu bisa mengunduh, memperbarui, memperbaiki, dan menjalankan game PC Windows langsung lewat Dolphin Launcher tanpa harus memasang launcher resmi masing-masing game.

| Classic Mode | Gamepad Mode |
| :---: | :---: |
| ![Classic Mode](.github/assets/classic-mode.webp) | ![Gamepad Mode](.github/assets/gamepad-mode.webp) |

## Pemasangan

### Syarat Sistem

- Distro Linux 64-bit dengan `glibc >= 2.35` (Ubuntu 22.04+, Debian 12+, Fedora 39+, Arch Linux, openSUSE Tumbleweed, SteamOS 3.6+)
- Sesi desktop Wayland atau X11

### Pasang Cepat

Jalankan perintah berikut untuk memasang rilis terbaru (saat ini hanya tersedia kanal `beta`, kanal `stable` menyusul):

```sh
curl -fsSL https://dolphinlauncher.vercel.app/install.sh | sh -s -- --channel beta
```

Kalau lebih suka memasang manual, unduh arsip `Dolphin-Launcher-x86_64-*.tar.gz` dari halaman [GitHub Releases](https://github.com/budicuy/dolphin-launcher/releases).

### Menghapus Pemasangan

```sh
dolphin-launcher --uninstall
```

## Game yang Didukung

Dolphin Launcher mendukung 14 game bawaan untuk unduh, update, repair, maupun impor dari instalasi yang sudah ada:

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

Di luar daftar di atas, kamu bisa menambahkan game Windows lain melalui fitur **Add Local Game** (eksperimental: beberapa game mungkin tidak berjalan karena banyak fitur di Dolphin Proton yang dipangkas di luar game yang didukung).

## Laporan Bug & Permintaan Game

Menemukan bug atau ingin mengusulkan game baru? Buka issue langsung di GitHub:

- [Laporkan Bug](https://github.com/budicuy/dolphin-launcher/issues/new?template=bug_report.yml)
- [Usulkan Game Baru](https://github.com/budicuy/dolphin-launcher/issues/new?template=game_request.yml)

## Build dari Source & Pengembangan

Kamu memerlukan toolchain Rust terbaru (Edition 2024) beserta pustaka pengembangan Wayland/X11 dan Vulkan yang dibutuhkan GPUI di Linux.

Untuk menjalankan mode hot-reload (`make dev` dan `make fresh`), pasang `watchexec` terlebih dahulu:

```sh
cargo install watchexec-cli
```

Perintah `Makefile` dari direktori utama repositori:

```sh
make dev               # Jalankan dengan auto-restart saat file berubah
make fresh             # Reset state XDG/runtime launcher (folder game aman), lalu jalankan dev
make test              # Jalankan seluruh test workspace
make clippy            # Jalankan Clippy dengan -D warnings
make build             # Build profil debug
make build-production  # Build profil release (--release)
```

## Kredit & Lisensi

Dolphin Launcher dibangun menggunakan [gpui-ce](https://crates.io/crates/gpui-ce), [tokio](https://tokio.rs/), [reqwest](https://github.com/seanmonstar/reqwest), [sevenz-rust2](https://crates.io/crates/sevenz-rust2), [Lucide Icons](https://github.com/lucide-icons/lucide) (ISC), [Inter](https://github.com/rsms/inter) (SIL OFL 1.1), dan [JetBrains Mono](https://github.com/JetBrains/JetBrainsMono) (SIL OFL 1.1).

Dirilis di bawah [MIT License](LICENSE).
