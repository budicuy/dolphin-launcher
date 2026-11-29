# Dolphin Launcher Full Migration Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Eksekusi dengan Swarm-driven (`gemini-4-hydrogen-medium` / `gemini-4-hydrogen-low` sesuai pilihan user + verifier `gemini-4-neon-high`). Langkah menggunakan sintaks checkbox (`- [ ]`).

**Goal:** Memigrasikan seluruh nama proyek, 31 workspace crates, binary, simbol kode, env vars, path XDG, format video `.dlvid`, aset, skrip, CI, dokumentasi `docs/superpowers/`, data XDG lokal user, repo GitHub (`budicuy/dolphin-launcher`), dan folder proyek lokal dari **HyperX Gaming Launcher** ke **Dolphin Launcher**, dengan pengecualian tegas untuk **HyperX-Proton**.

**Architecture:** Eksekusi 3 worker paralel non-overlapping pada Wave 1 (Core/App/Components, 19 Backend/Game Crates, UI/Assets/Scripts/CI), dilanjutkan Wave 2 sapuan selektif 63 file `docs/superpowers/`, lalu audit ketat zero-leak & full verification oleh `gemini-4-neon-high`, dan ditutup migrasi data XDG lokal + rename GitHub repo & folder lokal.

**Tech Stack:** Rust workspace (31 crates, edition 2024), POSIX `sh`, Python 3 (`pack_dlvid.py`), GitHub Actions, `gh` CLI.

**Spec:** `docs/superpowers/specs/2026-11-29-dolphin-launcher-full-migration-design.md`

## Global Constraints

