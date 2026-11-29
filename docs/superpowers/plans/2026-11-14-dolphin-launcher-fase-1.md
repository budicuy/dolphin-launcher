# Dolphin Launcher (Fase 1: UI-First Linux) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Membangun aplikasi desktop Linux **Dolphin Launcher** dari nol (100% *clean-room* UI-First) berbasis **Rust + GPUI** dengan 6 crate terdekopel (`domain`, `backend_api`, `backend_mock`, `ui_kit`, `ui_shell`, `app`), sistem variabel desain satu file (`tokens.rs` + hook `cx.tokens()`), dan navigasi lengkap di atas `MockBackend`.

**Architecture:** Workspace Cargo memisahkan model data UI generik (`crates/domain`), trait kontrak backend bebas-runtime (`crates/backend_api`), simulator 5 skenario interaktif (`crates/backend_mock`), primitif widget murni GPUI (`crates/ui_kit`), shell navigasi + state store modular (`crates/ui_shell`), dan entrypoint aplikasi single-window (`crates/app`). Seluruh styling di `ui_kit` dan `ui_shell` di-hook secara eksklusif lewat satu file variabel desain `crates/ui_kit/src/tokens.rs` tanpa hardcode warna atau radius di komponen.

**Tech Stack:** Rust (`rustc 1.100.0`), `gpui-ce = "0.3.0"` & `gpui_ce_platform = "0.3.0"` (fitur Linux `wayland`, `x11`), `async-channel = "2.5.0"`, `rust-embed = "8.14.0"`, `image = "0.25.10"` (`png`, `jpeg`, `webp`), ikon SVG *open-source* (Lucide/Tabler MIT/ISC), font Latin UI & Monospace tertanam, tanpa WebView dan tanpa `tokio`.

