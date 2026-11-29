# GitHub Actions Release `dolphin-proton` & Auto-Updater di `dolphin-launcher` Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Menyediakan pipeline rilis otomatis GitHub Actions di `dolphin-proton` (`latest.json` + `.tar.zst` + `.sha256`) dan integrasi penuh auto-check, auto-download, notifikasi update, serta tombol Update & Repair di `dolphin-launcher` dengan lokasi Proton portable atau di sebelah `default_prefix_dir`.

**Architecture:** Di `dolphin-proton`, menambahkan `scripts/generate-release-manifest.sh` dan `.github/workflows/release.yml` (runner `ubuntu-24.04`, tag tervalidasi terhadap `versions.env`). Di `dolphin-launcher`, memperluas `NativeProtonStatus` (`ProtonHealth`, `ProtonOperationState`, `externally_managed`), `LauncherBackend` (3 method baru), `StartupSyncCache` (TTL 6 jam + anti-spam toast), `dolphin-game-launcher` (resolusi portable aman / sebelah prefix + deep integrity check + ordered version compare), `dolphin-backend-linux` (`proton_ops.rs` dengan HTTP Range resume, SHA256, ekstraksi atomik, dan hook startup/`SetupScreen`), serta kartu manajemen & badge update di `ui/src/dynamic_island/`.

**Tech Stack:** Rust (GPUI, `tokio`, `reqwest`, `zstd`, `tar`, `sha2`, `serde`, `serde_json`), Bash, GitHub Actions (`ubuntu-24.04`).

**Spec:** `/home/budicuy/Dokumen/PROJEK/dolphin-launcher/docs/superpowers/specs/2026-11-26-dolphin-proton-release-and-auto-updater-design.md`

## Global Constraints

- Nol crate besar baru di `dolphin-launcher/Cargo.toml` (pakai `tokio`, `reqwest`, `zstd`, `tar`, `sha2` yang sudah ada).
- Tidak pernah merusak atau menyentuh prefix/save game (`prefixes/`, `SHARED/pfx`) saat Install, Update, maupun Repair.
- Tidak pernah push ke remote git tanpa instruksi pengguna.
- Mode portable `<exe_dir>/Dolphin-Proton` dilarang aktif di `/usr/bin`, `/usr/local/bin`, `/bin`, `/sbin`, `~/.local/bin`, `~/.cargo/bin`, atau `*/target/{debug,release}*` kecuali `DOLPHIN_PORTABLE=1`; selain mode portable selalu di sebelah `default_prefix_dir`.
- Seluruh operasi download/extract wajib atomik (staging + validasi mendalam sebelum swap symlink `current`) dan dites deterministik dengan mock HTTP server lokal (`tokio::net::TcpListener`).
- Startup UI tidak boleh terblokir oleh network request.

## Review Focus

1. **Writable `exe_dir` di `~/.local/bin` atau `target/debug/`:** `is_portable_exe_dir` wajib mengembalikan `false` untuk `target/debug`, `target/release`, `~/.local/bin`, `/usr/local/bin` agar `cargo run` dan instalasi user standar tidak menumpahkan Proton ke direktori binary (dites di Task 3).
2. **Download gagal / SHA256 mismatch / arsip korup saat instalasi lama sudah ada:** Instalasi aktif di `current` wajib tetap utuh dan tidak tergantikan, file `.part`/`.staging` dibersihkan, dan `operation` berubah ke `Failed(<pesan jelas>)` (dites di Task 4).
3. **First-run `SetupScreen` (`setup_completed == false`):** `bootstrap()` tidak boleh auto-download sebelum user menyelesaikan `SetupScreen`; begitu `update_global_settings(setup_completed: true)` dipanggil, auto-download langsung menyasar lokasi sebelah `default_prefix_dir` yang dipilih user (dites di Task 4).
4. **Build lokal lebih baru vs rilis GitHub lama:** `is_version_newer("dolphin-proton-11.0-20261126", "dolphin-proton-11.0-20261125")` wajib `false` (tidak memicu nag downgrade) dan `is_version_newer("dolphin-proton-11.0-20261125", "dolphin-proton-11.0-20261201")` wajib `true` (dites di Task 3).
5. **Concurrency & game-running guard + `DOLPHIN_PROTON_PATH` read-only:** `install_or_update_proton` dan `repair_proton` wajib ditolak saat `RunningState != Idle`, saat operasi lain masih berjalan, atau saat `DOLPHIN_PROTON_PATH` aktif (dites di Task 4 & Task 5).

