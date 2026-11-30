# Desain Arsitektur: Halaman Library, Quick Dock Sidebar, & Crate `crates/local-game` (`Add Local Game`)

Tanggal: 2026-11-30 (Revisi 2 — Dedicated Crate `crates/local-game` + `.worktrees/`)  
Status: Siap Review User (Lulus Builder Check + Revisi Crate Terpisah)  
Repositori: `dolphin-launcher`

---

## 1. Tujuan & Konteks

Memperluas `dolphin-launcher` agar tidak hanya mengelola 8 game katalog resmi, melainkan juga menjadi launcher Linux terpusat untuk game PC eksternal mana pun (**`Add Local Game`**, setara *Add a Non-Steam Game* di Steam / *Add Game* di Heroic) sekaligus menyediakan **Halaman Library** khusus dengan pencarian dan filter.

Seluruh logika khusus game eksternal/non-Steam (validasi `.exe`, derivasi judul & slug unik, pencarian artwork Steam Store + SteamGridDB v2, caching artwork *content-hashed*, proteksi uninstall, dan filter Library pure) dipisahkan ke dalam **satu crate workspace baru yang mandiri: `crates/local-game` (`dolphin-local-game`)**, menjaga batas tanggung jawab yang bersih dengan `crates/media-cache`, `crates/game-import`, dan `crates/backend-linux`. Pengembangan dikerjakan terisolasi di git worktree `.worktrees/feat-library-and-add-local-game` (branch `feat/library-and-add-local-game`).

---

## 2. Goals, Non-Goals, & Anti-Goals

### Goals
1. **Crate Mandiri `crates/local-game` (`dolphin-local-game`):** Menampung seluruh domain helper & layanan untuk `Add Local Game`, pencarian metadata/artwork (Steam Store + SteamGridDB opsional), normalisasi/caching gambar *content-hashed*, dan pure filter/search Library — bebas dependensi GPUI sehingga mudah diuji unit & mock HTTP secara offline.
2. **Quick Dock Sidebar:** Sidebar kiri menampilkan tombol **Library** (ikon grid) di bagian paling atas, daftar game yang sudah terpasang + Local Game di tengah (mendukung drag-drop reorder & klik kanan), dan tombol **`+` (`Add Local Game`)** di bagian paling bawah.
3. **Halaman Library + Pencarian & Filter:** Tampilan penuh menggantikan area panggung utama saat tombol Library aktif, berisi search bar real-time, filter (`All`, `Installed`, `Local`, `Catalog`), tombol `+ Add Local Game`, dan grid kartu visual (wallpaper + ikon + judul + badge status).
4. **Fitur `Add Local Game` Berbasis File `.exe`:**
   - User cukup memilih **file `.exe`** saja lewat file picker native (working directory / `install_path` otomatis diambil dari folder induk `.exe`).
   - **Autocomplete Judul & Artwork Fleksibel:** Saat user mengetik judul game (dengan *debounce* ~400ms), muncul daftar rekomendasi judul game beserta thumbnail preview ikon & wallpaper background. Mengklik rekomendasi otomatis mengisi judul, ikon, dan wallpaper, tetapi user tetap bebas mengetik nama apa pun dan **ikon maupun background masing-masing tetap bisa di-search ulang secara terpisah atau di-import dari file gambar lokal** (`png`/`jpg`/`webp`/`ico`).
5. **Artwork Search Dua Sumber (Sopan & Legal):**
   - **Default *zero-setup*:** Steam Store Search API (`store.steampowered.com/api/storesearch/`) + Steam CDN (`library_hero.jpg` / `page_bg_raw.jpg` / `header.jpg`), dipanggil on-demand saat user mengetik pencarian (debounce 400ms), di-cache lokal di `<cache_dir>/media/<install_id>/`, dan tidak membundel aset berhak cipta ke repo.
   - **Opsional BYO Key:** Kolom **SteamGridDB API Key** opsional di Global Settings Desktop (`IslandSettingsPanel`, disimpan lokal di `config.json`). Jika terisi, pencarian judul/ikon/background juga mengkueri SteamGridDB API v2 (`/api/v2/search/autocomplete`, `/icons/game`, `/heroes/game`).
