# Desain Gamepad Mode UI — HyperX Gaming Launcher

- **Tanggal:** 2026-11-28
- **Status:** Draft untuk Persetujuan Desain (`<HARD-GATE>`)
- **Repositori Target:** `/home/budicuy/Dokumen/PROJEK/hyperx-launcher`
- **Referensi Mockup Visual Final:** `.superpowers/brainstorm/gamepad-ui/content/gamepad-ui-mockup-v20.html`

---

## 1. Latar Belakang & Tujuan

HyperX Gaming Launcher saat ini memiliki antarmuka **Classic Desktop Mode** (sidebar vertikal kiri + `HomeOverlaysView` + `DynamicIsland` atas + modal popup) yang sudah mendukung input controller dasar. Fitur baru ini menambahkan **Gamepad Mode UI** — antarmuka bergaya konsol/handheld (terinspirasi **PS5 × SteamOS Big Picture**) yang dapat dinyalakan atau dimatikan secara instan melalui toggle manual di **Settings** tanpa mengganggu atau mengubah **Classic Desktop Mode**.

### Tujuan Utama
1. Menyediakan tampilan konsol *couch/handheld-first* yang bersih, penuh karya seni (*artwork-first*), dengan navigasi 100% lancar via **Gamepad**, **Keyboard**, maupun **Mouse**.
2. Menjaga **100% paritas fitur** dengan Classic Desktop Mode (Play/Update/Download/Verify/Launch Args/Compatibility/Shader Cache/Manage Packs/Uninstall, Downloads Queue + Dual-Line Chart, dan Global Settings lengkap) tanpa menduplikasi logika bisnis backend.
3. Menghadirkan animasi transisi kelas konsol: **Shared-Element Card-Expand Morph** (`Home` ↔ `Detail`), **Top Slide-Down Downloads Drawer**, dan **Left Slide-In Settings Sidebar Overlay**.
4. Menambahkan umpan balik audio konsol native profil **A: PS5 Acoustic Glass** (`move`, `confirm`, `back`) dan suara **Cinematic Game Launch (`play`)** yang realistis, polyphonic, latensi rendah (<5 ms), dan dapat diaktifkan/dimatikan lewat Settings.
5. Menjaga disiplin desain sistem: **100% ikon SVG vektor asli** (nol ikon teks/emoji) dan **nol literal warna/piksel mentah** (`hsla(`, `rgb(`, `rgba(`, `px(`) di luar `components/src/tokens.rs`.

### Non-Tujuan (Di Luar Ruang Lingkup)
- Tidak menambahkan auto-switch otomatis berdasarkan penekanan tombol controller (perpindahan mode dilakukan lewat toggle manual di Settings, default `OFF`, tersimpan permanen di `config.json`).
- Tidak mengubah layout, struktur visual, atau alur interaksi **Classic Desktop Mode** kecuali menambahkan 2 toggle baru (`Gamepad Mode UI` dan `UI Sound Effects`) di `SettingsPanel`.
- Tidak membangun jendela GPUI kedua — semua berjalan di dalam satu window `RootShell` dengan berbagi `BackgroundStage`.

---

## 2. Pengalaman Pengguna & Tata Letak Visual (Terkunci dari Mockup v20)

### 2.1 Top Status Bar
- **Kiri atas:** 100% kosong dan terbuka menampilkan video/artwork latar (tanpa logo, tanpa teks/badge `HyperX Launcher` atau `GAMEPAD MODE`).
- **Kanan atas:** Cluster status ringkas saja:
  1. Chip **Downloads** (ikon `download.svg` + badge jumlah item aktif/antre saat > 0) → membuka Top Slide-Down Downloads Drawer.
  2. Chip **Settings** (ikon `settings.svg`) → membuka Left Slide-In Settings Sidebar Overlay.
  3. **Live Clock** (`HH:MM`, memperbarui tiap menit; dijeda saat Game Focus aktif).

