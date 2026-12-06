# Desain Plan — Paritas Appearance Mode Gamepad, Filter Sumber Artwork (Steam Store / SteamGridDB), & Panduan API Key HD di Settings

**Tanggal:** 2026-12-06  
**Proyek:** `dolphin-launcher` (`/home/budicuy/Dokumen/PROJEK/PROJEK/dolphin-launcher`)  
**Status:** Revisi pasca-Code Review — Menunggu Persetujuan User ke `writing-plan`

---

## 1. Ringkasan Kebutuhan & Keputusan Brainstorming

### Intent & Why
1. Memberikan paritas penuh fitur kustomisasi **Appearance** (Icon & Background per-game) pada **Detail Game Mode Gamepad** agar setara dengan halaman Desktop.
2. Menyediakan alur pencarian artwork yang bersih dengan **2 tombol filter sumber** (**`Steam Store`** default dan **`SteamGridDB`**) di Appearance (Desktop & Gamepad) serta Add Local Game, tanpa mengotori tampilan dengan banner panjang.
3. Saat user memilih filter **`SteamGridDB`** namun belum memiliki API key, tampilkan tombol **`Add SteamGridDB API Key`** yang mengarahkan langsung ke **Settings → General & UI → SteamGridDB API Key** (di Mode Desktop, popup ditutup — Opsi 2 user).
4. Di **Settings → General & UI → SteamGridDB API Key**, tampilkan panduan singkat cara mendapatkan API key HD beserta link klikable `https://www.steamgriddb.com/profile/preferences/api` yang **otomatis hilang** setelah API key diisi.
5. Memastikan API key SteamGridDB yang baru disimpan di Settings **langsung aktif tanpa restart launcher** (hot-reload backend + sinkronisasi live UI).

### Goals, Non-Goals, & Anti-Goals
- **Goals:**
  - Tambah tab `Appearance` pada Detail Game Mode Gamepad (`GamepadDetailTab::Appearance`) yang me-reuse `GameSettingsModal::render_appearance_tab()` dengan navigasi gamepad penuh (D-Pad + `A`/`B`).
  - Tambah 2 tombol filter sumber (`Steam Store` default / `SteamGridDB`) pada sub-panel pencarian gambar Icon & Background di `GameSettingsModal` (Appearance) dan `AddLocalGameModal`.
  - Redirect langsung dari tombol `Add SteamGridDB API Key` ke Settings → `General & UI` → `SteamGridDbApiKey` (baik Desktop maupun Gamepad; di Desktop popup ditutup).
  - Tampilkan panduan & link `https://www.steamgriddb.com/profile/preferences/api` hanya di Settings (bagian SteamGridDB API Key) saat API key masih kosong, dapat diklik mouse maupun diaktifkan via D-Pad + `A` di Mode Gamepad, dan otomatis hilang setelah API key disimpan.
  - Propagasi error eksplisit saat filter `SteamGridDB` aktif dan API key invalid (`401`/`403`) atau gagal jaringan/rate-limit (`429`), dengan tombol pintas ke Settings.
  - Terjamin hot-reload API key tanpa restart launcher.
- **Non-Goals:**
  - Tidak mengubah format `config.json` / `GlobalSettings` (field `steamgriddb_api_key` sudah tersedia).
  - Tidak menambahkan provider artwork ketiga atau ekstraksi icon dari file `.exe`.
  - Tidak mengubah dropdown *autocomplete judul* di `AddLocalGameModal` (tetap berjalan seperti sekarang).
- **Anti-Goals:**
  - Dilarang menaruh banner/panduan panjang SteamGridDB di tab Appearance atau modal Add Local Game.
  - Dilarang menduplikasi UI Appearance terpisah antara Desktop dan Mode Gamepad.
  - Dilarang memaksa restart launcher setelah menyimpan API key.

