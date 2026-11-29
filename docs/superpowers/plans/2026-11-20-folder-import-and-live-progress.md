# Rencana Implementasi Import Berbasis Folder Independen & Progres Unduhan Real-Time

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Mengisolasi logika *Import Existing* berbasis folder langsung ke modul independen backend & UI serta menghadirkan progres chunk/MD5 *real-time* beserta metrik `Net`, `Disk`, dan `ETA` berbasis *sliding window* yang akurat.

**Architecture:** `JobProgressSample` di `shared/domain` memisahkan `speed_bps` (laju penyelesaian pekerjaan efektif untuk ETA), `net_bps` (HTTP stream nyata), dan `disk_bps` (baca-verify MD5 + tulis disk nyata). Di backend, `backend/linux/src/game_import.rs` memisahkan normalisasi root dan resolusi `.exe` dari `ops/library_ops.rs`, sementara `game_downloader` memakai `ProgressTracker` ber-jendela ~2 detik di dalam loop chunk dan blok MD5 (`>= 250ms` throttle). Di UI, `frontend/ui_shell/src/popups/download_game/import_rules.rs` menyederhanakan alur *Import Existing* agar cukup memilih **Existing Game Directory**, menyembunyikan `.exe` kecuali sebagai override fallback opsional.

**Tech Stack:** Rust, GPUI (`gpui-ce`), Tokio async runtime, `reqwest`, `md-5`, `serde_json`, `tempfile`.

**Spec:** `docs/superpowers/specs/2026-11-20-folder-import-and-live-progress-design.md`

## Global Constraints

- Bahasa kode & UI mengikuti konvensi modul masing-masing, tanpa memperkenalkan `px(...)` atau literal warna di luar `frontend/ui_kit/src/tokens.rs` maupun animasi `.repeat(` di `frontend/ui_shell/src/views`.
- Tidak ada pengubahan folder duplikat pengguna di PC secara otomatis di dalam kode aplikasi; `game_import` hanya menormalkan & memvalidasi path yang dipilih tanpa menghapus data pengguna.
- Throttle event `JobProgress` per worker/tracker minimal `250ms` agar channel GPUI tidak terbanjiri chunk TCP.
- Dilarang menghitung `disk_bps` sebagai `speed_bps / 2`, dilarang mencampur byte offset `.hxpart` yang dilewati pada resume ke perhitungan kecepatan `net_bps`/`speed_bps`, dan dilarang menimpa `install_dir` dengan parent langsung `.exe`.

## Review Focus

- Pengguna menunjuk subfolder bertingkat (`.../Client/Binaries/Win64` atau `.../Client`) saat mengimpor *Wuthering Waves*: `normalize_game_root` wajib naik ke root `.../` yang berisi `Client/Content` & `.dolphin-manifest.json` (bukan menyimpan subfolder dan mengunduh ulang 82 GB).
- Kegagalan hash MD5 pada file berukuran identik saat verifikasi eksisting (`VerifyRepair` / `Update`): byte tentatif untuk file tersebut wajib di-rollback dari `total_done` agar progres tidak melampaui `total_bytes` atau terkunci di 100% sebelum diunduh ulang.
- Resume file `.hxpart` besar (~37 GB): `bytes_downloaded` melonjak ke offset awal agar persentase akurat, sedangkan `net_bps`, `disk_bps`, dan `speed_bps` tetap mencerminkan delta aktif ~2 detik terakhir tanpa lonjakan `GB/s` palsu maupun `ETA` beberapa detik yang menyesatkan.
- Verifikasi file lokal murni (*Verify & Sync* saat file sudah lengkap di disk): `TelemetrySample.net_bps` harus tetap `0 B/s`, `TelemetrySample.disk_bps > 0`, `JobProgressSample.speed_bps > 0` untuk ETA, dan progres tetap memancar bertahap selama hashing file besar.
- Direktori game non-katalog berisi biner utilitas (`ClearThirdParty.exe`, `CrashSight64.exe`, `KRWebView.exe`) atau beberapa `.exe` game: biner utilitas diabaikan otomatis; bila tetap ambigu (>1 atau 0 kandidat), error validasi memicu UI membuka field opsional *Override Executable (.exe)* tanpa menimpa folder yang sudah diisi pengguna.

---

