# Beta Release & Changelog Redesign Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Gunakan **Swarm-driven (`gemini-4-hydrogen-low` + verifier `gemini-4-neon-high`)** sebagai mode eksekusi default sesuai aturan workspace (atau `superpowers:subagent-driven-development` / `superpowers:executing-plans` jika pengguna memilih lain). Setiap langkah menggunakan checkbox (`- [ ]`).

**Goal:** Mengganti channel `Rolling` menjadi `Beta` di seluruh Dolphin Launcher, menerapkan pola rilis berversi bertanggal (`Dolphin-Launcher-x86_64-v0.1.0-YYYYMMDD.tar.gz`) via GitHub Releases API dengan tie-break tanggal, mereset `CHANGELOG.md` ke `0.1.0` Public Beta, dan membersihkan rilis `rolling` lama.

**Architecture:** `UpdateChannel` direfaktor menjadi `Beta` (default) & `Stable` dengan alias backward-compatible `"rolling" -> Beta` pada domain, storage, `meta.json`, dan `install.sh`. `crates/self-updater` dan `scripts/install.sh` memilih manifest `beta.json` terbaru dari GitHub Releases API berdasarkan `(SemVer tertinggi, published_at terbaru)`, sementara `evaluate_update` membandingkan versi dalam 3 lapis (`SemVer -> release_date YYYYMMDD -> commit_sha + published_at`) untuk mendukung rilis ulang bertanggal baru tanpa *self-update loop* atau downgrade.

**Tech Stack:** Rust workspace (`dolphin-domain`, `dolphin-storage`, `dolphin-launcher-settings`, `dolphin-app-state`, `dolphin-self-updater`, `dolphin-backend-linux`, `dolphin-ui` / GPUI), POSIX `sh` + `tar`/`gzip` (tanpa `zstd`), GitHub Actions (`.github/workflows/release.yml`), GitHub CLI (`gh`).

**Spec:** `docs/superpowers/specs/2026-11-30-beta-release-and-changelog-redesign-design.md`

## Global Constraints

- Format arsip wajib `.tar.gz` tanpa dependensi `zstd`: `Dolphin-Launcher-x86_64-<TAG>-<YYYYMMDD>.tar.gz`, checksum `<arsip>.sha256`, manifest `beta.json` (Beta) atau `latest.json` (Stable).
- Judul rilis GitHub Beta wajib `Dolphin Launcher <TAG> (Beta)` dengan flag `Pre-release`; rilis Stable `Dolphin Launcher <TAG>` dengan flag `Latest`.
- Seluruh URL updater (Releases API, manifest `beta.json`/`latest.json`, `download_url`) wajib HTTPS kecuali loopback `127.0.0.1`/`localhost` saat override env test aktif (`DOLPHIN_UPDATE_MANIFEST_URL` atau `DOLPHIN_UPDATE_RELEASES_API_URL`).
- Request ke GitHub Releases API wajib mengirim header `User-Agent` dan `Accept: application/vnd.github+json`.
- Nilai lama `"rolling"` pada `config.json`, `meta.json`, `DOLPHIN_BUILD_CHANNEL`, dan `--channel rolling` di `scripts/install.sh` wajib tetap terbaca mulus sebagai `Beta` tanpa error maupun peringatan palsu *channel switch*.
- CI hanya berjalan pada `push: tags: ['v*']` dan `workflow_dispatch` (bukan `push: branches: [main]`), memvalidasi base `X.Y.Z` tag terhadap `Cargo.toml`, menyinkronkan `DOLPHIN_BUILD_DATE` & `DOLPHIN_BUILD_TIMESTAMP` ke `package-release.sh`, dan pada `overwrite_existing: true` menggeser Git tag ke `GITHUB_SHA` serta membersihkan aset lama sebelum upload 3 aset baru.
- `CHANGELOG.md` wajib mengikuti *Keep a Changelog 1.1.0* dan aturan `no-ai-slop` (nol kata terlarang, nol em-dash).
- Ruang lingkup terbatas pada repo `dolphin-launcher` (tidak menyentuh `dolphin-web`).

## Review Focus

