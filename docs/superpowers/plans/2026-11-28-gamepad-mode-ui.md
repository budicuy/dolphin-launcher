# Gamepad Mode UI Implementation Plan

> **For agentic workers:** Mode eksekusi default untuk rencana ini adalah **Swarm-driven (`gemini-4-hydrogen-low` implementers + verifier `gemini-4-neon-high`)** mengikuti `superpowers:test-driven-development`, `superpowers:requesting-code-review`, dan `superpowers:verification-before-completion`. Setiap step menggunakan format checkbox (`- [ ]`).

**Goal:** Membangun **Gamepad Mode UI** bergaya konsol (PS5 × SteamOS Big Picture) untuk Dolphin Launcher dengan toggle manual di Settings, transisi Shared-Element Card-Expand Morph, Top Slide-Down Downloads Drawer, Left Slide-In Settings Sidebar Overlay, 100% ikon SVG vektor asli, metadata Overview lengkap, serta audio PS5 native (`A: PS5` + Cinematic `Play`).

**Architecture:** Menggunakan Pendekatan 1 (Dedicated `GamepadShell` + Reuse Total): `RootShell` beralih secara reaktif antara jalur Classic Desktop eksisting dan `GamepadShell` (`ui/src/gamepad_mode/`) berdasarkan `global_settings.gamepad_mode_ui`, sambil berbagi `BackgroundStage`, `DialogOverlay`, `DownloadGameModal`, `IslandDownloadsPanel`, `IslandSettingsPanel`, dan `GameSettingsModal` (mode embedded). State machine navigasi dipisah ke crate headless `crates/gamepad-ui-ctrl`, dan audio PS5 PCM pre-rendered dipisah ke `crates/ui-sfx`.

**Tech Stack:** Rust (Edition 2024), GPUI (`gpui-ce 0.3.0`), `rodio` (PCM playback non-blocking), `rust-embed`, `serde`/`serde_json`, `gilrs`, `chrono`.

**Spec:** `docs/superpowers/specs/2026-11-28-gamepad-mode-ui-design.md`

## Global Constraints

- **Zero Regresi Classic Desktop Mode:** `gamepad_mode_ui` default `false`; ketika `false`, seluruh jalur render dan interaksi Classic Desktop harus berjalan identik seperti sebelumnya (hanya menambah 2 toggle baru di `IslandSettingsPanel`).
- **Backward Compatibility `config.json`:** `PersistedGlobalSettings` wajib menggunakan `#[serde(default)]` (`gamepad_mode_ui = false`, `ui_sound_effects = true`) agar konfigurasi pengguna lama tidak rusak.
- **Design System Token Discipline:** NOL literal `hsla(`, `rgb(`, `rgba(`, atau `px(` di luar `components/src/tokens.rs`; seluruh ukuran, radius (`16px` kartu), scrim, dan durasi animasi (`360ms` morph, `300ms` drawer) wajib didefinisikan di `DesignTokens`.
- **100% Ikon SVG Vektor Asli:** Dilarang memakai emoji atau ikon berbasis teks di seluruh UI Gamepad Mode; seluruh ikon wajib berasal dari `assets/icons/*.svg`.
- **Ketepatan Visual Mockup v20:** Top-left bar 100% bersih tanpa logo/teks; Hero Caption di Home hanya ikon `64×64` + judul + deskripsi singkat; kartu carousel 16:10 hanya artwork + gradient + ikon + judul; Hero Banner di Detail hanya video/artwork + ikon & judul UPPERCASE; Action Bar Detail tanpa Shader Cache; tab `OVERVIEW` tanpa badge `Ready to Play` ganda dan tanpa kartu shortcut Shader/Verify/Performance.
- **Audio Profil Terkunci (`A: PS5` + Cinematic `Play`):** `move` (3 variasi mikro-pitch & stereo pan), `confirm` (PS5 Acoustic Glass `D4→A4`), `back` (PS5 mirror `E4→B3`, tanpa pitch-slide kartun), dan `play` (~1.45s sub-bass `44/88Hz` + stereo Sus2 pad + rising air). Harus otomatis silent no-op tanpa panic jika sistem tidak memiliki audio device.
- **Keamanan & Guard:** URL Official Link wajib divalidasi berawalan `https://` sebelum memanggil `xdg-open`; Uninstall wajib mempertahankan guard prefix `SHARED` dan toggle konfirmasi permanen wajib; Game Focus wajib tetap memblokir input gamepad & SFX saat game berjalan.
- **Quality Gates:** `cargo clippy --workspace --all-targets -- -D warnings` (0 warnings) dan `cargo test --workspace` (100% lulus) wajib hijau sebelum build rilis.

## Review Focus

1. **Uninstalasi game yang sedang dibuka di Detail Sheet:** Ketika pengguna mengonfirmasi uninstall di tab `UNINSTALL`, `LibraryEntity` menghapus install terkait — `GamepadShell` wajib otomatis menutup/collapse Detail Sheet tanpa panic index out-of-bounds atau referensi install basi. (Diuji di Task 6 & Task 9.)
2. **Library kosong (0 game terinstal) & game impor/custom tanpa manifest:** Carousel harus tetap valid dengan fokus langsung pada kartu `+ Add / Import Game`, dan tab `OVERVIEW` pada game custom menampilkan fallback `—` serta menyembunyikan tombol Official Link kosong. (Diuji di Task 6 & Task 8.)
3. **Konflik tombol `B`/`Esc` dan `LB`/`RB` saat editing teks atau dialog konfirmasi inline aktif:** Menekan `B`/`Esc` saat mengetik di `TextInput` atau saat overlay konfirmasi `pending_shader_clear` / `pending_quality_download` / `pending_pack_removal` aktif tidak boleh men-collapse Detail Sheet atau menutup Settings Drawer — harus keluar dari edit/konfirmasi terlebih dahulu. (Diuji di Task 6 & Task 7.)
4. **URL Official Link berbahaya/malformed pada manifest eksternal:** Skema non-HTTPS (`file://`, `javascript:`, `http://`, atau flag injeksi `--...`) wajib ditolak sebelum dieksekusi oleh `xdg-open`. (Diuji di Task 8.)
5. **Lingkungan tanpa audio device / pemanggilan SFX cepat beruntun:** `UiSfxEngine` pada lingkungan headless/CI tidak boleh panic atau memblokir UI thread, dan sintesis PCM harus bebas `NaN`/`Inf` dengan puncak dalam `[-1.0, 1.0]`. (Diuji di Task 5.)

---

## Pemetaan Gelombang Swarm (Kepemilikan File Non-Tumpang-Tindih)

