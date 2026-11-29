# Desain Arsitektur: Background Image-Only (Opsi A Sinematik PS5) & Pembersihan Total Kode Warisan Video

**Tanggal:** 2026-11-28  
**Repositori:** `/home/budicuy/Dokumen/PROJEK/dolphin-launcher` (`main`)  
**Status:** Draft — Menunggu Builder Check & Persetujuan Pengguna (`<HARD-GATE>`)

---

## 1. Tujuan & Latar Belakang (*Intent & Why*)

Pipeline background video (baik sidecar `ffmpeg` maupun decoder pure-Rust) menambah kompleksitas tinggi, ketergantungan codec/container, konsumsi CPU/RAM/VRAM saat idle, dan potensi *stutter* atau jeda GOP. Sementara itu, keempat game utama di launcher (**Genshin Impact**, **Honkai: Star Rail**, **Zenless Zone Zero**, dan **Wuthering Waves**) sudah menyediakan artwork statis `.webp` resolusi tinggi langsung dari CDN resmi masing-masing.

Perombakan ini bertujuan:
1. Mengganti seluruh background launcher menjadi **100% gambar statis** (instan, tajam, **0% CPU saat idle**, nol subprocess/codec video).
2. Menjaga rasa premium ala konsol (**Opsi A — Sinematik PS5**) melalui animasi GPU 60 FPS yang hanya berjalan singkat saat transisi ganti game (`520ms`) dan saat membuka/menutup Detail Game (`480ms`).
3. **Menghapus bersih seluruh kode, crate, skrip, aset, dan kontrak data warisan video** di seluruh workspace agar tidak menyisakan *dead code* maupun penamaan yang menyesatkan.

---

## 2. Goals, Non-Goals, & Anti-Goals

### Goals
- Seluruh 4 game (dan game baru di masa depan) mengunduh & menyimpan satu file artwork statis resmi (`background_image.<ext>`) ke `<cache_dir>/media/<game_id>/`.
- Menghapus total `crates/video-decoder`, `assets/bin/ffmpeg-linux-x86_64.zst`, `scripts/build-minimal-ffmpeg.sh`, `scripts/build_minimal_ffmpeg.sh`, entri FFmpeg di `assets/ATTRIBUTION.md`, `ui/src/home_stage/video_surface.rs`, serta `Command::new("ffmpeg")` di `ui/src/gamepad_mode/poster_cache.rs`.
- Menyatukan seluruh field media di `domain`, `cdn-*`, `game-manifest`, `media-cache`, `app-state`, `backend-linux`, `storage`, dan `ui` menjadi satu sumber kebenaran gambar (`background_image_path` / `image_url`).
- Membersihkan otomatis file video lama (`background_video.mp4`, `background_video.webm`, `poster_thumb.jpg`) di `<cache_dir>/media/<game_id>/` saat media sync berjalan.
- Menerapkan animasi **Opsi A (Sinematik PS5)**:
  - **Pindah game (Home — `520ms ease_out_quint`):** crossfade halus gambar baru di atas gambar lama + *zoom-settle* tipis (`104% → 100%`).
  - **Buka/tutup Detail Game (`480ms ease_out_quint`):** *focus dim* halus pada Layer 0 (`BackgroundStage`) + Hero Banner artwork *parallax zoom-out* (`108% → 100%`) yang berbalik mulus saat collapse.
- Menjaga **0% CPU saat idle** (nol animasi berulang tanpa henti / infinite repeat).

### Non-Goals
- Tidak menambahkan dukungan custom wallpaper lokal dari user (cukup artwork resmi CDN / manifest; jika suatu saat dibutuhkan bisa ditambah terpisah).
- Tidak mengubah layout UI Gamepad Mode, Desktop Mode, Overview Tab, Downloads Sheet, Settings Drawer, maupun audio SFX PS5.
- Tidak menghapus fitur Game Focus yang lain (pause 1-detik clock ticks & pause download queue saat game berjalan tetap dipertahankan!).