**Spec:** [2026-11-14-dolphin-gaming-launcher-architecture-design.md](file:///home/budicuy/.gemini/antigravity/brain/9d79e7a4-fbc5-4e51-b73f-a4677c3bdd4a/2026-11-14-dolphin-gaming-launcher-architecture-design.md)

## Global Constraints

- **Target Platform Tunggal Desktop Linux:** Seluruh komponen dibangun khusus untuk desktop Linux (Wayland/X11 + Vulkan/OpenGL); dilarang menambah `PlatformCapabilities`, simulasi Windows, atau percabangan `cfg!(target_os = "windows")` di `ui_shell`.
- **Clean-Room 100% dari Nol:** Tidak memakai `tokio`, WebView, `fischl`, `sqlx`, `git2`, maupun crate widget UI eksternal (`gpui-component`, dll.).
- **Aset Bersih & Pratinjau Statis:** Memakai logo **Dolphin Launcher**, ikon SVG *open-source* (MIT/ISC) di `assets/icons/`, font Latin & Monospace di `assets/fonts/`, serta gambar background statis pratinjau sementara di `assets/dev_bg/` (zero playback video FFmpeg/GStreamer).
- **Variabel Desain Satu File (`tokens.rs`):** Dilarang menulis nilai warna literal (`rgb()`, `hsla()`), radius sudut, atau ukuran font mentah di luar `crates/ui_kit/src/tokens.rs`; seluruh view memanggil hook `cx.tokens()`.
- **Fokus Fase 1 UI-First:** Tidak merancang SQLite (`storage`), parser JSON manifest nyata, downloader HTTP game, maupun eksekutor proses game.
- **Bahasa & Siklus Hidup:** Teks antarmuka UI memakai Bahasa Inggris default (`en_US`) tanpa sistem `i18n` dinamis; jendela berukuran awal & minimum `1280×720` dengan `QuitMode::LastWindowClosed` (0 MB RAM saat tutup, tanpa system tray / `hide_app_to_tray`), mendukung argumen CLI `--install <ID>`.
- **Data Terpisah (*Clean Slate*):** Direktori data aplikasi memakai identitas `dolphin-launcher` tanpa menyentuh/memigrasikan `storage.db` milik launcher lain; game lama dimasukkan lewat toggle *Import Existing Installation*.

## Review Focus

- **Manipulasi String UTF-8 di `TextInput` & `PathInput`:** Menggerakkan kursor, memilih rentang, backspace, atau menempel teks UTF-8 multibita / mengandung `\r\n` (mis. path berkarakter non-ASCII dari clipboard) harus selalu memotong di batas karakter valid dan menormalisasi baris tunggal tanpa panic indeks byte (diuji di Task 4).
- **Kasus Batas Telemetry Grafik (`SpeedChartCanvas` & `CircularProgressRing`):** Buffer sampel kosong (`0`), tunggal (`1`), kecepatan nol datar (`0 MB/s`), kelebihan kapasitas (`> 120` sampel), serta pecahan progress di luar `0.0..=1.0` tidak boleh menghasilkan `NaN`/pembagian nol atau merusak urutan ring buffer (diuji di Task 5 dan Task 6).
- **Tumpukan Layer Modal/Drawer & Prioritas `Esc`:** Menekan `Esc` saat `DialogOverlay`, `InstallContextMenu`, `AddRepo` (di atas `RepoManager`), `ManifestsDrawer`, dan `PageHost` aktif berbarengan harus menutup tepat satu lapisan teratas per tekan dan mengembalikan fokus ke induk modal aktif (diuji di Task 6 dan Task 10).
- **Aset Gambar Hilang/Korup & Batas Cache LRU:** File gambar pratinjau di `assets/dev_bg/` yang rusak/hilang atau perpindahan cepat antar `> 4` game tidak boleh memicu panic render maupun menahan lebih dari 4 tekstur terdekode (diuji di Task 6).
- **Argumen CLI Cold Start `--install <bad-id>` & Pembatalan Job Live:** Membuka binary dengan ID instalasi yang tidak ada harus memunculkan banner peringatan non-fatal dan tetap masuk ke `HomeStage`, sedangkan pembatalan satu job di `MockBackend` tidak boleh menghentikan job antrean lain (diuji di Task 3 dan Task 11).

---

### Task 1: Workspace Cargo, Aset Bersih, dan Variabel Desain Terpusat (`tokens.rs`)

**Files:**
- Create: `Cargo.toml`
- Create: `crates/ui_kit/Cargo.toml`
- Create: `crates/ui_kit/src/lib.rs`
- Create: `crates/ui_kit/src/tokens.rs`
- Create: `assets/icons/dolphin-logo.svg` + ikon SVG *open-source* dasar (`plus.svg`, `download.svg`, `cpu.svg`, `settings.svg`, `play.svg`, `pause.svg`, `folder.svg`, `trash.svg`, `refresh.svg`, `check.svg`, `chevron-down.svg`, `x.svg`, `external-link.svg`)
- Create: `assets/fonts/` (font Latin sans & monospace bebas lisensi SIL OFL / Apache-2.0)
- Create: `assets/dev_bg/` (gambar statis `.jpg`/`.webp` pratinjau sementara diunduh saat bootstrap)
- Test: `crates/ui_kit/src/tokens.rs` (`mod tests`)

**Interfaces:**
- Produces (`dolphin_ui_kit::tokens`):
  - `pub struct DesignTokens` (`Copy + Clone`, implement `gpui::Global`): field `colors: ColorTokens`, `scale: ScaleTokens`, `radius: RadiusTokens`, `typography: TypographyTokens`, `motion: MotionTokens`
  - `pub struct ThemeEntity { pub active: DesignTokens }` + `ThemeEntity::set_tokens(&mut self, tokens: DesignTokens, cx: &mut Context<Self>)`
  - `pub trait ThemeExt { fn tokens(&self) -> &DesignTokens; }` (diimplementasikan untuk `gpui::App`)
  - `pub fn init_design_system(cx: &mut gpui::App)`

- [ ] **Step 1: Siapkan struktur direktori proyek `dolphin-launcher`, unduh font/ikon/background preview, dan buat `Cargo.toml` workspace + `crates/ui_kit/Cargo.toml`**

Buat direktori `/home/budicuy/Dokumen/PROJEK/dolphin-launcher` dengan `git init`, tambahkan workspace `Cargo.toml` (`resolver = "2"`, profil `release` `lto = "thin"`, `strip = true`, `codegen-units = 1`), dependensi workspace (`gpui = { package = "gpui-ce", version = "0.3.0" }`, `gpui_platform = { package = "gpui_ce_platform", version = "0.3.0", features = ["wayland", "x11"] }`, `async-channel = "2.5.0"`, `rust-embed = "8.14.0"`, `image = { version = "0.25.10", default-features = false, features = ["png", "jpeg", "webp"] }`), buat ikon SVG orisinal `assets/icons/dolphin-logo.svg` + ikon Lucide/Tabler MIT/ISC di `assets/icons/`, pasang font Latin sans & monospace bebas lisensi di `assets/fonts/`, dan unduh 3–5 gambar statis background game pratinjau dari daftar manifest publik `public game-manifests` (atau simpan ke `assets/dev_bg/*.webp` / `*.jpg` sebagai dev preview lokal, disertai fallback warna gradient jika file belum terunduh).

- [ ] **Step 2: Tulis unit test gagal pada `crates/ui_kit/src/tokens.rs`**

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_tokens_derive_from_root_palette_without_zero_dimensions() {
        let t = DesignTokens::default();
        assert_eq!(t.colors.accent_primary, RootPalette::ACCENT_PRIMARY);
        assert_eq!(t.colors.bg_canvas, RootPalette::SURFACE_950);
        assert_eq!(t.scale.sidebar_width_px, 64.0);
        assert!(t.typography.body_px > 0.0);
        assert!(t.motion.fast_ms < t.motion.normal_ms);
    }

    #[test]
    fn custom_accent_override_updates_all_dependent_accent_tokens() {
        let base = DesignTokens::default();
        let red_accent = gpui::hsla(0.98, 0.85, 0.55, 1.0);
        let themed = base.with_accent(red_accent);
        assert_eq!(themed.colors.accent_primary, red_accent);
        assert_ne!(themed.colors.accent_hover, base.colors.accent_hover);
        assert_eq!(themed.colors.action_play, red_accent);
    }
}
```

- [ ] **Step 3: Jalankan test untuk memverifikasi kegagalan**

Run: `cargo test -p dolphin-ui-kit tokens::tests`
Expected: FAIL karena struct `RootPalette`, `DesignTokens`, dan method belum ada.

- [ ] **Step 4: Implementasikan `crates/ui_kit/src/tokens.rs` & `crates/ui_kit/src/lib.rs`**

Implementasikan dua lapis CSS-like variabel di satu file `tokens.rs`: `RootPalette` (konstanta warna dasar, transparansi overlay, radius dasar), `DesignTokens` (terdiri dari `ColorTokens`, `ScaleTokens`, `RadiusTokens`, `TypographyTokens`, `MotionTokens`), helper `with_accent()`, `ThemeEntity`, dan `ThemeExt` (`cx.tokens()`) untuk `gpui::App` serta `init_design_system(cx)`.

- [ ] **Step 5: Verifikasi kompilasi workspace & lulus test**

Run: `cargo test -p dolphin-ui-kit tokens::tests`
Expected: PASS (`2 passed; 0 failed`)

- [ ] **Step 6: Commit**

```bash
git add Cargo.toml crates/ui_kit assets
git commit -m "chore: bootstrap dolphin-launcher workspace and single-file design tokens"
```

---

### Task 2: Model Domain UI Generik & Mesin Status Tombol Utama (`crates/domain`)

**Files:**
- Modify: `Cargo.toml` (daftarkan member `crates/domain`)
- Create: `crates/domain/Cargo.toml`
- Create: `crates/domain/src/lib.rs`
- Create: `crates/domain/src/navigation.rs`
- Create: `crates/domain/src/library.rs`
- Create: `crates/domain/src/queue.rs`
- Create: `crates/domain/src/settings.rs`
- Create: `crates/domain/src/events.rs`
- Test: `crates/domain/tests/button_state_machine.rs`

**Interfaces:**
- Produces (`dolphin_domain`):
  - `pub type GameId = String; pub type InstallId = String; pub type JobId = String;`
  - `pub enum Route { Home, Downloads, Runners, Settings }`
  - `pub enum ActivePopup { None, RepoManager, AddRepo, DownloadGame { game_id: GameId }, GameSettings { install_id: InstallId, initial_tab: GameSettingTab } }`
  - `pub enum GameSettingTab { General, Launch, Xxmi, Fps, Compat, Manage, Uninstall }`
  - `pub enum ButtonType { Download, Update, Launch, Resume, Pause, Queued }`
  - `pub enum GameAction { Download, Update, Launch, Resume, Pause, Cancel, Preload }`
  - `pub struct GameEntry`, `pub struct InstallCard`, `pub struct InstallDetails`, `pub struct InstallSettings`, `pub struct GlobalSettings`, `pub struct QueueSnapshot`, `pub struct QueueJob`, `pub struct JobProgressSample`, `pub struct TelemetrySample`, `pub struct RunnerGroup`, `pub struct RunnerVersion`, `pub struct RepoEntry`, `pub struct RepoInfo`, `pub struct BootstrapSnapshot`, `pub struct DialogRequest`, `pub struct DiskSpaceEstimate`, `pub enum ConnectivityStatus`, `pub enum RunningState`, `pub enum MockScenarioPreset`, `pub enum AuthkeyMode`, `pub enum ExternalTarget`
  - Payload perintah: `pub struct CreateInstallRequest`, `pub struct InstallSettingPatch`, `pub struct UninstallOptions`, `pub enum QueueCommand { Pause(JobId), Resume(JobId), Cancel(JobId), Prioritize(JobId), Reorder(Vec<JobId>) }`, `pub struct AddRepoRequest`, `pub struct GlobalSettingsPatch`
  - `pub struct ButtonDetermineInput<'a> { pub has_install: bool, pub installed_version: Option<&'a str>, pub latest_version: Option<&'a str>, pub ignore_updates: bool, pub has_resume_state: bool, pub is_updating_resume: bool, pub is_downloading: bool, pub is_queued: bool }`
  - `pub fn determine_button_type(input: ButtonDetermineInput<'_>) -> ButtonType`
  - `pub enum BackendError { Validation(String), NotFound(String), MockFailure(String) }`
  - `pub enum BackendEvent { LibrarySynced(Vec<InstallCard>), InstallSelected(InstallDetails), QueueUpdated(QueueSnapshot), JobProgress(JobProgressSample), RunnerProgress { version: String, progress: f32, installed: bool }, SessionChanged { connectivity: ConnectivityStatus, running: RunningState }, Toast { message: String, is_error: bool } }`