### 2.2 Home Screen (Gamepad Mode)
- **Full-Bleed Background Stage:** Memanfaatkan `BackgroundStage` eksisting (looping video `.mp4`/`.webm` atau gambar `.webp` ter-cache dengan transisi crossfade halus saat berpindah kartu).
- **Hero Caption (di atas carousel):**
  - Kiri: Ikon game (`64×64` rounded).
  - Kanan: **Judul Game + Deskripsi singkat SAJA** (tanpa pill status `Ready to Play`/`Update`, tanpa versi, tanpa install size, tanpa shader size, dan tanpa teks instruksi tombol).
- **Carousel Horizontal 1 Baris (Wide Poster Cards, Rasio 16:10):**
  - Membentang horizontal ke kanan dari kartu pertama hingga kartu terakhir **`+ Add / Import Game`** (membuka `DownloadGameModal` / alur impor).
  - Kartu yang terfokus membesar mulus (`248×155` → `356×222`, skala via token) dengan border glow warna aksen HyperX aktif.
  - Isi kartu HANYA: poster artwork (thumbnail ter-cache dari media/frame pertama game, dengan fallback gradient + ikon game), gradient scrim bawah, ikon game kecil, dan judul game (tanpa badge versi dan tanpa teks CTA).

### 2.3 Transisi Shared-Element Card-Expand Morph (`Home` ↔ `Detail`)
- Saat pengguna menekan `A` / `Enter` / klik pada kartu yang sedang fokus:
  1. Geometri awal kartu dihitung dari posisi aktual kartu di carousel (`left`, `top`, `width`, `height`, `border_radius: 16px`).
  2. Container morph mengembang halus (`~360 ms`, kurva `ease_out_quint`) menuju viewport penuh (`left: 0`, `top: 0`, `width: 100%`, `height: 100%`, `border_radius: 0px`).
  3. Bagian atas container membentuk **Hero Banner (~46% tinggi layar)** yang menampilkan video/artwork game aktif + pojok kiri bawah **ikon game & judul UPPERCASE saja** (tanpa subtitle Proton/path).
  4. Bagian bawah container membuka **Detail Overlay Sheet (~54% tinggi layar)** dengan fade + slide naik halus.
- Saat pengguna menekan `B` / `Esc` di Detail View (dan tidak sedang mengedit input teks atau membuka konfirmasi inline):
  - Container morph menyusut balik secara mulus ke koordinat kartu asal di carousel (`border_radius: 0px → 16px`) sebelum mengembalikan fokus ke Home Carousel.

### 2.4 Detail Overlay Sheet (~54% Bawah) — 100% Feature Parity
- **Top Action Bar:**
  - **Kiri:** Tombol aksi utama besar (mengikuti `determine_button_type`: `Play`, `Update Game`, `Download`, `Resume`, `Pause`, `Queued`) + strip metadata inline (`Version`, `Install Size`, `Status`). **Shader Cache TIDAK ditampilkan di Action Bar.**
  - **Kanan:** 3 tombol ikon kotak (SVG asli): `Verify & Repair` (loncat ke tab `MANAGE`), `Open Game Folder`, dan `Per-Game Settings` (loncat ke tab `LAUNCH`).
