# Codebase Audit Remediation Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Menyelesaikan seluruh temuan audit codebase Dolphin Launcher yang mencakup race condition concurrency/queue/launch, bug resume & verifikasi download, kebocoran proses/temp-file/memori, pemblokiran I/O di async/UI thread, serta bug fokus, validasi, dan dead UI di frontend.

**Architecture:** Perbaikan dibagi menjadi 5 task terisolasi berdasarkan batas krate dan tanggung jawab modul: (1) Concurrency, Queue, & Launch Guards di `backend/linux`, (2) Download Engine, Retry, Checksum, & Resume di `backend/linux`, (3) Process Group Cleanup, Temp File Guards, & Non-Blocking Disk I/O di `backend/linux`, (4) Memory Bounds & Off-Thread Video Decoder di `frontend/ui_shell`, serta (5) Input UTF-16 Offset, Focus, Validation Guards, & Dead UI Cleanup di `frontend/ui_kit` dan `frontend/ui_shell`.

**Tech Stack:** Rust 2024, Tokio, Reqwest, GPUI (`gpui-ce`), Serde.

**Spec:** `docs/superpowers/specs/2026-11-17-codebase-audit-remediation-design.md`

## Global Constraints

- Seluruh pemeriksaan `cargo clippy --workspace --all-targets --all-features -- -D warnings` dan `cargo test --workspace` wajib lulus dengan exit code `0`.
- Di `frontend/ui_shell` dan `frontend/ui_kit`, dilarang menggunakan warna hex literal atau ukuran `px(...)` mentah di luar `DesignTokens`.
- Tidak boleh menambahkan blok `unsafe` baru di seluruh workspace.
- Gunakan Bahasa Indonesia untuk laporan status, ringkasan review, dan komunikasi ke pengguna, sambil mempertahankan nama simbol kode, path file, perintah terminal, dan heading `### Task N:`.

## Review Focus

1. **Lost wakeup saat permit worker dilepas bersamaan dengan permintaan worker baru**: `FairWorkerPool::acquire_permit` yang dipanggil paralel oleh puluhan task dengan `total_workers = 1` tidak boleh hang meskipun permit dilepas tepat saat task lain baru gagal memeriksa kuota.
2. **File `.hxpart` Kuro yang sudah berukuran penuh (`existing_len == file_plan.size`) saat resume**: `process_kuro_file` harus langsung memverifikasi MD5 dan me-rename file tanpa mengirim HTTP request ulang atau menghitung `existing_len` dua kali saat CDN pertama gagal.
3. **File checksum Proton multi-baris yang memuat `.tar.gz.sig` sebelum `.tar.gz`**: `ProtonInstaller::fetch_expected_checksum` harus mencocokkan nama file secara eksak (bukan substring `.contains()`) dan mengembalikan `Ok(None)` jika nama file target tidak ada di daftar multi-file.
4. **Penghapusan progres job lama di `QueueState` saat job selesai**: `QueueState::update_snapshot` harus menghapus entri `progress_by_job_id` untuk job yang sudah tidak ada di `active_jobs`, `running`, `queued`, maupun `paused`.
5. **Klik mouse pada `TextInput` yang berisi karakter multibyte UTF-8 (mis. karakter CJK/emoji)**: `character_index_for_point` wajib mengembalikan indeks UTF-16 yang selaras dengan `selected_text_range` dan `text_for_range`.

---

### Task 1: Backend Concurrency, Wakeup Safety, & Atomic Launch/Enqueue Guards

**Files:**
- Modify: `backend/linux/src/game_downloader.rs:313-342`
- Modify: `backend/linux/src/queue.rs:95-120`
- Modify: `backend/linux/src/lib.rs:1275-1485, 3000-3070`
- Test: `backend/linux/tests/game_downloader.rs`
- Test: `backend/linux/tests/linux_backend_e2e.rs`

**Interfaces:**
- Consumes: `tokio::sync::Notify`, `QueueCoordinator`, `FairWorkerPool`
- Produces:
  - `QueueCoordinator::register_control_if_inactive(&self, job_id: &str) -> Option<JobControl>` in `backend/linux/src/queue.rs`
  - Race-free `FairWorkerPool::acquire_permit(self: &Arc<Self>, job_id: &str) -> FairWorkerPermit` in `backend/linux/src/game_downloader.rs`

- [ ] **Step 1: Write the failing concurrency & atomic registration tests**

