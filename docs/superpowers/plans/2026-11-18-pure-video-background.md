# Pure Video Background Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Mengubah arsitektur background launcher menjadi *pure* video tanpa gambar background sama sekali, sekaligus menghilangkan *glitch* kilatan gambar dengan mekanisme *seamless frame hold* saat berpindah antar game.

**Architecture:** Menghapus seluruh konsep gambar background (`BackgroundMediaMode`, `background_path`, `image_url`, `cached_image`, `BackgroundCache`) dari domain, backend cache, dan UI. `BackgroundStage` diubah menjadi video-only stage yang menahan frame video terakhir (`previous_frame`) hingga `ffmpeg` selesai men-decode frame pertama video baru di belakang layar, baru kemudian menaikkan `transition_id` untuk memicu animasi *crossfade* langsung antar video.

**Tech Stack:** Rust, GPUI (`gpui-ce`), `ffmpeg` sidecar decoder, Tokio, Serde.

**Spec:** [2026-11-18-pure-video-background-design.md](file:///home/budicuy/Dokumen/PROJEK/dolphin-launcher/docs/superpowers/specs/2026-11-18-pure-video-background-design.md)

## Global Constraints
- Tetap gunakan protokol `superpowers` dan jalankan verifikasi `cargo clippy --workspace --all-targets --all-features -- -D warnings` serta `cargo test --workspace` sebelum menyatakan selesai.
- Ikon game sidebar dan avatar profil pengguna tidak boleh dihapus; hanya aset dan kode khusus **gambar background** yang dibersihkan.
- File `config.json` pengguna lama yang masih memiliki key `background_path`, `background_media_mode`, atau `default_background_mode` harus tetap dapat di-deserialize tanpa error.

## Review Focus
- Pergantian cepat antar game di sidebar saat video baru belum selesai didekode `ffmpeg`: tidak boleh ada kilatan gambar atau blank frame; `previous_frame` harus tetap tampil hingga frame pertama video baru tiba.
- Pergantian ke game yang belum memiliki video di cache (mis. video masih diunduh di belakang layar): tidak boleh panik atau memicu `transition_id` kosong; cukup tampilkan gradien tema atau tahan `previous_frame` sesuai kondisi.
- Pembatalan decode lama (`video_generation` mismatch) ketika pengguna mengklik beberapa game berurutan dengan cepat: frame dari generasi lama harus diabaikan.
- Deserialisasi `config.json` dan `media.json` lama yang masih mengandung field gambar tidak boleh gagal.
- `cargo clippy --workspace --all-targets --all-features -- -D warnings` bersih tanpa warning dead-code atau unused import.

---

### Task 1: Bersihkan Domain Models (`shared/domain`)

**Files:**
- Modify: `shared/domain/src/library.rs`
- Modify: `shared/domain/src/settings.rs`
- Modify: `shared/domain/src/catalog.rs`
- Modify: `shared/domain/src/events.rs`
- Test: `shared/domain/tests/domain_models.rs`

- [ ] **Step 1: Periksa dan perbarui `shared/domain/tests/domain_models.rs`**
  Hapus test `BackgroundMediaMode` yang usang dan pastikan `MediaAssetInfo` hanya menguji `video_url`.

- [ ] **Step 2: Hapus tipe dan field gambar background di `shared/domain/src/`**
  - `library.rs`: hapus `BackgroundMediaMode`, hapus `background_path` dari `InstallCard`, hapus `media_mode` dari `InstallDetails`, ubah `MediaAssetInfo` menjadi hanya `pub video_url: Option<String>`.
  - `settings.rs`: hapus `background_media_mode` dari `InstallSettings` dan `InstallSettingPatch`, hapus `default_background_mode` dari `GlobalSettings` dan `GlobalSettingsPatch`.
  - `catalog.rs`: pastikan `GameEntry` tidak memiliki field background image (`background_video_path` tetap ada).
  - `events.rs`: ubah `BackendEvent::GameMediaSynced` agar hanya membawa `install_id`, `game_id`, dan `video_path: Option<String>`.

- [ ] **Step 3: Verifikasi `shared/domain`**
  Jalankan: `cargo test -p dolphin-domain`
  Expected: PASS.

---

### Task 2: Bersihkan Backend Video-Only Sync (`backend/linux` & `backend/mock`)

**Files:**
- Modify: `backend/linux/src/media_cache.rs`
- Modify: `backend/linux/src/kuro_cdn.rs`
- Modify: `backend/linux/src/sophon.rs`
- Modify: `backend/linux/src/store.rs`
- Modify: `backend/linux/src/state.rs`
- Modify: `backend/linux/src/ops/library_ops.rs`
- Modify: `backend/linux/src/ops/runner_prefix_ops.rs`
- Modify: `backend/mock/src/lib.rs`
- Modify: `backend/mock/src/fixtures.rs`
- Test: `backend/linux/tests/media_cache.rs`, `backend/linux/tests/linux_backend_e2e.rs`, `backend/linux/tests/store_and_prefix.rs`

- [ ] **Step 1: Perbarui `media_cache.rs`, `kuro_cdn.rs`, dan `sophon.rs`**
  - `MediaCacheService::read_cached` & `CachedGameMedia` hanya mengelola `video_path: Option<PathBuf>`.
  - `sync_game_media` hanya mengunduh dan melakukan cache atomik untuk `video_url` (`background_video.*`), menghapus download gambar background.
  - `fetch_kuro_media` dan `fetch_hoyo_media` hanya mengembalikan `MediaAssetInfo { video_url }`.

- [ ] **Step 2: Perbarui `store.rs`, `state.rs`, `ops/*`, dan `backend/mock`**
  - Hapus `parse_media_mode`, `media_mode_to_str`, `default_media_mode_str`, serta field `background_path`, `background_media_mode`, `default_background_mode` dari model domain/persisted struct (tanpa `deny_unknown_fields` sehingga JSON lama tetap aman dibaca).
  - Perbarui `apply_cached_media_to_card`, `apply_cached_media_to_details`, `build_catalog`, dan event `GameMediaSynced` agar hanya mengirim `video_path`.

- [ ] **Step 3: Perbarui dan jalankan test backend**
  Jalankan: `cargo clippy -p dolphin-backend-linux -p dolphin-backend-mock --all-targets -- -D warnings && cargo test -p dolphin-backend-linux -p dolphin-backend-mock`
  Expected: PASS tanpa warning.

---

### Task 3: Rombak `BackgroundStage` Menjadi Pure Video Stage (`frontend/ui_shell`)

**Files:**
- Modify: `frontend/ui_shell/src/views/background_stage.rs`
- Modify: `frontend/ui_shell/src/assets/mod.rs`
- Modify: `frontend/ui_shell/src/views/mod.rs`
- Test: `frontend/ui_shell/tests/background_stage.rs`, `frontend/ui_shell/tests/navigation_and_lru.rs`

- [ ] **Step 1: Tulis unit/integration test untuk pure video `BackgroundStage`**
  - Test memverifikasi `set_background_video` menahan `previous_frame` (dari `video_frame` aktif sebelumnya) sementara video baru belum menghasilkan frame, dan tidak langsung memicu `transition_id` sebelum frame pertama video baru tersedia (atau langsung memicu jika sudah ada di `video_poster_cache`).
  - Test memverifikasi ketika `video_path` `None` atau file tidak ada, `BackgroundStage` tidak menampilkan gambar statis apa pun.

- [ ] **Step 2: Implementasikan `BackgroundStage` pure video**
  - Hapus `current_path`, `media_mode`, `cached_image`, `placeholder_image`, `cache: Arc<Mutex<BackgroundCache>>`, `set_background`, `load_texture`, `background_image_layer`, dan `background_placeholder_layer`.
  - Ganti konstruktor `BackgroundStage::new(cx: &mut Context<Self>)` dan method `set_background_video(&mut self, video_path: Option<String>, cx: &mut Context<Self>)`.
  - Saat frame pertama video baru didekode di `start_video_loop` (ketika `self.video_frame.is_none()`), simpan frame ke `video_poster_cache` dan naikkan `self.transition_id` tepat di momen tersebut agar *crossfade* langsung berjalan mulus dari `previous_frame` ke video baru.
  - Hapus `BackgroundCache` dari `assets/mod.rs` dan `resolve_background_asset_path` dari `views/mod.rs` (pertahankan `decode_and_downscale_image` bila masih digunakan oleh avatar/ikon).

- [ ] **Step 3: Jalankan test `background_stage` dan `navigation_and_lru`**
  Jalankan: `cargo test -p dolphin-ui-shell --test background_stage --test navigation_and_lru`
  Expected: PASS.

---

### Task 4: Bersihkan Wiring Frontend, Popups, Settings Panel & Verifikasi Penuh

**Files:**
- Modify: `frontend/ui_shell/src/views/root_shell.rs`
- Modify: `frontend/ui_shell/src/state/dispatcher.rs`
- Modify: `frontend/ui_shell/src/views/home_overlays/mod.rs`
- Modify: `frontend/ui_shell/src/popups/game_settings/mod.rs`
- Modify: `frontend/ui_shell/src/popups/game_settings/actions.rs`
- Modify: `frontend/ui_shell/src/popups/game_settings/tabs/general_and_launch.rs`
- Modify: `frontend/ui_shell/src/views/island_panels/settings_panel/mod.rs`
- Modify: `frontend/ui_shell/src/views/island_panels/settings_panel/sections.rs`
- Modify: `frontend/app/src/main.rs`
- Test: `frontend/ui_shell/tests/*.rs`, `frontend/app/tests/*.rs`

- [ ] **Step 1: Bersihkan `root_shell.rs`, `dispatcher.rs`, `home_overlays`, dan `frontend/app/src/main.rs`**
  - `root_shell.rs`: hapus parameter `BackgroundCache`, cukup ambil `video_path` dari `active_card` atau `active_catalog_entry`, lalu panggil `stage.set_background_video(video_path, cx)`.
  - `dispatcher.rs`: pada `BackendEvent::GameMediaSynced { install_id, game_id, video_path }`, perbarui hanya `background_video_path`.
  - `main.rs`: hapus inisialisasi `BackgroundCache`.

- [ ] **Step 2: Hapus kontrol toggle Video/Image dari `game_settings` dan `settings_panel`**
  - Hapus field `media_mode` dari `GameSettingsModal`, hapus opsi toggle mode di `general_and_launch.rs`, dan hapus section toggle default background mode di `settings_panel`.

- [ ] **Step 3: Perbarui fixture test frontend dan jalankan verifikasi penuh workspace**
  Jalankan: `cargo clippy --workspace --all-targets --all-features -- -D warnings && cargo test --workspace`
  Expected: 0 warning, seluruh test lulus 100%.
