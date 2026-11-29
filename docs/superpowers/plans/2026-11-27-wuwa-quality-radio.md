# Rencana Implementasi: Wuthering Waves Quality Radio (`-krqlv=`) & Multi-Install Quality Packs

> **For agentic workers:** Mode eksekusi default sesuai aturan global adalah **Swarm-driven (`gemini-4-hydrogen-low` paralel per wave + verifier akhir `gemini-4-neon-high`)**. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Menambahkan komponen reusable `RadioItem` di `dolphin-components`, mengizinkan multi-install quality packs (`SD`, `HD`, `UHD`) untuk Wuthering Waves dengan membersihkan kode warisan eksklusivitas 1-tier, menambahkan kontrol radio **Graphics Quality (`-krqlv`)** khusus Wuthering Waves di tab **Launch** dengan badge hijau `Installed` / merah `Not Installed` + dialog konfirmasi download, serta menyuntikkan `-krqlv=<wuwa_quality>` secara akurat di backend.

**Architecture:** Memisahkan daftar pack yang terinstall di disk (`selected_optional_packages`) dari quality aktif saat launch (`settings.wuwa_quality`). Seluruh logika warisan eksklusivitas 1-tier WuWa dihapus dari `download-wizard`, `game-settings-ctrl`, dan `backend-linux`, sementara `cdn-kuro` men-dedup file lintas pack berdasarkan `dest`. Komponen `RadioItem` baru dibangun murni di atas `DesignTokens` agar lolos `static_token_audit`.

**Tech Stack:** Rust workspace (`dolphin-components`, `dolphin-domain`, `dolphin-storage`, `dolphin-cdn-kuro`, `dolphin-download-wizard`, `dolphin-game-settings-ctrl`, `dolphin-backend-linux`, `dolphin-ui`), GPUI, Tokio.

