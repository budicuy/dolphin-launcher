# Desain: Import Berbasis Folder Independen & Progres Unduhan Real-Time

## 1. Tujuan & Latar Belakang

Saat pengguna mengimpor instalasi game eksisting yang memiliki struktur direktori bertingkat (seperti *Wuthering Waves* dengan `Client/Binaries/Win64/Client-Win64-Shipping.exe`) lalu menjalankan *Verify & Sync* / *Optional Pack Sync*, ditemukan tiga masalah yang saling berkaitan:

1. **Salah penentuan root folder saat import:** Modal import mengambil direct parent dari file `.exe` (`.../Client/Binaries/Win64`) alih-alih root game sebenarnya (`01a1da90-.../`). Akibatnya manifest asset (`Client/Content/...`) dianggap tidak ada sehingga seluruh ~82 GB game diunduh ulang ke dalam subfolder `Client/Binaries/Win64/Client/`. Logika import juga masih tersebar di 4 file (`download_game/mod.rs`, `download_game/view.rs`, `popups/mod.rs`, `ops/library_ops.rs`) tanpa modul independen.
2. **Progres terlihat membeku saat mengunduh file besar:** `emit_progress` hanya dipanggil setelah 1 file penuh selesai diunduh dan diverifikasi MD5. Ketika semua worker paralel mengunduh file `.pak` berukuran 1–7 GB, UI tidak menerima update event apa pun selama bermenit-menit.
3. **Metrik `Net`, `Disk`, dan `ETA` palsu:** `speed_bps` menghitung `total_bytes_done / elapsed_since_start`, mencampur puluhan GB file lama/ter-verify dari disk dengan unduhan jaringan baru sehingga memunculkan angka palsu (mis. `Net 2.00 GB/s`, `Disk 1.00 GB/s` hardcoded `speed_bps / 2`, `ETA 22s`).