- **Wave 1 (Paralel):** Task 1, Task 2, Task 3
- **Wave 2 (Paralel):** Task 4 (butuh Task 1, 3), Task 5 (independen)
- **Wave 3 (Paralel):** Task 6 (butuh Task 1, 5), Task 7 (butuh Task 1, 2)
- **Wave 4:** Task 8 (butuh Task 2, 5, 6, 7)
- **Wave 5:** Task 9 (butuh Task 4, 8)
- **Wave 6 (Verifikasi Read-Only):** Verifier `gemini-4-neon-high`

---

### Task 1: Domain Settings, Overview Metadata, Poster Path, Storage & Manifests

**Files:**
- Modify: `crates/domain/src/settings.rs`
- Modify: `crates/domain/src/library.rs`
- Modify: `crates/domain/src/catalog.rs`
- Modify: `crates/domain/src/lib.rs`
- Modify: `crates/domain/tests/domain_models.rs`
- Modify: `crates/storage/src/store.rs`
- Modify: `crates/storage/tests/storage_ops.rs`
- Modify: `crates/game-manifest/src/lib.rs`
- Modify: `crates/game-import/src/lib.rs`
- Modify: `manifests/genshin.json`
- Modify: `manifests/hsr.json`
- Modify: `manifests/zzz.json`
- Modify: `manifests/wuwa.json`
- Modify: `crates/launcher-settings/src/lib.rs`
- Modify: `crates/app-state/src/dispatcher.rs` (update struct literal `GlobalSettings`/`InstallCard`/`GameEntry` di tests)
- Modify: `crates/app-state/src/library.rs` (update struct literal `InstallCard`/`GameEntry` di tests)
- Modify: `crates/home-stage/src/overlays.rs` (update struct literal `InstallCard` di tests)
- Modify: `crates/home-stage/src/sidebar.rs` (update struct literal `InstallCard`/`GameEntry` di tests)
- Modify: `ui/src/home_stage/home_overlays.rs` (update struct literal `InstallCard` pada `synthetic_card`)
- Modify: `ui/tests/common/mod.rs` (update struct literal `InstallCard`)
- Modify: `ui/tests/store_and_assets.rs` (update struct literal `GlobalSettings`/`InstallCard`/`GameEntry`)

**Interfaces:**
- Consumes: struct eksisting `GlobalSettings`, `GlobalSettingsPatch`, `GameEntry`, `InstallCard`, `GameManifestSpec`, `PersistedGlobalSettings`, `LauncherSettingsState`.
- Produces:
  - `GlobalSettings { ..., pub gamepad_mode_ui: bool, pub ui_sound_effects: bool }` (default: `false`, `true`)
  - `GlobalSettingsPatch { ..., pub gamepad_mode_ui: Option<bool>, pub ui_sound_effects: Option<bool> }`
  - `GameOfficialLinks { pub website: Option<String>, pub youtube: Option<String>, pub discord: Option<String>, pub instagram: Option<String> }`
  - `GameOverviewMetadata { pub publisher: Option<String>, pub release_date: Option<String>, pub latest_update: Option<String>, pub text_languages: Vec<String>, pub audio_languages: Vec<String>, pub links: GameOfficialLinks }` (re-exported di `dolphin_domain`)
  - `GameManifestSpec { ..., pub overview: GameOverviewMetadata }`
  - `GameEntry { ..., pub poster_image_path: Option<String>, pub overview: GameOverviewMetadata }`
  - `InstallCard { ..., pub poster_image_path: Option<String> }`
  - `PersistedGlobalSettings` fields `gamepad_mode_ui` & `ui_sound_effects` dengan serde default backward-compatible
  - `SettingsSyncDiff { ..., pub gamepad_mode_ui: Option<bool>, pub ui_sound_effects: Option<bool> }`
  - `LauncherSettingsState::gamepad_mode_ui(&self) -> bool`, `ui_sound_effects(&self) -> bool`, `set_gamepad_mode_ui(&mut self, enabled: bool) -> Option<GlobalSettingsPatch>`, `set_ui_sound_effects(&mut self, enabled: bool) -> Option<GlobalSettingsPatch>`

- [ ] **Step 1: Tulis failing tests di `crates/storage/tests/storage_ops.rs`, `crates/game-manifest/src/lib.rs`, dan `crates/launcher-settings/src/lib.rs`**

Tambahkan test:
1. `test_legacy_global_settings_defaults_gamepad_ui_false_and_sfx_true`: deserialize JSON `{}` ke `PersistedGlobalSettings` lalu pastikan `to_domain().gamepad_mode_ui == false` dan `to_domain().ui_sound_effects == true`, serta round-trip nilai `(true, false)` tetap terjaga.
2. `test_builtin_manifests_include_overview_metadata`: muat `builtin_game_manifests()` dan pastikan keempat game (`genshin`, `hsr`, `zzz`, `wuwa`) memiliki `overview.publisher.is_some()`, `overview.release_date.is_some()`, `!overview.text_languages.is_empty()`, `!overview.audio_languages.is_empty()`, dan `overview.links.website.is_some()`. Tambahkan juga test parsing manifest JSON tanpa field `overview` menghasilkan `GameOverviewMetadata::default()`.
3. `test_launcher_settings_gamepad_and_sfx_patches_and_diff`: verifikasi `set_gamepad_mode_ui(true)` dan `set_ui_sound_effects(false)` menghasilkan `GlobalSettingsPatch` yang sesuai, idempoten saat nilai sama, dan terdeteksi oleh `compute_settings_sync_diff`.

- [ ] **Step 2: Jalankan test untuk memastikan gagal**

Run: `cargo test -p dolphin-storage -p dolphin-game-manifest -p dolphin-launcher-settings`
Expected: FAIL (compile error karena field/method belum didefinisikan).

- [ ] **Step 3: Implementasikan perubahan pada `domain`, `storage`, `game-manifest`, `manifests/*.json`, dan `launcher-settings`**

- Tambahkan `gamepad_mode_ui: bool` (`false`) & `ui_sound_effects: bool` (`true`) pada `GlobalSettings`, `GlobalSettingsPatch`, `PersistedGlobalSettings` (`#[serde(default)]` & `#[serde(default = "default_ui_sound_effects")]`), `SettingsSyncDiff`, dan `LauncherSettingsState`.
- Tambahkan `GameOfficialLinks`, `GameOverviewMetadata`, `overview`, dan `poster_image_path` pada `crates/domain/src/{library.rs,catalog.rs,lib.rs}` (perbarui seluruh konstruktor internal di workspace crate yang disentuh Task 1, termasuk `InstallCard::test_stub`).
- Tambahkan blok `overview` resmi akurat (publisher, release_date, latest_update, text_languages, audio_languages, links: website/youtube/discord/instagram berawalan `https://`) pada `manifests/{genshin,hsr,zzz,wuwa}.json` dan parsing opsional di `crates/game-manifest/src/lib.rs`.