---

### Task 1: `dolphin-proton` Release Manifest Generator & GitHub Actions Workflow

**Repo:** `/home/budicuy/Dokumen/PROJEK/dolphin-proton`
**Files:**
- Create: `scripts/generate-release-manifest.sh`
- Create: `.github/workflows/release.yml`
- Modify: `tests/packaging_smoke.sh`

**Interfaces:**
- Produces:
  - `scripts/generate-release-manifest.sh --tarball <path> --tag <v...> [--repo budicuy/dolphin-proton] [--out-dir <dir>] [--release-notes <text>]` menghasilkan `<asset>.sha256` dan `latest.json` (schema v1 sesuai Section 4.1 spec).
  - `.github/workflows/release.yml` (push tag `v*` + `workflow_dispatch`, validasi tag vs `versions.env`, build `ubuntu-24.04`, `cargo test`, `build.sh`, `package-runner.sh`, `packaging_smoke.sh`, ELF audit, `generate-release-manifest.sh`, publish via `softprops/action-gh-release@v2`).

- [ ] **Step 1: Perbarui `tests/packaging_smoke.sh` lebih dulu (TDD) agar memanggil `scripts/generate-release-manifest.sh` dan memvalidasi `latest.json` + `.sha256`**

Assert: `schema_version == 1`, `version == DOLPHIN_PROTON_VERSION`, `tag == v${DOLPHIN_PROTON_VERSION#dolphin-proton-}`, `sha256` cocok 64 hex dengan `sha256sum` tarball, `size_bytes > 0`, `download_url` mengandung `budicuy/dolphin-proton/releases/download/`.

- [ ] **Step 2: Jalankan `bash tests/packaging_smoke.sh` untuk memastikan gagal**

Run: `cd /home/budicuy/Dokumen/PROJEK/dolphin-proton && bash tests/packaging_smoke.sh`
Expected: FAIL karena `scripts/generate-release-manifest.sh` belum ada.

- [ ] **Step 3: Buat `scripts/generate-release-manifest.sh` (`chmod +x`) dan `.github/workflows/release.yml`**

- `scripts/generate-release-manifest.sh`: membaca `versions.env`, menghitung `sha256sum` & `stat -c%s` tarball, menulis `<asset>.sha256` dan `latest.json` valid via `python3` (atau `jq`/heredoc dengan proper JSON escaping via `python3 -c 'import json...'`).
- `.github/workflows/release.yml`: ikuti persis Section 4.1 spec (termasuk fail-fast tag check vs `v${DOLPHIN_PROTON_VERSION#dolphin-proton-}`, `ccache` + cargo cache, dan ELF audit `DT_NEEDED`).

- [ ] **Step 4: Verifikasi sintaks & jalankan smoke test**

Run:
```bash
cd /home/budicuy/Dokumen/PROJEK/dolphin-proton
bash -n scripts/generate-release-manifest.sh tests/packaging_smoke.sh
python3 -c 'import yaml; yaml.safe_load(open(".github/workflows/release.yml")); print("YAML_OK")' 2>/dev/null || python3 -c 's=open(".github/workflows/release.yml").read(); assert "softprops/action-gh-release" in s and "latest.json" in s; print("WORKFLOW_OK")'
bash tests/packaging_smoke.sh
```
Expected: PASS (`packaging_smoke.sh: ALL CHECKS PASSED`).

- [ ] **Step 5: Commit di `dolphin-proton`**

