# Desain Migrasi Total Runtime Proton ke Dolphin Proton (Lintas 2 Repo & Lokal)

**Tanggal:** 2026-11-29  
**Status:** Menunggu Persetujuan Pengguna  
**Repo Target:**
1. Repo runtime Proton → `budicuy/dolphin-proton` (folder lokal `/home/budicuy/Dokumen/PROJEK/dolphin-proton`)
2. Repo launcher → `budicuy/dolphin-launcher` (folder lokal `/home/budicuy/Dokumen/PROJEK/dolphin-launcher`)

---

## 1. Tujuan & Cakupan (*Intent & Scope*)

Menuntaskan fase kedua migrasi brand sehingga seluruh ekosistem runtime Proton (kode Rust, skrip build/packaging/CI, `PKGBUILD`, `versions.env`, metadata runtime, integrasi launcher, UI, dokumentasi `docs/superpowers/`, instalasi runner lokal, repo GitHub, serta rilis perdana `v11.0-20261129`) beralih penuh ke **Dolphin Proton**, dengan **0 baris tersisa** dari nama brand lama di kedua repositori tanpa pengecualian/allowlist apa pun.

---

## 2. Pendekatan yang Dipertimbangkan (*Approaches*)

| Pendekatan | Ringkasan | Trade-off | Status |
|---|---|---|---|
| **A. Migrasi 2 Repo Paralel + Tag Rilis Baru `v11.0-20261129` via GitHub Actions** | Migrasi paralel pada repo Proton dan repo launcher (Wave 1), sapuan dokumen kedua repo (Wave 2), verifikasi ketat `gemini-4-neon-high` (`rg` 0 baris mutlak di kedua repo + `clippy` + full tests), migrasi lokal runner (`643 MB` tanpa download ulang + binary Rust `proton` lokal baru), rename repo GitHub `budicuy/dolphin-proton` & push tag `v11.0-20261129` (memanfaatkan warm `ccache` `ubuntu-24.04` dan sekalian merilis 4 commit perbaikan terbaru di `main`). | 100% clean build `ubuntu-24.04` (`min_glibc: 2.38`), membawa 4 commit bugfix/perf terbaru (Genshin `ws2_32` timeout, fast sentinel symlink, DXVK 3.x shader cache, `RunnerMode`), zero redownload lokal. | **Dipilih** |
| **B. Repack Tarball Lama `v11.0-20261126`** | Rename isi tarball lama tanpa build CI penuh. | Melewatkan 4 commit perbaikan terbaru di `main` dan tetap membutuhkan kompilasi binary Rust `proton` di Ubuntu 24.04 agar glibc tidak ter-link ke versi Arch. | Ditolak |

---

## 3. Keputusan Desain & Kontrak Antar-Repo

### 3.1 Konvensi Penamaan Final (Sinkron di Kedua Repo)
- **Nama Publik / Label UI & Judul Rilis:** **`Dolphin Proton`**
- **Repo GitHub & Folder Proyek:** `budicuy/dolphin-proton` & `/home/budicuy/Dokumen/PROJEK/dolphin-proton`
- **Cargo Package / Lib / Bin (repo Proton):** `dolphin-proton` (`dolphin_proton` lib, `dolphin-proton` bin)
- **Versi & Tag Rilis Perdana (`versions.env`):** `DOLPHIN_PROTON_VERSION=dolphin-proton-11.0-20261129`, tag `v11.0-20261129`
- **File Metadata Runtime:** `dolphin-native.json` (`"name": "Dolphin Proton"`, `"version": "dolphin-proton-11.0-20261129"`)
- **Path Instalasi & Sistem:**
  - User runner root: `$XDG_DATA_HOME/dolphin-launcher/runners/Dolphin-Proton` (`current -> dolphin-proton-<ver>`)
  - System fallback root: `/usr/share/dolphin-proton`