6. **Edit Artwork & Metadata di `GameSettingsModal` (Desktop):** Tab baru **`Appearance`** (ditempatkan sebelum `Uninstall`) memungkinkan user mengubah judul (`display_name`), ikon, dan background wallpaper kapan saja setelah game ditambahkan (via search ulang, browse file lokal, atau reset ke default).
7. **Sinkronisasi Gamepad Mode:** Seluruh `Local Game` otomatis muncul di carousel dan halaman detail **Gamepad Mode** lengkap dengan ikon dan background kustomnya, serta bisa langsung dijalankan lewat `Dolphin Proton`. (`GamepadDetailTab` tetap 6 tab agar navigasi D-Pad existing tetap utuh.)
8. **Dokumentasi:** Memperbarui `CHANGELOG.md` (*Keep a Changelog 1.1.0*, bebas AI slop).

### Non-Goals
- Tidak menambahkan integrasi login akun/DRM store pihak ketiga (Steam/Epic/GOG login atau sinkronisasi otomatis library Steam).
- Tidak menambahkan custom per-install Wine prefix untuk `Local Game` — mengikuti kebijakan **single shared prefix** yang berlaku konsisten di seluruh `dolphin-launcher`.
- Tidak menyediakan auto-update/verify CDN untuk `Local Game`.
- Tidak menambahkan editor artwork atau text input API key ke dalam `GamepadMode`.

### Anti-Goals
- **Jangan pernah menghapus folder induk `Local Game` saat Uninstall:** Karena `install_path` diturunkan dari `exe.parent()` (yang bisa saja folder bersama seperti `~/Downloads`), melepas `Local Game` **HANYA** menghapus entri dari launcher + cache artwork lokalnya di `<media_root>/<install_id>/` (toggle `Delete Game Files` disembunyikan & diblokir di backend untuk `is_local_game == true`).
- **Jangan ada tekstur stale saat mengganti ikon/background:** Semua file artwork kustom memakai nama **content-hashed** (`custom_icon_<sha8>.png`, `custom_background_<sha8>.*`) dengan pembersihan file versi lama agar cache `BackgroundStage`, `ImageLruCache`, `PosterCache`, dan GPUI `img(PathBuf)` otomatis ter-invalidate.
- **Jangan biarkan `spawn_media_sync_task` menimpa custom background game katalog:** Override per-install selalu menang atas cache katalog `game_id`.
- **Jangan membocorkan API key SteamGridDB ke log/error.**
- **Jangan merusak 8 game katalog resmi.**

---

## 3. Batasan Teknis (Constraints)

1. **Dependensi Workspace Minimal:** Tidak menambah crate eksternal baru di `Cargo.toml`; cukup mengaktifkan feature `"ico"` pada crate `image` yang sudah ada (`features = ["png", "jpeg", "webp", "ico"]`) dan mendaftarkan crate internal baru `crates/local-game` (`dolphin-local-game`) di workspace.
2. **Isolasi Pengembangan via Git Worktree:** Seluruh implementasi dijalankan di `.worktrees/feat-library-and-add-local-game` pada branch `feat/library-and-add-local-game` (sesuai `superpowers:using-git-worktrees`), menjaga branch `main` bersih sampai seluruh verifikasi selesai.
3. **Validasi Pasca-Dialog GPUI:** Karena `gpui-ce 0.3.0` `PathPromptOptions` belum mendukung filter ekstensi di dialog OS, validasi `.exe` dan format gambar (`image::load_from_memory`) dilakukan pasca-pilihan di UI & `crates/local-game`.
4. **Keamanan Download Gambar:** Hanya izinkan skema `https://` pada produksi (dengan override base URL khusus tes offline), batas maksimum 15 MiB per gambar, dan validasi decode via `image` sebelum penulisan atomik.
5. **Offline Deterministic Tests:** Semua tes Steam Store Search, SteamGridDB v2, persistence, dan state berjalan offline dengan mock HTTP server lokal.

---

## 4. Pendekatan yang Dipertimbangkan