### Task 1: Model Telemetri Eksplisit (`speed_bps`, `net_bps`, `disk_bps`) di `shared/domain` & `QueueState`

**Files:**
- Modify: `shared/domain/src/queue.rs:51-66`
- Modify: `frontend/ui_shell/src/state/queue.rs:58-77`
- Modify: `backend/linux/src/runtime.rs:350-366`
- Modify: `backend/linux/src/proton_installer.rs:250-390`
- Modify: `backend/linux/src/game_downloader/mod.rs:111-133`
- Modify: `frontend/ui_shell/tests/store_and_assets.rs:133-155,348-370`
- Modify: `frontend/ui_shell/tests/island_panels.rs:120-136`
- Modify: `frontend/ui_shell/tests/reactive_gpui.rs:764-776,880-892`
- Modify: `frontend/ui_shell/tests/home_overlays_format.rs:163-175`
- Modify: `frontend/app/tests/cli_and_startup.rs:128-140`

**Interfaces:**
- Produces: `JobProgressSample` di `shared/domain/src/queue.rs` dengan field `{ job_id, progress, bytes_downloaded, total_bytes, speed_bps, net_bps, disk_bps }` serta konstruktor `JobProgressSample::new(job_id, progress, bytes_downloaded, total_bytes, speed_bps, net_bps, disk_bps)` jika membantu, dan `QueueState::record_progress` memetakan `TelemetrySample { net_bps: sample.net_bps, disk_bps: sample.disk_bps }`.

- [ ] **Step 1: Tulis failing test di `frontend/ui_shell/tests/store_and_assets.rs`**

Tambahkan `record_progress_records_separate_net_and_disk_telemetry_without_halving`:
- Dorong sampel verifikasi murni `{ progress: 0.25, bytes_downloaded: 250, total_bytes: 1000, speed_bps: 800_000_000, net_bps: 0, disk_bps: 800_000_000 }` → asser `telemetry_samples().back() == Some(&TelemetrySample { net_bps: 0, disk_bps: 800_000_000 })` dan `live_stats_for(...)` mengembalikan `speed_bps == 800_000_000`.
- Dorong sampel unduhan aktif `{ speed_bps: 14_000_000, net_bps: 14_000_000, disk_bps: 28_000_000 }` → asser `telemetry_samples().back() == Some(&TelemetrySample { net_bps: 14_000_000, disk_bps: 28_000_000 })`.

- [ ] **Step 2: Jalankan test untuk memverifikasi status gagal (RED)**

Run: `cargo test -p dolphin-ui-shell --test store_and_assets record_progress_records_separate_net_and_disk_telemetry`
Expected: FAIL (`no field named net_bps on JobProgressSample`).

- [ ] **Step 3: Perbarui `JobProgressSample`, `QueueState::record_progress`, dan seluruh pemanggil eksisting**

- Di `shared/domain/src/queue.rs`: tambahkan `pub net_bps: u64` dan `pub disk_bps: u64` pada `JobProgressSample`.
- Di `frontend/ui_shell/src/state/queue.rs`: ubah `record_progress` memakai `TelemetrySample { net_bps: sample.net_bps, disk_bps: sample.disk_bps }` (hapus `sample.speed_bps / 2`).
- Perbarui literal `JobProgressSample` di `backend/linux/src/runtime.rs` (`net_bps: speed, disk_bps: speed`), `backend/linux/src/proton_installer.rs` (`net_bps: speed_bps, disk_bps: speed_bps` / `0`), `backend/linux/src/game_downloader/mod.rs` (sementara teruskan `speed_bps` hingga Task 4), serta 5 file test (`store_and_assets.rs`, `island_panels.rs`, `reactive_gpui.rs`, `home_overlays_format.rs`, `cli_and_startup.rs`).

- [ ] **Step 4: Verifikasi seluruh workspace mengompilasi & test baru lulus (GREEN)**

Run: `cargo test -p dolphin-ui-shell --test store_and_assets && cargo check --workspace --all-targets`
Expected: `record_progress_records_separate_net_and_disk_telemetry_without_halving ... ok` dan `cargo check` exit code `0`.

- [ ] **Step 5: Commit Task 1**