- [ ] **Step 4: Jalankan test dan clippy untuk crate milik Task 1**

Run: `cargo test -p dolphin-domain -p dolphin-storage -p dolphin-game-manifest -p dolphin-launcher-settings && cargo clippy -p dolphin-domain -p dolphin-storage -p dolphin-game-manifest -p dolphin-launcher-settings --all-targets -- -D warnings`
Expected: PASS dengan 0 warnings.

---

### Task 2: Design Tokens & Embedded Real Vector SVG Icons

**Files:**
- Modify: `components/src/tokens.rs`
- Create: `assets/icons/globe.svg`
- Create: `assets/icons/youtube.svg`
- Create: `assets/icons/discord.svg`
- Create: `assets/icons/instagram.svg`
- Create: `assets/icons/shield-check.svg`
- Create: `assets/icons/sliders.svg`
- Create: `assets/icons/gamepad.svg`
- Create: `assets/icons/volume-2.svg`
- Create: `assets/icons/volume-x.svg`
- Create: `assets/icons/external-link.svg`
- Create: `assets/icons/clock.svg`
- Create: `assets/icons/layers.svg`
- Create: `assets/icons/hard-drive.svg`

**Interfaces:**
- Consumes: pola `RootPalette`, `ScaleTokens`, `RadiusTokens`, `ColorTokens`, `MotionTokens` di `components/src/tokens.rs`.
- Produces:
  - `RootPalette`: `RADIUS_CARD_GAMEPAD_PX = 16.0`, `ANIM_CARD_MORPH_MS = 360`, `ANIM_DRAWER_SLIDE_MS = 300`, scrim/sheet surface constants untuk Gamepad Mode.
  - `RadiusTokens`: `pub card_gamepad_px: f32` + `pub const fn card_gamepad(self) -> Pixels` (`16.0`).
  - `ScaleTokens` (semua `*_px: f32` + `const fn ...() -> Pixels`):
    - `gamepad_card_width` (`248.0`), `gamepad_card_height` (`155.0`)
    - `gamepad_card_focused_width` (`356.0`), `gamepad_card_focused_height` (`222.0`)
    - `gamepad_card_gap` (`18.0`), `gamepad_hero_icon` (`64.0`)
    - `gamepad_detail_icon` (`52.0`), `gamepad_action_icon_btn` (`44.0`)
    - `gamepad_settings_drawer_width` (`420.0`), `gamepad_downloads_drawer_max_height` (`460.0`)
    - `gamepad_topbar_height` (`56.0`), `gamepad_detail_sheet_min_height` (`380.0`)
  - `ColorTokens`: `bg_gamepad_sheet`, `bg_gamepad_drawer`, `bg_gamepad_card`, `bg_gamepad_scrim_bottom`, `border_gamepad_card_focus`.
  - `MotionTokens`: `card_morph_ms: u64` + `pub const fn card_morph(self) -> Duration`, `drawer_slide_ms: u64` + `pub const fn drawer_slide(self) -> Duration`.
  - 13 file SVG vektor asli berformat Lucide (`viewBox="0 0 24 24"`, `stroke="currentColor"`, `fill="none"` atau brand fill konsisten dengan `assets/icons/` eksisting).

- [ ] **Step 1: Tulis failing unit test di `components/src/tokens.rs`**

Tambahkan `#[cfg(test)]` test `gamepad_mode_tokens_expose_expected_geometry_and_motion` yang memverifikasi:
- `t.radius.card_gamepad_px == 16.0`
- `t.scale.gamepad_card_width_px == 248.0` & `t.scale.gamepad_card_focused_width_px == 356.0`
- `t.scale.gamepad_card_height_px == 155.0` & `t.scale.gamepad_card_focused_height_px == 222.0`
- `t.scale.gamepad_settings_drawer_width_px == 420.0`
- `t.motion.card_morph() == Duration::from_millis(360)`
- `t.motion.drawer_slide() == Duration::from_millis(300)`

- [ ] **Step 2: Jalankan test untuk memastikan gagal**

Run: `cargo test -p dolphin-components gamepad_mode_tokens`
Expected: FAIL karena field/method token baru belum ada.

- [ ] **Step 3: Tambahkan token di `components/src/tokens.rs` dan buat 13 file SVG di `assets/icons/`**

Pastikan seluruh nilai berasal dari `RootPalette` dan skala responsif mengikuti pola `ScaleTokens` eksisting. Pastikan 13 file SVG valid XML, menggunakan `viewBox="0 0 24 24"`, dan ringan (<1 KB tiap file).

- [ ] **Step 4: Jalankan test & clippy untuk `dolphin-components`**

Run: `cargo test -p dolphin-components && cargo clippy -p dolphin-components --all-targets -- -D warnings`
Expected: PASS dengan 0 warnings.

---

### Task 3: Media Poster Cache Extension (`crates/media-cache`)

**Files:**
- Modify: `crates/media-cache/src/lib.rs`

**Interfaces:**
- Consumes: `MediaAssetInfo`, `GameManifestSpec`, `MediaCacheService`.
- Produces:
  - `CachedGameMedia { pub video_path: Option<PathBuf>, pub image_path: Option<PathBuf> }`
  - `MediaCacheService::read_cached(&self, game_id: &str) -> CachedGameMedia`: mengisi `video_path` (video atau fallback gambar seperti perilaku lama) DAN mengisi `image_path` (file gambar statis ter-cache `background_image.{webp,jpg,png}` jika ada).
  - `MediaCacheService::sync_media_staged(...)`: mengunduh `image_url` ke `background_image.<ext>` **sekalipun `video_url` juga ada** (tidak lagi `else if` saling eksklusif!), tetap mempertahankan pembersihan video lama bila provider pindah ke gambar statis, dan memanggil `on_update` saat `video_path` maupun `image_path` tersedia/diperbarui.

- [ ] **Step 1: Tulis failing unit tests di `crates/media-cache/src/lib.rs`**

Tambahkan test:
1. `read_cached_returns_both_video_and_image_paths_when_present`: buat direktori temp berisi `background_video.mp4` + `background_image.webp` + `media.json`, pastikan `read_cached` mengembalikan `video_path.is_some()` dan `image_path.is_some()` yang masing-masing menunjuk ke file tepat.
2. `read_cached_keeps_video_fallback_to_image_when_only_image_exists`: pastikan saat hanya ada `background_image.webp`, `video_path` tetap menunjuk ke `background_image.webp` (backward-compatible untuk `BackgroundStage`) dan `image_path` juga menunjuk ke `background_image.webp`.

