# Rencana Implementasi: Per-Pack Install/Repair/Remove, Dual File Integrity Verify, & Fix Layout `Open Folder`

> **For agentic workers:** Mode eksekusi default sesuai aturan global adalah **Swarm-driven (`gemini-4-hydrogen-low` paralel per wave + verifier akhir `gemini-4-neon-high`)**. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Menghapus tombol warisan `Apply & Sync Packs` dan checkbox tab Manage, menggantinya dengan aksi langsung per-pack (`Install` / `Repair` / `Remove`) yang hanya menyentuh file milik pack tersebut (untuk audio HoYoPlay & quality WuWa), membagi `File Integrity` menjadi `Repair Game Files Only` dan `Repair Game + Audio/Quality` (wajib ada minimal 1 pack terinstall), serta memperbaiki tombol `Open Folder` yang keluar kotak pada path panjang.

**Architecture:** Menambahkan `resolve_sophon_pack_only` dan `resolve_kuro_pack_only` agar operasi satu pack tidak memuat manifest file game inti, menambahkan mode `VerifyCoreOnly` / `PackInstall` / `PackRepair` di `game-downloader` (tanpa pruning file lain & merge manifest), menyatukan aksi per-pack via `LauncherBackend::manage_optional_package(install_id, package_id, OptionalPackAction)`, dan memperluas `LauncherBackend::verify_install(install_id, VerifyScope)`.

**Tech Stack:** Rust workspace (`dolphin-domain`, `dolphin-backend-api`, `dolphin-cdn-sophon`, `dolphin-cdn-kuro`, `dolphin-game-downloader`, `dolphin-game-settings-ctrl`, `dolphin-backend-linux`, `dolphin-ui`), GPUI, Tokio.