- **6 Pill Tabs Terpusat (navigasi `LB`/`RB` atau klik):**
  1. **`OVERVIEW` (Khusus Informasi Game):**
     - **Tanpa** badge `Ready to Play` ganda dan **tanpa** kartu shortcut Shader/Verify/Performance.
     - Menampilkan: deskripsi game lengkap (*About Game*), grid metadata (`Publisher`, `Release Date`, `Latest Update`, `Installed Version`, `Install Size`), daftar bahasa (`Interface & Text Languages` dan `Audio / Voice-Over Support`), serta tombol **Official Links** (`Official Web`, `YouTube`, `Discord`, `Instagram`) memakai ikon SVG vektor asli yang membuka URL melalui `xdg-open`.
     - Untuk game impor/custom tanpa entri manifest lengkap, field yang kosong menampilkan fallback bersih (`—`) dan tombol link yang tidak memiliki URL disembunyikan.
  2. **`LAUNCH`:** Menggunakan state & aksi yang sama dengan tab Launch pada `GameSettingsModal`: `Game Executable Path (.exe)` + Browse, `Custom Launch Arguments`, `Environment Variables`, pilihan Graphics Quality Tier (`SD` / `HD` / `UHD` + status & ukuran) khusus Wuthering Waves, dan tombol `Save Settings`.
  3. **`COMPATIBILITY`:** Toggle `MangoHud`, `Feral GameMode`, `Gamescope`, serta input `Gamescope Arguments` (langsung dari state `GameSettingsModal`).
  4. **`SHADER`:** `Shader Cache Size Limit` (`1 / 2 / 4 / 8 / 10 / 100 GB`), `Current Usage` + progress bar (`MB / GB`), tampilan path terisolasi, `Open Folder`, dan `Clear Cache` (dengan konfirmasi recompile).
  5. **`MANAGE`:** `Optional Packs` (Audio / Quality) dengan tombol `Install` / `Repair` / `Remove`, `Verify & Repair Files` (`Core Game Only` / `Core + Packs`), serta tombol `Open Game Dir` & `Open Prefix Dir`.
  6. **`UNINSTALL`:** Toggle `Delete Game Files`, toggle `Delete Game Prefix Data` (dengan catatan perlindungan prefix `SHARED`), toggle wajib `Confirm Permanent Removal` yang mengunci (disable) tombol destruktif `Confirm Uninstall` hingga diaktifkan.

### 2.5 Top Slide-Down Downloads Drawer
- Meluncur halus dari tepi atas layar (`top: -drawer_height → 0`, durasi `~300 ms`, `ease_out_quint`) dengan backdrop gelap semi-transparan di belakangnya.
- Membungkus konten `DownloadsPanel` eksisting secara langsung:
  - Summary chips (`Active`, `Queued`, `Paused`, `Done`).
  - Dual-line Net/Disk Throughput chart (tanpa hover jitter, otomatis turun ke `0 B/s` saat idle).
  - Kontrol antrean lengkap (`Pause`, `Cancel`, `Start Now`, `Resume`, `Clear All`).
- Dapat dibuka via klik chip Downloads atas, tombol `Y` / `View` (dari Home), atau shortcut keyboard, dan ditutup halus ke atas via `B` / `Esc` / klik backdrop.

### 2.6 Left Slide-In Settings Sidebar Overlay
- Meluncur halus dari tepi kiri layar (`left: -drawer_width → 0`, durasi `~300 ms`, `ease_out_quint`) dengan backdrop gelap semi-transparan.
- Membungkus konten `SettingsPanel` eksisting secara langsung dengan **100% paritas** seluruh pengaturan global:
  - **Interface & Audio (Bagian Baru):** Toggle `Gamepad Mode UI` dan toggle `UI Sound Effects`.
  - **Appearance & Notifications:** `Accent Theme` swatches, toggle `Popup Notifications`.
  - **After Launch Action:** `System Tray` / `Keep Open` / `Exit Launcher`.
  - **Downloads:** `Workers (1–8)`, `Speed Limit (KB/s)`, toggle `Download while playing`.
  - **Paths & Storage:** `Default Install Directory`, `Default Prefix Directory`.
  - **Runner:** Status `HyperX-Proton` + `Check Update` / `Repair`.
  - **Prefix Management:** Daftar prefix (`SHARED` / custom) beserta aksi inspeksi/hapus dengan konfirmasi aman.

---

## 3. Arsitektur Teknis (Pendekatan 1: Dedicated `GamepadShell` + Reuse Total)