### Tujuan Utama
- Memilih **folder game langsung** saat *Import Existing Installation* tanpa mewajibkan memilih file `.exe` di alur normal.
- Memisahkan seluruh logika import menjadi modul independen (sejajar dengan pola [game_focus.rs](file:///home/budicuy/Dokumen/PROJEK/dolphin-launcher/frontend/ui_shell/src/game_focus.rs)) baik di backend ([game_import.rs](file:///home/budicuy/Dokumen/PROJEK/dolphin-launcher/backend/linux/src/game_import.rs)) maupun aturan modal UI ([import_rules.rs](file:///home/budicuy/Dokumen/PROJEK/dolphin-launcher/frontend/ui_shell/src/popups/download_game/import_rules.rs)).
- Memancarkan progres ter-throttle per-chunk dari dalam worker download dan proses hashing file besar agar UI terus bergerak mulus.
- Menghitung `Net` (unduhan jaringan), `Disk` (baca-verifikasi + tulis disk), dan `ETA` secara terpisah menggunakan *sliding window* terbaru (~2 detik) dari delta byte aktual.

### Bukan Tujuan (Non-Goals) & Anti-Goals
- **Non-Goal:** Menghapus kemampuan mengedit path `.exe` manual di *Game Settings → General* setelah game terimpor.
- **Non-Goal:** Menghapus otomatis folder duplikat pengguna di disk oleh kode migrasi otomatis; pembersihan folder lama dilakukan terpisah/eksplisit.
- **Anti-Goal:** Jangan menggeser `install_path` secara diam-diam ke subfolder `.exe`, jangan mengirim event GPUI per setiap chunk TCP tanpa throttle, dan jangan menghitung `disk_bps` sebagai `net_bps / 2`.

---

## 2. Pendekatan yang Dipertimbangkan & Pilihan

1. **Pendekatan A — Folder-First + Auto-Resolve Independen + Optional Fallback Override (Dipilih):**
   - Di mode *Import Existing*, UI cukup meminta **Existing Game Directory \***.
   - Modul independen `game_import` di backend otomatis menormalkan subfolder nyasar ke root game sebenarnya dan menentukan `executable_path` dari manifest `spec.executable_rel_path` (atau pemindai kandidat `.exe` yang aman untuk non-katalog).
   - Field input manual `.exe` disembunyikan di alur normal, namun tetap dapat dibuka sebagai fallback opsional bila pengguna mengaktifkan override manual atau backend mengembalikan kebutuhan disambiguasi `.exe`.
   - *Trade-off:* Kompatibel penuh dengan `CreateInstallRequest` (`executable_path` boleh kosong pada mode folder-only), mudah diuji terpisah, dan tetap fleksibel untuk game non-standar.
2. **Pendekatan B — Strict Folder-Only Khusus Game Manifest (Ditolak):**
   - Menghapus konsep path `.exe` sama sekali dan menolak instalasi yang tidak persis cocok dengan manifest bawaan.
   - *Alasan ditolak:* Memutus fleksibilitas import game non-katalog atau instalasi kustom di luar manifest bawaan.

---

## 3. Rancangan Teknis per Komponen

### A. Modul Independen `backend/linux/src/game_import.rs`
Mengisolasi seluruh logika *Import Existing* dari `ops/library_ops.rs`:
- **Tipe & API murni:**
  - `resolve_existing_install(selected_dir: &Path, explicit_executable: Option<&Path>, spec: Option<&GameManifestSpec>) -> Result<ResolvedImportInstall, BackendError>`
  - `normalize_game_root(selected_dir: &Path, spec: Option<&GameManifestSpec>) -> PathBuf`
  - Menghasilkan `{ root_dir, executable_path, detected_version }`.
- **Aturan normalisasi `root_dir`:**
  1. Jika `selected_dir` sudah mengandung `.dolphin-manifest.json`, penanda versi lokal (`config.ini` / `launcherDownloadConfig.json`), atau `<selected_dir>/<spec.executable_rel_path>` -> gunakan `selected_dir`.
  2. Jika `spec.executable_rel_path` memiliki subdirektori (mis. `Client/Binaries/Win64/Client-Win64-Shipping.exe`), periksa apakah akhiran komponen `selected_dir` cocok dengan prefiks parent relatif tersebut (`Client`, `Client/Binaries`, atau `Client/Binaries/Win64`) dan root di atasnya valid -> otomatis naik ke root sebenarnya.
  3. Untuk `Wuthering Waves`, jika pengguna menunjuk root dan `Wuthering Waves.exe` ada sementara `Client/Binaries/Win64/Client-Win64-Shipping.exe` ada, pilih `Client/Binaries/Win64/Client-Win64-Shipping.exe`. Jika `Client-Win64-Shipping.exe` belum ada namun `Wuthering Waves.exe` ada di root, pakai `Wuthering Waves.exe`.
  4. Untuk non-manifest (tanpa `spec`) saat `explicit_executable` kosong: pindai dangkal (`depth <= 3`) mencari `.exe` kandidat non-helper (mengabaikan `ClearThirdParty.exe`, `CrashSight*`, `KRWebView*`, `ACE-Setup*`, `UnityCrashHandler*`, `vc_redist*`, `unins*`). Jika ditemukan 1 kandidat kuat -> pilih otomatis; jika 0 atau >1 ambigu -> kembalikan `BackendError::Validation` yang jelas meminta pengguna mengisi override `.exe`.
  5. Selalu pastikan `root_dir` adalah direktori yang ada di disk (kanonikal/tervalidasi) dan `executable_path` benar-benar ada sebelum menyimpan ke `config.json`.
- **Integrasi `ops/library_ops.rs`:** `add_install_impl` untuk cabang `req.existing_install` cukup memanggil `game_import::resolve_existing_install(...)` lalu menghitung ukuran direktori root dengan `calculate_dir_size_bytes`.

### B. Pemisahan Aturan UI di `frontend/ui_shell/src/popups/download_game/import_rules.rs`
Sejajar dengan `game_focus.rs`:
- Fungsi murni helper untuk modal import:
  - `ImportFormMode` / `should_show_executable_override(existing_install: bool, manual_override_open: bool) -> bool`
  - `build_import_or_download_request(...)` (tetap menjaga `build_download_request` bersih atau memisahkan builder import yang mengisi `executable_path` hanya saat override aktif; saat normal mengirim `""` sehingga backend menormalisasi folder + resolves `.exe`).
- **Perilaku UI (`DownloadGameModal` & `view.rs`):**
  - Saat toggle `Import Existing Installation` aktif:
    - Tampilkan `Existing Game Directory *` sebagai field path game utama (tidak lagi otomatis ditimpa oleh pilihan `.exe`).
    - Sembunyikan field `Game Executable Path (.exe)` di alur standar; ganti dengan kontrol ringkas opsional (`Override Executable (.exe)` / otomatis terbuka dengan banner ringkas apabila submit gagal karena perlu disambiguasi `.exe` manual).
    - Hapus perilaku lama `sync_install_dir_from_executable` yang menimpa `install_dir` ke parent langsung `.exe`.

### C. Streaming Progres Per-Chunk & Sliding-Window `Net` / `Disk` Throughput
- **Model Domain ([shared/domain/src/queue.rs](file:///home/budicuy/Dokumen/PROJEK/dolphin-launcher/shared/domain/src/queue.rs)):**
  - `JobProgressSample` memisahkan ketiga metrik secara eksplisit:
    - `speed_bps: u64` — laju penyelesaian pekerjaan efektif pada *sliding window* terbaru (~2 detik) dari delta `bytes_downloaded` yang benar-benar dikerjakan (`window_done_bytes / window_secs`, **tidak** memasukkan lompatan offset resume `.hxpart` yang dilewati). Nilai ini dipakai untuk baris job, Home HUD pill, dan kalkulasi `ETA`.
    - `net_bps: u64` — laju unduhan jaringan HTTP nyata (hanya byte yang diterima dari HTTP response stream; bernilai `0` selama fase verifikasi file lokal murni).
    - `disk_bps: u64` — laju I/O disk nyata (akumulasi baca MD5 + tulis file `.hxpart` / chunk pada *sliding window* yang sama).
  - Tambahkan helper konstruktor bila diperlukan untuk emitter selain *game downloader* (`runtime.rs`, `proton_installer.rs`) dan perbarui `QueueState::record_progress` di [queue.rs](file:///home/budicuy/Dokumen/PROJEK/dolphin-launcher/frontend/ui_shell/src/state/queue.rs) untuk memetakan `TelemetrySample { net_bps: sample.net_bps, disk_bps: sample.disk_bps }` langsung (menghapus `sample.speed_bps / 2`).
- **Pelacakan Progres & Throughput Nyata (`game_downloader`):**
  - Tambahkan coordinator `ProgressTracker` di `game_downloader/mod.rs` dengan empat penghitung:
    1. `total_done` (`bytes_downloaded` & `progress`): total byte pekerjaan terselesaikan sejauh ini (file terverifikasi + offset `.hxpart` yang di-resume + byte unduhan baru).
    2. `window_done_bytes`: delta byte pekerjaan aktif yang benar-benar diproses di jendela ~2 detik terakhir (untuk `speed_bps` & `ETA`, tidak ikut melonjak saat skip offset `.hxpart` yang sudah ada di disk).
    3. `net_bytes`: byte HTTP aktual dari `resp.chunk()`.
    4. `disk_bytes`: byte baca-verifikasi MD5 dan tulis disk aktual.
  - **Aturan pelacakan MD5 (`disk_and_hash.rs`):**
    - Pengecekan cepat `meta.len() != expected_size` langsung gagal tanpa baca disk.
    - Saat memverifikasi file eksisting (`target_path` atau `.hxpart` lengkap hasil resume, mode `report_progress = true`), `compute_file_md5_blocking` melaporkan progres per batch baca (mis. tiap `~1–4 MiB`) ke `total_done`, `window_done_bytes`, dan `disk_bytes` sehingga bar tidak membeku di file 4–7 GB (termasuk pada HDD). Jika terjadi kasus langka file berukuran sama gagal MD5, jumlah byte yang sempat ditambahkan untuk file itu dikurangi kembali (`rollback`) dari `total_done` sebelum mengunduh ulang.
    - Saat verifikasi ulang `.hxpart` tepat setelah unduhan selesai (`report_progress = false`), byte file sudah terhitung saat unduhan sehingga MD5 hanya menambah `disk_bytes` (tidak menghitung ganda `total_done`).
  - **Throttle:** `ProgressTracker::maybe_emit(...)` dipanggil di dalam loop chunk `kuro_worker` (`resp.chunk()`), `sophon_worker` (chunk HTTP + penulisan chunk), serta loop baca MD5 file besar dengan interval throttle `>= 250ms` agar UI bergerak mulus tanpa membanjiri channel GPUI.
- **Kalkulasi ETA ([downloads_panel.rs](file:///home/budicuy/Dokumen/PROJEK/dolphin-launcher/frontend/ui_shell/src/views/island_panels/downloads_panel.rs)):**
  - `format_eta(remaining, speed)` langsung memakai `sample.speed_bps` (yang sudah mencerminkan laju penyelesaian pekerjaan aktual pada *sliding window* ~2 detik — baik saat fase verifikasi lokal, unduhan Kuro langsung, dekompresi Sophon ke ukuran uncompressed `total_bytes`, maupun worker campuran). `Net` dan `Disk` pada grafik & header menggunakan `TelemetrySample.net_bps` dan `TelemetrySample.disk_bps` masing-masing.

---

## 4. Batasan & Pertimbangan Lain
- Tetap mematuhi seluruh aturan token desain UI (tanpa `px(...)` atau literal warna di luar `tokens.rs`) dan tidak menambahkan animasi berulang.
- Seluruh logika baru (`game_import`, `import_rules`, `ProgressTracker`) harus memiliki unit/integration test TDD yang menguji jalur folder bertingkat WuWa, pemulihan subfolder `Client/Binaries/Win64`, fallback non-manifest, emisi progres per-chunk pada file parsial/multi-chunk, dan metrik `Net` vs `Disk` pada fase verify vs download.
