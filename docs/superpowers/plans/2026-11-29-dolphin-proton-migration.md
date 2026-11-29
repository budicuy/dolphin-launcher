# Dolphin Proton Full Migration Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Eksekusi dengan Swarm-driven (`gemini-4-hydrogen-medium` implementer paralel + verifier `gemini-4-neon-high`). Langkah menggunakan sintaks checkbox (`- [ ]`).

**Goal:** Memigrasikan seluruh komponen, kode, skrip, CI, packaging, UI, dokumentasi, instalasi lokal, dan repo GitHub runtime Proton menjadi **Dolphin Proton** (`budicuy/dolphin-proton`) secara sinkron lintas dua repositori hingga **0 baris tersisa** dari nama brand lama tanpa allowlist apa pun, lalu menerbitkan rilis `v11.0-20261129` lewat GitHub Actions.

**Architecture:** Wave 1 berjalan 3 arah paralel non-overlapping: Task 1 memigrasi penuh repo Proton (kode Rust, skrip, CI, `PKGBUILD`, `versions.env`, docs), Task 2 memigrasi kode Rust & UI di `dolphin-launcher` (`game-launcher`, `backend-linux`, `storage`, `domain`, `app-state`, `backend-api`, `ui`), dan Task 3 membersihkan seluruh 21 file + 2 nama file `docs/superpowers/` di `dolphin-launcher`. Wave 2 menjalankan Final Verifier (`gemini-4-neon-high`) di kedua repo secara segar. Wave 3 melakukan migrasi lokal runner (`643 MB` zero-redownload + binary Rust `proton` lokal), rename repo GitHub & folder lokal, push `dolphin-launcher`, dan push tag `v11.0-20261129` pada `budicuy/dolphin-proton`.

**Tech Stack:** Rust (edition 2024), Bash/POSIX `sh`, Arch `PKGBUILD`, GitHub Actions (`ubuntu-24.04`), `gh` CLI.

**Spec:** `docs/superpowers/specs/2026-11-29-dolphin-proton-migration-design.md`

## Global Constraints

- **Unified naming across both repos:** UI/display name `"Dolphin Proton"`, runner directory `runners/Dolphin-Proton`, system path `/usr/share/dolphin-proton`, metadata file `dolphin-native.json`, package/repo/tag prefix `dolphin-proton` (`budicuy/dolphin-proton`), version `DOLPHIN_PROTON_VERSION=dolphin-proton-11.0-20261129` (tag `v11.0-20261129`), env vars `DOLPHIN_PROTON_MANIFEST_URL`, `DOLPHIN_PROTON_PATH`, `DOLPHIN_PROTON_NO_AUTO_DOWNLOAD`, `DOLPHIN_MARCH`.
- **Absolute Zero-Leak Gate (NO allowlist):** Seluruh file tracked (termasuk `Cargo.lock` & `docs/superpowers/`) dan seluruh nama file di kedua repositori wajib memiliki **0 kemunculan** nama brand lama.
- **Zero C/C++ patch regressions:** Tidak memodifikasi logika patch Wine/DXVK/VKD3D-Proton/NVAPI (hanya komentar di `helpers/steam_shim.c` bila menyebut brand lama).
- **Zero new external Cargo dependencies** di kedua repo.
- **Quality gate:** `cargo clippy --all-targets -- -D warnings` dan `cargo test` lulus 100% di kedua repo.

## Review Focus

1. **Sinkronisasi kontrak `dolphin-native.json` antara repo Proton dan `dolphin-launcher`:** Field JSON (`schema_version`, `runner_mode`, `requires_steamrt`, `name`, `version`, `arch`, `components`) yang ditulis oleh `scripts/package-runner.sh` & dibaca oleh `src/config.rs` di repo Proton wajib 100% cocok dengan parser/validator di `crates/game-launcher/src/lib.rs` dan `crates/backend-linux/src/ops/proton_ops.rs` (diuji di Task 1 & Task 2).
2. **Validasi tag rilis `v11.0-20261129` terhadap `versions.env` di `.github/workflows/release.yml`:** `EXPECTED_TAG="v${DOLPHIN_PROTON_VERSION#dolphin-proton-}"` wajib tepat menghasilkan `v11.0-20261129` agar workflow tidak gagal di step validasi tag (diuji di Task 1).
3. **Absolute Zero-Leak lintas 2 repo (termasuk `Cargo.lock` dan nama file `docs/superpowers/`):** Memastikan tidak ada satu pun file atau teks tersisa dari nama brand lama di kedua repo (diuji di Task 1, 2, 3, & Verifier).
4. **Kompatibilitas lokal pasca-migrasi `runners/Dolphin-Proton` (`643 MB`):** Binary `proton` di dalam runner lokal wajib diganti hasil build terbaru dari `dolphin-proton` supaya `src/config.rs` membaca `dolphin-native.json` dan `dolphin-launcher` mendeteksi status `Healthy` tanpa download ulang (diverifikasi di Task 4).
5. **Validitas syntax seluruh script Bash & workflow CI repo Proton:** `bash -n` pada semua file `scripts/*.sh` dan `tests/packaging_smoke.sh`, serta validasi struktural YAML `.github/workflows/release.yml` (diuji di Task 1 & Verifier).