1. **Rilis ulang versi sama dengan selisih waktu build-vs-package (anti *self-update loop*):** Build `0.1.0` commit `aaaa1111` pada `20261130` (`built_at: 2026-11-30T10:00:00Z`) dibanding manifest `0.1.0` commit sama `aaaa1111` pada `20261130` (`published_at: 2026-11-30T10:03:00Z`) harus mengembalikan `update_available: false` — dipin di Task 2.
2. **Payload GitHub Releases API berisi draft, rilis Stable non-prerelease, dan dua pre-release `v0.1.0` dengan tanggal berbeda:** Baik `crates/self-updater` maupun `scripts/install.sh` (jalur `python3` dan fallback `awk`) harus mengabaikan draft/non-prerelease dan memilih `beta.json` dengan `(SemVer tertinggi, published_at terbaru)` — dipin di Task 2 dan Task 4.
3. **Asset `browser_download_url` non-HTTPS dari GitHub Releases API:** `fetch_manifest` wajib menolak URL `http://example.com/...` ketika override env tidak aktif, agar kompromi/respon buruk tidak pernah men-downgrade transport — dipin di Task 2.
4. **Migrasi instalasi lama (`config.json` `"update_channel": "rolling"`, `meta.json` `"channel": "rolling"`, binary `DOLPHIN_BUILD_CHANNEL=rolling`):** Semua harus otomatis terpetakan ke `UpdateChannel::Beta` dengan `is_channel_switch: false` — dipin di Task 1 dan Task 2.
5. **Validasi tag mismatch & pembersihan `overwrite_existing` di CI + ekstraksi blok `## [0.1.0]`:** Tag `v0.2.0` saat `Cargo.toml` masih `0.1.0` harus gagal cepat, dan ekstraktor `CHANGELOG.md` harus menghasilkan catatan rilis `0.1.0` yang non-kosong — dipin di Task 4 dan Task 5.

---

## Pembagian Wave & Kepemilikan File (Non-Overlapping)

- **Wave 1:** Task 1 (`crates/domain`, `crates/storage`, `crates/launcher-settings`, `crates/app-state`)
- **Wave 2 (paralel):**
  - Task 2 (`crates/self-updater`, `crates/backend-linux/tests/app_updater_e2e.rs`)
  - Task 3 (`ui/src/dynamic_island/panels/settings_panel/`, `ui/src/gamepad_mode/settings_panel.rs`)
  - Task 4 (`scripts/package-release.sh`, `scripts/install.sh`, `scripts/test_install_sandbox.sh`, `.github/workflows/release.yml`)
  - Task 5 (`CHANGELOG.md` + pembersihan GitHub Release/tag `rolling` setelah verifikasi)

---

### Task 1: Migrasi Channel `Beta` di Domain, Storage, Launcher Settings, & App State

**Files:**
- Modify: `crates/domain/src/settings.rs:195-228,305,470-491`
- Modify: `crates/storage/src/store.rs:56-80,195-205,680-710`
- Modify: `crates/launcher-settings/src/lib.rs:686-735`
- Modify: `crates/app-state/src/dispatcher.rs:540-560`

**Interfaces:**
- Consumes: none
- Produces:
  - `dolphin_domain::UpdateChannel::{Beta, Stable}` dengan `#[default] Beta`, `as_str() -> "beta" | "stable"`, `label() -> "Beta" | "Stable"`, `from_str_lossy("beta" | "rolling") -> Some(Beta)`, `from_str_lossy("stable") -> Some(Stable)`.
  - `dolphin_storage::PersistedUpdateChannel::{Stable, Beta}` dengan `#[serde(alias = "rolling")]` pada `Beta`, dan `PersistedGlobalSettings::to_domain()` fallback ke `UpdateChannel::Beta`.

- [ ] **Step 1: Tulis/perbarui failing tests di `crates/domain`, `crates/storage`, `crates/launcher-settings`, dan `crates/app-state`**

Tambahkan dan perbarui assertion berikut:
```rust
// crates/domain/src/settings.rs (unit test)
assert_eq!(UpdateChannel::default(), UpdateChannel::Beta);
assert_eq!(GlobalSettings::default().update_channel, UpdateChannel::Beta);
assert_eq!(UpdateChannel::from_str_lossy("beta"), Some(UpdateChannel::Beta));
assert_eq!(UpdateChannel::from_str_lossy("rolling"), Some(UpdateChannel::Beta));
assert_eq!(UpdateChannel::from_str_lossy(" STABLE "), Some(UpdateChannel::Stable));
assert_eq!(UpdateChannel::from_str_lossy("nightly"), None);
assert_eq!(UpdateChannel::Beta.as_str(), "beta");
assert_eq!(UpdateChannel::Beta.label(), "Beta");
assert_eq!(UpdateChannel::Stable.as_str(), "stable");
assert_eq!(UpdateChannel::Stable.label(), "Stable");

// crates/storage/src/store.rs (unit test)
// 1) Deserialisasi JSON legacy `{"update_channel":"rolling"}` menghasilkan `PersistedUpdateChannel::Beta` dan serialisasi ulang menulis `"beta"`.
// 2) `PersistedGlobalSettings::default().to_domain().update_channel == UpdateChannel::Beta`.
```
Perbarui juga test di `crates/launcher-settings/src/lib.rs:686-735` (default `Beta`, ganti ke `Stable`) dan `crates/app-state/src/dispatcher.rs:545-550` (`UpdateChannel::Beta`, `"0.1.0"`, `"Beta build"`).