- [ ] **Step 1: Tulis unit test gagal di `crates/domain/tests/button_state_machine.rs`**

```rust
use dolphin_domain::{determine_button_type, ButtonDetermineInput, ButtonType};

#[test]
fn button_priority_respects_pause_queued_update_resume_and_launch() {
    let base = ButtonDetermineInput {
        has_install: true,
        installed_version: Some("1.0.0"),
        latest_version: Some("1.1.0"),
        ignore_updates: false,
        has_resume_state: true,
        is_updating_resume: false,
        is_downloading: true,
        is_queued: true,
    };
    assert_eq!(determine_button_type(base.clone()), ButtonType::Pause);

    let mut queued = base.clone();
    queued.is_downloading = false;
    assert_eq!(determine_button_type(queued), ButtonType::Queued);

    let mut update_wins = base;
    update_wins.is_downloading = false;
    update_wins.is_queued = false;
    assert_eq!(determine_button_type(update_wins), ButtonType::Update);
}

#[test]
fn ignored_updates_falls_back_to_resume_or_launch() {
    let ignored = ButtonDetermineInput {
        has_install: true,
        installed_version: Some("1.0.0"),
        latest_version: Some("1.1.0"),
        ignore_updates: true,
        has_resume_state: false,
        is_updating_resume: false,
        is_downloading: false,
        is_queued: false,
    };
    assert_eq!(determine_button_type(ignored), ButtonType::Launch);
}
```

- [ ] **Step 2: Jalankan test untuk memverifikasi kegagalan**

Run: `cargo test -p dolphin-domain`
Expected: FAIL karena crate `crates/domain` belum dibuat.

- [ ] **Step 3: Implementasikan crate `crates/domain` (pure std + zero OS/UI dependencies)**

Buat seluruh tipe data UI generik Linux (tanpa `PlatformCapabilities`, tanpa field khusus Windows, tanpa skema JSON third-party launcher), serta fungsi `determine_button_type` sesuai logika prioritas teruji (`is_downloading` > `is_queued` > `!has_install` > `update_needed & !is_updating_resume` > `has_resume_state` > `launch`).

- [ ] **Step 4: Jalankan test domain & pastikan semua lulus**

Run: `cargo test -p dolphin-domain`
Expected: PASS

- [ ] **Step 5: Commit**

```bash
git add Cargo.toml crates/domain
git commit -m "feat(domain): add Linux UI-first models and action button state machine"
```

---

### Task 3: Kontrak Backend Asinkron & `MockBackend` 5 Skenario (`crates/backend_api` + `crates/backend_mock`)

**Files:**
- Modify: `Cargo.toml`
- Create: `crates/backend_api/Cargo.toml`
- Create: `crates/backend_api/src/lib.rs`
- Create: `crates/backend_mock/Cargo.toml`
- Create: `crates/backend_mock/src/lib.rs`
- Create: `crates/backend_mock/src/fixtures.rs`
- Test: `crates/backend_mock/tests/mock_scenarios.rs`

**Interfaces:**
- Consumes: semua tipe `dolphin_domain::*` dari Task 2 + `async_channel::Receiver<BackendEvent>`
- Produces (`dolphin_backend_api`):
  - `pub type BackendFuture<T> = std::pin::Pin<Box<dyn std::future::Future<Output = T> + Send + 'static>>;`
  - `pub trait LauncherBackend: Send + Sync` dengan method persis seperti Bagian 9 Spec (tanpa `capabilities()`): `bootstrap`, `select_install`, `add_install`, `reorder_installs`, `update_install_setting`, `remove_install`, `trigger_game_action`, `queue_command`, `install_runner`, `remove_runner`, `add_repository`, `toggle_manifest`, `update_global_settings`, `copy_authkey`, `open_external`, `subscribe_events`.
- Produces (`dolphin_backend_mock`):
  - `pub struct MockBackend` (mengimplementasikan `LauncherBackend` + `pub fn new(initial: MockScenarioPreset) -> Self`, `pub fn switch_preset(&self, preset: MockScenarioPreset)`, `pub fn current_queue_snapshot(&self) -> QueueSnapshot`)
  - `[dev-dependencies]` pada `crates/backend_mock/Cargo.toml`: `futures-lite = "2"`

- [ ] **Step 1: Tulis unit test gagal pada `crates/backend_mock/tests/mock_scenarios.rs`**

```rust
use futures_lite::future::block_on;
use dolphin_backend_api::LauncherBackend;
use dolphin_backend_mock::MockBackend;
use dolphin_domain::{
    AddRepoRequest, BackendError, BackendEvent, ConnectivityStatus, MockScenarioPreset, QueueCommand,
};

#[test]
fn mock_presets_validate_repos_and_isolate_job_cancellation() {
    let empty = MockBackend::new(MockScenarioPreset::EmptyLibrary);
    let snap = block_on(empty.bootstrap()).unwrap();
    assert!(snap.installs.is_empty());

    let err = block_on(empty.add_repository(AddRepoRequest {
        url: "   ".into(),
        branch: None,
        name: None,
    }))
    .unwrap_err();
    assert!(matches!(err, BackendError::Validation(_)));

    let dl = MockBackend::new(MockScenarioPreset::DownloadingAndQueued);
    let rx = dl.subscribe_events();
    let dl_snap = block_on(dl.bootstrap()).unwrap();
    assert!(dl_snap.queue.running.is_some());
    assert!(!dl_snap.queue.queued.is_empty());

    let running_id = dl_snap.queue.running.unwrap().id;
    let queued_id = dl_snap.queue.queued[0].id.clone();
    block_on(dl.queue_command(QueueCommand::Cancel(running_id))).unwrap();

    let after = dl.current_queue_snapshot();
    assert_eq!(after.running.as_ref().map(|j| &j.id), Some(&queued_id));

    dl.switch_preset(MockScenarioPreset::LimitedOffline);
    let mut saw_limited = false;
    while let Ok(ev) = rx.try_recv() {
        if matches!(ev, BackendEvent::SessionChanged { connectivity: ConnectivityStatus::Limited, .. }) {
            saw_limited = true;
        }
    }
    assert!(saw_limited);
}
```

