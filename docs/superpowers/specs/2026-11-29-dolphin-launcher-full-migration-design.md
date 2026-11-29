# Desain Migrasi Total: HyperX Gaming Launcher → Dolphin Launcher (Kecuali HyperX-Proton)

**Tanggal:** 2026-11-29  
**Status:** Menunggu Persetujuan Pengguna  
**Repo Target:** `budicuy/hyperx-launcher` → `budicuy/dolphin-launcher`

---

## 1. Tujuan & Cakupan (*Intent & Scope*)

Menghapus seluruh sisa penamaan lama **HyperX Gaming Launcher** / `hyperx-launcher` / `hyperx-*` / `.hxvid` di seluruh proyek (nama repo GitHub, folder proyek lokal, 31 crate workspace, binary, simbol kode, komentar, teks UI, aset, skrip, CI, dokumentasi `docs/superpowers/`, serta data XDG lokal pengguna) dan memigrasikannya secara menyeluruh ke **Dolphin Launcher** / `dolphin-launcher` / `dolphin-*` / `.dlvid`.

**Pengecualian Eksplisit (Ditahan untuk Fase Proton):**
Segala hal yang merujuk ke runtime **HyperX-Proton** tetap dipertahankan apa adanya. Allowlist audit ketat hanya mengizinkan 2 pola regex:
1. `hyperx[-_]?proton` (case-insensitive: `HyperX-Proton`, `budicuy/hyperx-proton`, `HYPERX_PROTON_*`, `probe_hyperx_proton*`, `validate_hyperx_proton*`, `runners/HyperX-Proton`, label UI & test Proton).
2. `hyperx-native\.json` (file metadata di dalam arsip `HyperX-Proton`).

Di luar 2 pola tersebut, **0 kemunculan `hyperx` maupun `hxvid`** boleh tersisa di seluruh repo.

---

## 2. Pendekatan yang Dipertimbangkan (*Approaches*)

| Pendekatan | Ringkasan | Trade-off | Status |
|---|---|---|---|
| **A. Migrasi Terstruktur Berbasis Wave Paralel + Strict Regex Gate** | Membagi migrasi kode/aset/infra ke 3 worker paralel non-overlapping (Wave 1), sapuan selektif 63 dokumen `docs/superpowers/` (Wave 2), verifikasi ketat `gemini-4-neon-high` (`rg`/`find` zero-leak + `clippy` + full test suite), lalu migrasi data XDG lokal + rename GitHub repo & folder proyek. | Cepat, zero konflik file antar worker, audit otomatis menjamin 0 kebocoran sambil menjaga Allowlist Proton 100% utuh. | **Dipilih** |
| **B. Blind Global Find-and-Replace (`sed` seluruh repo)** | Menjalankan replace massal tanpa pemisahan konteks. | Sangat berisiko merusak URL `budicuy/hyperx-proton`, env `HYPERX_PROTON_*`, `hyperx-native.json`, dan nama symbol/case sensitif (`Hyperx` vs `HyperX` vs `HYPERX`). | Ditolak |

---

## 3. Keputusan Desain Kritis

### 3.1 Rename Workspace, Binary, Simbol, Env Vars, & Aset
- **Root `Cargo.toml` & 31 crates:** semua paket `hyperx-*` → `dolphin-*` (import `hyperx_*` → `dolphin_*`); binary `app` `hyperx-launcher` (`hyperx_app`) → `dolphin-launcher` (`dolphin_app`).
- **Simbol & Identifier:**
  - `HyperxTray` → `DolphinTray` (`id() = "dolphin-launcher"`, `title() = "Dolphin Launcher"` / `"Dolphin Launcher (Game Running)"`).
  - `HyperxAssetSource` / `HyperxAssets` → `DolphinAssetSource` / `DolphinAssets`.
  - `HyperxManagedManifest` → `DolphinManagedManifest` (file `.dolphin-manifest.json`).
  - `User-Agent` HTTP (`crates/storage/src/http_client.rs`): `"dolphin-launcher/0.1"`.
  - Element ID GPUI: `hyperx_root_shell*` → `dolphin_root_shell*`.
  - Teks UI lama: `"Welcome to Dolphin Launcher"`, `"Dolphin Purple"` (`components/src/tokens.rs`), `"Linux compatibility installation managed by Dolphin Launcher."`, `"Uninstalling will remove this installation from Dolphin Launcher..."`.