**Spec:** [2026-11-27-wuwa-quality-radio-design.md](file:///home/budicuy/Dokumen/PROJEK/dolphin-launcher/docs/superpowers/specs/2026-11-27-wuwa-quality-radio-design.md)

## Global Constraints

- Komponen `RadioItem` di `components/src/radio.rs` **wajib 100% memakai `DesignTokens`** — dilarang menggunakan literal `px(...)`, `hsla(...)`, atau `rgb(...)` di luar `components/src/tokens.rs` agar lulus `static_token_audit_has_no_literal_colors_or_standalone_px_outside_tokens`.
- Kontrol radio Graphics Quality di tab **Launch** **hanya tampil** untuk `game_id.eq_ignore_ascii_case("wuwa")`, tidak pernah muncul untuk Genshin, HSR, atau ZZZ.
- Badge status persis memakai warna hijau `t.colors.success` untuk `"Installed"` dan merah `t.colors.danger` untuk `"Not Installed"`.
- Kode warisan eksklusivitas 1-tier WuWa di `normalize_optional_packages`, `game-settings-ctrl`, dan `download-wizard` wajib dihapus tuntas agar user bebas menginstall lebih dari satu pack (mis. `HD` & `UHD` bersamaan) dan menghapus pack mana saja di tab **Manage**.
- Jika user memilih tier `Not Installed`, muncul dialog konfirmasi sebelum mengunduh; konfirmasi menambahkan tier baru tanpa menghapus pack terinstall lainnya dan langsung menyetel `wuwa_quality`.
- Jika user menghapus tier yang sedang aktif sebagai `wuwa_quality` di tab **Manage**, backend wajib otomatis fallback `wuwa_quality` ke tier tertinggi yang tersisa (atau `""` bila tidak ada).
- `config.json` lama tanpa field `wuwa_quality` tetap harus ter-deserialize tanpa error (`#[serde(default)]`).
- Override manual `-krqlv...` pada `Custom Launch Arguments` tetap dihormati.
- Seluruh teks UI wajib pure English.
- `cargo clippy --workspace --all-targets -- -D warnings` = 0 warning dan seluruh `cargo test --workspace` wajib lulus sebelum build release.

## Review Focus

- **Pemilihan tier aktif saat multi-pack terinstall:** Jika `hd` dan `uhd` sama-sama terinstall dan user memilih radio `HD` (`wuwa_quality = "hd"`), backend wajib menyuntikkan `-krqlv=hd` (bukan `-krqlv=uhd` seperti perilaku warisan lama!).
- **Penghapusan pack aktif di tab Manage:** Jika user menghapus pack `uhd` yang sedang menjadi `wuwa_quality` sementara `hd` masih terinstall, backend wajib otomatis memindahkan `wuwa_quality` ke `"hd"` agar `-krqlv=` tidak pernah menunjuk ke pack yang sudah terhapus.
- **Konfirmasi download pack `Not Installed` tidak menghapus pack lama:** Saat `sd` sudah terinstall dan user klik `UHD` (`Not Installed`) → konfirmasi `Download & Activate`, payload ke `update_optional_packages` wajib memuat `["sd", "uhd"]` (keduanya), bukan mengganti `["sd"]` dengan `["uhd"]`.
- **Static token audit pada `RadioItem`:** Pastikan `components/src/radio.rs` nol literal `px(` / warna hardcoded dan lulus test `cli_and_startup`.
- **Kompatibilitas mundur `config.json`:** Instalasi WuWa lama tanpa field `wuwa_quality` di `config.json` tetap harus ter-load bersih dan fallback menyuntikkan `-krqlv=` dari tier tertinggi di `selected_optional_packages`.

---

### Task 1: Reusable `RadioItem` Component & Radio Scale Tokens in `components` (Wave 1)

**Files:**
- Modify: `components/src/tokens.rs`
- Create: `components/src/radio.rs`
- Modify: `components/src/lib.rs`
- Modify: `components/tests/interactive_primitives.rs`

**Interfaces:**
- Consumes: `DesignTokens`, `ThemeExt`, `Hsla`, `Pixels`, `SharedString`, `ElementId`.
- Produces:
  - `ScaleTokens::{radio_size(&self) -> Pixels, radio_dot_size(&self) -> Pixels}`
  - `pub struct dolphin_components::RadioItem` (`new(id, label)`, `.selected(bool)`, `.status_badge(label, color)`, `.trailing_text(text)`, `.disabled(bool)`, `.on_click(handler)`).

- [ ] **Step 1: Write failing unit tests in `components/tests/interactive_primitives.rs`**

Tambahkan test yang memverifikasi `tokens.scale.radio_size()` / `radio_dot_size()` bernilai positif (`radio_size > radio_dot_size`) serta builder `RadioItem::new("radio_hd", "HD").selected(true).status_badge("Installed", tokens.colors.success).trailing_text("42.64 GB")` menyimpan state yang benar.

- [ ] **Step 2: Run component tests to verify failure**

Run: `cargo test -p dolphin-components`
Expected: FAIL karena `RadioItem` & token radio belum ada.

- [ ] **Step 3: Add radio tokens to `components/src/tokens.rs` and implement `components/src/radio.rs`**

- Di `components/src/tokens.rs`: tambah `pub radio_size_px: f32` (`18.0`), `pub radio_dot_size_px: f32` (`8.0`), scaling di `ScaleTokens::scaled`, serta method `pub const fn radio_size(&self) -> Pixels` dan `pub const fn radio_dot_size(&self) -> Pixels`.
- Di `components/src/radio.rs`: buat `#[derive(IntoElement)] pub struct RadioItem` menggunakan 100% `DesignTokens` (nol `px(` atau warna literal!). Tampilkan baris klikable (`rounded(t.radius.sm)`, border `accent_primary` saat selected / `border_subtle` saat tidak, hover `bg_surface_hover`) berisi:
  - Kiri: lingkaran radio (`size(t.scale.radio_size())`, `rounded(t.radius.full)`, `border_2()`, `border_color(accent_primary / border_strong)`) dengan titik dalam `size(t.scale.radio_dot_size())` `rounded(t.radius.full)` `bg(t.colors.accent_primary)` saat `selected == true`.
  - Tengah-kiri: label utama + opsional status badge (`- Installed` / `Installed` badge dengan warna `status_color`).
  - Kanan: opsional `trailing_text` (`t.colors.text_muted`, `t.typography.xs()`).
- Export `pub mod radio; pub use radio::RadioItem;` di `components/src/lib.rs`.

- [ ] **Step 4: Run tests & clippy for `dolphin-components`**

Run: `cargo test -p dolphin-components && cargo clippy -p dolphin-components --all-targets -- -D warnings`
Expected: PASS, 0 warnings.

---

### Task 2: Domain `wuwa_quality`, Storage Persistence, & Kuro Multi-Pack Dedup (Wave 1)

**Files:**
- Modify: `crates/domain/src/settings.rs`
- Modify: `crates/storage/src/store.rs`
- Modify: `crates/storage/tests/storage_ops.rs`
- Modify: `crates/cdn-kuro/src/lib.rs`
- Modify: `crates/cdn-kuro/tests/kuro_resolver.rs`

**Interfaces:**
- Consumes: `InstallSettings`, `InstallSettingPatch`, `PersistedInstallSettings`, `KuroResolvedRelease`.
- Produces:
  - `InstallSettings.wuwa_quality: String`
  - `InstallSettingPatch.wuwa_quality: Option<String>`
  - `PersistedInstallSettings.wuwa_quality: String` (`#[serde(default)]`)
  - `resolve_kuro_release` deduplicates overlapping `dest` file entries across multiple selected quality packs.

- [ ] **Step 1: Add `wuwa_quality` to `crates/domain/src/settings.rs` and `crates/storage/src/store.rs`**

- `crates/domain/src/settings.rs`: tambah `pub wuwa_quality: String` pada `InstallSettings` dan `pub wuwa_quality: Option<String>` pada `InstallSettingPatch`.
- `crates/storage/src/store.rs`: tambah `#[serde(default)] pub wuwa_quality: String` pada `PersistedInstallSettings`, hubungkan pada `to_domain` & `from_domain`.
- `crates/storage/tests/storage_ops.rs`: pastikan test backward-compat membuktikan `config.json` lama tanpa `wuwa_quality` ter-deserialize sebagai `""` dan nilai `"hd"` ter-roundtrip bersih saat disimpan.

- [ ] **Step 2: Deduplicate overlapping `dest` files in `crates/cdn-kuro/src/lib.rs` and add test in `crates/cdn-kuro/tests/kuro_resolver.rs`**

- Di `resolve_kuro_release` (`crates/cdn-kuro/src/lib.rs`): gunakan map `dest -> index` saat menggabungkan resource dari `urls_to_fetch` sehingga jika dua pack (`hd` + `uhd`) mencantumkan path `dest` yang sama, entri lama ditimpa (ukuran lama dikurangkan dari `total_size`, ukuran baru ditambahkan) dan tidak muncul duplikat di `files`.
- Tambahkan test di `crates/cdn-kuro/tests/kuro_resolver.rs` yang membuktikan `resolve_kuro_release` dengan `selected_components = ["hd", "uhd"]` mengambil kedua pack dan men-dedup path `dest` yang sama dengan `total_size_bytes` akurat.

- [ ] **Step 3: Run tests & clippy for Task 2 crates**

Run: `cargo test -p dolphin-domain -p dolphin-storage -p dolphin-cdn-kuro && cargo clippy -p dolphin-domain -p dolphin-storage -p dolphin-cdn-kuro --all-targets -- -D warnings`
Expected: PASS, 0 warnings.

---

### Task 3: Remove Legacy WuWa 1-Tier Exclusion & Add Quality Helpers in `download-wizard` and `game-settings-ctrl` (Wave 1)

**Files:**
- Modify: `crates/download-wizard/src/lib.rs`
- Modify: `crates/game-settings-ctrl/src/lib.rs`

**Interfaces:**
- Consumes: `InstallSettings`, `InstallSettingPatch` (Task 2 — note: `game-settings-ctrl` references `InstallSettings.wuwa_quality` & `InstallSettingPatch.wuwa_quality`, so Task 3 can run in Wave 2 OR right after Task 2! Let's place Task 3 in Wave 2 alongside Task 4? No — Task 5 (`ui`) depends on Task 3 (`game-settings-ctrl`), so: Wave 1 = Task 1 (`components`) + Task 2 (`domain`/`storage`/`cdn-kuro`); Wave 2 = Task 3 (`download-wizard`/`game-settings-ctrl`) + Task 4 (`backend-linux`); Wave 3 = Task 5 (`ui`); Wave 4 = Verifier! Even cleaner and ZERO compile contention!).
- Produces:
  - `dolphin_download_wizard::toggle_optional_package_in_set` as pure multi-select (no WuWa 1-tier deletion).
  - `pub fn dolphin_game_settings_ctrl::normalize_wuwa_quality(raw: &str) -> Option<&'static str>`
  - `pub fn dolphin_game_settings_ctrl::resolve_active_wuwa_quality(wuwa_quality: &str, installed_packages: &HashSet<String>) -> Option<&'static str>`
  - `GameSettingsController::{active_wuwa_quality: String, pending_quality_download: Option<String>}`
  - Updated `build_install_setting_patch(..., wuwa_quality: &str)` (11 params) and `apply_install_setting_patch`.

- [ ] **Step 1: Remove legacy WuWa exclusive toggle in `crates/download-wizard/src/lib.rs`**

- Ubah `toggle_optional_package_in_set` menjadi toggle multi-select murni (tanpa `retain` yang menghapus `sd`/`hd`/`uhd` lain), perbarui doc comment dan unit test untuk membuktikan `hd` & `uhd` bisa dipilih bersamaan.

- [ ] **Step 2: Update `crates/game-settings-ctrl/src/lib.rs`**

- Ubah `GameSettingsController::toggle_optional_package` menjadi multi-select murni (hapus logika eksklusivitas 1-tier WuWa).
- Tambahkan `pub fn normalize_wuwa_quality(raw: &str) -> Option<&'static str>` dan `pub fn resolve_active_wuwa_quality(wuwa_quality: &str, installed_packages: &HashSet<String>) -> Option<&'static str>` (prioritas: `wuwa_quality` jika valid & ada di `installed_packages` secara case-insensitive; jika `installed_packages` kosong, tetap kembalikan `normalize_wuwa_quality(wuwa_quality)`; else fallback tier tertinggi terinstall `uhd > hd > sd`).
- Tambahkan `pub active_wuwa_quality: String` dan `pub pending_quality_download: Option<String>` di `GameSettingsController` (di-reset pada `begin_sync_for_install`).
- Update `default_install_settings`, `build_install_setting_patch` (tambah `wuwa_quality: &str` sebagai parameter terakhir), `apply_install_setting_patch`, dan tambahkan unit tests untuk multi-select WuWa & `resolve_active_wuwa_quality`.

- [ ] **Step 3: Run tests & clippy for Task 3 crates**

Run: `cargo test -p dolphin-download-wizard -p dolphin-game-settings-ctrl && cargo clippy -p dolphin-download-wizard -p dolphin-game-settings-ctrl --all-targets -- -D warnings`
Expected: PASS, 0 warnings.

---

### Task 4: Backend Multi-Install WuWa Packs, `wuwa_quality` Persistence/Fallback, & Dynamic `-krqlv=` (Wave 2)

**Files:**
- Modify: `crates/backend-linux/src/ops/download_ops.rs`
- Modify: `crates/backend-linux/src/ops/library_ops.rs`
- Modify: `crates/backend-linux/src/ops/launch_ops.rs`
- Modify: `crates/backend-linux/tests/linux_backend_e2e.rs`

**Interfaces:**
- Consumes: `InstallSettings.wuwa_quality`, `InstallSettingPatch.wuwa_quality`, `PersistedInstallSettings.wuwa_quality` (Task 2), `cdn-kuro` multi-pack dedup (Task 2).
- Produces:
  - `normalize_optional_packages` keeps all selected WuWa quality tiers (deduped & canonical lowercase `sd`/`hd`/`uhd`), removing legacy 1-tier stripping.
  - `update_optional_packages_impl` auto-falls back `inst.settings.wuwa_quality` if the active quality pack was removed and persists + emits updated settings/details.
  - `update_install_setting_impl` persists normalized `patch.wuwa_quality`.
  - `add_install_impl` seeds default `inst.settings.wuwa_quality` for WuWa to highest selected tier (`uhd > hd > sd`) when empty.
  - `apply_dynamic_game_launch_args(game_id, wuwa_quality, selected_optional_packages, args)` injects `-krqlv=<wuwa_quality>` accurately (with safe fallback & manual `-krqlv` override preservation).

- [ ] **Step 1: Update `normalize_optional_packages` & `update_optional_packages_impl` in `crates/backend-linux/src/ops/download_ops.rs`**

- Di `normalize_optional_packages`: hapus blok yang membuang tier lain (`best_quality` + `retain`); untuk `"wuwa"`, canonicalize `"sd"`/`"hd"`/`"uhd"` ke lowercase tanpa membuang tier lain.
- Tambahkan helper `pub(crate) fn normalize_wuwa_quality_tier(raw: &str) -> String` (mengembalikan `"sd"`, `"hd"`, `"uhd"`, atau `""`) dan `pub(crate) fn highest_wuwa_quality_in(packages: &[String]) -> String` (`uhd > hd > sd`, atau `""`).
- Di `update_optional_packages_impl`: untuk `"wuwa"`, jika `inst.settings.wuwa_quality` tidak kosong dan tidak lagi ada di `normalized` (case-insensitive), set `inst.settings.wuwa_quality = highest_wuwa_quality_in(&normalized)`. Jika kosong dan `normalized` punya tier, set `highest_wuwa_quality_in(&normalized)`. Setelah `save_atomic`, emit `BackendEvent::InstallSettingsUpdated(inst_clone.to_settings())` (jika varian event tersebut tersedia — cek di `crates/domain/src/events.rs`; atau `InstallSelected` + `SettingsUpdated` sesuai event yang ada di `library_ops.rs:update_install_setting_impl`).

- [ ] **Step 2: Update `add_install_impl` & `update_install_setting_impl` in `crates/backend-linux/src/ops/library_ops.rs`**

- Di `add_install_impl`: untuk `"wuwa"`, bila `inst.settings.wuwa_quality.is_empty()`, set ke `highest_wuwa_quality_in(&normalized_packages)`.
- Di `update_install_setting_impl`: bila `let Some(q) = patch.wuwa_quality`, set `inst.settings.wuwa_quality = normalize_wuwa_quality_tier(&q)`.

- [ ] **Step 3: Update `apply_dynamic_game_launch_args` & unit tests in `crates/backend-linux/src/ops/launch_ops.rs`**

- Ubah signature menjadi `fn apply_dynamic_game_launch_args(game_id: &str, wuwa_quality: &str, selected_optional_packages: &[String], args: &mut Vec<String>)` dan panggil dengan `&inst.settings.wuwa_quality`.
- Logika:
  1. Jika `!game_id.eq_ignore_ascii_case("wuwa")` atau `args` sudah mengandung `-krqlv` (case-insensitive), return.
  2. Cek `wuwa_quality` (normalized `"sd"`/`"hd"`/`"uhd"`): jika valid DAN (`selected_optional_packages` kosong ATAU `has_pkg(q)`), push `format!("-krqlv={q}")` dan return.
  3. Fallback (instalasi lama atau tier sudah dihapus): jika `has_pkg("uhd")` → `-krqlv=uhd`, else `has_pkg("hd")` → `-krqlv=hd`, else `has_pkg("sd")` → `-krqlv=sd`.
- Perbarui seluruh unit test di `launch_ops::tests` + tambah test: `hd` & `uhd` sama-sama terinstall dengan `wuwa_quality = "hd"` menghasilkan `["-krqlv=hd"]`; `wuwa_quality = "uhd"` tapi hanya `"hd"` terinstall fallback ke `["-krqlv=hd"]`.

- [ ] **Step 4: Update & add E2E tests in `crates/backend-linux/tests/linux_backend_e2e.rs`**

- Perbarui test lama `test_e2e_add_install_normalizes_wuwa_exclusive_quality_tiers` menjadi `test_e2e_add_install_preserves_multi_wuwa_quality_tiers_and_sets_default_quality` (verifikasi `sd`, `hd`, `uhd` semuanya tersimpan canonical lowercase & terunduh, dan `wuwa_quality` awal ter-set ke `"uhd"`).
- Tambah E2E test `test_e2e_wuwa_quality_switch_and_fallback_when_pack_removed`: install `hd` + `uhd`, ubah `wuwa_quality` ke `"hd"` via `update_install_setting`, verifikasi tersimpan di settings; lalu hapus `"hd"` via `update_optional_packages(&id, vec!["uhd"])` dan verifikasi `wuwa_quality` otomatis fallback ke `"uhd"`.

- [ ] **Step 5: Run tests & clippy for `dolphin-backend-linux`**

Run: `cargo test -p dolphin-backend-linux && cargo clippy -p dolphin-backend-linux --all-targets -- -D warnings`
Expected: PASS, 0 warnings.

---

### Task 5: WuWa Quality Radio UI in Tab `Launch` + Download Confirmation Dialog (Wave 3)

**Files:**
- Modify: `ui/src/popups/game_settings/mod.rs`
- Modify: `ui/src/popups/game_settings/tabs/launch_and_tweaks.rs`
- Modify: `ui/src/popups/game_settings/actions.rs`
- Modify: `ui/tests/common/mod.rs`

**Interfaces:**
- Consumes:
  - `dolphin_components::RadioItem` (Task 1)
  - `dolphin_domain::{InstallSettings.wuwa_quality, InstallSettingPatch.wuwa_quality}` (Task 2)
  - `dolphin_game_settings_ctrl::{normalize_wuwa_quality, resolve_active_wuwa_quality, build_install_setting_patch(..., wuwa_quality)}` (Task 3)
  - Backend multi-install & `wuwa_quality` persistence (Task 4)
- Produces:
  - Kartu **`Graphics Quality (-krqlv)`** khusus `wuwa` di tab **Launch** menggunakan 3 `RadioItem` (`SD`, `HD`, `UHD`) dengan badge hijau `Installed` / merah `Not Installed` + ukuran file bila tersedia.
  - Dialog konfirmasi unduh saat user mengklik quality yang `Not Installed` (`Cancel` / `Download & Activate`).

- [ ] **Step 1: Wire `active_wuwa_quality` & confirmation dialog overlay in `ui/src/popups/game_settings/mod.rs`**

- Di `sync_for_install`: inisialisasi `self.ctrl.active_wuwa_quality` dari `current_settings.wuwa_quality` (fallback `resolve_active_wuwa_quality(&current_settings.wuwa_quality, &self.ctrl.installed_optional_packages).unwrap_or("").to_string()`), dan reset `self.ctrl.pending_quality_download = None`.
- Di `Render::render`: jika `let Some(pending_tier) = self.ctrl.pending_quality_download.clone()`, render overlay dialog konfirmasi di atas modal (dengan judul `format!("Download {} Quality Pack?", pending_tier.to_uppercase())`, pesan yang mencantumkan ukuran pack bila tersedia dari `available_optional_packages`, tombol **`Cancel`** dan **`Download & Activate`**).

- [ ] **Step 2: Render `Graphics Quality (-krqlv)` radio card in `ui/src/popups/game_settings/tabs/launch_and_tweaks.rs`**

- Di `render_launch_tab`: cek `game_id` dari `self.library.read(cx).details.get(&self.ctrl.install_id)` (fallback `cards`).
- Jika `game_id.eq_ignore_ascii_case("wuwa")`, tampilkan kartu **`Graphics Quality (-krqlv)`** dengan subtitle `"Choose active texture quality for Wuthering Waves (-krqlv)."` dan 3 `RadioItem` berurutan (`("sd", "SD")`, `("hd", "HD")`, `("uhd", "UHD")`):
  - `is_installed = self.ctrl.installed_optional_packages.iter().any(|p| p.eq_ignore_ascii_case(tier))`
  - `status_badge`: jika `is_installed` → `("Installed", t.colors.success)`, else `("Not Installed", t.colors.danger)`
  - `trailing_text`: jika ditemukan di `self.ctrl.available_optional_packages` → `format_bytes(pkg.download_size_bytes)`
  - `selected`: `active_tier == Some(tier)`
  - `on_click`: jika `is_installed` → `this.select_installed_wuwa_quality(tier, cx)`, else → `this.request_wuwa_quality_download(tier, cx)`.

- [ ] **Step 3: Implement radio & confirmation actions in `ui/src/popups/game_settings/actions.rs` and update `ui/tests/common/mod.rs`**

- `save_settings`: teruskan `&self.ctrl.active_wuwa_quality` ke `build_install_setting_patch(...)`.
- `select_installed_wuwa_quality(&mut self, tier: &str, cx: &mut Context<Self>)`: update `self.ctrl.active_wuwa_quality = tier.to_string()`, kirim `InstallSettingPatch { wuwa_quality: Some(tier.to_string()), ..Default::default() }` ke `backend.update_install_setting(...)`, perbarui `library.settings` lokal saat sukses, `cx.notify()`.
- `request_wuwa_quality_download(&mut self, tier: &str, cx: &mut Context<Self>)`: set `self.ctrl.pending_quality_download = Some(tier.to_string())`, `cx.notify()`.
- `cancel_wuwa_quality_download(&mut self, cx: &mut Context<Self>)`: set `self.ctrl.pending_quality_download = None`, `cx.notify()`.
- `confirm_wuwa_quality_download(&mut self, cx: &mut Context<Self>)`: ambil `tier` dari `pending_quality_download.take()`, tambahkan `tier` ke `self.ctrl.selected_optional_packages` (pertahankan semua `installed_optional_packages` yang sudah ada!), set `self.ctrl.active_wuwa_quality = tier.clone()`, jalankan di background: `backend.update_install_setting(&id, InstallSettingPatch { wuwa_quality: Some(tier), ..Default::default() }).await` lalu `backend.update_optional_packages(&id, packages).await`, perbarui `library.settings` & `ctrl.mark_optional_packages_applied` saat sukses, dan tampilkan error toast bila gagal.
- `apply_optional_packages`: setelah `mark_optional_packages_applied(applied_set)`, perbarui `this.ctrl.active_wuwa_quality` memakai `resolve_active_wuwa_quality(&this.ctrl.active_wuwa_quality, &this.ctrl.installed_optional_packages).unwrap_or("").to_string()` agar UI langsung sinkron jika pack aktif dihapus dari tab Manage.
- `ui/tests/common/mod.rs`: tambahkan penerapan `if let Some(v) = patch.wuwa_quality { settings.wuwa_quality = v; }` di mock `update_install_setting`.

- [ ] **Step 4: Run tests & clippy for `dolphin-ui`**

Run: `cargo test -p dolphin-ui && cargo clippy -p dolphin-ui --all-targets -- -D warnings`
Expected: PASS, 0 warnings.

---

### Task 6: Final Verification (`gemini-4-neon-high` Verifier), Release Build, Commit, & Install (Wave 4)

**Files:**
- Read-only audit across entire workspace (`git diff`, spec compliance, Review Focus, dead-code grep).

- [ ] **Step 1: Superpowers Code Review & Legacy Audit**
  - Verifikasi seluruh kode warisan eksklusivitas 1-tier WuWa sudah bersih dari `download-wizard`, `game-settings-ctrl`, dan `backend-linux`.
  - Verifikasi seluruh 5 poin Review Focus (multi-pack `-krqlv=hd` saat `hd`+`uhd` terinstall, auto-fallback saat pack aktif dihapus di Manage, konfirmasi download tidak menghapus pack lama, `static_token_audit` pada `RadioItem`, backward-compat `config.json`).
- [ ] **Step 2: Fresh Full Workspace Verification**
  - Run: `cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`
  - Expected: 0 warnings, 0 failures.
- [ ] **Step 3: Release Build, Commit, & Install**
  - Run: `cargo build --release -p dolphin-launcher`
  - Commit bersih di `main` (termasuk spec & plan, **JANGAN `git push`**).
  - Install ke `/usr/local/bin/dolphin-launcher` dan verifikasi `sha256sum` identik.