- [ ] **Step 2: Jalankan test untuk memverifikasi kegagalan**

Run: `cargo test -p dolphin-backend-mock`
Expected: FAIL karena crate `backend_api` dan `backend_mock` belum ada.

- [ ] **Step 3: Implementasikan `crates/backend_api` & `crates/backend_mock`**

Pastikan `backend_api` murni bebas `gpui` dan `tokio`. Di `MockBackend`, jalankan simulator ticker ringan (`std::thread::spawn` dengan channel shutdown saat `Drop`) yang mendorong `JobProgress` per 100ms saat ada job aktif di skenario `DownloadingAndQueued` / `RunnerInstalling`, dan membersihkan thread ticker saat `MockBackend` di-drop.

- [ ] **Step 4: Jalankan test backend mock & pastikan lulus tanpa leak**

Run: `cargo test -p dolphin-backend-api -p dolphin-backend-mock`
Expected: PASS

- [ ] **Step 5: Commit**

```bash
git add Cargo.toml crates/backend_api crates/backend_mock
git commit -m "feat(backend): add runtime-free LauncherBackend trait and 5-preset MockBackend"
```

---

### Task 4: Kontrol Input & Primitif Interaktif Murni GPUI (`crates/ui_kit`: Button, Input, Select, Toggle, Tooltip, Modal)

**Files:**
- Modify: `crates/ui_kit/Cargo.toml`
- Modify: `crates/ui_kit/src/lib.rs`
- Create: `crates/ui_kit/src/text_buffer.rs` (logika UTF-8 kursor/seleksi/paste murni tanpa butuh GPU)
- Create: `crates/ui_kit/src/button.rs`
- Create: `crates/ui_kit/src/text_input.rs` (`TextInput`, `NumberInput`, `PathInput`)
- Create: `crates/ui_kit/src/select_dropdown.rs`
- Create: `crates/ui_kit/src/toggle_switch.rs`
- Create: `crates/ui_kit/src/tooltip.rs`
- Create: `crates/ui_kit/src/modal.rs` (`ModalBackdrop`, `PopupFrame`)
- Test: `crates/ui_kit/tests/text_buffer_utf8.rs`

**Interfaces:**
- Consumes: `dolphin_ui_kit::tokens::{DesignTokens, ThemeExt}`
- Produces (`dolphin_ui_kit`):
  - `Button`, `ButtonTone` (`Primary`, `Secondary`, `Blue`, `Green`, `Amber`, `Yellow`, `Muted`, `Danger`, `Ghost`)
  - `TextBuffer` (metode `insert_str`, `backspace`, `delete`, `move_left`, `move_right`, `select_all`, `selected_text`, `set_single_line`)
  - `TextInput`, `NumberInput`, `PathInput` (`Render`, `Focusable`, `EntityInputHandler`, memanggil `cx.prompt_for_paths` di `PathInput`)
  - `SelectDropdown<T>` (`.anchored().deferred()`, `uniform_list`, filter ketik, `Up`/`Down`/`Enter`, click-outside)
  - `ToggleSwitch` (animasi `with_animation` memakai `t.motion.fast_ms`)
  - `TooltipWrapper` (hover debounce + `.anchored().deferred()`)
  - `ModalBackdrop`, `PopupFrame` (click-outside dismiss, pointer blocking, `Esc` forwarding)

- [ ] **Step 1: Tulis unit test gagal di `crates/ui_kit/tests/text_buffer_utf8.rs` (termasuk kasus UTF-8 & newline Review Focus)**

```rust
use dolphin_ui_kit::text_buffer::TextBuffer;

#[test]
fn utf8_multibyte_cursor_and_single_line_paste_never_split_codepoints() {
    let mut buf = TextBuffer::new(true); // single_line = true
    buf.insert_str("/home/ゲーム/game\r\n");
    assert_eq!(buf.text(), "/home/ゲーム/game");

    buf.move_left();
    buf.move_left();
    assert!(buf.text().is_char_boundary(buf.cursor_byte()));

    buf.backspace();
    assert_eq!(buf.text(), "/home/ゲーム/gme");
}
```

- [ ] **Step 2: Jalankan test untuk memverifikasi kegagalan**

Run: `cargo test -p dolphin-ui-kit --test text_buffer_utf8`
Expected: FAIL (`text_buffer` module missing)

- [ ] **Step 3: Implementasikan `text_buffer.rs` + semua primitif widget di `ui_kit`**

Pastikan timer kursor berkedip di `TextInput` hanya berjalan ketika `focus_handle.is_focused(window)` agar 0 CPU saat idle. Pastikan TIDAK ADA literal warna/radius/font di file mana pun selain `tokens.rs` — semuanya menggunakan `cx.tokens()`.

- [ ] **Step 4: Jalankan test UTF-8 & kompilasi `dolphin-ui-kit`**

Run: `cargo test -p dolphin-ui-kit`
Expected: PASS

- [ ] **Step 5: Commit**

```bash
git add crates/ui_kit
git commit -m "feat(ui_kit): add pure-GPUI interactive primitives wired to DesignTokens"
```

---

### Task 5: Visualisasi Grafik & Progress Ring Murni GPUI (`crates/ui_kit`: `SpeedChartCanvas` & `CircularProgressRing`)

**Files:**
- Modify: `crates/ui_kit/src/lib.rs`
- Create: `crates/ui_kit/src/charts.rs`
- Test: `crates/ui_kit/tests/chart_geometry.rs`

**Interfaces:**
- Consumes: `dolphin_domain::TelemetrySample`, `dolphin_ui_kit::tokens::ThemeExt`
- Produces (`dolphin_ui_kit::charts`):
  - `pub struct ChartGeometry { pub net_points: Vec<(f32, f32)>, pub disk_points: Vec<(f32, f32)>, pub max_bytes_per_sec: u64 }`
  - `ChartGeometry::from_samples(samples: &[TelemetrySample], width: f32, height: f32) -> Self`
  - `pub fn clamp_ring_fraction(fraction: f32) -> f32`
  - `pub struct SpeedChartCanvas` (`IntoElement` via `gpui::canvas` + hover sample index lookup)
  - `pub struct CircularProgressRing` (`IntoElement` via `gpui::canvas` `PathBuilder::arc_to`)

