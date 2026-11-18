# Desain Arsitektur Pure Video Background (Tanpa Gambar Background)

**Tanggal:** 2026-11-18
**Status:** Disetujui Pengguna

## 1. Latar Belakang & Masalah
Saat ini `BackgroundStage` masih menyimpan jalur ganda untuk gambar statis (`cached_image`, `BackgroundCache`, `BackgroundMediaMode::Image`) dan video (`video_frame`, `FfmpegSidecarDecoder`). Ketika pengguna berpindah game di sidebar dan frame pertama video game baru belum selesai didekode oleh `ffmpeg`, `video_frame` menjadi `None` sehingga UI sempat merender gambar statis dulu lalu mendadak melompat (*glitch*) ke layer video.

Pengguna menginginkan launcher menggunakan **pure video background** tanpa sistem gambar background sama sekali:
- Menghilangkan *glitch* gambar sebelum video dengan menahan frame video sebelumnya (*seamless frame hold*) saat `ffmpeg` men-decode video baru di latar belakang, lalu melakukan *crossfade* langsung antar video.
- Sinkronisasi aset video berjalan di belakang layar (`MediaCacheService`).
- Membersihkan seluruh kode lama terkait gambar background di domain, backend, cache media, dan UI settings.

## 2. Arsitektur Solusi

### 2.1. Domain (`shared/domain`)
- Hapus `BackgroundMediaMode` enum dan field `background_media_mode` / `default_background_mode` / `media_mode` dari `InstallSettings`, `InstallSettingPatch`, `GlobalSettings`, `GlobalSettingsPatch`, `InstallDetails`, serta `background_path` dari `InstallCard`.
- Pada `MediaAssetInfo`, pertahankan hanya `video_url: Option<String>` (hapus `image_url`).
- Pada `BackendEvent::GameMediaSynced`, pertahankan hanya `install_id`, `game_id`, dan `video_path: Option<String>` (hapus `image_path`).

### 2.2. Backend & Media Cache (`backend/linux` & `backend/mock`)
- `MediaCacheService` (`backend/linux/src/media_cache.rs`):
  - `CachedGameMedia` hanya menyimpan `video_path: Option<PathBuf>`.
  - `MediaCacheMetadata` hanya menyimpan `video_url` dan `video_file`.
  - `sync_game_media` hanya mengunduh dan melakukan cache atomik (`.hxpart` -> rename) untuk video background (`background_video.*`), tidak lagi mengunduh gambar background.
- `kuro_cdn.rs` & `sophon.rs`: `fetch_kuro_media` dan `fetch_hoyo_media` hanya mengisi `video_url` pada `MediaAssetInfo`.
- `store.rs`, `state.rs`, `ops/*`, `backend/mock`: bersihkan field/konversi `background_path`, `parse_media_mode`, `media_mode_to_str`, `background_media_mode`, dan `default_background_mode` (gunakan `#[serde(default)]` atau abaikan key lama di JSON secara aman agar config pengguna lama tetap terbaca tanpa error).

### 2.3. Frontend Pure Video Stage (`frontend/ui_shell` & `frontend/app`)
- **`BackgroundStage` (`frontend/ui_shell/src/views/background_stage.rs`):**
  - Hapus `current_path`, `media_mode`, `cached_image`, `placeholder_image`, `BackgroundCache`, serta method `set_background`, `load_texture`, dan layer `background_image_layer` / `background_placeholder_layer`.
  - Ganti API utama menjadi `set_background_video(&mut self, video_path: Option<String>, cx: &mut Context<Self>)`.
  - **Seamless Frame Hold & Direct Video Crossfade:**
    - Saat `set_background_video` dipanggil dengan path video baru:
      - Jika saat ini ada `video_frame` aktif, simpan ke `previous_frame` (tetap tampil penuh di `background_previous_frame_layer`).
      - **Jangan** langsung menaikkan `transition_id` saat video baru belum punya frame!
      - Jika `video_poster_cache` sudah menyimpan frame pertama video baru, langsung set `video_frame = Some(poster)` dan naikkan `transition_id` agar *crossfade* langsung berjalan seketika.
      - Jika belum ada di `video_poster_cache`, biarkan `video_frame = None` sementara `previous_frame` tetap tampil utuh di layar; begitu loop `ffmpeg` menghasilkan frame pertama untuk `generation` aktif, set `video_frame = Some(frame)` dan **barulah** naikkan `transition_id` untuk memicu animasi *crossfade* mulus langsung dari video lama ke video baru.
    - Jika tidak ada video sama sekali (`video_path` `None` atau file belum ada di disk), `BackgroundStage` hanya merender latar gradien tema (`bg_fallback_start` -> `bg_fallback_end`) tanpa gambar statis.
- **Pembersihan UI & Assets:**
  - `frontend/ui_shell/src/assets/mod.rs`: hapus `BackgroundCache` jika tidak dipakai oleh komponen non-background lain (ikon game & avatar tetap pakai mekanisme masing-masing; `decode_and_downscale_image` tetap dipakai jika masih digunakan avatar/ikon).
  - `frontend/ui_shell/src/views/mod.rs`: hapus `resolve_background_asset_path` dan `DEFAULT_BACKGROUND_ASSETS` jika khusus background gambar.
  - `frontend/ui_shell/src/views/root_shell.rs` & `frontend/app/src/main.rs`: hapus wiring `BackgroundCache` dan `background_path`, panggil `stage.set_background_video(video_path, cx)`.
  - `frontend/ui_shell/src/popups/game_settings/` & `frontend/ui_shell/src/views/island_panels/settings_panel/`: hapus kontrol toggle pilihan mode `Video / Image`.
  - `frontend/ui_shell/src/state/dispatcher.rs`: hapus update `background_path` / `image_path` pada `GameMediaSynced`.

## 3. Kompatibilitas Config Lama
File `config.json` pengguna yang sudah ada mungkin masih memiliki field `"background_path"`, `"background_media_mode"`, atau `"default_background_mode"`. Struct `serde::Deserialize` di `backend/linux/src/store.rs` tetap mengabaikan field tak dikenal (default Serde tanpa `deny_unknown_fields`), sehingga config lama tetap termuat mulus tanpa kegagalan deserialisasi.