### Anti-Goals (Kegagalan Meski Secara Teknis Jalan)
- Masih tersisa simbol/file/komentar dead code `ffmpeg`, `video_decoder`, `FfmpegKillHandle`, `background_video_path`, `should_pause_background_video`, atau `video_surface` di source code.
- Muncul *flash* ke latar belakang kosong/gelap saat pindah game atau saat membuka/menutup Detail Game.
- Animasi background berjalan terus-menerus saat idle atau memicu redraw saat tidak ada transisi.
- File `media.json` atau `config.json` lama milik user menyebabkan error deserialisasi saat startup pertama setelah upgrade.
- Ada literal warna/ukuran mentah (`hsla(`, `rgb(`, `rgba(`, `px(`) di luar `components/src/tokens.rs`.

---

## 3. Batasan Teknis (*Constraints*)

1. **Design System Tokens:** Semua warna, radius, spacing, dan durasi animasi baru wajib melalui `DesignTokens` di `components/src/tokens.rs` (zero raw `hsla(`, `rgb(`, `rgba(`, atau standalone `px(` di `ui/src/`).
2. **GPUI-CE 0.3.0 Native Animation:** GPUI tidak menyediakan CSS `transform: scale()`. Oleh karena itu, efek *zoom-settle* (`104% → 100%`) dan Hero Banner *parallax zoom-out* (`108% → 100%`) diimplementasikan secara native menggunakan kontainer `overflow_hidden()` + child `img(...).object_fit(ObjectFit::Cover)` yang `inset` negatifnya (atau `left`/`top`/`w`/`h` relatif) dianimasikan menuju `0` dengan `with_animation(..., ease_out_quint())` — 100% GPU-accelerated, 60 FPS, dan berhenti otomatis setelah durasi selesai.
3. **Backward Compatibility Disk:** `MediaCacheMetadata` di `media.json` dan struct deserialisasi manifest (`RawManifestMedia`) tidak boleh memakai `#[serde(deny_unknown_fields)]` agar field lama (`video_url`, `video_file`, `media.video`) dari file cache lama di disk tetap terlewati mulus tanpa error.
4. **Manajemen VRAM GPUI:** Setiap `CachedImageHandle` (`Arc<RenderImage>`) yang sudah pernah di-upload ke `WgpuAtlas` dan keluar dari `BackgroundStage` (karena tergeser LRU atau selesai crossfade) wajib didaftarkan untuk `window.drop_image(...)` pada render berikutnya agar tidak membocorkan VRAM.
5. **Dependensi Workspace:** `libc`, `sha2`, dan `zstd` tetap dipertahankan di root `Cargo.toml` karena masih digunakan crate lain (`backend-linux`, `cdn-sophon`, `game-downloader`, `system-tray`), hanya crate `dolphin-video-decoder` yang dihapus dari workspace.

---

## 4. Pendekatan yang Dipertimbangkan (*Approaches*)

| Pendekatan | Deskripsi | Trade-Off | Keputusan |
|---|---|---|---|
| **Pendekatan 1: Pembersihan Menyeluruh End-to-End** | Hapus total `crates/video-decoder`, aset/skrip `ffmpeg`, `video_surface.rs`, dan rapikan seluruh kontrak data lintas workspace (`domain` → `cdn-*` → `media-cache` → `app-state` → `backend-linux` → `home-stage` → `game-focus` → `ui`) ke satu field gambar `background_image_path`, plus auto-cleanup file video lama di cache disk & animasi Opsi A. | Menyentuh ~35 file lintas crate (sebagian besar rename/hapus field + penyesuaian test), namun menghasilkan **0% dead code** dan penamaan 100% konsisten. | **DIPILIH** — selaras penuh dengan target pengguna untuk membersihkan seluruh kode warisan tanpa sisa. |
| **Pendekatan 2: Hapus Decoder/UI Saja, Biarkan Field Lama di `domain`/`backend`** | Hanya hapus `crates/video-decoder` dan ubah `BackgroundStage` + `media-cache` menjadi image-only, sambil mempertahankan `background_video_path`, `video_url`, dan `should_pause_background_video` sebagai no-op/`None`. | Diff lebih kecil (~12 file), tetapi menyisakan field/API usang yang menyesatkan dan melanggar tujuan pembersihan warisan. | **DITOLAK** |

---

## 5. Desain Detail per Layer

