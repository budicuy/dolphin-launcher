# Image-Only Background (Opsi A Sinematik PS5) & Pembersihan Warisan Video Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Gunakan **Swarm-driven (`gemini-4-hydrogen-low` + verifier `gemini-4-neon-high`)** sesuai aturan integrasi Superpowers + Swarm (atau `superpowers:subagent-driven-development` / `superpowers:executing-plans` jika pengguna memilih lain). Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Merombak seluruh background `dolphin-launcher` menjadi 100% gambar statis `.webp` HD resmi dari CDN dengan animasi sinematik PS5 (Opsi A: crossfade + zoom-settle `104% → 100%`, focus-dim + Hero Banner parallax zoom-out `108% → 100%`, 0% CPU saat idle), sekaligus menghapus tuntas seluruh crate, aset, skrip, dan kontrak data warisan video tanpa menyisakan dead code.

**Architecture:** Menghapus total `crates/video-decoder`, aset/skrip `ffmpeg`, dan `ui/src/home_stage/video_surface.rs`; menyatukan seluruh kontrak media di `domain`, `cdn-kuro`, `cdn-sophon`, `game-manifest`, `media-cache`, `app-state`, `backend-linux`, dan `ui` ke satu field gambar (`background_image_path` / `image_url`); menambahkan pemangkasan file cache usang berbasis allowlist generik (`MediaCacheService::prune_stale_files`) yang berjalan baik saat sync maupun pada deferred startup dalam TTL 24 jam; serta meringkas `home-stage` & `BackgroundStage` menjadi pure image LRU renderer dengan animasi GPU native GPUI.

**Tech Stack:** Rust (Edition 2024), GPUI (`gpui-ce 0.3.0`), `image 0.25.10`, `reqwest`, `serde`, `tokio`.