### Pendekatan Terpilih & Trade-off
- **Terpilih — Pendekatan A:** Reuse penuh `GameSettingsModal::render_appearance_tab()` di Mode Gamepad + navigasi gamepad penuh (`SettingsFocusTarget`) + 2 filter sumber (`Steam Store` / `SteamGridDB`) + redirect langsung ke Settings (Opsi 2: tutup popup Desktop) + panduan & link di Settings yang otomatis hilang saat API key terisi.
- **Trade-off:** Menutup popup Desktop saat redirect (Opsi 2) membuat alur `RootShell` sangat sederhana dan bebas risiko stale popup state, dengan konsekuensi draft popup Desktop yang belum disimpan perlu diisi ulang jika user baru membuat game baru.

### Keputusan User vs Usulan Agen
- **Keputusan User:** Paritas Appearance di Mode Gamepad; 2 tombol filter (`Steam Store` default / `SteamGridDB`); Appearance & Add Local Game tetap bersih; tombol `Add SteamGridDB API Key` menutup popup Desktop (Opsi 2) & mengarahkan ke Settings; pesan tata cara & link `https://www.steamgriddb.com/profile/preferences/api` hanya di Settings dan hilang setelah API key diisi; commit digabung di akhir bersama perubahan `dolphin-local-game` yang sudah ada di working tree.
- **Usulan Agen:** Dropdown autocomplete judul `AddLocalGameModal` tetap seperti eksisting; error 401/403 SteamGridDB ditampilkan eksplisit beserta tombol pintas ke Settings; link API di Settings juga dapat difokuskan via D-Pad + `A` di Mode Gamepad (muncul kondisional saat key kosong).

---

## 2. Ringkasan Arsitektur & Alur Data

```mermaid
flowchart TD
    A["Appearance Tab (Desktop / Gamepad)\n& AddLocalGameModal"] --> B{"Filter Sumber:\nSteam Store (default) | SteamGridDB"}
    B -- "Steam Store" --> C["backend.search_artwork_images_with_provider(\nquery, kind, Some(SteamStore))"]
    B -- "SteamGridDB" --> D{"session.global_settings\n.steamgriddb_api_key\nkosong?"}
    D -- "Tidak (ada key)" --> E["backend.search_artwork_images_with_provider(\nquery, kind, Some(SteamGridDb))"]
    E -- "Ok(options)" --> F["Grid Hasil SteamGridDB\n(langsung aktif tanpa restart)"]
    E -- "Err(401/403 / Network)" --> G["Pesan error singkat +\ntombol Edit di Settings"]
    D -- "Ya (kosong)" --> H["Tombol: Add SteamGridDB API Key"]
    H -- "Klik / Tombol A" --> I["NavigationEntity::request_open_steamgriddb_settings()\n(+ close_popup di Desktop)"]
    G -- "Klik / Tombol A" --> I
    I --> J["RootShell (single consumer shared GlobalHud)\n-> GlobalHud::open_settings_at_steamgriddb()\n(GamepadShell otomatis sinkron via observer GlobalHud)"]
    J --> M["SettingsPanel (General & UI)\nactive_zone = Content, focused_row = SteamGridDbApiKey\n+ Panduan & Link HD (jika key kosong)"]
    M -- "Save API Key" --> N["backend.save_global_settings()\n-> update inner.schema + config.json\n+ update session.global_settings\n-> panduan & link otomatis hilang"]
```

### Alur Paritas Appearance di Mode Gamepad
1. `GamepadDetailTab::ALL` bertambah dari 6 menjadi 7 tab: `Overview`, `Launch`, `Compatibility`, `Shader`, `Manage`, **`Appearance`**, `Uninstall`. Perpindahan tab di Detail Mode Gamepad menggunakan D-Pad Left/Right + `set_detail_tab()`.
2. `ui/src/gamepad_mode/mod.rs` (`GamepadShell`) memetakan `GamepadDetailTab::Appearance` → `Some(GameSettingTab::Appearance)` di `map_detail_tab_to_game_setting_tab()`.
3. `GameSettingsModal` (`embedded_mode = true`) merender `render_appearance_tab()` yang **identik** dengan Desktop, **ditambah `self.render_embedded_save_row(t, window, cx)`** saat `self.embedded_mode == true` agar user Mode Gamepad dapat menyimpan perubahan Icon/Background/Title.
4. `GameSettingsModal` menambahkan baris fokus 2D (`focus_rows_for_active_tab()`), `Hash` untuk `AppearanceSearchResult(usize)`, `record_focus_bounds`, `TwoStageEditState` untuk input text, `is_capturing_back()` / `dismiss_back_capture()` saat sub-panel search terbuka (tombol `B` menutup sub-panel search terlebih dahulu), serta `vec![SettingsFocusTarget::Save]` saat `self.embedded_mode == true`.