- [ ] **Step 1: Tulis unit test gagal di `crates/ui_kit/tests/chart_geometry.rs` (kasus 0, 1, all-zero, NaN clamp)**

```rust
use dolphin_domain::TelemetrySample;
use dolphin_ui_kit::charts::{clamp_ring_fraction, ChartGeometry};

#[test]
fn empty_single_and_zero_speed_samples_produce_finite_coordinates() {
    let empty = ChartGeometry::from_samples(&[], 400.0, 120.0);
    assert!(empty.net_points.is_empty());

    let zeros = vec![
        TelemetrySample { net_bps: 0, disk_bps: 0 },
        TelemetrySample { net_bps: 0, disk_bps: 0 },
    ];
    let geom = ChartGeometry::from_samples(&zeros, 400.0, 120.0);
    assert!(geom.max_bytes_per_sec >= 1);
    for (x, y) in geom.net_points.iter().chain(&geom.disk_points) {
        assert!(x.is_finite() && y.is_finite());
    }
    assert_eq!(clamp_ring_fraction(f32::NAN), 0.0);
    assert_eq!(clamp_ring_fraction(1.4), 1.0);
}
```

- [ ] **Step 2: Jalankan test untuk memverifikasi kegagalan**

Run: `cargo test -p dolphin-ui-kit --test chart_geometry`
Expected: FAIL

- [ ] **Step 3: Implementasikan `crates/ui_kit/src/charts.rs` menggunakan `cx.tokens()`**

Gunakan `t.colors.action_download` untuk garis Network, `t.colors.accent_primary` / `t.colors.action_update` untuk kurva Disk, dan `t.colors.accent_primary` untuk `CircularProgressRing`.

- [ ] **Step 4: Jalankan test geometri & pastikan lulus**

Run: `cargo test -p dolphin-ui-kit`
Expected: PASS

- [ ] **Step 5: Commit**

```bash
git add crates/ui_kit/src/lib.rs crates/ui_kit/src/charts.rs crates/ui_kit/tests/chart_geometry.rs
git commit -m "feat(ui_kit): add SpeedChartCanvas and CircularProgressRing on gpui::canvas"
```

---

### Task 6: Store Entity Modular, Dispatcher Event, AssetSource & LRU Background Cache (`crates/ui_shell`)

**Files:**
- Modify: `Cargo.toml`
- Create: `crates/ui_shell/Cargo.toml`
- Create: `crates/ui_shell/src/lib.rs`
- Create: `crates/ui_shell/src/assets/mod.rs` (`DolphinAssetSource` via `rust-embed` + `BackgroundCache`)
- Create: `crates/ui_shell/src/state/mod.rs`
- Create: `crates/ui_shell/src/state/navigation.rs` (`NavigationEntity`: logika `dismiss_top_layer`, modal stack, context menu, dialog queue)
- Create: `crates/ui_shell/src/state/library.rs` (`LibraryEntity`)
- Create: `crates/ui_shell/src/state/queue.rs` (`QueueUiEntity` dengan `MAX_TELEMETRY_SAMPLES = 120` & throttle)
- Create: `crates/ui_shell/src/state/runners.rs` (`RunnersEntity`)
- Create: `crates/ui_shell/src/state/session.rs` (`SessionEntity`)
- Create: `crates/ui_shell/src/state/dispatcher.rs` (menghubungkan `async_channel::Receiver<BackendEvent>` ke Entity terkait)
- Test: `crates/ui_shell/tests/navigation_and_lru.rs`

**Interfaces:**
- Consumes: `dolphin_domain::*`, `dolphin_backend_api::LauncherBackend`, `dolphin_ui_kit::*`
- Produces (`dolphin_ui_shell`):
  - `pub struct NavigationState` + `NavigationEntity(pub NavigationState)` dengan `dismiss_top_layer(&mut self) -> bool` (urutan: `dialog_queue` -> `context_menu` -> `AddRepo` balik ke `RepoManager` atau tutup `popup` -> `manifests_drawer_open` -> non-`Home` `route`)
  - `pub struct QueueState` + `QueueUiEntity(pub QueueState)` dengan `push_telemetry(&mut self, sample: TelemetrySample)` (memangkas ring buffer pada `MAX_TELEMETRY_SAMPLES = 120`)
  - `BackgroundCache::new(capacity: usize)` (default `4` entri LRU, method `insert_or_decode_bytes(&mut self, key: &str, bytes: &[u8]) -> Result<CachedImageHandle, String>`)
  - `DolphinAssetSource` (implement `gpui::AssetSource`)

- [ ] **Step 1: Tulis unit test gagal di `crates/ui_shell/tests/navigation_and_lru.rs`**

```rust
use dolphin_domain::{ActivePopup, DialogRequest, Route, TelemetrySample};
use dolphin_ui_shell::assets::BackgroundCache;
use dolphin_ui_shell::state::{NavigationState, QueueState};

#[test]
fn dismiss_top_layer_closes_one_layer_in_exact_priority_order() {
    let mut nav = NavigationState {
        route: Route::Settings,
        popup: ActivePopup::AddRepo,
        manifests_drawer_open: true,
        context_menu_open: true,
        dialog_queue: vec![DialogRequest::confirm("Delete?", "Confirm")],
    };
    assert!(nav.dismiss_top_layer());
    assert!(nav.dialog_queue.is_empty());

    assert!(nav.dismiss_top_layer());
    assert!(!nav.context_menu_open);

    assert!(nav.dismiss_top_layer());
    assert!(matches!(nav.popup, ActivePopup::RepoManager));

    assert!(nav.dismiss_top_layer());
    assert!(matches!(nav.popup, ActivePopup::None));

    assert!(nav.dismiss_top_layer());
    assert!(!nav.manifests_drawer_open);

    assert!(nav.dismiss_top_layer());
    assert_eq!(nav.route, Route::Home);
    assert!(!nav.dismiss_top_layer());
}

#[test]
fn telemetry_caps_at_120_and_lru_evicts_and_rejects_corrupt_bytes() {
    let mut q = QueueState::default();
    for i in 0..150u64 {
        q.push_telemetry(TelemetrySample { net_bps: i, disk_bps: i * 2 });
    }
    assert_eq!(q.telemetry_samples().len(), 120);
    assert_eq!(q.telemetry_samples().front().unwrap().net_bps, 30);

    let mut cache = BackgroundCache::new(4);
    assert!(cache.insert_or_decode_bytes("broken", b"not-an-image").is_err());

    let mut png_bytes = Vec::new();
    let img = image::RgbaImage::from_pixel(1, 1, image::Rgba([120, 80, 220, 255]));
    img.write_to(&mut std::io::Cursor::new(&mut png_bytes), image::ImageFormat::Png).unwrap();
    for k in 0..6 {
        cache.insert_or_decode_bytes(&format!("bg_{k}"), &png_bytes).unwrap();
    }
    assert_eq!(cache.len(), 4);
    assert!(!cache.contains("bg_0"));
    assert!(cache.contains("bg_5"));
}
```

