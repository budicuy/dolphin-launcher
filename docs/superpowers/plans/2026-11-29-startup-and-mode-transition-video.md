# Startup & Mode Transition Video Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Gunakan workflow **Swarm-driven (`gemini-4-hydrogen-low` + verifier `gemini-4-neon-high`)** (default sesuai aturan global) atau `superpowers:subagent-driven-development` / `superpowers:executing-plans`. Langkah memakai syntax checkbox (`- [ ]`).

**Goal:** Mengintegrasikan video startup 1080p 60fps (aktif *by default*, dapat dimatikan di Settings, blur-out singkat di akhir) dan video transisi mode UI `Classic ↔ Gamepad` 1080p 60fps (selalu aktif, blur-in singkat di awal & blur-out singkat di akhir) ke dalam `dolphin-launcher` secara 100% pure Rust tanpa dependency eksternal saat runtime.

**Architecture:** Crate headless baru `crates/video-player` membaca format biner `.dlvid` (MJPEG terindeks + audio 48kHz stereo PCM terkompresi `zstd`), mendekode frame secara paralel langsung ke `BGRA8` lewat `zune-jpeg` SIMD dan memutar audio sinkron lewat `rodio`. `RootShell` memisahkan `displayed_gamepad_mode` dari setting sesi agar pertukaran pohon UI terjadi persis di balik layar hitam puncak `BlurIn`, merender frame ke `Arc<gpui::RenderImage>` dengan pembersihan `window.drop_image()` dan GPU `backdrop_blur` tanpa `.opacity()`.

**Tech Stack:** Rust 2024, `gpui-ce 0.3.0`, `zune-jpeg 0.5` (`ColorSpace::BGRA`), `zstd 0.13`, `rodio 0.20`, `rust-embed 8`, `serde`/`serde_json`, Python 3 + `ffmpeg` (hanya saat *authoring* di `scripts/pack_dlvid.py`).

**Spec:** `docs/superpowers/specs/2026-11-29-startup-and-mode-transition-video-design.md`

## Global Constraints

- 100% pure Rust saat runtime: nol `ffmpeg` subprocess, nol C/FFI baru (`libavcodec`/`gstreamer`), seluruh crate kompatibel lisensi `MIT` (`zune-jpeg`, `zstd`, `rodio` sudah ada di `Cargo.lock`).
- Format `.dlvid` versi 1 (`magic = b"DLVID001"`, little-endian) ter-embed di `assets/videos/startup.dlvid` dan `assets/videos/mode_transition.dlvid` via `DolphinAssets` (`rust-embed`).
- `GlobalSettings.startup_video_enabled` default `true`, backward-compatible dengan `config.json` lama; toggle `"Startup Video"` (`"Play intro animation when launching"`) wajib ada di **Classic Settings** dan **Gamepad Settings**.
- Transisi mode UI (`Classic ↔ Gamepad`) **selalu aktif** (tidak ada toggle untuk mematikan).
- Startup hanya blur di akhir (`BlurOut = 320ms`), langsung putar video saat buka aplikasi (*cold launch* saja — tidak diputar saat reopen dari System Tray atau saat `setup_completed == false`).
- Mode switch blur di awal (`BlurIn = 220ms`) dan akhir (`BlurOut = 280ms`), `max_blur = 24px`, dan node `backdrop_blur` **dilarang keras** diberi `.opacity()` (hanya `backdrop_blur(radius * p)` + `.bg(color.opacity(p))`).
- Setiap `Arc<gpui::RenderImage>` lama wajib dilepas via `window.drop_image()` pada `render()` berikutnya (nol kebocoran VRAM).
- Video startup dapat di-skip via klik kiri / `Escape` / `Space` / `Enter` / `GamepadCommand::Confirm` / `GamepadCommand::Back` (langsung masuk `BlurOut` dan menghentikan audio); video transisi mode `1.65s` tidak bisa di-skip.
- Audio video mengikuti `ui_sound_effects` (senyap saat `false`).
- Dalam `cfg!(test)`, `RootShell` tidak auto-play startup video dan menukar mode secara sinkron kecuali jalur overlay diaktifkan secara eksplisit pada test khusus (menjaga 440+ test existing lulus tanpa flake).