Tambahkan test `test_fair_worker_pool_no_lost_wakeup_under_contention` di `backend/linux/tests/game_downloader.rs` (spawn 32 task paralel pada `FairWorkerPool::new(1)` selama 5 ronde dengan `tokio::time::timeout(Duration::from_secs(5), ...)`) dan `test_e2e_duplicate_register_control_is_rejected_atomically` di `backend/linux/tests/linux_backend_e2e.rs`:

```rust
#[tokio::test]
async fn test_fair_worker_pool_no_lost_wakeup_under_contention() {
    let pool = Arc::new(dolphin_backend_linux::game_downloader::FairWorkerPool::new(1));
    let _g1 = pool.register_job("job-a");
    let _g2 = pool.register_job("job-b");

    let mut handles = Vec::new();
    for i in 0..32 {
        let p = Arc::clone(&pool);
        let jid = if i % 2 == 0 { "job-a" } else { "job-b" };
        handles.push(tokio::spawn(async move {
            for _ in 0..5 {
                let _permit = p.acquire_permit(jid).await;
                tokio::task::yield_now().await;
            }
        }));
    }

    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        for h in handles {
            h.await.unwrap();
        }
    })
    .await
    .expect("FairWorkerPool must not lose wakeups under high contention");
}
```

- [ ] **Step 2: Run test to verify compilation or behavior**

Run: `timeout 120s cargo test -p dolphin-backend-linux --test game_downloader test_fair_worker_pool_no_lost_wakeup_under_contention`
Expected: Compiles and runs against current `FairWorkerPool`.

- [ ] **Step 3: Implement pinned `Notified` in `FairWorkerPool::acquire_permit` and `spawn_game_download_task`, atomic `register_control_if_inactive`, and atomic `Idle -> Preparing` launch transition**

1. Di `backend/linux/src/game_downloader.rs:313-342`, gunakan `let notified = self.notify.notified(); tokio::pin!(notified); notified.as_mut().enable();` sebelum mengunci `self.state`, lalu `notified.await;` di luar blok lock.
2. Di `backend/linux/src/queue.rs:95-120`, tambahkan `pub fn register_control_if_inactive(&self, job_id: &str) -> Option<JobControl>`: kunci `self.state` dan `self.controls` secara berurutan; jika `job_id` sudah aktif di `state` atau sudah ada di `controls`, kembalikan `None`; jika belum, buat `JobControl::new()`, masukkan ke `controls`, dan kembalikan `Some(ctrl)`.
3. Di `backend/linux/src/lib.rs:3008-3068` (`spawn_game_download_task`), ganti pasangan `is_active` + `register_control` dengan `let Some(ctrl) = inner.queue.register_control_if_inactive(&job_id) else { return; };`, dan pada loop tunggu slot gunakan `let notified = inner.download_slots.notify.notified(); tokio::pin!(notified); notified.as_mut().enable();` sebelum memeriksa `ctrl.is_paused()` dan `try_acquire_slot_for_job`.
4. Di `backend/linux/src/lib.rs:1275-1485` (`GameAction::Launch`), ubah pengecekan `*state != RunningState::Idle` agar langsung menyetel `*state = RunningState::Preparing;` di dalam lock yang sama, serta pasang RAII guard `LaunchStateResetGuard` yang mengembalikan `*running_state = RunningState::Idle` jika fungsi keluar dengan `Err(...)` sebelum `spawn_and_track_game` berhasil.

- [ ] **Step 4: Run tests to verify they pass**

Run: `timeout 120s cargo test -p dolphin-backend-linux --test game_downloader && timeout 120s cargo test -p dolphin-backend-linux --test linux_backend_e2e`
Expected: PASS

- [ ] **Step 5: Commit**

```bash
git add backend/linux/src/game_downloader.rs backend/linux/src/queue.rs backend/linux/src/lib.rs backend/linux/tests/game_downloader.rs backend/linux/tests/linux_backend_e2e.rs
git commit -m "fix(linux): prevent lost wakeups and race conditions in worker pool, queue, and game launch"
```

---

### Task 2: HTTP Timeouts, Retry Backoff, Checksum Hardening, & Download Resume Fixes