```bash
cd /home/budicuy/Dokumen/PROJEK/dolphin-proton
git add scripts/generate-release-manifest.sh .github/workflows/release.yml tests/packaging_smoke.sh
git commit -m "ci(release): add Ubuntu 24.04 GitHub Actions release workflow and latest.json manifest generator"
```

---

### Task 2: Domain Models, Backend API Trait, & `StartupSyncCache` Extension

**Repo:** `/home/budicuy/Dokumen/PROJEK/dolphin-launcher`
**Files:**
- Modify: `crates/domain/src/settings.rs`
- Modify: `crates/domain/src/lib.rs`
- Modify: `crates/backend-api/src/lib.rs`
- Modify: `crates/storage/src/fast_startup.rs`
- Modify: `crates/domain/tests/domain_models.rs`
- Modify: `crates/app-state/src/dispatcher.rs` (update struct literal test jika perlu)
- Modify: `ui/tests/common/mod.rs` (`StubBackend` + 3 method stub baru)
- Modify: `crates/backend-linux/src/lib.rs` (placeholder/routing awal untuk 3 method baru)

**Interfaces:**
- Produces:
  - `dolphin_domain::{ProtonHealth, ProtonOperationState, NativeProtonStatus}` (sesuai Section 4.2 spec, `#[derive(Debug, Clone, PartialEq, Eq, Default)]`).
  - `LauncherBackend::{check_proton_update, install_or_update_proton, repair_proton}`.
  - `StartupSyncCache::{should_sync_proton, mark_proton_synced, cached_proton_latest, should_notify_proton_update, mark_proton_notified}`.

- [ ] **Step 1: Tulis unit tests untuk `NativeProtonStatus` baru dan `StartupSyncCache` Proton TTL / anti-spam toast**

Tambahkan test di `crates/domain/tests/domain_models.rs` dan `crates/storage/src/fast_startup.rs` menguji default `ProtonHealth::NotInstalled`, `ProtonOperationState::Idle`, deserialisasi backward-compatible `StartupSyncState` JSON lama, TTL 6 jam `should_sync_proton`, dan `should_notify_proton_update` (hanya `true` sekali per versi baru).

- [ ] **Step 2: Implementasikan model domain, trait `LauncherBackend`, `StartupSyncCache`, dan stub sementara di `StubBackend`/`LinuxBackend`**

- [ ] **Step 3: Verifikasi workspace compile & test lulus**

Run: `cd /home/budicuy/Dokumen/PROJEK/dolphin-launcher && cargo test -p dolphin-domain -p dolphin-storage -p dolphin-app-state`
Expected: PASS.

- [ ] **Step 4: Commit**

```bash
cd /home/budicuy/Dokumen/PROJEK/dolphin-launcher
git add crates/domain crates/backend-api crates/storage crates/app-state ui/tests/common/mod.rs crates/backend-linux/src/lib.rs
git commit -m "feat(domain): extend NativeProtonStatus, backend API, and StartupSyncCache for Proton auto-updater"
```

---

### Task 3: Location Resolution, Deep Integrity Check, & Ordered Version Comparison (`crates/game-launcher`)

**Repo:** `/home/budicuy/Dokumen/PROJEK/dolphin-launcher`
**Files:**
- Modify: `crates/game-launcher/src/lib.rs`
- Modify: `crates/backend-linux/tests/linux_backend_e2e.rs` (lengkapi mock runner fixture agar memiliki file runtime wajib)
- Create: `crates/game-launcher/tests/proton_locator_and_integrity.rs`