```mermaid
flowchart TD
    RS["RootShell (ui/src/root_shell/mod.rs)"]
    BG["BackgroundStage (Layer 0 - Shared Video/Art)"]
    DLG["DialogOverlay & DownloadGameModal (Shared)"]
    SFX["UiSfxEngine (crates/ui-sfx - Rodio PS5 PCM)"]

    RS --> BG
    RS --> DLG
    RS --> SFX

    RS -->|"gamepad_mode_ui == false"| CLASSIC["Classic Desktop Shell\n(Sidebar + HomeOverlays + DynamicIsland + GameSettingsModal)"]
    RS -->|"gamepad_mode_ui == true"| GPSHELL["GamepadShell (ui/src/gamepad_mode/)"]

    GPSHELL --> CTRL["GamepadUiController (crates/gamepad-ui-ctrl)"]
    GPSHELL --> TOPBAR["TopStatusBar (Downloads, Settings, Clock)"]
    GPSHELL --> HOME["HomeCarousel (Hero Caption + 16:10 Poster Row)"]
    GPSHELL --> MORPH["DetailMorphOverlay (Card-Expand -> Hero + 6-Tab Sheet)"]
    GPSHELL --> DLDRAWER["TopDownloadsDrawer"]
    GPSHELL --> SETDRAWER["LeftSettingsDrawer"]

    MORPH -->|"Overview Tab"| META["GameOverviewMetadata (manifests/*.json)"]
    MORPH -->|"5 Tabs Reuse"| GSMODAL["GameSettingsModal (embedded mode + 3 confirm overlays)"]
    DLDRAWER -->|"Reuse Entity + Scroll"| DLPANEL["IslandDownloadsPanel (existing)"]
    SETDRAWER -->|"Reuse Entity + Scroll"| SETPANEL["IslandSettingsPanel (existing + 2 new toggles)"]
```

### 3.1 Perubahan Domain, Storage, Manifest, & Media Poster Cache
1. **`crates/domain/src/settings.rs`:**
   - Tambah ke `GlobalSettings`:
     - `pub gamepad_mode_ui: bool` (default `false`)
     - `pub ui_sound_effects: bool` (default `true`)
   - Tambah field `Option<bool>` yang sama ke `GlobalSettingsPatch`.
2. **`crates/storage/src/store.rs` & `crates/backend-linux/src/ops/runner_prefix_ops.rs`:**
   - Tambah `gamepad_mode_ui: bool` (`#[serde(default)]`) dan `ui_sound_effects: bool` (`#[serde(default = "default_ui_sound_effects")]` → `true`) ke `PersistedGlobalSettings`.
   - `config.json` lama yang belum memiliki kedua field tersebut tetap terbaca mulus tanpa migrasi destruktif (`gamepad_mode_ui = false`, `ui_sound_effects = true`).
   - Patch kedua field diterapkan di `update_global_settings` dan disimpan atomik via `save_atomic`.
3. **`crates/launcher-settings/src/lib.rs`:**
   - Perluas `SettingsSyncDiff` dan `LauncherSettingsState` dengan `gamepad_mode_ui` dan `ui_sound_effects` beserta helper patch `set_gamepad_mode_ui(bool)` dan `set_ui_sound_effects(bool)`.
4. **`crates/domain/src/library.rs`, `crates/domain/src/catalog.rs`, `crates/game-manifest/src/lib.rs`, `crates/backend-linux/src/state.rs`, & `manifests/*.json`:**
   - Tambah struct opsional di `crates/domain`:
     - `GameOfficialLinks { website: Option<String>, youtube: Option<String>, discord: Option<String>, instagram: Option<String> }`
     - `GameOverviewMetadata { publisher: Option<String>, release_date: Option<String>, latest_update: Option<String>, text_languages: Vec<String>, audio_languages: Vec<String>, links: GameOfficialLinks }`
   - Tambah `pub overview: GameOverviewMetadata` (dengan `Default`) pada `GameManifestSpec` dan `GameEntry`, isi metadata resmi akurat pada `manifests/{genshin,hsr,zzz,wuwa}.json` & `BUILTIN_CATALOG_SEEDS`, serta sambungkan merge `existing.overview = spec.overview.clone()` di `crates/backend-linux/src/state.rs::build_catalog_for_cards` agar metadata benar-benar sampai ke `LibraryEntity.catalog`.
