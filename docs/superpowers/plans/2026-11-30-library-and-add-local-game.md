# Halaman Library, Quick Dock Sidebar, & `crates/local-game` (`Add Local Game`) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Mode eksekusi sesi ini adalah **Swarm-driven** (worker implementer `gemini-4-hydrogen-medium` + verifier akhir `gemini-4-neon-high` sesuai pilihan eksplisit user), bekerja terisolasi di git worktree **`.worktrees/feat-library-and-add-local-game`** (branch `feat/library-and-add-local-game`, dibuat via `superpowers:using-git-worktrees`). Gunakan sintaks checkbox (`- [ ]`) untuk pelacakan progres.

**Goal:** Membangun crate baru `crates/local-game` (`dolphin-local-game`) untuk fitur `Add Local Game` (validasi `.exe`, Steam Store + SteamGridDB opsional artwork search, content-hashed artwork store, Library filter), mengubah Sidebar menjadi Quick Dock, menambahkan Halaman Library dengan pencarian & filter, menambah tab `Appearance` di `GameSettingsModal`, menyinkronkan Gamepad Mode, serta memperbarui `CHANGELOG.md`.

**Architecture:** Seluruh logika non-Steam / Local Game hidup terisolasi di crate baru `crates/local-game` (zero GPUI). `domain`, `storage`, `backend-api`, `app-state`, dan `game-settings-ctrl` diperluas backward-compatible. `backend-linux` mengkonsumsi `dolphin-local-game` untuk import `.exe`-only, edit metadata/artwork + migrasi shader cache, dan safe uninstall. Desktop UI menambahkan Quick Dock Sidebar, `LibraryView`, `AddLocalGameModal`, tab `Appearance`, dan setting `SteamGridDB API Key`, sementara Gamepad Mode menampilkan `Local Game` secara native tanpa mengubah 6 tab D-Pad existing.

**Tech Stack:** Rust 2024 Workspace, `gpui-ce 0.3.0`, `reqwest` (`rustls-tls`), `tokio`, `serde`/`serde_json`, `image` (`png`, `jpeg`, `webp`, `ico`), `sha2`, `hex`.