**Interfaces:**
- Consumes: `dolphin_domain::{NativeProtonStatus, ProtonHealth, ProtonOperationState}`, `dolphin_storage::LinuxDirs`.
- Produces:
  - `pub const REQUIRED_PROTON_RUNTIME_FILES: &[&str]` (daftar 7 file kritis Section 4.3)
  - `pub fn is_portable_exe_dir(exe_dir: &Path, portable_env: Option<&str>) -> bool`
  - `pub fn resolve_proton_install_base(dirs: &LinuxDirs, default_prefix_dir: &str, exe_dir: Option<&Path>) -> PathBuf`
  - `pub fn is_version_newer(installed: &str, latest: &str) -> bool`
  - `pub fn validate_dolphin_proton_root_deep(root: &Path, externally_managed: bool) -> Result<(PathBuf, NativeProtonStatus), BackendError>`
  - `pub fn probe_dolphin_proton_for_settings(dirs: &LinuxDirs, default_prefix_dir: &str, exe_dir: Option<&Path>) -> NativeProtonStatus`
  - `pub fn resolve_dolphin_proton_root_for_settings(dirs: &LinuxDirs, default_prefix_dir: &str, exe_dir: Option<&Path>) -> Result<(PathBuf, NativeProtonStatus), BackendError>`
  - Mempertahankan wrapper `resolve_dolphin_proton_root(dirs)` & `probe_dolphin_proton(dirs)`.

- [ ] **Step 1: Tulis failing tests di `crates/game-launcher/tests/proton_locator_and_integrity.rs`**

Test:
1. `is_portable_exe_dir` menolak `/usr/bin`, `/usr/local/bin`, `~/.local/bin`, `.../target/debug`, `.../target/release`, dan menerima direktori writable dengan `.portable` atau folder `Dolphin-Proton` existing (atau `DOLPHIN_PORTABLE=1`).
2. `resolve_proton_install_base` menempatkan Proton di `<parent_default_prefix_dir>/runners/Dolphin-Proton` ketika `default_prefix_dir` custom diset (mis. `/games/Dolphin/prefixes` → `/games/Dolphin/runners/Dolphin-Proton`), dan di `dirs.runners_dir().join("Dolphin-Proton")` ketika kosong.
3. `is_version_newer`: `"dolphin-proton-11.0-20261125"` vs `"dolphin-proton-11.0-20261201"` → `true`; `"dolphin-proton-11.0-20261126"` vs `"dolphin-proton-11.0-20261125"` → `false`; equal → `false`.
4. `probe_dolphin_proton_for_settings` mengembalikan `ProtonHealth::Corrupted` dengan `issue_detail` menyebut file yang hilang ketika mis. `d3d12core.dll` dihapus, `ProtonHealth::Healthy` ketika semua file lengkap, dan `externally_managed = true` ketika `DOLPHIN_PROTON_PATH` atau `/usr/share/dolphin-proton` digunakan.

- [ ] **Step 2: Jalankan test untuk memastikan gagal**

Run: `cd /home/budicuy/Dokumen/PROJEK/dolphin-launcher && cargo test -p dolphin-game-launcher --test proton_locator_and_integrity`
Expected: FAIL.

- [ ] **Step 3: Implementasikan fungsi di `crates/game-launcher/src/lib.rs` dan perbarui fixture `linux_backend_e2e.rs`**

- [ ] **Step 4: Jalankan test `dolphin-game-launcher` & `dolphin-backend-linux`**