### 5.1 Penghapusan Total Crate, Aset, & Skrip Warisan Video
- Hapus direktori `crates/video-decoder/` dan keluarkan `"crates/video-decoder"` serta `dolphin-video-decoder` dari root `Cargo.toml` dan `ui/Cargo.toml`.
- Hapus `assets/bin/ffmpeg-linux-x86_64.zst` (beserta direktori kosong `assets/bin/`).
- Hapus `scripts/build-minimal-ffmpeg.sh` dan `scripts/build_minimal_ffmpeg.sh`.
- Hapus entri `ffmpeg-linux-x86_64.zst` dari `assets/ATTRIBUTION.md`.
- Hapus `ui/src/home_stage/video_surface.rs` dan seluruh re-export terkait di `ui/src/home_stage/mod.rs`.

### 5.2 Kontrak Data Domain, Manifest, & CDN
Penyatuan ke satu sumber kebenaran gambar:
- **`crates/domain/src/library.rs`:**
  - `GameEntry`: ganti `background_video_path` + `poster_image_path` → `pub background_image_path: Option<String>`.
  - `InstallCard`: ganti `background_video_path` + `poster_image_path` → `pub background_image_path: Option<String>` (update juga `InstallCard::test_stub`).
  - `InstallDetails`: ganti `background_video_path` → `pub background_image_path: Option<String>`.
  - `GameManifestSpec`: hapus `media_video_url`, pertahankan `pub media_image_url: Option<String>`.
  - `MediaAssetInfo`: hapus `video_url`, pertahankan `pub image_url: Option<String>` dan `pub icon_url: Option<String>`.
- **`crates/domain/src/events.rs`:**
  - `BackendEvent::MediaCacheUpdated`: ubah payload menjadi `{ game_id: String, background_image_path: Option<String> }`.
- **`crates/domain/src/settings.rs` & `crates/domain/src/catalog.rs`:**
  - Perbarui komentar doc di `settings.rs` (hapus referensi pause video).
  - Perbarui inisialisasi `GameEntry` di `catalog.rs` (`background_image_path: None`).
- **`manifests/wuwa.json` & `crates/game-manifest/src/lib.rs`:**
  - Hapus `"video"` dari objek `"media"` di `manifests/wuwa.json` (sisakan `"image"`).
  - Di `crates/game-manifest/src/lib.rs`, parsing `media.image` ke `media_image_url` saja (hapus field `video` / `media_video_url`; serde tetap mengabaikan key `"video"` jika ada manifest lama).
- **`crates/cdn-sophon/src/lib.rs`:**
  - `fetch_hoyo_media`: hanya ekstrak `image_url` (`entry.background.url`, dengan fallback ke `entry.theme.url` jika `background` kosong) dan `icon_url` (`entry.icon.url`). Hapus parsing/pengembalian `video_url` dan struct field `video` yang tidak lagi digunakan.
- **`crates/cdn-kuro/src/lib.rs`:**
  - `fetch_kuro_media`: ekstrak `image_url` dari `spec.media_image_url`, atau dari API `KuroBackgroundJson`: prioritaskan `first_frame_image` jika ada, atau `background_file` ketika `background_file_type == Some(1)` (static image). Hapus `video_url`.

### 5.3 Disk Cache, Auto-Cleanup, & State Propagation
- **`crates/media-cache/src/lib.rs`:**
  - `CachedGameMedia`: ringkas menjadi `{ pub image_path: Option<PathBuf> }`.
  - `MediaCacheMetadata`: hanya simpan `image_url: Option<String>` dan `image_file: Option<String>` (tanpa `deny_unknown_fields` sehingga `media.json` lama tetap valid saat dibaca).
  - `read_cached(game_id)`: cari `meta.image_file` yang valid di disk, lalu fallback ke `background_image.{webp,jpg,png}`. Tidak pernah mengembalikan file `.mp4`/`.webm`.
  - `sync_media_staged`:
    1. Ambil `asset_info.image_url` dari `fetch_hoyo_media` / `fetch_kuro_media`.
    2. Jika `image_url` berbeda dari `meta.image_url` atau file `background_image.<ext>` belum ada di disk → download atomik via `.hxpart` → rename → simpan `media.json` → panggil `on_update`.
    3. **Auto-cleanup generik *(keputusan perancang)*:** tambahkan metode disk-only `MediaCacheService::prune_stale_files(&self, game_id: &str)` yang menghapus semua file di dalam `<cache_dir>/media/<game_id>/` **kecuali** `media.json`, file gambar aktif (`meta.image_file` / `background_image.<ext>`), dan file unduhan sementara yang sedang berjalan (`*.hxpart`).
       - Keunggulan pendekatan *allowlist* generik ini: otomatis membersihkan sisa `.mp4`/`.webm`/thumbnail maupun ekstensi gambar versi lama tanpa perlu menulis nama file video warisan di kode sumber, sehingga gerbang audit 0-match tetap bersih 100%.
       - Metode `prune_stale_files` dipanggil baik di akhir `sync_media_staged` **maupun** pada jalur deferred startup di `crates/backend-linux/src/ops/library_ops.rs` ketika `background_image.*` sudah tersedia dalam jendela TTL 24 jam *(keputusan perancang)* — sehingga pengguna yang sudah punya cache gambar tidak perlu menunggu 24 jam agar file video lama di disk langsung terhapus tanpa memicu request CDN tambahan.
    4. `infer_ext`: hanya ekstensi gambar (`png`, `jpg`, `webp`, default `webp`).