5. **Poster Kartu 16:10 (`crates/media-cache/src/lib.rs`, `crates/domain/src/library.rs`, `crates/backend-linux`):**
   - Saat ini `MediaCacheService::sync_media_staged` hanya mengunduh `image_url` jika `video_url` kosong (`if video_url { ... } else if image_url { ... }`), sehingga game ber-video tidak memiliki file poster statis.
   - Perluas `CachedGameMedia` dengan `pub image_path: Option<PathBuf>` dan unduh `image_url` juga saat tersedia (terpisah dari `video_path`), serta tambahkan `pub poster_image_path: Option<String>` pada `InstallCard` & `GameEntry`. Jika game hanya punya video lokal tanpa `image_url`, fallback otomatis mengekstrak 1 frame poster ringan ke cache atau memakai gradient + ikon game.

### 3.2 Mesin Audio PS5 Native (`crates/ui-sfx`)
- Crate workspace baru: **`crates/ui-sfx`** (`hyperx-ui-sfx`), menggunakan `rodio` (default-features dimatikan, hanya backend output PCM raw + `SamplesBuffer`, tanpa decoder MP3/FLAC/Vorbis agar kompilasi cepat dan biner tetap ramping).
- **Enum publik:**
  ```rust
  #[derive(Debug, Clone, Copy, PartialEq, Eq)]
  pub enum UiSfxKind {
      Move,    // Navigasi kartu / tab / item (rotasi 3 variasi mikro-pitch & stereo pan)
      Confirm, // Profil A: PS5 Acoustic Glass (tight body + D4->A4 open-fifth hall bloom)
      Back,    // Profil A: PS5 Acoustic Glass mirror (muffled E4->B3 settle, tanpa pitch slide)
      Play,    // Cinematic Game Launch (~1.45s sub-bass 44/88Hz + stereo Sus2 pad + rising air)
  }
  ```
- **Sintesis PCM Deterministik Sekali di Startup (48 kHz, Stereo `f32`):**
  - Memporting rumus DSP profil **A: PS5** + **`Play`** dari `gamepad-ui-mockup-v20.html` secara akurat ke pure Rust (low-shelf 140 Hz, de-harsh peaking dip 3.2 kHz, soft peak limiter -3 dB, stereo convolution hall IR 660 ms + pre-delay 16 ms, pink/satin air buffer, dan envelope filter).
  - Pre-render menghasilkan 6 buffer pendek (`move_0`, `move_1`, `move_2`, `confirm`, `back`, `play`) total ~1.1 MB RAM — playback tinggal mengirim `SamplesBuffer` ke thread audio `rodio` via channel non-blocking (`try_send`), memberikan latensi **<5 ms** dan polyphony penuh.
- **Keamanan & Fallback:**
  - `UiSfxEngine::new()` membuka output stream pada background thread khusus; jika sistem tidak punya audio device (CI / headless test / kontainer), engine otomatis masuk mode silent no-op tanpa panic.
  - `UiSfxEngine::noop()` disediakan khusus untuk unit/UI test.
  - `set_enabled(bool)` terikat langsung ke `session.global_settings.ui_sound_effects`.

### 3.3 Headless State Machine (`crates/gamepad-ui-ctrl`)
- Crate workspace baru pure-Rust tanpa dependensi GPUI: **`crates/gamepad-ui-ctrl`** (`hyperx-gamepad-ui-ctrl`).
- Mengelola seluruh transisi state & navigasi sehingga 100% bisa diuji deterministik lewat unit test:
  - `GamepadSurface`: `Home` | `Detail` | `DownloadsDrawer` | `SettingsDrawer`
  - `CardMorphState`: `Closed` | `Expanding { from_rect, progress_gen }` | `Open` | `Collapsing { to_rect, progress_gen }`
  - `DetailTab`: `Overview` | `Launch` | `Compatibility` | `Shader` | `Manage` | `Uninstall`
  - Navigasi kartu horizontal (`Left`/`Right`), tombol `A` (buka detail atau trigger `+ Add / Import Game`), tombol `B` (tutup drawer → keluar edit teks → tutup konfirmasi → collapse detail), `LB`/`RB` (ganti tab di Detail atau buka Downloads/Settings dari Home), serta pemetaan setiap aksi yang berhasil ke `Option<UiSfxKind>` (termasuk `UiSfxKind::Play` saat aksi utama adalah `ButtonType::Launch`!).