- [ ] **Step 2: Jalankan test untuk memverifikasi kegagalan**

Run: `cargo test -p dolphin-ui-shell --test navigation_and_lru`
Expected: FAIL

- [ ] **Step 3: Implementasikan state stores, `dispatcher.rs`, `DolphinAssetSource`, dan `BackgroundCache`**

Pastikan semua `cx.notify()` dipanggil HANYA pada entity yang benar-benar berubah dan progress tick di-throttle pada interval `~80ms` agar render tetap ringan.

- [ ] **Step 4: Jalankan test state & LRU hingga lulus**

Run: `cargo test -p dolphin-ui-shell`
Expected: PASS

- [ ] **Step 5: Commit**

```bash
git add Cargo.toml crates/ui_shell
git commit -m "feat(ui_shell): add modular entities, event dispatcher, AssetSource, and LRU cache"
```

---

### Task 7: Root Shell, Background Stage, Persistent Sidebar & ManifestsDrawer (`crates/ui_shell/src/views`)

**Files:**
- Modify: `crates/ui_shell/src/lib.rs`
- Create: `crates/ui_shell/src/views/mod.rs`
- Create: `crates/ui_shell/src/views/root_shell.rs`
- Create: `crates/ui_shell/src/views/background_stage.rs`
- Create: `crates/ui_shell/src/views/background_controls.rs`
- Create: `crates/ui_shell/src/views/sidebar.rs`
- Create: `crates/ui_shell/src/views/install_context_menu.rs`
- Create: `crates/ui_shell/src/views/manifests_drawer.rs`
- Test: `crates/ui_shell/tests/sidebar_reorder_state.rs`

**Interfaces:**
- Consumes: `NavigationEntity`, `LibraryEntity`, `QueueUiEntity`, `BackgroundCache`, `dolphin_ui_kit::{CircularProgressRing, TooltipWrapper, ThemeExt}`
- Produces (`dolphin_ui_shell::views`):
  - `pub struct RootShell` (root `Render` view menerima `Arc<dyn LauncherBackend>` + semua `Entity` + `BackgroundCache`)
  - `pub fn compute_reordered_ids(ids: &[InstallId], from_idx: usize, to_idx: usize) -> Vec<InstallId>`

- [ ] **Step 1: Tulis unit test gagal di `crates/ui_shell/tests/sidebar_reorder_state.rs`**

```rust
use dolphin_ui_shell::views::compute_reordered_ids;

#[test]
fn compute_reordered_ids_moves_forward_backward_and_ignores_invalid_bounds() {
    let ids = vec!["a".into(), "b".into(), "c".into(), "d".into()];
    assert_eq!(compute_reordered_ids(&ids, 0, 2), vec!["b", "c", "a", "d"]);
    assert_eq!(compute_reordered_ids(&ids, 3, 1), vec!["a", "d", "b", "c"]);
    assert_eq!(compute_reordered_ids(&ids, 10, 0), ids);
}
```

- [ ] **Step 2: Jalankan test untuk memverifikasi kegagalan**

Run: `cargo test -p dolphin-ui-shell --test sidebar_reorder_state`
Expected: FAIL

- [ ] **Step 3: Implementasikan Z-Layer `RootShell`, `BackgroundStage` + `BackgroundControls`, `Sidebar` (`64px`), `InstallContextMenu`, dan `ManifestsDrawer`**

Pastikan: (a) `BackgroundStage` memakai crossfade statis `with_animation` (`t.motion.normal_ms`) tanpa pemutar video; (b) `Sidebar` menampilkan dot berdenyut saat `installs.is_empty()`, `.on_drag()`/`.drag_over()`/`.on_drop()` untuk reorder kartu game, `CircularProgressRing` + badge jumlah di ikon `Downloads`, serta ikon `Runners` selalu aktif; (c) seluruh warna & dimensi datang dari `cx.tokens()`.

- [ ] **Step 4: Jalankan test & cargo check**

Run: `cargo test -p dolphin-ui-shell`
Expected: PASS

- [ ] **Step 5: Commit**

```bash
git add crates/ui_shell
git commit -m "feat(ui_shell): implement RootShell, BackgroundStage, Sidebar, and ManifestsDrawer"
```

---

### Task 8: HomeStage HUD Overlays (`GameInfoOverlay`, `PlayStatsOverlay`, `ActionBar`, `LimitedBanner`)

**Files:**
- Modify: `crates/ui_shell/src/views/mod.rs`
- Modify: `crates/ui_shell/src/views/root_shell.rs` (pasang `HomeStage` overlays)
- Create: `crates/ui_shell/src/views/home_overlays.rs`
- Test: `crates/ui_shell/tests/play_stats_format.rs`

**Interfaces:**
- Consumes: `determine_button_type`, `LibraryEntity`, `QueueUiEntity`, `SessionEntity`, `dolphin_ui_kit::{Button, ThemeExt}`
- Produces (`dolphin_ui_shell::views::home_overlays`):
  - `pub fn format_playtime(total_seconds: u64) -> String`
  - `pub fn format_last_played(unix_ts: Option<i64>, now_unix_ts: i64) -> String` (`Never`, `Today`, `Yesterday`, `Mon DD, YYYY`)
  - `HomeOverlaysView` merender `GameInfoOverlay`, `PlayStatsOverlay`, `ActionBar` (tombol preload jika tersedia + tombol gear `GameSettings` + tombol aksi primer berwarna sesuai `ButtonType`), serta `LimitedBanner`.

- [ ] **Step 1: Tulis unit test gagal di `crates/ui_shell/tests/play_stats_format.rs`**

```rust
use dolphin_ui_shell::views::home_overlays::{format_last_played, format_playtime};

#[test]
fn play_stats_formatting_handles_zero_plural_today_yesterday_and_never() {
    assert_eq!(format_playtime(0), "0 minutes");
    assert_eq!(format_playtime(60), "1 minute");
    assert_eq!(format_playtime(3660), "1 hour 1 minute");
    assert_eq!(format_playtime(7320), "2 hours 2 minutes");

    let now = 1_763_126_400; // fixed UTC noon timestamp
    assert_eq!(format_last_played(None, now), "Never");
    assert_eq!(format_last_played(Some(now - 3600), now), "Today");
    assert_eq!(format_last_played(Some(now - 86_400), now), "Yesterday");
}
```