- **Strict Proton Allowlist:** Segala kecocokan regex `hyperx[-_]?proton` (case-insensitive) dan `hyperx-native\.json` **TIDAK BOLEH diubah** (termasuk `budicuy/hyperx-proton`, `HYPERX_PROTON_*`, `runners/HyperX-Proton`, `probe_hyperx_proton*`, `validate_hyperx_proton*`, label UI Proton, serta nama file `docs/superpowers/*/2026-11-26-hyperx-proton-*`).
- **Strict Zero-Leak Audit Gate:** Di luar Allowlist Proton di atas, `rg -in --hidden --glob '!.git/**' --glob '!target/**' --glob '!Cargo.lock' 'hyperx|hxvid' .` dan `find . -not -path './.git/*' -not -path './target/*' \( -iname '*hyperx*' -o -iname '*hxvid*' \)` wajib mengembalikan **0 baris**.
- **Safe `--uninstall` Invariant:** Karena `$XDG_DATA_HOME/dolphin-launcher` kini menampung `bin/`/`meta.json` sekaligus `games/`/`prefixes/`, `--uninstall` standar **dilarang** `rm -rf $XDG_DATA_HOME/dolphin-launcher` — hanya menghapus `bin/`, `meta.json`, `.staging-*`, symlink `~/.local/bin/dolphin-launcher`, `.desktop`, dan 8 icon `hicolor`; `--purge-data` juga tetap menjaga `games/` & `prefixes/`.
- **Zero new external Cargo dependencies.**
- **Quality gate:** `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, dan `sh scripts/test_install_sandbox.sh` semua lulus 100%.

## Review Focus

1. **`--uninstall` standar pada `$XDG_DATA_HOME/dolphin-launcher` yang berisi `games/` & `prefixes/`:** Wajib hanya menghapus `bin/`, `meta.json`, `.staging-*` dan menjaga `games/` serta `prefixes/` 100% utuh (diuji di Task 1 & Task 3).
2. **Validitas biner `.dlvid` (`DLVID001`) setelah konversi:** `startup.dlvid` & `mode_transition.dlvid` wajib lolos decode header + frame + audio pada `cargo test -p dolphin-video-player --test bundled_assets` (diuji di Task 1 & Task 3).
3. **Kontrak Proton tetap utuh 100%:** `budicuy/hyperx-proton`, `HYPERX_PROTON_*`, `runners/HyperX-Proton`, dan `hyperx-native.json` tidak boleh ikut ter-replace; seluruh test `proton_updater_e2e` dan `proton_locator_and_integrity` wajib lulus (diuji di Task 2).
4. **Zero-leak `rg` & `find` lintas seluruh repo (termasuk `docs/superpowers/`):** Memastikan tidak ada satu pun kata `hyperx` atau `hxvid` non-Proton tersisa di kode, komentar, aset, skrip, CI, maupun dokumen (diuji di Task 4 & Verifier).
5. **Migrasi data XDG lokal `7.1 GB` & rewrite `config.json`:** Tidak boleh menimpa `bin/`/`meta.json` yang sudah ada di `~/.local/share/dolphin-launcher` maupun memutus path `default_prefix_dir` / `prefix_path` (diverifikasi di Task 5).

---

### Task 1: Root Cargo, App, Components, & 10 Core Crates Migration

**Files:**
- Modify: `Cargo.toml` (rename 31 `hyperx-*` workspace deps → `dolphin-*`)
- Modify: `app/**` (`Cargo.toml` package/bin `dolphin-launcher`, lib `dolphin_app`, `src/**`, `tests/**`)
- Modify: `components/**` (`Cargo.toml` `dolphin-components`, `"Dolphin Purple"` di `tokens.rs`, `tests/**`)
- Modify: `crates/domain/**`, `crates/backend-api/**`, `crates/storage/**`, `crates/app-state/**`, `crates/self-updater/**`, `crates/system-tray/**`, `crates/notifications/**`, `crates/user-profile/**`, `crates/video-player/**`, `crates/launcher-settings/**`

**Interfaces:**
- Produces:
  - Workspace crates: `dolphin-domain`, `dolphin-backend-api`, `dolphin-storage`, `dolphin-app-state`, `dolphin-self-updater`, `dolphin-system-tray`, `dolphin-notifications`, `dolphin-user-profile`, `dolphin-video-player`, `dolphin-launcher-settings`, `dolphin-components`, `dolphin-app` (bin `dolphin-launcher`).
  - XDG dirs: `dolphin-launcher` di `storage/src/paths.rs`, `user-profile/src/lib.rs`, `notifications/src/logger.rs`, `self-updater/src/uninstall.rs`.
  - Env vars: `DOLPHIN_CONFIG_DIR`, `DOLPHIN_DATA_DIR`, `DOLPHIN_CACHE_DIR`, `DOLPHIN_PROFILE_DIR`, `DOLPHIN_LOG_DIR`, `DOLPHIN_UI_CHILD`, `DOLPHIN_TRAY_REOPEN`, `DOLPHIN_SKIP_TRAY_SESSION_TOKEN`.
  - Types: `DolphinTray` (`id() = "dolphin-launcher"`, `title() = "Dolphin Launcher"`), `DolphinManagedManifest` (`.dolphin-manifest.json`), `DLVID_MAGIC = *b"DLVID001"`, `DlvidHeader`, `DlvidArchive`, `DlvidError`, `DEFAULT_RELEASE_REPO = "budicuy/dolphin-launcher"`, HTTP User-Agent `"dolphin-launcher/0.1"`.
  - Safe `perform_uninstall` di `crates/self-updater/src/uninstall.rs`: hanya hapus `bin/`, `meta.json`, `.staging-*` (rmdir root hanya jika kosong), jangan pernah `rm -rf install_root` ketika `games/`/`prefixes/` ada di dalamnya!

- [ ] **Step 1: Perbarui `Cargo.toml` root + `Cargo.toml` di `app/`, `components/`, dan 10 core crates**
- [ ] **Step 2: Migrasi simbol, XDG paths, env vars, `DolphinTray`, `DolphinManagedManifest`, `DLVID001`/`Dlvid*`, `DEFAULT_RELEASE_REPO`, dan safe `perform_uninstall`**
  - Pertahankan Allowlist Proton (`HyperX-Proton`, `runners/HyperX-Proton`, `hyperx-proton-*`).
  - Tambahkan/perbarui test di `crates/self-updater/tests/updater_integration.rs` yang membuktikan `perform_uninstall(..., purge_data = false)` menjaga `games/` & `prefixes/` yang berada di dalam `$XDG_DATA_HOME/dolphin-launcher`!
- [ ] **Step 3: Verifikasi zero-leak `rg` pada scope Task 1**

---

### Task 2: 19 Backend & Game Crates Migration

**Files:**
- Modify: `crates/backend-linux/**`, `crates/game-launcher/**`, `crates/game-downloader/**`, `crates/game-manifest/**`, `crates/game-import/**`, `crates/game-focus/**`, `crates/game-settings-ctrl/**`, `crates/wine-prefix/**`, `crates/cdn-kuro/**`, `crates/cdn-sophon/**`, `crates/queue-engine/**`, `crates/media-cache/**`, `crates/setup-wizard/**`, `crates/download-wizard/**`, `crates/dynamic-island/**`, `crates/home-stage/**`, `crates/gamepad/**`, `crates/gamepad-ui-ctrl/**`, `crates/ui-sfx/**`

**Interfaces:**
- Consumes: `dolphin-domain`, `dolphin-backend-api`, `dolphin-storage`, `dolphin-self-updater`, `dolphin-system-tray`, `dolphin-notifications`, `dolphin-user-profile`, `dolphin-launcher-settings` (Task 1).
- Produces: 19 crates `dolphin-*` dengan 100% import `dolphin_*`, fixture path `dolphin-launcher`, dan 100% Allowlist Proton (`HyperX-Proton`, `HYPERX_PROTON_*`, `budicuy/hyperx-proton`, `hyperx-native.json`) utuh.

- [ ] **Step 1: Rename paket & dependency di 19 `Cargo.toml` dari `hyperx-*` → `dolphin-*`**
- [ ] **Step 2: Migrasi seluruh `use hyperx_*`, komentar/docstring launcher, dan hardcoded test paths (`~/.config/dolphin-launcher`, `~/.local/share/dolphin-launcher`, `DolphinManagedManifest`) sambil menjaga ketat seluruh simbol/string/URL Proton**
- [ ] **Step 3: Verifikasi zero-leak `rg` pada 19 crate scope Task 2**

---

### Task 3: UI, Assets (`.dlvid` & `dolphin-logo.png`), Scripts, CI Workflow, & Root Docs Migration

**Files:**
- Modify: `ui/**` (`Cargo.toml`, `src/**`, `tests/**`)
- Rename: `assets/icons/hyperx-logo.png` → `assets/icons/dolphin-logo.png`
- Rename & Convert: `assets/videos/startup.hxvid` → `assets/videos/startup.dlvid`, `assets/videos/mode_transition.hxvid` → `assets/videos/mode_transition.dlvid` (magic `DLVID001`)
- Modify: `assets/ATTRIBUTION.md`
- Rename & Modify: `scripts/pack_hxvid.py` → `scripts/pack_dlvid.py` (`MAGIC = b"DLVID001"`)
- Modify: `scripts/install.sh`, `scripts/package-release.sh`, `scripts/test_install_sandbox.sh`
- Modify: `.github/workflows/release.yml` (`--bin dolphin-launcher`, `target/release/dolphin-launcher`)
- Modify: `Makefile`, `README.md`, `AGENTS.md`

**Interfaces:**
- Consumes: `dolphin-*` crates (Tasks 1–2), `DolphinAssetSource` / `DolphinAssets`.
- Produces:
  - `dolphin-ui` crate + `DolphinAssetSource` / `DolphinAssets`, fallback `"icons/dolphin-logo.png"`, video `"videos/startup.dlvid"` & `"videos/mode_transition.dlvid"`, element ID `dolphin_root_shell*`, teks UI `Dolphin Launcher`.
  - `scripts/install.sh` & `scripts/package-release.sh` dengan `DOLPHIN_REPO="budicuy/dolphin-launcher"` dan `--uninstall` aman (hanya hapus `bin/`, `meta.json`, `.staging-*`; menjaga `games/` & `prefixes/` di dalam `$XDG_DATA_HOME/dolphin-launcher`).
  - `scripts/test_install_sandbox.sh` menguji pula bahwa `games/` & `prefixes/` di dalam `$XDG_DATA_HOME/dolphin-launcher` tetap utuh baik pada `--uninstall` biasa maupun `--uninstall --purge-data`!

- [ ] **Step 1: Rename aset (`dolphin-logo.png`, `startup.dlvid`, `mode_transition.dlvid` dengan header `DLVID001`, `pack_dlvid.py`) & update `assets/ATTRIBUTION.md`**
- [ ] **Step 2: Migrasi `ui/` (paket `dolphin-ui`, semua import `dolphin_*`, `DolphinAssetSource`, teks UI, element ID, tests) sambil menjaga ketat 50 hit Allowlist Proton di `ui/`**
- [ ] **Step 3: Migrasi `scripts/{install,package-release,test_install_sandbox}.sh` (termasuk pengaman `--uninstall`), `.github/workflows/release.yml`, `Makefile`, `README.md`, `AGENTS.md`**
- [ ] **Step 4: Verifikasi `sh -n` + `sh scripts/test_install_sandbox.sh` dan zero-leak `rg` di scope Task 3**

---

### Task 4: Selective Migration of `docs/superpowers/` (63 Files) & Repo-Wide Zero-Leak Audit

**Files:**
- Modify: `docs/superpowers/specs/*.md`, `docs/superpowers/plans/*.md` (semua 63 file; nama file `2026-11-26-hyperx-proton-*` dipertahankan karena Allowlist Proton)

**Interfaces:**
- Consumes: konvensi final dari Tasks 1–3 (`dolphin-launcher`, `dolphin-*`, `Dolphin Launcher`, `budicuy/dolphin-launcher`, `.dlvid`/`DLVID001`).
- Produces: 0 hit `hyperx|hxvid` non-Proton di seluruh repo.

- [ ] **Step 1: Sapuan selektif seluruh 63 file di `docs/superpowers/` mengganti referensi Launcher lama ke Dolphin Launcher / `dolphin-*` / `budicuy/dolphin-launcher` / `.dlvid` sambil menjaga 100% Allowlist Proton (`hyperx[-_]?proton` & `hyperx-native.json`)**
- [ ] **Step 2: Jalankan kedua perintah audit zero-leak repo-wide (`rg` dan `find`) — wajib 0 baris!**

---

### Task 5: Post-Verification Live Migration (Local XDG Data, GitHub Repo Rename, CI Trigger, & Local Folder Rename)

*(Dijalankan oleh Coordinator HANYA setelah Final Verifier `gemini-4-neon-high` mengeluarkan `VERDICT: PASS`!)*

- [ ] **Step 1: Migrasi data XDG lokal user (tanpa kehilangan data):**
  - Pindahkan subdirektori `~/.local/share/hyperx-launcher/{downloads,games,manifests,prefixes,runners,runtime,tools}` → `~/.local/share/dolphin-launcher/` (menjaga `bin/` & `meta.json`).
  - Pindahkan `~/.config/hyperx-launcher` → `~/.config/dolphin-launcher`, `~/.cache/hyperx-launcher` → `~/.cache/dolphin-launcher`, `~/.local/state/hyperx-launcher` → `~/.local/state/dolphin-launcher`.
  - Update `/hyperx-launcher/` → `/dolphin-launcher/` di `~/.config/dolphin-launcher/config.json` & `config.json.bak`.
- [ ] **Step 2: Rename repo GitHub & update remote:**
  - `gh repo rename dolphin-launcher --yes`
  - `git remote set-url origin https://github.com/budicuy/dolphin-launcher.git`
  - `git push origin main` (memicu CI `release.yml` di `budicuy/dolphin-launcher` untuk memperbarui rilis `rolling` & `rolling.json`!)
- [ ] **Step 3: Rename folder lokal:**
  - `mv /home/budicuy/Dokumen/PROJEK/hyperx-launcher /home/budicuy/Dokumen/PROJEK/dolphin-launcher`
- [ ] **Step 4: Verifikasi akhir:** cek `git remote -v`, `gh repo view`, keberadaan `~/.local/share/dolphin-launcher/{runners,prefixes,runtime}`, validitas JSON `~/.config/dolphin-launcher/config.json`, dan link run GitHub Actions baru.