---

## 3. Peta File (Create / Modify / Test)

Semua file yang dimodifikasi dirancang dengan kepemilikan domain yang jelas:

| File | Aksi | Tanggung Jawab Tunggal |
|---|---|---|
| `crates/local-game/src/artwork_search.rs` | Modify | Tambah `search_artwork_images_by_provider()` dengan filter `Option<ArtworkProviderKind>` dan propagasi error eksplisit (`401`/`403` vs `429`/network) saat `Some(ArtworkProviderKind::SteamGridDb)`. |
| `crates/local-game/src/lib.rs` | Modify | Re-export `search_artwork_images_by_provider`. |
| `crates/local-game/tests/local_game.rs` | Test | Tambah unit/integration test untuk filter `SteamStore` saja, `SteamGridDb` saja, error 401/403 eksplisit, dan key kosong. |
| `crates/backend-api/src/lib.rs` | Modify | Tambah method default `search_artwork_images_with_provider(&self, query, kind, provider: Option<ArtworkProviderKind>)` pada trait `LauncherBackend`. |
| `crates/backend-linux/src/lib.rs` | Modify | Implementasi `search_artwork_images_with_provider()` membaca `inner.schema.lock().global.steamgriddb_api_key` live (tanpa restart) dan memanggil `search_artwork_images_by_provider`. |
| `crates/gamepad-ui-ctrl/src/lib.rs` | Modify + Test | Tambah varian `GamepadDetailTab::Appearance`, update `ALL: [Self; 7]`, `label()` -> `"APPEARANCE"`, dan update unit test tab cycle. |
| `ui/src/entities/navigation.rs` | Modify | Tambah flag/method `request_open_steamgriddb_settings()` & `take_open_steamgriddb_settings() -> bool` pada `NavigationEntity` untuk deep-link lintas-mode. |
| `ui/src/global_hud/settings_panel.rs` | Modify + Test | Tambah konstanta `STEAMGRIDDB_API_PREFS_URL`, varian `SettingsRow::SteamGridDbApiHelpLink` (kondisional pada `focus_rows()` saat `steamgriddb_api_key` kosong), helper `focus_steamgriddb_api_key()` (`active_category = General`, `active_zone = Content`, `focused_row = Some(SteamGridDbApiKey)`, `pending_scroll_to_focus = true`), render panduan singkat + link klikable (`xdg-open`) & dapat difokuskan via D-Pad+A, serta unit test show/hide otomatis saat Save/Clear API key. |
| `ui/src/global_hud/mod.rs` | Modify | Tambah `open_settings_at_steamgriddb(&mut self, cx)`: wajib memanggil `self.open_drawer(GlobalDrawer::Settings, cx)` terlebih dahulu (yang menjalankan `on_drawer_opened()`), lalu `self.settings_panel.update(cx, |p, cx| p.focus_steamgriddb_api_key(cx))`. |
| `ui/src/root_shell/mod.rs` | Modify | **Single consumer** `take_open_steamgriddb_settings()` pada observer `&navigation`: memanggil `self.global_hud.update(cx, |hud, cx| hud.open_settings_at_steamgriddb(cx))` (yang otomatis menyinkronkan `GamepadShell` melalui observer shared `&global_hud`). |
| `ui/src/gamepad_mode/mod.rs` | Modify + Test | Map `GamepadDetailTab::Appearance` -> `GameSettingTab::Appearance` pada `GamepadShell`. Hanya tangani `take_open_steamgriddb_settings()` jika `self.owns_local_hud == true` (untuk isolated test tanpa `RootShell`), agar tidak terjadi *race* double-consumer pada shared `GlobalHud`. |
| `ui/src/popups/game_settings/mod.rs` | Modify | *(Kelompok 1 task dengan `actions.rs` & `appearance_tab.rs`)* Tambah state `appearance_search_provider: ArtworkProviderKind` (default `SteamStore`, di-reset ke `SteamStore` di `sync_for_install()`), varian `SettingsFocusTarget` untuk tab `Appearance`, update `impl Hash for SettingsFocusTarget` untuk `AppearanceSearchResult(usize)`, serta `is_capturing_back()` & `dismiss_back_capture()` saat `appearance_search_kind.is_some()`. |
| `ui/src/popups/game_settings/actions.rs` | Modify | Implementasikan baris 2D di `focus_rows_for_active_tab()` (termasuk `vec![SettingsFocusTarget::Save]` saat `embedded_mode == true` dan `AppearanceSearchClose` selalu tersedia saat search terbuka), `activate_focused_target()`, `TwoStageEditState` untuk input text Appearance, serta `handle_embedded_navigate()`. |
| `ui/src/popups/game_settings/tabs/appearance_tab.rs` | Modify | Render `self.render_embedded_save_row(t, window, cx)` saat `self.embedded_mode == true`, `record_focus_bounds` untuk elemen interaktif, 2 tombol filter (`Steam Store` / `SteamGridDB`) dengan kontrak transisi eksplisit, tombol `Add SteamGridDB API Key` (atau error invalid key + tombol `Open Settings`), dan panggil `search_artwork_images_with_provider()`. |
| `ui/src/popups/add_local_game/mod.rs` | Modify | Tambah state `image_search_provider: ArtworkProviderKind` (default `SteamStore`) & `image_search_error: Option<String>` (keduanya di-reset di `reset()`), ganti `.unwrap_or_default()` di `run_image_search()` menjadi `match` (+ `cx.background_executor().spawn`), render 2 tombol filter (`Steam Store` / `SteamGridDB`), tombol `Add SteamGridDB API Key` (tutup popup + redirect ke Settings), pesan error + tombol `Open Settings`, dan panggil `search_artwork_images_with_provider()`. |