Run: `cd /home/budicuy/Dokumen/PROJEK/dolphin-launcher && cargo test -p dolphin-game-launcher -p dolphin-backend-linux`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
cd /home/budicuy/Dokumen/PROJEK/dolphin-launcher
git add crates/game-launcher crates/backend-linux/tests/linux_backend_e2e.rs
git commit -m "feat(game-launcher): add portable/prefix-sibling Proton locator, deep integrity check, and version comparator"
```

---

### Task 4: Atomic Download, HTTP Range Resume, SHA256, Repair, & Startup/Setup Orchestration (`crates/backend-linux`)

**Repo:** `/home/budicuy/Dokumen/PROJEK/dolphin-launcher`
**Files:**
- Create: `crates/backend-linux/src/ops/proton_ops.rs`
- Modify: `crates/backend-linux/src/ops/mod.rs`
- Modify: `crates/backend-linux/src/lib.rs` (tambah `proton_op_in_progress: AtomicBool`, `proton_status: Mutex<NativeProtonStatus>`, routing 3 method baru)
- Modify: `crates/backend-linux/src/ops/library_ops.rs` (hook startup deferred check/auto-download menghormati `setup_completed` & `StartupSyncCache`)
- Modify: `crates/backend-linux/src/ops/runner_prefix_ops.rs` (re-probe saat `default_prefix_dir` berubah + auto-download saat `setup_completed: false -> true`)
- Modify: `crates/backend-linux/src/ops/launch_ops.rs` (pakai `resolve_dolphin_proton_root_for_settings` dengan `default_prefix_dir`)
- Create: `crates/backend-linux/tests/proton_updater_e2e.rs`

**Interfaces:**
- Consumes: `dolphin_game_launcher::{resolve_proton_install_base, probe_dolphin_proton_for_settings, validate_dolphin_proton_root_deep, is_version_newer}`, `dolphin_storage::StartupSyncCache`, `reqwest`, `sha2`, `zstd`, `tar`.
- Produces:
  - Implementasi penuh `check_proton_update`, `install_or_update_proton`, `repair_proton` di `LinuxBackend`.
  - Klasifikasi error ramah pengguna dalam Bahasa Indonesia (`classify_proton_error`).

- [ ] **Step 1: Tulis failing integration tests di `crates/backend-linux/tests/proton_updater_e2e.rs` dengan mock HTTP server lokal (`tokio::net::TcpListener`)**

Test wajib mencakup:
1. Fresh install download dari mock server `latest.json` + `.tar.zst` → verifikasi SHA256 → ekstrak atomik → symlink `current` aktif di sebelah `default_prefix_dir` → `ProtonHealth::Healthy`, prefix `SHARED/pfx` utuh.
2. HTTP Range resume (`206 Partial Content`) dari file `.part` yang sudah ada separuh → selesai & SHA256 valid.
3. SHA256 mismatch → instalasi aktif lama di `current` TIDAK rusak, `.part` dihapus, status `Operation::Failed` menyebut SHA256.
4. Mode `repair_proton()` membersihkan `.part` lama, mengunduh ulang bersih, memulihkan file `d3d12core.dll` yang hilang tanpa menyentuh `SHARED/pfx`.
5. Update detection & non-downgrade (`latest > installed` → `update_available = true`, toast hanya sekali per versi di `StartupSyncCache`; `installed > latest` → `update_available = false`).
6. First-run defer (`setup_completed == false` tidak auto-download di `bootstrap()`, baru auto-download setelah `update_global_settings(setup_completed: true)` ke sebelah `default_prefix_dir` pilihan user).
7. Guard `RunningState::Running` menolak Update/Repair & `DOLPHIN_PROTON_PATH` menolak modifikasi.

- [ ] **Step 2: Jalankan test untuk memastikan gagal**

Run: `cd /home/budicuy/Dokumen/PROJEK/dolphin-launcher && cargo test -p dolphin-backend-linux --test proton_updater_e2e`
Expected: FAIL.

- [ ] **Step 3: Implementasikan `proton_ops.rs` dan hubungkan ke `lib.rs`, `library_ops.rs`, `runner_prefix_ops.rs`, `launch_ops.rs`**

- Pastikan setiap error path mereset `proton_op_in_progress` menggunakan RAII guard (`struct AtomicFlagGuard`).
- Pastikan test `linux_backend_e2e` & `startup_profile` tetap lulus bersih (tidak melakukan network call ke GitHub saat test; atur `DOLPHIN_PROTON_NO_AUTO_DOWNLOAD=1` di test yang tidak menggunakan mock server jika diperlukan).

- [ ] **Step 4: Jalankan seluruh test `dolphin-backend-linux`**

Run: `cd /home/budicuy/Dokumen/PROJEK/dolphin-launcher && cargo test -p dolphin-backend-linux`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
cd /home/budicuy/Dokumen/PROJEK/dolphin-launcher
git add crates/backend-linux
git commit -m "feat(backend-linux): add atomic Dolphin Proton auto-downloader, updater, repair, and startup sync"
```