## Review Focus

1. **Archive `.dlvid` rusak/terpotong/overflow** (`bad magic`, `frame_count == 0`, `fps_den == 0`, `offset + len` overflow atau melampaui panjang buffer) → `DlvidArchive::from_bytes` mengembalikan `Err(VideoError)` secara bersih tanpa panic (diuji di Task 1).
2. **Lonjakan waktu render (*frame drop* / *elapsed* melampaui durasi)** → `VideoTransitionController` melompat langsung ke frame terbaru sesuai jam audio dan bertransisi bersih ke `BlurOut` tanpa loop tak berujung atau OOB (diuji di Task 1).
3. **File `config.json` lama tanpa key `startup_video_enabled`** → deserialisasi `PersistedGlobalSettings` tetap menghasilkan `startup_video_enabled == true` (diuji di Task 2).
4. **Toggle ganda cepat `gamepad_mode_ui` saat `ModeSwitch` sedang berlangsung** → tidak memicu dua decoder bersamaan dan `displayed_gamepad_mode` selalu sinkron dengan target akhir setelah `BlurOut` selesai (diuji di Task 1 & Task 5).
5. **Skip video startup di tengah jalan & pembersihan VRAM** → skip langsung berpindah ke `BlurOut`, menghentikan audio, dan memastikan semua `RenderImage` lama masuk antrean `retired_frames` untuk `window.drop_image()` hingga kosong saat `Idle` (diuji di Task 1 & Task 5).

---

### Task 1: Pure-Rust Video Player Crate (`crates/video-player`) + `.dlvid` Packer & Assets

**Files:**
- Modify: `Cargo.toml` (tambah member `"crates/video-player"` dan workspace deps `dolphin-video-player`, `zune-jpeg = "0.5"`, `zune-core = "0.5"`)
- Create: `scripts/pack_dlvid.py`
- Create: `assets/videos/startup.dlvid`
- Create: `assets/videos/mode_transition.dlvid`
- Create: `crates/video-player/Cargo.toml`
- Create: `crates/video-player/src/lib.rs`
- Create: `crates/video-player/src/archive.rs`
- Create: `crates/video-player/src/decode.rs`
- Create: `crates/video-player/src/state.rs`
- Create: `crates/video-player/src/audio.rs`
- Create: `crates/video-player/src/worker.rs`
- Test: unit tests di `crates/video-player/src/{archive,decode,state,worker}.rs`

