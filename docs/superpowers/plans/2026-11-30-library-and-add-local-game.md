# Halaman Library, Quick Dock Sidebar, & `Add Local Game` Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Mode eksekusi default proyek ini adalah **Swarm-driven** (worker implementer `gemini-4-hydrogen-low` + verifier akhir `gemini-4-neon-high` sesuai aturan global *Integrasi Workflow Superpowers + Swarm*), atau `superpowers:subagent-driven-development` / `superpowers:executing-plans` bila dipilih lain oleh user. Gunakan sintaks checkbox (`- [ ]`) untuk pelacakan progres.

**Goal:** Mengubah Sidebar menjadi Quick Dock, menambahkan Halaman Library dengan pencarian & filter, membangun fitur `Add Local Game` (pilih file `.exe`, autocomplete judul & artwork via Steam Store default + SteamGridDB opsional, search/import ikon & background terpisah), menambah tab `Appearance` di `GameSettingsModal`, menyinkronkan Gamepad Mode, serta memperbarui `CHANGELOG.md`.

**Architecture:** `domain` dan `storage` diperluas secara backward-compatible (`is_local_game`, `background_image_path`, `steamgriddb_api_key`, `ArtworkSource`, `MainView`, `ActivePopup::AddLocalGame`, `GameSettingTab::Appearance`). Pencarian metadata & artwork hidup di `crates/media-cache/src/artwork_search.rs` dengan caching *content-hashed* (`custom_icon_<sha8>.png`, `custom_background_<sha8>.*`) agar seluruh cache GPU/LRU otomatis ter-invalidate. UI dibagi menjadi Quick Dock Sidebar, `LibraryView`, `AddLocalGameModal`, dan tab `Appearance` di Desktop `GameSettingsModal`, sementara Gamepad Mode tetap 6 tab detail dan menampilkan `Local Game` lengkap dengan artwork kustomnya.

**Tech Stack:** Rust 2024 Workspace, `gpui-ce 0.3.0`, `reqwest` (`rustls-tls`), `tokio`, `serde`/`serde_json`, `image` (`png`, `jpeg`, `webp`, `ico`), `sha2`, `hex`.