- [ ] **Step 2: Jalankan test untuk memastikan gagal sebelum implementasi**

Run: `cargo test -p dolphin-domain -p dolphin-storage -p dolphin-launcher-settings -p dolphin-app-state --no-fail-fast`  
Expected: FAIL (variant `Beta` belum ada / default masih `Stable`).

- [ ] **Step 3: Implementasikan perubahan `UpdateChannel` dan `PersistedUpdateChannel`**

- Di `crates/domain/src/settings.rs`: ubah `UpdateChannel` menjadi `#[default] Beta` dan `Stable`; perbarui `as_str`, `label`, `from_str_lossy` (terima `"beta" | "rolling" => Some(Self::Beta)`), serta `GlobalSettings::default().update_channel = UpdateChannel::Beta`.
- Di `crates/storage/src/store.rs`: ubah `PersistedUpdateChannel::Rolling` menjadi `#[serde(alias = "rolling")] Beta`, perbarui `From` impls, dan ubah fallback `.unwrap_or(UpdateChannel::Beta)` pada `to_domain()`.

- [ ] **Step 4: Jalankan test keempat crate untuk verifikasi hijau**

Run: `cargo test -p dolphin-domain -p dolphin-storage -p dolphin-launcher-settings -p dolphin-app-state --no-fail-fast`  
Expected: PASS (0 failures).

- [ ] **Step 5: Commit**

```bash
git add crates/domain/src/settings.rs crates/storage/src/store.rs crates/launcher-settings/src/lib.rs crates/app-state/src/dispatcher.rs
git commit -m "feat(domain,storage): replace Rolling update channel with Beta and rolling serde alias"
```

---

### Task 2: Self-Updater GitHub Releases API Selector, Evaluasi 3-Lapis Beta, & E2E Backend

**Files:**
- Modify: `crates/self-updater/src/version.rs`
- Modify: `crates/self-updater/src/manifest.rs`
- Modify: `crates/self-updater/src/lib.rs`
- Modify: `crates/self-updater/tests/updater_integration.rs`
- Modify: `crates/backend-linux/tests/app_updater_e2e.rs`

**Interfaces:**
- Consumes: `dolphin_domain::UpdateChannel::{Beta, Stable}` dari Task 1.
- Produces:
  - `ReleaseManifest.release_date: String` (`#[serde(default)]`).
  - `BuildInfo.release_date: &'static str` (dari `option_env!("DOLPHIN_BUILD_DATE").unwrap_or("")`).
  - `pub(crate) struct SemVer` + `pub(crate) fn SemVer::parse(raw: &str) -> Option<Self>` di `version.rs`, dipakai ulang oleh `manifest.rs`.
  - `pub fn resolve_releases_api_url() -> Result<String, BackendError>` dan `pub async fn fetch_manifest(client: &reqwest::Client, channel: UpdateChannel) -> Result<ReleaseManifest, BackendError>` di `manifest.rs` (diekspos lewat `lib.rs`).
  - `pub struct GitHubRelease` / `pub struct GitHubReleaseAsset` & fungsi murni `pub fn select_latest_beta_manifest_url(releases: &[GitHubRelease]) -> Option<String>` di `manifest.rs`.

- [ ] **Step 1: Tulis failing tests di `crates/self-updater/tests/updater_integration.rs` dan `crates/backend-linux/tests/app_updater_e2e.rs`**