**Interfaces:**
- Consumes: `zune-jpeg`, `zune-core`, `zstd`, `rodio`, file sumber `/home/budicuy/Dokumen/PROJEK/dolpin-startup-video/out/dolpin-startup-1080p60.mp4` dan `/home/budicuy/Dokumen/PROJEK/dolpin-transition-enter-gamepad/out/dolpin-transition-1080p60.mp4`.
- Produces:
  - `dolphin_video_player::DLVID_MAGIC: [u8; 8]` (`*b"DLVID001"`)
  - `dolphin_video_player::VideoError`
  - `dolphin_video_player::DlvidHeader` (`width: u32, height: u32, fps_num: u32, fps_den: u32, frame_count: u32, audio_sample_rate: u32, audio_channels: u16, audio_zstd_offset: u32, audio_zstd_len: u32`)
  - `dolphin_video_player::DlvidArchive<'a>` (`from_bytes(&'a [u8]) -> Result<Self, VideoError>`, `header(&self) -> &DlvidHeader`, `duration(&self) -> Duration`, `frame_jpeg(&self, index: usize) -> Option<&'a [u8]>`, `audio_zstd(&self) -> &'a [u8]`, `frame_index_at(&self, elapsed: Duration) -> usize`)
  - `dolphin_video_player::DecodedBgraFrame` (`index: usize, width: u32, height: u32, bgra: Vec<u8>`)
  - `dolphin_video_player::decode_frame_bgra(index: usize, jpeg_bytes: &[u8]) -> Result<DecodedBgraFrame, VideoError>`
  - `dolphin_video_player::decode_audio_f32(archive: &DlvidArchive<'_>) -> Result<(u32, u16, Vec<f32>), VideoError>`
  - `dolphin_video_player::VideoOverlayKind` (`Startup`, `ModeSwitch { target_gamepad_mode: bool }`)
  - `dolphin_video_player::VideoOverlayPhase` (`Idle`, `BlurIn { progress: f32 }`, `PlayingVideo { elapsed: Duration, frame_index: usize }`, `BlurOut { progress: f32 }`)
  - `dolphin_video_player::TransitionStepResult` (`phase: VideoOverlayPhase`, `swap_ui_to_gamepad: Option<bool>`, `start_media: bool`, `stop_media: bool`)
  - `dolphin_video_player::VideoTransitionController` (`new() -> Self`, `start_startup(&mut self, video_duration: Duration, fps_num: u32, fps_den: u32, frame_count: u32)`, `start_mode_switch(&mut self, target_gamepad_mode: bool, video_duration: Duration, fps_num: u32, fps_den: u32, frame_count: u32)`, `update_pending_mode_target(&mut self, target_gamepad_mode: bool)`, `request_skip(&mut self) -> bool`, `advance(&mut self, dt: Duration) -> TransitionStepResult`, `phase(&self) -> VideoOverlayPhase`, `is_active(&self) -> bool`, `kind(&self) -> Option<VideoOverlayKind>`)
  - `dolphin_video_player::VideoPlaybackHandle` (`spawn(archive_bytes: Cow<'static, [u8]>, audio_enabled: bool) -> Result<Self, VideoError>`, `start_audio_and_clock(&self)`, `poll_frame_for(&self, target_index: usize) -> Option<DecodedBgraFrame>`, `stop(&self)`) — memakai `Cow<'static, [u8]>` agar kompatibel dengan `rust-embed` baik pada build `debug` (`Cow::Owned`) maupun `release` (`Cow::Borrowed`)!

- [ ] **Step 1: Daftarkan crate `crates/video-player` di root `Cargo.toml` dan buat `crates/video-player/Cargo.toml`**

Tambahkan `"crates/video-player"` ke `[workspace].members`, serta `dolphin-video-player = { path = "crates/video-player" }`, `zune-jpeg = "0.5"`, `zune-core = "0.5"` ke `[workspace.dependencies]`. Di `crates/video-player/Cargo.toml`, depend pada `zune-jpeg`, `zune-core`, `zstd`, `rodio`.

- [ ] **Step 2: Tulis unit tests yang gagal terlebih dahulu untuk `archive`, `decode`, `state`, dan `worker`**