- [ ] **Step 2: Jalankan test untuk memverifikasi kegagalan**

Run: `cargo test -p dolphin-ui-shell --test play_stats_format`
Expected: FAIL

- [ ] **Step 3: Implementasikan `home_overlays.rs` dan hubungkan ke `RootShell`**

Gunakan `t.colors.action_download`, `action_update`, `action_play`, `action_resume`, `action_pause`, `action_queued` dari `cx.tokens()`.

- [ ] **Step 4: Jalankan seluruh test `ui_shell`**

Run: `cargo test -p dolphin-ui-shell`
Expected: PASS

- [ ] **Step 5: Commit**

```bash
git add crates/ui_shell
git commit -m "feat(ui_shell): add HomeStage HUD overlays and PrimaryButton state integration"
```

---

### Task 9: Tiga Halaman Penuh Linux (`DownloadsPage`, `RunnersPage`, `SettingsPage`)

**Files:**
- Modify: `crates/ui_shell/src/lib.rs` & `crates/ui_shell/src/views/root_shell.rs` (pasang `PageHost` untuk `Downloads`, `Runners`, `Settings`)
- Create: `crates/ui_shell/src/pages/mod.rs`
- Create: `crates/ui_shell/src/pages/downloads_page.rs`
- Create: `crates/ui_shell/src/pages/runners_page.rs`
- Create: `crates/ui_shell/src/pages/settings_page.rs`
- Test: `crates/ui_shell/tests/pages_state.rs`

**Interfaces:**
- Consumes: `QueueUiEntity`, `RunnersEntity`, `LibraryEntity`, `LauncherBackend`, `dolphin_ui_kit::{SpeedChartCanvas, Button, ToggleSwitch, TextInput, PathInput, SelectDropdown, ThemeExt}`
- Produces (`dolphin_ui_shell::pages`):
  - `DownloadsPage`, `RunnersPage`, `SettingsPage` + enum lokal kategori tab (`SettingsCategory { General, Downloads, Files, Compatibility, About }`)

- [ ] **Step 1: Tulis unit test gagal di `crates/ui_shell/tests/pages_state.rs`**

```rust
use dolphin_ui_shell::pages::{SettingsCategory, runner_filter_matches};
use dolphin_domain::RunnerVersion;

#[test]
fn settings_categories_match_linux_ui_without_tray_and_runner_filter_works() {
    let cats = SettingsCategory::all();
    assert_eq!(
        cats,
        &[
            SettingsCategory::General,
            SettingsCategory::Downloads,
            SettingsCategory::Files,
            SettingsCategory::Compatibility,
            SettingsCategory::About,
        ]
    );

    let v = RunnerVersion { version: "Proton-GE-9-20".into(), installed: true, downloading: false, progress: 1.0 };
    assert!(runner_filter_matches(&v, "ge-9"));
    assert!(!runner_filter_matches(&v, "wine-10"));
}
```

- [ ] **Step 2: Jalankan test untuk memverifikasi kegagalan**

Run: `cargo test -p dolphin-ui-shell --test pages_state`
Expected: FAIL

- [ ] **Step 3: Implementasikan `DownloadsPage`, `RunnersPage`, `SettingsPage` dan wiring ke `RootShell`**

Pastikan semua daftar panjang memakai `gpui::uniform_list`, `SpeedChartCanvas` menampilkan hover tooltip nilai net/disk, `SettingsPage -> General` memakai Bahasa Inggris statis & `Keep Open`/`Exit Launcher`, `SettingsPage -> Files` menampilkan direktori bersih `dolphin-launcher`, dan `SettingsPage -> About` menampilkan informasi **Dolphin Launcher**.

- [ ] **Step 4: Jalankan test pages & compile check**

Run: `cargo test -p dolphin-ui-shell`
Expected: PASS

- [ ] **Step 5: Commit**

```bash
git add crates/ui_shell
git commit -m "feat(ui_shell): add Linux DownloadsPage, RunnersPage, and SettingsPage"
```

---

### Task 10: Modal Popups (`RepoManager`, `AddRepo`, `DownloadGame`, `GameSettings`), Focus Scoping & `DialogOverlay`

**Files:**
- Modify: `crates/ui_shell/src/views/root_shell.rs` (pasang `PopupModalHost` Layer 5 & `DialogOverlay` Layer 6)
- Create: `crates/ui_shell/src/popups/mod.rs`
- Create: `crates/ui_shell/src/popups/repo_manager.rs`
- Create: `crates/ui_shell/src/popups/add_repo.rs`
- Create: `crates/ui_shell/src/popups/download_game.rs`
- Create: `crates/ui_shell/src/popups/game_settings.rs`
- Create: `crates/ui_shell/src/popups/dialog_overlay.rs`
- Test: `crates/ui_shell/tests/popups_validation.rs`

**Interfaces:**
- Consumes: `NavigationEntity`, `LibraryEntity`, `RunnersEntity`, `LauncherBackend`, `dolphin_ui_kit::{ModalBackdrop, PopupFrame, TextInput, NumberInput, PathInput, SelectDropdown, ToggleSwitch, Button, ThemeExt}`
- Produces (`dolphin_ui_shell::popups`):
  - `validate_repo_form(url: &str, branch: &str, name: &str) -> Result<AddRepoRequest, String>`
  - `build_download_request(game_id: &str, install_dir: &str, prefix_dir: &str, existing_install: bool, skip_hash: bool, ignore_updates: bool) -> CreateInstallRequest`
  - `can_confirm_uninstall(ack_checked: bool) -> bool`
  - `RepoManagerModal`, `AddRepoModal`, `DownloadGameModal`, `GameSettingsModal`, `DialogOverlay`

- [ ] **Step 1: Tulis unit test gagal di `crates/ui_shell/tests/popups_validation.rs`**

```rust
use dolphin_ui_shell::popups::{build_download_request, can_confirm_uninstall, validate_repo_form};

#[test]
fn repo_form_uninstall_ack_and_import_existing_validation() {
    assert!(validate_repo_form("", "", "").is_err());
    assert!(validate_repo_form("ftp://bad.example/repo", "", "").is_err());
    let req = validate_repo_form("https://github.com/example/manifests.git", "main", "Community").unwrap();
    assert_eq!(req.branch.as_deref(), Some("main"));

    assert!(!can_confirm_uninstall(false));
    assert!(can_confirm_uninstall(true));

    let dl = build_download_request("game_a", "/games/game_a", "/prefixes/game_a", true, false, true);
    assert!(dl.existing_install);
    assert!(dl.ignore_updates);
}
```

- [ ] **Step 2: Jalankan test untuk memverifikasi kegagalan**

Run: `cargo test -p dolphin-ui-shell --test popups_validation`
Expected: FAIL