**Spec:** [2026-11-30-library-and-add-local-game-design.md](file:///home/budicuy/Dokumen/PROJEK/dolphin-launcher/docs/superpowers/specs/2026-11-30-library-and-add-local-game-design.md)

## Global Constraints

- Rust Edition 2024, kompatibel penuh dengan workspace (`cargo test --workspace` dan `cargo clippy --workspace --all-targets -- -D warnings` wajib lulus 0 warning).
- Tidak menambah crate eksternal baru di root `Cargo.toml`; hanya mengaktifkan feature `"ico"` pada `image` yang sudah ada dan menambahkan dep workspace `image`, `sha2`, `hex` ke `crates/media-cache/Cargo.toml`.
- Seluruh perubahan `config.json` bersifat backward-compatible (`#[serde(default)]`).
- `Local Game` memakai single shared Wine prefix yang sama dengan seluruh launcher, dan uninstall `Local Game` **dilarang keras** menghapus folder game di disk (`delete_game_files` diabaikan & disembunyikan).
- API key SteamGridDB hanya disimpan lokal di `config.json` dan tidak boleh pernah muncul di pesan error atau log.
- Semua tes jaringan wajib offline menggunakan mock HTTP server lokal (`tokio::net::TcpListener`).
- `CHANGELOG.md` wajib mengikuti *Keep a Changelog 1.1.0* dan lolos `no-ai-slop`.

## Review Focus

1. **Proteksi Uninstall `Local Game` di folder bersama:** `remove_install_impl` wajib menolak/mengabaikan `delete_game_files: true` ketika `is_local_game == true` sehingga tidak menghapus folder induk `.exe`, tetapi tetap menghapus `<media_root>/<install_id>/` (diuji di Task 3).
2. **Cache-busting saat mengganti artwork & proteksi override dari `MediaCacheUpdated`:** Mengganti ikon/background menghasilkan filename *content-hashed* baru, menghapus file hash lama, dan `MediaCacheUpdated` tidak menimpa install dengan `has_custom_background == true` (diuji di Task 1, Task 2, Task 3).
3. **Graceful degradation SteamGridDB & kerahasiaan API key:** Ketika SteamGridDB membalas HTTP 401/429 atau timeout, `search_game_artwork` tetap mengembalikan hasil Steam Store dan tidak pernah membocorkan API key di pesan error (diuji di Task 2).
4. **Migrasi shader cache saat rename `display_name`:** Rename saat `RunningState::Idle` memindahkan folder `<shared_prefix>/shadercache/<old_slug>` ke `<new_slug>`, sementara jika game berjalan atau target sudah ada tetap aman tanpa error (diuji di Task 3).
5. **Validasi pasca-dialog GPUI (`.exe` & gambar rusak / non-HTTPS):** File non-`.exe` ditolak pada `add_install_impl`; gambar korup, ukuran >15 MiB, atau URL non-HTTPS ditolak di `media-cache` tanpa menyisakan `.hxpart` (diuji di Task 2 & Task 3).

---

## Milestone 1 — Backend, Persistence, & Artwork Search Engine

### Task 1: Fondasi Domain, Storage, App-State, Backend-API, & Game-Settings-Ctrl

**Files:**
- Modify: `Cargo.toml` (aktifkan feature `"ico"` pada workspace `image`)
- Modify: `crates/domain/src/library.rs`
- Modify: `crates/domain/src/navigation.rs`
- Modify: `crates/domain/src/settings.rs`
- Modify: `crates/storage/src/store.rs`
- Modify: `crates/backend-api/src/lib.rs`
- Modify: `crates/app-state/src/navigation.rs`
- Modify: `crates/app-state/src/library.rs`
- Modify: `crates/app-state/src/dispatcher.rs`
- Modify: `crates/game-settings-ctrl/src/lib.rs`

**Interfaces:**
- Consumes: Tipe domain & persistence existing di `dolphin-domain`, `dolphin-storage`, `dolphin-app-state`.
- Produces:
  - `dolphin_domain`:
    - `InstallCard.{is_local_game: bool, has_custom_background: bool}` & `InstallDetails.{is_local_game: bool, has_custom_background: bool}`
    - `ArtworkSource::{LocalFile(String), RemoteUrl(String)}`, `ArtworkProviderKind::{SteamStore, SteamGridDb}`, `ArtworkSearchKind::{Icon, Background}`
    - `ArtworkCandidate { source, external_id, title, icon_url, background_url, thumbnail_url }`
    - `ArtworkImageOption { source, image_url, thumbnail_url, label }`
    - `CreateInstallRequest.{is_local_game, display_name, custom_icon_source, custom_background_source}`
    - `InstallSettingPatch.{display_name, custom_icon: Option<Option<ArtworkSource>>, custom_background: Option<Option<ArtworkSource>>}`
    - `GlobalSettings.steamgriddb_api_key: String`, `GlobalSettingsPatch.steamgriddb_api_key: Option<String>`
    - `MainView::{GameStage, Library}`, `ActivePopup::AddLocalGame`, `GameSettingTab::Appearance`
    - `is_update_available("Local", _) == false` & `is_version_synced("Local") == false`
  - `dolphin_storage`: `PersistedInstall.{is_local_game: bool, background_image_path: Option<String>}`, `PersistedGlobalSettings.steamgriddb_api_key: String` (`#[serde(default)]`).
  - `dolphin_backend_api::LauncherBackend` (default impl):
    - `search_game_artwork(&self, query: &str) -> BackendFuture<Result<Vec<ArtworkCandidate>, BackendError>>`
    - `search_artwork_images(&self, query: &str, kind: ArtworkSearchKind) -> BackendFuture<Result<Vec<ArtworkImageOption>, BackendError>>`
    - `fetch_artwork_preview(&self, url: &str) -> BackendFuture<Result<String, BackendError>>`
  - `dolphin_app_state`: `NavigationState.main_view: MainView` (termasuk `set_main_view`, `open_library`, `show_game_stage`) + guard `has_custom_background` pada `dispatch_backend_event_sync(MediaCacheUpdated)`.
  - `dolphin_game_settings_ctrl`: `GAME_SETTING_TABS: [GameSettingTab; 6]` = `[Launch, Compat, Shader, Manage, Appearance, Uninstall]`, `game_setting_tab_label(Appearance) == "Appearance"`.

- [ ] **Step 1: Tulis failing unit tests**
  - Di `crates/domain/src/library.rs` & `settings.rs`: uji `is_update_available("Local", "2.0.0") == false`, `is_version_synced("Local") == false`.
  - Di `crates/storage/src/store.rs`: uji backward-compat deserialize `config.json` lama (tanpa `is_local_game`, `background_image_path`, `steamgriddb_api_key`) dan round-trip dengan field baru terisi.
  - Di `crates/app-state/src/dispatcher.rs`: uji `MediaCacheUpdated` tidak menimpa `card.background_image_path` maupun `details.background_image_path` ketika `has_custom_background == true`, sambil tetap memperbarui install tanpa override (Review Focus #2).
  - Di `crates/app-state/src/navigation.rs`: uji `MainView::Library` dan `dismiss_top_layer` menutup `ActivePopup::AddLocalGame`.
  - Di `crates/game-settings-ctrl/src/lib.rs`: perbarui test tab untuk 6 tab dengan `Appearance` di indeks 4 sebelum `Uninstall`.

- [ ] **Step 2: Implementasi perubahan tipe & perbaiki inisialisasi struct di seluruh workspace agar kompilasi bersih**
  - Tambahkan field baru pada struct domain/storage/app-state (perbarui seluruh struct literal `InstallCard`/`InstallDetails` di crate terkait agar kompilasi hijau).
  - Tambahkan method default di `LauncherBackend` dan update `GAME_SETTING_TABS` + `ui/src/popups/game_settings/mod.rs` sementara (placeholder arm untuk `GameSettingTab::Appearance` sebelum Task 6).

- [ ] **Step 3: Verifikasi test & clippy**
  - Run: `cargo test -p dolphin-domain -p dolphin-storage -p dolphin-backend-api -p dolphin-app-state -p dolphin-game-settings-ctrl && cargo clippy --workspace --all-targets -- -D warnings`
  - Expected: PASS, 0 warnings.

- [ ] **Step 4: Commit**
  - `git commit -m "feat(domain,storage,app-state): add local game, artwork search, MainView, and Appearance models"`

---

### Task 2: Engine Artwork Search & Content-Hashed Caching (`crates/media-cache`)

**Files:**
- Modify: `crates/media-cache/Cargo.toml` (tambah `image = { workspace = true }`, `sha2 = { workspace = true }`, `hex = { workspace = true }`)
- Create: `crates/media-cache/src/artwork_search.rs`
- Modify: `crates/media-cache/src/lib.rs` (ekspor `artwork_search`, tambah `install_custom_icon`, `install_custom_background`, `remove_install_media_dir`, `fetch_preview_to_temp_cache`, proteksi `custom_icon_*` & `custom_background_*` di `prune_stale_files`)
- Create: `crates/media-cache/tests/artwork_search.rs`

**Interfaces:**
- Consumes: `ArtworkSource`, `ArtworkProviderKind`, `ArtworkSearchKind`, `ArtworkCandidate`, `ArtworkImageOption` dari `dolphin-domain`.
- Produces:
  - `artwork_search::{ArtworkSearchEndpoints, search_game_artwork, search_artwork_images}` (endpoint default ke Steam Store & SteamGridDB produksi; dapat di-override untuk mock HTTP tests).
  - `MediaCacheService::{install_custom_icon, install_custom_background, clear_custom_icon, clear_custom_background, remove_install_media_dir, fetch_preview_to_temp_cache}`.

- [ ] **Step 1: Tulis failing tests di `crates/media-cache/tests/artwork_search.rs`**
  - `test_steam_store_search_returns_candidates_and_image_options`: mock `/api/storesearch` mengembalikan 2 game → verifikasi `ArtworkCandidate` dan `search_artwork_images` untuk `Icon` & `Background`.
  - `test_steamgriddb_merges_results_and_degrades_gracefully_without_leaking_key` (Review Focus #3):
    - Skenario 1: SGDB 200 + Steam 200 → hasil gabungan muncul.
    - Skenario 2: SGDB 401/429 → hasil Steam tetap kembali sukses; pesan error (bila dipanggil langsung) tidak pernah mengandung string API key rahasia.
  - `test_install_custom_icon_crops_square_supports_ico_and_rotates_hash` (Review Focus #2): install ikon 16:9 PNG lalu ganti dengan gambar kedua → verifikasi output `256x256` PNG, nama file `custom_icon_<sha8>.png` berubah, dan file hash lama terhapus; juga uji decode `.ico` valid.
  - `test_install_custom_background_falls_back_from_404_hero_to_header_and_rotates_hash` (Review Focus #2): mock `/library_hero.jpg` → 404, `/page_bg_raw.jpg` → 404, `/header.jpg` → 200 JPEG valid → sukses tersimpan sebagai `custom_background_<sha8>.jpg`.
  - `test_rejects_non_https_corrupt_image_and_oversized_payload` (Review Focus #5): tolak `http://evil.invalid/...` di mode produksi, tolak payload non-gambar (`b"not an image"`), dan pastikan tidak ada file `.hxpart` tersisa.

- [ ] **Step 2: Jalankan test untuk verifikasi gagal**
  - Run: `cargo test -p dolphin-media-cache --test artwork_search`
  - Expected: FAIL.

- [ ] **Step 3: Implementasi `artwork_search.rs` & metode custom media di `lib.rs`**
  - Batas ukuran gambar `MAX_ARTWORK_BYTES = 15 * 1024 * 1024` (15 MiB), validasi skema `https://` (kecuali saat `allow_insecure_test_http` di helper test internal), SHA-256 8-hex filename rotation, center-crop 1:1 + resize `256x256` untuk ikon, resize maks lebar `2560px` untuk background, LRU preview cache di `<media_root>/_previews/`.

- [ ] **Step 4: Jalankan test & clippy**
  - Run: `cargo test -p dolphin-media-cache && cargo clippy -p dolphin-media-cache --all-targets -- -D warnings`
  - Expected: PASS, 0 warnings.

- [ ] **Step 5: Commit**
  - `git commit -m "feat(media-cache): add Steam/SteamGridDB artwork search and content-hashed custom media caching"`

---

### Task 3: Backend Linux Ops (`crates/backend-linux`) — Local Game Import, Edit Artwork, Shader Rename, & Safe Uninstall

**Files:**
- Modify: `crates/backend-linux/src/lib.rs` (implementasikan 3 method artwork `LauncherBackend`)
- Modify: `crates/backend-linux/src/state.rs` (guard `apply_cached_media_to_card` & `apply_cached_media_to_details` agar tidak menimpa `background_image_path.is_some()`)
- Modify: `crates/backend-linux/src/ops/library_ops.rs` (`add_install_impl` untuk `is_local_game`, `update_install_setting_impl` untuk `display_name` + shader cache rename + `custom_icon`/`custom_background`, `remove_install_impl` proteksi disk Local Game + hapus media dir)
- Modify: `crates/backend-linux/src/ops/settings_ops.rs` (persist `steamgriddb_api_key` di `update_global_settings_impl`)
- Create: `crates/backend-linux/tests/local_game_e2e.rs`

**Interfaces:**
- Consumes: `MediaCacheService` & `artwork_search` dari Task 2; tipe domain & storage dari Task 1.
- Produces: Implementasi penuh `LinuxBackend` untuk alur `Add Local Game`, edit `Appearance`, safe uninstall, dan penyimpanan `steamgriddb_api_key`.

- [ ] **Step 1: Tulis failing tests di `crates/backend-linux/tests/local_game_e2e.rs`**
  - `test_add_local_game_from_exe_only_derives_dir_and_rejects_non_exe` (Review Focus #5):
    - Tambah local game hanya dengan `executable_path = "/tmp/.../EldenRing.exe"` (`install_dir = ""`) + `custom_icon_source = LocalFile(...)` + `custom_background_source = LocalFile(...)` → verifikasi `install_path == exe.parent()`, `game_id.starts_with("local-")`, `installed_version == "Local"`, `is_local_game == true`, `icon_path` & `background_image_path` menunjuk ke file content-hashed valid, dan `add_install` dengan `readme.txt` gagal `BackendError::Validation`.
  - `test_update_local_game_appearance_renames_shader_cache_and_resets_artwork` (Review Focus #2 & #4):
    - Buat folder shader cache lama `<shared_prefix>/shadercache/old-title`, panggil `update_install_setting` dengan `display_name = Some("New Title")` + `custom_background` baru → verifikasi folder shader cache pindah ke `new-title`, path background berubah (hash baru), dan reset `custom_background = Some(None)` mengembalikan `background_image_path == None`.
  - `test_remove_local_game_never_deletes_parent_folder_even_if_flag_true` (Review Focus #1):
    - Buat `shared_dir/my_game.exe` + `shared_dir/important_file.txt`, tambah sebagai `Local Game`, lalu panggil `remove_install(id, UninstallOptions { delete_game_files: true, delete_prefix_data: false, acknowledged: true })` → verifikasi `shared_dir/my_game.exe` dan `shared_dir/important_file.txt` **MASIH UTUH**, sementara entri install & direktori `<media_root>/<install_id>/` terhapus!
  - `test_global_settings_persists_steamgriddb_api_key`: update & reload `config.json` menyimpan `steamgriddb_api_key` bersih.

- [ ] **Step 2: Jalankan test untuk verifikasi gagal**
  - Run: `cargo test -p dolphin-backend-linux --test local_game_e2e`
  - Expected: FAIL.

- [ ] **Step 3: Implementasi di `backend-linux`**
  - Terapkan semua logika Task 3 di `lib.rs`, `state.rs`, `ops/library_ops.rs`, `ops/settings_ops.rs`.

- [ ] **Step 4: Verifikasi Milestone 1 penuh**
  - Run: `cargo test --workspace && cargo clippy --workspace --all-targets -- -D warnings`
  - Expected: PASS, 0 warnings.

- [ ] **Step 5: Commit**
  - `git commit -m "feat(backend-linux): support exe-only Add Local Game, artwork edits, shader rename, and safe uninstall"`

---

## Milestone 2 — Desktop UI: Quick Dock Sidebar, Halaman Library, & Modal `Add Local Game`

### Task 4: Renderer Ikon Absolut, Quick Dock Sidebar, & Halaman Library

**Files:**
- Modify: `ui/src/lib.rs:40-70` (dukung absolute `PathBuf` di `render_game_icon_with_grayscale`)
- Modify: `crates/home-stage/src/sidebar.rs` (ubah `build_sidebar_dock_entries` menjadi Quick Dock `library.installs` only + update unit test)
- Modify: `ui/src/home_stage/sidebar.rs` (tombol pinned atas `Library`, daftar `installs` di tengah, tombol pinned bawah `+` `Add Local Game`)
- Create: `ui/src/library_view/filter.rs` (pure filter/search logic: `LibraryFilter::{All, Installed, Local, Catalog}` + `LibraryGridItem` + unit tests)
- Create: `ui/src/library_view/mod.rs` (GPUI `LibraryView`: header search + filter pills + `+ Add Local Game`, grid kartu visual, empty search state)
- Modify: `ui/src/home_stage/home_overlays.rs` (sembunyikan tombol `Check Update` saat `is_local_game == true`)
- Modify: `ui/src/root_shell/mod.rs` (render `LibraryView` saat `nav.main_view == MainView::Library`, `Escape` balik ke `GameStage`, auto-switch ke `MainView::Library` saat `installs` kosong pada bootstrap maupun setelah uninstall terakhir)
- Modify: `app/src/lib.rs` (sinkronkan `MainView::Library` pada initial bootstrap jika `snapshot.installs.is_empty()`)

**Interfaces:**
- Consumes: `MainView`, `ActivePopup::AddLocalGame`, `InstallCard.is_local_game`, `LibraryEntity`, `NavigationEntity`.
- Produces: `LibraryView`, `library_view::filter::{LibraryFilter, LibraryGridItem, filter_library_items}`, Quick Dock `Sidebar`, dan renderer ikon absolut di `dolphin-ui`.

- [ ] **Step 1: Tulis failing unit tests**
  - Di `crates/home-stage/src/sidebar.rs`: uji `build_sidebar_dock_entries` hanya mengembalikan `library.installs` (tidak memasukkan game katalog yang belum terpasang).
  - Di `ui/src/library_view/filter.rs`: uji `filter_library_items` untuk semua 4 filter (`All`, `Installed`, `Local`, `Catalog`), pencarian case-insensitive substring judul, dan urutan (installed/local lalu catalog belum terpasang).
  - Di `ui/src/lib.rs`: uji `render_game_icon_with_grayscale` menerima path absolut `"/tmp/custom_icon.png"` maupun path embedded `"game_icons/genshin.png"` tanpa panic.

- [ ] **Step 2: Implementasi Quick Dock Sidebar, `LibraryView`, & wiring `RootShell`**
  - Pastikan semua warna/spacing/radius mengikuti `DesignTokens` (`cx.tokens()`).
  - Pada klik kartu di `LibraryView`:
    - Jika `Installed` atau `Local` → panggil `backend.select_install(&id)` + `nav.show_game_stage()`.
    - Jika `Catalog` belum terpasang → `library.select_catalog_game(game_id)` + `nav.show_game_stage()`.

- [ ] **Step 3: Verifikasi test & clippy**
  - Run: `cargo test -p dolphin-home-stage -p dolphin-ui -p dolphin-launcher && cargo clippy --workspace --all-targets -- -D warnings`
  - Expected: PASS, 0 warnings.

- [ ] **Step 4: Commit**
  - `git commit -m "feat(ui): add Quick Dock sidebar, Library page with search/filters, and absolute icon rendering"`

---

### Task 5: Modal `Add Local Game` (`ui/src/popups/add_local_game/`)

**Files:**
- Create: `ui/src/popups/add_local_game/state.rs` (pure state machine: derivasi nama awal dari `.exe`, validasi ekstensi `.exe`, state pemilihan icon/background & search sub-picker + unit tests)
- Create: `ui/src/popups/add_local_game/mod.rs` (GPUI `AddLocalGameModal`: `PathInput` `.exe`, `TextInput` judul + debounce 400ms autocomplete dropdown, 2 kartu preview Icon & Background dengan `Search` / `Import File` / `Clear`, submit `CreateInstallRequest`)
- Modify: `ui/src/popups/mod.rs` (ekspor `AddLocalGameModal`)
- Modify: `ui/src/root_shell/mod.rs` (mount `AddLocalGameModal` pada `ActivePopup::AddLocalGame`)

**Interfaces:**
- Consumes: `LauncherBackend::{add_install, search_game_artwork, search_artwork_images, fetch_artwork_preview}`, `ArtworkSource`, `ArtworkCandidate`, `ArtworkImageOption`.
- Produces: `AddLocalGameModal` & helper pure `derive_title_from_exe_path(path: &str) -> String`, `validate_local_exe_path(path: &str) -> Result<(), String>`.

- [ ] **Step 1: Tulis failing unit tests di `ui/src/popups/add_local_game/state.rs`**
  - `test_derive_title_from_exe_path_cleans_separators_and_camelcase`: `"C:/Games/Elden_Ring/EldenRing.exe"` → `"Elden Ring"`, `"/games/cyberpunk-2077/Cyberpunk2077.exe"` → `"Cyberpunk2077"`.
  - `test_validate_local_exe_path_rejects_empty_and_non_exe`: tolak `""` dan `"notes.txt"`, terima `"game.EXE"`.
  - `test_applying_candidate_fills_title_and_artwork_but_allows_independent_override`: pilih rekomendasi mengisi judul + icon + bg, lalu ganti judul manual atau ganti icon via `LocalFile` mempertahankan background yang sudah dipilih.

- [ ] **Step 2: Implementasi `AddLocalGameModal` & wiring di `RootShell`**
  - Gunakan `cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: ... })` untuk Browse `.exe` dan Import File gambar.
  - Debounce `400ms` (pakai generation counter + `cx.background_executor().timer`) saat mengetik judul agar tidak membanjiri API Steam/SteamGridDB; setiap preview URL diunduh asinkron lewat `backend.fetch_artwork_preview` lalu ditampilkan via `img(PathBuf)`.
  - Tombol `Search` pada kartu Icon atau Background membuka inline picker hasil `search_artwork_images` dengan `TextInput` kata kunci terpisah (default diisi judul saat ini) agar user bebas mencari gambar dengan kata kunci lain.

- [ ] **Step 3: Verifikasi Milestone 2 penuh**
  - Run: `cargo test --workspace && cargo clippy --workspace --all-targets -- -D warnings`
  - Expected: PASS, 0 warnings.

- [ ] **Step 4: Commit**
  - `git commit -m "feat(ui): add Add Local Game modal with exe picker, title autocomplete, and artwork customization"`

---

## Milestone 3 — Tab `Appearance`, SteamGridDB Setting, Gamepad Mode, & `CHANGELOG.md`

### Task 6: Tab `Appearance` di `GameSettingsModal` & Input `SteamGridDB API Key` di `IslandSettingsPanel`

**Files:**
- Create: `ui/src/popups/game_settings/tabs/appearance_tab.rs`
- Modify: `ui/src/popups/game_settings/tabs/mod.rs`
- Modify: `ui/src/popups/game_settings/mod.rs` (dukung 6 tab `[Launch, Compat, Shader, Manage, Appearance, Uninstall]`, `tab_focus_handles: [FocusHandle; 6]`, state editor `display_name`, icon & background search/import/reset)
- Modify: `ui/src/popups/game_settings/actions.rs` (kirim `display_name`, `custom_icon`, `custom_background` di `InstallSettingPatch` saat Save)
- Modify: `ui/src/popups/game_settings/tabs/manage_tab.rs` (sembunyikan CDN Verify/Repair & Optional Packs ketika `is_local_game == true`)
- Modify: `ui/src/popups/game_settings/tabs/uninstall_tab.rs` (sembunyikan toggle `Delete Game Files` dan tampilkan teks info aman untuk `is_local_game == true`)
- Modify: `ui/src/dynamic_island/panels/settings_panel/mod.rs` & `sections.rs` (tambah input `SteamGridDB API Key (Optional)` + tombol `Save` / `Clear` yang mengirim `GlobalSettingsPatch { steamgriddb_api_key: Some(...) }`)

**Interfaces:**
- Consumes: `GameSettingTab::Appearance`, `InstallSettingPatch.{display_name, custom_icon, custom_background}`, `GlobalSettingsPatch.steamgriddb_api_key`, `LauncherBackend::{search_artwork_images, fetch_artwork_preview}`.
- Produces: Editor metadata & artwork lengkap di `GameSettingsModal` + konfigurasi SteamGridDB API Key opsional di Global Settings Desktop.

- [ ] **Step 1: Tulis/perbarui unit tests**
  - Di `ui/src/popups/game_settings/mod.rs`: perbarui test siklus tab menjadi 6 tab (`Appearance` sebelum `Uninstall`).
  - Di `ui/src/popups/game_settings/tabs/appearance_tab.rs`: uji helper diff patch `build_appearance_patch` (tidak mengirim `custom_icon`/`custom_background` bila tidak diubah; mengirim `Some(None)` saat `Reset`; mengirim `Some(Some(src))` saat diganti).

- [ ] **Step 2: Implementasi tab `Appearance`, guard `Manage`/`Uninstall` untuk `is_local_game`, dan `SteamGridDB API Key` di `IslandSettingsPanel`**
  - Pastikan `GameSettingsModal` dalam mode embedded Gamepad Mode tidak memutus `GamepadDetailTab` (6 tab tetap sama).

- [ ] **Step 3: Verifikasi test & clippy**
  - Run: `cargo test -p dolphin-ui -p dolphin-game-settings-ctrl && cargo clippy --workspace --all-targets -- -D warnings`
  - Expected: PASS, 0 warnings.

- [ ] **Step 4: Commit**
  - `git commit -m "feat(ui): add Appearance settings tab and optional SteamGridDB API key setting"`

---

### Task 7: Sinkronisasi Gamepad Mode untuk `Local Game`

**Files:**
- Modify: `ui/src/gamepad_mode/mod.rs`
- Modify: `ui/src/gamepad_mode/detail_morph.rs`
- Modify: `ui/src/gamepad_mode/overview_tab.rs`
- Modify: `ui/src/gamepad_mode/poster_cache.rs`
- Modify: `ui/tests/gamepad_mode_ui.rs`

**Interfaces:**
- Consumes: `InstallCard.{is_local_game, icon_path, background_image_path}`, `InstallDetails.is_local_game`.
- Produces: Carousel & detail view Gamepad Mode menampilkan `Local Game` dengan ikon & background kustomnya, menyembunyikan tombol/aksi CDN (`Check Update`) untuk `Local Game`, dan mempertahankan seluruh test navigasi D-Pad 6 tab.

- [ ] **Step 1: Tulis failing test di `ui/tests/gamepad_mode_ui.rs`**
  - `test_gamepad_carousel_displays_local_game_with_custom_artwork_and_hides_cdn_update`: bootstrap dengan 1 `Local Game` (`is_local_game: true`, custom `icon_path` & `background_image_path`) → verifikasi muncul di carousel Gamepad Mode, detail view dapat dibuka, dan `GamepadDetailTab::ALL.len() == 6` tetap utuh.

- [ ] **Step 2: Implementasi penyesuaian di `ui/src/gamepad_mode/`**
  - Pastikan `PosterCache` memuat `card.background_image_path` untuk `Local Game`, `OverviewViewModel` menampilkan informasi ringkas ramah untuk `Local Game` (mis. `"Local Game"` alih-alih metadata publisher kosong yang aneh), dan `Check Update` disembunyikan.

- [ ] **Step 3: Verifikasi test & clippy**
  - Run: `cargo test -p dolphin-ui --test gamepad_mode_ui && cargo test --workspace`
  - Expected: PASS, 0 warnings.

- [ ] **Step 4: Commit**
  - `git commit -m "feat(gamepad-mode): display local games with custom artwork and guard CDN-only actions"`

---

### Task 8: Pembaruan `CHANGELOG.md` (*Keep a Changelog 1.1.0*, bebas AI slop)

**Files:**
- Modify: `CHANGELOG.md`

**Interfaces:**
- Consumes: Seluruh perubahan aktual Milestone 1–3 (`git log`, `git diff`).
- Produces: Section `[Unreleased]` di `CHANGELOG.md` diperbarui dengan entri faktual untuk Halaman Library, Quick Dock Sidebar, `Add Local Game`, Steam Store + SteamGridDB opsional, tab `Appearance`, Gamepad Mode sync, dan proteksi uninstall Local Game — lolos audit `no-ai-slop` (0 kata terlarang, 0 em-dash crutch).

- [ ] **Step 1: Perbarui `CHANGELOG.md` dan audit `no-ai-slop`**
- [ ] **Step 2: Commit**
  - `git add CHANGELOG.md && git commit -m "docs: update CHANGELOG.md for Library view and Add Local Game"`

---

## Verifikasi Akhir (Swarm Verifier `gemini-4-neon-high`)

Setelah Task 1–8 selesai:
- Jalankan 1 worker verifier via `swarm{action:"add", model:"gemini-4-neon-high"}` (read-only, dilarang mengedit file) untuk:
  1. Audit *spec compliance* + *code quality* terhadap spec, plan (termasuk 5 item **Review Focus**), dan `git diff`, plus audit `no-ai-slop` pada `CHANGELOG.md`.
  2. Verifikasi segar penuh:
     - `cargo test --workspace --no-fail-fast`
     - `cargo clippy --workspace --all-targets -- -D warnings`
     - `git status -s`
  3. Jika ada temuan `Critical`/`Important`/`spec ❌`, kembalikan ke implementer `gemini-4-hydrogen-low` lalu lakukan *scoped re-review* (maks 2 putaran).