```bash
git add shared/domain/src/queue.rs frontend/ui_shell/src/state/queue.rs backend/linux/src/runtime.rs backend/linux/src/proton_installer.rs backend/linux/src/game_downloader/mod.rs frontend/ui_shell/tests/ frontend/app/tests/cli_and_startup.rs
git commit -m "feat(domain): separate net_bps and disk_bps from speed_bps on JobProgressSample"
```

---

### Task 2: Modul Independen Backend `game_import` & Integrasi `add_install_impl`

**Files:**
- Create: `backend/linux/src/game_import.rs`
- Modify: `backend/linux/src/lib.rs:3-36`
- Modify: `backend/linux/src/ops/library_ops.rs:391-433`
- Test: `backend/linux/tests/linux_backend_e2e.rs`

**Interfaces:**
- Produces:
  ```rust
  #[derive(Debug, Clone, PartialEq, Eq)]
  pub struct ResolvedImportInstall {
      pub root_dir: PathBuf,
      pub executable_path: PathBuf,
      pub detected_version: Option<String>,
  }

  pub fn normalize_game_root(selected_dir: &Path, spec: Option<&GameManifestSpec>) -> PathBuf;
  pub fn resolve_existing_install(
      selected_dir: &Path,
      explicit_executable: Option<&Path>,
      spec: Option<&GameManifestSpec>,
  ) -> Result<ResolvedImportInstall, BackendError>;
  ```
- Consumed by: `LinuxBackend::add_install_impl` (`backend/linux/src/ops/library_ops.rs`).

- [ ] **Step 1: Tulis failing tests di `backend/linux/tests/linux_backend_e2e.rs`**

Tambahkan `test_e2e_import_existing_normalizes_wuwa_subfolders_and_non_catalog_heuristics`:
1. Buat struktur palsu WuWa dengan root `wuwa_root`: `Wuthering Waves.exe`, `Client/Binaries/Win64/Client-Win64-Shipping.exe`, `Client/Binaries/Win64/ClearThirdParty.exe`, `Client/Content/Paks/pak0.pak`, dan `.dolphin-manifest.json` (`version: "3.8.0"`).
2. Panggil `backend.add_install` untuk game `"wuwa"` dengan `install_dir = ".../Client/Binaries/Win64"`, `executable_path = ""`, `existing_install = true` → verifikasi `details.install_path == wuwa_root`, `details.executable_path == ".../Client/Binaries/Win64/Client-Win64-Shipping.exe"`, `details.version == "3.8.0"`.
3. Panggil `resolve_existing_install` langsung untuk kasus: (a) `selected_dir = ".../Client"` naik ke `wuwa_root`; (b) root yang hanya memiliki `Wuthering Waves.exe` (tanpa `Client-Win64-Shipping.exe`) jatuh ke `Wuthering Waves.exe`; (c) folder non-katalog dengan 1 biner utama + `ClearThirdParty.exe` + `CrashSight64.exe` memilih biner utama; (d) folder non-katalog dengan 2 game `.exe` sejajar dan `explicit_executable = None` mengembalikan `Err(BackendError::Validation(...))` yang menyebut perlu pilih executable manual; (e) `selected_dir` tidak ada atau `explicit_executable` mengarah di luar `root_dir`/tidak ada ditolak.

- [ ] **Step 2: Jalankan test untuk memverifikasi status gagal (RED)**

Run: `cargo test -p dolphin-backend-linux --test linux_backend_e2e test_e2e_import_existing_normalizes`
Expected: FAIL (`unresolved import dolphin_backend_linux::game_import` / `Executable path cannot be empty`).

- [ ] **Step 3: Implementasikan `backend/linux/src/game_import.rs` dan hubungkan ke `ops/library_ops.rs`**