---

### Task 1: Full Migration of Proton Repository (`/home/budicuy/Dokumen/PROJEK/<legacy-proton-repo>`)

**Files:**
- Modify: `Cargo.toml`, `Cargo.lock` (regenerasi via `cargo test`), `versions.env` (`DOLPHIN_PROTON_VERSION=dolphin-proton-11.0-20261129`)
- Modify: `src/{main.rs,config.rs,rules.rs,prefix.rs,runtime.rs,doctor.rs}`
- Modify: `tests/{rules_and_runtime.rs,phase3_portability.rs,prefix_manager.rs,runtime_and_cli.rs,config_and_overrides.rs,packaging_smoke.sh}`
- Modify: `scripts/{package-runner.sh,install-local.sh,build-wine.sh,generate-release-manifest.sh,common.sh,build.sh}`
- Modify: `.github/workflows/release.yml`, `packaging/arch/PKGBUILD`, `helpers/steam_shim.c` (komentar saja), `README.md`
- Rename & Modify: seluruh file di `docs/superpowers/{specs,plans}/` yang mengandung nama brand lama

**Interfaces:**
- Produces:
  - Crate/bin: `dolphin-proton` (`dolphin_proton`)
  - Metadata file: `dolphin-native.json` (`"name": "Dolphin Proton"`, `"version": "${DOLPHIN_PROTON_VERSION}"`)
  - `versions.env`: `DOLPHIN_PROTON_VERSION=dolphin-proton-11.0-20261129`
  - `scripts/generate-release-manifest.sh`: default repo `budicuy/dolphin-proton`, menghasilkan `latest.json` dengan `asset_name: "dolphin-proton-11.0-20261129.tar.zst"` & `download_url: "https://github.com/budicuy/dolphin-proton/releases/download/v11.0-20261129/dolphin-proton-11.0-20261129.tar.zst"`.
  - `.github/workflows/release.yml`: `"Release Dolphin Proton"`, judul rilis `"Dolphin Proton ${{ env.RELEASE_TAG }}"`, `EXPECTED_TAG="v${DOLPHIN_PROTON_VERSION#dolphin-proton-}"`.

- [ ] **Step 1: Migrasi `Cargo.toml`, `versions.env`, `src/**`, `tests/**`, `scripts/**`, `helpers/steam_shim.c`, `packaging/arch/PKGBUILD`, `.github/workflows/release.yml`, `README.md`, dan `docs/superpowers/**` (termasuk rename file docs)**
- [ ] **Step 2: Jalankan verifikasi repo Proton**
  - `cargo clippy --all-targets -- -D warnings`
  - `cargo test`
  - `bash -n scripts/*.sh tests/packaging_smoke.sh`
  - Verifikasi zero-leak `rg` & `find` (0 baris termasuk `Cargo.lock`)!

---

### Task 2: Migrate All Proton References in `dolphin-launcher` Rust Code & UI

**Files:**
- Modify: `crates/game-launcher/{src/lib.rs,tests/proton_locator_and_integrity.rs,tests/launch_plan.rs}`
- Modify: `crates/backend-linux/{src/lib.rs,src/ops/proton_ops.rs,src/ops/launch_ops.rs,src/ops/library_ops.rs,src/ops/runner_prefix_ops.rs,tests/proton_updater_e2e.rs,tests/linux_backend_e2e.rs,tests/startup_profile.rs}`
- Modify: `crates/storage/{src/paths.rs,src/fast_startup.rs,tests/storage_ops.rs}`
- Modify: `crates/domain/{src/settings.rs,tests/domain_models.rs}`
- Modify: `crates/app-state/src/dispatcher.rs`
- Modify: `crates/backend-api/src/lib.rs`
- Modify: `ui/src/{setup_screen/mod.rs,dynamic_island/panels/settings_panel/mod.rs,dynamic_island/panels/settings_panel/sections.rs,gamepad_mode/settings_panel.rs}`
- Modify: `ui/tests/{common/mod.rs,island_panels.rs,reactive_gpui.rs,store_and_assets.rs}`

