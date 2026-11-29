# Rencana Implementasi: Layout Dock Kiri, Sinkronisasi Dinamis, Concurrency & Worker Pool, Transisi Video, dan Queue Preempt

**Tujuan:** Merapikan layout dock kiri (tanpa sidebar/drawer buka-tutup, tanpa logo HX atas, tanpa `endfield`, icon grayscale saat belum terinstall, `Sources` pindah ke Settings), menyinkronkan versi & ukuran disk secara dinamis, memperbaiki layout tombol Background Media di Settings, mengaktifkan `max_concurrent_downloads = 3` + `download_workers` (1–8, default 6) dengan pembagian rata adil + speed limit global, menghilangkan jeda transisi video, serta mendukung `Resume` dari queue dengan auto-preempt ke `Queued`.

**Arsitektur:** Perubahan terbagi menjadi 6 task terstruktur di `shared/domain`, `backend/api`, `backend/mock`, `backend/linux`, dan `frontend/ui_shell`, dengan verifikasi `cargo clippy --workspace --all-targets --all-features -- -D warnings` dan `cargo test --workspace` di setiap akhir milestone.

---

### Task 1: Domain Settings (`download_workers`, `max_concurrent_downloads = 3`) & Hapus `endfield`
**File:**
- Modify: `shared/domain/src/catalog.rs`
- Modify: `shared/domain/src/settings.rs`
- Modify: `backend/linux/src/presets.rs`
- Modify: `backend/linux/src/store.rs`
- Modify: `backend/mock/src/fixtures.rs` & `backend/mock/src/lib.rs`
- Modify: `frontend/ui_shell/src/state/profile.rs`
- Modify: test terkait di `shared/domain/tests/`, `backend/linux/tests/`, `backend/mock/tests/`, `frontend/ui_shell/tests/`

**Langkah:**
1. Tambahkan `download_workers: u32` (default `6`, validasi `1..=8`) pada `GlobalSettings`, `GlobalSettingsPatch`, dan `PersistedGlobalSettings`.
2. Pastikan default `max_concurrent_downloads` adalah `3` di `GlobalSettings` & `PersistedGlobalSettings`.
3. Hapus seluruh entri dan referensi `endfield` dari katalog (`BUILTIN_GAME_CATALOG`), preset (`endfield`), avatar/profile, dan test.
4. Verifikasi dengan `cargo test -p dolphin-domain`.

---

### Task 2: Fair Global Worker Pool, Multi-Game Concurrency (`max_concurrent_downloads`), Speed Limit Dinamis, & Queue Preempt
**File:**
- Modify: `backend/linux/src/game_downloader.rs`
- Modify: `backend/linux/src/queue.rs`
- Modify: `backend/linux/src/lib.rs`
- Modify: `backend/linux/tests/game_downloader.rs` & `backend/linux/tests/linux_backend_e2e.rs`

**Langkah:**
1. Ganti `game_download_lock: Mutex<()>` tunggal dengan scheduler berbasis `max_concurrent_downloads` sehingga hingga `N` game dapat berjalan paralel dan otomatis mempromosikan job `Queued` berikutnya saat slot kosong.
2. Implementasikan `FairWorkerPool` global (`Arc<tokio::sync::Semaphore>` berkapasitas `download_workers` 1–8) dengan kuota minimal adil per job aktif (`max(1, download_workers / active_jobs)`) + work-stealing FIFO agar semua worker tetap terpakai rata (misal 4 worker untuk 3 game aktif).
3. Hubungkan `SharedRateLimiter` global ke seluruh job download aktif dan perbarui batas `max_download_speed_kbps` secara real-time saat `update_global_settings` dipanggil.
4. Perbarui logika `Resume` untuk item berstatus `Queued` maupun `Paused`: jika slot `max_concurrent_downloads` penuh, otomatis pause job aktif paling lama/terakhir dan kembalikan ke status `Queued` (preempt), lalu jalankan job yang baru di-resume.

---

### Task 3: Sinkronisasi Versi Ringan & Ukuran On-Disk Dinamis (`bootstrap` + `GameExited`)
**File:**
- Modify: `backend/linux/src/lib.rs`
- Modify: `backend/linux/tests/linux_backend_e2e.rs`