Tambahkan test yang mempin seluruh aturan spec & Review Focus #1–#4:
1. `beta_same_version_newer_date_triggers_update`: `BuildInfo { version: "0.1.0", commit: "aaaa1111", channel: "beta", built_at: "2026-11-30T10:00:00Z", release_date: "20261130" }` vs manifest `0.1.0`, `release_date: "20261201"`, `published_at: "2026-12-01T08:00:00Z"` → `update_available == true, is_channel_switch == false`.
2. `beta_same_version_same_commit_and_date_prevents_self_update_loop`: manifest dengan `commit: "aaaa1111"`, `release_date: "20261130"`, `published_at: "2026-11-30T10:03:00Z"` (3 menit lebih baru di hari sama) → `update_available == false`.
3. `beta_same_version_same_date_newer_commit_updates_and_older_does_not_downgrade`: commit berbeda dengan `published_at >= built_at` → `true`; commit berbeda dengan `published_at < built_at` atau `release_date < cur_date` → `false`; SemVer lebih rendah (`0.1.0` vs lokal `0.2.0`) → `false`.
4. `legacy_rolling_binary_on_beta_channel_has_no_spurious_channel_switch`: `BuildInfo { channel: "rolling", version: "0.1.0-rolling.aaaa1111", ... }` pada `UpdateChannel::Beta` terhadap manifest `0.1.0` → `update_available == true, is_channel_switch == false` (sementara target `UpdateChannel::Stable` → `is_channel_switch == true`).
5. `select_latest_beta_manifest_url_ignores_draft_and_stable_and_breaks_ties_by_published_at`: payload berisi 1 draft prerelease `v9.9.9`, 1 non-prerelease `v1.0.0`, 2 prerelease `v0.1.0` (`2026-11-30T01:00:00Z` vs `2026-12-01T01:00:00Z`), dan 1 prerelease `v0.1.0` tanpa aset `beta.json` → memilih URL `beta.json` milik `2026-12-01T01:00:00Z`.
6. `fetch_manifest_beta_uses_releases_api_with_headers_and_rejects_non_https_asset_url`: mock HTTP server lokal via `DOLPHIN_UPDATE_RELEASES_API_URL` memverifikasi header `User-Agent` + `Accept: application/vnd.github+json` lalu mengembalikan `beta.json` valid; plus test penolakan URL asset `http://example.com/beta.json` (non-loopback) dengan `BackendError::Validation`.
7. Di `crates/backend-linux/tests/app_updater_e2e.rs`: ganti `UpdateChannel::Rolling` → `UpdateChannel::Beta`, dan tambah test `meta.json` legacy `"channel": "rolling"` terbaca sebagai `UpdateChannel::Beta` pada bootstrap.

- [ ] **Step 2: Jalankan test untuk verifikasi gagal sebelum implementasi**

Run: `cargo test -p dolphin-self-updater -p dolphin-backend-linux --test updater_integration --test app_updater_e2e --no-fail-fast`  
Expected: FAIL (simbol `release_date`, `resolve_releases_api_url`, `select_latest_beta_manifest_url` belum ada / enum `Rolling` sudah diganti).

- [ ] **Step 3: Implementasikan `version.rs`, `manifest.rs`, dan re-export di `lib.rs`**

- `crates/self-updater/src/version.rs`:
  - Ubah `SemVer` dan `SemVer::parse` menjadi `pub(crate)`.
  - Tambah field `pub release_date: &'static str` di `BuildInfo` (`option_env!("DOLPHIN_BUILD_DATE").unwrap_or("")`).
  - Tambah helper `normalize_managed_channel(raw: &str) -> Option<&'static str>` (`"stable" => Some("stable")`, `"beta" | "rolling" => Some("beta")`, `_ => None`) dan `extract_yyyymmdd(explicit_date: &str, iso_timestamp: &str) -> Option<&str>` (atau `Option<String>` 8 digit `YYYYMMDD` yang divalidasi `chars().all(|c| c.is_ascii_digit())`).
  - Implementasikan logika 3-lapis `UpdateChannel::Beta` di `evaluate_update` sesuai Spec §5.2 (SemVer → `YYYYMMDD` → `commit_sha` + `published_at` anti-loop & no-downgrade).
- `crates/self-updater/src/manifest.rs`:
  - Tambah `#[serde(default)] pub release_date: String` pada `ReleaseManifest`.
  - Tambah `GitHubRelease` (`tag_name`, `draft`, `prerelease`, `published_at`, `assets`) & `GitHubReleaseAsset` (`name`, `browser_download_url`).
  - Implementasikan `resolve_releases_api_url()`, `select_latest_beta_manifest_url()`, dan perbarui `resolve_manifest_url(channel)` + `fetch_manifest(client, channel)`:
    - Jika `DOLPHIN_UPDATE_MANIFEST_URL` aktif → fetch langsung ke URL override tersebut (bypass API).
    - Jika `UpdateChannel::Stable` → fetch `https://github.com/{repo}/releases/latest/download/latest.json`.
    - Jika `UpdateChannel::Beta` → fetch daftar rilis dari `resolve_releases_api_url()` dengan `User-Agent: format!("dolphin-launcher/{}", BuildInfo::current().version)` dan `Accept: application/vnd.github+json`, pilih URL `beta.json` via `select_latest_beta_manifest_url`, validasi `validate_url(&asset_url, releases_api_override_active(), "Manifest URL")`, lalu fetch & validasi `ReleaseManifest`.
    - Pada `validate_manifest`: izinkan loopback `download_url` jika `manifest_override_active() || releases_api_override_active()`.
- `crates/self-updater/src/lib.rs`: re-export `GitHubRelease`, `GitHubReleaseAsset`, `resolve_releases_api_url`, `select_latest_beta_manifest_url`.

- [ ] **Step 4: Jalankan test `dolphin-self-updater` dan `app_updater_e2e`**