---

## 4. Kontrak Interface & Skema Data

### 4.1 `dolphin-local-game` (`crates/local-game/src/artwork_search.rs`)
```rust
pub async fn search_artwork_images_by_provider(
    http: &reqwest::Client,
    query: &str,
    kind: ArtworkSearchKind,
    provider: Option<ArtworkProviderKind>,
    steamgriddb_api_key: Option<&str>,
    endpoints: &ArtworkSearchEndpoints,
) -> Result<Vec<ArtworkImageOption>, BackendError>
```
- `provider == None`: perilaku lama (Steam Store + opsional SteamGridDB degrade-graceful) — mempertahankan kompatibilitas penuh `search_artwork_images()`.
- `provider == Some(ArtworkProviderKind::SteamStore)`: hanya memanggil Steam Store (`storesearch` + `appdetails` untuk Background). Tidak menyentuh SteamGridDB.
- `provider == Some(ArtworkProviderKind::SteamGridDb)`:
  - Jika `normalized_api_key(steamgriddb_api_key)` adalah `None` → `Err(BackendError::Validation("SteamGridDB API key is required.".into()))`.
  - Memanggil `fetch_sgdb_autocomplete_strict()` & `fetch_sgdb_media_strict()` yang mengembalikan:
    - HTTP `401` / `403` → `Err(BackendError::Validation("SteamGridDB API key is invalid or unauthorized. Please check your key in Settings.".into()))`
    - HTTP `429` → `Err(BackendError::Network("SteamGridDB rate limit reached. Please try again shortly.".into()))`
    - Error jaringan / HTTP non-2xx lain → `Err(BackendError::Network(...))`
    - Tidak pernah menyertakan nilai API key di pesan error.