**Langkah:**
1. Pada `bootstrap()`, baca versi terinstall dari marker lokal secara cepat dan lakukan cek ringan `latest_version` di background (hanya index JSON kecil, tanpa manifest penuh dan tanpa memicu download media).
2. Hitung ulang ukuran on-disk (`calculate_dir_size_bytes`) secara asinkron di `bootstrap()` **dan setiap kali game selesai dijalankan (`GameExited`)**, lalu emit `LibrarySynced` & `InstallSelected` dengan tetap mempertahankan `latest_versions` dan `media_cache`.

---

### Task 4: Layout Dock Kiri (Tanpa Drawer & Logo HX, Icon Grayscale), Hapus Kotak Path & Proton Chip Belum Terinstall
**File:**
- Modify: `frontend/ui_shell/src/views/mod.rs`
- Modify: `frontend/ui_shell/src/views/sidebar.rs`
- Modify: `frontend/ui_shell/src/views/root_shell.rs`
- Modify: `frontend/ui_shell/src/views/home_overlays.rs`
- Modify: `frontend/ui_shell/src/state/navigation.rs`
- Modify: `frontend/ui_shell/tests/sidebar_reorder_state.rs`, `navigation_and_lru.rs`, `home_overlays_format.rs`

**Langkah:**
1. Hapus logo `HX` di bagian atas `Sidebar` dan hapus tombol buka-tutup `ManifestsDrawer` (`+ / x`).
2. Render seluruh game dari katalog langsung di dock kiri (`Sidebar`). Game yang belum terinstall ikonnya dirender **abu-abu (grayscale)**; setelah terinstall tampil **berwarna asli**.
3. Klik ikon game mana pun di dock kiri langsung berpindah halaman ke game tersebut (`select_catalog_game` / `select_install`), menampilkan background dan tombol utama `Download` (modal `DownloadGameModal` baru muncul saat tombol `Download` diklik).
4. Di `HomeOverlaysView`:
   - Saat `!has_install`: jangan tampilkan `v0.0.0` maupun ukuran statis `42.0 GB` (tampilkan badge `"Not Installed"`).
   - Sembunyikan chip Proton jika game belum terinstall atau Proton belum dipilih (`runner.is_empty()`).
   - Hapus kotak path direktori game di bawah deskripsi.

---

### Task 5: Perbaikan Layout Settings (`IslandSettingsPanel`), Tombol `Manifest Sources`, Worker Input, & Queue `Resume` (`IslandDownloadsPanel`)
**File:**
- Modify: `frontend/ui_shell/src/views/island_panels/settings_panel.rs`
- Modify: `frontend/ui_shell/src/views/island_panels/downloads_panel.rs`
- Modify: `frontend/ui_shell/src/state/settings_helpers.rs`
- Modify: `frontend/ui_shell/tests/pages_state.rs` & `notification_island.rs`

**Langkah:**
1. Ubah kartu **Default Background Media & Updates** di `IslandSettingsPanel` menjadi tata letak vertikal responsif (judul + deskripsi di atas; tombol `Video`, `Image`, `Check Updates`, dan tombol baru **`Manifest Sources`** di baris bawah dengan flex wrap agar tidak terpotong).
2. Tambahkan input **Workers (1–8)** di bagian `Downloads` pada `IslandSettingsPanel` bersama `Max Concurrent` dan `Speed Limit` serta validasi + wiring ke `GlobalSettingsPatch`.
3. Tambahkan tombol **`Resume`** pada item `Queued` di `IslandDownloadsPanel` (`Up Next`) yang memanggil backend resume (dengan auto-preempt jika slot penuh).

---

### Task 6: Transisi Video Ready-First (`BackgroundStage`) & Verifikasi Akhir Workspace
**File:**
- Modify: `frontend/ui_shell/src/views/background_stage.rs`
- Modify: `frontend/ui_shell/tests/background_stage.rs`

**Langkah:**
1. Simpan cache frame pertama video di memori (berdasarkan `video_path`).
2. Saat berpindah ke game dengan mode `Video` yang file videonya sudah ada di disk cache, langsung tampilkan frame video yang siap / mulai decoder sebelum animasi transisi fade agar tidak ada jeda gambar statis -> video.
3. Jalankan `cargo clippy --workspace --all-targets --all-features -- -D warnings` dan `cargo test --workspace` untuk verifikasi penuh.
