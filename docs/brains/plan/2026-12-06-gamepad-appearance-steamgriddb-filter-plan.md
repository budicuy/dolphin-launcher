# Paritas Appearance Mode Gamepad, Filter Sumber Artwork, & Panduan SteamGridDB API Key — Writing Plan

> **Untuk eksekutor:** Jalankan rencana ini menggunakan skill `swarm-executor` (Worker Neon Low, Verifier Neon High, terisolasi di `.worktree/gamepad-appearance-steamgriddb-filter`). Jangan commit ke branch `main`/`master`. Seluruh perintah `cargo` pada host Linux ini wajib menyertakan `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld"`.

**Tujuan:** Menghadirkan paritas tab **Appearance** di Detail Game Mode Gamepad, menambahkan 2 tombol filter sumber gambar (**Steam Store** default / **SteamGridDB**) di Appearance & Add Local Game, serta menampilkan panduan & link klikable SteamGridDB API Key hanya di Pengaturan (hilang otomatis saat key diisi, langsung aktif tanpa restart).  
**Arsitektur:** Menambah filter provider + propagasi error ketat SteamGridDB di `dolphin-local-game` & `LauncherBackend`, menambah `GamepadDetailTab::Appearance`, me-reuse `GameSettingsModal::render_appearance_tab()` lengkap dengan `render_embedded_save_row()` & fokus gamepad 2D, dan menyalurkan deep-link Settings via `NavigationEntity` dengan `RootShell` sebagai single consumer shared `GlobalHud`.  
**Tech Stack:** Rust workspace (`dolphin-local-game`, `dolphin-backend-api`, `dolphin-backend-linux`, `dolphin-gamepad-ui-ctrl`, `dolphin-ui` / GPUI), `cargo test`, `cargo clippy`.  
**Referensi Desain:** [2026-12-06-gamepad-appearance-steamgriddb-filter-design.md](file:///home/budicuy/Dokumen/PROJEK/PROJEK/dolphin-launcher/docs/brains/design/2026-12-06-gamepad-appearance-steamgriddb-filter-design.md)

---

## Batasan Global
- URL rekomendasi API key hardcoded: `STEAMGRIDDB_API_PREFS_URL = "https://www.steamgriddb.com/profile/preferences/api"`, dibuka via `std::process::Command::new("xdg-open").arg(STEAMGRIDDB_API_PREFS_URL).spawn()`.
- **Appearance & Add Local Game tetap bersih:** dilarang menampilkan banner/teks tata cara panjang SteamGridDB di Appearance atau Add Local Game; panduan & link hanya tampil di **Settings → General & UI → SteamGridDB API Key** saat API key masih kosong, dan otomatis hilang begitu API key disimpan.
- **Opsi 2 (Redirect Desktop):** saat user mengklik `Add SteamGridDB API Key` dari `AddLocalGameModal` atau `GameSettingsModal` (`embedded_mode == false`), popup Desktop ditutup (`nav.close_popup()`) lalu membuka Settings pada `General & UI → SteamGridDbApiKey`. Di Mode Gamepad (`embedded_mode == true`), Detail View tetap terbuka di belakang overlay Settings.
- **Single-Consumer Deep-Link:** `RootShell` adalah satu-satunya consumer `take_open_steamgriddb_settings()` untuk shared `GlobalHud`; `GamepadShell` hanya mengonsumsinya jika `self.owns_local_hud == true` (untuk isolated test).
- **Keamanan API Key:** nilai `steamgriddb_api_key` tidak pernah muncul di pesan error, toast, atau log; hot-reload membaca live dari `inner.schema` dan `session.global_settings` tanpa restart.
- **Kompatibilitas Mundur:** jangan ubah skema `config.json`, jangan ubah dropdown autocomplete judul di `AddLocalGameModal`, dan pertahankan `search_artwork_images()` + default impl `search_artwork_images_with_provider()`.
- **Working Tree Eksisting:** 3 file perbaikan Steam Store HD artwork di `crates/local-game/` sudah ada di working tree dan akan digabung dalam worktree & commit akhir.

## Fokus Verifikasi
1. **Mode Gamepad Appearance Save & Navigasi 2D:** `GameSettingsModal` dengan `embedded_mode == true` pada tab `Appearance` merender `render_embedded_save_row()`, menyertakan `SettingsFocusTarget::Save` di `focus_rows_for_active_tab()`, dan tombol `B` menutup sub-panel search terlebih dahulu (`is_capturing_back()` / `dismiss_back_capture()`).
2. **Isolasi Filter Provider & Error 401/403:** Memilih `SteamStore` tidak menembak endpoint SteamGridDB; memilih `SteamGridDb` tanpa key tidak menembak network di UI dan mengembalikan `Validation` di backend; memilih `SteamGridDb` dengan HTTP 401/403 menampilkan error eksplisit + tombol pintas `Open Settings` tanpa membocorkan nilai key.
3. **Panduan & Link di Settings Hilang Otomatis:** `SettingsRow::SteamGridDbApiHelpLink` muncul di `SettingsPanel::focus_rows()` saat `steamgriddb_api_key` kosong, hilang otomatis segera setelah `save_steamgriddb_api_key(false)` dengan key non-kosong (fokus aman tidak out-of-bounds), dan muncul kembali saat `save_steamgriddb_api_key(true)` (Clear).
4. **Urutan Deep-Link `open_settings_at_steamgriddb()`:** Memanggil `open_drawer(GlobalDrawer::Settings, cx)` sebelum `focus_steamgriddb_api_key(cx)` sehingga `active_category == General`, `active_zone == Content`, `focused_row == Some(SettingsRow::SteamGridDbApiKey)`, dan `pending_scroll_to_focus == true`.
5. **Single-Consumer Shared `GlobalHud`:** Tidak ada race condition double-consumer antara `RootShell` dan `GamepadShell`; perpindahan tab Detail Mode Gamepad mencakup 7 tab (`Manage → Appearance → Uninstall`).

## Peta Gelombang (Wave)
- **Wave 1 (Paralel — 3 Task Independen):**
  - **Task 1:** Backend & Local-Game Provider Filter (`crates/local-game/*`, `crates/backend-api/src/lib.rs`, `crates/backend-linux/src/lib.rs`)
  - **Task 2:** `GamepadDetailTab::Appearance` (`crates/gamepad-ui-ctrl/src/lib.rs`)
  - **Task 3:** Deep-Link `NavigationEntity` + Panduan & Link HD di `SettingsPanel` & `GlobalHud` (`ui/src/entities/navigation.rs`, `ui/src/global_hud/settings_panel.rs`, `ui/src/global_hud/mod.rs`)
- **Wave 2 (Paralel — Setelah Wave 1 Selesai):**
  - **Task 4:** Paritas Tab `Appearance` Mode Gamepad + Filter Sumber di `GameSettingsModal` (`ui/src/popups/game_settings/{mod.rs,actions.rs,tabs/appearance_tab.rs}`)
  - **Task 5:** Filter Sumber + Error Handling + Redirect Settings di `AddLocalGameModal` (`ui/src/popups/add_local_game/mod.rs`)
- **Wave 3 (Setelah Wave 2 Selesai):**
  - **Task 6:** Wiring Single-Consumer `RootShell` & Mapping `GamepadShell` (`ui/src/root_shell/mod.rs`, `ui/src/gamepad_mode/mod.rs`) + Verifikasi Workspace Penuh

---

### Task 1: Provider Filter & Error Eksplisit SteamGridDB di `local-game` & Backend (Wave 1)

**Files (Kepemilikan Eksklusif):**
- Modify: `crates/local-game/src/artwork_search.rs`
- Modify: `crates/local-game/src/lib.rs`
- Test: `crates/local-game/tests/local_game.rs`
- Modify: `crates/backend-api/src/lib.rs`
- Modify: `crates/backend-linux/src/lib.rs`

**Kontrak Interface:**
- Mengonsumsi: `dolphin_domain::{ArtworkImageOption, ArtworkProviderKind, ArtworkSearchKind, BackendError}`
- Menghasilkan:
  - `dolphin_local_game::search_artwork_images_by_provider(http: &reqwest::Client, query: &str, kind: ArtworkSearchKind, provider: Option<ArtworkProviderKind>, steamgriddb_api_key: Option<&str>, endpoints: &ArtworkSearchEndpoints) -> Result<Vec<ArtworkImageOption>, BackendError>`
  - `LauncherBackend::search_artwork_images_with_provider(&self, query: &str, kind: ArtworkSearchKind, provider: Option<ArtworkProviderKind>) -> BackendFuture<Result<Vec<ArtworkImageOption>, BackendError>>` (default impl memanggil `self.search_artwork_images(query, kind)`).
  - Implementasi `LinuxBackend::search_artwork_images_with_provider()` membaca `guard.global.steamgriddb_api_key` live dari `inner.schema` dan memanggil `search_artwork_images_by_provider`.

**Langkah Implementasi (TDD):**
- [ ] **Langkah 1 (RED):** Di `crates/local-game/tests/local_game.rs`, tambahkan tes `test_search_artwork_images_by_provider_filters_and_reports_sgdb_errors` yang memverifikasi:
  1. `provider = Some(ArtworkProviderKind::SteamStore)` hanya mengembalikan opsi `SteamStore` (tidak memanggil SteamGridDB meski API key ada).
  2. `provider = Some(ArtworkProviderKind::SteamGridDb)` + key valid hanya mengembalikan opsi `SteamGridDb`.
  3. `provider = Some(ArtworkProviderKind::SteamGridDb)` + key `None` / kosong mengembalikan `Err(BackendError::Validation(_))`.
  4. `provider = Some(ArtworkProviderKind::SteamGridDb)` + mock HTTP `401` mengembalikan `Err(BackendError::Validation(msg))` dengan `msg` tidak mengandung string secret key; mock HTTP `429` mengembalikan `Err(BackendError::Network(_))`.
- [ ] **Langkah 2 (Verifikasi RED):** Jalankan `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test -p dolphin-local-game test_search_artwork_images_by_provider` → Expected: FAIL (fungsi belum ada).
- [ ] **Langkah 3 (GREEN):**
  - Di `crates/local-game/src/artwork_search.rs`, implementasikan `search_artwork_images_by_provider()` (dan buat `search_artwork_images()` mendelegasikan ke `search_artwork_images_by_provider(..., None, ...)`). Tambahkan helper `fetch_sgdb_autocomplete_strict()` & `fetch_sgdb_media_strict()` yang mengembalikan `BackendError::Validation` pada HTTP 401/403 dan `BackendError::Network` pada HTTP 429 / error jaringan tanpa pernah menyertakan API key di pesan error.
  - Re-export `search_artwork_images_by_provider` di `crates/local-game/src/lib.rs`.
  - Tambahkan method default `search_artwork_images_with_provider()` di `crates/backend-api/src/lib.rs` dan override di `crates/backend-linux/src/lib.rs`.
- [ ] **Langkah 4 (Verifikasi GREEN):** Jalankan `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test -p dolphin-local-game -p dolphin-backend-api -p dolphin-backend-linux` → Expected: PASS (0 gagal).

**Kriteria Selesai:**
- Semua tes `dolphin-local-game`, `dolphin-backend-api`, dan `dolphin-backend-linux` lulus.
- `search_artwork_images()` tetap 100% backward-compatible.
- Pesan error 401/403 & 429 SteamGridDB jelas dan tidak pernah membocorkan nilai API key.

---

### Task 2: Tambah Varian `GamepadDetailTab::Appearance` (Wave 1)

**Files (Kepemilikan Eksklusif):**
- Modify & Test: `crates/gamepad-ui-ctrl/src/lib.rs`

**Kontrak Interface:**
- Mengonsumsi: enum `GamepadDetailTab` eksisting
- Menghasilkan:
  - `GamepadDetailTab::Appearance`
  - `GamepadDetailTab::ALL: [Self; 7]` dengan urutan `[Overview, Launch, Compatibility, Shader, Manage, Appearance, Uninstall]`
  - `GamepadDetailTab::Appearance.label() == "APPEARANCE"`

**Langkah Implementasi (TDD):**
- [ ] **Langkah 1 (RED):** Di unit test `crates/gamepad-ui-ctrl/src/lib.rs`, tambahkan assertion bahwa `GamepadDetailTab::ALL` berjumlah 7, berisi `GamepadDetailTab::Appearance` di antara `Manage` dan `Uninstall`, `label() == "APPEARANCE"`, serta perpindahan tab lewat `set_detail_tab()` dan navigasi D-Pad Left/Right melewati `Manage → Appearance → Uninstall`.
- [ ] **Langkah 2 (Verifikasi RED):** Jalankan `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test -p dolphin-gamepad-ui-ctrl` → Expected: FAIL (varian `Appearance` belum ada).
- [ ] **Langkah 3 (GREEN):** Tambahkan `Appearance` pada `GamepadDetailTab`, perbarui `ALL: [Self; 7]` dan `label()`, serta perbarui match/indeks tab terkait di `crates/gamepad-ui-ctrl/src/lib.rs`.
- [ ] **Langkah 4 (Verifikasi GREEN):** Jalankan `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test -p dolphin-gamepad-ui-ctrl` → Expected: PASS (0 gagal).

**Kriteria Selesai:**
- Seluruh unit test `dolphin-gamepad-ui-ctrl` lulus tanpa warning.

---

### Task 3: Deep-Link `NavigationEntity` + Panduan & Link HD di `SettingsPanel` & `GlobalHud` (Wave 1)

**Files (Kepemilikan Eksklusif):**
- Modify: `ui/src/entities/navigation.rs`
- Modify & Test: `ui/src/global_hud/settings_panel.rs`
- Modify: `ui/src/global_hud/mod.rs`

**Kontrak Interface:**
- Mengonsumsi: `SessionEntity`, `GlobalDrawer::Settings`, `SettingsCategory::General`, `SettingsRow::SteamGridDbApiKey`
- Menghasilkan:
  - `NavigationEntity::request_open_steamgriddb_settings(&mut self)` dan `NavigationEntity::take_open_steamgriddb_settings(&mut self) -> bool` (one-shot; mempertahankan `Deref`/`DerefMut<Target = NavigationState>`).
  - `pub const STEAMGRIDDB_API_PREFS_URL: &str = "https://www.steamgriddb.com/profile/preferences/api";` di `settings_panel.rs`.
  - `SettingsRow::SteamGridDbApiHelpLink` (kondisional pada `focus_rows()` & render hanya ketika `session.global_settings.steamgriddb_api_key.trim().is_empty()`).
  - `SettingsPanel::focus_steamgriddb_api_key(&mut self, cx: &mut Context<Self>)` menyetel `active_category = General`, `active_zone = Content`, `focused_row = Some(SettingsRow::SteamGridDbApiKey)`, `pending_scroll_to_focus = true`.
  - `GlobalHud::open_settings_at_steamgriddb(&mut self, cx: &mut Context<Self>)` memanggil `self.open_drawer(GlobalDrawer::Settings, cx)` terlebih dahulu, lalu `self.settings_panel.update(cx, |p, cx| p.focus_steamgriddb_api_key(cx))`.

**Langkah Implementasi (TDD):**
- [ ] **Langkah 1 (RED):** Tambahkan unit test:
  - Di `ui/src/entities/navigation.rs` (atau modul test `settings_panel.rs`): `navigation_steamgriddb_deeplink_is_one_shot` (set `request_open_steamgriddb_settings()`, `take` pertama `true`, `take` kedua `false`).
  - Di `ui/src/global_hud/settings_panel.rs`: `steamgriddb_help_link_hides_when_key_saved_and_focus_helper_targets_key_row` yang memverifikasi: (a) saat key kosong, `focus_rows()` menyertakan `SettingsRow::SteamGridDbApiHelpLink`; (b) setelah `save_steamgriddb_api_key(false)` dengan key non-kosong, `SteamGridDbApiHelpLink` hilang dari `focus_rows()` dan `focused_row` tetap valid (tidak tertinggal di `SteamGridDbApiHelpLink`); (c) setelah `save_steamgriddb_api_key(true)` (Clear), `SteamGridDbApiHelpLink` muncul kembali; (d) `focus_steamgriddb_api_key()` menyetel `active_category == General`, `active_zone == Content`, dan `focused_row == Some(SettingsRow::SteamGridDbApiKey)`.
- [ ] **Langkah 2 (Verifikasi RED):** Jalankan `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test -p dolphin-ui steamgriddb` → Expected: FAIL.
- [ ] **Langkah 3 (GREEN):**
  - Perbarui `NavigationEntity` di `ui/src/entities/navigation.rs` dengan field `pending_open_steamgriddb_settings: bool` dan kedua method-nya.
  - Di `ui/src/global_hud/settings_panel.rs`: tambahkan `STEAMGRIDDB_API_PREFS_URL`, `SettingsRow::SteamGridDbApiHelpLink`, `focus_steamgriddb_api_key()`, handler aktivasi D-Pad+A & klik mouse (`xdg-open STEAMGRIDDB_API_PREFS_URL`), render blok panduan singkat tata cara mendapatkan API key HD + link klikable di bawah `SteamGridDbApiKey` (hanya ketika `steamgriddb_api_key.trim().is_empty()`), serta guard clamp/fallback `focused_row` ketika `save_steamgriddb_api_key()` menyembunyikan baris help link.
  - Di `ui/src/global_hud/mod.rs`: tambahkan `open_settings_at_steamgriddb(&mut self, cx)` yang memanggil `self.open_drawer(GlobalDrawer::Settings, cx)` terlebih dahulu sebelum `focus_steamgriddb_api_key(cx)`.
- [ ] **Langkah 4 (Verifikasi GREEN):** Jalankan `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test -p dolphin-ui settings_panel` → Expected: PASS (0 gagal).

**Kriteria Selesai:**
- Semua tes eksisting & baru di `settings_panel.rs` dan `global_hud` lulus.
- Pesan panduan & link `https://www.steamgriddb.com/profile/preferences/api` hanya tampil saat API key kosong dan langsung hilang begitu API key disimpan.

---

### Task 4: Paritas Tab `Appearance` Mode Gamepad + 2 Filter Sumber di `GameSettingsModal` (Wave 2)

**Files (Kepemilikan Eksklusif):**
- Modify & Test: `ui/src/popups/game_settings/mod.rs`
- Modify: `ui/src/popups/game_settings/actions.rs`
- Modify: `ui/src/popups/game_settings/tabs/appearance_tab.rs`

**Kontrak Interface:**
- Mengonsumsi:
  - `LauncherBackend::search_artwork_images_with_provider()` (dari Task 1)
  - `NavigationEntity::request_open_steamgriddb_settings()` (dari Task 3)
  - `self.render_embedded_save_row(t, window, cx)` (eksisting di `game_settings/mod.rs:1367`)
- Menghasilkan:
  - State `appearance_search_provider: ArtworkProviderKind` (default `SteamStore`, di-reset ke `SteamStore` di `sync_for_install()`).
  - Varian `SettingsFocusTarget` tab Appearance: `AppearanceDisplayName`, `AppearanceIconSearch`, `AppearanceIconImport`, `AppearanceIconClear`, `AppearanceBgSearch`, `AppearanceBgImport`, `AppearanceBgClear`, `AppearanceSearchProviderSteam`, `AppearanceSearchProviderSgdb`, `AppearanceSearchQuery`, `AppearanceSearchSubmit`, `AppearanceSearchClose`, `AppearanceAddSgdbKey`, `AppearanceSearchResult(usize)` (dengan `impl Hash` lengkap).
  - `focus_rows_for_active_tab()` untuk `GameSettingTab::Appearance` (baris 2D termasuk `vec![SettingsFocusTarget::Save]` saat `embedded_mode == true`, dan `AppearanceSearchClose` selalu tersedia saat search terbuka).
  - `is_capturing_back()` & `dismiss_back_capture()` menutup sub-panel search Appearance terlebih dahulu saat tombol `B` ditekan.

**Langkah Implementasi (TDD):**
- [ ] **Langkah 1 (RED):** Di unit test `ui/src/popups/game_settings/mod.rs`, tambahkan tes:
  1. `appearance_tab_focus_rows_include_embedded_save_and_provider_filters`: memverifikasi `focus_rows_for_active_tab()` pada `GameSettingTab::Appearance` menyertakan `SettingsFocusTarget::Save` saat `embedded_mode == true`, menyertakan `[AppearanceSearchProviderSteam, AppearanceSearchProviderSgdb, AppearanceSearchClose]` + `[AppearanceAddSgdbKey]` saat `appearance_search_kind.is_some()` dengan `SteamGridDb` & key kosong.
  2. `appearance_tab_back_capture_closes_search_subpanel_first`: memverifikasi `is_capturing_back() == true` saat `appearance_search_kind.is_some()` dan `dismiss_back_capture()` menutupnya (`appearance_search_kind == None`).
- [ ] **Langkah 2 (Verifikasi RED):** Jalankan `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test -p dolphin-ui appearance_tab_` → Expected: FAIL.
- [ ] **Langkah 3 (GREEN):**
  - Di `mod.rs`: tambahkan field `appearance_search_provider`, varian `SettingsFocusTarget` + `impl Hash`, reset `appearance_search_provider = ArtworkProviderKind::SteamStore` di `sync_for_install()`, dan integrasi `is_capturing_back()` / `dismiss_back_capture()`.
  - Di `actions.rs`: implementasikan baris 2D di `focus_rows_for_active_tab()` untuk `GameSettingTab::Appearance`, handler `activate_focused_target()` (termasuk `TwoStageEditState` untuk `AppearanceDisplayName` & `AppearanceSearchQuery`, switch filter provider, `AppearanceAddSgdbKey` -> tutup popup jika `!embedded_mode` + `nav.request_open_steamgriddb_settings()`, dan pilih item `AppearanceSearchResult(idx)`).
  - Di `tabs/appearance_tab.rs`:
    - Render `self.render_embedded_save_row(t, window, cx)` saat `self.embedded_mode == true`.
    - Pasang `record_focus_bounds` pada elemen interaktif tab Appearance.
    - Di sub-panel search, render 2 tombol filter sumber: **`Steam Store`** (default) dan **`SteamGridDB`** (tanpa banner panduan panjang).
    - Terapkan kontrak transisi filter: pindah ke `SteamGridDB` saat key kosong → kosongkan hasil/error, bump generation counter, 0 network call, tampilkan tombol **`Add SteamGridDB API Key`**; pindah ke `SteamStore` atau ke `SteamGridDB` dengan key tersedia → auto-search bila query non-kosong via `search_artwork_images_with_provider()`.
    - Jika `search_artwork_images_with_provider()` mengembalikan error saat `SteamGridDB` aktif → tampilkan pesan error singkat + tombol **`Open Settings`**.
- [ ] **Langkah 4 (Verifikasi GREEN):** Jalankan `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test -p dolphin-ui game_settings` → Expected: PASS (0 gagal).

**Kriteria Selesai:**
- Seluruh tes `game_settings` lulus.
- Tab Appearance di Mode Gamepad bisa diedit, dicari gambarnya dengan 2 filter sumber, dan disimpan lewat tombol Save embedded.

---

### Task 5: 2 Filter Sumber, Error Handling, & Redirect Settings di `AddLocalGameModal` (Wave 2)

**Files (Kepemilikan Eksklusif):**
- Modify & Test: `ui/src/popups/add_local_game/mod.rs`

**Kontrak Interface:**
- Mengonsumsi:
  - `LauncherBackend::search_artwork_images_with_provider()` (dari Task 1)
  - `NavigationEntity::request_open_steamgriddb_settings()` (dari Task 3)
- Menghasilkan:
  - State `image_search_provider: ArtworkProviderKind` (default `SteamStore`) & `image_search_error: Option<String>` pada `AddLocalGameModal` (keduanya di-reset di `reset()`).
  - Sub-panel search gambar bersih dengan 2 tombol filter (**`Steam Store`** default / **`SteamGridDB`**), tombol **`Add SteamGridDB API Key`** (saat key kosong → `nav.close_popup()` + `nav.request_open_steamgriddb_settings()`), serta tampilan error eksplisit + tombol **`Open Settings`** saat 401/403/429.

**Langkah Implementasi (TDD):**
- [ ] **Langkah 1 (RED):** Di unit test `ui/src/popups/add_local_game/mod.rs`, tambahkan tes yang memverifikasi default `image_search_provider == ArtworkProviderKind::SteamStore`, reset mengembalikan `SteamStore` & `image_search_error == None`, serta helper transisi filter saat berpindah ke `SteamGridDB` tanpa key tidak menjalankan request dan mengosongkan hasil lama.
- [ ] **Langkah 2 (Verifikasi RED):** Jalankan `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test -p dolphin-ui add_local_game` → Expected: FAIL.
- [ ] **Langkah 3 (GREEN):**
  - Tambahkan field `image_search_provider` & `image_search_error` di `AddLocalGameModal` dan reset di `reset()`.
  - Ubah `run_image_search()` memakai `cx.background_executor().spawn(...)` + `backend.search_artwork_images_with_provider(&trimmed, kind, Some(provider))` dan `match` (bukan `.unwrap_or_default()`), menyimpan error di `image_search_error`.
  - Render 2 tombol filter sumber (`Steam Store` / `SteamGridDB`) di sub-panel `add_local_image_search_panel` (tetap bersih tanpa banner tata cara panjang), cek `self.session.read(cx).global_settings.steamgriddb_api_key.trim().is_empty()`, tampilkan tombol **`Add SteamGridDB API Key`** saat kosong atau pesan error + tombol **`Open Settings`** saat gagal — keduanya menutup popup (`nav.close_popup()`) dan memanggil `nav.request_open_steamgriddb_settings()`.
- [ ] **Langkah 4 (Verifikasi GREEN):** Jalankan `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test -p dolphin-ui add_local_game` → Expected: PASS (0 gagal).

**Kriteria Selesai:**
- Semua tes `add_local_game` lulus dan dropdown autocomplete judul tetap bekerja normal tanpa regresi.

---

### Task 6: Wiring Single-Consumer `RootShell` & Mapping `GamepadShell` + Verifikasi Penuh (Wave 3)

**Files (Kepemilikan Eksklusif):**
- Modify: `ui/src/root_shell/mod.rs`
- Modify & Test: `ui/src/gamepad_mode/mod.rs`

**Kontrak Interface:**
- Mengonsumsi:
  - `GamepadDetailTab::Appearance` (dari Task 2)
  - `NavigationEntity::take_open_steamgriddb_settings()` & `GlobalHud::open_settings_at_steamgriddb()` (dari Task 3)
  - `GameSettingsModal` tab `Appearance` embedded (dari Task 4)
- Menghasilkan:
  - `RootShell`: observer `&navigation` menangkap `take_open_steamgriddb_settings()` → `self.global_hud.update(cx, |hud, cx| hud.open_settings_at_steamgriddb(cx))` (single consumer untuk shared `GlobalHud`).
  - `GamepadShell`: `map_detail_tab_to_game_setting_tab(GamepadDetailTab::Appearance) => Some(GameSettingTab::Appearance)`, dan observer `&navigation` hanya mengonsumsi `take_open_steamgriddb_settings()` bila `self.owns_local_hud == true`.

**Langkah Implementasi (TDD):**
- [ ] **Langkah 1 (RED):** Di unit test `ui/src/gamepad_mode/mod.rs`, tambahkan tes `detail_tab_appearance_maps_to_game_setting_tab_appearance` yang memverifikasi `map_detail_tab_to_game_setting_tab(GamepadDetailTab::Appearance) == Some(GameSettingTab::Appearance)`.
- [ ] **Langkah 2 (Verifikasi RED):** Jalankan `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test -p dolphin-ui detail_tab_appearance_maps` → Expected: FAIL.
- [ ] **Langkah 3 (GREEN):**
  - Di `ui/src/gamepad_mode/mod.rs`: tambahkan arm `GamepadDetailTab::Appearance => Some(GameSettingTab::Appearance)` di `map_detail_tab_to_game_setting_tab()`, dan tambahkan observer `&navigation` yang hanya aktif saat `self.owns_local_hud == true` untuk memanggil `self.global_hud.update(cx, |hud, cx| hud.open_settings_at_steamgriddb(cx))`.
  - Di `ui/src/root_shell/mod.rs`: pada observer `&navigation` eksisting, periksa `if nav.take_open_steamgriddb_settings()` lalu panggil `self.global_hud.update(cx, |hud, cx| hud.open_settings_at_steamgriddb(cx))`.
- [ ] **Langkah 4 (Verifikasi GREEN & Workspace Penuh):** Jalankan:
  - `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test --workspace`
  - `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo clippy --workspace --all-targets -- -D warnings`
  → Expected: PASS (0 gagal, 0 warning).

**Kriteria Selesai:**
- Seluruh workspace `dolphin-launcher` lulus `cargo test --workspace` dan `cargo clippy --workspace --all-targets -- -D warnings`.
- Tidak ada warning exhaustiveness pada `GamepadDetailTab` atau `SettingsRow` di seluruh crate.