### 4.2 `LauncherBackend` (`crates/backend-api/src/lib.rs`)
```rust
fn search_artwork_images_with_provider(
    &self,
    query: &str,
    kind: ArtworkSearchKind,
    provider: Option<ArtworkProviderKind>,
) -> BackendFuture<Result<Vec<ArtworkImageOption>, BackendError>> {
    let _ = provider;
    self.search_artwork_images(query, kind)
}
```
- `LinuxBackend` (`crates/backend-linux/src/lib.rs`) meng-override method ini dengan membaca `guard.global.steamgriddb_api_key` secara live dari `inner.schema` di setiap panggilan (menjamin hot-reload tanpa restart).

### 4.3 `GamepadDetailTab` (`crates/gamepad-ui-ctrl/src/lib.rs`)
```rust
pub enum GamepadDetailTab {
    #[default]
    Overview,
    Launch,
    Compatibility,
    Shader,
    Manage,
    Appearance,
    Uninstall,
}
```
- `GamepadDetailTab::ALL: [Self; 7]` dengan urutan: `Overview`, `Launch`, `Compatibility`, `Shader`, `Manage`, `Appearance`, `Uninstall` (identik dengan urutan `GameSettingTab` di Desktop).

### 4.4 Deep-link Settings (`ui/src/entities/navigation.rs` & `ui/src/global_hud/settings_panel.rs`)
```rust
// ui/src/entities/navigation.rs
pub struct NavigationEntity {
    pub state: NavigationState, // via Deref / DerefMut tetap 100% kompatibel
    pending_open_steamgriddb_settings: bool,
}
impl NavigationEntity {
    pub fn request_open_steamgriddb_settings(&mut self);
    pub fn take_open_steamgriddb_settings(&mut self) -> bool;
}

// ui/src/global_hud/settings_panel.rs
pub const STEAMGRIDDB_API_PREFS_URL: &str = "https://www.steamgriddb.com/profile/preferences/api";

pub enum SettingsRow {
    // ... existing variants ...
    SteamGridDbApiKey,
    SteamGridDbApiHelpLink, // kondisional: hanya ada saat steamgriddb_api_key.trim().is_empty()
}

impl SettingsPanel {
    /// Sets `active_category = General`, `active_zone = Content`,
    /// `focused_row = Some(SettingsRow::SteamGridDbApiKey)`, and `pending_scroll_to_focus = true`.
    /// Must be called AFTER `GlobalHud::open_drawer(GlobalDrawer::Settings, cx)` so
    /// `on_drawer_opened()` does not overwrite `active_zone` / `focused_row`.
    pub fn focus_steamgriddb_api_key(&mut self, cx: &mut Context<Self>);
}
```

### 4.5 Fokus Gamepad 2D Tab Appearance & Kontrak Transisi Filter (`ui/src/popups/game_settings/` & `add_local_game/`)
```rust
pub enum SettingsFocusTarget {
    // ... existing variants ...
    AppearanceDisplayName,
    AppearanceIconSearch,
    AppearanceIconImport,
    AppearanceIconClear,
    AppearanceBgSearch,
    AppearanceBgImport,
    AppearanceBgClear,
    AppearanceSearchProviderSteam,
    AppearanceSearchProviderSgdb,
    AppearanceSearchQuery,
    AppearanceSearchSubmit,
    AppearanceSearchClose,
    AppearanceAddSgdbKey,
    AppearanceSearchResult(usize), // ikut di-hash pada impl Hash for SettingsFocusTarget
}
```
- **Baris 2D pada `focus_rows_for_active_tab()` (`GameSettingTab::Appearance`):**
  1. `[AppearanceDisplayName]`
  2. `[AppearanceIconSearch, AppearanceIconImport, AppearanceIconClear]`
  3. `[AppearanceBgSearch, AppearanceBgImport, AppearanceBgClear]`
  4. Jika `appearance_search_kind.is_some()`:
     - `[AppearanceSearchProviderSteam, AppearanceSearchProviderSgdb, AppearanceSearchClose]` *(tombol `Close` selalu tersedia di kedua kondisi)*
     - Jika `appearance_search_provider == SteamGridDb` && API key kosong: `[AppearanceAddSgdbKey]`
     - Selain itu: `[AppearanceSearchQuery, AppearanceSearchSubmit]`, ditambah baris grid hasil (`AppearanceSearchResult(0..N)` dalam kelompok per baris) atau `[AppearanceAddSgdbKey]` bila sedang menampilkan error API key invalid.
  5. Jika `self.embedded_mode == true`: `[SettingsFocusTarget::Save]` (sejajar dengan tab `Launch` & `Compat`).