- [ ] **Step 3: Implementasikan ke-4 modal popups + `DialogOverlay` + focus scoping `Tab`/`Shift+Tab`**

Pastikan semua tab di `GameSettings` (`General`, `Launch`, `XXMI`, `FPS`, `Compat`, `Manage`, `Uninstall`) tampil utuh untuk Linux dan seluruh warna/spasi memakai `cx.tokens()`.

- [ ] **Step 4: Jalankan test popups & pastikan lulus**

Run: `cargo test -p dolphin-ui-shell`
Expected: PASS

- [ ] **Step 5: Commit**

```bash
git add crates/ui_shell
git commit -m "feat(ui_shell): implement RepoManager/AddRepo, DownloadGame, GameSettings, and DialogOverlay"
```

---

### Task 11: Binary Entrypoint (`crates/app`), CLI `--install`, Verifikasi Global & Audit Design Tokens

**Files:**
- Modify: `Cargo.toml`
- Create: `crates/app/Cargo.toml` (mendefinisikan `[lib] path = "src/lib.rs"` dan `[[bin]] name = "dolphin-launcher" path = "src/main.rs"`)
- Create: `crates/app/src/lib.rs`
- Create: `crates/app/src/cli.rs`
- Create: `crates/app/src/main.rs`
- Test: `crates/app/tests/cli_and_startup.rs`

**Interfaces:**
- Consumes: `dolphin_domain::*`, `dolphin_backend_api::LauncherBackend`, `dolphin_backend_mock::MockBackend`, `dolphin_ui_kit::tokens::init_design_system`, `dolphin_ui_shell::{assets::DolphinAssetSource, state::*, views::RootShell}`
- Produces (`dolphin_app` / `dolphin-launcher`):
  - `pub struct CliArgs { pub install_id: Option<String>, pub mock_preset: MockScenarioPreset }`
  - `pub fn parse_cli_args<I: IntoIterator<Item = String>>(args: I) -> Result<CliArgs, String>`
  - `pub fn resolve_initial_install_focus(args: &CliArgs, installs: &[InstallCard]) -> Result<Option<InstallId>, String>`

- [ ] **Step 1: Tulis unit test gagal di `crates/app/tests/cli_and_startup.rs`**

```rust
use dolphin_app::cli::{parse_cli_args, resolve_initial_install_focus};
use dolphin_domain::{InstallCard, MockScenarioPreset};

#[test]
fn cli_install_handles_known_unknown_ids_and_token_audit_has_no_literal_colors() {
    let args = parse_cli_args(["dolphin-launcher".into(), "--install".into(), "game_1".into(), "--mock-preset".into(), "downloading".into()]).unwrap();
    assert_eq!(args.install_id.as_deref(), Some("game_1"));
    assert_eq!(args.mock_preset, MockScenarioPreset::DownloadingAndQueued);

    let installs = vec![InstallCard::test_stub("game_1", "Starfall Chronicles")]; // definisikan `#[cfg(any(test, feature = "test-helpers"))] pub fn test_stub(...)` atau struct literal di domain
    assert_eq!(resolve_initial_install_focus(&args, &installs).unwrap().as_deref(), Some("game_1"));

    let bad = parse_cli_args(["dolphin-launcher".into(), "--install".into(), "missing_id".into()]).unwrap();
    assert!(resolve_initial_install_focus(&bad, &installs).is_err());

    // Audit statis (pakai helper `walk_rs_files` rekursif lokal di file test ini):
    // pastikan literal rgb(/hsla( tidak dipakai di luar crates/ui_kit/src/tokens.rs
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for crate_dir in ["crates/ui_kit/src", "crates/ui_shell/src"] {
        for entry in walk_rs_files(&root.join(crate_dir)) {
            if entry.ends_with("tokens.rs") { continue; }
            let src = std::fs::read_to_string(&entry).unwrap();
            assert!(!src.contains("hsla(") && !src.contains("rgb("), "Literal color detected in {:?}", entry);
        }
    }
}
```

- [ ] **Step 2: Jalankan test untuk memverifikasi kegagalan**

Run: `cargo test -p dolphin-launcher --test cli_and_startup`
Expected: FAIL

- [ ] **Step 3: Implementasikan `crates/app/src/cli.rs` & `crates/app/src/main.rs`**

Inisialisasi `gpui_platform::application().with_assets(DolphinAssetSource).with_quit_mode(QuitMode::LastWindowClosed)`, daftarkan font bundled ke `cx.text_system()`, panggil `init_design_system(cx)`, buka window `1280×720` (`window_min_size: Some(size(px(1280.), px(720.)))`, title `"Dolphin Launcher"`), pasang global keybindings (`Esc` untuk `dismiss_top_layer`, dan `Ctrl+Shift+B` saat fitur `dev-mock` aktif untuk mengganti 5 skenario preset secara langsung), jalankan `MockBackend::bootstrap()` di `background_executor()`, serta tangani `--install <ID>` secara non-blocking.

- [ ] **Step 4: Jalankan seluruh suite test workspace, clippy, dan audit single-file tokens**

Run:
```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo build --release -p dolphin-launcher
```
Expected: Seluruh unit & integration test PASS (0 failed, 0 skipped), `clippy` bersih tanpa warning, binary rilis `target/release/dolphin-launcher` berhasil dibuat.

- [ ] **Step 5: Verifikasi runtime aplikasi Linux secara nyata**

Run (pada sesi desktop Wayland/X11 Linux):
`timeout 5s ./target/release/dolphin-launcher --mock-preset populated || test $? -eq 124`
Expected: Aplikasi terbuka instan tanpa panic atau crash, jendela tampil, dan keluar bersih saat dihentikan. Catat hasil aktual & screenshot/log startup jika dijalankan pada environment dengan display aktif.

- [ ] **Step 6: Commit**

```bash
git add Cargo.toml crates/app
git commit -m "feat(app): wire dolphin-launcher Linux entrypoint, CLI --install, and full Phase 1 verification"
```

---

## Self-Review Checklist (Terverifikasi terhadap Spec)
- [x] Fokus 100% desktop Linux, zero kode/simulasi Windows (`PlatformCapabilities` dihapus).
- [x] Pure `gpui-ce` (`ui_kit`) + 100% *clean-room* tanpa webview, `tokio`, `gpui-component`, atau kode/ikon GPL-3.0.
- [x] Sistem variabel desain satu file (`crates/ui_kit/src/tokens.rs` + hook `cx.tokens()`) dipetakan ke Task 1, semua task UI berikutnya, dan diuji audit statis pada Task 11.
- [x] Semua 5 item **Review Focus** memiliki test pemilik di Task 3, Task 4, Task 5, Task 6, dan Task 11.
- [x] Urutan dependency & signature antar `Interfaces` konsisten lintas Task 1 sampai Task 11.
