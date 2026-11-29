# Desain Poster Statis Mid-Game, Tombol Kembali ke System Tray, & Polling CPU 0.0%

**Tanggal:** 2026-11-20
**Status:** Menunggu Persetujuan
**Worktree / Branch:** `.worktrees/zero-vram-tray` (`feat/zero-vram-tray`)

## Tujuan & Akar Masalah

1. **Menampilkan wallpaper poster statis (Opsi B) saat UI dibuka ulang di tengah game:**
   - Saat ini ketika launcher dibuka kembali dari System Tray (*Show Launcher*) saat `RunningState::Running`, proses UI child baru memiliki `video_poster_cache` kosong dan langsung masuk mode `GameFocus` (`BackgroundStage::paused == true`), sehingga `set_background_video` melewati `start_video_loop` dan latar menjadi gelap polos tanpa background/video.
   - Solusi: jika `BackgroundStage::set_background_video` dipanggil saat `paused == true` dan `video_poster_cache` belum memiliki poster untuk path tersebut, jalankan decode 1 frame pertama secara ringan di background lalu hentikan proses `ffmpeg` segera setelah frame poster diterima.
2. **Menambahkan satu tombol untuk kembali ke System Tray (Opsi 1):**
   - Menambahkan **hanya satu tombol** `Hide to Tray` di sebelah tombol `End Session` pada HUD action bar kanan bawah (`#action_bar_buttons_row`), **tidak** di Notification Island.
   - Tombol hanya tampil ketika `running_state == RunningState::Running` **dan** `after_launch == AfterLaunchAction::SystemTray` (atau `uses_system_tray()`).
   - Klik `Hide to Tray` memicu sinyal pada `SessionState` (`manual_tray_hide_nonce` / `request_hide_to_tray()`), lalu `AfterLaunchController::request_manual_hide_to_tray` meneruskan efek `AfterLaunchEffect::HideToTray` ke supervisor melalui `EXIT_HIDE_TO_TRAY` (`42`) meskipun `DOLPHIN_SKIP_TRAY_SESSION_TOKEN` sedang aktif — sehingga bisa keluar-masuk tray berulang kali tanpa mematikan game maupun kehilangan `0 MiB` VRAM.
3. **Menurunkan CPU tray standby dari ~1–2% ke ~0.0%:**
   - Mempercepat `is_session_alive` di `backend/linux` agar tidak memindai `/proc/<pid>/environ` seluruh proses OS ketika turunan `pgid` masih hidup, serta membuat `wait_in_tray_until_restore` mengecek satu PID hidup yang di-cache (interval `1000ms`) dan hanya memanggil `find_session_pids` ulang saat PID tersebut berakhir.

## Non-Goals & Batasan Layout

- **Non-goal:** Tidak memutar video background terus-menerus saat `GameFocus` aktif (sesuai pilihan Opsi B), dan tidak menaruh tombol tray tambahan di Notification Island atau header bar lain.
- **Batasan Layout (`1280px` lebar minimum jendela):**
  - Lebar area utama minimum = `1280 - 64 (sidebar) - 48 (padding space_xl)` = `1168px`.
  - `#game_info_overlay` di kiri dibatasi `.max_w(hud_info_max_width())` (`540px`).
  - Ruang kanan untuk `#action_bar_buttons_row` tersedia hingga `604px`. Deret `[Settings Gear (44px)] [Hide to Tray (ButtonSize::Lg, ~140px)] [End Session (min 168px)]` hanya memakai sekitar `370px`, menyisakan celah aman `>230px` dan tinggi seragam `control_height_lg()` (`44px`).
- **Disiplin Token UI:** Tidak menggunakan literal warna atau panggilan `px(...)` langsung di luar `frontend/ui_kit/src/tokens.rs` (`static_token_audit` harus tetap lulus).

## Pendekatan yang Dipertimbangkan

### 1. Background Saat Jendela Dibuka Ulang Mid-Game
- **Opsi A (Video tetap berjalan saat UI dibuka manual):** Video berputar lancar selama jendela terbuka, lalu berhenti saat masuk tray lagi. Trade-off: menambah beban CPU decode `ffmpeg` & upload tekstur saat game berjalan.
- **Opsi B (Poster statis 1 frame — Dipilih):** Ketika `paused == true` dan cache poster belum ada, `BackgroundStage` men-decode tepat **1 frame** pertama via `FfmpegSidecarDecoder`, menyimpannya ke `video_poster_cache` & `video_frame`, lalu langsung membuang decoder `ffmpeg`. Trade-off: visual diam (bukan video loop) saat game berjalan, tetapi background game tetap tampil penuh dengan beban CPU `ffmpeg` `0%` setelah 1 frame. Sekaligus memperbaiki kasus pergantian game di sidebar saat `GameFocus` aktif dalam mode `KeepOpen`.