**Files:**
- Modify: `backend/linux/src/runtime.rs:30-37`
- Modify: `backend/linux/src/game_downloader.rs:60-68, 147-186, 344-420, 445-455, 515-645`
- Modify: `backend/linux/src/proton_installer.rs:255-360, 655-703`
- Test: `backend/linux/tests/game_downloader.rs`
- Test: `backend/linux/tests/proton_installer.rs`

**Interfaces:**
- Consumes: `reqwest::Client`, `PersistedDownloadState`, `RunnerInstallManager`
- Produces:
  - `PersistedDownloadState.part_files: HashSet<String>` in `backend/linux/src/game_downloader.rs`
  - Exact filename token checksum matching in `ProtonInstaller` (`backend/linux/src/proton_installer.rs`)

- [ ] **Step 1: Write failing tests for Kuro full `.hxpart` resume, empty MD5 rejection, and multi-line `.sig` checksum matching**

1. Di `backend/linux/tests/game_downloader.rs`, tambahkan test `test_kuro_resume_completed_part_file_skips_redownload_and_empty_md5_rejected` yang membuat file `.hxpart` berukuran penuh sesuai `file_plan.size` dan memverifikasi bahwa server HTTP mock hanya menerima `0` request untuk file tersebut saat resume, serta file dengan `md5: ""` ditolak.
2. Di `backend/linux/tests/proton_installer.rs`, tambahkan test `test_checksum_file_ignores_sig_substring_and_mismatched_multiline`:
```rust
#[tokio::test]
async fn test_checksum_file_ignores_sig_substring_and_mismatched_multiline() {
    // Verifies that a checksum file containing:
    // "<wrong_hash>  proton.tar.gz.sig\n<right_hash>  proton.tar.gz"
    // picks <right_hash>, and if only "other.tar.gz" is present, does not pick <wrong_hash>.
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `timeout 120s cargo test -p dolphin-backend-linux --test game_downloader test_kuro_resume_completed_part_file_skips_redownload_and_empty_md5_rejected`
Expected: FAIL

- [ ] **Step 3: Implement HTTP timeouts, chunk retry, MD5/checksum hardening, Kuro resume fix, and Proton rate-limiter resume fix**

1. Di `backend/linux/src/runtime.rs:31-36`, tambahkan `.connect_timeout(Duration::from_secs(15))` dan `.read_timeout(Duration::from_secs(60))` pada `default_http_client()`.
2. Di `backend/linux/src/game_downloader.rs`:
   - Ubah `PersistedDownloadState.part_files` dari `Vec<String>` menjadi `HashSet<String>` (ganti `.push(...)` menjadi `.insert(...)`).
   - Pada `state_file_path(state_dir, install_id)`, sanitasi `install_id` dengan memfilter karakter hanya `c.is_ascii_alphanumeric() || c == '-' || c == '_'`.
   - Pada `file_matches_size_and_md5` (baris `179-181`), ubah `if expected_md5.trim().is_empty() { return false; }`.
   - Pada `download_bytes_cancellable` (baris `379-414`), tambahkan retry hingga 3 percobaan (backoff `250ms * attempt`) dan keluar lebih awal jika `ctrl.is_paused() || ctrl.is_cancelled()`.
   - Pada `process_sophon_asset` (baris `522-527`), hapus `&part_path` (`let _ = tokio::fs::remove_file(&part_path).await;`) jika verifikasi MD5 akhir gagal.
   - Pada `process_kuro_file` (baris `572-635`):
     - Sebelum mengirim HTTP request, cek `existing_len`: jika `existing_len == file_plan.size && file_matches_size_and_md5(&part_path, file_plan.size, &file_plan.md5).await`, langsung `bytes_done.fetch_add(file_plan.size, Ordering::Relaxed)`, rename `&part_path` ke `&target_path`, catat di `created_files`, dan kembalikan `Ok(Some(rel_str))`. Jika `existing_len >= file_plan.size` namun MD5 tidak cocok, hapus `&part_path` dan set `existing_len = 0`.
     - Simpan boolean `let mut counted_existing = false;` di luar loop CDN agar `bytes_done.fetch_add(existing_len, Ordering::Relaxed)` pada `206 Partial Content` hanya dieksekusi sekali.
3. Di `backend/linux/src/proton_installer.rs`:
   - Tambahkan `let mut bytes_since_resume: u64 = 0;`, reset `bytes_since_resume = 0;` saat `download_start_time = Instant::now();` setelah `wait_if_paused()` (baris `271`), dan gunakan `bytes_since_resume` untuk kalkulasi `expected_elapsed` dan `speed_bps` (baris `326, 350`).
   - Pada `fetch_expected_checksum` (baris `659-684`), cocokkan token nama file secara eksak: `line.split_whitespace().skip(1).any(|tok| tok.trim_start_matches('*') == artifact_filename)`. Hanya gunakan fallback baris pertama jika file checksum hanya memiliki 1 baris dan hanya terdiri dari 1 token hex hash (tanpa nama file lain).

- [ ] **Step 4: Run tests to verify they pass**

Run: `timeout 120s cargo test -p dolphin-backend-linux --test game_downloader && timeout 120s cargo test -p dolphin-backend-linux --test proton_installer`
Expected: PASS

- [ ] **Step 5: Commit**

```bash
git add backend/linux/src/runtime.rs backend/linux/src/game_downloader.rs backend/linux/src/proton_installer.rs backend/linux/tests/game_downloader.rs backend/linux/tests/proton_installer.rs
git commit -m "fix(downloader): add HTTP timeouts, chunk retries, Kuro full-part resume, and strict checksum matching"
```

---

### Task 3: Process Group Termination, Temp File Guards, & Non-Blocking Disk I/O

**Files:**
- Modify: `backend/linux/src/launcher.rs:640-675`
- Modify: `backend/linux/src/runtime.rs:304-438`
- Modify: `backend/linux/src/media_cache.rs:195-230`
- Modify: `backend/linux/src/lib.rs:85-125, 305-350, 435-490, 540-585, 840-875, 1565-1610, 2410-2420, 2900-2935, 3140-3195`
- Test: `backend/linux/tests/launch_engine.rs`

**Interfaces:**
- Consumes: `terminate_session_processes`, `PersistedSessionInfo`
- Produces:
  - `LinuxBackendInner::sync_cards_and_selected_details(&self, guard: &ConfigFileSchema) -> (Vec<InstallCard>, Option<InstallDetails>)` in `backend/linux/src/lib.rs`

- [ ] **Step 1: Write failing test for process group cleanup when session is dropped/killed via `kill_rx`**

Di `backend/linux/tests/launch_engine.rs`, tambahkan test `test_drop_running_session_terminates_process_group` yang men-spawn proses grup dengan sub-proses child, men-drop `RunningProcessSession` (memicu `kill_rx`), dan memverifikasi bahwa sub-proses ikut terhenti.

- [ ] **Step 2: Run test to verify behavior**

Run: `timeout 120s cargo test -p dolphin-backend-linux --test launch_engine test_drop_running_session_terminates_process_group`
Expected: Runs and verifies process group termination.

- [ ] **Step 3: Implement PGID termination on `kill_rx`, `LinuxBackend::drop` cleanup, temp file guards, non-blocking disk I/O, and unified card/details builder**

1. Di `backend/linux/src/launcher.rs:663-670`, simpan klon `info_for_kill` dari `PersistedSessionInfo` sebelum `tokio::spawn`, dan pada cabang `_ = &mut kill_rx =>` panggil `let _ = child.start_kill(); terminate_session_processes(&info_for_kill); let res = child.wait().await;`.
2. Di `backend/linux/src/lib.rs:115-125` (`Drop for LinuxBackend`), sebelum menjatuhkan `self.runtime`, ambil `active_launch_handle` dan panggil `.terminate().await` (atau `terminate_session_processes` pada `session_info`).
3. Di `backend/linux/src/lib.rs:2410-2420` (`open_external`), ganti `let _ = Command::new("xdg-open")...spawn();` menjadi spawn child lalu `tokio::spawn(async move { let _ = child.wait().await; });` agar tidak meninggalkan zombie process.
4. Di `backend/linux/src/runtime.rs:305-432` dan `backend/linux/src/media_cache.rs:197-227`, tambahkan RAII struct `TempFileGuard(PathBuf)` (dengan field `armed: bool` yang menghapus file saat `Drop` kecuali `.disarm()` dipanggil setelah rename/ekstraksi sukses).
5. Di `backend/linux/src/lib.rs`:
   - Tambahkan helper `LinuxBackendInner::sync_cards_and_selected_details(&self, guard: &ConfigFileSchema) -> (Vec<InstallCard>, Option<InstallDetails>)` yang membaca `guard.latest_versions` (serta menyinkronkannya dengan `self.latest_versions`), membangun `Vec<InstallCard>` dan `Option<InstallDetails>`, serta menerapkan `apply_cached_media_to_card` dan `apply_cached_media_to_details`. Gunakan helper ini di seluruh tempat pembangunan `cards`/`details`.
   - Bungkus pemanggilan `calculate_dir_size_bytes` di `bootstrap` (`lib.rs:438`) dan `spawn_game_download_task` (`lib.rs:3143`) dengan `tokio::task::spawn_blocking`.

- [ ] **Step 4: Run tests to verify they pass**

Run: `timeout 180s cargo test -p dolphin-backend-linux`
Expected: PASS across all `dolphin-backend-linux` test suites.

- [ ] **Step 5: Commit**

```bash
git add backend/linux/src/launcher.rs backend/linux/src/runtime.rs backend/linux/src/media_cache.rs backend/linux/src/lib.rs backend/linux/tests/launch_engine.rs
git commit -m "fix(linux): terminate full PGID on drop, guard temp files, and offload blocking disk I/O"
```

---

### Task 4: Frontend Memory Bounds, Off-Thread Video Decoder Drop, & Poster Cache Eviction

**Files:**
- Modify: `frontend/ui_shell/src/views/video_decoder.rs:150-158`
- Modify: `frontend/ui_shell/src/views/background_stage.rs:20-36, 90-105, 155-225`
- Modify: `frontend/ui_shell/src/state/session.rs:15-20, 158-167`
- Modify: `frontend/ui_shell/src/state/queue.rs:70-76`
- Test: `frontend/ui_shell/tests/store_and_assets.rs`

**Interfaces:**
- Consumes: `QueueSnapshot`, `SessionEntity`, `BackgroundStage`, `FfmpegSidecarDecoder`
- Produces:
  - `pub const MAX_ACTIVE_TOASTS: usize = 16;` in `frontend/ui_shell/src/state/session.rs`
  - `pub const MAX_VIDEO_POSTER_CACHE: usize = 8;` in `frontend/ui_shell/src/views/background_stage.rs`
  - Automatic pruning of `QueueState::progress_by_job_id` in `QueueState::update_snapshot`

- [ ] **Step 1: Write failing tests for `QueueState::update_snapshot` pruning and `SessionEntity::active_toasts` bounding**

Di `frontend/ui_shell/tests/store_and_assets.rs`, tambahkan test `queue_update_snapshot_prunes_finished_job_progress_and_toasts_are_bounded`:
```rust
#[test]
fn queue_update_snapshot_prunes_finished_job_progress_and_toasts_are_bounded() {
    let mut queue = QueueState::default();
    queue.record_progress(JobProgressSample {
        job_id: "job-finished".into(),
        progress: 0.9,
        bytes_downloaded: 90,
        total_bytes: 100,
        speed_bps: 10,
    });
    queue.record_progress(JobProgressSample {
        job_id: "job-active".into(),
        progress: 0.5,
        bytes_downloaded: 50,
        total_bytes: 100,
        speed_bps: 10,
    });

    queue.update_snapshot(QueueSnapshot {
        running: None,
        active_jobs: vec![QueueJob {
            id: "job-active".into(),
            install_id: "hsr".into(),
            title: "HSR".into(),
            progress: 0.5,
            bytes_downloaded: 50,
            total_bytes: 100,
            speed_bps: 10,
        }],
        queued: vec![],
        paused: vec![],
        completed_count: 1,
    });

    assert!(!queue.progress_by_job_id.contains_key("job-finished"));
    assert!(queue.progress_by_job_id.contains_key("job-active"));
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `timeout 120s cargo test -p dolphin-ui-shell --test store_and_assets queue_update_snapshot_prunes_finished_job_progress_and_toasts_are_bounded`
Expected: FAIL (`progress_by_job_id` still contains `"job-finished"`).

- [ ] **Step 3: Implement `progress_by_job_id` pruning, `MAX_ACTIVE_TOASTS`, off-thread `FfmpegSidecarDecoder::drop`, and bounded `video_poster_cache`**

1. Di `frontend/ui_shell/src/state/queue.rs:71-75` (`update_snapshot`), panggil `self.progress_by_job_id.retain(|jid, _| ...)` sehingga hanya mempertahankan `jid` yang ada di `snapshot.active_jobs`, `snapshot.running`, `snapshot.queued`, atau `snapshot.paused`.
2. Di `frontend/ui_shell/src/state/session.rs:15-20, 158-165`, tambahkan `pub const MAX_ACTIVE_TOASTS: usize = 16;` dan setelah `self.active_toasts.insert(0, toast.clone());` panggil `if self.active_toasts.len() > MAX_ACTIVE_TOASTS { self.active_toasts.truncate(MAX_ACTIVE_TOASTS); }`.
3. Di `frontend/ui_shell/src/views/video_decoder.rs:120-158`, ubah field `child: Child` menjadi `child: Option<Child>`, dan pada `Drop for FfmpegSidecarDecoder` ambil `if let Some(mut child) = self.child.take()` lalu panggil `let _ = child.kill(); std::thread::spawn(move || { let _ = child.wait(); });` agar tidak memblokir UI thread.
4. Di `frontend/ui_shell/src/views/background_stage.rs`:
   - Tambahkan `pub const MAX_VIDEO_POSTER_CACHE: usize = 8;`. Saat menyisipkan ke `self.video_poster_cache` (baris `199`), jika `self.video_poster_cache.len() >= MAX_VIDEO_POSTER_CACHE && !self.video_poster_cache.contains_key(&vp_key)`, hapus satu entri lama terlebih dahulu, serta set `this.previous_image = None;` saat `this.video_frame` mulai menampilkan frame video.
   - Pada `start_video_loop` (baris `157-159`), jika `find_ffmpeg_binary()` mengembalikan `None`, bersihkan `self.video_frame = None; cx.notify();` sebelum `return;`.

- [ ] **Step 4: Run test to verify it passes**

Run: `timeout 120s cargo test -p dolphin-ui-shell --test store_and_assets`
Expected: PASS

- [ ] **Step 5: Commit**

```bash
git add frontend/ui_shell/src/views/video_decoder.rs frontend/ui_shell/src/views/background_stage.rs frontend/ui_shell/src/state/session.rs frontend/ui_shell/src/state/queue.rs frontend/ui_shell/tests/store_and_assets.rs
git commit -m "fix(ui_shell): bound active toasts and poster cache, prune stale job progress, and reap ffmpeg off-thread"
```

---

### Task 5: Frontend Input UTF-16 Offset, Focus Completeness, Validation Guards, & Dead UI Cleanup

**Files:**
- Modify: `frontend/ui_kit/src/text_input.rs:88-96, 330-345, 495-505`
- Modify: `frontend/ui_shell/src/popups/download_game.rs:140-152, 548-570, 1098-1215`
- Modify: `frontend/ui_shell/src/popups/game_settings.rs:195-238, 664-706, 800-865, 2125-2150`
- Modify: `frontend/ui_shell/src/views/island_panels/settings_panel.rs:475-486`
- Modify: `frontend/ui_shell/src/views/home_overlays.rs:485-505`
- Modify: `frontend/ui_shell/src/views/root_shell.rs:50-62, 170-180, 355-360`
- Test: `frontend/ui_kit/src/text_input.rs`
- Test: `frontend/ui_shell/tests/popups_validation.rs`

**Interfaces:**
- Consumes: `TextBuffer::utf8_to_utf16_offset`, `ActivePopup`, `NavigationEntity`
- Produces:
  - Consistent UTF-16 offset return in `TextInput::character_index_for_point`
  - Complete focus rings & validation guards across `DownloadGameModal`, `GameSettingsModal`, and `IslandSettingsPanel`

- [ ] **Step 1: Write failing tests for UTF-16 offset conversion and popup validation/focus**

Di `frontend/ui_kit/src/text_input.rs` (modul `#[cfg(test)]` atau `frontend/ui_kit/src/text_buffer.rs`), tambahkan test `test_utf8_to_utf16_offset_for_multibyte_and_emoji` yang memverifikasi konversi indeks byte UTF-8 dari karakter multibyte/emoji ke UTF-16 code units, serta di `frontend/ui_shell/tests/popups_validation.rs` tambahkan pemeriksaan bahwa `DownloadGameModal` mereset `is_submitting` saat ditutup.

- [ ] **Step 2: Run tests to verify behavior**

Run: `timeout 120s cargo test -p dolphin-ui-kit && timeout 120s cargo test -p dolphin-ui-shell --test popups_validation`
Expected: Runs existing and new unit tests.

- [ ] **Step 3: Implement UTF-16 offset fix, popup validation/focus fixes, settings focus handle, and empty-library catalog action**

1. Di `frontend/ui_kit/src/text_input.rs`:
   - Hapus blok no-op `if let Some(ref handler) = self.on_change { let _ = handler; }` (baris `91-94`).
   - Pada `character_index_for_point` (baris `333-340`), konversi indeks UTF-8 hasil `index_for_x` menggunakan `self.buffer.utf8_to_utf16_offset(utf8_idx)` sebelum dikembalikan sebagai `Ok(Some(utf16_idx))`.
   - Tambahkan `.on_mouse_up_out(MouseButton::Left, cx.listener(|this, _, _, cx| { if this.is_mouse_selecting { this.is_mouse_selecting = false; cx.notify(); } }))` di dekat baris `497-502`.
2. Di `frontend/ui_shell/src/popups/download_game.rs`:
   - Hapus `cx.observe(&exec_ti, ...)` yang duplikat (baris `140-145`), cukup pertahankan `cx.observe(&executable_path_input, ...)`.
   - Pada `cycle_focus` (baris `548-570`), tambahkan `self.preset_dropdown.read(cx).focus_handle(cx)` dan (saat `existing` bernilai `true`) `self.verify_on_import_toggle_focus.clone()`.
   - Pada handler tombol Cancel, Close, dan Backdrop (baris `1099-1114, 1169-1174, 1209-1214`), panggil `this.close(cx)` agar `is_submitting` selalu di-reset ke `false`.
   - Pada handler tombol `Enter` (`install_dir_input` & `prefix_dir_input`, baris `1190-1206`), cek apakah `!existing && (!self.preflight_supported || self.available_disk_bytes < self.total_required_bytes())`; jika ya, jangan panggil `this.submit(cx)`.
3. Di `frontend/ui_shell/src/popups/game_settings.rs`:
   - Gabungkan dua `cx.observe(&session, ...)` (baris `197-201` dan `227-237`) menjadi satu observer yang hanya memanggil `sync_preset_options(cx)` jika `session.read(cx).env_presets.len()` atau isinya berubah.
   - Pada `cycle_focus` (baris `664-706`), sertakan `self.preset_dropdown.read(cx).focus_handle(cx)` dan `self.preset_name_input.read(cx).focus_handle(cx)` di `GameSettingTab::Launch`.
   - Pada `save_settings` (baris `804-865`), jika `self.fps_unlock_toggle.read(cx).checked` aktif namun input `target_fps` gagal di-parse atau `== 0`, tampilkan error toast `"Target FPS harus berupa angka lebih dari 0"` dan batalkan penyimpanan; serta tambahkan `s.background_media_mode = self.media_mode;` pada blok update optimistik `self.library.update(...)`.
   - Pada tombol `Confirm Uninstall` (baris `2127-2148`), tambahkan `.disabled(!can_uninstall || is_busy)`.
4. Di `frontend/ui_shell/src/views/island_panels/settings_panel.rs:478-485`, tambahkan `self.download_workers_input.focus_handle(cx)` ke dalam array `active_focus_handles()`.
5. Di `frontend/ui_shell/src/views/home_overlays.rs:488-502`, ubah aksi tombol `"Open Catalog"` agar membaca game pertama dari `self.library.read(cx).catalog` (fallback `"genshin"`) dan membuka `ActivePopup::DownloadGame { game_id }`.
6. Di `frontend/ui_shell/src/views/root_shell.rs:54, 170-178, 356-358`, hapus field dan inisialisasi dead entity `manifests_drawer`.

- [ ] **Step 4: Run full workspace verification (`clippy` and `test`)**

Run: `timeout 180s cargo clippy --workspace --all-targets --all-features -- -D warnings && timeout 240s cargo test --workspace`
Expected: PASS with 0 warnings and 0 failed tests across all workspace crates.

- [ ] **Step 5: Commit**

```bash
git add frontend/ui_kit/src/text_input.rs frontend/ui_shell/src/popups/download_game.rs frontend/ui_shell/src/popups/game_settings.rs frontend/ui_shell/src/views/island_panels/settings_panel.rs frontend/ui_shell/src/views/home_overlays.rs frontend/ui_shell/src/views/root_shell.rs frontend/ui_shell/tests/popups_validation.rs
git commit -m "fix(ui): fix UTF-16 cursor offset, modal focus/validation guards, and remove dead ManifestsDrawer"
```
