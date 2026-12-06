# Changelog v0.6.1 — Migrasi Endfield Games.exe ke API Resmi Gryphline via HTTP Range ZIP

- **Versi:** `v0.6.1` (BETA)
- **Tanggal:** 06-12-26
- **Tipe Perubahan:** PATCH
- **Referensi Perencanaan:** Tidak ada (Eksekusi Langsung atas permintaan user)

## Ringkasan

Memigrasikan unduh dan sinkronisasi `Games.exe` untuk **Arknights: Endfield** langsung ke endpoint resmi **Gryphline** (`launcher.gryphline.com/api/launcher/get_latest`) dengan ekstraksi HTTP Range ZIP (~13 MB, verifikasi CRC32 + ukuran melalui *Central Directory* ~26 KB) tanpa bergantung pada host pihak ketiga, serta membersihkan referensi launcher pihak ketiga dari dokumen perencanaan.

## Detail Perubahan (Keep a Changelog)

### Changed (Diubah)
- `crates/game-cdn/src/endfield_launcher.rs` & `crates/game-cdn/src/lib.rs`: mengganti `DEFAULT_HGSHIM_MANIFEST_URL` ke API resmi Gryphline (`https://launcher.gryphline.com/api/launcher/get_latest?appcode=TiaytKBUIEdoEwRT&channel=6&sub_channel=6`), mem-parse manifest resmi (`version`, `zip_package_url`, `package_size`, `md5`), dan mengekstrak `Games.exe` menggunakan HTTP Range (`206 Partial Content`) dengan verifikasi CRC32 (`flate2::Crc`) + fallback streaming ZIP penuh (`zip::ZipArchive`) sambil mempertahankan *offline fast-path* untuk `.endfield-launcher-version.json` eksisting.
- `crates/game-cdn/tests/endfield_launcher.rs` & `crates/backend-linux/tests/endfield_runtime_sync.rs`: memperbarui seluruh mock server dan suite tes untuk memverifikasi manifest resmi Gryphline, HTTP Range ZIP `206`, verifikasi CRC32 *Central Directory*, fallback `200 OK`, redirect guard, dan interruption cleanup.
- Membersihkan seluruh referensi host/launcher pihak ketiga dari 7 dokumen perencanaan di `docs/brains/` dan `docs/superpowers/`.

## Lokasi Commit & File Berubah

- **Branch:** `main`
- **Daftar Commit:**
  - `41d8b1c` — feat(game-cdn): migrate Endfield Games.exe sync to official Gryphline API via HTTP Range ZIP
- **File yang Berubah:**
  - `[M] crates/game-cdn/src/endfield_launcher.rs`
  - `[M] crates/game-cdn/src/lib.rs`
  - `[M] crates/game-cdn/tests/endfield_launcher.rs`
  - `[M] crates/backend-linux/tests/endfield_runtime_sync.rs`
  - `[M] docs/brains/design/2026-12-05-endfield-suspend-bridge-design.md`
  - `[M] docs/brains/plan/2026-12-05-endfield-suspend-bridge-plan.md`
  - `[M] docs/superpowers/plans/2026-11-14-dolphin-launcher-fase-1.md`
  - `[M] docs/superpowers/plans/2026-11-15-linux-proton-backend.md`
  - `[M] docs/superpowers/specs/2026-11-15-linux-proton-backend-design.md`
  - `[M] docs/superpowers/specs/2026-11-17-direct-game-download-design.md`
  - `[M] docs/superpowers/specs/2026-11-17-steamrt-direct-and-setup-design.md`

## Catatan Dampak & Regresi (Untuk systematic-debugging)

- **Area / Fitur Terdampak:** `dolphin-game-cdn` (`endfield_launcher`) dan `dolphin-backend-linux` (`endfield_runtime_sync`).
- **Verifikasi:** `cargo test -p dolphin-game-cdn --test endfield_launcher` (4/4 lulus), `cargo test -p dolphin-backend-linux --test endfield_runtime_sync` (4/4 lulus), `cargo clippy --workspace --all-targets -- -D warnings` (0 warning).