- Di `backend/linux/src/game_import.rs`:
  - `normalize_game_root`: cek dulu apakah `selected_dir` langsung punya `<selected_dir>/<spec.executable_rel_path>`, `.dolphin-manifest.json`, `launcherDownloadConfig.json`, atau `config.ini`. Jika belum, ekstrak komponen direktori induk dari `spec.executable_rel_path` (contoh `["Client", "Binaries", "Win64"]`); periksa akhiran path `selected_dir` (mulai prefix ke penuh: `Client`, `Client/Binaries`, `Client/Binaries/Win64`, plus cek jika `.dolphin-manifest.json` ada 1–3 level di atasnya) dan bila kandidat root valid memiliki penanda/biner game, kembalikan root tersebut.
  - `resolve_existing_install`: validasi `selected_dir.is_dir()`, jalankan `normalize_game_root`, tentukan `executable_path` (explicit yang sudah dinormalisasi dalam root > `spec.executable_rel_path` > fallback `"Wuthering Waves.exe"` khusus `wuwa` saat shipping exe belum ada > pemindai `.exe` dangkal depth `<= 3` yang menyaring biner utilitas `ClearThirdParty`, `CrashSight`, `KRWebView`, `ACE-`, `UnityCrashHandler`, `vc_redist`, `unins`), lalu deteksi versi memakai helper versi lokal (`ops::detect_local_game_version` atau helper bersama di `game_import` + `ops/library_ops.rs`).
- Ekspor `pub mod game_import;` di `backend/linux/src/lib.rs`.
- Di `backend/linux/src/ops/library_ops.rs`: ganti blok inline `if req.existing_install` (baris ~394–427) dengan memanggil `game_import::resolve_existing_install(&install_dir_path, explicit_exe, spec_opt.as_ref())?` dan memakai `resolved.root_dir` sebagai `install_dir_path` sebelum menghitung `installed_size_bytes`.

- [ ] **Step 4: Verifikasi test e2e import lulus (GREEN)**

Run: `cargo test -p dolphin-backend-linux --test linux_backend_e2e`
Expected: Seluruh test `linux_backend_e2e` lulus (`0 failed`).

- [ ] **Step 5: Commit Task 2**

```bash
git add backend/linux/src/game_import.rs backend/linux/src/lib.rs backend/linux/src/ops/library_ops.rs backend/linux/tests/linux_backend_e2e.rs
git commit -m "feat(backend): extract folder-first game_import resolver with root normalization"
```

---

### Task 3: Modul UI Independen `import_rules.rs` & Pembaruan Folder-Only `DownloadGameModal`

**Files:**
- Create: `frontend/ui_shell/src/popups/download_game/import_rules.rs`
- Modify: `frontend/ui_shell/src/popups/download_game/mod.rs`
- Modify: `frontend/ui_shell/src/popups/download_game/view.rs`
- Modify: `frontend/ui_shell/src/popups/mod.rs:33-59`
- Test: `frontend/ui_shell/tests/popups_validation.rs`

**Interfaces:**
- Consumes: Kontrak backend Task 2 bahwa `CreateInstallRequest { existing_install: true, executable_path: "" }` valid dan otomatis dinormalisasi dari `install_dir`.
- Produces: `frontend/ui_shell/src/popups/download_game/import_rules.rs` (`ImportFormState`, `build_modal_submit_request`, `should_reveal_exe_override_on_error`).

- [ ] **Step 1: Tulis failing tests di `frontend/ui_shell/tests/popups_validation.rs`**

Tambahkan & perbarui test di `popups_validation.rs`:
1. `folder_import_rules_hide_exe_by_default_and_open_override_on_ambiguity`:
   - `ImportFormState::default()` dengan `existing_install = true` memiliki `show_executable_override() == false`, membangun `CreateInstallRequest` dengan `executable_path == ""` dan `install_dir` utuh (tanpa diubah ke parent `.exe`).
   - Saat override diaktifkan dengan path `.exe`, `executable_path` terisi tanpa mengubah `install_dir`.
   - `should_reveal_exe_override_on_error` bernilai `true` pada error disambiguasi executable backend (`"executable"`).
2. Perbarui & perluas assertion pada headless GPUI test `DownloadGameModal` di `popups_validation.rs:211-218`:
   - Aktifkan `existing_install_toggle` untuk `"wuwa"`, set `install_dir_input` ke `"/games/WuWa"`, verifikasi secara default override `.exe` tidak aktif dan memanggil `set_executable_path` (jika diset manual sebagai override) **tidak menimpa** `install_dir_input` (`sync_install_dir_from_executable` dihapus).

- [ ] **Step 2: Jalankan test untuk memverifikasi status gagal (RED)**

Run: `cargo test -p dolphin-ui-shell --test popups_validation`
Expected: FAIL (`import_rules` belum ada & `set_executable_path` masih menimpa `install_dir`).

- [ ] **Step 3: Implementasikan `import_rules.rs` dan perbarui `DownloadGameModal`**

