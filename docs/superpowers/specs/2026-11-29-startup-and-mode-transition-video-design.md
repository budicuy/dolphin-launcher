# Desain: Video Startup & Transisi Mode UI (Pure Rust di GPUI)

**Tanggal:** 2026-11-29  
**Proyek:** `dolphin-launcher` (Dolpin Launcher)  
**Status:** Draft (Menunggu Persetujuan Desain)

---

## 1. Tujuan & Alasan (*Intent & Why*)

Menghadirkan pengalaman pembukaan (*boot*) dan perpindahan mode UI (`Classic Mode ↔ Gamepad Mode`) kelas konsol (ala PlayStation 5 / Steam Deck Big Picture) di dalam `dolphin-launcher`, memakai 2 video 1080p 60fps hasil `motlab` yang sudah final:
- **Video Startup (`4.50s`, 1080p 60fps):** [dolpin-startup-1080p60.mp4](file:///home/budicuy/Dokumen/PROJEK/dolpin-startup-video/out/dolpin-startup-1080p60.mp4)
- **Video Transisi Mode UI (`1.65s`, 1080p 60fps, universal dua arah):** [dolpin-transition-1080p60.mp4](file:///home/budicuy/Dokumen/PROJEK/dolpin-transition-enter-gamepad/out/dolpin-transition-1080p60.mp4)

---

## 2. Target, Batasan, & Anti-Target

### Goals
1. **Video Startup default ON, bisa dinonaktifkan di Settings:**
   - Menambahkan preferensi global `startup_video_enabled: bool` (default `true`, backward-compatible dengan file konfigurasi lama).
   - Toggle `"Startup Video"` tersedia dan tersinkronisasi di **Classic Settings Panel** maupun **Gamepad Settings Panel**.
   - Saat aplikasi dibuka pertama kali (*cold launch*), window **langsung memutar video startup tanpa blur di awal**; begitu video selesai, layar menampilkan **blur singkat yang meluruh (*blur-out*)** untuk membuka UI utama.
2. **Video Transisi Mode UI selalu aktif:**
   - Tidak ada toggle untuk mematikan transisi mode UI.
   - Setiap perpindahan `Classic Mode ↔ Gamepad Mode` (masuk maupun keluar) menjalankan urutan: **blur-in singkat di atas UI lama → tukar UI di balik layar hitam + putar video transisi 1.65s → blur-out singkat membuka UI baru**.
3. **100% Pure Rust, mulus 1080p 60fps, nol dependency runtime eksternal:**
   - Tidak bergantung pada `ffmpeg` saat runtime dan tidak memakai C/FFI (`libavcodec`/`gstreamer`) yang rawan pecah saat Arch Linux rolling update.
   - Frame video di-decode dengan SIMD pure Rust (`zune-jpeg`) dan audio diputar sinkron lewat `rodio` yang sudah ada di workspace.

### Non-Goals
- Pemutar video umum untuk file `.mp4` sembarang dari user.
- Opsi ganti file video kustom lewat Settings UI.
- Decode hardware zero-copy Vulkan/VA-API (tidak didukung publik oleh `gpui-ce 0.3.0`).
- Toggle untuk mematikan video transisi mode UI.

### Anti-Goals (Kegagalan Meskipun Secara Teknis Jalan)
- *Frame drop* / patah-patah di bawah 60fps atau audio PS5 tidak sinkron dengan animasi.
- Bocor memori VRAM (`RenderImage` tidak di-`window.drop_image()` setelah frame lewat) atau RAM menetap tinggi setelah video selesai.
- Memasang `.opacity()` pada node `backdrop_blur` (dilarang di `gpui-ce 0.3.0` karena memicu offscreen snapshot mahal tiap frame — harus menganimasikan `backdrop_blur(radius * p)` + `.bg(color.opacity(p))`).
- UI mode baru berkedip (*flash*) sebelum blur-in selesai menutup UI mode lama.
- Video startup terputar ulang setiap kali user selesai main game dan launcher muncul kembali dari System Tray.
- Memecahkan 440+ test headless GPUI yang sudah ada karena startup video memblokir UI saat `cargo test`.

---

## 3. Pendekatan yang Dipertimbangkan (*Approaches*)

1. **Opsi A — Subprocess `ffmpeg` streaming BGRA8 → GPUI `RenderImage` + `rodio`:**
   - *Trade-off:* Ringan di compile & ukuran file kecil (`7.4 MB`), tapi membutuhkan binary `ffmpeg` terpasang di sistem saat runtime. Ditolak karena pengguna memilih solusi **pure Rust**.
2. **Opsi B — C-Bindings (`gstreamer-rs` / `ffmpeg-next`):**
   - *Trade-off:* Menambah puluhan dependency C berat, rawan gagal compile / pecah `.so` ABI pada rolling release Arch Linux (`libavcodec 63`), dan tetap harus copy BGRA8 ke CPU untuk GPUI. Ditolak.
3. **Opsi Pure-Rust 1 — `symphonia` + `rusty_h264-decoder` + `yuv`:**
   - *Trade-off:* Pure Rust & langsung baca `.mp4` H.264, tetapi perlu pembuktian performa decode 1080p60 real-time serta kecocokan fitur High Profile. Tidak dipilih.
4. **Opsi Pure-Rust 2 — `rav1d-safe` (AV1):**
   - *Trade-off:* Lisensi `AGPL-3.0-only` bentrok dengan lisensi `MIT` workspace `dolphin-launcher`. Ditolak.
5. **Opsi Pure-Rust 3 (DIPILIH PENGGUNA) — Bundle `.dlvid` (MJPEG `zune-jpeg` SIMD → BGRA8 + Audio PCM terkompresi `zstd` → `rodio`):**
   - **Alasan dipilih:** `zune-jpeg 0.5.15`, `zstd 0.13`, dan `rodio 0.20.1` **sudah ada di `Cargo.lock`/workspace** (hampir nol penambahan waktu compile & 100% lisensi MIT/Apache/BSD). `zune-jpeg` men-decode JPEG 1080p langsung ke `ColorSpace::BGRA` dengan AVX2/SSE SIMD pada kecepatan **200–400+ fps** (anti *frame drop*), format indeks frame memberi *random-access* `O(1)` untuk sinkronisasi jam audio sempurna, dan karena ~80% area video gelap obsidian, ukuran aset tetap sangat wajar (~12–16 MB total di-embed via `rust-embed` dengan latensi start 0 ms).

---

## 4. Arsitektur & Detail Desain

### 4.1 Format Aset Pure-Rust `.dlvid` & Skrip Pengemasan
Dua aset terkompilasi disimpan di `assets/videos/` (otomatis ter-embed lewat `DolphinAssets` / `rust-embed`):
- `assets/videos/startup.dlvid` (270 frame, 1920×1080, 60fps, 4.50s, 48kHz stereo)
- `assets/videos/mode_transition.dlvid` (99 frame, 1920×1080, 60fps, 1.65s, 48kHz stereo)

**Layout biner `.dlvid` (Little-Endian, versi 1):**
1. Header (36 byte):
   - `magic: [u8; 8]` = `b"DLVID001"`
   - `width: u32`, `height: u32`
   - `fps_num: u32` (`60`), `fps_den: u32` (`1`)
   - `frame_count: u32`
   - `audio_sample_rate: u32` (`48000`)
   - `audio_channels: u16` (`2`), `flags: u16` (`0`)
   - `audio_zstd_offset: u32`, `audio_zstd_len: u32`
2. Tabel indeks frame (`frame_count × 8 byte`): array `(offset: u32, len: u32)` absolut dari byte ke-0 file.
3. Payload audio: `zstd`-compressed `i16` LE interleaved stereo PCM (lossless, ~400 KB untuk startup & ~150 KB untuk transisi, decode < 1 ms).
4. Payload video: rangkaian frame JPEG baseline 4:2:0/4:4:4 (dikemas satu kali saat *authoring* menggunakan `scripts/pack_dlvid.py` + `ffmpeg -q:v 3`, bukan saat runtime!).

*Keputusan builder yang sudah ditentukan:* `scripts/pack_dlvid.py` disertakan di repo agar kalau di masa depan video diganti, pengemasan ulang cukup 1 perintah.

### 4.2 Crate Baru: `crates/video-player` (`dolphin-video-player`)
Crate headless murni (tanpa dependency `gpui`) sehingga mudah diuji unit secara penuh dan cepat:
- **Parser & Validator (`DlvidArchive<'a>`):** zero-copy slice parsing dengan pemeriksaan *bounds* ketat (anti-overflow, anti-OOB, error typed `VideoError`).
- **Frame Decoder (`decode_frame_bgra`):** menggunakan `zune-jpeg` (`DecoderOptions::new_fast().jpeg_set_out_colorspace(ColorSpace::BGRA)`) sehingga output langsung BGRA8 (`width × height × 4` byte) tanpa loop swap R↔B!
- **Audio Decoder (`decode_audio_f32`):** `zstd::decode_all` → konversi `i16` ke `f32` (`sample / 32768.0`) untuk `rodio::buffer::SamplesBuffer`.
- **Worker Pre-Fetch Ring Buffer (`VideoDecodeWorker`):**
  - Saat playback dimulai, 1 background thread (`std::thread`) mendecode audio + antrean kecil **4 frame di muka** (*bounded channel* / slot, ~32 MB puncak RAM).
  - Menerima `current_elapsed` dari *master clock* (`Instant::now()` disinkronkan saat audio mulai diputar) sehingga bila render sempat telat, worker langsung lompat ke indeks frame `floor(elapsed * fps)` — **audio dan video tidak pernah meleset (*drift*)**.
  - Saat playback selesai atau di-skip, worker berhenti dan seluruh buffer dibebaskan (~0 MB RAM saat `Idle`).
- **Audio Playback (`VideoAudioPlayer`):** memakai `rodio::OutputStream` + `Sink` (dengan `stop()` bersih saat skip/selesai), menghormati `ui_sound_effects` (senyap jika `ui_sound_effects == false`, tanpa error jika tidak ada audio device).
- **Pure State Machine (`VideoTransitionController`):**
  Mengelola seluruh fase overlay secara deterministik (menerima `elapsed: Duration` agar 100% bisa dites tanpa timer nyata):
  - **Alur Startup (`Startup`):**
    1. `PlayingVideo` (`0.00s → 4.50s`): Video penuh layar tanpa blur sebelumnya.
    2. `BlurOut` (`320ms`): UI utama sudah dirender di bawah; overlay menganimasikan `backdrop_blur(24px * (1.0 - ease_out(p)))` + `.bg(obsidian.opacity(1.0 - ease_out(p)))`.
    3. `Idle`.
  - **Alur Transisi Mode UI (`ModeSwitch { target_gamepad_mode }`):**
    1. `BlurIn` (`220ms`): UI mode **lama** tetap tampil di bawah sambil overlay menganimasikan `backdrop_blur(24px * ease_in_out(p))` + `.bg(obsidian.opacity(ease_in_out(p)))` hingga hitam pekat; di latar belakang `VideoDecodeWorker` sudah *warm-up* frame 0..3 & audio sehingga nol jeda saat video mulai.
    2. **Titik Tukar (`BlurIn → PlayingVideo`):** Controller mengembalikan sinyal satu kali `SwapUiMode(target_gamepad_mode)` — `RootShell` menukar `displayed_gamepad_mode` di balik layar hitam pekat, lalu memulai video `1.65s` + audio serentak.
    3. `PlayingVideo` (`0.00s → 1.65s`).
    4. `BlurOut` (`280ms`): UI mode **baru** tampil di bawah sambil blur & tirai obsidian meluruh mulus `1.0 → 0.0`.
    5. `Idle`.

### 4.3 Integrasi `RootShell` & Manajemen VRAM GPUI (`ui/src/root_shell/`)
- **Layer Tertinggi (`VideoOverlayLayer`):** Dirender paling atas di `RootShell::render` (di atas Classic UI, GamepadShell, Dynamic Island, modal, dan dialog) saat state != `Idle`.
- **Pemisahan `displayed_gamepad_mode`:**
  - `RootShell` menyimpan `displayed_gamepad_mode: bool` (terpisah dari `session.global_settings.gamepad_mode_ui`).
  - Saat user mengubah `gamepad_mode_ui` (baik dari Classic Settings maupun Gamepad Settings), `RootShell` tidak langsung menukar pohon UI; ia memicu `ModeSwitch { target_gamepad_mode }` sehingga UI lama tetap utuh selama `BlurIn (220ms)` lalu bertukar persis di puncak hitam.
  - Jika user menekan toggle lagi saat `ModeSwitch` masih berjalan, target terbaru di-coalesce secara aman tanpa tumpang tindih dua video sekaligus.
  - **Catatan `cfg!(test)`:** Dalam unit/integration test GPUI existing, `RootShell` melewati auto-play startup dan melakukan swap `displayed_gamepad_mode` secara sinkron (kecuali diaktifkan eksplisit via konstruktor/hook test) sehingga 440+ test existing tidak terganggu, sementara jalur overlay tetap punya test khusus sendiri.
- **Pembersihan VRAM Tanpa Bocor:** Setiap kali frame baru `Arc<gpui::RenderImage>` menggantikan frame sebelumnya, frame lama masuk `retired_frames: Vec<Arc<RenderImage>>` dan dipanggil `window.drop_image(frame)` di awal `render()` (pola teruji dari `BackgroundStage`). Semua sisa frame dibuang total saat masuk `Idle`.
- **Rendering Video & Blur:**
  - Frame digambar via `img(ImageSource::Render(frame)).size_full().object_fit(ObjectFit::Cover)` di atas latar `#000000` (anti-letterbox patah untuk rasio layar non-16:9).
  - Node `backdrop_blur` **tidak pernah diberi `.opacity()`** — hanya `this.backdrop_blur(px(24.0 * p)).bg(obsidian.opacity(p))`.
- **Input Gating & Skip:**
  - Selama overlay aktif (`BlurIn`, `PlayingVideo`, `BlurOut`), overlay menangkap seluruh klik mouse, keyboard, dan `GamepadCommand` agar tidak tembus ke UI di belakangnya.
  - Khusus fase `Startup -> PlayingVideo`, input skip (`Escape`, `Space`, `Enter`, klik kiri, atau `GamepadCommand::Confirm` / `Back`) langsung melompat mulus ke fase `BlurOut` dan menghentikan audio startup dengan bersih. Transisi mode `1.65s` tidak di-skip agar pertukaran UI selalu tuntas bersih.

### 4.4 Pengaturan `startup_video_enabled` & Persisten
Mengikuti rantai standar setting global yang sudah ada:
1. `crates/domain/src/settings.rs`: tambah `pub startup_video_enabled: bool` (default `true`) di `GlobalSettings` & `Option<bool>` di `GlobalSettingsPatch`.
2. `crates/storage/src/store.rs`: tambah `#[serde(default = "default_true")] pub startup_video_enabled: bool` + mapping dua arah.
3. `crates/backend-linux/src/ops/runner_prefix_ops.rs`: terapkan patch ke state & simpan ke disk.
4. `crates/launcher-settings/src/lib.rs`: tambah ke `SettingsSyncDiff`, `compute_settings_sync_diff`, `startup_video_enabled()`, `set_startup_video_enabled(bool)`.
5. **Classic Settings Panel (`ui/src/dynamic_island/panels/settings_panel/`):** tambah baris toggle **"Startup Video"** (*"Play intro animation when launching"*) di samping *"Gamepad Mode UI"* & *"UI Sound Effects"*, termasuk target fokus keyboard/gamepad.
6. **Gamepad Settings Panel (`ui/src/gamepad_mode/settings_panel.rs`):** tambah baris toggle **"Startup Video"** pada kategori *Interface & Audio* di samping *"Gamepad Mode UI"* & *"UI Sound Effects"*.

### 4.5 Deteksi *Cold Launch* vs *System Tray Reopen* (`crates/system-tray`)
- Tambah `pub const ENV_TRAY_REOPEN: &str = "DOLPHIN_TRAY_REOPEN"` dan helper `pub fn is_tray_reopen() -> bool` di `crates/system-tray/src/lib.rs`.
- Di loop supervisor `run_tray_supervisor()`, spawn UI pertama kali tidak menyetel `DOLPHIN_TRAY_REOPEN`; setiap respawn setelah `EXIT_HIDE_TO_TRAY` menyetel `DOLPHIN_TRAY_REOPEN=1`.
- `RootShell` hanya memicu video startup jika: `startup_video_enabled == true` AND `setup_completed == true` AND `!is_tray_reopen()` AND `!cfg!(test)`.

---

## 5. Keputusan yang Diambil oleh Agent (*Agent Calls*)

Hal-hal berikut tidak dispesifikasikan eksplisit sehingga diputuskan dengan default paling masuk akal (pengguna bebas mengubahnya sebelum disetujui):
1. **Hanya *cold launch*:** Video startup hanya diputar saat aplikasi pertama kali dibuka — tidak diputar ulang saat launcher muncul kembali dari System Tray setelah selesai main game, dan tidak menghalangi first-time Setup Wizard (`setup_completed == false`).
2. **Startup boleh di-skip:** Saat video startup berjalan, klik / `Esc` / `Space` / `Enter` / tombol `A` atau `B` gamepad langsung melompat halus ke `BlurOut (320ms)`. Video transisi mode `1.65s` tidak bisa di-skip.
3. **Audio video mengikuti `UI Sound Effects`:** Jika user mematikan *UI Sound Effects* di Settings, audio video startup & transisi ikut senyap (visual tetap jalan).
4. **Durasi blur:** Startup blur-out `320ms`; Mode switch blur-in `220ms` + blur-out `280ms` (`max_blur = 24px`).

---

## 6. Ruang untuk Builder (*Left to the Builder*)
- Penamaan detail internal struct/helper di dalam `crates/video-player` dan `ui/src/root_shell/video_overlay.rs`.
- Penyesuaian `qscale` (`-q:v 3` atau `4`) pada `scripts/pack_dlvid.py` agar ukuran total kedua `.dlvid` optimal di ~10–15 MB tanpa artefak banding pada gradien obsidian.
- Mekanisme timer 60fps di GPUI (`cx.spawn_in(window, ...)` / `window.request_animation_frame()` / `background_executor().timer(16ms)`) untuk memicu repaint mulus selama overlay aktif lalu berhenti total (`0%` CPU) saat `Idle`.