### 3.4 Integrasi UI & Reuse Panel Eksisting (`ui/src/gamepad_mode/`)
- **Pemisahan Bersih di `RootShell` (`ui/src/root_shell/mod.rs`):**
  - `RootShell` memiliki `gamepad_shell: Entity<GamepadShell>` dan `sfx: Arc<UiSfxEngine>`.
  - `SessionEntity` observer menyinkronkan `sfx.set_enabled(sess.global_settings.ui_sound_effects)` dan memicu `cx.notify()` setiap kali `gamepad_mode_ui` berubah.
  - Di `Render::render` dan `dispatch_gamepad_command`: jika `gamepad_mode_ui == true`, render dan routing `GamepadCommand` diarahkan ke `gamepad_shell` (tetap menjaga `SetupScreen`, `DialogOverlay`, dan `DownloadGameModal` di atasnya).
- **Zero Duplikasi pada Panel & Modal:**
  - `IslandDownloadsPanel` dan `IslandSettingsPanel` sudah merupakan standalone GPUI `Entity` (`impl Render` + `handle_gamepad_command` + guard `is_editing_text()`/`has_inline_confirmation()`). Di Gamepad Mode, keduanya di-mount langsung di dalam container scroll milik `TopDownloadsDrawer` dan `LeftSettingsDrawer`. Tambah 2 fokus target baru (`GamepadModeUi`, `UiSoundEffects`) ke `SettingsPanelFocusTarget`.
  - `GameSettingsModal` mendukung mode **embedded** (`set_embedded_mode(true)` / `render_embedded_sheet`) yang merender konten 5 tab (`Launch`, `Compatibility`, `Shader`, `Manage`, `Uninstall`) tanpa `ModalBackdrop`/`PopupFrame`/tab-bar/footer luar, **tetap merender 3 overlay konfirmasi inline** (`pending_shader_clear`, `pending_quality_download`, `pending_pack_removal`) serta tombol `Save Settings` di tab `Launch`/`Compatibility`, dan menyerahkan navigasi `LB`/`RB` antar 6 tab (termasuk `Overview`) ke `GamepadShell`.
  - `GamepadShell` meng-observe `LibraryEntity` agar otomatis men-collapse Detail Sheet secara bersih apabila game yang sedang dibuka baru saja dihapus via tab `UNINSTALL`.
- **Poster Artwork Kartu 16:10:**
  - Setiap kartu game di Home Carousel merender `poster_image_path` (dari `CachedGameMedia.image_path` yang kini selalu diunduh paralel dengan video, atau fallback frame pertama ter-cache / gradient + ikon game) sehingga kartu tajam tanpa menjalankan banyak decoder video bersamaan.
- **Ikon SVG Baru di `assets/icons/`:**
  - Memanfaatkan 17 SVG eksisting dan menambahkan SVG Lucide-style baru yang diperlukan (`globe.svg`, `youtube.svg`, `discord.svg`, `instagram.svg`, `shield-check.svg`, `sliders.svg`, `gamepad.svg`, `volume-2.svg`, `volume-x.svg`, `external-link.svg`, `clock.svg`, `layers.svg`, `hard-drive.svg`) — otomatis ter-embed lewat `HyperxAssets` (`rust-embed`).
- **Design System Tokens (`components/src/tokens.rs`):**
  - Mengikuti pola ketat eksisting: primitif di `RootPalette`, dimensi `*_px: f32` + helper `const fn ...() -> Pixels` di `ScaleTokens`, radius kartu `16px` baru di `RadiusTokens` (`card_gamepad` / `RADIUS_CARD_GAMEPAD_PX`), warna scrim/glass di `ColorTokens`, serta `ANIM_CARD_MORPH_MS = 360` & `ANIM_DRAWER_SLIDE_MS = 300` di `MotionTokens`. Zero raw `hsla(`/`rgb(`/`rgba(`/`px(` di luar `components/src/tokens.rs`.