- Buat `frontend/ui_shell/src/popups/download_game/import_rules.rs` (mengikuti gaya ringkas & murni `game_focus.rs`) berisi `ImportFormState` (melacak `manual_exe_override` / error auto-detect), `build_modal_submit_request`, dan `should_reveal_exe_override_on_error`.
- Di `frontend/ui_shell/src/popups/download_game/mod.rs`:
  - Hapus `sync_install_dir_from_executable` beserta helper `parent_dir_of_path` dan observer `executable_path_input -> sync_install_dir_from_executable` yang menyebabkan bug salah folder.
  - Simpan `import_state: ImportFormState` (direset di `set_game`).
  - Saat `submit` di mode `existing_install == true` gagal dengan `should_reveal_exe_override_on_error(&err.to_string())`, buka `import_state.reveal_exe_override()` lalu tampilkan pesan inline yang jelas di modal.
- Di `frontend/ui_shell/src/popups/download_game/view.rs`:
  - Di mode `existing_install == true`, baris utama adalah **Existing Game Directory \***.
  - Sembunyikan `executable_path_input` secara default; hanya tampilkan di bawah tombol/baris opsional *"Override Executable (.exe)"* (atau otomatis terbuka saat `import_state.show_executable_override()` aktif).
  - Fokus awal saat `existing_install == true` dan `focus_handles` disesuaikan bersih agar navigasi keyboard `Tab`/`Shift+Tab` tidak memasukkan focus handle tersembunyi.

- [ ] **Step 4: Verifikasi seluruh test `popups_validation` lulus (GREEN)**

Run: `cargo test -p dolphin-ui-shell --test popups_validation`
Expected: Seluruh test `popups_validation` lulus (`0 failed`).

- [ ] **Step 5: Commit Task 3**

```bash
git add frontend/ui_shell/src/popups/download_game/ frontend/ui_shell/src/popups/mod.rs frontend/ui_shell/tests/popups_validation.rs
git commit -m "feat(ui): isolate import_rules and switch Import Existing to folder-first flow"
```

---

### Task 4: Live Per-Chunk / MD5 Progress & Sliding-Window `Net` / `Disk` / `ETA` di `game_downloader`

**Files:**
- Modify: `backend/linux/src/game_downloader/mod.rs`
- Modify: `backend/linux/src/game_downloader/disk_and_hash.rs`
- Modify: `backend/linux/src/game_downloader/kuro_worker.rs`
- Modify: `backend/linux/src/game_downloader/sophon_worker.rs`
- Test: `backend/linux/tests/game_downloader.rs`

**Interfaces:**
- Consumes: `JobProgressSample { job_id, progress, bytes_downloaded, total_bytes, speed_bps, net_bps, disk_bps }` dari Task 1.
- Produces: `ProgressTracker` internal di `game_downloader` dipakai di `run_game_download_job_with_shared`, `kuro_worker`, `sophon_worker`, dan `disk_and_hash`.

- [ ] **Step 1: Tulis failing tests di `backend/linux/tests/game_downloader.rs`**

Tambahkan 3 test deterministik:
1. `test_kuro_emits_throttled_midfile_progress_and_excludes_resumed_offset_from_speed`:
   - Sajikan 1 file Kuro besar (~1 MiB) yang dikirim dalam chunk lambat (>= 600ms total dengan jeda antar chunk) + file parsial `.hxpart` awal 512 KiB (resumed).
   - Verifikasi `JobProgressSample` terpancar **lebih dari 1 kali sebelum file selesai** (`bytes_downloaded > 512 KiB && bytes_downloaded < total_bytes`), dan `speed_bps` / `net_bps` tidak melonjak menghitung ulang 512 KiB `.hxpart` resume (`net_bps < 2_000_000` alih-alih puluhan MB/s palsu).
2. `test_verify_existing_only_reports_zero_net_positive_disk_and_rolls_back_mismatch`:
   - Sajikan skenario `VerifyRepair`: (a) file lengkap sudah valid di disk (~256 KiB) → verifikasi `net_bps == 0` dan `disk_bps > 0`, `speed_bps > 0`; (b) file berukuran sama di disk namun MD5 korup/berbeda, diikuti server HTTP melayani file valid → verifikasi selama job berlangsung `bytes_downloaded` tidak melampaui `total_bytes` (rollback berjalan) dan hasil akhir terunduh & valid MD5.