| Pendekatan | Ringkasan | Trade-off | Keputusan |
| :--- | :--- | :--- | :--- |
| **Pendekatan A — Dedicated `crates/local-game` + 3 Milestone di `.worktrees/` (Dipilih)** | Memisahkan seluruh logika Local Game, artwork search (Steam + SteamGridDB), content-hashed artwork store, dan Library filter ke crate baru `crates/local-game`, lalu mengintegrasikannya ke `backend-linux`, Desktop UI, dan Gamepad Mode dalam 3 milestone di worktree terisolasi. | Menambah 1 crate internal yang fokus & mudah dites tanpa membebani `crates/media-cache`, sekaligus menjaga `main` tetap bersih selama pengerjaan. | **Dipilih oleh user** |
| **Pendekatan A-lama (di dalam `media-cache`)** | Menaruh `artwork_search.rs` di dalam `crates/media-cache`. | Mencampur tanggung jawab cache media katalog CDN dengan manajemen game lokal & pencarian store eksternal. | Diganti ke `crates/local-game` |
| **Pendekatan B (MVP Cepat)** | Tanpa SteamGridDB dan tanpa tab `Appearance`. | Kurang fleksibel untuk game non-Steam maupun ganti artwork belakangan. | Ditolak |
| **Pendekatan C (2 Proyek Terpisah)** | Pecah Library & Add Local Game jadi dua siklus spec/plan/PR terpisah. | Butuh dua kali siklus penuh & refactor ulang komponen UI. | Ditolak |

---

## 5. Rancangan Arsitektur Detail

### 5.1 Crate Baru: `crates/local-game` (`dolphin-local-game`)

```text
crates/local-game/
  Cargo.toml           # deps: dolphin-domain, dolphin-storage, reqwest, serde, serde_json, tokio, image, sha2, hex
  src/
    lib.rs             # Re-exports publik untuk backend-linux & ui
    exe.rs             # validate_local_exe_path, resolve_local_install_dir, derive_title_from_exe_path, build_local_game_id, sanitize_uninstall_options
    artwork_search.rs  # Steam Store Search (default) + SteamGridDB API v2 (opsional) dengan graceful fallback & anti-key-leak
    artwork_store.rs   # Content-hashed custom_icon_<sha8>.png (1:1 256x256 + .ico), custom_background_<sha8>.*, fallback hero->page_bg->header, preview LRU cache, remove_install_media_dir
    library_filter.rs  # Pure headless LibraryFilter::{All, Installed, Local, Catalog}, LibraryGridItem, filter_library_items
  tests/
    local_game.rs      # Unit + offline mock HTTP tests untuk seluruh modul
```

- `crates/media-cache/src/lib.rs`: tetap ramping mengurus cache media katalog resmi, cukup tambahkan pengecualian di `prune_stale_files` agar tidak menghapus file berawalan `custom_icon_` atau `custom_background_`.

### 5.2 Pembaruan Domain, Persistence, & Backend-API (`crates/domain`, `crates/storage`, `crates/backend-api`, `crates/app-state`)

1. **`InstallCard` & `InstallDetails` (`crates/domain/src/library.rs`):**
   - Tambah `pub is_local_game: bool` dan `pub has_custom_background: bool`.
   - `is_update_available("Local", _) == false` & `is_version_synced("Local") == false`.
2. **Model Artwork & Request (`crates/domain/src/library.rs`, `settings.rs`, `navigation.rs`):**
   - `ArtworkSource::{LocalFile(String), RemoteUrl(String)}`, `ArtworkProviderKind::{SteamStore, SteamGridDb}`, `ArtworkSearchKind::{Icon, Background}`, `ArtworkCandidate`, `ArtworkImageOption`.
   - `CreateInstallRequest`: tambah `is_local_game`, `display_name`, `custom_icon_source`, `custom_background_source`.
   - `InstallSettingPatch`: tambah `display_name`, `custom_icon: Option<Option<ArtworkSource>>`, `custom_background: Option<Option<ArtworkSource>>`.
   - `GlobalSettings` & `GlobalSettingsPatch`: tambah `steamgriddb_api_key`.
   - `MainView::{GameStage, Library}`, `ActivePopup::AddLocalGame`, `GameSettingTab::Appearance` (urutan `[Launch, Compat, Shader, Manage, Appearance, Uninstall]`, `GAME_SETTING_TABS: [GameSettingTab; 6]`).
3. **Persistence (`crates/storage/src/store.rs`):**
   - `PersistedInstall`: tambah `#[serde(default)] pub is_local_game: bool` dan `#[serde(default)] pub background_image_path: Option<String>`.
   - `PersistedGlobalSettings`: tambah `#[serde(default)] pub steamgriddb_api_key: String`.
4. **`LauncherBackend` (`crates/backend-api/src/lib.rs`, dengan default impl):**
   - `search_game_artwork(&self, query: &str) -> BackendFuture<Result<Vec<ArtworkCandidate>, BackendError>>`
   - `search_artwork_images(&self, query: &str, kind: ArtworkSearchKind) -> BackendFuture<Result<Vec<ArtworkImageOption>, BackendError>>`
   - `fetch_artwork_preview(&self, url: &str) -> BackendFuture<Result<String, BackendError>>`