- **Environment Variables:**
  - `DOLPHIN_PROTON_MANIFEST_URL` (default `https://github.com/budicuy/dolphin-proton/releases/latest/download/latest.json`)
  - `DOLPHIN_PROTON_PATH`
  - `DOLPHIN_PROTON_NO_AUTO_DOWNLOAD`
  - `DOLPHIN_MARCH` (di `scripts/build-wine.sh` repo Proton)
- **Simbol Rust di `dolphin-launcher` (`crates/game-launcher` & callers):**
  - `SYSTEM_DOLPHIN_PROTON_ROOT`
  - `validate_dolphin_proton_root`, `validate_dolphin_proton_root_deep`
  - `resolve_dolphin_proton_root`, `resolve_dolphin_proton_root_with_candidates`, `resolve_dolphin_proton_root_for_settings`
  - `probe_dolphin_proton`, `probe_dolphin_proton_for_settings`

### 3.2 Migrasi Lokal Zero-Redownload (`643 MB`) & Rilis GitHub (Pasca-Verifikasi PASS)
1. **Migrasi Runner Lokal (0 B download):**
   - Pindahkan `~/.local/share/dolphin-launcher/runners/<legacy-proton-dir>` → `~/.local/share/dolphin-launcher/runners/Dolphin-Proton`.
   - Rename folder versi di dalamnya → `dolphin-proton-11.0-20261126` dan perbarui symlink `current -> dolphin-proton-11.0-20261126`.
   - Rename file metadata native → `dolphin-native.json` (`"name": "Dolphin Proton"`, `"version": "dolphin-proton-11.0-20261126"`), perbarui `version` & `compatibilitytool.vdf`.
   - Build lokal `cargo build --release --bin dolphin-proton` di repo Proton lalu pasang ke `.../dolphin-proton-11.0-20261126/proton` agar wrapper binary lokal langsung membaca `dolphin-native.json` tanpa perlu download ulang 643 MB!
   - Perbarui `cached_proton_latest_version` di `~/.cache/dolphin-launcher/startup-cache-state.json`.
2. **GitHub & CI:**
   - Rename repo GitHub Proton → `budicuy/dolphin-proton`, update `git remote`, push `main` + tag `v11.0-20261129` (memicu CI `ubuntu-24.04` untuk merilis `dolphin-proton-11.0-20261129.tar.zst` + `latest.json`).
   - Rename folder lokal repo Proton → `/home/budicuy/Dokumen/PROJEK/dolphin-proton`.
   - Push `main` di repo `budicuy/dolphin-launcher` agar build rolling launcher terbaru menunjuk ke `budicuy/dolphin-proton` & `Dolphin Proton`.

---

## 4. Kriteria Selesai (*Definition of Done*)
1. **Absolute Zero-Leak di KEDUA repo (tanpa allowlist apa pun!):**
   - `rg -in --hidden --glob '!.git/**' --glob '!target/**' --glob '!dist/**' --glob '!build/**' '<legacy-token>' .` → **0 baris** di kedua repo (termasuk `Cargo.lock`!).
   - `find . -not -path './.git/*' -not -path './target/*' -not -path './dist/*' -not -path './build/*' -iname '*<legacy-token>*'` → **0 baris** di kedua repo!
2. **Repo `dolphin-proton`:** `cargo clippy --all-targets -- -D warnings` (0 warnings), `cargo test` (100% PASS), `sh -n` / `bash -n` pada semua script di `scripts/` & `tests/packaging_smoke.sh`.
3. **Repo `dolphin-launcher`:** `cargo clippy --workspace --all-targets -- -D warnings` (0 warnings), `cargo test --workspace` (100% PASS, termasuk `proton_updater_e2e`, `proton_locator_and_integrity`, `launch_plan`, `dolphin-ui`).
4. **Live Cutover:** Runner lokal termigrasi + valid (`dolphin-native.json` & binary `proton` baru), repo GitHub `budicuy/dolphin-proton` aktif, tag `v11.0-20261129` memicu GitHub Actions, folder `/home/budicuy/Dokumen/PROJEK/dolphin-proton` terpindah, dan `budicuy/dolphin-launcher` ter-push.