Run: `cargo test -p dolphin-self-updater --no-fail-fast && cargo test -p dolphin-backend-linux --test app_updater_e2e --no-fail-fast`  
Expected: PASS (0 failures).

- [ ] **Step 5: Commit**

```bash
git add crates/self-updater/ crates/backend-linux/tests/app_updater_e2e.rs
git commit -m "feat(self-updater): resolve Beta releases via GitHub API with date tie-breaking and anti-loop checks"
```

---

### Task 3: Pembaruan UI Pengaturan Channel `Beta` (Desktop Dynamic Island & Gamepad Mode)

**Files:**
- Modify: `ui/src/dynamic_island/panels/settings_panel/mod.rs:48-50,370-374,602-610,995-1002,1720-1850`
- Modify: `ui/src/dynamic_island/panels/settings_panel/sections.rs:810-855`
- Modify: `ui/src/gamepad_mode/settings_panel.rs:672-684,785-795,1225-1234,2685-2745,3840-4000`

**Interfaces:**
- Consumes: `dolphin_domain::UpdateChannel::{Beta, Stable}` dari Task 1.
- Produces:
  - `SettingsPanelFocusTarget::UpdateChannelBeta` & `UpdateChannelStable` di Desktop Settings panel.
  - Label UI konsisten: `"Beta"`, `"Stable"`, `"Switch to Beta & Restart"`, `"Switch to Stable & Restart"`.
  - Urutan pil di Desktop & Gamepad Mode: **`Beta` (kiri) | `Stable` (kanan)**, sehingga dari default `Beta`, navigasi `Right` / `delta > 0` berpindah ke `Stable` dan `Left` / `delta < 0` kembali ke `Beta`.

- [ ] **Step 1: Perbarui unit & headless GPUI tests di Desktop dan Gamepad Settings panel**

- Di `ui/src/dynamic_island/panels/settings_panel/mod.rs`: ganti referensi `UpdateChannelRolling` → `UpdateChannelBeta`, `"Switch to Rolling & Restart"` → `"Switch to Beta & Restart"`, dan pada headless test (yang mulai dari default `Beta`) ubah toggle uji menjadi `panel.set_update_channel(UpdateChannel::Stable, cx)` dan assert patch `Some(UpdateChannel::Stable)`.
- Di `ui/src/gamepad_mode/settings_panel.rs`: ganti `"Switch to Rolling & Restart"` → `"Switch to Beta & Restart"`, dan pada headless test (mulai dari default `Beta`) tekan `Right` → assert `UpdateChannel::Stable` & patch `Some(UpdateChannel::Stable)`.

- [ ] **Step 2: Jalankan test `dolphin-ui` untuk memastikan gagal sebelum perubahan kode UI**

Run: `cargo test -p dolphin-ui --lib settings_panel --no-fail-fast`  
Expected: FAIL (referensi `UpdateChannel::Rolling` / `UpdateChannelRolling` tidak lagi cocok).

- [ ] **Step 3: Perbarui implementasi Desktop & Gamepad Settings UI**

- `ui/src/dynamic_island/panels/settings_panel/mod.rs`: rename `UpdateChannelRolling` → `UpdateChannelBeta`, urutkan baris fokus `[UpdateChannelBeta, UpdateChannelStable]`, perbarui `activate_focused_target` dan `app_update_action_label`.
- `ui/src/dynamic_island/panels/settings_panel/sections.rs`: render tombol `"Beta"` (`id: "settings_update_channel_beta"`, `focus_update_channel_beta`) lalu `"Stable"`, dan perbarui deskripsi teks jika masih menyebut `"Rolling"`.
- `ui/src/gamepad_mode/settings_panel.rs`: perbarui `step_row` (`delta < 0 => Beta`, `delta > 0 => Stable`), `activate_row` toggle `Beta <-> Stable`, `app_update_install_label` (`"Switch to Beta & Restart"`), urutan array pil `[UpdateChannel::Beta, UpdateChannel::Stable]`, dan subtitle `"Beta or Stable releases"`.

- [ ] **Step 4: Jalankan seluruh test `dolphin-ui` (termasuk token audit & gamepad mode UI)**

Run: `cargo test -p dolphin-ui --no-fail-fast`  
Expected: PASS (0 failures, termasuk `static_token_audit_has_no_literal_colors_or_standalone_px_outside_tokens`).

- [ ] **Step 5: Commit**

```bash
git add ui/src/dynamic_island/panels/settings_panel/mod.rs ui/src/dynamic_island/panels/settings_panel/sections.rs ui/src/gamepad_mode/settings_panel.rs
git commit -m "feat(ui): switch Desktop and Gamepad Settings update channel labels from Rolling to Beta"
```

