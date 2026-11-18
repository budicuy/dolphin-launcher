# HyperX Gaming Launcher

Launcher game desktop native untuk Linux yang dibangun dengan Rust dan [GPUI](https://www.gpui.rs/). Aplikasi ini mengelola instalasi game, pengunduhan dan pembaruan file, kompatibilitas Wine/Proton, Steam Linux Runtime, serta pengaturan peluncuran per game dalam satu antarmuka terakselerasi GPU.

## Fitur Utama

- **Pure Video Background Stage:** Latar belakang layar utama menampilkan video looping resmi per game melalui sidecar decoder `ffmpeg`. Perpindahan antar game di sidebar menahan frame video sebelumnya hingga frame pertama video baru siap didekode, sehingga transisi *crossfade* berjalan langsung antar video tanpa kilatan gambar statis. Video untuk seluruh game di katalog otomatis diunduh dan disimpan di cache disk oleh `MediaCacheService`.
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

### Struktur Workspace (7 Crate)

| Crate | Path | Tanggung Jawab |
| --- | --- | --- |
| `hyperx-domain` | `shared/domain` | Model domain bersama: kartu instalasi, katalog, antrean download, runner, preset, pengaturan, dan state machine tombol |
| `hyperx-backend-api` | `backend/api` | Trait async `LauncherBackend` dan kontrak stream `BackendEvent` |
| `hyperx-backend-linux` | `backend/linux` | Implementasi backend Linux native: `fast_startup`, downloader Sophon/Kuro, katalog & installer Proton, prefix manager, peluncur UMU, cache media, dan store atomik |
| `hyperx-backend-mock` | `backend/mock` | Backend mock in-memory untuk pengujian UI dengan 5 preset skenario (`populated`, `empty`, `downloading`, `runner`, `limited`) |
| `hyperx-ui-kit` | `frontend/ui_kit` | Sistem desain `DesignTokens` (`RootPalette`, warna, skala, radius, tipografi, animasi) dan komponen UI dasar |
| `hyperx-ui-shell` | `frontend/ui_shell` | Layer tampilan GPUI, `BackgroundStage`, `HomeOverlaysView`, `NotificationIsland`, modal, dan state store reaktif |
| `hyperx-launcher` | `frontend/app` | Entrypoint binary, parser CLI, registrasi font tertanam, dan hidrasi store startup |

### Menjalankan Mode Development

Gunakan skrip `./dev.sh` atau `cargo run`:

```bash
# Mode mock UI (default memakai fitur dev-mock dan preset populated)
./dev.sh
./dev.sh --mock-preset downloading

# Auto-rebuild dan restart saat file berubah
./dev.sh watch
./dev.sh watch --real

# Jalankan dengan backend Linux nyata tanpa mock
./dev.sh --real
cargo run -p hyperx-launcher

# Reset state launcher (Proton, Steam RT, prefix, cache, config) ke Setup Screen tanpa menghapus folder game
./dev.sh --fresh --real
```

### Opsi CLI

```text
hyperx-launcher [OPTIONS]

OPTIONS:
    --real                  Gunakan backend Linux native (default)
    --install <ID>          Fokus pada kartu instalasi tertentu saat startup
    --mock-preset <NAME>    Pilih preset skenario mock (butuh fitur dev-mock):
                            populated | empty | downloading | runner | limited
    -h, --help              Tampilkan bantuan dan keluar
```

### Pengujian & Audit Kode

```bash
cargo clippy --workspace --all-targets --all-features -- -D warnings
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