- [ ] **Step 2: Jalankan test untuk memastikan gagal**

Run: `cargo test -p dolphin-media-cache`
Expected: FAIL karena `CachedGameMedia.image_path` belum ada.

- [ ] **Step 3: Implementasikan `image_path` di `CachedGameMedia`, `read_cached`, dan `sync_media_staged`**

Pastikan saat `asset_info.image_url` tersedia bersamaan dengan `asset_info.video_url`, keduanya diunduh & disimpan ke `media.json` (`video_url`/`video_file` dan `image_url`/`image_file`) tanpa menghapus video saat video juga ada.

- [ ] **Step 4: Jalankan test & clippy untuk `dolphin-media-cache`**

Run: `cargo test -p dolphin-media-cache && cargo clippy -p dolphin-media-cache --all-targets -- -D warnings`
Expected: PASS dengan 0 warnings.

---

### Task 4: Backend Wiring untuk Settings Baru, Overview Metadata, & Poster Path

**Files:**
- Modify: `crates/backend-linux/src/ops/runner_prefix_ops.rs`
- Modify: `crates/backend-linux/src/state.rs`
- Modify: `crates/backend-linux/src/ops/download_ops.rs`
- Modify: `crates/backend-linux/src/ops/library_ops.rs` (hanya jika `InstallCard` / `GameEntry` dikonstruksi di sini)
- Modify: `crates/backend-linux/src/lib.rs` (hanya jika `InstallCard` / `GameEntry` dikonstruksi di sini)

**Interfaces:**
- Consumes: Task 1 (`GlobalSettings`, `GlobalSettingsPatch`, `GameOverviewMetadata`, `InstallCard.poster_image_path`, `GameEntry.poster_image_path`, `GameEntry.overview`) dan Task 3 (`CachedGameMedia.image_path`).
- Produces:
  - `update_global_settings` memproses `patch.gamepad_mode_ui` & `patch.ui_sound_effects`, menyimpan atomik, dan memancarkan `BackendEvent::GlobalSettingsUpdated`.
  - `build_catalog_for_cards` menyalin `spec.overview` ke setiap `GameEntry.overview` dan `cached.image_path` ke `poster_image_path` pada `InstallCard` & `GameEntry`.
  - Callback `sync_media_staged` di `download_ops.rs` memperbarui `poster_image_path` secara reaktif saat poster selesai diunduh.

- [ ] **Step 1: Tulis failing unit tests di `crates/backend-linux/src/state.rs` dan `crates/backend-linux/src/ops/runner_prefix_ops.rs`**

Tambahkan test:
1. `build_catalog_for_cards_populates_manifest_overview_metadata`: panggil `build_catalog_for_cards` dengan `GameManifestRegistry::from_builtin()` dan pastikan entri `wuwa` / `genshin` / `hsr` / `zzz` memiliki `overview.publisher.is_some()` dan `overview.links.website.is_some()`.
2. `update_global_settings_persists_gamepad_mode_ui_and_ui_sound_effects`: kirim patch `gamepad_mode_ui: Some(true), ui_sound_effects: Some(false)` ke backend test temp-dir, pastikan tersimpan ke disk dan termuat kembali dengan nilai yang sama.

- [ ] **Step 2: Jalankan test untuk memastikan gagal**

Run: `cargo test -p dolphin-backend-linux`
Expected: FAIL (compile error atau assertion failure karena field baru belum disambungkan).

- [ ] **Step 3: Sambungkan wiring di `crates/backend-linux`**

- Terapkan `patch.gamepad_mode_ui` dan `patch.ui_sound_effects` di `runner_prefix_ops.rs`.
- Isi `overview` & `poster_image_path` pada `build_catalog_for_cards` dan seluruh konstruktor `InstallCard`/`GameEntry` di `backend-linux`.
- Perbarui handler `sync_media_staged` di `download_ops.rs` agar meneruskan `cached.image_path` ke `poster_image_path`.

- [ ] **Step 4: Jalankan test & clippy untuk `dolphin-backend-linux` (dan pastikan `crates/app-state` & `crates/home-stage` tetap hijau)**

Run: `cargo test -p dolphin-backend-linux -p dolphin-app-state -p dolphin-home-stage && cargo clippy -p dolphin-backend-linux -p dolphin-app-state -p dolphin-home-stage --all-targets -- -D warnings`
Expected: PASS dengan 0 warnings.

---

### Task 5: Native PS5 Console Audio SFX Engine (`crates/ui-sfx`)

**Files:**
- Modify: `Cargo.toml` (tambahkan member `"crates/ui-sfx"`, workspace dependency `dolphin-ui-sfx`, dan `rodio = { version = "0.20", default-features = false }`)
- Create: `crates/ui-sfx/Cargo.toml`
- Create: `crates/ui-sfx/src/lib.rs`
- Create: `crates/ui-sfx/src/synth.rs`

