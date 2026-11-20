# Desain Game Focus Mode & Optimasi Resource Saat Bermain

**Tanggal:** 2026-11-20
**Status:** Siap Implementasi

## Tujuan
Menghemat CPU, RAM, dan GPU VRAM semaksimal mungkin ketika game sedang berjalan dengan menambahkan modul baru `game_focus`, mem-pause video background (menghentikan proses `ffmpeg` sepenuhnya), menghentikan tick UI berkala, serta mem-pause seluruh progres unduhan yang berjalan secara default (dengan opsi pengaturan `"Download while playing"` di Settings yang default-nya nonaktif).

## Arsitektur

1. **Pengaturan Global (`allow_downloads_while_playing: bool`, default `false`)**
   - `shared/domain/src/settings.rs`: tambahkan `allow_downloads_while_playing: bool` (default `false`) pada `GlobalSettings` dan `Option<bool>` pada `GlobalSettingsPatch`.
   - `backend/linux/src/store.rs` & `ops/runner_prefix_ops.rs`: persistensi di `config.json` (`#[serde(default)]`) dan dukung pembaruan melalui `update_global_settings`.
   - `frontend/ui_shell`: tambahkan toggle `"Download while playing"` pada Settings Panel (`settings_panel/mod.rs`, `sections.rs`, `settings_helpers.rs`).

2. **Pause Download Otomatis Saat Game Diluncurkan (`backend/linux`)**
   - `backend/linux/src/queue.rs`: tambahkan `DownloadQueue::pause_all_active_and_queued(&self, emit)` untuk memindahkan seluruh job `active_jobs` dan `queued` ke `paused_jobs` serta memanggil `ctrl.set_paused(true)`.
   - `backend/linux/src/ops/launch_ops.rs`: saat meluncurkan game (transisi ke `RunningState::Preparing`), jika `allow_downloads_while_playing == false`, panggil `pause_all_active_and_queued` dan bangunkan slot waiter.
   - Setelah game selesai (`RunningState::Idle`), job tetap berada dalam status `Paused` agar pengguna memilih sendiri kapan melanjutkan.

3. **Modul Baru `frontend/ui_shell/src/game_focus.rs`**
   - Menyediakan fungsi & state koordinasi Game Focus:
     - `is_game_focus_active(running_state: RunningState) -> bool` (`running_state != RunningState::Idle`)
     - `GameFocusController`: melacak transisi status Game Focus (`active: bool`).
   - **Efek saat Game Focus aktif:**
     - **Video Background (`BackgroundStage::set_paused(true, cx)`):**
       - Menaikkan `video_generation` sehingga loop `start_video_loop` langsung berhenti dan `FfmpegSidecarDecoder` di-drop (menghentikan proses `ffmpeg-*` sehingga CPU & RAM `ffmpeg` = 0).
       - Mengosongkan `previous_frame` dan menahan hanya 1 frame statis terakhir (atau fallback jika belum ada) tanpa redraw berulang.
       - Memanggil `cx.drop_image(...)` pada frame lama/diganti jika didukung oleh konteks GPUI/window agar tekstur VRAM tidak menumpuk.
     - **Notification Island (`notification_island/mod.rs`):**
       - `clock_task` melewati `sync_clock_tick` selama `game_focus::is_game_focus_active(...) == true` sehingga tidak ada redraw tiap 1 detik.
     - **Root Shell (`root_shell.rs`):**
       - Mengamati perubahan `SessionEntity::running_state` melalui `GameFocusController` untuk mengaktifkan/menonaktifkan pause pada `BackgroundStage`.
   - **Saat game selesai (`RunningState::Idle`):**
     - `BackgroundStage::set_paused(false, cx)` menyalakan ulang `start_video_loop` 1080p secara otomatis pada video game aktif.

4. **Resolusi 1080p & Frame Rate Asli Video (`video_decoder.rs`, `background_stage.rs`)**
   - Menghapus filter `fps=24` dari pipeline `ffmpeg` (`-vf scale=1920:1080:force_original_aspect_ratio=increase,crop=1920:1080`) dan menggunakan flag `-re` agar `ffmpeg` membaca dan mengeluarkan frame pada **frame rate asli** video di resolusi `1920x1080`.
   - `BackgroundStage::start_video_loop` menampilkan setiap frame begitu selesai didekode oleh `ffmpeg -re` tanpa *hardcoded* `timer(1000 / 24)`.