- **`crates/storage/src/fast_startup.rs`:**
  - Perbarui nama parameter/komentar `should_sync_media(&self, game_id: &str, has_cached_image: bool, now_s: u64)` (semantik TTL 24 jam tetap sama: jika `background_image.*` belum ada di disk — termasuk kasus upgrade pertama untuk HSR/ZZZ/WuWa yang baru punya video lama! — `has_cached_image == false` sehingga langsung memicu sync download `.webp` resmi di startup pertama!).
- **`crates/app-state/src/dispatcher.rs`, `crates/app-state/src/library.rs`, `crates/backend-linux/src/state.rs`, `crates/backend-linux/src/ops/download_ops.rs`, `crates/backend-linux/src/ops/library_ops.rs`, `crates/storage/src/store.rs`:**
  - Perbarui seluruh mapping & handler `BackendEvent::MediaCacheUpdated` untuk memakai `background_image_path` tunggal secara konsisten.

### 5.4 Penyederhanaan State Machine `home-stage` & `game-focus`
- **`crates/game-focus/src/lib.rs`:**
  - Hapus `should_pause_background_video` (tidak ada lagi video untuk di-pause).
  - Pertahankan `is_game_focus_active`, `should_pause_clock_ticks`, `should_pause_queue_downloads`, dan `GameFocusController`.
- **`crates/home-stage/src/background.rs`:**
  - Refactor total dari `BackgroundVideoState` / `VideoChangeAction` / `PauseChangeAction` menjadi state machine gambar murni yang bersih:
    - `pub const MAX_BACKGROUND_IMAGE_CACHE: usize = 12;`
    - `pub struct BackgroundImageLruCache<V>` (atau tetap `ImageLruCache<V>` dengan kapasitas bounded + eviksi LRU bersih).
    - `pub enum BackgroundChangeAction { NoChange, ApplyCachedImage { image_path: String }, DecodeImage { image_path: String, generation: u64 }, Cleared }`
    - `pub struct BackgroundImageState` (`image_path`, `transition_id`, `generation` — **tanpa `paused`**!).
    - Hapus seluruh `PauseChangeAction`, `set_paused`, dan `poster_only`.

### 5.5 Rendering Layer 0 & Animasi Opsi A (Sinematik PS5)
- **Design Tokens (`components/src/tokens.rs`):**
  - Pastikan token yang dipakai animasi Opsi A tersedia rapi di `DesignTokens`:
    - `t.motion.bg_crossfade()` (`520ms` — sudah ada)
    - `t.motion.card_morph()` (`480ms` — sudah ada)
    - `t.colors.bg_detail_focus_dim` (scrim fokus gelap tipis ~`rgba(4, 6, 12, 0.48)` untuk meredupkan Layer 0 saat Detail Game terbuka) — ditambahkan ke `RootPalette` & `ColorTokens` agar nol literal warna di `ui/src/`.