- **`is_capturing_back()` & `dismiss_back_capture()`:** Jika `self.active_tab == GameSettingTab::Appearance && self.appearance_search_kind.is_some()`, tombol `B` menutup sub-panel search terlebih dahulu (`appearance_search_kind = None`, clear results/error) sebelum mengizinkan `B` keluar dari Detail View.
- **Kontrak Transisi Filter Sumber (`Steam Store` ↔ `SteamGridDB`) di `appearance_tab.rs` dan `add_local_game/mod.rs`:**
  1. Default awal & setelah `GameSettingsModal::sync_for_install()` / `AddLocalGameModal::reset()`: `ArtworkProviderKind::SteamStore`, `image_search_error = None`.
  2. Berpindah ke `SteamGridDB` saat `steamgriddb_api_key.trim().is_empty()`: langsung mengosongkan hasil & error lama, membatalkan request in-flight (bump generation counter), dan **tidak menembak network** (langsung menampilkan tombol `Add SteamGridDB API Key`).
  3. Berpindah ke `Steam Store`, atau ke `SteamGridDB` saat API key tersedia: jika query tidak kosong, langsung memicu pencarian ulang otomatis (*auto-search*) ke provider terpilih.

---

## 5. Penanganan Error, Edge Case, & Keamanan

1. **API Key Kosong vs Baru Disimpan (Hot-Reload):**
   - UI membaca `self.session.read(cx).global_settings.steamgriddb_api_key.trim().is_empty()` secara reaktif.
   - Saat user menekan **Save** di `SettingsPanel::save_steamgriddb_api_key()`, `session.global_settings.steamgriddb_api_key` langsung diperbarui di UI DAN `inner.schema.global.steamgriddb_api_key` diperbarui di backend → panduan & link di Settings langsung hilang, dan pencarian `SteamGridDB` langsung bekerja tanpa restart.
2. **API Key Invalid (`401`/`403`) atau Rate-Limit (`429`):**
   - Saat filter `SteamGridDB` dipilih, error ditampilkan jelas di sub-panel search beserta tombol **`Open Settings`** (memanggil `request_open_steamgriddb_settings()`) agar user bisa langsung memperbaiki key.
   - Nilai API key tidak pernah dicatat di pesan error, toast, maupun log.
3. **Mode Desktop vs Mode Gamepad saat Redirect (Single Consumer `RootShell`):**
   - Di Mode Desktop (`embedded_mode == false` di `GameSettingsModal`, atau di `AddLocalGameModal`): klik `Add SteamGridDB API Key` memanggil `nav.close_popup()` + `nav.request_open_steamgriddb_settings()`.
   - Di Mode Gamepad (`embedded_mode == true` di `GameSettingsModal`): klik / tekan `A` pada `Add SteamGridDB API Key` memanggil `nav.request_open_steamgriddb_settings()` (tanpa menutup Detail View di belakangnya).
   - **`RootShell`** adalah satu-satunya consumer `take_open_steamgriddb_settings()` dan memanggil `self.global_hud.update(cx, |hud, cx| hud.open_settings_at_steamgriddb(cx))`. Karena `GamepadShell` berbagi instance `GlobalHud` yang sama dan meng-observe `&global_hud` (`sync_controller_from_global_hud()`), Mode Gamepad otomatis berpindah ke `GamepadSurface::SettingsDrawer` sambil menjaga `return_surface == Detail`; saat user menutup Settings (`B`), user otomatis kembali ke tab Appearance game yang sama. (`GamepadShell` hanya mengonsumsi flag ini jika `self.owns_local_hud == true` untuk isolated test).
