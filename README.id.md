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
  <a href="https://hits.sh/github.com/budicuy/dolphin-launcher/"><img src="https://hits.sh/github.com/budicuy/dolphin-launcher.svg?label=views&color=0e75b6" alt="Jumlah Kunjungan Repo" /></a>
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

Di luar daftar di atas, kamu bisa menambahkan game Windows lain melalui fitur **Add Local Game** (eksperimental: menggunakan **Local Game Runtime** terpisah dengan dukungan GE-Proton, Proton-CachyOS, DW-Proton, Proton-Wineland, dan Steam Linux Runtime).

## Laporan Bug & Permintaan Game

Menemukan bug atau ingin mengusulkan game baru? Buka issue langsung di GitHub:

- [Laporkan Bug](https://github.com/budicuy/dolphin-launcher/issues/new?template=bug_report.yml)
- [Usulkan Game Baru](https://github.com/budicuy/dolphin-launcher/issues/new?template=game_request.yml)

## Build dari Source & Pengembangan

Kamu memerlukan toolchain Rust terbaru (Edition 2024) beserta pustaka pengembangan Wayland/X11 dan Vulkan yang dibutuhkan GPUI di Linux.

Perintah `cargo` umum dari direktori utama repositori:

```sh
cargo run                                            # Jalankan dalam mode pengembangan
cargo test --workspace                               # Jalankan seluruh test workspace
cargo clippy --workspace --all-targets -- -D warnings # Jalankan Clippy dengan -D warnings
cargo build --workspace                              # Build profil debug
cargo build --workspace --release                    # Build profil release
```

## Penyangkalan

Dolphin Launcher adalah proyek komunitas tidak resmi dan tidak berafiliasi dengan, didukung oleh, atau disponsori oleh penerbit maupun pengembang game mana pun. Seluruh nama game, logo, dan artwork merupakan milik pemiliknya masing-masing. Menjalankan game melalui launcher atau compatibility layer pihak ketiga menjadi risiko pengguna sendiri — silakan periksa Ketentuan Layanan masing-masing game terkait anti-cheat dan alat tidak resmi.

## Kredit & Lisensi

Dolphin Launcher dibangun menggunakan [gpui-ce](https://crates.io/crates/gpui-ce) (Apache-2.0), [tokio](https://tokio.rs/) (MIT), [reqwest](https://github.com/seanmonstar/reqwest) (MIT/Apache-2.0), [sevenz-rust2](https://crates.io/crates/sevenz-rust2) (Apache-2.0), [Lucide Icons](https://github.com/lucide-icons/lucide) (ISC), [Inter](https://github.com/rsms/inter) (SIL OFL 1.1), dan [JetBrains Mono](https://github.com/JetBrains/JetBrainsMono) (SIL OFL 1.1).

Lihat [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) untuk catatan dependensi tambahan. Dirilis di bawah [MIT License](LICENSE).