### 2. Kontrol Kembali ke System Tray
- **Opsi 1 (Satu tombol `Hide to Tray` di action bar sebelah `End Session` — Dipilih):** Satu kontrol eksplisit dengan `Button::secondary("Hide to Tray")` (`ButtonSize::Lg`) yang hanya muncul saat `Running` & `AfterLaunchAction::SystemTray`. Aliran state cukup melewati `SessionEntity` yang sudah di-observe oleh `after_launch.rs` tanpa menambah dependency silang atau membebani Notification Island.
- **Opsi 2 (Ikon tray persisten + tombol header/notifikasi):** Ditolak karena pengguna meminta cukup **satu** tombol saja di sebelah `End Session` agar antarmuka tetap bersih dan supervisor tray hanya perlu hidup saat benar-benar berada di tray.

### 3. Pemantauan Sesi Game di Supervisor
- **Full scan `/proc` setiap `400ms` (kondisi saat ini):** Membaca ratusan `/proc/<pid>/status` dan `/proc/<pid>/environ` (~1–2% CPU di 1 core).
- **Short-circuit `pgid` + Cache 1 PID aktif tiap `1000ms` (Dipilih):** Mengoptimalkan `is_session_alive` agar langsung berhenti setelah menemukan turunan `pgid` tanpa membaca `/proc/*/environ` proses lain, dan supervisor cukup mengecek status `/proc/<cached_pid>/status` (1 file baca per detik) sebelum melakukan rescan hanya bila PID target telah keluar.

## Detail Komponen & Serahan Builder

1. **`frontend/ui_shell/src/views/background_stage.rs`:**
   - Tambahkan `spawn_static_poster_fetch(vp, generation, cx)` (atau cabang 1-frame di `start_video_loop` / helper terpisah yang jelas) ketika `set_background_video` menerima path valid saat `self.paused == true` dan `self.video_poster_cache` belum punya entri untuk `vp`.
   - Setelah menerima frame pertama, simpan ke `video_poster_cache` & `video_frame` (hanya jika `self.video_generation == generation`), naikkan `transition_id`, dan `cx.notify()` lalu hentikan loop decoder tanpa membaca frame kedua.
2. **`frontend/ui_shell/src/state/session.rs` & `frontend/ui_shell/src/views/home_overlays/mod.rs`:**
   - Tambahkan `pub manual_tray_hide_nonce: u64` dan `pub fn request_hide_to_tray(&mut self)` pada `SessionState`.
   - Pada `render_action_bar`, jika `running_state == RunningState::Running && session_after_launch.uses_system_tray()` (dan tidak saat `Preparing`/`Launching`/`Downloading`), tampilkan `Button::secondary("Hide to Tray").id("action_bar_hide_tray_btn").size(ButtonSize::Lg)` dengan ikon `icons/tray.svg` (baru di `assets/icons/tray.svg`) di sebelah kiri tombol `End Session`, memanggil `session.update(cx, |s, cx| { s.request_hide_to_tray(); cx.notify(); })`.
3. **`frontend/app/src/after_launch.rs` & `backend/linux/src/launcher.rs`:**
   - Tambahkan `request_manual_hide_to_tray(&mut self, running_state, action)` pada `AfterLaunchController` dan pantau perubahan `sess.manual_tray_hide_nonce` di `init_after_launch_coordinator` untuk langsung menutup jendela dan `std::process::exit(EXIT_HIDE_TO_TRAY)`.
   - Tambahkan fungsi helper ringan `find_primary_alive_pid` / optimasi `is_session_alive` di `backend/linux/src/launcher.rs` dan gunakan cache PID + interval `1000ms` di `wait_in_tray_until_restore`.
4. **Pengujian:** Unit test untuk `BackgroundStage` paused single-frame poster fetch, test visibilitas/aksi `Hide to Tray` & `AfterLaunchController::request_manual_hide_to_tray`, dan test O(1) `is_session_alive` / `find_session_pids`, lalu `make clippy && make test && make build` serta update biner production `~/.local/bin/dolphin-launcher` bila diminta setelah implementasi.