**Interfaces:**
- Consumes: `rodio` (PCM `SamplesBuffer`, `OutputStream`, `Sink`).
- Produces (`dolphin_ui_sfx`):
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum UiSfxKind { Move, Confirm, Back, Play }`
  - `pub struct UiSfxEngine` (`Send + Sync`, thread-safe):
    - `pub fn new(enabled: bool) -> Self` (membuka thread audio background non-blocking; otomatis silent no-op jika tidak ada audio device)
    - `pub fn noop() -> Self` (khusus unit/headless test)
    - `pub fn set_enabled(&self, enabled: bool)`
    - `pub fn is_enabled(&self) -> bool`
    - `pub fn play(&self, kind: UiSfxKind)` (non-blocking `try_send`; `Move` merotasi 3 variasi mikro-pitch & stereo pan)
  - `pub fn synthesize_clip(kind: UiSfxKind, move_variant: usize) -> Vec<f32>` (stereo interleaved 48 kHz; profil terkunci **A: PS5 Acoustic Glass** + **Cinematic `Play`** ~1.45s dari mockup v20)

- [ ] **Step 1: Buat kerangka `crates/ui-sfx` + daftarkan di `Cargo.toml` dan tulis failing tests di `crates/ui-sfx/src/lib.rs`**

Tambahkan unit tests:
1. `synthesized_clips_are_finite_non_empty_and_within_headroom`: panggil `synthesize_clip` untuk `Move` (varian 0, 1, 2), `Confirm`, `Back`, dan `Play`; pastikan panjang stereo genap, `Play` berdurasi ≥ 1.2 detik (`>= 48000 * 2 * 1.2`), semua sampel `is_finite()`, RMS > `0.001` (tidak sunyi), dan `abs() <= 1.0`.
2. `move_variants_produce_distinct_waveforms`: pastikan varian 0, 1, 2 dari `Move` menghasilkan buffer berbeda (rotasi mikro-pitch/pan).
3. `noop_engine_toggles_enabled_and_never_panics_on_rapid_playback`: pastikan `UiSfxEngine::noop()` aman dipanggil ratusan kali beruntun untuk semua `UiSfxKind` dalam keadaan enabled & disabled.

- [ ] **Step 2: Jalankan test untuk memastikan gagal**

Run: `cargo test -p dolphin-ui-sfx`
Expected: FAIL (belum diimplementasikan).

- [ ] **Step 3: Implementasikan DSP profil `A: PS5` + Cinematic `Play` di `synth.rs` dan playback non-blocking di `lib.rs`**

Porting parameter DSP v20 ke pure Rust 48 kHz stereo:
- Stereo 660 ms concert hall IR + 16 ms pre-delay + early reflections (`17/29/43/61 ms`), HP 110 Hz, LP 1750 Hz.
- Master chain: low-shelf 140 Hz (+3.2 dB), de-harsh peaking dip 3.2 kHz (-3.8 dB), transparent soft peak limiter (-3 dB) agar dynamic range tetap luas dan bebas clipping.
- `Move` (varian `[0.975, 1.0, 1.028]` & pan `[-0.12, 0.0, 0.12]`): sub cushion `108→60 Hz` + glass droplet `293.66 Hz` + silk harmonic `440 Hz` + breathy air.
- `Confirm` (Profil A: PS5): tight body `136→66 Hz` + soft impulse `780 Hz` + pure open-fifth `293.66 Hz` → `440.00 Hz` + silk `587.33 Hz` + air swell.
- `Back` (Profil A: PS5): quiet mirror `112→62 Hz` + soft impulse `520 Hz` + steady damped `329.63 Hz` → `246.94 Hz` (tanpa pitch bend kartun) + receding air.
- `Play` (Cinematic ~1.45s): weighted impulse + chest drop `118→46 Hz` + sub sustain `44/88 Hz` + stereo detuned Sus2 pad (`D3/A3/D4/E4/A4/D5`) dengan sweeping LP filter + rising stereo air whoosh `160→1120 Hz`.
- Pre-render semua 6 buffer sekali di background audio thread agar startup UI tetap instan (0 ms blocking pada main thread!).

- [ ] **Step 4: Jalankan test & clippy untuk `dolphin-ui-sfx`**

Run: `cargo test -p dolphin-ui-sfx && cargo clippy -p dolphin-ui-sfx --all-targets -- -D warnings`
Expected: PASS dengan 0 warnings.

---

### Task 6: Headless Gamepad UI State Machine (`crates/gamepad-ui-ctrl`)

**Files:**
- Modify: `Cargo.toml` (tambahkan member `"crates/gamepad-ui-ctrl"` dan workspace dependency `dolphin-gamepad-ui-ctrl`)
- Create: `crates/gamepad-ui-ctrl/Cargo.toml`
- Create: `crates/gamepad-ui-ctrl/src/lib.rs`

**Interfaces:**
- Consumes: `dolphin_domain::ButtonType`, `dolphin_gamepad::{Direction, GamepadCommand}`, `dolphin_ui_sfx::UiSfxKind`.
- Produces (`dolphin_gamepad_ui_ctrl`):
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)] pub enum GamepadSurface { #[default] Home, Detail, DownloadsDrawer, SettingsDrawer }`
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)] pub enum CardMorphPhase { #[default] Closed, Expanding, Open, Collapsing }`
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)] pub enum GamepadDetailTab { #[default] Overview, Launch, Compatibility, Shader, Manage, Uninstall }` (`ALL: [Self; 6]`, `label(self) -> &'static str`, `next(self)`, `prev(self)`)
  - `#[derive(Debug, Clone, PartialEq, Eq)] pub enum GamepadUiEffect { None, SelectCard(usize), OpenAddGameModal, EnterDetail { card_idx: usize }, CollapseDetail, SwitchDetailTab(GamepadDetailTab), TriggerPrimaryAction, OpenGameFolder, OpenDownloadsDrawer, CloseDownloadsDrawer, OpenSettingsDrawer, CloseSettingsDrawer, DelegateToEmbeddedSettings(GamepadCommand), DelegateToDownloads(GamepadCommand), DelegateToSettings(GamepadCommand) }`
  - `pub struct GamepadActionResult { pub effect: GamepadUiEffect, pub sfx: Option<UiSfxKind> }`
  - `pub struct GamepadUiController`:
    - `pub fn new() -> Self`
    - `pub fn surface(&self) -> GamepadSurface`
    - `pub fn morph_phase(&self) -> CardMorphPhase`
    - `pub fn focused_index(&self) -> usize` (indeks `0..game_count` = kartu game; indeks `game_count` = kartu `+ Add / Import Game`)
    - `pub fn is_add_card_focused(&self, game_count: usize) -> bool`
    - `pub fn active_detail_tab(&self) -> GamepadDetailTab`
    - `pub fn sync_game_count(&mut self, game_count: usize, opened_install_still_exists: bool)` (clamp index & auto-collapse jika game yang dibuka baru saja di-uninstall!)
    - `pub fn set_focused_index(&mut self, idx: usize, game_count: usize) -> Option<UiSfxKind>`
    - `pub fn enter_detail(&mut self, game_count: usize) -> GamepadActionResult`
    - `pub fn begin_collapse_detail(&mut self) -> GamepadActionResult`
    - `pub fn finish_morph_animation(&mut self)`
    - `pub fn set_detail_tab(&mut self, tab: GamepadDetailTab) -> Option<UiSfxKind>`
    - `pub fn toggle_downloads_drawer(&mut self, open: bool) -> GamepadActionResult`
    - `pub fn toggle_settings_drawer(&mut self, open: bool) -> GamepadActionResult`
    - `pub fn primary_cta_sfx(button_type: ButtonType) -> UiSfxKind` (`ButtonType::Launch => UiSfxKind::Play`, selainnya `UiSfxKind::Confirm`)
    - `pub fn handle_command(&mut self, cmd: GamepadCommand, game_count: usize, embedded_capturing_back: bool) -> GamepadActionResult`

- [ ] **Step 1: Buat kerangka `crates/gamepad-ui-ctrl` + daftarkan di `Cargo.toml` dan tulis failing unit tests**

Tambahkan unit tests yang mencakup seluruh alur & Review Focus:
1. `empty_library_focuses_add_card_and_confirm_opens_add_modal`: saat `game_count == 0`, `focused_index() == 0`, `is_add_card_focused(0) == true`, `Confirm` menghasilkan `OpenAddGameModal` + `Some(UiSfxKind::Confirm)`.
2. `carousel_navigation_clamps_bounds_and_emits_move_sfx_only_on_change`: `Right`/`Left` bergerak di `0..=game_count`, batas kiri/kanan tidak memancarkan SFX ganda.
3. `detail_morph_lifecycle_and_six_tab_switching`: `Confirm` pada kartu game → `Expanding` (`UiSfxKind::Confirm`) → `finish_morph_animation()` → `Open`; `NextTab`/`PrevTab` memutar seluruh 6 tab (`Overview..Uninstall`) dengan `UiSfxKind::Move`; `Back` saat `embedded_capturing_back == false` → `Collapsing` (`UiSfxKind::Back`).
4. `embedded_capturing_back_delegates_before_collapsing_detail`: saat di Detail tab non-Overview dan `embedded_capturing_back == true` (sedang edit teks atau konfirmasi inline terbuka), `Back` menghasilkan `DelegateToEmbeddedSettings(GamepadCommand::Back)` dan TIDAK men-collapse Detail!
5. `sync_game_count_auto_collapses_when_opened_install_removed`: saat `surface == Detail` dan `opened_install_still_exists == false`, `sync_game_count` mereset ke `Home` / `Closed` dan meng-clamp `focused_index` dengan aman.
6. `primary_cta_sfx_uses_play_only_for_launch`: `ButtonType::Launch` → `UiSfxKind::Play`; `Update`/`Download`/`Resume`/`Pause`/`Queued` → `UiSfxKind::Confirm`.
7. `drawers_open_close_mutually_exclusive_and_emit_confirm_back_sfx`: membuka `DownloadsDrawer` menutup `SettingsDrawer` dan sebaliknya; `Back` saat tidak menangkap edit menutup drawer dengan `UiSfxKind::Back`.

- [ ] **Step 2: Jalankan test untuk memastikan gagal**

Run: `cargo test -p dolphin-gamepad-ui-ctrl`
Expected: FAIL (belum diimplementasikan).

- [ ] **Step 3: Implementasikan `GamepadUiController` di `crates/gamepad-ui-ctrl/src/lib.rs`**

Tulis reducer yang bersih, deterministik, tanpa panic/overflow.

- [ ] **Step 4: Jalankan test & clippy untuk `dolphin-gamepad-ui-ctrl`**

Run: `cargo test -p dolphin-gamepad-ui-ctrl && cargo clippy -p dolphin-gamepad-ui-ctrl --all-targets -- -D warnings`
Expected: PASS dengan 0 warnings.

---

### Task 7: Persiapan Reuse Panel Eksisting (`IslandSettingsPanel`, `IslandDownloadsPanel`, `GameSettingsModal` Embedded Mode)

**Files:**
- Modify: `ui/src/dynamic_island/panels/settings_panel/mod.rs`
- Modify: `ui/src/dynamic_island/panels/settings_panel/sections.rs`
- Modify: `ui/src/dynamic_island/panels/downloads_panel.rs`
- Modify: `ui/src/popups/game_settings/mod.rs`
- Modify: `ui/src/popups/game_settings/actions.rs`

**Interfaces:**
- Consumes: Task 1 (`GlobalSettings.gamepad_mode_ui`, `ui_sound_effects`, `LauncherSettingsState`), Task 2 (`DesignTokens`, SVG icons).
- Produces:
  - `IslandSettingsPanel`:
    - Tambah `SettingsPanelFocusTarget::GamepadModeUi` dan `SettingsPanelFocusTarget::UiSoundEffects`.
    - Tambah 2 `Entity<ToggleSwitch>` (`gamepad_mode_ui_toggle`, `ui_sound_effects_toggle`) di bagian atas Settings ("Interface & Audio") yang memanggil `backend.update_global_settings(...)` secara reaktif dan sinkron dengan `SessionEntity`.
  - `IslandDownloadsPanel`:
    - Ganti copy empty-state yang menyebut `"sidebar"` menjadi copy netral yang cocok untuk Classic maupun Gamepad Mode (`"Select a game from your library to install or update."`).
  - `GameSettingsModal`:
    - `pub fn set_embedded_mode(&mut self, embedded: bool, cx: &mut Context<Self>)`
    - `pub fn set_active_tab(&mut self, tab: GameSettingTab, cx: &mut Context<Self>)`
    - `pub fn is_capturing_back(&self) -> bool` (mengembalikan `true` jika `self.is_editing_text() || self.has_confirmation_overlay()`)
    - `pub fn trigger_verify_repair(&mut self, scope: VerifyScope, cx: &mut Context<Self>)`
    - `pub fn trigger_open_install_dir(&mut self, cx: &mut Context<Self>)`
    - Di `Render::render`: bila `self.embedded_mode == true`, render hanya body tab aktif (scrollable) + footer ringkas `Save Settings` (pada tab `Launch` / `Compatibility`) + **tetap merender 3 overlay konfirmasi inline** (`pending_shader_clear`, `pending_quality_download`, `pending_pack_removal`) di atas area sheet — tanpa `ModalBackdrop`, tanpa `PopupFrame`, dan tanpa tab bar 5-tab luar.
    - Di `handle_gamepad_command` & `focus_targets_for_active_tab`: bila `self.embedded_mode == true`, kecualikan `Tab(_)` dan `Close`, dan kembalikan `false` untuk `PrevTab`/`NextTab` (atau `Back` ketika `!self.is_capturing_back()`) agar `GamepadShell` yang menanganinya.

- [ ] **Step 1: Tulis failing unit tests di `ui/src/dynamic_island/panels/settings_panel/mod.rs` dan `ui/src/popups/game_settings/mod.rs`**

Tambahkan unit tests:
1. `settings_focus_targets_include_gamepad_mode_and_ui_sfx`: verifikasi `SettingsPanelFocusTarget::GamepadModeUi` dan `UiSoundEffects` ada dalam daftar target fokus navigasi.
2. `game_settings_embedded_mode_excludes_outer_tab_and_close_targets`: verifikasi helper daftar fokus pada embedded mode tidak menyertakan `SettingsFocusTarget::Tab(_)` maupun `SettingsFocusTarget::Close`, serta `is_capturing_back()` bernilai `true` saat `edit_state.is_editing()` atau saat overlay konfirmasi aktif.

- [ ] **Step 2: Jalankan test untuk memastikan gagal**

Run: `cargo test -p dolphin-ui settings_focus_targets_include_gamepad_mode_and_ui_sfx`
Expected: FAIL.

- [ ] **Step 3: Implementasikan 2 toggle di `IslandSettingsPanel`, pembaruan copy `IslandDownloadsPanel`, dan `embedded_mode` di `GameSettingsModal`**

Patuhi 100% aturan token: ZERO raw `hsla(`/`rgb(`/`rgba(`/`px(`.

- [ ] **Step 4: Jalankan test & clippy untuk `dolphin-ui`**

Run: `cargo test -p dolphin-ui && cargo clippy -p dolphin-ui --all-targets -- -D warnings`
Expected: PASS dengan 0 warnings.

---

### Task 8: Implementasi `GamepadShell` & Seluruh Komponen Gamepad Mode UI (`ui/src/gamepad_mode/`)

**Files:**
- Modify: `ui/Cargo.toml` (tambahkan `dolphin-ui-sfx = { workspace = true }`, `dolphin-gamepad-ui-ctrl = { workspace = true }`)
- Modify: `ui/src/lib.rs` (ekspor `pub mod gamepad_mode;`)
- Create: `ui/src/gamepad_mode/mod.rs` (`GamepadShell` orchestrator, state sync, `handle_gamepad_command`, keyboard handler, `UiSfxEngine` wiring, auto-collapse saat install dihapus)
- Create: `ui/src/gamepad_mode/top_bar.rs` (Top-right ONLY cluster: `Downloads` chip + badge, `Settings` chip, live `HH:MM` clock; top-left 100% kosong)
- Create: `ui/src/gamepad_mode/poster_cache.rs` (decode & LRU cache gambar poster 16:10 untuk kartu carousel dari `poster_image_path` / fallback frame video / ikon)
- Create: `ui/src/gamepad_mode/home_carousel.rs` (Hero Caption = ikon `64×64` + judul + deskripsi singkat saja; 1 baris Wide Poster Cards 16:10 `248×155` → `356×222` + kartu `+ Add / Import Game` di akhir; nol badge versi / teks CTA di kartu)
- Create: `ui/src/gamepad_mode/overview_tab.rs` (Tab `OVERVIEW`: deskripsi game, metadata Publisher / Release Date / Latest Update / Installed Version / Install Size, Interface & Text Languages, Audio / Voice-Over Support, Official Links `Official Web` / `YouTube` / `Discord` / `Instagram` dengan ikon SVG real + validasi ketat `https://` sebelum `xdg-open`; nol `Ready to Play` ganda, nol quick-action cards)
- Create: `ui/src/gamepad_mode/detail_morph.rs` (Shared-Element Card-Expand Morph animation `360ms ease_out_quint` dari rect kartu ke fullscreen: Hero Banner ~46% atas dengan ikon & judul UPPERCASE saja + Detail Overlay Sheet ~54% bawah dengan Top Action Bar tanpa Shader Cache + 6 centered pill tabs `OVERVIEW..UNINSTALL` yang me-mount `overview_tab` atau `GameSettingsModal` embedded mode)
- Create: `ui/src/gamepad_mode/drawers.rs` (Top Slide-Down Downloads Drawer membungkus `IslandDownloadsPanel` dalam scroll container + Left Slide-In Settings Sidebar Overlay membungkus `IslandSettingsPanel` dalam scroll container, keduanya animasi `300ms ease_out_quint` + dim backdrop klik-tutup)

**Interfaces:**
- Consumes: Task 1, Task 2 (`DesignTokens` + 13 SVG icons baru), Task 5 (`UiSfxEngine`, `UiSfxKind`), Task 6 (`GamepadUiController`, `GamepadSurface`, `GamepadDetailTab`, `CardMorphPhase`), Task 7 (`IslandDownloadsPanel`, `IslandSettingsPanel`, `GameSettingsModal` embedded mode).
- Produces (`dolphin_ui::gamepad_mode`):
  - `pub struct GamepadShell`:
    - `pub fn new(backend, navigation, library, queue, session, sfx: Arc<UiSfxEngine>, cx: &mut Context<Self>) -> Self`
    - `pub fn handle_gamepad_command(&mut self, cmd: GamepadCommand, window: &mut Window, cx: &mut Context<Self>) -> bool`
    - `pub fn handle_escape(&mut self, cx: &mut Context<Self>) -> bool`
    - `pub fn active_surface(&self) -> GamepadSurface`
    - `pub fn reset_overlays(&mut self, cx: &mut Context<Self>)`
  - `pub fn validate_official_link_url(raw: &str) -> Option<&str>` (hanya menerima URL yang diawali `https://`, bebas whitespace/control char, bukan string kosong setelah skema)

- [ ] **Step 1: Tulis failing unit tests di `ui/src/gamepad_mode/overview_tab.rs` dan `ui/src/gamepad_mode/home_carousel.rs`**

Tambahkan unit tests:
1. `validate_official_link_url_accepts_https_and_rejects_unsafe_schemes`: verifikasi `https://wutheringwaves.kurogames.com` diterima, sedangkan `http://...`, `file:///etc/passwd`, `javascript:alert(1)`, `--option`, dan string kosong ditolak (`None`).
2. `overview_fallback_handles_custom_game_without_manifest`: pastikan helper view-model Overview untuk game custom menghasilkan `"—"` pada Publisher/Release Date/Latest Update dan daftar link kosong (tidak panic, tidak menampilkan tombol kosong).
3. `carousel_card_rect_computes_deterministic_morph_origin`: pastikan fungsi kalkulasi rect kartu untuk indeks fokus menghasilkan lebar `356.0` dan tinggi `222.0` (dari `DesignTokens`) serta posisi X non-negatif untuk transisi morph.

- [ ] **Step 2: Jalankan test untuk memastikan gagal**

Run: `cargo test -p dolphin-ui validate_official_link_url`
Expected: FAIL.

- [ ] **Step 3: Implementasikan seluruh modul `ui/src/gamepad_mode/` sesuai Spec & Mockup v20**

Ketentuan wajib implementasi:
- **Zero raw tokens:** gunakan `t.colors.*`, `t.scale.*`, `t.radius.*`, `t.motion.*` di semua file (ZERO `hsla(`, `rgb(`, `rgba(`, `px(`).
- **100% real SVG icons:** semua ikon via `svg().path("icons/<name>.svg")` (ZERO emoji/text icon).
- **Animasi smooth:** pakai `with_animation` + `Animation::new(t.motion.card_morph()).with_easing(ease_out_quint())` untuk Card-Expand Morph (dan reverse collapse) serta `t.motion.drawer_slide()` untuk Top Downloads Drawer dan Left Settings Drawer.
- **Audio SFX:** setiap navigasi kartu/tab memutar `UiSfxKind::Move`, buka detail/drawer/klik tombol memutar `UiSfxKind::Confirm`, tutup detail/drawer memutar `UiSfxKind::Back`, dan klik/confirm tombol `Play` (`ButtonType::Launch`) memutar `UiSfxKind::Play`.
- **Keyboard support:** `ArrowLeft`/`ArrowRight` (navigasi kartu), `Enter`/`Space` (confirm), `Escape`/`Backspace` (back saat tidak edit teks), `[`/`]` atau `Tab` (ganti tab Detail).
- **Observe `LibraryEntity`:** sinkronkan `controller.sync_game_count(...)` sehingga uninstall otomatis men-collapse Detail Sheet dengan bersih.

- [ ] **Step 4: Jalankan test, clippy, dan audit raw token pada `ui/src/gamepad_mode/`**

Run: `cargo test -p dolphin-ui && cargo clippy -p dolphin-ui --all-targets -- -D warnings && ! grep -rnE "\b(hsla|rgba?|px)\s*\(" ui/src/gamepad_mode/`
Expected: PASS dengan 0 warnings dan 0 raw tokens.

---

### Task 9: Integrasi `RootShell` & Headless GPUI Integration Tests

**Files:**
- Modify: `ui/src/root_shell/mod.rs`
- Create: `ui/tests/gamepad_mode_ui.rs`

**Interfaces:**
- Consumes: Task 4 (`GlobalSettings` persistence), Task 5 (`UiSfxEngine`), Task 8 (`GamepadShell`).
- Produces:
  - `RootShell` memiliki `gamepad_shell: Entity<GamepadShell>` dan `sfx: Arc<UiSfxEngine>`.
  - `RootShell::new_with_profile_store` menginisialisasi `UiSfxEngine::new(initial_ui_sfx)` (dan menyediakan konstruktor/setter `with_sfx` atau deteksi `cfg(test)` memakai `UiSfxEngine::noop()` agar headless tests 100% deterministik dan sunyi).
  - Observer `session` di `RootShell` menyinkronkan `sfx.set_enabled(sess.global_settings.ui_sound_effects)` serta memanggil `gamepad_shell.reset_overlays(cx)` + `cx.notify()` setiap kali `gamepad_mode_ui` berubah.
  - `RootShell::render`:
    - Jika `session.read(cx).global_settings.gamepad_mode_ui == true`: render Layer 0 `BackgroundStage` + Layer 0.5 running glass tint + `GamepadShell` (menggantikan `HomeOverlays` + `Sidebar` + `DynamicIsland` + `InstallContextMenu`), lalu tetap render Layer 5 `DownloadGameModal` & Layer 6 `DialogOverlay` di atasnya!
    - Jika `false`: 100% jalur Classic Desktop utuh tanpa perubahan.
  - `RootShell::dispatch_gamepad_command` dan global `escape` key handler: saat `gamepad_mode_ui == true` (dan tidak ada `SetupScreen` / `DialogOverlay` / `DownloadGameModal`), delegasikan ke `gamepad_shell.handle_gamepad_command(...)` / `gamepad_shell.handle_escape(...)`.

- [ ] **Step 1: Tulis failing integration tests di `ui/tests/gamepad_mode_ui.rs`**

Tambahkan headless GPUI / state integration tests:
1. `root_shell_defaults_to_classic_and_switches_live_to_gamepad_mode`: inisialisasi `RootShell` dengan `gamepad_mode_ui = false`, ubah `SessionEntity` ke `gamepad_mode_ui = true`, pastikan `RootShell` mengaktifkan rute `GamepadShell` dan merespons `GamepadCommand::Confirm` / `GamepadCommand::NextTab` / `GamepadCommand::Back` melalui `GamepadShell`, lalu kembali ke `false` tanpa panic dan mereset overlay Gamepad.
2. `root_shell_blocks_gamepad_mode_commands_during_game_focus`: pastikan saat `running_state != RunningState::Idle`, `dispatch_gamepad_command` mengembalikan `false` (Game Focus tetap protektif).
3. `gamepad_shell_auto_collapses_detail_when_active_install_is_removed`: buka Detail View untuk sebuah install, lalu hapus install tersebut dari `LibraryEntity` dan pastikan `GamepadShell::active_surface()` kembali ke `GamepadSurface::Home`.

- [ ] **Step 2: Jalankan test untuk memastikan gagal**

Run: `cargo test -p dolphin-ui --test gamepad_mode_ui`
Expected: FAIL.

- [ ] **Step 3: Integrasikan `GamepadShell` dan `UiSfxEngine` di `ui/src/root_shell/mod.rs`**

Pastikan tidak ada duplikasi observer, Game Focus tetap menjeda video & input gamepad, dan Classic Desktop Mode 100% tidak berubah ketika `gamepad_mode_ui == false`.

- [ ] **Step 4: Jalankan verifikasi penuh workspace + audit raw token**

Run: `cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace && ! grep -rnE "\b(hsla|rgba?|px)\s*\(" ui/src/ components/src/ --exclude=tokens.rs`
Expected: PASS (0 clippy warnings, seluruh unit & integration tests lulus, 0 raw tokens di luar `components/src/tokens.rs`).

---

## Self-Review Checklist (Selesai Diverifikasi)

- **Cakupan Spec:** Seluruh bagian spec (`GlobalSettings` + backward-compat storage, 4 manifest overview metadata, `MediaCacheService` poster download, `DesignTokens` + 13 SVG icons, `crates/ui-sfx` profil A: PS5 + Play, `crates/gamepad-ui-ctrl`, reuse `IslandDownloadsPanel`/`IslandSettingsPanel`/`GameSettingsModal` embedded + 3 confirm overlays, `GamepadShell` lengkap dengan morph & 2 drawers, `RootShell` live switching & Game Focus guard) tercakup 1:1 di Task 1–9.
- **Konsistensi Tipe & Interface:** Seluruh nama struct/enum (`GameOverviewMetadata`, `GameOfficialLinks`, `UiSfxKind`, `UiSfxEngine`, `GamepadSurface`, `CardMorphPhase`, `GamepadDetailTab`, `GamepadUiController`, `GamepadShell`, `IslandDownloadsPanel`, `IslandSettingsPanel`) konsisten di seluruh `Interfaces:` Task 1–9.
- **Kepemilikan File Non-Tumpang-Tindih:** Setiap task dalam Wave 1, Wave 2, dan Wave 3 menyentuh himpunan file yang 100% saling lepas.
- **Review Focus:** Kelima skenario Review Focus telah dipetakan ke test spesifik pada task pemilik masing-masing (Task 5, 6, 7, 8, 9).