**Interfaces:**
- Consumes: kontrak `dolphin-native.json` & `budicuy/dolphin-proton` (Task 1).
- Produces:
  - `DEFAULT_PROTON_MANIFEST_URL = "https://github.com/budicuy/dolphin-proton/releases/latest/download/latest.json"`
  - `SYSTEM_DOLPHIN_PROTON_ROOT = "/usr/share/dolphin-proton"`
  - Env vars: `DOLPHIN_PROTON_MANIFEST_URL`, `DOLPHIN_PROTON_PATH`, `DOLPHIN_PROTON_NO_AUTO_DOWNLOAD`
  - Runner path: `runners_dir().join("Dolphin-Proton")`
  - Metadata file: `dolphin-native.json`
  - Functions: `validate_dolphin_proton_root`, `validate_dolphin_proton_root_deep`, `resolve_dolphin_proton_root`, `resolve_dolphin_proton_root_with_candidates`, `resolve_dolphin_proton_root_for_settings`, `probe_dolphin_proton`, `probe_dolphin_proton_for_settings`
  - UI labels & toasts: `"Dolphin Proton"`.

- [ ] **Step 1: Migrasi simbol, path, env vars, URL, metadata `dolphin-native.json`, label UI `"Dolphin Proton"`, dan seluruh unit/integration tests**
- [ ] **Step 2: Jalankan verifikasi kode `dolphin-launcher`**
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo test --workspace`
  - Zero-leak `rg` pada `crates/ ui/ app/ components/` (0 baris)!

---

### Task 3: Migrate Remaining Proton Docs in `dolphin-launcher/docs/superpowers/`

**Files:**
- Rename & Modify: `docs/superpowers/specs/2026-11-26-<legacy>-proton-release-and-auto-updater-design.md` → `docs/superpowers/specs/2026-11-26-dolphin-proton-release-and-auto-updater-design.md`
- Rename & Modify: `docs/superpowers/plans/2026-11-26-<legacy>-proton-release-and-auto-updater.md` → `docs/superpowers/plans/2026-11-26-dolphin-proton-release-and-auto-updater.md`
- Modify: 19 file `.md` lainnya di `docs/superpowers/{specs,plans}/` yang masih memuat referensi Proton lama (termasuk membuat deskriptif referensi historis di `2026-11-29-dolphin-launcher-full-migration*.md`)

**Interfaces:**
- Produces: **0 baris mutlak** pada `rg` dan `find` lintas seluruh `/home/budicuy/Dokumen/PROJEK/dolphin-launcher` tanpa allowlist apa pun.

- [ ] **Step 1: Rename 2 file spec/plan Proton dan bersihkan seluruh 21 file `docs/superpowers/` ke Dolphin Proton / `dolphin-proton` / `dolphin-native.json` / `DOLPHIN_PROTON_*`**
- [ ] **Step 2: Jalankan verifikasi `rg` & `find` di `docs/` (0 baris mutlak!)**

---

### Task 4: Post-Verification Live Cutover (Local Runner Migration, GitHub Repo Rename, Release Tag `v11.0-20261129`, & Push)

*(Dijalankan oleh Coordinator HANYA setelah Final Verifier `gemini-4-neon-high` mengeluarkan `VERDICT: PASS` untuk KEDUA repo!)*

- [ ] **Step 1: Migrasi lokal `runners/Dolphin-Proton` (`643 MB` zero-redownload):**
  - Pindahkan `~/.local/share/dolphin-launcher/runners/<legacy>` → `runners/Dolphin-Proton`, rename folder versi → `dolphin-proton-11.0-20261126`, update symlink `current -> dolphin-proton-11.0-20261126`.
  - Rename `dolphin-native.json` + update isi JSON (`name: "Dolphin Proton"`, `version: "dolphin-proton-11.0-20261126"`), `version`, dan `compatibilitytool.vdf`.
  - Build `cargo build --release --bin dolphin-proton` di repo Proton lalu ganti binary `proton` di runner lokal agar langsung kompatibel dengan `dolphin-native.json`.
  - Update `cached_proton_latest_version` di `~/.cache/dolphin-launcher/startup-cache-state.json`.
- [ ] **Step 2: Rename repo GitHub Proton, push `main` + tag `v11.0-20261129`, & rename folder lokal:**
  - `gh repo rename dolphin-proton --yes` (di repo Proton)
  - `git remote set-url origin https://github.com/budicuy/dolphin-proton.git`
  - `git push origin main && git tag v11.0-20261129 && git push origin v11.0-20261129` (memicu CI `Release Dolphin Proton` di `ubuntu-24.04`)
  - `mv /home/budicuy/Dokumen/PROJEK/<legacy-proton-repo> /home/budicuy/Dokumen/PROJEK/dolphin-proton`
- [ ] **Step 3: Push `main` di `/home/budicuy/Dokumen/PROJEK/dolphin-launcher`:**
  - `git push origin main` (memicu build rolling `dolphin-launcher` terbaru yang sudah menunjuk ke `budicuy/dolphin-proton` & `Dolphin Proton`).
- [ ] **Step 4: Verifikasi akhir:** cek status kedua repo GitHub, kedua folder lokal, validitas runner lokal, dan link run GitHub Actions di kedua repo.