**Spec:** [2026-11-28-image-only-background-design.md](file:///home/budicuy/Dokumen/PROJEK/dolphin-launcher/docs/superpowers/specs/2026-11-28-image-only-background-design.md)

## Global Constraints

- **Zero Dead Code Video:** Perintah `rg -n -i "ffmpeg|video_decoder|video-decoder|video_surface|background_video|media_video_url|FfmpegKillHandle|should_pause_background_video|poster_thumb" Cargo.toml crates/ ui/ components/ app/ scripts/ assets/ manifests/` WAJIB menghasilkan **0 matches** setelah seluruh task selesai.
- **Zero Raw Design Tokens:** Tidak boleh ada literal `hsla(`, `rgb(`, `rgba(`, atau standalone `px(` di luar `components/src/tokens.rs`.
- **0% CPU saat Idle:** Nol animasi `.repeat()` / infinite loop pada `BackgroundStage`, `detail_morph.rs`, atau `GamepadHome`; semua animasi berhenti otomatis setelah durasi (`520ms` / `480ms`).
- **Backward Compatibility Disk:** `MediaCacheMetadata` (`media.json`) dan struct manifest (`RawManifestMedia`) tidak boleh memakai `#[serde(deny_unknown_fields)]` agar field lama pada disk pengguna lama terlewati tanpa error.
- **Keep Shared Workspace Crates:** Pertahankan `libc`, `sha2`, dan `zstd` di root `Cargo.toml` karena masih digunakan crate lain (`backend-linux`, `cdn-sophon`, `game-downloader`, `system-tray`).
- **VRAM Hygiene:** Setiap `CachedImageHandle` yang sudah di-upload ke `WgpuAtlas` dan keluar dari `BackgroundStage` (karena crossfade selesai atau eviksi LRU) wajib didaftarkan ke `retired_frames` untuk `window.drop_image(...)`.

## Review Focus

1. **Upgrade profil lama dalam jendela TTL 24 jam:** Pengguna sudah memiliki `background_image.webp` dan file media usang di `<cache_dir>/media/<game_id>/` dengan timestamp sync < 24 jam — deferred startup wajib tetap menjalankan `prune_stale_files` tanpa memicu request CDN tambahan (diuji di Task 3).
2. **Deserialisasi `media.json` lama dengan field usang:** File `media.json` lama berisi key non-gambar tambahan (mis. format media sebelumnya) tetap harus ter-parse mulus dan membaca `image_file` / `image_url` tanpa panic atau fallback gagal (diuji di Task 3).
3. **File sementara `.hxpart` tidak ikut terhapus saat pruning:** Ketika `prune_stale_files` berjalan saat ada file unduhan parsial `*.hxpart` di direktori media game, file `.hxpart` wajib dipertahankan (diuji di Task 3).
4. **Switching cepat antar gambar (cached & uncached) tanpa flash kosong & tanpa kebocoran VRAM:** Pindah A → B (belum cache) menahan gambar A (`opacity 1.0`) sampai B selesai decode; pindah balik B → A (sudah di LRU) instan tanpa flicker dan frame usang masuk `retired_frames` (diuji di Task 5).
5. **Gagal decode / file gambar hilang di disk:** `set_background_image(Some("/path/hilang.webp"))` tidak memajukan `transition_id`, tidak menahan `previous_image` basi saat di-clear, dan `load_poster_blocking` mengembalikan `None` tanpa panic (diuji di Task 5).

---

### Task 1: Domain, Manifest, Game Focus, Storage, & Penghapusan Crate/Aset Video

**Wave:** 1 (paralel dengan Task 2)

**Files:**
- Delete: `crates/video-decoder/` (seluruh direktori)
- Delete: `assets/bin/ffmpeg-linux-x86_64.zst` (dan hapus direktori kosong `assets/bin/`)
- Delete: `scripts/build-minimal-ffmpeg.sh`
- Delete: `scripts/build_minimal_ffmpeg.sh`
- Modify: `Cargo.toml` (hapus `"crates/video-decoder"` dari `members` dan `dolphin-video-decoder` dari `[workspace.dependencies]`; pertahankan `libc`, `sha2`, `zstd`)
- Modify: `ui/Cargo.toml` (hapus `dolphin-video-decoder = { workspace = true }`)
- Modify: `assets/ATTRIBUTION.md` (hapus entri `ffmpeg-linux-x86_64.zst`)
- Modify: `manifests/wuwa.json` (hapus key `"video"` di dalam `"media"`, sisakan `"image"`)
- Modify: `crates/domain/src/library.rs`
- Modify: `crates/domain/src/events.rs`
- Modify: `crates/domain/src/catalog.rs`
- Modify: `crates/domain/src/settings.rs`
- Modify: `crates/domain/tests/domain_models.rs`
- Modify: `crates/game-manifest/src/lib.rs`
- Modify: `crates/game-import/src/lib.rs`
- Modify: `crates/game-focus/src/lib.rs`
- Modify: `crates/storage/src/fast_startup.rs`
- Modify: `crates/storage/src/store.rs`

**Interfaces:**
- Consumes: tidak ada task sebelumnya.
- Produces:
  - `dolphin_domain::GameEntry { ..., pub background_image_path: Option<String>, ... }` (menghapus `background_video_path` & `poster_image_path`)
  - `dolphin_domain::InstallCard { ..., pub background_image_path: Option<String>, ... }` (menghapus `background_video_path` & `poster_image_path`; termasuk `InstallCard::test_stub`)
  - `dolphin_domain::InstallDetails { ..., pub background_image_path: Option<String>, ... }` (menghapus `background_video_path`)
  - `dolphin_domain::GameManifestSpec { ..., pub media_image_url: Option<String>, ... }` (menghapus `media_video_url`)
  - `dolphin_domain::MediaAssetInfo { pub image_url: Option<String>, pub icon_url: Option<String> }` (menghapus `video_url`)
  - `dolphin_domain::BackendEvent::MediaCacheUpdated { game_id: String, background_image_path: Option<String> }`
  - `dolphin_game_focus`: hanya `is_game_focus_active`, `should_pause_clock_ticks`, `should_pause_queue_downloads`, `GameFocusController` (menghapus `should_pause_background_video`)
  - `dolphin_storage::StartupSyncCache::should_sync_media(&self, game_id: &str, has_cached_image: bool, now_s: u64) -> bool`

- [ ] **Step 1: Tulis/perbarui test domain, game-focus, game-manifest, & storage agar menuntut kontrak image-only**

Perbarui test di `crates/domain/tests/domain_models.rs`, `crates/game-focus/src/lib.rs`, `crates/game-manifest/src/lib.rs`, dan `crates/storage/src/fast_startup.rs`:
- Assert `GameManifestSpec` hanya memiliki `media_image_url` (dan parsing manifest JSON dengan key ekstra di objek `media` tetap sukses tanpa error).
- Assert `GameFocusController` + `is_game_focus_active` / `should_pause_clock_ticks` / `should_pause_queue_downloads` bekerja tanpa `should_pause_background_video`.
- Assert `StartupSyncCache::should_sync_media(game_id, false, now)` mengembalikan `true` meski dalam TTL 24 jam.

- [ ] **Step 2: Hapus crate `crates/video-decoder`, aset `ffmpeg`, skrip build, dan entri `ATTRIBUTION.md`**

Hapus `crates/video-decoder/`, `assets/bin/ffmpeg-linux-x86_64.zst`, `scripts/build-minimal-ffmpeg.sh`, `scripts/build_minimal_ffmpeg.sh`; perbarui `Cargo.toml`, `ui/Cargo.toml`, `assets/ATTRIBUTION.md`, dan `manifests/wuwa.json`.

- [ ] **Step 3: Implementasikan kontrak image-only di `domain`, `game-manifest`, `game-import`, `game-focus`, dan `storage`**

Terapkan seluruh perubahan struct/enum/method pada block **Interfaces** di atas dan bersihkan komentar doc di `settings.rs` & `fast_startup.rs`.

- [ ] **Step 4: Verifikasi seluruh crate milik Task 1**

Run:
```bash
cargo test -p dolphin-domain -p dolphin-game-manifest -p dolphin-game-import -p dolphin-game-focus -p dolphin-storage && \
cargo clippy -p dolphin-domain -p dolphin-game-manifest -p dolphin-game-import -p dolphin-game-focus -p dolphin-storage --all-targets -- -D warnings
```
Expected: semua test PASS dan 0 clippy warnings.

---

### Task 2: Design Tokens untuk Focus Dim Layer 0 (Opsi A)

**Wave:** 1 (paralel dengan Task 1)

**Files:**
- Modify: `components/src/tokens.rs`

**Interfaces:**
- Consumes: tidak ada task sebelumnya.
- Produces:
  - `RootPalette::OVERLAY_DETAIL_FOCUS_DIM: Hsla` (`hsla(225.0 / 360.0, 0.45, 0.03, 0.48)`)
  - `ColorTokens::bg_detail_focus_dim: Hsla`

- [ ] **Step 1: Tulis unit test token baru di `components/src/tokens.rs`**

Tambahkan assertion di modul `tests` pada `components/src/tokens.rs`:
```rust
#[test]
fn color_tokens_exposes_detail_focus_dim_overlay() {
    let t = DesignTokens::default();
    assert!((t.colors.bg_detail_focus_dim.a - 0.48).abs() < 1e-4);
}
```

- [ ] **Step 2: Jalankan test untuk memastikan gagal sebelum implementasi**

Run: `cargo test -p dolphin-components color_tokens_exposes_detail_focus_dim_overlay`
Expected: FAIL (field `bg_detail_focus_dim` belum ada).

- [ ] **Step 3: Tambahkan `OVERLAY_DETAIL_FOCUS_DIM` di `RootPalette` dan `bg_detail_focus_dim` di `ColorTokens`**

Tambahkan konstanta pada `RootPalette` dan inisialisasi field `bg_detail_focus_dim: RootPalette::OVERLAY_DETAIL_FOCUS_DIM` pada `ColorTokens::dark()` / default constructor yang ada.

- [ ] **Step 4: Verifikasi crate `dolphin-components`**

Run: `cargo test -p dolphin-components && cargo clippy -p dolphin-components --all-targets -- -D warnings`
Expected: semua test PASS dan 0 clippy warnings.

---

### Task 3: CDN Resolvers, Media Cache Image-Only + `prune_stale_files`, & Linux Backend Sync

**Wave:** 2 (setelah Wave 1 selesai; paralel dengan Task 4)

**Files:**
- Modify: `crates/cdn-kuro/src/lib.rs`
- Modify: `crates/cdn-kuro/tests/kuro_resolver.rs`
- Modify: `crates/cdn-sophon/src/lib.rs`
- Modify: `crates/cdn-sophon/tests/sophon_resolver.rs`
- Modify: `crates/media-cache/src/lib.rs`
- Modify: `crates/media-cache/tests/media_cache.rs`
- Modify: `crates/backend-linux/src/state.rs`
- Modify: `crates/backend-linux/src/ops/download_ops.rs`
- Modify: `crates/backend-linux/src/ops/library_ops.rs`
- Modify: `crates/backend-linux/tests/linux_backend_e2e.rs`

**Interfaces:**
- Consumes: kontrak `dolphin_domain::{MediaAssetInfo, GameManifestSpec, GameEntry, InstallCard, InstallDetails, BackendEvent::MediaCacheUpdated}` dan `StartupSyncCache::should_sync_media` dari Task 1.
- Produces:
  - `dolphin_cdn_kuro::fetch_kuro_media(http, spec) -> Result<MediaAssetInfo, BackendError>` (ekstrak `image_url` dari `spec.media_image_url`, atau `KuroBackgroundJson::first_frame_image`, atau `background_file` saat `background_file_type == Some(1)`)
  - `dolphin_cdn_sophon::fetch_hoyo_media(http, spec) -> Result<MediaAssetInfo, BackendError>` (ekstrak `image_url` dari `entry.background.url` dengan fallback `entry.theme.url`, plus `icon_url`)
  - `dolphin_media_cache::CachedGameMedia { pub image_path: Option<PathBuf> }`
  - `dolphin_media_cache::MediaCacheService::read_cached(&self, game_id: &str) -> CachedGameMedia`
  - `dolphin_media_cache::MediaCacheService::prune_stale_files(&self, game_id: &str) -> usize` (menghapus semua file biasa di `<cache_dir>/media/<game_id>/` kecuali `media.json`, file gambar aktif dari `meta.image_file` / `background_image.<ext>`, dan file berekstensi `.hxpart`; mengembalikan jumlah file yang terhapus)
  - `dolphin_media_cache::MediaCacheService::sync_media_staged(...) -> Result<CachedGameMedia, BackendError>` (download `background_image.<ext>` secara atomik, panggil `self.prune_stale_files(&spec.game_id)`, dan emit `on_update`)

- [ ] **Step 1: Tulis/perbarui test di `cdn-kuro`, `cdn-sophon`, `media-cache`, dan `backend-linux`**

Pastikan semua skenario **Review Focus #1, #2, #3** teruji eksplisit:
- `cdn-sophon`: `fetch_hoyo_media` mengembalikan `image_url` dari `background.url`, dan fallback ke `theme.url` bila `background` kosong.
- `cdn-kuro`: `fetch_kuro_media` mengembalikan `image_url` dari `media_image_url` atau `first_frame_image` / `background_file` (`type == 1`).
- `media-cache`:
  - `media_json_with_unknown_legacy_keys_still_loads_image`: `media.json` dengan key usang ekstra tetap terbaca mulus tanpa error.
  - `prune_stale_files_keeps_active_image_metadata_and_hxpart`: buat `media.json`, `background_image.webp`, `background_image.webp.hxpart`, `old_media.mp4`, `old_media.webm`, `old_thumb.jpg` → setelah `prune_stale_files`, hanya `media.json`, `background_image.webp`, dan `*.hxpart` yang tersisa (gunakan nama generik `old_media.*` / `old_thumb.jpg` agar patuh gerbang 0-match!).
  - `sync_media_staged` mengunduh gambar baru dan memangkas file usang secara otomatis.
- `backend-linux`:
  - Update E2E tests untuk memeriksa `background_image_path` (bukan `.mp4`).
  - Tambahkan test deferred startup: bila `background_image.webp` sudah ada dalam TTL 24 jam, `prune_stale_files` tetap membersihkan `old_media.mp4` tanpa request CDN baru.

- [ ] **Step 2: Implementasikan perubahan pada `cdn-kuro`, `cdn-sophon`, dan `media-cache`**

- Bersihkan seluruh field/logika non-gambar di `cdn-kuro`, `cdn-sophon`, dan `media-cache`.
- Implementasikan `MediaCacheService::prune_stale_files(&self, game_id: &str) -> usize` berbasis allowlist (`media.json`, active image filename, `*.hxpart`), dan panggil di akhir `sync_media_staged`.
- Persempit `infer_ext` hanya untuk ekstensi gambar (`png`, `jpg`, `webp`, default `webp`).

- [ ] **Step 3: Implementasikan propagasi `background_image_path` & startup pruning di `crates/backend-linux`**

- Update `crates/backend-linux/src/state.rs` & `ops/download_ops.rs` & `ops/library_ops.rs` untuk memetakan `cached.image_path` ke `background_image_path` dan meng-emit `BackendEvent::MediaCacheUpdated { game_id, background_image_path }`.
- Di `crates/backend-linux/src/ops/library_ops.rs` (deferred startup loop): saat `has_cached_image == true` dan `should_sync_media` mengembalikan `false` (TTL 24 jam masih berlaku), tetap panggil `inner.media_cache.prune_stale_files(&spec.game_id)` pada blocking/background task ringan agar file lama langsung bersih di startup pertama.

- [ ] **Step 4: Verifikasi seluruh crate milik Task 3**

Run:
```bash
cargo test -p dolphin-cdn-kuro -p dolphin-cdn-sophon -p dolphin-media-cache -p dolphin-backend-linux && \
cargo clippy -p dolphin-cdn-kuro -p dolphin-cdn-sophon -p dolphin-media-cache -p dolphin-backend-linux --all-targets -- -D warnings
```
Expected: semua test PASS dan 0 clippy warnings.

---

### Task 4: State Machine `home-stage` Image-Only, `app-state`, & `app` Startup Tests

**Wave:** 2 (setelah Wave 1 selesai; paralel dengan Task 3)

**Files:**
- Modify: `crates/home-stage/src/background.rs`
- Modify: `crates/home-stage/src/lib.rs`
- Modify: `crates/home-stage/src/overlays.rs`
- Modify: `crates/home-stage/src/sidebar.rs`
- Modify: `crates/app-state/src/dispatcher.rs`
- Modify: `crates/app-state/src/library.rs`
- Modify: `app/tests/cli_and_startup.rs`

**Interfaces:**
- Consumes: `dolphin_domain::{GameEntry, InstallCard, InstallDetails, BackendEvent::MediaCacheUpdated}` dari Task 1.
- Produces:
  - `dolphin_home_stage::background::MAX_BACKGROUND_IMAGE_CACHE: usize` (`= 12`)
  - `dolphin_home_stage::background::ImageLruCache<V>` (`new`, `capacity`, `len`, `is_empty`, `contains_key`, `peek`, `get`, `insert`, `values`, `keys_lru_order`)
  - `dolphin_home_stage::background::BackgroundChangeAction`:
    - `NoChange`
    - `ApplyCachedImage { image_path: String }`
    - `DecodeImage { image_path: String, generation: u64 }`
    - `Cleared`
  - `dolphin_home_stage::background::BackgroundImageState`:
    - `new() -> Self`
    - `image_path(&self) -> Option<&str>`
    - `transition_id(&self) -> u64`
    - `generation(&self) -> u64`
    - `advance_transition(&mut self) -> u64`
    - `begin_image_change(&mut self, image_path: Option<String>, path_is_file: bool, has_cached_image: bool) -> BackgroundChangeAction`

- [ ] **Step 1: Tulis/perbarui unit test untuk `BackgroundImageState`, `ImageLruCache`, `app-state`, dan `app/tests/cli_and_startup.rs`**

- Uji `BackgroundImageState::begin_image_change`: `NoChange` pada path sama, `ApplyCachedImage` (langsung majukan `transition_id`), `DecodeImage` (majukan `generation`, tahan `transition_id` sampai decode selesai), `Cleared` pada `None` atau file tidak ada.
- Uji `ImageLruCache` LRU eviction order & kapasitas 12.
- Uji `app-state` `MediaCacheUpdated { game_id, background_image_path }` memperbarui `installs`, `catalog`, dan `selected_details` secara serentak.

- [ ] **Step 2: Implementasikan refactor `crates/home-stage` & `crates/app-state` & `app/tests/cli_and_startup.rs`**

- Hapus total `BackgroundVideoState`, `VideoChangeAction`, `PauseChangeAction`, `PosterLruCache`, `MAX_VIDEO_POSTER_CACHE`, dan seluruh state `paused` dari `crates/home-stage/src/background.rs` & re-export `lib.rs`.
- Update seluruh konstruktor test di `overlays.rs`, `sidebar.rs`, `app-state/src/{dispatcher.rs, library.rs}`, dan `app/tests/cli_and_startup.rs` ke `background_image_path`.

- [ ] **Step 3: Verifikasi seluruh crate milik Task 4**

Run:
```bash
cargo test -p dolphin-home-stage -p dolphin-app-state && \
cargo clippy -p dolphin-home-stage -p dolphin-app-state --all-targets -- -D warnings
```
Expected: semua test PASS dan 0 clippy warnings.

---

### Task 5: UI Layer Image-Only, Animasi Sinematik PS5 (Opsi A), Poster Cache Bersih, & Headless Tests

**Wave:** 3 (setelah Wave 2 selesai)

**Files:**
- Delete: `ui/src/home_stage/video_surface.rs`
- Modify: `ui/src/home_stage/mod.rs`
- Modify: `ui/src/home_stage/background_stage.rs`
- Modify: `ui/src/root_shell/mod.rs`
- Modify: `ui/src/gamepad_mode/poster_cache.rs`
- Modify: `ui/src/gamepad_mode/detail_morph.rs`
- Modify: `ui/src/gamepad_mode/mod.rs`
- Modify: `ui/tests/background_stage.rs`
- Modify: `ui/tests/common/mod.rs`
- Modify: `ui/tests/store_and_assets.rs`

**Interfaces:**
- Consumes:
  - `DesignTokens::colors.bg_detail_focus_dim`, `t.motion.bg_crossfade()` (`520ms`), `t.motion.card_morph()` (`480ms`) dari Task 2.
  - `dolphin_home_stage::background::{BackgroundImageState, BackgroundChangeAction, ImageLruCache, MAX_BACKGROUND_IMAGE_CACHE}` dari Task 4.
  - `dolphin_domain::{GameEntry, InstallCard, InstallDetails}` (`background_image_path`) dari Task 1.
- Produces:
  - `BackgroundStage`:
    - `set_background_image(&mut self, image_path: Option<String>, cx: &mut Context<Self>)`
    - `set_detail_focus(&mut self, active: bool, cx: &mut Context<Self>)`
    - `current_image(&self) -> Option<CachedImageHandle>`
    - `image_path(&self) -> Option<&str>`
    - `transition_id(&self) -> u64`
    - `has_active_image(&self) -> bool`
    - `has_previous_image(&self) -> bool`
    - `is_detail_focus_active(&self) -> bool`
    - `retired_frames_len(&self) -> usize`
  - `poster_cache::load_poster_blocking(background_image_path: Option<PathBuf>) -> Option<CachedImageHandle>`
  - `DetailMorphProps::hero_image: Option<CachedImageHandle>`

- [ ] **Step 1: Hapus `ui/src/home_stage/video_surface.rs` dan bersihkan `ui/src/home_stage/mod.rs`**

Hapus file `video_surface.rs` beserta seluruh `pub mod video_surface;` dan re-export simbol video di `ui/src/home_stage/mod.rs`.

- [ ] **Step 2: Refactor `ui/src/home_stage/background_stage.rs` menjadi Pure Image Renderer + Animasi Opsi A**

- Implementasikan `BackgroundStage` berbasis `BackgroundImageState` + `ImageLruCache<CachedImageHandle>` (hapus seluruh `set_paused`, `FrameSourceFactory`, `active_kill_handle`, `frame_presented`, `present_wake_tx`, `spawn_debounce`, reader thread).
- Decode gambar statis secara async di `cx.background_executor().spawn(...)` (cap dimensi lebar max 2560px bila sumber ekstrem, swap RGBA→BGRA → `Arc<RenderImage>`).
- Saat ganti gambar:
  - Jika belum di cache, tahan `previous_image` (`opacity 1.0`) selama decode async berlangsung agar tidak pernah flash ke gradient kosong.
  - Setelah gambar baru siap (atau langsung dari `image_cache`), tampilkan `previous_image` di bawah + `active_image` di atas dengan animasi `bg_crossfade` (`520ms ease_out_quint`): `opacity: delta` DAN **zoom-settle `104% → 100%`** menggunakan overscan negatif relatif `-0.02 * (1.0 - delta)` pada keempat sisi (`left`, `right`, `top`, `bottom` via `relative(...)`) di dalam kontainer `overflow_hidden()`.
  - Jadwalkan `crossfade_cleanup_task` (`bg_crossfade() + 40ms`) untuk membersihkan `previous_image` dan memasukkannya ke `retired_frames` jika tidak dipegang `image_cache`.
- Tambahkan layer *focus dim* opsional di atas hero scrim: ketika `detail_focus_gen > 0`, animasikan overlay `bg(t.colors.bg_detail_focus_dim)` selama `t.motion.card_morph()` (`480ms ease_out_quint`) dari `0.0 → 1.0` (saat `detail_focus_active == true`) atau `1.0 → 0.0` (saat kembali `false`), dengan nol animasi saat idle (`detail_focus_gen == 0` dan `!detail_focus_active`).
- Di `render()`, drain `self.retired_frames` ke `window.drop_image(...)`.

- [ ] **Step 3: Implementasikan Hero Banner Parallax Zoom-Out (`108% → 100%`) & Bersihkan `poster_cache.rs`, `detail_morph.rs`, `gamepad_mode/mod.rs`, `root_shell/mod.rs`**

- `ui/src/gamepad_mode/poster_cache.rs`: hapus total `std::process::Command`, `extract_video_poster_file`, `is_static_image`; sisakan `load_poster_blocking(background_image_path: Option<PathBuf>) -> Option<CachedImageHandle>` yang men-decode & resize (`<= 720px`) gambar statis murni via crate `image`.
- `ui/src/gamepad_mode/detail_morph.rs`: ganti `live_hero_frame` → `hero_image`; pada fase `Expanding`/`Collapsing` (`480ms ease_out_quint`), animasikan layer gambar di dalam Hero Banner (`overflow_hidden()`) dengan **parallax zoom-out `108% → 100%`** (`p = if is_collapsing { 1.0 - delta } else { delta }`, overscan horizontal `-0.04 * (1.0 - p)`, atas `-0.02 * (1.0 - p)`, bawah `-0.06 * (1.0 - p)` via `relative(...)` agar framing atas/wajah karakter tetap fokus saat banner melebar!). Pada fase `Open`, gambar diam statis (`inset_0()`, 0% CPU).
- `ui/src/gamepad_mode/mod.rs`: panggil `stage.set_detail_focus(true/false, cx)` saat membuka (`Expanding`) / menutup (`Collapsing`) Detail Game; gunakan `background_image_path` tunggal untuk `poster_cache` dan `stage.read(cx).current_image()` untuk `hero_image`.
- `ui/src/root_shell/mod.rs`: ganti semua `set_background_video` → `set_background_image` dengan `background_image_path`; hapus seluruh pemanggilan `stage.set_paused(...)` saat `GameFocus` berubah (pertahankan pause clock ticks & queue downloads!).

- [ ] **Step 4: Perbarui & lengkapi headless tests di `ui/tests/background_stage.rs`, `ui/tests/common/mod.rs`, `ui/tests/store_and_assets.rs`**

Pastikan **Review Focus #4 & #5** teruji eksplisit:
- `background_stage_handles_missing_image_without_glitch_transition`: path hilang tidak memajukan `transition_id` dan tidak menyisakan `previous_image`.
- `background_stage_decodes_static_png_caches_and_crossfades_cleanly`: decode PNG A → switch PNG B (menahan A saat B decode, lalu crossfade & auto-clear `previous_image` setelah 520ms) → switch balik ke A (hit LRU instan!) → `retired_frames` bersih saat `render()`.
- `background_stage_toggles_detail_focus_dim_cleanly`: `set_detail_focus(true/false)` mengubah state tanpa panic pada headless render.
- `poster_cache_returns_none_for_missing_or_corrupt_image` & berhasil decode PNG valid ke `<= 720px`.
- `ui_shell_views_have_no_infinite_repeat_animations`: tetap lulus (memastikan 0% idle CPU!).

- [ ] **Step 5: Verifikasi Penuh Seluruh Workspace & Gerbang Audit Zero Dead Code**

Run:
```bash
cargo clippy --workspace --all-targets -- -D warnings && \
cargo test --workspace && \
rg -n -i "ffmpeg|video_decoder|video-decoder|video_surface|background_video|media_video_url|FfmpegKillHandle|should_pause_background_video|poster_thumb" Cargo.toml crates/ ui/ components/ app/ scripts/ assets/ manifests/ || true
```
Expected:
- `clippy`: 0 warnings.
- `cargo test --workspace`: 100% passed, 0 failed.
- `rg` zero-dead-code check: **0 matches**.
- Audit Design Tokens (`ui/src/`): **0** raw `hsla(`, `rgb(`, `rgba(`, atau standalone `px(`.