- **Layer 0: `ui/src/home_stage/background_stage.rs`:**
  - Mengelola:
    - `state: BackgroundImageState`
    - `previous_image: Option<CachedImageHandle>`
    - `active_image: Option<CachedImageHandle>`
    - `image_cache: ImageLruCache<CachedImageHandle>` (cache full-res terdekode untuk pindah game instan!)
    - `uploaded_frames: HashSet<usize>` + `retired_frames: Vec<CachedImageHandle>` (menjamin `window.drop_image` bersih setiap kali handle keluar dari cache/crossfade)
    - `decode_task: Option<Task<()>>` & `crossfade_cleanup_task: Option<Task<()>>`
    - `detail_focus_active: bool` + `detail_focus_gen: u64` (diatur oleh `RootShell` / `GamepadHome` saat Detail Game masuk fase `Expanding`/`Open` vs `Collapsing`/`Home`, agar Layer 0 menganimasikan *focus dim* halus!).
  - **API publik:**
    - `set_background_image(&mut self, image_path: Option<String>, cx: &mut Context<Self>)`
    - `set_detail_focus(&mut self, active: bool, cx: &mut Context<Self>)`
    - `current_image(&self) -> Option<CachedImageHandle>` (mengembalikan `active_image` atau fallback `previous_image`, dipakai `GamepadHome` untuk Hero Banner tanpa decode ulang!)
    - `image_path(&self) -> Option<&str>`, `transition_id(&self) -> u64`, `has_active_image(&self) -> bool`, `has_previous_image(&self) -> bool`, `retired_frames_len(&self) -> usize`.
    - Hapus total `set_paused`, `is_paused`, `FrameSourceFactory`, `set_frame_source_factory`, `active_kill_handle`, `frame_presented`, `present_wake_tx`, `spawn_debounce`, dan seluruh thread reader video!
  - **Alur Decode & Transisi (0 Flash, 0% Idle CPU):**
    1. Saat `set_background_image(Some(path))`:
       - Jika sudah ada di `image_cache`: langsung `previous_image = active_image.take()`, `active_image = Some(cached)`, `transition_id` maju, jadwal cleanup `previous_image` setelah `bg_crossfade() + 40ms`. **Instan 0ms!**
       - Jika belum ada di `image_cache`: tahan `previous_image` tetap tampil utuh (`opacity 1.0`) selama decode async berjalan di `background_executor` (decode via `image::open` + resize cap ke max lebar 1920px jika sumber >1920px seperti WuWa `2048×1216` opsional/tetap jaga aspect ratio, swap RGBA→BGRA → `RenderImage`). Setelah selesai dan `generation` masih cocok: simpan ke `image_cache`, set `active_image`, majukan `transition_id`, dan jadwalkan cleanup `previous_image`.
    2. **Animasi Home Switch (`520ms ease_out_quint`, Opsi A):**
       - Layer bawah: `previous_image` (`opacity 1.0`, statis, hilang otomatis setelah `520ms + 40ms`).
       - Layer atas: `active_image` dengan `with_animation(NamedInteger("bg_crossfade", transition_id), Animation::new(t.motion.bg_crossfade()).with_easing(ease_out_quint()))` yang menganimasikan:
         - `opacity`: `0.0 → 1.0`
         - **Zoom-settle `104% → 100%`:** pembungkus gambar memakai posisi absolut dengan margin negatif/overscan yang menyusut halus dari `-2.0%` di keempat sisi (`inset` relatif / `left`/`right`/`top`/`bottom` `-0.02 * (1.0 - delta)`) menuju `0.0%` (`100%` penuh), di dalam root `overflow_hidden()`.
       - Setelah `520ms`, animasi selesai total → **0% CPU saat idle**.
    3. **Animasi Focus Dim Layer 0 saat Buka/Tutup Detail Game (`480ms ease_out_quint`, Opsi A):**
       - Overlay tipis di atas hero scrim (`bg(t.colors.bg_detail_focus_dim)`) yang menganimasikan `opacity` `0.0 → 1.0` saat `detail_focus_active == true` dan `1.0 → 0.0` saat kembali ke Home, di-trigger hanya saat status `detail_focus_active` berubah (`detail_focus_gen`).