3. `test_sophon_telemetry_separates_compressed_net_from_uncompressed_progress_and_no_postdownload_double_count`:
   - Sajikan Sophon zstd chunk terkompresi (~256 KiB uncompressed) → verifikasi `bytes_downloaded == total_bytes`, `net_bps > 0`, `disk_bps > 0`, serta progres intermediate tidak melebihi `total_bytes`.

- [ ] **Step 2: Jalankan test untuk memverifikasi status gagal (RED)**

Run: `cargo test -p dolphin-backend-linux --test game_downloader`
Expected: FAIL (hanya 1 event selesai per file, `speed_bps` melonjak oleh `bytes_done` resume, `net_bps == speed_bps`).

- [ ] **Step 3: Implementasikan `ProgressTracker` (sliding window ~2s) dan wiring di worker + hash**

- Di `backend/linux/src/game_downloader/mod.rs`:
  - Buat `ProgressTracker`:
    - Menyimpan atomik/terkunci: `total_done: AtomicU64`, `window_done_bytes: AtomicU64`, `net_bytes: AtomicU64`, `disk_bytes: AtomicU64`, `total_bytes: u64`, dan window sampling (~`2000ms` dengan minimal delta aman >= `50ms` pada sampel awal serta throttle emisi `250ms` via `last_emit`).
    - Metode: `add_resumed_offset(n)` (menambah `total_done` saja, **tidak** menambah `window_done_bytes`/`net_bytes`/`disk_bytes`), `add_net_and_disk(net, written, done)` (untuk chunk stream/uncompressed), `add_verify_disk(read_bytes, advance_progress)` (`advance_progress == true` menambah `total_done`, `window_done_bytes`, `disk_bytes`; `false` menambah `disk_bytes` saja), `rollback_verify_progress(n)` (`fetch_sub` tentatif pada mismatch), serta `maybe_emit(force: bool)` yang menghitung laju jendela `~2s` (menggeser checkpoint saat jendela terlewati atau menghitung rata-rata jendela berjalan bersih).
- Di `backend/linux/src/game_downloader/disk_and_hash.rs`:
  - Ubah `file_matches_size_and_md5` (atau tambah `file_matches_size_and_md5_with_progress(..., tracker: Option<&ProgressTracker>, report_progress: bool)`) agar `compute_file_md5_blocking` melaporkan setiap batch `>= 1 MiB` (atau saat EOF) ke `tracker`: jika `report_progress == true`, kumpulkan `added_bytes`; bila hash ternyata mismatch atau error baca, panggil `tracker.rollback_verify_progress(added_bytes)`.
- Di `backend/linux/src/game_downloader/kuro_worker.rs`:
  - Pakai `report_progress: true` saat verifikasi awal `target_path` & completed `.hxpart` sebelum rename; pakai `add_resumed_offset(existing_len)` saat HTTP 206 resume; panggil `tracker.add_net_and_disk(chunk_len, chunk_len, chunk_len)` + `tracker.maybe_emit(false)` di dalam loop `resp.chunk()`; dan pakai `report_progress: false` saat verifikasi MD5 `.hxpart` pasca-unduhan.
- Di `backend/linux/src/game_downloader/sophon_worker.rs`:
  - Panggil `tracker.add_net_bytes(chunk_len)` + `tracker.maybe_emit(false)` di dalam `download_bytes_cancellable`, `add_resumed_offset` pada `already` completed chunk, `add_verify_disk` / `add_disk_write_and_done(decompressed_len)` saat menulis chunk, dan `report_progress: false` pada verifikasi akhir `.hxpart`.

- [ ] **Step 4: Verifikasi seluruh suite workspace lulus & build clean**

Run: `make clippy && make test && make build`
Expected: Exit code `0`, seluruh unit/integration test (`game_downloader`, `linux_backend_e2e`, `popups_validation`, `store_and_assets`, dll.) lulus tanpa warning.

- [ ] **Step 5: Commit Task 4**

```bash
git add backend/linux/src/game_downloader/ backend/linux/tests/game_downloader.rs
git commit -m "feat(downloader): stream per-chunk progress and sliding-window net/disk/ETA metrics"
```