**Spec:** [2026-11-27-per-pack-manage-and-verify-scope-design.md](file:///home/budicuy/Dokumen/PROJEK/dolphin-launcher/docs/superpowers/specs/2026-11-27-per-pack-manage-and-verify-scope-design.md)

## Global Constraints

- Hapus tuntas kode warisan `Apply & Sync Packs`, `LauncherBackend::update_optional_packages`, `GameSettingsModal::apply_optional_packages`, `GameSettingsModal::toggle_optional_package`, dan `GameSettingsController::toggle_optional_package` / `selected_optional_packages` (nol *dead code*).
- `Repair Game Files Only` (`VerifyScope::GameFilesOnly`) **dilarang keras** menghapus file audio/quality packs yang sedang terinstall dan wajib mempertahankan `selected_components` di `.dolphin-manifest.json` & `config.json`.
- `Repair Game + Audio/Quality` (`VerifyScope::GameAndOptionalPacks`) **wajib disabled di UI** dan **ditolak dengan `BackendError::Validation` di backend** jika belum ada minimal 1 audio/quality pack terinstall.
- `OptionalPackAction::Install` dan `OptionalPackAction::Repair` hanya mengunduh/memverifikasi file milik pack tersebut (via `resolve_*_pack_only`), tidak menyentuh 60–100+ GB file game inti, dan me-merge hasil ke `.dolphin-manifest.json`.
- `OptionalPackAction::Install` hanya menandai `pack_id` sebagai terinstall di `config.json` setelah download benar-benar selesai (`Completed`), sehingga jika dibatalkan (*Cancel*) di tengah jalan, status tetap `Not Installed`.
- `OptionalPackAction::Remove` menghapus file pack secara instan dari disk dengan *safety guard* (mengecualikan file yang juga terdaftar di core game atau pack lain yang tetap terinstall), membersihkan folder kosong, memperbarui `config.json` & `.dolphin-manifest.json`, dan untuk WuWa otomatis fallback `wuwa_quality` bila tier aktif yang dihapus.
- Di UI tab Manage, setiap baris pack menampilkan badge hijau `Installed` (`t.colors.success`) dengan tombol `[Repair]` + merah `[Remove]`, atau badge merah `Not Installed` (`t.colors.danger`) dengan tombol `[Install]`. Klik `[Remove]` memunculkan dialog konfirmasi (`Cancel` / `Remove`, ditutup `Esc`, `.occlude()`).
- Kartu `Open Game Installation Directory` dan `Game Prefix Data Location` wajib membungkus kolom teks dengan `.flex_1().min_w_0().overflow_hidden()` + `.truncate()` pada path dan `.flex_shrink_0()` pada tombol `Open Folder` agar tidak pernah meluap keluar kotak.
- Seluruh UI menggunakan 100% `DesignTokens` (lolos `static_token_audit`) dan pure English.
- `cargo clippy --workspace --all-targets -- -D warnings` = 0 warning dan seluruh `cargo test --workspace` wajib lulus sebelum build release.

## Review Focus

- **`Repair Game Files Only` tidak boleh menghapus pack terinstall:** Pastikan `VerifyCoreOnly` men-skip loop `prune_obsolete` di `game-downloader` dan me-merge `managed_files` sambil mempertahankan `prev.selected_components`.
- **Safety guard saat `Remove` pack:** Jika pack yang dihapus berbagi file dengan core game (`common`/`game`) atau pack lain yang masih terinstall, file bersama tersebut **tidak boleh terhapus**; dan jika resolve daftar file gagal (offline), `Remove` gagal dengan error bersih tanpa menghapus apa pun.
- **Cancel saat `Install` pack tidak mencemari status `Installed`:** `inst.selected_optional_packages` hanya ditambahkan saat `PackInstall` selesai (`Completed`), bukan sebelum download dimulai.
- **`Repair Game + Audio/Quality` terkunci saat pack kosong:** Tombol harus disabled di UI ketika `installed_optional_packages.is_empty()` DAN backend menolak dengan `BackendError::Validation`.
- **Tombol `Open Folder` tidak keluar kotak pada path sangat panjang:** Kolom kiri harus memiliki `.flex_1().min_w_0().overflow_hidden()`, path `.truncate()`, dan tombol `.flex_shrink_0()`.

---

### Task 1: Domain Enums (`VerifyScope`, `OptionalPackAction`) & `LauncherBackend` Trait Contract (Wave 1)

**Files:**
- Modify: `crates/domain/src/library.rs`
- Modify: `crates/domain/src/lib.rs`
- Modify: `crates/backend-api/src/lib.rs`

**Interfaces:**
- Consumes: `BackendError`, `BackendFuture`.
- Produces:
  - `pub enum dolphin_domain::VerifyScope { GameFilesOnly, GameAndOptionalPacks }`
  - `pub enum dolphin_domain::OptionalPackAction { Install, Repair, Remove }`
  - `LauncherBackend::verify_install(&self, install_id: &str, scope: VerifyScope) -> BackendFuture<Result<(), BackendError>>`
  - `LauncherBackend::manage_optional_package(&self, install_id: &str, package_id: &str, action: OptionalPackAction) -> BackendFuture<Result<(), BackendError>>` (menghapus `update_optional_packages`).

- [ ] **Step 1: Add `VerifyScope` & `OptionalPackAction` in `crates/domain/src/library.rs` and re-export in `crates/domain/src/lib.rs`**
- [ ] **Step 2: Update `LauncherBackend` trait in `crates/backend-api/src/lib.rs`**
- [ ] **Step 3: Run tests & clippy for `dolphin-domain` and `dolphin-backend-api`**

Run: `cargo test -p dolphin-domain -p dolphin-backend-api && cargo clippy -p dolphin-domain -p dolphin-backend-api --all-targets -- -D warnings`
Expected: PASS, 0 warnings.

---

### Task 2: Single-Pack CDN Resolvers (`resolve_sophon_pack_only` & `resolve_kuro_pack_only`) (Wave 1)

**Files:**
- Modify: `crates/cdn-sophon/src/lib.rs`
- Modify: `crates/cdn-sophon/tests/sophon_resolver.rs`
- Modify: `crates/cdn-kuro/src/lib.rs`
- Modify: `crates/cdn-kuro/tests/kuro_resolver.rs`

**Interfaces:**
- Consumes: `GameManifestSpec`, `SophonResolvedRelease`, `KuroResolvedRelease`.
- Produces:
  - `pub async fn dolphin_cdn_sophon::resolve_sophon_pack_only(http: &reqwest::Client, spec: &GameManifestSpec, pack_id: &str) -> Result<SophonResolvedRelease, BackendError>`
  - `pub async fn dolphin_cdn_kuro::resolve_kuro_pack_only(http: &reqwest::Client, spec: &GameManifestSpec, pack_id: &str) -> Result<KuroResolvedRelease, BackendError>`

- [ ] **Step 1: Write failing tests in `sophon_resolver.rs` and `kuro_resolver.rs`**

Uji:
- `resolve_sophon_pack_only` hanya mengembalikan aset milik `en-us` (nol aset `"game"`), dan mengembalikan `BackendError::NotFound` untuk `pack_id` tak dikenal.
- `resolve_kuro_pack_only` hanya mengembalikan file milik `"hd"` (nol file `"common"` atau `"uhd"`), dan mengembalikan `BackendError::NotFound` untuk `pack_id` tak dikenal.

- [ ] **Step 2: Implement `resolve_sophon_pack_only` & `resolve_kuro_pack_only`**

- Di `cdn-sophon`: fetch build metadata, pilih HANYA manifest `m` dengan `m.matching_field.eq_ignore_ascii_case(pack_id.trim())`; bila tidak ada, return `BackendError::NotFound(...)`.
- Di `cdn-kuro`: cari URL matching di `derive_quality_pack_urls(&spec.pack_index_urls)` untuk `id.eq_ignore_ascii_case(pack_id.trim())`; bila tidak ada, return `BackendError::NotFound(...)`; fetch & parse hanya URL tersebut (tanpa `spec.pack_index_urls` core `common`).

- [ ] **Step 3: Run tests & clippy for `dolphin-cdn-sophon` and `dolphin-cdn-kuro`**

Run: `cargo test -p dolphin-cdn-sophon -p dolphin-cdn-kuro && cargo clippy -p dolphin-cdn-sophon -p dolphin-cdn-kuro --all-targets -- -D warnings`
Expected: PASS, 0 warnings.

---

### Task 3: Clean `GameSettingsController` for Direct Per-Pack Actions & Removal Confirmation (Wave 1)

**Files:**
- Modify: `crates/game-settings-ctrl/src/lib.rs`

**Interfaces:**
- Consumes: `OptionalPackageInfo`, `GameSettingTab`, `InstallSettings`, `InstallSettingPatch`.
- Produces:
  - `GameSettingsController` tanpa `selected_optional_packages` dan `toggle_optional_package` (kode warisan `Apply & Sync Packs` dihapus!).
  - `pub pending_pack_removal: Option<(String, String)>` (`(pack_id, pack_label)`, reset di `begin_sync_for_install`).
  - `pub fn can_verify_with_optional_packs(&self) -> bool` (`!self.installed_optional_packages.is_empty()`).
  - `pub fn sync_installed_optional_packages(&mut self, installed: impl IntoIterator<Item = String>)` (memperbarui `installed_optional_packages` dari event backend secara reaktif).

- [ ] **Step 1: Update `GameSettingsController` and unit tests in `crates/game-settings-ctrl/src/lib.rs`**
- [ ] **Step 2: Run tests & clippy for `dolphin-game-settings-ctrl`**

Run: `cargo test -p dolphin-game-settings-ctrl && cargo clippy -p dolphin-game-settings-ctrl --all-targets -- -D warnings`
Expected: PASS, 0 warnings.

---

### Task 4: Downloader Modes (`VerifyCoreOnly`, `PackInstall`, `PackRepair`) & Non-Destructive Manifest Merge (Wave 2)

**Files:**
- Modify: `crates/game-downloader/src/lib.rs`
- Modify: `crates/game-downloader/tests/game_downloader.rs`

**Interfaces:**
- Consumes: `DolphinManagedManifest`, `DownloadPlan`.
- Produces:
  - `GameDownloadMode::{VerifyCoreOnly, PackInstall, PackRepair}` dengan label `"Repair Game Files"`, `"Install Pack"`, `"Repair Pack"`.
  - Non-destructive manifest merge pada `VerifyCoreOnly | PackInstall | PackRepair` (nol obsolete pruning!).

- [ ] **Step 1: Write failing tests in `crates/game-downloader/tests/game_downloader.rs`**

Tambahkan test:
- `test_verify_core_only_preserves_installed_pack_files_and_components`: instalasi punya `.dolphin-manifest.json` dengan `selected_components = ["en-us"]` dan file `Audio/en.pck` di disk; menjalankan `GameDownloadMode::VerifyCoreOnly` (dengan plan hanya core `game.exe`) TIDAK menghapus `Audio/en.pck` dan tetap menjaga `selected_components = ["en-us"]` serta `Audio/en.pck` di `managed_files`.
- `test_pack_install_merges_into_existing_manifest_without_touching_core`: instalasi punya core `game.exe` di manifest; menjalankan `GameDownloadMode::PackInstall` dengan `selected_components = ["hd"]` dan plan hanya `hd.pak` menghasilkan manifest yang berisi keduanya (`game.exe` + `hd.pak`) dan `selected_components` berisi `"hd"` tanpa menghapus `game.exe`.

- [ ] **Step 2: Implement `VerifyCoreOnly`, `PackInstall`, `PackRepair` in `crates/game-downloader/src/lib.rs`**

- `prune_obsolete` tetap HANYA pada `matches!(mode, GameDownloadMode::Update | GameDownloadMode::VerifyRepair)`.
- Saat menyimpan `.dolphin-manifest.json` di akhir:
  - Untuk `VerifyCoreOnly | PackInstall | PackRepair`: baca `prev = load_managed_manifest(install_dir)`:
    - `merged_files`: mulai dari `prev.managed_files` (bila ada), tambahkan semua dari `managed_files` yang belum ada (dedup).
    - `merged_components`:
      - `VerifyCoreOnly` / `PackRepair`: gunakan `prev.selected_components` (fallback `selected_components.to_vec()` jika `prev` kosong).
      - `PackInstall`: union `prev.selected_components` + `selected_components` (case-insensitive dedup).
    - `manifest_version`: untuk `PackInstall`/`PackRepair`, pertahankan `prev.version` jika non-empty (atau `target_version`).

- [ ] **Step 3: Run tests & clippy for `dolphin-game-downloader`**

Run: `cargo test -p dolphin-game-downloader && cargo clippy -p dolphin-game-downloader --all-targets -- -D warnings`
Expected: PASS, 0 warnings.

---

### Task 5: Backend `verify_install(scope)` & `manage_optional_package(Install/Repair/Remove)` (Wave 3)

**Files:**
- Modify: `crates/backend-linux/src/lib.rs`
- Modify: `crates/backend-linux/src/ops/download_ops.rs`
- Modify: `crates/backend-linux/tests/linux_backend_e2e.rs`

**Interfaces:**
- Consumes:
  - `VerifyScope`, `OptionalPackAction` (Task 1)
  - `resolve_sophon_pack_only`, `resolve_kuro_pack_only` (Task 2)
  - `GameDownloadMode::{VerifyCoreOnly, PackInstall, PackRepair}` (Task 4)
- Produces:
  - `LinuxBackend::verify_install(&self, install_id: &str, scope: VerifyScope)`
  - `LinuxBackend::manage_optional_package(&self, install_id: &str, package_id: &str, action: OptionalPackAction)`

- [ ] **Step 1: Update `crates/backend-linux/src/lib.rs` trait impl**

Ganti `verify_install(&self, install_id: &str, scope: VerifyScope)` dan `manage_optional_package(&self, install_id: &str, package_id: &str, action: OptionalPackAction)`.

- [ ] **Step 2: Implement `verify_install_impl` & `manage_optional_package_impl` in `crates/backend-linux/src/ops/download_ops.rs`**

- `verify_install_impl(install_id, scope)`:
  - `VerifyScope::GameFilesOnly`: enqueue `GameDownloadMode::VerifyCoreOnly` dengan `selected_components = Vec::new()`.
  - `VerifyScope::GameAndOptionalPacks`: ambil `installed = normalize_optional_packages(&inst.game_id, &inst.selected_optional_packages)` (atau dari `.dolphin-manifest.json` jika non-empty, union/prefer `config.json`). Jika `installed.is_empty()`, kembalikan `Err(BackendError::Validation("Install at least one audio or quality pack before verifying with packs.".into()))`. Jika non-empty, enqueue `GameDownloadMode::VerifyRepair` dengan `installed`.
- `manage_optional_package_impl(install_id, package_id, action)`:
  - Normalisasi `pkg` (trim, reject empty; untuk `wuwa`, canonicalize `sd`/`hd`/`uhd` lowercase).
  - `OptionalPackAction::Install`:
    - Jika sudah ada di `inst.selected_optional_packages` (case-insensitive), return `Ok(())` (atau info toast sudah terinstall).
    - Enqueue `GameDownloadMode::PackInstall` dengan `vec![pkg]` (JANGAN tambahkan ke `inst.selected_optional_packages` sebelum `Completed` agar cancel aman!).
  - `OptionalPackAction::Repair`:
    - Validasi `pkg` ada di `inst.selected_optional_packages`; jika tidak, return `BackendError::Validation(...)`.
    - Enqueue `GameDownloadMode::PackRepair` dengan `vec![pkg]`.
  - `OptionalPackAction::Remove`:
    - Validasi `pkg` ada di `inst.selected_optional_packages` dan tidak ada active download job untuk `game:{install_id}` (return `BackendError::Validation("Cannot remove a pack while a download or repair is active for this game.".into())`).
    - Hitung `remaining`: semua pack di `inst.selected_optional_packages` kecuali `pkg` (case-insensitive).
    - Resolve daftar file milik `pkg` via `resolve_sophon_pack_only` / `resolve_kuro_pack_only` DAN daftar file yang harus dilindungi via `resolve_sophon_release(&http, &spec, &remaining)` / `resolve_kuro_release(&http, &spec, &remaining)` (core + remaining packs).
    - Hapus dari disk setiap file di `pack_files` yang **tidak** ada di `protected_files` (dengan `validate_safe_relative_path`), lalu bersihkan subdirektori parent kosong di dalam `install_dir` (berhenti sebelum `install_dir`).
    - Perbarui `inst.selected_optional_packages = remaining`; untuk `wuwa`, jika `inst.settings.wuwa_quality` tidak lagi ada di `remaining`, fallback ke `highest_wuwa_quality_in(&remaining)`. Simpan `config.json` atomik.
    - Perbarui `.dolphin-manifest.json` bila ada: hapus `pkg` dari `selected_components` dan hapus file-file yang dihapus dari `managed_files`.
    - Emit `InstallSelected(details)` + `InstallSettingsUpdated(settings)` + info toast `"Removed pack successfully."`.
- Update `spawn_game_download_task_with_control`:
  - Saat me-resolve `DownloadPlan`:
    - `GameDownloadMode::PackInstall | GameDownloadMode::PackRepair` → panggil `resolve_sophon_pack_only` / `resolve_kuro_pack_only` dengan `selected_components[0]`.
    - `GameDownloadMode::VerifyCoreOnly` → panggil `resolve_sophon_release(..., &[])` / `resolve_kuro_release(..., &[])`.
    - Mode lain (`FreshInstall`, `Update`, `VerifyRepair`) → seperti sekarang.
  - Saat `DownloadJobOutcome::Completed`:
    - Pada `PackInstall`: tambahkan `selected_components` ke `inst.selected_optional_packages` (dinormalisasi), untuk `wuwa` bila `inst.settings.wuwa_quality.is_empty()` set `highest_wuwa_quality_in(&inst.selected_optional_packages)`, persist `config.json`, emit `LibrarySynced` + `InstallSelected` + `InstallSettingsUpdated`.
    - Pada `VerifyCoreOnly` & `PackRepair`: **jangan** mengubah `inst.selected_optional_packages` (tetap pertahankan)!

- [ ] **Step 3: Update & add E2E tests in `crates/backend-linux/tests/linux_backend_e2e.rs`**

- Perbarui pemanggil `verify_install` & `update_optional_packages` lama ke API baru.
- Tambah/verifikasi E2E tests:
  - `VerifyScope::GameFilesOnly` memverifikasi file core tanpa menghapus file pack yang terinstall.
  - `VerifyScope::GameAndOptionalPacks` menolak saat pack kosong dan sukses saat pack terinstall.
  - `OptionalPackAction::Install` hanya mengunduh pack tersebut & menambahkannya ke `selected_optional_packages` setelah selesai.
  - `OptionalPackAction::Repair` memperbaiki file pack yang rusak tanpa menyentuh file core.
  - `OptionalPackAction::Remove` menghapus file pack secara instan, melindungi file core & pack lain, serta melakukan fallback `wuwa_quality`.

- [ ] **Step 4: Run tests & clippy for `dolphin-backend-linux`**

Run: `cargo test -p dolphin-backend-linux && cargo clippy -p dolphin-backend-linux --all-targets -- -D warnings`
Expected: PASS, 0 warnings.

---

### Task 6: Manage Tab Per-Pack Buttons, Dual File Integrity Buttons, Removal Confirmation, & `Open Folder` Layout Fix (Wave 3)

**Files:**
- Modify: `ui/src/popups/game_settings/tabs/manage_tab.rs`
- Modify: `ui/src/popups/game_settings/mod.rs`
- Modify: `ui/src/popups/game_settings/actions.rs`
- Modify: `ui/tests/common/mod.rs`

**Interfaces:**
- Consumes:
  - `VerifyScope`, `OptionalPackAction` (Task 1)
  - Updated `GameSettingsController` (`pending_pack_removal`, `can_verify_with_optional_packs`, `sync_installed_optional_packages`) (Task 3)
  - `LauncherBackend::{verify_install(id, scope), manage_optional_package(id, pkg, action)}` (Task 1 & 5)
- Produces:
  - Kartu `File Integrity` dengan 2 tombol: `Repair Game Files Only` & `Repair Game + Audio/Quality` (disabled saat tidak ada pack terinstall).
  - Kartu `Optional Packs (Audio / Quality)` tanpa `Apply & Sync Packs`, dengan tombol per-pack `[Repair]` + merah `[Remove]` (saat `Installed`) atau `[Install]` (saat `Not Installed`) + dialog konfirmasi hapus pack.
  - Layout kartu `Open Game Installation Directory` & `Game Prefix Data Location` tidak pernah memotong tombol `Open Folder` keluar kotak.

- [ ] **Step 1: Update `ui/src/popups/game_settings/tabs/manage_tab.rs`**

- **Kartu `File Integrity`:**
  - Susun header + baris 2 tombol rapi (`flex_wrap()` atau stacked di bawah judul agar 2 tombol tidak sempit/overflow):
    - `Button::secondary("Repair Game Files Only").size(ButtonSize::Sm).tone(ButtonTone::Blue)` → `this.verify_files(VerifyScope::GameFilesOnly, cx)`
    - `Button::secondary("Repair Game + Audio/Quality").size(ButtonSize::Sm).tone(ButtonTone::Primary).disabled(!has_installed_packs)` → `this.verify_files(VerifyScope::GameAndOptionalPacks, cx)` (dan bila `!has_installed_packs`, boleh tambahkan subteks kecil `"Install at least one audio or quality pack to enable full pack repair."`).
- **Kartu `Optional Packs (Audio / Quality)`:**
  - Hapus tombol `Apply & Sync Packs` dan checkbox `[x]`/`[ ]`.
  - Per pack dalam `self.ctrl.available_optional_packages`:
    - Kiri (`.flex_1().min_w_0().flex().items_center().gap(t.scale.space_xs())`):
      - Label pack (`pkg.label`, `t.colors.text_primary`, `t.typography.sm()`)
      - Badge status: hijau `"Installed"` (`t.colors.success`) bila `is_installed`, merah `"Not Installed"` (`t.colors.danger`) bila `!is_installed`
      - Ukuran pack (`format_bytes(pkg.download_size_bytes)`, `t.colors.text_muted`, `t.typography.xs()`)
    - Kanan (`.flex_shrink_0().flex().items_center().gap(t.scale.space_xs())`):
      - Bila `is_installed`:
        - `Button::secondary("Repair").id(...).size(ButtonSize::Sm).tone(ButtonTone::Blue)` → `this.repair_optional_pack(&pkg_id, cx)`
        - `Button::danger("Remove").id(...).size(ButtonSize::Sm)` (atau `Button::secondary("Remove").tone(ButtonTone::Danger)`) → `this.request_remove_optional_pack(&pkg_id, &pkg_label, cx)`
      - Bila `!is_installed`:
        - `Button::primary("Install").id(...).size(ButtonSize::Sm)` → `this.install_optional_pack(&pkg_id, cx)`
- **Fix layout `Open Game Installation Directory` & `Game Prefix Data Location`:**
  - Pada container teks kiri kedua kartu tersebut: tambahkan `.flex_1().min_w_0().overflow_hidden()` dan pada elemen path tambahkan `.truncate()` (serta `gap(t.scale.space_md())` di row induk).
  - Pada wrapper tombol `Open Folder` (keduanya): bungkus atau beri `.flex_shrink_0()` sehingga tombol tidak pernah terdorong keluar batas kotak meski path sangat panjang!

- [ ] **Step 2: Update `ui/src/popups/game_settings/mod.rs` & `actions.rs`**

- Di `mod.rs`:
  - Saat `library` berubah (`cx.observe(&library, ...)`), sinkronkan `installed_optional_packages` dari `details.selected_optional_packages` dan `active_wuwa_quality` dari `settings.wuwa_quality` untuk `self.ctrl.install_id` aktif agar badge `Installed`/`Not Installed` & radio tab `Launch` langsung update begitu `Install` selesai atau `Remove` berhasil!
  - Tambahkan dialog konfirmasi overlay untuk `self.ctrl.pending_pack_removal` (`Remove <Label>?`, tombol `Cancel` & `Remove`, dengan `.occlude()`, stop mouse propagation, dan `Esc` cancel).
  - Pada `close()`: bersihkan juga `self.ctrl.pending_pack_removal = None`.
- Di `actions.rs`:
  - Hapus `toggle_optional_package` & `apply_optional_packages`.
  - Update `verify_files(&mut self, scope: VerifyScope, cx: &mut Context<Self>)`.
  - Tambah `install_optional_pack`, `repair_optional_pack`, `request_remove_optional_pack`, `cancel_remove_optional_pack`, `confirm_remove_optional_pack` (semua memakai `backend.manage_optional_package(...)`).
  - Update `confirm_wuwa_quality_download` (tab Launch WuWa) agar memanggil `backend.manage_optional_package(&id, tier, OptionalPackAction::Install)` diikuti `backend.update_install_setting(...)` (tidak lagi memanggil `update_optional_packages`).
- Di `ui/tests/common/mod.rs`: sesuaikan mock `LauncherBackend` untuk `verify_install(id, scope)` dan `manage_optional_package(id, pkg, action)`.

- [ ] **Step 3: Run tests & clippy for `dolphin-ui`**

Run: `cargo test -p dolphin-ui && cargo clippy -p dolphin-ui --all-targets -- -D warnings`
Expected: PASS, 0 warnings.

---

### Task 7: Final Verification (`gemini-4-neon-high` Verifier), Release Build, Commit, & Install (Wave 4)

**Files:**
- Read-only audit across entire workspace (`git diff`, spec compliance, Review Focus, dead-code grep).

- [ ] **Step 1: Superpowers Code Review & Dead-Code Audit**
  - Grep `Apply & Sync Packs|update_optional_packages|apply_optional_packages` di `app/ crates/ ui/ components/` → 0 match!
  - Verifikasi seluruh 5 poin Review Focus + `static_token_audit`.
- [ ] **Step 2: Fresh Full Workspace Verification**
  - Run: `cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`
  - Expected: 0 warnings, 0 failures.
- [ ] **Step 3: Release Build, Commit, & Install**
  - Run: `cargo build --release -p dolphin-launcher`
  - Commit bersih di `main` (termasuk spec & plan, **JANGAN `git push`**).
  - Install ke `/usr/local/bin/dolphin-launcher` dan verifikasi `sha256sum` identik.