---

### Task 4: Skrip Packaging, Installer POSIX (`install.sh`), Sandbox Test, & GitHub Actions Workflow

**Files:**
- Modify: `scripts/package-release.sh`
- Modify: `scripts/install.sh`
- Modify: `scripts/test_install_sandbox.sh`
- Modify: `.github/workflows/release.yml`

**Interfaces:**
- Consumes: Kontrak manifest `ReleaseManifest` (`schema_version: 1`, `channel: "beta" | "stable"`, `release_date: "YYYYMMDD"`, `published_at`, `download_url`, `sha256`, `asset_name`) dari Task 2.
- Produces:
  - `scripts/package-release.sh`: menerima `--channel <beta|stable>`, `--date <YYYYMMDD>` (opsional), `--published-at <ISO8601>` (opsional); menghasilkan `Dolphin-Launcher-x86_64-${TAG}-${RELEASE_DATE}.tar.gz`, `<arsip>.sha256`, dan `beta.json` / `latest.json`.
  - `scripts/install.sh`: default `CHANNEL=beta`, menerima `--channel beta|stable` (+ alias `--channel rolling` → `beta`), mendukung `DOLPHIN_RELEASES_API_URL`, memilih `beta.json` terbaru via `python3` → `jq` → POSIX `awk` fallback (tanpa `zstd`).
  - `.github/workflows/release.yml`: trigger `push: tags: ['v*']` + `workflow_dispatch`, validasi tag vs `Cargo.toml`, sinkronisasi `DOLPHIN_BUILD_DATE`/`DOLPHIN_BUILD_TIMESTAMP`, ekstraksi `CHANGELOG.md`, dan `overwrite_existing: true` (force-update Git tag + hapus aset lama + upload 3 aset baru).

- [ ] **Step 1: Perbarui `scripts/test_install_sandbox.sh` dengan skenario uji baru (gagal dulu)**

Tambahkan pengujian di `scripts/test_install_sandbox.sh`:
1. Panggil `scripts/package-release.sh --channel beta --version 0.1.0 --tag v0.1.0 --date 20261130 --published-at 2026-11-30T10:00:00Z ...` dan pastikan output berupa `Dolphin-Launcher-x86_64-v0.1.0-20261130.tar.gz`, `Dolphin-Launcher-x86_64-v0.1.0-20261130.tar.gz.sha256`, dan `beta.json` berisi `"release_date": "20261130"` & `"channel": "beta"`.
2. Jalankan `DOLPHIN_BUNDLE_PATH=... DOLPHIN_CHANNEL=rolling sh scripts/install.sh` dan pastikan `meta.json` menulis `"channel": "beta"`.
3. Jalankan mock HTTP server lokal (`python3 -m http.server` atau mini Python HTTP server) via `DOLPHIN_RELEASES_API_URL` berisi 4 rilis (draft `v9.9.9`, stable `v1.0.0`, prerelease `v0.1.0` `2026-11-30T01:00:00Z`, prerelease `v0.1.0` `2026-12-01T01:00:00Z`) dan uji `scripts/install.sh --channel beta` **dua kali**: sekali normal (`python3` aktif) dan sekali memaksa fallback POSIX `awk` (mis. env `DOLPHIN_INSTALLER_FORCE_AWK=1`) — keduanya wajib memilih arsip `20261201` dan lolos verifikasi SHA-256.

- [ ] **Step 2: Jalankan sandbox test untuk memastikan gagal sebelum implementasi**

Run: `sh scripts/test_install_sandbox.sh`  
Expected: FAIL (`--channel beta` / `--date` belum didukung).

- [ ] **Step 3: Implementasikan `scripts/package-release.sh`, `scripts/install.sh`, dan `.github/workflows/release.yml`**

- **`scripts/package-release.sh`:**
  - Tambah parsing `--date` (validasi 8 digit `YYYYMMDD`, default `date -u +%Y%m%d`) dan `--published-at` (default `date -u +"%Y-%m-%dT%H:%M:%SZ"`).
  - Ubah `--channel`: `stable) MANIFEST_NAME="latest.json" ;; beta) MANIFEST_NAME="beta.json" ;;`.
  - Ubah `ASSET_NAME="Dolphin-Launcher-x86_64-${TAG}-${RELEASE_DATE}.tar.gz"` dan tulis checksum ke `"$OUT_DIR/${ASSET_NAME}.sha256"`.
  - Tulis `release_date=$RELEASE_DATE` ke `VERSION.txt` dan `"release_date": "$ESC_DATE"` ke manifest JSON.