4. **Keamanan URL Eksternal:**
   - `STEAMGRIDDB_API_PREFS_URL` adalah konstanta hardcoded `https://www.steamgriddb.com/profile/preferences/api` yang dibuka via `std::process::Command::new("xdg-open").arg(STEAMGRIDDB_API_PREFS_URL).spawn()` (konsisten dengan `GITHUB_REPO_URL` di `ui/src/global_hud/mod.rs:478`).
5. **Sinkronisasi Fokus Gamepad saat `SteamGridDbApiHelpLink` Hilang:**
   - Saat user menyimpan API key dan `SteamGridDbApiHelpLink` menghilang dari `focus_rows()`, `SettingsPanel` menjaga `focused_row` tetap valid (fallback ke `SettingsRow::SteamGridDbApiKey`), mencegah out-of-bounds atau fokus hilang.

---

## 6. Strategi Pengujian

1. **`crates/local-game` (`cargo test -p dolphin-local-game`):**
   - Test `search_artwork_images_by_provider` dengan `Some(SteamStore)` tidak memanggil endpoint SteamGridDB.
   - Test `search_artwork_images_by_provider` dengan `Some(SteamGridDb)` + key valid hanya mengembalikan hasil SteamGridDB.
   - Test `search_artwork_images_by_provider` dengan `Some(SteamGridDb)` + key kosong / HTTP 401 mengembalikan `BackendError::Validation` tanpa membocorkan key.
2. **`crates/gamepad-ui-ctrl` (`cargo test -p dolphin-gamepad-ui-ctrl`):**
   - Test `GamepadDetailTab::ALL` berisi 7 tab termasuk `Appearance` dengan label `"APPEARANCE"`, serta perpindahan tab via D-Pad Left/Right & `set_detail_tab()` melewati `Manage → Appearance → Uninstall`.
3. **`ui` (`cargo test -p dolphin-ui`):**
   - Unit test `SettingsPanel`: saat `steamgriddb_api_key` kosong, `focus_rows()` (kategori `General`) menyertakan `SettingsRow::SteamGridDbApiHelpLink`; setelah `save_steamgriddb_api_key(false)` dengan key non-kosong, `SteamGridDbApiHelpLink` hilang otomatis; setelah `save_steamgriddb_api_key(true)` (Clear), muncul kembali; `focus_steamgriddb_api_key()` mengarahkan kategori ke `General`, `active_zone = Content`, dan fokus ke `SteamGridDbApiKey`.
   - Unit test `GameSettingsModal`: `focus_rows_for_active_tab()` pada `GameSettingTab::Appearance` menyertakan `SettingsFocusTarget::Save` saat `embedded_mode == true`, menyertakan `AppearanceSearchClose` & `AppearanceAddSgdbKey` saat search `SteamGridDb` tanpa key, serta `is_capturing_back()` / `dismiss_back_capture()` menutup sub-panel search.
   - Unit test `NavigationEntity`: `request_open_steamgriddb_settings()` + `take_open_steamgriddb_settings()` bersifat one-shot (`true` lalu `false`).
4. **Verifikasi Workspace Penuh:**
   - `cargo test --workspace` & `cargo clippy --workspace --all-targets -- -D warnings`.

---

## 7. Risiko & Batasan Teknis

- **Batasan `ui/src/entities/navigation.rs`:** Saat ini `NavigationEntity(pub NavigationState)` adalah tuple struct; mengubahnya menjadi named struct dengan field `inner` (atau menyimpan flag di `NavigationEntity` dengan tetap menyediakan `Deref`/`DerefMut` ke `NavigationState`) harus dicek apakah ada kode luar yang memanggil `nav.0` langsung (jika ada, ganti dengan `&*nav` atau method helper agar 0 regresi).
- **Working Tree Kotor yang Disengaja:** 3 file `crates/local-game/` sudah memiliki perubahan perbaikan Steam Store HD artwork (belum di-commit atas permintaan user agar digabung di akhir). Saat masuk tahap `swarm-executor`, `.worktree/` harus berangkat dari state yang menyertakan perubahan tersebut (atau perubahan `crates/local-game/` dibawa masuk ke `.worktree` secara bersih sebelum merge akhir).
