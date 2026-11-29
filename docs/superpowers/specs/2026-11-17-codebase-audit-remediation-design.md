# Desain Perbaikan Hasil Audit Codebase Dolphin Launcher

## 1. Tujuan
Menyelesaikan temuan audit keamanan memori, potensi bug *concurrency*, *race condition* pada unduhan/antrean/launch, kebocoran *resource* (proses anak, *temp file*, koleksi tak terbatas), pemblokiran I/O pada *async/UI thread*, serta bug interaksi UI dan validasi di seluruh workspace Dolphin Launcher.

## 2. Cakupan Perbaikan

### A. Backend Concurrency, Queue, & Launch (`backend/linux`)
1. **Wakeup Safety (`FairWorkerPool` & `DownloadSlotCoordinator`)**:
   - Mendaftarkan waiter `tokio::sync::Notify` menggunakan `tokio::pin!(notified); notified.as_mut().enable();` sebelum memeriksa kondisi dan melepas mutex agar tidak ada *lost wakeup*.
2. **Atomic Job Registration & Launch State**:
   - Menambahkan `QueueCoordinator::register_control_if_inactive(&self, job_id: &str) -> Option<JobControl>` agar tidak terjadi *race* pendaftaran ganda.
   - Mengubah pemeriksaan `RunningState::Idle` dan transisi ke `RunningState::Preparing` menjadi satu operasi atomik di awal `GameAction::Launch` (dengan *rollback guard* ke `Idle` jika validasi pra-launch gagal).
3. **Konsolidasi `latest_versions` & Sinkronisasi Card/Details**:
   - Menyediakan helper terpusat `sync_cards_and_selected_details` agar seluruh event `InstallationsLoaded` dan `InstallSelected` selalu menyertakan `latest_version` dan *cached media* secara konsisten tanpa duplikasi 7 blok kode.

### B. Download Engine, Resume, & Checksum (`backend/linux`)
1. **HTTP Timeout & Retry**:
   - `default_http_client()` wajib menyetel `connect_timeout(Duration::from_secs(15))` dan `read_timeout(Duration::from_secs(60))`.
   - `download_bytes_cancellable` melakukan hingga 3 percobaan (*exponential backoff* 250ms, 500ms) sebelum gagal, dan dapat segera dibatalkan saat `ctrl.is_paused()` atau `ctrl.is_cancelled()`.
2. **Perbaikan Resume & Checksum**:
   - `file_matches_size_and_md5` menolak `expected_md5` kosong (`return false`).
   - `process_kuro_file`: jika `existing_len == file_plan.size`, langsung verifikasi MD5 tanpa mengunduh ulang; `existing_len` hanya ditambahkan ke `bytes_done` maksimal satu kali meskipun terjadi *fallback* antar CDN.
   - `PersistedDownloadState.part_files` diubah menjadi `HashSet<String>` (menghilangkan pencarian linear `O(N^2)`), dan `state_file_path` melakukan sanitasi karakter pada `install_id`.
   - `ProtonInstaller`: mereset penghitung byte segmen (`bytes_since_resume`) saat `download_start_time` di-reset sesudah *pause*, dan mencocokkan nama file checksum secara eksak per token (tanpa *fallback* ke baris pertama jika nama file tidak cocok pada daftar multi-file).

### C. Resource Cleanup & Non-Blocking I/O (`backend/linux`)
1. **Process Group & Zombie Cleanup**:
   - Saat sesi game dibatalkan melalui `kill_rx`, `spawn_and_track_game` memanggil `terminate_session_processes` agar seluruh *process group* (`-pgid`) dan `wineserver` dihentikan.
   - `Drop for LinuxBackend` membatalkan seluruh job aktif dan menghentikan `active_launch_handle`.
   - `open_external` melakukan `.wait().await` di *background task* pada proses `xdg-open` agar tidak meninggalkan *zombie process*.
2. **Temp File Cleanup & Non-Blocking Disk I/O**:
   - Memastikan file `.part` / `.hxpart` di `runtime.rs`, `media_cache.rs`, `proton_installer.rs`, dan `game_downloader.rs` dihapus saat error atau pembatalan.
   - Menjalankan `calculate_dir_size_bytes` via `tokio::task::spawn_blocking` dan melepas `std::sync::Mutex<ConfigFileSchema>` sebelum menulis file konfigurasi ke disk (`save_atomic`).

### D. Memori, Video Pipeline, & Frontend UI (`frontend/ui_kit`, `frontend/ui_shell`)
1. **Bounded Collections & Video Decoder**:
   - `FfmpegSidecarDecoder::drop` menjalankan `child.kill()` dan `child.wait()` di thread terpisah agar tidak memblokir UI thread GPUI.
   - `BackgroundStage`: membatasi `video_poster_cache` maksimal `8` entri (`MAX_VIDEO_POSTER_CACHE`), membersihkan `previous_image` saat `video_frame` aktif, dan mereset `video_frame = None` jika `ffmpeg` tidak ditemukan.
   - `SessionEntity`: membatasi `active_toasts` maksimal `16` entri (`MAX_ACTIVE_TOASTS`).
   - `QueueState::update_snapshot`: memangkas (`retain`) `progress_by_job_id` agar hanya menyimpan job yang masih ada di snapshot aktif/queued/paused.
2. **Perbaikan Interaksi, Focus, Validasi, & Dead UI**:
   - `TextInput::character_index_for_point`: mengembalikan UTF-16 offset (`self.buffer.utf8_to_utf16_offset(utf8_idx)`) agar konsisten dengan kontrak `EntityInputHandler`.
   - `IslandSettingsPanel::active_focus_handles`: menyertakan `download_workers_input`.
   - `DownloadGameModal`: menghapus duplikasi `cx.observe`, memblokir tombol `Enter` saat `direct_unsupported || insufficient_space`, mereset `is_submitting = false` di semua jalur tutup modal, dan melengkapi urutan `cycle_focus()`.
   - `GameSettingsModal`: menggabungkan `cx.observe(&session)` ganda, memvalidasi input `target_fps` secara eksplisit dengan toast error jika tidak valid, menyinkronkan `background_media_mode` pada update optimistik, menambahkan `.disabled(!can_uninstall || is_busy)` pada tombol `Confirm Uninstall`, dan melengkapi `cycle_focus()`.
   - Menghapus dead entity `manifests_drawer` dari `RootShell` dan mengarahkan tombol `"Open Catalog"` di `HomeOverlaysView` untuk membuka modal `DownloadGame` pada game katalog pertama yang tersedia.