- **`scripts/install.sh`:**
  - Ubah default `CHANNEL="${DOLPHIN_CHANNEL:-beta}"`, tambah `RELEASES_API_URL="${DOLPHIN_RELEASES_API_URL:-}"`.
  - Alias `rolling` → `beta` (cetak info `Note: channel "rolling" is now "beta".`), tolak channel selain `beta|stable`.
  - Tambah helper `download_github_api()` yang menyertakan `-H "User-Agent: dolphin-launcher-installer"` dan `-H "Accept: application/vnd.github+json"` (baik `curl` maupun `wget --header`).
  - Tambah helper `resolve_beta_manifest_url()` yang membaca JSON dari `RELEASES_API_URL` (default `https://api.github.com/repos/${REPO}/releases?per_page=20`) dan memilih `browser_download_url` aset `beta.json` terbaik `(SemVer tertinggi, published_at terbaru)` dari rilis non-draft `prerelease == true` (urutan: `python3`, lalu `jq`, lalu fallback POSIX `awk`; dukung `DOLPHIN_INSTALLER_FORCE_AWK=1` untuk uji jalur `awk`).
- **`.github/workflows/release.yml`:**
  - Hapus `push: branches: [main]` dan `paths-ignore`; sisakan `push: tags: ['v*']` dan `workflow_dispatch` (`channel`: `beta` [default] / `stable`, `tag`: string opsional, `release_date`: string opsional, `overwrite_existing`: boolean default `false`).
  - Step `Resolve release metadata`:
    - Ambil `PKG_VER` dari `[workspace.package]` di `Cargo.toml`.
    - Pada `workflow_dispatch`, jika `tag` kosong → `TAG="v${PKG_VER}"`. Validasi `TAG` berawalan `v` dan base SemVer `X.Y.Z` (sebelum `-`) sama persis dengan `PKG_VER` (gagal cepat bila tidak cocok).
    - Pada `push` tag `v*`: jika `TAG` cocok `v0.*` atau mengandung `-` (pre-release suffix) → `CHANNEL="beta"`, selain itu → `CHANNEL="stable"`.
    - Tetapkan `RELEASE_DATE` (validasi 8 digit `YYYYMMDD` jika diisi manual, default `date -u +%Y%m%d`), `BUILD_TIMESTAMP=$(date -u +"%Y-%m-%dT%H:%M:%SZ")`, `BUILD_VERSION="${TAG#v}"`.
    - Ekspor `DOLPHIN_BUILD_CHANNEL`, `DOLPHIN_BUILD_VERSION`, `DOLPHIN_BUILD_COMMIT`, `DOLPHIN_BUILD_DATE`, `DOLPHIN_BUILD_TIMESTAMP` ke `$GITHUB_ENV`.
  - Step `Package`: teruskan `--date "${{ steps.meta.outputs.release_date }}"` dan `--published-at "${{ steps.meta.outputs.published_at }}"` ke `scripts/package-release.sh`.
  - Step `Extract release notes from CHANGELOG.md`: jalankan skrip Python yang mengekstrak blok `## [<ver>]` dari `CHANGELOG.md` ke `dist/RELEASE_NOTES.md`.
  - Step `Publish GitHub Release`:
    - Judul: `Dolphin Launcher $TAG (Beta)` + `--prerelease` untuk `beta`; `Dolphin Launcher $TAG` + `--latest` untuk `stable`.
    - Jika `gh release view "$TAG"` sudah ada:
      - Bila `OVERWRITE != "true"` → fail fast.
      - Bila `OVERWRITE == "true"` → `git tag -f "$TAG" "${GITHUB_SHA}"` && `git push --force origin "refs/tags/$TAG"`, hapus seluruh aset lama pada `$TAG` via `gh release view "$TAG" --json assets --jq '.assets[].name'` + `gh release delete-asset "$TAG" "$asset" --yes`, lalu upload 3 aset baru (`dist/Dolphin-Launcher-x86_64-${TAG}-${RELEASE_DATE}.tar.gz`, `.sha256`, dan `beta.json`/`latest.json`) dan `gh release edit "$TAG"` (judul, flag `--prerelease`/`--latest`, `--notes-file dist/RELEASE_NOTES.md`).
    - Jika belum ada → `gh release create "$TAG"` dengan 3 aset baru, `--title`, `--notes-file dist/RELEASE_NOTES.md`, dan `--prerelease` / `--latest`.

- [ ] **Step 4: Verifikasi sintaks shell, YAML, dan jalankan sandbox test penuh**

Run:
```bash
sh -n scripts/package-release.sh scripts/install.sh scripts/test_install_sandbox.sh
python3 -c 'import yaml; yaml.safe_load(open(".github/workflows/release.yml"))'
sh scripts/test_install_sandbox.sh
```
Expected: Exit 0 pada semua perintah, seluruh assertion sandbox (termasuk jalur `python3` dan `awk`) lulus.

