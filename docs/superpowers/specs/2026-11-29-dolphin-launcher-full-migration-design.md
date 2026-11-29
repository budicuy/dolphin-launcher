# Desain Migrasi Total: Brand Lama Launcher → Dolphin Launcher (Kecuali HyperX-Proton)

**Tanggal:** 2026-11-29  
**Status:** Disetujui & Dimigrasi  
**Repo Target:** `budicuy/dolphin-launcher` (dari repo lama)

---

## 1. Tujuan & Cakupan (*Intent & Scope*)

Menghapus seluruh sisa penamaan brand lama launcher, paket workspace lama, dan ekstensi video lama di seluruh proyek (nama repo GitHub, folder proyek lokal, 31 crate workspace, binary, simbol kode, komentar, teks UI, aset, skrip, CI, dokumentasi `docs/superpowers/`, serta data XDG lokal pengguna) dan memigrasikannya secara menyeluruh ke **Dolphin Launcher** / `dolphin-launcher` / `dolphin-*` / `.dlvid`.

**Pengecualian Eksplisit (Ditahan untuk Fase Proton):**
Segala hal yang merujuk ke runtime **HyperX-Proton** tetap dipertahankan apa adanya. Allowlist audit ketat hanya mengizinkan 2 pola:
1. Pola Proton (`hyperx-proton` / `hyperx_proton` / `hyperxproton` case-insensitive: `HyperX-Proton`, `budicuy/hyperx-proton`, `HYPERX_PROTON_*`, `probe_hyperx_proton*`, `validate_hyperx_proton*`, `runners/HyperX-Proton`, label UI & test Proton).
2. `hyperx-native.json` (file metadata di dalam arsip `HyperX-Proton`).

Di luar 2 pola tersebut, **0 kemunculan nama brand lama maupun format video lama** boleh tersisa di seluruh repo.

---

## 2. Pendekatan yang Dipertimbangkan (*Approaches*)

| Pendekatan | Ringkasan | Trade-off | Status |
|---|---|---|---|
| **A. Migrasi Terstruktur Berbasis Wave Paralel + Strict Regex Gate** | Membagi migrasi kode/aset/infra ke 3 worker paralel non-overlapping (Wave 1), sapuan selektif 63 dokumen `docs/superpowers/` (Wave 2), verifikasi ketat `gemini-4-neon-high` (`rg`/`find` zero-leak + `clippy` + full test suite), lalu migrasi data XDG lokal + rename GitHub repo & folder proyek. | Cepat, zero konflik file antar worker, audit otomatis menjamin 0 kebocoran sambil menjaga Allowlist Proton 100% utuh. | **Dipilih** |
| **B. Blind Global Find-and-Replace (`sed` seluruh repo)** | Menjalankan replace massal tanpa pemisahan konteks. | Sangat berisiko merusak URL `budicuy/hyperx-proton`, env `HYPERX_PROTON_*`, `hyperx-native.json`, dan nama symbol/case sensitif (PascalCase vs UPPER_SNAKE vs kebab-case). | Ditolak |

---

## 3. Keputusan Desain Kritis

### 3.1 Rename Workspace, Binary, Simbol, Env Vars, & Aset
- **Root `Cargo.toml` & 31 crates:** semua paket brand lama → `dolphin-*` (import snake_case lama → `dolphin_*`); binary `app` lama → `dolphin-launcher` (`dolphin_app`).
- **Simbol & Identifier:**
  - Tray struct lama → `DolphinTray` (`id() = "dolphin-launcher"`, `title() = "Dolphin Launcher"` / `"Dolphin Launcher (Game Running)"`).
  - AssetSource / Assets struct lama → `DolphinAssetSource` / `DolphinAssets`.
  - ManagedManifest struct lama → `DolphinManagedManifest` (file `.dolphin-manifest.json`).
  - `User-Agent` HTTP (`crates/storage/src/http_client.rs`): `"dolphin-launcher/0.1"`.
  - Element ID GPUI: prefix lama → `dolphin_root_shell*`.
  - Teks UI: `"Welcome to Dolphin Launcher"`, `"Dolphin Purple"` (`components/src/tokens.rs`), `"Linux compatibility installation managed by Dolphin Launcher."`, `"Uninstalling will remove this installation from Dolphin Launcher..."`.
- **8 Env Vars Launcher:** env vars config/data/cache/profile/log/ui-child/tray-reopen/skip-tray-session-token lama → `DOLPHIN_*` (sementara `HYPERX_PROTON_*` tetap utuh).
- **Aset & Video Format `.dlvid`:**
  - Logo PNG lama → `assets/icons/dolphin-logo.png` (+ update `ui/src/lib.rs`, `assets/ATTRIBUTION.md`, `ui/tests/store_and_assets.rs`).
  - Skrip packer video lama → `scripts/pack_dlvid.py` (`MAGIC = b"DLVID001"`).
  - `assets/videos/{startup,mode_transition}` ekstensi lama → `.dlvid` (magic header `DLVID001`).
  - `crates/video-player`: konstanta magic, `Header`, `Archive` video lama → `DLVID_MAGIC` (`*b"DLVID001"`), `DlvidHeader`, `DlvidArchive`, dst.