---

## 4. Penanganan Error, Edge Case, & Keamanan

| Skenario | Perilaku yang Diharapkan |
|---|---|
| **0 game terinstal** | Carousel langsung menampilkan & memfokuskan kartu `+ Add / Import Game`; Hero Caption menampilkan deskripsi singkat untuk menambah/mengimpor game. |
| **Game belum diunduh / sedang update / paused** | Tombol aksi utama di Detail Sheet memakai `determine_button_type` eksisting (`Download` / `Update Game` / `Resume` / `Pause` / `Queued`); hanya aksi `Launch` yang memutar `UiSfxKind::Play`, sisanya memutar `UiSfxKind::Confirm`. |
| **Game custom/impor tanpa manifest** | Tab `OVERVIEW` tetap tampil rapi memakai deskripsi & metadata lokal (`Install Size`, `Installed Version`); field kosong menampilkan `—`, tombol Official Link yang tidak punya URL disembunyikan. |
| **Game sedang berjalan (Game Focus)** | `GamepadFocusGate` tetap memblokir input gamepad launcher, `BackgroundStage` menjeda video & clock, dan SFX tidak pernah berbunyi saat pengguna bermain. |
| **Perpindahan mode live di Settings** | Mengubah toggle `Gamepad Mode UI` (baik dari Classic Settings maupun Left Settings Drawer) langsung mengganti tampilan tanpa restart, menyimpan ke `config.json`, dan mereset morph/drawer state secara bersih. |
| **Sistem tanpa audio device / headless test** | `UiSfxEngine` otomatis jatuh ke mode silent no-op (tidak panic, tidak spam stderr). |
| **Buka Official Link (`xdg-open`)** | Validasi ketat URL wajib diawali `https://` sebelum memanggil `xdg-open` (menolak skema berbahaya seperti `file://`, `javascript:`, atau argumen injeksi). |
| **Hapus Prefix di Uninstall / Settings** | Tetap mematuhi guard `SHARED` prefix eksisting dan toggle konfirmasi permanen wajib sebelum tombol `Confirm Uninstall` aktif. |

---

## 5. Rencana Verifikasi

1. **Unit & Integration Tests:**
   - `crates/domain` & `crates/storage`: round-trip serialisasi `gamepad_mode_ui` & `ui_sound_effects`, migrasi backward-compatible `config.json` lama tanpa kedua field baru.
   - `crates/game-manifest`: parsing 4 manifest built-in (`genshin`, `hsr`, `zzz`, `wuwa`) beserta `overview` metadata & validasi fallback ketika blok `overview` absen.
   - `crates/launcher-settings`: diff sync & patch builder untuk kedua toggle baru.
   - `crates/ui-sfx`: verifikasi deterministik sintesis 6 klip PCM (`move_0..2`, `confirm`, `back`, `play`) non-empty, bebas NaN/Inf, peak amplitude dalam batas `[-1.0, 1.0]`, serta `UiSfxEngine::noop()` aman dipanggil paralel.
   - `crates/gamepad-ui-ctrl`: seluruh transisi state (`Home` ↔ `Detail` morph, `DownloadsDrawer`, `SettingsDrawer`, 6 tab Detail, batas indeks carousel, urutan dismiss `B`/`Esc`, serta pemetaan `UiSfxKind`).
   - `ui`: headless GPUI tests untuk rendering `GamepadShell`, toggle live Classic ↔ Gamepad Mode di `RootShell`, dan wiring `GamepadCommand` pada setiap surface.
2. **Quality Gates & Audit:**
   - `cargo clippy --workspace --all-targets -- -D warnings` (0 warnings).
   - `cargo test --workspace` (100% pass).
   - Audit token: zero raw `hsla(`, `rgb(`, `rgba(`, atau `px(` di luar `components/src/tokens.rs`.
   - `cargo build --release` sukses dan biner terinstal ke `/usr/local/bin/hyperx-launcher` setelah semua verifikasi lulus.