- [ ] **Step 5: Commit**

```bash
git add scripts/package-release.sh scripts/install.sh scripts/test_install_sandbox.sh .github/workflows/release.yml
git commit -m "feat(release): adopt versioned dated Beta releases, GitHub API installer, and CHANGELOG extraction"
```

---

### Task 5: Reset `CHANGELOG.md` ke `0.1.0` Public Beta & Pembersihan GitHub Release `rolling` Lama

**Files:**
- Modify: `CHANGELOG.md`

**Interfaces:**
- Consumes: Format ekstraksi blok `## [<ver>]` dari `.github/workflows/release.yml` (Task 4).
- Produces: `CHANGELOG.md` perdana `## [0.1.0] - 2026-11-30` (Keep a Changelog 1.1.0, bebas AI-slop) dan repo GitHub `budicuy/dolphin-launcher` bersih tanpa rilis/tag `rolling`.

- [ ] **Step 1: Tulis ulang `CHANGELOG.md` bersih untuk `## [0.1.0] - 2026-11-30`**

Struktur wajib mengikuti pola `dolphin-proton/CHANGELOG.md`:
- Header `# Changelog` + rujukan *Keep a Changelog 1.1.0* & *Semantic Versioning 2.0.0*.
- Heading `## [0.1.0] - 2026-11-30`.
- Paragraf pembuka: `First public beta release of Dolphin Launcher, a native Linux desktop and gamepad-first game launcher built in Rust and GPUI.`
- Sub-bagian di bawah `### Added`:
  - `#### Core Launcher and UI`
  - `#### Supported Official Games and Unified CDN`
  - `#### Local Games and Custom Artwork`
  - `#### Proton, Wine Prefixes, and Self-Updater`
- Bagian `### Requirements` (64-bit Linux `glibc >= 2.35`, Vulkan-capable GPU, Wayland/X11 desktop).
- Audit manual terhadap `no-ai-slop`: pastikan nol em-dash (`—`), nol kata terlarang (`delve`, `robust`, `streamline`, `leverage`, dll.), ringkas, konkret, dan faktual.

- [ ] **Step 2: Verifikasi ekstraksi release notes & audit `no-ai-slop`**

Run:
```bash
python3 - CHANGELOG.md v0.1.0 <<'PY'
import re, sys
text = open(sys.argv[1], encoding="utf-8").read()
assert "\u2014" not in text, "em-dash found in CHANGELOG.md"
ver = sys.argv[2].lstrip("v")
m = re.search(rf"^## \[{re.escape(ver)}\][^\n]*\n(.*?)(?=^## \[|\Z)", text, re.M | re.S)
assert m, f"Missing section for {ver}"
body = m.group(1).strip()
assert "First public beta release" in body
assert len(body) > 200
print(f"Extracted {len(body)} chars cleanly for v{ver}")
PY
```
Expected: `Extracted <N> chars cleanly for v0.1.0` dengan exit 0.

- [ ] **Step 3: Commit `CHANGELOG.md`**

```bash
git add CHANGELOG.md
git commit -m "docs: reset CHANGELOG.md for 0.1.0 first public beta release"
```

- [ ] **Step 4: Hapus GitHub Release & tag `rolling` lama (sesuai permintaan eksplisit pengguna)**

Run:
```bash
gh release delete rolling -R budicuy/dolphin-launcher --yes --cleanup-tag
git tag -d rolling 2>/dev/null || true
gh release list -R budicuy/dolphin-launcher
```
Expected: Rilis `rolling` terhapus bersama remote tag `rolling`, dan `gh release list` tidak lagi menampilkan rilis `rolling`.

---

## Verifikasi Akhir Menyeluruh (Oleh Verifier `gemini-4-neon-high`)

Setelah Task 1–5 selesai:
1. `cargo test --workspace --no-fail-fast` → seluruh suite lulus, 0 failures.
2. `cargo clippy --workspace --all-targets -- -D warnings` → 0 warnings.
3. `sh scripts/test_install_sandbox.sh` → lulus penuh (jalur `python3` & `awk`, alias `rolling`, penamaan `Dolphin-Launcher-x86_64-v0.1.0-YYYYMMDD.tar.gz`).
4. `git grep -i 'rolling'` di luar alias backward-compatibility (`from_str_lossy`, `serde(alias = "rolling")`, `normalize_managed_channel`, `--channel rolling` alias di `install.sh`, dan test migrasi alias) → 0 sisa `Rolling` usang.
5. Audit `CHANGELOG.md` (nol em-dash, ekstraksi `v0.1.0` sukses) & `gh release list -R budicuy/dolphin-launcher` (bersih dari `rolling`).