---

### Task 5: Settings UI `Dolphin Proton` Card, Dynamic Island Update Badge, & `SetupScreen` Hint

**Repo:** `/home/budicuy/Dokumen/PROJEK/dolphin-launcher`
**Files:**
- Modify: `ui/src/dynamic_island/panels/settings_panel/mod.rs` (handler async `check_proton_update`, `install_or_update_proton`, `repair_proton`)
- Modify: `ui/src/dynamic_island/panels/settings_panel/sections.rs` (kartu `Dolphin Proton` lengkap dengan status badge, versi, path, progress bar, banner error/corrupted, tombol Cek Update / Install / Update / Repair)
- Modify: `ui/src/dynamic_island/mod.rs` (indikator update/perhatian di tab `IslandMenuTab::Settings`)
- Modify: `ui/src/setup_screen/mod.rs` (tampilkan info auto-download setelah setup ketika belum terpasang)
- Modify: `ui/tests/island_panels.rs` (tambah test UI verifikasi kartu `Dolphin Proton`, tombol Repair/Update, dan badge Dynamic Island)

**Interfaces:**
- Consumes: `SessionEntity.native_proton`, `LauncherBackend::{check_proton_update, install_or_update_proton, repair_proton}`.
- Produces: UI reaktif di panel Settings & Dynamic Island untuk seluruh status `ProtonHealth` & `ProtonOperationState`.

- [ ] **Step 1: Tulis/tambah test UI di `ui/tests/island_panels.rs` (memverifikasi state kartu & pemanggilan backend)**

- [ ] **Step 2: Implementasikan kartu `Dolphin Proton` di `settings_panel/`, badge di `dynamic_island/mod.rs`, dan catatan di `setup_screen/mod.rs`**

- Pastikan saat `operation` aktif (`Checking`/`Downloading`/`Verifying`/`Extracting`), atau `running_state != RunningState::Idle`, atau `externally_managed && env override`, tombol aksi nonaktif dengan label/tooltip jelas.
- Pastikan saat `health == Corrupted` atau `operation == Failed(msg)`, banner error merah menampilkan `issue_detail` / `msg` dan tombol **Repair** terlihat jelas.

- [ ] **Step 3: Jalankan test UI & seluruh workspace test**

Run: `cd /home/budicuy/Dokumen/PROJEK/dolphin-launcher && cargo test --workspace`
Expected: PASS, 0 error.

- [ ] **Step 4: Commit**

```bash
cd /home/budicuy/Dokumen/PROJEK/dolphin-launcher
git add ui
git commit -m "feat(ui): add Dolphin Proton status card, Update/Repair controls, and update badge in Settings"
```

---

### Task 6: Cross-Repo Final Build & Live Verification

**Repos:** `/home/budicuy/Dokumen/PROJEK/dolphin-proton` & `/home/budicuy/Dokumen/PROJEK/dolphin-launcher`

- [ ] **Step 1: Verifikasi akhir `dolphin-proton`**

Run:
```bash
cd /home/budicuy/Dokumen/PROJEK/dolphin-proton
cargo test
bash tests/packaging_smoke.sh
git status -sb
```
Expected: 32/32 PASS, `packaging_smoke.sh: ALL CHECKS PASSED` (termasuk verifikasi `latest.json` & `.sha256`), working tree clean.

- [ ] **Step 2: Verifikasi akhir `dolphin-launcher` (`cargo test --workspace` + release build)**

Run:
```bash
cd /home/budicuy/Dokumen/PROJEK/dolphin-launcher
cargo test --workspace
cargo build --release -p dolphin-launcher
git status -sb
```
Expected: Seluruh test workspace PASS, binary release `target/release/dolphin-launcher` ter-build bersih, working tree clean (tidak menyentuh `SHARED/pfx` maupun config user).