5. **Reducer & Guard (`crates/app-state/src/dispatcher.rs`, `crates/backend-linux/src/state.rs`):**
   - `MediaCacheUpdated` & `apply_cached_media_to_card`/`to_details` hanya memperbarui `background_image_path` jika `!has_custom_background` / `background_image_path.is_none()`.

### 5.3 Integrasi `backend-linux` (`crates/backend-linux`)

- Mengkonsumsi `dolphin-local-game` untuk:
  - `add_install_impl` (`is_local_game == true`): validasi `.exe`, turunkan `install_dir = exe.parent()`, derivasi judul & `"local-<slug>"` unik, `installed_version = "Local"`, pakai shared prefix global, pasang artwork content-hashed via `LocalArtworkStore`, skip `spawn_media_sync_task` & download queue.
  - `update_install_setting_impl`: edit `display_name` (otomatis `fs::rename` folder shader cache lama ke slug baru saat `RunningState::Idle` dan tujuan tidak bentrok), set/ganti/reset `custom_icon` & `custom_background`.
  - `remove_install_impl`: jika `target.is_local_game == true`, abaikan `opts.delete_game_files` (anti `rm -rf` folder bersama) dan hapus `<media_root>/<install_id>/`.
  - `update_global_settings_impl`: simpan `steamgriddb_api_key`.
  - Delegasikan `search_game_artwork`, `search_artwork_images`, `fetch_artwork_preview` ke `dolphin-local-game`.

### 5.4 UI Desktop & Gamepad Mode (`ui/`, `crates/home-stage/`, `app/`)

1. **Renderer Ikon Absolut (`ui/src/lib.rs`):** `Path::new(resolved).is_absolute()` → `img(PathBuf::from(resolved))`; selain itu → `img(resolved.to_string())`.
2. **Quick Dock Sidebar (`crates/home-stage/src/sidebar.rs`, `ui/src/home_stage/sidebar.rs`):** Tombol pinned atas `Library`, daftar scrollable khusus `library.installs` (terpasang + Local Game, draggable), tombol pinned bawah `+` (`Add Local Game`). Bootstrap kosong & hapus install terakhir otomatis membuka `MainView::Library`.
3. **Halaman Library (`ui/src/library_view/mod.rs`):** Memakai `dolphin_local_game::library_filter` untuk search real-time & filter `All / Installed / Local / Catalog`, tombol `+ Add Local Game`, grid kartu visual 16:10, dan `Escape` kembali ke `GameStage`.
4. **Modal `Add Local Game` (`ui/src/popups/add_local_game/`):** Picker `.exe` + validasi + auto-judul via `dolphin-local-game`, autocomplete judul debounce 400ms dengan thumbnail & badge `Steam`/`SGDB`, serta kartu preview **Icon** & **Background** terpisah (`Search` dengan kata kunci mandiri, `Import File`, `Clear`).
5. **Tab `Appearance` & SteamGridDB Key:** Tab `Appearance` (sebelum `Uninstall`) di `GameSettingsModal`, guard `Manage`/`Uninstall` untuk `is_local_game`, sembunyikan `Check Update` di `HomeOverlaysView`, dan input `SteamGridDB API Key (Optional)` di `IslandSettingsPanel`.
6. **Gamepad Mode (`ui/src/gamepad_mode/`):** `Local Game` tampil di carousel & detail view dengan ikon & background kustomnya, tanpa tombol `Check Update`, mempertahankan `GamepadDetailTab` 6 tab dan seluruh test D-Pad existing.

---

## 6. Rencana Milestone (3 Milestone di `.worktrees/feat-library-and-add-local-game`)

- **Milestone 1:** Fondasi `domain`/`storage`/`backend-api`/`app-state`/`game-settings-ctrl` + crate baru **`crates/local-game`** + integrasi `backend-linux`.
- **Milestone 2:** Renderer ikon absolut + Quick Dock Sidebar + Halaman Library + Modal `Add Local Game`.
- **Milestone 3:** Tab `Appearance` + input `SteamGridDB API Key` + Gamepad Mode sync + pembaruan `CHANGELOG.md` (*Keep a Changelog*, bebas AI slop) + verifikasi akhir.