- **9 Env Vars Launcher:** `HYPERX_CONFIG_DIR`, `HYPERX_DATA_DIR`, `HYPERX_CACHE_DIR`, `HYPERX_PROFILE_DIR`, `HYPERX_LOG_DIR`, `HYPERX_UI_CHILD`, `HYPERX_TRAY_REOPEN`, `HYPERX_SKIP_TRAY_SESSION_TOKEN` → `DOLPHIN_*` (sementara `HYPERX_PROTON_*` tetap utuh).
- **Aset & Video Format `.dlvid`:**
  - `assets/icons/hyperx-logo.png` → `assets/icons/dolphin-logo.png` (+ update `ui/src/lib.rs`, `assets/ATTRIBUTION.md`, `ui/tests/store_and_assets.rs`).
  - `scripts/pack_hxvid.py` → `scripts/pack_dlvid.py` (`MAGIC = b"DLVID001"`).
  - `assets/videos/{startup,mode_transition}.hxvid` → `.dlvid` (magic header `DLVID001`).
  - `crates/video-player`: `HXVID_MAGIC` → `DLVID_MAGIC` (`*b"DLVID001"`), `HxvidHeader` → `DlvidHeader`, `HxvidArchive` → `DlvidArchive`, dst.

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
- Seluruh 63 file di `docs/superpowers/{specs,plans}/` dibersihkan secara selektif dari referensi Launcher lama (`hyperx-launcher`, `hyperx-*`, `HyperX Gaming Launcher`, `.hxvid`) menuju `dolphin-launcher` / `dolphin-*` / `Dolphin Launcher` / `.dlvid`, dengan menjaga ketat seluruh referensi Allowlist Proton (`HyperX-Proton`, `budicuy/hyperx-proton`, `HYPERX_PROTON_*`, `hyperx-native.json`, serta nama file spec/plan `2026-11-26-hyperx-proton-*`).

### 3.4 Migrasi Data Lokal Pengguna, Repo GitHub, & Folder Proyek (Pasca-Verifikasi PASS)
1. **Data Lokal XDG (Zero Data Loss, O(1) move di filesystem sama):**
   - Pindahkan subdirektori `~/.local/share/hyperx-launcher/{downloads,games,manifests,prefixes,runners,runtime,tools}` ke `~/.local/share/dolphin-launcher/` (menjaga `bin/` & `meta.json`).
   - Pindahkan `~/.config/hyperx-launcher` → `~/.config/dolphin-launcher`, `~/.cache/hyperx-launcher` → `~/.cache/dolphin-launcher`, `~/.local/state/hyperx-launcher` → `~/.local/state/dolphin-launcher`.
   - Perbarui path `/hyperx-launcher/` → `/dolphin-launcher/` di `~/.config/dolphin-launcher/config.json` & `config.json.bak` (plus rename `.hyperx-manifest.json` → `.dolphin-manifest.json` jika ada di folder game).
2. **GitHub & Lokal:**
   - Rename repo GitHub: `gh repo rename dolphin-launcher --yes` (`budicuy/hyperx-launcher` → `budicuy/dolphin-launcher`).
   - Update remote: `git remote set-url origin https://github.com/budicuy/dolphin-launcher.git`.
   - Push `main` agar `.github/workflows/release.yml` langsung membangun binary `dolphin-launcher` dan memperbarui `rolling.json` ke URL `budicuy/dolphin-launcher`.
   - Rename folder proyek lokal: `/home/budicuy/Dokumen/PROJEK/hyperx-launcher` → `/home/budicuy/Dokumen/PROJEK/dolphin-launcher`.

---

## 4. Kriteria Selesai (*Definition of Done*)
1. `rg -in --hidden --glob '!.git/**' --glob '!target/**' --glob '!Cargo.lock' 'hyperx|hxvid' . | grep -viE 'hyperx[-_]?proton|hyperx-native\.json'` → **0 baris**.
2. `find . -not -path './.git/*' -not -path './target/*' \( -iname '*hyperx*' -o -iname '*hxvid*' \) | grep -viE 'hyperx[-_]?proton'` → **0 baris**.
3. `cargo clippy --workspace --all-targets -- -D warnings` → **0 warnings**.
4. `cargo test --workspace` → **100% PASS**.
5. `sh -n scripts/package-release.sh && sh -n scripts/install.sh && sh scripts/test_install_sandbox.sh` → **PASS** (termasuk verifikasi `--uninstall` tidak menghapus `games/` & `prefixes/` di dalam `$XDG_DATA_HOME/dolphin-launcher`).
6. Data lokal user `7.1 GB` termigrasi bersih ke `~/.local/share/dolphin-launcher` & `~/.config/dolphin-launcher`, repo GitHub bernama `budicuy/dolphin-launcher`, folder lokal `/home/budicuy/Dokumen/PROJEK/dolphin-launcher`, dan CI release `rolling` terbaru dipicu.
