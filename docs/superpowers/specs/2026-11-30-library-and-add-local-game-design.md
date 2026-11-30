# Desain Arsitektur: Halaman Library, Quick Dock Sidebar, & Fitur `Add Local Game`

Tanggal: 2026-11-30  
Status: Siap Review User (Lulus Builder Check)  
Repositori: `dolphin-launcher`

---

## 1. Tujuan & Konteks

Memperluas `dolphin-launcher` agar tidak hanya mengelola 8 game katalog resmi, melainkan juga menjadi launcher Linux terpusat untuk game PC eksternal mana pun (**`Add Local Game`**, setara *Add a Non-Steam Game* di Steam / *Add Game* di Heroic) sekaligus menyediakan **Halaman Library** khusus dengan pencarian dan filter.

Saat ini [Sidebar](file:///home/budicuy/Dokumen/PROJEK/dolphin-launcher/ui/src/home_stage/sidebar.rs) kiri menampilkan seluruh game katalog yang belum terpasang dalam bentuk ikon abu-abu di bawah game terpasang. Memisahkan katalog lengkap ke **Halaman Library** dan menjadikan Sidebar kiri sebagai **Quick Dock** (khusus game terpasang + Local Game) membuat navigasi tetap ringkas sementara seluruh koleksi tetap mudah dicari dan dikelola.

---

## 2. Goals, Non-Goals, & Anti-Goals

### Goals
1. **Quick Dock Sidebar:** Sidebar kiri menampilkan tombol **Library** (ikon grid) di bagian paling atas, daftar game yang sudah terpasang + Local Game di tengah (tetap mendukung drag-drop reorder & klik kanan), dan tombol **`+` (`Add Local Game`)** di bagian paling bawah.
2. **Halaman Library + Pencarian & Filter:** Tampilan penuh menggantikan area panggung utama saat tombol Library aktif, berisi search bar real-time (mencari judul game), filter (`All`, `Installed`, `Local`, `Catalog`), tombol `+ Add Local Game`, dan grid kartu visual (wallpaper + ikon + judul + badge status).
3. **Fitur `Add Local Game` Berbasis File `.exe`:**
   - User cukup memilih **file `.exe`** saja lewat file picker native (working directory / `install_path` otomatis diambil dari folder induk `.exe`).
   - **Autocomplete Judul & Artwork Fleksibel:** Saat user mengetik judul game (dengan *debounce* ~400ms), muncul daftar rekomendasi judul game beserta thumbnail preview ikon & wallpaper background. Mengklik rekomendasi otomatis mengisi judul, ikon, dan wallpaper, tetapi user tetap bebas mengetik nama apa pun dan **ikon maupun background masing-masing tetap bisa di-search ulang secara terpisah atau di-import dari file gambar lokal** (`png`/`jpg`/`webp`/`ico`).
4. **Artwork Search Dua Sumber (Sopan & Legal):**
   - **Default *zero-setup*:** Steam Store Search API (`store.steampowered.com/api/storesearch/`) + Steam CDN (`library_hero.jpg` / `page_bg_raw.jpg` / `header.jpg`), dipanggil on-demand saat user mengetik pencarian (debounce 400ms), di-cache lokal di `<cache_dir>/media/<install_id>/`, dan tidak membundel aset berhak cipta ke repo.
   - **Opsional BYO Key:** Kolom **SteamGridDB API Key** opsional di Global Settings Desktop (`IslandSettingsPanel`, disimpan lokal di `config.json`). Jika terisi, pencarian judul/ikon/background juga mengkueri SteamGridDB API v2 (`/api/v2/search/autocomplete`, `/icons/game`, `/heroes/game`).
5. **Edit Artwork & Metadata di `GameSettingsModal` (Desktop):** Tab baru **`Appearance`** (ditempatkan sebelum `Uninstall`) memungkinkan user mengubah judul (`display_name`), ikon, dan background wallpaper kapan saja setelah game ditambahkan (via search ulang, browse file lokal, atau reset ke default).
6. **Sinkronisasi Gamepad Mode:** Seluruh `Local Game` otomatis muncul di carousel dan halaman detail **Gamepad Mode** lengkap dengan ikon dan background kustomnya, serta bisa langsung dijalankan lewat `Dolphin Proton`. (Tab `Appearance` untuk edit artwork & input SteamGridDB tetap Desktop-only; `GamepadDetailTab` tetap 6 tab agar navigasi D-Pad existing tidak terganggu.)
7. **Dokumentasi:** Memperbarui `CHANGELOG.md` (*Keep a Changelog 1.1.0*, bebas AI slop).

### Non-Goals
- Tidak menambahkan integrasi login akun/DRM store pihak ketiga (Steam/Epic/GOG login atau sinkronisasi otomatis library Steam).
- Tidak menambahkan custom per-install Wine prefix untuk `Local Game` — `Local Game` mengikuti kebijakan **single shared prefix** yang berlaku konsisten di seluruh `dolphin-launcher` (`launch_ops.rs`, `library_ops.rs`, `manage_tab.rs`).
- Tidak menyediakan auto-update/verify CDN untuk `Local Game`.
- Tidak menambahkan editor artwork atau text input API key ke dalam `GamepadMode` (`GamepadDetailTab` tetap 6 tab, `GamepadSettingsPanel` tetap controller-native).

### Anti-Goals
- **Jangan pernah menghapus folder induk `Local Game` saat Uninstall:** Karena `install_path` diturunkan dari `exe.parent()` (yang bisa saja folder bersama seperti `~/Downloads`), melepas `Local Game` **HANYA** menghapus entri dari launcher + cache artwork lokalnya di `<media_root>/<install_id>/` (toggle `Delete Game Files` disembunyikan & diblokir di backend untuk `is_local_game == true`).
- **Jangan ada tekstur stale saat mengganti ikon/background:** Semua file artwork kustom wajib memakai nama **content-hashed** (`custom_icon_<sha8>.png`, `custom_background_<sha8>.webp`) dengan pembersihan file versi lama agar cache `BackgroundStage`, `ImageLruCache`, `PosterCache`, dan GPUI `img(PathBuf)` otomatis ter-invalidate.
- **Jangan biarkan `spawn_media_sync_task` menimpa custom background game katalog:** Override per-install selalu menang atas cache katalog `game_id`.
- **Jangan membocorkan API key SteamGridDB ke log/error:** Key disimpan hanya di `config.json` lokal dan tidak pernah dicetak di pesan error atau stdout/stderr.
- **Jangan merusak 8 game katalog resmi:** Seluruh preflight, download, update, optional pack, verify/repair, import, dan launch 8 game katalog wajib lulus tanpa regresi.

---

## 3. Batasan Teknis (Constraints)

1. **Dependensi Workspace Minimal:** Tidak menambah crate baru; cukup mengaktifkan feature `"ico"` pada crate `image` yang sudah ada di `Cargo.toml` (`features = ["png", "jpeg", "webp", "ico"]`) dan menambahkan `image = { workspace = true }` di `crates/media-cache/Cargo.toml` agar ikon `.ico` dari SteamGridDB dapat di-decode secara native.
2. **Validasi Pasca-Dialog GPUI:** Karena `gpui-ce 0.3.0` `PathPromptOptions` belum mendukung filter ekstensi di dialog OS, validasi ekstensi `.exe` (untuk `Add Local Game`) dan format gambar (`image::load_from_memory` untuk icon/background) dilakukan pasca-pilihan di UI & backend dengan pesan error yang jelas.
3. **Keamanan Download Gambar:** Hanya izinkan skema `https://` pada produksi (dengan helper base-URL override khusus tes offline), batas maksimum 15 MiB per gambar, dan validasi decode via `image` sebelum menulis atomik ke disk.
4. **Offline Deterministic Tests:** Semua tes untuk Steam Store Search, SteamGridDB v2, persistence, dan state wajib berjalan offline dengan mock HTTP server lokal.

---

## 4. Pendekatan yang Dipertimbangkan

| Pendekatan | Ringkasan | Trade-off | Keputusan |
| :--- | :--- | :--- | :--- |
| **Pendekatan A (Dipilih)** | Satu paket terpadu dalam **3 milestone bertahap**: (M1) Backend + Persistence + Artwork Search (Steam default + SteamGridDB opsional); (M2) Quick Dock Sidebar + Halaman Library + Modal `Add Local Game`; (M3) Tab `Appearance` di `GameSettingsModal` + Gamepad Mode + `CHANGELOG.md`. | Menyentuh beberapa crate, tetapi data model, content-hashed media cache, dan komponen preview artwork dibangun sekali secara konsisten. | **Dipilih oleh user** |
| **Pendekatan B** | MVP cepat tanpa SteamGridDB dan tanpa edit artwork belakangan. | Lebih singkat, tetapi tidak fleksibel untuk game non-Steam maupun ganti wallpaper setelah ditambahkan. | Ditolak |
| **Pendekatan C** | Pecah jadi 2 proyek/spec terpisah (Library dulu, lalu `Add Local Game`). | Risiko per rilis lebih kecil, tetapi butuh dua siklus spec/plan/verifikasi. | Ditolak |

---

## 5. Rancangan Arsitektur Detail

### 5.1 Pembaruan Domain & Persistence (`crates/domain`, `crates/storage`)

1. **`InstallCard` & `InstallDetails` (`crates/domain/src/library.rs`):**
   - Tambahkan `pub is_local_game: bool` (default `false`) dan `pub has_custom_background: bool` (default `false`, agar reducer `MediaCacheUpdated` tahu tidak boleh menimpa override per-install).
   - `is_update_available("Local", _)` → `false`; `is_version_synced("Local")` → `false` (sama seperti `"Imported"`/`"Unknown"`, sehingga tidak pernah menampilkan badge/tombol Update dan selalu siap Launch).
2. **`CreateInstallRequest` & `ArtworkSource` (`crates/domain/src/library.rs`):**
   - `ArtworkSource`:
     - `ArtworkSource::LocalFile(String)`
     - `ArtworkSource::RemoteUrl(String)`
   - Tambahan field opsional di `CreateInstallRequest` (semua default kosong/`false` agar kompatibel dengan pemanggil existing):
     - `pub is_local_game: bool`
     - `pub display_name: Option<String>`
     - `pub custom_icon_source: Option<ArtworkSource>`
     - `pub custom_background_source: Option<ArtworkSource>`
3. **Artwork Search Models (`crates/domain/src/library.rs` atau `artwork.rs`):**
   - `ArtworkProviderKind`: `SteamStore`, `SteamGridDb`
   - `ArtworkSearchKind`: `Icon`, `Background`
   - `ArtworkCandidate { source, external_id, title, icon_url, background_url, thumbnail_url }`
   - `ArtworkImageOption { source, image_url, thumbnail_url, label }`
4. **Update Metadata/Artwork (`InstallSettingPatch` di `crates/domain/src/settings.rs`):**
   - Tambahkan:
     - `pub display_name: Option<String>`
     - `pub custom_icon: Option<Option<ArtworkSource>>` (`Some(Some(src))` = set/ganti, `Some(None)` = reset ke default)
     - `pub custom_background: Option<Option<ArtworkSource>>` (`Some(Some(src))` = set/ganti, `Some(None)` = reset ke default)
5. **Global Settings (`crates/domain/src/settings.rs` & `crates/storage/src/store.rs`):**
   - Tambahkan `pub steamgriddb_api_key: String` (`#[serde(default)]`) di `GlobalSettings`, `GlobalSettingsPatch` (`Option<String>`), dan `PersistedGlobalSettings`.
6. **Navigation (`crates/domain/src/navigation.rs` & `crates/app-state/src/navigation.rs`):**
   - `pub enum MainView { GameStage, Library }` pada `NavigationState` (default `GameStage`; pada bootstrap jika `installs.is_empty()`, set ke `MainView::Library`; jika install terakhir dihapus via `LibrarySynced`, juga beralih ke `MainView::Library`).
   - Tambah `ActivePopup::AddLocalGame`.
   - Tambah `GameSettingTab::Appearance` pada urutan **`[Launch, Compat, Shader, Manage, Appearance, Uninstall]`** (`GAME_SETTING_TABS: [GameSettingTab; 6]`).
7. **Persistence (`crates/storage/src/store.rs` — `PersistedInstall`):**
   - Tambahkan:
     - `#[serde(default)] pub is_local_game: bool`
     - `#[serde(default)] pub background_image_path: Option<String>` (menyimpan path file absolut `custom_background_<sha8>.webp` jika ada override)
   - `PersistedInstall::to_card` dan `to_details` meneruskan `is_local_game`, `background_image_path`, dan `has_custom_background = self.background_image_path.is_some()`.

---

### 5.2 Engine Artwork Search & Content-Hashed Caching (`crates/media-cache`)

Tambahkan `crates/media-cache/src/artwork_search.rs`:

1. **Steam Store Search (Default, Zero API Key):**
   - `GET https://store.steampowered.com/api/storesearch/?term={urlencoded}&l=english&cc=US` → ambil hingga 8 item teratas:
     - `icon_url`: `https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/{id}/header.jpg` (fallback `tiny_image`)
     - `background_url`: `https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/{id}/library_hero.jpg`
     - `thumbnail_url`: `item.tiny_image`
   - Pencarian gambar terpisah (`search_artwork_images`):
     - `Background`: tawarkan kandidat `library_hero.jpg`, `page_bg_raw.jpg`, `header.jpg` per hasil Steam yang cocok.
     - `Icon`: tawarkan `header.jpg`, `library_600x900_2x.jpg`, `tiny_image` per hasil Steam yang cocok.
2. **SteamGridDB API v2 (Opsional, aktif jika `steamgriddb_api_key` non-kosong):**
   - Header `Authorization: Bearer <key>` (dilarang dicetak di pesan error/log).
   - `GET https://www.steamgriddb.com/api/v2/search/autocomplete/{urlencoded}` (maks 6 hasil teratas).
   - Untuk `search_artwork_images`:
     - `Icon`: `GET /api/v2/icons/game/{id}` (dukung `png`/`webp`/`ico` + fallback `thumb`).
     - `Background`: `GET /api/v2/heroes/game/{id}`.
   - Jika SteamGridDB gagal/401/429, tetap kembalikan hasil Steam Store secara mulus tanpa memblokir user.
3. **Ingest, Normalisasi, & Cache Busting (`MediaCacheService`):**
   - **Content-hashed filename** agar cache GPU/LRU (`BackgroundStage`, `PosterCache`, GPUI `img(PathBuf)`) **selalu** ter-invalidate otomatis saat gambar diganti:
     - `install_custom_icon(http, install_id, source)` → decode via `image` (termasuk `.ico`), center-crop 1:1, resize maks `256x256` (`Lanczos3`), encode PNG, hitung 8 hex pertama SHA-256 → hapus `custom_icon_*.png` lama di `<media_root>/<install_id>/` → tulis atomik `<media_root>/<install_id>/custom_icon_<sha8>.png`.
     - `install_custom_background(http, install_id, source)` → jika `RemoteUrl` berakhiran `/library_hero.jpg` dan mengembalikan 404, otomatis coba fallback `/page_bg_raw.jpg` lalu `/header.jpg`; decode via `image`, jika lebar > `2560px` perkecil proporsional, encode WebP/PNG/JPEG, hitung 8 hex pertama SHA-256 → hapus `custom_background_*.*` lama → tulis atomik `<media_root>/<install_id>/custom_background_<sha8>.jpg` (atau `.png`).
   - `prune_stale_files`: lindungi file `custom_icon_*.png` dan `custom_background_*.*` yang aktif.
   - `remove_install_media_dir(install_id)`: hapus `<media_root>/<install_id>/` saat `Local Game` dihapus atau saat custom override di-reset ke `None`.
   - **Preview sementara untuk Modal:** Helper `fetch_preview_to_temp_cache(http, url)` (HTTPS only, maks 15 MiB, LRU cache di `<media_root>/_previews/<sha16>.<ext>`) agar GPUI `img(PathBuf)` dapat merender thumbnail & preview hasil pencarian dengan cepat di background.

---

### 5.3 Backend API & `backend-linux` (`crates/backend-api`, `crates/backend-linux`)

1. **Method baru di `LauncherBackend` (dengan default impl agar mock existing tidak pecah):**
   - `search_game_artwork(&self, query: &str) -> BackendFuture<Result<Vec<ArtworkCandidate>, BackendError>>`
   - `search_artwork_images(&self, query: &str, kind: ArtworkSearchKind) -> BackendFuture<Result<Vec<ArtworkImageOption>, BackendError>>`
   - `fetch_artwork_preview(&self, url: &str) -> BackendFuture<Result<String, BackendError>>` (mengembalikan path lokal cache preview untuk dirender GPUI `img(PathBuf)`)
2. **Alur `add_install_impl` untuk `req.is_local_game == true`:**
   - Validasi `req.executable_path` wajib non-kosong, file ada (`is_file()`), dan berekstensi `.exe` (case-insensitive).
   - `install_dir` otomatis diambil dari `exe_path.parent()` (tidak mewajibkan `req.install_dir` terisi).
   - `display_name`: pakai `req.display_name` (trimmed) bila non-kosong, fallback dari file stem `.exe` yang dirapikan.
   - `game_id` & `id`: `"local-<slug>"` (dijamin unik dengan suffix `-1`, `-2`, dst. bila bentrok).
   - `installed_version`: `"Local"`.
   - Prefix: selalu memakai `shared_prefix_path(&default_pfx_dir)` (konsisten dengan seluruh launcher).
   - Proses `custom_icon_source` & `custom_background_source` jika ada → simpan path hasil content-hashed ke `PersistedInstall.icon_path` & `PersistedInstall.background_image_path`.
   - Jangan jalankan `spawn_media_sync_task` atau download queue.
   - Set `selected_install_id = Some(id)`, simpan `config.json`, emit `LibrarySynced`, `CatalogSynced`, `InstallSelected`, `InstallSettingsUpdated`.
3. **Alur `update_install_setting_impl` untuk edit metadata/artwork & anti-orphan shader cache:**
   - Jika `patch.display_name` berubah (non-kosong):
     - Hitung `old_slug = shader_cache_slug(&inst.display_name, &inst.game_id, &inst.id)` dan `new_slug = shader_cache_slug(&new_name, &inst.game_id, &inst.id)`.
     - Jika `old_slug != new_slug`, game sedang `RunningState::Idle`, folder lama ada, dan folder baru belum ada → `fs::rename` direktori shader cache `<shared_prefix>/shadercache/<old_slug>` → `<new_slug>` agar tidak ada cache yatim!
   - Jika `patch.custom_icon` adalah `Some(Some(src))` → `install_custom_icon` dan simpan path baru; jika `Some(None)` → hapus file custom icon lama & set `icon_path` kembali ke `None` (untuk game katalog otomatis fallback ke ikon katalog bawaan).
   - Jika `patch.custom_background` adalah `Some(Some(src))` → `install_custom_background` dan simpan path baru; jika `Some(None)` → hapus file custom background lama & set `background_image_path = None` (fallback ke cache media katalog).
   - Emit `LibrarySynced`, `InstallSelected`/`InstallDetailsUpdated`, dan `InstallSettingsUpdated`.
4. **Guard `apply_cached_media_to_card` / `to_details` & `dispatcher.rs`:**
   - `apply_cached_media_to_card` & `to_details` hanya mengisi `background_image_path` dari `media_cache.read_cached(&game_id)` jika `background_image_path.is_none()`.
   - `dispatcher.rs` pada `BackendEvent::MediaCacheUpdated` hanya memperbarui `InstallCard` / `InstallDetails` yang `!card.has_custom_background`.
5. **Proteksi Uninstall `Local Game` (`remove_install_impl`):**
   - Jika `target.is_local_game == true`: **abaikan/tolak `opts.delete_game_files`** (tidak pernah menjalankan `remove_dir_all(target.install_path)`), dan hapus direktori media `<media_root>/<install_id>/` + shader cache miliknya bila diminta.

---

### 5.4 Rancangan UI Desktop & Gamepad Mode

1. **Renderer Ikon Absolut (`ui/src/lib.rs`):**
   - Di `render_game_icon_with_grayscale`: jika `Path::new(resolved).is_absolute()` → `img(PathBuf::from(resolved))`, selain itu → `img(resolved.to_string())`.
2. **Quick Dock Sidebar (`crates/home-stage/src/sidebar.rs` & `ui/src/home_stage/sidebar.rs`):**
   - Perbarui `build_sidebar_dock_entries` & unit test-nya agar hanya memproyeksikan `library.installs` (game terpasang + Local Game).
   - Layout Sidebar: tombol **`Library`** (grid, pinned di atas, highlight aktif saat `MainView::Library`) → daftar `installs` scrollable (draggable) → tombol **`+`** (`Add Local Game`, pinned di bawah).
   - Klik item game di Sidebar → `select_install` + `nav.main_view = MainView::GameStage`.
   - Saat bootstrap `installs.is_empty()` atau setelah install terakhir dihapus → otomatis set `nav.main_view = MainView::Library`.
3. **Halaman Library (`ui/src/library_view/mod.rs`):**
   - Ditampilkan di `RootShell` saat `nav.main_view == MainView::Library` (Sidebar kiri & Dynamic Island tetap tampil).
   - Header: judul `"Library"`, `TextInput` search real-time, filter pills (`All`, `Installed`, `Local`, `Catalog`), tombol `+ Add Local Game`.
   - Grid kartu game (16:10 / 16:9): wallpaper background (custom atau cached katalog, fallback gradient + ikon), ikon game, judul, badge status (`Installed`, `Local`, `Not Installed`). Klik kartu → langsung masuk `MainView::GameStage` pada game tersebut.
   - Menekan `Escape` di `MainView::Library` kembali ke `MainView::GameStage` jika ada game/katalog terpilih.
4. **Modal `Add Local Game` (`ui/src/popups/add_local_game/mod.rs`):**
   - **Step 1 — File `.exe`:** `PathInput` + tombol `Browse .exe` (`cx.prompt_for_paths`, validasi `.exe` pasca-pilihan). Memilih `.exe` otomatis mengisi judul awal dari nama file/folder bersih bila judul masih kosong dan memicu pencarian rekomendasi.
   - **Step 2 — Judul & Autocomplete:** `TextInput` judul (debounce `400ms`, min 2 karakter) memanggil `search_game_artwork(query)` → dropdown rekomendasi (thumbnail + nama + badge `Steam` / `SGDB`). Klik rekomendasi → mengisi judul + preview ikon & background. Tetap bebas ketik nama custom apa pun.
   - **Step 3 — Kustomisasi Ikon & Background Terpisah:** Dua kartu preview (**Icon** 1:1 & **Background** 16:9) masing-masing punya tombol:
     - `Search` → membuka sub-panel pencarian gambar (`search_artwork_images` dengan kotak kata kunci sendiri agar user bisa cari gambar terpisah untuk icon atau background!).
     - `Import File` → `cx.prompt_for_paths` pilih gambar lokal (`png`/`jpg`/`webp`/`ico`).
     - `Clear` → kosongkan pilihan.
   - **Footer:** `Cancel` & `Add Local Game`.
5. **Tab `Appearance` di `GameSettingsModal` & Settings SteamGridDB:**
   - Tab ke-5 `Appearance` (sebelum `Uninstall`) pada `GAME_SETTING_TABS` di `crates/game-settings-ctrl` dan `ui/src/popups/game_settings/` (Desktop): edit `Display Name`, `Icon` (`Search` / `Import` / `Reset`), `Background` (`Search` / `Import` / `Reset`).
   - Tab `Manage` & `Uninstall` untuk `is_local_game == true`: sembunyikan bagian CDN Verify/Repair & Optional Packs; di `Uninstall` sembunyikan toggle `Delete Game Files` dan tampilkan keterangan jelas bahwa menghapus Local Game hanya melepasnya dari launcher tanpa menghapus file game di disk.
   - `HomeOverlaysView`: sembunyikan tombol `Check Update` untuk `is_local_game == true`.
   - `IslandSettingsPanel` (Desktop Global Settings): tambahkan input teks `SteamGridDB API Key (Optional)` dengan tombol `Clear` dan keterangan bahwa jika kosong pencarian tetap memakai Steam Store.
6. **Gamepad Mode (`ui/src/gamepad_mode/`):**
   - `GamepadDetailTab` tetap 6 tab (`Overview`, `Launch`, `Compat`, `Shader`, `Manage`, `Uninstall`); seluruh `Local Game` otomatis muncul di carousel & detail view dengan ikon + background kustomnya, tanpa tombol `Check Update` / CDN repair.

---

## 6. Rencana Milestone (3 Milestone Bertahap)

- **Milestone 1 — Backend, Persistence, & Artwork Search Engine:**
  - `domain`, `storage`, `backend-api`, `media-cache` (`artwork_search.rs` + content-hashed custom icon/bg + preview cache + feature `"ico"`), `backend-linux` (`add_install_impl` `.exe`-only, `update_install_setting_impl` + rename shader cache dir, `remove_install_impl` proteksi disk Local Game, guard override `MediaCacheUpdated`), `app-state` (`MainView`, `dispatcher.rs`).
  - Offline mock HTTP tests & unit tests penuh.
- **Milestone 2 — Desktop UI (Quick Dock Sidebar, Halaman Library, Modal `Add Local Game`):**
  - Perbaikan `render_game_icon_with_grayscale` untuk path absolut.
  - Quick Dock Sidebar (`crates/home-stage/src/sidebar.rs` + `ui/src/home_stage/sidebar.rs`).
  - Halaman Library (`ui/src/library_view/`) + integrasi `RootShell` & `HomeOverlaysView`.
  - Modal `Add Local Game` (`ui/src/popups/add_local_game/`).
- **Milestone 3 — Tab `Appearance`, SteamGridDB Setting, Gamepad Mode, & `CHANGELOG.md`:**
  - Tab `Appearance` di `crates/game-settings-ctrl` & `ui/src/popups/game_settings/` + `SteamGridDB API Key` di `IslandSettingsPanel`.
  - Verifikasi & proteksi `Local Game` di `ui/src/gamepad_mode/` (`poster_cache`, `detail_morph`, `overview_tab`).
  - Perbarui `CHANGELOG.md` (*Keep a Changelog 1.1.0*, lolos `no-ai-slop`) + verifikasi penuh `cargo test --workspace` & `cargo clippy --workspace --all-targets -- -D warnings`.