Di `crates/video-player/src/`:
- `archive.rs` test: `parses_valid_dlvid_roundtrip_and_frame_index_at`, `rejects_bad_magic_truncated_header_zero_fps_and_oob_offsets` (memverifikasi Review Focus #1).
- `decode.rs` test: `decodes_minimal_jpeg_to_bgra8_and_zstd_pcm_to_f32` (memverifikasi panjang buffer `w * h * 4` & nilai PCM `i16 -> f32`).
- `state.rs` test:
  - `startup_starts_directly_in_playing_video_and_blurs_out_at_end` (`PlayingVideo` langsung tanpa `BlurIn`, `BlurOut` `320ms`, lalu `Idle`).
  - `mode_switch_runs_blur_in_swaps_at_peak_black_plays_video_then_blurs_out` (`BlurIn 220ms` → tepat satu kali `swap_ui_to_gamepad: Some(true)` + `start_media: true` → `PlayingVideo` → `BlurOut 280ms` → `Idle`).
  - `startup_skip_jumps_to_blur_out_and_mode_switch_ignores_skip` (Review Focus #5).
  - `elapsed_jump_clamps_frame_index_and_advances_cleanly` (Review Focus #2).
  - `rapid_mode_toggle_coalesces_target_without_dropping_final_mode` (Review Focus #4).

- [ ] **Step 3: Jalankan test untuk memastikan gagal**

Run: `cargo test -p dolphin-video-player`
Expected: FAIL (belum diimplementasi).

- [ ] **Step 4: Implementasikan `archive.rs`, `decode.rs`, `state.rs`, `audio.rs`, `worker.rs`, dan `lib.rs`**

- `archive.rs`: Parse header 36 byte little-endian (`DLVID001`) + tabel `(offset, len)` dengan `checked_add`, validasi `width > 0`, `height > 0`, `fps_num > 0`, `fps_den > 0`, `frame_count > 0`, seluruh slice dalam batas `&'a [u8]`.
- `decode.rs`: Pakai `zune_jpeg::JpegDecoder::new_with_options(Cursor::new(jpeg_bytes), DecoderOptions::new_fast().jpeg_set_out_colorspace(ColorSpace::BGRA))` untuk output BGRA8 langsung; `zstd::decode_all` untuk PCM `i16` LE → `Vec<f32>`.
- `state.rs`: Implementasikan konstanta durasi persis spec (`STARTUP_BLUR_OUT = 320ms`, `MODE_BLUR_IN = 220ms`, `MODE_BLUR_OUT = 280ms`), *easing* `ease_out_cubic` / `ease_in_out_cubic`, dan `VideoTransitionController` deterministik berbasis `Duration`.
- `audio.rs`: Implementasikan `VideoAudioPlayer` memakai `rodio::OutputStream` + `Sink` di background thread (menghormati `audio_enabled`, aman jika audio device tidak ada, mendukung `start()` dan `stop()` instan).
- `worker.rs`: Implementasikan `VideoPlaybackHandle` dengan 1 worker thread pre-decode 4 frame di muka (slot/ring-buffer berkapasitas 4, otomatis melewati frame yang sudah lewat di belakang `target_index`), dan sinyal `AtomicBool` cancel yang segera membersihkan thread & memori saat `stop()` / `Drop`.

- [ ] **Step 5: Buat `scripts/pack_dlvid.py` dan kemas kedua video 1080p 60fps ke `assets/videos/`**

`scripts/pack_dlvid.py <input.mp4> <output.dlvid> [--qscale 3]` mengekstrak frame JPEG (`ffmpeg -i <in> -q:v <q> -pix_fmt yuvj420p`) dan audio PCM `s16le 48000Hz stereo` (`ffmpeg -i <in> -f s16le -acodec pcm_s16le -ar 48000 -ac 2`), mengompresi audio memakai `zstd`, dan menulis layout biner `DLVID001`.
Jalankan untuk:
- `assets/videos/startup.dlvid` dari `/home/budicuy/Dokumen/PROJEK/dolpin-startup-video/out/dolpin-startup-1080p60.mp4`
- `assets/videos/mode_transition.dlvid` dari `/home/budicuy/Dokumen/PROJEK/dolpin-transition-enter-gamepad/out/dolpin-transition-1080p60.mp4`
Tambahkan 1 integration test di `crates/video-player` yang mem-parse & men-decode frame pertama + audio dari kedua file `assets/videos/*.dlvid` asli!

- [ ] **Step 6: Verifikasi unit tests & clippy crate `dolphin-video-player`**

Run: `cargo test -p dolphin-video-player && cargo clippy -p dolphin-video-player --all-targets -- -D warnings`
Expected: PASS dengan 0 warnings.

- [ ] **Step 7: Commit**

```bash
git add Cargo.toml Cargo.lock scripts/pack_dlvid.py assets/videos/ crates/video-player/
git commit -m "feat(video-player): add pure-Rust dlvid video engine and bundled 1080p60 assets"
```

---

### Task 2: `startup_video_enabled` Settings Schema, Storage, Backend, & Controller

**Files:**
- Modify: `crates/domain/src/settings.rs`
- Modify: `crates/storage/src/store.rs`
- Modify: `crates/storage/tests/storage_ops.rs`
- Modify: `crates/backend-linux/src/ops/runner_prefix_ops.rs`
- Modify: `crates/launcher-settings/src/lib.rs`

**Interfaces:**
- Consumes: Existing `GlobalSettings`, `GlobalSettingsPatch`, `PersistedGlobalSettings`, `LauncherSettingsState`.
- Produces:
  - `dolphin_domain::GlobalSettings.startup_video_enabled: bool` (default `true`)
  - `dolphin_domain::GlobalSettingsPatch.startup_video_enabled: Option<bool>`
  - `dolphin_launcher_settings::SettingsSyncDiff.startup_video_enabled: Option<bool>`
  - `dolphin_launcher_settings::LauncherSettingsState::startup_video_enabled(&self) -> bool`
  - `dolphin_launcher_settings::LauncherSettingsState::set_startup_video_enabled(&mut self, enabled: bool) -> Option<GlobalSettingsPatch>`

- [ ] **Step 1: Tulis failing tests di `storage_ops.rs`, `runner_prefix_ops.rs`, dan `launcher-settings/src/lib.rs`**

- `crates/storage/tests/storage_ops.rs`: test `legacy_config_without_startup_video_defaults_to_true` (parse JSON tanpa key `startup_video_enabled` → `to_domain().startup_video_enabled == true`, Review Focus #3) dan roundtrip `false -> save -> reload -> false`.
- `crates/backend-linux/src/ops/runner_prefix_ops.rs`: tambah assertion `startup_video_enabled` di test `update_global_settings_persists_gamepad_mode_ui_and_ui_sound_effects`.
- `crates/launcher-settings/src/lib.rs`: tambah assertion default `true`, `set_startup_video_enabled(true) == None`, `set_startup_video_enabled(false) == Some(patch)`, dan `compute_settings_sync_diff`.

- [ ] **Step 2: Jalankan test untuk verifikasi gagal**

Run: `cargo test -p dolphin-domain -p dolphin-storage -p dolphin-backend-linux -p dolphin-launcher-settings`
Expected: FAIL (field `startup_video_enabled` belum ada).

- [ ] **Step 3: Implementasikan `startup_video_enabled` di keempat crate**

- `crates/domain/src/settings.rs`: tambah `pub startup_video_enabled: bool` (`true` di `Default`) pada `GlobalSettings`, dan `pub startup_video_enabled: Option<bool>` pada `GlobalSettingsPatch`.
- `crates/storage/src/store.rs`: tambah `#[serde(default = "default_startup_video_enabled")] pub startup_video_enabled: bool` (`fn default_startup_video_enabled() -> bool { true }`), perbarui `Default`, `From<&GlobalSettings>`, dan `to_domain()`.
- `crates/backend-linux/src/ops/runner_prefix_ops.rs`: terapkan `if let Some(startup_video_enabled) = patch.startup_video_enabled { guard.global.startup_video_enabled = startup_video_enabled; }`.
- `crates/launcher-settings/src/lib.rs`: tambah ke `SettingsSyncDiff`, `has_panel_changes`, `compute_settings_sync_diff`, `startup_video_enabled()`, dan `set_startup_video_enabled()`.

- [ ] **Step 4: Jalankan test & clippy**

Run: `cargo test -p dolphin-domain -p dolphin-storage -p dolphin-backend-linux -p dolphin-launcher-settings && cargo clippy -p dolphin-domain -p dolphin-storage -p dolphin-backend-linux -p dolphin-launcher-settings --all-targets -- -D warnings`
Expected: PASS dengan 0 warnings.

- [ ] **Step 5: Commit**

```bash
git add crates/domain/ crates/storage/ crates/backend-linux/ crates/launcher-settings/
git commit -m "feat(settings): persist startup_video_enabled global setting (default true)"
```

---

### Task 3: Cold-Launch vs System Tray Reopen Detection (`crates/system-tray`)

**Files:**
- Modify: `crates/system-tray/src/lib.rs`

**Interfaces:**
- Consumes: Existing `run_tray_supervisor` dan `spawn_ui_child` di `crates/system-tray/src/lib.rs`.
- Produces:
  - `dolphin_system_tray::ENV_TRAY_REOPEN: &str` (`"DOLPHIN_TRAY_REOPEN"`)
  - `dolphin_system_tray::is_tray_reopen() -> bool`

- [ ] **Step 1: Tulis failing unit test di `crates/system-tray/src/lib.rs`**

Test `tray_reopen_env_constant_and_parser` memeriksa `ENV_TRAY_REOPEN == "DOLPHIN_TRAY_REOPEN"` serta helper murni `parse_env_truthy(Option<&OsStr>) -> bool` untuk `None`, `""`, `"0"`, `"1"`, `"true"`.

- [ ] **Step 2: Jalankan test untuk verifikasi gagal**

Run: `cargo test -p dolphin-system-tray`
Expected: FAIL (`ENV_TRAY_REOPEN` belum ada).

- [ ] **Step 3: Implementasikan `ENV_TRAY_REOPEN`, `is_tray_reopen()`, dan `is_reopen` pada `spawn_ui_child`**

- Tambah `pub const ENV_TRAY_REOPEN: &str = "DOLPHIN_TRAY_REOPEN";` dan `pub fn is_tray_reopen() -> bool`.
- Ubah `spawn_ui_child(exe: &Path, skip_session_token: Option<&str>, is_reopen: bool)`: jika `is_reopen` true maka `cmd.env(ENV_TRAY_REOPEN, "1")`, else `cmd.env_remove(ENV_TRAY_REOPEN)`.
- Di `run_tray_supervisor()`: inisialisasi `let mut is_tray_reopen = false;`, lalu setelah `EXIT_HIDE_TO_TRAY` → `TrayStandbyOutcome::RespawnUi`, set `is_tray_reopen = true;`.

- [ ] **Step 4: Jalankan test & clippy**

Run: `cargo test -p dolphin-system-tray && cargo clippy -p dolphin-system-tray --all-targets -- -D warnings`
Expected: PASS dengan 0 warnings.

- [ ] **Step 5: Commit**

```bash
git add crates/system-tray/src/lib.rs
git commit -m "feat(system-tray): expose DOLPHIN_TRAY_REOPEN flag to distinguish cold launch"
```

---

### Task 4: Startup Video Toggle in Classic & Gamepad Settings UI

**Files:**
- Modify: `ui/src/dynamic_island/panels/settings_panel/mod.rs`
- Modify: `ui/src/dynamic_island/panels/settings_panel/sections.rs`
- Modify: `ui/src/gamepad_mode/settings_panel.rs`

**Interfaces:**
- Consumes: Task 2 (`GlobalSettings.startup_video_enabled`, `LauncherSettingsState::set_startup_video_enabled`, `SettingsSyncDiff.startup_video_enabled`).
- Produces:
  - `SettingsPanelFocusTarget::StartupVideo` di Classic Settings Panel (`ui/src/dynamic_island/panels/settings_panel/mod.rs`)
  - `GamepadSettingsRow::StartupVideo` di Gamepad Settings Panel (`ui/src/gamepad_mode/settings_panel.rs`)
  - Toggle UI `"Startup Video"` (*"Play intro animation when launching"*) di kedua panel.

- [ ] **Step 1: Tulis failing tests di `ui/src/gamepad_mode/settings_panel.rs` dan/atau `ui/tests/gamepad_mode_ui.rs` (atau modul test di `settings_panel/mod.rs`)**

Verifikasi:
- Di Classic Settings Panel: `startup_video_toggle` mulai `checked == true`, toggle memanggil `backend.update_global_settings` dengan `startup_video_enabled: Some(false)`, dan sinkronisasi dari `SessionEntity` memperbarui toggle.
- Di Gamepad Settings Panel: `GamepadSettingsRow::StartupVideo` muncul di kategori `SettingsCategory::General`, bisa diaktifkan via `GamepadCommand::Confirm`, dan memperbarui `session.global_settings.startup_video_enabled` + mengirim patch ke backend.

- [ ] **Step 2: Jalankan test untuk verifikasi gagal**

Run: `cargo test -p dolphin-ui startup_video`
Expected: FAIL (belum ada toggle / variant enum).

- [ ] **Step 3: Implementasikan toggle `"Startup Video"` di Classic & Gamepad Settings Panel**

- Classic (`ui/src/dynamic_island/panels/settings_panel/mod.rs` & `sections.rs`):
  - Tambah `SettingsPanelFocusTarget::StartupVideo` tepat setelah `UiSoundEffects`.
  - Tambah `pub(super) startup_video_toggle: Entity<ToggleSwitch>`, observer toggle, handler `GamepadCommand::Confirm`, `sync_from_session`, `set_startup_video_enabled`, serta baris UI `"Startup Video"` / `"Play intro animation when launching"` tepat di bawah `"UI Sound Effects"`.
- Gamepad (`ui/src/gamepad_mode/settings_panel.rs`):
  - Tambah `GamepadSettingsRow::StartupVideo` tepat setelah `UiSoundEffects` pada `SettingsCategory::General` dan `rows_for_category`.
  - Tambah `startup_video_toggle: Entity<ToggleSwitch>`, observer toggle, handler `Confirm`, `sync_from_session`, `set_startup_video_enabled`, serta `render_toggle_row("gp_set_row_startup_video", GamepadSettingsRow::StartupVideo, "Startup Video", "Play intro animation when launching", &self.startup_video_toggle, cx)`.

- [ ] **Step 4: Jalankan test & clippy**

Run: `cargo test -p dolphin-ui startup_video && cargo clippy -p dolphin-ui --all-targets -- -D warnings`
Expected: PASS dengan 0 warnings.

- [ ] **Step 5: Commit**

```bash
git add ui/src/dynamic_island/panels/settings_panel/ ui/src/gamepad_mode/settings_panel.rs
git commit -m "feat(ui): add Startup Video toggle to Classic and Gamepad settings panels"
```

---

### Task 5: `RootShell` Video & Blur Transition Overlay + App Wiring

**Files:**
- Modify: `ui/Cargo.toml` (tambah `dolphin-video-player = { workspace = true }`)
- Create: `ui/src/root_shell/video_overlay.rs`
- Modify: `ui/src/root_shell/mod.rs`
- Modify: `app/src/window_lifecycle.rs`
- Create: `ui/tests/video_transition_overlay.rs`

**Interfaces:**
- Consumes:
  - Task 1: `DlvidArchive`, `VideoTransitionController`, `VideoOverlayPhase`, `VideoOverlayKind`, `VideoPlaybackHandle`, `assets/videos/startup.dlvid`, `assets/videos/mode_transition.dlvid`.
  - Task 2: `GlobalSettings.startup_video_enabled`, `GlobalSettings.ui_sound_effects`, `GlobalSettings.gamepad_mode_ui`.
  - Task 3: `dolphin_system_tray::is_tray_reopen()`.
- Produces:
  - `RootShell::new_with_startup_policy(..., allow_startup_video: bool, ...)` (dipanggil `app/src/window_lifecycle.rs` dengan `!dolphin_system_tray::is_tray_reopen()`, sementara `RootShell::new` menjaga kompatibilitas penuh dengan seluruh pemanggil/test lama).
  - `RootShell::displayed_gamepad_mode(&self) -> bool` dan `RootShell::video_overlay_phase(&self) -> VideoOverlayPhase` (untuk test headless GPUI).
  - Test helper `#[cfg(any(test, feature = "test-helpers"))]` atau method publik terukur `RootShell::enable_video_transitions_for_test(&mut self, ...)` agar `ui/tests/video_transition_overlay.rs` dapat menguji seluruh siklus Startup, Skip, ModeSwitch, BlurIn/BlurOut, dan `retired_frames` tanpa flake.

- [ ] **Step 1: Tulis failing GPUI integration tests di `ui/tests/video_transition_overlay.rs`**

Uji skenario berikut:
1. `startup_video_starts_in_playing_video_and_skip_enters_blur_out_and_retires_frames` (memverifikasi nol `BlurIn` saat startup, input skip `Escape`/`Space`/click/Gamepad `Confirm` pindah ke `BlurOut`, dan `retired_frames` terkuras bersih via `window.drop_image()`, Review Focus #5).
2. `startup_video_suppressed_when_disabled_or_tray_reopen_or_setup_incomplete`.
3. `mode_switch_keeps_old_ui_during_blur_in_swaps_at_peak_black_and_never_skips` (memverifikasi `displayed_gamepad_mode` tetap mode lama saat `BlurIn`, baru berganti saat masuk `PlayingVideo`, dan input skip diabaikan saat `ModeSwitch`).
4. `rapid_mode_toggle_during_transition_converges_to_latest_session_mode` (Review Focus #4).

- [ ] **Step 2: Jalankan test untuk verifikasi gagal**

Run: `cargo test -p dolphin-ui --test video_transition_overlay`
Expected: FAIL (belum ada `video_overlay.rs` & method di `RootShell`).

- [ ] **Step 3: Implementasikan `ui/src/root_shell/video_overlay.rs` dan integrasikan ke `RootShell` & `app/src/window_lifecycle.rs`**

- `video_overlay.rs`:
  - `VideoOverlayHost` menampung `controller: VideoTransitionController`, `active_frame: Option<Arc<RenderImage>>`, `retired_frames: Vec<Arc<RenderImage>>`, `playback: Option<VideoPlaybackHandle>`, dan loop tick ~16ms (`cx.spawn_in(window, ...)` yang otomatis berhenti saat `Idle`, `0%` CPU ketika tidak ada video).
  - Konversi `DecodedBgraFrame -> Arc<RenderImage>`: `image::RgbaImage::from_raw(w, h, bgra)` → `image::Frame::new` → `Arc::new(RenderImage::new(vec![frame]))` (zero channel swap karena `zune-jpeg` sudah output `BGRA8`!).
  - Render `BlurIn` / `BlurOut`: `div().id("video_transition_blur_scrim").absolute().inset_0().backdrop_blur(px(24.0 * p)).bg(obsidian.opacity(p))` — **tanpa `.opacity()` di node `backdrop_blur`!**
  - Render `PlayingVideo`: `div().id("video_transition_stage").absolute().inset_0().bg(gpui::black())` + `img(ImageSource::Render(frame)).size_full().object_fit(ObjectFit::Cover)`.
  - Setiap frame pengganti masuk `retired_frames`, dibuang dengan `window.drop_image(frame)` di awal `render()`, dan seluruh sisa frame dibuang saat kembali ke `Idle`.
  - Load bytes statis lewat `DolphinAssets::get("videos/startup.dlvid")` & `DolphinAssets::get("videos/mode_transition.dlvid")` (jika hilang/rusak, fallback elegan ke blur singkat tanpa crash).
- `ui/src/root_shell/mod.rs`:
  - Tambah field `displayed_gamepad_mode: bool` dan `video_overlay: VideoOverlayHost`.
  - Saat `RootShell` dibuat dengan `allow_startup_video == true && startup_video_enabled && setup_completed`: langsung jalankan `video_overlay.start_startup(...)` pada frame pertama.
  - Pada observer `session`: saat `gamepad_mode_ui` berubah (dan `video_transitions_enabled`), panggil `video_overlay.start_or_update_mode_switch(gamepad_mode_ui, ...)` — jangan langsung ubah `displayed_gamepad_mode` sampai `SwapUiMode` dari `VideoTransitionController` terpicu di akhir `BlurIn`!
  - Di `render()`, render pohon UI berdasarkan `self.displayed_gamepad_mode`, lalu jika `self.video_overlay.is_active()`, render overlay paling atas (menangkap klik & tombol; memanggil `request_skip()` pada `Startup` untuk `Escape`/`Space`/`Enter`/klik/Gamepad `Confirm`/`Back`).
- `app/src/window_lifecycle.rs`:
  - Panggil `RootShell::new_with_startup_policy(..., !dolphin_system_tray::is_tray_reopen(), cx)`.

- [ ] **Step 4: Jalankan seluruh test suite & clippy workspace**

Run: `cargo test --workspace && cargo clippy --workspace --all-targets -- -D warnings`
Expected: Seluruh test workspace (termasuk 440+ test existing + semua test baru) PASS dengan 0 clippy warnings.

- [ ] **Step 5: Commit**

```bash
git add ui/Cargo.toml ui/src/root_shell/ ui/tests/video_transition_overlay.rs app/src/window_lifecycle.rs
git commit -m "feat(ui): integrate pure-Rust startup and mode-transition video overlay with blur"
```