- **Hero Banner Parallax Zoom-Out di `ui/src/gamepad_mode/detail_morph.rs` & `ui/src/gamepad_mode/mod.rs`:**
  - `DetailMorphProps`: ganti `live_hero_frame` → `hero_image: Option<CachedImageHandle>` (diisi dari `BackgroundStage::current_image()` dengan fallback `poster_image`).
  - Saat `phase` adalah `CardMorphPhase::Expanding` atau `CardMorphPhase::Collapsing` (`480ms ease_out_quint`):
    - Tinggi Hero Banner tetap memanjang halus dari `origin.height → hero_target_h` (46% viewport).
    - **Artwork Parallax Zoom-Out (`108% → 100%`):** layer gambar di dalam Hero Banner (`overflow_hidden()`) menganimasikan overscan negatifnya dari `-4%` (dengan bias sedikit ke atas untuk menjaga framing wajah karakter saat melebar) menuju `0%` (`p = delta` saat Expanding, `p = 1.0 - delta` saat Collapsing).
    - Saat fase `CardMorphPhase::Open` (selesai animasi): gambar duduk diam penuh (`inset_0()`, `ObjectFit::Cover`) → **0% CPU saat diam**.
  - Saat `GamepadHome` mengubah `morph_phase` ke `Expanding` atau `Collapsing`, sinkronkan `stage.set_detail_focus(true/false, cx)` agar *focus dim* di Layer 0 bergerak serempak dengan kartu!
- **Card Poster Cache (`ui/src/gamepad_mode/poster_cache.rs`):**
  - Hapus total `std::process::Command`, `extract_video_poster_file`, `is_static_image`, dan parameter `background_video_path`.
  - Ubah signature menjadi `pub fn load_poster_blocking(background_image_path: Option<PathBuf>) -> Option<CachedImageHandle>` yang langsung men-decode & resize (`<= 720px`) file gambar statis via crate `image`.
- **Root Shell (`ui/src/root_shell/mod.rs`):**
  - Ganti seluruh pemanggilan `set_background_video` → `set_background_image`.
  - Hapus seluruh pemanggilan `stage.set_paused(...)` saat `GameFocus` berubah (Game Focus hanya mem-pause clock ticks & download queue).

---

## 6. Hal yang Diserahkan ke Implementer (*What's Left to the Builder*)

- Detail penulisan helper internal untuk konversi `image::DynamicImage` → `CachedImageHandle` (BGRA8 `RenderImage`) agar dapat dipakai ulang dengan bersih antara `background_stage.rs` dan `poster_cache.rs`.
- Apakah full-res background di `BackgroundStage` dibiarkan pada resolusi asli file CDN (`.webp` umumnya 1920×1080 atau 2048×1216) atau di-cap di 2560px untuk melindungi VRAM dari gambar raksasa yang tidak terduga.
- Struktur penulisan unit test & headless GPUI test di `crates/home-stage`, `crates/media-cache`, `crates/cdn-kuro`, `crates/cdn-sophon`, `crates/game-focus`, dan `ui/tests/background_stage.rs` (yang terpenting: semua perilaku inti, auto-cleanup file video lama, LRU VRAM retirement, crossfade/zoom-settle, dan ketiadaan infinite animation teruji!).

---

## 7. Kriteria Verifikasi Akhir

1. **Zero Dead Code Video:** `rg -n -i "ffmpeg|video_decoder|video-decoder|video_surface|background_video|media_video_url|FfmpegKillHandle|should_pause_background_video|poster_thumb" Cargo.toml crates/ ui/ components/ app/ scripts/ assets/ manifests/` mengembalikan **0 matches**.
2. **Design Tokens Audit:** **0** raw `hsla(`, `rgb(`, `rgba(`, atau standalone `px(` di luar `components/src/tokens.rs`.
3. **Full Workspace Build & Tests:** `cargo clippy --workspace --all-targets -- -D warnings` (0 warnings) dan `cargo test --workspace` (100% pass).
4. **Verifikasi Visual & Cache Nyata:** Saat launcher dijalankan pada profil pengguna yang sebelumnya menyimpan file media video lama, `media-cache` otomatis mengunduh `background_image.webp` untuk HSR, ZZZ, WuWa, dan Genshin, memangkas file usang non-aktif lewat `prune_stale_files` (termasuk jika gambar sudah ter-cache dalam TTL 24 jam), serta menampilkan animasi Opsi A secara mulus dengan 0% CPU saat idle.