**Spec:** [2026-11-30-library-and-add-local-game-design.md](file:///home/budicuy/Dokumen/PROJEK/dolphin-launcher/docs/superpowers/specs/2026-11-30-library-and-add-local-game-design.md)

**Worktree:** `/home/budicuy/Dokumen/PROJEK/dolphin-launcher/.worktrees/feat-library-and-add-local-game` (branch `feat/library-and-add-local-game`)

## Global Constraints

- Seluruh perubahan kode dikerjakan **di dalam worktree** `.worktrees/feat-library-and-add-local-game` (JANGAN mengedit repo utama di `main` selama pengembangan).
- Rust Edition 2024; `cargo test --workspace --no-fail-fast` dan `cargo clippy --workspace --all-targets -- -D warnings` wajib lulus 0 warning.
- Tidak menambah crate eksternal baru di root `Cargo.toml`; hanya menambah crate internal baru `crates/local-game` (`dolphin-local-game`) dan mengaktifkan feature `"ico"` pada workspace `image`.
- Seluruh perubahan `config.json` backward-compatible (`#[serde(default)]`).
- `Local Game` memakai single shared Wine prefix global, dan uninstall `Local Game` **dilarang keras** menghapus folder game di disk (`delete_game_files` diabaikan & disembunyikan).
- API key SteamGridDB hanya disimpan lokal di `config.json` dan tidak boleh muncul di pesan error atau log.
- Semua tes jaringan wajib offline menggunakan mock HTTP server lokal (`tokio::net::TcpListener`).
- `CHANGELOG.md` wajib mengikuti *Keep a Changelog 1.1.0* dan lolos `no-ai-slop`.

## Review Focus

1. **Proteksi Uninstall `Local Game` di folder bersama:** `remove_install_impl` wajib menolak/mengabaikan `delete_game_files: true` ketika `is_local_game == true` sehingga tidak menghapus folder induk `.exe`, tetapi tetap menghapus `<media_root>/<install_id>/` (diuji di Task 2 & Task 3).
2. **Cache-busting saat mengganti artwork & proteksi override dari `MediaCacheUpdated`:** Mengganti ikon/background menghasilkan filename *content-hashed* baru, menghapus file hash lama, dan `MediaCacheUpdated` tidak menimpa install dengan `has_custom_background == true` (diuji di Task 1, Task 2, Task 3).
3. **Graceful degradation SteamGridDB & kerahasiaan API key:** Ketika SteamGridDB membalas HTTP 401/429 atau timeout, `search_game_artwork` tetap mengembalikan hasil Steam Store dan tidak pernah membocorkan API key di pesan error (diuji di Task 2).
4. **Migrasi shader cache saat rename `display_name`:** Rename saat `RunningState::Idle` memindahkan folder `<shared_prefix>/shadercache/<old_slug>` ke `<new_slug>`, sementara jika game berjalan atau target sudah ada tetap aman tanpa error (diuji di Task 3).
5. **Validasi pasca-dialog GPUI (`.exe` & gambar rusak / non-HTTPS):** File non-`.exe` ditolak pada `validate_local_exe_path` & `add_install_impl`; gambar korup, ukuran >15 MiB, atau URL non-HTTPS ditolak di `crates/local-game` tanpa menyisakan `.hxpart` (diuji di Task 2 & Task 3).

---

## Milestone 1 — Core Models, Crate `crates/local-game`, & Backend Linux

### Task 1: Fondasi Domain, Storage, App-State, Backend-API, & Game-Settings-Ctrl

**Files:**
- Modify: `Cargo.toml` (aktifkan feature `"ico"` pada `image`; registrasi `crates/local-game` & `dolphin-local-game` dilakukan di Task 2 bersama pembuatan crate)
- Modify: `crates/domain/src/{library.rs,navigation.rs,settings.rs}`
- Modify: `crates/storage/src/store.rs`
- Modify: `crates/backend-api/src/lib.rs`
- Modify: `crates/app-state/src/{navigation.rs,library.rs,dispatcher.rs}`
- Modify: `crates/game-settings-ctrl/src/lib.rs`
- Modify: `crates/media-cache/src/lib.rs` (lindungi prefix `custom_icon_` & `custom_background_` di `prune_stale_files`)

**Interfaces:**
- Consumes: Tipe domain & persistence existing.
- Produces:
  - `InstallCard.{is_local_game, has_custom_background}`, `InstallDetails.{is_local_game, has_custom_background}`
  - `ArtworkSource::{LocalFile(String), RemoteUrl(String)}`, `ArtworkProviderKind::{SteamStore, SteamGridDb}`, `ArtworkSearchKind::{Icon, Background}`, `ArtworkCandidate`, `ArtworkImageOption`
  - `CreateInstallRequest.{is_local_game, display_name, custom_icon_source, custom_background_source}`
  - `InstallSettingPatch.{display_name, custom_icon, custom_background}`
  - `GlobalSettings.steamgriddb_api_key`, `GlobalSettingsPatch.steamgriddb_api_key`
  - `MainView::{GameStage, Library}`, `ActivePopup::AddLocalGame`, `GameSettingTab::Appearance` (`GAME_SETTING_TABS: [GameSettingTab; 6]`)
  - `LauncherBackend::{search_game_artwork, search_artwork_images, fetch_artwork_preview}` (default impl)
  - `is_update_available("Local", _) == false` & `is_version_synced("Local") == false`
  - `dispatcher.rs` guard `!has_custom_background` pada `MediaCacheUpdated`.

- [ ] **Step 1: Tulis failing unit tests** (domain `"Local"` checks, storage backward-compat `config.json`, `dispatcher.rs` Review Focus #2 guard, `NavigationState` `MainView`, `GAME_SETTING_TABS` 6 tab, `media-cache` `prune_stale_files` melindungi `custom_icon_*` & `custom_background_*`).
- [ ] **Step 2: Implementasi perubahan tipe & update struct literal di workspace agar kompilasi hijau.**
- [ ] **Step 3: Verifikasi:** `cargo test --workspace && cargo clippy --workspace --all-targets -- -D warnings`.
- [ ] **Step 4: Commit:** `git commit -m "feat(domain,storage,app-state): add local game, artwork, MainView, and Appearance models"`.

---

### Task 2: Crate Baru `crates/local-game` (`dolphin-local-game`)

**Files:**
- Modify: `Cargo.toml` (tambahkan `"crates/local-game"` ke `members` & `dolphin-local-game = { path = "crates/local-game" }` ke `workspace.dependencies`)
- Create: `crates/local-game/Cargo.toml`
- Create: `crates/local-game/src/lib.rs`
- Create: `crates/local-game/src/exe.rs`
- Create: `crates/local-game/src/artwork_search.rs`
- Create: `crates/local-game/src/artwork_store.rs`
- Create: `crates/local-game/src/library_filter.rs`
- Create: `crates/local-game/tests/local_game.rs`

**Interfaces:**
- Consumes: `dolphin-domain` (`ArtworkSource`, `ArtworkCandidate`, `ArtworkImageOption`, `ArtworkProviderKind`, `ArtworkSearchKind`, `InstallCard`, `GameEntry`, `UninstallOptions`, `BackendError`), `dolphin-storage::atomic_write_bytes`.
- Produces:
  - `exe::{validate_local_exe_path, resolve_local_install_dir, derive_title_from_exe_path, build_local_game_id, sanitize_local_uninstall_options}`
  - `artwork_search::{ArtworkSearchEndpoints, search_game_artwork, search_artwork_images}`
  - `artwork_store::{LocalArtworkStore, MAX_ARTWORK_BYTES}` (`install_custom_icon`, `install_custom_background`, `clear_custom_icon`, `clear_custom_background`, `remove_install_media_dir`, `fetch_preview_to_temp_cache`)
  - `library_filter::{LibraryFilter, LibraryGridItem, filter_library_items}`

- [ ] **Step 1: Tulis failing tests di `crates/local-game/tests/local_game.rs`**
  - `test_exe_validation_title_derivation_slug_and_safe_uninstall`: validasi `.exe`, tolak `.txt`/kosong (Review Focus #5), `derive_title_from_exe_path`, `build_local_game_id` unik, `sanitize_local_uninstall_options` selalu memaksa `delete_game_files = false` (Review Focus #1).
  - `test_steam_store_search_and_image_options`: mock `/api/storesearch` → kandidat & opsi `Icon`/`Background`.
  - `test_steamgriddb_merges_and_degrades_gracefully_without_leaking_key` (Review Focus #3).
  - `test_custom_icon_square_crop_ico_decode_and_hash_rotation` (Review Focus #2).
  - `test_custom_background_hero_fallback_to_header_and_hash_rotation` (Review Focus #2).
  - `test_rejects_non_https_corrupt_image_and_oversized_payload` (Review Focus #5).
  - `test_library_filter_all_installed_local_catalog_and_search`: uji semua 4 filter `LibraryFilter` + substring search case-insensitive.
- [ ] **Step 2: Implementasi `crates/local-game` (`exe.rs`, `artwork_search.rs`, `artwork_store.rs`, `library_filter.rs`, `lib.rs`).**
- [ ] **Step 3: Verifikasi:** `cargo test -p dolphin-local-game && cargo clippy -p dolphin-local-game --all-targets -- -D warnings`.
- [ ] **Step 4: Commit:** `git commit -m "feat(local-game): add dedicated dolphin-local-game crate for exe import, artwork search, and library filtering"`.

---

### Task 3: Integrasi `backend-linux` dengan `dolphin-local-game`

**Files:**
- Modify: `crates/backend-linux/Cargo.toml` (tambah `dolphin-local-game = { workspace = true }`)
- Modify: `crates/backend-linux/src/lib.rs` (implementasikan `search_game_artwork`, `search_artwork_images`, `fetch_artwork_preview` via `dolphin-local-game`)
- Modify: `crates/backend-linux/src/state.rs` (guard `apply_cached_media_to_card` & `apply_cached_media_to_details` agar tidak menimpa `background_image_path.is_some()`)
- Modify: `crates/backend-linux/src/ops/library_ops.rs` (`add_install_impl` untuk `is_local_game`, `update_install_setting_impl` untuk `display_name` + rename shader cache + `custom_icon`/`custom_background`, `remove_install_impl` proteksi disk Local Game + hapus media dir)
- Modify: `crates/backend-linux/src/ops/settings_ops.rs` (persist `steamgriddb_api_key`)
- Create: `crates/backend-linux/tests/local_game_e2e.rs`

**Interfaces:**
- Consumes: `dolphin-local-game` dari Task 2; tipe domain & storage dari Task 1.
- Produces: Implementasi E2E `LinuxBackend` untuk `Add Local Game`, edit `Appearance` + shader cache rename, safe uninstall, dan persist `steamgriddb_api_key`.

- [ ] **Step 1: Tulis failing tests di `crates/backend-linux/tests/local_game_e2e.rs`** (4 skenario: `.exe`-only + reject non-`.exe` Review Focus #5; rename `display_name` + migrasi shader cache + rotasi/reset artwork Review Focus #2 & #4; uninstall Local Game tidak menghapus folder induk meski `delete_game_files: true` Review Focus #1; persist `steamgriddb_api_key`).
- [ ] **Step 2: Implementasi integrasi di `crates/backend-linux/`.**
- [ ] **Step 3: Verifikasi Milestone 1 penuh:** `cargo test --workspace && cargo clippy --workspace --all-targets -- -D warnings`.
- [ ] **Step 4: Commit:** `git commit -m "feat(backend-linux): wire dolphin-local-game for Add Local Game, artwork edits, shader rename, and safe uninstall"`.

---

## Milestone 2 — Desktop UI: Quick Dock Sidebar, Halaman Library, & Modal `Add Local Game`

### Task 4: Renderer Ikon Absolut, Quick Dock Sidebar, & Halaman Library

**Files:**
- Modify: `ui/Cargo.toml` (tambah `dolphin-local-game = { workspace = true }`)
- Modify: `ui/src/lib.rs:40-70` (dukung absolute `PathBuf` di `render_game_icon_with_grayscale` + ekspor `pub mod library_view;`)
- Modify: `crates/home-stage/src/sidebar.rs` (ubah `build_sidebar_dock_entries` menjadi Quick Dock `library.installs` only + update unit test)
- Modify: `ui/src/home_stage/sidebar.rs` (tombol pinned atas `Library`, daftar `installs` di tengah, tombol pinned bawah `+` `Add Local Game`)
- Create: `ui/src/library_view/mod.rs` (GPUI `LibraryView` memakai `dolphin_local_game::library_filter`: header search + filter pills + `+ Add Local Game`, grid kartu visual, empty search state)
- Modify: `ui/src/home_stage/home_overlays.rs` (sembunyikan tombol `Check Update` saat `is_local_game == true`)
- Modify: `ui/src/root_shell/mod.rs` (render `LibraryView` saat `nav.main_view == MainView::Library`, `Escape` balik ke `GameStage`, auto-switch ke `MainView::Library` saat `installs` kosong pada bootstrap maupun setelah uninstall terakhir)
- Modify: `app/src/lib.rs` (sinkronkan `MainView::Library` pada initial bootstrap jika `snapshot.installs.is_empty()`)

**Interfaces:**
- Consumes: `dolphin_local_game::library_filter::{LibraryFilter, filter_library_items}`, `MainView`, `ActivePopup::AddLocalGame`.
- Produces: `LibraryView`, Quick Dock `Sidebar`, dan renderer ikon absolut di `dolphin-ui`.

- [ ] **Step 1: Tulis/perbarui unit tests** (`crates/home-stage/src/sidebar.rs` Quick Dock only, `ui/src/lib.rs` absolute path icon rendering).
- [ ] **Step 2: Implementasi Quick Dock Sidebar, `LibraryView`, & wiring `RootShell` + `app`.**
- [ ] **Step 3: Verifikasi:** `cargo test -p dolphin-home-stage -p dolphin-ui -p dolphin-launcher && cargo clippy --workspace --all-targets -- -D warnings`.
- [ ] **Step 4: Commit:** `git commit -m "feat(ui): add Quick Dock sidebar, Library page with search/filters, and absolute icon rendering"`.

---

### Task 5: Modal `Add Local Game` (`ui/src/popups/add_local_game/`)

**Files:**
- Create: `ui/src/popups/add_local_game/state.rs` (UI form state memakai `dolphin_local_game::exe` + unit tests state transisi rekomendasi vs manual override)
- Create: `ui/src/popups/add_local_game/mod.rs` (GPUI `AddLocalGameModal`: `PathInput` `.exe`, `TextInput` judul + debounce 400ms autocomplete dropdown, 2 kartu preview Icon & Background dengan `Search` mandiri / `Import File` / `Clear`, submit `CreateInstallRequest`)
- Modify: `ui/src/popups/mod.rs` (ekspor `AddLocalGameModal`)
- Modify: `ui/src/root_shell/mod.rs` (mount `AddLocalGameModal` pada `ActivePopup::AddLocalGame`)

**Interfaces:**
- Consumes: `dolphin_local_game::exe`, `LauncherBackend::{add_install, search_game_artwork, search_artwork_images, fetch_artwork_preview}`.
- Produces: `AddLocalGameModal`.

- [ ] **Step 1: Tulis failing unit tests di `ui/src/popups/add_local_game/state.rs`** (pilih rekomendasi → auto-isi judul/icon/bg, edit judul manual atau override icon lokal tetap mempertahankan bg).
- [ ] **Step 2: Implementasi `AddLocalGameModal` & wiring di `RootShell`.**
- [ ] **Step 3: Verifikasi Milestone 2 penuh:** `cargo test --workspace && cargo clippy --workspace --all-targets -- -D warnings`.
- [ ] **Step 4: Commit:** `git commit -m "feat(ui): add Add Local Game modal with exe picker, title autocomplete, and artwork customization"`.

---

## Milestone 3 — Tab `Appearance`, SteamGridDB Setting, Gamepad Mode, & `CHANGELOG.md`

### Task 6: Tab `Appearance` di `GameSettingsModal` & Input `SteamGridDB API Key` di `IslandSettingsPanel`

**Files:**
- Create: `ui/src/popups/game_settings/tabs/appearance_tab.rs`
- Modify: `ui/src/popups/game_settings/tabs/mod.rs`
- Modify: `ui/src/popups/game_settings/mod.rs` (6 tab `[Launch, Compat, Shader, Manage, Appearance, Uninstall]`, `tab_focus_handles: [FocusHandle; 6]`)
- Modify: `ui/src/popups/game_settings/actions.rs` (kirim `display_name`, `custom_icon`, `custom_background` saat Save)
- Modify: `ui/src/popups/game_settings/tabs/manage_tab.rs` (sembunyikan CDN Verify/Repair & Optional Packs untuk `is_local_game`)
- Modify: `ui/src/popups/game_settings/tabs/uninstall_tab.rs` (sembunyikan toggle `Delete Game Files` untuk `is_local_game` + teks info aman)
- Modify: `ui/src/dynamic_island/panels/settings_panel/{mod.rs,sections.rs}` (tambah input `SteamGridDB API Key (Optional)` + `Save` / `Clear`)

**Interfaces:**
- Consumes: `GameSettingTab::Appearance`, `InstallSettingPatch`, `GlobalSettingsPatch.steamgriddb_api_key`, `LauncherBackend::{search_artwork_images, fetch_artwork_preview}`.
- Produces: Tab `Appearance` penuh di Desktop `GameSettingsModal` + setting `SteamGridDB API Key` di `IslandSettingsPanel`.

- [ ] **Step 1: Tulis/perbarui unit tests** (`game_settings/mod.rs` 6 tab, `appearance_tab.rs` `build_appearance_patch`).
- [ ] **Step 2: Implementasi tab `Appearance`, guard `Manage`/`Uninstall`, & input `SteamGridDB API Key`.**
- [ ] **Step 3: Verifikasi:** `cargo test -p dolphin-ui -p dolphin-game-settings-ctrl && cargo clippy --workspace --all-targets -- -D warnings`.
- [ ] **Step 4: Commit:** `git commit -m "feat(ui): add Appearance settings tab and optional SteamGridDB API key setting"`.

---

### Task 7: Sinkronisasi Gamepad Mode untuk `Local Game`

**Files:**
- Modify: `ui/src/gamepad_mode/{mod.rs,detail_morph.rs,overview_tab.rs,poster_cache.rs}`
- Modify: `ui/tests/gamepad_mode_ui.rs`

**Interfaces:**
- Consumes: `InstallCard.{is_local_game, icon_path, background_image_path}`, `InstallDetails.is_local_game`.
- Produces: Carousel & detail view Gamepad Mode menampilkan `Local Game` lengkap dengan ikon & background kustom, menyembunyikan `Check Update`, menjaga `GamepadDetailTab::ALL.len() == 6`.

- [ ] **Step 1: Tulis failing test di `ui/tests/gamepad_mode_ui.rs`** (`test_gamepad_carousel_displays_local_game_with_custom_artwork_and_hides_cdn_update`).
- [ ] **Step 2: Implementasi penyesuaian di `ui/src/gamepad_mode/`.**
- [ ] **Step 3: Verifikasi:** `cargo test -p dolphin-ui --test gamepad_mode_ui && cargo test --workspace`.
- [ ] **Step 4: Commit:** `git commit -m "feat(gamepad-mode): display local games with custom artwork and guard CDN-only actions"`.

---

### Task 8: Pembaruan `CHANGELOG.md` (*Keep a Changelog 1.1.0*, bebas AI slop)

**Files:**
- Modify: `CHANGELOG.md`

- [ ] **Step 1: Perbarui section `[Unreleased]` di `CHANGELOG.md`** (faktual untuk `crates/local-game`, Quick Dock Sidebar, Halaman Library, `Add Local Game`, Steam Store + SteamGridDB opsional, tab `Appearance`, Gamepad Mode sync, safe uninstall) dan audit ketat `no-ai-slop`.
- [ ] **Step 2: Commit:** `git add CHANGELOG.md && git commit -m "docs: update CHANGELOG.md for Library view, Add Local Game, and dolphin-local-game crate"`.

---

## Verifikasi Akhir (Swarm Verifier `gemini-4-neon-high`)

Setelah Task 1–8 selesai di worktree `.worktrees/feat-library-and-add-local-game`:
- Jalankan 1 worker verifier via `swarm{action:"add", model:"gemini-4-neon-high"}` (read-only, dilarang mengedit file) untuk:
  1. Audit *spec compliance* + *code quality* terhadap spec, plan (termasuk 5 item **Review Focus**), dan `git diff main..HEAD`, plus audit `no-ai-slop` pada `CHANGELOG.md`.
  2. Verifikasi segar penuh di worktree:
     - `cargo test --workspace --no-fail-fast`
     - `cargo clippy --workspace --all-targets -- -D warnings`
     - `git status -s`
  3. Jika ada temuan `Critical`/`Important`/`spec ❌`, kembalikan ke implementer `gemini-4-hydrogen-medium` lalu lakukan *scoped re-review* (maks 2 putaran).
  4. Setelah bersih, selesaikan integrasi branch lewat `superpowers:finishing-a-development-branch`.
