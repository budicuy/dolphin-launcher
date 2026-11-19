# HyperX Gaming Launcher

Launcher game desktop native untuk Linux yang dibangun dengan Rust dan [GPUI](https://www.gpui.rs/). Aplikasi ini mengelola instalasi game, pengunduhan dan pembaruan file, kompatibilitas Wine/Proton, Steam Linux Runtime, serta pengaturan peluncuran per game dalam satu antarmuka terakselerasi GPU.

## Fitur Utama

- **Manajemen Pustaka & Katalog Game:** Mendukung instalasi langsung maupun impor folder game yang sudah ada untuk *Genshin Impact*, *Honkai: Star Rail*, *Zenless Zone Zero*, dan *Wuthering Waves*, lengkap dengan *Available Games Drawer*, urutan kartu sidebar yang bisa diatur ulang, serta pelacakan ukuran instalasi dan versi terbaru.
- **Streaming Game Downloader & Delta Update:** Mendukung protokol HoYoverse Sophon (chunking + verifikasi MD5 streaming) dan Kuro CDN (HTTP Range resume). Pengunduhan menggunakan file staging `.hxpart` atomik, penjadwal worker adil (`FairWorkerPool`), pembatas kecepatan global (`SharedRateLimiter`), pause/resume persisten meski aplikasi ditutup, serta pengelolaan paket audio/kualitas opsional per game.
- **Manajemen Runner, Steam Runtime & Wine Prefix:** Mengunduh dan memverifikasi runner Proton (`Proton-GE`, `Proton-CachyOS`, `DW-Proton`, `UMU-Proton`) beserta `Steam Linux Runtime 3.0 / 4.0`, mendukung prefix terisolasi per game maupun *shared prefix*, dan meluncurkan game melalui `umu-run` dengan pelacakan proses anak.
- **Pengaturan Game 7 Tab:** Popup pengaturan per instalasi mencakup tab `General`, `Launch` (argumen, environment variables, preset), `XXMI Mods`, `FPS Unlock`, `Compatibility` (MangoHud, GameMode, Gamescope), `Manage` (cek update, verifikasi file, paket opsional, buka folder), dan `Uninstall` (hapus terkonfirmasi dengan opsi hapus file game/prefix).
- **Dynamic Island HUD:** Pill interaktif di bagian atas untuk foto profil (preset atau impor gambar), jam 12-jam & tanggal, indikator progres download game/runner, notifikasi toast + riwayat log yang dapat disalin, serta panel terpadu untuk Downloads, Runners, dan Settings.
- **Fast Startup & Cache TTL:** `StartupSyncCache` menyimpan timestamp sinkronisasi (`startup-cache-state.json`) dengan TTL 6 jam untuk manifest, katalog runner, dan versi game, serta 24 jam untuk video yang sudah ada di disk. Ukuran folder instalasi yang sudah tercatat tidak di-scan ulang saat startup berikutnya, dan sinkronisasi latar belakang ditunda sesaat agar jendela utama tampil seketika.

## Tech Stack

- **Bahasa & Toolchain:** Rust (Edition 2024)
- **UI & Rendering:** `gpui-ce` & `gpui_ce_platform` (Wayland / X11, wgpu)
- **Async Runtime & Concurrency:** `tokio` (multi-threaded runtime), `async-channel`
- **Networking & TLS:** `reqwest` dengan `rustls-tls`, `gzip`, `stream`, `json`
- **Media & Video:** `ffmpeg` (sidecar decoder untuk video background), `image` (PNG, JPEG, WebP)
- **Serialisasi & Arsip:** `serde`, `serde_json`, `tar`, `flate2`, `xz2`, `zstd`
- **Integritas & Utilitas Sistem:** `sha2`, `md-5`, `hex`, `libc` (`statvfs`), `walkdir`, `shell-words`, `chrono`, `rust-embed`

## Prasyarat Sistem

- Rust toolchain dengan dukungan Edition 2024 (`rustc` & `cargo` terbaru)
- Library development Wayland / X11 serta Vulkan/OpenGL yang dibutuhkan oleh GPUI di Linux
- `ffmpeg` terpasang di `PATH` (untuk pemutaran video background)
- `umu-run` (opsional saat build, dibutuhkan untuk menjalankan game via Proton/UMU)

## Cara Clone & Install (Production)

1. **Clone repositori:**

   ```bash
   git clone https://github.com/budicuy/hyperx-launcher.git
   cd hyperx-launcher
   ```

2. **Build binary production:**

   ```bash
   cargo build --release -p hyperx-launcher
   ```

   Profil `[profile.release]` menggunakan `opt-level = 3`, `lto = "fat"`, `panic = "abort"`, `strip = true`, dan `codegen-units = 1`, serta mengecualikan aset development (`dev_bg/*`) dari binary.

3. **Jalankan atau install secara lokal:**

   ```bash
   # Jalankan langsung dari hasil build
   ./target/release/hyperx-launcher

   # Atau salin ke ~/.local/bin agar bisa dipanggil dari mana saja
   install -Dm755 target/release/hyperx-launcher ~/.local/bin/hyperx-launcher
   hyperx-launcher
   ```

## Development

Bagian ini ditujukan untuk pengembangan lokal, debugging UI, dan kontribusi kode.

### Menjalankan Mode Development

Gunakan perintah Cargo secara langsung. Pada build debug, `hyperx-launcher` otomatis menjalankan supervisor *hot reload* berbasis `notify` yang memantau perubahan file sumber/aset (`frontend/`, `backend/`, `shared/`, `assets/`, dan `Cargo.toml`) lalu me-rebuild dan me-restart aplikasi secara otomatis:

```bash
# Jalankan dengan backend Linux nyata sekaligus hot reload debug
cargo run

# Fokus pada kartu instalasi tertentu saat startup
cargo run -- --install wuwa

# Reset state launcher (Proton, Steam RT, prefix, cache, config) ke Setup Screen
# tanpa menghapus folder game, lalu aktifkan hot reload (alias dari `cargo run -- --fresh`)
cargo fresh

# Jalankan sekali tanpa supervisor hot reload (mis. saat debugging langsung atau via IDE)
cargo run -- --no-watch
cargo fresh --no-watch
```

> **Catatan:** Alias `cargo fresh` sudah menyertakan `-- --fresh` (dikonfigurasi di `.cargo/config.toml`), sehingga argumen tambahan dapat langsung ditulis setelah `cargo fresh` (mis. `cargo fresh --help` atau `cargo fresh --install wuwa`). Build `--release` tidak menyertakan supervisor *hot reload*.

### Opsi CLI

```text
hyperx-launcher [OPTIONS]

OPTIONS:
    --install <ID>          Fokus pada kartu instalasi tertentu saat startup
    --fresh                 Reset state runtime XDG/UMU launcher sebelum startup
    --no-watch              Nonaktifkan mode file-watcher hot reload pada build debug
    -h, --help              Tampilkan bantuan dan keluar
```

### Pengujian & Audit Kode

```bash
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## Credits & Open Source Libraries

HyperX Gaming Launcher dibangun di atas berbagai pustaka dan aset open source berikut:

- **UI & Grafis:** [gpui-ce / gpui_ce_platform](https://crates.io/crates/gpui-ce), [rust-embed](https://github.com/pyros2097/rust-embed), [image](https://github.com/image-rs/image)
- **Async & Jaringan:** [tokio](https://tokio.rs/), [async-channel](https://github.com/smol-rs/async-channel), [reqwest](https://github.com/seanmonstar/reqwest), [rustls](https://github.com/rustls/rustls)
- **Data, Arsip & Kriptografi:** [serde & serde_json](https://serde.rs/), [tar](https://github.com/alexcrichton/tar-rs), [flate2](https://github.com/rust-lang/flate2-rs), [xz2](https://github.com/alexcrichton/xz2-rs), [zstd](https://github.com/gyscos/zstd-rs), [sha2](https://github.com/RustCrypto/hashes), [md-5](https://github.com/RustCrypto/hashes), [hex](https://github.com/KokaKiwi/rust-hex)
- **Utilitas Sistem & Waktu:** [libc](https://github.com/rust-lang/libc), [walkdir](https://github.com/BurntSushi/walkdir), [shell-words](https://github.com/tmiasko/shell-words), [chrono](https://github.com/chronotope/chrono), [rand](https://github.com/rust-random/rand), [tempfile](https://github.com/Stebalien/tempfile)
- **Ikon & Tipografi:** [Lucide Icons](https://github.com/lucide-icons/lucide) (ISC License), [Inter](https://github.com/rsms/inter) (SIL OFL 1.1), [JetBrains Mono](https://github.com/JetBrains/JetBrainsMono) (SIL OFL 1.1)

## Lisensi

Proyek ini dilisensikan di bawah [MIT License](LICENSE).