### 3.2 Penyatuan Aman `$XDG_DATA_HOME/dolphin-launcher` & Perbaikan `--uninstall`
- Seluruh path runtime XDG berpindah ke `dolphin-launcher`:
  - `$XDG_CONFIG_HOME/dolphin-launcher`
  - `$XDG_DATA_HOME/dolphin-launcher` (`games/`, `prefixes/`, `runners/`, `runtime/`, `tools/`, `manifests/`, `downloads/`, `active-session.json` berdampingan dengan `bin/` & `meta.json`)
  - `$XDG_CACHE_HOME/dolphin-launcher`
  - `$XDG_STATE_HOME/dolphin-launcher/logs`
- **Pengaman Wajib pada `--uninstall` (`scripts/install.sh` & `crates/self-updater/src/uninstall.rs`):**
  - Karena `games/` dan `prefixes/` kini berada di bawah `$XDG_DATA_HOME/dolphin-launcher`, `--uninstall` standar **DILARANG** melakukan `rm -rf $XDG_DATA_HOME/dolphin-launcher`!
  - `--uninstall` standar **hanya** menghapus `bin/`, `meta.json`, dan `.staging-*` di dalam `$XDG_DATA_HOME/dolphin-launcher` (plus `rmdir` root hanya bila sudah benar-benar kosong), symlink `~/.local/bin/dolphin-launcher`, `.desktop`, dan 8 icon `hicolor`.
  - `--uninstall --purge-data` dodatkowo menghapus `$XDG_CONFIG_HOME/dolphin-launcher`, `$XDG_CACHE_HOME/dolphin-launcher`, `$XDG_STATE_HOME/dolphin-launcher`, dan `runners/`, `runtime/`, `downloads/`, `active-session.json` di `$XDG_DATA_HOME/dolphin-launcher`, sambil **selalu menjaga** `games/` dan `prefixes/` tetap utuh.

### 3.3 Dokumen `docs/superpowers/`
- Seluruh 63 file di `docs/superpowers/{specs,plans}/` dibersihkan secara selektif dari referensi brand launcher lama dan format video lama menuju `dolphin-launcher` / `dolphin-*` / `Dolphin Launcher` / `.dlvid`, dengan menjaga ketat seluruh referensi Allowlist Proton (`HyperX-Proton`, `budicuy/hyperx-proton`, `HYPERX_PROTON_*`, `hyperx-native.json`, serta nama file spec/plan `2026-11-26-hyperx-proton-*`).

### 3.4 Migrasi Data Lokal Pengguna, Repo GitHub, & Folder Proyek (Pasca-Verifikasi PASS)
1. **Data Lokal XDG (Zero Data Loss, O(1) move di filesystem sama):**
   - Pindahkan subdirektori `{downloads,games,manifests,prefixes,runners,runtime,tools}` dari direktori share lama ke `~/.local/share/dolphin-launcher/` (menjaga `bin/` & `meta.json`).
   - Pindahkan direktori config, cache, dan state lama ke `~/.config/dolphin-launcher`, `~/.cache/dolphin-launcher`, `~/.local/state/dolphin-launcher`.
   - Perbarui path direktori lama → `/dolphin-launcher/` di `~/.config/dolphin-launcher/config.json` & `config.json.bak` (plus rename manifest game lama → `.dolphin-manifest.json` jika ada di folder game).
2. **GitHub & Lokal:**
   - Rename repo GitHub: `gh repo rename dolphin-launcher --yes` (ke `budicuy/dolphin-launcher`).
   - Update remote: `git remote set-url origin https://github.com/budicuy/dolphin-launcher.git`.
   - Push `main` agar `.github/workflows/release.yml` langsung membangun binary `dolphin-launcher` dan memperbarui `rolling.json` ke URL `budicuy/dolphin-launcher`.
   - Rename folder proyek lokal ke `/home/budicuy/Dokumen/PROJEK/dolphin-launcher`.

---

## 4. Kriteria Selesai (*Definition of Done*)
1. Audit grep zero-leak repo-wide (di luar Allowlist Proton `hyperx-proton` / `hyperx_proton` & `hyperx-native.json`) → **0 baris**.
2. Audit `find` nama file/direktori zero-leak repo-wide (di luar Allowlist Proton) → **0 baris**.
3. `cargo clippy --workspace --all-targets -- -D warnings` → **0 warnings**.
4. `cargo test --workspace` → **100% PASS**.
5. `sh -n scripts/package-release.sh && sh -n scripts/install.sh && sh scripts/test_install_sandbox.sh` → **PASS** (termasuk verifikasi `--uninstall` tidak menghapus `games/` & `prefixes/` di dalam `$XDG_DATA_HOME/dolphin-launcher`).
6. Data lokal user `7.1 GB` termigrasi bersih ke `~/.local/share/dolphin-launcher` & `~/.config/dolphin-launcher`, repo GitHub bernama `budicuy/dolphin-launcher`, folder lokal `/home/budicuy/Dokumen/PROJEK/dolphin-launcher`, dan CI release `rolling` terbaru dipicu.
